//! Common containers that turn up next to game files. These are not Xbox-specific.

use super::Builder;
use crate::{Confidence, Detection, Format};
use binary_reader::{BinaryReader, ReadError};
use std::io::{Read, Seek};

const SIMPLE: [(&[u8], Format); 8] = [
    (b"PK\x03\x04", Format::Zip),
    (b"PK\x05\x06", Format::Zip),
    (b"7z\xBC\xAF\x27\x1C", Format::SevenZip),
    (b"Rar!\x1A\x07", Format::Rar),
    (b"\x7FELF", Format::Elf),
    (b"regf", Format::RegistryHive),
    (b"mrm_pri2", Format::Pri),
    (b"\x89PNG\r\n\x1A\n", Format::Png),
];

pub fn common<S: Read + Seek>(
    reader: &mut BinaryReader<S>,
) -> Result<Option<Detection>, ReadError> {
    for (magic, format) in SIMPLE {
        if reader.matches_at(0, magic)? {
            let mut found = Builder::new(format);
            found.field(
                "Magic",
                0,
                magic.len() as u64,
                magic.escape_ascii().to_string(),
            );
            return Ok(Some(found.finish()));
        }
    }
    // XML is text, optionally with a UTF-8 byte-order mark.
    let xml = if reader.matches_at(0, b"<?xml")? {
        0
    } else if reader.matches_at(0, b"\xEF\xBB\xBF<?xml")? {
        3
    } else {
        usize::MAX
    };
    if xml != usize::MAX {
        let mut found = Builder::new(Format::Xml);
        found.field("Opening tag", xml as u64, 5, "<?xml".into());
        return Ok(Some(found.finish()));
    }
    if !reader.matches_at(0, b"MZ")? {
        return Ok(None);
    }
    let mut found = Builder::new(Format::WindowsExecutable);
    found.field("Magic", 0, 2, "MZ".into());
    let pe = match found.u32(reader, "PE header offset", 0x3C, false)? {
        Some(offset) => reader.matches_at(u64::from(offset), b"PE\0\0")?,
        None => false,
    };
    found.check("PE signature is where the header points", pe);
    let mut detection = found.finish();
    if !pe {
        // Two letters alone prove very little.
        detection.confidence = Confidence::Low;
    }
    Ok(Some(detection))
}
