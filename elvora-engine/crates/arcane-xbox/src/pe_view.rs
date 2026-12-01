//! A bounded view of the PE bytes shared by the loader's subsystems.
//!
//! Every access is checked against the section table and the file's own length, so a malformed
//! image produces `None` instead of reading outside the file or panicking.

use xbox_detect::pe;

pub struct PeView<'a> {
    pub bytes: &'a [u8],
    pub image: &'a pe::Image,
}

impl<'a> PeView<'a> {
    pub fn new(bytes: &'a [u8], image: &'a pe::Image) -> Self {
        Self { bytes, image }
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

    pub fn slice(&self, offset: usize, len: usize) -> Option<&'a [u8]> {
        offset
            .checked_add(len)
            .filter(|end| *end <= self.bytes.len())
            .map(|end| &self.bytes[offset..end])
    }

    pub fn u16(&self, rva: u32) -> Option<u16> {
        let offset = self.offset(rva)?;
        let bytes = self.slice(offset, 2)?;
        Some(u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    pub fn u32(&self, rva: u32) -> Option<u32> {
        let offset = self.offset(rva)?;
        let bytes = self.slice(offset, 4)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    }

    pub fn u64(&self, rva: u32) -> Option<u64> {
        let offset = self.offset(rva)?;
        let bytes = self.slice(offset, 8)?;
        Some(u64::from_le_bytes(bytes.try_into().ok()?))
    }

    /// A NUL-terminated name at an RVA, at most `max` bytes, decoded lossily.
    pub fn name_at(&self, rva: u32, max: usize) -> Option<String> {
        let offset = self.offset(rva)?;
        self.cstring(offset, max)
    }

    pub fn cstring(&self, offset: usize, max: usize) -> Option<String> {
        let bytes = self.slice(offset, max)?;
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

    fn directory(&self, index: u32) -> Option<(u32, u32)> {
        // The DOS and optional headers are not inside a section, so they are read by raw file
        // offset rather than through the RVA mapping.
        let dos = u32::from_le_bytes(self.slice(0x3C, 4)?.try_into().ok()?) as usize;
        let pe = self.slice(dos, 4)?;
        if pe != b"PE\0\0" {
            return None;
        }
        let optional = dos + 24;
        let count = u32::from_le_bytes(self.slice(optional + 108, 4)?.try_into().ok()?);
        if index >= count {
            return None;
        }
        let at = optional + 112 + index as usize * 8;
        let bytes = self.slice(at, 8)?;
        let rva = u32::from_le_bytes(bytes[..4].try_into().ok()?);
        let size = u32::from_le_bytes(bytes[4..].try_into().ok()?);
        (rva != 0 && size != 0).then_some((rva, size))
    }
}
