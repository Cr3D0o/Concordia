//! `arcane-run`: the first runnable vertical slice.
//!
//! This runs the interpreter's tiny instruction subset, not a commercial PS5 title. It is a
//! development probe for the loader/CPU boundary until the native backend exists.

use arcane_cpu::{CpuBackend, Interpreter};
use std::env;
use std::fs;
use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let path = match arguments.as_slice() {
        [path] if path != "--help" && path != "-h" => Path::new(path),
        _ => {
            eprintln!("usage: arcane-run <clean-tiny-ps5.elf>");
            eprintln!("The current interpreter supports only nop, hlt and mov-immediate fixtures.");
            return ExitCode::from(2);
        }
    };
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("arcane-run: cannot read {}: {error}", path.display());
            return ExitCode::FAILURE;
        }
    };
    let mut image = match arcane_loader::load(&bytes) {
        Ok(image) => image,
        Err(error) => {
            eprintln!("arcane-run: {}: {error}", path.display());
            return ExitCode::FAILURE;
        }
    };
    let mut interpreter = Interpreter::new();
    match interpreter.run(&mut image) {
        Ok(result) => {
            println!("entry: 0x{:x}", image.entry);
            println!("rip: 0x{:x}", result.state.rip);
            println!("rax: 0x{:x} ({})", result.state.rax(), result.state.rax());
            println!("instructions: {}", result.instructions);
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("arcane-run: {error}");
            ExitCode::FAILURE
        }
    }
}
