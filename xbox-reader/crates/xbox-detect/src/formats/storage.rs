//! FATX partitions. `XTAF` (Xbox 360, big-endian) is documented on free60.org; `FATX` (original
//! Xbox, little-endian) is widely documented but was not re-checked for this reader.

use super::Builder;
use crate::{Confidence, Detection, Format};
use binary_reader::{BinaryReader, ReadError};
use std::io::{Read, Seek};

pub fn fatx<S: Read + Seek>(reader: &mut BinaryReader<S>) -> Result<Option<Detection>, ReadError> {
    let big_endian = if reader.matches_at(0, b"XTAF")? {
        true
    } else if reader.matches_at(0, b"FATX")? {
        false
    } else {
        return Ok(None);
    };
    let mut found = Builder::new(Format::Fatx);
    found.field(
        "Console",
        0,
        4,
        if big_endian {
            "Xbox 360 (XTAF)"
        } else {
            "Original Xbox (FATX)"
        }
        .into(),
    );
    found.u32(reader, "Partition ID", 0x04, big_endian)?;
    let sectors = found.u32(reader, "Sectors per cluster", 0x08, big_endian)?;
    found.u32(reader, "Root directory cluster", 0x0C, big_endian)?;
    if let Some(sectors) = sectors {
        found.check(
            "sectors per cluster is a power of two",
            sectors.is_power_of_two() && sectors <= 0x400,
        );
    }
    found.note("Only a partition that starts at the beginning of the file is recognised.");
    let mut detection = found.finish();
    if !big_endian {
        detection.confidence = detection.confidence.min(Confidence::Medium);
        detection
            .notes
            .push("The original Xbox layout has not been verified against a reference here.");
    }
    Ok(Some(detection))
}
