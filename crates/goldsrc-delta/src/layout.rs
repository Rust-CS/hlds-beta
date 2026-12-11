//! Member offsets of the engine's C structs (32-bit x86 layout), which the
//! server transmits in delta descriptions.

#[derive(Clone, Copy)]
enum C {
    /// Any 4-byte int or float.
    Dword,
    I16,
    U8,
    Vec3,
    Color24,
    Array(u8),
    Chars(u16),
}

impl C {
    fn size_align(self) -> (usize, usize) {
        match self {
            C::Dword => (4, 4),
            C::I16 => (2, 2),
            C::U8 => (1, 1),
            C::Vec3 => (12, 4),
            C::Color24 => (3, 1),
            C::Array(n) => (n.into(), 1),
            C::Chars(n) => (n.into(), 1),
        }
    }
}

use C::*;

const ENTITY_STATE: &[(&str, C)] = &[
    ("entityType", Dword),
    ("number", Dword),
    ("msg_time", Dword),
    ("messagenum", Dword),
    ("origin", Vec3),
    ("angles", Vec3),
    ("modelindex", Dword),
    ("sequence", Dword),
    ("frame", Dword),
    ("colormap", Dword),
    ("skin", I16),
    ("solid", I16),
    ("effects", Dword),
    ("scale", Dword),
    ("eflags", U8),
    ("rendermode", Dword),
    ("renderamt", Dword),
    ("rendercolor", Color24),
    ("renderfx", Dword),
    ("movetype", Dword),
    ("animtime", Dword),
    ("framerate", Dword),
    ("body", Dword),
    ("controller", Array(4)),
    ("blending", Array(4)),
    ("velocity", Vec3),
    ("mins", Vec3),
    ("maxs", Vec3),
    ("aiment", Dword),
    ("owner", Dword),
    ("friction", Dword),
    ("gravity", Dword),
    ("team", Dword),
    ("playerclass", Dword),
    ("health", Dword),
    ("spectator", Dword),
    ("weaponmodel", Dword),
    ("gaitsequence", Dword),
    ("basevelocity", Vec3),
    ("usehull", Dword),
    ("oldbuttons", Dword),
    ("onground", Dword),
    ("iStepLeft", Dword),
    ("flFallVelocity", Dword),
    ("fov", Dword),
    ("weaponanim", Dword),
    ("startpos", Vec3),
    ("endpos", Vec3),
    ("impacttime", Dword),
    ("starttime", Dword),
    ("iuser1", Dword),
    ("iuser2", Dword),
    ("iuser3", Dword),
    ("iuser4", Dword),
    ("fuser1", Dword),
    ("fuser2", Dword),
    ("fuser3", Dword),
    ("fuser4", Dword),
    ("vuser1", Vec3),
    ("vuser2", Vec3),
    ("vuser3", Vec3),
    ("vuser4", Vec3),
];

const CLIENT_DATA: &[(&str, C)] = &[
    ("origin", Vec3),
    ("velocity", Vec3),
    ("viewmodel", Dword),
    ("punchangle", Vec3),
    ("flags", Dword),
    ("waterlevel", Dword),
    ("watertype", Dword),
    ("view_ofs", Vec3),
    ("health", Dword),
    ("bInDuck", Dword),
    ("weapons", Dword),
    ("flTimeStepSound", Dword),
    ("flDuckTime", Dword),
    ("flSwimTime", Dword),
    ("waterjumptime", Dword),
    ("maxspeed", Dword),
    ("fov", Dword),
    ("weaponanim", Dword),
    ("m_iId", Dword),
    ("ammo_shells", Dword),
    ("ammo_nails", Dword),
    ("ammo_cells", Dword),
    ("ammo_rockets", Dword),
    ("m_flNextAttack", Dword),
    ("tfstate", Dword),
    ("pushmsec", Dword),
    ("deadflag", Dword),
    ("physinfo", Chars(256)),
    ("iuser1", Dword),
    ("iuser2", Dword),
    ("iuser3", Dword),
    ("iuser4", Dword),
    ("fuser1", Dword),
    ("fuser2", Dword),
    ("fuser3", Dword),
    ("fuser4", Dword),
    ("vuser1", Vec3),
    ("vuser2", Vec3),
    ("vuser3", Vec3),
    ("vuser4", Vec3),
];

const USERCMD: &[(&str, C)] = &[
    ("lerp_msec", I16),
    ("msec", U8),
    ("viewangles", Vec3),
    ("forwardmove", Dword),
    ("sidemove", Dword),
    ("upmove", Dword),
    ("lightlevel", U8),
    ("buttons", I16),
    ("impulse", U8),
    ("weaponselect", U8),
    ("impact_index", Dword),
    ("impact_position", Vec3),
];

const WEAPON_DATA: &[(&str, C)] = &[
    ("m_iId", Dword),
    ("m_iClip", Dword),
    ("m_flNextPrimaryAttack", Dword),
    ("m_flNextSecondaryAttack", Dword),
    ("m_flTimeWeaponIdle", Dword),
    ("m_fInReload", Dword),
    ("m_fInSpecialReload", Dword),
    ("m_flNextReload", Dword),
    ("m_flPumpTime", Dword),
    ("m_fReloadTime", Dword),
    ("m_fAimedDamage", Dword),
    ("m_fNextAimBonus", Dword),
    ("m_fInZoom", Dword),
    ("m_iWeaponState", Dword),
    ("iuser1", Dword),
    ("iuser2", Dword),
    ("iuser3", Dword),
    ("iuser4", Dword),
    ("fuser1", Dword),
    ("fuser2", Dword),
    ("fuser3", Dword),
    ("fuser4", Dword),
];

const EVENT_ARGS: &[(&str, C)] = &[
    ("flags", Dword),
    ("entindex", Dword),
    ("origin", Vec3),
    ("angles", Vec3),
    ("velocity", Vec3),
    ("ducking", Dword),
    ("fparam1", Dword),
    ("fparam2", Dword),
    ("iparam1", Dword),
    ("iparam2", Dword),
    ("bparam1", Dword),
    ("bparam2", Dword),
];

fn members(type_name: &str) -> Option<&'static [(&'static str, C)]> {
    let t = type_name.to_ascii_lowercase();
    Some(match t.as_str() {
        "entity_state_t" | "entity_state_player_t" | "custom_entity_state_t" => ENTITY_STATE,
        "clientdata_t" => CLIENT_DATA,
        "usercmd_t" => USERCMD,
        "weapon_data_t" => WEAPON_DATA,
        "event_t" => EVENT_ARGS,
        _ => return None,
    })
}

/// Whether `type_name` is one of the engine's delta-encoded struct types.
pub fn is_known_type(type_name: &str) -> bool {
    members(type_name).is_some()
}

/// Offset of `field` (e.g. `origin[2]`, `rendercolor.g`) within the struct
/// that `type_name` encodes. Names compare case-insensitively.
pub fn field_offset(type_name: &str, field: &str) -> Option<u16> {
    let (base, sub) = match field.find(['[', '.']) {
        Some(i) => (&field[..i], Some(&field[i..])),
        None => (field, None),
    };
    let mut offset = 0usize;
    for &(name, ty) in members(type_name)? {
        let (size, align) = ty.size_align();
        offset = offset.next_multiple_of(align);
        if name.eq_ignore_ascii_case(base) {
            let elem = match (ty, sub) {
                (_, None) => 0,
                (Vec3, Some(s)) => index(s, 3)? * 4,
                (Array(n), Some(s)) => index(s, n.into())?,
                (Color24, Some(s)) => match s.to_ascii_lowercase().as_str() {
                    ".r" => 0,
                    ".g" => 1,
                    ".b" => 2,
                    _ => return None,
                },
                _ => return None,
            };
            return u16::try_from(offset + elem).ok();
        }
        offset += size;
    }
    None
}

fn index(sub: &str, len: usize) -> Option<usize> {
    let i: usize = sub.strip_prefix('[')?.strip_suffix(']')?.parse().ok()?;
    (i < len).then_some(i)
}
