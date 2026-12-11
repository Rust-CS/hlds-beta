//! The bomb scenario on maps with bomb targets: who carries the C4, the
//! planted bomb's beeps and blinks, defusing, and the explosion.

use goldsrc_physics::{Vec3, angle_vectors};

use super::Server;
use super::combat::{Hit, HitGroup};
use crate::client::Stage;
use crate::game::Team;
use crate::signon::{self, ItemView};
use crate::usermsg::{self, Print, UserMsg};
use crate::weapons::table::C4;
use crate::weapons::{CHAN_ITEM, CHAN_WEAPON};

const CHAN_VOICE: u8 = 2;
const THINK: f32 = 0.12;
const BOMB_DAMAGE: f32 = 500.0;
const BOMB_RADIUS: f32 = 1750.0;
const USE_RANGE: f32 = 64.0;
const DEFUSE_GRACE: f32 = 0.5;
const BEEPS: [(&str, f32); 5] = [
    ("weapons/c4_beep1.wav", 1.5),
    ("weapons/c4_beep2.wav", 1.0),
    ("weapons/c4_beep3.wav", 0.8),
    ("weapons/c4_beep4.wav", 0.5),
    ("weapons/c4_beep5.wav", 0.2),
];
/// The weapon name of a bomb kill: these deaths are not scored.
pub const BOMB_KILL: &str = "c4";

const SVC_TEMP_ENTITY: u8 = 23;
const TE_SPRITE: u8 = 17;
const TE_GLOWSPRITE: u8 = 23;

#[derive(Debug, Clone)]
pub struct Bomb {
    origin: Vec3,
    site_target: String,
    planter: usize,
    explode_at: f32,
    interval: f32,
    next_step: f32,
    step: usize,
    next_beep: f32,
    next_blink: f32,
    next_think: f32,
    defuser: Option<usize>,
    defuse_done: f32,
    defuse_deadline: f32,
    exploded: bool,
}

#[derive(Debug, Default)]
pub struct BombState {
    pub planted: Option<Bomb>,
    /// Round-robin pick of the next carrier.
    next_carrier: usize,
}

fn coord(m: &mut Vec<u8>, v: f32) {
    m.extend_from_slice(&((v * 8.0) as i16).to_le_bytes());
}

fn distance(a: Vec3, b: Vec3) -> f32 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt()
}

impl Server {
    pub(super) fn bomb_map(&self) -> bool {
        !self.world.bomb_zones.is_empty()
    }

    pub(super) fn bomb_planted(&self) -> bool {
        self.bomb.planted.as_ref().is_some_and(|b| !b.exploded)
    }

    fn carrier(&self, slot: usize) -> bool {
        self.clients[slot]
            .as_ref()
            .is_some_and(|c| c.weapons.has(C4))
    }

    /// ScoreAttrib flags of `slot` as `viewer` sees them; only Ts see the bomb.
    pub(super) fn attrib_for(&self, slot: usize, viewer: usize) -> u8 {
        let Some(c) = self.clients[slot].as_ref() else {
            return 0;
        };
        let mut flags = if c.game.alive {
            0
        } else {
            usermsg::ATTRIB_DEAD
        };
        let viewer_t = self.clients[viewer]
            .as_ref()
            .is_some_and(|v| v.game.team == Team::Terrorist);
        if c.weapons.has(C4) && viewer_t {
            flags |= usermsg::ATTRIB_BOMB;
        }
        flags
    }

    fn broadcast_attrib(&mut self, slot: usize) {
        for viewer in 0..self.clients.len() {
            if self.clients[viewer]
                .as_ref()
                .is_some_and(|c| c.stage == Stage::InGame)
            {
                let msg = usermsg::score_attrib(slot, self.attrib_for(slot, viewer));
                self.send_to(viewer, &msg);
            }
        }
    }

    fn c4_icon(&mut self, slot: usize, state: u8) {
        let mut m = UserMsg::new("StatusIcon").byte(state).string("c4");
        if state != 0 {
            m = m.byte(0).byte(160).byte(0);
        }
        self.send_to(slot, &m.finish());
    }

    /// Round start on bomb maps: take every bomb back and hand out a new one.
    pub(super) fn bomb_round_start(&mut self) {
        self.bomb.planted = None;
        let time = self.game_time();
        for slot in 0..self.clients.len() {
            if self.carrier(slot) {
                self.clients[slot]
                    .as_mut()
                    .unwrap()
                    .weapons
                    .remove(C4, time);
                self.c4_icon(slot, 0);
            }
            if let Some(c) = self.clients[slot].as_mut() {
                c.game.defusing = false;
                c.game.in_bomb_zone = false;
            }
        }
        if !self.bomb_map() {
            return;
        }
        let mut msg = usermsg::empty("BombPickup");
        msg.extend(usermsg::empty("ShowTimer"));
        self.broadcast(&msg, None);
        let ts: Vec<usize> = self
            .playing()
            .filter(|(_, c)| c.game.team == Team::Terrorist && c.game.alive)
            .map(|(i, _)| i)
            .collect();
        if ts.is_empty() {
            return;
        }
        self.bomb.next_carrier += 1;
        if self.bomb.next_carrier > ts.len() {
            self.bomb.next_carrier = 1;
        }
        self.make_bomber(ts[self.bomb.next_carrier - 1]);
    }

    fn make_bomber(&mut self, slot: usize) {
        let time = self.game_time();
        let c = self.clients[slot].as_mut().unwrap();
        c.weapons.add_ammo(14, 1);
        c.weapons.give(C4, time, false);
        self.send_to(slot, &usermsg::byte_msg("WeapPickup", C4));
        self.c4_icon(slot, 1);
        self.broadcast_attrib(slot);
        let hint = UserMsg::new("HudTextPro")
            .string("#Hint_you_have_the_bomb")
            .byte(1)
            .finish();
        self.send_to(slot, &hint);
    }

    /// Flashes the C4 icon while the carrier stands in a bomb zone.
    pub(super) fn update_bomb_zones(&mut self) {
        for slot in 0..self.clients.len() {
            let Some(c) = self.clients[slot]
                .as_ref()
                .filter(|c| c.stage == Stage::InGame)
            else {
                continue;
            };
            let carrier = c.weapons.has(C4);
            let inside = c.game.alive
                && carrier
                && self
                    .world
                    .bomb_zones
                    .iter()
                    .any(|z| z.contains(c.player.origin));
            if inside != c.game.in_bomb_zone {
                self.clients[slot].as_mut().unwrap().game.in_bomb_zone = inside;
                self.c4_icon(slot, if inside { 2 } else { 1 });
            }
        }
    }

    pub(super) fn bomb_dropped(&mut self, slot: usize, at: Vec3) {
        let name = self.clients[slot]
            .as_ref()
            .map(|c| c.name.clone())
            .unwrap_or_default();
        if let Some(c) = self.clients[slot].as_mut() {
            c.game.in_bomb_zone = false;
        }
        self.c4_icon(slot, 0);
        self.send_to(slot, &UserMsg::new("BarTime").short(0).finish());
        self.broadcast_attrib(slot);
        let mut msg = usermsg::text_msg(Print::Center, "#Game_bomb_drop", &[&name]);
        let mut radar = UserMsg::new("BombDrop");
        for v in at {
            radar = radar.coord(v);
        }
        msg.extend(radar.byte(0).finish());
        self.send_to_alive_ts(&msg, None);
    }

    pub(super) fn bomb_picked_up(&mut self, slot: usize) {
        let name = self.clients[slot]
            .as_ref()
            .map(|c| c.name.clone())
            .unwrap_or_default();
        self.send_to(slot, &usermsg::text_msg(Print::Center, "#Got_bomb", &[]));
        self.c4_icon(slot, 1);
        self.broadcast_attrib(slot);
        let mut msg = usermsg::text_msg(Print::Center, "#Game_bomb_pickup", &[&name]);
        msg.extend(usermsg::empty("BombPickup"));
        self.send_to_alive_ts(&msg, Some(slot));
        self.send_to(slot, &usermsg::empty("BombPickup"));
    }

    fn send_to_alive_ts(&mut self, msg: &[u8], except: Option<usize>) {
        let ts: Vec<usize> = self
            .playing()
            .filter(|(i, c)| c.game.team == Team::Terrorist && c.game.alive && Some(*i) != except)
            .map(|(i, _)| i)
            .collect();
        for t in ts {
            self.send_to(t, msg);
        }
    }

    pub(super) fn plant_bomb(&mut self, slot: usize) {
        let now = self.game_time();
        let Some(c) = self.clients[slot].as_mut() else {
            return;
        };
        c.game.in_bomb_zone = false;
        let origin = c.player.origin;
        let below = [origin[0], origin[1], origin[2] - 64.0];
        let floor = self.trace_point(origin, below).endpos;
        let timer = self.cfg.game.c4_timer.clamp(10.0, 90.0);
        let interval = ((timer as i32) / 4) as f32;
        let site_target = self
            .world
            .bomb_zones
            .iter()
            .find(|z| z.contains(origin))
            .and_then(|z| z.entity)
            .and_then(|e| self.world.entities[e].get("target"))
            .unwrap_or_default()
            .to_string();
        self.bomb.planted = Some(Bomb {
            origin: floor,
            site_target,
            planter: slot,
            explode_at: now + timer,
            interval,
            next_step: now,
            step: 0,
            next_beep: now + 0.5,
            next_blink: now + 2.0,
            next_think: now + 0.1,
            defuser: None,
            defuse_done: 0.0,
            defuse_deadline: 0.0,
            exploded: false,
        });
        let mut msg = usermsg::send_audio(0, "%!MRAD_BOMBPL", 100);
        let mut radar = UserMsg::new("BombDrop");
        for v in floor {
            radar = radar.coord(v);
        }
        msg.extend(radar.byte(1).finish());
        msg.extend(usermsg::text_msg(Print::Center, "#Bomb_Planted", &[]));
        self.broadcast(&msg, None);
        self.emit_sound(slot, "weapons/c4_plant.wav", CHAN_WEAPON, 1.0, 0.8, 100);
        self.c4_icon(slot, 0);
        self.broadcast_attrib(slot);
        let name = self.clients[slot]
            .as_ref()
            .map(|c| c.name.clone())
            .unwrap_or_default();
        crate::server::log(format_args!("{name} planted the bomb"));
    }

    pub(super) fn bomb_view(&self) -> Option<ItemView> {
        let b = self.bomb.planted.as_ref().filter(|b| !b.exploded)?;
        Some(ItemView {
            num: self.first_grenade_entity() + super::grenades::MAX_GRENADES,
            modelindex: signon::model_index(&self.world, "models/w_c4.mdl"),
            origin: b.origin,
            angles: [0.0; 3],
            movetype: signon::MOVETYPE_TOSS,
            solid: signon::SOLID_BBOX,
            sequence: 0,
            framerate: 0.0,
            owner: b.planter + 1,
            ..Default::default()
        })
    }

    pub(super) fn bomb_tick(&mut self) {
        let now = self.game_time();
        let Some(mut b) = self.bomb.planted.take() else {
            return;
        };
        if b.exploded {
            if now >= b.next_think {
                self.puff(b.origin, 150, 8);
            } else {
                self.bomb.planted = Some(b);
            }
            return;
        }
        if now < b.next_think {
            self.bomb.planted = Some(b);
            return;
        }
        b.next_think = now + THINK;
        if now >= b.next_step {
            b.next_step = now + b.interval;
            b.interval *= 0.9;
            b.step += 1;
        }
        let (sample, attenuation) = BEEPS[(b.step.max(1) - 1).min(4)];
        if now >= b.next_beep {
            b.next_beep = now + 1.4;
            let entity = self.first_grenade_entity() + super::grenades::MAX_GRENADES;
            self.emit_sound_at(entity, b.origin, sample, CHAN_VOICE, 1.0, attenuation, 100);
        }
        if now >= b.next_blink {
            b.next_blink = now + 2.0;
            let mut m = vec![SVC_TEMP_ENTITY, TE_GLOWSPRITE];
            for (i, v) in b.origin.into_iter().enumerate() {
                coord(&mut m, if i == 2 { v + 5.0 } else { v });
            }
            let sprite = signon::model_index(&self.world, "sprites/ledglow.spr") as i16;
            m.extend_from_slice(&sprite.to_le_bytes());
            m.extend_from_slice(&[1, 3, 255]);
            self.raw_unreliable(&m);
        }
        if now >= b.explode_at {
            self.broadcast(&UserMsg::new("Scenario").byte(0).finish(), None);
            if !b.site_target.is_empty() {
                self.fire_targets(&b.site_target, None, super::mapents::UseType::Toggle);
            }
            if let Some(c) = self.clients[b.planter].as_mut() {
                c.game.frags += 3;
            }
            self.broadcast(&usermsg::empty("BombPickup"), None);
            self.bomb_explode(&mut b, now);
            self.bomb.planted = Some(b);
            return;
        }
        if let Some(defuser) = b.defuser {
            let on_ground = self.clients[defuser]
                .as_ref()
                .is_some_and(|c| c.game.alive && c.player.on_ground());
            if now < b.defuse_done {
                if now > b.defuse_deadline || !on_ground {
                    if !on_ground {
                        self.center_print(Some(defuser), "#C4_Defuse_Must_Be_On_Ground");
                    }
                    self.stop_defusing(defuser);
                    self.send_to(defuser, &UserMsg::new("BarTime").short(0).finish());
                    b.defuser = None;
                }
            } else if self.clients[defuser].as_ref().is_some_and(|c| c.game.alive) {
                self.stop_defusing(defuser);
                self.bomb_defused(defuser);
                return;
            } else {
                self.stop_defusing(defuser);
                b.defuser = None;
            }
        }
        self.bomb.planted = Some(b);
    }

    fn stop_defusing(&mut self, slot: usize) {
        if let Some(c) = self.clients[slot].as_mut() {
            c.game.defusing = false;
        }
    }

    /// A CT holding +use while looking at the bomb.
    pub(super) fn bomb_use(&mut self, slot: usize) {
        let now = self.game_time();
        let Some(b) = self.bomb.planted.as_ref().filter(|b| !b.exploded) else {
            return;
        };
        let Some(c) = self.clients[slot].as_ref().filter(|c| c.game.alive) else {
            return;
        };
        if c.game.team != Team::CounterTerrorist {
            return;
        }
        let p = &c.player;
        let centre = [b.origin[0], b.origin[1], b.origin[2] + 4.0];
        if distance(p.origin, centre) > USE_RANGE + 8.0 {
            return;
        }
        let eye: Vec3 = std::array::from_fn(|i| p.origin[i] + p.view_ofs[i]);
        let to: Vec3 = std::array::from_fn(|i| centre[i] - eye[i]);
        let len = distance(centre, eye).max(1e-3);
        let [fwd, ..] = angle_vectors(p.v_angle);
        let dot: f32 = (0..3).map(|i| to[i] / len * fwd[i]).sum();
        if dot <= 0.7 {
            return;
        }
        let kit = c.game.defuser;
        let b = self.bomb.planted.as_mut().unwrap();
        if b.defuser.is_some() {
            b.defuse_deadline = now + DEFUSE_GRACE;
            return;
        }
        let seconds = if kit { 5 } else { 10 };
        b.defuser = Some(slot);
        b.defuse_done = now + seconds as f32;
        b.defuse_deadline = now + DEFUSE_GRACE;
        self.clients[slot].as_mut().unwrap().game.defusing = true;
        let text = if kit {
            "#Defusing_Bomb_With_Defuse_Kit"
        } else {
            "#Defusing_Bomb_Without_Defuse_Kit"
        };
        self.center_print(Some(slot), text);
        self.send_to(slot, &UserMsg::new("BarTime").short(seconds).finish());
        self.emit_sound(slot, "weapons/c4_disarm.wav", CHAN_ITEM, 1.0, 0.8, 100);
    }

    fn bomb_defused(&mut self, slot: usize) {
        self.bomb.planted = None;
        self.broadcast(&usermsg::send_audio(0, "%!MRAD_BOMBDEF", 100), None);
        self.emit_sound(slot, "weapons/c4_disarmed.wav", CHAN_WEAPON, 1.0, 0.8, 100);
        self.broadcast(&UserMsg::new("Scenario").byte(0).finish(), None);
        if let Some(c) = self.clients[slot].as_mut() {
            c.game.frags += 3;
        }
        self.broadcast(&usermsg::empty("BombPickup"), None);
        let name = self.clients[slot]
            .as_ref()
            .map(|c| c.name.clone())
            .unwrap_or_default();
        crate::server::log(format_args!("{name} defused the bomb"));
        self.bomb_round_over(Team::CounterTerrorist);
    }

    fn bomb_explode(&mut self, b: &mut Bomb, now: f32) {
        self.scorch(b.origin);
        b.exploded = true;
        b.next_think = now + 0.85;
        let shake = UserMsg::new("ScreenShake")
            .short(u16::MAX as i16)
            .short(4096)
            .short(38400u16 as i16)
            .finish();
        let near: Vec<usize> = self
            .playing()
            .filter(|(_, c)| c.player.on_ground() && distance(c.player.origin, b.origin) <= 3000.0)
            .map(|(i, _)| i)
            .collect();
        for slot in near {
            self.send_to(slot, &shake);
        }
        self.bomb_round_over(Team::Terrorist);
        let o = [b.origin[0], b.origin[1], b.origin[2] + 45.6];
        let sprites = [
            ("sprites/fexplo.spr", 150u8, false),
            ("sprites/eexplo.spr", 150, true),
            ("sprites/fexplo.spr", 150, true),
            ("sprites/zerogxplode.spr", 17, true),
        ];
        for (sprite, brightness, jitter) in sprites {
            let at = if jitter {
                [
                    o[0] + self.random_float(-512.0, 512.0),
                    o[1] + self.random_float(-512.0, 512.0),
                    o[2] + self.random_float(-10.0, 10.0),
                ]
            } else {
                [o[0], o[1], o[2] - 10.0]
            };
            let mut m = vec![SVC_TEMP_ENTITY, TE_SPRITE];
            for v in at {
                coord(&mut m, v);
            }
            let index = signon::model_index(&self.world, sprite) as i16;
            m.extend_from_slice(&index.to_le_bytes());
            m.extend_from_slice(&[151, brightness]);
            self.raw_unreliable(&m);
        }
        self.emit_sound_at(0, o, "weapons/c4_explode1.wav", CHAN_WEAPON, 1.0, 0.25, 100);
        let victims: Vec<(usize, f32)> = self
            .clients
            .iter()
            .enumerate()
            .filter_map(|(slot, c)| {
                let p = &c.as_ref().filter(|c| c.game.alive)?.player;
                Some((slot, distance(o, p.origin)))
            })
            .collect();
        self.hostages_blast(o, BOMB_DAMAGE, BOMB_RADIUS, None);
        for (victim, d) in victims {
            let damage = BOMB_DAMAGE - d * (BOMB_DAMAGE / BOMB_RADIUS);
            if damage <= 0.0 {
                continue;
            }
            self.hurt(
                victim,
                &Hit {
                    attacker: None,
                    damage,
                    hitgroup: HitGroup::Generic,
                    armor_ratio: 0.5,
                    weapon: BOMB_KILL,
                    from: o,
                    bullet: false,
                },
            );
        }
        crate::server::log(format_args!("the bomb exploded"));
    }

    /// The bomb decided the round, if it is still running.
    fn bomb_round_over(&mut self, winner: Team) {
        if !matches!(self.rounds.phase, super::rules::Phase::Live { .. }) {
            return;
        }
        if winner == Team::Terrorist {
            self.team_wins(Team::Terrorist, 3500, "#Target_Bombed");
        } else {
            self.team_wins(Team::CounterTerrorist, 3250, "#Bomb_Defused");
            let ts: Vec<usize> = self
                .playing()
                .filter(|(_, c)| c.game.team == Team::Terrorist)
                .map(|(i, _)| i)
                .collect();
            for t in ts {
                self.add_money(t, 800);
            }
        }
    }

    pub(super) fn raw_unreliable(&mut self, payload: &[u8]) {
        for c in self.clients.iter_mut().flatten() {
            if c.receives_game_packets() {
                c.unreliable.extend_from_slice(payload);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::Config;
    use crate::server::Server;

    #[test]
    fn dust2_has_two_bomb_sites() {
        let home = std::env::var("HOME").unwrap_or_default();
        let base = std::path::Path::new(&home).join(".steam/steam/steamapps/common/Half-Life");
        if !base.join("cstrike/maps/de_dust2.bsp").exists() {
            return;
        }
        let mut cfg = Config::default();
        cfg.server.address = "127.0.0.1:0".parse().unwrap();
        cfg.server.base_dir = base;
        cfg.maps.start = "de_dust2".into();
        let server = Server::bind(cfg).unwrap();
        assert!(server.bomb_map());
        assert_eq!(server.world.bomb_zones.len(), 2);
    }
}
