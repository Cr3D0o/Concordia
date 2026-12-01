//! Bounded ELF64 inspection for the Elvora engine.
//!
//! This is a reader: it does not execute, relocate or map a guest image. It inventories the
//! libraries and NID imports a title needs and exposes the RELA/JMPREL table so the loader can
//! bind GOT slots without a host dynamic linker.

use arcane_nid::Nid;
use std::fmt;

pub const PT_LOAD: u32 = 1;
pub const PT_DYNAMIC: u32 = 2;
pub const PT_SCE_DYNLIBDATA: u32 = 0x6100_0000;

pub const DT_NULL: u64 = 0;
pub const DT_NEEDED: u64 = 1;
pub const DT_PLTRELSZ: u64 = 2;
pub const DT_HASH: u64 = 4;
pub const DT_STRTAB: u64 = 5;
pub const DT_SYMTAB: u64 = 6;
pub const DT_RELA: u64 = 7;
pub const DT_RELASZ: u64 = 8;
pub const DT_RELAENT: u64 = 9;
pub const DT_SYMENT: u64 = 11;
pub const DT_PLTREL: u64 = 20;
pub const DT_JMPREL: u64 = 23;

/// The x86-64 relocation kinds used by PLT/GOT imports.
pub const R_X86_64_GLOB_DAT: u32 = 6;
pub const R_X86_64_JUMP_SLOT: u32 = 7;

/// PS5's string table pointer (some images omit the standard DT_STRTAB).
pub const DT_SCE_STRTAB: u64 = 0x6100_0035;
/// PS5's import-library name entry. The low 32 bits are an offset into the string table.
pub const DT_SCE_IMPORT_LIB_NAME: u64 = 0x6100_0049;
const ELF_HEADER_SIZE: usize = 64;
const PROGRAM_HEADER_SIZE: usize = 56;
const MAX_PROGRAM_HEADERS: usize = 4096;
const MAX_DYNAMIC_ENTRIES: usize = 65_536;
const MAX_STRING: usize = 4096;

/// The error returned when an image is not a supported ELF64 file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ElfError(String);

impl ElfError {
    fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for ElfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ElfError {}

/// Whether the bytes start with one of the SELF container magics.
pub fn looks_like_self(bytes: &[u8]) -> bool {
    bytes.len() >= 4
        && (u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) == 0x1d3d_154f
            || u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) == 0xeef5_1454)
}

/// One ELF program header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgramHeader {
    pub kind: u32,
    pub flags: u32,
    pub offset: u64,
    pub vaddr: u64,
    pub filesz: u64,
    pub memsz: u64,
    pub align: u64,
}

/// One ELF dynamic-table entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DynamicEntry {
    pub tag: u64,
    pub value: u64,
}

/// One imported function, identified by the console's NID and its library/module codes.
///
/// The codes are one to three characters from the NID alphabet, not a fixed-width byte.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceImport {
    /// Index into the image's symbol table. Relocations refer to symbols by this index.
    pub symbol_index: u32,
    pub nid: Nid,
    pub library_code: String,
    pub module_code: String,
}

/// One ELF relocation. Only the fields a loader needs before binding are kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Relocation {
    pub offset: u64,
    pub symbol_index: u32,
    pub kind: u32,
    pub addend: i64,
}

/// The information the engine needs from an image before it attempts to load it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ElfInfo {
    pub e_type: u16,
    pub machine: u16,
    pub entry: u64,
    pub program_headers: Vec<ProgramHeader>,
    pub dynamic: Vec<DynamicEntry>,
    /// Standard `DT_NEEDED` library names, in table order.
    pub needed: Vec<String>,
    /// PS5 `DT_SCE_IMPORT_LIB_NAME` libraries, deduplicated in table order.
    pub sce_import_libraries: Vec<String>,
    /// Undefined symbols from `DT_SYMTAB`, in symbol-table order.
    pub sce_imports: Vec<SceImport>,
    /// Relocations from `DT_JMPREL` and `DT_RELA`, in table order.
    pub relocations: Vec<Relocation>,
}

struct Segment {
    file_offset: u64,
    vaddr: u64,
    filesz: u64,
}

impl ElfInfo {
    /// Parses a bare ELF64 little-endian image. SELF containers must be unwrapped first.
    pub fn parse(bytes: &[u8]) -> Result<Self, ElfError> {
        if looks_like_self(bytes) {
            return Err(ElfError::new("this is a SELF container; unwrap it first"));
        }
        if bytes.len() < ELF_HEADER_SIZE {
            return Err(ElfError::new("file is shorter than an ELF64 header"));
        }
        if &bytes[..4] != b"\x7fELF" {
            return Err(ElfError::new("not an ELF file"));
        }
        if bytes[4] != 2 {
            return Err(ElfError::new("only ELF64 images are supported"));
        }
        if bytes[5] != 1 {
            return Err(ElfError::new("only little-endian images are supported"));
        }

        let e_type = read_u16(bytes, 16)?;
        let machine = read_u16(bytes, 18)?;
        let entry = read_u64(bytes, 24)?;
        let phoff = read_u64(bytes, 32)?;
        let phentsize = read_u16(bytes, 54)? as usize;
        let phnum = read_u16(bytes, 56)? as usize;

        if phnum > MAX_PROGRAM_HEADERS {
            return Err(ElfError::new("too many program headers"));
        }
        if phnum > 0 && phentsize < PROGRAM_HEADER_SIZE {
            return Err(ElfError::new("program header is smaller than ELF64's"));
        }
        let table_len = phnum
            .checked_mul(phentsize)
            .ok_or_else(|| ElfError::new("program header table is too large"))?;
        let table_end = usize::try_from(phoff)
            .ok()
            .and_then(|start| start.checked_add(table_len))
            .ok_or_else(|| ElfError::new("program header table is outside the file"))?;
        if table_end > bytes.len() {
            return Err(ElfError::new("program header table is outside the file"));
        }

        let mut headers = Vec::with_capacity(phnum);
        for index in 0..phnum {
            let at = usize::try_from(phoff).expect("checked above") + index * phentsize;
            let header = ProgramHeader {
                kind: read_u32(bytes, at)?,
                flags: read_u32(bytes, at + 4)?,
                offset: read_u64(bytes, at + 8)?,
                vaddr: read_u64(bytes, at + 16)?,
                filesz: read_u64(bytes, at + 32)?,
                memsz: read_u64(bytes, at + 40)?,
                align: read_u64(bytes, at + 48)?,
            };
            if header.kind == PT_LOAD && header.filesz > 0 {
                let end = header
                    .offset
                    .checked_add(header.filesz)
                    .ok_or_else(|| ElfError::new("a load segment's file range overflows"))?;
                if end > bytes.len() as u64 {
                    return Err(ElfError::new("a load segment extends outside the file"));
                }
            }
            headers.push(header);
        }

        let segments: Vec<Segment> = headers
            .iter()
            .filter(|header| header.kind == PT_LOAD)
            .map(|header| Segment {
                file_offset: header.offset,
                vaddr: header.vaddr,
                filesz: header.filesz,
            })
            .collect();

        let dynamic_header = headers
            .iter()
            .find(|header| header.kind == PT_DYNAMIC || header.kind == PT_SCE_DYNLIBDATA)
            .cloned();
        let mut dynamic = Vec::new();
        if let Some(header) = dynamic_header {
            let start = usize::try_from(header.offset)
                .map_err(|_| ElfError::new("dynamic segment offset is too large"))?;
            let len = usize::try_from(header.filesz)
                .map_err(|_| ElfError::new("dynamic segment is too large"))?;
            let end = start
                .checked_add(len)
                .ok_or_else(|| ElfError::new("dynamic segment overflows"))?;
            if end > bytes.len() {
                return Err(ElfError::new("dynamic segment extends outside the file"));
            }
            if len % 16 != 0 {
                return Err(ElfError::new(
                    "dynamic segment is not a whole number of entries",
                ));
            }
            let count = len / 16;
            if count > MAX_DYNAMIC_ENTRIES {
                return Err(ElfError::new(
                    "dynamic table is larger than the parser limit",
                ));
            }
            for index in 0..count {
                let at = start + index * 16;
                let tag = read_u64(bytes, at)?;
                let value = read_u64(bytes, at + 8)?;
                dynamic.push(DynamicEntry { tag, value });
                if tag == DT_NULL {
                    break;
                }
            }
        }

        let strtab = dynamic
            .iter()
            .find(|entry| entry.tag == DT_STRTAB || entry.tag == DT_SCE_STRTAB)
            .map(|entry| entry.value);
        let mut needed = Vec::new();
        let mut sce_import_libraries = Vec::new();
        if let Some(strtab) = strtab {
            for entry in &dynamic {
                let offset = match entry.tag {
                    DT_NEEDED => entry.value,
                    DT_SCE_IMPORT_LIB_NAME => entry.value & 0xffff_ffff,
                    _ => continue,
                };
                let name = read_virtual_string(bytes, &segments, strtab, offset)?;
                if name.is_empty() {
                    continue;
                }
                if entry.tag == DT_NEEDED {
                    needed.push(name);
                } else if !sce_import_libraries.contains(&name) {
                    sce_import_libraries.push(name);
                }
            }
        }

        let sce_imports = read_sce_imports(bytes, &segments, &dynamic, strtab)?;
        let relocations = read_relocations(bytes, &segments, &dynamic)?;

        Ok(Self {
            e_type,
            machine,
            entry,
            program_headers: headers,
            dynamic,
            needed,
            sce_import_libraries,
            sce_imports,
            relocations,
        })
    }
}

fn read_virtual<'a>(
    bytes: &'a [u8],
    segments: &[Segment],
    address: u64,
    length: usize,
) -> Result<&'a [u8], ElfError> {
    let segment = segments
        .iter()
        .find(|segment| {
            address >= segment.vaddr
                && address.saturating_add(length as u64)
                    <= segment.vaddr.saturating_add(segment.filesz)
        })
        .ok_or_else(|| ElfError::new("virtual address is not in a load segment"))?;
    let file_offset = segment
        .file_offset
        .checked_add(address - segment.vaddr)
        .ok_or_else(|| ElfError::new("virtual file offset overflows"))?;
    let start = usize::try_from(file_offset)
        .map_err(|_| ElfError::new("virtual file offset is too large"))?;
    let end = start
        .checked_add(length)
        .ok_or_else(|| ElfError::new("virtual range overflows"))?;
    bytes
        .get(start..end)
        .ok_or_else(|| ElfError::new("virtual range is outside the file"))
}

fn read_virtual_string(
    bytes: &[u8],
    segments: &[Segment],
    base: u64,
    offset: u64,
) -> Result<String, ElfError> {
    let address = base
        .checked_add(offset)
        .ok_or_else(|| ElfError::new("string address overflows"))?;
    let segment = segments
        .iter()
        .find(|segment| {
            address >= segment.vaddr && address < segment.vaddr.saturating_add(segment.filesz)
        })
        .ok_or_else(|| ElfError::new("string table address is not in a load segment"))?;
    let file_offset = segment
        .file_offset
        .checked_add(address - segment.vaddr)
        .ok_or_else(|| ElfError::new("string file offset overflows"))?;
    let start = usize::try_from(file_offset)
        .map_err(|_| ElfError::new("string file offset is too large"))?;
    if start >= bytes.len() {
        return Err(ElfError::new("string starts outside the file"));
    }
    let limit = (start + MAX_STRING).min(bytes.len());
    let relative = bytes[start..limit]
        .iter()
        .position(|byte| *byte == 0)
        .ok_or_else(|| ElfError::new("string is unterminated or too long"))?;
    std::str::from_utf8(&bytes[start..start + relative])
        .map(str::to_owned)
        .map_err(|_| ElfError::new("string is not UTF-8"))
}

fn read_sce_imports(
    bytes: &[u8],
    segments: &[Segment],
    dynamic: &[DynamicEntry],
    strtab: Option<u64>,
) -> Result<Vec<SceImport>, ElfError> {
    let Some(strtab) = strtab else {
        return Ok(Vec::new());
    };
    let Some(symtab) = dynamic
        .iter()
        .find(|entry| entry.tag == DT_SYMTAB)
        .map(|entry| entry.value)
    else {
        return Ok(Vec::new());
    };
    let Some(hash) = dynamic
        .iter()
        .find(|entry| entry.tag == DT_HASH)
        .map(|entry| entry.value)
    else {
        return Ok(Vec::new());
    };
    let syment = dynamic
        .iter()
        .find(|entry| entry.tag == DT_SYMENT)
        .map(|entry| entry.value)
        .unwrap_or(24);
    if syment < 24 {
        return Err(ElfError::new("symbol entry is smaller than ELF64's"));
    }
    let count = read_virtual_u32(bytes, segments, hash, 4)? as usize;
    if count > 1_000_000 {
        return Err(ElfError::new(
            "symbol table is larger than the parser limit",
        ));
    }
    let mut imports = Vec::new();
    for index in 0..count {
        let entry = symtab
            .checked_add((index as u64).saturating_mul(syment))
            .ok_or_else(|| ElfError::new("symbol entry address overflows"))?;
        let name_offset = read_virtual_u32(bytes, segments, entry, 0)?;
        let section = read_virtual_u16(bytes, segments, entry, 6)?;
        if section != 0 || name_offset == 0 {
            continue;
        }
        let name = read_virtual_string(bytes, segments, strtab, u64::from(name_offset))?;
        if let Some(mut import) = parse_sce_import(&name) {
            import.symbol_index = index as u32;
            imports.push(import);
        }
    }
    Ok(imports)
}

fn read_virtual_u16(
    bytes: &[u8],
    segments: &[Segment],
    base: u64,
    offset: u64,
) -> Result<u16, ElfError> {
    let address = base
        .checked_add(offset)
        .ok_or_else(|| ElfError::new("read address overflows"))?;
    let data = read_virtual(bytes, segments, address, 2)?;
    Ok(u16::from_le_bytes([data[0], data[1]]))
}

fn read_virtual_u32(
    bytes: &[u8],
    segments: &[Segment],
    base: u64,
    offset: u64,
) -> Result<u32, ElfError> {
    let address = base
        .checked_add(offset)
        .ok_or_else(|| ElfError::new("read address overflows"))?;
    let data = read_virtual(bytes, segments, address, 4)?;
    Ok(u32::from_le_bytes([data[0], data[1], data[2], data[3]]))
}

fn parse_sce_import(name: &str) -> Option<SceImport> {
    let mut parts = name.split('#');
    let nid = parts.next()?.parse::<Nid>().ok()?;
    let library = parts.next()?;
    let module = parts.next()?;
    if parts.next().is_some() || !valid_import_code(library) || !valid_import_code(module) {
        return None;
    }
    Some(SceImport {
        symbol_index: 0,
        nid,
        library_code: library.to_owned(),
        module_code: module.to_owned(),
    })
}

fn read_relocations(
    bytes: &[u8],
    segments: &[Segment],
    dynamic: &[DynamicEntry],
) -> Result<Vec<Relocation>, ElfError> {
    let mut ranges = Vec::new();
    if let (Some(table), Some(size)) = (
        dynamic_value(dynamic, DT_JMPREL),
        dynamic_value(dynamic, DT_PLTRELSZ),
    ) {
        let rel = dynamic_value(dynamic, DT_PLTREL).unwrap_or(DT_RELA);
        if rel == DT_RELA {
            ranges.push((table, size));
        }
    }
    if let (Some(table), Some(size)) = (
        dynamic_value(dynamic, DT_RELA),
        dynamic_value(dynamic, DT_RELASZ),
    ) {
        if !ranges.iter().any(|(offset, _)| *offset == table) {
            ranges.push((table, size));
        }
    }
    let entry_size = dynamic_value(dynamic, DT_RELAENT).unwrap_or(24);
    if entry_size < 24 {
        return Err(ElfError::new("relocation entry is smaller than ELF64's"));
    }
    let mut relocations = Vec::new();
    for (table, size) in ranges {
        if size % entry_size != 0 {
            return Err(ElfError::new(
                "relocation table is not a whole number of entries",
            ));
        }
        let count = size / entry_size;
        if count > 1_000_000 {
            return Err(ElfError::new(
                "relocation table is larger than the parser limit",
            ));
        }
        for index in 0..count {
            let address = table
                .checked_add(index.saturating_mul(entry_size))
                .ok_or_else(|| ElfError::new("relocation address overflows"))?;
            let offset = read_virtual_u64(bytes, segments, address, 0)?;
            let info = read_virtual_u64(bytes, segments, address, 8)?;
            let addend = read_virtual_u64(bytes, segments, address, 16)? as i64;
            relocations.push(Relocation {
                offset,
                symbol_index: (info >> 32) as u32,
                kind: info as u32,
                addend,
            });
        }
    }
    Ok(relocations)
}

fn dynamic_value(dynamic: &[DynamicEntry], tag: u64) -> Option<u64> {
    dynamic
        .iter()
        .find(|entry| entry.tag == tag)
        .map(|entry| entry.value)
}

fn read_virtual_u64(
    bytes: &[u8],
    segments: &[Segment],
    base: u64,
    offset: u64,
) -> Result<u64, ElfError> {
    let address = base
        .checked_add(offset)
        .ok_or_else(|| ElfError::new("read address overflows"))?;
    let data = read_virtual(bytes, segments, address, 8)?;
    Ok(u64::from_le_bytes([
        data[0], data[1], data[2], data[3], data[4], data[5], data[6], data[7],
    ]))
}

fn valid_import_code(code: &str) -> bool {
    (1..=3).contains(&code.len())
        && code
            .bytes()
            .all(|byte| arcane_nid::ALPHABET.contains(&byte))
}

fn read_u16(bytes: &[u8], at: usize) -> Result<u16, ElfError> {
    let end = at
        .checked_add(2)
        .ok_or_else(|| ElfError::new("offset overflows"))?;
    let slice = bytes
        .get(at..end)
        .ok_or_else(|| ElfError::new("read outside the file"))?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(bytes: &[u8], at: usize) -> Result<u32, ElfError> {
    let end = at
        .checked_add(4)
        .ok_or_else(|| ElfError::new("offset overflows"))?;
    let slice = bytes
        .get(at..end)
        .ok_or_else(|| ElfError::new("read outside the file"))?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_u64(bytes: &[u8], at: usize) -> Result<u64, ElfError> {
    let end = at
        .checked_add(8)
        .ok_or_else(|| ElfError::new("offset overflows"))?;
    let slice = bytes
        .get(at..end)
        .ok_or_else(|| ElfError::new("read outside the file"))?;
    Ok(u64::from_le_bytes([
        slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(bytes: &mut [u8], at: usize, value: &[u8]) {
        bytes[at..at + value.len()].copy_from_slice(value);
    }

    fn synthetic() -> Vec<u8> {
        let mut bytes = vec![0_u8; 0x400];
        put(&mut bytes, 0, b"\x7fELF");
        bytes[4] = 2;
        bytes[5] = 1;
        bytes[6] = 1;
        put(&mut bytes, 16, &0xfe10_u16.to_le_bytes());
        put(&mut bytes, 18, &0x3e_u16.to_le_bytes());
        put(&mut bytes, 20, &1_u32.to_le_bytes());
        put(&mut bytes, 24, &0x1000_u64.to_le_bytes());
        put(&mut bytes, 32, &0x40_u64.to_le_bytes());
        put(&mut bytes, 52, &64_u16.to_le_bytes());
        put(&mut bytes, 54, &56_u16.to_le_bytes());
        put(&mut bytes, 56, &2_u16.to_le_bytes());

        // PT_LOAD: file 0x100..0x300, vaddr 0x1000..0x1200.
        let load = 0x40;
        put(&mut bytes, load, &PT_LOAD.to_le_bytes());
        put(&mut bytes, load + 8, &0x100_u64.to_le_bytes());
        put(&mut bytes, load + 16, &0x1000_u64.to_le_bytes());
        put(&mut bytes, load + 32, &0x200_u64.to_le_bytes());
        put(&mut bytes, load + 40, &0x200_u64.to_le_bytes());

        // PT_DYNAMIC: file 0x180..0x1c0, vaddr 0x1080.
        let dynamic = 0x78;
        put(&mut bytes, dynamic, &PT_DYNAMIC.to_le_bytes());
        put(&mut bytes, dynamic + 8, &0x180_u64.to_le_bytes());
        put(&mut bytes, dynamic + 16, &0x1080_u64.to_le_bytes());
        put(&mut bytes, dynamic + 32, &0x40_u64.to_le_bytes());
        put(&mut bytes, dynamic + 40, &0x40_u64.to_le_bytes());

        // Strings: "libkernel" at offset 0, "libSceAgc" at offset 10.
        put(&mut bytes, 0x110, b"libkernel\0");
        put(&mut bytes, 0x11a, b"libSceAgc\0");

        let entries = 0x180;
        let mut entry = |index: usize, tag: u64, value: u64| {
            put(&mut bytes, entries + index * 16, &tag.to_le_bytes());
            put(&mut bytes, entries + index * 16 + 8, &value.to_le_bytes());
        };
        entry(0, DT_STRTAB, 0x1010);
        entry(1, DT_NEEDED, 0);
        entry(2, DT_SCE_IMPORT_LIB_NAME, 10);
        entry(3, DT_NULL, 0);
        bytes
    }

    #[test]
    fn reads_the_header_and_program_headers() {
        let info = ElfInfo::parse(&synthetic()).expect("synthetic ELF");
        assert_eq!(info.e_type, 0xfe10);
        assert_eq!(info.machine, 0x3e);
        assert_eq!(info.entry, 0x1000);
        assert_eq!(info.program_headers.len(), 2);
        assert_eq!(info.program_headers[0].kind, PT_LOAD);
        assert_eq!(info.program_headers[1].kind, PT_DYNAMIC);
    }

    #[test]
    fn reads_needed_and_sce_import_libraries() {
        let info = ElfInfo::parse(&synthetic()).expect("synthetic ELF");
        assert_eq!(info.needed, ["libkernel"]);
        assert_eq!(info.sce_import_libraries, ["libSceAgc"]);
        assert!(info.sce_imports.is_empty());
    }

    #[test]
    fn reads_relocations() {
        let mut bytes = synthetic();
        put(&mut bytes, 0x40 + 32, &0x300_u64.to_le_bytes());
        put(&mut bytes, 0x40 + 40, &0x300_u64.to_le_bytes());
        put(&mut bytes, 0x78 + 32, &0xa0_u64.to_le_bytes());
        put(&mut bytes, 0x78 + 40, &0xa0_u64.to_le_bytes());
        // One null symbol and one undefined import symbol.
        put(&mut bytes, 0x240, &1_u32.to_le_bytes());
        put(&mut bytes, 0x244, &2_u32.to_le_bytes());
        put(&mut bytes, 0x250, &0_u32.to_le_bytes());
        put(&mut bytes, 0x268, &0x14_u32.to_le_bytes());
        bytes[0x26c] = 0x12;
        put(&mut bytes, 0x124, b"GtuZGmN-tKw#A#B\0");
        // ELF64_Rela at virtual 0x1280 (file 0x380): offset 0x1100, symbol 1, JUMP_SLOT.
        put(&mut bytes, 0x380, &0x1100_u64.to_le_bytes());
        put(&mut bytes, 0x388, &(1_u64 << 32 | 7).to_le_bytes());
        put(&mut bytes, 0x390, &0_u64.to_le_bytes());
        let dynamic = 0x180;
        let mut entry = |index: usize, tag: u64, value: u64| {
            put(&mut bytes, dynamic + index * 16, &tag.to_le_bytes());
            put(&mut bytes, dynamic + index * 16 + 8, &value.to_le_bytes());
        };
        entry(0, DT_STRTAB, 0x1010);
        entry(1, DT_NEEDED, 0);
        entry(2, DT_SCE_IMPORT_LIB_NAME, 10);
        entry(3, DT_HASH, 0x1140);
        entry(4, DT_SYMTAB, 0x1150);
        entry(5, DT_SYMENT, 24);
        entry(6, DT_JMPREL, 0x1280);
        entry(7, DT_PLTRELSZ, 24);
        entry(8, DT_PLTREL, DT_RELA);
        entry(9, DT_NULL, 0);

        let info = ElfInfo::parse(&bytes).expect("synthetic relocation ELF");
        assert_eq!(
            info.relocations,
            [Relocation {
                offset: 0x1100,
                symbol_index: 1,
                kind: R_X86_64_JUMP_SLOT,
                addend: 0,
            }]
        );
        assert_eq!(info.sce_imports.len(), 1);
        assert_eq!(info.sce_imports[0].symbol_index, 1);
    }

    #[test]
    fn reads_nid_level_sce_imports() {
        let mut bytes = synthetic();
        // Grow the load segment to cover the symbol and hash tables.
        put(&mut bytes, 0x40 + 32, &0x300_u64.to_le_bytes());
        put(&mut bytes, 0x40 + 40, &0x300_u64.to_le_bytes());
        // The dynamic segment now has seven entries instead of the original four.
        put(&mut bytes, 0x78 + 32, &0x70_u64.to_le_bytes());
        put(&mut bytes, 0x78 + 40, &0x70_u64.to_le_bytes());
        put(&mut bytes, 0x124, b"GtuZGmN-tKw#ABC#DEF\0");
        // ELF64_Sym: st_name = 0x14, st_info = 0x12, st_shndx = 0.
        put(&mut bytes, 0x250, &0x14_u32.to_le_bytes());
        bytes[0x254] = 0x12;
        // DT_HASH: one bucket and one symbol.
        put(&mut bytes, 0x240, &1_u32.to_le_bytes());
        put(&mut bytes, 0x244, &1_u32.to_le_bytes());
        let dynamic = 0x180;
        let mut entry = |index: usize, tag: u64, value: u64| {
            put(&mut bytes, dynamic + index * 16, &tag.to_le_bytes());
            put(&mut bytes, dynamic + index * 16 + 8, &value.to_le_bytes());
        };
        entry(0, DT_STRTAB, 0x1010);
        entry(1, DT_NEEDED, 0);
        entry(2, DT_SCE_IMPORT_LIB_NAME, 10);
        entry(3, DT_HASH, 0x1140);
        entry(4, DT_SYMTAB, 0x1150);
        entry(5, DT_SYMENT, 24);
        entry(6, DT_NULL, 0);

        let info = ElfInfo::parse(&bytes).expect("synthetic import ELF");
        assert_eq!(info.sce_imports.len(), 1);
        assert_eq!(info.sce_imports[0].nid.as_str(), "GtuZGmN-tKw");
        assert_eq!(info.sce_imports[0].symbol_index, 0);
        assert_eq!(info.sce_imports[0].library_code, "ABC");
        assert_eq!(info.sce_imports[0].module_code, "DEF");
    }

    #[test]
    fn rejects_non_elf_input() {
        assert!(ElfInfo::parse(b"not an elf")
            .unwrap_err()
            .to_string()
            .contains("ELF64"));
        let mut self_header = [0_u8; 32];
        self_header[..4].copy_from_slice(&0xeef5_1454_u32.to_le_bytes());
        assert!(looks_like_self(&self_header));
        assert!(ElfInfo::parse(&self_header)
            .unwrap_err()
            .to_string()
            .contains("SELF"));
    }

    #[test]
    fn rejects_truncated_tables() {
        let mut bytes = synthetic();
        bytes.truncate(0x100);
        assert!(ElfInfo::parse(&bytes).is_err());

        let mut partial = synthetic();
        // The PT_DYNAMIC header says 0x40 bytes; make it one byte short.
        put(&mut partial, 0x78 + 32, &0x3f_u64.to_le_bytes());
        assert!(ElfInfo::parse(&partial)
            .unwrap_err()
            .to_string()
            .contains("whole number"));
    }
}
