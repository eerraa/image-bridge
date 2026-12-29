//! Tries providers in order and decides when a fallback is allowed.

use crate::adapters;
use crate::config::{Config, Provider, ProviderKind, origin};
use crate::guidance;
use crate::images::Image;
use crate::openai;
use crate::paths::Paths;
use crate::pending::Pending;
use crate::request::{Request, check_size_for_model};
use crate::secrets::{self, Auth};
use crate::util::{EXIT_HANDOFF, Fail, Kind, Output, Res, usage};
use serde_json::{Value, json};

/// What one provider did with the request.
#[derive(Debug)]
pub enum Outcome {
    Images {
        images: Vec<Image>,
        model: Option<String>,
        request_id: Option<String>,
        warnings: Vec<String>,
    },
    /// Proven not processed. The only outcome that lets the next provider run.
    Unavailable {
        code: &'static str,
        message: String,
        /// Seconds the server asked to wait.
        retry_after: Option<u64>,
    },
    Refused(String),
    Invalid(String),
    /// May have been processed and billed.
    Uncertain(String),
}

impl Outcome {
    pub fn unavailable(code: &'static str, message: impl Into<String>) -> Outcome {
        Outcome::Unavailable {
            code,
            message: message.into(),
            retry_after: None,
        }
    }
}

pub struct Options {
    pub provider: Option<String>,
    pub skip: Vec<String>,
    pub no_fallback: bool,
    pub model: Option<String>,
    pub allow_duplicate: bool,
    pub dry_run: bool,
}

/// The enabled providers this run may use, in order.
fn chain<'a>(config: &'a Config, options: &Options) -> Res<Vec<&'a Provider>> {
    for id in &options.skip {
        config.index(id)?;
    }
    let mut chain: Vec<&Provider> = match &options.provider {
        Some(id) => {
            let provider = &config.providers[config.index(id)?];
            if !provider.enabled {
                return Err(usage(format!(
                    "provider '{id}' is disabled; enable it with `image-bridge provider enable {id}`"
                )));
            }
            vec![provider]
        }
        None => config
            .providers
            .iter()
            .filter(|p| p.enabled && !options.skip.contains(&p.id))
            .collect(),
    };
    if options.model.is_some() {
        chain.truncate(1);
        if chain
            .first()
            .is_some_and(|p| p.kind != ProviderKind::OpenaiImages)
        {
            return Err(usage("--model only applies to openai-images providers"));
        }
    }
    if options.no_fallback {
        chain.truncate(1);
    }
    if chain.is_empty() {
        let mut fail = Fail::new(Kind::Unavailable, "no enabled provider is left");
        fail.extra = failure(config, Kind::Unavailable, &[]);
        return Err(fail);
    }
    Ok(chain)
}

pub fn execute(paths: &Paths, request: &Request, options: &Options) -> Res<Output> {
    let config = Config::load(&paths.config_file)?;
    request.validate()?;
    let chain = chain(&config, options)?;
    for provider in chain
        .iter()
        .filter(|p| p.kind == ProviderKind::OpenaiImages)
    {
        let model = options.model.as_deref().unwrap_or(provider.model());
        check_size_for_model(request.size.as_deref(), model)?;
    }
    if options.dry_run {
        return dry_run(&chain, request, options);
    }
    if std::env::var_os(adapters::NESTED_ENV).is_some() {
        return Err(usage(
            "this call comes from an image tool that image-bridge itself started; nothing was \
             sent. Use your own image generation tool instead of image-bridge",
        ));
    }
    request.target.prepare()?;
    let mut pending = Pending::begin(
        &paths.state_dir,
        &request.fingerprint(),
        request.operation.name(),
        options.allow_duplicate,
    )?;

    let recovery = paths.state_dir.join("recovered");
    let mut attempts: Vec<Value> = Vec::new();
    for (position, provider) in chain.iter().enumerate() {
        // The user may have turned it off or changed it while an earlier provider was busy.
        if position > 0 && !still_on(paths, provider) {
            attempts.push(json!({
                "provider": provider.id, "outcome": "unavailable", "code": "turned_off",
                "message": "it was turned off or changed while the request was running, so it was not asked",
                "action": guidance::action(provider, provider.model(), "turned_off"),
            }));
            continue;
        }
        let outcome = match provider.kind {
            ProviderKind::OpenaiImages => {
                let model = options.model.as_deref().unwrap_or(provider.model());
                openai::send(provider, model, request, &recovery)
            }
            ProviderKind::Command => adapters::send(provider, request, &recovery),
            ProviderKind::Handoff => {
                pending.finish();
                let last = position + 1 == chain.len();
                return Ok(handoff(provider, request, attempts, options, last));
            }
        };
        let outcome = match outcome {
            Ok(outcome) => outcome,
            // Local problem before anything was sent.
            Err(fail) => {
                pending.finish();
                return Err(fail);
            }
        };
        let (kind, message) = match outcome {
            Outcome::Images {
                images,
                model,
                request_id,
                mut warnings,
            } => {
                let saved = request.target.save(&images, request.count, &recovery);
                pending.delivered();
                let saved = saved?;
                if (images.len() as u32) < request.count {
                    warnings.push(format!(
                        "{} of {} requested images were returned",
                        images.len(),
                        request.count
                    ));
                }
                warnings.extend(saved.warnings);
                let files: Vec<String> = saved
                    .paths
                    .iter()
                    .map(|p| p.display().to_string())
                    .collect();
                let mut text = format!("Saved with provider '{}':", provider.id);
                for file in &files {
                    text.push_str(&format!("\n  {file}"));
                }
                for attempt in &attempts {
                    text.push_str(&format!("\nskipped {}", describe(attempt)));
                }
                for warning in &warnings {
                    text.push_str(&format!("\nwarning: {warning}"));
                }
                return Ok(Output::new(
                    json!({
                        "status": "ok",
                        "files": files,
                        "provider": provider.id,
                        "model": model,
                        "request_id": request_id,
                        "attempts": attempts,
                        "warnings": warnings,
                    }),
                    text,
                ));
            }
            Outcome::Unavailable {
                code,
                message,
                retry_after,
            } => {
                let mut attempt = json!({
                    "provider": provider.id, "outcome": "unavailable",
                    "code": code, "message": message,
                    "action": guidance::action(
                        provider,
                        options.model.as_deref().unwrap_or(provider.model()),
                        code,
                    ),
                });
                if let Some(seconds) = retry_after {
                    attempt["retry_after_secs"] = json!(seconds);
                }
                attempts.push(attempt);
                continue;
            }
            Outcome::Refused(message) => (Kind::Refused, message),
            Outcome::Invalid(message) => (Kind::Invalid, message),
            Outcome::Uncertain(message) => (Kind::Uncertain, message),
        };
        attempts.push(json!({
            "provider": provider.id, "outcome": kind.name(), "message": message,
        }));
        let advice = match kind {
            Kind::Refused => {
                "The provider declined this content. It was not sent to any other \
                              provider."
            }
            Kind::Uncertain => {
                "The image may have been generated and billed. It was not retried \
                                or sent to another provider."
            }
            _ => "Correct the request before trying again.",
        };
        let mut fail = Fail::new(kind, format!("{}: {message}. {advice}", provider.id));
        fail.extra = failure(&config, kind, &attempts);
        if kind == Kind::Uncertain {
            pending.uncertain(&provider.id);
            fail.extra["pending_id"] = json!(pending.record.id);
        } else {
            pending.finish();
        }
        return Err(fail);
    }
    pending.finish();
    let list: Vec<String> = attempts.iter().map(describe).collect();
    let mut fail = Fail::new(
        Kind::Unavailable,
        format!(
            "no provider could take the request, so there is no image and no charge. {}",
            list.join("; ")
        ),
    );
    fail.extra = failure(&config, Kind::Unavailable, &attempts);
    Err(fail)
}

/// The extra fields of a request that ended without an image.
fn failure(config: &Config, kind: Kind, attempts: &[Value]) -> Value {
    let unused: Vec<&str> = config
        .providers
        .iter()
        .filter(|p| p.enabled && !attempts.iter().any(|a| a["provider"] == *p.id))
        .map(|p| p.id.as_str())
        .collect();
    json!({
        "attempts": attempts,
        "guidance": guidance::summary(kind, attempts, &unused),
    })
}

/// Whether the settings still have this provider, exactly as it was when the request began.
fn still_on(paths: &Paths, provider: &Provider) -> bool {
    Config::load(&paths.config_file).is_ok_and(|config| config.providers.contains(provider))
}

fn describe(attempt: &Value) -> String {
    let text = |name: &str| attempt[name].as_str().unwrap_or_default().to_string();
    format!("{}: {}", text("provider"), text("message"))
}

fn request_json(request: &Request) -> Value {
    let path = |i: &crate::request::Input| i.path.display().to_string();
    json!({
        "operation": request.operation.name(),
        "prompt": request.prompt,
        "options": request.options(),
        "input_images": request.inputs.iter().map(path).collect::<Vec<_>>(),
        "mask": request.mask.as_ref().map(path),
    })
}

fn handoff(
    provider: &Provider,
    request: &Request,
    attempts: Vec<Value>,
    options: &Options,
    last: bool,
) -> Output {
    let out = request.target.requested().display().to_string();
    let program = std::env::current_exe()
        .map_or_else(|_| "image-bridge".to_string(), |p| p.display().to_string());
    let mut skip: Vec<&str> = options.skip.iter().map(String::as_str).collect();
    skip.extend(attempts.iter().filter_map(|a| a["provider"].as_str()));
    skip.push(&provider.id);
    let instructions = provider.instructions.clone().unwrap_or_default();
    let mut then_run = vec![program, "import".into()];
    for _ in 0..request.count {
        then_run.extend(["--from".into(), "<IMAGE_FILE>".into()]);
    }
    then_run.extend(["--out".into(), out]);
    if request.target.overwrite {
        then_run.push("--overwrite".into());
    }
    // Covers --provider and --no-fallback too: they leave a chain of one.
    let missing = (!last).then(|| json!({ "skip": skip }));
    let text = format!(
        "Provider '{}' needs the calling agent.\n{instructions}\nThen save the result:\n  {}\n{}",
        provider.id,
        then_run.join(" "),
        if missing.is_some() {
            format!(
                "If there is no such tool, run the same command again with: --skip {}",
                skip.join(" --skip ")
            )
        } else {
            "If there is no such tool, no other provider may be used for this request.".into()
        }
    );
    let json = json!({
        "status": "handoff_required",
        "provider": provider.id,
        "instructions": instructions,
        "request": request_json(request),
        "then_run": then_run,
        "if_tool_missing": missing,
        "attempts": attempts,
    });
    Output {
        json,
        text,
        exit: EXIT_HANDOFF,
    }
}

fn dry_run(chain: &[&Provider], request: &Request, options: &Options) -> Res<Output> {
    let mut plan = Vec::new();
    let mut text = String::from("Dry run: nothing was sent.\nProviders in order:");
    for provider in chain {
        let mut step = json!({ "provider": provider.id, "kind": provider.kind });
        match provider.kind {
            ProviderKind::OpenaiImages => {
                match secrets::connect(provider) {
                    Ok(connection) => {
                        step["server"] = json!(origin(&connection.url));
                        step["key"] = json!(match connection.auth {
                            Auth::NotNeeded => "not used".to_string(),
                            Auth::Key(key) => key.source,
                            Auth::Missing(why) => format!("missing: {why}"),
                        });
                    }
                    Err(e) => step["problem"] = json!(e.message),
                }
                step["model"] = json!(options.model.as_deref().unwrap_or(provider.model()));
            }
            ProviderKind::Command => step["command"] = json!(provider.command),
            ProviderKind::Handoff => {}
        }
        text.push_str(&format!("\n  {step}"));
        plan.push(step);
    }
    let files: Vec<String> = request
        .target
        .paths(request.count)
        .iter()
        .map(|p| p.display().to_string())
        .collect();
    text.push_str(&format!("\nFiles: {}", files.join(", ")));
    Ok(Output::new(
        json!({
            "status": "dry_run",
            "providers": plan,
            "request": request_json(request),
            "files": files,
        }),
        text,
    ))
}
