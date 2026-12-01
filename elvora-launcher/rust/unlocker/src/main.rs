mod failure;
mod progress;
mod protocol;
mod relink;

use protocol::{Command, Event};
use std::io::{self, BufRead, Write};
use std::sync::Arc;

fn emit(event: &Event) {
    let stdout = io::stdout();
    let mut output = stdout.lock();
    if serde_json::to_writer(&mut output, event).is_ok() {
        let _ = output.write_all(b"\n");
    }
    let _ = output.flush();
}

fn fail(id: &str, message: &str) -> ! {
    emit(&Event::Error {
        id: id.to_string(),
        message: message.to_string(),
        code: None,
        cancelled: false,
    });
    std::process::exit(2);
}

fn main() {
    let stdin = io::stdin();
    let mut first = String::new();
    if stdin.lock().read_line(&mut first).is_err() || first.trim().is_empty() {
        fail("", "no command was sent");
    }
    let command: Command = match serde_json::from_str(first.trim()) {
        Ok(command) => command,
        Err(error) => fail("", &format!("the command is not valid JSON: {error}")),
    };
    let job = match command {
        Command::Relink { job } => job,
        _ => fail("", "the first command must be a relink"),
    };
    let id = job.id.clone();
    let shared = Arc::new(relink::Shared::new(job.background));

    // Pause, resume, cancel and background changes arrive while the relinker runs. EOF only
    // ends the reader: the job already started finishes, so a launcher that closes stdin after
    // its command (or a test) still gets the result.
    let control = shared.clone();
    std::thread::spawn(move || {
        let stdin = io::stdin();
        let mut line = String::new();
        loop {
            line.clear();
            match stdin.lock().read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            let Ok(command) = serde_json::from_str::<Command>(line.trim()) else {
                continue;
            };
            match command {
                Command::Pause => control.pause(),
                Command::Resume => control.resume(),
                Command::Cancel => control.cancel(),
                Command::Background { on } => control.set_background(on),
                Command::Relink { .. } => {}
            }
        }
    });

    match relink::run_job(&job, &shared, &|event| emit(&event)) {
        Ok(outcome) => emit(&Event::Done {
            id,
            output: outcome.output.to_string_lossy().into_owned(),
            left_out: outcome.left_out,
            flags: outcome.flags,
            custom: outcome.custom,
        }),
        Err(error) => {
            emit(&Event::Error {
                id,
                message: error.message(),
                code: error.code(),
                cancelled: error.cancelled(),
            });
            if !error.cancelled() {
                std::process::exit(1);
            }
        }
    }
}
