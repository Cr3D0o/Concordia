use super::msg::{t, tp, Result};
use serde_json::{json, Value};

pub const MEMORY_LIMIT: u64 = 256 * 1024 * 1024;
const MAX_SAFE: u64 = (1 << 53) - 1;

fn safe(value: u64) -> Result<u64> {
    if value > MAX_SAFE {
        Err(t("unsupportedFileSize"))
    } else {
        Ok(value)
    }
}

pub fn memory_estimate(archive: u64, selected: u64, libraries: u64, entries: u64) -> Result<u64> {
    for value in [archive, selected, libraries, entries] {
        safe(value)?;
    }
    let archive_part = (archive as f64 * 1.02).ceil() as u64;
    safe(archive_part + selected * 4 + libraries + entries * 1024 + 8 * 1024 * 1024)
}

pub fn batch_memory_estimate(summaries: &[Value], target: &str, libraries: u64) -> Result<u64> {
    if target != "linux" && target != "windows" {
        return Err(tp("unsupportedTarget", json!({ "target": target })));
    }
    let field = |summary: &Value, key: &str| summary[key].as_u64().unwrap_or(0);
    let mut total = 0;
    for summary in summaries {
        let selected = field(summary, if target == "windows" { "windowsSelectedBytes" } else { "selectedBytes" });
        total = safe(total + memory_estimate(field(summary, "totalBytes"), selected, libraries, field(summary, "files"))?)?;
    }
    Ok(total)
}

pub fn batch_output_directory(name: &str, index: usize) -> String {
    let stem = if name.to_lowercase().ends_with(".zip") { &name[..name.len() - 4] } else { name };
    let mut cleaned = String::new();
    let mut in_run = false;
    for c in stem.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
            cleaned.push(c);
            in_run = false;
        } else if !in_run {
            cleaned.push('-');
            in_run = true;
        }
    }
    let trimmed: String = cleaned.trim_start_matches(['.', '-']).chars().take(80).collect();
    let stem = trimmed.trim_end_matches(['.', ' ', '-']);
    format!("{:02}-{}", index + 1, if stem.is_empty() { "app" } else { stem })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_directory_names() {
        assert_eq!(batch_output_directory("My Game!.ZIP", 0), "01-My-Game");
        assert_eq!(batch_output_directory("...", 9), "10-app");
        assert_eq!(batch_output_directory("--a b--.zip", 2), "03-a-b");
    }

    #[test]
    fn estimate_matches_formula() {
        assert_eq!(memory_estimate(100, 10, 5, 2).unwrap(), 102 + 40 + 5 + 2048 + 8 * 1024 * 1024);
        let summaries = [json!({ "totalBytes": 100, "selectedBytes": 10, "windowsSelectedBytes": 20, "files": 2 })];
        assert_eq!(batch_memory_estimate(&summaries, "windows", 5).unwrap(), 102 + 80 + 5 + 2048 + 8 * 1024 * 1024);
        assert!(batch_memory_estimate(&summaries, "mac", 5).is_err());
    }
}
