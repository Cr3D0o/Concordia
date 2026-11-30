//! Map a clean PS5 ELF into the Elvora guest arena.
//!
//! This is the first loader step: `PT_LOAD` segments are copied into a reserved arena and their
//! entry point is exposed. Relocations, module graphs, imports and per-page protections are
//! deliberately later milestones; the loader is already bounded and reports malformed images
//! instead of touching host memory outside the arena.

use elvora_abi::{align_down, align_up};
use elvora_elf::{ElfError, ElfInfo, PT_LOAD};

const PF_W: u32 = 2;
use elvora_mem::GuestArena;
use std::fmt;
use std::io;

/// A mapped PT_LOAD segment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadedSegment {
    pub vaddr: u64,
    pub filesz: u64,
    pub memsz: u64,
    pub flags: u32,
}

/// A loaded image and the arena that owns its memory.
#[derive(Debug)]
pub struct LoadedImage {
    pub entry: u64,
    pub segments: Vec<LoadedSegment>,
    pub arena: GuestArena,
}

/// Why an image could not be loaded.
#[derive(Debug)]
pub enum LoadError {
    Elf(String),
    Memory(String),
    Image(String),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Elf(message) | Self::Memory(message) | Self::Image(message) => {
                f.write_str(message)
            }
        }
    }
}

impl std::error::Error for LoadError {}

impl From<ElfError> for LoadError {
    fn from(error: ElfError) -> Self {
        Self::Elf(error.to_string())
    }
}

impl From<io::Error> for LoadError {
    fn from(error: io::Error) -> Self {
        Self::Memory(error.to_string())
    }
}

/// Maps every `PT_LOAD` segment of a clean ELF64 image and returns its entry point.
///
/// The input must already be a bare, decrypted ELF; use `elvora-backend unwrap-self` first for
/// a SELF container. The arena is sized to the highest mapped address and starts at guest
/// address zero.
pub fn load(bytes: &[u8]) -> Result<LoadedImage, LoadError> {
    let info = ElfInfo::parse(bytes)?;
    let segments: Vec<&elvora_elf::ProgramHeader> = info
        .program_headers
        .iter()
        .filter(|header| header.kind == PT_LOAD && header.memsz > 0)
        .collect();
    if segments.is_empty() {
        return Err(LoadError::Image(
            "the image has no loadable segments".to_owned(),
        ));
    }

    let mut highest = 0_u64;
    for segment in &segments {
        let end = segment.vaddr.checked_add(segment.memsz).ok_or_else(|| {
            LoadError::Image("a load segment's address range overflows".to_owned())
        })?;
        highest = highest.max(end);
    }
    let reserve = usize::try_from(highest).map_err(|_| {
        LoadError::Image("the image is larger than this machine can address".to_owned())
    })?;
    let mut arena = GuestArena::reserve(reserve)?;

    let mut ordered = segments.clone();
    ordered.sort_by_key(|segment| segment.vaddr);
    for pair in ordered.windows(2) {
        let previous = pair[0];
        let next = pair[1];
        if previous.vaddr.saturating_add(previous.memsz) > next.vaddr {
            return Err(LoadError::Image(
                "load segments have overlapping address ranges".to_owned(),
            ));
        }
    }

    let mut loaded = Vec::with_capacity(segments.len());
    for segment in segments {
        if segment.filesz > segment.memsz {
            return Err(LoadError::Image(
                "a segment's file size is larger than its memory size".to_owned(),
            ));
        }
        let vaddr = usize::try_from(segment.vaddr)
            .map_err(|_| LoadError::Image("a segment address is too large".to_owned()))?;
        let memsz = usize::try_from(segment.memsz)
            .map_err(|_| LoadError::Image("a segment size is too large".to_owned()))?;
        let filesz = usize::try_from(segment.filesz)
            .map_err(|_| LoadError::Image("a segment file size is too large".to_owned()))?;
        let file_start = usize::try_from(segment.offset)
            .map_err(|_| LoadError::Image("a segment file offset is too large".to_owned()))?;
        let file_end = file_start
            .checked_add(filesz)
            .ok_or_else(|| LoadError::Image("a segment's file range overflows".to_owned()))?;
        if file_end > bytes.len() {
            return Err(LoadError::Image(
                "a segment extends outside the file".to_owned(),
            ));
        }
        let end = vaddr
            .checked_add(memsz)
            .ok_or_else(|| LoadError::Image("a segment's address range overflows".to_owned()))?;
        let page_start = align_down(vaddr, arena.page_size())
            .ok_or_else(|| LoadError::Image("a segment has an invalid page start".to_owned()))?;
        let page_end = align_up(end, arena.page_size())
            .ok_or_else(|| LoadError::Image("a segment has an invalid page end".to_owned()))?;
        arena.commit(page_start, page_end - page_start, true)?;
        if filesz > 0 {
            arena
                .write(vaddr, filesz)?
                .copy_from_slice(&bytes[file_start..file_end]);
        }
        if memsz > filesz {
            arena.write(vaddr + filesz, memsz - filesz)?.fill(0);
        }
        loaded.push(LoadedSegment {
            vaddr: segment.vaddr,
            filesz: segment.filesz,
            memsz: segment.memsz,
            flags: segment.flags,
        });
    }

    if !loaded.iter().any(|segment| {
        info.entry >= segment.vaddr && info.entry < segment.vaddr.saturating_add(segment.memsz)
    }) {
        return Err(LoadError::Image(
            "the entry point is not inside a loadable segment".to_owned(),
        ));
    }
    apply_protections(&mut arena, &loaded)?;

    Ok(LoadedImage {
        entry: info.entry,
        segments: loaded,
        arena,
    })
}

/// Applies one protection per guest page. A page shared by a code and a data segment stays
/// writable if any segment on it needs writes; no guest page is ever made host-executable.
fn apply_protections(arena: &mut GuestArena, segments: &[LoadedSegment]) -> Result<(), LoadError> {
    let page = arena.page_size();
    let mut pages: Vec<(usize, usize, bool)> = segments
        .iter()
        .filter_map(|segment| {
            let start = usize::try_from(segment.vaddr).ok()?;
            let size = usize::try_from(segment.memsz).ok()?;
            let end = start.checked_add(size)?;
            Some((
                align_down(start, page)?,
                align_up(end, page)?,
                segment.flags & PF_W != 0,
            ))
        })
        .collect();
    pages.sort_by_key(|page| page.0);
    let mut merged: Vec<(usize, usize, bool)> = Vec::with_capacity(pages.len());
    for (start, end, writable) in pages {
        if let Some(last) = merged.last_mut() {
            if start <= last.1 {
                last.1 = last.1.max(end);
                last.2 |= writable;
                continue;
            }
        }
        merged.push((start, end, writable));
    }
    for (start, end, writable) in merged {
        arena.commit(start, end - start, writable)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(bytes: &mut [u8], at: usize, value: &[u8]) {
        bytes[at..at + value.len()].copy_from_slice(value);
    }

    fn synthetic(code: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0_u8; 0x200];
        put(&mut bytes, 0, b"\x7fELF");
        bytes[4] = 2;
        bytes[5] = 1;
        bytes[6] = 1;
        put(&mut bytes, 16, &0xfe10_u16.to_le_bytes());
        put(&mut bytes, 18, &0x3e_u16.to_le_bytes());
        put(&mut bytes, 20, &1_u32.to_le_bytes());
        put(&mut bytes, 24, &0x1000_u64.to_le_bytes());
        put(&mut bytes, 32, &0x40_u64.to_le_bytes());
        put(&mut bytes, 52, &64_u16.to_le_bytes());
        put(&mut bytes, 54, &56_u16.to_le_bytes());
        put(&mut bytes, 56, &1_u16.to_le_bytes());

        let header = 0x40;
        put(&mut bytes, header, &PT_LOAD.to_le_bytes());
        put(&mut bytes, header + 8, &0x100_u64.to_le_bytes());
        put(&mut bytes, header + 16, &0x1000_u64.to_le_bytes());
        put(&mut bytes, header + 4, &7_u32.to_le_bytes());
        put(&mut bytes, header + 32, &(code.len() as u64).to_le_bytes());
        put(&mut bytes, header + 40, &(code.len() as u64).to_le_bytes());
        put(&mut bytes, 0x100, code);
        bytes
    }

    #[test]
    fn maps_segments_and_copies_the_entry_bytes() {
        let bytes = synthetic(&[0xb8, 42, 0, 0, 0, 0xf4]);
        let image = load(&bytes).expect("load");
        assert_eq!(image.entry, 0x1000);
        assert_eq!(image.segments.len(), 1);
        assert_eq!(
            image.arena.read(0x1000, 6).expect("mapped code"),
            &[0xb8, 42, 0, 0, 0, 0xf4]
        );
    }

    #[test]
    fn zeroes_the_bss_tail() {
        let code = [0xf4];
        let mut bytes = synthetic(&code);
        // Make memsz 0x20 while filesz stays 1.
        put(&mut bytes, 0x40 + 40, &0x20_u64.to_le_bytes());
        let mut image = load(&bytes).expect("load");
        assert_eq!(image.arena.write(0x1001, 0x1f).expect("bss"), &[0_u8; 0x1f]);
    }

    #[test]
    fn rejects_an_image_without_load_segments() {
        let mut bytes = synthetic(&[0xf4]);
        put(&mut bytes, 0x40, &0_u32.to_le_bytes());
        assert!(load(&bytes).is_err());
    }

    #[test]
    fn rejects_a_file_larger_than_its_memory_segment() {
        let mut bytes = synthetic(&[0xf4; 6]);
        put(&mut bytes, 0x40 + 40, &5_u64.to_le_bytes());
        let error = load(&bytes).unwrap_err().to_string();
        assert!(error.contains("file size"));
    }

    #[test]
    fn rejects_overlapping_load_segments() {
        let mut bytes = synthetic(&[0xf4; 6]);
        let first = bytes[0x40..0x78].to_vec();
        bytes[0x78..0xb0].copy_from_slice(&first);
        put(&mut bytes, 0x78 + 16, &0x1003_u64.to_le_bytes());
        put(&mut bytes, 56, &2_u16.to_le_bytes());
        let error = load(&bytes).unwrap_err().to_string();
        assert!(error.contains("overlapping"));
    }

    #[test]
    fn rejects_an_entry_outside_load_segments() {
        let mut bytes = synthetic(&[0xf4]);
        put(&mut bytes, 24, &0x5000_u64.to_le_bytes());
        let error = load(&bytes).unwrap_err().to_string();
        assert!(error.contains("entry point"));
    }

    #[test]
    fn applies_a_read_only_code_protection() {
        let mut bytes = synthetic(&[0xf4]);
        put(&mut bytes, 0x40 + 4, &1_u32.to_le_bytes());
        let mut image = load(&bytes).expect("load");
        assert!(image.arena.read(0x1000, 1).is_ok());
        assert!(image.arena.write(0x1000, 1).is_err());
    }
}
