//! `\key\value\key\value` info strings.

pub const MAX_INFO_LEN: usize = 255;
pub const MAX_PART_LEN: usize = 126;

pub fn pairs(info: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    let mut rest = info;
    std::iter::from_fn(move || {
        let body = rest.strip_prefix(b"\\")?;
        let key_end = body.iter().position(|&b| b == b'\\')?;
        let (key, after) = (&body[..key_end], &body[key_end + 1..]);
        let value_end = after
            .iter()
            .position(|&b| b == b'\\')
            .unwrap_or(after.len());
        rest = &after[value_end..];
        Some((key, &after[..value_end]))
    })
}

pub fn get<'a>(info: &'a [u8], key: &[u8]) -> Option<&'a [u8]> {
    pairs(info).find(|(k, _)| *k == key).map(|(_, v)| v)
}

/// Replaces or appends `key`; an empty value removes it.
pub fn set(info: &[u8], key: &[u8], value: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(info.len() + key.len() + value.len() + 2);
    let mut push = |k: &[u8], v: &[u8]| {
        out.push(b'\\');
        out.extend_from_slice(k);
        out.push(b'\\');
        out.extend_from_slice(v);
    };
    for (k, v) in pairs(info).filter(|(k, _)| *k != key) {
        push(k, v);
    }
    if !value.is_empty() {
        push(key, value);
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InfoError {
    TooLong,
    NotUtf8,
    Malformed,
    EmptyPart,
    PartTooLong,
    ForbiddenByte,
    DuplicateKey,
}

/// Strict: UTF-8, no empty/oversized parts or duplicate keys, no `"`, `..` or control bytes.
pub fn validate(info: &[u8], max_len: usize) -> Result<(), InfoError> {
    if info.len() > max_len {
        return Err(InfoError::TooLong);
    }
    if std::str::from_utf8(info).is_err() {
        return Err(InfoError::NotUtf8);
    }
    if info.is_empty() || info[0] != b'\\' || info.ends_with(b"\\") {
        return Err(InfoError::Malformed);
    }

    let mut seen: Vec<&[u8]> = Vec::new();
    let mut consumed = 0;
    for (key, value) in pairs(info) {
        for part in [key, value] {
            if part.is_empty() {
                return Err(InfoError::EmptyPart);
            }
            if part.len() > MAX_PART_LEN {
                return Err(InfoError::PartTooLong);
            }
            let bad_byte = part.iter().any(|&b| b < 0x20 || b == 0x7F || b == b'"');
            if bad_byte || part.windows(2).any(|w| w == b"..") {
                return Err(InfoError::ForbiddenByte);
            }
        }
        if seen.contains(&key) {
            return Err(InfoError::DuplicateKey);
        }
        seen.push(key);
        consumed += key.len() + value.len() + 2;
    }

    // `pairs` stops early on a dangling key.
    if consumed == info.len() {
        Ok(())
    } else {
        Err(InfoError::Malformed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn get_values() {
        let info = br"\name\Player\rate\25000";
        assert_eq!(get(info, b"name"), Some(&b"Player"[..]));
        assert_eq!(get(info, b"rate"), Some(&b"25000"[..]));
        assert_eq!(get(info, b"model"), None);
    }

    #[test]
    fn set_replaces_appends_and_removes() {
        let info = br"\name\a\rate\1";
        assert_eq!(set(info, b"rate", b"2"), br"\name\a\rate\2");
        assert_eq!(set(info, b"model", b"gign"), br"\name\a\rate\1\model\gign");
        assert_eq!(set(info, b"name", b""), br"\rate\1");
    }

    #[test]
    fn valid_strings() {
        assert_eq!(validate(br"\name\Player\rate\25000", 255), Ok(()));
        assert_eq!(validate("\\name\\Игрок".as_bytes(), 255), Ok(()));
    }

    #[test]
    fn invalid_strings() {
        assert_eq!(validate(b"", 255), Err(InfoError::Malformed));
        assert_eq!(validate(br"name\x", 255), Err(InfoError::Malformed));
        assert_eq!(validate(br"\name", 255), Err(InfoError::Malformed));
        assert_eq!(validate(br"\name\", 255), Err(InfoError::Malformed));
        assert_eq!(validate(br"\a\1\a\2", 255), Err(InfoError::DuplicateKey));
        assert_eq!(validate(br#"\a\"x""#, 255), Err(InfoError::ForbiddenByte));
        assert_eq!(
            validate(br"\model\..\x", 255),
            Err(InfoError::ForbiddenByte)
        );
        assert_eq!(validate(br"\a\\b\c", 255), Err(InfoError::EmptyPart));
        assert_eq!(validate(br"\a\b", 3), Err(InfoError::TooLong));
    }
}
