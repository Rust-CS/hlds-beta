use std::net::SocketAddr;

use goldsrc_proto::info;
use goldsrc_proto::oob::ConnectRequest;
use goldsrc_proto::{EXTENDED_PROTOCOL_VERSION, protocol_for_slots};

use crate::challenge::Challenges;
use crate::config::Config;

const MAX_NAME_LEN: usize = 31;
const MAX_TICKET_LEN: usize = 1023;
const MAX_PROTINFO_LEN: usize = 1023;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Admitted {
    pub name: String,
    pub userinfo: Vec<u8>,
    /// Not verified yet: that needs a Steam game server session.
    pub steam_ticket: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    Reason(String),
    BadPassword,
}

fn refuse<T>(reason: impl Into<String>) -> Result<T, Refusal> {
    let mut reason = reason.into();
    reason.push('\n');
    Err(Refusal::Reason(reason))
}

pub fn admit(
    req: &ConnectRequest<'_>,
    from: SocketAddr,
    challenges: &Challenges,
    cfg: &Config,
) -> Result<Admitted, Refusal> {
    if req.argc < 5 {
        return refuse("Malformed connect request.");
    }
    let required_protocol = protocol_for_slots(cfg.server.max_players);
    if required_protocol == EXTENDED_PROTOCOL_VERSION && req.protocol != required_protocol {
        return refuse(format!(
            "This server requires a GoldRust client with extended protocol {required_protocol} ({} player slots).",
            cfg.server.max_players
        ));
    }
    match req.protocol.cmp(&required_protocol) {
        std::cmp::Ordering::Less => {
            return refuse(format!(
                "Your client uses protocol {}, this server requires {required_protocol}. Please update your game.",
                req.protocol
            ));
        }
        std::cmp::Ordering::Greater => {
            return refuse(format!(
                "Your client uses protocol {}, newer than this server ({required_protocol}).",
                req.protocol
            ));
        }
        std::cmp::Ordering::Equal => {}
    }
    if !challenges.verify(from.ip(), req.challenge) {
        return refuse("Challenge mismatch, please reconnect.");
    }

    let protinfo = req.protinfo.as_slice();
    if info::validate(protinfo, MAX_PROTINFO_LEN).is_err() {
        return refuse("Malformed protocol info.");
    }
    let auth = info::get(protinfo, b"prot").map(goldsrc_proto::text::atoi);
    match auth {
        Some(3) => {}
        Some(2) => return refuse("HLTV proxies are not supported yet."),
        _ => return refuse("Unsupported authentication method."),
    }
    if info::get(protinfo, b"raw") != Some(b"steam") {
        return refuse("Expected a Steam authentication ticket.");
    }
    if info::get(protinfo, b"cdkey").map_or(0, <[u8]>::len) != 32 {
        return refuse("Malformed CD key hash.");
    }

    let userinfo = req.userinfo.as_slice();
    if info::validate(userinfo, info::MAX_INFO_LEN).is_err() {
        return refuse("Malformed userinfo.");
    }
    let expected = &cfg.server.password;
    if !expected.is_empty()
        && !from.ip().is_loopback()
        && info::get(userinfo, b"password") != Some(expected.as_bytes())
    {
        return Err(Refusal::BadPassword);
    }

    if req.auth_blob.is_empty() || req.auth_blob.len() > MAX_TICKET_LEN {
        return refuse("Steam ticket is missing or too large.");
    }

    Ok(Admitted {
        name: sanitize_name(info::get(userinfo, b"name").unwrap_or_default()),
        userinfo: strip_password(userinfo),
        steam_ticket: req.auth_blob.to_vec(),
    })
}

fn sanitize_name(raw: &[u8]) -> String {
    let lossy = String::from_utf8_lossy(raw);
    let cleaned: String = lossy
        .chars()
        .map(|c| {
            if c.is_control() || c == '%' || c == '&' {
                ' '
            } else {
                c
            }
        })
        .collect();
    let mut name = cleaned.trim().trim_start_matches('#').trim().to_string();
    if name.len() > MAX_NAME_LEN {
        let cut = (0..=MAX_NAME_LEN)
            .rev()
            .find(|&i| name.is_char_boundary(i))
            .unwrap_or(0);
        name.truncate(cut);
    }
    if name.is_empty() {
        "unnamed".into()
    } else {
        name
    }
}

fn strip_password(userinfo: &[u8]) -> Vec<u8> {
    info::set(userinfo, b"password", b"")
}

#[cfg(test)]
mod tests {
    use super::*;
    use goldsrc_proto::PROTOCOL_VERSION;

    const ADDR: &str = "192.168.1.5:27005";

    fn request<'a>(challenge: i32, userinfo: &str, ticket: &'a [u8]) -> ConnectRequest<'a> {
        ConnectRequest {
            argc: 5,
            protocol: PROTOCOL_VERSION,
            challenge,
            protinfo: format!(r"\prot\3\unique\-1\raw\steam\cdkey\{}", "a".repeat(32)).into_bytes(),
            userinfo: userinfo.as_bytes().to_vec(),
            auth_blob: ticket,
        }
    }

    fn run(req: &ConnectRequest<'_>, cfg: &Config, ch: &Challenges) -> Result<Admitted, Refusal> {
        admit(req, ADDR.parse().unwrap(), ch, cfg)
    }

    #[test]
    fn admits_valid_client() {
        let ch = Challenges::new();
        let c = ch.for_ip(ADDR.parse::<SocketAddr>().unwrap().ip());
        let ok = run(
            &request(c, r"\name\  #Bob%\rate\25000", b"T"),
            &Config::default(),
            &ch,
        )
        .unwrap();
        assert_eq!(ok.name, "Bob");
        assert_eq!(ok.steam_ticket, b"T");
    }

    #[test]
    fn refuses_bad_challenge_and_protocol() {
        let ch = Challenges::new();
        let c = ch.for_ip(ADDR.parse::<SocketAddr>().unwrap().ip());
        let cfg = Config::default();
        assert!(
            matches!(run(&request(c ^ 1, r"\name\a", b"T"), &cfg, &ch), Err(Refusal::Reason(r)) if r.contains("Challenge"))
        );
        let mut old = request(c, r"\name\a", b"T");
        old.protocol = 47;
        assert!(matches!(run(&old, &cfg, &ch), Err(Refusal::Reason(r)) if r.contains("update")));
    }

    #[test]
    fn password_is_checked_and_stripped() {
        let ch = Challenges::new();
        let c = ch.for_ip(ADDR.parse::<SocketAddr>().unwrap().ip());
        let mut cfg = Config::default();
        cfg.server.password = "pw".into();
        assert_eq!(
            run(&request(c, r"\name\a", b"T"), &cfg, &ch),
            Err(Refusal::BadPassword)
        );
        let ok = run(&request(c, r"\name\a\password\pw", b"T"), &cfg, &ch).unwrap();
        assert_eq!(ok.userinfo, br"\name\a");
    }

    #[test]
    fn refuses_missing_ticket() {
        let ch = Challenges::new();
        let c = ch.for_ip(ADDR.parse::<SocketAddr>().unwrap().ip());
        assert!(run(&request(c, r"\name\a", b""), &Config::default(), &ch).is_err());
    }

    #[test]
    fn long_unicode_name_is_cut_on_char_boundary() {
        let name = sanitize_name("Ж".repeat(40).as_bytes());
        assert!(name.len() <= MAX_NAME_LEN);
        assert!(name.chars().all(|c| c == 'Ж'));
    }
}
