//! `xbox-compat <dump>`: print a read-only macOS compatibility report for an Xbox Series dump.
//!
//! This does not run the title. It identifies the game executable and RPF9 archives, classifies
//! the Windows/Xbox imports, and lists the runtime layers macOS still needs.

use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use xbox_detect::compat::{self, clean};
use xbox_detect::metadata;

const USAGE: &str = "usage: xbox-compat <dump-or-file> [--json] [--out FILE [--force]]
  --json      print the launcher's title metadata JSON (object, or null when there is no title)
  --out FILE  write the same report to FILE (stdout is always written)
  --force     replace an existing report file; never a file inside the dump
  --help      show this help

The dump is read-only. With `--json`, `--out` and `--force` do not apply. `--out` must point
outside the scanned dump; an existing report is not replaced unless `--force` is given. The report
never maps, relocates, patches or executes a game image.";

fn usage() -> ExitCode {
    eprintln!("{USAGE}");
    ExitCode::from(2)
}

fn canonical_candidate(path: &Path) -> io::Result<PathBuf> {
    if path.exists() {
        return fs::canonicalize(path);
    }
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let parent = fs::canonicalize(parent)?;
    let name = path.file_name().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "the output needs a file name")
    })?;
    Ok(parent.join(name))
}

/// The report must never land inside the dump, and an existing report is only replaced on request.
fn checked_output(root: &Path, output: &Path, force: bool) -> Result<PathBuf, String> {
    let root_absolute = fs::canonicalize(root)
        .map_err(|error| format!("{}: {error}", clean(&root.display().to_string())))?;
    let output_absolute = canonical_candidate(output)
        .map_err(|error| format!("{}: {error}", clean(&output.display().to_string())))?;
    let root_is_directory = fs::metadata(&root_absolute)
        .map(|metadata| metadata.is_dir())
        .unwrap_or(false);

    if root_is_directory && output_absolute.starts_with(&root_absolute) {
        return Err(format!(
            "{}: refusing to write a report inside the scanned dump; choose a path outside it",
            clean(&output.display().to_string())
        ));
    }
    if !root_is_directory && output_absolute == root_absolute {
        return Err(format!(
            "{}: refusing to replace the scanned file with a report",
            clean(&output.display().to_string())
        ));
    }
    if output_absolute.exists() {
        let metadata = fs::metadata(&output_absolute)
            .map_err(|error| format!("{}: {error}", clean(&output.display().to_string())))?;
        if !metadata.is_file() {
            return Err(format!(
                "{}: the report path is not a regular file",
                clean(&output.display().to_string())
            ));
        }
        if !force {
            return Err(format!(
                "{}: report already exists; pass --force to replace it",
                clean(&output.display().to_string())
            ));
        }
    }
    Ok(output_absolute)
}

fn write_atomic(path: &Path, text: &str) -> io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("report");
    let mut temporary = None;
    for attempt in 0..100u32 {
        let candidate = parent.join(format!(
            ".{name}.elvora-tmp-{}-{attempt}",
            std::process::id()
        ));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => {
                temporary = Some((candidate, file));
                break;
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    let Some((temporary_path, mut file)) = temporary else {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "could not create a temporary report file",
        ));
    };
    let write_result = (|| {
        file.write_all(text.as_bytes())?;
        file.sync_all()
    })();
    drop(file);
    let result = write_result.and_then(|()| fs::rename(&temporary_path, path));
    if result.is_err() {
        let _ = fs::remove_file(&temporary_path);
    }
    result
}

fn main() -> ExitCode {
    let mut root: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut force = false;
    let mut json = false;
    let mut arguments = std::env::args_os().skip(1);
    while let Some(argument) = arguments.next() {
        if argument == "--help" || argument == "-h" {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        if argument == "--force" {
            force = true;
        } else if argument == "--json" {
            json = true;
        } else if argument == "--out" {
            match arguments.next() {
                Some(path) => out = Some(PathBuf::from(path)),
                None => return usage(),
            }
        } else if root.is_none() {
            root = Some(PathBuf::from(argument));
        } else {
            return usage();
        }
    }
    let Some(root) = root else {
        return usage();
    };
    if json {
        if out.is_some() || force {
            return usage();
        }
        match metadata::title_in(&root) {
            Ok(Some(title)) => match serde_json::to_string(&title) {
                Ok(text) => println!("{text}"),
                Err(error) => {
                    eprintln!("{}: {error}", clean(&root.display().to_string()));
                    return ExitCode::FAILURE;
                }
            },
            Ok(None) => println!("null"),
            Err(error) => {
                eprintln!(
                    "{}: {}",
                    clean(&root.display().to_string()),
                    clean(&error.to_string())
                );
                return ExitCode::FAILURE;
            }
        }
        return ExitCode::SUCCESS;
    }
    let report = match compat::analyze(&root) {
        Ok(report) => report,
        Err(error) => {
            eprintln!(
                "{}: {}",
                clean(&root.display().to_string()),
                clean(&error.to_string())
            );
            return ExitCode::FAILURE;
        }
    };
    let text = report.render();
    print!("{text}");
    if let Some(path) = out {
        let path = match checked_output(&root, &path, force) {
            Ok(path) => path,
            Err(error) => {
                eprintln!("{error}");
                return ExitCode::FAILURE;
            }
        };
        match write_atomic(&path, &text) {
            Ok(()) => eprintln!("report written to {}", clean(&path.display().to_string())),
            Err(error) => {
                eprintln!(
                    "{}: {}",
                    clean(&path.display().to_string()),
                    clean(&error.to_string())
                );
                return ExitCode::FAILURE;
            }
        }
    }
    ExitCode::SUCCESS
}
