#[derive(Debug, Default, Clone)]
pub struct ByteWriter {
    buf: Vec<u8>,
}

impl ByteWriter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn out_of_band() -> Self {
        let mut w = Self::new();
        w.bytes(&crate::OOB_MARKER);
        w
    }

    pub fn u8(&mut self, v: u8) -> &mut Self {
        self.buf.push(v);
        self
    }

    pub fn u16(&mut self, v: u16) -> &mut Self {
        self.bytes(&v.to_le_bytes())
    }

    pub fn i32(&mut self, v: i32) -> &mut Self {
        self.bytes(&v.to_le_bytes())
    }

    pub fn u64(&mut self, v: u64) -> &mut Self {
        self.bytes(&v.to_le_bytes())
    }

    pub fn f32(&mut self, v: f32) -> &mut Self {
        self.bytes(&v.to_le_bytes())
    }

    pub fn bytes(&mut self, v: &[u8]) -> &mut Self {
        self.buf.extend_from_slice(v);
        self
    }

    /// Interior NULs are dropped: the peer would cut the string there.
    pub fn cstr(&mut self, v: impl AsRef<[u8]>) -> &mut Self {
        self.buf
            .extend(v.as_ref().iter().copied().filter(|&b| b != 0));
        self.u8(0)
    }

    pub fn len(&self) -> usize {
        self.buf.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    pub fn finish(self) -> Vec<u8> {
        self.buf
    }
}

#[derive(Debug, Clone)]
pub struct ByteReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> ByteReader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    pub fn position(&self) -> usize {
        self.pos
    }

    pub fn remaining(&self) -> &'a [u8] {
        &self.data[self.pos..]
    }

    pub fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(n)?;
        let out = self.data.get(self.pos..end)?;
        self.pos = end;
        Some(out)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)
            .map(|s| s.try_into().expect("length checked by take"))
    }

    pub fn u8(&mut self) -> Option<u8> {
        self.array::<1>().map(|[b]| b)
    }

    pub fn u16(&mut self) -> Option<u16> {
        self.array().map(u16::from_le_bytes)
    }

    pub fn i32(&mut self) -> Option<i32> {
        self.array().map(i32::from_le_bytes)
    }

    pub fn u64(&mut self) -> Option<u64> {
        self.array().map(u64::from_le_bytes)
    }

    pub fn f32(&mut self) -> Option<f32> {
        self.array().map(f32::from_le_bytes)
    }

    pub fn cstr(&mut self) -> Option<&'a [u8]> {
        let rest = self.remaining();
        let len = rest.iter().position(|&b| b == 0)?;
        self.pos += len + 1;
        Some(&rest[..len])
    }

    /// Ends at `\n`, NUL or end of data (terminator consumed), or after `max` bytes.
    pub fn line(&mut self, max: usize) -> &'a [u8] {
        let rest = self.remaining();
        let mut len = 0;
        while len < rest.len() && len < max {
            match rest[len] {
                b'\n' | 0 => {
                    self.pos += len + 1;
                    return &rest[..len];
                }
                _ => len += 1,
            }
        }
        self.pos += len;
        &rest[..len]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_primitives() {
        let mut w = ByteWriter::new();
        w.u8(7).u16(0xBEEF).i32(-2).u64(10).f32(1.5).cstr("hi");
        let data = w.finish();
        let mut r = ByteReader::new(&data);
        assert_eq!(r.u8(), Some(7));
        assert_eq!(r.u16(), Some(0xBEEF));
        assert_eq!(r.i32(), Some(-2));
        assert_eq!(r.u64(), Some(10));
        assert_eq!(r.f32(), Some(1.5));
        assert_eq!(r.cstr(), Some(&b"hi"[..]));
        assert_eq!(r.u8(), None);
    }

    #[test]
    fn cstr_drops_interior_nul() {
        let mut w = ByteWriter::new();
        w.cstr(b"a\0b");
        assert_eq!(w.finish(), b"ab\0");
    }

    #[test]
    fn line_stops_at_newline_and_leaves_the_rest() {
        let mut r = ByteReader::new(b"connect 48\n\x01\x02");
        assert_eq!(r.line(2047), b"connect 48");
        assert_eq!(r.remaining(), b"\x01\x02");
    }

    #[test]
    fn line_without_terminator_takes_everything() {
        let mut r = ByteReader::new(b"ping");
        assert_eq!(r.line(2047), b"ping");
        assert!(r.remaining().is_empty());
    }
}
