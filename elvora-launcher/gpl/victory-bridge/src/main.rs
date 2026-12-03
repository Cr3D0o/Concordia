//! `victory-bridge`: read-only JSON over VIctory's parsers.
//!
//! This program is the process boundary between Elvora (source-available) and
//! the GPL-3.0-or-later VIctory-macOS crates vendored under
//! `elvora-launcher/third_party/victory-macos`. It links those crates; Elvora
//! does not. Nothing here writes to the input file, the guest image or any
//! game-derived store.
//!
//! Protocol 1: one JSON object on stdout for a successful command, one JSON
//! object on stderr for a failure. Exit status 0 success, 1 bad input,
//! 2 usage, 3 I/O.

mod pe;
mod runtime;
mod shader;

use serde::Serialize;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

pub(crate) const PROTOCOL: u32 = 1;
pub(crate) const TOOL: &str = "victory-bridge";
pub(crate) const TOOL_VERSION: &str = env!("CARGO_PKG_VERSION");
/// The vendored tree's recorded upstream revision. Reported by `info` so a
/// consumer can prove which source the bridge was built from.
const UPSTREAM: &str = "VIctory-macOS d6436a3cf84c40c4621619578fbc10235e1e5ef2";

/// Default ceiling on the input file we are willing to load. A title image is
/// under 200 MiB; this leaves room for containers without letting a mistaken
/// path exhaust memory.
const DEFAULT_MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match run(&arguments) {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            let report = ErrorReport {
                protocol: PROTOCOL,
                tool: TOOL,
                tool_version: TOOL_VERSION,
                error: failure.body(),
            };
            let line = serde_json::to_string(&report)
                .unwrap_or_else(|_| "{\"error\":{\"kind\":\"internal\"}}".to_owned());
            let _ = writeln!(io::stderr(), "{line}");
            ExitCode::from(failure.exit_code())
        }
    }
}

fn run(arguments: &[String]) -> Result<(), Failure> {
    let Some((command, rest)) = arguments.split_first() else {
        return Err(Failure::usage(
            "expected one of: info, pe <file>, implib <file>, shader <file>, runtime <file>",
        ));
    };
    match command.as_str() {
        "info" => {
            if !rest.is_empty() {
                return Err(Failure::usage("info takes no arguments"));
            }
            emit(
                &InfoReport {
                    protocol: PROTOCOL,
                    tool: TOOL,
                    tool_version: TOOL_VERSION,
                    command: "info",
                    licence: "GPL-3.0-or-later",
                    upstream: UPSTREAM,
                },
                false,
            )
        }
        "pe" | "implib" | "shader" | "runtime" => {
            let options = Options::parse(rest)?;
            let (bytes, input) = read_input(&options.path, options.max_bytes)?;
            match command.as_str() {
                "pe" => emit(&pe::report(&bytes, input)?, options.pretty),
                "implib" => emit(&pe::import_library_report(&bytes, input)?, options.pretty),
                "runtime" => emit(&runtime::report(&bytes, input)?, options.pretty),
                _ => emit(&shader::report(&bytes, input)?, options.pretty),
            }
        }
        "--help" | "-h" | "help" => Err(Failure::usage(
            "usage: victory-bridge info | pe <file> | implib <file> | shader <file> | \
             runtime <file> [--pretty] [--max-bytes <n>]",
        )),
        other => Err(Failure::usage(format!(
            "unknown command '{other}'; expected info, pe, implib, shader or runtime"
        ))),
    }
}

fn emit<T: Serialize>(report: &T, pretty: bool) -> Result<(), Failure> {
    let mut stdout = io::stdout().lock();
    let encoded = if pretty {
        serde_json::to_writer_pretty(&mut stdout, report)
    } else {
        serde_json::to_writer(&mut stdout, report)
    };
    encoded.map_err(|error| Failure::internal(format!("cannot encode the report: {error}")))?;
    stdout
        .write_all(b"\n")
        .and_then(|()| stdout.flush())
        .map_err(|error| Failure::io(format!("cannot write the report: {error}")))
}

/// The facts every report carries about the bytes it read.
#[derive(Debug, Serialize)]
pub struct InputInfo {
    pub path: String,
    pub bytes: u64,
    pub blake3: String,
}

fn read_input(path: &Path, max_bytes: u64) -> Result<(Vec<u8>, InputInfo), Failure> {
    let metadata = std::fs::metadata(path)
        .map_err(|error| Failure::io(format!("cannot read '{}': {error}", path.display())))?;
    if !metadata.is_file() {
        return Err(Failure::io(format!(
            "'{}' is not a regular file",
            path.display()
        )));
    }
    if metadata.len() > max_bytes {
        return Err(Failure::too_large(format!(
            "'{}' is {} bytes, over the {max_bytes}-byte limit",
            path.display(),
            metadata.len()
        )));
    }
    let bytes = std::fs::read(path)
        .map_err(|error| Failure::io(format!("cannot read '{}': {error}", path.display())))?;
    let blake3 = blake3::hash(&bytes).to_hex().to_string();
    let input = InputInfo {
        path: path.display().to_string(),
        bytes: bytes.len() as u64,
        blake3,
    };
    Ok((bytes, input))
}

struct Options {
    path: PathBuf,
    pretty: bool,
    max_bytes: u64,
}

impl Options {
    fn parse(arguments: &[String]) -> Result<Self, Failure> {
        let mut path = None;
        let mut pretty = false;
        let mut max_bytes = DEFAULT_MAX_BYTES;
        let mut index = 0;
        while index < arguments.len() {
            match arguments[index].as_str() {
                "--pretty" => pretty = true,
                "--max-bytes" => {
                    index += 1;
                    let Some(value) = arguments.get(index) else {
                        return Err(Failure::usage("--max-bytes needs a byte count"));
                    };
                    max_bytes = value.parse().map_err(|_| {
                        Failure::usage(format!("--max-bytes '{value}' is not a byte count"))
                    })?;
                }
                "--help" | "-h" => {
                    return Err(Failure::usage(
                        "usage: victory-bridge pe|implib|shader <file> [--pretty] [--max-bytes <n>]",
                    ));
                }
                flag if flag.starts_with('-') => {
                    return Err(Failure::usage(format!("unknown option '{flag}'")));
                }
                value => {
                    if path.is_some() {
                        return Err(Failure::usage(format!("unexpected second path '{value}'")));
                    }
                    path = Some(PathBuf::from(value));
                }
            }
            index += 1;
        }
        let Some(path) = path else {
            return Err(Failure::usage("expected a file path"));
        };
        Ok(Self {
            path,
            pretty,
            max_bytes,
        })
    }
}

#[derive(Debug, Serialize)]
struct InfoReport {
    protocol: u32,
    tool: &'static str,
    tool_version: &'static str,
    command: &'static str,
    licence: &'static str,
    upstream: &'static str,
}

#[derive(Debug, Serialize)]
struct ErrorReport {
    protocol: u32,
    tool: &'static str,
    tool_version: &'static str,
    error: ErrorBody,
}

#[derive(Debug, Serialize)]
struct ErrorBody {
    kind: &'static str,
    message: String,
}

#[derive(Debug)]
pub struct Failure {
    kind: &'static str,
    message: String,
}

impl Failure {
    pub fn malformed(message: impl Into<String>) -> Self {
        Self {
            kind: "malformed",
            message: message.into(),
        }
    }

    pub fn unsupported(message: impl Into<String>) -> Self {
        Self {
            kind: "unsupported-format",
            message: message.into(),
        }
    }

    pub fn io(message: impl Into<String>) -> Self {
        Self {
            kind: "io",
            message: message.into(),
        }
    }

    pub fn too_large(message: impl Into<String>) -> Self {
        Self {
            kind: "too-large",
            message: message.into(),
        }
    }

    pub fn usage(message: impl Into<String>) -> Self {
        Self {
            kind: "usage",
            message: message.into(),
        }
    }

    fn internal(message: impl Into<String>) -> Self {
        Self {
            kind: "internal",
            message: message.into(),
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    fn exit_code(&self) -> u8 {
        match self.kind {
            "usage" => 2,
            "io" | "too-large" => 3,
            _ => 1,
        }
    }

    fn body(&self) -> ErrorBody {
        ErrorBody {
            kind: self.kind,
            message: self.message.clone(),
        }
    }
}

impl From<victory_pe::PeError> for Failure {
    fn from(error: victory_pe::PeError) -> Self {
        match error {
            victory_pe::PeError::Unsupported(message) => Self::unsupported(message),
            victory_pe::PeError::Malformed(message) => Self::malformed(message),
        }
    }
}
