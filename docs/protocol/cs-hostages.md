# CS 1.6 hostages: what the server must do

This document covers the hostage scenario: the `hostage_entity` and how it
is spawned and networked, `+use` (follow / stop), the classic CS 1.6
following movement, damage and penalties, rescue zones, the hostage round-end
rules, the CT radar messages, and the round restart. It builds on
`cs-gamerules.md` (rounds, team money, win checks), `cs-weapons.md` (bullet
traces, hitgroups), `cs-grenades-c4.md` (radius damage, hints, SendAudio),
`cs-brushes.md` (player `+use`, trigger touches, keyvalue parsing) and
`pmove.md` (physents, hull traces).

Sources: facts were taken from ReGameDLL_CS (a reimplementation of the stock
`mp.dll`), ReHLDS (engine physics for MOVETYPE_STEP/TOSS, hull selection,
drop-to-floor, entity search) and Xash3D FWGS (client interpolation), plus
the entity lumps of the stock maps and the stock `hostage.mdl` /
`scientist.mdl` files (parsed with scripts). Nothing here is copied code.
Where ReGameDLL differs from the stock DLL (`REGAMEDLL_FIXES` /
`REGAMEDLL_ADD`), the **stock** behaviour is given and the difference is
noted. Points that were not confirmed are marked **UNVERIFIED**.

"now" is server game time. "full think" is the hostage's 10 Hz logic step
(§4.1). Distances are in units. "Feet" of an entity means
`origin.z + mins.z`.

**Classic vs. improv.** The game DLL contains two hostage AIs. The CZ
"improv" AI (`hostage_improv.cpp`, chatter, retreat, crouching, nav mesh)
runs only when the cvar `hostage_ai_enable` is non-zero **and** a navigation
mesh is loaded. Stock CS 1.6 servers run the **classic** AI, and that is the
only one specified here. (ReGameDLL registers `hostage_ai_enable` with
default 0. **UNVERIFIED** whether the stock 1.6 DLL even exposes it; with
the default the result is the same.)

---

## 0. Constants used below

| Name | Value |
|---|---|
| MOVETYPE_NONE / MOVETYPE_STEP / MOVETYPE_TOSS | 0 / 4 / 6 |
| SOLID_NOT / SOLID_TRIGGER / SOLID_SLIDEBOX | 0 / 1 / 3 |
| FL_MONSTER / FL_ONGROUND | 0x20 / 0x200 |
| DEAD_NO / DEAD_DEAD / DEAD_RESPAWNABLE | 0 / 2 / 3 |
| DAMAGE_NO / DAMAGE_YES | 0 / 1 |
| EF_NODRAW | 0x80 |
| CHAN_ITEM / CHAN_VOICE | 3 / 2 |
| ATTN_NORM | 0.8 |
| Object caps | ONOFF_USE 0x20, MUST_SPAWN 0x4 |
| Hostage box (mins / maxs) | (−10, −10, 0) / (10, 10, 62), origin at the feet |
| Step size | `sv_stepsize` (18), re-read once per second |
| Path grid step | 26 |
| Rescue radius for point entities | 256 |
| `svc_temp_entity` / TE_BLOODSPRITE | 23 / 115 |
| BLOOD_COLOR_RED | 247 |

User message ids (our registration order, `signon.rs`): HudTextPro 74,
TextMsg 77, SendAudio 100, Money 102, StatusValue 105, StatusText 106,
StatusIcon 107, **HostagePos 123 (fixed 8 bytes)**, **HostageK 124 (fixed
1 byte)**, Scenario 134.

Activity ids used (from the HL SDK activity list): IDLE 1, WALK 3, RUN 4,
SMALL_FLINCH 26, DIESIMPLE 36, DIEBACKWARD 37, DIEFORWARD 38,
DIE_HEADSHOT 66.

---

## 1. Stock maps

Counts from the entity lumps of the stock maps in `cstrike/maps` (the lump
is plain text). No stock map uses `monster_scientist`; the class exists and
behaves exactly like `hostage_entity` (its classname is rewritten to
`hostage_entity` at spawn, so all counting below sees it). No other stock map
has any hostage or rescue entity.

| map | hostages | `func_hostage_rescue` | `info_hostage_rescue` | CT spawns (`info_player_start`) | rescue rule used | hostage model / skin / body keys |
|---|---|---|---|---|---|---|
| cs_747 | 5 | 3 | 0 | 13 | brush zones | `/models/hostage.mdl` (leading slash), skins 2, 1, 2, 1, 1 |
| cs_assault | 4 | 0 | 0 | 10 | **CT spawn fallback** | `models/hostage.mdl`, skins 0, 1, 1, 0; `angle 270` |
| cs_backalley | 4 | 2 | 0 | 10 | brush zones | 3 × `hostage.mdl` (skin 0/1), 1 × `scientist.mdl` |
| cs_estate | 3 | 1 | 0 | 10 | brush zones | `hostage.mdl`, skins 2, 1, 1 |
| cs_havana | 4 | 0 | 4 | 16 | point zones | `hostage.mdl`, no skin key |
| cs_italy | 4 | 0 | 1 | 10 | point zones | `scientist.mdl`, skins 2, 3, 1, (none) |
| cs_militia | 4 | 0 | 1 | 10 | point zones | `scientist.mdl`, `body 2`, `gravity 1` |
| cs_office | 4 | 2 | 0 | 10 | brush zones | `hostage.mdl`, skin 1 |
| cs_siege | 4 | 1 | 0 | 10 | brush zones | `hostage.mdl`, skin 1 |

Notes:

* The `model` key is set on every stock hostage. Without it the model is
  `models/scientist.mdl`. `scientist.mdl` is not in `cstrike/`; the game
  falls back to `valve/models/scientist.mdl` (with its texture file
  `scientistt.mdl`). The server must search `valve/` too when it loads the
  model for hitboxes.
* cs_747 writes `/models/hostage.mdl` with a leading slash. The stock
  server precaches and sets the string as written. **UNVERIFIED** how the
  client resolves it; stripping the leading slash before precaching is the
  safe choice (the precache string is what the client loads).
* `hostage.mdl` and `scientist.mdl` both have **2** skin families, yet
  several maps ask for skin 2 or 3. The value is sent as is. **UNVERIFIED**
  what the client draws for an out-of-range skin (probably skin 0).
* The engine's keyvalue parser sets the generic entity fields `model`,
  `skin`, `body`, `gravity`, `angles` (and turns `angle` into `angles`,
  `cs-brushes.md`) before the game sees them. Spawn then forces
  `gravity = 1` and `skin = max(skin, 0)`.

### 1.1 Rescue rule

At map start (and on every round-start map check) the game sets
"map has rescue zone" = at least one `func_hostage_rescue` exists. Then:

1. **Brush zones** (`func_hostage_rescue` exists): the zone is a trigger
   brush. A hostage that touches it gets its "rescue me" flag set (§6.1).
   `info_hostage_rescue` entities are ignored.
2. **Point zones** (no brush zone, at least one `info_hostage_rescue`):
   a following hostage whose origin is **closer than 256** (3D) to any
   `info_hostage_rescue` origin is rescued.
3. **CT spawn fallback** (neither exists, i.e. cs_assault): a following
   hostage closer than **256** to any `info_player_start` (CT spawn point)
   is rescued.

Rules 2 and 3 are checked by the hostage itself in each full think, only
while it is following someone (§6.1). Rule 3 gives players no rescue-zone
HUD icon (§6.5).

---

## 2. Spawn and networking

### 2.1 Spawn

For `hostage_entity` and `monster_scientist`:

1. Precache (§10). If the entity has no `model`, use
   `models/scientist.mdl`.
2. classname = `hostage_entity`.
3. `movetype = MOVETYPE_STEP`, `solid = SOLID_SLIDEBOX`,
   `takedamage = DAMAGE_YES`, `flags |= FL_MONSTER`, `deadflag = DEAD_NO`,
   `max_health = health = 100`, `gravity = 1`, `view_ofs = (0, 0, 12)`,
   `velocity = 0`. If `skin < 0`, `skin = 0`. (A monster-clip spawnflag
   adds FL_MONSTERCLIP; no stock hostage has spawnflags.)
4. Set the model (model index), then activity IDLE (§4.8).
5. Size: mins (−10, −10, 0), maxs (10, 10, 62).
6. Bone controller 0 = yaw 0 → byte **127** for both stock models (the
   controller range is −60..60 degrees, `int(255 × (0 + 60) / 120)`).
   Controllers 1..3 stay 0. The classic AI never changes them again.
7. **Drop to floor**: hull-trace from the origin straight down 256 units
   with the hostage box. If the start is all solid or nothing is hit, the
   origin stays. Otherwise origin = end position, FL_ONGROUND set.
8. Think: first full think at `now + random(0.1, 0.2)`.
9. Remember the start origin (after the drop) and the start angles. They
   are used by every round restart (§7).
10. Hostage index = a per-map counter, incremented for each hostage in spawn
    order: 1, 2, 3, ... It is reset to 0 when the game rules are created
    (map load). This index is what the radar messages carry.
11. State: not following, no leader, "touched" (bonus paid) off, "rescue
    me" off, flinch time 0, next-use time 0, stuck off, no path, path check
    interval 0.1, last path check −1, path acquired −1, next radar time
    `now + random(0, 1)`, last radar position (9999, 9999, 9999).

### 2.2 What is networked

A hostage is an ordinary packet entity, encoded with the `entity_state_t`
delta (not the player one). The game's add-to-full-pack fills the same fields
as for brush entities (`cs-brushes.md` §9.1). The ones that matter here:

| Field | Value |
|---|---|
| `modelindex` | the precached hostage model |
| `origin`, `angles` | feet origin; angles = (0, yaw, 0) |
| `mins`, `maxs` | (−10, −10, 0), (10, 10, 62); (0,0,0)/(0,0,0) after removal |
| `movetype` | 4 (STEP); 6 (TOSS) while dying; 0 after removal |
| `solid` | 3 (SLIDEBOX); 0 when dead or rescued |
| `sequence` | from the activity (§4.8) |
| `frame` | server frame (0..255), advanced by the server (§4.8) |
| `animtime` | server time of the last frame advance, truncated to 1 ms |
| `framerate` | 1.0 |
| `controller[0..3]` | 127, 0, 0, 0 |
| `skin`, `body` | from the map keys |
| `effects` | 0; a rescued hostage gets EF_NODRAW and is no longer sent |
| `eflags` | EFLAG_SLERP (1) when `animtime ≠ 0` and velocity is exactly 0 (standing still). This is the generic rule for all non-player entities. |

Not sent: velocity, health, gaitsequence (monsters have none; the hostage
models have no blends either).

Client side: in Counter-Strike the GoldSrc client keeps a position history
for MOVETYPE_STEP entities and interpolates them like other moving
entities (Xash3D documents this as a cstrike/czero engine feature;
**UNVERIFIED** in detail for GoldSrc). So sending the current origin every
frame is enough. The studio renderer advances the frame itself from
`animtime`, `framerate` and the sequence fps; looping sequences wrap,
others hold the last frame.

### 2.3 Collision with players

The hostage is SOLID_SLIDEBOX with a real box, so it is a box physent in
player movement (`pmove.md` §2.3): players collide with
(−10, −10, 0)..(10, 10, 62) around its origin and can stand on it. A dead or
rescued hostage is SOLID_NOT and is not a physent.

---

## 3. Use: start and stop following

### 3.1 How the use reaches the hostage

The player use search is the generic one (`cs-brushes.md` §3.7: entities
within 64 units of the player origin, best `dot > 0.7` towards the box
centre `absmin + size/2`, no wall check). A hostage has ONOFF_USE (plus
MUST_SPAWN), so it is called **on the press frame and again on the release
frame**. The hostage ignores the use value, so a release is a second use.
In practice the 1 s cooldown below swallows the release of a normal tap; a
`+use` held longer than 1 s toggles again on release.

A dead or rescued hostage keeps its caps and can still win the search (its
box is the zero box at its origin after removal), but its use does nothing.

### 3.2 The use handler

```
use(activator):
    if activator is not a player: return
    if takedamage == DAMAGE_NO: return                   # dead or rescued
    if activator.team != CT:
        once per connection: hint "#Only_CT_Can_Move_Hostages" (forced,
                             not shown while dead)
        return
    if now < next_use_time: return
    next_use_time = now + 1.0
    path_acquired_time = now
    if activator != leader:                              # start, or steal from another CT
        state = FOLLOW; leader = activator; stopped_by = none
    elif state == FOLLOW:                                # same CT: stop
        state = STAND; leader = none; stopped_by = activator
    else:
        state = FOLLOW
    if state == FOLLOW:
        play one of hostage/hos1..hos5.wav at random, CHAN_VOICE, volume 1, ATTN_NORM
    touch_bonus(activator)                               # §3.3
    once per connection: hint "#Hint_lead_hostage_to_rescue_point"
```

* Stopping plays no sound. There is no TextMsg on use.
* The cooldown is per hostage, shared by all players.
* Another CT can take over a hostage that follows someone else at any time
  (after the cooldown).
* The player use code also plays `common/wpn_select.wav` (CHAN_ITEM, volume
  0.4) on the press frame, `cs-brushes.md` §3.7.

### 3.3 Touch bonus (first use per round)

The first successful use of each hostage in a round (by any CT, start or
stop) pays:

* the using CT: **+150**, immediately (`Money(acct, 1)`);
* the CT team money: **+100**, paid to all CTs at the next round start
  together with the win/loss money (`cs-gamerules.md` §4.2).

The "touched" flag is cleared at every round restart (§7).

### 3.4 Being pushed

The hostage's touch handler (called by the engine when something collides
with it, `cs-brushes.md` §5.4):

```
touch(other):
    if other is a player and other.team != CT: return
    if other is not a player and other.classname != "hostage_entity": return
    push = normalize2d(hostage.origin.xy − other.origin.xy) × 50
    velocity.xy += push
```

So CTs and other hostages shove it 50 u/s per touch; Ts do not.

### 3.5 Follow end conditions

Checked at the start of every full think (§4.1), while there is a leader:

* the leader's `deadflag ≠ DEAD_NO` (dead, dying), or the leader entity is
  gone; or
* the "stuck" flag is set and was set more than **5 s** ago (§4.3).

Then: state STAND, leader none, stuck off. No sound or message.

Quirk (stock): the stuck flag is cleared only by this check and by making
progress along a path. If a CT stops a hostage while its stuck flag is on,
the flag stays; when anyone makes it follow again more than 5 s later, it
drops the new leader at the next full think. Players then press use again.

---

## 4. Following (classic AI)

### 4.1 Think schedule

* The hostage's think runs every **1/30 s** (`nextthink = now + 1/30`). Each
  run first advances the animation frame (§4.8), then returns unless the
  full-think time has come.
* **Full think**: every **0.1 s**. In this order:
  1. If dead (`deadflag == DEAD_DEAD`): set the size to zero, stop. (In
     practice a dead hostage thinks with a different function, §5.4.)
  2. Follow end conditions (§3.5).
  3. Rescue check if following (§6.1). If rescued, the rest still runs once
     but has no effect.
  4. **Follow step** (§4.2).
  5. Unless flinching (`now < flinch_time`), pick the movement activity
     from the 3D speed: `> 160` RUN, `> 15` WALK, else IDLE (§4.8).
  6. Radar update (§6.4).
* Separately, **every server frame before entity physics**, a global
  routine runs the step-up helper (§4.6) for every hostage, then handles at
  most one queued path request (§4.4).
* The engine then runs MOVETYPE_STEP physics for the hostage every frame
  (§8.1): friction, gravity, collision. The AI only sets velocity at 10 Hz;
  friction slows it in between.

### 4.2 Follow step

```
follow_step():
    if no leader: return
    goal = leader.origin; goal.z += leader.mins.z          # leader's feet
    dist = |goal − origin|                                  # 3D
    if dist < 80 and (has_path or traversable(origin, goal, ignore_monsters=true)):
        return                                              # close enough: do nothing
    if on_ground and now > last_path_check + path_check_interval:
        if not has_path or |leader.velocity.xy| > 1:
            last_path_check = now
            request_path()                                  # §4.4
    if has_path:
        target = first node in path order (goal end first) that is
                 traversable(origin, node, ignore_monsters=true)
        if target is the goal-end node and |node.xy − origin.xy| < 26:
            target = none                                   # arrived
        if target is none:
            has_path = false; path_check_interval = 0.1
    if now < flinch_time: return
    if target is set:
        if on_ground: yaw = yaw of (node − origin); pitch = roll = 0
        move_toward(node)                                   # §4.5
        stuck = false
    elif following and not stuck and dist > 200:
        stuck = true; stuck_time = now
    if on_ground and path_acquired_time ≠ −1 and now < path_acquired_time + 2
       and (|velocity.xy| < 1 or target is none):
        wiggle()                                            # §4.7
```

"Following" = state FOLLOW with a leader. The hostage does not move at all
without a path: even when the leader is in plain view, it first gets a path
(the direct-line case of §4.4 makes that cheap). The hostage keeps no
target node between thinks other than what this code leaves in place; a
new path (§4.4) resets it.

Effects worth noting for a faithful copy:

* A hostage stops when within 80 units (3D, to the leader's feet) and the
  way is clear. It stands until the leader moves away.
* A hostage that has no path and is more than 200 units from its leader
  becomes stuck and gives up after 5 s (§3.5).
* Facing: yaw only, set directly (no turn speed), only on the ground.

### 4.3 `traversable(a, b, ignore_monsters)`: can the hostage walk from a to b?

All traces here are **hostage hull traces** (the hostage box swept from
point to point, §8.2), not ignoring the hostage itself only. With
`ignore_monsters = true` players and other hostages are ignored; with
false they block. The result is one of EMPTY (no), SLOPE (clear or
walkable), STEP (needs a step up), JUMP (needs a jump). It also moves `b`
to where the walk ended (used by callers only as a yes/no here).

```
traversable(a, b, ignore_monsters):
    dir = normalize(b − a) with dir.z then set to 0     # not re-normalized
    remaining = |b.xy − a.xy|
    kind = EMPTY; cur = a
    while remaining > 1:
        seg_end = remaining >= step ? cur + dir × step : b
        tr = hull trace cur → seg_end
        if tr is clear, or tr hit the leader entity:
            seg_end = tr.end; if kind == EMPTY: kind = SLOPE
        else:
            if tr.startsolid: return EMPTY
            if not ignore_monsters and tr hit a hostage_entity: return EMPTY
            cur = tr.end
            if tr.normal.z <= 0.7:                        # wall
                if step_up(cur, seg_end): kind = kind or STEP
                elif jump_up(cur, seg_end): kind = kind or JUMP
                else: return EMPTY
            else:                                        # walkable slope
                if not climb_slope(cur, seg_end): return EMPTY
                kind = kind or SLOPE
        tr = hull trace seg_end → seg_end − (0, 0, 300)  # is there ground?
        if tr is clear: return EMPTY                     # drop deeper than 300
        if not tr.startsolid: seg_end = tr.end
        cur = seg_end
        if the leader was hit in this segment: break
        remaining = |b.xy − cur.xy|
    return kind
```

`kind or X` means: set to X only if still EMPTY. So the kind describes the
**first** obstacle met.

* `step_up(cur, dest)`: trace from `cur + (0,0,step)` horizontally to
  `(dest.x, dest.y, cur.z + step)`. Fails on start-solid or if it moved less
  than 1 unit. Then trace down by `step` from where it stopped; the end is
  the new `dest`. (`step` = `sv_stepsize`, 18.)
* `jump_up(cur, dest)`: like step-up but tries heights 19, 29, 39 (start at
  `step + 1`, add 10 while below 40). A height succeeds when the horizontal
  trace starts free and moves at least 1 unit. Fails if no height works or
  the raised start is solid.
* `climb_slope(cur, dest)`: from the plane normal's pitch, compute the
  height the slope reaches over the horizontal distance, trace from `cur`
  to `dest` raised to that height. Fails on start-solid or less than 1 unit
  of progress. Then trace down by `step` to settle.

In all these, "hit the leader" counts as clear (the hostage may walk into
its leader).

### 4.4 Path search

A path is a list of points from the leader end back to the hostage. Path
requests (from §4.2) are rate-limited globally:

* A shared cost counter decays by **250 per second**. A request runs at
  once if the counter is ≤ 17 and nothing is queued; otherwise the hostage
  joins a queue (max 20, no duplicates). Each server frame, if the counter
  is ≤ 17, the next queued hostage runs its search.
* Each search adds to the counter by the number of nodes it created:
  ≤10 → 2, ≤20 → 4, ≤30 → 8, ≤40 → 13, ≤50 → 19, ≤60 → 26, ≤70 → 34,
  ≤80 → 43, ≤90 → 53, ≤100 → 64 (more is impossible, max 100 nodes).

This is only a CPU limiter. A new server can run every request at once; the
visible difference is that with many hostages following, stock paths are
refreshed a little less often.

The search:

```
request_path():
    goal = leader.origin
    if leader is not on ground:
        tr = player-hull trace (standing hull, ignoring monsters) from
             leader.origin down 300
        if tr.startsolid or tr is clear: return              # no path this time
        goal = tr.end
    goal.z += leader.mins.z
    path = find_path(origin, goal, radius = 40)
    if path is none:
        if not has_path: path_check_interval = min(path_check_interval + 0.1, 0.5)
    else:
        has_path = true; target = none
        path_acquired_time = now; path_check_interval = 0.5

find_path(start, goal, radius):
    # 1. Straight line
    dir = normalize(goal − start)                            # 3D
    end = goal − dir × radius
    if traversable(start, end, ignore_monsters=true) != EMPTY:
        nodes = points start + dir×26, + dir×52, ... while the last point
                is ≥ 26 (2D) from end; at most 100
        return nodes, ordered goal end first
    # 2. Grid best-first search, cells of 26 × 26 around start
    open = the 8 neighbours of start (offsets ±1 in x/y, diagonals
           included) that are traversable from start; depth 1
    loop:
        best = unsearched node with the lowest
               score = (depth × 26 + |goal − node|) × (1.25 if |node.z − goal.z| > step else 1)
        if none: fail
        mark best searched
        d = |goal.xy − best.xy|
        if d <= radius or d <= 26: success, path = best and its parents
        if d − radius > (100 − node_count) × 26 or node_count == 100: fail
        for each of the 8 neighbour cells of best not already in the list:
            point = best.position + (offset × 26, 0)    # z of best
            parent = best
            for every existing node whose grid cell is adjacent (|dx|,|dy| ≤ 1)
                to the new cell, newest first:
                if traversable(that node, point) then parent = that node
                                                  # so the oldest such node wins
            if traversable(parent, point, ignore_monsters=true) != EMPTY:
                add (point, grid cell, depth = parent.depth + 1, parent)
```

Grid cells are integer offsets from the start; the start itself is not a
node, so a path never contains it. New points keep the z of the node they
were expanded from (not the ground under them); the traversable checks
settle each segment on the ground anyway.

Simplification that keeps the observable behaviour close: run the
straight-line test, else the grid search, each time a request is made, with
no budget. A* with the same score and the same 100-node limit is
equivalent for practical purposes.

### 4.5 `move_toward(node)`

```
move_toward(node):
    fwd = unit vector of yaw(node − origin), z = 0
    d = min(step, |node.xy − origin.xy|)
    kind = traversable(origin, origin + fwd × d, ignore_monsters=false)
    if kind == EMPTY: return                     # blocked (e.g. by a hostage): leave velocity
    if on_ground:
        L = |leader feet − origin|               # 3D, to the leader, not the node
        speed = L         if L < 110
              = 300       if 110 <= L < 250
              = 400       if L >= 250
    else:
        speed = 250
    velocity.x = fwd.x × speed; velocity.y = fwd.y × speed
    if kind == JUMP and on_ground: velocity.z = 270
```

So a following hostage runs **faster than a player** when it falls behind
(300 or 400 u/s at each 0.1 s think), and slows to 80..110 u/s near the
80-unit stop distance. Friction then brakes it between thinks (§8.1); at
100 server frames per second a 400 u/s start falls to about 265 u/s after
0.1 s. The real average speed therefore depends on the server frame rate.
**UNVERIFIED** how stock speeds look at other tick rates.

### 4.6 Step-up helper (every server frame)

Engine MOVETYPE_STEP physics does not climb stairs, so the hostage lifts
itself onto steps before physics runs:

```
step_up_helper():
    if not on_ground or |velocity.xy| < 1: return
    ahead = origin + velocity × frametime, z unchanged
    tr = hull trace origin → ahead (monsters block)
    if tr.startsolid or tr is clear or tr.normal.z > 0.7: return   # only walls
    orig_dist = |tr.end.xy − origin.xy|
    up = origin + (0, 0, step)
    tr = hull trace up → up + normalize(velocity) × 0.1, z unchanged
    if tr.startsolid: return
    tr2 = hull trace tr.end → tr.end − (0, 0, step)
    if tr2.normal.z < 0.7: return                 # also when nothing was hit
    if |tr2.end.xy − origin.xy| > orig_dist:
        origin.z = tr2.end.z (relink, no touches)
        velocity.z += 800 × frametime              # gravity × sv_gravity
```

In effect: when walking into a wall less than 18 units high, pop up on top
of it. Higher obstacles (19..39) are handled by the 270 u/s jump in §4.5.

### 4.7 Wiggle (unsticking)

```
wiggle():
    acc = 0
    for each of (±50, 0), (0, ±50), (±50, ±50):
        if traversable(origin, origin + dir, ignore_monsters=true) == EMPTY:
            acc −= dir
    acc.x += random(−3, 3); acc.y += random(−3, 3)
    velocity += normalize(acc) × 100
```

It pushes away from blocked directions. If nothing is blocked, the random
part still gives a 100 u/s nudge in a random direction. It runs only within
2 s of the last use or path acquisition (§4.2).

### 4.8 Animation

Activity → sequence: among the model's sequences with that activity, pick
one at random weighted by the sequence's activity weight. Changing the
activity:

* only when the new activity differs from the current one;
* `frame = 0`, except when switching between WALK and RUN (frame kept);
* `animtime = now`, `framerate = 1`.

The frame advances on the server at every 1/30 s think:
`frame += (now − animtime) × fps × 256 / (numframes − 1)`, then
`animtime = now`. Looping sequences wrap at 256, others stop at 255.
(After a non-looping idle ends the hostage holds its last frame until the
activity changes.)

Sequences of the stock models (`hostage.mdl` and `scientist.mdl` share the
first 37 sequences; numbers below are the same in both):

| activity | sequences (weight) | fps / frames / loop |
|---|---|---|
| IDLE | 13 idle1 (50), 14 idle3 (1), 15 idle4 (2), 16 idle5 (1), 17 idle6 (1), 18 idle7 (10) | idle1 18/31 loop; idle7 10/31; others 15/21; only idle1 loops |
| WALK | 0 walk (1) | 20/17 loop, ground speed ≈ 56 u/s |
| RUN | 2 run (1) | 25/19 loop, ground speed ≈ 275 u/s |
| SMALL_FLINCH | 8 flinch1 (1) | 20/9, 0.4 s |
| DIESIMPLE | 31 diesimple | 24/20 |
| DIEBACKWARD | 34 diebackward | 15/16 |
| DIEFORWARD | 33 dieforward1 | 16/25 |
| DIE_HEADSHOT | 35 headshot (20), 32 dieforward (1) | 15/22 and 20/31 |

The classic AI uses only IDLE, WALK, RUN, SMALL_FLINCH and the four death
activities. There is no crouch, no turn animation, no gait sequence.

### 4.9 Crosshair ID (status bar)

When a player's 2048-unit eye trace (monsters not ignored) hits a hostage,
the status bar shows it: StatusText `byte 0, string "1 %c1  %h: %i3%%"`
(or `" "` when `mp_playerid` hides names for a non-spectator), then
StatusValue `byte 1, short 3` (target type HOSTAGE) and `byte 3, short
health percent` (`int(health / max_health × 100)`), each only when changed.
It is held for 2 s after looking away. Hints, once per connection: from a
distance (trace fraction > 0.1) T `#Hint_prevent_hostage_rescue` / CT
`#Hint_rescue_the_hostages` (both also shown while dead); close (≤ 0.1, i.e. within about
205 units) CT `#Hint_press_use_so_hostage_will_follow`. The full status
bar logic for players is not specified in these documents yet.

---

## 5. Damage

### 5.1 Who can hurt hostages

Anything: bullets and the knife from either team, HE grenades, the C4.
Flashbangs and smoke do not affect them. Friendly-fire settings do not
apply. (ReGameDLL adds `mp_hostage_hurtable`: 0 none, 1 all (default), 2
only CTs, 3 only Ts.)

### 5.2 Damage amount

Bullets and the knife go through the generic monster trace-attack, then the
hostage's own multiplier, so a hostage takes **two** hitgroup multipliers:

| hitgroup | trace-attack (monster) | hostage multiplier | total |
|---|---|---|---|
| 0 generic | ×1 | ×1.75 | ×1.75 |
| 1 head | ×3 | ×2.5 | ×7.5 |
| 2 chest | ×1.5 | ×1.5 | ×2.25 |
| 3 stomach | ×1.5 | ×1.75 | ×2.625 |
| 4/5 arms | ×1 | ×0.75 | ×0.75 |
| 6/7 legs | ×0.75 | ×0.6 | ×0.45 |
| other | ×1 | ×1.5 | ×1.5 |

* The trace-attack step records the hitgroup as "last hitgroup" and spawns
  blood: `svc_temp_entity` TE_BLOODSPRITE (115) to the PVS of the hit
  point (4 units back along the shot): `coord x, y, z`, `short` index of
  `sprites/bloodspray.spr`, `short` index of `sprites/blood.spr`, `byte 247`
  (red), `byte clamp(int(d) × 2 / 10, 3, 16)` where `d` is the damage after
  the trace-attack multiplier. Only when
  `violence_hblood` is on.
* Radius damage (HE, C4; `cs-grenades-c4.md` §3.2) calls the hostage damage
  directly, with no trace-attack, so the hostage multiplier uses the
  **stale** last hitgroup: 0 (×1.75) if it was never shot, else whatever the
  last bullet hit. The last hitgroup is never reset, not even at round
  restart. Radius damage uses the hostage's origin (feet) for the distance.
  Hostages have no armour.
* The hostage hitgroups come from a line trace against the model's
  hitboxes, like players (`cs-weapons.md` §4.7). Monsters always use
  hitbox traces for line traces (no `sv_clienttrace` switch). The line must
  first touch the abs box (box ± 1): z from −1 to 63 above the origin,
  x/y ±11. Parts of the model outside it cannot be hit.

Hitbox extents measured on `hostage.mdl` (units relative to the origin,
facing +x), useful for a static-pose implementation:

| group | idle (seq 13, frame 0) | run (seq 2, frame 0) |
|---|---|---|
| head | x −3..9, y −5..5, z 59..71 (only up to 63 is hittable) | x 5..17, z 54..66 |
| chest | x −4..6, y −6..6, z 46..61 | z 40..58 |
| stomach | x −4..6, y −7..7, z 30..46 | z 26..44 |
| arms | z 31..60, y ±(1..12) | z 33..57 |
| legs | z 0..37, y ±(0..8) | z 0..37 |

`scientist.mdl` has the same hitbox list on a different bone numbering
(head on bone 20 instead of 12).

### 5.3 Taking damage

```
hostage_damage(attacker, amount):
    dmg = amount × hostage_multiplier(last_hitgroup)
    dmg = min(dmg, health)
    health −= dmg
    if last_hitgroup == head: emit player/headshot1 or 2 (random), CHAN_VOICE, vol 1, ATTN_NORM
    player = attacker if it is a player (a vehicle's driver counts)
    if health > 0:
        flinch_time = now + 0.75; activity SMALL_FLINCH
        if player:
            player money −= 20 × int(dmg)                 # Money(acct, 1), clamped at 0
            center TextMsg to player: "#Injured_Hostage"
            once per connection: hint "#Hint_careful_around_hostages"
    else:
        die(player, dmg)                                  # §5.4
```

* The injury penalty applies to **both** teams. Examples (before the
  health cap): AK-47 (36) body shot 81 damage → −1620; leg shot 16 → −320.
  These numbers come from the reference only; **UNVERIFIED** against a
  stock server.
* A hit during an ongoing flinch does not restart the flinch animation
  (same activity), but extends `flinch_time`.
* While flinching the hostage does not move or change animation (§4.2,
  §4.1).
* No ScoreInfo, frags or deaths change for hurting or killing hostages.

### 5.4 Death

```
die(player, dmg):
    health = 0; movetype = TOSS; clear FL_ONGROUND
    death activity from last_hitgroup:
        generic, head        → DIE_HEADSHOT
        chest, right arm     → DIESIMPLE
        stomach, right leg   → DIEFORWARD
        left arm, left leg   → DIEBACKWARD
    if player:
        player money += 20 × (−25 − int(dmg))        # = −(500 + 20 × dmg)
        center TextMsg to player: "#Killed_Hostage"
        once per connection: hint "#Hint_lost_money"
        log "Killed_A_Hostage"; HLTV director event (optional)
        hostage penalty (§5.5)
    takedamage = NO; deadflag = DEAD_DEAD; solid = NOT
    run the win check (§6.3)
    if the round is not already ending: HostageK to alive CTs (§6.4)
    think: in 3 s, "remove"
remove():
    movetype = NONE; solid = NOT; takedamage = NO; size = zero; no more thinks
```

* `dmg` is the capped amount, so killing a 100-health hostage costs
  −2500, finishing one at 20 health costs −900.
* The body falls with TOSS physics (keeping its horizontal velocity until
  it lands) and **stays visible** (no EF_NODRAW) until the round restart.
  The server stops advancing its frame; the client plays the death sequence
  from `animtime` and holds the last frame.
* With the 1/30 s think gone, the hostage no longer sends radar updates.

### 5.5 `mp_hostagepenalty` (default 13)

Only for a **T** killer, and only when the cvar is non-zero. Each T keeps a
"hostages killed" counter (reset at connect and when joining spectators,
**not** per round or map):

```
old = counter; counter += 1
if old == penalty: hint "#Hint_removed_for_next_hostage_killed" (also when dead)
elif counter >= penalty: kick
```

So the T is kicked on the **penalty-th** kill (the 13th by default; the
first with `mp_hostagepenalty 1`). The warning hint can only show if the
kick did not happen. Stock kicks by sending the client the command
`disconnect`; ReGameDLL uses a server `kick` with the reason "For killing
too many hostages". A CT who kills hostages only loses money.

---

## 6. Rescue and round end

### 6.1 Rescue check (every full think)

```
rescue_check():                               # only while there is a leader
    if leader.team != CT: return
    if map has no rescue brush:
        if any info_hostage_rescue exists:
            if |origin − spot| < 256 for any of them: rescue_me = true
        else:
            if |origin − spot| < 256 for any info_player_start: rescue_me = true
    if rescue_me: rescue(leader)
```

With brush zones, `rescue_me` is set by the zone's touch (below) and the
check above only reads it. The zone touch sets the flag **whether or not the
hostage follows anyone**; it stays set until the round restart. A hostage
that was pushed into a zone while idle is rescued at the first full think
after a CT makes it follow.

`func_hostage_rescue` spawn: a normal trigger brush (SOLID_TRIGGER,
MOVETYPE_NONE, its brush model, EF_NODRAW, not networked). Touch:

* a player → the rescue-zone signal for this frame (§6.5);
* a `hostage_entity` → `rescue_me = true`.

Hostages touch triggers only when the engine relinks them after a physics
move with non-zero velocity (§8.1), so a standing hostage does not
re-touch.

### 6.2 `rescue(leader)`

In this order (stock):

1. `deadflag = DEAD_RESPAWNABLE`.
2. Leader money **+1000** (`Money(acct, 1)`). Log `Rescued_A_Hostage`.
3. HostageK to every alive CT (§6.4).
4. HLTV director event to spectators (optional).
5. `effects |= EF_NODRAW` and "remove" (§5.4): MOVETYPE_NONE, SOLID_NOT,
   DAMAGE_NO, zero size, no more thinks. It stops being sent to clients.
6. Rescued counter += 1. Run the win check (§6.3); if it ends the round,
   its own SendAudio `%!MRAD_ctwin` goes out here.
7. SendAudio to all: `byte 0, string "%!MRAD_rescued", short 100`.

(ReGameDLL sends HostageK after step 5 and sets `deadflag = DEAD_DEAD`.)

The team bonus for each rescue is paid later: at the next Restart Round,
CT team money += **750 × rescued count**, whoever won (§7). There is no
TextMsg per rescue.

### 6.3 Win conditions

The hostage check is the **last** step of the win check
(`cs-gamerules.md` §3.2: needed players, VIP, prison, bomb, elimination,
hostages). The win check runs on the usual player events and also after
every hostage death and rescue.

```
hostage_check():
    n = number of hostage_entity (all of them: alive, dead, rescued)
    alive = any hostage with takedamage == DAMAGE_YES   # rescued and dead are not
    if n > 0 and not alive and rescued >= n × 0.5:
        CT win "all hostages rescued"
```

So CTs win by rescue only when **no hostage is left alive** and at least
**half** were rescued: 4 hostages → 2 rescued + 2 dead wins; 1 rescued + 3
dead does not (the round goes on to elimination or time). cs_747 (5) needs
3 rescued. While any hostage is alive and unrescued, rescues alone never
end the round.

(ReGameDLL with `REGAMEDLL_ADD`: `mp_hostages_rescued_ratio`, default 1.0;
CT wins as soon as `rescued >= n × ratio`, regardless of live hostages. With
the default that means "all rescued", and dead hostages make a rescue win
impossible. Not stock.)

**CT win "all hostages rescued"**:

* SendAudio to all `%!MRAD_ctwin`.
* CT team money **+2500**.
* CT wins + 1 and TeamScore × 2 to all, unless "needed players"
  (`cs-gamerules.md` §3.3).
* Center TextMsg to all `#All_Hostages_Rescued`.
* Terminate round, 5 s delay, status CT.

**Time up on a hostage map** (round time expired; the map has at least one
`hostage_entity` and no bomb target): T win, `%!MRAD_terwin`, T team money
**+3250**, T wins + 1, `#Hostages_Not_Rescued` (as in `cs-gamerules.md`
§3.3). Also: every **alive CT** at that moment gets **no team money** at
the next round start (the same flag as for alive Ts on bomb maps). Stock
increments the T win count even with "needed players"; ReGameDLL does not.

**Elimination** on hostage maps is the normal one: 3000 to the winners (not
3250, there is no bomb target).

### 6.4 Radar messages (CT only)

**HostagePos (123)**, fixed 8 bytes:
`byte flag, byte hostage_index, coord x, coord y, coord z`
(coord = `short(value × 8)`). `hostage_index` is the spawn index of §2.1
(1-based).

* Periodic, `flag = 0`: in each full think of a hostage that is not dead
  and not EF_NODRAW, once per second (`next_radar_time`), if it moved more
  than 1 unit (3D) since the last sent position, and the round is not in
  its end delay (restart time is 0): MSG_ONE to **every alive CT**. The
  "last sent" position is updated even when the message is suppressed by
  the round-end delay.
* On connect (the player's first client-data update after InitHUD),
  `flag = 1`: one message per hostage, for **all** `hostage_entity` (dead
  and rescued ones included, at their current origin), to that player
  regardless of team.

**HostageK (124)**, fixed 1 byte: `byte hostage_index`. MSG_ONE to every
alive CT when a hostage dies (unless the round is already in its end delay)
and when one is rescued. The client marks that hostage as gone on the
radar.

**UNVERIFIED**: the client side of these messages (whether `flag 1` means
"create / reset entry", how a HostageK'd hostage reappears after the round
restart; presumably the next HostagePos re-adds it). Stock sends nothing
else at round restart.

**Scenario (134)**: the "hostageN" scenario icons are sent only in
Condition Zero (or with ReGameDLL `mp_show_scenarioicon`). Stock CS 1.6
sends no Scenario message for hostages.

### 6.5 Rescue-zone signal for players

Like the bomb zone (`cs-grenades-c4.md` §6.3), recomputed every frame:

* Brush zones: touching a `func_hostage_rescue` (any team).
* Point zones: with no rescue brush, within **256** (≤, 3D, origin to
  origin) of any `info_hostage_rescue`.
* CT-spawn fallback maps (cs_assault): never.

On change: enter → StatusIcon `byte 1 (SHOW), string "rescue", byte 0,
byte 160, byte 0`, and for a CT once per connection hint
`#Hint_hostage_rescue_zone`; leave → StatusIcon `byte 0, string "rescue"`.

---

## 7. Round restart

During Restart Round (`cs-gamerules.md` §3.4), before the loss bonus is
computed:

1. **Surviving-hostage bonus**: walk all `hostage_entity` in entity order
   with a running sum `s = 0`; for each, stop if `s >= 2000`; if the
   hostage is not SOLID_NOT (alive and not rescued), `s += 150`. The
   **winning team** of the round that just ended gets `s` added to its team
   money (nobody on a draw). With at most 12 hostages this is 150 per live,
   unrescued hostage.
2. Every hostage is reset ("reposition"):
   * `health = 100`, MOVETYPE_STEP, SOLID_SLIDEBOX, DAMAGE_YES, DEAD_NO,
     velocity 0, angles = start angles, EF_NODRAW cleared;
   * no leader, no "stopped by", touched off, rescue_me off;
   * next radar time 0, last radar position (9999, 9999, 9999) → a
     HostagePos (flag 0) goes to alive CTs at its first full think;
   * origin = start origin, box (−10,−10,0)..(10,10,62), drop to floor;
   * activity IDLE (only if it was not IDLE already);
   * think restarted, first full think in 0.1..0.2 s; no path, target none,
     last path check −1, path acquired −1, path check interval 0.1.
   * **Not** reset: the follow state value (harmless without a leader),
     the stuck flag (§3.5 quirk), next-use time, flinch time, last
     hitgroup, the spawn index.
3. After the loss bonus: CT team money += 750 × rescued count.
4. At the end of Restart Round the rescued counter is reset to 0.

Bodies from the previous round disappear because the dead hostages are
reset in place. There is no new entity.

The order of the money steps inside Restart Round:

| step | T team money | CT team money |
|---|---|---|
| surviving-hostage bonus (step 1) | += s if T won | += s if CT won |
| loss bonus (`cs-gamerules.md` §4.2) | | |
| rescue bonus (step 3) | | += 750 × rescued |
| (from the round) touch bonus | | += 100 per touched hostage |
| (from the round) win reward | +3250 time up | +2500 rescue win |

Then each player gets the team money, clamped to 16000, except players
flagged "no money next round".

Example: CTs rescue 2 of 4, 2 are killed → CT win. CT team money =
2500 (win) + 4 × 100 (touched) + 2 × 750 (rescued) = 4400, plus 0 surviving
bonus. The rescuers also got 1000 each and the first users 150 each
immediately.

---

## 8. Engine-side needs

### 8.1 MOVETYPE_STEP physics (every server frame, per hostage)

```
step_physics(e, dt):
    clamp each velocity component to ±sv_maxvelocity (2000)
    was_on_ground = FL_ONGROUND
    if not was_on_ground: velocity.z −= gravity(1) × sv_gravity(800) × dt
    if velocity != 0:
        clear FL_ONGROUND
        if was_on_ground (and health > 0):            # friction
            speed = |velocity.xy|
            if speed > 0:
                control = max(speed, sv_stopspeed)     # 75
                new = max(speed − dt × control × sv_friction (4) × e.friction (1), 0)
                velocity.xy *= new / speed
        fly_move(e, dt)                                # slide along planes, below
        ground check: for each of the 4 bottom corners of the box
            (origin.xy + mins.xy / maxs.xy, z = origin.z − 1):
            if the world point contents there is SOLID: set FL_ONGROUND
        relink with trigger touches (func_hostage_rescue, trigger_multiple
        with the monster spawnflag, ...)
    run the think if due
```

`fly_move` is the classic Quake slide move with up to 4 bumps and 5 clip
planes: trace the box from origin to `origin + velocity × time_left`
(monsters block); on a hit, call touch on both entities (this is how a
hostage running into a CT player calls §3.4, and how it opens doors,
`cs-brushes.md`), clip velocity against the plane (overbounce 1.0, tiny
components to 0), slide along the crease of two planes, stop dead if the
new velocity points against the original one. A hit plane with `normal.z >
0.7` on a world/brush, a SLIDEBOX entity or a client sets FL_ONGROUND and
the ground entity.

Points to copy:

* No stair stepping in physics; §4.6 does it.
* The ground check probes only the **world** brush contents at 4 points.
  Standing on a brush entity or a box (crate `func_wall`, another hostage)
  does not count as "on ground", so gravity keeps being added and the
  fly-move pushes it down onto the support every frame. The AI then treats
  the hostage as airborne (no path requests, speed 250).
* With velocity exactly zero, nothing moves and no touches happen.
* Hostages take no fall damage and ignore water (no stock hostage is near
  water; **UNVERIFIED** buoyancy details).
* A dying hostage (MOVETYPE_TOSS, SOLID_NOT) uses the toss physics already
  needed for grenades: gravity, trace against the world, stop on a floor.

### 8.2 The hostage hull trace (stock offset quirk)

Every "hull trace" above (AI traces, physics, drop to floor) sweeps the
hostage's box. Against **other boxes** (players, hostages) the box is used
exactly. Against the **world and brush entities** the engine cannot use an
arbitrary box: it picks a precomputed BSP clip hull by size. For
20 × 20 × 62 that is hull 1, the standing player hull
(−16, −16, −36)..(16, 16, 36), and it aligns the hull's **minimum corner**
with the box's minimum corner. So against the world the hostage collides
as the box

    origin + (−10, −10, 0) .. origin + (22, 22, 72)

i.e. a 32 × 32 × 72 box shifted +6 in x and y. To reuse the player
hull-1 trace from `pmove.md`: trace hull 1 from `start + (6, 6, 36)` to
`end + (6, 6, 36)` and subtract `(6, 6, 36)` from the end position.
(ReHLDS has an option, `sv_rehlds_hull_centering`, that centres it on x/y;
off by default.)

This shift is what stock hostages do, which is why they rub against walls
on one side. A simple centred hull 1 at `origin + (0, 0, 36)` is an
acceptable approximation.

### 8.3 Ordering per server frame

1. Game frame start: game rules think, then the hostage global routine:
   step-up helper for all hostages (§4.6), then one queued path request
   (§4.4).
2. Players' usercmds (movement, `+use`, shooting) as they arrive.
3. Entity physics: each hostage `step_physics`, which runs its 1/30 s think
   when due (animation, and the 10 Hz full think).
4. Pack entities for each client.

---

## 9. Message summary

| Event | To | Message |
|---|---|---|
| T uses a hostage (first time) | T | hint `#Only_CT_Can_Move_Hostages` (forced) |
| CT uses (first time ever) | CT | hint `#Hint_lead_hostage_to_rescue_point` |
| Start following | PAS sound | `hostage/hosN.wav` (N = 1..5), CHAN_VOICE |
| First use of a hostage this round | user | Money +150 (flash 1) |
| Injured by a player | attacker | Money −20 × dmg, center TextMsg `#Injured_Hostage`, hint `#Hint_careful_around_hostages` once |
| Head hit | sound | `player/headshot1.wav` / `headshot2.wav`, CHAN_VOICE |
| Hit (blood) | PVS | TE_BLOODSPRITE |
| Killed by a player | attacker | Money −(500 + 20 × dmg), center `#Killed_Hostage`, hint `#Hint_lost_money` once; Ts: penalty counter, kick |
| Killed | alive CTs | HostageK |
| Rescued | rescuer | Money +1000 |
| Rescued | alive CTs | HostageK |
| Rescued | all | SendAudio `%!MRAD_rescued` |
| Rescue win | all | SendAudio `%!MRAD_ctwin`, TeamScore × 2, center `#All_Hostages_Rescued` |
| Time up | all | SendAudio `%!MRAD_terwin`, TeamScore × 2, center `#Hostages_Not_Rescued` |
| Hostage moved (1 Hz) | alive CTs | HostagePos flag 0 |
| Client connects | that client | HostagePos flag 1 for every hostage |
| Enter / leave rescue zone | player | StatusIcon `rescue` show / hide; CT hint `#Hint_hostage_rescue_zone` once |
| Looking at a hostage | player | StatusText / StatusValue (§4.9) |

Hints go through the per-player hint queue (`cs-grenades-c4.md` §7.8,
HudTextPro, 6 s each). "Forced" hints show even with hints turned off;
"once" means once per connection. Center TextMsg is dest 4.

---

## 10. Resources to precache

| Kind | Names |
|---|---|
| Models | each distinct hostage `model` key (stock: `models/hostage.mdl`, `models/scientist.mdl`; default `models/scientist.mdl`) |
| Sprites | `sprites/smoke.spr` (precached by the hostage, not used by the classic AI) |
| Sounds | `hostage/hos1.wav` … `hostage/hos5.wav`. `player/headshot1.wav`, `headshot2.wav` (already precached for players) |

The CZ chatter sounds (`hostage/huse/...`, `hostage/hpain/...`, etc.) are
precached only with the improv AI. Do not send them.

---

## 11. UNVERIFIED summary

1. Whether the stock 1.6 DLL exposes `hostage_ai_enable`; the classic AI is
   what runs either way.
2. How the client resolves cs_747's `/models/hostage.mdl` (leading slash).
3. What the client draws for out-of-range skins (maps use skin 2 and 3 on
   two-family models).
4. GoldSrc client interpolation of MOVETYPE_STEP entities (taken from
   Xash3D's cstrike compatibility path).
5. Money amounts for injuring and killing hostages (−20 × damage,
   −(500 + 20 × damage)) are from the reference only; not checked on a
   stock server.
6. Actual hostage speeds at tick rates other than 100 (velocity set at
   10 Hz, friction every frame).
7. Client radar semantics of HostagePos `flag` and how a hostage removed by
   HostageK comes back after the round restart.
8. "No team money for alive CTs" after a hostage-map time-up: present in the
   reference without a REGAMEDLL guard; not confirmed in old stock builds.
9. Water and buoyancy behaviour of hostages (no stock map needs it).
10. The SF monster-clip spawnflag bit for hostages (the reference uses bit
    value 4; HL uses 2048). No stock hostage sets spawnflags.
