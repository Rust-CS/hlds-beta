use crate::{BspError, Lump};

/// Sequential little-endian reader over one fixed-size record.
pub(crate) struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> [u8; N] {
        match self.0.split_first_chunk::<N>() {
            Some((head, rest)) => {
                self.0 = rest;
                *head
            }
            None => [0; N],
        }
    }
    pub(crate) fn u8(&mut self) -> u8 {
        u8::from_le_bytes(self.take())
    }
    pub(crate) fn u16(&mut self) -> u16 {
        u16::from_le_bytes(self.take())
    }
    pub(crate) fn i16(&mut self) -> i16 {
        i16::from_le_bytes(self.take())
    }
    pub(crate) fn i32(&mut self) -> i32 {
        i32::from_le_bytes(self.take())
    }
    pub(crate) fn f32(&mut self) -> f32 {
        f32::from_le_bytes(self.take())
    }
    fn arr<T, const N: usize>(&mut self, mut f: impl FnMut(&mut Self) -> T) -> [T; N] {
        std::array::from_fn(|_| f(self))
    }
}

pub(crate) fn records<T>(
    bytes: &[u8],
    lump: Lump,
    read: impl Fn(&mut Reader<'_>) -> T,
) -> Result<Vec<T>, BspError>
where
    T: RecordSize,
{
    let size = T::SIZE;
    if bytes.len() % size != 0 {
        return Err(BspError::LumpSize(lump));
    }
    Ok(bytes
        .chunks_exact(size)
        .map(|c| read(&mut Reader(c)))
        .collect())
}

pub(crate) trait RecordSize {
    const SIZE: usize;
}

impl RecordSize for u16 {
    const SIZE: usize = 2;
}
impl RecordSize for i32 {
    const SIZE: usize = 4;
}
impl RecordSize for [f32; 3] {
    const SIZE: usize = 12;
}

pub(crate) fn read_vec3(r: &mut Reader<'_>) -> [f32; 3] {
    r.arr(Reader::f32)
}

macro_rules! record_size {
    ($($t:ty = $n:expr),* $(,)?) => {
        $(impl RecordSize for $t { const SIZE: usize = $n; })*
    };
}

record_size!(
    Plane = 20,
    Node = 24,
    TexInfo = 40,
    Face = 20,
    ClipNode = 8,
    Leaf = 28,
    Edge = 4,
    Model = 64,
);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plane {
    pub normal: [f32; 3],
    pub dist: f32,
    /// 0..=2 axial on X/Y/Z, 3..=5 nearest to that axis.
    pub kind: i32,
}

impl Plane {
    pub(crate) fn read(r: &mut Reader<'_>) -> Self {
        Plane {
            normal: read_vec3(r),
            dist: r.f32(),
            kind: r.i32(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Node {
    pub plane: i32,
    /// Non-negative: node index; negative: leaf `-1 - child`.
    pub children: [i16; 2],
    pub mins: [i16; 3],
    pub maxs: [i16; 3],
    pub first_face: u16,
    pub num_faces: u16,
}

impl Node {
    pub(crate) fn read(r: &mut Reader<'_>) -> Self {
        Node {
            plane: r.i32(),
            children: r.arr(Reader::i16),
            mins: r.arr(Reader::i16),
            maxs: r.arr(Reader::i16),
            first_face: r.u16(),
            num_faces: r.u16(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClipNode {
    pub plane: i32,
    /// Non-negative: clipnode index; negative: contents (`CONTENTS_*`).
    pub children: [i16; 2],
}

impl ClipNode {
    pub(crate) fn read(r: &mut Reader<'_>) -> Self {
        ClipNode {
            plane: r.i32(),
            children: r.arr(Reader::i16),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Leaf {
    pub contents: i32,
    /// Byte offset into the visibility lump, or -1 for none.
    pub vis_offset: i32,
    pub mins: [i16; 3],
    pub maxs: [i16; 3],
    pub first_mark_surface: u16,
    pub num_mark_surfaces: u16,
    pub ambient_level: [u8; 4],
}

impl Leaf {
    pub(crate) fn read(r: &mut Reader<'_>) -> Self {
        Leaf {
            contents: r.i32(),
            vis_offset: r.i32(),
            mins: r.arr(Reader::i16),
            maxs: r.arr(Reader::i16),
            first_mark_surface: r.u16(),
            num_mark_surfaces: r.u16(),
            ambient_level: r.arr(Reader::u8),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Model {
    pub mins: [f32; 3],
    pub maxs: [f32; 3],
    pub origin: [f32; 3],
    /// Hull 0 indexes nodes, hulls 1..=3 index clipnodes; negative values follow the same
    /// leaf/contents convention as node children (compilers emit -1 for non-solid brush models).
    pub head_nodes: [i32; 4],
    pub vis_leafs: i32,
    pub first_face: i32,
    pub num_faces: i32,
}

impl Model {
    pub(crate) fn read(r: &mut Reader<'_>) -> Self {
        Model {
            mins: read_vec3(r),
            maxs: read_vec3(r),
            origin: read_vec3(r),
            head_nodes: r.arr(Reader::i32),
            vis_leafs: r.i32(),
            first_face: r.i32(),
            num_faces: r.i32(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TexInfo {
    /// S and T axes: `[x, y, z, offset]`.
    pub vecs: [[f32; 4]; 2],
    pub miptex: i32,
    pub flags: i32,
}

impl TexInfo {
    pub(crate) fn read(r: &mut Reader<'_>) -> Self {
        TexInfo {
            vecs: r.arr(|r| r.arr(Reader::f32)),
            miptex: r.i32(),
            flags: r.i32(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Face {
    pub plane: u16,
    pub side: i16,
    pub first_edge: i32,
    pub num_edges: i16,
    pub texinfo: i16,
    pub styles: [u8; 4],
    pub light_offset: i32,
}

impl Face {
    pub(crate) fn read(r: &mut Reader<'_>) -> Self {
        Face {
            plane: r.u16(),
            side: r.i16(),
            first_edge: r.i32(),
            num_edges: r.i16(),
            texinfo: r.i16(),
            styles: r.arr(Reader::u8),
            light_offset: r.i32(),
        }
    }
}

/// Vertex indices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Edge(pub [u16; 2]);

impl Edge {
    pub(crate) fn read(r: &mut Reader<'_>) -> Self {
        Edge(r.arr(Reader::u16))
    }
}
