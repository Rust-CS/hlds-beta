use std::io;
use std::net::{SocketAddr, UdpSocket};

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use goldsrc_proto::messages::{self, ClientCommand};
use goldsrc_proto::oob::{self, AuthScheme, Request, ServerInfo};

use crate::challenge::Challenges;
use crate::client::{Client, Stage, State};
use crate::config::Config;
use crate::connect::{self, Admitted, Refusal};
use crate::game::Team;
use crate::plugin::{self, Api, Chat, Plugin};
use crate::signon::{self, PlayerState, PlayerView, Session};
use crate::usercmd;
use crate::world::World;
use goldsrc_physics::movement::IN_SCORE;
use goldsrc_physics::{PhysEnt, SOLID_SLIDEBOX, run_command};

mod armoury;
mod arms;
mod bomb;
mod bots;
mod buy;
mod combat;
mod console;
mod grenades;
mod hostages;
mod items;
pub use armoury::ARMOUR_MODELS;
pub use hostages::{MODELS as HOSTAGE_MODELS, SOUNDS as HOSTAGE_SOUNDS};
mod mapents;
mod rules;
pub mod trace;

const SVC_PINGS: u8 = 17;
const SVC_SETANGLE: u8 = 10;
const APP_ID_CSTRIKE: u16 = 10;
const VERSION: &str = "1.1.2.7/Stdio";
const BUILD: i32 = 8684;
const MAX_DATAGRAM: usize = 4096;
const TICK: Duration = Duration::from_millis(10);

#[cfg(test)]
fn test_map_server(map: &str) -> Option<Server> {
    use std::path::PathBuf;

    let base = std::env::var_os("GOLDRUST_TEST_GAME")
        .map(PathBuf::from)
        .or_else(|| {
            let home = PathBuf::from(std::env::var_os("HOME")?);
            Some(home.join(".steam/steam/steamapps/common/Half-Life"))
        })?;
    if !base.join(format!("cstrike/maps/{map}.bsp")).is_file() {
        return None;
    }
    let mut cfg = Config::default();
    cfg.server.address = "127.0.0.1:0".parse().unwrap();
    cfg.server.base_dir = base;
    cfg.maps.start = map.into();
    Some(Server::bind(cfg).unwrap())
}

pub struct Server {
    socket: UdpSocket,
    cfg: Config,
    challenges: Challenges,
    clients: Vec<Option<Client>>,
    next_user_id: i32,
    world: World,
    started: Instant,
    last_frame: Instant,
    console: Option<Receiver<String>>,
    quit: bool,
    plugins: Vec<Box<dyn Plugin>>,
    rounds: rules::Rounds,
    items: Vec<Option<items::Item>>,
    grenades: Vec<Option<grenades::Grenade>>,
    bomb: bomb::BombState,
    map: mapents::MapState,
    hostages: hostages::Hostages,
    armoury: Vec<armoury::Armoury>,
    rng: u32,
    history: std::collections::VecDeque<(Instant, Vec<Option<trace::Pose>>)>,
    hit_models: std::collections::HashMap<&'static str, crate::hitbox::HitModel>,
    map_started: Instant,
    last_plugin_tick: Instant,
}

impl Server {
    pub fn bind(cfg: Config) -> io::Result<Self> {
        cfg.validate()
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        let protocol = goldsrc_proto::protocol_for_slots(cfg.server.max_players);
        let world = World::load_for_protocol(&cfg.game_path(), &cfg.maps.start, protocol)
            .map_err(io::Error::other)?;
        let socket = UdpSocket::bind(cfg.server.address)?;
        let clients = (0..cfg.server.max_players).map(|_| None).collect();
        let hit_models: std::collections::HashMap<_, _> = crate::game::T_MODELS
            .iter()
            .chain(&crate::game::CT_MODELS)
            .map(|&m| (m, crate::hitbox::HitModel::load(&cfg.game_path(), m)))
            .filter(|(_, h)| !h.is_empty())
            .collect();
        log(format_args!(
            "loaded {} ({} brush models, {} spawn points, CRC {})",
            world.map_path(),
            world.submodels,
            world.spawns.len(),
            world.map_crc as i32
        ));
        Ok(Self {
            socket,
            cfg,
            challenges: Challenges::new(),
            clients,
            next_user_id: 1,
            world,
            started: Instant::now(),
            last_frame: Instant::now(),
            console: None,
            quit: false,
            plugins: Vec::new(),
            rounds: rules::Rounds::default(),
            items: Vec::new(),
            grenades: Vec::new(),
            bomb: Default::default(),
            map: Default::default(),
            hostages: Default::default(),
            armoury: Vec::new(),
            rng: 0x9e37_79b9,
            history: Default::default(),
            hit_models,
            map_started: Instant::now(),
            last_plugin_tick: Instant::now(),
        }
        .with_config_applied())
    }

    fn with_config_applied(mut self) -> Self {
        self.apply_config();
        self.map_start();
        self.hostages_map_start();
        self.armoury_map_start();
        let (plugins, errors) = plugin::load(&self.cfg.plugins);
        for e in errors {
            log(format_args!("plugin error: {e}"));
        }
        if !plugins.is_empty() {
            let names: Vec<_> = plugins.iter().map(|p| p.name()).collect();
            log(format_args!("plugins: {}", names.join(", ")));
        }
        self.plugins = plugins;
        self.plugins_each(|plugin, api| {
            plugin.initialized(api);
            false
        });
        self.add_fake_clients();
        if self.hit_models.is_empty() {
            log(format_args!(
                "player models not found, hits use height bands"
            ));
        }
        self
    }

    pub fn config(&self) -> &Config {
        &self.cfg
    }

    pub fn map_name(&self) -> &str {
        &self.world.map_name
    }

    pub fn map_exists(&self, name: &str) -> bool {
        !name.contains(['/', '\\', '.'])
            && self
                .cfg
                .game_path()
                .join("maps")
                .join(format!("{name}.bsp"))
                .is_file()
    }

    pub fn time_left(&self) -> Option<Duration> {
        let limit = self.cfg.game.time_limit;
        (limit > 0.0).then(|| {
            Duration::from_secs_f32(limit * 60.0).saturating_sub(self.map_started.elapsed())
        })
    }

    pub fn userinfo_value(&self, slot: usize, key: &str) -> Option<String> {
        let c = self.clients.get(slot)?.as_ref()?;
        let v = goldsrc_proto::info::get(&c.userinfo, key.as_bytes())?;
        Some(String::from_utf8_lossy(v).into_owned())
    }

    pub fn player_infos(&self) -> Vec<plugin::PlayerInfo> {
        self.clients
            .iter()
            .enumerate()
            .filter_map(|(slot, c)| {
                let c = c.as_ref()?;
                Some(plugin::PlayerInfo {
                    slot,
                    user_id: c.user_id,
                    name: c.name.clone(),
                    team: c.game.team,
                    alive: c.game.alive,
                    frags: c.game.frags,
                    deaths: c.game.deaths,
                    ping_ms: c.ping_ms(),
                    bot: c.is_bot(),
                })
            })
            .collect()
    }

    /// `svc_pings` for the scoreboard: every spawned player's ping and loss.
    fn pings_message(&self) -> Vec<u8> {
        let mut bits = goldsrc_delta::BitWriter::new();
        let slot_bits = goldsrc_proto::ping_slot_bits(
            goldsrc_proto::protocol_for_slots(self.cfg.server.max_players),
        );
        for (slot, c) in self.clients.iter().enumerate() {
            let Some(c) = c.as_ref().filter(|c| c.stage != Stage::Connected) else {
                continue;
            };
            bits.write_bit(true);
            bits.write_bits(slot as u32, slot_bits);
            bits.write_bits(c.ping_ms().min(4095), 12);
            bits.write_bits(0, 7);
        }
        bits.write_bit(false);
        [&[SVC_PINGS][..], &bits.finish()].concat()
    }

    /// Queues a reliable message for one spawned client.
    fn send_to(&mut self, slot: usize, data: &[u8]) {
        if let Some(c) = self.clients.get_mut(slot).and_then(Option::as_mut)
            && c.stage != Stage::Connected
            && !c.is_bot()
        {
            c.netchan.queue_reliable(data);
        }
    }

    /// A server chat line to one player or everyone.
    pub fn chat_to(&mut self, slot: Option<usize>, text: &str) {
        let msg = crate::usermsg::say_text(0, &format!("\x01{text}\n"));
        match slot {
            Some(s) => self.send_to(s, &msg),
            None => self.broadcast(&msg, None),
        }
    }

    pub fn center_print(&mut self, slot: Option<usize>, text: &str) {
        let msg = crate::usermsg::text_msg(crate::usermsg::Print::Center, text, &[]);
        match slot {
            Some(s) => self.send_to(s, &msg),
            None => self.broadcast(&msg, None),
        }
    }

    /// Runs `f` for every plugin with access to the server.
    fn plugins_each(&mut self, mut f: impl FnMut(&mut dyn Plugin, &mut Api) -> bool) -> bool {
        let mut plugins = std::mem::take(&mut self.plugins);
        let mut stopped = false;
        {
            let mut api = Api { server: self };
            for p in &mut plugins {
                if f(p.as_mut(), &mut api) {
                    stopped = true;
                    break;
                }
            }
        }
        self.plugins = plugins;
        stopped
    }

    /// A player's chat line: plugins may swallow it, otherwise it goes to
    /// everyone (or the sender's team).
    fn player_chat(&mut self, slot: usize, text: &str, team_only: bool) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        let blocked = self.plugins_each(|p, api| p.chat(api, slot, text, team_only) == Chat::Block);
        if blocked {
            return;
        }
        let Some(c) = self.clients[slot].as_mut() else {
            return;
        };
        let now = Instant::now();
        if c.last_chat
            .is_some_and(|t| now.duration_since(t) < Duration::from_millis(660))
        {
            return;
        }
        c.last_chat = Some(now);
        let (name, team, alive) = (c.name.clone(), c.game.team, c.game.alive);
        let format = match (team_only, team, alive) {
            (false, _, true) => "#Cstrike_Chat_All",
            (false, Team::Spectator, false) => "#Cstrike_Chat_AllSpec",
            (false, _, false) => "#Cstrike_Chat_AllDead",
            (true, Team::CounterTerrorist, true) => "#Cstrike_Chat_CT",
            (true, Team::CounterTerrorist, false) => "#Cstrike_Chat_CT_Dead",
            (true, Team::Terrorist, true) => "#Cstrike_Chat_T",
            (true, Team::Terrorist, false) => "#Cstrike_Chat_T_Dead",
            (true, _, _) => "#Cstrike_Chat_Spec",
        };
        let scope = if team_only { "(team) " } else { "" };
        let dead = if alive { "" } else { "*DEAD* " };
        log(format_args!("{dead}{scope}{name}: {text}"));
        let text: String = text.chars().take(120).collect();
        let msg = crate::usermsg::chat(slot, format, &text);
        for other in 0..self.clients.len() {
            let Some(o) = self.clients[other].as_ref() else {
                continue;
            };
            let same_team = o.game.team == team;
            let hears_dead = alive == o.game.alive || self.cfg.game.all_talk || other == slot;
            if (!team_only || same_team) && hears_dead {
                self.send_to(other, &msg);
            }
        }
    }

    /// Changes a player's name now, or at the next spawn while dead in a round.
    pub(super) fn rename(&mut self, slot: usize, wanted: &str) {
        let new: String = wanted
            .chars()
            .filter(|c| !c.is_control() && !matches!(c, '"' | '\\' | ';' | '%'))
            .take(31)
            .collect();
        let new = new.trim().to_string();
        let Some(c) = self.clients[slot].as_mut() else {
            return;
        };
        if new.is_empty() || new == c.name {
            return;
        }
        if !c.game.alive && c.game.team.is_playing() && c.stage == Stage::InGame {
            c.pending_name = Some(new);
            let msg = crate::usermsg::text_msg(
                crate::usermsg::Print::Talk,
                "#Name_change_at_respawn",
                &[],
            );
            self.send_to(slot, &msg);
            return;
        }
        let old = std::mem::replace(&mut c.name, new.clone());
        let userinfo = goldsrc_proto::info::set(&c.userinfo, b"name", new.as_bytes());
        c.set_userinfo(userinfo);
        log(format_args!("{old} is now known as {new}"));
        let mut msg = self.userinfo_message(slot);
        if c_in_game(&self.clients[slot]) {
            msg.extend(
                crate::usermsg::UserMsg::new("SayText")
                    .byte(slot as u8 + 1)
                    .string("#Cstrike_Name_Change")
                    .string(old)
                    .string(&new)
                    .finish(),
            );
        }
        self.broadcast(&msg, None);
    }

    /// Lines from the terminal, executed between frames.
    pub fn attach_console(&mut self, lines: Receiver<String>) {
        self.console = Some(lines);
    }

    /// Pushes settings that live outside `cfg` (movement variables) into effect.
    fn apply_config(&mut self) {
        let p = &self.cfg.physics;
        let v = &mut self.world.move_vars;
        let before = *v;
        v.gravity = p.gravity;
        v.maxspeed = p.max_speed;
        v.accelerate = p.accelerate;
        v.airaccelerate = p.air_accelerate;
        v.friction = p.friction;
        v.stopspeed = p.stop_speed;
        v.footsteps = self.cfg.game.footsteps;
        v.multiplayer = self.cfg.server.max_players > 1;
        if *v != before {
            let mut m = goldsrc_proto::bytes::ByteWriter::new();
            signon::write_movevars(&mut m, &self.world.move_vars, &self.world.sky_name);
            let msg = m.finish();
            self.broadcast(&msg, None);
        }
    }

    pub fn server_say(&mut self, text: &str) {
        let msg = crate::usermsg::say_text(0, &format!("\x01Server: {text}\n"));
        self.broadcast(&msg, None);
    }

    /// Tells the client why and forgets it at once.
    pub fn kick(&mut self, slot: usize, reason: &str) {
        let Some(c) = self.clients[slot].as_mut() else {
            return;
        };
        log(format_args!("{}: kicked ({reason})", c.name));
        if let Some(addr) = c.addr {
            let mut m = messages::ServerMessage::new();
            m.disconnect(reason);
            c.netchan.queue_reliable(&m.finish());
            let packet = c.netchan.transmit(&[]);
            self.send(&packet, addr);
        }
        self.remove_client(slot);
    }

    /// Loads `name` and sends every client through sign-on again.
    pub fn change_map(&mut self, name: &str) -> Result<(), String> {
        let protocol = goldsrc_proto::protocol_for_slots(self.cfg.server.max_players);
        let mut world = World::load_for_protocol(&self.cfg.game_path(), name, protocol)
            .map_err(|e| e.to_string())?;
        self.clear_items();
        self.clear_grenades();
        world.spawn_count = self.world.spawn_count + 1;
        world.move_vars = self.world.move_vars;
        log(format_args!("changing map to {name}"));
        self.world = world;
        self.map_start();
        self.hostages_map_start();
        self.armoury_map_start();
        self.cfg.maps.next.clear();
        self.map_started = Instant::now();
        let mut m = messages::ServerMessage::new();
        m.stufftext("reconnect\n");
        let reconnect = m.finish();
        for c in self.clients.iter_mut().flatten() {
            if c.is_bot() {
                c.game.alive = false;
                c.weapons.clear();
                continue;
            }
            c.stage = Stage::Connected;
            c.forget_frames();
            c.delta_sequence = None;
            c.last_move_sequence = None;
            c.last_command = None;
            c.netchan.queue_reliable(&reconnect);
        }
        self.spawn_fake_clients();
        Ok(())
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.socket.local_addr()
    }

    pub fn run(&mut self, stop: Arc<AtomicBool>) -> io::Result<()> {
        log(format_args!(
            "listening on {} ({}, map {})",
            self.local_addr()?,
            self.cfg.server.name,
            self.world.map_name
        ));
        let mut buf = [0u8; MAX_DATAGRAM];
        let mut next_tick = Instant::now();
        while !stop.load(Ordering::Relaxed) {
            let wait = next_tick.saturating_duration_since(Instant::now());
            self.socket
                .set_read_timeout(Some(wait.max(Duration::from_millis(1))))?;
            if let Some(lines) = &self.console {
                let lines: Vec<String> = lines.try_iter().collect();
                for line in lines {
                    let out = self.execute(&line);
                    if !out.is_empty() {
                        println!("{out}");
                    }
                }
            }
            if self.quit {
                for slot in 0..self.clients.len() {
                    self.kick(slot, "Server shutting down");
                }
                break;
            }
            match self.socket.recv_from(&mut buf) {
                Ok((len, from)) => {
                    if let Some(reply) = self.handle(&buf[..len], from, Instant::now()) {
                        self.send(&reply, from);
                    }
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) => {}
                // Linux reports ICMP port-unreachable from earlier sends this way.
                Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => {}
                Err(e) => return Err(e),
            }
            let now = Instant::now();
            if now >= next_tick {
                for (to, packet) in self.frame(now) {
                    self.send(&packet, to);
                }
                next_tick = (next_tick + TICK).max(now);
            }
        }
        Ok(())
    }

    pub fn frame(&mut self, now: Instant) -> Vec<(SocketAddr, Vec<u8>)> {
        self.drop_timed_out(now);
        if now.duration_since(self.last_plugin_tick) >= Duration::from_secs(1) {
            self.last_plugin_tick = now;
            self.plugins_each(|p, api| {
                p.tick(api);
                false
            });
            if self.time_left().is_some_and(|t| t.is_zero()) {
                let next = self.next_map();
                if let Err(e) = self.change_map(&next) {
                    log(format_args!(
                        "time limit reached but {next} failed to load: {e}"
                    ));
                    self.map_started = Instant::now();
                }
            }
        }
        self.rules_tick(now);
        self.respawn_fake_clients(now);
        let time = self.time(now);
        let dt = now.duration_since(self.last_frame).as_secs_f32();
        self.last_frame = now;
        for c in self.clients.iter_mut().flatten() {
            if c.stage == Stage::InGame {
                let ext = c
                    .weapons
                    .active
                    .and_then(crate::weapons::table::weapon)
                    .map_or("knife", |w| w.ext);
                c.anim.advance(&self.world.player_anims, &c.player, ext, dt);
            }
        }
        for slot in 0..self.clients.len() {
            self.sync_weapon_hud(slot);
        }
        self.map_tick(dt);
        self.hostages_tick(dt);
        self.items_tick(dt);
        self.armoury_tick();
        self.grenades_tick(dt);
        self.record_history();
        let players = self.player_views();
        let mut items = self.item_views();
        items.extend(self.grenade_views());
        items.extend(self.bomb_view());
        items.extend(self.hostage_views());
        items.extend(self.armoury_views());
        let pings = self.pings_message();
        let mut out = Vec::new();
        for slot in 0..self.clients.len() {
            let Some(c) = self.clients[slot].as_mut() else {
                continue;
            };
            let Some(addr) = c.addr else { continue };
            if !c.wants_send(now) {
                continue;
            }
            let datagram = if c.stage == Stage::InGame {
                let events = std::mem::take(&mut c.events);
                let arms = signon::Arms {
                    inv: &c.weapons,
                    alive: c.game.alive,
                    can_shoot: c.game.alive && !self.rounds.frozen() && !c.game.defusing,
                    frozen: self.rounds.frozen(),
                    in_bomb_zone: c.game.in_bomb_zone,
                    predicted: crate::client::WeaponHud::predicted(&c.userinfo),
                };
                let (datagram, sent) = Session {
                    world: &self.world,
                    players: &players,
                    slot,
                    max_clients: self.cfg.server.max_players as usize,
                    user_id: c.user_id,
                    userinfo: &c.userinfo,
                    hostname: &self.cfg.server.name,
                    time,
                    arms: Some(arms),
                    items: &items,
                }
                .frame(&c.player, c.delta_frame(), &events);
                c.remember_frame(sent);
                let mut datagram = datagram;
                datagram.append(&mut c.unreliable);
                if std::mem::take(&mut c.pending_setangle) {
                    let a = c.player.v_angle;
                    let mut m = goldsrc_proto::bytes::ByteWriter::new();
                    m.u8(SVC_SETANGLE)
                        .u16(signon::hires_angle(a[0]))
                        .u16(signon::hires_angle(a[1]))
                        .u16(0);
                    datagram.splice(0..0, m.finish());
                }
                if c.last_command
                    .is_some_and(|cmd| cmd.buttons & IN_SCORE != 0)
                {
                    datagram.extend_from_slice(&pings);
                }
                datagram
            } else {
                Vec::new()
            };
            out.push((addr, c.transmit(&datagram, now)));
        }
        out
    }

    fn time(&self, now: Instant) -> f32 {
        1.0 + now.duration_since(self.started).as_secs_f32()
    }

    fn session(&self, slot: usize, now: Instant) -> Session<'_> {
        let c = self.clients[slot].as_ref().expect("slot is occupied");
        Session {
            world: &self.world,
            players: &[],
            slot,
            max_clients: self.cfg.server.max_players as usize,
            user_id: c.user_id,
            userinfo: &c.userinfo,
            hostname: &self.cfg.server.name,
            time: self.time(now),
            arms: None,
            items: &[],
        }
    }

    fn player_views(&self) -> Vec<PlayerView> {
        self.clients
            .iter()
            .enumerate()
            .filter_map(|(slot, c)| {
                let c = c.as_ref().filter(|c| c.stage == Stage::InGame)?;
                Some(PlayerView {
                    slot,
                    state: c.player.clone(),
                    anim: c.anim,
                    visible: c.game.alive,
                    weaponmodel: self.weapon_model(slot),
                })
            })
            .collect()
    }

    fn userinfo_message(&self, slot: usize) -> Vec<u8> {
        let mut m = goldsrc_proto::bytes::ByteWriter::new();
        match &self.clients[slot] {
            Some(c) => signon::write_userinfo(&mut m, slot, c.user_id, &c.userinfo),
            None => signon::write_userinfo(&mut m, slot, 0, b""),
        }
        m.finish()
    }

    /// Queues a reliable message for every spawned client except `except`.
    fn broadcast(&mut self, data: &[u8], except: Option<usize>) {
        for (slot, c) in self.clients.iter_mut().enumerate() {
            if let Some(c) = c
                && c.stage != Stage::Connected
                && !c.is_bot()
                && Some(slot) != except
            {
                c.netchan.queue_reliable(data);
            }
        }
    }

    fn remove_client(&mut self, slot: usize) {
        let Some(gone) = self.clients[slot].take() else {
            return;
        };
        if gone.stage == Stage::InGame {
            let name = gone.name.clone();
            self.clients[slot] = Some(gone);
            self.plugins_each(|p, api| {
                p.player_left(api, slot, &name);
                false
            });
            self.clients[slot] = None;
            self.player_gone();
            let mut msg = crate::usermsg::score_info(slot, 0, 0, crate::game::Team::Unassigned);
            msg.extend(crate::usermsg::team_info(
                slot,
                crate::game::Team::Unassigned,
            ));
            self.broadcast(&msg, None);
        }
        let cleared = self.userinfo_message(slot);
        self.broadcast(&cleared, None);
    }

    fn send(&self, data: &[u8], to: SocketAddr) {
        if let Err(e) = self.socket.send_to(data, to) {
            log(format_args!("send to {to} failed: {e}"));
        }
    }

    pub fn handle(&mut self, packet: &[u8], from: SocketAddr, now: Instant) -> Option<Vec<u8>> {
        match oob::parse(packet) {
            Some(request) => self.connectionless(request, from),
            None => self.session_packet(packet, from, now),
        }
    }

    fn connectionless(&mut self, request: Request<'_>, from: SocketAddr) -> Option<Vec<u8>> {
        match request {
            Request::Ping => Some(oob::ping_reply()),
            Request::GetChallenge { steam } => {
                let auth = if steam {
                    AuthScheme::Steam {
                        server_steam_id: 0,
                        secure: false,
                    }
                } else {
                    AuthScheme::HashedCdKey
                };
                Some(oob::challenge_reply(
                    self.challenges.for_ip(from.ip()),
                    auth,
                ))
            }
            Request::Connect(req) => Some(self.connect(&req, from)),
            Request::Info { challenge } => {
                self.query(from, challenge, |s| oob::info_reply(&s.info()))
            }
            Request::Players { challenge } => self.query(from, Some(challenge), |s| {
                oob::players_reply(&s.player_rows())
            }),
            Request::Rules { challenge } => {
                self.query(from, Some(challenge), |s| oob::rules_reply(&s.rules()))
            }
            Request::Unknown(args) if args.first().is_some_and(|a| a == b"rcon") => {
                Some(self.rcon(&args, from))
            }
            Request::Unknown(args)
                if args.len() == 2 && args[0] == b"challenge" && args[1] == b"rcon" =>
            {
                let challenge = self.challenges.for_ip(from.ip());
                let mut w = goldsrc_proto::bytes::ByteWriter::out_of_band();
                w.cstr(format!("challenge rcon {challenge}\n"));
                Some(w.finish())
            }
            Request::Unknown(args) => {
                let cmd = args
                    .first()
                    .map(|a| String::from_utf8_lossy(a).into_owned());
                log(format_args!("{from}: ignored command {cmd:?}"));
                None
            }
        }
    }

    /// `rcon <challenge> <password> <command...>`; replies with an `l` print packet.
    fn rcon(&mut self, args: &[Vec<u8>], from: SocketAddr) -> Vec<u8> {
        let text = |a: &[u8]| String::from_utf8_lossy(a).into_owned();
        let challenge = args.get(1).map_or(0, |a| goldsrc_proto::text::atoi(a));
        let password = args.get(2).map(|a| text(a)).unwrap_or_default();
        let expected = &self.cfg.server.rcon_password;
        let output = if expected.is_empty() {
            "Remote console is disabled.".to_string()
        } else if challenge != self.challenges.for_ip(from.ip()) || password != *expected {
            log(format_args!("{from}: bad rcon password"));
            "Bad rcon password.".to_string()
        } else {
            let command = args[3..]
                .iter()
                .map(|a| {
                    let a = text(a);
                    if a.contains(' ') {
                        format!("\"{a}\"")
                    } else {
                        a
                    }
                })
                .collect::<Vec<_>>()
                .join(" ");
            log(format_args!("{from}: rcon {command}"));
            self.execute(&command)
        };
        let mut w = goldsrc_proto::bytes::ByteWriter::out_of_band();
        w.u8(b'l').cstr(format!("{output}\n"));
        w.finish()
    }

    fn query(
        &self,
        from: SocketAddr,
        challenge: Option<i32>,
        reply: impl FnOnce(&Self) -> Vec<u8>,
    ) -> Option<Vec<u8>> {
        match challenge {
            Some(c) if self.challenges.verify(from.ip(), c) => Some(reply(self)),
            _ => Some(oob::query_challenge(self.challenges.for_ip(from.ip()))),
        }
    }

    fn connect(&mut self, req: &oob::ConnectRequest<'_>, from: SocketAddr) -> Vec<u8> {
        let admitted = match connect::admit(req, from, &self.challenges, &self.cfg) {
            Ok(a) => a,
            Err(Refusal::BadPassword) => {
                log(format_args!("{from}: wrong password"));
                return oob::reject_bad_password();
            }
            Err(Refusal::Reason(reason)) => {
                log(format_args!("{from}: refused: {}", reason.trim_end()));
                return oob::reject(&reason);
            }
        };

        let slot = self
            .clients
            .iter()
            .position(|c| c.as_ref().is_some_and(|c| c.addr == Some(from)))
            .or_else(|| self.clients.iter().position(Option::is_none));
        let Some(slot) = slot else {
            log(format_args!("{from}: refused: server is full"));
            return oob::reject("Server is full.\n");
        };

        let user_id = self.next_user_id;
        self.next_user_id += 1;
        let Admitted { name, userinfo, .. } = admitted;
        log(format_args!(
            "{from}: \"{name}\" connected (slot {slot}, userid {user_id})"
        ));
        let mut client = Client::new(from, user_id, name, userinfo, Instant::now());
        client.netchan = goldsrc_proto::netchan::Netchan::for_protocol(
            goldsrc_proto::protocol_for_slots(self.cfg.server.max_players),
        );
        self.clients[slot] = Some(client);
        oob::accept(user_id, &from.to_string(), false, BUILD)
    }

    fn session_packet(&mut self, packet: &[u8], from: SocketAddr, now: Instant) -> Option<Vec<u8>> {
        let slot = self
            .clients
            .iter()
            .position(|c| c.as_ref().is_some_and(|c| c.addr == Some(from)))?;
        let client = self.clients[slot].as_mut().unwrap();

        let received = match client.netchan.process(packet) {
            Ok(r) => r,
            Err(e) => {
                let name = client.name.clone();
                log(format_args!("{name}: dropped packet: {e:?}"));
                return None;
            }
        };
        client.heard(now);
        client.update_ping(now);
        client.delta_sequence = None;

        let mut commands = Vec::new();
        for payload in std::iter::once(&received.payload).chain(&received.messages) {
            let (cmds, err) = messages::parse_client(payload);
            commands.extend(cmds);
            if let Some(err) = err {
                let name = client.name.clone();
                log(format_args!(
                    "{name}: unparsed client data: {err:?} in {}",
                    hex(payload)
                ));
            }
        }
        for cmd in commands {
            if self.client_command(slot, cmd) {
                break;
            }
        }
        None
    }

    /// Returns true if the client is gone afterwards.
    fn client_command(&mut self, slot: usize, cmd: ClientCommand) -> bool {
        let text = match cmd {
            ClientCommand::StringCmd(text) => text,
            ClientCommand::Move { data, .. } => {
                self.client_move(slot, &data);
                return false;
            }
            ClientCommand::Delta(d) => {
                self.clients[slot].as_mut().unwrap().delta_sequence = Some(d);
                return false;
            }
        };
        let text = String::from_utf8_lossy(&text).into_owned();
        let client = self.clients[slot].as_mut().unwrap();
        let name = client.name.clone();
        let verb = text.split_whitespace().next().unwrap_or_default();

        match verb {
            "new" => {
                let reply = self.session(slot, Instant::now()).new_reply();
                let client = self.clients[slot].as_mut().unwrap();
                client.stage = Stage::Connected;
                client.netchan.queue_fragmented(&reply);
                log(format_args!(
                    "{name}: sent server info ({} bytes)",
                    reply.len()
                ));
                false
            }
            "sendres" => {
                let reply = self.session(slot, Instant::now()).resources_reply();
                self.clients[slot]
                    .as_mut()
                    .unwrap()
                    .netchan
                    .queue_fragmented(&reply);
                false
            }
            "spawn" => {
                self.spawn(slot, &text);
                false
            }
            "sendents" => {
                let client = self.clients[slot].as_mut().unwrap();
                client.stage = Stage::InGame;
                client.in_game_since = Some(Instant::now());
                client.simulated_msec = 0;
                log(format_args!("{name}: entered the game"));
                self.player_entered(slot);
                self.plugins_each(|p, api| {
                    p.player_joined(api, slot);
                    false
                });
                false
            }
            "kill" => {
                if self.clients[slot].as_ref().is_some_and(|c| c.game.alive) {
                    self.suicide(slot);
                }
                false
            }
            "say" | "say_team" => {
                let args = goldsrc_proto::text::tokenize(text.as_bytes());
                let said = args[1..]
                    .iter()
                    .map(|a| String::from_utf8_lossy(a).into_owned())
                    .collect::<Vec<_>>()
                    .join(" ");
                self.player_chat(slot, &said, verb == "say_team");
                false
            }
            "fullupdate" => {
                self.clients[slot].as_mut().unwrap().forget_frames();
                self.resend_hud(slot);
                false
            }
            // Sent by stock clients; nothing to do with them yet.
            "VModEnable" | "vban" | "specmode" | "spec_set_ad" | "showbriefing"
            | "cl_setautobuy" | "cl_setrebuy" | "ignoremsg" | "ignorerad" | "nightvision"
            | "fov" => false,
            "drop" => {
                let args: Vec<String> = goldsrc_proto::text::tokenize(text.as_bytes())
                    .into_iter()
                    .map(|a| String::from_utf8_lossy(&a).into_owned())
                    .collect();
                self.drop_command(slot, &args);
                false
            }
            "dropclient" | "disconnect" => {
                log(format_args!("{name}: disconnected"));
                self.remove_client(slot);
                true
            }
            "setinfo" => {
                let args = goldsrc_proto::text::tokenize(text.as_bytes());
                if let [_, key, value] = args.as_slice()
                    && key.as_slice() == b"name"
                {
                    let name = String::from_utf8_lossy(value).into_owned();
                    self.rename(slot, &name);
                } else if let [_, key, value] = args.as_slice()
                    && !key.starts_with(b"*")
                {
                    let updated = goldsrc_proto::info::set(&client.userinfo, key, value);
                    if goldsrc_proto::info::validate(&updated, goldsrc_proto::info::MAX_INFO_LEN)
                        .is_ok()
                    {
                        client.set_userinfo(updated);
                        let update = self.userinfo_message(slot);
                        self.broadcast(&update, None);
                    }
                }
                false
            }
            _ => {
                let args: Vec<String> = goldsrc_proto::text::tokenize(text.as_bytes())
                    .into_iter()
                    .map(|a| String::from_utf8_lossy(&a).into_owned())
                    .collect();
                if self.rules_command(slot, verb, &args)
                    || self.weapon_command(slot, verb, &args)
                    || self.buy_command(slot, verb, &args)
                    || self.plugins_each(|p, api| p.command(api, slot, &args))
                {
                    return false;
                }
                log(format_args!("{name}: unhandled command {text:?}"));
                false
            }
        }
    }

    fn client_move(&mut self, slot: usize, data: &[u8]) {
        let desc = self.world.deltas.get("usercmd_t").expect("checked at load");
        let others: Vec<(usize, PlayerState)> = self
            .clients
            .iter()
            .enumerate()
            .filter_map(|(i, c)| Some((i, c.as_ref().filter(|c| i != slot && c.game.alive)?)))
            .map(|(i, c)| (i, c.player.clone()))
            .collect();
        let frozen = self.rounds.frozen();
        let clock = self.game_time();
        let mut effects = Vec::new();
        let mut use_held = false;
        let mut use_pressed = false;
        let mut touched: Vec<usize> = Vec::new();
        let mut pushed: Vec<usize> = Vec::new();
        let (hostage_ents, hostage_ids) = self.hostage_physents();
        let hostage_boxes = self.hostage_boxes();
        let mut landed = 0.0f32;
        let client = self.clients[slot].as_mut().unwrap();
        match usercmd::parse_move(desc, data, client.netchan.incoming_sequence()) {
            Ok(msg) => {
                let sequence = client.netchan.incoming_sequence();
                // Choked packets bump the sequence too; their commands arrive as new ones.
                let dropped = match client.last_move_sequence {
                    Some(prev) => sequence
                        .wrapping_sub(prev)
                        .saturating_sub(msg.new.len() as u32),
                    None => 0,
                };
                client.last_move_sequence = Some(sequence);
                let commands = msg.commands_to_run(dropped, client.last_command);
                let earlier_buttons = client.last_command.map_or(0, |c| c.buttons);
                client.last_command = msg
                    .new
                    .last()
                    .or(msg.backup.last())
                    .copied()
                    .or(client.last_command);
                if client.stage == Stage::InGame {
                    let mut physents = self.world.physents();
                    physents.extend(others.iter().map(|(_, p)| player_physent(p)));
                    let hostage_base = physents.len();
                    physents.extend(hostage_ents);
                    let moveents = self.world.moveents();
                    let now = self.started.elapsed().as_secs_f64();
                    let total_ms: f32 = commands.iter().map(|c| f32::from(c.msec)).sum();
                    let mut cmd_time = clock - total_ms / 1000.0;
                    let backups = commands.len() - msg.new.len().min(commands.len());
                    let alive = client.game.alive;
                    let mut prev_buttons = earlier_buttons;
                    if let Some(last) = commands.last() {
                        client.lerp_msec = last.lerp_msec;
                        use_held = last.buttons & goldsrc_physics::movement::IN_USE != 0;
                    }
                    for (n, cmd) in commands.iter().enumerate() {
                        if alive {
                            client.player.maxspeed = if frozen || client.game.defusing {
                                1.0
                            } else {
                                client.weapons.max_speed()
                            };
                        }
                        let out = run_command(
                            &mut client.player,
                            &cmd.to_physics(),
                            &self.world.move_vars,
                            &physents,
                            &moveents,
                            now,
                        );
                        if let Some(v) = out.landed_velocity {
                            landed = landed.max(v);
                        }
                        for t in out.touched {
                            if t >= hostage_base {
                                if let Some(&h) = hostage_ids.get(t - hostage_base)
                                    && !pushed.contains(&h)
                                {
                                    pushed.push(h);
                                }
                            } else if t > 0
                                && t <= self.world.brushes.len()
                                && !touched.contains(&t)
                            {
                                touched.push(t);
                            }
                        }
                        let use_bit = goldsrc_physics::movement::IN_USE;
                        if cmd.buttons & use_bit != 0 && prev_buttons & use_bit == 0 {
                            use_pressed = true;
                        }
                        prev_buttons = cmd.buttons;
                        let start_time = cmd_time;
                        cmd_time += f32::from(cmd.msec) / 1000.0;
                        if !alive {
                            continue;
                        }
                        // The client seeds each command with the sequence of the packet it went out in.
                        let seed = if n < backups {
                            0
                        } else {
                            sequence.wrapping_sub((commands.len() - 1 - n) as u32)
                        };
                        let full = f32::from(cmd.msec) / 1000.0;
                        let parts = if cmd.msec > 50 { 2 } else { 1 };
                        for part in 0..parts {
                            let dt = full / parts as f32;
                            let input = crate::weapons::Input {
                                buttons: cmd.buttons,
                                seed,
                                time: start_time + dt * (part + 1) as f32,
                                dt,
                                can_shoot: !frozen && !client.game.defusing,
                                in_bomb_zone: client.game.in_bomb_zone,
                            };
                            let world = &self.world;
                            client.weapons.think(
                                &input,
                                &mut client.player,
                                &mut |a, b| arms::knife_trace(world, &others, &hostage_boxes, a, b),
                                &mut effects,
                            );
                        }
                    }
                    let msec: u64 = commands.iter().map(|c| u64::from(c.msec)).sum();
                    client.simulated_msec += msec;
                    if trace_moves() {
                        let p = &client.player;
                        let speed = p.velocity[0].hypot(p.velocity[1]);
                        let wall = client.in_game_since.map_or(0, |t| t.elapsed().as_millis());
                        log(format_args!(
                            "{}: seq {sequence} cmds {}+{} dropped {dropped} ran {} ({msec} ms) \
                             sim {} wall {wall} | origin {:.2?} velocity {:.1?} speed {speed:.1} flags {:#x}",
                            client.name,
                            msg.backup.len(),
                            msg.new.len(),
                            commands.len(),
                            client.simulated_msec,
                            p.origin,
                            p.velocity,
                            p.flags
                        ));
                    }
                }
            }
            Err(e) => {
                let name = client.name.clone();
                log(format_args!("{name}: bad move message: {e:?}"));
            }
        }
        if !effects.is_empty() {
            self.weapon_effects(slot, effects);
        }
        if use_held {
            self.bomb_use(slot);
        }
        if use_pressed {
            self.player_use(slot);
        }
        if !touched.is_empty() {
            self.brush_touched(slot, &touched);
        }
        for h in pushed {
            self.hostage_pushed(h, slot);
        }
        if landed > 0.0 && self.clients[slot].as_ref().is_some_and(|c| c.game.alive) {
            self.apply_fall(slot, landed);
        }
    }

    fn spawn(&mut self, slot: usize, text: &str) {
        let args = goldsrc_proto::text::tokenize(text.as_bytes());
        let [_, count, crc] = args.as_slice() else {
            return;
        };
        let client = self.clients[slot].as_ref().unwrap();
        if client.stage != Stage::Connected {
            return;
        }
        let name = client.name.clone();
        if goldsrc_proto::text::atoi(count) != self.world.spawn_count {
            let reply = self.session(slot, Instant::now()).new_reply();
            self.clients[slot]
                .as_mut()
                .unwrap()
                .netchan
                .queue_fragmented(&reply);
            return;
        }

        let mut client_crc = goldsrc_proto::text::atoi(crc).to_le_bytes();
        let key = (-1 - self.world.spawn_count) as u32 & 0xFF;
        goldsrc_proto::munge::unmunge(&mut client_crc, key);
        if u32::from_le_bytes(client_crc) != self.world.map_crc {
            log(format_args!("{name}: map CRC differs from ours"));
        }

        let occupied: Vec<[f32; 3]> = self
            .clients
            .iter()
            .enumerate()
            .filter_map(|(i, c)| c.as_ref().filter(|c| i != slot && c.game.alive))
            .map(|c| c.player.origin)
            .collect();
        let team = self.clients[slot].as_ref().unwrap().game.team;
        let spawn = self.world.spawn_point(team, &occupied, slot);
        let player = PlayerState::spawned(
            [spawn.origin[0], spawn.origin[1], spawn.origin[2] + 1.0],
            spawn.angles,
        );
        let reply = self.session(slot, Instant::now()).spawn_reply(&player);
        log(format_args!("{name}: spawned at {:?}", player.origin));
        let others: Vec<Vec<u8>> = (0..self.clients.len())
            .filter(|&i| i != slot && self.clients[i].is_some())
            .map(|i| self.userinfo_message(i))
            .collect();
        let client = self.clients[slot].as_mut().unwrap();
        client.player = player;
        client.anim = Default::default();
        client.stage = Stage::Spawned;
        client.netchan.queue_fragmented(&reply);
        for info in &others {
            client.netchan.queue_reliable(info);
        }
        let mine = self.userinfo_message(slot);
        self.broadcast(&mine, Some(slot));
    }

    fn drop_timed_out(&mut self, now: Instant) {
        for slot in 0..self.clients.len() {
            let Some(client) = &self.clients[slot] else {
                continue;
            };
            if client.timed_out(now) {
                let (name, state) = (client.name.clone(), client.state);
                if state == State::Connected {
                    log(format_args!("{name}: timed out"));
                }
                self.remove_client(slot);
            }
        }
    }

    fn players(&self) -> impl Iterator<Item = &Client> {
        self.clients.iter().flatten()
    }

    fn player_rows(&self) -> Vec<oob::PlayerRow> {
        self.players()
            .map(|c| oob::PlayerRow {
                name: c.name.clone(),
                score: 0,
                seconds_connected: 0.0,
            })
            .collect()
    }

    fn info(&self) -> ServerInfo {
        ServerInfo {
            protocol: goldsrc_proto::protocol_for_slots(self.cfg.server.max_players) as u8,
            name: self.cfg.server.name.clone(),
            map: self.world.map_name.clone(),
            folder: self.cfg.server.game_dir.clone(),
            game: "Counter-Strike".into(),
            app_id: APP_ID_CSTRIKE,
            players: self.players().count() as u8,
            max_players: self.cfg.server.max_players,
            bots: self.players().filter(|c| c.is_bot()).count() as u8,
            password: !self.cfg.server.password.is_empty(),
            vac: false,
            version: VERSION.into(),
            port: self.cfg.server.address.port(),
        }
    }

    fn rules(&self) -> Vec<(String, String)> {
        let Ok(toml::Value::Table(root)) = toml::Value::try_from(&self.cfg) else {
            return Vec::new();
        };
        ["game", "physics"]
            .iter()
            .filter_map(|section| Some((section, root.get(*section)?.as_table()?)))
            .flat_map(|(section, table)| {
                table
                    .iter()
                    .map(move |(k, v)| (format!("{section}.{k}"), v.to_string()))
            })
            .collect()
    }
}

fn player_physent(p: &PlayerState) -> PhysEnt<'_> {
    PhysEnt {
        model: None,
        origin: p.origin,
        angles: [0.0; 3],
        mins: p.mins,
        maxs: p.maxs,
        solid: SOLID_SLIDEBOX,
        skin: 0,
        rendermode: 0,
        studio: true,
    }
}

pub fn log(msg: std::fmt::Arguments<'_>) {
    static START: OnceLock<Instant> = OnceLock::new();
    let t = START.get_or_init(Instant::now).elapsed().as_secs_f64();
    eprintln!("[{t:>9.3}] {msg}");
}

fn hex(data: &[u8]) -> String {
    let shown: Vec<String> = data.iter().take(64).map(|b| format!("{b:02x}")).collect();
    let more = if data.len() > 64 { " …" } else { "" };
    format!("[{}]{more}", shown.join(" "))
}

fn trace_moves() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("GOLDSRC_TRACE_MOVES").is_some())
}

fn c_in_game(c: &Option<Client>) -> bool {
    c.as_ref().is_some_and(|c| c.stage == Stage::InGame)
}

#[cfg(test)]
#[test]
fn extended_snapshot_and_scoreboard_preserve_high_player_indexes() {
    let Some(legacy) = test_map_server("de_dust2") else {
        return;
    };
    let mut cfg = legacy.cfg;
    cfg.server.max_players = goldsrc_proto::MAX_PLAYERS;
    let mut server = Server::bind(cfg).unwrap();
    let now = Instant::now();
    for (slot, cell) in server.clients.iter_mut().enumerate() {
        let addr = SocketAddr::from(([127, 0, 0, 1], 30_000 + slot as u16));
        let mut client = Client::new(addr, (slot + 1) as i32, format!("P{slot}"), vec![], now);
        client.stage = Stage::InGame;
        *cell = Some(client);
    }
    let pings = server.pings_message();
    assert_eq!(pings[0], SVC_PINGS);
    let mut bits = goldsrc_delta::BitReader::new(&pings[1..]);
    for slot in 0..100 {
        assert!(bits.read_bit().unwrap());
        assert_eq!(bits.read_bits(7).unwrap(), slot);
        assert_eq!(bits.read_bits(19).unwrap(), 0);
    }
    assert!(!bits.read_bit().unwrap());
    assert_eq!(
        server.world.deltas.get("entity_state_t").unwrap().field("owner").unwrap().bits,
        7
    );
    let players = server.player_views();
    let mut session = server.session(99, now);
    session.players = &players;
    let (_, frame) = session.frame(&players[99].state, None, &[]);
    assert!(frame.entities.iter().take(100).map(|(number, _)| *number).eq(1..=100));
}
