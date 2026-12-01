//! Read-only Unreal Engine `.pak` archives (versions 3 to 11, UE 4.x and 5.x).
//!
//! The footer is found from the end of the file, then the old index (versions 3 to 9) or the
//! encoded entries and directory index of 4.26 and later (versions 10 and 11) is read. Files are
//! stored or compressed in zlib blocks. An encrypted index, encrypted files and compression other
//! than zlib (Oodle) cannot be read without the game's own key or codec.
//!
//! Every offset, length and allocation made from the archive is checked against the file's length
//! and a fixed cap. A malformed archive returns an error; it never indexes out of bounds or asks
//! for memory the archive does not have.

use flate2::read::DeflateDecoder;
use std::collections::BTreeMap;
use std::fmt;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

/// The footer magic, `PKG` in Unreal's byte order.
pub const MAGIC: u32 = 0x5A6F_12E1;

const FOOTER_LENGTH: usize = 44;
const MAX_FOOTER: u64 = 1024;
/// The index and directory index are read whole; real archives keep them far below this.
const MAX_INDEX: u64 = 256 * 1024 * 1024;
/// One extracted file at a time. `pak-read` returns the requested file to Swift.
const MAX_ENTRY: u64 = 1024 * 1024 * 1024;
/// A compressed block is normally tens of kilobytes; this bounds a hostile one.
const MAX_BLOCK: u64 = 64 * 1024 * 1024;
const MAX_BLOCKS: usize = 65536;
const MAX_ENTRIES: usize = 1_000_000;
const MAX_NAME: i64 = 1 << 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    message: String,
}

impl Error {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.message.fmt(formatter)
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::new(error.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// What a pak holds, without opening its files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Info {
    pub version: u32,
    pub mount: String,
    pub paths: Vec<String>,
}

#[derive(Debug, Clone)]
struct Entry {
    offset: i64,
    size: i64,
    uncompressed: i64,
    method: u32,
    encrypted: bool,
    /// Compressed blocks, from and to, relative to the entry's start.
    blocks: Vec<(i64, i64)>,
    header_size: i64,
}

/// An opened pak. Files are read on demand; the archive itself is never written.
#[derive(Debug)]
pub struct Pak {
    file: File,
    len: u64,
    version: u32,
    mount: String,
    methods: Vec<String>,
    entries: BTreeMap<String, Entry>,
}

impl Pak {
    /// Opens `path` and reads its index. Returns a useful error for a truncated or malformed
    /// archive, a non-pak, an encrypted index, or an unsupported version.
    pub fn open(path: &Path) -> Result<Self> {
        let mut file = File::open(path)
            .map_err(|error| Error::new(format!("cannot read {}: {error}", path.display())))?;
        let len = file.metadata()?.len();
        if len < FOOTER_LENGTH as u64 {
            return Err(Error::new("not an Unreal pak"));
        }
        let tail_length = len.min(MAX_FOOTER);
        let tail = read_exact_at(
            &mut file,
            len - tail_length,
            usize::try_from(tail_length).unwrap(),
        )?;
        let (position, version) =
            find_footer(&tail).ok_or_else(|| Error::new("not an Unreal pak"))?;
        if !(3..=11).contains(&version) {
            return Err(Error::new(format!(
                "the pak version {version} is not supported (3 to 11)"
            )));
        }
        if version >= 4 && position >= 1 && tail[position - 1] != 0 {
            return Err(Error::new("the pak's index is encrypted"));
        }
        let index_offset = i64_at(&tail, position + 8);
        let index_size = i64_at(&tail, position + 16);
        let mut names = Vec::new();
        let mut cursor = position
            .checked_add(FOOTER_LENGTH)
            .and_then(|position| position.checked_add(if version == 9 { 1 } else { 0 }))
            .ok_or_else(|| Error::new("the pak's footer is out of the file"))?;
        if version >= 8 {
            while cursor + 32 <= tail.len() {
                let slot = &tail[cursor..cursor + 32];
                let end = slot
                    .iter()
                    .position(|byte| *byte == 0)
                    .unwrap_or(slot.len());
                names.push(String::from_utf8_lossy(&slot[..end]).into_owned());
                cursor += 32;
            }
        }
        let (index_start, index_length) =
            checked_range(index_offset, index_size, len, MAX_INDEX)
                .ok_or_else(|| Error::new("the pak's index is out of the file"))?;
        let index = read_exact_at(&mut file, index_start, index_length)?;
        let mut reader = Slice::new(&index);
        let mount = reader.string()?;
        let entries = if version < 10 {
            read_old_index(&mut reader, version, &mount)?
        } else {
            read_large_index(&mut reader, version, &mount, len, &mut file)?
        };
        Ok(Self {
            file,
            len,
            version,
            mount,
            methods: names,
            entries,
        })
    }

    pub fn version(&self) -> u32 {
        self.version
    }

    /// The mount point the archive's paths are under.
    pub fn mount(&self) -> &str {
        &self.mount
    }

    /// Every path in the archive, sorted lexicographically.
    pub fn paths(&self) -> Vec<String> {
        self.entries.keys().cloned().collect()
    }

    pub fn info(&self) -> Info {
        Info {
            version: self.version,
            mount: self.mount.clone(),
            paths: self.paths(),
        }
    }

    /// The file whose path ends with `suffix`, no matter the case. The shortest matching path is
    /// chosen, as the Swift reader did. Returns the file's extracted bytes.
    pub fn file_ending_with(&mut self, suffix: &str) -> Result<Option<Vec<u8>>> {
        let lower = suffix.to_lowercase();
        let path = self
            .entries
            .keys()
            .filter(|path| path.to_lowercase().ends_with(&lower))
            .min_by_key(|path| path.len())
            .cloned();
        match path {
            Some(path) => self.file(&path).map(Some),
            None => Ok(None),
        }
    }

    /// One entry's extracted bytes. A stored entry is read directly; a zlib entry is inflated
    /// block by block, never past its declared uncompressed size.
    pub fn file(&mut self, path: &str) -> Result<Vec<u8>> {
        let entry = self
            .entries
            .get(path)
            .cloned()
            .ok_or_else(|| Error::new(format!("{path} is not in the pak")))?;
        if entry.encrypted {
            return Err(Error::new(format!("{path} is encrypted")));
        }
        if entry.offset < 0 {
            return Err(Error::new(format!("{path} has a negative offset")));
        }
        let start = entry
            .offset
            .checked_add(entry.header_size)
            .ok_or_else(|| Error::new(format!("{path} has an offset past the file")))?;
        if entry.method == 0 {
            let (start, length) = checked_range(start, entry.size, self.len, MAX_ENTRY)
                .ok_or_else(|| Error::new(format!("{path} is past the end of the pak")))?;
            return read_exact_at(&mut self.file, start, length);
        }

        let method = if entry.method >= 1 && (entry.method as usize) <= self.methods.len() {
            self.methods[entry.method as usize - 1].to_lowercase()
        } else if self.version < 8 && entry.method == 1 {
            "zlib".to_string()
        } else {
            String::new()
        };
        if method != "zlib" {
            return Err(Error::new(format!(
                "{path} is compressed with {}",
                if method.is_empty() {
                    "an unknown method"
                } else {
                    &method
                }
            )));
        }
        let uncompressed = usize::try_from(entry.uncompressed)
            .map_err(|_| Error::new(format!("{path} has a negative uncompressed size")))?;
        if uncompressed as u64 > MAX_ENTRY {
            return Err(Error::new(format!("{path} is larger than the read limit")));
        }
        if entry.size < 0 {
            return Err(Error::new(format!("{path} has a negative compressed size")));
        }
        let mut data = Vec::with_capacity(uncompressed.min(MAX_ENTRY as usize));
        let entry_data_end = entry
            .header_size
            .checked_add(entry.size)
            .ok_or_else(|| Error::new(format!("{path} has an invalid compressed size")))?;
        for (block_start, block_end) in &entry.blocks {
            if *block_start < entry.header_size
                || *block_end < *block_start
                || *block_end > entry_data_end
            {
                return Err(Error::new(format!(
                    "{path} has an invalid compressed block"
                )));
            }
            let length = *block_end - *block_start;
            if length as u64 > MAX_BLOCK {
                return Err(Error::new(format!(
                    "{path} has an oversized compressed block"
                )));
            }
            let at = entry
                .offset
                .checked_add(*block_start)
                .ok_or_else(|| Error::new(format!("{path} has a block past the pak")))?;
            let (at, length) = checked_range(at, length, self.len, MAX_BLOCK)
                .ok_or_else(|| Error::new(format!("{path} has a block past the pak")))?;
            let block = read_exact_at(&mut self.file, at, length)?;
            let remaining = uncompressed
                .checked_sub(data.len())
                .ok_or_else(|| Error::new(format!("{path} expands past its size")))?;
            let inflated = inflate_block(&block, remaining)
                .map_err(|error| Error::new(format!("{path}: {error}")))?;
            data.extend_from_slice(&inflated);
        }
        if data.len() != uncompressed {
            return Err(Error::new(format!(
                "{path} expands to {} bytes, not {}",
                data.len(),
                uncompressed
            )));
        }
        Ok(data)
    }
}

fn find_footer(tail: &[u8]) -> Option<(usize, u32)> {
    if tail.len() < FOOTER_LENGTH {
        return None;
    }
    for position in (0..=tail.len() - FOOTER_LENGTH).rev() {
        if u32_at(tail, position) == MAGIC {
            let version = u32_at(tail, position + 4);
            if (3..=11).contains(&version) {
                return Some((position, version));
            }
        }
    }
    None
}

fn read_old_index(
    reader: &mut Slice<'_>,
    version: u32,
    mount: &str,
) -> Result<BTreeMap<String, Entry>> {
    let count = count(reader.i32()?)?;
    let mut entries = BTreeMap::new();
    for _ in 0..count {
        let name = reader.string()?;
        let entry = read_entry(reader, version)?;
        entries.insert(join(mount, &name), entry);
    }
    Ok(entries)
}

fn read_large_index(
    reader: &mut Slice<'_>,
    version: u32,
    mount: &str,
    file_len: u64,
    file: &mut File,
) -> Result<BTreeMap<String, Entry>> {
    let _ = reader.i32()?;
    let _ = reader.u64()?;
    if reader.u32()? != 0 {
        let _ = reader.i64()?;
        let _ = reader.i64()?;
        reader.skip(20)?;
    }
    if reader.u32()? == 0 {
        return Err(Error::new("the pak has no directory index"));
    }
    let directory_offset = reader.i64()?;
    let directory_size = reader.i64()?;
    reader.skip(20)?;
    let encoded_length = reader.i32()?;
    let encoded = reader.bytes(count(encoded_length)?)?;
    let unencoded_count = count(reader.i32()?)?;
    let mut unencoded = Vec::with_capacity(unencoded_count);
    for _ in 0..unencoded_count {
        unencoded.push(read_entry(reader, version)?);
    }
    let (directory_start, directory_length) =
        checked_range(directory_offset, directory_size, file_len, MAX_INDEX)
            .ok_or_else(|| Error::new("the pak's directory index is out of the file"))?;
    let directory = read_exact_at(file, directory_start, directory_length)?;
    let mut directory = Slice::new(&directory);
    let mut entries = BTreeMap::new();
    for _ in 0..count(directory.i32()?)? {
        let folder = directory.string()?;
        for _ in 0..count(directory.i32()?)? {
            let name = directory.string()?;
            let location = directory.i32()?;
            let entry = if location >= 0 {
                let mut encoded_reader = Slice::at(&encoded, usize::try_from(location).unwrap())?;
                decode_entry(&mut encoded_reader, version)?
            } else {
                let index = i64::from(location)
                    .checked_neg()
                    .and_then(|value| value.checked_sub(1))
                    .and_then(|value| usize::try_from(value).ok())
                    .ok_or_else(|| Error::new("the pak's unencoded entry index is invalid"))?;
                unencoded
                    .get(index)
                    .cloned()
                    .ok_or_else(|| Error::new("the pak's unencoded entry index is out of range"))?
            };
            entries.insert(join(mount, &format!("{folder}{name}")), entry);
        }
    }
    Ok(entries)
}

fn read_entry(reader: &mut Slice<'_>, version: u32) -> Result<Entry> {
    let offset = reader.i64()?;
    let size = reader.i64()?;
    let uncompressed = reader.i64()?;
    let method = if version < 8 {
        (reader.i32()? as u32) & 0x0F
    } else {
        reader.u32()?
    };
    if version <= 1 {
        let _ = reader.i64()?;
    }
    reader.skip(20)?;
    let mut blocks = Vec::new();
    if method != 0 {
        let block_count = count(reader.i32()?)?;
        if block_count > MAX_BLOCKS {
            return Err(Error::new("the pak has too many compressed blocks"));
        }
        blocks.reserve(block_count);
        for _ in 0..block_count {
            blocks.push((reader.i64()?, reader.i64()?));
        }
    }
    let flags = reader.u8()?;
    let _ = reader.u32()?;
    if version < 5 {
        blocks = blocks
            .into_iter()
            .map(|(start, end)| {
                let start = start
                    .checked_sub(offset)
                    .ok_or_else(|| Error::new("the pak has a block before the file"))?;
                let end = end
                    .checked_sub(offset)
                    .ok_or_else(|| Error::new("the pak has a block before the file"))?;
                Ok((start, end))
            })
            .collect::<Result<Vec<_>>>()?;
    }
    Ok(Entry {
        offset,
        size,
        uncompressed,
        method,
        encrypted: flags & 1 != 0,
        header_size: header_size(version, method != 0, blocks.len()),
        blocks,
    })
}

fn decode_entry(reader: &mut Slice<'_>, version: u32) -> Result<Entry> {
    let bits = reader.u32()?;
    // Unreal stores the encoded block size in the low six bits. 0x3F means the
    // full size follows as a u32; it must be consumed even though this reader
    // does not need the value, or every following entry is misaligned.
    if bits & 0x3F == 0x3F {
        let _ = reader.u32()?;
    }
    let block_count = ((bits >> 6) & 0xFFFF) as usize;
    let encrypted = (bits >> 22) & 1 != 0;
    let method = (bits >> 23) & 0x3F;
    let offset = if bits & (1 << 31) != 0 {
        i64::from(reader.u32()?)
    } else {
        reader.i64()?
    };
    let uncompressed = if bits & (1 << 30) != 0 {
        i64::from(reader.u32()?)
    } else {
        reader.i64()?
    };
    let size = if method == 0 {
        uncompressed
    } else if bits & (1 << 29) != 0 {
        i64::from(reader.u32()?)
    } else {
        reader.i64()?
    };
    let header_size = header_size(version, method != 0, block_count);
    let mut blocks = Vec::new();
    if block_count == 1 && !encrypted {
        let end = header_size
            .checked_add(size)
            .ok_or_else(|| Error::new("the pak has an invalid compressed size"))?;
        blocks.push((header_size, end));
    } else if block_count > 0 {
        let mut start = header_size;
        for _ in 0..block_count {
            let length = i64::from(reader.u32()?);
            let end = start
                .checked_add(length)
                .ok_or_else(|| Error::new("the pak has an invalid compressed block"))?;
            blocks.push((start, end));
            start = end
                .checked_add(if encrypted {
                    ((length + 15) & !15) - length
                } else {
                    0
                })
                .ok_or_else(|| Error::new("the pak has an invalid compressed block"))?;
        }
    }
    Ok(Entry {
        offset,
        size,
        uncompressed,
        method,
        encrypted,
        blocks,
        header_size,
    })
}

fn header_size(version: u32, compressed: bool, blocks: usize) -> i64 {
    let mut size: i64 = 8 + 8 + 8 + 4 + 20;
    if version <= 1 {
        size += 8;
    }
    if compressed {
        size += 4 + 16 * i64::try_from(blocks).unwrap_or(i64::MAX);
    }
    size + 1 + 4
}

fn join(mount: &str, path: &str) -> String {
    let mut mount = mount;
    while let Some(rest) = mount.strip_prefix("../") {
        mount = rest;
    }
    let mount = mount.strip_prefix('/').unwrap_or(mount);
    let joined = format!("{mount}{path}");
    // A root directory in the 4.26+ directory index is "/", so the joined path would
    // otherwise begin with a slash and not match `pak-list`'s canonical paths.
    joined
        .strip_prefix('/')
        .map(str::to_string)
        .unwrap_or(joined)
}

fn checked_range(offset: i64, length: i64, file_len: u64, cap: u64) -> Option<(u64, usize)> {
    if offset < 0 || length < 0 {
        return None;
    }
    let length = u64::try_from(length).ok()?;
    if length > cap {
        return None;
    }
    let start = u64::try_from(offset).ok()?;
    let end = start.checked_add(length)?;
    if end > file_len {
        return None;
    }
    Some((start, usize::try_from(length).ok()?))
}

fn count(value: i32) -> Result<usize> {
    if value < 0 {
        return Err(Error::new("the pak has a negative entry count"));
    }
    let count = value as usize;
    if count > MAX_ENTRIES {
        return Err(Error::new("the pak has too many entries"));
    }
    Ok(count)
}

fn read_exact_at(file: &mut File, offset: u64, length: usize) -> Result<Vec<u8>> {
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = vec![0u8; length];
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}

/// Unreal's zlib blocks carry a two-byte zlib header and a four-byte checksum around raw deflate.
/// The header is stripped and the raw decoder stops before the trailing checksum; this matches the
/// Swift reader and accepts a writer whose checksum is only a placeholder.
fn inflate_block(block: &[u8], limit: usize) -> std::result::Result<Vec<u8>, String> {
    if block.len() <= 6 || limit == 0 {
        return Err("a broken compressed block".into());
    }
    let mut decoder = DeflateDecoder::new(&block[2..]);
    let mut output = Vec::with_capacity(limit.min(64 * 1024));
    let mut limited = (&mut decoder).take(u64::try_from(limit).unwrap_or(u64::MAX) + 1);
    limited
        .read_to_end(&mut output)
        .map_err(|_| "a broken compressed block".to_string())?;
    if output.is_empty() || output.len() > limit {
        return Err("a broken compressed block".into());
    }
    Ok(output)
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

fn i64_at(bytes: &[u8], at: usize) -> i64 {
    let mut value = [0u8; 8];
    value.copy_from_slice(&bytes[at..at + 8]);
    i64::from_le_bytes(value)
}

struct Slice<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Slice<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }

    fn at(data: &'a [u8], at: usize) -> Result<Self> {
        if at > data.len() {
            return Err(Error::new("the pak's entry location is out of range"));
        }
        Ok(Self { data, at })
    }

    fn take(&mut self, length: usize) -> Result<&'a [u8]> {
        let end = self
            .at
            .checked_add(length)
            .ok_or_else(|| Error::new("the pak's index ends early"))?;
        if end > self.data.len() {
            return Err(Error::new("the pak's index ends early"));
        }
        let bytes = &self.data[self.at..end];
        self.at = end;
        Ok(bytes)
    }

    fn skip(&mut self, length: usize) -> Result<()> {
        self.take(length).map(|_| ())
    }

    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    fn u32(&mut self) -> Result<u32> {
        let bytes = self.take(4)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn i32(&mut self) -> Result<i32> {
        Ok(self.u32()? as i32)
    }

    fn u64(&mut self) -> Result<u64> {
        let bytes = self.take(8)?;
        let mut value = [0u8; 8];
        value.copy_from_slice(bytes);
        Ok(u64::from_le_bytes(value))
    }

    fn i64(&mut self) -> Result<i64> {
        Ok(self.u64()? as i64)
    }

    fn bytes(&mut self, length: usize) -> Result<Vec<u8>> {
        Ok(self.take(length)?.to_vec())
    }

    /// Unreal's FString: a length counting the final zero, negative for UTF-16.
    fn string(&mut self) -> Result<String> {
        let length = self.i32()?;
        if length == 0 {
            return Ok(String::new());
        }
        if length > 0 {
            if i64::from(length) > MAX_NAME {
                return Err(Error::new("the pak has an oversized name"));
            }
            let bytes = self.take(length as usize)?;
            let end = bytes
                .iter()
                .position(|byte| *byte == 0)
                .unwrap_or(bytes.len());
            return Ok(String::from_utf8_lossy(&bytes[..end]).into_owned());
        }
        let units = i64::from(length)
            .checked_neg()
            .ok_or_else(|| Error::new("the pak has an invalid name length"))?;
        if units > MAX_NAME {
            return Err(Error::new("the pak has an oversized name"));
        }
        let length = usize::try_from(units)
            .ok()
            .and_then(|units| units.checked_mul(2))
            .ok_or_else(|| Error::new("the pak has an invalid name length"))?;
        let raw = self.take(length)?;
        let mut utf16 = Vec::with_capacity(raw.len() / 2);
        for pair in raw.chunks_exact(2) {
            utf16.push(u16::from_le_bytes([pair[0], pair[1]]));
        }
        if utf16.last() == Some(&0) {
            utf16.pop();
        }
        Ok(String::from_utf16_lossy(&utf16))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::ZlibEncoder;
    use flate2::Compression;
    use std::fs;
    use std::io::Write;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    struct Writer {
        version: u32,
        mount: String,
        files: Vec<(String, Vec<u8>, bool)>,
        encrypted_index: bool,
        block_overrun: i64,
        explicit_block_size: Option<u32>,
    }

    impl Writer {
        fn new(version: u32) -> Self {
            Self {
                version,
                mount: "../../../".into(),
                files: Vec::new(),
                encrypted_index: false,
                block_overrun: 0,
                explicit_block_size: None,
            }
        }

        fn add(mut self, path: &str, data: &[u8], zlib: bool) -> Self {
            self.files.push((path.into(), data.to_vec(), zlib));
            self
        }

        fn with_explicit_block_size(mut self, size: u32) -> Self {
            self.explicit_block_size = Some(size);
            self
        }

        fn string(text: &str) -> Vec<u8> {
            let mut bytes = i32::try_from(text.len() + 1)
                .unwrap()
                .to_le_bytes()
                .to_vec();
            bytes.extend_from_slice(text.as_bytes());
            bytes.push(0);
            bytes
        }

        fn entry(
            &self,
            offset: i64,
            size: i64,
            uncompressed: i64,
            method: u32,
            blocks: &[(i64, i64)],
        ) -> Vec<u8> {
            let mut bytes = offset.to_le_bytes().to_vec();
            bytes.extend_from_slice(&size.to_le_bytes());
            bytes.extend_from_slice(&uncompressed.to_le_bytes());
            bytes.extend_from_slice(&(method as i32).to_le_bytes());
            bytes.extend_from_slice(&[0u8; 20]);
            if method != 0 {
                bytes.extend_from_slice(&(blocks.len() as i32).to_le_bytes());
                for (start, end) in blocks {
                    bytes.extend_from_slice(&start.to_le_bytes());
                    bytes.extend_from_slice(&end.to_le_bytes());
                }
            }
            bytes.push(0);
            bytes.extend_from_slice(&(if method != 0 { 65536u32 } else { 0 }).to_le_bytes());
            bytes
        }

        fn zlib(data: &[u8]) -> Vec<u8> {
            let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
            encoder.write_all(data).unwrap();
            encoder.finish().unwrap()
        }

        fn write(&self, path: &Path) {
            type Located = (String, i64, i64, i64, u32, Vec<(i64, i64)>);
            let mut pak = Vec::new();
            let mut located: Vec<Located> = Vec::new();
            for (name, data, compressed) in &self.files {
                let offset = pak.len() as i64;
                let stored = if *compressed {
                    Self::zlib(data)
                } else {
                    data.clone()
                };
                let method = if *compressed { 1 } else { 0 };
                let header_length = self
                    .entry(0, 0, 0, method, if *compressed { &[(0, 0)] } else { &[] })
                    .len() as i64;
                let blocks = if *compressed {
                    // Before version 5 a block position counts from the start of the pak, not
                    // from the entry's start.
                    let base = if self.version < 5 { offset } else { 0 };
                    vec![(
                        base + header_length,
                        base + header_length + stored.len() as i64 + self.block_overrun,
                    )]
                } else {
                    Vec::new()
                };
                pak.extend_from_slice(&self.entry(
                    offset,
                    stored.len() as i64,
                    data.len() as i64,
                    method,
                    &blocks,
                ));
                pak.extend_from_slice(&stored);
                located.push((
                    name.clone(),
                    offset,
                    stored.len() as i64,
                    data.len() as i64,
                    method,
                    blocks,
                ));
            }
            let mut index = Self::string(&self.mount);
            if self.version < 10 {
                index.extend_from_slice(&(located.len() as i32).to_le_bytes());
                for (name, offset, size, uncompressed, method, blocks) in &located {
                    index.extend_from_slice(&Self::string(name));
                    index.extend_from_slice(&self.entry(
                        *offset,
                        *size,
                        *uncompressed,
                        *method,
                        blocks,
                    ));
                }
            } else {
                let mut encoded = Vec::new();
                let mut locations = BTreeMap::new();
                for (name, offset, size, uncompressed, method, blocks) in &located {
                    locations.insert(name.clone(), encoded.len() as i32);
                    let mut bits: u32 = (1 << 31) | (1 << 30) | (1 << 29) | (method << 23);
                    if *method != 0 {
                        bits |= (blocks.len() as u32) << 6 | 32;
                    }
                    let explicit_block = self.explicit_block_size.filter(|_| *method != 0);
                    if explicit_block.is_some() {
                        bits = (bits & !0x3F) | 0x3F;
                    }
                    encoded.extend_from_slice(&bits.to_le_bytes());
                    if let Some(block_size) = explicit_block {
                        encoded.extend_from_slice(&block_size.to_le_bytes());
                    }
                    encoded.extend_from_slice(&u32::try_from(*offset).unwrap().to_le_bytes());
                    encoded.extend_from_slice(&u32::try_from(*uncompressed).unwrap().to_le_bytes());
                    if *method != 0 {
                        encoded.extend_from_slice(&u32::try_from(*size).unwrap().to_le_bytes());
                    }
                }
                let mut folders: BTreeMap<String, Vec<&String>> = BTreeMap::new();
                for (name, _, _, _, _, _) in &located {
                    let folder = name
                        .rfind('/')
                        .map(|at| name[..=at].to_string())
                        .unwrap_or_else(|| "/".into());
                    folders.entry(folder).or_default().push(name);
                }
                let mut directory = Vec::new();
                directory.extend_from_slice(&(folders.len() as i32).to_le_bytes());
                for (folder, names) in &folders {
                    directory.extend_from_slice(&Self::string(folder));
                    directory.extend_from_slice(&(names.len() as i32).to_le_bytes());
                    for name in names {
                        let relative = if folder == "/" {
                            name.as_str()
                        } else {
                            &name[folder.len()..]
                        };
                        directory.extend_from_slice(&Self::string(relative));
                        directory.extend_from_slice(&locations[*name].to_le_bytes());
                    }
                }
                let directory_offset = pak.len() as i64;
                pak.extend_from_slice(&directory);
                index.extend_from_slice(&(located.len() as i32).to_le_bytes());
                index.extend_from_slice(&0u64.to_le_bytes());
                index.extend_from_slice(&0u32.to_le_bytes());
                index.extend_from_slice(&1u32.to_le_bytes());
                index.extend_from_slice(&directory_offset.to_le_bytes());
                index.extend_from_slice(&(directory.len() as i64).to_le_bytes());
                index.extend_from_slice(&[0u8; 20]);
                index.extend_from_slice(&(encoded.len() as i32).to_le_bytes());
                index.extend_from_slice(&encoded);
                index.extend_from_slice(&0i32.to_le_bytes());
            }
            let index_offset = pak.len() as i64;
            pak.extend_from_slice(&index);
            if self.version >= 7 {
                pak.extend_from_slice(&[0u8; 16]);
            }
            pak.push(if self.encrypted_index { 1 } else { 0 });
            pak.extend_from_slice(&MAGIC.to_le_bytes());
            pak.extend_from_slice(&self.version.to_le_bytes());
            pak.extend_from_slice(&index_offset.to_le_bytes());
            pak.extend_from_slice(&(index.len() as i64).to_le_bytes());
            pak.extend_from_slice(&[0u8; 20]);
            if self.version == 9 {
                pak.push(0);
            }
            if self.version >= 8 {
                for name in ["Zlib", "", "", "", ""] {
                    let mut slot = [0u8; 32];
                    slot[..name.len()].copy_from_slice(name.as_bytes());
                    pak.extend_from_slice(&slot);
                }
            }
            fs::write(path, pak).unwrap();
        }
    }

    fn temp(name: &str) -> std::path::PathBuf {
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!("elvora-pak-{}-{number}-{name}", std::process::id()))
    }

    fn sample() -> Vec<(&'static str, Vec<u8>, bool)> {
        vec![
            (
                "Stray/Config/DefaultInput.ini",
                b"[/Script/Engine.InputSettings]\n+ActionMappings=(ActionName=\"Jump\",Key=Gamepad_FaceButton_Bottom)\n".to_vec(),
                false,
            ),
            (
                "Stray/Config/DefaultGame.ini",
                b"[/Script/EngineSettings.GeneralProjectSettings]\nProjectName=Stray\n".repeat(40),
                true,
            ),
            ("Engine/Config/BaseInput.ini", b"engine".to_vec(), false),
            ("Stray/Content/empty.txt", Vec::new(), false),
        ]
    }

    #[test]
    fn reads_versions_three_through_eleven() {
        for version in 3..=11 {
            let path = temp(&format!("v{version}.pak"));
            let mut writer = Writer::new(version);
            for (name, data, compressed) in sample() {
                writer = writer.add(name, &data, compressed);
            }
            writer.write(&path);
            let mut pak = Pak::open(&path).unwrap_or_else(|error| panic!("v{version}: {error}"));
            assert_eq!(pak.version(), version);
            assert_eq!(pak.paths().len(), 4);
            assert_eq!(
                pak.file("Stray/Config/DefaultInput.ini").unwrap(),
                sample()[0].1,
                "stored bytes, v{version}"
            );
            assert_eq!(
                pak.file("Stray/Config/DefaultGame.ini")
                    .unwrap_or_else(|error| panic!("v{version}: {error}")),
                sample()[1].1,
                "zlib bytes, v{version}"
            );
            assert_eq!(
                pak.file("Engine/Config/BaseInput.ini").unwrap(),
                b"engine",
                "stored bytes, v{version}"
            );
            assert!(pak.file("Stray/Content/empty.txt").unwrap().is_empty());
            assert_eq!(
                pak.file_ending_with("config/defaultinput.ini")
                    .unwrap()
                    .as_deref(),
                Some(sample()[0].1.as_slice())
            );
            assert!(pak.file_ending_with("missing.ini").unwrap().is_none());
            let _ = fs::remove_file(path);
        }
    }

    #[test]
    fn encoded_entries_with_an_explicit_block_size_stay_aligned() {
        let path = temp("encoded-block-size.pak");
        let writer = Writer::new(11)
            .with_explicit_block_size(2 * 1024 * 1024)
            .add("Game/a.txt", b"the first encoded entry", true)
            .add("Game/b.txt", b"the second encoded entry", true);
        writer.write(&path);
        let mut pak = Pak::open(&path).unwrap();
        assert_eq!(pak.file("Game/a.txt").unwrap(), b"the first encoded entry");
        assert_eq!(pak.file("Game/b.txt").unwrap(), b"the second encoded entry");
        let _ = fs::remove_file(path);
    }

    #[test]
    fn encoded_root_paths_are_canonical() {
        let path = temp("encoded-root.pak");
        let writer = Writer::new(11).add("DataTableMetadata.json", b"root", false);
        writer.write(&path);
        let mut pak = Pak::open(&path).unwrap();
        assert_eq!(pak.paths(), vec!["DataTableMetadata.json".to_string()]);
        assert_eq!(
            pak.file("DataTableMetadata.json").unwrap(),
            b"root",
            "the canonical path without a leading slash must read the entry"
        );
        let _ = fs::remove_file(path);
    }

    #[test]
    fn an_encrypted_index_is_refused() {
        let path = temp("encrypted.pak");
        let mut writer = Writer::new(11);
        for (name, data, compressed) in sample() {
            writer = writer.add(name, &data, compressed);
        }
        writer.encrypted_index = true;
        writer.write(&path);
        let error = Pak::open(&path).unwrap_err().to_string();
        assert!(error.contains("encrypted"), "{error}");
        let _ = fs::remove_file(path);
    }

    #[test]
    fn non_paks_and_truncated_files_are_errors() {
        let path = temp("not.pak");
        fs::write(&path, vec![7u8; 300]).unwrap();
        assert!(Pak::open(&path).is_err());
        let _ = fs::remove_file(&path);

        let path = temp("truncated.pak");
        let mut writer = Writer::new(11);
        for (name, data, compressed) in sample() {
            writer = writer.add(name, &data, compressed);
        }
        writer.write(&path);
        let bytes = fs::read(&path).unwrap();
        fs::write(&path, &bytes[..bytes.len() / 2]).unwrap();
        assert!(Pak::open(&path).is_err());
        let _ = fs::remove_file(path);
    }

    #[test]
    fn an_offset_past_the_file_is_refused() {
        let path = temp("offset.pak");
        let mut writer = Writer::new(8);
        for (name, data, compressed) in sample() {
            writer = writer.add(name, &data, compressed);
        }
        writer.write(&path);
        let mut bytes = fs::read(&path).unwrap();
        let footer = bytes
            .windows(4)
            .rposition(|window| window == MAGIC.to_le_bytes())
            .unwrap();
        bytes[footer + 8..footer + 16].copy_from_slice(&i64::MAX.to_le_bytes());
        fs::write(&path, &bytes).unwrap();
        assert!(Pak::open(&path).is_err());
        let _ = fs::remove_file(path);
    }

    #[test]
    fn a_broken_zlib_block_is_an_error_not_a_panic() {
        let path = temp("zlib.pak");
        let mut writer = Writer::new(11);
        writer = writer.add("a.txt", b"not a real zlib stream", true);
        writer.write(&path);
        let bytes = fs::read(&path).unwrap();
        let mut broken = bytes.clone();
        let header = writer.entry(0, 0, 0, 1, &[(0, 0)]).len();
        if header + 2 < broken.len() {
            broken[header + 2] ^= 0xFF;
        }
        fs::write(&path, &broken).unwrap();
        let mut pak = Pak::open(&path).unwrap();
        assert!(pak.file("a.txt").is_err());
        let _ = fs::remove_file(path);
    }

    #[test]
    fn a_block_past_the_entry_is_refused() {
        let path = temp("block-overrun.pak");
        let mut writer = Writer::new(8);
        writer = writer.add("a.txt", b"a block must stay inside the entry", true);
        writer.block_overrun = 10;
        writer.write(&path);
        let mut pak = Pak::open(&path).unwrap();
        assert!(
            pak.file("a.txt").is_err(),
            "the block reads past the entry's data"
        );
        let _ = fs::remove_file(path);
    }

    #[test]
    fn the_shortest_suffix_match_wins() {
        let path = temp("suffix.pak");
        let writer = Writer::new(11)
            .add("Game/Config/DefaultInput.ini", b"game", false)
            .add("Long/Game/Config/DefaultInput.ini", b"long", false);
        writer.write(&path);
        let mut pak = Pak::open(&path).unwrap();
        assert_eq!(
            pak.file_ending_with("DefaultInput.ini").unwrap().unwrap(),
            b"game"
        );
        let _ = fs::remove_file(path);
    }
}
