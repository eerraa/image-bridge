//! API keys: an environment variable, the operating system's credential store or, if the user
//! chose it, the connection of Codex. Keys are never read from image-bridge's configuration
//! file or from command-line arguments.

use crate::config::{OPENAI_BASE_URL, Provider, origin, parse_base_url};
use crate::util::{Res, usage};
use url::Url;

const SERVICE: &str = "image-bridge";
/// Set to `none` to never touch the operating system's credential store.
pub const STORE_VAR: &str = "IMAGE_BRIDGE_SECRET_STORE";

pub struct Key {
    pub value: String,
    pub source: String,
}

pub enum Auth {
    NotNeeded,
    Key(Key),
    /// There is no usable key; says why and what to do.
    Missing(String),
}

/// Where to send a request and how to sign it.
pub struct Connection {
    pub url: Url,
    pub auth: Auth,
}

pub fn connect(provider: &Provider) -> Res<Connection> {
    if provider.codex {
        return crate::codex::connection();
    }
    let url = provider.url()?;
    let auth = if provider.no_auth {
        Auth::NotNeeded
    } else {
        let id = &provider.id;
        match (lookup(provider), &provider.api_key_env) {
            (Ok(Some(key)), _) => Auth::Key(key),
            (_, Some(name)) => Auth::Missing(format!(
                "no API key for {}: the environment variable {name} is not set or not usable in this \
                 process. Set it where programs started by the agent get it too",
                origin(&url)
            )),
            (Ok(None), None) => Auth::Missing(format!(
                "no API key for {}; run `image-bridge key set --provider {id}`",
                origin(&url)
            )),
            (Err(e), None) => Auth::Missing(format!(
                "no API key for {}: {}. {}",
                origin(&url),
                e.message,
                variable_help(id)
            )),
        }
    };
    Ok(Connection { url, auth })
}

/// For devices without a credential store, such as Linux without a desktop.
pub fn variable_help(id: &str) -> String {
    format!(
        "If this device has no credential store, `image-bridge key set` cannot work: the user puts the \
         key into an environment variable, and `image-bridge provider set {id} --api-key-env IMAGE_BRIDGE_API_KEY` \
         names it"
    )
}

/// Whether `key set` can work here. Reads nothing that belongs to a real server.
pub fn store_works() -> bool {
    store_enabled()
        && entry("https://image-bridge-selftest.invalid")
            .is_ok_and(|entry| matches!(entry.get_password(), Ok(_) | Err(keyring::Error::NoEntry)))
}

fn store_enabled() -> bool {
    std::env::var(STORE_VAR).map_or(true, |v| !v.eq_ignore_ascii_case("none"))
}

/// The variable that may supply this provider's key. `OPENAI_API_KEY` is only used for
/// OpenAI's own host; any other server needs an explicit `api_key_env`.
pub fn env_name(provider: &Provider) -> Res<Option<String>> {
    if let Some(name) = &provider.api_key_env {
        return Ok(Some(name.clone()));
    }
    let openai = origin(&parse_base_url(OPENAI_BASE_URL)?);
    Ok((origin(&provider.url()?) == openai).then(|| "OPENAI_API_KEY".to_string()))
}

fn entry(account: &str) -> Res<keyring::Entry> {
    if !store_enabled() {
        return Err(usage(format!(
            "the credential store is turned off by {STORE_VAR}"
        )));
    }
    keyring::Entry::new(SERVICE, account).map_err(|e| usage(format!("credential store: {e}")))
}

pub fn check(value: &str) -> Res<String> {
    let value = value.trim();
    if value.is_empty() {
        return Err(usage("the key is empty"));
    }
    if value.len() > 2000 || !value.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(usage(
            "the key contains spaces, line breaks or unsupported characters",
        ));
    }
    Ok(value.to_string())
}

pub fn lookup(provider: &Provider) -> Res<Option<Key>> {
    if let Some(name) = env_name(provider)?
        && let Ok(value) = std::env::var(&name)
        && !value.trim().is_empty()
    {
        return Ok(Some(Key {
            value: check(&value)
                .map_err(|e| usage(format!("environment variable {name}: {}", e.message)))?,
            source: format!("environment variable {name}"),
        }));
    }
    if !store_enabled() {
        return Ok(None);
    }
    match entry(&origin(&provider.url()?))?.get_password() {
        Ok(value) => Ok(Some(Key {
            value: check(&value)?,
            source: "operating system credential store".into(),
        })),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(usage(format!("cannot read the credential store: {e}"))),
    }
}

pub fn store(provider: &Provider, value: &str) -> Res<()> {
    let value = check(value)?;
    entry(&origin(&provider.url()?))?
        .set_password(&value)
        .map_err(|e| usage(format!("cannot save to the credential store: {e}")))
}

/// Returns whether a stored key existed.
pub fn delete(provider: &Provider) -> Res<bool> {
    match entry(&origin(&provider.url()?))?.delete_credential() {
        Ok(()) => Ok(true),
        Err(keyring::Error::NoEntry) => Ok(false),
        Err(e) => Err(usage(format!("cannot change the credential store: {e}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Preset;

    #[test]
    fn openai_variable_is_not_offered_to_other_hosts() {
        let mut p = Provider::preset("gpt", Preset::Openai);
        assert_eq!(env_name(&p).unwrap().as_deref(), Some("OPENAI_API_KEY"));
        p.base_url = Some("https://proxy.example/v1".into());
        assert_eq!(env_name(&p).unwrap(), None);
        p.api_key_env = Some("PROXY_KEY".into());
        assert_eq!(env_name(&p).unwrap().as_deref(), Some("PROXY_KEY"));
    }

    #[test]
    fn keys_must_be_header_safe() {
        assert_eq!(check(" fake-key\n").unwrap(), "fake-key");
        assert!(check("a b").is_err());
        assert!(check("a\r\nX: y").is_err());
        assert!(check("").is_err());
    }

    /// Touches the real credential store with a fake value under a reserved test origin.
    #[test]
    #[ignore = "writes a fake entry to the operating system credential store"]
    fn credential_store_round_trip() {
        let mut p = Provider::preset("gpt", Preset::Openai);
        p.base_url = Some("https://image-bridge-selftest.invalid/v1".into());
        store(&p, "fake-selftest-value").unwrap();
        let found = lookup(&p).unwrap().unwrap();
        assert_eq!(found.value, "fake-selftest-value");
        assert!(delete(&p).unwrap());
        assert!(lookup(&p).unwrap().is_none());
    }
}
