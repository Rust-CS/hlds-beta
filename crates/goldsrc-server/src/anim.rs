//! Player animation: which sequences a player model shows and how its frame advances.

use std::path::Path;

use goldsrc_physics::PlayerState;
use goldsrc_physics::movement::FL_DUCKING;

/// Model every player wears until teams exist.
pub const DEFAULT_MODEL: &str = "gign";

const STUDIO_LOOPING: u32 = 1;
const SEQ_DESC_SIZE: usize = 176;
/// Above this ground speed the legs run instead of walk.
const RUN_SPEED: f32 = 135.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Sequence {
    pub name: String,
    pub fps: f32,
    pub frames: u32,
    pub looping: bool,
}

/// Reads the sequence table of a studio model (`.mdl`, version 10).
pub fn read_sequences(data: &[u8]) -> Option<Vec<Sequence>> {
    let i32_at = |o: usize| Some(i32::from_le_bytes(data.get(o..o + 4)?.try_into().ok()?));
    if data.get(..4)? != b"IDST" || i32_at(4)? != 10 {
        return None;
    }
    let count = usize::try_from(i32_at(164)?).ok()?;
    let start = usize::try_from(i32_at(168)?).ok()?;
    (0..count)
        .map(|i| {
            let o = start + i * SEQ_DESC_SIZE;
            let label = data.get(o..o + 32)?;
            let name = label.split(|&b| b == 0).next()?;
            Some(Sequence {
                name: String::from_utf8_lossy(name).into_owned(),
                fps: f32::from_bits(i32_at(o + 32)? as u32),
                looping: i32_at(o + 36)? as u32 & STUDIO_LOOPING != 0,
                frames: i32_at(o + 56)?.max(1) as u32,
            })
        })
        .collect()
}

#[derive(Debug, Clone, Default)]
pub struct PlayerAnims {
    sequences: Vec<Sequence>,
    idle: i32,
    walk: i32,
    run: i32,
    crouch_idle: i32,
    crouch_walk: i32,
    jump: i32,
    swim: i32,
    tread_water: i32,
    aim: i32,
    crouch_aim: i32,
}

impl PlayerAnims {
    /// Without the model every sequence is 0 and nothing animates.
    pub fn load(game_dir: &Path) -> Self {
        let path = game_dir
            .join("models/player")
            .join(DEFAULT_MODEL)
            .join(format!("{DEFAULT_MODEL}.mdl"));
        std::fs::read(path)
            .ok()
            .and_then(|d| read_sequences(&d))
            .map(Self::from_sequences)
            .unwrap_or_default()
    }

    pub fn from_sequences(sequences: Vec<Sequence>) -> Self {
        let find = |name: &str| {
            sequences
                .iter()
                .position(|s| s.name.eq_ignore_ascii_case(name))
                .unwrap_or(0) as i32
        };
        Self {
            idle: find("idle1"),
            walk: find("walk"),
            run: find("run"),
            crouch_idle: find("crouch_idle"),
            crouch_walk: find("crouchrun"),
            jump: find("jump"),
            swim: find("swim"),
            tread_water: find("treadwater"),
            aim: find("ref_aim_knife"),
            crouch_aim: find("crouch_aim_knife"),
            sequences,
        }
    }

    /// `(sequence, gaitsequence)` for the player's current movement.
    pub fn choose(&self, p: &PlayerState) -> (i32, i32) {
        let speed = p.velocity[0].hypot(p.velocity[1]);
        let ducked = p.flags & FL_DUCKING != 0;
        let upper = if ducked { self.crouch_aim } else { self.aim };
        let gait = if p.waterlevel >= 2 {
            if speed > 0.0 {
                self.swim
            } else {
                self.tread_water
            }
        } else if !p.on_ground() {
            self.jump
        } else if ducked {
            if speed > 0.0 {
                self.crouch_walk
            } else {
                self.crouch_idle
            }
        } else if speed > RUN_SPEED {
            self.run
        } else if speed > 0.0 {
            self.walk
        } else {
            self.idle
        };
        (upper, gait)
    }

    fn aim_sequence(&self, ext: &str, ducked: bool) -> Option<i32> {
        let name = if ducked {
            format!("crouch_aim_{ext}")
        } else {
            format!("ref_aim_{ext}")
        };
        self.sequences
            .iter()
            .position(|s| s.name.eq_ignore_ascii_case(&name))
            .map(|i| i as i32)
    }

    fn sequence(&self, index: i32) -> Option<&Sequence> {
        self.sequences.get(usize::try_from(index).ok()?)
    }
}

/// The upper-body sequence and its frame, advanced on the server like
/// `pev->frame` (0..256 over the whole sequence).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Animation {
    pub sequence: i32,
    pub gait: i32,
    pub frame: f32,
}

impl Animation {
    /// `ext` is the weapon's animation family (`ak47`, `onehanded`, ...).
    pub fn advance(&mut self, anims: &PlayerAnims, player: &PlayerState, ext: &str, dt: f32) {
        let (mut sequence, gait) = anims.choose(player);
        if ext != "knife"
            && let Some(aim) = anims.aim_sequence(ext, player.flags & FL_DUCKING != 0)
        {
            sequence = aim;
        }
        self.gait = gait;
        if sequence != self.sequence {
            self.sequence = sequence;
            self.frame = 0.0;
            return;
        }
        let Some(seq) = anims.sequence(sequence) else {
            return;
        };
        let rate = if seq.frames > 1 {
            seq.fps * 256.0 / (seq.frames - 1) as f32
        } else {
            256.0
        };
        self.frame += dt * rate;
        if self.frame >= 256.0 {
            self.frame = if seq.looping {
                self.frame % 256.0
            } else {
                255.0
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use goldsrc_physics::movement::FL_ONGROUND;

    fn seq(name: &str, frames: u32, looping: bool) -> Sequence {
        Sequence {
            name: name.into(),
            fps: 10.0,
            frames,
            looping,
        }
    }

    fn mdl(seqs: &[Sequence]) -> Vec<u8> {
        let start = 200;
        let mut d = vec![0u8; start + seqs.len() * SEQ_DESC_SIZE];
        d[..4].copy_from_slice(b"IDST");
        d[4..8].copy_from_slice(&10i32.to_le_bytes());
        d[164..168].copy_from_slice(&(seqs.len() as i32).to_le_bytes());
        d[168..172].copy_from_slice(&(start as i32).to_le_bytes());
        for (i, s) in seqs.iter().enumerate() {
            let o = start + i * SEQ_DESC_SIZE;
            d[o..o + s.name.len()].copy_from_slice(s.name.as_bytes());
            d[o + 32..o + 36].copy_from_slice(&s.fps.to_le_bytes());
            d[o + 36..o + 40].copy_from_slice(&u32::from(s.looping).to_le_bytes());
            d[o + 56..o + 60].copy_from_slice(&s.frames.to_le_bytes());
        }
        d
    }

    #[test]
    fn reads_sequence_table() {
        let seqs = vec![seq("dummy", 2, false), seq("walk", 33, true)];
        assert_eq!(read_sequences(&mdl(&seqs)), Some(seqs));
        assert_eq!(read_sequences(b"IDSQ"), None);
    }

    #[test]
    fn gait_follows_movement() {
        let anims = PlayerAnims::from_sequences(
            [
                "dummy",
                "idle1",
                "walk",
                "run",
                "crouch_idle",
                "crouchrun",
                "jump",
            ]
            .map(|n| seq(n, 11, true))
            .into(),
        );
        let mut p = PlayerState::spawned([0.0; 3], [0.0; 3]);
        p.flags |= FL_ONGROUND;
        assert_eq!(anims.choose(&p).1, 1);
        p.velocity = [100.0, 0.0, 0.0];
        assert_eq!(anims.choose(&p).1, 2);
        p.velocity = [250.0, 0.0, 0.0];
        assert_eq!(anims.choose(&p).1, 3);
        p.flags |= FL_DUCKING;
        assert_eq!(anims.choose(&p).1, 5);
        p.flags &= !FL_ONGROUND;
        assert_eq!(anims.choose(&p).1, 6);
    }

    #[test]
    fn frame_loops() {
        let anims = PlayerAnims::from_sequences(vec![seq("ref_aim_knife", 11, true)]);
        let p = PlayerState::spawned([0.0; 3], [0.0; 3]);
        let mut a = Animation::default();
        a.advance(&anims, &p, "knife", 0.5);
        assert_eq!(a.frame, 128.0);
        a.advance(&anims, &p, "knife", 0.75);
        assert_eq!(a.frame, 64.0);
    }
}
