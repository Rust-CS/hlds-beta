//! Byte scrambling keyed by a sequence number (netchan passes only its low byte). Trailing bytes that don't fill
//! a 32-bit word are left as is.

/// `clc_move` payloads and file consistency data.
pub const MOVE: [u8; 16] = [
    0x7A, 0x64, 0x05, 0xF1, 0x1B, 0x9B, 0xA0, 0xB5, 0xCA, 0xED, 0x61, 0x0D, 0x4A, 0xDF, 0x8E, 0xC7,
];
/// Netchan payloads (everything after the 8-byte header).
pub const NETCHAN: [u8; 16] = [
    0x05, 0x61, 0x7A, 0xED, 0x1B, 0xCA, 0x0D, 0x9B, 0x4A, 0xF1, 0x64, 0xC7, 0xB5, 0x8E, 0xDF, 0xA0,
];
/// The map CRC inside `svc_serverinfo`.
pub const SERVERINFO: [u8; 16] = [
    0x20, 0x07, 0x13, 0x61, 0x03, 0x45, 0x17, 0x72, 0x0A, 0x2D, 0x48, 0x0C, 0x4A, 0x12, 0xA9, 0xB5,
];

fn word_mask(table: &[u8; 16], word: usize) -> u32 {
    let byte = |j: usize| 0xA5 | (j << j) as u8 | j as u8 | table[(word + j) & 0x0F];
    u32::from_le_bytes([byte(0), byte(1), byte(2), byte(3)])
}

fn for_each_word(data: &mut [u8], f: impl Fn(usize, u32) -> u32) {
    for (i, chunk) in data.chunks_exact_mut(4).enumerate() {
        let w = u32::from_le_bytes(chunk.try_into().unwrap());
        chunk.copy_from_slice(&f(i, w).to_le_bytes());
    }
}

pub fn munge_with(table: &[u8; 16], data: &mut [u8], seq: u32) {
    for_each_word(data, |i, w| {
        (w ^ !seq).swap_bytes() ^ word_mask(table, i) ^ seq
    });
}

pub fn unmunge_with(table: &[u8; 16], data: &mut [u8], seq: u32) {
    for_each_word(data, |i, w| {
        (w ^ seq ^ word_mask(table, i)).swap_bytes() ^ !seq
    });
}

pub fn munge(data: &mut [u8], sequence: u32) {
    munge_with(&NETCHAN, data, sequence);
}

pub fn unmunge(data: &mut [u8], sequence: u32) {
    unmunge_with(&NETCHAN, data, sequence);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_any_length() {
        for len in 0..70 {
            let original: Vec<u8> = (0..len as u8).map(|b| b.wrapping_mul(37)).collect();
            for seq in [0, 1, 0x7F, 0xFF, 0x1234_5678] {
                let mut data = original.clone();
                munge(&mut data, seq);
                if len >= 4 {
                    assert_ne!(data, original);
                }
                assert_eq!(data[len / 4 * 4..], original[len / 4 * 4..]);
                unmunge(&mut data, seq);
                assert_eq!(data, original);
            }
        }
    }

    #[test]
    fn whole_sequence_is_the_key() {
        let mut low = [1u8, 2, 3, 4];
        let mut full = low;
        munge_with(&MOVE, &mut low, 0x34);
        munge_with(&MOVE, &mut full, 0x1234);
        assert_ne!(low, full);
    }

    #[test]
    fn masks_match_reference_constants() {
        let expected = [
            0xFFFF_E7A5,
            0xBFEF_FFE5,
            0xFFBF_EFFF,
            0xBFEF_BFED,
            0xBFAF_EFBF,
        ];
        for (i, e) in expected.into_iter().enumerate() {
            assert_eq!(word_mask(&NETCHAN, i), e, "word {i}");
        }
    }

    #[test]
    fn serverinfo_table_roundtrip() {
        let mut crc = 1_159_425_449u32.to_le_bytes();
        munge_with(&SERVERINFO, &mut crc, 0xFF);
        assert_ne!(u32::from_le_bytes(crc), 1_159_425_449);
        unmunge_with(&SERVERINFO, &mut crc, 0xFF);
        assert_eq!(u32::from_le_bytes(crc), 1_159_425_449);
    }
}
