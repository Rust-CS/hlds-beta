//! Counter-Strike 1.6 player movement (`PM_Move`) with the engine's per-command wrapper
//! (`SV_RunCmd`, `SV_SetupPMove`, `SV_FinishPMove`), as specified in `docs/protocol/pmove.md`.

use crate::{
    CONTENTS_CURRENT_0, CONTENTS_CURRENT_DOWN, CONTENTS_EMPTY, CONTENTS_LADDER, CONTENTS_SLIME,
    CONTENTS_SOLID, CONTENTS_TRANSLUCENT, CONTENTS_WATER, Ignore, PM_NORMAL, PhysEnt, PlayerHull,
    PlayerHulls, SOLID_SLIDEBOX, Trace, Vec3, angle_vectors, player_trace, point_contents,
    test_player_position, trace_model,
};

pub const IN_ATTACK: u16 = 1 << 0;
pub const IN_JUMP: u16 = 1 << 1;
pub const IN_DUCK: u16 = 1 << 2;
pub const IN_FORWARD: u16 = 1 << 3;
pub const IN_BACK: u16 = 1 << 4;
pub const IN_USE: u16 = 1 << 5;
pub const IN_CANCEL: u16 = 1 << 6;
pub const IN_LEFT: u16 = 1 << 7;
pub const IN_RIGHT: u16 = 1 << 8;
pub const IN_MOVELEFT: u16 = 1 << 9;
pub const IN_MOVERIGHT: u16 = 1 << 10;
pub const IN_ATTACK2: u16 = 1 << 11;
pub const IN_RUN: u16 = 1 << 12;
pub const IN_RELOAD: u16 = 1 << 13;
pub const IN_ALT1: u16 = 1 << 14;
pub const IN_SCORE: u16 = 1 << 15;

pub const FL_FLY: u32 = 1 << 0;
pub const FL_SWIM: u32 = 1 << 1;
pub const FL_CONVEYOR: u32 = 1 << 2;
pub const FL_CLIENT: u32 = 1 << 3;
pub const FL_INWATER: u32 = 1 << 4;
pub const FL_FAKECLIENT: u32 = 1 << 13;
pub const FL_ONGROUND: u32 = 1 << 9;
pub const FL_PARTIALGROUND: u32 = 1 << 10;
pub const FL_WATERJUMP: u32 = 1 << 11;
pub const FL_FROZEN: u32 = 1 << 12;
pub const FL_DUCKING: u32 = 1 << 14;
pub const FL_BASEVELOCITY: u32 = 1 << 22;
pub const FL_ONTRAIN: u32 = 1 << 24;
pub const FL_SPECTATOR: u32 = 1 << 26;

pub const MOVETYPE_NONE: i32 = 0;
pub const MOVETYPE_WALK: i32 = 3;
pub const MOVETYPE_STEP: i32 = 4;
pub const MOVETYPE_FLY: i32 = 5;
pub const MOVETYPE_TOSS: i32 = 6;
pub const MOVETYPE_PUSH: i32 = 7;
pub const MOVETYPE_NOCLIP: i32 = 8;
pub const MOVETYPE_FLYMISSILE: i32 = 9;
pub const MOVETYPE_BOUNCE: i32 = 10;
pub const MOVETYPE_BOUNCEMISSILE: i32 = 11;

pub const DEAD_NO: i32 = 0;
pub const DEAD_DYING: i32 = 1;
pub const DEAD_DEAD: i32 = 2;

pub const OBS_NONE: i32 = 0;
pub const OBS_CHASE_LOCKED: i32 = 1;
pub const OBS_CHASE_FREE: i32 = 2;
pub const OBS_ROAMING: i32 = 3;
pub const OBS_IN_EYE: i32 = 4;
pub const OBS_MAP_FREE: i32 = 5;
pub const OBS_MAP_CHASE: i32 = 6;

pub const VEC_VIEW: f32 = 17.0;
pub const VEC_DUCK_VIEW: f32 = 12.0;
pub const DEAD_VIEWHEIGHT: f32 = -8.0;

const STOP_EPSILON: f64 = 0.1;
const MAX_CLIP_PLANES: usize = 5;
const MAX_PHYSENTS: usize = 600;
const DUCK_HULL_SHIFT: f32 = 18.0;
const MAX_CLIMB_SPEED: f32 = 200.0;
const DUCKING_MULTIPLIER: f64 = 0.333;
const JUMP_SPEED: f64 = 268.328_157_299_974_75;
const STAMINA_RESET: f32 = 1_315.789_4;
const BUNNYJUMP_MAX_SPEED_FACTOR: f32 = 1.2;
const BUNNYJUMP_CROP: f64 = 0.8;
const CHECKSTUCK_MINTIME: f64 = 0.05;
const FALL_PUNCH_THRESHOLD: f32 = 250.0;
const MAX_SAFE_FALL_SPEED: f32 = 580.0;
const MIN_BOUNCE_SPEED: f32 = 350.0;
const AIR_WISHSPEED_CAP: f32 = 30.0;

/// Movevars the server sends in `svc_newmovevars`, plus the few engine values pmove reads.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MoveVars {
    pub gravity: f32,
    pub stopspeed: f32,
    pub maxspeed: f32,
    pub spectator_maxspeed: f32,
    pub accelerate: f32,
    pub airaccelerate: f32,
    pub wateraccelerate: f32,
    pub friction: f32,
    pub edgefriction: f32,
    pub waterfriction: f32,
    pub entgravity: f32,
    pub bounce: f32,
    pub stepsize: f32,
    pub maxvelocity: f32,
    pub footsteps: bool,
    pub rollangle: f32,
    pub rollspeed: f32,
    /// `maxclients > 1`; single player forces `friction = 1` after every walk move.
    pub multiplayer: bool,
}

impl Default for MoveVars {
    fn default() -> Self {
        MoveVars {
            gravity: 800.0,
            stopspeed: 75.0,
            maxspeed: 320.0,
            spectator_maxspeed: 500.0,
            accelerate: 5.0,
            airaccelerate: 10.0,
            wateraccelerate: 10.0,
            friction: 4.0,
            edgefriction: 2.0,
            waterfriction: 1.0,
            entgravity: 1.0,
            bounce: 1.0,
            stepsize: 18.0,
            maxvelocity: 2000.0,
            footsteps: true,
            rollangle: 0.0,
            rollspeed: 0.0,
            multiplayer: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Command {
    pub msec: u8,
    pub view_angles: Vec3,
    pub forward_move: f32,
    pub side_move: f32,
    pub up_move: f32,
    pub buttons: u16,
    pub impulse: u8,
}

/// Per-player state kept between commands (the player's entvars plus pmove-private state).
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerState {
    pub origin: Vec3,
    pub velocity: Vec3,
    pub basevelocity: Vec3,
    pub movedir: Vec3,
    pub v_angle: Vec3,
    /// Model angles (`pev->angles`): pitch is `-v_angle.pitch / 3`.
    pub angles: Vec3,
    pub punchangle: Vec3,
    pub view_ofs: Vec3,
    pub flags: u32,
    pub movetype: i32,
    pub gravity: f32,
    pub friction: f32,
    pub duck_time: i32,
    pub in_duck: bool,
    pub time_step_sound: i32,
    pub swim_time: i32,
    pub fall_velocity: f32,
    pub step_left: i32,
    pub old_buttons: u16,
    /// `pev->teleport_time`, which the engine uses as `waterjumptime` (ms).
    pub water_jump_time: f32,
    pub waterlevel: i32,
    pub watertype: i32,
    pub iuser1: i32,
    pub iuser2: i32,
    pub iuser3: i32,
    pub iuser4: i32,
    pub fuser1: f32,
    /// CS jump stamina timer in ms.
    pub fuser2: f32,
    pub fuser3: f32,
    pub fuser4: f32,
    /// `pev->maxspeed`, pmove's `clientmaxspeed` (weapon speed; 0 = no limit).
    pub maxspeed: f32,
    pub health: f32,
    pub deadflag: i32,
    /// `pev->fixangle`: while set, commands do not change `v_angle`.
    pub fix_angle: bool,
    /// Physent index of the ground (valid with `FL_ONGROUND`), i.e. the last `onground`.
    pub ground_entity: Option<usize>,
    /// `speed * movedir` of the ground entity if it is a conveyor; set by the caller.
    pub ground_conveyor: Option<Vec3>,
    pub mins: Vec3,
    pub maxs: Vec3,
    pub stuck_index: usize,
    /// Wall-clock seconds of the last stuck correction attempt.
    pub stuck_check_time: f64,
}

impl PlayerState {
    pub fn spawned(origin: Vec3, angles: Vec3) -> Self {
        let hulls = PlayerHulls::default();
        PlayerState {
            origin,
            velocity: [0.0; 3],
            basevelocity: [0.0; 3],
            movedir: [0.0; 3],
            v_angle: angles,
            angles,
            punchangle: [0.0; 3],
            view_ofs: [0.0, 0.0, VEC_VIEW],
            flags: FL_CLIENT,
            movetype: MOVETYPE_WALK,
            gravity: 1.0,
            friction: 1.0,
            duck_time: 0,
            in_duck: false,
            time_step_sound: 0,
            swim_time: 0,
            fall_velocity: 0.0,
            step_left: 0,
            old_buttons: 0,
            water_jump_time: 0.0,
            waterlevel: 0,
            watertype: CONTENTS_EMPTY,
            iuser1: 0,
            iuser2: 0,
            iuser3: 0,
            iuser4: 0,
            fuser1: 0.0,
            fuser2: 0.0,
            fuser3: 0.0,
            fuser4: 0.0,
            maxspeed: 250.0,
            health: 100.0,
            deadflag: DEAD_NO,
            fix_angle: false,
            ground_entity: None,
            ground_conveyor: None,
            mins: hulls.mins[0],
            maxs: hulls.maxs[0],
            stuck_index: 0,
            stuck_check_time: 0.0,
        }
    }

    /// The hull pmove starts each command with.
    pub fn hull(&self) -> PlayerHull {
        if self.flags & FL_DUCKING != 0 {
            PlayerHull::Ducked
        } else {
            PlayerHull::Standing
        }
    }

    pub fn on_ground(&self) -> bool {
        self.flags & FL_ONGROUND != 0
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct MoveOutcome {
    /// Physents touched, in order, without duplicates (index 0 is the world).
    pub touched: Vec<usize>,
    pub jumped: bool,
    /// Fall speed when the player came down onto ground during this command.
    pub landed_velocity: Option<f32>,
}

impl MoveOutcome {
    fn touch(&mut self, ent: Option<usize>) {
        if let Some(e) = ent
            && !self.touched.contains(&e)
            && self.touched.len() < MAX_PHYSENTS
        {
            self.touched.push(e);
        }
    }
}

/// One user command as the server runs it: `SV_RunCmd` with `SV_SetupPMove`, `PM_Move` and
/// `SV_FinishPMove`, without game DLL hooks. Commands over 50 ms are split recursively.
/// `physents[0]` is the world; `moveents` holds the ladders.
pub fn run_command(
    state: &mut PlayerState,
    cmd: &Command,
    vars: &MoveVars,
    physents: &[PhysEnt<'_>],
    moveents: &[PhysEnt<'_>],
    now: f64,
) -> MoveOutcome {
    let mut out = MoveOutcome::default();
    run_cmd(state, *cmd, vars, physents, moveents, now, &mut out);
    out
}

fn run_cmd(
    state: &mut PlayerState,
    mut cmd: Command,
    vars: &MoveVars,
    physents: &[PhysEnt<'_>],
    moveents: &[PhysEnt<'_>],
    now: f64,
    out: &mut MoveOutcome,
) {
    if state.flags & FL_FROZEN != 0 {
        cmd = Command {
            view_angles: state.v_angle,
            impulse: cmd.impulse,
            ..Command::default()
        };
    }
    if cmd.msec > 50 {
        let half = Command {
            msec: cmd.msec / 2,
            ..cmd
        };
        run_cmd(state, half, vars, physents, moveents, now, out);
        let second = Command { impulse: 0, ..half };
        run_cmd(state, second, vars, physents, moveents, now, out);
        return;
    }
    let frametime = frametime(cmd.msec);

    if state.on_ground()
        && state.ground_entity.is_some()
        && let Some(conveyor) = state.ground_conveyor
    {
        state.basevelocity = if state.flags & FL_BASEVELOCITY != 0 {
            add(state.basevelocity, conveyor)
        } else {
            conveyor
        };
        state.flags |= FL_BASEVELOCITY;
    }
    if state.flags & FL_BASEVELOCITY == 0 {
        state.velocity = ma(state.velocity, frametime * 0.5 + 1.0, state.basevelocity);
        state.basevelocity = [0.0; 3];
    }
    state.flags &= !FL_BASEVELOCITY;

    let oldangles = state.v_angle;
    if !state.fix_angle {
        state.v_angle = cmd.view_angles;
    }

    let mut pm = Pm::setup(state, cmd, vars, physents, moveents, now, oldangles, out);
    pm.player_move();
    if pm.onground.is_some() {
        pm.st.flags |= FL_ONGROUND;
    } else {
        pm.st.flags &= !FL_ONGROUND;
    }
    if !vars.multiplayer && pm.st.movetype == MOVETYPE_WALK {
        pm.st.friction = 1.0;
    }
    pm.finish();
}

/// `msec * 0.001` evaluated in double, as the C code does, then stored to float.
pub fn frametime(msec: u8) -> f32 {
    (f64::from(msec) * 0.001) as f32
}

// ---------------------------------------------------------------------------------------------
// Vector helpers with the spec's evaluation order.

fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale(v: Vec3, s: f32) -> Vec3 {
    [s * v[0], s * v[1], s * v[2]]
}

fn ma(a: Vec3, s: f32, b: Vec3) -> Vec3 {
    [a[0] + s * b[0], a[1] + s * b[1], a[2] + s * b[2]]
}

fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn dot64(a: Vec3, b: Vec3) -> f64 {
    f64::from(a[0]) * f64::from(b[0])
        + f64::from(a[1]) * f64::from(b[1])
        + f64::from(a[2]) * f64::from(b[2])
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn length(v: Vec3) -> f32 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

fn length64(v: Vec3) -> f64 {
    dot64(v, v).sqrt()
}

/// Normalises in place and returns the previous length; a zero vector is left alone.
fn normalize(v: &mut Vec3) -> f32 {
    let len = length(*v);
    if len != 0.0 {
        let inv = 1.0 / len;
        for c in v.iter_mut() {
            *c *= inv;
        }
    }
    len
}

/// `PM_ClipVelocity`: slides `input` along the plane `n`. Bit 1 = floor, bit 2 = wall/step.
pub fn clip_velocity(input: Vec3, n: Vec3, out: &mut Vec3, overbounce: f32) -> u32 {
    let mut blocked = 0;
    if n[2] > 0.0 {
        blocked |= 1;
    }
    if n[2] == 0.0 {
        blocked |= 2;
    }
    let backoff = dot64(input, n) * f64::from(overbounce);
    for i in 0..3 {
        let c = (f64::from(input[i]) - f64::from(n[i]) * backoff) as f32;
        out[i] = if f64::from(c) > -STOP_EPSILON && f64::from(c) < STOP_EPSILON {
            0.0
        } else {
            c
        };
    }
    blocked
}

/// `PM_SplineFraction`: smoothstep of `value * scale`.
pub fn spline_fraction(value: f32, scale: f32) -> f32 {
    let v = scale * value;
    let v2 = f64::from(v) * f64::from(v);
    (3.0 * v2 - 2.0 * v2 * f64::from(v)) as f32
}

/// Multiplier of the CS jump stamina: `(100 - fuser2 * 0.001 * 19) * 0.01`.
pub fn stamina_ratio(fuser2: f32) -> f64 {
    (100.0 - f64::from(fuser2) * 0.001 * 19.0) * 0.01
}

fn is_water(c: i32) -> bool {
    c <= CONTENTS_WATER && c > CONTENTS_TRANSLUCENT
}

const CURRENT_DIRS: [Vec3; 6] = [
    [1.0, 0.0, 0.0],
    [0.0, 1.0, 0.0],
    [-1.0, 0.0, 0.0],
    [0.0, -1.0, 0.0],
    [0.0, 0.0, 1.0],
    [0.0, 0.0, -1.0],
];

const STUCK_TABLE_LEN: usize = 54;

fn stuck_table() -> [Vec3; STUCK_TABLE_LEN] {
    let mut t = [[0.0f32; 3]; STUCK_TABLE_LEN];
    let mut n = 0;
    let mut push = |v: Vec3| {
        t[n] = v;
        n += 1;
    };
    let small = [-0.125, 0.0, 0.125];
    for axis in [2, 1, 0] {
        for d in small {
            let mut v = [0.0; 3];
            v[axis] = d;
            push(v);
        }
    }
    for x in [-0.125, 0.125] {
        for y in [-0.125, 0.125] {
            for z in [-0.125, 0.125] {
                push([x, y, z]);
            }
        }
    }
    for z in [0.0, 1.0, 6.0] {
        push([0.0, 0.0, z]);
    }
    for y in [-2.0, 0.0, 2.0] {
        push([0.0, y, 0.0]);
    }
    for x in [-2.0, 0.0, 2.0] {
        push([x, 0.0, 0.0]);
    }
    for z in [0.0, 1.0, 6.0] {
        for x in [-2.0, 0.0, 2.0] {
            for y in [-2.0, 0.0, 2.0] {
                push([x, y, z]);
            }
        }
    }
    t
}

// ---------------------------------------------------------------------------------------------

/// The `playermove_t` of one `PM_Move` call. Fields the engine copies straight back live in
/// `st`; the rest are pmove-local copies.
struct Pm<'a, 'm> {
    st: &'a mut PlayerState,
    vars: &'a MoveVars,
    physents: &'a [PhysEnt<'m>],
    moveents: &'a [PhysEnt<'m>],
    out: &'a mut MoveOutcome,
    hulls: PlayerHulls,
    cmd: Command,
    buttons: u16,
    now: f64,
    frametime: f32,
    usehull: PlayerHull,
    onground: Option<usize>,
    maxspeed: f32,
    gravity: f32,
    duck_time: f32,
    swim_time: f32,
    oldbuttons: u16,
    angles: Vec3,
    oldangles: Vec3,
    dead: bool,
    forward: Vec3,
    right: Vec3,
    up: Vec3,
}

impl<'a, 'm> Pm<'a, 'm> {
    #[allow(clippy::too_many_arguments)]
    fn setup(
        st: &'a mut PlayerState,
        cmd: Command,
        vars: &'a MoveVars,
        physents: &'a [PhysEnt<'m>],
        moveents: &'a [PhysEnt<'m>],
        now: f64,
        oldangles: Vec3,
        out: &'a mut MoveOutcome,
    ) -> Self {
        let onground = if st.on_ground() {
            st.ground_entity
        } else {
            None
        };
        Pm {
            usehull: st.hull(),
            onground,
            maxspeed: vars.maxspeed,
            gravity: st.gravity,
            duck_time: st.duck_time as f32,
            swim_time: st.swim_time as f32,
            oldbuttons: st.old_buttons,
            angles: st.v_angle,
            oldangles,
            dead: st.health <= 0.0,
            frametime: frametime(cmd.msec),
            buttons: cmd.buttons,
            hulls: PlayerHulls::default(),
            forward: [0.0; 3],
            right: [0.0; 3],
            up: [0.0; 3],
            st,
            vars,
            physents,
            moveents,
            out,
            cmd,
            now,
        }
    }

    fn finish(self) {
        let st = self.st;
        st.ground_entity = self.onground;
        if !st.fix_angle {
            st.v_angle = self.angles;
            st.angles = [
                (-f64::from(self.angles[0]) / 3.0) as f32,
                self.angles[1],
                self.angles[2],
            ];
        }
        st.duck_time = self.duck_time as i32;
        st.swim_time = self.swim_time as i32;
        st.old_buttons = self.buttons;
        let h = self.usehull as usize;
        st.mins = self.hulls.mins[h];
        st.maxs = self.hulls.maxs[h];
    }

    fn mins(&self) -> Vec3 {
        self.hulls.mins[self.usehull as usize]
    }

    fn maxs(&self) -> Vec3 {
        self.hulls.maxs[self.usehull as usize]
    }

    fn trace_hull(&self, start: Vec3, end: Vec3, hull: PlayerHull) -> Trace {
        player_trace(
            self.physents,
            &self.hulls,
            hull,
            start,
            end,
            PM_NORMAL,
            Ignore::None,
        )
    }

    fn trace(&self, start: Vec3, end: Vec3) -> Trace {
        self.trace_hull(start, end, self.usehull)
    }

    fn test_position(&self, pos: Vec3) -> Option<usize> {
        test_player_position(self.physents, &self.hulls, self.usehull, pos, Ignore::None)
    }

    fn contents(&self, p: Vec3) -> (i32, i32) {
        point_contents(self.physents, p)
    }

    fn ent_gravity(&self) -> f32 {
        if self.gravity != 0.0 {
            self.gravity
        } else {
            1.0
        }
    }

    fn player_move(&mut self) {
        self.check_parameters();
        self.frametime = frametime(self.cmd.msec);
        self.reduce_timers();
        [self.forward, self.right, self.up] = angle_vectors(self.angles);

        if self.st.iuser1 > 0 && (self.st.iuser3 <= 0 || self.st.deadflag == DEAD_DEAD) {
            self.spectator_move();
            self.categorize_position();
            return;
        }

        if self.st.movetype != MOVETYPE_NOCLIP
            && self.st.movetype != MOVETYPE_NONE
            && self.check_stuck()
        {
            return;
        }

        self.categorize_position();
        if self.onground.is_none() {
            self.st.fall_velocity = -self.st.velocity[2];
        }

        let free = !self.dead && self.st.flags & FL_ONTRAIN == 0;
        let ladder = if free { self.find_ladder() } else { None };

        self.duck();
        self.update_step_sound();

        if free {
            if let Some(l) = ladder {
                self.ladder_move(l);
            } else if self.st.movetype != MOVETYPE_WALK && self.st.movetype != MOVETYPE_NOCLIP {
                self.st.movetype = MOVETYPE_WALK;
            }
        }

        match self.st.movetype {
            MOVETYPE_NOCLIP => self.noclip(),
            MOVETYPE_TOSS | MOVETYPE_BOUNCE => self.physics_toss(),
            MOVETYPE_FLY => {
                self.check_water();
                if self.cmd.buttons & IN_JUMP != 0 {
                    if ladder.is_none() {
                        self.jump();
                    }
                } else {
                    self.oldbuttons &= !IN_JUMP;
                }
                self.st.velocity = add(self.st.velocity, self.st.basevelocity);
                self.fly_move();
                self.st.velocity = sub(self.st.velocity, self.st.basevelocity);
            }
            MOVETYPE_WALK => self.walk_branch(ladder.is_some()),
            _ => {}
        }
    }

    fn walk_branch(&mut self, on_ladder: bool) {
        if self.st.waterlevel <= 1 {
            self.add_correct_gravity();
        }

        if self.st.water_jump_time != 0.0 {
            self.water_jump();
            self.fly_move();
            self.check_water();
            return;
        }

        if self.st.waterlevel >= 2 {
            if self.st.waterlevel == 2 {
                self.check_water_jump();
            }
            if self.st.velocity[2] < 0.0 && self.st.water_jump_time != 0.0 {
                self.st.water_jump_time = 0.0;
            }
            if self.cmd.buttons & IN_JUMP != 0 {
                self.jump();
            } else {
                self.oldbuttons &= !IN_JUMP;
            }
            self.water_move();
            self.st.velocity = sub(self.st.velocity, self.st.basevelocity);
            self.categorize_position();
        } else {
            if self.cmd.buttons & IN_JUMP != 0 {
                if !on_ladder {
                    self.jump();
                }
            } else {
                self.oldbuttons &= !IN_JUMP;
            }
            if self.onground.is_some() {
                self.st.velocity[2] = 0.0;
                self.friction();
            }
            self.check_velocity();
            if self.onground.is_some() {
                self.walk_move();
            } else {
                self.air_move();
            }
            self.categorize_position();
            self.st.velocity = sub(self.st.velocity, self.st.basevelocity);
            self.check_velocity();
            if self.st.waterlevel <= 1 {
                self.fixup_gravity_velocity();
            }
            if self.onground.is_some() {
                self.st.velocity[2] = 0.0;
            }
            self.check_falling();
        }
    }

    // --- parameters and timers ----------------------------------------------------------------

    fn check_parameters(&mut self) {
        let c = &mut self.cmd;
        let spd =
            (c.side_move * c.side_move + c.forward_move * c.forward_move + c.up_move * c.up_move)
                .sqrt();
        if self.st.maxspeed != 0.0 {
            self.maxspeed = self.st.maxspeed.min(self.maxspeed);
        }
        if spd != 0.0 && spd > self.maxspeed {
            let ratio = f64::from(self.maxspeed) / f64::from(spd);
            c.forward_move = (f64::from(c.forward_move) * ratio) as f32;
            c.side_move = (f64::from(c.side_move) * ratio) as f32;
            c.up_move = (f64::from(c.up_move) * ratio) as f32;
        }
        if self.st.flags & (FL_FROZEN | FL_ONTRAIN) != 0 || self.dead {
            c.forward_move = 0.0;
            c.side_move = 0.0;
            c.up_move = 0.0;
        }

        self.st.punchangle = drop_punch_angle(self.st.punchangle, self.frametime);

        if self.dead {
            self.angles = self.oldangles;
            self.st.view_ofs[2] = DEAD_VIEWHEIGHT;
        } else {
            let v = add(self.cmd.view_angles, self.st.punchangle);
            self.angles = [
                v[0],
                v[1],
                calc_roll(
                    v,
                    self.st.velocity,
                    self.vars.rollangle,
                    self.vars.rollspeed,
                ) * 4.0,
            ];
        }
        if self.angles[1] > 180.0 {
            self.angles[1] -= 360.0;
        }
    }

    fn reduce_timers(&mut self) {
        let msec = self.cmd.msec;
        if self.st.time_step_sound > 0 {
            self.st.time_step_sound = (self.st.time_step_sound - i32::from(msec)).max(0);
        }
        for t in [
            &mut self.duck_time,
            &mut self.swim_time,
            &mut self.st.fuser2,
        ] {
            if *t > 0.0 {
                *t -= f32::from(msec);
                if *t < 0.0 {
                    *t = 0.0;
                }
            }
        }
    }

    fn check_velocity(&mut self) {
        let max = self.vars.maxvelocity;
        for i in 0..3 {
            if self.st.velocity[i].is_nan() {
                self.st.velocity[i] = 0.0;
            }
            if self.st.origin[i].is_nan() {
                self.st.origin[i] = 0.0;
            }
            if self.st.velocity[i] > max {
                self.st.velocity[i] = max;
            } else if self.st.velocity[i] < -max {
                self.st.velocity[i] = -max;
            }
        }
    }

    // --- ground ---------------------------------------------------------------------------------

    fn categorize_position(&mut self) {
        self.check_water();
        let o = self.st.origin;
        let point = [o[0], o[1], o[2] - 2.0];
        if self.st.velocity[2] > 180.0 {
            self.onground = None;
            return;
        }
        let tr = self.trace(o, point);
        self.onground = if tr.plane.normal[2] < 0.7 {
            None
        } else {
            tr.ent
        };
        if self.onground.is_some() {
            self.st.water_jump_time = 0.0;
            if self.st.waterlevel < 2 && !tr.startsolid && !tr.allsolid {
                self.st.origin = tr.endpos;
            }
        }
        if tr.ent.is_some_and(|e| e > 0) {
            self.out.touch(tr.ent);
        }
    }

    fn add_correct_gravity(&mut self) {
        if self.st.water_jump_time != 0.0 {
            return;
        }
        let g = f64::from(self.ent_gravity())
            * f64::from(self.vars.gravity)
            * 0.5
            * f64::from(self.frametime);
        let v = &mut self.st.velocity;
        v[2] = (f64::from(v[2]) - g) as f32;
        v[2] += self.st.basevelocity[2] * self.frametime;
        self.st.basevelocity[2] = 0.0;
        self.check_velocity();
    }

    fn fixup_gravity_velocity(&mut self) {
        if self.st.water_jump_time != 0.0 {
            return;
        }
        let g = f64::from(self.vars.gravity)
            * f64::from(self.frametime)
            * f64::from(self.ent_gravity())
            * 0.5;
        self.st.velocity[2] = (f64::from(self.st.velocity[2]) - g) as f32;
        self.check_velocity();
    }

    fn accelerate(&mut self, wishdir: Vec3, wishspeed: f32, accel: f32) {
        if self.dead || self.st.water_jump_time != 0.0 {
            return;
        }
        let currentspeed = dot64(self.st.velocity, wishdir);
        let addspeed = wishspeed - currentspeed as f32;
        if addspeed <= 0.0 {
            return;
        }
        let accelspeed = (f64::from(accel)
            * f64::from(self.frametime)
            * f64::from(wishspeed)
            * f64::from(self.st.friction))
        .min(f64::from(addspeed));
        self.add_scaled_velocity(accelspeed, wishdir);
    }

    fn air_accelerate(&mut self, wishdir: Vec3, wishspeed: f32, accel: f32) {
        if self.dead || self.st.water_jump_time != 0.0 {
            return;
        }
        let wishspd = wishspeed.min(AIR_WISHSPEED_CAP);
        let currentspeed = dot64(self.st.velocity, wishdir);
        let addspeed = wishspd - currentspeed as f32;
        if addspeed <= 0.0 {
            return;
        }
        // Scaled by the uncapped wishspeed: this is what makes air strafing work.
        let accelspeed = (f64::from(accel)
            * f64::from(wishspeed)
            * f64::from(self.frametime)
            * f64::from(self.st.friction))
        .min(f64::from(addspeed));
        self.add_scaled_velocity(accelspeed, wishdir);
    }

    fn add_scaled_velocity(&mut self, s: f64, dir: Vec3) {
        for (v, d) in self.st.velocity.iter_mut().zip(dir) {
            *v = (f64::from(*v) + s * f64::from(d)) as f32;
        }
    }

    fn friction(&mut self) {
        if self.st.water_jump_time != 0.0 {
            return;
        }
        let v = self.st.velocity;
        let speed = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        if speed < 0.1 {
            return;
        }
        let mut drop = 0.0f64;
        if self.onground.is_some() {
            let o = self.st.origin;
            let x = o[0] + v[0] / speed * 16.0;
            let y = o[1] + v[1] / speed * 16.0;
            let z = o[2] + self.mins()[2];
            let tr = self.trace([x, y, z], [x, y, z - 34.0]);
            let mut fr = if tr.fraction == 1.0 {
                f64::from(self.vars.friction) * f64::from(self.vars.edgefriction)
            } else {
                f64::from(self.vars.friction)
            };
            fr *= f64::from(self.st.friction);
            let control = if speed < self.vars.stopspeed {
                self.vars.stopspeed
            } else {
                speed
            };
            drop += fr * (f64::from(control) * f64::from(self.frametime));
        }
        let newspeed = (f64::from(speed) - drop).max(0.0) / f64::from(speed);
        self.st.velocity = v.map(|c| (f64::from(c) * newspeed) as f32);
    }

    fn flat_wish(&mut self) -> (Vec3, Vec3) {
        let (fmove, smove) = (self.cmd.forward_move, self.cmd.side_move);
        self.forward[2] = 0.0;
        self.right[2] = 0.0;
        normalize(&mut self.forward);
        normalize(&mut self.right);
        let (f, r) = (self.forward, self.right);
        let wishvel = [
            f[0] * fmove + r[0] * smove,
            f[1] * fmove + r[1] * smove,
            0.0,
        ];
        let mut wishdir = wishvel;
        normalize(&mut wishdir);
        (wishvel, wishdir)
    }

    fn walk_move(&mut self) {
        if self.st.fuser2 > 0.0 {
            let ratio = stamina_ratio(self.st.fuser2);
            for c in &mut self.st.velocity[..2] {
                *c = (f64::from(*c) * ratio) as f32;
            }
        }
        let (wishvel, wishdir) = self.flat_wish();
        let wishspeed = length(wishvel).min(self.maxspeed);

        self.st.velocity[2] = 0.0;
        self.accelerate(wishdir, wishspeed, self.vars.accelerate);
        self.st.velocity[2] = 0.0;
        self.st.velocity = add(self.st.velocity, self.st.basevelocity);

        if length64(self.st.velocity) < 1.0 {
            // The caller then subtracts basevelocity, leaving -basevelocity; kept as the engine has it.
            self.st.velocity = [0.0; 3];
            return;
        }

        let oldonground = self.onground;
        let (o, v, ft) = (self.st.origin, self.st.velocity, self.frametime);
        let dest = [o[0] + v[0] * ft, o[1] + v[1] * ft, o[2]];
        let tr = self.trace(o, dest);
        if tr.fraction == 1.0 {
            self.st.origin = tr.endpos;
            return;
        }
        if oldonground.is_none() && self.st.waterlevel == 0 {
            return;
        }
        if self.st.water_jump_time != 0.0 {
            return;
        }

        let original = self.st.origin;
        let originalvel = self.st.velocity;
        self.fly_move();
        let down = self.st.origin;
        let downvel = self.st.velocity;

        self.st.origin = original;
        self.st.velocity = originalvel;
        let mut dest = self.st.origin;
        dest[2] += self.vars.stepsize;
        let tr = self.trace(self.st.origin, dest);
        if !tr.startsolid && !tr.allsolid {
            self.st.origin = tr.endpos;
        }
        self.fly_move();

        let mut dest = self.st.origin;
        dest[2] -= self.vars.stepsize;
        let tr = self.trace(self.st.origin, dest);
        let use_down = if tr.plane.normal[2] < 0.7 {
            true
        } else {
            if !tr.startsolid && !tr.allsolid {
                self.st.origin = tr.endpos;
            }
            self.up = self.st.origin;
            let up = self.up;
            let downdist = (down[0] - original[0]) * (down[0] - original[0])
                + (down[1] - original[1]) * (down[1] - original[1]);
            let updist = (up[0] - original[0]) * (up[0] - original[0])
                + (up[1] - original[1]) * (up[1] - original[1]);
            downdist > updist
        };
        if use_down {
            self.st.origin = down;
            self.st.velocity = downvel;
        } else {
            self.st.velocity[2] = downvel[2];
        }
    }

    fn air_move(&mut self) {
        let (wishvel, wishdir) = self.flat_wish();
        let wishspeed = length(wishvel).min(self.maxspeed);
        self.air_accelerate(wishdir, wishspeed, self.vars.airaccelerate);
        self.st.velocity = add(self.st.velocity, self.st.basevelocity);
        self.fly_move();
    }

    fn fly_move(&mut self) -> u32 {
        let mut blocked = 0;
        let mut planes = [[0.0f32; 3]; MAX_CLIP_PLANES];
        let mut numplanes = 0;
        let mut original_velocity = self.st.velocity;
        let primal_velocity = self.st.velocity;
        let mut all_fraction = 0.0f32;
        let mut time_left = self.frametime;

        for _ in 0..4 {
            let v = self.st.velocity;
            if v == [0.0; 3] {
                break;
            }
            let o = self.st.origin;
            let end: Vec3 = std::array::from_fn(|i| {
                (f64::from(o[i]) + f64::from(time_left) * f64::from(v[i])) as f32
            });
            let tr = self.trace(o, end);
            all_fraction += tr.fraction;
            if tr.allsolid {
                self.st.velocity = [0.0; 3];
                return 4;
            }
            if tr.fraction > 0.0 {
                self.st.origin = tr.endpos;
                original_velocity = self.st.velocity;
                numplanes = 0;
            }
            if tr.fraction == 1.0 {
                break;
            }
            self.out.touch(tr.ent);
            let n = tr.plane.normal;
            if n[2] > 0.7 {
                blocked |= 1;
            }
            if n[2] == 0.0 {
                blocked |= 2;
            }
            time_left -= time_left * tr.fraction;
            if numplanes >= MAX_CLIP_PLANES {
                self.st.velocity = [0.0; 3];
                break;
            }
            planes[numplanes] = n;
            numplanes += 1;

            if numplanes == 1
                && self.st.movetype == MOVETYPE_WALK
                && (self.onground.is_none() || self.st.friction != 1.0)
            {
                let mut new_velocity = [0.0; 3];
                if planes[0][2] > 0.7 {
                    clip_velocity(original_velocity, planes[0], &mut new_velocity, 1.0);
                } else {
                    let ob = 1.0 + self.vars.bounce * (1.0 - self.st.friction);
                    clip_velocity(original_velocity, planes[0], &mut new_velocity, ob);
                }
                self.st.velocity = new_velocity;
                original_velocity = new_velocity;
            } else {
                let mut found = false;
                for i in 0..numplanes {
                    clip_velocity(original_velocity, planes[i], &mut self.st.velocity, 1.0);
                    let vel = self.st.velocity;
                    if (0..numplanes).all(|j| j == i || dot(vel, planes[j]) >= 0.0) {
                        found = true;
                        break;
                    }
                }
                if !found {
                    if numplanes != 2 {
                        self.st.velocity = [0.0; 3];
                        break;
                    }
                    let dir = cross(planes[0], planes[1]);
                    let d = dot(dir, self.st.velocity);
                    self.st.velocity = scale(dir, d);
                }
                if dot(self.st.velocity, primal_velocity) <= 0.0 {
                    self.st.velocity = [0.0; 3];
                    break;
                }
            }
        }
        if all_fraction == 0.0 {
            self.st.velocity = [0.0; 3];
        }
        blocked
    }

    // --- water ----------------------------------------------------------------------------------

    fn check_water(&mut self) -> bool {
        let (mins, maxs) = (self.mins(), self.maxs());
        let o = self.st.origin;
        self.st.waterlevel = 0;
        self.st.watertype = CONTENTS_EMPTY;
        let mut p = [
            o[0] + (mins[0] + maxs[0]) * 0.5,
            o[1] + (mins[1] + maxs[1]) * 0.5,
            o[2] + mins[2] + 1.0,
        ];
        let (cont, truecont) = self.contents(p);
        if is_water(cont) {
            self.st.watertype = cont;
            self.st.waterlevel = 1;
            let heightover2 = (f64::from(mins[2]) + f64::from(maxs[2])) * 0.5;
            p[2] = (f64::from(o[2]) + heightover2) as f32;
            if is_water(self.contents(p).0) {
                self.st.waterlevel = 2;
                p[2] = o[2] + self.st.view_ofs[2];
                if is_water(self.contents(p).0) {
                    self.st.waterlevel = 3;
                }
            }
            if (CONTENTS_CURRENT_DOWN..=CONTENTS_CURRENT_0).contains(&truecont) {
                let idx = usize::try_from(CONTENTS_CURRENT_0 - truecont).unwrap_or(0);
                let s = (50.0 * f64::from(self.st.waterlevel)) as f32;
                self.st.basevelocity = ma(self.st.basevelocity, s, CURRENT_DIRS[idx]);
            }
        }
        self.st.waterlevel > 1
    }

    fn water_move(&mut self) {
        let (fmove, smove, umove) = (self.cmd.forward_move, self.cmd.side_move, self.cmd.up_move);
        let (f, r) = (self.forward, self.right);
        let mut wishvel: Vec3 = std::array::from_fn(|i| f[i] * fmove + smove * r[i]);
        if fmove == 0.0 && smove == 0.0 && umove == 0.0 {
            wishvel[2] -= 60.0;
        } else {
            wishvel[2] += umove;
        }
        let mut wishdir = wishvel;
        let mut wishspeed = f64::from(normalize(&mut wishdir));
        if wishspeed > f64::from(self.maxspeed) {
            wishvel = scale(wishvel, (f64::from(self.maxspeed) / wishspeed) as f32);
            wishspeed = f64::from(self.maxspeed);
        }
        wishspeed *= 0.8;
        let wishspeed = wishspeed as f32;

        self.st.velocity = add(self.st.velocity, self.st.basevelocity);
        let mut tmp = self.st.velocity;
        let speed = normalize(&mut tmp);
        let newspeed = if speed != 0.0 {
            let ns =
                (speed - self.vars.friction * self.st.friction * self.frametime * speed).max(0.0);
            self.st.velocity = scale(self.st.velocity, ns / speed);
            ns
        } else {
            0.0
        };

        if wishspeed < 0.1 {
            return;
        }
        let addspeed = wishspeed - newspeed;
        if addspeed > 0.0 {
            normalize(&mut wishvel);
            let accelspeed = (self.vars.accelerate * self.st.friction * self.frametime * wishspeed)
                .min(addspeed);
            self.st.velocity = ma(self.st.velocity, accelspeed, wishvel);
        }

        let dest = ma(self.st.origin, self.frametime, self.st.velocity);
        let mut start = dest;
        start[2] += self.vars.stepsize + 1.0;
        let tr = self.trace(start, dest);
        if !tr.startsolid && !tr.allsolid {
            self.st.origin = tr.endpos;
            return;
        }
        self.fly_move();
    }

    fn check_water_jump(&mut self) {
        if self.st.water_jump_time != 0.0 || self.st.velocity[2] < -180.0 {
            return;
        }
        let v = self.st.velocity;
        let mut flatvel = [v[0], v[1], 0.0];
        let curspeed = normalize(&mut flatvel);
        let mut flatfwd = [self.forward[0], self.forward[1], 0.0];
        normalize(&mut flatfwd);
        if curspeed != 0.0 && dot(flatvel, flatfwd) < 0.0 {
            return;
        }
        let o = self.st.origin;
        let mut start = [o[0], o[1], o[2] + 8.0];
        let end = ma(start, 24.0, flatfwd);
        let save = self.usehull;
        let tr = self.trace_hull(start, end, PlayerHull::Point);
        if tr.fraction < 1.0 && tr.plane.normal[2].abs() < 0.1 {
            start[2] += self.hulls.maxs[save as usize][2] - 8.0;
            let end = ma(start, 24.0, flatfwd);
            self.st.movedir = ma([0.0; 3], -50.0, tr.plane.normal);
            let tr = self.trace_hull(start, end, PlayerHull::Point);
            if tr.fraction == 1.0 {
                self.st.water_jump_time = 2000.0;
                self.st.velocity[2] = 225.0;
                self.oldbuttons |= IN_JUMP;
                self.st.flags |= FL_WATERJUMP;
            }
        }
    }

    fn water_jump(&mut self) {
        let t = &mut self.st.water_jump_time;
        if *t > 10000.0 {
            *t = 10000.0;
        }
        if *t == 0.0 {
            return;
        }
        *t -= f32::from(self.cmd.msec);
        if *t < 0.0 || self.st.waterlevel == 0 {
            *t = 0.0;
            self.st.flags &= !FL_WATERJUMP;
        }
        self.st.velocity[0] = self.st.movedir[0];
        self.st.velocity[1] = self.st.movedir[1];
    }

    // --- duck and jump --------------------------------------------------------------------------

    fn duck(&mut self) {
        let buttons = self.cmd.buttons;
        let pressed = (self.oldbuttons ^ buttons) & buttons;
        self.oldbuttons = (self.oldbuttons & !IN_DUCK) | (buttons & IN_DUCK);

        if self.dead
            || (buttons & IN_DUCK == 0 && !self.st.in_duck && self.st.flags & FL_DUCKING == 0)
        {
            return;
        }
        let c = &mut self.cmd;
        for m in [&mut c.forward_move, &mut c.side_move, &mut c.up_move] {
            *m = (f64::from(*m) * DUCKING_MULTIPLIER) as f32;
        }

        if buttons & IN_DUCK == 0 {
            self.unduck();
            return;
        }
        if pressed & IN_DUCK != 0 && self.st.flags & FL_DUCKING == 0 {
            self.duck_time = 1000.0;
            self.st.in_duck = true;
        }
        if !self.st.in_duck {
            return;
        }
        if f64::from(self.duck_time) / 1000.0 <= 1.0 - 0.4 || self.onground.is_none() {
            self.usehull = PlayerHull::Ducked;
            self.st.view_ofs[2] = VEC_DUCK_VIEW;
            self.st.flags |= FL_DUCKING;
            self.st.in_duck = false;
            if self.onground.is_some() {
                self.st.origin[2] -= DUCK_HULL_SHIFT;
                self.fix_crouch_stuck(1.0);
                self.categorize_position();
            }
        } else {
            let t = 1.0 - f64::from(self.duck_time) / 1000.0;
            let frac = if t >= 0.0 {
                spline_fraction(t as f32, 2.5)
            } else {
                VEC_VIEW
            };
            self.st.view_ofs[2] =
                (VEC_DUCK_VIEW - DUCK_HULL_SHIFT) * frac + VEC_VIEW * (1.0 - frac);
        }
    }

    fn fix_crouch_stuck(&mut self, dir: f32) {
        if self.test_position(self.st.origin).is_none() {
            return;
        }
        let saved = self.st.origin;
        for _ in 0..36 {
            self.st.origin[2] += dir;
            if self.test_position(self.st.origin).is_none() {
                return;
            }
        }
        self.st.origin = saved;
    }

    fn unduck(&mut self) {
        let mut new = self.st.origin;
        if self.onground.is_some() {
            new[2] += DUCK_HULL_SHIFT;
        }
        if self.trace(new, new).startsolid {
            return;
        }
        self.usehull = PlayerHull::Standing;
        if self.trace(new, new).startsolid {
            self.usehull = PlayerHull::Ducked;
            return;
        }
        self.st.flags &= !FL_DUCKING;
        self.st.in_duck = false;
        self.st.view_ofs[2] = VEC_VIEW;
        self.duck_time = 0.0;
        self.st.time_step_sound = (self.st.time_step_sound - 100).max(0);
        self.st.origin = new;
        self.categorize_position();
    }

    fn jump(&mut self) {
        if self.dead {
            self.oldbuttons |= IN_JUMP;
            return;
        }
        if self.st.water_jump_time != 0.0 {
            self.st.water_jump_time -= f32::from(self.cmd.msec);
            if self.st.water_jump_time < 0.0 {
                self.st.water_jump_time = 0.0;
            }
            return;
        }
        if self.st.waterlevel >= 2 {
            self.onground = None;
            self.st.velocity[2] = match self.st.watertype {
                CONTENTS_WATER => 100.0,
                CONTENTS_SLIME => 80.0,
                _ => 50.0,
            };
            if self.swim_time <= 0.0 {
                self.swim_time = 1000.0;
            }
            return;
        }
        if self.onground.is_none() {
            self.oldbuttons |= IN_JUMP;
            return;
        }
        if self.oldbuttons & IN_JUMP != 0 {
            return;
        }
        if self.st.in_duck && self.st.flags & FL_DUCKING != 0 {
            return;
        }
        self.onground = None;
        self.prevent_mega_bunny_jumping();
        if length(self.st.velocity) >= 150.0 {
            self.play_step_sound();
        }
        self.st.velocity[2] = JUMP_SPEED as f32;
        if self.st.fuser2 > 0.0 {
            self.st.velocity[2] =
                (f64::from(self.st.velocity[2]) * stamina_ratio(self.st.fuser2)) as f32;
        }
        self.st.fuser2 = STAMINA_RESET;
        self.fixup_gravity_velocity();
        self.oldbuttons |= IN_JUMP;
        self.out.jumped = true;
    }

    fn prevent_mega_bunny_jumping(&mut self) {
        self.st.velocity = bunnyhop_cap(self.st.velocity, self.maxspeed);
    }

    // --- stuck ----------------------------------------------------------------------------------

    fn next_stuck_offset(&mut self) -> (usize, Vec3) {
        let idx = self.st.stuck_index % STUCK_TABLE_LEN;
        self.st.stuck_index += 1;
        (idx, stuck_table()[idx])
    }

    fn check_stuck(&mut self) -> bool {
        let Some(hit) = self.test_position(self.st.origin) else {
            self.st.stuck_index = 0;
            return false;
        };
        let base = self.st.origin;
        if self.st.stuck_check_time >= self.now - CHECKSTUCK_MINTIME {
            return true;
        }
        self.st.stuck_check_time = self.now;
        self.out.touch(Some(hit));

        let (i, off) = self.next_stuck_offset();
        let test = add(base, off);
        let last_hit = match self.test_position(test) {
            None => {
                self.st.stuck_index = 0;
                // Only the coarse offsets are applied; a small one leaves the player in place.
                if i >= 27 {
                    self.st.origin = test;
                }
                return false;
            }
            Some(h) => h,
        };

        // PhysEnt carries no player index; players are the only box-shaped slideboxes in CS.
        let is_player = self
            .physents
            .get(last_hit)
            .is_some_and(|pe| pe.model.is_none() && pe.solid == SOLID_SLIDEBOX);
        if self.cmd.buttons & (IN_JUMP | IN_DUCK | IN_ATTACK) != 0 && is_player {
            for z in [0.0, 18.0, 36.0, 54.0, 72.0] {
                for x in [-8.0, 0.0, 8.0] {
                    for y in [-8.0, 0.0, 8.0] {
                        let p = add(base, [x, y, z]);
                        if self.test_position(p).is_none() {
                            self.st.origin = p;
                            return false;
                        }
                    }
                }
            }
        }
        true
    }

    // --- ladders, toss, spectator, noclip ------------------------------------------------------

    fn find_ladder(&self) -> Option<usize> {
        let pmins = self.mins();
        self.moveents.iter().position(|pe| {
            let Some((map, model)) = pe.model else {
                return false;
            };
            if pe.skin != CONTENTS_LADDER {
                return false;
            }
            let Some(hull) = map.hull(model, self.usehull.bsp_hull()) else {
                return false;
            };
            let offset = add(sub(hull.clip_mins, pmins), pe.origin);
            hull.point_contents(sub(self.st.origin, offset)) != CONTENTS_EMPTY
        })
    }

    fn ladder_move(&mut self, ladder: usize) {
        if self.st.movetype == MOVETYPE_NOCLIP {
            return;
        }
        let pe = &self.moveents[ladder];
        let Some((map, model)) = pe.model else {
            return;
        };
        let Some(sub_model) = map.models().get(model) else {
            return;
        };
        let center = std::array::from_fn(|i| (sub_model.mins[i] + sub_model.maxs[i]) * 0.5);

        self.st.movetype = MOVETYPE_FLY;
        let o = self.st.origin;
        let floor = [o[0], o[1], o[2] + self.mins()[2] - 1.0];
        let on_floor = self.contents(floor).0 == CONTENTS_SOLID;
        self.gravity = 0.0;

        let tr = trace_model(pe, o, center);
        if tr.fraction == 1.0 {
            return;
        }
        let mut spd = MAX_CLIMB_SPEED.min(self.maxspeed);
        let [vpn, vright, _] = angle_vectors(self.angles);
        if self.st.flags & FL_DUCKING != 0 {
            spd = (f64::from(spd) * DUCKING_MULTIPLIER) as f32;
        }
        let b = self.cmd.buttons;
        let mut f = 0.0;
        let mut r = 0.0;
        if b & IN_BACK != 0 {
            f -= spd;
        }
        if b & IN_FORWARD != 0 {
            f += spd;
        }
        if b & IN_MOVELEFT != 0 {
            r -= spd;
        }
        if b & IN_MOVERIGHT != 0 {
            r += spd;
        }
        let n = tr.plane.normal;
        if b & IN_JUMP != 0 {
            self.st.movetype = MOVETYPE_WALK;
            self.st.velocity = scale(n, 270.0);
        } else if f != 0.0 || r != 0.0 {
            let vel = ma(scale(vpn, f), r, vright);
            let mut perp = cross([0.0, 0.0, 1.0], n);
            normalize(&mut perp);
            let normal = dot(vel, n);
            let lateral = sub(vel, scale(n, normal));
            self.st.velocity = ma(lateral, -normal, cross(n, perp));
            if on_floor && normal > 0.0 {
                self.st.velocity = ma(self.st.velocity, MAX_CLIMB_SPEED, n);
            }
        } else {
            self.st.velocity = [0.0; 3];
        }
    }

    fn push_entity(&mut self, push: Vec3) -> Trace {
        let end = add(self.st.origin, push);
        let tr = self.trace(self.st.origin, end);
        self.st.origin = tr.endpos;
        if tr.fraction < 1.0 && !tr.allsolid {
            self.out.touch(tr.ent);
        }
        tr
    }

    fn physics_toss(&mut self) {
        self.check_water();
        if self.st.velocity[2] > 0.0 {
            self.onground = None;
        }
        if self.onground.is_some()
            && self.st.basevelocity == [0.0; 3]
            && self.st.velocity == [0.0; 3]
        {
            return;
        }
        self.check_velocity();
        let mt = self.st.movetype;
        if !matches!(
            mt,
            MOVETYPE_FLY | MOVETYPE_BOUNCEMISSILE | MOVETYPE_FLYMISSILE
        ) {
            let g = self.ent_gravity() * self.vars.gravity * self.frametime;
            let v = &mut self.st.velocity;
            v[2] -= g;
            v[2] += self.st.basevelocity[2] * self.frametime;
            self.st.basevelocity[2] = 0.0;
            self.check_velocity();
        }
        self.st.velocity = add(self.st.velocity, self.st.basevelocity);
        self.check_velocity();
        let mv = scale(self.st.velocity, self.frametime);
        self.st.velocity = sub(self.st.velocity, self.st.basevelocity);
        let tr = self.push_entity(mv);
        self.check_velocity();

        if tr.allsolid {
            self.onground = tr.ent;
            self.st.velocity = [0.0; 3];
            return;
        }
        if tr.fraction == 1.0 {
            self.check_water();
            return;
        }
        let backoff = match mt {
            MOVETYPE_BOUNCE => 2.0 - self.st.friction,
            MOVETYPE_BOUNCEMISSILE => 2.0,
            _ => 1.0,
        };
        let v = self.st.velocity;
        clip_velocity(v, tr.plane.normal, &mut self.st.velocity, backoff);
        if tr.plane.normal[2] > 0.7 {
            if self.st.velocity[2] < self.vars.gravity * self.frametime {
                self.onground = tr.ent;
                self.st.velocity[2] = 0.0;
            }
            let bouncy = matches!(mt, MOVETYPE_BOUNCE | MOVETYPE_BOUNCEMISSILE);
            if dot(self.st.velocity, self.st.velocity) < 900.0 || !bouncy {
                self.onground = tr.ent;
                self.st.velocity = [0.0; 3];
            } else {
                let s = (1.0 - tr.fraction) * self.frametime * 0.9;
                self.push_entity(scale(self.st.velocity, s));
            }
        }
        self.check_water();
    }

    fn spectator_move(&mut self) {
        if self.st.iuser1 != OBS_ROAMING {
            // Locked observer modes copy the target's origin from the physents; CS game code
            // positions observers itself, so that is left to the caller.
            return;
        }
        let speed = length(self.st.velocity);
        if speed >= 1.0 {
            let control = speed.max(self.vars.stopspeed);
            let drop = self.vars.friction * 1.5 * (control * self.frametime);
            self.st.velocity = scale(self.st.velocity, (speed - drop).max(0.0) / speed);
        } else {
            self.st.velocity = [0.0; 3];
        }
        normalize(&mut self.forward);
        normalize(&mut self.right);
        let (f, r) = (self.forward, self.right);
        let (fmove, smove) = (self.cmd.forward_move, self.cmd.side_move);
        let mut wishvel: Vec3 = std::array::from_fn(|i| f[i] * fmove + r[i] * smove);
        wishvel[2] += self.cmd.up_move;
        let mut wishdir = wishvel;
        let mut wishspeed = normalize(&mut wishdir);
        if wishspeed > self.vars.spectator_maxspeed {
            wishspeed = self.vars.spectator_maxspeed;
        }
        let addspeed = wishspeed - dot(self.st.velocity, wishdir);
        if addspeed <= 0.0 {
            return;
        }
        let accelspeed = (self.vars.accelerate * self.frametime * wishspeed).min(addspeed);
        self.st.velocity = ma(self.st.velocity, accelspeed, wishdir);
        self.st.origin = ma(self.st.origin, self.frametime, self.st.velocity);
    }

    fn noclip(&mut self) {
        normalize(&mut self.forward);
        normalize(&mut self.right);
        let (f, r) = (self.forward, self.right);
        let (fmove, smove) = (self.cmd.forward_move, self.cmd.side_move);
        let mut wishvel: Vec3 = std::array::from_fn(|i| f[i] * fmove + r[i] * smove);
        wishvel[2] += self.cmd.up_move;
        self.st.origin = ma(self.st.origin, self.frametime, wishvel);
        self.st.velocity = [0.0; 3];
    }

    // --- sounds that change state ---------------------------------------------------------------

    fn play_step_sound(&mut self) {
        self.st.step_left = i32::from(self.st.step_left == 0);
    }

    fn update_step_sound(&mut self) {
        if self.st.time_step_sound > 0 || self.st.flags & FL_FROZEN != 0 {
            return;
        }
        if length(self.st.velocity) <= 150.0 {
            self.st.time_step_sound = 400;
            return;
        }
        let ladder = self.st.movetype == MOVETYPE_FLY;
        if !ladder && self.onground.is_none() {
            return;
        }
        let height = self.maxs()[2] - self.mins()[2];
        let o = self.st.origin;
        let mut t = if ladder {
            350
        } else if self.contents([o[0], o[1], o[2] - 0.3 * height]).0 == CONTENTS_WATER {
            600
        } else {
            300
        };
        if self.st.flags & FL_DUCKING != 0 || ladder {
            t += 100;
        }
        self.st.time_step_sound = t;
        self.play_step_sound();
    }

    fn check_falling(&mut self) {
        let fall = self.st.fall_velocity;
        if self.onground.is_some() && !self.dead && fall >= FALL_PUNCH_THRESHOLD {
            let mut fvol = 0.5;
            if self.st.waterlevel <= 0 {
                if fall > MAX_SAFE_FALL_SPEED {
                    fvol = 1.0;
                } else if fall > MAX_SAFE_FALL_SPEED / 2.0 {
                    fvol = 0.85;
                } else if fall < MIN_BOUNCE_SPEED {
                    fvol = 0.0;
                }
            }
            if fvol > 0.0 {
                self.play_step_sound();
                self.st.time_step_sound = 300;
                self.st.punchangle[2] = (f64::from(fall) * 0.013) as f32;
                // The engine clamps pitch here although it just set roll.
                if self.st.punchangle[0] > 8.0 {
                    self.st.punchangle[0] = 8.0;
                }
            }
        }
        if self.onground.is_some() {
            if fall > 0.0 {
                self.out.landed_velocity = Some(fall);
            }
            self.st.fall_velocity = 0.0;
        }
    }
}

/// `PM_DropPunchAngle`: decays the punch angle towards zero.
pub fn drop_punch_angle(mut p: Vec3, frametime: f32) -> Vec3 {
    let len = f64::from(normalize(&mut p));
    let len = (len - (10.0 + len * 0.5) * f64::from(frametime)).max(0.0);
    scale(p, len as f32)
}

/// `PM_CalcRoll`; always zero with CS's `sv_rollangle 0`.
pub fn calc_roll(angles: Vec3, velocity: Vec3, rollangle: f32, rollspeed: f32) -> f32 {
    let right = angle_vectors(angles)[1];
    let side = dot64(velocity, right);
    let sign = if side < 0.0 { -1.0 } else { 1.0 };
    let side = side.abs();
    let side = if side < f64::from(rollspeed) {
        side * f64::from(rollangle) / f64::from(rollspeed)
    } else {
        f64::from(rollangle)
    };
    (side * sign) as f32
}

/// `PM_PreventMegaBunnyJumping` with CS's 1.2x limit and 0.8 crop.
pub fn bunnyhop_cap(velocity: Vec3, maxspeed: f32) -> Vec3 {
    let maxscaled = BUNNYJUMP_MAX_SPEED_FACTOR * maxspeed;
    if maxscaled <= 0.0 {
        return velocity;
    }
    let spd = length64(velocity);
    if spd <= f64::from(maxscaled) {
        return velocity;
    }
    let fraction = (f64::from(maxscaled) / spd * BUNNYJUMP_CROP) as f32;
    scale(velocity, fraction)
}

#[cfg(test)]
mod tests;
