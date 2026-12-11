//! `delta.lst` parser.
//!
//! ```text
//! entity_state_t gamedll Entity_Encode
//! {
//!     DEFINE_DELTA( origin[0], DT_SIGNED | DT_FLOAT, 21, 8.0 ),
//!     DEFINE_DELTA_POST( scale, DT_FLOAT, 8, 1.0, 0.1 )
//! }
//! ```

use crate::desc::{DeltaDescription, DeltaField, Encoder, FieldKind, MAX_FIELD_NAME};
use crate::{Error, layout};

#[derive(Debug, Clone, PartialEq)]
pub struct DeltaFile {
    descriptions: Vec<DeltaDescription>,
}

impl DeltaFile {
    /// Sections appear in file order. A section name repeated later in the
    /// file appends its fields to the first one, as the engine does.
    pub fn parse(text: &str) -> Result<Self, Error> {
        Parser::new(text).file()
    }

    pub fn descriptions(&self) -> &[DeltaDescription] {
        &self.descriptions
    }

    pub fn get(&self, name: &str) -> Option<&DeltaDescription> {
        self.descriptions
            .iter()
            .find(|d| d.name().eq_ignore_ascii_case(name))
    }

    pub fn get_mut(&mut self, name: &str) -> Option<&mut DeltaDescription> {
        self.descriptions
            .iter_mut()
            .find(|d| d.name().eq_ignore_ascii_case(name))
    }
}

struct Token<'a> {
    text: &'a str,
    line: usize,
}

struct Parser<'a> {
    src: &'a str,
    pos: usize,
    line: usize,
    peeked: Option<Token<'a>>,
}

fn is_punct(b: u8) -> bool {
    matches!(b, b'{' | b'}' | b'(' | b')' | b'\'' | b',' | b':' | b'|')
}

fn is_word(t: &str) -> bool {
    t.bytes().next().is_some_and(|b| !is_punct(b))
}

impl<'a> Parser<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            src,
            pos: 0,
            line: 1,
            peeked: None,
        }
    }

    fn err<T>(&self, line: usize, msg: impl Into<String>) -> Result<T, Error> {
        Err(Error::Parse {
            line,
            message: msg.into(),
        })
    }

    fn scan(&mut self) -> Option<Token<'a>> {
        let bytes = self.src.as_bytes();
        loop {
            while self.pos < bytes.len() && bytes[self.pos] <= b' ' {
                if bytes[self.pos] == b'\n' {
                    self.line += 1;
                }
                self.pos += 1;
            }
            if bytes[self.pos..].starts_with(b"//") {
                while self.pos < bytes.len() && bytes[self.pos] != b'\n' {
                    self.pos += 1;
                }
                continue;
            }
            break;
        }
        let start = self.pos;
        let line = self.line;
        let first = *bytes.get(start)?;
        if first == b'"' {
            let body = start + 1;
            let end = bytes[body..]
                .iter()
                .position(|&b| b == b'"')
                .map_or(bytes.len(), |i| body + i);
            self.line += bytes[body..end].iter().filter(|&&b| b == b'\n').count();
            self.pos = (end + 1).min(bytes.len());
            return Some(Token {
                text: &self.src[body..end],
                line,
            });
        }
        if is_punct(first) {
            self.pos += 1;
        } else {
            while self.pos < bytes.len() && bytes[self.pos] > b' ' && !is_punct(bytes[self.pos]) {
                self.pos += 1;
            }
        }
        Some(Token {
            text: &self.src[start..self.pos],
            line,
        })
    }

    fn next(&mut self) -> Option<Token<'a>> {
        self.peeked.take().or_else(|| self.scan())
    }

    fn peek(&mut self) -> Option<&Token<'a>> {
        if self.peeked.is_none() {
            self.peeked = self.scan();
        }
        self.peeked.as_ref()
    }

    fn expect_any(&mut self, what: &str) -> Result<Token<'a>, Error> {
        match self.next() {
            Some(t) => Ok(t),
            None => self.err(
                self.line,
                format!("unexpected end of file, expecting {what}"),
            ),
        }
    }

    fn expect(&mut self, punct: &str) -> Result<(), Error> {
        let t = self.expect_any(&format!("`{punct}`"))?;
        if t.text != punct {
            return self.err(t.line, format!("expecting `{punct}`, got `{}`", t.text));
        }
        Ok(())
    }

    fn file(mut self) -> Result<DeltaFile, Error> {
        let mut sections: Vec<(String, Option<Encoder>, Vec<DeltaField>)> = Vec::new();
        while let Some(name) = self.next() {
            if !is_word(name.text) {
                return self.err(
                    name.line,
                    format!("expecting section name, got `{}`", name.text),
                );
            }
            let source = self.expect_any("encoder source")?;
            let encoder = if source.text.eq_ignore_ascii_case("none") {
                None
            } else {
                let function = self.expect_any("encoder function name")?;
                Some(Encoder {
                    source: source.text.to_owned(),
                    function: function.text.to_owned(),
                })
            };
            self.expect("{")?;
            let fields = self.fields(name.text)?;
            match sections
                .iter_mut()
                .find(|s| s.0.eq_ignore_ascii_case(name.text))
            {
                Some(existing) => existing.2.extend(fields),
                None => sections.push((name.text.to_owned(), encoder, fields)),
            }
        }
        let descriptions = sections
            .into_iter()
            .map(|(name, enc, fields)| DeltaDescription::new(&name, enc, fields))
            .collect::<Result<_, _>>()?;
        Ok(DeltaFile { descriptions })
    }

    fn fields(&mut self, type_name: &str) -> Result<Vec<DeltaField>, Error> {
        let mut fields = Vec::new();
        loop {
            let t = self.expect_any("field or `}`")?;
            match t.text {
                "}" => return Ok(fields),
                "," => continue,
                _ => fields.push(self.field(t, type_name)?),
            }
        }
    }

    fn field(&mut self, head: Token<'a>, type_name: &str) -> Result<DeltaField, Error> {
        let with_post = if head.text.eq_ignore_ascii_case("DEFINE_DELTA") {
            false
        } else if head.text.eq_ignore_ascii_case("DEFINE_DELTA_POST") {
            true
        } else {
            return self.err(
                head.line,
                format!("expecting DEFINE_DELTA, got `{}`", head.text),
            );
        };
        self.expect("(")?;
        let name = self.expect_any("field name")?;
        if !is_word(name.text) {
            return self.err(
                name.line,
                format!("expecting field name, got `{}`", name.text),
            );
        }
        if name.text.len() > MAX_FIELD_NAME {
            return self.err(name.line, format!("field name `{}` too long", name.text));
        }
        self.expect(",")?;
        let (kind, signed) = self.field_type()?;
        let bits = self.number::<u32>("bit count")?;
        self.expect(",")?;
        let premultiply = self.number::<f64>("multiplier")? as f32;
        let postmultiply = if with_post {
            self.expect(",")?;
            self.number::<f64>("post-multiplier")? as f32
        } else {
            1.0
        };
        self.expect(")")?;
        if self.peek().is_some_and(|t| t.text == ",") {
            self.next();
        }
        let offset = if layout::is_known_type(type_name) {
            match layout::field_offset(type_name, name.text) {
                Some(o) => Some(o),
                None => {
                    return self.err(
                        name.line,
                        format!("`{type_name}` has no field `{}`", name.text),
                    );
                }
            }
        } else {
            None
        };
        Ok(DeltaField {
            name: name.text.to_owned(),
            kind,
            signed,
            bits,
            premultiply,
            postmultiply,
            offset,
            size: 1,
        })
    }

    /// `DT_X | DT_Y ... ,` — consumes the trailing comma.
    fn field_type(&mut self) -> Result<(FieldKind, bool), Error> {
        let mut kind = None;
        let mut signed = false;
        loop {
            let t = self.expect_any("field type")?;
            match t.text {
                "," => break,
                "|" => continue,
                s if s.eq_ignore_ascii_case("DT_SIGNED") => signed = true,
                s => {
                    let Some(k) = FieldKind::ALL
                        .into_iter()
                        .find(|k| k.token().eq_ignore_ascii_case(s))
                    else {
                        return self.err(t.line, format!("unknown field type `{s}`"));
                    };
                    if kind.replace(k).is_some_and(|prev| prev != k) {
                        return self.err(t.line, "more than one base field type");
                    }
                }
            }
        }
        match kind {
            Some(k) => Ok((k, signed)),
            None => self.err(self.line, "field has no base type"),
        }
    }

    fn number<T: std::str::FromStr>(&mut self, what: &str) -> Result<T, Error> {
        let t = self.expect_any(what)?;
        match t.text.parse() {
            Ok(v) => Ok(v),
            Err(_) => self.err(t.line, format!("bad {what} `{}`", t.text)),
        }
    }
}
