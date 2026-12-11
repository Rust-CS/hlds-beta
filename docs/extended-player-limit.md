# GoldRust protocol 248

The standard GoldSrc profile uses protocol 48 and supports up to 32 players. Setting `server.max_players` to 33 through 100 selects GoldRust protocol 248. Both profiles use the existing connectionless challenge and Steam handshake layout. Protocol 248 requires a client engine compatible with this extension. A launcher launching a stock client cannot change the engine's network formats or player limits.

## Client requirements

| Area | Protocol 248 |
| --- | --- |
| Direct connection | Send protocol number `248` in the existing `connect` command. A server configured for protocol 248 rejects protocol 48 before sign-on. |
| Discovery | `A2S_INFO` reports protocol byte `248` and the configured player limit in the existing `max_players` byte. |
| Sign-on | `svc_serverinfo` reports protocol `248` as a little-endian signed 32-bit integer. The existing byte fields for the maximum clients and zero-based local slot are unchanged. |
| Player indexes | Size client-engine and HUD player tables for up to 100 players. Slots in userinfo and pings are zero-based. Player entity numbers and CS scoreboard player IDs are one-based. Read the number of reserved player entities from `svc_serverinfo`. |
| `svc_pings` (17) | Each entry starts with a 1 bit, then a **7-bit** zero-based player slot, 12-bit ping and 7-bit loss. A lone 0 bit terminates the list. Fields are packed least-significant bit first. Protocol 48 uses 5 slot bits. |
| Server datagrams | Accept UDP datagrams up to 16,384 bytes including the netchan header. Sequence numbers, scrambling, and reliable fragment formats are unchanged. |
| Snapshots | Allocate enough room for the full player roster and the map entities in a single snapshot. Entity numbers and packet entity counts are unchanged on the wire. Use the player delta table for every advertised player slot and the field widths announced in `svc_deltadescription`. In particular, an unsigned entity `owner` field uses at least 7 bits in protocol 248. |

Check slots 33 and 100 in the scoreboard, HUD and player entities when testing a client engine. A full 50-vs-50 match also needs a map with enough separate spawn positions for both teams. The included `de_dust2` profile is for connection testing.
