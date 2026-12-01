//! A game in one file, as ElvoraDevKit's FfpfscPackager writes it: an outer PFS image with a
//! single file `pfs_image.dat`, that file a PFSC container of stored (never compressed) 64 KiB
//! blocks, and in them an inner PFS image holding the dump. So the inner image's bytes are one
//! contiguous slice of the file, and each game file is one contiguous slice of that.
//!
//! Everything about the file is untrusted: every count, offset and size is bounded against the
//! file before use, no read is larger than the bounds below, each inode is visited once (a
//! directory cannot loop and two names cannot share one file), and the bytes the files come to
//! can never exceed the image they sit in.

use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::archive::{self, Plan, Problem, Progress, UnpackError};
use crate::paths::{is_reasonable_png, safe_name, safe_parts};

const MAX_DIRECTORY_BYTES: i64 = 16 * 1024 * 1024;
const MAX_TOTAL_DIRECTORY_BYTES: i64 = 64 * 1024 * 1024;
const MAX_ENTRIES: usize = 500_000;
const MAX_INODES: i64 = 2_000_000;
const MAX_DEPTH: usize = 32;
const MAX_PATH: usize = 1024;
const MAX_PARAMETERS: i64 = 1024 * 1024;
const MAX_ICON: i64 = 8 * 1024 * 1024;
const MAX_ICON_SIDE: u32 = 4096;
const PFSC_MAGIC: u64 = 0x4353_4650;
const PFSC_BLOCK: i64 = 0x10000;
const INODE_SIZE: i64 = 0xA8;
const TABLE_CHUNK: usize = 0x10000;
const CHUNK: usize = 1024 * 1024;
const REPORT_EVERY: i64 = 8 * 1024 * 1024;

#[cfg(target_os = "linux")]
const O_NOFOLLOW: i32 = 0o400000;
#[cfg(not(target_os = "linux"))]
const O_NOFOLLOW: i32 = 0x0100;

/// Why a `.ffpfsc` is not unpacked, or does not read at all.
pub enum Failure {
    Damaged(String),
    Compressed,
    Unsupported(String),
}

fn le(bytes: &[u8], at: usize, width: usize) -> u64 {
    let mut value: u64 = 0;
    for index in 0..width {
        value |= u64::from(bytes[at + index]) << (index * 8);
    }
    value
}

/// A u64 field as a signed size; one past 2^63 cannot be a real size or offset.
fn size_field(bytes: &[u8], at: usize) -> Result<i64, Failure> {
    let value = le(bytes, at, 8);
    i64::try_from(value).map_err(|_| Failure::Damaged("a size is out of range".into()))
}

/// The file opened to read, its bytes read at an offset with `pread`.
struct Source {
    file: File,
    length: i64,
}

impl Source {
    fn open(path: &Path) -> Result<Source, String> {
        let file = File::open(path).map_err(|error| format!("cannot be opened: {error}"))?;
        let length = file
            .metadata()
            .map_err(|error| format!("cannot be read: {error}"))?
            .len() as i64;
        Ok(Source { file, length })
    }

    fn fill(&self, offset: i64, buffer: &mut [u8]) -> Result<(), Failure> {
        let mut position = offset;
        let mut done = 0usize;
        while done < buffer.len() {
            let count = self
                .file
                .read_at(&mut buffer[done..], position as u64)
                .map_err(|error| Failure::Damaged(format!("cannot be read: {error}")))?;
            if count == 0 {
                return Err(Failure::Damaged("ends early".into()));
            }
            position += count as i64;
            done += count;
        }
        Ok(())
    }

    fn bytes(&self, offset: i64, count: usize) -> Result<Vec<u8>, Failure> {
        let mut buffer = vec![0u8; count];
        if count > 0 {
            self.fill(offset, &mut buffer)?;
        }
        Ok(buffer)
    }
}

/// A range of the file; every read is bounded against the range.
#[derive(Clone, Copy)]
struct Slice<'a> {
    source: &'a Source,
    base: i64,
    length: i64,
}

impl<'a> Slice<'a> {
    fn checked(&self, offset: i64, count: i64) -> Result<(), Failure> {
        if offset < 0 || count < 0 || offset > self.length || count > self.length - offset {
            Err(Failure::Damaged("a read lands past the end".into()))
        } else {
            Ok(())
        }
    }

    fn bytes(&self, offset: i64, count: usize) -> Result<Vec<u8>, Failure> {
        self.checked(offset, count as i64)?;
        self.source.bytes(self.base + offset, count)
    }
}

struct Inode {
    number: i64,
    mode: u64,
    flags: u32,
    size: i64,
    start: i64,
}

impl Inode {
    fn is_directory(&self) -> bool {
        self.mode & 0xF000 == 0x4000
    }
    fn is_regular(&self) -> bool {
        self.mode & 0xF000 == 0x8000
    }
    fn is_link(&self) -> bool {
        self.mode & 0xF000 == 0xA000
    }
}

struct Entry {
    inode: i64,
    kind: u64,
    name: Vec<u8>,
}

/// One PFS image, its header checked, its inodes and directories read on demand.
struct Image<'a> {
    slice: Slice<'a>,
    block_size: i64,
    inodes: i64,
    blocks: i64,
    inode_blocks: i64,
    per_block: i64,
}

impl<'a> Image<'a> {
    fn new(slice: Slice<'a>) -> Result<Image<'a>, Failure> {
        if slice.length < 0x400 {
            return Err(Failure::Damaged("too short for a PFS header".into()));
        }
        let header = slice.bytes(0, 0x400)?;
        if le(&header, 0, 8) != 2 || le(&header, 8, 8) != 20_130_315 {
            return Err(Failure::Damaged("not a PFS image".into()));
        }
        let mode = le(&header, 0x1C, 2);
        if mode & !8 != 0 {
            return Err(Failure::Unsupported(
                "signed, encrypted or 64-bit PFS".into(),
            ));
        }
        let block = le(&header, 0x20, 4);
        if !(0x1000..=0x100000).contains(&block) || block & (block - 1) != 0 {
            return Err(Failure::Unsupported(format!("block size {block}")));
        }
        let block_size = block as i64;
        let inodes = size_field(&header, 0x30)?;
        let blocks = size_field(&header, 0x38)?;
        let inode_blocks = size_field(&header, 0x40)?;
        let per_block = block_size / INODE_SIZE;
        if !(3..=MAX_INODES).contains(&inodes) || !(1..=MAX_INODES).contains(&inode_blocks) {
            return Err(Failure::Damaged("impossible inode count".into()));
        }
        if inodes > inode_blocks * per_block {
            return Err(Failure::Damaged("more inodes than the table holds".into()));
        }
        if blocks <= inode_blocks || blocks > slice.length / block_size {
            return Err(Failure::Damaged("the image is larger than the file".into()));
        }
        Ok(Image {
            slice,
            block_size,
            inodes,
            blocks,
            inode_blocks,
            per_block,
        })
    }

    fn inode(&self, number: i64) -> Result<Inode, Failure> {
        if number < 0 || number >= self.inodes {
            return Err(Failure::Damaged("an inode number is out of range".into()));
        }
        let at = (1 + number / self.per_block) * self.block_size
            + (number % self.per_block) * INODE_SIZE;
        let bytes = self.slice.bytes(at, INODE_SIZE as usize)?;
        let size = size_field(&bytes, 8)?;
        let count = i64::from(le(&bytes, 0x60, 4) as u32);
        let start = i64::from(le(&bytes, 0x64, 4) as u32);
        for pointer in 1..12 {
            if le(&bytes, 0x64 + pointer * 4, 4) != 0xFFFF_FFFF {
                return Err(Failure::Unsupported("a file not in one piece".into()));
            }
        }
        if count < 1
            || count > self.blocks
            || start <= self.inode_blocks
            || start > self.blocks - count
            || size < 0
            || size > count * self.block_size
        {
            return Err(Failure::Damaged("an inode is out of range".into()));
        }
        Ok(Inode {
            number,
            mode: le(&bytes, 0, 2),
            flags: le(&bytes, 4, 4) as u32,
            size,
            start,
        })
    }

    fn offset(&self, inode: &Inode) -> i64 {
        inode.start * self.block_size
    }

    /// A directory's entries; `budget` is what is left of MAX_TOTAL_DIRECTORY_BYTES.
    fn entries(&self, directory: &Inode, budget: &mut i64) -> Result<Vec<Entry>, Failure> {
        if !directory.is_directory() {
            return Err(Failure::Damaged("expected a directory".into()));
        }
        if directory.size > MAX_DIRECTORY_BYTES || directory.size > *budget {
            return Err(Failure::Damaged("a directory is too large".into()));
        }
        *budget -= directory.size;
        let data = self
            .slice
            .bytes(self.offset(directory), directory.size as usize)?;
        let mut result = Vec::new();
        let mut position = 0usize;
        while position + 16 <= data.len() {
            let inode = i64::from(le(&data, position, 4) as u32);
            let kind = le(&data, position + 4, 4);
            let length = le(&data, position + 8, 4) as usize;
            let size = le(&data, position + 12, 4) as usize;
            if size == 0 {
                break;
            }
            if !(1..=255).contains(&length) || size < 16 + length || size > data.len() - position {
                return Err(Failure::Damaged("a directory entry is out of range".into()));
            }
            result.push(Entry {
                inode,
                kind,
                name: data[position + 16..position + 16 + length].to_vec(),
            });
            position += size;
        }
        Ok(result)
    }

    /// The `uroot` directory, found through the super-root (inode 0).
    fn root(&self, budget: &mut i64) -> Result<Inode, Failure> {
        let top = self.inode(0)?;
        let entries = self.entries(&top, budget)?;
        let uroot = entries
            .iter()
            .find(|entry| entry.kind == 3 && entry.name == b"uroot")
            .ok_or_else(|| Failure::Damaged("no uroot directory".into()))?;
        let root = self.inode(uroot.inode)?;
        if !root.is_directory() {
            return Err(Failure::Damaged("uroot is no directory".into()));
        }
        Ok(root)
    }
}

/// The slice of the outer image the inner image's bytes are, once its PFSC header and table are
/// shown to be stored blocks.
fn inner_slice<'a>(
    outer: &Image<'a>,
    inode: &Inode,
    source: &'a Source,
) -> Result<Slice<'a>, Failure> {
    let start = outer.offset(inode);
    if inode.size < 0x30 {
        return Err(Failure::Damaged("pfs_image.dat is too short".into()));
    }
    let header = outer.slice.bytes(start, 0x30)?;
    if le(&header, 0, 4) != PFSC_MAGIC {
        return Err(Failure::Damaged("no PFSC header".into()));
    }
    if le(&header, 12, 4) != PFSC_BLOCK as u64 || le(&header, 16, 8) != PFSC_BLOCK as u64 {
        return Err(Failure::Unsupported(
            "a PFSC block size other than 64 KiB".into(),
        ));
    }
    let table = size_field(&header, 24)?;
    let data_start = size_field(&header, 32)?;
    let data_length = size_field(&header, 40)?;
    if data_length <= 0
        || data_length % PFSC_BLOCK != 0
        || table < 0x30
        || data_start < 0
        || data_start > inode.size
        || data_length > inode.size - data_start
    {
        return Err(Failure::Damaged("the PFSC header is out of range".into()));
    }
    let count = data_length / PFSC_BLOCK;
    let table_bytes = (count + 1) * 8;
    if table > data_start || table_bytes > data_start - table {
        return Err(Failure::Damaged("the PFSC table is out of range".into()));
    }
    let mut previous: i64 = -1;
    let mut compressed = false;
    let mut position = start + table;
    let mut remaining = table_bytes;
    let mut first = true;
    while remaining > 0 {
        let chunk = (TABLE_CHUNK as i64).min(remaining) as usize;
        let bytes = outer.slice.bytes(position, chunk)?;
        let mut index = 0;
        while index < chunk {
            let value = size_field(&bytes, index)?;
            if first {
                if value != data_start {
                    return Err(Failure::Damaged(
                        "the PFSC table starts in the wrong place".into(),
                    ));
                }
                first = false;
            } else {
                let delta = value - previous;
                if delta <= 0 || delta > PFSC_BLOCK {
                    return Err(Failure::Damaged("the PFSC table is out of order".into()));
                }
                if delta < PFSC_BLOCK {
                    compressed = true;
                }
            }
            previous = value;
            index += 8;
        }
        position += chunk as i64;
        remaining -= chunk as i64;
    }
    if compressed {
        return Err(Failure::Compressed);
    }
    Ok(Slice {
        source,
        base: outer.slice.base + start + data_start,
        length: data_length,
    })
}

struct ManifestItem {
    path: String,
    directory: bool,
    offset: i64,
    size: i64,
}

struct Manifest {
    items: Vec<ManifestItem>,
    refused: Vec<String>,
    files: u64,
    size: i64,
}

struct Walker<'a, 'b> {
    inner: &'b Image<'a>,
    budget: &'b mut i64,
    manifest: &'b mut Manifest,
    seen: HashSet<i64>,
    paths: HashSet<String>,
}

impl<'a, 'b> Walker<'a, 'b> {
    fn walk(&mut self, directory: &Inode, prefix: &[String], depth: usize) -> Result<(), Failure> {
        for entry in self.inner.entries(directory, self.budget)? {
            if entry.kind == 4 || entry.kind == 5 {
                continue;
            }
            let shown = prefix
                .iter()
                .cloned()
                .chain([String::from_utf8_lossy(&entry.name).into_owned()])
                .collect::<Vec<String>>()
                .join("/");
            let name = if entry.kind == 2 || entry.kind == 3 {
                safe_name(&entry.name)
            } else {
                None
            };
            let name = match name {
                Some(name) => name,
                None => {
                    self.manifest.refused.push(shown);
                    continue;
                }
            };
            let mut parts: Vec<String> = prefix.to_vec();
            parts.push(name);
            let path = parts.join("/");
            if path.len() > MAX_PATH {
                self.manifest.refused.push(shown);
                continue;
            }
            if depth >= MAX_DEPTH {
                return Err(Failure::Damaged("folders nested too deeply".into()));
            }
            if !self.seen.insert(entry.inode) {
                return Err(Failure::Damaged("two names for one file".into()));
            }
            if !self.paths.insert(path.to_lowercase()) {
                return Err(Failure::Damaged("the same path twice".into()));
            }
            if self.manifest.items.len() >= MAX_ENTRIES {
                return Err(Failure::Damaged("too many files".into()));
            }
            let inode = self.inner.inode(entry.inode)?;
            if entry.kind == 3 {
                if !inode.is_directory() {
                    return Err(Failure::Damaged("a directory entry is no directory".into()));
                }
                self.manifest.items.push(ManifestItem {
                    path: path.clone(),
                    directory: true,
                    offset: 0,
                    size: 0,
                });
                self.walk(&inode, &parts, depth + 1)?;
                continue;
            }
            if inode.is_link() {
                self.manifest.refused.push(shown);
                continue;
            }
            if !inode.is_regular() {
                return Err(Failure::Damaged("a file entry is no file".into()));
            }
            if inode.flags & 1 != 0 {
                return Err(Failure::Compressed);
            }
            if inode.flags & !0x10 != 0 {
                return Err(Failure::Unsupported(format!(
                    "file flags 0x{:x}",
                    inode.flags
                )));
            }
            if inode.size > self.inner.slice.length - self.manifest.size {
                return Err(Failure::Damaged(
                    "the files add up to more than the image".into(),
                ));
            }
            self.manifest.files += 1;
            self.manifest.size += inode.size;
            self.manifest.items.push(ManifestItem {
                path,
                directory: false,
                offset: self.inner.slice.base + self.inner.offset(&inode),
                size: inode.size,
            });
        }
        Ok(())
    }
}

fn read(source: &Source) -> Result<Manifest, Failure> {
    let outer = Image::new(Slice {
        source,
        base: 0,
        length: source.length,
    })?;
    let mut budget = MAX_TOTAL_DIRECTORY_BYTES;
    let outer_root = outer.root(&mut budget)?;
    let children: Vec<Entry> = outer
        .entries(&outer_root, &mut budget)?
        .into_iter()
        .filter(|entry| entry.kind != 4 && entry.kind != 5)
        .collect();
    if children.len() != 1 || children[0].kind != 2 || children[0].name != b"pfs_image.dat" {
        return Err(Failure::Unsupported(
            "an outer image without just pfs_image.dat".into(),
        ));
    }
    let packed = outer.inode(children[0].inode)?;
    if !packed.is_regular() || packed.flags & 1 != 1 {
        return Err(Failure::Unsupported(
            "pfs_image.dat is not a PFSC container".into(),
        ));
    }
    let inner = Image::new(inner_slice(&outer, &packed, source)?)?;
    let root = inner.root(&mut budget)?;
    let mut manifest = Manifest {
        items: Vec::new(),
        refused: Vec::new(),
        files: 0,
        size: 0,
    };
    {
        let mut walker = Walker {
            inner: &inner,
            budget: &mut budget,
            manifest: &mut manifest,
            seen: HashSet::from([root.number]),
            paths: HashSet::new(),
        };
        walker.walk(&root, &[], 0)?;
    }
    Ok(manifest)
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("the file")
        .to_string()
}

fn problem_plan(problem: Problem) -> Plan {
    Plan {
        files: 0,
        size: 0,
        strip: String::new(),
        looks_like_game: false,
        refused: Vec::new(),
        title_id: None,
        version: None,
        problem: Some(problem),
        title_name: None,
        icon: None,
    }
}

fn parse_parameters(data: &[u8]) -> Option<Value> {
    let bytes: &[u8] = if data.starts_with(&[0xEF, 0xBB, 0xBF]) {
        &data[3..]
    } else {
        data
    };
    serde_json::from_slice::<Value>(bytes).ok()
}

/// What `path` holds, as a zip's plan. A compressed or unsupported file is a plan that says so;
/// a damaged one is an error, as a zip that does not read yet is.
pub fn plan(path: &Path) -> Result<Plan, String> {
    let name = file_name(path);
    let source = Source::open(path).map_err(|reason| archive::damaged(&name, &reason))?;
    let manifest = match read(&source) {
        Ok(manifest) => manifest,
        Err(Failure::Compressed) => return Ok(problem_plan(Problem::Compressed)),
        Err(Failure::Unsupported(_)) => return Ok(problem_plan(Problem::Unsupported)),
        Err(Failure::Damaged(reason)) => return Err(archive::damaged(&name, &reason)),
    };
    let names: HashSet<String> = manifest
        .items
        .iter()
        .filter(|item| !item.directory)
        .map(|item| item.path.to_lowercase())
        .collect();
    let mut plan = Plan {
        files: manifest.files,
        size: manifest.size,
        strip: String::new(),
        looks_like_game: names.contains("eboot.bin") && names.contains("sce_sys/param.json"),
        refused: manifest.refused,
        title_id: None,
        version: None,
        problem: None,
        title_name: None,
        icon: None,
    };
    let entry = manifest.items.iter().find(|item| {
        !item.directory && item.path == "sce_sys/param.json" && item.size < MAX_PARAMETERS
    });
    if let Some(entry) = entry {
        if let Ok(data) = source.bytes(entry.offset, entry.size as usize) {
            if let Some(about) = parse_parameters(&data) {
                plan.title_id = about
                    .get("titleId")
                    .and_then(Value::as_str)
                    .map(String::from);
                plan.version = about
                    .get("contentVersion")
                    .and_then(Value::as_str)
                    .map(String::from);
                let localized = about.get("localizedParameters");
                let language = localized
                    .and_then(|map| map.get("defaultLanguage"))
                    .and_then(Value::as_str)
                    .or_else(|| about.get("defaultLanguage").and_then(Value::as_str))
                    .unwrap_or("en-US");
                let languages = localized
                    .and_then(|map| map.get(language))
                    .or_else(|| localized.and_then(|map| map.get("en-US")));
                plan.title_name = languages
                    .and_then(|map| map.get("titleName"))
                    .and_then(Value::as_str)
                    .filter(|title| !title.is_empty())
                    .map(String::from);
            }
        }
    }
    let icon = manifest
        .items
        .iter()
        .find(|item| !item.directory && item.path == "sce_sys/icon0.png" && item.size < MAX_ICON);
    if let Some(icon) = icon {
        if let Ok(data) = source.bytes(icon.offset, icon.size as usize) {
            if is_reasonable_png(&data, MAX_ICON_SIDE) {
                plan.icon = Some(data);
            }
        }
    }
    Ok(plan)
}

fn target(dest: &Path, name: &str) -> Option<PathBuf> {
    let parts = safe_parts(name, "")?;
    if parts.is_empty() {
        return None;
    }
    let mut path = dest.to_path_buf();
    for part in parts {
        path.push(part);
    }
    Some(path)
}

/// Unpacks the file at `path` into `dest` (made fresh; it must not be there).
pub fn unpack(
    path: &Path,
    dest: &Path,
    progress: Progress,
    cancel: &dyn Fn() -> bool,
) -> Result<(), UnpackError> {
    let name = file_name(path);
    let source = match Source::open(path) {
        Ok(source) => source,
        Err(reason) => return Err(UnpackError::Message(archive::damaged(&name, &reason))),
    };
    let manifest = match read(&source) {
        Ok(manifest) => manifest,
        Err(Failure::Compressed) => {
            return Err(UnpackError::Message(format!("{name} is compressed")))
        }
        Err(Failure::Unsupported(what)) => {
            return Err(UnpackError::Message(format!(
                "{name} is not a kind Elvora unpacks: {what}"
            )))
        }
        Err(Failure::Damaged(reason)) => {
            return Err(UnpackError::Message(archive::damaged(&name, &reason)))
        }
    };
    if manifest.files == 0 {
        return Err(UnpackError::Message("The file holds no game files".into()));
    }
    if let Some(first) = manifest.refused.first() {
        return Err(UnpackError::Message(format!(
            "{} names would land outside the folder: {first}",
            manifest.refused.len()
        )));
    }
    if dest.exists() {
        return Err(UnpackError::Message(format!(
            "{} is there already",
            dest.display()
        )));
    }
    let result = write_manifest(&source, &manifest, dest, progress, cancel);
    if result.is_err() {
        let _ = std::fs::remove_dir_all(dest);
    }
    result
}

fn write_manifest(
    source: &Source,
    manifest: &Manifest,
    dest: &Path,
    progress: Progress,
    cancel: &dyn Fn() -> bool,
) -> Result<(), UnpackError> {
    std::fs::create_dir_all(dest).map_err(|error| {
        UnpackError::Message(format!("{} could not be made: {error}", dest.display()))
    })?;
    progress(0, manifest.size);
    let mut done: i64 = 0;
    let mut reported: i64 = 0;
    let mut buffer = vec![0u8; CHUNK];
    for item in &manifest.items {
        if cancel() {
            return Err(UnpackError::Cancelled);
        }
        let path = target(dest, &item.path).ok_or_else(|| {
            UnpackError::Message(format!("{} would land outside the folder", item.path))
        })?;
        if item.directory {
            std::fs::create_dir_all(&path).map_err(|error| {
                UnpackError::Message(format!("{} could not be made: {error}", item.path))
            })?;
            continue;
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| {
                UnpackError::Message(format!("{} could not be made: {error}", item.path))
            })?;
        }
        // O_EXCL: no file is written over, not even one the disk's case folding made the same.
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .custom_flags(O_NOFOLLOW)
            .mode(0o644)
            .open(&path)
            .map_err(|error| {
                UnpackError::Message(format!("{} could not be written: {error}", item.path))
            })?;
        let mut remaining = item.size;
        let mut position = item.offset;
        while remaining > 0 {
            let wanted = (CHUNK as i64).min(remaining) as usize;
            source
                .fill(position, &mut buffer[..wanted])
                .map_err(|failure| match failure {
                    Failure::Damaged(reason) => UnpackError::Message(reason),
                    Failure::Unsupported(reason) => UnpackError::Message(reason),
                    Failure::Compressed => UnpackError::Message("compressed".into()),
                })?;
            file.write_all(&buffer[..wanted]).map_err(|error| {
                UnpackError::Message(format!("{} could not be written: {error}", item.path))
            })?;
            position += wanted as i64;
            remaining -= wanted as i64;
            done += wanted as i64;
            if done - reported >= REPORT_EVERY {
                reported = done;
                if cancel() {
                    return Err(UnpackError::Cancelled);
                }
                progress(done, manifest.size);
            }
        }
    }
    progress(manifest.size, manifest.size);
    Ok(())
}
