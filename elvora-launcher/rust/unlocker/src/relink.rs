use crate::failure::ToolFailure;
use crate::progress::RelinkProgress;
use crate::protocol::{Event, LeftOut, RelinkJob};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;

/// What the launcher and the job share while the relinker runs: the child's pid for pause,
/// resume and cancel, and whether the job was started in the background band.
pub struct Shared {
    cancel: AtomicBool,
    paused: AtomicBool,
    child: Mutex<Option<u32>>,
    background: AtomicBool,
}

impl Shared {
    pub fn new(background: bool) -> Self {
        Self {
            cancel: AtomicBool::new(false),
            paused: AtomicBool::new(false),
            child: Mutex::new(None),
            background: AtomicBool::new(background),
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    pub fn pause(&self) {
        self.paused.store(true, Ordering::SeqCst);
        if let Some(pid) = *self.child.lock().unwrap() {
            signal(pid, libc::SIGSTOP);
        }
    }

    pub fn resume(&self) {
        self.paused.store(false, Ordering::SeqCst);
        if let Some(pid) = *self.child.lock().unwrap() {
            signal(pid, libc::SIGCONT);
        }
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
        if let Some(pid) = *self.child.lock().unwrap() {
            signal(pid, libc::SIGKILL);
        }
    }

    pub fn set_background(&self, on: bool) {
        self.background.store(on, Ordering::SeqCst);
        if let Some(pid) = *self.child.lock().unwrap() {
            set_background(pid, on);
        }
    }

    fn set_child(&self, pid: u32) {
        *self.child.lock().unwrap() = Some(pid);
        if self.paused.load(Ordering::SeqCst) {
            signal(pid, libc::SIGSTOP);
        }
        if self.background.load(Ordering::SeqCst) {
            set_background(pid, true);
        }
    }

    fn clear_child(&self) {
        *self.child.lock().unwrap() = None;
    }
}

fn signal(pid: u32, signal: libc::c_int) {
    unsafe {
        libc::kill(pid as libc::pid_t, signal);
    }
}

/// Puts the relinker in the system's background band (PRIO_DARWIN_PROCESS), or takes it out.
/// The same band `taskpolicy -b` and Installer.setBackground use.
fn set_background(pid: u32, on: bool) {
    const PRIO_DARWIN_PROCESS: libc::c_int = 4;
    const PRIO_DARWIN_BG: libc::c_int = 0x1000;
    unsafe {
        libc::setpriority(
            PRIO_DARWIN_PROCESS,
            pid as libc::id_t,
            if on { PRIO_DARWIN_BG } else { 0 },
        );
    }
}

#[derive(Debug)]
pub enum JobError {
    Failed(ToolFailure),
    Cancelled,
    Io(String),
    MissingOutput(PathBuf),
}

impl JobError {
    pub fn message(&self) -> String {
        match self {
            Self::Failed(failure) => failure.message(),
            Self::Cancelled => "the unlock was cancelled".to_string(),
            Self::Io(message) => message.clone(),
            Self::MissingOutput(path) => {
                format!("the relinker wrote no executable at {}", path.display())
            }
        }
    }

    pub fn cancelled(&self) -> bool {
        matches!(self, Self::Cancelled)
    }

    pub fn code(&self) -> Option<i32> {
        match self {
            Self::Failed(failure) => failure.code,
            _ => None,
        }
    }
}

/// What a successful relink made: the relinker's output folder, the modules left out, and the
/// options that were actually used (a refused option is dropped, as in the Swift installer).
pub struct Outcome {
    pub output: PathBuf,
    pub left_out: Vec<LeftOut>,
    pub flags: Vec<String>,
    pub custom: Vec<String>,
}

pub fn run_job(
    job: &RelinkJob,
    shared: &Arc<Shared>,
    emit: &dyn Fn(Event),
) -> Result<Outcome, JobError> {
    emit(Event::Started { id: job.id.clone() });
    if !job.relinker.is_file() {
        return Err(JobError::Io(format!(
            "the relinker was not found at {}",
            job.relinker.display()
        )));
    }
    if !job.source.is_dir() {
        return Err(JobError::Io(format!(
            "the source folder was not found at {}",
            job.source.display()
        )));
    }
    if let Some(parent) = job.output.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| JobError::Io(format!("cannot make {}: {error}", parent.display())))?;
    }

    let mut flags = job.flags.clone();
    let mut custom = job.custom.clone();
    let mut modules = job.modules.clone();
    let mut left_out = Vec::new();
    let mut progress = RelinkProgress::new();
    let mut attempts = 0;

    loop {
        attempts += 1;
        if attempts > 32 {
            return Err(JobError::Io(
                "the relinker kept failing; too many attempts".to_string(),
            ));
        }
        if shared.is_cancelled() {
            return Err(JobError::Cancelled);
        }
        if job.output.exists() {
            fs::remove_dir_all(&job.output).map_err(|error| {
                JobError::Io(format!("cannot clear {}: {error}", job.output.display()))
            })?;
        }
        fs::create_dir_all(&job.output).map_err(|error| {
            JobError::Io(format!("cannot make {}: {error}", job.output.display()))
        })?;

        match run_once(job, &flags, &custom, shared, emit, &mut progress)? {
            None => {
                let output = job.output.join("eboot");
                if !output.is_file() {
                    return Err(JobError::MissingOutput(output));
                }
                return Ok(Outcome {
                    output: job.output.clone(),
                    left_out,
                    flags,
                    custom,
                });
            }
            Some(failure) => {
                if let Some(module) = failure.failing_module(&job.source, &modules) {
                    let path = job.source.join(&module);
                    let _ = fs::remove_file(&path);
                    modules.retain(|candidate| candidate != &module);
                    let reason = failure.reason.clone();
                    emit(Event::Log {
                        id: job.id.clone(),
                        line: format!(
                            "{module}: the relinker could not convert it ({}); it is left out and the relink runs again without it",
                            reason.as_deref().unwrap_or("no reason given")
                        ),
                    });
                    left_out.push(LeftOut {
                        path: module,
                        reason: "not_relinked".to_string(),
                        detail: reason,
                    });
                    continue;
                }
                if !flags.is_empty() || !custom.is_empty() {
                    let used = flags
                        .iter()
                        .chain(custom.iter())
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(" ");
                    emit(Event::Log {
                        id: job.id.clone(),
                        line: format!(
                            "{}: the relinker stopped with {used} ({}); the game is rebuilt without it",
                            job.id,
                            failure.reason.as_deref().unwrap_or("no reason given")
                        ),
                    });
                    flags.clear();
                    custom.clear();
                    continue;
                }
                return Err(JobError::Failed(failure));
            }
        }
    }
}

fn run_once(
    job: &RelinkJob,
    flags: &[String],
    custom: &[String],
    shared: &Arc<Shared>,
    emit: &dyn Fn(Event),
    progress: &mut RelinkProgress,
) -> Result<Option<ToolFailure>, JobError> {
    let mut command = Command::new(&job.relinker);
    command.arg("--macos").arg("--to-rosetta");
    for flag in flags {
        command.arg(flag);
    }
    for directory in &job.module_dirs {
        command.arg("--module-dir").arg(directory);
    }
    for option in custom {
        command.arg(option);
    }
    command.arg("eboot.bin");
    command.arg(job.output.join("eboot"));
    command.current_dir(&job.source);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = command.spawn().map_err(|error| {
        JobError::Io(format!("cannot start {}: {error}", job.relinker.display()))
    })?;
    shared.set_child(child.id());

    let (sender, receiver) = mpsc::channel::<Segment>();
    if let Some(stdout) = child.stdout.take() {
        let sender = sender.clone();
        thread::spawn(move || read_segments(stdout, sender));
    }
    if let Some(stderr) = child.stderr.take() {
        let sender = sender.clone();
        thread::spawn(move || read_segments(stderr, sender));
    }
    drop(sender);

    let mut lines: Vec<String> = Vec::new();
    while let Ok(segment) = receiver.recv() {
        if shared.is_cancelled() {
            break;
        }
        if let Some(fraction) = progress.read(&segment.text) {
            emit(Event::Progress {
                id: job.id.clone(),
                fraction,
            });
        }
        if segment.newline {
            if lines.len() >= 400 {
                lines.remove(0);
            }
            lines.push(segment.text.clone());
            emit(Event::Log {
                id: job.id.clone(),
                line: segment.text,
            });
        }
    }

    let status = child
        .wait()
        .map_err(|error| JobError::Io(format!("cannot wait for the relinker: {error}")))?;
    shared.clear_child();
    if shared.is_cancelled() {
        return Err(JobError::Cancelled);
    }
    if status.success() {
        return Ok(None);
    }
    Ok(Some(ToolFailure::parse(status.code(), lines)))
}

struct Segment {
    text: String,
    newline: bool,
}

/// Splits a tool's output into the segments its progress display rewrites with carriage
/// returns: every segment goes to the progress parser, only a completed line to the log.
fn read_segments<R: Read>(mut reader: R, sender: mpsc::Sender<Segment>) {
    let mut pending: Vec<u8> = Vec::new();
    let mut rewritten: Option<String> = None;
    let mut buffer = [0u8; 8192];
    loop {
        let read = match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(_) => break,
        };
        for &byte in &buffer[..read] {
            if byte == b'\n' || byte == b'\r' {
                if !pending.is_empty() {
                    let text = String::from_utf8_lossy(&pending).into_owned();
                    pending.clear();
                    rewritten = Some(text.clone());
                    if sender
                        .send(Segment {
                            text,
                            newline: false,
                        })
                        .is_err()
                    {
                        return;
                    }
                }
                if byte == b'\n' {
                    if let Some(text) = rewritten.take() {
                        if sender
                            .send(Segment {
                                text,
                                newline: true,
                            })
                            .is_err()
                        {
                            return;
                        }
                    }
                }
            } else {
                pending.push(byte);
            }
        }
    }
    if !pending.is_empty() {
        let text = String::from_utf8_lossy(&pending).into_owned();
        let _ = sender.send(Segment {
            text,
            newline: true,
        });
    } else if let Some(text) = rewritten {
        let _ = sender.send(Segment {
            text,
            newline: true,
        });
    }
}

/// The module path as the launcher records it: / separators, no leading ./.
#[allow(dead_code)]
fn normalize(path: &Path) -> String {
    path.to_string_lossy()
        .replace('\\', "/")
        .trim_start_matches("./")
        .to_string()
}
