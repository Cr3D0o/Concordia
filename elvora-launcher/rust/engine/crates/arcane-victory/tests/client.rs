//! Client tests against scripted doubles.
//!
//! Every double is a `/bin/sh` script that prints a canned report or fails in
//! a chosen way. The real bridge is exercised separately by the workspace's
//! verification run; these tests pin the protocol contract.

#![cfg(unix)]

use arcane_victory::{Bridge, BridgeError, PROTOCOL};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn unique() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0)
}

fn double(name: &str, stdout: &str, stderr: &str, exit: i32) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;

    let directory = std::env::temp_dir().join(format!(
        "arcane-victory-{}-{}-{name}",
        std::process::id(),
        unique()
    ));
    std::fs::create_dir_all(&directory).expect("create test directory");
    let out = directory.join("stdout");
    let err = directory.join("stderr");
    std::fs::write(&out, stdout).expect("write stdout payload");
    std::fs::write(&err, stderr).expect("write stderr payload");
    let program = directory.join("victory-bridge");
    let script = format!(
        "#!/bin/sh\ncat '{}'\ncat '{}' >&2\nexit {exit}\n",
        out.display(),
        err.display()
    );
    std::fs::write(&program, script).expect("write script");
    let mut permissions = std::fs::metadata(&program)
        .expect("stat script")
        .permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&program, permissions).expect("chmod script");
    program
}

fn sleeping_double(seconds: u64) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let directory = std::env::temp_dir().join(format!(
        "arcane-victory-sleep-{}-{}",
        std::process::id(),
        unique()
    ));
    std::fs::create_dir_all(&directory).expect("create test directory");
    let program = directory.join("victory-bridge");
    std::fs::write(&program, format!("#!/bin/sh\nsleep {seconds}\n")).expect("write script");
    let mut permissions = std::fs::metadata(&program)
        .expect("stat script")
        .permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&program, permissions).expect("chmod script");
    program
}

fn image_json() -> Value {
    json!({
        "machine": 34404,
        "machine_name": "amd64",
        "is_dll": false,
        "characteristics": 34,
        "timestamp": 1593835520,
        "subsystem": 3,
        "subsystem_name": "windows-cui",
        "dll_characteristics": 0,
        "image_base": 5368709120u64,
        "size_of_image": 8192,
        "entry_rva": 4096,
        "stack_reserve": 1048576,
        "stack_commit": 4096,
        "sections": [{
            "name": ".rdata",
            "rva": 4096,
            "virtual_size": 1024,
            "file_offset": 512,
            "file_size": 1024,
            "characteristics": 1073741888
        }],
        "imports": [{
            "dll": "KERNEL32.dll",
            "symbols": [
                {"symbol": {"name": "ExitProcess", "hint": 7, "ordinal": null}, "iat_slot_rva": 4450},
                {"symbol": {"name": null, "hint": null, "ordinal": 5}, "iat_slot_rva": 4458}
            ]
        }],
        "delay_imports": [],
        "exports": [{
            "name": "fixture.dll",
            "ordinal": 1,
            "rva": 4096,
            "forward": null
        }],
        "tls": {
            "directory_rva": 4864,
            "callbacks_va": 5368713504u64,
            "callback_rvas": [4096]
        },
        "codeview": null,
        "has_relocations": false,
        "has_exception_table": false,
        "has_load_config": false,
        "import_count": 2,
        "import_module_count": 1
    })
}

fn pe_report() -> Value {
    json!({
        "protocol": PROTOCOL,
        "tool": "victory-bridge",
        "tool_version": "0.1.0",
        "command": "pe",
        "input": {
            "path": "fixture.exe",
            "bytes": 1536,
            "blake3": "a".repeat(64)
        },
        "known_build": null,
        "image": image_json()
    })
}

fn rendered(value: &Value) -> String {
    serde_json::to_string_pretty(value).expect("encode canned report")
}

#[test]
fn a_pe_report_decodes_into_the_typed_schema() {
    let program = double("pe", &rendered(&pe_report()), "", 0);
    let report = Bridge::new(&program)
        .pe(Path::new("fixture.exe"))
        .expect("decode the report");

    assert_eq!(report.input.bytes, 1536);
    assert_eq!(report.image.machine_name, "amd64");
    assert_eq!(report.image.import_count, 2);
    assert_eq!(report.image.imports[0].dll, "KERNEL32.dll");
    assert_eq!(
        report.image.imports[0].symbols[0].symbol.display(),
        "ExitProcess"
    );
    assert_eq!(report.image.imports[0].symbols[1].symbol.display(), "#5");
    assert_eq!(report.image.exports[0].name.as_deref(), Some("fixture.dll"));
    assert_eq!(
        report.image.tls.as_ref().expect("tls").callback_rvas,
        [4096]
    );
    assert_eq!(report.image.section_bytes(), 1024);
    assert!(report.known_build.is_none());
}

#[test]
fn a_decoded_report_serializes_back_for_the_cli() {
    let program = double("roundtrip", &rendered(&pe_report()), "", 0);
    let report = Bridge::new(&program)
        .pe(Path::new("fixture.exe"))
        .expect("decode the report");
    let encoded = serde_json::to_value(&report).expect("encode the typed report");
    assert_eq!(encoded["image"]["imports"][0]["dll"], "KERNEL32.dll");
    assert_eq!(encoded["input"]["path"], "fixture.exe");
}

#[test]
fn an_unknown_field_is_a_protocol_error() {
    let mut value = pe_report();
    value["image"]["surprise"] = json!(true);
    let program = double("unknown", &rendered(&value), "", 0);
    let error = Bridge::new(&program)
        .pe(Path::new("fixture.exe"))
        .expect_err("an unknown field must be refused");
    assert!(matches!(error, BridgeError::Protocol { .. }), "{error}");
    assert!(error.to_string().contains("protocol 1"), "{error}");
}

#[test]
fn a_different_protocol_is_refused() {
    let mut value = pe_report();
    value["protocol"] = json!(2);
    let program = double("protocol", &rendered(&value), "", 0);
    let error = Bridge::new(&program)
        .pe(Path::new("fixture.exe"))
        .expect_err("protocol 2 must be refused");
    assert!(matches!(error, BridgeError::Protocol { .. }), "{error}");
    assert!(error.to_string().contains("protocol 2"), "{error}");
}

#[test]
fn a_different_tool_is_refused() {
    let mut value = pe_report();
    value["tool"] = json!("other-tool");
    let program = double("tool", &rendered(&value), "", 0);
    let error = Bridge::new(&program)
        .pe(Path::new("fixture.exe"))
        .expect_err("another tool must be refused");
    assert!(matches!(error, BridgeError::Protocol { .. }), "{error}");
}

#[test]
fn a_structured_refusal_keeps_its_kind_and_message() {
    let stderr = json!({
        "protocol": 1,
        "tool": "victory-bridge",
        "tool_version": "0.1.0",
        "error": {"kind": "malformed", "message": "export table: bad"}
    });
    let program = double("refused", "", &rendered(&stderr), 1);
    let error = Bridge::new(&program)
        .pe(Path::new("fixture.exe"))
        .expect_err("a refusal must fail");
    match &error {
        BridgeError::Refused {
            code,
            kind,
            message,
            ..
        } => {
            assert_eq!(*code, Some(1));
            assert_eq!(kind, "malformed");
            assert!(message.contains("export table"));
        }
        other => panic!("expected Refused, got {other:?}"),
    }
}

#[test]
fn a_plain_failure_keeps_the_exit_code_and_stderr() {
    let program = double("failed", "", "boom\n", 7);
    let error = Bridge::new(&program)
        .pe(Path::new("fixture.exe"))
        .expect_err("a failure must fail");
    match &error {
        BridgeError::Failed { code, stderr, .. } => {
            assert_eq!(*code, Some(7));
            assert!(stderr.contains("boom"));
        }
        other => panic!("expected Failed, got {other:?}"),
    }
}

#[test]
fn an_empty_success_is_a_protocol_error() {
    let program = double("empty", "", "", 0);
    let error = Bridge::new(&program)
        .pe(Path::new("fixture.exe"))
        .expect_err("an empty report must be refused");
    assert!(matches!(error, BridgeError::Protocol { .. }), "{error}");
}

#[test]
fn a_slow_bridge_is_killed_at_the_limit() {
    let program = sleeping_double(5);
    let started = Instant::now();
    let error = Bridge::new(&program)
        .with_timeout(Duration::from_millis(150))
        .info()
        .expect_err("a slow bridge must time out");
    assert!(matches!(error, BridgeError::Timeout { .. }), "{error}");
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "the timeout took {:?}",
        started.elapsed()
    );
}

#[test]
fn info_reports_the_licence_it_runs_under() {
    let stdout = json!({
        "protocol": 1,
        "tool": "victory-bridge",
        "tool_version": "0.1.0",
        "command": "info",
        "licence": "GPL-3.0-or-later",
        "upstream": "VIctory-macOS d6436a3cf84c40c4621619578fbc10235e1e5ef2"
    });
    let program = double("info", &rendered(&stdout), "", 0);
    let info = Bridge::new(&program).info().expect("read info");
    assert_eq!(info.licence, "GPL-3.0-or-later");
    assert_eq!(info.tool_version, "0.1.0");
    assert!(info.upstream.starts_with("VIctory-macOS d6436a3"));
}

#[test]
fn a_bridge_under_another_licence_is_refused() {
    let stdout = json!({
        "protocol": 1,
        "tool": "victory-bridge",
        "tool_version": "0.1.0",
        "command": "info",
        "licence": "MIT",
        "upstream": "unknown"
    });
    let program = double("licence", &rendered(&stdout), "", 0);
    let error = Bridge::new(&program)
        .info()
        .expect_err("another licence must be refused");
    assert!(matches!(error, BridgeError::Protocol { .. }), "{error}");
    assert!(error.to_string().contains("MIT"), "{error}");
}

#[test]
fn an_explicit_path_that_is_not_a_file_is_refused() {
    let directory = std::env::temp_dir();
    let error =
        Bridge::discover(Some(&directory)).expect_err("a directory is not a bridge program");
    match error {
        BridgeError::InvalidPath { origin, .. } => assert_eq!(origin, "explicit --bridge"),
        other => panic!("expected InvalidPath, got {other:?}"),
    }
}

#[test]
fn an_unrepresentable_timeout_is_refused_before_spawning() {
    let program = double("timeout-overflow", "", "", 0);
    let error = Bridge::new(&program)
        .with_timeout(Duration::from_secs(u64::MAX))
        .info()
        .expect_err("an unrepresentable timeout must fail");
    assert!(
        matches!(error, BridgeError::InvalidTimeout { .. }),
        "{error}"
    );
}

#[test]
fn discovery_prefers_an_explicit_program() {
    let program = double("discover", &rendered(&pe_report()), "", 0);
    let bridge = Bridge::discover(Some(&program)).expect("discover the explicit program");
    assert_eq!(bridge.program(), program.as_path());
}

#[test]
fn a_shader_report_decodes() {
    let stdout = json!({
        "protocol": 1,
        "tool": "victory-bridge",
        "tool_version": "0.1.0",
        "command": "shader",
        "input": {"path": "shaders.sgd", "bytes": 32, "blake3": "b".repeat(64)},
        "sgd5": {
            "databases": [{
                "start": 0,
                "end": 32,
                "stages": [{"stage": "vertex", "shaders": 1}],
                "shaders": [{
                    "stage": "vertex",
                    "name": "VS_Fixture",
                    "kind": 50,
                    "record_offset": 24,
                    "unpacked_size": 64,
                    "hash": 1311768467463790320u64
                }],
                "shaders_omitted": 0,
                "effects": [],
                "effects_omitted": 0
            }]
        },
        "shader_pack": null, "pack_error": null});
    let program = double("shader", &rendered(&stdout), "", 0);
    let report = Bridge::new(&program)
        .shader(Path::new("shaders.sgd"))
        .expect("decode the shader report");
    let sgd5 = report.sgd5.expect("sgd5 present");
    assert_eq!(sgd5.databases[0].stages[0].stage, "vertex");
    assert_eq!(
        sgd5.databases[0].shaders[0].name.as_deref(),
        Some("VS_Fixture")
    );
    assert!(report.shader_pack.is_none());
    assert!(report.pack_error.is_none());
}

#[test]
fn a_runtime_report_decodes_a_known_build_and_its_patches() {
    let stdout = json!({
        "protocol": 1,
        "tool": "victory-bridge",
        "tool_version": "0.1.0",
        "command": "runtime",
        "input": {"path": "title.exe", "bytes": 64, "blake3": "a".repeat(64)},
        "build": {
            "label": "Series 1.0.2.1",
            "blake3": "a".repeat(64),
            "startup_archive": "appdata0.rpf",
            "patches": [{
                "rva": 100,
                "original": "732e",
                "replacement": "6690",
                "present": true
            }]
        }
    });
    let program = double("runtime", &rendered(&stdout), "", 0);
    let report = Bridge::new(&program)
        .runtime(Path::new("title.exe"))
        .expect("decode the runtime report");
    let build = report.build.expect("known build");
    assert_eq!(build.label, "Series 1.0.2.1");
    assert_eq!(build.startup_archive, "appdata0.rpf");
    assert_eq!(build.patches.len(), 1);
    assert_eq!(build.patches[0].rva, 100);
    assert!(build.patches[0].present);
}
