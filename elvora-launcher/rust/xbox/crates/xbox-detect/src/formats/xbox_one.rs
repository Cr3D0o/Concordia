//! XVD / XVC. Layout: emoose/xvdtool, LibXboxOne/XVD/XVDStructs.cs and xvd_info.md. Used as a
//! layout reference only: nothing is decrypted or re-signed.

use super::Builder;
use crate::{Detection, Format};
use binary_reader::{BinaryReader, ReadError};
use std::io::{Read, Seek};

/// The magic follows the 0x200-byte signature.
const MAGIC_OFFSET: u64 = 0x200;

pub fn xvd<S: Read + Seek>(reader: &mut BinaryReader<S>) -> Result<Option<Detection>, ReadError> {
    if !reader.matches_at(MAGIC_OFFSET, b"msft-xvd")? {
        return Ok(None);
    }
    let mut found = Builder::new(Format::Xvd);
    found.field("Magic", MAGIC_OFFSET, 8, "msft-xvd".into());
    found.u32(reader, "Volume flags", 0x208, false)?;
    let version = found.u32(reader, "Format version", 0x20C, false)?;
    found.u32(reader, "XVD type", 0x280, false)?;
    found.u32(reader, "Content type", 0x284, false)?;
    if let Some(version) = version {
        found.check(
            "format version is a small number",
            (1..=0xFF).contains(&version),
        );
    }
    found.check("header fields are present", reader.contains(0x280, 8));
    found.note("Field offsets are derived from the reference's structure layout; little-endian is assumed.");
    found.note(
        "XVD and XVC are not told apart yet. Contents are usually encrypted and are not read.",
    );
    Ok(Some(found.finish()))
}
