//! Parser for Half-Life BSP version 30 maps.

pub mod crc;
mod entities;
mod lumps;

use std::fmt;
use std::path::Path;

pub use entities::{Entity, parse_entities};
pub use lumps::{ClipNode, Edge, Face, Leaf, Model, Node, Plane, TexInfo};

pub const BSP_VERSION: i32 = 30;
pub const LUMP_COUNT: usize = 15;
const HEADER_LEN: usize = 4 + LUMP_COUNT * 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Lump {
    Entities = 0,
    Planes = 1,
    Textures = 2,
    Vertices = 3,
    Visibility = 4,
    Nodes = 5,
    TexInfo = 6,
    Faces = 7,
    Lighting = 8,
    ClipNodes = 9,
    Leafs = 10,
    MarkSurfaces = 11,
    Edges = 12,
    SurfEdges = 13,
    Models = 14,
}

impl Lump {
    pub const ALL: [Lump; LUMP_COUNT] = [
        Lump::Entities,
        Lump::Planes,
        Lump::Textures,
        Lump::Vertices,
        Lump::Visibility,
        Lump::Nodes,
        Lump::TexInfo,
        Lump::Faces,
        Lump::Lighting,
        Lump::ClipNodes,
        Lump::Leafs,
        Lump::MarkSurfaces,
        Lump::Edges,
        Lump::SurfEdges,
        Lump::Models,
    ];
}

#[derive(Debug)]
pub enum BspError {
    Io(std::io::Error),
    Truncated,
    Version(i32),
    LumpBounds(Lump),
    LumpSize(Lump),
    BadIndex { lump: Lump, element: usize },
    Entities { offset: usize, reason: &'static str },
}

impl fmt::Display for BspError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BspError::Io(e) => write!(f, "i/o error: {e}"),
            BspError::Truncated => f.write_str("file shorter than BSP header"),
            BspError::Version(v) => {
                write!(f, "unsupported BSP version {v} (expected {BSP_VERSION})")
            }
            BspError::LumpBounds(l) => write!(f, "{l:?} lump lies outside the file"),
            BspError::LumpSize(l) => write!(f, "{l:?} lump size is not a multiple of its record"),
            BspError::BadIndex { lump, element } => {
                write!(f, "{lump:?} record {element} references out-of-range data")
            }
            BspError::Entities { offset, reason } => {
                write!(f, "entity lump at byte {offset}: {reason}")
            }
        }
    }
}

impl std::error::Error for BspError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            BspError::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for BspError {
    fn from(e: std::io::Error) -> Self {
        BspError::Io(e)
    }
}

/// Byte ranges of all lumps, validated against the file length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    ranges: [(usize, usize); LUMP_COUNT],
}

impl Header {
    pub fn parse(data: &[u8]) -> Result<Header, BspError> {
        let head = data.get(..HEADER_LEN).ok_or(BspError::Truncated)?;
        let word = |i: usize| -> i32 {
            head.get(i * 4..i * 4 + 4)
                .and_then(|b| b.try_into().ok())
                .map_or(0, i32::from_le_bytes)
        };
        let version = word(0);
        if version != BSP_VERSION {
            return Err(BspError::Version(version));
        }
        let mut ranges = [(0, 0); LUMP_COUNT];
        for (lump, range) in Lump::ALL.into_iter().zip(ranges.iter_mut()) {
            let idx = lump as usize;
            let ofs = usize::try_from(word(1 + idx * 2)).map_err(|_| BspError::LumpBounds(lump))?;
            let len = usize::try_from(word(2 + idx * 2)).map_err(|_| BspError::LumpBounds(lump))?;
            let end = ofs.checked_add(len).ok_or(BspError::LumpBounds(lump))?;
            if end > data.len() {
                return Err(BspError::LumpBounds(lump));
            }
            *range = (ofs, end);
        }
        Ok(Header { ranges })
    }

    pub fn range(&self, lump: Lump) -> std::ops::Range<usize> {
        let (start, end) = self.ranges.get(lump as usize).copied().unwrap_or((0, 0));
        start..end
    }
}

/// CRC the engine sends in `svc_serverinfo` and logs as "Started map ... (CRC ...)".
///
/// Every lump except `skip` is hashed in lump-index order (not file order); the header is not
/// hashed. The engine never applies the final inversion, so this is the raw register.
/// Half-Life skips [`Lump::Entities`] so that entity edits keep the CRC; Blue Shift skips
/// [`Lump::Planes`] instead.
pub fn map_crc_skipping(data: &[u8], skip: Lump) -> Result<u32, BspError> {
    let header = Header::parse(data)?;
    let mut crc = crc::Crc32::new();
    for lump in Lump::ALL {
        if lump != skip {
            crc.update(data.get(header.range(lump)).unwrap_or_default());
        }
    }
    Ok(crc.state())
}

pub fn map_crc(data: &[u8]) -> Result<u32, BspError> {
    map_crc_skipping(data, Lump::Entities)
}

#[derive(Debug, Clone)]
pub struct Bsp {
    data: Vec<u8>,
    header: Header,
    entities: Vec<Entity>,
    planes: Vec<Plane>,
    vertices: Vec<[f32; 3]>,
    nodes: Vec<Node>,
    texinfo: Vec<TexInfo>,
    faces: Vec<Face>,
    clipnodes: Vec<ClipNode>,
    leafs: Vec<Leaf>,
    marksurfaces: Vec<u16>,
    edges: Vec<Edge>,
    surfedges: Vec<i32>,
    models: Vec<Model>,
}

impl Bsp {
    pub fn parse(data: Vec<u8>) -> Result<Bsp, BspError> {
        let header = Header::parse(&data)?;
        let lump = |l: Lump| data.get(header.range(l)).unwrap_or_default();
        let bsp = Bsp {
            entities: parse_entities(lump(Lump::Entities))?,
            planes: lumps::records(lump(Lump::Planes), Lump::Planes, Plane::read)?,
            vertices: lumps::records(lump(Lump::Vertices), Lump::Vertices, lumps::read_vec3)?,
            nodes: lumps::records(lump(Lump::Nodes), Lump::Nodes, Node::read)?,
            texinfo: lumps::records(lump(Lump::TexInfo), Lump::TexInfo, TexInfo::read)?,
            faces: lumps::records(lump(Lump::Faces), Lump::Faces, Face::read)?,
            clipnodes: lumps::records(lump(Lump::ClipNodes), Lump::ClipNodes, ClipNode::read)?,
            leafs: lumps::records(lump(Lump::Leafs), Lump::Leafs, Leaf::read)?,
            marksurfaces: lumps::records(lump(Lump::MarkSurfaces), Lump::MarkSurfaces, |r| {
                r.u16()
            })?,
            edges: lumps::records(lump(Lump::Edges), Lump::Edges, Edge::read)?,
            surfedges: lumps::records(lump(Lump::SurfEdges), Lump::SurfEdges, |r| r.i32())?,
            models: lumps::records(lump(Lump::Models), Lump::Models, Model::read)?,
            header,
            data,
        };
        bsp.validate()?;
        Ok(bsp)
    }

    pub fn from_bytes(data: &[u8]) -> Result<Bsp, BspError> {
        Self::parse(data.to_vec())
    }

    pub fn from_file(path: impl AsRef<Path>) -> Result<Bsp, BspError> {
        Self::parse(std::fs::read(path)?)
    }

    pub fn bytes(&self) -> &[u8] {
        &self.data
    }

    pub fn header(&self) -> &Header {
        &self.header
    }

    pub fn lump(&self, lump: Lump) -> &[u8] {
        self.data.get(self.header.range(lump)).unwrap_or_default()
    }

    pub fn map_crc(&self) -> u32 {
        map_crc(&self.data).unwrap_or_default()
    }

    pub fn entities(&self) -> &[Entity] {
        &self.entities
    }

    /// The first entity, which the engine requires to be `worldspawn`.
    pub fn worldspawn(&self) -> Option<&Entity> {
        self.entities
            .first()
            .filter(|e| e.classname() == Some("worldspawn"))
    }

    pub fn planes(&self) -> &[Plane] {
        &self.planes
    }
    pub fn vertices(&self) -> &[[f32; 3]] {
        &self.vertices
    }
    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }
    pub fn texinfo(&self) -> &[TexInfo] {
        &self.texinfo
    }
    pub fn faces(&self) -> &[Face] {
        &self.faces
    }
    pub fn clipnodes(&self) -> &[ClipNode] {
        &self.clipnodes
    }
    pub fn leafs(&self) -> &[Leaf] {
        &self.leafs
    }
    pub fn marksurfaces(&self) -> &[u16] {
        &self.marksurfaces
    }
    pub fn edges(&self) -> &[Edge] {
        &self.edges
    }
    pub fn surfedges(&self) -> &[i32] {
        &self.surfedges
    }
    pub fn models(&self) -> &[Model] {
        &self.models
    }
    pub fn textures(&self) -> &[u8] {
        self.lump(Lump::Textures)
    }
    pub fn lighting(&self) -> &[u8] {
        self.lump(Lump::Lighting)
    }
    pub fn visibility(&self) -> &[u8] {
        self.lump(Lump::Visibility)
    }

    // Cross-references are checked once here so tree walks later can index without panicking.
    fn validate(&self) -> Result<(), BspError> {
        fn check(ok: bool, lump: Lump, element: usize) -> Result<(), BspError> {
            if ok {
                Ok(())
            } else {
                Err(BspError::BadIndex { lump, element })
            }
        }
        let within = |first: usize, count: usize, len: usize| {
            first.checked_add(count).is_some_and(|end| end <= len)
        };
        let idx = |i: i32, len: usize| usize::try_from(i).is_ok_and(|i| i < len);

        for (i, n) in self.nodes.iter().enumerate() {
            let children_ok = n.children.iter().all(|&c| {
                if c >= 0 {
                    idx(c.into(), self.nodes.len())
                } else {
                    idx(-1 - i32::from(c), self.leafs.len())
                }
            });
            let faces_ok = within(n.first_face.into(), n.num_faces.into(), self.faces.len());
            check(
                idx(n.plane, self.planes.len()) && children_ok && faces_ok,
                Lump::Nodes,
                i,
            )?;
        }
        for (i, c) in self.clipnodes.iter().enumerate() {
            // Negative children are leaf contents, not indices.
            let children_ok = c
                .children
                .iter()
                .all(|&ch| ch < 0 || idx(ch.into(), self.clipnodes.len()));
            check(
                idx(c.plane, self.planes.len()) && children_ok,
                Lump::ClipNodes,
                i,
            )?;
        }
        for (i, l) in self.leafs.iter().enumerate() {
            let marks_ok = within(
                l.first_mark_surface.into(),
                l.num_mark_surfaces.into(),
                self.marksurfaces.len(),
            );
            let vis_ok = l.vis_offset < 0 || idx(l.vis_offset, self.visibility().len());
            check(marks_ok && vis_ok, Lump::Leafs, i)?;
        }
        for (i, &m) in self.marksurfaces.iter().enumerate() {
            check(usize::from(m) < self.faces.len(), Lump::MarkSurfaces, i)?;
        }
        for (i, f) in self.faces.iter().enumerate() {
            let edges_ok = usize::try_from(f.first_edge).is_ok_and(|first| {
                usize::try_from(f.num_edges).is_ok_and(|n| within(first, n, self.surfedges.len()))
            });
            check(
                edges_ok
                    && usize::from(f.plane) < self.planes.len()
                    && idx(f.texinfo.into(), self.texinfo.len()),
                Lump::Faces,
                i,
            )?;
        }
        for (i, &se) in self.surfedges.iter().enumerate() {
            let ok = usize::try_from(se.unsigned_abs()).is_ok_and(|e| e < self.edges.len());
            check(ok, Lump::SurfEdges, i)?;
        }
        for (i, e) in self.edges.iter().enumerate() {
            let ok = e.0.iter().all(|&v| usize::from(v) < self.vertices.len());
            check(ok, Lump::Edges, i)?;
        }
        for (i, m) in self.models.iter().enumerate() {
            let [hull0, clip @ ..] = m.head_nodes;
            let faces_ok = usize::try_from(m.first_face).is_ok_and(|first| {
                usize::try_from(m.num_faces).is_ok_and(|n| within(first, n, self.faces.len()))
            });
            let hull0_ok = if hull0 >= 0 {
                idx(hull0, self.nodes.len())
            } else {
                idx(-1 - hull0, self.leafs.len())
            };
            let hulls_ok = hull0_ok && clip.iter().all(|&h| h < 0 || idx(h, self.clipnodes.len()));
            check(faces_ok && hulls_ok, Lump::Models, i)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
