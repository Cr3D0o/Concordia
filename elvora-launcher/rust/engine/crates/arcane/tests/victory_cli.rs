//! End-to-end checks for the `arcane victory` process boundary.
//!
//! These run the real binary against a stand-in bridge script, so they cover
//! argument parsing, spawning, decoding and the `--json` envelope without
//! needing the GPL bridge binary or a game file.

#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Fixture {
    path: PathBuf,
}

impl Fixture {
    fn new(name: &str, output: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("arcane-victory-cli-{}-{name}", std::process::id()));
        fs::create_dir_all(&dir).expect("create fixture directory");
        let path = dir.join("bridge");
        fs::write(&path, format!("#!/bin/sh\ncat <<'JSON'\n{output}\nJSON\n"))
            .expect("write fixture bridge");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("make executable");
        Self { path }
    }

    /// A bridge that answers `info` and every other command with different
    /// canned reports.
    fn scripted(name: &str, info: &str, report: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("arcane-victory-cli-{}-{name}", std::process::id()));
        fs::create_dir_all(&dir).expect("create fixture directory");
        let info_path = dir.join("info.json");
        let report_path = dir.join("report.json");
        fs::write(&info_path, info).expect("write info report");
        fs::write(&report_path, report).expect("write command report");
        let path = dir.join("bridge");
        fs::write(
            &path,
            format!(
                "#!/bin/sh\ncase \"$1\" in\ninfo) cat '{}' ;;\n*) cat '{}' ;;\nesac\n",
                info_path.display(),
                report_path.display()
            ),
        )
        .expect("write fixture bridge");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("make executable");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if let Some(parent) = self.path.parent() {
            let _ = fs::remove_dir_all(parent);
        }
    }
}

#[test]
fn runtime_json_uses_the_same_envelope() {
    let blake = "a".repeat(64);
    let fixture = Fixture::scripted(
        "runtime",
        r#"{"protocol":1,"tool":"victory-bridge","tool_version":"9.9.9","command":"info","licence":"GPL-3.0-or-later","upstream":"fixture"}"#,
        &format!(
            r#"{{"protocol":1,"tool":"victory-bridge","tool_version":"9.9.9","command":"runtime","input":{{"path":"title.exe","bytes":64,"blake3":"{blake}"}},"build":{{"label":"Series 1.0.2.1","blake3":"{blake}","startup_archive":"appdata0.rpf","patches":[{{"rva":100,"original":"732e","replacement":"6690","present":true}}]}}}}"#
        ),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_arcane"))
        .arg("victory")
        .arg("runtime")
        .arg("title.exe")
        .arg("--json")
        .arg("--bridge")
        .arg(fixture.path())
        .output()
        .expect("run arcane");
    assert!(
        output.status.success(),
        "arcane failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("stdout is one JSON document");
    assert_eq!(value["command"], "runtime");
    assert_eq!(value["report"]["build"]["label"], "Series 1.0.2.1");
    assert_eq!(value["report"]["build"]["patches"][0]["rva"], 100);
    assert!(value.get("providers").is_none());
}

#[test]
fn info_json_uses_one_envelope() {
    let fixture = Fixture::new(
        "info",
        r#"{"protocol":1,"tool":"victory-bridge","tool_version":"9.9.9","command":"info","licence":"GPL-3.0-or-later","upstream":"fixture"}"#,
    );
    let output = Command::new(env!("CARGO_BIN_EXE_arcane"))
        .arg("victory")
        .arg("info")
        .arg("--json")
        .arg("--bridge")
        .arg(fixture.path())
        .output()
        .expect("run arcane");
    assert!(
        output.status.success(),
        "arcane failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("stdout is one JSON document");
    assert_eq!(value["protocol"], 1);
    assert_eq!(value["tool"], "victory-bridge");
    assert_eq!(value["command"], "info");
    assert_eq!(value["tool_version"], "9.9.9");
    assert_eq!(value["report"]["licence"], "GPL-3.0-or-later");
    assert_eq!(
        value["report"]["program"],
        fixture.path().display().to_string()
    );
    assert!(
        value.get("providers").is_none(),
        "providers must appear only with --check-providers"
    );
}
