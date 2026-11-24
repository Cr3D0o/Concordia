use super::msg::{t, tp, Result};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub const SITE: &str = "https://boykopovar.github.io/AnyPS5/";
const LATEST: &str = "https://api.github.com/repos/boykopovar/AnyPS5/releases/latest";
const MAX_LIBRARY: u64 = 512 * 1024 * 1024;

pub struct Libraries {
    pub path: PathBuf,
    pub tag: String,
    pub expanded_bytes: u64,
}

pub fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(15)))
        .user_agent("anyps5-desktop")
        .build()
        .into()
}

fn unreachable_error(_: ureq::Error) -> super::msg::Msg {
    t("cannotReachReleaseFiles")
}

pub fn fetch_release() -> std::result::Result<(u16, Vec<u8>), String> {
    let mut response = agent().get(&format!("{SITE}release.json")).call().map_err(|e| e.to_string())?;
    let status = response.status().as_u16();
    let body = response.body_mut().with_config().limit(1 << 20).read_to_vec().map_err(|e| e.to_string())?;
    Ok((status, body))
}

fn valid_tag(tag: &str) -> bool {
    let mut chars = tag.chars();
    chars.next() == Some('v')
        && chars.next().is_some_and(|c| c.is_ascii_alphanumeric())
        && tag[2..].chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        && !tag.ends_with('.')
}

fn cache_dir() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join("Library/Caches/AnyPS5/libraries")
}

fn sha256_file(path: &PathBuf) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let read = file.read(&mut buffer).ok()?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Some(hex(&hasher.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn download(target: &str, report: &mut dyn FnMut(Value), cancel: &AtomicBool) -> Result<Libraries> {
    if target != "linux" && target != "windows" {
        return Err(t("invalidLibraryTarget"));
    }
    let phase = json!({ "$t": "phaseDownloadingLibraries" });
    report(json!({ "phase": phase }));
    let (status, body) = fetch_release().map_err(|_| t("cannotReachReleaseFiles"))?;
    if !(200..300).contains(&status) {
        return Err(tp("cannotLoadManifest", json!({ "status": status })));
    }
    let release: Value = serde_json::from_slice(&body).map_err(|_| t("invalidReleaseManifest"))?;
    let tag = release["tag"].as_str().unwrap_or_default().to_string();
    let asset = &release["platforms"][target];
    let sha = asset["sha256"].as_str().unwrap_or_default().to_string();
    let path = asset["path"].as_str().unwrap_or_default();
    let size = asset["size"].as_u64().unwrap_or(0);
    let expanded = asset["expandedBytes"].as_u64();
    let sha_ok = sha.len() == 64 && sha.chars().all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c));
    if !valid_tag(&tag) || !sha_ok || path != format!("libraries/{target}-{sha}.zip") || size == 0 || size > MAX_LIBRARY
        || expanded.is_none_or(|e| e > MAX_LIBRARY)
    {
        return Err(t("invalidReleaseManifest"));
    }
    let expanded_bytes = expanded.unwrap_or(0);

    let mut latest = agent().get(LATEST).header("Accept", "application/vnd.github+json").call().map_err(unreachable_error)?;
    let latest_status = latest.status().as_u16();
    if !(200..300).contains(&latest_status) {
        let remaining = latest.headers().get("x-ratelimit-remaining").and_then(|v| v.to_str().ok()) == Some("0");
        if !(latest_status == 429 || (latest_status == 403 && remaining)) {
            return Err(tp("cannotVerifyRelease", json!({ "status": latest_status })));
        }
        report(json!({ "phase": phase, "message": { "$t": "rateLimited" } }));
    } else {
        let info: Value = latest.body_mut().read_json().map_err(unreachable_error)?;
        if info["tag_name"].as_str() != Some(tag.as_str()) {
            return Err(t("releasePublishing"));
        }
    }

    let cached = cache_dir().join(format!("{target}-{sha}.zip"));
    if sha256_file(&cached).as_deref() == Some(sha.as_str()) {
        report(json!({ "phase": phase, "completed": size, "total": size }));
        return Ok(Libraries { path: cached, tag, expanded_bytes });
    }
    fs::create_dir_all(cache_dir())?;
    let partial = cached.with_extension("partial");
    let mut response = agent().get(&format!("{SITE}{path}")).call().map_err(unreachable_error)?;
    let download_status = response.status().as_u16();
    if !(200..300).contains(&download_status) {
        return Err(tp("cannotDownloadLibraries", json!({ "status": download_status })));
    }
    let mut reader = response.body_mut().with_config().limit(MAX_LIBRARY + 1).reader();
    let mut out = File::create(&partial)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 16];
    let mut received = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = fs::remove_file(&partial);
            return Err(t("cancelled"));
        }
        let read = reader.read(&mut buffer).map_err(|_| t("cannotReachReleaseFiles"))?;
        if read == 0 {
            break;
        }
        received += read as u64;
        if received > size {
            let _ = fs::remove_file(&partial);
            return Err(t("incompleteDownload"));
        }
        hasher.update(&buffer[..read]);
        out.write_all(&buffer[..read])?;
        report(json!({ "phase": phase, "completed": received, "total": size }));
    }
    drop(out);
    if received != size {
        let _ = fs::remove_file(&partial);
        return Err(t("incompleteDownload"));
    }
    if hex(&hasher.finalize()) != sha {
        let _ = fs::remove_file(&partial);
        return Err(t("checksumMismatch"));
    }
    fs::rename(&partial, &cached)?;
    Ok(Libraries { path: cached, tag, expanded_bytes })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags() {
        assert!(valid_tag("v1.2.3"));
        assert!(valid_tag("v2026.11.24-1"));
        assert!(!valid_tag("1.2"));
        assert!(!valid_tag("v."));
        assert!(!valid_tag("v1."));
        assert!(!valid_tag("v1 2"));
    }

    #[test]
    fn hex_encoding() {
        assert_eq!(hex(&[0, 255, 16]), "00ff10");
    }
}
