//! The typed control protocol between Elvora and its native engine.
//!
//! This is deliberately transport-neutral: the first CLI uses NDJSON over a pipe, while a later
//! `posix_spawn` integration can exchange the same messages over an inherited socket. Paths are
//! hints for diagnostics; a production launch passes file descriptors and validates hashes.

use serde::{Deserialize, Serialize};
use std::fmt;

pub const PROTOCOL_VERSION: u32 = 1;
pub const MAX_LINE_BYTES: usize = 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtocolRange {
    pub min: u32,
    pub max: u32,
}

impl ProtocolRange {
    pub const fn current() -> Self {
        Self {
            min: PROTOCOL_VERSION,
            max: PROTOCOL_VERSION,
        }
    }

    pub fn supports(&self, version: u32) -> bool {
        version >= self.min && version <= self.max
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineInfo {
    pub name: String,
    pub version: String,
    pub build_id: String,
    pub arch: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    pub protocol: ProtocolRange,
    pub engine: EngineInfo,
    pub capabilities: Vec<String>,
    pub state: String,
}

impl Hello {
    pub fn new(engine: EngineInfo) -> Self {
        Self {
            protocol: ProtocolRange::current(),
            engine,
            capabilities: vec![
                "engine.headless".to_owned(),
                "engine.software-gpu".to_owned(),
                "fs.game-root".to_owned(),
                "audio.mixer".to_owned(),
                "input.pad-state".to_owned(),
            ],
            state: "awaiting_initialize".to_owned(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Initialize {
    pub protocol_version: u32,
    pub session_id: String,
    pub nonce: String,
    pub game_root: String,
    pub image: String,
    /// Required SHA-256 of the image the launcher intends to run.
    pub image_sha256: String,
    pub width: u32,
    pub height: u32,
    pub max_frames: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ready {
    pub protocol_version: u32,
    pub session_id: String,
    pub engine: EngineInfo,
    pub capabilities: Vec<String>,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub job_id: String,
    pub sequence: u64,
    pub phase: String,
    pub completed: u64,
    pub total: u64,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finished {
    pub job_id: String,
    pub outcome: String,
    pub frames: u64,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fault {
    pub code: String,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogLine {
    pub level: String,
    pub target: String,
    pub message: String,
}

#[derive(Debug)]
pub enum ProtocolError {
    InvalidVersion(u32),
    InvalidState(String),
    TooLarge(usize),
    Json(String),
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidVersion(version) => {
                write!(f, "protocol version {version} is not supported")
            }
            Self::InvalidState(message) => f.write_str(message),
            Self::TooLarge(size) => write!(f, "protocol line is {size} bytes, over the limit"),
            Self::Json(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for ProtocolError {}

/// Encodes one message as a single NDJSON line, enforcing the line limit before sending.
pub fn encode_line<T: Serialize>(message: &T) -> Result<String, ProtocolError> {
    let mut line =
        serde_json::to_string(message).map_err(|error| ProtocolError::Json(error.to_string()))?;
    line.push('\n');
    if line.len() > MAX_LINE_BYTES {
        return Err(ProtocolError::TooLarge(line.len()));
    }
    Ok(line)
}

/// Decodes one NDJSON line. Blank lines are accepted for stream friendliness.
pub fn decode_line<T: for<'de> Deserialize<'de>>(line: &str) -> Result<T, ProtocolError> {
    let line = line.trim_end_matches(['\r', '\n']);
    if line.is_empty() {
        return Err(ProtocolError::Json("empty protocol line".to_owned()));
    }
    if line.len() > MAX_LINE_BYTES {
        return Err(ProtocolError::TooLarge(line.len()));
    }
    serde_json::from_str(line).map_err(|error| ProtocolError::Json(error.to_string()))
}

/// Mirrors the protocol rule: a missing/unsupported version is an error, never an implicit
/// downgrade.
pub fn require_version(version: u32) -> Result<(), ProtocolError> {
    ProtocolRange::current()
        .supports(version)
        .then_some(())
        .ok_or(ProtocolError::InvalidVersion(version))
}

/// The server side of the handshake. The liveness of a session is explicit, so a second
/// initialization cannot silently replace a running job.
#[derive(Default)]
pub struct Session {
    initialized: bool,
    session_id: Option<String>,
}

impl Session {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_initialized(&self) -> bool {
        self.initialized
    }

    pub fn session_id(&self) -> Option<&str> {
        self.session_id.as_deref()
    }

    pub fn initialize(
        &mut self,
        request: &Initialize,
        engine: EngineInfo,
        capabilities: Vec<String>,
    ) -> Result<Ready, ProtocolError> {
        if self.initialized {
            return Err(ProtocolError::InvalidState(
                "session is already initialized".to_owned(),
            ));
        }
        require_version(request.protocol_version)?;
        if request.session_id.is_empty() || request.nonce.is_empty() {
            return Err(ProtocolError::InvalidState(
                "session id and nonce must not be empty".to_owned(),
            ));
        }
        if request.width == 0 || request.height == 0 {
            return Err(ProtocolError::InvalidState(
                "the frame size must not be empty".to_owned(),
            ));
        }
        if request.image_sha256.len() != 64
            || !request
                .image_sha256
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit())
        {
            return Err(ProtocolError::InvalidState(
                "image_sha256 must be 64 hexadecimal characters".to_owned(),
            ));
        }
        self.initialized = true;
        self.session_id = Some(request.session_id.clone());
        Ok(Ready {
            protocol_version: PROTOCOL_VERSION,
            session_id: request.session_id.clone(),
            engine,
            capabilities,
            width: request.width,
            height: request.height,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine() -> EngineInfo {
        EngineInfo {
            name: "elvora-engine".to_owned(),
            version: "0.2.0".to_owned(),
            build_id: "test".to_owned(),
            arch: "arm64".to_owned(),
        }
    }

    #[test]
    fn hello_round_trips_over_ndjson() {
        let hello = Hello::new(engine());
        let line = encode_line(&hello).expect("encode");
        assert!(line.ends_with('\n'));
        let decoded: Hello = decode_line(&line).expect("decode");
        assert_eq!(decoded, hello);
    }

    #[test]
    fn initialization_round_trips_and_version_gates() {
        let init = Initialize {
            protocol_version: PROTOCOL_VERSION,
            session_id: "session".to_owned(),
            nonce: "nonce".to_owned(),
            game_root: "/games/example".to_owned(),
            image: "eboot.bin".to_owned(),
            image_sha256: "a".repeat(64),
            width: 1280,
            height: 720,
            max_frames: 2,
        };
        let line = encode_line(&init).expect("encode");
        let decoded: Initialize = decode_line(&line).expect("decode");
        assert_eq!(decoded, init);
        assert!(require_version(PROTOCOL_VERSION).is_ok());
        assert!(matches!(
            require_version(PROTOCOL_VERSION + 1),
            Err(ProtocolError::InvalidVersion(_))
        ));
    }

    #[test]
    fn a_session_initializes_once_and_returns_ready() {
        let mut session = Session::new();
        let init = Initialize {
            protocol_version: PROTOCOL_VERSION,
            session_id: "session".to_owned(),
            nonce: "nonce".to_owned(),
            game_root: "/games/example".to_owned(),
            image: "eboot.bin".to_owned(),
            image_sha256: "b".repeat(64),
            width: 1280,
            height: 720,
            max_frames: 1,
        };
        let ready = session
            .initialize(&init, engine(), vec!["engine.headless".to_owned()])
            .expect("initialize");
        assert_eq!(ready.session_id, "session");
        assert_eq!(ready.width, 1280);
        assert!(session.is_initialized());
        assert!(matches!(
            session.initialize(&init, engine(), Vec::new()),
            Err(ProtocolError::InvalidState(_))
        ));
    }

    #[test]
    fn rejects_oversized_and_empty_lines() {
        assert!(matches!(
            decode_line::<Hello>(""),
            Err(ProtocolError::Json(_))
        ));
        let huge = "x".repeat(MAX_LINE_BYTES + 1);
        assert!(matches!(
            decode_line::<Hello>(&huge),
            Err(ProtocolError::TooLarge(_))
        ));
    }
}
