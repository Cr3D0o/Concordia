//! `xbox-scan <path>...`: identifies every file in a game folder, and can carve RPF9 payloads.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use xbox_detect::carve::{self, Carve};
use xbox_detect::rpf;
use xbox_detect::scan::{self, Entry, Report};

const USAGE: &str =
    "usage: xbox-scan [--files] [--archives] [--carve BYTES] [--index PATH] <path>...
  --files       list every file with its size and format
  --archives    print each RPF9 header, its table lengths and its payload span
  --carve N     read each RPF9 payload and count its zlib streams, up to N
                compressed bytes per archive (0 reads the whole payload)
  --index PATH  write each archive's stream index (offset, stored, inflated, kind)
                to PATH: a file for one archive, a directory tree otherwise";

fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

fn parse_bytes(text: &str) -> Option<u64> {
    match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => u64::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    }
}

fn relative<'a>(report: &'a Report, path: &'a Path) -> &'a Path {
    path.strip_prefix(&report.root).unwrap_or(path)
}

fn print_carve(carved: &Carve, budget: u64) {
    println!(
        "    carved {} of {} payload: {} zlib streams, {} stored, {} inflated",
        size(carved.scanned),
        size(carved.payload()),
        carved.stream_count(),
        size(carved.stored),
        size(carved.inflated)
    );
    println!(
        "      {} zero padding, {} unread in {} ranges, {} Bink 2 signatures, {} RPF9 headers",
        size(carved.zero_padding),
        size(carved.unread),
        carved.unread_ranges,
        carved.bink2,
        carved.nested_archives.len()
    );
    if budget != 0 && carved.limit_reached {
        println!("      (budget reached; the rest of the payload was not read)");
    }
    for (kind, (streams, inflated)) in &carved.kinds() {
        println!(
            "      {:<16} {:>7} streams  {:>10}",
            kind,
            streams,
            size(*inflated)
        );
    }
}

/// Writes one archive's index; a single-file scan treats `target` as the file, a directory scan
/// mirrors the archive's relative path under `target`.
fn write_index(report: &Report, entry: &Entry, carved: &Carve, target: &Path) {
    let mut text = format!(
        "# archive {}\n# payload 0x{:X}..0x{:X}\n# carved {} of {} bytes\n",
        entry.path.display(),
        carved.start,
        carved.end,
        carved.scanned,
        carved.payload()
    );
    text.push_str(&carved.index_tsv());
    let result = if report.directories == 0 {
        std::fs::write(target, text)
    } else {
        let relative = relative(report, &entry.path);
        let directory = match relative.parent() {
            Some(parent) => target.join(parent),
            None => target.to_path_buf(),
        };
        let name = relative
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        std::fs::create_dir_all(&directory)
            .and_then(|_| std::fs::write(directory.join(format!("{name}.streams.tsv")), text))
    };
    if let Err(error) = result {
        println!("    index error: {error}");
    }
}

fn print_report(
    report: &Report,
    show_files: bool,
    show_archives: bool,
    budget: Option<u64>,
    index: Option<&Path>,
) {
    println!("{}", report.root.display());
    println!(
        "  {} files in {} directories, {}",
        report.entries.len(),
        report.directories,
        size(report.bytes())
    );
    if report.sidecars > 0 || report.other_skipped > 0 {
        println!(
            "  skipped: {} AppleDouble sidecars, {} other entries",
            report.sidecars, report.other_skipped
        );
    }
    if show_files {
        for entry in &report.entries {
            println!(
                "  {:>10}  {:<58} {}",
                size(entry.size),
                relative(report, &entry.path).display(),
                entry
                    .format
                    .map(|format| format.name())
                    .unwrap_or("unidentified")
            );
        }
    }
    println!("  formats:");
    for (format, (files, bytes)) in &report.totals {
        println!("    {format:<46} {files:>5} files  {:>10}", size(*bytes));
    }
    if report.unknown > 0 {
        println!(
            "    {:<46} {:>5} files  {:>10}",
            "unidentified",
            report.unknown,
            size(report.unknown_bytes)
        );
    }
    for entry in report.entries.iter().filter(|entry| entry.error.is_some()) {
        println!(
            "  read error: {}: {}",
            entry.path.display(),
            entry.error.as_deref().unwrap_or_default()
        );
    }
    for problem in &report.problems {
        println!("  problem: {problem}");
    }

    if !show_archives {
        return;
    }
    for entry in report.rpf9() {
        let header = match rpf::header_path(&entry.path) {
            Ok(Some(header)) => header,
            Ok(None) => continue,
            Err(error) => {
                println!("  {}: {error}", relative(report, &entry.path).display());
                continue;
            }
        };
        println!("  {}", relative(report, &entry.path).display());
        let records = match header.stride() {
            Some(stride) => format!(
                "{} declared records at {stride} bytes",
                header.declared_count
            ),
            None => format!(
                "{} declared records, unknown record width",
                header.declared_count
            ),
        };
        println!(
            "    header 0x{:X} ({} bytes): table 1 {}, table 2 {}, {}",
            header.header_length,
            header.header_length,
            size(header.table1_length()),
            size(header.table2_length()),
            records
        );
        println!(
            "    payload 0x{:X}..0x{:X} ({}), trailer {} bytes",
            header.payload_start(),
            header.payload_end(),
            size(header.payload_length()),
            header.trailer_size
        );
        println!(
            "    id 0x{:016X}, generation {}, version {}.{}, key slot 0x{:08X}, flags 0x{:08X}",
            header.archive_id,
            header.generation(),
            header.version_high(),
            header.version_low(),
            header.key_id,
            header.flags
        );
        let checks = header.checks();
        let failed: Vec<&str> = checks
            .iter()
            .filter(|(_, passed)| !passed)
            .map(|(what, _)| *what)
            .collect();
        if failed.is_empty() {
            println!("    header checks: all {} pass", checks.len());
        } else {
            println!("    header checks failed: {}", failed.join("; "));
        }
        if let Some(limit) = budget {
            match carve::carve_path(&entry.path, limit) {
                Ok(Some(carved)) => {
                    print_carve(&carved, limit);
                    if let Some(target) = index {
                        write_index(report, entry, &carved, target);
                    }
                }
                Ok(None) => {}
                Err(error) => println!("    carve error: {error}"),
            }
        }
    }
}

fn main() -> ExitCode {
    let mut show_files = false;
    let mut show_archives = false;
    let mut budget = None;
    let mut index = None;
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut arguments = std::env::args_os().skip(1);
    while let Some(argument) = arguments.next() {
        if argument == "--files" {
            show_files = true;
        } else if argument == "--archives" {
            show_archives = true;
        } else if argument == "--carve" {
            match arguments
                .next()
                .and_then(|value| parse_bytes(&value.to_string_lossy()))
            {
                Some(bytes) => budget = Some(bytes),
                None => {
                    eprintln!("--carve needs a byte count in decimal or 0x hex");
                    return ExitCode::from(2);
                }
            }
        } else if argument == "--index" {
            match arguments.next() {
                Some(path) => index = Some(PathBuf::from(path)),
                None => {
                    eprintln!("--index needs an output path");
                    return ExitCode::from(2);
                }
            }
        } else if argument == "--help" || argument == "-h" {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        } else {
            paths.push(PathBuf::from(argument));
        }
    }
    if paths.is_empty() {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    if index.is_some() && budget.is_none() {
        budget = Some(0);
    }
    if budget.is_some() {
        show_archives = true;
    }
    let mut failed = false;
    for path in &paths {
        match scan::scan(path) {
            Ok(report) => {
                print_report(&report, show_files, show_archives, budget, index.as_deref())
            }
            Err(error) => {
                eprintln!("{}: {error}", path.display());
                failed = true;
            }
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
