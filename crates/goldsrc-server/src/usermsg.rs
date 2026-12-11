//! Game ("user") messages: an id from the registered table, then the payload,
//! preceded by a length byte when the message has no fixed size.

use crate::game::Team;
use crate::signon::USER_MESSAGES;

const FIRST_ID: u8 = 64;

pub struct UserMsg {
    id: u8,
    fixed: Option<usize>,
    payload: Vec<u8>,
}

impl UserMsg {
    /// Panics on a name that is not registered; the table is static.
    pub fn new(name: &str) -> Self {
        let (index, &(_, size)) = USER_MESSAGES
            .iter()
            .enumerate()
            .find(|(_, (n, _))| *n == name)
            .unwrap_or_else(|| panic!("unregistered user message {name}"));
        Self {
            id: FIRST_ID + index as u8,
            fixed: usize::try_from(size).ok(),
            payload: Vec::new(),
        }
    }

    pub fn byte(mut self, v: u8) -> Self {
        self.payload.push(v);
        self
    }

    pub fn char(self, v: i8) -> Self {
        self.byte(v as u8)
    }

    pub fn short(mut self, v: i16) -> Self {
        self.payload.extend(v.to_le_bytes());
        self
    }

    pub fn long(mut self, v: i32) -> Self {
        self.payload.extend(v.to_le_bytes());
        self
    }

    /// Coordinates go as 1/8-unit shorts.
    pub fn coord(self, v: f32) -> Self {
        self.short((v * 8.0) as i16)
    }

    pub fn string(mut self, s: impl AsRef<[u8]>) -> Self {
        self.payload
            .extend(s.as_ref().iter().copied().filter(|&b| b != 0 && b != 0xFF));
        self.payload.push(0);
        self
    }

    pub fn finish(self) -> Vec<u8> {
        let mut out = vec![self.id];
        match self.fixed {
            Some(size) => {
                debug_assert_eq!(self.payload.len(), size, "fixed-size message");
                out.extend(self.payload);
            }
            None => {
                out.push(self.payload.len().min(255) as u8);
                out.extend(self.payload.into_iter().take(255));
            }
        }
        out
    }
}

/// `TextMsg` destinations.
#[derive(Debug, Clone, Copy)]
pub enum Print {
    Notify = 1,
    Console = 2,
    Talk = 3,
    Center = 4,
    Radio = 5,
}

pub fn text_msg(dest: Print, text: &str, params: &[&str]) -> Vec<u8> {
    params
        .iter()
        .take(4)
        .fold(
            UserMsg::new("TextMsg").byte(dest as u8).string(text),
            |m, p| m.string(p),
        )
        .finish()
}

/// A chat line; `sender` is a player slot + 1, or 0 for the server.
pub fn say_text(sender: u8, text: &str) -> Vec<u8> {
    UserMsg::new("SayText").byte(sender).string(text).finish()
}

/// A player's chat line through a localised format such as `#Cstrike_Chat_All`;
/// the client fills in the sender's name.
pub fn chat(sender: usize, format: &str, text: &str) -> Vec<u8> {
    UserMsg::new("SayText")
        .byte(sender as u8 + 1)
        .string(format)
        .string("")
        .string(format!("{text}\n"))
        .finish()
}

pub fn vgui_menu(id: u8, keys: u16) -> Vec<u8> {
    UserMsg::new("VGUIMenu")
        .byte(id)
        .short(keys as i16)
        .char(-1)
        .byte(0)
        .string(" ")
        .finish()
}

pub fn byte_msg(name: &str, v: u8) -> Vec<u8> {
    UserMsg::new(name).byte(v).finish()
}

pub fn spectator(slot: usize, on: bool) -> Vec<u8> {
    UserMsg::new("Spectator")
        .byte(slot as u8 + 1)
        .byte(u8::from(on))
        .finish()
}

pub fn force_cam(force_camera: bool, force_chase: bool, fade: bool) -> Vec<u8> {
    UserMsg::new("ForceCam")
        .byte(u8::from(force_camera))
        .byte(u8::from(force_chase))
        .byte(u8::from(fade))
        .finish()
}

pub fn team_info(slot: usize, team: Team) -> Vec<u8> {
    UserMsg::new("TeamInfo")
        .byte(slot as u8 + 1)
        .string(team.wire_name())
        .finish()
}

pub fn score_info(slot: usize, frags: i32, deaths: i32, team: Team) -> Vec<u8> {
    UserMsg::new("ScoreInfo")
        .byte(slot as u8 + 1)
        .short(frags as i16)
        .short(deaths as i16)
        .short(0)
        .short(if team == Team::Spectator {
            0
        } else {
            team.score_id()
        })
        .finish()
}

pub const ATTRIB_DEAD: u8 = 1;
pub const ATTRIB_BOMB: u8 = 2;

pub fn score_attrib(slot: usize, flags: u8) -> Vec<u8> {
    UserMsg::new("ScoreAttrib")
        .byte(slot as u8 + 1)
        .byte(flags)
        .finish()
}

pub fn team_score(team: Team, score: i32) -> Vec<u8> {
    UserMsg::new("TeamScore")
        .string(team.wire_name())
        .short(score as i16)
        .finish()
}

pub fn money(amount: i32, flash: bool) -> Vec<u8> {
    UserMsg::new("Money")
        .long(amount.clamp(0, 16000))
        .byte(u8::from(flash))
        .finish()
}

pub fn round_time(seconds: f32) -> Vec<u8> {
    UserMsg::new("RoundTime")
        .short(seconds.max(0.0).round() as i16)
        .finish()
}

pub fn health(hp: f32) -> Vec<u8> {
    UserMsg::new("Health")
        .byte(hp.clamp(0.0, 255.0) as u8)
        .finish()
}

/// The message of the day, split into chunks the client reassembles.
pub fn motd(text: &str) -> Vec<u8> {
    const CHUNK: usize = 60;
    let bytes: Vec<u8> = text
        .bytes()
        .filter(|&b| b != 0 && b != 0xFF)
        .take(1536)
        .collect();
    let chunks: Vec<&[u8]> = if bytes.is_empty() {
        vec![&[][..]]
    } else {
        bytes.chunks(CHUNK).collect()
    };
    let last = chunks.len() - 1;
    chunks
        .iter()
        .enumerate()
        .flat_map(|(i, c)| {
            UserMsg::new("MOTD")
                .byte(u8::from(i == last))
                .string(c)
                .finish()
        })
        .collect()
}

pub fn server_name(name: &str) -> Vec<u8> {
    UserMsg::new("ServerName").string(name).finish()
}

/// Damage indicator: armor and health lost, damage type bits, where it came from.
pub fn damage(armor: u8, health: u8, bits: i32, from: [f32; 3]) -> Vec<u8> {
    UserMsg::new("Damage")
        .byte(armor)
        .byte(health)
        .long(bits)
        .coord(from[0])
        .coord(from[1])
        .coord(from[2])
        .finish()
}

pub fn battery(armor: i32) -> Vec<u8> {
    UserMsg::new("Battery").short(armor as i16).finish()
}

pub fn cur_weapon(active: bool, id: u8, clip: i32) -> Vec<u8> {
    UserMsg::new("CurWeapon")
        .byte(u8::from(active))
        .byte(id)
        .byte(clip.clamp(-1, 254) as i8 as u8)
        .finish()
}

pub fn ammo_x(ammo: u8, amount: i32) -> Vec<u8> {
    UserMsg::new("AmmoX")
        .byte(ammo)
        .byte(amount.clamp(0, 255) as u8)
        .finish()
}

pub fn empty(name: &str) -> Vec<u8> {
    UserMsg::new(name).finish()
}

/// A numbered text menu; `keys` has bit N set when key N+1 is valid (bit 9 = key 0).
pub fn show_menu(keys: u16, text: &str) -> Vec<u8> {
    UserMsg::new("ShowMenu")
        .short(keys as i16)
        .char(-1)
        .byte(0)
        .string(text)
        .finish()
}

pub fn status_icon(show: bool, sprite: &str, rgb: [u8; 3]) -> Vec<u8> {
    let m = UserMsg::new("StatusIcon")
        .byte(u8::from(show))
        .string(sprite);
    if show {
        m.byte(rgb[0]).byte(rgb[1]).byte(rgb[2]).finish()
    } else {
        m.finish()
    }
}

pub fn send_audio(sender: u8, sound: &str, pitch: i16) -> Vec<u8> {
    UserMsg::new("SendAudio")
        .byte(sender)
        .string(sound)
        .short(pitch)
        .finish()
}

pub fn death_msg(killer: Option<usize>, victim: usize, headshot: bool, weapon: &str) -> Vec<u8> {
    UserMsg::new("DeathMsg")
        .byte(killer.map_or(0, |k| k as u8 + 1))
        .byte(victim as u8 + 1)
        .byte(u8::from(headshot))
        .string(weapon)
        .finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variable_and_fixed_sizes() {
        let m = UserMsg::new("SayText").byte(0).string("hi").finish();
        assert_eq!(m, [64 + 12, 4, 0, b'h', b'i', 0]);
        let m = UserMsg::new("Health").byte(100).finish();
        assert_eq!(m, [64 + 6, 100]);
    }
}
