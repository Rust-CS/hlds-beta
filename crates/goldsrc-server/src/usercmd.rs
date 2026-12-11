use goldsrc_delta::{BitReader, DeltaDescription, Record, decode};
use goldsrc_proto::munge;

/// Most commands one `clc_move` may carry (backup + new).
const MAX_COMMANDS: usize = 62;
/// Beyond this many lost packets nothing is replayed.
const MAX_REPLAYED_DROPS: u32 = 24;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct UserCmd {
    pub lerp_msec: i16,
    pub msec: u8,
    pub view_angles: [f32; 3],
    pub forward_move: f32,
    pub side_move: f32,
    pub up_move: f32,
    pub light_level: u8,
    pub buttons: u16,
    pub impulse: u8,
}

impl UserCmd {
    pub fn to_physics(&self) -> goldsrc_physics::Command {
        goldsrc_physics::Command {
            msec: self.msec,
            view_angles: self.view_angles,
            forward_move: self.forward_move,
            side_move: self.side_move,
            up_move: self.up_move,
            buttons: self.buttons,
            impulse: self.impulse,
        }
    }

    fn from_record(desc: &DeltaDescription, r: &Record) -> Self {
        let f = |name: &str| r.get_named(desc, name).map_or(0.0, |v| v.as_f32());
        let i = |name: &str| r.get_named(desc, name).map_or(0, |v| v.as_i32());
        Self {
            lerp_msec: i("lerp_msec") as i16,
            msec: i("msec") as u8,
            view_angles: [f("viewangles[0]"), f("viewangles[1]"), f("viewangles[2]")]
                .map(normalize_angle),
            forward_move: f("forwardmove"),
            side_move: f("sidemove"),
            up_move: f("upmove"),
            light_level: i("lightlevel") as u8,
            buttons: i("buttons") as u16,
            impulse: i("impulse") as u8,
        }
    }
}

/// Maps an angle in [0, 360) to (-180, 180], as the engine does after reading a command.
fn normalize_angle(a: f32) -> f32 {
    if a > 180.0 {
        a - 360.0
    } else if a < -180.0 {
        a + 360.0
    } else {
        a
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MoveMessage {
    pub packet_loss: u8,
    pub voice_loopback: bool,
    /// Commands the client already sent before, repeated in case they were lost.
    pub backup: Vec<UserCmd>,
    /// New commands, oldest first.
    pub new: Vec<UserCmd>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveError {
    Truncated,
    TooManyCommands,
    BadDelta,
}

/// `data` is the munged block after the checksum; `sequence` is the netchan
/// sequence of the packet that carried it.
pub fn parse_move(
    desc: &DeltaDescription,
    data: &[u8],
    sequence: u32,
) -> Result<MoveMessage, MoveError> {
    let mut data = data.to_vec();
    munge::unmunge_with(&munge::MOVE, &mut data, sequence);

    let [loss, backup, new, ref rest @ ..] = data[..] else {
        return Err(MoveError::Truncated);
    };
    let (backup, new) = (backup as usize, new as usize);
    if backup + new > MAX_COMMANDS {
        return Err(MoveError::TooManyCommands);
    }

    let mut commands = Vec::with_capacity(backup + new);
    let mut previous = Record::zeroed(desc);
    let mut offset = 0;
    for _ in 0..backup + new {
        let mut r = BitReader::new(rest.get(offset..).ok_or(MoveError::Truncated)?);
        let record = decode(desc, &previous, &mut r).map_err(|_| MoveError::BadDelta)?;
        offset += r.finish().map_err(|_| MoveError::Truncated)?;
        commands.push(UserCmd::from_record(desc, &record));
        previous = record;
    }
    let new_cmds = commands.split_off(backup);

    Ok(MoveMessage {
        packet_loss: loss & 0x7F,
        voice_loopback: loss & 0x80 != 0,
        backup: commands,
        new: new_cmds,
    })
}

impl MoveMessage {
    /// Commands to simulate, oldest first: for `dropped` lost packets, the
    /// matching backup commands, padded with `last` when the backup is too short.
    pub fn commands_to_run(&self, dropped: u32, last: Option<UserCmd>) -> Vec<UserCmd> {
        let mut out = Vec::new();
        if dropped < MAX_REPLAYED_DROPS {
            let dropped = dropped as usize;
            if let Some(last) = last {
                out.extend(std::iter::repeat_n(
                    last,
                    dropped.saturating_sub(self.backup.len()),
                ));
            }
            out.extend_from_slice(&self.backup[self.backup.len().saturating_sub(dropped)..]);
        }
        out.extend_from_slice(&self.new);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use goldsrc_delta::{BitWriter, DeltaFile, Value, encode};

    const DESC: &str = r#"
usercmd_t none
{
    DEFINE_DELTA( msec, DT_BYTE, 8, 1.0 ),
    DEFINE_DELTA( viewangles[1], DT_ANGLE, 16, 1.0 ),
    DEFINE_DELTA( forwardmove, DT_SIGNED | DT_FLOAT, 12, 1.0 ),
}
"#;

    #[test]
    fn decodes_munged_commands_in_order() {
        let file = DeltaFile::parse(DESC).unwrap();
        let desc = file.get("usercmd_t").unwrap();

        let mut cmds = Vec::new();
        for (msec, fwd) in [(10, 250.0), (11, -250.0), (12, 0.0)] {
            let mut r = Record::zeroed(desc);
            r.set_named(desc, "msec", Value::Int(msec));
            r.set_named(desc, "viewangles[1]", Value::Float(90.0));
            r.set_named(desc, "forwardmove", Value::Float(fwd));
            cmds.push(r);
        }

        let mut data = vec![0x85, 1, 2];
        let mut previous = Record::zeroed(desc);
        for cmd in &cmds {
            let mut w = BitWriter::new();
            encode(desc, &previous, cmd, &mut w, true);
            data.extend(w.finish());
            previous = cmd.clone();
        }
        munge::munge_with(&munge::MOVE, &mut data, 0x1234);

        let parsed = parse_move(desc, &data, 0x1234).unwrap();
        assert_eq!(parsed.packet_loss, 5);
        assert!(parsed.voice_loopback);
        assert_eq!(parsed.backup.len(), 1);
        assert_eq!(parsed.backup[0].msec, 10);
        assert_eq!(
            parsed.new.iter().map(|c| c.msec).collect::<Vec<_>>(),
            [11, 12]
        );
        assert_eq!(parsed.new[0].forward_move, -250.0);
        assert!((parsed.new[1].view_angles[1] - 90.0).abs() < 0.01);
    }

    #[test]
    fn angles_are_signed() {
        assert_eq!(normalize_angle(341.5), 341.5 - 360.0);
        assert_eq!(normalize_angle(180.0), 180.0);
        assert_eq!(normalize_angle(90.0), 90.0);
    }

    #[test]
    fn replays_dropped_commands() {
        let cmd = |msec| UserCmd {
            msec,
            ..UserCmd::default()
        };
        let msg = MoveMessage {
            packet_loss: 0,
            voice_loopback: false,
            backup: vec![cmd(1), cmd(2)],
            new: vec![cmd(3)],
        };
        let msecs = |v: Vec<UserCmd>| v.iter().map(|c| c.msec).collect::<Vec<_>>();
        assert_eq!(msecs(msg.commands_to_run(0, Some(cmd(9)))), [3]);
        assert_eq!(msecs(msg.commands_to_run(1, Some(cmd(9)))), [2, 3]);
        assert_eq!(msecs(msg.commands_to_run(4, Some(cmd(9)))), [9, 9, 1, 2, 3]);
        assert_eq!(msecs(msg.commands_to_run(30, Some(cmd(9)))), [3]);
    }

    #[test]
    fn rejects_bad_input() {
        let file = DeltaFile::parse(DESC).unwrap();
        let desc = file.get("usercmd_t").unwrap();
        assert_eq!(parse_move(desc, &[1, 2], 0), Err(MoveError::Truncated));
        let mut data = vec![0, 40, 40, 0, 0, 0];
        munge::munge_with(&munge::MOVE, &mut data, 3);
        assert_eq!(parse_move(desc, &data, 3), Err(MoveError::TooManyCommands));
    }
}
