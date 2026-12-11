# CS 1.6 grenades and C4: what the server must do

This document covers the three grenades (HE, flashbang, smoke), the thrown
grenade entity, their detonation effects, and the bomb scenario (carrying,
planting, the planted bomb, defusing, explosion, round end). It builds on
`cs-weapons.md` (weapon prediction contract, events, `svc_sound`, buying,
dropping) and `cs-gamerules.md` (user message ids, rounds, money,
scoreboard). Vocabulary and wire types are the same as there.

Sources: facts were taken from ReGameDLL_CS (a reimplementation of the stock
`mp.dll`), ReHLDS (engine physics, sound and ambient-sound encoding, entity
search) and Xash3D FWGS (client-side temp entity parsing). Nothing here is
copied code. Where ReGameDLL differs from the stock DLL (`REGAMEDLL_FIXES` /
`REGAMEDLL_ADD`), the **stock** behaviour is given, because the stock client
predicts with it. Points that were not confirmed are marked **UNVERIFIED**.

Times written "+N s" are relative to the event being described. "now" is
server game time. Relative weapon timers (NPA = `m_flNextPrimaryAttack`,
NSA = `m_flNextSecondaryAttack`, TWI = `m_flTimeWeaponIdle`,
`m_flNextAttack`) count down per user command, as in `cs-weapons.md` §3.

---

## 0. Constants used below

| Name | Value |
|---|---|
| MOVETYPE_TOSS / MOVETYPE_BOUNCE | 6 / 10 |
| SOLID_NOT / SOLID_TRIGGER / SOLID_BBOX | 0 / 1 / 2 |
| EF_NODRAW | 0x80 |
| CHAN_WEAPON / CHAN_VOICE / CHAN_ITEM | 1 / 2 / 3 |
| ATTN_NONE / ATTN_NORM | 0 / 0.8 |
| DMG_BLAST | 0x40 (C4, flashbang) |
| DMG_EXPLOSION | 0x01000000 (HE) |
| `svc_temp_entity` | 23 |
| `svc_spawnstaticsound` | 29 |
| TE_EXPLOSION 3, TE_SMOKE 5, TE_SPARKS 9, TE_SPRITE 17, TE_GLOWSPRITE 23, TE_DECAL 104, TE_BUBBLES 113, TE_WORLDDECAL 116, TE_WORLDDECALHIGH 117, TE_DECALHIGH 118, TE_PLAYERATTACHMENT 124, TE_KILLPLAYERATTACHMENTS 125 | |
| TE_EXPLOSION flags | 0 none, 1 NOADDITIVE, 2 NODLIGHTS, 4 NOSOUND, 8 NOPARTICLES |

User message ids (our registration order, `signon.rs`): HudTextPro 74,
TextMsg 77, ScoreAttrib 84, ScreenShake 97 (6 bytes), ScreenFade 98
(10 bytes), AmmoX 99, SendAudio 100, StatusIcon 107, BarTime 108 (2 bytes),
BombDrop 120 (7 bytes), BombPickup 121 (0 bytes), Scenario 134 (variable),
ShowTimer 144 (0 bytes).

---

## 1. Grenade weapons (HE 4, flashbang 25, smoke 9)

### 1.1 Static data

| | weapon_hegrenade | weapon_flashbang | weapon_smokegrenade |
|---|---|---|---|
| weapon id | 4 | 25 | 9 |
| ammo name / ammo id | HEGrenade / 12 | Flashbang / 11 | SmokeGrenade / 13 |
| max carry | 1 | 2 | 1 |
| price | $300 | $200 | $300 |
| HUD slot / position (WeaponList) | 3 / 1 | 3 / 2 | 3 / 3 |
| item flags | 24 (LIMITINWORLD, EXHAUSTIBLE) | 24 | 24 |
| weight (auto-switch priority) | 2 | 1 | 1 |
| clip | −1 (no clip) | −1 | −1 |
| max speed (no shield / shield drawn) | 250 / 180 | 250 / 180 | 250 / 180 |
| view / player model | v_hegrenade / p_hegrenade | v_flashbang / p_flashbang | v_smokegrenade / p_smokegrenade |
| world (thrown) model | w_hegrenade | w_flashbang | w_smokegrenade |
| precached event | `events/createexplo.sc` (never played) | – | `events/createsmoke.sc` |
| player anim extension | `"grenade"` (`"shieldgren"` with shield) | same | same |

View model sequences (same for all three): 0 IDLE, 1 PULLPIN, 2 THROW,
3 DRAW.

Buying, max-carry checks and dropping are in `cs-weapons.md` §5 and §6.
Grenades cannot be dropped with the `drop` command.

### 1.2 Deploy and holster

* Deploy: `m_flReleaseThrow = −1`, max speed 250, shield-drawn state cleared.
  The common deploy sets the view/player models, plays DRAW (3) with
  skip-local, `m_flNextAttack = 0.75`, `TWI = 1.5`.
* A grenade weapon can be deployed only while its ammo count is non-zero.
* Holster: player `m_flNextAttack = 0.5`. If the ammo count is 0, the item
  is destroyed (removed from the inventory and from the `weapons` bitmask).
  Then `m_flStartThrow = 0`, `m_flReleaseThrow = −1`. Switching away with the
  pin pulled therefore cancels the throw; nothing is thrown.

### 1.3 Pin pull and throw state machine

Two per-weapon values drive everything:

* `m_flStartThrow`: absolute game time of the pin pull, 0 when idle.
* `m_flReleaseThrow`: −1 = idle; 0 = pin pulled, button still held;
  > 0 = absolute time at which the button was first seen released.

How the generic weapon frame calls in (stock order, see `cs-weapons.md`
§3.1): grenades have no secondary attack (without a shield), so IN_ATTACK2 is
ignored. If IN_ATTACK is held and NPA ≤ 0 and the player may shoot (not
freeze time, `m_bCanShoot`, not defusing), PrimaryAttack runs. If neither
attack button is held, WeaponIdle runs. While IN_ATTACK is held but NPA > 0,
nothing runs.

**PrimaryAttack** (while the button is held, every frame NPA ≤ 0):

* Ignored if the shield is drawn.
* If `m_flStartThrow == 0` and ammo > 0: `m_flReleaseThrow = 0`,
  `m_flStartThrow = now`, play PULLPIN (1) with skip-local, `TWI = 0.5`.
  NPA is not changed, so later calls while holding are no-ops.

**WeaponIdle** (button released):

1. If `m_flReleaseThrow == 0` and `m_flStartThrow != 0`: `m_flReleaseThrow =
   now`. (The smoke grenade only tests `m_flReleaseThrow == 0`; same effect.)
2. If `TWI > 0`: return. So the throw happens at the later of "button
   released" and "pin pull + 0.5 s", even if the button was tapped.
3. **Throw** (if `m_flStartThrow != 0`):
   1. Radio "Fire in the hole" (§1.6).
   2. Compute the throw (§1.4) and spawn the grenade (§2).
   3. Play THROW (2) with skip-local. Player model attack animation.
   4. `m_flStartThrow = 0`, `NPA = 0.5`, `TWI = 0.75`.
   5. Decrement the ammo count. If it is now ≤ 0: `TWI = NSA = NPA = 0.5`.
4. **After the throw** (`m_flStartThrow == 0`, `m_flReleaseThrow > 0`, run
   when TWI expires again):
   * HE and smoke: if ammo remains, play DRAW (3), `TWI = random 10..15`,
     `m_flReleaseThrow = −1`. If no ammo remains, retire the weapon.
   * **Flashbang: always retire**, even with a second flashbang left. The
     player is switched to their best other weapon. (Matches the reference;
     in-game confirmation **UNVERIFIED**.)
5. Otherwise, if ammo remains: idle anim. HE plays IDLE (0) and sets
   `TWI = random 10..15`. Flash and smoke roll `r = random 0..1`: if
   `r ≤ 0.75`, IDLE with `TWI = random 10..15`; else `TWI = 75/30 = 2.5 s`
   and the smoke grenade plays IDLE, while the stock flashbang passes the bit
   pattern of the float `r` as the sequence number (a stock bug; the client
   predicts its own idle anims with `cl_lw 1`, so this only touches
   `pev->weaponanim`). **UNVERIFIED** whether the stock client predicts the
   same garbage value.

**Retire**: clear `viewmodel` and `weaponmodel`, then switch to the
heaviest-weight other weapon the player can deploy. The switch holsters the
grenade (destroying it if the ammo is 0) and deploys the new weapon.

**Death with the pin pulled**: if a player dies while the active weapon is a
grenade, IN_ATTACK is held and its ammo is non-zero, a live grenade of that
type is spawned at the eye position (`origin + view_ofs`) with a 1.5 s fuse.
Its velocity vector is the player's **`angles`** vector used as a velocity (a
stock quirk: a few units per second, so it practically drops). The stock DLL
does not decrement the ammo here.

### 1.4 Throw direction, speed and spawn point

1. `a = v_angle + punchangle` (pitch positive = looking down).
2. Remap the pitch: if `a.pitch < 0`, `a.pitch = −10 + a.pitch × 80/90`;
   otherwise `a.pitch = −10 + a.pitch × 100/90`. Looking level gives −10
   (10° above the view).
3. `speed = (90 − a.pitch) × 6`, clamped to at most **750**.
   Examples: level view → 600; looking straight up → 1080 → 750; looking
   straight down → 0.
4. `forward` = forward vector of `a`.
5. Spawn point = `origin + view_ofs + forward × 16` (no wall check).
6. Velocity = `forward × speed + player velocity`.
7. Fuse argument 1.5 s for all three types.

### 1.5 Prediction contract for grenades

The stock client predicts the whole state machine above. Besides the generic
fields in `cs-weapons.md` §3.2–3.3, it needs:

| Field | Content for grenades |
|---|---|
| weapon_data `m_iId` | 4 / 25 / 9 |
| weapon_data `m_iClip` | −1 |
| weapon_data NPA / NSA / TWI | as above (relative, clamped at −0.001) |
| weapon_data `fuser2` | `m_flStartThrow` (absolute game time, 0 when idle) |
| weapon_data `fuser3` | `m_flReleaseThrow` (−1, 0 or absolute time) |
| clientdata `m_iId` | active weapon id |
| clientdata `vuser4.x` / `.y` | active weapon's ammo id (11/12/13, 14 for C4) / count. This is how the client sees the grenade count. |
| clientdata `m_flNextAttack` | 0.75 after deploy, 0.5 after holster |
| clientdata `iuser3` bit0 | must be clear during freeze time and while defusing, or the client predicts a pin pull the server refuses |
| clientdata `maxspeed` | 250 |
| clientdata `weapons` | bit cleared when the last grenade is destroyed |
| AmmoX (99) | `byte ammo_id, byte count` when the count changes (HUD) |

`fuser2`/`fuser3` are absolute times in a signed 22-bit field ×128, so they
overflow after about 16384 s of map time (**UNVERIFIED** what the client then
does).

### 1.6 "Fire in the hole" radio

At every throw (all three types) the thrower "radios" `%!MRAD_FIREINHOLE`
with text `#Fire_in_the_hole`. Dead throwers say nothing. Receivers: every
player on the same team (alive or dead), plus spectators in CHASE_LOCKED,
CHASE_FREE or IN_EYE mode whose target is a teammate of the thrower, minus
players with radio ignored. Each receiver gets, MSG_ONE:

1. SendAudio: `byte thrower_slot, string "%!MRAD_FIREINHOLE", short 100`.
2. TextMsg dest 5 (RADIO): params `"<thrower_slot>"` (as a string),
   `"#Game_radio"`, thrower name, `"#Fire_in_the_hole"`.
3. `svc_temp_entity` TE_PLAYERATTACHMENT: `byte 124, byte thrower_slot,
   coord 35` (height above the player origin), `short` model index of
   `sprites/radio.spr`, `short 15` (life ×10 = 1.5 s).

---

## 2. The thrown grenade entity

### 2.1 Spawn values

Classname `"grenade"`. Common spawn: MOVETYPE_BOUNCE, SOLID_BBOX, size
`(0,0,0)–(0,0,0)`, bounce counter 0. Then per type:

| | HE | Flashbang | Smoke |
|---|---|---|---|
| model | `models/w_hegrenade.mdl` | `models/w_flashbang.mdl` | `models/w_smokegrenade.mdl` |
| `pev->dmg` (also selects behaviour) | 100 | 35 | 35 |
| gravity | 0.55 | 0.5 | 0.5 |
| friction | 0.7 | 0.8 | 0.8 |
| elasticity (engine backoff = 2 − friction) | 1.3 | 1.2 | 1.2 |
| think | tumble, first at +0.1 s, then every 0.1 s | same | smoke tumble, same period |
| fuse `dmgtime` | now + 1.5 | now + 1.5 | now + 1.5 |
| team stored | thrower's team (used for friendly fire) | – | – |

All three: origin = spawn point, velocity = throw velocity,
`angles` = the thrower's entity `angles`, `owner` = thrower, `avelocity` not
set (0), `sequence` = random 3..6, `framerate` = 1. Touch = bounce touch.
With a fuse below 0.1 s (not used by the stock weapons) the first think is
immediate and the velocity is zeroed.

### 2.2 Physics (engine MOVETYPE_BOUNCE)

Per server frame of length `dt`:

1. Run the think if due.
2. If on the ground and velocity is zero, stop (and clear `avelocity`).
3. `velocity.z −= gravity × sv_gravity × dt`. Clamp each axis to
   `sv_maxvelocity`.
4. `angles += avelocity × dt` (stays constant for grenades).
5. Trace the move `velocity × dt` with the entity hull (a point). The
   thrower is ignored as `owner`. On a hit, the touch functions run first
   (§2.3), then the velocity is clipped against the plane with backoff
   `2 − friction` (components under 0.1 become 0).
6. If the hit plane's normal z > 0.7: if the remaining vertical speed is
   below `sv_gravity × dt`, set FL_ONGROUND, `velocity.z = 0` and the ground
   entity. If the speed squared is below 900 (speed < 30), set FL_ONGROUND
   and zero velocity and `avelocity`. Otherwise move again by
   `velocity × (1 − fraction) × dt × 0.9`.

### 2.3 Bounce touch

On every touch with another entity:

1. If the other entity is the thrower, ignore.
2. If it is a `func_breakable` with a non-normal render mode (glass):
   `velocity ×= −2`, return.
3. If FL_ONGROUND: `velocity ×= 0.8` (static friction) and `sequence = 1`.
4. Else: if the bounce counter < 5, play the bounce sound. If the counter
   ≥ 10, force FL_ONGROUND with ground entity = world and zero velocity.
   Increment the counter.
5. `framerate = |velocity| / 200`, then: above 1 → 1; below 0.5 → 0.

Bounce sound (`svc_sound`, CHAN_VOICE, volume 0.25, ATTN_NORM): if
`pev->dmg > 50` (HE), `weapons/he_bounce-1.wav`; otherwise a random one of
`weapons/grenade_hit1.wav`, `grenade_hit2.wav`, `grenade_hit3.wav`.

### 2.4 Tumble think (every 0.1 s)

HE and flashbang:

1. If the entity is outside the world (any origin axis ≥ 4096 or ≤ −4096,
   or any velocity axis ≥ 2000 or ≤ −2000), remove it silently.
2. Advance the model animation (updates `frame` and `animtime`).
3. If `dmgtime ≤ now`: the **next** think will detonate (dmg ≤ 40 →
   flashbang detonation, otherwise HE detonation). Because the next think is
   0.1 s later, the effective fuse is about **1.6 s** (1.5 s plus one think
   period; float rounding can add one more period, **UNVERIFIED**).
4. If in water (`waterlevel != 0`): `velocity ×= 0.5`, `framerate = 0.2`.

Smoke grenade: the same, plus: if FL_ONGROUND, `velocity ×= 0.95` each
think; and the detonation is armed only when `dmgtime ≤ now` **and**
FL_ONGROUND. A smoke grenade still in the air (or bouncing) waits until it
lies or rolls on the ground.

Detonation trace (all types): trace a line from `origin + (0,0,8)` to
`origin + (0,0,−32)` (40 units down), ignoring monsters and the grenade
itself. The result (end point, plane normal, hit entity) feeds the effects
and decals.

### 2.5 Entity state on the wire

Normal `entity_state_t` from the usual pack rules (not a player):

| Field | Value |
|---|---|
| `modelindex` | the w_ model above |
| `movetype` | 10 (BOUNCE) |
| `solid` | 2 |
| `mins` / `maxs` | 0 |
| `origin`, `angles` | current (angles constant, the thrower's at throw time) |
| `sequence` | 3..6 at spawn, 1 after the first ground touch |
| `framerate` | 1 at spawn, then from the bounce rule (0, 0.5..1), 0.2 in water |
| `frame`, `animtime` | from the animation advance in the think (`animtime` rounded down to 1 ms) |
| `owner` | thrower slot (1..32) |
| `effects` | 0 while flying. EF_NODRAW after detonation, which removes it from the packet. |
| `eflags` | EFLAG_SLERP (1) once the velocity is zero |

Velocity, gravity and friction are not sent for non-player entities. The
client interpolates the origin from snapshots.

---

## 3. HE explosion

### 3.1 Order of operations

On detonation (DMG_EXPLOSION):

1. Model cleared (invisible), `solid = SOLID_NOT`, `takedamage = 0`.
2. If the detonation trace hit something: move the origin to
   `end + normal × (dmg − 24) × 0.6` = `end + normal × 45.6`.
3. Two TE_EXPLOSION messages, MSG_PAS from the origin (§3.4).
4. Clear `owner` (so traces do not skip the thrower) and apply radius damage
   (§3.2) with inflictor = grenade, attacker = thrower.
5. Scorch decal: 50 % `{scorch1`, 50 % `{scorch2` (§3.5).
6. Sound: random `weapons/debris1.wav`, `debris2.wav` or `debris3.wav`,
   CHAN_VOICE, volume 0.55, ATTN_NORM.
7. EF_NODRAW, velocity 0, think "smoke" at +0.55 s.
8. Sparks: 0..3 spark showers (§3.6). The HE has no water check here.
9. At +0.55 s: if the origin is in water, TE_BUBBLES (§3.4); otherwise one
   TE_SMOKE, MSG_PVS. Then the entity is removed.

`weapons/hegrenade-1.wav`, `hegrenade-2.wav`, `pinpull.wav` and the
`createexplo.sc` event are precached but never played by the server. The
bang comes from the client: a TE_EXPLOSION without the NOSOUND flag plays a
random explosion sample client-side (`weapons/explode3..5.wav` in Half-Life,
**UNVERIFIED** for the CS client). Two TE_EXPLOSIONs means two bangs.

### 3.2 Radius damage

`dmg = 100`. Because `dmg > 80`, the stock radius rule is used with
`radius = dmg × 3.5 = 350`. (The other rule, for `dmg ≤ 80`, is not used by
CS grenades.)

1. `src = origin + (0,0,1)`. Note whether `src` is in water.
2. Candidates: every entity whose bounding box comes within 350 units of
   `src` (closest-point-of-box distance), in entity order, with
   `takedamage != 0`.
3. Skip it if `src` is in water and the entity has `waterlevel == 0`, or if
   `src` is not in water and the entity has `waterlevel == 3`.
4. **No line-of-sight check.** HE damage goes through walls in CS 1.6.
   (A visibility-weighted formula exists but is enabled only for Condition
   Zero.)
5. `damage = 100 − |src − entity origin| × (100 / 350)`; negative → 0. The
   distance is to the entity origin (player centre), not its box, so a
   player can be a candidate and still take 0 (the stock code still calls
   the damage function with 0).
6. Apply it as DMG_EXPLOSION (§3.3).

| distance to centre | 0 | 50 | 100 | 175 | 250 | 350 |
|---|---|---|---|---|---|---|
| damage before armour | 100 | 85.7 | 71.4 | 50 | 28.6 | 0 |

### 3.3 Player damage rules for blasts (HE and C4)

For DMG_BLAST or DMG_EXPLOSION:

1. Hit group = GENERIC. A dead player takes nothing.
2. **Friendly fire (HE only, DMG_EXPLOSION and inflictor class `grenade`)**:
   if the grenade's stored team equals the victim's team:
   * `mp_friendlyfire 1`: damage applies, marked as a team attack (full
     damage; no reduction in the stock DLL).
   * `mp_friendlyfire 0` and the victim is the thrower: full damage applies
     (self damage is always on).
   * `mp_friendlyfire 0`, another teammate: no damage.
   The C4 (DMG_BLAST only) skips this test and hurts everyone.
3. Armour, if `armorvalue > 0` and the player has kevlar (any kind, GENERIC
   counts as armoured): `new = 0.5 × dmg`, `armor_cost = (dmg − new) × 0.5`
   = `0.25 × dmg`. If `armor_cost > armorvalue`: health damage =
   `dmg − armorvalue` and armour becomes 0. Otherwise `armorvalue −=
   armor_cost` (at least 1 if negative) and health damage = `new`. If armour
   reaches 0, the kevlar type becomes NONE. Note the blast rule differs from
   the bullet rule in the overflow case (no ×2 on the remaining armour).
4. The health damage is truncated to an integer and applied. The HUD Damage
   message origin is the grenade/bomb position.
5. A lethal C4 blast marks "killed by bomb", a lethal HE marks "killed by
   grenade" (death animation choice only, plus the special C4 death rule in
   §6.9).

DeathMsg for an HE kill: killer = thrower slot, weapon `"grenade"` (the
inflictor's classname). Killing yourself with your own HE gives killer =
victim slot and weapon `"grenade"`, scored as a suicide.

### 3.4 Temp entity layouts

All are `svc_temp_entity` (23), then the type byte, then the fields. `coord`
is i16 = value × 8.

| Message | Fields |
|---|---|
| TE_EXPLOSION (3) | coord x, y, z; short sprite model index; byte scale ×10; byte framerate; byte flags |
| TE_SMOKE (5) | coord x, y, z; short sprite index; byte scale ×10; byte framerate |
| TE_SPARKS (9) | coord x, y, z |
| TE_SPRITE (17) | coord x, y, z; short sprite index; byte scale ×10; byte brightness (0..255) |
| TE_GLOWSPRITE (23) | coord x, y, z; short sprite index; byte life ×10; byte scale ×10; byte brightness |
| TE_BUBBLES (113) | coord min x, y, z; coord max x, y, z; coord float height; short sprite index; byte count; coord speed |
| TE_WORLDDECAL (116) | coord x, y, z; byte decal index |
| TE_WORLDDECALHIGH (117) | coord x, y, z; byte decal index − 256 |
| TE_DECAL (104) | coord x, y, z; byte decal index; short entity index |
| TE_DECALHIGH (118) | coord x, y, z; byte decal index − 256; short entity index |

HE values (`o` = origin after the pull-out):

| # | Message | Delivery | Values |
|---|---|---|---|
| 1 | TE_EXPLOSION | PAS at `o` | pos `(o.x, o.y, o.z + 20)`, `sprites/fexplo.spr`, scale 25, framerate 30, flags 0 |
| 2 | TE_EXPLOSION | PAS at `o` | pos `(o.x ± rand 64, o.y ± rand 64, o.z + rand 30..35)`, `sprites/eexplo.spr`, scale 30, framerate 30, flags 0 |
| 3 | decal | broadcast, unreliable | §3.5 |
| 4 | TE_SMOKE (+0.55 s) | PVS at `o` | pos `(o.x, o.y, o.z − 5)`, `sprites/steam1.spr`, scale `int(35 + rand 0..10)`, framerate 5 |
| 4' | TE_BUBBLES (+0.55 s, in water) | PAS at the box centre | min `o − 64`, max `o + 64` (all axes), height = water surface above the centre (searched up to 1024) − min z, `sprites/bubble.spr`, count 100, speed 8 |

With flags 0 the client draws the sprite, flickering particles and two
dynamic lights, and plays the sound. No separate TE_DLIGHT is sent.

### 3.5 Scorch decal

Only if the detonation trace hit something (fraction < 1). If it hit a
non-brush entity (not a BSP model), no decal. The decal index is the
position of `{scorch1` / `{scorch2` in the engine's decal list, which is
`decals.wad` lump order (the same list that is sent as resource type
`t_decal` in the `signon.md` resource list). If the hit entity is the world
(index 0): TE_WORLDDECAL (or TE_WORLDDECALHIGH if the index > 255).
Otherwise TE_DECAL with the entity index (TE_DECALHIGH if > 255). Position =
trace end point. Sent MSG_BROADCAST (all clients, unreliable). The numeric
index depends on the wad (**UNVERIFIED** for the stock `decals.wad`; compute
it from the wad at load).

### 3.6 Spark showers

Each shower is a server-only helper entity (EF_NODRAW, never sent):
MOVETYPE_BOUNCE, gravity 0.5, SOLID_NOT, model `models/grenade.mdl`, size 0.
Its velocity is `random 200..300 × plane_normal`, plus random ±100 on x
and y, plus 200 on z if the result's z ≥ 0 (else −200). Its lifetime
counter starts at random 0.5..1.5. Every 0.1 s it sends TE_SPARKS (MSG_PVS)
at its position and lowers the counter by 0.1, until the counter ≤ 0. On a
touch it slows down (×0.1 on ground, ×0.6 in the air) and stops when the
horizontal speed squared is below 10. With no plane hit, the normal is zero
and only the random parts remain.

### 3.7 Precache for this section

Models: `models/w_hegrenade.mdl`, `models/grenade.mdl`,
`sprites/fexplo.spr`, `sprites/eexplo.spr`, `sprites/steam1.spr`,
`sprites/bubble.spr`, `sprites/radio.spr`. Sounds: `weapons/he_bounce-1.wav`,
`weapons/grenade_hit1..3.wav`, `weapons/debris1..3.wav`. Already listed in
`cs-weapons.md` §1.2.

---

## 4. Flashbang

### 4.1 Detonation

At about +1.6 s (§2.4), with DMG_BLAST:

1. Model cleared, SOLID_NOT, `takedamage = 0`.
2. Pull-out from the detonation trace: `end + normal × (35 − 24) × 0.6` =
   `end + normal × 6.6`.
3. Clear `owner`, then the **flash** (§4.2) with strength 4.
4. Scorch decal, same rules as §3.5.
5. Sound: random `weapons/flashbang-1.wav` or `flashbang-2.wav`, CHAN_VOICE,
   volume 0.55, ATTN_NORM.
6. EF_NODRAW, velocity 0, think at **+0.3 s**: TE_SMOKE at the origin,
   `sprites/steam1.spr`, scale 25, framerate 6, MSG_PVS (or TE_BUBBLES as in
   §3.4 if in water). Then remove the entity.
7. If the origin is not in water: 0..3 spark showers (§3.6).

There is no TE_EXPLOSION and no TE_DLIGHT for the flashbang, and no
ear-ringing message from the server. Any ringing or white light is
client-side only (**UNVERIFIED** whether the stock client does any).

### 4.2 Who gets flashed

`src = origin + (0,0,1)`, `strength = 4`, `radius = 1500`,
`falloff = 4 / 1500`. For every entity whose box is within 1500 units of
`src`:

1. Only players. Skip if `takedamage == 0` or not alive (`deadflag != 0`).
2. Water: skip if `src` is in water and the player's `waterlevel == 0`, or
   `src` is not in water and the player's `waterlevel == 3`.
3. Target spot = player centre + `view_ofs × random 0.5..1.1` (the stock
   "body target"; so it is randomised between chest and slightly above the
   eyes).
4. Trace from `src` to the spot, **not** ignoring monsters, ignoring the
   grenade. If it stopped early and did not hit this player, skip.
5. Trace back from the spot to `src`, ignoring whatever the first trace hit.
   If this trace does not reach `src` (fraction < 1), skip. Both
   directions must be clear, and no other player may stand in the way.
6. **No team check** in the stock DLL: the thrower and teammates are
   flashed too.
7. If the first trace started in solid, use `src` as its end point.
8. `a = 4 − |src − first_trace_end| × falloff`, at least 0.
9. Facing: `forward` from the player's `v_angle`; `los = src − (origin +
   view_ofs)` (not normalised); `dot = los · forward`.
   * `dot < 0` (flash behind): `alpha = 200`, `fade = a × 1.75`,
     `hold = a / 3.5`.
   * otherwise: `alpha = 255`, `fade = a × 3`, `hold = a / 1.5`.
10. Stacking with an earlier flash (state kept per player:
    `blind_start`, `blind_hold`, `blind_fade`, `blind_alpha`):
    * `remaining_hold = blind_start + blind_hold − now`. If it is > 0 and
      the new `alpha` is 255: `hold += remaining_hold`.
    * If `blind_start != 0`, `blind_fade != 0` and
      `blind_start + blind_fade + blind_hold > now`: `fade = max(fade,
      blind_fade)`, `alpha = max(alpha, blind_alpha)`.
11. Send ScreenFade (§4.3) with colour (255,255,255), `fade`, `hold`,
    `alpha`, flags 0. With `mp_fadetoblack != 1`, also send the same fade to
    every spectator in IN_EYE mode watching this player.
12. Store `blind_start = now`, `blind_hold = hold`, `blind_fade = fade`,
    `blind_alpha = alpha`, and "blind until" = `now + fade × 0.33` (used by
    bots only).

| distance | 0 | 250 | 500 | 750 | 1000 | 1500 |
|---|---|---|---|---|---|---|
| `a` | 4 | 3.33 | 2.67 | 2 | 1.33 | 0 |
| facing: fade / hold (s) | 12 / 2.67 | 10 / 2.22 | 8 / 1.78 | 6 / 1.33 | 4 / 0.89 | 0 / 0 |
| behind: fade / hold (s) | 7 / 1.14 | 5.83 / 0.95 | 4.67 / 0.76 | 3.5 / 0.57 | 2.33 / 0.38 | 0 / 0 |

### 4.3 ScreenFade (98, fixed 10 bytes)

| field | type | value |
|---|---|---|
| duration | u16 | `fade × 4096`, clamped 0..65535 (so at most 16 s) |
| hold time | u16 | `hold × 4096`, clamped |
| flags | u16 | 0 = FFADE_IN (start at the colour, fade to clear after the hold) |
| r, g, b | byte × 3 | 255, 255, 255 |
| alpha | byte | 200 or 255 |

The flash causes no health damage and no DeathMsg.

---

## 5. Smoke grenade

### 5.1 Detonation

The smoke detonates on the first tumble think after `dmgtime` (1.5 s) at
which the grenade is on the ground, and runs one think (0.1 s) later:

1. Detonation trace (unused for effects).
2. Sound `weapons/sg_explode.wav`, CHAN_WEAPON, volume 1, ATTN_NORM.
3. **Light smoke** check: if any other `"grenade"` entity is within 250
   units (distance > 0) and its `dmgtime < now`, set the light-smoke flag.
   That covers an earlier smoke that already went off (and also a planted
   C4, whose `dmgtime` is 0).
4. Remember the detonation point `D` = current origin.
5. Play `createsmoke.sc` once with no invoker: origin `D`, angles 0,
   fparam1 0, fparam2 0, iparam1 0, iparam2 1, bparam1 = light smoke,
   bparam2 0. Flags 0 (unreliable, PAS of `D`).
6. Kick the grenade: velocity `(random −175..175, random −175..175,
   random 250..350)`. It hops and keeps bouncing as before.
7. Puff think at +0.1 s.

### 5.2 Puff think

Every call:

1. If the origin is in water: TE_BUBBLES as in §3.4. Otherwise:
   * `offset = forward(entity angles) × random 3..8`.
   * Rotate `offset` in the xy plane by the angle counter `k` (degrees,
     starts at 0): `x' = offset.x cos k − offset.y sin k`,
     `y' = offset.x sin k + offset.y cos k`. Then `k = (k + 30) mod 360`.
   * `interval = random 1.5..3.5 × 100`.
   * Play `createsmoke.sc`, no invoker, flags 0: origin = **current**
     grenade origin, angles = `D`, fparam1 `x'`, fparam2 `y'`,
     iparam1 `int(interval)` (150..350), iparam2 4, bparam1 = light smoke,
     bparam2 6.
2. If the call counter ≤ 20: next call at +1.0 s, counter + 1. Otherwise
   EF_NODRAW and remove the entity.

So the event plays once at detonation and then 22 more times (at +0.1,
+1.1, … +21.1 s), and the grenade entity disappears after about 21 s.
`event_t.bparam2` is a 1-bit field, so the value 6 arrives as 0
(**UNVERIFIED**: only the low bit survives the delta writer). The puff
count, size and lifetime are decided by the client's event handler from
these args (**UNVERIFIED**; the client code was not available).

The smoke grenade does no damage and does not flash.

---

## 6. C4

### 6.1 weapon_c4 (id 6)

| | |
|---|---|
| ammo name / id | C4 / 14, max 1 |
| HUD slot / position | 4 / 3 |
| flags / weight | 24 / 3 |
| max speed | 250 |
| models | `v_c4.mdl`, `p_c4.mdl`; dropped: `w_backpack.mdl`; planted: `w_c4.mdl` |
| anim extension | `"c4"` |
| view sequences | 0 IDLE1, 1 DRAW, 2 DROP (placing), 3 ARM (typing) |
| sounds | `weapons/c4_click.wav` (precached), `c4_plant`, `c4_beep1..5`, `c4_explode1`, `c4_disarm`, `c4_disarmed` |
| sprite | `sprites/ledglow.spr` |

While a player carries the C4, the player entity has `body = 1` (backpack
bodygroup on the T model). It is 0 otherwise.

### 6.2 Who gets the bomb

On a map with a bomb target (§6.3), at every round restart (after all
players respawn), and also when a player enters the game while there is no
bomb carrier and no bomb in the world:

* A round-robin counter `c4_guy` (0 at map start) is incremented. If it
  exceeds the number of Ts, it becomes 1.
* Walk the player entities in index order, counting only alive Ts. The
  `c4_guy`-th one gets the bomb. (So the stock game rotates the bomb rather
  than picking at random. Matches the reference; **UNVERIFIED** in-game.)
* If nobody got it, reset `c4_guy` to 0 and give it to the first alive T.

Giving the bomb ("make bomber"):

1. Give `weapon_c4` (with 1 C4 ammo).
2. Carrier flag on, entity `body = 1`.
3. StatusIcon to the carrier: `byte 1 (SHOW), string "c4", byte 0, byte 160,
   byte 0`.
4. ScoreAttrib to all (§6.10).
5. Hint `#Hint_you_have_the_bomb`, forced even with hints off: HudTextPro
   (74) `string "#Hint_you_have_the_bomb", byte 1`. Hints go through a
   per-player queue that shows one hint every 6 s.

At round restart the stock DLL first makes a carrier from the last round
drop the bomb, then removes dropped items with the map clean-up, then gives
a new one. Also at every round restart on bomb maps: BombPickup (empty) to
all, then ShowTimer (empty) to all, to clear the radar marker and re-show
the round timer.

### 6.3 Bomb zones

* If the map has any `func_bomb_target`, the map uses brush zones. Each is a
  trigger. While a player **who carries the C4** touches it, the player gets
  the "in bomb zone" signal for that frame, and the zone is remembered as
  the player's current bomb target.
* Else, if the map has `info_bomb_target` point entities: every frame,
  any player within **256 units** (origin to origin) of one gets the signal.
  This form does not check that the player carries the bomb.
* Neither: not a bomb map.

The signal is recomputed every frame: "state" is what was signalled during
the previous frame. When the state changes:

* Enter: hint `#Hint_you_are_in_targetzone` once per connection (carrier
  only), then StatusIcon `c4` **FLASH** for a carrier: `byte 2, string "c4",
  byte 0, byte 160, byte 0`. For a non-carrier the same call sends
  `byte 0, string "c4"` (hide).
* Leave: StatusIcon `c4` SHOW (`byte 1, "c4", 0, 160, 0`) for a carrier,
  hide otherwise.

The state also sets clientdata `iuser3` bit 0x04 (IN_BOMB_ZONE). The
client's C4 prediction uses it.

### 6.4 Planting

PrimaryAttack runs while IN_ATTACK is held, NPA ≤ 0 and shooting is allowed.
"In zone" = the bomb-zone state, "on ground" = FL_ONGROUND.

**Not arming yet:**

1. Not in a zone: center TextMsg `#C4_Plant_At_Bomb_Spot`, `NPA = 1.0`.
   Stop.
2. Not on ground: center `#C4_Plant_Must_Be_On_Ground`, `NPA = 1.0`. Stop.
3. Start: arming flag on, "placed anim" flag off, `armed_time = now + 3.0`,
   play ARM (3) with skip-local, player `maxspeed = 1` (movement lock; it
   reaches the client through clientdata `maxspeed`), player attack
   animation, BarTime `short 3` (§7.1).
4. `NPA = 0.3`, `TWI = random 10..15`.

**Already arming** (calls every 0.3 s while the button is held):

* If on ground and in zone:
  * If `armed_time ≤ now`: **plant** (below). With the 0.3 s steps this is
    3.0 to 3.3 s after the start.
  * Else, if `armed_time − 0.75 ≤ now` and the placed-anim flag is off: set
    it, play DROP (2), player "hold bomb" animation.
  * `NPA = 0.3`, `TWI = random 10..15`.
* Otherwise (left the zone or left the ground): center
  `#C4_Plant_Must_Be_On_Ground` if still in a zone, else
  `#C4_Arming_Cancelled`. Arming off, `NPA = 1.5`, normal max speed,
  BarTime `0`, "hold bomb" animation, view anim DRAW if the placed-anim flag
  was set, else IDLE1.

**Button released** (WeaponIdle while arming): arming off, normal max
speed, `NPA = 1.0`, BarTime `0`, DRAW or IDLE1 as above. No text.
WeaponIdle with no arming: when TWI expires, retire the weapon if the C4
count is 0, otherwise play DRAW then IDLE1 (the stock code sends both).

Switching weapons while arming just turns arming off. The stock DLL does
not clear the progress bar or the speed lock in that case (**UNVERIFIED**
what the client then shows; ReGameDLL fixes it).

**Plant:**

1. Arming off.
2. SendAudio to all (MSG_BROADCAST): `byte 0, string "%!MRAD_BOMBPL",
   short 100`.
3. Carrier flag off.
4. If the `weapon_c4` entity has a map `detonatedelay` (it is stored as the
   weapon's speed), it replaces the C4 timer.
5. Spawn the planted bomb (§6.5) at the planter's **origin** (hull centre),
   angles (0,0,0).
6. BombDrop to all (MSG_ALL): `coord x, coord y, coord z` of the bomb,
   `byte 1` (PLANTED). The client shows the bomb on the radar and **hides
   its round timer**. No RoundTime message is sent.
7. Center TextMsg to all: `#Bomb_Planted`.
8. "Bomb dropped" flag off.
9. Sound `weapons/c4_plant.wav`, CHAN_WEAPON, volume 1, ATTN_NORM, from the
   weapon entity (which sits at the player).
10. Player `body = 0`, normal max speed.
11. StatusIcon hide `c4` (`byte 0, string "c4"`), then ScoreAttrib to all
    (BOMB bit now clear).
12. C4 count − 1 → 0 → retire: the player switches to the best other weapon
    and the C4 item is destroyed.

There is no money and no frag for planting itself.

### 6.5 The planted bomb entity

Classname `"grenade"` (C4 flag set), MOVETYPE_TOSS (gravity 1, falls to the
floor), SOLID_BBOX, size `(−3,−6,0)–(3,6,8)`, model `models/w_c4.mdl`,
`pev->dmg = 100` (only used for the pull-out and sprite scale), velocity 0,
angles (0,0,0), `owner` = planter, friction 0.9. It remembers the planter's
current bomb target. It is +use-able ("continuous use") because it is a C4.

Entity state: `modelindex` w_c4, movetype 6, solid 2, sequence 0,
framerate 0, `owner` = planter slot.

Timers set at plant (`T = mp_c4timer`, default **45**, clamp 10..90; read at
round start):

| Timer | Initial value |
|---|---|
| explode at | `now + T` |
| beep-pitch step interval | `float(int(T) / 4)` (integer division: 11 for 45, 8 for 35) |
| next pitch step | now |
| next beep | now + 0.5 |
| next blink | now + 2.0 |
| think | first at +0.1 s, then every **0.12 s** |

### 6.6 Bomb think (every 0.12 s)

1. If outside the world: remove it (stock behaviour, no recovery).
2. **Beep pitch steps**: when `now ≥ next_step`: `next_step = now +
   interval`, `interval ×= 0.9`, then select by step number (0, 1, 2, …):

   | step | sample | attenuation | starts after plant (T = 45) | (T = 35) |
   |---|---|---|---|---|
   | 0 | `weapons/c4_beep1.wav` | 1.5 | 0 | 0 |
   | 1 | `weapons/c4_beep2.wav` | 1.0 | 11.0 s | 8.0 s |
   | 2 | `weapons/c4_beep3.wav` | 0.8 | 20.9 s | 15.2 s |
   | 3 | `weapons/c4_beep4.wav` | 0.5 | 29.8 s | 21.7 s |
   | 4 | `weapons/c4_beep5.wav` | 0.2 | 37.8 s | 27.5 s |

   Steps after 4 keep beep5. (Times are rounded up to the 0.12 s think
   grid.) The same steps send a "bombticking" Scenario icon only in
   Condition Zero; not in CS 1.6.
3. **Beep**: when `now ≥ next_beep`: `next_beep = now + 1.4`, and emit the
   current sample on CHAN_VOICE, volume 1, with the step's attenuation. The
   beep period is a constant 1.4 s; the samples themselves differ.
   The lower attenuation makes later beeps audible from further away.
4. **Blink**: when `now ≥ next_blink`: `next_blink = now + 2.0` and send,
   MSG_PVS at the bomb: TE_GLOWSPRITE at `origin + (0,0,5)`,
   `sprites/ledglow.spr`, life byte 1 (0.1 s), scale byte 3 (0.3),
   brightness 255.
5. **Time up** (`now ≥ explode_at`):
   1. Scenario (134) to all: `byte 0` (hide).
   2. If the bomb remembers a bomb target, fire that target's "use" (map
      triggers). The stock DLL does this here, before the explosion.
   3. Planter (if still an entity): `frags += 3`. No ScoreInfo is sent at
      this point; the new score appears with the next ScoreInfo for that
      player.
   4. BombPickup (empty) to all (clears the radar marker).
   5. "Bomb dropped" flag off.
   6. If the bomb is in water (`waterlevel != 0`), the stock DLL just
      removes it. Nothing explodes; the round then ends on time as "target
      saved" (stock bug). Otherwise the next think explodes it (§6.8).
6. **Defuse progress** (§6.7), in the same think, after step 5.

### 6.7 Defusing

**Use detection** (each player frame while IN_USE is pressed, held or
released): among entities whose box is within **64 units** of the player
origin and that are usable, pick the one with the largest
`dot(normalize(box_centre − eye), forward(v_angle))` above **0.7** (about
±45°). No line-of-sight trace. When IN_USE was just pressed and something
was found, the player hears `common/wpn_select.wav` (CHAN_ITEM, 0.4,
ATTN_NORM). For a continuous-use entity (the bomb), its "use" runs every
frame while IN_USE is held.

**Bomb use**:

* Ignored for non-CTs.
* If a defuse is already running: `next_defuse_deadline = now + 0.5`. (The
  stock code does this for any CT using it, not only the defuser, so a
  second CT can keep someone else's defuse alive.) Stop.
* Otherwise start a defuse. The stock DLL does not check the ground here;
  the think does.

**Start**:

1. Player `maxspeed = 1`.
2. With a defuse kit: center TextMsg `#Defusing_Bomb_With_Defuse_Kit`,
   `defuse_done_at = now + 5`, BarTime `5`. Without: `#Defusing_Bomb_
   Without_Defuse_Kit`, `now + 10`, BarTime `10`.
3. Player "is defusing" on: clientdata `iuser3` bit0 (can shoot) is cleared
   and primary attack is blocked.
4. Remember the defuser. `next_defuse_deadline = now + 0.5`.
5. Sound `weapons/c4_disarm.wav`, CHAN_ITEM, volume 1, ATTN_NORM, from the
   **player** (stock).

**In the bomb think**, while a defuse is running:

* If `now < defuse_done_at`: if `now > next_defuse_deadline` (the CT let go
  of +use or turned away for more than 0.5 s) **or** the defuser is not on
  the ground, abort: if not on ground, center `#C4_Defuse_Must_Be_On_Ground`
  to the defuser; normal max speed, "is defusing" off, BarTime `0`, clear
  the defuser and the done-time.
* Else (time reached): end the defuse:
  * If the defuser is alive: **defused** (below).
  * If not: normal max speed, "is defusing" off, clear the defuser. No
    BarTime 0 in the stock DLL.

A dying defuser cannot hold +use, so the 0.5 s deadline aborts the defuse
anyway. The death code also clears "is defusing".

The defuse does not stop the bomb timer: if the bomb's time runs out first,
it explodes (step 5 of §6.6 comes before the defuse check). If both happen
in the same think, the defuse removes the entity and wins.

**Defused**:

1. SendAudio to all: `byte 0, string "%!MRAD_BOMBDEF", short 100`.
2. Stop the beep: `svc_spawnstaticsound` (29) in the unreliable broadcast:
   `coord x, y, z` (bomb origin), `short` sound index of
   `weapons/c4_beep5.wav`, `byte 0` (volume), `byte 0` (attenuation),
   `short` bomb entity index, `byte 0` (pitch), `byte 32` (SND_STOP).
3. Sound `weapons/c4_disarmed.wav`, CHAN_WEAPON, volume 1, ATTN_NORM, from
   the defuser.
4. Remove the bomb entity (it is marked "just blew").
5. Defuser: normal max speed, "is defusing" off.
6. Scenario to all: `byte 0`.
7. "Bomb defused" = true, run the win check → CT win (§6.9).
8. Defuser `frags += 3` (no immediate ScoreInfo).
9. BombPickup to all. "Bomb dropped" off.

The progress bar is not cleared on success; it has just reached its end.

### 6.8 Bomb explosion

The explosion think (DMG_BLAST):

1. Model cleared, SOLID_NOT, `takedamage = 0`.
2. ScreenShake (§7.6) centred on the detonation trace end: amplitude 25,
   frequency 150, duration 1, radius 3000. Sent to each player **on the
   ground** within 3000 units.
3. "Target bombed" = true. Mark the bomb as "just blew". Run the win check
   → T win (§6.9). This happens **before** the damage.
4. Pull-out: `end + normal × (100 − 24) × 0.6` = `end + normal × 45.6` if
   the trace hit.
5. Four TE_SPRITE messages, MSG_PAS at the origin `o`. Scale byte =
   `int((dmg − 275) × 0.6)` = −105, written as a byte = **151** (scale
   15.1):

   | # | position | sprite | brightness |
   |---|---|---|---|
   | 1 | `(o.x, o.y, o.z − 10)` | `sprites/fexplo.spr` | 150 |
   | 2 | `o + (rand ±512, rand ±512, rand ±10)` | `sprites/eexplo.spr` | 150 |
   | 3 | same kind of random offset | `sprites/fexplo.spr` | 150 |
   | 4 | same kind of random offset | `sprites/zerogxplode.spr` | 17 |

6. Sound `weapons/c4_explode1.wav`, CHAN_WEAPON, volume 1, attenuation
   **0.25** (heard across most of the map).
7. Clear `owner`, then radius damage: damage = `bomb radius` (map
   `info_map_parameters` key `bombradius`, default **500**, max 2048),
   radius = `500 × 3.5` = **1750**. Same rules as §3.2 (water, no
   line-of-sight, linear falloff `500 − d × 500/1750`), with inflictor = the
   bomb, attacker = the planter. Player rules in §3.3: **no team check**,
   Ts die too.
8. Scorch decal (§3.5).
9. Random debris sound as in §3.1.
10. EF_NODRAW, think at **+0.85 s**: TE_SMOKE at the origin,
    `sprites/steam1.spr`, scale 150, framerate 8, MSG_PVS (TE_BUBBLES in
    water). Then remove the entity.
11. 0..3 spark showers if not in water.

| distance | 0 | 250 | 500 | 1000 | 1050 | 1400 | 1750 |
|---|---|---|---|---|---|---|---|
| raw damage | 500 | 428.6 | 357.1 | 214.3 | 200 | 100 | 0 |
| health damage, no armour | 500 | 428 | 357 | 214 | 200 | 100 | 0 |
| health damage, 100 armour | 400 | 328 | 257 | 114 | 100 | 50 | 0 |

So the bomb kills an unarmoured full-health player within 1400 units and an
armoured one within 1050 units (rounded).

### 6.9 Bomb round-end rules

The win check order is: needed players, (VIP, prison), **bomb**, team
elimination, (hostages).

| Situation | Result |
|---|---|
| Bomb exploded ("target bombed") | **T win**: SendAudio `%!MRAD_terwin`, center `#Target_Bombed`, T team money **+3500**, T wins + 1 and TeamScore (unless "needed players"). Restart delay 5 s. |
| Bomb defused | **CT win**: SendAudio `%!MRAD_ctwin`, center `#Bomb_Defused`, CT team money **+3250**, **T team money +800** (planting bonus, only on defuse), CT wins + 1. 5 s. |
| All Ts dead, at least one dead T, a CT alive, and a planted bomb exists that has not blown | **No win.** The round continues until the bomb explodes or is defused. |
| All Ts dead, no planted bomb | CT win by elimination: `%!MRAD_ctwin`, `#CTs_Win`, CT **+3250** on bomb maps. |
| All CTs dead (bomb planted or not) | T win by elimination: `%!MRAD_terwin`, `#Terrorists_Win`, T **+3250** on bomb maps. |
| Round time up, bomb **not** planted | CT win: `%!MRAD_ctwin`, `#Target_Saved`, CT +3250; alive Ts get no team money next round (`cs-gamerules.md` §3.3). |
| Round time up, bomb planted | **Nothing.** The time-up check is skipped while a planted bomb exists. |

The losing team also gets the loss bonus (`cs-gamerules.md` §4.2), on top
of the 800 planting bonus in the defuse case. There is no personal money for
planting or defusing; the only personal rewards are the **+3 frags** to the
planter on explosion and to the defuser on defuse.

**Deaths caused by the bomb blast are not scored.** The stock death code
skips the game-rules "player killed" step when the victim was killed by the
bomb: no DeathMsg, no death count, no frag change, no kill money, and no
ScoreInfo from that step. The rest of the death sequence (ScoreAttrib DEAD,
Health 0, observer start, …) still runs.

### 6.10 Carrying, dropping and picking up

**ScoreAttrib** (84): `byte slot, byte flags`, BOMB = 0x02 while the player
carries the C4. It is sent to all whenever the bomb icon changes (give,
pickup, drop, plant). The stock DLL sends the BOMB bit to **every** client,
CTs included. Whether the stock client hides it from CTs is
**UNVERIFIED** (ReGameDLL strips it for enemies server-side; doing the same
is a safe choice, since the client cannot need it).

**Dropping** (`drop` while holding the C4, death, disconnect, round end):

1. Carrier flag off, `body = 0`, StatusIcon hide `c4`, ScoreAttrib to all,
   BarTime `0` (cancels a running plant).
2. Unless the round is already over (restart pending): "bomb dropped" = on.
   To every **alive T**: center TextMsg `#Game_bomb_drop` with the dropper's
   name, and BombDrop `coord x, y, z` (the dropper's origin), `byte 0`
   (DROPPED).
3. The C4 goes into a weaponbox (model `w_backpack.mdl`, see `cs-weapons.md`
   §6.2). Its think repeats every **1 s**: BombDrop with the box's current
   origin and `byte 0`, MSG_ONE to every alive T. That keeps the T radar
   marker on the bomb.

**Pickup** (touching the weaponbox, on ground, alive, not VIP, shield not
drawn): only a T can take the C4.

1. To the taker: if hints are on and this hint was not shown yet, hint
   `#Hint_you_have_the_bomb`; else center TextMsg `#Got_bomb`.
2. "Bomb dropped" off. Carrier flag on, `body = 1`, StatusIcon `c4` SHOW
   (`byte 1, "c4", 0, 160, 0`), ScoreAttrib to all.
3. To every alive T: center `#Game_bomb_pickup` with the taker's name
   (except the taker), and BombPickup (empty) to all of them including the
   taker.

**Late joiners** (InitHUD): if the bomb is currently dropped, the stock DLL
sends the new client BombDrop with the `weapon_c4` entity's origin and
`byte 0`, whatever the client's team. The stock DLL does not resend a
planted-bomb BombDrop to a late joiner (ReGameDLL adds it).

---

## 7. User messages used here

`cs-gamerules.md` §0 already documents StatusIcon states, ScreenFade flags,
ScoreAttrib bits and TextMsg. This section fills the gaps.

### 7.1 BarTime (108, fixed 2 bytes)

`short seconds`. Non-zero starts the HUD progress bar that fills in that many
seconds; 0 removes it. Sent MSG_ONE to the player and to every spectator in
IN_EYE mode whose target is that player. Values: 3 (plant), 5 / 10 (defuse),
0 (cancel).

### 7.2 StatusIcon (107, variable)

`byte state, string name`, then `byte r, g, b` only if `state != 0`. The C4
icon is `"c4"` with colour (0,160,0): state 1 when carried, 2 (flashing)
while in a bomb zone, 0 to hide. (`"defuser"` is the kit icon, `"buyzone"`
the buy icon.)

### 7.3 BombDrop (120, fixed 7 bytes)

`coord x, coord y, coord z, byte flag`. Flag 0 = DROPPED (a radar marker for
the dropped bomb, sent to alive Ts), 1 = PLANTED (sent to all; the client
marks the planted bomb and hides the round timer).

### 7.4 BombPickup (121, 0 bytes)

No payload. Clears the dropped/planted bomb marker. Sent to alive Ts on
pickup, to all on explosion, defuse and round restart.

### 7.5 ShowTimer (144, 0 bytes)

No payload. Shows the round timer again (after a plant hid it). Sent to all
at round restart on bomb maps.

### 7.6 ScreenShake (97, fixed 6 bytes)

`u16 amplitude × 4096`, `u16 duration × 4096`, `u16 frequency × 256`, each
clamped to 0..65535. For the bomb: amplitude 25 → 65535 (clamped),
duration 1 → 4096, frequency 150 → 38400.

### 7.7 SendAudio (100, variable)

`byte sender_slot` (0 for game announcements), `string sample` (`%!MRAD_…`
sentence name), `short pitch` (100). Bomb lines: `%!MRAD_BOMBPL` (planted),
`%!MRAD_BOMBDEF` (defused), then the round-end line `%!MRAD_terwin` /
`%!MRAD_ctwin`. Grenade throw: `%!MRAD_FIREINHOLE` from the thrower's slot to
teammates (§1.6).

### 7.8 HudTextPro (74, variable)

`string key, byte is_hint`. Used for hints (`is_hint = 1`), shown one at a
time, 6 s each, from a per-player queue.

### 7.9 Scenario (134, variable)

`byte active`. 0 hides the scenario icon (no more bytes). With 1:
`string sprite, byte alpha`, then optionally `short flash_interval,
short flash_offset`. The stock CS 1.6 game only ever sends `byte 0` (on
bomb explosion time and on defuse). **UNVERIFIED** that the stock 1.6 client
reacts to it at all; sending it is harmless.

### 7.10 TextMsg keys used here

Center (dest 4): `#Bomb_Planted` (all), `#Target_Bombed`, `#Bomb_Defused`
(all, round end), `#C4_Plant_At_Bomb_Spot`, `#C4_Plant_Must_Be_On_Ground`,
`#C4_Arming_Cancelled`, `#Defusing_Bomb_With_Defuse_Kit`,
`#Defusing_Bomb_Without_Defuse_Kit`, `#C4_Defuse_Must_Be_On_Ground`,
`#Got_bomb`, `#Game_bomb_drop` (param: name), `#Game_bomb_pickup` (param:
name). Radio (dest 5): `#Game_radio` with `#Fire_in_the_hole`. Hints
(HudTextPro): `#Hint_you_have_the_bomb`, `#Hint_you_are_in_targetzone`.

---

## 8. Resources to precache for this document

| Kind | Names |
|---|---|
| Models | `models/w_hegrenade.mdl`, `models/w_flashbang.mdl`, `models/w_smokegrenade.mdl`, `models/v_/p_` for all three grenades, `models/v_c4.mdl`, `models/p_c4.mdl`, `models/w_c4.mdl`, `models/w_backpack.mdl`, `models/grenade.mdl` |
| Sprites | `sprites/fexplo.spr`, `sprites/eexplo.spr`, `sprites/zerogxplode.spr`, `sprites/steam1.spr`, `sprites/bubble.spr`, `sprites/ledglow.spr`, `sprites/radio.spr` |
| Sounds | `weapons/pinpull.wav`, `weapons/hegrenade-1.wav`, `hegrenade-2.wav`, `he_bounce-1.wav`, `grenade_hit1..3.wav`, `debris1..3.wav`, `flashbang-1.wav`, `flashbang-2.wav`, `sg_explode.wav`, `c4_click.wav`, `c4_plant.wav`, `c4_beep1..5.wav`, `c4_explode1.wav`, `c4_disarm.wav`, `c4_disarmed.wav`, `common/wpn_select.wav` |
| Events | `events/createexplo.sc`, `events/createsmoke.sc` |
| Decals | `{scorch1`, `{scorch2` (from `decals.wad`, no precache call) |

---

## 9. UNVERIFIED summary

1. Exact effective fuse (≈1.6 s) depends on the 0.1 s think grid and float
   rounding; it may occasionally be 1.7 s.
2. The flashbang always switches away after a throw, even with a second
   flashbang; taken from the reference, not tested against a stock server.
3. The stock flashbang idle bug (float bits as anim number): unknown whether
   the stock client predicts the same value.
4. Client-side sounds of TE_EXPLOSION in the CS client (HL uses
   `weapons/explode3..5.wav`).
5. Decal indices of `{scorch1`/`{scorch2` depend on the `decals.wad` lump
   order; compute at load.
6. `createsmoke.sc`: what the client does with the args (puff count, size,
   life); and that `bparam2 = 6` arrives as 0 through the 1-bit field.
7. No ear-ringing or flash light is sent by the server; whether the client
   adds any is unknown.
8. Bomb assignment is round-robin by player index in the reference, not
   random; not confirmed in game.
9. Weapon switch while arming the C4: the stock DLL leaves the progress bar
   and the speed lock; client behaviour not checked.
10. Whether the stock client hides the ScoreAttrib BOMB bit from CTs.
11. Whether the stock 1.6 client handles the `Scenario` message.
12. How the stock client predicts C4 arming: `weapon_data` carries no arming
    state or arm time, so the client must derive it from the button and
    `iuser3` bit 0x04.
13. `fuser2`/`fuser3` absolute times overflowing the 22-bit field after
    about 16384 s of map time.
