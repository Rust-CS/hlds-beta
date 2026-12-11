//! Static weapon and ammo data. Ids, HUD slots and ammo ids are fixed by the
//! client; the firing numbers are what its prediction code uses.

pub const KNIFE: u8 = 29;
pub const GLOCK18: u8 = 17;
pub const USP: u8 = 16;
pub const DEAGLE: u8 = 26;
pub const AK47: u8 = 28;
pub const M4A1: u8 = 22;
pub const AWP: u8 = 18;
pub const P228: u8 = 1;
pub const SCOUT: u8 = 3;
pub const HEGRENADE: u8 = 4;
pub const XM1014: u8 = 5;
pub const C4: u8 = 6;
pub const MAC10: u8 = 7;
pub const AUG: u8 = 8;
pub const SMOKEGRENADE: u8 = 9;
pub const ELITE: u8 = 10;
pub const FIVESEVEN: u8 = 11;
pub const UMP45: u8 = 12;
pub const SG550: u8 = 13;
pub const GALIL: u8 = 14;
pub const FAMAS: u8 = 15;
pub const MP5NAVY: u8 = 19;
pub const M249: u8 = 20;
pub const M3: u8 = 21;
pub const TMP: u8 = 23;
pub const G3SG1: u8 = 24;
pub const FLASHBANG: u8 = 25;
pub const SG552: u8 = 27;
pub const P90: u8 = 30;

/// The suit bit; CS sets it on every spawn.
pub const SUIT_BIT: u32 = 1 << 31;

pub struct Ammo {
    pub id: u8,
    pub name: &'static str,
    pub max: i32,
    pub buy_amount: i32,
    pub buy_price: i32,
}

pub const AMMO: [Ammo; 14] = [
    Ammo {
        id: 1,
        name: "338Magnum",
        max: 30,
        buy_amount: 10,
        buy_price: 125,
    },
    Ammo {
        id: 2,
        name: "762Nato",
        max: 90,
        buy_amount: 30,
        buy_price: 80,
    },
    Ammo {
        id: 3,
        name: "556NatoBox",
        max: 200,
        buy_amount: 30,
        buy_price: 60,
    },
    Ammo {
        id: 4,
        name: "556Nato",
        max: 90,
        buy_amount: 30,
        buy_price: 60,
    },
    Ammo {
        id: 5,
        name: "buckshot",
        max: 32,
        buy_amount: 8,
        buy_price: 65,
    },
    Ammo {
        id: 6,
        name: "45ACP",
        max: 100,
        buy_amount: 12,
        buy_price: 25,
    },
    Ammo {
        id: 7,
        name: "57mm",
        max: 100,
        buy_amount: 50,
        buy_price: 50,
    },
    Ammo {
        id: 8,
        name: "50AE",
        max: 35,
        buy_amount: 7,
        buy_price: 40,
    },
    Ammo {
        id: 9,
        name: "357SIG",
        max: 52,
        buy_amount: 13,
        buy_price: 50,
    },
    Ammo {
        id: 10,
        name: "9mm",
        max: 120,
        buy_amount: 30,
        buy_price: 20,
    },
    Ammo {
        id: 11,
        name: "Flashbang",
        max: 2,
        buy_amount: 1,
        buy_price: 200,
    },
    Ammo {
        id: 12,
        name: "HEGrenade",
        max: 1,
        buy_amount: 1,
        buy_price: 300,
    },
    Ammo {
        id: 13,
        name: "SmokeGrenade",
        max: 1,
        buy_amount: 1,
        buy_price: 300,
    },
    Ammo {
        id: 14,
        name: "C4",
        max: 1,
        buy_amount: 0,
        buy_price: 0,
    },
];

pub fn ammo(id: u8) -> Option<&'static Ammo> {
    AMMO.iter().find(|a| a.id == id)
}

/// Inventory slots: primary, pistol, knife, grenade, C4 (HUD slot + 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Primary,
    Pistol,
    Knife,
    Grenade,
    C4,
}

pub struct Weapon {
    pub id: u8,
    /// Without the `weapon_` prefix.
    pub name: &'static str,
    /// Ammo id, 0 for none.
    pub ammo: u8,
    pub hud_slot: u8,
    pub hud_pos: u8,
    pub flags: u8,
    /// -1 for weapons without a clip.
    pub clip: i32,
    pub weight: i32,
    pub price: i32,
    /// File stem of the v_/p_/w_ models.
    pub model: &'static str,
    /// Third-person animation family (`ref_aim_<ext>`).
    pub ext: &'static str,
    pub max_speed: f32,
    /// Share of the damage armor absorbs from this weapon.
    pub armor_ratio: f32,
}

impl Weapon {
    pub fn slot(&self) -> Slot {
        match self.hud_slot {
            0 => Slot::Primary,
            1 => Slot::Pistol,
            2 => Slot::Knife,
            3 => Slot::Grenade,
            _ => Slot::C4,
        }
    }

    pub fn class_name(&self) -> String {
        format!("weapon_{}", self.name)
    }
}

macro_rules! w {
    ($id:expr, $name:expr, $ammo:expr, $slot:expr, $pos:expr, $flags:expr, $clip:expr, $weight:expr,
     $price:expr, $model:expr, $ext:expr, $speed:expr, $ratio:expr) => {
        Weapon {
            id: $id,
            name: $name,
            ammo: $ammo,
            hud_slot: $slot,
            hud_pos: $pos,
            flags: $flags,
            clip: $clip,
            weight: $weight,
            price: $price,
            model: $model,
            ext: $ext,
            max_speed: $speed,
            armor_ratio: $ratio,
        }
    };
}

/// Every weapon the client knows, by id (2 and 31 do not exist).
pub const WEAPONS: [Weapon; 29] = [
    w!(
        1,
        "p228",
        9,
        1,
        3,
        0,
        13,
        5,
        600,
        "p228",
        "onehanded",
        250.0,
        0.625
    ),
    w!(
        3, "scout", 2, 0, 9, 0, 10, 30, 2750, "scout", "rifle", 260.0, 0.85
    ),
    w!(
        4,
        "hegrenade",
        12,
        3,
        1,
        24,
        -1,
        2,
        300,
        "hegrenade",
        "grenade",
        250.0,
        0.5
    ),
    w!(
        5, "xm1014", 5, 0, 12, 0, 7, 20, 3000, "xm1014", "m249", 240.0, 0.5
    ),
    w!(6, "c4", 14, 4, 3, 24, -1, 3, 0, "c4", "c4", 250.0, 0.5),
    w!(
        7,
        "mac10",
        6,
        0,
        13,
        0,
        30,
        25,
        1400,
        "mac10",
        "onehanded",
        250.0,
        0.475
    ),
    w!(
        8, "aug", 4, 0, 14, 0, 30, 25, 3500, "aug", "carbine", 240.0, 0.7
    ),
    w!(
        9,
        "smokegrenade",
        13,
        3,
        3,
        24,
        -1,
        1,
        300,
        "smokegrenade",
        "grenade",
        250.0,
        0.5
    ),
    w!(
        10,
        "elite",
        10,
        1,
        5,
        0,
        30,
        5,
        800,
        "elite",
        "dualpistols",
        250.0,
        0.525
    ),
    w!(
        11,
        "fiveseven",
        7,
        1,
        6,
        0,
        20,
        5,
        750,
        "fiveseven",
        "onehanded",
        250.0,
        0.75
    ),
    w!(
        12, "ump45", 6, 0, 15, 0, 25, 25, 1700, "ump45", "carbine", 250.0, 0.5
    ),
    w!(
        13, "sg550", 4, 0, 16, 0, 30, 20, 4200, "sg550", "rifle", 210.0, 0.725
    ),
    w!(
        14, "galil", 4, 0, 17, 0, 35, 25, 2000, "galil", "ak47", 240.0, 0.775
    ),
    w!(
        15, "famas", 4, 0, 18, 0, 25, 75, 2250, "famas", "carbine", 240.0, 0.7
    ),
    w!(
        16,
        "usp",
        6,
        1,
        4,
        0,
        12,
        5,
        500,
        "usp",
        "onehanded",
        250.0,
        0.5
    ),
    w!(
        17,
        "glock18",
        10,
        1,
        2,
        0,
        20,
        5,
        400,
        "glock18",
        "onehanded",
        250.0,
        0.525
    ),
    w!(
        18, "awp", 1, 0, 2, 0, 10, 30, 4750, "awp", "rifle", 210.0, 0.975
    ),
    w!(
        19, "mp5navy", 10, 0, 7, 0, 30, 25, 1500, "mp5", "mp5", 250.0, 0.5
    ),
    w!(
        20, "m249", 3, 0, 4, 0, 100, 25, 5750, "m249", "m249", 220.0, 0.75
    ),
    w!(
        21, "m3", 5, 0, 5, 0, 8, 20, 1700, "m3", "shotgun", 230.0, 0.5
    ),
    w!(
        22, "m4a1", 4, 0, 6, 0, 30, 25, 3100, "m4a1", "rifle", 230.0, 0.7
    ),
    w!(
        23,
        "tmp",
        10,
        0,
        11,
        0,
        30,
        25,
        1250,
        "tmp",
        "onehanded",
        250.0,
        0.5
    ),
    w!(
        24, "g3sg1", 2, 0, 3, 0, 20, 20, 5000, "g3sg1", "mp5", 210.0, 0.825
    ),
    w!(
        25,
        "flashbang",
        11,
        3,
        2,
        24,
        -1,
        1,
        200,
        "flashbang",
        "grenade",
        250.0,
        0.5
    ),
    w!(
        26,
        "deagle",
        8,
        1,
        1,
        0,
        7,
        7,
        650,
        "deagle",
        "onehanded",
        250.0,
        0.75
    ),
    w!(
        27, "sg552", 4, 0, 10, 0, 30, 25, 3500, "sg552", "mp5", 235.0, 0.7
    ),
    w!(
        28, "ak47", 2, 0, 1, 0, 30, 25, 2500, "ak47", "ak47", 221.0, 0.775
    ),
    w!(
        29, "knife", 0, 2, 1, 0, -1, 0, 0, "knife", "knife", 250.0, 0.85
    ),
    w!(
        30, "p90", 7, 0, 8, 0, 50, 26, 2350, "p90", "carbine", 245.0, 0.75
    ),
];

pub fn weapon(id: u8) -> Option<&'static Weapon> {
    WEAPONS.iter().find(|w| w.id == id)
}

pub fn by_name(name: &str) -> Option<&'static Weapon> {
    let name = name.strip_prefix("weapon_").unwrap_or(name);
    WEAPONS.iter().find(|w| w.name.eq_ignore_ascii_case(name))
}

/// Weapons whose firing code exists here; the others cannot be bought yet.
pub const PLAYABLE: [u8; 25] = [
    KNIFE, GLOCK18, USP, DEAGLE, P228, ELITE, FIVESEVEN, M3, XM1014, MAC10, TMP, MP5NAVY, UMP45,
    P90, GALIL, FAMAS, AK47, M4A1, SG552, AUG, SCOUT, AWP, G3SG1, SG550, M249,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bullet {
    Mm9,
    Acp45,
    Ae50,
    Nato762,
    Nato556,
    Magnum338,
    Mm57,
    Sig357,
    Buckshot,
}

impl Bullet {
    /// Penetration power and the distance after which a bullet stops penetrating.
    pub fn penetration(self) -> (i32, f32) {
        match self {
            Bullet::Mm9 => (21, 800.0),
            Bullet::Acp45 => (15, 500.0),
            Bullet::Ae50 => (30, 1000.0),
            Bullet::Nato762 => (39, 5000.0),
            Bullet::Nato556 => (35, 4000.0),
            Bullet::Magnum338 => (45, 8000.0),
            Bullet::Mm57 => (30, 2000.0),
            Bullet::Sig357 => (25, 800.0),
            Bullet::Buckshot => (0, 0.0),
        }
    }
}

/// View model sequences the server has to keep in step with the client.
pub struct Anims {
    pub idle: i32,
    pub draw: i32,
    pub reload: i32,
}

/// `silenced` selects the silencer variants of the usp and m4a1.
pub fn anims(id: u8, silenced: bool) -> Anims {
    let (idle, draw, reload) = match (id, silenced) {
        (KNIFE, _) => (0, 3, 0),
        (GLOCK18, _) => (0, 8, 7),
        (USP, true) => (0, 6, 5),
        (USP, false) => (8, 14, 13),
        (DEAGLE, _) => (0, 5, 4),
        (AK47, _) => (0, 2, 1),
        (M4A1, true) => (0, 5, 4),
        (M4A1, false) => (7, 12, 11),
        (AWP, _) => (0, 5, 4),
        (P228, _) => (0, 6, 5),
        (ELITE, _) => (0, 15, 14),
        (FIVESEVEN, _) => (0, 5, 4),
        (MAC10 | TMP | MP5NAVY | UMP45 | P90 | GALIL | FAMAS | SG552 | AUG, _) => (0, 2, 1),
        (SCOUT | G3SG1 | SG550 | M249, _) => (0, 4, 3),
        (M3 | XM1014, _) => (0, 6, 5),
        _ => (0, 0, 0),
    };
    Anims { idle, draw, reload }
}

pub fn reload_time(id: u8) -> f32 {
    match id {
        GLOCK18 | DEAGLE => 2.2,
        USP => 2.7,
        AK47 => 2.45,
        M4A1 => 3.05,
        AWP => 2.5,
        P228 | FIVESEVEN => 2.7,
        ELITE => 4.5,
        MAC10 => 3.15,
        TMP => 2.12,
        MP5NAVY => 2.63,
        UMP45 => 3.5,
        P90 => 3.4,
        GALIL => 2.45,
        FAMAS | AUG => 3.3,
        SG552 => 3.0,
        M249 => 4.7,
        SCOUT => 2.0,
        G3SG1 => 3.5,
        SG550 => 3.35,
        _ => 0.0,
    }
}

/// Accuracy of a new weapon and after deploying.
pub fn base_accuracy(id: u8) -> f32 {
    match id {
        GLOCK18 | DEAGLE | P228 | SG550 => 0.9,
        USP | FIVESEVEN => 0.92,
        ELITE => 0.88,
        MAC10 => 0.15,
        AK47 | M4A1 | TMP | P90 | GALIL | FAMAS | SG552 | AUG | M249 | G3SG1 => 0.2,
        _ => 0.0,
    }
}

/// Accuracy a deploy sets, if it touches it at all.
pub fn deploy_accuracy(id: u8) -> Option<f32> {
    match id {
        SG550 | SCOUT | M3 | XM1014 => None,
        _ => Some(base_accuracy(id)),
    }
}

/// Some guns keep the spray count across weapon switches.
pub fn deploy_resets_shots(id: u8) -> bool {
    !matches!(
        id,
        MAC10 | MP5NAVY | UMP45 | P228 | ELITE | FIVESEVEN | SCOUT | G3SG1 | SG550 | M3 | XM1014
    )
}

/// Accuracy a reload sets, if it touches it at all.
pub fn reload_accuracy(id: u8) -> Option<f32> {
    match id {
        MAC10 | MP5NAVY | UMP45 | FAMAS | AUG => Some(0.0),
        SG550 | SCOUT => None,
        _ => Some(base_accuracy(id)),
    }
}

pub fn is_shotgun(id: u8) -> bool {
    matches!(id, M3 | XM1014)
}

pub fn is_sniper(id: u8) -> bool {
    matches!(id, SCOUT | G3SG1 | SG550 | AWP)
}

pub fn is_pistol(id: u8) -> bool {
    weapon(id).is_some_and(|w| w.slot() == Slot::Pistol)
}

/// What the client's event code for each gun is called.
pub fn event_name(id: u8) -> Option<&'static str> {
    Some(match id {
        GLOCK18 => "events/glock18.sc",
        USP => "events/usp.sc",
        DEAGLE => "events/deagle.sc",
        AK47 => "events/ak47.sc",
        M4A1 => "events/m4a1.sc",
        AWP => "events/awp.sc",
        KNIFE => "events/knife.sc",
        P228 => "events/p228.sc",
        ELITE => "events/elite_left.sc",
        FIVESEVEN => "events/fiveseven.sc",
        MAC10 => "events/mac10.sc",
        TMP => "events/tmp.sc",
        MP5NAVY => "events/mp5n.sc",
        UMP45 => "events/ump45.sc",
        P90 => "events/p90.sc",
        GALIL => "events/galil.sc",
        FAMAS => "events/famas.sc",
        SG552 => "events/sg552.sc",
        AUG => "events/aug.sc",
        M249 => "events/m249.sc",
        SCOUT => "events/scout.sc",
        G3SG1 => "events/g3sg1.sc",
        SG550 => "events/sg550.sc",
        M3 => "events/m3.sc",
        XM1014 => "events/xm1014.sc",
        _ => return None,
    })
}

pub const SHELL_MODELS: [&str; 4] = [
    "models/pshell.mdl",
    "models/rshell.mdl",
    "models/rshell_big.mdl",
    "models/shotgunshell.mdl",
];

pub const KNIFE_SOUNDS: [&str; 9] = [
    "weapons/knife_deploy1.wav",
    "weapons/knife_hit1.wav",
    "weapons/knife_hit2.wav",
    "weapons/knife_hit3.wav",
    "weapons/knife_hit4.wav",
    "weapons/knife_slash1.wav",
    "weapons/knife_slash2.wav",
    "weapons/knife_stab.wav",
    "weapons/knife_hitwall1.wav",
];

pub const OTHER_SOUNDS: [&str; 7] = [
    "weapons/reload1.wav",
    "weapons/reload3.wav",
    "weapons/dryfire_pistol.wav",
    "weapons/dryfire_rifle.wav",
    "weapons/zoom.wav",
    "items/gunpickup2.wav",
    "items/ammopickup2.wav",
];

pub const BOMB_SOUNDS: [&str; 10] = [
    "weapons/c4_plant.wav",
    "weapons/c4_beep1.wav",
    "weapons/c4_beep2.wav",
    "weapons/c4_beep3.wav",
    "weapons/c4_beep4.wav",
    "weapons/c4_beep5.wav",
    "weapons/c4_explode1.wav",
    "weapons/c4_disarm.wav",
    "weapons/c4_disarmed.wav",
    "common/wpn_select.wav",
];
pub const BOMB_MODELS: [&str; 4] = [
    "models/w_c4.mdl",
    "models/w_backpack.mdl",
    "sprites/ledglow.spr",
    "sprites/zerogxplode.spr",
];
pub const GRENADES: [u8; 3] = [HEGRENADE, FLASHBANG, SMOKEGRENADE];

pub const SPRITES: [&str; 5] = [
    "sprites/fexplo.spr",
    "sprites/eexplo.spr",
    "sprites/steam1.spr",
    "sprites/bubble.spr",
    "sprites/radio.spr",
];

pub const GRENADE_SOUNDS: [&str; 10] = [
    "weapons/he_bounce-1.wav",
    "weapons/grenade_hit1.wav",
    "weapons/grenade_hit2.wav",
    "weapons/grenade_hit3.wav",
    "weapons/debris1.wav",
    "weapons/debris2.wav",
    "weapons/debris3.wav",
    "weapons/flashbang-1.wav",
    "weapons/flashbang-2.wav",
    "weapons/sg_explode.wav",
];

/// Models precached for the playable weapons, in a fixed order.
pub fn models() -> Vec<String> {
    let mut out = Vec::new();
    for id in PLAYABLE.into_iter().chain(GRENADES).chain([C4]) {
        let w = weapon(id).unwrap();
        for prefix in ["v", "p", "w"] {
            out.push(format!("models/{prefix}_{}.mdl", w.model));
        }
    }
    out.extend(SHELL_MODELS.iter().map(|s| s.to_string()));
    out.extend(
        SPRITES
            .iter()
            .chain(&BOMB_MODELS)
            .chain(&GIB_MODELS)
            .chain(&crate::server::HOSTAGE_MODELS)
            .chain(&crate::server::ARMOUR_MODELS)
            .chain(&["sprites/bloodspray.spr", "sprites/blood.spr"])
            .map(|s| s.to_string()),
    );
    out
}

/// Event scripts in the order the stock game precaches them: the client keeps
/// the indices it saw first, so other servers' numbering has to match.
pub fn events() -> Vec<&'static str> {
    vec![
        "events/awp.sc",
        "events/g3sg1.sc",
        "events/ak47.sc",
        "events/scout.sc",
        "events/m249.sc",
        "events/m4a1.sc",
        "events/sg552.sc",
        "events/aug.sc",
        "events/sg550.sc",
        "events/m3.sc",
        "events/xm1014.sc",
        "events/usp.sc",
        "events/mac10.sc",
        "events/ump45.sc",
        "events/fiveseven.sc",
        "events/p90.sc",
        "events/deagle.sc",
        "events/p228.sc",
        "events/knife.sc",
        "events/glock18.sc",
        "events/mp5n.sc",
        "events/tmp.sc",
        "events/elite_left.sc",
        "events/elite_right.sc",
        "events/createexplo.sc",
        "events/createsmoke.sc",
        "events/galil.sc",
        "events/famas.sc",
        "events/decal_reset.sc",
    ]
}

pub const GIB_MODELS: [&str; 10] = [
    "models/glassgibs.mdl",
    "models/woodgibs.mdl",
    "models/metalplategibs.mdl",
    "models/fleshgibs.mdl",
    "models/cindergibs.mdl",
    "models/ceilinggibs.mdl",
    "models/computergibs.mdl",
    "models/rockgibs.mdl",
    "models/metalplategibs_green.mdl",
    "models/mil_crategibs.mdl",
];

pub const MAP_SOUNDS: [&str; 72] = [
    "debris/bustglass1.wav",
    "debris/bustglass2.wav",
    "debris/bustcrate1.wav",
    "debris/bustcrate2.wav",
    "debris/bustmetal1.wav",
    "debris/bustmetal2.wav",
    "debris/bustflesh1.wav",
    "debris/bustflesh2.wav",
    "debris/bustconcrete1.wav",
    "debris/bustconcrete2.wav",
    "debris/bustceiling.wav",
    "debris/glass1.wav",
    "debris/glass2.wav",
    "debris/glass3.wav",
    "debris/wood1.wav",
    "debris/wood2.wav",
    "debris/wood3.wav",
    "debris/metal1.wav",
    "debris/metal2.wav",
    "debris/metal3.wav",
    "debris/flesh1.wav",
    "debris/flesh2.wav",
    "debris/flesh3.wav",
    "debris/flesh5.wav",
    "debris/flesh6.wav",
    "debris/flesh7.wav",
    "debris/concrete1.wav",
    "debris/concrete2.wav",
    "debris/concrete3.wav",
    "doors/doormove1.wav",
    "doors/doormove2.wav",
    "doors/doormove3.wav",
    "doors/doormove4.wav",
    "doors/doormove5.wav",
    "doors/doormove6.wav",
    "doors/doormove7.wav",
    "doors/doormove8.wav",
    "doors/doormove9.wav",
    "doors/doormove10.wav",
    "doors/doorstop1.wav",
    "doors/doorstop2.wav",
    "doors/doorstop3.wav",
    "doors/doorstop4.wav",
    "doors/doorstop5.wav",
    "doors/doorstop6.wav",
    "doors/doorstop7.wav",
    "doors/doorstop8.wav",
    "buttons/button1.wav",
    "buttons/button2.wav",
    "buttons/button3.wav",
    "buttons/button4.wav",
    "buttons/button5.wav",
    "buttons/button6.wav",
    "buttons/button7.wav",
    "buttons/button8.wav",
    "buttons/button9.wav",
    "buttons/button10.wav",
    "buttons/button11.wav",
    "buttons/latchlocked1.wav",
    "buttons/latchunlocked1.wav",
    "buttons/lightswitch2.wav",
    "buttons/lever1.wav",
    "buttons/lever2.wav",
    "buttons/lever3.wav",
    "buttons/lever4.wav",
    "buttons/lever5.wav",
    "buttons/spark1.wav",
    "buttons/spark2.wav",
    "buttons/spark3.wav",
    "buttons/spark4.wav",
    "buttons/spark5.wav",
    "buttons/spark6.wav",
];

pub fn sounds() -> Vec<&'static str> {
    KNIFE_SOUNDS
        .iter()
        .chain(&OTHER_SOUNDS)
        .chain(&GRENADE_SOUNDS)
        .chain(&BOMB_SOUNDS)
        .chain(&MAP_SOUNDS)
        .chain(&crate::server::HOSTAGE_SOUNDS)
        .copied()
        .collect()
}

#[cfg(test)]
mod tests {

    #[test]
    fn every_gun_event_is_precached() {
        let list = events();
        for id in PLAYABLE {
            if let Some(e) = event_name(id) {
                assert!(list.contains(&e), "{e}");
            }
        }
        assert_eq!(
            list.iter().position(|e| *e == "events/glock18.sc"),
            Some(19)
        );
    }
    use super::*;

    #[test]
    fn ids_are_unique_and_named() {
        let mut ids: Vec<u8> = WEAPONS.iter().map(|w| w.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), WEAPONS.len());
        assert_eq!(by_name("weapon_ak47").unwrap().id, AK47);
        assert_eq!(by_name("mp5navy").unwrap().model, "mp5");
        for id in PLAYABLE {
            assert!(weapon(id).is_some());
        }
    }
}
