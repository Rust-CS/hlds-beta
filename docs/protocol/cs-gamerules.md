# Counter-Strike 1.6 game rules on the wire

This document covers what the server must send and handle so a stock CS 1.6
client gets a working game: team and class menus, HUD, scoreboard, rounds,
money, chat and deaths. It starts where `signon.md` ends, when the client has
sent `spawn` and is in game getting frames. Player physics is in `pmove.md`.

Sources: facts were taken from ReGameDLL_CS (a reimplementation of the stock
`mp.dll` that matches its behaviour), the Xash3D FWGS engine, and the
localisation files of the local Steam install (`cstrike/titles.txt`,
`cstrike/resource/cstrike_english.txt`). Nothing here is copied code. Where
ReGameDLL differs from the stock DLL (its `REGAMEDLL_FIXES`/`_ADD` paths), the
stock behaviour is given. Points that were not confirmed are marked
**UNVERIFIED**.

---

## 0. Conventions

| Type | Wire form |
|---|---|
| `byte` | u8 |
| `char` | i8 (`-1` = `0xFF`) |
| `short` | i16 LE |
| `long` | i32 LE |
| `coord` | i16 LE = `round(value * 8)` (1/8 unit, range ±4096) |
| `angle` | u8 = `value * 256 / 360` |
| `string` | bytes plus a NUL terminator |

A user message is written as `byte id`. If the registered size is `-1`, a
`byte length` of the payload follows. Then comes the payload. For a
fixed-size message there is **no** length byte, and the payload must be
exactly the registered size. The client checks this, and a mismatch breaks
parsing of the rest of the packet.

"MSG_ONE" means the reliable stream of one client. "MSG_ALL" means the
reliable stream of every active client. "MSG_BROADCAST" means the unreliable
datagram of every client. A message is lost if the receiver has not finished
sign-on, so per-client state must be (re)sent at InitHUD/ResetHUD time
(see §1.2).

### 0.1 Message ids used here (our registration order, see `signon.rs`)

| id | name | size | id | name | size |
|---|---|---|---|---|---|
| 66 | CurWeapon | 3 | 98 | ScreenFade | 10 |
| 70 | Health | 1 | 100 | SendAudio | -1 |
| 71 | Damage | 12 | 101 | RoundTime | 2 |
| 72 | Battery | 2 | 102 | Money | 5 |
| 76 | SayText | -1 | 103 | ArmorType | 1 |
| 77 | TextMsg | -1 | 107 | StatusIcon | -1 |
| 79 | ResetHUD | 0 | 108 | BarTime | 2 |
| 80 | InitHUD | 0 | 110 | Crosshair | 1 |
| 81 | ViewMode | 0 | 111 | NVGToggle | 1 |
| 83 | DeathMsg | -1 | 112 | Radar | 7 |
| 84 | ScoreAttrib | 2 | 113 | Spectator | 2 |
| 85 | ScoreInfo | 9 | 114 | VGUIMenu | -1 |
| 86 | TeamInfo | -1 | 119 | AllowSpec | 1 |
| 87 | TeamScore | -1 | 122 | ClCorpse | -1 |
| 88 | GameMode | 1 | 127 | ForceCam | 3 |
| 89 | MOTD | -1 | 128 | ADStop | 0 |
| 90 | ServerName | -1 | 132 | ShadowIdx | 4 |
| 94 | HideWeapon | 1 | 139 | ItemStatus | 1 |
| 95 | SetFOV | 1 | 140 | Location | -1 |
| 96 | ShowMenu | -1 | 144 | ShowTimer | 0 |

### 0.2 Enumerations

| Name | Values |
|---|---|
| Team id (ScoreInfo `teamid`, internal) | 0 UNASSIGNED, 1 TERRORIST, 2 CT, 3 SPECTATOR |
| Team name (TeamInfo, TeamScore) | `"UNASSIGNED"`, `"TERRORIST"`, `"CT"`, `"SPECTATOR"` |
| `deadflag` | 0 DEAD_NO, 1 DEAD_DYING, 2 DEAD_DEAD, 3 DEAD_RESPAWNABLE |
| Observer mode (`iuser1`) | 0 NONE, 1 CHASE_LOCKED, 2 CHASE_FREE, 3 ROAMING, 4 IN_EYE, 5 MAP_FREE, 6 MAP_CHASE |
| TextMsg / ClientPrint destination | 1 NOTIFY, 2 CONSOLE, 3 TALK, 4 CENTER, 5 RADIO |
| HideWeapon bits | 0x01 WEAPONS, 0x02 FLASHLIGHT, 0x04 ALL, 0x08 HEALTH, 0x10 TIMER, 0x20 MONEY, 0x40 CROSSHAIR, 0x80 OBSERVER_CROSSHAIR |
| ScoreAttrib bits | 0x01 DEAD, 0x02 BOMB, 0x04 VIP (0x08 DEFKIT exists only in newer clients) |
| StatusIcon state | 0 HIDE, 1 SHOW, 2 FLASH |
| Menu key bits | key N (1..9) = `1 << (N-1)`, key 0 = `1 << 9` |
| ScreenFade flags | 0x0 IN, 0x1 OUT, 0x2 MODULATE, 0x4 STAYOUT |
| `iuser3` (clientdata, alive player) | 0x01 CAN_SHOOT, 0x02 "FREEZE_TIME_OVER" (set **during** freeze, despite the name), 0x04 IN_BOMB_ZONE, 0x08 HOLDING_SHIELD |

---

## 1. Connection to playing

### 1.1 What `ClientPutInServer` (on `spawn` / `begin`) sets up

When the client becomes active, the game:

1. Reads userinfo prefs: `_vgui_menus` (absent counts as 1; 0 selects the old
   text menus), `_ah` (auto help), `_cl_autowepswitch`.
2. Sets player state: `m_iTeam = UNASSIGNED`, money = `mp_startmoney`
   (clamped to 800..16000, default 800), no `Money` message yet.
3. Sets entity fields: `flags |= FL_SPECTATOR` (others do not get this
   entity, see §2.5), `solid = SOLID_NOT`, `movetype = MOVETYPE_NOCLIP`,
   `effects = EF_NODRAW | EF_NOINTERP`, `takedamage = 0`,
   `deadflag = DEAD_DEAD`, velocity and punchangle zero, `fixangle = 1`,
   `maxspeed = 1`, `model = "models/player.mdl"`, `health = 100`.
4. Picks a view position. If the map has `trigger_camera` entities, it uses
   the first camera's origin, looking at the camera's `target`, and moves to
   the next camera every 6 s. Otherwise it places the player at a CT spawn
   point (`info_player_start`) with angles zero.
5. Sets the joining state to `SHOWLTEXT` (see §1.3).
6. Sends TextMsg to all: dest 1, `"#Game_connected"`, param = name (`%`
   replaced by a space). The client shows "%s connected".

### 1.2 HUD initialisation (first player frame after `spawn`)

The game sends this from the first PreThink after the player is put in
server, which is when the "init HUD" flag is set. All to MSG_ONE, in this
order:

| # | Message | Payload |
|---|---|---|
| 1 | ResetHUD | — |
| 2 | InitHUD | — (first time per connection only) |
| 3 | GameMode | `byte 1` (teamplay) |
| 4 | ViewMode | — (only if `sv_cheats 0`) |
| 5 | ScoreInfo (self) | slot, 0, 0, 0, own teamid. This turns the scoreboard on. |
| 6 | ShadowIdx | `long` model index of `sprites/shadow_circle.spr`. **UNVERIFIED** whether 0 is accepted when that sprite is not precached. |
| 7 | ServerName | `string hostname` |
| 8 | MOTD × n | see §1.2.1 |
| 9 | ScoreInfo × every connected player | §5.1 |
| 10 | TeamScore × 2 | `"TERRORIST"`, T wins, then `"CT"`, CT wins |
| 11 | AllowSpec | `byte allow_spectators` (default 1) |
| 12 | ForceCam | `byte mp_forcecamera!=0`, `byte mp_forcechasecam!=0`, `byte mp_fadetoblack!=0` |
| 13 | for every connected player: TeamInfo, then ScoreAttrib | §5 |
| 14 | Radar × each alive player except self | `byte slot, coord x, coord y, coord z` (optional) |
| 15 | Money | `long account, byte 0` |
| 16 | StatusIcon `"c4"` hide | `byte 0, string "c4"` (or show if carrying the bomb) |
| 17 | RoundTime | `short` seconds left (§3.4) |
| 18 | TeamScore × 2 | `"CT"`, then `"TERRORIST"` (sent again on every ResetHUD) |

Items 1 and 15–18 are sent again on **every** spawn (each Spawn sets the
"init HUD" flag). Items 2–14 are sent once per connection, and again when
the client sends `fullupdate`. Then come the normal per-frame "changed value"
sends (only when the value changed since the last send):

* `HideWeapon` `byte hide_bits`. With `mp_flashlight 0` the FLASHLIGHT bit
  (0x02) is always set, so the first frame sends at least `0x02`.
* `SetFOV` `byte fov` (90 by default).
* `Health` `byte clamp(health,0,255)`, but `1` if `0 < health < 1`.
* `Battery` `short armorvalue`.
* `Damage` (§6.2).

#### 1.2.1 MOTD chunking

`ServerName` goes first. Then the text of `motdfile` (default `motd.txt`) is
sent in pieces of at most **60** characters. Each piece is
`byte is_last, string chunk`, where `is_last` is 0 if more follow and 1 for the
final piece. At most 1536 characters are sent in total. If the file is
missing or empty, no MOTD message is sent at all. The client then skips the
MOTD window. **UNVERIFIED**: a stock client opens the text as HTML if it starts
with an HTML tag, otherwise shows plain text.

### 1.3 Joining state machine

States: `READINGLTEXT`, `SHOWLTEXT`, `SHOWTEAMSELECT`, `PICKINGTEAM`,
`GETINTOGAME`, `JOINED`. Each PreThink does two things, in this order:
(a) the game-rules think shows the team menu if the state is `SHOWTEAMSELECT`,
then (b) the joining think advances the state:

| State | On the player think |
|---|---|
| SHOWLTEXT | Send ShowMenu "clear" (`short 0, char 0, byte 0, string ""`). Then go to SHOWTEAMSELECT. |
| READINGLTEXT | Wait for the attack, attack2 or jump button, then the same as SHOWLTEXT (not reached in normal flow). |
| SHOWTEAMSELECT | The game-rules think sends the team menu (§1.4) and sets the state to PICKINGTEAM. |
| PICKINGTEAM | Wait for `jointeam` / `menuselect`. |
| GETINTOGAME | "Get into game" (§1.7), then go to JOINED. |

So the team menu arrives on the second player frame, after the HUD
initialisation of §1.2. The client needs ResetHUD/InitHUD/GameMode first.
**UNVERIFIED**: the stock client queues the team VGUI menu behind the MOTD
window and shows it when the MOTD is closed.

### 1.4 Team menu

Sent through "show VGUI menu":

* If the player's `_vgui_menus` is not 0, send **VGUIMenu**:
  `byte menu_id, short key_bits, char -1 (display time, forever), byte 0
  (need more), string " "`. The last three fields are what the game sends.
  **UNVERIFIED** whether the stock client needs them, so send them.
* Otherwise send **ShowMenu** with the same keys:
  `short key_bits, char -1, byte 0, string "#<menu name>"`. The client looks
  up the `#name` in `titles.txt` and shows that text (e.g. `Team_Select` →
  "Select a team / 1. Terrorist Force / 2. Counter-Terrorist Force /
  5. Auto-select"). ShowMenu text is limited to about 175 bytes per message.
  For longer text, send `need_more = 1` on all but the last piece.

| Situation | menu_id | key_bits | old-menu name |
|---|---|---|---|
| First join, `allow_spectators 0` | 2 (Team) | 1,2,5 = `0x013` | `#Team_Select` |
| First join, `allow_spectators 1` | 2 | 1,2,5,6 = `0x033` | `#Team_Select_Spect` |
| `chooseteam` while joined, alive, not freeze | 2 | 1,2,5,0 = `0x213` | `#IG_Team_Select` |
| `chooseteam` while joined, dead or freeze | 2 | 1,2,5,6,0 = `0x233` | `#IG_Team_Select_Spect` |
| Class menu after choosing T | 26 (Class_T) | 1..5 = `0x01F` | `#Terrorist_Select` |
| Class menu after choosing CT | 27 (Class_CT) | 1..5 = `0x01F` | `#CT_Select` |

Other VGUI ids: 4 MapBriefing, 28 Buy, 29 Buy_Pistol, 30 Buy_ShotGun,
31 Buy_Rifle, 32 Buy_SubMachineGun, 33 Buy_MachineGun, 34 Buy_Item. Ids above
34 always go as VGUIMenu, even when `_vgui_menus` is 0.

### 1.5 Team-selection commands

| Command | Accepted when | Effect |
|---|---|---|
| `jointeam N` | the player's menu is not "choose appearance" (else center `#Command_Not_Available`) | Choose team N (§1.5.1). On success the menu becomes "choose appearance" (or OFF for N=3/6). On failure the team menu is shown again. |
| `joinclass N` | the menu is "choose appearance" (else center `#Command_Not_Available`) | Choose appearance N (§1.6). |
| `menuselect N` | always parsed | If the menu is "choose team" and the client uses old menus, the same as `jointeam N`. If the menu is "choose appearance" and the client uses old menus, the same as `joinclass N`. `menuselect 10` (key 0) closes the current menu. With VGUI on, `menuselect` for the team or class menu is ignored, because the VGUI client sends `jointeam`/`joinclass` itself. |
| `chooseteam` | not in the class menu | If the team was already changed this round and the player is dead: center `#Only_1_Team_Change`. Otherwise show the in-game team menu (§1.4) with the menu set to "choose team". |

Team slots: 1 = TERRORIST, 2 = CT, 3 = VIP (only on `as_` maps), 5 = auto,
6 = SPECTATOR. Anything else fails.

#### 1.5.1 Choose team N

1. **Auto (5)**: if T count < CT count, pick T. If T count > CT count, pick
   CT. If equal, pick the team with fewer round wins. If still equal, pick at
   random. If the picked team is full, take the other one. If both are full,
   fail.
2. **Spectator (6)**: if `allow_spectators 0`, center `#Cannot_Be_Spectator`
   and fail. If already a spectator, succeed with no change. This is only
   allowed during freeze time or when dead (otherwise center
   `#Cannot_Be_Spectator`, fail). An alive player is killed first (and given
   back the frag). Then: team = SPECTATOR, state = JOINED, money = 0 +
   `Money(0, 0)`, ScoreInfo to all with **teamid 0**, TeamInfo
   `"SPECTATOR"` to all, ScoreAttrib, the player is moved to a spawn spot of
   the old team and starts observing (§6.5). Succeed.
3. **Full**: a team is full when its player count ≥ the number of its spawn
   entities (T: `info_player_deathmatch`, CT: `info_player_start`). Center
   `#Terrorists_Full` / `#CTs_Full`, fail.
4. **Stacked** (`mp_limitteams`, default 2, 0 = off; changing to one's own
   team is never stacked). Let `L` be the limit. Coming from T/CT:
   stacked if `new+1 > other + L - 1`. Coming from UNASSIGNED/SPECTATOR:
   stacked if `new+1 > other + L`. Center `#Too_Many_Terrorists` /
   `#Too_Many_CTs`, fail.
5. If the team was already changed this round and the player is dead: center
   `#Only_1_Team_Change`, fail.
6. Coming from SPECTATOR: money = `mp_startmoney`, entity back to the
   "connected" fields of §1.1 (noclip, nodraw, DEAD_DEAD), state =
   GETINTOGAME, maxspeed 1.
7. Send the class menu (§1.4), menu = "choose appearance". If alive, kill the
   player (a normal death with DeathMsg and frag −1).
8. team = N, "team changed this round" = true, TeamInfo to **all**
   (`byte slot, string name`), ScoreAttrib to all (when the team is not
   UNASSIGNED). TextMsg to all, dest 1: `"#Game_join_terrorist"` or
   `"#Game_join_ct"`, param = name. Succeed.

### 1.6 Choose appearance N (`joinclass` / class menu)

| N | T model | CT model |
|---|---|---|
| 1 | `terror` | `urban` |
| 2 | `leet` | `gsg9` |
| 3 | `arctic` | `sas` |
| 4 | `guerilla` | `gign` |
| other (5 = auto) | random 1..4 | random 1..4 |

1. Close the menu. If the state was PICKINGTEAM, set it to GETINTOGAME. If
   already JOINED, check the win conditions.
2. Set the userinfo key `model` to the name above, if it differs. The engine
   then sends `svc_updateuserinfo` for that slot to every client. The client
   draws `models/player/<model>/<model>.mdl` from this key. The entity's own
   `modelindex` stays the precached `models/player.mdl`. `body` = 0.
3. Models `models/player/{terror,leet,arctic,guerilla,urban,gsg9,sas,gign,vip}/*.mdl`
   must be in the precache list. **UNVERIFIED**: the stock DLL precaches all
   of them unconditionally.
4. On every spawn the model key is set again from the stored choice. A
   player who edits the `model` userinfo is overridden on the next userinfo
   change.

### 1.7 Get into game

Run once from the joining think in GETINTOGAME: set state JOINED, FOV 90,
reset maxspeed (§3.5). Then:

* If the player may spawn now (§2.4): Spawn (§2.3), check the win conditions
  (§3.2). This is the moment "Game Commencing" can start.
* Otherwise: `deadflag = DEAD_RESPAWNABLE`, `flags = FL_SPECTATOR|FL_CLIENT`
  (keeping proxy/fake bits), start observing at the current position,
  check the win conditions, TeamInfo to all, ScoreInfo to all.

---

## 2. Spawning

### 2.1 Spawn points

| Team | Entity class |
|---|---|
| CT | `info_player_start` |
| T | `info_player_deathmatch` |
| VIP | `info_vip_start` (falls back to CT) |

Selection: keep a "last used" pointer for each team. Walk the class's
entities in entity order, starting after the last used one and wrapping
around. Take the first spot whose origin is not `(0,0,0)` and that has no
other player entity within **64 units** of its origin. If none is free, take
the spot after the last used one anyway and deal 200 generic damage to every
other player within 64 units (they die). If the team has no spots, use the
first `info_player_deathmatch`. If there is none, log an error and use the
world origin.

Placement: `origin = spot.origin + (0,0,1)`, `angles = spot.angles`,
`v_angle = 0`, `velocity = 0`, `punchangle = 0`, `fixangle = 1` (the client
snaps its view to `angles`).

### 2.2 Buy zone icon

A player is "in the buy zone" if the map has a `func_buyzone` brush the
player touches, or, on maps with **no** `func_buyzone`, if the player is
within 200 units of a spawn entity of their own team. When this state
changes, send:

* enter: StatusIcon `byte 1, string "buyzone", byte 0, byte 160, byte 0`
  (r,g,b)
* leave: StatusIcon `byte 0, string "buyzone"` (no colour bytes when hiding)

Buying is allowed while in the zone, alive, and
`time − round_start ≤ mp_buytime*60` seconds (default 1.5 min, minimum 15 s).
`round_start` is reset at the **end** of freeze time, so buy time runs from
freeze end. Outside the buy time, center `#Cant_buy` with param
`"<seconds>"`.

### 2.3 What Spawn sets (alive player)

Entity: `health = 100`, `max_health = 100`, `armorvalue = 0` (armor is
kept if the player survived the last round), `takedamage = DAMAGE_AIM`,
`solid = SOLID_SLIDEBOX`, `movetype = MOVETYPE_WALK`, `flags = FL_CLIENT`
(keeping only FL_PROXY), `effects = 0`, `deadflag = DEAD_NO`,
`iuser1 = iuser2 = iuser3 = 0`, `view_ofs = (0,0,17)` (VEC_VIEW),
`friction = 1`, `gravity = 1`, `fov = 90`, hull = standing,
`sequence = idle`, `modelindex = models/player.mdl`, physinfo keys
`slj=0`, `hl=1`. The suit bit `weapons |= 1<<31` (WEAPON_SUIT) is set.
**UNVERIFIED** for the CS client: the HL SDK client draws health/armor only
when bit 31 of `clientdata.weapons` is set. Spawn point as in §2.1.

Messages on spawn, in this order:

1. StatusIcon hide `"c4"` / `"defuser"` (if relevant).
2. `svc_roomtype` `short room_type`.
3. NVGToggle `byte 0` (to self and to anyone observing this player).
4. BarTime `short 0` (clears any progress bar).
5. ScoreAttrib to all: `slot, 0` (or the bomb/VIP bits).
6. TeamInfo to all: `slot, team name`.
7. ScoreInfo to all: `slot, frags, deaths, 0, teamid`.
8. ScreenFade to self: duration 4 (0.001 s × 4096), hold 0, flags 0,
   rgba 0,0,0,0. This clears a death fade.
9. RoundTime `short` seconds left.
10. On the next PreThink: everything from §1.2 marked "every spawn"
    (ResetHUD, Money, StatusIcon c4, RoundTime, TeamScore × 2), then the
    changed HideWeapon / Health / Battery / SetFOV.

The HideWeapon bits WEAPONS|HEALTH|TIMER|MONEY|CROSSHAIR are cleared on
spawn. WEAPONS is set again if the player died last round (no weapons yet).
It clears once the spawn equipment is given. Equipment (knife plus
`glock18` for T or `usp` for CT, with ammo) and the matching
WeaponList/CurWeapon/AmmoX traffic belong to the weapons spec and are out of
scope here.

### 2.4 May the player spawn now?

A player spawns at most once per round (a spawn counter is reset at round
restart). A late joiner is refused if **both** teams have players and more
than **20 s** have passed since `round_start`. With `mp_fadetoblack 1`, a
refused player also gets ScreenFade(3 s, hold 3 s, alpha 255,
OUT|STAYOUT).

### 2.5 Visibility of non-playing players

When building the packet entity list for a client, skip any other entity
that has `EF_NODRAW`, or has `FL_SPECTATOR` in `flags`. Always send the
client's own entity. Observers and connecting/unassigned players are
therefore invisible to everyone else. For the player entity_state, CS also
sends `spectator = (flags & FL_SPECTATOR) != 0` and `health`.

---

## 3. Rounds

### 3.1 Cvars and limits (stock clamps)

| Cvar | Default | Clamp | Meaning |
|---|---|---|---|
| `mp_freezetime` | 6 | 0..60 s | freeze at round start |
| `mp_roundtime` | 5 | 1..9 min | round length after freeze |
| `mp_buytime` | 1.5 | ≥ 0.25 min | buy window after freeze end |
| `mp_c4timer` | 45 | 10..90 s | — |
| `mp_limitteams` | 2 | 0..20 | §1.5.1 |
| `mp_startmoney` | 800 | 800..16000 | — |
| `mp_friendlyfire` | 0 | | |
| `mp_fadetoblack` | 0 | | |
| `allow_spectators` | 1 | | |
| `sv_restart` / `sv_restartround` | 0 | 1..60 s | §3.6 |

The game also forces `sv_accelerate 5`, `sv_friction 4`, `sv_stopspeed 75`
(checked about once per second, and at each round restart) and
`sv_clienttrace 1`.

### 3.2 Win conditions ("CheckWinConditions")

They are checked when a player dies, joins, changes team, leaves, or
finishes the class menu. If a winner is already decided this round, nothing
happens. Count, among players with team T or CT: the total per team, the
"spawnable" ones per team (not in the class menu), and the alive/dead ones
per team (alive = `deadflag == DEAD_NO`).

Checks, in this order (VIP, prison, bomb and hostage checks omitted):

1. **Needed players**. If spawnable T == 0 or spawnable CT == 0: send TextMsg
   to all, dest 2, `"#Game_scoring"`, and set "needed players". Scores do
   not count. If the game has not started yet and both teams now have
   spawnable players, run **Game Commencing** (§3.3) and stop.
2. **Team elimination** (needs both teams non-empty with spawnable players):
   * alive T == 0, dead T > 0, alive CT > 0, and no C4 is planted → **CTs
     win**.
   * else alive CT == 0 and dead CT > 0 → **Ts win**.
   * If the teams are not both populated and alive CT == 0 and alive T == 0
     → **Round draw**.
   All of these use the restart delay **5 s**.

### 3.3 Round end events

"Terminate round (delay, status)" records the win status and sets
`restart_time = now + delay`. The game-rules think calls Restart Round
(§3.4) when `now ≥ restart_time`.

| Event | SendAudio (MSG_BROADCAST, sender 0, pitch 100) | Team-money add | Score | Center TextMsg (dest 4, to all) |
|---|---|---|---|---|
| CTs win (elimination) | `%!MRAD_ctwin` | CT += 3250 on bomb maps, else 3000 | CT wins +1 (only if not "needed players"), then TeamScore × 2 to all | `#CTs_Win` |
| Ts win (elimination) | `%!MRAD_terwin` | T += 3250 on bomb maps, else 3000 | T wins +1 (same rule) | `#Terrorists_Win` |
| Round draw | `%!MRAD_rounddraw` | — | — | `#Round_Draw` |
| Time up on a bomb map | `%!MRAD_ctwin` | CT += 3250. Ts **alive** at that moment get no team money next round. | CT +1 | `#Target_Saved` |
| Time up on a hostage map | `%!MRAD_terwin` | T += 3250 | T +1 | `#Hostages_Not_Rescued` |
| Game Commencing | — | — | — | `#Game_Commencing` (delay **3 s**, status DRAW, "complete reset", game started; freeze ends at once) |
| `sv_restart N` | — | — | — | `#Game_will_restart_in` with params `"N"`, `"SECOND"`/`"SECONDS"`. Also dest 2 `#Game_will_restart_in_console` with the same params. Delay N, complete reset. The cvars are set back to 0. |

TeamScore payload: `string team name, short wins`. When scores change, send
`"CT"` first, then `"TERRORIST"`, to all.

The center text is a `#key`. The client looks up `titles.txt` (e.g.
`CTs_Win` → `#Cstrike_TitlesTXT_CTs_Win` → localised "Counter-Terrorists
Win!").

**Time up on a map with no objective**: the stock game does **not** end the
round. It pushes `round_start` 60 s later and checks again, and the HUD
timer stays at 0:00. Ending the round as a draw is a common server option
(ReGameDLL `mp_roundover`), but it is not stock behaviour.

The round time is up when `round_time_secs − (now − round_start) ≤ 0`, no
winner is set yet, and no C4 is planted.

### 3.4 Restart Round (new round)

When `restart_time` is reached:

1. Increment rounds played. Count the teams. If one team has ≥ 2 more
   players than the other for a whole round and `mp_autoteambalance` is on,
   balance the teams next round (center `#Auto_Team_Balance_Next_Round` one
   round before).
2. If this is a **complete reset** (Game Commencing, sv_restart): reset the
   T/CT wins and the loss streaks to 0, send TeamScore × 2 to all, and for
   each player: frags = deaths = 0, money = `mp_startmoney`, `Money(acct, 1)`,
   ScoreInfo to all `slot,0,0,0,teamid`, remove all items.
3. `freeze = true`, re-read the cvars, `round_time_secs = mp_freezetime`
   (the HUD timer counts down the freeze first).
4. Loss bonus and team money (§4.2).
5. `round_start = now`.
6. For every player: reset the spawn counter and the "team changed" flag.
   Add the team money (§4.2), which sends Money. If team is T or CT, drop or
   remove C4, then **respawn**: Spawn (§2.3) unless the player is in the class
   menu. Dead players come back to life. Survivors respawn too, with their
   items kept.
7. Clear the round variables: win status NONE, team money 0, restart time 0.

### 3.5 Freeze time

* During freeze, every non-observer gets `maxspeed = 1` (the `maxspeed` field
  in `clientdata` and the entity; client prediction uses it). Observers get
  900. Otherwise maxspeed comes from the active weapon (240 with no
  weapon / knife-like default, 227 for VIP). The player is not FL_FROZEN.
  The view can still turn, and jumping is still possible. **UNVERIFIED**:
  the stock client/pmove does not block jumping during freeze.
* Shooting is blocked: "can shoot" is false. In clientdata (with
  `sendweapons`), `iuser3` gets 0x02 during freeze and 0x01 only when
  shooting is allowed.
* The HUD timer shows the freeze countdown from RoundTime sent at spawn.

**Freeze end** (when `round_time_secs − (now − round_start) ≤ 0` while
frozen):

1. `freeze = false`, `round_start = now`, `round_time_secs = mp_roundtime*60`.
2. Pick one radio line at random for both teams: `%!MRAD_MOVEOUT`,
   `%!MRAD_LETSGO`, `%!MRAD_LOCKNLOAD` or `%!MRAD_GO`.
3. For each JOINED player: the first T and the first CT found "say" the
   line. That is SendAudio MSG_ONE to every teammate (alive or dead), and to
   spectators in chase/in-eye mode watching a teammate:
   `byte sender_slot, string "%!MRAD_GO", short 100` (pitch). Dead speakers
   are skipped. Non-spectators get the maxspeed reset (normal speed) and
   "can shoot" = true.
4. Every player gets RoundTime `short mp_roundtime*60`.

RoundTime payload: `short seconds` remaining (never negative). The client
counts down locally.

### 3.6 Game start and waiting for players

* On map load, freeze is true and `round_time_secs = mp_freezetime`. The
  timer runs even with no players.
* With players on only one team, they spawn and play, but every win check
  only prints `#Game_scoring` (console). Elimination is still checked only
  when both teams are populated, so nothing ends.
* When the first player of the second team finishes the class menu, the win
  check runs Game Commencing: center `#Game_Commencing`, a draw with a 3 s
  delay and complete reset. Then a fresh round 1 starts with freeze time.
* `sv_restart N` / `sv_restartround N` (checked about once per second):
  §3.3 row. After N s comes a complete-reset restart.

---

## 4. Money

### 4.1 Money message

`Money` (fixed 5 bytes): `long amount, byte flash`. `flash = 1` makes the
HUD show the "+/−" change animation, `0` sets the value silently. The game
sends `flash 0` at HUD init and on spectator join, and `flash 1` for every
in-game change. The amount is clamped to **0..16000** before sending.

`BlinkAcct` `byte count` makes the money HUD blink (used when the player
cannot afford an item).

### 4.2 Rewards

| Cause | Amount | To |
|---|---|---|
| Start / join / complete reset | = `mp_startmoney` (800) | player |
| Kill enemy | +300 | killer |
| Kill teammate | −3300, plus center `#Killed_Teammate`, console `#Game_teammate_kills` with param = TK count. 3 TKs with `mp_autokick 1` → kick. | killer |
| Win by elimination | 3000 (3250 on bomb maps) | winning team |
| Bomb map time up | 3250 to CT. Alive Ts get no team money next round. | |
| Draw | none to either team | |
| Losing team | loss bonus (below) | losing team |

Loss bonus. There is one shared `loser_bonus` value. It starts at 1400 and
is set back to 1400 on a complete reset. There are two streak counters,
`cons_T_losses` and `cons_CT_losses`. At each Restart Round:

1. If T won: if `cons_T_losses > 1`, then `loser_bonus = 1500`. Then
   `cons_T_losses = 0` and `cons_CT_losses += 1`. If CT won, the same with
   the roles swapped. A draw changes nothing.
2. If `cons_T_losses > 1` and `loser_bonus < 3000`: `loser_bonus += 500`.
   Else if `cons_CT_losses > 1` and `loser_bonus < 3000`: `+= 500`.
3. If T won: CT team money += `loser_bonus`. If CT won: T team money +=
   `loser_bonus` (except on escape maps).
4. On a complete reset, both team money values = 0 and `loser_bonus` = 1400.
5. Every T and CT player (except those flagged "no money next round") gets
   their team's money via the add-account step, which clamps to 0..16000
   and sends `Money(acct, 1)`.

Resulting losing-team bonus for a streak: 1400, 1900, 2400, 2900, 3400 (stops
at 3400). After a streak is broken, the next loser gets 1500.

---

## 5. Scoreboard

### 5.1 ScoreInfo (fixed 9 bytes)

`byte slot` (entity index 1..32), `short frags`, `short deaths`,
`short class_id` (always 0 in CS), `short team_id` (§0.2).

Sent: to the new client for everyone at InitHUD; to all on spawn, death
(victim and killer), team join, spectator join (team_id 0), stats reset,
and disconnect (`slot,0,0,0,0`).

Frags: +1 for an enemy kill. −1 for a teamkill. −1 for suicide or a world
kill (fall, `kill` command). Deaths +1 on every death.

### 5.2 ScoreAttrib (fixed 2 bytes)

`byte slot, byte flags`. Flags: 0x01 DEAD (`deadflag != DEAD_NO`), 0x02 BOMB
(carrying C4), 0x04 VIP. Sent to all on spawn, death, bomb pickup/drop and
team change, and to a new client for everyone at InitHUD.

### 5.3 TeamInfo (variable)

`byte slot, string team_name` (§0.2). Unknown or unassigned is
`"UNASSIGNED"`. The client uses it for the scoreboard section, name colours
in chat and the death notices, and the radar. Sent to all on spawn, team
change, joining as an observer and disconnect (`"UNASSIGNED"`), and to a new
client for everyone at InitHUD.

### 5.4 Pings

`svc_pings` is sent to a client in a frame only while that client's last
usercmd had `IN_SCORE` (bit `1<<15`) in `buttons`. That is while the
scoreboard key is held. (HLTV proxies get it every 2 s instead.) Bit layout:
per active player `1 bit 1, 5 bits slot, 12 bits ping, 7 bits loss`, then a
final `1 bit 0`, padded to whole bytes.

---

## 6. Health, damage, death, observers

### 6.1 Health and armor

`Health` `byte` (§1.2). `Battery` `short armor`. `ArmorType` `byte`
(0 = vest or none, 1 = vest+helmet; it picks the HUD icon). All are sent
only on change.

### 6.2 Damage (fixed 12 bytes)

`byte armor_taken`, `byte health_taken`, `long damage_bits`,
`coord x, coord y, coord z`. It is sent on the frame after damage was taken
(when accumulated `dmg_take`/`dmg_save` is non-zero or the damage bits
changed), and then the accumulators are cleared. The origin is the centre of
the inflictor entity, or `(0,0,0)` for fall damage (then no direction is
shown). Only the bits in the HUD mask `0x00774118` are sent: burn 0x8,
freeze 0x10, shock 0x100, drown 0x4000, nervegas 0x10000, poison 0x20000,
radiation 0x40000, acid 0x100000, slowburn 0x200000, slowfreeze 0x400000.
Plain bullet damage (DMG_BULLET 0x2) therefore gives bits 0.
**UNVERIFIED** (taken from HL SDK client behaviour): the stock CS client
still draws the direction indicator when bits are 0 and armor or health
taken is non-zero.

### 6.3 Death sequence (victim)

On death (health ≤ 0):

1. **DeathMsg** to all: `byte killer_slot` (0 = world / not a player),
   `byte victim_slot`, `byte headshot` (0/1), `string weapon`. The weapon is
   the killer's active weapon class name without `weapon_` (e.g. `"ak47"`,
   `"knife"`, `"usp"`), or the inflictor's class name without
   `weapon_`/`monster_`/`func_` (`"grenade"` for HE), or `"world"` when there
   is no player killer and no inflictor. **UNVERIFIED**: suicide by `kill`
   in the stock DLL (killer = victim slot, weapon likely `"world"`). Newer
   clients accept extra trailing fields. Stock CS 1.6 parses only these four.
2. ScoreInfo for the victim, then for the killer, to all (§5.1). Money +300
   or −3300 for the killer (§4.2).
3. Win check (§3.2).
4. Victim entity: `deadflag = DEAD_DYING`, `movetype = MOVETYPE_TOSS`,
   `takedamage = 0`, `solid = SOLID_NOT`, `FL_ONGROUND` cleared, death
   animation sequence, the body gets a small random velocity (more for
   headshot or explosion).
5. With `mp_fadetoblack 0`: `iuser1 = 2` (CHASE_FREE), `iuser2 = victim`,
   `iuser3 = attacker` (the client's death cam looks at the killer). Send
   ADStop (empty). With `mp_fadetoblack 1`: ScreenFade duration 3 s, hold
   3 s, alpha 255, flags OUT|STAYOUT instead.
6. ScoreAttrib to all: `victim, 0x01`.
7. NVGToggle `byte 0`. Health `byte 0`. CurWeapon `byte 0, byte 0xFF,
   byte 0xFF` (the "no weapon" form). SetFOV `byte 0` (resets zoom; the
   client treats 0 as default).
8. Drop the weapons/C4. Clear the buyzone icon (StatusIcon hide
   `"buyzone"`).
9. Hint (TextMsg through the hint system) `#Spec_Duck` once per connection.
   Optional.

**Death cam → observer**, once **3 s** have passed since `deadflag` reached
DEAD_DEAD (the death think sets DEAD_DEAD when the animation ends) and the
player is not an observer yet:

1. **ClCorpse** to all, so others keep seeing the body: `string model`
   (userinfo `model`), `long x*128`, `long y*128`, `long z*128`,
   `coord pitch, coord yaw, coord roll`, `long (animtime − now)*100`,
   `byte sequence`, `byte body`, `byte team_id`, `byte victim_slot`.
2. Start observing (§6.5) at the death position.

While dead and not observing, the player stays DEAD_DEAD. The player cannot
respawn before the next round (§2.4). Only the round restart brings them
back.

### 6.4 Gibbed or invisible deaths

If the player is gibbed, `effects |= EF_NODRAW`, and no client corpse is
sent.

### 6.5 Start observing

1. TE_KILLPLAYERATTACHMENTS (`svc_temp_entity` `byte 124, byte slot`) to PAS.
2. CurWeapon `0, 0xFF, 0xFF`. SetFOV `0`.
3. HideWeapon bits = WEAPONS|HEALTH (0x09; plus FLASHLIGHT, 0x0B, while
   flashlight is off). It is sent through the normal "changed" path.
4. `effects = EF_NODRAW`, `view_ofs = 0`, `angles = v_angle = given`,
   `fixangle = 1`, `solid = SOLID_NOT`, `takedamage = 0`,
   `movetype = MOVETYPE_NONE`, ducking cleared, `health = 1`, observer
   physics flag set.
5. Set the mode to the last mode used (default ROAMING = 3 after the first
   InitHUD). Mode rules:
   * Outside 1..6 → 4 (IN_EYE).
   * `mp_forcecamera 1` (team only) changes ROAMING to MAP_FREE.
     `mp_forcecamera 2` forces IN_EYE (neither applies to team SPECTATOR).
   * A valid target is an alive, non-observer, visible player (and a
     teammate if forcecamera ≠ 0). If the mode is not ROAMING and there is
     no valid target, pick the next one. If none exists, center
     `#Spec_NoTarget` and use ROAMING.
   * `iuser1 = mode`, `iuser2 = target slot` (0 if roaming), `iuser3 = 0`.
     Move the origin to the target's origin.
   * Center TextMsg `#Spec_Mode<n>` (e.g. `#Spec_Mode3`).
6. maxspeed = 900.
7. **Spectator** to all: `byte slot, byte 1`.

Observer input on each think (0.2 s debounce): JUMP cycles CHASE_LOCKED or
CHASE_FREE → IN_EYE → ROAMING → MAP_FREE → MAP_CHASE → CHASE_FREE. ATTACK
picks the next target, ATTACK2 the previous one. Client commands:
`specmode N` (set the mode, or just remember it if not observing),
`follownext 0|1`, `follow <name>`, `spec_set_ad 0|1` (auto director).
For non-roaming modes, the server moves the observer's origin to the target
each think. ROAMING movement is client/server pmove `PM_SpectatorMove` (see
`pmove.md` §10.3) at `sv_spectatormaxspeed`. In IN_EYE mode the game fills
`clientdata` from the **target's** fields (origin, health, weapons, …)
but keeps the observer's own `iuser1..3`.

---

## 7. Chat

Client commands `say <text>` and `say_team <text>`. The text is
`CMD_ARGS`. If it is wrapped in quotes, strip one leading and one trailing
quote. Ignore empty text. Rate limit: drop messages less than **0.66 s**
after the player's previous one. Any `%` not followed by `l`, a space or the
end of the string is replaced with a space. The text is cut so that
`format + text + "\n"` fits in 128 bytes, a trailing `\n` is removed, and
then `"\n"` is appended.

"Dead" means `deadflag != DEAD_NO`. That includes spectators and players
still choosing a team.

| Command | Sender | Format key |
|---|---|---|
| `say` | alive | `#Cstrike_Chat_All` |
| `say` | dead, team SPECTATOR | `#Cstrike_Chat_AllSpec` |
| `say` | dead, other team | `#Cstrike_Chat_AllDead` |
| `say_team` | CT alive / dead | `#Cstrike_Chat_CT` / `#Cstrike_Chat_CT_Dead` |
| `say_team` | T alive / dead | `#Cstrike_Chat_T` / `#Cstrike_Chat_T_Dead` |
| `say_team` | spectator or unassigned | `#Cstrike_Chat_Spec` |

Localised forms (cstrike_english.txt): `"%s1 :  %s2"`, `"*DEAD* %s1 :  %s2"`,
`"*SPEC* %s1 :  %s2"`, `"(Counter-Terrorist) %s1 :  %s2"`,
`"*DEAD*(Terrorist) %s1 :  %s2"`, `"(Spectator) %s1 :  %s2"`, and so on.

**SayText** (variable), MSG_ONE to each receiver:
`byte sender_slot`, `string format_key`, `string ""`, `string text_with_newline`.
The client fills `%s1` with the sender's name from its own player info and
`%s2` with the text. It colours the name by the sender's TeamInfo team.
(A fifth string, a location name, exists only in the CZ "_Loc" forms.)

Receivers: every other active player for whom all of these hold:
* not muted by the voice ban list (`vban`) of the receiver;
* for `say_team`: same team as the sender;
* dead/alive match: a dead sender reaches only dead receivers, and an alive
  sender reaches only alive receivers (HLTV proxies bypass this);
* the receiver's `ignoremsg` setting allows it (0 = all, 1 = only team, 2 = none).

Then send the same message to the sender. Echo it to the server console as
`"<name> : <text>"` (with the team/dead prefix as in the format).

Name change (userinfo `name` changed while alive): SayText MSG_BROADCAST
`byte slot, string "#Cstrike_Name_Change", string old_name, string new_name`.
While dead, the change is deferred to the next spawn, and the player gets
TextMsg dest 3 `#Name_change_at_respawn`.

---

## 8. TextMsg

Variable size: `byte destination`, `string message`, then 0..4 optional
`string param`. Only the params actually present are written. There is no
count byte. The receiver reads strings until the payload ends.

| dest | Shown as |
|---|---|
| 1 NOTIFY | top-left notify area (also console) |
| 2 CONSOLE | console only |
| 3 TALK | chat area (with the talk sound) |
| 4 CENTER | centre of the screen |
| 5 RADIO | radio form: params are sender slot (as a string), `#Game_radio`, name, `#radio_key`. Used by radio commands. |

If `message` starts with `#`, the client looks it up in `titles.txt` first
and then in the localisation file. Params can themselves be `#keys`, and the
client substitutes `%s` / `%s1..%s4`. Plain text without `#` is shown as is.
Keep the payload under 192 bytes (one user message).

Keys used in this document: `#Game_connected`, `#Game_join_terrorist`,
`#Game_join_ct`, `#Game_scoring`, `#Game_Commencing`, `#CTs_Win`,
`#Terrorists_Win`, `#Round_Draw`, `#Target_Saved`, `#Hostages_Not_Rescued`,
`#Game_will_restart_in`, `#Game_will_restart_in_console`, `#Terrorists_Full`,
`#CTs_Full`, `#Too_Many_Terrorists`, `#Too_Many_CTs`, `#Only_1_Team_Change`,
`#Cannot_Be_Spectator`, `#Command_Not_Available`, `#Killed_Teammate`,
`#Game_teammate_kills`, `#Cant_buy`, `#Spec_NoTarget`, `#Spec_Mode1..6`,
`#Auto_Team_Balance_Next_Round`, `#Name_change_at_respawn`.

---

## 9. Other things the client needs

### 9.1 Other client commands a stock client sends

These should be accepted (ignored is fine at first) without error:
`VModEnable 1`, `vban <4 hex masks>` (voice ban), `specmode`, `spec_set_ad`,
`fullupdate`, `menuselect`, `showbriefing`, `cl_setautobuy`, `cl_setrebuy`,
`ignoremsg`, `ignorerad`, `nightvision`, `radio1/2/3`, `drop`, `buy`,
`buyequip`, `buyammo1/2`, `lastinv`, `use`, `fov`, `client_buy_open`,
`client_buy_close`, `timeleft`, `listplayers`, `kill` (engine-level suicide).

`fullupdate` (rate limit about 0.6 s): resend the full HUD state the way
§1.2 does. That is ResetHUD, Money, StatusIcons, RoundTime, TeamScore,
ServerName, `svc_roomtype`, ItemStatus, and for every player TeamInfo,
ScoreInfo, ShadowIdx, ScoreAttrib (and Radar/Location for teammates). The
engine itself resends nothing for `fullupdate`.

### 9.2 Minimal set for a playable prototype

1. After `spawn`, on the first frame: ResetHUD, InitHUD, GameMode(1),
   ViewMode, ScoreInfo(self), ServerName, MOTD (optional), ScoreInfo/TeamInfo/
   ScoreAttrib for all, TeamScore × 2, AllowSpec, ForceCam, Money,
   RoundTime, HideWeapon, Health.
2. On the next frame: VGUIMenu 2 (or ShowMenu `#Team_Select_Spect`).
3. Handle `jointeam`/`menuselect`, then send VGUIMenu 26/27. Handle
   `joinclass`, then set the userinfo `model` (broadcast
   `svc_updateuserinfo`), Spawn at the team spot, and run the win check.
4. Rounds as in §3: freeze with maxspeed 1, RoundTime, freeze-end SendAudio,
   deaths (DeathMsg, ScoreInfo, ScoreAttrib, Health 0, observer +
   Spectator), elimination → SendAudio + center TextMsg + TeamScore, 5 s
   restart, money.
5. Chat via SayText.

### 9.3 Notes

* Every slot byte in these messages is the **entity index** (1..maxclients),
  not the 0-based slot of `svc_updateuserinfo`.
* Messages to a client that is not yet active (still in sign-on) must not
  be sent. Bring late clients up to date through §1.2.
* `svc_stufftext "fullserverinfo ..."` and the userinfo broadcasts are part
  of sign-on (`signon.md`), not of the game rules.
* The stock client sends `IN_SCORE` in `buttons` while the scoreboard is
  shown. The scoreboard reads frags/deaths from ScoreInfo, the team section
  from TeamInfo, the DEAD/BOMB/VIP marks from ScoreAttrib, and pings from
  `svc_pings`. It needs at least one ScoreInfo to enable itself.
* Spectator `byte slot, byte 1` is sent when a player starts observing. No
  explicit `0` is sent on spawn. **UNVERIFIED**: the client clears the state
  on that player's next TeamInfo/ScoreAttrib or ResetHUD.
