//! The launcher's conversion and decoding backend.
//!
//! Swift owns the interface and app bundle; every byte-level conversion lives here: SELF
//! containers unwrapped, `.ffpfsc` PFS/PFSC images and zip dumps read and unpacked, and a
//! relinked Mach-O's patches and output resolution written.

mod archive;
mod macho;
mod paths;
mod pfs;
mod self_unwrap;
mod zipfmt;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn usage() -> ExitCode {
    eprintln!(
        "usage: concordia-backend unwrap-self <input.self> <output.elf>\n       \
         concordia-backend check-self <input.self>\n       \
         concordia-backend plan <archive> [icon-out]\n       \
         concordia-backend unpack <archive> <folder>\n       \
         concordia-backend apply-patches <patches.json> <eboot>\n       \
         concordia-backend resolution-offsets <patches.json> <eboot>\n       \
         concordia-backend write-resolution <patches.json> <eboot> <WIDTHxHEIGHT>"
    );
    ExitCode::from(2)
}

fn is_ffpfsc(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.eq_ignore_ascii_case("ffpfsc"))
        .unwrap_or(false)
}

fn plan(path: &Path, icon: Option<&Path>) -> ExitCode {
    let read = if is_ffpfsc(path) {
        pfs::plan(path)
    } else {
        zipfmt::plan(path)
    };
    match read {
        Ok(plan) => {
            if let (Some(icon), Some(bytes)) = (icon, plan.icon.as_deref()) {
                if let Err(error) = fs::write(icon, bytes) {
                    eprintln!("concordia-backend: cannot write {}: {error}", icon.display());
                    return ExitCode::FAILURE;
                }
            }
            println!("{}", plan.json());
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn unpack(path: &Path, dest: &Path) -> ExitCode {
    archive::watch_cancel();
    let progress = |done: i64, total: i64| {
        eprintln!("progress {done} {total}");
    };
    let cancel = archive::cancelled;
    let read = if is_ffpfsc(path) {
        pfs::unpack(path, dest, &progress, &cancel)
    } else {
        zipfmt::unpack(path, dest, &progress, &cancel)
    };
    match read {
        Ok(()) => ExitCode::SUCCESS,
        Err(archive::UnpackError::Cancelled) => {
            eprintln!("cancelled");
            ExitCode::from(3)
        }
        Err(archive::UnpackError::Message(message)) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn main() -> ExitCode {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let at = |index: usize| PathBuf::from(&arguments[index]);
    match arguments.as_slice() {
        [command, input, output] if command == "unwrap-self" => {
            let bytes = match fs::read(input) {
                Ok(bytes) => bytes,
                Err(error) => {
                    eprintln!("concordia-backend: cannot read {input}: {error}");
                    return ExitCode::FAILURE;
                }
            };
            let elf = match self_unwrap::unwrap(&bytes) {
                Ok(elf) => elf,
                Err(error) => {
                    eprintln!("concordia-backend: {error}");
                    return ExitCode::FAILURE;
                }
            };
            if let Err(error) = fs::write(output, &elf) {
                eprintln!("concordia-backend: cannot write {output}: {error}");
                return ExitCode::FAILURE;
            }
            println!("{}", elf.len());
            ExitCode::SUCCESS
        }
        [command, input] if command == "check-self" => {
            let bytes = match fs::read(input) {
                Ok(bytes) => bytes,
                Err(error) => {
                    eprintln!("concordia-backend: cannot read {input}: {error}");
                    return ExitCode::FAILURE;
                }
            };
            if !self_unwrap::is_container(&bytes) {
                eprintln!("concordia-backend: {input} is not a SELF container");
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
        [command, input] if command == "plan" => plan(&at(1), None),
        [command, input, icon] if command == "plan" => plan(&at(1), Some(&at(2))),
        [command, input, dest] if command == "unpack" => unpack(&at(1), &at(2)),
        [command, patches, eboot] if command == "apply-patches" => {
            match macho::apply(&at(1), &at(2)) {
                Ok(results) => {
                    let entries: Vec<String> = results
                        .iter()
                        .map(|(name, state)| {
                            format!(
                                "[{},{}]",
                                archive::json_string(name),
                                archive::json_string(state)
                            )
                        })
                        .collect();
                    println!("[{}]", entries.join(","));
                    ExitCode::SUCCESS
                }
                Err(message) => {
                    eprintln!("{message}");
                    ExitCode::FAILURE
                }
            }
        }
        [command, patches, eboot] if command == "resolution-offsets" => {
            match macho::resolution_offsets(&at(1), &at(2)) {
                Ok(Some((width, height))) => {
                    println!("{{\"width\":{width},\"height\":{height}}}");
                    ExitCode::SUCCESS
                }
                Ok(None) => {
                    println!("null");
                    ExitCode::SUCCESS
                }
                Err(message) => {
                    eprintln!("{message}");
                    ExitCode::FAILURE
                }
            }
        }
        [command, patches, eboot, resolution] if command == "write-resolution" => {
            match macho::write_resolution(&at(1), &at(2), resolution) {
                Ok(()) => ExitCode::SUCCESS,
                Err(message) => {
                    eprintln!("{message}");
                    ExitCode::FAILURE
                }
            }
        }
        _ => usage(),
    }
}
