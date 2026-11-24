use super::archive::{Archive, ConversionInput, CONVERSION_LIMIT};
use super::batch::{batch_memory_estimate, batch_output_directory, MEMORY_LIMIT};
use super::libraries;
use super::msg::{plain, t, tp, Msg, Result};
use super::package::{package, Converted, Writer};
use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;

pub type Emit = Arc<dyn Fn(Value) + Send + Sync>;

static STAGING: AtomicU64 = AtomicU64::new(0);

pub struct WorkerHandle {
    sender: Sender<Value>,
    cancel: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
}

impl WorkerHandle {
    pub fn post(&self, message: Value) {
        let _ = self.sender.send(message);
    }

    pub fn terminate(&self) {
        self.cancel.store(true, Ordering::Relaxed);
        if let Some(child) = self.child.lock().unwrap().as_mut() {
            let _ = child.kill();
        }
    }
}

struct Input {
    name: String,
    path: PathBuf,
}

struct State {
    inputs: Vec<Input>,
    summaries: Vec<Value>,
    archive: Option<Archive>,
}

struct Reporter {
    emit: Emit,
    last: Option<Instant>,
    last_phase: String,
}

impl Reporter {
    fn report(&mut self, event: Value) {
        let phase = event.get("phase").or_else(|| event.get("stage")).map(Value::to_string).unwrap_or_default();
        let message = event.get("message").is_some();
        let finished = event.get("completed").is_some() && event.get("completed") == event.get("total");
        let now = Instant::now();
        if !message && phase == self.last_phase && !finished && self.last.is_some_and(|last| now.duration_since(last).as_millis() < 80) {
            return;
        }
        self.last = Some(now);
        self.last_phase = phase;
        let mut out = json!({ "type": "progress" });
        if let (Some(out), Some(event)) = (out.as_object_mut(), event.as_object()) {
            out.extend(event.clone());
        }
        (self.emit)(out);
    }

    fn reset(&mut self) {
        self.last = None;
        self.last_phase.clear();
    }
}

pub fn relinker_path() -> Option<PathBuf> {
    if let Ok(path) = std::env::var("ANYPS5_RELINKER") {
        let path = PathBuf::from(path);
        return path.is_file().then_some(path);
    }
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let home = std::env::var("HOME").unwrap_or_default();
    [
        dir.join("relinker"),
        dir.join("../Resources/relinker"),
        PathBuf::from(home).join("Developer/AnyPS5/build-relinker/core/relinker/relinker"),
    ]
    .into_iter()
    .find(|path| path.is_file())
}

pub fn spawn(emit: Emit) -> WorkerHandle {
    let (sender, receiver) = channel::<Value>();
    let cancel = Arc::new(AtomicBool::new(false));
    let child = Arc::new(Mutex::new(None));
    let handle = WorkerHandle { sender, cancel: cancel.clone(), child: child.clone() };
    thread::spawn(move || {
        let mut state = State { inputs: Vec::new(), summaries: Vec::new(), archive: None };
        let mut reporter = Reporter { emit: emit.clone(), last: None, last_phase: String::new() };
        while let Ok(message) = receiver.recv() {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let result = match message["type"].as_str() {
                Some("inspect") => inspect(&mut state, &message, &mut reporter),
                Some("convert") => convert(&mut state, &message, &mut reporter, &cancel, &child),
                _ => Err(t("unknownWorkerRequest")),
            };
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            if let Err(error) = result {
                emit(json!({ "type": "error", "message": error.0 }));
            }
        }
    });
    handle
}

fn inspect(state: &mut State, message: &Value, reporter: &mut Reporter) -> Result<()> {
    state.archive = None;
    state.summaries.clear();
    state.inputs = message["inputs"]
        .as_array()
        .map(|inputs| {
            inputs
                .iter()
                .filter_map(|input| Some(Input { name: input["name"].as_str()?.to_string(), path: PathBuf::from(input["path"].as_str()?) }))
                .collect()
        })
        .unwrap_or_default();
    if state.inputs.is_empty() {
        return Err(t("chooseAtLeastOne"));
    }
    let count = state.inputs.len();
    for index in 0..count {
        let (name, path) = (state.inputs[index].name.clone(), state.inputs[index].path.clone());
        reporter.reset();
        let mut archive = Archive::open(&path, &name).map_err(|e| e.prefixed(&name))?;
        let summary = archive
            .inspect(&mut |event| {
                let mut event = event;
                event["appIndex"] = json!(index);
                event["appCount"] = json!(count);
                event["appName"] = json!(name);
                reporter.report(event);
            })
            .map_err(|e| e.prefixed(&name))?;
        state.summaries.push(summary.clone());
        if count == 1 {
            state.archive = Some(archive);
        }
        (reporter.emit)(json!({ "type": "inspected", "index": index, "count": count, "name": name, "summary": summary }));
    }
    (reporter.emit)(json!({ "type": "inspection-complete", "count": count }));
    Ok(())
}

fn staging_dir() -> PathBuf {
    std::env::temp_dir().join(format!("anyps5-{}-{}", std::process::id(), STAGING.fetch_add(1, Ordering::Relaxed)))
}

fn relink(
    input: &ConversionInput,
    target: &str,
    to_intel: bool,
    staging: &Path,
    report: &mut dyn FnMut(Value),
    cancel: &AtomicBool,
    child_slot: &Mutex<Option<Child>>,
) -> Result<Converted> {
    let relinker = relinker_path().ok_or_else(|| plain("The native relinker was not found. Build it with -DANYPS5_RELINKER_ONLY=ON or set ANYPS5_RELINKER."))?;
    let source = staging.join("in");
    let output = staging.join("out");
    fs::create_dir_all(&source)?;
    fs::create_dir_all(&output)?;
    fs::write(source.join(&input.name), &input.executable)?;
    for (name, bytes) in &input.modules {
        let path = source.join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, bytes)?;
    }
    if let Some(icon) = &input.icon {
        fs::create_dir_all(source.join("sce_sys"))?;
        fs::write(source.join("sce_sys/icon0.png"), icon)?;
    }
    let mut command = Command::new(relinker);
    if target == "windows" {
        command.args(["--windows", "--windows-diagnostics"]);
    }
    if to_intel {
        command.arg("--to-intel");
    }
    command.arg(source.join(&input.name)).arg(output.join(&input.output_name));
    command.current_dir(staging).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn()?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    *child_slot.lock().unwrap() = Some(child);
    if cancel.load(Ordering::Relaxed) {
        if let Some(child) = child_slot.lock().unwrap().as_mut() {
            let _ = child.kill();
        }
    }
    let errors = Arc::new(Mutex::new(Vec::<String>::new()));
    let error_lines = errors.clone();
    let err_thread = thread::spawn(move || {
        let mut lines = Vec::new();
        if let Some(stderr) = stderr {
            for line in BufReader::new(stderr).lines().map_while(std::result::Result::ok) {
                lines.push(line);
            }
        }
        *error_lines.lock().unwrap() = lines;
    });
    if let Some(stdout) = stdout {
        for line in BufReader::new(stdout).lines().map_while(std::result::Result::ok) {
            if !line.trim().is_empty() {
                report(json!({ "phase": { "$t": "phaseLoadingConverter" }, "message": line }));
            }
        }
    }
    let _ = err_thread.join();
    let status = child_slot.lock().unwrap().take().map(|mut child| child.wait()).transpose()?;
    if cancel.load(Ordering::Relaxed) {
        return Err(t("cancelled"));
    }
    let errors = errors.lock().unwrap().clone();
    for line in &errors {
        if !line.trim().is_empty() {
            report(json!({ "phase": { "$t": "phaseLoadingConverter" }, "message": line }));
        }
    }
    if !status.is_some_and(|s| s.success()) {
        let reason = errors
            .iter()
            .rev()
            .find_map(|line| line.strip_prefix("FAIL: ").map(str::to_string))
            .or_else(|| errors.iter().rev().find(|line| !line.trim().is_empty()).cloned())
            .unwrap_or_else(|| "The relinker stopped without a message".into());
        return Err(plain(reason));
    }
    let executable = output.join(&input.output_name);
    if !executable.is_file() {
        return Err(plain("The relinker did not write an executable"));
    }
    let diagnostics = Some(output.join("windows-diagnostics-imports.txt")).filter(|path| path.is_file());
    let mut modules = Vec::new();
    collect(&output.join("app0"), "app0", &mut modules)?;
    modules.sort();
    Ok(Converted { executable, diagnostics, modules })
}

fn collect(dir: &Path, base: &str, out: &mut Vec<(String, PathBuf)>) -> Result<()> {
    let Ok(entries) = fs::read_dir(dir) else { return Ok(()) };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = format!("{base}/{}", entry.file_name().to_string_lossy());
        if path.is_dir() {
            collect(&path, &name, out)?;
        } else {
            out.push((name, path));
        }
    }
    Ok(())
}

fn dir_size(path: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(path) else { return 0 };
    entries
        .flatten()
        .map(|entry| {
            let path = entry.path();
            if path.is_dir() {
                dir_size(&path)
            } else {
                entry.metadata().map(|m| m.len()).unwrap_or(0)
            }
        })
        .sum()
}

fn convert(state: &mut State, message: &Value, reporter: &mut Reporter, cancel: &AtomicBool, child: &Mutex<Option<Child>>) -> Result<()> {
    let target = message["target"].as_str().unwrap_or_default().to_string();
    let mode = message["mode"].as_str().unwrap_or_default().to_string();
    let to_intel = message["toIntel"].as_bool().unwrap_or(false);
    if target != "linux" && target != "windows" {
        return Err(tp("unsupportedTarget", json!({ "target": target })));
    }
    if !["memory", "zip", "disk"].contains(&mode.as_str()) {
        return Err(t("unknownSaveMode"));
    }
    if target == "windows" && mode == "disk" {
        return Err(t("windowsFolderUnavailable"));
    }
    if state.inputs.is_empty() || state.summaries.len() != state.inputs.len() {
        return Err(t("inspectBeforeConvert"));
    }
    if state.inputs.len() > 1 && mode == "disk" {
        return Err(t("batchRequiresZip"));
    }
    for summary in &state.summaries {
        let selected = summary[if target == "windows" { "windowsSelectedBytes" } else { "selectedBytes" }].as_u64().unwrap_or(0);
        if target == "windows" && summary["windowsIconTooLarge"].as_bool() == Some(true) {
            return Err(t("iconTooLargeHint"));
        }
        if selected > CONVERSION_LIMIT {
            return Err(tp("selectedTooLarge", json!({ "target": target })));
        }
    }
    let destination = message["save"]["path"].as_str().map(PathBuf::from);
    let mut report = |event: Value| reporter.report(event);
    let libraries = libraries::download(&target, &mut report, cancel)?;
    if mode == "memory" && batch_memory_estimate(&state.summaries, &target, libraries.expanded_bytes)? > MEMORY_LIMIT {
        return Err(t("memoryBudgetExceeded"));
    }
    report(json!({ "phase": { "$t": "phaseLoadingConverter" } }));

    let output_file = match mode.as_str() {
        "memory" => staging_dir().with_extension("zip"),
        _ => destination.clone().ok_or_else(|| t("noOutputFolderOpen"))?,
    };
    let partial = output_file.with_extension("zip.partial");
    let mut writer = if mode == "disk" { Writer::Dir(output_file.clone()) } else { Writer::zip(&partial)? };
    let count = state.inputs.len();
    let mut output_name = "anyps5-apps".to_string();
    let outcome = (|| -> Result<()> {
        for index in 0..count {
            let name = state.inputs[index].name.clone();
            let path = state.inputs[index].path.clone();
            reporter.reset();
            let mut item_report = |event: Value| {
                let mut event = event;
                event["appIndex"] = json!(index);
                event["appCount"] = json!(count);
                event["appName"] = json!(name);
                reporter.report(event);
            };
            let staging = staging_dir();
            let result = (|| -> Result<String> {
                let mut archive = match state.archive.take() {
                    Some(archive) => archive,
                    None => {
                        let mut archive = Archive::open(&path, &name)?;
                        archive.inspect(&mut item_report)?;
                        archive
                    }
                };
                let input = archive.conversion_input(&target, &mut item_report)?;
                let converted = relink(&input, &target, to_intel, &staging, &mut item_report, cancel, child)?;
                let prefix = (count > 1).then(|| format!("{}/", batch_output_directory(&name, index)));
                package(&mut archive, &converted, &input.output_name, &libraries.path, &mut writer, prefix.as_deref(), &mut item_report, cancel)?;
                Ok(input.output_name)
            })();
            let _ = fs::remove_dir_all(&staging);
            let produced = result.map_err(|e: Msg| if e.key() == Some("cancelled") { e } else { e.prefixed(&name) })?;
            if count == 1 {
                output_name = produced;
            }
        }
        Ok(())
    })();
    if let Err(error) = outcome {
        drop(writer);
        let _ = fs::remove_file(&partial);
        return Err(error);
    }
    writer.finish()?;
    let size = if mode == "disk" {
        dir_size(&output_file)
    } else {
        fs::rename(&partial, &output_file)?;
        fs::metadata(&output_file)?.len()
    };
    if mode == "memory" && size > MEMORY_LIMIT {
        let _ = fs::remove_file(&output_file);
        return Err(t("compressedTooLarge"));
    }
    let blob = (mode == "memory").then(|| output_file.to_string_lossy().into_owned());
    (reporter.emit)(json!({
        "type": "complete",
        "mode": mode,
        "blobPath": blob,
        "outputName": output_name,
        "size": size,
        "release": libraries.tag,
        "apps": count,
    }));
    state.inputs.clear();
    state.summaries.clear();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    use std::time::Duration;
    use zip::write::SimpleFileOptions;

    static ENVIRONMENT: Mutex<()> = Mutex::new(());

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("anyps5-job-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn game_zip(dir: &Path) -> PathBuf {
        let path = dir.join("game.zip");
        let mut writer = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        for (name, bytes) in [("eboot.bin", &b"\x7fELFexe"[..]), ("sce_module/libc.prx", b"\x7fELFmod"), ("sce_sys/param.json", b"{}")] {
            writer.start_file(name, SimpleFileOptions::default()).unwrap();
            writer.write_all(bytes).unwrap();
        }
        writer.finish().unwrap();
        path
    }

    fn stub(dir: &Path, body: &str) -> PathBuf {
        let path = dir.join("relinker-stub");
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    fn input(dir: &Path, target: &str) -> ConversionInput {
        let mut archive = Archive::open(&game_zip(dir), "game.zip").unwrap();
        archive.inspect(&mut |_| {}).unwrap();
        archive.conversion_input(target, &mut |_| {}).unwrap()
    }

    fn events() -> (Emit, Arc<Mutex<Vec<Value>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = seen.clone();
        (Arc::new(move |event| sink.lock().unwrap().push(event)), seen)
    }

    fn wait_for(seen: &Arc<Mutex<Vec<Value>>>, done: impl Fn(&[Value]) -> bool) -> Vec<Value> {
        for _ in 0..200 {
            let now = seen.lock().unwrap().clone();
            if done(&now) {
                return now;
            }
            thread::sleep(Duration::from_millis(25));
        }
        panic!("no matching event within five seconds: {:?}", seen.lock().unwrap());
    }

    fn of_type<'a>(events: &'a [Value], kind: &str) -> Vec<&'a Value> {
        events.iter().filter(|event| event["type"] == kind).collect()
    }

    fn inspect_message(path: &Path) -> Value {
        json!({ "type": "inspect", "inputs": [{ "name": "game.zip", "path": path.to_string_lossy() }] })
    }

    #[test]
    fn inspecting_reports_the_app_then_completion() {
        let dir = scratch("inspect");
        let (emit, seen) = events();
        let worker = spawn(emit);
        worker.post(inspect_message(&game_zip(&dir)));
        let now = wait_for(&seen, |events| !of_type(events, "inspection-complete").is_empty());
        let inspected = of_type(&now, "inspected");
        assert_eq!(inspected.len(), 1);
        assert_eq!(inspected[0]["name"], "game.zip");
        assert_eq!(inspected[0]["summary"]["name"], "eboot.bin");
        assert_eq!(inspected[0]["summary"]["modules"], 1);
        assert_eq!(of_type(&now, "inspection-complete")[0]["count"], 1);
        assert!(of_type(&now, "error").is_empty());
        worker.terminate();
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn inspecting_without_a_file_is_an_error() {
        let (emit, seen) = events();
        let worker = spawn(emit);
        worker.post(json!({ "type": "inspect", "inputs": [] }));
        let now = wait_for(&seen, |events| !of_type(events, "error").is_empty());
        assert_eq!(of_type(&now, "error")[0]["message"]["$t"], "chooseAtLeastOne");
        worker.terminate();
    }

    #[test]
    fn a_broken_archive_names_the_file_in_its_error() {
        let dir = scratch("broken");
        let path = dir.join("bad.zip");
        fs::write(&path, b"not a zip").unwrap();
        let (emit, seen) = events();
        let worker = spawn(emit);
        worker.post(json!({ "type": "inspect", "inputs": [{ "name": "bad.zip", "path": path.to_string_lossy() }] }));
        let now = wait_for(&seen, |events| !of_type(events, "error").is_empty());
        assert_eq!(of_type(&now, "error")[0]["message"]["$t"], "errorPrefixed");
        assert_eq!(of_type(&now, "error")[0]["message"]["p"]["name"], "bad.zip");
        worker.terminate();
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn converting_before_inspecting_is_refused() {
        let (emit, seen) = events();
        let worker = spawn(emit);
        worker.post(json!({ "type": "convert", "target": "linux", "mode": "zip" }));
        let now = wait_for(&seen, |events| !of_type(events, "error").is_empty());
        assert_eq!(of_type(&now, "error")[0]["message"]["$t"], "inspectBeforeConvert");
        worker.terminate();
    }

    #[test]
    fn a_conversion_is_validated_before_anything_is_downloaded() {
        let dir = scratch("validate");
        let (emit, seen) = events();
        let worker = spawn(emit);
        worker.post(inspect_message(&game_zip(&dir)));
        wait_for(&seen, |events| !of_type(events, "inspection-complete").is_empty());
        for (target, mode, key) in [("macos", "zip", "unsupportedTarget"), ("linux", "somewhere", "unknownSaveMode"), ("windows", "disk", "windowsFolderUnavailable")] {
            let before = of_type(&seen.lock().unwrap(), "error").len();
            worker.post(json!({ "type": "convert", "target": target, "mode": mode }));
            let now = wait_for(&seen, |events| of_type(events, "error").len() > before);
            assert_eq!(of_type(&now, "error")[before]["message"]["$t"], key, "{target} {mode}");
        }
        assert!(seen.lock().unwrap().iter().all(|event| event["phase"]["$t"] != "phaseDownloadingLibraries"));
        worker.terminate();
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn an_unknown_request_is_an_error() {
        let (emit, seen) = events();
        let worker = spawn(emit);
        worker.post(json!({ "type": "launch" }));
        let now = wait_for(&seen, |events| !of_type(events, "error").is_empty());
        assert_eq!(of_type(&now, "error")[0]["message"]["$t"], "unknownWorkerRequest");
        worker.terminate();
    }

    #[test]
    fn the_relinker_environment_variable_must_name_a_real_file() {
        let _guard = ENVIRONMENT.lock().unwrap_or_else(|e| e.into_inner());
        let dir = scratch("env");
        let real = stub(&dir, "exit 0");
        std::env::set_var("ANYPS5_RELINKER", &real);
        assert_eq!(relinker_path(), Some(real));
        std::env::set_var("ANYPS5_RELINKER", dir.join("missing"));
        assert_eq!(relinker_path(), None);
        std::env::remove_var("ANYPS5_RELINKER");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_relinker_run_collects_the_executable_and_its_modules() {
        let _guard = ENVIRONMENT.lock().unwrap_or_else(|e| e.into_inner());
        let dir = scratch("relink");
        let script = r#"for last; do :; done
out=$(dirname "$last")
printf EXE > "$last"
mkdir -p "$out/app0/sce_module"
printf MOD > "$out/app0/sce_module/libc.prx"
echo "$@" > "$PWD/arguments.txt"
echo relinking"#;
        std::env::set_var("ANYPS5_RELINKER", stub(&dir, script));
        let staging = dir.join("staging");
        let mut lines = Vec::new();
        let converted = relink(&input(&dir, "windows"), "windows", true, &staging, &mut |event| lines.push(event), &AtomicBool::new(false), &Mutex::new(None)).unwrap();
        assert_eq!(fs::read(&converted.executable).unwrap(), b"EXE");
        assert_eq!(converted.modules.len(), 1);
        assert_eq!(converted.modules[0].0, "app0/sce_module/libc.prx");
        assert_eq!(fs::read(&converted.modules[0].1).unwrap(), b"MOD");
        assert!(lines.iter().any(|line| line["message"] == "relinking"));
        let arguments = fs::read_to_string(staging.join("arguments.txt")).unwrap();
        assert!(arguments.starts_with("--windows --windows-diagnostics --to-intel "), "{arguments}");
        assert!(arguments.contains("/in/eboot"), "{arguments}");
        std::env::remove_var("ANYPS5_RELINKER");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_failing_relinker_reports_its_own_reason() {
        let _guard = ENVIRONMENT.lock().unwrap_or_else(|e| e.into_inner());
        let dir = scratch("fail");
        std::env::set_var("ANYPS5_RELINKER", stub(&dir, "echo 'noise' >&2\necho 'FAIL: unsupported opcode' >&2\nexit 3"));
        let error = relink(&input(&dir, "linux"), "linux", false, &dir.join("staging"), &mut |_| {}, &AtomicBool::new(false), &Mutex::new(None)).unwrap_err();
        assert_eq!(error, plain("unsupported opcode"));
        std::env::set_var("ANYPS5_RELINKER", stub(&dir, "exit 1"));
        let error = relink(&input(&dir, "linux"), "linux", false, &dir.join("staging2"), &mut |_| {}, &AtomicBool::new(false), &Mutex::new(None)).unwrap_err();
        assert_eq!(error, plain("The relinker stopped without a message"));
        std::env::remove_var("ANYPS5_RELINKER");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_relinker_that_writes_nothing_is_an_error() {
        let _guard = ENVIRONMENT.lock().unwrap_or_else(|e| e.into_inner());
        let dir = scratch("nothing");
        std::env::set_var("ANYPS5_RELINKER", stub(&dir, "exit 0"));
        let error = relink(&input(&dir, "linux"), "linux", false, &dir.join("staging"), &mut |_| {}, &AtomicBool::new(false), &Mutex::new(None)).unwrap_err();
        assert_eq!(error, plain("The relinker did not write an executable"));
        std::env::remove_var("ANYPS5_RELINKER");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_missing_relinker_says_how_to_get_one() {
        let _guard = ENVIRONMENT.lock().unwrap_or_else(|e| e.into_inner());
        let dir = scratch("absent");
        std::env::set_var("ANYPS5_RELINKER", dir.join("nope"));
        let error = relink(&input(&dir, "linux"), "linux", false, &dir.join("staging"), &mut |_| {}, &AtomicBool::new(false), &Mutex::new(None)).unwrap_err();
        assert!(error.to_string().contains("ANYPS5_RELINKER"), "{error}");
        std::env::remove_var("ANYPS5_RELINKER");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn cancelling_stops_a_running_relinker() {
        let _guard = ENVIRONMENT.lock().unwrap_or_else(|e| e.into_inner());
        let dir = scratch("cancel");
        std::env::set_var("ANYPS5_RELINKER", stub(&dir, "sleep 30"));
        let started = Instant::now();
        let error = relink(&input(&dir, "linux"), "linux", false, &dir.join("staging"), &mut |_| {}, &AtomicBool::new(true), &Mutex::new(None)).unwrap_err();
        assert_eq!(error.key(), Some("cancelled"));
        assert!(started.elapsed() < Duration::from_secs(10));
        std::env::remove_var("ANYPS5_RELINKER");
        let _ = fs::remove_dir_all(dir);
    }
}
