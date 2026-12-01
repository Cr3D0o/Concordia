//! The first two decoders for carved RPF9 streams: the `0x4042` mesh blob inside a graphics
//! page, and `RBF0` binary XML.
//!
//! Mesh blob layout from measured GTA VI notes (`docs/research.md`): `u32 0x4042`, a stream table
//! of `u32` slots at `+4k` (`offset_in_2_byte_units << 8 | format`), `f32x3` position base at
//! `+0x60`, the flat-axis hint at `+0x6C`, `f32x3` position step at `+0x70`, and vertices from
//! `+0x80`. Positions are quantised into 24/24/16 bits per vertex. RBF0 is a record stream with
//! inline descriptor names; the optional `FB FF 01 00` prologue selects 8-byte integers and floats
//! instead of 4-byte ones. Both readers are bounded and fail closed on malformed input.

use std::fmt;

// ---------------------------------------------------------------------------------------------
// Mesh blob

#[derive(Debug, Clone, PartialEq)]
pub struct MeshStream {
    pub slot: usize,
    pub format: u32,
    /// Byte offset in the inflated stream.
    pub offset: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Mesh {
    pub streams: Vec<MeshStream>,
    pub vertex_count: u64,
    /// `0x60..0x6C`.
    pub base: [f32; 3],
    /// The model axis held in the flat 16-bit slot: 2 = z, 1 = y, 0 = x.
    pub axis: u32,
    /// `0x70..0x7C`.
    pub step: [f32; 3],
    /// Decoded model-space positions, in vertex order.
    pub positions: Vec<[f32; 3]>,
    pub bounds: ([f32; 3], [f32; 3]),
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    let end = at.checked_add(4)?;
    Some(u32::from_le_bytes(bytes.get(at..end)?.try_into().ok()?))
}

fn f32_at(bytes: &[u8], at: usize) -> Option<f32> {
    u32_at(bytes, at).map(f32::from_bits)
}

/// Decodes a mesh blob from an inflated stream. `None` when the bytes are not a valid mesh.
pub fn mesh(bytes: &[u8]) -> Option<Mesh> {
    mesh_at(bytes, 0).map(|(mesh, _)| mesh)
}

/// One mesh blob with the triangles that index it.
#[derive(Debug, Clone, PartialEq)]
pub struct PageMesh {
    pub mesh: Mesh,
    pub meshlets: usize,
    /// Vertex indices into `mesh.positions`.
    pub triangles: Vec<[u32; 3]>,
}

pub(crate) fn align16(value: usize) -> usize {
    (value + 15) & !15
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    let end = at.checked_add(2)?;
    Some(u16::from_le_bytes(bytes.get(at..end)?.try_into().ok()?))
}

/// Bytes per vertex for the formats this reader knows; `None` for a format with no fixed size.
fn format_size(format: u32) -> Option<u64> {
    Some(match format {
        0x42 | 0x4A => 8,
        0x63 => 12,
        0x21 | 0x25 | 0x26 | 0x27 | 0x28 => 4,
        _ => return None,
    })
}

/// Reads the blob at `base` and returns it with the byte just past its vertex streams.
fn mesh_at(bytes: &[u8], base: usize) -> Option<(Mesh, usize)> {
    if base.checked_add(0x80)? > bytes.len() || u32_at(bytes, base)? != 0x4042 {
        return None;
    }
    let mut streams = Vec::new();
    for slot in 0..23 {
        let Some(word) = u32_at(bytes, base + slot * 4) else {
            break;
        };
        if word == 0 {
            continue;
        }
        streams.push(MeshStream {
            slot,
            format: word & 0xFF,
            offset: (word >> 8) * 2,
        });
    }
    let position = streams.first()?;
    if position.offset != 0x80 || position.format != 0x42 {
        return None;
    }
    let next = streams
        .iter()
        .map(|stream| stream.offset)
        .filter(|offset| *offset > 0x80)
        .min()?;
    let vertex_count = ((next - 0x80) / 8) as usize;
    if vertex_count == 0 || vertex_count > 50_000_000 {
        return None;
    }
    let base_position = [
        f32_at(bytes, base + 0x60)?,
        f32_at(bytes, base + 0x64)?,
        f32_at(bytes, base + 0x68)?,
    ];
    let axis = u32_at(bytes, base + 0x6C)?;
    let step = [
        f32_at(bytes, base + 0x70)?,
        f32_at(bytes, base + 0x74)?,
        f32_at(bytes, base + 0x78)?,
    ];
    if !step.iter().all(|value| value.is_finite() && *value != 0.0) {
        return None;
    }
    let mut vertex_end = base + 0x80 + vertex_count * 8;
    for stream in &streams {
        let size = format_size(stream.format)?;
        let end = base
            .checked_add(stream.offset as usize)?
            .checked_add(vertex_count * size as usize)?;
        vertex_end = vertex_end.max(end);
    }
    if vertex_end > bytes.len() {
        return None;
    }
    let mut positions = Vec::with_capacity(vertex_count);
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for index in 0..vertex_count {
        let at = base + 0x80 + index * 8;
        let q = u64::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?);
        let x = ((((q >> 16) & 0xFFFF) << 8) | (q & 0xFF)) as f32 * step[0] + base_position[0];
        let y =
            ((((q >> 32) & 0xFFFF) << 8) | ((q >> 8) & 0xFF)) as f32 * step[1] + base_position[1];
        let z = ((q >> 48) as f32) * step[2] + base_position[2];
        let position = match axis {
            1 => [y, z, x],
            0 => [z, y, x],
            _ => [x, y, z],
        };
        if !position.iter().all(|value| value.is_finite()) {
            return None;
        }
        for axis in 0..3 {
            min[axis] = min[axis].min(position[axis]);
            max[axis] = max[axis].max(position[axis]);
        }
        positions.push(position);
    }
    let mesh = Mesh {
        streams,
        vertex_count: vertex_count as u64,
        base: base_position,
        axis,
        step,
        positions,
        bounds: (min, max),
    };
    Some((mesh, vertex_end))
}

/// Decodes every mesh blob on a graphics page and attaches its meshlet index buffer. The page is
/// a sequence of `0x4042` vertex blobs followed by one 16-byte-aligned index buffer per blob.
pub fn graphics_page(bytes: &[u8]) -> Vec<PageMesh> {
    let mut blobs: Vec<(Mesh, usize)> = Vec::new();
    let mut at = 0;
    while at + 0x80 <= bytes.len() {
        if u32_at(bytes, at) == Some(0x4042) {
            if let Some((mesh, end)) = mesh_at(bytes, at) {
                blobs.push((mesh, end));
                at = align16(end).max(at + 16);
                continue;
            }
        }
        // The vertex blobs are contiguous and 16-byte aligned; the first thing that is not a
        // blob is the index buffer, whose bytes may contain a chance `0x4042` further on.
        if blobs.is_empty() {
            at += 4;
        } else {
            break;
        }
    }
    let Some((_, last_end)) = blobs.last() else {
        return Vec::new();
    };
    let mut cursor = align16(*last_end);
    let mut meshes = Vec::new();
    for (mesh, _) in blobs {
        let Some((meshlets, triangles, end)) = meshlets_at(bytes, cursor, mesh.vertex_count) else {
            continue;
        };
        cursor = align16(end);
        meshes.push(PageMesh {
            mesh,
            meshlets,
            triangles,
        });
    }
    meshes
}

/// Decodes one meshlet index buffer at `at` using the measured layout: `u16 meshlets`,
/// `u16 0x8000`, `u32 triangles`, `u32 remap`, 16-byte meshlet records, triangle words, and the
/// u16 meshlet-local to vertex table. Returns the meshlet count, triangles and the end offset.
fn meshlets_at(
    bytes: &[u8],
    at: usize,
    vertex_count: u64,
) -> Option<(usize, Vec<[u32; 3]>, usize)> {
    let meshlets = u16_at(bytes, at)? as usize;
    let flag = u16_at(bytes, at + 2)?;
    let triangle_count = u32_at(bytes, at + 4)? as usize;
    let remap_count = u32_at(bytes, at + 8)? as usize;
    if flag != 0x8000
        || meshlets == 0
        || meshlets > 4096
        || triangle_count == 0
        || triangle_count > 4_000_000
        || remap_count == 0
        || remap_count > 4_000_000
    {
        return None;
    }
    let descriptors = at + 12;
    let triangles_at = descriptors.checked_add(16 * meshlets)?;
    let remap_at = triangles_at.checked_add(4 * triangle_count)?;
    let end = remap_at.checked_add(2 * remap_count)?;
    if end > bytes.len() {
        return None;
    }
    let mut records = Vec::with_capacity(meshlets);
    let mut remap_base = 0u64;
    let mut previous_remap = 0u16;
    let mut previous_triangle = 0u16;
    for index in 0..meshlets {
        let record = descriptors + index * 16;
        let remap_start = u16_at(bytes, record + 4)?;
        let triangle_start = u16_at(bytes, record + 6)?;
        if index > 0 {
            if triangle_start < previous_triangle {
                return None;
            }
            if remap_start < previous_remap {
                remap_base += 65_536;
            }
        }
        if triangle_start as usize >= triangle_count {
            return None;
        }
        records.push((remap_base + remap_start as u64, triangle_start as usize));
        previous_remap = remap_start;
        previous_triangle = triangle_start;
    }
    let mut remapped = Vec::with_capacity(remap_count);
    for index in 0..remap_count {
        let vertex = u16_at(bytes, remap_at + index * 2)?;
        if vertex as u64 >= vertex_count {
            return None;
        }
        remapped.push(vertex as u32);
    }
    let mut triangles = Vec::with_capacity(triangle_count);
    for index in 0..triangle_count {
        let word = u32_at(bytes, triangles_at + index * 4)?;
        let meshlet = (word >> 21) as usize;
        if meshlet >= meshlets {
            return None;
        }
        let start = records[meshlet].0;
        let mut triangle = [0u32; 3];
        for (corner, vertex) in triangle.iter_mut().enumerate() {
            let local = ((word >> (7 * corner)) & 0x7F) as u64;
            let entry = start + local;
            if entry >= remap_count as u64 {
                return None;
            }
            *vertex = remapped[entry as usize];
        }
        if triangle[0] == triangle[1] || triangle[1] == triangle[2] || triangle[0] == triangle[2] {
            continue;
        }
        triangles.push(triangle);
    }
    if triangles.is_empty() {
        return None;
    }
    Some((meshlets, triangles, end))
}

// ---------------------------------------------------------------------------------------------
// RBF0 binary XML

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Int(i64),
    Float(f64),
    Bool(bool),
    Text(String),
    Vector([f64; 3]),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Attribute {
    pub name: String,
    pub value: Value,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Node {
    pub name: String,
    pub attributes: Vec<Attribute>,
    pub children: Vec<Node>,
    /// Values that follow the attribute prefix, in stream order.
    pub values: Vec<Attribute>,
    pub text: Option<String>,
    pub declared_attributes: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RbfError {
    NotRbf0,
    Truncated,
    NoRoot,
    MultipleRoots,
    UnknownDescriptor(u8),
    UnknownType(u8),
    BadElementHeader,
    TooDeep,
    TooLarge,
}

impl fmt::Display for RbfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RbfError::NotRbf0 => f.write_str("not an RBF0 stream"),
            RbfError::Truncated => f.write_str("record stream ends before the root closes"),
            RbfError::NoRoot => f.write_str("record stream has no root element"),
            RbfError::MultipleRoots => f.write_str("more than one root element"),
            RbfError::UnknownDescriptor(index) => {
                write!(f, "descriptor index {index} is past the table")
            }
            RbfError::UnknownType(record) => write!(f, "unknown record type 0x{record:02X}"),
            RbfError::BadElementHeader => f.write_str("element header words are not zero"),
            RbfError::TooDeep => f.write_str("elements nest deeper than 256"),
            RbfError::TooLarge => f.write_str("record stream is larger than the decode limit"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Rbf0 {
    /// `FB FF 01 00` prologue: 8-byte integers and floats instead of 4-byte ones.
    pub wide: bool,
    pub root: Node,
    pub descriptors: usize,
    pub elements: usize,
    pub attributes: usize,
    pub values: usize,
    pub texts: usize,
}

/// Decodes one RBF0 resource. A resource that spans several zlib streams must be joined first.
pub fn rbf0(bytes: &[u8]) -> Result<Rbf0, RbfError> {
    if !bytes.starts_with(b"RBF0") {
        return Err(RbfError::NotRbf0);
    }
    let prologue = [0xFB, 0xFF, 0x01, 0x00];
    let (wide, mut at) = if bytes.get(4..8) == Some(&prologue[..]) {
        (true, 8)
    } else {
        (false, 4)
    };
    let mut names: Vec<String> = Vec::new();
    let mut stack: Vec<Node> = Vec::new();
    let mut root: Option<Node> = None;
    let mut counts = (0usize, 0usize, 0usize, 0usize); // elements, attributes, values, texts

    while at < bytes.len() {
        let index = take_u8(bytes, &mut at)?;
        let kind = take_u8(bytes, &mut at)?;
        if index == 0xFF && kind == 0xFF {
            let Some(node) = stack.pop() else {
                return Err(RbfError::NoRoot);
            };
            match stack.last_mut() {
                Some(parent) => parent.children.push(node),
                None if root.is_some() => return Err(RbfError::MultipleRoots),
                None => root = Some(node),
            }
            continue;
        }
        if root.is_some() {
            return Err(RbfError::MultipleRoots);
        }
        if index == 0xFD && kind == 0xFF {
            let length = take_u32(bytes, &mut at)? as usize;
            let payload = take(bytes, &mut at, length)?;
            let text = payload.strip_suffix(&[0]).unwrap_or(payload);
            let text = String::from_utf8_lossy(text).into_owned();
            let Some(node) = stack.last_mut() else {
                return Err(RbfError::NoRoot);
            };
            match &mut node.text {
                Some(existing) => {
                    existing.push_str(&text);
                }
                None => node.text = Some(text),
            }
            counts.3 += 1;
            continue;
        }
        if index as usize > names.len() {
            return Err(RbfError::UnknownDescriptor(index));
        }
        if index as usize == names.len() {
            let length = take_u16(bytes, &mut at)? as usize;
            names.push(String::from_utf8_lossy(take(bytes, &mut at, length)?).into_owned());
        }
        let name = names[index as usize].clone();

        if kind == 0x00 {
            let word0 = take_u16(bytes, &mut at)?;
            let word1 = take_u16(bytes, &mut at)?;
            let declared = take_u16(bytes, &mut at)?;
            if word0 != 0 || word1 != 0 {
                return Err(RbfError::BadElementHeader);
            }
            if stack.len() >= 256 {
                return Err(RbfError::TooDeep);
            }
            if counts.0 >= 2_000_000 {
                return Err(RbfError::TooLarge);
            }
            counts.0 += 1;
            stack.push(Node {
                name,
                declared_attributes: declared,
                ..Node::default()
            });
            continue;
        }

        let value = match kind {
            0x10 => {
                let raw = if wide {
                    take_u64(bytes, &mut at)?
                } else {
                    u64::from(take_u32(bytes, &mut at)?)
                };
                Value::Int(raw as i64)
            }
            0x20 => Value::Bool(true),
            0x30 => Value::Bool(false),
            0x40 => {
                let raw = if wide {
                    take_u64(bytes, &mut at)?
                } else {
                    u64::from(take_u32(bytes, &mut at)?)
                };
                let value = if wide {
                    f64::from_bits(raw)
                } else {
                    f32::from_bits(raw as u32) as f64
                };
                Value::Float(value)
            }
            0x50 => {
                let mut vector = [0.0f64; 3];
                for component in &mut vector {
                    let raw = if wide {
                        take_u64(bytes, &mut at)?
                    } else {
                        u64::from(take_u32(bytes, &mut at)?)
                    };
                    *component = if wide {
                        f64::from_bits(raw)
                    } else {
                        f32::from_bits(raw as u32) as f64
                    };
                }
                Value::Vector(vector)
            }
            0x60 => {
                let length = take_u16(bytes, &mut at)? as usize;
                Value::Text(String::from_utf8_lossy(take(bytes, &mut at, length)?).into_owned())
            }
            other => return Err(RbfError::UnknownType(other)),
        };
        let Some(node) = stack.last_mut() else {
            return Err(RbfError::NoRoot);
        };
        if node.attributes.len() < node.declared_attributes as usize {
            node.attributes.push(Attribute { name, value });
            counts.1 += 1;
        } else {
            node.values.push(Attribute { name, value });
            counts.2 += 1;
        }
    }

    let Some(root) = root else {
        return Err(RbfError::Truncated);
    };
    if !stack.is_empty() {
        return Err(RbfError::Truncated);
    }
    Ok(Rbf0 {
        wide,
        root,
        descriptors: names.len(),
        elements: counts.0,
        attributes: counts.1,
        values: counts.2,
        texts: counts.3,
    })
}

fn take<'a>(bytes: &'a [u8], at: &mut usize, length: usize) -> Result<&'a [u8], RbfError> {
    let end = at.checked_add(length).ok_or(RbfError::Truncated)?;
    let slice = bytes.get(*at..end).ok_or(RbfError::Truncated)?;
    *at = end;
    Ok(slice)
}

fn take_u8(bytes: &[u8], at: &mut usize) -> Result<u8, RbfError> {
    Ok(take(bytes, at, 1)?[0])
}

fn take_u16(bytes: &[u8], at: &mut usize) -> Result<u16, RbfError> {
    Ok(u16::from_le_bytes(take(bytes, at, 2)?.try_into().unwrap()))
}

fn take_u32(bytes: &[u8], at: &mut usize) -> Result<u32, RbfError> {
    Ok(u32::from_le_bytes(take(bytes, at, 4)?.try_into().unwrap()))
}

fn take_u64(bytes: &[u8], at: &mut usize) -> Result<u64, RbfError> {
    Ok(u64::from_le_bytes(take(bytes, at, 8)?.try_into().unwrap()))
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn value_xml(value: &Value) -> (String, String) {
    match value {
        Value::Int(number) => ("int".into(), number.to_string()),
        Value::Float(number) => ("float".into(), format!("{number}")),
        Value::Bool(flag) => ("bool".into(), flag.to_string()),
        Value::Text(text) => ("string".into(), escape(text)),
        Value::Vector(vector) => (
            "vector".into(),
            format!("{} {} {}", vector[0], vector[1], vector[2]),
        ),
    }
}

fn node_xml(node: &Node, out: &mut String, depth: usize) {
    let indent = "  ".repeat(depth);
    out.push_str(&format!("{indent}<node name=\"{}\">\n", escape(&node.name)));
    for attribute in &node.attributes {
        let (kind, value) = value_xml(&attribute.value);
        out.push_str(&format!(
            "{indent}  <attr name=\"{}\" type=\"{kind}\" value=\"{value}\"/>\n",
            escape(&attribute.name)
        ));
    }
    for value in &node.values {
        let (kind, text) = value_xml(&value.value);
        out.push_str(&format!(
            "{indent}  <value name=\"{}\" type=\"{kind}\" value=\"{text}\"/>\n",
            escape(&value.name)
        ));
    }
    if let Some(text) = &node.text {
        out.push_str(&format!("{indent}  <text>{}</text>\n", escape(text)));
    }
    for child in &node.children {
        node_xml(child, out, depth + 1);
    }
    out.push_str(&format!("{indent}</node>\n"));
}

impl Rbf0 {
    /// A generic XML rendering; descriptor names are attributes, so any name is safe.
    pub fn xml(&self) -> String {
        let mut out = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<rbf0>\n");
        node_xml(&self.root, &mut out, 1);
        out.push_str("</rbf0>\n");
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put32(bytes: &mut Vec<u8>, value: u32) {
        bytes.extend_from_slice(&value.to_le_bytes());
    }

    fn put16(bytes: &mut Vec<u8>, value: u16) {
        bytes.extend_from_slice(&value.to_le_bytes());
    }

    /// One position stream at 0x80 with two vertices and a colour stream at 0x90.
    fn mesh_blob() -> Vec<u8> {
        let mut bytes = vec![0u8; 0x80];
        // Slot 0: the magic is also descriptor 0, offset 0x80 (= 0x40 * 2), format 0x42.
        bytes[0..4].copy_from_slice(&0x4042u32.to_le_bytes());
        // Slot 1: offset 0x90 (= 0x48 * 2), format 0x26.
        bytes[4..8].copy_from_slice(&0x4826u32.to_le_bytes());
        bytes[0x60..0x64].copy_from_slice(&0.0f32.to_le_bytes());
        bytes[0x64..0x68].copy_from_slice(&0.0f32.to_le_bytes());
        bytes[0x68..0x6C].copy_from_slice(&0.0f32.to_le_bytes());
        bytes[0x6C..0x70].copy_from_slice(&2u32.to_le_bytes());
        for offset in [0x70, 0x74, 0x78] {
            bytes[offset..offset + 4].copy_from_slice(&1.0f32.to_le_bytes());
        }
        bytes.extend_from_slice(&0u64.to_le_bytes()); // vertex 0: (0, 0, 0)
        bytes.extend_from_slice(&0x0403u64.to_le_bytes()); // vertex 1: (3, 4, 0)
        bytes.extend_from_slice(&[0u8; 8]); // the colour stream: two 4-byte vertices
        bytes
    }

    /// Three position vertices, one colour stream, then a one-meshlet index buffer at 0xB0.
    fn mesh_page() -> Vec<u8> {
        let mut bytes = vec![0u8; 0x80];
        bytes[0..4].copy_from_slice(&0x4042u32.to_le_bytes());
        bytes[4..8].copy_from_slice(&0x4C26u32.to_le_bytes()); // slot 1 at 0x98, format 0x26
        bytes[0x6C..0x70].copy_from_slice(&2u32.to_le_bytes());
        for offset in [0x70, 0x74, 0x78] {
            bytes[offset..offset + 4].copy_from_slice(&1.0f32.to_le_bytes());
        }
        for vertex in 0..3u64 {
            bytes.extend_from_slice(&vertex.to_le_bytes());
        }
        bytes.extend_from_slice(&[0u8; 12]);
        while bytes.len() % 16 != 0 {
            bytes.push(0);
        }
        bytes.extend_from_slice(&1u16.to_le_bytes()); // meshlets
        bytes.extend_from_slice(&0x8000u16.to_le_bytes());
        bytes.extend_from_slice(&1u32.to_le_bytes()); // triangles
        bytes.extend_from_slice(&3u32.to_le_bytes()); // remap entries
        bytes.extend_from_slice(&[0u8; 16]); // meshlet record
        let word = (1u32 << 7) | (2u32 << 14); // corners 0, 1, 2 in meshlet 0
        bytes.extend_from_slice(&word.to_le_bytes());
        for vertex in 0..3u16 {
            bytes.extend_from_slice(&vertex.to_le_bytes());
        }
        bytes
    }

    #[test]
    fn decodes_a_graphics_page_with_meshlet_indices() {
        let page = graphics_page(&mesh_page());
        assert_eq!(page.len(), 1);
        assert_eq!(page[0].mesh.vertex_count, 3);
        assert_eq!(page[0].meshlets, 1);
        assert_eq!(page[0].triangles, vec![[0, 1, 2]]);
    }

    #[test]
    fn decodes_positions_and_stream_table() {
        let mesh = mesh(&mesh_blob()).expect("a mesh blob");
        assert_eq!(mesh.vertex_count, 2);
        assert_eq!(mesh.streams.len(), 2);
        assert_eq!(mesh.streams[1].offset, 0x90);
        assert_eq!(mesh.positions, vec![[0.0, 0.0, 0.0], [3.0, 4.0, 0.0]]);
        assert_eq!(mesh.bounds, ([0.0, 0.0, 0.0], [3.0, 4.0, 0.0]));
    }

    #[test]
    fn a_truncated_or_foreign_blob_is_none() {
        assert!(mesh(&[]).is_none());
        assert!(mesh(&[0u8; 0x100]).is_none());
        let mut bytes = mesh_blob();
        bytes.truncate(0x84);
        assert!(mesh(&bytes).is_none());
    }

    fn record(bytes: &mut Vec<u8>, index: u8, kind: u8) {
        bytes.push(index);
        bytes.push(kind);
    }

    fn name(bytes: &mut Vec<u8>, text: &str) {
        put16(bytes, text.len() as u16);
        bytes.extend_from_slice(text.as_bytes());
    }

    /// Root > Item(id="hi") with the text "hello".
    fn rbf() -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RBF0");
        bytes.extend_from_slice(&[0xFB, 0xFF, 0x01, 0x00]);
        record(&mut bytes, 0, 0x00);
        name(&mut bytes, "Root");
        put16(&mut bytes, 0);
        put16(&mut bytes, 0);
        put16(&mut bytes, 0);
        record(&mut bytes, 1, 0x00);
        name(&mut bytes, "Item");
        put16(&mut bytes, 0);
        put16(&mut bytes, 0);
        put16(&mut bytes, 1);
        record(&mut bytes, 2, 0x60);
        name(&mut bytes, "id");
        name(&mut bytes, "hi");
        record(&mut bytes, 0xFD, 0xFF);
        put32(&mut bytes, 6);
        bytes.extend_from_slice(b"hello\0");
        record(&mut bytes, 0xFF, 0xFF);
        record(&mut bytes, 0xFF, 0xFF);
        bytes
    }

    #[test]
    fn decodes_an_element_tree_with_an_attribute_and_text() {
        let tree = rbf0(&rbf()).expect("a tree");
        assert!(tree.wide);
        assert_eq!(tree.elements, 2);
        assert_eq!(tree.attributes, 1);
        assert_eq!(tree.texts, 1);
        assert_eq!(tree.root.name, "Root");
        assert_eq!(tree.root.children.len(), 1);
        let item = &tree.root.children[0];
        assert_eq!(item.name, "Item");
        assert_eq!(item.attributes[0].name, "id");
        assert_eq!(item.attributes[0].value, Value::Text("hi".into()));
        assert_eq!(item.text.as_deref(), Some("hello"));
        let xml = tree.xml();
        assert!(xml.contains("<node name=\"Item\">"));
        assert!(xml.contains("value=\"hi\""));
        assert!(xml.contains("<text>hello</text>"));
    }

    #[test]
    fn the_narrow_layout_reads_four_byte_values() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RBF0");
        record(&mut bytes, 0, 0x00);
        name(&mut bytes, "Root");
        put16(&mut bytes, 0);
        put16(&mut bytes, 0);
        put16(&mut bytes, 0);
        record(&mut bytes, 1, 0x10);
        name(&mut bytes, "count");
        put32(&mut bytes, 7);
        record(&mut bytes, 0xFF, 0xFF);
        let tree = rbf0(&bytes).expect("a tree");
        assert!(!tree.wide);
        assert_eq!(tree.root.values[0].value, Value::Int(7));
    }

    #[test]
    fn malformed_streams_fail_without_panicking() {
        assert_eq!(rbf0(b"not RBF0"), Err(RbfError::NotRbf0));
        assert_eq!(rbf0(b"RBF0"), Err(RbfError::Truncated));
        let mut bytes = rbf();
        let length = bytes.len();
        bytes.truncate(length - 2);
        assert!(rbf0(&bytes).is_err());
        let mut unknown = Vec::new();
        unknown.extend_from_slice(b"RBF0");
        record(&mut unknown, 0, 0x00);
        name(&mut unknown, "Root");
        put16(&mut unknown, 0);
        put16(&mut unknown, 0);
        put16(&mut unknown, 0);
        record(&mut unknown, 0, 0x99);
        assert_eq!(rbf0(&unknown), Err(RbfError::UnknownType(0x99)));
    }
}
