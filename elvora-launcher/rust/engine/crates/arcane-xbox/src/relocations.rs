//! PE base relocations.
//!
//! The image is mapped at its preferred base today, so the delta is normally zero; the code is
//! written and tested for a non-zero delta so a mapping at another address is not silently
//! wrong. Supported types are the ones an x86-64 PE uses:
//!
//! | type | name | width |
//! | --- | --- | --- |
//! | 0 | `IMAGE_REL_BASED_ABSOLUTE` | none (padding) |
//! | 3 | `IMAGE_REL_BASED_HIGHLOW` | 32-bit |
//! | 10 | `IMAGE_REL_BASED_DIR64` | 64-bit |
//!
//! Any other type is reported with its kind and guest address. The loader refuses the image by
//! default rather than leaving an unrelocated pointer. Arm64 and high-low-adjacent types are not
//! claimed.

use crate::pe_view::PeView;
use arcane_mem::GuestSpace;
use std::fmt;

const IMAGE_REL_BASED_ABSOLUTE: u16 = 0;
const IMAGE_REL_BASED_HIGHLOW: u16 = 3;
const IMAGE_REL_BASED_DIR64: u16 = 10;

/// A maximum block count, so a corrupt header cannot spin forever.
const MAX_BLOCKS: usize = 1 << 16;
const MAX_ENTRIES: usize = 1 << 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnsupportedRelocation {
    pub kind: u16,
    pub guest: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RelocationReport {
    pub blocks: usize,
    pub entries: usize,
    pub absolute: usize,
    pub highlow: usize,
    pub dir64: usize,
    pub unsupported: Vec<UnsupportedRelocation>,
    /// Bytes the image moved by: `actual_base - preferred_base`.
    pub delta: i64,
    pub truncated: bool,
}

impl RelocationReport {
    pub fn applied(&self) -> usize {
        self.highlow + self.dir64
    }

    pub fn all_supported(&self) -> bool {
        self.unsupported.is_empty()
    }

    pub fn render(&self) -> String {
        use std::fmt::Write as _;
        let mut out = String::new();
        let _ = writeln!(
            out,
            "relocations: {} applied ({} HIGHLOW, {} DIR64), {} absolute, delta {:+}",
            self.applied(),
            self.highlow,
            self.dir64,
            self.absolute,
            self.delta
        );
        for unsupported in &self.unsupported {
            let _ = writeln!(
                out,
                "  type {} at 0x{:x} is not implemented",
                unsupported.kind, unsupported.guest
            );
        }
        if self.truncated {
            let _ = writeln!(out, "  relocation table truncated");
        }
        out
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RelocationOptions {
    /// Keep an image whose table contains a type this loader does not implement. The image is
    /// then known to be incompletely relocated, which the report says explicitly.
    pub allow_unsupported: bool,
}

#[derive(Debug)]
pub enum RelocationError {
    Space(arcane_mem::SpaceError),
    Malformed(String),
    Unsupported { kinds: Vec<u16>, count: usize },
}

impl fmt::Display for RelocationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Space(error) => write!(f, "{error}"),
            Self::Malformed(message) => f.write_str(message),
            Self::Unsupported { kinds, count } => write!(
                f,
                "{count} relocation(s) use unimplemented type(s) {kinds:?}; the image would be \
                 incompletely relocated"
            ),
        }
    }
}

impl std::error::Error for RelocationError {}

impl From<arcane_mem::SpaceError> for RelocationError {
    fn from(error: arcane_mem::SpaceError) -> Self {
        Self::Space(error)
    }
}

/// Applies the image's base relocations to the mapped bytes.
pub fn apply(
    view: &PeView<'_>,
    actual_base: u64,
    preferred_base: u64,
    space: &mut GuestSpace,
    options: RelocationOptions,
) -> Result<RelocationReport, RelocationError> {
    let mut report = RelocationReport::default();
    let delta = i128::from(actual_base) - i128::from(preferred_base);
    report.delta = i64::try_from(delta)
        .map_err(|_| RelocationError::Malformed("the image delta does not fit i64".to_owned()))?;

    let Some((directory_rva, directory_size)) = view.image.relocation_directory else {
        return Ok(report);
    };
    if directory_size < 8 {
        return Err(RelocationError::Malformed(
            "the relocation directory is smaller than one block".to_owned(),
        ));
    }

    let mut cursor = 0_u32;
    while cursor + 8 <= directory_size {
        if report.blocks >= MAX_BLOCKS {
            report.truncated = true;
            break;
        }
        let block = directory_rva.checked_add(cursor).ok_or_else(|| {
            RelocationError::Malformed("the relocation directory overflows".to_owned())
        })?;
        let Some(page_rva) = view.u32(block) else {
            return Err(RelocationError::Malformed(
                "a relocation block header could not be read".to_owned(),
            ));
        };
        let Some(block_size) = view.u32(block + 4) else {
            return Err(RelocationError::Malformed(
                "a relocation block size could not be read".to_owned(),
            ));
        };
        if page_rva % 0x1000 != 0 {
            return Err(RelocationError::Malformed(format!(
                "relocation block at RVA 0x{block:x} names unaligned page 0x{page_rva:x}"
            )));
        }
        // A directory whose remaining bytes are zero is padding, not another block.
        if page_rva == 0 && block_size == 0 {
            break;
        }
        if block_size < 8 || block_size % 4 != 0 || block_size > directory_size - cursor {
            return Err(RelocationError::Malformed(format!(
                "relocation block at RVA 0x{block:x} has an invalid size {block_size}"
            )));
        }
        report.blocks += 1;
        let entries = (block_size - 8) / 2;
        for index in 0..entries {
            if report.entries >= MAX_ENTRIES {
                report.truncated = true;
                break;
            }
            let at = block.checked_add(8 + index * 2).ok_or_else(|| {
                RelocationError::Malformed("a relocation entry overflows".to_owned())
            })?;
            let Some(entry) = view.u16(at) else {
                return Err(RelocationError::Malformed(
                    "a relocation entry could not be read".to_owned(),
                ));
            };
            let kind = entry >> 12;
            let offset = u32::from(entry & 0x0fff);
            let target_rva = page_rva.checked_add(offset).ok_or_else(|| {
                RelocationError::Malformed("a relocation target overflows".to_owned())
            })?;
            report.entries += 1;
            match kind {
                IMAGE_REL_BASED_ABSOLUTE => report.absolute += 1,
                IMAGE_REL_BASED_HIGHLOW => {
                    if !view.image_range(target_rva, 4) {
                        return Err(RelocationError::Malformed(format!(
                            "HIGHLOW target RVA 0x{target_rva:x} is outside the image"
                        )));
                    }
                    let guest =
                        actual_base
                            .checked_add(u64::from(target_rva))
                            .ok_or_else(|| {
                                RelocationError::Malformed(format!(
                            "HIGHLOW target RVA 0x{target_rva:x} overflows the guest address"
                        ))
                            })?;
                    let value = space.read_u32(guest)?;
                    let fixed = i128::from(value) + delta;
                    let fixed = u32::try_from(fixed).map_err(|_| {
                        RelocationError::Malformed(format!(
                            "HIGHLOW target 0x{guest:x} does not fit 32 bits after relocation"
                        ))
                    })?;
                    space.write_u32(guest, fixed)?;
                    report.highlow += 1;
                }
                IMAGE_REL_BASED_DIR64 => {
                    if !view.image_range(target_rva, 8) {
                        return Err(RelocationError::Malformed(format!(
                            "DIR64 target RVA 0x{target_rva:x} is outside the image"
                        )));
                    }
                    let guest =
                        actual_base
                            .checked_add(u64::from(target_rva))
                            .ok_or_else(|| {
                                RelocationError::Malformed(format!(
                                    "DIR64 target RVA 0x{target_rva:x} overflows the guest address"
                                ))
                            })?;
                    let value = space.read_u64(guest)?;
                    let fixed = i128::from(value) + delta;
                    let fixed = u64::try_from(fixed).map_err(|_| {
                        RelocationError::Malformed(format!(
                            "DIR64 target 0x{guest:x} does not fit 64 bits after relocation"
                        ))
                    })?;
                    space.write_u64(guest, fixed)?;
                    report.dir64 += 1;
                }
                other => report.unsupported.push(UnsupportedRelocation {
                    kind: other,
                    guest: actual_base.saturating_add(u64::from(target_rva)),
                }),
            }
        }
        cursor += block_size;
    }

    if !report.unsupported.is_empty() && !options.allow_unsupported {
        let mut kinds: Vec<u16> = report
            .unsupported
            .iter()
            .map(|unsupported| unsupported.kind)
            .collect();
        kinds.sort_unstable();
        kinds.dedup();
        return Err(RelocationError::Unsupported {
            kinds,
            count: report.unsupported.len(),
        });
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use arcane_mem::{Protection, RegionKind};
    use xbox_detect::pe;

    const BASE: u64 = 0x1_4000_0000;

    fn image() -> pe::Image {
        pe::Image {
            machine: 0x8664,
            is_64_bit: true,
            image_base: BASE,
            entry_rva: 0x1000,
            size_of_image: 0x4000,
            size_of_headers: 0x200,
            subsystem: 3,
            dll_characteristics: 0,
            tls_directory: None,
            relocation_directory: Some((0x3000, 0x100)),
            sections: vec![
                pe::Section {
                    name: ".data".to_owned(),
                    virtual_address: 0x2000,
                    virtual_size: 0x1000,
                    raw_pointer: 0x100,
                    raw_size: 0x100,
                    characteristics: 0xC000_0040,
                },
                pe::Section {
                    name: ".reloc".to_owned(),
                    virtual_address: 0x3000,
                    virtual_size: 0x100,
                    raw_pointer: 0x200,
                    raw_size: 0x100,
                    characteristics: 0x4200_0040,
                },
            ],
            imports: Vec::new(),
            unreadable_imports: 0,
            truncated_imports: false,
        }
    }

    fn bytes(entries: &[u16]) -> Vec<u8> {
        let mut bytes = vec![0_u8; 0x300];
        // A relocation block is a multiple of four bytes; a trailing ABS entry pads it.
        let block_size = (8 + (entries.len() * 2) as u32).next_multiple_of(4);
        bytes[0x200..0x204].copy_from_slice(&0x2000_u32.to_le_bytes());
        bytes[0x204..0x208].copy_from_slice(&block_size.to_le_bytes());
        for (index, entry) in entries.iter().enumerate() {
            let at = 0x208 + index * 2;
            bytes[at..at + 2].copy_from_slice(&entry.to_le_bytes());
        }
        bytes
    }

    fn space_at(base: u64) -> GuestSpace {
        let mut space = GuestSpace::reserve(base, 0x1_0000).expect("space");
        space
            .map(
                base + 0x2000,
                0x1000,
                Protection::ReadWrite,
                RegionKind::Image,
                "data",
                None,
            )
            .expect("data");
        space
    }

    fn space() -> GuestSpace {
        space_at(BASE)
    }

    #[test]
    fn applies_dir64_and_highlow_with_a_delta() {
        // The image is mapped one 64 KiB slot above its preferred base.
        let actual = BASE + 0x1_0000;
        let mut space = space_at(actual);
        space
            .write_u64(actual + 0x2010, BASE + 0x1234)
            .expect("write");
        space.write_u32(actual + 0x2020, 0x4000).expect("write");
        let image = image();
        let raw = bytes(&[(10 << 12) | 0x10, (3 << 12) | 0x20]);
        let view = PeView::new(&raw, &image);
        let report = apply(
            &view,
            actual,
            BASE,
            &mut space,
            RelocationOptions::default(),
        )
        .expect("relocate");
        assert_eq!(report.dir64, 1);
        assert_eq!(report.highlow, 1);
        assert_eq!(report.delta, 0x1_0000);
        assert_eq!(
            space.read_u64(actual + 0x2010).expect("read"),
            BASE + 0x1_1234
        );
        assert_eq!(space.read_u32(actual + 0x2020).expect("read"), 0x1_4000);
    }

    #[test]
    fn an_unsupported_type_is_refused_by_default_and_reported_when_allowed() {
        let image = image();
        let raw = bytes(&[(4 << 12) | 0x30]);
        let view = PeView::new(&raw, &image);
        let mut space = space();
        let error = apply(&view, BASE, BASE, &mut space, RelocationOptions::default())
            .expect_err("type 4 is not implemented");
        assert!(matches!(error, RelocationError::Unsupported { .. }));
        let report = apply(
            &view,
            BASE,
            BASE,
            &mut space,
            RelocationOptions {
                allow_unsupported: true,
            },
        )
        .expect("allowed");
        assert_eq!(report.unsupported.len(), 1);
        assert_eq!(report.unsupported[0].kind, 4);
        assert!(report.render().contains("not implemented"));
    }

    #[test]
    fn an_invalid_block_size_is_malformed() {
        let image = image();
        let mut raw = bytes(&[]);
        raw[0x204..0x208].copy_from_slice(&4_u32.to_le_bytes());
        let view = PeView::new(&raw, &image);
        let mut space = space();
        let error = apply(&view, BASE, BASE, &mut space, RelocationOptions::default())
            .expect_err("bad size");
        assert!(matches!(error, RelocationError::Malformed(_)));
    }

    #[test]
    fn an_unaligned_relocation_page_is_malformed() {
        let image = image();
        let mut raw = bytes(&[(10 << 12) | 0x10]);
        raw[0x200..0x204].copy_from_slice(&0x2008_u32.to_le_bytes());
        let view = PeView::new(&raw, &image);
        let mut space = space();
        let error = apply(&view, BASE, BASE, &mut space, RelocationOptions::default())
            .expect_err("unaligned page");
        assert!(matches!(error, RelocationError::Malformed(_)));
    }

    #[test]
    fn a_relocation_target_outside_the_image_is_malformed() {
        let image = image();
        let mut raw = bytes(&[(10 << 12) | 0x10]);
        raw[0x200..0x204].copy_from_slice(&0x4000_u32.to_le_bytes());
        let view = PeView::new(&raw, &image);
        let mut space = space();
        let error = apply(&view, BASE, BASE, &mut space, RelocationOptions::default())
            .expect_err("outside image");
        assert!(matches!(error, RelocationError::Malformed(_)));
    }

    #[test]
    fn an_image_without_relocations_is_reported_as_zero() {
        let mut image = image();
        image.relocation_directory = None;
        let raw = bytes(&[]);
        let view = PeView::new(&raw, &image);
        let mut space = space();
        let report =
            apply(&view, BASE, BASE, &mut space, RelocationOptions::default()).expect("none");
        assert_eq!(report.entries, 0);
        assert!(report.all_supported());
    }
}
