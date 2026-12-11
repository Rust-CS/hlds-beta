# hlds-beta

A GoldSrc-compatible (protocol 48) Counter-Strike 1.6 dedicated server, written from scratch in Rust.

Clean-room: no code from HLDS, ReHLDS, Xash3D or the HLSDK. They are only used to learn the wire format.

## Status

- [x] Server browser queries (A2S_INFO / PLAYER / RULES with challenges)
- [x] `getchallenge` / `connect` handshake and validation
- [x] Netchan (sequencing, reliable messages, fragments; no bzip2 yet)
- [x] Sign-on, delta-compressed snapshots
- [x] BSP collision and server-side Counter-Strike player movement
- [x] Several players: animation, collision, userinfo
- [x] Console, remote console (rcon), map changes, TOML config, plugins
- [x] Counter-Strike rounds: teams and classes (VGUI or text menus), freeze time, round wins, money and loss bonus, scoreboard, chat, fall damage, buy zones
- [x] All guns with client-side prediction (recoil, spread, penetration, silencers, bursts, zoom, shotgun reloads); buying weapons, ammo and armor
- [x] Dropping and picking up weapons, hitboxes from the player models, lag compensation
- [x] HE, flash and smoke grenades; the bomb on de_ maps (plant, defuse with or without a kit, explosion, round rules)
- [x] Map logic: doors, buttons, triggers, relays, multi_manager, switchable lights
- [x] Breakables (glass, crates, vents; restored every round)
- [x] Hostages: following, rescue, damage, radar and money
- [x] Weapons placed on the map (`armoury_entity`), scorch marks from explosions
- [ ] Shield, night vision
- [ ] Steam ticket validation (LAN only for now)

## Run

For a Linux host, see the [Docker and GitHub Container Registry guide](docs/docker.md).

See [the Windows build and launcher guide](docs/windows-server.md) for packaging and client connection details.

The optional 100-slot profile requires a client that implements [GoldRust protocol 248](docs/extended-player-limit.md).

    cp server.example.toml server.toml    # then set server.base_dir
    cargo run --release -p goldsrc-server

or without a config file:

    cargo run --release -p goldsrc-server -- --basedir ~/.steam/steam/steamapps/common/Half-Life --map de_dust2

`base_dir` is the directory that contains `cstrike/` (maps, models and `delta.lst` are read from there; nothing from Valve is shipped here). Then type `connect 127.0.0.1:27015` in the CS 1.6 console.

Options: `--config FILE`, `--basedir DIR`, `--map NAME`, `--port N`, `--set key=value` (any setting, e.g. `--set game.round_time=90`).

## Console

The server reads commands from its terminal; with `server.rcon_password` set they also work remotely (`rcon_password ...; rcon status` in the game console).

| command | |
|---|---|
| `status` | players and map |
| `say TEXT` | chat message from the server |
| `kick PLAYER [REASON]` | by name, `#userid` or slot |
| `map NAME`, `next`, `maps` | change map, go to the next one in `maps.cycle`, list installed maps |
| `get KEY`, `set KEY VALUE`, `settings [SECTION]` | read or change settings live |
| `quit` | stop the server |

## Plugins

Built in and enabled from the config (see `server.example.toml`):

- `welcome` — greeting and join/leave announcements
- `mapvote` — `rtv` (rock the vote), map vote before the time limit, `nextmap`, `timeleft`, `currentmap`
- `admin` — `!kick`, `!map`, `!restart`, `!say`, and `admin <console command>` for players listed in the config

A plugin is a Rust type implementing `plugin::Plugin`; it gets callbacks (join, leave, chat, commands, rounds, kills, a 1 s tick) and an `Api` to act on the server.

GoldRust also supports a subset of AMX Mod X Pawn plugins. See the [Pawn plugin guide](docs/pawn-plugins.md) for configuration and the supported API.

## License

Licensed under either of [Apache License 2.0](LICENSE-APACHE) or [MIT](LICENSE-MIT) at your option.
Unless you state otherwise, contributions are dual-licensed the same way.
