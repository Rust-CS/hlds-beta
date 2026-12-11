//! GoldSrc delta compression: bit streams, `delta.lst` parsing, field delta
//! encoding and delta description transmission. No I/O.

pub mod bits;
pub mod codec;
pub mod desc;
pub mod layout;
pub mod meta;
pub mod parse;

pub use bits::{BitReader, BitWriter};
pub use codec::{
    FieldMask, Record, Value, changed_fields, decode, decode_at, encode, encode_at, write_fields,
};
pub use desc::{DeltaDescription, DeltaField, Encoder, FieldKind};
pub use meta::{
    SEND_ORDER, SVC_DELTADESCRIPTION, description_message, meta_description, read_description,
    write_description,
};
pub use parse::DeltaFile;

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Read past the end of the bit stream.
    Overrun,
    InvalidWidth(u32),
    StringTooLong,
    Parse {
        line: usize,
        message: String,
    },
    TooManyFields(usize),
    InvalidField {
        name: String,
        reason: &'static str,
    },
    MissingOffset(String),
    MissingDescription(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Overrun => write!(f, "bit stream overrun"),
            Error::InvalidWidth(b) => write!(f, "invalid bit width {b}"),
            Error::StringTooLong => write!(f, "bit string too long"),
            Error::Parse { line, message } => write!(f, "delta.lst line {line}: {message}"),
            Error::TooManyFields(n) => {
                write!(f, "{n} fields exceed the limit of {}", desc::MAX_FIELDS)
            }
            Error::InvalidField { name, reason } => write!(f, "field `{name}`: {reason}"),
            Error::MissingOffset(n) => write!(f, "field `{n}` has no known struct offset"),
            Error::MissingDescription(n) => write!(f, "no delta description `{n}`"),
        }
    }
}

impl std::error::Error for Error {}
