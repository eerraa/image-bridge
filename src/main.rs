//! Command-line entry point.

mod accounts;
mod adapters;
mod codex;
mod config;
mod doctor;
mod guidance;
mod images;
mod install;
mod openai;
mod paths;
mod pending;
mod request;
mod run;
mod secrets;
mod setup;
mod util;

use accounts::{Account, State};
use clap::{Args, Parser, Subcommand};
use config::{Config, Preset, Provider, ProviderKind};
use images::{Format, Image, Target};
use paths::Paths;
use request::{Background, Input, Operation, Request};
use serde_json::{Value, json};
use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use util::{Output, Res, file_error, usage};

#[derive(Parser)]
#[command(name = "image-bridge", version, about, max_term_width = 100)]
struct Cli {
    /// Print one JSON object to standard output
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Choose where images come from. Asks in a terminal; otherwise shows what was found. Options
    /// that are left out keep their setting
    Setup {
        /// Where GPT images come from: codex (its server and key), openai, or a server address
        #[arg(long)]
        gpt: Option<String>,
        /// GPT Image model, if the server does not offer the default under its usual name
        #[arg(long)]
        model: Option<String>,
        /// Antigravity accounts for the fallback: names from the list, all, or none
        #[arg(long, value_delimiter = ',')]
        antigravity: Vec<String>,
        #[arg(long, default_value = "agy", hide = true)]
        agy: String,
    },
    /// Create images from a prompt
    Generate(ImageArgs),
    /// Change or combine existing images
    Edit {
        /// Input image (PNG, JPEG or WebP); repeat for several
        #[arg(long = "image", required = true)]
        images: Vec<PathBuf>,
        /// PNG whose transparent areas mark what to change in the first image
        #[arg(long)]
        mask: Option<PathBuf>,
        #[command(flatten)]
        args: ImageArgs,
    },
    /// Save images made by another tool, with the same checks and overwrite protection
    Import {
        /// Image file; repeat for several
        #[arg(long, required = true)]
        from: Vec<PathBuf>,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        overwrite: bool,
    },
    /// List and change the providers and their order
    #[command(subcommand)]
    Provider(ProviderCmd),
    /// Manage API keys in the operating system's credential store
    #[command(subcommand)]
    Key(KeyCmd),
    /// Manage several Antigravity accounts for the antigravity-cli preset
    #[command(subcommand)]
    Account(AccountCmd),
    /// Show or clear requests whose outcome is unknown
    #[command(subcommand)]
    Pending(PendingCmd),
    /// Check the setup without generating anything; offline unless --connect is given
    Doctor {
        /// Also request the model list from each enabled server (sends the key, costs nothing)
        #[arg(long)]
        connect: bool,
    },
    /// Install or update this program and the agent skill
    Install {
        /// Agent to install the skill for; repeat for several
        #[arg(long = "agent", value_enum)]
        agents: Vec<install::Agent>,
        /// Another folder that holds skills, for agents not listed above
        #[arg(long = "skills-dir")]
        skills_dirs: Vec<PathBuf>,
        /// Folder for the program
        #[arg(long)]
        bin_dir: Option<PathBuf>,
        /// Codex's built-in image skill, which Codex would otherwise prefer. With --agent codex, the
        /// default is off
        #[arg(long, value_enum)]
        codex_imagegen: Option<install::CodexImagegen>,
        /// Replace files that were changed after installation
        #[arg(long)]
        force: bool,
        /// Show what would happen
        #[arg(long)]
        dry_run: bool,
    },
    /// Remove the program and the skill
    Uninstall {
        /// Also remove the configuration, stored keys, sign-ins made with `account login` and
        /// pending records
        #[arg(long)]
        purge: bool,
        /// Remove skill files that were changed after installation
        #[arg(long)]
        force: bool,
        /// Show what would happen
        #[arg(long)]
        dry_run: bool,
    },
    /// Built-in adapters, started by command providers
    #[command(subcommand, hide = true)]
    Adapter(AdapterCmd),
}

#[derive(Args)]
struct ImageArgs {
    /// Prompt text
    #[arg(
        long,
        conflicts_with = "prompt_file",
        required_unless_present = "prompt_file"
    )]
    prompt: Option<String>,
    /// UTF-8 file with the prompt, or - for standard input
    #[arg(long)]
    prompt_file: Option<PathBuf>,
    /// Output file (.png, .jpg or .webp); with --count N the files are named NAME-1 to NAME-N
    #[arg(long)]
    out: PathBuf,
    /// auto or WIDTHxHEIGHT
    #[arg(long)]
    size: Option<String>,
    /// low, medium, high, xhigh, max or auto, depending on the model
    #[arg(long)]
    quality: Option<String>,
    #[arg(long, value_enum)]
    background: Option<Background>,
    #[arg(long, value_enum)]
    format: Option<Format>,
    /// 0-100, for JPEG and WebP
    #[arg(long, value_parser = clap::value_parser!(u8).range(0..=100))]
    compression: Option<u8>,
    /// Number of images; each one is billed
    #[arg(long, default_value_t = 1)]
    count: u32,
    /// Use only this provider
    #[arg(long, conflicts_with = "skip")]
    provider: Option<String>,
    /// Leave out a provider; repeat for several
    #[arg(long)]
    skip: Vec<String>,
    /// Use only the first provider
    #[arg(long)]
    no_fallback: bool,
    /// Model for this run; uses only the first provider
    #[arg(long)]
    model: Option<String>,
    /// Replace existing output files
    #[arg(long)]
    overwrite: bool,
    /// Send even if an identical request has an unknown outcome; may be billed twice
    #[arg(long)]
    allow_duplicate: bool,
    /// Check everything and show the plan without sending
    #[arg(long)]
    dry_run: bool,
}

#[derive(Args, Default)]
struct ProviderFields {
    /// API base URL, usually ending in /v1; https, or http on this device only
    #[arg(long)]
    base_url: Option<String>,
    #[arg(long)]
    model: Option<String>,
    /// Name of the environment variable that holds the key for this server
    #[arg(long)]
    api_key_env: Option<String>,
    /// Send no key, for local servers without authentication
    #[arg(long, conflicts_with_all = ["api_key_env", "auth"])]
    no_auth: bool,
    /// Use a key again after --no-auth
    #[arg(long)]
    auth: bool,
    /// Use the server and key that Codex is set up for, as they are at the time of each request
    #[arg(long, conflicts_with_all = ["base_url", "api_key_env", "no_auth", "auth"])]
    codex: bool,
    #[arg(long)]
    timeout_secs: Option<u64>,
    /// Environment variable a command provider may see; repeat for several
    #[arg(long)]
    pass_env: Vec<String>,
    /// What the calling agent should do, for handoff providers
    #[arg(long)]
    instructions: Option<String>,
    /// Program and arguments of a command provider, after --
    #[arg(last = true)]
    command: Vec<String>,
}

#[derive(Subcommand)]
enum ProviderCmd {
    List,
    /// Add a provider at the end of the list, disabled unless --enable is given
    Add {
        id: String,
        #[arg(
            long,
            value_enum,
            conflicts_with = "kind",
            required_unless_present = "kind"
        )]
        preset: Option<Preset>,
        #[arg(long, value_enum)]
        kind: Option<ProviderKind>,
        /// Enable it now: it may receive prompts and input images when earlier providers fail
        #[arg(long)]
        enable: bool,
        #[command(flatten)]
        fields: ProviderFields,
    },
    /// Change settings of a provider
    Set {
        id: String,
        #[command(flatten)]
        fields: ProviderFields,
    },
    /// Remove a provider; a stored key stays until `key delete`
    Remove {
        id: String,
    },
    Enable {
        id: String,
    },
    Disable {
        id: String,
    },
    /// Move a provider to a position; 1 is tried first
    Move {
        id: String,
        position: usize,
    },
}

#[derive(Subcommand)]
enum KeyCmd {
    /// Store a key for a provider's server, typed at a hidden prompt
    Set {
        #[arg(long, default_value = "gpt")]
        provider: String,
        /// Read the key from standard input instead
        #[arg(long)]
        stdin: bool,
    },
    /// Show where the key comes from, never the key itself
    Status {
        #[arg(long, default_value = "gpt")]
        provider: String,
    },
    /// Delete the stored key
    Delete {
        #[arg(long, default_value = "gpt")]
        provider: String,
    },
}

#[derive(Subcommand)]
enum AccountCmd {
    /// Show the accounts
    List,
    /// Ask agy what each account has left and show which one goes first; free
    Check {
        #[arg(long, default_value = "agy", hide = true)]
        agy: String,
    },
    /// Add an account
    Add {
        id: String,
        /// The account that agy itself is signed in with
        #[arg(long)]
        current: bool,
        /// A data folder of agy (--gemini_dir) that is already signed in
        #[arg(long, conflicts_with = "current")]
        folder: Option<PathBuf>,
        /// Subfolder with the sign-in, if it is not antigravity-cli
        #[arg(long, requires = "folder")]
        data_dir: Option<String>,
    },
    /// Sign in to an account in the browser
    Login {
        id: String,
        #[arg(long, default_value = "agy", hide = true)]
        agy: String,
    },
    /// Remove an account, and its sign-in if it was made with `account login`
    Remove { id: String },
}

#[derive(Subcommand)]
enum PendingCmd {
    List,
    /// Forget one record by id, or --all
    Clear {
        #[arg(required_unless_present = "all")]
        id: Option<String>,
        #[arg(long, conflicts_with = "id")]
        all: bool,
    },
}

#[derive(Subcommand)]
enum AdapterCmd {
    Mock {
        #[arg(long, value_enum)]
        fail: Option<adapters::mock::MockFailure>,
    },
    AntigravityCli {
        #[arg(long, default_value = "agy")]
        agy: String,
    },
}

fn main() {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(e) if e.use_stderr() && wants_json() => {
            let message = util::clean(&e.render().to_string(), &[]);
            let json = json!({ "status": "error", "kind": "usage", "message": message });
            let _ = writeln!(std::io::stdout(), "{json:#}");
            std::process::exit(util::Kind::Usage.exit_code());
        }
        Err(e) => e.exit(),
    };
    let (json, text, exit) = match dispatch(cli.command) {
        Ok(output) => (output.json, Ok(output.text), output.exit),
        Err(fail) => {
            let mut json = json!({
                "status": "error",
                "kind": fail.kind.name(),
                "message": fail.message,
            });
            if let (Value::Object(json), Value::Object(extra)) = (&mut json, fail.extra) {
                json.extend(extra);
            }
            let actions = guidance::text(&json["guidance"]);
            (json, Err(fail.message + &actions), fail.kind.exit_code())
        }
    };
    if cli.json {
        let _ = writeln!(std::io::stdout(), "{json:#}");
    } else {
        let _ = match text {
            Ok(text) if text.is_empty() => Ok(()),
            Ok(text) => writeln!(std::io::stdout(), "{text}"),
            Err(message) => writeln!(std::io::stderr(), "error: {message}"),
        };
    }
    std::process::exit(exit);
}

/// Looks for --json by hand, for command lines that could not be parsed.
fn wants_json() -> bool {
    std::env::args_os()
        .skip(1)
        .take_while(|a| a != "--")
        .any(|a| a == "--json")
}

fn dispatch(command: Cmd) -> Res<Output> {
    if let Cmd::Adapter(adapter) = command {
        let value = adapters::serve(|request| match adapter {
            AdapterCmd::Mock { fail } => adapters::mock::handle(request, fail),
            AdapterCmd::AntigravityCli { agy } => adapters::antigravity::handle(request, &agy),
        })?;
        let text = value.to_string();
        return Ok(Output::new(value, text));
    }
    let paths = Paths::resolve()?;
    match command {
        Cmd::Setup {
            gpt,
            model,
            antigravity,
            agy,
        } => {
            let ask =
                !wants_json() && std::io::stdin().is_terminal() && std::io::stderr().is_terminal();
            let choices = setup::Choices {
                gpt,
                model,
                antigravity,
            };
            setup::run(&paths, choices, ask, &agy)
        }
        Cmd::Generate(args) => image(&paths, Operation::Generate, args, &[], None),
        Cmd::Edit { images, mask, args } => {
            image(&paths, Operation::Edit, args, &images, mask.as_deref())
        }
        Cmd::Import {
            from,
            out,
            overwrite,
        } => import(&paths, &from, &out, overwrite),
        Cmd::Provider(command) => provider(&paths, command),
        Cmd::Key(command) => key(&paths, command),
        Cmd::Account(command) => account(&paths, command),
        Cmd::Pending(command) => pending_command(&paths, command),
        Cmd::Doctor { connect } => doctor::run(&paths, connect),
        Cmd::Install {
            agents,
            skills_dirs,
            bin_dir,
            codex_imagegen,
            force,
            dry_run,
        } => install::install(
            &paths,
            &install::InstallOptions {
                agents,
                skills_dirs,
                bin_dir,
                codex_imagegen,
                force,
                dry_run,
            },
        ),
        Cmd::Uninstall {
            purge,
            force,
            dry_run,
        } => install::uninstall(&paths, purge, force, dry_run),
        Cmd::Adapter(_) => Err(usage("unreachable")),
    }
}

fn read_prompt(args: &ImageArgs) -> Res<String> {
    const LIMIT: u64 = 1024 * 1024;
    let mut bytes = Vec::new();
    match (&args.prompt, &args.prompt_file) {
        (Some(prompt), _) => return Ok(prompt.clone()),
        (None, Some(path)) if path == Path::new("-") => std::io::stdin()
            .take(LIMIT)
            .read_to_end(&mut bytes)
            .map_err(|e| file_error(format!("cannot read standard input: {e}")))?,
        (None, Some(path)) => std::fs::File::open(path)
            .and_then(|f| f.take(LIMIT).read_to_end(&mut bytes))
            .map_err(|e| file_error(format!("cannot read {}: {e}", path.display())))?,
        (None, None) => return Err(usage("a prompt is required")),
    };
    String::from_utf8(bytes)
        .map(|s| s.trim_start_matches('\u{feff}').trim_end().to_string())
        .map_err(|_| usage("the prompt is not valid UTF-8"))
}

fn image(
    paths: &Paths,
    operation: Operation,
    args: ImageArgs,
    images: &[PathBuf],
    mask: Option<&Path>,
) -> Res<Output> {
    if images.len() > request::MAX_INPUTS {
        return Err(usage("at most 16 input images are supported"));
    }
    let load = |path: &Path| -> Res<Input> {
        Ok(Input {
            image: Image::read(path)?,
            path: std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()),
        })
    };
    let request = Request {
        operation,
        prompt: read_prompt(&args)?,
        size: args.size,
        quality: args.quality,
        background: args.background,
        compression: args.compression,
        count: args.count,
        inputs: images.iter().map(|p| load(p)).collect::<Res<_>>()?,
        mask: mask.map(load).transpose()?,
        // An out-of-range count is reported by `Request::validate`.
        target: Target::plan(
            &args.out,
            args.format,
            args.count.clamp(1, images::MAX_COUNT),
            args.overwrite,
        )?,
    };
    run::execute(
        paths,
        &request,
        &run::Options {
            provider: args.provider,
            skip: args.skip,
            no_fallback: args.no_fallback,
            model: args.model,
            allow_duplicate: args.allow_duplicate,
            dry_run: args.dry_run,
        },
    )
}

fn import(paths: &Paths, from: &[PathBuf], out: &Path, overwrite: bool) -> Res<Output> {
    let images = from
        .iter()
        .map(|p| Image::read_result(p))
        .collect::<Res<Vec<_>>>()?;
    let count = images.len() as u32;
    let target = Target::plan(out, None, count, overwrite)?;
    target.prepare()?;
    let saved = target.save(&images, count, &paths.state_dir.join("recovered"))?;
    let files: Vec<String> = saved
        .paths
        .iter()
        .map(|p| p.display().to_string())
        .collect();
    let mut text = format!("Saved:\n  {}", files.join("\n  "));
    for warning in &saved.warnings {
        text.push_str(&format!("\nwarning: {warning}"));
    }
    Ok(Output::new(
        json!({ "status": "ok", "files": files, "warnings": saved.warnings }),
        text,
    ))
}

/// Applies the given fields. Returns notes for the user.
fn apply(provider: &mut Provider, fields: ProviderFields) -> Res<Vec<String>> {
    let mut notes = Vec::new();
    if fields.codex {
        provider.codex = true;
        provider.base_url = None;
        provider.api_key_env = None;
        provider.no_auth = false;
    }
    if let Some(url) = fields.base_url {
        let new = config::parse_base_url(&url)?;
        let moved = provider
            .url()
            .map_or(true, |old| config::origin(&old) != config::origin(&new));
        provider.codex = false;
        if moved && provider.api_key_env.is_some() && fields.api_key_env.is_none() {
            provider.api_key_env = None;
            notes.push(
                "api_key_env was cleared because the server changed; set it again if the same \
                 variable is meant for the new server"
                    .into(),
            );
        }
        if moved && provider.no_auth && !fields.no_auth {
            provider.no_auth = false;
            notes.push("no_auth was cleared because the server changed".into());
        }
        if moved {
            notes.push("keys are stored per server; this server may need its own key".into());
        }
        provider.base_url = Some(new.to_string());
    }
    if fields.model.is_some() {
        provider.model = fields.model;
    }
    if fields.no_auth {
        provider.no_auth = true;
        provider.api_key_env = None;
    }
    if fields.api_key_env.is_some() {
        provider.api_key_env = fields.api_key_env;
        provider.no_auth = false;
    }
    if fields.auth {
        provider.no_auth = false;
    }
    if fields.timeout_secs.is_some() {
        provider.timeout_secs = fields.timeout_secs;
    }
    if !fields.pass_env.is_empty() {
        provider.pass_env = fields.pass_env;
    }
    if fields.instructions.is_some() {
        provider.instructions = fields.instructions;
    }
    if !fields.command.is_empty() {
        provider.command = fields.command;
    }
    Ok(notes)
}

fn provider(paths: &Paths, command: ProviderCmd) -> Res<Output> {
    let mut config = Config::load(&paths.config_file)?;
    let mut notes = Vec::new();
    let enabled_note = |p: &Provider| {
        format!(
            "'{}' is enabled: prompts and input images may now be sent to it",
            p.id
        )
    };
    match command {
        ProviderCmd::List => return Ok(provider_list(&config, Vec::new())),
        ProviderCmd::Add {
            id,
            preset,
            kind,
            enable,
            fields,
        } => {
            let mut provider = match (preset, kind) {
                (Some(preset), _) => Provider::preset(&id, preset),
                (None, Some(ProviderKind::OpenaiImages)) if fields.base_url.is_none() => {
                    return Err(usage("--kind openai-images needs --base-url"));
                }
                (None, Some(kind)) => Provider::blank(&id, kind),
                (None, None) => return Err(usage("choose --preset or --kind")),
            };
            apply(&mut provider, fields)?;
            provider.enabled = enable;
            notes.push(if enable {
                enabled_note(&provider)
            } else {
                format!("'{id}' was added but is disabled; run `image-bridge provider enable {id}`")
            });
            config.providers.push(provider);
        }
        ProviderCmd::Set { id, fields } => {
            let index = config.index(&id)?;
            notes = apply(&mut config.providers[index], fields)?;
        }
        ProviderCmd::Remove { id } => {
            let index = config.index(&id)?;
            config.providers.remove(index);
        }
        ProviderCmd::Enable { id } => {
            let index = config.index(&id)?;
            config.providers[index].enabled = true;
            notes.push(enabled_note(&config.providers[index]));
        }
        ProviderCmd::Disable { id } => {
            let index = config.index(&id)?;
            config.providers[index].enabled = false;
        }
        ProviderCmd::Move { id, position } => {
            let index = config.index(&id)?;
            if !(1..=config.providers.len()).contains(&position) {
                return Err(usage(format!(
                    "the position must be between 1 and {}",
                    config.providers.len()
                )));
            }
            let provider = config.providers.remove(index);
            config.providers.insert(position - 1, provider);
        }
    }
    config.save(&paths.config_file)?;
    Ok(provider_list(&config, notes))
}

fn provider_list(config: &Config, notes: Vec<String>) -> Output {
    let mut text = String::from("Providers in the order they are tried:");
    for (i, p) in config.providers.iter().enumerate() {
        let detail = match p.kind {
            ProviderKind::OpenaiImages if p.codex => {
                format!("{} through the connection of Codex", p.model())
            }
            ProviderKind::OpenaiImages => format!(
                "{} at {}",
                p.model(),
                p.base_url.as_deref().unwrap_or(config::OPENAI_BASE_URL)
            ),
            ProviderKind::Command => p.command.join(" "),
            ProviderKind::Handoff => "handoff to the calling agent".into(),
        };
        let state = if p.enabled { "enabled" } else { "disabled" };
        text.push_str(&format!("\n  {}. {} ({state}) {detail}", i + 1, p.id));
    }
    for note in &notes {
        text.push_str(&format!("\nnote: {note}"));
    }
    Output::new(
        json!({ "status": "ok", "providers": config.providers, "notes": notes }),
        text,
    )
}

fn account(paths: &Paths, command: AccountCmd) -> Res<Output> {
    let mut config = Config::load(&paths.config_file)?;
    let index = |config: &Config, id: &str| {
        config
            .accounts
            .iter()
            .position(|a| a.id == id)
            .ok_or_else(|| usage(format!("there is no account '{}'", id.escape_debug())))
    };
    let program = |agy: &str| {
        accounts::find_agy(agy).ok_or_else(|| usage("the Antigravity CLI (agy) was not found"))
    };
    let mut note = String::new();
    match command {
        AccountCmd::List => {}
        AccountCmd::Check { agy } => return account_check(paths, &config, &program(&agy)?),
        AccountCmd::Add {
            id,
            current,
            folder,
            data_dir,
        } => {
            let own = folder.is_none() && !current;
            let folder = match folder {
                Some(folder) if !folder.is_dir() => {
                    return Err(usage(format!("{} is not a folder", folder.display())));
                }
                Some(folder) => Some(
                    std::path::absolute(&folder)
                        .map_err(|e| usage(format!("cannot resolve {}: {e}", folder.display())))?,
                ),
                None => own.then(|| accounts::own_folder(paths, &id)),
            };
            if own {
                note = format!("sign in with `image-bridge account login {id}`");
            }
            config.accounts.push(Account {
                id,
                folder,
                data_dir,
            });
            config.save(&paths.config_file)?;
        }
        AccountCmd::Login { id, agy } => {
            let account = &config.accounts[index(&config, &id)?];
            if account.folder.as_deref() != Some(&*accounts::own_folder(paths, &id)) {
                return Err(usage(format!(
                    "account '{id}' is signed in elsewhere; use that program to change it"
                )));
            }
            let agy = program(&agy)?;
            let done = account
                .command(&agy)
                .arg("login")
                .status()
                .map_err(|e| usage(format!("agy did not start: {e}")))?;
            if !done.success() || accounts::check(account, &agy) == State::SignedOut {
                return Err(usage(format!("account '{id}' is not signed in")));
            }
            note = format!("'{id}' is signed in");
        }
        AccountCmd::Remove { id } => {
            let account = config.accounts.remove(index(&config, &id)?);
            let own = accounts::own_folder(paths, &id);
            if account.folder.as_ref() == Some(&own) && own.exists() {
                std::fs::remove_dir_all(&own)
                    .map_err(|e| file_error(format!("cannot remove {}: {e}", own.display())))?;
            }
            // Without a list, the adapter would use the current sign-in of agy, which nobody chose.
            if config.accounts.is_empty() {
                for provider in &mut config.providers {
                    if provider.enabled && accounts::agy_of(provider).is_some() {
                        provider.enabled = false;
                        note = format!(
                            "'{}' was turned off, because its last account was removed. To use it \
                             again, choose accounts with `image-bridge setup`",
                            provider.id
                        );
                    }
                }
            }
            config.save(&paths.config_file)?;
        }
    }
    let on = |p: &config::Provider| p.enabled && accounts::agy_of(p).is_some();
    let mut text = if config.accounts.is_empty() && config.providers.iter().any(on) {
        "No accounts: the fallback uses the account agy is signed in with.".into()
    } else if config.accounts.is_empty() {
        "No Antigravity accounts.".into()
    } else {
        "Antigravity accounts:".to_string()
    };
    for account in &config.accounts {
        let place = account.folder.as_ref().map_or_else(
            || "the account agy is signed in with".into(),
            |folder| folder.display().to_string(),
        );
        text.push_str(&format!("\n  {}: {place}", account.id));
    }
    if !note.is_empty() {
        text.push_str(&format!("\nnote: {note}"));
    }
    Ok(Output::new(
        json!({ "status": "ok", "accounts": config.accounts, "note": note }),
        text,
    ))
}

fn account_check(paths: &Paths, config: &Config, agy: &Path) -> Res<Output> {
    let mut all = config.accounts.clone();
    if all.is_empty() {
        all.push(Account::current("agy"));
    }
    let states = accounts::check_all(&all, agy);
    let (order, left_out) =
        accounts::order(&all, &states, &accounts::resting(paths), util::now_unix());
    let order: Vec<&str> = order.iter().map(|a| &*a.id).collect();
    let mut text = format!("Order now: {}", order.join(", "));
    let mut list = Vec::new();
    for (account, state) in all.iter().zip(&states) {
        let detail = match state {
            State::Ready(quota) => {
                let percent = |share: f64| (share * 100.0).floor();
                list.push(json!({
                    "id": account.id,
                    "weekly_percent_left": percent(quota.weekly),
                    "five_hour_percent_left": percent(quota.session),
                }));
                format!(
                    "{}% of the week and {}% of 5 hours left",
                    percent(quota.weekly),
                    percent(quota.session)
                )
            }
            State::Unknown | State::SignedOut => {
                let signed_out = *state == State::SignedOut;
                let text = if signed_out {
                    "not signed in"
                } else {
                    "could not be checked"
                };
                list.push(json!({ "id": account.id, "problem": text }));
                text.into()
            }
        };
        text.push_str(&format!("\n  {}: {detail}", account.id));
    }
    for reason in &left_out {
        text.push_str(&format!("\nleft out: {reason}"));
    }
    Ok(Output::new(
        json!({ "status": "ok", "order": order, "accounts": list, "left_out": left_out }),
        text,
    ))
}

fn key(paths: &Paths, command: KeyCmd) -> Res<Output> {
    let config = Config::load(&paths.config_file)?;
    let find = |id: &str| -> Res<Provider> {
        let provider = config.providers[config.index(id)?].clone();
        if provider.kind != ProviderKind::OpenaiImages {
            return Err(usage(format!(
                "provider '{id}' does not use a key from image-bridge"
            )));
        }
        // Says so if the key comes from Codex.
        provider.url()?;
        Ok(provider)
    };
    match command {
        KeyCmd::Set { provider, stdin } => {
            let provider = find(&provider)?;
            let server = config::origin(&provider.url()?);
            let value = if stdin {
                let mut text = String::new();
                std::io::stdin()
                    .take(10_000)
                    .read_to_string(&mut text)
                    .map_err(|e| file_error(format!("cannot read standard input: {e}")))?;
                text
            } else if std::io::stdin().is_terminal() {
                rpassword::prompt_password(format!("API key for {server} (hidden): "))
                    .map_err(|e| file_error(format!("cannot read the key: {e}")))?
            } else {
                return Err(usage(
                    "no terminal for the hidden prompt; the user should run this in their own \
                     terminal",
                ));
            };
            secrets::store(&provider, &value)?;
            Ok(Output::new(
                json!({ "status": "ok", "server": server }),
                format!("Key saved for {server}."),
            ))
        }
        KeyCmd::Status { provider } => {
            let provider = find(&provider)?;
            let server = config::origin(&provider.url()?);
            let source = secrets::lookup(&provider)?.map(|k| k.source);
            Ok(Output::new(
                json!({ "status": "ok", "server": server, "found": source.is_some(), "source": source }),
                match source {
                    Some(source) => format!("{server}: key found in {source}"),
                    None => format!("{server}: no key"),
                },
            ))
        }
        KeyCmd::Delete { provider } => {
            let provider = find(&provider)?;
            let server = config::origin(&provider.url()?);
            let deleted = secrets::delete(&provider)?;
            Ok(Output::new(
                json!({ "status": "ok", "server": server, "deleted": deleted }),
                if deleted {
                    format!("Stored key for {server} deleted.")
                } else {
                    format!("There was no stored key for {server}.")
                },
            ))
        }
    }
}

fn pending_command(paths: &Paths, command: PendingCmd) -> Res<Output> {
    match command {
        PendingCmd::List => {
            let records: Vec<Value> = pending::list(&paths.state_dir)
                .into_iter()
                .map(|(path, record)| match record {
                    Some(record) => json!(record),
                    None => json!({ "damaged": path }),
                })
                .collect();
            let text = if records.is_empty() {
                "No requests with an unknown outcome.".to_string()
            } else {
                records.iter().map(|r| format!("{r}\n")).collect()
            };
            Ok(Output::new(
                json!({ "status": "ok", "pending": records }),
                text.trim_end().to_string(),
            ))
        }
        PendingCmd::Clear { id, .. } => {
            let removed = pending::clear(&paths.state_dir, id.as_deref())?;
            if removed == 0 && id.is_some() {
                return Err(usage("there is no pending record with this id"));
            }
            Ok(Output::new(
                json!({ "status": "ok", "removed": removed }),
                format!("Removed {removed} record(s)."),
            ))
        }
    }
}
