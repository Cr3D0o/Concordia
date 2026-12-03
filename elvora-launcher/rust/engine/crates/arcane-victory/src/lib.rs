//! ARCANE's client for `victory-bridge`, a separate GPL-3.0-or-later program.
//!
//! Elvora links no VIctory code. The bridge is built from the vendored tree
//! under `elvora-launcher/third_party/victory-macos` as its own workspace, and
//! this crate talks to it over argv/stdout/stderr. The boundary is deliberate:
//! a combined binary would have to be conveyed under GPL-3.0 as a whole, while
//! Elvora's own licence grants no right to distribute it.
//!
//! Protocol 1 is strict. Every report type rejects unknown fields, so a bridge
//! built from different source fails loudly instead of being half-read.

mod report;

pub use report::*;

use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::Value;
use std::ffi::OsStr;
use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The only protocol this client speaks.
pub const PROTOCOL: u32 = 1;
/// The program name the bridge reports and the file name searched for.
pub const TOOL: &str = "victory-bridge";
/// The licence the bridge must report. A bridge under any other licence is
/// not the work this client was written for.
pub const LICENCE: &str = "GPL-3.0-or-later";
/// Where the vendored source and the separate workspace live, relative to the
/// repository root.
pub const SOURCE_RELATIVE: &str = "elvora-launcher/third_party/victory-macos";

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
/// A PE report for a 185 MiB title with every import is a few MiB. 64 MiB
/// leaves room for a large shader inventory and still bounds memory.
const DEFAULT_MAX_OUTPUT: usize = 64 * 1024 * 1024;
const MAX_STDERR: usize = 1024 * 1024;
const STDERR_TAIL: usize = 4096;

/// What the bridge says about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeInfo {
    pub program: PathBuf,
    pub tool_version: String,
    pub licence: String,
    /// The upstream revision the bridge was built from.
    pub upstream: String,
}

/// A configured bridge executable. Constructing one does not run it.
#[derive(Debug, Clone)]
pub struct Bridge {
    program: PathBuf,
    timeout: Duration,
    max_output: usize,
}

impl Bridge {
    /// Uses `program` and the default limits. The program is not checked
    /// until it runs, so a test double can be any executable.
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            timeout: DEFAULT_TIMEOUT,
            max_output: DEFAULT_MAX_OUTPUT,
        }
    }

    /// Finds the bridge, in order:
    ///
    /// 1. `explicit`, when given;
    /// 2. `ELVORA_VICTORY_BRIDGE`;
    /// 3. a `victory-bridge` file beside this executable;
    /// 4. the development build in the separate GPL workspace.
    ///
    /// An explicit path or `ELVORA_VICTORY_BRIDGE` is authoritative: when it
    /// is set and is not a file, discovery fails instead of silently running a
    /// different binary. Only the candidates Elvora chose itself are skipped,
    /// and every skipped candidate is named in the error.
    pub fn discover(explicit: Option<&Path>) -> Result<Self, BridgeError> {
        let mut searched = Vec::new();
        if let Some(path) = explicit {
            return if path.is_file() {
                Ok(Self::new(path))
            } else {
                Err(BridgeError::InvalidPath {
                    path: path.to_path_buf(),
                    origin: "explicit --bridge",
                })
            };
        }
        if let Some(path) = std::env::var_os("ELVORA_VICTORY_BRIDGE") {
            let path = PathBuf::from(path);
            return if path.is_file() {
                Ok(Self::new(path))
            } else {
                Err(BridgeError::InvalidPath {
                    path,
                    origin: "ELVORA_VICTORY_BRIDGE",
                })
            };
        }
        if let Ok(executable) = std::env::current_exe() {
            if let Some(directory) = executable.parent() {
                let path = directory.join(TOOL);
                if path.is_file() {
                    return Ok(Self::new(path));
                }
                searched.push(path);
            }
        }
        for profile in ["release", "debug"] {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../../../gpl")
                .join(TOOL)
                .join("target")
                .join(profile)
                .join(TOOL);
            if path.is_file() {
                return Ok(Self::new(path));
            }
            searched.push(path);
        }
        Err(BridgeError::NotConfigured { searched })
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn with_max_output(mut self, max_output: usize) -> Self {
        self.max_output = max_output;
        self
    }

    pub fn program(&self) -> &Path {
        &self.program
    }

    /// Runs `info` and checks the identity and licence it reports.
    pub fn info(&self) -> Result<BridgeInfo, BridgeError> {
        let stdout = self.run(&[OsStr::new("info")])?;
        let (tool_version, body): (String, InfoBody) = self.decode(&stdout, "info")?;
        if body.licence != LICENCE {
            return Err(self.protocol(format!(
                "the program reports licence '{}', not '{LICENCE}'",
                body.licence
            )));
        }
        Ok(BridgeInfo {
            program: self.program.clone(),
            tool_version,
            licence: body.licence,
            upstream: body.upstream,
        })
    }

    /// Reads a PE32+ image. Read-only: the bridge never writes to the file.
    pub fn pe(&self, path: &Path) -> Result<PeReport, BridgeError> {
        let stdout = self.run(&[OsStr::new("pe"), path.as_os_str()])?;
        let (_, report): (String, PeReport) = self.decode(&stdout, "pe")?;
        Ok(report)
    }

    /// Reads build identity and the build's runtime patches. Read-only: the
    /// bridge never writes to the file and never patches anything.
    pub fn runtime(&self, path: &Path) -> Result<RuntimeReport, BridgeError> {
        let stdout = self.run(&[OsStr::new("runtime"), path.as_os_str()])?;
        let (_, report): (String, RuntimeReport) = self.decode(&stdout, "runtime")?;
        Ok(report)
    }

    /// Reads a COFF import library.
    pub fn import_library(&self, path: &Path) -> Result<ImplibReport, BridgeError> {
        let stdout = self.run(&[OsStr::new("implib"), path.as_os_str()])?;
        let (_, report): (String, ImplibReport) = self.decode(&stdout, "implib")?;
        Ok(report)
    }

    /// Inventories shader containers. No program bytes are returned.
    pub fn shader(&self, path: &Path) -> Result<ShaderReport, BridgeError> {
        let stdout = self.run(&[OsStr::new("shader"), path.as_os_str()])?;
        let (_, report): (String, ShaderReport) = self.decode(&stdout, "shader")?;
        Ok(report)
    }

    fn run(&self, arguments: &[&OsStr]) -> Result<Vec<u8>, BridgeError> {
        // A user-supplied timeout can be larger than the platform's clock can
        // represent. Refuse it before spawning instead of panicking on
        // `Instant + Duration`.
        let Some(deadline) = Instant::now().checked_add(self.timeout) else {
            return Err(BridgeError::InvalidTimeout {
                seconds: self.timeout.as_secs_f64(),
            });
        };
        let mut child = Command::new(&self.program)
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|source| BridgeError::Spawn {
                program: self.program.clone(),
                source,
            })?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| self.protocol("the child has no stdout pipe, which cannot happen"))?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| self.protocol("the child has no stderr pipe, which cannot happen"))?;
        let output_limit = self.max_output;
        let stdout_reader = std::thread::spawn(move || read_bounded(stdout, output_limit));
        let stderr_reader = std::thread::spawn(move || read_bounded(stderr, MAX_STDERR));

        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {}
                Err(source) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    // Do not join the readers: a grandchild may still hold the
                    // pipes open, and waiting for it would defeat the point.
                    drop(stdout_reader);
                    drop(stderr_reader);
                    return Err(BridgeError::Io {
                        program: self.program.clone(),
                        source,
                    });
                }
            }
            if Instant::now() >= deadline {
                // Killing the direct child is the contract. A child that
                // leaves a grandchild holding the pipes must not make the
                // timeout wait for that grandchild, so the readers are
                // detached rather than joined.
                let _ = child.kill();
                let _ = child.wait();
                drop(stdout_reader);
                drop(stderr_reader);
                return Err(BridgeError::Timeout {
                    program: self.program.clone(),
                    seconds: self.timeout.as_secs_f64(),
                });
            }
            std::thread::sleep(Duration::from_millis(5));
        };

        let (stdout, truncated) = stdout_reader.join().unwrap_or_default();
        let (stderr, _) = stderr_reader.join().unwrap_or_default();

        if !status.success() {
            let refused = serde_json::from_slice::<ErrorEnvelope>(&stderr).ok();
            return Err(match refused {
                Some(envelope) => BridgeError::Refused {
                    program: self.program.clone(),
                    code: status.code(),
                    kind: envelope.error.kind,
                    message: envelope.error.message,
                },
                None => BridgeError::Failed {
                    program: self.program.clone(),
                    code: status.code(),
                    stderr: tail(&stderr),
                },
            });
        }
        if truncated {
            return Err(self.protocol(format!(
                "the report exceeded the {} MiB output limit",
                self.max_output / (1024 * 1024)
            )));
        }
        if stdout.is_empty() {
            return Err(self.protocol("the program exited successfully with an empty report"));
        }
        Ok(stdout)
    }

    fn decode<T: DeserializeOwned>(
        &self,
        stdout: &[u8],
        command: &str,
    ) -> Result<(String, T), BridgeError> {
        let value: Value = serde_json::from_slice(stdout)
            .map_err(|error| self.protocol(format!("the report is not JSON: {error}")))?;
        let Some(object) = value.as_object() else {
            return Err(self.protocol("the report is not a JSON object"));
        };
        let protocol = object
            .get("protocol")
            .and_then(Value::as_u64)
            .ok_or_else(|| self.protocol("the report has no numeric protocol"))?;
        if protocol != u64::from(PROTOCOL) {
            return Err(self.protocol(format!("the report is protocol {protocol}, not {PROTOCOL}")));
        }
        let tool = object
            .get("tool")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if tool != TOOL {
            return Err(self.protocol(format!("the report names tool '{tool}', not '{TOOL}'")));
        }
        let reported_command = object
            .get("command")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if reported_command != command {
            return Err(self.protocol(format!(
                "the report is for '{reported_command}', not '{command}'"
            )));
        }
        let tool_version = object
            .get("tool_version")
            .and_then(Value::as_str)
            .ok_or_else(|| self.protocol("the report has no tool_version"))?
            .to_owned();

        let mut body = object.clone();
        for key in ["protocol", "tool", "tool_version", "command"] {
            body.remove(key);
        }
        let parsed = serde_json::from_value(Value::Object(body)).map_err(|error| {
            self.protocol(format!(
                "the report does not match protocol {PROTOCOL}: {error}"
            ))
        })?;
        Ok((tool_version, parsed))
    }

    fn protocol(&self, message: impl Into<String>) -> BridgeError {
        BridgeError::Protocol {
            program: self.program.clone(),
            message: message.into(),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InfoBody {
    licence: String,
    upstream: String,
}

/// The bridge's structured failure. The envelope's own identity fields are
/// not re-validated here: this path only needs the error, and a failure
/// report from a slightly different protocol version is still a refusal.
#[derive(Deserialize)]
struct ErrorEnvelope {
    error: ErrorBody,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ErrorBody {
    kind: String,
    message: String,
}

/// Reads until EOF, keeping at most `limit` bytes and draining the rest so the
/// child can never block on a full pipe.
fn read_bounded(mut reader: impl Read, limit: usize) -> (Vec<u8>, bool) {
    let mut kept = Vec::new();
    let mut truncated = false;
    let mut buffer = [0u8; 16 * 1024];
    loop {
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => {
                let room = limit.saturating_sub(kept.len());
                if room == 0 {
                    truncated = true;
                } else if read <= room {
                    kept.extend_from_slice(&buffer[..read]);
                } else {
                    kept.extend_from_slice(&buffer[..room]);
                    truncated = true;
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    (kept, truncated)
}

/// The last [`STDERR_TAIL`] characters of `bytes`, lossily decoded.
fn tail(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let length = text.chars().count();
    if length <= STDERR_TAIL {
        return text.into_owned();
    }
    text.chars().skip(length - STDERR_TAIL).collect()
}

/// Why a bridge command did not produce a report.
#[derive(Debug)]
pub enum BridgeError {
    /// No candidate executable exists.
    NotConfigured { searched: Vec<PathBuf> },
    /// An explicit or environment-selected program is not a file.
    InvalidPath { path: PathBuf, origin: &'static str },
    /// The timeout is too large to turn into a deadline.
    InvalidTimeout { seconds: f64 },
    /// The program exists but could not be started.
    Spawn {
        program: PathBuf,
        source: std::io::Error,
    },
    /// The child could not be waited for.
    Io {
        program: PathBuf,
        source: std::io::Error,
    },
    /// The child did not finish inside the limit and was killed.
    Timeout { program: PathBuf, seconds: f64 },
    /// The child ran and refused the input with a structured error.
    Refused {
        program: PathBuf,
        code: Option<i32>,
        kind: String,
        message: String,
    },
    /// The child ran and failed without a structured error.
    Failed {
        program: PathBuf,
        code: Option<i32>,
        stderr: String,
    },
    /// The child produced something that is not protocol 1.
    Protocol { program: PathBuf, message: String },
}

impl fmt::Display for BridgeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotConfigured { searched } => {
                write!(
                    formatter,
                    "no {TOOL} executable found; set ELVORA_VICTORY_BRIDGE or pass --bridge, \
                     or build it with `cargo build --release --manifest-path \
                     elvora-launcher/gpl/{TOOL}/Cargo.toml`. Searched:"
                )?;
                for path in searched {
                    write!(formatter, "\n  {}", path.display())?;
                }
                Ok(())
            }
            Self::InvalidPath { path, origin } => {
                write!(
                    formatter,
                    "the {origin} path {} is not a file",
                    path.display()
                )
            }
            Self::InvalidTimeout { seconds } => write!(
                formatter,
                "the {seconds:.1}s timeout is too large to schedule"
            ),
            Self::Spawn { program, source } => {
                write!(formatter, "cannot start {}: {source}", program.display())
            }
            Self::Io { program, source } => {
                write!(formatter, "cannot wait for {}: {source}", program.display())
            }
            Self::Timeout { program, seconds } => write!(
                formatter,
                "{} did not finish within {seconds:.1}s and was killed",
                program.display()
            ),
            Self::Refused {
                program,
                code,
                kind,
                message,
            } => write!(
                formatter,
                "{} refused the input ({kind}, exit {}): {message}",
                program.display(),
                code.map_or_else(|| "signal".to_owned(), |code| code.to_string())
            ),
            Self::Failed {
                program,
                code,
                stderr,
            } => write!(
                formatter,
                "{} failed with exit {}: {stderr}",
                program.display(),
                code.map_or_else(|| "signal".to_owned(), |code| code.to_string())
            ),
            Self::Protocol { program, message } => {
                write!(
                    formatter,
                    "{} spoke no protocol 1: {message}",
                    program.display()
                )
            }
        }
    }
}

impl std::error::Error for BridgeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Spawn { source, .. } | Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_read_limit_drains_instead_of_blocking() {
        let data = vec![7u8; 100_000];
        let (kept, truncated) = read_bounded(std::io::Cursor::new(data), 1024);
        assert_eq!(kept.len(), 1024);
        assert!(truncated);
    }

    #[test]
    fn a_report_under_the_limit_is_not_truncated() {
        let (kept, truncated) = read_bounded(std::io::Cursor::new(b"abc".to_vec()), 1024);
        assert_eq!(kept, b"abc");
        assert!(!truncated);
    }

    #[test]
    fn the_tail_keeps_the_end_of_stderr() {
        let text = "x".repeat(STDERR_TAIL + 100);
        let tail = tail(text.as_bytes());
        assert_eq!(tail.chars().count(), STDERR_TAIL);
    }

    #[test]
    fn symbol_display_prefers_the_name() {
        let named = SymbolRef {
            name: Some("ExitProcess".to_owned()),
            hint: Some(7),
            ordinal: None,
        };
        assert_eq!(named.display(), "ExitProcess");
        let ordinal = SymbolRef {
            name: None,
            hint: None,
            ordinal: Some(5),
        };
        assert_eq!(ordinal.display(), "#5");
    }

    #[test]
    fn section_bytes_sums_virtual_sizes() {
        let image = Image {
            machine: 0x8664,
            machine_name: "amd64".to_owned(),
            is_dll: false,
            characteristics: 0,
            timestamp: 0,
            subsystem: 3,
            subsystem_name: "windows-cui".to_owned(),
            dll_characteristics: 0,
            image_base: 0,
            size_of_image: 0,
            entry_rva: 0,
            stack_reserve: 0,
            stack_commit: 0,
            sections: vec![
                Section {
                    name: ".text".to_owned(),
                    rva: 0x1000,
                    virtual_size: 0x200,
                    file_offset: 0x200,
                    file_size: 0x200,
                    characteristics: 0,
                },
                Section {
                    name: ".data".to_owned(),
                    rva: 0x2000,
                    virtual_size: 0x100,
                    file_offset: 0x400,
                    file_size: 0x100,
                    characteristics: 0,
                },
            ],
            imports: Vec::new(),
            delay_imports: Vec::new(),
            exports: Vec::new(),
            tls: None,
            codeview: None,
            has_relocations: false,
            has_exception_table: false,
            has_load_config: false,
            import_count: 0,
            import_module_count: 0,
        };
        assert_eq!(image.section_bytes(), 0x300);
    }
}
