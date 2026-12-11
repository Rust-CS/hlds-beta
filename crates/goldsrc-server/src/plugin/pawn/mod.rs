mod image;
mod vm;

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::PathBuf;

use serde::Deserialize;

use self::image::{Image, MAX_IMAGE};
use self::vm::Vm;
use super::{Api, Chat, Plugin};
use crate::server::log;

type Cell = i32;
type VmResult<T> = Result<T, String>;

const NATIVES: &[&str] = &[
    "register_plugin",
    "register_clcmd",
    "server_print",
    "client_print",
    "is_user_connected",
    "is_user_alive",
    "is_user_bot",
    "get_user_frags",
    "get_user_deaths",
    "get_user_team",
    "get_user_userid",
    "get_user_name",
    "get_mapname",
];

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Settings {
    amxx: PathBuf,
}

pub(super) struct Pawn {
    name: String,
    vm: Vm,
    commands: BTreeMap<String, String>,
    failed: bool,
}

impl Pawn {
    pub fn load(name: &str, table: &toml::Table) -> VmResult<Self> {
        let settings: Settings = super::settings(table)?;
        if settings.amxx.extension().and_then(|ext| ext.to_str()) != Some("amxx") {
            return Err("expected the path of an .amxx file".into());
        }
        let mut bytes = Vec::new();
        File::open(&settings.amxx)
            .and_then(|file| file.take(MAX_IMAGE as u64 + 1).read_to_end(&mut bytes))
            .map_err(|e| format!("{}: {e}", settings.amxx.display()))?;
        if bytes.len() > MAX_IMAGE {
            return Err("AMXX file exceeds the size limit".into());
        }
        let image =
            Image::parse(&bytes).map_err(|e| format!("{}: {e}", settings.amxx.display()))?;
        let missing: Vec<_> = image
            .natives
            .iter()
            .filter(|name| !NATIVES.contains(&name.as_str()))
            .map(String::as_str)
            .collect();
        if !missing.is_empty() {
            return Err(format!("unsupported AMXX natives: {}", missing.join(", ")));
        }
        Ok(Self {
            name: name.to_owned(),
            vm: Vm::new(image),
            commands: BTreeMap::new(),
            failed: false,
        })
    }

    fn forward(&mut self, api: &mut Api, name: &str, args: &[Cell]) -> Option<Cell> {
        if self.failed {
            return None;
        }
        let commands = &mut self.commands;
        let mut budget = 64;
        match self.vm.call(name, args, |vm, index, args| {
            if budget == 0 {
                return Err("Pawn native call limit exceeded".into());
            }
            budget -= 1;
            native(api, commands, vm, index, args)
        }) {
            Ok(result) => result,
            Err(error) => {
                self.failed = true;
                log(format_args!(
                    "Pawn plugin {} disabled in {name}: {error}",
                    self.name
                ));
                None
            }
        }
    }

    fn registered_command(&mut self, api: &mut Api, slot: usize, command: &str) -> bool {
        let Some(callback) = self.commands.get(&command.to_ascii_lowercase()).cloned() else {
            return false;
        };
        matches!(
            self.forward(api, &callback, &[(slot + 1) as Cell, 0, 0]),
            Some(1 | 2)
        )
    }
}

impl Plugin for Pawn {
    fn name(&self) -> &str {
        &self.name
    }

    fn initialized(&mut self, api: &mut Api) {
        self.forward(api, "plugin_init", &[]);
    }

    fn player_joined(&mut self, api: &mut Api, slot: usize) {
        self.forward(api, "client_putinserver", &[(slot + 1) as Cell]);
    }

    fn player_left(&mut self, api: &mut Api, slot: usize, _name: &str) {
        self.forward(api, "client_disconnect", &[(slot + 1) as Cell]);
    }

    fn chat(&mut self, api: &mut Api, slot: usize, text: &str, team_only: bool) -> Chat {
        let verb = if team_only { "say_team" } else { "say" };
        if self.registered_command(api, slot, &format!("{verb} {text}"))
            || self.registered_command(api, slot, verb)
        {
            Chat::Block
        } else {
            Chat::Pass
        }
    }

    fn command(&mut self, api: &mut Api, slot: usize, args: &[String]) -> bool {
        self.registered_command(api, slot, &args.join(" "))
            || args.len() > 1 && self.registered_command(api, slot, &args[0])
    }
}

fn native(
    api: &mut Api,
    commands: &mut BTreeMap<String, String>,
    vm: &mut Vm,
    index: usize,
    args: &[Cell],
) -> VmResult<Cell> {
    let name = vm
        .image
        .natives
        .get(index)
        .ok_or("invalid Pawn native index")?;
    let arg = |index: usize| {
        args.get(index)
            .copied()
            .ok_or_else(|| format!("{name}: missing argument"))
    };
    match name.as_str() {
        "register_plugin" => {
            for index in 0..3 {
                vm.string(arg(index)?)?;
            }
            Ok(0)
        }
        "register_clcmd" => {
            let command = vm.string(arg(0)?)?.to_ascii_lowercase();
            let callback = vm.string(arg(1)?)?;
            if args.get(2).is_some_and(|&flags| flags != -1 && flags != 0) {
                return Err("register_clcmd access flags are unsupported".into());
            }
            if command.is_empty()
                || commands.len() >= 128
                || !vm.image.publics.contains_key(&callback)
            {
                return Err(format!(
                    "cannot register client command {command:?} for {callback:?}"
                ));
            }
            commands.insert(command, callback);
            Ok(commands.len() as Cell)
        }
        "server_print" => {
            let line = format_text(vm, arg(0)?, &args[1..])?;
            log(format_args!("{line}"));
            Ok(line.len() as Cell)
        }
        "client_print" => {
            let (id, destination) = (arg(0)?, arg(1)?);
            let line = format_text(vm, arg(2)?, &args[3..])?;
            let mut end = line.len().min(250);
            while !line.is_char_boundary(end) {
                end -= 1;
            }
            let line = &line[..end];
            match (destination, id) {
                (3, 0) => api.say_all(&line),
                (4, 0) => api.center_all(&line),
                (3, 1..=255) => api.say_to((id - 1) as usize, &line),
                (4, 1..=255) => api.center_to((id - 1) as usize, &line),
                _ => return Err("client_print supports print_chat and print_center".into()),
            }
            Ok(line.len() as Cell)
        }
        "get_mapname" => vm.write_string(arg(0)?, arg(1)?, &api.current_map()),
        "get_user_name" => {
            let id = arg(0)?;
            let name = if id == 0 {
                api.server_name()
            } else if (1..=255).contains(&id) {
                api.player((id - 1) as usize)
                    .map(|player| player.name)
                    .unwrap_or_default()
            } else {
                String::new()
            };
            vm.write_string(arg(1)?, arg(2)?, &name)
        }
        "is_user_connected" | "is_user_alive" | "is_user_bot" | "get_user_frags" | "get_user_deaths"
        | "get_user_team" | "get_user_userid" => {
            let id = arg(0)?;
            if name == "get_user_team" && args.get(2).is_some_and(|&length| length > 0) {
                return Err("get_user_team only supports the numeric result".into());
            }
            let Some(player) = (1..=255)
                .contains(&id)
                .then(|| api.player((id - 1) as usize))
                .flatten()
            else {
                return Ok(0);
            };
            match name.as_str() {
                "is_user_connected" => Ok(1),
                "is_user_alive" => Ok(Cell::from(player.alive)),
                "is_user_bot" => Ok(Cell::from(player.bot)),
                "get_user_frags" => Ok(player.frags),
                "get_user_deaths" => Ok(player.deaths),
                "get_user_team" => Ok(player.team.score_id().into()),
                "get_user_userid" => Ok(player.user_id),
                _ => unreachable!(),
            }
        }
        _ => Err(format!("unsupported Pawn native {name}")),
    }
}

fn format_text(vm: &Vm, address: Cell, arguments: &[Cell]) -> VmResult<String> {
    let format = vm.string(address)?;
    let mut result = String::new();
    let mut chars = format.chars();
    let mut arguments = arguments.iter().copied();
    while let Some(ch) = chars.next() {
        if ch != '%' {
            result.push(ch);
        } else {
            let conversion = chars.next().ok_or("unterminated Pawn format specifier")?;
            if conversion == '%' {
                result.push('%');
                continue;
            }
            let arg = arguments.next().ok_or("missing Pawn format argument")?;
            match conversion {
                's' => result.push_str(&vm.string(arg)?),
                'd' | 'i' => result.push_str(&vm.read(arg)?.to_string()),
                'c' => result.push(char::from(vm.read(arg)? as u8)),
                _ => return Err(format!("unsupported Pawn format specifier %{conversion}")),
            }
        }
        if result.len() > 1024 {
            return Err("formatted Pawn message is too long".into());
        }
    }
    Ok(result)
}
