//! Runs `command` providers: local programs that speak the adapter protocol.
//! The protocol is documented in docs/adapters.md.

pub mod antigravity;
pub mod mock;

use crate::config::Provider;
use crate::images::{Image, keep};
use crate::request::Request;
use crate::run::Outcome;
use crate::util::{Fail, Kind, Res, clean, file_error, new_id};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

pub const PROTOCOL: &str = "image-bridge.adapter/1";
/// Set for every adapter. An agent started by one may have this skill too; without the mark
/// it could call image-bridge again, which would call the agent again.
pub const NESTED_ENV: &str = "IMAGE_BRIDGE_ADAPTER";
const MAX_OUTPUT: usize = 1024 * 1024;

#[derive(Debug, Serialize, Deserialize)]
pub struct AdapterRequest {
    pub protocol: String,
    pub request_id: String,
    pub operation: String,
    pub prompt: String,
    pub options: Map<String, Value>,
    pub inputs: Vec<PathBuf>,
    pub mask: Option<PathBuf>,
    pub output_dir: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// Nothing was submitted; the next provider may be tried.
    Unavailable,
    Refused,
    InvalidRequest,
    Uncertain,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum AdapterResponse {
    Ok {
        images: Vec<PathBuf>,
        #[serde(default)]
        model: Option<String>,
        #[serde(default)]
        warnings: Vec<String>,
    },
    Error {
        code: ErrorCode,
        #[serde(default)]
        message: String,
    },
}

/// Variables a program needs to start and find its own login. API keys are not included;
/// anything else has to be named in `pass_env`.
const BASE_ENV: &[&str] = &[
    "PATH",
    "PATHEXT",
    "HOME",
    "USER",
    "LOGNAME",
    "USERNAME",
    "USERPROFILE",
    "HOMEDRIVE",
    "HOMEPATH",
    "SHELL",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TZ",
    "TMPDIR",
    "TEMP",
    "TMP",
    "SYSTEMROOT",
    "SYSTEMDRIVE",
    "WINDIR",
    "COMSPEC",
    "APPDATA",
    "LOCALAPPDATA",
    "PROGRAMDATA",
    "PROGRAMFILES",
    "PROGRAMFILES(X86)",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "XDG_CACHE_HOME",
    "XDG_RUNTIME_DIR",
    "DBUS_SESSION_BUS_ADDRESS",
];

fn child_env(pass: &[String]) -> Vec<(OsString, OsString)> {
    std::env::vars_os()
        .filter(|(name, _)| {
            name.to_str().is_some_and(|name| {
                BASE_ENV.iter().any(|b| b.eq_ignore_ascii_case(name))
                    || pass.iter().any(|p| {
                        if cfg!(windows) {
                            p.eq_ignore_ascii_case(name)
                        } else {
                            p == name
                        }
                    })
            })
        })
        .collect()
}

/// Finds the program without starting it. The current directory is never searched.
pub fn resolve_program(program: &str) -> Option<PathBuf> {
    if program == "@self" {
        return std::env::current_exe().ok();
    }
    let path = Path::new(program);
    if path.is_absolute() {
        return path.is_file().then(|| path.to_path_buf());
    }
    let extensions: Vec<String> = if cfg!(windows) && path.extension().is_none() {
        ["exe", "cmd", "bat"].map(|e| format!(".{e}")).to_vec()
    } else {
        vec![String::new()]
    };
    std::env::split_paths(&std::env::var_os("PATH")?)
        .filter(|dir| dir.is_absolute())
        .flat_map(|dir| {
            extensions
                .iter()
                .map(move |ext| dir.join(format!("{program}{ext}")))
                .collect::<Vec<_>>()
        })
        .find(|candidate| is_executable(candidate))
}

fn is_executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    path.is_file()
}

pub struct Finished {
    pub stdout: Vec<u8>,
    pub stderr: String,
    pub success: bool,
}

pub enum RunError {
    /// The program never started.
    NotStarted(String),
    /// It was started and then stopped at the time limit.
    TimedOut,
    Io(String),
}

/// Starts a program, feeds it `input`, and collects its output within `timeout`.
pub fn run_program(
    mut command: Command,
    input: Vec<u8>,
    timeout: Duration,
) -> Result<Finished, RunError> {
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command
        .spawn()
        .map_err(|e| RunError::NotStarted(e.to_string()))?;
    let deadline = Instant::now() + timeout;
    if let Some(mut stdin) = child.stdin.take() {
        std::thread::spawn(move || {
            // A program may exit without reading its input.
            let _ = stdin.write_all(&input);
        });
    }
    let stdout = collect(child.stdout.take());
    let stderr = collect(child.stderr.take());
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() >= deadline => {
                kill_tree(&mut child);
                return Err(RunError::TimedOut);
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(30)),
            Err(e) => {
                kill_tree(&mut child);
                return Err(RunError::Io(e.to_string()));
            }
        }
    };
    // A background process may keep the pipes open after the program itself is done.
    Ok(Finished {
        stdout: stdout.finish(),
        stderr: String::from_utf8_lossy(&stderr.finish()).into_owned(),
        success: status.success(),
    })
}

/// Reads a pipe in the background and keeps the last part of it.
struct Collector {
    kept: Arc<Mutex<Vec<u8>>>,
    closed: mpsc::Receiver<()>,
}

impl Collector {
    /// Everything read so far. Does not wait for a process that keeps the pipe open.
    fn finish(self) -> Vec<u8> {
        let _ = self.closed.recv_timeout(Duration::from_secs(2));
        self.kept.lock().map(|k| k.clone()).unwrap_or_default()
    }
}

fn collect(pipe: Option<impl Read + Send + 'static>) -> Collector {
    let (tx, closed) = mpsc::channel();
    let kept = Arc::new(Mutex::new(Vec::new()));
    let shared = kept.clone();
    if let Some(mut pipe) = pipe {
        std::thread::spawn(move || {
            let mut chunk = [0; 8192];
            while let Ok(n @ 1..) = pipe.read(&mut chunk) {
                let Ok(mut kept) = shared.lock() else { break };
                kept.extend_from_slice(&chunk[..n]);
                if kept.len() > 2 * MAX_OUTPUT {
                    let excess = kept.len() - MAX_OUTPUT;
                    kept.drain(..excess);
                }
            }
            let _ = tx.send(());
        });
    }
    Collector { kept, closed }
}

fn kill_tree(child: &mut Child) {
    #[cfg(windows)]
    {
        let taskkill = std::env::var_os("SYSTEMROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
            .join("System32")
            .join("taskkill.exe");
        let _ = Command::new(taskkill)
            .args(["/T", "/F", "/PID", &child.id().to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(unix)]
    {
        // The child leads its own process group; a negative pid addresses the group.
        let _ = Command::new("/bin/kill")
            .args(["-KILL", "--", &format!("-{}", child.id())])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

pub fn send(provider: &Provider, request: &Request, recovery: &Path) -> Res<Outcome> {
    let Some(program) = resolve_program(&provider.command[0]) else {
        return Ok(Outcome::unavailable(
            "adapter_not_found",
            format!("the program '{}' was not found", provider.command[0]),
        ));
    };
    let io = |e: std::io::Error| file_error(format!("cannot prepare the adapter workspace: {e}"));
    let work = tempfile::Builder::new()
        .prefix("image-bridge-")
        .tempdir()
        .map_err(io)?;
    let root = work.path().canonicalize().map_err(io)?;
    let output_dir = root.join("output");
    let input_dir = root.join("input");
    std::fs::create_dir(&output_dir).map_err(io)?;
    std::fs::create_dir(&input_dir).map_err(io)?;
    let copy = |name: String, image: &Image| -> Res<PathBuf> {
        let path = input_dir.join(format!("{name}.{}", image.format.extension()));
        std::fs::write(&path, &image.bytes).map_err(io)?;
        Ok(plain(&path))
    };
    let mut inputs = Vec::new();
    for (i, input) in request.inputs.iter().enumerate() {
        inputs.push(copy(format!("image-{}", i + 1), &input.image)?);
    }
    let mask = match &request.mask {
        Some(mask) => Some(copy("mask".into(), &mask.image)?),
        None => None,
    };
    let message = AdapterRequest {
        protocol: PROTOCOL.into(),
        request_id: new_id(),
        operation: request.operation.name().into(),
        prompt: request.prompt.clone(),
        options: request.options(),
        inputs,
        mask,
        output_dir: plain(&output_dir),
    };
    let input = serde_json::to_vec(&message)
        .map_err(|e| Fail::new(Kind::Usage, format!("cannot encode the request: {e}")))?;

    let mut command = Command::new(program);
    command
        .args(&provider.command[1..])
        .current_dir(plain(&root))
        .env_clear()
        .envs(child_env(&provider.pass_env))
        .env(NESTED_ENV, "1")
        .env("IMAGE_BRIDGE_OUTPUT_DIR", plain(&output_dir))
        .env(
            "IMAGE_BRIDGE_TIMEOUT_SECS",
            provider.timeout_secs().to_string(),
        );
    if provider.command[0] == "@self"
        && let Some(home) = std::env::var_os(crate::paths::HOME_VAR)
    {
        // So that a built-in adapter finds the same configuration.
        command.env(crate::paths::HOME_VAR, home);
    }
    let outcome = exchange(command, input, provider.timeout_secs(), &output_dir);
    // Images that are fine are saved by the caller; only broken ones are left to rescue.
    let broken = |image: &Image| Image::complete(image.bytes.clone()).is_none();
    Ok(match outcome {
        Outcome::Images {
            images,
            model,
            request_id,
            mut warnings,
        } => {
            warnings.extend(rescue(&output_dir, recovery, broken));
            Outcome::Images {
                images,
                model,
                request_id,
                warnings,
            }
        }
        // The workspace is about to be deleted; whatever was made may have been paid for.
        Outcome::Uncertain(mut message) => {
            if let Some(note) = rescue(&output_dir, recovery, |_| true) {
                message = format!("{message}. {note}");
            }
            Outcome::Uncertain(message)
        }
        other => other,
    })
}

/// Runs the adapter once and interprets its answer.
fn exchange(command: Command, input: Vec<u8>, timeout_secs: u64, output_dir: &Path) -> Outcome {
    let timeout = Duration::from_secs(timeout_secs);
    let finished = match run_program(command, input, timeout) {
        Ok(finished) => finished,
        Err(RunError::NotStarted(why)) => {
            return Outcome::unavailable(
                "adapter_not_started",
                format!("the adapter could not be started: {}", clean(&why, &[])),
            );
        }
        Err(RunError::TimedOut) => {
            return Outcome::Uncertain(format!(
                "the adapter was stopped after {} seconds",
                timeout.as_secs()
            ));
        }
        Err(RunError::Io(why)) => {
            return Outcome::Uncertain(format!("lost track of the adapter: {why}"));
        }
    };
    let stderr = clean(&finished.stderr, &[]);
    let Some(response) = parse_response(&finished.stdout) else {
        return Outcome::Uncertain(format!(
            "the adapter ended without a valid response{}{stderr}",
            if stderr.is_empty() { "" } else { ": " }
        ));
    };
    match response {
        AdapterResponse::Ok {
            images,
            model,
            warnings,
        } => read_outputs(output_dir, &images, model, warnings),
        AdapterResponse::Error { code, message } => {
            let message = clean(&message, &[]);
            match code {
                ErrorCode::Unavailable => Outcome::unavailable("adapter_unavailable", message),
                ErrorCode::Refused => Outcome::Refused(message),
                ErrorCode::InvalidRequest => Outcome::Invalid(message),
                ErrorCode::Uncertain => Outcome::Uncertain(message),
            }
        }
    }
}

/// Accepts JSON as the whole output or as its last non-empty line.
fn parse_response(stdout: &[u8]) -> Option<AdapterResponse> {
    let text = String::from_utf8_lossy(stdout);
    let text = text.trim_start_matches('\u{feff}').trim();
    let last = text.lines().next_back()?.trim();
    [text, last].into_iter().find_map(|candidate| {
        let value: Value = serde_json::from_str(candidate).ok()?;
        if value.get("protocol").and_then(Value::as_str) != Some(PROTOCOL) {
            return None;
        }
        serde_json::from_value(value).ok()
    })
}

/// Reads the listed files, which must be inside the output directory.
fn read_outputs(
    output_dir: &Path,
    listed: &[PathBuf],
    model: Option<String>,
    notes: Vec<String>,
) -> Outcome {
    let mut images = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    for path in listed {
        let image = output_dir
            .join(path)
            .canonicalize()
            .map_err(|e| e.to_string())
            .and_then(|full| {
                if full.starts_with(output_dir) {
                    Image::read_result(&full).map_err(|e| e.message)
                } else {
                    Err("a listed file is outside the output directory".into())
                }
            });
        match image {
            Ok(image) => images.push(image),
            Err(why) => warnings.push(clean(&why, &[])),
        }
    }
    if images.is_empty() {
        let why = warnings.first().map_or("no files were listed", |w| w);
        return Outcome::Uncertain(format!("the adapter reported success, but {why}"));
    }
    warnings.extend(notes.iter().take(10).map(|n| clean(n, &[])));
    Outcome::Images {
        images,
        model: model.map(|m| clean(&m, &[])),
        request_id: None,
        warnings,
    }
}

/// Moves finished images out of the workspace and says where they are.
fn rescue(output_dir: &Path, recovery: &Path, wanted: impl Fn(&Image) -> bool) -> Option<String> {
    let kept: Vec<String> = std::fs::read_dir(output_dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_file()))
        .take(20)
        .filter_map(|entry| Image::read(&entry.path()).ok())
        .filter(|image| wanted(image))
        .filter_map(|image| {
            let name = format!("adapter.{}", image.format.extension());
            keep(recovery, &name, &image.bytes).ok()
        })
        .map(|path| path.display().to_string())
        .collect();
    (!kept.is_empty()).then(|| {
        format!(
            "Image files it left behind, possibly incomplete, were kept at {}",
            kept.join(", ")
        )
    })
}

/// Removes the `\\?\` prefix that `canonicalize` adds on Windows; many programs reject it.
pub fn plain(path: &Path) -> PathBuf {
    if cfg!(windows)
        && let Some(text) = path.to_str()
        && let Some(rest) = text.strip_prefix(r"\\?\")
        && rest.as_bytes().get(1) == Some(&b':')
    {
        return PathBuf::from(rest);
    }
    path.to_path_buf()
}

/// Shared main loop of the built-in adapters.
pub fn serve(handler: impl FnOnce(&AdapterRequest) -> AdapterResponse) -> Res<Value> {
    let mut text = String::new();
    std::io::stdin()
        .read_to_string(&mut text)
        .map_err(|e| file_error(format!("cannot read the adapter request: {e}")))?;
    let response = match serde_json::from_str::<AdapterRequest>(&text) {
        Ok(request) if request.protocol == PROTOCOL => handler(&request),
        Ok(request) => AdapterResponse::Error {
            code: ErrorCode::Unavailable,
            message: format!("unsupported protocol '{}'", request.protocol),
        },
        Err(e) => AdapterResponse::Error {
            code: ErrorCode::Unavailable,
            message: format!("not a valid adapter request: {e}"),
        },
    };
    let mut value = serde_json::to_value(response).unwrap_or_default();
    value["protocol"] = PROTOCOL.into();
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn environment_is_an_allow_list() {
        let names: Vec<String> = child_env(&[])
            .into_iter()
            .map(|(n, _)| n.to_string_lossy().to_ascii_uppercase())
            .collect();
        assert!(names.contains(&"PATH".to_string()));
        assert!(names.iter().all(|n| BASE_ENV.contains(&n.as_str())));
    }

    #[test]
    fn response_parsing() {
        let ok = format!(r#"{{"protocol":"{PROTOCOL}","status":"ok","images":["a.png"]}}"#);
        assert!(parse_response(ok.as_bytes()).is_some());
        assert!(parse_response(format!("progress...\n{ok}\n").as_bytes()).is_some());
        assert!(parse_response(br#"{"status":"ok","images":[]}"#).is_none());
        assert!(parse_response(b"").is_none());
    }

    #[test]
    fn outputs_must_stay_in_the_output_directory() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let output = root.join("output");
        std::fs::create_dir(&output).unwrap();
        std::fs::write(
            root.join("secret.png"),
            include_bytes!("../../assets/mock.png"),
        )
        .unwrap();
        std::fs::write(
            output.join("ok.png"),
            include_bytes!("../../assets/mock.png"),
        )
        .unwrap();
        for escape in [PathBuf::from("../secret.png"), root.join("secret.png")] {
            assert!(matches!(
                read_outputs(&output, &[escape], None, Vec::new()),
                Outcome::Uncertain(_)
            ));
        }
        assert!(matches!(
            read_outputs(&output, &["ok.png".into()], None, Vec::new()),
            Outcome::Images { .. }
        ));
    }
}
