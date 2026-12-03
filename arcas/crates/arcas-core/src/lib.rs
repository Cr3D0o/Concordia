//! ARCAS: independent validation of an installed Elvora toolkit.
//!
//! ARCAS — Advanced Relinker for Compatibility, Assembly and Shims — is the Rust rebuild
//! foundation. This crate does not execute or relink anything. It reads the toolkit contract the
//! launcher already uses: `relinker`, `libs/*.prx`, `vulkan/*`, `patches/`, `version.txt`
//! and `toolkit.json`. It is a rewrite foundation, not a claim that the closed x86-64
//! relinker has been replaced.
//!
//! The current installed toolkit is 0.2.42-arm-nightly.20261123.1-d035bffef36c. Its source
//! is not present in the Elvora repository, so conversion throughput cannot be measured or
//! compared here. These checks are deterministic, bounded and safe for a real toolkit folder.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::str::FromStr;

const MAX_MANIFEST_BYTES: u64 = 8 * 1024 * 1024;
const MAX_VERSION_BYTES: usize = 256;
const HASH_CHUNK: usize = 64 * 1024;
const HEX: &[u8; 16] = b"0123456789abcdef";

/// A toolkit problem, with the path or field that caused it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolkitError(String);

impl ToolkitError {
    fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }

    /// The exact diagnostic, suitable for the CLI and launcher status.
    pub fn message(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ToolkitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ToolkitError {}

/// A launcher version with the launcher's own ordering semantics.
///
/// This mirrors `Updates.Version`: numeric components, a nightly `nightly.YYYYMMDD.N`
/// suffix, and git-describe build counts. A release is newer than its nightly, and a build
/// past the tag is newer than the tag. An unreadable version is kept for display but never
/// makes a toolkit fail a minimum check, exactly as `Updates.isNewer` returns false when
/// either side is unreadable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LauncherVersion {
    text: String,
    parsed: Option<ParsedVersion>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedVersion {
    numbers: Vec<u64>,
    nightly: Option<(u32, u32)>,
    build: u64,
}

impl ParsedVersion {
    fn parse(text: &str) -> Option<Self> {
        let text = text.strip_prefix('v').unwrap_or(text);
        let head: String = text
            .chars()
            .take_while(|character| character.is_ascii_digit() || *character == '.')
            .collect();
        let fields: Vec<&str> = head.split('.').collect();
        if fields.is_empty()
            || fields
                .iter()
                .any(|field| field.is_empty() || !field.bytes().all(|byte| byte.is_ascii_digit()))
        {
            return None;
        }
        let mut numbers: Vec<u64> = fields
            .iter()
            .map(|field| field.parse::<u64>().ok())
            .collect::<Option<Vec<_>>>()?;
        if numbers.is_empty() {
            return None;
        }
        while numbers.len() < 3 {
            numbers.push(0);
        }

        let parts: Vec<&str> = text.split('-').filter(|part| !part.is_empty()).collect();
        let mut nightly = None;
        if let Some(part) = parts.iter().find(|part| part.starts_with("nightly.")) {
            let fields: Vec<&str> = part["nightly.".len()..].split('.').collect();
            if fields.is_empty() || fields.len() > 2 || fields[0].len() != 8 {
                return None;
            }
            let day = fields[0].parse::<u32>().ok()?;
            let count = if fields.len() == 2 {
                fields[1].parse::<u32>().ok()?
            } else {
                0
            };
            nightly = Some((day, count));
        }
        let build = if parts.len() >= 3 && parts.last()?.starts_with('g') {
            parts[parts.len() - 2].parse::<u64>().unwrap_or(0)
        } else {
            0
        };
        Some(Self {
            numbers,
            nightly,
            build,
        })
    }
}

impl Ord for ParsedVersion {
    fn cmp(&self, other: &Self) -> Ordering {
        if self.numbers != other.numbers {
            return self.numbers.cmp(&other.numbers);
        }
        match (&self.nightly, &other.nightly) {
            (None, Some(_)) => return Ordering::Greater,
            (Some(_), None) => return Ordering::Less,
            (Some(left), Some(right)) if left != right => return left.cmp(right),
            _ => {}
        }
        self.build.cmp(&other.build)
    }
}

impl PartialOrd for ParsedVersion {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl LauncherVersion {
    /// Parses a version strictly. Used by callers that require a readable version.
    pub fn parse(text: &str) -> Result<Self, ToolkitError> {
        let version = Self::parse_lossy(text);
        if version.parsed.is_none() {
            return Err(ToolkitError::new(format!("invalid version: {text}")));
        }
        Ok(version)
    }

    /// Parses a version for display, retaining an unreadable value as unrestricted.
    pub fn parse_lossy(text: &str) -> Self {
        Self {
            text: text.to_string(),
            parsed: ParsedVersion::parse(text),
        }
    }

    /// Whether this launcher meets `minimum`; unreadable versions are unrestricted.
    pub fn is_at_least(&self, minimum: &Self) -> bool {
        match (&self.parsed, &minimum.parsed) {
            (Some(launcher), Some(minimum)) => launcher >= minimum,
            _ => true,
        }
    }

    /// Whether this launcher is older than `minimum`; unreadable versions are not older.
    pub fn is_older_than(&self, minimum: &Self) -> bool {
        match (&self.parsed, &minimum.parsed) {
            (Some(launcher), Some(minimum)) => launcher < minimum,
            _ => false,
        }
    }
}

impl fmt::Display for LauncherVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl FromStr for LauncherVersion {
    type Err = ToolkitError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::parse(text)
    }
}

/// What an inspection should check.
#[derive(Debug, Clone, Default)]
pub struct InspectOptions {
    /// Hash every manifest file. Without it, only existence and layout are checked.
    pub full: bool,
    /// Compare the toolkit's minimum launcher with this launcher.
    pub launcher: Option<LauncherVersion>,
}

/// The verified facts about one toolkit folder.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub root: String,
    pub version: String,
    pub engine_commit: Option<String>,
    pub format: i64,
    pub manifest_files: usize,
    pub hashed_files: usize,
    pub minimum_launcher: Option<String>,
    pub launcher: Option<String>,
}

/// The part of `toolkit.json` the launcher relies on.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    format: i64,
    version: String,
    engine_commit: Option<String>,
    #[allow(dead_code)]
    upstream_base: Option<String>,
    #[allow(dead_code)]
    build_date: Option<String>,
    minimum_launcher: Option<String>,
    files: BTreeMap<String, String>,
}

/// Validates a toolkit folder and returns its facts.
///
/// The root is canonicalised first, and every manifest target is canonicalised and forced
/// to remain inside that root. With `full`, each exact manifest hash is recomputed.
pub fn inspect(root: impl AsRef<Path>, options: InspectOptions) -> Result<Report, ToolkitError> {
    let root = fs::canonicalize(root.as_ref()).map_err(|error| {
        ToolkitError::new(format!(
            "the toolkit folder {} cannot be resolved: {error}",
            root.as_ref().display()
        ))
    })?;
    if !root.is_dir() {
        return Err(ToolkitError::new(format!(
            "the toolkit root {} is not a folder",
            root.display()
        )));
    }

    let version = read_text(&root, "version.txt", MAX_VERSION_BYTES)?;
    if version.is_empty() {
        return Err(ToolkitError::new(format!(
            "{} has an empty version.txt",
            root.display()
        )));
    }

    let manifest_path = joined(&root, "toolkit.json")?;
    let bytes = read_bounded(&manifest_path, MAX_MANIFEST_BYTES as usize)?;
    let manifest: Manifest = serde_json::from_slice(&bytes).map_err(|error| {
        ToolkitError::new(format!(
            "{} is not a supported toolkit manifest: {error}",
            manifest_path.display()
        ))
    })?;

    if !(0..=1).contains(&manifest.format) {
        return Err(ToolkitError::new(format!(
            "{} has unsupported format {} (this reader supports 0 and 1)",
            manifest_path.display(),
            manifest.format
        )));
    }
    if manifest.version != version {
        return Err(ToolkitError::new(format!(
            "{} says version {}, but version.txt says {}",
            manifest_path.display(),
            manifest.version,
            version
        )));
    }

    let minimum_launcher = manifest
        .minimum_launcher
        .as_deref()
        .map(LauncherVersion::parse_lossy);
    if let (Some(minimum), Some(launcher)) = (minimum_launcher.as_ref(), options.launcher.as_ref())
    {
        if launcher.is_older_than(minimum) {
            return Err(ToolkitError::new(format!(
                "the toolkit needs launcher {minimum} or newer, but this launcher is {launcher}"
            )));
        }
    }
    check_layout(&root)?;
    for (name, expected) in &manifest.files {
        safe_relative(name)?;
        if !hex_exact(expected, 64) {
            return Err(ToolkitError::new(format!(
                "{name} has an invalid SHA-256 in toolkit.json"
            )));
        }
    }
    let hashed = verify_tree(&root, &manifest.files, options.full)?;

    Ok(Report {
        root: root.display().to_string(),
        version,
        engine_commit: manifest.engine_commit,
        format: manifest.format,
        manifest_files: manifest.files.len(),
        hashed_files: hashed,
        minimum_launcher: manifest.minimum_launcher,
        launcher: options
            .launcher
            .as_ref()
            .map(|launcher| launcher.to_string()),
    })
}

/// Checks the whole folder, not only the names in the manifest: the launcher's verifier
/// rejects an unlisted file or a link, so the Rust implementation must too. `toolkit.json` is
/// the one file that describes the others and is not listed in itself.
fn verify_tree(
    root: &Path,
    files: &BTreeMap<String, String>,
    full: bool,
) -> Result<usize, ToolkitError> {
    let mut folders = vec![root.to_path_buf()];
    let mut seen = BTreeSet::new();
    let mut hashed = 0usize;
    while let Some(folder) = folders.pop() {
        let entries = fs::read_dir(&folder).map_err(|error| {
            ToolkitError::new(format!("{} cannot be listed: {error}", folder.display()))
        })?;
        for entry in entries {
            let entry = entry.map_err(|error| {
                ToolkitError::new(format!("{} cannot be listed: {error}", folder.display()))
            })?;
            let path = entry.path();
            let metadata = fs::symlink_metadata(&path).map_err(|error| {
                ToolkitError::new(format!("{} cannot be read: {error}", path.display()))
            })?;
            let kind = metadata.file_type();
            if kind.is_symlink() {
                return Err(ToolkitError::new(format!(
                    "{} is a link; the toolkit must contain plain files only",
                    path.display()
                )));
            }
            if kind.is_dir() {
                folders.push(path);
                continue;
            }
            if !kind.is_file() {
                return Err(ToolkitError::new(format!(
                    "{} is not a plain file",
                    path.display()
                )));
            }
            let name = manifest_name(root, &path)?;
            if name == "toolkit.json" {
                continue;
            }
            let expected = files.get(&name).ok_or_else(|| {
                ToolkitError::new(format!("{name} is not in the toolkit's manifest"))
            })?;
            if full {
                let actual = sha256_file(&path)?;
                if !actual.eq_ignore_ascii_case(expected) {
                    return Err(ToolkitError::new(format!(
                        "{name} does not match its manifest SHA-256 (expected {expected}, got {actual})"
                    )));
                }
                hashed += 1;
            }
            seen.insert(name);
        }
    }
    if let Some(missing) = files.keys().find(|name| !seen.contains(*name)) {
        return Err(ToolkitError::new(format!(
            "toolkit.json lists {missing}, but it is missing from the toolkit"
        )));
    }
    Ok(hashed)
}

fn manifest_name(root: &Path, path: &Path) -> Result<String, ToolkitError> {
    let relative = path.strip_prefix(root).map_err(|_| {
        ToolkitError::new(format!("{} is outside the toolkit root", path.display()))
    })?;
    let mut parts = Vec::new();
    for component in relative.components() {
        let Component::Normal(part) = component else {
            return Err(ToolkitError::new(format!(
                "{} is not a plain toolkit path",
                path.display()
            )));
        };
        let part = part
            .to_str()
            .ok_or_else(|| ToolkitError::new(format!("{} is not UTF-8", path.display())))?;
        parts.push(part);
    }
    Ok(parts.join("/"))
}

fn check_layout(root: &Path) -> Result<(), ToolkitError> {
    let relinker = joined(root, "relinker")?;
    if !relinker.is_file() {
        return Err(ToolkitError::new(format!(
            "{} is not a relinker executable",
            relinker.display()
        )));
    }
    if !is_executable(&relinker)? {
        return Err(ToolkitError::new(format!(
            "{} is not executable",
            relinker.display()
        )));
    }

    let libs = joined(root, "libs")?;
    if !libs.is_dir() {
        return Err(ToolkitError::new(format!(
            "{} is not the toolkit's libs folder",
            libs.display()
        )));
    }
    let mut has_prx = false;
    let entries = fs::read_dir(&libs).map_err(|error| {
        ToolkitError::new(format!("{} cannot be listed: {error}", libs.display()))
    })?;
    for entry in entries {
        let entry = entry.map_err(|error| {
            ToolkitError::new(format!("{} cannot be listed: {error}", libs.display()))
        })?;
        let path = entry.path();
        if path.extension().and_then(|extension| extension.to_str()) == Some("prx")
            && path.is_file()
        {
            has_prx = true;
        }
    }
    if !has_prx {
        return Err(ToolkitError::new(format!(
            "{} contains no .prx module",
            libs.display()
        )));
    }

    for name in [
        "vulkan/libvulkan.1.dylib",
        "vulkan/libMoltenVK.dylib",
        "vulkan/MoltenVK_icd.json",
    ] {
        let path = joined(root, name)?;
        if !path.is_file() {
            return Err(ToolkitError::new(format!(
                "the toolkit is missing {name} ({})",
                path.display()
            )));
        }
    }

    let patches = joined(root, "patches")?;
    if !patches.is_dir() {
        return Err(ToolkitError::new(format!(
            "{} is not the toolkit's patches folder",
            patches.display()
        )));
    }
    Ok(())
}

fn read_text(root: &Path, name: &str, limit: usize) -> Result<String, ToolkitError> {
    let path = joined(root, name)?;
    let bytes = read_bounded(&path, limit)?;
    String::from_utf8(bytes)
        .map(|text| text.trim().to_string())
        .map_err(|_| ToolkitError::new(format!("{} is not UTF-8", path.display())))
}

/// Opens a regular file without following a final symlink, then reads at most `limit` bytes.
/// The check and the open are on the same descriptor, so a later path replacement cannot turn
/// a verified regular file into a FIFO or a link between those two operations.
fn read_bounded(path: &Path, limit: usize) -> Result<Vec<u8>, ToolkitError> {
    let file = open_regular(path)?;
    let metadata = file.metadata().map_err(|error| {
        ToolkitError::new(format!("{} cannot be read: {error}", path.display()))
    })?;
    if metadata.len() > limit as u64 {
        return Err(ToolkitError::new(format!(
            "{} is larger than {limit} bytes",
            path.display()
        )));
    }
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| {
            ToolkitError::new(format!("{} cannot be read: {error}", path.display()))
        })?;
    if bytes.len() > limit {
        return Err(ToolkitError::new(format!(
            "{} is larger than {limit} bytes",
            path.display()
        )));
    }
    Ok(bytes)
}

fn open_regular(path: &Path) -> Result<File, ToolkitError> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // O_NONBLOCK makes a FIFO fail or open without waiting; the descriptor is then
        // rejected by the regular-file check below. O_NOFOLLOW refuses a final symlink.
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(path).map_err(|error| {
        ToolkitError::new(format!("{} cannot be opened: {error}", path.display()))
    })?;
    let metadata = file.metadata().map_err(|error| {
        ToolkitError::new(format!("{} cannot be read: {error}", path.display()))
    })?;
    if !metadata.is_file() {
        return Err(ToolkitError::new(format!(
            "{} is not a plain file",
            path.display()
        )));
    }
    Ok(file)
}

fn safe_relative(name: &str) -> Result<&Path, ToolkitError> {
    let relative = Path::new(name);
    if name.is_empty()
        || name.contains('\\')
        || relative.is_absolute()
        || name
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return Err(ToolkitError::new(format!(
            "{name:?} is not a safe toolkit-relative path"
        )));
    }
    for component in relative.components() {
        if !matches!(component, Component::Normal(_)) {
            return Err(ToolkitError::new(format!(
                "{name:?} is not a safe toolkit-relative path"
            )));
        }
    }
    Ok(relative)
}

fn joined(root: &Path, name: &str) -> Result<PathBuf, ToolkitError> {
    let relative = safe_relative(name)?;
    let candidate = root.join(relative);
    let canonical = fs::canonicalize(&candidate).map_err(|error| {
        ToolkitError::new(format!(
            "{} cannot be resolved: {error}",
            candidate.display()
        ))
    })?;
    if !canonical.starts_with(root) {
        return Err(ToolkitError::new(format!(
            "{} resolves outside the toolkit root",
            candidate.display()
        )));
    }
    Ok(canonical)
}

fn is_executable(path: &Path) -> Result<bool, ToolkitError> {
    #[cfg(unix)]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        let path = CString::new(path.as_os_str().as_bytes())
            .map_err(|_| ToolkitError::new("the relinker path contains a NUL byte"))?;
        // SAFETY: `access` only reads the supplied NUL-terminated path; the CString owns it
        // for the duration of the call and its contents contain no interior NUL.
        Ok(unsafe { libc::access(path.as_ptr(), libc::X_OK) == 0 })
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(true)
    }
}

fn sha256_file(path: &Path) -> Result<String, ToolkitError> {
    let mut file = open_regular(path).map_err(|error| {
        ToolkitError::new(format!("{} cannot be hashed: {error}", path.display()))
    })?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; HASH_CHUNK];
    loop {
        let read = file.read(&mut buffer).map_err(|error| {
            ToolkitError::new(format!("{} cannot be hashed: {error}", path.display()))
        })?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex(&hasher.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push(HEX[(byte >> 4) as usize] as char);
        text.push(HEX[(byte & 0x0f) as usize] as char);
    }
    text
}

fn hex_exact(text: &str, length: usize) -> bool {
    text.len() == length && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}
