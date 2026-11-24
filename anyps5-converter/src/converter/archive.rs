use super::msg::{plain, t, tp, Result};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};
use zip::{CompressionMethod, ZipArchive};

pub const CONVERSION_LIMIT: u64 = 256 * 1024 * 1024;
pub const ICON_LIMIT: u64 = 16 * 1024 * 1024;
const MAX_ENTRIES: usize = 100_000;
const MAX_SAFE: u64 = (1 << 53) - 1;
const MODULE_DIRS: [&str; 3] = ["sce_module", "sce_modules", "prx"];
const UNITY_DIRS: [&str; 2] = ["Media/Modules", "Media/Plugins"];
const SELF_MAGICS: [[u8; 4]; 2] = [[0x4f, 0x15, 0x3d, 0x1d], [0x54, 0x14, 0xf5, 0xee]];

#[derive(Debug, Clone)]
enum Location {
    Zip(usize),
    File(PathBuf),
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub filename: String,
    pub size: u64,
    pub directory: bool,
    pub unix_mode: u32,
    location: Location,
}

#[derive(Debug, Clone)]
pub struct Item {
    pub entry: usize,
    pub name: String,
}

pub struct ConversionInput {
    pub name: String,
    pub output_name: String,
    pub executable: Vec<u8>,
    pub modules: Vec<(String, Vec<u8>)>,
    pub icon: Option<Vec<u8>>,
}

pub struct Archive {
    zip: Option<ZipArchive<BufReader<File>>>,
    pub entries: Vec<Entry>,
    pub prefix: String,
    pub files: Vec<Item>,
    executable: Option<Item>,
    modules: Vec<Item>,
    icon: Option<Item>,
    pub selected_bytes: u64,
    pub windows_selected_bytes: u64,
    pub total_bytes: u64,
}

pub fn valid_path(name: &str) -> Result<()> {
    let bad = || Err(tp("unsafeZipPath", json!({ "name": name })));
    if name.is_empty() || name.contains('\\') || name.chars().any(|c| (c as u32) < 0x20 || "<>:\"|?*".contains(c)) {
        return bad();
    }
    for part in name.strip_suffix('/').unwrap_or(name).split('/') {
        if part.is_empty() || part == "." || part == ".." || part.ends_with('.') || part.ends_with(' ') || reserved(part) {
            return bad();
        }
    }
    Ok(())
}

fn reserved(part: &str) -> bool {
    let lower = part.to_lowercase();
    let mut names: Vec<String> = ["con", "conin$", "conout$", "prn", "aux", "nul"].iter().map(|s| s.to_string()).collect();
    for prefix in ["com", "lpt"] {
        for suffix in ['1', '2', '3', '4', '5', '6', '7', '8', '9', '¹', '²', '³'] {
            names.push(format!("{prefix}{suffix}"));
        }
    }
    names.iter().any(|name| {
        lower.strip_prefix(name.as_str()).is_some_and(|rest| {
            let rest = rest.trim_start_matches(' ');
            rest.is_empty() || rest.starts_with('.')
        })
    })
}

fn safe(value: u64) -> Result<u64> {
    if value > MAX_SAFE {
        Err(t("unsupportedFileSize"))
    } else {
        Ok(value)
    }
}

fn is_elf(header: &Option<Vec<u8>>) -> bool {
    header.as_deref().is_some_and(|h| h.starts_with(b"\x7fELF"))
}

fn is_self(header: &Option<Vec<u8>>) -> bool {
    header.as_deref().is_some_and(|h| SELF_MAGICS.iter().any(|magic| h.starts_with(magic)))
}

fn walk(root: &Path, base: &str, out: &mut Vec<Entry>) -> Result<()> {
    let mut children: Vec<_> = fs::read_dir(root)?.flatten().collect();
    children.sort_by_key(|entry| entry.file_name());
    for child in children {
        let path = child.path();
        let name = format!("{base}/{}", child.file_name().to_string_lossy());
        let meta = fs::metadata(&path)?;
        if meta.is_dir() {
            walk(&path, &name, out)?;
        } else if meta.is_file() {
            if out.len() >= MAX_ENTRIES {
                return Err(t("tooManyEntries"));
            }
            out.push(Entry { filename: name, size: meta.len(), directory: false, unix_mode: 0o100644, location: Location::File(path) });
        }
    }
    Ok(())
}

impl Archive {
    pub fn open(path: &Path, name: &str) -> Result<Archive> {
        let mut archive = Archive {
            zip: None,
            entries: Vec::new(),
            prefix: String::new(),
            files: Vec::new(),
            executable: None,
            modules: Vec::new(),
            icon: None,
            selected_bytes: 0,
            windows_selected_bytes: 0,
            total_bytes: 0,
        };
        if path.is_dir() {
            walk(path, name, &mut archive.entries)?;
        } else {
            let mut zip = ZipArchive::new(BufReader::new(File::open(path)?))?;
            for index in 0..zip.len() {
                if index >= MAX_ENTRIES {
                    return Err(t("tooManyEntries"));
                }
                let file = zip.by_index_raw(index)?;
                let mut filename = file.name()?.to_string();
                let mut directory = file.is_dir();
                if file.unix_mode().is_none() && filename.contains('\\') {
                    filename = filename.replace('\\', "/");
                    directory = directory || filename.ends_with('/');
                }
                if file.encrypted() {
                    return Err(tp("encryptedEntry", json!({ "name": filename })));
                }
                if !directory && !matches!(file.compression(), CompressionMethod::Stored | CompressionMethod::Deflated) {
                    return Err(tp("unsupportedCompression", json!({ "name": filename })));
                }
                archive.entries.push(Entry {
                    filename,
                    size: file.size(),
                    directory,
                    unix_mode: file.unix_mode().unwrap_or(0),
                    location: Location::Zip(index),
                });
            }
            archive.zip = Some(zip);
        }
        Ok(archive)
    }

    fn reader(&mut self, index: usize) -> Result<Box<dyn Read + '_>> {
        match self.entries[index].location.clone() {
            Location::File(path) => Ok(Box::new(BufReader::new(File::open(path)?))),
            Location::Zip(position) => {
                let zip = self.zip.as_mut().ok_or_else(|| plain("archive closed"))?;
                Ok(Box::new(zip.by_index(position)?))
            }
        }
    }

    fn header(&mut self, index: usize, size: usize) -> Result<Option<Vec<u8>>> {
        if self.entries[index].size < size as u64 {
            return Ok(None);
        }
        let mut buffer = vec![0; size];
        let mut reader = self.reader(index)?;
        let mut filled = 0;
        while filled < size {
            let read = reader.read(&mut buffer[filled..])?;
            if read == 0 {
                return Ok(None);
            }
            filled += read;
        }
        Ok(Some(buffer))
    }

    fn is_apple_double(&mut self, index: usize) -> Result<bool> {
        let Some(header) = self.header(index, 26)? else { return Ok(false) };
        let be32 = |b: &[u8], at: usize| u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
        if be32(&header, 0) != 0x0005_1607 || be32(&header, 4) != 0x0002_0000 {
            return Ok(false);
        }
        let size = 26 + u16::from_be_bytes([header[24], header[25]]) as usize * 12;
        let table = if size == 26 { Some(header) } else { self.header(index, size)? };
        let Some(table) = table else { return Ok(false) };
        let total = self.entries[index].size;
        let mut seen = HashSet::new();
        let mut position = 26;
        while position < size {
            let identifier = be32(&table, position);
            let offset = be32(&table, position + 4) as u64;
            let length = be32(&table, position + 8) as u64;
            if identifier == 0 || identifier == 1 || seen.contains(&identifier) || offset > total || length > total - offset
                || ((offset != 0 || length != 0) && offset < size as u64)
            {
                return Ok(false);
            }
            seen.insert(identifier);
            position += 12;
        }
        Ok(true)
    }

    pub fn inspect(&mut self, report: &mut dyn FnMut(Value)) -> Result<Value> {
        let mut paths: HashMap<String, bool> = HashMap::new();
        let mut total = 0u64;
        for entry in &self.entries {
            valid_path(&entry.filename)?;
            let key = entry.filename.trim_end_matches('/').to_lowercase();
            if paths.contains_key(&key) {
                return Err(tp("duplicateZipPath", json!({ "name": entry.filename })));
            }
            let mode = entry.unix_mode & 0xf000;
            if mode != 0 && mode != 0x8000 && mode != 0x4000 {
                return Err(tp("unsupportedSpecialFile", json!({ "name": entry.filename })));
            }
            paths.insert(key, entry.directory);
            total = safe(total + safe(entry.size)?)?;
        }
        if !self.entries.iter().any(|e| !e.directory) {
            return Err(t("noFilesSelected"));
        }
        let mut directories = HashSet::new();
        for entry in &self.entries {
            let parts: Vec<&str> = entry.filename.split('/').collect();
            for index in 1..parts.len() {
                let parent = parts[..index].join("/").to_lowercase();
                if paths.get(&parent) == Some(&false) {
                    return Err(tp("fileUsedAsFolder", json!({ "name": entry.filename })));
                }
                if !entry.filename.to_lowercase().starts_with("__macosx/") {
                    directories.insert(parent);
                }
            }
        }
        let application: HashMap<&String, &bool> =
            paths.iter().filter(|(name, _)| *name != "__macosx" && !name.starts_with("__macosx/")).collect();
        let metadata: Vec<usize> = (0..self.entries.len()).filter(|&i| self.entries[i].filename.starts_with("__MACOSX/")).collect();
        let mut apple_double = metadata.iter().any(|&i| !self.entries[i].directory);
        for &index in &metadata {
            let entry = self.entries[index].clone();
            if entry.directory {
                let companion = entry.filename["__MACOSX/".len()..].trim_end_matches('/').to_lowercase();
                if !companion.is_empty() && application.get(&companion) != Some(&&true) && !directories.contains(&companion) {
                    apple_double = false;
                    break;
                }
                continue;
            }
            let rest = &entry.filename["__MACOSX/".len()..];
            let (dir, file) = match rest.rfind('/') {
                Some(at) => (&rest[..=at], &rest[at + 1..]),
                None => ("", rest),
            };
            let companion = file.strip_prefix("._").filter(|name| !name.is_empty()).map(|name| format!("{dir}{name}").to_lowercase());
            let known = companion.as_ref().is_some_and(|c| application.contains_key(c) || directories.contains(c));
            if !known || !self.is_apple_double(index)? {
                apple_double = false;
                break;
            }
        }
        if apple_double {
            self.entries.retain(|e| !e.filename.starts_with("__MACOSX/"));
        }
        if !self.entries.iter().any(|e| !e.directory) {
            return Err(t("noFilesSelected"));
        }

        let mut prefix = String::new();
        let file_names: Vec<String> = self.entries.iter().filter(|e| !e.directory).map(|e| e.filename.clone()).collect();
        while file_names.iter().all(|name| name[prefix.len()..].contains('/')) {
            let first = file_names[0][prefix.len()..].split('/').next().unwrap_or("").to_string();
            let next = format!("{prefix}{first}/");
            let all_inside = self.entries.iter().all(|e| (e.directory && prefix.starts_with(&e.filename)) || e.filename.starts_with(&next));
            if ["sce_sys", "sce_module", "sce_modules", "prx"].contains(&first.as_str()) || !all_inside {
                break;
            }
            prefix = next;
        }
        self.prefix = prefix.clone();
        self.files = (0..self.entries.len())
            .filter(|&i| self.entries[i].filename.starts_with(&prefix) && self.entries[i].filename != prefix)
            .map(|i| Item { entry: i, name: self.entries[i].filename[prefix.len()..].to_string() })
            .collect();
        let present = |files: &[Item], dir: &str| files.iter().any(|item| item.name.starts_with(&format!("{dir}/")));
        if present(&self.files, "sce_module") && present(&self.files, "sce_modules") {
            return Err(t("duplicateModuleDirs"));
        }

        let mut executables = Vec::new();
        let mut self_containers = Vec::new();
        let mut self_modules = Vec::new();
        self.modules.clear();
        let files = self.files.clone();
        let count = files.len();
        for (position, item) in files.iter().enumerate() {
            report(json!({ "phase": { "$t": "inspectingFiles" }, "input": item.name, "completed": position, "total": count }));
            if self.entries[item.entry].directory || item.name.starts_with("sce_sys/") {
                continue;
            }
            let module_dir = MODULE_DIRS.iter().find(|dir| item.name.starts_with(&format!("{dir}/")));
            let unity_dir = UNITY_DIRS.iter().find(|dir| {
                item.name.starts_with(&format!("{dir}/")) && !item.name[dir.len() + 1..].contains('/')
            });
            if module_dir.is_none() && unity_dir.is_none() && item.name.contains('/') {
                continue;
            }
            if (module_dir.is_some() || unity_dir.is_some()) && item.name.ends_with(".guest.prx") {
                continue;
            }
            let header = self.header(item.entry, 4)?;
            if let Some(dir) = unity_dir {
                if is_elf(&header) {
                    return Err(plain(format!(
                        "{} is a Unity ELF module the web converter cannot relink. Use the native relinker with --module-dir {dir}.",
                        item.name
                    )));
                }
                if is_self(&header) {
                    self_modules.push(item.name.clone());
                }
            } else if module_dir.is_some() {
                if is_elf(&header) {
                    self.modules.push(item.clone());
                } else if is_self(&header) {
                    self_modules.push(item.name.clone());
                }
            } else if is_elf(&header) {
                executables.push(item.clone());
            } else if is_self(&header) {
                self_containers.push(item.name.clone());
            }
        }
        let has_sys = self.files.iter().any(|item| item.name.starts_with("sce_sys/"));
        if executables.len() != 1 {
            if !self_containers.is_empty() {
                return Err(tp("selfNotElf", json!({ "names": self_containers.join(", ") })));
            }
            if executables.is_empty() && !has_sys {
                return Err(t("notPs5App"));
            }
            if executables.is_empty() {
                return Err(t("noExecutableFound"));
            }
            let names: Vec<&str> = executables.iter().map(|item| item.name.as_str()).collect();
            return Err(tp("multipleExecutables", json!({ "count": executables.len(), "names": names.join(", ") })));
        }
        let executable = executables.remove(0);
        if executable.name.contains('/') {
            return Err(t("executableNested"));
        }
        self.icon = self.files.iter().find(|item| item.name == "sce_sys/icon0.png" && !self.entries[item.entry].directory).cloned();
        self.selected_bytes = std::iter::once(&executable).chain(&self.modules).map(|item| self.entries[item.entry].size).sum();
        let icon_size = self.icon.as_ref().map_or(0, |item| self.entries[item.entry].size);
        self.windows_selected_bytes = self.selected_bytes + icon_size;
        if self.selected_bytes > CONVERSION_LIMIT {
            return Err(t("conversionTooLargeStatic"));
        }
        let mut warnings = Vec::new();
        if !has_sys {
            warnings.push(t("warnSceSysMissing").0);
        } else if self.icon.is_none() {
            warnings.push(t("warnIconMissing").0);
        }
        if !MODULE_DIRS.iter().any(|dir| present(&self.files, dir)) {
            warnings.push(t("warnModulesMissing").0);
        }
        if !self_modules.is_empty() {
            warnings.push(tp("warnSelfModuleSkipped", json!({ "names": self_modules.join(", ") })).0);
        }
        self.total_bytes = total;
        let summary = json!({
            "name": executable.name,
            "files": file_names.len(),
            "modules": self.modules.len(),
            "totalBytes": total,
            "selectedBytes": self.selected_bytes,
            "windowsSelectedBytes": self.windows_selected_bytes,
            "windowsIconTooLarge": icon_size > ICON_LIMIT,
            "root": prefix,
            "warnings": warnings,
        });
        self.executable = Some(executable);
        Ok(summary)
    }

    fn selected_bytes_for(&self, target: &str) -> Result<u64> {
        let icon_size = self.icon.as_ref().map_or(0, |item| self.entries[item.entry].size);
        match target {
            "windows" if icon_size > ICON_LIMIT => Err(t("iconTooLargeStatic")),
            "windows" => Ok(self.windows_selected_bytes),
            "linux" => Ok(self.selected_bytes),
            _ => Err(tp("unsupportedTarget", json!({ "target": target }))),
        }
    }

    fn read_bounded(&mut self, index: usize, limit: u64) -> Result<Vec<u8>> {
        let entry = self.entries[index].clone();
        if entry.size > limit {
            return Err(tp("memoryLimitExceeded", json!({ "name": entry.filename })));
        }
        let mut bytes = Vec::with_capacity(entry.size as usize);
        self.reader(index)?.take(entry.size + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > entry.size {
            return Err(tp("unexpectedSize", json!({ "name": entry.filename })));
        }
        if bytes.len() as u64 != entry.size {
            return Err(tp("incorrectSize", json!({ "name": entry.filename })));
        }
        Ok(bytes)
    }

    pub fn conversion_input(&mut self, target: &str, report: &mut dyn FnMut(Value)) -> Result<ConversionInput> {
        if self.selected_bytes_for(target)? > CONVERSION_LIMIT {
            return Err(tp("selectedTooLarge", json!({ "target": target })));
        }
        let executable = self.executable.clone().ok_or_else(|| t("inspectBeforeConvert"))?;
        let mut remaining = CONVERSION_LIMIT;
        let mut read = |archive: &mut Archive, item: &Item| -> Result<Vec<u8>> {
            report(json!({ "phase": { "$t": "phaseReadingInput" }, "input": item.name }));
            let bytes = archive.read_bounded(item.entry, remaining)?;
            remaining -= bytes.len() as u64;
            Ok(bytes)
        };
        let name = executable.name.clone();
        let stem = match name.rfind('.') {
            Some(at) => &name[..at],
            None => name.as_str(),
        };
        let output_name = format!("{}{}", if stem.is_empty() { "app" } else { stem }, if target == "windows" { ".exe" } else { ".elf" });
        let executable_bytes = read(self, &executable)?;
        let mut modules = Vec::new();
        for item in self.modules.clone() {
            let bytes = read(self, &item)?;
            modules.push((item.name.clone(), bytes));
        }
        let icon = match (self.icon.clone(), target) {
            (Some(item), "windows") => Some(read(self, &item)?),
            _ => None,
        };
        Ok(ConversionInput { name, output_name, executable: executable_bytes, modules, icon })
    }

    pub fn copy(&mut self, index: usize, out: &mut dyn Write, progress: &mut dyn FnMut(u64)) -> Result<()> {
        let entry = self.entries[index].clone();
        let mut reader = self.reader(index)?;
        let mut buffer = vec![0u8; 1 << 20];
        let mut done = 0u64;
        loop {
            let read = reader.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            done += read as u64;
            if done > entry.size {
                return Err(tp("unexpectedSize", json!({ "name": entry.filename })));
            }
            out.write_all(&buffer[..read])?;
            progress(done);
        }
        if done != entry.size {
            return Err(tp("incorrectSize", json!({ "name": entry.filename })));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use zip::write::SimpleFileOptions;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("anyps5-archive-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn zip_of(path: &Path, files: &[(&str, &[u8])]) {
        let mut writer = zip::ZipWriter::new(File::create(path).unwrap());
        for (name, bytes) in files {
            writer.start_file(*name, SimpleFileOptions::default()).unwrap();
            writer.write_all(bytes).unwrap();
        }
        writer.finish().unwrap();
    }

    fn inspect(archive: &mut Archive) -> Result<Value> {
        archive.inspect(&mut |_| {})
    }

    #[test]
    fn valid_path_rules() {
        assert!(valid_path("a/b.txt").is_ok());
        assert!(valid_path("a/").is_ok());
        for bad in ["", "a\\b", "a//b", "../x", "a/.", "x.", "x ", "CON", "con.txt", "com1", "LPT¹.x", "a:b", "a\u{1}b"] {
            assert!(valid_path(bad).is_err(), "{bad}");
        }
        assert!(valid_path("console").is_ok());
        assert!(valid_path("com10").is_ok());
    }

    #[test]
    fn zip_with_root_folder_is_inspected() {
        let dir = scratch("root");
        let path = dir.join("app.zip");
        zip_of(&path, &[
            ("Game/eboot.bin", b"\x7fELFrest"),
            ("Game/sce_module/libc.prx", b"\x7fELFmod"),
            ("Game/sce_module/libc.prx.guest.prx", b"\x7fELFskip"),
            ("Game/sce_sys/icon0.png", b"png"),
            ("Game/data/eboot2.bin", b"\x7fELFnested"),
        ]);
        let mut archive = Archive::open(&path, "app.zip").unwrap();
        let summary = inspect(&mut archive).unwrap();
        assert_eq!(summary["name"], "eboot.bin");
        assert_eq!(summary["root"], "Game/");
        assert_eq!(summary["modules"], 1);
        assert_eq!(summary["files"], 5);
        assert_eq!(summary["selectedBytes"], 8 + 7);
        assert_eq!(summary["windowsSelectedBytes"], 8 + 7 + 3);
        assert_eq!(summary["warnings"].as_array().unwrap().len(), 0);
        let input = archive.conversion_input("windows", &mut |_| {}).unwrap();
        assert_eq!(input.output_name, "eboot.exe");
        assert_eq!(input.modules[0].0, "sce_module/libc.prx");
        assert_eq!(input.icon.as_deref(), Some(&b"png"[..]));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn self_container_is_reported() {
        let dir = scratch("self");
        let path = dir.join("a.zip");
        zip_of(&path, &[("eboot.bin", &[0x54, 0x14, 0xf5, 0xee, 0]), ("sce_sys/param.json", b"{}")]);
        let mut archive = Archive::open(&path, "a.zip").unwrap();
        assert_eq!(inspect(&mut archive).unwrap_err().key(), Some("selfNotElf"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn missing_executable_errors() {
        let dir = scratch("noexe");
        let path = dir.join("a.zip");
        zip_of(&path, &[("readme.txt", b"hi")]);
        assert_eq!(inspect(&mut Archive::open(&path, "a.zip").unwrap()).unwrap_err().key(), Some("notPs5App"));
        zip_of(&path, &[("sce_sys/x", b"hi")]);
        assert_eq!(inspect(&mut Archive::open(&path, "a.zip").unwrap()).unwrap_err().key(), Some("noExecutableFound"));
        zip_of(&path, &[("a.bin", b"\x7fELF1"), ("b.bin", b"\x7fELF2")]);
        assert_eq!(inspect(&mut Archive::open(&path, "a.zip").unwrap()).unwrap_err().key(), Some("multipleExecutables"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn warnings_and_duplicate_module_dirs() {
        let dir = scratch("warn");
        let path = dir.join("a.zip");
        zip_of(&path, &[("eboot.bin", b"\x7fELF")]);
        let summary = inspect(&mut Archive::open(&path, "a.zip").unwrap()).unwrap();
        let keys: Vec<&str> = summary["warnings"].as_array().unwrap().iter().map(|w| w["$t"].as_str().unwrap()).collect();
        assert_eq!(keys, ["warnSceSysMissing", "warnModulesMissing"]);
        zip_of(&path, &[("eboot.bin", b"\x7fELF"), ("sce_module/a", b"x"), ("sce_modules/b", b"x")]);
        assert_eq!(inspect(&mut Archive::open(&path, "a.zip").unwrap()).unwrap_err().key(), Some("duplicateModuleDirs"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn duplicate_paths_are_case_insensitive() {
        let dir = scratch("dup");
        let path = dir.join("a.zip");
        zip_of(&path, &[("eboot.bin", b"\x7fELF"), ("EBOOT.BIN", b"\x7fELF")]);
        assert_eq!(inspect(&mut Archive::open(&path, "a.zip").unwrap()).unwrap_err().key(), Some("duplicateZipPath"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn folder_input_strips_its_own_name() {
        let dir = scratch("folder");
        let root = dir.join("MyGame");
        fs::create_dir_all(root.join("sce_module")).unwrap();
        fs::create_dir_all(root.join("sce_sys")).unwrap();
        fs::write(root.join("eboot.bin"), b"\x7fELFabc").unwrap();
        fs::write(root.join("sce_module/libc.prx"), b"\x7fELF").unwrap();
        fs::write(root.join("sce_sys/icon0.png"), b"i").unwrap();
        let mut archive = Archive::open(&root, "MyGame").unwrap();
        let summary = inspect(&mut archive).unwrap();
        assert_eq!(summary["root"], "MyGame/");
        assert_eq!(summary["modules"], 1);
        let mut out = Cursor::new(Vec::new());
        let index = archive.files.iter().find(|i| i.name == "eboot.bin").unwrap().entry;
        archive.copy(index, &mut out, &mut |_| {}).unwrap();
        assert_eq!(out.into_inner(), b"\x7fELFabc");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn apple_double_metadata_is_dropped() {
        let dir = scratch("appledouble");
        let path = dir.join("a.zip");
        let mut double = vec![0, 5, 0x16, 0x07, 0, 2, 0, 0];
        double.extend([0u8; 16]);
        double.extend([0, 1]);
        double.extend([0, 0, 0, 9, 0, 0, 0, 38, 0, 0, 0, 2]);
        double.extend([1, 2]);
        zip_of(&path, &[("eboot.bin", b"\x7fELF"), ("__MACOSX/._eboot.bin", &double)]);
        let mut archive = Archive::open(&path, "a.zip").unwrap();
        let summary = inspect(&mut archive).unwrap();
        assert_eq!(summary["files"], 1);
        let _ = fs::remove_dir_all(dir);
    }
}
