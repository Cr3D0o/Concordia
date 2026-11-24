use super::archive::{valid_path, Archive};
use super::msg::{t, tp, Result};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

#[derive(Debug)]
pub struct Converted {
    pub executable: PathBuf,
    pub diagnostics: Option<PathBuf>,
    pub modules: Vec<(String, PathBuf)>,
}

pub enum Writer {
    Zip(Box<ZipWriter<BufWriter<File>>>),
    Dir(PathBuf),
}

impl Writer {
    pub fn zip(path: &Path) -> Result<Writer> {
        Ok(Writer::Zip(Box::new(ZipWriter::new(BufWriter::new(File::create(path)?)))))
    }

    fn phase(&self) -> &'static str {
        match self {
            Writer::Zip(_) => "phaseCompressingZip",
            Writer::Dir(_) => "phaseWritingFiles",
        }
    }

    fn add_dir(&mut self, name: &str) -> Result<()> {
        match self {
            Writer::Zip(zip) => zip.add_directory(name.trim_end_matches('/'), SimpleFileOptions::default().unix_permissions(0o755))?,
            Writer::Dir(root) => fs::create_dir_all(root.join(name))?,
        }
        Ok(())
    }

    fn add_file(&mut self, name: &str, mode: u32, body: &mut dyn FnMut(&mut dyn Write) -> Result<()>) -> Result<()> {
        match self {
            Writer::Zip(zip) => {
                let options = SimpleFileOptions::default()
                    .compression_method(CompressionMethod::Deflated)
                    .compression_level(Some(6))
                    .large_file(true)
                    .unix_permissions(mode);
                zip.start_file(name, options)?;
                body(zip.as_mut())
            }
            Writer::Dir(root) => {
                let path = root.join(name);
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent)?;
                }
                let mut file = BufWriter::new(File::create(&path)?);
                body(&mut file)?;
                file.flush()?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    fs::set_permissions(&path, fs::Permissions::from_mode(mode))?;
                }
                Ok(())
            }
        }
    }

    pub fn finish(self) -> Result<()> {
        if let Writer::Zip(zip) = self {
            zip.finish()?.flush()?;
        }
        Ok(())
    }
}

fn copy_reader(reader: &mut dyn Read, out: &mut dyn Write, size: u64, name: &str, progress: &mut dyn FnMut(u64), cancel: &AtomicBool) -> Result<()> {
    let mut buffer = vec![0u8; 1 << 20];
    let mut done = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(t("cancelled"));
        }
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        done += read as u64;
        if done > size {
            return Err(tp("unexpectedSize", json!({ "name": name })));
        }
        out.write_all(&buffer[..read])?;
        progress(done);
    }
    if done != size {
        return Err(tp("incorrectSize", json!({ "name": name })));
    }
    Ok(())
}

fn file_mode(mode: u32) -> u32 {
    if mode & 0o777 != 0 {
        mode & 0o777
    } else {
        0o644
    }
}

#[allow(clippy::too_many_arguments)]
pub fn package(
    archive: &mut Archive,
    converted: &Converted,
    output_name: &str,
    libraries: &Path,
    writer: &mut Writer,
    prefix: Option<&str>,
    report: &mut dyn FnMut(Value),
    cancel: &AtomicBool,
) -> Result<()> {
    let mut libs = ZipArchive::new(BufReader::new(File::open(libraries)?))?;
    if libs.is_empty() || libs.len() > 4096 {
        return Err(t("invalidLibraryArchive"));
    }
    let output_path = |name: &str| -> Result<String> {
        let path = match prefix {
            Some(prefix) => format!("{prefix}{name}"),
            None => name.to_string(),
        };
        valid_path(&path)?;
        Ok(path)
    };
    let mut names = HashSet::new();
    let mut claim = |name: &str| -> Result<()> {
        let key = output_path(name)?.trim_end_matches('/').to_lowercase();
        if !names.insert(key) {
            return Err(tp("outputPathCollision", json!({ "name": name })));
        }
        Ok(())
    };
    let mut library_entries = Vec::new();
    for index in 0..libs.len() {
        let entry = libs.by_index_raw(index)?;
        let name = entry.name()?.to_string();
        let mode = entry.unix_mode().unwrap_or(0) & 0xf000;
        if !name.starts_with("libs/") || entry.encrypted() || mode == 0xa000 {
            return Err(t("invalidLibraryLayout"));
        }
        if !matches!(entry.compression(), CompressionMethod::Stored | CompressionMethod::Deflated) {
            return Err(tp("unsupportedCompression", json!({ "name": name })));
        }
        if mode != 0 && mode != 0x8000 && mode != 0x4000 {
            return Err(tp("unsupportedSpecialFile", json!({ "name": name })));
        }
        claim(&name)?;
        library_entries.push((index, name, entry.is_dir(), entry.size(), entry.unix_mode().unwrap_or(0)));
    }
    let replaced: HashSet<&str> = converted.modules.iter().map(|(name, _)| name.as_str()).collect();
    let original: Vec<(usize, String)> = archive
        .files
        .iter()
        .filter(|item| !replaced.contains(format!("app0/{}", item.name).as_str()))
        .map(|item| (item.entry, item.name.clone()))
        .collect();
    for (_, name) in &original {
        claim(&format!("app0/{name}"))?;
    }
    claim(output_name)?;
    if converted.diagnostics.is_some() {
        claim("windows-diagnostics-imports.txt")?;
    }
    for (name, _) in &converted.modules {
        if !["app0/sce_module/", "app0/sce_modules/", "app0/prx/"].iter().any(|p| name.starts_with(p)) {
            return Err(t("invalidModulePath"));
        }
        claim(name)?;
    }
    let mut outputs: Vec<(String, bool)> = library_entries.iter().map(|e| (e.1.clone(), e.2)).collect();
    outputs.extend(original.iter().map(|(entry, name)| (format!("app0/{name}"), archive.entries[*entry].directory)));
    outputs.push((output_name.to_string(), false));
    if converted.diagnostics.is_some() {
        outputs.push(("windows-diagnostics-imports.txt".into(), false));
    }
    outputs.extend(converted.modules.iter().map(|(name, _)| (name.clone(), false)));
    let files: HashSet<String> = outputs.iter().filter(|(_, dir)| !dir).map(|(name, _)| name.to_lowercase()).collect();
    for (name, _) in &outputs {
        let parts: Vec<String> = name.trim_end_matches('/').to_lowercase().split('/').map(String::from).collect();
        for index in 1..parts.len() {
            let parent = parts[..index].join("/");
            if files.contains(&parent) {
                return Err(tp("outputPathCollision", json!({ "name": parent })));
            }
        }
    }

    let phase = writer.phase();
    let add_path = |writer: &mut Writer, name: &str, path: &Path, mode: u32, report: &mut dyn FnMut(Value)| -> Result<()> {
        let target = output_path(name)?;
        let size = fs::metadata(path)?.len();
        let mut source = BufReader::new(File::open(path)?);
        writer.add_file(&target, mode, &mut |out| {
            copy_reader(&mut source, out, size, &target, &mut |done| {
                report(json!({ "phase": { "$t": phase }, "input": target, "completed": done, "total": size }))
            }, cancel)
        })
    };
    add_path(writer, output_name, &converted.executable, 0o755, report)?;
    if let Some(diagnostics) = &converted.diagnostics {
        add_path(writer, "windows-diagnostics-imports.txt", diagnostics, 0o644, report)?;
    }
    for (name, path) in &converted.modules {
        add_path(writer, name, path, 0o755, report)?;
    }
    for (index, name, directory, size, mode) in library_entries {
        let target = output_path(&name)?;
        if directory {
            writer.add_dir(&target)?;
            continue;
        }
        let mut entry = libs.by_index(index)?;
        writer.add_file(&target, file_mode(mode), &mut |out| {
            copy_reader(&mut entry, out, size, &target, &mut |done| {
                report(json!({ "phase": { "$t": phase }, "input": target, "completed": done, "total": size }))
            }, cancel)
        })?;
    }
    for (entry, name) in original {
        let target = output_path(&format!("app0/{name}"))?;
        let info = archive.entries[entry].clone();
        if info.directory {
            writer.add_dir(&target)?;
            continue;
        }
        let mut failure = None;
        writer.add_file(&target, file_mode(info.unix_mode), &mut |out| {
            if cancel.load(Ordering::Relaxed) {
                return Err(t("cancelled"));
            }
            let result = archive.copy(entry, out, &mut |done| {
                report(json!({ "phase": { "$t": phase }, "input": target, "completed": done, "total": info.size }))
            });
            if let Err(error) = &result {
                failure = Some(error.clone());
            }
            result
        })?;
        if let Some(error) = failure {
            return Err(error);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("anyps5-package-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn zip_of(path: &Path, files: &[(&str, &[u8])]) {
        let mut writer = ZipWriter::new(File::create(path).unwrap());
        for (name, bytes) in files {
            if name.ends_with('/') {
                writer.add_directory(name.trim_end_matches('/'), SimpleFileOptions::default()).unwrap();
            } else {
                writer.start_file(*name, SimpleFileOptions::default()).unwrap();
                writer.write_all(bytes).unwrap();
            }
        }
        writer.finish().unwrap();
    }

    struct Fixture {
        dir: std::path::PathBuf,
        archive: Archive,
        converted: Converted,
        libraries: std::path::PathBuf,
    }

    fn fixture(name: &str, libraries: &[(&str, &[u8])], module_name: &str) -> Fixture {
        let dir = scratch(name);
        let input = dir.join("game.zip");
        zip_of(&input, &[
            ("eboot.bin", b"\x7fELForiginal"),
            ("sce_module/libc.prx", b"\x7fELFmodule"),
            ("sce_sys/param.json", b"{}"),
        ]);
        let mut archive = Archive::open(&input, "game.zip").unwrap();
        archive.inspect(&mut |_| {}).unwrap();
        let executable = dir.join("out-eboot");
        fs::write(&executable, b"CONVERTED-EXE").unwrap();
        let module = dir.join("out-libc");
        fs::write(&module, b"CONVERTED-MODULE").unwrap();
        let library_zip = dir.join("libraries.zip");
        zip_of(&library_zip, libraries);
        Fixture {
            dir,
            archive,
            converted: Converted { executable, diagnostics: None, modules: vec![(module_name.to_string(), module)] },
            libraries: library_zip,
        }
    }

    fn run(fixture: &mut Fixture, prefix: Option<&str>, cancel: &AtomicBool) -> Result<Vec<String>> {
        let output = fixture.dir.join("result.zip");
        let mut writer = Writer::zip(&output)?;
        package(&mut fixture.archive, &fixture.converted, "eboot", &fixture.libraries, &mut writer, prefix, &mut |_| {}, cancel)?;
        writer.finish()?;
        let mut zip = ZipArchive::new(File::open(&output).unwrap()).unwrap();
        let mut names: Vec<String> = (0..zip.len()).map(|index| zip.by_index_raw(index).unwrap().name().unwrap().to_string()).collect();
        names.sort();
        Ok(names)
    }

    fn read(fixture: &Fixture, name: &str) -> Vec<u8> {
        let mut zip = ZipArchive::new(File::open(fixture.dir.join("result.zip")).unwrap()).unwrap();
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut zip.by_name(name).unwrap(), &mut bytes).unwrap();
        bytes
    }

    const LIBRARIES: [(&str, &[u8]); 2] = [("libs/", b""), ("libs/libc.so", b"LIB")];

    #[test]
    fn output_holds_the_executable_libraries_originals_and_converted_modules() {
        let mut fixture = fixture("full", &LIBRARIES, "app0/sce_module/libc.prx");
        let names = run(&mut fixture, None, &AtomicBool::new(false)).unwrap();
        assert_eq!(names, ["app0/eboot.bin", "app0/sce_module/libc.prx", "app0/sce_sys/param.json", "eboot", "libs/", "libs/libc.so"]);
        assert_eq!(read(&fixture, "eboot"), b"CONVERTED-EXE");
        assert_eq!(read(&fixture, "app0/sce_module/libc.prx"), b"CONVERTED-MODULE", "the converted module replaces the dumped one");
        assert_eq!(read(&fixture, "app0/eboot.bin"), b"\x7fELForiginal");
        assert_eq!(read(&fixture, "libs/libc.so"), b"LIB");
        let _ = fs::remove_dir_all(&fixture.dir);
    }

    #[test]
    fn a_batch_prefix_puts_every_path_under_its_folder() {
        let mut fixture = fixture("prefix", &LIBRARIES, "app0/sce_module/libc.prx");
        let names = run(&mut fixture, Some("one/"), &AtomicBool::new(false)).unwrap();
        assert!(names.iter().all(|name| name.starts_with("one/")), "{names:?}");
        assert!(names.contains(&"one/eboot".to_string()));
        let _ = fs::remove_dir_all(&fixture.dir);
    }

    #[test]
    fn libraries_outside_the_libs_folder_are_refused() {
        let mut fixture = fixture("layout", &[("other/libc.so", b"LIB")], "app0/sce_module/libc.prx");
        let error = run(&mut fixture, None, &AtomicBool::new(false)).unwrap_err();
        assert_eq!(error.key(), Some("invalidLibraryLayout"));
        let _ = fs::remove_dir_all(&fixture.dir);
    }

    #[test]
    fn an_empty_library_archive_is_refused() {
        let mut fixture = fixture("empty", &[], "app0/sce_module/libc.prx");
        let error = run(&mut fixture, None, &AtomicBool::new(false)).unwrap_err();
        assert_eq!(error.key(), Some("invalidLibraryArchive"));
        let _ = fs::remove_dir_all(&fixture.dir);
    }

    #[test]
    fn converted_modules_must_sit_in_a_module_folder() {
        let mut fixture = fixture("module", &LIBRARIES, "app0/data/libc.prx");
        let error = run(&mut fixture, None, &AtomicBool::new(false)).unwrap_err();
        assert_eq!(error.key(), Some("invalidModulePath"));
        let _ = fs::remove_dir_all(&fixture.dir);
    }

    #[test]
    fn a_library_that_collides_with_the_executable_is_refused() {
        let mut fixture = fixture("collide", &[("libs/", b""), ("libs/x", b"1")], "app0/sce_module/libc.prx");
        fixture.converted.diagnostics = Some(fixture.dir.join("out-eboot"));
        let names = run(&mut fixture, None, &AtomicBool::new(false)).unwrap();
        assert!(names.contains(&"windows-diagnostics-imports.txt".to_string()));
        zip_of(&fixture.libraries, &[("libs/", b""), ("libs/x", b"1"), ("libs/X", b"2")]);
        let error = run(&mut fixture, None, &AtomicBool::new(false)).unwrap_err();
        assert_eq!(error.key(), Some("outputPathCollision"), "paths differing only by case collide");
        let _ = fs::remove_dir_all(&fixture.dir);
    }

    #[test]
    fn a_cancelled_copy_stops_with_the_cancelled_message() {
        let mut fixture = fixture("cancel", &LIBRARIES, "app0/sce_module/libc.prx");
        let error = run(&mut fixture, None, &AtomicBool::new(true)).unwrap_err();
        assert_eq!(error.key(), Some("cancelled"));
        let _ = fs::remove_dir_all(&fixture.dir);
    }
}
