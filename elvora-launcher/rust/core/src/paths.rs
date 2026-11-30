//! The names an archive may write: the same rules a zip's unpack has always applied, so a dump
//! whose names would land outside its folder is refused before anything is written.

/// Letters Windows does not allow in a name (`:` would write an alternate data stream there).
fn unmakeable(part: &str) -> bool {
    part.chars()
        .any(|character| "<>:\"|?*".contains(character) || (character as u32) < 0x20)
}

/// The parts of an entry's name below `strip`, or nil when the name would leave the folder it
/// unpacks into: an absolute path, a drive, a `..`, or a name another system cannot make.
pub fn safe_parts(name: &str, strip: &str) -> Option<Vec<String>> {
    let relative = name.replace('\\', "/");
    if relative.starts_with('/') {
        return None;
    }
    let characters: Vec<char> = relative.chars().collect();
    if characters.len() >= 2 && characters[1] == ':' && characters[0].is_ascii_alphabetic() {
        return None;
    }
    let mut relative = relative.as_str();
    if !strip.is_empty() {
        if !relative.starts_with(strip) {
            return None;
        }
        relative = &relative[strip.len()..];
    }
    let parts: Vec<String> = relative
        .split('/')
        .filter(|part| !part.is_empty())
        .map(String::from)
        .filter(|part| part != ".")
        .collect();
    if parts
        .iter()
        .any(|part| part == ".." || unmakeable(part) || part.trim() != part.as_str())
    {
        return None;
    }
    Some(parts)
}

/// The one top folder every entry is in ("PPSA01234/"), or empty.
pub fn common_folder(names: &[String]) -> String {
    let mut first: Option<String> = None;
    let mut any = false;
    for raw in names {
        let name = raw.replace('\\', "/");
        let slash = match name.find('/') {
            Some(index) if index != 0 => index,
            _ => {
                if name.is_empty() {
                    continue;
                }
                return String::new();
            }
        };
        let top: String = name[..=slash].to_string();
        if first.is_none() {
            first = Some(top.clone());
        }
        if first.as_deref() != Some(top.as_str()) {
            return String::new();
        }
        if name.chars().count() > top.chars().count() {
            any = true;
        }
    }
    match first {
        Some(top) if any && safe_parts(&top, "").is_some() => top,
        _ => String::new(),
    }
}

const RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// The name when it is safe as one path component on every system, else nil.
pub fn safe_name(raw: &[u8]) -> Option<String> {
    if !raw.iter().all(|byte| (0x20..=0x7E).contains(byte)) {
        return None;
    }
    let name = String::from_utf8(raw.to_vec()).ok()?;
    if name.contains('/') || name.contains('\\') || name.ends_with('.') || name.ends_with(' ') {
        return None;
    }
    if safe_parts(&name, "")?.len() != 1 {
        return None;
    }
    let stem = name.split('.').next().unwrap_or(&name);
    let upper = stem.to_ascii_uppercase();
    if RESERVED.contains(&upper.as_str()) {
        None
    } else {
        Some(name)
    }
}

/// PNG signature, and an IHDR no larger than `max_side` a side: a decompression bomb is not shown.
pub fn is_reasonable_png(bytes: &[u8], max_side: u32) -> bool {
    const SIGNATURE: [u8; 8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
    if bytes.len() < 24 || bytes[0..8] != SIGNATURE || &bytes[12..16] != b"IHDR" {
        return false;
    }
    let big = |at: usize| {
        u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
    };
    big(16) <= max_side && big(20) <= max_side
}
