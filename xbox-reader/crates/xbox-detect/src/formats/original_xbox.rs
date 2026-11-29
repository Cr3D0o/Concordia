//! Original Xbox. Layout: xboxdevwiki.net/Xbe (little-endian).

use super::Builder;
use crate::{Detection, Format};
use binary_reader::{BinaryReader, ReadError};
use std::io::{Read, Seek};

const MINIMUM_IMAGE_HEADER: u32 = 0x178;

pub fn xbe<S: Read + Seek>(reader: &mut BinaryReader<S>) -> Result<Option<Detection>, ReadError> {
    if !reader.matches_at(0, b"XBEH")? {
        return Ok(None);
    }
    let mut found = Builder::new(Format::Xbe);
    found.field("Magic", 0, 4, "XBEH".into());
    let base = found.u32(reader, "Base address", 0x104, false)?;
    let headers = found.u32(reader, "Size of headers", 0x108, false)?;
    let image = found.u32(reader, "Size of image", 0x10C, false)?;
    let image_header = found.u32(reader, "Size of image header", 0x110, false)?;
    let certificate = found.u32(reader, "Certificate address (in memory)", 0x118, false)?;
    if let (Some(base), Some(headers), Some(image), Some(image_header), Some(certificate)) =
        (base, headers, image, image_header, certificate)
    {
        found.check(
            "image header is at least 0x178 bytes",
            image_header >= MINIMUM_IMAGE_HEADER,
        );
        found.check(
            "headers fit inside the file",
            u64::from(headers) <= reader.len(),
        );
        found.check("headers are not larger than the image", headers <= image);
        found.check(
            "certificate address is not below the base address",
            certificate >= base,
        );
    }
    Ok(Some(found.finish()))
}
