use arcas_core::{inspect, InspectOptions, LauncherVersion};
use serde_json::json;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT: AtomicU64 = AtomicU64::new(1);

struct Fixture {
    root: PathBuf,
    files: BTreeMap<String, String>,
    version: String,
    engine: String,
    minimum: String,
    format: u32,
}

impl Fixture {
    fn make() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "arcas-core-{}-{stamp}-{sequence}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("root");
        let mut fixture = Self {
            root,
            files: BTreeMap::new(),
            version: "0.2.42-arm-nightly.20261123.1-d035bffef36c".into(),
            engine: "a".repeat(40),
            minimum: "0.2.15".into(),
            format: 1,
        };
        for directory in ["libs", "vulkan", "patches"] {
            fs::create_dir_all(fixture.root.join(directory)).expect("folder");
        }
        fixture.add("relinker", b"#!/bin/sh\nexit 0\n", true);
        let version = fixture.version.clone();
        fixture.add("version.txt", version.as_bytes(), false);
        fixture.add("libs/libTest.prx", b"\x7fELFtest", false);
        fixture.add("vulkan/libvulkan.1.dylib", b"vulkan", false);
        fixture.add("vulkan/libMoltenVK.dylib", b"moltenvk", false);
        fixture.add("vulkan/MoltenVK_icd.json", b"{}", false);
        fixture.add("patches/TEST.json", b"{}", false);
        fixture.write_manifest(&fixture.manifest());
        fixture
    }

    fn add(&mut self, name: &str, bytes: &[u8], executable: bool) {
        let path = self.root.join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("parent");
        }
        fs::write(&path, bytes).expect("file");
        if executable {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("mode");
            }
        }
        self.files.insert(name.to_string(), sha256(bytes));
    }

    fn manifest(&self) -> serde_json::Value {
        json!({
            "format": self.format,
            "version": self.version,
            "engineCommit": self.engine,
            "upstreamBase": null,
            "buildDate": "2026-11-23T11:46:26Z",
            "minimumLauncher": self.minimum,
            "files": self.files,
        })
    }

    fn write_manifest(&self, manifest: &serde_json::Value) {
        fs::write(
            self.root.join("toolkit.json"),
            serde_json::to_vec_pretty(manifest).expect("manifest"),
        )
        .expect("manifest write");
    }

    fn inspect(&self) -> Result<arcas_core::Report, arcas_core::ToolkitError> {
        inspect(&self.root, InspectOptions::default())
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn sha256(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[test]
fn accepts_a_complete_toolkit_and_reports_its_facts() {
    let fixture = Fixture::make();
    let report = fixture.inspect().expect("valid");
    assert_eq!(report.version, fixture.version);
    assert_eq!(report.manifest_files, fixture.files.len());
    assert_eq!(report.hashed_files, 0);
    assert_eq!(report.minimum_launcher.as_deref(), Some("0.2.15"));
}

#[test]
fn hashes_every_manifest_entry_in_full_mode() {
    let fixture = Fixture::make();
    let report = inspect(
        &fixture.root,
        InspectOptions {
            full: true,
            ..Default::default()
        },
    )
    .expect("valid");
    assert_eq!(report.manifest_files, 7);
    assert_eq!(report.hashed_files, 7);
}

#[test]
fn rejects_a_tampered_file_when_full() {
    let fixture = Fixture::make();
    fs::write(fixture.root.join("libs/libTest.prx"), b"changed").expect("tamper");
    assert!(inspect(
        &fixture.root,
        InspectOptions {
            full: true,
            ..Default::default()
        }
    )
    .is_err());
}

#[test]
fn rejects_a_manifest_version_that_differs_from_version_txt() {
    let fixture = Fixture::make();
    let mut manifest = fixture.manifest();
    manifest["version"] = json!("0.2.41-arm-nightly.20261123.1-d035bffef36c");
    fixture.write_manifest(&manifest);
    assert!(fixture.inspect().is_err());
}

#[test]
fn rejects_an_unsupported_manifest_format() {
    let fixture = Fixture::make();
    let mut manifest = fixture.manifest();
    manifest["format"] = json!(2);
    fixture.write_manifest(&manifest);
    assert!(fixture.inspect().is_err());
}

#[test]
fn accepts_the_older_format_zero() {
    let fixture = Fixture::make();
    let mut manifest = fixture.manifest();
    manifest["format"] = json!(0);
    fixture.write_manifest(&manifest);
    assert!(fixture.inspect().is_ok());
}

#[test]
fn rejects_a_negative_format() {
    let fixture = Fixture::make();
    let mut manifest = fixture.manifest();
    manifest["format"] = json!(-1);
    fixture.write_manifest(&manifest);
    assert!(fixture.inspect().is_err());
}

#[test]
fn accepts_a_local_version_label_that_is_not_numeric() {
    let mut fixture = Fixture::make();
    fixture.version = "local-0123456789ab".into();
    fs::write(fixture.root.join("version.txt"), &fixture.version).expect("version");
    fixture.write_manifest(&fixture.manifest());
    assert!(fixture.inspect().is_ok());
}

#[test]
fn rejects_a_newer_minimum_launcher() {
    let fixture = Fixture::make();
    let launcher = LauncherVersion::parse("0.1.99").expect("launcher");
    assert!(inspect(
        &fixture.root,
        InspectOptions {
            launcher: Some(launcher),
            ..Default::default()
        }
    )
    .is_err());
}

#[test]
fn accepts_a_launcher_that_meets_the_minimum() {
    let fixture = Fixture::make();
    let launcher = LauncherVersion::parse("0.2.15").expect("launcher");
    assert!(inspect(
        &fixture.root,
        InspectOptions {
            launcher: Some(launcher),
            ..Default::default()
        }
    )
    .is_ok());
}

#[test]
fn rejects_an_extra_file_that_is_not_in_the_manifest() {
    let fixture = Fixture::make();
    fs::write(fixture.root.join("libs/extra.prx"), b"extra").expect("extra");
    assert!(fixture.inspect().is_err());
}

#[test]
fn rejects_a_symlink_even_when_its_target_is_listed() {
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let fixture = Fixture::make();
        symlink(
            fixture.root.join("libs/libTest.prx"),
            fixture.root.join("libs/alias.prx"),
        )
        .expect("symlink");
        assert!(fixture.inspect().is_err());
    }
}

#[test]
fn rejects_a_manifest_entry_with_an_unsafe_path() {
    for unsafe_name in ["../escape", "libs//double.prx", "libs/./dot.prx"] {
        let fixture = Fixture::make();
        let mut manifest = fixture.manifest();
        manifest["files"][unsafe_name] = json!("0".repeat(64));
        fixture.write_manifest(&manifest);
        assert!(fixture.inspect().is_err(), "{unsafe_name} was accepted");
    }
}

#[test]
fn rejects_a_manifest_entry_that_does_not_exist() {
    let fixture = Fixture::make();
    let mut manifest = fixture.manifest();
    manifest["files"]["libs/missing.prx"] = json!("0".repeat(64));
    fixture.write_manifest(&manifest);
    assert!(fixture.inspect().is_err());
}

#[test]
fn a_manifest_that_omits_a_real_file_is_rejected() {
    let fixture = Fixture::make();
    let mut manifest = fixture.manifest();
    manifest["files"]
        .as_object_mut()
        .expect("files")
        .remove("patches/TEST.json");
    fixture.write_manifest(&manifest);
    assert!(fixture.inspect().is_err());
}

#[test]
fn rejects_a_manifest_entry_with_a_bad_hash() {
    let fixture = Fixture::make();
    let mut manifest = fixture.manifest();
    manifest["files"]["libs/libTest.prx"] = json!("not-a-hash");
    fixture.write_manifest(&manifest);
    assert!(fixture.inspect().is_err());
}

#[test]
fn rejects_a_toolkit_without_libs_or_prx_modules() {
    let fixture = Fixture::make();
    fs::remove_dir_all(fixture.root.join("libs")).expect("remove libs");
    assert!(fixture.inspect().is_err());
}

#[test]
fn rejects_a_relinker_that_is_not_executable() {
    let fixture = Fixture::make();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(
            fixture.root.join("relinker"),
            fs::Permissions::from_mode(0o644),
        )
        .expect("mode");
        assert!(fixture.inspect().is_err());
    }
}

#[test]
fn rejects_a_version_symlink_that_resolves_outside() {
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let fixture = Fixture::make();
        let outside = fixture.root.with_extension("outside");
        fs::write(&outside, b"outside").expect("outside");
        fs::remove_file(fixture.root.join("version.txt")).expect("remove version");
        symlink(&outside, fixture.root.join("version.txt")).expect("symlink");
        let result = fixture.inspect();
        let _ = fs::remove_file(&outside);
        assert!(result.is_err());
    }
}

#[test]
fn rejects_a_missing_manifest() {
    let fixture = Fixture::make();
    fs::remove_file(fixture.root.join("toolkit.json")).expect("remove manifest");
    assert!(fixture.inspect().is_err());
}

#[test]
fn rejects_a_manifest_whose_version_file_is_missing() {
    let fixture = Fixture::make();
    fs::remove_file(fixture.root.join("version.txt")).expect("remove version");
    assert!(fixture.inspect().is_err());
}

#[test]
fn accepts_a_manifest_without_engine_commit() {
    let fixture = Fixture::make();
    let mut manifest = fixture.manifest();
    manifest
        .as_object_mut()
        .expect("manifest")
        .remove("engineCommit");
    fixture.write_manifest(&manifest);
    assert!(fixture.inspect().is_ok());
}

#[test]
fn accepts_an_unreadable_launcher_like_the_launcher_does() {
    let fixture = Fixture::make();
    let launcher = LauncherVersion::parse_lossy("dev");
    assert!(inspect(
        &fixture.root,
        InspectOptions {
            launcher: Some(launcher),
            ..Default::default()
        }
    )
    .is_ok());
}

#[test]
fn nightly_is_older_than_its_release() {
    let release = LauncherVersion::parse("0.2.15").expect("release");
    let nightly = LauncherVersion::parse_lossy("0.2.15-nightly.20261123.1");
    assert!(nightly.is_older_than(&release));
    assert!(!release.is_older_than(&nightly));
}

#[test]
fn a_malformed_nightly_is_unreadable_not_a_valid_nightly() {
    let release = LauncherVersion::parse("0.2.15").expect("release");
    let malformed = LauncherVersion::parse_lossy("0.2.15-nightly.20261025.");
    assert!(!malformed.is_older_than(&release));
}

#[test]
fn a_git_describe_build_is_newer_than_its_tag() {
    let release = LauncherVersion::parse("0.2.15").expect("release");
    let build = LauncherVersion::parse_lossy("0.2.15-arm-766-gee1fab911");
    assert!(!build.is_older_than(&release));
    assert!(release.is_older_than(&build));
}

#[test]
fn exposes_the_launcher_version_comparison() {
    let old = LauncherVersion::parse("0.2.15").expect("old");
    let new = LauncherVersion::parse("0.2.42").expect("new");
    assert!(old.is_at_least(&old));
    assert!(new.is_at_least(&old));
    assert!(!old.is_at_least(&new));
    assert!(!LauncherVersion::parse("0.1.16")
        .expect("old")
        .is_at_least(&LauncherVersion::parse("0.2.15").expect("min")));
}
