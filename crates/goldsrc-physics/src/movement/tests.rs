use super::*;
use crate::{PhysEnt, SOLID_BBOX};

fn flat_floor() -> Vec<PhysEnt<'static>> {
    vec![PhysEnt::bbox(
        [0.0; 3],
        [-4096.0, -4096.0, -64.0],
        [4096.0, 4096.0, 0.0],
        SOLID_BBOX,
    )]
}

/// Floor that ends at x = 0 (nothing beyond).
fn ledge() -> Vec<PhysEnt<'static>> {
    vec![PhysEnt::bbox(
        [0.0; 3],
        [-4096.0, -4096.0, -64.0],
        [0.0, 4096.0, 0.0],
        SOLID_BBOX,
    )]
}

fn standing_at(origin: Vec3) -> PlayerState {
    let mut s = PlayerState::spawned(origin, [0.0; 3]);
    s.flags |= FL_ONGROUND;
    s.ground_entity = Some(0);
    s
}

fn cmd(msec: u8) -> Command {
    Command {
        msec,
        ..Command::default()
    }
}

fn hspeed(v: Vec3) -> f32 {
    (v[0] * v[0] + v[1] * v[1]).sqrt()
}

fn step(s: &mut PlayerState, c: &Command, ents: &[PhysEnt<'_>], t: &mut f64) -> MoveOutcome {
    *t += f64::from(c.msec) * 0.001;
    run_command(s, c, &MoveVars::default(), ents, &[], *t)
}

#[test]
fn frametime_rounds_through_double() {
    assert_eq!(frametime(10), 0.01f32);
    assert_ne!(frametime(10), 10.0f32 * 0.001f32);
    assert_eq!(frametime(10).to_bits(), 0x3C23_D70A);
}

#[test]
fn clip_velocity_floor_wall_and_dead_zone() {
    let mut out = [0.0; 3];
    assert_eq!(
        clip_velocity([100.0, 0.0, -50.0], [0.0, 0.0, 1.0], &mut out, 1.0),
        1
    );
    assert_eq!(out, [100.0, 0.0, 0.0]);
    assert_eq!(
        clip_velocity([-100.0, 50.0, 0.0], [1.0, 0.0, 0.0], &mut out, 1.0),
        2
    );
    assert_eq!(out, [0.0, 50.0, 0.0]);
    clip_velocity([10.0, 0.05, -0.09], [1.0, 0.0, 0.0], &mut out, 1.0);
    assert_eq!(out, [0.0, 0.0, 0.0]);
    clip_velocity([-100.0, 0.0, 0.0], [1.0, 0.0, 0.0], &mut out, 2.0);
    assert_eq!(out, [100.0, 0.0, 0.0]);
}

#[test]
fn bunnyhop_cap_crops_to_096_maxspeed() {
    let v = bunnyhop_cap([400.0, 0.0, 0.0], 250.0);
    assert!((v[0] - 240.0).abs() < 1e-4, "{v:?}");
    assert_eq!(bunnyhop_cap([300.0, 0.0, 0.0], 250.0), [300.0, 0.0, 0.0]);
    assert_eq!(bunnyhop_cap([400.0, 0.0, 0.0], 0.0), [400.0, 0.0, 0.0]);
}

#[test]
fn stamina_and_spline() {
    assert!((stamina_ratio(STAMINA_RESET) - 0.75).abs() < 1e-6);
    assert_eq!(stamina_ratio(0.0), 1.0);
    assert_eq!(spline_fraction(0.4, 2.5), 1.0);
    assert_eq!(spline_fraction(0.2, 2.5), 0.5);
    assert_eq!(spline_fraction(0.0, 2.5), 0.0);
}

#[test]
fn punch_angle_decays() {
    let p = drop_punch_angle([10.0, 0.0, 0.0], 0.01);
    assert!((p[0] - 9.85).abs() < 1e-5, "{p:?}");
    assert_eq!(drop_punch_angle([0.1, 0.0, 0.0], 0.01), [0.0; 3]);
    assert_eq!(calc_roll([0.0; 3], [0.0, 300.0, 0.0], 0.0, 0.0), 0.0);
}

#[test]
fn ground_friction_values() {
    let ents = flat_floor();
    let mut t = 0.0;
    let mut s = standing_at([0.0, 0.0, 36.0]);
    s.velocity = [250.0, 0.0, 0.0];
    step(&mut s, &cmd(10), &ents, &mut t);
    assert!((s.velocity[0] - 240.0).abs() < 1e-3, "{:?}", s.velocity);
    assert_eq!(s.velocity[2], 0.0);
    assert!((s.origin[0] - 2.4).abs() < 1e-4);

    // Below stopspeed the drop is the constant stopspeed * friction * frametime = 3.
    s.velocity = [50.0, 0.0, 0.0];
    step(&mut s, &cmd(10), &ents, &mut t);
    assert!((s.velocity[0] - 47.0).abs() < 1e-3, "{:?}", s.velocity);
}

#[test]
fn edge_friction_doubles_near_a_drop() {
    let ents = ledge();
    let mut t = 0.0;
    let mut s = standing_at([8.0, 0.0, 36.0]);
    s.velocity = [250.0, 0.0, 0.0];
    step(&mut s, &cmd(10), &ents, &mut t);
    assert!((s.velocity[0] - 230.0).abs() < 1e-3, "{:?}", s.velocity);
}

#[test]
fn ground_accelerate_from_rest() {
    let ents = flat_floor();
    let mut t = 0.0;
    let mut s = standing_at([0.0, 0.0, 36.0]);
    let c = Command {
        forward_move: 250.0,
        ..cmd(10)
    };
    step(&mut s, &c, &ents, &mut t);
    assert!((s.velocity[0] - 12.5).abs() < 1e-4, "{:?}", s.velocity);
    for _ in 0..100 {
        step(&mut s, &c, &ents, &mut t);
    }
    assert!((hspeed(s.velocity) - 250.0).abs() < 1e-3);
}

#[test]
fn forward_move_clamped_to_weapon_speed() {
    let ents = flat_floor();
    let mut t = 0.0;
    let mut s = standing_at([0.0, 0.0, 36.0]);
    s.maxspeed = 210.0;
    let c = Command {
        forward_move: 400.0,
        ..cmd(10)
    };
    for _ in 0..200 {
        step(&mut s, &c, &ents, &mut t);
    }
    assert!((hspeed(s.velocity) - 210.0).abs() < 1e-3);
}

#[test]
fn jump_velocity_and_stamina() {
    let ents = flat_floor();
    let mut t = 0.0;
    let mut s = standing_at([0.0, 0.0, 36.0]);
    let jump = Command {
        buttons: IN_JUMP,
        ..cmd(10)
    };
    let out = step(&mut s, &jump, &ents, &mut t);
    assert!(out.jumped);
    // 268.33 minus two half-frames of gravity (in PM_Jump and after the move).
    assert!(
        (s.velocity[2] - 260.328_16).abs() < 1e-3,
        "{:?}",
        s.velocity
    );
    assert_eq!(s.fuser2, STAMINA_RESET);
    assert!(!s.on_ground());

    // Holding jump does not re-jump on landing.
    let mut landed = None;
    for _ in 0..200 {
        let out = step(&mut s, &jump, &ents, &mut t);
        assert!(!out.jumped);
        landed = landed.or(out.landed_velocity);
    }
    assert!(s.on_ground());
    assert!(landed.is_some_and(|v| v > 250.0), "{landed:?}");
    // Traces stop DIST_EPSILON short of the plane.
    assert_eq!(s.origin[2], 36.031_25);

    // A jump while stamina is still recovering is lower.
    let mut s = standing_at([0.0, 0.0, 36.0]);
    s.fuser2 = 1010.0;
    step(&mut s, &jump, &ents, &mut t);
    let ratio = stamina_ratio(1000.0);
    let expected = (JUMP_SPEED as f32 as f64 * ratio) as f32 - 8.0;
    assert!((s.velocity[2] - expected).abs() < 1e-3, "{:?}", s.velocity);
}

#[test]
fn bunnyhop_jump_crops_speed() {
    let ents = flat_floor();
    let mut t = 0.0;
    let mut s = standing_at([0.0, 0.0, 36.0]);
    s.velocity = [400.0, 0.0, 0.0];
    let jump = Command {
        buttons: IN_JUMP,
        ..cmd(10)
    };
    step(&mut s, &jump, &ents, &mut t);
    // The cap uses the 3D speed, which includes the first gravity half (-4) of this frame.
    let expected = 400.0 * (300.0 / (400.0f64 * 400.0 + 16.0).sqrt() * 0.8);
    assert!(
        (f64::from(s.velocity[0]) - expected).abs() < 1e-3,
        "{:?}",
        s.velocity
    );
}

#[test]
fn duck_timing_hull_and_view() {
    let ents = flat_floor();
    let mut t = 0.0;
    let mut s = standing_at([0.0, 0.0, 36.0]);
    let duck = Command {
        buttons: IN_DUCK,
        ..cmd(10)
    };
    for k in 0..40 {
        step(&mut s, &duck, &ents, &mut t);
        assert_eq!(s.flags & FL_DUCKING, 0, "command {k}");
        assert_eq!(s.hull(), PlayerHull::Standing);
        assert_eq!(s.origin[2], 36.0);
        if k == 20 {
            assert_eq!(s.duck_time, 800);
            assert!((s.view_ofs[2] - 5.5).abs() < 1e-5, "{}", s.view_ofs[2]);
        }
    }
    step(&mut s, &duck, &ents, &mut t);
    assert_ne!(s.flags & FL_DUCKING, 0);
    assert_eq!(s.view_ofs[2], VEC_DUCK_VIEW);
    assert_eq!(s.origin[2], 18.0);
    assert_eq!(s.mins, [-16.0, -16.0, -18.0]);
    assert!(!s.in_duck);
    assert!(s.on_ground());

    // Ducked movement is slowed to a third.
    let walk = Command {
        forward_move: 250.0,
        ..duck
    };
    for _ in 0..200 {
        step(&mut s, &walk, &ents, &mut t);
    }
    assert!(
        (hspeed(s.velocity) - 83.25).abs() < 0.01,
        "{:?}",
        s.velocity
    );

    step(&mut s, &cmd(10), &ents, &mut t);
    assert_eq!(s.flags & FL_DUCKING, 0);
    assert_eq!(s.view_ofs[2], VEC_VIEW);
    assert_eq!(s.origin[2], 36.0);
    assert_eq!(s.mins, [-16.0, -16.0, -36.0]);
}

#[test]
fn air_duck_is_instant_and_keeps_origin() {
    let ents = flat_floor();
    let mut t = 0.0;
    let mut s = PlayerState::spawned([0.0, 0.0, 200.0], [0.0; 3]);
    let duck = Command {
        buttons: IN_DUCK,
        ..cmd(10)
    };
    step(&mut s, &duck, &ents, &mut t);
    assert_ne!(s.flags & FL_DUCKING, 0);
    assert!(s.origin[2] > 199.0);
}

#[test]
fn long_commands_are_split() {
    let ents = flat_floor();
    let c = Command {
        forward_move: 250.0,
        ..cmd(101)
    };
    let mut a = standing_at([0.0, 0.0, 36.0]);
    run_command(&mut a, &c, &MoveVars::default(), &ents, &[], 1.0);
    let mut b = standing_at([0.0, 0.0, 36.0]);
    for _ in 0..2 {
        run_command(
            &mut b,
            &cmd_with(50, 250.0),
            &MoveVars::default(),
            &ents,
            &[],
            1.0,
        );
    }
    assert_eq!(a.origin, b.origin);
    assert_eq!(a.velocity, b.velocity);
}

fn cmd_with(msec: u8, fwd: f32) -> Command {
    Command {
        forward_move: fwd,
        ..cmd(msec)
    }
}

#[test]
fn step_up_onto_a_stair() {
    let ents = vec![
        flat_floor().remove(0),
        PhysEnt::bbox(
            [0.0; 3],
            [100.0, -500.0, 0.0],
            [500.0, 500.0, 16.0],
            SOLID_BBOX,
        ),
    ];
    let mut t = 0.0;
    let mut s = standing_at([0.0, 0.0, 36.0]);
    for _ in 0..100 {
        step(&mut s, &cmd_with(10, 250.0), &ents, &mut t);
    }
    assert!(s.origin[0] > 120.0, "{:?}", s.origin);
    assert_eq!(s.origin[2], 52.031_25);
    assert!(s.on_ground());
}

#[test]
fn noclip_flies_through_everything() {
    let ents = flat_floor();
    let mut t = 0.0;
    let mut s = standing_at([0.0, 0.0, 36.0]);
    s.movetype = MOVETYPE_NOCLIP;
    let c = Command {
        view_angles: [90.0, 0.0, 0.0],
        ..cmd_with(10, 250.0)
    };
    for _ in 0..100 {
        step(&mut s, &c, &ents, &mut t);
    }
    assert!(s.origin[2] < -200.0, "{:?}", s.origin);
    assert_eq!(s.velocity, [0.0; 3]);
}

#[test]
fn dead_player_tosses_and_stops() {
    let ents = flat_floor();
    let mut t = 0.0;
    let mut s = PlayerState::spawned([0.0, 0.0, 100.0], [0.0; 3]);
    s.health = 0.0;
    s.deadflag = DEAD_DEAD;
    s.movetype = MOVETYPE_TOSS;
    for _ in 0..200 {
        step(&mut s, &cmd_with(10, 250.0), &ents, &mut t);
    }
    assert_eq!(s.view_ofs[2], DEAD_VIEWHEIGHT);
    assert_eq!(s.velocity, [0.0; 3]);
    assert!(s.on_ground());
    assert!((s.origin[2] - 36.0).abs() < 0.1, "{:?}", s.origin);
    assert_eq!(s.movetype, MOVETYPE_TOSS);
}

#[test]
fn roaming_spectator_flies_freely() {
    let ents = flat_floor();
    let mut t = 0.0;
    let mut s = PlayerState::spawned([0.0, 0.0, 100.0], [0.0; 3]);
    s.iuser1 = OBS_ROAMING;
    for _ in 0..100 {
        step(&mut s, &cmd_with(10, 250.0), &ents, &mut t);
    }
    assert!(s.origin[0] > 100.0);
    assert_eq!(s.origin[2], 100.0);
}

#[test]
fn stuck_check_rate_limit_and_small_offsets() {
    let ents = flat_floor();
    let vars = MoveVars::default();
    let mut s = standing_at([0.0, 0.0, 35.5]);
    let out = run_command(&mut s, &cmd(10), &vars, &ents, &[], 10.0);
    assert!(out.touched.contains(&0));
    // One offset is tried per check; the first (-0.125 z) is still in solid.
    assert_eq!(s.origin, [0.0, 0.0, 35.5]);
    assert_eq!(s.stuck_index, 1);

    // Within 50 ms of the last check the whole move is skipped.
    s.velocity = [100.0, 0.0, 0.0];
    let before = s.clone();
    run_command(&mut s, &cmd_with(10, 250.0), &vars, &ents, &[], 10.03);
    assert_eq!(s.origin, before.origin);
    assert_eq!(s.velocity, before.velocity);
    assert_eq!(s.stuck_check_time, 10.0);

    // Offset 18 (+1 z) is the first free one, but below index 27 it is not applied.
    let mut t = 10.0;
    for _ in 0..17 {
        t += 0.06;
        run_command(&mut s, &cmd(10), &vars, &ents, &[], t);
    }
    assert_eq!(s.stuck_index, 18);
    run_command(&mut s, &cmd(10), &vars, &ents, &[], t + 0.06);
    assert_eq!(s.stuck_index, 0);
    assert_eq!(s.origin[..2], [0.0, 0.0]);
    assert!(s.origin[2] < 36.0);
}

#[test]
fn stuck_table_layout() {
    let t = stuck_table();
    assert_eq!(t[0], [0.0, 0.0, -0.125]);
    assert_eq!(t[3], [0.0, -0.125, 0.0]);
    assert_eq!(t[9], [-0.125, -0.125, -0.125]);
    assert_eq!(t[17], [0.0, 0.0, 0.0]);
    assert_eq!(t[18], [0.0, 0.0, 1.0]);
    assert_eq!(t[26], [-2.0, -2.0, 0.0]);
    assert_eq!(t[52], [2.0, 2.0, 6.0]);
    assert_eq!(t[53], [0.0; 3]);
}

mod dust2 {
    use super::*;
    use crate::{CollisionMap, PlayerHulls, player_trace, test_player_position};
    use goldsrc_bsp::Bsp;

    fn load() -> Option<(Bsp, CollisionMap)> {
        use std::path::PathBuf;

        let base = std::env::var_os("GOLDRUST_TEST_GAME")
            .map(PathBuf::from)
            .or_else(|| {
                let home = PathBuf::from(std::env::var_os("HOME")?);
                Some(home.join(".steam/steam/steamapps/common/Half-Life"))
            })?;
        let path = base.join("cstrike/maps/de_dust2.bsp");
        if !path.exists() {
            eprintln!("skipping: {} not found", path.display());
            return None;
        }
        let bsp = Bsp::from_file(&path).expect("parse de_dust2");
        let map = CollisionMap::from_bsp(&bsp);
        Some((bsp, map))
    }

    fn spawns(bsp: &Bsp) -> Vec<Vec3> {
        bsp.entities()
            .iter()
            .filter(|e| {
                matches!(
                    e.classname(),
                    Some("info_player_start" | "info_player_deathmatch")
                )
            })
            .filter_map(|e| {
                let mut it = e.get("origin")?.split_whitespace().map(str::parse::<f32>);
                Some([it.next()?.ok()?, it.next()?.ok()?, it.next()?.ok()?])
            })
            .collect()
    }

    struct Sim<'a> {
        ents: Vec<PhysEnt<'a>>,
        s: PlayerState,
        t: f64,
    }

    impl<'a> Sim<'a> {
        fn new(map: &'a CollisionMap, origin: Vec3) -> Self {
            let mut sim = Sim {
                ents: vec![PhysEnt::world(map)],
                s: PlayerState::spawned(origin, [0.0; 3]),
                t: 100.0,
            };
            for _ in 0..100 {
                sim.run(&cmd(10));
            }
            sim
        }

        fn run(&mut self, c: &Command) -> MoveOutcome {
            self.t += f64::from(c.msec) * 0.001;
            run_command(
                &mut self.s,
                c,
                &MoveVars::default(),
                &self.ents,
                &[],
                self.t,
            )
        }

        fn free(&self) -> bool {
            test_player_position(
                &self.ents,
                &PlayerHulls::default(),
                self.s.hull(),
                self.s.origin,
                Ignore::None,
            )
            .is_none()
        }

        /// Clear straight run of `dist` units along `yaw` at step height.
        fn clear_ahead(&self, yaw: f32, dist: f32) -> bool {
            let o = self.s.origin;
            let (sy, cy) = yaw.to_radians().sin_cos();
            let start = [o[0], o[1], o[2] + 18.0];
            let end = [o[0] + cy * dist, o[1] + sy * dist, o[2] + 18.0];
            let tr = player_trace(
                &self.ents,
                &PlayerHulls::default(),
                PlayerHull::Standing,
                start,
                end,
                0,
                Ignore::None,
            );
            tr.fraction == 1.0
        }
    }

    fn fwd(yaw: f32) -> Command {
        Command {
            view_angles: [0.0, yaw, 0.0],
            forward_move: 250.0,
            ..cmd(10)
        }
    }

    #[test]
    fn spawns_settle_onto_floor() {
        let Some((bsp, map)) = load() else { return };
        for origin in spawns(&bsp) {
            let sim = Sim::new(&map, origin);
            assert!(sim.s.on_ground(), "{origin:?} -> {:?}", sim.s.origin);
            assert!(sim.free());
            assert_eq!(sim.s.velocity, [0.0; 3]);
            assert!((sim.s.origin[2] - origin[2]).abs() < 40.0);
        }
    }

    #[test]
    fn run_accelerate_stop_and_jump() {
        let Some((bsp, map)) = load() else { return };
        let mut found = None;
        'outer: for origin in spawns(&bsp) {
            let sim = Sim::new(&map, origin);
            for k in 0..16 {
                let yaw = k as f32 * 22.5;
                if sim.clear_ahead(yaw, 400.0) {
                    found = Some((origin, yaw));
                    break 'outer;
                }
            }
        }
        let (origin, yaw) = found.expect("a spawn with open space");

        let mut sim = Sim::new(&map, origin);
        let z0 = sim.s.origin[2];
        for _ in 0..100 {
            sim.run(&fwd(yaw));
            assert!(sim.free());
        }
        let speed = hspeed(sim.s.velocity);
        assert!((speed - 250.0).abs() < 1.0, "speed {speed}");
        assert!(sim.s.on_ground());

        // Release: replay the friction recurrence (4% per tick above stopspeed, 3 u/s below).
        let mut v = speed;
        let mut expected = 0.0;
        while v >= 1.0 {
            v = if v < 75.0 {
                (v - 3.0).max(0.0)
            } else {
                v * 0.96
            };
            if v >= 1.0 {
                expected += v * 0.01;
            }
        }
        let start = sim.s.origin;
        for _ in 0..150 {
            sim.run(&Command {
                view_angles: [0.0, yaw, 0.0],
                ..cmd(10)
            });
        }
        assert_eq!(sim.s.velocity, [0.0; 3]);
        let moved = hspeed(sub(sim.s.origin, start));
        assert!((moved - expected).abs() < 1.0, "{moved} vs {expected}");
        assert!((sim.s.origin[2] - z0).abs() < 1.0);

        // Jump in place: ~45 units, then back on the same floor.
        let z = sim.s.origin[2];
        let out = sim.run(&Command {
            buttons: IN_JUMP,
            ..cmd(10)
        });
        assert!(out.jumped);
        let mut peak: f32 = 0.0;
        for _ in 0..150 {
            sim.run(&cmd(10));
            peak = peak.max(sim.s.origin[2] - z);
        }
        assert!((44.5..=45.2).contains(&peak), "peak {peak}");
        assert!(sim.s.on_ground());
        assert!((sim.s.origin[2] - z).abs() < 0.01);
    }

    #[test]
    fn walking_into_walls_never_sticks() {
        let Some((bsp, map)) = load() else { return };
        for origin in spawns(&bsp).into_iter().step_by(3) {
            for k in 0..8 {
                let mut sim = Sim::new(&map, origin);
                for i in 0..300 {
                    let c = Command {
                        side_move: if i % 50 < 25 { 100.0 } else { -100.0 },
                        ..fwd(k as f32 * 45.0 + 10.0)
                    };
                    sim.run(&c);
                    assert!(sim.free(), "stuck at {:?}", sim.s.origin);
                }
            }
        }
    }

    #[test]
    fn duck_on_map_follows_schedule() {
        let Some((bsp, map)) = load() else { return };
        let mut sim = Sim::new(&map, spawns(&bsp)[0]);
        let z = sim.s.origin[2];
        let duck = Command {
            buttons: IN_DUCK,
            ..cmd(10)
        };
        for _ in 0..40 {
            sim.run(&duck);
            assert_eq!(sim.s.hull(), PlayerHull::Standing);
        }
        sim.run(&duck);
        assert_eq!(sim.s.hull(), PlayerHull::Ducked);
        assert_eq!(sim.s.view_ofs[2], 12.0);
        assert_eq!(sim.s.origin[2], z - 18.0);
        assert!(sim.free());
        sim.run(&cmd(10));
        assert_eq!(sim.s.hull(), PlayerHull::Standing);
        assert_eq!(sim.s.origin[2], z);
        assert!(sim.free());
    }

    #[test]
    fn long_random_walk_stays_in_the_world() {
        let Some((bsp, map)) = load() else { return };
        let world = map.models()[0];
        let mut rng: u64 = 0x2545_F491_4F6C_DD1D;
        let mut next = move || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };
        for origin in spawns(&bsp).into_iter().step_by(5) {
            let mut sim = Sim::new(&map, origin);
            let mut yaw = 0.0f32;
            let mut c = cmd(10);
            for i in 0..6000 {
                if i % 20 == 0 {
                    let r = next();
                    c.forward_move = [250.0, 250.0, -250.0, 0.0][(r & 3) as usize];
                    c.side_move = [0.0, 250.0, -250.0, 0.0][((r >> 2) & 3) as usize];
                    c.buttons = 0;
                    if r >> 4 & 3 == 0 {
                        c.buttons |= IN_JUMP;
                    }
                    if r >> 6 & 7 == 0 {
                        c.buttons |= IN_DUCK;
                    }
                    yaw += ((r >> 8) % 90) as f32 - 45.0;
                    c.msec = [10, 10, 16, 5, 60, 1, 13, 10][((r >> 16) & 7) as usize];
                } else if c.buttons & IN_JUMP != 0 && i % 2 == 0 {
                    c.buttons &= !IN_JUMP;
                } else if i % 2 == 0 && next() & 3 == 0 {
                    c.buttons |= IN_JUMP;
                }
                c.view_angles = [0.0, yaw.rem_euclid(360.0), 0.0];
                sim.run(&c);
                let o = sim.s.origin;
                assert!(sim.free(), "in solid at {o:?} (step {i})");
                for a in 0..3 {
                    assert!(o[a] > world.mins[a] && o[a] < world.maxs[a], "{o:?}");
                }
            }
        }
    }
}
