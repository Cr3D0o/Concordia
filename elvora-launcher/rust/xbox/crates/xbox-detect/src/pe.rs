//! A PE (Windows executable) reader: the modules and functions an executable imports.
//!
//! Layout: Microsoft PE/COFF specification, "MS-DOS stub" (3.1), "COFF header" (3.3), "Optional
//! header" (3.4), "Section table" (3.5) and "Import directory" (6.2). Every read is bounded by the
//! file's length; nothing is mapped, relocated or executed.

use binary_reader::{BinaryReader, ReadError};
use std::io::{Read, Seek};

/// More sections than any real image has; a larger count is treated as a broken header.
const MAX_SECTIONS: usize = 96;
/// Import descriptors listed in one table.
const MAX_DESCRIPTORS: usize = 4096;
/// Functions listed for one module.
const MAX_THUNKS: usize = 8192;
/// Total functions across every module. This bounds the scanner independently of the per-table
/// limit, since several descriptors can point at one large thunk table.
const MAX_TOTAL_IMPORTS: usize = 65_536;
/// Module and function names are short; a longer one is treated as unreadable.
const MAX_NAME: u64 = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    /// Section name, trimmed of trailing NUL bytes. It is not necessarily UTF-8.
    pub name: String,
    pub virtual_address: u32,
    pub virtual_size: u32,
    pub raw_pointer: u32,
    pub raw_size: u32,
    /// IMAGE_SCN_* flags: code, initialized data, writable, executable, and so on.
    pub characteristics: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    /// COFF machine number: 0x8664 is x86-64, 0x14C is x86.
    pub machine: u16,
    pub is_64_bit: bool,
    /// Preferred virtual base from the optional header.
    pub image_base: u64,
    /// Entry point as a relative virtual address.
    pub entry_rva: u32,
    /// Total in-memory image size declared by the optional header.
    pub size_of_image: u32,
    /// Size of the headers that precede the first section in memory.
    pub size_of_headers: u32,
    pub subsystem: u16,
    pub dll_characteristics: u16,
    /// TLS directory `(RVA, size)`, when present.
    pub tls_directory: Option<(u32, u32)>,
    /// Base relocation directory `(RVA, size)`, when present.
    pub relocation_directory: Option<(u32, u32)>,
    pub sections: Vec<Section>,
    /// Imported module names, in table order.
    pub imports: Vec<String>,
    /// Import table entries whose name could not be read.
    pub unreadable_imports: usize,
    /// Set when the import table was longer than [`MAX_DESCRIPTORS`].
    pub truncated_imports: bool,
}

/// What one imported module is asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleFunctions {
    pub module: String,
    /// Functions imported by name.
    pub names: Vec<String>,
    /// Functions imported by ordinal (only the ordinal is in the file).
    pub ordinals: usize,
    /// Lookup entries whose name could not be read.
    pub unreadable: usize,
    /// Set when the module's table was longer than [`MAX_THUNKS`].
    pub truncated: bool,
}

impl Image {
    pub fn is_x86_64(&self) -> bool {
        self.machine == 0x8664
    }
}

struct Descriptor {
    name: u32,
    lookup: u32,
    first_thunk: u32,
}

struct Parsed {
    machine: u16,
    is_64_bit: bool,
    image_base: u64,
    entry_rva: u32,
    size_of_image: u32,
    size_of_headers: u32,
    subsystem: u16,
    dll_characteristics: u16,
    tls_directory: Option<(u32, u32)>,
    relocation_directory: Option<(u32, u32)>,
    sections: Vec<Section>,
    descriptors: Vec<Descriptor>,
    unreadable: usize,
    truncated: bool,
}

fn read_directory<S: Read + Seek>(
    reader: &mut BinaryReader<S>,
    directories: u64,
    count: u32,
    index: u32,
) -> Result<Option<(u32, u32)>, ReadError> {
    if index >= count {
        return Ok(None);
    }
    let at = directories + u64::from(index) * 8;
    let address = reader.u32_le_at(at)?;
    let size = reader.u32_le_at(at + 4)?;
    Ok((address != 0 && size != 0).then_some((address, size)))
}

/// The file offset of an RVA, when it lies in a section's file-backed bytes.
fn rva_to_offset(sections: &[Section], rva: u32) -> Option<u64> {
    sections.iter().find_map(|section| {
        if rva >= section.virtual_address && (rva - section.virtual_address) < section.raw_size {
            Some(u64::from(section.raw_pointer) + u64::from(rva - section.virtual_address))
        } else {
            None
        }
    })
}

fn read_name<S: Read + Seek>(
    reader: &mut BinaryReader<S>,
    sections: &[Section],
    rva: u32,
) -> Option<String> {
    let section = sections.iter().find(|section| {
        rva >= section.virtual_address && rva - section.virtual_address < section.raw_size
    })?;
    let within = u64::from(rva - section.virtual_address);
    let section_left = u64::from(section.raw_size).checked_sub(within)?;
    let offset = rva_to_offset(sections, rva)?;
    let available = reader
        .len()
        .saturating_sub(offset)
        .min(MAX_NAME)
        .min(section_left);
    if available == 0 {
        return None;
    }
    let mut bytes = vec![0u8; available as usize];
    reader.read_exact_at(offset, &mut bytes).ok()?;
    let end = bytes.iter().position(|byte| *byte == 0)?;
    Some(String::from_utf8_lossy(&bytes[..end]).into_owned())
}

fn parse<S: Read + Seek>(reader: &mut BinaryReader<S>) -> Result<Option<Parsed>, ReadError> {
    if !reader.matches_at(0, b"MZ")? || !reader.contains(0x3C, 4) {
        return Ok(None);
    }
    let pe_offset = u64::from(reader.u32_le_at(0x3C)?);
    if !reader.matches_at(pe_offset, b"PE\0\0")? {
        return Ok(None);
    }
    let coff = pe_offset + 4;
    let machine = u16::from_le_bytes(reader.array_at(coff)?);
    let section_count = usize::from(u16::from_le_bytes(reader.array_at(coff + 2)?));
    let optional_size = u64::from(u16::from_le_bytes(reader.array_at(coff + 16)?));
    if section_count == 0 || section_count > MAX_SECTIONS {
        return Ok(None);
    }
    let optional = coff + 20;
    let magic = u16::from_le_bytes(reader.array_at(optional)?);
    let is_64_bit = match magic {
        0x20B => true,
        0x10B => false,
        _ => return Ok(None),
    };
    // PE32 with the x86-64 machine field is malformed: the loader would otherwise bind 8-byte
    // thunks and read a PE32+ data-directory layout from a 32-bit image.
    if machine == 0x8664 && !is_64_bit {
        return Ok(None);
    }
    let minimum_optional = if is_64_bit { 240 } else { 224 };
    if optional_size < minimum_optional {
        return Ok(None);
    }
    let directories = optional + if is_64_bit { 112 } else { 96 };
    let directory_count = reader.u32_le_at(directories - 4)?;
    if directory_count > 16 {
        return Ok(None);
    }
    let Some(directory_end) = directories.checked_add(u64::from(directory_count) * 8) else {
        return Ok(None);
    };
    let Some(optional_end) = optional.checked_add(optional_size) else {
        return Ok(None);
    };
    if directory_end > optional_end {
        return Ok(None);
    }
    let import = read_directory(reader, directories, directory_count, 1)?.unwrap_or((0, 0));
    let relocation_directory = read_directory(reader, directories, directory_count, 5)?;
    let tls_directory = read_directory(reader, directories, directory_count, 9)?;
    let image_base = if is_64_bit {
        u64::from_le_bytes(reader.array_at(optional + 24)?)
    } else {
        u64::from(reader.u32_le_at(optional + 28)?)
    };
    let entry_rva = reader.u32_le_at(optional + 16)?;
    let size_of_image = reader.u32_le_at(optional + 56)?;
    let size_of_headers = reader.u32_le_at(optional + 60)?;
    let subsystem = u16::from_le_bytes(reader.array_at(optional + 68)?);
    let dll_characteristics = u16::from_le_bytes(reader.array_at(optional + 70)?);

    let table = optional + optional_size;
    let mut sections = Vec::with_capacity(section_count);
    for index in 0..section_count {
        let at = table + index as u64 * 40;
        sections.push(Section {
            name: String::from_utf8_lossy(
                &reader
                    .array_at::<8>(at)?
                    .map(|byte| byte.to_ascii_lowercase()),
            )
            .trim_end_matches('\0')
            .to_owned(),
            virtual_size: reader.u32_le_at(at + 8)?,
            virtual_address: reader.u32_le_at(at + 12)?,
            raw_size: reader.u32_le_at(at + 16)?,
            raw_pointer: reader.u32_le_at(at + 20)?,
            characteristics: reader.u32_le_at(at + 36)?,
        });
    }

    let mut descriptors = Vec::new();
    let mut unreadable = 0;
    let mut truncated = false;
    if import.1 != 0 {
        if let Some(mut at) = rva_to_offset(&sections, import.0) {
            let section_left = sections
                .iter()
                .find(|section| {
                    import.0 >= section.virtual_address
                        && import.0 - section.virtual_address < section.raw_size
                })
                .map(|section| {
                    u64::from(section.raw_size) - u64::from(import.0 - section.virtual_address)
                })
                .unwrap_or(0);
            let limit =
                (u64::from(import.1).min(section_left) / 20).min(MAX_DESCRIPTORS as u64) as usize;
            let mut terminated = false;
            for _ in 0..limit {
                if !reader.contains(at, 20) {
                    truncated = true;
                    break;
                }
                let raw: [u8; 20] = reader.array_at(at)?;
                if raw.iter().all(|byte| *byte == 0) {
                    terminated = true;
                    break;
                }
                let lookup = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
                let name = u32::from_le_bytes([raw[12], raw[13], raw[14], raw[15]]);
                let first_thunk = u32::from_le_bytes([raw[16], raw[17], raw[18], raw[19]]);
                if read_name(reader, &sections, name).is_some() {
                    descriptors.push(Descriptor {
                        name,
                        lookup,
                        first_thunk,
                    });
                } else {
                    unreadable += 1;
                }
                let Some(next) = at.checked_add(20) else {
                    truncated = true;
                    break;
                };
                at = next;
            }
            if !terminated {
                truncated = true;
            }
        } else {
            truncated = true;
        }
    }

    Ok(Some(Parsed {
        machine,
        is_64_bit,
        image_base,
        entry_rva,
        size_of_image,
        size_of_headers,
        subsystem,
        dll_characteristics,
        tls_directory,
        relocation_directory,
        sections,
        descriptors,
        unreadable,
        truncated,
    }))
}

/// Reads the header and module list. `Ok(None)` when the file is not a PE image at all.
pub fn read<S: Read + Seek>(reader: &mut BinaryReader<S>) -> Result<Option<Image>, ReadError> {
    let Some(parsed) = parse(reader)? else {
        return Ok(None);
    };
    let mut imports = Vec::with_capacity(parsed.descriptors.len());
    for descriptor in &parsed.descriptors {
        // `parse` only keeps descriptors whose module name it could read.
        if let Some(name) = read_name(reader, &parsed.sections, descriptor.name) {
            imports.push(name);
        }
    }
    Ok(Some(Image {
        machine: parsed.machine,
        is_64_bit: parsed.is_64_bit,
        image_base: parsed.image_base,
        entry_rva: parsed.entry_rva,
        size_of_image: parsed.size_of_image,
        size_of_headers: parsed.size_of_headers,
        subsystem: parsed.subsystem,
        dll_characteristics: parsed.dll_characteristics,
        tls_directory: parsed.tls_directory,
        relocation_directory: parsed.relocation_directory,
        sections: parsed.sections,
        imports,
        unreadable_imports: parsed.unreadable,
        truncated_imports: parsed.truncated,
    }))
}

/// Reads what each imported module is asked for. `Ok(None)` when the file is not a PE image.
///
/// An import is either a name (a lookup entry pointing at a hint/name record) or an ordinal (the
/// high bit of the entry set, the low 16 bits carrying the number).
pub fn functions<S: Read + Seek>(
    reader: &mut BinaryReader<S>,
) -> Result<Option<Vec<ModuleFunctions>>, ReadError> {
    let Some(parsed) = parse(reader)? else {
        return Ok(None);
    };
    let entry_size = if parsed.is_64_bit { 8 } else { 4 };
    let ordinal_bit = if parsed.is_64_bit {
        0x8000_0000_0000_0000u64
    } else {
        0x8000_0000u64
    };
    let mut modules = Vec::with_capacity(parsed.descriptors.len());
    let mut total = 0_usize;
    for descriptor in &parsed.descriptors {
        let Some(module) = read_name(reader, &parsed.sections, descriptor.name) else {
            continue;
        };
        let mut names = Vec::new();
        let mut ordinals = 0;
        let mut unreadable = 0;
        let mut truncated = false;
        let thunks = if descriptor.lookup != 0 {
            descriptor.lookup
        } else {
            descriptor.first_thunk
        };
        if let Some(mut at) = rva_to_offset(&parsed.sections, thunks) {
            let section_left = parsed
                .sections
                .iter()
                .find(|section| {
                    thunks >= section.virtual_address
                        && thunks - section.virtual_address < section.raw_size
                })
                .map(|section| {
                    u64::from(section.raw_size) - u64::from(thunks - section.virtual_address)
                })
                .unwrap_or(0);
            let limit = (section_left / entry_size).min(MAX_THUNKS as u64) as usize;
            let mut terminated = false;
            for _ in 0..limit {
                if !reader.contains(at, entry_size) {
                    truncated = true;
                    break;
                }
                let value = if parsed.is_64_bit {
                    u64::from_le_bytes(reader.array_at(at)?)
                } else {
                    u64::from(reader.u32_le_at(at)?)
                };
                if value == 0 {
                    terminated = true;
                    break;
                }
                if total >= MAX_TOTAL_IMPORTS {
                    truncated = true;
                    break;
                }
                total += 1;
                if value & ordinal_bit != 0 {
                    ordinals += 1;
                } else if let Ok(name_rva) = u32::try_from(value & 0x7fff_ffff) {
                    // A hint/name record starts with a 16-bit hint; the name follows it.
                    match name_rva
                        .checked_add(2)
                        .and_then(|rva| read_name(reader, &parsed.sections, rva))
                    {
                        Some(name) => names.push(name),
                        None => unreadable += 1,
                    }
                } else {
                    unreadable += 1;
                }
                let Some(next) = at.checked_add(entry_size) else {
                    truncated = true;
                    break;
                };
                at = next;
            }
            if !terminated {
                truncated = true;
            }
        }
        modules.push(ModuleFunctions {
            module,
            names,
            ordinals,
            unreadable,
            truncated,
        });
    }
    Ok(Some(modules))
}

/// Reads an image from bytes that are already in memory. This avoids opening and reading the
/// same executable twice when the loader has already loaded the file for mapping.
pub fn read_bytes(bytes: &[u8]) -> Result<Option<Image>, ReadError> {
    let mut reader = BinaryReader::new(std::io::Cursor::new(bytes))?;
    read(&mut reader)
}

/// Opens `path` read-only and reads its image. `Ok(None)` when it is not a PE image.
pub fn read_path(path: &std::path::Path) -> Result<Option<Image>, ReadError> {
    let mut reader = BinaryReader::open(path)?;
    read(&mut reader)
}

/// Opens `path` read-only and reads what it imports. `Ok(None)` when it is not a PE image.
pub fn functions_path(path: &std::path::Path) -> Result<Option<Vec<ModuleFunctions>>, ReadError> {
    let mut reader = BinaryReader::open(path)?;
    functions(&mut reader)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Cursor;

    /// A minimal x86-64 PE: one `.idata` section, one import per module name, one function per
    /// module plus an ordinal entry for the first module.
    pub(crate) fn synthetic_pe(imports: &[&str]) -> Vec<u8> {
        let mut bytes = vec![0u8; 0x1000];
        bytes[0..2].copy_from_slice(b"MZ");
        bytes[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        let pe = 0x80;
        bytes[pe..pe + 4].copy_from_slice(b"PE\0\0");
        bytes[pe + 4..pe + 6].copy_from_slice(&0x8664u16.to_le_bytes());
        bytes[pe + 6..pe + 8].copy_from_slice(&1u16.to_le_bytes());
        bytes[pe + 20..pe + 22].copy_from_slice(&240u16.to_le_bytes());
        let optional = pe + 24;
        bytes[optional..optional + 2].copy_from_slice(&0x20Bu16.to_le_bytes());
        bytes[optional + 16..optional + 20].copy_from_slice(&0x1000u32.to_le_bytes());
        bytes[optional + 24..optional + 32].copy_from_slice(&0x1_4000_0000u64.to_le_bytes());
        bytes[optional + 56..optional + 60].copy_from_slice(&0x1800u32.to_le_bytes());
        bytes[optional + 60..optional + 64].copy_from_slice(&0x200u32.to_le_bytes());
        bytes[optional + 68..optional + 70].copy_from_slice(&3u16.to_le_bytes());
        bytes[optional + 70..optional + 72].copy_from_slice(&0x8160u16.to_le_bytes());
        bytes[optional + 108..optional + 112].copy_from_slice(&16u32.to_le_bytes());
        bytes[optional + 120..optional + 124].copy_from_slice(&0x1000u32.to_le_bytes());
        bytes[optional + 124..optional + 128].copy_from_slice(&0x100u32.to_le_bytes());
        let section = optional + 240;
        bytes[section..section + 6].copy_from_slice(b".idata");
        bytes[section + 8..section + 12].copy_from_slice(&0x800u32.to_le_bytes());
        bytes[section + 12..section + 16].copy_from_slice(&0x1000u32.to_le_bytes());
        bytes[section + 16..section + 20].copy_from_slice(&0x800u32.to_le_bytes());
        bytes[section + 20..section + 24].copy_from_slice(&0x200u32.to_le_bytes());
        bytes[section + 36..section + 40].copy_from_slice(&0x4000_0040u32.to_le_bytes());
        // Layout: descriptors at RVA 0x1000 (file 0x200), module names at RVA 0x1100 (file 0x300),
        // lookup tables at RVA 0x1300 (file 0x500), hint/name records at RVA 0x1500 (file 0x700).
        let mut descriptor = 0x200;
        let mut module_name = 0x300;
        let mut lookup = 0x500;
        let mut hint_name = 0x700;
        for (index, name) in imports.iter().enumerate() {
            bytes[descriptor..descriptor + 4]
                .copy_from_slice(&(0x1300u32 + lookup as u32 - 0x500).to_le_bytes());
            bytes[descriptor + 12..descriptor + 16]
                .copy_from_slice(&(0x1000u32 + module_name as u32 - 0x200).to_le_bytes());
            bytes[module_name..module_name + name.len()].copy_from_slice(name.as_bytes());
            // One function by name, then a terminator; the first module also has an ordinal.
            let first_name = hint_name;
            bytes[hint_name + 2..hint_name + 9].copy_from_slice(b"CreateX");
            bytes[lookup..lookup + 8]
                .copy_from_slice(&(0x1000u64 + first_name as u64 - 0x200).to_le_bytes());
            hint_name += 0x20;
            lookup += 8;
            if index == 0 {
                bytes[lookup..lookup + 8]
                    .copy_from_slice(&(0x8000_0000_0000_0005u64).to_le_bytes());
                lookup += 8;
            }
            descriptor += 20;
            module_name += 0x20;
            lookup += 8;
        }
        bytes
    }

    fn read_bytes(bytes: &[u8]) -> Option<Image> {
        let mut reader = BinaryReader::new(Cursor::new(bytes.to_vec())).unwrap();
        read(&mut reader).unwrap()
    }

    fn functions_of(bytes: &[u8]) -> Vec<ModuleFunctions> {
        let mut reader = BinaryReader::new(Cursor::new(bytes.to_vec())).unwrap();
        functions(&mut reader).unwrap().unwrap()
    }

    #[test]
    fn public_read_bytes_parses_an_in_memory_image() {
        let bytes = synthetic_pe(&["kernel32.dll"]);
        let image = super::read_bytes(&bytes)
            .expect("parse")
            .expect("a PE image");
        assert!(image.is_x86_64());
        assert_eq!(image.entry_rva, 0x1000);
        assert_eq!(image.imports, ["kernel32.dll"]);
    }

    #[test]
    fn reads_the_header_and_the_imported_modules() {
        let bytes = synthetic_pe(&["d3d12_xs.dll", "KERNEL32.dll"]);
        let image = read_bytes(&bytes).expect("a PE image");
        assert!(image.is_64_bit);
        assert!(image.is_x86_64());
        assert_eq!(image.image_base, 0x1_4000_0000);
        assert_eq!(image.entry_rva, 0x1000);
        assert_eq!(image.size_of_image, 0x1800);
        assert_eq!(image.size_of_headers, 0x200);
        assert_eq!(image.subsystem, 3);
        assert_eq!(image.dll_characteristics, 0x8160);
        assert_eq!(image.relocation_directory, None);
        assert_eq!(image.tls_directory, None);
        assert_eq!(image.sections.len(), 1);
        assert_eq!(image.sections[0].characteristics, 0x4000_0040);
        assert_eq!(image.imports, ["d3d12_xs.dll", "KERNEL32.dll"]);
        assert_eq!(image.unreadable_imports, 0);
    }

    #[test]
    fn reads_imported_function_names_and_ordinals() {
        let bytes = synthetic_pe(&["d3d12_xs.dll", "KERNEL32.dll"]);
        let modules = functions_of(&bytes);
        assert_eq!(modules.len(), 2);
        assert_eq!(modules[0].module, "d3d12_xs.dll");
        assert_eq!(modules[0].names, ["CreateX"]);
        assert_eq!(modules[0].ordinals, 1);
        assert_eq!(modules[1].names, ["CreateX"]);
        assert_eq!(modules[1].ordinals, 0);
    }

    #[test]
    fn a_file_that_is_not_a_pe_is_none() {
        assert!(read_bytes(b"MZ").is_none());
        assert!(read_bytes(b"PK\x03\x04").is_none());
        assert!(read_bytes(&[]).is_none());
    }

    #[test]
    fn rejects_a_pe32_header_that_claims_the_x86_64_machine() {
        let mut bytes = synthetic_pe(&["KERNEL32.dll"]);
        bytes[0x98..0x9A].copy_from_slice(&0x10Bu16.to_le_bytes());
        assert!(read_bytes(&bytes).is_none());
    }

    #[test]
    fn rejects_a_truncated_optional_header() {
        let mut bytes = synthetic_pe(&["KERNEL32.dll"]);
        bytes[0x94..0x96].copy_from_slice(&0u16.to_le_bytes());
        assert!(read_bytes(&bytes).is_none());
    }

    #[test]
    fn a_thunk_with_an_overflowing_name_rva_is_unreadable_not_a_panic() {
        let mut bytes = synthetic_pe(&["KERNEL32.dll"]);
        bytes[0x500..0x508].copy_from_slice(&0xffff_ffffu64.to_le_bytes());
        let modules = functions_of(&bytes);
        assert_eq!(modules.len(), 1);
        assert_eq!(modules[0].unreadable, 1);
    }

    #[test]
    fn a_short_import_directory_is_marked_truncated() {
        let mut bytes = synthetic_pe(&["KERNEL32.dll", "USER32.dll"]);
        bytes[0x114..0x118].copy_from_slice(&20u32.to_le_bytes());
        let image = read_bytes(&bytes).expect("a PE image");
        assert_eq!(image.imports, ["KERNEL32.dll"]);
        assert!(image.truncated_imports);
    }

    #[test]
    fn a_name_outside_any_section_counts_as_unreadable() {
        let mut bytes = synthetic_pe(&["KERNEL32.dll"]);
        // Point the first descriptor's name at an RVA no section covers.
        bytes[0x200 + 12..0x200 + 16].copy_from_slice(&0x9000u32.to_le_bytes());
        let image = read_bytes(&bytes).expect("a PE image");
        assert!(image.imports.is_empty());
        assert_eq!(image.unreadable_imports, 1);
    }
}
