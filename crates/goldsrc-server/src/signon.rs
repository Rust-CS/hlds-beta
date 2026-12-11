//! Messages that bring a client from `new` to in-game frames.
//! Layouts follow docs/protocol/signon.md.

use std::cmp::Ordering;

use goldsrc_delta::{
    BitWriter, DeltaDescription, FieldKind, Record, Value, changed_fields, encode_at,
};
use goldsrc_proto::bytes::ByteWriter;
use goldsrc_proto::munge;

use crate::anim::Animation;
use crate::usermsg::UserMsg;
use crate::weapons::{EventArgs, Inventory, table};
use crate::world::{BrushEntity, World};

mod svc {
    pub const TIME: u8 = 7;
    pub const PRINT: u8 = 8;
    pub const STUFFTEXT: u8 = 9;
    pub const SETANGLE: u8 = 10;
    pub const SERVERINFO: u8 = 11;
    pub const LIGHTSTYLE: u8 = 12;
    pub const UPDATEUSERINFO: u8 = 13;
    pub const CLIENTDATA: u8 = 15;
    pub const SPAWNBASELINE: u8 = 22;
    pub const SIGNONNUM: u8 = 25;
    pub const CDTRACK: u8 = 32;
    pub const SETVIEW: u8 = 5;
    pub const NEWUSERMSG: u8 = 39;
    pub const PACKETENTITIES: u8 = 40;
    pub const DELTAPACKETENTITIES: u8 = 41;
    pub const EVENT: u8 = 3;
    pub const RESOURCELIST: u8 = 43;
    pub const NEWMOVEVARS: u8 = 44;
    pub const VOICEINIT: u8 = 52;
    pub const SENDEXTRAINFO: u8 = 54;
}

pub const REQUIRED_DELTAS: [&str; 7] = [
    "event_t",
    "weapon_data_t",
    "usercmd_t",
    "custom_entity_state_t",
    "entity_state_player_t",
    "entity_state_t",
    "clientdata_t",
];

/// Counter-Strike user messages in registration order (ids from 64).
/// Size -1 means variable length.
pub(crate) const USER_MESSAGES: &[(&str, i16)] = &[
    ("VoiceMask", 8),
    ("ReqState", 0),
    ("CurWeapon", 3),
    ("Geiger", 1),
    ("Flashlight", 2),
    ("FlashBat", 1),
    ("Health", 1),
    ("Damage", 12),
    ("Battery", 2),
    ("Train", 1),
    ("HudTextPro", -1),
    ("HudText", -1),
    ("SayText", -1),
    ("TextMsg", -1),
    ("WeaponList", -1),
    ("ResetHUD", 0),
    ("InitHUD", 0),
    ("ViewMode", 0),
    ("GameTitle", 1),
    ("DeathMsg", -1),
    ("ScoreAttrib", 2),
    ("ScoreInfo", 9),
    ("TeamInfo", -1),
    ("TeamScore", -1),
    ("GameMode", 1),
    ("MOTD", -1),
    ("ServerName", -1),
    ("AmmoPickup", 2),
    ("WeapPickup", 1),
    ("ItemPickup", -1),
    ("HideWeapon", 1),
    ("SetFOV", 1),
    ("ShowMenu", -1),
    ("ScreenShake", 6),
    ("ScreenFade", 10),
    ("AmmoX", 2),
    ("SendAudio", -1),
    ("RoundTime", 2),
    ("Money", 5),
    ("ArmorType", 1),
    ("BlinkAcct", 1),
    ("StatusValue", -1),
    ("StatusText", -1),
    ("StatusIcon", -1),
    ("BarTime", 2),
    ("ReloadSound", 2),
    ("Crosshair", 1),
    ("NVGToggle", 1),
    ("Radar", 7),
    ("Spectator", 2),
    ("VGUIMenu", -1),
    ("TutorText", -1),
    ("TutorLine", -1),
    ("TutorState", -1),
    ("TutorClose", -1),
    ("AllowSpec", 1),
    ("BombDrop", 7),
    ("BombPickup", 0),
    ("ClCorpse", -1),
    ("HostagePos", 8),
    ("HostageK", 1),
    ("HLTV", 2),
    ("SpecHealth", 1),
    ("ForceCam", 3),
    ("ADStop", 0),
    ("ReceiveW", 1),
    ("CZCareer", -1),
    ("CZCareerHUD", -1),
    ("ShadowIdx", 4),
    ("TaskTime", 4),
    ("Scenario", -1),
    ("BotVoice", 2),
    ("BuyClose", 0),
    ("SpecHealth2", 2),
    ("BarTime2", 4),
    ("ItemStatus", 1),
    ("Location", -1),
    ("BotProgress", -1),
    ("Brass", -1),
    ("Fog", 7),
    ("ShowTimer", 0),
    ("HudTextArgs", -1),
    ("Account", 5),
    ("HealthInfo", 5),
];

const LIGHTSTYLES: &[(u8, &str)] = &[
    (0, "m"),
    (1, "mmnmmommommnonmmonqnmmo"),
    (2, "abcdefghijklmnopqrstuvwxyzyxwvutsrqponmlkjihgfedcba"),
    (3, "mmmmmaaaaammmmmaaaaaabcdefgabcdefg"),
    (4, "mamamamamama"),
    (5, "jklmnopqrstuvwxyzyxwvutsrqponmlkj"),
    (6, "nmonqnmomnmomomno"),
    (7, "mmmaaaabcdefgmmmmaaaammmaamm"),
    (8, "mmmaaammmaaammmabcdefaaaammmmabcdefmmmaaaa"),
    (9, "aaaaaaaazzzzzzzz"),
    (10, "mmamammmmammamamaaamammma"),
    (11, "abcdefghijklmnopqrrqponmlkjihgfedcba"),
    (12, "mmnnmmnnnmmnn"),
    (63, "a"),
];

const T_SOUND: u32 = 0;
const T_MODEL: u32 = 2;
const T_DECAL: u32 = 3;
const T_EVENTSCRIPT: u32 = 5;
const RES_FATALIFMISSING: u32 = 1;

const ENTITY_NORMAL: u32 = 1;
const SOLID_BSP: i32 = 4;
const SOLID_SLIDEBOX: i32 = 3;
const MOVETYPE_PUSH: i32 = 7;
const DEFAULT_FOV: f32 = 90.0;
const EF_NODRAW: i32 = 128;

use goldsrc_physics::MoveVars;
pub use goldsrc_physics::PlayerState;

/// What one sent frame told the client, kept so later frames can be deltas.
#[derive(Debug, Clone)]
pub struct SentFrame {
    pub sequence: u32,
    pub clientdata: Record,
    /// `weapon_data_t` by weapon id; empty without client-side weapons.
    pub weapons: Vec<Record>,
    /// Sorted by entity number.
    pub entities: Vec<(usize, Record)>,
}

/// A player as other clients see it.
#[derive(Debug, Clone)]
pub struct PlayerView {
    pub slot: usize,
    pub state: PlayerState,
    pub anim: Animation,
    /// Dead players and observers are sent hidden and non-solid.
    pub visible: bool,
    /// Model index of the gun others see in the player's hands.
    pub weaponmodel: i32,
}

/// A dropped weapon or a flying grenade.
#[derive(Debug, Clone, Copy, Default)]
pub struct ItemView {
    pub num: usize,
    pub modelindex: i32,
    pub origin: [f32; 3],
    pub angles: [f32; 3],
    pub movetype: i32,
    pub solid: i32,
    pub sequence: i32,
    pub framerate: f32,
    pub owner: usize,
    pub skin: i32,
    pub body: i32,
    pub animtime: f32,
    pub frame: f32,
    pub controller: [u8; 4],
    pub mins: [f32; 3],
    pub maxs: [f32; 3],
}

pub const MOVETYPE_TOSS: i32 = 6;
pub const MOVETYPE_BOUNCE: i32 = 10;
pub const SOLID_TRIGGER: i32 = 1;
pub const SOLID_BBOX: i32 = 2;

/// The receiving player's weapons, for clientdata and weapon prediction.
#[derive(Clone, Copy)]
pub struct Arms<'a> {
    pub inv: &'a Inventory,
    pub alive: bool,
    pub can_shoot: bool,
    pub frozen: bool,
    pub in_bomb_zone: bool,
    /// `cl_lw 1`: the client predicts its weapons and needs `weapon_data`.
    pub predicted: bool,
}

/// A queued weapon event (another player's shot).
#[derive(Debug, Clone, Copy)]
pub struct GameEvent {
    pub index: u16,
    pub invoker: usize,
    pub args: EventArgs,
}

/// Precache index of a model, or 0 if it is not precached.
pub fn model_index(world: &World, name: &str) -> i32 {
    let player = world.submodels as i32 + 2;
    if name == "models/player.mdl" {
        return player;
    }
    table::models()
        .iter()
        .position(|m| m == name)
        .map_or(0, |i| player + 1 + i as i32)
}

pub fn sound_index(name: &str) -> u16 {
    table::sounds()
        .iter()
        .position(|s| *s == name)
        .map_or(0, |i| i as u16 + 1)
}

pub fn event_index(name: &str) -> u16 {
    table::events()
        .iter()
        .position(|s| *s == name)
        .map_or(0, |i| i as u16 + 1)
}

pub struct Session<'a> {
    pub world: &'a World,
    /// Every in-game player, by slot.
    pub players: &'a [PlayerView],
    pub slot: usize,
    pub max_clients: usize,
    pub user_id: i32,
    pub userinfo: &'a [u8],
    pub hostname: &'a str,
    pub time: f32,
    pub arms: Option<Arms<'a>>,
    pub items: &'a [ItemView],
}

impl Session<'_> {
    fn delta(&self, name: &str) -> &DeltaDescription {
        self.world
            .deltas
            .get(name)
            .expect("World::load checks that every required delta exists")
    }

    fn player_model_index(&self) -> i32 {
        self.world.submodels as i32 + 2
    }

    fn first_brush_entity(&self) -> usize {
        self.max_clients + 1
    }

    pub fn new_reply(&self) -> Vec<u8> {
        let w = self.world;
        let mut m = ByteWriter::new();
        m.u8(svc::PRINT).cstr(format!(
            "\x02\nRust GoldSrc server\nServer # {}\n",
            w.spawn_count
        ));

        let mut crc = w.map_crc.to_le_bytes();
        munge::munge_with(
            &munge::SERVERINFO,
            &mut crc,
            (-1 - self.slot as i32) as u32 & 0xFF,
        );
        m.u8(svc::SERVERINFO)
            .i32(goldsrc_proto::protocol_for_slots(self.max_clients as u8))
            .i32(w.spawn_count)
            .bytes(&crc)
            .bytes(&[0; 16])
            .u8(self.max_clients as u8)
            .u8(self.slot as u8)
            .u8(1)
            .cstr("cstrike")
            .cstr(self.hostname)
            .cstr(w.map_path())
            .cstr("")
            .u8(0);

        m.u8(svc::SENDEXTRAINFO).cstr("").u8(0);

        for name in REQUIRED_DELTAS {
            let msg = goldsrc_delta::description_message(self.delta(name))
                .expect("descriptions from delta.lst are valid");
            m.bytes(&msg);
        }

        write_movevars(&mut m, &w.move_vars, &w.sky_name);
        m.u8(svc::CDTRACK).u8(0).u8(0);
        m.u8(svc::SETVIEW).u16(self.slot as u16 + 1);

        for (i, (name, size)) in USER_MESSAGES.iter().enumerate() {
            let mut padded = [0u8; 16];
            padded[..name.len()].copy_from_slice(name.as_bytes());
            m.u8(svc::NEWUSERMSG)
                .u8(64 + i as u8)
                .u8(if *size < 0 { 255 } else { *size as u8 })
                .bytes(&padded);
        }

        m.u8(svc::STUFFTEXT)
            .cstr("fullserverinfo \"\\*gamedir\\cstrike\"\n");
        self.write_userinfo(&mut m);
        m.finish()
    }

    fn write_userinfo(&self, m: &mut ByteWriter) {
        write_userinfo(m, self.slot, self.user_id, self.userinfo);
    }

    pub fn resources_reply(&self) -> Vec<u8> {
        let w = self.world;
        let mut resources = vec![(w.map_path(), 1, w.map_size)];
        resources.extend((1..=w.submodels).map(|n| (format!("*{n}"), n as u32 + 1, 0)));
        resources.push((
            "models/player.mdl".into(),
            self.player_model_index() as u32,
            0,
        ));
        for (i, m) in table::models().into_iter().enumerate() {
            resources.push((m, self.player_model_index() as u32 + 1 + i as u32, 0));
        }
        let mut typed: Vec<(u32, String, u32, u32)> = resources
            .into_iter()
            .map(|(n, i, s)| (T_MODEL, n, i, s))
            .collect();
        for (i, s) in table::sounds().into_iter().enumerate() {
            typed.push((T_SOUND, s.to_string(), i as u32 + 1, 0));
        }
        for (i, (name, size)) in w.decals.iter().enumerate() {
            typed.push((T_DECAL, name.clone(), i as u32, *size));
        }
        for (i, e) in table::events().into_iter().enumerate() {
            typed.push((T_EVENTSCRIPT, e.to_string(), i as u32 + 1, 0));
        }

        let mut bits = BitWriter::new();
        bits.write_bits(typed.len() as u32, 12);
        for (kind, name, index, size) in &typed {
            bits.write_bits(*kind, 4);
            bits.write_bit_string(name.as_bytes());
            bits.write_bits(*index, 12);
            bits.write_bits(*size, 24);
            let flags = if *kind == T_SOUND || *kind == T_DECAL {
                0
            } else {
                RES_FATALIFMISSING
            };
            bits.write_bits(flags, 3);
            bits.write_bit(false);
        }
        bits.write_bit(false);

        let mut m = ByteWriter::new();
        m.u8(svc::RESOURCELIST).bytes(&bits.finish());
        m.finish()
    }

    pub fn spawn_reply(&self, player: &PlayerState) -> Vec<u8> {
        let mut m = ByteWriter::new();
        m.bytes(&weapon_list());
        self.write_baselines(&mut m);

        m.u8(svc::TIME).f32(self.time);
        self.write_userinfo(&mut m);
        for index in 0..64u8 {
            let style = self
                .world
                .light_styles
                .iter()
                .find(|(i, _)| *i == index)
                .map(|(_, s)| s.as_str())
                .or_else(|| {
                    LIGHTSTYLES
                        .iter()
                        .find(|(i, _)| *i == index)
                        .map(|(_, s)| *s)
                })
                .unwrap_or("");
            m.u8(svc::LIGHTSTYLE).u8(index).cstr(style);
        }
        m.u8(svc::SETANGLE)
            .u16(hires_angle(player.v_angle[0]))
            .u16(hires_angle(player.v_angle[1]))
            .u16(0);
        self.write_clientdata_delta(&mut m, &self.clientdata(player), &[], None);
        m.u8(svc::SIGNONNUM).u8(1);
        m.u8(svc::VOICEINIT).cstr("").u8(0);
        m.finish()
    }

    fn write_baselines(&self, m: &mut ByteWriter) {
        let entity = self.delta("entity_state_t");
        let player = self.delta("entity_state_player_t");
        let mut bits = BitWriter::new();

        let emit = |bits: &mut BitWriter, num: usize, desc: &DeltaDescription, state: &Record| {
            bits.write_bits(num as u32, 11);
            bits.write_bits(ENTITY_NORMAL, 2);
            encode_at(desc, &Record::zeroed(desc), state, bits, true, 0.0);
        };

        emit(&mut bits, 0, entity, &world_state(entity));
        for slot in 0..self.max_clients {
            emit(&mut bits, slot + 1, player, &Record::zeroed(player));
        }
        for (i, brush) in self.world.spawn_brushes.iter().enumerate() {
            emit(
                &mut bits,
                self.first_brush_entity() + i,
                entity,
                &brush_state(entity, brush),
            );
        }
        bits.write_bits(0xFFFF, 16);
        bits.write_bits(0, 6);
        m.u8(svc::SPAWNBASELINE).bytes(&bits.finish());
    }

    fn clientdata(&self, player: &PlayerState) -> Record {
        let desc = self.delta("clientdata_t");
        let mut data = Record::zeroed(desc);
        set_vec(desc, &mut data, "origin", player.origin);
        set_vec(desc, &mut data, "velocity", player.velocity);
        set_vec(desc, &mut data, "view_ofs", player.view_ofs);
        set_vec(desc, &mut data, "punchangle", player.punchangle);
        set_num(desc, &mut data, "flags", player.flags as f32);
        set_num(desc, &mut data, "health", player.health);
        set_num(desc, &mut data, "deadflag", player.deadflag as f32);
        set_num(desc, &mut data, "maxspeed", player.maxspeed);
        set_num(desc, &mut data, "fov", DEFAULT_FOV);
        set_num(
            desc,
            &mut data,
            "bInDuck",
            f32::from(u8::from(player.in_duck)),
        );
        set_num(desc, &mut data, "flDuckTime", player.duck_time as f32);
        set_num(
            desc,
            &mut data,
            "flTimeStepSound",
            player.time_step_sound as f32,
        );
        set_num(desc, &mut data, "flSwimTime", player.swim_time as f32);
        set_num(
            desc,
            &mut data,
            "waterjumptime",
            player.water_jump_time.trunc(),
        );
        set_num(desc, &mut data, "waterlevel", player.waterlevel as f32);
        set_num(desc, &mut data, "watertype", player.watertype as f32);
        for (i, v) in [player.iuser1, player.iuser2, player.iuser3, player.iuser4]
            .into_iter()
            .enumerate()
        {
            set_num(desc, &mut data, &format!("iuser{}", i + 1), v as f32);
        }
        for (i, v) in [player.fuser1, player.fuser2, player.fuser3]
            .into_iter()
            .enumerate()
        {
            set_num(desc, &mut data, &format!("fuser{}", i + 1), v);
        }
        if let Some(arms) = self.arms {
            self.arms_clientdata(desc, &mut data, &arms);
        }

        data
    }

    fn arms_clientdata(&self, desc: &DeltaDescription, data: &mut Record, arms: &Arms) {
        let inv = arms.inv;
        set_num(desc, data, "fov", f32::from(inv.fov));
        data.set_named(desc, "weapons", Value::Int(inv.bits() as i32));
        if !arms.alive {
            return;
        }
        let active = inv.active.and_then(table::weapon);
        if let Some(w) = active {
            let v = model_index(self.world, &format!("models/v_{}.mdl", w.model));
            set_num(desc, data, "viewmodel", v as f32);
        }
        set_num(desc, data, "weaponanim", inv.weaponanim as f32);
        let mut iuser3 = 0;
        if arms.can_shoot {
            iuser3 |= 1;
        }
        if arms.in_bomb_zone {
            iuser3 |= 4;
        }
        if arms.frozen {
            iuser3 |= 2;
        }
        set_num(desc, data, "iuser3", iuser3 as f32);
        if !arms.predicted {
            return;
        }
        set_num(desc, data, "m_iId", active.map_or(0.0, |w| f32::from(w.id)));
        set_num(desc, data, "m_flNextAttack", inv.next_attack.max(-0.001));
        let r = |id: u8| inv.reserve(id) as f32;
        set_num(desc, data, "ammo_shells", r(5));
        set_num(desc, data, "ammo_nails", r(10));
        set_num(desc, data, "ammo_cells", r(4));
        set_num(desc, data, "ammo_rockets", r(3));
        set_vec(desc, data, "vuser2", [r(2), r(6), r(8)]);
        set_vec(desc, data, "vuser3", [r(1), r(7), r(9)]);
        let ammo = active.map_or(0, |w| w.ammo);
        set_num(
            desc,
            data,
            "vuser4[0]",
            if ammo == 0 { -1.0 } else { f32::from(ammo) },
        );
        set_num(desc, data, "vuser4[1]", r(ammo));
    }

    /// One `weapon_data_t` per weapon id, zero for weapons not owned.
    fn weapon_records(&self) -> Vec<Record> {
        let Some(arms) = self.arms.filter(|a| a.predicted && a.alive) else {
            return Vec::new();
        };
        let desc = self.delta("weapon_data_t");
        let mut out = vec![Record::zeroed(desc); 32];
        for g in &arms.inv.guns {
            let r = &mut out[usize::from(g.id)];
            set_num(desc, r, "m_iId", f32::from(g.id));
            set_num(desc, r, "m_iClip", g.clip as f32);
            set_num(desc, r, "m_flNextPrimaryAttack", g.next_primary.max(-0.001));
            set_num(
                desc,
                r,
                "m_flNextSecondaryAttack",
                g.next_secondary.max(-0.001),
            );
            set_num(desc, r, "m_flTimeWeaponIdle", g.next_idle.max(-0.001));
            set_num(desc, r, "m_flNextReload", g.next_reload.max(-0.001));
            set_num(desc, r, "m_fInReload", f32::from(u8::from(g.in_reload)));
            set_num(desc, r, "m_fInSpecialReload", f32::from(g.special_reload));
            set_num(desc, r, "m_fInZoom", g.shots as f32);
            set_num(desc, r, "m_fAimedDamage", g.last_fire);
            set_num(desc, r, "m_iWeaponState", g.state as f32);
            set_num(desc, r, "iuser1", g.swing as f32);
            set_num(desc, r, "fuser2", g.start_throw);
            set_num(desc, r, "fuser3", g.release_throw);
        }
        out
    }

    fn write_clientdata_delta(
        &self,
        m: &mut ByteWriter,
        data: &Record,
        weapons: &[Record],
        from: Option<&SentFrame>,
    ) {
        let desc = self.delta("clientdata_t");
        let zero = Record::zeroed(desc);
        let mut bits = BitWriter::new();
        bits.write_bit(from.is_some());
        if let Some(old) = from {
            bits.write_bits(old.sequence & 0xFF, 8);
        }
        let base = from.map_or(&zero, |old| &old.clientdata);
        encode_at(desc, base, data, &mut bits, true, f64::from(self.time));
        let wdesc = self.delta("weapon_data_t");
        let wzero = Record::zeroed(wdesc);
        for (id, record) in weapons.iter().enumerate() {
            let old = from.and_then(|f| f.weapons.get(id)).unwrap_or(&wzero);
            if changed_fields(wdesc, old, record) == 0 {
                continue;
            }
            bits.write_bit(true);
            bits.write_bits(id as u32, 6);
            encode_at(wdesc, old, record, &mut bits, true, f64::from(self.time));
        }
        bits.write_bit(false);
        m.u8(svc::CLIENTDATA).bytes(&bits.finish());
    }

    /// One unreliable frame, delta-compressed against `from` when the client
    /// acknowledged one. Returns the datagram and what it described.
    pub fn frame(
        &self,
        player: &PlayerState,
        from: Option<&SentFrame>,
        events: &[GameEvent],
    ) -> (Vec<u8>, SentFrame) {
        let clientdata = self.clientdata(player);
        let weapons = self.weapon_records();
        let player_desc = self.delta("entity_state_player_t");
        let mut entities: Vec<(usize, Record)> = self
            .players
            .iter()
            .map(|p| (p.slot + 1, self.player_state(player_desc, p)))
            .collect();
        let entity_desc = self.delta("entity_state_t");
        for (i, brush) in self.world.networked_brushes().enumerate() {
            if brush.hidden {
                continue;
            }
            entities.push((
                self.first_brush_entity() + i,
                brush_state(entity_desc, brush),
            ));
        }
        for item in self.items {
            let mut s = Record::zeroed(entity_desc);
            set_num(entity_desc, &mut s, "modelindex", item.modelindex as f32);
            set_vec(entity_desc, &mut s, "origin", item.origin);
            set_vec(entity_desc, &mut s, "angles", item.angles);
            set_num(entity_desc, &mut s, "movetype", item.movetype as f32);
            set_num(entity_desc, &mut s, "solid", item.solid as f32);
            set_num(entity_desc, &mut s, "sequence", item.sequence as f32);
            set_num(entity_desc, &mut s, "framerate", item.framerate);
            set_num(entity_desc, &mut s, "owner", item.owner as f32);
            set_num(entity_desc, &mut s, "skin", item.skin as f32);
            set_num(entity_desc, &mut s, "body", item.body as f32);
            set_num(entity_desc, &mut s, "frame", item.frame);
            if item.animtime > 0.0 {
                set_num(entity_desc, &mut s, "animtime", item.animtime);
            }
            for (k, c) in item.controller.iter().enumerate() {
                set_num(
                    entity_desc,
                    &mut s,
                    &format!("controller[{k}]"),
                    f32::from(*c),
                );
            }
            set_vec(entity_desc, &mut s, "mins", item.mins);
            set_vec(entity_desc, &mut s, "maxs", item.maxs);
            entities.push((item.num, s));
        }
        let frame = SentFrame {
            sequence: 0,
            clientdata,
            weapons,
            entities,
        };

        let mut m = ByteWriter::new();
        m.u8(svc::TIME).f32(self.time);
        self.write_clientdata_delta(&mut m, &frame.clientdata, &frame.weapons, from);
        match from {
            Some(old) => self.write_delta_entities(&mut m, old, &frame.entities),
            None => self.write_full_entities(&mut m, &frame.entities),
        }
        if !events.is_empty() {
            self.write_events(&mut m, events, &frame.entities);
        }
        (m.finish(), frame)
    }

    fn write_events(&self, m: &mut ByteWriter, events: &[GameEvent], packet: &[(usize, Record)]) {
        let desc = self.delta("event_t");
        let zero = Record::zeroed(desc);
        let mut bits = BitWriter::new();
        let events = &events[..events.len().min(31)];
        bits.write_bits(events.len() as u32, 5);
        for e in events {
            bits.write_bits(u32::from(e.index), 10);
            let mut args = Record::zeroed(desc);
            bits.write_bit(true);
            match packet.iter().position(|(n, _)| *n == e.invoker) {
                Some(i) => bits.write_bits(i as u32, 11),
                None => {
                    bits.write_bits(packet.len() as u32, 11);
                    set_num(desc, &mut args, "entindex", e.invoker as f32);
                }
            }
            set_vec(desc, &mut args, "origin", e.args.origin);
            let a = &e.args;
            set_num(desc, &mut args, "fparam1", a.fparam1);
            set_num(desc, &mut args, "fparam2", a.fparam2);
            set_num(desc, &mut args, "iparam1", a.iparam1 as f32);
            set_num(desc, &mut args, "iparam2", a.iparam2 as f32);
            set_num(desc, &mut args, "bparam1", f32::from(u8::from(a.bparam1)));
            set_num(desc, &mut args, "bparam2", f32::from(u8::from(a.bparam2)));
            set_vec(desc, &mut args, "angles", a.angles);
            let changed = changed_fields(desc, &zero, &args) != 0;
            bits.write_bit(changed);
            if changed {
                encode_at(desc, &zero, &args, &mut bits, true, 0.0);
            }
            bits.write_bit(false);
        }
        m.u8(svc::EVENT).bytes(&bits.finish());
    }

    fn entity_desc(&self, num: usize) -> &DeltaDescription {
        if (1..=self.max_clients).contains(&num) {
            self.delta("entity_state_player_t")
        } else {
            self.delta("entity_state_t")
        }
    }

    fn baseline(&self, num: usize) -> Record {
        let desc = self.entity_desc(num);
        num.checked_sub(self.first_brush_entity())
            .and_then(|i| self.world.spawn_brushes.get(i))
            .map_or_else(|| Record::zeroed(desc), |b| brush_state(desc, b))
    }

    fn write_full_entities(&self, m: &mut ByteWriter, entities: &[(usize, Record)]) {
        let mut bits = BitWriter::new();
        let mut previous = 0;
        for (num, state) in entities {
            write_entity_header(&mut bits, *num, previous);
            let desc = self.entity_desc(*num);
            encode_at(
                desc,
                &self.baseline(*num),
                state,
                &mut bits,
                true,
                f64::from(self.time),
            );
            previous = *num;
        }
        bits.write_bits(0, 16);
        m.u8(svc::PACKETENTITIES)
            .u16(entities.len() as u16)
            .bytes(&bits.finish());
    }

    fn write_delta_entities(
        &self,
        m: &mut ByteWriter,
        old: &SentFrame,
        entities: &[(usize, Record)],
    ) {
        let time = f64::from(self.time);
        let mut bits = BitWriter::new();
        let mut previous = 0;
        let (mut o, mut n) = (old.entities.iter().peekable(), entities.iter().peekable());
        loop {
            let order = match (o.peek(), n.peek()) {
                (None, None) => break,
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (Some((a, _)), Some((b, _))) => a.cmp(b),
            };
            match order {
                Ordering::Equal => {
                    let ((num, from), (_, to)) = (o.next().unwrap(), n.next().unwrap());
                    let desc = self.entity_desc(*num);
                    if changed_fields(desc, from, to) != 0 {
                        write_delta_header(&mut bits, *num, previous, false);
                        encode_at(desc, from, to, &mut bits, false, time);
                        previous = *num;
                    }
                }
                Ordering::Less => {
                    let (num, _) = o.next().unwrap();
                    write_delta_header(&mut bits, *num, previous, true);
                    previous = *num;
                }
                Ordering::Greater => {
                    let (num, to) = n.next().unwrap();
                    write_delta_header(&mut bits, *num, previous, false);
                    encode_at(
                        self.entity_desc(*num),
                        &self.baseline(*num),
                        to,
                        &mut bits,
                        true,
                        time,
                    );
                    previous = *num;
                }
            }
        }
        bits.write_bits(0, 16);
        m.u8(svc::DELTAPACKETENTITIES)
            .u16(entities.len() as u16)
            .u8(old.sequence as u8)
            .bytes(&bits.finish());
    }

    fn player_state(&self, desc: &DeltaDescription, view: &PlayerView) -> Record {
        let player = &view.state;
        let mut s = Record::zeroed(desc);
        set_num(desc, &mut s, "animtime", self.time);
        set_num(desc, &mut s, "frame", view.anim.frame);
        set_num(desc, &mut s, "sequence", view.anim.sequence as f32);
        set_num(desc, &mut s, "gaitsequence", view.anim.gait as f32);
        set_vec(desc, &mut s, "origin", player.origin);
        set_vec(desc, &mut s, "angles", player.angles);
        set_vec(desc, &mut s, "mins", player.mins);
        set_vec(desc, &mut s, "maxs", player.maxs);
        set_vec(desc, &mut s, "basevelocity", player.basevelocity);
        set_num(desc, &mut s, "modelindex", self.player_model_index() as f32);
        set_num(desc, &mut s, "movetype", player.movetype as f32);
        set_num(desc, &mut s, "solid", SOLID_SLIDEBOX as f32);
        set_num(desc, &mut s, "framerate", 1.0);
        set_num(desc, &mut s, "gravity", player.gravity);
        set_num(desc, &mut s, "friction", player.friction);
        set_num(desc, &mut s, "usehull", player.hull() as i32 as f32);
        set_num(desc, &mut s, "weaponmodel", view.weaponmodel as f32);
        if !view.visible {
            set_num(desc, &mut s, "effects", EF_NODRAW as f32);
            set_num(desc, &mut s, "solid", 0.0);
            set_num(desc, &mut s, "spectator", 1.0);
        }
        s
    }
}

/// HUD descriptions of every weapon, sent once during sign-on.
fn weapon_list() -> Vec<u8> {
    let mut sorted: Vec<&table::Weapon> = table::WEAPONS.iter().collect();
    sorted.sort_by_key(|w| w.id);
    sorted
        .into_iter()
        .flat_map(|w| {
            let (ammo, max) = match table::ammo(w.ammo) {
                Some(a) => (a.id, a.max as u8),
                None => (0xFF, 0xFF),
            };
            UserMsg::new("WeaponList")
                .string(w.class_name())
                .byte(ammo)
                .byte(max)
                .byte(0xFF)
                .byte(0xFF)
                .byte(w.hud_slot)
                .byte(w.hud_pos)
                .byte(w.id)
                .byte(w.flags)
                .finish()
        })
        .collect()
}

/// `svc_updateuserinfo` without the private (`_`-prefixed) keys. An empty
/// `userinfo` clears the slot on the client.
pub fn write_userinfo(m: &mut ByteWriter, slot: usize, user_id: i32, userinfo: &[u8]) {
    let public: Vec<u8> = goldsrc_proto::info::pairs(userinfo)
        .filter(|(k, _)| !k.starts_with(b"_"))
        .flat_map(|(k, v)| [&b"\\"[..], k, b"\\", v].concat())
        .collect();
    m.u8(svc::UPDATEUSERINFO)
        .u8(slot as u8)
        .i32(user_id)
        .cstr(public)
        .bytes(&[0; 16]);
}

fn write_entity_header(bits: &mut BitWriter, num: usize, previous: usize) {
    if num == previous + 1 {
        bits.write_bit(true);
    } else {
        bits.write_bit(false);
        write_entity_number(bits, num, previous);
    }
    bits.write_bit(false); // not a custom (beam) entity
    bits.write_bit(false); // no delta from an earlier entity in this packet
}

fn write_delta_header(bits: &mut BitWriter, num: usize, previous: usize, remove: bool) {
    bits.write_bit(remove);
    write_entity_number(bits, num, previous);
    if !remove {
        bits.write_bit(false); // not a custom (beam) entity
    }
}

fn write_entity_number(bits: &mut BitWriter, num: usize, previous: usize) {
    let diff = num - previous;
    if (1..=63).contains(&diff) {
        bits.write_bit(false);
        bits.write_bits(diff as u32, 6);
    } else {
        bits.write_bit(true);
        bits.write_bits(num as u32, 11);
    }
}

fn world_state(desc: &DeltaDescription) -> Record {
    let mut s = Record::zeroed(desc);
    set_num(desc, &mut s, "modelindex", 1.0);
    set_num(desc, &mut s, "solid", SOLID_BSP as f32);
    set_num(desc, &mut s, "movetype", MOVETYPE_PUSH as f32);
    s
}

fn brush_state(desc: &DeltaDescription, b: &BrushEntity) -> Record {
    let mut s = Record::zeroed(desc);
    set_num(desc, &mut s, "modelindex", b.submodel as f32 + 1.0);
    set_vec(desc, &mut s, "origin", b.origin);
    set_vec(desc, &mut s, "angles", b.angles);
    set_vec(desc, &mut s, "mins", b.mins);
    set_vec(desc, &mut s, "maxs", b.maxs);
    set_num(desc, &mut s, "solid", b.solid as f32);
    set_num(desc, &mut s, "skin", b.skin as f32);
    set_num(desc, &mut s, "movetype", MOVETYPE_PUSH as f32);
    set_num(desc, &mut s, "rendermode", b.rendermode as f32);
    set_num(desc, &mut s, "renderamt", b.renderamt as f32);
    set_num(desc, &mut s, "renderfx", b.renderfx as f32);
    for (channel, value) in ["r", "g", "b"].iter().zip(b.rendercolor) {
        set_num(
            desc,
            &mut s,
            &format!("rendercolor.{channel}"),
            value as f32,
        );
    }
    set_num(desc, &mut s, "framerate", 1.0);
    set_num(desc, &mut s, "frame", b.frame as f32);
    s
}

fn set_num(desc: &DeltaDescription, record: &mut Record, name: &str, value: f32) {
    let Some(field) = desc.field(name) else {
        return;
    };
    let v = match field.kind {
        FieldKind::Float | FieldKind::Angle | FieldKind::TimeWindow8 | FieldKind::TimeWindowBig => {
            Value::Float(value)
        }
        _ => Value::Int(value as i32),
    };
    record.set_named(desc, name, v);
}

fn set_vec(desc: &DeltaDescription, record: &mut Record, name: &str, v: [f32; 3]) {
    for (i, c) in v.into_iter().enumerate() {
        set_num(desc, record, &format!("{name}[{i}]"), c);
    }
}

const MAX_VIEW_DISTANCE: f32 = 4096.0;

pub(crate) fn write_movevars(m: &mut ByteWriter, v: &MoveVars, sky_name: &str) {
    m.u8(svc::NEWMOVEVARS);
    for f in [
        v.gravity,
        v.stopspeed,
        v.maxspeed,
        v.spectator_maxspeed,
        v.accelerate,
        v.airaccelerate,
        v.wateraccelerate,
        v.friction,
        v.edgefriction,
        v.waterfriction,
        v.entgravity,
        v.bounce,
        v.stepsize,
        v.maxvelocity,
        MAX_VIEW_DISTANCE,
        0.0, // wave height
    ] {
        m.f32(f);
    }
    m.u8(u8::from(v.footsteps));
    m.f32(v.rollangle).f32(v.rollspeed);
    for _ in 0..6 {
        m.f32(0.0); // sky colour and sky vector
    }
    m.cstr(sky_name);
}

pub(crate) fn hires_angle(a: f32) -> u16 {
    ((f64::from(a).rem_euclid(360.0) * 65536.0 / 360.0) as i64 & 0xFFFF) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_messages_fit_the_id_space() {
        assert_eq!(USER_MESSAGES.len(), 84);
        assert!(
            USER_MESSAGES
                .iter()
                .all(|(n, s)| n.len() <= 14 && *s <= 192)
        );
    }

    #[test]
    fn entity_header_encodings() {
        let mut b = BitWriter::new();
        write_entity_header(&mut b, 1, 0);
        assert_eq!(b.bit_len(), 3);
        let mut b = BitWriter::new();
        write_entity_header(&mut b, 40, 1);
        assert_eq!(b.bit_len(), 1 + 1 + 6 + 2);
        let mut b = BitWriter::new();
        write_entity_header(&mut b, 500, 1);
        assert_eq!(b.bit_len(), 1 + 1 + 11 + 2);

        let mut b = BitWriter::new();
        write_delta_header(&mut b, 1, 0, false);
        assert_eq!(b.bit_len(), 1 + 1 + 6 + 1);
        let mut b = BitWriter::new();
        write_delta_header(&mut b, 300, 2, true);
        assert_eq!(b.bit_len(), 1 + 1 + 11);
    }

    #[test]
    fn hires_angles() {
        assert_eq!(hires_angle(0.0), 0);
        assert_eq!(hires_angle(90.0), 16384);
        assert_eq!(hires_angle(-90.0), 49152);
    }
}
