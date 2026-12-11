use crate::Error;

/// Hard limit on fields per description: the change mask header carries at
/// most 7 bytes.
pub const MAX_FIELDS: usize = 56;
/// Field names are stored in a 32-byte C buffer on the client.
pub const MAX_FIELD_NAME: usize = 31;

pub const DT_BYTE: u32 = 1 << 0;
pub const DT_SHORT: u32 = 1 << 1;
pub const DT_FLOAT: u32 = 1 << 2;
pub const DT_INTEGER: u32 = 1 << 3;
pub const DT_ANGLE: u32 = 1 << 4;
pub const DT_TIMEWINDOW_8: u32 = 1 << 5;
pub const DT_TIMEWINDOW_BIG: u32 = 1 << 6;
pub const DT_STRING: u32 = 1 << 7;
pub const DT_SIGNED: u32 = 1 << 31;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FieldKind {
    Byte,
    Short,
    Float,
    Integer,
    Angle,
    TimeWindow8,
    TimeWindowBig,
    String,
}

impl FieldKind {
    pub const ALL: [FieldKind; 8] = [
        FieldKind::Byte,
        FieldKind::Short,
        FieldKind::Float,
        FieldKind::Integer,
        FieldKind::Angle,
        FieldKind::TimeWindow8,
        FieldKind::TimeWindowBig,
        FieldKind::String,
    ];

    pub fn flag(self) -> u32 {
        match self {
            FieldKind::Byte => DT_BYTE,
            FieldKind::Short => DT_SHORT,
            FieldKind::Float => DT_FLOAT,
            FieldKind::Integer => DT_INTEGER,
            FieldKind::Angle => DT_ANGLE,
            FieldKind::TimeWindow8 => DT_TIMEWINDOW_8,
            FieldKind::TimeWindowBig => DT_TIMEWINDOW_BIG,
            FieldKind::String => DT_STRING,
        }
    }

    pub fn token(self) -> &'static str {
        match self {
            FieldKind::Byte => "DT_BYTE",
            FieldKind::Short => "DT_SHORT",
            FieldKind::Float => "DT_FLOAT",
            FieldKind::Integer => "DT_INTEGER",
            FieldKind::Angle => "DT_ANGLE",
            FieldKind::TimeWindow8 => "DT_TIMEWINDOW_8",
            FieldKind::TimeWindowBig => "DT_TIMEWINDOW_BIG",
            FieldKind::String => "DT_STRING",
        }
    }

    /// Splits a wire `fieldType` into kind and signedness; exactly one base
    /// type bit must be set.
    pub fn from_flags(flags: u32) -> Option<(FieldKind, bool)> {
        let base = flags & !DT_SIGNED;
        let kind = Self::ALL.into_iter().find(|k| k.flag() == base)?;
        Some((kind, flags & DT_SIGNED != 0))
    }
}

/// Conditional encoder named in a delta.lst header, e.g. `gamedll Entity_Encode`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Encoder {
    pub source: String,
    pub function: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DeltaField {
    pub name: String,
    pub kind: FieldKind,
    pub signed: bool,
    pub bits: u32,
    pub premultiply: f32,
    pub postmultiply: f32,
    /// Byte offset of the member in the client's C struct; the client writes
    /// decoded values through it, so it must match the real layout.
    pub offset: Option<u16>,
    pub size: u8,
}

impl DeltaField {
    pub fn new(name: &str, kind: FieldKind, signed: bool, bits: u32, premultiply: f32) -> Self {
        Self {
            name: name.to_owned(),
            kind,
            signed,
            bits,
            premultiply,
            postmultiply: 1.0,
            offset: None,
            size: 1,
        }
    }

    pub fn type_flags(&self) -> u32 {
        self.kind.flag() | if self.signed { DT_SIGNED } else { 0 }
    }

    pub(crate) fn uses_sbits(&self) -> bool {
        match self.kind {
            FieldKind::TimeWindow8 | FieldKind::TimeWindowBig => true,
            FieldKind::Angle | FieldKind::String => false,
            _ => self.signed,
        }
    }

    fn validate(&self) -> Result<(), Error> {
        let bad = |reason| {
            Err(Error::InvalidField {
                name: self.name.clone(),
                reason,
            })
        };
        if self.name.is_empty() || self.name.len() > MAX_FIELD_NAME {
            return bad("name must be 1..=31 bytes");
        }
        match self.kind {
            FieldKind::String | FieldKind::TimeWindow8 => {}
            FieldKind::Angle if self.bits > 22 => return bad("angles take at most 22 bits"),
            _ if self.bits > 32 => return bad("more than 32 bits"),
            _ if self.uses_sbits() && self.bits == 0 => return bad("signed field needs bits"),
            _ => {}
        }
        Ok(())
    }
}

/// One named delta description (an ordered field list), e.g. `entity_state_t`.
#[derive(Debug, Clone, PartialEq)]
pub struct DeltaDescription {
    name: String,
    encoder: Option<Encoder>,
    fields: Vec<DeltaField>,
}

impl DeltaDescription {
    pub fn new(
        name: &str,
        encoder: Option<Encoder>,
        fields: Vec<DeltaField>,
    ) -> Result<Self, Error> {
        if fields.len() > MAX_FIELDS {
            return Err(Error::TooManyFields(fields.len()));
        }
        for f in &fields {
            f.validate()?;
        }
        Ok(Self {
            name: name.to_owned(),
            encoder,
            fields,
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn encoder(&self) -> Option<&Encoder> {
        self.encoder.as_ref()
    }

    pub fn fields(&self) -> &[DeltaField] {
        &self.fields
    }

    pub fn len(&self) -> usize {
        self.fields.len()
    }

    pub fn is_empty(&self) -> bool {
        self.fields.is_empty()
    }

    /// Case-insensitive, as the engine looks fields up.
    pub fn index_of(&self, field: &str) -> Option<usize> {
        self.fields
            .iter()
            .position(|f| f.name.eq_ignore_ascii_case(field))
    }

    pub fn field(&self, name: &str) -> Option<&DeltaField> {
        self.index_of(name).map(|i| &self.fields[i])
    }
}
