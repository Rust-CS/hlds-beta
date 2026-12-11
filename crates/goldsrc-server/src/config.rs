//! Server configuration: a TOML file, overridable from the command line and at
//! runtime with `set section.key value`.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub server: ServerConfig,
    pub game: GameConfig,
    pub physics: PhysicsConfig,
    pub maps: MapsConfig,
    /// Per-plugin tables, keyed by plugin name.
    pub plugins: toml::Table,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ServerConfig {
    pub name: String,
    pub address: SocketAddr,
    pub max_players: u8,
    /// Stationary server-side clients. At least two slots stay open for players.
    pub fake_clients: u8,
    /// Empty means no password.
    pub password: String,
    /// Empty disables remote console access.
    pub rcon_password: String,
    /// The Half-Life install (the directory that contains `cstrike`).
    pub base_dir: PathBuf,
    pub game_dir: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GameConfig {
    /// Seconds players stand still at the start of a round.
    pub freeze_time: f32,
    /// Seconds a round lasts after freeze time.
    pub round_time: f32,
    /// Seconds after freeze time during which buying is allowed.
    pub buy_time: f32,
    pub start_money: i32,
    pub max_money: i32,
    /// Minutes before the map changes; 0 = never.
    pub time_limit: f32,
    /// Rounds before the map changes; 0 = no limit.
    pub max_rounds: u32,
    pub friendly_fire: bool,
    /// Seconds from planting the bomb to the explosion.
    pub c4_timer: f32,
    /// Hostage kills that get a T kicked; 0 = never.
    pub hostage_penalty: u32,
    /// How many more players one team may have than the other.
    pub team_size_difference: u8,
    pub auto_team_balance: bool,
    /// Everyone hears everyone on voice, dead or alive.
    pub all_talk: bool,
    pub footsteps: bool,
    pub motd: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PhysicsConfig {
    pub gravity: f32,
    pub max_speed: f32,
    pub accelerate: f32,
    pub air_accelerate: f32,
    pub friction: f32,
    pub stop_speed: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MapsConfig {
    pub start: String,
    /// Played in order after `start`; empty keeps the current map.
    pub cycle: Vec<String>,
    /// Overrides the cycle for the next change only (set by votes).
    pub next: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            server: ServerConfig::default(),
            game: GameConfig::default(),
            physics: PhysicsConfig::default(),
            maps: MapsConfig::default(),
            plugins: toml::Table::new(),
        }
    }
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            name: "Rust GoldSrc Server".into(),
            address: "0.0.0.0:27015".parse().unwrap(),
            max_players: 16,
            fake_clients: 0,
            password: String::new(),
            rcon_password: String::new(),
            base_dir: PathBuf::from("."),
            game_dir: "cstrike".into(),
        }
    }
}

impl Default for GameConfig {
    fn default() -> Self {
        Self {
            freeze_time: 6.0,
            round_time: 120.0,
            buy_time: 90.0,
            start_money: 800,
            max_money: 16_000,
            time_limit: 0.0,
            max_rounds: 0,
            friendly_fire: false,
            c4_timer: 35.0,
            hostage_penalty: 13,
            team_size_difference: 2,
            auto_team_balance: true,
            all_talk: false,
            footsteps: true,
            motd: String::new(),
        }
    }
}

impl Default for PhysicsConfig {
    fn default() -> Self {
        Self {
            gravity: 800.0,
            max_speed: 320.0,
            accelerate: 5.0,
            air_accelerate: 10.0,
            friction: 4.0,
            stop_speed: 75.0,
        }
    }
}

impl Default for MapsConfig {
    fn default() -> Self {
        Self {
            start: "de_dust2".into(),
            cycle: Vec::new(),
            next: String::new(),
        }
    }
}

impl Config {
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let config: Self =
            toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        config.validate()?;
        Ok(config)
    }

    pub fn validate(&self) -> Result<(), String> {
        if !(1..=goldsrc_proto::MAX_PLAYERS).contains(&self.server.max_players) {
            return Err(format!(
                "server.max_players must be between 1 and {}",
                goldsrc_proto::MAX_PLAYERS
            ));
        }
        if self.server.fake_clients > self.server.max_players.saturating_sub(2) {
            return Err("server.fake_clients must leave at least two player slots free".into());
        }
        Ok(())
    }

    pub fn game_path(&self) -> PathBuf {
        self.server.base_dir.join(&self.server.game_dir)
    }

    /// The value at a dotted path such as `game.round_time`, as TOML.
    pub fn get(&self, key: &str) -> Option<String> {
        let root = toml::Value::try_from(self).ok()?;
        let value = key.split('.').try_fold(&root, |v, part| v.get(part))?;
        Some(match value {
            toml::Value::String(s) => s.clone(),
            other => other.to_string(),
        })
    }

    /// Sets a dotted path. The value is read as TOML, falling back to a plain
    /// string, and must fit the setting's type.
    pub fn set(&mut self, key: &str, value: &str) -> Result<(), String> {
        let mut root = toml::Value::try_from(&*self).map_err(|e| e.to_string())?;
        let parts: Vec<&str> = key.split('.').collect();
        let (last, path) = parts.split_last().ok_or("empty key")?;
        let mut table = &mut root;
        for part in path {
            table = table
                .get_mut(part)
                .ok_or_else(|| format!("unknown setting {key}"))?;
        }
        let table = table
            .as_table_mut()
            .ok_or_else(|| format!("unknown setting {key}"))?;
        let in_plugins = parts.first() == Some(&"plugins");
        if !table.contains_key(*last) && !in_plugins {
            return Err(format!("unknown setting {key}"));
        }
        let parsed = toml::from_str::<toml::Table>(&format!("v = {value}"))
            .ok()
            .and_then(|mut t| t.remove("v"))
            .unwrap_or_else(|| toml::Value::String(value.to_string()));
        table.insert(last.to_string(), parsed);
        let config: Self = root
            .try_into()
            .map_err(|e: toml::de::Error| format!("{key}: {}", e.message()))?;
        config.validate()?;
        *self = config;
        Ok(())
    }
}

/// Command line: `[--config FILE] [--basedir DIR] [--map NAME] [--port N]
/// [--set key=value]...`. Without `--config`, `server.toml` is read if present.
pub fn from_args(args: impl IntoIterator<Item = String>) -> Result<Config, String> {
    let args: Vec<String> = args.into_iter().collect();
    let mut config_path = None;
    let mut overrides = Vec::new();
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let mut value = || {
            it.next()
                .cloned()
                .ok_or_else(|| format!("{flag} needs a value"))
        };
        match flag.as_str() {
            "--config" | "-c" => config_path = Some(PathBuf::from(value()?)),
            "--basedir" => overrides.push(("server.base_dir".into(), quote(&value()?))),
            "--map" => overrides.push(("maps.start".into(), quote(&value()?))),
            "--port" => {
                let port: u16 = value()?.parse().map_err(|_| "bad --port")?;
                overrides.push(("port".into(), port.to_string()));
            }
            "--set" => {
                let kv = value()?;
                let (k, v) = kv
                    .split_once('=')
                    .ok_or_else(|| format!("--set expects key=value, got {kv}"))?;
                overrides.push((k.trim().to_string(), v.trim().to_string()));
            }
            other => return Err(format!("unknown option {other} (try --help)")),
        }
    }

    let mut cfg = match config_path {
        Some(path) => Config::load(&path)?,
        None if Path::new("server.toml").exists() => Config::load(Path::new("server.toml"))?,
        None => Config::default(),
    };
    for (key, value) in overrides {
        if key == "port" {
            cfg.server.address.set_port(value.parse().unwrap());
        } else {
            cfg.set(&key, &value)?;
        }
    }
    Ok(cfg)
}

fn quote(s: &str) -> String {
    toml::Value::String(s.to_string()).to_string()
}

pub const USAGE: &str = "\
usage: goldsrc-server [options]
  -c, --config FILE   settings file (default: server.toml if present)
      --basedir DIR   Half-Life install directory
      --map NAME      first map
      --port N        UDP port
      --set KEY=VALUE override any setting, e.g. --set game.freeze_time=3";

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(s: &[&str]) -> Result<Config, String> {
        from_args(s.iter().map(|s| s.to_string()))
    }

    #[test]
    fn flags_and_overrides() {
        let cfg = parse(&[
            "--port",
            "27016",
            "--map",
            "de_inferno",
            "--set",
            "server.max_players=10",
            "--set",
            "game.friendly_fire=true",
        ])
        .unwrap();
        assert_eq!(cfg.server.address.port(), 27016);
        assert_eq!(cfg.maps.start, "de_inferno");
        assert_eq!(cfg.server.max_players, 10);
        assert!(cfg.game.friendly_fire);
    }

    #[test]
    fn errors() {
        assert!(parse(&["--port"]).is_err());
        assert!(parse(&["--set", "server.max_players=1000"]).is_err());
        assert!(parse(&["--set", "game.nope=1"]).is_err());
        assert!(parse(&["-what"]).is_err());
    }

    #[test]
    fn get_and_set() {
        let mut cfg = Config::default();
        cfg.set("game.round_time", "90").unwrap();
        assert_eq!(cfg.game.round_time, 90.0);
        cfg.set("server.name", "My server").unwrap();
        assert_eq!(cfg.get("server.name").as_deref(), Some("My server"));
        assert_eq!(cfg.get("game.start_money").as_deref(), Some("800"));
        cfg.set("plugins.welcome.text", "hi").unwrap_err();
        cfg.plugins
            .insert("welcome".into(), toml::Table::new().into());
        cfg.set("plugins.welcome.text", "hi").unwrap();
        assert_eq!(cfg.get("plugins.welcome.text").as_deref(), Some("hi"));
    }

    #[test]
    fn toml_file_round_trip() {
        let text = toml::to_string(&Config::default()).unwrap();
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back, Config::default());
        let partial: Config = toml::from_str("[game]\nfreeze_time = 2\n").unwrap();
        assert_eq!(partial.game.freeze_time, 2.0);
        assert_eq!(partial.game.start_money, 800);
    }
}
