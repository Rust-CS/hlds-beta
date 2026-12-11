use std::net::SocketAddr;
use std::time::{Duration, Instant};

use goldsrc_proto::info;
use goldsrc_proto::netchan::Netchan;

use crate::anim::{Animation, DEFAULT_MODEL};
use crate::signon::{PlayerState, SentFrame};
use crate::usercmd::UserCmd;

const TIMEOUT: Duration = Duration::from_secs(65);
const DISCONNECT_GRACE: Duration = Duration::from_secs(3);
const SIGNON_INTERVAL: Duration = Duration::from_millis(20);
const KEEPALIVE: Duration = Duration::from_secs(1);
const UDP_OVERHEAD: usize = 28;
const FRAME_BACKUP: usize = 64;

const DEFAULT_RATE: f64 = 30_000.0;
const RATE_RANGE: (f64, f64) = (1_000.0, 100_000.0);
const DEFAULT_UPDATE_RATE: f64 = 30.0;
const UPDATE_RATE_RANGE: (f64, f64) = (10.0, 102.0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Connected,
    Disconnecting,
}

/// Sign-on progress; frames only go to `InGame` clients.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Connected,
    Spawned,
    InGame,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct WeaponHud {
    pub current: Option<(u8, i32)>,
    pub ammo: [i32; 16],
    pub fov: u8,
}

impl WeaponHud {
    /// Forces everything to be sent again (spawn, `fullupdate`).
    pub fn reset(&mut self) {
        *self = Self {
            ammo: [-1; 16],
            ..Self::default()
        };
    }

    /// Whether a client's `cl_lw` setting asks for predicted weapons.
    pub fn predicted(userinfo: &[u8]) -> bool {
        goldsrc_proto::info::get(userinfo, b"cl_lw").is_none_or(|v| v != b"0")
    }
}

#[derive(Debug)]
pub struct Client {
    pub addr: Option<SocketAddr>,
    pub user_id: i32,
    pub name: String,
    pub userinfo: Vec<u8>,
    pub netchan: Netchan,
    pub state: State,
    pub stage: Stage,
    pub player: PlayerState,
    pub anim: Animation,
    pub game: crate::game::PlayerGame,
    /// Point the client's view at `player.v_angle` in the next frame.
    pub pending_setangle: bool,
    pub last_chat: Option<std::time::Instant>,
    /// Client interpolation delay from the last command.
    pub lerp_msec: i16,
    /// A name change asked for while dead, applied on the next spawn.
    pub pending_name: Option<String>,
    pub blind: Blind,
    pub weapons: crate::weapons::Inventory,
    /// What the weapon HUD was last told, so only changes are sent.
    pub hud: WeaponHud,
    /// Other players' weapon events for the next frame.
    pub events: Vec<crate::signon::GameEvent>,
    /// Unreliable messages (sounds) for the next frame.
    pub unreliable: Vec<u8>,
    pub last_command: Option<UserCmd>,
    pub last_move_sequence: Option<u32>,
    /// The frame the client's last packet said it has, from `clc_delta`.
    pub delta_sequence: Option<u8>,
    /// For move tracing: when the client entered the game and how many
    /// milliseconds of commands it has run since.
    pub in_game_since: Option<Instant>,
    pub bot_respawn_at: Option<Instant>,
    pub simulated_msec: u64,
    frames: Vec<Option<SentFrame>>,
    pub last_heard: Instant,
    /// Bytes per second the client asked for.
    pub rate: f64,
    pub update_interval: Duration,
    heard_since_send: bool,
    sent_at: Vec<Option<Instant>>,
    ping: Option<Duration>,
    last_sent: Instant,
    clear_time: Instant,
}

impl Client {
    pub fn new(
        addr: SocketAddr,
        user_id: i32,
        name: String,
        userinfo: Vec<u8>,
        now: Instant,
    ) -> Self {
        Self::create(Some(addr), user_id, name, userinfo, now)
    }

    pub fn new_bot(user_id: i32, name: String, now: Instant) -> Self {
        let userinfo = info::set(b"", b"name", name.as_bytes());
        let mut bot = Self::create(None, user_id, name, userinfo, now);
        bot.stage = Stage::InGame;
        bot.in_game_since = Some(now);
        bot
    }

    fn create(
        addr: Option<SocketAddr>,
        user_id: i32,
        name: String,
        userinfo: Vec<u8>,
        now: Instant,
    ) -> Self {
        let mut client = Self {
            addr,
            user_id,
            name,
            userinfo: Vec::new(),
            netchan: Netchan::new(),
            state: State::Connected,
            stage: Stage::Connected,
            player: PlayerState::spawned([0.0; 3], [0.0; 3]),
            anim: Animation::default(),
            game: Default::default(),
            pending_setangle: false,
            last_chat: None,
            lerp_msec: 0,
            pending_name: None,
            blind: Blind::default(),
            weapons: Default::default(),
            hud: Default::default(),
            events: Vec::new(),
            unreliable: Vec::new(),
            last_command: None,
            last_move_sequence: None,
            delta_sequence: None,
            in_game_since: None,
            bot_respawn_at: None,
            simulated_msec: 0,
            frames: vec![None; FRAME_BACKUP],
            last_heard: now,
            rate: DEFAULT_RATE,
            update_interval: Duration::from_secs_f64(1.0 / DEFAULT_UPDATE_RATE),
            heard_since_send: false,
            sent_at: vec![None; FRAME_BACKUP],
            ping: None,
            last_sent: now,
            clear_time: now,
        };
        client.set_userinfo(userinfo);
        client
    }

    pub fn is_bot(&self) -> bool {
        self.addr.is_none()
    }

    pub fn receives_game_packets(&self) -> bool {
        self.stage == Stage::InGame && !self.is_bot()
    }

    pub fn set_userinfo(&mut self, userinfo: Vec<u8>) {
        let number = |key: &[u8], default: f64, (lo, hi): (f64, f64)| {
            info::get(&userinfo, key)
                .and_then(|v| std::str::from_utf8(v).ok()?.trim().parse::<f64>().ok())
                .filter(|v| v.is_finite() && *v > 0.0)
                .map_or(default, |v| v.clamp(lo, hi))
        };
        self.rate = number(b"rate", DEFAULT_RATE, RATE_RANGE);
        let update_rate = number(b"cl_updaterate", DEFAULT_UPDATE_RATE, UPDATE_RATE_RANGE);
        self.update_interval = Duration::from_secs_f64(1.0 / update_rate);
        // The server picks the player model, as the game does.
        let model = if self.game.model.is_empty() {
            DEFAULT_MODEL
        } else {
            self.game.model
        };
        self.userinfo = info::set(&userinfo, b"model", model.as_bytes());
    }

    pub fn heard(&mut self, now: Instant) {
        self.last_heard = now;
        self.heard_since_send = true;
    }

    pub fn timed_out(&self, now: Instant) -> bool {
        if self.is_bot() {
            return false;
        }
        let limit = match self.state {
            State::Connected => TIMEOUT,
            State::Disconnecting => DISCONNECT_GRACE,
        };
        now.duration_since(self.last_heard) > limit
    }

    /// Whether a packet should go out this frame. Until the client is in game
    /// we only send when there is something to deliver or acknowledge.
    pub fn wants_send(&self, now: Instant) -> bool {
        if now < self.clear_time {
            return false;
        }
        if self.stage == Stage::InGame {
            return now >= self.last_sent + self.update_interval;
        }
        if now < self.last_sent + SIGNON_INTERVAL {
            return false;
        }
        self.netchan.reliable_backlog() > 0
            || self.heard_since_send
            || now >= self.last_sent + KEEPALIVE
    }

    /// The acknowledged frame to delta from, if it is still in the history.
    pub fn delta_frame(&self) -> Option<&SentFrame> {
        let d = self.delta_sequence?;
        let frame = self.frames[usize::from(d) % FRAME_BACKUP].as_ref()?;
        let age = self
            .netchan
            .outgoing_sequence()
            .wrapping_sub(frame.sequence);
        (frame.sequence as u8 == d && age < FRAME_BACKUP as u32).then_some(frame)
    }

    /// Records the frame going out in the next [`Client::transmit`].
    pub fn remember_frame(&mut self, mut frame: SentFrame) {
        frame.sequence = self.netchan.outgoing_sequence();
        let slot = frame.sequence as usize % FRAME_BACKUP;
        self.frames[slot] = Some(frame);
    }

    pub fn forget_frames(&mut self) {
        self.frames.fill(None);
    }

    /// Updates the round-trip estimate from the acknowledgement just received.
    pub fn update_ping(&mut self, now: Instant) {
        let ack = self.netchan.incoming_acknowledged() as usize % FRAME_BACKUP;
        let Some(sent) = self.sent_at[ack].take() else {
            return;
        };
        let sample = now.duration_since(sent);
        self.ping = Some(match self.ping {
            Some(p) => (p * 7 + sample) / 8,
            None => sample,
        });
    }

    pub fn ping(&self) -> Duration {
        self.ping.unwrap_or_default()
    }

    pub fn ping_ms(&self) -> u32 {
        self.ping.map_or(0, |p| p.as_millis() as u32)
    }

    pub fn transmit(&mut self, unreliable: &[u8], now: Instant) -> Vec<u8> {
        let slot = self.netchan.outgoing_sequence() as usize % FRAME_BACKUP;
        self.sent_at[slot] = Some(now);
        let packet = self.netchan.transmit(unreliable);
        let cost = Duration::from_secs_f64((packet.len() + UDP_OVERHEAD) as f64 / self.rate);
        self.clear_time = self.clear_time.max(now) + cost;
        self.last_sent = now;
        self.heard_since_send = false;
        packet
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client(userinfo: &[u8]) -> Client {
        Client::new(
            "127.0.0.1:27005".parse().unwrap(),
            1,
            "a".into(),
            userinfo.to_vec(),
            Instant::now(),
        )
    }

    #[test]
    fn userinfo_rates_are_clamped() {
        let c = client(br"\name\a\rate\999999\cl_updaterate\5");
        assert_eq!(c.rate, RATE_RANGE.1);
        assert_eq!(
            c.update_interval,
            Duration::from_secs_f64(1.0 / UPDATE_RATE_RANGE.0)
        );
        let c = client(br"\name\a\rate\junk");
        assert_eq!(c.rate, DEFAULT_RATE);
    }

    #[test]
    fn rate_limits_sending() {
        let mut c = client(br"\name\a\rate\1000");
        let t0 = Instant::now() + KEEPALIVE;
        c.netchan.queue_reliable(&[0u8; 500]);
        assert!(c.wants_send(t0));
        c.transmit(&[], t0);
        c.netchan.queue_reliable(&[0u8; 10]);
        assert!(
            !c.wants_send(t0 + Duration::from_millis(100)),
            "500 bytes at 1000 B/s need ~0.5s"
        );
        assert!(c.wants_send(t0 + Duration::from_millis(600)));
    }
}

/// The last flashbang fade, so a second flash stacks on it.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Blind {
    pub start: f32,
    pub hold: f32,
    pub fade: f32,
    pub alpha: u8,
}
