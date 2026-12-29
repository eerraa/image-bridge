# Security

Report vulnerabilities privately through "Report a vulnerability" on the repository's Security
tab. Please do not open a public issue, and do not include real API keys, prompts or private
paths.

## What image-bridge does with your data

- The prompt and input images go to the first enabled provider, and to the next one only if the
  earlier ones provably did not process them. Local file names are not sent to HTTP servers.
- API keys come from an environment variable or the operating system's credential store. Stored
  keys are bound to one server address. `OPENAI_API_KEY` is used only for `api.openai.com` unless
  you name it for another server.
- `install --agent codex` adds one entry to Codex's `config.toml` that turns off its `imagegen` skill, and
  `uninstall` removes that entry. Nothing else in that file is changed.
- With `--codex`, the address and key are read from Codex's `config.toml` for each request. They are
  used only together, and image-bridge does not store them.
- `setup` looks for Antigravity sign-ins. It takes the account names from the settings of T3 Code and
  Paseo and asks `agy` about each account. It does not open files with sign-ins. To notice two sign-ins of
  one person it compares hashes of the addresses in memory; addresses are not shown or stored.
- Antigravity accounts added with `account login` are signed in by `agy` itself, which keeps the
  sign-in as a file in image-bridge's state folder. image-bridge does not read it.
- Redirects are not followed. Plain `http` is limited to loopback addresses, and loopback traffic
  ignores proxy settings.
- Records of unresolved requests contain a hash, a time and a provider name, but no prompt.
- Images that could not be saved and unusable paid responses are kept in the `recovered` folder of
  the state directory until you delete them. `uninstall` leaves that folder in place.
- There is no telemetry and no automatic update.

## Limits

- Adapter programs run with your user account. Only add programs you trust.
- `antigravity-cli` passes the prompt as a command-line argument, which other programs of the same
  user can see while it runs.
- Programs of the same user can read keys from environment variables and, depending on the system,
  from the credential store.
- `doctor` prints local paths. Remove them before you share its output.
- Release files have checksums but are not code-signed.
