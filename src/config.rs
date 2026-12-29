//! The provider list. File order is the order in which providers are tried.

use crate::accounts::Account;
use crate::util::{Res, file_error, usage};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::Path;
use url::{Host, Url};

pub const OPENAI_BASE_URL: &str = "https://api.openai.com/v1";
pub const DEFAULT_MODEL: &str = "gpt-image-2.6-sunburst";
pub const DEFAULT_TIMEOUT_SECS: u64 = 300;
const SCHEMA: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum ProviderKind {
    /// HTTP API compatible with OpenAI's /images/generations and /images/edits
    OpenaiImages,
    /// Local program that speaks the image-bridge adapter protocol
    Command,
    /// The calling agent uses an image tool from its own environment
    Handoff,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Provider {
    pub id: String,
    pub kind: ProviderKind,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u64>,
    // openai-images
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key_env: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_auth: bool,
    /// Use the server and key that Codex is set up for.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub codex: bool,
    // command
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub command: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pass_env: Vec<String>,
    // handoff
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub schema: u32,
    #[serde(default, rename = "provider")]
    pub providers: Vec<Provider>,
    /// Antigravity accounts for `antigravity-cli`. Without any, `agy`'s own sign-in is used.
    #[serde(default, rename = "account", skip_serializing_if = "Vec::is_empty")]
    pub accounts: Vec<Account>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Preset {
    /// OpenAI Images API or a compatible server
    Openai,
    /// Handoff to the image tool inside an Antigravity session
    Antigravity,
    /// Experimental: drive the signed-in `agy` CLI as a local program
    AntigravityCli,
    /// Handoff to an image tool the user connected to Claude
    Claude,
    /// Offline placeholder image, for testing the fallback chain
    Mock,
}

impl Provider {
    pub fn blank(id: &str, kind: ProviderKind) -> Provider {
        Provider {
            id: id.to_string(),
            kind,
            enabled: false,
            timeout_secs: None,
            base_url: None,
            model: None,
            api_key_env: None,
            no_auth: false,
            codex: false,
            command: Vec::new(),
            pass_env: Vec::new(),
            instructions: None,
        }
    }

    pub fn preset(id: &str, preset: Preset) -> Provider {
        let strings = |items: &[&str]| items.iter().map(|s| s.to_string()).collect();
        match preset {
            Preset::Openai => Provider {
                base_url: Some(OPENAI_BASE_URL.into()),
                model: Some(DEFAULT_MODEL.into()),
                ..Provider::blank(id, ProviderKind::OpenaiImages)
            },
            Preset::Antigravity => Provider {
                instructions: Some(
                    "If you are running inside Antigravity and an image generation tool is \
                     available in this session, call it once with the request below."
                        .into(),
                ),
                ..Provider::blank(id, ProviderKind::Handoff)
            },
            Preset::Claude => Provider {
                instructions: Some(
                    "Claude Code has no built-in image generation tool. If the user has connected \
                     an image generation tool to this session (for example over MCP), call it once \
                     with the request below. Otherwise treat this provider as unavailable."
                        .into(),
                ),
                ..Provider::blank(id, ProviderKind::Handoff)
            },
            Preset::AntigravityCli => Provider {
                command: strings(&["@self", "adapter", "antigravity-cli"]),
                timeout_secs: Some(540),
                ..Provider::blank(id, ProviderKind::Command)
            },
            Preset::Mock => Provider {
                command: strings(&["@self", "adapter", "mock"]),
                ..Provider::blank(id, ProviderKind::Command)
            },
        }
    }

    pub fn timeout_secs(&self) -> u64 {
        self.timeout_secs.unwrap_or(DEFAULT_TIMEOUT_SECS)
    }

    /// The server from this configuration. See `secrets::connect` for the one to call.
    pub fn url(&self) -> Res<Url> {
        if self.codex {
            return Err(usage(format!(
                "provider '{}' uses the connection of Codex and has no server or key of its own",
                self.id
            )));
        }
        parse_base_url(self.base_url.as_deref().unwrap_or(OPENAI_BASE_URL))
    }

    pub fn model(&self) -> &str {
        self.model.as_deref().unwrap_or(DEFAULT_MODEL)
    }

    pub fn validate(&self) -> Res<()> {
        let bad = |why: &str| Err(usage(format!("provider '{}': {why}", self.id)));
        if !valid_id(&self.id) {
            return Err(usage(format!(
                "provider id '{}' must be 1-40 characters of a-z, 0-9 and '-'",
                self.id.escape_debug()
            )));
        }
        if self.timeout_secs.is_some_and(|t| !(5..=3600).contains(&t)) {
            return bad("timeout_secs must be between 5 and 3600");
        }
        let http = self.kind == ProviderKind::OpenaiImages;
        if !http
            && (self.base_url.is_some()
                || self.model.is_some()
                || self.api_key_env.is_some()
                || self.no_auth
                || self.codex)
        {
            return bad(
                "base_url, model, api_key_env, no_auth and codex only apply to openai-images",
            );
        }
        if self.kind != ProviderKind::Command
            && !(self.command.is_empty() && self.pass_env.is_empty())
        {
            return bad("command and pass_env only apply to command providers");
        }
        if self.kind != ProviderKind::Handoff && self.instructions.is_some() {
            return bad("instructions only apply to handoff providers");
        }
        match self.kind {
            ProviderKind::OpenaiImages => {
                if !self.codex {
                    self.url()?;
                } else if self.base_url.is_some() || self.api_key_env.is_some() || self.no_auth {
                    return bad("codex excludes base_url, api_key_env and no_auth");
                }
                if self.model().trim().is_empty() {
                    return bad("model must not be empty");
                }
                if self.api_key_env.as_deref().is_some_and(|v| !valid_env(v)) {
                    return bad(
                        "api_key_env must be the name of an environment variable, not a key",
                    );
                }
                if self.no_auth && self.api_key_env.is_some() {
                    return bad("no_auth and api_key_env exclude each other");
                }
            }
            ProviderKind::Command => {
                let Some(program) = self.command.first() else {
                    return bad("command must not be empty");
                };
                let path = Path::new(program);
                if program.is_empty() || (path.components().count() > 1 && !path.is_absolute()) {
                    return bad("the program must be an absolute path, a name on PATH, or @self");
                }
                if self.pass_env.iter().any(|v| !valid_env(v)) {
                    return bad("pass_env must list environment variable names");
                }
            }
            ProviderKind::Handoff => {
                if self
                    .instructions
                    .as_deref()
                    .is_none_or(|i| i.trim().is_empty())
                {
                    return bad("handoff providers need instructions");
                }
            }
        }
        Ok(())
    }
}

fn valid_id(id: &str) -> bool {
    (1..=40).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn valid_env(name: &str) -> bool {
    !name.is_empty()
        && !name.as_bytes()[0].is_ascii_digit()
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

pub fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(name)) => name.eq_ignore_ascii_case("localhost"),
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

/// `scheme://host:port`. Stored keys are bound to this, so changing the server never
/// sends an old key to a new place.
pub fn origin(url: &Url) -> String {
    url.origin().ascii_serialization()
}

pub fn parse_base_url(text: &str) -> Res<Url> {
    let mut url =
        Url::parse(text.trim()).map_err(|e| usage(format!("base URL is not valid: {e}")))?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err(usage("base URL must not contain credentials"));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(usage("base URL must not contain a query or fragment"));
    }
    match url.scheme() {
        "https" => {}
        "http" if is_loopback(&url) => {}
        "http" => {
            return Err(usage(
                "plain http is only allowed for loopback addresses; use https for other hosts",
            ));
        }
        _ => return Err(usage("base URL must start with https:// or http://")),
    }
    let path = url.path().trim_end_matches('/').to_string();
    url.set_path(&path);
    Ok(url)
}

impl Default for Config {
    fn default() -> Self {
        let mut gpt = Provider::preset("gpt", Preset::Openai);
        gpt.enabled = true;
        Config {
            schema: SCHEMA,
            providers: vec![gpt],
            accounts: Vec::new(),
        }
    }
}

impl Config {
    /// Reads the file, or returns the GPT-only default when there is none.
    pub fn load(path: &Path) -> Res<Config> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Config::default()),
            Err(e) => return Err(file_error(format!("cannot read {}: {e}", path.display()))),
        };
        let config: Config = toml::from_str(text.trim_start_matches('\u{feff}'))
            .map_err(|e| usage(format!("{} is not valid: {e}", path.display())))?;
        config.validate()?;
        Ok(config)
    }

    pub fn validate(&self) -> Res<()> {
        if self.schema != SCHEMA {
            return Err(usage(format!(
                "configuration schema {} is not supported by this version (expected {SCHEMA})",
                self.schema
            )));
        }
        for (i, provider) in self.providers.iter().enumerate() {
            provider.validate()?;
            if self.providers[..i].iter().any(|p| p.id == provider.id) {
                return Err(usage(format!(
                    "provider id '{}' is used twice",
                    provider.id
                )));
            }
        }
        for (i, account) in self.accounts.iter().enumerate() {
            if !valid_id(&account.id) {
                return Err(usage(format!(
                    "account name '{}' must be 1-40 characters of a-z, 0-9 and '-'",
                    account.id.escape_debug()
                )));
            }
            if account.folder.as_ref().is_some_and(|f| !f.is_absolute()) {
                return Err(usage(format!(
                    "the folder of account '{}' must be an absolute path",
                    account.id
                )));
            }
            if account.data_dir.as_deref().is_some_and(|name| {
                account.folder.is_none()
                    || name.is_empty()
                    || !name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            }) {
                return Err(usage(format!(
                    "account '{}': data_dir must be a plain folder name and needs a folder",
                    account.id
                )));
            }
            if self.accounts[..i]
                .iter()
                .any(|a| a.id == account.id || a.folder == account.folder)
            {
                return Err(usage(format!(
                    "account '{}' is listed twice, by name or by folder",
                    account.id
                )));
            }
        }
        Ok(())
    }

    pub fn save(&self, path: &Path) -> Res<()> {
        self.validate()?;
        let body = toml::to_string_pretty(self)
            .map_err(|e| usage(format!("cannot serialize configuration: {e}")))?;
        let text = format!(
            "# image-bridge configuration. Providers are tried from top to bottom.\n\
             # `image-bridge provider ...` rewrites this file and drops custom comments.\n\
             # Never put API keys here; use `image-bridge key set`.\n\n{body}"
        );
        write_atomic(path, text.as_bytes())
    }

    pub fn index(&self, id: &str) -> Res<usize> {
        self.providers
            .iter()
            .position(|p| p.id == id)
            .ok_or_else(|| usage(format!("there is no provider '{}'", id.escape_debug())))
    }
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> Res<()> {
    let fail = |e: std::io::Error| file_error(format!("cannot write {}: {e}", path.display()));
    let dir = path
        .parent()
        .ok_or_else(|| usage(format!("{} has no parent directory", path.display())))?;
    std::fs::create_dir_all(dir).map_err(fail)?;
    let mut file = tempfile::NamedTempFile::new_in(dir).map_err(fail)?;
    file.write_all(bytes).map_err(fail)?;
    file.persist(path).map_err(|e| fail(e.error))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_enables_only_gpt() {
        let config = Config::default();
        config.validate().unwrap();
        assert_eq!(config.providers.len(), 1);
        assert_eq!(config.providers[0].model(), "gpt-image-2.6-sunburst");
        assert!(config.providers[0].enabled);
    }

    #[test]
    fn base_url_rules() {
        for ok in [
            "https://api.openai.com/v1",
            "https://proxy.example/v1/",
            "http://127.0.0.1:8080/v1",
            "http://localhost:1/v1",
            "http://[::1]:9/v1",
        ] {
            assert!(parse_base_url(ok).is_ok(), "{ok}");
        }
        for bad in [
            "http://proxy.example/v1",
            "http://192.168.0.2/v1",
            "http://localhost.example/v1",
            "http://127.0.0.1.example/v1",
            "https://user:pw@proxy.example/v1",
            "https://proxy.example/v1?key=x",
            "ftp://proxy.example",
            "file:///tmp/x",
            "proxy.example/v1",
        ] {
            assert!(parse_base_url(bad).is_err(), "{bad}");
        }
        let url = parse_base_url("https://proxy.example/v1/").unwrap();
        assert_eq!(url.as_str(), "https://proxy.example/v1");
        assert_eq!(origin(&url), "https://proxy.example");
    }

    #[test]
    fn every_preset_round_trips_disabled() {
        let presets = [
            Preset::Openai,
            Preset::Antigravity,
            Preset::AntigravityCli,
            Preset::Claude,
            Preset::Mock,
        ];
        let mut config = Config::default();
        for (i, preset) in presets.into_iter().enumerate() {
            let provider = Provider::preset(&format!("p{i}"), preset);
            assert!(!provider.enabled);
            config.providers.push(provider);
        }
        config.validate().unwrap();
        let text = toml::to_string_pretty(&config).unwrap();
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.providers.len(), config.providers.len());
    }

    #[test]
    fn unknown_fields_and_relative_programs_are_rejected() {
        let typo =
            "schema = 1\n[[provider]]\nid='a'\nkind='openai-images'\nenabled=true\napi_key='x'\n";
        assert!(toml::from_str::<Config>(typo).is_err());
        let mut provider = Provider::blank("a", ProviderKind::Command);
        provider.command = vec!["./run-me".into()];
        assert!(provider.validate().is_err());
        provider.command = vec!["run-me".into()];
        provider.validate().unwrap();
    }
}
