use std::collections::BTreeMap;

use serde::Deserialize;

use super::{Api, Chat, Plugin, settings};

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Settings {
    /// Player name → password. The player proves it with `setinfo _pw <password>`.
    admins: BTreeMap<String, String>,
    /// Private userinfo key holding the password.
    password_key: Option<String>,
}

pub struct Admin {
    s: Settings,
}

const HELP: &str = "!kick <player> [reason], !map <name>, !restart, !say <text>, \
                    or `admin <console command>` in the console";

impl Admin {
    pub fn new(table: &toml::Table) -> Result<Self, String> {
        Ok(Self {
            s: settings(table)?,
        })
    }

    fn is_admin(&self, api: &Api, slot: usize) -> bool {
        let Some(p) = api.player(slot) else {
            return false;
        };
        let key = self.s.password_key.as_deref().unwrap_or("_pw");
        let given = api.private_info(slot, key);
        self.s
            .admins
            .get(&p.name)
            .is_some_and(|pw| !pw.is_empty() && given.as_deref() == Some(pw.as_str()))
    }

    fn run(&mut self, api: &mut Api, slot: usize, line: &str) {
        let name = api.player(slot).map(|p| p.name).unwrap_or_default();
        let out = api.console(line);
        crate::server::log(format_args!("admin {name}: {line}"));
        for l in out.lines().take(12) {
            api.say_to(slot, l);
        }
    }
}

impl Plugin for Admin {
    fn name(&self) -> &str {
        "admin"
    }

    fn chat(&mut self, api: &mut Api, slot: usize, text: &str, _team_only: bool) -> Chat {
        let Some(cmd) = text.trim().strip_prefix('!') else {
            return Chat::Pass;
        };
        if !self.is_admin(api, slot) {
            return Chat::Pass;
        }
        let (verb, rest) = cmd.split_once(' ').unwrap_or((cmd, ""));
        let rest = rest.trim();
        match verb {
            "kick" if !rest.is_empty() => self.run(api, slot, &format!("kick {rest}")),
            "map" if !rest.is_empty() => self.run(api, slot, &format!("map {rest}")),
            "restart" => {
                api.restart_round();
                api.say_all("Round restarted by an admin.");
            }
            "say" if !rest.is_empty() => api.center_all(rest),
            "help" => api.say_to(slot, HELP),
            _ => return Chat::Pass,
        }
        Chat::Block
    }

    fn command(&mut self, api: &mut Api, slot: usize, args: &[String]) -> bool {
        if args.first().map(String::as_str) != Some("admin") {
            return false;
        }
        if !self.is_admin(api, slot) {
            api.say_to(slot, "You are not an admin.");
        } else if args.len() < 2 {
            api.say_to(slot, HELP);
        } else {
            self.run(api, slot, &args[1..].join(" "));
        }
        true
    }
}
