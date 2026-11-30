use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// A command the launcher sends on the helper's stdin, one JSON object per line.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    Relink { job: RelinkJob },
    Pause,
    Resume,
    Cancel,
    Background { on: bool },
}

/// One relink: the source tree the launcher unwrapped, where the relinker writes, and what to
/// pass it. The launcher owns the cache and the bundle; the helper owns the relinker run.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct RelinkJob {
    pub id: String,
    pub source: PathBuf,
    pub output: PathBuf,
    pub relinker: PathBuf,
    /// The `--module-dir` values, in order; "." is always the source itself.
    #[serde(default)]
    pub module_dirs: Vec<String>,
    /// The modules in the source the relinker may convert, relative to it.
    #[serde(default)]
    pub modules: Vec<String>,
    #[serde(default)]
    pub flags: Vec<String>,
    #[serde(default)]
    pub custom: Vec<String>,
    #[serde(default)]
    pub background: bool,
}

/// A module the relinker could not convert; the game is unlocked without it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LeftOut {
    pub path: String,
    pub reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// An event the helper writes on stdout, one JSON object per line.
#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    Started {
        id: String,
    },
    Progress {
        id: String,
        fraction: f64,
    },
    Log {
        id: String,
        line: String,
    },
    Done {
        id: String,
        output: String,
        left_out: Vec<LeftOut>,
        flags: Vec<String>,
        custom: Vec<String>,
    },
    Error {
        id: String,
        message: String,
        code: Option<i32>,
        cancelled: bool,
    },
}
