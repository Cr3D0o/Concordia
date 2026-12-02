//! `ARCANE`: the native runtime executable.
//!
//! This binary is the process boundary the Swift launcher will use. It does not invoke a
//! downloaded C++ relinker, MoltenVK dylib, or toolkit. It can inspect an image, emit the
//! protocol hello, or run a self-contained guest fixture through the Rust runtime.

use arcane_cpu::Interpreter;
use arcane_elf::ElfInfo;
use arcane_hle::Hle;
use arcane_protocol::{
    decode_line, encode_line, EngineInfo, Fault, Finished, Hello, Initialize, LogLine, Progress,
    Session, MAX_LINE_BYTES,
};
use arcane_runtime::{Engine, EngineConfig};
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
        [command, path, rest @ ..] if command == "xbox-stages" => {
            xbox_stages(Path::new(path), rest)
        }
        [command, path, rest @ ..] if command == "run" => run(Path::new(path), rest),
        [command, rest @ ..] if command == "session" => session(rest),
        _ => usage(),
    }
}

fn usage() -> ExitCode {
    eprintln!(
        "usage: arcane hello\n       \
         arcane selftest\n       \
         arcane inspect <elf>\n       \
         arcane xbox <dump-folder-or-image>\n       \
         arcane xbox-map <dump-folder-or-image> [--execute <n>] [--allow-shared-wx]\n       \
         arcane xbox-load <dump-folder-or-image> [--execute <n>] [--allow-unsupported-relocations]\n       \
         [--base <hex>] [--probe-unresolved]\n       \
         arcane xbox-stages <dump-folder-or-image>\n       \
         arcane run <elf> [--root <game-root>] [--frames <n>]\n       \
         arcane session   (reads Initialize from stdin; paths come from it)"
    );
    ExitCode::from(2)
}

fn engine_info() -> EngineInfo {
    EngineInfo {
        name: "ARCANE".to_owned(),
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
            eprintln!("ARCANE: {error}");
            ExitCode::FAILURE
        }
    }
}

fn xbox(path: &Path) -> ExitCode {
    match arcane_xbox::inspect(path) {
        Ok(inspection) => {
            print!("{}", inspection.render());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!(
                "ARCANE: {}: {error}",
                arcane_xbox::clean(&path.display().to_string())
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
    let mut map_options = arcane_xbox::mapper::MapOptions::default();
    let mut index = 0;
    while index < options.len() {
        match options[index].as_str() {
            "--execute" => {
                index += 1;
                let Some(value) = options.get(index).and_then(|value| value.parse().ok()) else {
                    eprintln!("ARCANE: --execute needs a positive instruction count");
                    return ExitCode::from(2);
                };
                limit = value;
            }
            "--allow-shared-wx" => map_options.allow_shared_wx = true,
            other => {
                eprintln!("ARCANE: unknown option {other}");
                return ExitCode::from(2);
            }
        }
        index += 1;
    }

    let image_path = match locate_title_image(path) {
        Ok(path) => path,
        Err(message) => {
            eprintln!("ARCANE: {message}");
            return ExitCode::FAILURE;
        }
    };
    println!(
        "image: {}",
        arcane_xbox::clean(&image_path.display().to_string())
    );
    let mut image = match arcane_xbox::map_image(&image_path, map_options) {
        Ok(image) => image,
        Err(error) => {
            eprintln!("ARCANE: {error}");
            return ExitCode::FAILURE;
        }
    };
    print!("{}", image.report());

    let mut gdk = arcane_xbox::gdk::Gdk::new(0, arcane_xbox::gdk::HEAP_GUEST_BASE, 8 * 1024 * 1024);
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

    if limit == 0 {
        println!("execute: not requested (pass --execute <n> to run the interpreter)");
        return ExitCode::SUCCESS;
    }
    let entry = image.entry();
    if !image.entry_executable() {
        println!("execute: entry 0x{entry:x} is not in an executable guest region");
        return ExitCode::FAILURE;
    }
    let mut interpreter = Interpreter::new().with_instruction_limit(limit);
    match interpreter.execute(&mut image, entry) {
        Ok(run) => {
            println!(
                "execute: entry=0x{:x} rip=0x{:x} rax=0x{:x} instructions={}",
                entry,
                run.state.rip,
                run.state.rax(),
                run.instructions
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            println!("execute: stopped at entry=0x{entry:x}: {error}");
            ExitCode::SUCCESS
        }
    }
}

fn print_gdk_heap(dispatch: &arcane_xbox::dispatch::XboxDispatch) {
    if let Ok(gdk) = dispatch.gdk().lock() {
        let stats = gdk.heap_stats();
        println!(
            "gdk heap: used={} free={} largest_free={} fragments={} peak={} requests={} failures={}",
            stats.used,
            stats.free,
            stats.largest_free,
            stats.free_fragments,
            stats.peak_used,
            stats.allocation_requests,
            stats.allocation_failures
        );
    }
}

/// Loads the title through the unified guest space: sections, relocations, imports and TLS.
///
/// This is the loader path the runtime uses; `xbox-map` remains the mapping-only view.
fn xbox_load(path: &Path, options: &[String]) -> ExitCode {
    let mut limit = 0_u64;
    let mut load_options = arcane_xbox::loader::LoadOptions::default();
    let mut index = 0;
    while index < options.len() {
        match options[index].as_str() {
            "--execute" => {
                index += 1;
                let Some(value) = options.get(index).and_then(|value| value.parse().ok()) else {
                    eprintln!("ARCANE: --execute needs a positive instruction count");
                    return ExitCode::from(2);
                };
                limit = value;
            }
            "--allow-unsupported-relocations" => load_options.allow_unsupported_relocations = true,
            "--probe-unresolved" => load_options.probe_unresolved = true,
            "--base" => {
                index += 1;
                let Some(value) = options
                    .get(index)
                    .and_then(|value| u64::from_str_radix(value.trim_start_matches("0x"), 16).ok())
                else {
                    eprintln!("ARCANE: --base needs a hexadecimal guest base");
                    return ExitCode::from(2);
                };
                load_options.image_base = Some(value);
            }
            other => {
                eprintln!("ARCANE: unknown option {other}");
                return ExitCode::from(2);
            }
        }
        index += 1;
    }
    let image_path = match locate_title_image(path) {
        Ok(path) => path,
        Err(message) => {
            eprintln!("ARCANE: {message}");
            return ExitCode::FAILURE;
        }
    };
    println!(
        "image: {}",
        arcane_xbox::clean(&image_path.display().to_string())
    );
    let mut loaded = match arcane_xbox::loader::load_path(&image_path, load_options) {
        Ok(loaded) => loaded,
        Err(error) => {
            println!("load failed: {error}");
            return ExitCode::FAILURE;
        }
    };
    print!("{}", loaded.render());
    if let Some(diagnostics) = loaded.diagnostics() {
        println!(
            "memory: reserved={} committed={} writable={} regions={} free={} largest_free={} fragmentation={}.{:02}%",
            diagnostics.memory.reserved_bytes,
            diagnostics.memory.committed_bytes,
            diagnostics.memory.writable_bytes,
            diagnostics.regions,
            diagnostics.free_bytes,
            diagnostics.largest_free,
            diagnostics.fragmentation_basis_points / 100,
            diagnostics.fragmentation_basis_points % 100
        );
    }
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
    // The heap is the one the loader reserved inside this image's guest space, not a second arena.
    let mut gdk = arcane_xbox::gdk::Gdk::new(
        0,
        loaded.heap.start,
        usize::try_from(loaded.heap.len).unwrap_or(usize::MAX),
    );
    gdk.set_command_line(image_path.display().to_string());
    let mut dispatch = arcane_xbox::dispatch::XboxDispatch::new(gdk);
    let mut interpreter = Interpreter::new()
        .with_instruction_limit(limit)
        .with_stack_top(stack)
        .with_gs_base(loaded.teb);
    let installed = dispatch.install(&loaded, &mut interpreter);
    print!("{}", installed.render());
    if !loaded.startable() && !load_options.probe_unresolved {
        println!(
            "execute: image is not startable (entry_executable={}, imports_resolved={})",
            loaded.entry_executable(),
            loaded.imports.all_resolved()
        );
        return ExitCode::FAILURE;
    }
    if let Some(tls) = &loaded.tls {
        println!("tls: {} callback(s) installed", tls.callbacks.len());
    }
    let mut callback_failed = false;
    match loaded.run_tls_callbacks(&mut interpreter, stack) {
        Ok(runs) => {
            for run in runs {
                println!(
                    "tls callback: 0x{:x} rax=0x{:x} instructions={}",
                    run.address, run.rax, run.instructions
                );
            }
        }
        Err(error) => {
            println!("tls callbacks: {error}");
            callback_failed = true;
        }
    }
    if callback_failed && !load_options.probe_unresolved {
        return ExitCode::FAILURE;
    }
    match interpreter.execute(&mut loaded, entry) {
        Ok(run) => {
            println!(
                "execute: entry=0x{:x} rip=0x{:x} rax=0x{:x} instructions={}",
                entry,
                run.state.rip,
                run.state.rax(),
                run.instructions
            );
            for call in dispatch.calls() {
                let reason = call.status.reason().unwrap_or("");
                println!(
                    "gdk: {}!{} -> {}{}",
                    call.module,
                    call.function,
                    call.status.label(),
                    if reason.is_empty() {
                        String::new()
                    } else {
                        format!(" ({reason})")
                    }
                );
            }
            print_gdk_heap(&dispatch);
            ExitCode::SUCCESS
        }
        Err(error) => {
            println!("execute: stopped at entry=0x{entry:x}: {error}");
            for call in dispatch.calls() {
                let reason = call.status.reason().unwrap_or("");
                println!(
                    "gdk: {}!{} -> {}{}",
                    call.module,
                    call.function,
                    call.status.label(),
                    if reason.is_empty() {
                        String::new()
                    } else {
                        format!(" ({reason})")
                    }
                );
            }
            print_gdk_heap(&dispatch);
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
            arcane_xbox::clean(&path.display().to_string())
        )
    })
}

/// A staged, read-only compatibility report. Each stage has its own result; a passing early stage
/// never implies a later one passed. No guest instructions run here.
fn xbox_stages(path: &Path, _options: &[String]) -> ExitCode {
    let image_path = match locate_title_image(path) {
        Ok(path) => path,
        Err(message) => {
            eprintln!("ARCANE: {message}");
            return ExitCode::FAILURE;
        }
    };
    println!(
        "image: {}",
        arcane_xbox::clean(&image_path.display().to_string())
    );
    let loaded = match arcane_xbox::loader::load_path(&image_path, Default::default()) {
        Ok(loaded) => loaded,
        Err(error) => {
            println!("A PARSE: BLOCKED — {error}");
            for stage in [
                "B MAP", "C RELOC", "D IAT", "E TLS", "F ENTRY", "G GDK", "H GFX", "I ASSET",
                "J RENDER",
            ] {
                println!("{stage}: NOT RUN — earlier stage failed");
            }
            return ExitCode::FAILURE;
        }
    };

    println!(
        "A PARSE: READY — PE32+ accepted, {} section(s)",
        loaded.sections.len()
    );
    println!(
        "B MAP: READY — base 0x{:x}, image 0x{:x}, {} mapped section byte(s)",
        loaded.image_base, loaded.image_size, loaded.mapped_bytes
    );
    let relocations = &loaded.relocations;
    println!(
        "C RELOC: {} — {} applied ({} HIGHLOW, {} DIR64), delta {:+}, {} unsupported",
        if relocations.all_supported() {
            "READY"
        } else {
            "PARTIAL"
        },
        relocations.applied(),
        relocations.highlow,
        relocations.dir64,
        relocations.delta,
        relocations.unsupported.len()
    );
    println!(
        "D IAT: {} — {} bound, {} unresolved across {} module(s)",
        if loaded.imports.all_resolved() {
            "READY"
        } else {
            "PARTIAL"
        },
        loaded.imports.bound,
        loaded.imports.unresolved,
        loaded.imports.modules.len()
    );
    if let Some(tls) = &loaded.tls {
        let slots = loaded.read_guest_u64(loaded.teb + 0x58).unwrap_or(0);
        let block = if slots == 0 {
            0
        } else {
            loaded
                .read_guest_u64(slots + u64::from(tls.index) * 8)
                .unwrap_or(0)
        };
        println!(
            "E TLS: {} — index {} at 0x{:x}, {} byte template, {} callback(s), TEB slot block 0x{:x}",
            if block != 0 { "PARTIAL" } else { "BLOCKED" },
            tls.index,
            tls.index_slot,
            tls.template_len,
            tls.callbacks.len(),
            block
        );
    } else {
        println!("E TLS: NOT PRESENT — the image has no TLS directory");
    }
    println!(
        "F ENTRY: {} — entry 0x{:x}, executable={}, imports_resolved={}; this command does not execute",
        if loaded.startable() { "READY" } else { "BLOCKED" },
        loaded.entry,
        loaded.entry_executable(),
        loaded.imports.all_resolved()
    );
    let gdk = arcane_xbox::gdk::Gdk::new(
        0,
        loaded.heap.start,
        usize::try_from(loaded.heap.len).unwrap_or(usize::MAX),
    );
    let mut dispatch = arcane_xbox::dispatch::XboxDispatch::new(gdk);
    let installed = dispatch.install(&loaded, &mut Interpreter::new());
    println!(
        "G GDK: {} — {} host handler(s), {} import(s) without a provider",
        if installed.skipped == 0 {
            "PARTIAL"
        } else {
            "BLOCKED"
        },
        installed.registered,
        installed.skipped
    );
    let d3d_imports = loaded
        .imports
        .symbols
        .iter()
        .filter(|symbol| arcane_xbox::gdk::normalize_module(&symbol.module) == "d3d12_xs")
        .count();
    println!(
        "H GFX: BLOCKED — {d3d_imports} d3d12_xs import(s); no device exists and Metal device creation is not wired"
    );
    let packages = std::fs::read_dir(image_path.parent().unwrap_or(Path::new(".")))
        .map(|entries| {
            entries
                .flatten()
                .filter(|entry| {
                    entry
                        .path()
                        .extension()
                        .and_then(|extension| extension.to_str())
                        .is_some_and(|extension| extension.eq_ignore_ascii_case("rpf"))
                })
                .count()
        })
        .unwrap_or(0);
    println!("I ASSET: NOT RUN — {packages} top-level RPF package(s); streaming is a separate read-only pipeline");
    println!("J RENDER: BLOCKED — depends on H (graphics device) and a sustained guest run");
    println!(
        "verdict: execution has not reached game startup; earliest full-boot blockers are D ({} unresolved imports) and G/H",
        loaded.imports.unresolved
    );
    ExitCode::SUCCESS
}

fn inspect(path: &Path) -> ExitCode {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("ARCANE: cannot read {}: {error}", path.display());
            return ExitCode::FAILURE;
        }
    };
    let bytes = if elvora_self::is_container(&bytes) {
        match elvora_self::unwrap(&bytes) {
            Ok(bytes) => bytes,
            Err(error) => {
                eprintln!("ARCANE: {}: {error}", path.display());
                return ExitCode::FAILURE;
            }
        }
    } else {
        bytes
    };
    let info = match ElfInfo::parse(&bytes) {
        Ok(info) => info,
        Err(error) => {
            eprintln!("ARCANE: {}: {error}", path.display());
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
        eprintln!("ARCANE: session takes no arguments; the launcher supplies paths");
        return ExitCode::from(2);
    }
    let info = engine_info();
    let hello = Hello::new(info.clone());
    if let Err(error) = write_message(&hello) {
        eprintln!("ARCANE: {error}");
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
        eprintln!("ARCANE: cannot read initialize: {error}");
        return ExitCode::FAILURE;
    }
    let initialize: Initialize = match decode_line(&line) {
        Ok(initialize) => initialize,
        Err(error) => {
            let _ = write_message(&Fault {
                code: "invalid_initialize".to_owned(),
                message: error.to_string(),
            });
            eprintln!("ARCANE: invalid initialize: {error}");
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
            eprintln!("ARCANE: {error}");
            return ExitCode::FAILURE;
        }
    };
    if let Err(error) = write_message(&ready) {
        eprintln!("ARCANE: {error}");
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
        eprintln!("ARCANE: {error}");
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
        eprintln!("ARCANE: {error}");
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
        eprintln!("ARCANE: {error}");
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
                    eprintln!("ARCANE: --root needs a directory");
                    return ExitCode::from(2);
                };
                root = PathBuf::from(value);
            }
            "--frames" => {
                index += 1;
                let Some(value) = options.get(index).and_then(|value| value.parse().ok()) else {
                    eprintln!("ARCANE: --frames needs a number");
                    return ExitCode::from(2);
                };
                frames = value;
            }
            other => {
                eprintln!("ARCANE: unknown option {other}");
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
            eprintln!("ARCANE: {error}");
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
            eprintln!("ARCANE: {error}");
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
    let folder =
        std::env::temp_dir().join(format!("ARCANE-selftest-{}-{stamp}", std::process::id()));
    if let Err(error) = std::fs::create_dir_all(folder.join("game")) {
        eprintln!("ARCANE: cannot create selftest folder: {error}");
        return ExitCode::FAILURE;
    }
    let image = folder.join("game/eboot.elf");
    if let Err(error) = std::fs::write(&image, tiny_fixture()) {
        eprintln!("ARCANE: cannot write selftest image: {error}");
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
