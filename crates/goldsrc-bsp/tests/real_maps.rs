use std::path::PathBuf;

use goldsrc_bsp::Bsp;

fn map_dirs() -> Vec<PathBuf> {
    if let Some(base) = std::env::var_os("GOLDRUST_TEST_GAME").map(PathBuf::from) {
        let path = base.join("cstrike").join("maps");
        assert!(path.is_dir(), "maps directory not found: {}", path.display());
        return vec![path];
    }
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return Vec::new();
    };
    [
        ".steam/steam/steamapps/common/Half-Life/cstrike/maps",
        "cs16-dev/server/cstrike/maps",
    ]
    .iter()
    .map(|d| home.join(d))
    .filter(|d| d.is_dir())
    .collect()
}

fn find_map(name: &str) -> Option<PathBuf> {
    map_dirs()
        .into_iter()
        .map(|d| d.join(format!("{name}.bsp")))
        .find(|p| p.is_file())
}

#[test]
fn parses_every_installed_map() {
    let mut count = 0;
    for dir in map_dirs() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for path in entries.flatten().map(|e| e.path()) {
            if path
                .extension()
                .is_none_or(|e| !e.eq_ignore_ascii_case("bsp"))
            {
                continue;
            }
            let bsp = Bsp::from_file(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            assert!(bsp.worldspawn().is_some(), "{}", path.display());
            assert!(!bsp.models().is_empty(), "{}", path.display());
            count += 1;
        }
    }
    if count == 0 {
        assert!(
            std::env::var_os("GOLDRUST_TEST_GAME").is_none(),
            "the configured maps directory contains no BSP files"
        );
        eprintln!("no installed maps found, skipping");
    }
}

#[test]
fn de_dust2_contents() {
    let Some(path) = find_map("de_dust2") else {
        eprintln!("de_dust2 not installed, skipping");
        return;
    };
    let bsp = Bsp::from_file(path).unwrap();
    assert_eq!(bsp.entities()[0].classname(), Some("worldspawn"));
    let count = |class: &str| {
        bsp.entities()
            .iter()
            .filter(|e| e.classname() == Some(class))
            .count()
    };
    assert!(count("info_player_start") > 0);
    assert!(count("info_player_deathmatch") > 0);
    assert!(count("func_bomb_target") + count("info_bomb_target") > 0);

    // Every brush entity's "*N" model must exist.
    for e in bsp.entities() {
        if let Some(n) = e.get("model").and_then(|m| m.strip_prefix('*')) {
            let n: usize = n.parse().unwrap();
            assert!(n < bsp.models().len());
        }
    }
}

// Values taken from HLDS 1.1.2.7/Stdio build 4419 log lines `Started map "..." (CRC "...")`,
// which print the stored CRC as a signed int. Only checked for the exact file sizes seen there.
#[test]
fn map_crc_matches_hlds() {
    let known: [(&str, u64, i32); 2] = [
        ("de_dust2", 2_057_288, 1_159_425_449),
        ("de_inferno", 6_269_880, -1_312_756_001),
    ];
    for (name, size, crc) in known {
        let Some(path) = find_map(name) else {
            eprintln!("{name} not installed, skipping");
            continue;
        };
        if std::fs::metadata(&path).map(|m| m.len()).ok() != Some(size) {
            eprintln!("{name} differs from the reference build, skipping");
            continue;
        }
        let bsp = Bsp::from_file(path).unwrap();
        assert_eq!(bsp.map_crc() as i32, crc, "{name}");
    }
}
