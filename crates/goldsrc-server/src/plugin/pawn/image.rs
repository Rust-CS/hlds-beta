use std::collections::BTreeMap;
use std::io::Read;

use flate2::bufread::ZlibDecoder;

use super::{Cell, VmResult};

pub(super) const MAX_IMAGE: usize = 8 * 1024 * 1024;

pub(super) struct Image {
    pub code: Vec<Cell>,
    pub data: Vec<Cell>,
    pub stack_top: Cell,
    pub publics: BTreeMap<String, Cell>,
    pub natives: Vec<String>,
}

fn u16_at(bytes: &[u8], offset: usize) -> VmResult<u16> {
    let field = bytes.get(offset..offset + 2).ok_or("truncated header")?;
    Ok(u16::from_le_bytes(field.try_into().unwrap()))
}

fn word(bytes: &[u8], offset: usize) -> VmResult<usize> {
    let field = bytes.get(offset..offset + 4).ok_or("truncated header")?;
    Ok(u32::from_le_bytes(field.try_into().unwrap()) as usize)
}

fn unpack_amxx(file: &[u8]) -> VmResult<Vec<u8>> {
    if file.get(..4) != Some(b"XXMA") || u16_at(file, 4)? != 0x0300 {
        return Err("expected an AMXX v0x0300 container".into());
    }
    let count = *file.get(6).ok_or("missing AMXX section count")? as usize;
    let entries = file
        .get(7..7 + count * 17)
        .ok_or("truncated AMXX section table")?;
    let entry = entries
        .chunks_exact(17)
        .find(|entry| entry[0] == 4)
        .ok_or("no 32-bit Pawn image")?;
    let compressed = word(entry, 1)?;
    let uncompressed = word(entry, 5)?;
    let memory = word(entry, 9)?;
    let offset = word(entry, 13)?;
    if uncompressed > MAX_IMAGE || memory > MAX_IMAGE || offset < 7 + entries.len() {
        return Err("invalid or oversized AMXX image".into());
    }
    let end = offset
        .checked_add(compressed)
        .ok_or("invalid section size")?;
    let data = file.get(offset..end).ok_or("truncated compressed image")?;
    let mut output = Vec::new();
    ZlibDecoder::new(data)
        .take(uncompressed as u64 + 1)
        .read_to_end(&mut output)
        .map_err(|e| format!("AMXX decompression: {e}"))?;
    if output.len() != uncompressed {
        return Err("AMXX image size mismatch".into());
    }
    Ok(output)
}

fn decode_cells(bytes: &[u8], count: usize, compact: bool) -> VmResult<Vec<Cell>> {
    if !compact {
        if bytes.len() != count * 4 {
            return Err("invalid AMX code/data size".into());
        }
        return Ok(bytes
            .chunks_exact(4)
            .map(|chunk| Cell::from_le_bytes(chunk.try_into().unwrap()))
            .collect());
    }

    let mut cells = Vec::with_capacity(count);
    let mut input = bytes.iter().copied();
    while let Some(first) = input.next() {
        let mut byte = first;
        let mut value = i64::from(first & 0x7f) - if first & 0x40 != 0 { 128 } else { 0 };
        let mut groups = 1;
        while byte & 0x80 != 0 {
            if groups == 5 {
                return Err("compact AMX cell is too long".into());
            }
            byte = input.next().ok_or("truncated compact AMX cell")?;
            value = (value << 7) | i64::from(byte & 0x7f);
            groups += 1;
        }
        if cells.len() == count {
            return Err("compact AMX contains too many cells".into());
        }
        cells.push(Cell::try_from(value).map_err(|_| "compact AMX cell overflow")?);
    }
    if cells.len() != count {
        return Err("compact AMX cell count mismatch".into());
    }
    Ok(cells)
}

impl Image {
    pub fn parse(file: &[u8]) -> VmResult<Self> {
        let image = unpack_amxx(file)?;
        if u16_at(&image, 4)? != 0xf1e0 || image.get(6..8) != Some(&[8, 8]) {
            return Err("expected a 32-bit AMX version 8 image".into());
        }
        let flags = u16_at(&image, 8)?;
        if flags & !0x16 != 0 || u16_at(&image, 10)? != 8 {
            return Err("unsupported AMX encoding or definition table".into());
        }
        let size = word(&image, 0)?;
        let code = word(&image, 12)?;
        let data = word(&image, 16)?;
        let heap = word(&image, 20)?;
        let stack = word(&image, 24)?;
        let publics = word(&image, 32)?;
        let natives = word(&image, 36)?;
        let libraries = word(&image, 40)?;
        let names = word(&image, 52)?;
        if !(56 <= publics
            && publics <= natives
            && natives <= libraries
            && libraries <= names
            && code.checked_sub(names).is_some_and(|size| size >= 2)
            && code <= size
            && size <= image.len()
            && code < data
            && data <= heap
            && heap < stack
            && stack <= MAX_IMAGE)
            || [data - code, heap - code, stack - data]
                .iter()
                .any(|n| n % 4 != 0)
        {
            return Err("invalid AMX section bounds".into());
        }
        let entries = |start, end| -> VmResult<Vec<(Cell, String)>> {
            let table: &[u8] = &image[start..end];
            if table.len() % 8 != 0 || table.len() / 8 > 4096 {
                return Err("invalid AMX definition table size".into());
            }
            table
                .chunks_exact(8)
                .map(|entry| {
                    let offset = word(entry, 4)?;
                    let tail = image
                        .get(offset..code)
                        .filter(|_| offset >= names + 2)
                        .ok_or("invalid AMX symbol name")?;
                    let end = tail
                        .iter()
                        .take(256)
                        .position(|&byte| byte == 0)
                        .filter(|&end| end != 0)
                        .ok_or("invalid AMX symbol length")?;
                    let name = &tail[..end];
                    let name =
                        std::str::from_utf8(name).map_err(|_| "invalid AMX symbol encoding")?;
                    Ok((word(entry, 0)? as Cell, name.to_owned()))
                })
                .collect()
        };
        let publics: BTreeMap<_, _> = entries(publics, natives)?
            .into_iter()
            .map(|(address, name)| (name, address))
            .collect();
        if publics
            .values()
            .any(|&address| address < 0 || address % 4 != 0 || address as usize >= data - code)
        {
            return Err("public function outside AMX code".into());
        }
        let natives = entries(natives, libraries)?
            .into_iter()
            .map(|(_, name)| name)
            .collect();
        let mut cells = decode_cells(&image[code..size], (heap - code) / 4, flags & 4 != 0)?;
        let initial_data = cells.split_off((data - code) / 4);
        Ok(Self {
            code: cells,
            data: initial_data,
            stack_top: (stack - data - 4) as Cell,
            publics,
            natives,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &[u8] = include_bytes!("../../../../../examples/pawn/goldrust_demo.amxx");

    #[test]
    fn reads_compiler_output_and_rejects_truncation() {
        let image = Image::parse(EXAMPLE).unwrap();
        assert!(image.publics.contains_key("plugin_init"));
        assert!(image.natives.iter().any(|name| name == "client_print"));
        for end in 0..EXAMPLE.len() {
            assert!(
                Image::parse(&EXAMPLE[..end]).is_err(),
                "prefix length {end}"
            );
        }
    }

    #[test]
    fn compact_cells_preserve_signed_values() {
        let values = decode_cells(&[0x00, 0x7f, 0x80, 0x40, 0x78], 4, true).unwrap();
        assert_eq!(values, [0, -1, 64, -8]);
        assert!(decode_cells(&[0x80], 1, true).is_err());
    }
}
