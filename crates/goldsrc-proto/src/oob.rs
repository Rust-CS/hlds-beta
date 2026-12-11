//! Connectionless datagrams: binary A2S queries and text commands
//! (`getchallenge`, `connect`) sharing the `FF FF FF FF` prefix.

use crate::OOB_MARKER;
use crate::bytes::{ByteReader, ByteWriter};
use crate::text::{atoi, tokenize};

const MAX_LINE: usize = 2047;

const A2S_INFO: u8 = b'T';
const A2S_PLAYER: u8 = b'U';
const A2S_RULES: u8 = b'V';
const A2S_INFO_PAYLOAD: &[u8] = b"Source Engine Query";

pub const NO_CHALLENGE: i32 = -1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request<'a> {
    Ping,
    GetChallenge { steam: bool },
    Connect(ConnectRequest<'a>),
    Info { challenge: Option<i32> },
    Players { challenge: i32 },
    Rules { challenge: i32 },
    Unknown(Vec<Vec<u8>>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectRequest<'a> {
    pub argc: usize,
    pub protocol: i32,
    pub challenge: i32,
    pub protinfo: Vec<u8>,
    pub userinfo: Vec<u8>,
    /// Steam ticket that follows the text line.
    pub auth_blob: &'a [u8],
}

/// `None` for session packets and truncated queries.
pub fn parse(packet: &[u8]) -> Option<Request<'_>> {
    let body = packet.strip_prefix(&OOB_MARKER)?;
    let mut r = ByteReader::new(body);

    match *body.first()? {
        A2S_INFO => {
            r.u8();
            if r.cstr()? != A2S_INFO_PAYLOAD {
                return None;
            }
            return Some(Request::Info { challenge: r.i32() });
        }
        A2S_PLAYER => {
            r.u8();
            return Some(Request::Players {
                challenge: r.i32()?,
            });
        }
        A2S_RULES => {
            r.u8();
            return Some(Request::Rules {
                challenge: r.i32()?,
            });
        }
        _ => {}
    }

    let mut args = tokenize(r.line(MAX_LINE));
    let arg = |args: &[Vec<u8>], i: usize| args.get(i).cloned().unwrap_or_default();
    let request = match args.first().map(Vec::as_slice) {
        Some(b"ping" | b"i") => Request::Ping,
        Some(b"getchallenge") => Request::GetChallenge {
            steam: args.len() == 2 && args[1].eq_ignore_ascii_case(b"steam"),
        },
        Some(b"connect") => Request::Connect(ConnectRequest {
            argc: args.len(),
            protocol: atoi(&arg(&args, 1)),
            challenge: atoi(&arg(&args, 2)),
            protinfo: arg(&args, 3),
            userinfo: arg(&args, 4),
            auth_blob: r.remaining(),
        }),
        _ => Request::Unknown(std::mem::take(&mut args)),
    };
    Some(request)
}

pub fn ping_reply() -> Vec<u8> {
    let mut w = ByteWriter::out_of_band();
    w.cstr(b"j");
    w.finish()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthScheme {
    Steam {
        server_steam_id: u64,
        secure: bool,
    },
    /// Only HLTV proxies still use this.
    HashedCdKey,
}

pub fn challenge_reply(challenge: i32, auth: AuthScheme) -> Vec<u8> {
    let line = match auth {
        AuthScheme::Steam {
            server_steam_id,
            secure,
        } => {
            format!(
                "A00000000 {challenge} 3 {server_steam_id} {}\n",
                secure as u8
            )
        }
        AuthScheme::HashedCdKey => format!("A00000000 {challenge} 2\n"),
    };
    let mut w = ByteWriter::out_of_band();
    w.cstr(line);
    w.finish()
}

pub fn reject(reason: &str) -> Vec<u8> {
    let mut w = ByteWriter::out_of_band();
    w.u8(b'9').cstr(reason);
    w.finish()
}

/// Makes the client prompt for a password.
pub fn reject_bad_password() -> Vec<u8> {
    let mut w = ByteWriter::out_of_band();
    w.u8(b'8').cstr(b"BADPASSWORD");
    w.finish()
}

pub fn accept(user_id: i32, client_addr: &str, vac_secure: bool, build: i32) -> Vec<u8> {
    let mut w = ByteWriter::out_of_band();
    w.cstr(format!(
        "B {user_id} \"{client_addr}\" {} {build}",
        vac_secure as u8
    ));
    w.finish()
}

pub fn query_challenge(challenge: i32) -> Vec<u8> {
    let mut w = ByteWriter::out_of_band();
    w.u8(b'A').i32(challenge);
    w.finish()
}

#[derive(Debug, Clone)]
pub struct ServerInfo {
    pub protocol: u8,
    pub name: String,
    pub map: String,
    pub folder: String,
    pub game: String,
    pub app_id: u16,
    pub players: u8,
    pub max_players: u8,
    pub bots: u8,
    pub password: bool,
    pub vac: bool,
    pub version: String,
    pub port: u16,
}

pub fn info_reply(info: &ServerInfo) -> Vec<u8> {
    const EDF_PORT: u8 = 0x80;
    const EDF_GAME_ID: u8 = 0x01;
    let environment = if cfg!(windows) { b'w' } else { b'l' };

    let mut w = ByteWriter::out_of_band();
    w.u8(b'I')
        .u8(info.protocol)
        .cstr(&info.name)
        .cstr(&info.map)
        .cstr(&info.folder)
        .cstr(&info.game)
        .u16(info.app_id)
        .u8(info.players)
        .u8(info.max_players)
        .u8(info.bots)
        .u8(b'd') // dedicated
        .u8(environment)
        .u8(info.password as u8)
        .u8(info.vac as u8)
        .cstr(&info.version)
        .u8(EDF_PORT | EDF_GAME_ID)
        .u16(info.port)
        .u64(u64::from(info.app_id));
    w.finish()
}

#[derive(Debug, Clone)]
pub struct PlayerRow {
    pub name: String,
    pub score: i32,
    pub seconds_connected: f32,
}

pub fn players_reply(players: &[PlayerRow]) -> Vec<u8> {
    let mut w = ByteWriter::out_of_band();
    w.u8(b'D').u8(players.len().min(255) as u8);
    for (index, p) in players.iter().take(255).enumerate() {
        w.u8(index as u8)
            .cstr(&p.name)
            .i32(p.score)
            .f32(p.seconds_connected);
    }
    w.finish()
}

pub fn rules_reply(rules: &[(String, String)]) -> Vec<u8> {
    let mut w = ByteWriter::out_of_band();
    w.u8(b'E').u16(rules.len().min(u16::MAX as usize) as u16);
    for (name, value) in rules {
        w.cstr(name).cstr(value);
    }
    w.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn oob(body: &[u8]) -> Vec<u8> {
        [&OOB_MARKER[..], body].concat()
    }

    #[test]
    fn rejects_session_packets() {
        assert_eq!(parse(b"\x01\x00\x00\x00hello"), None);
        assert_eq!(parse(b"\xFF\xFF"), None);
    }

    #[test]
    fn parses_ping_and_challenge() {
        assert_eq!(parse(&oob(b"ping\n")), Some(Request::Ping));
        assert_eq!(parse(&oob(b"i")), Some(Request::Ping));
        assert_eq!(
            parse(&oob(b"getchallenge steam\n")),
            Some(Request::GetChallenge { steam: true })
        );
        assert_eq!(
            parse(&oob(b"getchallenge\n")),
            Some(Request::GetChallenge { steam: false })
        );
    }

    #[test]
    fn parses_connect_with_ticket() {
        let pkt = oob(b"connect 48 777 \"\\prot\\3\" \"\\name\\Bob\"\n\x14\x00TICKET");
        let Some(Request::Connect(c)) = parse(&pkt) else {
            panic!("not a connect")
        };
        assert_eq!(c.argc, 5);
        assert_eq!(c.protocol, 48);
        assert_eq!(c.challenge, 777);
        assert_eq!(c.protinfo, b"\\prot\\3");
        assert_eq!(c.userinfo, b"\\name\\Bob");
        assert_eq!(c.auth_blob, b"\x14\x00TICKET");
    }

    #[test]
    fn parses_queries() {
        assert_eq!(
            parse(&oob(b"TSource Engine Query\0")),
            Some(Request::Info { challenge: None })
        );
        assert_eq!(
            parse(&oob(b"TSource Engine Query\0\x05\x00\x00\x00")),
            Some(Request::Info { challenge: Some(5) })
        );
        assert_eq!(
            parse(&oob(b"U\xFF\xFF\xFF\xFF")),
            Some(Request::Players {
                challenge: NO_CHALLENGE
            })
        );
        assert_eq!(parse(&oob(b"V")), None);
    }

    #[test]
    fn reply_formats() {
        assert_eq!(ping_reply(), oob(b"j\0"));
        assert_eq!(
            challenge_reply(
                42,
                AuthScheme::Steam {
                    server_steam_id: 0,
                    secure: false
                }
            ),
            oob(b"A00000000 42 3 0 0\n\0")
        );
        assert_eq!(reject("nope\n"), oob(b"9nope\n\0"));
        assert_eq!(
            accept(1, "1.2.3.4:27005", false, 9000),
            oob(b"B 1 \"1.2.3.4:27005\" 0 9000\0")
        );
        assert_eq!(query_challenge(1), oob(b"A\x01\x00\x00\x00"));
    }
}
