//! Client for the OpenAI Images API and compatible servers.
//!
//! One request, no retries, no redirects. The main job here is deciding what a failure
//! means: only failures that prove nothing was processed allow a fallback.

use crate::config::{Provider, is_loopback};
use crate::images::{Format, Image, keep};
use crate::request::{Operation, Request, base_model, check_size_for_model};
use crate::run::Outcome;
use crate::secrets::{self, Auth, Connection};
use crate::util::{Res, clean, new_id};
use base64::Engine;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use serde_json::{Value, json};
use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use ureq::tls::{RootCerts, TlsConfig};
use url::Url;

const MAX_RESPONSE_BYTES: u64 = 512 * 1024 * 1024;

fn agent(base: &Url, timeout: Duration) -> ureq::Agent {
    let tls = TlsConfig::builder()
        .root_certs(RootCerts::PlatformVerifier)
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .build();
    let mut builder = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .timeout_connect(Some(Duration::from_secs(15).min(timeout)))
        .timeout_global(Some(timeout))
        .user_agent(concat!("image-bridge/", env!("CARGO_PKG_VERSION")))
        .tls_config(tls);
    if is_loopback(base) {
        // A system proxy must not see traffic meant for this device.
        builder = builder.proxy(None);
    }
    builder.build().new_agent()
}

fn endpoint(base: &Url, path: &str) -> String {
    format!("{}/{path}", base.as_str().trim_end_matches('/'))
}

/// Records whether any part of the body was handed to the network layer. While this is
/// false, the server cannot have received a complete request.
struct Tracked<'a> {
    body: &'a [u8],
    started: &'a AtomicBool,
}

impl Read for Tracked<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.started.store(true, Ordering::SeqCst);
        self.body.read(buf)
    }
}

pub fn send(provider: &Provider, model: &str, request: &Request, recovery: &Path) -> Res<Outcome> {
    check_size_for_model(request.size.as_deref(), model)?;
    let Connection { url: base, auth } = match secrets::connect(provider) {
        Ok(connection) => connection,
        // Another program's settings; a fallback can still do the work.
        Err(e) if provider.codex => {
            return Ok(Outcome::unavailable("no_codex_connection", e.message));
        }
        Err(e) => return Err(e),
    };
    let key = match auth {
        Auth::NotNeeded => None,
        Auth::Key(key) => Some(key.value),
        Auth::Missing(why) => return Ok(Outcome::unavailable("no_api_key", why)),
    };
    let (path, content_type, body) = match request.operation {
        Operation::Generate => {
            let mut body = request.options();
            body.insert("model".into(), json!(model));
            body.insert("prompt".into(), json!(request.prompt));
            let body = Value::Object(body).to_string().into_bytes();
            ("images/generations", "application/json".to_string(), body)
        }
        Operation::Edit => {
            let (content_type, body) = multipart(model, request);
            ("images/edits", content_type, body)
        }
    };

    let secret = key.as_deref().unwrap_or_default();
    let agent = agent(&base, Duration::from_secs(provider.timeout_secs()));
    let mut call = agent
        .post(endpoint(&base, path))
        .header("content-type", content_type)
        .header("content-length", body.len().to_string())
        .header("accept", "application/json");
    if !secret.is_empty() {
        call = call.header("authorization", format!("Bearer {secret}"));
    }
    let started = AtomicBool::new(false);
    let mut reader = Tracked {
        body: &body,
        started: &started,
    };
    let mut response = match call.send(ureq::SendBody::from_reader(&mut reader)) {
        Ok(response) => response,
        Err(e) => {
            let message = clean(&e.to_string(), &[secret]);
            return Ok(if started.load(Ordering::SeqCst) {
                Outcome::Uncertain(format!(
                    "the connection failed after the request was sent: {message}"
                ))
            } else {
                Outcome::unavailable("connection_failed", format!("nothing was sent: {message}"))
            });
        }
    };
    let status = response.status().as_u16();
    let request_id = response
        .headers()
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .map(|v| clean(v, &[secret]));
    let retry_after = response
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok()?.trim().parse::<u64>().ok());
    let mut body = Vec::new();
    // Unlike `read_to_vec`, this keeps what arrived before a failure.
    let complete = response
        .body_mut()
        .with_config()
        .limit(MAX_RESPONSE_BYTES)
        .reader()
        .read_to_end(&mut body);
    drop(response);
    let id = request_id.clone();
    let mut outcome = match complete {
        Ok(_) => interpret(status, &body, secret, model, request_id),
        // Even a status that normally rules out processing may hide a refusal here.
        Err(e) => Outcome::Uncertain(format!(
            "HTTP {status}, but the response could not be read completely: {}{}",
            clean(&e.to_string(), &[secret]),
            id_note(id.as_deref())
        )),
    };
    if let Outcome::Unavailable {
        retry_after: wait, ..
    } = &mut outcome
    {
        *wait = retry_after;
    }
    let expected = Expected {
        model,
        size: request.size.as_deref(),
    };
    if let Outcome::Images {
        images, warnings, ..
    } = &mut outcome
    {
        let made = images.first().and_then(Image::png_size);
        let differences = expected.differences(&body, made, secret);
        if !differences.is_empty() {
            // Before the check below, which keeps responses that have warnings.
            let complete = warnings.is_empty();
            warnings.extend(differences);
            if complete {
                return Ok(outcome);
            }
        }
    }
    // A paid result in an unexpected shape, such as a link, must not be lost.
    let unusual = match &outcome {
        Outcome::Uncertain(_) => true,
        Outcome::Images { warnings, .. } => !warnings.is_empty(),
        _ => false,
    };
    if !unusual || !(200..300).contains(&status) || body.is_empty() {
        return Ok(outcome);
    }
    let text = String::from_utf8_lossy(&body);
    let text = if secret.is_empty() {
        text
    } else {
        text.replace(secret, "[redacted]").into()
    };
    let Ok(path) = keep(recovery, "response.txt", text.as_bytes()) else {
        return Ok(outcome);
    };
    let note = format!("The server's response was kept at {}", path.display());
    Ok(match outcome {
        Outcome::Uncertain(message) => Outcome::Uncertain(format!("{message}. {note}")),
        Outcome::Images {
            images,
            model,
            request_id,
            mut warnings,
        } => {
            warnings.push(note);
            Outcome::Images {
                images,
                model,
                request_id,
                warnings,
            }
        }
        other => other,
    })
}

/// What was asked for. A proxy may accept any model name and size and still use its own.
struct Expected<'a> {
    model: &'a str,
    size: Option<&'a str>,
}

impl Expected<'_> {
    /// `made` is the size of the image itself, for servers that do not name it.
    fn differences(&self, body: &[u8], made: Option<String>, secret: &str) -> Vec<String> {
        let answer: Value = serde_json::from_slice(body).unwrap_or_default();
        let field = |name: &str| answer[name].as_str().map(|v| clean(v, &[secret]));
        let mut found = Vec::new();
        // A dated name such as `gpt-image-2-2026-04-21` is the same model.
        if let Some(model) = field("model").filter(|m| {
            base_model(m)
                .strip_prefix(base_model(self.model))
                .is_none_or(|rest| !(rest.is_empty() || rest.starts_with("-20")))
        }) {
            found.push(format!(
                "the server reports the model '{model}', not '{}' as requested",
                self.model
            ));
        }
        if let (Some(wanted), Some(size)) =
            (self.size.filter(|s| *s != "auto"), made.or(field("size")))
            && wanted != size
        {
            found.push(format!(
                "the server made {size}, not {wanted} as requested; it may ignore sizes"
            ));
        }
        found
    }
}

fn id_note(request_id: Option<&str>) -> String {
    request_id.map_or_else(String::new, |id| format!(" (request id {id})"))
}

fn interpret(
    status: u16,
    body: &[u8],
    secret: &str,
    model: &str,
    request_id: Option<String>,
) -> Outcome {
    let parsed: Option<Value> = serde_json::from_slice(body).ok();
    let error = parsed.as_ref().and_then(|v| v.get("error"));
    let field = |name: &str| {
        error
            .and_then(|e| e.get(name))
            .and_then(Value::as_str)
            .unwrap_or_default()
    };
    let raw_message = match error {
        Some(Value::String(text)) => text.clone(),
        Some(_) => field("message").to_string(),
        None if (200..300).contains(&status) => String::new(),
        None => String::from_utf8_lossy(&body[..body.len().min(2000)]).into_owned(),
    };
    let code = clean(field("code"), &[secret]);
    let detail = {
        let message = clean(&raw_message, &[secret]);
        let id = id_note(request_id.as_deref());
        let code = if code.is_empty() {
            String::new()
        } else {
            format!(" [{code}]")
        };
        format!("HTTP {status}{code}: {message}{id}")
    };

    let words = read_words(status, &code, field("type"), &raw_message);
    if words == Words::Refused {
        return Outcome::Refused(detail);
    }
    match status {
        // Only these would let another provider run. A server error stays uncertain below.
        400..=404 | 429 if words == Words::Unclear => {
            return Outcome::Invalid(format!(
                "{detail}. This may be a refusal of the content, so no other provider was asked"
            ));
        }
        200..300 if error.is_none_or(Value::is_null) => {}
        200..300 => return Outcome::Uncertain(detail),
        401 | 404 | 429 => {
            let label = match status {
                401 => "unauthorized",
                404 => "not_found",
                _ => "rate_or_quota_limited",
            };
            let hint = if status == 404 {
                format!(
                    ". Check the base URL and whether '{model}' is still offered; change it with \
                     `image-bridge provider set <id> --model <name>`"
                )
            } else {
                String::new()
            };
            return Outcome::unavailable(label, detail + &hint);
        }
        300..400 => {
            return Outcome::Invalid(format!(
                "{detail}. The server answered with a redirect, which is not followed; set the \
                 final base URL"
            ));
        }
        // OpenAI checks these before it starts, and reports some of them as a bad request.
        400 | 402 | 403 if is_spending_limit(&code) => {
            return Outcome::unavailable("rate_or_quota_limited", detail);
        }
        // Nobody offers the model, for example because its API key was removed at the proxy.
        400 | 403 if code == "model_not_found" => {
            return Outcome::unavailable("not_found", detail);
        }
        // CLIProxyAPI found no account to send the request with. If it had sent it before, it would
        // report that failure instead.
        503 if ["auth_unavailable: ", "auth_not_found: "]
            .iter()
            .any(|mark| raw_message.starts_with(mark)) =>
        {
            return Outcome::unavailable("no_account_available", detail);
        }
        // These are answers to the request itself. Any other status, such as 408, 499 or 5xx,
        // can arrive after the image was produced.
        400 | 402 | 403 | 405 | 406 | 410 | 411 | 413..=415 | 422 | 431 => {
            return Outcome::Invalid(detail);
        }
        _ => return Outcome::Uncertain(detail),
    }

    let items = parsed
        .as_ref()
        .and_then(|v| v.get("data"))
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let mut images = Vec::new();
    let mut problems = Vec::new();
    for item in items {
        match decode_item(item) {
            Ok(image) => images.push(image),
            Err(why) => problems.push(clean(&why, &[secret])),
        }
    }
    if images.is_empty() {
        let why = problems
            .first()
            .cloned()
            .unwrap_or_else(|| "the response contains no image data".into());
        return Outcome::Uncertain(format!(
            "HTTP {status}, but no usable image{}: {why}",
            id_note(request_id.as_deref())
        ));
    }
    let model = parsed
        .as_ref()
        .and_then(|v| v.get("model"))
        .and_then(Value::as_str)
        .map_or_else(|| model.to_string(), |m| clean(m, &[secret]));
    Outcome::Images {
        images,
        model: Some(model),
        request_id,
        warnings: problems,
    }
}

/// Not `insufficient_quota`: with a 403, CLIProxyAPI gives that code to other failures too.
fn is_spending_limit(code: &str) -> bool {
    matches!(
        code,
        "billing_hard_limit_reached" | "credit_balance_exhausted"
    ) || code.ends_with("_spend_limit_exceeded")
        || code.ends_with("_usage_limit_exceeded")
}

#[derive(Debug, PartialEq)]
enum Words {
    /// The content was declined.
    Refused,
    /// Perhaps declined, so no other provider may get the request.
    Unclear,
    Ordinary,
}

/// Servers word refusals freely, so this cannot know every one. A message counts only with a status
/// that says that nothing was made; after any other one, a refusal and a failure of the safety check
/// look alike, and the image may exist.
fn read_words(status: u16, code: &str, kind: &str, message: &str) -> Words {
    const FAILED: &[&str] = &[
        "timeout",
        "timed out",
        "timed_out",
        "unavailable",
        "overload",
        "limit",
        "quota",
        "too many",
        "expired",
        "fail",
    ];
    let has = |text: &str, marks: &[&str]| marks.iter().any(|m| text.contains(m));
    let declined = matches!(status, 400..=404 | 405 | 406 | 410..=422 | 429 | 431);

    if !declined {
        // Only the names that stand for a refusal and nothing else.
        const CLEAR: &[&str] = &[
            "moderation_blocked",
            "content_policy_violation",
            "content_filter",
        ];
        return if CLEAR.contains(&code) {
            Words::Refused
        } else {
            Words::Ordinary
        };
    }
    // A code such as `moderation_blocked` says it by itself.
    let mut unclear = false;
    for name in [code, kind].map(str::to_ascii_lowercase) {
        const MARKS: &[&str] = &[
            "moderation",
            "content_filter",
            "policy",
            "safety",
            "refus",
            "blocked",
        ];
        if !has(&name, MARKS) {
            continue;
        }
        if !has(&name, FAILED) {
            return Words::Refused;
        }
        unclear = true;
    }

    let message = message.to_ascii_lowercase();
    let decision = has(
        &message,
        &[
            "refus", "reject", "block", "violat", "declin", "flagged", "disallow",
        ],
    );
    // Any mention of these is enough to stop, whatever else the message says.
    let content = has(
        &message,
        &[
            "moderation",
            "safety",
            "content filter",
            "content_filter",
            "content polic",
            "content_polic",
            "guideline",
            "usage polic",
        ],
    );
    let about = content || message.contains("prompt");
    if about && (decision || has(&message, &["denied", "against"])) && !has(&message, FAILED) {
        return Words::Refused;
    }
    let ordinary = has(&message, FAILED)
        || has(code, FAILED)
        || has(
            &message,
            &[
                "connection",
                "api key",
                "api_key",
                "apikey",
                "token",
                "credential",
                "auth",
                "credit",
                "billing",
                "cooldown",
                "cooling",
            ],
        );
    if unclear || content || (decision && !ordinary) {
        return Words::Unclear;
    }
    Words::Ordinary
}

fn decode_item(item: &Value) -> Result<Image, String> {
    let text = item.get("b64_json").and_then(Value::as_str);
    let url = item.get("url").and_then(Value::as_str);
    let encoded = match (text, url) {
        (Some(text), _) if !text.is_empty() => text,
        (_, Some(url)) if url.starts_with("data:") => url
            .split_once(";base64,")
            .map(|(_, data)| data)
            .ok_or("the data URL is not base64")?,
        (_, Some(url)) => {
            return Err(format!(
                "the server returned a link, which is not downloaded automatically: {url}"
            ));
        }
        _ => return Err("an item has no image data".into()),
    };
    // Some servers wrap lines or leave out the padding.
    let lenient = GeneralPurpose::new(
        &base64::alphabet::STANDARD,
        GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
    );
    let compact: Vec<u8> = encoded
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    let bytes = lenient
        .decode(compact)
        .map_err(|e| format!("the image data is not valid base64: {e}"))?;
    Image::complete(bytes)
        .ok_or_else(|| "the data is not a complete PNG, JPEG or WebP image".into())
}

fn multipart(model: &str, request: &Request) -> (String, Vec<u8>) {
    let boundary = format!("image-bridge-{}{}", new_id(), new_id());
    let mut body = Vec::new();
    let mut text = |name: &str, value: &str| {
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
            )
            .as_bytes(),
        );
    };
    text("model", model);
    text("prompt", &request.prompt);
    for (name, value) in request.options() {
        match value {
            Value::String(value) => text(&name, &value),
            other => text(&name, &other.to_string()),
        }
    }
    // Local file names stay local; the server only sees neutral ones.
    let mut file = |field: &str, name: String, bytes: &[u8], format: Format| {
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{field}\"; \
                 filename=\"{name}.{}\"\r\nContent-Type: {}\r\n\r\n",
                format.extension(),
                format.mime()
            )
            .as_bytes(),
        );
        body.extend_from_slice(bytes);
        body.extend_from_slice(b"\r\n");
    };
    for (i, input) in request.inputs.iter().enumerate() {
        let name = format!("image-{}", i + 1);
        file("image[]", name, &input.image.bytes, input.image.format);
    }
    if let Some(mask) = &request.mask {
        file("mask", "mask".into(), &mask.image.bytes, Format::Png);
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={boundary}"), body)
}

/// `GET /models`: checks reachability and the key without generating anything.
pub fn probe(provider: &Provider) -> Res<Result<String, String>> {
    let Connection { url: base, auth } = secrets::connect(provider)?;
    let (key, answered) = match auth {
        Auth::Key(key) => (Some(key.value), "reachable, key accepted"),
        Auth::NotNeeded => (None, "reachable without a key"),
        Auth::Missing(_) => (None, "reachable, but no key was sent"),
    };
    let secret = key.as_deref().unwrap_or_default();
    let mut call = agent(&base, Duration::from_secs(20)).get(endpoint(&base, "models"));
    if !secret.is_empty() {
        call = call.header("authorization", format!("Bearer {secret}"));
    }
    let mut response = match call.call() {
        Ok(response) => response,
        Err(e) => return Ok(Err(clean(&e.to_string(), &[secret]))),
    };
    let status = response.status().as_u16();
    if status != 200 {
        let why = match status {
            401 | 403 if secret.is_empty() => "; it needs a key, and none was sent",
            401 | 403 => "; it did not accept the key",
            _ => "",
        };
        return Ok(Err(format!("GET /models returned HTTP {status}{why}")));
    }
    let listed = response
        .body_mut()
        .with_config()
        .limit(10 * 1024 * 1024)
        .read_to_vec()
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| {
            let data = v.get("data")?.as_array()?;
            let ids = data.iter().filter_map(|m| m.get("id")?.as_str());
            Some(ids.map(String::from).collect::<Vec<_>>())
        });
    let model = provider.model();
    let Some(listed) = listed else {
        return Ok(Ok(format!("{answered}; the model list could not be read")));
    };
    if listed.iter().any(|id| id == model) {
        return Ok(Ok(format!(
            "{answered}; model '{model}' is listed. If this is a proxy, the keys and \
             accounts behind it are only tried with a real image"
        )));
    }
    let mut others: Vec<&String> = listed
        .iter()
        .filter(|id| base_model(id).starts_with("gpt-image-"))
        .collect();
    if others.is_empty() && model.contains('/') {
        return Ok(Err(format!(
            "{answered}; this server does not list '{model}' or any other GPT image model. The API \
             key or account behind that name was probably removed or turned off there"
        )));
    }
    if others.is_empty() {
        return Ok(Ok(format!(
            "{answered}; model '{model}' is not in the list (some servers do not \
             list image models)"
        )));
    }
    // The same model under the name of an account comes first.
    others.sort_by_key(|id| base_model(id) != base_model(model));
    let others: Vec<String> = others
        .iter()
        .take(8)
        .map(|id| clean(id, &[secret]))
        .collect();
    Ok(Err(format!(
        "{answered}; this server does not list '{model}'{}. It lists {}. {} \
         `image-bridge provider set {} --model <name>`",
        if model.contains('/') {
            " any more; the API key or account behind that name was probably removed or turned off \
             there"
        } else {
            ""
        },
        others.join(", "),
        if base_model(&others[0]) == base_model(model) {
            "The first one is the same model under another name; choose it with"
        } else {
            "None is the same model, so ask the user before you choose one with"
        },
        provider.id
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(status: u16, body: &str) -> Outcome {
        interpret(status, body.as_bytes(), "sk-fake", "m", None)
    }

    #[test]
    fn classification() {
        let error = |code: &str| format!(r#"{{"error":{{"code":"{code}","message":"no"}}}}"#);
        for status in [401, 404, 429] {
            assert!(matches!(
                run(status, &error("x")),
                Outcome::Unavailable { .. }
            ));
        }
        for status in [302, 307, 400, 402, 403, 413, 422] {
            assert!(matches!(run(status, &error("x")), Outcome::Invalid(_)));
        }
        for status in [408, 409, 499, 500, 502, 503, 504, 524] {
            assert!(matches!(run(status, "<html>"), Outcome::Uncertain(_)));
        }
        // A key that was removed at the proxy, or a model that the account may not use.
        for status in [400, 403] {
            let gone = run(status, &error("model_not_found"));
            assert!(matches!(gone, Outcome::Unavailable { .. }));
        }
        let proxy = |status, message: &str| {
            let code = "internal_server_error";
            run(
                status,
                &json!({ "error": { "code": code, "message": message } }).to_string(),
            )
        };
        let nobody = "auth_unavailable: no auth available (providers=codex, model=m)";
        assert!(matches!(proxy(503, nobody), Outcome::Unavailable { .. }));
        // The same words elsewhere prove nothing.
        assert!(matches!(proxy(502, nobody), Outcome::Uncertain(_)));
        let words = |status, message: &str| {
            run(
                status,
                &json!({ "error": { "message": message } }).to_string(),
            )
        };
        let quoted = "upstream said auth_unavailable: x";
        assert!(matches!(proxy(503, quoted), Outcome::Uncertain(_)));
        // Some servers refuse in words only.
        for (status, message) in [
            (429, "Request refused by moderation"),
            (404, "Request blocked by safety filters"),
            (401, "This prompt was blocked"),
            (
                429,
                "Your request was rejected because it violates our content guidelines.",
            ),
            (
                400,
                "Rejected by our safety system. If you believe this is an error, contact us",
            ),
        ] {
            assert!(
                matches!(words(status, message), Outcome::Refused(_)),
                "{message}"
            );
        }
        for (status, message) in [
            (429, "dial tcp: connection refused"),
            (429, "blocked by rate limit"),
            (429, "Request refused: rate limit exceeded"),
            (401, "Request was refused: API key expired"),
            (401, "Incorrect API key provided"),
            (
                404,
                "The model does not exist or you do not have access to it",
            ),
            (
                429,
                "You exceeded your current quota, please check your plan and billing",
            ),
        ] {
            let outcome = words(status, message);
            assert!(matches!(outcome, Outcome::Unavailable { .. }), "{message}");
        }
        // Perhaps refused: nobody else gets it, and nothing more is claimed.
        for message in [
            "Request refused",
            "Blocked by moderation, limit reached",
            "The moderation service has too many requests",
            "This is not covered by our usage policies",
        ] {
            assert!(
                matches!(words(429, message), Outcome::Invalid(_)),
                "{message}"
            );
        }
        // A failing safety check is not a refusal: the image may exist.
        for (status, message) in [
            (500, "The moderation service timed out."),
            (504, "Timeout while waiting for output safety check."),
            (500, "Request rejected: moderation unavailable"),
            (502, "moderation"),
            (
                500,
                "Output blocked because the safety service failed to respond.",
            ),
            (502, "Request rejected by the safety system"),
            (408, "Request refused by moderation"),
        ] {
            assert!(
                matches!(words(status, message), Outcome::Uncertain(_)),
                "{message}"
            );
        }
        // The type that OpenAI gives to nearly every error says nothing.
        let typed = |status, message: &str| {
            let error = json!({ "type": "invalid_request_error", "message": message });
            run(status, &json!({ "error": error }).to_string())
        };
        for status in [401, 404, 429] {
            for name in ["policy", "policies"] {
                let refused = typed(status, &format!("Request denied due to content {name}."));
                assert!(matches!(refused, Outcome::Refused(_)));
            }
            assert!(matches!(
                typed(status, "Request refused"),
                Outcome::Invalid(_)
            ));
            let ordinary = typed(status, "Incorrect API key provided");
            assert!(matches!(ordinary, Outcome::Unavailable { .. }));
        }
        for code in [
            "moderation_timeout",
            "safety_check_timed_out",
            "safety_error",
        ] {
            let body =
                json!({ "error": { "code": code, "type": "server_error", "message": "no" } });
            assert!(
                matches!(run(500, &body.to_string()), Outcome::Uncertain(_)),
                "{code}"
            );
        }
        // A refusal wins over the status code, even one that would allow a fallback.
        for status in [200, 400, 403, 404, 429, 500] {
            assert!(matches!(
                run(status, &error("moderation_blocked")),
                Outcome::Refused(_)
            ));
        }
        assert!(matches!(run(429, &error("refused")), Outcome::Refused(_)));
        for body in [
            "",
            "{}",
            r#"{"data":[]}"#,
            r#"{"data":[{"b64_json":"AAAA"}]}"#,
        ] {
            assert!(matches!(run(200, body), Outcome::Uncertain(_)));
        }
    }

    #[test]
    fn a_server_that_uses_another_model_or_size_is_noticed() {
        let count = |model: &str, size: Option<&str>, body: Value| {
            let expected = Expected { model, size };
            expected
                .differences(body.to_string().as_bytes(), None, "")
                .len()
        };
        let other = json!({ "model": "gpt-image-2-codex", "size": "1536x1024" });
        assert_eq!(
            count("gpt-image-2.6-sunburst", Some("1024x1024"), other.clone()),
            2
        );
        assert_eq!(count("gpt-image-2", Some("auto"), other), 1);
        let same = json!({ "model": "gpt-image-2-2026-04-21", "size": "1024x1024" });
        assert_eq!(count("gpt-image-2", Some("1024x1024"), same), 0);
        assert_eq!(count("m", Some("1024x1024"), json!({})), 0);
        let png = Image::complete(include_bytes!("../assets/mock.png").to_vec()).unwrap();
        for (size, warnings) in [("256x256", 0), ("1024x1024", 1)] {
            let expected = Expected {
                model: "m",
                size: Some(size),
            };
            assert_eq!(
                expected.differences(b"{}", png.png_size(), "").len(),
                warnings
            );
        }
        // The part that selects an account at a proxy is not part of the model.
        let api = "openai-api/gpt-image-2.6-sunburst";
        let answer = |model: &str| json!({ "model": model });
        assert_eq!(count(api, None, answer("gpt-image-2.6-sunburst")), 0);
        assert_eq!(count(api, None, answer(api)), 0);
        assert_eq!(count(api, None, answer("gpt-image-2-codex")), 1);
    }

    #[test]
    fn links_are_reported_but_not_fetched() {
        let body = r#"{"data":[{"url":"https://files.example/a.png"}]}"#;
        let Outcome::Uncertain(message) = run(200, body) else {
            panic!()
        };
        assert!(message.contains("https://files.example/a.png"));
    }

    #[test]
    fn wrapped_and_unpadded_base64_is_accepted() {
        let png = include_bytes!("../assets/mock.png");
        let encoded = base64::engine::general_purpose::STANDARD_NO_PAD.encode(png);
        let (first, rest) = encoded.split_at(76);
        let body = format!(r#"{{"data":[{{"b64_json":"{first}\n{rest}"}}]}}"#);
        assert!(matches!(run(200, &body), Outcome::Images { .. }));
    }

    #[test]
    fn echoed_key_is_redacted() {
        let body = r#"{"error":{"message":"bad key sk-fake"}}"#;
        let Outcome::Unavailable { message, .. } = run(401, body) else {
            panic!()
        };
        assert!(!message.contains("sk-fake"));
    }
}
