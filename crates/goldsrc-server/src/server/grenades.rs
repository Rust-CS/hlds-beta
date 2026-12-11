//! Thrown grenades: bounce physics, the fuse, and what each kind does when
//! it goes off.

use goldsrc_physics::{
    Ignore, PM_NORMAL, PlayerHull, PlayerHulls, Vec3, angle_vectors, player_trace,
};

use super::Server;
use super::combat::{Hit, HitGroup};
use crate::client::Stage;
use crate::signon::{self, ItemView};
use crate::usermsg::{Print, UserMsg, send_audio, text_msg};
use crate::weapons::table::{FLASHBANG, HEGRENADE, SMOKEGRENADE, weapon};
use crate::weapons::{CHAN_WEAPON, EventArgs};

const CHAN_VOICE: u8 = 2;
const FUSE: f32 = 1.5;
const THINK: f32 = 0.1;
pub(super) const MAX_GRENADES: usize = 32;
const HE_RADIUS: f32 = 350.0;
const HE_DAMAGE: f32 = 100.0;
const FLASH_RADIUS: f32 = 1500.0;
const SMOKE_PUFFS: u32 = 21;

const SVC_TEMP_ENTITY: u8 = 23;
const TE_EXPLOSION: u8 = 3;
const TE_SMOKE: u8 = 5;
const TE_PLAYERATTACHMENT: u8 = 124;

#[derive(Debug, Clone, PartialEq)]
enum Stage2 {
    Flying,
    /// Fuse ran out: goes off at the next think.
    Armed,
    /// Exploded; the smoke puff follows at `at`.
    Fading {
        at: f32,
    },
    Smoking {
        light: bool,
        origin: Vec3,
        puffs: u32,
        turn: f32,
    },
}

#[derive(Debug, Clone)]
pub struct Grenade {
    kind: u8,
    owner: usize,
    origin: Vec3,
    velocity: Vec3,
    angles: Vec3,
    gravity: f32,
    friction: f32,
    on_ground: bool,
    bounces: u32,
    sequence: i32,
    framerate: f32,
    detonate_at: f32,
    next_think: f32,
    stage: Stage2,
}

fn coord(m: &mut Vec<u8>, v: f32) {
    m.extend_from_slice(&((v * 8.0) as i16).to_le_bytes());
}

fn length(v: Vec3) -> f32 {
    v.iter().map(|x| x * x).sum::<f32>().sqrt()
}

fn distance(a: Vec3, b: Vec3) -> f32 {
    length(std::array::from_fn(|i| a[i] - b[i]))
}

impl Server {
    pub(super) fn random_float(&mut self, lo: f32, hi: f32) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        lo + (self.rng % 65536) as f32 / 65536.0 * (hi - lo)
    }

    pub(super) fn first_grenade_entity(&self) -> usize {
        self.first_item_entity() + super::items::MAX_ITEMS
    }

    pub(super) fn grenade_views(&self) -> Vec<ItemView> {
        let first = self.first_grenade_entity();
        self.grenades
            .iter()
            .enumerate()
            .filter_map(|(i, g)| {
                let g = g.as_ref()?;
                if !matches!(
                    g.stage,
                    Stage2::Flying | Stage2::Armed | Stage2::Smoking { .. }
                ) {
                    return None;
                }
                let w = weapon(g.kind)?;
                Some(ItemView {
                    num: first + i,
                    modelindex: signon::model_index(
                        &self.world,
                        &format!("models/w_{}.mdl", w.model),
                    ),
                    origin: g.origin,
                    angles: g.angles,
                    movetype: signon::MOVETYPE_BOUNCE,
                    solid: signon::SOLID_BBOX,
                    sequence: g.sequence,
                    framerate: g.framerate,
                    owner: g.owner + 1,
                    ..Default::default()
                })
            })
            .collect()
    }

    pub(super) fn clear_grenades(&mut self) {
        self.grenades.clear();
    }

    pub(super) fn throw_grenade(&mut self, owner: usize, kind: u8, src: Vec3, velocity: Vec3) {
        self.fire_in_the_hole(owner);
        self.launch_grenade(owner, kind, src, velocity);
    }

    /// Dying with the pin pulled lets the grenade fall where the player stood.
    pub(super) fn drop_live_grenade(&mut self, slot: usize) {
        let Some(c) = self.clients[slot].as_ref() else {
            return;
        };
        let Some(id) = c
            .weapons
            .active
            .filter(|&id| crate::weapons::grenade::is_grenade(id))
        else {
            return;
        };
        let held = c
            .last_command
            .is_some_and(|cmd| cmd.buttons & goldsrc_physics::movement::IN_ATTACK != 0);
        let ammo = crate::weapons::table::weapon(id).unwrap().ammo;
        if !held || c.weapons.reserve(ammo) <= 0 {
            return;
        }
        let p = &c.player;
        let src = std::array::from_fn(|i| p.origin[i] + p.view_ofs[i]);
        let velocity = p.angles;
        self.launch_grenade(slot, id, src, velocity);
    }

    fn launch_grenade(&mut self, owner: usize, kind: u8, src: Vec3, velocity: Vec3) {
        let now = self.game_time();
        let angles = self.clients[owner]
            .as_ref()
            .map_or([0.0; 3], |c| c.player.angles);
        let (gravity, friction) = if kind == HEGRENADE {
            (0.55, 0.7)
        } else {
            (0.5, 0.8)
        };
        let sequence = 3 + (self.random_float(0.0, 4.0) as i32).min(3);
        let g = Grenade {
            kind,
            owner,
            origin: src,
            velocity,
            angles,
            gravity,
            friction,
            on_ground: false,
            bounces: 0,
            sequence,
            framerate: 1.0,
            detonate_at: now + FUSE,
            next_think: now + THINK,
            stage: Stage2::Flying,
        };
        match self.grenades.iter().position(Option::is_none) {
            Some(i) => self.grenades[i] = Some(g),
            None if self.grenades.len() < MAX_GRENADES => self.grenades.push(Some(g)),
            None => {}
        }
    }

    fn fire_in_the_hole(&mut self, owner: usize) {
        let Some(c) = self.clients[owner].as_ref() else {
            return;
        };
        let (team, name) = (c.game.team, c.name.clone());
        let entity = owner as u8 + 1;
        let audio = send_audio(entity, "%!MRAD_FIREINHOLE", 100);
        let text = text_msg(
            Print::Radio,
            "#Game_radio",
            &[&entity.to_string(), &name, "#Fire_in_the_hole"],
        );
        let mut icon = vec![SVC_TEMP_ENTITY, TE_PLAYERATTACHMENT, entity];
        coord(&mut icon, 35.0);
        let radio = signon::model_index(&self.world, "sprites/radio.spr") as i16;
        icon.extend_from_slice(&radio.to_le_bytes());
        icon.extend_from_slice(&15i16.to_le_bytes());
        let mates: Vec<usize> = self
            .playing()
            .filter(|(_, c)| c.game.team == team)
            .map(|(i, _)| i)
            .collect();
        for mate in mates {
            self.send_to(mate, &audio);
            self.send_to(mate, &text);
            if let Some(c) = self.clients[mate].as_mut().filter(|c| c.receives_game_packets()) {
                c.unreliable.extend_from_slice(&icon);
            }
        }
    }

    fn temp_entity(&mut self, payload: &[u8]) {
        for c in self.clients.iter_mut().flatten() {
            if c.receives_game_packets() {
                c.unreliable.push(SVC_TEMP_ENTITY);
                c.unreliable.extend_from_slice(payload);
            }
        }
    }

    fn explosion(&mut self, at: Vec3, sprite: &str, scale: u8, framerate: u8) {
        let mut m = vec![TE_EXPLOSION];
        for v in at {
            coord(&mut m, v);
        }
        let index = signon::model_index(&self.world, sprite) as i16;
        m.extend_from_slice(&index.to_le_bytes());
        m.extend_from_slice(&[scale, framerate, 0]);
        self.temp_entity(&m);
    }

    pub(super) fn puff(&mut self, at: Vec3, scale: u8, framerate: u8) {
        let mut m = vec![TE_SMOKE];
        for v in at {
            coord(&mut m, v);
        }
        let index = signon::model_index(&self.world, "sprites/steam1.spr") as i16;
        m.extend_from_slice(&index.to_le_bytes());
        m.extend_from_slice(&[scale, framerate]);
        self.temp_entity(&m);
    }

    pub(super) fn trace_point(&self, start: Vec3, end: Vec3) -> goldsrc_physics::Trace {
        let physents = self.world.physents();
        player_trace(
            &physents,
            &PlayerHulls::default(),
            PlayerHull::Point,
            start,
            end,
            PM_NORMAL,
            Ignore::None,
        )
    }

    pub(super) fn grenades_tick(&mut self, dt: f32) {
        let now = self.game_time();
        let gravity = self.world.move_vars.gravity;
        for i in 0..self.grenades.len() {
            let Some(mut g) = self.grenades[i].take() else {
                continue;
            };
            if !matches!(g.stage, Stage2::Fading { .. }) {
                self.grenade_move(&mut g, gravity, dt);
            }
            let keep = if now >= g.next_think {
                g.next_think += if matches!(g.stage, Stage2::Smoking { .. }) {
                    1.0
                } else {
                    THINK
                };
                self.grenade_think(i, &mut g, now)
            } else {
                true
            };
            if keep {
                self.grenades[i] = Some(g);
            }
        }
    }

    fn grenade_move(&mut self, g: &mut Grenade, gravity: f32, dt: f32) {
        if g.on_ground && g.velocity == [0.0; 3] {
            return;
        }
        g.velocity[2] -= g.gravity * gravity * dt;
        let end = std::array::from_fn(|i| g.origin[i] + g.velocity[i] * dt);
        let tr = self.trace_point(g.origin, end);
        if tr.allsolid {
            g.velocity = [0.0; 3];
            g.on_ground = true;
            return;
        }
        g.origin = tr.endpos;
        if tr.fraction >= 1.0 {
            g.on_ground = false;
            return;
        }
        if let Some(e) = tr.ent.filter(|&e| e > 0) {
            self.grenade_touch(e);
        }
        self.bounce_touch(g);
        let n = tr.plane.normal;
        let backoff = 2.0 - g.friction;
        let into = (0..3).map(|i| g.velocity[i] * n[i]).sum::<f32>() * backoff;
        for (v, n) in g.velocity.iter_mut().zip(n) {
            *v -= n * into;
            if v.abs() < 0.1 {
                *v = 0.0;
            }
        }
        if n[2] > 0.7 {
            if g.velocity[2] < gravity * dt {
                g.on_ground = true;
                g.velocity[2] = 0.0;
            }
            if g.velocity.iter().map(|x| x * x).sum::<f32>() < 900.0 {
                g.on_ground = true;
                g.velocity = [0.0; 3];
            }
        }
    }

    fn bounce_touch(&mut self, g: &mut Grenade) {
        if g.on_ground {
            for v in &mut g.velocity {
                *v *= 0.8;
            }
            g.sequence = 1;
        } else {
            if g.bounces < 5 {
                let sample = if g.kind == HEGRENADE {
                    "weapons/he_bounce-1.wav"
                } else {
                    [
                        "weapons/grenade_hit1.wav",
                        "weapons/grenade_hit2.wav",
                        "weapons/grenade_hit3.wav",
                    ][self.random_float(0.0, 2.99) as usize]
                };
                self.emit_sound_at(0, g.origin, sample, CHAN_VOICE, 0.25, 0.8, 100);
            }
            if g.bounces >= 10 {
                g.on_ground = true;
                g.velocity = [0.0; 3];
            }
            g.bounces += 1;
        }
        let rate = length(g.velocity) / 200.0;
        g.framerate = if rate > 1.0 {
            1.0
        } else if rate < 0.5 {
            0.0
        } else {
            rate
        };
    }

    /// Returns false once the grenade is gone.
    fn grenade_think(&mut self, index: usize, g: &mut Grenade, now: f32) -> bool {
        if g.origin.iter().any(|v| v.abs() >= 4096.0) {
            return false;
        }
        match g.stage.clone() {
            Stage2::Flying => {
                if now >= g.detonate_at && (g.kind != SMOKEGRENADE || g.on_ground) {
                    g.stage = Stage2::Armed;
                }
                if g.kind == SMOKEGRENADE && g.on_ground {
                    for v in &mut g.velocity {
                        *v *= 0.95;
                    }
                }
                true
            }
            Stage2::Armed => {
                match g.kind {
                    HEGRENADE => self.he_explode(g, now),
                    FLASHBANG => self.flash_explode(g, now),
                    _ => self.smoke_start(index, g),
                }
                true
            }
            Stage2::Fading { at } => {
                if now < at {
                    return true;
                }
                let (scale, rate) = if g.kind == HEGRENADE {
                    (35 + self.random_float(0.0, 10.0) as u8, 5)
                } else {
                    (25, 6)
                };
                let z = if g.kind == HEGRENADE { -5.0 } else { 0.0 };
                self.puff([g.origin[0], g.origin[1], g.origin[2] + z], scale, rate);
                false
            }
            Stage2::Smoking {
                light,
                origin,
                puffs,
                turn,
            } => {
                if puffs > SMOKE_PUFFS {
                    return false;
                }
                let [fwd, ..] = angle_vectors(g.angles);
                let len = self.random_float(3.0, 8.0);
                let (s, c) = turn.to_radians().sin_cos();
                let (x, y) = (fwd[0] * len, fwd[1] * len);
                let interval = self.random_float(1.5, 3.5) * 100.0;
                let args = EventArgs {
                    origin: g.origin,
                    angles: origin,
                    fparam1: x * c - y * s,
                    fparam2: x * s + y * c,
                    iparam1: interval as i32,
                    iparam2: 4,
                    bparam1: light,
                    bparam2: false,
                };
                self.world_event("events/createsmoke.sc", args);
                g.stage = Stage2::Smoking {
                    light,
                    origin,
                    puffs: puffs + 1,
                    turn: (turn + 30.0) % 360.0,
                };
                true
            }
        }
    }

    /// Where the blast sits: pulled out of the surface under the grenade.
    /// A random scorch mark on whatever is just below `at`.
    pub(super) fn scorch(&mut self, at: Vec3) {
        let tr = self.trace_point([at[0], at[1], at[2] + 8.0], [at[0], at[1], at[2] - 32.0]);
        if tr.fraction >= 1.0 {
            return;
        }
        let name = if self.random_float(0.0, 1.0) < 0.5 {
            "{scorch1"
        } else {
            "{scorch2"
        };
        let Some(index) = self
            .world
            .decals
            .iter()
            .position(|(n, _)| n.eq_ignore_ascii_case(name))
        else {
            return;
        };
        let entity = match tr.ent {
            None | Some(0) => 0,
            Some(e) => match self.world.physent_brushes().nth(e - 1) {
                Some(brush) => self.brush_entity_number(brush),
                None => return,
            },
        };
        let high = index > 255;
        let kind = match (entity == 0, high) {
            (true, false) => 116,
            (true, true) => 117,
            (false, false) => 104,
            (false, true) => 118,
        };
        let mut m = vec![23, kind];
        for v in tr.endpos {
            m.extend_from_slice(&((v * 8.0) as i16).to_le_bytes());
        }
        m.push((index % 256) as u8);
        if entity != 0 {
            m.extend_from_slice(&(entity as i16).to_le_bytes());
        }
        self.raw_unreliable(&m);
    }

    fn blast_origin(&self, g: &Grenade, pull: f32) -> Vec3 {
        let start = [g.origin[0], g.origin[1], g.origin[2] + 8.0];
        let end = [g.origin[0], g.origin[1], g.origin[2] - 32.0];
        let tr = self.trace_point(start, end);
        if tr.fraction < 1.0 {
            std::array::from_fn(|i| tr.endpos[i] + tr.plane.normal[i] * pull)
        } else {
            g.origin
        }
    }

    fn he_explode(&mut self, g: &mut Grenade, now: f32) {
        self.scorch(g.origin);
        let o = self.blast_origin(g, (HE_DAMAGE - 24.0) * 0.6);
        g.origin = o;
        self.explosion([o[0], o[1], o[2] + 20.0], "sprites/fexplo.spr", 25, 30);
        let jitter = [
            o[0] + self.random_float(-64.0, 64.0),
            o[1] + self.random_float(-64.0, 64.0),
            o[2] + self.random_float(30.0, 35.0),
        ];
        self.explosion(jitter, "sprites/eexplo.spr", 30, 30);
        let src = [o[0], o[1], o[2] + 1.0];
        let victims: Vec<(usize, f32)> = self
            .clients
            .iter()
            .enumerate()
            .filter_map(|(slot, c)| {
                let p = &c.as_ref().filter(|c| c.game.alive)?.player;
                let nearest: Vec3 = std::array::from_fn(|i| {
                    src[i].clamp(p.origin[i] + p.mins[i], p.origin[i] + p.maxs[i])
                });
                (distance(src, nearest) <= HE_RADIUS).then(|| (slot, distance(src, p.origin)))
            })
            .collect();
        self.hostages_blast(src, HE_DAMAGE, HE_RADIUS, Some(g.owner));
        for (victim, d) in victims {
            let damage = HE_DAMAGE - d * (HE_DAMAGE / HE_RADIUS);
            if damage <= 0.0 {
                continue;
            }
            self.hurt(
                victim,
                &Hit {
                    attacker: Some(g.owner),
                    damage,
                    hitgroup: HitGroup::Generic,
                    armor_ratio: 0.5,
                    weapon: "grenade",
                    from: o,
                    bullet: false,
                },
            );
        }
        let debris = [
            "weapons/debris1.wav",
            "weapons/debris2.wav",
            "weapons/debris3.wav",
        ][self.random_float(0.0, 2.99) as usize];
        self.emit_sound_at(0, o, debris, CHAN_VOICE, 0.55, 0.8, 100);
        g.velocity = [0.0; 3];
        g.stage = Stage2::Fading { at: now + 0.55 };
    }

    fn flash_explode(&mut self, g: &mut Grenade, now: f32) {
        self.scorch(g.origin);
        let o = self.blast_origin(g, (35.0 - 24.0) * 0.6);
        g.origin = o;
        let src = [o[0], o[1], o[2] + 1.0];
        let players: Vec<usize> = self
            .clients
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                c.as_ref()
                    .is_some_and(|c| c.game.alive && c.stage == Stage::InGame)
            })
            .map(|(i, _)| i)
            .collect();
        for slot in players {
            let p = self.clients[slot].as_ref().unwrap().player.clone();
            let k = self.random_float(0.5, 1.1);
            let spot: Vec3 = std::array::from_fn(|i| p.origin[i] + p.view_ofs[i] * k);
            if distance(src, spot) > FLASH_RADIUS {
                continue;
            }
            let tr = self.trace_point(src, spot);
            if tr.fraction < 1.0 {
                continue;
            }
            let a = (4.0 - distance(src, spot) * 4.0 / FLASH_RADIUS).max(0.0);
            let [fwd, ..] = angle_vectors(p.v_angle);
            let eye: Vec3 = std::array::from_fn(|i| p.origin[i] + p.view_ofs[i]);
            let dot: f32 = (0..3).map(|i| (src[i] - eye[i]) * fwd[i]).sum();
            let (alpha, mut fade, mut hold) = if dot < 0.0 {
                (200u8, a * 1.75, a / 3.5)
            } else {
                (255u8, a * 3.0, a / 1.5)
            };
            let mut alpha = alpha;
            let c = self.clients[slot].as_mut().unwrap();
            let b = c.blind;
            let remaining = b.start + b.hold - now;
            if remaining > 0.0 && alpha == 255 {
                hold += remaining;
            }
            if b.start != 0.0 && b.fade != 0.0 && b.start + b.fade + b.hold > now {
                fade = fade.max(b.fade);
                alpha = alpha.max(b.alpha);
            }
            c.blind = crate::client::Blind {
                start: now,
                hold,
                fade,
                alpha,
            };
            let msg = UserMsg::new("ScreenFade")
                .short((fade * 4096.0).min(65535.0) as u16 as i16)
                .short((hold * 4096.0).min(65535.0) as u16 as i16)
                .short(0)
                .byte(255)
                .byte(255)
                .byte(255)
                .byte(alpha)
                .finish();
            self.send_to(slot, &msg);
        }
        let sample = ["weapons/flashbang-1.wav", "weapons/flashbang-2.wav"]
            [self.random_float(0.0, 1.99) as usize];
        self.emit_sound_at(0, o, sample, CHAN_VOICE, 0.55, 0.8, 100);
        g.velocity = [0.0; 3];
        g.stage = Stage2::Fading { at: now + 0.3 };
    }

    fn smoke_start(&mut self, index: usize, g: &mut Grenade) {
        self.emit_sound_at(
            0,
            g.origin,
            "weapons/sg_explode.wav",
            CHAN_WEAPON,
            1.0,
            0.8,
            100,
        );
        let light = self.grenades.iter().enumerate().any(|(i, other)| {
            i != index
                && other.as_ref().is_some_and(|o| {
                    matches!(o.stage, Stage2::Smoking { .. })
                        && distance(o.origin, g.origin) < 250.0
                })
        });
        let args = EventArgs {
            origin: g.origin,
            iparam2: 1,
            bparam1: light,
            ..Default::default()
        };
        self.world_event("events/createsmoke.sc", args);
        g.velocity = [
            self.random_float(-175.0, 175.0),
            self.random_float(-175.0, 175.0),
            self.random_float(250.0, 350.0),
        ];
        g.on_ground = false;
        g.next_think = self.game_time() + THINK;
        g.stage = Stage2::Smoking {
            light,
            origin: g.origin,
            puffs: 0,
            turn: 0.0,
        };
    }

    fn world_event(&mut self, name: &str, args: EventArgs) {
        let event = signon::GameEvent {
            index: signon::event_index(name),
            invoker: 0,
            args,
        };
        for c in self.clients.iter_mut().flatten() {
            if c.receives_game_packets() && c.events.len() < 64 {
                c.events.push(event);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Config;

    #[test]
    fn he_grenade_lands_and_goes_off() {
        let home = std::env::var("HOME").unwrap_or_default();
        let base = std::path::Path::new(&home).join(".steam/steam/steamapps/common/Half-Life");
        if !base.join("cstrike/maps/de_dust2.bsp").exists() {
            return;
        }
        let mut cfg = Config::default();
        cfg.server.address = "127.0.0.1:0".parse().unwrap();
        cfg.server.base_dir = base;
        cfg.maps.start = "de_dust2".into();
        let mut server = Server::bind(cfg).unwrap();
        let spawn = server.world.spawns[0].origin;
        server.throw_grenade(
            0,
            HEGRENADE,
            [spawn[0], spawn[1], spawn[2] + 20.0],
            [200.0, 0.0, 200.0],
        );
        let mut landed = false;
        let mut exploded = false;
        for _ in 0..300 {
            std::thread::sleep(std::time::Duration::from_millis(10));
            server.grenades_tick(0.01);
            match server.grenades.first().and_then(|g| g.as_ref()) {
                Some(g) => {
                    landed |= g.bounces > 0;
                    exploded |= matches!(g.stage, Stage2::Fading { .. });
                }
                None => break,
            }
        }
        assert!(landed && exploded);
        assert!(
            server.grenades.iter().all(Option::is_none),
            "removed after the smoke puff"
        );
    }
}
