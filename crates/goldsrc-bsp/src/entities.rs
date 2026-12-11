use crate::BspError;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Entity {
    /// In file order; duplicate keys are kept.
    pub pairs: Vec<(String, String)>,
}

impl Entity {
    /// First value for `key`, matching the engine's first-wins lookup.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.pairs
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    pub fn classname(&self) -> Option<&str> {
        self.get("classname")
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Token<'a> {
    Open,
    Close,
    Text(&'a [u8]),
}

struct Tokenizer<'a> {
    src: &'a [u8],
    pos: usize,
}

impl<'a> Tokenizer<'a> {
    fn peek_byte(&self, ahead: usize) -> Option<u8> {
        self.src.get(self.pos + ahead).copied()
    }

    fn skip_blank(&mut self) {
        loop {
            match self.peek_byte(0) {
                Some(b) if b <= b' ' => self.pos += 1,
                Some(b'/') if self.peek_byte(1) == Some(b'/') => {
                    while let Some(b) = self.peek_byte(0) {
                        self.pos += 1;
                        if b == b'\n' {
                            break;
                        }
                    }
                }
                _ => return,
            }
        }
    }

    fn next(&mut self) -> Result<Option<Token<'a>>, BspError> {
        self.skip_blank();
        let start = self.pos;
        let Some(b) = self.peek_byte(0) else {
            return Ok(None);
        };
        match b {
            b'{' => {
                self.pos += 1;
                Ok(Some(Token::Open))
            }
            b'}' => {
                self.pos += 1;
                Ok(Some(Token::Close))
            }
            b'"' => {
                let body = self.src.get(start + 1..).unwrap_or_default();
                let len = body
                    .iter()
                    .position(|&c| c == b'"')
                    .ok_or(BspError::Entities {
                        offset: start,
                        reason: "unterminated string",
                    })?;
                self.pos = start + 1 + len + 1;
                Ok(Some(Token::Text(body.get(..len).unwrap_or_default())))
            }
            _ => {
                while let Some(c) = self.peek_byte(0) {
                    if c <= b' ' || matches!(c, b'{' | b'}' | b'"') {
                        break;
                    }
                    self.pos += 1;
                }
                Ok(Some(Token::Text(
                    self.src.get(start..self.pos).unwrap_or_default(),
                )))
            }
        }
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

pub fn parse_entities(lump: &[u8]) -> Result<Vec<Entity>, BspError> {
    // The lump is a C string; anything after the terminator is padding.
    let end = lump.iter().position(|&b| b == 0).unwrap_or(lump.len());
    let mut tok = Tokenizer {
        src: lump.get(..end).unwrap_or_default(),
        pos: 0,
    };
    let err = |offset, reason| BspError::Entities { offset, reason };

    let mut out = Vec::new();
    loop {
        let at = tok.pos;
        match tok.next()? {
            None => return Ok(out),
            Some(Token::Open) => {}
            Some(_) => return Err(err(at, "expected '{'")),
        }
        let mut ent = Entity::default();
        loop {
            let at = tok.pos;
            let key = match tok.next()? {
                Some(Token::Close) => break,
                Some(Token::Text(k)) => k,
                Some(Token::Open) => return Err(err(at, "unexpected '{'")),
                None => return Err(err(at, "unterminated entity")),
            };
            let at = tok.pos;
            let value = match tok.next()? {
                Some(Token::Text(v)) => v,
                Some(_) => return Err(err(at, "expected value")),
                None => return Err(err(at, "unterminated entity")),
            };
            ent.pairs.push((text(key), text(value)));
        }
        out.push(ent);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic_and_whitespace() {
        let src = b"{\r\n\"classname\" \"worldspawn\"\r\n\"wad\" \"a;b\"\r\n}\r\n\
                    {\t\"classname\"\t\"info_player_start\" \"origin\"   \"1 2 3\" }\n\0junk";
        let ents = parse_entities(src).unwrap();
        assert_eq!(ents.len(), 2);
        assert_eq!(ents[0].classname(), Some("worldspawn"));
        assert_eq!(ents[0].get("wad"), Some("a;b"));
        assert_eq!(ents[1].get("origin"), Some("1 2 3"));
    }

    #[test]
    fn duplicates_comments_bare_and_empty() {
        let src = b"// header\n{ \"k\" \"1\" \"k\" \"2\" bare word \"empty\" \"\" }";
        let ents = parse_entities(src).unwrap();
        assert_eq!(ents[0].get("k"), Some("1"));
        assert_eq!(ents[0].pairs.len(), 4);
        assert_eq!(ents[0].get("bare"), Some("word"));
        assert_eq!(ents[0].get("empty"), Some(""));
    }

    #[test]
    fn empty_lump() {
        assert!(parse_entities(b"").unwrap().is_empty());
        assert!(parse_entities(b"\0").unwrap().is_empty());
        assert!(parse_entities(b"  \n ").unwrap().is_empty());
    }

    #[test]
    fn malformed() {
        for bad in [
            &b"{ \"a\" \"b\""[..],
            b"{ \"a\" }",
            b"{ \"a\" \"b",
            b"\"a\" \"b\"",
            b"{ { }",
            b"{ \"a\" { }",
            b"}",
        ] {
            assert!(
                parse_entities(bad).is_err(),
                "{:?}",
                String::from_utf8_lossy(bad)
            );
        }
    }
}
