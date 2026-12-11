//! GoldSrc (protocol 48) wire formats. No I/O, no clocks.

pub mod bytes;
pub mod info;
pub mod messages;
pub mod munge;
pub mod netchan;
pub mod oob;
pub mod text;

pub const PROTOCOL_VERSION: i32 = 48;
pub const EXTENDED_PROTOCOL_VERSION: i32 = 248;
pub const LEGACY_MAX_PLAYERS: u8 = 32;
pub const MAX_PLAYERS: u8 = 100;

pub fn protocol_for_slots(max_players: u8) -> i32 {
    if max_players > LEGACY_MAX_PLAYERS {
        EXTENDED_PROTOCOL_VERSION
    } else {
        PROTOCOL_VERSION
    }
}

pub fn ping_slot_bits(protocol: i32) -> u32 {
    if protocol == EXTENDED_PROTOCOL_VERSION { 7 } else { 5 }
}

pub const OOB_MARKER: [u8; 4] = [0xFF; 4];
