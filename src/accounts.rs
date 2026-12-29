//! Several Antigravity accounts: where each one is signed in, how much it has left, and
//! which one goes first. Every account other than `agy`'s own sign-in has a separate folder.

use crate::adapters::{RunError, resolve_program, run_program};
use crate::config::Provider;
use crate::paths::{Paths, non_empty_var, t3_home, user_home};
use crate::util::{now_unix, parse_utc, sha256_hex};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

const DEFAULT_DATA: &str = "antigravity-cli";
/// The same subfolder in the accounts of T3 Code.
pub const T3_DATA: &str = "antigravity-acp";
const CHECK_TIMEOUT: Duration = Duration::from_secs(25);
/// Less than this share left counts as used up.
const EMPTY: f64 = 0.01;
const LOW: f64 = 0.10;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Account {
    pub id: String,
    /// `agy`'s data folder for this account. None is the normal sign-in of `agy`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<PathBuf>,
    /// Name of the subfolder with the sign-in, if it is not `antigravity-cli`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_dir: Option<String>,
}

impl Account {
    pub fn current(id: &str) -> Account {
        Account {
            id: id.into(),
            folder: None,
            data_dir: None,
        }
    }

    /// `agy`, pointed at this account.
    pub fn command(&self, agy: &Path) -> Command {
        let mut command = Command::new(agy);
        command.env("AGY_CLI_DISABLE_AUTO_UPDATE", "true");
        if let Some(folder) = &self.folder {
            // Otherwise the sign-in would go to the one shared entry of the system keyring.
            command.env("AGY_CLI_FORCE_FILE_TOKEN_STORAGE", "1");
            command.arg(format!("--gemini_dir={}", folder.display()));
            if let Some(data) = &self.data_dir {
                command.arg(format!("--app_data_dir={data}"));
            }
        }
        command
    }

    /// Where the user signs in to it, as far as its folder tells.
    pub fn sign_in(&self) -> String {
        let id = &self.id;
        match &self.folder {
            None => "`agy login` in the user's terminal".into(),
            Some(_) if self.data_dir.as_deref() == Some(T3_DATA) => {
                "T3 Code, Settings, Providers".into()
            }
            Some(folder) if folder.ends_with(Path::new("antigravity").join(id)) => {
                format!("`image-bridge account login {id}` in the user's terminal")
            }
            Some(_) => "the program it came from".into(),
        }
    }

    /// Where `agy` keeps the files of this account's conversations.
    pub fn conversations(&self) -> Option<PathBuf> {
        let root = match &self.folder {
            Some(folder) => folder.clone(),
            None => std::env::home_dir()?.join(".gemini"),
        };
        let data = self.data_dir.as_deref().unwrap_or(DEFAULT_DATA);
        Some(root.join(data).join("brain"))
    }
}

/// The `agy` that this provider runs, or nothing if it does not use the Antigravity CLI.
pub fn agy_of(provider: &Provider) -> Option<&str> {
    let args = provider.command.get(1..)?;
    // Options such as --json can stand anywhere.
    let mut words = args.iter().filter(|arg| !arg.starts_with('-'));
    if words.next()? != "adapter" || words.next()? != "antigravity-cli" {
        return None;
    }
    let agy = args.iter().enumerate().find_map(|(i, arg)| match &**arg {
        "--agy" => args.get(i + 1).map(|agy| &**agy),
        arg => arg.strip_prefix("--agy="),
    });
    Some(agy.unwrap_or("agy"))
}

/// `agy` from PATH, or from the places where its installer and T3 Code put it. An agent often runs with
/// a shorter PATH than the user's terminal, and T3 Code does not add its own copy to PATH.
pub fn find_agy(agy: &str) -> Option<PathBuf> {
    if let Some(found) = resolve_program(agy) {
        return Some(found);
    }
    if agy != "agy" {
        return None;
    }
    let installed = if cfg!(windows) {
        non_empty_var("LOCALAPPDATA")?.join("agy/bin/agy.exe")
    } else {
        user_home().ok()?.join(".local/bin/agy")
    };
    if installed.is_file() {
        return Some(installed);
    }
    let system = match std::env::consts::OS {
        "windows" => "win32",
        "macos" => "darwin",
        other => other,
    };
    let cpu = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => other,
    };
    let managed = t3_home()
        .ok()?
        .join("tools/antigravity-acp")
        .join(format!("{system}-{cpu}"));
    let active: Value =
        serde_json::from_slice(&std::fs::read(managed.join("active.json")).ok()?).ok()?;
    let release = active["releaseId"]
        .as_str()
        .filter(|id| id.bytes().all(|b| b.is_ascii_alphanumeric()))?;
    let name = if cfg!(windows) {
        "agy.exe"
    } else {
        "antigravity"
    };
    Some(managed.join("versions").join(release).join(name)).filter(|path| path.is_file())
}

/// The folder image-bridge makes for an account that is added without one.
pub fn own_folder(paths: &Paths, id: &str) -> PathBuf {
    own_folders(paths).join(id)
}

pub fn own_folders(paths: &Paths) -> PathBuf {
    paths.state_dir.join("antigravity")
}

#[derive(Debug, Clone, PartialEq)]
pub struct Quota {
    /// Shares that are left, 0 to 1.
    pub weekly: f64,
    pub session: f64,
    pub weekly_reset: Option<u64>,
    pub session_reset: Option<u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum State {
    Ready(Quota),
    /// The check failed for a reason that says nothing about the account.
    Unknown,
    SignedOut,
}

/// Asks `agy` for the limits of an account. Uses none of them.
pub fn check(account: &Account, agy: &Path) -> State {
    let mut command = account.command(agy);
    command.args(["usage", "--json"]);
    match run_program(command, Vec::new(), CHECK_TIMEOUT) {
        Ok(done) if done.success => serde_json::from_slice(&done.stdout)
            .ok()
            .and_then(|report| read_quota(&report))
            .map_or(State::Unknown, State::Ready),
        Ok(done) => {
            let text = String::from_utf8_lossy(&done.stdout) + &*done.stderr;
            let text = text.to_ascii_lowercase();
            if ["sign in", "signed in", "authentication required"]
                .iter()
                .any(|mark| text.contains(mark))
            {
                State::SignedOut
            } else {
                State::Unknown
            }
        }
        Err(RunError::NotStarted(_) | RunError::TimedOut | RunError::Io(_)) => State::Unknown,
    }
}

pub fn check_all(accounts: &[Account], agy: &Path) -> Vec<State> {
    std::thread::scope(|scope| {
        let checks: Vec<_> = accounts
            .iter()
            .map(|account| scope.spawn(move || check(account, agy)))
            .collect();
        checks
            .into_iter()
            .map(|check| check.join().unwrap_or(State::Unknown))
            .collect()
    })
}

/// Tells sign-ins of the same person apart from others. The address is only compared, as a
/// hash; it is never shown or stored.
pub fn identities(accounts: &[Account], agy: &Path) -> Vec<Option<String>> {
    let identity = |account: &Account| {
        let mut command = account.command(agy);
        command.args(["login", "--status"]);
        let done = run_program(command, Vec::new(), CHECK_TIMEOUT).ok()?;
        let text = String::from_utf8_lossy(&done.stdout) + &*done.stderr;
        text.split(|c: char| !(c.is_alphanumeric() || "@.+-_%".contains(c)))
            .find(|word| {
                word.split_once('@')
                    .is_some_and(|(_, host)| host.contains('.'))
            })
            .map(|word| sha256_hex(word.trim_end_matches('.').to_lowercase().as_bytes()))
    };
    std::thread::scope(|scope| {
        let all: Vec<_> = accounts
            .iter()
            .map(|account| scope.spawn(move || identity(account)))
            .collect();
        all.into_iter()
            .map(|one| one.join().ok().flatten())
            .collect()
    })
}

fn read_quota(report: &Value) -> Option<Quota> {
    let buckets: Vec<&Value> = report["command"]["data"]["groups"]
        .as_array()?
        .iter()
        .filter_map(|group| group["buckets"].as_array())
        .flatten()
        .collect();
    let find = |id: &str| buckets.iter().find(|b| b["id"] == id);
    let left = |b: &Value| b["remaining_fraction"].as_f64().map(|v| v.clamp(0.0, 1.0));
    let reset = |b: &Value| b["reset_time"].as_str().and_then(parse_utc);
    let (weekly, session) = (find("gemini-weekly")?, find("gemini-5h")?);
    Some(Quota {
        weekly: left(weekly)?,
        session: left(session)?,
        weekly_reset: reset(weekly),
        session_reset: reset(session),
    })
}

/// Accounts to try, best first, and why the others are left out.
///
/// The weekly allowance expires unused, so the account that has the most left per hour until
/// its reset goes first. Accounts close to a limit wait behind the others, because an image may
/// not fit any more, and accounts that could not be checked come last.
pub fn order<'a>(
    accounts: &'a [Account],
    states: &[State],
    resting: &BTreeMap<String, u64>,
    now: u64,
) -> (Vec<&'a Account>, Vec<String>) {
    let mut ready = Vec::new();
    let mut unknown = Vec::new();
    let mut left_out = Vec::new();
    for (account, state) in accounts.iter().zip(states) {
        if let Some(until) = resting.get(&account.id).filter(|until| **until > now) {
            left_out.push(format!(
                "'{}' reached its image limit, next try in {}",
                account.id,
                wait(*until, now)
            ));
            continue;
        }
        match state {
            State::SignedOut => left_out.push(format!(
                "'{}' is not signed in (sign in at: {})",
                account.id,
                account.sign_in()
            )),
            State::Unknown => unknown.push(account),
            State::Ready(quota) => {
                let empty = [
                    (quota.weekly, quota.weekly_reset, "weekly"),
                    (quota.session, quota.session_reset, "5-hour"),
                ]
                .into_iter()
                .find(|(left, reset, _)| *left <= EMPTY && reset.is_none_or(|at| at > now));
                match empty {
                    Some((_, reset, name)) => left_out.push(format!(
                        "'{}' has used up its {name} limit{}",
                        account.id,
                        reset.map_or_else(String::new, |at| format!(
                            ", resets in {}",
                            wait(at, now)
                        ))
                    )),
                    None => ready.push((account, quota)),
                }
            }
        }
    }
    let rank = |quota: &Quota| {
        let close = quota.weekly <= LOW || quota.session <= LOW;
        // An allowance that nobody has touched starts to count down only with its first use.
        let hours = match quota.weekly_reset {
            Some(at) if quota.weekly < 1.0 => at.saturating_sub(now) as f64 / 3600.0,
            _ => 1.0,
        };
        (close, quota.weekly / hours.max(0.01))
    };
    ready.sort_by(|(_, a), (_, b)| {
        let ((close_a, rate_a), (close_b, rate_b)) = (rank(a), rank(b));
        close_a.cmp(&close_b).then(rate_b.total_cmp(&rate_a))
    });
    let order = ready
        .into_iter()
        .map(|(account, _)| account)
        .chain(unknown)
        .collect();
    (order, left_out)
}

pub fn wait(until: u64, now: u64) -> String {
    let minutes = until.saturating_sub(now).div_ceil(60);
    match minutes {
        0..120 => format!("{minutes} min"),
        120..2880 => format!("{} h", minutes / 60),
        _ => format!("{} days", minutes / 1440),
    }
}

fn resting_file(paths: &Paths) -> PathBuf {
    paths.state_dir.join("antigravity-limits.json")
}

/// Accounts that reached the image limit, with the time of the next try. The limits that
/// `agy usage` reports do not mention images.
pub fn resting(paths: &Paths) -> BTreeMap<String, u64> {
    std::fs::read(resting_file(paths))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn rest(paths: &Paths, id: &str, until: u64) {
    let mut all = resting(paths);
    let now = now_unix();
    all.retain(|_, until| *until > now);
    all.insert(id.into(), until);
    // Only saves a needless attempt next time, so a failure to write is no error.
    let bytes = serde_json::to_vec(&all).unwrap_or_default();
    let _ = crate::config::write_atomic(&resting_file(paths), &bytes);
}

pub fn forget(paths: &Paths) {
    let _ = std::fs::remove_file(resting_file(paths));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const HOUR: u64 = 3600;
    const NOW: u64 = 1_000_000;

    fn ready(weekly: f64, hours: u64, session: f64) -> State {
        State::Ready(Quota {
            weekly,
            session,
            weekly_reset: Some(NOW + hours * HOUR),
            session_reset: Some(NOW + HOUR),
        })
    }

    fn sorted(states: &[State], resting: &[(&str, u64)]) -> (String, usize) {
        let accounts: Vec<Account> = (0..states.len())
            .map(|i| Account::current(&((b'a' + i as u8) as char).to_string()))
            .collect();
        let resting = resting.iter().map(|(k, v)| (k.to_string(), *v)).collect();
        let (order, left_out) = order(&accounts, states, &resting, NOW);
        (order.iter().map(|a| &*a.id).collect(), left_out.len())
    }

    #[test]
    fn the_allowance_that_would_expire_goes_first() {
        // b loses 50 % in 10 hours, a 90 % in 100 hours.
        let states = [ready(0.9, 100, 1.0), ready(0.5, 10, 1.0)];
        assert_eq!(sorted(&states, &[]), ("ba".into(), 0));
        // Close to a limit: waits. Unknown: last. Same rank: configured order.
        let states = [
            State::Unknown,
            ready(0.5, 1, 0.05),
            ready(0.5, 100, 1.0),
            ready(0.5, 100, 1.0),
        ];
        assert_eq!(sorted(&states, &[]), ("cdba".into(), 0));
    }

    #[test]
    fn accounts_that_cannot_work_are_left_out() {
        let states = [
            ready(0.0, 10, 1.0),
            ready(1.0, 10, 0.0),
            State::SignedOut,
            ready(0.5, 10, 1.0),
            ready(0.5, 10, 1.0),
        ];
        let resting = [("d", NOW + 5), ("e", NOW - 5)];
        assert_eq!(sorted(&states, &resting), ("e".into(), 4));
        // The reset has passed since the figures were made.
        let past = State::Ready(Quota {
            weekly: 0.0,
            session: 1.0,
            weekly_reset: Some(NOW - 1),
            session_reset: None,
        });
        assert_eq!(sorted(&[past], &[]).0, "a");
    }

    #[test]
    fn reads_the_report() {
        let report = json!({ "command": { "data": { "groups": [{ "buckets": [
            { "id": "gemini-weekly", "remaining_fraction": 0.25, "reset_time": "1970-01-02T00:00:00Z" },
            { "id": "gemini-5h", "remaining_fraction": 1 },
        ]}]}}});
        let quota = read_quota(&report).unwrap();
        assert_eq!((quota.weekly, quota.session), (0.25, 1.0));
        assert_eq!(
            (quota.weekly_reset, quota.session_reset),
            (Some(86400), None)
        );
        assert!(read_quota(&json!({})).is_none());
    }
}
