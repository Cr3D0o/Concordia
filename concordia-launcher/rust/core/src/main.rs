//! The launcher's conversion and decoding backend.
//!
//! Swift owns the interface and app bundle; every byte-level conversion lives here.

mod self_unwrap;

use std::env;
use std::fs;
use std::process::ExitCode;

fn usage() -> ExitCode {
    eprintln!(
        "usage: concordia-backend unwrap-self <input.self> <output.elf>\n       \
         concordia-backend check-self <input.self>"
    );
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let arguments: Vec<String> = env::args().skip(1).collect();
    match arguments.as_slice() {
        [command, input, output] if command == "unwrap-self" => {
            let bytes = match fs::read(input) {
                Ok(bytes) => bytes,
                Err(error) => {
                    eprintln!("concordia-backend: cannot read {input}: {error}");
                    return ExitCode::FAILURE;
                }
            };
            let elf = match self_unwrap::unwrap(&bytes) {
                Ok(elf) => elf,
                Err(error) => {
                    eprintln!("concordia-backend: {error}");
                    return ExitCode::FAILURE;
                }
            };
            if let Err(error) = fs::write(output, &elf) {
                eprintln!("concordia-backend: cannot write {output}: {error}");
                return ExitCode::FAILURE;
            }
            println!("{}", elf.len());
            ExitCode::SUCCESS
        }
        [command, input] if command == "check-self" => {
            let bytes = match fs::read(input) {
                Ok(bytes) => bytes,
                Err(error) => {
                    eprintln!("concordia-backend: cannot read {input}: {error}");
                    return ExitCode::FAILURE;
                }
            };
            if !self_unwrap::is_container(&bytes) {
                eprintln!("concordia-backend: {input} is not a SELF container");
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
        _ => usage(),
    }
}
