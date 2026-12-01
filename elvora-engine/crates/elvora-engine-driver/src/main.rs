//! `elvora-engine`: the native runtime executable.
//!
//! This binary is the process boundary the Swift launcher will use. It does not invoke a
//! downloaded C++ relinker, MoltenVK dylib, or toolkit. It can inspect an image, emit the
//! protocol hello, or run a self-contained guest fixture through the Rust runtime.

use elvora_cpu::Interpreter;
use elvora_elf::ElfInfo;
use elvora_hle::Hle;
use elvora_protocol::{
    decode_line, encode_line, EngineInfo, Fault, Finished, Hello, Initialize, LogLine, Progress,
    Session, MAX_LINE_BYTES,
};
use elvora_runtime::{Engine, EngineConfig};
use std::env;
use std::io::{self, BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() -> ExitCode {
    let arguments: Vec<String> = env::args().skip(1).collect();
    match arguments.as_slice() {
        [command] if command == "hello" => hello(),
        [command] if command == "selftest" => selftest(),
        [command, path] if command == "inspect" => inspect(Path::new(path)),
        [command, path] if command == "xbox" => xbox(Path::new(path)),
        [command, path, rest @ ..] if command == "xbox-map" => xbox_map(Path::new(path), rest),
        [command, path, rest @ ..] if command == "xbox-load" => xbox_load(Path::new(path), rest),
        [command, path, rest @ ..] if command == "run" => run(Path::new(path), rest),
        [command, rest @ ..] if command == "session" => session(rest),
        _ => usage(),
    }
}

fn usage() -> ExitCode {
    eprintln!(
        "usage: elvora-engine hello\n       \
         elvora-engine selftest\n       \
         elvora-engine inspect <elf>\n       \
         elvora-engine xbox <dump-folder-or-image>\n       \
         elvora-engine xbox-map <dump-folder-or-image> [--execute <n>] [--allow-shared-wx]\n       \
         elvora-engine xbox-load <dump-folder-or-image> [--execute <n>] [--allow-unsupported-relocations]\n       \
         elvora-engine run <elf> [--root <game-root>] [--frames <n>]\n       \
         elvora-engine session   (reads Initialize from stdin; paths come from it)"
    );
    ExitCode::from(2)
}

fn engine_info() -> EngineInfo {
    EngineInfo {
        name: "elvora-engine".to_owned(),
        version: ENGINE_VERSION.to_owned(),
        build_id: format!("{}-{}", env::consts::ARCH, env::consts::OS),
        arch: env::consts::ARCH.to_owned(),
    }
}

fn hello() -> ExitCode {
    match encode_line(&Hello::new(engine_info())) {
        Ok(line) => {
            print!("{line}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("elvora-engine: {error}");
            ExitCode::FAILURE
        }
    }
}

fn xbox(path: &Path) -> ExitCode {
    match elvora_xbox::inspect(path) {
        Ok(inspection) => {
            print!("{}", inspection.render());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!(
                "elvora-engine: {}: {error}",
                elvora_xbox::clean(&path.display().to_string())
            );
            ExitCode::FAILURE
        }
    }
}

/// Maps the title image for real and, on request, executes guest instructions from its entry.
///
/// The mapping is a host operation and is reported exactly as applied. Execution stops at the
/// first instruction the interpreter does not implement; nothing is guessed.
fn xbox_map(path: &Path, options: &[String]) -> ExitCode {
    let mut limit = 0_u64;
    let mut map_options = elvora_xbox::mapper::MapOptions::default();
    let mut index = 0;
    while index < options.len() {
        match options[index].as_str() {
            "--execute" => {
                index += 1;
                let Some(value) = options.get(index).and_then(|value| value.parse().ok()) else {
                    eprintln!("elvora-engine: --execute needs a positive instruction count");
                    return ExitCode::from(2);
                };
                limit = value;
            }
            "--allow-shared-wx" => map_options.allow_shared_wx = true,
            other => {
                eprintln!("elvora-engine: unknown option {other}");
                return ExitCode::from(2);
            }
        }
        index += 1;
    }

    let image_path = match locate_title_image(path) {
        Ok(path) => path,
        Err(message) => {
            eprintln!("elvora-engine: {message}");
            return ExitCode::FAILURE;
        }
    };
    println!(
        "image: {}",
        elvora_xbox::clean(&image_path.display().to_string())
    );
    let mut image = match elvora_xbox::map_image(&image_path, map_options) {
        Ok(image) => image,
        Err(error) => {
            eprintln!("elvora-engine: {error}");
            return ExitCode::FAILURE;
        }
    };
    print!("{}", image.report());

    match elvora_xbox::gdk::Gdk::new(0, 8 * 1024 * 1024) {
        Ok(mut gdk) => {
            let call = gdk.call(
                &mut image,
                "xgameruntime.dll",
                "XGameRuntimeInitialize",
                &[],
            );
            match call {
                Ok(call) => println!(
                    "gdk: XGameRuntimeInitialize -> {} ({} unimplemented call(s))",
                    call.status.label(),
                    gdk.unsupported()
                ),
                Err(error) => println!("gdk: {error}"),
            }
        }
        Err(error) => println!("gdk: cannot reserve the guest heap: {error}"),
    }

    if limit == 0 {
        println!("execute: not requested (pass --execute <n> to run the interpreter)");
        return ExitCode::SUCCESS;
    }
    let entry = image.entry();
    let mut interpreter = Interpreter::new().with_instruction_limit(limit);
    match interpreter.execute(&mut image, entry) {
        Ok(run) => {
            println!(
                "execute: entry=0x{:x} rip=0x{:x} rax=0x{:x} instructions={}",
                entry, run.state.rip, run.state.rax(), run.instructions
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            println!("execute: stopped at entry=0x{entry:x}: {error}");
            ExitCode::SUCCESS
        }
    }
}

/// Loads the title through the unified guest space: sections, relocations, imports and TLS.
///
/// This is the loader path the runtime uses; `xbox-map` remains the mapping-only view.
fn xbox_load(path: &Path, options: &[String]) -> ExitCode {
    let mut limit = 0_u64;
    let mut load_options = elvora_xbox::loader::LoadOptions::default();
    let mut index = 0;
    while index < options.len() {
        match options[index].as_str() {
            "--execute" => {
                index += 1;
                let Some(value) = options.get(index).and_then(|value| value.parse().ok()) else {
                    eprintln!("elvora-engine: --execute needs a positive instruction count");
                    return ExitCode::from(2);
                };
                limit = value;
            }
            "--allow-unsupported-relocations" => {
                load_options.allow_unsupported_relocations = true
            }
            other => {
                eprintln!("elvora-engine: unknown option {other}");
                return ExitCode::from(2);
            }
        }
        index += 1;
    }
    let image_path = match locate_title_image(path) {
        Ok(path) => path,
        Err(message) => {
            eprintln!("elvora-engine: {message}");
            return ExitCode::FAILURE;
        }
    };
    println!("image: {}", elvora_xbox::clean(&image_path.display().to_string()));
    let mut loaded = match elvora_xbox::loader::load_path(&image_path, load_options) {
        Ok(loaded) => loaded,
        Err(error) => {
            println!("load failed: {error}");
            return ExitCode::FAILURE;
        }
    };
    print!("{}", loaded.render());
    if limit == 0 {
        println!("execute: not requested (pass --execute <n> to run the interpreter)");
        return ExitCode::SUCCESS;
    }
    let entry = loaded.entry;
    let stack = match loaded.allocate_stack(16) {
        Ok(stack) => stack,
        Err(error) => {
            println!("execute: cannot allocate a guest stack: {error}");
            return ExitCode::FAILURE;
        }
    };
    let mut interpreter = Interpreter::new()
        .with_instruction_limit(limit)
        .with_stack_top(stack);
    match interpreter.execute(&mut loaded, entry) {
        Ok(run) => {
            println!(
                "execute: entry=0x{:x} rip=0x{:x} rax=0x{:x} instructions={}",
                entry, run.state.rip, run.state.rax(), run.instructions
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            println!("execute: stopped at entry=0x{entry:x}: {error}");
            ExitCode::SUCCESS
        }
    }
}

fn locate_title_image(path: &Path) -> Result<PathBuf, String> {
    if path.is_file() {
        return Ok(path.to_path_buf());
    }
    if !path.is_dir() {
        return Err(format!("{} does not exist", path.display()));
    }
    let known = path.join("game_scarlett_master.exe");
    if known.is_file() {
        return Ok(known);
    }
    let mut fallback = None;
    let entries = std::fs::read_dir(path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    for entry in entries.flatten() {
        let candidate = entry.path();
        if candidate
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
        {
            fallback = Some(candidate);
        }
    }
    fallback.ok_or_else(|| {
        format!(
            "no Xbox Series executable in {}; the known title is game_scarlett_master.exe",
            elvora_xbox::clean(&path.display().to_string())
        )
    })
}

fn inspect(path: &Path) -> ExitCode {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("elvora-engine: cannot read {}: {error}", path.display());
            return ExitCode::FAILURE;
        }
    };
    let bytes = if elvora_self::is_container(&bytes) {
        match elvora_self::unwrap(&bytes) {
            Ok(bytes) => bytes,
            Err(error) => {
                eprintln!("elvora-engine: {}: {error}", path.display());
                return ExitCode::FAILURE;
            }
        }
    } else {
        bytes
    };
    let info = match ElfInfo::parse(&bytes) {
        Ok(info) => info,
        Err(error) => {
            eprintln!("elvora-engine: {}: {error}", path.display());
            return ExitCode::FAILURE;
        }
    };
    println!("file: {}", path.display());
    println!("entry: 0x{:x}", info.entry);
    println!("program headers: {}", info.program_headers.len());
    println!("dynamic entries: {}", info.dynamic.len());
    println!("relocations: {}", info.relocations.len());
    println!("sce import libraries: {}", info.sce_import_libraries.len());
    println!("sce import functions: {}", info.sce_imports.len());
    ExitCode::SUCCESS
}

/// A complete control-channel exercise: hello, initialize, ready, one job, finished. The
/// launcher will use this over an inherited fd; stdin/stdout here makes the state machine
/// executable and testable before the Swift transport lands.
fn session(options: &[String]) -> ExitCode {
    if !options.is_empty() {
        eprintln!("elvora-engine: session takes no arguments; the launcher supplies paths");
        return ExitCode::from(2);
    }
    let info = engine_info();
    let hello = Hello::new(info.clone());
    if let Err(error) = write_message(&hello) {
        eprintln!("elvora-engine: {error}");
        return ExitCode::FAILURE;
    }
    let mut line = String::new();
    let mut input = io::stdin().lock();
    // Bound the allocation before decode_line sees the line. A peer cannot make the engine
    // allocate an arbitrarily large string just by omitting a newline.
    if let Err(error) = input
        .by_ref()
        .take(MAX_LINE_BYTES as u64 + 2)
        .read_line(&mut line)
    {
        let _ = write_message(&Fault {
            code: "transport".to_owned(),
            message: format!("cannot read initialize: {error}"),
        });
        eprintln!("elvora-engine: cannot read initialize: {error}");
        return ExitCode::FAILURE;
    }
    let initialize: Initialize = match decode_line(&line) {
        Ok(initialize) => initialize,
        Err(error) => {
            let _ = write_message(&Fault {
                code: "invalid_initialize".to_owned(),
                message: error.to_string(),
            });
            eprintln!("elvora-engine: invalid initialize: {error}");
            return ExitCode::FAILURE;
        }
    };
    let mut state = Session::new();
    let ready = match state.initialize(&initialize, info, hello.capabilities) {
        Ok(ready) => ready,
        Err(error) => {
            let _ = write_message(&Fault {
                code: "invalid_initialize".to_owned(),
                message: error.to_string(),
            });
            eprintln!("elvora-engine: {error}");
            return ExitCode::FAILURE;
        }
    };
    if let Err(error) = write_message(&ready) {
        eprintln!("elvora-engine: {error}");
        return ExitCode::FAILURE;
    }

    let job_id = format!("job-{}", initialize.session_id);
    let root = PathBuf::from(&initialize.game_root);
    let hinted_image = Path::new(&initialize.image);
    let image = if hinted_image.is_absolute() {
        hinted_image.to_path_buf()
    } else {
        root.join(hinted_image)
    };
    let config = EngineConfig {
        max_frames: initialize.max_frames,
        width: initialize.width,
        height: initialize.height,
        image_sha256: Some(initialize.image_sha256.clone()),
        ..EngineConfig::new(image, root)
    };
    let mut engine = match Engine::open(config) {
        Ok(engine) => engine,
        Err(error) => {
            return finished(&job_id, "failed", 0, &error.to_string());
        }
    };
    let log = LogLine {
        level: "info".to_owned(),
        target: "engine".to_owned(),
        message: "image verified and loaded".to_owned(),
    };
    if let Err(error) = write_message(&log) {
        eprintln!("elvora-engine: {error}");
        return ExitCode::FAILURE;
    }
    let progress = Progress {
        job_id: job_id.clone(),
        sequence: 1,
        phase: "running".to_owned(),
        completed: 0,
        total: 1,
        message: "engine loaded".to_owned(),
    };
    if let Err(error) = write_message(&progress) {
        eprintln!("elvora-engine: {error}");
        return ExitCode::FAILURE;
    }
    match engine.run(&mut Hle::new()) {
        Ok(run) => finished(
            &job_id,
            "succeeded",
            engine.frames(),
            &format!(
                "rip=0x{:x} rax=0x{:x} imports={}",
                run.result.state.rip,
                run.result.state.rax(),
                run.bound_imports
            ),
        ),
        Err(error) => finished(&job_id, "failed", 0, &error.to_string()),
    }
}

fn write_message<T: serde::Serialize>(message: &T) -> Result<(), String> {
    let line = encode_line(message).map_err(|error| error.to_string())?;
    let mut stdout = io::stdout().lock();
    stdout
        .write_all(line.as_bytes())
        .and_then(|_| stdout.flush())
        .map_err(|error| error.to_string())
}

fn finished(job_id: &str, outcome: &str, frames: u64, detail: &str) -> ExitCode {
    if let Err(error) = write_message(&Finished {
        job_id: job_id.to_owned(),
        outcome: outcome.to_owned(),
        frames,
        detail: detail.to_owned(),
    }) {
        eprintln!("elvora-engine: {error}");
        return ExitCode::FAILURE;
    }
    if outcome == "succeeded" {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn run(path: &Path, options: &[String]) -> ExitCode {
    let mut root = path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let mut frames = 1_u32;
    let mut index = 0;
    while index < options.len() {
        match options[index].as_str() {
            "--root" => {
                index += 1;
                let Some(value) = options.get(index) else {
                    eprintln!("elvora-engine: --root needs a directory");
                    return ExitCode::from(2);
                };
                root = PathBuf::from(value);
            }
            "--frames" => {
                index += 1;
                let Some(value) = options.get(index).and_then(|value| value.parse().ok()) else {
                    eprintln!("elvora-engine: --frames needs a number");
                    return ExitCode::from(2);
                };
                frames = value;
            }
            other => {
                eprintln!("elvora-engine: unknown option {other}");
                return ExitCode::from(2);
            }
        }
        index += 1;
    }

    let config = EngineConfig {
        max_frames: frames,
        ..EngineConfig::new(path, root)
    };
    let mut engine = match Engine::open(config) {
        Ok(engine) => engine,
        Err(error) => {
            eprintln!("elvora-engine: {error}");
            return ExitCode::FAILURE;
        }
    };
    match engine.run(&mut Hle::new()) {
        Ok(run) => {
            let memory = engine.memory_stats();
            println!("entry: 0x{:x}", engine.image().entry);
            println!("rip: 0x{:x}", run.result.state.rip);
            println!(
                "rax: 0x{:x} ({})",
                run.result.state.rax(),
                run.result.state.rax()
            );
            println!("instructions: {}", run.result.instructions);
            println!("bound imports: {}", run.bound_imports);
            println!(
                "guest memory: reserved={} committed={} writable={} host_pages={}",
                memory.reserved_bytes,
                memory.committed_bytes,
                memory.writable_bytes,
                memory.committed_host_pages
            );
            println!("frame: {}x{}", run.frame.width(), run.frame.height());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("elvora-engine: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Builds a tiny bare ELF in memory and runs it through the same runtime. This proves the
/// binary is useful without a game dump and gives the launcher a deterministic install check.
fn selftest() -> ExitCode {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    let folder = std::env::temp_dir().join(format!(
        "elvora-engine-selftest-{}-{stamp}",
        std::process::id()
    ));
    if let Err(error) = std::fs::create_dir_all(folder.join("game")) {
        eprintln!("elvora-engine: cannot create selftest folder: {error}");
        return ExitCode::FAILURE;
    }
    let image = folder.join("game/eboot.elf");
    if let Err(error) = std::fs::write(&image, tiny_fixture()) {
        eprintln!("elvora-engine: cannot write selftest image: {error}");
        let _ = std::fs::remove_dir_all(&folder);
        return ExitCode::FAILURE;
    }
    let result = run(
        &image,
        &[
            "--root".to_owned(),
            folder.join("game").display().to_string(),
        ],
    );
    let _ = std::fs::remove_dir_all(&folder);
    result
}

fn tiny_fixture() -> Vec<u8> {
    let mut bytes = vec![0_u8; 0x200];
    bytes[..4].copy_from_slice(b"\x7fELF");
    bytes[4] = 2;
    bytes[5] = 1;
    bytes[6] = 1;
    bytes[16..18].copy_from_slice(&0xfe10_u16.to_le_bytes());
    bytes[18..20].copy_from_slice(&0x3e_u16.to_le_bytes());
    bytes[20..24].copy_from_slice(&1_u32.to_le_bytes());
    bytes[24..32].copy_from_slice(&0x1000_u64.to_le_bytes());
    bytes[32..40].copy_from_slice(&0x40_u64.to_le_bytes());
    bytes[52..54].copy_from_slice(&64_u16.to_le_bytes());
    bytes[54..56].copy_from_slice(&56_u16.to_le_bytes());
    bytes[56..58].copy_from_slice(&1_u16.to_le_bytes());
    let header = 0x40;
    bytes[header..header + 4].copy_from_slice(&1_u32.to_le_bytes());
    bytes[header + 4..header + 8].copy_from_slice(&7_u32.to_le_bytes());
    bytes[header + 8..header + 16].copy_from_slice(&0x100_u64.to_le_bytes());
    bytes[header + 16..header + 24].copy_from_slice(&0x1000_u64.to_le_bytes());
    bytes[header + 32..header + 40].copy_from_slice(&6_u64.to_le_bytes());
    bytes[header + 40..header + 48].copy_from_slice(&6_u64.to_le_bytes());
    bytes[0x100..0x106].copy_from_slice(&[0xb8, 42, 0, 0, 0, 0xf4]);
    bytes
}
