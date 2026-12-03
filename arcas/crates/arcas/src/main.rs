use arcas_core::{inspect, InspectOptions, LauncherVersion};
use std::path::Path;
use std::process::ExitCode;
use std::time::Instant;

const USAGE: &str = "usage: arcas inspect <toolkit-root> [--full] [--launcher VERSION]\n\
       arcas bench <toolkit-root> [--iterations N] [--full]";

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let Some(command) = arguments.first().map(String::as_str) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let result = match command {
        "inspect" => inspect_command(&arguments[1..]),
        "bench" => bench_command(&arguments[1..]),
        "--help" | "-h" | "help" => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        other => Err(CliError::arguments(format!(
            "unknown command {other:?}\n{USAGE}"
        ))),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let output = serde_json::json!({ "valid": false, "error": error.message });
            eprintln!("{output}");
            ExitCode::from(error.code)
        }
    }
}

struct CliError {
    message: String,
    code: u8,
}

impl CliError {
    fn arguments(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            code: 2,
        }
    }

    fn invalid(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            code: 1,
        }
    }
}

fn inspect_command(arguments: &[String]) -> Result<(), CliError> {
    let mut root: Option<&Path> = None;
    let mut options = InspectOptions::default();
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--full" => options.full = true,
            "--launcher" => {
                index += 1;
                let value = arguments.get(index).ok_or_else(|| {
                    CliError::arguments(format!("--launcher needs a value\n{USAGE}"))
                })?;
                if value.trim().is_empty() {
                    return Err(CliError::arguments("--launcher cannot be empty"));
                }
                options.launcher = Some(LauncherVersion::parse_lossy(value));
            }
            value if value.starts_with('-') => {
                return Err(CliError::arguments(format!(
                    "unknown option {value:?}\n{USAGE}"
                )));
            }
            value => {
                if root.is_some() {
                    return Err(CliError::arguments(format!(
                        "more than one toolkit root: {value:?}\n{USAGE}"
                    )));
                }
                root = Some(Path::new(value));
            }
        }
        index += 1;
    }
    let root =
        root.ok_or_else(|| CliError::arguments(format!("inspect needs a toolkit root\n{USAGE}")))?;
    let full = options.full;
    let report =
        inspect(root, options).map_err(|error| CliError::invalid(error.message().to_string()))?;
    let output = serde_json::json!({
        "valid": true,
        "full": full,
        "report": report,
    });
    println!("{output}");
    Ok(())
}

fn bench_command(arguments: &[String]) -> Result<(), CliError> {
    let mut root: Option<&Path> = None;
    let mut full = false;
    let mut iterations = 5u32;
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--full" => full = true,
            "--iterations" => {
                index += 1;
                let value = arguments.get(index).ok_or_else(|| {
                    CliError::arguments(format!("--iterations needs a value\n{USAGE}"))
                })?;
                iterations = value
                    .parse::<u32>()
                    .ok()
                    .filter(|value| (1..=1000).contains(value))
                    .ok_or_else(|| {
                        CliError::arguments(format!("--iterations must be 1 through 1000\n{USAGE}"))
                    })?;
            }
            value if value.starts_with('-') => {
                return Err(CliError::arguments(format!(
                    "unknown option {value:?}\n{USAGE}"
                )));
            }
            value => {
                if root.is_some() {
                    return Err(CliError::arguments(format!(
                        "more than one toolkit root: {value:?}\n{USAGE}"
                    )));
                }
                root = Some(Path::new(value));
            }
        }
        index += 1;
    }
    let root =
        root.ok_or_else(|| CliError::arguments(format!("bench needs a toolkit root\n{USAGE}")))?;
    let options = InspectOptions {
        full,
        ..Default::default()
    };

    // Warm up the filesystem/cache once, then report every measured inspection.
    let warmup = inspect(root, options.clone())
        .map_err(|error| CliError::invalid(error.message().to_string()))?;
    let start = Instant::now();
    for _ in 0..iterations {
        inspect(root, options.clone())
            .map_err(|error| CliError::invalid(error.message().to_string()))?;
    }
    let elapsed = start.elapsed();
    let per_inspection = elapsed.as_secs_f64() * 1000.0 / f64::from(iterations);
    let output = serde_json::json!({
        "valid": true,
        "iterations": iterations,
        "full": full,
        "perInspectionMs": per_inspection,
        "manifestFiles": warmup.manifest_files,
        "hashedFiles": warmup.hashed_files,
    });
    println!("{output}");
    Ok(())
}
