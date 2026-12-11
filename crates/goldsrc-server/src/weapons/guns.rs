//! Firing code of the guns beyond the starting set: automatic SMGs and
//! rifles share one table-driven routine; pistols, snipers, the elite, the
//! famas burst and the shotguns have their own.

use goldsrc_physics::{PlayerState, Vec3, angle_vectors};

use super::random::{shared_float, shared_long};
use super::table::*;
use super::{CHAN_ITEM, DEFAULT_FOV, Effect, Input, Inventory, Pellets, STATE_ELITE_LEFT};
use super::{STATE_FAMAS_BURST, eye};

/// A full-auto gun. Spread: air `air.0 + air.1·acc`, faster than
/// `moving.0` `moving.1 + moving.2·acc`, otherwise `still·acc`.
struct Auto {
    cube: bool,
    divisor: f32,
    integer: bool,
    base: f32,
    cap: f32,
    air: (f32, f32),
    moving: (f32, f32, f32),
    still: f32,
    /// KickBack rows: first, second, ducking, standing.
    kicks: [[f32; 7]; 4],
    /// The first row is the in-air one (otherwise the moving one).
    air_first: bool,
    idle_after: f32,
    punch_scale: f32,
    bparam1: bool,
    damage: i32,
    range_mod: f32,
    penetration: i32,
    bullet: Bullet,
    cycle: f32,
}

const NONE: (f32, f32, f32) = (f32::INFINITY, 0.0, 0.0);

fn auto(id: u8) -> Option<Auto> {
    let smg = |cube,
               divisor,
               integer,
               base,
               cap,
               air_k,
               moving,
               still,
               kicks,
               bparam1,
               dmg,
               rm,
               bullet,
               cycle| Auto {
        cube,
        divisor,
        integer,
        base,
        cap,
        air: (0.0, air_k),
        moving,
        still,
        kicks,
        air_first: true,
        idle_after: 2.0,
        punch_scale: 100.0,
        bparam1,
        damage: dmg,
        range_mod: rm,
        penetration: 1,
        bullet,
        cycle,
    };
    let rifle = |divisor,
                 base,
                 cap,
                 add,
                 air_k,
                 move_k,
                 still,
                 kicks,
                 idle,
                 scale,
                 bparam1,
                 dmg,
                 rm,
                 cycle| Auto {
        cube: true,
        divisor,
        integer: true,
        base,
        cap,
        air: (add, air_k),
        moving: (140.0, add, move_k),
        still,
        kicks,
        air_first: false,
        idle_after: idle,
        punch_scale: scale,
        bparam1,
        damage: dmg,
        range_mod: rm,
        penetration: 2,
        bullet: Bullet::Nato556,
        cycle,
    };
    const FAMAS_KICKS: [[f32; 7]; 4] = [
        [1.0, 0.45, 0.275, 0.05, 4.0, 2.5, 7.0],
        [1.25, 0.45, 0.22, 0.18, 5.5, 4.0, 5.0],
        [0.575, 0.325, 0.2, 0.011, 3.25, 2.0, 8.0],
        [0.625, 0.375, 0.25, 0.0125, 3.5, 2.25, 8.0],
    ];
    Some(match id {
        MAC10 => smg(
            true,
            200.0,
            true,
            0.6,
            1.65,
            0.375,
            NONE,
            0.03,
            [
                [1.3, 0.55, 0.4, 0.05, 4.75, 3.75, 5.0],
                [0.9, 0.45, 0.25, 0.035, 3.5, 2.75, 7.0],
                [0.75, 0.4, 0.175, 0.03, 2.75, 2.5, 10.0],
                [0.775, 0.425, 0.2, 0.03, 3.0, 2.75, 9.0],
            ],
            false,
            29,
            0.82,
            Bullet::Acp45,
            0.07,
        ),
        TMP => smg(
            true,
            200.0,
            true,
            0.55,
            1.4,
            0.25,
            NONE,
            0.03,
            [
                [1.1, 0.5, 0.35, 0.045, 4.5, 3.5, 6.0],
                [0.8, 0.4, 0.2, 0.03, 3.0, 2.5, 7.0],
                [0.7, 0.35, 0.125, 0.025, 2.5, 2.0, 10.0],
                [0.725, 0.375, 0.15, 0.025, 2.75, 2.25, 9.0],
            ],
            true,
            20,
            0.85,
            Bullet::Mm9,
            0.07,
        ),
        MP5NAVY => smg(
            false,
            220.1,
            false,
            0.45,
            0.75,
            0.2,
            NONE,
            0.04,
            [
                [0.9, 0.475, 0.35, 0.0425, 5.0, 3.0, 6.0],
                [0.5, 0.275, 0.2, 0.03, 3.0, 2.0, 10.0],
                [0.225, 0.15, 0.1, 0.015, 2.0, 1.0, 10.0],
                [0.25, 0.175, 0.125, 0.02, 2.25, 1.25, 10.0],
            ],
            false,
            26,
            0.84,
            Bullet::Mm9,
            0.075,
        ),
        UMP45 => smg(
            false,
            210.0,
            true,
            0.5,
            1.0,
            0.24,
            NONE,
            0.04,
            [
                [0.125, 0.65, 0.55, 0.0475, 5.5, 4.0, 10.0],
                [0.55, 0.3, 0.225, 0.03, 3.5, 2.5, 10.0],
                [0.25, 0.175, 0.125, 0.02, 2.25, 1.25, 10.0],
                [0.275, 0.2, 0.15, 0.0225, 2.5, 1.5, 10.0],
            ],
            false,
            30,
            0.82,
            Bullet::Acp45,
            0.1,
        ),
        P90 => smg(
            false,
            175.0,
            true,
            0.45,
            1.0,
            0.3,
            (170.0, 0.0, 0.115),
            0.045,
            [
                [0.9, 0.45, 0.35, 0.04, 5.25, 3.5, 4.0],
                [0.45, 0.3, 0.2, 0.0275, 4.0, 2.25, 7.0],
                [0.275, 0.2, 0.125, 0.02, 3.0, 1.0, 9.0],
                [0.3, 0.225, 0.125, 0.02, 3.25, 1.25, 8.0],
            ],
            true,
            21,
            0.885,
            Bullet::Mm57,
            0.066,
        ),
        GALIL => rifle(
            200.0,
            0.35,
            1.25,
            0.04,
            0.3,
            0.07,
            0.0375,
            [
                [1.0, 0.45, 0.28, 0.045, 3.75, 3.0, 7.0],
                [1.2, 0.5, 0.23, 0.15, 5.5, 3.5, 6.0],
                [0.6, 0.3, 0.2, 0.0125, 3.25, 2.0, 7.0],
                [0.65, 0.35, 0.25, 0.015, 3.5, 2.25, 7.0],
            ],
            1.28,
            1e7,
            false,
            30,
            0.98,
            0.0875,
        ),
        FAMAS => rifle(
            215.0,
            0.3,
            1.0,
            0.03,
            0.3,
            0.07,
            0.02,
            FAMAS_KICKS,
            1.1,
            1e7,
            false,
            30,
            0.96,
            0.0825,
        ),
        SG552 => rifle(
            220.0,
            0.3,
            1.0,
            0.035,
            0.45,
            0.075,
            0.02,
            [
                [1.0, 0.45, 0.28, 0.04, 4.25, 2.5, 7.0],
                [1.25, 0.45, 0.22, 0.18, 6.0, 4.0, 5.0],
                [0.6, 0.35, 0.2, 0.0125, 3.7, 2.0, 10.0],
                [0.625, 0.375, 0.25, 0.0125, 4.0, 2.25, 9.0],
            ],
            2.0,
            100.0,
            true,
            33,
            0.955,
            0.0825,
        ),
        AUG => rifle(
            215.0,
            0.3,
            1.0,
            0.035,
            0.4,
            0.07,
            0.02,
            FAMAS_KICKS,
            1.9,
            100.0,
            false,
            32,
            0.96,
            0.0825,
        ),
        M249 => Auto {
            air_first: true,
            ..rifle(
                175.0,
                0.4,
                0.9,
                0.045,
                0.5,
                0.095,
                0.03,
                [
                    [1.8, 0.65, 0.45, 0.125, 5.0, 3.5, 8.0],
                    [1.1, 0.5, 0.3, 0.06, 4.0, 3.0, 8.0],
                    [0.75, 0.325, 0.25, 0.025, 3.5, 2.5, 9.0],
                    [0.8, 0.35, 0.3, 0.03, 3.75, 3.0, 9.0],
                ],
                1.6,
                100.0,
                false,
                32,
                0.97,
                0.1,
            )
        },
        _ => return None,
    })
}

pub(super) fn is_auto(id: u8) -> bool {
    auto(id).is_some()
}

fn punch_args(punch: Vec3, scale: f32) -> (i32, i32) {
    ((punch[0] * scale) as i32, (punch[1] * scale) as i32)
}

/// The engine RNG as a float in `lo..hi`.
fn engine_float(inv: &mut Inventory, lo: f32, hi: f32) -> f32 {
    lo + (inv.random(1 << 16) as f32 / 65536.0) * (hi - lo)
}

impl Inventory {
    pub(super) fn auto_fire(
        &mut self,
        id: u8,
        input: &Input,
        player: &mut PlayerState,
        out: &mut Vec<Effect>,
    ) {
        let (speed, air, ducking) = super::motion(player);
        let a = auto(id).unwrap();
        let zoomed = self.fov != DEFAULT_FOV;
        let gun = self.gun(id).unwrap();
        let burst = id == FAMAS && gun.state & STATE_FAMAS_BURST != 0;
        let acc = gun.accuracy;
        let mut spread = if air {
            a.air.0 + a.air.1 * acc
        } else if speed > a.moving.0 {
            a.moving.1 + a.moving.2 * acc
        } else {
            a.still * acc
        };
        if id == FAMAS && !burst {
            spread += 0.01;
        }
        let gun = self.gun_mut(id).unwrap();
        if burst {
            gun.famas_count = 0;
        }
        gun.delay_fire = true;
        gun.shots += 1;
        let n = if a.cube {
            gun.shots * gun.shots * gun.shots
        } else {
            gun.shots * gun.shots
        };
        let f = if a.integer {
            (n / a.divisor as i32) as f32
        } else {
            n as f32 / a.divisor
        };
        gun.accuracy = (f + a.base).min(a.cap);
        if !self.take_round(id, out) {
            return;
        }
        let punch = player.punchangle;
        let damage = if burst { 34 } else { a.damage };
        let mut shot = self.aim(
            id,
            player,
            input.seed,
            spread,
            8192.0,
            a.penetration,
            a.bullet,
            damage,
            a.range_mod,
        );
        (shot.event.iparam1, shot.event.iparam2) = punch_args(punch, a.punch_scale);
        shot.event.bparam1 = a.bparam1;
        out.push(Effect::Shot(shot));
        let gun = self.gun_mut(id).unwrap();
        gun.next_primary = match id {
            FAMAS if burst => 0.55,
            SG552 | AUG if zoomed => 0.135,
            _ => a.cycle,
        };
        gun.next_secondary = gun.next_primary;
        gun.next_idle = a.idle_after;

        let moving = speed > 0.0;
        let row = match (a.air_first, air, moving, ducking) {
            (true, true, ..) | (false, _, true, _) => 0,
            (true, _, true, _) | (false, true, ..) => 1,
            (_, _, _, true) => 2,
            _ => 3,
        };
        self.kick_back(id, player, a.kicks[row]);
        if burst {
            let gun = self.gun_mut(id).unwrap();
            gun.famas_count = 1;
            gun.burst_spread = spread;
            gun.famas_shoot = input.time + 0.05;
        }
    }

    /// Rounds two and three of a famas burst.
    pub(super) fn famas_round(
        &mut self,
        input: &Input,
        player: &PlayerState,
        out: &mut Vec<Effect>,
    ) {
        let gun = self.gun_mut(FAMAS).unwrap();
        if gun.famas_shoot == 0.0 || input.time <= gun.famas_shoot {
            return;
        }
        gun.clip -= 1;
        if gun.clip < 0 {
            gun.clip = 0;
            gun.famas_count = 3;
            gun.famas_shoot = 0.0;
            return;
        }
        let spread = gun.burst_spread;
        let reserve = &mut self.ammo[4];
        *reserve = (*reserve - 1).max(0);
        let punch = player.punchangle;
        let mut shot = self.aim(
            FAMAS,
            player,
            input.seed,
            spread,
            8192.0,
            2,
            Bullet::Nato556,
            30,
            0.96,
        );
        (shot.event.iparam1, shot.event.iparam2) = punch_args(punch, 1e7);
        out.push(Effect::Shot(shot));
        out.push(Effect::Hud);
        let gun = self.gun_mut(FAMAS).unwrap();
        gun.famas_count += 1;
        gun.famas_shoot = if gun.famas_count != 3 {
            input.time + 0.1
        } else {
            0.0
        };
    }

    /// p228, fiveseven and the elite.
    pub(super) fn new_pistol(
        &mut self,
        id: u8,
        input: &Input,
        player: &mut PlayerState,
        out: &mut Vec<Effect>,
    ) {
        let (speed, air, ducking) = super::motion(player);
        let now = input.time;
        let (k1, k2, min, max, spreads, cycle) = match id {
            P228 => (0.325, 0.3, 0.6, 0.9, [1.5, 0.255, 0.075, 0.15], 0.15),
            ELITE => (0.325, 0.275, 0.55, 0.88, [1.3, 0.175, 0.08, 0.1], 0.075),
            _ => (0.275, 0.25, 0.725, 0.92, [1.5, 0.255, 0.075, 0.15], 0.15),
        };
        let base = if air {
            spreads[0]
        } else if speed > 0.0 {
            spreads[1]
        } else if ducking {
            spreads[2]
        } else {
            spreads[3]
        };
        let gun = self.gun_mut(id).unwrap();
        let spread = base * (1.0 - gun.accuracy);
        gun.shots += 1;
        if gun.shots > 1 {
            return;
        }
        let since_last = now - gun.last_fire;
        if gun.last_fire != 0.0 {
            gun.accuracy = (gun.accuracy - (k1 - since_last) * k2).clamp(min, max);
        }
        gun.last_fire = now;
        if !self.take_round(id, out) {
            return;
        }
        let (damage, range_mod, distance, bullet) = match id {
            P228 => (32, 0.8, 4096.0, Bullet::Sig357),
            ELITE => (36, 0.75, 8192.0, Bullet::Mm9),
            _ => (20, 0.885, 4096.0, Bullet::Mm57),
        };
        let punch = player.punchangle;
        let clip = self.gun(id).unwrap().clip;
        let mut shot = self.aim(
            id, player, input.seed, spread, distance, 1, bullet, damage, range_mod,
        );
        if id == ELITE {
            let gun = self.gun_mut(id).unwrap();
            let left = gun.state & STATE_ELITE_LEFT != 0;
            gun.state ^= STATE_ELITE_LEFT;
            let angles = std::array::from_fn(|i| player.v_angle[i] + player.punchangle[i]);
            let [_, right, _] = angle_vectors(angles);
            let side = if left { -5.0 } else { 5.0 };
            shot.src = std::array::from_fn(|i| shot.src[i] + right[i] * side);
            shot.event_name = Some(if left {
                "events/elite_left.sc"
            } else {
                "events/elite_right.sc"
            });
            shot.event.iparam1 = (shot.event.fparam2 * 100.0) as i32;
            shot.event.fparam2 = shot.event.fparam1;
            shot.event.fparam1 = since_last;
            shot.event.iparam2 = clip;
        } else {
            (shot.event.iparam1, shot.event.iparam2) = punch_args(punch, 100.0);
            shot.event.bparam1 = clip == 0;
        }
        out.push(Effect::Shot(shot));
        let gun = self.gun_mut(id).unwrap();
        gun.next_primary = cycle;
        gun.next_secondary = cycle;
        gun.next_idle = 2.0;
        player.punchangle[0] -= 2.0;
    }

    pub(super) fn sniper(
        &mut self,
        id: u8,
        input: &Input,
        player: &mut PlayerState,
        out: &mut Vec<Effect>,
    ) {
        let (speed, air, ducking) = super::motion(player);
        let now = input.time;
        let unzoomed = self.fov == DEFAULT_FOV;
        let gun = self.gun_mut(id).unwrap();
        let mut spread = match id {
            SCOUT => {
                if air {
                    0.2
                } else if speed > 170.0 {
                    0.075
                } else if ducking {
                    0.0
                } else {
                    0.007
                }
            }
            G3SG1 => {
                let base = if air {
                    0.45
                } else if speed > 0.0 {
                    0.15
                } else if ducking {
                    0.035
                } else {
                    0.055
                };
                gun.accuracy = if gun.last_fire != 0.0 {
                    ((now - gun.last_fire) * 0.3 + 0.55).min(0.98)
                } else {
                    0.98
                };
                gun.last_fire = now;
                (1.0 - gun.accuracy) * base
            }
            _ => {
                let acc = gun.accuracy;
                let spread = if air {
                    0.45 * (1.0 - acc)
                } else if speed > 0.0 {
                    0.15
                } else if ducking {
                    0.04 * (1.0 - acc)
                } else {
                    0.05 * (1.0 - acc)
                };
                if gun.last_fire != 0.0 {
                    gun.accuracy = ((now - gun.last_fire) * 0.35 + 0.65).min(0.98);
                }
                gun.last_fire = now;
                spread
            }
        };
        if unzoomed {
            spread += 0.025;
        }
        if id == SCOUT && !unzoomed {
            self.gun_mut(id).unwrap().resume_zoom = Some(self.fov);
            self.fov = DEFAULT_FOV;
            out.push(Effect::Hud);
        }
        if !self.take_round(id, out) {
            return;
        }
        let (damage, pen, bullet, cycle) = match id {
            SCOUT => (75, 3, Bullet::Nato762, 1.25),
            G3SG1 => (80, 3, Bullet::Nato762, 0.25),
            _ => (70, 2, Bullet::Nato556, 0.25),
        };
        let punch = (player.punchangle[0] * 100.0) as i32;
        let mut shot = self.aim(
            id, player, input.seed, spread, 8192.0, pen, bullet, damage, 0.98,
        );
        shot.event.iparam1 = punch;
        shot.event.iparam2 = punch;
        if id == SCOUT {
            shot.event.fparam1 *= 1000.0;
            shot.event.fparam2 *= 1000.0;
            shot.event.angles = player.angles;
        }
        shot.event.bparam1 = id == SG550;
        out.push(Effect::Shot(shot));
        let gun = self.gun_mut(id).unwrap();
        gun.next_primary = cycle;
        gun.next_secondary = cycle;
        gun.next_idle = 1.8;
        let p = &mut player.punchangle;
        if id == SCOUT {
            p[0] -= 2.0;
        } else {
            let hi = if id == G3SG1 { 1.75 } else { 1.25 };
            p[0] -= shared_float(input.seed + 4, 0.75, hi) + p[0] * 0.25;
            p[1] += shared_float(input.seed + 5, -0.75, 0.75);
        }
    }

    /// Scout, g3sg1, sg550: 90 → 40 → 15 → 90.
    pub(super) fn sniper_zoom(&mut self, id: u8, out: &mut Vec<Effect>) {
        self.fov = match self.fov {
            90 => 40,
            40 => 15,
            15 => 90,
            other => other,
        };
        self.gun_mut(id).unwrap().next_secondary = 0.3;
        out.push(Effect::Sound {
            sample: "weapons/zoom.wav",
            channel: CHAN_ITEM,
            volume: 0.2,
            attenuation: 2.4,
            pitch: 100,
        });
        out.push(Effect::Hud);
    }

    pub(super) fn shotgun_fire(
        &mut self,
        id: u8,
        input: &Input,
        player: &mut PlayerState,
        out: &mut Vec<Effect>,
    ) {
        if self.gun(id).unwrap().clip <= 0 {
            self.shotgun_reload(id, out);
            let gun = self.gun_mut(id).unwrap();
            if gun.clip == 0 {
                out.push(Effect::Sound {
                    sample: "weapons/dryfire_rifle.wav",
                    channel: super::CHAN_WEAPON,
                    volume: 0.8,
                    attenuation: 0.8,
                    pitch: 100,
                });
            }
            self.gun_mut(id).unwrap().next_primary = 1.0;
            return;
        }
        let gun = self.gun_mut(id).unwrap();
        gun.clip -= 1;
        let clip = gun.clip;
        out.push(Effect::Hud);
        let (count, distance, cone) = if id == M3 {
            (9, 3000.0, 0.0675)
        } else {
            (6, 3048.0, 0.0725)
        };
        let angles = std::array::from_fn(|i| player.v_angle[i] + player.punchangle[i]);
        let [fwd, right, up] = angle_vectors(angles);
        let dirs = (0..count)
            .map(|_| {
                loop {
                    let x = engine_float(self, -0.5, 0.5) + engine_float(self, -0.5, 0.5);
                    let y = engine_float(self, -0.5, 0.5) + engine_float(self, -0.5, 0.5);
                    if x * x + y * y <= 1.0 {
                        break std::array::from_fn(|i| {
                            fwd[i] + x * cone * right[i] + y * cone * up[i]
                        });
                    }
                }
            })
            .collect();
        let mut event = super::EventArgs::default();
        if id == XM1014 {
            event.iparam1 = 7;
            event.bparam1 = clip == 0;
        }
        out.push(Effect::Pellets(Pellets {
            weapon: id,
            src: eye(player),
            dirs,
            distance,
            event,
        }));
        let (cycle, idle) = match (id, clip > 0) {
            (M3, true) => (0.875, 2.5),
            (M3, false) => (0.875, 0.875),
            (_, true) => (0.25, 2.25),
            _ => (0.25, 0.75),
        };
        let gun = self.gun_mut(id).unwrap();
        gun.next_primary = cycle;
        gun.next_secondary = cycle;
        gun.next_idle = idle;
        gun.special_reload = 0;
        let (lo, hi) = match (id, player.on_ground()) {
            (M3, true) => (4, 6),
            (M3, false) => (8, 11),
            (_, true) => (3, 5),
            _ => (7, 10),
        };
        player.punchangle[0] -= shared_long(input.seed + 1, lo, hi) as f32;
    }

    /// The shell-by-shell reload; one step per call.
    pub(super) fn shotgun_reload(&mut self, id: u8, out: &mut Vec<Effect>) -> bool {
        let max = weapon(id).unwrap().clip;
        let reserve = self.reserve(5);
        let gun = self.gun(id).unwrap();
        if reserve <= 0 || gun.clip >= max || gun.next_primary > 0.0 {
            return false;
        }
        match gun.special_reload {
            0 => {
                self.weaponanim = 5;
                self.next_attack = 0.55;
                let gun = self.gun_mut(id).unwrap();
                gun.special_reload = 1;
                gun.next_secondary = 0.55;
                gun.next_idle = 0.55;
                gun.next_primary = 0.55;
                out.push(Effect::Reloading);
            }
            1 => {
                if gun.next_idle > 0.0 {
                    return false;
                }
                let delay = if id == M3 { 0.45 } else { 0.3 };
                if id == XM1014 {
                    let sample =
                        ["weapons/reload1.wav", "weapons/reload3.wav"][self.random(2) as usize];
                    let pitch = 85 + self.random(32) as u8;
                    out.push(Effect::Sound {
                        sample,
                        channel: CHAN_ITEM,
                        volume: 1.0,
                        attenuation: 0.8,
                        pitch,
                    });
                }
                self.weaponanim = 3;
                let gun = self.gun_mut(id).unwrap();
                gun.special_reload = 2;
                gun.next_idle = delay;
                gun.next_reload = delay;
            }
            _ => {
                let gun = self.gun_mut(id).unwrap();
                gun.clip += 1;
                gun.special_reload = 1;
                self.ammo[5] -= 1;
                out.push(Effect::Hud);
            }
        }
        true
    }

    pub(super) fn shotgun_idle(&mut self, id: u8, out: &mut Vec<Effect>) {
        let max = weapon(id).unwrap().clip;
        let reserve = self.reserve(5);
        let gun = self.gun(id).unwrap();
        if gun.next_idle >= 0.0 {
            return;
        }
        if gun.clip == 0 && gun.special_reload == 0 && reserve > 0 {
            self.shotgun_reload(id, out);
        } else if gun.special_reload != 0 {
            if gun.clip != max && reserve > 0 {
                self.shotgun_reload(id, out);
            } else {
                self.weaponanim = 4;
                let gun = self.gun_mut(id).unwrap();
                gun.special_reload = 0;
                gun.next_idle = 1.5;
            }
        } else {
            self.weaponanim = 0;
        }
    }
}
