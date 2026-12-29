//! First-time setup. In a terminal it asks; for an agent it reports what it found and what to
//! ask the user, and changes something only when the choices are given as options.

use crate::accounts::{self, Account, State, T3_DATA};
use crate::config::{self, Config, DEFAULT_MODEL, Preset, Provider, ProviderKind, origin};
use crate::install;
use crate::paths::{Paths, non_empty_var, t3_home, user_home};
use crate::secrets::{self, Auth};
use crate::util::{Output, Res, file_error, now_unix, sha256_hex, usage};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

/// The file with the second sign-in of `agy`. Only its presence is checked.
const TOKEN_FILE: &str = "antigravity-cli/antigravity-oauth-token";

pub struct Choices {
    /// `codex`, `openai` or the address of a server.
    pub gpt: Option<String>,
    pub model: Option<String>,
    /// Account names, `all` or `none`.
    pub antigravity: Vec<String>,
}

struct Found {
    account: Account,
    source: String,
    /// Where the user signs in to it.
    sign_in: String,
    state: State,
    /// An earlier account in the list that is signed in as the same person.
    same_as: Option<String>,
}

pub fn run(paths: &Paths, mut choices: Choices, ask: bool, agy: &str) -> Res<Output> {
    let mut config = Config::load(&paths.config_file)?;
    let chosen =
        choices.gpt.is_some() || choices.model.is_some() || !choices.antigravity.is_empty();
    let only_gpt_or_none = choices.antigravity.iter().all(|name| name == "none");
    let found = if chosen && only_gpt_or_none {
        Vec::new()
    } else {
        eprintln!("Looking for sign-ins; this is free and takes a few seconds...");
        find(paths, &config, agy)?
    };
    if !chosen {
        if !ask {
            return Ok(report(&config, &found, install::agents(paths)?));
        }
        choices = questions(&config, &found)?;
    }
    if let Some(gpt) = &choices.gpt {
        set_gpt(&mut config, gpt)?;
    }
    if let Some(model) = choices.model {
        let index = gpt_index(&config)
            .ok_or_else(|| usage("there is no GPT provider; choose one with --gpt"))?;
        config.providers[index].model = Some(model);
    }
    set_antigravity(&mut config, &choices.antigravity, &found)?;
    config.save(&paths.config_file)?;
    Ok(summary(&config, &found))
}

// ---- what is there

fn find(paths: &Paths, config: &Config, agy: &str) -> Res<Vec<Found>> {
    let Some(program) = accounts::find_agy(agy) else {
        return Ok(Vec::new());
    };
    // Accounts that are in use keep their names, wherever they are found again.
    let mut list: Vec<(Account, String, String)> = config
        .accounts
        .iter()
        .map(|a| {
            let own = a.folder.as_deref() == Some(&*accounts::own_folder(paths, &a.id));
            let source = if own { "image-bridge" } else { "" };
            (a.clone(), source.into(), a.sign_in())
        })
        .collect();
    let mut add = |account: Account, source: String, sign_in: &str| {
        if let Some((_, known, place)) = list.iter_mut().find(|(a, ..)| a.folder == account.folder)
        {
            if known.is_empty() {
                (*known, *place) = (source, sign_in.into());
            } else {
                known.push_str(&format!(", {source}"));
            }
            return;
        }
        let mut account = account;
        while list.iter().any(|(a, ..)| a.id == account.id) {
            account.id.push_str("-2");
        }
        list.push((account, source, sign_in.into()));
    };
    let home = user_home()?;
    add(
        Account::current("agy"),
        "the Antigravity CLI".into(),
        &Account::current("agy").sign_in(),
    );
    // `agy` keeps a second sign-in in a file. It uses that one in an SSH session.
    let gemini = home.join(".gemini");
    if gemini.join(TOKEN_FILE).is_file() {
        let account = Account {
            folder: Some(gemini),
            ..Account::current("agy-file")
        };
        add(
            account,
            "the Antigravity CLI in SSH sessions".into(),
            "`agy login` in an SSH session on this device",
        );
    }
    for (account, name) in t3_accounts(&t3_home()?.join("userdata")) {
        add(
            account,
            format!("T3 Code: {name}"),
            "T3 Code, Settings, Providers",
        );
    }
    let paseo = non_empty_var("PASEO_HOME").unwrap_or_else(|| home.join(".paseo"));
    for (account, name) in paseo_accounts(&paseo, &home) {
        add(
            account,
            format!("Paseo: {name}"),
            "Paseo, or `agy login` with the settings of that entry",
        );
    }
    for (_, source, _) in list.iter_mut().filter(|(_, source, _)| source.is_empty()) {
        *source = "added earlier, not found in agy, T3 Code or Paseo now".into();
    }
    let all: Vec<Account> = list.iter().map(|(a, ..)| a.clone()).collect();
    let (states, people) = std::thread::scope(|scope| {
        let people = scope.spawn(|| accounts::identities(&all, &program));
        let states = accounts::check_all(&all, &program);
        (states, people.join().unwrap_or_default())
    });
    let same = |i: usize| {
        let person = people.get(i)?.as_ref()?;
        let first = people.iter().position(|p| p.as_ref() == Some(person))?;
        (first < i).then(|| all[first].id.clone())
    };
    Ok(list
        .into_iter()
        .zip(states)
        .enumerate()
        .map(|(i, ((account, source, sign_in), state))| Found {
            same_as: same(i),
            account,
            source,
            sign_in,
            state,
        })
        .collect())
}

/// T3 Code keeps every Antigravity sign-in in a folder named after the hash of its name. Only
/// the names are taken from its settings, and no sign-in is opened here.
fn t3_accounts(userdata: &Path) -> Vec<(Account, String)> {
    let settings: Value = std::fs::read(userdata.join("settings.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let names: BTreeMap<String, (&String, bool)> = settings["providerInstances"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, entry)| {
            let on = entry["enabled"] != false;
            (sha256_hex(name.as_bytes()), (name, on))
        })
        .collect();
    let folders = std::fs::read_dir(userdata.join("providers").join("antigravity"));
    let mut accounts: Vec<(Account, String)> = folders
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().join(T3_DATA).is_dir())
        .filter_map(|entry| {
            let hash = entry.file_name().to_str()?.to_string();
            let (name, note) = match names.get(&hash) {
                Some((name, true)) => (crate::util::clean(name, &[]), ""),
                Some((name, false)) => (crate::util::clean(name, &[]), " (turned off there)"),
                None => (
                    hash.chars().take(6).collect(),
                    " (no longer in its settings)",
                ),
            };
            let account = Account {
                id: short_id("t3", &name),
                folder: Some(entry.path()),
                data_dir: Some(T3_DATA.into()),
            };
            Some((account, name + note))
        })
        .collect();
    accounts.sort_by(|a, b| a.0.id.cmp(&b.0.id));
    accounts
}

/// Paseo runs the installed `agy`, so its accounts are sign-ins of `agy`. An entry in its
/// settings can point `agy` to another folder or to the sign-in that is kept in a file.
fn paseo_accounts(paseo: &Path, home: &Path) -> Vec<(Account, String)> {
    let Some(settings) = std::fs::read(paseo.join("config.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
    else {
        return Vec::new();
    };
    let mut entries: BTreeMap<String, Value> = settings["agents"]["providers"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(id, entry)| (id.clone(), entry.clone()))
        .collect();
    // Built in, and on unless the settings say otherwise.
    entries.entry("antigravity".into()).or_default();
    entries
        .iter()
        .filter(|(id, entry)| {
            let runs_agy = entry["command"][0]
                .as_str()
                .and_then(|program| Path::new(program).file_stem())
                .is_some_and(|name| name == "agy");
            (*id == "antigravity" || entry["extends"] == "antigravity" || runs_agy)
                && entry["enabled"] != false
        })
        .map(|(id, entry)| {
            let name = crate::util::clean(id, &[]);
            let mut account = Account::current(&short_id("paseo", &name));
            let env = |name: &str| entry["env"][name].as_str().filter(|v| !v.is_empty());
            let in_file = [
                "SSH_CONNECTION",
                "SSH_CLIENT",
                "SSH_TTY",
                "AGY_CLI_FORCE_FILE_TOKEN_STORAGE",
            ]
            .iter()
            .any(|name| env(name).is_some());
            // Without this, `agy` takes the one sign-in in the system keyring from any folder.
            if in_file {
                let expand = |path: &str| match path.strip_prefix("~/") {
                    Some(rest) => home.join(rest),
                    None => PathBuf::from(path),
                };
                let own_home = env(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
                account.folder = Some(option(entry, "gemini_dir").map_or_else(
                    || own_home.map_or(home.to_path_buf(), expand).join(".gemini"),
                    expand,
                ));
                account.data_dir = option(entry, "app_data_dir").map(Into::into);
            }
            (account, name)
        })
        .filter(|(account, _)| account.folder.as_ref().is_none_or(|f| f.is_absolute()))
        .collect()
}

/// The value of `--name=value` or `--name value` in the command of a Paseo entry.
fn option<'a>(entry: &'a Value, name: &str) -> Option<&'a str> {
    let args = entry["command"].as_array()?;
    args.iter().enumerate().find_map(|(i, arg)| {
        let rest = arg.as_str()?.trim_start_matches('-').strip_prefix(name)?;
        match rest.strip_prefix('=') {
            Some(value) => Some(value),
            None if rest.is_empty() => args.get(i + 1)?.as_str(),
            None => None,
        }
    })
}

/// `antigravity` becomes `t3-1`, `antigravity_2` becomes `t3-2`, `Work` becomes `t3-work`.
fn short_id(app: &str, name: &str) -> String {
    let short = match name.strip_prefix("antigravity") {
        Some("") => "1",
        Some(rest) => rest.trim_start_matches(['_', '-']),
        None => name,
    };
    let short: String = short
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .take(30)
        .collect();
    format!("{app}-{}", short.trim_matches('-'))
}

/// The provider that `--gpt` and `--model` change: `gpt`, wherever it is in the order.
fn gpt_index(config: &Config) -> Option<usize> {
    let images = |p: &Provider| p.kind == ProviderKind::OpenaiImages;
    let named = config
        .providers
        .iter()
        .position(|p| images(p) && p.id == "gpt");
    named.or_else(|| config.providers.iter().position(images))
}

fn gpt(config: &Config) -> Option<&Provider> {
    gpt_index(config).map(|i| &config.providers[i])
}

fn is_antigravity(provider: &Provider) -> bool {
    accounts::agy_of(provider).is_some()
}

fn fallback_on(config: &Config) -> bool {
    config
        .providers
        .iter()
        .any(|p| p.enabled && is_antigravity(p))
}

/// Whether Codex's connection can be used, with its server or the reason why not.
fn codex() -> Result<String, String> {
    match crate::codex::connection() {
        Ok(connection) => match connection.auth {
            Auth::Missing(why) => Err(why),
            _ => Ok(origin(&connection.url)),
        },
        Err(e) => Err(e.message),
    }
}

fn gpt_now(config: &Config) -> String {
    match gpt(config) {
        Some(p) if p.codex => "the connection of Codex".into(),
        Some(p) => p
            .url()
            .map_or_else(|_| "not usable".into(), |url| origin(&url)),
        None => "not set up".into(),
    }
}

/// Short text about an account, and the share of the week that is left.
fn describe(found: &Found) -> (String, Option<f64>) {
    match &found.state {
        State::Ready(quota) => {
            let percent = (quota.weekly * 100.0).floor();
            let reset = |share: f64, at: Option<u64>| {
                at.filter(|_| share < 1.0).map_or_else(String::new, |at| {
                    format!(" (resets in {})", accounts::wait(at, now_unix()))
                })
            };
            let text = format!(
                "{percent}% of the week{} and {}% of 5 hours{} left",
                reset(quota.weekly, quota.weekly_reset),
                (quota.session * 100.0).floor(),
                reset(quota.session, quota.session_reset)
            );
            (text, Some(percent))
        }
        State::SignedOut => ("not signed in".into(), None),
        State::Unknown => ("could not be checked".into(), None),
    }
}

/// What the user can do when no account can be used.
fn sign_in_help(found: &[Found]) -> Option<&'static str> {
    if found.is_empty() {
        Some(
            "The fallback needs the Antigravity CLI (agy), which was not found. If the user wants \
             it: install it as https://antigravity.google/docs/getting-started says, let the user \
             run `agy login` in their own terminal, and repeat setup. Otherwise leave the fallback \
             out; everything else works without it",
        )
    } else if found.iter().all(|f| f.state == State::SignedOut) {
        Some(
            "No Antigravity account is signed in. If the user wants the fallback: they sign in at one \
             of the places under `sign_in`, first of all those of accounts with `in_use`, and \
             setup is repeated. Otherwise leave the fallback out; everything else works without it",
        )
    } else {
        None
    }
}

/// What has changed since the accounts were chosen.
fn changes(config: &Config, found: &[Found]) -> Vec<String> {
    let mut list = Vec::new();
    // Turning the fallback off keeps its accounts for later; they are not in use then.
    if !fallback_on(config) {
        return list;
    }
    let in_use = |f: &Found| config.accounts.contains(&f.account);
    if !config.accounts.is_empty() && found.is_empty() {
        list.push("The accounts in use cannot work, because agy was not found".to_string());
    }
    for f in found.iter().filter(|f| in_use(f)) {
        if f.state == State::SignedOut {
            list.push(format!(
                "'{}' is in use but not signed in. The user signs in again ({}), or it is left out",
                f.account.id, f.sign_in
            ));
        }
    }
    let new: Vec<&str> = found
        .iter()
        .filter(|f| !in_use(f) && f.same_as.is_none() && matches!(f.state, State::Ready(_)))
        .map(|f| &*f.account.id)
        .collect();
    if !config.accounts.is_empty() && !new.is_empty() {
        list.push(format!("Signed in but not in use: {}", new.join(", ")));
    }
    list
}

// ---- for agents

fn report(config: &Config, found: &[Found], agents: Vec<Value>) -> Output {
    let codex = codex();
    let fallback = fallback_on(config);
    let accounts: Vec<Value> = found
        .iter()
        .map(|f| {
            let (state, percent) = describe(f);
            json!({
                "name": f.account.id,
                "source": f.source,
                "state": state,
                "sign_in": (f.state == State::SignedOut).then_some(&f.sign_in),
                "weekly_percent_left": percent,
                "same_person_as": f.same_as,
                "in_use": fallback && config.accounts.contains(&f.account),
            })
        })
        .collect();
    let mut ask = vec![match &codex {
        Ok(server) => format!(
            "Where should GPT images come from: the connection Codex already uses ({server}, no \
             key needed), OpenAI with an API key, or another compatible server?"
        ),
        Err(_) => "Where should GPT images come from: OpenAI with an API key, or another \
                   compatible server?"
            .into(),
    }];
    let help = sign_in_help(found);
    ask.push(match help {
        None => {
            "When GPT is unavailable, should Google's Nano Banana step in? It then receives the \
                 prompt and the input images. If so, with which of these accounts?"
                .into()
        }
        Some(_) => {
            "When GPT is unavailable, Google's Nano Banana could step in, but no Antigravity \
                    account is ready for it. Do you want to sign in to one now, or do without this \
                    fallback? You can add it later."
                .into()
        }
    });
    let changes = changes(config, found);
    let names: Vec<&str> = agents.iter().filter_map(|a| a["name"].as_str()).collect();
    let mut text = format!(
        "Nothing was changed.\nAgents on this device: {}\nGPT images now: {}",
        if names.is_empty() {
            "none found".into()
        } else {
            names.join(", ")
        },
        gpt_now(config)
    );
    match &codex {
        Ok(server) => text.push_str(&format!("\nCodex: can be used, server {server}")),
        Err(why) => text.push_str(&format!("\nCodex: cannot be used: {why}")),
    }
    text.push_str(&format!(
        "\nAntigravity fallback: {}",
        if fallback { "on" } else { "off" }
    ));
    text.push_str(&account_lines(found, false));
    if let Some(help) = help {
        text.push_str(&format!("\n{help}."));
    }
    for change in &changes {
        text.push_str(&format!("\nChanged: {change}."));
    }
    text.push_str("\nAsk the user:");
    for question in &ask {
        text.push_str(&format!("\n  - {question}"));
    }
    let next = "image-bridge setup --gpt codex|openai|<URL> --antigravity all|none|<name>,<name>";
    text.push_str(&format!("\nThen run: {next}"));
    Output::new(
        json!({
            "status": "ok",
            "changed": false,
            "agents": agents,
            "gpt_now": gpt_now(config),
            "model_now": gpt(config).map(Provider::model),
            "codex": match &codex {
                Ok(server) => json!({ "usable": true, "server": server }),
                Err(why) => json!({ "usable": false, "why": why }),
            },
            "antigravity_fallback": fallback,
            "accounts": accounts,
            "sign_in_help": help,
            "changes": changes,
            "ask_user": ask,
            "then_run": next,
        }),
        text,
    )
}

fn account_lines(found: &[Found], numbered: bool) -> String {
    if found.is_empty() {
        return "\nThe Antigravity CLI (agy) was not found.".into();
    }
    found
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let number = if numbered {
                format!("{}) ", i + 1)
            } else {
                String::new()
            };
            let same = f
                .same_as
                .as_ref()
                .map_or_else(String::new, |id| format!(", same Google account as {id}"));
            format!(
                "\n  {number}{} ({}): {}{same}",
                f.account.id,
                f.source,
                describe(f).0
            )
        })
        .collect()
}

// ---- for people

fn questions(config: &Config, found: &[Found]) -> Res<Choices> {
    let codex = codex();
    let mut options = Vec::new();
    if let Ok(server) = &codex {
        options.push((
            "codex",
            format!("the connection Codex already uses ({server}); no key needed"),
        ));
    }
    options.push(("openai", "OpenAI, with an API key".into()));
    options.push(("", "another compatible server".into()));
    eprintln!("\n1. Where should GPT images come from?");
    for (i, (_, text)) in options.iter().enumerate() {
        eprintln!("  {}) {text}", i + 1);
    }
    let gpt = loop {
        let answer = prompt(&format!("Number, or Enter to keep {}: ", gpt_now(config)))?;
        if answer.is_empty() {
            break None;
        }
        match answer.parse::<usize>().ok().and_then(|n| {
            options
                .get(n.checked_sub(1)?)
                .map(|(value, _)| value.to_string())
        }) {
            Some(value) if value.is_empty() => {
                let url = prompt("Address, usually ending in /v1: ")?;
                match config::parse_base_url(&url) {
                    Ok(_) => break Some(url),
                    Err(e) => eprintln!("{}", e.message),
                }
            }
            Some(value) => break Some(value),
            None => eprintln!("Please enter one of the numbers."),
        }
    };
    if found.is_empty() {
        eprintln!("\n{}.", sign_in_help(found).unwrap_or_default());
        return Ok(Choices {
            gpt,
            model: None,
            antigravity: Vec::new(),
        });
    }
    eprintln!(
        "\n2. When GPT is unavailable, may Google's Nano Banana step in? It then receives your \
         prompt\n   and input images, and uses these Antigravity accounts:{}",
        account_lines(found, true)
    );
    let antigravity = loop {
        let answer = prompt("Numbers such as 1,3, or all, none, or Enter to keep it as it is: ")?;
        let names: Option<Vec<String>> = answer
            .split([',', ' '])
            .filter(|part| !part.is_empty())
            .map(|part| match part {
                "all" | "none" => Some(part.to_string()),
                number => {
                    let index = number.parse::<usize>().ok()?.checked_sub(1)?;
                    Some(found.get(index)?.account.id.clone())
                }
            })
            .collect();
        match names {
            Some(names) => match select(&names, found) {
                Ok(_) => break names,
                Err(e) => eprintln!("{}", e.message),
            },
            None => eprintln!("Please enter numbers from the list."),
        }
    };
    Ok(Choices {
        gpt,
        model: None,
        antigravity,
    })
}

fn prompt(text: &str) -> Res<String> {
    let failed = |e: std::io::Error| file_error(format!("cannot read the answer: {e}"));
    eprint!("{text}");
    std::io::stderr().flush().map_err(failed)?;
    let mut line = String::new();
    let read = std::io::stdin()
        .lock()
        .read_line(&mut line)
        .map_err(failed)?;
    if read == 0 {
        return Err(usage("setup was cancelled; nothing was changed"));
    }
    Ok(line.trim().to_string())
}

// ---- changes

fn set_gpt(config: &mut Config, choice: &str) -> Res<()> {
    let index = match gpt_index(config) {
        Some(index) => index,
        None => {
            config
                .providers
                .insert(0, Provider::preset("gpt", Preset::Openai));
            0
        }
    };
    let provider = &mut config.providers[index];
    let url = match choice {
        "codex" => {
            codex()
                .map_err(|why| usage(format!("the connection of Codex cannot be used: {why}")))?;
            None
        }
        "openai" => Some(config::parse_base_url(config::OPENAI_BASE_URL)?),
        url => Some(config::parse_base_url(url)?),
    };
    // A key variable or `no_auth` belongs to the server it was set for.
    let same =
        url.is_some() && provider.url().ok().map(|old| origin(&old)) == url.as_ref().map(origin);
    if !same {
        provider.api_key_env = None;
        provider.no_auth = false;
    }
    provider.codex = url.is_none();
    provider.base_url = url.map(|url| url.to_string());
    provider.model.get_or_insert(DEFAULT_MODEL.into());
    provider.enabled = true;
    Ok(())
}

/// The accounts for these names. `all` leaves out a second sign-in of the same person and
/// accounts that are not signed in.
fn select(names: &[String], found: &[Found]) -> Res<Vec<Account>> {
    let special = names.iter().any(|n| n == "all" || n == "none");
    if special && names.len() > 1 {
        return Err(usage("`all` and `none` cannot be combined with names"));
    }
    if names.iter().any(|n| n == "all") {
        return Ok(found
            .iter()
            .filter(|f| f.same_as.is_none() && f.state != State::SignedOut)
            .map(|f| f.account.clone())
            .collect());
    }
    let mut accounts: Vec<Account> = Vec::new();
    for name in names.iter().filter(|n| *n != "none") {
        let known = found.iter().find(|f| f.account.id == *name);
        let account = known.ok_or_else(|| {
            let all: Vec<&str> = found.iter().map(|f| &*f.account.id).collect();
            usage(format!(
                "there is no Antigravity account '{}'; found: {}",
                name.escape_debug(),
                if all.is_empty() {
                    "none, because agy was not found".into()
                } else {
                    all.join(", ")
                }
            ))
        })?;
        if !accounts.contains(&account.account) {
            accounts.push(account.account.clone());
        }
    }
    Ok(accounts)
}

fn set_antigravity(config: &mut Config, names: &[String], found: &[Found]) -> Res<()> {
    if names.is_empty() {
        return Ok(());
    }
    let accounts = select(names, found)?;
    if names == ["none"] {
        for provider in config.providers.iter_mut().filter(|p| is_antigravity(p)) {
            provider.enabled = false;
        }
        return Ok(());
    }
    if accounts.is_empty() {
        return Err(usage(
            "no signed-in Antigravity account was found; sign in with `agy login`, then repeat",
        ));
    }
    config.accounts = accounts;
    if let Some(provider) = config.providers.iter_mut().find(|p| is_antigravity(p)) {
        provider.enabled = true;
        return Ok(());
    }
    let taken = config.index("antigravity").is_ok();
    let id = if taken {
        "antigravity-cli"
    } else {
        "antigravity"
    };
    let mut provider = Provider::preset(id, Preset::AntigravityCli);
    provider.enabled = true;
    config.providers.push(provider);
    Ok(())
}

fn summary(config: &Config, found: &[Found]) -> Output {
    let mut text = String::from("Saved. Images are made in this order:");
    let enabled: Vec<&Provider> = config.providers.iter().filter(|p| p.enabled).collect();
    for (i, provider) in enabled.iter().enumerate() {
        let detail = match provider.kind {
            ProviderKind::OpenaiImages => {
                let server = if provider.codex {
                    "the connection of Codex".into()
                } else {
                    provider.url().map_or_else(|_| "?".into(), |u| origin(&u))
                };
                format!("{} through {server}", provider.model())
            }
            _ if is_antigravity(provider) => {
                let names: Vec<&str> = config.accounts.iter().map(|a| &*a.id).collect();
                let names = if names.is_empty() {
                    "agy".into()
                } else {
                    names.join(", ")
                };
                format!("Nano Banana with the Antigravity accounts {names}")
            }
            _ => "a provider of your own".into(),
        };
        text.push_str(&format!("\n  {}. {}: {detail}", i + 1, provider.id));
    }
    let missing = enabled
        .iter()
        .filter(|p| p.kind == ProviderKind::OpenaiImages)
        .find(|p| {
            secrets::connect(p).is_ok_and(|c| matches!(c.auth, Auth::Missing(_))) && !p.codex
        });
    let next = match missing {
        Some(p) if p.api_key_env.is_none() && !secrets::store_works() => {
            secrets::variable_help(&p.id)
        }
        Some(p) => match &p.api_key_env {
            Some(name) => format!("set the environment variable {name} to the API key"),
            None => format!(
                "enter the API key in your own terminal: image-bridge key set --provider {}",
                p.id
            ),
        },
        None => "check everything, free: image-bridge doctor --connect".into(),
    };
    let warnings: Vec<String> = found
        .iter()
        .filter(|_| fallback_on(config))
        .filter(|f| f.state == State::SignedOut && config.accounts.contains(&f.account))
        .map(|f| {
            format!(
                "'{}' is not signed in and is skipped until the user signs in: {}",
                f.account.id, f.sign_in
            )
        })
        .collect();
    for warning in &warnings {
        text.push_str(&format!("\nwarning: {warning}"));
    }
    text.push_str(&format!("\nNext: {next}"));
    Output::new(
        json!({
            "status": "ok",
            "changed": true,
            "providers": config.providers,
            "accounts": config.accounts,
            "needs_key": missing.is_some(),
            "warnings": warnings,
            "next": next,
        }),
        text,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_from_t3() {
        assert_eq!(short_id("t3", "antigravity"), "t3-1");
        assert_eq!(short_id("t3", "antigravity_2"), "t3-2");
        assert_eq!(short_id("t3", "My Work!"), "t3-my-work");
        assert_eq!(short_id("paseo", "antigravity-work"), "paseo-work");
    }

    #[test]
    fn accounts_of_paseo() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        assert!(paseo_accounts(home, home).is_empty());
        let other = home.join("other");
        let settings = json!({ "agents": { "providers": {
            "claude": { "enabled": false },
            "antigravity-ssh": { "extends": "antigravity", "env": { "SSH_CONNECTION": "paseo" } },
            "antigravity-work": {
                "extends": "acp",
                "command": ["/opt/agy", "--gemini_dir", other, "--app_data_dir=data", "acp"],
                "env": { "AGY_CLI_FORCE_FILE_TOKEN_STORAGE": "1" }
            },
            "antigravity-keyring": {
                "extends": "antigravity", "command": ["agy", "--gemini_dir=~/x", "acp"]
            },
            "antigravity-off": { "extends": "antigravity", "enabled": false },
        }}});
        std::fs::write(home.join("config.json"), settings.to_string()).unwrap();
        let found: Vec<Account> = paseo_accounts(home, home)
            .into_iter()
            .map(|(account, _)| account)
            .collect();
        let account = |id: &str, folder: Option<PathBuf>, data: Option<&str>| Account {
            id: id.into(),
            folder,
            data_dir: data.map(Into::into),
        };
        assert_eq!(
            found,
            [
                account("paseo-1", None, None),
                account("paseo-keyring", None, None),
                account("paseo-ssh", Some(home.join(".gemini")), None),
                account("paseo-work", Some(other), Some("data")),
            ]
        );
    }

    #[test]
    fn a_new_server_drops_the_old_key_settings() {
        let mut config = Config::default();
        config.providers[0].api_key_env = Some("MY_KEY".into());
        set_gpt(&mut config, "openai").unwrap();
        assert!(config.providers[0].api_key_env.is_some());
        set_gpt(&mut config, "https://proxy.example/v1").unwrap();
        assert!(config.providers[0].api_key_env.is_none());
        assert!(set_gpt(&mut config, "http://proxy.example/v1").is_err());
        config.validate().unwrap();
    }
}
