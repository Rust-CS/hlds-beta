//! Commands carried inside netchan payloads: `clc_*` from the client,
//! `svc_*` from the server.

use crate::bytes::{ByteReader, ByteWriter};

pub mod clc {
    pub const BAD: u8 = 0;
    pub const NOP: u8 = 1;
    pub const MOVE: u8 = 2;
    pub const STRINGCMD: u8 = 3;
    pub const DELTA: u8 = 4;
}

pub mod svc {
    pub const NOP: u8 = 1;
    pub const DISCONNECT: u8 = 2;
    pub const PRINT: u8 = 8;
    pub const STUFFTEXT: u8 = 9;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientCommand {
    StringCmd(Vec<u8>),
    /// `data` is still munged; it starts right after the checksum byte.
    Move {
        checksum: u8,
        data: Vec<u8>,
    },
    Delta(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseError {
    Truncated,
    UnknownCommand(u8),
}

/// Parses until the end of the payload. On error the commands parsed so far
/// are still returned, since a client may legitimately be ahead of us.
pub fn parse_client(payload: &[u8]) -> (Vec<ClientCommand>, Option<ParseError>) {
    let mut r = ByteReader::new(payload);
    let mut out = Vec::new();
    while let Some(op) = r.u8() {
        let cmd = match op {
            // Real servers skip opcode 0 too; some clients rely on it as padding.
            clc::BAD | clc::NOP => continue,
            clc::STRINGCMD => r.cstr().map(|s| ClientCommand::StringCmd(s.to_vec())),
            clc::MOVE => r.u8().and_then(|len| {
                let checksum = r.u8()?;
                let data = r.take(len as usize)?.to_vec();
                Some(ClientCommand::Move { checksum, data })
            }),
            clc::DELTA => r.u8().map(ClientCommand::Delta),
            other => return (out, Some(ParseError::UnknownCommand(other))),
        };
        match cmd {
            Some(c) => out.push(c),
            None => return (out, Some(ParseError::Truncated)),
        }
    }
    (out, None)
}

#[derive(Debug, Default)]
pub struct ServerMessage(ByteWriter);

impl ServerMessage {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn print(&mut self, text: &str) -> &mut Self {
        self.0.u8(svc::PRINT).cstr(text);
        self
    }

    pub fn stufftext(&mut self, command: &str) -> &mut Self {
        self.0.u8(svc::STUFFTEXT).cstr(command);
        self
    }

    pub fn disconnect(&mut self, reason: &str) -> &mut Self {
        self.0.u8(svc::DISCONNECT).cstr(reason);
        self
    }

    pub fn finish(self) -> Vec<u8> {
        self.0.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_mixed_client_payload() {
        let payload = b"\x01\x03new\0\x02\x02\xAA\xBB\xCC\x04\x07\x01\x01";
        let (cmds, err) = parse_client(payload);
        assert_eq!(err, None);
        assert_eq!(
            cmds,
            [
                ClientCommand::StringCmd(b"new".to_vec()),
                ClientCommand::Move {
                    checksum: 0xAA,
                    data: vec![0xBB, 0xCC]
                },
                ClientCommand::Delta(7)
            ]
        );
    }

    #[test]
    fn reports_unknown_and_truncated() {
        assert_eq!(
            parse_client(b"\x03a\0\x63").1,
            Some(ParseError::UnknownCommand(0x63))
        );
        assert_eq!(parse_client(b"\x03abc").1, Some(ParseError::Truncated));
    }

    #[test]
    fn zero_opcode_is_skipped() {
        let (cmds, err) = parse_client(b"\x03nclm\x0b\0\0\0\x03new\0");
        assert_eq!(err, None);
        assert_eq!(
            cmds.last(),
            Some(&ClientCommand::StringCmd(b"new".to_vec()))
        );
    }
}
