use super::*;

fn axial(axis: u32, dist: f32) -> HullPlane {
    let mut normal = [0.0; 3];
    normal[axis as usize] = 1.0;
    HullPlane {
        normal,
        dist,
        kind: axis,
    }
}

fn node(plane: u32, front: i32, back: i32) -> HullNode {
    HullNode {
        plane,
        children: [front, back],
    }
}

fn hull<'a>(nodes: &'a [HullNode], planes: &'a [HullPlane]) -> Hull<'a> {
    Hull {
        nodes,
        planes,
        first: 0,
        last: nodes.len() as i32 - 1,
        clip_mins: [0.0; 3],
        clip_maxs: [0.0; 3],
    }
}

// Solid below z = 0; the second node only exists so the hull has more than one node.
fn floor() -> ([HullNode; 2], [HullPlane; 2]) {
    (
        [
            node(0, 1, CONTENTS_SOLID),
            node(1, CONTENTS_SOLID, CONTENTS_EMPTY),
        ],
        [axial(2, 0.0), axial(0, 1000.0)],
    )
}

#[test]
fn floor_hit_exact_fraction() {
    let (nodes, planes) = floor();
    let h = hull(&nodes, &planes);
    // t1 - t2 = 16 and t1 - epsilon = 8, so the crossing is exactly halfway.
    let tr = h.trace([0.0, 0.0, 8.03125], [0.0, 0.0, -7.96875]);
    assert!(!tr.allsolid && !tr.startsolid && tr.inopen && !tr.inwater);
    assert_eq!(tr.fraction, 0.5);
    assert_eq!(tr.endpos, [0.0, 0.0, 0.03125]);
    assert_eq!(tr.plane.normal, [0.0, 0.0, 1.0]);
    assert_eq!(tr.plane.dist, 0.0);
}

#[test]
fn floor_miss_and_contents() {
    let (nodes, planes) = floor();
    let h = hull(&nodes, &planes);
    let tr = h.trace([0.0, 0.0, 10.0], [50.0, 0.0, 1.0]);
    assert_eq!(tr.fraction, 1.0);
    assert!(!tr.allsolid && tr.inopen);
    assert_eq!(tr.endpos, [50.0, 0.0, 1.0]);
    assert_eq!(h.point_contents([0.0, 0.0, 0.0]), CONTENTS_EMPTY);
    assert_eq!(h.point_contents([0.0, 0.0, -0.001]), CONTENTS_SOLID);
    assert_eq!(h.point_contents([2000.0, 0.0, 5.0]), CONTENTS_SOLID);
}

#[test]
fn trace_inside_solid_is_allsolid() {
    let (nodes, planes) = floor();
    let tr = hull(&nodes, &planes).trace([0.0, 0.0, -10.0], [0.0, 0.0, -20.0]);
    assert!(tr.allsolid && tr.startsolid);
    assert_eq!(tr.fraction, 1.0);
}

#[test]
fn leaving_solid_sets_startsolid_only() {
    let (nodes, planes) = floor();
    let tr = hull(&nodes, &planes).trace([0.0, 0.0, -10.0], [0.0, 0.0, 10.0]);
    assert!(tr.startsolid && !tr.allsolid && tr.inopen);
    assert_eq!(tr.fraction, 1.0);
}

#[test]
fn single_node_hull_is_empty_in_pmove() {
    let nodes = [node(0, CONTENTS_EMPTY, CONTENTS_SOLID)];
    let planes = [axial(2, 0.0)];
    let h = hull(&nodes, &planes);
    assert_eq!(h.point_contents([0.0, 0.0, -100.0]), CONTENTS_EMPTY);
    let tr = h.trace([0.0, 0.0, 10.0], [0.0, 0.0, -10.0]);
    assert_eq!(tr.fraction, 1.0);
    assert!(tr.inopen && !tr.allsolid);
}

#[test]
fn water_leaf_sets_inwater() {
    let nodes = [
        node(0, 1, CONTENTS_WATER),
        node(1, CONTENTS_EMPTY, CONTENTS_EMPTY),
    ];
    let planes = [axial(2, 0.0), axial(0, 1000.0)];
    let tr = hull(&nodes, &planes).trace([0.0, 0.0, 10.0], [0.0, 0.0, -10.0]);
    assert_eq!(tr.fraction, 1.0);
    assert!(tr.inopen && tr.inwater && !tr.allsolid);
}

#[test]
fn sloped_plane_uses_dot_product() {
    let n = std::f32::consts::FRAC_1_SQRT_2;
    let planes = [
        HullPlane {
            normal: [n, 0.0, n],
            dist: 0.0,
            kind: 3,
        },
        axial(0, 1000.0),
    ];
    let nodes = [
        node(0, 1, CONTENTS_SOLID),
        node(1, CONTENTS_SOLID, CONTENTS_EMPTY),
    ];
    let h = hull(&nodes, &planes);
    let (start, end) = ([0.0, 0.0, 10.0], [0.0, 0.0, -10.0]);
    let tr = h.trace(start, end);
    let t1 = start[0] * n + start[1] * 0.0 + start[2] * n;
    let t2 = end[0] * n + end[1] * 0.0 + end[2] * n;
    let midf = (t1 - DIST_EPSILON) / (t1 - t2);
    assert_eq!(tr.fraction, midf);
    assert_eq!(tr.endpos[2], -20.0 * midf + 10.0);
    assert_eq!(tr.plane.normal, [n, 0.0, n]);
}

#[test]
fn backup_past_zero_keeps_last_point() {
    // Solid for x < 0 and x >= 0.01: the sliver between them is thinner than the epsilon,
    // so the nudged impact point lies back in the solid behind and the backup gives up.
    let planes = [axial(0, 0.0), axial(0, 0.01)];
    let nodes = [
        node(0, 1, CONTENTS_SOLID),
        node(1, CONTENTS_SOLID, CONTENTS_EMPTY),
    ];
    let h = hull(&nodes, &planes);
    let tr = h.trace([-5.0, 0.0, 0.0], [5.0, 0.0, 0.0]);
    assert!(tr.startsolid && !tr.allsolid);

    let midf0 = (-5.0f32 + DIST_EPSILON) / (-5.0 - 5.0);
    let x0 = 10.0 * midf0 + -5.0;
    let t1 = x0 - 0.01;
    let t2 = 5.0f32 - 0.01;
    let midf1 = (t1 + DIST_EPSILON) / (t1 - t2);
    let frac = (1.0 - midf0) * midf1 + midf0;
    assert_eq!(tr.fraction, frac);
    assert_eq!(tr.endpos[0], (5.0 - x0) * midf1 + x0);
    assert_eq!(tr.plane.normal, [-1.0, 0.0, 0.0]);
    assert!(tr.plane.normal[1].is_sign_positive());
    assert_eq!(tr.plane.dist, -0.01);
}

#[test]
fn box_hull_exact_hit() {
    let b = BoxHull::new([-16.0; 3], [16.0; 3]);
    let h = b.hull();
    let tr = h.trace([-48.03125, 0.0, 0.0], [15.96875, 0.0, 0.0]);
    assert_eq!(tr.fraction, 0.5);
    assert_eq!(tr.endpos, [-16.03125, 0.0, 0.0]);
    assert_eq!(tr.plane.normal, [-1.0, 0.0, 0.0]);
    assert!(tr.plane.normal.iter().skip(1).all(|c| c.is_sign_positive()));
    assert_eq!(tr.plane.dist, 16.0);
    assert_eq!(h.point_contents([15.9, -15.9, 0.0]), CONTENTS_SOLID);
    assert_eq!(h.point_contents([16.0, 0.0, 0.0]), CONTENTS_EMPTY);
    assert_eq!(h.point_contents([0.0, 0.0, -16.0]), CONTENTS_SOLID);
    assert_eq!(h.point_contents([0.0, 0.0, -16.001]), CONTENTS_EMPTY);
}

#[test]
fn player_trace_against_box_entity() {
    // A 32-unit box at x = 100, swept with the standing hull from the origin.
    let ents = [PhysEnt::bbox(
        [100.0, 0.0, 0.0],
        [-16.0; 3],
        [16.0; 3],
        SOLID_BBOX,
    )];
    let hulls = PlayerHulls::default();
    let tr = player_trace(
        &ents,
        &hulls,
        PlayerHull::Standing,
        [0.0; 3],
        [100.0, 0.0, 0.0],
        PM_NORMAL,
        Ignore::None,
    );
    assert_eq!(tr.ent, Some(0));
    // Expanded box face at x = 100 - 32 = 68, pulled back by the epsilon.
    let midf = (-68.0f32 + DIST_EPSILON) / (-68.0 - 32.0);
    assert_eq!(tr.fraction, midf);
    assert_eq!(tr.endpos, [100.0 * midf, 0.0, 0.0]);
    assert_eq!(tr.plane.normal, [-1.0, 0.0, 0.0]);

    let ignored = player_trace(
        &ents,
        &hulls,
        PlayerHull::Standing,
        [0.0; 3],
        [100.0, 0.0, 0.0],
        PM_NORMAL,
        Ignore::Index(0),
    );
    assert_eq!(ignored.fraction, 1.0);
    assert_eq!(ignored.ent, None);
    assert_eq!(ignored.endpos, [100.0, 0.0, 0.0]);

    let stuck = test_player_position(
        &ents,
        &hulls,
        PlayerHull::Standing,
        [70.0, 0.0, 40.0],
        Ignore::None,
    );
    assert_eq!(stuck, Some(0));
    let free = test_player_position(
        &ents,
        &hulls,
        PlayerHull::Ducked,
        [100.0, 0.0, 40.0],
        Ignore::None,
    );
    assert_eq!(free, None);
}

#[test]
fn hull_index_mapping() {
    assert_eq!(PlayerHull::Standing.bsp_hull(), HULL_STANDING);
    assert_eq!(PlayerHull::Ducked.bsp_hull(), HULL_DUCKED);
    assert_eq!(PlayerHull::Point.bsp_hull(), HULL_POINT);
    assert_eq!(PlayerHull::Large.bsp_hull(), HULL_LARGE);
    let hulls = PlayerHulls::default();
    for ph in [
        PlayerHull::Standing,
        PlayerHull::Ducked,
        PlayerHull::Point,
        PlayerHull::Large,
    ] {
        let (mins, maxs) = HULL_SIZES[ph.bsp_hull()];
        assert_eq!(mins, hulls.mins[ph as usize]);
        assert_eq!(maxs, hulls.maxs[ph as usize]);
    }
}

#[test]
fn angle_vectors_identity_and_yaw() {
    assert_eq!(
        angle_vectors([0.0; 3]),
        [[1.0, 0.0, -0.0], [0.0, -1.0, -0.0], [0.0, 0.0, 1.0]]
    );
    let [f, r, u] = angle_vectors([0.0, 90.0, 0.0]);
    assert!((f[1] - 1.0).abs() < 1e-6 && f[0].abs() < 1e-6);
    assert!((r[0] - 1.0).abs() < 1e-6);
    assert_eq!(u[2], 1.0);
    let t = angle_vectors_transpose([10.0, 20.0, 30.0]);
    let a = angle_vectors([10.0, 20.0, 30.0]);
    for i in 0..3 {
        for j in 0..3 {
            let expected = if j == 1 { -a[j][i] } else { a[j][i] };
            assert!((t[i][j] - expected).abs() < 1e-6);
        }
    }
}

mod dust2 {
    use super::*;
    use goldsrc_bsp::Bsp;

    pub(super) fn load() -> Option<(Bsp, CollisionMap)> {
        let home = std::env::var_os("HOME")?;
        let path = std::path::Path::new(&home)
            .join(".steam/steam/steamapps/common/Half-Life/cstrike/maps/de_dust2.bsp");
        if !path.exists() {
            eprintln!("skipping: {} not found", path.display());
            return None;
        }
        let bsp = Bsp::from_file(&path).expect("parse de_dust2");
        let map = CollisionMap::from_bsp(&bsp);
        Some((bsp, map))
    }

    fn parse_vec(s: &str) -> Option<Vec3> {
        let mut it = s.split_whitespace().map(|v| v.parse::<f32>().ok());
        Some([it.next()??, it.next()??, it.next()??])
    }

    pub(super) fn spawns(bsp: &Bsp) -> Vec<Vec3> {
        bsp.entities()
            .iter()
            .filter(|e| {
                matches!(
                    e.classname(),
                    Some("info_player_start" | "info_player_deathmatch")
                )
            })
            .filter_map(|e| parse_vec(e.get("origin")?))
            .collect()
    }

    /// Floor height under a standing player at `origin`.
    fn ground_under(map: &CollisionMap, origin: Vec3) -> f32 {
        let ents = [PhysEnt::world(map)];
        let end = [origin[0], origin[1], origin[2] - 256.0];
        let hulls = PlayerHulls::default();
        let tr = player_trace(
            &ents,
            &hulls,
            PlayerHull::Standing,
            origin,
            end,
            0,
            Ignore::None,
        );
        assert!(tr.fraction < 1.0);
        tr.endpos[2] - 36.0
    }

    #[test]
    fn spawns_stand_on_ground() {
        let Some((bsp, map)) = load() else { return };
        let ents = [PhysEnt::world(&map)];
        let hulls = PlayerHulls::default();
        let spawns = spawns(&bsp);
        assert!(spawns.len() >= 20, "found {} spawns", spawns.len());
        for origin in spawns {
            let stuck =
                test_player_position(&ents, &hulls, PlayerHull::Standing, origin, Ignore::None);
            assert_eq!(stuck, None, "spawn {origin:?} is stuck");
            let end = [origin[0], origin[1], origin[2] - 256.0];
            let tr = player_trace(
                &ents,
                &hulls,
                PlayerHull::Standing,
                origin,
                end,
                PM_NORMAL,
                Ignore::None,
            );
            assert!(!tr.startsolid && !tr.allsolid, "spawn {origin:?}");
            assert_eq!(tr.ent, Some(0));
            let drop = origin[2] - tr.endpos[2];
            // Map spawns float up to ~28 units; the game lets players fall onto the floor.
            assert!(
                (0.0..=32.0).contains(&drop),
                "spawn {origin:?} drops {drop}"
            );
            assert!(tr.plane.normal[2] > 0.7, "spawn {origin:?} floor {tr:?}");
        }
    }

    #[test]
    fn horizontal_trace_hits_wall() {
        let Some((bsp, map)) = load() else { return };
        let ents = [PhysEnt::world(&map)];
        let hulls = PlayerHulls::default();
        let origin = spawns(&bsp)[0];
        for dir in [[1.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [0.0, -1.0]] {
            let end = [
                origin[0] + dir[0] * 8192.0,
                origin[1] + dir[1] * 8192.0,
                origin[2],
            ];
            let tr = player_trace(
                &ents,
                &hulls,
                PlayerHull::Standing,
                origin,
                end,
                PM_NORMAL,
                Ignore::None,
            );
            assert!(tr.fraction < 1.0 && tr.fraction > 0.0, "{dir:?}: {tr:?}");
            assert!(!tr.startsolid);
            // Normal opposes the motion.
            assert!(tr.plane.normal[0] * dir[0] + tr.plane.normal[1] * dir[1] < 0.0);
            let stuck =
                test_player_position(&ents, &hulls, PlayerHull::Standing, tr.endpos, Ignore::None);
            assert_eq!(stuck, None, "{dir:?}: endpos {:?} stuck", tr.endpos);
        }
    }

    #[test]
    fn point_contents_below_floor_is_solid() {
        let Some((bsp, map)) = load() else { return };
        let world = map.world_hull(HULL_POINT).unwrap();
        let origin = spawns(&bsp)[0];
        assert_eq!(world.point_contents(origin), CONTENTS_EMPTY);
        let floor = ground_under(&map, origin);
        assert_eq!(
            world.point_contents([origin[0], origin[1], floor + 0.5]),
            CONTENTS_EMPTY
        );
        let below = [origin[0], origin[1], floor - 4.0];
        assert_eq!(world.point_contents(below), CONTENTS_SOLID);
        assert_eq!(world.point_contents([1.0e5, 1.0e5, 1.0e5]), CONTENTS_SOLID);
        let ents = [PhysEnt::world(&map)];
        assert_eq!(
            point_contents(&ents, origin),
            (CONTENTS_EMPTY, CONTENTS_EMPTY)
        );
    }

    #[test]
    fn all_hulls_agree_on_spawn_floor() {
        let Some((bsp, map)) = load() else { return };
        let ents = [PhysEnt::world(&map)];
        let hulls = PlayerHulls::default();
        let origin = spawns(&bsp)[0];
        let feet = ground_under(&map, origin);
        for ph in [PlayerHull::Point, PlayerHull::Ducked, PlayerHull::Large] {
            let mins_z = hulls.mins[ph as usize][2];
            let start = [origin[0], origin[1], feet - mins_z + 1.0];
            let end = [start[0], start[1], start[2] - 128.0];
            let tr = player_trace(&ents, &hulls, ph, start, end, PM_NORMAL, Ignore::None);
            assert!(!tr.startsolid, "{ph:?}");
            let ground = tr.endpos[2] + mins_z;
            assert!(
                (ground - feet).abs() < 2.0,
                "{ph:?}: ground {ground} vs {feet}"
            );
        }
    }

    #[test]
    fn submodels_have_hulls() {
        let Some((_bsp, map)) = load() else { return };
        assert!(map.models().len() > 1);
        for m in 0..map.models().len() {
            for h in 0..4 {
                assert!(map.hull(m, h).is_some());
            }
        }
        assert!(map.hull(map.models().len(), 0).is_none());
    }
}

#[test]
fn brush_entity_offset_and_rotation() {
    let Some((bsp, map)) = dust2::load() else {
        return;
    };
    let hulls = PlayerHulls::default();
    let origin = dust2::spawns(&bsp)[0];
    let shift = [512.0, -256.0, 64.0];
    let end = [origin[0], origin[1], origin[2] - 256.0];
    let plain = player_trace(
        &[PhysEnt::world(&map)],
        &hulls,
        PlayerHull::Standing,
        origin,
        end,
        PM_NORMAL,
        Ignore::None,
    );
    let moved = [PhysEnt::brush(&map, 0, shift)];
    let shifted = player_trace(
        &moved,
        &hulls,
        PlayerHull::Standing,
        add(origin, shift),
        add(end, shift),
        PM_NORMAL,
        Ignore::None,
    );
    assert_eq!(shifted.fraction, plain.fraction);
    assert_eq!(shifted.plane, plain.plane);

    // Yawed 90 degrees: a world point p maps to model-local (p.y, -p.x, p.z).
    let mut rotated = PhysEnt::brush(&map, 0, [0.0; 3]);
    rotated.angles = [0.0, 90.0, 0.0];
    let probe = [-origin[1], origin[0], origin[2]];
    let local = sub(probe, [0.0; 3]);
    let axes = angle_vectors(rotated.angles);
    let mapped = [
        dot(axes[0], local),
        -dot(axes[1], local),
        dot(axes[2], local),
    ];
    assert!((mapped[0] - origin[0]).abs() < 1e-3 && (mapped[1] - origin[1]).abs() < 1e-3);
    let pend = [probe[0], probe[1], probe[2] - 256.0];
    let tr = player_trace(
        &[rotated],
        &hulls,
        PlayerHull::Standing,
        probe,
        pend,
        PM_NORMAL,
        Ignore::None,
    );
    assert!((tr.fraction - plain.fraction).abs() < 1e-4);
    assert!((tr.plane.normal[2] - plain.plane.normal[2]).abs() < 1e-5);
}
