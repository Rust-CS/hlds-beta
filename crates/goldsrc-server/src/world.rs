use std::path::{Path, PathBuf};

use goldsrc_bsp::{Bsp, Entity};
use goldsrc_delta::DeltaFile;

use crate::anim::PlayerAnims;
use crate::game::Team;
use goldsrc_physics::{
    CONTENTS_LADDER, CONTENTS_WATER, CollisionMap, MoveVars, PhysEnt, SOLID_BSP, SOLID_NOT,
};

/// Brush entity classes that are drawn. Triggers, buy zones and the like are
/// brush entities too but must stay invisible.
const VISIBLE_BRUSH_CLASSES: &[&str] = &[
    "func_wall",
    "func_wall_toggle",
    "func_door",
    "func_door_rotating",
    "func_breakable",
    "func_illusionary",
    "func_button",
    "func_rot_button",
    "func_rotating",
    "func_train",
    "func_tracktrain",
    "func_pushable",
    "func_water",
    "func_conveyor",
    "func_pendulum",
    "func_plat",
    "momentary_door",
    "momentary_rot_button",
];

const KRENDER_TRANS_TEXTURE: i32 = 2;

/// Classes whose spawn code turns the `angles` key into a move direction and
/// resets the entity's angles.
const MOVEDIR_CLASSES: &[&str] = &[
    "func_door",
    "func_door_rotating",
    "func_button",
    "func_rot_button",
    "func_water",
    "func_conveyor",
    "momentary_door",
    "momentary_rot_button",
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub origin: [f32; 3],
    pub angles: [f32; 3],
    pub team: Team,
}

/// An axis-aligned trigger volume, optionally for one team only.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Zone {
    pub mins: [f32; 3],
    pub maxs: [f32; 3],
    pub team: Option<Team>,
    /// The map entity the zone comes from (bomb targets fire its `target`).
    pub entity: Option<usize>,
}

impl Zone {
    pub fn contains(&self, p: [f32; 3]) -> bool {
        (0..3).all(|i| p[i] >= self.mins[i] && p[i] <= self.maxs[i])
    }
}

const BOMB_POINT_RADIUS: f32 = 256.0;

fn load_decals(game_dir: &Path) -> Vec<(String, u32)> {
    let fallback = game_dir.parent().map(|p| p.join("valve/decals.wad"));
    let data = std::fs::read(game_dir.join("decals.wad"))
        .ok()
        .or_else(|| std::fs::read(fallback?).ok());
    data.map_or_else(Vec::new, |d| wad_lumps(&d))
}

/// `(name, size)` of every lump in a WAD3 file, in directory order.
pub fn wad_lumps(d: &[u8]) -> Vec<(String, u32)> {
    let int = |o: usize| {
        d.get(o..o + 4)
            .map(|b| i32::from_le_bytes(b.try_into().unwrap()))
    };
    if d.get(..4) != Some(b"WAD3") {
        return Vec::new();
    }
    let (Some(count), Some(dir)) = (int(4), int(8)) else {
        return Vec::new();
    };
    (0..count.max(0) as usize)
        .map_while(|i| {
            let at = dir as usize + i * 32;
            let size = int(at + 4)?;
            let raw = d.get(at + 16..at + 32)?;
            let end = raw.iter().position(|&b| b == 0).unwrap_or(16);
            Some((
                String::from_utf8_lossy(&raw[..end]).into_owned(),
                size.max(0) as u32,
            ))
        })
        .collect()
}

fn bomb_zones(entities: &[Entity], bounds: &[([f32; 3], [f32; 3])]) -> Vec<Zone> {
    let brushes: Vec<Zone> = entities
        .iter()
        .enumerate()
        .filter(|(_, e)| e.classname() == Some("func_bomb_target"))
        .filter_map(|(index, e)| {
            let submodel: usize = e.get("model")?.strip_prefix('*')?.parse().ok()?;
            let &(mins, maxs) = bounds.get(submodel).filter(|_| submodel > 0)?;
            let origin = vec3(e.get("origin"));
            Some(Zone {
                mins: std::array::from_fn(|i| mins[i] + origin[i]),
                maxs: std::array::from_fn(|i| maxs[i] + origin[i]),
                team: None,
                entity: Some(index),
            })
        })
        .collect();
    if !brushes.is_empty() {
        return brushes;
    }
    entities
        .iter()
        .enumerate()
        .filter(|(_, e)| e.classname() == Some("info_bomb_target"))
        .map(|(index, e)| {
            let o = vec3(e.get("origin"));
            Zone {
                mins: o.map(|v| v - BOMB_POINT_RADIUS),
                maxs: o.map(|v| v + BOMB_POINT_RADIUS),
                team: None,
                entity: Some(index),
            }
        })
        .collect()
}

/// Without `func_buyzone` entities every spawn point gets a zone around it.
const SPAWN_BUY_RADIUS: f32 = 200.0;

fn buy_zones(entities: &[Entity], bounds: &[([f32; 3], [f32; 3])]) -> Vec<Zone> {
    let zones: Vec<Zone> = entities
        .iter()
        .filter(|e| e.classname() == Some("func_buyzone"))
        .filter_map(|e| {
            let submodel: usize = e.get("model")?.strip_prefix('*')?.parse().ok()?;
            let &(mins, maxs) = bounds.get(submodel).filter(|_| submodel > 0)?;
            let origin = vec3(e.get("origin"));
            let team = match int(e.get("team")) {
                1 => Some(Team::Terrorist),
                2 => Some(Team::CounterTerrorist),
                _ => None,
            };
            Some(Zone {
                mins: std::array::from_fn(|i| mins[i] + origin[i]),
                maxs: std::array::from_fn(|i| maxs[i] + origin[i]),
                team,
                entity: None,
            })
        })
        .collect();
    if !zones.is_empty() {
        return zones;
    }
    let spawns = spawn_points(entities);
    let both_teams = [Team::Terrorist, Team::CounterTerrorist]
        .iter()
        .all(|t| spawns.iter().any(|p| p.team == *t));
    spawns
        .iter()
        .map(|p| Zone {
            mins: p.origin.map(|v| v - SPAWN_BUY_RADIUS),
            maxs: p.origin.map(|v| v + SPAWN_BUY_RADIUS),
            team: both_teams.then_some(p.team),
            entity: None,
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct BrushEntity {
    /// Index into the BSP model lump (`*N`).
    pub submodel: usize,
    pub origin: [f32; 3],
    pub angles: [f32; 3],
    pub rendermode: i32,
    pub renderamt: i32,
    pub rendercolor: [i32; 3],
    pub renderfx: i32,
    pub solid: i32,
    /// Contents override for non-solid volumes (water, ladders).
    pub skin: i32,
    /// Model bounds; the client ignores entities whose bounds are zero.
    pub mins: [f32; 3],
    pub maxs: [f32; 3],
    /// Index into `World::entities`.
    pub entity: usize,
    /// Removed by the map logic: not sent and not solid.
    pub hidden: bool,
    /// Texture frame; 1 shows the `+A` textures of a pressed button.
    pub frame: i32,
}

impl BrushEntity {
    fn physent<'a>(&self, map: &'a CollisionMap) -> PhysEnt<'a> {
        let mut ent = PhysEnt::brush(map, self.submodel, self.origin);
        ent.angles = self.angles;
        ent.solid = self.solid;
        ent.skin = self.skin;
        ent.rendermode = self.rendermode;
        ent
    }
}

pub struct World {
    pub map_name: String,
    pub map_size: u32,
    pub map_crc: u32,
    pub submodels: usize,
    pub sky_name: String,
    pub spawns: Vec<Placement>,
    pub brushes: Vec<BrushEntity>,
    pub ladders: Vec<BrushEntity>,
    /// The brushes as they spawned: the baselines clients were sent.
    pub spawn_brushes: Vec<BrushEntity>,
    pub entities: Vec<goldsrc_bsp::Entity>,
    /// Brush model bounds by submodel, spread by one unit.
    pub model_bounds: Vec<([f32; 3], [f32; 3])>,
    /// Light styles switched by the map, over the built-in table.
    pub light_styles: Vec<(u8, String)>,
    /// Lump names and sizes of `decals.wad`; the position is the decal index.
    pub decals: Vec<(String, u32)>,
    pub buy_zones: Vec<Zone>,
    /// `func_bomb_target` brushes, or boxes around `info_bomb_target` points.
    pub bomb_zones: Vec<Zone>,
    pub collision: CollisionMap,
    pub move_vars: MoveVars,
    pub deltas: DeltaFile,
    pub player_anims: PlayerAnims,
    pub spawn_count: i32,
}

#[derive(Debug)]
pub enum LoadError {
    Map(PathBuf, goldsrc_bsp::BspError),
    Deltas(PathBuf, String),
    NoSpawnPoints,
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LoadError::Map(p, e) => write!(f, "can't load {}: {e}", p.display()),
            LoadError::Deltas(p, e) => write!(f, "can't load {}: {e}", p.display()),
            LoadError::NoSpawnPoints => write!(f, "map has no spawn points"),
        }
    }
}

impl std::error::Error for LoadError {}

impl World {
    pub fn load(game_dir: &Path, map_name: &str) -> Result<Self, LoadError> {
        Self::load_for_protocol(game_dir, map_name, goldsrc_proto::PROTOCOL_VERSION)
    }

    pub(crate) fn load_for_protocol(
        game_dir: &Path,
        map_name: &str,
        protocol: i32,
    ) -> Result<Self, LoadError> {
        let map_path = game_dir.join("maps").join(format!("{map_name}.bsp"));
        let bsp = Bsp::from_file(&map_path).map_err(|e| LoadError::Map(map_path.clone(), e))?;

        let delta_path = game_dir.join("delta.lst");
        let mut deltas = std::fs::read_to_string(&delta_path)
            .map_err(|e| e.to_string())
            .and_then(|text| DeltaFile::parse(&text).map_err(|e| e.to_string()))
            .map_err(|e| LoadError::Deltas(delta_path.clone(), e))?;

        if let Some(missing) = crate::signon::REQUIRED_DELTAS
            .iter()
            .find(|name| deltas.get(name).is_none())
        {
            return Err(LoadError::Deltas(
                delta_path,
                format!("no {missing} description"),
            ));
        }

        if protocol == goldsrc_proto::EXTENDED_PROTOCOL_VERSION {
            for name in [
                "entity_state_t",
                "entity_state_player_t",
                "custom_entity_state_t",
            ] {
                let desc = deltas
                    .get_mut(name)
                    .expect("checked required delta descriptions");
                if let Some(index) = desc.index_of("owner") {
                    let mut fields = desc.fields().to_vec();
                    let owner = &mut fields[index];
                    owner.bits = owner.bits.max(7 + u32::from(owner.signed));
                    *desc =
                        goldsrc_delta::DeltaDescription::new(name, desc.encoder().cloned(), fields)
                            .map_err(|e| LoadError::Deltas(delta_path.clone(), e.to_string()))?;
                }
            }
        }

        let bounds: Vec<_> = bsp
            .models()
            .iter()
            .map(|m| (m.mins.map(|v| v - 1.0), m.maxs.map(|v| v + 1.0)))
            .collect();
        let spawns = spawn_points(bsp.entities());
        if spawns.is_empty() {
            return Err(LoadError::NoSpawnPoints);
        }

        let brushes = brush_entities(bsp.entities(), &bounds, VISIBLE_BRUSH_CLASSES);
        let ladders = brush_entities(bsp.entities(), &bounds, &["func_ladder"]);
        Ok(Self {
            map_name: map_name.to_string(),
            map_size: bsp.bytes().len() as u32,
            map_crc: bsp.map_crc(),
            submodels: bsp.models().len().saturating_sub(1),
            sky_name: bsp
                .worldspawn()
                .and_then(|w| w.get("skyname"))
                .unwrap_or("desert")
                .to_string(),
            spawns,
            spawn_brushes: brushes.iter().chain(&ladders).cloned().collect(),
            brushes,
            ladders,
            entities: bsp.entities().to_vec(),
            buy_zones: buy_zones(bsp.entities(), &bounds),
            bomb_zones: bomb_zones(bsp.entities(), &bounds),
            model_bounds: bounds,
            light_styles: Vec::new(),
            decals: load_decals(game_dir),
            collision: CollisionMap::from_bsp(&bsp),
            move_vars: MoveVars::default(),
            deltas,
            player_anims: PlayerAnims::load(game_dir),
            spawn_count: 1,
        })
    }

    /// Brush entities sent to clients, in entity-number order.
    pub fn networked_brushes(&self) -> impl Iterator<Item = &BrushEntity> {
        self.brushes.iter().chain(&self.ladders)
    }

    /// How many players a team can hold: one per spawn point (all points if it has none).
    pub fn spawn_count(&self, team: Team) -> usize {
        match self.spawns.iter().filter(|p| p.team == team).count() {
            0 => self.spawns.len().max(1),
            n => n,
        }
    }

    /// A spawn point for `team` whose player box is clear of `occupied`
    /// origins, trying the points in a rotating order from `start`. Teams
    /// without points of their own use the other team's.
    pub fn spawn_point(&self, team: Team, occupied: &[[f32; 3]], start: usize) -> Placement {
        let pool = self.team_spawns(team);
        let clear = |p: &Placement| {
            occupied.iter().all(|o| {
                (o[0] - p.origin[0]).abs() > 32.0
                    || (o[1] - p.origin[1]).abs() > 32.0
                    || (o[2] - p.origin[2]).abs() > 72.0
            })
        };
        let n = pool.len();
        *(0..n)
            .map(|i| pool[(start + i) % n])
            .find(|p| clear(p))
            .unwrap_or(pool[start % n])
    }

    pub(crate) fn team_spawns(&self, team: Team) -> Vec<&Placement> {
        let own: Vec<_> = self.spawns.iter().filter(|p| p.team == team).collect();
        if own.is_empty() {
            self.spawns.iter().collect()
        } else {
            own
        }
    }

    pub fn map_path(&self) -> String {
        format!("maps/{}.bsp", self.map_name)
    }

    /// The world first, then every brush that blocks movement or overrides contents.
    pub fn physents(&self) -> Vec<PhysEnt<'_>> {
        std::iter::once(PhysEnt::world(&self.collision))
            .chain(
                self.physent_brushes()
                    .map(|i| self.brushes[i].physent(&self.collision)),
            )
            .collect()
    }

    /// Indices of the brushes that become physents 1.., in physent order.
    pub fn physent_brushes(&self) -> impl Iterator<Item = usize> + '_ {
        self.brushes
            .iter()
            .enumerate()
            .filter(|(_, b)| !b.hidden && (b.solid != SOLID_NOT || b.skin != 0))
            .map(|(i, _)| i)
    }

    pub fn moveents(&self) -> Vec<PhysEnt<'_>> {
        self.ladders
            .iter()
            .map(|b| b.physent(&self.collision))
            .collect()
    }
}

fn vec3(text: Option<&str>) -> [f32; 3] {
    let mut out = [0.0; 3];
    for (slot, part) in out
        .iter_mut()
        .zip(text.unwrap_or_default().split_whitespace())
    {
        *slot = part.parse().unwrap_or(0.0);
    }
    out
}

fn int(text: Option<&str>) -> i32 {
    text.and_then(|t| t.trim().parse::<f32>().ok())
        .map_or(0, |v| v as i32)
}

fn spawn_points(entities: &[Entity]) -> Vec<Placement> {
    let by_class = |class: &'static str, team: Team| {
        entities
            .iter()
            .filter(move |e| e.classname() == Some(class))
            .map(move |e| Placement {
                origin: vec3(e.get("origin")),
                angles: vec3(e.get("angles")),
                team,
            })
    };
    by_class("info_player_start", Team::CounterTerrorist)
        .chain(by_class("info_player_deathmatch", Team::Terrorist))
        .collect()
}

/// `bounds` are the BSP model bounds spread by one unit, as `SET_MODEL` leaves them.
fn brush_entities(
    entities: &[Entity],
    bounds: &[([f32; 3], [f32; 3])],
    classes: &[&str],
) -> Vec<BrushEntity> {
    entities
        .iter()
        .enumerate()
        .filter(|(_, e)| e.classname().is_some_and(|c| classes.contains(&c)))
        .filter_map(|(entity, e)| {
            let class = e.classname()?;
            let submodel: usize = e.get("model")?.strip_prefix('*')?.parse().ok()?;
            let &(mins, maxs) = bounds.get(submodel).filter(|_| submodel > 0)?;
            let color = vec3(e.get("rendercolor"));
            let (solid, skin) = match class {
                "func_illusionary" => (SOLID_NOT, 0),
                "func_water" => (
                    SOLID_NOT,
                    e.get("skin").map_or(CONTENTS_WATER, |s| int(Some(s))),
                ),
                "func_ladder" => (SOLID_NOT, CONTENTS_LADDER),
                "func_door" | "func_door_rotating" if int(e.get("spawnflags")) & 8 != 0 => {
                    (SOLID_NOT, 0)
                }
                "func_rot_button" if int(e.get("spawnflags")) & 1 != 0 => (SOLID_NOT, 0),
                _ => (SOLID_BSP, 0),
            };
            let angles = if MOVEDIR_CLASSES.contains(&class) {
                [0.0; 3]
            } else {
                vec3(e.get("angles"))
            };
            // Ladders are networked for prediction but drawn fully transparent.
            let (rendermode, renderamt) = if class == "func_ladder" {
                (KRENDER_TRANS_TEXTURE, 0)
            } else {
                (int(e.get("rendermode")), int(e.get("renderamt")))
            };
            Some(BrushEntity {
                submodel,
                origin: vec3(e.get("origin")),
                angles,
                rendermode,
                renderamt,
                rendercolor: color.map(|c| c as i32),
                renderfx: int(e.get("renderfx")),
                solid,
                skin,
                mins,
                maxs,
                entity,
                hidden: false,
                frame: 0,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entity(pairs: &[(&str, &str)]) -> Entity {
        Entity {
            pairs: pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        }
    }

    #[test]
    fn picks_spawns_and_visible_brushes_only() {
        let ents = [
            entity(&[("classname", "worldspawn")]),
            entity(&[
                ("classname", "info_player_start"),
                ("origin", "1 2 3"),
                ("angles", "0 90 0"),
            ]),
            entity(&[
                ("classname", "func_wall"),
                ("model", "*1"),
                ("rendermode", "4"),
                ("renderamt", "255"),
            ]),
            entity(&[("classname", "func_buyzone"), ("model", "*2")]),
            entity(&[("classname", "func_door"), ("model", "*9")]),
        ];
        let spawns = spawn_points(&ents);
        assert_eq!(
            spawns,
            [Placement {
                origin: [1.0, 2.0, 3.0],
                angles: [0.0, 90.0, 0.0],
                team: Team::CounterTerrorist,
            }]
        );
        let bounds = [
            ([0.0; 3], [0.0; 3]),
            ([-2.0; 3], [5.0; 3]),
            ([0.0; 3], [0.0; 3]),
        ];
        let brushes = brush_entities(&ents, &bounds, VISIBLE_BRUSH_CLASSES);
        assert_eq!(brushes.len(), 1);
        assert_eq!((brushes[0].mins, brushes[0].maxs), bounds[1]);
        assert_eq!(
            (
                brushes[0].submodel,
                brushes[0].rendermode,
                brushes[0].renderamt
            ),
            (1, 4, 255)
        );
    }
}

#[cfg(test)]
mod decal_tests {
    use super::*;

    #[test]
    fn wad_directory_is_read_in_order() {
        let mut d = b"WAD3".to_vec();
        d.extend_from_slice(&2i32.to_le_bytes());
        d.extend_from_slice(&12i32.to_le_bytes());
        for (name, size) in [("{scorch1", 100i32), ("{bigshot", 7)] {
            let mut e = vec![0u8; 32];
            e[4..8].copy_from_slice(&size.to_le_bytes());
            e[16..16 + name.len()].copy_from_slice(name.as_bytes());
            d.extend(e);
        }
        assert_eq!(
            wad_lumps(&d),
            vec![("{scorch1".to_string(), 100), ("{bigshot".to_string(), 7)]
        );
        let home = std::env::var("HOME").unwrap_or_default();
        let game = Path::new(&home).join(".steam/steam/steamapps/common/Half-Life/cstrike");
        let decals = load_decals(&game);
        if !decals.is_empty() {
            assert!(decals.iter().any(|(n, _)| n == "{scorch1"));
        }
    }
}
