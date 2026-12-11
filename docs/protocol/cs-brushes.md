# CS 1.6 brush entities: doors, buttons, breakables and entity I/O

This document covers the map logic that stock Counter-Strike maps rely on:
target firing (entity I/O), the touch/relay/manager entities that drive it,
`func_door`, `func_door_rotating`, `func_button`, `func_rot_button`,
`func_breakable` (and briefly `func_pushable`), how the engine moves
MOVETYPE_PUSH entities, how these entities are networked and predicted, and
what a CS round restart resets. It builds on `pmove.md` (physents, ground
entity), `signon.md` (deltas, coords, lightstyles), `cs-weapons.md`
(`svc_sound`, bullet traces) and `cs-gamerules.md` (Restart Round, user
messages).

Sources: facts were taken from ReGameDLL_CS (a reimplementation of the stock
`mp.dll`), ReHLDS (engine physics, touch dispatch, entity packing, keyvalue
parsing) and Xash3D FWGS (client interpolation, client prediction physents,
temp entity parsing), plus the entity lumps of the 25 stock maps. Nothing
here is copied code. Where ReGameDLL differs from the stock DLL
(`REGAMEDLL_FIXES` / `REGAMEDLL_ADD`), the **stock** behaviour is given and
the difference is noted. Points that were not confirmed are marked
**UNVERIFIED**.

"now" is server game time (`sv.time`). "ltime" is the per-entity local clock
of MOVETYPE_PUSH entities (§5.1). Angles are `(pitch, yaw, roll)` in degrees.

---

## 0. Constants used below

| Name | Value |
|---|---|
| MOVETYPE_NONE / MOVETYPE_WALK / MOVETYPE_STEP / MOVETYPE_PUSH / MOVETYPE_PUSHSTEP | 0 / 3 / 4 / 7 / 13 |
| SOLID_NOT / SOLID_TRIGGER / SOLID_BBOX / SOLID_SLIDEBOX / SOLID_BSP | 0 / 1 / 2 / 3 / 4 |
| EF_NODRAW | 0x80 |
| FL_CLIENT / FL_ONGROUND / FL_KILLME / FL_WORLDBRUSH | 0x8 / 0x200 / 0x40000000 / 0x02000000 |
| CHAN_VOICE / CHAN_ITEM / CHAN_BODY / CHAN_STATIC | 2 / 3 / 4 / 6 |
| ATTN_NORM | 0.8 |
| DMG_GENERIC / DMG_CRUSH / DMG_BULLET / DMG_SLASH / DMG_BLAST / DMG_CLUB / DMG_NEVERGIB / DMG_POISON | 0 / 1 / 2 / 4 / 64 / 128 / 4096 / 131072 |
| `svc_temp_entity` / `svc_lightstyle` / `svc_addangle` | 23 / 12 / 38 |
| TE_SPARKS / TE_BREAKMODEL / TE_ARMOR_RICOCHET / TE_EXPLOSION / TE_SMOKE | 9 / 108 / 111 / 3 / 5 |
| Use types | USE_OFF 0, USE_ON 1, USE_SET 2, USE_TOGGLE 3 |
| Toggle states | AT_TOP 0, AT_BOTTOM 1, GOING_UP 2, GOING_DOWN 3 |
| Object caps | IMPULSE_USE 0x8, CONTINUOUS_USE 0x10, ONOFF_USE 0x20, MASTER 0x80 |
| Player use radius | 64 units |
| Use cone | dot > 0.7 |
| HudTextPro user message | 74 (our registration order) |

---

## 1. Which classes the stock maps use

Counts from the entity lumps of the 25 stock maps in `cstrike/maps`
(the lump is plain text; parsed with a script, not by hand).

| map | door | rotdoor | button | rotbtn | break | push | t_mult | t_once | mm | msrc | relay | auto | global | render |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| as_oilrig | 1 |  | 1 |  |  |  | 3 |  |  |  |  |  |  |  |
| cs_747 | 17 | 1 |  |  | 10 |  | 17 |  | 1 |  | 1 | 1 |  |  |
| cs_assault | 2 | 1 | 6 |  | 12 |  |  |  |  | 1 | 1 |  |  |  |
| cs_backalley | 6 |  |  |  | 86 |  | 16 |  | 3 |  |  |  |  |  |
| cs_estate | 1 | 4 | 2 |  | 5 | 1 | 1 |  |  |  |  |  |  |  |
| cs_havana |  |  |  |  |  | 7 |  |  |  |  |  |  |  |  |
| cs_italy |  |  |  |  | 5 |  | 2 |  |  |  |  |  |  | 6 |
| cs_militia |  | 8 | 6 | 1 | 9 |  |  |  |  |  |  |  |  |  |
| cs_office | 1 |  | 1 |  | 14 |  |  |  |  |  |  |  |  |  |
| cs_siege | 11 | 2 | 3 |  |  |  | 2 |  |  |  |  |  |  |  |
| de_airstrip |  |  |  |  |  |  | 3 |  |  |  |  |  |  |  |
| de_aztec |  |  |  |  | 8 |  | 2 |  | 1 |  |  |  |  |  |
| de_cbble |  |  |  |  | 6 |  | 7 |  | 2 |  |  |  |  |  |
| de_chateau |  |  |  |  | 36 |  |  |  |  |  |  |  |  |  |
| de_dust |  |  |  |  | 14 |  |  |  |  |  |  |  |  |  |
| de_dust2 |  |  |  |  | 10 |  |  |  |  |  |  |  |  |  |
| de_inferno |  | 1 |  |  | 1 |  |  |  |  |  |  |  |  |  |
| de_nuke | 16 | 1 |  |  | 9 |  | 4 |  |  |  |  |  |  |  |
| de_piranesi | 1 |  |  |  | 47 |  |  |  | 3 |  |  | 1 |  | 4 |
| de_prodigy | 3 |  |  |  | 16 |  | 6 |  |  |  |  |  |  |  |
| de_storm |  | 10 |  |  | 14 |  |  |  |  |  |  |  |  |  |
| de_survivor |  |  | 2 |  | 19 |  | 1 |  |  |  | 17 |  |  |  |
| de_torn | 4 | 1 |  |  | 31 |  | 10 |  | 13 |  |  | 4 |  |  |
| de_train |  |  |  |  | 2 |  | 4 |  |  |  |  |  |  |  |
| de_vertigo |  | 2 |  |  |  |  | 1 |  |  |  |  |  |  |  |
| **total** | 63 | 31 | 21 | 1 | 354 | 8 | 79 | 0 | 23 | 1 | 19 | 6 | 0 | 10 |

Columns: `func_door`, `func_door_rotating`, `func_button`, `func_rot_button`,
`func_breakable`, `func_pushable`, `trigger_multiple`, `trigger_once`,
`multi_manager`, `multisource`, `trigger_relay`, `trigger_auto`,
`env_global`, `env_render`.

Observations that shape the scope:

* **No** `trigger_once`, `env_global`, `func_plat`, `func_train`,
  `func_wall_toggle` in any stock map. No entity uses the `master`,
  `netname` (door close target) or `globalname` keys. `env_global` and the
  global-state part of `multisource`/`trigger_auto` can be skipped.
* The single `multisource` (cs_assault) has no targetname and nothing
  targets it; it does nothing.
* `trigger_multiple` is mostly a player-proximity trigger for
  `ambient_generic` / `multi_manager` (ambience), and for doors on cs_747
  (curtains), cs_siege, de_nuke (glass doors), de_prodigy.
* Common targets that are **outside** this document: `ambient_generic`
  (343), `light` (switchable lights, §3.6), `trigger_camera` (cs_assault,
  cs_militia buttons), `env_explosion`, `env_shooter`, `env_sprite`,
  `func_wall` (de_survivor relay chain).
* Classes with a few instances not covered here: `func_rotating` (1),
  `func_tracktrain` (1), `func_pendulum` (1), `func_conveyor` (4),
  `trigger_hurt` (17).

---

## 2. Keyvalue parsing that matters here

1. The engine parses each `{ ... }` block in the entity lump. Before the
   game sees the keys, the engine rewrites `"angle" "X"`:
   * `X >= 0` → `"angles" "<current pitch> X <current roll>"`,
   * `X == -1` → `"angles" "-90 0 0"` (up),
   * any other negative → `"angles" "90 0 0"` (down).
2. For each key, first the generic entity-field table is tried (`origin`,
   `angles`, `targetname`, `target`, `model`, `speed`, `health`, `dmg`,
   `spawnflags`, `rendermode`, `renderamt`, `rendercolor`, `renderfx`,
   `skin`, `netname`, `message`, `style`...). Only keys **not** handled
   there reach the class's own keyvalue handler. This matters for
   `multi_manager`, whose handler takes every key it gets as a target name
   (§3.4): `origin`, `targetname` never reach it.
3. Keys every "delay" entity accepts (doors, buttons, triggers, relays,
   breakables): `delay` (float, seconds), `killtarget` (string).
4. Keys every "toggle" entity accepts (doors, buttons, triggers,
   multi_manager): `lip`, `wait`, `master`, `distance` (all floats except
   `master`).
5. A point entity with a `targetname` stays; `light` without a targetname
   removes itself at spawn.

---

## 3. Entity I/O

### 3.1 Firing targets (SUB_UseTargets)

Every entity that "fires its target" does this, with an activator (may be
none), a use type and a value (always 0 here):

```
use_targets(self, activator, use_type):
    if self.target is empty and self.killtarget is empty: return
    if self.delay != 0:
        spawn a helper entity "DelayedUse" (not networked, no model):
            helper.target     = self.target
            helper.killtarget = self.killtarget
            helper.use_type   = use_type
            helper.activator  = activator if activator is a player else none
            helper.delay      = 0
            helper.think_at   = now + self.delay
        on think: use_targets(helper, helper.activator, helper.use_type); remove helper
        return
    if self.killtarget non-empty:
        remove every entity whose targetname == killtarget
    if self.target non-empty:
        fire_targets(self.target, activator, caller = self, use_type)

fire_targets(name, activator, caller, use_type):
    for every entity e in index order with e.targetname == name
            and e not being removed (FL_KILLME):
        e.use(activator, caller, use_type, 0)
```

* Matching is case-sensitive string equality on `targetname`.
* Every entity sharing the targetname is used. This is how "linked" doors
  move together (de_nuke `GlassDoor1..4`: 4 doors each, one trigger).
* "Remove" = mark FL_KILLME; the edict is freed at the end of the frame.
  Removed entities are gone for the rest of the map (they are not restored
  at round restart, see §8).
* Stock has no recursion guard. ReGameDLL adds one (128 levels) as a fix.
* Stock leaves pending `DelayedUse` helpers alive across a round restart
  (ReGameDLL removes them). So a delayed fire started just before round end
  still happens in the new round.

### 3.2 Use types

| Type | Meaning for the receiver |
|---|---|
| USE_OFF (0) | turn off; ignored if already off |
| USE_ON (1) | turn on; ignored if already on |
| USE_SET (2) | set to `value`; for on/off entities it acts like toggle |
| USE_TOGGLE (3) | flip |

The "should I toggle" rule used by lights and similar on/off entities:
toggle unless (`type == USE_ON` and currently on) or (`type == USE_OFF` and
currently off). Doors, buttons, breakables, multi_managers and trigger
relays **ignore** the use type entirely. Doors, buttons and triggers always
fire their own targets with USE_TOGGLE.

A player pressing +use sends `USE_SET` with value 1 (§3.7).

### 3.3 Master check

An entity with a `master` key is "locked" unless the first entity whose
targetname equals the master name has the MASTER capability
(`multisource`) and reports "triggered". If no such entity exists, the
check passes (unlocked). No stock map uses `master`; implement it as
"always unlocked" unless a custom map needs it. For completeness,
`multisource`: 0.1 s after spawn it collects every entity whose `target`
equals its name (plus multi_managers listing it), up to 32; each Use from
one of those flips that input's bit; it is "triggered" when all bits are
set; when it becomes triggered on a Use it fires its own target with
USE_TOGGLE and no activator.

### 3.4 multi_manager

* Keys: `wait` (ignored), and every other non-field key is
  `target name → delay` (float seconds). A suffix starting at `#` is cut
  off the name (`l2#1` → `l2`), which allows the same target twice.
  At most 16 entries; extra keys are dropped.
* At spawn: not solid, not networked (no model). The entries are sorted by
  delay ascending (stable for equal delays: bubble sort that swaps only
  when strictly smaller).
* Use (any type): if a run is in progress the Use is **ignored** (the use
  handler is cleared during a run). Otherwise:
  `activator = the activator`, `index = 0`, `start = now`, think now.
* Think:
  ```
  t = now - start
  while index < count and delay[index] <= t:
      fire_targets(name[index], activator, self, USE_TOGGLE); index += 1
  if index >= count: run finished, accept Use again
  else: think at start + delay[index]
  ```
* Spawnflag 1 (multithreaded): each Use runs in a fresh copy so overlapping
  runs are possible. No stock multi_manager sets it.
* Chains that loop forever exist (de_piranesi `snd1a` → `snd1b` at 135 s →
  `snd1a` at 2 s; de_torn ambience). They are started by `trigger_auto`.
* Stock round restart does **not** touch multi_managers; running loops just
  continue.

### 3.5 trigger_relay and trigger_auto

| | trigger_relay | trigger_auto |
|---|---|---|
| keys | `triggerstate`, `delay`, `killtarget`, `target` | `triggerstate`, `delay`, `target`, `globalstate` (unused) |
| triggerstate → use type | 0 → OFF, 2 → TOGGLE, anything else → ON | same |
| when it fires | on any Use (incoming type ignored) | once, 0.1 s after spawn |
| activator passed on | the relay itself | the trigger_auto itself |
| spawnflag 1 | remove self after firing | remove self after firing |

Stock maps: relays are delay chains (de_survivor explosions with
`triggerstate 2`), a re-trigger loop on cs_747, and one `killtarget` relay
on cs_assault (breaking a device kills the camera buttons). trigger_auto
starts ambience multi_managers (cs_747, de_piranesi, de_torn). Stock CS does
not re-fire trigger_auto at round restart (ReGameDLL does unless
spawnflag 2).

### 3.6 light (target of buttons and doors)

Only lights with a targetname survive spawn. Key `style` (int), `pattern`
(string), spawnflag 1 = starts off. Only styles ≥ 32 are switchable.

* Spawn and round restart: send the style's string to everyone:
  off → `"a"`, on → `pattern` if set, else `"m"`.
* Use: apply the "should toggle" rule (§3.2) with current state = on; if it
  toggles, send the new string (`"a"` or pattern/`"m"`) and flip the state.
* The wire message is `svc_lightstyle` (`byte 12, byte style, string`),
  reliable to all clients (see `signon.md` for the signon copy, which must
  carry the current strings).

### 3.7 Player +use

Done every player frame after movement, when IN_USE is held, pressed or
released:

1. Candidates: entities whose bounding box comes within 64 units of the
   player origin, that have IMPULSE_USE, CONTINUOUS_USE or ONOFF_USE.
2. For each: `dir = normalize(bmodel_centre − (origin + view_ofs))` with
   `bmodel_centre = absmin + size × 0.5`. Keep the one with the largest
   `dot(dir, forward(v_angle))`, which must be > 0.7. No wall check.
3. If found: on the press frame play `common/wpn_select.wav` on the player,
   CHAN_ITEM, volume 0.4, ATTN_NORM. Then if (held and CONTINUOUS) or
   (pressed and IMPULSE/ONOFF): `target.use(player, player, USE_SET, 1)`.
   On release with ONOFF: `use(player, player, USE_SET, 0)`.
4. If nothing found and use was just pressed: the "use empty" path (plays
   nothing relevant here).

Caps of the classes here: `func_door`/`func_door_rotating` have IMPULSE_USE
only with spawnflag 256 (USE_ONLY); `func_button`/`func_rot_button` have
IMPULSE_USE when they cannot take damage (`health` 0); `func_breakable`
none; `func_pushable` CONTINUOUS_USE.

### 3.8 trigger_multiple and trigger_once

Spawn:

* Not drawn (EF_NODRAW unless the `showtriggers` cvar is set),
  SOLID_TRIGGER, MOVETYPE_NONE, model = its brush.
* `wait` 0 → 0.2. trigger_once forces `wait = -1`.
* Keys used: `target`, `delay`, `killtarget`, `wait`, `message`, `master`.
  `sounds` and `style` (present in stock maps) are **ignored**.

Touch (dispatched by the engine, §5.4):

```
touch(other):
    accept if (other is a client and spawnflag 2 NOCLIENTS is clear)
           or (other is a monster and spawnflag 1)        # CS hostages have FL_MONSTER
           or (spawnflag 4 and other is func_pushable)
    if not accepted: return
    if self.nextthink > now: return                        # still in wait period
    if master locked: return
    self.activator = other
    use_targets(self, other, USE_TOGGLE)
    if message non-empty and other is a player:
        HudTextPro to that player: string message, byte 0
    if wait > 0: nextthink = now + wait (think does nothing but clears it)
    else: disable touch; remove self 0.1 s later       # trigger_once / wait -1
```

The "still waiting" test uses `nextthink > now`. A trigger_multiple with a
long `wait` (de_torn `360` with `delay 45`) is therefore silent for that
long, and stock does not reset it at round restart. Stock maps use
`message "Seems to be locked."` on cs_backalley (13 triggers).

---

## 4. Doors

### 4.1 Keys and spawnflags

| Key | Type | func_door | func_door_rotating |
|---|---|---|---|
| `angles` / `angle` | vec | move direction (§4.2) | starting angles (stock maps: `0 0 0`) |
| `speed` | float | units/s, 0 → 100 | degrees/s, 0 → 100 |
| `wait` | float | seconds open before closing; −1 = stay open | same |
| `lip` | float | subtracted from travel distance; negative = longer | ignored |
| `distance` | float | ignored | degrees to rotate |
| `dmg` | float | damage per blocked frame; **no default** (0 = none) | same |
| `movesnd` | int | moving sound index (§4.6) | same |
| `stopsnd` | int | arrival sound index | same |
| `locked_sound` / `unlocked_sound` | int | button sound index (§6.4) | same |
| `locked_sentence` / `unlocked_sentence` | int | sentence groups; all 0 in stock maps | same |
| `healthvalue` | int | HP given to the player who opens it | same |
| `delay`, `killtarget`, `target` | | fired at each end of travel (§4.4) | same |
| `targetname` | string | if set, touching does **not** open it | same |
| `netname` | string | "close target"; unused in stock maps | same |
| `health` | float | stored, **no effect** (doors cannot be shot open in CS) | same |
| `skin` | int | non-zero = `func_water` contents; unused for doors | |

| Spawnflag | Bit | func_door | func_door_rotating |
|---|---|---|---|
| START_OPEN | 1 | spawn at the open position; pos1/pos2 swapped | see §4.3 |
| REVERSE | 2 | — | negate the rotation axis |
| (DONT_LINK) | 4 | no code effect (de_nuke sets it) | |
| PASSABLE | 8 | SOLID_NOT (cs_747 curtains) | same |
| ONE_WAY | 16 | — | do not pick "away from activator" |
| TOGGLE / NO_AUTO_RETURN | 32 | waits at top for the next Use, which closes it | same |
| Z axis | 64 | — | rotate in roll (angle index 2) |
| X axis | 128 | — | rotate in pitch (angle index 0) |
| USE_ONLY | 256 | no touch; +use opens it | same |

(Rotating door default axis = yaw, angle index 1. The FGD calls bit 64
"X axis" and bit 128 "Y axis"; above is what the code does with them.)

Stock values seen: func_door spawnflags 4, 8, 12, 1, 36, 256, 297;
func_door_rotating 32, 146 (= REVERSE | ONE_WAY | X axis). `wait −1` is
common (de_storm, cs_siege elevator, de_torn jets). Negative lips are
common (−1, −12, −485, −504, −4096).

### 4.2 Spawn: func_door

```
movedir = forward(angles)            # angle -1/-2 were rewritten to pitch ∓90 (§2)
angles  = (0,0,0)
solid   = PASSABLE ? SOLID_NOT : SOLID_BSP
movetype = MOVETYPE_PUSH
set model (mins/maxs/size from the brush model), link
speed  = speed or 100
pos1 = origin                         # brush entities without an origin brush have origin (0,0,0)
travel = |movedir.x|*(size.x-2) + |movedir.y|*(size.y-2) + |movedir.z|*(size.z-2) - lip
pos2 = pos1 + movedir * travel
if START_OPEN: origin = pos2; swap(pos1, pos2)
state = AT_BOTTOM                     # "bottom" = pos1 = closed (or the spawn spot if START_OPEN)
touch = USE_ONLY ? none : door_touch
```

`forward` is the usual GoldSrc angle-to-vector (`pitch −90` → `+z`,
`pitch 90` → `−z`). `size` is `maxs − mins` of the brush model. The "−2"
compensates for the 1-unit padding compilers put around brush model bounds.

### 4.3 Spawn: func_door_rotating

```
axis = (0,1,0)                         # yaw
if spawnflags & 64:  axis = (0,0,1)    # roll
elif spawnflags & 128: axis = (1,0,0)  # pitch
if REVERSE: axis = -axis
angle1 = angles
angle2 = angles + axis * distance
solid  = PASSABLE ? SOLID_NOT : SOLID_BSP
movetype = MOVETYPE_PUSH; set model; link   # origin = hinge (origin brush)
speed = speed or 100
if START_OPEN: (not used by stock maps; stock code has a swap bug that
               leaves both endpoints at the closed angles)
state = AT_BOTTOM
touch = USE_ONLY ? none : door_touch
```

`movedir` holds the axis afterwards; it is used by the open-direction rule
(§4.5).

### 4.4 State machine

```
door_touch(other):
    if other.deadflag != alive: return
    if master locked: play locked sound (§4.6)       # no return here
    if targetname non-empty: play locked sound; return
    activator = other
    if door_activate(): touch = none                 # until it is back at the bottom

use(activator, caller, type, value):                 # from fire_targets or +use
    self.activator = activator
    if state == AT_BOTTOM or (NO_AUTO_RETURN and state == AT_TOP):
        door_activate()
    # Use while moving, or while open on a normal door, is ignored

door_activate():
    if master locked: return false
    if NO_AUTO_RETURN and state == AT_TOP: go_down()
    else:
        if activator is a player: give it healthvalue HP (normal heal rules)
        play unlocked sound (§4.6)
        go_up()
    return true

go_up():
    reversing = (state == GOING_DOWN)
    if not reversing and state is not GOING_UP/GOING_DOWN:
        emit movesnd on CHAN_STATIC, vol 1, ATTN_NORM
    state = GOING_UP; on_arrival = hit_top
    if rotating: angular_move(angle2 * open_sign(reversing), speed)   # §4.5
    else:        linear_move(pos2, speed)

hit_top():
    stop movesnd (CHAN_STATIC stop), emit stopsnd on CHAN_STATIC, vol 1, ATTN_NORM
    state = AT_TOP
    if NO_AUTO_RETURN: if not USE_ONLY: touch = door_touch
    else:
        if wait == -1: nextthink = never
        else: nextthink = ltime + wait; think = go_down
    if START_OPEN and netname: fire_targets(netname, activator, self, USE_TOGGLE)
    use_targets(self, activator, USE_TOGGLE)

go_down():
    reversing = (state == GOING_UP)
    if not reversing and state is not GOING_UP/GOING_DOWN:
        emit movesnd on CHAN_STATIC
    state = GOING_DOWN; on_arrival = hit_bottom
    if rotating: angular_move(angle1, speed) else: linear_move(pos1, speed)

hit_bottom():
    stop movesnd, emit stopsnd (CHAN_STATIC)
    state = AT_BOTTOM
    touch = USE_ONLY ? none : door_touch
    use_targets(self, activator, USE_TOGGLE)
    if not START_OPEN and netname: fire_targets(netname, ...)
```

Notes:

* Targets fire at **both** ends of travel (top and bottom), always as
  USE_TOGGLE, honouring the door's `delay`.
* A touch-opened door has no touch while open or moving; touching it does
  nothing until it is closed again.
* Touch comes from any entity that collides with it and has
  `deadflag == alive`: players, hostages, and also thrown grenades and
  dropped weapons (they have deadflag 0). **UNVERIFIED** whether grenades
  opening doors is visible in stock CS (the code says yes).
* "Linked" doors are simply several doors with the same targetname, all
  used by one fire_targets. Doors that only touch each other are not
  linked.

### 4.5 Rotating door: which way it opens

Only when the door has an activator, ONE_WAY is clear and the axis is yaw
(`movedir.y != 0`). Otherwise `sign = +1`. Work in 2D with the activator
origin `P`, the door origin `O` (hinge), and the door's world box
`lo = O + mins`, `hi = O + maxs`. Let `dx = P.x − O.x`, `dy = P.y − O.y`.
"`|dy| > |dx|`" below compares the values truncated to integers (stock).

```
sign = +1
if P.x < lo.x:
    if   P.y < lo.y: sign = (|dy|>|dx|) ? (dy<0 ? +1 : -1) : (dx>0 ? +1 : -1)
    elif P.y > hi.y: sign = (|dy|>|dx|) ? (dy<0 ? +1 : -1) : (dx<0 ? +1 : -1)
    else:            sign = dy<0 ? +1 : -1
elif P.x <= hi.x:
    if   P.y < lo.y: sign = dx>0 ? +1 : -1
    elif P.y > hi.y: sign = dx<0 ? +1 : -1
    # inside the box in x and y: stays +1
else:  # P.x > hi.x
    if   P.y < lo.y: sign = (|dy|>|dx|) ? (dy>0 ? +1 : -1) : (dx>0 ? +1 : -1)
    elif P.y > hi.y: sign = (|dy|>|dx|) ? (dy>0 ? +1 : -1) : (dx<0 ? +1 : -1)
    else:            sign = dy>0 ? +1 : -1
if reversing (was GOING_DOWN): sign = -sign
target angles = angle2 * sign          # the whole vector is scaled
```

With `angle1 = 0` (all stock rotating doors) this opens to `±distance`
around the hinge, away from the activator; a door that is blocked while
closing re-opens to the other side (away from the blocker side it swept
into). Closing always returns to `angle1`.

### 4.6 Door sounds

`movesnd` (looping sound while moving, CHAN_STATIC):

| index | sample |
|---|---|
| 0 | `common/null.wav` (silent; not precached) |
| 1..10 | `doors/doormove1.wav` .. `doors/doormove10.wav` |
| other | `common/null.wav` |

`stopsnd` (CHAN_STATIC on arrival):

| index | sample |
|---|---|
| 0 | `common/null.wav` |
| 1..8 | `doors/doorstop1.wav` .. `doors/doorstop8.wav` |
| other | `common/null.wav` |

Only the indices actually used by the map's doors are precached
(stock maps use movesnd 2,4,5,6,7,8,9,10 and stopsnd 1,3,4,5,6,8).
`common/null.wav` is emitted but never precached by the door; the engine
then has no index for it. **UNVERIFIED** whether the stock engine silently
drops such a sound or the sample is precached elsewhere (it is in the HL
precache list in practice: treat it as "send nothing").

Locked / unlocked sounds (`locked_sound`, `unlocked_sound`) use the button
sound table (§6.4), are precached only if non-zero, and play on CHAN_ITEM,
ATTN_NORM, volume 1 (0.25 if a sentence plays at the same time). Debounce:
after any lock/unlock sound, no further one from this door for **3 s**
(buttons: 0.5 s). Sentences (`locked_sentence` 1..9 → groups NA, ND, NF,
NFIRE, NCHEM, NRAD, NCON, NH, NG; `unlocked_sentence` 1..8 → EA, ED, EF,
EFIRE, ECHEM, ERAD, ECON, EH; 6 s debounce) are not used by stock maps.

All door sounds are entity sounds: `svc_sound` with the door's entity
index, origin = entity centre `origin + (mins+maxs)/2` (see
`cs-weapons.md` §1.3). Stopping = the same channel and sample with the
SND_STOP flag.

### 4.7 Blocked

Called by the engine every frame in which the door could not complete its
move because something would end up inside it (§5.2):

```
blocked(other):
    if dmg != 0: other.take_damage(inflictor = self, attacker = self, dmg, DMG_CRUSH)
    if now - last_blocked < 0.25: return
    last_blocked = now
    if wait >= 0:
        if state == GOING_DOWN: go_up() else: go_down()
    if targetname non-empty:
        for each other door d (func_door or func_door_rotating) with the same targetname:
            if d.wait >= 0:
                if d.velocity == self.velocity and d.avelocity == self.velocity:   # sic
                    linear doors: d.origin = self.origin; d.velocity = 0
                    rotating doors: d.angles = self.angles; d.avelocity = 0
                stop self's movesnd
                if d.state == GOING_DOWN: d.go_up() else: d.go_down()
```

* Damage is applied **every** blocked frame (as_oilrig elevator `dmg 200`
  kills instantly); the reversal is throttled to once per 0.25 s.
  **UNVERIFIED** that the 0.25 s throttle exists in the stock DLL.
* `wait −1` doors never reverse: they keep pushing (and damaging, if `dmg`)
  until the blocker dies or moves.
* The comparison of a partner's `avelocity` with this door's `velocity` is
  a stock quirk; keep it for identical behaviour. Partners that already
  reversed are reversed again.

### 4.8 Linear and angular moves

```
linear_move(dest, speed):
    final = dest
    if dest == origin: move_done(); return
    delta = dest - origin
    t = |delta| / speed
    nextthink = ltime + t; think = move_done
    velocity = delta / t

move_done():                     # linear
    set origin = final (relink); velocity = 0; nextthink = never (-1)
    on_arrival()

angular_move(dest, speed):       # same, on angles / avelocity
    final_angle = dest
    if angles == dest: done now
    delta = dest - angles; t = |delta| / speed
    nextthink = ltime + t; avelocity = delta / t
on done: angles = final_angle; avelocity = 0; nextthink = never; on_arrival()
```

Durations: a 64-unit door at speed 100 travels 0.64 s; a 90° rotating door
at 100°/s takes 0.9 s. `wait` counts from arrival at the top, in ltime.

---

## 5. Engine side: MOVETYPE_PUSH

### 5.1 Local time and think

Each MOVETYPE_PUSH entity has `ltime`, starting at 0 when spawned. Its
`nextthink` is in ltime, not server time. Pushers are simulated once per
server frame in entity-index order (players are skipped in this loop; they
move in their usercmds):

```
physics_pusher(ent, frametime):
    old = ent.ltime
    if ent.nextthink < old + frametime:
        movetime = max(0, ent.nextthink - old)    # stop exactly at the think time
    else:
        movetime = frametime
    if movetime != 0:
        if avelocity != 0:
            if velocity != 0:
                if push_rotate(ent, movetime):
                    saved = ent.ltime; ent.ltime = old
                    push_move(ent, movetime)
                    ent.ltime = max(ent.ltime, saved)
            else: push_rotate(ent, movetime)
        else: push_move(ent, movetime)            # also advances ltime when velocity is 0
    wrap each angle outside ±3600 with fmod(angle, 3600)
    if ent.nextthink > old and ent.nextthink <= ent.ltime:
        ent.nextthink = 0; run ent.think (game time = now)
```

`nextthink` = −1 or 0 never fires. `ltime` advances by `movetime` per frame
even while the entity is still, and is rolled back when a move is blocked,
so a blocked door's arrival is postponed. Breakables and buttons are pushers
too, so their thinks are in ltime.

### 5.2 Linear push (push_move)

```
push_move(p, dt):
    if p.velocity == 0: p.ltime += dt; return
    move = p.velocity * dt
    box  = (p.absmin + move, p.absmax + move)
    saved = p.origin
    p.origin += move; p.ltime += dt; relink p (no trigger touches)
    if p.solid == SOLID_NOT: return
    for each entity c in index order, except movetypes PUSH, NONE, FOLLOW, NOCLIP:
        riding = (c has FL_ONGROUND and c.groundentity == p)
        if not riding:
            if c's abs box does not overlap box: continue
            if c is not stuck in solid at its current position: continue
        if c.movetype != WALK: clear FL_ONGROUND on c
        remember c and its origin
        p.solid = NOT; trace-move c by `move` (stops at walls, runs touches); p.solid = BSP
        if c is still stuck:
            if c.mins.x == c.maxs.x: continue                      # point entity
            if c.solid is NOT or TRIGGER: flatten c's box (mins.xy=maxs.xy=0, maxs.z=mins.z); continue
            put c back; p.origin = saved; relink; p.ltime -= dt
            call p.blocked(c)
            put back every entity moved so far
            return
```

"Stuck" = the entity's hull at its origin is in solid against everything
(world and solid entities). A player riding an elevator is moved with it
even when not touching after the move; a player in the way is pushed if
there is room, otherwise the door is blocked.

### 5.3 Rotating push (push_rotate)

Same structure on angles:

```
amove = avelocity * dt
F,R,U = angle vectors of the old angles; angles += amove; F',R',U' = transposed vectors of the new angles
for each candidate c (same filters; overlap test uses the pusher's current abs box):
    rel = c.origin - p.origin          (PUSHSTEP: box centre - p.origin)
    local = (dot(F,rel), -dot(R,rel), dot(U,rel))
    new_rel = (dot(F',local), dot(R',local), dot(U',local))
    trace-move c by new_rel - rel
    if c is not PUSHSTEP:
        if c is a client: c.fixangle = 2; c.avelocity.yaw += amove.yaw
        else: c.angles.yaw += amove.yaw
    blocked handling as in §5.2, restoring angles; clients get avelocity.yaw = 0, others angles.yaw -= amove.yaw
```

A client with `fixangle == 2` receives `svc_addangle` (38) followed by a
hires angle (`short` = `yaw × 65536 / 360`) of the accumulated
`avelocity.yaw`, written before its clientdata; then `avelocity.yaw = 0`,
`fixangle = 0`. So a player standing on a turning brush is turned with it.

### 5.4 Touch dispatch

* **Triggers** (`trigger_multiple`, buy zones...): after a player's usercmd
  the player is relinked with touches: for each SOLID_TRIGGER entity whose
  abs box overlaps the player's, and (for brush triggers) whose brush hull
  for the player's size contains the player origin, call
  `trigger.touch(player)`.
* **Solid entities** (doors, buttons, breakables, pushables): each physent
  the player's pmove collided with (the pmove touch list, `pmove.md`)
  gives one impact: `entity.touch(player)` if the entity is not SOLID_NOT,
  then `player.touch(entity)` if the player is not SOLID_NOT. Pushed
  entities and tossed objects get the same from the engine's trace-move.
* Standing still on top of something does not produce pmove impacts.
  **UNVERIFIED** how often a player standing on a PRESSURE breakable
  (§7.2) generates touches in stock (probably via the small downward
  ground move each frame).

---

## 6. Buttons

### 6.1 Keys and spawnflags

| Key | func_button | func_rot_button |
|---|---|---|
| `angles`/`angle` | press direction | starting angles |
| `speed` | 0 → 40 | 0 → 40 (degrees/s) |
| `wait` | 0 → 1; −1 = stay pressed | same |
| `lip` | 0 → 4 | ignored |
| `distance` | ignored | degrees |
| `sounds` | press sound index (§6.4) | same |
| `health` | > 0: can only be shot | same |
| `target`, `delay`, `killtarget` | fired when fully pressed (§6.2) | same |
| `locked_sound`, `unlocked_sound` | for master-locked buttons | not precached (stock) |
| `changetarget` | unused | |

| Spawnflag | Bit | func_button | func_rot_button |
|---|---|---|---|
| DONT_MOVE | 1 | pos2 = pos1 | NOT_SOLID (SOLID_NOT) |
| REVERSE | 2 | — | negate axis |
| TOGGLE | 32 | stays in until used again | same |
| SPARK_IF_OFF | 64 | spark while out (§6.3) | Z axis (roll) — same bit |
| X axis | 128 | — | pitch axis |
| TOUCH_ACTIVATES | 256 | touch by a player presses it (otherwise +use) | same |

Stock values: func_button 33 (DONT_MOVE | TOGGLE; camera buttons), 1, 257,
256, 97 (cs_estate light switch: DONT_MOVE | TOGGLE | SPARK_IF_OFF);
func_rot_button 97 on cs_militia (NOT_SOLID | TOGGLE | Z axis).

### 6.2 Behaviour

Spawn (func_button): MOVETYPE_PUSH, SOLID_BSP, model, `movedir` from angles
(angles then zeroed), `pos1 = origin`, `pos2 = pos1 + movedir × travel`
with the door formula (§4.2) and the lip default 4; if `|pos2−pos1| < 1` or
DONT_MOVE, `pos2 = pos1`. `stay_pushed = (wait == −1)`. `takedamage` on if
`health > 0`. Touch only with spawnflag 256; otherwise +use only. Rotating
button: `angle1 = angles`, `angle2 = angles + axis × distance` (axis as for
rotating doors, bits 64/128/2).

```
use(activator):                         # +use (USE_SET) or fire_targets
    if state is GOING_UP or GOING_DOWN: return
    self.activator = activator
    if state == AT_TOP:
        if not stay_pushed and TOGGLE:
            emit press sound (CHAN_VOICE, vol 1, ATTN_NORM); return_out()
    else: activate()

touch(other):                           # only with spawnflag 256
    if other is not a player: return
    code = response():
        moving, or (AT_TOP and not stay_pushed and not TOGGLE) → nothing
        AT_TOP and TOGGLE and not stay_pushed → return
        AT_BOTTOM → activate
    if nothing: return
    if master locked: locked sound; return
    touch = none
    return:   press sound; use_targets(activator, USE_TOGGLE); return_out()
    activate: activate()

take_damage(attacker, ...):             # only if health > 0
    same `response()`; touch = none; activator = attacker
    return → press sound; if not TOGGLE: use_targets; return_out()
    activate → activate()
    # any damage amount counts; health is not reduced

activate():
    emit press sound (CHAN_VOICE)
    if master locked: locked sound; return
    unlocked sound
    state = GOING_UP; on_arrival = trigger_and_wait
    move to pos2 (angle2 for rot buttons) at speed      # DONT_MOVE: arrives at once

trigger_and_wait():
    if master locked: return
    state = AT_TOP
    if stay_pushed or TOGGLE: touch = (256 ? button_touch : none)
    else: nextthink = ltime + wait; think = return_out
    frame = 1                           # pressed texture
    use_targets(activator, USE_TOGGLE)

return_out():
    state = GOING_DOWN; on_arrival = back_home
    move to pos1 (angle1); frame = 0

back_home():
    state = AT_BOTTOM
    if TOGGLE: use_targets(activator, USE_TOGGLE)        # toggle buttons fire again when released
    for each entity named `target` that is a multisource: use it (activator, USE_TOGGLE)
    touch = (256 ? button_touch : none)
    if SPARK_IF_OFF: think = spark at now + 0.5
```

`frame = 1` makes the client draw the `+A` alternate textures of the
button's brush faces (the `frame` field of entity_state, §9).

Toggle buttons therefore fire their targets twice per cycle: on press and on
release. cs_assault/cs_militia camera buttons rely on this (first use turns
the camera view on, second turns it off).

### 6.3 Sparking buttons

With SPARK_IF_OFF (func_button only): at spawn and after each return home,
think `spark` 0.5 s later; `spark` re-schedules itself `0.1 + random(0,1.5)`
s later and does:

* `TE_SPARKS` (MSG_PVS) at `mins + size × 0.5` (local mins; equals the world
  centre for origin-less brushes),
* one of `buttons/spark1..6.wav` (uniform), CHAN_VOICE,
  volume `random(0.25, 0.75) × 0.4`, ATTN_NORM.

Spark think times are in ltime terms although scheduled from `now`
(**UNVERIFIED** offset effects). With DONT_MOVE the activate path does not
replace the think, so the cs_estate switch keeps sparking while switched
on (**UNVERIFIED** in game).

### 6.4 Button sound table

Used for `sounds` and for every `locked_sound`/`unlocked_sound`:

| index | sample | index | sample |
|---|---|---|---|
| 0 | `common/null.wav` | 12 | `buttons/latchlocked1.wav` |
| 1..11 | `buttons/button1.wav` .. `buttons/button11.wav` | 13 | `buttons/latchunlocked1.wav` |
| 14 | `buttons/lightswitch2.wav` | 21..25 | `buttons/lever1.wav` .. `buttons/lever5.wav` |
| anything else | `buttons/button9.wav` | | |

The button precaches its `sounds` sample always (even index 0's null.wav)
and lock samples when non-zero. Stock usage: `sounds` 0, 5, 9, 14, 24;
locked 8, 11, 12; unlocked 3, 13.

---

## 7. func_breakable

### 7.1 Keys

| Key | Meaning |
|---|---|
| `health` | hit points (entity field). Stock: 1 (116×), 10, 15, 25, 50, ..., 50000 |
| `material` | 0..9 (§7.4); out of range → wood. **Missing key = 0 = glass** (86 stock breakables) |
| `explosion` | `"directed"` → directed, anything else (incl. the `0`/`1` maps actually use) → random. So stock gibs always get zero base velocity |
| `gibmodel` | overrides the material gib model (stock: `models/metalplategibs_green.mdl`, `models/mil_crategibs.mdl`, `models/w_ak47.mdl`) |
| `spawnobject` | 1..31 → item classname to spawn on break (HL items + a few CS weapons). All stock maps: 0 |
| `explodemagnitude` | > 0: create an `env_explosion` of that magnitude on break (39 stock breakables; 40..300) |
| `delay`, `target`, `killtarget` | fired on break |
| `lip`, `shards`, `deadmodel` | accepted and ignored |

Spawnflags: 1 ONLY_TRIGGER (cannot be damaged or touched; 103 stock
entities), 2 TOUCH (break by running into it; 1 stock), 4 PRESSURE (break
by standing on it; 7 stock, de_survivor), 256 instant break with a crowbar
(club damage; irrelevant in CS: the knife is not DMG_CLUB).

Material distribution in stock maps (missing key counted as glass): glass
104, wood 149, metal 54, rocks 17, cinder block 14, computer 5, flesh 4,
ceiling tile 4, unbreakable glass 3.

### 7.2 Spawn and how it takes damage

Spawn: precache (§7.4), `takedamage = ONLY_TRIGGER ? no : yes`, remember
`spawn_health = health`, SOLID_BSP, MOVETYPE_PUSH, `saved_yaw = angles.yaw`,
`angles.yaw = 0`, set model. Touch handler on unless ONLY_TRIGGER. Unbreakable
glass with a non-normal render mode gets FL_WORLDBRUSH. Glass sets
`playerclass = 1`, but `playerclass` is not in the CS entity delta, so
nothing reaches the client.

```
take_damage(inflictor, attacker, amount, type):
    attack_dir = normalize(inflictor.origin - (absmin + size*0.5))
    if material == unbreakable glass: return
    if type & DMG_CLUB: amount *= 2
    if type & DMG_POISON: amount *= 0.1
    health -= amount
    if health <= 0:
        takedamage = no; deadflag = dead; effects = EF_NODRAW     # stock: set before die()
        die()
        if delay == 0: delay = 0.1          # permanent change, see §8.2
        nextthink = ltime + delay           # think is none; harmless
        return
    damage_sound()

trace_attack (bullets, knife), before take_damage, 50% of hits:
    computer: TE_SPARKS at the hit point + buttons/spark5 or spark6.wav,
              CHAN_VOICE, vol random(0.7,1.0), ATTN_NORM
    unbreakable glass: TE_ARMOR_RICOCHET at the hit point, byte scale = int(random(0.5,1.5)*10)
```

Damage sources in CS:

* **Bullets**: every bullet that hits the brush applies its (range- and
  penetration-reduced) damage as DMG_BULLET (`cs-weapons.md` §4.4). Most
  glass (health 1..25) breaks to one or a few bullets.
* **Knife**: DMG_BULLET | DMG_NEVERGIB, not DMG_CLUB, so no doubling.
  Damage as in `cs-weapons.md` §4.8.
* **HE grenade**: the stock radius damage measures distance to the
  entity's `origin`, which is (0,0,0) for an origin-less brush, so HE
  normally does **nothing** to breakables (ReGameDLL adds a fix that uses
  the box centre). A thrown grenade (any type) **touching** a breakable
  whose render mode is not normal (i.e. glass) breaks it outright (§7.3).
* **C4 / env_explosion**: same radius rule (origin-based); practically
  only matters for breakables whose origin is set.
* **Use** (fired as a target): breaks it at once if breakable, regardless
  of health and ONLY_TRIGGER.

Damage sound (`damage_sound`): pitch 100 with probability 2/3, else
`95 + random(0..34)`; volume `random(0.75, 1.0)`; CHAN_VOICE, ATTN_NORM;
sample uniform from the material's damage list (§7.4). Stock computer
material uses the metal list half of the time.

### 7.3 Touch

```
touch(other):
    if other is not a player or the breakable is unbreakable glass:
        if render mode is normal or other.classname != "grenade": return
        angles.yaw = saved_yaw; attack_dir = forward(angles)
        takedamage = no; deadflag = dead; effects = EF_NODRAW
        die()
        # falls through to the checks below with other = the grenade
    if TOUCH flag:
        dmg = |other.velocity| * 0.01
        if dmg >= health:
            touch = none
            take_damage(other, other, dmg, DMG_CRUSH)
            other.take_damage(self, self, dmg / 4, DMG_SLASH)
    if PRESSURE flag and other.absmin.z >= self.maxs.z - 2:
        damage_sound()
        think = die; touch = none
        nextthink = ltime + (delay or 0.1)     # stock does not set EF_NODRAW on this path
```

Running speed 250 gives 2.5 damage, so TOUCH breakables need health ≤ 2.5
to be run through at normal speed.

### 7.4 Material table

| # | material | gib model | break sounds (pick 1 of 2) | damage sounds | TE flag |
|---|---|---|---|---|---|
| 0 | glass | `models/glassgibs.mdl` | `debris/bustglass1/2.wav` | `debris/glass1..3.wav` | 0x01 GLASS |
| 1 | wood | `models/woodgibs.mdl` | `debris/bustcrate1/2.wav` | `debris/wood1..3.wav` | 0x08 WOOD |
| 2 | metal | `models/metalplategibs.mdl` | `debris/bustmetal1/2.wav` | stock: `debris/metal1.wav`, `metal3.wav` (2 entries) | 0x02 METAL |
| 3 | flesh | `models/fleshgibs.mdl` | `debris/bustflesh1/2.wav` | `debris/flesh1,2,3,5,6,7.wav` | 0x04 FLESH |
| 4 | cinder block | `models/cindergibs.mdl` | `debris/bustconcrete1/2.wav` | `debris/concrete1..3.wav` | 0x40 CONCRETE |
| 5 | ceiling tile | `models/ceilinggibs.mdl` | `debris/bustceiling.wav` (only) | none | 0 |
| 6 | computer | `models/computergibs.mdl` | `debris/bustmetal1/2.wav` | `debris/glass1..3.wav` (or metal list 50%) | 0x02 METAL |
| 7 | unbreakable glass | `models/glassgibs.mdl` | (never breaks by damage) | none (returns before) | — |
| 8 | rocks | `models/rockgibs.mdl` | `debris/bustconcrete1/2.wav` | `debris/concrete1..3.wav` | 0x40 CONCRETE |
| 9 | none | none (unless `gibmodel`) | none | none | 0 |

Precache per breakable: the gib model (or `gibmodel`), both break sounds,
the material's sound list (glass list for glass/computer/unbreakable glass;
wood, metal (all 3), flesh (6), concrete (3) for cinder/rocks), and for
computer also `buttons/spark5.wav`, `buttons/spark6.wav`. All these files
are in `valve/`.

### 7.5 Break (die)

```
die():
    pitch = 95 + random(0..29); if 97 < pitch < 103: pitch = 100
    vol = min(1, random(0.85, 1.0) + |trunc(health)| / 100)
    emit the material break sound, CHAN_VOICE, vol, ATTN_NORM, pitch
    vel = (explosion == directed) ? attack_dir * 200 : (0,0,0)
    spot = origin + (mins + maxs) / 2
    TE_BREAKMODEL to MSG_PVS at spot (§7.6)
    for each entity with FL_ONGROUND whose box touches
        (absmin.x, absmin.y, absmax.z) .. (absmax.x, absmax.y, absmax.z + 8):
        clear FL_ONGROUND, groundentity = none
    solid = SOLID_NOT
    use_targets(self, activator = none, USE_TOGGLE)
    think = none; nextthink = ltime + 0.1
    if spawnobject: create it at the brush centre, owner = self
    if explodemagnitude > 0: env_explosion at the abs-box centre (§7.7)
```

The entity is **not** removed. It stays in the edict list as SOLID_NOT with
EF_NODRAW, so it stops being sent (§9.1) and stops colliding, and the round
restart can bring it back.

### 7.6 TE_BREAKMODEL (108) layout

| # | type | value |
|---|---|---|
| 1 | byte | 108 |
| 2–4 | coord ×3 | centre `spot` |
| 5–7 | coord ×3 | size `maxs − mins` |
| 8–10 | coord ×3 | base velocity (0,0,0 in stock maps) |
| 11 | byte | random spread / 10 → **10** (client: ±100 units/s on x,y, 0..100 on z) |
| 12 | short | gib model precache index |
| 13 | byte | count → **0** = client decides |
| 14 | byte | life × 10 → **25** (2.5 s; client adds 0..1 s) |
| 15 | byte | flags (material TE flag, §7.4) |

`coord` is the byte-mode coord (`short value × 8`, `signon.md`). Client
side, for reference: count 0 becomes
`(sx·sy + sy·sz + sz·sx) / (3 × 12 × 12)`, capped at 100; each piece is
placed at a random point inside the box (32 tries to avoid solid), has
world collision, slow gravity, fade-out, 200/256 chance of tumbling;
glass (or flag 0x20) pieces are drawn additive-transparent at 128; the
material bits pick the client-side impact sounds. A model index of 0 (no
gib model) is ignored by the client.

### 7.7 Explosion on break (brief)

`explodemagnitude M > 0`: spawn `env_explosion` at the breakable's abs-box
centre with `iMagnitude = M`, damage enabled, and trigger it immediately:
trace 40 units down from 8 units above; if it hits, pull the point out of
the surface by `(M − 24) × 0.6` along the normal; scorch decal
(`{scorch1`/`{scorch2`, 50/50); `TE_EXPLOSION` (MSG_PAS) with the fireball
sprite, scale byte `max(10, int((M − 50) × 0.6))`, framerate 15, flags 0;
radius damage `M`, DMG_BLAST: if `M > 80` the radius is `M × 3.5` with the
linear origin-distance rule of `cs-grenades-c4.md` §3.2; otherwise the
alternative rule with radius `M × random(3.5, 4.5)` (applied to everything
with takedamage); 0..3
spark showers; 0.3 s later `TE_SMOKE` (smoke sprite, same scale, framerate
12); then the helper removes itself. **UNVERIFIED** the details of the
`M ≤ 80` damage rule (not used by CS grenades, not specified here).

### 7.8 func_pushable (brief)

Only cs_havana (7, `size 3`, health 1) and cs_estate (1, breakable flag 128,
material wood, health 50). MOVETYPE_PUSHSTEP, SOLID_BBOX, FL_FLOAT;
`size` key: 0 → ±8 cube, 1 → player hull, 2 → 2× duck hull, 3 → duck hull
(−16,−16,−18)..(16,16,18); `friction` key → `max_speed = 400 − min(friction,
399)` (stock 50 → 350); `buoyancy` scaled by the box cross-section into
`skin`. Lifted 1 unit at spawn. Touch by a player who holds +forward or
+use and is on the ground adds the player's horizontal velocity to the
box (×1; ×0.1 in water when airborne; ×0.25 for non-players), capped at
`max_speed`, and in stock **sets the player's horizontal velocity to the
box's**. Push sounds `debris/pushbox1..3.wav`, CHAN_WEAPON, vol 0.5, at most
every 0.7 s. +use (continuous) pulls it the same way without the cap.
Spawnflag 128 makes it a breakable too (all §7 rules). The stock round
restart does not reset pushables.

---

## 8. Round restart

### 8.1 What the stock DLL resets

During Restart Round (`cs-gamerules.md` §3.4), after all players have been
respawned and before the C4 is handed out, the map clean-up runs. In order,
for every entity of each class, its restart routine is called:

1. `cycler_sprite`
2. `light` (back to its spawn on/off state, lightstyle re-sent, §3.6)
3. `func_breakable` (§8.2)
4. `func_door` (§8.3)
5. `func_water`
6. `func_door_rotating` (§8.3)
7. `func_tracktrain`, `func_vehicle`, `func_train`
8. `armoury_entity`, `ambient_generic`, `env_sprite`

Then: remove all `grenade` entities (thrown grenades and the planted C4),
remove `item_thighpack` (defuse kits on the ground), remove dropped guns,
and send the global "reset decals" event.

**Not** reset in stock (all of these are reset only by ReGameDLL fixes):
`func_button`, `func_rot_button`, `trigger_multiple`, `trigger_once`,
`multi_manager`, `multisource`, `trigger_auto`, `trigger_hurt`,
`env_render`, `env_spark`, `func_pushable`, pending `DelayedUse` helpers,
items created by `spawnobject`. Entities removed by `killtarget` or
`trigger_once` stay removed until the map changes.

### 8.2 Breakable restart

```
solid = SOLID_BSP; movetype = MOVETYPE_PUSH; deadflag = alive
takedamage = ONLY_TRIGGER ? no : yes
health = spawn_health
effects &= ~EF_NODRAW
saved_yaw = angles.yaw; angles.yaw = 0
set model again (relinks, restores size)
touch = ONLY_TRIGGER ? none : break_touch
unbreakable glass with non-normal render: FL_WORLDBRUSH
```

Not restored: `delay` (after the first damage-break it is 0.1 if it was 0,
so later breaks fire their targets 0.1 s late), render values changed by
`env_render`, items from `spawnobject`. The client sees the entity re-appear
in the next packet (delta from its baseline, §9.1).

### 8.3 Door restart

```
func_door:
    movedir recomputed from angles (now 0,0,0 → (1,0,0); unused afterwards)
    state = AT_BOTTOM
    go_down()          # see §4.4
    touch = USE_ONLY ? none : door_touch

func_door_rotating:
    axis recomputed (bits 64/128, REVERSE), speed default
    START_OPEN handling (stock swap bug, not used by stock maps)
    state = AT_BOTTOM
    go_down()
```

Because the state is forced to AT_BOTTOM before `go_down()`:

* The moving sound is emitted (CHAN_STATIC) for every door, even closed
  ones.
* A door already at `pos1`/`angle1` arrives at once: `hit_bottom` runs in
  the same call, which stops the moving sound, plays the stop sound,
  re-enables touch and **fires the door's targets** (USE_TOGGLE). Maps rely
  on this: de_piranesi's door targets `roundreseter`, a multi_manager that
  restores `env_render` state every round.
* An open or moving door slides back to closed at its normal speed (not
  teleported). It fires its targets when it gets there.
* cs_estate's switch door (spawnflags 297, `target upstairs`, lights) also
  fires on every restart, after the lights were reset (lights come first
  in the order), which can flip them. **UNVERIFIED** in game.

**UNVERIFIED**: whether the stock client actually hears the start/stop
sounds of every door at each round start (they are sent; most stock doors
use movesnd 0 = null).

---

## 9. Networking and prediction

### 9.1 What is sent

Doors, buttons and breakables are ordinary packet entities. Per client per
frame the game's "add to full pack" decides and fills the state:

* **Skipped** if `effects` has EF_NODRAW (broken breakables), if there is
  no model, or if not in the client's PVS (`signon.md`). Not sending it in
  a delta packet removes it on the client.
* Fields filled (entity_state, the CS `delta.lst` entity_state_t): `origin`,
  `angles`, `mins`, `maxs` (the brush model bounds; must be non-zero, the
  client ignores physents with zero bounds), `modelindex` (`*N` submodel),
  `solid` (4 for SOLID_BSP, 0 for passable doors), `movetype` (7),
  `frame` (buttons: 0/1), `skin`, `effects`, `rendermode`, `renderamt`,
  `renderfx`, `rendercolor`, `scale`, `animtime` (= entity `animtime`
  rounded down to 1 ms; brushes leave it 0).
* **Not** sent: velocity, avelocity, ltime (entity_state has no such fields
  for non-players). The client does not extrapolate door motion.
* `origin` is a 16-bit signed field at 1/8 unit: range ±4095.875. A brush
  origin is an **offset** from where the brush was compiled, so a door that
  moves farther than 4096 units (de_torn jets, `lip −4096`, speed 1500+)
  overflows the field. **UNVERIFIED** what stock does (probably wraps); the
  jets are flyovers that end out of sight.
* Baseline: at signon the brush entity's spawn state (origin, angles,
  render values, model, solid, movetype). After that only deltas.

### 9.2 Client interpolation

The client keeps a short history of received positions per entity. For
brush models it time-stamps each update with the **message receive time**
(not `animtime`) and renders at `now − cl_interp` (default 0.1 s),
lerping origin and slerping angles between the two bracketing updates. So
a smoothly moving door only needs its current origin/angles every frame.
Interpolation is skipped for the brush the local player is standing on
while moving (it is drawn at its latest position, matching prediction).
(Xash3D behaviour; GoldSrc is assumed equivalent, **UNVERIFIED** in
detail.)

### 9.3 Movement prediction and the server's pmove

* **Server**: every SOLID_BSP brush (and SOLID_NOT ones with a model, for
  visibility traces only) near the player becomes a physent with its
  **current** origin and angles (`pmove.md` §physents). A rotated brush is
  traced in its local frame (the trace start/end are rotated by the
  physent angles). Broken breakables (SOLID_NOT) and passable doors are not
  collidable.
* **Client**: builds its physents from the **last received packet** (raw,
  not interpolated) origin/angles/mins/maxs/solid of each entity. A
  SOLID_NOT entity is not collidable (unless its skin is a ladder), nor an
  entity with zero bounds.
* There is **no basevelocity** from doors or plats. A player on a moving
  door is carried by the engine's push (§5.2) after its usercmd, outside
  pmove; the client sees the corrected origin in its clientdata and its
  prediction error is smoothed. Only `func_conveyor` (FL_CONVEYOR) feeds
  basevelocity (`pmove.md` step 5).
* `groundentity`: pmove reports the physent the player stands on; the
  server stores that edict as `groundentity` with FL_ONGROUND. This is what
  makes push_move carry riders (§5.2) and what the breakable clears when it
  breaks (§7.5).
* Rotating pushers turn riders through `svc_addangle` (§5.3).

### 9.4 Sounds and effects summary

| Event | Message | Channel / dest |
|---|---|---|
| door start moving | `svc_sound` movesnd | CHAN_STATIC, entity |
| door arrive | `svc_sound` stop movesnd, then stopsnd | CHAN_STATIC |
| door/button lock sounds | `svc_sound` | CHAN_ITEM |
| button press | `svc_sound` button sample | CHAN_VOICE |
| button sparks | TE_SPARKS + `svc_sound` | MSG_PVS / CHAN_VOICE |
| breakable hit | `svc_sound` damage sample | CHAN_VOICE |
| breakable break | `svc_sound` break sample + TE_BREAKMODEL | CHAN_VOICE / MSG_PVS |
| computer hit | TE_SPARKS + spark5/6 | MSG_PVS / CHAN_VOICE |
| unbreakable glass hit | TE_ARMOR_RICOCHET | MSG_PVS |
| trigger message | HudTextPro (74): string, byte 0 | to the activator |
| light switch | `svc_lightstyle` | all, reliable |

---

## 10. Resources to precache

Precache only what the map's entities need, computed from their keys at
spawn (same rules as the stock DLL, so model and sound indices line up with
what a stock server would send):

| Source | Files |
|---|---|
| door `movesnd` 1..10 | `doors/doormoveN.wav` |
| door `stopsnd` 1..8 | `doors/doorstopN.wav` |
| door/button `locked_sound`, `unlocked_sound` ≠ 0 | button table sample (§6.4) |
| button `sounds` (always) | button table sample (index 0 → `common/null.wav`) |
| button SPARK_IF_OFF | `buttons/spark1..6.wav` |
| breakable, per material | gib model, 2 break sounds, damage sound list (§7.4) |
| breakable computer | + `buttons/spark5.wav`, `buttons/spark6.wav` |
| breakable `gibmodel` | that model instead of the material gib model |
| breakable `explodemagnitude` > 0 | fireball and smoke sprites (already precached by the world: `sprites/zerogxplode.spr`, `sprites/steam1.spr`), scorch decals |
| func_pushable | `debris/pushbox1..3.wav` |
| player +use | `common/wpn_select.wav` (world precache) |

Brush models (`*1` .. `*N`) are precached by the engine from the BSP.
Sound files are in `valve/sound`, models in `valve/models`.

---

## 11. UNVERIFIED summary

1. The 0.25 s throttle on door reversal when blocked (§4.7) exists in
   ReGameDLL without a fix marker; not confirmed in the stock DLL.
2. Grenades and dropped weapons opening touch-doors (§4.4): follows from the
   code, not tested.
3. Whether `common/null.wav` (movesnd/stopsnd 0, button sounds 0) is
   precached and actually sent by a stock server, or dropped (§4.6).
4. Whether every door's start/stop sound is audible at each round restart
   (§8.3), and the cs_estate light-switch door flipping its lights at
   restart.
5. Stock PRESSURE breakables: the think path to `die()` does not set
   EF_NODRAW / takedamage in the reference; the broken entity might stay
   visible in stock. Recommended: set them in `die()` for all paths.
6. How often a player standing on a PRESSURE breakable produces touches
   (§5.4).
7. cs_estate's DONT_MOVE + SPARK_IF_OFF switch sparking while on (§6.3),
   and the ltime-vs-time offset of the spark think.
8. Origin field overflow for brushes moved more than 4096 units (de_torn
   jets, §9.1).
9. GoldSrc client brush interpolation details (receive-time stamps,
   no interpolation of the ridden brush) were taken from Xash3D (§9.2).
10. The `M ≤ 80` radius-damage variant of the breakable's `env_explosion`
    (§7.7), and that the origin-distance rule makes it harmless to most
    brushes.
11. Stock round restart order and the exact class list (§8.1) are from the
    non-fix branch of ReGameDLL; not compared with the stock binary.
