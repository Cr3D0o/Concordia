//! Walking a game folder and identifying every regular file in it.
//!
//! Read-only: files are opened, their headers read, and nothing is written or followed. AppleDouble
//! sidecars (`._name`, written by macOS on exFAT) are counted and skipped: they are metadata, not
//! game files. Symlinks and other non-regular entries are counted and skipped too.

use crate::inspect;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    pub size: u64,
    pub format: Option<&'static str>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Report {
    pub root: PathBuf,
    pub entries: Vec<Entry>,
    pub directories: usize,
    pub sidecars: usize,
    pub other_skipped: usize,
    /// Most confident format name -> (files, bytes).
    pub totals: BTreeMap<&'static str, (usize, u64)>,
    pub unknown: usize,
    pub unknown_bytes: u64,
    /// Directories that could not be listed.
    pub problems: Vec<String>,
}

impl Report {
    pub fn bytes(&self) -> u64 {
        self.entries.iter().map(|entry| entry.size).sum()
    }

    pub fn errors(&self) -> usize {
        self.entries
            .iter()
            .filter(|entry| entry.error.is_some())
            .count()
    }

    pub fn rpf9(&self) -> impl Iterator<Item = &Entry> {
        self.entries
            .iter()
            .filter(|entry| entry.format == Some(crate::Format::Rpf9.name()))
    }

    fn add(&mut self, entry: Entry) {
        match entry.format {
            Some(format) => {
                let slot = self.totals.entry(format).or_default();
                slot.0 += 1;
                slot.1 += entry.size;
            }
            None => {
                self.unknown += 1;
                self.unknown_bytes += entry.size;
            }
        }
        self.entries.push(entry);
    }
}

fn describe(path: &Path) -> Entry {
    match inspect(path) {
        Ok(report) => Entry {
            path: report.path.clone(),
            size: report.size,
            format: report
                .detections
                .first()
                .map(|detection| detection.format.name()),
            error: report.errors.first().cloned(),
        },
        Err(error) => Entry {
            path: path.to_path_buf(),
            size: fs::metadata(path)
                .map(|metadata| metadata.len())
                .unwrap_or(0),
            format: None,
            error: Some(error.to_string()),
        },
    }
}

/// Scans a directory tree, or describes a single file when `root` is one.
pub fn scan(root: &Path) -> std::io::Result<Report> {
    let mut report = Report {
        root: root.to_path_buf(),
        ..Report::default()
    };
    let metadata = fs::symlink_metadata(root)?;
    if metadata.is_symlink() {
        report.other_skipped = 1;
        return Ok(report);
    }
    if !metadata.is_dir() {
        let entry = describe(root);
        report.add(entry);
        return Ok(report);
    }

    report.directories = 1;
    let mut stack = vec![root.to_path_buf()];
    while let Some(directory) = stack.pop() {
        let read = match fs::read_dir(&directory) {
            Ok(read) => read,
            Err(error) => {
                report
                    .problems
                    .push(format!("{}: {error}", directory.display()));
                continue;
            }
        };
        let mut children = Vec::new();
        for child in read {
            match child {
                Ok(child) => children.push(child),
                Err(error) => report
                    .problems
                    .push(format!("{}: {error}", directory.display())),
            }
        }
        children.sort_by_key(|child| child.file_name());
        for child in children {
            let name = child.file_name();
            let text = name.to_string_lossy();
            if text == ".DS_Store" {
                report.other_skipped += 1;
                continue;
            }
            if text.starts_with("._") {
                report.sidecars += 1;
                continue;
            }
            let file_type = match child.file_type() {
                Ok(file_type) => file_type,
                Err(error) => {
                    report
                        .problems
                        .push(format!("{}: {error}", child.path().display()));
                    continue;
                }
            };
            if file_type.is_dir() {
                report.directories += 1;
                stack.push(child.path());
            } else if file_type.is_symlink() || !file_type.is_file() {
                report.other_skipped += 1;
            } else {
                let entry = describe(&child.path());
                report.add(entry);
            }
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("xbox-scan-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Scratch(dir)
        }

        fn write(&self, path: &str, bytes: &[u8]) {
            let path = self.0.join(path);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(path, bytes).unwrap();
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn walks_nested_folders_and_skips_mac_sidecars() {
        let scratch = Scratch::new("nested");
        scratch.write("notes.txt", b"nothing recognisable");
        scratch.write("core/a.xml", b"<?xml version=\"1.0\"?><a/>");
        scratch.write("data/._a.xml", &[0u8; 4096]);
        scratch.write(".DS_Store", &[0u8; 16]);
        let report = scan(&scratch.0).unwrap();
        assert_eq!(report.entries.len(), 2);
        assert_eq!(report.directories, 3);
        assert_eq!(report.sidecars, 1);
        assert_eq!(report.other_skipped, 1);
        assert_eq!(report.unknown, 1);
        assert_eq!(
            report.totals.get("XML document").map(|(files, _)| *files),
            Some(1)
        );
        assert!(report.problems.is_empty());
    }

    #[test]
    fn a_single_file_is_a_report_of_one() {
        let scratch = Scratch::new("single");
        scratch.write("pool.ttpf", b"RDS5\0\0\0\0\0\0\0\0\0\0\0\0");
        let report = scan(&scratch.0.join("pool.ttpf")).unwrap();
        assert_eq!(report.entries.len(), 1);
        assert_eq!(report.directories, 0);
        assert_eq!(
            report.entries[0].format,
            Some("Rockstar texture dictionary pool (TTDB)")
        );
    }
}
