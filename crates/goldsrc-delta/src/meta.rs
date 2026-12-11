//! Transmission of delta descriptions (`svc_deltadescription`).
//!
//! Each field descriptor is itself delta-encoded, against an all-zero
//! descriptor, using the built-in [`meta_description`].

use std::sync::OnceLock;

use crate::Error;
use crate::bits::{BitReader, BitWriter};
use crate::codec::{Record, Value, decode, encode};
use crate::desc::{DeltaDescription, DeltaField, FieldKind};
use crate::parse::DeltaFile;

pub const SVC_DELTADESCRIPTION: u8 = 14;

/// Order the server sends `svc_deltadescription` messages in during
/// connection setup (the reverse of its registration order).
pub const SEND_ORDER: [&str; 7] = [
    "event_t",
    "weapon_data_t",
    "usercmd_t",
    "custom_entity_state_t",
    "entity_state_player_t",
    "entity_state_t",
    "clientdata_t",
];

const META_TYPE: usize = 0;
const META_NAME: usize = 1;
const META_OFFSET: usize = 2;
const META_SIZE: usize = 3;
const META_BITS: usize = 4;
const META_PRE: usize = 5;
const META_POST: usize = 6;

/// The fixed description of a field descriptor: `fieldType` (32 bits),
/// `fieldName` (string), `fieldOffset` (16), `fieldSize` (8),
/// `significant_bits` (8), `premultiply` and `postmultiply` (32 bits each,
/// scaled by 4000).
pub fn meta_description() -> &'static DeltaDescription {
    static META: OnceLock<DeltaDescription> = OnceLock::new();
    META.get_or_init(|| {
        let f = |name, kind, bits, pre| DeltaField::new(name, kind, false, bits, pre);
        let fields = vec![
            f("fieldType", FieldKind::Integer, 32, 1.0),
            f("fieldName", FieldKind::String, 1, 1.0),
            f("fieldOffset", FieldKind::Integer, 16, 1.0),
            f("fieldSize", FieldKind::Integer, 8, 1.0),
            f("significant_bits", FieldKind::Integer, 8, 1.0),
            f("premultiply", FieldKind::Float, 32, 4000.0),
            f("postmultiply", FieldKind::Float, 32, 4000.0),
        ];
        match DeltaDescription::new("meta", None, fields) {
            Ok(d) => d,
            Err(e) => unreachable!("built-in meta description is valid: {e}"),
        }
    })
}

fn field_record(f: &DeltaField) -> Result<Record, Error> {
    let offset = f
        .offset
        .ok_or_else(|| Error::MissingOffset(f.name.clone()))?;
    let mut r = Record::new();
    r.set(META_TYPE, Value::Int(f.type_flags() as i32));
    r.set(META_NAME, Value::str(&f.name));
    r.set(META_OFFSET, Value::Int(offset.into()));
    r.set(META_SIZE, Value::Int(f.size.into()));
    r.set(META_BITS, Value::Int(f.bits as i32));
    r.set(META_PRE, Value::Float(f.premultiply));
    r.set(META_POST, Value::Float(f.postmultiply));
    Ok(r)
}

/// The bit-section payload of `svc_deltadescription`: a 16-bit field count,
/// then each field descriptor forced-encoded against a zeroed one. Fails if
/// any field lacks a struct offset.
pub fn write_description(desc: &DeltaDescription, w: &mut BitWriter) -> Result<(), Error> {
    let records = desc
        .fields()
        .iter()
        .map(field_record)
        .collect::<Result<Vec<_>, _>>()?;
    let meta = meta_description();
    let zero = Record::zeroed(meta);
    w.write_bits(desc.len() as u32, 16);
    for r in &records {
        encode(meta, &zero, r, w, true);
    }
    Ok(())
}

/// Inverse of [`write_description`].
pub fn read_description(name: &str, r: &mut BitReader) -> Result<DeltaDescription, Error> {
    let count = r.read_bits(16)? as usize;
    if count > crate::desc::MAX_FIELDS {
        return Err(Error::TooManyFields(count));
    }
    let meta = meta_description();
    let zero = Record::zeroed(meta);
    let mut fields = Vec::with_capacity(count);
    for _ in 0..count {
        let rec = decode(meta, &zero, r)?;
        let int = |i| rec.get(i).map_or(0, Value::as_i32);
        let float = |i| rec.get(i).map_or(0.0, Value::as_f32);
        let name = String::from_utf8_lossy(rec.get(META_NAME).map_or(&[][..], Value::as_bytes))
            .into_owned();
        let type_flags = int(META_TYPE) as u32;
        let (kind, signed) =
            FieldKind::from_flags(type_flags).ok_or_else(|| Error::InvalidField {
                name: name.clone(),
                reason: "bad field type",
            })?;
        fields.push(DeltaField {
            name,
            kind,
            signed,
            bits: int(META_BITS) as u32,
            premultiply: float(META_PRE),
            postmultiply: float(META_POST),
            offset: Some(int(META_OFFSET) as u16),
            size: int(META_SIZE) as u8,
        });
    }
    DeltaDescription::new(name, None, fields)
}

/// A complete `svc_deltadescription` message: opcode, NUL-terminated name,
/// then the bit section.
pub fn description_message(desc: &DeltaDescription) -> Result<Vec<u8>, Error> {
    let mut w = BitWriter::new();
    write_description(desc, &mut w)?;
    let mut msg = vec![SVC_DELTADESCRIPTION];
    msg.extend_from_slice(desc.name().as_bytes());
    msg.push(0);
    msg.extend(w.finish());
    Ok(msg)
}

impl DeltaFile {
    /// The descriptions the server sends, in [`SEND_ORDER`]; fails naming the
    /// first one missing from the file.
    pub fn in_send_order(&self) -> Result<Vec<&DeltaDescription>, Error> {
        SEND_ORDER
            .iter()
            .map(|n| {
                self.get(n)
                    .ok_or_else(|| Error::MissingDescription((*n).to_owned()))
            })
            .collect()
    }
}
