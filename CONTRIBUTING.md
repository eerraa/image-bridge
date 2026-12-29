# Contributing

This file is for people and agents who change the source code. To install the program, see
[INSTALL.md](INSTALL.md), or [INSTALL-AGENT.md](INSTALL-AGENT.md) if you are an agent.

## Build and test

```text
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --release --locked      the program is then in target/release
```

You need Rust 1.89 or newer and a C compiler. The tests use temporary folders, a loopback server
and fake keys. They never contact a real service and do not touch the credential store. One test
is skipped by default because it writes a fake entry to the real credential store:

```text
cargo test --locked credential_store_round_trip -- --ignored
```

Do not add tests that need a real key or a paid request.

## Layout

| Path | Contents |
| --- | --- |
| `src/run.rs` | Provider order and the decision whether a fallback may run |
| `src/openai.rs` | HTTP client and the meaning of each server response |
| `src/adapters/` | Adapter protocol, mock and Antigravity adapters |
| `src/pending.rs` | Protection against paying twice |
| `src/config.rs`, `src/secrets.rs`, `src/codex.rs` | Provider settings, API keys, the connection of Codex |
| `src/accounts.rs` | Order and limits of several Antigravity accounts |
| `src/setup.rs` | First-time setup: finds connections and accounts, saves the choices |
| `src/images.rs` | File types, saving without overwriting |
| `src/install.rs`, `src/doctor.rs` | Installation, removal, diagnostics |
| `skills/image-bridge/` | The skill. It is embedded in the program at build time |
| `tests/cli.rs` | Tests of the built program |

## Who each document is for

| File | Reader |
| --- | --- |
| `README.md`, `README.ko.md` | People: what it does, how to start, what was tested. Keep both in step |
| `INSTALL.md`, `INSTALL.ko.md` | People: installing by hand, accounts, servers, removal. Keep both in step |
| `INSTALL-AGENT.md` | Agents that install, set up, update or remove the program |
| `AGENTS.md`, `CLAUDE.md` | Agents that change this repository |
| `skills/image-bridge/` | Agents that use the installed program |
| `docs/adapters.md` | Developers who connect another image tool |
| `docs/cliproxyapi.md` | People and agents who use GPT Image 2.6 through CLIProxyAPI |

`INSTALL-AGENT.md` is read from the `main` branch but installs the latest release. Do not describe
there what no release can do yet.

## Behaviour that must not change by accident

- One command sends at most one request to each provider. No automatic retries. The exception is
  `antigravity-cli`: it asks the next account, but only after a reported limit and without an image.
- Only `Outcome::Unavailable` lets the next provider run. Use it only if it is proven that nothing
  was processed. If in doubt, use `Uncertain`.
- A refusal ends the run.
- Fallbacks are disabled until the user enables them.
- Keys never appear in arguments, output, the settings file or the environment of an adapter.
- The installer deletes only files it created.

A new preset needs a link to the provider's documentation, or it must be labelled experimental.

## Release

GitHub builds only for a version tag and for pull requests. Changes to documents on `main` need no build.
`INSTALL-AGENT.md` applies at once; the installed skill changes with the next release, because it is part
of the program.

1. Set the version in `Cargo.toml`, run `cargo build`, and update `CHANGELOG.md`.
2. Check locally: `bash scripts/package.sh`, then `bash scripts/smoke.sh dist/<archive>`.
3. Push a tag `v<version>`. The release workflow builds and checks every platform and creates a
   **draft** release with `SHA256SUMS`.
4. Review the draft, replace the generated notes with the section from `CHANGELOG.md`, and publish it.
5. Follow step 1 of `INSTALL-AGENT.md` once to see that the published files work.
