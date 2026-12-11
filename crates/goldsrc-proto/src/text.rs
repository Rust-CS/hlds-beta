//! Console command lines. GoldSrc text is bytes, not guaranteed UTF-8.

pub const MAX_ARG_LEN: usize = 514;
pub const MAX_ARGS: usize = 80;

fn is_break_char(b: u8) -> bool {
    matches!(b, b'{' | b'}' | b'(' | b')' | b'\'' | b',' | b':')
}

/// Bytes <= 0x20 separate words, `"..."` quotes (unclosed runs to the end),
/// `//` comments, `{ } ( ) ' , :` are tokens of their own, `\n`/NUL ends the line.
pub fn tokenize(line: &[u8]) -> Vec<Vec<u8>> {
    let mut args = Vec::new();
    let mut i = 0;
    let at = |i: usize| line.get(i).copied().unwrap_or(0);

    loop {
        loop {
            match at(i) {
                0 | b'\n' => return args,
                b if b <= b' ' => i += 1,
                b'/' if at(i + 1) == b'/' => {
                    while !matches!(at(i), 0 | b'\n') {
                        i += 1;
                    }
                }
                _ => break,
            }
        }

        let mut arg = Vec::new();
        let first = at(i);
        if first == b'"' {
            i += 1;
            loop {
                match at(i) {
                    0 => break,
                    b'"' => {
                        i += 1;
                        break;
                    }
                    b => {
                        arg.push(b);
                        i += 1;
                    }
                }
            }
        } else if is_break_char(first) {
            arg.push(first);
            i += 1;
        } else {
            while at(i) > b' ' && !is_break_char(at(i)) {
                arg.push(at(i));
                i += 1;
            }
        }

        if arg.len() > MAX_ARG_LEN {
            return args;
        }
        args.push(arg);
        if args.len() >= MAX_ARGS {
            return args;
        }
    }
}

/// C-style `atoi`, plus `0x` hex. Garbage yields 0, overflow wraps.
pub fn atoi(s: &[u8]) -> i32 {
    let (negative, digits) = match s {
        [b'-', rest @ ..] => (true, rest),
        _ => (false, s),
    };
    let value = match digits {
        [b'0', b'x' | b'X', hex @ ..] => hex
            .iter()
            .map_while(|&b| (b as char).to_digit(16))
            .fold(0i32, |acc, d| acc.wrapping_mul(16).wrapping_add(d as i32)),
        _ => digits
            .iter()
            .map_while(|&b| (b as char).to_digit(10))
            .fold(0i32, |acc, d| acc.wrapping_mul(10).wrapping_add(d as i32)),
    };
    if negative {
        value.wrapping_neg()
    } else {
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toks(s: &str) -> Vec<String> {
        tokenize(s.as_bytes())
            .into_iter()
            .map(|t| String::from_utf8(t).unwrap())
            .collect()
    }

    #[test]
    fn words_and_quotes() {
        assert_eq!(
            toks(r#"connect 48 123 "\prot\3" "\name\Bob Smith""#),
            ["connect", "48", "123", r"\prot\3", r"\name\Bob Smith"]
        );
    }

    #[test]
    fn stops_at_newline() {
        assert_eq!(toks("getchallenge steam\nrest"), ["getchallenge", "steam"]);
    }

    #[test]
    fn break_chars_and_comments() {
        assert_eq!(toks("a:b {x} // ignored"), ["a", ":", "b", "{", "x", "}"]);
    }

    #[test]
    fn unclosed_quote_runs_to_end() {
        assert_eq!(toks(r#"say "hello"#), ["say", "hello"]);
    }

    #[test]
    fn empty_quotes_are_an_argument() {
        assert_eq!(toks(r#"a "" b"#), ["a", "", "b"]);
    }

    #[test]
    fn atoi_variants() {
        assert_eq!(atoi(b"48"), 48);
        assert_eq!(atoi(b"-12abc"), -12);
        assert_eq!(atoi(b"0x1F"), 31);
        assert_eq!(atoi(b"junk"), 0);
        assert_eq!(atoi(b""), 0);
    }
}
