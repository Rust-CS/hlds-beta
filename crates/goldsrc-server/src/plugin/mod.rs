//! Built-in plugins. Each one is enabled by a `[plugins.NAME]` table in the
//! config (unless it sets `enabled = false`) and reacts to game events through [`Api`].

mod admin;
mod mapvote;
mod pawn;
mod welcome;

use std::time::Duration;

use serde::de::DeserializeOwned;

use crate::server::Server;

pub use crate::game::Team;

#[derive(Debug, Clone, PartialEq)]
pub struct PlayerInfo {
    pub slot: usize,
    pub user_id: i32,
    pub name: String,
    pub team: Team,
    pub alive: bool,
    pub frags: i32,
    pub deaths: i32,
    pub ping_ms: u32,
    pub bot: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chat {
    /// Show the message as usual.
    Pass,
    /// Swallow it (e.g. it was a command for the plugin).
    Block,
}

#[allow(unused_variables)]
pub trait Plugin: Send {
    fn name(&self) -> &str;
    fn initialized(&mut self, api: &mut Api) {}
    fn player_joined(&mut self, api: &mut Api, slot: usize) {}
    fn player_left(&mut self, api: &mut Api, slot: usize, name: &str) {}
    fn chat(&mut self, api: &mut Api, slot: usize, text: &str, team_only: bool) -> Chat {
        Chat::Pass
    }
    /// A console command from a player that the game did not handle.
    /// Return true if the plugin handled it.
    fn command(&mut self, api: &mut Api, slot: usize, args: &[String]) -> bool {
        false
    }
    fn round_started(&mut self, api: &mut Api) {}
    fn round_ended(&mut self, api: &mut Api, winner: Option<Team>) {}
    fn killed(&mut self, api: &mut Api, killer: Option<usize>, victim: usize, weapon: &str) {}
    /// Called about once per second.
    fn tick(&mut self, api: &mut Api) {}
}

/// What a plugin may see and do.
pub struct Api<'a> {
    pub(crate) server: &'a mut Server,
}

impl Api<'_> {
    pub fn players(&self) -> Vec<PlayerInfo> {
        self.server.player_infos()
    }

    pub fn player(&self, slot: usize) -> Option<PlayerInfo> {
        self.players().into_iter().find(|p| p.slot == slot)
    }

    pub fn say_all(&mut self, text: &str) {
        self.server.chat_to(None, text);
    }

    pub fn say_to(&mut self, slot: usize, text: &str) {
        self.server.chat_to(Some(slot), text);
    }

    pub fn center_all(&mut self, text: &str) {
        self.server.center_print(None, text);
    }

    pub fn center_to(&mut self, slot: usize, text: &str) {
        self.server.center_print(Some(slot), text);
    }

    pub fn kick(&mut self, slot: usize, reason: &str) {
        self.server.kick(slot, reason);
    }

    pub fn change_map(&mut self, name: &str) -> Result<(), String> {
        self.server.change_map(name)
    }

    pub fn server_name(&self) -> String {
        self.server.config().server.name.clone()
    }

    pub fn current_map(&self) -> String {
        self.server.map_name().to_string()
    }

    pub fn next_map(&self) -> String {
        self.server.next_map()
    }

    pub fn map_cycle(&self) -> Vec<String> {
        self.server.config().maps.cycle.clone()
    }

    pub fn map_exists(&self, name: &str) -> bool {
        self.server.map_exists(name)
    }

    /// `None` when the map has no time limit.
    pub fn time_left(&self) -> Option<Duration> {
        self.server.time_left()
    }

    /// A private userinfo value (keys starting with `_`, e.g. `setinfo _pw secret`).
    pub fn private_info(&self, slot: usize, key: &str) -> Option<String> {
        self.server.userinfo_value(slot, key)
    }

    /// Runs a server console command, as an admin would.
    pub fn console(&mut self, line: &str) -> String {
        self.server.execute(line)
    }

    pub fn restart_round(&mut self) {
        self.server.restart_round();
    }
}

/// Reads a plugin's table into its settings type; missing keys take defaults.
pub fn settings<T: DeserializeOwned + Default>(table: &toml::Table) -> Result<T, String> {
    let mut table = table.clone();
    table.remove("enabled");
    toml::Value::Table(table)
        .try_into()
        .map_err(|e: toml::de::Error| e.message().to_string())
}

/// Builds the plugins named in `[plugins]`.
pub fn load(config: &toml::Table) -> (Vec<Box<dyn Plugin>>, Vec<String>) {
    let mut plugins: Vec<Box<dyn Plugin>> = Vec::new();
    let mut errors = Vec::new();
    for (name, value) in config {
        let Some(table) = value.as_table() else {
            errors.push(format!("plugins.{name} must be a table"));
            continue;
        };
        if table.get("enabled").and_then(toml::Value::as_bool) == Some(false) {
            continue;
        }
        let built: Result<Box<dyn Plugin>, String> = if table.contains_key("amxx") {
            pawn::Pawn::load(name, table).map(|p| Box::new(p) as _)
        } else {
            match name.as_str() {
                "welcome" => welcome::Welcome::new(table).map(|p| Box::new(p) as _),
                "mapvote" => mapvote::MapVote::new(table).map(|p| Box::new(p) as _),
                "admin" => admin::Admin::new(table).map(|p| Box::new(p) as _),
                _ => Err("no such plugin".into()),
            }
        };
        match built {
            Ok(p) => plugins.push(p),
            Err(e) => errors.push(format!("plugins.{name}: {e}")),
        }
    }
    (plugins, errors)
}

/// Fills `{name}`-style placeholders.
pub fn fill(template: &str, vars: &[(&str, &str)]) -> String {
    vars.iter().fold(template.to_string(), |s, (k, v)| {
        s.replace(&format!("{{{k}}}"), v)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_enabled_plugins_only() {
        let cfg: toml::Table = toml::from_str(
            r#"
            [welcome]
            message = "hi {name}"
            [mapvote]
            enabled = false
            [nope]
            "#,
        )
        .unwrap();
        let (plugins, errors) = load(&cfg);
        assert_eq!(
            plugins.iter().map(|p| p.name()).collect::<Vec<_>>(),
            ["welcome"]
        );
        assert_eq!(errors, ["plugins.nope: no such plugin"]);
    }

    #[test]
    fn placeholders() {
        assert_eq!(fill("hi {name}, {x}", &[("name", "Bob")]), "hi Bob, {x}");
    }
}
