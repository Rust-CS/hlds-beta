//! Player hitboxes from the studio model, posed once per weapon family and
//! stance (frame 0 of the aim sequence, level aim; legs from the idle gait).

use std::collections::HashMap;
use std::path::Path;

use goldsrc_physics::Vec3;

type Mat3 = [[f32; 3]; 3];

const BONE_SIZE: usize = 112;
const HITBOX_SIZE: usize = 32;
const SEQ_SIZE: usize = 176;
const ANIM_SIZE: usize = 12;

#[derive(Debug, Clone, Copy)]
struct Bone {
    parent: i32,
    value: [f32; 6],
    scale: [f32; 6],
}

/// A hitbox in model space: points map to `rot * p + pos`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PosedBox {
    pub group: u8,
    rot: Mat3,
    pos: Vec3,
    mins: Vec3,
    maxs: Vec3,
}

#[derive(Debug, Clone, Default)]
pub struct HitModel {
    /// By `(weapon family, ducked)`.
    poses: HashMap<(String, bool), Vec<PosedBox>>,
}

fn i32_at(d: &[u8], o: usize) -> Option<i32> {
    Some(i32::from_le_bytes(d.get(o..o + 4)?.try_into().ok()?))
}

fn f32_at(d: &[u8], o: usize) -> Option<f32> {
    Some(f32::from_le_bytes(d.get(o..o + 4)?.try_into().ok()?))
}

fn u16_at(d: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(d.get(o..o + 2)?.try_into().ok()?))
}

fn i16_at(d: &[u8], o: usize) -> Option<i16> {
    Some(i16::from_le_bytes(d.get(o..o + 2)?.try_into().ok()?))
}

fn vec_at(d: &[u8], o: usize) -> Option<Vec3> {
    Some([f32_at(d, o)?, f32_at(d, o + 4)?, f32_at(d, o + 8)?])
}

fn mul(a: &Mat3, b: &Mat3) -> Mat3 {
    std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|k| a[r][k] * b[k][c]).sum()))
}

fn apply(m: &Mat3, v: Vec3) -> Vec3 {
    std::array::from_fn(|r| (0..3).map(|k| m[r][k] * v[k]).sum())
}

fn apply_transposed(m: &Mat3, v: Vec3) -> Vec3 {
    std::array::from_fn(|c| (0..3).map(|k| m[k][c] * v[k]).sum())
}

/// Rotation about z, then y, then x, from radians as the studio format stores them.
fn euler(x: f32, y: f32, z: f32) -> Mat3 {
    let (sx, cx) = x.sin_cos();
    let (sy, cy) = y.sin_cos();
    let (sz, cz) = z.sin_cos();
    let rz = [[cz, -sz, 0.0], [sz, cz, 0.0], [0.0, 0.0, 1.0]];
    let ry = [[cy, 0.0, sy], [0.0, 1.0, 0.0], [-sy, 0.0, cy]];
    let rx = [[1.0, 0.0, 0.0], [0.0, cx, -sx], [0.0, sx, cx]];
    mul(&mul(&rz, &ry), &rx)
}

struct Studio<'a> {
    d: &'a [u8],
    bones: Vec<(String, Bone)>,
    sequences: Vec<(String, usize)>,
}

impl<'a> Studio<'a> {
    fn parse(d: &'a [u8]) -> Option<Self> {
        if d.get(0..4)? != b"IDST" {
            return None;
        }
        let count = |o| usize::try_from(i32_at(d, o)?).ok();
        let (nb, bi) = (count(140)?, count(144)?);
        let bones = (0..nb)
            .map(|k| {
                let o = bi + k * BONE_SIZE;
                let name = d.get(o..o + 32)?;
                let name = String::from_utf8_lossy(name.split(|&b| b == 0).next()?).into_owned();
                let value = std::array::from_fn(|j| f32_at(d, o + 64 + j * 4).unwrap_or(0.0));
                let scale = std::array::from_fn(|j| f32_at(d, o + 88 + j * 4).unwrap_or(0.0));
                Some((
                    name,
                    Bone {
                        parent: i32_at(d, o + 32)?,
                        value,
                        scale,
                    },
                ))
            })
            .collect::<Option<Vec<_>>>()?;
        let (ns, si) = (count(164)?, count(168)?);
        let sequences = (0..ns)
            .map(|k| {
                let o = si + k * SEQ_SIZE;
                let name = d.get(o..o + 32)?;
                Some((
                    String::from_utf8_lossy(name.split(|&b| b == 0).next()?).into_owned(),
                    o,
                ))
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            d,
            bones,
            sequences,
        })
    }

    fn sequence(&self, name: &str) -> Option<usize> {
        self.sequences
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, o)| *o)
    }

    /// Frame-0 bone values of the middle blend of a sequence.
    fn frame0(&self, seq: usize) -> Option<Vec<[f32; 6]>> {
        let d = self.d;
        let blends = usize::try_from(i32_at(d, seq + 120)?).ok()?.max(1);
        let anim = usize::try_from(i32_at(d, seq + 124)?).ok()?;
        let base = anim + blends / 2 * self.bones.len() * ANIM_SIZE;
        self.bones
            .iter()
            .enumerate()
            .map(|(b, (_, bone))| {
                let a = base + b * ANIM_SIZE;
                let mut out = bone.value;
                for (j, v) in out.iter_mut().enumerate() {
                    let offset = usize::from(u16_at(d, a + j * 2)?);
                    if offset == 0 {
                        continue;
                    }
                    let p = a + offset;
                    let valid = *d.get(p)?;
                    let raw = if valid > 0 {
                        i16_at(d, p + 2)?
                    } else {
                        i16_at(d, p)?
                    };
                    *v += f32::from(raw) * bone.scale[j];
                }
                Some(out)
            })
            .collect()
    }

    /// Model-space bone transforms: upper body from `aim`, legs from `gait`.
    fn pose(&self, aim: usize, gait: Option<usize>) -> Option<Vec<(Mat3, Vec3)>> {
        let upper = self.frame0(aim)?;
        let lower = match gait {
            Some(g) => self.frame0(g)?,
            None => upper.clone(),
        };
        let spine = self
            .bones
            .iter()
            .position(|(n, _)| n.eq_ignore_ascii_case("Bip01 Spine"))
            .unwrap_or(0);
        let mut out: Vec<(Mat3, Vec3)> = Vec::with_capacity(self.bones.len());
        for (b, (_, bone)) in self.bones.iter().enumerate() {
            let v = if b < spine { lower[b] } else { upper[b] };
            let rot = euler(v[3], v[4], v[5]);
            let pos = [v[0], v[1], v[2]];
            let world = match usize::try_from(bone.parent).ok().and_then(|p| out.get(p)) {
                Some((prot, ppos)) => {
                    let moved = apply(prot, pos);
                    (mul(prot, &rot), std::array::from_fn(|i| ppos[i] + moved[i]))
                }
                None => (rot, pos),
            };
            out.push(world);
        }
        Some(out)
    }

    fn boxes(&self, bones: &[(Mat3, Vec3)]) -> Option<Vec<PosedBox>> {
        let d = self.d;
        let n = usize::try_from(i32_at(d, 156)?).ok()?;
        let at = usize::try_from(i32_at(d, 160)?).ok()?;
        (0..n)
            .map(|k| {
                let o = at + k * HITBOX_SIZE;
                let (rot, pos) = *bones.get(usize::try_from(i32_at(d, o)?).ok()?)?;
                Some(PosedBox {
                    group: u8::try_from(i32_at(d, o + 4)?).ok()?,
                    rot,
                    pos,
                    mins: vec_at(d, o + 8)?,
                    maxs: vec_at(d, o + 20)?,
                })
            })
            .collect()
    }
}

/// Hitgroup of the shield box, ignored without a shield.
const SHIELD_GROUP: u8 = 8;

pub const FAMILIES: [&str; 11] = [
    "knife",
    "onehanded",
    "dualpistols",
    "ak47",
    "rifle",
    "carbine",
    "mp5",
    "shotgun",
    "m249",
    "grenade",
    "c4",
];

impl HitModel {
    pub fn from_bytes(d: &[u8]) -> Self {
        let Some(studio) = Studio::parse(d) else {
            return Self::default();
        };
        let mut poses = HashMap::new();
        for family in FAMILIES {
            for ducked in [false, true] {
                let (aim, gait) = if ducked {
                    (format!("crouch_aim_{family}"), "crouch_idle")
                } else {
                    (format!("ref_aim_{family}"), "idle1")
                };
                let Some(aim) = studio.sequence(&aim) else {
                    continue;
                };
                let boxes = studio
                    .pose(aim, studio.sequence(gait))
                    .and_then(|bones| studio.boxes(&bones));
                if let Some(boxes) = boxes {
                    poses.insert((family.to_string(), ducked), boxes);
                }
            }
        }
        Self { poses }
    }

    pub fn load(game_dir: &Path, model: &str) -> Self {
        let path = game_dir
            .join("models/player")
            .join(model)
            .join(format!("{model}.mdl"));
        std::fs::read(path).map_or_else(|_| Self::default(), |d| Self::from_bytes(&d))
    }

    pub fn is_empty(&self) -> bool {
        self.poses.is_empty()
    }

    /// Where a segment first enters one of the player's hitboxes: `(t, group)`.
    pub fn trace(
        &self,
        family: &str,
        ducked: bool,
        origin: Vec3,
        yaw: f32,
        start: Vec3,
        end: Vec3,
    ) -> Option<(f32, u8)> {
        let boxes = self
            .poses
            .get(&(family.to_string(), ducked))
            .or_else(|| self.poses.get(&("knife".to_string(), ducked)))?;
        let (s, c) = yaw.to_radians().sin_cos();
        let root = [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]];
        let local = |p: Vec3| apply_transposed(&root, std::array::from_fn(|i| p[i] - origin[i]));
        let (a, b) = (local(start), local(end));
        let mut best: Option<(f32, u8)> = None;
        for bx in boxes.iter().filter(|b| b.group != SHIELD_GROUP) {
            let into =
                |p: Vec3| apply_transposed(&bx.rot, std::array::from_fn(|i| p[i] - bx.pos[i]));
            let (p, q) = (into(a), into(b));
            let delta = std::array::from_fn(|i| q[i] - p[i]);
            if let Some(t) = crate::server::trace::segment_box(p, delta, bx.mins, bx.maxs)
                && best.is_none_or(|(bt, _)| t < bt)
            {
                best = Some((t, bx.group));
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn euler_matches_axis_rotations() {
        let m = euler(0.0, 0.0, std::f32::consts::FRAC_PI_2);
        let v = apply(&m, [1.0, 0.0, 0.0]);
        assert!((v[1] - 1.0).abs() < 1e-6 && v[0].abs() < 1e-6);
    }

    #[test]
    fn real_model_has_a_head_where_expected() {
        let dir = std::env::var("HOME").unwrap_or_default();
        let game = Path::new(&dir).join(".steam/steam/steamapps/common/Half-Life/cstrike");
        let model = HitModel::load(&game, "gign");
        if model.is_empty() {
            return;
        }
        let across = |y: f32, z: f32| {
            model.trace("rifle", false, [0.0; 3], 0.0, [100.0, y, z], [-100.0, y, z])
        };
        assert_eq!(across(-4.0, 20.0).map(|h| h.1), Some(1));
        assert_eq!(
            across(0.0, 9.0).map(|h| h.1),
            Some(4),
            "the rifle arm covers the chest"
        );
        let back = model.trace(
            "rifle",
            false,
            [0.0; 3],
            0.0,
            [-100.0, 0.0, 12.0],
            [100.0, 0.0, 12.0],
        );
        assert_eq!(back.map(|h| h.1), Some(2));
        assert_eq!(across(30.0, 20.0), None);
        let turned = model.trace(
            "rifle",
            false,
            [0.0; 3],
            90.0,
            [4.0, -100.0, 20.0],
            [4.0, 100.0, 20.0],
        );
        assert_eq!(turned.map(|h| h.1), Some(1));
    }
}
