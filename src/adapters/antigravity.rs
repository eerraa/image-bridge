//! Experimental reference adapter that drives the signed-in Antigravity CLI (`agy`).
//!
//! The print-mode flags and JSON fields used here are documented by Antigravity. Image
//! generation in print mode is not, and neither is the folder where images appear. The
//! adapter therefore reports anything short of a found image as `uncertain`, which stops
//! the fallback chain. It never passes `--dangerously-skip-permissions`.
//!
//! `agy` may leave the image to a subagent, which is a conversation with a folder of its
//! own. Only the event stream names those conversations.
//!
//! With several accounts, the next one is tried only after a limit was reported and no image
//! exists. Every other failure stops here, as it would with a single account.

use super::{AdapterRequest, AdapterResponse, ErrorCode, RunError, run_program};
use crate::accounts::{self, Account};
use crate::config::Config;
use crate::images::Image;
use crate::paths::Paths;
use crate::util::{clean, now_unix, sha256_hex};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

const REFUSED: &str = "IMAGE_REQUEST_REFUSED";
const LIMITED: &str = "IMAGE_LIMIT_REACHED";
const NO_CAPACITY: &str = "IMAGE_SERVER_NO_CAPACITY";
/// Google's own words, in case the agent repeats them instead of the mark above.
const NO_CAPACITY_ERROR: &str = "No capacity available for model";
/// How long an account rests after its image limit. `agy` does not say when it ends.
const REST_SECS: u64 = 3600;
/// An image can take minutes, so no account is started with less time than this.
const SHORTEST_TRY: Duration = Duration::from_secs(60);

fn error(code: ErrorCode, message: impl Into<String>) -> AdapterResponse {
    AdapterResponse::Error {
        code,
        message: message.into(),
    }
}

enum Attempt {
    Finished(AdapterResponse),
    /// The account cannot make images now, and none was made.
    Limit,
}

pub fn handle(request: &AdapterRequest, agy: &str) -> AdapterResponse {
    let count = request.options.get("n").and_then(Value::as_u64);
    if count.unwrap_or(1) != 1 || request.mask.is_some() {
        return error(
            ErrorCode::Unavailable,
            "this adapter supports one image per request and no mask",
        );
    }
    let Some(program) = accounts::find_agy(agy) else {
        return error(ErrorCode::Unavailable, "the Antigravity CLI was not found");
    };
    let limit = std::env::var("IMAGE_BRIDGE_TIMEOUT_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(540)
        .saturating_sub(10)
        .max(5);
    let deadline = Instant::now() + Duration::from_secs(limit);
    let loaded = Paths::resolve().and_then(|paths| {
        let config = Config::load(&paths.config_file)?;
        let on = config
            .providers
            .iter()
            .any(|p| p.enabled && accounts::agy_of(p).is_some());
        Ok((paths, config.accounts, on))
    });
    let (paths, mut accounts, on) = match loaded {
        Ok(loaded) => loaded,
        Err(e) => return error(ErrorCode::Unavailable, e.message),
    };
    // The user may have removed the last account while an earlier provider was busy.
    if accounts.is_empty() && !on {
        return error(
            ErrorCode::Unavailable,
            "this fallback is turned off and has no account; choose accounts with `image-bridge setup`",
        );
    }
    if accounts.is_empty() {
        accounts.push(Account::current("agy"));
    }
    let states = accounts::check_all(&accounts, &program);
    let (order, mut left_out) =
        accounts::order(&accounts, &states, &accounts::resting(&paths), now_unix());
    for (position, account) in order.into_iter().enumerate() {
        let left = deadline.saturating_duration_since(Instant::now());
        if position > 0 && left < SHORTEST_TRY {
            left_out.push("there was no time left for the other accounts".into());
            break;
        }
        match attempt(request, &program, account, left) {
            Attempt::Finished(response) => return response,
            Attempt::Limit => {
                accounts::rest(&paths, &account.id, now_unix() + REST_SECS);
                left_out.push(format!("'{}' reached its image limit", account.id));
            }
        }
    }
    error(
        ErrorCode::Unavailable,
        format!(
            "no Antigravity account can make an image now: {}",
            left_out.join("; ")
        ),
    )
}

fn attempt(request: &AdapterRequest, agy: &Path, account: &Account, left: Duration) -> Attempt {
    let error = |code, message: String| Attempt::Finished(error(code, message));
    let limit = left.as_secs().max(5);
    let mut command = account.command(agy);
    command.args([
        "--print",
        &instructions(request),
        "--output-format",
        "stream-json",
        "--print-timeout",
        &format!("{limit}s"),
        "--disable-slash-commands",
        // A shared server would not inherit the variable that stops nested requests.
        "--no-server",
    ]);
    let started = SystemTime::now();
    let finished = match run_program(command, Vec::new(), Duration::from_secs(limit + 5)) {
        Ok(finished) => finished,
        Err(RunError::NotStarted(why)) => {
            return error(ErrorCode::Unavailable, format!("agy did not start: {why}"));
        }
        Err(RunError::TimedOut) => return error(ErrorCode::Uncertain, "agy timed out".into()),
        Err(RunError::Io(why)) => return error(ErrorCode::Uncertain, why),
    };
    let Report {
        conversations,
        answer,
        status,
        problem,
        started: generating,
    } = read_events(&finished.stdout);
    if answer.contains(REFUSED) {
        return error(
            ErrorCode::Refused,
            "Antigravity declined the request".into(),
        );
    }
    // The parent is the workspace `agy` was started in.
    let workspace = request.output_dir.parent().unwrap_or(&request.output_dir);
    let mut folders = vec![workspace.to_path_buf()];
    if let Some(brain) = account.conversations() {
        folders.extend(conversations.iter().map(|id| brain.join(id)));
    }
    let known: Vec<String> = request
        .inputs
        .iter()
        .filter_map(|p| std::fs::read(p).ok())
        .map(|b| sha256_hex(&b))
        .collect();
    for folder in &folders {
        if let Some((path, image)) = newest_image(folder, started, &known) {
            let model = account
                .conversations()
                .and_then(|brain| image_model(brain.parent()?, &conversations, &path))
                .unwrap_or_else(|| "unknown image model".into());
            let name = format!("antigravity.{}", image.format.extension());
            return match std::fs::write(request.output_dir.join(&name), &image.bytes) {
                Ok(()) => Attempt::Finished(AdapterResponse::Ok {
                    images: vec![name.into()],
                    model: Some(format!("{model} (Antigravity account '{}')", account.id)),
                    warnings: Vec::new(),
                }),
                Err(e) => error(ErrorCode::Uncertain, format!("cannot copy the image: {e}")),
            };
        }
    }
    // Either the agent says that the image tool reported a limit, or the agent's own model hit
    // one before it reached the image tool.
    if answer.trim().ends_with(LIMITED)
        || (!generating && status != "SUCCESS" && names_a_limit(&problem))
    {
        return Attempt::Limit;
    }
    // Google turned the request away before making anything. Other accounts use the same servers.
    if answer.trim().ends_with(NO_CAPACITY) || answer.contains(NO_CAPACITY_ERROR) {
        return error(
            ErrorCode::Unavailable,
            "Google's servers have no capacity for Nano Banana at the moment; this is not a limit \
             of the account"
                .into(),
        );
    }
    // Not proof that nothing ran: an unrelated tool server can print the same words.
    let signed_out = !finished.success
        && finished
            .stderr
            .to_ascii_lowercase()
            .contains("authentication required");
    let hint = if signed_out {
        "It may not be signed in; the user can sign in with `agy login`. "
    } else {
        ""
    };
    let notes = clean(&format!("{answer} {problem} {}", finished.stderr), &[]);
    error(
        ErrorCode::Uncertain,
        format!("agy ended ({status}) but no new image was found. {hint}{notes}"),
    )
}

#[derive(Debug, Default, PartialEq)]
struct Report {
    /// The main conversation and those of its subagents.
    conversations: Vec<String>,
    answer: String,
    status: String,
    /// The error text of a run that failed.
    problem: String,
    /// A subagent or an image tool was started.
    started: bool,
}

fn names_a_limit(problem: &str) -> bool {
    let problem = problem.to_ascii_lowercase();
    ["quota", "resource_exhausted", "rate limit", "limit reached"]
        .iter()
        .any(|mark| problem.contains(mark))
}

fn read_events(stdout: &[u8]) -> Report {
    let mut report = Report {
        status: "no status".into(),
        ..Report::default()
    };
    for line in String::from_utf8_lossy(stdout).lines() {
        let Ok(event) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let (step, result) = (&event["step_update"], &event["result"]);
        let spawned = step["subagent_info"]["subagents"].as_array();
        let ids = [&event, step, result]
            .into_iter()
            .chain(spawned.into_iter().flatten())
            .filter_map(|part| part["conversation_id"].as_str());
        for id in ids {
            // An id becomes part of a path.
            let safe = !id.is_empty()
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
            if safe && !report.conversations.iter().any(|known| known == id) {
                report.conversations.push(id.into());
            }
        }
        report.started |= !step["subagent_info"].is_null()
            || step["tool_name"]
                .as_str()
                .is_some_and(|name| name.contains("image"));
        if let Some(problem) = result["error"].as_str() {
            report.problem = problem.into();
        }
        if let Some(answer) = result["response"].as_str() {
            report.answer = answer.into();
        }
        if let Some(status) = result["status"].as_str() {
            report.status = status.into();
        }
    }
    report
}

fn instructions(request: &AdapterRequest) -> String {
    let mut text = String::from(
        "Fulfil the image request below with your built-in image generation: the generate_image \
         tool or, if you do not have it, the image generation subagent. Generate exactly once \
         and wait until it is finished. Do not use skills, do not run commands, do not edit files \
         and do not create the image any other way. Do not retry. ",
    );
    text.push_str(&format!(
        "If the tool declines the request, do not rephrase it; answer only {REFUSED}. If it \
         reports that a quota or usage limit is reached and it made no image, answer only {LIMITED}. \
         If it reports that the server has no capacity and it made no image, answer only \
         {NO_CAPACITY}. "
    ));
    if !request.inputs.is_empty() {
        text.push_str("Use these files as input images: ");
        for path in &request.inputs {
            text.push_str(&format!("\"{}\" ", path.display()));
        }
    }
    for name in ["size", "background"] {
        if let Some(value) = request.options.get(name).and_then(Value::as_str) {
            text.push_str(&format!("Preferred {name}: {value}. "));
        }
    }
    text.push_str("\n\nImage request:\n");
    text.push_str(&request.prompt);
    text
}

/// The image model that made this file. `agy` does not print it, but notes it in the conversation
/// right after the file name, as field 6 of a protobuf message.
fn image_model(data: &Path, conversations: &[String], image: &Path) -> Option<String> {
    let name = image.file_name()?.to_str()?;
    conversations.iter().find_map(|id| {
        ["db", "db-wal"].iter().find_map(|kind| {
            let file = data.join("conversations").join(format!("{id}.{kind}"));
            model_after(&std::fs::read(file).ok()?, name.as_bytes())
        })
    })
}

fn model_after(bytes: &[u8], name: &[u8]) -> Option<String> {
    const FIELD: u8 = 6 << 3 | 2;
    let ends = bytes
        .windows(name.len())
        .enumerate()
        .filter(|(_, part)| *part == name)
        .map(|(at, _)| at + name.len());
    ends.filter_map(|end| {
        let near = &bytes[end..bytes.len().min(end + 100)];
        (0..near.len().min(20)).find_map(|at| {
            let [FIELD, length, rest @ ..] = &near[at..] else {
                return None;
            };
            let model = std::str::from_utf8(rest.get(..usize::from(*length))?).ok()?;
            let plain = |b: u8| b.is_ascii_alphanumeric() || b"-._".contains(&b);
            (model.starts_with("gemini-") && model.bytes().all(plain)).then(|| model.to_string())
        })
    })
    .next()
}

fn newest_image(folder: &Path, since: SystemTime, known: &[String]) -> Option<(PathBuf, Image)> {
    // File systems may round timestamps down.
    let since = since - Duration::from_secs(2);
    let mut files = Vec::new();
    walk(folder, 4, &mut files);
    files.retain(|(modified, _)| *modified >= since);
    files.sort_by_key(|(modified, _)| std::cmp::Reverse(*modified));
    files
        .into_iter()
        .filter_map(|(_, path)| Some((path.clone(), Image::read_result(&path).ok()?)))
        .find(|(_, image)| !known.contains(&sha256_hex(&image.bytes)))
}

fn walk(folder: &Path, depth: u32, files: &mut Vec<(SystemTime, PathBuf)>) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        // Hidden folders hold copies of images the agent was given or looked at.
        let hidden = entry.file_name().to_string_lossy().starts_with('.');
        if kind.is_dir() && depth > 0 && !hidden {
            walk(&path, depth - 1, files);
        } else if kind.is_file()
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| ["png", "jpg", "jpeg", "webp"].contains(&&*e.to_lowercase()))
            && let Ok(modified) = entry.metadata().and_then(|m| m.modified())
        {
            files.push((modified, path));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_image_model_is_read_from_the_conversation() {
        let note = b"x/cup_1.jpg(\xad\xa1\x1b2\x14gemini-nano-banana-3B\x03cup";
        let model = |bytes: &[u8]| model_after(bytes, b"cup_1.jpg");
        assert_eq!(model(note).as_deref(), Some("gemini-nano-banana-3"));
        let twice = [&b"cup_1.jpg only named; "[..], note].concat();
        assert_eq!(model(&twice).as_deref(), Some("gemini-nano-banana-3"));
        assert_eq!(model(b"cup_1.jpg2\x14gemini-na"), None);
        assert_eq!(model(b"other.jpg2\x14gemini-nano-banana-3"), None);
    }

    #[test]
    fn events_name_every_conversation() {
        let report = read_events(
            br#"{"event":"init","conversation_id":"main","init":{"cwd":"/x"}}
not json
{"event":"step_update","step_update":{"conversation_id":"main","state":"ACTIVE","subagent_info":{"subagents":[{"role":"r"}]}}}
{"event":"step_update","step_update":{"conversation_id":"main","state":"DONE","subagent_info":{"subagents":[{"conversation_id":"sub-1"},{"conversation_id":"../../x"}]}}}
{"event":"result","result":{"conversation_id":"main","status":"SUCCESS","response":"done"}}
"#,
        );
        assert_eq!(report.conversations, ["main", "sub-1"]);
        assert_eq!((&*report.answer, &*report.status), ("done", "SUCCESS"));
        assert!(report.started);
        assert_eq!(read_events(b"").status, "no status");
        let failed = read_events(
            br#"{"event":"result","result":{"status":"ERROR","error":"Model quota reached"}}"#,
        );
        assert!(!failed.started && names_a_limit(&failed.problem));
    }
}
