//! Counter-Strike rounds: teams, spawning, freeze time, round ends and money.

use std::time::{Duration, Instant};

use goldsrc_physics::movement::OBS_ROAMING;

use super::{Server, log};
use crate::client::Stage;
use crate::game::{Menu, Team, class_model};
use crate::signon::PlayerState;
use crate::usermsg::{self, Print};
use crate::weapons;

const RESTART_DELAY: Duration = Duration::from_secs(5);
const COMMENCE_DELAY: Duration = Duration::from_secs(3);
const NORMAL_MAX_SPEED: f32 = 250.0;
/// Players can look around but not walk during freeze time.
const FROZEN_MAX_SPEED: f32 = 1.0;

const BOMB_MAP_WIN_REWARD: i32 = 3250;
const LOSS_STREAK_STEP: i32 = 500;
pub const KILL_REWARD: i32 = 300;

const TEAM_MENU_KEYS: u16 = 1 | 1 << 1 | 1 << 4 | 1 << 5;
const CLASS_MENU_KEYS: u16 = 0b1_1111;
const VGUI_TEAM: u8 = 2;
const VGUI_CLASS_T: u8 = 26;
const VGUI_CLASS_CT: u8 = 27;
const HIDE_WEAPONS: u8 = 0x01;
const HIDE_FLASHLIGHT: u8 = 0x02;
const HIDE_HEALTH: u8 = 0x08;

const ELIMINATION_REWARD: i32 = 3000;
const HOSTAGE_RESCUE_REWARD: i32 = 2500;
const LOSS_BONUS_START: i32 = 1400;
const LOSS_BONUS_AFTER_STREAK: i32 = 1500;
const LOSS_BONUS_CAP: i32 = 3000;
const GO_LINES: [&str; 4] = [
    "%!MRAD_MOVEOUT",
    "%!MRAD_LETSGO",
    "%!MRAD_LOCKNLOAD",
    "%!MRAD_GO",
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Phase {
    /// Fewer than one player on each team; anyone may walk around.
    Waiting,
    Freeze {
        until: Instant,
    },
    Live {
        until: Instant,
    },
    Over {
        until: Instant,
    },
}

#[derive(Debug, Clone)]
pub struct Rounds {
    pub phase: Phase,
    pub number: u32,
    pub score_t: i32,
    pub score_ct: i32,
    loss_streak_t: i32,
    loss_streak_ct: i32,
    loss_bonus: i32,
    /// The next round starts the game over: scores, frags and money.
    complete_reset: bool,
    /// Teams had players when the round went live (an elimination needs both).
    contested: bool,
}

impl Default for Rounds {
    fn default() -> Self {
        Self {
            phase: Phase::Waiting,
            number: 0,
            score_t: 0,
            score_ct: 0,
            loss_streak_t: 0,
            loss_streak_ct: 0,
            loss_bonus: LOSS_BONUS_START,
            complete_reset: false,
            contested: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MapKind {
    Bomb,
    Hostage,
    Plain,
}

impl Rounds {
    /// Scores the round and returns the team money for T and CT.
    fn settle(&mut self, winner: Option<Team>, reward: i32) -> (i32, i32) {
        let (won, lost, won_streak, lost_streak) = match winner {
            Some(Team::Terrorist) => (
                &mut self.score_t,
                Team::CounterTerrorist,
                &mut self.loss_streak_t,
                &mut self.loss_streak_ct,
            ),
            Some(Team::CounterTerrorist) => (
                &mut self.score_ct,
                Team::Terrorist,
                &mut self.loss_streak_ct,
                &mut self.loss_streak_t,
            ),
            _ => return (0, 0),
        };
        *won += 1;
        if *won_streak > 1 {
            self.loss_bonus = LOSS_BONUS_AFTER_STREAK;
        }
        *won_streak = 0;
        *lost_streak += 1;
        if (self.loss_streak_t > 1 || self.loss_streak_ct > 1) && self.loss_bonus < LOSS_BONUS_CAP {
            self.loss_bonus += LOSS_STREAK_STEP;
        }
        if lost == Team::Terrorist {
            (self.loss_bonus, reward)
        } else {
            (reward, self.loss_bonus)
        }
    }

    fn reset_scores(&mut self) {
        self.score_t = 0;
        self.score_ct = 0;
        self.loss_streak_t = 0;
        self.loss_streak_ct = 0;
        self.loss_bonus = LOSS_BONUS_START;
    }

    pub fn frozen(&self) -> bool {
        matches!(self.phase, Phase::Freeze { .. })
    }

    /// Players joining now still get to play this round.
    fn accepting_spawns(&self) -> bool {
        matches!(self.phase, Phase::Waiting | Phase::Freeze { .. })
    }
}

impl Server {
    pub(super) fn playing(&self) -> impl Iterator<Item = (usize, &crate::client::Client)> {
        self.clients
            .iter()
            .enumerate()
            .filter_map(|(i, c)| Some((i, c.as_ref()?)))
            .filter(|(_, c)| c.stage == Stage::InGame)
    }

    fn team_count(&self, team: Team) -> usize {
        self.playing().filter(|(_, c)| c.game.team == team).count()
    }

    fn human_team_count(&self, team: Team) -> usize {
        self.playing().filter(|(_, c)| c.game.team == team && !c.is_bot()).count()
    }

    fn alive_count(&self, team: Team) -> usize {
        self.playing()
            .filter(|(_, c)| c.game.team == team && c.game.alive)
            .count()
    }

    /// First frame in game: scoreboard state, money and the team menu.
    pub(super) fn player_entered(&mut self, slot: usize) {
        let start_money = self.cfg.game.start_money;
        let mut intro = usermsg::empty("ResetHUD");
        intro.extend(usermsg::empty("InitHUD"));
        intro.extend(usermsg::byte_msg("GameMode", 1));
        intro.extend(usermsg::score_info(slot, 0, 0, Team::Unassigned));
        intro.extend(usermsg::server_name(&self.cfg.server.name));
        let motd = self.motd_text();
        if !motd.is_empty() {
            intro.extend(usermsg::motd(&motd));
        }
        for (other, c) in self.playing() {
            intro.extend(usermsg::score_info(
                other,
                c.game.frags,
                c.game.deaths,
                c.game.team,
            ));
        }
        intro.extend(usermsg::team_score(Team::Terrorist, self.rounds.score_t));
        intro.extend(usermsg::team_score(
            Team::CounterTerrorist,
            self.rounds.score_ct,
        ));
        intro.extend(usermsg::byte_msg("AllowSpec", 1));
        intro.extend(usermsg::force_cam(false, false, false));
        for (other, c) in self.playing() {
            intro.extend(usermsg::team_info(other, c.game.team));
            let dead = if c.game.alive {
                0
            } else {
                usermsg::ATTRIB_DEAD
            };
            intro.extend(usermsg::score_attrib(
                other,
                dead | self.attrib_for(other, slot),
            ));
        }
        intro.extend(usermsg::money(start_money, false));
        intro.extend(usermsg::round_time(self.round_time_left()));
        intro.extend(usermsg::byte_msg("HideWeapon", HIDE_FLASHLIGHT));
        intro.extend(usermsg::health(100.0));
        let c = self.clients[slot].as_mut().unwrap();
        c.game.money = start_money;
        c.game.team = Team::Unassigned;
        c.game.alive = false;
        self.make_observer(slot);
        self.send_to(slot, &intro);
        self.hostages_entered(slot);
        let announce = [
            usermsg::team_info(slot, Team::Unassigned),
            usermsg::score_info(slot, 0, 0, Team::Unassigned),
        ]
        .concat();
        self.broadcast(&announce, Some(slot));
        let name = self.clients[slot].as_ref().unwrap().name.replace('%', " ");
        let hello = usermsg::text_msg(Print::Notify, "#Game_connected", &[&name]);
        self.broadcast(&hello, None);
        self.open_team_menu(slot);
    }

    /// What `fullupdate` asks for: the HUD and scoreboard as after joining.
    pub(super) fn resend_hud(&mut self, slot: usize) {
        let Some(me) = self.clients[slot].as_ref() else {
            return;
        };
        let money = me.game.money;
        let mut msg = usermsg::empty("ResetHUD");
        msg.extend(usermsg::server_name(&self.cfg.server.name));
        msg.extend(usermsg::money(money, false));
        msg.extend(usermsg::round_time(self.round_time_left()));
        msg.extend(usermsg::team_score(
            Team::CounterTerrorist,
            self.rounds.score_ct,
        ));
        msg.extend(usermsg::team_score(Team::Terrorist, self.rounds.score_t));
        for (other, c) in self.playing() {
            msg.extend(usermsg::team_info(other, c.game.team));
            msg.extend(usermsg::score_info(
                other,
                c.game.frags,
                c.game.deaths,
                c.game.team,
            ));
            let dead = if c.game.alive {
                0
            } else {
                usermsg::ATTRIB_DEAD
            };
            msg.extend(usermsg::score_attrib(
                other,
                dead | self.attrib_for(other, slot),
            ));
        }
        self.send_to(slot, &msg);
    }

    /// `game.motd` is either the text itself or a file in the game directory.
    fn motd_text(&self) -> String {
        let motd = self.cfg.game.motd.trim();
        if motd.ends_with(".txt") || motd.ends_with(".html") {
            std::fs::read_to_string(self.cfg.game_path().join(motd)).unwrap_or_default()
        } else {
            motd.replace("\\n", "\n")
        }
    }

    fn open_team_menu(&mut self, slot: usize) {
        self.clients[slot].as_mut().unwrap().game.menu = Menu::Team;
        self.show_menu(slot, VGUI_TEAM, TEAM_MENU_KEYS, "#Team_Select_Spect");
    }

    /// VGUI menus unless the player turned them off with `_vgui_menus 0`.
    pub(super) fn show_menu(&mut self, slot: usize, vgui: u8, keys: u16, text: &str) {
        let classic = self.userinfo_value(slot, "_vgui_menus").as_deref() == Some("0");
        let msg = if classic {
            usermsg::show_menu(keys, text)
        } else {
            usermsg::vgui_menu(vgui, keys)
        };
        self.send_to(slot, &msg);
    }

    /// Seconds on the HUD round timer.
    fn round_time_left(&self) -> f32 {
        match self.rounds.phase {
            Phase::Freeze { until } | Phase::Live { until } => until
                .saturating_duration_since(Instant::now())
                .as_secs_f32(),
            _ => 0.0,
        }
    }

    /// Client commands owned by the rules. Returns false if `verb` is not one.
    pub(super) fn rules_command(&mut self, slot: usize, verb: &str, args: &[String]) -> bool {
        let n = args.get(1).and_then(|a| a.parse::<u32>().ok()).unwrap_or(0);
        match verb {
            "chooseteam" => self.open_team_menu(slot),
            "jointeam" => self.join_team(slot, n),
            "joinclass" => self.join_class(slot, n),
            "menuselect" => {
                let menu = self.clients[slot].as_ref().unwrap().game.menu;
                match menu {
                    Menu::Team => self.join_team(slot, n),
                    Menu::Class(_) => self.join_class(slot, n),
                    Menu::Buy(menu) => self.buy_menu_select(slot, menu, n),
                    Menu::None => {}
                }
            }
            _ => return false,
        }
        true
    }

    fn join_team(&mut self, slot: usize, choice: u32) {
        let current = self.clients[slot].as_ref().unwrap().game.team;
        let (t, ct) = (
            self.team_count(Team::Terrorist),
            self.team_count(Team::CounterTerrorist),
        );
        let team = match choice {
            1 => Team::Terrorist,
            2 => Team::CounterTerrorist,
            5 => {
                if t < ct || (t == ct && slot % 2 == 0) {
                    Team::Terrorist
                } else {
                    Team::CounterTerrorist
                }
            }
            6 => Team::Spectator,
            _ => return,
        };
        if team == current {
            self.clients[slot].as_mut().unwrap().game.menu = Menu::None;
            return;
        }
        if team.is_playing() {
            let mine = self.team_count(team) + 1;
            let theirs = self.team_count(team.other()) - usize::from(current == team.other());
            let limit = usize::from(self.cfg.game.team_size_difference);
            let from_team = current.is_playing();
            let stacked = limit > 0
                && if from_team {
                    mine + 1 > theirs + limit
                } else {
                    mine > theirs + limit
                };
            let full = self.human_team_count(team) >= self.world.spawn_count(team);
            if full || stacked {
                let msg = match (full, team) {
                    (true, Team::Terrorist) => "#Terrorists_Full",
                    (true, _) => "#CTs_Full",
                    (false, Team::Terrorist) => "#Too_Many_Terrorists",
                    (false, _) => "#Too_Many_CTs",
                };
                self.center_print(Some(slot), msg);
                self.open_team_menu(slot);
                return;
            }
        }

        if self.clients[slot].as_ref().unwrap().game.alive {
            self.kill(slot, None, "world", false);
        }
        let c = self.clients[slot].as_mut().unwrap();
        c.game.team = team;
        c.game.menu = Menu::None;
        let name = c.name.clone();
        log(format_args!("{name} joined {}", team.wire_name()));
        let info = [
            usermsg::team_info(slot, team),
            usermsg::score_info(slot, c.game.frags, c.game.deaths, team),
        ]
        .concat();
        self.broadcast(&info, None);

        if team == Team::Spectator {
            self.clients[slot].as_mut().unwrap().game.money = 0;
            self.send_to(slot, &usermsg::money(0, false));
            self.make_observer(slot);
            return;
        }
        if current == Team::Spectator {
            let money = self.cfg.game.start_money;
            self.clients[slot].as_mut().unwrap().game.money = money;
            self.send_to(slot, &usermsg::money(money, false));
        }
        let joined = if team == Team::Terrorist {
            "#Game_join_terrorist"
        } else {
            "#Game_join_ct"
        };
        let notice = usermsg::text_msg(Print::Notify, joined, &[&name]);
        self.broadcast(&notice, None);
        let (vgui, text) = if team == Team::Terrorist {
            (VGUI_CLASS_T, "#Terrorist_Select")
        } else {
            (VGUI_CLASS_CT, "#CT_Select")
        };
        self.clients[slot].as_mut().unwrap().game.menu = Menu::Class(team);
        self.show_menu(slot, vgui, CLASS_MENU_KEYS, text);
    }

    fn join_class(&mut self, slot: usize, choice: u32) {
        let c = self.clients[slot].as_mut().unwrap();
        let Menu::Class(team) = c.game.menu else {
            return;
        };
        c.game.model = class_model(team, choice, slot + self.rounds.number as usize);
        c.game.menu = Menu::None;
        let userinfo = c.userinfo.clone();
        c.set_userinfo(userinfo);
        let update = self.userinfo_message(slot);
        self.broadcast(&update, None);

        if self.rounds.accepting_spawns() {
            self.spawn_player(slot);
        } else {
            self.clients[slot].as_mut().unwrap().game.waiting = true;
            self.center_print(Some(slot), "You will spawn next round.");
        }
        self.check_commencing();
    }

    /// Puts a player into the world at a team spawn point with a fresh life.
    pub(super) fn spawn_player(&mut self, slot: usize) {
        let occupied: Vec<[f32; 3]> = self
            .playing()
            .filter(|&(i, c)| i != slot && c.game.alive)
            .map(|(_, c)| c.player.origin)
            .collect();
        let c = self.clients[slot].as_ref().unwrap();
        let team = c.game.team;
        if !team.is_playing() {
            return;
        }
        let spawn = if c.is_bot() {
            let Some(spawn) = self.bot_spawn(team, &occupied, slot) else { return };
            spawn
        } else {
            let spawn = self.world.spawn_point(team, &occupied, slot);
            if self.cfg.server.fake_clients > 0
                && occupied.iter().any(|&p| !super::bots::clear_of_player(spawn.origin, p))
                && let Some(clear) = self.nearby_spawn(team, &occupied, slot)
            {
                clear
            } else {
                spawn
            }
        };
        let mut player = PlayerState::spawned(
            [spawn.origin[0], spawn.origin[1], spawn.origin[2] + 1.0],
            spawn.angles,
        );
        player.maxspeed = if self.rounds.frozen() {
            FROZEN_MAX_SPEED
        } else {
            NORMAL_MAX_SPEED
        };
        let time = self.game_time();
        let time_left = self.round_time_left();
        let c = self.clients[slot].as_mut().unwrap();
        let survived = c.game.alive && !c.weapons.guns.is_empty();
        if c.is_bot() {
            c.weapons.clear();
            c.bot_respawn_at = None;
        } else if !survived {
            weapons::give_spawn_loadout(&mut c.weapons, team == Team::Terrorist, time);
            c.game.armor = 0;
            c.game.helmet = false;
        }
        c.player = player;
        c.anim = Default::default();
        c.game.alive = true;
        c.game.waiting = false;
        c.pending_setangle = true;
        c.hud.reset();
        if c.is_bot() {
            self.broadcast(&usermsg::score_attrib(slot, 0), None);
            return;
        }
        let money = c.game.money;
        let mut hud = usermsg::empty("ResetHUD");
        hud.extend(usermsg::byte_msg("HideWeapon", HIDE_FLASHLIGHT));
        hud.extend(usermsg::round_time(time_left));
        hud.extend(usermsg::health(100.0));
        hud.extend(usermsg::battery(c.game.armor));
        hud.extend(usermsg::money(money, false));
        for g in &c.weapons.guns {
            hud.extend(usermsg::byte_msg("WeapPickup", g.id));
        }
        self.send_to(slot, &hud);
        self.broadcast(&usermsg::score_attrib(slot, 0), None);
        if let Some(name) = self.clients[slot].as_mut().unwrap().pending_name.take() {
            self.rename(slot, &name);
        }
    }

    pub(super) fn make_observer(&mut self, slot: usize) {
        let c = self.clients[slot].as_mut().unwrap();
        c.game.alive = false;
        c.game.defusing = false;
        let bot = c.is_bot();
        if c.game.defuser {
            c.game.defuser = false;
            if !bot {
                c.netchan
                    .queue_reliable(&usermsg::status_icon(false, "defuser", [0, 160, 0]));
            }
        }
        c.weapons.clear();
        c.hud.current = None;
        if !bot {
            c.netchan.queue_reliable(&usermsg::cur_weapon(false, 0, 0));
        }
        let p = &mut c.player;
        p.iuser1 = OBS_ROAMING;
        p.health = 0.0;
        p.velocity = [0.0; 3];
        p.maxspeed = NORMAL_MAX_SPEED;
        p.view_ofs = [0.0; 3];
        self.broadcast(&usermsg::spectator(slot, true), None);
        let hide = usermsg::byte_msg("HideWeapon", HIDE_WEAPONS | HIDE_HEALTH | HIDE_FLASHLIGHT);
        self.send_to(slot, &hide);
    }

    fn check_commencing(&mut self) {
        if self.rounds.phase != Phase::Waiting {
            return;
        }
        if self.human_team_count(Team::Terrorist) > 0 && self.human_team_count(Team::CounterTerrorist) > 0 {
            let msg = usermsg::text_msg(Print::Center, "#Game_Commencing", &[]);
            self.broadcast(&msg, None);
            self.rounds.phase = Phase::Over {
                until: Instant::now() + COMMENCE_DELAY,
            };
            self.rounds.complete_reset = true;
        }
    }

    /// Starts a new round right away (freeze time first).
    pub fn restart_round(&mut self) {
        self.start_round();
    }

    fn start_round(&mut self) {
        self.clear_items();
        self.clear_grenades();
        let now = Instant::now();
        self.rounds.number += 1;
        let freeze = Duration::from_secs_f32(self.cfg.game.freeze_time.max(0.0));
        self.rounds.phase = Phase::Freeze {
            until: now + freeze,
        };
        self.rounds.contested = false;
        if std::mem::take(&mut self.rounds.complete_reset) {
            self.rounds.reset_scores();
            let money = self.cfg.game.start_money;
            let mut scores = Vec::new();
            for (slot, c) in self.clients.iter_mut().enumerate() {
                let Some(c) = c.as_mut() else { continue };
                c.game.frags = 0;
                c.game.deaths = 0;
                c.game.money = money;
                c.game.armor = 0;
                c.game.helmet = false;
                c.weapons.clear();
                scores.extend(usermsg::score_info(slot, 0, 0, c.game.team));
            }
            self.broadcast(&scores, None);
            for slot in 0..self.clients.len() {
                if self.clients[slot].is_some() {
                    self.send_to(slot, &usermsg::money(money, true));
                }
            }
        }
        let slots: Vec<usize> = self
            .playing()
            .filter(|(_, c)| c.game.team.is_playing() && c.game.menu == Menu::None)
            .map(|(i, _)| i)
            .collect();
        for slot in slots {
            self.spawn_player(slot);
        }
        self.map_round_restart();
        self.hostages_round_restart();
        self.armoury_round_restart();
        self.bomb_round_start();
        let mut msg = usermsg::round_time(self.cfg.game.freeze_time);
        msg.extend(usermsg::team_score(Team::Terrorist, self.rounds.score_t));
        msg.extend(usermsg::team_score(
            Team::CounterTerrorist,
            self.rounds.score_ct,
        ));
        self.broadcast(&msg, None);
        log(format_args!("round {} starting", self.rounds.number));
        self.plugins_each(|p, api| {
            p.round_started(api);
            false
        });
    }

    fn go_live(&mut self) {
        let round = Duration::from_secs_f32(self.cfg.game.round_time.max(1.0));
        self.rounds.phase = Phase::Live {
            until: Instant::now() + round,
        };
        self.rounds.contested =
            self.alive_count(Team::Terrorist) > 0 && self.alive_count(Team::CounterTerrorist) > 0;
        for c in self.clients.iter_mut().flatten() {
            if c.game.alive {
                c.player.maxspeed = NORMAL_MAX_SPEED;
            }
        }
        self.broadcast(&usermsg::round_time(self.cfg.game.round_time), None);
        let line = GO_LINES[self.rounds.number as usize % GO_LINES.len()];
        for team in [Team::Terrorist, Team::CounterTerrorist] {
            let Some((speaker, _)) = self
                .playing()
                .find(|(_, c)| c.game.team == team && c.game.alive)
            else {
                continue;
            };
            let audio = usermsg::send_audio(speaker as u8 + 1, line, 100);
            let mates: Vec<usize> = self
                .playing()
                .filter(|(_, c)| c.game.team == team)
                .map(|(i, _)| i)
                .collect();
            for mate in mates {
                self.send_to(mate, &audio);
            }
        }
    }

    fn end_round(&mut self, winner: Option<Team>, reward: i32, text: &str, audio: &str) {
        self.rounds.phase = Phase::Over {
            until: Instant::now() + RESTART_DELAY,
        };
        let (mut t_money, mut ct_money) = self.rounds.settle(winner, reward);
        let (hostage_t, hostage_ct) = self.hostage_round_money(winner);
        t_money += hostage_t;
        ct_money += hostage_ct;
        let mut msg = usermsg::text_msg(Print::Center, text, &[]);
        msg.extend(usermsg::send_audio(0, audio, 100));
        msg.extend(usermsg::team_score(
            Team::CounterTerrorist,
            self.rounds.score_ct,
        ));
        msg.extend(usermsg::team_score(Team::Terrorist, self.rounds.score_t));
        self.broadcast(&msg, None);
        log(format_args!(
            "round {} over: {text} (T {} - CT {})",
            self.rounds.number, self.rounds.score_t, self.rounds.score_ct
        ));

        let paid: Vec<(usize, i32)> = self
            .playing()
            .filter_map(|(i, c)| match c.game.team {
                Team::Terrorist => Some((i, t_money)),
                Team::CounterTerrorist => Some((i, ct_money)),
                _ => None,
            })
            .filter(|&(_, m)| m > 0)
            .collect();
        for (slot, money) in paid {
            self.add_money(slot, money);
        }
        self.plugins_each(|p, api| {
            p.round_ended(api, winner);
            false
        });
    }

    pub(super) fn team_wins(&mut self, team: Team, reward: i32, text: &str) {
        let audio = if team == Team::Terrorist {
            "%!MRAD_terwin"
        } else {
            "%!MRAD_ctwin"
        };
        self.end_round(Some(team), reward, text, audio);
    }

    fn eliminated(&mut self, winner: Team) {
        let reward = if self.map_kind() == MapKind::Bomb {
            BOMB_MAP_WIN_REWARD
        } else {
            ELIMINATION_REWARD
        };
        let text = if winner == Team::Terrorist {
            "#Terrorists_Win"
        } else {
            "#CTs_Win"
        };
        self.team_wins(winner, reward, text);
    }

    pub(super) fn add_money(&mut self, slot: usize, amount: i32) {
        let max = self.cfg.game.max_money;
        let Some(c) = self.clients[slot].as_mut() else {
            return;
        };
        c.game.money = (c.game.money + amount).clamp(0, max);
        let msg = usermsg::money(c.game.money, true);
        self.send_to(slot, &msg);
    }

    /// Shows or hides the buy icon as players walk in and out of buy zones.
    fn update_buy_zones(&mut self) {
        for slot in 0..self.clients.len() {
            let Some(c) = self.clients[slot]
                .as_ref()
                .filter(|c| c.stage == Stage::InGame)
            else {
                continue;
            };
            let inside = c.game.alive
                && self.world.buy_zones.iter().any(|z| {
                    z.team.is_none_or(|t| t == c.game.team) && z.contains(c.player.origin)
                });
            if inside != c.game.in_buy_zone {
                self.clients[slot].as_mut().unwrap().game.in_buy_zone = inside;
                let msg = usermsg::status_icon(inside, "buyzone", [0, 160, 0]);
                self.send_to(slot, &msg);
            }
        }
    }

    /// Advances the round state machine; called every frame.
    pub(super) fn rules_tick(&mut self, now: Instant) {
        self.update_buy_zones();
        self.update_bomb_zones();
        self.update_rescue_zones();
        self.bomb_tick();
        match self.rounds.phase {
            Phase::Waiting => {}
            Phase::Freeze { until } if now >= until => self.go_live(),
            Phase::Over { until } if now >= until => {
                if self.team_count(Team::Terrorist) == 0
                    || self.team_count(Team::CounterTerrorist) == 0
                {
                    self.rounds.phase = Phase::Waiting;
                    let slots: Vec<usize> = self
                        .playing()
                        .filter(|(_, c)| c.game.team.is_playing() && !c.game.alive)
                        .map(|(i, _)| i)
                        .collect();
                    for slot in slots {
                        self.spawn_player(slot);
                    }
                } else {
                    self.start_round();
                }
            }
            Phase::Live { until } => {
                let t = self.alive_count(Team::Terrorist);
                let ct = self.alive_count(Team::CounterTerrorist);
                if self.rounds.contested && t == 0 && ct == 0 {
                    self.end_round(None, 0, "#Round_Draw", "%!MRAD_rounddraw");
                } else if self.rounds.contested && t == 0 && !self.bomb_planted() {
                    self.eliminated(Team::CounterTerrorist);
                } else if self.rounds.contested && ct == 0 {
                    self.eliminated(Team::Terrorist);
                } else if self.hostages_all_rescued() {
                    self.team_wins(
                        Team::CounterTerrorist,
                        HOSTAGE_RESCUE_REWARD,
                        "#All_Hostages_Rescued",
                    );
                } else if now >= until && !self.bomb_planted() {
                    // Stock CS lets an objective-less round run on forever; we call it a draw.
                    match self.map_kind() {
                        MapKind::Bomb => self.team_wins(
                            Team::CounterTerrorist,
                            BOMB_MAP_WIN_REWARD,
                            "#Target_Saved",
                        ),
                        MapKind::Hostage => self.team_wins(
                            Team::Terrorist,
                            BOMB_MAP_WIN_REWARD,
                            "#Hostages_Not_Rescued",
                        ),
                        MapKind::Plain => {
                            self.end_round(None, 0, "#Round_Draw", "%!MRAD_rounddraw")
                        }
                    }
                }
            }
            _ => {}
        }
    }

    pub(super) fn round_over(&self) -> bool {
        matches!(self.rounds.phase, Phase::Over { .. })
    }

    fn map_kind(&self) -> MapKind {
        let map = self.world.map_name.to_ascii_lowercase();
        if map.starts_with("de_") {
            MapKind::Bomb
        } else if map.starts_with("cs_") || self.has_hostages() {
            MapKind::Hostage
        } else {
            MapKind::Plain
        }
    }

    /// Called after a player left: a round needs both teams.
    pub(super) fn player_gone(&mut self) {
        if self.rounds.phase != Phase::Waiting
            && (self.team_count(Team::Terrorist) == 0
                || self.team_count(Team::CounterTerrorist) == 0)
            && !matches!(self.rounds.phase, Phase::Over { .. })
        {
            self.rounds.phase = Phase::Waiting;
            for c in self.clients.iter_mut().flatten() {
                if c.game.alive {
                    c.player.maxspeed = NORMAL_MAX_SPEED;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loss_bonus_grows_with_the_streak() {
        let mut r = Rounds::default();
        let paid: Vec<i32> = (0..6)
            .map(|_| r.settle(Some(Team::Terrorist), 3250).1)
            .collect();
        assert_eq!(paid, [1400, 1900, 2400, 2900, 3400, 3400]);
        assert_eq!(r.settle(Some(Team::CounterTerrorist), 3250), (1500, 3250));
        assert_eq!(r.settle(None, 0), (0, 0));
        assert_eq!((r.score_t, r.score_ct), (6, 1));
    }
}
