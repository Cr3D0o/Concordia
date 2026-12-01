//! What an archive holds, said the way the launcher's interface reads it: a plan, the problem a
//! container has when it cannot be unpacked, and the stop a player can ask for while it runs.

use std::sync::atomic::{AtomicBool, Ordering};

/// A container the launcher reads but does not unpack, and why.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Problem {
    /// Its blocks are compressed; ElvoraDevKit's packager never writes those.
    Compressed,
    /// A layout the launcher does not read.
    Unsupported,
}

impl Problem {
    pub fn json(self) -> &'static str {
        match self {
            Problem::Compressed => "\"compressed\"",
            Problem::Unsupported => "\"unsupported\"",
        }
    }
}

/// What an archive holds, before anything is written.
pub struct Plan {
    pub files: u64,
    pub size: i64,
    pub strip: String,
    pub looks_like_game: bool,
    pub refused: Vec<String>,
    pub title_id: Option<String>,
    pub version: Option<String>,
    pub problem: Option<Problem>,
    pub title_name: Option<String>,
    pub icon: Option<Vec<u8>>,
}

impl Plan {
    pub fn json(&self) -> String {
        let mut out = String::from("{\"files\":");
        out.push_str(&self.files.to_string());
        out.push_str(",\"size\":");
        out.push_str(&self.size.to_string());
        out.push_str(",\"strip\":");
        out.push_str(&json_string(&self.strip));
        out.push_str(",\"looksLikeGame\":");
        out.push_str(if self.looks_like_game {
            "true"
        } else {
            "false"
        });
        out.push_str(",\"refused\":[");
        for (index, name) in self.refused.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            out.push_str(&json_string(name));
        }
        out.push(']');
        out.push_str(",\"titleId\":");
        out.push_str(&optional(&self.title_id));
        out.push_str(",\"version\":");
        out.push_str(&optional(&self.version));
        out.push_str(",\"problem\":");
        out.push_str(match self.problem {
            Some(problem) => problem.json(),
            None => "null",
        });
        out.push_str(",\"titleName\":");
        out.push_str(&optional(&self.title_name));
        out.push_str(",\"icon\":");
        out.push_str(if self.icon.is_some() { "true" } else { "false" });
        out.push('}');
        out
    }
}

fn optional(value: &Option<String>) -> String {
    value
        .as_deref()
        .map(json_string)
        .unwrap_or_else(|| "null".to_string())
}

pub fn json_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for character in value.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Why an unpack did not finish: a stop, or what the file's own reader said.
pub enum UnpackError {
    Cancelled,
    Message(String),
}

/// `<name>` is damaged or not fully copied: `<reason>` — the message the panel shows.
pub fn damaged(name: &str, reason: &str) -> String {
    format!("{name} is damaged or not fully copied: {reason}")
}

/// A stop asked for from the interface: the backend reads its standard input and stops when it
/// reads `cancel`.
static CANCELLED: AtomicBool = AtomicBool::new(false);

pub fn watch_cancel() {
    std::thread::spawn(|| {
        use std::io::BufRead;
        for line in std::io::stdin().lock().lines() {
            match line {
                Ok(text) if text.trim().eq_ignore_ascii_case("cancel") => {
                    CANCELLED.store(true, Ordering::SeqCst);
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
    });
}

pub fn cancelled() -> bool {
    CANCELLED.load(Ordering::SeqCst)
}

/// Bytes written, and the whole: the same numbers a zip's unpack reports.
pub type Progress<'a> = &'a dyn Fn(i64, i64);
