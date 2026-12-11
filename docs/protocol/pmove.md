# Player movement (pmove), Counter-Strike 1.6

This document specifies the shared player-movement algorithm: what the server
runs for every client `usercmd` and what the client DLL runs to predict its own
movement. The server must produce the same results the client predicts, or the
player jitters or rubber-bands.

Sources: the behaviour was taken from the ReGameDLL_CS player-move code
(a reverse-engineered rebuild of the CS 1.6 game DLL) and from the ReHLDS
engine (`SV_RunCmd`, `SV_SetupPMove`, `SV_FinishPMove`, the pmove collision
helpers). Some points were also checked against the local install
(`~/cs16-dev/server`, `cstrike/delta.lst`) and the NextClient `client.so`
(32-bit, built with debug info). No code is copied here. The steps are written
as pseudocode and the constants as numbers. Points that were not confirmed are
marked **UNVERIFIED**.

Tags used below:

- **[CS]**: Counter-Strike specific (differs from Half-Life's player move).
- **[HL]**: inherited unchanged from Half-Life.
- **[ReGameDLL]**: something the reference server binary does that the stock
  Valve CS client does not. Do **not** copy it, but know about it when you
  compare against traces recorded on the local server.

Collision is out of scope. The primitives are those of
`crates/goldsrc-physics`: `player_trace`, `test_player_position`,
`point_contents`, `angle_vectors` (and `angle_vectors_transpose`), with
`PlayerHull` 0 = standing, 1 = ducked, 2 = point, 3 = large. §11 lists every
query pmove makes.

---

## 0. Conventions

| Item | Rule |
|---|---|
| Vectors | `vec3` of `f32`. Index 0 = x, 1 = y, 2 = z. |
| Angles | Degrees. `angles[0]` = PITCH, `[1]` = YAW, `[2]` = ROLL. |
| `onground` | `-1` = in the air, otherwise the index of a physent (0 = world). |
| `dot(a,b)` | `a0*b0 + a1*b1 + a2*b2`, evaluated left to right. |
| `cross(a,b)` | `(a1*b2 - a2*b1, a2*b0 - a0*b2, a0*b1 - a1*b0)`. |
| `length(v)` | `sqrt(v0*v0 + v1*v1 + v2*v2)` (sum left to right). |
| `normalize(v)` | `len = sqrt(v0*v0+v1*v1+v2*v2)`; if `len != 0`: `inv = 1/len`, `v[i] *= inv` for each i; **returns `len`** (the length before normalising). A zero vector is left unchanged and returns 0. |
| `v_ma(a, s, b)` | `a[i] + s*b[i]` for each i. |
| `v_scale(v, s)` | `s*v[i]` for each i. |
| Button bits | `IN_ATTACK=1<<0`, `IN_JUMP=1<<1`, `IN_DUCK=1<<2`, `IN_FORWARD=1<<3`, `IN_BACK=1<<4`, `IN_MOVELEFT=1<<9`, `IN_MOVERIGHT=1<<10`, `IN_RUN=1<<12`. |
| Flags | `FL_ONGROUND=1<<9`, `FL_WATERJUMP=1<<11`, `FL_FROZEN=1<<12`, `FL_DUCKING=1<<14`, `FL_ONTRAIN=1<<24`. |
| Movetypes | `NONE=0`, `WALK=3`, `FLY=5`, `TOSS=6`, `NOCLIP=8`, `BOUNCE=10` (also `BOUNCEMISSILE=11`, `FLYMISSILE=9`, toss only). |
| Contents | `EMPTY=-1`, `SOLID=-2`, `WATER=-3`, `SLIME=-4`, `LAVA=-5`, `CURRENT_0=-9`, `CURRENT_90=-10`, `CURRENT_180=-11`, `CURRENT_270=-12`, `CURRENT_UP=-13`, `CURRENT_DOWN=-14`, `TRANSLUCENT=-15`, `LADDER=-16`. |

### 0.1 Player hulls

| usehull | mins | maxs | BSP clip hull used |
|---|---|---|---|
| 0 standing | (-16,-16,-36) | (16,16,36) | hulls[1] |
| 1 ducked | (-16,-16,-18) | (16,16,18) | hulls[3] |
| 2 point | (0,0,0) | (0,0,0) | hulls[0] |
| 3 large | (-32,-32,-32) | (32,32,32) | hulls[2] |

The origin is the centre of the box. Standing, the feet are at `origin.z - 36`.
Ducked, they are at `origin.z - 18`. Going from standing to ducked on the ground
lowers the origin by 18, so the feet do not move.

### 0.2 Constants

| Name | Value | Note |
|---|---|---|
| `STOP_EPSILON` | 0.1 | ClipVelocity dead zone |
| `MAX_CLIP_PLANES` | 5 | FlyMove |
| `numbumps` | 4 | FlyMove iterations |
| ground probe | 2 units down | CategorizePosition |
| floor normal | `normal.z >= 0.7` = walkable (the code tests `< 0.7f` = not ground) | |
| `PM_VEC_VIEW` | 17 | standing eye height **[CS]** (Half-Life uses 28) |
| `PM_VEC_DUCK_VIEW` | 12 | ducked eye height |
| `PM_DEAD_VIEWHEIGHT` | -8 | |
| duck hull shift | 18 | `-18 - (-36)` |
| `TIME_TO_DUCK` | 0.4 s | |
| `PLAYER_DUCKING_MULTIPLIER` | 0.333 | |
| `MAX_CLIMB_SPEED` | 200 | ladder |
| ladder jump-off speed | 270 | |
| `WJ_HEIGHT` | 8 | water jump probe |
| jump speed | `sqrt(2*800*45)` = 268.32815729997475 (f64), f32 = `0x43862A01` = 268.3281555 | **[CS]** |
| jump stamina reset | `fuser2 = 1315.789429` (f32 `0x44A47943` = 1315.7894287) | **[CS]** |
| `BUNNYJUMP_MAX_SPEED_FACTOR` | 1.2 | **[CS]** (Half-Life uses 1.7) |
| bunny crop factor | 0.8 | **[CS]** (Half-Life uses 0.65) |
| `PM_CHECKSTUCK_MINTIME` | 0.05 s | |
| fall punch threshold | 250 | `PM_PLAYER_FALL_PUNCH_THRESHHOLD` |
| max safe fall speed | 580 | |
| min bounce speed | 350 | |
| air accel wishspeed cap | 30 | |

Note: the bunny-hop cap is **1.2 × maxspeed** in CS, not 1.7 × (the 1.7 value
is Half-Life's).

### 0.3 Movevars in CS

The server sends movevars to the client (`svc_newmovevars`), and the client
predicts with them. The CS game rules force `sv_accelerate 5`,
`sv_friction 4` and `sv_stopspeed 75` at every round start and about once per
second (so the engine defaults of 10/4/100 are never in effect). Other values
are the engine defaults unless a config changes them: `sv_gravity 800`,
`sv_maxspeed 320`, `sv_airaccelerate 10`, `sv_wateraccelerate 10`
(not used by CS pmove), `edgefriction 2`, `sv_waterfriction 1` (not used),
`sv_bounce 1`, `sv_stepsize 18`, `sv_maxvelocity 2000`,
`sv_spectatormaxspeed 500`, `sv_rollangle 0`, `sv_rollspeed 0`,
`mp_footsteps 1`, `entgravity 1`.

---

## 1. Floating-point policy (read first)

Bit-exact f32 agreement with the client is **not achievable in general**, and
it is not needed:

1. The NextClient `client.so` pmove code uses **x87** instructions
   (`flds/fmul/fucomip`). Intermediate values are kept in 80-bit registers and
   rounded to f32 only when gcc spills them to memory. The Windows
   `client.dll` (MSVC, x87, 53-bit precision by default) behaves differently
   again. The engine also changes the FPU control word (`Sys_SetFPCW`,
   `Sys_PushFPCW_SetHigh`), so the precision in effect during prediction is
   **UNVERIFIED**.
2. The client does not keep its own running state. Every frame it **starts
   again from the last state the server acknowledged** (clientdata plus its
   own entity state) and replays the commands not yet acknowledged. A
   difference of a few ulps is therefore thrown away on the next server
   update. It never builds up. (This is GoldSrc's known prediction model.
   The exact client code was not inspected: **UNVERIFIED** in detail.)
3. The state is quantised on the wire anyway: clientdata `origin` is 1/1024
   (24-bit signed), `velocity` is 1/8 (16-bit signed), `view_ofs[2]` is 1/4,
   `fuser2` is an integer (14 bits), `flDuckTime`, `flTimeStepSound` and
   `flSwimTime` are integers.

What matters is that the **logic matches**: every branch, every threshold,
every clamp and the order of steps. Floating-point differences matter only
where they flip a branch (for example a plane normal at exactly 0.7, or a
speed exactly equal to a cap). These cases are rare.

Rules for the implementation:

- Store every `vec3`/scalar state field as **f32**.
- Wherever this spec says **(f64)**, evaluate that expression in f64 and round
  once when it is stored to an f32 field. These are the places where the C
  source mixes in a `double` literal (C promotes the expression to double), or
  where ReGameDLL marks the variable as `real_t`. ReGameDLL uses `real_t` for
  the variables that must be kept in high precision to match the original
  binary in its unit tests. Everywhere else, use plain f32 arithmetic in the
  order shown.
- `frametime = (cmd.msec as f64 * 0.001) as f32`. Do **not** use
  `msec as f32 * 0.001f32`: for msec = 10 the two give `0.0099999998` and
  `0.0100000007`.
- Thresholds written with an `f` suffix (`0.7f`, `0.1f`) are compared against
  the f32 constant. Thresholds without one (`0.1` STOP_EPSILON, `0.99`) are
  compared in f64. Whether the original client compares normals against
  `0.7f` or against the f64 `0.7` is **UNVERIFIED**. The two differ only when
  the normal is exactly 0.69999999. Follow ReGameDLL: use `0.7f`.
- Keep the server's own state **unquantised**. Do not round to the wire
  precision on the server.

The test harness (§14) should be able to switch an "f64 intermediates" mode on
and off, so that both modes can be measured against recorded traces.

---

## 2. Where pmove runs on the server (engine side)

### 2.1 Command intake

- The client sends commands in `clc_move` (see signon.md). `msec` is a
  **byte** (0..255). The stock engine does not clamp the time budget
  (speed-hack limiting is a ReHLDS addition: `sv_rehlds_movecmd_*`; it can be
  left out or added later).
- Dropped commands are replayed when `net_drop < 24`. When there are more
  dropped commands than backup commands, the last known command is replayed
  for the extra ones. Then the backup commands are replayed (oldest first),
  then the new ones (oldest first).
- If the server is paused, or the player has `FL_FROZEN`, every command's
  `msec`, move values and buttons are zeroed, and its viewangles are set to
  the current `v_angle` before it runs.
- Otherwise `v_angle` is set to the viewangles of the most recent command
  before any command runs.

### 2.2 `SV_RunCmd(cmd)`, for each command

1. **Split long commands:** if `cmd.msec > 50`, run the command twice, each
   time with `msec = floor(msec / 2)` (so an odd msec loses 1 ms), and with
   `impulse = 0` on the second half. Do nothing else for this command. Whether
   the client splits the same way during prediction is **UNVERIFIED** (it is
   likely, and it is the Quake heritage).
2. Lag compensation set-up (moves *other* players back in time, for weapon
   traces only). The pmove physents use the **true** (current) positions of
   the other players, not the moved-back ones.
3. Game `CmdStart`.
4. `frametime = (cmd.msec * 0.001) as f32`. `svtimebase += frametime`.
5. If `impulse != 0`, set `v.impulse`. Clear `v.clbasevelocity`. Set
   `v.button = cmd.buttons`.
6. **SV_CheckMovingGround** (conveyors), before pmove:
   - if `FL_ONGROUND` is set, `groundentity` is set, and it has `FL_CONVEYOR`:
     if `FL_BASEVELOCITY` is already set,
     `basevelocity += ground.speed * ground.movedir`, otherwise
     `basevelocity = ground.movedir * ground.speed`. Then set
     `FL_BASEVELOCITY`.
   - if `FL_BASEVELOCITY` is **not** set: the base velocity left over from
     the last command is merged into velocity:
     `velocity = velocity + (frametime*0.5 + 1.0) * basevelocity`
     (f32 scale), then `basevelocity = 0`.
   - clear `FL_BASEVELOCITY`.
7. `pmove.oldangles = v.v_angle` (the angles from before this command).
   If `v.fixangle == 0`: `v.v_angle = cmd.viewangles`.
8. Game `PlayerPreThink` (with `time = svtimebase`), then the player's
   `Think` if it is due. Game code may change maxspeed, flags, velocity,
   basevelocity and so on here.
9. If `length(v.basevelocity) > 0`: `v.clbasevelocity = v.basevelocity`.
10. **SV_SetupPMove** (§3.1), then the game's `PM_Move(pmove, server=1)`.
11. If movevars changed, send `svc_newmovevars`.
12. **SV_FinishPMove** (§3.2).
13. **SV_ProcessImpacts**: if the player is solid, relink it, then for each
    touch entry, temporarily set `velocity = entry.deltavelocity` and run
    `SV_Impact(touched, player, trace)`. Afterwards restore the velocity.
14. `PlayerPostThink` (with `time = svtimebase`, `frametime`). This is where
    fall damage is computed from `flFallVelocity`. Then `CmdEnd`. Then undo
    the lag compensation.

### 2.3 Physent lists (rebuilt for every command)

- `physents[0]` = the world (BSP model, `solid = SOLID_BSP`, `info = 0`).
- Then every linked edict whose absolute bounds overlap
  `origin ± 256` on all axes, except:
  - edicts hidden by the group filter;
  - edicts owned by the player, and the player itself;
  - edicts whose `solid` is not BSP, BBOX, SLIDEBOX or NOT;
  - `SOLID_NOT` edicts unless they have both `skin != 0` and a model;
  - `SOLID_BSP` edicts with `FL_MONSTERCLIP`;
  - dead clients (`FL_CLIENT` with `health <= 0`);
  - edicts with `mins.z == 0 && maxs.z == 1`, or with a zero `size`.
- Any edict with `solid == SOLID_NOT && skin == CONTENTS_LADDER (-16)` goes
  into **moveents** (at most 64). Every other edict goes into **physents**
  (at most 600).
- Each physent records: origin (for players, the true origin), angles,
  `info` = edict index, `player` (= index if it is a client, else 0),
  `model` (BSP model for SOLID_BSP, or for SOLID_NOT with a model),
  `mins/maxs` (for boxes), `solid`, `skin` (contents), `rendermode`,
  `movetype`, `frame`, `sequence`, `controller`, `blending`, `iuser*`,
  `fuser*`, `vuser*`, and a studio model when it is a SOLID_BBOX with a
  hitbox-traced model.
- Other players are SOLID_SLIDEBOX boxes with their `v.mins/maxs`. Note:
  the local server runs **ReSemiClip**, which changes player-versus-player
  collision. Turn it off when recording reference traces.

---

## 3. Inputs and outputs

### 3.1 `SV_SetupPMove`: filling `playermove`

| pmove field | source |
|---|---|
| `server` | 1 |
| `multiplayer` | `maxclients > 1` |
| `time` | `1000 * svtimebase` (f32; not used by CS pmove) |
| `frametime` | `(msec*0.001) as f32` (pmove recomputes it anyway) |
| `usehull` | `1` if `v.flags & FL_DUCKING`, else `0` |
| `maxspeed` | the **`sv_maxspeed` cvar** |
| `clientmaxspeed` | `v.maxspeed` (set by the game: weapon speed, 1 in freeze time, ...) |
| `flDuckTime` | `v.flDuckTime` (int in entvars, converted to f32) |
| `bInDuck`, `iStepLeft`, `flFallVelocity` | the matching entvars |
| `flTimeStepSound` | `v.flTimeStepSound` (**int** in both structs) |
| `flSwimTime` | `v.flSwimTime` (int, converted to f32) |
| `oldbuttons` | `v.oldbuttons` (= the buttons of the previous command, see §3.2) |
| `physinfo` | the client's physinfo string |
| `origin`, `velocity`, `movedir`, `basevelocity`, `view_ofs`, `punchangle` | the matching entvars |
| `angles` | `v.v_angle` (overwritten by PM_CheckParameters unless dead) |
| `oldangles` | `v.v_angle` from before this command (§2.2 step 7) |
| `deadflag`, `effects`, `gravity`, `friction`, `movetype`, `flags` | the matching entvars |
| `spectator` | 0 (CS observers use `iuser1` instead) |
| `waterjumptime` | `v.teleport_time` |
| `dead` | `v.health <= 0` |
| `player_index` | edict index − 1 |
| `iuser1..4`, `fuser1..4`, `vuser1..4` | the matching entvars |
| `cmd` | the command (with the halved msec when it was split) |
| `player_mins/maxs` | the hull table, §0.1 |
| `movevars` | the current movevars |
| `runfuncs` | 1 |

The engine does **not** set `onground`, `waterlevel`, `watertype` or
`oldwaterlevel`. It uses one global pmove struct, so these keep the values
from the previous `PM_Move` call (possibly another player's). pmove
recomputes them in `PM_CategorizePosition` before it reads them, except on
the "stuck, too soon" early return (§9), where stale values are written back.
Implementation choice: keep this player's values from its last command.
This deviates harmlessly from the engine's quirk.

### 3.2 `SV_FinishPMove`: writing results back

`deadflag`, `effects`, `teleport_time = waterjumptime`, `waterlevel`,
`watertype`, `flags`, `friction`, `movetype`, `maxspeed = clientmaxspeed`,
`iStepLeft`, `view_ofs`, `movedir`, `punchangle`. Then the
`FL_ONGROUND` flag: cleared if `onground == -1`, otherwise set, with
`groundentity = edict(physents[onground].info)`. Then `origin`, `velocity`,
`basevelocity`. If `fixangle == 0`: `v_angle = pmove.angles` (this includes
punch and roll), and the model angles are
`(-(pmove.angles.pitch) / 3.0 (f64), yaw, roll)`. Then `bInDuck`,
`flDuckTime = trunc(flDuckTime)`, `flTimeStepSound`, `flFallVelocity`,
`flSwimTime = trunc(flSwimTime)`, **`oldbuttons = cmd.buttons`** (any
changes pmove made to `oldbuttons` are thrown away), `iuser*`, `fuser*`,
`vuser*`. Finally `mins/maxs/size = player hull[usehull]`.

**Not** written back: `gravity` (the ladder code's `gravity = 0` stays inside
pmove), `onground` itself, `oldwaterlevel`.

### 3.3 What the client needs (sent every frame)

Clientdata (from the game's `UpdateClientData`): `flags`, `origin`,
`velocity`, `view_ofs`, `punchangle`, `bInDuck`, `flTimeStepSound`,
`flDuckTime`, `flSwimTime`, `waterjumptime = int(teleport_time)`,
`waterlevel`, `watertype`, `maxspeed` (= `v.maxspeed`, the clientmaxspeed),
`physinfo`, `health`, `deadflag`, `iuser1..3` (for alive non-observers
`iuser3` is replaced by the CS status bits, `PLAYER_CAN_SHOOT` etc.),
`fuser1..3`, `fov`, `weaponanim`, `pushmsec`.

The local player's own entity state: `movetype`, `solid`, `mins/maxs`,
`friction`, `gravity`, `usehull = (FL_DUCKING ? 1 : 0)`, `basevelocity`,
`spectator`, `origin`.

Movevars: `svc_newmovevars` (§0.3).

How the client fills its own pmove from these is **UNVERIFIED** in detail.
Expected: `maxspeed` from movevars, `clientmaxspeed` from `cd.maxspeed`,
`dead` from health, `oldbuttons` from the previous command.

---

## 4. Top level: `PM_Move(pmove, server)`

```
PM_PlayerMove(server)
flags.FL_ONGROUND = (onground != -1)
if !multiplayer && movetype == WALK: friction = 1.0
```

### 4.1 `PM_PlayerMove`

```
pmove.server = server
PM_CheckParameters()                      // §5.1 (uses the frametime the engine set)
numtouch = 0
frametime = (cmd.msec * 0.001) as f32     // (f64) then rounded
PM_ReduceTimers()                         // §5.3
(forward, right, up) = angle_vectors(angles)   // §5.4

if (spectator || iuser1 > 0) && (iuser3 <= 0 || deadflag == DEAD_DEAD(2)):
    PM_SpectatorMove(); PM_CategorizePosition(); return     // §10.3

if movetype != NOCLIP && movetype != NONE:
    if PM_CheckStuck(): return                               // §9

PM_CategorizePosition()                                      // §6.3
oldwaterlevel = waterlevel
if onground == -1: flFallVelocity = -velocity.z

ladder = none
if !dead && !(flags & FL_ONTRAIN):
    ladder = PM_Ladder()                                     // §10.1

PM_Duck()                                                    // §8.1
PM_UpdateStepSound()                                         // §10.5

if !dead && !(flags & FL_ONTRAIN):
    if ladder: PM_LadderMove(ladder)                         // §10.1
    else if movetype != WALK && movetype != NOCLIP:
        movetype = WALK          // also turns an alive player's NONE/TOSS/FLY into WALK

switch movetype:
  NONE:   nothing
  NOCLIP: PM_NoClip()                                        // §10.4
  TOSS, BOUNCE: PM_Physics_Toss()                            // §10.2
  FLY:
     PM_CheckWater()
     if cmd.buttons & IN_JUMP: { if !ladder: PM_Jump() }
     else: oldbuttons &= ~IN_JUMP
     velocity += basevelocity; PM_FlyMove(); velocity -= basevelocity
  WALK:  see §4.2
  other: nothing (prints a debug message)
```

The `switch` reads `movetype` after `PM_LadderMove` has run. A jump off a
ladder sets WALK during that call, so the WALK branch handles that frame.

### 4.2 The WALK branch

```
if !(waterlevel > 1): PM_AddCorrectGravity()                 // first half of gravity, §6.4

if waterjumptime != 0:
    PM_WaterJump(); PM_FlyMove(); PM_CheckWater(); return    // no categorize, no water sounds

if waterlevel >= 2:
    if waterlevel == 2: PM_CheckWaterJump()                  // §7.3
    if velocity.z < 0 && waterjumptime != 0: waterjumptime = 0
    if cmd.buttons & IN_JUMP: PM_Jump()  else: oldbuttons &= ~IN_JUMP
    PM_WaterMove()                                           // §7.2
    velocity -= basevelocity
    PM_CategorizePosition()
else:
    if cmd.buttons & IN_JUMP: { if !ladder: PM_Jump() }      // §8.3
    else: oldbuttons &= ~IN_JUMP
    if onground != -1: velocity.z = 0; PM_Friction()         // §6.6, before basevelocity is added
    PM_CheckVelocity()
    if onground != -1: PM_WalkMove()   else: PM_AirMove()    // §6.7 / §6.8
    PM_CategorizePosition()
    velocity -= basevelocity
    PM_CheckVelocity()
    if !(waterlevel > 1): PM_FixupGravityVelocity()          // second half, §6.4
    if onground != -1: velocity.z = 0
    PM_CheckFalling()                                        // §10.6
PM_PlayWaterSounds()   // sound only
```

`PM_Jump` sets `onground = -1`. On the jump frame, friction is therefore
skipped and `PM_AirMove` runs. This is what makes bunny-hopping work.

---

## 5. Parameters, timers, angles

### 5.1 `PM_CheckParameters`

```
spd = sqrt( side*side + fwd*fwd + up*up )   // sum in f32 in this order (side, fwd, up); sqrt; f32
if clientmaxspeed != 0: maxspeed = min(clientmaxspeed, maxspeed)
if spd != 0 && spd > maxspeed:
    ratio = maxspeed / spd                    (f64)
    fwd *= ratio; side *= ratio; up *= ratio  (each rounded to f32)
if (flags & (FL_FROZEN|FL_ONTRAIN)) || dead: fwd = side = up = 0
PM_DropPunchAngle(punchangle)                 // §5.2
if !dead:
    v = cmd.viewangles + punchangle           // per component
    angles.roll  = PM_CalcRoll(v, velocity, rollangle, rollspeed) * 4
    angles.pitch = v.pitch
    angles.yaw   = v.yaw
else:
    angles = oldangles
if dead: view_ofs.z = -8
if angles.yaw > 180: angles.yaw -= 360
```

`maxspeed` in the rest of pmove means this clamped value. The command's move
values (`cmd.forwardmove`, `cmd.sidemove`, `cmd.upmove`) are changed in place,
and later steps see the scaled values. Note that the forward/right vectors
include the punch angle.

`PM_CalcRoll(a, vel, rollangle, rollspeed)`: `right = angle_vectors(a).right`.
`side = dot(vel, right)` (f64), `sign = side < 0 ? -1 : 1`, `side = |side|`.
If `side < rollspeed`: `side = side * rollangle / rollspeed`, otherwise
`side = rollangle`. Return `side * sign` (f32). In CS (`rollangle = 0`,
`rollspeed = 0`) this always returns ±0.

**[ReGameDLL]**: if `dead` and `bInDuck`, the reference server also runs
`PM_UnDuck` and clears `bInDuck` here. Stock CS does not.

### 5.2 `PM_DropPunchAngle(p)`

```
len = normalize(p)                       // p becomes a unit vector (or stays 0)
len = len - (10.0 + len*0.5) * frametime (f64)
len = max(len, 0)
p = v_scale(p, len as f32)
```

### 5.3 `PM_ReduceTimers`

Each timer, only if it is `> 0`: subtract `cmd.msec`, then clamp at 0.
The timers are `flTimeStepSound` (int arithmetic), `flDuckTime`, `flSwimTime`
and `fuser2` **[CS: fuser2 is the jump stamina timer, in ms]**.

### 5.4 `angle_vectors(angles)`

```
for (s, c) of yaw, pitch, roll:
    a = (deg as f64 * (2*PI/360)) as f32       // angle rounded to f32
    s = sin(a), c = cos(a)                     // computed in f64, stored as f32 (sy, sp, sr, cp, cr)
                                               // cy kept in f64 per ReGameDLL (UNVERIFIED)
forward = ( cp*cy,                 cp*sy,                 -sp   )
right   = ( -sr*sp*cy + cr*sy,     -sr*sp*sy - cr*cy,     -sr*cp )
up      = (  cr*sp*cy + sr*sy,      cr*sp*sy - sr*cy,      cr*cp )
```

Order of operations for `right` as written in the source:
`(-1*sr*sp*cy) + (-1*cr*-sy)`, `(-1*sr*sp*sy) + (-1*cr*cy)`, `-1*sr*cp`.
For `up`: `(cr*sp*cy) + (-sr*-sy)`, `(cr*sp*sy) + (-sr*cy)`, `cr*cp`.
Signed zeros can come out of `-1*sr*...` when roll = ±0. They do not matter.
The `angle_vectors` in goldsrc-physics must use this formula. pmove uses it
for the movement vectors and for the ladder; the collision code uses it for
rotated BSP entities.

`pmove.forward/right/up` are changed in place later: Walk, Air and Noclip
movement zero their z and/or normalise them. `PM_WalkMove` even overwrites
`up` with an origin (§6.7). Code that runs after those steps sees the changed
vectors.

---

## 6. Ground and air movement

### 6.1 `PM_CheckVelocity`

For each axis i: if `velocity[i]` is NaN, set it to 0. If `origin[i]` is NaN,
set it to 0. Then if `velocity[i] > maxvelocity`, set it to `maxvelocity`;
else if `< -maxvelocity`, set it to `-maxvelocity`.

### 6.2 `PM_ClipVelocity(in, n, out, overbounce) -> blocked`

```
blocked = 0
if n.z > 0:  blocked |= 1     // floor
if n.z == 0: blocked |= 2     // wall/step
backoff = dot(in, n) * overbounce          (f64)
for i in 0..3:
    out[i] = in[i] - n[i]*backoff          // f32 result
    if out[i] > -0.1 && out[i] < 0.1: out[i] = 0     // compared in f64
return blocked
```

`in` and `out` may be the same vector. This is safe because `backoff` is
computed before any component is written.

### 6.3 `PM_CategorizePosition`

```
PM_CheckWater()                                   // §7.1
point = origin - (0,0,2)
if velocity.z > 180: onground = -1; return        // also skips the touch below
tr = player_trace(origin, point, usehull)
if tr.plane.normal.z < 0.7f: onground = -1        // a miss has normal (0,0,0), so in the air
else: onground = tr.ent
if onground != -1:
    waterjumptime = 0
    if waterlevel < 2 && !tr.startsolid && !tr.allsolid: origin = tr.endpos   // snap down
if tr.ent > 0: AddToTouched(tr, velocity)         // physent index > 0 = not the world
```

`AddToTouched(tr, vel)`: if no entry with the same `ent` exists yet, append
`tr` with `deltavelocity = vel` (at most 600 entries).

### 6.4 Gravity, applied in two halves

`ent_gravity = (gravity != 0) ? gravity : 1.0` (pmove's `gravity`; it is 0
on a ladder, which is then treated as 1, but the FLY branch never adds
gravity anyway).

**PM_AddCorrectGravity** (before the move): if `waterjumptime != 0`, return.
```
velocity.z -= ent_gravity * mv.gravity * 0.5f * frametime    // f32, left to right; (f64) per ReGameDLL
velocity.z += basevelocity.z * frametime
basevelocity.z = 0
PM_CheckVelocity()
```
**PM_FixupGravityVelocity** (after the move): if `waterjumptime != 0`,
return.
```
velocity.z -= mv.gravity * frametime * ent_gravity * 0.5     // note the different order; (f64)
PM_CheckVelocity()
```

The vertical base velocity is applied once, as an impulse in
`AddCorrectGravity`, and then zeroed. The horizontal base velocity is added
before the move and subtracted after it.

### 6.5 `PM_Accelerate(wishdir, wishspeed, accel)`

```
if dead || waterjumptime != 0: return
currentspeed = dot(velocity, wishdir)               (f64)
addspeed = wishspeed - currentspeed                 (f32)
if addspeed <= 0: return
accelspeed = accel * frametime * wishspeed * friction   (f64, left to right; friction = pmove.friction)
if accelspeed > addspeed: accelspeed = addspeed
velocity[i] += accelspeed * wishdir[i]   for i in 0..3
```

### 6.6 `PM_Friction` (ground only)

```
if waterjumptime != 0: return
speed = sqrt(vx*vx + vy*vy + vz*vz)       // f32 sum; sqrt; f32 (vz is 0 here)
if speed < 0.1f: return
drop = 0
if onground != -1:
    start.x = stop.x = origin.x + vx / speed * 16       // f32: divide, then *16
    start.y = stop.y = origin.y + vy / speed * 16
    start.z = origin.z + player_mins[usehull].z
    stop.z  = start.z - 34
    tr = player_trace(start, stop, usehull)             // a HULL trace with the current hull, not a point trace
    fr = (tr.fraction == 1.0) ? mv.friction * mv.edgefriction : mv.friction     (f64)
    fr *= pmove.friction
    control = (speed < mv.stopspeed) ? mv.stopspeed : speed
    drop += fr * (control * frametime)                   (f64)
newspeed = max(speed - drop, 0)                          (f64)
newspeed /= speed
velocity = (vx*newspeed, vy*newspeed, vz*newspeed)       // each rounded to f32
```

Edge friction (×2) applies when the hull dropped 34 units below the feet,
16 units ahead in the direction of motion, hits nothing.

### 6.7 `PM_WalkMove`

```
if fuser2 > 0:                                             // [CS] jump stamina slowdown
    ratio = (100 - fuser2*0.001*19) * 0.01                 (f64; evaluate fuser2*0.001 first, then *19)
    velocity.x *= ratio; velocity.y *= ratio
fmove = cmd.forwardmove; smove = cmd.sidemove; maxs = maxspeed
forward.z = 0; right.z = 0; normalize(forward); normalize(right)     // pmove vectors changed in place
wishvel.x = forward.x*fmove + right.x*smove
wishvel.y = forward.y*fmove + right.y*smove
wishvel.z = 0
wishdir = wishvel; wishspeed = normalize(wishdir)          (wishspeed f64 per ReGameDLL)
if wishspeed > maxs: wishvel *= maxs/wishspeed; wishspeed = maxs
velocity.z = 0
PM_Accelerate(wishdir, wishspeed, mv.accelerate)
velocity.z = 0
velocity += basevelocity
spd = length(velocity)                                     (f64)
if spd < 1.0:
    velocity = 0; return          // the caller then subtracts basevelocity: velocity = -basevelocity. Replicate this.
oldonground = onground
dest = (origin.x + velocity.x*frametime, origin.y + velocity.y*frametime, origin.z)
tr = player_trace(origin, dest)
if tr.fraction == 1.0: origin = tr.endpos; return
if oldonground == -1 && waterlevel == 0: return
if waterjumptime != 0: return

// step-up attempt
original = origin; originalvel = velocity
PM_FlyMove()                          // slide on the ground
down = origin; downvel = velocity
origin = original; velocity = originalvel
dest = origin; dest.z += mv.stepsize
tr = player_trace(origin, dest)
if !tr.startsolid && !tr.allsolid: origin = tr.endpos
PM_FlyMove()                          // slide from the raised position
dest = origin; dest.z -= mv.stepsize
tr = player_trace(origin, dest)
if tr.plane.normal.z < 0.7f: goto usedown          // includes a miss (normal = 0)
if !tr.startsolid && !tr.allsolid: origin = tr.endpos
up = origin                                         // writes into pmove.up (quirk; harmless)
downdist = (down.x-original.x)*(down.x-original.x) + (down.y-original.y)*(down.y-original.y)
updist   = (up.x-original.x)*(up.x-original.x)     + (up.y-original.y)*(up.y-original.y)
if downdist > updist:
usedown:
    origin = down; velocity = downvel
else:
    velocity.z = downvel.z
```

With `fuser2 = 1315.79` (right after a jump) the ratio is 0.75. It rises
linearly to 1 as `fuser2` runs down to 0. **[ReGameDLL]**: with the cvar
`mp_stamina_restore_rate > 0` the ratio is raised to a power that depends on
the frame time, and `IN_RUN` with `fuser3` gives extra speed. Both are off by
default. Do not implement them.

### 6.8 `PM_AirMove` and `PM_AirAccelerate`

```
fmove, smove from cmd; forward.z = right.z = 0; normalize both
wishvel = (forward.x*fmove + right.x*smove, forward.y*fmove + right.y*smove, 0)
wishdir = wishvel; wishspeed = normalize(wishdir)              (f32)
if wishspeed > maxspeed: wishvel *= maxspeed/wishspeed; wishspeed = maxspeed
PM_AirAccelerate(wishdir, wishspeed, mv.airaccelerate)
velocity += basevelocity
PM_FlyMove()
```

`PM_AirAccelerate(wishdir, wishspeed, accel)`:
```
if dead || waterjumptime != 0: return
wishspd = min(wishspeed, 30)
currentspeed = dot(velocity, wishdir)            (f64)
addspeed = wishspd - currentspeed                (f32)
if addspeed <= 0: return
accelspeed = accel * wishspeed * frametime * friction    // UNcapped wishspeed; this order; (f64)
if accelspeed > addspeed: accelspeed = addspeed
velocity[i] += accelspeed * wishdir[i]   for i in 0..3
```

### 6.9 `PM_FlyMove` (slide move), stock algorithm

```
blocked = 0; numplanes = 0
original_velocity = primal_velocity = velocity
allFraction = 0
time_left = frametime
for bump in 0..4:
    if velocity == (0,0,0) exactly: break
    end[i] = origin[i] + (time_left * velocity[i])         // product first (f64 per ReGameDLL), then add
    tr = player_trace(origin, end)
    allFraction += tr.fraction
    if tr.allsolid: velocity = 0; return 4                 // returns at once; skips the allFraction check
    if tr.fraction > 0:
        origin = tr.endpos; original_velocity = velocity; numplanes = 0
    if tr.fraction == 1: break
    AddToTouched(tr, velocity)
    if tr.plane.normal.z > 0.7f: blocked |= 1
    if tr.plane.normal.z == 0:   blocked |= 2
    time_left -= time_left * tr.fraction
    if numplanes >= 5: velocity = 0; break
    planes[numplanes++] = tr.plane.normal

    if numplanes == 1 && movetype == WALK && (onground == -1 || friction != 1):
        // a single plane while in the air (or with non-default friction): reflect
        if planes[0].z > 0.7f:
            new_velocity = ClipVelocity(original_velocity, planes[0], 1)
            original_velocity = new_velocity
        else:
            new_velocity = ClipVelocity(original_velocity, planes[0], 1 + mv.bounce*(1 - friction))
        velocity = original_velocity = new_velocity
    else:
        for i in 0..numplanes:
            velocity = ClipVelocity(original_velocity, planes[i], 1)
            ok = for every j != i: dot(velocity, planes[j]) >= 0
            if ok: break
        if no i was ok:                                     // i == numplanes
            if numplanes != 2: velocity = 0; break          // leaves the bump loop
            dir = cross(planes[0], planes[1])               // NOT normalised (stock)
            d = dot(dir, velocity)
            velocity = dir * d
        if dot(velocity, primal_velocity) <= 0: velocity = 0; break
if allFraction == 0: velocity = 0
return blocked
```

Details that matter:
- `numplanes` resets to 0 whenever a trace makes any progress
  (`fraction > 0`). Planes only build up across bumps that made no progress.
- The single-plane branch runs on the first plane of each set (including the
  first hit after progress). With `friction == 1` and in the air, the
  overbounce is exactly 1.
- On the ground (`onground != -1` and `friction == 1`) the general crease
  branch is used even with one plane.
- The dot product with `primal_velocity` (stops the move from turning back
  against the original velocity) is checked only in the general branch.

**[ReGameDLL]**: `mp_flymove_method 1` selects a different slide move
(Quake 3 style, normalised crease). The default is 0. Do not implement it.

---

## 7. Water

### 7.1 `PM_CheckWater` -> bool (`waterlevel > 1`)

```
waterlevel = 0; watertype = EMPTY
p.x = origin.x + (mins.x + maxs.x) * 0.5f     // of player_mins/maxs[usehull]
p.y = origin.y + (mins.y + maxs.y) * 0.5f
p.z = origin.z + mins.z + 1
(cont, truecont) = point_contents(p)
iswater(c) := c <= WATER(-3) && c > TRANSLUCENT(-15)       // water, slime, lava (and currents)
if iswater(cont):
    watertype = cont; waterlevel = 1
    heightover2 = (mins.z + maxs.z) * 0.5   (f64)          // 0 for the symmetric hulls
    p.z = origin.z + heightover2
    if iswater(point_contents(p).0):
        waterlevel = 2
        p.z = origin.z + view_ofs.z
        if iswater(point_contents(p).0): waterlevel = 3
    if truecont <= CURRENT_0 && truecont >= CURRENT_DOWN:        // from the FEET point only
        dir = table[CURRENT_0 - truecont]   // 0:(1,0,0) 1:(0,1,0) 2:(-1,0,0) 3:(0,-1,0) 4:(0,0,1) 5:(0,0,-1)
        basevelocity = v_ma(basevelocity, (50.0 * waterlevel) as f32, dir)
return waterlevel > 1
```

`point_contents` returns `(contents, truecontents)`. For the world point hull,
currents come back as WATER with the raw value in truecontents, and SOLID
comes back as it is. Otherwise, the first non-solid brush entity (with a
model) whose point hull contains the point returns its `skin` (that entity's
contents; a ladder gives -16, which `iswater` rejects).

**[ReGameDLL]**: the reference server returns early with waterlevel 0 for
dead players. Stock CS does not.

### 7.2 `PM_WaterMove`

```
wishvel[i] = forward[i]*cmd.forwardmove + cmd.sidemove*right[i]    for i in 0..3 (full 3D vectors)
if fwd == 0 && side == 0 && up == 0: wishvel.z -= 60     // sink
else: wishvel.z += cmd.upmove
wishdir = wishvel; wishspeed = normalize(wishdir)        (f64)
if wishspeed > maxspeed: wishvel *= maxspeed/wishspeed; wishspeed = maxspeed
wishspeed *= 0.8                                         (f64)
velocity += basevelocity
tmp = velocity; speed = normalize(tmp)                   (f64)
if speed != 0:
    newspeed = speed - mv.friction * friction * frametime * speed    // movevars.FRICTION, not waterfriction
    newspeed = max(newspeed, 0)                          (f32)
    velocity *= newspeed / speed
else: newspeed = 0
if (wishspeed as f32) < 0.1f: return                     // returns WITHOUT moving the origin
addspeed = (wishspeed as f32) - newspeed
if addspeed > 0:
    normalize(wishvel)
    accelspeed = mv.accelerate * friction * frametime * (wishspeed as f32)   // movevars.ACCELERATE
    if accelspeed > addspeed: accelspeed = addspeed
    velocity[i] += accelspeed * wishvel[i]
dest = v_ma(origin, frametime, velocity)
start = dest; start.z += mv.stepsize + 1
tr = player_trace(start, dest)
if !tr.startsolid && !tr.allsolid: origin = tr.endpos; return    // "step" result, taken whenever start is clear
PM_FlyMove()
```

`sv_wateraccelerate` and `sv_waterfriction` are **not** used.

### 7.3 `PM_CheckWaterJump` (only when waterlevel == 2)

```
if waterjumptime != 0: return
if velocity.z < -180: return
flatvel = (vx, vy, 0); curspeed = normalize(flatvel)
flatfwd = (forward.x, forward.y, 0); normalize(flatfwd)
if curspeed != 0 && dot(flatvel, flatfwd) < 0: return
start = origin + (0,0,8); end = v_ma(start, 24, flatfwd)
save = usehull; usehull = 2 (point)
tr = player_trace(start, end)
if tr.fraction < 1 && |tr.plane.normal.z| < 0.1f:
    start.z += player_maxs[save].z - 8
    end = v_ma(start, 24, flatfwd)
    movedir = v_ma((0,0,0), -50, tr.plane.normal)
    tr = player_trace(start, end)
    if tr.fraction == 1:
        waterjumptime = 2000; velocity.z = 225
        oldbuttons |= IN_JUMP; flags |= FL_WATERJUMP
usehull = save
```

### 7.4 `PM_WaterJump` (runs while waterjumptime != 0)

```
if waterjumptime > 10000: waterjumptime = 10000
if waterjumptime == 0: return
waterjumptime -= cmd.msec
if waterjumptime < 0 || waterlevel == 0: waterjumptime = 0; flags &= ~FL_WATERJUMP
velocity.x = movedir.x; velocity.y = movedir.y
```

While `waterjumptime != 0`, Accelerate, Friction and both gravity halves
do nothing, and CategorizePosition (when on ground) resets the timer to 0.

---

## 8. Duck and jump

### 8.1 `PM_Duck`

```
changed = oldbuttons ^ cmd.buttons
pressed = changed & cmd.buttons
oldbuttons.IN_DUCK = cmd.buttons.IN_DUCK          // pmove copy only (overwritten in §3.2)
if dead || (!(buttons & IN_DUCK) && !bInDuck && !(flags & FL_DUCKING)): return
fwd *= 0.333; side *= 0.333; up *= 0.333          // cmd values, (f64) multiply, f32 store
if buttons & IN_DUCK:
    if (pressed & IN_DUCK) && !(flags & FL_DUCKING):
        flDuckTime = 1000; bInDuck = true
    if bInDuck:
        if (flDuckTime/1000.0 <= 1.0 - 0.4) || onground == -1:      // (f64); i.e. after 400 ms, or at once in the air
            usehull = 1; view_ofs.z = 12; flags |= FL_DUCKING; bInDuck = false
            if onground != -1:
                origin.z -= 18                                       // [CS] hard-coded 18
                PM_FixPlayerCrouchStuck(+1)
                PM_CategorizePosition()
        else:
            t = 1.0 - flDuckTime/1000.0                  (f64)
            frac = (t >= 0) ? SplineFraction(t as f32, 2.5) : 17    // 1/TIME_TO_DUCK = 2.5
            view_ofs.z = (12 - 18)*frac + 17*(1 - frac)
else:
    PM_UnDuck()
```

`SplineFraction(v, scale)`: `v = scale*v` (f32), `v2 = v*v` (f64 per
ReGameDLL), return `3*v2 - 2*v2*v` (as f32).

Notes:
- The slowdown to 0.333 applies while duck is held, while ducking is in
  progress, and while fully ducked (until the unduck succeeds).
- During the transition the hull stays 0 and the origin does not move. Only
  the view goes down. When ducking finishes on the ground, the origin drops
  18 and the view is 12, so the eye height stays continuous at
  `origin - 6`.
- Ducking in the air (`onground == -1`) finishes at once without moving the
  origin, so the feet rise 18 units.
- `flDuckTime` counts down in ReduceTimers (from 1000 to 600 = 400 ms).

`PM_FixPlayerCrouchStuck(dir)`: if `test_player_position(origin) == none`,
return. Save origin. Repeat 36 times: `origin.z += dir`; if the position is
free, return. If it never becomes free, restore the saved origin.

### 8.2 `PM_UnDuck` (stock CS)

```
new = origin
if onground != -1: new.z += 18
tr = player_trace(new, new, current usehull)         // first test with the CURRENT hull
if !tr.startsolid:
    usehull = 0
    tr = player_trace(new, new, hull 0)
    if tr.startsolid: usehull = 1; return            // stay ducked
    flags &= ~FL_DUCKING; bInDuck = false; view_ofs.z = 17; flDuckTime = 0
    flTimeStepSound = max(flTimeStepSound - 100, 0)
    origin = new
    PM_CategorizePosition()
```

Quirk (the "duck-tap"): `PM_UnDuck` is also called when duck is released
during the transition (`bInDuck` set, `FL_DUCKING` not set, hull still 0). On
the ground, the standing hull is then moved up by 18 units and the player
falls back down. Stock CS behaves like this, so replicate it.
**[ReGameDLL]** `mp_unduck_method 1` removes it; the default is 0.

### 8.3 `PM_Jump` **[CS]**

```
if dead: oldbuttons |= IN_JUMP; return
if waterjumptime != 0:
    waterjumptime -= cmd.msec; if < 0: waterjumptime = 0
    return
if waterlevel >= 2:
    onground = -1
    velocity.z = (watertype == WATER) ? 100 : (watertype == SLIME) ? 80 : 50
    if flSwimTime <= 0: flSwimTime = 1000 (+ a random wade sound)
    return
if onground == -1: oldbuttons |= IN_JUMP; return
if oldbuttons & IN_JUMP: return                    // no pogo: jump must be released for one command
if bInDuck && (flags & FL_DUCKING): return         // [CS]; normally never true (UNVERIFIED that HL lacks it)
(texture lookup for the sound)
onground = -1
PM_PreventMegaBunnyJumping()                       // §8.4
if length(velocity) >= 150: step sound (toggles iStepLeft, §10.5)
velocity.z = 268.32815729997475 as f32             // the same when ducked; CS has no long jump
if fuser2 > 0:
    velocity.z *= (100.0 - fuser2*0.001*19.0) * 0.01     (f64)
fuser2 = 1315.789429
PM_FixupGravityVelocity()                          // the jump frame also loses half a frame of gravity here
oldbuttons |= IN_JUMP
```

On the server, `oldbuttons` before the command is simply the previous
command's buttons (§3.2). With autobunnyhop off, holding jump cannot
re-jump. **[ReGameDLL]** `sv_autobunnyhopping` and `sv_enablebunnyhopping`
(default 0), `mp_jump_height` (default 45), `slj` long jump: do not
implement them.

### 8.4 `PM_PreventMegaBunnyJumping` **[CS values]**

```
maxscaled = 1.2f * maxspeed                 (f32)
if maxscaled <= 0: return
spd = length(velocity)                       // 3D, including the current z (f64)
if spd <= maxscaled: return
fraction = (maxscaled / spd) * 0.8           (stored f32)
velocity = v_scale(velocity, fraction)       // all three components
```

So a jump taken above 1.2 × maxspeed brings the speed down to
0.96 × maxspeed (1.2 × 0.8).

---

## 9. Stuck handling: `PM_CheckStuck` -> bool (true = skip this move)

Per-player persistent state, kept separately for server and client:
`stuck_index[player]` (int) and `stuck_check_time[player]` (f32, wall
clock).

The stuck table has 54 entries (the last one is (0,0,0)), filled in this
order:
1. z = -0.125, 0, 0.125 (x = y = 0)
2. y = -0.125, 0, 0.125
3. x = -0.125, 0, 0.125
4. x in {-0.125, 0.125}, y in {-0.125, 0.125}, z in {-0.125, 0.125}
   (x outermost, then y, then z): 8 entries
5. z = 0, 1, 6
6. y = -2, 0, 2
7. x = -2, 0, 2
8. z in {0, 1, 6} (outer), x in {-2, 0, 2}, y in {-2, 0, 2} (inner): 27 entries
9. one unused (0,0,0) entry, so 53 used and 54 in the table. The
   "next offset" helper returns `table[idx % 54]` and post-increments
   `stuck_index`.

```
(hit, tr) = test_player_position(origin)
if hit == none: stuck_index = 0; return false
base = origin
if !server:                                  // client only: try every offset at once
    if hit == world || physents[hit].model is a BSP model:
        stuck_index = 0
        repeat 54 times: off = next(); if free(base+off): stuck_index = 0; origin = base+off; return false
now = Sys_FloatTime()  (wall clock, seconds)
if stuck_check_time >= now - 0.05: return true           // too soon: skip the WHOLE move
stuck_check_time = now
StuckTouch(hit, tr)           // server: add tr to the touch list
i = index of off = next()
if free(base + off):
    stuck_index = 0
    if i >= 27: origin = base + off          // only the "big" offsets are applied!
    return false                             // small offsets: the move continues from the stuck origin
if (buttons & (IN_JUMP|IN_DUCK|IN_ATTACK)) && physents[last hit].player != 0:   // stuck in another player
    for z in 0, 18, 36, 54, 72:
      for x in -8, 0, 8:
        for y in -8, 0, 8:
          if free(base + (x,y,z)): origin = base + (x,y,z); return false
return true
```

Notes: there is nothing random here. The sequence is fixed (the original
function name says "random", but it is not). It depends on the persistent
index and on the wall clock (the 50 ms rate limit), so it is not
deterministic with respect to the command stream. In the player-on-player
case, "last hit" is the entity returned by the failed test of `base + off`.
`free(p)` means `test_player_position(p) == none` with the current hull.

When `PM_CheckStuck` returns true, nothing else in PM_PlayerMove runs
(no categorize, no gravity, no timers apart from the ones already reduced).

---

## 10. Other movement modes and side effects

### 10.1 Ladders

`PM_Ladder()`: for each moveent with a BSP model whose `skin == LADDER (-16)`:
take that model's hull for the **current usehull**, compute
`p = origin - offset` (offset = `hull.clip_mins - player_mins[usehull] +
ent.origin`), and if the hull's point contents at `p` is not EMPTY, return
this ladder. Otherwise return none. The ladder test runs before PM_Duck,
with the hull as it was at the start of the frame.

`PM_LadderMove(ladder)`:
```
if movetype == NOCLIP: return
center = (model.mins + model.maxs) * 0.5          // model bounds (world-space for brush entities)
movetype = FLY
onFloor = point_contents(origin + (0,0, player_mins[usehull].z - 1)).0 == SOLID
gravity = 0                                        // pmove only
tr = trace_model(ladder, origin, center)           // point hull of the ladder model only
if tr.fraction != 1:
    spd = min(200, maxspeed)
    (vpn, vright) = angle_vectors(angles)          // full 3D: includes pitch
    if flags & FL_DUCKING: spd *= 0.333
    f = 0, r = 0
    if buttons & IN_BACK: f -= spd
    if buttons & IN_FORWARD: f += spd              // BUTTONS, not forwardmove
    if buttons & IN_MOVELEFT: r -= spd
    if buttons & IN_MOVERIGHT: r += spd
    if buttons & IN_JUMP:
        movetype = WALK; velocity = tr.normal * 270
    else if f != 0 || r != 0:
        vel = v_ma(v_scale(vpn, f), r, vright)
        perp = normalize(cross((0,0,1), N))        // N = tr.plane.normal
        n = dot(vel, N)
        lateral = vel - N*n
        velocity = v_ma(lateral, -n, cross(N, perp))
        if onFloor && n > 0: velocity = v_ma(velocity, 200, N)
    else:
        velocity = 0
```

`trace_model` is not among the goldsrc-physics primitives yet. It is a trace
through `hulls[0]` of a single BSP model, starting from
`trace = {fraction: 1, allsolid: true, endpos: end}` (**UNVERIFIED** that the
engine sets this start state: the ReHLDS copy shows no initialisation).
`ent = 0`.

After that the FLY branch (§4.1) runs: CheckWater, jump handling (no
`PM_Jump` while on a ladder), `velocity += basevelocity`, FlyMove,
`velocity -= basevelocity`. There is no gravity and no friction. Next frame,
if the player is no longer on a ladder, `movetype` goes back to WALK.

### 10.2 `PM_Physics_Toss` (dead players in CS get MOVETYPE_TOSS)

```
PM_CheckWater()
if velocity.z > 0: onground = -1
if onground != -1 && basevelocity == 0 && velocity == 0: return
PM_CheckVelocity()
if movetype not in {FLY, BOUNCEMISSILE, FLYMISSILE}: PM_AddGravity()
       // full gravity: vz -= ent_gravity*mv.gravity*frametime; vz += basevel.z*frametime; basevel.z = 0; CheckVelocity
velocity += basevelocity; PM_CheckVelocity()
move = velocity * frametime; velocity -= basevelocity
tr = PushEntity(move)       // trace origin -> origin+move; origin = tr.endpos; touch if fraction < 1 && !allsolid
PM_CheckVelocity()
if tr.allsolid: onground = tr.ent; velocity = 0; return
if tr.fraction == 1: PM_CheckWater(); return
backoff = (movetype == BOUNCE) ? 2 - friction : (BOUNCEMISSILE ? 2 : 1)
velocity = ClipVelocity(velocity, tr.normal, backoff)
if tr.normal.z > 0.7f:
    if velocity.z < mv.gravity * frametime: onground = tr.ent; velocity.z = 0
    if dot(velocity, velocity) < 900 || movetype not in {BOUNCE, BOUNCEMISSILE}:
        onground = tr.ent; velocity = 0
    else:
        tr = PushEntity(velocity * ((1 - tr.fraction) * frametime * 0.9f))
PM_CheckWater()
```

The dead-player checks in PM_CheckParameters still apply first: no input,
`angles = oldangles`, `view_ofs.z = -8`.

### 10.3 `PM_SpectatorMove`

Only when `iuser1 == OBS_ROAMING (3)`:
```
speed = length(velocity)
if speed >= 1:
    control = max(speed, mv.stopspeed)  (as in Friction)
    drop = mv.friction*1.5 * (control*frametime)
    velocity *= max(speed - drop, 0) / speed
else: velocity = 0
normalize(forward); normalize(right)          // NOT flattened
wishvel = forward*fmove + right*smove; wishvel.z += upmove
wishspeed = normalize(wishdir = wishvel); clamp to mv.spectatormaxspeed
addspeed = wishspeed - dot(velocity, wishdir)
if addspeed <= 0: return                      // the origin does NOT move
accelspeed = min(mv.accelerate*frametime*wishspeed, addspeed)
velocity += accelspeed*wishdir
origin = v_ma(origin, frametime, velocity)    // no collision
```
In the other observer modes: if `iuser2 > 0` and a physent with
`info == iuser2` exists, copy its origin and angles, and set velocity to 0.
Then `PM_CategorizePosition`. (CS game code positions observers itself
anyway.)

### 10.4 `PM_NoClip`

`normalize(forward)`, `normalize(right)` (full 3D).
`wishvel = forward*fmove + right*smove`, then `wishvel.z += upmove`.
`origin = v_ma(origin, frametime, wishvel)`. `velocity = 0`.

### 10.5 `PM_UpdateStepSound`: the parts that change state **[CS]**

```
if flTimeStepSound > 0: return
if flags & FL_FROZEN: return
speed = length(velocity)                    // 3D
if speed <= 150: flTimeStepSound = 400; return
ladder = (movetype == FLY)                   // last frame's movetype (runs before LadderMove)
if ladder || onground != -1:
    if ladder: t = 350
    else if point_contents(origin - (0,0,0.3*height)) == WATER: t = 600       // knee; height = maxs.z - mins.z of usehull
    else if point_contents(origin - (0,0,0.5*height)) == WATER: t = 300       // feet
    else: t = 300                            // every texture type
    if (flags & FL_DUCKING) || ladder: t += 100
    flTimeStepSound = t
    PlayStepSound()                          // iStepLeft = !iStepLeft (always); sound only if runfuncs
```

Half-Life uses different speed thresholds here. The CS rule is simply
"> 150 units/s, every 300 ms" (400 ms when ducked or on a ladder).
`flTimeStepSound` is networked, so the values must match.
`PM_PlayStepSound` toggles `iStepLeft` **before** the runfuncs check, and
draws `RandomLong(0,1)` from the engine RNG only when runfuncs is set. The
RNG does not affect movement. `PM_CheckFalling` and `PM_Jump` also call
`PlayStepSound`, so they toggle `iStepLeft` too.

### 10.6 `PM_CheckFalling`

```
if onground != -1 && !dead && flFallVelocity >= 250:
    fvol = 0.5
    if waterlevel <= 0:
        if flFallVelocity > 580: fvol = 1.0
        else if flFallVelocity > 290: fvol = 0.85
        else if flFallVelocity < 350: fvol = 0          // so 250..290 on land gives no sound
    if fvol > 0:
        PlayStepSound()                                  // toggles iStepLeft
        flTimeStepSound = 300
        punchangle.z = flFallVelocity * 0.013            (f64 -> f32)
        if punchangle.x > 8: punchangle.x = 8
if onground != -1: flFallVelocity = 0
```

Fall damage itself is game code (PostThink), computed from `flFallVelocity`.

### 10.7 Sounds and events

`PM_PlayWaterSounds` and the wade, step and fall sounds go through
`PM_PlaySound`. On the server this is a sound sent to the other clients (the
predicting client plays its own). They have no effect on movement state
except the `iStepLeft` and `flSwimTime` updates described above. Texture
lookups (`PM_TraceTexture` straight down 64 units) only choose sounds.

---

## 11. Collision queries made by pmove

All of them use the pmove physent list and `pmove.usehull`, unless noted.

| Query | goldsrc-physics primitive | Used by |
|---|---|---|
| hull trace start→end, flags `PM_NORMAL`, no ignore | `player_trace` | CategorizePosition (2 down), Friction (edge probe), WalkMove (3 traces + step), FlyMove, WaterMove, UnDuck (zero-length start==end, hull 1 then 0), CheckWaterJump (**usehull 2**), PushEntity (toss) |
| "is this position solid?" → first blocking physent or none | `test_player_position` | CheckStuck, FixPlayerCrouchStuck |
| point contents (+ true contents) | `point_contents` | CheckWater (3 points), LadderMove (floor test), UpdateStepSound (knee/feet) |
| hull point contents of one BSP model (ladder) with the hull of the current usehull | `PlayerHull::bsp_hull` + hull `point_contents` | PM_Ladder |
| point-hull trace against one model | (trace_model, to add) | LadderMove |
| model bounds / model type | map data | LadderMove, PM_Ladder |
| texture under the player | (sound only) | step sounds |
| angle vectors | `angle_vectors` | §5.4, ladder |

Trace result fields that pmove reads: `allsolid`, `startsolid`, `fraction`,
`endpos`, `plane.normal`, `ent`. For a miss: `fraction == 1`,
`endpos == end`, `normal == (0,0,0)`, `ent == none`. pmove depends on the
zero normal (CategorizePosition, the WalkMove step-down). A start in solid
gives `fraction = 0`. When several physents are hit, the trace keeps the
**smallest** fraction (the first one wins a tie).

Engine quirk: the stock `test_player_position` also returns a trace from
`pmove.origin` to itself (not from the position being tested). It is used
only for the StuckTouch touch entry.

---

## 12. Server-side state per player (summary)

Kept in the player entity between commands: `origin`, `velocity`,
`basevelocity`, `movedir`, `v_angle`, `punchangle`, `view_ofs`, `flags`,
`movetype`, `gravity`, `friction`, `flDuckTime` (int), `bInDuck`,
`flTimeStepSound` (int), `flSwimTime` (int), `flFallVelocity`, `iStepLeft`,
`oldbuttons`, `teleport_time` (= waterjumptime), `waterlevel`, `watertype`,
`fuser2` (f32), `iuser1..4` and the rest of `fuser*`/`vuser*`, `maxspeed`,
`health`/`deadflag`, `groundentity`, `mins/maxs`.

Plus pmove-private state: the stuck index and stuck time (§9), and this
player's last `onground` (§3.1).

---

## 13. Summary of CS-versus-HL differences

**[CS]**: eye height 17 (HL 28); the jump stamina timer `fuser2` (jump speed
×(1 − 0.00019·fuser2), walk speed ×ratio, reset to 1315.79 ms); no long jump;
the same jump speed when ducked; bunny-hop cap 1.2× with crop 0.8 (HL 1.7×
and 0.65); the simplified step-sound timing (>150 units/s, 300/400 ms);
`movevars` accelerate 5, friction 4, stopspeed 75 forced by the game; the
hard-coded 18 for the duck shift (HL computes it from the hulls, same value);
the `bInDuck && FL_DUCKING` jump block; `PM_ShouldDoSpectMode` (`iuser3`
test) for observers; the `dead` early return in `PM_Duck`. Which of the
smaller items are also in HL's SDK code was not checked line by line:
**UNVERIFIED**.

**[ReGameDLL]** (on the local reference server, not in stock CS): dead
players skip CheckWater; a dead player in the middle of a duck is unducked in
CheckParameters; a set of cvars/API values that are all off or neutral by
default (`mp_unduck_method`, `mp_flymove_method`,
`mp_stamina_restore_rate`, `mp_jump_height`, `sv_autobunnyhopping`,
`sv_enablebunnyhopping`, `freezetime_duck/jump`, per-player duck, jump and
long-jump multipliers, `iuser3` PREVENT_DUCK/JUMP/CLIMB bits,
`cl_pmove_version` behaviour versions). Its release build uses f32 SSE
arithmetic, where the original binaries use x87.

---

## 14. Test vectors: recording reference traces

### 14.1 Full-precision traces from the reference server (preferred)

The local server (`~/cs16-dev/server`) runs ReHLDS + ReGameDLL + Metamod +
AMX Mod X with the **ReAPI** module (`reapi_amxx_i386.so`) and the compiler
`amxxpc` (in `addons/amxmodx/scripting`). ReAPI exposes the whole pmove
struct and the movement hooks, so a small AMXX plugin (a test tool, not part
of the Rust code) can record everything:

1. `RegisterHookChain(RG_PM_Move, "pre", 0)` and the same with `post = 1`.
   In **pre**, read every input field with `get_pmove(pm_*)`: origin,
   velocity, basevelocity, movedir, angles, oldangles, view_ofs, punchangle,
   flDuckTime, bInDuck, flTimeStepSound, iStepLeft, flFallVelocity,
   flSwimTime, flags, usehull, gravity, friction, oldbuttons, waterjumptime,
   dead, deadflag, movetype, maxspeed, clientmaxspeed, iuser1-4, fuser1-4,
   frametime, numphysent, player_index. Read the command with
   `get_ucmd(get_pmove(pm_cmd), ucmd_*)` (msec, viewangles, forward/side/up
   move, buttons) and the movevars with `get_movevar(mv_*)`. In **post**,
   read the same fields plus onground, waterlevel, watertype, numtouch.
2. Write the raw 32-bit cells with `fwrite(file, value, BLOCK_INT)`. The
   bit patterns stay exact (Pawn floats are f32 cells). Use one fixed record
   layout per hook, and write a header with the map name.
3. To locate a divergence, also hook `RG_PM_Jump`, `RG_PM_Duck`,
   `RG_PM_UnDuck`, `RG_PM_AirMove`, `RG_PM_LadderMove`, `RG_PM_WaterJump`
   and `RG_PM_CheckWaterJump`. Record their pre/post origin and velocity as
   sub-step checkpoints.
4. For each record, also log the other players' origin/mins/maxs/solid, so
   that the harness can rebuild their physents. With no other players
   nearby, the physents are the world plus static brush entities, which the
   harness builds from the BSP. Use `numphysent` as a cross-check.

Running it (only when needed; it is harmless on a separate port):
`./hlds_run -game cstrike -port 27115 +maxplayers 8 +sv_lan 1 +map de_dust2`,
with the plugin added to `plugins.ini` (remove it afterwards). Disable
`resemiclip` in `metamod/plugins.ini` for the run. **CS bots**
(`bot_quota N`) are an easy way to get input without a human: bot movement
goes through the same `SV_RunCmd` → `PM_Move` path, with varied running,
jumping, ducking and player collisions. For coverage beyond dust2 (it has
no ladders and no water): use `de_nuke`/`de_inferno`/`cs_italy` for
ladders, and `de_aztec` for water and the water jump. Run `quit` and confirm
the process exited.

Harness (Rust test): load the BSP, build the physents, set the pmove input
from each **pre** record, run one `PM_Move`, compare each output field with
its **post** record. Report exact-bit matches, the maximum ulp difference
and the first field/step that diverges. Expect small ulp differences: the
reference build uses ReGameDLL f32-SSE arithmetic, and the stuck logic
depends on the wall clock. Logic divergences (different `onground`,
`flags`, `usehull`, timers, or origin differences larger than about
1/1024) are bugs.

### 14.2 End-to-end against the real client

- Connect NextClient to our server and move around. Then compare the
  client-reported prediction error. The GoldSrc cvar `cl_showerror 1` is
  believed to print the prediction errors (**UNVERIFIED** for this client
  build).
- Or record a client demo (`record name`) on the reference server and on
  ours with the same inputs. The demo contains the usercmds and the
  clientdata deltas (origin at 1/1024, velocity at 1/8). Parse both and
  compare them frame by frame.

---

## 15. UNVERIFIED points (collected)

1. The FPU precision the client uses during prediction (x87, effect of the
   control word), so whether f64 intermediates or plain f32 give closer
   results. Measure it (§1).
2. The details of how the client fills its pmove from clientdata and entity
   state, whether it predicts with the quantised command, and whether it
   splits commands over 50 ms like the server.
3. Normal threshold `0.7f` versus `0.7` (f64) (and `0.1f` in water jump).
4. `cy` and other `real_t` values kept in f64 in `angle_vectors` and the
   formulas tagged (f64): this follows ReGameDLL's test build, not the
   original client.
5. The starting state of the ladder `trace_model` result (fraction 1,
   allsolid, endpos = end).
6. That the client throws away small errors because it replays from the
   server state (expected from GoldSrc's design, not checked in client code).
7. Which smaller [CS] items differ from the HL SDK (§13).
8. That `cl_showerror` exists in the NextClient build.
