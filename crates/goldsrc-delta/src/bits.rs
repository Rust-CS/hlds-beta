//! GoldSrc bit streams.
//!
//! Bits are packed least-significant first: the first bit written lands in
//! bit 0 of the first byte, and a multi-bit value is emitted starting from its
//! lowest bit. A bit section embedded in a byte message always occupies
//! `max(1, ceil(bits / 8))` bytes; unused high bits of the last byte are zero.

use crate::Error;

/// Longest NUL-terminated string a [`BitReader`] accepts, matching the
/// engine's static read buffer.
pub const MAX_BIT_STRING: usize = 8192;

fn low_mask(bits: u32) -> u32 {
    if bits >= 32 {
        u32::MAX
    } else {
        (1 << bits) - 1
    }
}

#[derive(Debug, Clone, Default)]
pub struct BitWriter {
    bytes: Vec<u8>,
    bit_len: usize,
}

impl BitWriter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn bit_len(&self) -> usize {
        self.bit_len
    }

    /// Writes the low `bits` bits of `value` (`bits` is capped at 32).
    /// Values that do not fit saturate to the all-ones pattern, as the engine does.
    pub fn write_bits(&mut self, value: u32, bits: u32) {
        let bits = bits.min(32);
        let value = value.min(low_mask(bits));
        for i in 0..bits {
            self.push_bit(value >> i & 1 != 0);
        }
    }

    pub fn write_bit(&mut self, bit: bool) {
        self.push_bit(bit);
    }

    /// Sign-magnitude: one sign bit, then `bits - 1` bits of magnitude.
    /// Out-of-range values clamp to `±(2^(bits-1) - 1)`.
    pub fn write_sbits(&mut self, value: i32, bits: u32) {
        if bits == 0 {
            return;
        }
        let bits = bits.min(32);
        let mut v = value;
        if bits < 32 {
            let max = (1i32 << (bits - 1)) - 1;
            v = v.clamp(-max, max);
        }
        self.write_bit(v < 0);
        self.write_bits(v.unsigned_abs(), bits - 1);
    }

    /// Bytes up to (not including) the first NUL, then a NUL.
    pub fn write_bit_string(&mut self, s: &[u8]) {
        for &b in s.iter().take_while(|&&b| b != 0) {
            self.write_bits(b.into(), 8);
        }
        self.write_bits(0, 8);
    }

    pub fn write_bit_data(&mut self, data: &[u8]) {
        for &b in data {
            self.write_bits(b.into(), 8);
        }
    }

    /// Angle in degrees quantised to `bits` bits of a full turn (`bits` <= 22).
    pub fn write_bit_angle(&mut self, angle: f32, bits: u32) {
        let bits = bits.min(22);
        let steps = 1u32 << bits;
        let scaled = (f64::from(steps) * (f64::from(angle) % 360.0)) as i32 / 360;
        self.write_bits(scaled as u32 & (steps - 1), bits);
    }

    /// Coordinate: has-integer bit, has-fraction bit, then (if either) a sign
    /// bit, 12 integer bits and 3 fraction bits as flagged.
    pub fn write_bit_coord(&mut self, f: f32) {
        let int_part = (f as i32).unsigned_abs();
        self.write_bit(int_part != 0);
        // The engine derives the fraction as `abs((int)f * 8) & 7`, which is
        // always 0, so it never sends one; we stay bit-identical.
        self.write_bit(false);
        if int_part != 0 {
            self.write_bit(f <= -0.125);
            self.write_bits(int_part, 12);
        }
    }

    pub fn write_bit_vec3_coord(&mut self, v: [f32; 3]) {
        let present = v.map(|c| c <= -0.125 || c >= 0.125);
        for p in present {
            self.write_bit(p);
        }
        for (c, p) in v.into_iter().zip(present) {
            if p {
                self.write_bit_coord(c);
            }
        }
    }

    /// The bytes of the finished bit section (at least one byte).
    pub fn finish(self) -> Vec<u8> {
        let mut bytes = self.bytes;
        if bytes.is_empty() {
            bytes.push(0);
        }
        bytes
    }

    fn push_bit(&mut self, bit: bool) {
        let byte = self.bit_len / 8;
        if byte == self.bytes.len() {
            self.bytes.push(0);
        }
        if bit {
            self.bytes[byte] |= 1 << (self.bit_len % 8);
        }
        self.bit_len += 1;
    }
}

#[derive(Debug, Clone)]
pub struct BitReader<'a> {
    data: &'a [u8],
    bit_pos: usize,
}

impl<'a> BitReader<'a> {
    /// `data` starts at the first byte of the bit section.
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, bit_pos: 0 }
    }

    pub fn bit_pos(&self) -> usize {
        self.bit_pos
    }

    pub fn bits_left(&self) -> usize {
        self.data.len() * 8 - self.bit_pos
    }

    pub fn read_bits(&mut self, bits: u32) -> Result<u32, Error> {
        if bits > 32 {
            return Err(Error::InvalidWidth(bits));
        }
        if bits as usize > self.bits_left() {
            return Err(Error::Overrun);
        }
        let mut v = 0u32;
        for i in 0..bits {
            let pos = self.bit_pos;
            if self.data[pos / 8] >> (pos % 8) & 1 != 0 {
                v |= 1 << i;
            }
            self.bit_pos += 1;
        }
        Ok(v)
    }

    pub fn read_bit(&mut self) -> Result<bool, Error> {
        Ok(self.read_bits(1)? != 0)
    }

    pub fn read_sbits(&mut self, bits: u32) -> Result<i32, Error> {
        if bits == 0 || bits > 32 {
            return Err(Error::InvalidWidth(bits));
        }
        let negative = self.read_bit()?;
        let magnitude = self.read_bits(bits - 1)? as i32;
        Ok(if negative { -magnitude } else { magnitude })
    }

    pub fn read_bit_string(&mut self) -> Result<Vec<u8>, Error> {
        let mut out = Vec::new();
        loop {
            let b = self.read_bits(8)? as u8;
            if b == 0 {
                return Ok(out);
            }
            if out.len() == MAX_BIT_STRING - 1 {
                return Err(Error::StringTooLong);
            }
            out.push(b);
        }
    }

    pub fn read_bit_data(&mut self, len: usize) -> Result<Vec<u8>, Error> {
        if len * 8 > self.bits_left() {
            return Err(Error::Overrun);
        }
        (0..len).map(|_| Ok(self.read_bits(8)? as u8)).collect()
    }

    pub fn read_bit_angle(&mut self, bits: u32) -> Result<f32, Error> {
        if bits > 22 {
            return Err(Error::InvalidWidth(bits));
        }
        let raw = self.read_bits(bits)?;
        Ok((f64::from(raw) * (360.0 / f64::from(1u32 << bits))) as f32)
    }

    pub fn read_bit_coord(&mut self) -> Result<f32, Error> {
        let has_int = self.read_bit()?;
        let has_frac = self.read_bit()?;
        if !has_int && !has_frac {
            return Ok(0.0);
        }
        let negative = self.read_bit()?;
        let int_part = if has_int { self.read_bits(12)? } else { 0 };
        let frac_part = if has_frac { self.read_bits(3)? } else { 0 };
        let v = (f64::from(frac_part) / 8.0 + f64::from(int_part)) as f32;
        Ok(if negative { -v } else { v })
    }

    /// Components whose presence bit is clear are left as 0.
    pub fn read_bit_vec3_coord(&mut self) -> Result<[f32; 3], Error> {
        let present = [self.read_bit()?, self.read_bit()?, self.read_bit()?];
        let mut v = [0.0; 3];
        for (c, p) in v.iter_mut().zip(present) {
            if p {
                *c = self.read_bit_coord()?;
            }
        }
        Ok(v)
    }

    /// Ends the bit section; returns how many bytes of the enclosing message
    /// it occupied.
    pub fn finish(self) -> Result<usize, Error> {
        if self.data.is_empty() {
            return Err(Error::Overrun);
        }
        Ok(self.bit_pos.div_ceil(8).max(1))
    }
}
