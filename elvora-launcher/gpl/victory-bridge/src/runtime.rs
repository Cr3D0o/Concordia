//! Build-specific runtime metadata from `victory-game`.
//!
//! The engine needs to know which build it has and which watchdog patches the
//! build expects before it executes. This report supplies those facts; it does
//! not modify the file, and the consumer applies patches to its own guest
//! memory.

use serde::Serialize;
use victory_game::CodePatch;
use victory_pe::ImageInfo;

use crate::{Failure, InputInfo, PROTOCOL, TOOL, TOOL_VERSION};

#[derive(Debug, Serialize)]
struct PatchReport {
    rva: u32,
    /// Lower-case hex of the bytes the mapped image must contain.
    original: String,
    /// Lower-case hex of the replacement bytes.
    replacement: String,
    /// True when the input file's bytes at `rva` equal `original`. A consumer
    /// must not patch a site that does not match.
    present: bool,
}

#[derive(Debug, Serialize)]
struct BuildReport {
    label: &'static str,
    blake3: &'static str,
    startup_archive: &'static str,
    patches: Vec<PatchReport>,
}

#[derive(Debug, Serialize)]
pub struct RuntimeReport {
    protocol: u32,
    tool: &'static str,
    tool_version: &'static str,
    command: &'static str,
    input: InputInfo,
    /// `null` when the executable's BLAKE3 is not a known build.
    build: Option<BuildReport>,
}

pub fn report(bytes: &[u8], input: InputInfo) -> Result<RuntimeReport, Failure> {
    // A non-PE is a malformed input, not an unknown build.
    let image = ImageInfo::parse(bytes)?;
    let build = victory_game::identify(&input.blake3).map(|build| BuildReport {
        label: build.label,
        blake3: build.blake3,
        startup_archive: build.startup_archive,
        patches: build
            .hang_watchdog
            .iter()
            .map(|patch| patch_report(bytes, &image, patch))
            .collect(),
    });
    Ok(RuntimeReport {
        protocol: PROTOCOL,
        tool: TOOL,
        tool_version: TOOL_VERSION,
        command: "runtime",
        input,
        build,
    })
}

fn patch_report(bytes: &[u8], image: &ImageInfo, patch: &CodePatch) -> PatchReport {
    let present = image
        .rva_to_file_offset(patch.rva)
        .and_then(|offset| usize::try_from(offset).ok())
        .and_then(|offset| {
            let end = offset.checked_add(patch.original.len())?;
            bytes.get(offset..end).map(|found| found == patch.original)
        })
        .unwrap_or(false);
    PatchReport {
        rva: patch.rva,
        original: hex(patch.original),
        replacement: hex(patch.replacement),
        present,
    }
}

fn hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push_str(&format!("{byte:02x}"));
    }
    text
}
