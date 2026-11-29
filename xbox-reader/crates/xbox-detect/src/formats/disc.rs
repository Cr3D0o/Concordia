//! XDVDFS, the filesystem of original Xbox and Xbox 360 game discs. Layout: extract-xiso.c and
//! xdvdfs-core's layout/volume.rs. Fields are little-endian.

use super::Builder;
use crate::{Detection, Format};
use binary_reader::{BinaryReader, ReadError};
use std::io::{Read, Seek};

const MAGIC: &[u8; 20] = b"MICROSOFT*XBOX*MEDIA";
const SECTOR: u64 = 0x800;
/// The volume descriptor is sector 32 of the game partition.
const DESCRIPTOR: u64 = 32 * SECTOR;
const SECOND_MAGIC: u64 = 0x7EC;
/// Where the game partition starts: a trimmed image, then the offsets extract-xiso probes in
/// full disc images, in its order.
const PARTITIONS: [(u64, &str); 4] = [
    (0, "trimmed image (XISO)"),
    (0x0FD9_0000, "full disc image, partition at 0x0FD90000"),
    (
        0x0208_0000,
        "full disc image, partition at 0x02080000 (XGD3)",
    ),
    (
        0x1830_0000,
        "full disc image, partition at 0x18300000 (XGD1)",
    ),
];

pub fn xdvdfs<S: Read + Seek>(
    reader: &mut BinaryReader<S>,
) -> Result<Option<Detection>, ReadError> {
    for (partition, layout) in PARTITIONS {
        let descriptor = partition + DESCRIPTOR;
        if !reader.matches_at(descriptor, MAGIC)? {
            continue;
        }
        let mut found = Builder::new(Format::Xdvdfs);
        found.field("Layout", partition, 0, layout.into());
        found.field(
            "Volume descriptor magic",
            descriptor,
            MAGIC.len() as u64,
            "MICROSOFT*XBOX*MEDIA".into(),
        );
        let second = reader.matches_at(descriptor + SECOND_MAGIC, MAGIC)?;
        found.check("descriptor ends with its second magic", second);
        let sector = found.u32(reader, "Root directory sector", descriptor + 0x14, false)?;
        let size = found.u32(
            reader,
            "Root directory size (bytes)",
            descriptor + 0x18,
            false,
        )?;
        if let (Some(sector), Some(size)) = (sector, size) {
            // Sector numbers are 32-bit, so this stays far inside 64 bits.
            let start = partition + u64::from(sector) * SECTOR;
            found.check(
                "root directory lies inside the file",
                reader.contains(start, u64::from(size)),
            );
        }
        found.note("Sector numbers are taken as relative to the game partition.");
        found.note("The directory tree is not read yet.");
        return Ok(Some(found.finish()));
    }
    Ok(None)
}
