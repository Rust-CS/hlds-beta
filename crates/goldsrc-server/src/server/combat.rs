//! Damage, deaths and score keeping.

use goldsrc_physics::movement::DEAD_DEAD;

use super::rules::KILL_REWARD;
use super::{Server, log};
use crate::usermsg;

/// Landing faster than this hurts.
const SAFE_FALL_SPEED: f32 = 580.0;
/// A landing this fast is fatal (100 damage).
const FATAL_FALL_SPEED: f32 = 1024.0;
const TEAM_KILL_PENALTY: i32 = -3300;
const DMG_FALL: i32 = 1 << 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitGroup {
    Generic = 0,
    Head = 1,
    Chest = 2,
    Stomach = 3,
    LeftArm = 4,
    RightArm = 5,
    LeftLeg = 6,
    RightLeg = 7,
}

impl HitGroup {
    pub fn from_model(group: u8) -> Self {
        match group {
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

    pub fn multiplier(self) -> f32 {
        match self {
            HitGroup::Head => 4.0,
            HitGroup::Stomach => 1.25,
            HitGroup::LeftLeg | HitGroup::RightLeg => 0.75,
            _ => 1.0,
        }
    }

    /// Kevlar covers everything but the legs; the helmet covers the head.
    fn armored(self, helmet: bool) -> bool {
        match self {
            HitGroup::Head => helmet,
            HitGroup::LeftLeg | HitGroup::RightLeg => false,
            _ => true,
        }
    }
}

pub struct Hit<'a> {
    pub attacker: Option<usize>,
    pub damage: f32,
    pub hitgroup: HitGroup,
    /// Share of the damage armor absorbs (weapon dependent, 0.5 for most).
    pub armor_ratio: f32,
    pub weapon: &'a str,
    pub from: [f32; 3],
    pub bullet: bool,
}

pub fn fall_damage(speed: f32) -> f32 {
    if speed <= SAFE_FALL_SPEED {
        0.0
    } else {
        (speed - SAFE_FALL_SPEED) * (100.0 / (FATAL_FALL_SPEED - SAFE_FALL_SPEED))
    }
}

impl Server {
    pub(super) fn apply_fall(&mut self, slot: usize, speed: f32) {
        let damage = fall_damage(speed);
        if damage <= 0.0 {
            return;
        }
        let from = self.clients[slot].as_ref().unwrap().player.origin;
        self.hurt(
            slot,
            &Hit {
                attacker: None,
                damage,
                hitgroup: HitGroup::Generic,
                armor_ratio: 0.0,
                weapon: "worldspawn",
                from,
                bullet: false,
            },
        );
    }

    /// Applies a hit to a living player. Returns true if it killed them.
    pub(super) fn hurt(&mut self, victim: usize, hit: &Hit) -> bool {
        let friendly_fire = self.cfg.game.friendly_fire;
        let Some(v) = self.clients[victim].as_ref().filter(|c| c.game.alive) else {
            return false;
        };
        let victim_team = v.game.team;
        let mut team_hit = false;
        if let Some(a) = hit.attacker
            && a != victim
        {
            let attacker_team = self.clients[a].as_ref().map(|c| c.game.team);
            if attacker_team == Some(victim_team) {
                if !friendly_fire {
                    return false;
                }
                team_hit = true;
            }
        }

        let c = self.clients[victim].as_mut().unwrap();
        let mut damage = hit.damage * hit.hitgroup.multiplier();
        if hit.bullet {
            let p = &mut c.player.punchangle;
            match hit.hitgroup {
                HitGroup::Head => {
                    p[0] = (-0.5 * damage).max(-12.0);
                    p[2] = (damage * if victim % 2 == 0 { 0.5 } else { -0.5 }).clamp(-9.0, 9.0);
                }
                HitGroup::Chest | HitGroup::Stomach if c.game.armor == 0 => {
                    p[0] = (-0.1 * damage).max(-4.0);
                }
                _ => {}
            }
        }
        if team_hit {
            damage *= 0.35;
        }
        let armor_before = c.game.armor;
        let mut armor_taken = 0.0;
        if c.game.armor > 0 && hit.hitgroup.armored(c.game.helmet) && hit.armor_ratio > 0.0 {
            let mut absorbed = damage * hit.armor_ratio;
            let mut armor_cost = (damage - absorbed) * 0.5;
            if armor_cost > c.game.armor as f32 {
                armor_cost = c.game.armor as f32;
                absorbed = damage - armor_cost * 2.0;
            }
            armor_taken = armor_cost;
            c.game.armor = (c.game.armor as f32 - armor_cost).max(0.0) as i32;
            if c.game.armor == 0 {
                c.game.helmet = false;
            }
            damage = absorbed;
        }
        let damage = damage.max(0.0).trunc();
        c.player.health -= damage;
        let health = c.player.health;
        let bits = if hit.bullet { 0 } else { DMG_FALL };
        let mut msg = usermsg::damage(armor_taken as u8, damage.min(255.0) as u8, bits, hit.from);
        msg.extend(usermsg::health(health.max(0.0).ceil()));
        if c.game.armor != armor_before {
            msg.extend(usermsg::battery(c.game.armor));
        }
        self.send_to(victim, &msg);

        if health <= 0.0 {
            self.kill(
                victim,
                hit.attacker,
                hit.weapon,
                hit.hitgroup == HitGroup::Head,
            );
            return true;
        }
        false
    }

    /// Kills a player: scores, money, the kill feed and observer mode.
    pub(super) fn kill(
        &mut self,
        victim: usize,
        killer: Option<usize>,
        weapon: &str,
        headshot: bool,
    ) {
        let Some(v) = self.clients[victim].as_mut().filter(|c| c.game.alive) else {
            return;
        };
        v.game.alive = false;
        if v.is_bot() {
            v.bot_respawn_at = Some(std::time::Instant::now() + super::bots::RESPAWN_DELAY);
        }
        v.player.health = 0.0;
        v.player.deadflag = DEAD_DEAD;
        if weapon == super::bomb::BOMB_KILL {
            log(format_args!("{} was killed by the bomb", v.name));
            self.drop_on_death(victim);
            let msg = usermsg::score_attrib(victim, usermsg::ATTRIB_DEAD);
            self.broadcast(&msg, None);
            self.make_observer(victim);
            return;
        }
        let v = self.clients[victim].as_mut().unwrap();
        v.game.deaths += 1;
        let victim_team = v.game.team;
        let victim_name = v.name.clone();

        let killer = killer.filter(|&k| k != victim && self.clients[k].is_some());
        let mut killer_name = None;
        match killer {
            Some(k) => {
                let c = self.clients[k].as_mut().unwrap();
                killer_name = Some(c.name.clone());
                let team_kill = c.game.team == victim_team;
                c.game.frags += if team_kill { -1 } else { 1 };
                self.add_money(
                    k,
                    if team_kill {
                        TEAM_KILL_PENALTY
                    } else {
                        KILL_REWARD
                    },
                );
            }
            None => {
                let v = self.clients[victim].as_mut().unwrap();
                v.game.frags -= 1;
            }
        }
        match &killer_name {
            Some(k) => log(format_args!("{k} killed {victim_name} with {weapon}")),
            None => log(format_args!("{victim_name} died ({weapon})")),
        }

        let mut msg = usermsg::death_msg(killer, victim, headshot, weapon);
        for slot in [Some(victim), killer].into_iter().flatten() {
            let c = self.clients[slot].as_ref().unwrap();
            msg.extend(usermsg::score_info(
                slot,
                c.game.frags,
                c.game.deaths,
                c.game.team,
            ));
        }
        msg.extend(usermsg::score_attrib(victim, usermsg::ATTRIB_DEAD));
        self.broadcast(&msg, None);

        let weapon = weapon.to_string();
        self.plugins_each(|p, api| {
            p.killed(api, killer, victim, &weapon);
            false
        });
        self.drop_on_death(victim);
        self.make_observer(victim);
        self.clients[victim].as_mut().unwrap().player.deadflag = DEAD_DEAD;
    }

    pub(super) fn suicide(&mut self, slot: usize) {
        self.kill(slot, None, "world", false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fall_damage_curve() {
        assert_eq!(fall_damage(500.0), 0.0);
        assert!((fall_damage(1024.0) - 100.0).abs() < 1e-3);
        assert!((fall_damage(802.0) - 50.0).abs() < 1e-3);
    }
}
