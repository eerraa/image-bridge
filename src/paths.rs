//! Where configuration, state and installed files live.

use crate::util::{Res, usage};
use std::path::PathBuf;

/// Overrides every default location with one directory. Used by tests and portable setups.
pub const HOME_VAR: &str = "IMAGE_BRIDGE_HOME";

#[derive(Debug, Clone)]
pub struct Paths {
    pub config_file: PathBuf,
    pub state_dir: PathBuf,
    pub default_bin_dir: PathBuf,
}

pub fn non_empty_var(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

pub fn user_home() -> Res<PathBuf> {
    std::env::home_dir()
        .filter(|p| p.is_absolute())
        .ok_or_else(|| usage("cannot determine the home directory"))
}

/// Where T3 Code keeps its data.
pub fn t3_home() -> Res<PathBuf> {
    match absolute_var("T3CODE_HOME") {
        Some(home) => Ok(home),
        None => Ok(user_home()?.join(".t3")),
    }
}

fn absolute_var(name: &str) -> Option<PathBuf> {
    non_empty_var(name).filter(|p| p.is_absolute())
}

impl Paths {
    pub fn resolve() -> Res<Paths> {
        if let Some(root) = non_empty_var(HOME_VAR) {
            if !root.is_absolute() {
                return Err(usage(format!("{HOME_VAR} must be an absolute path")));
            }
            return Ok(Paths {
                config_file: root.join("config.toml"),
                state_dir: root.join("state"),
                default_bin_dir: root.join("bin"),
            });
        }
        let home = user_home()?;
        if cfg!(windows) {
            let roaming =
                absolute_var("APPDATA").unwrap_or_else(|| home.join("AppData").join("Roaming"));
            let local =
                absolute_var("LOCALAPPDATA").unwrap_or_else(|| home.join("AppData").join("Local"));
            Ok(Paths {
                config_file: roaming.join("image-bridge").join("config.toml"),
                state_dir: local.join("image-bridge").join("state"),
                default_bin_dir: local.join("Programs").join("image-bridge").join("bin"),
            })
        } else {
            let config = absolute_var("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"));
            let state =
                absolute_var("XDG_STATE_HOME").unwrap_or_else(|| home.join(".local").join("state"));
            Ok(Paths {
                config_file: config.join("image-bridge").join("config.toml"),
                state_dir: state.join("image-bridge"),
                default_bin_dir: home.join(".local").join("bin"),
            })
        }
    }

    pub fn receipt(&self) -> PathBuf {
        self.state_dir.join("install.json")
    }
}
