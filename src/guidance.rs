//! What the user can do when no image was made. The calling agent sees only the output of
//! the program, so the output has to say what happened, what it may cost and what helps.

use crate::config::Provider;
use crate::util::Kind;
use serde_json::{Value, json};

/// The next step for a provider that could not take the request.
pub fn action(provider: &Provider, model: &str, code: &str) -> String {
    let id = &provider.id;
    let antigravity = crate::accounts::agy_of(provider).is_some();
    match code {
        "no_api_key" if provider.codex => {
            "Give Codex's server a key that image-bridge can read, as the message says, or set a \
             server for image-bridge itself"
                .into()
        }
        "no_api_key" => format!(
            "Enter the key with `image-bridge key set --provider {id}` in the user's own terminal, \
             or, if Codex has a server of its own, run `image-bridge provider set {id} --codex`"
        ),
        "no_codex_connection" => format!(
            "Check that Codex is set up for a server on this device, or set one with \
             `image-bridge provider set {id} --base-url <URL>`"
        ),
        "connection_failed" => {
            "Start the server or proxy if it runs on this device; otherwise check the network and \
             the address"
                .into()
        }
        "unauthorized" if provider.codex => {
            "The server that Codex uses refused, or the API key or account behind it is not valid any \
             more. It is replaced in the settings of that server, not in image-bridge"
                .into()
        }
        "unauthorized" if provider.no_auth => format!(
            "The server wants a key, and none was sent because this provider is set to need none. \
             Run `image-bridge provider set {id} --auth`, then the user enters the key with \
             `image-bridge key set --provider {id}` in their own terminal"
        ),
        "unauthorized" => format!(
            "The key is not valid for this server. Enter another one with `image-bridge key set \
             --provider {id}` in the user's own terminal"
        ),
        "turned_off" => {
            "Nothing to repair. `image-bridge provider list` shows what the next request will use"
                .into()
        }
        "not_found" if model != provider.model() => format!(
            "'{model}' was chosen for this request only, and the server did not accept it. Check the \
             name, or leave out --model to use '{}'",
            provider.model()
        ),
        "not_found" if model.contains('/') => format!(
            "Run `image-bridge doctor --connect`, which is free. If it does not list '{}' any more, \
             the API key or account behind that name was probably removed or turned off at the \
             proxy; it is added or turned on there. If it is listed, check the address and whether \
             the server offers image generation. Another model needs the user's consent",
            model
        ),
        "not_found" => format!(
            "Check that the server offers image generation and this model. `image-bridge doctor \
             --connect` lists its models for free; `image-bridge provider set {id} --model <model>` \
             changes the model"
        ),
        "rate_or_quota_limited" => {
            "Wait until the limit of the server or of its keys and accounts resets, or add credit, \
             a key or an account there. Behind a proxy, the message may be about only one of \
             several keys or accounts; the proxy's own records show each of them"
                .into()
        }
        "no_account_available" => {
            "Look at the accounts on the server: they are signed out, turned off or at a limit. \
             Sign in again there, add one, or wait"
                .into()
        }
        "adapter_not_found" if antigravity => "Install the Antigravity CLI (`agy`)".into(),
        "adapter_unavailable" if antigravity => {
            "Do what fits the message: sign in again at the place it names, wait for the reset, or, \
             if Google has no capacity, try again in a few minutes. `image-bridge setup` shows other \
             accounts that could be used. If the user does not want this fallback any more, \
             `image-bridge setup --antigravity none` turns it off"
                .into()
        }
        _ => format!("Fix what the message of the local program for '{id}' names"),
    }
}

/// The part of a failure that is the same for every provider. `unused` are enabled
/// providers that did not get the request.
pub fn summary(kind: Kind, attempts: &[Value], unused: &[&str]) -> Value {
    let (billed, retry) = match kind {
        Kind::Unavailable => ("no", "after_user_action"),
        Kind::Invalid => ("no", "after_correction"),
        Kind::Refused => ("unknown", "no"),
        _ => ("maybe", "only_if_user_accepts_second_charge"),
    };
    let mut actions: Vec<String> = attempts
        .iter()
        .filter_map(|a| {
            Some(format!(
                "{}: {}",
                a["provider"].as_str()?,
                a["action"].as_str()?
            ))
        })
        .collect();
    match kind {
        Kind::Unavailable if attempts.is_empty() => actions.push(
            "No provider was allowed to run. See `image-bridge provider list`; `image-bridge \
             provider enable <id>` turns one on"
                .into(),
        ),
        Kind::Invalid => actions.push(
            "Correct the parameter that the message names. If it names none, the server does not \
             allow this request: check access, billing and the address there"
                .into(),
        ),
        Kind::Refused => actions.push("Describe a different image".into()),
        Kind::Uncertain => actions.push(
            "Look for the image or the charge on the server's usage page or in the tool that made \
             it, then decide whether to pay for a second try"
                .into(),
        ),
        _ => {}
    }
    json!({
        "billed": billed,
        "retry": retry,
        "user_actions": actions,
        "unused_providers": unused,
    })
}

/// The same for people who read the text output.
pub fn text(summary: &Value) -> String {
    let actions = summary["user_actions"].as_array();
    actions
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|action| format!("\n  - {action}"))
        .collect()
}
