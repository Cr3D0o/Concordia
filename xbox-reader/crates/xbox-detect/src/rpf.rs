//! Rockstar RPF9 archives (GTA VI): the plaintext header and the payload span.
//!
//! The layout comes from measurements published for this package (see `docs/research.md`): a
//! 64-byte header, table 1 from 0x40 to the split offset, table 2 from the split to the payload
//! start, a payload of zlib streams and other stored files, and a trailer at the end of the file.
//! Both tables are enciphered, so names, extents and the directory tree cannot be read from them.
//! This reader decodes the header only; it never decrypts, guesses a key or writes.

use binary_reader::{BinaryReader, ReadError};
use std::io::{Read, Seek};

/// The header is 64 bytes; the tables start right after it.
pub const HEADER_LEN: u64 = 0x40;

/// The 16 bytes at 0x40 are identical in every measured archive; a hash or a fixed marker.
pub const SENTINEL: [u8; 16] = [
    0x5f, 0x08, 0xda, 0xab, 0xec, 0xbd, 0xd4, 0x02, 0x58, 0xc3, 0x51, 0x68, 0x07, 0x02, 0x4c, 0x24,
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    /// Length of the file the header was read from; checks and the trailer use it.
    pub file_length: u64,
    /// Payload start: the end of table 2, and the first byte that is not table.
    pub header_length: u32,
    /// End of table 1 and start of table 2.
    pub split_offset: u32,
    /// The last `trailer_size` bytes of the file are not payload.
    pub trailer_size: u32,
    pub archive_id: u64,
    /// `(generation << 16) | 0x7A00` in every measured header.
    pub generation_word: u32,
    pub generation_constant: u32,
    /// Two 16-bit values; the high half selects table 2's record layout.
    pub version: u32,
    /// Records declared for table 2 when the version's high half is 1.
    pub declared_count: u32,
    pub key_id: u32,
    /// Low byte 1 selects 9-byte records, 2 selects 10-byte records.
    pub flags: u32,
    pub generation_tag: u32,
    /// The 16 bytes at 0x40 and 0x50; `None` when the file ends before them.
    pub sentinel: Option<[u8; 16]>,
    pub tag: Option<[u8; 16]>,
}

impl Header {
    pub fn generation(&self) -> u16 {
        (self.generation_word >> 16) as u16
    }

    pub fn version_high(&self) -> u16 {
        (self.version >> 16) as u16
    }

    pub fn version_low(&self) -> u16 {
        self.version as u16
    }

    /// Table 2's record width, when the flags select one of the two measured widths.
    pub fn stride(&self) -> Option<u8> {
        match self.flags & 0xFF {
            1 => Some(9),
            2 => Some(10),
            _ => None,
        }
    }

    pub fn table1_length(&self) -> u64 {
        u64::from(self.split_offset.saturating_sub(HEADER_LEN as u32))
    }

    pub fn table2_length(&self) -> u64 {
        u64::from(self.header_length.saturating_sub(self.split_offset))
    }

    pub fn payload_start(&self) -> u64 {
        u64::from(self.header_length)
    }

    /// The first byte of the trailer, or the end of the file when the trailer size is impossible.
    pub fn payload_end(&self) -> u64 {
        let trailer = u64::from(self.trailer_size);
        match self.file_length.checked_sub(trailer) {
            Some(end) if end >= self.payload_start() => end,
            _ => self.file_length,
        }
    }

    pub fn payload_length(&self) -> u64 {
        self.payload_end().saturating_sub(self.payload_start())
    }

    /// The length table 2 should have for its declared count, when the version selects that layout.
    pub fn expected_table2_length(&self) -> Option<u64> {
        if self.version_high() != 1 {
            return None;
        }
        let stride = u64::from(self.stride()?);
        Some((stride * u64::from(self.declared_count)).div_ceil(16) * 16)
    }

    /// The structural rules a measured header follows. Every check is a fact about the header.
    pub fn checks(&self) -> Vec<(&'static str, bool)> {
        let header_length = u64::from(self.header_length);
        let mut checks = vec![
            (
                "payload start is 16-byte aligned, at least 64 bytes and inside the file",
                header_length >= HEADER_LEN
                    && header_length % 16 == 0
                    && header_length <= self.file_length,
            ),
            (
                "the split offset lies between 0x40 and the payload start",
                self.split_offset >= HEADER_LEN as u32 && self.split_offset <= self.header_length,
            ),
            (
                "both table lengths are multiples of 16",
                self.table1_length() % 16 == 0 && self.table2_length() % 16 == 0,
            ),
            (
                "the flags select a 9- or 10-byte record",
                self.stride().is_some(),
            ),
            (
                "the trailer is 16-byte aligned and fits in the file",
                self.trailer_size % 16 == 0 && u64::from(self.trailer_size) <= self.file_length,
            ),
            (
                "the generation word ends in 0x7A00",
                self.generation_word & 0xFFFF == 0x7A00,
            ),
            (
                "the fixed block at 0x40 matches the RPF9 sentinel",
                self.sentinel == Some(SENTINEL),
            ),
        ];
        if let Some(expected) = self.expected_table2_length() {
            checks.push((
                "the declared entry count gives table 2's length",
                expected == self.table2_length(),
            ));
        }
        checks
    }

    pub fn is_valid(&self) -> bool {
        self.checks().iter().all(|(_, passed)| *passed)
    }
}

/// Reads the header at `offset`; `Ok(None)` when the magic or the 64 header bytes are absent.
pub fn read_at<S: Read + Seek>(
    reader: &mut BinaryReader<S>,
    offset: u64,
) -> Result<Option<Header>, ReadError> {
    if !reader.matches_at(offset, b"9FPR")? || !reader.contains(offset, HEADER_LEN) {
        return Ok(None);
    }
    let u32_at = |reader: &mut BinaryReader<S>, relative: u64| reader.u32_le_at(offset + relative);
    let archive_id = u64::from(u32_at(reader, 0x10)?) | (u64::from(u32_at(reader, 0x14)?) << 32);
    let mut sentinel = None;
    let mut tag = None;
    if reader.contains(offset + 0x40, 32) {
        sentinel = Some(reader.array_at(offset + 0x40)?);
        tag = Some(reader.array_at(offset + 0x50)?);
    }
    Ok(Some(Header {
        file_length: reader.len(),
        header_length: u32_at(reader, 0x04)?,
        split_offset: u32_at(reader, 0x08)?,
        trailer_size: u32_at(reader, 0x0C)?,
        archive_id,
        generation_word: u32_at(reader, 0x18)?,
        generation_constant: u32_at(reader, 0x1C)?,
        version: u32_at(reader, 0x20)?,
        declared_count: u32_at(reader, 0x24)?,
        key_id: u32_at(reader, 0x28)?,
        flags: u32_at(reader, 0x2C)?,
        generation_tag: u32_at(reader, 0x30)?,
        sentinel,
        tag,
    }))
}

/// Opens `path` read-only and reads its top-level header. `Ok(None)` when it is not RPF9.
pub fn header_path(path: &std::path::Path) -> Result<Option<Header>, ReadError> {
    let mut reader = BinaryReader::open(path)?;
    read_at(&mut reader, 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// A minimal archive: 0x40-byte header, 0x20 bytes per table, a 16-byte trailer.
    pub fn synthetic(header_length: u32, split: u32, trailer: u32, sentinel: bool) -> Vec<u8> {
        let length = header_length.max(0x60) as usize + 0x20;
        let mut bytes = vec![0u8; length];
        bytes[0..4].copy_from_slice(b"9FPR");
        bytes[4..8].copy_from_slice(&header_length.to_le_bytes());
        bytes[8..12].copy_from_slice(&split.to_le_bytes());
        bytes[12..16].copy_from_slice(&trailer.to_le_bytes());
        bytes[0x10..0x18].copy_from_slice(&0x0123_4567_89AB_CDEFu64.to_le_bytes());
        bytes[0x18..0x1C].copy_from_slice(&0x0004_7A00u32.to_le_bytes());
        bytes[0x1C..0x20].copy_from_slice(&0x150u32.to_le_bytes());
        bytes[0x20..0x24].copy_from_slice(&0x0001_0006u32.to_le_bytes());
        bytes[0x24..0x28].copy_from_slice(&3u32.to_le_bytes());
        bytes[0x28..0x2C].copy_from_slice(&0xD980_04D5u32.to_le_bytes());
        bytes[0x2C..0x30].copy_from_slice(&0x0009_0F01u32.to_le_bytes());
        bytes[0x30..0x34].copy_from_slice(&0x10u32.to_le_bytes());
        if sentinel {
            bytes[0x40..0x50].copy_from_slice(&SENTINEL);
            bytes[0x50..0x60].copy_from_slice(&[0xAB; 16]);
        }
        bytes
    }

    fn read(bytes: &[u8]) -> Option<Header> {
        let mut reader = BinaryReader::new(Cursor::new(bytes.to_vec())).unwrap();
        read_at(&mut reader, 0).unwrap()
    }

    #[test]
    fn reads_the_measured_layout() {
        let header = read(&synthetic(0x80, 0x60, 0x10, true)).expect("a header");
        assert_eq!(header.generation(), 4);
        assert_eq!((header.version_high(), header.version_low()), (1, 6));
        assert_eq!(header.stride(), Some(9));
        assert_eq!(header.table1_length(), 0x20);
        assert_eq!(header.table2_length(), 0x20);
        assert_eq!(header.declared_count, 3);
        assert_eq!(header.expected_table2_length(), Some(0x20));
        assert_eq!(header.payload_start(), 0x80);
        assert_eq!(header.trailer_size, 0x10);
        assert!(header.is_valid(), "{:?}", header.checks());
    }

    #[test]
    fn a_broken_geometry_fails_its_check_instead_of_panicking() {
        // 2 entries at 9 bytes is 18 rounded to 32, not the 16 declared here.
        let broken = synthetic(0x70, 0x60, 0x10, true);
        let header = read(&broken).expect("a header");
        assert_eq!(header.table2_length(), 0x10);
        assert!(!header.is_valid());
        assert!(header
            .checks()
            .iter()
            .any(|(what, passed)| !passed && what.contains("entry count")));

        let no_sentinel = read(&synthetic(0x80, 0x60, 0x10, false)).expect("a header");
        assert!(!no_sentinel.is_valid());
    }

    #[test]
    fn a_short_or_foreign_file_is_none() {
        assert!(read(b"9FPR").is_none());
        assert!(read(&[0u8; 0x80]).is_none());
        assert!(read(b"PK\x03\x04").is_none());
    }
}
