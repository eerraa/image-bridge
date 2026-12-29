//! Uses the server that Codex is set up for, so that a proxy needs no second setup.
//! Read on every run and never stored. Address and key come from one reading of the file,
//! so a key cannot reach a server it was not meant for.

use crate::config::parse_base_url;
use crate::paths::{non_empty_var, user_home};
use crate::secrets::{Auth, Connection, Key, check};
use crate::util::{Res, clean, file_error, usage};
use std::path::{Path, PathBuf};

pub fn home() -> Res<PathBuf> {
    match non_empty_var("CODEX_HOME").filter(|p| p.is_absolute()) {
        Some(home) => Ok(home),
        None => Ok(user_home()?.join(".codex")),
    }
}

pub fn connection() -> Res<Connection> {
    let path = home()?.join("config.toml");
    let text = std::fs::read_to_string(&path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => file_error(format!(
            "Codex is not set up on this device; there is no {}",
            path.display()
        )),
        _ => file_error(format!("cannot read Codex's {}: {e}", path.display())),
    })?;
    parse(&text, |name| std::env::var(name).ok())
}

fn parse(text: &str, env: impl Fn(&str) -> Option<String>) -> Res<Connection> {
    // A parser message would quote the line, which may hold the key.
    let config: toml::Table = text
        .trim_start_matches('\u{feff}')
        .parse()
        .map_err(|_| usage("Codex's config.toml is not valid TOML"))?;
    let provider = config
        .get("model_provider")
        .and_then(toml::Value::as_str)
        .unwrap_or("openai");
    let shown = clean(provider, &[]);
    let entry = config
        .get("model_providers")
        .and_then(|all| all.get(provider))
        .ok_or_else(|| {
            usage(format!(
                "Codex uses '{shown}', which is not a custom server in its config.toml. Codex's own \
                 OpenAI sign-in cannot be used for the Images API; set a server with \
                 `image-bridge provider set <id> --base-url <URL>`"
            ))
        })?;
    let field = |name: &str| entry.get(name).and_then(toml::Value::as_str);
    let url = field("base_url")
        .ok_or_else(|| usage(format!("Codex's provider '{shown}' has no base_url")))?;
    let url = parse_base_url(url)?;
    let source = format!("the connection of Codex ('{shown}')");
    let key = |value: &str| {
        Ok(Auth::Key(Key {
            value: check(value).map_err(|e| usage(format!("{source}: {}", e.message)))?,
            source: source.clone(),
        }))
    };
    let auth = if let Some(token) = field("experimental_bearer_token") {
        key(token)?
    } else if let Some(name) = field("env_key") {
        match env(name) {
            Some(value) if !value.trim().is_empty() => key(&value)?,
            _ => Auth::Missing(format!(
                "Codex's provider '{shown}' takes its key from the environment variable {}, which is \
                 not set here",
                clean(name, &[])
            )),
        }
    } else {
        Auth::Missing(format!(
            "Codex's provider '{shown}' has no key that image-bridge can use; set the server with \
             `image-bridge provider set <id> --base-url <URL>`"
        ))
    };
    Ok(Connection { url, auth })
}

// ---- the built-in image skill

// Codex shows its model only the names of skills, and `imagegen` then wins over any other name.
const NOTE: &str = "# Added by image-bridge, so that Codex uses that skill for images instead of \
                    imagegen.\n# `image-bridge uninstall` removes these lines.\n";

#[derive(Debug, PartialEq)]
pub enum Imagegen {
    /// Codex is not set up on this device.
    NoCodex,
    AlreadyOff,
    /// The user's own settings turn it on.
    ChosenByUser,
    /// Turned off in this file.
    TurnedOff(PathBuf),
}

/// Adds one entry to the end of Codex's config.toml. Everything else stays as it is.
pub fn turn_off_imagegen(dry_run: bool) -> Res<Imagegen> {
    let home = home()?;
    if !home.is_dir() {
        return Ok(Imagegen::NoCodex);
    }
    let skill = home.join("skills/.system/imagegen/SKILL.md");
    // Codex compares resolved paths.
    let skill = skill.canonicalize().unwrap_or(skill);
    let skill = plain(&skill.display().to_string());
    let path = home.join("config.toml");
    let text = read_settings(&path)?;
    match rule(&text, &skill)? {
        Some(false) => return Ok(Imagegen::AlreadyOff),
        Some(true) => return Ok(Imagegen::ChosenByUser),
        None => {}
    }
    let new = with_entry(&text, &skill)?;
    if !dry_run {
        write_settings(&path, &new)?;
    }
    Ok(Imagegen::TurnedOff(path))
}

/// Takes the entry out again. Returns false if it is no longer there as it was written.
pub fn restore_imagegen(path: &Path, dry_run: bool) -> Res<bool> {
    let text = read_settings(path)?;
    let Some(new) = without_entry(&text) else {
        return Ok(false);
    };
    if !dry_run {
        write_settings(path, &new)?;
    }
    Ok(true)
}

fn read_settings(path: &Path) -> Res<String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(file_error(format!(
            "cannot read Codex's {}: {e}",
            path.display()
        ))),
    }
}

fn write_settings(path: &Path, text: &str) -> Res<()> {
    // The file may be a link into a folder of dotfiles, and may have its own permissions.
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let permissions = std::fs::metadata(&path).map(|m| m.permissions());
    crate::config::write_atomic(&path, text.as_bytes())?;
    if let Ok(permissions) = permissions {
        let _ = std::fs::set_permissions(&path, permissions);
    }
    Ok(())
}

/// With `/` and without the `\\?\` that Windows puts in front of resolved paths.
fn plain(path: &str) -> String {
    if cfg!(windows) {
        path.trim_start_matches(r"\\?\").replace('\\', "/")
    } else {
        path.into()
    }
}

fn settings(text: &str) -> Res<toml::Table> {
    text.trim_start_matches('\u{feff}')
        .parse()
        .map_err(|_| usage("Codex's config.toml is not valid TOML"))
}

/// Whether the settings turn the skill on or off. The last matching entry counts.
fn rule(text: &str, skill: &str) -> Res<Option<bool>> {
    let settings = settings(text)?;
    let entries = settings
        .get("skills")
        .and_then(|skills| skills.get("config"))
        .and_then(toml::Value::as_array);
    Ok(entries
        .into_iter()
        .flatten()
        .filter(|entry| {
            let field = |name: &str| entry.get(name).and_then(toml::Value::as_str);
            field("name") == Some("imagegen")
                || field("path").is_some_and(|path| {
                    let path = plain(path);
                    path == skill || (cfg!(windows) && path.eq_ignore_ascii_case(skill))
                })
        })
        .filter_map(|entry| entry.get("enabled")?.as_bool())
        .next_back())
}

fn with_entry(text: &str, skill: &str) -> Res<String> {
    let gap = match text {
        "" => "",
        _ if text.ends_with('\n') => "\n",
        _ => "\n\n",
    };
    let path = toml::Value::String(skill.into());
    let entry = format!("{gap}{NOTE}[[skills.config]]\npath = {path}\nenabled = false\n");
    let entry = if text.contains("\r\n") {
        entry.replace('\n', "\r\n")
    } else {
        entry
    };
    let new = format!("{text}{entry}");
    // Fails if the list is written in a form that cannot be continued like this.
    if rule(&new, skill).ok().flatten() != Some(false) {
        return Err(usage(
            "Codex's config.toml lists skills in a form that cannot be extended",
        ));
    }
    Ok(new)
}

fn without_entry(text: &str) -> Option<String> {
    let crlf = text.contains("\r\n");
    let native = |part: &str| {
        if crlf {
            part.replace('\n', "\r\n")
        } else {
            part.to_string()
        }
    };
    let start = text.find(&native(NOTE))?;
    let head = native(&format!("{NOTE}[[skills.config]]\npath = "));
    let rest = text[start..].strip_prefix(&head)?;
    let (_, rest) = rest.split_once('\n')?;
    let rest = rest.strip_prefix(&native("enabled = false\n"))?;
    // The empty line in front was added too.
    let before = &text[..start];
    let before = before.strip_suffix(&native("\n")).unwrap_or(before);
    let new = format!("{before}{rest}");
    settings(&new).is_ok().then_some(new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_image_skill_entry_comes_and_goes() {
        let skill = "/home/a b/.codex/skills/.system/imagegen/SKILL.md";
        for text in [
            "",
            "model = \"m\" # mine\n",
            "[skills]\ninclude_instructions = true\n",
            "[[skills.config]]\nname = \"other\"\nenabled = false\n",
            "a = 1\r\n[features]\r\nb = true\r\n",
        ] {
            assert_eq!(rule(text, skill).unwrap(), None);
            let new = with_entry(text, skill).unwrap();
            assert!(new.starts_with(text), "{new}");
            assert_eq!(rule(&new, skill).unwrap(), Some(false));
            assert_eq!(without_entry(&new).unwrap(), text);
            // Settings that were added later stay.
            let line = if text.contains('\r') { "\r\n" } else { "\n" };
            let later = format!("{new}[later]{line}x = 1{line}");
            let left = without_entry(&later).unwrap();
            assert_eq!(left, format!("{text}[later]{line}x = 1{line}"));
        }
        let own = "[[skills.config]]\nname = \"imagegen\"\nenabled = true\n";
        assert_eq!(rule(own, skill).unwrap(), Some(true));
        assert!(with_entry("skills.config = []\n", skill).is_err());
        assert!(rule("broken = ", skill).is_err());
        assert_eq!(without_entry(own), None);
    }

    const SERVER: &str = "model_provider = \"proxy\"\n[model_providers.proxy]\n\
                          base_url = \"http://127.0.0.1:8317/v1\"\n";

    fn key(text: &str) -> Option<String> {
        match parse(text, |name| (name == "SET").then(|| "from-env".into())) {
            Ok(Connection {
                auth: Auth::Key(key),
                ..
            }) => Some(key.value),
            _ => None,
        }
    }

    #[test]
    fn reads_the_active_provider() {
        let token = format!("{SERVER}experimental_bearer_token = \"fake-key\"\n");
        assert_eq!(key(&token).as_deref(), Some("fake-key"));
        let env = format!("{SERVER}env_key = \"SET\"\n");
        assert_eq!(key(&env).as_deref(), Some("from-env"));
        assert_eq!(key(&format!("{SERVER}env_key = \"UNSET\"\n")), None);
        assert_eq!(key(SERVER), None);
        // Codex signed in with OpenAI, and a provider that is not the active one.
        assert!(parse("", |_| None).is_err());
        let other = token.replacen("\"proxy\"", "\"openai\"", 1);
        assert!(parse(&other, |_| None).is_err());
    }

    #[test]
    fn errors_do_not_quote_the_file() {
        let broken = "experimental_bearer_token = \"fake-key\nx";
        let error = parse(broken, |_| None).err().unwrap();
        assert!(!error.message.contains("fake-key"));
        let remote = SERVER.replace("127.0.0.1", "proxy.example");
        assert!(parse(&remote, |_| None).is_err());
    }
}
