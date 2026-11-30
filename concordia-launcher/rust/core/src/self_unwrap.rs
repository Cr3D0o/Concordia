//! Turns a decrypted SELF or fSELF container into the clean ELF the relinker reads.
//!
//! This is the backend copy of `tools/unwrap_self.py` and the Swift `SelfUnwrap` it replaces.
//! The three must write the same bytes: the tests below build synthetic containers, and
//! `scripts/compare-unwrap.sh` checks real dumps.

use std::fmt;

const SELF_MAGIC: u32 = 0x1D3D_154F;
const SELF_MAGIC_KERNEL: u32 = 0xEEF5_1454;
const RECORD_OFFSET: usize = 0x40;
const RECORD_SIZE: usize = 0x20;
const RECORD_HAS_SEGMENT: u64 = 0x800;
const RECORD_SEGMENT_SHIFT: u32 = 20;
const FIRST_REGION: usize = 0x400;
const MAX_ALIGNMENT_PADDING: u64 = 64 * 1024 * 1024;
const PT_LOAD: u32 = 1;
const PT_NOTE: u32 = 4;
const ENTROPY_LIMIT: f64 = 7.5;
const ENTROPY_SAMPLE: u64 = 0x10000;

/// A container the unwrapper refuses, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused(pub String);

impl Refused {
    fn new(reason: impl Into<String>) -> Self {
        Self(reason.into())
    }
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

fn refuse<T>(reason: impl Into<String>) -> Result<T, Refused> {
    Err(Refused::new(reason))
}

/// Whether the file starts with a SELF container's magic.
pub fn is_container(data: &[u8]) -> bool {
    if data.len() < 4 {
        return false;
    }
    let magic = u32_at(data, 0);
    magic == SELF_MAGIC || magic == SELF_MAGIC_KERNEL
}

fn u16_at(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([data[at], data[at + 1]])
}

fn u32_at(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
}

fn u64_at(data: &[u8], at: usize) -> u64 {
    u64::from_le_bytes([
        data[at],
        data[at + 1],
        data[at + 2],
        data[at + 3],
        data[at + 4],
        data[at + 5],
        data[at + 6],
        data[at + 7],
    ])
}

fn put16(data: &mut [u8], at: usize, value: u16) {
    data[at..at + 2].copy_from_slice(&value.to_le_bytes());
}

fn put32(data: &mut [u8], at: usize, value: u32) {
    data[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn put64(data: &mut [u8], at: usize, value: u64) {
    data[at..at + 8].copy_from_slice(&value.to_le_bytes());
}

fn entropy(data: &[u8]) -> f64 {
    if data.is_empty() {
        return 0.0;
    }
    let mut counts = [0usize; 256];
    for byte in data {
        counts[*byte as usize] += 1;
    }
    let length = data.len() as f64;
    let mut total = 0.0;
    for count in counts {
        if count != 0 {
            let share = count as f64 / length;
            total -= share * share.log2();
        }
    }
    total
}

#[derive(Debug, Clone, Copy)]
struct Record {
    flags: u64,
    segment: u64,
    size: u64,
}

#[derive(Debug, Clone)]
struct Header {
    index: usize,
    kind: u32,
    flags: u32,
    offset: u64,
    vaddr: u64,
    size: u64,
    memory: u64,
    align: u64,
    source: u64,
    placed: u64,
    /// The PT_LOAD whose bytes this segment lies in, when it was placed by its vaddr.
    host: Option<usize>,
}

#[derive(Debug, Clone, Copy)]
struct Region {
    id: usize,
    old: u64,
    size: u64,
    vaddr: u64,
    align: u64,
    new: u64,
}

fn read_records(data: &[u8]) -> Vec<Record> {
    let mut records = Vec::new();
    let mut offset = RECORD_OFFSET;
    let length = data.len() as u64;
    while offset + RECORD_SIZE <= FIRST_REGION {
        let flags = u64_at(data, offset);
        let segment = u64_at(data, offset + 8);
        let size = u64_at(data, offset + 16);
        let size_again = u64_at(data, offset + 24);
        if size == 0 || size != size_again {
            break;
        }
        if segment >= length || segment < 0x350 || segment % 0x10 != 0 {
            break;
        }
        if size > length {
            break;
        }
        records.push(Record {
            flags,
            segment,
            size,
        });
        offset += RECORD_SIZE;
    }
    records
}

/// The smallest offset at or after `cursor` congruent to `vaddr` modulo `alignment` (a power
/// of two, or 1).
fn placement(cursor: u64, vaddr: u64, alignment: u64) -> u64 {
    if alignment <= 1 {
        return cursor;
    }
    cursor.wrapping_add(vaddr.wrapping_sub(cursor) & (alignment - 1))
}

fn find_elf(data: &[u8]) -> Option<usize> {
    data.windows(4).position(|window| window == b"\x7fELF")
}

fn parse_elf(data: &[u8]) -> Result<(usize, [u8; 0x40], Vec<Header>), Refused> {
    let inner = match find_elf(data) {
        Some(inner) => inner,
        None => return refuse("no inner ELF header"),
    };
    if inner + 0x40 > data.len() {
        return refuse("inner ELF header is truncated");
    }
    let mut header = [0u8; 0x40];
    header.copy_from_slice(&data[inner..inner + 0x40]);
    if header[4] != 2 || header[5] != 1 {
        return refuse("inner ELF is not 64-bit little-endian");
    }
    let program_offset = u64_at(&header, 0x20);
    let entry_size = u16_at(&header, 0x36);
    let count = u16_at(&header, 0x38) as usize;
    if entry_size != 56 || count == 0 {
        return refuse(format!(
            "program header table is {count} entries of {entry_size} bytes"
        ));
    }
    if program_offset < header.len() as u64 {
        return refuse("ELF program header table overlaps the ELF header");
    }
    let table_start = match (inner as u64).checked_add(program_offset) {
        Some(value) => value,
        None => return refuse("ELF program header table does not fit the file"),
    };
    let table_end = match table_start.checked_add((count * 56) as u64) {
        Some(value) => value,
        None => return refuse("ELF program header table does not fit the file"),
    };
    if table_end > data.len() as u64 {
        return refuse("ELF program header table does not fit the file");
    }
    let table_start = table_start as usize;

    let mut headers = Vec::with_capacity(count);
    for index in 0..count {
        let at = table_start + index * 56;
        let kind = u32_at(data, at);
        let flags = u32_at(data, at + 4);
        let file_offset = u64_at(data, at + 8);
        let vaddr = u64_at(data, at + 16);
        let file_size = u64_at(data, at + 32);
        let memory_size = u64_at(data, at + 40);
        let alignment = u64_at(data, at + 48);
        if kind == PT_LOAD {
            if file_size > memory_size {
                return refuse(format!("segment {index} file size exceeds memory size"));
            }
            if alignment != 0 && alignment & (alignment - 1) != 0 {
                return refuse(format!("segment {index} alignment is not a power of two"));
            }
            let (sum, wrapped) = vaddr.overflowing_add(memory_size);
            if wrapped && sum != 0 {
                return refuse(format!("segment {index} memory range exceeds ELF64"));
            }
        }
        headers.push(Header {
            index,
            kind,
            flags,
            offset: file_offset,
            vaddr,
            size: file_size,
            memory: memory_size,
            align: alignment,
            source: file_offset,
            placed: 0,
            host: None,
        });
    }
    Ok((inner, header, headers))
}

fn load_for(headers: &[Header], vaddr: u64, size: u64) -> Option<usize> {
    let mut found = None;
    for (index, header) in headers.iter().enumerate() {
        if header.kind != PT_LOAD {
            continue;
        }
        let end = header.vaddr.wrapping_add(header.memory);
        if header.memory != 0
            && header.vaddr <= vaddr
            && (vaddr < end || (size == 0 && vaddr == end))
        {
            found = Some(index);
        }
    }
    found
}

fn place_segments(data: &[u8], headers: &mut [Header], records: &[Record]) -> Result<(), Refused> {
    let length = data.len() as u64;
    let mut used = vec![false; records.len()];
    let mut placed = vec![false; headers.len()];

    for (index, record) in records.iter().enumerate() {
        let target = (record.flags >> RECORD_SEGMENT_SHIFT) as usize;
        if record.flags & RECORD_HAS_SEGMENT != 0
            && target < headers.len()
            && !placed[target]
            && headers[target].size == record.size
        {
            headers[target].source = record.segment;
            placed[target] = true;
            used[index] = true;
        }
    }

    // A recorded non-load segment at vaddr 0 has no vaddr to find; the segments after it are
    // the bytes that follow it in the container.
    let recorded: Vec<usize> = headers
        .iter()
        .enumerate()
        .filter(|(index, header)| {
            placed[*index] && header.vaddr == 0 && header.kind != PT_LOAD
        })
        .map(|(index, _)| index)
        .collect();
    if let Some(last) = recorded
        .iter()
        .copied()
        .max_by(|left, right| headers[*left].offset.cmp(&headers[*right].offset))
    {
        let mut cursor = headers[last].source + headers[last].size;
        let mut trailing: Vec<usize> = headers
            .iter()
            .enumerate()
            .filter(|(index, header)| {
                !placed[*index]
                    && header.vaddr == 0
                    && header.kind != PT_LOAD
                    && header.size != 0
                    && header.offset > headers[last].offset
            })
            .map(|(index, _)| index)
            .collect();
        trailing.sort_by_key(|index| headers[*index].offset);
        for index in trailing {
            placed[index] = true;
            if headers[index].kind == PT_NOTE {
                headers[index].source = 0;
                headers[index].size = 0;
                continue;
            }
            headers[index].source = cursor;
            cursor += headers[index].size;
            if cursor > length {
                headers[index].source = 0;
                headers[index].size = 0;
            }
        }
    }

    for index in 0..headers.len() {
        if headers[index].kind != PT_LOAD {
            continue;
        }
        if headers[index].size == 0 || placed[index] {
            continue;
        }
        if let Some((record_index, _)) = records.iter().enumerate().find(|(record_index, record)| {
            !used[*record_index] && record.size == headers[index].size
        }) {
            used[record_index] = true;
            headers[index].source = records[record_index].segment;
        }
    }

    // (offset in the ELF, shift to the container offset) of the last placed segment.
    let mut tail: Option<(u64, i64)> = None;
    for index in 0..headers.len() {
        if headers[index].kind == PT_LOAD {
            continue;
        }
        if placed[index] {
            if headers[index].size != 0
                && (tail.is_none() || headers[index].offset > tail.unwrap().0)
            {
                tail = Some((
                    headers[index].offset,
                    headers[index].source.wrapping_sub(headers[index].offset) as i64,
                ));
            }
            continue;
        }
        if headers[index].vaddr != 0 {
            let host = match load_for(headers, headers[index].vaddr, headers[index].size) {
                Some(host) => host,
                None => {
                    if headers[index].size == 0 {
                        headers[index].source = 0;
                        continue;
                    }
                    return refuse(format!(
                        "segment {index} vaddr 0x{:x} is in no PT_LOAD",
                        headers[index].vaddr
                    ));
                }
            };
            let offset = headers[index].vaddr - headers[host].vaddr;
            if headers[index].size != 0
                && (offset > headers[host].size
                    || headers[index].size > headers[host].size - offset)
            {
                return refuse(format!(
                    "segment {index} does not fit the file-backed range of PT_LOAD {host}"
                ));
            }
            // In the part of the PT_LOAD with no file bytes (.bss): nothing to copy.
            if headers[host].size == 0 || offset > headers[host].size {
                headers[index].source = 0;
                continue;
            }
            headers[index].host = Some(host);
            headers[index].source = headers[host].source + offset;
            if tail.is_none() || headers[index].offset > tail.unwrap().0 {
                tail = Some((
                    headers[index].offset,
                    headers[index].source.wrapping_sub(headers[index].offset) as i64,
                ));
            }
        } else if headers[index].size != 0 {
            headers[index].source = headers[index]
                .offset
                .wrapping_add(tail.map(|(_, shift)| shift as u64).unwrap_or(0));
            if headers[index].source > length {
                headers[index].source = length;
            }
            let keep = length - headers[index].source;
            headers[index].size = headers[index].size.min(keep);
            headers[index].memory = headers[index].memory.min(keep);
        }
    }

    for index in 0..headers.len() {
        if headers[index].kind == PT_LOAD && headers[index].size == 0 {
            continue;
        }
        if headers[index].source > length
            || headers[index].size > length - headers[index].source
        {
            return refuse(format!("segment {index} does not fit the file"));
        }
    }
    Ok(())
}

fn check_decrypted(data: &[u8], headers: &[Header]) -> Result<(), Refused> {
    let loaded: Vec<&Header> = headers
        .iter()
        .filter(|header| header.kind == PT_LOAD && header.size != 0)
        .collect();
    let mut encrypted: Vec<(usize, u64, f64)> = Vec::new();
    for header in &loaded {
        let start = header.source as usize;
        let end = start + header.size.min(ENTROPY_SAMPLE) as usize;
        let value = entropy(&data[start..end]);
        if value >= ENTROPY_LIMIT {
            encrypted.push((header.index, header.source, value));
        }
    }
    if !encrypted.is_empty() && encrypted.len() == loaded.len() {
        let listed = encrypted
            .iter()
            .map(|(index, source, value)| {
                format!("segment {index} at 0x{source:x} ({value:.2} bits per byte)")
            })
            .collect::<Vec<_>>()
            .join(", ");
        return refuse("every load segment looks encrypted: ".to_string() + &listed);
    }
    Ok(())
}

fn region_containing(regions: &[Region], offset: u64, size: u64) -> Option<usize> {
    regions
        .iter()
        .position(|region| {
            region.old <= offset && offset.saturating_add(size) <= region.old + region.size
        })
}

/// Unwraps a decrypted SELF or fSELF container into a clean ELF.
pub fn unwrap(data: &[u8]) -> Result<Vec<u8>, Refused> {
    if data.len() < FIRST_REGION {
        return refuse("file is smaller than the SELF header area");
    }
    let magic = u32_at(data, 0);
    if magic != SELF_MAGIC && magic != SELF_MAGIC_KERNEL {
        return refuse(format!("not a SELF container (magic 0x{magic:x})"));
    }

    let records = read_records(data);
    let (_, elf_header, mut headers) = parse_elf(data)?;
    place_segments(data, &mut headers, &records)?;
    check_decrypted(data, &headers)?;

    let mut regions: Vec<Region> = Vec::new();
    let mut load_regions: Vec<Option<usize>> = vec![None; headers.len()];
    for index in 0..headers.len() {
        if headers[index].kind == PT_LOAD && headers[index].size != 0 {
            let id = regions.len();
            regions.push(Region {
                id,
                old: headers[index].source,
                size: headers[index].size,
                vaddr: headers[index].vaddr,
                align: headers[index].align,
                new: 0,
            });
            load_regions[index] = Some(id);
        }
    }

    for index in 0..headers.len() {
        if headers[index].kind == PT_LOAD || headers[index].size == 0 {
            continue;
        }
        if region_containing(&regions, headers[index].source, headers[index].size).is_none() {
            let id = regions.len();
            regions.push(Region {
                id,
                old: headers[index].source,
                size: headers[index].size,
                vaddr: headers[index].vaddr,
                align: headers[index].align,
                new: 0,
            });
        }
    }

    // Stable, as Python's sort is: regions with the same container offset keep their order.
    regions.sort_by_key(|region| region.old);
    let program_offset = u64_at(&elf_header, 0x20);
    let mut cursor = FIRST_REGION as u64;
    let table_end = program_offset + (headers.len() * 56) as u64;
    if table_end > cursor {
        cursor = table_end;
    }
    let mut padding: u64 = 0;
    for region in &mut regions {
        let alignment = if region.align != 0 && region.align & (region.align - 1) == 0 {
            region.align
        } else {
            1
        };
        let placed = placement(cursor, region.vaddr, alignment);
        padding = padding.saturating_add(placed.saturating_sub(cursor));
        region.new = placed;
        cursor = placed + region.size;
    }

    let mut empty_end = cursor;
    for header in &headers {
        if header.kind == PT_LOAD && header.size == 0 {
            empty_end = empty_end.max(header.vaddr % header.align.max(1));
        }
    }
    padding = padding.saturating_add(empty_end.saturating_sub(cursor));
    if padding > MAX_ALIGNMENT_PADDING {
        return refuse(format!(
            "segment alignment requires more than {MAX_ALIGNMENT_PADDING} bytes of output padding"
        ));
    }
    cursor = empty_end;
    let length = usize::try_from(cursor)
        .map_err(|_| Refused::new("the unwrapped ELF is larger than this machine can address"))?;

    let mut result = vec![0u8; length];
    for region in &regions {
        let from = region.old as usize;
        let to = region.new as usize;
        let size = region.size as usize;
        result[to..to + size].copy_from_slice(&data[from..from + size]);
    }

    for index in 0..headers.len() {
        if headers[index].size == 0
            && (headers[index].kind == PT_LOAD || headers[index].source == 0)
        {
            headers[index].placed = if headers[index].kind == PT_LOAD {
                headers[index].vaddr % headers[index].align.max(1)
            } else {
                0
            };
            continue;
        }
        let host = if headers[index].kind == PT_LOAD {
            Some(index)
        } else {
            headers[index].host
        };
        let region = host
            .and_then(|host| load_regions[host])
            .or_else(|| {
                region_containing(&regions, headers[index].source, headers[index].size)
                    .map(|position| regions[position].id)
            });
        headers[index].placed = region
            .and_then(|id| {
                regions
                    .iter()
                    .find(|region| region.id == id)
                    .map(|region| region.new + (headers[index].source - region.old))
            })
            .unwrap_or(headers[index].source);
        if headers[index].placed + headers[index].size > result.len() as u64 {
            return refuse(format!("segment {index} escaped the output"));
        }
    }

    result[..0x40].copy_from_slice(&elf_header);
    put64(&mut result, 0x28, 0);
    put16(&mut result, 0x3C, 0);
    put16(&mut result, 0x3E, 0);
    for header in &headers {
        let at = program_offset as usize + header.index * 56;
        put32(&mut result, at, header.kind);
        put32(&mut result, at + 4, header.flags);
        put64(&mut result, at + 8, header.placed);
        put64(&mut result, at + 16, header.vaddr);
        put64(&mut result, at + 24, header.vaddr);
        put64(&mut result, at + 32, header.size);
        put64(&mut result, at + 40, header.memory);
        put64(&mut result, at + 48, header.align);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy)]
    struct Segment {
        kind: u32,
        vaddr: u64,
        size: u64,
        memory: Option<u64>,
        align: u64,
        /// Where its bytes sit in the container, with a record pointing there; None for none.
        at: Option<u64>,
    }

    impl Segment {
        fn load(vaddr: u64, size: u64, at: u64) -> Self {
            Self {
                kind: PT_LOAD,
                vaddr,
                size,
                memory: None,
                align: 0x10,
                at: Some(at),
            }
        }
    }

    /// A SELF: magic, a record per segment with bytes, the inner ELF at 0x100 with its program
    /// headers, and bytes from 0x400 on.
    fn container(segments: &[Segment], elf_class: u8, program_offset: u64, length: usize) -> Vec<u8> {
        let end = segments
            .iter()
            .filter_map(|segment| segment.at.map(|at| (at + segment.size) as usize))
            .max()
            .unwrap_or(0x400);
        let mut data = vec![0u8; length.max(end).max(0x400)];
        for index in 0x400..data.len() {
            // Low entropy, so a large synthetic segment is not mistaken for ciphertext.
            data[index] = (index % 32) as u8;
        }
        put32(&mut data, 0, SELF_MAGIC);
        let mut record = 0x40;
        for (index, segment) in segments.iter().enumerate() {
            let Some(at) = segment.at else { continue };
            put64(
                &mut data,
                record,
                RECORD_HAS_SEGMENT | (index as u64) << RECORD_SEGMENT_SHIFT,
            );
            put64(&mut data, record + 8, at);
            put64(&mut data, record + 16, segment.size);
            put64(&mut data, record + 24, segment.size);
            record += 0x20;
        }
        let inner = 0x100;
        for (index, segment) in segments.iter().enumerate() {
            let at = inner + program_offset as usize + index * 56;
            if at + 56 > 0x400 {
                break;
            }
            put32(&mut data, at, segment.kind);
            put32(&mut data, at + 4, 4);
            put64(&mut data, at + 8, segment.at.unwrap_or(0));
            put64(&mut data, at + 16, segment.vaddr);
            put64(&mut data, at + 32, segment.size);
            put64(&mut data, at + 40, segment.memory.unwrap_or(segment.size));
            put64(&mut data, at + 48, segment.align);
        }
        data[inner..inner + 4].copy_from_slice(b"\x7fELF");
        data[inner + 4] = elf_class;
        data[inner + 5] = 1;
        data[inner + 6] = 1;
        put16(&mut data, inner + 0x12, 62);
        put32(&mut data, inner + 0x14, 1);
        put16(&mut data, inner + 0x34, 64);
        put64(&mut data, inner + 0x20, program_offset);
        put16(&mut data, inner + 0x36, 56);
        put16(&mut data, inner + 0x38, segments.len() as u16);
        data
    }

    fn defaults(segments: &[Segment]) -> Vec<u8> {
        container(segments, 2, 0x40, 0)
    }

    fn programs(elf: &[u8]) -> Vec<(u32, u64, u64, u64, u64)> {
        let offset = u64_at(elf, 0x20) as usize;
        let count = u16_at(elf, 0x38) as usize;
        (0..count)
            .map(|index| {
                let at = offset + index * 56;
                (
                    u32_at(elf, at),
                    u64_at(elf, at + 8),
                    u64_at(elf, at + 16),
                    u64_at(elf, at + 32),
                    u64_at(elf, at + 48),
                )
            })
            .collect()
    }

    #[test]
    fn a_segment_lands_at_the_first_offset_its_alignment_allows() {
        let data = defaults(&[
            Segment::load(0, 0x50, 0x400),
            Segment {
                align: 0x4000,
                ..Segment::load(0x4500, 0x20, 0x460)
            },
        ]);
        let elf = unwrap(&data).expect("unwrap");
        let programs = programs(&elf);
        assert_eq!(programs[0].1, 0x400);
        assert_eq!(programs[1].1, 0x500);
        assert_eq!(elf.len(), 0x520);
        for program in &programs {
            assert_eq!(program.1 % program.4, program.2 % program.4);
        }
        assert_eq!(&elf[0x500..0x520], &data[0x460..0x480]);
        assert_eq!(placement(0x450, 0x4500, 0x4000), 0x500);
        assert_eq!(placement(0x4200, 0x4100, 0x4000), 0x8100);
        assert_eq!(placement(0x451, 0x9, 1), 0x451);
    }

    #[test]
    fn a_segment_moves_with_its_own_load() {
        let data = defaults(&[
            Segment::load(0, 0x200, 0x400),
            Segment::load(0x1000, 0x80, 0x480),
            Segment {
                kind: 2,
                vaddr: 0x1010,
                size: 0x10,
                memory: None,
                align: 0x10,
                at: None,
            },
        ]);
        let elf = unwrap(&data).expect("unwrap");
        let programs = programs(&elf);
        assert_eq!(programs[1].1, 0x600);
        assert_eq!(programs[2].1, 0x610);
        assert_eq!(&elf[0x610..0x620], &data[0x490..0x4A0]);
    }

    #[test]
    fn a_segment_in_bss_has_no_file_bytes() {
        let data = defaults(&[
            Segment {
                memory: Some(0x400),
                ..Segment::load(0, 0x40, 0x400)
            },
            Segment {
                kind: 7,
                vaddr: 0x200,
                size: 0,
                memory: Some(0x20),
                align: 0x10,
                at: None,
            },
        ]);
        let programs = programs(&unwrap(&data).expect("unwrap"));
        assert_eq!(programs[1].1, 0);
        assert_eq!(programs[1].3, 0);
    }

    #[test]
    fn what_is_refused() {
        let overlapping = container(&[Segment::load(0, 0x50, 0x400)], 2, 0x20, 0);
        assert!(unwrap(&overlapping)
            .unwrap_err()
            .0
            .contains("overlaps the ELF header"));
        let narrow = container(&[Segment::load(0, 0x50, 0x400)], 1, 0x40, 0);
        assert!(unwrap(&narrow).unwrap_err().0.contains("64-bit"));
        let padded = container(
            &[Segment {
                align: 0x800_0000,
                ..Segment::load(0x7FF_F000, 0x40, 0x400)
            }],
            2,
            0x40,
            0,
        );
        assert!(unwrap(&padded).unwrap_err().0.contains("padding"));
        let mut plain = defaults(&[Segment::load(0, 0x50, 0x400)]);
        put32(&mut plain, 0, 0x464C_457F);
        assert!(unwrap(&plain).is_err());
    }

    #[test]
    fn a_plain_module_moves_its_file_backed_segments() {
        let data = defaults(&[
            Segment {
                align: 0x4000,
                ..Segment::load(0, 0x300, 0x400)
            },
            Segment {
                memory: Some(0x2000),
                align: 0x4000,
                ..Segment::load(0x4300, 0x120, 0x700)
            },
            Segment {
                kind: 2,
                vaddr: 0x4310,
                size: 0x40,
                memory: None,
                align: 0x10,
                at: None,
            },
        ]);
        let elf = unwrap(&data).expect("unwrap");
        let programs = programs(&elf);
        assert_eq!(programs[0].1, 0x4000);
        assert_eq!(programs[1].1, 0x4300);
        assert_eq!(programs[2].1, 0x4310);
        assert_eq!(&elf[0x4000..0x4300], &data[0x400..0x700]);
    }
}
