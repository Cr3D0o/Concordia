//! `xbox-inspect <file>...`: prints what each file appears to be. Opens files read-only.

use std::path::Path;
use std::process::ExitCode;
use xbox_detect::{inspect, runtime, Format, Report};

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
    if report
        .detections
        .iter()
        .any(|detection| detection.format == Format::WindowsExecutable)
    {
        match xbox_detect::image(&report.path) {
            Ok(Some(image)) => {
                let bits = if image.is_64_bit { "64-bit" } else { "32-bit" };
                println!(
                    "  Imports:   {} modules, x86-64 {}",
                    image.imports.len() + image.unreadable_imports,
                    if image.is_x86_64() {
                        bits
                    } else {
                        "(not x86-64)"
                    }
                );
                let assessment = runtime::assess_in(&image, &directory_files(&report.path));
                println!("  Runtime:   {}", assessment.verdict());
                let per_module = xbox_detect::imports(&report.path)
                    .ok()
                    .flatten()
                    .unwrap_or_default();
                let functions = |module: &str| {
                    per_module
                        .iter()
                        .find(|imports| imports.module.eq_ignore_ascii_case(module))
                        .map(|imports| imports.names.len() + imports.ordinals)
                        .unwrap_or(0)
                };
                let local: Vec<String> = assessment
                    .local()
                    .map(|module| format!("{} ({})", clean(module), functions(module)))
                    .collect();
                if !local.is_empty() {
                    println!("    game-local: {}", local.join(", "));
                }
                let missing: Vec<String> = assessment
                    .missing()
                    .map(|module| format!("{} ({})", clean(module), functions(module)))
                    .collect();
                if !missing.is_empty() {
                    println!("    needs a console: {}", missing.join(", "));
                }
                if image.unreadable_imports > 0 {
                    println!("    unreadable import names: {}", image.unreadable_imports);
                }
                if image.truncated_imports {
                    println!("    import table was longer than the reader lists");
                }
            }
            Ok(None) => {}
            Err(error) => println!("  Import error: {}", clean(&error.to_string())),
        }
    }
    for error in &report.errors {
        println!("  Read error: {}", clean(error));
    }
}

/// Regular file names in the executable's directory and its immediate subdirectories, so shipped
/// console modules can be told from missing ones. A package can put the executable above the folder
/// that holds its DLLs.
fn directory_files(path: &Path) -> Vec<String> {
    fn collect(directory: &Path, names: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(directory) else {
            return;
        };
        for entry in entries.filter_map(|entry| entry.ok()) {
            if entry
                .file_type()
                .map(|kind| kind.is_file())
                .unwrap_or(false)
            {
                names.push(entry.file_name().to_string_lossy().into_owned());
            }
        }
    }

    let Some(parent) = path.parent() else {
        return Vec::new();
    };
    let mut names = Vec::new();
    collect(parent, &mut names);
    let Ok(entries) = std::fs::read_dir(parent) else {
        return names;
    };
    for entry in entries.filter_map(|entry| entry.ok()) {
        if entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
            collect(&entry.path(), &mut names);
        }
    }
    names
}

fn main() -> ExitCode {
    let mut show_functions = false;
    let mut paths = Vec::new();
    for argument in std::env::args_os().skip(1) {
        if argument == "--functions" {
            show_functions = true;
        } else {
            paths.push(argument);
        }
    }
    if paths.is_empty() {
        eprintln!("usage: xbox-inspect [--functions] <file>...");
        return ExitCode::from(2);
    }
    let mut status = ExitCode::SUCCESS;
    for path in &paths {
        match inspect(Path::new(path)) {
            Ok(report) => {
                print(&report);
                if show_functions {
                    match xbox_detect::imports(&report.path) {
                        Ok(Some(modules)) => {
                            for module in &modules {
                                println!("    {}:", clean(&module.module));
                                for name in &module.names {
                                    println!("      {}", clean(name));
                                }
                                if module.ordinals > 0 {
                                    println!("      + {} by ordinal", module.ordinals);
                                }
                            }
                        }
                        Ok(None) => {}
                        Err(error) => eprintln!("  Import error: {}", clean(&error.to_string())),
                    }
                }
            }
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
