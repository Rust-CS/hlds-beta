//! Operator commands, shared by the terminal and remote console.

use std::fmt::Write;

use goldsrc_proto::text::tokenize;

use super::Server;
use crate::client::Stage;

const HELP: &str = "\
commands:
  status                   players and map
  say TEXT                 chat message from the server
  kick PLAYER [REASON]     PLAYER is a name, #userid or slot number
  map NAME                 change map now
  next                     change to the next map in maps.cycle
  maps                     list installed maps
  get KEY                  show a setting, e.g. get game.round_time
  set KEY VALUE            change a setting
  settings [SECTION]       list settings
  quit                     stop the server";

impl Server {
    /// Runs one console line and returns what it printed.
    pub fn execute(&mut self, line: &str) -> String {
        let args: Vec<String> = tokenize(line.as_bytes())
            .into_iter()
            .map(|a| String::from_utf8_lossy(&a).into_owned())
            .collect();
        let Some(cmd) = args.first() else {
            return String::new();
        };
        let rest = line.trim_start()[cmd.len()..].trim();
        match (cmd.to_ascii_lowercase().as_str(), &args[1..]) {
            ("help" | "?", _) => HELP.to_string(),
            ("status", _) => self.status(),
            ("say", _) if !rest.is_empty() => {
                self.server_say(rest);
                format!("Server: {rest}")
            }
            ("kick", [who, reason @ ..]) => {
                let reason = if reason.is_empty() {
                    "Kicked by the server".to_string()
                } else {
                    reason.join(" ")
                };
                match self.find_player(who) {
                    Some(slot) => {
                        let name = self.clients[slot].as_ref().unwrap().name.clone();
                        self.kick(slot, &reason);
                        format!("kicked {name}")
                    }
                    None => format!("no player matches {who}"),
                }
            }
            ("map", [name]) => match self.change_map(name) {
                Ok(()) => format!("changing map to {name}"),
                Err(e) => e,
            },
            ("next", []) => {
                let next = self.next_map();
                match self.change_map(&next) {
                    Ok(()) => format!("changing map to {next}"),
                    Err(e) => e,
                }
            }
            ("maps", _) => self.installed_maps().join("\n"),
            ("get", [key]) => match self.cfg.get(key) {
                Some(v) => format!("{key} = {v}"),
                None => format!("unknown setting {key}"),
            },
            ("set", [key, ..])
                if args.len() >= 3 && matches!(key.as_str(), "server.max_players" | "server.fake_clients") =>
            {
                format!("{key} must be set before starting the server.")
            }
            ("set", [key, ..]) if args.len() >= 3 => {
                let value = rest[key.len()..].trim();
                match self.cfg.set(key, value) {
                    Ok(()) => {
                        self.apply_config();
                        format!("{key} = {}", self.cfg.get(key).unwrap_or_default())
                    }
                    Err(e) => e,
                }
            }
            ("settings", section) => self.list_settings(section.first().map(String::as_str)),
            ("quit" | "exit", _) => {
                self.quit = true;
                "shutting down".into()
            }
            _ => format!("unknown command {cmd:?}, try help"),
        }
    }

    fn status(&self) -> String {
        let mut out = format!(
            "{} — map {} — {}/{} players\n",
            self.cfg.server.name,
            self.world.map_name,
            self.players().count(),
            self.cfg.server.max_players
        );
        let _ = writeln!(
            out,
            "{:>4} {:>6}  {:<24} {:<22} {:>5} {:>8}",
            "slot", "userid", "name", "address", "ping", "state"
        );
        for (slot, c) in self.clients.iter().enumerate() {
            let Some(c) = c else { continue };
            let state = match c.stage {
                Stage::Connected => "loading",
                Stage::Spawned => "spawning",
                Stage::InGame => "playing",
            };
            let _ = writeln!(
                out,
                "{slot:>4} {:>6}  {:<24} {:<22} {:>5} {state:>8}",
                c.user_id,
                c.name,
                c.addr.map_or_else(|| "BOT".into(), |addr| addr.to_string()),
                c.ping_ms()
            );
        }
        out.trim_end().to_string()
    }

    /// `#userid`, a slot number or a case-insensitive name (prefix match if unique).
    fn find_player(&self, who: &str) -> Option<usize> {
        let occupied = || {
            self.clients
                .iter()
                .enumerate()
                .filter_map(|(i, c)| Some((i, c.as_ref()?)))
        };
        if let Some(id) = who.strip_prefix('#').and_then(|s| s.parse::<i32>().ok()) {
            return occupied().find(|(_, c)| c.user_id == id).map(|(i, _)| i);
        }
        if let Ok(slot) = who.parse::<usize>()
            && self.clients.get(slot).is_some_and(Option::is_some)
        {
            return Some(slot);
        }
        let who = who.to_lowercase();
        if let Some((i, _)) = occupied().find(|(_, c)| c.name.to_lowercase() == who) {
            return Some(i);
        }
        let mut prefixed = occupied().filter(|(_, c)| c.name.to_lowercase().starts_with(&who));
        match (prefixed.next(), prefixed.next()) {
            (Some((i, _)), None) => Some(i),
            _ => None,
        }
    }

    fn installed_maps(&self) -> Vec<String> {
        let mut maps: Vec<String> = std::fs::read_dir(self.cfg.game_path().join("maps"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                name.strip_suffix(".bsp").map(str::to_string)
            })
            .collect();
        maps.sort();
        maps
    }

    pub fn next_map(&self) -> String {
        if !self.cfg.maps.next.is_empty() {
            return self.cfg.maps.next.clone();
        }
        let cycle = &self.cfg.maps.cycle;
        let current = &self.world.map_name;
        match cycle.iter().position(|m| m.eq_ignore_ascii_case(current)) {
            Some(i) => cycle[(i + 1) % cycle.len()].clone(),
            None => cycle.first().unwrap_or(current).clone(),
        }
    }

    fn list_settings(&self, section: Option<&str>) -> String {
        let Ok(toml::Value::Table(root)) = toml::Value::try_from(&self.cfg) else {
            return String::new();
        };
        let mut out = String::new();
        for (name, value) in &root {
            if section.is_some_and(|s| s != name) {
                continue;
            }
            let Some(table) = value.as_table() else {
                continue;
            };
            for (key, v) in table {
                let shown = if key.contains("password") {
                    "\"***\"".to_string()
                } else {
                    v.to_string()
                };
                let _ = writeln!(out, "{name}.{key} = {shown}");
            }
        }
        out.trim_end().to_string()
    }
}
