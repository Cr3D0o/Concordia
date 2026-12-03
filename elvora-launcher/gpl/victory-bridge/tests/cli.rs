//! End-to-end tests of the bridge's command-line contract.
//!
//! Each test runs the built binary against a synthetic fixture. Nothing here
//! depends on a game image.

mod common;

use serde_json::Value;
use std::process::{Command, Output};

fn run(arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_victory-bridge"))
        .args(arguments)
        .output()
        .expect("run victory-bridge")
}

fn report(output: &Output) -> Value {
    assert!(
        output.status.success(),
        "bridge failed: status {:?}, stderr {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("stdout is one JSON object")
}

fn failure(output: &Output) -> (i32, Value) {
    assert!(!output.status.success(), "bridge unexpectedly succeeded");
    let code = output.status.code().expect("exit code");
    let body = serde_json::from_slice(&output.stderr).expect("stderr is one JSON object");
    (code, body)
}

#[test]
fn info_names_the_licence_and_source() {
    let value = report(&run(&["info"]));
    assert_eq!(value["protocol"], 1);
    assert_eq!(value["tool"], "victory-bridge");
    assert_eq!(value["command"], "info");
    assert_eq!(value["licence"], "GPL-3.0-or-later");
    assert_eq!(
        value["upstream"],
        "VIctory-macOS d6436a3cf84c40c4621619578fbc10235e1e5ef2"
    );
}

#[test]
fn pe_reports_imports_exports_and_tls() {
    let path = common::write_temp("pe", &common::pe());
    let value = report(&run(&["pe", path.to_str().expect("utf-8 path")]));
    let image = &value["image"];

    assert_eq!(value["command"], "pe");
    assert_eq!(value["known_build"], Value::Null);
    assert_eq!(image["machine_name"], "amd64");
    assert_eq!(image["is_dll"], false);
    assert_eq!(image["subsystem_name"], "windows-cui");
    assert_eq!(image["image_base"], 0x1_4000_0000u64);
    assert_eq!(image["import_count"], 2);
    assert_eq!(image["sections"][0]["name"], ".rdata");

    let module = &image["imports"][0];
    assert_eq!(module["dll"], "KERNEL32.dll");
    assert_eq!(module["symbols"][0]["symbol"]["name"], "ExitProcess");
    assert_eq!(module["symbols"][0]["symbol"]["hint"], 7);
    assert_eq!(module["symbols"][0]["iat_slot_rva"], 0x1160);
    assert_eq!(module["symbols"][1]["symbol"]["ordinal"], 5);
    assert_eq!(module["symbols"][1]["symbol"]["name"], Value::Null);

    assert_eq!(image["exports"][0]["name"], "fixture.dll");
    assert_eq!(image["exports"][0]["rva"], 0x1000);
    assert_eq!(image["tls"]["callback_rvas"][0], 0x1000);
    assert_eq!(value["input"]["blake3"].as_str().map(str::len), Some(64));
}

#[test]
fn implib_groups_symbols_by_dll_and_counts_other_members() {
    let path = common::write_temp("implib", &common::import_library());
    let value = report(&run(&["implib", path.to_str().expect("utf-8 path")]));
    let library = &value["library"];

    assert_eq!(library["total_imports"], 2);
    assert_eq!(library["other_members"], 1);
    assert_eq!(library["dlls"][0]["dll"], "kernel32.dll");
    assert_eq!(library["dlls"][0]["symbols"], 2);
    assert_eq!(library["dlls"][0]["code"], 2);
    assert_eq!(library["imports"][0]["symbol"]["name"], "ExitProcess");
    assert_eq!(library["imports"][0]["kind"], "code");
}

#[test]
fn shader_inventories_an_sgd5_database() {
    let path = common::write_temp("sgd5", &common::sgd5());
    let value = report(&run(&["shader", path.to_str().expect("utf-8 path")]));
    let database = &value["sgd5"]["databases"][0];

    assert_eq!(database["stages"][0]["stage"], "vertex");
    assert_eq!(database["stages"][0]["shaders"], 1);
    assert_eq!(database["shaders"][0]["name"], "VS_Fixture");
    assert_eq!(database["shaders"][0]["kind"], 0x32);
    assert_eq!(database["shaders"][0]["hash"], 0x1234_5678_9abc_def0u64);
    assert_eq!(database["shaders_omitted"], 0);
    assert_eq!(value["shader_pack"], Value::Null);
}

#[test]
fn shader_reports_a_pack() {
    let path = common::write_temp("pack", &common::shader_pack());
    let value = report(&run(&["shader", path.to_str().expect("utf-8 path")]));
    assert_eq!(value["sgd5"], Value::Null);
    assert_eq!(value["shader_pack"]["driver"], "fixture-driver");
    assert_eq!(value["shader_pack"]["compiler"], "fixture-compiler");
    assert_eq!(
        value["shader_pack"]["graphics"].as_array().map(Vec::len),
        Some(0)
    );
}

#[test]
fn shader_refuses_a_stray_magic_without_a_parsed_table() {
    let path = common::write_temp("stray-sgd5", b"xxSGD5xx not a database");
    let (code, body) = failure(&run(&["shader", path.to_str().expect("utf-8 path")]));
    assert_eq!(code, 1);
    assert_eq!(body["error"]["kind"], "unsupported-format");
}

#[test]
fn info_rejects_extra_arguments() {
    let (code, body) = failure(&run(&["info", "extra"]));
    assert_eq!(code, 2);
    assert_eq!(body["error"]["kind"], "usage");
}

#[test]
fn runtime_reports_no_build_for_an_unknown_image() {
    let bytes = common::pe();
    let path = common::write_temp("runtime-unknown", &bytes);
    let value = report(&run(&["runtime", path.to_str().expect("utf-8 path")]));
    assert_eq!(value["command"], "runtime");
    assert_eq!(value["build"], Value::Null);
    assert_eq!(value["input"]["bytes"], bytes.len() as u64);
}

#[test]
fn a_broken_pack_does_not_discard_a_parsed_database() {
    // The file starts with the pack magic (so the pack parser is tried) and
    // declares more graphics records than the file can hold, so the pack parse
    // fails; a valid SGD5 database follows it.
    let mut header = vec![0u8; 0x80];
    header[0..4].copy_from_slice(b"PS\0\x09");
    common::put_u32(&mut header, 0x50, 0x1000);
    let mut file = header;
    file.extend_from_slice(&common::sgd5());
    let path = common::write_temp("sgd5-and-broken-pack", &file);
    let value = report(&run(&["shader", path.to_str().expect("utf-8 path")]));
    assert_eq!(value["shader_pack"], Value::Null);
    assert!(
        value["pack_error"]
            .as_str()
            .is_some_and(|error| error.contains("truncated graphics")),
        "a broken pack must be reported, not silently dropped: {value}"
    );
    assert_eq!(
        value["sgd5"]["databases"][0]["shaders"][0]["name"],
        "VS_Fixture"
    );
}

#[test]
fn a_non_image_is_a_structured_failure() {
    let path = common::write_temp("junk", b"this is not a PE image");
    let (code, body) = failure(&run(&["pe", path.to_str().expect("utf-8 path")]));
    assert_eq!(code, 1);
    assert_eq!(body["tool"], "victory-bridge");
    assert_eq!(body["protocol"], 1);
    assert!(matches!(
        body["error"]["kind"].as_str(),
        Some("malformed" | "unsupported-format")
    ));
}

#[test]
fn an_oversized_input_is_refused_before_reading() {
    let path = common::write_temp("large", b"0123456789");
    let (code, body) = failure(&run(&[
        "pe",
        path.to_str().expect("utf-8 path"),
        "--max-bytes",
        "4",
    ]));
    assert_eq!(code, 3);
    assert_eq!(body["error"]["kind"], "too-large");
}

#[test]
fn usage_errors_exit_two() {
    let (code, body) = failure(&run(&[]));
    assert_eq!(code, 2);
    assert_eq!(body["error"]["kind"], "usage");

    let path = common::write_temp("usage", &common::pe());
    let (code, body) = failure(&run(&[
        "pe",
        path.to_str().expect("utf-8 path"),
        "--unknown",
    ]));
    assert_eq!(code, 2);
    assert_eq!(body["error"]["kind"], "usage");
}
