//! A scripted stand-in for `omp --mode rpc`, for the client tests.
//!
//! It plays the transcript named by `FAKE_OMP_TRANSCRIPT`, one directive per
//! line, and ignores its arguments:
//!
//! - `<< {json}`: write this frame on stdout. The `id` of a `response` or
//!   `prompt_result` frame is replaced by the id of the command it was
//!   recorded against, so transcripts captured from the real omp replay
//!   against any client.
//! - `>> {json}`: read one line from stdin and check that it has every field
//!   of this object. A command's `id` is not compared but remembered.
//! - `!eof`: read stdin until it closes.
//! - `!stderr text`, `!sleep ms`, `!exit code`.
//! - Blank lines and lines starting with `#` are skipped.
//!
//! `FAKE_OMP_LOG` names a file that gets each line read (`>> `) and each
//! `extension_ui_request` written (`<< `).
//!
//! A mismatch is written to stderr and ends the process with code 99.

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::process::ExitCode;

use serde_json::Value;

fn fail(message: &str) -> ExitCode {
    eprintln!("fake-omp: {message}");
    ExitCode::from(99)
}

fn log(line: &str) {
    use std::io::Write as _;
    let Some(path) = std::env::var_os("FAKE_OMP_LOG") else {
        return;
    };
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(file, "{line}");
    }
}

fn main() -> ExitCode {
    let Some(path) = std::env::var_os("FAKE_OMP_TRANSCRIPT") else {
        return fail("FAKE_OMP_TRANSCRIPT is not set");
    };
    let script = match std::fs::read_to_string(&path) {
        Ok(script) => script,
        Err(err) => return fail(&format!("cannot read {}: {err}", path.to_string_lossy())),
    };
    let stdin = std::io::stdin();
    let mut input = stdin.lock().lines();
    let mut stdout = std::io::stdout().lock();
    let mut ids: HashMap<String, String> = HashMap::new();

    for line in script.lines() {
        let line = line.trim_end();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(frame) = line.strip_prefix("<< ") {
            let mut frame: Value = match serde_json::from_str(frame) {
                Ok(frame) => frame,
                Err(err) => return fail(&format!("bad frame in transcript: {err}")),
            };
            if (frame["type"] == "response" || frame["type"] == "prompt_result")
                && let Some(id) = frame["id"].as_str().and_then(|id| ids.get(id))
            {
                frame["id"] = Value::String(id.clone());
            }
            if frame["type"] == "extension_ui_request" {
                log(&format!("<< {frame}"));
            }
            if writeln!(stdout, "{frame}")
                .and_then(|()| stdout.flush())
                .is_err()
            {
                return ExitCode::from(1);
            }
        } else if let Some(expected) = line.strip_prefix(">> ") {
            let expected: Value = match serde_json::from_str(expected) {
                Ok(expected) => expected,
                Err(err) => return fail(&format!("bad expectation in transcript: {err}")),
            };
            let Some(Ok(got)) = input.next() else {
                return fail(&format!("stdin closed while expecting {expected}"));
            };
            log(&format!(">> {got}"));
            let got: Value = match serde_json::from_str(&got) {
                Ok(got) => got,
                Err(err) => return fail(&format!("client wrote invalid JSON ({err}): {got}")),
            };
            let is_command = expected["type"] != "extension_ui_response";
            let Some(fields) = expected.as_object() else {
                return fail("an expectation must be an object");
            };
            for (key, value) in fields {
                if key == "id" && is_command {
                    if let (Some(recorded), Some(actual)) = (value.as_str(), got[key].as_str()) {
                        ids.insert(recorded.to_owned(), actual.to_owned());
                    }
                    continue;
                }
                if &got[key] != value {
                    return fail(&format!("expected {key} = {value}, got {got}"));
                }
            }
        } else if line == "!eof" {
            for line in input.by_ref() {
                if line.is_err() {
                    break;
                }
            }
        } else if let Some(text) = line.strip_prefix("!stderr ") {
            eprintln!("{text}");
        } else if let Some(ms) = line.strip_prefix("!sleep ") {
            let ms = ms.parse().unwrap_or(0);
            std::thread::sleep(std::time::Duration::from_millis(ms));
        } else if let Some(code) = line.strip_prefix("!exit ") {
            return ExitCode::from(code.parse::<u8>().unwrap_or(1));
        } else {
            return fail(&format!("unknown directive: {line}"));
        }
    }
    // The real omp exits when stdin closes.
    for line in input {
        if line.is_err() {
            break;
        }
    }
    ExitCode::SUCCESS
}
