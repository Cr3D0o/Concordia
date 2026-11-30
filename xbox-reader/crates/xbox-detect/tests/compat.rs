//! Synthetic dump tests for the macOS compatibility preflight. No game data is used.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use xbox_detect::rpf;

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

fn put(buffer: &mut [u8], offset: usize, bytes: &[u8]) {
    buffer[offset..offset + bytes.len()].copy_from_slice(bytes);
}

/// A minimal x86-64 PE with one import per module and one function/ordinal for the first module.
/// This is the same layout used by the PE unit tests, duplicated here so the CLI is tested as a
/// separate process rather than reaching into private test helpers.
fn synthetic_pe(imports: &[&str]) -> Vec<u8> {
    let mut bytes = vec![0u8; 0x1000];
    put(&mut bytes, 0, b"MZ");
    put(&mut bytes, 0x3C, &0x80u32.to_le_bytes());
    let pe = 0x80;
    put(&mut bytes, pe, b"PE\0\0");
    put(&mut bytes, pe + 4, &0x8664u16.to_le_bytes());
    put(&mut bytes, pe + 6, &1u16.to_le_bytes());
    put(&mut bytes, pe + 20, &240u16.to_le_bytes());
    let optional = pe + 24;
    put(&mut bytes, optional, &0x20Bu16.to_le_bytes());
    put(&mut bytes, optional + 16, &0x1000u32.to_le_bytes());
    put(&mut bytes, optional + 24, &0x1_4000_0000u64.to_le_bytes());
    put(&mut bytes, optional + 56, &0x1800u32.to_le_bytes());
    put(&mut bytes, optional + 60, &0x200u32.to_le_bytes());
    put(&mut bytes, optional + 68, &3u16.to_le_bytes());
    put(&mut bytes, optional + 108, &16u32.to_le_bytes());
    put(&mut bytes, optional + 120, &0x1000u32.to_le_bytes());
    put(&mut bytes, optional + 124, &0x100u32.to_le_bytes());
    let section = optional + 240;
    put(&mut bytes, section, b".idata");
    put(&mut bytes, section + 8, &0x800u32.to_le_bytes());
    put(&mut bytes, section + 12, &0x1000u32.to_le_bytes());
    put(&mut bytes, section + 16, &0x800u32.to_le_bytes());
    put(&mut bytes, section + 20, &0x200u32.to_le_bytes());
    // The synthetic import section doubles as the entry section so the plan exercises an
    // executable entry; a real title keeps imports in a read-only section and code in .text.
    put(&mut bytes, section + 36, &0x6000_0040u32.to_le_bytes());
    let mut descriptor = 0x200;
    let mut module_name = 0x300;
    let mut lookup = 0x500;
    let mut hint_name = 0x700;
    for (index, name) in imports.iter().enumerate() {
        put(
            &mut bytes,
            descriptor,
            &(0x1300u32 + lookup as u32 - 0x500).to_le_bytes(),
        );
        put(
            &mut bytes,
            descriptor + 12,
            &(0x1000u32 + module_name as u32 - 0x200).to_le_bytes(),
        );
        put(&mut bytes, module_name, name.as_bytes());
        put(&mut bytes, hint_name + 2, b"CreateX");
        put(
            &mut bytes,
            lookup,
            &(0x1000u64 + hint_name as u64 - 0x200).to_le_bytes(),
        );
        hint_name += 0x20;
        lookup += 8;
        if index == 0 {
            put(
                &mut bytes,
                lookup,
                &(0x8000_0000_0000_0005u64).to_le_bytes(),
            );
            lookup += 8;
        }
        descriptor += 20;
        module_name += 0x20;
        lookup += 8;
    }
    bytes
}

fn rpf9() -> Vec<u8> {
    let mut bytes = vec![0u8; 0x90];
    put(&mut bytes, 0, b"9FPR");
    put(&mut bytes, 4, &0x80u32.to_le_bytes());
    put(&mut bytes, 8, &0x60u32.to_le_bytes());
    put(&mut bytes, 12, &0x10u32.to_le_bytes());
    put(&mut bytes, 0x18, &0x0004_7A00u32.to_le_bytes());
    put(&mut bytes, 0x1C, &0x150u32.to_le_bytes());
    put(&mut bytes, 0x20, &0x0001_0006u32.to_le_bytes());
    put(&mut bytes, 0x24, &3u32.to_le_bytes());
    put(&mut bytes, 0x28, &0xD980_04D5u32.to_le_bytes());
    put(&mut bytes, 0x2C, &0x0009_0F01u32.to_le_bytes());
    put(&mut bytes, 0x30, &0x10u32.to_le_bytes());
    put(&mut bytes, 0x40, &rpf::SENTINEL);
    bytes
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "xbox-compat-{name}-{}-{sequence}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, bytes).unwrap();
        path
    }

    fn outside(&self, name: &str) -> PathBuf {
        let base = self.0.file_name().unwrap().to_string_lossy();
        self.0.with_file_name(format!("{base}-{name}"))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run_compat(root: &std::path::Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_xbox-compat"))
        .arg(root)
        .output()
        .unwrap()
}

#[test]
fn a_differently_named_console_exe_is_an_explicit_fallback_title() {
    let scratch = Scratch::new("fallback-title");
    scratch.file("GTA6.exe", &synthetic_pe(&["d3d12_xs.dll"]));
    let output = run_compat(&scratch.0);
    assert!(output.status.success());
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("title (fallback;"), "{text}");
    assert!(text.contains("GTA6.exe"), "{text}");
}

#[test]
fn a_title_and_a_support_dll_are_listed_separately_with_unique_missing_modules() {
    let scratch = Scratch::new("multi-pe");
    scratch.file(
        "game_scarlett_master.exe",
        &synthetic_pe(&["d3d12_xs.dll", "xmem.dll"]),
    );
    scratch.file(
        "Bink2Scarlett.dll",
        &synthetic_pe(&["d3d12_xs.dll", "xmem.dll"]),
    );
    let output = run_compat(&scratch.0);
    assert!(output.status.success());
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("title: "), "{text}");
    assert!(text.contains("support console PEs"), "{text}");
    assert!(text.contains("Bink2Scarlett.dll"), "{text}");
    assert!(text.contains("2 distinct console modules"), "{text}");
}

#[test]
fn a_corrupt_rpf_header_is_reported_without_failing_the_scan() {
    let scratch = Scratch::new("bad-rpf");
    let mut bytes = rpf9();
    // A valid magic with an impossible payload length must fail its geometry checks, not panic.
    put(&mut bytes, 4, &0xFFFF_FFFFu32.to_le_bytes());
    scratch.file("data.rpf", &bytes);
    let output = run_compat(&scratch.0);
    assert!(output.status.success());
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("data.rpf"), "{text}");
    assert!(
        text.contains("unreadable") || text.contains("header checks"),
        "{text}"
    );
    assert!(text.contains("no console executable found"), "{text}");
}

#[test]
fn a_malformed_pe_does_not_panic_or_claim_a_title() {
    let scratch = Scratch::new("bad-pe");
    scratch.file("game_scarlett_master.exe", b"MZ\0\0");
    let output = run_compat(&scratch.0);
    assert!(output.status.success());
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("no console executable found"), "{text}");
}

#[test]
fn failure_to_write_the_report_is_an_error() {
    let scratch = Scratch::new("bad-out");
    scratch.file("game_scarlett_master.exe", &synthetic_pe(&["d3d12_xs.dll"]));
    let out = scratch.0.join("missing-directory/report.txt");
    let output = Command::new(env!("CARGO_BIN_EXE_xbox-compat"))
        .arg(&scratch.0)
        .arg("--out")
        .arg(&out)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(!String::from_utf8_lossy(&output.stderr).is_empty());
}

#[test]
fn a_synthetic_console_dump_is_readable_but_reported_as_not_runnable() {
    let scratch = Scratch::new("dump");
    scratch.file(
        "game_scarlett_master.exe",
        &synthetic_pe(&["d3d12_xs.dll", "KERNEL32.dll"]),
    );
    scratch.file("data.rpf", &rpf9());

    let output = run_compat(&scratch.0);
    assert!(
        output.status.success(),
        "xbox-compat failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("Elvora macOS compatibility report"), "{text}");
    assert!(text.contains("data.rpf"), "{text}");
    assert!(text.contains("generation 4"), "{text}");
    assert!(text.contains("Xbox Series X|S"), "{text}");
    assert!(text.contains("d3d12_xs.dll"), "{text}");
    assert!(text.contains("memory: base 0x140000000"), "{text}");
    assert!(text.contains("entry 0x140001000"), "{text}");
    assert!(text.contains("D3D12.X → Metal"), "{text}");
    assert!(text.contains("cannot launch the title yet"), "{text}");
    assert!(text.contains("PE32+ mapper"), "{text}");
}

#[test]
fn the_report_can_be_written_to_a_file_outside_the_dump() {
    let scratch = Scratch::new("out");
    scratch.file("game_scarlett_master.exe", &synthetic_pe(&["d3d12_xs.dll"]));
    let out = scratch.outside("report.txt");
    let output = Command::new(env!("CARGO_BIN_EXE_xbox-compat"))
        .arg(&scratch.0)
        .arg("--out")
        .arg(&out)
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        fs::read_to_string(&out).unwrap(),
        String::from_utf8_lossy(&output.stdout)
    );
    let _ = fs::remove_file(&out);
}

#[test]
fn a_report_path_inside_the_dump_is_refused_and_leaves_the_game_file_intact() {
    let scratch = Scratch::new("in-dump");
    let archive = scratch.file("data.rpf", &rpf9());
    let before = fs::read(&archive).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_xbox-compat"))
        .arg(&scratch.0)
        .arg("--out")
        .arg(&archive)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert_eq!(fs::read(&archive).unwrap(), before);
    assert!(String::from_utf8_lossy(&output.stderr).contains("inside the scanned dump"));
}

#[test]
fn an_existing_report_is_not_replaced_without_force() {
    let scratch = Scratch::new("force");
    scratch.file("data.rpf", &rpf9());
    let out = scratch.outside("report.txt");
    fs::write(&out, b"keep me").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_xbox-compat"))
        .arg(&scratch.0)
        .arg("--out")
        .arg(&out)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert_eq!(fs::read(&out).unwrap(), b"keep me");
    let output = Command::new(env!("CARGO_BIN_EXE_xbox-compat"))
        .arg(&scratch.0)
        .arg("--out")
        .arg(&out)
        .arg("--force")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(fs::read_to_string(&out)
        .unwrap()
        .contains("compatibility report"));
    let _ = fs::remove_file(&out);
}

#[test]
fn error_paths_are_sanitized_before_reaching_the_terminal() {
    let scratch = Scratch::new("bad-path");
    let missing = scratch.0.join("missing\u{1b}[31m");
    let output = Command::new(env!("CARGO_BIN_EXE_xbox-compat"))
        .arg(&missing)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(!String::from_utf8_lossy(&output.stderr).contains('\u{1b}'));
    assert!(String::from_utf8_lossy(&output.stderr).contains('\u{FFFD}'));
}

#[test]
fn an_asset_only_dump_is_still_useful_and_does_not_claim_a_runtime() {
    let scratch = Scratch::new("assets");
    scratch.file("data.rpf", &rpf9());
    let output = run_compat(&scratch.0);
    assert!(output.status.success());
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("RPF9 archive(s) are readable"), "{text}");
    assert!(
        text.contains("no Xbox Series executable was found"),
        "{text}"
    );
    assert!(text.contains("no console executable found"), "{text}");
}

#[test]
fn help_is_available_without_a_path() {
    let output = Command::new(env!("CARGO_BIN_EXE_xbox-compat"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("xbox-compat <dump"));
}
