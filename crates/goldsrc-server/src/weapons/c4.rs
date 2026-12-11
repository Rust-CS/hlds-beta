//! The bomb in hand: hold attack in a bomb zone for three seconds to plant.

use goldsrc_physics::PlayerState;

use super::table::{C4, weapon};
use super::{Effect, Input, Inventory};

const ARM_TIME: f32 = 3.0;

impl Inventory {
    pub(super) fn c4_attack(&mut self, input: &Input, player: &PlayerState, out: &mut Vec<Effect>) {
        let now = input.time;
        let ground = player.on_ground();
        let zone = input.in_bomb_zone;
        let idle = 10.0 + self.random(5001) as f32 / 1000.0;
        let gun = self.gun_mut(C4).unwrap();
        if !gun.arming {
            if !zone || !ground {
                gun.next_primary = 1.0;
                out.push(Effect::Center(if zone {
                    "#C4_Plant_Must_Be_On_Ground"
                } else {
                    "#C4_Plant_At_Bomb_Spot"
                }));
                return;
            }
            gun.arming = true;
            gun.placed = false;
            gun.armed_at = now + ARM_TIME;
            gun.next_primary = 0.3;
            gun.next_idle = idle;
            self.weaponanim = 3;
            out.push(Effect::BarTime(ARM_TIME as i16));
            return;
        }
        if ground && zone {
            if gun.armed_at <= now {
                gun.arming = false;
                out.push(Effect::Plant);
                out.push(Effect::BarTime(0));
                self.ammo[usize::from(weapon(C4).unwrap().ammo)] = 0;
                self.remove(C4, now);
                out.push(Effect::Hud);
                return;
            }
            if gun.armed_at - 0.75 <= now && !gun.placed {
                gun.placed = true;
                self.weaponanim = 2;
            }
            let gun = self.gun_mut(C4).unwrap();
            gun.next_primary = 0.3;
            gun.next_idle = idle;
        } else {
            out.push(Effect::Center(if zone {
                "#C4_Plant_Must_Be_On_Ground"
            } else {
                "#C4_Arming_Cancelled"
            }));
            self.c4_cancel(1.5, out);
        }
    }

    fn c4_cancel(&mut self, delay: f32, out: &mut Vec<Effect>) {
        let gun = self.gun_mut(C4).unwrap();
        gun.arming = false;
        gun.next_primary = delay;
        let anim = if gun.placed { 1 } else { 0 };
        self.weaponanim = anim;
        out.push(Effect::BarTime(0));
    }

    /// Letting go of the button stops the arming.
    pub(super) fn c4_idle(&mut self, out: &mut Vec<Effect>) {
        if self.gun(C4).is_some_and(|g| g.arming) {
            self.c4_cancel(1.0, out);
        }
    }

    pub fn arming(&self) -> bool {
        self.active == Some(C4) && self.gun(C4).is_some_and(|g| g.arming)
    }
}
