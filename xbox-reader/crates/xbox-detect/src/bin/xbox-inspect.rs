//! `xbox-inspect <file>...`: prints what each file appears to be. Opens files read-only.

use std::path::Path;
use std::process::ExitCode;
use xbox_detect::{inspect, Report};

/// Names and values come from untrusted files: control characters must not reach the terminal.
fn clean(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { '\u{FFFD}' } else { c })
        .collect()
}

fn print(report: &Report) {
    println!("{}", clean(&report.file_name));
    println!("  Location:  {}", clean(&report.path.display().to_string()));
    println!(
        "  Extension: {}",
        clean(report.extension.as_deref().unwrap_or("none"))
    );
    println!("  Size:      {} bytes", report.size);
    if report.detections.is_empty() {
        let hex: Vec<String> = report
            .head
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect();
        println!("  Format:    unknown (generic file)");
        println!(
            "  First bytes: {}",
            if hex.is_empty() {
                "none (empty file)".into()
            } else {
                hex.join(" ")
            }
        );
    }
    for detection in &report.detections {
        println!("  Format:    {}", detection.format.name());
        println!(
            "  Confidence: {:?}   Support: identification only",
            detection.confidence
        );
        for field in &detection.fields {
            println!(
                "    0x{:08X}  {:<34} {}",
                field.offset,
                field.name,
                clean(&field.value)
            );
        }
        for check in &detection.checks {
            println!(
                "    [{}] {}",
                if check.passed { "ok" } else { "FAILED" },
                check.description
            );
        }
        for note in &detection.notes {
            println!("    note: {note}");
        }
    }
    for error in &report.errors {
        println!("  Read error: {}", clean(error));
    }
}

fn main() -> ExitCode {
    let paths: Vec<_> = std::env::args_os().skip(1).collect();
    if paths.is_empty() {
        eprintln!("usage: xbox-inspect <file>...");
        return ExitCode::from(2);
    }
    let mut status = ExitCode::SUCCESS;
    for path in &paths {
        match inspect(Path::new(path)) {
            Ok(report) => print(&report),
            Err(error) => {
                eprintln!(
                    "{}: {}",
                    clean(&path.to_string_lossy()),
                    clean(&error.to_string())
                );
                status = ExitCode::FAILURE;
            }
        }
    }
    status
}
