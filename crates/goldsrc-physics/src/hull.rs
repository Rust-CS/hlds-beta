use crate::{CONTENTS_EMPTY, CONTENTS_SOLID, DIST_EPSILON, Trace, Vec3, dot};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HullPlane {
    pub normal: Vec3,
    pub dist: f32,
    /// 0..=2: axial on X/Y/Z, distances are taken from that coordinate alone.
    pub kind: u32,
}

impl HullPlane {
    /// Signed distance, computed the way the engine does for this plane kind.
    pub fn distance(&self, p: Vec3) -> f32 {
        match self.kind {
            k @ 0..=2 => p[k as usize] - self.dist,
            _ => dot(p, self.normal) - self.dist,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HullNode {
    pub plane: u32,
    /// Non-negative: node index; negative: leaf contents (`CONTENTS_*`).
    pub children: [i32; 2],
}

/// A borrowed clip hull: a node tree, its planes, and the range the engine considers valid.
#[derive(Debug, Clone, Copy)]
pub struct Hull<'a> {
    pub nodes: &'a [HullNode],
    pub planes: &'a [HullPlane],
    /// Head node; negative values are contents, as with node children.
    pub first: i32,
    /// The engine's `lastclipnode`. Player-move code treats a hull with `first >= last` as
    /// entirely empty, which this keeps faithfully.
    pub last: i32,
    pub clip_mins: Vec3,
    pub clip_maxs: Vec3,
}

impl<'a> Hull<'a> {
    // Out-of-range indices are a fatal error in the engine; treating them as solid keeps
    // malformed data from panicking.
    fn node(&self, num: i32) -> Option<(&'a HullNode, &'a HullPlane)> {
        let node = self.nodes.get(usize::try_from(num).ok()?)?;
        let plane = self.planes.get(usize::try_from(node.plane).ok()?)?;
        Some((node, plane))
    }

    /// `PM_HullPointContents` starting from the head node.
    pub fn point_contents(&self, p: Vec3) -> i32 {
        self.point_contents_from(self.first, p)
    }

    pub fn point_contents_from(&self, mut num: i32, p: Vec3) -> i32 {
        if self.first >= self.last {
            return CONTENTS_EMPTY;
        }
        while num >= 0 {
            let Some((node, plane)) = self.node(num) else {
                return CONTENTS_SOLID;
            };
            num = if plane.distance(p) >= 0.0 {
                node.children[0]
            } else {
                node.children[1]
            };
        }
        num
    }

    /// Raw recursive hull check from `start` to `end` in hull-local coordinates, seeded as
    /// [`Trace::seed`]. `endpos` is hull-local and no `allsolid`/`startsolid` post-processing
    /// is applied; see [`crate::player_trace`] for that.
    pub fn trace(&self, start: Vec3, end: Vec3) -> Trace {
        let mut trace = Trace::seed(end);
        self.check(self.first, 0.0, 1.0, start, end, &mut trace);
        trace
    }

    /// `PM_RecursiveHullCheck`. Returns `false` once an impact has been recorded.
    pub fn check(
        &self,
        num: i32,
        p1f: f32,
        p2f: f32,
        p1: Vec3,
        p2: Vec3,
        trace: &mut Trace,
    ) -> bool {
        if num < 0 {
            if num == CONTENTS_SOLID {
                trace.startsolid = true;
            } else {
                trace.allsolid = false;
                if num == CONTENTS_EMPTY {
                    trace.inopen = true;
                } else {
                    trace.inwater = true;
                }
            }
            return true;
        }
        if self.first >= self.last {
            trace.allsolid = false;
            trace.inopen = true;
            return true;
        }
        let Some((node, plane)) = self.node(num) else {
            trace.startsolid = true;
            return true;
        };

        let t1 = plane.distance(p1);
        let t2 = plane.distance(p2);
        // Comparisons are arranged as in the engine so NaN distances take the same branches.
        let side: usize = if t1 >= 0.0 { 0 } else { 1 };
        let nudged = if side == 0 {
            if t2 >= 0.0 {
                return self.check(node.children[0], p1f, p2f, p1, p2, trace);
            }
            t1 - DIST_EPSILON
        } else {
            if t2 < 0.0 {
                return self.check(node.children[1], p1f, p2f, p1, p2, trace);
            }
            t1 + DIST_EPSILON
        };
        let mut midf = nudged / (t1 - t2);
        // Written so that NaN clamps to 0, as the engine's comparison chain does.
        midf = if midf >= 0.0 { midf.min(1.0) } else { 0.0 };

        let pdif = p2f - p1f;
        let lerp = |midf: f32| -> (f32, Vec3) {
            let frac = pdif * midf + p1f;
            let mid = [
                (p2[0] - p1[0]) * midf + p1[0],
                (p2[1] - p1[1]) * midf + p1[1],
                (p2[2] - p1[2]) * midf + p1[2],
            ];
            (frac, mid)
        };
        let (mut frac, mut mid) = lerp(midf);

        if !self.check(node.children[side], p1f, frac, p1, mid, trace) {
            return false;
        }
        if self.point_contents_from(node.children[side ^ 1], mid) != CONTENTS_SOLID {
            return self.check(node.children[side ^ 1], frac, p2f, mid, p2, trace);
        }
        if trace.allsolid {
            return false;
        }

        trace.plane.normal = plane.normal;
        trace.plane.dist = plane.dist;
        if side == 1 {
            // `0 - n` rather than `-n`: keeps +0.0 components where the engine has them.
            trace.plane.normal = plane.normal.map(|n| 0.0 - n);
            trace.plane.dist = -plane.dist;
        }

        // Rounding can leave the nudged point in solid; back up in 5% steps of this segment.
        while self.point_contents(mid) == CONTENTS_SOLID {
            // The engine subtracts the double literal 0.05 and rounds back to float.
            midf = (f64::from(midf) - 0.05) as f32;
            if midf < 0.0 {
                break;
            }
            (frac, mid) = lerp(midf);
        }
        trace.fraction = frac;
        trace.endpos = mid;
        false
    }
}

const BOX_NODES: [HullNode; 6] = {
    let mut nodes = [HullNode {
        plane: 0,
        children: [0; 2],
    }; 6];
    let mut i = 0;
    while i < 6 {
        let side = i & 1;
        nodes[i].plane = i as u32;
        nodes[i].children[side] = CONTENTS_EMPTY;
        nodes[i].children[side ^ 1] = if i == 5 { CONTENTS_SOLID } else { i as i32 + 1 };
        i += 1;
    }
    nodes
};

/// Six-plane clip hull for an axis-aligned box, built like the engine's shared box hull.
#[derive(Debug, Clone, Copy)]
pub struct BoxHull {
    planes: [HullPlane; 6],
}

impl BoxHull {
    pub fn new(mins: Vec3, maxs: Vec3) -> BoxHull {
        let planes = std::array::from_fn(|i| {
            let axis = i >> 1;
            let mut normal = [0.0; 3];
            normal[axis] = 1.0;
            HullPlane {
                normal,
                dist: if i & 1 == 0 { maxs[axis] } else { mins[axis] },
                kind: axis as u32,
            }
        });
        BoxHull { planes }
    }

    pub fn hull(&self) -> Hull<'_> {
        Hull {
            nodes: &BOX_NODES,
            planes: &self.planes,
            first: 0,
            last: 5,
            clip_mins: [0.0; 3],
            clip_maxs: [0.0; 3],
        }
    }
}
