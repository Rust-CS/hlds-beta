//! Server side of the weapons: bullets, knife hits, sounds, events and the
//! weapon HUD. The weapon logic itself lives in `crate::weapons`.

use goldsrc_delta::BitWriter;
use goldsrc_physics::{
    Ignore, PM_NORMAL, PlayerHull, PlayerHulls, PlayerState, Vec3, player_trace,
};

use super::Server;
use super::combat::{Hit, HitGroup};
use super::trace::{hitgroup_at, segment_box};
use crate::client::{Stage, WeaponHud};
use crate::signon::{self, GameEvent};
use crate::usermsg::{self, UserMsg};
use crate::weapons::table::{self, weapon};
use crate::weapons::{Effect, EventArgs, KnifeTarget, Pellets, Shot};
use crate::world::World;

const SVC_SOUND: u8 = 6;
const SND_VOLUME: u32 = 1 << 0;
const SND_ATTENUATION: u32 = 1 << 1;
const SND_LARGE_INDEX: u32 = 1 << 2;
const SND_PITCH: u32 = 1 << 3;
const SND_STOP: u32 = 1 << 5;
const RELOAD_HEARING: f32 = 512.0;

/// What the knife in front of a player touches: the nearest of world and players.
pub fn knife_trace(
    world: &World,
    others: &[(usize, PlayerState)],
    hostages: &[(usize, Vec3)],
    src: Vec3,
    end: Vec3,
) -> KnifeTarget {
    let physents = world.physents();
    let wall = player_trace(
        &physents,
        &PlayerHulls::default(),
        PlayerHull::Point,
        src,
        end,
        PM_NORMAL,
        Ignore::None,
    );
    let delta = std::array::from_fn(|i| end[i] - src[i]);
    let mut best: Option<(f32, KnifeTarget)> = None;
    for (slot, p) in others {
        let mins = std::array::from_fn(|i| p.origin[i] + p.mins[i]);
        let maxs = std::array::from_fn(|i| p.origin[i] + p.maxs[i]);
        let Some(t) = segment_box(src, delta, mins, maxs) else {
            continue;
        };
        if t <= wall.fraction && best.is_none_or(|(b, _)| t < b) {
            let z = src[2] + delta[2] * t - p.origin[2];
            let group = hitgroup_at(z, p.hull() == PlayerHull::Ducked) as u8;
            best = Some((t, KnifeTarget::Player(*slot, group, p.angles[1])));
        }
    }
    for &(i, o) in hostages {
        let mins = [o[0] - 11.0, o[1] - 11.0, o[2] - 1.0];
        let maxs = [o[0] + 11.0, o[1] + 11.0, o[2] + 63.0];
        let Some(t) = segment_box(src, delta, mins, maxs) else {
            continue;
        };
        if t <= wall.fraction && best.is_none_or(|(b, _)| t < b) {
            let z = src[2] + delta[2] * t - o[2];
            best = Some((
                t,
                KnifeTarget::Hostage(i, super::hostages::hitgroup_at(z) as u8),
            ));
        }
    }
    match best {
        Some((_, target)) => target,
        None if wall.fraction < 1.0 => KnifeTarget::Wall(
            wall.ent
                .filter(|&e| e > 0)
                .and_then(|e| world.physent_brushes().nth(e - 1)),
        ),
        None => KnifeTarget::Nothing,
    }
}

fn hitgroup_from(n: u8) -> HitGroup {
    match n {
        1 => HitGroup::Head,
        2 => HitGroup::Chest,
        3 => HitGroup::Stomach,
        4 => HitGroup::LeftArm,
        5 => HitGroup::RightArm,
        6 => HitGroup::LeftLeg,
        7 => HitGroup::RightLeg,
        _ => HitGroup::Generic,
    }
}

impl Server {
    pub(super) fn weapon_effects(&mut self, slot: usize, effects: Vec<Effect>) {
        for effect in effects {
            if self.clients[slot].as_ref().is_none_or(|c| !c.game.alive) {
                return;
            }
            match effect {
                Effect::Shot(shot) => self.fire(slot, &shot),
                Effect::Pellets(p) => self.fire_pellets(slot, &p),
                Effect::StabHostage {
                    hostage,
                    hitgroup,
                    damage,
                } => {
                    let c = &self.clients[slot].as_ref().unwrap().player;
                    let at = [c.origin[0], c.origin[1], c.origin[2] + c.view_ofs[2]];
                    self.hostage_hurt(
                        hostage,
                        Some(slot),
                        damage,
                        Some(hitgroup_from(hitgroup)),
                        at,
                    );
                }
                Effect::StabBrush { brush, damage } => {
                    let at = self.brush_centre(brush);
                    self.damage_brush(brush, damage, Some(slot), at);
                }
                Effect::Stab {
                    victim,
                    hitgroup,
                    damage,
                } => {
                    let from = self.clients[slot].as_ref().unwrap().player.origin;
                    self.hurt(
                        victim,
                        &Hit {
                            attacker: Some(slot),
                            damage,
                            hitgroup: hitgroup_from(hitgroup),
                            armor_ratio: weapon(table::KNIFE).unwrap().armor_ratio,
                            weapon: "knife",
                            from,
                            bullet: true,
                        },
                    );
                }
                Effect::Sound {
                    sample,
                    channel,
                    volume,
                    attenuation,
                    pitch,
                } => self.emit_sound(slot, sample, channel, volume, attenuation, pitch),
                Effect::Center(text) => self.center_print(Some(slot), text),
                Effect::Reloading => self.reload_sound(slot),
                Effect::BarTime(seconds) => {
                    let msg = UserMsg::new("BarTime").short(seconds).finish();
                    self.send_to(slot, &msg);
                }
                Effect::Plant => self.plant_bomb(slot),
                Effect::Throw {
                    weapon,
                    src,
                    velocity,
                } => self.throw_grenade(slot, weapon, src, velocity),
                Effect::Hud => {}
            }
        }
    }

    /// Plays the gun's event for the other players, then traces the bullet
    /// through players and thin walls.
    fn queue_event(&mut self, shooter: usize, name: Option<&str>, args: EventArgs) {
        let Some(name) = name else { return };
        let event = GameEvent {
            index: signon::event_index(name),
            invoker: shooter + 1,
            args,
        };
        for (i, c) in self.clients.iter_mut().enumerate() {
            let Some(c) = c.as_mut().filter(|c| c.stage == Stage::InGame) else {
                continue;
            };
            if i == shooter && WeaponHud::predicted(&c.userinfo) {
                continue;
            }
            if c.events.len() < 64 {
                c.events.push(event);
            }
        }
    }

    fn fire_pellets(&mut self, shooter: usize, p: &Pellets) {
        self.queue_event(shooter, table::event_name(p.weapon), p.event);
        let w = weapon(p.weapon).unwrap();
        let from = self.clients[shooter].as_ref().unwrap().player.origin;
        let poses = self.poses_seen_by(shooter);
        for dir in &p.dirs {
            let end = std::array::from_fn(|i| p.src[i] + dir[i] * p.distance);
            let hit = self.trace_bullet(&poses, &[shooter], p.src, end);
            let damage = ((1.0 - hit.fraction) * 20.0) as i32;
            if damage <= 0 {
                continue;
            }
            if let Some(brush) = hit.brush {
                self.damage_brush(brush, damage as f32, Some(shooter), hit.end);
            }
            if let Some((h, group)) = hit.hostage {
                self.hostage_hurt(h, Some(shooter), damage as f32, Some(group), hit.end);
            }
            let Some((victim, hitgroup)) = hit.player else {
                continue;
            };
            self.hurt(
                victim,
                &Hit {
                    attacker: Some(shooter),
                    damage: damage as f32,
                    hitgroup,
                    armor_ratio: w.armor_ratio,
                    weapon: w.name,
                    from,
                    bullet: true,
                },
            );
        }
    }

    fn fire(&mut self, shooter: usize, shot: &Shot) {
        self.queue_event(shooter, shot.event_name, shot.event);

        let w = weapon(shot.weapon).unwrap();
        let from = self.clients[shooter].as_ref().unwrap().player.origin;
        let (mut power, max_penetration) = shot.bullet.penetration();
        let mut pen = shot.penetration;
        let mut damage = shot.damage;
        let mut distance = shot.distance;
        let mut start = shot.src;
        let mut damage_mod = 0.5;
        let mut skip = vec![shooter];
        let poses = self.poses_seen_by(shooter);
        while pen != 0 {
            let end = std::array::from_fn(|i| start[i] + shot.dir[i] * distance);
            let hit = self.trace_bullet(&poses, &skip, start, end);
            if hit.fraction >= 1.0 {
                break;
            }
            pen -= 1;
            let travelled = hit.fraction * distance;
            damage = (damage as f32 * shot.range_mod.powf(travelled / 500.0)) as i32;
            if travelled > max_penetration {
                pen = 0;
            }
            let distance_mod = if hit.player.is_some() || hit.hostage.is_some() || pen == 0 {
                power = 42;
                damage_mod = 0.75;
                0.75
            } else {
                0.5
            };
            start = std::array::from_fn(|i| hit.end[i] + shot.dir[i] * power as f32);
            distance = (distance - travelled) * distance_mod;
            if let Some(brush) = hit.brush {
                self.damage_brush(brush, damage as f32, Some(shooter), hit.end);
            }
            if let Some((h, group)) = hit.hostage {
                self.hostage_hurt(h, Some(shooter), damage as f32, Some(group), hit.end);
            }
            if let Some((victim, hitgroup)) = hit.player {
                skip.push(victim);
                self.hurt(
                    victim,
                    &Hit {
                        attacker: Some(shooter),
                        damage: damage as f32,
                        hitgroup,
                        armor_ratio: w.armor_ratio,
                        weapon: w.name,
                        from,
                        bullet: true,
                    },
                );
            }
            damage = (damage as f32 * damage_mod) as i32;
        }
    }

    /// `svc_sound` from a player, to everyone.
    pub(super) fn emit_sound(
        &mut self,
        slot: usize,
        sample: &str,
        channel: u8,
        volume: f32,
        attenuation: f32,
        pitch: u8,
    ) {
        let Some(source) = self.clients[slot].as_ref() else {
            return;
        };
        let p = &source.player;
        let origin = std::array::from_fn(|i| p.origin[i] + (p.mins[i] + p.maxs[i]) * 0.5);
        self.emit_sound_at(
            slot + 1,
            origin,
            sample,
            channel,
            volume,
            attenuation,
            pitch,
        );
    }

    /// `svc_sound` from an entity (0 for the world) at a point, to everyone.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn emit_sound_at(
        &mut self,
        entity: usize,
        origin: Vec3,
        sample: &str,
        channel: u8,
        volume: f32,
        attenuation: f32,
        pitch: u8,
    ) {
        self.sound_message(
            entity,
            origin,
            sample,
            channel,
            volume,
            attenuation,
            pitch,
            false,
        );
    }

    pub(super) fn stop_sound(&mut self, entity: usize, origin: Vec3, sample: &str, channel: u8) {
        self.sound_message(entity, origin, sample, channel, 1.0, 0.8, 100, true);
    }

    #[allow(clippy::too_many_arguments)]
    fn sound_message(
        &mut self,
        entity: usize,
        origin: Vec3,
        sample: &str,
        channel: u8,
        volume: f32,
        attenuation: f32,
        pitch: u8,
        stop: bool,
    ) {
        let index = signon::sound_index(sample);
        if index == 0 {
            return;
        }
        let volume = (volume * 255.0) as u32;
        let attenuation = (attenuation * 64.0) as u32;
        let mut mask = if stop { SND_STOP } else { 0 };
        if volume != 255 {
            mask |= SND_VOLUME;
        }
        if attenuation != 64 {
            mask |= SND_ATTENUATION;
        }
        if index > 255 {
            mask |= SND_LARGE_INDEX;
        }
        if pitch != 100 {
            mask |= SND_PITCH;
        }
        let mut bits = BitWriter::new();
        bits.write_bits(mask, 9);
        if mask & SND_VOLUME != 0 {
            bits.write_bits(volume, 8);
        }
        if mask & SND_ATTENUATION != 0 {
            bits.write_bits(attenuation, 8);
        }
        bits.write_bits(u32::from(channel), 3);
        bits.write_bits(entity as u32, 11);
        bits.write_bits(u32::from(index), if index > 255 { 16 } else { 8 });
        bits.write_bit_vec3_coord(origin);
        if mask & SND_PITCH != 0 {
            bits.write_bits(u32::from(pitch), 8);
        }
        let mut msg = vec![SVC_SOUND];
        msg.extend(bits.finish());
        for c in self.clients.iter_mut().flatten() {
            if c.stage == Stage::InGame {
                c.unreliable.extend_from_slice(&msg);
            }
        }
    }

    fn reload_sound(&mut self, slot: usize) {
        let origin = self.clients[slot].as_ref().unwrap().player.origin;
        for (i, c) in self.clients.iter_mut().enumerate() {
            let Some(c) = c.as_mut().filter(|c| c.stage == Stage::InGame && i != slot) else {
                continue;
            };
            let d = (0..3)
                .map(|k| (c.player.origin[k] - origin[k]).powi(2))
                .sum::<f32>()
                .sqrt();
            if d < RELOAD_HEARING {
                let volume = ((1.0 - d / RELOAD_HEARING) * 255.0) as u8;
                let msg = UserMsg::new("ReloadSound").byte(volume).byte(1).finish();
                c.netchan.queue_reliable(&msg);
            }
        }
    }

    /// Sends the weapon HUD messages whose values changed since last time.
    pub(super) fn sync_weapon_hud(&mut self, slot: usize) {
        let Some(c) = self.clients[slot].as_mut() else {
            return;
        };
        if c.stage != Stage::InGame || !c.game.alive {
            return;
        }
        let inv = &c.weapons;
        let mut msg = Vec::new();
        let current = inv.active_gun().map(|g| (g.id, g.clip));
        if current != c.hud.current {
            if let Some((id, clip)) = current {
                msg.extend(usermsg::cur_weapon(true, id, clip));
            }
            c.hud.current = current;
        }
        for a in table::AMMO.iter() {
            let i = usize::from(a.id);
            if inv.ammo[i] != c.hud.ammo[i] {
                msg.extend(usermsg::ammo_x(a.id, inv.ammo[i]));
                c.hud.ammo[i] = inv.ammo[i];
            }
        }
        if inv.fov != c.hud.fov {
            msg.extend(usermsg::byte_msg("SetFOV", inv.fov));
            c.hud.fov = inv.fov;
        }
        if !msg.is_empty() {
            c.netchan.queue_reliable(&msg);
        }
    }

    /// `weapon_<name>`, `use <weapon>` and `lastinv`.
    pub(super) fn weapon_command(&mut self, slot: usize, verb: &str, args: &[String]) -> bool {
        let time = self.game_time();
        let Some(c) = self.clients[slot].as_mut() else {
            return false;
        };
        let name = match verb {
            "lastinv" => {
                if c.game.alive {
                    c.weapons.select_last(time);
                }
                return true;
            }
            "use" => args.get(1).map(String::as_str).unwrap_or(""),
            v if v.starts_with("weapon_") => v,
            _ => return false,
        };
        if c.game.alive
            && let Some(w) = table::by_name(name)
        {
            c.weapons.select(w.id, time);
        }
        true
    }

    /// Seconds since the map started, as the clients' clock counts them.
    pub(super) fn game_time(&self) -> f32 {
        self.time(std::time::Instant::now())
    }

    pub(super) fn weapon_model(&self, slot: usize) -> i32 {
        let Some(c) = self.clients[slot].as_ref().filter(|c| c.game.alive) else {
            return 0;
        };
        match c.weapons.active.and_then(weapon) {
            Some(w) => signon::model_index(&self.world, &format!("models/p_{}.mdl", w.model)),
            None => 0,
        }
    }
}
