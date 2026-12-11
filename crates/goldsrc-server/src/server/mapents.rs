//! Map logic: doors, buttons, triggers, relays, managers and switchable
//! lights, and the pusher physics that moves brushes and the players on them.

use goldsrc_bsp::Entity;
use goldsrc_physics::{Ignore, PM_NORMAL, PhysEnt, PlayerHulls, Vec3, angle_vectors, player_trace};

use super::Server;
use super::combat::{Hit, HitGroup};
use crate::client::Stage;
use crate::usermsg::UserMsg;

const USE_RANGE: f32 = 64.0;
const CHAN_VOICE: u8 = 2;
const CHAN_ITEM: u8 = 3;
const CHAN_STATIC: u8 = 6;
const ATTN_NORM: f32 = 0.8;
const MAX_FIRE_DEPTH: u32 = 128;
const SVC_TEMP_ENTITY: u8 = 23;
const SVC_LIGHTSTYLE: u8 = 12;
const TE_SPARKS: u8 = 9;
const TE_BREAKMODEL: u8 = 108;
const TE_ARMOR_RICOCHET: u8 = 111;
const TE_EXPLOSION: u8 = 3;
const BREAK_ONLY_TRIGGER: u32 = 1;
const BREAK_TOUCH: u32 = 2;
const BREAK_PRESSURE: u32 = 4;
const MATERIAL_COMPUTER: u8 = 6;
const MATERIAL_UNBREAKABLE_GLASS: u8 = 7;

const DOOR_START_OPEN: u32 = 1;
const DOOR_ONE_WAY: u32 = 16;
const DOOR_NO_AUTO_RETURN: u32 = 32;
const DOOR_USE_ONLY: u32 = 256;
const ROT_REVERSE: u32 = 2;
const ROT_Z_AXIS: u32 = 64;
const ROT_X_AXIS: u32 = 128;
const BUTTON_DONT_MOVE: u32 = 1;
const BUTTON_TOGGLE: u32 = 32;
const BUTTON_SPARK: u32 = 64;
const BUTTON_TOUCH: u32 = 256;
const TRIGGER_NO_CLIENTS: u32 = 2;

/// Keys the engine's generic field table takes before a `multi_manager` sees them.
const FIELD_KEYS: &[&str] = &[
    "classname",
    "origin",
    "angles",
    "angle",
    "targetname",
    "target",
    "model",
    "speed",
    "health",
    "dmg",
    "spawnflags",
    "rendermode",
    "renderamt",
    "rendercolor",
    "renderfx",
    "skin",
    "netname",
    "message",
    "style",
    "wait",
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum UseType {
    Off,
    On,
    Set,
    Toggle,
}

impl UseType {
    fn from_triggerstate(v: i32) -> Self {
        match v {
            0 => UseType::Off,
            2 => UseType::Toggle,
            _ => UseType::On,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Toggle {
    Top,
    Bottom,
    GoingUp,
    GoingDown,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Think {
    None,
    MoveDone,
    DoorClose,
    ButtonReturn,
    Spark,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Arrival {
    DoorTop,
    DoorBottom,
    ButtonPressed,
    ButtonHome,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum MoverKind {
    Door,
    Button,
}

#[derive(Debug, Clone)]
struct Mover {
    kind: MoverKind,
    brush: usize,
    rotating: bool,
    flags: u32,
    ltime: f32,
    nextthink: f32,
    think: Think,
    velocity: Vec3,
    avelocity: Vec3,
    dest: Vec3,
    arrival: Arrival,
    state: Toggle,
    speed: f32,
    wait: f32,
    pos1: Vec3,
    pos2: Vec3,
    angle1: Vec3,
    angle2: Vec3,
    dmg: f32,
    health_value: f32,
    last_blocked: f32,
    touchable: bool,
    activator: Option<usize>,
    move_sound: Option<&'static str>,
    stop_sound: Option<&'static str>,
    press_sound: Option<&'static str>,
    locked_sound: Option<&'static str>,
    unlocked_sound: Option<&'static str>,
    next_lock_sound: f32,
    usable: bool,
    shootable: bool,
}

#[derive(Debug, Clone)]
struct Breakable {
    brush: usize,
    health: f32,
    spawn_health: f32,
    material: u8,
    flags: u32,
    gib_model: String,
    magnitude: f32,
    broken: bool,
    break_at: Option<f32>,
}

#[derive(Debug, Clone)]
struct Trigger {
    mins: Vec3,
    maxs: Vec3,
    wait: f32,
    ready_at: f32,
    message: String,
    flags: u32,
}

#[derive(Debug, Clone)]
struct Manager {
    entries: Vec<(String, f32)>,
    run: Option<(f32, usize, Option<usize>)>,
}

#[derive(Debug, Clone)]
struct Light {
    style: u8,
    pattern: String,
    on: bool,
    starts_on: bool,
}

#[derive(Debug, Clone)]
enum Kind {
    Mover(Box<Mover>),
    Breakable(Breakable),
    Trigger(Trigger),
    Manager(Manager),
    Relay {
        use_type: UseType,
        once: bool,
    },
    Auto {
        use_type: UseType,
        once: bool,
        at: f32,
    },
    Light(Light),
    Other,
}

#[derive(Debug, Clone)]
struct MapEnt {
    targetname: String,
    target: String,
    killtarget: String,
    delay: f32,
    removed: bool,
    kind: Kind,
}

#[derive(Debug, Clone)]
struct Delayed {
    at: f32,
    target: String,
    killtarget: String,
    activator: Option<usize>,
    use_type: UseType,
}

#[derive(Debug, Default)]
pub struct MapState {
    ents: Vec<MapEnt>,
    delayed: Vec<Delayed>,
    depth: u32,
}

fn vec3(text: Option<&str>) -> Vec3 {
    let mut out = [0.0; 3];
    for (slot, part) in out
        .iter_mut()
        .zip(text.unwrap_or_default().split_whitespace())
    {
        *slot = part.parse().unwrap_or(0.0);
    }
    out
}

fn num(e: &Entity, key: &str) -> f32 {
    e.get(key)
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(0.0)
}

fn int(e: &Entity, key: &str) -> i32 {
    e.get(key)
        .and_then(|v| v.trim().parse::<f32>().ok())
        .map_or(0, |v| v as i32)
}

fn text(e: &Entity, key: &str) -> String {
    e.get(key).unwrap_or_default().to_string()
}

/// `angles`, or the engine's rewrite of the single `angle` key.
fn entity_angles(e: &Entity) -> Vec3 {
    if let Some(a) = e.get("angles") {
        return vec3(Some(a));
    }
    match e.get("angle").and_then(|v| v.trim().parse::<f32>().ok()) {
        Some(a) if a >= 0.0 => [0.0, a, 0.0],
        Some(-1.0) => [-90.0, 0.0, 0.0],
        Some(_) => [90.0, 0.0, 0.0],
        None => [0.0; 3],
    }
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

fn dot(a: Vec3, b: Vec3) -> f32 {
    (0..3).map(|i| a[i] * b[i]).sum()
}

fn length(a: Vec3) -> f32 {
    dot(a, a).sqrt()
}

fn door_move_sound(i: i32) -> Option<&'static str> {
    const S: [&str; 10] = [
        "doors/doormove1.wav",
        "doors/doormove2.wav",
        "doors/doormove3.wav",
        "doors/doormove4.wav",
        "doors/doormove5.wav",
        "doors/doormove6.wav",
        "doors/doormove7.wav",
        "doors/doormove8.wav",
        "doors/doormove9.wav",
        "doors/doormove10.wav",
    ];
    S.get(usize::try_from(i - 1).ok()?).copied()
}

fn door_stop_sound(i: i32) -> Option<&'static str> {
    const S: [&str; 8] = [
        "doors/doorstop1.wav",
        "doors/doorstop2.wav",
        "doors/doorstop3.wav",
        "doors/doorstop4.wav",
        "doors/doorstop5.wav",
        "doors/doorstop6.wav",
        "doors/doorstop7.wav",
        "doors/doorstop8.wav",
    ];
    S.get(usize::try_from(i - 1).ok()?).copied()
}

fn button_sound(i: i32) -> Option<&'static str> {
    const PLAIN: [&str; 11] = [
        "buttons/button1.wav",
        "buttons/button2.wav",
        "buttons/button3.wav",
        "buttons/button4.wav",
        "buttons/button5.wav",
        "buttons/button6.wav",
        "buttons/button7.wav",
        "buttons/button8.wav",
        "buttons/button9.wav",
        "buttons/button10.wav",
        "buttons/button11.wav",
    ];
    const LEVERS: [&str; 5] = [
        "buttons/lever1.wav",
        "buttons/lever2.wav",
        "buttons/lever3.wav",
        "buttons/lever4.wav",
        "buttons/lever5.wav",
    ];
    match i {
        0 => None,
        1..=11 => Some(PLAIN[i as usize - 1]),
        12 => Some("buttons/latchlocked1.wav"),
        13 => Some("buttons/latchunlocked1.wav"),
        14 => Some("buttons/lightswitch2.wav"),
        21..=25 => Some(LEVERS[i as usize - 21]),
        _ => Some("buttons/button9.wav"),
    }
}

/// `target → delay` pairs, sorted by delay (stable).
fn manager_entries(e: &Entity) -> Vec<(String, f32)> {
    let mut entries: Vec<(String, f32)> = Vec::new();
    for (k, v) in &e.pairs {
        if FIELD_KEYS.contains(&k.as_str()) || entries.len() >= 16 {
            continue;
        }
        let name = k.split('#').next().unwrap_or_default().to_string();
        entries.push((name, v.trim().parse().unwrap_or(0.0)));
    }
    for i in 1..entries.len() {
        let mut j = i;
        while j > 0 && entries[j].1 < entries[j - 1].1 {
            entries.swap(j, j - 1);
            j -= 1;
        }
    }
    entries
}

fn rotation_axis(flags: u32) -> Vec3 {
    let axis = if flags & ROT_Z_AXIS != 0 {
        [0.0, 0.0, 1.0]
    } else if flags & ROT_X_AXIS != 0 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    if flags & ROT_REVERSE != 0 {
        axis.map(|v| -v)
    } else {
        axis
    }
}

impl MapState {
    pub fn new(world: &crate::world::World, now: f32) -> Self {
        let brush_of = |entity: usize| world.brushes.iter().position(|b| b.entity == entity);
        let mut ents = Vec::new();
        for (index, e) in world.entities.iter().enumerate() {
            let class = e.classname().unwrap_or_default();
            let flags = int(e, "spawnflags") as u32;
            let kind = match class {
                "func_door" | "func_door_rotating" | "func_button" | "func_rot_button" => {
                    match brush_of(index) {
                        Some(b) => Kind::Mover(Box::new(mover(world, b, e, class, flags))),
                        None => Kind::Other,
                    }
                }
                "func_breakable" => match brush_of(index) {
                    Some(brush) => {
                        let material = match e.get("material") {
                            None => 0,
                            Some(_) => match int(e, "material") {
                                m @ 0..=9 => m as u8,
                                _ => 1,
                            },
                        };
                        let health = num(e, "health");
                        Kind::Breakable(Breakable {
                            brush,
                            health,
                            spawn_health: health,
                            material,
                            flags,
                            gib_model: text(e, "gibmodel"),
                            magnitude: num(e, "explodemagnitude"),
                            broken: false,
                            break_at: None,
                        })
                    }
                    None => Kind::Other,
                },
                "trigger_multiple" | "trigger_once" => {
                    let Some(submodel) = e
                        .get("model")
                        .and_then(|m| m.strip_prefix('*'))
                        .and_then(|m| m.parse::<usize>().ok())
                    else {
                        continue;
                    };
                    let Some(&(mins, maxs)) = world.model_bounds.get(submodel) else {
                        continue;
                    };
                    let origin = vec3(e.get("origin"));
                    let mut wait = num(e, "wait");
                    if wait == 0.0 {
                        wait = 0.2;
                    }
                    if class == "trigger_once" {
                        wait = -1.0;
                    }
                    Kind::Trigger(Trigger {
                        mins: add(mins, origin),
                        maxs: add(maxs, origin),
                        wait,
                        ready_at: 0.0,
                        message: text(e, "message"),
                        flags,
                    })
                }
                "multi_manager" => Kind::Manager(Manager {
                    entries: manager_entries(e),
                    run: None,
                }),
                "trigger_relay" => Kind::Relay {
                    use_type: UseType::from_triggerstate(int(e, "triggerstate")),
                    once: flags & 1 != 0,
                },
                "trigger_auto" => Kind::Auto {
                    use_type: UseType::from_triggerstate(int(e, "triggerstate")),
                    once: flags & 1 != 0,
                    at: now + 0.1,
                },
                "light" | "light_spot" => {
                    let style = int(e, "style");
                    if e.get("targetname").is_none() || !(32..64).contains(&style) {
                        continue;
                    }
                    let on = flags & 1 == 0;
                    Kind::Light(Light {
                        style: style as u8,
                        pattern: text(e, "pattern"),
                        on,
                        starts_on: on,
                    })
                }
                _ => {
                    if e.get("targetname").is_none() {
                        continue;
                    }
                    Kind::Other
                }
            };
            ents.push(MapEnt {
                targetname: text(e, "targetname"),
                target: text(e, "target"),
                killtarget: text(e, "killtarget"),
                delay: num(e, "delay"),
                removed: false,
                kind,
            });
        }
        MapState {
            ents,
            delayed: Vec::new(),
            depth: 0,
        }
    }

    /// Light style strings for clients that sign on now.
    pub fn light_styles(&self) -> Vec<(u8, String)> {
        self.ents
            .iter()
            .filter_map(|e| match &e.kind {
                Kind::Light(l) => Some((l.style, l.style_string())),
                _ => None,
            })
            .collect()
    }
}

impl Light {
    fn style_string(&self) -> String {
        if !self.on {
            "a".into()
        } else if self.pattern.is_empty() {
            "m".into()
        } else {
            self.pattern.clone()
        }
    }
}

fn mover(world: &crate::world::World, brush: usize, e: &Entity, class: &str, flags: u32) -> Mover {
    let b = &world.brushes[brush];
    let size = sub(b.maxs, b.mins);
    let angles = entity_angles(e);
    let door = class.starts_with("func_door");
    let rotating = class.ends_with("rotating") || class == "func_rot_button";
    let mut speed = num(e, "speed");
    if speed == 0.0 {
        speed = if door { 100.0 } else { 40.0 };
    }
    let mut wait = num(e, "wait");
    if !door && wait == 0.0 {
        wait = 1.0;
    }
    let mut lip = num(e, "lip");
    if !door && lip == 0.0 {
        lip = 4.0;
    }
    let origin = b.origin;
    let (mut pos1, mut pos2) = (origin, origin);
    let (angle1, angle2) = if rotating {
        let axis = rotation_axis(flags);
        (angles, add(angles, scale(axis, num(e, "distance"))))
    } else {
        let [dir, ..] = angle_vectors(angles);
        let travel = (0..3).map(|i| dir[i].abs() * (size[i] - 2.0)).sum::<f32>() - lip;
        pos2 = add(pos1, scale(dir, travel));
        if !door && (flags & BUTTON_DONT_MOVE != 0 || length(sub(pos2, pos1)) < 1.0) {
            pos2 = pos1;
        }
        ([0.0; 3], [0.0; 3])
    };
    if door && !rotating && flags & DOOR_START_OPEN != 0 {
        std::mem::swap(&mut pos1, &mut pos2);
    }
    let kind = if door {
        MoverKind::Door
    } else {
        MoverKind::Button
    };
    let health = num(e, "health");
    let usable = match kind {
        MoverKind::Door => flags & DOOR_USE_ONLY != 0,
        MoverKind::Button => health <= 0.0 && flags & BUTTON_TOUCH == 0,
    };
    let touchable = match kind {
        MoverKind::Door => flags & DOOR_USE_ONLY == 0,
        MoverKind::Button => flags & BUTTON_TOUCH != 0,
    };
    Mover {
        kind,
        brush,
        rotating,
        flags,
        ltime: 0.0,
        nextthink: if kind == MoverKind::Button && flags & BUTTON_SPARK != 0 {
            0.5
        } else {
            0.0
        },
        think: if kind == MoverKind::Button && flags & BUTTON_SPARK != 0 {
            Think::Spark
        } else {
            Think::None
        },
        velocity: [0.0; 3],
        avelocity: [0.0; 3],
        dest: [0.0; 3],
        arrival: Arrival::DoorBottom,
        state: Toggle::Bottom,
        speed,
        wait: if kind == MoverKind::Button && wait == -1.0 {
            -1.0
        } else {
            wait
        },
        pos1,
        pos2,
        angle1,
        angle2,
        dmg: num(e, "dmg"),
        health_value: num(e, "healthvalue"),
        last_blocked: 0.0,
        touchable,
        activator: None,
        move_sound: door_move_sound(int(e, "movesnd")),
        stop_sound: door_stop_sound(int(e, "stopsnd")),
        press_sound: button_sound(int(e, "sounds")),
        locked_sound: button_sound(int(e, "locked_sound")),
        unlocked_sound: button_sound(int(e, "unlocked_sound")),
        next_lock_sound: 0.0,
        usable,
        shootable: kind == MoverKind::Button && health > 0.0,
    }
}

impl Server {
    pub(super) fn map_start(&mut self) {
        let now = self.game_time();
        self.map = MapState::new(&self.world, now);
        for i in 0..self.map.ents.len() {
            if let Kind::Mover(m) = &self.map.ents[i].kind {
                let b = m.brush;
                let (origin, angles) = if m.rotating {
                    (self.world.brushes[b].origin, m.angle1)
                } else {
                    (m.pos1, [0.0; 3])
                };
                self.world.brushes[b].origin = origin;
                self.world.brushes[b].angles = angles;
            }
        }
        self.world.light_styles = self.map.light_styles();
    }

    /// Round restart: lights back to their spawn state, doors closed.
    pub(super) fn map_round_restart(&mut self) {
        for e in &mut self.map.ents {
            if let Kind::Breakable(b) = &mut e.kind
                && !e.removed
            {
                b.broken = false;
                b.health = b.spawn_health;
                b.break_at = None;
                self.world.brushes[b.brush].hidden = false;
            }
        }
        for i in 0..self.map.ents.len() {
            if let Kind::Light(l) = &mut self.map.ents[i].kind
                && l.on != l.starts_on
            {
                l.on = l.starts_on;
                let (style, s) = (l.style, l.style_string());
                self.send_light_style(style, &s);
            }
        }
        for i in 0..self.map.ents.len() {
            if self.map.ents[i].removed {
                continue;
            }
            let Some(m) = self.mover(i) else { continue };
            if m.kind != MoverKind::Door {
                continue;
            }
            m.state = Toggle::Bottom;
            m.touchable = m.flags & DOOR_USE_ONLY == 0;
            self.door_go_down(i);
        }
    }

    fn mover(&mut self, i: usize) -> Option<&mut Mover> {
        match &mut self.map.ents[i].kind {
            Kind::Mover(m) => Some(m),
            _ => None,
        }
    }

    fn mover_ref(&self, i: usize) -> Option<&Mover> {
        match &self.map.ents[i].kind {
            Kind::Mover(m) => Some(m),
            _ => None,
        }
    }

    pub(super) fn brush_entity_number(&self, brush: usize) -> usize {
        self.cfg.server.max_players as usize + 1 + brush
    }

    pub(super) fn brush_centre(&self, brush: usize) -> Vec3 {
        let b = &self.world.brushes[brush];
        std::array::from_fn(|i| b.origin[i] + (b.mins[i] + b.maxs[i]) * 0.5)
    }

    fn mover_sound(&mut self, i: usize, sample: Option<&str>, channel: u8, volume: f32) {
        let Some(sample) = sample else { return };
        let brush = self.mover_ref(i).unwrap().brush;
        let (n, at) = (self.brush_entity_number(brush), self.brush_centre(brush));
        self.emit_sound_at(n, at, sample, channel, volume, ATTN_NORM, 100);
    }

    fn mover_stop_sound(&mut self, i: usize, sample: Option<&str>) {
        let Some(sample) = sample else { return };
        let brush = self.mover_ref(i).unwrap().brush;
        let (n, at) = (self.brush_entity_number(brush), self.brush_centre(brush));
        self.stop_sound(n, at, sample, CHAN_STATIC);
    }

    fn send_light_style(&mut self, style: u8, s: &str) {
        let mut msg = vec![SVC_LIGHTSTYLE, style];
        msg.extend_from_slice(s.as_bytes());
        msg.push(0);
        self.broadcast(&msg, None);
        self.world.light_styles = self.map.light_styles();
    }

    // Entity I/O.

    fn use_targets(&mut self, i: usize, activator: Option<usize>, use_type: UseType) {
        let e = &self.map.ents[i];
        if e.target.is_empty() && e.killtarget.is_empty() {
            return;
        }
        if e.delay != 0.0 {
            let d = Delayed {
                at: self.game_time() + e.delay,
                target: e.target.clone(),
                killtarget: e.killtarget.clone(),
                activator,
                use_type,
            };
            self.map.delayed.push(d);
            return;
        }
        let (target, killtarget) = (e.target.clone(), e.killtarget.clone());
        self.fire_now(&target, &killtarget, activator, use_type);
    }

    fn fire_now(
        &mut self,
        target: &str,
        killtarget: &str,
        activator: Option<usize>,
        use_type: UseType,
    ) {
        if !killtarget.is_empty() {
            for i in 0..self.map.ents.len() {
                if self.map.ents[i].targetname == killtarget {
                    self.remove_ent(i);
                }
            }
        }
        if !target.is_empty() {
            self.fire_targets(target, activator, use_type);
        }
    }

    fn remove_ent(&mut self, i: usize) {
        self.map.ents[i].removed = true;
        if let Some(b) = self.mover_ref(i).map(|m| m.brush) {
            self.world.brushes[b].hidden = true;
        }
    }

    pub(super) fn fire_targets(&mut self, name: &str, activator: Option<usize>, use_type: UseType) {
        if self.map.depth >= MAX_FIRE_DEPTH {
            return;
        }
        self.map.depth += 1;
        for i in 0..self.map.ents.len() {
            if !self.map.ents[i].removed && self.map.ents[i].targetname == name {
                self.use_ent(i, activator, use_type);
            }
        }
        self.map.depth -= 1;
    }

    fn use_ent(&mut self, i: usize, activator: Option<usize>, use_type: UseType) {
        let now = self.game_time();
        match &mut self.map.ents[i].kind {
            Kind::Mover(m) => match m.kind {
                MoverKind::Door => self.door_use(i, activator),
                MoverKind::Button => self.button_use(i, activator),
            },
            Kind::Manager(mm) => {
                if mm.run.is_none() {
                    mm.run = Some((now, 0, activator));
                }
            }
            Kind::Relay { use_type, once } => {
                let (t, once) = (*use_type, *once);
                self.use_targets(i, None, t);
                if once {
                    self.map.ents[i].removed = true;
                }
            }
            Kind::Light(l) => {
                let toggle =
                    !(use_type == UseType::On && l.on || use_type == UseType::Off && !l.on);
                if toggle {
                    l.on = !l.on;
                    let (style, s) = (l.style, l.style_string());
                    self.send_light_style(style, &s);
                }
            }
            Kind::Breakable(b) => {
                if !b.broken && b.material != MATERIAL_UNBREAKABLE_GLASS {
                    self.break_ent(i, false);
                }
            }
            Kind::Trigger(_) | Kind::Auto { .. } | Kind::Other => {}
        }
    }

    // Doors.

    fn door_use(&mut self, i: usize, activator: Option<usize>) {
        let m = self.mover(i).unwrap();
        m.activator = activator;
        if m.state == Toggle::Bottom
            || (m.flags & DOOR_NO_AUTO_RETURN != 0 && m.state == Toggle::Top)
        {
            self.door_activate(i);
        }
    }

    fn door_activate(&mut self, i: usize) {
        let m = self.mover(i).unwrap();
        if m.flags & DOOR_NO_AUTO_RETURN != 0 && m.state == Toggle::Top {
            self.door_go_down(i);
            return;
        }
        let (activator, heal, sound) = (m.activator, m.health_value, m.unlocked_sound);
        if let Some(c) = activator.and_then(|s| self.clients[s].as_mut())
            && heal > 0.0
            && c.game.alive
        {
            c.player.health = (c.player.health + heal).min(100.0);
        }
        self.mover_sound(i, sound, CHAN_ITEM, 1.0);
        self.door_go_up(i);
    }

    fn door_go_up(&mut self, i: usize) {
        let m = self.mover_ref(i).unwrap();
        let reversing = m.state == Toggle::GoingDown;
        if !matches!(m.state, Toggle::GoingUp | Toggle::GoingDown) {
            self.mover_sound(i, m.move_sound, CHAN_STATIC, 1.0);
        }
        let sign = if self.mover_ref(i).unwrap().rotating {
            self.open_sign(i, reversing)
        } else {
            1.0
        };
        let m = self.mover(i).unwrap();
        m.state = Toggle::GoingUp;
        m.arrival = Arrival::DoorTop;
        if m.rotating {
            let dest = scale(m.angle2, sign);
            self.angular_move(i, dest);
        } else {
            let dest = m.pos2;
            self.linear_move(i, dest);
        }
    }

    fn door_go_down(&mut self, i: usize) {
        let m = self.mover_ref(i).unwrap();
        if !matches!(m.state, Toggle::GoingUp | Toggle::GoingDown) {
            self.mover_sound(i, m.move_sound, CHAN_STATIC, 1.0);
        }
        let m = self.mover(i).unwrap();
        m.state = Toggle::GoingDown;
        m.arrival = Arrival::DoorBottom;
        if m.rotating {
            let dest = m.angle1;
            self.angular_move(i, dest);
        } else {
            let dest = m.pos1;
            self.linear_move(i, dest);
        }
    }

    fn door_hit_top(&mut self, i: usize) {
        let m = self.mover_ref(i).unwrap();
        let (mv, stop) = (m.move_sound, m.stop_sound);
        self.mover_stop_sound(i, mv);
        self.mover_sound(i, stop, CHAN_STATIC, 1.0);
        let m = self.mover(i).unwrap();
        m.state = Toggle::Top;
        if m.flags & DOOR_NO_AUTO_RETURN != 0 {
            m.touchable = m.flags & DOOR_USE_ONLY == 0;
        } else if m.wait == -1.0 {
            m.nextthink = 0.0;
        } else {
            m.nextthink = m.ltime + m.wait;
            m.think = Think::DoorClose;
        }
        let activator = m.activator;
        self.use_targets(i, activator, UseType::Toggle);
    }

    fn door_hit_bottom(&mut self, i: usize) {
        let m = self.mover_ref(i).unwrap();
        let (mv, stop) = (m.move_sound, m.stop_sound);
        self.mover_stop_sound(i, mv);
        self.mover_sound(i, stop, CHAN_STATIC, 1.0);
        let m = self.mover(i).unwrap();
        m.state = Toggle::Bottom;
        m.touchable = m.flags & DOOR_USE_ONLY == 0;
        let activator = m.activator;
        self.use_targets(i, activator, UseType::Toggle);
    }

    /// Rotating doors open away from whoever opened them.
    fn open_sign(&self, i: usize, reversing: bool) -> f32 {
        let m = self.mover_ref(i).unwrap();
        let mut sign = 1.0;
        let yaw_axis = rotation_axis(m.flags)[1] != 0.0;
        if let Some(p) = m
            .activator
            .and_then(|s| self.clients[s].as_ref())
            .map(|c| c.player.origin)
            .filter(|_| m.flags & DOOR_ONE_WAY == 0 && yaw_axis)
        {
            let b = &self.world.brushes[m.brush];
            let o = b.origin;
            let lo = add(o, b.mins);
            let hi = add(o, b.maxs);
            let dx = p[0] - o[0];
            let dy = p[1] - o[1];
            let steep = (dy as i32).abs() > (dx as i32).abs();
            let pick = |c: bool| if c { 1.0 } else { -1.0 };
            sign = if p[0] < lo[0] {
                if p[1] < lo[1] {
                    if steep {
                        pick(dy < 0.0)
                    } else {
                        pick(dx > 0.0)
                    }
                } else if p[1] > hi[1] {
                    if steep {
                        pick(dy < 0.0)
                    } else {
                        pick(dx < 0.0)
                    }
                } else {
                    pick(dy < 0.0)
                }
            } else if p[0] <= hi[0] {
                if p[1] < lo[1] {
                    pick(dx > 0.0)
                } else if p[1] > hi[1] {
                    pick(dx < 0.0)
                } else {
                    1.0
                }
            } else if p[1] < lo[1] {
                if steep {
                    pick(dy > 0.0)
                } else {
                    pick(dx > 0.0)
                }
            } else if p[1] > hi[1] {
                if steep {
                    pick(dy > 0.0)
                } else {
                    pick(dx < 0.0)
                }
            } else {
                pick(dy > 0.0)
            };
        }
        if reversing { -sign } else { sign }
    }

    fn door_blocked(&mut self, i: usize, slot: usize) {
        let now = self.game_time();
        let m = self.mover_ref(i).unwrap();
        let (dmg, brush) = (m.dmg, m.brush);
        if dmg != 0.0 {
            let from = self.brush_centre(brush);
            self.hurt(
                slot,
                &Hit {
                    attacker: None,
                    damage: dmg,
                    hitgroup: HitGroup::Generic,
                    armor_ratio: 0.5,
                    weapon: "world",
                    from,
                    bullet: false,
                },
            );
        }
        let m = self.mover(i).unwrap();
        if now - m.last_blocked < 0.25 {
            return;
        }
        m.last_blocked = now;
        let (wait, state, velocity) = (m.wait, m.state, m.velocity);
        if wait >= 0.0 {
            if state == Toggle::GoingDown {
                self.door_go_up(i);
            } else {
                self.door_go_down(i);
            }
        }
        let name = self.map.ents[i].targetname.clone();
        if name.is_empty() {
            return;
        }
        for j in 0..self.map.ents.len() {
            if j == i || self.map.ents[j].targetname != name || self.map.ents[j].removed {
                continue;
            }
            let own_origin = self.world.brushes[brush].origin;
            let own_angles = self.world.brushes[brush].angles;
            let Some(d) = self.mover(j).filter(|d| d.kind == MoverKind::Door) else {
                continue;
            };
            if d.wait < 0.0 {
                continue;
            }
            if d.velocity == velocity && d.avelocity == velocity {
                let b = d.brush;
                if d.rotating {
                    d.avelocity = [0.0; 3];
                    self.world.brushes[b].angles = own_angles;
                } else {
                    d.velocity = [0.0; 3];
                    self.world.brushes[b].origin = own_origin;
                }
            }
            let mv = self.mover_ref(i).unwrap().move_sound;
            self.mover_stop_sound(i, mv);
            if self.mover_ref(j).unwrap().state == Toggle::GoingDown {
                self.door_go_up(j);
            } else {
                self.door_go_down(j);
            }
        }
    }

    fn door_touch(&mut self, i: usize, slot: usize) {
        let now = self.game_time();
        let named = !self.map.ents[i].targetname.is_empty();
        let m = self.mover(i).unwrap();
        if !m.touchable {
            return;
        }
        if named {
            if now >= m.next_lock_sound && m.locked_sound.is_some() {
                m.next_lock_sound = now + 3.0;
                let s = m.locked_sound;
                self.mover_sound(i, s, CHAN_ITEM, 1.0);
            }
            return;
        }
        m.activator = Some(slot);
        m.touchable = false;
        self.door_activate(i);
    }

    // Buttons.

    fn button_use(&mut self, i: usize, activator: Option<usize>) {
        let m = self.mover(i).unwrap();
        if matches!(m.state, Toggle::GoingUp | Toggle::GoingDown) {
            return;
        }
        m.activator = activator;
        if m.state == Toggle::Top {
            if m.wait != -1.0 && m.flags & BUTTON_TOGGLE != 0 {
                let s = m.press_sound;
                self.mover_sound(i, s, CHAN_VOICE, 1.0);
                self.button_return(i);
            }
        } else {
            self.button_activate(i);
        }
    }

    fn button_touch(&mut self, i: usize, slot: usize) {
        let m = self.mover(i).unwrap();
        if !m.touchable {
            return;
        }
        let stay = m.wait == -1.0;
        let toggle = m.flags & BUTTON_TOGGLE != 0;
        match m.state {
            Toggle::Bottom => {
                m.activator = Some(slot);
                m.touchable = false;
                self.button_activate(i);
            }
            Toggle::Top if toggle && !stay => {
                m.activator = Some(slot);
                m.touchable = false;
                let s = m.press_sound;
                self.mover_sound(i, s, CHAN_VOICE, 1.0);
                self.use_targets(i, Some(slot), UseType::Toggle);
                self.button_return(i);
            }
            _ => {}
        }
    }

    fn button_activate(&mut self, i: usize) {
        let m = self.mover(i).unwrap();
        let (press, unlocked) = (m.press_sound, m.unlocked_sound);
        self.mover_sound(i, press, CHAN_VOICE, 1.0);
        self.mover_sound(i, unlocked, CHAN_ITEM, 1.0);
        let m = self.mover(i).unwrap();
        m.state = Toggle::GoingUp;
        m.arrival = Arrival::ButtonPressed;
        if m.rotating {
            let dest = m.angle2;
            self.angular_move(i, dest);
        } else {
            let dest = m.pos2;
            self.linear_move(i, dest);
        }
    }

    fn button_pressed(&mut self, i: usize) {
        let m = self.mover(i).unwrap();
        m.state = Toggle::Top;
        if m.wait == -1.0 || m.flags & BUTTON_TOGGLE != 0 {
            m.touchable = m.flags & BUTTON_TOUCH != 0;
        } else {
            m.nextthink = m.ltime + m.wait;
            m.think = Think::ButtonReturn;
        }
        let (brush, activator) = (m.brush, m.activator);
        self.world.brushes[brush].frame = 1;
        self.use_targets(i, activator, UseType::Toggle);
    }

    fn button_return(&mut self, i: usize) {
        let m = self.mover(i).unwrap();
        m.state = Toggle::GoingDown;
        m.arrival = Arrival::ButtonHome;
        let brush = m.brush;
        if m.rotating {
            let dest = m.angle1;
            self.angular_move(i, dest);
        } else {
            let dest = m.pos1;
            self.linear_move(i, dest);
        }
        self.world.brushes[brush].frame = 0;
    }

    fn button_home(&mut self, i: usize) {
        let m = self.mover(i).unwrap();
        m.state = Toggle::Bottom;
        m.touchable = m.flags & BUTTON_TOUCH != 0;
        let (toggle, spark, activator) = (
            m.flags & BUTTON_TOGGLE != 0,
            m.flags & BUTTON_SPARK != 0 && !m.rotating,
            m.activator,
        );
        let now_l = m.ltime;
        if spark {
            m.think = Think::Spark;
            m.nextthink = now_l + 0.5;
        }
        if toggle {
            self.use_targets(i, activator, UseType::Toggle);
        }
    }

    fn button_spark(&mut self, i: usize) {
        let delay = 0.1 + self.random_unit() * 1.5;
        let m = self.mover(i).unwrap();
        m.nextthink = m.ltime + delay;
        m.think = Think::Spark;
        let brush = m.brush;
        let at = self.brush_centre(brush);
        let mut msg = vec![SVC_TEMP_ENTITY, TE_SPARKS];
        for v in at {
            msg.extend_from_slice(&((v * 8.0) as i16).to_le_bytes());
        }
        self.raw_unreliable(&msg);
        const SPARKS: [&str; 6] = [
            "buttons/spark1.wav",
            "buttons/spark2.wav",
            "buttons/spark3.wav",
            "buttons/spark4.wav",
            "buttons/spark5.wav",
            "buttons/spark6.wav",
        ];
        let pick = ((self.random_unit() * 6.0) as usize).min(5);
        let volume = (0.25 + self.random_unit() * 0.5) * 0.4;
        let n = self.brush_entity_number(brush);
        self.emit_sound_at(n, at, SPARKS[pick], CHAN_VOICE, volume, ATTN_NORM, 100);
    }

    fn random_unit(&mut self) -> f32 {
        self.random_float(0.0, 1.0)
    }

    // Moves.

    fn linear_move(&mut self, i: usize, dest: Vec3) {
        let m = self.mover_ref(i).unwrap();
        let origin = self.world.brushes[m.brush].origin;
        let delta = sub(dest, origin);
        let m = self.mover(i).unwrap();
        m.dest = dest;
        if length(delta) == 0.0 {
            self.move_done(i);
            return;
        }
        let t = length(delta) / m.speed;
        m.nextthink = m.ltime + t;
        m.think = Think::MoveDone;
        m.velocity = scale(delta, 1.0 / t);
    }

    fn angular_move(&mut self, i: usize, dest: Vec3) {
        let m = self.mover_ref(i).unwrap();
        let angles = self.world.brushes[m.brush].angles;
        let delta = sub(dest, angles);
        let m = self.mover(i).unwrap();
        m.dest = dest;
        if length(delta) == 0.0 {
            self.move_done(i);
            return;
        }
        let t = length(delta) / m.speed;
        m.nextthink = m.ltime + t;
        m.think = Think::MoveDone;
        m.avelocity = scale(delta, 1.0 / t);
    }

    fn move_done(&mut self, i: usize) {
        let m = self.mover(i).unwrap();
        let (brush, dest, rotating, arrival) = (m.brush, m.dest, m.rotating, m.arrival);
        m.velocity = [0.0; 3];
        m.avelocity = [0.0; 3];
        m.nextthink = -1.0;
        m.think = Think::None;
        if rotating {
            self.world.brushes[brush].angles = dest;
        } else {
            self.world.brushes[brush].origin = dest;
        }
        match arrival {
            Arrival::DoorTop => self.door_hit_top(i),
            Arrival::DoorBottom => self.door_hit_bottom(i),
            Arrival::ButtonPressed => self.button_pressed(i),
            Arrival::ButtonHome => self.button_home(i),
        }
    }

    // Per frame.

    pub(super) fn map_tick(&mut self, dt: f32) {
        let now = self.game_time();
        let due: Vec<Delayed> = {
            let (due, keep) = std::mem::take(&mut self.map.delayed)
                .into_iter()
                .partition(|d| d.at <= now);
            self.map.delayed = keep;
            due
        };
        for d in due {
            self.fire_now(&d.target, &d.killtarget, d.activator, d.use_type);
        }
        for i in 0..self.map.ents.len() {
            if self.map.ents[i].removed {
                continue;
            }
            match &mut self.map.ents[i].kind {
                Kind::Manager(_) => self.manager_think(i, now),
                Kind::Auto { use_type, once, at } if *at <= now => {
                    let (t, once) = (*use_type, *once);
                    *at = f32::INFINITY;
                    self.use_targets(i, None, t);
                    if once {
                        self.map.ents[i].removed = true;
                    }
                }
                Kind::Mover(_) => self.physics_pusher(i, dt),
                Kind::Breakable(b) if b.break_at.is_some_and(|t| t <= now) => {
                    b.break_at = None;
                    if !b.broken {
                        self.break_ent(i, false);
                    }
                }
                _ => {}
            }
        }
        self.touch_triggers(now);
    }

    fn manager_think(&mut self, i: usize, now: f32) {
        loop {
            let Kind::Manager(mm) = &mut self.map.ents[i].kind else {
                return;
            };
            let Some((start, index, activator)) = mm.run else {
                return;
            };
            if index >= mm.entries.len() {
                mm.run = None;
                return;
            }
            let (name, delay) = mm.entries[index].clone();
            if delay > now - start {
                return;
            }
            mm.run = Some((start, index + 1, activator));
            self.fire_targets(&name, activator, UseType::Toggle);
        }
    }

    fn touch_triggers(&mut self, now: f32) {
        let players: Vec<(usize, Vec3, Vec3)> = self
            .playing()
            .filter(|(_, c)| c.game.alive)
            .map(|(i, c)| {
                (
                    i,
                    add(c.player.origin, c.player.mins),
                    add(c.player.origin, c.player.maxs),
                )
            })
            .collect();
        for i in 0..self.map.ents.len() {
            if self.map.ents[i].removed {
                continue;
            }
            let Kind::Trigger(t) = &self.map.ents[i].kind else {
                continue;
            };
            if t.flags & TRIGGER_NO_CLIENTS != 0 {
                continue;
            }
            let (lo, hi) = (t.mins, t.maxs);
            let Some(&(slot, ..)) = players
                .iter()
                .find(|(_, a, b)| (0..3).all(|k| a[k] <= hi[k] && b[k] >= lo[k]))
            else {
                continue;
            };
            let Kind::Trigger(t) = &mut self.map.ents[i].kind else {
                continue;
            };
            if t.ready_at > now {
                continue;
            }
            let (wait, message) = (t.wait, t.message.clone());
            if wait > 0.0 {
                t.ready_at = now + wait;
            }
            self.use_targets(i, Some(slot), UseType::Toggle);
            if !message.is_empty() {
                let msg = UserMsg::new("HudTextPro").string(&message).byte(0).finish();
                self.send_to(slot, &msg);
            }
            if wait <= 0.0 {
                self.map.ents[i].removed = true;
            }
        }
    }

    fn physics_pusher(&mut self, i: usize, dt: f32) {
        let m = self.mover_ref(i).unwrap();
        let old = m.ltime;
        let movetime = if m.nextthink < old + dt {
            (m.nextthink - old).max(0.0)
        } else {
            dt
        };
        if movetime != 0.0 {
            if m.avelocity != [0.0; 3] {
                self.push_rotate(i, movetime);
            } else {
                self.push_move(i, movetime);
            }
        }
        let m = self.mover_ref(i).unwrap();
        if m.nextthink > old && m.nextthink <= m.ltime {
            let think = m.think;
            let m = self.mover(i).unwrap();
            m.nextthink = 0.0;
            m.think = Think::None;
            match think {
                Think::MoveDone => self.move_done(i),
                Think::DoorClose => self.door_go_down(i),
                Think::ButtonReturn => self.button_return(i),
                Think::Spark => self.button_spark(i),
                Think::None => {}
            }
        }
    }

    /// Players whose hull would be in solid at their current origin.
    fn stuck(&self, physents: &[PhysEnt<'_>], origin: Vec3, slot: usize) -> bool {
        let hull = self.clients[slot].as_ref().unwrap().player.hull();
        player_trace(
            physents,
            &PlayerHulls::default(),
            hull,
            origin,
            origin,
            PM_NORMAL,
            Ignore::None,
        )
        .startsolid
    }

    fn riders_and_blockers(&self, brush: usize, swept: (Vec3, Vec3)) -> (Vec<usize>, Vec<usize>) {
        let physents = self.world.physents();
        let own = self
            .world
            .physent_brushes()
            .position(|b| b == brush)
            .map(|p| p + 1);
        let mut riders = Vec::new();
        let mut near = Vec::new();
        for (slot, c) in self.playing().filter(|(_, c)| c.game.alive) {
            let p = &c.player;
            let riding = p.on_ground()
                && own.is_some_and(|own| {
                    let down = [p.origin[0], p.origin[1], p.origin[2] - 2.0];
                    let tr = player_trace(
                        &physents,
                        &PlayerHulls::default(),
                        p.hull(),
                        p.origin,
                        down,
                        PM_NORMAL,
                        Ignore::None,
                    );
                    tr.ent == Some(own)
                });
            let lo = add(p.origin, p.mins);
            let hi = add(p.origin, p.maxs);
            let overlap = (0..3).all(|k| lo[k] <= swept.1[k] && hi[k] >= swept.0[k]);
            if riding {
                riders.push(slot);
            } else if overlap {
                near.push(slot);
            }
        }
        (riders, near)
    }

    fn push_move(&mut self, i: usize, dt: f32) {
        let m = self.mover_ref(i).unwrap();
        let (brush, velocity) = (m.brush, m.velocity);
        if velocity == [0.0; 3] {
            self.mover(i).unwrap().ltime += dt;
            return;
        }
        let shift = scale(velocity, dt);
        let b = &self.world.brushes[brush];
        let swept = (
            add(add(b.origin, b.mins), shift),
            add(add(b.origin, b.maxs), shift),
        );
        let solid = b.solid != 0;
        let (riders, near) = self.riders_and_blockers(brush, swept);
        let saved = self.world.brushes[brush].origin;
        self.world.brushes[brush].origin = add(saved, shift);
        self.mover(i).unwrap().ltime += dt;
        if !solid {
            return;
        }
        let offsets: Vec<(usize, Vec3)> = riders
            .iter()
            .map(|&s| (s, shift))
            .chain(near.iter().map(|&s| (s, shift)))
            .collect();
        if !self.push_players(i, brush, &offsets, &riders) {
            self.world.brushes[brush].origin = saved;
            self.mover(i).unwrap().ltime -= dt;
        }
    }

    fn push_rotate(&mut self, i: usize, dt: f32) {
        let m = self.mover_ref(i).unwrap();
        let (brush, avelocity) = (m.brush, m.avelocity);
        let amove = scale(avelocity, dt);
        let b = &self.world.brushes[brush];
        let (origin, old_angles) = (b.origin, b.angles);
        let swept = (add(b.origin, b.mins), add(b.origin, b.maxs));
        let solid = b.solid != 0;
        let (riders, near) = self.riders_and_blockers(brush, swept);
        let new_angles = add(old_angles, amove);
        self.world.brushes[brush].angles = new_angles;
        self.mover(i).unwrap().ltime += dt;
        if !solid {
            return;
        }
        let [f, r, u] = angle_vectors(old_angles);
        let [f2, r2, u2] = angle_vectors(new_angles);
        let offsets: Vec<(usize, Vec3)> = riders
            .iter()
            .chain(&near)
            .map(|&s| {
                let p = self.clients[s].as_ref().unwrap().player.origin;
                let rel = sub(p, origin);
                let local = [dot(f, rel), -dot(r, rel), dot(u, rel)];
                let moved = add(
                    add(scale(f2, local[0]), scale(r2, -local[1])),
                    scale(u2, local[2]),
                );
                (s, sub(moved, rel))
            })
            .collect();
        if !self.push_players(i, brush, &offsets, &riders) {
            self.world.brushes[brush].angles = old_angles;
            self.mover(i).unwrap().ltime -= dt;
        }
    }

    /// Moves riders and players in the way; on a block undoes everything and
    /// tells the mover. Returns false when blocked.
    fn push_players(
        &mut self,
        i: usize,
        brush: usize,
        offsets: &[(usize, Vec3)],
        riders: &[usize],
    ) -> bool {
        let mut moved: Vec<(usize, Vec3)> = Vec::new();
        for &(slot, shift) in offsets {
            let origin = self.clients[slot].as_ref().unwrap().player.origin;
            let physents = self.world.physents();
            if !riders.contains(&slot) && !self.stuck(&physents, origin, slot) {
                continue;
            }
            let own = self
                .world
                .physent_brushes()
                .position(|b| b == brush)
                .map(|p| p + 1);
            let hull = self.clients[slot].as_ref().unwrap().player.hull();
            let skip = |idx: usize, _: &PhysEnt<'_>| Some(idx) == own;
            let tr = player_trace(
                &physents,
                &PlayerHulls::default(),
                hull,
                origin,
                add(origin, shift),
                PM_NORMAL,
                Ignore::Filter(&skip),
            );
            let end = tr.endpos;
            drop(physents);
            moved.push((slot, origin));
            self.clients[slot].as_mut().unwrap().player.origin = end;
            let physents = self.world.physents();
            if self.stuck(&physents, end, slot) {
                drop(physents);
                for (s, o) in moved.drain(..) {
                    self.clients[s].as_mut().unwrap().player.origin = o;
                }
                if self.mover_ref(i).unwrap().kind == MoverKind::Door {
                    self.door_blocked(i, slot);
                }
                return false;
            }
        }
        true
    }

    // Player input.

    pub(super) fn brush_touched(&mut self, slot: usize, physents: &[usize]) {
        let order: Vec<usize> = self.world.physent_brushes().collect();
        for &p in physents {
            let Some(&brush) = p.checked_sub(1).and_then(|k| order.get(k)) else {
                continue;
            };
            let Some(i) = self.ent_of_brush(brush) else {
                continue;
            };
            if !self.clients[slot].as_ref().is_some_and(|c| c.game.alive) {
                return;
            }
            if matches!(self.map.ents[i].kind, Kind::Breakable(_)) {
                self.breakable_touch(i, slot);
                continue;
            }
            match self.mover_ref(i).unwrap().kind {
                MoverKind::Door => self.door_touch(i, slot),
                MoverKind::Button => self.button_touch(i, slot),
            }
        }
    }

    fn ent_of_brush(&self, brush: usize) -> Option<usize> {
        self.map.ents.iter().position(|e| {
            !e.removed
                && match &e.kind {
                    Kind::Mover(m) => m.brush == brush,
                    Kind::Breakable(b) => b.brush == brush,
                    _ => false,
                }
        })
    }

    /// `+use` pressed: the usable brush the player looks at within reach.
    pub(super) fn player_use(&mut self, slot: usize) {
        let Some(c) = self.clients[slot]
            .as_ref()
            .filter(|c| c.game.alive && c.stage == Stage::InGame)
        else {
            return;
        };
        let p = &c.player;
        let eye = add(p.origin, p.view_ofs);
        let [fwd, ..] = angle_vectors(p.v_angle);
        let mut best: Option<(usize, f32)> = None;
        for (i, e) in self.map.ents.iter().enumerate() {
            if e.removed {
                continue;
            }
            let Kind::Mover(m) = &e.kind else { continue };
            if !m.usable {
                continue;
            }
            let b = &self.world.brushes[m.brush];
            let lo = add(b.origin, b.mins);
            let hi = add(b.origin, b.maxs);
            let gap: Vec3 =
                std::array::from_fn(|k| (lo[k] - p.origin[k]).max(p.origin[k] - hi[k]).max(0.0));
            if length(gap) > USE_RANGE {
                continue;
            }
            let centre: Vec3 = std::array::from_fn(|k| (lo[k] + hi[k]) * 0.5);
            let to = sub(centre, eye);
            let d = dot(scale(to, 1.0 / length(to).max(1e-3)), fwd);
            if d > 0.7 && best.is_none_or(|(_, bd)| d > bd) {
                best = Some((i, d));
            }
        }
        let hostage = self.hostage_in_reach(eye, p.origin, fwd);
        if best.is_none() && hostage.is_none() {
            return;
        }
        self.emit_sound(
            slot,
            "common/wpn_select.wav",
            CHAN_ITEM,
            0.4,
            ATTN_NORM,
            100,
        );
        match (best, hostage) {
            (Some((i, d)), Some((_, hd))) if d >= hd => self.use_ent(i, Some(slot), UseType::Set),
            (_, Some((h, _))) => self.hostage_use(h, slot),
            (Some((i, _)), None) => self.use_ent(i, Some(slot), UseType::Set),
            (None, None) => {}
        }
    }
}

struct Material {
    gibs: &'static str,
    breaks: &'static [&'static str],
    hits: &'static [&'static str],
    flag: u8,
}

const GLASS_HITS: &[&str] = &[
    "debris/glass1.wav",
    "debris/glass2.wav",
    "debris/glass3.wav",
];
const METAL_HITS: &[&str] = &["debris/metal1.wav", "debris/metal3.wav"];
const CONCRETE_HITS: &[&str] = &[
    "debris/concrete1.wav",
    "debris/concrete2.wav",
    "debris/concrete3.wav",
];
const CONCRETE_BREAKS: &[&str] = &["debris/bustconcrete1.wav", "debris/bustconcrete2.wav"];
const METAL_BREAKS: &[&str] = &["debris/bustmetal1.wav", "debris/bustmetal2.wav"];

fn material(m: u8) -> Material {
    match m {
        0 | 7 => Material {
            gibs: "models/glassgibs.mdl",
            breaks: &["debris/bustglass1.wav", "debris/bustglass2.wav"],
            hits: GLASS_HITS,
            flag: 0x01,
        },
        1 => Material {
            gibs: "models/woodgibs.mdl",
            breaks: &["debris/bustcrate1.wav", "debris/bustcrate2.wav"],
            hits: &["debris/wood1.wav", "debris/wood2.wav", "debris/wood3.wav"],
            flag: 0x08,
        },
        2 => Material {
            gibs: "models/metalplategibs.mdl",
            breaks: METAL_BREAKS,
            hits: METAL_HITS,
            flag: 0x02,
        },
        3 => Material {
            gibs: "models/fleshgibs.mdl",
            breaks: &["debris/bustflesh1.wav", "debris/bustflesh2.wav"],
            hits: &[
                "debris/flesh1.wav",
                "debris/flesh2.wav",
                "debris/flesh3.wav",
                "debris/flesh5.wav",
                "debris/flesh6.wav",
                "debris/flesh7.wav",
            ],
            flag: 0x04,
        },
        4 => Material {
            gibs: "models/cindergibs.mdl",
            breaks: CONCRETE_BREAKS,
            hits: CONCRETE_HITS,
            flag: 0x40,
        },
        5 => Material {
            gibs: "models/ceilinggibs.mdl",
            breaks: &["debris/bustceiling.wav"],
            hits: &[],
            flag: 0,
        },
        6 => Material {
            gibs: "models/computergibs.mdl",
            breaks: METAL_BREAKS,
            hits: GLASS_HITS,
            flag: 0x02,
        },
        8 => Material {
            gibs: "models/rockgibs.mdl",
            breaks: CONCRETE_BREAKS,
            hits: CONCRETE_HITS,
            flag: 0x40,
        },
        _ => Material {
            gibs: "",
            breaks: &[],
            hits: &[],
            flag: 0,
        },
    }
}

fn push_coord(m: &mut Vec<u8>, v: f32) {
    m.extend_from_slice(&((v * 8.0) as i16).to_le_bytes());
}

impl Server {
    fn breakable(&self, i: usize) -> Option<&Breakable> {
        match &self.map.ents[i].kind {
            Kind::Breakable(b) => Some(b),
            _ => None,
        }
    }

    fn breakable_mut(&mut self, i: usize) -> Option<&mut Breakable> {
        match &mut self.map.ents[i].kind {
            Kind::Breakable(b) => Some(b),
            _ => None,
        }
    }

    /// Bullets and knife hits on a brush entity.
    pub(super) fn damage_brush(
        &mut self,
        brush: usize,
        amount: f32,
        attacker: Option<usize>,
        at: Vec3,
    ) {
        let Some(i) = self.ent_of_brush(brush) else {
            return;
        };
        if let Some(m) = self.mover_ref(i) {
            if m.kind == MoverKind::Button && m.shootable {
                self.button_shot(i, attacker);
            }
            return;
        }
        let Some(b) = self.breakable(i) else { return };
        if b.broken || b.flags & BREAK_ONLY_TRIGGER != 0 {
            return;
        }
        let kind = b.material;
        if self.random_unit() < 0.5 {
            match kind {
                MATERIAL_COMPUTER => {
                    let mut m = vec![SVC_TEMP_ENTITY, TE_SPARKS];
                    at.iter().for_each(|&v| push_coord(&mut m, v));
                    self.raw_unreliable(&m);
                    let s = if self.random_unit() < 0.5 {
                        "buttons/spark5.wav"
                    } else {
                        "buttons/spark6.wav"
                    };
                    let volume = self.random_float(0.7, 1.0);
                    let n = self.brush_entity_number(brush);
                    self.emit_sound_at(n, at, s, CHAN_VOICE, volume, ATTN_NORM, 100);
                }
                MATERIAL_UNBREAKABLE_GLASS => {
                    let mut m = vec![SVC_TEMP_ENTITY, TE_ARMOR_RICOCHET];
                    at.iter().for_each(|&v| push_coord(&mut m, v));
                    m.push((self.random_float(0.5, 1.5) * 10.0) as u8);
                    self.raw_unreliable(&m);
                }
                _ => {}
            }
        }
        if kind == MATERIAL_UNBREAKABLE_GLASS {
            return;
        }
        let b = self.breakable_mut(i).unwrap();
        b.health -= amount;
        if b.health <= 0.0 {
            self.break_ent(i, true);
        } else {
            self.damage_sound(i);
        }
    }

    fn damage_sound(&mut self, i: usize) {
        let b = self.breakable(i).unwrap();
        let (brush, kind) = (b.brush, b.material);
        let mut hits = material(kind).hits;
        if kind == MATERIAL_COMPUTER && self.random_unit() < 0.5 {
            hits = METAL_HITS;
        }
        if hits.is_empty() {
            return;
        }
        let pick = ((self.random_unit() * hits.len() as f32) as usize).min(hits.len() - 1);
        let pitch = if self.random_unit() < 2.0 / 3.0 {
            100
        } else {
            95 + (self.random_unit() * 34.0) as u8
        };
        let volume = self.random_float(0.75, 1.0);
        let (n, at) = (self.brush_entity_number(brush), self.brush_centre(brush));
        self.emit_sound_at(n, at, hits[pick], CHAN_VOICE, volume, ATTN_NORM, pitch);
    }

    fn break_ent(&mut self, i: usize, by_damage: bool) {
        let b = self.breakable_mut(i).unwrap();
        b.broken = true;
        let (brush, kind, health, magnitude) = (b.brush, b.material, b.health, b.magnitude);
        let gib_override = b.gib_model.clone();
        let mat = material(kind);
        let mut pitch = 95 + (self.random_unit() * 29.0) as u8;
        if pitch > 97 && pitch < 103 {
            pitch = 100;
        }
        let volume = (self.random_float(0.85, 1.0) + health.trunc().abs() / 100.0).min(1.0);
        let (n, centre) = (self.brush_entity_number(brush), self.brush_centre(brush));
        if !mat.breaks.is_empty() {
            let pick =
                ((self.random_unit() * mat.breaks.len() as f32) as usize).min(mat.breaks.len() - 1);
            self.emit_sound_at(
                n,
                centre,
                mat.breaks[pick],
                CHAN_VOICE,
                volume,
                ATTN_NORM,
                pitch,
            );
        }
        let gibs = if gib_override.is_empty() {
            mat.gibs
        } else {
            gib_override.as_str()
        };
        let model = crate::signon::model_index(&self.world, gibs) as i16;
        let w = &self.world.brushes[brush];
        let size = sub(w.maxs, w.mins);
        let (lo, hi) = (add(w.origin, w.mins), add(w.origin, w.maxs));
        if model != 0 {
            let mut m = vec![SVC_TEMP_ENTITY, TE_BREAKMODEL];
            centre
                .iter()
                .chain(&size)
                .chain(&[0.0; 3])
                .for_each(|&v| push_coord(&mut m, v));
            m.push(10);
            m.extend_from_slice(&model.to_le_bytes());
            m.extend_from_slice(&[0, 25, mat.flag]);
            self.raw_unreliable(&m);
        }
        for c in self.clients.iter_mut().flatten() {
            let p = &mut c.player;
            let (plo, phi) = (add(p.origin, p.mins), add(p.origin, p.maxs));
            let on_top = plo[0] <= hi[0]
                && phi[0] >= lo[0]
                && plo[1] <= hi[1]
                && phi[1] >= lo[1]
                && plo[2] <= hi[2] + 8.0
                && phi[2] >= hi[2];
            if on_top && p.on_ground() {
                p.flags &= !goldsrc_physics::movement::FL_ONGROUND;
            }
        }
        self.world.brushes[brush].hidden = true;
        self.use_targets(i, None, UseType::Toggle);
        if by_damage && self.map.ents[i].delay == 0.0 {
            self.map.ents[i].delay = 0.1;
        }
        if magnitude > 0.0 {
            self.brush_explosion(
                [
                    (lo[0] + hi[0]) * 0.5,
                    (lo[1] + hi[1]) * 0.5,
                    (lo[2] + hi[2]) * 0.5,
                ],
                magnitude,
            );
        }
    }

    fn brush_explosion(&mut self, centre: Vec3, magnitude: f32) {
        let mut m = vec![SVC_TEMP_ENTITY, TE_EXPLOSION];
        centre.iter().for_each(|&v| push_coord(&mut m, v));
        let sprite = crate::signon::model_index(&self.world, "sprites/zerogxplode.spr") as i16;
        m.extend_from_slice(&sprite.to_le_bytes());
        m.extend_from_slice(&[((magnitude - 50.0) * 0.6).max(10.0) as u8, 15, 0]);
        self.raw_unreliable(&m);
        let radius = magnitude * 3.5;
        let victims: Vec<(usize, f32)> = self
            .playing()
            .filter(|(_, c)| c.game.alive)
            .map(|(s, c)| (s, length(sub(c.player.origin, centre))))
            .filter(|&(_, d)| d < radius)
            .collect();
        for (slot, d) in victims {
            let damage = magnitude - d * (magnitude / radius);
            if damage > 0.0 {
                self.hurt(
                    slot,
                    &Hit {
                        attacker: None,
                        damage,
                        hitgroup: HitGroup::Generic,
                        armor_ratio: 0.5,
                        weapon: "world",
                        from: centre,
                        bullet: false,
                    },
                );
            }
        }
    }

    fn breakable_touch(&mut self, i: usize, slot: usize) {
        let now = self.game_time();
        let delay = self.map.ents[i].delay;
        let Some(b) = self.breakable(i) else { return };
        if b.broken || b.break_at.is_some() || b.flags & BREAK_ONLY_TRIGGER != 0 {
            return;
        }
        let (flags, health, brush) = (b.flags, b.health, b.brush);
        let p = self.clients[slot].as_ref().unwrap().player.clone();
        if flags & BREAK_TOUCH != 0 {
            let dmg = length(p.velocity) * 0.01;
            if dmg >= health {
                let at = self.brush_centre(brush);
                self.damage_brush(brush, dmg, Some(slot), at);
                self.hurt(
                    slot,
                    &Hit {
                        attacker: None,
                        damage: dmg / 4.0,
                        hitgroup: HitGroup::Generic,
                        armor_ratio: 0.5,
                        weapon: "world",
                        from: at,
                        bullet: false,
                    },
                );
                return;
            }
        }
        let top = self.world.brushes[brush].origin[2] + self.world.brushes[brush].maxs[2];
        if flags & BREAK_PRESSURE != 0 && p.origin[2] + p.mins[2] >= top - 2.0 {
            self.damage_sound(i);
            let wait = if delay == 0.0 { 0.1 } else { delay };
            self.breakable_mut(i).unwrap().break_at = Some(now + wait);
        }
    }

    /// A thrown grenade ran into physent `physent`: see-through breakables shatter.
    pub(super) fn grenade_touch(&mut self, physent: usize) {
        let Some(brush) = physent
            .checked_sub(1)
            .and_then(|k| self.world.physent_brushes().nth(k))
        else {
            return;
        };
        let Some(i) = self.ent_of_brush(brush) else {
            return;
        };
        let see_through = self.world.brushes[brush].rendermode != 0;
        if let Some(b) = self.breakable(i)
            && !b.broken
            && b.flags & BREAK_ONLY_TRIGGER == 0
            && see_through
        {
            self.break_ent(i, false);
        }
    }

    fn button_shot(&mut self, i: usize, attacker: Option<usize>) {
        let m = self.mover(i).unwrap();
        let stay = m.wait == -1.0;
        let toggle = m.flags & BUTTON_TOGGLE != 0;
        match m.state {
            Toggle::Bottom => {
                m.activator = attacker;
                self.button_activate(i);
            }
            Toggle::Top if toggle && !stay => {
                m.activator = attacker;
                let s = m.press_sound;
                self.mover_sound(i, s, CHAN_VOICE, 1.0);
                self.button_return(i);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::test_map_server as server;

    fn run(server: &mut Server, seconds: f32) {
        let steps = (seconds / 0.01) as usize;
        for _ in 0..steps {
            server.map_tick(0.01);
        }
    }

    #[test]
    fn nuke_glass_doors_open_and_close() {
        let Some(mut server) = server("de_nuke") else {
            return;
        };
        let i = server
            .map
            .ents
            .iter()
            .position(|e| e.targetname.starts_with("GlassDoor") && matches!(e.kind, Kind::Mover(_)))
            .expect("a glass door");
        let brush = server.mover_ref(i).unwrap().brush;
        let closed = server.world.brushes[brush].origin;
        let name = server.map.ents[i].targetname.clone();
        server.fire_targets(&name, None, UseType::Toggle);
        run(&mut server, 3.0);
        let open = server.world.brushes[brush].origin;
        assert!(length(sub(open, closed)) > 16.0, "{closed:?} -> {open:?}");
        assert_eq!(server.mover_ref(i).unwrap().state, Toggle::Top);
        let wait = server.mover_ref(i).unwrap().wait;
        run(&mut server, wait + 3.0);
        assert_eq!(server.world.brushes[brush].origin, closed);
        assert_eq!(server.mover_ref(i).unwrap().state, Toggle::Bottom);
    }

    #[test]
    fn rotating_door_swings_by_its_distance() {
        let Some(mut server) = server("cs_militia") else {
            return;
        };
        let i = server
            .map
            .ents
            .iter()
            .position(
                |e| matches!(&e.kind, Kind::Mover(m) if m.rotating && m.kind == MoverKind::Door),
            )
            .expect("a rotating door");
        let m = server.mover_ref(i).unwrap().clone();
        server.door_use(i, None);
        let travel = length(sub(m.angle2, m.angle1)) / m.speed;
        run(&mut server, travel + 0.05);
        assert_eq!(server.mover_ref(i).unwrap().state, Toggle::Top);
        assert_eq!(server.world.brushes[m.brush].angles, m.angle2);
    }

    #[test]
    fn managers_fire_in_delay_order() {
        let e = Entity {
            pairs: vec![
                ("classname".into(), "multi_manager".into()),
                ("targetname".into(), "mm".into()),
                ("b".into(), "2".into()),
                ("a#1".into(), "0.5".into()),
                ("a#2".into(), "1".into()),
            ],
        };
        let names: Vec<String> = manager_entries(&e).into_iter().map(|(n, _)| n).collect();
        assert_eq!(names, ["a", "a", "b"]);
    }

    fn breakables(server: &Server) -> Vec<usize> {
        (0..server.map.ents.len())
            .filter(|&i| {
                server.breakable(i).is_some_and(|b| {
                    b.flags & BREAK_ONLY_TRIGGER == 0 && b.material != MATERIAL_UNBREAKABLE_GLASS
                })
            })
            .collect()
    }

    #[test]
    fn breakables_break_and_come_back() {
        let Some(mut server) = server("de_chateau") else {
            return;
        };
        let list = breakables(&server);
        assert!(!list.is_empty());
        let i = list[0];
        let b = server.breakable(i).unwrap().clone();
        let solid_before = server.world.physent_brushes().any(|x| x == b.brush);
        assert!(solid_before);
        let at = server.brush_centre(b.brush);
        server.damage_brush(b.brush, b.health + 1.0, None, at);
        assert!(server.breakable(i).unwrap().broken);
        assert!(server.world.brushes[b.brush].hidden);
        assert!(!server.world.physent_brushes().any(|x| x == b.brush));
        server.map_round_restart();
        assert!(!server.breakable(i).unwrap().broken);
        assert!(!server.world.brushes[b.brush].hidden);
        assert_eq!(server.breakable(i).unwrap().health, b.spawn_health);
    }

    #[test]
    fn dust2_crates_go_off_with_the_bomb_site() {
        let Some(mut server) = server("de_dust2") else {
            return;
        };
        let crates: Vec<usize> = (0..server.map.ents.len())
            .filter(|&i| server.map.ents[i].targetname == "tgt_b")
            .collect();
        assert!(!crates.is_empty());
        let target = server
            .world
            .bomb_zones
            .iter()
            .filter_map(|z| z.entity)
            .filter_map(|e| server.world.entities[e].get("target"))
            .find(|t| *t == "tgt_b")
            .map(str::to_string)
            .expect("site B targets tgt_b");
        server.fire_targets(&target, None, UseType::Toggle);
        assert!(crates.iter().all(|&i| server.breakable(i).unwrap().broken));
    }

    #[test]
    fn weak_hits_only_scratch() {
        let Some(mut server) = server("de_chateau") else {
            return;
        };
        let i = breakables(&server)
            .into_iter()
            .find(|&i| server.breakable(i).unwrap().health > 10.0)
            .expect("a sturdy breakable");
        let b = server.breakable(i).unwrap().clone();
        let at = server.brush_centre(b.brush);
        server.damage_brush(b.brush, 5.0, None, at);
        let after = server.breakable(i).unwrap();
        assert!(!after.broken);
        assert_eq!(after.health, b.health - 5.0);
    }

    #[test]
    fn named_breakables_break_when_fired() {
        let Some(mut server) = server("de_survivor") else {
            return;
        };
        let Some(i) = (0..server.map.ents.len()).find(|&i| {
            !server.map.ents[i].targetname.is_empty()
                && server
                    .breakable(i)
                    .is_some_and(|b| b.material != MATERIAL_UNBREAKABLE_GLASS)
        }) else {
            return;
        };
        let name = server.map.ents[i].targetname.clone();
        server.fire_targets(&name, None, UseType::Toggle);
        assert!(server.breakable(i).unwrap().broken);
    }
}
