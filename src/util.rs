//! Small shared helpers: the failure type, ids, hashing and message cleaning.

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Why a command failed. Each kind has a stable name and exit code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Bad flags, bad configuration, or anything else to fix locally before trying again.
    Usage,
    /// The provider declined the content. Never retried and never sent elsewhere.
    Refused,
    /// The provider rejected the request itself.
    Invalid,
    /// No enabled provider accepted the request, and none of them processed it.
    Unavailable,
    /// The request may have been processed and billed.
    Uncertain,
    /// A local file could not be read or written.
    File,
    /// An identical request has an unresolved outcome.
    Duplicate,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Usage => "usage",
            Kind::Refused => "refused",
            Kind::Invalid => "invalid_request",
            Kind::Unavailable => "unavailable",
            Kind::Uncertain => "uncertain",
            Kind::File => "file",
            Kind::Duplicate => "duplicate_blocked",
        }
    }

    pub fn exit_code(self) -> i32 {
        match self {
            Kind::Usage => 2,
            Kind::Refused | Kind::Invalid => 3,
            Kind::Unavailable => 4,
            Kind::Uncertain => 5,
            Kind::File => 6,
            Kind::Duplicate => 7,
        }
    }
}

/// Exit code for "the calling agent has to run its own image tool now".
pub const EXIT_HANDOFF: i32 = 10;

#[derive(Debug)]
pub struct Fail {
    pub kind: Kind,
    pub message: String,
    /// Extra JSON fields merged into the error output.
    pub extra: Value,
}

impl Fail {
    pub fn new(kind: Kind, message: impl Into<String>) -> Self {
        Fail {
            kind,
            message: message.into(),
            extra: json!({}),
        }
    }
}

pub fn usage(message: impl Into<String>) -> Fail {
    Fail::new(Kind::Usage, message)
}

pub fn file_error(message: impl Into<String>) -> Fail {
    Fail::new(Kind::File, message)
}

pub type Res<T> = Result<T, Fail>;

/// What a successful command prints.
pub struct Output {
    pub json: Value,
    pub text: String,
    pub exit: i32,
}

impl Output {
    pub fn new(json: Value, text: impl Into<String>) -> Self {
        Output {
            json,
            text: text.into(),
            exit: 0,
        }
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Seconds since 1970 for a time such as `2026-12-31T16:04:14Z`.
pub fn parse_utc(text: &str) -> Option<u64> {
    let (date, time) = text.strip_suffix('Z')?.split_once('T')?;
    let numbers = |text: &str, separator: char| -> Option<[i64; 3]> {
        let parts: Vec<i64> = text
            .split(separator)
            .map(|part| part.split('.').next()?.parse().ok())
            .collect::<Option<_>>()?;
        parts.try_into().ok()
    };
    let ([year, month, day], [hour, minute, second]) = (numbers(date, '-')?, numbers(time, ':')?);
    if !(1970..=9999).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Days since 1970 in the Gregorian calendar, counting years from March.
    let (year, month) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let days =
        year * 365 + year / 4 - year / 100 + year / 400 + (month * 153 + 2) / 5 + day - 719_469;
    u64::try_from(days * 86_400 + hour * 3600 + minute * 60 + second).ok()
}

/// A short id that is unique enough to label requests and temporary names.
pub fn new_id() -> String {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let seed = format!(
        "{nanos}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    );
    sha256_hex(seed.as_bytes())[..12].to_string()
}

/// Makes text from a server or adapter safe to print: secrets removed, control
/// characters replaced, length capped.
pub fn clean(text: &str, secrets: &[&str]) -> String {
    let mut out = text.to_string();
    for secret in secrets.iter().filter(|s| !s.is_empty()) {
        out = out.replace(secret, "[redacted]");
    }
    let out: String = out
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let out = out.trim();
    if out.chars().count() > 600 {
        out.chars().take(600).collect::<String>() + "..."
    } else {
        out.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_redacts_and_strips_control_characters() {
        let got = clean("bad key sk-fake-1\x1b[31m\nnext", &["sk-fake-1"]);
        assert_eq!(got, "bad key [redacted] [31m next");
        assert!(clean(&"x".repeat(5000), &[]).len() < 700);
    }

    #[test]
    fn utc_times() {
        assert_eq!(parse_utc("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_utc("2000-03-01T00:00:00Z"), Some(951_868_800));
        assert_eq!(parse_utc("2026-12-31T16:04:14.5Z"), Some(1_798_733_054));
        assert_eq!(parse_utc("2026-13-01T00:00:00Z"), None);
        assert_eq!(parse_utc("soon"), None);
    }

    #[test]
    fn ids_differ() {
        assert_ne!(new_id(), new_id());
    }
}
