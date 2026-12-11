use std::path::PathBuf;

use goldsrc_delta::desc::{DT_FLOAT, DT_SIGNED};
use goldsrc_delta::layout::field_offset;
use goldsrc_delta::{
    BitReader, BitWriter, DeltaDescription, DeltaField, DeltaFile, Error, FieldKind, Record,
    SEND_ORDER, Value, changed_fields, decode, decode_at, description_message, encode, encode_at,
    meta_description, read_description, write_description, write_fields,
};

fn real_lst(game: &str) -> Option<String> {
    let base = std::env::var_os("GOLDSRC_SERVER_DIR")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join("cs16-dev/server")))?;
    let path = base.join(game).join("delta.lst");
    match std::fs::read_to_string(&path) {
        Ok(s) => Some(s),
        Err(_) => {
            eprintln!("skipping: {} not found", path.display());
            None
        }
    }
}

fn small_desc() -> DeltaDescription {
    let fields = vec![
        DeltaField::new("a", FieldKind::Integer, false, 8, 1.0),
        DeltaField::new("b", FieldKind::Float, true, 10, 8.0),
        DeltaField::new("c", FieldKind::String, false, 1, 1.0),
    ];
    DeltaDescription::new("small", None, fields).unwrap()
}

#[test]
fn golden_delta() {
    let d = small_desc();
    let from = Record::zeroed(&d);
    let mut to = from.clone();
    to.set(1, Value::Float(-1.5));
    to.set(2, Value::str("hi"));
    let mut w = BitWriter::new();
    assert_eq!(encode(&d, &from, &to, &mut w, false), 2);
    assert_eq!(w.bit_len(), 45);
    assert_eq!(w.finish(), [0x31, 0xC8, 0x00, 0x2D, 0x0D, 0x00]);
}

#[test]
fn unchanged_writes_nothing_unless_forced() {
    let d = small_desc();
    let rec = Record::zeroed(&d);
    let mut w = BitWriter::new();
    assert_eq!(encode(&d, &rec, &rec, &mut w, false), 0);
    assert_eq!(w.bit_len(), 0);
    assert_eq!(encode(&d, &rec, &rec, &mut w, true), 0);
    assert_eq!(w.bit_len(), 3);
    let bytes = w.finish();
    assert_eq!(bytes, [0]);
    assert_eq!(decode(&d, &rec, &mut BitReader::new(&bytes)).unwrap(), rec);
}

#[test]
fn strings_compare_case_insensitively() {
    let d = small_desc();
    let mut a = Record::new();
    a.set(2, Value::str("Hello"));
    let mut b = Record::new();
    b.set(2, Value::str("hELLO"));
    assert_eq!(changed_fields(&d, &a, &b), 0);
}

#[test]
fn mask_header_spans_bytes() {
    let fields = (0..20)
        .map(|i| DeltaField::new(&format!("f{i}"), FieldKind::Integer, false, 4, 1.0))
        .collect();
    let d = DeltaDescription::new("wide", None, fields).unwrap();
    let from = Record::zeroed(&d);
    let mut to = from.clone();
    to.set(17, Value::Int(9));
    let mut w = BitWriter::new();
    encode(&d, &from, &to, &mut w, false);
    // 3 bits (=3) + mask bytes [0, 0, 0x02] + 4 bits of 9
    assert_eq!(w.bit_len(), 3 + 24 + 4);
    let bytes = w.finish();
    assert_eq!(bytes, [0x03, 0x00, 0x10, 0x48]);
    let out = decode(&d, &from, &mut BitReader::new(&bytes)).unwrap();
    assert_eq!(out, to);
}

#[test]
fn conditional_encoder_mask() {
    let d = small_desc();
    let from = Record::zeroed(&d);
    let mut to = from.clone();
    to.set(0, Value::Int(5));
    let mask = changed_fields(&d, &from, &to) & !1 | 0b100;
    let mut w = BitWriter::new();
    write_fields(&d, mask, &to, &mut w, 0.0);
    let bytes = w.finish();
    let out = decode(&d, &from, &mut BitReader::new(&bytes)).unwrap();
    assert_eq!(out.get(0), Some(&Value::Int(0)));
    assert_eq!(out.get(2), Some(&Value::Str(vec![])));
}

fn all_types_desc() -> DeltaDescription {
    let mut post = DeltaField::new("scale", FieldKind::Float, false, 8, 1.0);
    post.postmultiply = 0.1;
    let fields = vec![
        DeltaField::new("ub", FieldKind::Byte, false, 8, 1.0),
        DeltaField::new("sb", FieldKind::Byte, true, 8, 1.0),
        DeltaField::new("us", FieldKind::Short, false, 16, 1.0),
        DeltaField::new("ss", FieldKind::Short, true, 9, 1.0),
        DeltaField::new("ui", FieldKind::Integer, false, 32, 1.0),
        DeltaField::new("si", FieldKind::Integer, true, 18, 1.0),
        DeltaField::new("sim", FieldKind::Integer, true, 16, 128.0),
        DeltaField::new("f", FieldKind::Float, true, 24, 1024.0),
        DeltaField::new("uf", FieldKind::Float, false, 17, 1.0),
        DeltaField::new("ang", FieldKind::Angle, false, 16, 1.0),
        DeltaField::new("tw8", FieldKind::TimeWindow8, false, 8, 1.0),
        DeltaField::new("twb", FieldKind::TimeWindowBig, false, 13, 100.0),
        post,
        DeltaField::new("s", FieldKind::String, false, 1, 1.0),
    ];
    DeltaDescription::new("all", None, fields).unwrap()
}

#[test]
fn round_trip_all_types() {
    let d = all_types_desc();
    let from = Record::zeroed(&d);
    let mut to = Record::new();
    let vals = [
        ("ub", Value::Int(200)),
        ("sb", Value::Int(-100)),
        ("us", Value::Int(65000)),
        ("ss", Value::Int(-200)),
        ("ui", Value::Int(0xDEAD_BEEFu32 as i32)),
        ("si", Value::Int(-131_000)),
        ("sim", Value::Int(3)),
        ("f", Value::Float(-1234.5)),
        ("uf", Value::Float(100.0)),
        ("ang", Value::Float(45.0)),
        ("tw8", Value::Float(99.5)),
        ("twb", Value::Float(99.25)),
        ("scale", Value::Float(5.0)),
        ("s", Value::str("cl_dlmax 128")),
    ];
    for (n, v) in vals {
        assert!(to.set_named(&d, n, v));
    }
    let mut w = BitWriter::new();
    assert_eq!(encode_at(&d, &from, &to, &mut w, false, 100.0), d.len());
    let bytes = w.finish();
    let mut r = BitReader::new(&bytes);
    let out = decode_at(&d, &from, &mut r, 100.0).unwrap();
    assert_eq!(r.finish(), Ok(bytes.len()));

    for n in ["ub", "sb", "us", "ss", "ui", "si", "s"] {
        assert_eq!(out.get_named(&d, n), to.get_named(&d, n), "{n}");
    }
    let f = |n| out.get_named(&d, n).unwrap().as_f32();
    let i = |n| out.get_named(&d, n).unwrap().as_i32();
    assert_eq!(i("sim"), 3);
    assert_eq!(f("f"), -1234.5);
    assert_eq!(f("uf"), 100.0);
    assert_eq!(f("ang"), 45.0);
    assert!((f("tw8") - 99.5).abs() < 0.011);
    assert!((f("twb") - 99.25).abs() < 0.011);
    assert!((f("scale") - 0.5).abs() < 1e-6, "{}", f("scale"));
    assert_eq!(decode(&d, &out, &mut BitReader::new(&[0])).unwrap(), out);
}

#[test]
fn clamping_and_wraparound() {
    let d = all_types_desc();
    let from = Record::zeroed(&d);
    let mut to = from.clone();
    to.set_named(&d, "ss", Value::Int(1000));
    to.set_named(&d, "uf", Value::Float(-5.0));
    let mut w = BitWriter::new();
    encode(&d, &from, &to, &mut w, false);
    let bytes = w.finish();
    let out = decode(&d, &from, &mut BitReader::new(&bytes)).unwrap();
    assert_eq!(out.get_named(&d, "ss"), Some(&Value::Int(255)));
    // A negative value in an unsigned float field wraps and then saturates.
    assert_eq!(out.get_named(&d, "uf"), Some(&Value::Float(131_071.0)));
}

#[test]
fn decode_truncated_errors() {
    let d = all_types_desc();
    let from = Record::zeroed(&d);
    let mut to = from.clone();
    to.set_named(&d, "s", Value::str("abcdef"));
    to.set_named(&d, "ui", Value::Int(7));
    let mut w = BitWriter::new();
    encode(&d, &from, &to, &mut w, false);
    let bytes = w.finish();
    for len in 0..bytes.len() - 1 {
        let r = decode(&d, &from, &mut BitReader::new(&bytes[..len]));
        assert_eq!(r, Err(Error::Overrun), "len {len}");
    }
}

#[test]
fn description_validation() {
    let too_many = (0..57)
        .map(|i| DeltaField::new(&format!("f{i}"), FieldKind::Integer, false, 1, 1.0))
        .collect();
    assert_eq!(
        DeltaDescription::new("x", None, too_many),
        Err(Error::TooManyFields(57))
    );
    for f in [
        DeltaField::new("a", FieldKind::Integer, false, 33, 1.0),
        DeltaField::new("a", FieldKind::Angle, false, 23, 1.0),
        DeltaField::new("a", FieldKind::Float, true, 0, 1.0),
        DeltaField::new(&"n".repeat(32), FieldKind::Float, true, 8, 1.0),
    ] {
        assert!(DeltaDescription::new("x", None, vec![f]).is_err());
    }
}

#[test]
fn struct_offsets() {
    for (t, f, o) in [
        ("entity_state_t", "origin[2]", 24),
        ("entity_state_player_t", "angles[0]", 28),
        ("entity_state_t", "skin", 56),
        ("entity_state_t", "solid", 58),
        ("entity_state_t", "eflags", 68),
        ("entity_state_t", "rendermode", 72),
        ("entity_state_t", "rendercolor.r", 80),
        ("entity_state_t", "rendercolor.b", 82),
        ("entity_state_t", "renderfx", 84),
        ("entity_state_t", "animtime", 92),
        ("custom_entity_state_t", "controller[0]", 104),
        ("entity_state_t", "blending[1]", 109),
        ("entity_state_t", "velocity[0]", 112),
        ("entity_state_t", "spectator", 176),
        ("entity_state_t", "startpos[0]", 228),
        ("entity_state_t", "impacttime", 252),
        ("entity_state_t", "vuser4[2]", 336),
        ("clientdata_t", "origin[0]", 0),
        ("clientdata_t", "health", 64),
        ("clientdata_t", "m_flNextAttack", 124),
        ("clientdata_t", "physinfo", 140),
        ("clientdata_t", "iuser1", 396),
        ("clientdata_t", "vuser4[2]", 472),
        ("usercmd_t", "msec", 2),
        ("usercmd_t", "viewangles[0]", 4),
        ("usercmd_t", "lightlevel", 28),
        ("usercmd_t", "buttons", 30),
        ("usercmd_t", "impulse", 32),
        ("usercmd_t", "weaponselect", 33),
        ("usercmd_t", "impact_index", 36),
        ("usercmd_t", "impact_position[2]", 48),
        ("event_t", "entindex", 4),
        ("event_t", "ducking", 44),
        ("event_t", "bparam2", 68),
        ("weapon_data_t", "fuser4", 84),
        ("EVENT_T", "ORIGIN[1]", 12),
    ] {
        assert_eq!(field_offset(t, f), Some(o), "{t}.{f}");
    }
    assert_eq!(field_offset("entity_state_t", "origin[3]"), None);
    assert_eq!(field_offset("entity_state_t", "rendercolor.a"), None);
    assert_eq!(field_offset("entity_state_t", "nope"), None);
    assert_eq!(field_offset("bogus_t", "origin[0]"), None);
}

const SAMPLE: &str = r#"
// comment
entity_state_t gamedll Entity_Encode
{
	DEFINE_DELTA( animtime, DT_TIMEWINDOW_8, 8, 1.0 ),
	DEFINE_DELTA( origin[0], DT_SIGNED | DT_FLOAT, 21, 8.0 ), // trailing
	DEFINE_DELTA( angles[1], DT_ANGLE, 16, 1.0 )
	DEFINE_DELTA_POST( scale, DT_FLOAT, 8, 1.0, 0.1 )
}

clientdata_t none
{
	DEFINE_DELTA( physinfo, DT_STRING, 1, 1.0 )
}
"#;

#[test]
fn parse_sample() {
    let file = DeltaFile::parse(SAMPLE).unwrap();
    assert_eq!(file.descriptions().len(), 2);
    let e = file.get("ENTITY_STATE_T").unwrap();
    let enc = e.encoder().unwrap();
    assert_eq!(
        (enc.source.as_str(), enc.function.as_str()),
        ("gamedll", "Entity_Encode")
    );
    assert_eq!(e.len(), 4);
    let o = e.field("origin[0]").unwrap();
    assert_eq!(o.type_flags(), DT_SIGNED | DT_FLOAT);
    assert_eq!(
        (o.bits, o.premultiply, o.postmultiply, o.offset),
        (21, 8.0, 1.0, Some(16))
    );
    let s = &e.fields()[3];
    assert_eq!(
        (s.name.as_str(), s.postmultiply, s.offset),
        ("scale", 0.1, Some(64))
    );
    assert!(file.get("clientdata_t").unwrap().encoder().is_none());
}

#[test]
fn parse_errors() {
    let bad = [
        "x_t none { DEFINE_DELTA( a, DT_FLOAT, 8, 1.0 ) ",
        "entity_state_t none { DEFINE_DELTA( nosuch, DT_FLOAT, 8, 1.0 ) }",
        "entity_state_t none { DEFINE_DELTA( origin[0], DT_BOGUS, 8, 1.0 ) }",
        "entity_state_t none { DEFINE_DELTA( origin[0], DT_FLOAT | DT_BYTE, 8, 1.0 ) }",
        "entity_state_t none { DEFINE_DELTA( origin[0], DT_SIGNED, 8, 1.0 ) }",
        "entity_state_t none { DEFINE_DELTA( origin[0], DT_FLOAT, x, 1.0 ) }",
        "entity_state_t none { DEFINE_DELTA( origin[0], DT_FLOAT, 8, 1.0, 2.0 ) }",
        "entity_state_t none { DEFINE_DELTA_POST( origin[0], DT_FLOAT, 8, 1.0 ) }",
        "entity_state_t none { DEFINE_DELTA( origin[0], DT_FLOAT, 40, 1.0 ) }",
        "entity_state_t none { DEFINE_DELTA origin[0], DT_FLOAT, 8, 1.0 ) }",
        "entity_state_t none { FOO( origin[0], DT_FLOAT, 8, 1.0 ) }",
        "entity_state_t none DEFINE_DELTA( origin[0], DT_FLOAT, 8, 1.0 ) }",
        "entity_state_t gamedll",
        "entity_state_t",
        "{ }",
        "entity_state_t none { DEFINE_DELTA( \"\", DT_FLOAT, 8, 1.0 ) }",
        "entity_state_t none { DEFINE_DELTA(",
        "entity_state_t none { DEFINE_DELTA( origin[0], DT_FLOAT",
    ];
    for src in bad {
        assert!(DeltaFile::parse(src).is_err(), "accepted: {src}");
    }
    assert!(DeltaFile::parse("").unwrap().descriptions().is_empty());
    let err = DeltaFile::parse("\n\nentity_state_t none { DEFINE_DELTA( zz, DT_FLOAT, 8, 1.0 ) }")
        .unwrap_err();
    assert!(matches!(err, Error::Parse { line: 3, .. }), "{err}");
}

#[test]
fn parse_never_panics_on_prefixes() {
    let Some(text) = real_lst("cstrike") else {
        return;
    };
    for end in (0..text.len()).step_by(7) {
        let _ = DeltaFile::parse(&text[..end]);
    }
}

#[test]
fn golden_meta_animtime() {
    let field = DeltaFile::parse(SAMPLE)
        .unwrap()
        .get("entity_state_t")
        .unwrap()
        .fields()[0]
        .clone();
    let d = DeltaDescription::new("t", None, vec![field]).unwrap();
    let mut w = BitWriter::new();
    write_description(&d, &mut w).unwrap();
    assert_eq!(w.bit_len(), 227);
    assert_eq!(
        w.finish(),
        [
            0x01, 0x00, 0xf9, 0x03, 0x01, 0x00, 0x00, 0x08, 0x73, 0x4b, 0x6b, 0xa3, 0x4b, 0x6b,
            0x2b, 0x03, 0xe0, 0x02, 0x08, 0x40, 0x00, 0x7d, 0x00, 0x00, 0x00, 0x7d, 0x00, 0x00,
            0x00
        ]
    );
}

#[test]
fn golden_meta_zero_offset_is_omitted() {
    let mut f = DeltaField::new("origin[0]", FieldKind::Float, true, 24, 1024.0);
    f.offset = Some(0);
    let d = DeltaDescription::new("clientdata_t", None, vec![f]).unwrap();
    let mut w = BitWriter::new();
    write_description(&d, &mut w).unwrap();
    assert_eq!(w.bit_len(), 219);
    assert_eq!(
        w.finish(),
        [
            0x01, 0x00, 0xd9, 0x23, 0x00, 0x00, 0x00, 0x7c, 0x93, 0x4b, 0x3b, 0x4b, 0x73, 0xdb,
            0x82, 0xe9, 0x02, 0x08, 0xc0, 0x00, 0x00, 0xf4, 0x01, 0x00, 0x7d, 0x00, 0x00, 0x00
        ]
    );
}

#[test]
fn meta_description_shape() {
    let m = meta_description();
    let shape: Vec<_> = m
        .fields()
        .iter()
        .map(|f| (f.name.as_str(), f.kind, f.bits, f.premultiply))
        .collect();
    assert_eq!(
        shape,
        [
            ("fieldType", FieldKind::Integer, 32, 1.0),
            ("fieldName", FieldKind::String, 1, 1.0),
            ("fieldOffset", FieldKind::Integer, 16, 1.0),
            ("fieldSize", FieldKind::Integer, 8, 1.0),
            ("significant_bits", FieldKind::Integer, 8, 1.0),
            ("premultiply", FieldKind::Float, 32, 4000.0),
            ("postmultiply", FieldKind::Float, 32, 4000.0),
        ]
    );
}

#[test]
fn missing_offset_is_an_error() {
    let d = small_desc();
    assert_eq!(
        write_description(&d, &mut BitWriter::new()),
        Err(Error::MissingOffset("a".into()))
    );
}

fn check_real(game: &str, expected_fields: [usize; 7]) {
    let Some(text) = real_lst(game) else {
        return;
    };
    let file = DeltaFile::parse(&text).unwrap();
    let sent = file.in_send_order().unwrap();
    let names: Vec<_> = sent.iter().map(|d| d.name()).collect();
    assert_eq!(names, SEND_ORDER);
    let counts: Vec<_> = sent.iter().map(|d| d.len()).collect();
    assert_eq!(counts, expected_fields, "{game}");

    let enc = |n: &str| file.get(n).unwrap().encoder().map(|e| e.function.clone());
    assert_eq!(enc("entity_state_t").as_deref(), Some("Entity_Encode"));
    assert_eq!(
        enc("entity_state_player_t").as_deref(),
        Some("Player_Encode")
    );
    assert_eq!(
        enc("custom_entity_state_t").as_deref(),
        Some("Custom_Encode")
    );
    assert_eq!(enc("clientdata_t"), None);

    let custom = file.get("custom_entity_state_t").unwrap();
    assert_eq!(custom.field("animtime").unwrap().postmultiply, 0.1);
    let ent = file.get("entity_state_t").unwrap();
    let it = ent.field("impacttime").unwrap();
    assert_eq!(
        (it.kind, it.bits, it.premultiply),
        (FieldKind::TimeWindowBig, 13, 100.0)
    );

    for d in sent {
        assert!(d.fields().iter().all(|f| f.offset.is_some()));
        let msg = description_message(d).unwrap();
        assert_eq!(msg[0], 14);
        let name_end = msg.iter().position(|&b| b == 0).unwrap();
        assert_eq!(&msg[1..name_end], d.name().as_bytes());
        let mut r = BitReader::new(&msg[name_end + 1..]);
        let back = read_description(d.name(), &mut r).unwrap();
        assert_eq!(r.finish(), Ok(msg.len() - name_end - 1));
        assert_eq!(back.fields(), d.fields(), "{}", d.name());
    }
}

#[test]
fn parse_real_cstrike() {
    check_real("cstrike", [14, 18, 15, 19, 48, 52, 47]);
}

#[test]
fn parse_real_valve() {
    check_real("valve", [14, 20, 15, 19, 49, 52, 50]);
}

#[test]
fn real_entity_round_trip() {
    let Some(text) = real_lst("cstrike") else {
        return;
    };
    let file = DeltaFile::parse(&text).unwrap();
    let d = file.get("entity_state_player_t").unwrap();
    let from = Record::zeroed(d);
    let mut to = from.clone();
    to.set_named(d, "origin[0]", Value::Float(-1024.5));
    to.set_named(d, "origin[1]", Value::Float(2047.25));
    to.set_named(d, "angles[1]", Value::Float(180.0));
    to.set_named(d, "modelindex", Value::Int(300));
    to.set_named(d, "rendercolor.g", Value::Int(255));
    to.set_named(d, "skin", Value::Int(-5));
    let mut w = BitWriter::new();
    assert_eq!(encode(d, &from, &to, &mut w, false), 6);
    let bytes = w.finish();
    let out = decode(d, &from, &mut BitReader::new(&bytes)).unwrap();
    assert_eq!(out, to);
}
