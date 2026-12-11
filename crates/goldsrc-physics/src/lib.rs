//! GoldSrc collision: clip hulls built from BSP data, axis-aligned box hulls, and the
//! recursive hull trace with the player-move (`pmove`) semantics the client predicts with.
//!
//! All arithmetic is `f32` in the engine's operation order so that server results match the
//! client's prediction bit for bit where the platform's `f32` is IEEE single precision.

mod hull;
mod map;
pub mod movement;
mod pmove;

pub use hull::{BoxHull, Hull, HullNode, HullPlane};
pub use map::{CollisionMap, SubModel};
pub use movement::{Command, MoveOutcome, MoveVars, PlayerState, run_command};
pub use pmove::{
    Ignore, PhysEnt, PlayerHull, PlayerHulls, angle_vectors, angle_vectors_transpose, player_trace,
    point_contents, test_player_position, trace_model,
};

pub type Vec3 = [f32; 3];

pub const CONTENTS_EMPTY: i32 = -1;
pub const CONTENTS_SOLID: i32 = -2;
pub const CONTENTS_WATER: i32 = -3;
pub const CONTENTS_SLIME: i32 = -4;
pub const CONTENTS_LAVA: i32 = -5;
pub const CONTENTS_SKY: i32 = -6;
pub const CONTENTS_CURRENT_0: i32 = -9;
pub const CONTENTS_CURRENT_DOWN: i32 = -14;
pub const CONTENTS_TRANSLUCENT: i32 = -15;
pub const CONTENTS_LADDER: i32 = -16;

/// Engine `DIST_EPSILON`: crossing points are pulled this far back to the near side.
pub const DIST_EPSILON: f32 = 0.03125;

/// BSP hull indices as stored in `dmodel_t::headnode`.
pub const HULL_POINT: usize = 0;
pub const HULL_STANDING: usize = 1;
pub const HULL_LARGE: usize = 2;
pub const HULL_DUCKED: usize = 3;

/// `(clip_mins, clip_maxs)` of each BSP hull, indexed by `HULL_*`.
pub const HULL_SIZES: [(Vec3, Vec3); 4] = [
    ([0.0, 0.0, 0.0], [0.0, 0.0, 0.0]),
    ([-16.0, -16.0, -36.0], [16.0, 16.0, 36.0]),
    ([-32.0, -32.0, -32.0], [32.0, 32.0, 32.0]),
    ([-16.0, -16.0, -18.0], [16.0, 16.0, 18.0]),
];

pub const SOLID_NOT: i32 = 0;
pub const SOLID_TRIGGER: i32 = 1;
pub const SOLID_BBOX: i32 = 2;
pub const SOLID_SLIDEBOX: i32 = 3;
pub const SOLID_BSP: i32 = 4;

/// `PM_*` trace flags.
pub const PM_NORMAL: u32 = 0;
pub const PM_STUDIO_IGNORE: u32 = 1;
pub const PM_STUDIO_BOX: u32 = 2;
pub const PM_GLASS_IGNORE: u32 = 4;
pub const PM_WORLD_ONLY: u32 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TracePlane {
    pub normal: Vec3,
    pub dist: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Trace {
    /// The whole move stayed in solid.
    pub allsolid: bool,
    /// The move started in solid.
    pub startsolid: bool,
    pub inopen: bool,
    pub inwater: bool,
    pub fraction: f32,
    pub endpos: Vec3,
    pub plane: TracePlane,
    /// Index into the physent list that was hit; `None` for no hit.
    pub ent: Option<usize>,
}

impl Trace {
    /// The state the engine seeds a hull check with: `allsolid` until an open leaf is reached.
    pub fn seed(end: Vec3) -> Trace {
        Trace {
            allsolid: true,
            startsolid: false,
            inopen: false,
            inwater: false,
            fraction: 1.0,
            endpos: end,
            plane: TracePlane::default(),
            ent: None,
        }
    }

    /// The state `PM_PlayerTrace` starts from before any entity is tested.
    pub fn clear(end: Vec3) -> Trace {
        Trace {
            allsolid: false,
            ..Trace::seed(end)
        }
    }
}

pub(crate) fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

#[cfg(test)]
mod tests;
