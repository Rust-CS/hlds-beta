//! Hostages: following a CT, getting hurt, rescue, the radar and round money.

use goldsrc_physics::{
    Ignore, PM_NORMAL, PhysEnt, PlayerHull, PlayerHulls, Trace, Vec3, player_trace,
};

use super::Server;
use super::combat::HitGroup;
use super::log;
use crate::client::Stage;
use crate::game::Team;
use crate::signon::{self, ItemView};
use crate::usermsg::{self, UserMsg};

pub(super) const MINS: Vec3 = [-10.0, -10.0, 0.0];
pub(super) const MAXS: Vec3 = [10.0, 10.0, 62.0];
/// Hostage traces use the standing player hull, lifted so its bottom sits at the feet.
const LIFT: f32 = 36.0;
const STEP: f32 = 18.0;
const GRID: f32 = 26.0;
const MAX_NODES: usize = 100;
const PATH_RADIUS: f32 = 40.0;
const FOLLOW_STOP: f32 = 80.0;
const STUCK_DISTANCE: f32 = 200.0;
const GIVE_UP: f32 = 5.0;
const USE_RANGE: f32 = 64.0;
const RESCUE_RADIUS: f32 = 256.0;
const THINK: f32 = 0.1;
const JUMP_SPEED: f32 = 270.0;
const SOLID_SLIDEBOX: i32 = 3;
const MOVETYPE_STEP: i32 = 4;
const CHAN_VOICE: u8 = 2;
const ATTN_NORM: f32 = 0.8;
const SVC_TEMP_ENTITY: u8 = 23;
const TE_BLOODSPRITE: u8 = 115;

pub const DEFAULT_MODEL: &str = "models/hostage.mdl";
pub const MODELS: [&str; 2] = ["models/hostage.mdl", "models/scientist.mdl"];
pub const SOUNDS: [&str; 7] = [
    "hostage/hos1.wav",
    "hostage/hos2.wav",
    "hostage/hos3.wav",
    "hostage/hos4.wav",
    "hostage/hos5.wav",
    "player/headshot1.wav",
    "player/headshot2.wav",
];

const SEQ_WALK: i32 = 0;
const SEQ_RUN: i32 = 2;
const SEQ_FLINCH: i32 = 8;
const IDLES: [(i32, u32); 6] = [(13, 50), (14, 1), (15, 2), (16, 1), (17, 1), (18, 10)];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Life {
    Alive,
    Dead,
    Rescued,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Activity {
    Idle,
    Walk,
    Run,
    Flinch,
    Dying,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pass {
    Slope,
    Step,
    Jump,
}

#[derive(Debug, Clone)]
pub(super) struct Hostage {
    index: u8,
    model: String,
    skin: i32,
    body: i32,
    start: Vec3,
    start_yaw: f32,
    origin: Vec3,
    yaw: f32,
    velocity: Vec3,
    on_ground: bool,
    health: f32,
    life: Life,
    leader: Option<usize>,
    touched: bool,
    rescue_me: bool,
    next_use: f32,
    flinch_until: f32,
    last_group: HitGroup,
    activity: Activity,
    sequence: i32,
    animtime: f32,
    frame: f32,
    next_anim: f32,
    next_think: f32,
    /// Leader end first.
    path: Vec<Vec3>,
    last_path_check: f32,
    path_interval: f32,
    path_acquired: Option<f32>,
    stuck_since: Option<f32>,
    next_radar: f32,
    last_radar: Vec3,
}

#[derive(Debug, Clone, Default)]
pub(super) struct Hostages {
    list: Vec<Hostage>,
    rescued: u32,
    zones: Vec<(Vec3, Vec3)>,
    points: Vec<Vec3>,
    /// Rescue points come from `info_hostage_rescue` (not the CT spawn fallback).
    point_icon: bool,
}

fn add(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] + b[i])
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] - b[i])
}

fn scale(a: Vec3, s: f32) -> Vec3 {
    a.map(|v| v * s)
}

fn length(a: Vec3) -> f32 {
    a.iter().map(|v| v * v).sum::<f32>().sqrt()
}

fn dist2d(a: Vec3, b: Vec3) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn flat_dir(from: Vec3, to: Vec3) -> Vec3 {
    let d = dist2d(from, to);
    if d < 1e-4 {
        [0.0; 3]
    } else {
        [(to[0] - from[0]) / d, (to[1] - from[1]) / d, 0.0]
    }
}

fn box_physent(origin: Vec3, mins: Vec3, maxs: Vec3) -> PhysEnt<'static> {
    PhysEnt {
        model: None,
        origin,
        angles: [0.0; 3],
        mins,
        maxs,
        solid: SOLID_SLIDEBOX,
        skin: 0,
        rendermode: 0,
        studio: true,
    }
}

/// Damage scale of the generic monster trace attack.
/// `(fps, frames, loops)` of the stock hostage sequences.
fn sequence_info(seq: i32) -> (f32, f32, bool) {
    match seq {
        SEQ_WALK => (20.0, 17.0, true),
        SEQ_RUN => (25.0, 19.0, true),
        SEQ_FLINCH => (20.0, 9.0, false),
        13 => (18.0, 31.0, true),
        18 => (10.0, 31.0, false),
        _ => (15.0, 21.0, false),
    }
}

fn trace_multiplier(g: HitGroup) -> f32 {
    match g {
        HitGroup::Head => 3.0,
        HitGroup::Chest | HitGroup::Stomach => 1.5,
        HitGroup::LeftLeg | HitGroup::RightLeg => 0.75,
        _ => 1.0,
    }
}

fn hostage_multiplier(g: HitGroup) -> f32 {
    match g {
        HitGroup::Generic | HitGroup::Stomach => 1.75,
        HitGroup::Head => 2.5,
        HitGroup::Chest => 1.5,
        HitGroup::LeftArm | HitGroup::RightArm => 0.75,
        HitGroup::LeftLeg | HitGroup::RightLeg => 0.6,
    }
}

/// Body part at a height above the feet; arms are folded into chest and stomach.
pub(super) fn hitgroup_at(z: f32) -> HitGroup {
    match z {
        z if z >= 59.0 => HitGroup::Head,
        z if z >= 46.0 => HitGroup::Chest,
        z if z >= 30.0 => HitGroup::Stomach,
        _ => HitGroup::LeftLeg,
    }
}

struct Tracer<'a> {
    physents: Vec<PhysEnt<'a>>,
    hulls: PlayerHulls,
}

impl Tracer<'_> {
    fn trace(&self, start: Vec3, end: Vec3) -> Trace {
        let lift = |p: Vec3| [p[0], p[1], p[2] + LIFT];
        let mut tr = player_trace(
            &self.physents,
            &self.hulls,
            PlayerHull::Standing,
            lift(start),
            lift(end),
            PM_NORMAL,
            Ignore::None,
        );
        tr.endpos[2] -= LIFT;
        tr
    }

    fn clear(tr: &Trace) -> bool {
        !tr.startsolid && tr.fraction >= 1.0
    }

    fn raised(&self, cur: Vec3, dest: Vec3, height: f32) -> Option<Vec3> {
        let from = [cur[0], cur[1], cur[2] + height];
        let tr = self.trace(from, [dest[0], dest[1], from[2]]);
        if tr.startsolid || dist2d(tr.endpos, from) < 1.0 {
            return None;
        }
        let down = self.trace(
            tr.endpos,
            [tr.endpos[0], tr.endpos[1], tr.endpos[2] - height],
        );
        Some(if down.startsolid {
            tr.endpos
        } else {
            down.endpos
        })
    }

    /// Can a hostage walk from `a` to `b`, and what is the first obstacle on the way.
    fn traversable(&self, a: Vec3, b: Vec3) -> Option<Pass> {
        let dir = flat_dir(a, b);
        let mut remaining = dist2d(a, b);
        let mut cur = a;
        let mut kind: Option<Pass> = None;
        for _ in 0..256 {
            if remaining <= 1.0 {
                break;
            }
            let mut seg = if remaining >= STEP {
                add(cur, scale(dir, STEP))
            } else {
                [b[0], b[1], cur[2]]
            };
            let tr = self.trace(cur, seg);
            if Self::clear(&tr) {
                kind = kind.or(Some(Pass::Slope));
            } else {
                if tr.startsolid {
                    return None;
                }
                cur = tr.endpos;
                if tr.plane.normal[2] <= 0.7 {
                    if let Some(e) = self.raised(cur, seg, STEP) {
                        seg = e;
                        kind = kind.or(Some(Pass::Step));
                    } else {
                        seg = [19.0, 29.0, 39.0]
                            .into_iter()
                            .find_map(|h| self.raised(cur, seg, h))?;
                        kind = kind.or(Some(Pass::Jump));
                    }
                } else {
                    seg = self.raised(cur, seg, STEP)?;
                    kind = kind.or(Some(Pass::Slope));
                }
            }
            let ground = self.trace(seg, [seg[0], seg[1], seg[2] - 300.0]);
            if Self::clear(&ground) {
                return None;
            }
            if !ground.startsolid {
                seg = ground.endpos;
            }
            let left = dist2d(b, seg);
            if left >= remaining - 0.1 {
                return None;
            }
            cur = seg;
            remaining = left;
        }
        kind
    }

    /// Nodes from the goal end back towards `start`, or `None`.
    fn find_path(&self, start: Vec3, goal: Vec3) -> Option<Vec<Vec3>> {
        let to = sub(goal, start);
        let len = length(to);
        if len > 1e-3 {
            let dir = scale(to, 1.0 / len);
            let end = sub(goal, scale(dir, PATH_RADIUS));
            if self.traversable(start, end).is_some() {
                let mut nodes = Vec::new();
                let mut k = 1.0;
                loop {
                    let p = add(start, scale(dir, GRID * k));
                    if dist2d(p, end) < GRID || nodes.len() + 1 >= MAX_NODES || k * GRID > len {
                        break;
                    }
                    nodes.push(p);
                    k += 1.0;
                }
                nodes.push(end);
                nodes.reverse();
                return Some(nodes);
            }
        }

        struct Node {
            pos: Vec3,
            cell: (i32, i32),
            depth: u32,
            parent: Option<usize>,
            searched: bool,
        }
        const AROUND: [(i32, i32); 8] = [
            (1, 0),
            (-1, 0),
            (0, 1),
            (0, -1),
            (1, 1),
            (1, -1),
            (-1, 1),
            (-1, -1),
        ];
        let mut nodes: Vec<Node> = Vec::new();
        for (dx, dy) in AROUND {
            let p = [
                start[0] + dx as f32 * GRID,
                start[1] + dy as f32 * GRID,
                start[2],
            ];
            if self.traversable(start, p).is_some() {
                nodes.push(Node {
                    pos: p,
                    cell: (dx, dy),
                    depth: 1,
                    parent: None,
                    searched: false,
                });
            }
        }
        loop {
            let score = |n: &Node| {
                let s = n.depth as f32 * GRID + length(sub(goal, n.pos));
                if (n.pos[2] - goal[2]).abs() > STEP {
                    s * 1.25
                } else {
                    s
                }
            };
            let best = (0..nodes.len())
                .filter(|&i| !nodes[i].searched)
                .min_by(|&a, &b| score(&nodes[a]).total_cmp(&score(&nodes[b])))?;
            nodes[best].searched = true;
            let d = dist2d(goal, nodes[best].pos);
            if d <= PATH_RADIUS || d <= GRID {
                let mut path = Vec::new();
                let mut at = Some(best);
                while let Some(i) = at {
                    path.push(nodes[i].pos);
                    at = nodes[i].parent;
                }
                return Some(path);
            }
            if nodes.len() >= MAX_NODES || d - PATH_RADIUS > (MAX_NODES - nodes.len()) as f32 * GRID
            {
                return None;
            }
            let (cx, cy) = nodes[best].cell;
            let from = nodes[best].pos;
            let depth = nodes[best].depth;
            for (dx, dy) in AROUND {
                let cell = (cx + dx, cy + dy);
                if cell == (0, 0) || nodes.iter().any(|n| n.cell == cell) {
                    continue;
                }
                let p = [
                    from[0] + dx as f32 * GRID,
                    from[1] + dy as f32 * GRID,
                    from[2],
                ];
                if self.traversable(from, p).is_some() {
                    nodes.push(Node {
                        pos: p,
                        cell,
                        depth: depth + 1,
                        parent: Some(best),
                        searched: false,
                    });
                    if nodes.len() >= MAX_NODES {
                        break;
                    }
                }
            }
        }
    }

    /// Classic slide move: up to four bumps, clipping along what it hits.
    fn fly_move(&self, origin: &mut Vec3, velocity: &mut Vec3, dt: f32) -> bool {
        let primal = *velocity;
        let mut planes: Vec<Vec3> = Vec::new();
        let mut left = dt;
        let mut ground = false;
        for _ in 0..4 {
            if velocity.iter().all(|&v| v == 0.0) {
                break;
            }
            let end = add(*origin, scale(*velocity, left));
            let tr = self.trace(*origin, end);
            if tr.allsolid {
                *velocity = [0.0; 3];
                break;
            }
            if tr.fraction > 0.0 {
                *origin = tr.endpos;
                planes.clear();
            }
            if tr.fraction >= 1.0 {
                break;
            }
            let n = tr.plane.normal;
            if n[2] > 0.7 {
                ground = true;
            }
            left -= left * tr.fraction;
            if planes.len() >= 5 {
                *velocity = [0.0; 3];
                break;
            }
            planes.push(n);
            let clip = |v: Vec3, n: Vec3| {
                let back = v.iter().zip(&n).map(|(a, b)| a * b).sum::<f32>();
                let mut out: Vec3 = std::array::from_fn(|i| v[i] - n[i] * back);
                for c in &mut out {
                    if c.abs() < 0.1 {
                        *c = 0.0;
                    }
                }
                out
            };
            let dot = |a: Vec3, b: Vec3| a.iter().zip(&b).map(|(x, y)| x * y).sum::<f32>();
            let mut found = None;
            for i in 0..planes.len() {
                let v = clip(*velocity, planes[i]);
                if (0..planes.len()).all(|j| j == i || dot(v, planes[j]) >= 0.0) {
                    found = Some(v);
                    break;
                }
            }
            *velocity = match found {
                Some(v) => v,
                None if planes.len() == 2 => {
                    let (a, b) = (planes[0], planes[1]);
                    let c = [
                        a[1] * b[2] - a[2] * b[1],
                        a[2] * b[0] - a[0] * b[2],
                        a[0] * b[1] - a[1] * b[0],
                    ];
                    scale(c, dot(c, *velocity))
                }
                None => [0.0; 3],
            };
            if dot(*velocity, primal) <= 0.0 {
                *velocity = [0.0; 3];
                break;
            }
        }
        ground
    }
}

impl Hostage {
    fn alive(&self) -> bool {
        self.life == Life::Alive
    }

    fn reset(&mut self) {
        self.origin = self.start;
        self.yaw = self.start_yaw;
        self.velocity = [0.0; 3];
        self.on_ground = true;
        self.health = 100.0;
        self.life = Life::Alive;
        self.leader = None;
        self.touched = false;
        self.rescue_me = false;
        self.path.clear();
        self.last_path_check = -1.0;
        self.path_interval = 0.1;
        self.path_acquired = None;
        self.next_radar = 0.0;
        self.last_radar = [9999.0; 3];
    }
}

impl Server {
    fn hostage_tracer(&self, me: usize, monsters: bool) -> Tracer<'_> {
        let mut physents = self.world.physents();
        if monsters {
            let leader = self.hostages.list[me].leader;
            for (slot, c) in self.clients.iter().enumerate() {
                if let Some(c) = c.as_ref().filter(|c| c.game.alive && Some(slot) != leader) {
                    physents.push(box_physent(c.player.origin, c.player.mins, c.player.maxs));
                }
            }
            for (i, h) in self.hostages.list.iter().enumerate() {
                if i != me && h.alive() {
                    physents.push(box_physent(h.origin, MINS, MAXS));
                }
            }
        }
        Tracer {
            physents,
            hulls: PlayerHulls::default(),
        }
    }

    pub(super) fn first_hostage_entity(&self) -> usize {
        self.first_grenade_entity() + super::grenades::MAX_GRENADES + 1
    }

    pub(super) fn hostages_map_start(&mut self) {
        let mut list = Vec::new();
        let now = self.game_time();
        for e in &self.world.entities {
            if !matches!(e.classname(), Some("hostage_entity" | "monster_scientist")) {
                continue;
            }
            let num = |k: &str| e.get(k).and_then(|v| v.trim().parse::<f32>().ok());
            let origin = e.get("origin").map_or([0.0; 3], |s| {
                let v: Vec<f32> = s
                    .split_whitespace()
                    .filter_map(|x| x.parse().ok())
                    .collect();
                [
                    v.first().copied().unwrap_or(0.0),
                    v.get(1).copied().unwrap_or(0.0),
                    v.get(2).copied().unwrap_or(0.0),
                ]
            });
            let yaw = num("angle").or_else(|| {
                e.get("angles")
                    .and_then(|s| s.split_whitespace().nth(1)?.parse().ok())
            });
            let model = e
                .get("model")
                .map(|m| m.trim_start_matches('/').to_string())
                .filter(|m| MODELS.contains(&m.as_str()))
                .unwrap_or_else(|| DEFAULT_MODEL.to_string());
            list.push(Hostage {
                index: list.len() as u8 + 1,
                model,
                skin: num("skin").unwrap_or(0.0).max(0.0) as i32,
                body: num("body").unwrap_or(0.0) as i32,
                start: origin,
                start_yaw: yaw.unwrap_or(0.0),
                origin,
                yaw: 0.0,
                velocity: [0.0; 3],
                on_ground: false,
                health: 100.0,
                life: Life::Alive,
                leader: None,
                touched: false,
                rescue_me: false,
                next_use: 0.0,
                flinch_until: 0.0,
                last_group: HitGroup::Generic,
                activity: Activity::Dying,
                sequence: 0,
                animtime: now,
                frame: 0.0,
                next_anim: now,
                next_think: now + 0.1 + 0.1 * (list.len() as f32 % 2.0),
                path: Vec::new(),
                last_path_check: -1.0,
                path_interval: 0.1,
                path_acquired: None,
                stuck_since: None,
                next_radar: 0.0,
                last_radar: [9999.0; 3],
            });
        }
        let zones: Vec<(Vec3, Vec3)> = self
            .world
            .entities
            .iter()
            .filter(|e| e.classname() == Some("func_hostage_rescue"))
            .filter_map(|e| {
                let n: usize = e.get("model")?.strip_prefix('*')?.parse().ok()?;
                let &(lo, hi) = self.world.model_bounds.get(n).filter(|_| n > 0)?;
                Some((lo, hi))
            })
            .collect();
        let infos: Vec<Vec3> = self
            .world
            .entities
            .iter()
            .filter(|e| e.classname() == Some("info_hostage_rescue"))
            .filter_map(|e| {
                let v: Vec<f32> = e
                    .get("origin")?
                    .split_whitespace()
                    .filter_map(|x| x.parse().ok())
                    .collect();
                (v.len() == 3).then(|| [v[0], v[1], v[2]])
            })
            .collect();
        let point_icon = zones.is_empty() && !infos.is_empty();
        let points = if !zones.is_empty() {
            Vec::new()
        } else if !infos.is_empty() {
            infos
        } else {
            self.world
                .spawns
                .iter()
                .filter(|s| s.team == Team::CounterTerrorist)
                .map(|s| s.origin)
                .collect()
        };
        self.hostages = Hostages {
            list,
            rescued: 0,
            zones,
            points,
            point_icon,
        };
        for i in 0..self.hostages.list.len() {
            self.hostage_respawn(i);
        }
    }

    fn hostage_respawn(&mut self, i: usize) {
        self.hostages.list[i].reset();
        let start = self.hostages.list[i].start;
        let tr = self
            .hostage_tracer(i, false)
            .trace(start, [start[0], start[1], start[2] - 256.0]);
        let h = &mut self.hostages.list[i];
        if !tr.allsolid && !tr.startsolid && tr.fraction < 1.0 {
            h.origin = tr.endpos;
        }
        h.activity = Activity::Dying;
        self.set_activity(i, Activity::Idle);
        let next = self.game_time() + self.random_float(0.1, 0.2);
        self.hostages.list[i].next_think = next;
    }

    pub(super) fn hostages_round_restart(&mut self) {
        for i in 0..self.hostages.list.len() {
            self.hostage_respawn(i);
        }
        self.hostages.rescued = 0;
    }

    pub(super) fn hostage_count(&self) -> usize {
        self.hostages.list.len()
    }

    pub(super) fn has_hostages(&self) -> bool {
        !self.hostages.list.is_empty()
    }

    fn set_activity(&mut self, i: usize, a: Activity) {
        if self.hostages.list[i].activity == a {
            return;
        }
        let sequence = match a {
            Activity::Idle => {
                let total: u32 = IDLES.iter().map(|&(_, w)| w).sum();
                let mut pick = (self.random_float(0.0, 1.0) * total as f32) as u32;
                IDLES
                    .iter()
                    .find(|&&(_, w)| {
                        if pick < w {
                            true
                        } else {
                            pick -= w;
                            false
                        }
                    })
                    .map_or(13, |&(s, _)| s)
            }
            Activity::Walk => SEQ_WALK,
            Activity::Run => SEQ_RUN,
            Activity::Flinch => SEQ_FLINCH,
            Activity::Dying => self.hostages.list[i].sequence,
        };
        let now = self.game_time();
        let h = &mut self.hostages.list[i];
        let gait = |x| matches!(x, Activity::Walk | Activity::Run);
        if !(gait(h.activity) && gait(a)) {
            h.frame = 0.0;
        }
        h.activity = a;
        h.sequence = sequence;
        h.animtime = now;
    }

    pub(super) fn hostage_views(&self) -> Vec<ItemView> {
        let first = self.first_hostage_entity();
        self.hostages
            .list
            .iter()
            .enumerate()
            .filter(|(_, h)| h.life != Life::Rescued)
            .map(|(i, h)| {
                let alive = h.alive();
                ItemView {
                    num: first + i,
                    modelindex: signon::model_index(&self.world, &h.model),
                    origin: h.origin,
                    angles: [0.0, h.yaw, 0.0],
                    movetype: if alive {
                        MOVETYPE_STEP
                    } else {
                        signon::MOVETYPE_TOSS
                    },
                    solid: if alive { SOLID_SLIDEBOX } else { 0 },
                    sequence: h.sequence,
                    framerate: 1.0,
                    owner: 0,
                    skin: h.skin,
                    body: h.body,
                    animtime: h.animtime,
                    frame: h.frame,
                    controller: [127, 0, 0, 0],
                    mins: if alive { MINS } else { [0.0; 3] },
                    maxs: if alive { MAXS } else { [0.0; 3] },
                }
            })
            .collect()
    }

    /// Living hostages as boxes for player movement; the index of each comes back.
    pub(super) fn hostage_physents(&self) -> (Vec<PhysEnt<'static>>, Vec<usize>) {
        self.hostages
            .list
            .iter()
            .enumerate()
            .filter(|(_, h)| h.alive())
            .map(|(i, h)| (box_physent(h.origin, MINS, MAXS), i))
            .unzip()
    }

    /// Living hostage boxes: `(index, origin)`.
    pub(super) fn hostage_boxes(&self) -> Vec<(usize, Vec3)> {
        self.hostages
            .list
            .iter()
            .enumerate()
            .filter(|(_, h)| h.alive())
            .map(|(i, h)| (i, h.origin))
            .collect()
    }

    /// A CT walked into hostage `i`.
    pub(super) fn hostage_pushed(&mut self, i: usize, slot: usize) {
        let Some(c) = self.clients[slot].as_ref() else {
            return;
        };
        if c.game.team != Team::CounterTerrorist {
            return;
        }
        let from = c.player.origin;
        let h = &mut self.hostages.list[i];
        if !h.alive() {
            return;
        }
        let d = flat_dir(from, h.origin);
        h.velocity[0] += d[0] * 50.0;
        h.velocity[1] += d[1] * 50.0;
    }

    /// The best hostage in front of a player for +use: `(index, dot)`.
    pub(super) fn hostage_in_reach(
        &self,
        eye: Vec3,
        origin: Vec3,
        fwd: Vec3,
    ) -> Option<(usize, f32)> {
        let mut best: Option<(usize, f32)> = None;
        for (i, h) in self.hostages.list.iter().enumerate() {
            if !h.alive() {
                continue;
            }
            let lo = add(h.origin, MINS);
            let hi = add(h.origin, MAXS);
            let gap: Vec3 =
                std::array::from_fn(|k| (lo[k] - origin[k]).max(origin[k] - hi[k]).max(0.0));
            if length(gap) > USE_RANGE {
                continue;
            }
            let centre: Vec3 = std::array::from_fn(|k| (lo[k] + hi[k]) * 0.5);
            let to = sub(centre, eye);
            let l = length(to).max(1e-3);
            let d = (to[0] * fwd[0] + to[1] * fwd[1] + to[2] * fwd[2]) / l;
            if d > 0.7 && best.is_none_or(|(_, bd)| d > bd) {
                best = Some((i, d));
            }
        }
        best
    }

    pub(super) fn hostage_use(&mut self, i: usize, slot: usize) {
        let now = self.game_time();
        let Some(c) = self.clients[slot].as_ref() else {
            return;
        };
        if c.game.team != Team::CounterTerrorist || !self.hostages.list[i].alive() {
            return;
        }
        let h = &mut self.hostages.list[i];
        if now < h.next_use {
            return;
        }
        h.next_use = now + 1.0;
        h.path_acquired = Some(now);
        let follow = if h.leader != Some(slot) {
            h.leader = Some(slot);
            true
        } else {
            h.leader = None;
            false
        };
        let first_touch = !h.touched;
        h.touched = true;
        let (origin, index) = (h.origin, i);
        if follow {
            let n = (self.random_float(0.0, 5.0) as usize).min(4);
            let at = [origin[0], origin[1], origin[2] + 50.0];
            self.emit_sound_at(
                self.first_hostage_entity() + index,
                at,
                SOUNDS[n],
                CHAN_VOICE,
                1.0,
                ATTN_NORM,
                100,
            );
        }
        if first_touch {
            self.add_money(slot, 150);
        }
    }

    pub(super) fn hostages_tick(&mut self, dt: f32) {
        if dt <= 0.0 {
            return;
        }
        let now = self.game_time();
        for i in 0..self.hostages.list.len() {
            match self.hostages.list[i].life {
                Life::Rescued => continue,
                Life::Dead => {
                    self.hostage_fall(i, dt);
                    continue;
                }
                Life::Alive => {}
            }
            self.hostage_step_up(i, dt);
            self.hostage_physics(i, dt);
            self.hostage_animate(i, now);
            if now >= self.hostages.list[i].next_think {
                self.hostages.list[i].next_think = now + THINK;
                self.hostage_think(i, now);
            }
        }
    }

    /// The client only adds an interpolation sample for these entities when
    /// `animtime` changes, so the frame is advanced and stamped 30 times a second.
    fn hostage_animate(&mut self, i: usize, now: f32) {
        let h = &mut self.hostages.list[i];
        if now < h.next_anim {
            return;
        }
        h.next_anim = now + 1.0 / 30.0;
        let (fps, frames, looping) = sequence_info(h.sequence);
        h.frame += (now - h.animtime) * fps * 256.0 / (frames - 1.0);
        if looping {
            h.frame = h.frame.rem_euclid(256.0);
        } else {
            h.frame = h.frame.min(255.0);
        }
        h.animtime = now;
    }

    fn hostage_step_up(&mut self, i: usize, dt: f32) {
        let h = &self.hostages.list[i];
        let v = h.velocity;
        if !h.on_ground || v[0].hypot(v[1]) < 1.0 {
            return;
        }
        let origin = h.origin;
        let t = self.hostage_tracer(i, true);
        let ahead = [origin[0] + v[0] * dt, origin[1] + v[1] * dt, origin[2]];
        let tr = t.trace(origin, ahead);
        if tr.startsolid || tr.fraction >= 1.0 || tr.plane.normal[2] > 0.7 {
            return;
        }
        let reached = dist2d(tr.endpos, origin);
        let up = [origin[0], origin[1], origin[2] + STEP];
        let tr = t.trace(up, [ahead[0], ahead[1], up[2]]);
        if tr.startsolid {
            return;
        }
        let down = t.trace(tr.endpos, [tr.endpos[0], tr.endpos[1], tr.endpos[2] - STEP]);
        if down.fraction >= 1.0 || down.plane.normal[2] < 0.7 {
            return;
        }
        if dist2d(down.endpos, origin) > reached {
            let g = self.world.move_vars.gravity;
            let h = &mut self.hostages.list[i];
            h.origin[2] = down.endpos[2];
            h.velocity[2] += g * dt;
        }
    }

    fn hostage_physics(&mut self, i: usize, dt: f32) {
        let mv = &self.world.move_vars;
        let (gravity, stop, friction) = (mv.gravity, mv.stopspeed, mv.friction);
        let h = &mut self.hostages.list[i];
        for v in &mut h.velocity {
            *v = v.clamp(-2000.0, 2000.0);
        }
        let was_on_ground = h.on_ground;
        if !was_on_ground {
            h.velocity[2] -= gravity * dt;
        }
        if h.velocity.iter().all(|&v| v == 0.0) {
            return;
        }
        if was_on_ground {
            let speed = h.velocity[0].hypot(h.velocity[1]);
            if speed > 0.0 {
                let control = speed.max(stop);
                let new = (speed - dt * control * friction).max(0.0);
                h.velocity[0] *= new / speed;
                h.velocity[1] *= new / speed;
            }
        }
        let (mut origin, mut velocity) = (h.origin, h.velocity);
        let t = self.hostage_tracer(i, true);
        let mut ground = t.fly_move(&mut origin, &mut velocity, dt);
        if t.trace(origin, origin).allsolid {
            let w = self.hostage_tracer(i, false);
            origin = self.hostages.list[i].origin;
            velocity = self.hostages.list[i].velocity;
            ground = w.fly_move(&mut origin, &mut velocity, dt);
        }
        let below = t.trace(origin, [origin[0], origin[1], origin[2] - 1.0]);
        if !below.startsolid && below.fraction < 1.0 && below.plane.normal[2] > 0.7 {
            ground = true;
        }
        drop(t);
        let lo = add(origin, MINS);
        let hi = add(origin, MAXS);
        let in_zone = self
            .hostages
            .zones
            .iter()
            .any(|(zl, zh)| (0..3).all(|k| lo[k] <= zh[k] && hi[k] >= zl[k]));
        let h = &mut self.hostages.list[i];
        h.origin = origin;
        h.velocity = velocity;
        h.on_ground = ground;
        if ground && h.velocity[2] < 0.0 {
            h.velocity[2] = 0.0;
        }
        if in_zone {
            h.rescue_me = true;
        }
    }

    fn hostage_fall(&mut self, i: usize, dt: f32) {
        let gravity = self.world.move_vars.gravity;
        let h = &self.hostages.list[i];
        if h.on_ground {
            return;
        }
        let (mut origin, mut velocity) = (h.origin, h.velocity);
        velocity[2] -= gravity * dt;
        let t = self.hostage_tracer(i, false);
        let ground = t.fly_move(&mut origin, &mut velocity, dt);
        drop(t);
        let h = &mut self.hostages.list[i];
        h.origin = origin;
        h.velocity = velocity;
        if ground {
            h.on_ground = true;
            h.velocity = [0.0; 3];
        }
    }

    fn hostage_think(&mut self, i: usize, now: f32) {
        if let Some(l) = self.hostages.list[i].leader {
            let gone = self.clients[l]
                .as_ref()
                .is_none_or(|c| !c.game.alive || c.stage != Stage::InGame);
            let h = &mut self.hostages.list[i];
            if gone || h.stuck_since.is_some_and(|t| now - t > GIVE_UP) {
                h.leader = None;
                h.stuck_since = None;
                h.path.clear();
            }
        }
        if let Some(l) = self.hostages.list[i].leader
            && self.clients[l]
                .as_ref()
                .is_some_and(|c| c.game.team == Team::CounterTerrorist)
        {
            let h = &self.hostages.list[i];
            let near = |p: &Vec3| length(sub(h.origin, *p)) < RESCUE_RADIUS;
            if h.rescue_me || self.hostages.points.iter().any(near) {
                self.hostage_rescued(i, l);
                return;
            }
        }
        self.follow_step(i, now);
        let h = &self.hostages.list[i];
        if now >= h.flinch_until {
            let speed = length(h.velocity);
            let a = if speed > 160.0 {
                Activity::Run
            } else if speed > 15.0 {
                Activity::Walk
            } else {
                Activity::Idle
            };
            self.set_activity(i, a);
        }
        let h = &mut self.hostages.list[i];
        if now >= h.next_radar {
            h.next_radar = now + 1.0;
            if length(sub(h.origin, h.last_radar)) > 1.0 {
                h.last_radar = h.origin;
                let msg = UserMsg::new("HostagePos")
                    .byte(0)
                    .byte(h.index)
                    .coord(h.origin[0])
                    .coord(h.origin[1])
                    .coord(h.origin[2])
                    .finish();
                if !self.round_over() {
                    self.send_to_alive_cts(&msg);
                }
            }
        }
    }

    fn follow_step(&mut self, i: usize, now: f32) {
        let Some(l) = self.hostages.list[i].leader else {
            return;
        };
        let Some(lp) = self.clients[l].as_ref().map(|c| c.player.clone()) else {
            return;
        };
        let goal = [lp.origin[0], lp.origin[1], lp.origin[2] + lp.mins[2]];
        let h = &self.hostages.list[i];
        let origin = h.origin;
        let dist = length(sub(goal, origin));
        let world = self.hostage_tracer(i, false);
        if dist < FOLLOW_STOP && (!h.path.is_empty() || world.traversable(origin, goal).is_some()) {
            return;
        }
        let mut path = h.path.clone();
        let mut interval = h.path_interval;
        let mut acquired = h.path_acquired;
        let mut last_check = h.last_path_check;
        if h.on_ground && now > h.last_path_check + h.path_interval {
            let leader_moving = lp.velocity[0].hypot(lp.velocity[1]) > 1.0;
            if path.is_empty() || leader_moving {
                last_check = now;
                let mut feet = Some(goal);
                if !lp.on_ground() {
                    let down = player_trace(
                        &world.physents,
                        &world.hulls,
                        PlayerHull::Standing,
                        lp.origin,
                        [lp.origin[0], lp.origin[1], lp.origin[2] - 300.0],
                        PM_NORMAL,
                        Ignore::None,
                    );
                    feet = (!down.startsolid && down.fraction < 1.0)
                        .then(|| [down.endpos[0], down.endpos[1], down.endpos[2] + lp.mins[2]]);
                }
                if let Some(feet) = feet {
                    match world.find_path(origin, feet) {
                        Some(p) => {
                            path = p;
                            acquired = Some(now);
                            interval = 0.5;
                        }
                        None if path.is_empty() => interval = (interval + 0.1).min(0.5),
                        None => {}
                    }
                }
            }
        }
        let mut target = None;
        if !path.is_empty() {
            target = path
                .iter()
                .position(|&n| world.traversable(origin, n).is_some());
            if target == Some(0) && dist2d(path[0], origin) < GRID {
                target = None;
            }
            if target.is_none() {
                path.clear();
                interval = 0.1;
            }
        }
        drop(world);
        {
            let h = &mut self.hostages.list[i];
            h.path = path;
            h.path_interval = interval;
            h.path_acquired = acquired;
            h.last_path_check = last_check;
            if now < h.flinch_until {
                return;
            }
        }
        if let Some(t) = target {
            let node = self.hostages.list[i].path[t];
            let h = &mut self.hostages.list[i];
            if h.on_ground {
                h.yaw = (node[1] - origin[1])
                    .atan2(node[0] - origin[0])
                    .to_degrees();
            }
            self.move_toward(i, node, goal);
            self.hostages.list[i].stuck_since = None;
        } else {
            let h = &mut self.hostages.list[i];
            if h.stuck_since.is_none() && dist > STUCK_DISTANCE {
                h.stuck_since = Some(now);
            }
        }
        let h = &self.hostages.list[i];
        let slow = h.velocity[0].hypot(h.velocity[1]) < 1.0;
        if h.on_ground
            && h.path_acquired.is_some_and(|t| now < t + 2.0)
            && (slow || target.is_none())
        {
            self.wiggle(i);
        }
    }

    fn move_toward(&mut self, i: usize, node: Vec3, leader_feet: Vec3) {
        let h = &self.hostages.list[i];
        let origin = h.origin;
        let fwd = flat_dir(origin, node);
        let d = dist2d(origin, node).min(STEP);
        let pass = self
            .hostage_tracer(i, true)
            .traversable(origin, add(origin, scale(fwd, d)));
        let Some(pass) = pass else { return };
        let on_ground = h.on_ground;
        let speed = if on_ground {
            let l = length(sub(leader_feet, origin));
            if l < 110.0 {
                l
            } else if l < 250.0 {
                300.0
            } else {
                400.0
            }
        } else {
            250.0
        };
        let h = &mut self.hostages.list[i];
        h.velocity[0] = fwd[0] * speed;
        h.velocity[1] = fwd[1] * speed;
        if pass == Pass::Jump && on_ground {
            h.velocity[2] = JUMP_SPEED;
        }
    }

    fn wiggle(&mut self, i: usize) {
        let origin = self.hostages.list[i].origin;
        let t = self.hostage_tracer(i, false);
        let mut acc = [0.0f32; 3];
        for (dx, dy) in [
            (50.0, 0.0),
            (-50.0, 0.0),
            (0.0, 50.0),
            (0.0, -50.0),
            (50.0, 50.0),
            (50.0, -50.0),
            (-50.0, 50.0),
            (-50.0, -50.0),
        ] {
            let to = [origin[0] + dx, origin[1] + dy, origin[2]];
            if t.traversable(origin, to).is_none() {
                acc[0] -= dx;
                acc[1] -= dy;
            }
        }
        drop(t);
        acc[0] += self.random_float(-3.0, 3.0);
        acc[1] += self.random_float(-3.0, 3.0);
        let l = acc[0].hypot(acc[1]).max(1e-3);
        let h = &mut self.hostages.list[i];
        h.velocity[0] += acc[0] / l * 100.0;
        h.velocity[1] += acc[1] / l * 100.0;
    }

    fn send_to_alive_cts(&mut self, msg: &[u8]) {
        let cts: Vec<usize> = self
            .playing()
            .filter(|(_, c)| c.game.team == Team::CounterTerrorist && c.game.alive)
            .map(|(i, _)| i)
            .collect();
        for slot in cts {
            self.send_to(slot, msg);
        }
    }

    fn hostage_rescued(&mut self, i: usize, leader: usize) {
        let h = &mut self.hostages.list[i];
        h.life = Life::Rescued;
        h.leader = None;
        h.velocity = [0.0; 3];
        let index = h.index;
        self.hostages.rescued += 1;
        self.add_money(leader, 1000);
        if let Some(c) = self.clients[leader].as_ref() {
            log(format_args!("{} rescued a hostage", c.name));
        }
        let msg = UserMsg::new("HostageK").byte(index).finish();
        self.send_to_alive_cts(&msg);
        self.broadcast(&usermsg::send_audio(0, "%!MRAD_rescued", 100), None);
    }

    /// Where a line from `start` along `delta` first enters a living hostage: `(t, index, group)`.
    pub(super) fn hostage_line_hit(
        &self,
        start: Vec3,
        delta: Vec3,
    ) -> Option<(f32, usize, HitGroup)> {
        let mut best: Option<(f32, usize, HitGroup)> = None;
        for (i, h) in self.hostages.list.iter().enumerate() {
            if !h.alive() {
                continue;
            }
            let lo = [h.origin[0] - 11.0, h.origin[1] - 11.0, h.origin[2] - 1.0];
            let hi = [h.origin[0] + 11.0, h.origin[1] + 11.0, h.origin[2] + 63.0];
            let Some(t) = super::trace::segment_box(start, delta, lo, hi) else {
                continue;
            };
            if best.is_some_and(|(bt, ..)| bt <= t) {
                continue;
            }
            let z = start[2] + delta[2] * t - h.origin[2];
            best = Some((t, i, hitgroup_at(z)));
        }
        best
    }

    /// A bullet or knife hit (`group` set) or blast damage (`group` none) on hostage `i`.
    pub(super) fn hostage_hurt(
        &mut self,
        i: usize,
        attacker: Option<usize>,
        amount: f32,
        group: Option<HitGroup>,
        at: Vec3,
    ) {
        if !self.hostages.list[i].alive() {
            return;
        }
        let mut amount = amount;
        if let Some(g) = group {
            self.hostages.list[i].last_group = g;
            amount *= trace_multiplier(g);
            self.hostage_blood(at, amount);
        }
        let now = self.game_time();
        let h = &mut self.hostages.list[i];
        let group = h.last_group;
        let dmg = (amount * hostage_multiplier(group)).min(h.health);
        if dmg <= 0.0 {
            return;
        }
        h.health -= dmg;
        let (origin, health) = (h.origin, h.health);
        let ent = self.first_hostage_entity() + i;
        if group == HitGroup::Head {
            let s = if self.random_float(0.0, 1.0) < 0.5 {
                SOUNDS[5]
            } else {
                SOUNDS[6]
            };
            self.emit_sound_at(ent, origin, s, CHAN_VOICE, 1.0, ATTN_NORM, 100);
        }
        let attacker = attacker.filter(|&a| self.clients[a].is_some());
        if health > 0.0 {
            self.hostages.list[i].flinch_until = now + 0.75;
            self.set_activity(i, Activity::Flinch);
            if let Some(a) = attacker {
                self.add_money(a, -20 * dmg as i32);
                self.center_print(Some(a), "#Injured_Hostage");
            }
            return;
        }
        self.hostage_dies(i, attacker, dmg);
    }

    fn hostage_dies(&mut self, i: usize, attacker: Option<usize>, dmg: f32) {
        let h = &mut self.hostages.list[i];
        h.health = 0.0;
        h.life = Life::Dead;
        h.on_ground = false;
        h.leader = None;
        h.path.clear();
        let index = h.index;
        let sequence = match h.last_group {
            HitGroup::Generic | HitGroup::Head => {
                if self.random_float(0.0, 21.0) < 20.0 {
                    35
                } else {
                    32
                }
            }
            HitGroup::Chest | HitGroup::RightArm => 31,
            HitGroup::Stomach | HitGroup::RightLeg => 33,
            HitGroup::LeftArm | HitGroup::LeftLeg => 34,
        };
        let now = self.game_time();
        let h = &mut self.hostages.list[i];
        h.activity = Activity::Dying;
        h.sequence = sequence;
        h.animtime = now;
        h.frame = 0.0;
        if let Some(a) = attacker {
            self.add_money(a, 20 * (-25 - dmg as i32));
            self.center_print(Some(a), "#Killed_Hostage");
            let penalty = self.cfg.game.hostage_penalty;
            let c = self.clients[a].as_mut().unwrap();
            log(format_args!("{} killed a hostage", c.name));
            if c.game.team == Team::Terrorist && penalty > 0 {
                c.game.hostages_killed += 1;
                if c.game.hostages_killed >= penalty {
                    self.kick(a, "For killing too many hostages");
                }
            }
        }
        if !self.round_over() {
            let msg = UserMsg::new("HostageK").byte(index).finish();
            self.send_to_alive_cts(&msg);
        }
    }

    fn hostage_blood(&mut self, at: Vec3, damage: f32) {
        let spray = signon::model_index(&self.world, "sprites/bloodspray.spr") as i16;
        let drop = signon::model_index(&self.world, "sprites/blood.spr") as i16;
        if spray == 0 || drop == 0 {
            return;
        }
        let mut m = vec![SVC_TEMP_ENTITY, TE_BLOODSPRITE];
        for v in at {
            m.extend_from_slice(&((v * 8.0) as i16).to_le_bytes());
        }
        m.extend_from_slice(&spray.to_le_bytes());
        m.extend_from_slice(&drop.to_le_bytes());
        m.push(247);
        m.push(((damage as i32) * 2 / 10).clamp(3, 16) as u8);
        self.raw_unreliable(&m);
    }

    /// Linear blast damage from `src` (HE grenades, the bomb).
    pub(super) fn hostages_blast(
        &mut self,
        src: Vec3,
        damage: f32,
        radius: f32,
        attacker: Option<usize>,
    ) {
        let hits: Vec<(usize, f32)> = self
            .hostages
            .list
            .iter()
            .enumerate()
            .filter(|(_, h)| h.alive())
            .map(|(i, h)| (i, length(sub(h.origin, src))))
            .filter(|&(_, d)| d <= radius)
            .collect();
        for (i, d) in hits {
            let amount = damage - d * (damage / radius);
            if amount > 0.0 {
                self.hostage_hurt(i, attacker, amount, None, src);
            }
        }
    }

    /// CTs win once no hostage is left alive and at least half were rescued.
    pub(super) fn hostages_all_rescued(&self) -> bool {
        let n = self.hostages.list.len();
        n > 0
            && !self.hostages.list.iter().any(Hostage::alive)
            && self.hostages.rescued as f32 >= n as f32 * 0.5
    }

    /// Team money the hostages add at the end of a round: `(t, ct)`.
    pub(super) fn hostage_round_money(&self, winner: Option<Team>) -> (i32, i32) {
        if self.hostages.list.is_empty() {
            return (0, 0);
        }
        let mut surviving = 0;
        for h in &self.hostages.list {
            if surviving >= 2000 {
                break;
            }
            if h.alive() {
                surviving += 150;
            }
        }
        let touched = self.hostages.list.iter().filter(|h| h.touched).count() as i32;
        let mut ct = 100 * touched + 750 * self.hostages.rescued as i32;
        let mut t = 0;
        match winner {
            Some(Team::Terrorist) => t += surviving,
            Some(Team::CounterTerrorist) => ct += surviving,
            _ => {}
        }
        (t, ct)
    }

    /// Radar positions of every hostage for a player who just joined.
    pub(super) fn hostages_entered(&mut self, slot: usize) {
        let msgs: Vec<Vec<u8>> = self
            .hostages
            .list
            .iter()
            .map(|h| {
                UserMsg::new("HostagePos")
                    .byte(1)
                    .byte(h.index)
                    .coord(h.origin[0])
                    .coord(h.origin[1])
                    .coord(h.origin[2])
                    .finish()
            })
            .collect();
        for m in msgs {
            self.send_to(slot, &m);
        }
    }

    /// Shows or hides the rescue icon as players walk in and out of rescue zones.
    pub(super) fn update_rescue_zones(&mut self) {
        if self.hostages.zones.is_empty() && !self.hostages.point_icon {
            return;
        }
        for slot in 0..self.clients.len() {
            let Some(c) = self.clients[slot]
                .as_ref()
                .filter(|c| c.stage == Stage::InGame)
            else {
                continue;
            };
            let p = &c.player;
            let (lo, hi) = (add(p.origin, p.mins), add(p.origin, p.maxs));
            let inside = c.game.alive
                && if self.hostages.point_icon {
                    self.hostages
                        .points
                        .iter()
                        .any(|s| length(sub(p.origin, *s)) <= RESCUE_RADIUS)
                } else {
                    self.hostages
                        .zones
                        .iter()
                        .any(|(zl, zh)| (0..3).all(|k| lo[k] <= zh[k] && hi[k] >= zl[k]))
                };
            if inside != c.game.in_rescue_zone {
                self.clients[slot].as_mut().unwrap().game.in_rescue_zone = inside;
                let msg = usermsg::status_icon(inside, "rescue", [0, 160, 0]);
                self.send_to(slot, &msg);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::test_map_server as server;

    #[test]
    fn office_has_four_hostages_on_the_floor() {
        let Some(s) = server("cs_office") else { return };
        assert_eq!(s.hostages.list.len(), 4);
        assert!(!s.hostages.zones.is_empty());
        for h in &s.hostages.list {
            let t = s.hostage_tracer(0, false);
            let tr = t.trace(h.origin, [h.origin[0], h.origin[1], h.origin[2] - 2.0]);
            assert!(
                tr.fraction < 1.0,
                "hostage {} floats at {:?}",
                h.index,
                h.origin
            );
        }
    }

    #[test]
    fn assault_falls_back_to_ct_spawns() {
        let Some(s) = server("cs_assault") else {
            return;
        };
        assert!(s.hostages.zones.is_empty());
        assert!(!s.hostages.points.is_empty());
        assert!(!s.hostages.point_icon);
    }

    #[test]
    fn a_straight_path_leads_to_the_goal() {
        let Some(s) = server("cs_office") else { return };
        let h = &s.hostages.list[0];
        let t = s.hostage_tracer(0, false);
        let goal = [h.origin[0] + 100.0, h.origin[1], h.origin[2]];
        if t.traversable(h.origin, goal).is_some() {
            let path = t.find_path(h.origin, goal).expect("path");
            assert!(dist2d(path[0], goal) <= PATH_RADIUS + 1.0);
        }
    }

    #[test]
    fn hostage_damage_costs_money_and_kills() {
        let Some(mut s) = server("cs_office") else {
            return;
        };
        s.hostage_hurt(0, None, 20.0, Some(HitGroup::Chest), [0.0; 3]);
        assert_eq!(s.hostages.list[0].health, 100.0 - 20.0 * 2.25);
        s.hostage_hurt(0, None, 100.0, Some(HitGroup::Head), [0.0; 3]);
        assert_eq!(s.hostages.list[0].life, Life::Dead);
        assert!(!s.hostages_all_rescued());
        for i in 1..4 {
            s.hostages.list[i].life = Life::Rescued;
        }
        s.hostages.rescued = 3;
        assert!(s.hostages_all_rescued());
        s.hostages_round_restart();
        assert!(s.hostages.list.iter().all(Hostage::alive));
        assert_eq!(s.hostages.rescued, 0);
    }

    #[test]
    fn a_followed_hostage_walks_towards_its_leader() {
        let Some(mut s) = server("cs_office") else {
            return;
        };
        let start = s.hostages.list[0].origin;
        let t = s.hostage_tracer(0, false);
        let Some(goal) = [[200.0, 0.0], [-200.0, 0.0], [0.0, 200.0], [0.0, -200.0]]
            .into_iter()
            .map(|[dx, dy]| [start[0] + dx, start[1] + dy, start[2]])
            .find(|g| t.traversable(start, *g).is_some())
        else {
            return;
        };
        drop(t);
        s.hostages.list[0].leader = Some(usize::MAX);
        let before = dist2d(start, goal);
        let path = s.hostage_tracer(0, false).find_path(start, goal).unwrap();
        s.hostages.list[0].path = path;
        for _ in 0..30 {
            let node = s.hostages.list[0].path[0];
            s.move_toward(0, node, goal);
            for _ in 0..10 {
                s.hostage_physics(0, 0.01);
            }
        }
        let after = dist2d(s.hostages.list[0].origin, goal);
        assert!(after < before - 50.0, "{before} -> {after}");
    }
}
