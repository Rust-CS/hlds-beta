use serde::Deserialize;

use super::{Api, Plugin, fill, settings};

#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Settings {
    /// Chat line for the joining player; `{name}` and `{server}` are filled in.
    message: String,
    /// Shown to everyone else.
    announce: String,
    /// Extra lines sent to the joining player after `message`.
    lines: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            message: "Welcome to {server}, {name}!".into(),
            announce: "{name} joined the game".into(),
            lines: Vec::new(),
        }
    }
}

pub struct Welcome {
    s: Settings,
}

impl Welcome {
    pub fn new(table: &toml::Table) -> Result<Self, String> {
        Ok(Self {
            s: settings(table)?,
        })
    }
}

impl Plugin for Welcome {
    fn name(&self) -> &str {
        "welcome"
    }

    fn player_joined(&mut self, api: &mut Api, slot: usize) {
        let Some(p) = api.player(slot) else { return };
        let server = api.server_name();
        let vars = [("name", p.name.as_str()), ("server", server.as_str())];
        if !self.s.message.is_empty() {
            api.say_to(slot, &fill(&self.s.message, &vars));
        }
        for line in &self.s.lines {
            api.say_to(slot, &fill(line, &vars));
        }
        if !self.s.announce.is_empty() {
            let text = fill(&self.s.announce, &vars);
            for other in api.players() {
                if other.slot != slot {
                    api.say_to(other.slot, &text);
                }
            }
        }
    }

    fn player_left(&mut self, api: &mut Api, _slot: usize, name: &str) {
        api.say_all(&format!("{name} left the game"));
    }
}
