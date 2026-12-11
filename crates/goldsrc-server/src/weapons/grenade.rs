//! Hand grenades: pin pull while the button is held, the throw once it is
//! released and the pull has lasted half a second.

use goldsrc_physics::{PlayerState, Vec3, angle_vectors};

use super::table::{FLASHBANG, weapon};
use super::{Effect, Input, Inventory, eye};

pub fn is_grenade(id: u8) -> bool {
    matches!(
        id,
        super::table::HEGRENADE | FLASHBANG | super::table::SMOKEGRENADE
    )
}

/// Where a grenade leaves the hand and how fast.
pub fn throw(player: &PlayerState) -> (Vec3, Vec3) {
    let mut a: Vec3 = std::array::from_fn(|i| player.v_angle[i] + player.punchangle[i]);
    a[0] = if a[0] < 0.0 {
        -10.0 + a[0] * 80.0 / 90.0
    } else {
        -10.0 + a[0] * 100.0 / 90.0
    };
    let speed = ((90.0 - a[0]) * 6.0).min(750.0);
    let [fwd, ..] = angle_vectors(a);
    let e = eye(player);
    (
        std::array::from_fn(|i| e[i] + fwd[i] * 16.0),
        std::array::from_fn(|i| fwd[i] * speed + player.velocity[i]),
    )
}

impl Inventory {
    pub(super) fn pull_pin(&mut self, id: u8, now: f32) {
        let ammo = self.reserve(weapon(id).unwrap().ammo);
        let gun = self.gun_mut(id).unwrap();
        if gun.start_throw == 0.0 && ammo > 0 {
            gun.release_throw = 0.0;
            gun.start_throw = now;
            gun.next_idle = 0.5;
            self.weaponanim = 1;
        }
    }

    pub(super) fn grenade_idle(
        &mut self,
        id: u8,
        input: &Input,
        player: &PlayerState,
        out: &mut Vec<Effect>,
    ) {
        let ammo_id = weapon(id).unwrap().ammo;
        let idle = 10.0 + self.random(5001) as f32 / 1000.0;
        let left = self.reserve(ammo_id);
        let gun = self.gun_mut(id).unwrap();
        if gun.release_throw == 0.0 && gun.start_throw != 0.0 {
            gun.release_throw = input.time;
        }
        if gun.next_idle > 0.0 {
            return;
        }
        if gun.start_throw != 0.0 {
            let (src, velocity) = throw(player);
            gun.start_throw = 0.0;
            gun.next_primary = 0.5;
            gun.next_idle = 0.75;
            self.weaponanim = 2;
            self.ammo[usize::from(ammo_id)] -= 1;
            if self.ammo[usize::from(ammo_id)] <= 0 {
                let gun = self.gun_mut(id).unwrap();
                gun.next_idle = 0.5;
                gun.next_secondary = 0.5;
                gun.next_primary = 0.5;
            }
            out.push(Effect::Throw {
                weapon: id,
                src,
                velocity,
            });
            out.push(Effect::Hud);
        } else if gun.release_throw > 0.0 {
            if id != FLASHBANG && left > 0 {
                gun.next_idle = idle;
                gun.release_throw = -1.0;
                self.weaponanim = 3;
            } else {
                self.retire(id, input.time);
                out.push(Effect::Hud);
            }
        } else if left > 0 {
            gun.next_idle = idle;
            self.weaponanim = 0;
        }
    }

    /// Puts the grenade away for the best other weapon; it is gone once its
    /// ammo is.
    fn retire(&mut self, id: u8, time: f32) {
        let ammo = self.reserve(weapon(id).unwrap().ammo);
        let others = self
            .guns
            .iter()
            .map(|g| g.id)
            .filter(|&g| g != id && !is_grenade(g));
        let best = others.max_by_key(|&g| weapon(g).map_or(0, |w| w.weight));
        if ammo <= 0 {
            self.remove(id, time);
        } else {
            let gun = self.gun_mut(id).unwrap();
            gun.release_throw = -1.0;
        }
        if let Some(best) = best
            && self.active == Some(id)
        {
            self.select(best, time);
        }
    }

    /// Buys or picks up one grenade.
    pub fn add_grenade(&mut self, id: u8, time: f32) -> bool {
        let ammo = weapon(id).unwrap().ammo;
        if self.add_ammo(ammo, 1) == 0 {
            return false;
        }
        if !self.has(id) {
            self.give(id, time, false);
        }
        true
    }
}
