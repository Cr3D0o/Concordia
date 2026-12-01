//! Xbox 360. Layouts: free60.org (XEX, STFS, XDBF).

use super::{text, Builder};
use crate::{Confidence, Detection, Format};
use binary_reader::{BinaryReader, ReadError};
use std::io::{Read, Seek};

const XEX_FIXED_HEADER: u64 = 0x18;

pub fn xex2<S: Read + Seek>(reader: &mut BinaryReader<S>) -> Result<Option<Detection>, ReadError> {
    if !reader.matches_at(0, b"XEX2")? {
        return Ok(None);
    }
    let mut found = Builder::new(Format::Xex2);
    found.field("Magic", 0, 4, "XEX2".into());
    found.u32(reader, "Module flags", 0x04, true)?;
    let pe = found.u32(reader, "PE data offset", 0x08, true)?;
    let security = found.u32(reader, "Security info offset", 0x10, true)?;
    let count = found.u32(reader, "Optional header count", 0x14, true)?;
    if let (Some(pe), Some(security), Some(count)) = (pe, security, count) {
        found.check(
            "PE data offset is inside the file",
            u64::from(pe) <= reader.len(),
        );
        found.check(
            "security info starts inside the file",
            u64::from(security) < reader.len(),
        );
        // At most 2^32 headers of 8 bytes: cannot overflow in 64 bits.
        let table = u64::from(count) * 8;
        found.check(
            "optional header table fits in the file",
            reader.contains(XEX_FIXED_HEADER, table),
        );
    }
    found.note("Only the fixed header is read. The program image is usually encrypted or compressed and is not touched.");
    Ok(Some(found.finish()))
}

pub fn stfs<S: Read + Seek>(reader: &mut BinaryReader<S>) -> Result<Option<Detection>, ReadError> {
    if !reader.contains(0, 4) {
        return Ok(None);
    }
    let magic: [u8; 4] = reader.array_at(0)?;
    if !matches!(&magic, b"CON " | b"LIVE" | b"PIRS") {
        return Ok(None);
    }
    let mut found = Builder::new(Format::Stfs);
    found.field("Package type", 0, 4, text(&magic).trim_end().to_string());
    let header_size = found.u32(reader, "Header size", 0x340, true)?;
    found.u32(reader, "Content type", 0x344, true)?;
    let version = found.u32(reader, "Metadata version", 0x348, true)?;
    if let (Some(header_size), Some(version)) = (header_size, version) {
        found.check(
            "header size is not zero and fits in the file",
            header_size > 0 && u64::from(header_size) <= reader.len(),
        );
        found.check("metadata version is a small number", version <= 0xFF);
    }
    found.note(
        "The byte order of these fields is not stated in the reference; big-endian is assumed.",
    );
    found.note("The package's file listing and hashes are not read yet.");
    Ok(Some(found.finish()))
}

pub fn xdbf<S: Read + Seek>(reader: &mut BinaryReader<S>) -> Result<Option<Detection>, ReadError> {
    // The reference: Xbox 360 files are big-endian, Games for Windows ones little-endian.
    let big_endian = if reader.matches_at(0, b"XDBF")? {
        true
    } else if reader.matches_at(0, b"FBDX")? {
        false
    } else {
        return Ok(None);
    };
    let mut found = Builder::new(Format::Xdbf);
    found.field(
        "Byte order",
        0,
        4,
        if big_endian {
            "big-endian (Xbox 360)"
        } else {
            "little-endian (Games for Windows)"
        }
        .into(),
    );
    let version = found.u32(reader, "Version", 0x04, big_endian)?;
    let table = found.u32(reader, "Entry table length", 0x08, big_endian)?;
    let entries = found.u32(reader, "Entry count", 0x0C, big_endian)?;
    if let (Some(version), Some(table), Some(entries)) = (version, table, entries) {
        found.check("version is 0x10000", version == 0x1_0000);
        found.check("entry count fits in the entry table", entries <= table);
    }
    let mut detection = found.finish();
    if !big_endian {
        // The reference gives the byte order, not these reversed signature bytes.
        detection.confidence = detection.confidence.min(Confidence::Medium);
        detection
            .notes
            .push("The little-endian signature is inferred from the reference, not confirmed.");
    }
    Ok(Some(detection))
}
