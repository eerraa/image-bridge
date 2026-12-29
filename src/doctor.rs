//! Local diagnostics. Sends nothing unless `--connect` is given, and never generates.

use crate::accounts::{self, Account, State};
use crate::config::{Config, ProviderKind, origin};
use crate::install::{Receipt, SkillState, inspect};
use crate::paths::Paths;
use crate::secrets::{self, Auth};
use crate::util::{Output, Res, now_unix};
use crate::{adapters, openai, pending};
use serde_json::{Value, json};
use std::path::Path;

struct Report {
    checks: Vec<Value>,
    text: String,
}

impl Report {
    fn add(&mut self, name: &str, status: &str, detail: impl Into<String>) {
        let detail = detail.into();
        self.text
            .push_str(&format!("[{status}] {name}: {detail}\n"));
        self.checks
            .push(json!({ "name": name, "status": status, "detail": detail }));
    }
}

/// Whether an account could make an image now, and whether one is worth a try. Free.
fn antigravity(paths: &Paths, config: &Config, agy: &Path) -> (&'static str, String, bool) {
    let mut all = config.accounts.clone();
    if all.is_empty() {
        all.push(Account::current("agy"));
    }
    let states = accounts::check_all(&all, agy);
    let (order, left_out) = accounts::order(&all, &states, &accounts::resting(paths), now_unix());
    let unknown = order
        .iter()
        .filter(|a| {
            all.iter()
                .zip(&states)
                .any(|(b, s)| b == **a && *s == State::Unknown)
        })
        .count();
    let ready = order.len() - unknown;
    let mut detail = format!("{ready} of {} can be used now", all.len());
    if unknown > 0 {
        detail.push_str(&format!(
            "; {unknown} could not be checked and will be tried after the others"
        ));
    }
    if !left_out.is_empty() {
        detail.push_str(&format!("; {}", left_out.join("; ")));
    }
    if order.is_empty() {
        detail.push_str(
            ". Sign in again, choose other accounts or turn this fallback off: see `image-bridge \
             setup --json`",
        );
        return ("warn", detail, false);
    }
    // Used-up accounts come back by themselves, signed-out ones do not.
    let signed_out = states.contains(&State::SignedOut);
    let warn = signed_out || ready == 0;
    (if warn { "warn" } else { "ok" }, detail, true)
}

pub fn run(paths: &Paths, connect: bool) -> Res<Output> {
    let mut report = Report {
        checks: Vec::new(),
        text: String::new(),
    };
    report.add(
        "version",
        "ok",
        format!(
            "{} ({}-{})",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH
        ),
    );
    let mut usable = 0;
    match Config::load(&paths.config_file) {
        Err(e) => report.add("config", "fail", e.message),
        Ok(config) => {
            let shown = paths.config_file.display();
            if paths.config_file.exists() {
                report.add("config", "ok", shown.to_string());
            } else {
                report.add(
                    "config",
                    "ok",
                    format!("built-in defaults (no file at {shown})"),
                );
            }
            for provider in &config.providers {
                let name = format!("provider {}", provider.id);
                if !provider.enabled {
                    report.add(&name, "info", "disabled");
                    continue;
                }
                match provider.kind {
                    ProviderKind::OpenaiImages => {
                        let connection = match secrets::connect(provider) {
                            Ok(connection) => connection,
                            Err(e) => {
                                report.add(&name, "warn", e.message);
                                continue;
                            }
                        };
                        let url = connection.url;
                        let server = origin(&url);
                        let model = provider.model();
                        if url.path().trim_matches('/').is_empty() {
                            report.add(
                                &name,
                                "warn",
                                "the base URL has no path; most servers need /v1",
                            );
                        }
                        if model.starts_with("gpt-image-2") && !model.starts_with("gpt-image-2.") {
                            report.add(
                                &name,
                                "warn",
                                "OpenAI lists gpt-image-2 as deprecated with shutdown on \
                                 2027-02-10; its replacements are gpt-image-2.6-sunburst and \
                                 gpt-image-2.6-flare. Switch with `image-bridge provider set \
                                 <id> --model <name>`",
                            );
                        }
                        let source = match connection.auth {
                            Auth::NotNeeded => Ok("no key needed".to_string()),
                            Auth::Key(key) => Ok(format!("key from {}", key.source)),
                            Auth::Missing(why) => Err(why),
                        };
                        match source {
                            Ok(source) => {
                                usable += 1;
                                report.add(&name, "ok", format!("{model} at {server}, {source}"));
                            }
                            Err(why) => {
                                report.add(&name, "warn", format!("{model} at {server}: {why}"));
                            }
                        }
                        if connect {
                            match openai::probe(provider)? {
                                Ok(detail) => {
                                    report.add(&format!("{name} connection"), "ok", detail)
                                }
                                Err(detail) => {
                                    report.add(&format!("{name} connection"), "warn", detail);
                                }
                            }
                        }
                    }
                    ProviderKind::Command => {
                        let program = &provider.command[0];
                        let agy = accounts::agy_of(provider).map(accounts::find_agy);
                        if let Some(None) = agy {
                            report.add(&name, "warn", "the Antigravity CLI (agy) was not found");
                            continue;
                        }
                        match adapters::resolve_program(program) {
                            Some(path) => {
                                let mut detail = format!("program {}", path.display());
                                if agy.is_some() && !config.accounts.is_empty() {
                                    let ids: Vec<&str> =
                                        config.accounts.iter().map(|a| &*a.id).collect();
                                    detail.push_str(&format!(
                                        "; accounts: {}. `image-bridge account check` shows what \
                                         each one has left",
                                        ids.join(", ")
                                    ));
                                }
                                report.add(&name, "ok", detail);
                                let mut possible = true;
                                if let (true, Some(Some(agy))) = (connect, agy) {
                                    let (status, detail, any) = antigravity(paths, &config, &agy);
                                    report.add(&format!("{name} accounts"), status, detail);
                                    possible = any;
                                }
                                usable += usize::from(possible);
                            }
                            None => {
                                report.add(&name, "warn", format!("program '{program}' not found"));
                            }
                        }
                    }
                    ProviderKind::Handoff => {
                        usable += 1;
                        report.add(
                            &name,
                            "info",
                            "depends on an image tool in the calling agent; cannot be checked here",
                        );
                    }
                }
            }
            if usable == 0 {
                report.add("providers", "fail", "no enabled provider is ready");
            }
        }
    }
    match Receipt::load(paths) {
        Err(e) => report.add("install", "warn", e.message),
        Ok(None) => report.add(
            "install",
            "info",
            "not installed; running from a build or archive",
        ),
        Ok(Some(receipt)) => {
            if receipt.binary.is_file() && !receipt.owns_binary() {
                let shown = receipt.binary.display();
                report.add(
                    "program",
                    "warn",
                    format!("{shown} is not the installed program"),
                );
            } else if receipt.binary.is_file() {
                report.add("program", "ok", receipt.binary.display().to_string());
            } else {
                report.add(
                    "program",
                    "fail",
                    format!("{} is missing", receipt.binary.display()),
                );
            }
            for dir in &receipt.skills {
                let shown = dir.display();
                match inspect(dir) {
                    SkillState::Ours { version } if version == receipt.version => {
                        report.add("skill", "ok", shown.to_string());
                    }
                    SkillState::Ours { version } => {
                        report.add("skill", "warn", format!("{shown} is version {version}"));
                    }
                    SkillState::Modified(files) => {
                        let files = files.join(", ");
                        report.add(
                            "skill",
                            "warn",
                            format!("{shown} has local changes: {files}"),
                        );
                    }
                    SkillState::Incomplete(files) => {
                        let files = files.join(", ");
                        report.add(
                            "skill",
                            "fail",
                            format!("{shown} lacks {files}; run install"),
                        );
                    }
                    SkillState::Missing => {
                        report.add("skill", "warn", format!("{shown} is missing"));
                    }
                    SkillState::Foreign => {
                        report.add(
                            "skill",
                            "warn",
                            format!("{shown} was replaced by something else"),
                        );
                    }
                }
            }
        }
    }
    let open = pending::list(&paths.state_dir).len();
    if open > 0 {
        report.add(
            "pending",
            "warn",
            format!("{open} request(s) with an unknown outcome; see `image-bridge pending list`"),
        );
    }
    let failed = report.checks.iter().any(|c| c["status"] == "fail");
    let warnings: Vec<&Value> = report
        .checks
        .iter()
        .filter(|c| c["status"] == "warn")
        .map(|c| &c["name"])
        .collect();
    let status = match (failed, warnings.is_empty()) {
        (true, _) => "problems",
        (false, false) => "warnings",
        (false, true) => "ok",
    };
    let mut output = Output::new(
        json!({
            "status": status,
            "warnings": warnings,
            "network_used": connect,
            "checks": report.checks,
        }),
        report.text.trim_end().to_string(),
    );
    output.exit = i32::from(failed);
    Ok(output)
}
