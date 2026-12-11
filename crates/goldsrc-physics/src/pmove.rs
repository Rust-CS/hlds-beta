use crate::{
    BoxHull, CONTENTS_CURRENT_0, CONTENTS_CURRENT_DOWN, CONTENTS_EMPTY, CONTENTS_SOLID,
    CONTENTS_WATER, CollisionMap, HULL_DUCKED, HULL_LARGE, HULL_POINT, HULL_STANDING, Hull,
    PM_GLASS_IGNORE, PM_STUDIO_IGNORE, PM_WORLD_ONLY, SOLID_BSP, SOLID_NOT, Trace, Vec3, add, dot,
    sub,
};

/// Player-move hull selector (`pmove->usehull`). Note the numbering differs from BSP hulls.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum PlayerHull {
    Standing = 0,
    Ducked = 1,
    Point = 2,
    Large = 3,
}

impl PlayerHull {
    /// The BSP hull (`HULL_*`) traced for this player hull.
    pub fn bsp_hull(self) -> usize {
        match self {
            PlayerHull::Standing => HULL_STANDING,
            PlayerHull::Ducked => HULL_DUCKED,
            PlayerHull::Point => HULL_POINT,
            PlayerHull::Large => HULL_LARGE,
        }
    }

    fn index(self) -> usize {
        self as usize
    }
}

/// `pmove->player_mins/maxs`, set by the game DLL; defaults are Counter-Strike's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerHulls {
    pub mins: [Vec3; 4],
    pub maxs: [Vec3; 4],
}

impl Default for PlayerHulls {
    fn default() -> Self {
        PlayerHulls {
            mins: [
                [-16.0, -16.0, -36.0],
                [-16.0, -16.0, -18.0],
                [0.0, 0.0, 0.0],
                [-32.0, -32.0, -32.0],
            ],
            maxs: [
                [16.0, 16.0, 36.0],
                [16.0, 16.0, 18.0],
                [0.0, 0.0, 0.0],
                [32.0, 32.0, 32.0],
            ],
        }
    }
}

/// One entry of the player-move physent list. Index 0 is conventionally the world.
#[derive(Debug, Clone, Copy)]
pub struct PhysEnt<'a> {
    /// Brush model `(map, model index)`; `None` for box-shaped entities.
    pub model: Option<(&'a CollisionMap, usize)>,
    pub origin: Vec3,
    pub angles: Vec3,
    /// Box bounds, used when `model` is `None`.
    pub mins: Vec3,
    pub maxs: Vec3,
    pub solid: i32,
    /// For non-solid brush entities: the contents they impose (e.g. `func_water`).
    pub skin: i32,
    pub rendermode: i32,
    /// Has a studio model; only consulted for `PM_STUDIO_IGNORE`.
    pub studio: bool,
}

impl<'a> PhysEnt<'a> {
    pub fn world(map: &'a CollisionMap) -> Self {
        Self::brush(map, 0, [0.0; 3])
    }

    pub fn brush(map: &'a CollisionMap, model: usize, origin: Vec3) -> Self {
        PhysEnt {
            model: Some((map, model)),
            origin,
            angles: [0.0; 3],
            mins: [0.0; 3],
            maxs: [0.0; 3],
            solid: SOLID_BSP,
            skin: 0,
            rendermode: 0,
            studio: false,
        }
    }

    pub fn bbox(origin: Vec3, mins: Vec3, maxs: Vec3, solid: i32) -> Self {
        PhysEnt {
            model: None,
            origin,
            angles: [0.0; 3],
            mins,
            maxs,
            solid,
            skin: 0,
            rendermode: 0,
            studio: false,
        }
    }

    fn rotated(&self) -> bool {
        self.solid == SOLID_BSP && self.angles != [0.0; 3]
    }

    fn passable_brush(&self) -> bool {
        self.model.is_some() && self.solid == SOLID_NOT && self.skin != 0
    }
}

/// Which physents a trace skips.
#[derive(Clone, Copy, Default)]
pub enum Ignore<'f> {
    #[default]
    None,
    Index(usize),
    /// Replaces the index rule, like the engine's `pfnIgnore` callbacks.
    Filter(&'f dyn Fn(usize, &PhysEnt<'_>) -> bool),
}

impl Ignore<'_> {
    fn skips(&self, i: usize, pe: &PhysEnt<'_>) -> bool {
        match self {
            Ignore::None => false,
            Ignore::Index(n) => *n == i,
            Ignore::Filter(f) => f(i, pe),
        }
    }
}

fn angle_sincos(angles: Vec3) -> [(f32, f32); 3] {
    // [pitch, yaw, roll]; the engine scales in double, rounds to float, then evaluates
    // sin/cos in double and rounds each result.
    angles.map(|a| {
        let rad = (f64::from(a) * (std::f64::consts::PI * 2.0 / 360.0)) as f32;
        let rad = f64::from(rad);
        (rad.sin() as f32, rad.cos() as f32)
    })
}

/// `AngleVectors`: forward, right, up for `[pitch, yaw, roll]` in degrees.
pub fn angle_vectors(angles: Vec3) -> [Vec3; 3] {
    let [(sp, cp), (sy, cy), (sr, cr)] = angle_sincos(angles);
    [
        [cp * cy, cp * sy, -sp],
        [
            -sr * sp * cy + -cr * -sy,
            -sr * sp * sy + -cr * cy,
            -sr * cp,
        ],
        [cr * sp * cy + -sr * -sy, cr * sp * sy + -sr * cy, cr * cp],
    ]
}

/// `AngleVectorsTranspose`: rows of the transposed rotation, used to bring normals back out.
pub fn angle_vectors_transpose(angles: Vec3) -> [Vec3; 3] {
    let [(sp, cp), (sy, cy), (sr, cr)] = angle_sincos(angles);
    [
        [cp * cy, sr * sp * cy + cr * -sy, cr * sp * cy + -sr * -sy],
        [cp * sy, sr * sp * sy + cr * cy, cr * sp * sy + -sr * cy],
        [-sp, sr * cp, cr * cp],
    ]
}

fn to_local(axes: &[Vec3; 3], v: Vec3) -> Vec3 {
    [dot(axes[0], v), -dot(axes[1], v), dot(axes[2], v)]
}

enum Shape<'a> {
    Bsp(Hull<'a>),
    Box(BoxHull),
}

impl Shape<'_> {
    fn hull(&self) -> Hull<'_> {
        match self {
            Shape::Bsp(h) => *h,
            Shape::Box(b) => b.hull(),
        }
    }
}

/// Selects the hull and the world-space offset of its origin, as `PM_HullForBsp` / box hulls.
/// `None` if the entity's brush model does not exist.
fn shape_for<'a>(
    pe: &PhysEnt<'a>,
    hulls: &PlayerHulls,
    usehull: PlayerHull,
) -> Option<(Shape<'a>, Vec3)> {
    let (pmins, pmaxs) = (hulls.mins[usehull.index()], hulls.maxs[usehull.index()]);
    match pe.model {
        Some((map, model)) => {
            let hull = map.hull(model, usehull.bsp_hull())?;
            let offset = add(sub(hull.clip_mins, pmins), pe.origin);
            Some((Shape::Bsp(hull), offset))
        }
        None => {
            let b = BoxHull::new(sub(pe.mins, pmaxs), sub(pe.maxs, pmins));
            Some((Shape::Box(b), pe.origin))
        }
    }
}

/// `PM_PlayerTrace`: sweeps the player hull from `start` to `end` through every physent and
/// keeps the earliest impact. `flags` are `PM_*`.
pub fn player_trace(
    physents: &[PhysEnt<'_>],
    hulls: &PlayerHulls,
    usehull: PlayerHull,
    start: Vec3,
    end: Vec3,
    flags: u32,
    ignore: Ignore<'_>,
) -> Trace {
    let mut best = Trace::clear(end);
    for (i, pe) in physents.iter().enumerate() {
        if i > 0 && flags & PM_WORLD_ONLY != 0 {
            break;
        }
        if ignore.skips(i, pe)
            || pe.passable_brush()
            || (flags & PM_GLASS_IGNORE != 0 && pe.rendermode != 0)
            || (pe.model.is_none() && pe.studio && flags & PM_STUDIO_IGNORE != 0)
        {
            continue;
        }
        let Some((shape, offset)) = shape_for(pe, hulls, usehull) else {
            continue;
        };
        let mut start_l = sub(start, offset);
        let mut end_l = sub(end, offset);
        let rotated = pe.rotated();
        if rotated {
            let axes = angle_vectors(pe.angles);
            start_l = to_local(&axes, start_l);
            end_l = to_local(&axes, end_l);
        }

        // Seeded with the world-space end; the hull check overwrites endpos (hull-local) only
        // when it records an impact, and impacts are moved back to world space below.
        let hull = shape.hull();
        let mut total = Trace::seed(end);
        hull.check(hull.first, 0.0, 1.0, start_l, end_l, &mut total);
        if total.allsolid {
            total.startsolid = true;
        }
        if total.startsolid {
            total.fraction = 0.0;
        }
        if total.fraction != 1.0 {
            if rotated {
                let t = angle_vectors_transpose(pe.angles);
                let n = total.plane.normal;
                total.plane.normal = [dot(t[0], n), dot(t[1], n), dot(t[2], n)];
            }
            total.endpos = [
                (end[0] - start[0]) * total.fraction + start[0],
                (end[1] - start[1]) * total.fraction + start[1],
                (end[2] - start[2]) * total.fraction + start[2],
            ];
        }
        if total.fraction < best.fraction {
            best = Trace {
                ent: Some(i),
                ..total
            };
        }
    }
    best
}

/// `PM_TestPlayerPosition`: index of the first physent whose hull puts `pos` in solid.
pub fn test_player_position(
    physents: &[PhysEnt<'_>],
    hulls: &PlayerHulls,
    usehull: PlayerHull,
    pos: Vec3,
    ignore: Ignore<'_>,
) -> Option<usize> {
    physents.iter().enumerate().position(|(i, pe)| {
        if ignore.skips(i, pe) || pe.passable_brush() {
            return false;
        }
        let Some((shape, offset)) = shape_for(pe, hulls, usehull) else {
            return false;
        };
        let mut test = sub(pos, offset);
        if pe.rotated() {
            test = to_local(&angle_vectors(pe.angles), test);
        }
        shape.hull().point_contents(test) == CONTENTS_SOLID
    })
}

/// `PM_PointContents`: `(contents, true_contents)` at `p`. Currents read as water, and
/// non-solid brush entities (water volumes) override with their `skin` contents.
pub fn point_contents(physents: &[PhysEnt<'_>], p: Vec3) -> (i32, i32) {
    let world = physents
        .first()
        .and_then(|w| w.model)
        .and_then(|(map, m)| map.hull(m, HULL_POINT));
    let Some(world) = world else {
        return (CONTENTS_SOLID, CONTENTS_EMPTY);
    };
    let truecontents = world.point_contents(p);
    if truecontents == CONTENTS_SOLID {
        return (truecontents, truecontents);
    }
    let contents = if (CONTENTS_CURRENT_DOWN..=CONTENTS_CURRENT_0).contains(&truecontents) {
        CONTENTS_WATER
    } else {
        truecontents
    };
    let linked = physents.iter().skip(1).find(|pe| {
        let Some((map, m)) = pe.model else {
            return false;
        };
        if pe.solid != SOLID_NOT {
            return false;
        }
        map.hull(m, HULL_POINT)
            .is_some_and(|h| h.point_contents(sub(p, pe.origin)) != CONTENTS_EMPTY)
    });
    (linked.map_or(contents, |pe| pe.skin), truecontents)
}

/// `PM_TraceModel`: point-hull trace against a single brush physent, ignoring every other
/// entity. Seeded as [`Trace::seed`]; `endpos` stays hull-local and `ent` is `None`.
pub fn trace_model(pe: &PhysEnt<'_>, start: Vec3, end: Vec3) -> Trace {
    let hull = pe.model.and_then(|(map, m)| map.hull(m, HULL_POINT));
    let Some(hull) = hull else {
        return Trace::clear(end);
    };
    hull.trace(sub(start, pe.origin), sub(end, pe.origin))
}
