//! `arcane victory`: read-only reports from the separate `victory-bridge`
//! process, and a static cross-check of their imports against Elvora's
//! provider tables.
//!
//! Nothing here links VIctory code. The bridge is a GPL-3.0-or-later program
//! run as a child process; this module only reads its JSON. The cross-check is
//! a table lookup, not an IAT bind: it says which exports Elvora's GDK and
//! Windows layers implement for a module, and never claims an image is
//! startable.

use arcane_victory::{Bridge, BridgeError, BridgeInfo, PeReport, RuntimeReport, SymbolRef};
use arcane_xbox::loader::LoadedXbox;
use serde::Serialize;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

const DEFAULT_TIMEOUT_SECONDS: u64 = 30;
/// A timeout beyond a day is a typo, not a request. The cap also keeps the
/// deadline representable on every platform.
const MAX_TIMEOUT_SECONDS: u64 = 86_400;

pub fn run(arguments: &[String]) -> ExitCode {
    let options = match Options::parse(arguments) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("ARCANE: {message}");
            return ExitCode::from(2);
        }
    };
    let bridge = match Bridge::discover(options.bridge.as_deref()) {
        Ok(bridge) => bridge.with_timeout(Duration::from_secs(options.timeout_seconds)),
        Err(error) => {
            eprintln!("ARCANE: {error}");
            return ExitCode::FAILURE;
        }
    };

    // Every command verifies identity and licence first. A binary that speaks
    // the protocol but is not the GPL-3.0-or-later bridge is not used.
    let info = match bridge.info() {
        Ok(info) => info,
        Err(error) => {
            eprintln!("ARCANE: {error}");
            return ExitCode::FAILURE;
        }
    };

    match options.kind.as_str() {
        "info" => {
            if options.json {
                let body = InfoBody {
                    licence: info.licence.clone(),
                    upstream: info.upstream.clone(),
                    program: info.program.display().to_string(),
                };
                if print_report("info", &info, &body, None).is_err() {
                    return ExitCode::FAILURE;
                }
            } else {
                print!("{}", render_info(&info));
            }
            ExitCode::SUCCESS
        }
        "pe" => {
            let Some(path) = options.path.as_deref() else {
                eprintln!("ARCANE: pe needs a file");
                return ExitCode::from(2);
            };
            let report = match bridge.pe(path) {
                Ok(report) => report,
                Err(error) => return fail(error),
            };
            let providers = options.check_providers.then(|| check_providers(&report));
            if options.json {
                if print_report("pe", &info, &report, providers.as_ref()).is_err() {
                    return ExitCode::FAILURE;
                }
            } else {
                print!("{}", render_pe(&report, &info));
                if let Some(providers) = &providers {
                    print!("{}", render_providers(providers));
                }
            }
            ExitCode::SUCCESS
        }
        "runtime" => {
            let Some(path) = options.path.as_deref() else {
                eprintln!("ARCANE: runtime needs a file");
                return ExitCode::from(2);
            };
            let report = match bridge.runtime(path) {
                Ok(report) => report,
                Err(error) => return fail(error),
            };
            if options.json {
                if print_report("runtime", &info, &report, None).is_err() {
                    return ExitCode::FAILURE;
                }
            } else {
                print!("{}", render_runtime(&report, &info));
            }
            ExitCode::SUCCESS
        }
        "implib" => {
            let Some(path) = options.path.as_deref() else {
                eprintln!("ARCANE: implib needs a file");
                return ExitCode::from(2);
            };
            let report = match bridge.import_library(path) {
                Ok(report) => report,
                Err(error) => return fail(error),
            };
            if options.json {
                if print_report("implib", &info, &report, None).is_err() {
                    return ExitCode::FAILURE;
                }
            } else {
                print!("{}", render_implib(&report, &info));
            }
            ExitCode::SUCCESS
        }
        "shader" => {
            let Some(path) = options.path.as_deref() else {
                eprintln!("ARCANE: shader needs a file");
                return ExitCode::from(2);
            };
            let report = match bridge.shader(path) {
                Ok(report) => report,
                Err(error) => return fail(error),
            };
            if options.json {
                if print_report("shader", &info, &report, None).is_err() {
                    return ExitCode::FAILURE;
                }
            } else {
                print!("{}", render_shader(&report, &info));
            }
            ExitCode::SUCCESS
        }
        other => {
            eprintln!("ARCANE: unknown victory report '{other}'");
            ExitCode::from(2)
        }
    }
}

/// Queries the separate bridge for build identity and runtime patches. The
/// caller applies them to guest memory; nothing here writes to a file.
pub fn load_runtime(image: &Path) -> Result<RuntimeReport, BridgeError> {
    let bridge = Bridge::discover(None)?;
    bridge.info()?;
    bridge.runtime(image)
}

#[derive(Debug)]
pub struct RuntimeApplication {
    pub label: String,
    pub startup_archive: String,
    pub startup_archive_present: bool,
    pub applied: usize,
    pub total: usize,
}

struct DecodedPatch {
    rva: u32,
    original: Vec<u8>,
    replacement: Vec<u8>,
}

struct RuntimePlan {
    label: String,
    startup_archive: String,
    patches: Vec<DecodedPatch>,
}

/// Validates and decodes every patch before any guest memory is touched. A
/// report that is unrecognised, hashes a different file, or carries a patch
/// that is not present is rejected up front.
fn plan_runtime(report: &RuntimeReport) -> Result<RuntimePlan, String> {
    let Some(build) = &report.build else {
        return Err(
            "the bridge does not recognise this executable as a known build; no runtime patches are available"
                .to_owned(),
        );
    };
    if !build.blake3.eq_ignore_ascii_case(&report.input.blake3) {
        return Err("the bridge's build hash does not match the input it read".to_owned());
    }
    let mut patches = Vec::with_capacity(build.patches.len());
    for patch in &build.patches {
        if !patch.present {
            return Err(format!(
                "watchdog patch at RVA 0x{:x} is not present in the input file",
                patch.rva
            ));
        }
        let original = decode_hex(&patch.original)?;
        let replacement = decode_hex(&patch.replacement)?;
        if original.is_empty() || original.len() != replacement.len() {
            return Err(format!(
                "watchdog patch at RVA 0x{:x} has invalid byte lengths",
                patch.rva
            ));
        }
        patches.push(DecodedPatch {
            rva: patch.rva,
            original,
            replacement,
        });
    }
    Ok(RuntimePlan {
        label: build.label.clone(),
        startup_archive: build.startup_archive.clone(),
        patches,
    })
}

/// The retail dump keeps the executable at the package root and its data under
/// `Game/`; accept both layouts rather than assuming a working directory.
fn startup_archive_present(image: &Path, name: &str) -> bool {
    image.parent().is_some_and(|dir| {
        [dir.join(name), dir.join("Game").join(name)]
            .iter()
            .any(|candidate| candidate.is_file())
    })
}

/// Applies a known build's watchdog patches to the mapped guest image. Every
/// site is checked against the expected original bytes first, so a mismatched
/// build fails instead of rewriting unrelated code.
pub fn apply_runtime(
    loaded: &LoadedXbox,
    report: &RuntimeReport,
    image: &Path,
) -> Result<RuntimeApplication, String> {
    let plan = plan_runtime(report)?;
    for patch in &plan.patches {
        let Some(address) = loaded.image_base.checked_add(u64::from(patch.rva)) else {
            return Err(format!("watchdog patch RVA 0x{:x} overflows", patch.rva));
        };
        let length = u64::try_from(patch.original.len())
            .map_err(|_| format!("watchdog patch at RVA 0x{:x} is too large", patch.rva))?;
        let image_end = loaded.image_base.saturating_add(loaded.image_size);
        if address < loaded.image_base || address.saturating_add(length) > image_end {
            return Err(format!(
                "watchdog patch at RVA 0x{:x} is outside the mapped image",
                patch.rva
            ));
        }
        let Some(found) = loaded.read_guest(address, patch.original.len()) else {
            return Err(format!(
                "watchdog patch at RVA 0x{:x} is outside the mapped image",
                patch.rva
            ));
        };
        if found != patch.original {
            return Err(format!(
                "watchdog patch at RVA 0x{:x} does not match the build's expected bytes; refusing to patch",
                patch.rva
            ));
        }
        if loaded.patch_guest(address, &patch.replacement).is_none() {
            return Err(format!(
                "watchdog patch at RVA 0x{:x} could not be written, or its original protection could not be restored",
                patch.rva
            ));
        }
    }
    Ok(RuntimeApplication {
        startup_archive_present: startup_archive_present(image, &plan.startup_archive),
        startup_archive: plan.startup_archive,
        label: plan.label,
        applied: plan.patches.len(),
        total: plan.patches.len(),
    })
}

fn decode_hex(text: &str) -> Result<Vec<u8>, String> {
    if !text.len().is_multiple_of(2) {
        return Err(format!("hex string has an odd length: {text}"));
    }
    let mut bytes = Vec::with_capacity(text.len() / 2);
    let raw = text.as_bytes();
    let mut index = 0;
    while index < raw.len() {
        let high = hex_digit(raw[index])?;
        let low = hex_digit(raw[index + 1])?;
        bytes.push((high << 4) | low);
        index += 2;
    }
    Ok(bytes)
}

fn hex_digit(byte: u8) -> Result<u8, String> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => Err(format!("not a hexadecimal digit: {}", char::from(byte))),
    }
}

fn print_json<T: Serialize>(value: &T) -> Result<(), ()> {
    match serde_json::to_string_pretty(value) {
        Ok(text) => {
            println!("{text}");
            Ok(())
        }
        Err(error) => {
            eprintln!("ARCANE: cannot encode the report: {error}");
            Err(())
        }
    }
}

fn fail(error: BridgeError) -> ExitCode {
    eprintln!("ARCANE: {error}");
    ExitCode::FAILURE
}

struct Options {
    kind: String,
    path: Option<PathBuf>,
    json: bool,
    bridge: Option<PathBuf>,
    timeout_seconds: u64,
    check_providers: bool,
}

impl Options {
    fn parse(arguments: &[String]) -> Result<Self, String> {
        let mut kind = None;
        let mut path = None;
        let mut json = false;
        let mut bridge = None;
        let mut timeout_seconds = DEFAULT_TIMEOUT_SECONDS;
        let mut check_providers = false;
        let mut index = 0;
        while index < arguments.len() {
            match arguments[index].as_str() {
                "--json" => json = true,
                "--check-providers" => check_providers = true,
                "--timeout" => {
                    index += 1;
                    let Some(value) = arguments.get(index) else {
                        return Err("--timeout needs a number of seconds".to_owned());
                    };
                    timeout_seconds = value
                        .parse()
                        .map_err(|_| format!("--timeout '{value}' is not a number of seconds"))?;
                    if timeout_seconds == 0 || timeout_seconds > MAX_TIMEOUT_SECONDS {
                        return Err(format!(
                            "--timeout must be between 1 and {MAX_TIMEOUT_SECONDS} seconds"
                        ));
                    }
                }
                "--bridge" => {
                    index += 1;
                    let Some(value) = arguments.get(index) else {
                        return Err("--bridge needs a path".to_owned());
                    };
                    bridge = Some(PathBuf::from(value));
                }
                flag if flag.starts_with('-') => {
                    return Err(format!("unknown option '{flag}'"));
                }
                value => {
                    if kind.is_none() {
                        kind = Some(value.to_owned());
                    } else if path.is_none() {
                        path = Some(PathBuf::from(value));
                    } else {
                        return Err(format!("unexpected third argument '{value}'"));
                    }
                }
            }
            index += 1;
        }
        let Some(kind) = kind else {
            return Err(
                "expected info, pe, implib, shader or runtime; run `arcane` for usage".to_owned(),
            );
        };
        if !matches!(
            kind.as_str(),
            "info" | "pe" | "implib" | "shader" | "runtime"
        ) {
            return Err(format!(
                "unknown victory report '{kind}'; expected info, pe, implib, shader or runtime"
            ));
        }
        if kind == "info" {
            if path.is_some() {
                return Err("info takes no file".to_owned());
            }
            if check_providers {
                return Err("--check-providers is only meaningful for pe".to_owned());
            }
        } else if path.is_none() {
            return Err(format!("{kind} needs a file"));
        }
        if check_providers && kind != "pe" {
            return Err("--check-providers is only meaningful for pe".to_owned());
        }
        Ok(Self {
            kind,
            path,
            json,
            bridge,
            timeout_seconds,
            check_providers,
        })
    }
}

#[derive(Serialize)]
struct InfoBody {
    licence: String,
    upstream: String,
    program: String,
}

/// One shape for every `--json` command, so a script parses `info`, `pe`,
/// `implib`, `shader` and `runtime` the same way. The bridge's envelope
/// (`protocol`, `tool`, `tool_version`, `command`) is validated and stripped by
/// the client, so `report` is the body only; `providers` appears only with
/// `--check-providers`.
#[derive(Serialize)]
struct JsonEnvelope<'a, T: Serialize> {
    protocol: u32,
    tool: &'static str,
    command: &'a str,
    tool_version: &'a str,
    report: &'a T,
    #[serde(skip_serializing_if = "Option::is_none")]
    providers: Option<&'a ProviderReport>,
}

fn print_report<T: Serialize>(
    command: &str,
    info: &BridgeInfo,
    report: &T,
    providers: Option<&ProviderReport>,
) -> Result<(), ()> {
    print_json(&JsonEnvelope {
        protocol: arcane_victory::PROTOCOL,
        tool: arcane_victory::TOOL,
        command,
        tool_version: &info.tool_version,
        report,
        providers,
    })
}

fn header(out: &mut String, info: &BridgeInfo) {
    let _ = writeln!(
        out,
        "victory-bridge {} ({}; {})",
        info.tool_version, info.licence, info.upstream
    );
}

fn render_info(info: &BridgeInfo) -> String {
    let mut out = String::new();
    header(&mut out, info);
    let _ = writeln!(out, "program: {}", info.program.display());
    let _ = writeln!(
        out,
        "boundary: separate process; ARCANE links no VIctory code and reads only its JSON"
    );
    let _ = writeln!(
        out,
        "source: elvora-launcher/third_party/victory-macos (GPL-3.0-or-later; integrity in ELVORA-PROVENANCE.md)"
    );
    out
}

fn render_runtime(report: &RuntimeReport, info: &BridgeInfo) -> String {
    let mut out = String::new();
    header(&mut out, info);
    let _ = writeln!(
        out,
        "input: {} ({} bytes, blake3 {})",
        report.input.path, report.input.bytes, report.input.blake3
    );
    match &report.build {
        Some(build) => {
            let _ = writeln!(out, "build: {} (blake3 {})", build.label, build.blake3);
            let _ = writeln!(out, "startup archive: {}", build.startup_archive);
            let _ = writeln!(out, "watchdog patches: {}", build.patches.len());
            for patch in &build.patches {
                let _ = writeln!(
                    out,
                    "  0x{:x}: {} -> {} ({})",
                    patch.rva,
                    patch.original,
                    patch.replacement,
                    if patch.present { "present" } else { "MISSING" }
                );
            }
        }
        None => {
            let _ = writeln!(out, "build: not a build VIctory recognises by BLAKE3");
        }
    }
    out
}

fn render_pe(report: &PeReport, info: &BridgeInfo) -> String {
    let mut out = String::new();
    header(&mut out, info);
    let image = &report.image;
    let _ = writeln!(
        out,
        "input: {} ({} bytes, blake3 {})",
        report.input.path, report.input.bytes, report.input.blake3
    );
    let _ = writeln!(
        out,
        "image: PE32+ {} {}, {}, base 0x{:x}, image 0x{:x}, entry RVA 0x{:x} (VA 0x{:x})",
        image.machine_name,
        image.subsystem_name,
        if image.is_dll { "DLL" } else { "executable" },
        image.image_base,
        image.size_of_image,
        image.entry_rva,
        image.image_base.wrapping_add(u64::from(image.entry_rva))
    );
    match &report.known_build {
        Some(label) => {
            let _ = writeln!(
                out,
                "build: {label} (recognised by the file's BLAKE3; no patch is applied)"
            );
        }
        None => {
            let _ = writeln!(out, "build: not a build victory-game recognises by BLAKE3");
        }
    }
    let _ = writeln!(
        out,
        "sections: {} ({} section virtual byte(s))",
        image.sections.len(),
        image.section_bytes()
    );
    let delayed: usize = image
        .delay_imports
        .iter()
        .map(|module| module.symbols.len())
        .sum();
    let _ = writeln!(
        out,
        "imports: {} in {} module(s); delay-loaded: {} in {} module(s)",
        image.import_count,
        image.import_module_count,
        delayed,
        image.delay_imports.len()
    );
    let _ = writeln!(out, "exports: {}", image.exports.len());
    match &image.tls {
        Some(tls) => {
            let callbacks: Vec<String> = tls
                .callback_rvas
                .iter()
                .map(|rva| format!("0x{rva:x}"))
                .collect();
            let _ = writeln!(
                out,
                "tls: {} callback(s) [{}] (directory 0x{:x})",
                tls.callback_rvas.len(),
                callbacks.join(", "),
                tls.directory_rva
            );
        }
        None => {
            let _ = writeln!(out, "tls: no TLS directory");
        }
    }
    match &image.codeview {
        Some(codeview) => {
            let _ = writeln!(
                out,
                "codeview: {} ({})",
                codeview.pdb_path, codeview.symbol_key
            );
        }
        None => {
            let _ = writeln!(out, "codeview: no CodeView record");
        }
    }
    let _ = writeln!(
        out,
        "tables: relocations {}, exception table {}, load config {}",
        yes_no(image.has_relocations),
        yes_no(image.has_exception_table),
        yes_no(image.has_load_config)
    );

    let mut modules: Vec<(&str, usize)> = image
        .imports
        .iter()
        .map(|module| (module.dll.as_str(), module.symbols.len()))
        .collect();
    modules.sort_by(|left, right| {
        right.1.cmp(&left.1).then_with(|| {
            left.0
                .to_ascii_lowercase()
                .cmp(&right.0.to_ascii_lowercase())
        })
    });
    if !modules.is_empty() {
        let _ = writeln!(out, "modules:");
        const SHOWN: usize = 24;
        for (module, count) in modules.iter().take(SHOWN) {
            let _ = writeln!(out, "  {module} ({count})");
        }
        if modules.len() > SHOWN {
            let _ = writeln!(
                out,
                "  ... and {} more module(s) (use --json for the full report)",
                modules.len() - SHOWN
            );
        }
    }
    let _ = writeln!(
        out,
        "note: this is a static read of the file; no executable code runs"
    );
    out
}

fn yes_no(value: bool) -> &'static str {
    if value {
        "yes"
    } else {
        "no"
    }
}

fn render_implib(report: &arcane_victory::ImplibReport, info: &BridgeInfo) -> String {
    let mut out = String::new();
    header(&mut out, info);
    let _ = writeln!(
        out,
        "input: {} ({} bytes, blake3 {})",
        report.input.path, report.input.bytes, report.input.blake3
    );
    let library = &report.library;
    let _ = writeln!(
        out,
        "imports: {} in {} DLL(s); {} other archive member(s)",
        library.total_imports,
        library.dlls.len(),
        library.other_members
    );
    const SHOWN: usize = 40;
    for dll in library.dlls.iter().take(SHOWN) {
        let _ = writeln!(
            out,
            "  {}: {} ({} code, {} data, {} const)",
            dll.dll, dll.symbols, dll.code, dll.data, dll.konst
        );
    }
    if library.dlls.len() > SHOWN {
        let _ = writeln!(out, "  ... and {} more DLL(s)", library.dlls.len() - SHOWN);
    }
    out
}

fn render_shader(report: &arcane_victory::ShaderReport, info: &BridgeInfo) -> String {
    let mut out = String::new();
    header(&mut out, info);
    let _ = writeln!(
        out,
        "input: {} ({} bytes, blake3 {})",
        report.input.path, report.input.bytes, report.input.blake3
    );
    match &report.sgd5 {
        Some(sgd5) => {
            let _ = writeln!(out, "sgd5: {} database(s)", sgd5.databases.len());
            for (index, database) in sgd5.databases.iter().enumerate() {
                let stages: Vec<String> = database
                    .stages
                    .iter()
                    .map(|stage| format!("{}={}", stage.stage, stage.shaders))
                    .collect();
                let shaders: usize = database.stages.iter().map(|stage| stage.shaders).sum();
                let effects = database.effects.len();
                let _ = writeln!(
                    out,
                    "  #{index} [0x{:x}..0x{:x}) {}",
                    database.start,
                    database.end,
                    stages.join(" ")
                );
                let _ = writeln!(
                    out,
                    "     shaders {shaders} ({} listed, {} omitted); effects {effects} ({} omitted)",
                    database.shaders.len(),
                    database.shaders_omitted,
                    database.effects_omitted
                );
                const NAMES: usize = 8;
                if effects > 0 {
                    let names: Vec<&str> = database
                        .effects
                        .iter()
                        .take(NAMES)
                        .map(|effect| effect.name.as_str())
                        .collect();
                    let suffix = if effects > names.len() {
                        format!(", ... ({} more)", effects - names.len())
                    } else {
                        String::new()
                    };
                    let _ = writeln!(out, "     effects: {}{suffix}", names.join(", "));
                }
            }
        }
        None => {
            let _ = writeln!(out, "sgd5: no SGD5 database");
        }
    }
    match &report.shader_pack {
        Some(pack) => {
            let _ = writeln!(
                out,
                "shader pack: driver \"{}\", compiler \"{}\", fingerprint 0x{:x}",
                pack.driver, pack.compiler, pack.fingerprint
            );
            let _ = writeln!(
                out,
                "  graphics {} ({} listed, {} omitted); compute {} ({} listed, {} omitted)",
                pack.graphics.len() + pack.graphics_omitted,
                pack.graphics.len(),
                pack.graphics_omitted,
                pack.compute.len() + pack.compute_omitted,
                pack.compute.len(),
                pack.compute_omitted
            );
        }
        None => match &report.pack_error {
            Some(error) => {
                let _ = writeln!(
                    out,
                    "shader pack: a candidate was found but did not parse — {error}"
                );
            }
            None => {
                let _ = writeln!(out, "shader pack: none found");
            }
        },
    }
    let _ = writeln!(
        out,
        "note: metadata only; no shader program is unpacked or written"
    );
    out
}

// ---------------------------------------------------------------------------
// Provider cross-check
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct ProviderModule {
    pub module: String,
    pub total: usize,
    pub bound: usize,
    pub partial: usize,
    pub unresolved: usize,
    pub missing_module: usize,
    /// How many of `total` came from the delay-load table.
    pub delay: usize,
    /// Of `delay`, how many have a provider but no delay-load binding.
    pub delay_unbound: usize,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ProviderReport {
    pub total: usize,
    pub bound: usize,
    pub partial: usize,
    pub unresolved: usize,
    pub missing_module: usize,
    /// Imports whose provider exists but which ARCANE cannot bind yet because
    /// it implements no delay-load binding at all.
    pub delay_unbound: usize,
    pub modules: Vec<ProviderModule>,
    /// The unresolved and missing-module imports, by module and symbol, for a
    /// caller that wants the exact list rather than the counts.
    pub missing: Vec<ProviderIssue>,
    /// Imports with a real but deliberately narrow handler.
    pub limited: Vec<ProviderIssue>,
    /// Delay-load imports with a provider that no binding path reaches yet.
    pub delayed: Vec<ProviderIssue>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProviderIssue {
    pub module: String,
    pub symbol: String,
    pub status: &'static str,
    pub reason: String,
    /// True when the import came from the delay-load table.
    pub delay: bool,
}

enum Status {
    Bound,
    Partial(&'static str),
    Unresolved(String),
    MissingModule,
}

/// Classifies one import against Elvora's static tables. This is not a bind:
/// no guest memory is touched and no stub is installed.
fn classify(module: &str, symbol: &SymbolRef) -> Status {
    let normalized = arcane_xbox::gdk::normalize_module(module);
    if symbol.name.is_none() && symbol.ordinal.is_none() {
        return Status::Unresolved("neither a name nor an ordinal was read".to_owned());
    }
    if !arcane_xbox::gdk::is_gdk_module(&normalized) {
        return Status::MissingModule;
    }
    let name = match (&symbol.name, symbol.ordinal) {
        (Some(name), _) => name.clone(),
        (None, Some(ordinal)) => match arcane_xbox::gdk::ordinal_export(&normalized, ordinal) {
            Some(name) => name.to_owned(),
            None => {
                return Status::Unresolved(format!(
                    "ordinal #{ordinal} has no identity in Elvora's table"
                ));
            }
        },
        (None, None) => {
            return Status::Unresolved("neither a name nor an ordinal was read".to_owned());
        }
    };
    match arcane_xbox::gdk::resolve_export(&normalized, &name) {
        Ok(()) => Status::Bound,
        Err(reason) => match arcane_xbox::gdk::partial_export(&normalized, &name) {
            Some(limitation) => Status::Partial(limitation),
            None => Status::Unresolved(reason),
        },
    }
}

/// Classifies every import, including the delay-load table. Delay imports are
/// part of the image's import surface; a delay-loaded DLL still has to be
/// resolvable before its first call, so leaving them out would understate the
/// work.
fn check_providers(report: &PeReport) -> ProviderReport {
    let mut summary = ProviderReport::default();
    let mut modules: BTreeMap<String, ProviderModule> = BTreeMap::new();
    let image = &report.image;
    for (module, delay) in image
        .imports
        .iter()
        .map(|module| (module, false))
        .chain(image.delay_imports.iter().map(|module| (module, true)))
    {
        let entry = modules
            .entry(module.dll.to_ascii_lowercase())
            .or_insert_with(|| ProviderModule {
                module: module.dll.clone(),
                total: 0,
                bound: 0,
                partial: 0,
                unresolved: 0,
                missing_module: 0,
                delay: 0,
                delay_unbound: 0,
            });
        for entry_symbol in &module.symbols {
            summary.total += 1;
            entry.total += 1;
            if delay {
                entry.delay += 1;
            }
            match classify(&module.dll, &entry_symbol.symbol) {
                // ARCANE has no delay-load binding, so a provider existing in
                // the table is not a capability for these imports. Report them
                // separately instead of counting them as bound.
                Status::Bound if delay => {
                    summary.delay_unbound += 1;
                    entry.delay_unbound += 1;
                    summary.delayed.push(ProviderIssue {
                        module: module.dll.clone(),
                        symbol: entry_symbol.symbol.display(),
                        status: "delay-unbound",
                        reason: "provider exists in the static table, but ARCANE does not implement delay-import binding".to_owned(),
                        delay: true,
                    });
                }
                Status::Partial(limitation) if delay => {
                    summary.delay_unbound += 1;
                    entry.delay_unbound += 1;
                    summary.delayed.push(ProviderIssue {
                        module: module.dll.clone(),
                        symbol: entry_symbol.symbol.display(),
                        status: "delay-unbound",
                        reason: format!(
                            "provider exists for a documented subset ({limitation}), but ARCANE does not implement delay-import binding"
                        ),
                        delay: true,
                    });
                }
                Status::Bound => {
                    summary.bound += 1;
                    entry.bound += 1;
                }
                Status::Partial(limitation) => {
                    summary.partial += 1;
                    entry.partial += 1;
                    summary.limited.push(ProviderIssue {
                        module: module.dll.clone(),
                        symbol: entry_symbol.symbol.display(),
                        status: "partial",
                        reason: limitation.to_owned(),
                        delay,
                    });
                }
                Status::Unresolved(reason) => {
                    summary.unresolved += 1;
                    entry.unresolved += 1;
                    summary.missing.push(ProviderIssue {
                        module: module.dll.clone(),
                        symbol: entry_symbol.symbol.display(),
                        status: "unresolved",
                        reason,
                        delay,
                    });
                }
                Status::MissingModule => {
                    summary.missing_module += 1;
                    entry.missing_module += 1;
                    summary.missing.push(ProviderIssue {
                        module: module.dll.clone(),
                        symbol: entry_symbol.symbol.display(),
                        status: "missing-module",
                        reason: "module is not in Elvora's static GDK/Windows table; a shipped guest DLL may still provide it when support images load".to_owned(),
                        delay,
                    });
                }
            }
        }
    }
    summary.modules = modules.into_values().collect();
    summary.missing.sort_by(by_module_and_symbol);
    summary.limited.sort_by(by_module_and_symbol);
    summary.delayed.sort_by(by_module_and_symbol);
    summary
}

fn by_module_and_symbol(left: &ProviderIssue, right: &ProviderIssue) -> std::cmp::Ordering {
    left.module
        .to_ascii_lowercase()
        .cmp(&right.module.to_ascii_lowercase())
        .then_with(|| {
            left.symbol
                .to_ascii_lowercase()
                .cmp(&right.symbol.to_ascii_lowercase())
        })
}

fn render_providers(summary: &ProviderReport) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "providers (static table lookup, not an IAT bind; delay imports count only as delay-unbound): {} bound, {} partial, {} unresolved, {} missing-module, {} delay-unbound across {} module(s)",
        summary.bound,
        summary.partial,
        summary.unresolved,
        summary.missing_module,
        summary.delay_unbound,
        summary.modules.len()
    );
    if !summary.delayed.is_empty() {
        const SHOWN_DELAYED: usize = 10;
        let _ = writeln!(out, "delay-unbound ({}):", summary.delayed.len());
        for issue in summary.delayed.iter().take(SHOWN_DELAYED) {
            let _ = writeln!(
                out,
                "  {}!{} — {}",
                issue.module, issue.symbol, issue.reason
            );
        }
        if summary.delayed.len() > SHOWN_DELAYED {
            let _ = writeln!(
                out,
                "  ... and {} more",
                summary.delayed.len() - SHOWN_DELAYED
            );
        }
    }
    if !summary.limited.is_empty() {
        const SHOWN_LIMITED: usize = 10;
        let _ = writeln!(out, "partial ({}):", summary.limited.len());
        for issue in summary.limited.iter().take(SHOWN_LIMITED) {
            let _ = writeln!(
                out,
                "  {}!{} — {}",
                issue.module, issue.symbol, issue.reason
            );
        }
        if summary.limited.len() > SHOWN_LIMITED {
            let _ = writeln!(
                out,
                "  ... and {} more",
                summary.limited.len() - SHOWN_LIMITED
            );
        }
    }
    if !summary.missing.is_empty() {
        const SHOWN: usize = 40;
        let _ = writeln!(
            out,
            "not provided ({} of {}; first {}):",
            summary.missing.len(),
            summary.total,
            SHOWN.min(summary.missing.len())
        );
        for missing in summary.missing.iter().take(SHOWN) {
            let _ = writeln!(
                out,
                "  {}!{} — {}: {}",
                missing.module, missing.symbol, missing.status, missing.reason
            );
        }
        if summary.missing.len() > SHOWN {
            let _ = writeln!(
                out,
                "  ... and {} more (use --json for the complete list)",
                summary.missing.len() - SHOWN
            );
        }
    }
    let _ = writeln!(
        out,
        "note: a bound classification means a provider exists in the table, not that this run executed it; shipped guest DLLs are not modelled, so this matches a load without support images"
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use arcane_victory::{
        CodePatch, Image, ImportEntry, ImportModule, InputInfo, KnownBuild, PeReport, RuntimeReport,
    };

    fn named(name: &str) -> SymbolRef {
        SymbolRef {
            name: Some(name.to_owned()),
            hint: None,
            ordinal: None,
        }
    }

    fn ordinal(value: u16) -> SymbolRef {
        SymbolRef {
            name: None,
            hint: None,
            ordinal: Some(value),
        }
    }

    #[test]
    fn a_documented_subset_is_partial_not_bound() {
        assert!(matches!(
            classify("xmem.dll", &named("XMemAlloc")),
            Status::Partial(_)
        ));
        // Module names compare without case or extension.
        assert!(matches!(
            classify("XMEM.DLL", &named("XMemAlloc")),
            Status::Partial(_)
        ));
    }

    #[test]
    fn an_unknown_export_of_a_known_module_is_unresolved() {
        assert!(matches!(
            classify("xmem.dll", &named("XMemNotAnExport")),
            Status::Unresolved(_)
        ));
    }

    #[test]
    fn an_unknown_module_is_missing() {
        assert!(matches!(
            classify("chad.dll", &named("Anything")),
            Status::MissingModule
        ));
    }

    #[test]
    fn an_ordinal_without_an_identity_is_unresolved() {
        assert!(matches!(
            classify("xmem.dll", &ordinal(999)),
            Status::Unresolved(_)
        ));
    }

    fn import_module(dll: &str, names: &[&str]) -> ImportModule {
        ImportModule {
            dll: dll.to_owned(),
            symbols: names
                .iter()
                .map(|name| ImportEntry {
                    symbol: named(name),
                    iat_slot_rva: 0,
                })
                .collect(),
        }
    }

    fn image_with(imports: Vec<ImportModule>, delay_imports: Vec<ImportModule>) -> Image {
        Image {
            machine: 0x8664,
            machine_name: "amd64".to_owned(),
            is_dll: false,
            characteristics: 0,
            timestamp: 0,
            subsystem: 3,
            subsystem_name: "windows-cui".to_owned(),
            dll_characteristics: 0,
            image_base: 0x1_4000_0000,
            size_of_image: 0x1000,
            entry_rva: 0,
            stack_reserve: 0,
            stack_commit: 0,
            sections: Vec::new(),
            imports,
            delay_imports,
            exports: Vec::new(),
            tls: None,
            codeview: None,
            has_relocations: false,
            has_exception_table: false,
            has_load_config: false,
            import_count: 0,
            import_module_count: 0,
        }
    }

    fn report_with(imports: Vec<ImportModule>, delay: Vec<ImportModule>) -> PeReport {
        PeReport {
            input: InputInfo {
                path: "fixture.exe".to_owned(),
                bytes: 0,
                blake3: String::new(),
            },
            known_build: None,
            image: image_with(imports, delay),
        }
    }

    fn runtime_report(build: Option<KnownBuild>) -> RuntimeReport {
        RuntimeReport {
            input: InputInfo {
                path: "title.exe".to_owned(),
                bytes: 64,
                blake3: "a".repeat(64),
            },
            build,
        }
    }

    fn known_build(patches: Vec<CodePatch>) -> KnownBuild {
        KnownBuild {
            label: "Series 1.0.2.1".to_owned(),
            blake3: "a".repeat(64),
            startup_archive: "appdata0.rpf".to_owned(),
            patches,
        }
    }

    fn code_patch() -> CodePatch {
        CodePatch {
            rva: 0x0221_5bdc,
            original: "732e".to_owned(),
            replacement: "6690".to_owned(),
            present: true,
        }
    }

    #[test]
    fn a_runtime_plan_decodes_patches_before_memory_is_touched() {
        let plan = plan_runtime(&runtime_report(Some(known_build(vec![code_patch()]))))
            .expect("valid plan");
        assert_eq!(plan.label, "Series 1.0.2.1");
        assert_eq!(plan.startup_archive, "appdata0.rpf");
        assert_eq!(plan.patches[0].rva, 0x0221_5bdc);
        assert_eq!(plan.patches[0].original, [0x73, 0x2e]);
        assert_eq!(plan.patches[0].replacement, [0x66, 0x90]);
    }

    #[test]
    fn a_runtime_plan_refuses_unknown_or_mismatched_builds() {
        assert!(plan_runtime(&runtime_report(None)).is_err());
        let mut build = known_build(vec![code_patch()]);
        build.blake3 = "b".repeat(64);
        assert!(plan_runtime(&runtime_report(Some(build))).is_err());
    }

    #[test]
    fn a_runtime_plan_refuses_bad_patch_data() {
        let mut absent = code_patch();
        absent.present = false;
        assert!(plan_runtime(&runtime_report(Some(known_build(vec![absent])))).is_err());

        let mut odd = code_patch();
        odd.original = "7".to_owned();
        assert!(plan_runtime(&runtime_report(Some(known_build(vec![odd])))).is_err());

        let mut unequal = code_patch();
        unequal.replacement = "66".to_owned();
        assert!(plan_runtime(&runtime_report(Some(known_build(vec![unequal])))).is_err());
    }

    /// A minimal PE with one read-execute `.text` and no imports, so
    /// `apply_runtime` can be exercised against real guest memory.
    fn patch_fixture() -> Vec<u8> {
        fn put(bytes: &mut [u8], offset: usize, value: &[u8]) {
            bytes[offset..offset + value.len()].copy_from_slice(value);
        }
        let mut bytes = vec![0_u8; 0x400];
        put(&mut bytes, 0, b"MZ");
        put(&mut bytes, 0x3c, &0x80_u32.to_le_bytes());
        let pe = 0x80;
        put(&mut bytes, pe, b"PE\0\0");
        put(&mut bytes, pe + 4, &0x8664_u16.to_le_bytes());
        put(&mut bytes, pe + 6, &1_u16.to_le_bytes());
        put(&mut bytes, pe + 20, &240_u16.to_le_bytes());
        let optional = pe + 24;
        put(&mut bytes, optional, &0x20b_u16.to_le_bytes());
        put(&mut bytes, optional + 16, &0x1000_u32.to_le_bytes());
        put(&mut bytes, optional + 24, &0x1_4000_0000_u64.to_le_bytes());
        put(&mut bytes, optional + 56, &0x2000_u32.to_le_bytes());
        put(&mut bytes, optional + 60, &0x200_u32.to_le_bytes());
        put(&mut bytes, optional + 68, &3_u16.to_le_bytes());
        let section = optional + 240;
        put(&mut bytes, section, b".text");
        put(&mut bytes, section + 8, &0x100_u32.to_le_bytes());
        put(&mut bytes, section + 12, &0x1000_u32.to_le_bytes());
        put(&mut bytes, section + 16, &0x200_u32.to_le_bytes());
        put(&mut bytes, section + 20, &0x200_u32.to_le_bytes());
        put(&mut bytes, section + 36, &0x6000_0020_u32.to_le_bytes());
        put(&mut bytes, 0x200, &[0xb8, 7, 0, 0, 0, 0xf4]);
        bytes
    }

    fn loaded_patch_fixture() -> (LoadedXbox, PathBuf) {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "arcane-victory-patch-{}-{stamp}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("fixture");
        let path = dir.join("game_scarlett_master.exe");
        std::fs::write(&path, patch_fixture()).expect("PE");
        let loaded =
            arcane_xbox::loader::load_path(&path, arcane_xbox::loader::LoadOptions::default())
                .expect("load");
        (loaded, dir)
    }

    #[test]
    fn apply_runtime_refuses_a_mismatched_or_unmapped_site() {
        let (loaded, dir) = loaded_patch_fixture();
        let image = dir.join("game_scarlett_master.exe");

        let mut mismatch = code_patch();
        mismatch.rva = 0x1000;
        mismatch.original = "cc".to_owned();
        mismatch.replacement = "90".to_owned();
        let error = apply_runtime(
            &loaded,
            &runtime_report(Some(known_build(vec![mismatch]))),
            &image,
        )
        .expect_err("mismatched original must fail");
        assert!(error.contains("does not match"), "{error}");

        let mut outside = code_patch();
        outside.rva = 0x10_0000;
        outside.original = "00".to_owned();
        outside.replacement = "90".to_owned();
        let error = apply_runtime(
            &loaded,
            &runtime_report(Some(known_build(vec![outside]))),
            &image,
        )
        .expect_err("unmapped RVA must fail");
        assert!(error.contains("outside the mapped image"), "{error}");

        std::fs::remove_dir_all(dir).expect("cleanup");
    }

    #[test]
    fn apply_runtime_writes_a_verified_site() {
        let (loaded, dir) = loaded_patch_fixture();
        let image = dir.join("game_scarlett_master.exe");
        let mut patch = code_patch();
        patch.rva = 0x1000;
        patch.original = "b8".to_owned();
        patch.replacement = "90".to_owned();
        let application = apply_runtime(
            &loaded,
            &runtime_report(Some(known_build(vec![patch]))),
            &image,
        )
        .expect("verified patch");
        assert_eq!(application.applied, 1);
        assert_eq!(
            loaded.read_guest(loaded.image_base + 0x1000, 1),
            Some(vec![0x90])
        );
        std::fs::remove_dir_all(dir).expect("cleanup");
    }

    #[test]
    fn the_startup_archive_is_found_at_the_root_or_under_game() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "arcane-victory-archive-{}-{stamp}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("fixture");
        let image = dir.join("game_scarlett_master.exe");
        assert!(!startup_archive_present(&image, "appdata0.rpf"));

        std::fs::write(dir.join("appdata0.rpf"), b"root").expect("root archive");
        assert!(startup_archive_present(&image, "appdata0.rpf"));

        std::fs::remove_file(dir.join("appdata0.rpf")).expect("remove root archive");
        std::fs::create_dir(dir.join("Game")).expect("Game directory");
        std::fs::write(dir.join("Game").join("appdata0.rpf"), b"game").expect("game archive");
        assert!(startup_archive_present(&image, "appdata0.rpf"));

        std::fs::remove_dir_all(dir).expect("cleanup");
    }

    #[test]
    fn hex_patches_decode_and_reject_bad_text() {
        assert_eq!(decode_hex("732e").expect("decode"), vec![0x73, 0x2e]);
        assert_eq!(
            decode_hex("6690FF").expect("decode"),
            vec![0x66, 0x90, 0xff]
        );
        assert!(decode_hex("7").is_err());
        assert!(decode_hex("zz").is_err());
    }

    #[test]
    fn the_json_envelope_is_the_same_for_every_command() {
        let info = BridgeInfo {
            program: "/bridge".into(),
            tool_version: "0.1.0".to_owned(),
            licence: "GPL-3.0-or-later".to_owned(),
            upstream: "fixture".to_owned(),
        };
        let body = InfoBody {
            licence: info.licence.clone(),
            upstream: info.upstream.clone(),
            program: info.program.display().to_string(),
        };
        let value = serde_json::to_value(JsonEnvelope {
            protocol: arcane_victory::PROTOCOL,
            tool: arcane_victory::TOOL,
            command: "info",
            tool_version: &info.tool_version,
            report: &body,
            providers: None,
        })
        .expect("serialise info envelope");
        assert_eq!(value["command"], "info");
        assert!(value.get("providers").is_none());

        let report = ProviderReport::default();
        let value = serde_json::to_value(JsonEnvelope {
            protocol: arcane_victory::PROTOCOL,
            tool: arcane_victory::TOOL,
            command: "pe",
            tool_version: &info.tool_version,
            report: &report,
            providers: Some(&report),
        })
        .expect("serialise pe envelope");
        assert_eq!(value["command"], "pe");
        assert!(value["providers"].is_object());
    }

    #[test]
    fn delay_imports_are_classified_and_counted() {
        let report = report_with(
            vec![import_module("xmem.dll", &["XMemAlloc"])],
            vec![import_module("xmem.dll", &["XMemFree"])],
        );
        let summary = check_providers(&report);
        assert_eq!(summary.total, 2);
        assert_eq!(summary.bound, 0);
        assert_eq!(summary.partial, 1);
        assert_eq!(summary.delay_unbound, 1);
        assert_eq!(summary.modules.len(), 1);
        assert_eq!(summary.modules[0].total, 2);
        assert_eq!(summary.modules[0].delay, 1);
        assert_eq!(summary.modules[0].delay_unbound, 1);
        assert!(summary
            .delayed
            .iter()
            .any(|issue| issue.symbol == "XMemFree" && issue.delay));
        assert!(summary
            .limited
            .iter()
            .any(|issue| issue.symbol == "XMemAlloc" && !issue.delay));
    }

    #[test]
    fn a_timeout_beyond_the_cap_is_rejected() {
        let too_big = Options::parse(&[
            "info".to_owned(),
            "--timeout".to_owned(),
            u64::MAX.to_string(),
        ]);
        assert!(too_big.is_err(), "u64::MAX seconds must be refused");
        let over_cap = Options::parse(&[
            "info".to_owned(),
            "--timeout".to_owned(),
            (MAX_TIMEOUT_SECONDS + 1).to_string(),
        ]);
        assert!(over_cap.is_err(), "a timeout over the cap must be refused");
        let at_cap = Options::parse(&[
            "info".to_owned(),
            "--timeout".to_owned(),
            MAX_TIMEOUT_SECONDS.to_string(),
        ]);
        assert!(at_cap.is_ok());
    }

    #[test]
    fn a_known_ordinal_uses_its_table_name() {
        // ws2_32 ordinal 115 is WSAStartup in Elvora's stable table.
        assert!(matches!(
            classify("WS2_32.dll", &ordinal(115)),
            Status::Bound
        ));
    }
}
