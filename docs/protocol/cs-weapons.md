# CS 1.6 weapons: what the server must do (protocol 48, `cl_lw 1`)

What a server needs so that a stock CS 1.6 client with client-side weapon
prediction (`cl_lw 1`) can hold, switch, fire and reload weapons and deal
damage to players.

Sources: facts were taken from ReGameDLL_CS (a reimplementation of the
original `mp.dll`; where it has `REGAMEDLL_FIXES`/`REGAMEDLL_ADD` changes,
the **original, non-fixed behaviour** is given here, because the stock client
DLL runs the original prediction code), ReHLDS (engine wire formats), the
Xash3D client engine (prediction call order) and the local server install
(`~/cs16-dev/server/cstrike/delta.lst`, `models/player/*/*.mdl`). Nothing
here is copied code. Points that were not confirmed are marked
**UNVERIFIED**.

Related documents: `signon.md` (resource list, user message ids, clientdata
framing, delta encoding conventions), `pmove.md` (movement).

Conventions from `signon.md` §0 apply (little-endian, bit streams LSB first,
`string` = bytes + `0x00`). "Byte" in a user message is written with
`WRITE_BYTE`, so a value of -1 goes out as `0xFF`.

---

## 0. Overview: who does what with `cl_lw 1`

| Thing | Done by the shooter's own client | Done by the server |
|---|---|---|
| View model animation (draw, shoot, reload, idle) | Predicted locally | Keeps `pev->weaponanim` in step; sends `svc_weaponanim` only for anims flagged "do not skip" |
| Muzzle flash, gun sound, shell, tracer, decal for **own** shots | Local event playback (client fires the event itself) | Plays the same event to **other** clients only (`FEV_NOTHOST`) |
| Spread direction | Computed from the shared seed (command sequence number) | Same formula, same seed |
| Recoil (`punchangle`) | Predicted | Authoritative, sent in clientdata |
| Clip, reserve ammo, timers | Predicted | Authoritative, sent in clientdata + weapon_data |
| Damage, hit detection, kills | Never | Always |
| HUD (ammo counters, weapon list, pickup icons) | Drawn | Driven by user messages + clientdata `weapons` bitmask |

The client re-runs its prediction every frame from the last state the server
acknowledged, so every field below must be **exactly** what the client's own
copy of the weapon code would produce. If the server disagrees, the client
snaps (wrong ammo count, an anim that restarts, a shot that fires twice).

---

## 1. Resources

### 1.1 Resource types and indices

Resource types in `svc_resourcelist` (see `signon.md` §4.2c): **`t_sound` =
0, `t_model` = 2, `t_eventscript` = 5** (confirmed). Each entry carries a
12-bit index, which is the precache index within that type. Indices start at
1 for every type. Index 0 means "none".

- Model indices go into clientdata `viewmodel`, entity_state `modelindex`
  and entity_state `weaponmodel`.
- Sound indices go into `svc_sound`.
- Event indices go into `svc_event` / `svc_event_reliable` (10 bits, limit
  256 events, index ≥ 1).

The client binds each event index to a script name through the resource list.
The client DLL hooks events **by name** (`events/ak47.sc` and so on), so the
order of event precache does not matter, but the name must match exactly. Event
entries use flag `RES_FATALIFMISSING`. The stock client ships all files.

The client's event code finds shell models through the model precache by name
(`EV_FindModelIndex`). So `models/pshell.mdl`, `models/rshell.mdl`,
`models/rshell_big.mdl` and `models/shotgunshell.mdl` **must be precached**,
or the shells do not appear (**UNVERIFIED** whether a missing one only
disables the shells or does worse).

### 1.2 Per-weapon precache list

`v_` = view model (clientdata `viewmodel`), `p_` = third-person model (entity
`weaponmodel`), `w_` = world model (dropped weapon / weaponbox). All paths are
under `models/`. All sounds are under `sound/` and are listed without that
prefix (that is how they appear in the resource list).

| Weapon | v_ / p_ / w_ | Event | Shell | Sounds (`weapons/…`) |
|---|---|---|---|---|
| knife | v_knife, p_knife, w_knife | knife.sc | – | knife_deploy1, knife_hit1..4, knife_slash1, knife_slash2, knife_stab, knife_hitwall1 |
| glock18 | v_glock18, p_glock18, w_glock18 | glock18.sc | pshell | glock18-1, glock18-2, clipout1, clipin1, sliderelease1, slideback1, 357_cock1, de_clipin, de_clipout |
| usp | v_usp, p_usp, w_usp | usp.sc | pshell | usp1, usp2, usp_unsil-1, usp_clipout, usp_clipin, usp_silencer_on, usp_silencer_off, usp_sliderelease, usp_slideback |
| deagle | v_deagle, p_deagle, w_deagle | deagle.sc | pshell | deagle-1, deagle-2, de_clipout, de_clipin, de_deploy |
| p228 | v_p228, p_p228, w_p228 | p228.sc | pshell | p228-1, p228_clipout, p228_clipin, p228_sliderelease, p228_slidepull |
| elite | v_elite, p_elite, w_elite | elite_left.sc, elite_right.sc | pshell | elite_fire, elite_reloadstart, elite_leftclipin, elite_clipout, elite_sliderelease, elite_rightclipin, elite_deploy |
| fiveseven | v_fiveseven, p_fiveseven, w_fiveseven | fiveseven.sc | pshell | fiveseven-1, fiveseven_clipout, fiveseven_clipin, fiveseven_sliderelease, fiveseven_slidepull |
| m3 | v_m3, p_m3, w_m3 | m3.sc | shotgunshell | m3-1, m3_insertshell, m3_pump, reload1, reload3 |
| xm1014 | v_xm1014, p_xm1014, w_xm1014 | xm1014.sc | shotgunshell | xm1014-1, reload1, reload3 |
| mac10 | v_mac10, p_mac10, w_mac10 | mac10.sc | pshell | mac10-1, mac10_clipout, mac10_clipin, mac10_boltpull |
| tmp | v_tmp, p_tmp, w_tmp | tmp.sc | pshell | tmp-1, tmp-2 |
| mp5navy | **v_mp5, p_mp5, w_mp5** | **mp5n.sc** | pshell | mp5-1, mp5-2, mp5_clipout, mp5_clipin, mp5_slideback |
| ump45 | v_ump45, p_ump45, w_ump45 | ump45.sc | pshell | ump45-1, ump45_clipout, ump45_clipin, ump45_boltslap |
| p90 | v_p90, p_p90, w_p90 | p90.sc | rshell | p90-1, p90_clipout, p90_clipin, p90_boltpull, p90_cliprelease |
| galil | v_galil, p_galil, w_galil | galil.sc | rshell | galil-1, galil-2, galil_clipout, galil_clipin, galil_boltpull |
| famas | v_famas, p_famas, w_famas | famas.sc | rshell | famas-1, famas-2, famas_clipout, famas_clipin, famas_boltpull, famas_boltslap, famas_forearm, famas-burst |
| ak47 | v_ak47, p_ak47, w_ak47 | ak47.sc | rshell | ak47-1, ak47-2, ak47_clipout, ak47_clipin, ak47_boltpull |
| m4a1 | v_m4a1, p_m4a1, w_m4a1 | m4a1.sc | rshell | m4a1-1, m4a1_unsil-1, m4a1_unsil-2, m4a1_clipin, m4a1_clipout, m4a1_boltpull, m4a1_deploy, m4a1_silencer_on, m4a1_silencer_off |
| sg552 | v_sg552, p_sg552, w_sg552 | sg552.sc | rshell | sg552-1, sg552-2, sg552_clipout, sg552_clipin, sg552_boltpull |
| aug | v_aug, p_aug, w_aug | aug.sc | rshell | aug-1, aug_clipout, aug_clipin, aug_boltpull, aug_boltslap, aug_forearm |
| scout | v_scout, p_scout, w_scout | scout.sc | rshell_big | scout_fire-1, scout_bolt, scout_clipin, scout_clipout, zoom |
| awp | v_awp, p_awp, w_awp | awp.sc | rshell_big | awp1, boltpull1, boltup, boltdown, zoom, awp_deploy, awp_clipin, awp_clipout |
| g3sg1 | v_g3sg1, p_g3sg1, w_g3sg1 | g3sg1.sc | rshell | g3sg1-1, g3sg1_slide, g3sg1_clipin, g3sg1_clipout, zoom |
| sg550 | v_sg550, p_sg550, w_sg550 | sg550.sc | rshell | sg550-1, sg550_boltpull, sg550_clipin, sg550_clipout, zoom |
| m249 | v_m249, p_m249, w_m249 | m249.sc | rshell | m249-1, m249-2, m249_boxout, m249_boxin, m249_chain, m249_coverup, m249_coverdown |
| hegrenade | v_hegrenade, p_hegrenade, w_hegrenade | createexplo.sc | – | hegrenade-1, hegrenade-2, he_bounce-1, pinpull |
| flashbang | v_flashbang, p_flashbang, w_flashbang | – | – | flashbang-1, flashbang-2, pinpull |
| smokegrenade | v_smokegrenade, p_smokegrenade, w_smokegrenade | createsmoke.sc | – | pinpull, sg_explode |
| c4 | v_c4, p_c4, **w_backpack** (dropped), w_c4 (planted) | – | – | c4_click |

Shield variants (only needed if the shield is supported):
`models/shield/v_shield_<w>.mdl` and `p_shield_<w>.mdl` for deagle,
fiveseven, glock18, p228, usp, knife, flashbang, hegrenade, smokegrenade;
plus `p_shield.mdl` and `w_shield.mdl`.

Other files the original game precaches for weapons:

- Models: `models/w_weaponbox.mdl` (weaponbox entity), `models/grenade.mdl`,
  `sprites/zerogxplode.spr`, `sprites/WXplo1.spr`, `sprites/steam1.spr`,
  `sprites/bubble.spr`, `sprites/bloodspray.spr`, `sprites/blood.spr`,
  `sprites/smokepuff.spr`, `sprites/eexplo.spr`, `sprites/fexplo.spr`,
  `sprites/fexplo1.spr`, `sprites/explode1.spr`, `sprites/radio.spr`,
  `sprites/laserbeam.spr`.
- Sounds the server itself emits: `weapons/dryfire_pistol.wav`,
  `weapons/dryfire_rifle.wav` (empty click), `items/gunpickup2.wav`
  (pickup), `items/9mmclip1.wav` (ammo pickup), `items/weapondrop1.wav`,
  `weapons/ric_metal-1.wav`, `weapons/ric_metal-2.wav` (shield hit),
  `weapons/bullet_hit1.wav`, `weapons/bullet_hit2.wav`,
  `weapons/debris1..3.wav`, `weapons/grenade_hit1..3.wav`,
  `weapons/generic_reload.wav`, `player/die1..3.wav`, `player/death6.wav`,
  `player/pl_pain2/4..7.wav`, `player/bhit_flesh-1..3.wav`,
  `player/bhit_kevlar-1.wav`, `player/bhit_helmet-1.wav`,
  `player/headshot1..3.wav` (**UNVERIFIED**: the last five come from the
  player pain code, which was not read in full).
- Events not tied to a weapon: `events/decal_reset.sc`, plus
  `events/vehicle.sc` and `events/train.sc` (only if those entities exist).

Gun **firing sounds do not need to be in the sound precache** for the gun to
work. The client event code plays them by name. The original game precaches
them anyway. Do the same, because other code may look them up.

### 1.3 `svc_sound` (6)

`byte 6`, then one bit stream:

| field | bits | condition / meaning |
|---|---|---|
| field mask | 9 | bit0 volume, bit1 attenuation, bit2 large index, bit3 pitch, bit4 sentence, bit5 stop, bit6 change vol, bit7 change pitch, bit8 spawning (never sent) |
| volume | 8 | if bit0. 0..255 (`float volume * 255`). Leave the bit off for 255. |
| attenuation | 8 | if bit1. `attn * 64`. Leave the bit off for 1.0. |
| channel | 3 | 0 auto, 1 weapon, 2 voice, 3 item, 4 body, 5 stream, 6 static |
| entity | 11 | entity number |
| sound index | 8, or 16 if bit2 | precache index, or sentence number if bit4. Set bit2 when the index is > 255. |
| origin | bitvec3coord | entity centre = `origin + (mins+maxs)/2` |
| pitch | 8 | if bit3. Leave the bit off for 100. |

A sample starting with `!` is a sentence (`!123` → number 123, sets bit4).
Delivery: normal sounds go to every client whose **PAS** holds the origin,
in the unreliable datagram. `CHAN_STATIC` sounds and stop sounds go to
everyone, reliably. `ATTN_NORM` = 0.8, `VOL_NORM` = 1.0.

### 1.4 `PLAYBACK_EVENT` semantics

The game calls `playback(flags, invoker, eventindex, delay, origin, angles,
fparam1, fparam2, iparam1, iparam2, bparam1, bparam2)`. Flags:

| flag | value | effect |
|---|---|---|
| FEV_NOTHOST | 1 | Do not send to the invoker's own client **if that client has `cl_lw` on** (it predicted the event itself) |
| FEV_RELIABLE | 2 | Send now as `svc_event_reliable` on the reliable channel |
| FEV_GLOBAL | 4 | Skip the PAS check |
| FEV_UPDATE | 8 | Replace a queued event with the same index and invoker instead of adding one |
| FEV_HOSTONLY | 16 | Send only to the invoker's client |
| FEV_SERVER | 32 | Only if created on the server (client-side flag) |
| FEV_CLIENT | 64 | Client-only: the server ignores the call |

Server steps:
1. Drop the call if `FEV_CLIENT` is set, or if the index is 0, ≥ 256 or not
   precached.
2. Build args. If `origin` is non-zero, copy it and mark FEVENT_ORIGIN (1).
   Do the same for `angles` with FEVENT_ANGLES (2). Copy fparam/iparam/bparam.
   If the invoker is a player with `FL_DUCKING`, set `ducking = 1`. If origin
   or angles were not given, fill them from the invoker's `origin`/`angles`.
3. For each active, spawned, fully connected client: skip it unless
   `FEV_GLOBAL` is set or the client's view origin is inside the PAS of the
   invoker's leaf. Skip it if `FEV_NOTHOST` is set, the client has `lw` on and
   it is the invoker's client. Skip it if `FEV_HOSTONLY` is set and it is not
   the invoker. If `FEV_RELIABLE` is set, send `svc_event_reliable` now.
   Otherwise queue the event in that client's 64-slot event queue (with
   `FEV_UPDATE`, overwrite a matching entry), together with the invoker
   entity number and `fire_time = delay`.
4. When building that client's next datagram, **after** the packet entities,
   write `svc_event` (below), then clear the queue.

All CS gun shots use `FEV_NOTHOST`, zero origin/angles and zero delay.

### 1.5 `svc_event` (3) and `svc_event_reliable` (21)

`svc_event`: `byte 3`, then one bit stream:

| field | bits | notes |
|---|---|---|
| count | 5 | number of queued events, capped at 31 (extra events are dropped) |
| per event: index | 10 | event precache index |
| … has packet index | 1 | always 1 from the server, also for world events (invoker 0); with 0 the client reads no args at all |
| … packet index | 11 | if the invoker is in this frame's packet entities: its **position in that list** (0-based, not its entity number). Then origin and angles are zeroed unless the game set them explicitly, and `ducking` is cleared (the client takes them from the entity). If the invoker is not in the packet: `num_entities` of the packet, and `args.entindex` = the invoker number. |
| … has args | 1 | if has packet index: 1 if the args differ from all-zero |
| … args | delta | `event_t` description, from an all-zero baseline |
| … has fire time | 1 | |
| … fire time | 16 | `delay * 100` |
| *bit stream ends* | | |

`svc_event_reliable`: `byte 21`, bit stream: `index` 10 bits, `event_t`
delta from zero (with `entindex` = invoker number), `has delay` 1 bit, then
`delay*100` in 16 bits if set.

`event_t` fields (cstrike `delta.lst`): `entindex` int 11, `bparam1` 1,
`bparam2` 1, `origin[0..2]` signed float 26 bits ×8192, `fparam1`/`fparam2`
signed float 20 bits ×100, `iparam1`/`iparam2` signed int 18,
`angles[0..2]` signed float 26 ×8192, `ducking` 1. The `flags` member is
not sent. Note: fparam has only 0.01 resolution.

CS gun event arguments (`PLAYBACK_EVENT_FULL` from the weapon's fire code):

| weapon | fparam1, fparam2 | iparam1, iparam2 | bparam1 | bparam2 |
|---|---|---|---|---|
| ak47, most rifles/SMGs | spread offset x, y (FireBullets3 return) | `int(punch.x*100)`, `int(punch.y*100)` | 0 | 0 |
| m4a1 | same | same | silenced | 0 |
| deagle, glock18 | same | same | clip now 0 | 0 |
| usp | same | `int(punch.x*100)`, 0 | clip now 0 | silenced |
| awp | same | `int(punch.x*100)` **twice** | 0 | 0 |
| glock18 burst rounds 2/3 | same | punch ×10000 | clip 0 | 0 |

Here punch is the `punchangle` value *before* this shot's kick. The knife's
event is never played. Knife sounds come from the server as `svc_sound` and
its anims come from prediction.

---

## 2. HUD messages

User message ids are fixed by registration order (`signon.md` §9):
CurWeapon 66, WeaponList 78, WeapPickup 92, HideWeapon 94, SetFOV 95,
AmmoX 99, Money 102, StatusIcon 107, ReloadSound 109, Crosshair 110,
AmmoPickup 91, VGUIMenu 114, BlinkAcct 104, ArmorType 103, Battery 72.

### 2.1 WeaponList (78, variable)

| field | type |
|---|---|
| name | string (`weapon_ak47`) |
| primary ammo id | byte (−1 → 0xFF) |
| primary ammo max | byte |
| secondary ammo id | byte (always −1) |
| secondary ammo max | byte (always −1) |
| slot | byte (0-based HUD column; slot 0 = key 1) |
| position in slot | byte |
| weapon id | byte |
| flags | byte |

One message per weapon, **in the signon buffer** (`MSG_INIT`, written once
at server activation), sorted by weapon id. Ids 0, 2 (WEAPON_GLOCK, unused)
and 31 (suit) are skipped.

Item flags: 1 SELECTONEMPTY, 2 NOAUTORELOAD, 4 NOAUTOSWITCHEMPTY,
8 LIMITINWORLD, 16 EXHAUSTIBLE. The stock game sends **0 for guns and knife,
24 for grenades and C4**. (ReGameDLL also sends 32 "no fire underwater" on
m3/xm1014/galil/famas, but strips it to match the stock game in its
compatibility build. Send 0.)

Ammo ids (order of first registration during weapon precache):

| id | ammo name | max carry | buy: amount / price |
|---|---|---|---|
| 1 | 338Magnum | 30 | 10 / $125 |
| 2 | 762Nato | 90 | 30 / $80 |
| 3 | 556NatoBox | 200 | 30 / $60 |
| 4 | 556Nato | 90 | 30 / $60 |
| 5 | buckshot | 32 | 8 / $65 |
| 6 | 45ACP | 100 | 12 / $25 |
| 7 | 57mm | 100 | 50 / $50 |
| 8 | 50AE | 35 | 7 / $40 |
| 9 | 357SIG | 52 | 13 / $50 |
| 10 | 9mm | 120 | 30 / $20 |
| 11 | Flashbang | 2 | grenade itself |
| 12 | HEGrenade | 1 | grenade itself |
| 13 | SmokeGrenade | 1 | grenade itself |
| 14 | C4 | 1 | – |

Weapon table (ids are the `WEAPON_*` values; `max1` = primary ammo max):

| id | name | ammo id | max1 | slot | pos | flags | clip | weight |
|---|---|---|---|---|---|---|---|---|
| 1 | weapon_p228 | 9 | 52 | 1 | 3 | 0 | 13 | 5 |
| 3 | weapon_scout | 2 | 90 | 0 | 9 | 0 | 10 | 30 |
| 4 | weapon_hegrenade | 12 | 1 | 3 | 1 | 24 | −1 | 2 |
| 5 | weapon_xm1014 | 5 | 32 | 0 | 12 | 0 | 7 | 20 |
| 6 | weapon_c4 | 14 | 1 | 4 | 3 | 24 | −1 | 3 |
| 7 | weapon_mac10 | 6 | 100 | 0 | 13 | 0 | 30 | 25 |
| 8 | weapon_aug | 4 | 90 | 0 | 14 | 0 | 30 | 25 |
| 9 | weapon_smokegrenade | 13 | 1 | 3 | 3 | 24 | −1 | 1 |
| 10 | weapon_elite | 10 | 120 | 1 | 5 | 0 | 30 | 5 |
| 11 | weapon_fiveseven | 7 | 100 | 1 | 6 | 0 | 20 | 5 |
| 12 | weapon_ump45 | 6 | 100 | 0 | 15 | 0 | 25 | 25 |
| 13 | weapon_sg550 | 4 | 90 | 0 | 16 | 0 | 30 | 20 |
| 14 | weapon_galil | 4 | 90 | 0 | 17 | 0 | 35 | 25 |
| 15 | weapon_famas | 4 | 90 | 0 | 18 | 0 | 25 | 75 |
| 16 | weapon_usp | 6 | 100 | 1 | 4 | 0 | 12 | 5 |
| 17 | weapon_glock18 | 10 | 120 | 1 | 2 | 0 | 20 | 5 |
| 18 | weapon_awp | 1 | 30 | 0 | 2 | 0 | 10 | 30 |
| 19 | weapon_mp5navy | 10 | 120 | 0 | 7 | 0 | 30 | 25 |
| 20 | weapon_m249 | 3 | 200 | 0 | 4 | 0 | 100 | 25 |
| 21 | weapon_m3 | 5 | 32 | 0 | 5 | 0 | 8 | 20 |
| 22 | weapon_m4a1 | 4 | 90 | 0 | 6 | 0 | 30 | 25 |
| 23 | weapon_tmp | 10 | 120 | 0 | 11 | 0 | 30 | 25 |
| 24 | weapon_g3sg1 | 2 | 90 | 0 | 3 | 0 | 20 | 20 |
| 25 | weapon_flashbang | 11 | 2 | 3 | 2 | 24 | −1 | 1 |
| 26 | weapon_deagle | 8 | 35 | 1 | 1 | 0 | 7 | 7 |
| 27 | weapon_sg552 | 4 | 90 | 0 | 10 | 0 | 30 | 25 |
| 28 | weapon_ak47 | 2 | 90 | 0 | 1 | 0 | 30 | 25 |
| 29 | weapon_knife | −1 | −1 | 2 | 1 | 0 | −1 | 0 |
| 30 | weapon_p90 | 7 | 100 | 0 | 8 | 0 | 50 | 26 |

WEAPON_GLOCK = 2 is unused, WEAPON_SHIELDGUN = 99 (not a real slot),
WEAPON_SUIT = 31. Inventory slots in game code: 1 primary, 2 pistol,
3 knife, 4 grenade, 5 C4 (= HUD slot + 1). The clip and weight columns are
not part of the message. They are listed for reference. "Default give"
(rounds in a freshly spawned gun) equals the clip size. For grenades and C4
it is 1.

### 2.2 Other HUD messages

| message | payload | when |
|---|---|---|
| CurWeapon (66, 3) | byte state (0 = not active, 1 = active, 0x41 = active and auto-aim on target), byte weapon id, byte clip (knife/grenades: −1 → 0xFF) | Send for the active weapon whenever clip, state or FOV changed, or after a forced resend (spawn, HUD reset), or when the active weapon changed. On death/observer: `0,0,0`. |
| AmmoX (99, 2) | byte ammo id, byte amount (clamped to 0..255) | Whenever a reserve count changes (compare with the last value sent, per ammo id 1..31) |
| AmmoPickup (91, 2) | byte ammo id, byte amount | HUD pickup notice when ammo is given (**UNVERIFIED** that GiveAmmo sends it, as in the HL SDK) |
| WeapPickup (92, 1) | byte weapon id | Each time a weapon is added to the inventory (HUD pickup icon) |
| HideWeapon (94, 1) | byte flags: 1 weapons, 2 flashlight, 4 all, 8 health, 16 timer, 32 money, 64 crosshair, 128 observer crosshair | When the hide mask changes. With no weapons at all, set bit 1. |
| Crosshair (110, 1) | byte 0/1 | Shield / observer crosshair. Not needed for basic weapons. |
| SetFOV (95, 1) | byte fov | When `m_iFOV` changes (AWP/scout zoom: 90 → 40 → 10 → 90). Also set `pev->fov` (clientdata `fov`). |
| ReloadSound (109, 2) | byte volume `(1 − dist/512)*255`, byte 1 (0 for m3/xm1014) | To every *other* player within 512 units when a reload starts |
| StatusIcon (107, var) | byte status (0 hide, 1 show, 2 flash), string name, then if status ≠ 0: byte r, g, b | `"buyzone"` show with (0,160,0) on entering a buy zone, hide on leaving |
| Money (102, 5) | long amount, byte "track change" (1 = flash the delta) | After every buy or reward |
| BlinkAcct (104, 1) | byte count (2) | Not enough money |
| ArmorType (103, 1) | byte 0 kevlar / 1 helmet | After buying armour |
| Battery (72, 2) | short armour | When `armorvalue` changes |

The HUD inventory (which weapons appear in the slot menu) comes from the
clientdata **`weapons` bitmask**: bit `id` set = owned, plus bit 31 (suit),
which CS sets on spawn. WeaponList only describes the weapons.

---

## 3. Client-side prediction contract

### 3.1 Per-command order (must match the client)

The client runs, for each usercmd: player move, then weapon think, then
"timers -= msec/1000". The server must use the same order for each usercmd
it runs (the engine calls `CmdStart`, PreThink, pmove, PostThink per command):

1. `random_seed` := the seed of this command (§4.3).
2. Run player movement.
3. Player weapon think (`ItemPostFrame`):
   a. If `m_flNextAttack > 0`, stop here (deploy, reload or knife holster
      still running).
   b. Handle impulses.
   c. Active weapon think (below).
4. Decay timers with `dt = msec/1000`:
   - every owned weapon: `NextPrimaryAttack = max(NPA − dt, −1.0)`,
     `NextSecondaryAttack = max(NSA − dt, −0.001)`,
     `TimeWeaponIdle = max(TWI − dt, −0.001)` (unless it is exactly 1000.0);
   - player `m_flNextAttack = max(m_flNextAttack − dt, −0.001)`.

Commands with `msec > 50` are run as two halves with the same seed (the
second half gets `impulse` = 0).

**Timer convention:** with client weapons, "weapon time base" is **0**. Every
weapon timer is *seconds from now*. "Ready" means `timer <= 0`. Setting a
delay means `timer = delay`. Absolute game time (`gpGlobals->time`) is used
only for these fields: `m_flLastFire` (pistol accuracy), `m_flDecreaseShotsFired`,
the glock/famas burst schedule, `m_flLastFireTime` and eject-brass times.

Active weapon think, in order (simplified to what matters for the weapons in
§4):

1. If attack2 is not usable for this weapon, mask `IN_ATTACK2` out. No
   secondary: ak47, xm1014, mac10, elite, fiveseven, mp5navy, m249, m3, tmp,
   deagle, p228, p90, c4, galil (unless the player holds a shield).
2. Run the glock/famas burst rounds that are still pending (optional).
3. Sniper "resume zoom": if `NPA <= 0` and resume-zoom is pending, restore the
   last zoom FOV.
4. If `IN_ATTACK` is not held: `m_flLastFireTime = 0`.
5. **Reload completion:** if `m_fInReload` and `m_flNextAttack <= 0`:
   `n = min(maxclip − clip, reserve)`, clip += n, reserve −= n,
   `m_fInReload = 0`.
6. If `IN_ATTACK2` (usable) and `NSA <= 0`: SecondaryAttack, then clear
   `IN_ATTACK2` from the buttons.
7. Else if `IN_ATTACK` and `NPA <= 0`: set fire-on-empty if the clip is 0.
   Fire only if the player can shoot (not freeze time, not defusing,
   `m_bCanShoot`). Under water (waterlevel 3) the original weapons
   m3/xm1014/galil/famas click instead: empty sound, `NPA = 0.15`
   (**UNVERIFIED**: in the original this check sits in those weapons' own fire
   code). Otherwise PrimaryAttack.
8. Else if `IN_RELOAD`, the weapon has a clip, it is not reloading and
   `NPA < 0`: Reload.
9. Else if neither attack button is held:
   - if `m_bDelayFire`: clear it, clamp `m_iShotsFired` to 15,
     `m_flDecreaseShotsFired = now + 0.4`;
   - clear fire-on-empty;
   - **pistols** (glock18, usp, p228, deagle, elite, fiveseven):
     `m_iShotsFired = 0`; other guns: if `shots > 0` and
     `m_flDecreaseShotsFired < now`: decrement shots, next decrement at
     `now + 0.0225`;
   - auto-reload: if the weapon is usable, the clip is 0, the weapon does not
     have NOAUTORELOAD and `NPA < 0`: Reload, then return;
   - WeaponIdle.
10. Otherwise WeaponIdle when it is due.

`GetNextAttackDelay(d)` (the stock build without the "creep" correction):
returns `d`, records `m_flLastFireTime = now` and `m_flPrevPrimaryAttack = d`.
So in practice `NPA = d`.

`DefaultDeploy(v, p, anim, animext)`: set `pev->viewmodel = v`,
`pev->weaponmodel = p`, set the third-person anim extension, send the
weapon anim (skippable), then `m_flNextAttack = 0.75`, `TWI = 1.5`,
`m_flLastFireTime = 0`, `m_flDecreaseShotsFired = now`, FOV = 90, clear
the zoom state.

`DefaultReload(maxclip, anim, t)`: fail if the reserve is ≤ 0 or nothing is
needed. Otherwise `m_flNextAttack = t`, send ReloadSound to others, send the
anim (skippable), `m_fInReload = 1`, `TWI = t + 0.5`. The clip is filled
later by step 5.

Holster (switching away): `m_fInReload = 0`, clear viewmodel/weaponmodel.
The knife's holster also sets `m_flNextAttack = 0.5`, but the next weapon's
deploy overwrites it with 0.75.

Weapon switch (`SelectItem`): do nothing if the item is not owned or is
already active. Otherwise: holster the current weapon, last-item := current,
active := new, clear the shield-drawn bit, Deploy, mark the HUD for a
CurWeapon resend, and set the max speed from the new weapon (§4.1).

### 3.2 clientdata fields used by weapons

Filled every frame for the owning client. The engine calls the game's
`UpdateClientData(ent, sendweapons, cd)`. `sendweapons` is true when the
client has `cl_lw 1`.

| clientdata field (bits in cstrike delta) | value |
|---|---|
| `viewmodel` (int 10) | model precache index of `pev->viewmodel` (0 = none) |
| `weaponanim` (int 8) | `pev->weaponanim`, the last sequence passed to SendWeaponAnim |
| `weapons` (int 32) | owned-weapon bitmask, bit 31 = suit |
| `fov` (float 8) | `pev->fov` |
| `punchangle[0..2]` | `pev->punchangle` (x, y: 26 bits ×8192, z: 21 bits ×8) |
| `maxspeed` (float 16 ×10) | current max speed (weapon dependent) |
| `m_iId` (int 5) | id of the active weapon, 0 if none. Only when `sendweapons` is set. |
| `m_flNextAttack` (signed float 22 ×1000) | player next-attack timer (relative) |
| `ammo_shells` (signed 10) | reserve buckshot |
| `ammo_nails` | reserve 9mm |
| `ammo_cells` | reserve 556Nato |
| `ammo_rockets` | reserve 556NatoBox |
| `vuser2.x / .y / .z` (9 bits unsigned each) | reserve 762Nato / 45ACP / 50AE |
| `vuser3.x / .y / .z` | reserve 338Magnum / 57mm / 357SIG |
| `vuser4.x` | active weapon's primary ammo id (−1 for none; **UNVERIFIED** how −1 survives a 9-bit unsigned field) |
| `vuser4.y` | reserve count of that ammo id |
| `iuser3` (int 8) | for a live, non-observing player: bit0 PLAYER_CAN_SHOOT (`m_bCanShoot && !defusing`), bit1 set **during** freeze time (named FREEZE_TIME_OVER in the source; the name is misleading), bit2 in bomb zone, bit3 holding shield |
| `iuser1/2` | observer mode / target (0 for a live player) |
| `flags`, `health`, `origin`, `velocity`, `view_ofs`… | as for movement |

If bit0 of `iuser3` is clear, the client does not predict shots. `m_bCanShoot`
is false at spawn during freeze time and becomes true when freeze time ends.

### 3.3 weapon_data_t entries

In `svc_clientdata`, after the clientdata delta: for each weapon id 0..31
whose delta against the reference frame is non-empty, write `1`, then the
6-bit index, then the `weapon_data_t` delta. End with a `0` bit
(`signon.md` §8.3). The index is the **weapon id**. Send an entry for every
weapon the player owns (all others are all-zero). The game fills them like this:

| weapon_data field (cstrike delta) | CS content |
|---|---|
| `m_iId` (int 5) | weapon id |
| `m_iClip` (signed int 10) | rounds in clip (−1 for knife/grenades) |
| `m_flNextPrimaryAttack` (signed float 22 ×1000) | `max(NPA, −0.001)` |
| `m_flNextSecondaryAttack` (same) | `max(NSA, −0.001)` |
| `m_flTimeWeaponIdle` (same) | `max(TWI, −0.001)` |
| `m_flNextReload` (same) | `max(NextReload, −0.001)`. Shotgun reload step timer. |
| `m_fInReload` (int 1) | reload in progress |
| `m_fInSpecialReload` (int 2) | shotgun reload state 0/1/2 |
| `m_fInZoom` (int 8) | **`m_iShotsFired`** (not zoom) |
| `m_fAimedDamage` (float 22 ×1000, unsigned) | **`m_flLastFire`**: absolute game time of the last pistol shot. It overflows the field after ~4194 s of map time (**UNVERIFIED** what the client then does). |
| `m_iWeaponState` (int 7) | bits: 1 USP silenced, 2 glock burst, 4 M4A1 silenced, 8 elite left, 16 famas burst, 32 shield drawn |
| `fuser2` (signed float 22 ×128) | grenade `m_flStartThrow` |
| `fuser3` (same) | grenade `m_flReleaseThrow` |
| `iuser1` (signed int 16) | knife `m_iSwing` (alternates the slash anims) |
| `m_fNextAimBonus`, `m_flPumpTime`, `m_fReloadTime`, `fuser1` | unused (0) |

`m_flAccuracy` and `m_iDirection` (recoil side) are **not** sent. The client
keeps its own. On deploy and reload both sides reset accuracy to the same
value, so they converge again.

### 3.4 What must stay consistent

- The same timer values after every command, including the exact constants
  (cycle time, deploy 0.75, reload time). A server timer that runs late makes
  the client predict a shot that the server then refuses.
- The same `m_iShotsFired` and `m_flLastFire`, because accuracy and spread are
  derived from them.
- The same `random_seed` per command (§4.3).
- The same clip/reserve accounting: one round per shot, and the reload adds
  `min(maxclip − clip, reserve)` when `m_flNextAttack` reaches ≤ 0.
- `viewmodel` must change in the same frame as `m_iId`. The view model is
  drawn from `viewmodel`. Prediction is keyed on `m_iId`.
- `weaponanim`: the client compares its predicted anim with the one it
  gets. On a mismatch it forces the received one, which restarts the anim
  (**UNVERIFIED** for the CS client, which is closed source; this is
  HL SDK behaviour). So set `pev->weaponanim` every time a weapon anim
  "plays", even when the message is skipped.
- Recoil side changes are random on both sides (engine RNG, not the shared
  seed), so `punchangle.y` may briefly disagree. The server value wins.
- Max speed must follow the weapon, because movement prediction uses it.

### 3.5 `svc_weaponanim` (35)

`byte 35`, `byte sequence`, `byte body` (view model bodygroup, `pev->body`
of the weapon; 0 for stock weapons). Sent reliably to the owner only.
`SendWeaponAnim(anim, skiplocal)` always sets `pev->weaponanim = anim`. It
sends the message unless `skiplocal` is set **and** the client has `cl_lw 1`.
All CS weapon anims (deploy, reload, idle, knife swings, silencer) pass
`skiplocal = 1`. **So with `cl_lw 1` the server practically never sends
`svc_weaponanim`.** Shot anims are not sent by the server at all: they are
played by the client's event code.

View-model sequence numbers (for `weaponanim`):

| weapon | sequences |
|---|---|
| knife | 0 idle, 1 attack1hit, 2 attack2hit, 3 draw, 4 stabhit, 5 stabmiss, 6 midattack1hit, 7 midattack2hit |
| glock18 | 0 idle1, 1 idle2, 2 idle3, 3 shoot, 4 shoot2, 5 shoot3, 6 shoot_empty, 7 reload, 8 draw, 9 holster, 10 add_silencer, 11 draw2, 12 reload2 |
| usp | 0 idle, 1-3 shoot1-3, 4 shoot_empty, 5 reload, 6 draw, 7 attach_silencer, 8 unsil_idle, 9-11 unsil_shoot1-3, 12 unsil_shoot_empty, 13 unsil_reload, 14 unsil_draw, 15 detach_silencer |
| deagle | 0 idle1, 1 shoot1, 2 shoot2, 3 shoot_empty, 4 reload, 5 draw |
| ak47 | 0 idle1, 1 reload, 2 draw, 3-5 shoot1-3 |
| m4a1 | 0 idle, 1-3 shoot1-3, 4 reload, 5 draw, 6 attach_silencer, 7 unsil_idle, 8-10 unsil_shoot1-3, 11 unsil_reload, 12 unsil_draw, 13 detach_silencer |
| awp | 0 idle, 1-3 shoot1-3, 4 reload, 5 draw |

Note: glock18 deploy picks draw (8) or draw2 (11) at random, and reload picks
reload (7) or reload2 (12) at random. The engine RNG is not shared, so the
client may pick another one. **UNVERIFIED** how the stock client resolves
this. Expect a possible anim restart.

### 3.6 Models on the player entity

- `pev->viewmodel` = the v_ model **name**. Clientdata gets its precache
  index.
- `pev->weaponmodel` = the p_ model name. `entity_state.weaponmodel` (10
  bits, in both the player and normal entity deltas) = its precache index,
  so others see the gun in third person. 0 = no weapon drawn.
- The third-person anim extension (`m_szAnimExtention`) selects the
  player-model sequence family (`ref_aim_<ext>`, `ref_shoot_<ext>`, and so on):
  knife "knife", glock18/usp/deagle/p228/fiveseven/mac10/tmp "onehanded",
  elite "dualpistols", ak47/galil "ak47", m4a1/awp/scout/sg550 "rifle",
  aug/famas/p90/ump45 "carbine", mp5navy/g3sg1/sg552 "mp5", m3 "shotgun",
  xm1014/m249 "m249", grenades "grenade", c4 "c4". Player animation itself
  is out of scope.

### 3.7 What the client sends

- **usercmd buttons:** `IN_ATTACK` = 1, `IN_ATTACK2` = 2048 (bit 11),
  `IN_RELOAD` = 8192 (bit 13), `IN_USE` = 32.
- **usercmd `weaponselect`:** not in the cstrike `usercmd_t` delta, so it is
  never sent (always 0). `impulse` (8 bits) is used for flashlight (100) and
  spray (201), not for weapons.
- **String commands (`clc_stringcmd`):**
  - `weapon_<name>` (for example `weapon_ak47`): select that owned weapon.
    The client HUD sends it after slot keys / mouse wheel selection.
  - `lastinv`: switch to the last weapon. If there is no last item (or it is
    the active one), take the first owned item scanning inventory slots
    primary, pistol, knife.
  - `use <weapon_name>`: same as `weapon_…`.
  - `drop [weapon_name]`: drop the named weapon, or the active one (§6.2).
    The knife and the three grenades cannot be dropped.
  - buy commands (§5).

---

## 4. Firing

### 4.1 Numbers

Cycle time = the value written to `NPA` after a shot (for pistols already
reduced by the in-code adjustment). Max speed = player `maxspeed` while the
weapon is active.

| weapon | dmg | range mod | bullet | pen. count | trace dist | cycle (s) | clip | reload (s) | max speed |
|---|---|---|---|---|---|---|---|---|---|
| knife slash | 15 | – | – | – | 48 | hit 0.4 / miss 0.35 | – | – | 250 |
| knife stab | 65 (×3 from behind) | – | – | – | 32 | hit 1.1 / miss 1.0 | – | – | 250 |
| glock18 semi | 25 | 0.75 | 9mm | 1 | 8192 | 0.15 | 20 | 2.2 | 250 |
| glock18 burst | 25 (rounds 2-3: range mod 0.9, spread 0.05) | 0.75 | 9mm | 1 | 8192 | 0.5 | 20 | 2.2 | 250 |
| usp | 34 (silenced 30) | 0.79 | 45ACP | 1 | 4096 | 0.15 | 12 | 2.7 | 250 |
| deagle | 54 | 0.81 | 50AE | 2 | 4096 | 0.225 | 7 | 2.2 | 250 |
| ak47 | 36 | 0.98 | 762 | 2 | 8192 | 0.0955 | 30 | 2.45 | 221 |
| m4a1 | 32 (silenced 33) | 0.97 (silenced 0.95) | 556 | 2 | 8192 | 0.0875 | 30 | 3.05 | 230 |
| awp | 115 | 0.99 | 338 | 3 | 8192 | 1.45 | 10 | 2.5 | 210 (zoomed 150) |

Other guns, damage / range mod / reload / max speed: p228 32/0.8/2.7/250,
elite 36/0.75/4.5/250, fiveseven 20/0.885/2.7/250, mac10 29/0.82/3.15/250,
tmp 20/0.85/2.12/250, mp5navy 26/0.84/2.63/250, ump45 30/0.82/3.5/250,
p90 21/0.885/3.4/245, galil 30/0.98/2.45/240, famas 30 (burst 34)/0.96/3.3/240,
sg552 33/0.955/3.0/235 (zoom 200), aug 32/0.96/3.3/240, scout 75/0.98/2.0/260
(zoom 220), g3sg1 80/0.98/3.5/210 (zoom 150), sg550 70/0.98/3.35/210 (zoom 150),
m249 32/0.97/4.7/220, m3 20×9 pellets/–/–/230, xm1014 20×6 pellets/–/–/240.
Grenades and C4 move at 250. (Pellet counts are **UNVERIFIED**: those guns'
fire code was not read.)

Bullet type → penetration power / max penetration distance:

| bullet | power | distance |
|---|---|---|
| 9mm | 21 | 800 |
| 45ACP | 15 | 500 |
| 50AE | 30 | 1000 |
| 762 | 39 | 5000 |
| 556 | 35 | 4000 |
| 338 | 45 | 8000 |
| 57mm | 30 | 2000 |
| 357SIG | 25 | 800 |

Other per-shot effects (all weapons): set `EF_MUZZLEFLASH` on the shooter
(not for the silenced usp/m4a1; the original code sets it on the m4a1 only when
unsilenced), play the player "attack" animation, and set `TWI`
(ak47 1.9, m4a1 1.5, deagle 1.8, glock 2.5, usp 2.0, awp 2.0).

### 4.2 Spread / accuracy

`flAccuracy` starts at the deploy value and is reset to it on reload.
`air` = not `FL_ONGROUND`. `speed` = horizontal speed.

**Rifles (ak47, m4a1).** Before each shot: `m_bDelayFire = true`,
`shots += 1`, then
`accuracy = (shots³ DIV divisor) + base`, capped. **DIV is integer division**
in the stock build (the result is 0 for small shot counts), not float.

| | divisor | base | cap | deploy value |
|---|---|---|---|---|
| ak47 | 200 | 0.35 | 1.25 | 0.2 |
| m4a1 | 220 | 0.30 | 1.0 | 0.2 |

The spread passed to the trace uses the accuracy **from before** this shot's
update (it is computed in PrimaryAttack before the fire routine runs):

| | air | speed > 140 | otherwise |
|---|---|---|---|
| ak47 | 0.04 + 0.4·acc | 0.04 + 0.07·acc | 0.0275·acc |
| m4a1 (silenced and unsilenced) | 0.035 + 0.4·acc | 0.035 + 0.07·acc | 0.025·acc silenced, 0.02·acc unsilenced |

**Pistols.** Semi-automatic: `shots += 1`, and if it is now > 1 the shot is
refused (the trigger must be released, which resets shots to 0). Then, if
`m_flLastFire ≠ 0`:
`accuracy −= (K1 − (now − m_flLastFire)) · K2`, clamped to [min, max].
Then `m_flLastFire = now`.

| | K1 | K2 | min | max = deploy | spread (air / moving / ducking / standing) |
|---|---|---|---|---|---|
| glock18 semi | 0.325 | 0.275 | 0.6 | 0.9 | (1.0 / 0.165 / 0.075 / 0.1) · (1 − acc) |
| glock18 burst | same | same | same | same | (1.2 / 0.185 / 0.095 / 0.3) · (1 − acc) |
| usp silenced | 0.3 | 0.275 | 0.6 | 0.92 | (1.3 / 0.25 / 0.125 / 0.15) · (1 − acc) |
| usp unsilenced | same | same | same | same | (1.2 / 0.225 / 0.08 / 0.1) · (1 − acc) |
| deagle | 0.4 | 0.35 | 0.55 | 0.9 | (1.5 / 0.25 / 0.115 / 0.13) · (1 − acc) |

"Moving" for pistols means speed > 0. The pistol spread uses the accuracy
before this shot's update, like the rifles. Glock burst does not use the
`shots > 1` refusal: it fires 3 rounds 0.1 s apart (optional).

**AWP.** Spread: air 0.85, speed > 140 0.25, speed > 10 0.1, ducking 0.0,
standing 0.001. **+0.08 if not zoomed.** If zoomed at the moment of the shot:
remember the zoom, set FOV 90, and restore the zoom when `NPA` reaches ≤ 0.
Zoom (attack2): FOV 90 → 40 → 10 → 90, `NSA = 0.3`, play `weapons/zoom.wav`
(item channel, volume 0.2, attenuation 2.4), reset max speed. Deploy also sets
`m_flNextAttack = 1.45`, `NPA = 1.45`, `NSA = 1.0`. Reload while zoomed
also unzooms.

**USP / M4A1 silencer** (attack2): toggle the state bit, play the
attach/detach anim, then usp `NSA = TWI = 3.0`, `NPA = 3.0`, and m4a1
`NSA = TWI = 2.0`, `NPA = 2.0`.

**Glock burst toggle** (attack2): toggle the burst bit, centre-print
`#Switch_To_BurstFire` / `#Switch_To_SemiAuto`, `NSA = 0.3`.

### 4.3 Shared random seed and the bullet direction

**Seed.** For each usercmd the client uses the netchan outgoing sequence of
the packet that carried that command. The server must use
`incoming_sequence − i` for the i-th command of a `clc_move` (i = 0 is the
newest command; the commands are run oldest first). The same seed is used for
both halves of a split command. Dropped/backup commands run on their own get
seed 0 (**UNVERIFIED** whether the client predicts them with seed 0 too).

**Shared random float** `SR(seed, lo, hi)`:
1. `g = T[(seed + bits(lo) + bits(hi)) & 0xFF]` where `bits(x)` is the IEEE
   single-precision bit pattern of x as uint32 and T is the 256-entry table in
   Appendix A.
2. Step the generator three times. Each step:
   `g = g·69069 (mod 2³²)`, then `g = g + T[g & 0xFF] + 1 (mod 2³²)`, and the
   step's output is `g & 0x0FFFFFFF`.
3. `range = uint(hi − lo)` (truncated). If range ≠ 0, the result is
   `lo + ((out3 & 0xFFFF) / 65536) · range`. Otherwise the result is `lo`.

For `(−0.5, 0.5)`, `bits(lo)+bits(hi) = 0xFE000000`, so only `seed & 0xFF`
matters, and range = 1.

**Direction.** With `fwd, right, up` = basis of `v_angle + punchangle` (view
angles of this command plus the current punch):
- `x = SR(s, −.5, .5) + SR(s+1, −.5, .5)`, `y = SR(s+2, −.5, .5) + SR(s+3, −.5, .5)`
- `dir = fwd + x·spread·right + y·spread·up` (not normalised)
- start = `origin + view_ofs` (eye), end = `start + dir · distance`
- returned to the event: `(x·spread, y·spread)` → fparam1/fparam2.

### 4.4 Bullet trace (penetration loop)

State: `pen = penetration count`, `power, maxPenDist` from the bullet type,
`dmg` = **integer** damage, `dist` = trace distance, `dmgMod = 0.5`.
Repeat while `pen ≠ 0`:
1. Trace a line from start to end that hits monsters, ignoring the shooter.
2. Texture of the surface hit (from `sound/materials.txt` by texture name;
   default when unknown): metal ×0.15 power, dmgMod 0.2; concrete ×0.25 power;
   grate ×0.5 power, dmgMod 0.4; vent ×0.5, 0.45; tile ×0.65, 0.3;
   computer ×0.4, 0.45; wood dmgMod 0.6; others no change. (`power` is an
   int; each multiply truncates.)
3. If nothing was hit: stop.
4. Hit: `pen −= 1`. `cur = fraction · dist`.
   `dmg = int(dmg · rangeMod^(cur/500))`. If `cur > maxPenDist`: `pen = 0`.
5. If the hit is the shield hitgroup: shield hit, stop.
6. If the entity hit is not `SOLID_BSP`, or `pen` is now 0: `power = 42`,
   `dmgMod = 0.75`, `distMod = 0.75`. Otherwise `distMod = 0.5`.
7. Decal/impact effect (optional server side; the clients draw their own from
   the event).
8. `start = hitpoint + dir · power`, `dist = (dist − cur) · distMod`,
   `end = start + dir · dist`.
9. Apply damage `dmg` to the entity hit (TraceAttack with the hitgroup, §4.6),
   type BULLET | NEVERGIB. Then `dmg = int(dmg · dmgMod)`.
10. Flush the accumulated damage (it is applied per iteration).

Through a player the bullet goes on with 42 units of skip and 0.75 of the
damage.

### 4.5 Recoil (KickBack) and punch

`KickBack(upBase, latBase, upMod, latMod, upMax, latMax, dirChange)`, using
`shots` = shots fired including this one:
- if shots == 1: `up = upBase`, `lat = latBase`. Otherwise
  `up = upBase + shots·upMod`, `lat = latBase + shots·latMod`.
- `punch.x −= up`, then clamp `punch.x ≥ −upMax`.
- If direction == 1: `punch.y += lat`, clamp `≤ latMax`. Otherwise
  `punch.y −= lat`, clamp `≥ −latMax`.
- With probability `1/(dirChange+1)` (engine `RANDOM_LONG(0, dirChange) == 0`),
  flip the direction.

| weapon | moving (speed > 0) | in air | ducking | standing |
|---|---|---|---|---|
| ak47 | 1.5, 0.45, 0.225, 0.05, 6.5, 2.5, 7 | 2.0, 1.0, 0.5, 0.35, 9.0, 6.0, 5 | 0.9, 0.35, 0.15, 0.025, 5.5, 1.5, 9 | 1.0, 0.375, 0.175, 0.0375, 5.75, 1.75, 8 |
| m4a1 | 1.0, 0.45, 0.28, 0.045, 3.75, 3.0, 7 | 1.2, 0.5, 0.23, 0.15, 5.5, 3.5, 6 | 0.6, 0.3, 0.2, 0.0125, 3.25, 2.0, 7 | 0.65, 0.35, 0.25, 0.015, 3.5, 2.25, 7 |

Note the check order: "moving" is tested before "in air".

Pistols and AWP: `punch.x −= 2` per shot (deagle, usp, awp). **Glock18:
no punch.** Knife: none. The punch decays in player movement
(`PM_DropPunchAngle`, see `pmove.md`).

Victim punch on a bullet hit (server only; arrives through clientdata): head
`punch.x = max(−12, −0.5·dmg)`, `punch.z = clamp(dmg·rand(−1,1), −9, 9)`.
Chest/stomach without armour `punch.x = max(−4, −0.1·dmg)`. (dmg is after the
hitgroup multiplier.)

### 4.6 Hitgroups, multipliers, armour

Hitgroups: 0 generic, 1 head, 2 chest, 3 stomach, 4 left arm, 5 right arm,
6 left leg, 7 right leg, 8 shield.

TraceAttack on a player (bullets and knife):
- No damage if `takedamage` is off. A teammate's shot does not bleed when
  `mp_friendlyfire` is 0 (the damage is then refused later in TakeDamage by the
  game rules).
- Multiplier: head ×4, chest ×1, stomach ×1.25, arms ×1, legs ×0.75,
  generic ×1. The multiplied damage goes into the multi-damage accumulator.
- Blood/sparks effects (optional).

TakeDamage (bullet path):
1. A teammate attack (with friendly fire on) is ×0.35.
2. Armour ratio: `ratio = 0.5`. If the attacker holds a shield, add 0.2. Then
   multiply by the attacker's active weapon: aug, m4a1 ×1.4; awp ×1.95;
   g3sg1 ×1.65; sg550 ×1.45; m249 ×1.5; elite ×1.05; deagle ×1.5;
   glock18 ×1.05; fiveseven, p90 ×1.5; mac10 ×0.95; p228 ×1.25;
   scout, knife ×1.7; famas, sg552 ×1.4; galil, ak47 ×1.55. Others (usp, mp5,
   tmp, ump45, m3, xm1014) stay at 0.5.
3. Armour applies if `armorvalue > 0`, the damage is not fall/drown, and the
   hitgroup is armoured. Kevlar covers generic, chest, stomach and arms. The
   head is covered only with the helmet. Legs are never covered.
   `new = ratio · dmg`, `armorCost = (dmg − new) · 0.5`.
   If `armorCost > armorvalue`: `new = dmg − armorvalue / 0.5`,
   `armorvalue = 0`. Otherwise (if armorCost < 0 it becomes 1)
   `armorvalue −= armorCost`. `dmg = new`. If armour ends ≤ 0, the
   player loses the vest/helmet.
4. Health damage = **`int(dmg)`** (truncate). Dead at health ≤ 0.

Example: AK body shot at 0 units into kevlar: 36 → ratio 0.775 → 27 health,
armour −4.

### 4.7 Hit detection precision

The engine traces a line against a player's **studio hitboxes**, not its
bounding box. This happens when the model is a studio model and
`sv_clienttrace` ≠ 0 (default 1). Each hitbox in the `.mdl` is
`(bone, group, bbmin, bbmax)`, an axis-aligned box in that bone's space, so
an oriented box in world space at the current pose. The trace reports the
`group` of the first box it hits as the hitgroup. The pose comes from the
player's `sequence` and `frame`, its `angles` (yaw, and pitch turned into the
blend of aim sequences), and the gait sequence. CS supplies its own
server-side bone setup for players (**UNVERIFIED** which exact gait/blend
rules it applies). Only players whose absolute bbox (origin ± hull,
expanded by 1) the line touches are tested. That box is standing
(−16,−16,−36)..(16,16,36), ducking (−16,−16,−18)..(16,16,18).

Hitbox table of a stock player model (`gign.mdl`; the others share the
skeleton):

| hitboxes (bone) | group |
|---|---|
| Bip01 Head (box ≈ 8.3 × 9 × 5 units) | 1 head |
| Spine2, Spine3, **Neck** | 2 chest |
| Pelvis, Spine1 | 3 stomach |
| L Clavicle, L UpperArm, L Forearm, L Hand | 4 |
| R Clavicle, R UpperArm, R Forearm, R Hand | 5 |
| L Thigh, L Calf, L Foot | 6 |
| R Thigh, R Calf, R Foot | 7 |
| extra box on L Hand (≈ 27 × 8 × 52) | 8 shield. The engine skips it unless the player has a shield (`pev->gamestate`). |

Minimal approaches, best first:
1. **Full:** load the player `.mdl`, compute bone matrices for the current
   sequence/frame/gait/blend, trace the line against each hitbox as an
   oriented box (slab test in bone space), take the nearest hit. This matches
   the stock server.
2. **Static pose:** the same as 1, but with the bones of a fixed reference
   pose per stance (standing idle and crouch idle of the player's weapon
   anim family), rotated by yaw. Errors of a few units on the limbs, but the
   head and torso are mostly right.
3. **Fallback (bbox + height bands):** trace against the player bbox, then
   pick the hitgroup from the hit height relative to `origin.z`. Standing:
   head ≥ +20 (and within ~7 units horizontally of the yaw-forward head
   position), chest +4..+20, stomach −6..+4, legs < −6. Crouched: head
   ≥ +8, chest −4..+8, stomach −10..−4, legs below. **These bands are an
   estimate, not measured.** They give far too many headshots from the side
   and back. Use this only until 1 or 2 exists.

The head hitbox is about 8–9 units across, so even option 1 needs
**lag compensation** (rewind the other players to where the shooter saw them:
command time minus interpolation `lerp_msec`) before players will feel that
hits register. Without it, a target moving at 250 u/s is 12+ units away from
where the shooter aimed at 50 ms latency. Lag compensation is engine-side
(`sv_unlag`, client userinfo `cl_lc 1`) and is out of scope here.

### 4.8 Knife details

- The trace starts at the eye along `v_angle` (no punch, no spread). Slash
  range 48, stab range 32. If the line misses, try a hull trace (head hull,
  32×32×36) over the same segment. If that hits the world (or nothing usable),
  refine the end point by testing the 8 hull corner offsets (duck hull) and
  taking the nearest hit.
- Slash (attack1): anims alternate midattack1hit (6) / midattack2hit (7)
  using `m_iSwing++ % 2`, for hits and misses alike. Miss: `NPA = 0.35`,
  `NSA = 0.5`, slash sound (knife_slash1/2, weapon channel, pitch 94). Hit:
  `NPA = 0.4`, `NSA = 0.5`, damage 15. (The "fast" 20 damage case needs
  `NPA + 0.4 < 0` right after NPA was set to 0.4, so it never happens.) Hit
  sound knife_hit1..4 on a player, otherwise knife_hitwall1. `TWI = 2.0`.
- Stab (attack2): miss anim 5, `NPA = NSA = 1.0`. Hit anim 4,
  `NPA = NSA = 1.1`, damage 65. ×3 if the 2D forward vector of the attacker's
  view and the victim's body yaw forward have dot > 0.8 (from behind). Sound
  knife_stab. The original code leaves `TWI` alone here.
- The damage goes through TraceAttack with the trace's hitgroup, so a
  headshot slash is 60.
- Deploy: knife_deploy1 (item channel, volume 0.3, attenuation 2.4), anim
  3. The knife never fires events.

---

## 5. Buying

### 5.1 Conditions

Buying is allowed when all of these hold:
- the player is alive;
- the player is in a buy zone (the buy signal is set this frame);
- `now − roundStartTime ≤ mp_buytime·60` (cvar in minutes, default 1.5;
  values below 15 s are forced to 15 s). **UNVERIFIED:** whether
  `roundStartTime` is the end of freeze time;
- the player is not the VIP, and the map does not forbid buying for the team.

Buy zone: touching a `func_buyzone` brush whose `team` is 0 or the player's
team (1 = T, 2 = CT). If the map has no `func_buyzone` at all, the player is
in a buy zone when within 200 units of a spawn point of its team
(`info_player_deathmatch` for T, `info_player_start` for CT). The signal
is computed every frame. When it changes, send StatusIcon `buyzone`
(show 0,160,0 / hide). On leaving, any open buy menu is closed.

### 5.2 Commands

| command | effect |
|---|---|
| `buy` | Open the main buy menu: VGUIMenu 28 with keys 1-8,0 (or a text ShowMenu if the client has VGUI menus off). Then `menuselect N` picks a category. |
| `buyequip` | Open the equipment menu (VGUIMenu 34) |
| `menuselect N` | Choice in the current menu (`menuselect 10` closes it) |
| `buyammo1` / `buyammo2` | Buy one ammo pack for the primary / pistol |
| `primammo` / `secammo` | Buy primary / secondary ammo until full or out of money |
| direct aliases | `galil defender ak47 cv47 scout sg552 krieg552 awp magnum g3sg1 d3au1 famas clarion m4a1 aug bullpup sg550 krieg550 glock 9x19mm usp km45 p228 228compact deagle nighthaw elites fn57 fiveseven m3 12gauge xm1014 autoshotgun mac10 tmp mp mp5 smg ump45 p90 c90 m249` |
| item aliases | `vest`, `vesthelm`, `flash`, `hegren`, `sgren`, `nvgs`, `defuser`, `shield` |
| `client_buy_open` / `client_buy_close` | The client opened/closed its own buy UI. If the player is not in a buy zone, reply with BuyClose (136, empty). |
| `cl_autobuy`, `cl_rebuy`, `cl_setautobuy …`, `cl_setrebuy …` | Autobuy/rebuy (optional) |

VGUIMenu (114) layout: byte menu id, short valid-key bitmask (bit0 = key 1 …
bit9 = key 0), char time (−1), byte 0, string `" "`. Menu ids: 28 buy,
29 pistol, 30 shotgun, 31 rifle, 32 SMG, 33 machine gun, 34 equipment.
(**UNVERIFIED** which commands the stock VGUI buy panel sends when a button
is clicked, `menuselect` chains or direct aliases. Support both.)

Menu choices (`menuselect`):
- main: 1 pistols, 2 shotguns, 3 SMGs, 4 rifles, 5 machine guns, 6 primary
  ammo (fill), 7 secondary ammo (fill), 8 equipment
- pistols: 1 glock18, 2 usp, 3 p228, 4 deagle, 5 fiveseven (CT) / elite (T)
- shotguns: 1 m3, 2 xm1014
- SMGs: 1 tmp (CT) / mac10 (T), 2 mp5navy, 3 ump45, 4 p90
- rifles CT: 1 famas, 2 scout, 3 m4a1, 4 aug, 5 sg550, 6 awp. Rifles T:
  1 galil, 2 ak47, 3 scout, 4 sg552, 5 awp, 6 g3sg1
- machine guns: 1 m249
- equipment: 1 vest, 2 vest+helmet, 3 flashbang, 4 HE, 5 smoke, 6 NVG,
  7 defuse kit (CT, bomb maps), 8 shield (CT)

### 5.3 Buying a weapon

1. Check §5.1 and the team (below). If the same weapon is already owned:
   centre-print `#Cstrike_Already_Own_Weapon`.
2. If money < price: `#Not_Enough_Money` + BlinkAcct.
3. Drop the current primary (for a primary) or pistol (for a pistol) as a
   weaponbox, give the new weapon with a full clip (no extra reserve), take the
   money, and send Money.

Team availability (normal maps). CT: p228, scout, xm1014, aug, fiveseven,
ump45, sg550, famas, usp, glock18, awp, mp5navy, m249, m3, m4a1, tmp, deagle,
p90, shield. T: p228, scout, xm1014, mac10, elite, ump45, galil, usp,
glock18, awp, mp5navy, m249, m3, g3sg1, deagle, sg552, ak47, p90. A
not-allowed alias prints `#Alias_Not_Avail` with the weapon's display name.
(Assassination maps restrict these further.)

### 5.4 Prices

| weapon | $ | weapon | $ | weapon | $ |
|---|---|---|---|---|---|
| glock18 | 400 | mac10 | 1400 | sg552 | 3500 |
| usp | 500 | tmp | 1250 | aug | 3500 |
| p228 | 600 | mp5navy | 1500 | scout | 2750 |
| deagle | 650 | ump45 | 1700 | awp | 4750 |
| fiveseven | 750 | p90 | 2350 | g3sg1 | 5000 |
| elite | 800 | galil | 2000 | sg550 | 4200 |
| m3 | 1700 | famas | 2250 | m249 | 5750 |
| xm1014 | 3000 | ak47 | 2500 | shield | 2200 |
| | | m4a1 | 3100 | | |

Items: kevlar $650 (`armorvalue = 100`, ArmorType 0). Vest+helmet $1000.
If you have full armour already: helmet only, $350. If you have the helmet but
not full armour: $650. Flashbang $200 (max 2), HE $300 (max 1), smoke $300
(max 1), NVG $1250, defuse kit $200. Ammo: see the §2.1 ammo table. One
purchase adds the buy amount (up to max carry) for that ammo's price. Start
money `mp_startmoney` = 800.

---

## 6. Loadout, drop and pickup

### 6.1 Spawn loadout

On each spawn: remove all items, set the suit bit, then:
- CT: `weapon_knife`, `weapon_usp` (12 in clip), reserve 24 × 45ACP (12 for
  the VIP).
- T: `weapon_knife`, `weapon_glock18` (20 in clip), reserve 40 × 9mm.

Giving a weapon: add it to the inventory slot, set its `weapons` bit, send
WeapPickup(id) and set the reserve (AmmoX goes out on the next update). The
weapon becomes active when there is no active weapon yet, or when the
client's `_cl_autowepswitch` is on and the new weapon's weight is higher than
the current one's (pistols 5 > knife 0). So the pistol is deployed. Then: CurWeapon(1, id, clip),
clientdata `viewmodel` = v_usp/v_glock18, `m_iId`, `weaponanim` = draw.
After spawn the HUD needs a forced CurWeapon resend (the "weapon sent" flag
is cleared on spawn / ResetHUD).

During freeze time `m_bCanShoot` = false (clientdata `iuser3` bit0 clear).
Both client and server refuse to fire, but switching and reloading work.

### 6.2 Dropping (optional for a first prototype)

`drop`:
1. Pick the named weapon, or the active one. Stop if it cannot be dropped
   (knife, grenades) or if the player is the VIP.
2. If it is active: holster it, then switch to the next best weapon.
3. Clear its `weapons` bit (if nothing is left: hide weapons in HUD).
4. Spawn `weaponbox` at `origin + forward·10` (forward of the body yaw),
   angles = body angles with pitch/roll = 0, velocity = `forward · 400`,
   `MOVETYPE_TOSS`, `SOLID_TRIGGER`, size 0. Model = the weapon's w_ model
   (mp5navy → `w_mp5.mdl`, c4 → `w_backpack.mdl`). Remove it after 300 s
   (a fixed value in the stock game). The gun keeps its
   clip. Reserve ammo goes into the box only for exhaustible items (grenades,
   C4). Guns are dropped without reserve.
5. On death, the primary (or the pistol if there is no primary) and grenades
   are dropped the same way (**UNVERIFIED**: the full death-drop rules were
   not read).

Weaponbox touch (only once it is on the ground): the toucher must be an alive
player, and the matching inventory slot must be free (one primary, one
pistol). Move the weapon into the player's inventory (WeapPickup), give the
packed ammo (`items/9mmclip1.wav`), play `items/gunpickup2.wav` (item
channel), and remove the box when empty. Map-placed `armoury_entity` items
work the same way. A new primary is auto-deployed according to the switch
rule above.

---

## 7. UNVERIFIED summary

- Whether a missing shell-model precache only hides the shells or causes an error.
- The player-pain sound list (`bhit_*`, `headshot*`) in §1.2.
- Whether `AmmoPickup` is sent by GiveAmmo in CS.
- The stock client's exact handling of `weaponanim` mismatches, and of the
  random glock draw/reload anims.
- How `vuser4.x = −1` is encoded in a 9-bit unsigned field.
- Client behaviour after `m_fAimedDamage` (`m_flLastFire`) overflows
  (~70 min of map time).
- That the original weapons do their own "no fire underwater" check
  (m3/xm1014/galil/famas). The flag variant is ReGameDLL's.
- Seed used for dropped/backup commands.
- The exact pose (gait, blending) CS uses for server-side hitbox traces,
  and the height-band fallback values.
- Whether `mp_buytime` counts from the end of freeze time.
- Which commands the stock VGUI buy panel sends.
- The death-drop rules.
- §8: whether the original m3 plays a reload sound.
- §8: what the client receives for the galil/famas ×10⁷ punch iparams, which
  overflow the 18-bit field.
- §8: client/server sg550 accuracy drift (it is not reset on deploy).

---

## 8. Remaining guns

The 18 guns that §4 covers only in its summary line. Conventions are the
same as in §3 and §4: timers are relative (weapon time base 0), "shots" is
`m_iShotsFired`, `acc` is `m_flAccuracy`, "now" is absolute game time,
`air` = not `FL_ONGROUND`, `speed` = horizontal speed, "moving" = speed > 0.
`SR(seed, lo, hi)` is the shared random float from §4.3, `random_seed` is the
seed of the command being run. All values are the original (non-fixed)
behaviour. Where `REGAMEDLL_FIXES`/`REGAMEDLL_ADD` differ, this is noted.

### 8.1 Summary table

Ids are weapon ids (the `m_iId` / weapon_data index). Cycle = the value
written to `NPA` after a shot, after any in-code adjustment. Armour = the
attacker-weapon multiplier on the 0.5 base ratio (§4.6); the effective ratio is
`0.5 × mult`. Max speed is the unzoomed / zoomed value.

| weapon | id | clip | reload (s) | cycle (s) | dmg | range mod | pen. | bullet | dist | armour mult | max speed |
|---|---|---|---|---|---|---|---|---|---|---|---|
| p228 | 1 | 13 | 2.7 | 0.15 | 32 | 0.8 | 1 | 357SIG | 4096 | 1.25 | 250 |
| scout | 3 | 10 | 2.0 | 1.25 | 75 | 0.98 | 3 | 762 | 8192 | 1.7 | 260 / 220 |
| xm1014 | 5 | 7 | shell by shell (0.55 + 0.3/shell) | 0.25 | 6 pellets, ≤ 20 each | – | – | buckshot | 3048 | 1.0 | 240 |
| mac10 | 7 | 30 | 3.15 | 0.07 | 29 | 0.82 | 1 | 45ACP | 8192 | 0.95 | 250 |
| aug | 8 | 30 | 3.3 | 0.0825 (zoomed 0.135) | 32 | 0.96 | 2 | 556 | 8192 | 1.4 | 240 |
| elite | 10 | 30 | 4.5 | 0.075 | 36 | 0.75 | 1 | 9mm | 8192 | 1.05 | 250 |
| fiveseven | 11 | 20 | 2.7 | 0.15 | 20 | 0.885 | 1 | 57mm | 4096 | 1.5 | 250 |
| ump45 | 12 | 25 | 3.5 | 0.1 | 30 | 0.82 | 1 | 45ACP | 8192 | 1.0 | 250 |
| sg550 | 13 | 30 | 3.35 | 0.25 | 70 | 0.98 | 2 | 556 | 8192 | 1.45 | 210 / 150 |
| galil | 14 | 35 | 2.45 | 0.0875 | 30 | 0.98 | 2 | 556 | 8192 | 1.55 | 240 |
| famas | 15 | 25 | 3.3 | 0.0825 (burst 0.55) | 30 (burst first round 34) | 0.96 | 2 | 556 | 8192 | 1.4 | 240 |
| mp5navy | 19 | 30 | 2.63 | 0.075 | 26 | 0.84 | 1 | 9mm | 8192 | 1.0 | 250 |
| m249 | 20 | 100 | 4.7 | 0.1 | 32 | 0.97 | 2 | 556 | 8192 | 1.5 | 220 |
| m3 | 21 | 8 | shell by shell (0.55 + 0.45/shell) | 0.875 | 9 pellets, ≤ 20 each | – | – | buckshot | 3000 | 1.0 | 230 |
| tmp | 23 | 30 | 2.12 | 0.07 | 20 | 0.85 | 1 | 9mm | 8192 | 1.0 | 250 |
| g3sg1 | 24 | 20 | 3.5 | 0.25 | 80 | 0.98 | 3 | 762 | 8192 | 1.65 | 210 / 150 |
| sg552 | 27 | 30 | 3.0 | 0.0825 (zoomed 0.135) | 33 | 0.955 | 2 | 556 | 8192 | 1.4 | 235 / 200 |
| p90 | 30 | 50 | 3.4 | 0.066 | 21 | 0.885 | 1 | 57mm | 8192 | 1.5 | 245 |

Notes on the table:
- The p228 and fiveseven max speed is the weapon's `m_fMaxSpeed`, set to 250
  on deploy (shield variants change it to 180 while the shield is up; shields
  are out of scope here).
- The zoomed max speed of sg552 / aug: aug has none (always 240). For the sg552,
  the original zoom code does **not** call ResetMaxSpeed (only the fixed build
  does). The max speed is only re-read on weapon switch, spawn and similar,
  and Deploy resets the FOV to 90 before that. So in the original the sg552
  practically always moves at 235. Scout / g3sg1 / sg550 zoom does call
  ResetMaxSpeed, so their zoomed speeds apply at once.
- Shotgun damage is not a constant. See §8.6.

View-model sequences (the full list, for `weaponanim`):

| weapon | sequences |
|---|---|
| p228 | 0 idle, 1-3 shoot1-3, 4 shoot_empty, 5 reload, 6 draw |
| elite | 0 idle, 1 idle_leftempty, 2-6 shootleft1-5, 7 shootleftlast, 8-12 shootright1-5, 13 shootrightlast, 14 reload, 15 draw |
| fiveseven | 0 idle, 1-2 shoot1-2, 3 shoot_empty, 4 reload, 5 draw |
| mac10, tmp, mp5navy, ump45, p90, galil, famas, sg552, aug | 0 idle1, 1 reload, 2 draw, 3-5 shoot1-3 |
| scout, g3sg1, sg550 | 0 idle, 1 shoot, 2 shoot2, 3 reload, 4 draw |
| m249 | 0 idle1, 1 shoot1, 2 shoot2, 3 reload, 4 draw |
| m3 | 0 idle, 1 fire1, 2 fire2, 3 reload (one shell), 4 pump, 5 start_reload, 6 draw, 7 holster |
| xm1014 | 0 idle, 1 fire1, 2 fire2, 3 reload (one shell), 4 pump, 5 start_reload, 6 draw |

Third-person anim extensions are as in §3.6: p228 / fiveseven / mac10 / tmp
"onehanded", elite "dualpistols", mp5navy / g3sg1 / sg552 "mp5", ump45 / p90 /
famas / aug "carbine", galil "ak47", scout / sg550 "rifle", m249 / xm1014
"m249", m3 "shotgun".

Common to every gun below unless stated:
- Deploy goes through `DefaultDeploy` (§3.1). It does **not** reset shots.
  Only the resets listed per weapon happen.
- Fire on an empty clip (clip ≤ 0) happens **after** the shots/accuracy update.
  If fire-on-empty is set: empty sound, `NPA = 0.2`. Then return (no event,
  no recoil, `TWI` untouched).
- A shot that fires sets `NPA = NSA = cycle`, then `TWI` (value per weapon).
  The event is played **before** the recoil, so the punch in the event is the
  punch from before this shot's kick.
- Event flags: `FEV_NOTHOST`, zero delay, zero origin. Angles are zero except
  for the scout.
- No-secondary guns (attack2 masked out, §3.1): p228 (without shield),
  elite, fiveseven, mac10, tmp, mp5navy, ump45, p90, galil, m249, m3, xm1014.

### 8.2 Pistols: p228, elite, fiveseven

Same scheme as the §4.2 pistols:
1. The spread is computed in PrimaryAttack from the accuracy **before** this
   shot's update.
2. The cycle-time adjustment runs (`cycle = 0.2 − adj`).
3. `shots += 1`. If shots is now > 1, the shot is refused (semi-auto) and
   nothing else changes: no accuracy update, no `m_flLastFire` update.
4. If `m_flLastFire ≠ 0`:
   `acc −= (K1 − (now − m_flLastFire)) · K2`, then clamp to [min, max].
5. `m_flLastFire = now`. This also happens when the clip is empty.
6. Empty check, then the shot.

| | deploy acc | K1 | K2 | min | max | air | moving | ducking | standing | adj | cycle |
|---|---|---|---|---|---|---|---|---|---|---|---|
| p228 | 0.9 | 0.325 | 0.3 | 0.6 | 0.9 | 1.5·(1−acc) | 0.255·(1−acc) | 0.075·(1−acc) | 0.15·(1−acc) | 0.05 | 0.15 |
| elite | 0.88 | 0.325 | 0.275 | 0.55 | 0.88 | 1.3·(1−acc) | 0.175·(1−acc) | 0.08·(1−acc) | 0.1·(1−acc) | 0.125 (fixed build 0.078) | 0.075 |
| fiveseven | 0.92 | 0.275 | 0.25 | 0.725 | 0.92 | 1.5·(1−acc) | 0.255·(1−acc) | 0.075·(1−acc) | 0.15·(1−acc) | 0.05 | 0.15 |

The check order is air, moving, ducking, otherwise (standing).
The clamp is "if > max then max, else if < min then min".

**Recoil:** `punch.x −= 2` per shot (all three). No KickBack, no `punch.y`.
(`REGAMEDLL_ADD` routes it through KickBack(2,0,0,0,0,0,0), which gives the
same result.)
**EF_MUZZLEFLASH:** yes (all three). **TWI after a shot:** 2.0.
**Reload:** `DefaultReload(max clip, reload anim, reload time)`, then
`acc = deploy value`. Shots are not touched (pistols reset them whenever the
trigger is up). Anims: p228 5, elite 14, fiveseven 4.
**Idle:** only when `TWI ≤ 0` **and** the clip is non-zero. p228 / fiveseven:
anim 0, `TWI = 3.0625`. Elite: anim 1 (idle_leftempty) if clip == 1,
otherwise 0; `TWI = 60`. With an empty clip nothing is sent and `TWI` stays
expired.

**p228.** Bullet 357SIG, pen 1, distance 4096. Event (`p228`): fparam1/2 =
spread offset x/y, iparam1/2 = `int(punch.x·100)`, `int(punch.y·100)`,
bparam1 = clip now 0, bparam2 = 0. Deploy anim 6. The only secondary is the
shield.

**fiveseven.** Bullet 57mm, pen 1, distance 4096. Event like the p228.
Deploy anim 5. The secondary is an empty function (shield only).

**elite.** Bullet 9mm, pen 1, distance 8192. (The call passes the
penetration and bullet type in swapped positions. Both values are 1, so
there is no effect.)
- **Left/right state:** bit `WPNSTATE_ELITE_LEFT` (8) of `m_iWeaponState`.
  Deploy sets the bit when the clip is even (`clip & 1 == 0`). It never
  clears it.
- **Per shot:** if the LEFT bit is set: clear it, player anim ATTACK1, shot
  origin = eye − 5·right, event `events/elite_left.sc`. Otherwise: set it,
  player anim ATTACK2, origin = eye + 5·right, event
  `events/elite_right.sc`. The direction basis is `v_angle + punch` as usual.
  Only the source point moves.
- **Event args (both events):** fparam1 = `now − m_flLastFire` as computed
  before step 5 (if `m_flLastFire` was 0 this is just `now`), fparam2 =
  spread offset x, iparam1 = `int(spread offset y · 100)`, iparam2 = clip
  after the decrement, bparam1 = bparam2 = 0. The client picks the
  shootleft/shootright anim from these. The server sends no anim.
- In this fire routine, `NPA = NSA = 0.075` is written **before** the clip
  decrement and the trace. The net state is the same.
- Deploy anim 15.

### 8.3 SMGs: mac10, tmp, mp5navy, ump45, p90

Full auto. The fire routine runs: `m_bDelayFire = true`, `shots += 1`,
`acc = f(shots) + base`, then `if acc > cap: acc = cap`. Then the empty
check, then the shot. The spread uses the accuracy **before** this update.

| | f(shots) | division | base | cap | deploy acc | deploy resets | reload resets |
|---|---|---|---|---|---|---|---|
| mac10 | shots³ / 200 | **integer** | 0.6 | 1.65 | 0.15 | delayfire = false | acc 0, shots 0 |
| tmp | shots³ / 200 | **integer** | 0.55 | 1.4 | 0.2 | shots 0, delayfire false | acc 0.2, shots 0 |
| mp5navy | shots² / 220.1 | **float** (the divisor is a double in the original) | 0.45 | 0.75 | 0.0 | delayfire false | acc 0, shots 0 |
| ump45 | shots² / 210 | **integer** | 0.5 | 1.0 | 0.0 | delayfire false | acc 0, shots 0 |
| p90 | shots² / 175 | **integer** | 0.45 | 1.0 | 0.2 | shots 0, delayfire false | acc 0.2, shots 0 |

Note: mac10, mp5navy and ump45 do **not** reset shots on deploy. None of the
five clears `m_bDelayFire` on reload.

Spread (check order left to right; the first that matches wins):

| | air | speed > X | otherwise |
|---|---|---|---|
| mac10 | 0.375·acc | – | 0.03·acc |
| tmp | 0.25·acc | – | 0.03·acc |
| mp5navy | 0.2·acc | – | 0.04·acc |
| ump45 | 0.24·acc | – | 0.04·acc |
| p90 | 0.3·acc | speed > 170: 0.115·acc | 0.045·acc |

No ducking case for these.

KickBack rows (parameter order as in §4.5: upBase, latBase, upMod, latMod,
upMax, latMax, dirChange). The check order is **air, moving, ducking,
standing**:

| | air | moving | ducking | standing |
|---|---|---|---|---|
| mac10 | 1.3, 0.55, 0.4, 0.05, 4.75, 3.75, 5 | 0.9, 0.45, 0.25, 0.035, 3.5, 2.75, 7 | 0.75, 0.4, 0.175, 0.03, 2.75, 2.5, 10 | 0.775, 0.425, 0.2, 0.03, 3.0, 2.75, 9 |
| tmp | 1.1, 0.5, 0.35, 0.045, 4.5, 3.5, 6 | 0.8, 0.4, 0.2, 0.03, 3.0, 2.5, 7 | 0.7, 0.35, 0.125, 0.025, 2.5, 2.0, 10 | 0.725, 0.375, 0.15, 0.025, 2.75, 2.25, 9 |
| mp5navy | 0.9, 0.475, 0.35, 0.0425, 5.0, 3.0, 6 | 0.5, 0.275, 0.2, 0.03, 3.0, 2.0, 10 | 0.225, 0.15, 0.1, 0.015, 2.0, 1.0, 10 | 0.25, 0.175, 0.125, 0.02, 2.25, 1.25, 10 |
| ump45 | 0.125, 0.65, 0.55, 0.0475, 5.5, 4.0, 10 | 0.55, 0.3, 0.225, 0.03, 3.5, 2.5, 10 | 0.25, 0.175, 0.125, 0.02, 2.25, 1.25, 10 | 0.275, 0.2, 0.15, 0.0225, 2.5, 1.5, 10 |
| p90 | 0.9, 0.45, 0.35, 0.04, 5.25, 3.5, 4 | 0.45, 0.3, 0.2, 0.0275, 4.0, 2.25, 7 | 0.275, 0.2, 0.125, 0.02, 3.0, 1.0, 9 | 0.3, 0.225, 0.125, 0.02, 3.25, 1.25, 8 |

The ump45 air row really has upBase 0.125.

Other per-shot facts:

| | EF_MUZZLEFLASH | TWI after shot | event iparam1/2 | bparam1 |
|---|---|---|---|---|
| mac10 | yes | 2.0 | `int(punch.x·100)`, `int(punch.y·100)` | 0 |
| tmp | **no** (silenced) | 2.0 | same | 5 (1-bit field, so it arrives as 1) |
| mp5navy | yes | 2.0 | same | 0 |
| ump45 | yes | 2.0 | same | 0 |
| p90 | yes | 2.0 | same | 5 (arrives as 1) |

fparam1/2 = spread offset x/y and bparam2 = 0 for all five.
Reload anim 1, deploy anim 2. Idle: when `TWI ≤ 0`, anim 0, `TWI = 20`
(even with an empty clip).

### 8.4 Rifles: galil, famas, sg552, aug, m249

The fire routine has the same shape as §8.3: `m_bDelayFire = true`,
`shots += 1`, `acc = shots³ DIV divisor + base`, cap. **All divisors are
integers** in the original (integer division). The spread uses the accuracy
before the update.

| | divisor | base | cap | deploy acc | deploy resets | reload resets |
|---|---|---|---|---|---|---|
| galil | 200 | 0.35 | 1.25 | 0.2 | shots 0 | acc 0.2, shots 0, delayfire false |
| famas | 215 | 0.3 | 1.0 | 0.2 | shots 0, burst counter 0, burst time 0 | acc **0**, shots 0, delayfire false |
| sg552 | 220 | 0.3 | 1.0 | 0.2 | shots 0 | acc 0.2, shots 0, delayfire false, unzoom |
| aug | 215 | 0.3 | 1.0 | 0.2 | shots 0 | acc **0**, shots 0, delayfire false, unzoom |
| m249 | 175 | 0.4 | 0.9 | 0.2 | shots 0 | acc 0.2, shots 0, delayfire false |

The m249 uses shots³ too (not shots²).

Spread:

| | air | speed > 140 | otherwise |
|---|---|---|---|
| galil | 0.04 + 0.3·acc | 0.04 + 0.07·acc | 0.0375·acc |
| famas | 0.03 + 0.3·acc | 0.03 + 0.07·acc | 0.02·acc |
| sg552 | 0.035 + 0.45·acc | 0.035 + 0.075·acc | 0.02·acc |
| aug | 0.035 + 0.4·acc | 0.035 + 0.07·acc | 0.02·acc |
| m249 | 0.045 + 0.5·acc | 0.045 + 0.095·acc | 0.03·acc |

Famas in full-auto mode adds **+0.01** to whichever value was picked. Burst
mode does not add it.

KickBack. Check order: galil / famas / sg552 / aug use **moving, air,
ducking, standing** (like ak47/m4a1). m249 uses **air, moving, ducking,
standing**:

| | first row (galil/famas/sg552/aug: moving; m249: air) | second row (galil/famas/sg552/aug: air; m249: moving) | ducking | standing |
|---|---|---|---|---|
| galil | 1.0, 0.45, 0.28, 0.045, 3.75, 3.0, 7 | 1.2, 0.5, 0.23, 0.15, 5.5, 3.5, 6 | 0.6, 0.3, 0.2, 0.0125, 3.25, 2.0, 7 | 0.65, 0.35, 0.25, 0.015, 3.5, 2.25, 7 |
| famas | 1.0, 0.45, 0.275, 0.05, 4.0, 2.5, 7 | 1.25, 0.45, 0.22, 0.18, 5.5, 4.0, 5 | 0.575, 0.325, 0.2, 0.011, 3.25, 2.0, 8 | 0.625, 0.375, 0.25, 0.0125, 3.5, 2.25, 8 |
| sg552 | 1.0, 0.45, 0.28, 0.04, 4.25, 2.5, 7 | 1.25, 0.45, 0.22, 0.18, 6.0, 4.0, 5 | 0.6, 0.35, 0.2, 0.0125, 3.7, 2.0, 10 | 0.625, 0.375, 0.25, 0.0125, 4.0, 2.25, 9 |
| aug | 1.0, 0.45, 0.275, 0.05, 4.0, 2.5, 7 | 1.25, 0.45, 0.22, 0.18, 5.5, 4.0, 5 | 0.575, 0.325, 0.2, 0.011, 3.25, 2.0, 8 | 0.625, 0.375, 0.25, 0.0125, 3.5, 2.25, 8 |
| m249 | 1.8, 0.65, 0.45, 0.125, 5.0, 3.5, 8 | 1.1, 0.5, 0.3, 0.06, 4.0, 3.0, 8 | 0.75, 0.325, 0.25, 0.025, 3.5, 2.5, 9 | 0.8, 0.35, 0.3, 0.03, 3.75, 3.0, 9 |

The galil rows are identical to the m4a1 rows in §4.5.

Other per-shot facts (all have EF_MUZZLEFLASH; fparam1/2 = spread offset x/y,
bparam2 = 0):

| | TWI after shot | iparam1/2 | bparam1 |
|---|---|---|---|
| galil | 1.28 | `int(punch.x·10000000)`, `int(punch.y·10000000)` | 0 |
| famas | 1.1 | `int(punch.x·10000000)`, `int(punch.y·10000000)` | 0 |
| sg552 | 2.0 | `int(punch.x·100)`, `int(punch.y·100)` | 5 (arrives as 1) |
| aug | 1.9 | same ×100 | 0 |
| m249 | 1.6 | same ×100 | 0 |

The ×10⁷ galil/famas values do not fit the 18-bit signed iparam delta field.
**UNVERIFIED** what reaches the client. The stock client event code
probably ignores them.

Reload anim: 1 (galil, famas, sg552, aug), 3 (m249). Deploy anim: 2
(galil, famas, sg552, aug), 4 (m249). Idle: when `TWI ≤ 0`, anim 0,
`TWI = 20`.

**galil.** Attack2 does nothing (masked out anyway). The underwater
"click instead of fire" (§3.1 step 7) applies to galil and famas.
(`REGAMEDLL_ADD` only changes the event flags underwater.)

**sg552 / aug zoom** (attack2):
- If FOV is 90, FOV = 55, otherwise FOV = 90. Both `m_iFOV` and `pev->fov`
  are set. `NSA = 0.3`.
- No sound.
- The original does not call ResetMaxSpeed (see §8.1).
- Cycle time is chosen by `pev->fov` at the shot: 90 → 0.0825, otherwise
  0.135.
- Zoom does not change the spread.
- Reload while zoomed calls the zoom toggle once (→ 90, `NSA = 0.3`).

**famas burst:**
- **Toggle (attack2):** if burst bit `WPNSTATE_FAMAS_BURST_MODE` (16) is set,
  clear it and centre-print `#Switch_To_FullAuto`. Otherwise set it and print
  `#Switch_To_BurstFire`. `NSA = 0.3`.
- **First round (burst mode):** before the usual update, the burst counter is
  set to 0 and cycle = 0.55. It is a normal shot (shots/accuracy update,
  KickBack, event) with damage **34**. After the KickBack: burst counter = 1,
  `m_fBurstSpread` = this round's spread, `m_flFamasShoot = now + 0.05`
  (absolute time).
- **Extra rounds:** in ItemPostFrame step 2, if `m_flFamasShoot ≠ 0` and
  `now > m_flFamasShoot` (strict), fire one extra round:
  - `clip −= 1`. If that goes below 0: clip = 0, counter = 3, time = 0,
    stop.
  - Original only: the reserve 556 ammo also drops by 1 for each extra round.
    The fixed build removed this bug.
  - Direction basis `v_angle + punch` at that moment, seed = `random_seed` of
    the command that runs it.
  - Spread = `m_fBurstSpread`, damage **30**, range mod 0.96, pen 2, 556,
    distance 8192.
  - The same famas event with the same argument layout (×10⁷ punch,
    bparams 0). EF_MUZZLEFLASH, player attack anim.
  - **No** KickBack, no shots/accuracy change, no timer change.
  - Then counter += 1. If it is not 3, the next round is due at `now + 0.1`.
    Otherwise time = 0.
- So a burst is 3 rounds at t = 0, > 0.05, > 0.15.
- Reload and auto-reload are blocked while `m_flFamasShoot ≠ 0`.
- Famas reload calls the burst toggle if FOV ≠ 90. That never happens in
  practice, but the quirk is real.

### 8.5 Snipers: scout, g3sg1, sg550

**Zoom (attack2, all three).** `m_iFOV`/`pev->fov`: 90 → 40, 40 → 15,
15 → 90. Any other FOV value: no change in the original. The fixed build
maps any other value to 90. Then ResetMaxSpeed, play `weapons/zoom.wav`
(item channel, volume 0.2, attenuation 2.4), `NSA = 0.3`.
**Reload while zoomed** (`pev->fov ≠ 90`): set FOV to 15, then call the zoom
(→ 90, sound, max speed reset, `NSA = 0.3`).
Max speed: scout 260 / 220, g3sg1 210 / 150, sg550 210 / 150 (zoomed =
`m_iFOV ≠ 90`).

**scout.**
- Deploy: no accuracy (the scout has none). `NPA = m_flNextAttack = 1.25`,
  `NSA = 1.0` (after DefaultDeploy, which set `m_flNextAttack = 0.75`). Anim 4.
- Spread: air 0.2, speed > 170 0.075, ducking 0.0, otherwise 0.007.
  **+0.025 if not zoomed** (`pev->fov == 90`).
- If zoomed at the shot: `m_bResumeZoom = true`, `m_iLastZoom = m_iFOV`,
  `m_iFOV = 90`. Unlike the AWP, `pev->fov` is not written here. It follows
  `m_iFOV` at the next UpdateClientData (the end-of-frame FOV sync). The
  zoom comes back when `NPA ≤ 0` (§3.1 step 3).
- Shot: 75 damage, 0.98, pen 3, 762, distance 8192. **No EF_MUZZLEFLASH.**
  `NPA = NSA = 1.25`, `TWI = 1.8`. Recoil `punch.x −= 2`.
- Event: fparam1/2 = **spread offset x·1000, y·1000**. **angles = the
  player's `pev->angles`** (so FEVENT_ANGLES is set). iparam1 = iparam2 =
  `int(punch.x·100)`. bparams 0.
- Reload: anim 3, 2.0 s, no accuracy.
- Idle: if clip, anim 0, `TWI = 60`.

**g3sg1** (semi-automatic by cycle time only; there is no refusal rule).
- Deploy: `acc = 0.2`, anim 4. No extra timers.
- Base spread: air 0.45, moving (speed > 0) 0.15, ducking 0.035,
  otherwise 0.055. +0.025 if `pev->fov == 90`. There is no unzoom on shot.
- Accuracy **in the fire routine, before the trace**: if
  `m_flLastFire ≠ 0`: `acc = (now − m_flLastFire)·0.3 + 0.55`, capped at
  0.98 (no minimum). Otherwise `acc = 0.98`. Then `m_flLastFire = now`
  (also on an empty clip).
- The spread passed to the trace is `(1 − acc) · base`, using the **new**
  accuracy. This is unlike every other gun.
- Shot: 80, 0.98, pen 3, 762, 8192. EF_MUZZLEFLASH. `TWI = 1.8`.
- Event: spread offset x, y; iparam1 = iparam2 = `int(punch.x·100)`;
  bparams 0.
- Recoil, using the shared seed:
  1. `r = SR(random_seed + 4, 0.75, 1.75)`; `punch.x −= r + 0.25·punch.x`,
     with punch.x read before the change.
  2. `punch.y += SR(random_seed + 5, −0.75, 0.75)`.

  `SR` truncates its range to an integer, so the y term is uniform in
  [−0.75, 0.25), not [−0.75, 0.75).
- Reload: anim 3, 3.5 s, `acc = 0.2` (no effect, because the next shot
  recomputes it).
- Idle: if clip, anim 0, `TWI = 60`.

**sg550.**
- Deploy: the original does **not** touch accuracy. Spawn sets `acc = 0.9`
  and `m_flLastFire = 0`. The fixed build sets 0.9 on deploy. Anim 4. No
  extra timers.
- Spread from the accuracy **before** this shot's update:
  - air `0.45·(1−acc)`
  - moving (speed > 0) **0.15** (flat, no accuracy term)
  - ducking `0.04·(1−acc)`
  - otherwise `0.05·(1−acc)`

  +0.025 if `pev->fov == 90`. No unzoom on shot.
- Accuracy update (after the spread was chosen): if `m_flLastFire ≠ 0`,
  `acc = (now − m_flLastFire)·0.35 + 0.65`, capped at 0.98. There is no
  else-branch: the first shot leaves acc unchanged. Then
  `m_flLastFire = now`.
- Shot: 70, 0.98, pen 2, 556, 8192. EF_MUZZLEFLASH. `TWI = 1.8`.
- Event: spread offset x, y; iparam1 = iparam2 = `int(punch.x·100)`;
  bparam1 = 5 (arrives as 1), bparam2 = 0.
- Recoil (original):
  1. `punch.x −= SR(random_seed + 4, 0.75, 1.25) + 0.25·punch.x`. The
     range 0.5 truncates to 0, so `SR` returns **exactly 0.75**.
  2. `punch.y += SR(random_seed + 5, −0.75, 0.75)` (uniform in
     [−0.75, 0.25)).

  The `REGAMEDLL_ADD` build uses (0.75, 1.75) and KickBack instead.
- Reload: anim 3, 3.35 s, no accuracy reset.
- Idle: if clip, anim 0, `TWI = 60`.

Accuracy is not networked (§3.3). Since the sg550 never resets it on deploy,
a client and server that disagree after a client-side restart may stay
apart until the next shot that has `m_flLastFire ≠ 0`. `m_flLastFire` itself
is sent (`m_fAimedDamage`). **UNVERIFIED** whether this matters in practice.

### 8.6 Shotguns: m3, xm1014

**Deploy:** only DefaultDeploy. m3 anim 6, xm1014 anim 6. No accuracy, no
shots.

**Fire (clip > 0):**
1. `clip −= 1`, EF_MUZZLEFLASH, player attack anim, basis from
   `v_angle + punch`.
2. Pellets go through the old `FireBullets`, **not** FireBullets3: m3 **9**
   pellets, distance 3000; xm1014 **6** pellets, distance 3048. Bullet type
   buckshot, tracer frequency 0, damage argument 0.
3. Each pellet:
   - Pick `x = rf(−.5,.5) + rf(−.5,.5)`, `y = rf(−.5,.5) + rf(−.5,.5)` with
     the **engine RNG** (`RANDOM_FLOAT`, not the shared seed). Repeat while
     `x² + y² > 1`.
   - `dir = fwd + x·cone·right + y·cone·up`, not normalised. Cone: m3
     **0.0675**, xm1014 **0.0725**, the same value on both axes.
   - Trace one line from the eye to `eye + dir·distance`, hitting monsters
     and ignoring the shooter. There is no penetration.
   - On a hit: damage = `int((1 − fraction) · 20)` (linear falloff over the
     full trace length), TraceAttack with type DMG_BULLET (hitgroup
     multipliers apply, §4.6).
4. All pellets add into one multi-damage, applied once after the last
   pellet.
5. The constants M3_DAMAGE / XM1014_DAMAGE (20) are not used in the original.
   The 20 is the buckshot falloff constant.
6. The client draws its own pellets with its own RNG. Pellet directions never
   match between server and client.
7. Event:
   - m3: all args 0 (fparams 0, iparams 0, bparams 0).
   - xm1014: fparam1/2 = a member vector that is never written (so 0, 0),
     iparam1 = **7**, iparam2 = `int(0·100)` = 0, bparam1 = clip now 0,
     bparam2 = 0.
8. Timers:

   | | NPA | NSA | TWI (clip > 0) | TWI (clip now 0) |
   |---|---|---|---|---|
   | m3 | 0.875 | 0.875 | 2.5 | 0.875 |
   | xm1014 | 0.25 | 0.25 | 2.25 | 0.75 |

   Then `m_fInSpecialReload = 0` (firing cancels a reload in progress). The
   original also sets `m_flPumpTime` (m3 0.5, xm1014 0.125) when the clip is
   non-zero. It only matters for the weapon_data `m_flPumpTime` field, which
   CS leaves unused (§3.3).
9. Recoil (only `punch.x`), uses `SRL(seed, lo, hi)`: `g = T[(seed + lo + hi)
   & 0xFF]`, one generator step (§4.3), result `lo + (out mod (hi − lo + 1))`.

   | | on ground (`FL_ONGROUND`) | otherwise |
   |---|---|---|
   | m3 | `punch.x −= SRL(random_seed + 1, 4, 6)` | `SRL(random_seed + 1, 8, 11)` |
   | xm1014 | `SRL(random_seed + 1, 3, 5)` | `SRL(random_seed + 1, 7, 10)` |

**Fire with clip ≤ 0** (original; the `BUILD_LATEST_FIXES` variant differs):
call Reload. If the clip is still 0, play the empty sound. Then `NPA = 1.0`.

**Special reload state machine** (`m_fInSpecialReload`, sent in weapon_data
as 2 bits). It does not use `m_fInReload` or `DefaultReload`. Parameters:

| | start anim | start delay | shell anim | per-shell delay | reload sound |
|---|---|---|---|---|---|
| m3 | 5 | 0.55 | 3 | 0.45 | none in this source (**UNVERIFIED** for the original) |
| xm1014 | 5 | 0.55 | 3 | 0.3 | `weapons/reload1.wav` or `reload3.wav` at random (engine RNG), item channel, volume 1, normal attenuation, pitch 85 + rand(0..31) |

`Reload()`:
- Fail if reserve ≤ 0 or clip == max clip. Fail if `NPA > 0`.
- **State 0:** player reload anim, send start anim, state = 1,
  `NSA = TWI = m_flNextAttack = 0.55`, `NPA = 0.55`.
- **State 1:** fail if `TWI > 0`. Otherwise state = 2, reload sound, send the
  shell anim, `TWI = m_flNextReload = delay`.
- **State 2:** (original: no timer check) `clip += 1`, reserve −= 1
  (`m_rgAmmo` and the `ammo_buckshot` mirror that feeds clientdata
  `ammo_shells`), state = 1. `TWI` is not touched.

Who calls Reload:
- ItemPostFrame's IN_RELOAD branch (§3.1 step 8, needs `NPA < 0`).
- The empty-clip auto-reload (step 9).
- PrimaryAttack on an empty clip.
- The shotgun WeaponIdle, which runs when **`TWI < 0`** (strict):
  - If clip == 0, state == 0 and reserve > 0: Reload.
  - Else if state ≠ 0: if clip ≠ max and reserve > 0, Reload. Otherwise send
    the **pump** anim (4), state = 0, `TWI = 1.5`.
  - Else (state 0, clip > 0): send the idle anim (0). The original does
    **not** set `TWI` here (the fixed build sets 20), so the idle anim is
    re-sent on every WeaponIdle call. That is harmless with skiplocal, but
    `pev->weaponanim` stays 0.

Resulting timeline with no buttons held: start (0.55 s, attack blocked by
`m_flNextAttack`), then per shell: state 1 → 2 with the shell anim when
`TWI < 0`; after `delay`, WeaponIdle adds the shell (state 2 → 1). The next
WeaponIdle sees the still-expired `TWI` and starts the next shell at once.
When full or out of reserve: pump, idle after 1.5 s.

Holding IN_RELOAD gives the same per-shell rate. The shell is added on the
first frame after the shell anim started (state 2 has no timer check in the
original), not at its end.

Pressing attack with clip > 0 during the reload fires normally (once
`NPA ≤ 0`) and resets the state to 0.

Max speed: m3 230, xm1014 240. The underwater click applies (§3.1 step 7).

---

## Appendix A. Shared-random seed table T[0..255]

Read row by row, 16 values per row (decimal, uint32):

```
28985 27138 26457  9451 17764 10909 28790  8716  6361  4853 17798 21977 19643 20662 10834 20103
27067 28634 18623 25849  8576 26234 23887 18228 32587  4836  3306  1811  3035 24559 18399   315
26766   907 24102 12370  9674  2972 10472 16492 22683 11529 27968 30406 13213  2319 23620 16823
10013 23772 21567  1251 19579 20313 18241 30130  8402 20807 27354  7169 21211 17293  5410 19223
10255 22480 27388  9946 15628 24389 17308  2370  9530 31683 25927 23567 11694 26397 32602 15031
18255 17582  1422 28835 23607 12597 20602 10138  5212  1252 10074 23166 19823 31667  5902 24630
18948 14330 14950  8939 23540 21311 22428 22391  3583 29004 30498 18714  4278  2437 22430  3439
28313 23161 25396 13471 19324 15287  2563 18901 13103 16867  9714 14322 15197 26889 19372 26241
31925 14640 11497  8941 10056  6451 28656 10737 13874 17356  8281 25937  1661  4850  7448 12744
21826  5477 10167 16705 26897  8839 30947 27978 27283 24685 32298  3525 12398 28726  9475 10208
  617 13467 22287  2376  6097 26312  2974  9114 21787 28010  4725 15387  3274 10762 31695 17320
18324 12441 16801 27376 22464  7500  5666 18144 15314 31914 31627  6495  5226 31203  2331  4668
12650 18275   351  7268 31319 30119  7600  2905 13826 11343 13053 15583 30055 31093  5067   761
 9685 11070 21369 27155  3663 26542 20169 12161 15411 30401  7580 31784  8985 29367 20989 14203
29694 21167 10337  1706 28578   887  3373 19477 14382   675  7033 15111 26138 12252 30996 21409
25678 18555 13256 23316 22407 16727   991  9236  5373 29402  6117 15241 27715 19291 19888 19847
```

This is an interoperability constant: the client's prediction uses the same
table, so a server with different values produces different spread from what
the client shows.
