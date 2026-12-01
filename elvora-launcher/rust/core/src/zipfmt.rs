//! A game dumped as a zip: what its central directory says it holds, and its files written out
//! with the same rules, progress and stops a `.ffpfsc`'s unpack has.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::archive::{Plan, Progress, UnpackError};
use crate::paths::{common_folder, safe_parts};

const CHUNK: usize = 1024 * 1024;
const REPORT_EVERY: i64 = 8 * 1024 * 1024;
const MAX_PARAMETERS: u64 = 1024 * 1024;

#[cfg(target_os = "linux")]
const O_NOFOLLOW: i32 = 0o400000;
#[cfg(not(target_os = "linux"))]
const O_NOFOLLOW: i32 = 0x0100;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    File,
    Directory,
    Link,
    Other,
}

struct Meta {
    /// The name as the zip has it; empty when it could not be read as text.
    name: Option<String>,
    kind: Kind,
    size: u64,
    readable: bool,
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("the archive")
        .to_string()
}

fn open(path: &Path) -> Result<zip::ZipArchive<File>, String> {
    let name = file_name(path);
    let file =
        File::open(path).map_err(|error| format!("{name} cannot be read as a zip: {error}"))?;
    zip::ZipArchive::new(file).map_err(|error| format!("{name} cannot be read as a zip: {error}"))
}

fn kind_of<R: Read>(entry: &zip::read::ZipFile<R>) -> Kind {
    if entry.is_dir() {
        return Kind::Directory;
    }
    if let Some(mode) = entry.unix_mode() {
        match mode & 0o170000 {
            0o120000 => return Kind::Link,
            0o100000 | 0 => return Kind::File,
            _ => return Kind::Other,
        }
    }
    Kind::File
}

/// Every entry, in the zip's order, with what the plan needs to judge it.
fn entries(path: &Path) -> Result<Vec<Meta>, String> {
    let mut archive = open(path)?;
    let mut metas = Vec::with_capacity(archive.len());
    for index in 0..archive.len() {
        let entry = archive
            .by_index(index)
            .map_err(|error| format!("{} cannot be read as a zip: {error}", file_name(path)))?;
        let raw = entry.name_raw().to_vec();
        let name = String::from_utf8(raw).ok();
        metas.push(Meta {
            name,
            kind: kind_of(&entry),
            size: entry.size(),
            readable: true,
        });
    }
    Ok(metas)
}

fn parse_parameters(data: &[u8]) -> Option<Value> {
    let bytes: &[u8] = if data.starts_with(&[0xEF, 0xBB, 0xBF]) {
        &data[3..]
    } else {
        data
    };
    serde_json::from_slice::<Value>(bytes).ok()
}

/// What the zip at `path` holds. An error when it is not a zip (or not a whole one yet).
pub fn plan(path: &Path) -> Result<Plan, String> {
    let metas = entries(path)?;
    let names: Vec<String> = metas
        .iter()
        .map(|meta| meta.name.clone().unwrap_or_default())
        .collect();
    let strip = common_folder(&names);
    let mut plan = Plan {
        files: 0,
        size: 0,
        strip: strip.clone(),
        looks_like_game: false,
        refused: Vec::new(),
        title_id: None,
        version: None,
        problem: None,
        title_name: None,
        icon: None,
    };
    let mut eboot = false;
    let mut parameters = false;
    let mut parameter_index: Option<usize> = None;
    let mut parameter_depth = usize::MAX;
    for (index, meta) in metas.iter().enumerate() {
        let parts = match meta
            .name
            .as_deref()
            .and_then(|name| safe_parts(name, &strip))
        {
            Some(parts) if meta.readable => parts,
            _ => {
                plan.refused.push(meta.name.clone().unwrap_or_default());
                continue;
            }
        };
        if meta.kind != Kind::File || parts.is_empty() {
            continue;
        }
        plan.files += 1;
        plan.size += meta.size as i64;
        // A dump at the top, or in a folder or two below it.
        if parts.len() <= 3
            && parts.last().map(|last| last.to_lowercase()) == Some("eboot.bin".into())
        {
            eboot = true;
        }
        let last = parts.len();
        if (2..=4).contains(&last)
            && parts[last - 2] == "sce_sys"
            && parts[last - 1] == "param.json"
        {
            parameters = true;
            if last < parameter_depth && meta.size < MAX_PARAMETERS {
                parameter_index = Some(index);
                parameter_depth = last;
            }
        }
    }
    plan.looks_like_game = eboot && parameters;
    if let Some(index) = parameter_index {
        let mut archive = open(path)?;
        let mut data = Vec::new();
        let fits = match archive.by_index(index) {
            Ok(entry) => entry
                .take(MAX_PARAMETERS)
                .read_to_end(&mut data)
                .map(|read| read as u64 <= MAX_PARAMETERS)
                .unwrap_or(false),
            Err(_) => false,
        };
        if fits {
            if let Some(about) = parse_parameters(&data) {
                plan.title_id = about
                    .get("titleId")
                    .and_then(Value::as_str)
                    .map(String::from);
                plan.version = about
                    .get("contentVersion")
                    .and_then(Value::as_str)
                    .map(String::from);
            }
        }
    }
    Ok(plan)
}

fn target(dest: &Path, name: &str, strip: &str) -> Option<PathBuf> {
    let parts = safe_parts(name, strip)?;
    let mut path = dest.to_path_buf();
    for part in parts {
        path.push(part);
    }
    Some(path)
}

/// Unpacks the zip at `path` into `dest` (made fresh; it must not be there), the one folder every
/// file is in left out. On any failure or a stop, `dest` is removed again.
pub fn unpack(
    path: &Path,
    dest: &Path,
    progress: Progress,
    cancel: &dyn Fn() -> bool,
) -> Result<(), UnpackError> {
    let name = file_name(path);
    let plan = plan(path).map_err(UnpackError::Message)?;
    if plan.files == 0 {
        return Err(UnpackError::Message("The archive has no files".into()));
    }
    if let Some(first) = plan.refused.first() {
        return Err(UnpackError::Message(format!(
            "{} names would land outside the folder: {first}",
            plan.refused.len()
        )));
    }
    if dest.exists() {
        return Err(UnpackError::Message(format!(
            "{} is there already",
            dest.display()
        )));
    }
    let mut archive = open(path).map_err(UnpackError::Message)?;
    let mut sizes: HashMap<usize, u64> = HashMap::new();
    for index in 0..archive.len() {
        if let Ok(entry) = archive.by_index(index) {
            sizes.insert(index, entry.size());
        }
    }
    let result = write_all(&mut archive, &sizes, &plan.strip, dest, progress, cancel);
    if result.is_err() {
        let _ = std::fs::remove_dir_all(dest);
    }
    let _ = name;
    result
}

fn write_all<R: Read + std::io::Seek>(
    archive: &mut zip::ZipArchive<R>,
    sizes: &HashMap<usize, u64>,
    strip: &str,
    dest: &Path,
    progress: Progress,
    cancel: &dyn Fn() -> bool,
) -> Result<(), UnpackError> {
    std::fs::create_dir_all(dest).map_err(|error| {
        UnpackError::Message(format!("{} could not be made: {error}", dest.display()))
    })?;
    let total: i64 = sizes.values().map(|size| *size as i64).sum();
    progress(0, total);
    let mut done: i64 = 0;
    let mut reported: i64 = 0;
    let mut buffer = vec![0u8; CHUNK];
    for index in 0..archive.len() {
        if cancel() {
            return Err(UnpackError::Cancelled);
        }
        let mut entry = archive.by_index(index).map_err(|error| {
            UnpackError::Message(format!("the zip's list of files cannot be read: {error}"))
        })?;
        let kind = kind_of(&entry);
        if kind == Kind::Link || kind == Kind::Other {
            continue;
        }
        let raw = entry.name_raw().to_vec();
        let name = String::from_utf8(raw)
            .map_err(|_| UnpackError::Message("a name in the zip cannot be read".into()))?;
        let path = target(dest, &name, strip)
            .ok_or_else(|| UnpackError::Message(format!("{name} would land outside the folder")))?;
        if kind == Kind::Directory {
            std::fs::create_dir_all(&path).map_err(|error| {
                UnpackError::Message(format!("{name} could not be made: {error}"))
            })?;
            continue;
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| {
                UnpackError::Message(format!("{name} could not be made: {error}"))
            })?;
        }
        // O_NOFOLLOW: nothing inside `dest` is a link, and nothing is written through one.
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .custom_flags(O_NOFOLLOW)
            .mode(0o644)
            .open(&path)
            .map_err(|error| {
                UnpackError::Message(format!("{name} could not be written: {error}"))
            })?;
        let expected = sizes.get(&index).copied().unwrap_or(0);
        let mut written: u64 = 0;
        loop {
            if cancel() {
                return Err(UnpackError::Cancelled);
            }
            let count = entry.read(&mut buffer).map_err(|error| {
                UnpackError::Message(format!("the zip's data cannot be read: {error}"))
            })?;
            if count == 0 {
                break;
            }
            file.write_all(&buffer[..count]).map_err(|error| {
                UnpackError::Message(format!("{name} could not be written: {error}"))
            })?;
            written += count as u64;
            done += count as i64;
            if done - reported >= REPORT_EVERY {
                reported = done;
                if cancel() {
                    return Err(UnpackError::Cancelled);
                }
                progress(done, total);
            }
        }
        if expected > 0 && written != expected {
            return Err(UnpackError::Message(format!(
                "{name} came out at the wrong size"
            )));
        }
    }
    progress(total, total);
    Ok(())
}
