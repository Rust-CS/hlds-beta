# GoldSrc sign-on and in-game frames (protocol 48, CS 1.6)

What a server must send and handle from the moment a connected client sends
the `new` string command until it is in game and getting regular frames.

Sources: facts were taken from the ReHLDS engine sources, the ReHLDS HLTV
proxy (it acts as both a client and a server), ReGameDLL_CS, and checks
against the stock Steam client engine (`hw.so`, which has debug symbols) and
the local server install. That install (`~/cs16-dev/server`) runs a ReHLDS
engine, not stock Valve, so the stock-engine checks were made against `hw.so`,
which also contains the listen-server `SV_*` code. Nothing here is copied code. Every statement is a
wire-format fact or a behaviour. Points that were not confirmed are marked
**UNVERIFIED**.

Out of scope, covered elsewhere: connectionless handshake, netchan
(sequencing, reliable, fragments, netchan munge), and **delta field encoding**
(`DELTA_WriteDelta`/`ParseDelta`). This document only says *where* a delta
blob goes and *which* description it uses.

---

## 0. Conventions

| Item | Rule |
|---|---|
| Byte order | Little-endian for every multi-byte integer and float. |
| `byte` / `char` | 1 byte, unsigned or signed. |
| `short` / `word` | 2 bytes, signed or unsigned. |
| `long` | 4 bytes, signed. |
| `float` | IEEE-754 binary32, LE. |
| `string` | Bytes followed by one `0x00`. The client reader stops at `0x00` **or at byte `0xFF`** (its signed `-1` end marker), and reads at most 8191 chars (8192-byte buffer). Never put `0xFF` inside a string. An empty or null string is a single `0x00`. |
| `coord` (byte mode) | `short` = `(int)(value * 8)`. |
| `angle` (byte mode) | `byte` = `(int64)(fmod(a,360) * 256/360) & 0xFF`. |
| `hiresangle` | `short` = `(int64)(fmod(a,360) * 65536/360) & 0xFFFF`. The client reads it as `short * 360/65536`. |
| Message framing | A server message is `byte svc_id` followed by its payload. There is no length prefix: the client parses one after another until the payload ends, so a single wrong field breaks the rest of the packet. |

### 0.1 Bit streams

Several messages switch into a bit stream ("StartBitWriting … EndBitWriting").

- Bits fill each byte **LSB first**. A value of N bits is written LSB first,
  so bit k of the value lands in stream bit `pos+k`.
- A bit stream starts at the current byte boundary.
- Ending a bit stream pads to the next byte boundary with zero bits. The
  stream always takes at least 1 byte, even with 0 bits written, so it uses
  `max(1, ceil(bits/8))` bytes. After that, byte-mode writing goes on.
- If a value does not fit in N bits, the engine writes `2^N - 1` (all ones)
  instead. Never rely on this.
- `bitstring` = 8 bits per character, then 8 zero bits.
- `bitdata(n)` = n bytes, 8 bits each.
- A signed value (`SBits(n)`) is 1 sign bit (1 = negative) followed by `|v|`
  in n-1 bits.
- `bitcoord` (used by deltas and sounds): 1 bit "has integer part", 1 bit "has
  fraction". If either is set: 1 sign bit, then `int` in 12 bits if present,
  then `fract` (in 1/8 units) in 3 bits if present.
- `bitvec3coord`: 3 presence bits (x, y, z; a component is present when
  `|v| >= 0.125`), then a `bitcoord` for each present component.

### 0.2 Munge (byte scrambling)

The three engine munge variants use **the same algorithm** with different
16-byte tables. Only whole 4-byte words are processed; trailing bytes are left
as they are. `seq` is a 32-bit int.

For word index `i` (holding the LE u32 `c`):

1. `c ^= ~seq`
2. byte-swap `c`
3. for `j` in 0..3: XOR byte j of `c` (LE memory order) with
   `0xA5 | (j<<j) | j | T[(i+j) & 15]`
4. `c ^= seq`, then store `c` LE.

Unmunging runs the steps in reverse: `c ^= seq`, XOR the bytes, byte-swap,
`c ^= ~seq`.

| Variant | Table T | Used for |
|---|---|---|
| Munge (1) | `7A 64 05 F1 1B 9B A0 B5 CA ED 61 0D 4A DF 8E C7` | `clc_move` payload (seq = netchan incoming sequence), `clc_fileconsistency` payload and resource `reserved` block (seq = spawncount) |
| Munge2 | `05 61 7A ED 1B CA 0D 9B 4A F1 64 C7 B5 8E DF A0` | netchan payload (already implemented); **CRC argument of `spawn`** |
| Munge3 | `20 07 13 61 03 45 17 72 0A 2D 48 0C 4A 12 A9 B5` | **map CRC in `svc_serverinfo`** |

`goldsrc-proto::munge` already has the Munge2 (`NETCHAN`) and Munge3
(`SERVERINFO`) tables. Table 1 is still needed for `clc_move` and consistency.

### 0.3 Buffers (where a message goes)

| Buffer | Meaning |
|---|---|
| **R** = reliable | The client's netchan reliable message. Ordered and retransmitted. |
| **F** = fragmented reliable | A whole sizebuf handed to "create fragments + send". The engine **always** BZ2-compresses it first (`"BZ2\0"` + bzip2 data) when compression succeeds, then splits it into normal-stream fragments. Before queueing, any pending bytes in the reliable message are flushed into fragments of their own, so ordering is kept. Uncompressed fragment data is also accepted (the receiver only decompresses when it sees the `BZ2\0` header). Max 64 KiB (`NET_MAX_PAYLOAD`) before compression. |
| **U** = unreliable datagram | The per-frame packet body (svc_time, clientdata, entities, …) plus the client's unreliable buffer, limited to `MAX_DATAGRAM` = 4000 bytes. On overflow the engine drops the whole datagram for that frame. |

All sign-on replies (`new`, `sendres`, `spawn`, `fullupdate`) are sent as
**F**. Whatever the client had pending in its reliable buffer is cleared first
(`new` also resets the netchan). These replies are usually more than one
reliable message can hold (~3990 bytes), so fragmentation is effectively
required. Reliable messages carry a 4-byte header for every fragment stream,
and the netchan crate handles that.

---

## 1. Message ids

### 1.1 Server → client (`svc_*`)

| id | name | id | name | id | name |
|---|---|---|---|---|---|
| 0 | bad | 20 | spawnstatic | 40 | packetentities |
| 1 | nop | 21 | event_reliable | 41 | deltapacketentities |
| 2 | disconnect | 22 | spawnbaseline | 42 | choke |
| 3 | event | 23 | temp_entity | 43 | resourcelist |
| 4 | version | 24 | setpause | 44 | newmovevars |
| 5 | setview | 25 | signonnum | 45 | resourcerequest |
| 6 | sound | 26 | centerprint | 46 | customization |
| 7 | time | 27 | killedmonster | 47 | crosshairangle |
| 8 | print | 28 | foundsecret | 48 | soundfade |
| 9 | stufftext | 29 | spawnstaticsound | 49 | filetxferfailed |
| 10 | setangle | 30 | intermission | 50 | hltv |
| 11 | serverinfo | 31 | finale | 51 | director |
| 12 | lightstyle | 32 | cdtrack | 52 | voiceinit |
| 13 | updateuserinfo | 33 | restore | 53 | voicedata |
| 14 | deltadescription | 34 | cutscene | 54 | sendextrainfo |
| 15 | clientdata | 35 | weaponanim | 55 | timescale |
| 16 | stopsound | 36 | decalname | 56 | resourcelocation |
| 17 | pings | 37 | roomtype | 57 | sendcvarvalue |
| 18 | particle | 38 | addangle | 58 | sendcvarvalue2 |
| 19 | damage | 39 | newusermsg | 59 | exec |

60–63 are reserved. **64–255 are user messages** registered with
`svc_newusermsg`. `svc_bad` (0) makes the client fail with "Bad server
message" and disconnect.

### 1.2 Client → server (`clc_*`)

| id | name | payload as the server must parse it |
|---|---|---|
| 0 | bad | Treat as a fatal parse error and drop the client ("Bad command character"). |
| 1 | nop | none |
| 2 | move | See §8.6. |
| 3 | stringcmd | `string` command line |
| 4 | delta | `byte` delta sequence (see §8) |
| 5 | resourcelist | See §5.1. |
| 6 | tmove | none (handler is null) |
| 7 | fileconsistency | See §5.2. |
| 8 | voicedata | `short len`, then `len` bytes (drop the client if `len` > 4096) |
| 9 | hltv | none (ignored) |
| 10 | cvarvalue | `string value` |
| 11 | cvarvalue2 | `long requestId`, `string cvarName`, `string value` |

An id above 11 means a bad packet: drop the client. A packet stops being
parsed at the end of the payload or on the first bad read.

---

## 2. Sign-on flow at a glance

Client states (stock client): `ca_connected` (3) is set after
`svc_serverinfo`. `cls.signon` becomes 1 on `svc_signonnum 1` and becomes 2
on the first `svc_packetentities`. Every host frame, a client in state 3 or 4
with `signon == 2` switches to **`ca_active` (5)**.

| # | Client sends | Server replies (buffer) |
|---|---|---|
| 1 | `stringcmd "new"` (right after the `B` accept) | **F**: §3 (print, serverinfo, sendextrainfo, deltadescriptions, newmovevars, cdtrack, setview, newusermsg list, stufftext fullserverinfo, updateuserinfo for every connected slot) |
| 2 | `stringcmd "sendres"`. The stock client sends it **at the end of parsing `svc_serverinfo`**, so it can arrive before the client has finished the rest of reply 1. | **F**: §4 (resourcerequest, [resourcelocation], resourcelist + consistency list) |
| 3 | `clc_resourcelist` (answer to resourcerequest; usually the spray `tempdecal.wad`, or count 0) | nothing required |
| 4 | Downloads any missing resources (`dlfile …`, out of scope). Then, once all resources are registered: `[clc_fileconsistency]` (only if the server asked for consistency) and `stringcmd "spawn <spawncount> <mungedCRC>"` | **F**: §6 (signon buffer + spawn block + voiceinit) |
| 5 | `stringcmd "sendents"` (on `svc_signonnum 1`); the client DLL also sends things like `VModEnable 1` and `vban 0 0 0 0` | nothing. The server marks the client *fully connected* and starts sending §8 frames at the update rate. |
| 6 | (client becomes `ca_active` after the first `svc_packetentities`) | — |
| 7 | `clc_move` + `clc_delta` every client frame; occasional `fullupdate` | §8 frames (**U**) |

Server-side client flags (ReHLDS names):

- `new` sets `connected`.
- The `spawn` reply sets `active` and `spawned`.
- `sendents` sets `fully_connected`.
- Frames (§8) go only to clients that are `active && spawned &&
  fully_connected`, at most every `1/updaterate` seconds.

Before that, the server should still answer each incoming packet from a
not-yet-active client with an empty netchan packet. This carries reliable
data, fragments and acks. The engine does this by setting `send_message`
whenever a packet arrives from a client that is not fully connected.

---

## 3. `new`

### 3.1 Server-side handling

- Accept it only as a client command (never from the console).
- Ignore it if `new` was already answered for this connection and the user
  message list was sent (ReHLDS), or if the client is spawned but not active.
- Set `connected`, record the connection start time and reset the `sendres`
  counter to 0.
- Clear the client's reliable and unreliable buffers and reset the netchan
  fragment state.
- Build one sizebuf in the order below and send it as **F**.
- The game DLL's `ClientConnect` runs between building the user message list
  and the `fullserverinfo` line. If it rejects the client, send
  `svc_stufftext "echo <reason>\n"` or print the reason, then drop the client.

### 3.2 Reply contents, in order

#### a) `svc_print` banner (only if `developer != 0` or `maxclients > 1`)

| field | type | value |
|---|---|---|
| id | byte | 8 |
| text | string | `"\x02\nBUILD <build> SERVER (0 CRC)\nServer # <spawncount>\n"` |

The first char `0x02` is a print-level marker the client skips. The content is
cosmetic.

#### b) `svc_serverinfo`

| # | field | type | value / notes |
|---|---|---|---|
| 0 | id | byte | 11 |
| 1 | protocol | long | **48**. If it differs, the client prints "Server returned version %i, not %i" and disconnects. |
| 2 | spawncount | long | Server spawn count. Incremented on every map load and echoed back in `spawn` and `svc_resourcerequest`. |
| 3 | map CRC | long | Munge3 of the 4 LE bytes of the map CRC with `seq = (-1 - playernum) & 0xFF` (= `255 - playernum`). See §3.3. |
| 4 | client.dll MD5 | 16 bytes | All zero unless the game's liblist sets `clientcrccheck "1"` (CS does not). The client checks it only when **its own** liblist has `clientcrccheck`; then "Your .dll [%s] differs from the server's." |
| 5 | maxclients | byte | 1..32. Any other value makes the client fail ("Bad maxclients (%u) from server"). |
| 6 | playernum | byte | 0-based client slot. Entity number = playernum+1. |
| 7 | gametype | byte | 1 if `deathmatch != 0 && coop == 0`, else 0. Send 1 for CS. |
| 8 | gamedir | string | Base name of the game dir, `"cstrike"`. If it differs from the client's game dir: "Server is running game %s. Restart in that game to connect." and the client disconnects. An empty string means no change. |
| 9 | hostname | string | `hostname` cvar |
| 10 | map | string | `"maps/<mapname>.bsp"` |
| 11 | mapcycle | string | Contents of `mapcycle.txt` (ReHLDS trims to 8190 chars), or `"mapcycle failure"`, or `""` (ReHLDS default). The stock client skips it. |
| 12 | VAC flag | byte | **0**. The stock client reads one byte and nothing more. The HLTV parser reads `byte len` + `len` bytes + 16 bytes after a non-zero value, so a non-zero value breaks parsing. Always send 0. |

Client side effects: the client clears its state, runs `HudVidInit`, and
**right away runs its CRC check** (§3.3). At the end it queues
`stringcmd "sendres"` and sets `ca_connected`.

#### c) `svc_sendextrainfo`

| field | type | value |
|---|---|---|
| id | byte | 54 |
| client fallback dir | string | liblist fallback dir. `""` for CS. |
| sv_cheats | byte | 0 or 1 |

#### d) `svc_deltadescription`, once per delta

The engine sends one per registered encoder. The list is in reverse order of
registration, so the wire order is: `event_t`, `weapon_data_t`, `usercmd_t`,
`custom_entity_state_t`, `entity_state_player_t`, `entity_state_t`,
`clientdata_t`. The client looks deltas up by name, so the order should not
matter (**UNVERIFIED**). All seven are required: the client fails with
"Couldn't find delta for %s".

| field | type | notes |
|---|---|---|
| id | byte | 14 |
| name | string | e.g. `"entity_state_t"` (byte mode) |
| *bit stream starts* | | |
| fieldCount | 16 bits | |
| fields | fieldCount × delta | Each field is one delta-encoded `delta_description_t` **from an all-zero description**, using the **meta-delta** below, with *force* on (header and field mask always written). |
| *bit stream ends* | | padded to a byte |

**Meta-delta** (the description of a description). Field order is fixed:

| # | field | kind | bits | pre-multiply |
|---|---|---|---|---|
| 0 | fieldType | integer | 32 | 1 |
| 1 | fieldName | string | — | — |
| 2 | fieldOffset | integer | 16 | 1 |
| 3 | fieldSize | integer | 8 | 1 |
| 4 | significant_bits | integer | 8 | 1 |
| 5 | premultiply | float | 32 | 4000 |
| 6 | postmultiply | float | 32 | 4000 |

Content comes from `delta.lst` (`cstrike/delta.lst`, which differs from
`valve/delta.lst`; use the cstrike one). **fieldOffset and fieldSize must be
the byte offsets and sizes inside the real C structs** (`entity_state_t`,
`clientdata_t`, `weapon_data_t`, `usercmd_t`, `event_args_t`) as the stock
engine lays them out. The client decodes received deltas straight into its own
structs at those offsets. None of these structs contain pointers, so the
layout should be the same for the 32-bit and 64-bit clients (**UNVERIFIED**
for 64-bit). Recommendation: capture the exact `svc_deltadescription` bytes
from a stock or ReHLDS server once and check our tables against them. Delta
encoding itself: see the delta crate/doc.

The `gamedll Entity_Encode` / `Player_Encode` / `Custom_Encode` conditional
encoders in `delta.lst` only change which fields the *server* chooses to send.
They are not on the wire. Sending more fields than they would is always valid.

#### e) `svc_newmovevars`

`byte 44`, then in this exact order (all `float` except where noted):

| # | field | # | field |
|---|---|---|---|
| 1 | gravity | 14 | maxvelocity |
| 2 | stopspeed | 15 | zmax |
| 3 | maxspeed | 16 | waveHeight |
| 4 | spectatormaxspeed | 17 | footsteps (**byte**, 0/1) |
| 5 | accelerate | 18 | rollangle |
| 6 | airaccelerate | 19 | rollspeed |
| 7 | wateraccelerate | 20 | skycolor_r |
| 8 | friction | 21 | skycolor_g |
| 9 | edgefriction | 22 | skycolor_b |
| 10 | waterfriction | 23 | skyvec_x |
| 11 | entgravity (always 1.0) | 24 | skyvec_y |
| 12 | bounce | 25 | skyvec_z |
| 13 | stepsize | 26 | skyName (**string**) |

CS values are in §10.

#### f) `svc_cdtrack`

`byte 32`, `byte track`, `byte looptrack`. The engine writes the same global
CD track twice. Send 0, 0 for CS.

#### g) `svc_setview`

`byte 5`, `short entity` = playernum + 1.

#### h) `svc_newusermsg`, once per registered user message

| field | type | notes |
|---|---|---|
| id | byte | 39 |
| msg id | byte | 64..255 |
| size | byte | fixed payload size 0..192, or **255** for variable length (−1) |
| name | 16 bytes | Name, zero-padded to exactly 16 bytes. Name length ≤ 14 chars. |

Ids are assigned from 64 upward in registration order. The wire order is not
significant: the engine sends each batch of new registrations in reverse
order. The client DLL hooks messages **by name**, so the exact numeric ids do
not need to match a stock server. CS list: §9.

Messages registered later (after a client already has the list) are sent to
connected clients as more `svc_newusermsg` in **R**.

#### i) `svc_stufftext "fullserverinfo"`

`byte 9`, `string` = `fullserverinfo "<serverinfo>"\n`

The serverinfo string is a `\key\value` info string. On a dedicated server it
holds at least `\*gamedir\cstrike` plus anything set with the `serverinfo`
command (**UNVERIFIED** what else a stock server puts there). The client parses
it into its serverinfo.

The current stock (Valve 2023+) engine also sends `svc_stufftext
"allow_shaders %d\n"` and `svc_stufftext "allow_autoaim %d\n"` right after
it. ReHLDS does not. They are optional.

#### j) `svc_updateuserinfo`, for every slot that is `connected` or `active` or `spawned`, the new client included

| field | type | notes |
|---|---|---|
| id | byte | 13 |
| slot | byte | 0-based. Slot ≥ 32 makes the client fail ("svc_updateuserinfo > MAX_CLIENTS"). |
| userid | long | Server-assigned user id |
| userinfo | string | The client's userinfo with every key starting with `_` removed (ReHLDS can also filter to a whitelist). Max 256 chars. |
| cdkey hash | 16 bytes | Stock engine: MD5 over the client's hashed-cdkey buffer. ReHLDS: the raw 16 bytes. The client does not appear to validate it (**UNVERIFIED**). Any 16 bytes, e.g. MD5 of the SteamID string, work. |

### 3.3 Map CRC

- Start at `0xFFFFFFFF` and run standard reflected CRC-32 (table polynomial
  `0xEDB88320`) **without the final XOR**.
- Feed it the BSP lumps **in header order, lump 0 (entities) skipped**
  (lump 1 is skipped instead for gamedir `bshift`). Each lump's
  `filelen` bytes at `fileofs` are included. The 124-byte header itself is
  not included.
- Single-player servers (`maxclients == 1`) send CRC 0.
- The stock client (when not hosting the server itself) computes the same
  value from its local copy of the map while parsing `svc_serverinfo`. It
  compares that with the unmunged received value. On mismatch it shows
  "Your map [%s] differs from the server's." and disconnects. If the map is
  missing locally, it goes into the download path instead (out of scope).
- `goldsrc-bsp::crc` should produce this value. Make sure it is the
  *non-finalized* register.

---

## 4. `sendres`

### 4.1 Server-side handling

Accept it when the client is not yet spawned, or is active (re-sync). Answer
at most twice per `new` (the counter is reset by `new`; single-player has no
limit). Build the reply below and send it as **F**.

### 4.2 Reply contents, in order

#### a) `svc_resourcerequest`

`byte 45`, `long spawncount`, `long 0` (start index; the client rejects a
non-zero value). The client answers with `clc_resourcelist` (§5.1) if
spawncount matches. This message is optional; the HLTV proxy never sends it.

#### b) `svc_resourcelocation` (only if `sv_downloadurl` is set, length < 129)

`byte 56`, `string url` (HTTP fast-download base).

#### c) `svc_resourcelist`

`byte 43`, then one bit stream holding the resource list **and** the
consistency list:

| field | bits | notes |
|---|---|---|
| count | 12 | `RESOURCE_INDEX_BITS` = 12. The stock client array holds 1280 entries (`MAX_RESOURCE_LIST`), so stay ≤ 1280. |
| per resource: type | 4 | see the types table |
| … name | bitstring | Path without `sound/` prefix for sounds (see the order table). Max 63 chars. |
| … index | 12 | Precache index of this resource within its type |
| … download size | 24 | File size in bytes (0 for `*N` submodels, the `!` sentence marker and single-player) |
| … flags | 3 | `flags & (RES_FATALIFMISSING \| RES_WASMISSING)`, so only bits 0–1 are ever set |
| … md5 | 16 × 8 | **only if flags has RES_CUSTOM (bit 2)**. That bit is masked out above, so it never appears in the server list. Never write it. |
| … has reserved | 1 | 1 if the 32-byte reserved block is non-zero |
| … reserved | 32 × 8 | only if the previous bit was 1. Used by model consistency (§4.3), munged with Munge(1), seq = spawncount. |
| consistency present | 1 | 0 = no consistency check. Then the list ends. |
| … (if 1) entries | | repeated: `1` bit, then either `1` + 5-bit **delta** from the previous checked index (when delta ≤ 31), or `0` + 10-bit **absolute** index. The previous index starts at 0. |
| … terminator | 1 | `0` |
| *bit stream ends* | | |

Resource types (`type`):

| value | name | value | name |
|---|---|---|---|
| 0 | t_sound | 4 | t_generic |
| 1 | t_skin | 5 | t_eventscript |
| 2 | t_model | 6 | t_world (internal only, never sent) |
| 3 | t_decal | | |

Resource flags:

| bit | value | name |
|---|---|---|
| 0 | 1 | RES_FATALIFMISSING: the client disconnects if it cannot get the file |
| 1 | 2 | RES_WASMISSING |
| 2 | 4 | RES_CUSTOM |
| 3 | 8 | RES_REQUESTED |
| 4 | 16 | RES_PRECACHED |
| 5 | 32 | RES_ALWAYS |
| 6 | 64 | (unknown) |
| 7 | 128 | RES_CHECKFILE (server-internal: part of the consistency list) |

Order and contents of the list as the stock engine builds it:

| order | type | index | name | flags |
|---|---|---|---|---|
| 1 | t_generic | 1.. (ReHLDS: 0..) | generic precache, e.g. `maps/<map>.txt`, plus entries from `maps/<map>.res` | FATALIFMISSING |
| 2 | t_sound | 1.. sound precache index | `weapons/ak47-1.wav` (relative to `sound/`). All sentence entries starting with `!` collapse into **one** entry named `"!"` (size 0, FATALIFMISSING), placed at the index of the first one. | 0 |
| 3 | t_model | 1.. model precache index | index 1 = `maps/<map>.bsp` (world), 2..N+1 = `*1`..`*N` (BSP submodels), then game models (`models/player.mdl`, `sprites/…`, `models/v_…`) | world and submodels: FATALIFMISSING; others as the game sets them |
| 4 | t_decal | 0.. | Every lump name in `decals.wad`, in wad order. The size field is the decal's size. The client uses these to map decal index → name. | 0 |
| 5 | t_eventscript | 1.. | `events/….sc` | FATALIFMISSING |

Index 0 of the model and sound precache is always "none" and never listed.
Entity `modelindex` and sound indices on the wire refer to these indices.

### 4.3 Consistency (optional, recommended off)

The game DLL (`ForceUnmodified`) picks files that must match the server.
CS forces player models with bounds checks and `sprites/black_smoke1.spr`
exact. They are sent only when `mp_consistency` is on, the server is
multiplayer, and at least one file is checked.

- For non-model files, the server keeps the first 4 bytes of the file's MD5.
- For models with a bounds check, the server stores the check type and
  mins/maxs in the resource's 32-byte reserved block:
  - byte 0 = force type
  - floats at offsets 1 (mins) and 13 (maxs)
  - the block is munged with Munge(1), seq = spawncount
- If the server sent a consistency list, the client must answer with
  `clc_fileconsistency` before `spawn`. A client that never answers is dropped
  at `spawn` (ReHLDS).

**Minimum: send "consistency present" = 0.** The client then sends no
`clc_fileconsistency`.

---

## 5. Client replies during resource stage

### 5.1 `clc_resourcelist` (5)

| field | type |
|---|---|
| count | short |
| per entry: name | string |
| type | byte |
| index | short |
| download size | long |
| flags | byte (server clears RES_WASMISSING on read) |
| md5 | 16 bytes, only if flags has RES_CUSTOM |

A stock client sends 0 or 1 entries: its spray, `tempdecal.wad`, type
t_decal, RES_CUSTOM. ReHLDS drops clients that send more than 1 entry or
anything else. Minimum: parse it and ignore it. Uploading and propagating
sprays (`svc_customization`) is out of scope.

### 5.2 `clc_fileconsistency` (7)

`short length`, then `length` bytes munged with Munge(1), seq = spawncount.
After unmunging they form a bit stream:

- repeated: `1` bit, `12-bit resource index`, then either:
  - `32-bit` = first 4 bytes of the file's MD5 (resources whose reserved
    block is zero), or
  - `12+12 bytes` of the client's model mins/maxs (bounds-checked models)
- terminator: `0` bit

The number of entries must equal the number of consistency entries the server
sent, or the client is dropped ("Bad file data"). On mismatch the game DLL
decides (CS kicks: "Server is enforcing file consistency for %s").

---

## 6. `spawn <spawncount> <crc>`

### 6.1 Arguments

- Exactly 2 arguments (`argc == 3`), otherwise ignore it ("spawn is not
  valid"). Ignore it when already spawned.
- `spawncount`: decimal. If it is not the current spawncount (an old level),
  **handle it as `new`** and resend the §3 reply.
- `crc`: signed decimal (`%i`, may be negative). Parse it as i32 and take its
  4 LE bytes. **Unmunge2** them with `seq = (-1 - spawncount) & 0xFF`. The
  result is the map CRC *the client computed* (§3.3, non-finalized).
  - Stock behaviour: store it. Every 5 s, any active non-loopback client whose
    stored value is non-zero and ≠ the server's map CRC is dropped (through a
    forced reliable overflow).
  - Optional for us. Comparing once here and dropping on mismatch is
    equivalent.
- (ReHLDS) If a consistency list was sent and no `clc_fileconsistency` came
  back, drop: "You didn't send consistency response".

### 6.2 Reply (**F**), in order

1. **The server signon buffer**, written verbatim (§7).
2. **Spawn block** (game `ClientPutInServer` runs first; game messages it
   emits go to the reliable buffer):

   | # | message | layout |
   |---|---|---|
   | a | `svc_time` | `byte 7`, `float sv.time` (server time; starts at 1.0 at map load) |
   | b | `svc_updateuserinfo` × N | as in §3.2 j, for every connected/active/spawned slot, the new client included |
   | c | `svc_lightstyle` × **64** | `byte 12`, `byte index` (0..63), `string style`. **All 64**, unset ones as `""`. A style string is ≤ 64 chars of `a`..`z`. Index ≥ 64 is fatal on the client. CS styles: §10.2. |
   | d | `svc_setangle` | `byte 10`, `hiresangle pitch`, `hiresangle yaw`, `hiresangle 0`. Taken from the player's `v_angle` after PutInServer (spawn point angles). Not sent to HLTV proxies. |
   | e | clientdata block | exactly what a frame writes in §8.2: optional `svc_choke`, optional `svc_setangle`/`svc_addangle`, then `svc_clientdata` against the zero baseline. Not sent to proxies. |
   | f | `svc_signonnum` | `byte 25`, `byte 1` |

3. **`svc_voiceinit`**: `byte 52`, `string codec`, `byte quality`.
   - ReHLDS writes `""` + `0`, which disables voice.
   - The stock engine writes the `sv_voicecodec` cvar (default
     `"voice_speex"`) and `sv_voicequality` (**UNVERIFIED** default, likely 3).
   - Minimum: `""`, `0`.

After the reply the server sets the client `active`, `spawned` and
`connected`, but not yet fully connected. It also schedules a userinfo
broadcast about 1 s later.

Client side: on `svc_signonnum` with a value greater than its current signon
(otherwise it logs "Received signon %i when at %i" and ignores the message),
the client sets `signon = 1` and sends **`stringcmd "sendents"`**.

---

## 7. Server signon buffer (built once per map)

Everything the game or engine writes to the `MSG_INIT` destination while the
map loads, in the order it was written. A typical CS order:

1. **Map entity spawn**:
   - `svc_temp_entity TE_BSPDECAL` static decals (from `infodecal`):
     `byte 23`, `byte 13`, `coord x,y,z`, `short decalIndex`,
     `short entityIndex`, then `short modelIndex` only if entityIndex ≠ 0
   - `svc_spawnstatic` (§7.2)
   - `svc_spawnstaticsound` (§7.3)
   - any `MSG_INIT` user messages
2. **`ServerActivate`**: CS writes one `WeaponList` user message per weapon
   here, `MSG_INIT`. They are needed for the HUD weapon menu, not for
   rendering.
3. Physics frames run.
4. **`svc_spawnbaseline`** (§7.1), always last.

Max size: 32 KiB in the stock engine (64 KiB in ReHLDS). It must fit with the
spawn block in one 64 KiB F payload.

### 7.1 `svc_spawnbaseline` (22)

`byte 22`, then one bit stream:

| field | bits | notes |
|---|---|---|
| repeated: entnum | 11 | 0..2047. Sent for every non-free edict with `entnum <= maxclients` (world 0 and all player slots) **or** a non-zero modelindex. |
| … entityType | 2 | 1 = ENTITY_NORMAL, 2 = ENTITY_BEAM (custom) |
| … state | delta | from an all-zero `entity_state_t`, force on. Description: `custom_entity_state_t` if type is not NORMAL (`!(type & 1)`), else `entity_state_player_t` for 1 ≤ entnum ≤ maxclients, else `entity_state_t`. |
| end marker | 16 | `0xFFFF`. The client loops while the **peeked** 16 bits ≠ 0xFFFF, then consumes them. |
| instanced count | 6 | number of instanced baselines (**CS: 0**) |
| instanced[i] | delta | each from zero with `entity_state_t`, force on |
| *bit stream ends* | | |

The baseline is what a *new* entity in a packet is delta-encoded against
(§8.4). If an entity has no baseline the client still decodes it from zero;
it only logs "Non-instanced %i %s without baseline" at debug level.

Instanced baselines exist only when the count is > 0. The count also changes
the packet-entity header (§8.4), so with 0 that header bit is absent.

### 7.2 `svc_spawnstatic` (20)

| field | type |
|---|---|
| modelindex | short |
| sequence | byte |
| frame | byte |
| colormap | word |
| skin | byte |
| origin[0], angles[0], origin[1], angles[1], origin[2], angles[2] | coord, angle, coord, angle, coord, angle (**interleaved**) |
| rendermode | byte |
| if rendermode ≠ 0: renderamt, rendercolor r, g, b, renderfx | 5 × byte |

### 7.3 `svc_spawnstaticsound` (29), 14 bytes

| field | type |
|---|---|
| origin x, y, z | 3 × coord |
| sound index | short (a sentence number when the name starts with `!`) |
| volume | byte (vol × 255) |
| attenuation | byte (attn × 64) |
| entity | short |
| pitch | byte |
| flags | byte |

The game emits it with the SPAWNING flag set during load, so it goes into the
signon buffer. Otherwise it is sent in the broadcast datagram (**U**).

---

## 8. Per-frame messages to an active client

### 8.1 Rate and when to send

- Send a frame to a client when it is `active && spawned && fully_connected`,
  `now >= next_messagetime`, and the netchan rate limiter allows a packet.
  Then set `next_messagetime = now + frametime + next_messageinterval`.
- If the rate limiter blocks the packet, increment `chokecount` and skip the
  frame.
- `next_messageinterval` comes from userinfo `cl_updaterate`: `1/rate` when
  rate ≥ 10, else 0.1. Clamp it to `[1/sv_maxupdaterate, 1/sv_minupdaterate]`.
  Engine defaults are 30 and 10, but CS servers usually use
  `sv_maxupdaterate 101`. If there is no interval, use 0.05.
- Netchan rate: userinfo `rate` clamped to [1000, 100000], then to
  `sv_minrate`/`sv_maxrate` when set. Default 30000.
- A client whose reliable buffer overflowed is dropped ("Reliable channel
  overflowed").
- A client silent for more than `sv_failuretime` is not sent to.

### 8.2 Datagram layout (**U**), in order

The netchan puts any pending reliable data and fragments in front of this
body in the same packet.

| # | message | condition |
|---|---|---|
| 1 | `svc_time`: `byte 7`, `float sv.time` | always |
| 2 | `svc_choke`: `byte 42` (no payload) | if `chokecount > 0`. Reset the count after sending. |
| 3 | `svc_addangle`: `byte 38`, `hiresangle yawDelta` | if the game set `fixangle == 2` |
| 3' | `svc_setangle`: `byte 10`, `hiresangle ×3` (`angles` pitch, yaw, roll) | if `fixangle == 1`. Clear `fixangle` afterwards. |
| 4 | `svc_clientdata` | always (§8.3) |
| 5 | `svc_packetentities` or `svc_deltapacketentities` | always (§8.4) |
| 6 | `svc_event` | only if events are queued (format out of scope here; first field is a 5-bit count) |
| 7 | `svc_pings` | only when the client's last usercmd has `IN_SCORE` (scoreboard key) held (proxies: every 2 s) (§8.5) |
| 8 | the client's unreliable buffer | sounds, temp entities, `MSG_ONE_UNRELIABLE`/broadcast user messages, etc. Dropped for this frame if it doesn't fit. |

Reliable messages that arrive between frames (userinfo changes, `MSG_ONE` and
`MSG_ALL` user messages, lightstyle changes) go into **R** and ride along with
whichever packet the netchan sends next.

**Frame history**: store, for each sent frame, its entity list, clientdata and
weapon data in a ring of 64 slots (`MULTIPLAYER_BACKUP`, mask 63), indexed by
`outgoing_sequence & 63` *as written in this packet's header*. Make sure this
matches the netchan crate's pre/post-increment convention. Record the send
time for ping.

**Delta reference**: `clc_delta` from the client gives `delta_sequence` (a
byte). It is reset to −1 at the start of each client packet, so each packet
must carry it again. When it is −1, or when the referenced slot is older than
the ring (our safety rule; the stock engine trusts it), send full updates.

### 8.3 `svc_clientdata` (15)

`byte 15`, then one bit stream:

| field | bits | notes |
|---|---|---|
| has delta | 1 | 0 = from zero; 1 = from a previous frame |
| delta sequence | 8 | only if has delta = 1: `delta_sequence` (the byte the client sent) |
| clientdata | delta | `clientdata_t` description, force on, from zero or from `frames[delta & 63].clientdata` |
| repeated weapon entry: flag | 1 | `1` |
| … weapon index | 6 | 0..63 |
| … weapon data | delta | `weapon_data_t`, force on, from zero or the same slot of the delta frame. Sent only for weapons whose delta is non-empty, and only when the client has `cl_lw 1` and the game provides weapon data. |
| terminator | 1 | `0` |
| *bit stream ends* | | |

To HLTV proxies only the id byte is sent.

### 8.4 Packet entities

| `svc_packetentities` (40): full | `svc_deltapacketentities` (41): delta |
|---|---|
| `byte 40` | `byte 41` |
| `short` number of entities in this frame | `short` number of entities in the **resulting** frame (unchanged ones included) |
| — | `byte` delta sequence (the from-frame) |
| bit stream: entity records, then 16 zero bits, then pad | same |

The entity list is sorted by entity number in ascending order. It holds what
the visibility logic selected: player slots 1..maxclients that are
active/spawned and not proxies, then other edicts. **The world (0) is never
in packets.** Max 256 entities (`MAX_PACKET_ENTITIES`).

**Entity record header.** `numbase` starts at 0 and becomes `num` after each
record.

| field | full update | delta update |
|---|---|---|
| first bit | `1` if `num == numbase + 1` ("next"), else `0` | `remove` flag |
| number (omitted when "next" in full mode) | either `0` + 6-bit `num - numbase` (when 1 ≤ diff ≤ 63), or `1` + 11-bit absolute `num` | same |
| if not removed: custom | 1 bit (1 = ENTITY_BEAM, decoded with `custom_entity_state_t`) | same |
| if instanced baselines exist (count > 0 in §7.1): newbl | 1 bit, then 6-bit index if 1 | same |
| full only, if not newbl: offset | 1 bit, then 6-bit `offset` if 1. Delta from the entity `offset` positions earlier *in this same packet* instead of the baseline. | — |
| body | delta (description: custom → `custom_entity_state_t`; 1..maxclients → `entity_state_player_t`; else `entity_state_t`) | same; removed records have no body |

Delta sources:

- **Full**: every entity is encoded with force on, against its baseline
  (§7.1). The alternatives are an instanced baseline when newbl is set, or an
  earlier entity in the packet when `offset` is set. `offset = 0` /
  `newbl = 0` (plain baseline) is always valid; the offset search is only a
  size optimization.
- **Delta**: walk the old frame's list and the new list together, in order of
  entity number:
  - same number in both: delta against the old state **with force off**. If
    nothing changed, the header and body are **omitted entirely**, because
    the header is only written when the delta has at least one field.
  - only in new: delta against the baseline, force on, header with
    remove = 0.
  - only in old: header with remove = 1, no body.
- **End of list**: 16 zero bits. The client loops while the *peeked* 16 bits
  ≠ 0, then reads 16 bits that must be 0 ("missing end tag" otherwise).

Client effects:

- The first `svc_packetentities` after signon 1 makes the client set
  `signon = 2`, so it becomes `ca_active` (§2).
- If the client's delta frame is invalid or too old, it sends
  `stringcmd "fullupdate"` and expects to be resynced. To resync, send full
  updates until it acks again (**UNVERIFIED** exact trigger condition).
- "remove" in a full update, or more than 256 entities, are client errors
  (`Host_EndGame`, client disconnects).

### 8.5 `svc_pings` (17)

`byte 17`, then a bit stream. For each **active** client slot:

- `1` bit
- 5-bit slot
- 12-bit ping in ms
- 7-bit packet loss in %

then a `0` bit and padding. Ping and loss values are cached and refreshed
every 2 s.

### 8.6 `clc_move` (2): what the server must consume

| field | type | notes |
|---|---|---|
| length | byte | `mlen` = length of the munged region |
| checksum | byte | CRC byte over the region |
| region | `mlen` bytes | Munge(1)-munged with seq = netchan incoming sequence. Starts right after the checksum. |

Unmunged region layout:

1. `byte` packet loss: bit 7 = voice loopback, bits 0–6 = loss %
2. `byte numbackup`
3. `byte numcmds`
4. `numbackup + numcmds` usercmd deltas (`usercmd_t` description, each its own
   bit stream, oldest first, each from the previous one, the first from zero)

Rules:

- Only one `clc_move` per packet is accepted.
- `numbackup + numcmds` must be < 63, otherwise drop the client.
- The checksum is `COM_BlockSequenceCRCByte(region, len, incoming_sequence)`:
  a CRC-32 over up to 60 bytes plus 4 bytes from the CRC table at
  `seq % 0x3FC`, finalized.
- If the checksum fails, ignore the commands.
- Minimum: skip `2 + mlen` bytes. Real handling feeds the player movement
  code.

### 8.7 Other string commands from the client during sign-on and early game

| command | origin | server action |
|---|---|---|
| `new`, `sendres`, `spawn`, `sendents` | engine | as above |
| `fullupdate` | engine (bad delta, demo record) | engine: send `svc_updateuserinfo` for all connected slots (**F**), rate-limited to one per 0.45 s, then pass to the game DLL. CS resends HUD state (ScoreInfo, TeamInfo, …), limited to one per 0.6 s. |
| `dlfile <path>` | engine | file download over the file fragment stream. Out of scope; minimum is to reply **R** `svc_filetxferfailed` (`byte 49`, `string path`). |
| `VModEnable <0\|1>`, `vban <hex> …` | client DLL voice manager (also the answer to the `ReqState` user message) | game: voice masks. Minimum: ignore. |
| `setinfo <k> <v>`, `name`, `kill`, `ping`, `status`, `dropclient` | engine | engine-level. Minimum: `setinfo` updates userinfo; ignore the rest. |
| anything else (`cl_setautobuy`, `specmode`, `menuselect`, `jointeam`, `say`, …) | client DLL / user | passed to the game DLL `ClientCommand` (truncated to 127 chars). Minimum: ignore. Exact set sent by the CS client at spawn is **UNVERIFIED**. |

---

## 9. Counter-Strike user messages

Registered by ReGameDLL_CS in this order. Ids assume nothing else registered
first, which matches a fresh server process. `size` −1 = variable (sent as
255 in `svc_newusermsg`). A variable message on the wire is `byte id`,
`byte len`, `len` bytes; a fixed one is `byte id` + `size` bytes. Max payload
192.

The first two are registered by the voice manager when the game rules are
created (worldspawn precache). The rest come from `LinkUserMessages` in
`ServerActivate`.

| id | name | size | id | name | size | id | name | size |
|---|---|---|---|---|---|---|---|---|
| 64 | VoiceMask | 8 | 92 | WeapPickup | 1 | 120 | BombDrop | 7 |
| 65 | ReqState | 0 | 93 | ItemPickup | −1 | 121 | BombPickup | 0 |
| 66 | CurWeapon | 3 | 94 | HideWeapon | 1 | 122 | ClCorpse | −1 |
| 67 | Geiger | 1 | 95 | SetFOV | 1 | 123 | HostagePos | 8 |
| 68 | Flashlight | 2 | 96 | ShowMenu | −1 | 124 | HostageK | 1 |
| 69 | FlashBat | 1 | 97 | ScreenShake | 6 | 125 | HLTV | 2 |
| 70 | Health | 1 | 98 | ScreenFade | 10 | 126 | SpecHealth | 1 |
| 71 | Damage | 12 | 99 | AmmoX | 2 | 127 | ForceCam | 3 |
| 72 | Battery | 2 | 100 | SendAudio | −1 | 128 | ADStop | 0 |
| 73 | Train | 1 | 101 | RoundTime | 2 | 129 | ReceiveW | 1 |
| 74 | HudTextPro | −1 | 102 | Money | 5 | 130 | CZCareer | −1 |
| 75 | HudText | −1 | 103 | ArmorType | 1 | 131 | CZCareerHUD | −1 |
| 76 | SayText | −1 | 104 | BlinkAcct | 1 | 132 | ShadowIdx | 4 |
| 77 | TextMsg | −1 | 105 | StatusValue | −1 | 133 | TaskTime | 4 |
| 78 | WeaponList | −1 | 106 | StatusText | −1 | 134 | Scenario | −1 |
| 79 | ResetHUD | 0 | 107 | StatusIcon | −1 | 135 | BotVoice | 2 |
| 80 | InitHUD | 0 | 108 | BarTime | 2 | 136 | BuyClose | 0 |
| 81 | ViewMode | 0 | 109 | ReloadSound | 2 | 137 | SpecHealth2 | 2 |
| 82 | GameTitle | 1 | 110 | Crosshair | 1 | 138 | BarTime2 | 4 |
| 83 | DeathMsg | −1 | 111 | NVGToggle | 1 | 139 | ItemStatus | 1 |
| 84 | ScoreAttrib | 2 | 112 | Radar | 7 | 140 | Location | −1 |
| 85 | ScoreInfo | 9 | 113 | Spectator | 2 | 141 | BotProgress | −1 |
| 86 | TeamInfo | −1 | 114 | VGUIMenu | −1 | 142 | Brass | −1 |
| 87 | TeamScore | −1 | 115 | TutorText | −1 | 143 | Fog | 7 |
| 88 | GameMode | 1 | 116 | TutorLine | −1 | 144 | ShowTimer | 0 |
| 89 | MOTD | −1 | 117 | TutorState | −1 | 145 | HudTextArgs | −1 |
| 90 | ServerName | −1 | 118 | TutorClose | −1 | 146 | Account* | 5 |
| 91 | AmmoPickup | 2 | 119 | AllowSpec | 1 | 147 | HealthInfo* | 5 |

\* Account and HealthInfo exist only in "latest" builds (2023+ client; the
installed `cstrike/cl_dlls/client.so` does hook both). `Logo` (size 1) is
registered lazily on impulse 99 and can be omitted.

The client fails on a message id it never received a registration for
("DispatchUserMsg: Illegal User Msg %d") or one over 192 bytes. A registered
name that the client DLL does not hook is harmless (**UNVERIFIED**, believed
to be silently dropped).

---

## 10. CS defaults

### 10.1 Movevars and related cvars

| movevar | cvar | engine default | CS note |
|---|---|---|---|
| gravity | sv_gravity | 800 | worldspawn forces 800 |
| stopspeed | sv_stopspeed | 100 | |
| maxspeed | sv_maxspeed | 320 | worldspawn sets 900; server.cfg here sets 320. Which value is live after map load depends on exec order (**UNVERIFIED**). Send 320; per-player speed comes from clientdata `maxspeed` anyway. |
| spectatormaxspeed | sv_spectatormaxspeed | 500 | |
| accelerate | sv_accelerate | 10 | CS servers often use 5 |
| airaccelerate | sv_airaccelerate | 10 | |
| wateraccelerate | sv_wateraccelerate | 10 | |
| friction | sv_friction | 4 | |
| edgefriction | edgefriction | 2 | |
| waterfriction | sv_waterfriction | 1 | |
| entgravity | — | 1.0 (fixed) | |
| bounce | sv_bounce | 1 | |
| stepsize | sv_stepsize | 18 | worldspawn forces 18 |
| maxvelocity | sv_maxvelocity | 2000 | |
| zmax | sv_zmax | 4096 | worldspawn: its `MaxRange` key, else 4096 |
| waveHeight | sv_wateramp | 0 | worldspawn `WaveHeight` key |
| footsteps | mp_footsteps | 1 | |
| rollangle / rollspeed | sv_rollangle / sv_rollspeed | 0 / 0 | |
| skycolor_r,g,b | sv_skycolor_* | 0 | set by the map's `light_environment` |
| skyvec_x,y,z | sv_skyvec_* | 0 | same |
| skyName | sv_skyname | `"desert"` | worldspawn `skyname` key (read it from the BSP entity lump). The client loads `gfx/env/<name>{rt,bk,lf,ft,up,dn}`. |

Other: `sv_maxupdaterate` 30 (engine) / 101 (typical CS), `sv_minupdaterate`
10, `sv_cheats` 0, `deathmatch` 1 for a multiplayer CS server,
`mp_consistency` 1 (CS default; we send no consistency list anyway).

### 10.2 CS lightstyles (worldspawn)

| index | style |
|---|---|
| 0 | `m` |
| 1 | `mmnmmommommnonmmonqnmmo` |
| 2 | `abcdefghijklmnopqrstuvwxyzyxwvutsrqponmlkjihgfedcba` |
| 3 | `mmmmmaaaaammmmmaaaaaabcdefgabcdefg` |
| 4 | `mamamamamama` |
| 5 | `jklmnopqrstuvwxyzyxwvutsrqponmlkj` |
| 6 | `nmonqnmomnmomomno` |
| 7 | `mmmaaaabcdefgmmmmaaaammmaamm` |
| 8 | `mmmaaammmaaammmabcdefaaaammmmabcdefmmmaaaa` |
| 9 | `aaaaaaaazzzzzzzz` |
| 10 | `mmamammmmammamamaaamammma` |
| 11 | `abcdefghijklmnopqrrqponmlkjihgfedcba` |
| 12 | `mmnnmmnnnmmnn` |
| 63 | `a` |
| others | `""` |

Switchable lights (`light` entities with targetnames) get styles 32+ from the
map compiler. The game sets them at spawn from each light's `style` and
`pattern` keys. If they are left empty the lights may render wrong
(**UNVERIFIED** how the client treats an empty style; probably as fully lit
or `m`).

---

## 11. Minimum viable subset

Goal: a stock CS 1.6 client loads the map, renders it and is spawned at a
point with a working view.

### 11.1 Must send

1. **`new` reply**:
   - `svc_serverinfo` with the correct protocol, spawncount, munged
     **correct map CRC**, maxclients, playernum, gametype 1, `"cstrike"`,
     hostname, `maps/<map>.bsp`, `""`, VAC 0
   - `svc_sendextrainfo` (`""`, 0)
   - **all 7 `svc_deltadescription`** with exact stock field tables
   - `svc_newmovevars`
   - `svc_cdtrack` 0 0
   - `svc_setview`
   - `svc_newusermsg` for every message we will ever send (at least the ones
     in §9 we use; sending the whole CS list is cheap and keeps the client DLL
     happy)
   - `fullserverinfo` stufftext (`\*gamedir\cstrike`)
   - `svc_updateuserinfo` for the player
2. **`sendres` reply**: `svc_resourcelist` with **no consistency list**:
   - `maps/<map>.bsp` (t_model, index 1, FATALIFMISSING, real size)
   - `*1`..`*N` (t_model, indices 2..N+1, size 0, FATALIFMISSING) for every
     BSP submodel (`numsubmodels - 1` of them), so that brush entities'
     `modelindex` resolve
   - `models/player.mdl` (t_model, next index). The client gives this exact
     name special treatment: player entities whose modelindex points to it
     are drawn with the model named in their userinfo `model` key
     (`models/player/<m>/<m>.mdl`, loaded from local files). Use its index as
     the modelindex of every player entity. This matters for *other* players;
     the local first-person player is not drawn.
   - Anything else is optional. `svc_resourcerequest` can be skipped (then no
     `clc_resourcelist` arrives), and so can decals, sounds, events and
     generic resources. Every listed file must exist on the client or be
     downloadable. A missing FATALIFMISSING model or sound disconnects the
     client ("Cannot continue without model %s, disconnecting."). Prefer
     listing only stock files.
3. **`spawn` reply**:
   - signon buffer = just `svc_spawnbaseline`, holding at least entity 0
     (world: modelindex 1, solid BSP, movetype push) and the player slot
     entities, with 0 instanced baselines
   - `svc_time`
   - `svc_updateuserinfo`
   - 64 × `svc_lightstyle` (styles 0..12 and 63 as in §10.2, the rest `""`)
   - `svc_setangle`
   - `svc_clientdata` (from zero)
   - `svc_signonnum 1`
   - `svc_voiceinit "" 0`
4. **After `sendents`**, regular frames at the update rate:
   - `svc_time`
   - `svc_clientdata`: at minimum `origin`, `view_ofs` (CS standing eye
     height `0 0 17`; **UNVERIFIED** that this exact value is required),
     `health` > 0, `maxspeed` (e.g. 250), `fov` (90; 0 may also mean
     default, **UNVERIFIED**), `flags` (`FL_CLIENT` / `FL_ONGROUND` as
     appropriate). Weapon list terminator 0.
   - `svc_packetentities` (or a delta) containing **at least the local player
     entity** (`playernum+1`, player delta): modelindex = player.mdl index,
     origin = clientdata origin, angles, `movetype` = WALK (3),
     `solid` = SLIDEBOX (3), mins/maxs of the standing hull, and the
     player-only fields `gaitsequence` / `team` / `playerclass` as zero. The
     client's prediction and view use the local player's packet state
     together with clientdata (**UNVERIFIED** exactly which fields are
     essential; including it is safe).
   - The first `svc_packetentities` is what flips the client to `ca_active`,
     so **at least one frame must follow `sendents`**.

### 11.2 Can be stubbed or ignored

- `svc_print` banner
- mapcycle string (`""`)
- client.dll MD5 (zeros)
- `svc_resourcerequest` / `clc_resourcelist`
- the consistency list and `clc_fileconsistency`
- `svc_resourcelocation`
- decals
- static entities and sounds
- `WeaponList` (no weapon HUD)
- `svc_voiceinit` codec (`""`)
- `svc_pings` (send nothing until IN_SCORE support)
- `svc_event`
- `svc_choke`
- the instanced and offset baseline optimizations
- the `spawn` CRC comparison (we already sent the right CRC)
- `clc_move` contents (skip by length), `clc_voicedata`, `clc_cvarvalue*`
- `fullupdate` (answering with nothing is tolerated; **UNVERIFIED** whether
  the client then stalls on a bad delta, so prefer sending a full packet
  entities update)
- `VModEnable`, `vban` and other game string commands

---

## 12. Things the client checks and disconnects over

| Trigger | Client message / effect |
|---|---|
| `svc_serverinfo` protocol ≠ 48 | "Server returned version %i, not %i" → disconnect |
| `svc_version` protocol ≠ 48 | "CL_Parse_Version: Server is protocol %i instead of %i" |
| maxclients 0 or > 32 | "Bad maxclients (%u) from server" → disconnect |
| gamedir ≠ client game | "Server is running game %s.  Restart in that game to connect." → disconnect |
| map CRC mismatch (checked while parsing serverinfo, unless the client hosts the server or plays a demo) | "Your map [%s] differs from the server's." → disconnect |
| client.dll MD5 mismatch (only if the *client's* liblist has `clientcrccheck`) | "Your .dll [%s] differs from the server's." |
| missing delta description | "Couldn't find delta for %s" |
| missing model or sound (not downloadable, FATALIFMISSING), or missing event script | "Cannot continue without model/sound/script %s, disconnecting." |
| client could not load the world | "Client world model is NULL" → disconnect |
| model fails consistency on the client side | "Cannot continue with altered model %s, disconnecting." |
| corrupt resource list | "Resource list corrupted." (fatal) |
| more consistency files than the client supports | "Consistency:  server sent too many filenames" |
| `svc_bad` or an unparsable message | "CL_ParseServerMessage: Bad server message" / "Illegible server message - %s" → disconnect |
| user message id not registered, or > 192 bytes | "DispatchUserMsg:  Illegal User Msg %d" / "… sent too much data" |
| `svc_updateuserinfo` slot ≥ 32 | "svc_updateuserinfo > MAX_CLIENTS" |
| `svc_lightstyle` index ≥ 64 | "svc_lightstyle > MAX_LIGHTSTYLES" |
| packet entities overrun, bad read, > 256 entities, "remove" in a full update | "msg_badread in packetentities" / "newindex == MAX_PACKET_ENTITIES" → `Host_EndGame` |
| entity number ≥ the client's max edicts, which is `liblist edicts + 15 × (maxclients − 1)` from the *client's* liblist (CS: `edicts 1800`, so 1800 + 15×(maxclients−1), capped by the 11-bit wire field at 2047) | "CL_EntityNum: %i is an invalid number, cl.max_edicts is %i" |
| `svc_disconnect` (`byte 2`, `string reason`) | clean disconnect with that reason |
| netchan or fragment errors, timeouts | handled in the netchan layer (out of scope) |

Server-side reasons the stock server drops a client during sign-on:

- reliable overflow
- a bad `clc` id
- `clc_move` with a bad length or too many commands
- `clc_fileconsistency` bad data or mismatch
- `clc_resourcelist` abuse (ReHLDS)
- the 5-second map CRC check failing
- game `ClientConnect` rejection

---

## 13. UNVERIFIED points (summary)

1. The client looks deltas up by name, so the order of `svc_deltadescription`
   messages does not matter.
2. Struct offsets in the delta descriptions are identical for the 64-bit
   (`engine_amd64.so`) client. Capture real bytes to confirm.
3. The cdkey-hash 16 bytes in `svc_updateuserinfo` are not validated by the
   client.
4. The full key set of a stock dedicated server's `fullserverinfo` string
   (beyond `*gamedir`).
5. The stock `sv_voicequality` default (likely 3) and whether the stock
   engine sends the codec only when voice is enabled.
6. Which `sv_maxspeed` (900 from worldspawn or 320 from server.cfg) is live
   after map load on a stock CS server.
7. How the client renders an empty lightstyle string (styles 13–62).
8. That a registered user message with no client-DLL hook is silently
   ignored.
9. The exact condition under which the client sends `fullupdate` in
   `CL_ParsePacketEntities` (believed: delta frame invalid or too old), and
   whether answering it with nothing stalls the client.
10. Which clientdata and local-player entity fields are strictly required for
    a correct first-person view (`view_ofs 0 0 17`, `fov`, `flags`, the
    player entity in packets).
11. The exact set of client-DLL string commands the CS client sends after
    `sendents` (`VModEnable`, `vban`, `cl_setautobuy`, `specmode`, …).
12. The map-missing path in `CL_CheckCRCs` (download first, CRC check later):
    not traced.
