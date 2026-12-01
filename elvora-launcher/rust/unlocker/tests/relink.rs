use serde_json::Value;
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use tempfile::tempdir;

fn script(path: &Path, body: &str) {
    fs::write(path, body).unwrap();
    let mut permissions = fs::metadata(path).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(path, permissions).unwrap();
}

fn fake_relinker(directory: &Path, always_fail: bool) -> PathBuf {
    let path = directory.join("relinker");
    let body = if always_fail {
        r#"#!/bin/sh
echo "FAIL: the fake relinker always fails" >&2
echo "Input: $(pwd)/eboot.bin" >&2
exit 1
"#
    } else {
        r#"#!/bin/sh
set -eu
out=""
for arg in "$@"; do out="$arg"; done
if [ -f "sce_module/libbad.prx" ]; then
  echo "FAIL: cannot convert libbad" >&2
  echo "Input: $(pwd)/sce_module/libbad.prx" >&2
  exit 1
fi
case " $* " in
  *" --trace-imports "*)
    echo "FAIL: trace imports unsupported" >&2
    echo "Input: $(pwd)/eboot.bin" >&2
    exit 1
    ;;
esac
printf 'Instruction scan | eboot.bin | 50%%\r' >&2
mkdir -p "$(dirname "$out")"
printf 'fake mach-o' > "$out"
chmod +x "$out"
"#
    };
    script(&path, body);
    path
}

fn source(directory: &Path, with_bad: bool) -> PathBuf {
    let source = directory.join("source");
    fs::create_dir_all(source.join("sce_module")).unwrap();
    fs::write(source.join("eboot.bin"), b"fake elf").unwrap();
    fs::write(source.join("sce_module/libflag.prx"), b"fake module").unwrap();
    if with_bad {
        fs::write(source.join("sce_module/libbad.prx"), b"fake module").unwrap();
    }
    source
}

fn run(job: Value) -> (std::process::ExitStatus, Vec<Value>, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_elvora-unlocker"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let stdin = child.stdin.as_mut().unwrap();
        writeln!(
            stdin,
            "{}",
            serde_json::json!({ "type": "relink", "job": job })
        )
        .unwrap();
    }
    let output = child.wait_with_output().unwrap();
    let events = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .collect();
    (
        output.status,
        events,
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn a_module_the_relinker_cannot_convert_is_left_out_and_the_options_are_dropped() {
    let directory = tempdir().unwrap();
    let source = source(directory.path(), true);
    let output = directory.path().join("out");
    let (status, events, stderr) = run(serde_json::json!({
        "id": "PPSA00001",
        "source": source,
        "output": output,
        "relinker": fake_relinker(directory.path(), false),
        "module_dirs": ["."],
        "modules": ["sce_module/libbad.prx", "sce_module/libflag.prx"],
        "flags": ["--trace-imports"],
        "custom": []
    }));

    assert!(status.success(), "helper failed: {stderr}");
    let done = events
        .iter()
        .find(|event| event["type"] == "done")
        .expect("a done event");
    assert_eq!(done["left_out"][0]["path"], "sce_module/libbad.prx");
    assert_eq!(done["left_out"][0]["reason"], "not_relinked");
    assert_eq!(
        done["flags"].as_array().unwrap().len(),
        0,
        "the refused option is dropped"
    );
    assert!(output.join("eboot").is_file());
    assert!(
        !source.join("sce_module/libbad.prx").exists(),
        "the module is removed for the retry"
    );
    assert!(
        events.iter().any(|event| event["type"] == "progress"),
        "progress reaches the launcher"
    );
    assert!(events.iter().any(|event| event["type"] == "log"));
}

#[test]
fn a_relinker_that_always_fails_is_an_error() {
    let directory = tempdir().unwrap();
    let source = source(directory.path(), false);
    let output = directory.path().join("out");
    let (status, events, stderr) = run(serde_json::json!({
        "id": "PPSA00002",
        "source": source,
        "output": output,
        "relinker": fake_relinker(directory.path(), true),
        "module_dirs": ["."],
        "modules": ["sce_module/libflag.prx"],
        "flags": [],
        "custom": []
    }));

    assert!(
        !status.success(),
        "the helper should exit non-zero: {stderr}"
    );
    let error = events
        .iter()
        .find(|event| event["type"] == "error")
        .expect("an error event");
    assert_eq!(error["cancelled"], false);
    assert!(error["message"].as_str().unwrap().contains("always fails"));
}
