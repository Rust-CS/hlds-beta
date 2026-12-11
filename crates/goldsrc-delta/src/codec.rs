//! Delta encoding of a record against a baseline.
//!
//! Wire format: 3 bits giving the mask length `n` (0..=7 bytes), `n` mask
//! bytes (bit `i` = field `i` was sent, little-endian), then every sent field
//! in description order.

use crate::Error;
use crate::bits::{BitReader, BitWriter};
use crate::desc::{DeltaDescription, DeltaField, FieldKind};

/// Bit `i` set = field `i` is (to be) transmitted.
pub type FieldMask = u64;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Int(i32),
    Float(f32),
    /// Raw bytes without the terminator; GoldSrc strings are not UTF-8.
    Str(Vec<u8>),
}

impl Value {
    pub fn str(s: &str) -> Self {
        Value::Str(s.as_bytes().to_vec())
    }

    pub fn as_i32(&self) -> i32 {
        match *self {
            Value::Int(i) => i,
            Value::Float(f) => f as i32,
            Value::Str(_) => 0,
        }
    }

    pub fn as_f32(&self) -> f32 {
        match *self {
            Value::Int(i) => i as f32,
            Value::Float(f) => f,
            Value::Str(_) => 0.0,
        }
    }

    pub fn as_bytes(&self) -> &[u8] {
        match self {
            Value::Str(s) => s,
            _ => &[],
        }
    }

    fn zero_for(kind: FieldKind) -> Self {
        match kind {
            FieldKind::Byte | FieldKind::Short | FieldKind::Integer => Value::Int(0),
            FieldKind::String => Value::Str(Vec::new()),
            _ => Value::Float(0.0),
        }
    }
}

/// Field values indexed like the description's fields. Missing entries read
/// as zero / empty.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Record {
    values: Vec<Option<Value>>,
}

impl Record {
    pub fn new() -> Self {
        Self::default()
    }

    /// Every field present with its type's zero value.
    pub fn zeroed(desc: &DeltaDescription) -> Self {
        Self {
            values: desc
                .fields()
                .iter()
                .map(|f| Some(Value::zero_for(f.kind)))
                .collect(),
        }
    }

    pub fn get(&self, index: usize) -> Option<&Value> {
        self.values.get(index)?.as_ref()
    }

    pub fn set(&mut self, index: usize, value: Value) {
        if index >= self.values.len() {
            self.values.resize(index + 1, None);
        }
        self.values[index] = Some(value);
    }

    /// Returns false when `desc` has no such field.
    pub fn set_named(&mut self, desc: &DeltaDescription, name: &str, value: Value) -> bool {
        match desc.index_of(name) {
            Some(i) => {
                self.set(i, value);
                true
            }
            None => false,
        }
    }

    pub fn get_named(&self, desc: &DeltaDescription, name: &str) -> Option<&Value> {
        self.get(desc.index_of(name)?)
    }

    fn int(&self, i: usize) -> i32 {
        self.get(i).map_or(0, Value::as_i32)
    }

    fn float(&self, i: usize) -> f32 {
        self.get(i).map_or(0.0, Value::as_f32)
    }

    /// Up to the first NUL, matching C string semantics.
    fn string(&self, i: usize) -> &[u8] {
        let s = self.get(i).map_or(&[][..], Value::as_bytes);
        s.split(|&b| b == 0).next().unwrap_or(s)
    }
}

/// Values the engine treats as "1.0" skip the multiply entirely.
fn is_unit(m: f32) -> bool {
    (0.9999..=1.0001).contains(&m)
}

/// Fields whose value in `to` differs from `from`, compared the way the
/// engine does: at storage width, time windows at their quantisation,
/// strings case-insensitively.
pub fn changed_fields(desc: &DeltaDescription, from: &Record, to: &Record) -> FieldMask {
    let mut mask = 0;
    for (i, f) in desc.fields().iter().enumerate() {
        let differs = match f.kind {
            FieldKind::Byte => from.int(i) as u8 != to.int(i) as u8,
            FieldKind::Short => from.int(i) as u16 != to.int(i) as u16,
            FieldKind::Integer => from.int(i) != to.int(i),
            FieldKind::Float | FieldKind::Angle => from.float(i).to_bits() != to.float(i).to_bits(),
            FieldKind::TimeWindow8 => {
                quantise(from.float(i), 100.0) != quantise(to.float(i), 100.0)
            }
            FieldKind::TimeWindowBig => {
                quantise(from.float(i), 1000.0) != quantise(to.float(i), 1000.0)
            }
            FieldKind::String => !from.string(i).eq_ignore_ascii_case(to.string(i)),
        };
        if differs {
            mask |= 1 << i;
        }
    }
    mask
}

fn quantise(v: f32, scale: f64) -> i32 {
    (f64::from(v) * scale) as i32
}

/// Encodes `to` against `from` at server time 0. See [`encode_at`].
pub fn encode(
    desc: &DeltaDescription,
    from: &Record,
    to: &Record,
    w: &mut BitWriter,
    force: bool,
) -> usize {
    encode_at(desc, from, to, w, force, 0.0)
}

/// Writes the delta when any field changed or `force` is set (then possibly
/// an empty header); otherwise writes nothing. `time` is the server time that
/// time-window fields are relative to. Returns the number of changed fields.
pub fn encode_at(
    desc: &DeltaDescription,
    from: &Record,
    to: &Record,
    w: &mut BitWriter,
    force: bool,
    time: f64,
) -> usize {
    let mask = changed_fields(desc, from, to);
    if mask != 0 || force {
        write_fields(desc, mask, to, w, time);
    }
    mask.count_ones() as usize
}

/// Writes the header for `mask` and the masked fields of `to`
/// unconditionally. Use after adjusting a [`changed_fields`] mask the way a
/// conditional encoder (e.g. `Entity_Encode`) would. Mask bits beyond the
/// description are ignored.
pub fn write_fields(
    desc: &DeltaDescription,
    mask: FieldMask,
    to: &Record,
    w: &mut BitWriter,
    time: f64,
) {
    let n = desc.len();
    let mask = if n >= 64 { mask } else { mask & ((1 << n) - 1) };
    let mask_bytes = if mask == 0 {
        0
    } else {
        (63 - mask.leading_zeros()) / 8 + 1
    };
    w.write_bits(mask_bytes, 3);
    for b in &mask.to_le_bytes()[..mask_bytes as usize] {
        w.write_bits((*b).into(), 8);
    }
    for (i, f) in desc.fields().iter().enumerate() {
        if mask >> i & 1 != 0 {
            write_field(f, to, i, w, time);
        }
    }
}

fn write_field(f: &DeltaField, rec: &Record, i: usize, w: &mut BitWriter, time: f64) {
    let pre = f64::from(f.premultiply);
    match f.kind {
        FieldKind::Byte | FieldKind::Short => {
            let raw = rec.int(i);
            let short = f.kind == FieldKind::Short;
            // Scaled then narrowed back to the storage type, as in C.
            if f.signed {
                let v = if short {
                    raw as i16 as f64
                } else {
                    raw as i8 as f64
                } * pre;
                let v = v as i32;
                let v = if short {
                    v as i16 as i32
                } else {
                    v as i8 as i32
                };
                w.write_sbits(v, f.bits);
            } else {
                let v = if short {
                    raw as u16 as f64
                } else {
                    raw as u8 as f64
                } * pre;
                let v = v as i64;
                let v = if short {
                    v as u16 as u32
                } else {
                    v as u8 as u32
                };
                w.write_bits(v, f.bits);
            }
        }
        FieldKind::Float => {
            let v = f64::from(rec.float(i)) * pre;
            if f.signed {
                w.write_sbits(v as i32, f.bits);
            } else {
                w.write_bits(v as i64 as u32, f.bits);
            }
        }
        FieldKind::Integer => {
            let raw = rec.int(i);
            if f.signed {
                let v = if is_unit(f.premultiply) {
                    raw
                } else {
                    (f64::from(raw) * pre) as i32
                };
                w.write_sbits(v, f.bits);
            } else {
                let raw = raw as u32;
                let v = if is_unit(f.premultiply) {
                    raw
                } else {
                    (f64::from(raw) * pre) as i64 as u32
                };
                w.write_bits(v, f.bits);
            }
        }
        FieldKind::Angle => w.write_bit_angle(rec.float(i), f.bits),
        FieldKind::TimeWindow8 => {
            let delta = (time * 100.0) as i32 - quantise(rec.float(i), 100.0);
            w.write_sbits(delta, 8);
        }
        FieldKind::TimeWindowBig => {
            let delta = (time * pre) as i32 - (f64::from(rec.float(i)) * pre) as i32;
            w.write_sbits(delta, f.bits);
        }
        FieldKind::String => w.write_bit_string(rec.string(i)),
    }
}

/// Decodes a delta against `from` at client time 0. See [`decode_at`].
pub fn decode(desc: &DeltaDescription, from: &Record, r: &mut BitReader) -> Result<Record, Error> {
    decode_at(desc, from, r, 0.0)
}

/// Fields not present in the delta are copied from `from`. `time` is the
/// client's latest server time for time-window fields.
pub fn decode_at(
    desc: &DeltaDescription,
    from: &Record,
    r: &mut BitReader,
    time: f64,
) -> Result<Record, Error> {
    let mask_bytes = r.read_bits(3)?;
    let mut mask_le = [0u8; 8];
    for b in &mut mask_le[..mask_bytes as usize] {
        *b = r.read_bits(8)? as u8;
    }
    let mask = u64::from_le_bytes(mask_le);

    let mut out = Record::new();
    for (i, f) in desc.fields().iter().enumerate() {
        let v = if mask >> i & 1 != 0 {
            read_field(f, r, time)?
        } else {
            from.get(i)
                .cloned()
                .unwrap_or_else(|| Value::zero_for(f.kind))
        };
        out.set(i, v);
    }
    Ok(out)
}

fn read_field(f: &DeltaField, r: &mut BitReader, time: f64) -> Result<Value, Error> {
    let scale = |raw: f64| {
        let mut d = raw;
        if !is_unit(f.premultiply) {
            d /= f64::from(f.premultiply);
        }
        if !is_unit(f.postmultiply) {
            d *= f64::from(f.postmultiply);
        }
        d
    };
    let raw = |r: &mut BitReader| -> Result<f64, Error> {
        Ok(if f.signed {
            f64::from(r.read_sbits(f.bits)?)
        } else {
            f64::from(r.read_bits(f.bits)?)
        })
    };
    Ok(match f.kind {
        FieldKind::Byte => {
            let d = scale(raw(r)?);
            Value::Int(if f.signed {
                (d as i32) as i8 as i32
            } else {
                (d as i64) as u8 as i32
            })
        }
        FieldKind::Short => {
            let d = scale(raw(r)?);
            Value::Int(if f.signed {
                (d as i32) as i16 as i32
            } else {
                (d as i64) as u16 as i32
            })
        }
        FieldKind::Integer => {
            let d = scale(raw(r)?);
            Value::Int(if f.signed {
                d as i32
            } else {
                d as i64 as u32 as i32
            })
        }
        FieldKind::Float => Value::Float(scale(raw(r)?) as f32),
        FieldKind::Angle => Value::Float(r.read_bit_angle(f.bits)?),
        FieldKind::TimeWindow8 => {
            let delta = f64::from(r.read_sbits(8)?);
            Value::Float(((time * 100.0 - delta) / 100.0) as f32)
        }
        FieldKind::TimeWindowBig => {
            let delta = f64::from(r.read_sbits(f.bits)?);
            let pre = f64::from(f.premultiply);
            Value::Float(if is_unit(f.premultiply) {
                (time - delta) as f32
            } else {
                ((time * pre - delta) / pre) as f32
            })
        }
        FieldKind::String => Value::Str(r.read_bit_string()?),
    })
}
