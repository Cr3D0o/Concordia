//! A bounded view of the PE bytes shared by the loader's subsystems.
//!
//! Every access is checked against the section table and the file's own length, so a malformed
//! image produces `None` instead of reading outside the file or panicking. Multi-byte fields are
//! required to fit wholly inside one section: a relocation header, import descriptor, thunk or TLS
//! template that begins near a section's raw end must not consume the next section's bytes.

use xbox_detect::pe;

pub struct PeView<'a> {
    pub bytes: &'a [u8],
    pub image: &'a pe::Image,
}

impl<'a> PeView<'a> {
    pub fn new(bytes: &'a [u8], image: &'a pe::Image) -> Self {
        Self { bytes, image }
    }

    /// The in-memory extent of a section. This is the same rule the memory planner uses:
    /// `VirtualSize` describes the image, and `SizeOfRawData` is the fallback for a section whose
    /// virtual size is zero.
    fn section_extent(section: &pe::Section) -> u64 {
        u64::from(if section.virtual_size == 0 {
            section.raw_size
        } else {
            section.virtual_size
        })
    }

    /// The file offset of an RVA inside a section's file-backed bytes.
    pub fn offset(&self, rva: u32) -> Option<usize> {
        self.image.sections.iter().find_map(|section| {
            if rva >= section.virtual_address && rva - section.virtual_address < section.raw_size {
                let offset =
                    section.raw_pointer as usize + (rva - section.virtual_address) as usize;
                (offset < self.bytes.len()).then_some(offset)
            } else {
                None
            }
        })
    }

    /// A file-backed range at `offset`, bounded by the file.
    pub fn slice(&self, offset: usize, len: usize) -> Option<&'a [u8]> {
        offset
            .checked_add(len)
            .filter(|end| *end <= self.bytes.len())
            .map(|end| &self.bytes[offset..end])
    }

    /// A complete range of `len` bytes at `rva`, wholly inside one section's file-backed bytes.
    pub fn range(&self, rva: u32, len: usize) -> Option<&'a [u8]> {
        if len == 0 {
            return Some(&[]);
        }
        let len = u64::try_from(len).ok()?;
        self.image.sections.iter().find_map(|section| {
            if rva < section.virtual_address {
                return None;
            }
            let within = u64::from(rva - section.virtual_address);
            let end = within.checked_add(len)?;
            if end > u64::from(section.raw_size) {
                return None;
            }
            let file = u64::from(section.raw_pointer).checked_add(within)?;
            let file_end = file.checked_add(len)?;
            if file_end > self.bytes.len() as u64 {
                return None;
            }
            Some(&self.bytes[file as usize..file_end as usize])
        })
    }

    /// Bytes available from `rva` to the end of its section's raw data, capped at `max` and at the
    /// end of the file. Used for NUL-terminated names, which are valid even near EOF.
    pub fn available(&self, rva: u32, max: usize) -> Option<&'a [u8]> {
        let section = self.image.sections.iter().find(|section| {
            rva >= section.virtual_address && rva - section.virtual_address < section.raw_size
        })?;
        let within = u64::from(rva - section.virtual_address);
        let section_left = u64::from(section.raw_size).checked_sub(within)?;
        let file = u64::from(section.raw_pointer).checked_add(within)?;
        let file_left = (self.bytes.len() as u64).checked_sub(file)?;
        let available = section_left.min(file_left).min(max as u64);
        usize::try_from(available)
            .ok()
            .map(|length| &self.bytes[file as usize..file as usize + length])
    }

    /// Whether `[rva, rva + len)` lies wholly inside one section's in-memory extent and the
    /// declared image.
    pub fn image_range(&self, rva: u32, len: usize) -> bool {
        let Ok(len) = u64::try_from(len) else {
            return false;
        };
        let start = u64::from(rva);
        let Some(end) = start.checked_add(len) else {
            return false;
        };
        if end > u64::from(self.image.size_of_image) {
            return false;
        }
        self.image.sections.iter().any(|section| {
            let section_start = u64::from(section.virtual_address);
            let Some(section_end) = section_start.checked_add(Self::section_extent(section)) else {
                return false;
            };
            start >= section_start && end <= section_end
        })
    }

    /// Whether a range is in a section that is not executable. The PE loader writes the IAT
    /// before applying final protections, so a read-only `.rdata` IAT is valid; writing it into
    /// code is not.
    pub fn patchable_image_range(&self, rva: u32, len: usize) -> bool {
        self.image_range(rva, len)
            && self.image.sections.iter().any(|section| {
                let start = u64::from(section.virtual_address);
                let extent = Self::section_extent(section);
                let end = start.saturating_add(extent);
                u64::from(rva) >= start
                    && u64::from(rva)
                        .checked_add(len as u64)
                        .is_some_and(|target| target <= end)
                    && section.characteristics & 0x2000_0000 == 0
            })
    }

    /// Whether a range lies in a section whose final protection is writable and non-executable.
    pub fn writable_image_range(&self, rva: u32, len: usize) -> bool {
        const MEM_WRITE: u32 = 0x8000_0000;
        const MEM_EXECUTE: u32 = 0x2000_0000;
        self.image_range(rva, len)
            && self.image.sections.iter().any(|section| {
                let start = u64::from(section.virtual_address);
                let extent = Self::section_extent(section);
                let end = start.saturating_add(extent);
                u64::from(rva) >= start
                    && u64::from(rva)
                        .checked_add(len as u64)
                        .is_some_and(|target| target <= end)
                    && section.characteristics & MEM_WRITE != 0
                    && section.characteristics & MEM_EXECUTE == 0
            })
    }

    /// Whether a range lies in an executable section.
    pub fn executable_image_range(&self, rva: u32, len: usize) -> bool {
        const MEM_EXECUTE: u32 = 0x2000_0000;
        self.image_range(rva, len)
            && self.image.sections.iter().any(|section| {
                let start = u64::from(section.virtual_address);
                let extent = Self::section_extent(section);
                let end = start.saturating_add(extent);
                u64::from(rva) >= start
                    && u64::from(rva)
                        .checked_add(len as u64)
                        .is_some_and(|target| target <= end)
                    && section.characteristics & MEM_EXECUTE != 0
            })
    }

    pub fn u16(&self, rva: u32) -> Option<u16> {
        let bytes = self.range(rva, 2)?;
        Some(u16::from_le_bytes(bytes.try_into().ok()?))
    }

    pub fn u32(&self, rva: u32) -> Option<u32> {
        let bytes = self.range(rva, 4)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    }

    pub fn u64(&self, rva: u32) -> Option<u64> {
        let bytes = self.range(rva, 8)?;
        Some(u64::from_le_bytes(bytes.try_into().ok()?))
    }

    /// A NUL-terminated name at an RVA, at most `max` bytes, decoded lossily.
    pub fn name_at(&self, rva: u32, max: usize) -> Option<String> {
        let bytes = self.available(rva, max)?;
        self.cstring_bytes(bytes)
    }

    pub fn cstring(&self, offset: usize, max: usize) -> Option<String> {
        let remaining = self.bytes.len().checked_sub(offset)?;
        let length = remaining.min(max);
        self.cstring_bytes(&self.bytes[offset..offset + length])
    }

    fn cstring_bytes(&self, bytes: &[u8]) -> Option<String> {
        let end = bytes.iter().position(|byte| *byte == 0)?;
        if end == 0 {
            return None;
        }
        Some(String::from_utf8_lossy(&bytes[..end]).into_owned())
    }

    /// The import directory `(RVA, size)` from the optional header.
    pub fn import_directory(&self) -> Option<(u32, u32)> {
        self.directory(1)
    }

    /// The export directory `(RVA, size)` from the optional header.
    pub fn export_directory(&self) -> Option<(u32, u32)> {
        self.directory(0)
    }

    /// The COFF `Characteristics` word at the raw file offset, outside any section.
    ///
    /// `IMAGE_FILE_DLL` (0x2000) lives here. It is read directly rather than through the section
    /// map because the headers are not part of any section.
    pub fn file_characteristics(&self) -> Option<u16> {
        let dos = u32::from_le_bytes(self.slice(0x3C, 4)?.try_into().ok()?) as usize;
        if self.slice(dos, 4)? != b"PE\0\0" {
            return None;
        }
        let bytes = self.slice(dos.checked_add(4)?.checked_add(18)?, 2)?;
        Some(u16::from_le_bytes(bytes.try_into().ok()?))
    }

    fn directory(&self, index: u32) -> Option<(u32, u32)> {
        // The DOS and optional headers are not inside a section, so they are read by raw file
        // offset rather than through the RVA mapping. Validate the optional-header extent before
        // trusting the data-directory count or its table.
        let dos = u32::from_le_bytes(self.slice(0x3C, 4)?.try_into().ok()?) as usize;
        let pe = self.slice(dos, 4)?;
        if pe != b"PE\0\0" {
            return None;
        }
        let optional = dos.checked_add(24)?;
        let optional_size =
            u16::from_le_bytes(self.slice(dos.checked_add(20)?, 2)?.try_into().ok()?) as usize;
        let magic = u16::from_le_bytes(self.slice(optional, 2)?.try_into().ok()?);
        let directories = match magic {
            0x20B if optional_size >= 240 => optional.checked_add(112)?,
            0x10B if optional_size >= 224 => optional.checked_add(96)?,
            _ => return None,
        };
        let optional_end = optional.checked_add(optional_size)?;
        let count = u32::from_le_bytes(
            self.slice(directories.checked_sub(4)?, 4)?
                .try_into()
                .ok()?,
        );
        if count > 16 || index >= count {
            return None;
        }
        let table_end = directories.checked_add((count as usize).checked_mul(8)?)?;
        if table_end > optional_end {
            return None;
        }
        let at = directories.checked_add(index as usize * 8)?;
        let bytes = self.slice(at, 8)?;
        let rva = u32::from_le_bytes(bytes[..4].try_into().ok()?);
        let size = u32::from_le_bytes(bytes[4..].try_into().ok()?);
        (rva != 0 && size != 0).then_some((rva, size))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: u64 = 0x1_4000_0000;

    fn image() -> pe::Image {
        pe::Image {
            machine: 0x8664,
            is_64_bit: true,
            image_base: BASE,
            entry_rva: 0x1000,
            size_of_image: 0x3000,
            size_of_headers: 0x200,
            subsystem: 3,
            dll_characteristics: 0,
            tls_directory: None,
            relocation_directory: None,
            sections: vec![
                pe::Section {
                    name: ".text".to_owned(),
                    virtual_address: 0x1000,
                    virtual_size: 0x100,
                    raw_pointer: 0x200,
                    raw_size: 0x100,
                    characteristics: 0x6000_0020,
                },
                pe::Section {
                    name: ".data".to_owned(),
                    virtual_address: 0x2000,
                    virtual_size: 0x100,
                    raw_pointer: 0x300,
                    raw_size: 0x100,
                    characteristics: 0xC000_0040,
                },
            ],
            imports: Vec::new(),
            unreadable_imports: 0,
            truncated_imports: false,
        }
    }

    #[test]
    fn multi_byte_reads_do_not_cross_a_section_boundary() {
        let image = image();
        let bytes = vec![0xAA; 0x400];
        let view = PeView::new(&bytes, &image);
        assert!(view.u32(0x10fd).is_none(), "a u32 at the raw end crosses");
        assert!(view.u64(0x20f9).is_none(), "a u64 at the raw end crosses");
        assert!(view.u32(0x20fc).is_some(), "the last complete u32 is valid");
    }

    #[test]
    fn image_range_requires_the_whole_range_in_one_section() {
        let image = image();
        let bytes = vec![0; 0x400];
        let view = PeView::new(&bytes, &image);
        assert!(view.image_range(0x2080, 0x80));
        assert!(!view.image_range(0x20f0, 0x20));
        assert!(!view.image_range(0x2ff0, 0x20));
        assert!(view.writable_image_range(0x2000, 8));
        assert!(!view.writable_image_range(0x1000, 8));
        assert!(view.executable_image_range(0x1000, 8));
        assert!(view.patchable_image_range(0x2000, 8));
        assert!(!view.patchable_image_range(0x1000, 8));
    }

    #[test]
    fn a_short_name_at_the_end_of_the_file_is_readable() {
        let image = image();
        let mut bytes = vec![0u8; 0x380];
        bytes[0x37A..0x380].copy_from_slice(b"a.dll\0");
        let view = PeView::new(&bytes, &image);
        assert_eq!(view.name_at(0x207A, 256).as_deref(), Some("a.dll"));
    }

    #[test]
    fn a_name_cannot_run_into_the_next_section() {
        let image = image();
        let mut bytes = vec![0u8; 0x400];
        bytes[0x2F8..0x300].copy_from_slice(b"aaaaaaaa");
        bytes[0x300..0x308].copy_from_slice(b"def.dll\0");
        let view = PeView::new(&bytes, &image);
        assert!(view.name_at(0x20F8, 256).is_none());
    }
}
