//! Asset-level decoding of carved RPF9 resources: recovered names, OBJ export and the two
//! self-describing containers (PRD0 type 0x7A meta resources and PSIN script metadata).
//!
//! Layouts come from the published GTA VI notes measured against this package (see
//! `docs/research.md`): a meta resource carries a 0x60-byte `0DRP` header with virtual pointers
//! based at 0x50000000, a 32-byte struct table, a 24-byte enum table and a 16-byte block
//! directory. A PSIN file is a chain of big-endian tagged sections (`LSCH`, `LENM`, `LSNS`,
//! `LGID`, `LRSC`, `CHKS`); its `LRSC` section holds an 80-byte `0DRP` stub with the schema
//! counts. Names survive as lowercase `name.#dr` / `.#td` / `.#dd` / `.#ft` strings inside a
//! resource's system page. Every reader here is bounded and fails closed.

use crate::decode::PageMesh;
use std::fmt::Write as _;

// ---------------------------------------------------------------------------------------------
// Recovered asset names

const SUFFIXES: [&[u8]; 4] = [b"dr", b"td", b"dd", b"ft"];
const NAME_STEM: usize = 80;

fn name_char(byte: u8) -> bool {
    byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_' || byte == b'-'
}

/// The asset names embedded in a resource, in stream order and without duplicates. A drawable
/// dictionary can carry several.
pub fn names(bytes: &[u8]) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut at = 0;
    while at + 4 <= bytes.len() {
        if bytes[at] != b'.' || bytes[at + 1] != b'#' {
            at += 1;
            continue;
        }
        let suffix = &bytes[at + 2..(at + 4).min(bytes.len())];
        if suffix.len() != 2 || !SUFFIXES.contains(&suffix) {
            at += 1;
            continue;
        }
        let mut start = at;
        while start > 0 && name_char(bytes[start - 1]) && at - start < NAME_STEM {
            start -= 1;
        }
        if start < at {
            let name = String::from_utf8_lossy(&bytes[start..at]).into_owned();
            if !found.contains(&name) {
                found.push(name);
            }
        }
        at += 4;
    }
    found
}

/// The first embedded asset name; `None` when the resource carries none.
pub fn name(bytes: &[u8]) -> Option<String> {
    names(bytes).into_iter().next()
}

fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(
        bytes.get(at..at.checked_add(8)?)?.try_into().ok()?,
    ))
}

/// A resource's system page starts with a zero u64 and holds pointers based at 0x50000000.
pub fn is_system_page(bytes: &[u8]) -> bool {
    if bytes.len() < 0x10 || bytes[..8] != [0; 8] {
        return false;
    }
    (0..bytes.len() - 8)
        .step_by(8)
        .any(|at| matches!(u64_at(bytes, at), Some(pointer) if (0x5000_0000..0x6000_0000).contains(&pointer)))
}

/// An OBJ for a graphics page: one group per vertex blob, positions and triangle indices only.
pub fn obj(pages: &[PageMesh]) -> String {
    let vertices: usize = pages.iter().map(|page| page.mesh.positions.len()).sum();
    let triangles: usize = pages.iter().map(|page| page.triangles.len()).sum();
    let mut text = format!(
        "# decoded by Elvora Xbox tools: {} blobs, {vertices} vertices, {triangles} triangles\n",
        pages.len()
    );
    let mut base = 0usize;
    for (index, page) in pages.iter().enumerate() {
        let _ = writeln!(
            text,
            "o blob_{index}  # {} vertices, {} triangles",
            page.mesh.positions.len(),
            page.triangles.len()
        );
        for position in &page.mesh.positions {
            let _ = writeln!(
                text,
                "v {:.6} {:.6} {:.6}",
                position[0], position[1], position[2]
            );
        }
        for triangle in &page.triangles {
            let _ = writeln!(
                text,
                "f {} {} {}",
                base + triangle[0] as usize + 1,
                base + triangle[1] as usize + 1,
                base + triangle[2] as usize + 1
            );
        }
        base += page.mesh.positions.len();
    }
    text
}

// ---------------------------------------------------------------------------------------------
// PRD0 / 0DRP meta resources (type 0x7A)

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        bytes.get(at..at.checked_add(2)?)?.try_into().ok()?,
    ))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

/// A 0x50000000-based virtual pointer resolved to a byte offset inside the resource.
fn pointer(pointer: u64) -> Option<usize> {
    if !(0x5000_0000..0x6000_0000).contains(&pointer) {
        return None;
    }
    Some((pointer & 0x0FFF_FFFF) as usize)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetaMember {
    /// Case-sensitive joaat of the field name.
    pub hash: u32,
    pub offset: u32,
    pub kind: u8,
    pub subtype: u8,
    /// Arrays: the element member's index; bitsets: the bit count.
    pub reference: u16,
    /// Enum schema hash for enum members.
    pub extra: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetaStruct {
    pub hash: u32,
    pub signature: u32,
    pub flags: u32,
    pub size: u32,
    pub members: Vec<MetaMember>,
    pub declared_members: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetaEnum {
    pub hash: u32,
    pub signature: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetaBlock {
    /// Struct hash, or a type code when the block is a pool.
    pub hash: u32,
    pub size: u32,
    pub pointer: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Meta {
    pub version: u32,
    pub page_map: u64,
    pub root: u32,
    pub structs: Vec<MetaStruct>,
    pub enums: Vec<MetaEnum>,
    pub blocks: Vec<MetaBlock>,
    pub struct_table: Option<usize>,
    pub enum_table: Option<usize>,
    pub block_table: Option<usize>,
    pub struct_count: u16,
    pub enum_count: u16,
    pub block_count: u16,
}

/// Decodes a PRD0 type 0x7A resource. `None` when the header is not one.
pub fn meta(bytes: &[u8]) -> Option<Meta> {
    if bytes.get(0x10..0x14)? != b"0DRP" {
        return None;
    }
    let version = u32_at(bytes, 0x14)?;
    if (version & 0xFF) != 0x7A {
        return None;
    }
    let mut meta = Meta {
        version: version & 0xFF,
        page_map: u64_at(bytes, 0x08)?,
        root: u32_at(bytes, 0x20)?,
        struct_count: u16_at(bytes, 0x48)?,
        enum_count: u16_at(bytes, 0x4A)?,
        block_count: u16_at(bytes, 0x4C)?,
        ..Meta::default()
    };
    meta.struct_table = pointer(u64_at(bytes, 0x28)?)
        .filter(|offset| meta.struct_count == 0 || *offset < bytes.len());
    meta.enum_table = pointer(u64_at(bytes, 0x30)?)
        .filter(|offset| meta.enum_count == 0 || *offset < bytes.len());
    meta.block_table = pointer(u64_at(bytes, 0x38)?)
        .filter(|offset| meta.block_count == 0 || *offset < bytes.len());

    if let Some(table) = meta.struct_table {
        let count = meta.struct_count as usize;
        for index in 0..count {
            let at = table + index * 32;
            let Some(hash) = u32_at(bytes, at) else { break };
            let Some(signature) = u32_at(bytes, at + 4) else {
                break;
            };
            let Some(flags) = u32_at(bytes, at + 8) else {
                break;
            };
            let Some(size) = u32_at(bytes, at + 0x18) else {
                break;
            };
            let Some(declared_members) = u16_at(bytes, at + 0x1E) else {
                break;
            };
            let members_at = u64_at(bytes, at + 0x10).and_then(pointer);
            let mut members = Vec::new();
            if let Some(members_at) = members_at {
                for member in 0..declared_members as usize {
                    let at = members_at + member * 16;
                    let Some(hash) = u32_at(bytes, at) else { break };
                    let Some(offset) = u32_at(bytes, at + 4) else {
                        break;
                    };
                    let Some(kind) = bytes.get(at + 8).copied() else {
                        break;
                    };
                    let Some(subtype) = bytes.get(at + 9).copied() else {
                        break;
                    };
                    let Some(reference) = u16_at(bytes, at + 10) else {
                        break;
                    };
                    let Some(extra) = u32_at(bytes, at + 12) else {
                        break;
                    };
                    members.push(MetaMember {
                        hash,
                        offset,
                        kind,
                        subtype,
                        reference,
                        extra,
                    });
                }
            }
            meta.structs.push(MetaStruct {
                hash,
                signature,
                flags,
                size,
                members,
                declared_members,
            });
        }
    }

    if let Some(table) = meta.enum_table {
        for index in 0..meta.enum_count as usize {
            let at = table + index * 24;
            let (Some(hash), Some(signature)) = (u32_at(bytes, at), u32_at(bytes, at + 4)) else {
                break;
            };
            meta.enums.push(MetaEnum { hash, signature });
        }
    }

    if let Some(table) = meta.block_table {
        for index in 0..meta.block_count as usize {
            let at = table + index * 16;
            let (Some(hash), Some(size), Some(pointer)) = (
                u32_at(bytes, at),
                u32_at(bytes, at + 4),
                u64_at(bytes, at + 8),
            ) else {
                break;
            };
            meta.blocks.push(MetaBlock {
                hash,
                size,
                pointer,
            });
        }
    }
    Some(meta)
}

impl Meta {
    /// A readable structural dump. Field names are joaat hashes: no name table is published.
    pub fn text(&self) -> String {
        let mut text = String::new();
        let _ = writeln!(
            text,
            "0DRP v{} (PRD0)  root block {}  page map 0x{:X}",
            self.version, self.root, self.page_map
        );
        let _ = writeln!(
            text,
            "structs {}  enums {}  blocks {}",
            self.struct_count, self.enum_count, self.block_count
        );
        for (index, schema) in self.structs.iter().enumerate() {
            let _ = writeln!(
                text,
                "struct {index}: hash 0x{:08X} signature 0x{:08X} flags 0x{:X} size {} members {}",
                schema.hash, schema.signature, schema.flags, schema.size, schema.declared_members
            );
            for (member, field) in schema.members.iter().enumerate() {
                let _ = writeln!(
                    text,
                    "  member {member}: name 0x{:08X} offset 0x{:X} type 0x{:02X} subtype 0x{:02X} reference {} extra 0x{:08X}",
                    field.hash, field.offset, field.kind, field.subtype, field.reference, field.extra
                );
            }
        }
        for (index, schema) in self.enums.iter().enumerate() {
            let _ = writeln!(
                text,
                "enum {index}: hash 0x{:08X} signature 0x{:08X}",
                schema.hash, schema.signature
            );
        }
        for (index, block) in self.blocks.iter().enumerate() {
            let _ = writeln!(
                text,
                "block {index}: type 0x{:08X} size {} pointer 0x{:X}",
                block.hash, block.size, block.pointer
            );
        }
        text
    }
}

// ---------------------------------------------------------------------------------------------
// PSIN / PSO script metadata

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PsinSection {
    pub tag: String,
    pub offset: usize,
    pub total: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PsinMember {
    pub hash: u32,
    pub offset: u32,
    pub kind: u8,
    pub subtype: u8,
    pub reference: u16,
    pub extra: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PsinStruct {
    pub hash: u32,
    pub signature: u32,
    pub flags: u32,
    pub size: u32,
    pub members: Vec<PsinMember>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PsinEnum {
    pub hash: u32,
    pub signature: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Psin {
    /// Type of the first block-table row (not a version): 22 is a u64 pool, 0x100 a hash.
    pub first_block: u32,
    pub table_bytes: u32,
    pub sections: Vec<PsinSection>,
    pub structs: Vec<PsinStruct>,
    pub enums: Vec<PsinEnum>,
    pub instance_blocks: u16,
}

fn u32_be_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        bytes.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

/// Decodes a PSIN container's section chain and its `LSCH` / `LENM` schema tables.
/// `None` when the bytes are not a PSIN file.
pub fn psin(bytes: &[u8]) -> Option<Psin> {
    if bytes.get(0..4)? != b"PSIN" {
        return None;
    }
    let first = u32_be_at(bytes, 4)? as usize;
    let mut psin = Psin {
        first_block: u32_at(bytes, 8)?,
        table_bytes: u32_at(bytes, 12)?,
        ..Psin::default()
    };
    if first < 16 || first >= bytes.len() {
        return None;
    }
    let mut at = first;
    while at + 8 <= bytes.len() {
        let tag = &bytes[at..at + 4];
        if !tag.iter().all(|byte| byte.is_ascii_uppercase()) {
            break;
        }
        let total = u32_be_at(bytes, at + 4)? as usize;
        if total < 8 || at + total > bytes.len() {
            break;
        }
        let tag = String::from_utf8_lossy(tag).into_owned();
        psin.sections.push(PsinSection {
            tag,
            offset: at,
            total,
        });
        at += total;
        if psin
            .sections
            .last()
            .is_some_and(|section| section.tag == "CHKS")
        {
            break;
        }
    }
    if psin.sections.is_empty() {
        return None;
    }

    // The LRSC stub carries the schema counts for the LSCH/LENM tables.
    let mut schema = (0u16, 0u16);
    if let Some(lrsc) = psin.sections.iter().find(|section| section.tag == "LRSC") {
        let body = lrsc.offset + 8;
        if bytes.get(body..body + 4) == Some(b"0DRP") {
            psin.instance_blocks = u16_at(bytes, body + 0x3C).unwrap_or(0);
            schema = (
                u16_at(bytes, body + 0x38).unwrap_or(0),
                u16_at(bytes, body + 0x3A).unwrap_or(0),
            );
        }
    }

    if let Some(section) = psin.sections.iter().find(|section| section.tag == "LSCH") {
        let body = section.offset + 8;
        let structs = schema.0 as usize;
        let descriptors = body + structs * 32;
        let mut members_at = descriptors;
        for index in 0..structs {
            let at = body + index * 32;
            let (Some(hash), Some(signature), Some(flags), Some(size), Some(count)) = (
                u32_at(bytes, at),
                u32_at(bytes, at + 4),
                u32_at(bytes, at + 8),
                u32_at(bytes, at + 0x18),
                u16_at(bytes, at + 0x1E),
            ) else {
                break;
            };
            let mut members = Vec::new();
            for _ in 0..count {
                let at = members_at;
                let (
                    Some(hash),
                    Some(offset),
                    Some(kind),
                    Some(subtype),
                    Some(reference),
                    Some(extra),
                ) = (
                    u32_at(bytes, at),
                    u32_at(bytes, at + 4),
                    bytes.get(at + 8).copied(),
                    bytes.get(at + 9).copied(),
                    u16_at(bytes, at + 10),
                    u32_at(bytes, at + 12),
                )
                else {
                    break;
                };
                members.push(PsinMember {
                    hash,
                    offset,
                    kind,
                    subtype,
                    reference,
                    extra,
                });
                members_at += 16;
            }
            psin.structs.push(PsinStruct {
                hash,
                signature,
                flags,
                size,
                members,
            });
        }
    }

    if let Some(section) = psin.sections.iter().find(|section| section.tag == "LENM") {
        let body = section.offset + 8;
        for index in 0..schema.1 as usize {
            let at = body + index * 24;
            let (Some(hash), Some(signature)) = (u32_at(bytes, at), u32_at(bytes, at + 4)) else {
                break;
            };
            psin.enums.push(PsinEnum { hash, signature });
        }
    }
    Some(psin)
}

impl Psin {
    /// Whether the section chain reaches the end of the bytes exactly. A larger PSIN split
    /// across 64 KiB streams is only complete once its last section ends at the joined end.
    pub fn is_complete(&self, length: usize) -> bool {
        self.sections
            .last()
            .is_some_and(|section| section.offset + section.total == length)
    }

    /// A readable dump of the section chain and the schema tables.
    pub fn text(&self) -> String {
        let mut text = String::new();
        let _ = writeln!(
            text,
            "PSIN first block type 0x{:08X}  first table {} bytes  {} sections  {} instance blocks",
            self.first_block,
            self.table_bytes,
            self.sections.len(),
            self.instance_blocks
        );
        for section in &self.sections {
            let _ = writeln!(
                text,
                "section {} at 0x{:X}, {} bytes",
                section.tag, section.offset, section.total
            );
        }
        for (index, schema) in self.structs.iter().enumerate() {
            let _ = writeln!(
                text,
                "struct {index}: hash 0x{:08X} signature 0x{:08X} flags 0x{:X} size {} members {}",
                schema.hash,
                schema.signature,
                schema.flags,
                schema.size,
                schema.members.len()
            );
            for (member, field) in schema.members.iter().enumerate() {
                let _ = writeln!(
                    text,
                    "  member {member}: name 0x{:08X} offset 0x{:X} type 0x{:02X} subtype 0x{:02X} reference {} extra 0x{:08X}",
                    field.hash, field.offset, field.kind, field.subtype, field.reference, field.extra
                );
            }
        }
        for (index, schema) in self.enums.iter().enumerate() {
            let _ = writeln!(
                text,
                "enum {index}: hash 0x{:08X} signature 0x{:08X}",
                schema.hash, schema.signature
            );
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_asset_names_and_ignores_other_suffixes() {
        let bytes = b"....ptfx_model_mussels_01.#dr\0ptfx_model_mussels_02.#dr\0ui_widget.#td\0";
        assert_eq!(
            names(bytes),
            vec![
                "ptfx_model_mussels_01",
                "ptfx_model_mussels_02",
                "ui_widget"
            ]
        );
        assert_eq!(name(bytes).as_deref(), Some("ptfx_model_mussels_01"));
        assert!(names(b"nothing.#zz").is_empty());
    }

    fn page(positions: &[[f32; 3]], triangles: &[[u32; 3]]) -> PageMesh {
        let mesh = crate::decode::Mesh {
            streams: Vec::new(),
            vertex_count: positions.len() as u64,
            base: [0.0; 3],
            axis: 2,
            step: [1.0; 3],
            positions: positions.to_vec(),
            bounds: ([0.0; 3], [0.0; 3]),
        };
        PageMesh {
            mesh,
            meshlets: 1,
            triangles: triangles.to_vec(),
        }
    }

    #[test]
    fn obj_offsets_each_blob_and_uses_one_based_indices() {
        let text = obj(&[
            page(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]], &[[0, 1, 0]]),
            page(&[[2.0, 0.0, 0.0]], &[[0, 0, 0]]),
        ]);
        assert!(text.contains("o blob_0"));
        assert!(text.contains("v 1.000000 0.000000 0.000000"));
        assert!(text.contains("f 1 2 1"));
        assert!(text.contains("f 3 3 3"));
    }

    /// One struct, one enum and one block, all in the first 0x200 bytes.
    fn meta_page() -> Vec<u8> {
        let mut bytes = vec![0u8; 0x200];
        bytes[0x08..0x10].copy_from_slice(&0x5000_01C0u64.to_le_bytes());
        bytes[0x10..0x14].copy_from_slice(b"0DRP");
        bytes[0x14..0x18].copy_from_slice(&0x7Au32.to_le_bytes());
        bytes[0x20..0x24].copy_from_slice(&1u32.to_le_bytes());
        bytes[0x28..0x30].copy_from_slice(&0x5000_0080u64.to_le_bytes());
        bytes[0x30..0x38].copy_from_slice(&0x5000_00A0u64.to_le_bytes());
        bytes[0x38..0x40].copy_from_slice(&0x5000_00B8u64.to_le_bytes());
        bytes[0x48..0x4A].copy_from_slice(&1u16.to_le_bytes());
        bytes[0x4A..0x4C].copy_from_slice(&1u16.to_le_bytes());
        bytes[0x4C..0x4E].copy_from_slice(&1u16.to_le_bytes());
        // struct: hash, signature, flags, 0, members pointer, size, 0, member count
        bytes[0x80..0x84].copy_from_slice(&0x1234_5678u32.to_le_bytes());
        bytes[0x84..0x88].copy_from_slice(&0xABCD_EF01u32.to_le_bytes());
        bytes[0x88..0x8C].copy_from_slice(&0x300u32.to_le_bytes());
        bytes[0x90..0x98].copy_from_slice(&0x5000_0100u64.to_le_bytes());
        bytes[0x98..0x9C].copy_from_slice(&0x20u32.to_le_bytes());
        bytes[0x9E..0xA0].copy_from_slice(&1u16.to_le_bytes());
        bytes[0xA0..0xA4].copy_from_slice(&0x0BAD_F00Du32.to_le_bytes());
        bytes[0xA4..0xA8].copy_from_slice(&0x1111_2222u32.to_le_bytes());
        bytes[0xB8..0xBC].copy_from_slice(&0x1234_5678u32.to_le_bytes());
        bytes[0xBC..0xC0].copy_from_slice(&0x40u32.to_le_bytes());
        bytes[0xC0..0xC8].copy_from_slice(&0x5000_0120u64.to_le_bytes());
        bytes[0x100..0x104].copy_from_slice(&0xDEAD_BEEFu32.to_le_bytes());
        bytes[0x104..0x108].copy_from_slice(&8u32.to_le_bytes());
        bytes[0x108] = 0x05;
        bytes[0x109] = 0x02;
        bytes[0x10C..0x110].copy_from_slice(&0x0000_0042u32.to_le_bytes());
        bytes
    }

    #[test]
    fn decodes_a_meta_header_and_its_tables() {
        let page = meta(&meta_page()).expect("a meta resource");
        assert_eq!(page.version, 0x7A);
        assert_eq!(page.root, 1);
        assert_eq!(page.struct_count, 1);
        assert_eq!(page.structs[0].hash, 0x1234_5678);
        assert_eq!(page.structs[0].size, 0x20);
        assert_eq!(page.structs[0].members.len(), 1);
        assert_eq!(page.structs[0].members[0].hash, 0xDEAD_BEEF);
        assert_eq!(page.structs[0].members[0].offset, 8);
        assert_eq!(page.enums[0].signature, 0x1111_2222);
        assert_eq!(page.blocks[0].size, 0x40);
        assert!(page.text().contains("struct 0: hash 0x12345678"));
    }

    fn push_section(bytes: &mut Vec<u8>, tag: &[u8; 4], payload: &[u8]) {
        bytes.extend_from_slice(tag);
        bytes.extend_from_slice(&((payload.len() + 8) as u32).to_be_bytes());
        bytes.extend_from_slice(payload);
    }

    fn psin_file() -> Vec<u8> {
        let mut bytes = vec![0u8; 16];
        bytes[0..4].copy_from_slice(b"PSIN");
        bytes[8..12].copy_from_slice(&22u32.to_le_bytes());
        let mut schema = vec![0u8; 32 + 16];
        schema[0x18..0x1C].copy_from_slice(&0x40u32.to_le_bytes());
        schema[0x1E..0x20].copy_from_slice(&1u16.to_le_bytes());
        push_section(&mut bytes, b"LSCH", &schema);
        push_section(&mut bytes, b"LENM", &[]);
        push_section(&mut bytes, b"LSNS", &[]);
        push_section(&mut bytes, b"LGID", &[]);
        let mut stub = vec![0u8; 0x58];
        stub[0..4].copy_from_slice(b"0DRP");
        stub[4..8].copy_from_slice(&0x7Au32.to_le_bytes());
        stub[0x38..0x3A].copy_from_slice(&1u16.to_le_bytes());
        stub[0x3A..0x3C].copy_from_slice(&1u16.to_le_bytes());
        stub[0x3C..0x3E].copy_from_slice(&2u16.to_le_bytes());
        push_section(&mut bytes, b"LRSC", &stub);
        push_section(&mut bytes, b"CHKS", &[0u8; 12]);
        bytes[4..8].copy_from_slice(&16u32.to_be_bytes());
        bytes
    }

    #[test]
    fn decodes_the_psin_section_chain_and_schema_counts() {
        let file = psin(&psin_file()).expect("a PSIN file");
        assert_eq!(file.first_block, 22);
        assert_eq!(
            file.sections
                .iter()
                .map(|section| section.tag.as_str())
                .collect::<Vec<_>>(),
            vec!["LSCH", "LENM", "LSNS", "LGID", "LRSC", "CHKS"]
        );
        assert_eq!(file.structs.len(), 1);
        assert_eq!(file.structs[0].size, 0x40);
        assert_eq!(file.structs[0].members.len(), 1);
        assert_eq!(file.instance_blocks, 2);
        assert!(file.text().contains("PSIN first block type 0x00000016"));
    }

    #[test]
    fn a_section_chain_is_complete_only_when_it_reaches_the_end() {
        let bytes = psin_file();
        let file = psin(&bytes).expect("a PSIN file");
        assert!(file.is_complete(bytes.len()));
        assert!(!file.is_complete(bytes.len() + 1));
    }

    #[test]
    fn foreign_bytes_are_rejected() {
        assert!(meta(&[0u8; 0x100]).is_none());
        assert!(psin(b"not PSIN").is_none());
        let mut bad = psin_file();
        bad[4..8].copy_from_slice(&0xFFFF_FFFFu32.to_be_bytes());
        assert!(psin(&bad).is_none());
    }
}
