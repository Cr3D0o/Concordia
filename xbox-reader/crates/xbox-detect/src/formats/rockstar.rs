//! Rockstar containers: RPF9 archives and TTDB texture pools.

use super::Builder;
use crate::{rpf, Detection, Format};
use binary_reader::{BinaryReader, ReadError};
use std::io::{Read, Seek};

pub fn rpf9<S: Read + Seek>(reader: &mut BinaryReader<S>) -> Result<Option<Detection>, ReadError> {
    if !reader.matches_at(0, b"9FPR")? {
        return Ok(None);
    }
    let mut found = Builder::new(Format::Rpf9);
    found.field("Magic", 0, 4, "9FPR (RPF9 as a little-endian u32)".into());
    let Some(header) = rpf::read_at(reader, 0)? else {
        found.check("the 64-byte header is present", false);
        return Ok(Some(found.finish()));
    };
    found.field(
        "Payload start",
        0x04,
        4,
        format!(
            "0x{:X} ({} bytes)",
            header.header_length, header.header_length
        ),
    );
    found.field(
        "Table 1 end",
        0x08,
        4,
        format!(
            "0x{:X} ({} bytes)",
            header.split_offset, header.split_offset
        ),
    );
    found.field(
        "Trailer size",
        0x0C,
        4,
        format!(
            "0x{:X} ({} bytes)",
            header.trailer_size, header.trailer_size
        ),
    );
    found.field(
        "Archive id",
        0x10,
        8,
        format!("0x{:016X}", header.archive_id),
    );
    found.field(
        "Generation",
        0x18,
        4,
        format!(
            "{} (word 0x{:08X})",
            header.generation(),
            header.generation_word
        ),
    );
    found.field(
        "Version",
        0x20,
        4,
        format!("{}.{}", header.version_high(), header.version_low()),
    );
    found.field(
        "Declared entries",
        0x24,
        4,
        header.declared_count.to_string(),
    );
    found.field("Key id", 0x28, 4, format!("0x{:08X}", header.key_id));
    found.field("Flags", 0x2C, 4, format!("0x{:08X}", header.flags));
    found.field(
        "Table 1 length",
        0x08,
        4,
        format!("{} bytes", header.table1_length()),
    );
    found.field(
        "Table 2 length",
        0x04,
        4,
        match header.stride() {
            Some(stride) => format!("{} bytes, {}-byte records", header.table2_length(), stride),
            None => format!("{} bytes", header.table2_length()),
        },
    );
    found.field(
        "Payload",
        0x04,
        4,
        format!(
            "0x{:X}..0x{:X} ({} bytes)",
            header.payload_start(),
            header.payload_end(),
            header.payload_length()
        ),
    );
    for (description, passed) in header.checks() {
        found.check(description, passed);
    }
    Ok(Some(found.finish()))
}

pub fn ttdb<S: Read + Seek>(reader: &mut BinaryReader<S>) -> Result<Option<Detection>, ReadError> {
    if !reader.matches_at(0, b"RDS5")? {
        return Ok(None);
    }
    let mut found = Builder::new(Format::Ttdb);
    found.field("Magic", 0, 4, "RDS5".into());
    found.check("the pool has a 0x10-byte header", reader.contains(0, 0x10));
    Ok(Some(found.finish()))
}
