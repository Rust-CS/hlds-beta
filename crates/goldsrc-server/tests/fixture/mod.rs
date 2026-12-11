//! A throwaway game directory with a tiny map and our own minimal delta.lst,
//! so the tests don't need any Valve files.

use std::path::PathBuf;
use std::sync::OnceLock;

const DELTA_LST: &str = r#"
event_t none
{
    DEFINE_DELTA( entindex, DT_INTEGER, 11, 1.0 ),
}
weapon_data_t none
{
    DEFINE_DELTA( m_iId, DT_INTEGER, 5, 1.0 ),
}
usercmd_t none
{
    DEFINE_DELTA( msec, DT_BYTE, 8, 1.0 ),
}
custom_entity_state_t none
{
    DEFINE_DELTA( origin[0], DT_SIGNED | DT_FLOAT, 21, 8.0 ),
}
entity_state_player_t none
{
    DEFINE_DELTA( origin[0], DT_SIGNED | DT_FLOAT, 21, 8.0 ),
    DEFINE_DELTA( modelindex, DT_INTEGER, 10, 1.0 ),
}
entity_state_t none
{
    DEFINE_DELTA( origin[0], DT_SIGNED | DT_FLOAT, 21, 8.0 ),
    DEFINE_DELTA( modelindex, DT_INTEGER, 10, 1.0 ),
}
clientdata_t none
{
    DEFINE_DELTA( origin[0], DT_SIGNED | DT_FLOAT, 24, 1024.0 ),
    DEFINE_DELTA( health, DT_SIGNED | DT_FLOAT, 9, 1.0 ),
}
"#;

const ENTITIES: &str = r#"{
"classname" "worldspawn"
"skyname" "desert"
}
{
"classname" "info_player_start"
"origin" "100 200 36"
"angles" "0 90 0"
}
"#;

fn bsp(entities: &str) -> Vec<u8> {
    const LUMPS: usize = 15;
    const LEAFS: usize = 10;
    const MODELS: usize = 14;

    let mut entities = entities.as_bytes().to_vec();
    entities.push(0);
    let mut leaf = vec![0u8; 28];
    leaf[0..4].copy_from_slice(&(-1i32).to_le_bytes()); // empty contents
    leaf[4..8].copy_from_slice(&(-1i32).to_le_bytes()); // no visibility data
    let mut model = Vec::new();
    for v in [-64.0f32, -64.0, -64.0, 64.0, 64.0, 64.0, 0.0, 0.0, 0.0] {
        model.extend(v.to_le_bytes());
    }
    for v in [-1i32, -1, -1, -1, 0, 0, 0] {
        model.extend(v.to_le_bytes());
    }

    let mut lumps: Vec<Vec<u8>> = vec![Vec::new(); LUMPS];
    lumps[0] = entities;
    lumps[LEAFS] = leaf;
    lumps[MODELS] = model;

    let mut out = 30i32.to_le_bytes().to_vec();
    let mut offset = 4 + LUMPS * 8;
    for lump in &lumps {
        out.extend((offset as i32).to_le_bytes());
        out.extend((lump.len() as i32).to_le_bytes());
        offset += lump.len();
    }
    for lump in &lumps {
        out.extend(lump);
    }
    out
}

/// Returns a base directory containing `cstrike/maps/test.bsp` and `cstrike/delta.lst`.
pub fn base_dir() -> PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("goldsrc-server-test-{}", std::process::id()));
        let game = dir.join("cstrike");
        std::fs::create_dir_all(game.join("maps")).unwrap();
        std::fs::write(game.join("maps/test.bsp"), bsp(ENTITIES)).unwrap();
        let mut spawns = String::from("{\n\"classname\" \"worldspawn\"\n}\n");
        for (class, y) in [("info_player_start", 128), ("info_player_deathmatch", -128)] {
            for i in 0..50 {
                let x = i * 64;
                use std::fmt::Write;
                writeln!(
                    spawns,
                    "{{\n\"classname\" \"{class}\"\n\"origin\" \"{x} {y} 36\"\n}}"
                )
                .unwrap();
            }
        }
        std::fs::write(game.join("maps/hundred.bsp"), bsp(&spawns)).unwrap();
        std::fs::write(game.join("delta.lst"), DELTA_LST).unwrap();
        dir
    })
    .clone()
}
