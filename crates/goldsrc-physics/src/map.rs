use goldsrc_bsp::Bsp;

use crate::{HULL_SIZES, Hull, HullNode, HullPlane, Vec3};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SubModel {
    /// Bounds spread by one unit on every side, as the engine loads them.
    pub mins: Vec3,
    pub maxs: Vec3,
    pub origin: Vec3,
    pub head_nodes: [i32; 4],
}

/// All clip hulls of a map: hull 0 is derived from the render nodes, hulls 1..=3 share the
/// clipnode lump. Each brush model (`*0` = world, `*N` = submodel) selects its head nodes.
#[derive(Debug, Clone)]
pub struct CollisionMap {
    planes: Vec<HullPlane>,
    point_nodes: Vec<HullNode>,
    clip_nodes: Vec<HullNode>,
    models: Vec<SubModel>,
}

fn last_index(len: usize) -> i32 {
    i32::try_from(len).unwrap_or(i32::MAX) - 1
}

impl CollisionMap {
    pub fn from_bsp(bsp: &Bsp) -> CollisionMap {
        let planes = bsp
            .planes()
            .iter()
            .map(|p| HullPlane {
                normal: p.normal,
                dist: p.dist,
                // Negative kinds compare as huge unsigned values in the engine (dot product path).
                kind: p.kind as u32,
            })
            .collect();
        let leaf_contents = |child: i16| -> i32 {
            let leaf = usize::try_from(-1 - i32::from(child)).unwrap_or(usize::MAX);
            bsp.leafs()
                .get(leaf)
                .map_or(crate::CONTENTS_SOLID, |l| l.contents)
        };
        let point_nodes = bsp
            .nodes()
            .iter()
            .map(|n| HullNode {
                plane: u32::try_from(n.plane).unwrap_or(u32::MAX),
                children: n.children.map(|c| {
                    if c >= 0 {
                        i32::from(c)
                    } else {
                        leaf_contents(c)
                    }
                }),
            })
            .collect();
        let clip_nodes = bsp
            .clipnodes()
            .iter()
            .map(|c| HullNode {
                plane: u32::try_from(c.plane).unwrap_or(u32::MAX),
                children: c.children.map(i32::from),
            })
            .collect();
        let models = bsp
            .models()
            .iter()
            .map(|m| SubModel {
                mins: m.mins.map(|v| v - 1.0),
                maxs: m.maxs.map(|v| v + 1.0),
                origin: m.origin,
                head_nodes: m.head_nodes,
            })
            .collect();
        CollisionMap {
            planes,
            point_nodes,
            clip_nodes,
            models,
        }
    }

    pub fn models(&self) -> &[SubModel] {
        &self.models
    }

    pub fn planes(&self) -> &[HullPlane] {
        &self.planes
    }

    /// Hull `hull` (`HULL_*`) of brush model `model` (0 = world).
    pub fn hull(&self, model: usize, hull: usize) -> Option<Hull<'_>> {
        let first = *self.models.get(model)?.head_nodes.get(hull)?;
        let nodes = if hull == 0 {
            &self.point_nodes
        } else {
            &self.clip_nodes
        };
        let (clip_mins, clip_maxs) = HULL_SIZES[hull];
        Some(Hull {
            nodes,
            planes: &self.planes,
            first,
            last: last_index(nodes.len()),
            clip_mins,
            clip_maxs,
        })
    }

    pub fn world_hull(&self, hull: usize) -> Option<Hull<'_>> {
        self.hull(0, hull)
    }
}
