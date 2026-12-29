//! Installs this executable and the skill for each agent, and removes exactly what it
//! installed. The skill files are embedded, so the source checkout can be deleted.

use crate::codex::{self, Imagegen};
use crate::paths::{Paths, non_empty_var, user_home};
use crate::util::{Output, Res, clean, file_error, new_id, sha256_hex, usage};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const SKILL: &str = "image-bridge";
const MANIFEST: &str = ".image-bridge-manifest.json";
const COMMAND_MARK: &str = "<!-- image-bridge:installed-command -->";

const FILES: &[(&str, &str)] = &[
    ("SKILL.md", include_str!("../skills/image-bridge/SKILL.md")),
    (
        "references/providers.md",
        include_str!("../skills/image-bridge/references/providers.md"),
    ),
    (
        "references/results.md",
        include_str!("../skills/image-bridge/references/results.md"),
    ),
    (
        "agents/openai.yaml",
        include_str!("../skills/image-bridge/agents/openai.yaml"),
    ),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Agent {
    /// ~/.agents/skills
    Codex,
    /// ~/.claude/skills, or $CLAUDE_CONFIG_DIR/skills
    Claude,
    /// ~/.agents/skills, shared with Codex
    Pi,
    /// ~/.gemini/config/skills
    Antigravity,
}

impl Agent {
    fn skills_dir(self) -> Res<PathBuf> {
        Ok(match self {
            // Pi reads this folder too. One shared copy avoids a duplicate-name warning.
            Agent::Codex | Agent::Pi => user_home()?.join(".agents").join("skills"),
            // The one global folder that the app, the CLI and the IDE all read.
            Agent::Antigravity => user_home()?.join(".gemini").join("config").join("skills"),
            Agent::Claude => match non_empty_var("CLAUDE_CONFIG_DIR").filter(|p| p.is_absolute()) {
                Some(dir) => dir.join("skills"),
                None => user_home()?.join(".claude").join("skills"),
            },
        })
    }
}

/// The agents on this device, as far as their folder or program shows, and whether they have the skill.
pub fn agents(paths: &Paths) -> Res<Vec<Value>> {
    let home = user_home()?;
    let gemini = home.join(".gemini");
    let installed = Receipt::load(paths).ok().flatten().unwrap_or_default();
    let mut list = Vec::new();
    for (agent, name, folders) in [
        (Agent::Codex, "codex", vec![crate::codex::home()?]),
        (
            Agent::Claude,
            "claude",
            Agent::Claude
                .skills_dir()?
                .parent()
                .map(PathBuf::from)
                .into_iter()
                .collect(),
        ),
        (
            Agent::Antigravity,
            "antigravity",
            // Gemini CLI uses the folder above these.
            ["antigravity", "antigravity-cli", "config"]
                .map(|name| gemini.join(name))
                .to_vec(),
        ),
        (Agent::Pi, "pi", vec![home.join(".pi")]),
    ] {
        let program = match agent {
            Agent::Antigravity => crate::accounts::find_agy("agy"),
            _ => crate::adapters::resolve_program(name),
        };
        let folder = folders.into_iter().find(|folder| folder.is_dir());
        if let Some(seen) = program.or(folder) {
            let skill = agent.skills_dir()?.join("image-bridge");
            list.push(json!({
                "name": name,
                "seen": seen.display().to_string(),
                "has_skill": installed.skills.contains(&skill),
            }));
        }
    }
    Ok(list)
}

/// What happens to the built-in image skill of Codex.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum CodexImagegen {
    /// Turn it off in Codex's config.toml until image-bridge is uninstalled
    Off,
    /// Leave it on
    Keep,
}

/// What was installed on this device. Lives in the state directory.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Receipt {
    pub version: String,
    pub binary: PathBuf,
    /// Digests of the program. Two while an update is under way.
    #[serde(default)]
    pub binary_sha256: Vec<String>,
    pub skills: Vec<PathBuf>,
    /// The Codex settings in which `imagegen` was turned off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imagegen_off_in: Option<PathBuf>,
    /// The user wants to keep `imagegen`.
    #[serde(default)]
    pub keep_imagegen: bool,
}

/// Lives next to the installed skill and proves ownership of the folder.
#[derive(Debug, Serialize, Deserialize)]
struct Manifest {
    version: String,
    files: BTreeMap<String, String>,
}

impl Receipt {
    /// Whether the file at the program's path is the one that was installed.
    pub fn owns_binary(&self) -> bool {
        std::fs::read(&self.binary)
            .is_ok_and(|bytes| self.binary_sha256.contains(&sha256_hex(&bytes)))
    }

    fn save(&self, paths: &Paths) -> Res<()> {
        let bytes = serde_json::to_vec_pretty(self).unwrap_or_default();
        crate::config::write_atomic(&paths.receipt(), &bytes)
    }

    pub fn load(paths: &Paths) -> Res<Option<Receipt>> {
        let path = paths.receipt();
        match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map(Some)
                .map_err(|e| file_error(format!("{} is damaged: {e}", path.display()))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(file_error(format!("cannot read {}: {e}", path.display()))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkillState {
    Missing,
    /// Installed by image-bridge and unchanged.
    Ours {
        version: String,
    },
    /// Installed by image-bridge; some files are gone, the others are unchanged.
    Incomplete(Vec<String>),
    /// Installed by image-bridge, then edited.
    Modified(Vec<String>),
    /// Not created by the installer.
    Foreign,
}

pub fn inspect(dir: &Path) -> SkillState {
    let Ok(meta) = dir.symlink_metadata() else {
        return SkillState::Missing;
    };
    if !meta.is_dir() {
        return SkillState::Foreign;
    }
    let manifest: Option<Manifest> = std::fs::read(dir.join(MANIFEST))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok());
    let Some(manifest) = manifest else {
        return SkillState::Foreign;
    };
    if manifest.files.keys().any(|name| !safe_relative(name)) {
        return SkillState::Foreign;
    }
    let changed: Vec<String> = manifest
        .files
        .iter()
        .filter(|(name, hash)| {
            std::fs::read(dir.join(name)).is_ok_and(|bytes| sha256_hex(&bytes) != **hash)
        })
        .map(|(name, _)| name.clone())
        .collect();
    let missing: Vec<String> = manifest
        .files
        .keys()
        .filter(|name| !dir.join(name).is_file())
        .cloned()
        .collect();
    if changed.is_empty() && !missing.is_empty() {
        SkillState::Incomplete(missing)
    } else if changed.is_empty() {
        SkillState::Ours {
            version: clean(&manifest.version, &[]),
        }
    } else {
        SkillState::Modified(changed)
    }
}

/// Manifest names are used for deletion, so they may only point inside the skill folder.
fn safe_relative(name: &str) -> bool {
    !name.is_empty()
        && Path::new(name)
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
}

pub struct InstallOptions {
    pub agents: Vec<Agent>,
    pub skills_dirs: Vec<PathBuf>,
    pub bin_dir: Option<PathBuf>,
    pub codex_imagegen: Option<CodexImagegen>,
    pub force: bool,
    pub dry_run: bool,
}

pub fn install(paths: &Paths, options: &InstallOptions) -> Res<Output> {
    let previous = Receipt::load(paths)?;
    let mut skills: Vec<PathBuf> = Vec::new();
    for agent in &options.agents {
        skills.push(agent.skills_dir()?.join(SKILL));
    }
    for dir in &options.skills_dirs {
        let dir = std::path::absolute(dir)
            .map_err(|e| usage(format!("cannot resolve {}: {e}", dir.display())))?;
        skills.push(dir.join(SKILL));
    }
    if let Some(previous) = &previous {
        // Updating refreshes every earlier target, so no copy is left on an old version.
        skills.extend(previous.skills.iter().cloned());
    }
    skills.sort();
    skills.dedup();
    if skills.is_empty() {
        return Err(usage(
            "choose at least one target: --agent codex, --agent claude, --agent antigravity, \
             --agent pi or --skills-dir <folder>",
        ));
    }
    let bin_dir = match (&options.bin_dir, &previous) {
        (Some(dir), _) => std::path::absolute(dir)
            .map_err(|e| usage(format!("cannot resolve {}: {e}", dir.display())))?,
        (None, Some(previous)) => previous
            .binary
            .parent()
            .map_or_else(|| paths.default_bin_dir.clone(), Path::to_path_buf),
        (None, None) => paths.default_bin_dir.clone(),
    };
    let binary = bin_dir.join(format!("image-bridge{}", std::env::consts::EXE_SUFFIX));

    // Check every target before changing anything.
    for dir in &skills {
        match inspect(dir) {
            SkillState::Foreign => {
                return Err(usage(format!(
                    "{} exists but was not created by this installer; move it away first",
                    dir.display()
                )));
            }
            SkillState::Modified(files) if !options.force => {
                return Err(usage(format!(
                    "{} has local changes ({}); keep a copy, then pass --force to replace them",
                    dir.display(),
                    files.join(", ")
                )));
            }
            _ => {}
        }
    }
    let ours = previous
        .as_ref()
        .is_some_and(|p| same_file(&p.binary, &binary) && p.owns_binary());
    if binary.symlink_metadata().is_ok() && !ours && !options.force {
        return Err(usage(format!(
            "{} exists but does not match the install record; pass --force to replace it",
            binary.display()
        )));
    }

    let show = |p: &Path| p.display().to_string();
    let targets: Vec<String> = skills.iter().map(|p| show(p)).collect();
    let mut result = json!({
        "status": if options.dry_run { "dry_run" } else { "ok" },
        "version": env!("CARGO_PKG_VERSION"),
        "previous_version": previous.as_ref().map(|p| p.version.clone()),
        "binary": show(&binary),
        "skills": targets,
    });
    let verb = if options.dry_run {
        "Would install"
    } else {
        "Installed"
    };
    let mut text = format!(
        "{verb} image-bridge {}\n  program: {}\n  skill:   {}",
        env!("CARGO_PKG_VERSION"),
        binary.display(),
        targets.join("\n           ")
    );
    if options.dry_run {
        let (_, _, state, note) = imagegen(options, previous.as_ref());
        result["codex_imagegen"] = json!(state);
        text.push_str(&note);
        return Ok(Output::new(result, text));
    }

    // Written first and listing old and new targets, so that an interrupted install can
    // still be repeated or uninstalled.
    let own = std::env::current_exe()
        .and_then(std::fs::read)
        .map(|bytes| sha256_hex(&bytes))
        .map_err(|e| file_error(format!("cannot read this program: {e}")))?;
    let mut receipt = Receipt {
        version: env!("CARGO_PKG_VERSION").into(),
        binary: binary.clone(),
        binary_sha256: previous
            .iter()
            .flat_map(|p| p.binary_sha256.iter().cloned())
            .chain([own.clone()])
            .collect(),
        skills: skills.clone(),
        imagegen_off_in: previous.as_ref().and_then(|p| p.imagegen_off_in.clone()),
        keep_imagegen: previous.as_ref().is_some_and(|p| p.keep_imagegen),
    };
    receipt.save(paths)?;
    copy_binary(&binary)?;
    for dir in &skills {
        write_skill(dir, &binary)?;
    }
    let (off_in, keep, state, note) = imagegen(options, previous.as_ref());
    (receipt.imagegen_off_in, receipt.keep_imagegen) = (off_in, keep);
    receipt.save(paths)?;
    result["codex_imagegen"] = json!(state);
    text.push_str(&note);
    if let Some(old) = previous.filter(|p| !same_file(&p.binary, &binary) && p.owns_binary()) {
        remove_binary(&old.binary)?;
    }
    receipt.binary_sha256 = vec![own];
    receipt.save(paths)?;
    let on_path = std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|dir| dir == bin_dir));
    result["on_path"] = json!(on_path);
    let shown = binary.display();
    let setup = if cfg!(windows) {
        format!("& \"{shown}\" setup")
    } else {
        format!("\"{shown}\" setup")
    };
    text.push_str(&format!(
        "\nTo choose where images come from: {setup}\nThe skill refers to the program by its full \
         path."
    ));
    if !on_path {
        text.push_str(&format!(
            " To type `image-bridge` yourself, add {} to PATH.",
            bin_dir.display()
        ));
    }
    Ok(Output::new(result, text))
}

/// Turns Codex's own image skill off or on again. Returns what to record, a word for the result
/// and a line for the reader. A problem here does not stop the installation.
fn imagegen(
    options: &InstallOptions,
    previous: Option<&Receipt>,
) -> (Option<PathBuf>, bool, &'static str, String) {
    let recorded = previous.and_then(|p| p.imagegen_off_in.clone());
    let kept = previous.is_some_and(|p| p.keep_imagegen);
    let dry_run = options.dry_run;
    let by_hand = "To do it by hand, see https://github.com/eerraa/image-bridge/blob/main/INSTALL.md#good-to-know";
    if options.codex_imagegen == Some(CodexImagegen::Keep) {
        return match recorded
            .as_ref()
            .map(|p| codex::restore_imagegen(p, dry_run))
        {
            Some(Err(e)) => (
                recorded,
                true,
                "failed",
                format!("\nCodex's imagegen is still off: {}", e.message),
            ),
            _ => (None, true, "kept", String::new()),
        };
    }
    let asked = options.codex_imagegen == Some(CodexImagegen::Off);
    if !asked && (kept || recorded.is_some() || !options.agents.contains(&Agent::Codex)) {
        // An entry that the user has removed since then is not added again.
        return (recorded, kept, "unchanged", String::new());
    }
    match codex::turn_off_imagegen(dry_run) {
        Ok(Imagegen::TurnedOff(path)) => {
            let text = format!(
                "\nCodex: its built-in imagegen skill {} off in {}, because Codex would choose it \
                 instead of image-bridge. To keep it: install --codex-imagegen keep",
                if dry_run {
                    "would be turned"
                } else {
                    "was turned"
                },
                path.display()
            );
            (Some(path), false, "turned_off", text)
        }
        Ok(Imagegen::AlreadyOff) => (recorded, false, "already_off", String::new()),
        Ok(Imagegen::NoCodex) => (None, false, "no_codex", String::new()),
        Ok(Imagegen::ChosenByUser) => (
            None,
            false,
            "on_by_user",
            "\nCodex: its settings turn imagegen on explicitly, so it was left on. Codex may \
             choose it instead of image-bridge"
                .into(),
        ),
        Err(e) => (
            recorded,
            false,
            "failed",
            format!(
                "\nCodex: imagegen could not be turned off: {}. {by_hand}",
                e.message
            ),
        ),
    }
}

/// Also true for two spellings of one path, such as different case on Windows or a link.
fn same_file(a: &Path, b: &Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

fn copy_binary(target: &Path) -> Res<()> {
    let source = std::env::current_exe()
        .map_err(|e| file_error(format!("cannot locate this program: {e}")))?;
    if same_file(&source, target) {
        return Ok(());
    }
    let fail = |e: std::io::Error| file_error(format!("cannot write {}: {e}", target.display()));
    let dir = target
        .parent()
        .ok_or_else(|| usage("the program folder is not valid"))?;
    std::fs::create_dir_all(dir).map_err(fail)?;
    let fresh = dir.join(format!(".image-bridge-{}.new", new_id()));
    // `copy` keeps the executable permission bits.
    std::fs::copy(&source, &fresh).map_err(fail)?;
    if target.symlink_metadata().is_ok() {
        remove_binary(target)?;
    }
    std::fs::rename(&fresh, target).map_err(|e| {
        let _ = std::fs::remove_file(&fresh);
        fail(e)
    })
}

/// Deletes a program file. Windows cannot delete a running program but can move it, so
/// it goes to the temporary folder in that case. Returns the leftover, if any.
fn remove_binary(path: &Path) -> Res<Option<PathBuf>> {
    match std::fs::remove_file(path) {
        Ok(()) => return Ok(None),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) if !cfg!(windows) => {
            return Err(file_error(format!("cannot remove {}: {e}", path.display())));
        }
        Err(_) => {}
    }
    let name = format!("image-bridge-{}.old", new_id());
    let beside = path.with_file_name(&name);
    for parked in [std::env::temp_dir().join(&name), beside] {
        if std::fs::rename(path, &parked).is_ok() {
            return Ok(Some(parked));
        }
    }
    Err(file_error(format!(
        "{} is in use and could not be moved; close programs that use it",
        path.display()
    )))
}

fn render(name: &str, text: &str, binary: &Path) -> String {
    if name != "SKILL.md" {
        return text.to_string();
    }
    let line = format!(
        "On this device the program is installed at:\n\n```text\n{}\n```",
        binary.display()
    );
    text.replace(COMMAND_MARK, &line)
}

fn write_skill(dir: &Path, binary: &Path) -> Res<()> {
    if inspect(dir) != SkillState::Missing {
        remove_skill(dir)?;
    }
    let mut files = BTreeMap::new();
    let rendered: Vec<(&str, String)> = FILES
        .iter()
        .map(|(name, text)| (*name, render(name, text, binary)))
        .collect();
    for (name, text) in &rendered {
        files.insert(name.to_string(), sha256_hex(text.as_bytes()));
    }
    let manifest = Manifest {
        version: env!("CARGO_PKG_VERSION").into(),
        files,
    };
    // The manifest goes first: a partial folder is then still recognized as ours.
    let bytes = serde_json::to_vec_pretty(&manifest).unwrap_or_default();
    crate::config::write_atomic(&dir.join(MANIFEST), &bytes)?;
    for (name, text) in &rendered {
        crate::config::write_atomic(&dir.join(name), text.as_bytes())?;
    }
    Ok(())
}

/// Removes only files named in the manifest. Files the user added stay.
fn remove_skill(dir: &Path) -> Res<()> {
    let manifest: Manifest = std::fs::read(dir.join(MANIFEST))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .ok_or_else(|| file_error(format!("{} has no install manifest", dir.display())))?;
    for name in manifest.files.keys().filter(|n| safe_relative(n)) {
        match std::fs::remove_file(dir.join(name)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(file_error(format!(
                    "cannot remove {}: {e}",
                    dir.join(name).display()
                )));
            }
            _ => {}
        }
    }
    let _ = std::fs::remove_file(dir.join(MANIFEST));
    for sub in ["references", "agents", ""] {
        // Fails on purpose when something else is inside.
        let _ = std::fs::remove_dir(dir.join(sub));
    }
    Ok(())
}

pub fn uninstall(paths: &Paths, purge: bool, force: bool, dry_run: bool) -> Res<Output> {
    let receipt = Receipt::load(paths)?;
    // Read before anything is removed, because it names the servers with stored keys.
    let config = if purge {
        Some(crate::config::Config::load(&paths.config_file).map_err(|e| {
            usage(format!(
                "{}. Nothing was removed. Repair or delete that file, or uninstall without --purge",
                e.message
            ))
        })?)
    } else {
        None
    };
    if receipt.is_none() && !purge {
        return Err(usage(format!(
            "no install record at {}",
            paths.receipt().display()
        )));
    }
    let mut removed: Vec<String> = Vec::new();
    let mut kept: Vec<Value> = Vec::new();
    let receipt = receipt.unwrap_or_default();
    let mut remaining = Vec::new();
    for dir in &receipt.skills {
        let reason = match inspect(dir) {
            SkillState::Missing => continue,
            SkillState::Ours { .. } | SkillState::Incomplete(_) => None,
            SkillState::Modified(_) if force => None,
            SkillState::Modified(files) => Some(format!("local changes in {}", files.join(", "))),
            SkillState::Foreign => Some("not created by this installer".into()),
        };
        let shown = dir.display().to_string();
        if let Some(reason) = reason {
            kept.push(json!({ "path": shown, "reason": reason }));
            remaining.push(dir.clone());
            continue;
        }
        if !dry_run {
            remove_skill(dir)?;
        }
        removed.push(shown);
    }
    let mut receipt = receipt;
    let shared = Agent::Codex.skills_dir()?.join(SKILL);
    if let Some(path) = receipt
        .imagegen_off_in
        .clone()
        .filter(|_| !remaining.contains(&shared))
    {
        let shown = format!("the entry that turned imagegen off in {}", path.display());
        match codex::restore_imagegen(&path, dry_run) {
            Ok(true) => removed.push(shown),
            Ok(false) => kept.push(json!({
                "path": path.display().to_string(),
                "reason": "the entry for imagegen was changed or removed; if imagegen is still \
                           off, delete its [[skills.config]] entry",
            })),
            Err(e) => kept.push(json!({ "path": shown, "reason": e.message })),
        }
        receipt.imagegen_off_in = None;
    }
    let binary_dir = receipt.binary.parent().map(Path::to_path_buf);
    let mut leftover = None;
    let mut keep_receipt = false;
    if receipt.binary.symlink_metadata().is_ok() && !force && !receipt.owns_binary() {
        kept.push(json!({
            "path": receipt.binary.display().to_string(),
            "reason": "it is not the program that was installed; --force removes it",
        }));
        keep_receipt = true;
    } else if receipt.binary.symlink_metadata().is_ok() {
        if !dry_run {
            leftover = remove_binary(&receipt.binary)?;
        }
        removed.push(receipt.binary.display().to_string());
    }
    if let Some(config) = config {
        let mut keys_gone = true;
        for provider in &config.providers {
            if provider.kind == crate::config::ProviderKind::OpenaiImages && !provider.codex {
                let name = format!("stored key for provider '{}'", provider.id);
                if dry_run {
                    removed.push(format!("{name}, if there is one"));
                } else {
                    match crate::secrets::delete(provider) {
                        Ok(true) => removed.push(name),
                        Ok(false) => {}
                        Err(e) => {
                            keys_gone = false;
                            kept.push(json!({ "path": name, "reason": e.message }));
                        }
                    }
                }
            }
        }
        if !keys_gone {
            kept.push(json!({
                "path": paths.config_file.display().to_string(),
                "reason": "it names the servers whose keys could not be removed",
            }));
        }
        if !dry_run {
            crate::accounts::forget(paths);
        }
        for path in [
            paths.config_file.clone(),
            paths.state_dir.join("pending"),
            // Sign-ins made with `account login`. Folders the user named are not touched.
            crate::accounts::own_folders(paths),
        ] {
            if path.exists() && (keys_gone || path != paths.config_file) {
                if !dry_run {
                    let result = if path.is_dir() {
                        std::fs::remove_dir_all(&path)
                    } else {
                        std::fs::remove_file(&path)
                    };
                    result.map_err(|e| {
                        file_error(format!("cannot remove {}: {e}", path.display()))
                    })?;
                }
                removed.push(path.display().to_string());
            }
        }
    }
    if !dry_run {
        if remaining.is_empty() && !keep_receipt {
            let _ = std::fs::remove_file(paths.receipt());
        } else {
            let rest = Receipt {
                skills: remaining,
                ..receipt
            };
            rest.save(paths)?;
        }
        // These only succeed when the folder is empty.
        let _ = std::fs::remove_dir(paths.state_dir.join("pending"));
        let _ = std::fs::remove_dir(&paths.state_dir);
        if cfg!(windows) && binary_dir.as_deref() == Some(&*paths.default_bin_dir) {
            let _ = std::fs::remove_dir(&paths.default_bin_dir);
            if let Some(parent) = paths.default_bin_dir.parent() {
                let _ = std::fs::remove_dir(parent);
            }
        }
        if let Some(dir) = paths.config_file.parent() {
            let _ = std::fs::remove_dir(dir);
        }
    }
    let recovered = paths.state_dir.join("recovered");
    let mut text = format!(
        "{}:\n  {}",
        if dry_run { "Would remove" } else { "Removed" },
        if removed.is_empty() {
            "nothing".into()
        } else {
            removed.join("\n  ")
        }
    );
    for item in &kept {
        text.push_str(&format!(
            "\nkept {}: {}",
            item["path"].as_str().unwrap_or_default(),
            item["reason"].as_str().unwrap_or_default()
        ));
    }
    if let Some(leftover) = &leftover {
        text.push_str(&format!(
            "\nThe running program was moved to {}; it can be deleted now.",
            leftover.display()
        ));
    }
    if recovered.is_dir() {
        text.push_str(&format!(
            "\nkept recovered images in {}",
            recovered.display()
        ));
    }
    if !purge {
        text.push_str("\nConfiguration and stored keys were kept; --purge removes them too.");
    }
    Ok(Output::new(
        json!({
            "status": if dry_run { "dry_run" } else { "ok" },
            "removed": removed,
            "kept": kept,
            "leftover": leftover,
        }),
        text,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skill_is_portable_and_complete() {
        let skill = FILES[0].1;
        assert!(skill.starts_with("---\nname: image-bridge\ndescription: "));
        assert_eq!(skill.matches(COMMAND_MARK).count(), 1);
        let description = skill
            .lines()
            .find_map(|l| l.strip_prefix("description: "))
            .unwrap();
        assert!(description.len() <= 1024, "{}", description.len());
        let rendered = render("SKILL.md", skill, Path::new("/opt/x/image-bridge"));
        assert!(rendered.contains("/opt/x/image-bridge"));
        assert!(!rendered.contains(COMMAND_MARK));
        for (name, _) in &FILES[1..3] {
            assert!(skill.contains(name), "{name} is not linked from SKILL.md");
        }
    }

    #[test]
    fn manifest_names_cannot_escape() {
        assert!(safe_relative("references/a.md"));
        for bad in ["", "../a", "/a", "a/../../b"] {
            assert!(!safe_relative(bad), "{bad}");
        }
        if cfg!(windows) {
            assert!(!safe_relative(r"C:\a"));
        }
    }
}
