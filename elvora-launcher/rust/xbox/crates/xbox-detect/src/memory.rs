//! A read-only memory plan for a PE32+ Xbox image.
//!
//! This translates the image's preferred base, sections and permissions into guest regions. It is
//! a plan, not a mapper: it never reserves or protects host memory. Keeping the plan separate from
//! the host mapping makes the Xbox assumptions testable before an x86-64 helper exists.

use crate::pe;
use std::fmt;

pub const GUEST_PAGE_SIZE: u64 = 0x1000;
pub const ALLOCATION_GRANULARITY: u64 = 0x10000;

const IMAGE_SCN_MEM_EXECUTE: u32 = 0x2000_0000;
const IMAGE_SCN_MEM_READ: u32 = 0x4000_0000;
const IMAGE_SCN_MEM_WRITE: u32 = 0x8000_0000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protection {
    ReadOnly,
    ReadWrite,
    ReadExecute,
}

impl Protection {
    pub fn label(self) -> &'static str {
        match self {
            Self::ReadOnly => "R",
            Self::ReadWrite => "RW",
            Self::ReadExecute => "RX",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Region {
    pub name: String,
    pub start: u64,
    pub end: u64,
    pub protection: Protection,
    /// File offset of the backed bytes, when this region has file backing.
    pub file_offset: Option<u64>,
    /// Number of section bytes loaded from the file.
    pub file_size: u64,
    /// Section bytes with no file backing; page padding is separate.
    pub zero_fill: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryPlan {
    pub image_base: u64,
    pub entry: u64,
    pub image_size: u64,
    pub reservation_size: u64,
    pub guest_page_size: u64,
    pub allocation_granularity: u64,
    pub tls_directory: Option<(u64, u32)>,
    pub relocation_directory: Option<(u64, u32)>,
    pub regions: Vec<Region>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanError {
    NotX86_64(u16),
    NotPe32Plus(u16),
    InvalidBase(u64),
    InvalidImageSize,
    AddressOverflow,
    OutsideImage(&'static str),
    EntryNotExecutable(u64),
    OutsideRegion(&'static str),
    RegionOverlap(String, String),
    WritableExecutable(String),
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotX86_64(machine) => write!(f, "PE machine 0x{machine:04x} is not x86-64"),
            Self::NotPe32Plus(machine) => write!(
                f,
                "PE machine 0x{machine:04x} is x86-64 but the optional header is not PE32+"
            ),
            Self::InvalidBase(base) => {
                write!(f, "preferred base 0x{base:x} is not 64 KiB aligned")
            }
            Self::InvalidImageSize => f.write_str("the PE declares no image size"),
            Self::AddressOverflow => f.write_str("a PE address range overflows"),
            Self::OutsideImage(what) => write!(f, "{what} lies outside the declared image"),
            Self::EntryNotExecutable(entry) => {
                write!(f, "entry 0x{entry:x} is not in an executable region")
            }
            Self::OutsideRegion(what) => {
                write!(f, "{what} does not fall in a planned memory region")
            }
            Self::RegionOverlap(first, second) => {
                write!(f, "memory regions overlap: {first} and {second}")
            }
            Self::WritableExecutable(name) => {
                write!(f, "section {name} requests writable executable memory")
            }
        }
    }
}

impl std::error::Error for PlanError {}

fn align_up(value: u64, alignment: u64) -> Option<u64> {
    value
        .checked_add(alignment - 1)
        .map(|sum| sum & !(alignment - 1))
}

fn protection(section: &pe::Section) -> Result<Protection, PlanError> {
    let executable = section.characteristics & IMAGE_SCN_MEM_EXECUTE != 0;
    let writable = section.characteristics & IMAGE_SCN_MEM_WRITE != 0;
    if executable && writable {
        return Err(PlanError::WritableExecutable(section.name.clone()));
    }
    if executable {
        return Ok(Protection::ReadExecute);
    }
    if writable || section.characteristics & IMAGE_SCN_MEM_READ == 0 {
        return Ok(Protection::ReadWrite);
    }
    Ok(Protection::ReadOnly)
}

/// Builds a guest memory plan from the PE header and section table.
pub fn plan(image: &pe::Image) -> Result<MemoryPlan, PlanError> {
    if !image.is_x86_64() {
        return Err(PlanError::NotX86_64(image.machine));
    }
    if !image.is_64_bit {
        return Err(PlanError::NotPe32Plus(image.machine));
    }
    if image.image_base % ALLOCATION_GRANULARITY != 0 {
        return Err(PlanError::InvalidBase(image.image_base));
    }
    if image.size_of_image == 0 {
        return Err(PlanError::InvalidImageSize);
    }

    let image_end = image
        .image_base
        .checked_add(u64::from(image.size_of_image))
        .ok_or(PlanError::AddressOverflow)?;
    let mut regions = Vec::with_capacity(image.sections.len() + 1);
    if image.size_of_headers > 0 {
        let end = image
            .image_base
            .checked_add(u64::from(image.size_of_headers))
            .ok_or(PlanError::AddressOverflow)?;
        if end > image_end {
            return Err(PlanError::OutsideImage("the headers"));
        }
        regions.push(Region {
            name: "headers".to_owned(),
            start: image.image_base,
            end,
            protection: Protection::ReadOnly,
            file_offset: Some(0),
            file_size: u64::from(image.size_of_headers),
            zero_fill: 0,
        });
    }

    for section in &image.sections {
        // VirtualSize is the in-memory extent. SizeOfRawData is only file backing; using the
        // maximum would invent memory beyond a malformed section.
        let size = u64::from(if section.virtual_size == 0 {
            section.raw_size
        } else {
            section.virtual_size
        });
        if size == 0 {
            continue;
        }
        let start = image
            .image_base
            .checked_add(u64::from(section.virtual_address))
            .ok_or(PlanError::AddressOverflow)?;
        let end = start.checked_add(size).ok_or(PlanError::AddressOverflow)?;
        if end > image_end {
            return Err(PlanError::OutsideImage("a section"));
        }
        let start = start & !(GUEST_PAGE_SIZE - 1);
        let end = align_up(end, GUEST_PAGE_SIZE).ok_or(PlanError::AddressOverflow)?;
        regions.push(Region {
            name: section.name.clone(),
            start,
            end,
            protection: protection(section)?,
            file_offset: (section.raw_pointer != 0).then_some(u64::from(section.raw_pointer)),
            file_size: if section.raw_pointer == 0 {
                0
            } else {
                u64::from(section.raw_size).min(size)
            },
            zero_fill: if section.raw_pointer == 0 {
                size
            } else {
                size - u64::from(section.raw_size).min(size)
            },
        });
    }

    regions.sort_by_key(|region| region.start);
    for pair in regions.windows(2) {
        if pair[0].end > pair[1].start {
            return Err(PlanError::RegionOverlap(
                pair[0].name.clone(),
                pair[1].name.clone(),
            ));
        }
    }

    let image_size = image_end - image.image_base;
    let reservation_size = align_up(image_size, ALLOCATION_GRANULARITY)
        .ok_or(PlanError::AddressOverflow)?
        .max(ALLOCATION_GRANULARITY);
    let entry = image
        .image_base
        .checked_add(u64::from(image.entry_rva))
        .ok_or(PlanError::AddressOverflow)?;
    if entry < image.image_base || entry >= image_end {
        return Err(PlanError::OutsideImage("the entry point"));
    }
    let entry_region = regions
        .iter()
        .find(|region| entry >= region.start && entry < region.end);
    if !matches!(
        entry_region,
        Some(Region {
            protection: Protection::ReadExecute,
            ..
        })
    ) {
        return Err(PlanError::EntryNotExecutable(entry));
    }
    let tls_directory = match image.tls_directory {
        Some((rva, size)) => Some((
            image
                .image_base
                .checked_add(u64::from(rva))
                .ok_or(PlanError::AddressOverflow)?,
            size,
        )),
        None => None,
    };
    let relocation_directory = match image.relocation_directory {
        Some((rva, size)) => Some((
            image
                .image_base
                .checked_add(u64::from(rva))
                .ok_or(PlanError::AddressOverflow)?,
            size,
        )),
        None => None,
    };
    for (name, directory) in [
        ("the TLS directory", tls_directory),
        ("the relocation directory", relocation_directory),
    ] {
        if let Some((address, size)) = directory {
            let end = address
                .checked_add(u64::from(size))
                .ok_or(PlanError::AddressOverflow)?;
            if address < image.image_base || end > image_end {
                return Err(PlanError::OutsideImage(name));
            }
            if !regions
                .iter()
                .any(|region| address >= region.start && end <= region.end)
            {
                return Err(PlanError::OutsideRegion(name));
            }
        }
    }

    Ok(MemoryPlan {
        image_base: image.image_base,
        entry,
        image_size,
        reservation_size,
        guest_page_size: GUEST_PAGE_SIZE,
        allocation_granularity: ALLOCATION_GRANULARITY,
        tls_directory,
        relocation_directory,
        regions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn section(name: &str, address: u32, size: u32, characteristics: u32) -> pe::Section {
        pe::Section {
            name: name.to_owned(),
            virtual_address: address,
            virtual_size: size,
            raw_pointer: 0x200,
            raw_size: size,
            characteristics,
        }
    }

    fn image() -> pe::Image {
        pe::Image {
            machine: 0x8664,
            is_64_bit: true,
            image_base: 0x1_4000_0000,
            entry_rva: 0x1000,
            size_of_image: 0x4000,
            size_of_headers: 0x200,
            subsystem: 3,
            dll_characteristics: 0x8160,
            tls_directory: Some((0x3100, 0x40)),
            relocation_directory: Some((0x3200, 0x20)),
            sections: vec![
                section(".text", 0x1000, 0x800, 0x6000_0020),
                section(".data", 0x3000, 0x800, 0xC000_0040),
            ],
            imports: Vec::new(),
            unreadable_imports: 0,
            truncated_imports: false,
        }
    }

    #[test]
    fn plans_the_preferred_base_and_section_protections() {
        let plan = plan(&image()).expect("plan");
        assert_eq!(plan.entry, 0x1_4000_1000);
        assert_eq!(plan.reservation_size, ALLOCATION_GRANULARITY);
        assert_eq!(plan.regions[0].name, "headers");
        assert_eq!(plan.regions[1].protection, Protection::ReadExecute);
        assert_eq!(plan.regions[2].protection, Protection::ReadWrite);
        assert_eq!(plan.regions[0].file_offset, Some(0));
        assert_eq!(plan.regions[0].file_size, 0x200);
        assert_eq!(plan.regions[1].file_offset, Some(0x200));
        assert_eq!(plan.regions[1].file_size, 0x800);
        assert_eq!(plan.regions[1].zero_fill, 0);
        assert_eq!(plan.tls_directory, Some((0x1_4000_3100, 0x40)));
    }

    #[test]
    fn rejects_a_non_pe32_plus_image() {
        let mut image = image();
        image.is_64_bit = false;
        assert!(matches!(plan(&image), Err(PlanError::NotPe32Plus(_))));
    }

    #[test]
    fn rejects_a_writable_executable_section() {
        let mut image = image();
        image.sections[0].characteristics |= 0x8000_0000;
        assert!(matches!(
            plan(&image),
            Err(PlanError::WritableExecutable(_))
        ));
    }

    #[test]
    fn rejects_overlapping_sections() {
        let mut image = image();
        image.sections[1].virtual_address = 0x1400;
        assert!(matches!(plan(&image), Err(PlanError::RegionOverlap(_, _))));
    }

    #[test]
    fn rejects_a_misaligned_image_base() {
        let mut image = image();
        image.image_base += 0x100;
        assert!(matches!(plan(&image), Err(PlanError::InvalidBase(_))));
    }

    #[test]
    fn rejects_an_entry_outside_the_image() {
        let mut image = image();
        image.entry_rva = 0x5000;
        assert!(matches!(plan(&image), Err(PlanError::OutsideImage(_))));
    }

    #[test]
    fn rejects_tls_outside_the_image() {
        let mut image = image();
        image.tls_directory = Some((0x5000, 0x40));
        assert!(matches!(plan(&image), Err(PlanError::OutsideImage(_))));
    }

    #[test]
    fn rejects_an_entry_that_is_not_executable() {
        let mut image = image();
        image.entry_rva = 0x2000;
        assert!(matches!(
            plan(&image),
            Err(PlanError::EntryNotExecutable(_))
        ));
    }

    #[test]
    fn rejects_tls_in_an_image_gap() {
        let mut image = image();
        image.tls_directory = Some((0x2800, 0x10));
        assert!(matches!(plan(&image), Err(PlanError::OutsideRegion(_))));
    }

    #[test]
    fn uses_virtual_size_not_raw_file_size_for_a_section() {
        let mut image = image();
        image.sections[0].virtual_size = 0x100;
        image.sections[0].raw_size = 0x1800;
        let plan = plan(&image).expect("plan");
        assert_eq!(plan.regions[1].end, 0x1_4000_2000);
        assert_eq!(plan.regions[1].file_size, 0x100);
        assert_eq!(plan.regions[1].zero_fill, 0);
    }

    #[test]
    fn records_zero_fill_for_a_bss_tail() {
        let mut image = image();
        image.sections[0].raw_size = 0x100;
        let plan = plan(&image).expect("plan");
        assert_eq!(plan.regions[1].file_size, 0x100);
        assert_eq!(plan.regions[1].zero_fill, 0x700);
    }
}
