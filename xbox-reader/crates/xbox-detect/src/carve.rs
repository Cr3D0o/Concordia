//! Carving an RPF9 payload: its zlib streams, the gaps between them and the trailer.
//!
//! The table of contents is enciphered, so file starts, names and lengths cannot be read from it.
//! What can be read is the payload itself: streams start with a zlib header (`78 01`, `78 5E`,
//! `78 9C`, `78 DA`) and are stored end to end, with Bink 2 video (`KB2`), texture pools (`RDS5`)
//! and nested RPF9 archives (`9FPR`) among the other bytes. This walker inflates each stream to
//! measure it, continues after the bytes the stream consumed, and records the gaps it cannot
//! attribute as unread. It never writes and never decrypts.

use crate::rpf::{self, Header};
use binary_reader::{BinaryReader, ReadError};
use flate2::{Decompress, FlushDecompress, Status};
use std::collections::BTreeMap;
use std::io::{Read, Seek};
use std::path::Path;

/// Bytes read per step while scanning and inflating.
const CHUNK: usize = 1 << 20;
const INFLATE_CHUNK: usize = 64 << 10;
/// A single stream cannot claim more than this; past it the candidate is treated as unread bytes.
const MAX_INFLATED: u64 = 32 << 30;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Carve {
    /// First payload byte.
    pub start: u64,
    /// First trailer byte.
    pub end: u64,
    /// Payload bytes examined (all of them unless a budget stopped the walk).
    pub scanned: u64,
    /// Set when a budget stopped the walk before `end`.
    pub limit_reached: bool,
    pub streams: u64,
    /// Compressed bytes the streams consumed.
    pub stored: u64,
    /// Bytes the streams inflate to.
    pub inflated: u64,
    pub zero_padding: u64,
    pub unread: u64,
    pub unread_ranges: u64,
    /// `KB2x` signatures found in unread bytes.
    pub bink2: u64,
    /// `9FPR` headers sitting on 4 KiB boundaries in unread bytes.
    pub nested_archives: Vec<u64>,
    /// Inflated stream head -> (streams, inflated bytes).
    pub kinds: BTreeMap<&'static str, (u64, u64)>,
}

impl Carve {
    pub fn payload(&self) -> u64 {
        self.end.saturating_sub(self.start)
    }

    /// Whether every payload byte is either a stream, zero padding or counted as unread.
    pub fn accounted(&self) -> u64 {
        self.stored + self.zero_padding + self.unread
    }
}

struct Gap {
    all_zero: bool,
    bink2: u64,
    nested: Vec<u64>,
}

/// A buffered, read-only window that walks forward without re-reading what it already saw.
struct Scanner<'a, S> {
    reader: &'a mut BinaryReader<S>,
    start: u64,
    end: u64,
    base: u64,
    buffer: Vec<u8>,
    length: usize,
}

impl<'a, S: Read + Seek> Scanner<'a, S> {
    fn new(reader: &'a mut BinaryReader<S>, start: u64, end: u64) -> Self {
        Scanner {
            reader,
            start,
            end,
            base: start,
            buffer: vec![0u8; CHUNK],
            length: 0,
        }
    }

    fn load(&mut self, at: u64) -> Result<(), ReadError> {
        let length = (self.end - at).min(CHUNK as u64) as usize;
        self.reader.read_exact_at(at, &mut self.buffer[..length])?;
        self.base = at;
        self.length = length;
        Ok(())
    }

    fn ensure(&mut self, at: u64) -> Result<(), ReadError> {
        if at < self.base || at >= self.base + self.length as u64 {
            self.load(at)?;
        }
        Ok(())
    }

    fn find(&mut self, from: u64, needle: u8) -> Result<Option<u64>, ReadError> {
        let mut at = from.max(self.start);
        while at < self.end {
            self.ensure(at)?;
            let offset = (at - self.base) as usize;
            if let Some(index) = self.buffer[offset..self.length]
                .iter()
                .position(|byte| *byte == needle)
            {
                return Ok(Some(at + index as u64));
            }
            at = self.base + self.length as u64;
        }
        Ok(None)
    }

    /// Whether a zlib header sits at `at`; checked in the buffer, so a false hit costs no read.
    fn zlib_header(&mut self, at: u64) -> Result<bool, ReadError> {
        if at + 2 > self.end {
            return Ok(false);
        }
        self.ensure(at)?;
        let offset = (at - self.base) as usize;
        if offset + 2 > self.length {
            return Ok(false);
        }
        let (cmf, flg) = (self.buffer[offset], self.buffer[offset + 1]);
        Ok(cmf == 0x78
            && matches!(flg, 0x01 | 0x5E | 0x9C | 0xDA)
            && ((u16::from(cmf) << 8) | u16::from(flg)) % 31 == 0)
    }

    /// Inflates the stream at `at` to measure it. `None` when it is not a valid zlib stream.
    fn stream_at(&mut self, at: u64, limit: u64) -> Result<Option<(u64, u64, Vec<u8>)>, ReadError> {
        let mut decompressor = Decompress::new(true);
        let mut input = vec![0u8; INFLATE_CHUNK];
        let mut output = vec![0u8; INFLATE_CHUNK];
        let mut head = Vec::with_capacity(16);
        let mut from = at;
        loop {
            if from + 2 > limit {
                return Ok(None);
            }
            let length = ((limit - from).min(input.len() as u64)) as usize;
            self.reader.read_exact_at(from, &mut input[..length])?;
            let before_in = decompressor.total_in();
            let before_out = decompressor.total_out();
            let status =
                match decompressor.decompress(&input[..length], &mut output, FlushDecompress::None)
                {
                    Ok(status) => status,
                    Err(_) => return Ok(None),
                };
            let produced = (decompressor.total_out() - before_out) as usize;
            if head.len() < 16 {
                let take = produced.min(16 - head.len());
                head.extend_from_slice(&output[..take]);
            }
            let consumed = decompressor.total_in() - before_in;
            match status {
                Status::StreamEnd => {
                    return Ok(Some((
                        decompressor.total_in(),
                        decompressor.total_out(),
                        head,
                    )))
                }
                _ => {
                    if produced == 0 && consumed == 0 {
                        return Ok(None);
                    }
                    if decompressor.total_out() > MAX_INFLATED {
                        return Ok(None);
                    }
                    from += consumed;
                }
            }
        }
    }

    /// Describes the bytes between two streams: zeros, Bink 2 signatures, nested RPF9 headers.
    fn examine_gap(&mut self, from: u64, to: u64) -> Result<Gap, ReadError> {
        let mut gap = Gap {
            all_zero: true,
            bink2: 0,
            nested: Vec::new(),
        };
        let mut at = from;
        while at < to {
            let length = (to - at).min(CHUNK as u64) as usize;
            self.reader.read_exact_at(at, &mut self.buffer[..length])?;
            let bytes = &self.buffer[..length];
            if gap.all_zero && bytes.iter().any(|byte| *byte != 0) {
                gap.all_zero = false;
            }
            if !gap.all_zero {
                let mut index = 0;
                while index + 4 <= bytes.len() {
                    if bytes[index] == b'K'
                        && bytes[index + 1] == b'B'
                        && bytes[index + 2] == b'2'
                        && bytes[index + 3].is_ascii_lowercase()
                    {
                        gap.bink2 += 1;
                        index += 4;
                    } else {
                        index += 1;
                    }
                }
            }
            let mut boundary = (at + 4095) & !4095;
            while boundary + 4 <= at + length as u64 {
                let index = (boundary - at) as usize;
                if &bytes[index..index + 4] == b"9FPR" {
                    gap.nested.push(boundary);
                }
                boundary += 4096;
            }
            at += length as u64;
        }
        Ok(gap)
    }
}

fn kind_of(head: &[u8]) -> &'static str {
    if head.starts_with(b"KB2") {
        "Bink 2 video"
    } else if head.starts_with(&[0x42, 0x40, 0x00, 0x00]) {
        "graphics page"
    } else if head.starts_with(b"RBF0") {
        "RBF0"
    } else if head.starts_with(b"RDS5") {
        "TTDB pool"
    } else if head.starts_with(b"PSIN") {
        "PSIN"
    } else if head.starts_with(b"0DRP") {
        "page directory"
    } else if head.starts_with(b"<?xml") || head.starts_with(&[0xEF, 0xBB, 0xBF]) {
        "XML"
    } else if head.starts_with(b"RSC") {
        "resource"
    } else {
        "other"
    }
}

/// Walks the payload and counts what it holds. `max_bytes` 0 reads the whole payload.
pub fn carve<S: Read + Seek>(
    reader: &mut BinaryReader<S>,
    header: &Header,
    max_bytes: u64,
) -> Result<Carve, ReadError> {
    let start = header.payload_start();
    let end = header.payload_end();
    let span = end.saturating_sub(start);
    let scanned = if max_bytes == 0 {
        span
    } else {
        span.min(max_bytes)
    };
    let scan_end = start + scanned;
    let mut result = Carve {
        start,
        end,
        scanned,
        limit_reached: scanned < span,
        ..Carve::default()
    };
    let mut scanner = Scanner::new(reader, start, scan_end);
    let mut gap_start = start;
    let mut at = start;
    while at < scan_end {
        let Some(candidate) = scanner.find(at, 0x78)? else {
            break;
        };
        if !scanner.zlib_header(candidate)? {
            at = candidate + 1;
            continue;
        }
        let Some((stored, inflated, head)) = scanner.stream_at(candidate, end)? else {
            at = candidate + 1;
            continue;
        };
        if candidate > gap_start {
            let gap = scanner.examine_gap(gap_start, candidate)?;
            result.record_gap(candidate - gap_start, &gap);
        }
        result.streams += 1;
        result.stored += stored;
        result.inflated += inflated;
        let entry = result.kinds.entry(kind_of(&head)).or_default();
        entry.0 += 1;
        entry.1 += inflated;
        at = candidate + stored.max(2);
        gap_start = at;
    }
    if gap_start < scan_end {
        let gap = scanner.examine_gap(gap_start, scan_end)?;
        result.record_gap(scan_end - gap_start, &gap);
    }
    Ok(result)
}

impl Carve {
    fn record_gap(&mut self, length: u64, gap: &Gap) {
        self.bink2 += gap.bink2;
        self.nested_archives.extend_from_slice(&gap.nested);
        if gap.all_zero {
            self.zero_padding += length;
        } else {
            self.unread += length;
            self.unread_ranges += 1;
        }
    }
}

/// Opens `path` read-only and carves its top-level RPF9 payload. `Ok(None)` when it is not RPF9.
pub fn carve_path(path: &Path, max_bytes: u64) -> Result<Option<Carve>, ReadError> {
    let mut reader = BinaryReader::open(path)?;
    let Some(header) = rpf::read_at(&mut reader, 0)? else {
        return Ok(None);
    };
    Ok(Some(carve(&mut reader, &header, max_bytes)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::io::Write;

    fn zlib(data: &[u8]) -> Vec<u8> {
        let mut encoder =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    }

    fn header(file_length: u64, payload_start: u64, trailer: u32) -> Header {
        Header {
            file_length,
            header_length: payload_start as u32,
            split_offset: 0x40,
            trailer_size: trailer,
            archive_id: 0,
            generation_word: 0x0004_7A00,
            generation_constant: 0x150,
            version: 0x0001_0006,
            declared_count: 0,
            key_id: 0,
            flags: 0x0001_0F01,
            generation_tag: 0x10,
            sentinel: None,
            tag: None,
        }
    }

    /// 0x80 header, four zeros, one stream, eight zeros, one stream, three stray bytes and a
    /// 16-byte trailer.
    fn archive() -> (Vec<u8>, usize, usize) {
        let first = zlib(b"hello");
        let second = zlib(b"world!!!");
        let mut bytes = vec![0u8; 0x80];
        bytes.extend_from_slice(&[0u8; 4]);
        bytes.extend_from_slice(&first);
        bytes.extend_from_slice(&[0u8; 8]);
        bytes.extend_from_slice(&second);
        bytes.extend_from_slice(&[0xAA; 3]);
        bytes.extend_from_slice(&[0u8; 16]);
        (bytes, first.len(), second.len())
    }

    #[test]
    fn counts_streams_padding_unread_bytes_and_the_trailer() {
        let (bytes, first, second) = archive();
        let length = bytes.len() as u64;
        let parsed = header(length, 0x80, 0x10);
        let mut reader = BinaryReader::new(Cursor::new(bytes)).unwrap();
        let carved = carve(&mut reader, &parsed, 0).unwrap();
        assert_eq!(carved.start, 0x80);
        assert_eq!(carved.end, length - 0x10);
        assert_eq!(carved.streams, 2);
        assert_eq!(carved.stored, (first + second) as u64);
        assert_eq!(carved.inflated, 13);
        assert_eq!(carved.zero_padding, 4 + 8);
        assert_eq!((carved.unread, carved.unread_ranges), (3, 1));
        assert_eq!(carved.kinds.get("other"), Some(&(2, 13)));
        assert!(!carved.limit_reached);
        assert_eq!(carved.accounted(), carved.scanned);
    }

    #[test]
    fn a_budget_stops_the_walk_and_is_reported() {
        let (bytes, _, _) = archive();
        let length = bytes.len() as u64;
        let parsed = header(length, 0x80, 0x10);
        let mut reader = BinaryReader::new(Cursor::new(bytes)).unwrap();
        let carved = carve(&mut reader, &parsed, 4).unwrap();
        assert_eq!(carved.scanned, 4);
        assert_eq!(carved.streams, 0);
        assert_eq!(carved.zero_padding, 4);
        assert!(carved.limit_reached);
    }

    #[test]
    fn a_stream_that_does_not_inflate_is_left_as_unread_bytes() {
        let mut bytes = vec![0u8; 0x80];
        // A valid two-byte zlib header followed by garbage.
        bytes.extend_from_slice(&[0x78, 0x9C]);
        bytes.extend_from_slice(&[0xFF; 64]);
        bytes.extend_from_slice(&[0u8; 16]);
        let length = bytes.len() as u64;
        let parsed = header(length, 0x80, 0x10);
        let mut reader = BinaryReader::new(Cursor::new(bytes)).unwrap();
        let carved = carve(&mut reader, &parsed, 0).unwrap();
        assert_eq!(carved.streams, 0);
        assert_eq!(carved.unread, 66);
    }
}
