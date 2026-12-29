//! End-to-end tests of the built program. Everything runs in temporary folders against a
//! loopback server, with fake keys and the credential store turned off.

mod support {
    pub mod mock_server;
}

use base64::Engine;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;
use support::mock_server::{Reply, Server};
use tempfile::TempDir;

const BIN: &str = env!("CARGO_BIN_EXE_image-bridge");
const FAKE_KEY: &str = "fake-key-for-tests";
static PNG: &[u8] = include_bytes!("../assets/mock.png");

struct Env {
    dir: TempDir,
}

struct Ran {
    code: i32,
    json: Value,
    raw: String,
}

impl Env {
    fn new() -> Env {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("home")).unwrap();
        Env { dir }
    }

    /// An environment whose `gpt` provider points to `server`.
    fn with(server: &Server) -> Env {
        let env = Env::new();
        env.ok(&[
            "provider",
            "set",
            "gpt",
            "--base-url",
            &server.url,
            "--api-key-env",
            "FAKE_KEY",
        ]);
        env
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(BIN);
        let home = self.path("home");
        command
            .arg("--json")
            .args(args)
            .current_dir(self.dir.path())
            .env("IMAGE_BRIDGE_HOME", self.path("ib"))
            .env("IMAGE_BRIDGE_SECRET_STORE", "none")
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .env("LOCALAPPDATA", &home)
            .env("TEMP", &home)
            .env("TMP", &home)
            .env("FAKE_KEY", FAKE_KEY)
            // Must never be used for a server other than api.openai.com.
            .env("OPENAI_API_KEY", "fake-openai-key-must-not-leak")
            // A broken proxy proves that loopback traffic bypasses proxies.
            .env("HTTP_PROXY", "http://127.0.0.1:9")
            .env("ALL_PROXY", "http://127.0.0.1:9")
            .env_remove("NO_PROXY")
            .env_remove("CLAUDE_CONFIG_DIR")
            .env_remove("CODEX_HOME")
            .env_remove("PASEO_HOME")
            .env_remove("T3CODE_HOME")
            .stdin(Stdio::null());
        command
    }

    fn run(&self, args: &[&str]) -> Ran {
        let output = self.command(args).output().unwrap();
        let raw = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!raw.contains(FAKE_KEY), "key printed: {raw}");
        Ran {
            code: output.status.code().unwrap(),
            json: serde_json::from_slice(&output.stdout).unwrap_or(Value::Null),
            raw,
        }
    }

    fn ok(&self, args: &[&str]) -> Ran {
        let ran = self.run(args);
        assert_eq!(ran.code, 0, "{args:?}: {}", ran.raw);
        ran
    }

    fn generate(&self, extra: &[&str]) -> Ran {
        let mut args = vec!["generate", "--prompt", "a red square", "--out", "out.png"];
        args.extend(extra);
        self.run(&args)
    }

    fn add_mock_fallback(&self) {
        self.ok(&["provider", "add", "backup", "--preset", "mock", "--enable"]);
    }

    fn pending(&self) -> usize {
        let ran = self.ok(&["pending", "list"]);
        ran.json["pending"].as_array().unwrap().len()
    }
}

fn image_reply() -> Reply {
    let data = base64::engine::general_purpose::STANDARD.encode(PNG);
    Reply::Json(200, format!(r#"{{"data":[{{"b64_json":"{data}"}}]}}"#))
}

fn error_reply(status: u16, code: &str) -> Reply {
    Reply::Json(
        status,
        format!(r#"{{"error":{{"code":"{code}","message":"echo {FAKE_KEY}"}}}}"#),
    )
}

fn example(name: &str) -> PathBuf {
    let target = Path::new(BIN).parent().unwrap();
    target
        .join("examples")
        .join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
}

#[test]
fn generates_with_the_documented_request() {
    let server = Server::start(0, |_| image_reply());
    let env = Env::with(&server);
    let ran = env.generate(&["--size", "1536x1024", "--quality", "low"]);
    assert_eq!(ran.code, 0, "{}", ran.raw);
    assert_eq!(ran.json["status"], "ok");
    assert_eq!(ran.json["request_id"], "req-fake");
    assert_eq!(std::fs::read(env.path("out.png")).unwrap(), PNG);
    let received = server.received();
    assert_eq!(received.len(), 1);
    assert_eq!(received[0].method, "POST");
    assert_eq!(received[0].path, "/v1/images/generations");
    assert_eq!(
        received[0].header("authorization"),
        Some("Bearer fake-key-for-tests")
    );
    let body: Value = serde_json::from_slice(&received[0].body).unwrap();
    assert_eq!(body["model"], "gpt-image-2.6-sunburst");
    assert_eq!(body["prompt"], "a red square");
    assert_eq!(body["size"], "1536x1024");
    assert_eq!(body["quality"], "low");
    assert_eq!(body["output_format"], "png");
    assert!(body.get("moderation").is_none());
    assert_eq!(env.pending(), 0);
}

#[test]
fn edits_with_multipart_and_neutral_file_names() {
    let server = Server::start(0, |_| image_reply());
    let env = Env::with(&server);
    std::fs::write(env.path("private-name.png"), PNG).unwrap();
    std::fs::write(env.path("second.jpg"), b"\xff\xd8\xff\xe0second").unwrap();
    let ran = env.run(&[
        "edit",
        "--image",
        "private-name.png",
        "--image",
        "second.jpg",
        "--mask",
        "private-name.png",
        "--prompt",
        "줄무늬로 바꿔 줘",
        "--out",
        "edited.png",
    ]);
    assert_eq!(ran.code, 0, "{}", ran.raw);
    let received = &server.received()[0];
    assert_eq!(received.path, "/v1/images/edits");
    let body = String::from_utf8_lossy(&received.body);
    assert_eq!(body.matches("name=\"image[]\"").count(), 2);
    assert_eq!(body.matches("name=\"mask\"").count(), 1);
    assert!(body.contains("줄무늬로 바꿔 줘"));
    assert!(body.contains("Content-Type: image/jpeg"));
    assert!(!body.contains("private-name"));
    let boundary = received
        .header("content-type")
        .and_then(|v| v.strip_prefix("multipart/form-data; boundary="))
        .unwrap();
    assert!(body.ends_with(&format!("--{boundary}--\r\n")));
}

#[test]
fn existing_files_are_protected_before_paying() {
    let server = Server::start(0, |_| image_reply());
    let env = Env::with(&server);
    std::fs::write(env.path("out.png"), "mine").unwrap();
    assert_eq!(env.generate(&[]).code, 6);
    assert_eq!(server.received().len(), 0);
    assert_eq!(std::fs::read(env.path("out.png")).unwrap(), b"mine");
    assert_eq!(env.generate(&["--overwrite"]).code, 0);
    assert_eq!(std::fs::read(env.path("out.png")).unwrap(), PNG);
}

#[test]
fn local_mistakes_cost_nothing() {
    let server = Server::start(0, |_| image_reply());
    let env = Env::with(&server);
    for extra in [
        &["--size", "1000x1000"][..],
        &["--format", "webp"],
        &["--count", "11"],
        &["--compression", "50"],
        &["--provider", "nobody"],
        &["--skip", "nobody"],
    ] {
        assert_eq!(env.generate(extra).code, 2, "{extra:?}");
    }
    let dry = env.generate(&["--dry-run"]);
    assert_eq!(dry.json["status"], "dry_run");
    assert_eq!(
        dry.json["providers"][0]["key"],
        "environment variable FAKE_KEY"
    );
    assert_eq!(server.received().len(), 0);
    assert!(!env.path("out.png").exists());
    assert_eq!(env.pending(), 0);
}

#[test]
fn fallback_runs_only_when_nothing_was_processed() {
    // (reply, exit code, may the fallback run)
    let cases = [
        (error_reply(401, "invalid_api_key"), 0, true),
        (error_reply(404, "model_not_found"), 0, true),
        (error_reply(400, "model_not_found"), 0, true),
        (error_reply(429, "insufficient_quota"), 0, true),
        (error_reply(429, "model_cooldown"), 0, true),
        (error_reply(400, "billing_hard_limit_reached"), 0, true),
        (error_reply(403, "project_spend_limit_exceeded"), 0, true),
        (error_reply(403, "insufficient_quota"), 3, false),
        (
            Reply::Json(
                503,
                r#"{"error":{"message":"auth_unavailable: no auth available"}}"#.into(),
            ),
            0,
            true,
        ),
        (error_reply(400, "moderation_blocked"), 3, false),
        (error_reply(429, "moderation_blocked"), 3, false),
        // Refused in words only.
        (
            Reply::Json(
                429,
                r#"{"error":{"message":"Request refused by moderation"}}"#.into(),
            ),
            3,
            false,
        ),
        (
            Reply::Json(
                404,
                r#"{"error":{"message":"Request blocked by safety filters"}}"#.into(),
            ),
            3,
            false,
        ),
        // A safety check that fails is not a refusal: the image may exist.
        (
            Reply::Json(
                500,
                r#"{"error":{"message":"The moderation service timed out."}}"#.into(),
            ),
            5,
            false,
        ),
        (
            Reply::Json(
                500,
                r#"{"error":{"message":"Output blocked because the safety service failed."}}"#
                    .into(),
            ),
            5,
            false,
        ),
        (
            Reply::Json(
                429,
                r#"{"error":{"type":"invalid_request_error","message":"Request denied due to content policy."}}"#
                    .into(),
            ),
            3,
            false,
        ),
        (error_reply(400, "invalid_value"), 3, false),
        (error_reply(403, "forbidden"), 3, false),
        (error_reply(500, "server_error"), 5, false),
        (error_reply(503, "overloaded"), 5, false),
        (error_reply(429, "refused"), 3, false),
        (error_reply(402, "billing"), 3, false),
        (error_reply(499, "closed"), 5, false),
        (Reply::CutOff(400), 5, false),
        (Reply::CutOff(429), 5, false),
        (Reply::Hangup, 5, false),
        (Reply::CutOff(200), 5, false),
        (Reply::Json(200, "{}".into()), 5, false),
    ];
    for (reply, code, falls_back) in cases {
        let label = format!("{reply:?}");
        let server = Server::start(0, move |_| reply.clone());
        let env = Env::with(&server);
        env.add_mock_fallback();
        let ran = env.generate(&[]);
        assert_eq!(ran.code, code, "{label}: {}", ran.raw);
        assert_eq!(server.received().len(), 1, "{label}: sent more than once");
        assert_eq!(env.path("out.png").exists(), falls_back, "{label}");
        if falls_back {
            assert_eq!(ran.json["provider"], "backup", "{label}");
            assert_eq!(ran.json["attempts"][0]["provider"], "gpt", "{label}");
        }
        assert_eq!(env.pending(), usize::from(code == 5), "{label}");
    }
}

#[test]
fn unreachable_server_and_missing_key_fall_back() {
    let port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let env = Env::new();
    let url = format!("http://127.0.0.1:{port}/v1");
    env.ok(&["provider", "set", "gpt", "--base-url", &url, "--no-auth"]);
    let ran = env.generate(&[]);
    assert_eq!(ran.code, 4, "{}", ran.raw);
    assert_eq!(ran.json["attempts"][0]["code"], "connection_failed");
    env.add_mock_fallback();
    assert_eq!(env.generate(&["--no-fallback"]).code, 4);
    assert_eq!(env.generate(&[]).json["provider"], "backup");

    // Another server never receives OPENAI_API_KEY; without its own key nothing is sent.
    let server = Server::start(0, |_| image_reply());
    let env = Env::new();
    env.ok(&["provider", "set", "gpt", "--base-url", &server.url]);
    let ran = env.generate(&[]);
    assert_eq!(ran.json["attempts"][0]["code"], "no_api_key", "{}", ran.raw);
    assert_eq!(server.received().len(), 0);
}

#[test]
fn a_failed_chain_tells_the_agent_what_to_say() {
    let body = r#"{"error":{"code":"model_cooldown","message":"cooling down"}}"#;
    let server = Server::start(0, move |_| Reply::Limited(7200, body.into()));
    let env = Env::with(&server);
    let agy = example("fake_agy").display().to_string();
    let missing = env.path("no-such-agy").display().to_string();
    for (id, program) in [("agy", &agy), ("other", &missing)] {
        env.ok(&[
            "provider",
            "add",
            id,
            "--kind",
            "command",
            "--enable",
            "--",
            "@self",
            "adapter",
            "antigravity-cli",
            "--agy",
            program,
        ]);
    }
    std::fs::create_dir(env.path("a")).unwrap();
    std::fs::write(env.path("a/mode"), "signed-out").unwrap();
    env.ok(&["account", "add", "a", "--folder", "a"]);

    let ran = env.generate(&[]);
    assert_eq!(ran.code, 4, "{}", ran.raw);
    let attempts = ran.json["attempts"].as_array().unwrap();
    assert_eq!(attempts.len(), 3);
    assert_eq!(attempts[0]["retry_after_secs"], 7200);
    let message = attempts[1]["message"].as_str().unwrap();
    assert!(message.contains("'a' is not signed in"), "{message}");
    let guidance = &ran.json["guidance"];
    assert_eq!(guidance["billed"], "no");
    assert_eq!(guidance["user_actions"].as_array().unwrap().len(), 3);
    assert_eq!(guidance["unused_providers"], serde_json::json!([]));
    assert!(!env.path("out.png").exists());

    // Nobody was asked, or only some: the agent learns who is left.
    let ran = env.generate(&["--no-fallback"]);
    assert_eq!(
        ran.json["guidance"]["unused_providers"],
        serde_json::json!(["agy", "other"])
    );
    let ran = env.generate(&["--skip", "gpt", "--skip", "agy", "--skip", "other"]);
    assert_eq!(ran.code, 4, "{}", ran.raw);
    assert_eq!(
        ran.json["guidance"]["user_actions"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn a_stopped_chain_says_what_it_may_have_cost() {
    for (reply, code, billed) in [
        (error_reply(400, "moderation_blocked"), 3, "unknown"),
        (error_reply(400, "invalid_value"), 3, "no"),
        (error_reply(504, "timeout"), 5, "maybe"),
    ] {
        let server = Server::start(0, move |_| reply.clone());
        let env = Env::with(&server);
        env.add_mock_fallback();
        let ran = env.generate(&[]);
        assert_eq!(ran.code, code, "{}", ran.raw);
        let guidance = &ran.json["guidance"];
        assert_eq!(guidance["billed"], billed);
        assert_eq!(guidance["unused_providers"], serde_json::json!(["backup"]));
        assert_eq!(guidance["user_actions"].as_array().unwrap().len(), 1);
    }
}

#[test]
fn uncertain_requests_are_not_repeated() {
    let server = Server::start(0, |_| error_reply(504, "timeout"));
    let env = Env::with(&server);
    let first = env.generate(&[]);
    assert_eq!(first.code, 5);
    // A different output path or provider is still the same request.
    env.add_mock_fallback();
    let second = env.run(&[
        "generate",
        "--prompt",
        "a red square",
        "--out",
        "other.png",
        "--provider",
        "backup",
    ]);
    assert_eq!(second.code, 7, "{}", second.raw);
    assert_eq!(second.json["pending_id"], first.json["pending_id"]);
    assert_eq!(server.received().len(), 1);
    // The user may accept a second charge, or drop the record.
    assert_eq!(env.generate(&["--allow-duplicate"]).code, 5);
    assert_eq!(server.received().len(), 2);
    let listed = env.ok(&["pending", "list"]);
    assert!(!listed.raw.contains("red square"));
    env.ok(&["pending", "clear", "--all"]);
    assert_eq!(env.generate(&[]).code, 5);
}

#[test]
fn killed_program_leaves_a_record() {
    let server = Server::start(0, |_| Reply::Stall);
    let env = Env::with(&server);
    let mut child = env
        .command(&["generate", "--prompt", "a red square", "--out", "out.png"])
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let start = Instant::now();
    while server.received().is_empty() {
        assert!(start.elapsed().as_secs() < 20, "request never arrived");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    child.kill().unwrap();
    child.wait().unwrap();
    assert_eq!(env.generate(&[]).code, 7);
    assert_eq!(server.received().len(), 1);
}

#[test]
fn timeouts_are_uncertain() {
    let server = Server::start(0, |_| Reply::Stall);
    let env = Env::with(&server);
    env.ok(&["provider", "set", "gpt", "--timeout-secs", "5"]);
    env.add_mock_fallback();
    let ran = env.generate(&[]);
    assert_eq!(ran.code, 5, "{}", ran.raw);
    assert!(!env.path("out.png").exists());
}

#[test]
fn redirects_do_not_forward_the_key() {
    let other = Server::start(0, |_| image_reply());
    let target = format!("{}/images/generations", other.url);
    let server = Server::start(0, move |_| Reply::Redirect(target.clone()));
    let env = Env::with(&server);
    let ran = env.generate(&[]);
    assert_eq!(ran.code, 3, "{}", ran.raw);
    assert_eq!(other.received().len(), 0);
}

#[test]
fn providers_can_be_managed() {
    let env = Env::new();
    let ids = |ran: &Ran| -> Vec<String> {
        let list = ran.json["providers"].as_array().unwrap();
        list.iter()
            .map(|p| {
                let mark = if p["enabled"] == true { "+" } else { "-" };
                format!("{mark}{}", p["id"].as_str().unwrap())
            })
            .collect()
    };
    assert_eq!(ids(&env.ok(&["provider", "list"])), ["+gpt"]);
    env.ok(&["provider", "add", "agy", "--preset", "antigravity"]);
    let ran = env.ok(&["provider", "add", "claude", "--preset", "claude"]);
    assert_eq!(ids(&ran), ["+gpt", "-agy", "-claude"]);
    env.ok(&["provider", "enable", "claude"]);
    let ran = env.ok(&["provider", "move", "claude", "1"]);
    assert_eq!(ids(&ran), ["+claude", "+gpt", "-agy"]);
    env.ok(&["provider", "disable", "claude"]);
    let ran = env.ok(&["provider", "remove", "agy"]);
    assert_eq!(ids(&ran), ["-claude", "+gpt"]);
    assert_eq!(
        env.run(&["provider", "add", "gpt", "--preset", "mock"])
            .code,
        2
    );
    assert_eq!(env.run(&["provider", "move", "gpt", "3"]).code, 2);
    let remote_http = [
        "provider",
        "set",
        "gpt",
        "--base-url",
        "http://proxy.example/v1",
    ];
    assert_eq!(env.run(&remote_http).code, 2);
    // Moving to another server drops the variable chosen for the old one.
    env.ok(&["provider", "set", "gpt", "--api-key-env", "FAKE_KEY"]);
    let ran = env.ok(&[
        "provider",
        "set",
        "gpt",
        "--base-url",
        "https://proxy.example/v1",
    ]);
    assert!(ran.json["providers"][1].get("api_key_env").is_none());
}

#[test]
fn handoff_and_import() {
    let server = Server::start(0, |_| error_reply(404, "not_found"));
    let env = Env::with(&server);
    env.ok(&["provider", "add", "host", "--preset", "claude", "--enable"]);
    // The last provider: skipping it would only waste a call.
    assert!(env.generate(&[]).json["if_tool_missing"].is_null());
    env.add_mock_fallback();
    assert!(env.generate(&["--no-fallback", "--skip", "gpt"]).json["if_tool_missing"].is_null());
    let ran = env.generate(&[]);
    assert_eq!(ran.code, 10, "{}", ran.raw);
    assert_eq!(ran.json["status"], "handoff_required");
    assert_eq!(ran.json["request"]["prompt"], "a red square");
    assert_eq!(
        ran.json["if_tool_missing"]["skip"],
        serde_json::json!(["gpt", "host"])
    );
    assert_eq!(env.pending(), 0);

    let skipped = env.run(&[
        "generate",
        "--prompt",
        "x",
        "--out",
        "skipped.png",
        "--skip",
        "gpt",
        "--skip",
        "host",
    ]);
    assert_eq!(skipped.json["provider"], "backup");

    std::fs::write(env.path("from-tool"), PNG).unwrap();
    let args: Vec<String> = ran.json["then_run"].as_array().unwrap()[1..]
        .iter()
        .map(|a| a.as_str().unwrap().replace("<IMAGE_FILE>", "from-tool"))
        .collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    env.ok(&args);
    assert_eq!(std::fs::read(env.path("out.png")).unwrap(), PNG);
    assert_eq!(env.run(&args).code, 6);
    std::fs::write(env.path("text.txt"), "not an image").unwrap();
    assert_eq!(
        env.run(&["import", "--from", "text.txt", "--out", "x.png"])
            .code,
        6
    );
}

#[test]
fn mock_adapter_outcomes() {
    for (failure, code) in [
        ("unavailable", 4),
        ("refused", 3),
        ("invalid-request", 3),
        ("uncertain", 5),
    ] {
        let env = Env::new();
        env.ok(&[
            "provider", "add", "m", "--kind", "command", "--enable", "--", "@self", "adapter",
            "mock", "--fail", failure,
        ]);
        let ran = env.generate(&["--provider", "m"]);
        assert_eq!(ran.code, code, "{failure}: {}", ran.raw);
    }
    let env = Env::new();
    env.add_mock_fallback();
    let ran = env.generate(&["--provider", "backup", "--count", "3"]);
    assert_eq!(
        ran.json["files"].as_array().unwrap().len(),
        3,
        "{}",
        ran.raw
    );
    assert!(env.path("out-3.png").exists());
}

#[test]
fn adapter_templates_work() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/adapters");
    let env = Env::new();
    let script;
    let command: Vec<&str> = if cfg!(windows) {
        script = root.join("template.ps1").display().to_string();
        vec![
            "powershell",
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
            &script,
        ]
    } else {
        script = root.join("template.sh").display().to_string();
        vec!["/bin/sh", &script]
    };
    let mut args = vec![
        "provider", "add", "t", "--kind", "command", "--enable", "--",
    ];
    args.extend(command);
    env.ok(&args);
    let ran = env.generate(&["--provider", "t"]);
    assert_eq!(ran.code, 0, "{}", ran.raw);
    assert_eq!(ran.json["model"], "template");
}

#[test]
fn antigravity_adapter_against_a_stand_in() {
    let env = Env::new();
    let agy = example("fake_agy").display().to_string();
    env.ok(&[
        "provider",
        "add",
        "agy",
        "--kind",
        "command",
        "--enable",
        "--",
        "@self",
        "adapter",
        "antigravity-cli",
        "--agy",
        &agy,
    ]);
    for (prompt, code) in [("a cat", 0), ("SIGNED-OUT", 5), ("DECLINE", 3)] {
        let out = format!("{code}.jpg");
        let ran = env.run(&[
            "generate",
            "--prompt",
            prompt,
            "--out",
            &out,
            "--provider",
            "agy",
        ]);
        assert_eq!(ran.code, code, "{prompt}: {}", ran.raw);
        assert_eq!(env.path(&out).exists(), code == 0);
        if code == 0 {
            let model = ran.json["model"].as_str().unwrap();
            assert!(model.starts_with("gemini-nano-banana-3 ("), "{model}");
        }
    }
    // An image left by an earlier conversation turn is too old to be picked up.
    std::thread::sleep(std::time::Duration::from_secs(3));
    let ran = env.run(&[
        "generate",
        "--prompt",
        "NOTHING",
        "--out",
        "n.jpg",
        "--provider",
        "agy",
    ]);
    assert_eq!(ran.code, 5, "{}", ran.raw);
}

/// Adds the stand-in as provider `agy` and one account per entry; the text is its behaviour.
fn with_accounts(accounts: &[(&str, &str)]) -> Env {
    let env = Env::new();
    let agy = example("fake_agy").display().to_string();
    env.ok(&[
        "provider",
        "add",
        "agy",
        "--kind",
        "command",
        "--enable",
        "--",
        "@self",
        "adapter",
        "antigravity-cli",
        "--agy",
        &agy,
    ]);
    for (id, mode) in accounts {
        let folder = env.path(id);
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("mode"), mode).unwrap();
        env.ok(&[
            "account",
            "add",
            id,
            "--folder",
            id,
            "--data-dir",
            "other-data",
        ]);
    }
    env
}

fn agy_run(env: &Env, prompt: &str, out: &str) -> Ran {
    env.run(&[
        "generate",
        "--prompt",
        prompt,
        "--out",
        out,
        "--provider",
        "agy",
    ])
}

#[test]
fn the_next_account_is_used_after_a_limit() {
    let env = with_accounts(&[
        ("spent", "0"),
        ("gone", "signed-out"),
        ("last", "0.3"),
        ("first", "image-limit 0.9"),
        ("second", "model-limit 0.8"),
    ]);
    let agy = example("fake_agy").display().to_string();
    let ran = env.ok(&["account", "check", "--agy", &agy]);
    assert_eq!(
        ran.json["order"],
        serde_json::json!(["first", "second", "last"])
    );
    assert_eq!(ran.json["left_out"].as_array().unwrap().len(), 2);

    let ran = agy_run(&env, "a cat", "a.jpg");
    assert_eq!(ran.code, 0, "{}", ran.raw);
    assert!(ran.json["model"].as_str().unwrap().contains("'last'"));
    let used = |id: &str| env.path(id).join("used").exists();
    assert!(used("first") && used("second") && used("last"));
    assert!(!used("spent") && !used("gone"));

    // Accounts that reached a limit rest, so the next request does not ask them again.
    std::fs::remove_file(env.path("first/used")).unwrap();
    assert_eq!(agy_run(&env, "a dog", "b.jpg").code, 0);
    assert!(!used("first"));

    // Nobody is left: nothing was made, so a later provider may run.
    std::fs::write(env.path("last/mode"), "0").unwrap();
    let ran = agy_run(&env, "a bird", "c.jpg");
    assert_eq!(ran.code, 4, "{}", ran.raw);
    assert_eq!(env.pending(), 0);
}

#[test]
fn other_failures_do_not_reach_the_next_account() {
    for (prompt, code) in [
        ("DECLINE", 3),
        ("NOTHING", 5),
        ("BUSY now", 4),
        ("BUSY-QUOTE", 4),
    ] {
        let env = with_accounts(&[("one", "0.9"), ("two", "0.5")]);
        let ran = agy_run(&env, prompt, "a.jpg");
        assert_eq!(ran.code, code, "{}", ran.raw);
        assert!(env.path("one/used").exists() && !env.path("two/used").exists());
    }
}

#[test]
fn removing_the_last_account_turns_the_fallback_off() {
    let env = with_accounts(&[("one", "0.9"), ("two", "0.5")]);
    // The sign-in of agy itself, which nobody chose.
    std::fs::create_dir_all(env.path("home/.gemini")).unwrap();
    assert_eq!(env.ok(&["account", "remove", "one"]).json["note"], "");
    let ran = env.ok(&["account", "remove", "two"]);
    let note = ran.json["note"].as_str().unwrap();
    assert!(note.contains("'agy' was turned off"), "{}", ran.raw);
    let ran = env.ok(&["provider", "list"]);
    assert_eq!(ran.json["providers"][1]["enabled"], false, "{}", ran.raw);
    // Without a key for GPT, nothing else gets the request.
    let ran = env.generate(&[]);
    assert_eq!(ran.code, 4, "{}", ran.raw);
    assert_eq!(ran.json["attempts"].as_array().unwrap().len(), 1);
}

#[test]
fn an_account_removed_during_a_request_is_not_replaced() {
    let env = with_accounts(&[("one", "0.9")]);
    std::fs::create_dir_all(env.path("home/.gemini")).unwrap();
    // The first provider is slow; meanwhile the user removes the only account.
    let (dir, remove) = (env.path("ib"), env.command(&["account", "remove", "one"]));
    let remove = std::sync::Mutex::new(remove);
    let server = Server::start(0, move |_| {
        assert!(dir.exists() && remove.lock().unwrap().output().unwrap().status.success());
        error_reply(429, "rate_limit_exceeded")
    });
    env.ok(&[
        "provider",
        "set",
        "gpt",
        "--base-url",
        &server.url,
        "--api-key-env",
        "FAKE_KEY",
    ]);
    let ran = env.generate(&[]);
    assert_eq!(ran.code, 4, "{}", ran.raw);
    assert_eq!(ran.json["attempts"][1]["code"], "turned_off", "{}", ran.raw);
}

#[test]
fn a_fallback_turned_off_during_a_request_is_not_asked() {
    // Also if an option stands in front of the name of the adapter.
    let env = with_accounts(&[("one", "0.9")]);
    let agy = example("fake_agy").display().to_string();
    env.ok(&["provider", "remove", "agy"]);
    env.ok(&[
        "provider",
        "add",
        "agy",
        "--kind",
        "command",
        "--enable",
        "--",
        "@self",
        "--json",
        "adapter",
        "antigravity-cli",
        "--agy",
        &agy,
    ]);
    let off = env.command(&["setup", "--antigravity", "none", "--agy", &agy]);
    let off = std::sync::Mutex::new(off);
    let server = Server::start(0, move |_| {
        assert!(off.lock().unwrap().output().unwrap().status.success());
        error_reply(429, "rate_limit_exceeded")
    });
    env.ok(&[
        "provider",
        "set",
        "gpt",
        "--base-url",
        &server.url,
        "--api-key-env",
        "FAKE_KEY",
    ]);
    let ran = env.generate(&[]);
    assert_eq!(ran.code, 4, "{}", ran.raw);
    assert_eq!(ran.json["attempts"][1]["code"], "turned_off", "{}", ran.raw);
    assert!(!env.path("one/used").exists());
    let ran = env.ok(&["provider", "list"]);
    assert_eq!(ran.json["providers"][1]["enabled"], false, "{}", ran.raw);
}

#[test]
fn a_fallback_replaced_during_a_request_is_not_asked() {
    let old = Server::start(0, |_| image_reply());
    let env = Env::new();
    let own = [
        "provider",
        "add",
        "backup",
        "--preset",
        "openai",
        "--enable",
        "--no-auth",
        "--base-url",
    ];
    env.ok(&[&own[..], &[&*old.url]].concat());
    let steps = [
        env.command(&["provider", "remove", "backup"]),
        env.command(&["provider", "add", "backup", "--preset", "mock", "--enable"]),
    ];
    let steps = std::sync::Mutex::new(steps);
    let server = Server::start(0, move |_| {
        for step in steps.lock().unwrap().iter_mut() {
            assert!(step.output().unwrap().status.success());
        }
        error_reply(429, "rate_limit_exceeded")
    });
    env.ok(&[
        "provider",
        "set",
        "gpt",
        "--base-url",
        &server.url,
        "--api-key-env",
        "FAKE_KEY",
    ]);
    let ran = env.generate(&[]);
    assert_eq!(ran.code, 4, "{}", ran.raw);
    assert_eq!(ran.json["attempts"][1]["code"], "turned_off", "{}", ran.raw);
    assert_eq!(old.received().len(), 0);
}

#[test]
fn doctor_counts_only_what_it_knows() {
    let env = with_accounts(&[("sure", "0.9"), ("unclear", "unclear")]);
    env.ok(&["provider", "disable", "gpt"]);
    let accounts = |env: &Env| {
        let ran = env.run(&["doctor", "--connect"]);
        let checks = ran.json["checks"].as_array().unwrap().clone();
        let check = checks.iter().find(|c| c["name"] == "provider agy accounts");
        (ran.code, check.unwrap().clone())
    };
    let (code, check) = accounts(&env);
    let detail = check["detail"].as_str().unwrap();
    assert!(
        detail.starts_with("1 of 2 can be used now; 1 could not"),
        "{detail}"
    );
    assert_eq!((code, &check["status"]), (0, &"ok".into()));
    // Nobody is known to work, but one is worth a try.
    std::fs::write(env.path("sure/mode"), "signed-out").unwrap();
    let (code, check) = accounts(&env);
    assert_eq!((code, &check["status"]), (0, &"warn".into()));
    // Nobody can work, so nothing on this device can make an image.
    std::fs::write(env.path("unclear/mode"), "0").unwrap();
    let (code, check) = accounts(&env);
    assert_eq!((code, &check["status"]), (1, &"warn".into()));

    // Without agy the fallback is not ready, also without --connect.
    let env = Env::new();
    env.ok(&["provider", "disable", "gpt"]);
    let missing = [
        "--",
        "@self",
        "adapter",
        "antigravity-cli",
        "--agy",
        "no-such-agy",
    ];
    let mut add = vec!["provider", "add", "nano", "--kind", "command", "--enable"];
    add.extend(missing);
    env.ok(&add);
    let ran = env.run(&["doctor"]);
    assert_eq!(ran.code, 1, "{}", ran.raw);
    assert!(ran.raw.contains("(agy) was not found"), "{}", ran.raw);
    env.ok(&["provider", "remove", "nano"]);
    let agy = format!("--agy={}", example("fake_agy").display());
    add.truncate(6);
    add.extend(["--", "@self", "adapter", "antigravity-cli", &agy]);
    env.ok(&add);
    assert_eq!(env.ok(&["doctor"]).json["status"], "ok");
    // Another program that only mentions the name is not touched.
    env.ok(&["account", "add", "main", "--current"]);
    let own = [
        "provider",
        "add",
        "own",
        "--kind",
        "command",
        "--enable",
        "--",
        BIN,
        "antigravity-cli",
    ];
    env.ok(&own);
    env.ok(&["account", "remove", "main"]);
    let ran = env.ok(&["provider", "list"]);
    assert_eq!(ran.json["providers"][1]["enabled"], false, "{}", ran.raw);
    assert_eq!(ran.json["providers"][2]["enabled"], true, "{}", ran.raw);
}

#[test]
fn setup_changes_gpt_wherever_it_is_in_the_order() {
    let env = Env::new();
    env.ok(&["provider", "add", "other", "--preset", "openai", "--enable"]);
    env.ok(&["provider", "move", "other", "1"]);
    env.ok(&["provider", "disable", "gpt"]);
    let url = "https://proxy.example/v1";
    let ran = env.ok(&["setup", "--gpt", url, "--model", "m"]);
    let providers = ran.json["providers"].as_array().unwrap();
    assert_eq!(providers[0]["id"], "other");
    assert_ne!(providers[0]["model"], "m");
    assert_eq!(providers[1]["model"], "m");
    assert_eq!(providers[1]["enabled"], true);
    assert_eq!(providers[1]["base_url"], url);
}

#[test]
fn accounts_are_managed() {
    let env = Env::new();
    env.ok(&["account", "add", "main", "--current"]);
    let ran = env.ok(&["account", "add", "work"]);
    let folder = PathBuf::from(ran.json["accounts"][1]["folder"].as_str().unwrap());
    assert!(folder.starts_with(env.path("ib")));
    assert_eq!(env.run(&["account", "add", "work"]).code, 2);
    assert_eq!(env.run(&["account", "add", "again", "--current"]).code, 2);
    assert_eq!(
        env.run(&["account", "add", "x", "--folder", "missing"])
            .code,
        2
    );
    // Removing deletes the folder image-bridge made, and never one the user named.
    std::fs::create_dir_all(&folder).unwrap();
    env.ok(&["account", "remove", "work"]);
    assert!(!folder.exists());
    std::fs::create_dir(env.path("mine")).unwrap();
    env.ok(&["account", "add", "mine", "--folder", "mine"]);
    env.ok(&["account", "remove", "mine"]);
    assert!(env.path("mine").exists());
    let ran = env.ok(&["account", "list"]);
    assert_eq!(ran.json["accounts"].as_array().unwrap().len(), 1);
}

/// A home folder with one sign-in of agy, which Paseo uses too, and three in T3 Code, one of them the
/// same person.
fn with_sign_ins() -> Env {
    let env = Env::new();
    let data = env.path("home/.t3/userdata");
    let folder = |name: &str| {
        let hash: String = Sha256::digest(name.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        data.join("providers/antigravity").join(hash)
    };
    for (folder, who, mode) in [
        (env.path("home/.gemini"), "a@mail.example", "1"),
        (folder("antigravity"), "b@mail.example", "0.5"),
        (folder("antigravity_2"), "A@mail.example", "0.5"),
        (folder("work"), "c@mail.example", "signed-out"),
    ] {
        std::fs::create_dir_all(folder.join("antigravity-acp")).unwrap();
        std::fs::write(folder.join("who"), who).unwrap();
        std::fs::write(folder.join("mode"), mode).unwrap();
    }
    std::fs::create_dir(env.path("home/.paseo")).unwrap();
    std::fs::write(env.path("home/.paseo/config.json"), "{}").unwrap();
    std::fs::write(
        data.join("settings.json"),
        r#"{"providerInstances":{"antigravity":{},"antigravity_2":{},"work":{},"codex":{}}}"#,
    )
    .unwrap();
    env
}

#[test]
fn setup_reports_first_and_changes_only_what_was_chosen() {
    let env = with_sign_ins();
    let agy = example("fake_agy").display().to_string();
    let setup = |extra: &[&str]| {
        let mut args = vec!["setup", "--agy", &*agy];
        args.extend(extra);
        env.run(&args)
    };
    let ran = setup(&[]);
    assert_eq!(ran.code, 0, "{}", ran.raw);
    assert_eq!(ran.json["changed"], false);
    assert_eq!(ran.json["codex"]["usable"], false);
    assert!(!ran.raw.contains("mail.example"), "{}", ran.raw);
    let accounts = ran.json["accounts"].as_array().unwrap();
    let names: Vec<&str> = accounts
        .iter()
        .map(|a| a["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["agy", "t3-1", "t3-2", "t3-work"]);
    assert_eq!(accounts[2]["same_person_as"], "agy");
    assert_eq!(accounts[3]["state"], "not signed in");
    assert_eq!(
        accounts[0]["source"],
        "the Antigravity CLI, Paseo: antigravity"
    );
    assert_eq!(ran.json["sign_in_help"], Value::Null);
    assert_eq!(ran.json["model_now"], "gpt-image-2.6-sunburst");
    assert!(!env.path("ib/config.toml").exists());

    // Impossible choices change nothing.
    for wrong in [
        &["--gpt", "codex"][..],
        &["--gpt", "http://proxy.example/v1"],
        &["--antigravity", "nobody"],
        &["--antigravity", "all,agy"],
    ] {
        assert_eq!(setup(wrong).code, 2, "{wrong:?}");
    }
    assert!(!env.path("ib/config.toml").exists());

    let ids = |ran: &Ran| -> Vec<String> {
        let all = ran.json["accounts"].as_array().unwrap().iter();
        all.map(|a| a["id"].as_str().unwrap().into()).collect()
    };
    // `all` takes every person once.
    let ran = setup(&["--antigravity", "all"]);
    assert_eq!(ids(&ran), ["agy", "t3-1"], "{}", ran.raw);
    let codex = env.path("home/.codex");
    std::fs::create_dir(&codex).unwrap();
    std::fs::write(
        codex.join("config.toml"),
        format!(
            "model_provider = \"p\"\n[model_providers.p]\nbase_url = \"http://127.0.0.1:9/v1\"\n\
             experimental_bearer_token = \"{FAKE_KEY}\"\n"
        ),
    )
    .unwrap();
    let ran = setup(&["--gpt", "codex", "--antigravity", "t3-1,t3-2"]);
    assert_eq!(ids(&ran), ["t3-1", "t3-2"], "{}", ran.raw);
    assert_eq!(ran.json["needs_key"], false);
    let providers = ran.json["providers"].as_array().unwrap();
    assert_eq!(providers.len(), 2);
    assert_eq!(providers[0]["codex"], true);
    assert_eq!(providers[1]["enabled"], true);

    // Turning the fallback off keeps the accounts for later.
    let ran = setup(&["--antigravity", "none", "--gpt", "openai"]);
    assert_eq!(ran.json["providers"][1]["enabled"], false);
    assert_eq!(ran.json["providers"][0].get("codex"), None);
    assert_eq!(ids(&ran).len(), 2);
    let ran = setup(&[]);
    assert_eq!(ran.json["changes"], serde_json::json!([]));
    let mut accounts = ran.json["accounts"].as_array().unwrap().iter();
    assert!(accounts.all(|a| a["in_use"] == false), "{}", ran.raw);
}

#[test]
fn setup_explains_missing_and_changed_sign_ins() {
    let env = with_sign_ins();
    let agy = example("fake_agy");
    let home = env.path("home");
    let setup = |extra: &[&str]| {
        let mut args = vec!["setup"];
        args.extend(extra);
        // Only the places that the program knows by itself.
        let output = env.command(&args).env("PATH", &home).output().unwrap();
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let asks = |ran: &Value, words: &str| {
        let ask = ran["ask_user"][1].as_str().unwrap();
        assert!(ask.contains(words), "{ran}");
    };
    // No agy at all: the setup works without the fallback.
    let ran = setup(&[]);
    assert_eq!(ran["accounts"].as_array().unwrap().len(), 0);
    assert!(ran["sign_in_help"].as_str().unwrap().contains("not found"));
    asks(&ran, "do without");
    assert_eq!(setup(&["--gpt", "openai"])["status"], "ok");

    // The copy that T3 Code installs for itself.
    let system = match std::env::consts::OS {
        "windows" => "win32",
        "macos" => "darwin",
        other => other,
    };
    let cpu = if cfg!(target_arch = "x86_64") {
        "x64"
    } else {
        "arm64"
    };
    let managed = env
        .path("home/.t3/tools/antigravity-acp")
        .join(format!("{system}-{cpu}"));
    std::fs::create_dir_all(managed.join("versions/abc1")).unwrap();
    std::fs::write(managed.join("active.json"), r#"{"releaseId":"abc1"}"#).unwrap();
    let name = if cfg!(windows) {
        "agy.exe"
    } else {
        "antigravity"
    };
    std::fs::copy(&agy, managed.join("versions/abc1").join(name)).unwrap();
    let ran = setup(&[]);
    assert_eq!(ran["accounts"].as_array().unwrap().len(), 4, "{ran}");
    assert_eq!(ran["sign_in_help"], Value::Null);
    asks(&ran, "which of these accounts");
    assert_eq!(ran["changes"], serde_json::json!([]));

    // A chosen account that is not signed in is named, and later changes are reported.
    let ran = setup(&["--antigravity", "t3-1,t3-work"]);
    let warning = ran["warnings"][0].as_str().unwrap();
    assert!(
        warning.contains("'t3-work'") && warning.contains("T3 Code"),
        "{ran}"
    );
    let ran = setup(&[]);
    let changes = ran["changes"].to_string();
    assert!(
        changes.contains("'t3-work' is in use but not signed in"),
        "{ran}"
    );
    assert!(changes.contains("not in use: agy"), "{ran}");
    env.ok(&["provider", "disable", "gpt"]);
    let output = env
        .command(&["doctor", "--connect"])
        .env("PATH", &home)
        .output()
        .unwrap();
    let doctor = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(doctor.contains("1 of 2 can be used now"), "{doctor}");

    // Everybody signed out.
    let folders = std::fs::read_dir(env.path("home/.t3/userdata/providers/antigravity")).unwrap();
    for folder in folders.flatten() {
        std::fs::write(folder.path().join("mode"), "signed-out").unwrap();
    }
    std::fs::write(env.path("home/.gemini/mode"), "signed-out").unwrap();
    let ran = setup(&[]);
    asks(&ran, "sign in to one now");
    assert!(ran["accounts"][0]["sign_in"].is_string());

    // Which agents are here, and which have the skill.
    std::fs::create_dir_all(env.path("home/.claude")).unwrap();
    let agents = || -> Vec<(String, bool)> {
        let ran = setup(&[]);
        let all = ran["agents"].as_array().unwrap().iter();
        all.map(|a| (a["name"].as_str().unwrap().into(), a["has_skill"] == true))
            .collect()
    };
    let expect = |claude| vec![("claude".into(), claude), ("antigravity".into(), false)];
    assert_eq!(agents(), expect(false));
    env.ok(&["install", "--agent", "claude"]);
    assert_eq!(agents(), expect(true));
}

#[test]
fn the_connection_of_codex_is_used_as_it_is() {
    let server = Server::start(0, |_| image_reply());
    let env = Env::new();
    env.ok(&["provider", "set", "gpt", "--codex"]);
    // No Codex settings: nothing was sent, so a fallback may run.
    assert_eq!(env.generate(&[]).code, 4);

    let codex = env.path("home/.codex");
    std::fs::create_dir(&codex).unwrap();
    let settings = format!(
        "model_provider = \"proxy\"\n[model_providers.proxy]\nbase_url = \"{}\"\n\
         experimental_bearer_token = \"{FAKE_KEY}\"\n",
        server.url
    );
    std::fs::write(codex.join("config.toml"), &settings).unwrap();
    env.ok(&["doctor"]);
    let ran = env.generate(&[]);
    assert_eq!(ran.code, 0, "{}", ran.raw);
    let sent = server.received();
    let expected = format!("Bearer {FAKE_KEY}");
    assert_eq!(sent[0].header("authorization"), Some(&*expected));
    let saved = std::fs::read_to_string(env.path("ib/config.toml")).unwrap();
    assert!(!saved.contains(FAKE_KEY) && !saved.contains(&server.url));

    // Broken settings must not be quoted, because the line may hold the key (see `run`).
    std::fs::write(codex.join("config.toml"), settings.replace("\"\n", "\n")).unwrap();
    assert_eq!(env.run(&["doctor"]).code, 1);
    // A server of its own replaces the connection of Codex.
    env.ok(&[
        "provider",
        "set",
        "gpt",
        "--base-url",
        &server.url,
        "--no-auth",
    ]);
    let ran = env.run(&["generate", "--prompt", "x", "--out", "b.png"]);
    assert_eq!(ran.code, 0, "{}", ran.raw);
    assert_eq!(server.received()[1].header("authorization"), None);
}

#[test]
fn an_image_the_agent_only_looked_at_is_not_a_result() {
    let env = Env::new();
    let agy = example("fake_agy").display().to_string();
    env.ok(&[
        "provider",
        "add",
        "agy",
        "--kind",
        "command",
        "--enable",
        "--",
        "@self",
        "adapter",
        "antigravity-cli",
        "--agy",
        &agy,
    ]);
    let ran = env.run(&[
        "generate",
        "--prompt",
        "ONLY-A-COPY",
        "--out",
        "c.png",
        "--provider",
        "agy",
    ]);
    assert_eq!(ran.code, 5, "{}", ran.raw);
    assert!(!env.path("c.png").exists());
}

#[test]
fn a_fallback_agent_cannot_call_image_bridge_again() {
    let server = Server::start(0, |_| image_reply());
    let env = Env::with(&server);
    let args = ["generate", "--prompt", "x", "--out", "out.png"];
    let nested = |args: &[&str]| {
        let mut command = env.command(args);
        command.env("IMAGE_BRIDGE_ADAPTER", "1").output().unwrap()
    };
    let output = nested(&args);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(server.received().len(), 0);
    assert!(!env.path("out.png").exists());
    assert_eq!(env.pending(), 0);
}

#[test]
fn stuck_adapter_is_stopped() {
    let env = Env::new();
    let sleeper = if cfg!(windows) {
        vec!["powershell", "-NoProfile", "-Command", "Start-Sleep 60"]
    } else {
        vec!["/bin/sh", "-c", "sleep 60"]
    };
    let mut args = vec![
        "provider",
        "add",
        "slow",
        "--kind",
        "command",
        "--enable",
        "--timeout-secs",
        "5",
        "--",
    ];
    args.extend(sleeper);
    env.ok(&args);
    let start = Instant::now();
    let ran = env.generate(&["--provider", "slow"]);
    assert_eq!(ran.code, 5, "{}", ran.raw);
    let seconds = start.elapsed().as_secs();
    assert!((5..25).contains(&seconds), "{seconds}: {}", ran.raw);
    assert!(ran.raw.contains("stopped after 5 seconds"), "{}", ran.raw);
}

#[test]
fn doctor_is_offline_unless_asked() {
    let server = Server::start(0, |_| {
        Reply::Json(200, r#"{"data":[{"id":"gpt-image-2.6-sunburst"}]}"#.into())
    });
    let env = Env::with(&server);
    let ran = env.ok(&["doctor"]);
    assert_eq!(ran.json["network_used"], false);
    // Only the retired model is worth a warning.
    assert!(!ran.raw.contains("2027-02-10"), "{}", ran.raw);
    env.ok(&["provider", "set", "gpt", "--model", "gpt-image-2"]);
    assert!(env.ok(&["doctor"]).raw.contains("2027-02-10"));
    env.ok(&[
        "provider",
        "set",
        "gpt",
        "--model",
        "gpt-image-2.6-sunburst",
    ]);
    assert_eq!(server.received().len(), 0);
    let ran = env.ok(&["doctor", "--connect"]);
    assert!(ran.raw.contains("is listed"), "{}", ran.raw);
    assert_eq!(server.received()[0].method, "GET");
    assert_eq!(server.received()[0].path, "/v1/models");
    // Another name for the same model is offered first.
    let server = Server::start(0, |_| {
        let ids = r#"{"id":"chat"},{"id":"gpt-image-2.5"},{"id":"paid/gpt-image-2.6-sunburst"}"#;
        Reply::Json(200, format!(r#"{{"data":[{ids}]}}"#))
    });
    env.ok(&["provider", "set", "gpt", "--base-url", &server.url]);
    env.ok(&["provider", "set", "gpt", "--api-key-env", "FAKE_KEY"]);
    let ran = env.ok(&["doctor", "--connect"]);
    let offer = "lists paid/gpt-image-2.6-sunburst, gpt-image-2.5. The first one is the same";
    assert!(ran.raw.contains(offer), "{}", ran.raw);
    assert_eq!(ran.json["status"], "warnings");
    assert_eq!(
        ran.json["warnings"],
        serde_json::json!(["provider gpt connection"])
    );
    let ran = env.ok(&["setup", "--model", "paid/gpt-image-2.6-sunburst"]);
    assert_eq!(
        ran.json["providers"][0]["model"],
        "paid/gpt-image-2.6-sunburst"
    );
    assert!(env.ok(&["doctor", "--connect"]).raw.contains("is listed"));
    // A key that was not sent was not accepted either.
    env.ok(&["provider", "set", "gpt", "--no-auth"]);
    let ran = env.ok(&["doctor", "--connect"]);
    assert!(!ran.raw.contains("key accepted"), "{}", ran.raw);
    // The last key behind a name is gone and only chat models are left.
    let server = Server::start(0, |_| {
        Reply::Json(200, r#"{"data":[{"id":"chat"}]}"#.into())
    });
    env.ok(&[
        "provider",
        "set",
        "gpt",
        "--base-url",
        &server.url,
        "--no-auth",
    ]);
    let ran = env.ok(&["doctor", "--connect"]);
    assert_eq!(ran.json["status"], "warnings", "{}", ran.raw);
    assert!(ran.raw.contains("does not list 'paid/"), "{}", ran.raw);
    env.ok(&["provider", "disable", "gpt"]);
    assert_eq!(env.run(&["doctor"]).code, 1);
    std::fs::write(env.path("ib/config.toml"), "schema = 1\nkey = 'x'\n").unwrap();
    assert_eq!(env.run(&["doctor"]).code, 1);
}

#[test]
fn install_update_uninstall() {
    let env = Env::new();
    let codex = env.path("home/.agents/skills/image-bridge");
    let claude = env.path("home/.claude/skills/image-bridge");
    let antigravity = env.path("home/.gemini/config/skills/image-bridge");
    let neighbour = env.path("home/.claude/skills/other/SKILL.md");
    std::fs::create_dir_all(neighbour.parent().unwrap()).unwrap();
    std::fs::write(&neighbour, "keep").unwrap();

    assert_eq!(env.run(&["install"]).code, 2);
    let args = [
        "install",
        "--agent",
        "codex",
        "--agent",
        "pi",
        "--agent",
        "claude",
        "--agent",
        "antigravity",
    ];
    let mut dry = args.to_vec();
    dry.push("--dry-run");
    env.ok(&dry);
    assert!(!codex.exists());
    let ran = env.ok(&args);
    // Codex and Pi share one folder.
    assert_eq!(ran.json["skills"].as_array().unwrap().len(), 3);
    let binary = PathBuf::from(ran.json["binary"].as_str().unwrap());
    let skill = std::fs::read_to_string(codex.join("SKILL.md")).unwrap();
    assert!(skill.contains(binary.to_str().unwrap()));
    assert!(claude.join("references/providers.md").exists());
    assert!(antigravity.join("SKILL.md").exists());

    // The installed copy works by itself and updates every target.
    let installed = env.command(&["install"]);
    let mut again = Command::new(&binary);
    again
        .args(installed.get_args())
        .stdin(Stdio::null())
        .current_dir(env.dir.path())
        .env_clear();
    for (name, value) in installed.get_envs() {
        if let Some(value) = value {
            again.env(name, value);
        }
    }
    for name in ["SYSTEMROOT", "PATH"] {
        if let Some(value) = std::env::var_os(name) {
            again.env(name, value);
        }
    }
    let output = again.output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );

    // Local edits are not lost silently.
    std::fs::write(claude.join("SKILL.md"), "edited").unwrap();
    std::fs::write(codex.join("notes.txt"), "user file").unwrap();
    assert_eq!(env.run(&["install"]).code, 2);
    let ran = env.ok(&["uninstall"]);
    assert_eq!(ran.json["kept"].as_array().unwrap().len(), 1);
    assert_eq!(
        std::fs::read_to_string(claude.join("SKILL.md")).unwrap(),
        "edited"
    );
    assert!(!binary.exists());
    assert!(!codex.join("SKILL.md").exists());
    assert!(!antigravity.exists());
    assert!(codex.join("notes.txt").exists());
    env.ok(&["uninstall", "--force"]);
    assert!(!claude.exists());
    assert_eq!(std::fs::read_to_string(&neighbour).unwrap(), "keep");
    assert_eq!(env.run(&["uninstall"]).code, 2);
}

#[test]
fn installing_for_codex_turns_its_image_skill_off() {
    let env = Env::new();
    let settings = env.path("home/.codex/config.toml");
    // Without Codex on the device nothing is created for it.
    let ran = env.ok(&["install", "--agent", "codex"]);
    assert_eq!(ran.json["codex_imagegen"], "no_codex");
    assert!(!settings.parent().unwrap().exists());

    let before = "model = \"m\" # mine\n\n[features]\nx = true\n";
    std::fs::create_dir(settings.parent().unwrap()).unwrap();
    std::fs::write(&settings, before).unwrap();
    let read = || std::fs::read_to_string(&settings).unwrap();
    let ran = env.ok(&["install", "--agent", "codex", "--dry-run"]);
    assert_eq!(ran.json["codex_imagegen"], "turned_off");
    // Another agent and an update are no reason to change Codex.
    env.ok(&["install", "--agent", "claude"]);
    env.ok(&["install"]);
    assert_eq!(read(), before);

    env.ok(&["install", "--agent", "codex"]);
    let changed = read();
    assert!(changed.starts_with(before) && changed.contains("imagegen/SKILL.md"));
    env.ok(&["install", "--agent", "codex"]);
    assert_eq!(read(), changed);
    env.ok(&["install", "--codex-imagegen", "keep"]);
    assert_eq!(read(), before);
    // The choice is remembered.
    env.ok(&["install", "--agent", "codex"]);
    assert_eq!(read(), before);
    env.ok(&["install", "--codex-imagegen", "off"]);
    assert_eq!(read(), changed);
    // An entry the user took out does not come back.
    std::fs::write(&settings, before).unwrap();
    env.ok(&["install", "--agent", "codex"]);
    assert_eq!(read(), before);
    env.ok(&["install", "--codex-imagegen", "off"]);
    env.ok(&["uninstall", "--dry-run"]);
    assert_eq!(read(), changed);
    env.ok(&["uninstall"]);
    assert_eq!(read(), before);

    // Settings that cannot be read do not stop the installation and are not quoted.
    let broken = format!("token = \"{FAKE_KEY}\nx");
    std::fs::write(&settings, &broken).unwrap();
    let ran = env.ok(&["install", "--agent", "codex"]);
    assert_eq!(ran.json["codex_imagegen"], "failed");
    assert_eq!(read(), broken);
}

#[test]
fn install_refuses_foreign_folders() {
    let env = Env::new();
    let dir = env.path("skills/image-bridge");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("SKILL.md"), "someone else's").unwrap();
    let ran = env.run(&["install", "--skills-dir", "skills", "--force"]);
    assert_eq!(ran.code, 2, "{}", ran.raw);
    assert_eq!(
        std::fs::read_to_string(dir.join("SKILL.md")).unwrap(),
        "someone else's"
    );
    assert!(!env.path("ib").join("bin").exists());
}

#[test]
fn update_replaces_the_program_while_it_runs() {
    let server = Server::start(0, |_| Reply::Stall);
    let env = Env::with(&server);
    let ran = env.ok(&["install", "--agent", "codex"]);
    let binary = ran.json["binary"].as_str().unwrap().to_string();
    let template = env.command(&["generate", "--prompt", "x", "--out", "x.png"]);
    let mut busy = Command::new(&binary);
    busy.args(template.get_args())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    for (name, value) in template.get_envs() {
        if let Some(value) = value {
            busy.env(name, value);
        }
    }
    let mut busy = busy.spawn().unwrap();
    while server.received().is_empty() {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    env.ok(&["install"]);
    env.ok(&["uninstall"]);
    assert!(!Path::new(&binary).exists());
    busy.kill().unwrap();
    busy.wait().unwrap();
}

/// Lists the recovery folder.
fn recovered(env: &Env) -> Vec<PathBuf> {
    std::fs::read_dir(env.path("ib/state/recovered"))
        .map(|entries| entries.flatten().map(|e| e.path()).collect())
        .unwrap_or_default()
}

fn add_script_adapter(env: &Env, windows: &str, unix: &str) {
    let mut args = vec![
        "provider",
        "add",
        "s",
        "--kind",
        "command",
        "--enable",
        "--timeout-secs",
        // The first start of PowerShell takes long on a busy build machine.
        "120",
        "--",
    ];
    if cfg!(windows) {
        args.extend(["powershell", "-NoProfile", "-Command", windows]);
    } else {
        args.extend(["/bin/sh", "-c", unix]);
    }
    env.ok(&args);
}

#[test]
fn certain_failure_of_a_repeat_keeps_the_first_record() {
    let count = std::sync::atomic::AtomicU32::new(0);
    let server = Server::start(0, move |_| {
        match count.fetch_add(1, std::sync::atomic::Ordering::SeqCst) {
            0 => error_reply(504, "timeout"),
            1 => error_reply(429, "rate_limit"),
            _ => image_reply(),
        }
    });
    let env = Env::with(&server);
    assert_eq!(env.generate(&[]).code, 5);
    assert_eq!(env.generate(&["--allow-duplicate"]).code, 4);
    assert_eq!(env.generate(&[]).code, 7);
    assert_eq!(env.generate(&["--allow-duplicate"]).code, 0);
    // The delivered image settles the earlier attempt.
    assert_eq!(env.pending(), 0);
}

#[test]
fn unusual_paid_responses_are_kept() {
    let link = format!("https://files.example/a.png?signature={}", "x".repeat(900));
    let body = format!(r#"{{"data":[{{"url":"{link}"}}],"note":"{FAKE_KEY}"}}"#);
    let server = Server::start(0, move |_| Reply::Json(200, body.clone()));
    let env = Env::with(&server);
    let ran = env.generate(&[]);
    assert_eq!(ran.code, 5);
    let message = ran.json["message"].as_str().unwrap();
    assert!(message.contains("req-fake"), "{message}");
    let kept = recovered(&env);
    assert_eq!(kept.len(), 1);
    assert!(
        message.contains(kept[0].file_name().unwrap().to_str().unwrap()),
        "{message}"
    );
    let text = std::fs::read_to_string(&kept[0]).unwrap();
    assert!(text.contains(&link));
    assert!(!text.contains(FAKE_KEY));
}

#[test]
fn partly_usable_response_keeps_the_rest() {
    let link = format!("https://files.example/a.png?signature={}", "x".repeat(900));
    let data = base64::engine::general_purpose::STANDARD.encode(PNG);
    let body = format!(r#"{{"data":[{{"b64_json":"{data}"}},{{"url":"{link}"}}]}}"#);
    let server = Server::start(0, move |_| Reply::Json(200, body.clone()));
    let env = Env::with(&server);
    let ran = env.generate(&["--count", "2"]);
    assert_eq!(ran.code, 0, "{}", ran.raw);
    let kept = recovered(&env);
    assert_eq!(kept.len(), 1);
    assert!(std::fs::read_to_string(&kept[0]).unwrap().contains(&link));
    assert!(
        ran.raw
            .contains(kept[0].file_name().unwrap().to_str().unwrap())
    );
}

#[test]
fn damaged_images_never_replace_a_file() {
    let data = base64::engine::general_purpose::STANDARD.encode(&PNG[..PNG.len() / 2]);
    let body = format!(r#"{{"data":[{{"b64_json":"{data}"}}]}}"#);
    let server = Server::start(0, move |_| Reply::Json(200, body.clone()));
    let env = Env::with(&server);
    std::fs::write(env.path("out.png"), "mine").unwrap();
    std::fs::write(env.path("cut.png"), &PNG[..8]).unwrap();
    assert_eq!(env.generate(&["--overwrite"]).code, 5);
    let import = [
        "import",
        "--from",
        "cut.png",
        "--out",
        "out.png",
        "--overwrite",
    ];
    assert_eq!(env.run(&import).code, 6);
    assert_eq!(std::fs::read(env.path("out.png")).unwrap(), b"mine");
    assert_eq!(recovered(&env).len(), 1);
}

#[test]
fn parser_errors_are_json_too() {
    let ran = Env::new().run(&["generate", "--out", "x.png", "--nonsense"]);
    assert_eq!(ran.code, 2);
    assert_eq!(ran.json["kind"], "usage", "{}", ran.raw);
}

#[test]
fn replaced_and_missing_install_files_are_noticed() {
    let env = Env::new();
    let ran = env.ok(&["install", "--agent", "codex"]);
    let binary = PathBuf::from(ran.json["binary"].as_str().unwrap());
    let skill = env.path("home/.agents/skills/image-bridge/SKILL.md");
    std::fs::remove_file(&skill).unwrap();
    assert!(env.run(&["doctor"]).raw.contains("lacks SKILL.md"));
    env.ok(&["install"]);
    assert!(skill.exists());
    std::fs::write(&binary, "another program").unwrap();
    assert!(
        env.run(&["doctor"])
            .raw
            .contains("is not the installed program")
    );
    assert_eq!(env.run(&["install"]).code, 2);
    let ran = env.ok(&["uninstall"]);
    assert_eq!(ran.json["kept"].as_array().unwrap().len(), 1, "{}", ran.raw);
    assert_eq!(std::fs::read(&binary).unwrap(), b"another program");
    env.ok(&["uninstall", "--force"]);
    assert!(!binary.exists());
}

#[test]
fn images_from_a_failed_adapter_are_kept() {
    let env = Env::new();
    std::fs::write(env.path("home/source.png"), PNG).unwrap();
    add_script_adapter(
        &env,
        "Copy-Item $env:USERPROFILE/source.png $env:IMAGE_BRIDGE_OUTPUT_DIR/x.png; 'broken'",
        "cp $HOME/source.png $IMAGE_BRIDGE_OUTPUT_DIR/x.png; echo broken",
    );
    let ran = env.generate(&["--provider", "s"]);
    assert_eq!(ran.code, 5, "{}", ran.raw);
    let kept = recovered(&env);
    assert_eq!(kept.len(), 1, "{}", ran.raw);
    assert_eq!(std::fs::read(&kept[0]).unwrap(), PNG);
}

#[test]
fn background_process_does_not_hide_the_answer() {
    let env = Env::new();
    std::fs::write(env.path("home/source.png"), PNG).unwrap();
    add_script_adapter(
        &env,
        "Copy-Item $env:USERPROFILE/source.png $env:IMAGE_BRIDGE_OUTPUT_DIR/x.png; \
         $i = New-Object System.Diagnostics.ProcessStartInfo 'powershell'; $i.Arguments = '-NoProfile -Command Start-Sleep 9'; \
         $i.UseShellExecute = $false; [void][System.Diagnostics.Process]::Start($i); \
         '{\"protocol\":\"image-bridge.adapter/1\",\"status\":\"ok\",\"images\":[\"x.png\"]}'",
        "cp $HOME/source.png $IMAGE_BRIDGE_OUTPUT_DIR/x.png; sleep 9 & \
         echo '{\"protocol\":\"image-bridge.adapter/1\",\"status\":\"ok\",\"images\":[\"x.png\"]}'",
    );
    let ran = env.generate(&["--provider", "s"]);
    assert_eq!(ran.code, 0, "{}", ran.raw);
}

#[test]
fn handoff_repeats_the_original_options() {
    let env = Env::new();
    env.ok(&["provider", "add", "host", "--preset", "claude", "--enable"]);
    std::fs::write(env.path("out.png"), "old").unwrap();
    let ran = env.generate(&["--provider", "host", "--count", "2", "--overwrite"]);
    assert_eq!(ran.code, 10, "{}", ran.raw);
    let then_run = ran.json["then_run"].as_array().unwrap();
    assert_eq!(then_run.iter().filter(|a| *a == "--from").count(), 2);
    assert!(then_run.iter().any(|a| a == "--overwrite"));
    assert!(
        then_run
            .iter()
            .any(|a| a.as_str().unwrap().ends_with("out.png"))
    );
    // Nothing else may run after an explicit --provider.
    assert!(ran.json["if_tool_missing"].is_null());
}

#[test]
fn same_folder_spelled_differently_keeps_the_program() {
    let env = Env::new();
    std::fs::create_dir_all(env.path("Tools/bin")).unwrap();
    let other = if cfg!(windows) {
        "tools/BIN".to_string()
    } else {
        #[cfg(unix)]
        std::os::unix::fs::symlink(env.path("Tools"), env.path("link")).unwrap();
        "link/bin".to_string()
    };
    env.ok(&["install", "--agent", "codex", "--bin-dir", "Tools/bin"]);
    let ran = env.ok(&["install", "--bin-dir", &other, "--force"]);
    assert!(Path::new(ran.json["binary"].as_str().unwrap()).is_file());
}

#[test]
fn purge_reports_what_it_could_not_remove() {
    let env = Env::new();
    env.ok(&["install", "--agent", "codex"]);
    env.ok(&["provider", "set", "gpt", "--model", "other"]);
    let config = env.path("ib/config.toml");
    let good = std::fs::read(&config).unwrap();
    std::fs::write(&config, "broken").unwrap();
    assert_eq!(env.run(&["uninstall", "--purge"]).code, 2);
    assert!(
        env.path("home/.agents/skills/image-bridge/SKILL.md")
            .exists()
    );
    std::fs::write(&config, good).unwrap();
    // The credential store is off here, so the key cannot be checked or deleted.
    let ran = env.ok(&["uninstall", "--purge"]);
    assert_eq!(ran.json["kept"].as_array().unwrap().len(), 2, "{}", ran.raw);
    assert!(config.exists());
}

#[test]
fn no_auth_ends_with_a_new_server_or_auth() {
    let env = Env::new();
    let no_auth = |ran: &Ran| ran.json["providers"][0].get("no_auth").is_some();
    let local = [
        "provider",
        "set",
        "gpt",
        "--base-url",
        "http://127.0.0.1:1/v1",
        "--no-auth",
    ];
    assert!(no_auth(&env.ok(&local)));
    assert!(!no_auth(&env.ok(&["provider", "set", "gpt", "--auth"])));
    assert!(no_auth(&env.ok(&local)));
    let openai = [
        "provider",
        "set",
        "gpt",
        "--base-url",
        "https://api.openai.com/v1",
    ];
    assert!(!no_auth(&env.ok(&openai)));
}

#[test]
fn key_commands_never_take_or_show_a_key() {
    let server = Server::start(0, |_| image_reply());
    let env = Env::with(&server);
    let ran = env.ok(&["key", "status"]);
    assert_eq!(ran.json["found"], true);
    assert_eq!(ran.json["source"], "environment variable FAKE_KEY");
    // No terminal: refuse instead of waiting for input.
    assert_eq!(env.run(&["key", "set"]).code, 2);
    // The store is turned off in tests.
    assert_eq!(env.run(&["key", "delete"]).code, 2);
}
