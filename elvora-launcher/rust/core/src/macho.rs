//! Per-title byte patches for an executable relinked with `relinker --macos`: the same edits the
//! toolkit's `patches/<title id>.json` files describe, applied to the relinked Mach-O, and the
//! output resolution written into it.

use std::fs;
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;

use serde_json::Value;

const MH_MAGIC_64: u64 = 0xFEED_FACF;
const LC_SEGMENT_64: u64 = 0x19;

struct Segment {
    vmaddr: u64,
    fileoff: u64,
    filesize: u64,
}

fn u32le(data: &[u8], at: usize) -> u64 {
    u64::from(u32::from_le_bytes([
        data[at],
        data[at + 1],
        data[at + 2],
        data[at + 3],
    ]))
}

fn u64le(data: &[u8], at: usize) -> u64 {
    u64::from_le_bytes([
        data[at],
        data[at + 1],
        data[at + 2],
        data[at + 3],
        data[at + 4],
        data[at + 5],
        data[at + 6],
        data[at + 7],
    ])
}

fn load(path: &Path) -> Result<Value, String> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("the patches");
    let data = fs::read(path).map_err(|error| format!("{name} cannot be read: {error}"))?;
    serde_json::from_slice::<Value>(&data)
        .map_err(|error| format!("{name} cannot be read: {error}"))
}

fn segments(data: &[u8]) -> Result<Vec<Segment>, String> {
    if data.len() < 32 || u32le(data, 0) != MH_MAGIC_64 {
        return Err("not a 64-bit Mach-O executable".into());
    }
    let count = u32le(data, 16) as usize;
    let mut cursor = 32usize;
    let mut result = Vec::new();
    for _ in 0..count {
        if cursor + 8 > data.len() {
            break;
        }
        let command = u32le(data, cursor);
        let size = u32le(data, cursor + 4) as usize;
        if command == LC_SEGMENT_64 && cursor + 56 <= data.len() {
            let vmaddr = u64le(data, cursor + 24);
            let fileoff = u64le(data, cursor + 40);
            let filesize = u64le(data, cursor + 48);
            if filesize != 0 {
                result.push(Segment {
                    vmaddr,
                    fileoff,
                    filesize,
                });
            }
        }
        if size == 0 {
            break;
        }
        cursor += size;
    }
    Ok(result)
}

fn file_offset(list: &[Segment], address: u64, length: usize) -> Result<usize, String> {
    for segment in list {
        if segment.vmaddr <= address && address + length as u64 <= segment.vmaddr + segment.filesize
        {
            return Ok((segment.fileoff + address - segment.vmaddr) as usize);
        }
    }
    Err(format!("0x{:x} is not in a file-backed segment", address))
}

fn bytes(hex: &str) -> Vec<u8> {
    let digits: Vec<char> = hex.chars().collect();
    let mut result = Vec::new();
    let mut index = 0;
    while index + 1 < digits.len() {
        let pair: String = [digits[index], digits[index + 1]].iter().collect();
        if let Ok(byte) = u8::from_str_radix(&pair, 16) {
            result.push(byte);
        }
        index += 2;
    }
    result
}

fn address(text: &str) -> u64 {
    let trimmed = text.strip_prefix("0x").unwrap_or(text);
    u64::from_str_radix(trimmed, 16).unwrap_or(0)
}

fn hex(data: &[u8]) -> String {
    data.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn text(value: Option<&Value>) -> String {
    value
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// Applies the patches to the executable; returns (name, state) pairs as the Python tool does.
pub fn apply(patches_path: &Path, eboot: &Path) -> Result<Vec<(String, String)>, String> {
    let json = load(patches_path)?;
    let patches = match json.get("patches").and_then(Value::as_array) {
        Some(patches) if !patches.is_empty() => patches.clone(),
        _ => return Ok(Vec::new()),
    };
    let mut data =
        fs::read(eboot).map_err(|error| format!("the executable cannot be read: {error}"))?;
    let list = segments(&data)?;
    let mut results: Vec<(String, String)> = Vec::new();
    for patch in &patches {
        let name = text(patch.get("name"));
        let mut planned: Vec<(usize, Vec<u8>)> = Vec::new();
        let mut state: Option<String> = None;
        for edit in patch
            .get("edits")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[])
        {
            let edit_address = text(edit.get("address"));
            let original_text = text(edit.get("original"));
            let replacement_text = text(edit.get("replacement"));
            let original = bytes(&original_text);
            let replacement = bytes(&replacement_text);
            if original.len() != replacement.len() {
                return Err(format!(
                    "{name}: original and replacement at {edit_address} differ in length"
                ));
            }
            let offset = file_offset(&list, address(&edit_address), original.len())?;
            if offset + original.len() > data.len() {
                return Err(format!("{edit_address} is not in the executable"));
            }
            let current = &data[offset..offset + original.len()];
            if current == original.as_slice() {
                planned.push((offset, replacement));
            } else if current != replacement.as_slice() {
                state = Some(format!(
                    "skipped: {edit_address} holds {}, expected {original_text}",
                    hex(current)
                ));
                break;
            }
        }
        if state.is_none() {
            state = Some(if planned.is_empty() {
                "already applied".into()
            } else {
                "applied".into()
            });
            for (offset, replacement) in planned {
                data[offset..offset + replacement.len()].copy_from_slice(&replacement);
            }
        }
        results.push((name, state.unwrap_or_default()));
    }
    fs::write(eboot, &data)
        .map_err(|error| format!("the executable cannot be written: {error}"))?;
    Ok(results)
}

/// The file offsets of the width and height values, or nil when this build does not match.
pub fn resolution_offsets(patches_path: &Path, eboot: &Path) -> Result<Option<(u64, u64)>, String> {
    let json = load(patches_path).map_err(|_| "the patches cannot be read".to_string())?;
    let resolution = match json.get("resolution") {
        Some(resolution) if !resolution.is_null() => resolution,
        _ => return Ok(None),
    };
    let data = match fs::read(eboot) {
        Ok(data) => data,
        Err(_) => return Ok(None),
    };
    let list = match segments(&data) {
        Ok(list) => list,
        Err(_) => return Ok(None),
    };
    let mut width: Option<u64> = None;
    let mut height: Option<u64> = None;
    for field in resolution
        .get("fields")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
    {
        let instruction = bytes(&text(field.get("instruction")));
        let field_address = text(field.get("address"));
        let offset = match file_offset(&list, address(&field_address), instruction.len()) {
            Ok(offset) => offset,
            Err(_) => return Ok(None),
        };
        let skip = field.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
        if skip > instruction.len() {
            return Ok(None);
        }
        let prefix = &instruction[..skip];
        if offset + prefix.len() > data.len() || &data[offset..offset + prefix.len()] != prefix {
            return Ok(None);
        }
        let at = offset + skip;
        match field
            .get("value")
            .and_then(Value::as_str)
            .unwrap_or_default()
        {
            "width" => width = Some(at as u64),
            "height" => height = Some(at as u64),
            _ => {}
        }
    }
    match (width, height) {
        (Some(width), Some(height)) => Ok(Some((width, height))),
        _ => Ok(None),
    }
}

/// "1920x1080" as a width and height; nil when it is not one.
pub fn parse_resolution(text: &str) -> Option<(u32, u32)> {
    let lowered = text.to_lowercase();
    let parts: Vec<&str> = lowered.split('x').collect();
    if parts.len() != 2 {
        return None;
    }
    let width: u32 = parts[0].parse().ok()?;
    let height: u32 = parts[1].parse().ok()?;
    if width == 0 || height == 0 {
        return None;
    }
    Some((width, height))
}

/// Writes an output resolution into the executable's width and height values.
pub fn write_resolution(patches_path: &Path, eboot: &Path, resolution: &str) -> Result<(), String> {
    let (width, height) = parse_resolution(resolution)
        .ok_or_else(|| format!("not a WIDTHxHEIGHT resolution: {resolution}"))?;
    let offsets = resolution_offsets(patches_path, eboot)?
        .ok_or_else(|| "this build does not match the patches".to_string())?;
    let mut file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(eboot)
        .map_err(|error| format!("the executable cannot be opened: {error}"))?;
    for (offset, value) in [(offsets.0, width), (offsets.1, height)] {
        file.seek(SeekFrom::Start(offset))
            .map_err(|error| format!("the executable cannot be written: {error}"))?;
        file.write_all(&value.to_le_bytes())
            .map_err(|error| format!("the executable cannot be written: {error}"))?;
    }
    Ok(())
}
