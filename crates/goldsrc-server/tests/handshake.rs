use std::net::{SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use goldsrc_proto::bytes::ByteReader;
use goldsrc_proto::messages::{clc, svc};
use goldsrc_proto::netchan::{EXTENDED_MAX_PACKET, Netchan};
use goldsrc_proto::{EXTENDED_PROTOCOL_VERSION, MAX_PLAYERS, PROTOCOL_VERSION};
use goldsrc_server::{Config, Server};

mod fixture;

struct Running {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            t.join().unwrap();
        }
    }
}

fn start(mut cfg: Config) -> Running {
    cfg.server.base_dir = fixture::base_dir();
    cfg.maps.start = "test".into();
    start_server(cfg)
}

fn start_server(mut cfg: Config) -> Running {
    cfg.server.address = "127.0.0.1:0".parse().unwrap();
    let mut server = Server::bind(cfg).unwrap();
    let addr = server.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let thread = std::thread::spawn(move || server.run(flag).unwrap());
    Running {
        addr,
        stop,
        thread: Some(thread),
    }
}

struct Client(UdpSocket, SocketAddr);

impl Client {
    fn new(server: &Running) -> Self {
        let s = UdpSocket::bind("127.0.0.1:0").unwrap();
        s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        Client(s, server.addr)
    }

    fn ask(&self, body: &[u8]) -> Vec<u8> {
        self.0
            .send_to(&[&[0xFF; 4][..], body].concat(), self.1)
            .unwrap();
        let mut buf = [0u8; 4096];
        let (n, _) = self.0.recv_from(&mut buf).unwrap();
        assert_eq!(&buf[..4], &[0xFF; 4]);
        buf[4..n].to_vec()
    }

    fn send_raw(&self, data: &[u8]) {
        self.0.send_to(data, self.1).unwrap();
    }

    fn recv_raw(&self) -> Vec<u8> {
        let mut buf = [0u8; EXTENDED_MAX_PACKET];
        let (n, _) = self.0.recv_from(&mut buf).unwrap();
        buf[..n].to_vec()
    }

    fn challenge(&self) -> i32 {
        let reply = String::from_utf8(self.ask(b"getchallenge steam\n")).unwrap();
        let fields: Vec<&str> = reply.trim_end_matches(['\n', '\0']).split(' ').collect();
        assert_eq!(fields[0], "A00000000");
        assert_eq!(fields[2], "3");
        fields[1].parse().unwrap()
    }

    fn connect(&self, protocol: i32, challenge: i32, userinfo: &str) -> Vec<u8> {
        let cdkey = "0".repeat(32);
        let line = format!(
            "connect {protocol} {challenge} \"\\prot\\3\\unique\\-1\\raw\\steam\\cdkey\\{cdkey}\" \"{userinfo}\"\n"
        );
        self.ask(&[line.as_bytes(), b"\x10\x00FAKE-STEAM-TICKET"].concat())
    }
}

fn text(reply: &[u8]) -> String {
    String::from_utf8_lossy(reply).into_owned()
}

#[test]
fn ping() {
    let server = start(Config::default());
    assert_eq!(Client::new(&server).ask(b"ping\n"), b"j\0");
}

#[test]
fn server_browser_query_with_challenge() {
    let mut cfg = Config::default();
    cfg.server.name = "Test".into();
    let server = start(cfg);
    let client = Client::new(&server);

    let first = client.ask(b"TSource Engine Query\0");
    assert_eq!(first[0], b'A');
    let challenge = &first[1..5];

    let info = client.ask(&[&b"TSource Engine Query\0"[..], challenge].concat());
    let mut r = ByteReader::new(&info);
    assert_eq!(r.u8(), Some(b'I'));
    assert_eq!(r.u8(), Some(48));
    assert_eq!(r.cstr(), Some(&b"Test"[..]));
    assert_eq!(r.cstr(), Some(&b"test"[..]));
    assert_eq!(r.cstr(), Some(&b"cstrike"[..]));
    assert_eq!(r.cstr(), Some(&b"Counter-Strike"[..]));
    assert_eq!(r.u16(), Some(10));

    let players = client.ask(&[&b"U"[..], challenge].concat());
    assert_eq!(players, b"D\0");
}

/// Sends `reliable` (if any) and keeps the channel alive until `done` accepts
/// a reliable message or unreliable payload from the server.
fn pump(
    client: &Client,
    chan: &mut Netchan,
    reliable: &[u8],
    done: impl Fn(&[u8]) -> bool,
) -> Vec<u8> {
    chan.queue_reliable(reliable);
    for _ in 0..200 {
        client.send_raw(&chan.transmit(&[]));
        let received = chan.process(&client.recv_raw()).unwrap();
        for m in received.messages.into_iter().chain([received.payload]) {
            if done(&m) {
                return m;
            }
        }
    }
    panic!("server never sent the expected message");
}

#[test]
fn sign_on_reaches_game_frames() {
    let server = start(Config::default());
    let client = Client::new(&server);
    let challenge = client.challenge();

    let accept = text(&client.connect(48, challenge, r"\name\Tester\rate\25000"));
    assert!(accept.starts_with("B 1 \"127.0.0.1:"), "{accept}");

    let mut chan = Netchan::new();
    let info = pump(&client, &mut chan, b"\x03new\0", |m| {
        m.first() == Some(&svc::PRINT)
    });
    assert!(info.contains(&11), "serverinfo present");
    assert!(text(&info).contains("maps/test.bsp"));
    assert!(text(&info).contains("clientdata_t"));

    let res = pump(&client, &mut chan, b"\x03sendres\0", |m| {
        m.first() == Some(&43)
    });
    assert!(res.len() > 4);

    let spawn = pump(&client, &mut chan, b"\x03spawn 1 0\0", |m| {
        m.windows(12).any(|w| w == b"weapon_knife")
    });
    assert!(spawn.contains(&25), "signonnum present");

    let frame = pump(&client, &mut chan, b"\x03sendents\0", |m| {
        m.first() == Some(&7)
    });
    assert!(frame.contains(&40), "packet entities present");

    for _ in 0..200 {
        let ack = [clc::DELTA, chan.incoming_sequence() as u8];
        client.send_raw(&chan.transmit(&ack));
        let delta = chan.process(&client.recv_raw()).unwrap().payload;
        if delta.first() == Some(&7) && delta.contains(&41) {
            assert!(
                delta.len() < frame.len(),
                "{} vs {}",
                delta.len(),
                frame.len()
            );
            return;
        }
    }
    panic!("server never sent a delta frame");
}

fn join(server: &Running, name: &str) -> (Client, Netchan) {
    join_with_protocol(server, name, PROTOCOL_VERSION)
}

fn join_with_protocol(server: &Running, name: &str, protocol: i32) -> (Client, Netchan) {
    let client = Client::new(server);
    let challenge = client.challenge();
    let accept = text(&client.connect(protocol, challenge, &format!(r"\name\{name}\_vgui_menus\0")));
    assert!(accept.starts_with("B "), "{accept}");
    let mut chan = Netchan::for_protocol(protocol);
    for (cmd, reply) in [
        (&b"\x03new\0"[..], svc::PRINT),
        (b"\x03sendres\0", 43),
        (b"\x03spawn 1 0\0", 22),
        (b"\x03sendents\0", 7),
    ] {
        // The spawn reply opens with the weapon list, before the baselines.
        pump(&client, &mut chan, cmd, |m| {
            m.first() == Some(&reply) || reply == 22 && m.windows(12).any(|w| w == b"weapon_knife")
        });
    }
    (client, chan)
}

#[test]
fn two_players_can_join_and_spawn_with_98_bots() {
    let Some(base) = std::env::var_os("GOLDRUST_TEST_GAME") else { return };
    let mut cfg = Config::default();
    cfg.server.base_dir = base.into();
    cfg.server.max_players = 100;
    cfg.server.fake_clients = 98;
    let server = start_server(cfg);
    let mut players = Vec::new();
    for name in ["First", "Second"] {
        let (client, mut chan) = join_with_protocol(&server, name, EXTENDED_PROTOCOL_VERSION);
        pump(&client, &mut chan, b"\x03jointeam 1\0", |m| text(m).contains("#Terrorist_Select"));
        pump(&client, &mut chan, b"\x03joinclass 1\0", |m| text(m).contains("model\\terror"));
        players.push((client, chan));
    }
    let third = Client::new(&server);
    let reply = third.connect(EXTENDED_PROTOCOL_VERSION, third.challenge(), r"\name\Third");
    assert!(text(&reply).contains("Server is full"));
}

#[test]
fn fake_clients_use_authored_spawns_on_a_map_with_100_points() {
    let mut cfg = Config::default();
    cfg.server.base_dir = fixture::base_dir();
    cfg.server.address = "127.0.0.1:0".parse().unwrap();
    cfg.server.max_players = 100;
    cfg.server.fake_clients = 98;
    cfg.maps.start = "hundred".into();
    let server = Server::bind(cfg.clone()).unwrap();
    assert_eq!(
        server.player_infos().iter().filter(|p| p.bot && p.alive).count(),
        98
    );
    let server = start_server(cfg);
    let mut players = Vec::new();
    let spawn_hud = [
        goldsrc_server::usermsg::empty("ResetHUD"),
        goldsrc_server::usermsg::byte_msg("HideWeapon", 2),
    ]
    .concat();
    for (name, team, class) in [
        ("First", &b"\x03jointeam 1\0"[..], "#Terrorist_Select"),
        ("Second", &b"\x03jointeam 2\0"[..], "#CT_Select"),
    ] {
        let (client, mut chan) = join_with_protocol(&server, name, EXTENDED_PROTOCOL_VERSION);
        pump(&client, &mut chan, team, |m| text(m).contains(class));
        pump(&client, &mut chan, b"\x03joinclass 1\0", |m| {
            m.windows(spawn_hud.len()).any(|bytes| bytes == spawn_hud.as_slice())
        });
        players.push((client, chan));
    }
}

#[test]
fn players_learn_about_each_other() {
    let server = start(Config::default());
    check_two_players(&server);
}

#[test]
fn pawn_plugin_handles_chat_command() {
    let mut cfg = Config::default();
    let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/pawn/goldrust_demo.amxx");
    let mut settings = toml::Table::new();
    settings.insert("amxx".into(), example.to_str().unwrap().into());
    cfg.plugins.insert("pawn_demo".into(), settings.into());
    let server = if let Some(base) = std::env::var_os("GOLDRUST_TEST_GAME") {
        cfg.server.base_dir = base.into();
        start_server(cfg)
    } else {
        start(cfg)
    };
    let (client, mut chan) = join(&server, "PawnTester");
    let reply = pump(&client, &mut chan, b"\x03say /pawn\0", |bytes| {
        text(bytes).contains("[Pawn] The AMXX plugin is running, PawnTester.")
    });
    assert!(!text(&reply).contains("#Cstrike_Chat"));
}

#[test]
fn extended_server_accepts_100_connections_and_signs_on_last_slot() {
    let mut cfg = Config::default();
    cfg.server.max_players = MAX_PLAYERS;
    let server = start(cfg);
    let browser = Client::new(&server);
    let challenge = browser.challenge();
    let legacy = browser.connect(PROTOCOL_VERSION, challenge, r"\name\Legacy");
    assert!(text(&legacy).contains("requires a GoldRust client"));

    let clients: Vec<_> = (1..=MAX_PLAYERS)
        .map(|id| {
            let client = Client::new(&server);
            let response = client.connect(
                EXTENDED_PROTOCOL_VERSION,
                challenge,
                &format!(r"\name\Player{id}"),
            );
            assert!(text(&response).starts_with(&format!("B {id} ")), "{}", text(&response));
            client
        })
        .collect();
    let extra = browser.connect(EXTENDED_PROTOCOL_VERSION, challenge, r"\name\Extra");
    assert!(text(&extra).contains("Server is full"));

    let info_request = b"TSource Engine Query\0";
    let query_challenge = browser.ask(info_request);
    let info = browser.ask(&[&info_request[..], &query_challenge[1..5]].concat());
    let mut info = ByteReader::new(&info);
    assert_eq!(info.u8(), Some(b'I'));
    assert_eq!(info.u8(), Some(EXTENDED_PROTOCOL_VERSION as u8));
    for _ in 0..4 { info.cstr().unwrap(); }
    assert_eq!(info.u16(), Some(10));
    assert_eq!(info.u8(), Some(MAX_PLAYERS));
    assert_eq!(info.u8(), Some(MAX_PLAYERS));

    let client = clients.last().unwrap();
    let mut chan = Netchan::for_protocol(EXTENDED_PROTOCOL_VERSION);
    let signon = pump(client, &mut chan, b"\x03new\0", |m| {
        m.first() == Some(&svc::PRINT)
    });
    let mut signon = ByteReader::new(&signon);
    assert_eq!(signon.u8(), Some(svc::PRINT));
    signon.cstr().unwrap();
    assert_eq!(signon.u8(), Some(11)); // svc_serverinfo
    assert_eq!(signon.i32(), Some(EXTENDED_PROTOCOL_VERSION));
    signon.take(4 + 4 + 16).unwrap();
    assert_eq!(signon.u8(), Some(MAX_PLAYERS));
    assert_eq!(signon.u8(), Some(MAX_PLAYERS - 1));
    pump(client, &mut chan, b"\x03sendres\0", |m| m.first() == Some(&43));
    pump(client, &mut chan, b"\x03spawn 1 0\0", |m| {
        m.windows(12).any(|window| window == b"weapon_knife")
    });
    pump(client, &mut chan, b"\x03sendents\0", |m| m.first() == Some(&7)); // svc_time
}

#[test]
fn players_can_join_de_dust2() {
    let Some(base) = std::env::var_os("GOLDRUST_TEST_GAME") else {
        eprintln!("GOLDRUST_TEST_GAME is unset, skipping");
        return;
    };
    let mut cfg = Config::default();
    cfg.server.base_dir = base.into();
    let server = start_server(cfg);
    check_two_players(&server);
}

fn check_two_players(server: &Running) {
    let (first, mut first_chan) = join(server, "First");
    let _second = join(server, "Second");
    let info = pump(&first, &mut first_chan, b"", |m| {
        m.first() == Some(&13) && text(m).contains("Second")
    });
    assert!(text(&info).contains("model\\gign"), "{}", text(&info));
}

#[test]
fn handshake_refusals() {
    let mut cfg = Config::default();
    cfg.server.password = "secret".into();
    let server = start(cfg);
    let client = Client::new(&server);
    let challenge = client.challenge();

    assert!(text(&client.connect(48, challenge ^ 1, r"\name\a")).contains("Challenge"));
    assert!(text(&client.connect(47, challenge, r"\name\a")).contains("update"));
    // Loopback clients skip the password check, so just make sure it doesn't block them.
    assert!(text(&client.connect(48, challenge, r"\name\a")).starts_with("B "));
}

#[test]
fn remote_console() {
    let mut cfg = Config::default();
    cfg.server.rcon_password = "pw".into();
    let server = start(cfg);
    let client = Client::new(&server);

    let reply = text(&client.ask(b"challenge rcon\n"));
    let challenge: i32 = reply
        .trim_end_matches(['\0', '\n'])
        .strip_prefix("challenge rcon ")
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("{reply}"));

    let status = client.ask(format!("rcon {challenge} \"pw\" status").as_bytes());
    assert_eq!(status[0], b'l');
    assert!(text(&status).contains("map test"), "{}", text(&status));

    let set = text(&client.ask(format!("rcon {challenge} pw set game.round_time 90").as_bytes()));
    assert!(set.contains("game.round_time = 90"), "{set}");

    let denied = text(&client.ask(format!("rcon {challenge} nope status").as_bytes()));
    assert!(denied.contains("Bad rcon password"), "{denied}");
}

#[test]
fn teams_and_game_commencing() {
    let server = start(Config::default());
    let (first, mut first_chan) = join(&server, "First");
    pump(&first, &mut first_chan, b"\x03jointeam 1\0", |m| {
        text(m).contains("#Terrorist_Select")
    });
    let spawned = pump(&first, &mut first_chan, b"\x03joinclass 1\0", |m| {
        text(m).contains("model\\terror")
    });
    assert!(text(&spawned).contains("First"));

    let (second, mut second_chan) = join(&server, "Second");
    pump(&second, &mut second_chan, b"\x03menuselect 2\0", |m| {
        text(m).contains("#CT_Select")
    });
    pump(&second, &mut second_chan, b"\x03menuselect 5\0", |m| {
        text(m).contains("Second")
    });
    pump(&first, &mut first_chan, b"", |m| {
        text(m).contains("#Game_Commencing")
    });
}

#[test]
fn suicide_reaches_the_kill_feed() {
    let server = start(Config::default());
    let (client, mut chan) = join(&server, "Unlucky");
    pump(&client, &mut chan, b"\x03jointeam 2\0", |m| {
        text(m).contains("#CT_Select")
    });
    pump(&client, &mut chan, b"\x03joinclass 3\0", |m| {
        text(m).contains("model\\sas")
    });
    let death = pump(&client, &mut chan, b"\x03kill\0", |m| {
        text(m).contains("world")
    });
    // DeathMsg: no killer, victim slot 1, no headshot.
    let at = death.windows(5).position(|w| w == b"world").unwrap();
    assert_eq!(&death[at - 3..at], [0, 1, 0]);
}

#[test]
fn buying_weapons() {
    let server = start(Config::default());
    let (client, mut chan) = join(&server, "Buyer");
    pump(&client, &mut chan, b"\x03jointeam 1\0", |m| {
        text(m).contains("#Terrorist_Select")
    });
    pump(&client, &mut chan, b"\x03joinclass 2\0", |m| {
        text(m).contains("model\\leet") && text(m).contains("buyzone")
    });
    pump(&client, &mut chan, b"\x03ak47\0", |m| {
        text(m).contains("#Not_Enough_Money")
    });
    // Money: long 150 (800 - 650), flashing.
    pump(&client, &mut chan, b"\x03deagle\0", |m| {
        m.windows(5).any(|w| w == [150, 0, 0, 0, 1])
    });
}

#[test]
fn renaming_is_announced() {
    let server = start(Config::default());
    let (client, mut chan) = join(&server, "Old");
    pump(&client, &mut chan, b"\x03setinfo name New\0", |m| {
        text(m).contains("#Cstrike_Name_Change") && text(m).contains("name\\New")
    });
}

#[test]
fn dropping_the_pistol_leaves_the_knife() {
    let server = start(Config::default());
    let (client, mut chan) = join(&server, "Dropper");
    pump(&client, &mut chan, b"\x03jointeam 1\0", |m| {
        text(m).contains("#Terrorist_Select")
    });
    // CurWeapon (66): active, glock18 (17), 20 rounds.
    pump(&client, &mut chan, b"\x03joinclass 1\0", |m| {
        m.windows(4).any(|w| w == [66, 1, 17, 20])
    });
    pump(&client, &mut chan, b"\x03drop\0", |m| {
        m.windows(4).any(|w| w == [66, 1, 29, 255])
    });
}
