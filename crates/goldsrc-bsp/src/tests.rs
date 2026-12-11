use super::*;

fn le(words: &[i32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

fn f(v: f32) -> i32 {
    v.to_bits() as i32
}

fn shorts(v: &[i16]) -> Vec<u8> {
    v.iter().flat_map(|w| w.to_le_bytes()).collect()
}

fn minimal_lumps() -> [Vec<u8>; LUMP_COUNT] {
    let mut l: [Vec<u8>; LUMP_COUNT] = Default::default();
    l[Lump::Entities as usize] =
        b"{\n\"classname\" \"worldspawn\"\n}\n{\n\"classname\" \"info_player_start\"\n\"origin\" \"0 0 64\"\n}\n\0"
            .to_vec();
    l[Lump::Planes as usize] = le(&[f(0.0), f(0.0), f(1.0), f(16.0), 2]);
    l[Lump::Vertices as usize] = le(&[f(1.0), f(2.0), f(3.0), f(4.0), f(5.0), f(6.0)]);
    let mut node = le(&[0]);
    node.extend(shorts(&[-1, -2, -8, -8, -8, 8, 8, 8, 0, 0]));
    l[Lump::Nodes as usize] = node;
    let mut clip = le(&[0]);
    clip.extend(shorts(&[-1, -2]));
    l[Lump::ClipNodes as usize] = clip;
    for (contents, visofs) in [(-2, -1), (-1, 0)] {
        let mut leaf = le(&[contents, visofs]);
        leaf.extend(shorts(&[-8, -8, -8, 8, 8, 8, 0, 0]));
        leaf.extend([1, 2, 3, 4]);
        l[Lump::Leafs as usize].extend(leaf);
    }
    l[Lump::Visibility as usize] = vec![0xFF];
    l[Lump::Edges as usize] = shorts(&[0, 1]);
    l[Lump::SurfEdges as usize] = le(&[0, -0]);
    let mut model = le(&[f(-8.0), f(-8.0), f(-8.0), f(8.0), f(8.0), f(8.0)]);
    model.extend(le(&[f(0.0), f(0.0), f(0.0), 0, 0, 0, 0, 1, 0, 0]));
    l[Lump::Models as usize] = model;
    l[Lump::Lighting as usize] = vec![9, 9, 9];
    l
}

// Lumps are written in reverse index order so file order differs from CRC order.
fn build(lumps: &[Vec<u8>; LUMP_COUNT]) -> Vec<u8> {
    let mut body = Vec::new();
    let mut dir = [(0i32, 0i32); LUMP_COUNT];
    for i in (0..LUMP_COUNT).rev() {
        dir[i] = ((HEADER_LEN + body.len()) as i32, lumps[i].len() as i32);
        body.extend(&lumps[i]);
        while body.len() % 4 != 0 {
            body.push(0);
        }
    }
    let mut out = le(&[BSP_VERSION]);
    for (ofs, len) in dir {
        out.extend(le(&[ofs, len]));
    }
    out.extend(body);
    out
}

fn set_dir(data: &mut [u8], lump: Lump, ofs: i32, len: i32) {
    let at = 4 + lump as usize * 8;
    data[at..at + 4].copy_from_slice(&ofs.to_le_bytes());
    data[at + 4..at + 8].copy_from_slice(&len.to_le_bytes());
}

#[test]
fn parses_minimal_map() {
    let lumps = minimal_lumps();
    let bsp = Bsp::from_bytes(&build(&lumps)).unwrap();
    assert_eq!(bsp.entities().len(), 2);
    assert!(bsp.worldspawn().is_some());
    assert_eq!(bsp.entities()[1].get("origin"), Some("0 0 64"));
    assert_eq!(bsp.planes()[0].normal, [0.0, 0.0, 1.0]);
    assert_eq!(bsp.planes()[0].dist, 16.0);
    assert_eq!(bsp.planes()[0].kind, 2);
    assert_eq!(bsp.vertices(), &[[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]]);
    assert_eq!(bsp.nodes()[0].children, [-1, -2]);
    assert_eq!(bsp.nodes()[0].maxs, [8, 8, 8]);
    assert_eq!(bsp.clipnodes()[0].children, [-1, -2]);
    assert_eq!(bsp.leafs().len(), 2);
    assert_eq!(bsp.leafs()[1].ambient_level, [1, 2, 3, 4]);
    assert_eq!(bsp.edges(), &[Edge([0, 1])]);
    let m = bsp.models()[0];
    assert_eq!(
        (m.mins, m.maxs, m.head_nodes, m.vis_leafs),
        ([-8.0; 3], [8.0; 3], [0; 4], 1)
    );
    assert_eq!(bsp.lighting(), &[9, 9, 9]);
    assert_eq!(bsp.visibility(), &[0xFF]);
    assert!(bsp.textures().is_empty());
}

#[test]
fn map_crc_hashes_lumps_in_index_order_without_entities_or_header() {
    let lumps = minimal_lumps();
    let data = build(&lumps);
    let mut expected = crc::Crc32::new();
    for l in &lumps[1..] {
        expected.update(l);
    }
    assert_eq!(map_crc(&data).unwrap(), expected.state());
    assert_eq!(Bsp::from_bytes(&data).unwrap().map_crc(), expected.state());

    let mut blue_shift = crc::Crc32::new();
    blue_shift.update(&lumps[0]);
    for l in &lumps[2..] {
        blue_shift.update(l);
    }
    assert_eq!(
        map_crc_skipping(&data, Lump::Planes).unwrap(),
        blue_shift.state()
    );
}

#[test]
fn map_crc_ignores_entities_but_not_geometry() {
    let mut lumps = minimal_lumps();
    let base = map_crc(&build(&lumps)).unwrap();
    lumps[0] = b"{ \"classname\" \"worldspawn\" \"message\" \"changed\" }\0".to_vec();
    assert_eq!(map_crc(&build(&lumps)).unwrap(), base);
    lumps[Lump::Lighting as usize][0] = 10;
    assert_ne!(map_crc(&build(&lumps)).unwrap(), base);
}

#[test]
fn rejects_bad_header() {
    assert!(matches!(Bsp::from_bytes(&[]), Err(BspError::Truncated)));
    let good = build(&minimal_lumps());
    assert!(matches!(
        Bsp::from_bytes(&good[..HEADER_LEN - 1]),
        Err(BspError::Truncated)
    ));

    let mut v = good.clone();
    v[0] = 29;
    assert!(matches!(Bsp::from_bytes(&v), Err(BspError::Version(29))));

    for (ofs, len) in [
        (-4, 4),
        (0, -1),
        (i32::MAX, i32::MAX),
        (good.len() as i32, 1),
    ] {
        let mut v = good.clone();
        set_dir(&mut v, Lump::Edges, ofs, len);
        assert!(
            matches!(Bsp::from_bytes(&v), Err(BspError::LumpBounds(Lump::Edges))),
            "{ofs} {len}"
        );
        assert!(map_crc(&v).is_err());
    }
}

#[test]
fn rejects_bad_record_sizes() {
    let mut lumps = minimal_lumps();
    lumps[Lump::Planes as usize].push(0);
    assert!(matches!(
        Bsp::from_bytes(&build(&lumps)),
        Err(BspError::LumpSize(Lump::Planes))
    ));
}

#[test]
fn rejects_dangling_indices() {
    let cases: [(Lump, usize, Vec<u8>); 5] = [
        (Lump::Nodes, 0, le(&[1])),
        (Lump::Nodes, 4, shorts(&[-3])),
        (Lump::ClipNodes, 4, shorts(&[5])),
        (Lump::SurfEdges, 0, le(&[i32::MIN])),
        (Lump::Models, 36, le(&[7])),
    ];
    for (lump, at, patch) in cases {
        let mut lumps = minimal_lumps();
        lumps[lump as usize][at..at + patch.len()].copy_from_slice(&patch);
        match Bsp::from_bytes(&build(&lumps)) {
            Err(BspError::BadIndex { lump: l, .. }) => assert_eq!(l, lump),
            other => panic!("{lump:?}: {other:?}"),
        }
    }
}

#[test]
fn rejects_bad_entities() {
    let mut lumps = minimal_lumps();
    lumps[0] = b"{ \"classname\" \"worldspawn\"".to_vec();
    assert!(matches!(
        Bsp::from_bytes(&build(&lumps)),
        Err(BspError::Entities { .. })
    ));
}

#[test]
fn never_panics_on_corruption() {
    let good = build(&minimal_lumps());
    for n in 0..good.len() {
        let _ = Bsp::from_bytes(&good[..n]);
        let _ = map_crc(&good[..n]);
    }
    for i in 0..good.len() {
        for flip in [0x01u8, 0x80, 0xFF] {
            let mut v = good.clone();
            v[i] ^= flip;
            let _ = Bsp::from_bytes(&v);
        }
    }
}
