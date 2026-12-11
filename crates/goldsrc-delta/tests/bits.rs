use goldsrc_delta::{BitReader, BitWriter, Error};

#[test]
fn lsb_first_packing() {
    let mut w = BitWriter::new();
    w.write_bits(5, 3);
    w.write_bits(0xAB, 8);
    assert_eq!(w.bit_len(), 11);
    assert_eq!(w.finish(), [0x5D, 0x05]);
}

#[test]
fn empty_section_is_one_byte() {
    assert_eq!(BitWriter::new().finish(), [0]);
    let r = BitReader::new(&[0]);
    assert_eq!(r.finish(), Ok(1));
    assert_eq!(BitReader::new(&[]).finish(), Err(Error::Overrun));
}

#[test]
fn section_length_rounds_up() {
    let mut w = BitWriter::new();
    w.write_bits(0xFF, 8);
    assert_eq!(w.clone().finish().len(), 1);
    w.write_bit(true);
    assert_eq!(w.finish(), [0xFF, 0x01]);

    let data = [0xFF, 0x01, 0xEE];
    let mut r = BitReader::new(&data);
    r.read_bits(9).unwrap();
    assert_eq!(r.finish(), Ok(2));
}

#[test]
fn unsigned_saturates() {
    let mut w = BitWriter::new();
    w.write_bits(300, 8);
    w.write_bits(u32::MAX, 32);
    assert_eq!(w.finish(), [0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
}

#[test]
fn signed_is_sign_magnitude_and_clamps() {
    let mut w = BitWriter::new();
    w.write_sbits(-3, 4);
    w.write_sbits(100, 4);
    assert_eq!(w.finish(), [0x07 | 0x0E << 4]);

    let mut w = BitWriter::new();
    w.write_sbits(-100, 4);
    assert_eq!(w.finish(), [0x0F]);

    let data = [0x07 | 0x0E << 4];
    let mut r = BitReader::new(&data);
    assert_eq!(r.read_sbits(4), Ok(-3));
    assert_eq!(r.read_sbits(4), Ok(7));
}

#[test]
fn sbits_32_extremes() {
    let mut w = BitWriter::new();
    w.write_sbits(i32::MIN, 32);
    w.write_sbits(i32::MAX, 32);
    w.write_sbits(-1, 32);
    let bytes = w.finish();
    let mut r = BitReader::new(&bytes);
    assert_eq!(r.read_sbits(32), Ok(-i32::MAX));
    assert_eq!(r.read_sbits(32), Ok(i32::MAX));
    assert_eq!(r.read_sbits(32), Ok(-1));
}

#[test]
fn strings_and_data() {
    let mut w = BitWriter::new();
    w.write_bit(true);
    w.write_bit_string(b"hi\0ignored");
    w.write_bit_data(&[1, 2, 3]);
    let bytes = w.finish();
    assert_eq!(bytes.len(), 1 + 3 + 3);
    let mut r = BitReader::new(&bytes);
    assert!(r.read_bit().unwrap());
    assert_eq!(r.read_bit_string().unwrap(), b"hi");
    assert_eq!(r.read_bit_data(3).unwrap(), [1, 2, 3]);
}

#[test]
fn unterminated_string_errors() {
    let data = [b'a'; 16];
    assert_eq!(BitReader::new(&data).read_bit_string(), Err(Error::Overrun));
}

#[test]
fn overlong_string_errors() {
    let data = vec![b'a'; 9000];
    assert_eq!(
        BitReader::new(&data).read_bit_string(),
        Err(Error::StringTooLong)
    );
}

#[test]
fn angles() {
    let mut w = BitWriter::new();
    w.write_bit_angle(90.0, 16);
    w.write_bit_angle(-90.0, 16);
    w.write_bit_angle(450.0, 16);
    let bytes = w.finish();
    assert_eq!(bytes, [0x00, 0x40, 0x00, 0xC0, 0x00, 0x40]);
    let mut r = BitReader::new(&bytes);
    assert_eq!(r.read_bit_angle(16), Ok(90.0));
    assert_eq!(r.read_bit_angle(16), Ok(270.0));
    assert_eq!(r.read_bit_angle(16), Ok(90.0));
    assert_eq!(r.read_bit_angle(23), Err(Error::InvalidWidth(23)));
}

#[test]
fn coords() {
    let mut w = BitWriter::new();
    w.write_bit_coord(100.0);
    assert_eq!(w.finish(), [0x21, 0x03]);

    let mut w = BitWriter::new();
    w.write_bit_coord(-12.75);
    w.write_bit_coord(0.5);
    let bytes = w.finish();
    let mut r = BitReader::new(&bytes);
    assert_eq!(r.read_bit_coord(), Ok(-12.0));
    assert_eq!(r.read_bit_coord(), Ok(0.0));

    // A fraction sent by another implementation still decodes.
    let mut w = BitWriter::new();
    w.write_bit(true);
    w.write_bit(true);
    w.write_bit(true);
    w.write_bits(3, 12);
    w.write_bits(4, 3);
    let bytes = w.finish();
    assert_eq!(BitReader::new(&bytes).read_bit_coord(), Ok(-3.5));
}

#[test]
fn vec3_coord() {
    let mut w = BitWriter::new();
    w.write_bit_vec3_coord([10.0, 0.0, -2000.0]);
    let bytes = w.finish();
    let mut r = BitReader::new(&bytes);
    assert_eq!(r.read_bit_vec3_coord(), Ok([10.0, 0.0, -2000.0]));
    assert_eq!(r.bit_pos(), 3 + 15 + 15);
}

#[test]
fn reader_overrun_and_width() {
    let mut r = BitReader::new(&[0xAA]);
    assert_eq!(r.read_bits(33), Err(Error::InvalidWidth(33)));
    assert_eq!(r.read_bits(4), Ok(0xA));
    assert_eq!(r.read_bits(5), Err(Error::Overrun));
    assert_eq!(r.read_sbits(0), Err(Error::InvalidWidth(0)));
    assert_eq!(r.read_bit_data(1), Err(Error::Overrun));
}

#[test]
fn round_trip_widths() {
    let mut w = BitWriter::new();
    for bits in 0..=32u32 {
        let v = if bits == 0 {
            0
        } else {
            u32::MAX >> (32 - bits)
        };
        w.write_bits(v / 3, bits);
    }
    let bytes = w.finish();
    let mut r = BitReader::new(&bytes);
    for bits in 0..=32u32 {
        let v = if bits == 0 {
            0
        } else {
            u32::MAX >> (32 - bits)
        };
        assert_eq!(r.read_bits(bits), Ok(v / 3), "width {bits}");
    }
}
