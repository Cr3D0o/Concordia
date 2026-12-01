//! `arcane-inspect`: print the facts the engine needs before it attempts to load an image.

use arcane_elf::{looks_like_self, ElfInfo};
use std::env;
use std::fs;
use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let path = match arguments.as_slice() {
        [path] if path != "--help" && path != "-h" => Path::new(path),
        _ => {
            eprintln!("usage: arcane-inspect <clean-ps5.elf>");
            eprintln!();
            eprintln!("Unwrap a SELF container first:");
            eprintln!("  elvora-backend unwrap-self <eboot.bin> <eboot.elf>");
            return ExitCode::from(2);
        }
    };
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("arcane-inspect: cannot read {}: {error}", path.display());
            return ExitCode::FAILURE;
        }
    };
    if looks_like_self(&bytes) {
        eprintln!(
            "arcane-inspect: {} is a SELF container; unwrap it with elvora-backend first",
            path.display()
        );
        return ExitCode::FAILURE;
    }
    let info = match ElfInfo::parse(&bytes) {
        Ok(info) => info,
        Err(error) => {
            eprintln!("arcane-inspect: {}: {error}", path.display());
            return ExitCode::FAILURE;
        }
    };
    print_info(path, &bytes, &info);
    ExitCode::SUCCESS
}

fn print_info(path: &Path, bytes: &[u8], info: &ElfInfo) {
    println!("file: {}", path.display());
    println!("size: {} bytes", bytes.len());
    println!("format: ELF64 little-endian");
    println!("type: 0x{:04x}", info.e_type);
    println!("machine: 0x{:04x}", info.machine);
    println!("entry: 0x{:x}", info.entry);
    println!("program headers: {}", info.program_headers.len());
    println!("dynamic entries: {}", info.dynamic.len());
    println!("relocations: {}", info.relocations.len());
    println!(
        "needed ({}): {}",
        info.needed.len(),
        join_or_none(&info.needed)
    );
    println!(
        "sce import libraries ({}): {}",
        info.sce_import_libraries.len(),
        join_or_none(&info.sce_import_libraries)
    );
    let sample: Vec<String> = info
        .sce_imports
        .iter()
        .take(8)
        .map(|import| import.nid.to_string())
        .collect();
    println!(
        "sce import functions ({}): {}{}",
        info.sce_imports.len(),
        if sample.is_empty() {
            "none".to_owned()
        } else {
            sample.join(", ")
        },
        if info.sce_imports.len() > sample.len() {
            " …"
        } else {
            ""
        }
    );
}

fn join_or_none(values: &[String]) -> String {
    if values.is_empty() {
        "none".to_owned()
    } else {
        values.join(", ")
    }
}
