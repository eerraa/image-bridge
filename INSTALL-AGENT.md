# Install, set up or update image-bridge: procedure for agents

Reader: an agent whose owner asked it to install, set up, update or remove image-bridge on this computer. People follow [INSTALL.md](INSTALL.md). To generate images with an installed copy, use the installed skill. To change the source code, read [AGENTS.md](AGENTS.md).

**Read all of it.** Some web tools return a summary, and the tables that say what to tell the owner are then missing. If you did not get the commands of step 1 word for word, or the page does not end with "If something goes wrong", get the text with `curl -fsSL https://raw.githubusercontent.com/eerraa/image-bridge/main/INSTALL-AGENT.md` (`curl.exe` in Windows PowerShell). Relative links on this page start at `https://raw.githubusercontent.com/eerraa/image-bridge/main/`.

The goal is a finished setup: the owner's agents have the skill, GPT Image is connected or the owner knows what it still needs, and, if they want it, the Antigravity accounts signed in on this computer are registered as the fallback.

## Scope

- The request covers downloading the release to a temporary folder, installing the program and the skill, and saving the choices the owner makes in step 3.
- If the owner only asked you to read or judge this project, run nothing.
- Never ask for, read, print or store API keys, and never open sign-in files. The owner enters a key in their own terminal.
- Do not turn on the fallback without the owner's yes. It receives their prompts and input images.
- Do not make an image unless the owner says yes to it in step 3. Every image is billed.
- Do not change other skills, proxies, sign-ins or the agents' settings. The installer touches only its own folders, with one exception: for Codex it turns off the built-in `imagegen` skill.
- No administrator rights or `sudo`. Nothing here needs them.
- If a step fails in a way this page does not cover, stop and show the owner the message.
- Talk to the owner in their language.

## 1. Download

This gets the latest release for this device into a new temporary folder and checks it. It installs nothing.

Windows PowerShell:

```powershell
$ErrorActionPreference = 'Stop'
$cpu = if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64') { 'aarch64' } else { 'x86_64' }
$name = "image-bridge-$cpu-pc-windows-msvc"
$from = 'https://github.com/eerraa/image-bridge/releases/latest/download'
$tmp = Join-Path ([IO.Path]::GetTempPath()) "image-bridge-$([guid]::NewGuid().ToString('N'))"
New-Item -ItemType Directory -Path $tmp | Out-Null
foreach ($file in "$name.zip", 'SHA256SUMS') {
  curl.exe -fsSL --retry 3 -o "$tmp\$file" "$from/$file"
  if ($LASTEXITCODE) { throw "Download failed: $file" }
}
$expected = (Select-String -LiteralPath "$tmp\SHA256SUMS" -SimpleMatch "$name.zip").Line.Split(' ')[0]
if ((Get-FileHash -LiteralPath "$tmp\$name.zip" -Algorithm SHA256).Hash -ne $expected) { throw 'Checksum differs' }
Expand-Archive -LiteralPath "$tmp\$name.zip" -DestinationPath $tmp
& "$tmp\$name\image-bridge.exe" --version
"program: $tmp\$name\image-bridge.exe"
```

macOS or Linux:

```sh
(
  set -eu
  cpu=$(uname -m); [ "$cpu" != arm64 ] || cpu=aarch64
  case $(uname -s) in Darwin) os=apple-darwin ;; *) os=unknown-linux-gnu ;; esac
  name=image-bridge-$cpu-$os
  from=https://github.com/eerraa/image-bridge/releases/latest/download
  tmp=$(mktemp -d)
  cd "$tmp"
  for file in "$name.tar.gz" SHA256SUMS; do curl -fsSL --retry 3 -o "$file" "$from/$file"; done
  grep "$name.tar.gz" SHA256SUMS > expected
  if command -v sha256sum >/dev/null; then sha256sum -c expected; else shasum -a 256 -c expected; fi
  tar -xzf "$name.tar.gz"
  "./$name/image-bridge" --version
  echo "program: $tmp/$name/image-bridge"
)
```

Below, `PROGRAM` is the path in the last line. PowerShell needs `&` in front of a quoted path.

If the checksum differs, delete the folder, stop and tell the owner. If there is no file for this device (this version has none for Macs with Apple silicon, so the download ends with error 404), or the program does not start because the system is too old (`GLIBC_... not found`; the Linux files need glibc 2.35), go to [Build from source](#build-from-source).

## 2. Look around

```text
PROGRAM setup --json
PROGRAM doctor --json
```

Both are free and change nothing. `setup` shows the connection Codex uses and every Antigravity sign-in it finds on this device: the `agy` program, T3 Code and Paseo, with what each account has left. It also finds `agy` where its installer or T3 Code put it, if it is not on PATH. `doctor` shows an existing installation. Before the setup, its exit code 1 and warnings about a missing key or the credential store are normal; ignore them. If image-bridge is already installed and the owner only wants a newer version, go to [Update](#update). If something stopped working or the owner added or removed a key or an account, go to [When keys or accounts change](#when-keys-or-accounts-change).

`agents` lists the agents that `setup` saw, by their program or folder. `seen` says what it saw. These are supported:

| Agent | Flag | Skills folder |
| --- | --- | --- |
| Codex | `--agent codex` | `~/.agents/skills` |
| Pi | `--agent pi` | `~/.agents/skills` (shared with Codex) |
| Claude Code | `--agent claude` | `~/.claude/skills`, or `$CLAUDE_CONFIG_DIR/skills` |
| Antigravity | `--agent antigravity` | `~/.gemini/config/skills` |
| Any other | `--skills-dir <folder>` | the folder that agent reads skills from |

## 3. Ask once

Put everything that is still open into one message, with what you found and a suggestion for each point. Leave out what the owner already answered. If they skip a point, take your suggestion and say so in the report, but never turn on the fallback or make an image without a yes.

1. **Agents.** Which of the agents in `agents` should get the skill? Suggest all of them, and yourself if you are missing in the list.
2. **GPT images.** Where should they come from? See the first table below.
3. **Fallback.** When GPT is unavailable, may Google's Nano Banana make the image with their Antigravity accounts? Say that it then gets the prompt and the input images. See the second table below.
4. **Codex only.** Installing turns off Codex's built-in `imagegen` skill, because Codex would otherwise nearly always choose that. `uninstall` turns it on again. Is that all right? If not, they have to write `$image-bridge` in their requests.
5. **Test image.** Should you make one small image at the end to prove that it works? It is billed like any other, or counted against the Antigravity account that makes it. Leave this out if nothing can make images yet.

Every computer is set up differently. Do not assume a key or an account, and do not treat a missing one as an error. Explain it in plain words and give the choices.

**GPT images:**

| Situation | Ask or say |
| --- | --- |
| `codex.usable` is true | Suggest the server Codex already uses. Nothing has to be entered, and images use that server's accounts. Step 5 shows whether it offers images |
| `codex.usable` is false | Ask whether they have an OpenAI API key or another server with the OpenAI Images API. They enter the key in step 4, not in the chat |
| Their server or proxy runs on another computer | That works if its address starts with `https://`; plain `http` is accepted only for this device. For CLIProxyAPI, see [From another computer](docs/cliproxyapi.md#from-another-computer) |
| They have only a ChatGPT subscription, or Codex is signed in with ChatGPT | That cannot be used here. OpenAI bills the API separately from the subscription |
| They have no API key | Three choices. Create one at <https://platform.openai.com/api-keys>; the account also needs credit or a payment method under [Billing](https://platform.openai.com/settings/organization/billing/overview), and OpenAI may ask to verify the organization before GPT Image can be used (checked on 29 December 2026). Or install now and add the key later. Or use only Nano Banana, if an Antigravity account is ready |
| No key, no server and no Antigravity account | Say before you install that nothing on this computer can make images yet. They can install now and add a key or an account later, or stop here |

**Fallback:**

| `setup` found | Ask or say |
| --- | --- |
| Accounts that are ready | Name them with `source` and what each has left, and ask which ones to use. Leave out one with `same_person_as`: it is the same Google account in a second place |
| Some ready, some `not signed in` | Suggest the ready ones and go on with them. Mention the others in one line with `sign_in`, the place where the owner can sign in |
| Only accounts that are not signed in, or none | Two choices: sign in now, or do without the fallback. Suggest doing without, unless the owner asked for it. GPT images work the same |
| `sign_in_help` says that the Antigravity CLI (`agy`) was not found | No account can be used without it, even one that is signed in elsewhere. The same two choices, but the first also means installing Google's Antigravity CLI from the page that `sign_in_help` names. Do that only after a yes |
| Not the account the owner means | `setup` sees only this user on this device. For a sign-in in another folder, ask for the folder: `account add <name> --folder <folder>`. A sign-in on another computer, in WSL or in a container cannot be used here; the owner signs in here, or image-bridge is installed there |

The owner signs in themselves, usually with `agy login` in their own terminal or in T3 Code under Settings, Providers. When they are done, run `setup --json` again. If they do without, use `--antigravity none` in step 4 and tell them in the report that they can add it later by saying "Set up image-bridge with me".

## 4. Install and connect

Use the flags for the agents they chose, and add `--codex-imagegen keep` if they want to keep `imagegen`:

```text
PROGRAM install --agent codex --agent claude
```

It prints where the program and the skills are. **From here on, use the installed program by that full path.** It is written `INSTALLED` below.

Then save their choices:

```text
INSTALLED setup --json --gpt codex --antigravity t3-1,t3-2
```

If they want only Nano Banana, run `INSTALLED provider disable gpt` first and leave out `--gpt`. A later `setup --gpt openai` turns GPT on again.

| Option | Values |
| --- | --- |
| `--gpt` | `codex`, `openai` (also if the key comes later), or the address of another server, usually ending in `/v1`. Do not open Codex's settings or search files for an address |
| `--antigravity` | account names from `accounts`, `all` for every person once, or `none`. The names replace the earlier choice, so always give all that should be used |
| `--model` | only if step 5 says that the server uses another name |

Leave out an option to keep what is there. If the result has `needs_key: true`, ask the owner to run this in their own terminal and to tell you when it is done. Typing is hidden. If they want to add the key later, do not wait: go on and put the command in the report.

```text
INSTALLED key set
```

`key set` needs the credential store of the system. If `next` in the result says that there may be none, as on Linux without a desktop, do this instead:

1. `INSTALLED provider set gpt --api-key-env IMAGE_BRIDGE_API_KEY`
2. The owner adds the line `export IMAGE_BRIDGE_API_KEY=...` to a file that is read before their agents start, such as `~/.profile`, with an editor and not in this chat. Tell them that the key is then readable in that file, and that it should be readable only for them (`chmod 600`).
3. They log out of the computer and in again, so that the agents get the variable. With zsh the file is `~/.zprofile`; bash skips `~/.profile` if there is a `~/.bash_profile`. For step 5, load the file in the same command without printing it: `. ~/.profile && INSTALLED doctor --connect --json`.

If the result has `warnings`, pass them on, such as an account that is not signed in.

**Does the owner have to do something, such as enter a key or sign in?** Do everything else first and ask for all of it in one message. If no account is ready yet, leave out `--antigravity` until one is signed in, then run `setup --json` and add it. When they say that it is done, check it with step 5. If it is not there, they may have used another computer or user: name the user and the home folder in which you installed it.

## 5. Verify

```text
INSTALLED doctor --connect --json
INSTALLED generate --prompt "test" --out image-bridge-check.png --dry-run --json
```

Both are free. The first asks the server for its model list, which sends the key to that server, and `agy` for the state of each account in use. The second writes no file and also succeeds without a key.

| Result | What to do |
| --- | --- |
| `program`, every `skill`, `provider gpt` and `provider gpt connection` are `ok` | Done. With a fallback, `provider antigravity accounts` is `ok` too and says how many accounts can be used now. With Nano Banana only, that line counts and `provider gpt` says `disabled` |
| "no API key for ..." | The key is not entered yet. If the owner wants to add it later, this is expected: say in the report that GPT images do not work until then. The exit code is 1 if nothing else can make images |
| "does not list ... It lists ..." | If the list has the same model with something in front, such as `openai-api/gpt-image-2.6-sunburst`, choose it with `INSTALLED setup --json --model <that name>` and repeat the check. Otherwise ask the owner which of the listed models to use |
| Overall `status` is `warnings` | Read each one in `checks`. The program works, but perhaps not everything the owner chose |
| `HTTP 401` or `403` | The message says whether no key was sent or the key was not accepted. The owner enters it, or checks the server |
| "not in the list (some servers do not list image models)" | It may still work. Only a real image shows it |

If the owner wanted the test image, make one now in a folder they can open, and allow 6 minutes for the call:

```text
INSTALLED generate --json --prompt "A small red paper boat on calm water, soft morning light" --out <folder>/image-bridge-test.png --size 1024x1024
```

Show it to them. If the result has `warnings`, such as another model than requested, pass them on. A server that uses ChatGPT sign-ins, such as CLIProxyAPI, may answer with its own image model and ignore the size; [docs/cliproxyapi.md](docs/cliproxyapi.md) explains how to get GPT Image 2.6 there. If it fails, do not repeat it; the installed `SKILL.md` says what each result means.

Delete your temporary folder from step 1.

## 6. Report

Keep it short:

- the version, where it is installed and for which agents
- where images come from, in order, and the test image if there is one
- what does not work yet and why, such as "GPT images need an OpenAI API key" or "no fallback, because no Antigravity account is signed in"
- what the owner still has to do, if anything, with the full command or link for each step
- that agents see the skill in new sessions, with one sentence to try, such as "Make a wide image of a quiet harbour at dawn and save it as hero.png". To be sure it is used they can name it: `$image-bridge` in Codex, `/image-bridge` in Claude Code and Antigravity, `/skill:image-bridge` in Pi
- if the installer said that `imagegen` was left on or could not be turned off: Codex may then choose it, unless they name `$image-bridge`. Do not edit Codex's settings yourself

## When keys or accounts change

Run `INSTALLED doctor --connect --json` and `INSTALLED setup --json`. Both are free and change nothing. Then read "When keys or accounts change" in `references/providers.md` of the installed skill, or [here](skills/image-bridge/references/providers.md#when-keys-or-accounts-change). It says what each result means, what to do and what to tell the owner.

## Update

Do step 1, then run the new program without flags:

```text
PROGRAM install
```

It updates the program and every skill folder of the earlier installation. Settings and keys stay. If it reports local changes in a skill folder, show them to the owner before you use `--force`. Finish with `doctor --json`.

## Remove

```text
INSTALLED uninstall --dry-run
INSTALLED uninstall
```

Settings and stored keys stay. Add `--purge` only if the owner wants settings, keys and the sign-ins made with `account login` removed too. It covers the servers in the current settings; for others, run `key delete` before changing the server. If the output lists something as kept, tell the owner. On Windows it may name a leftover file in the temporary folder, which you can delete once the command has ended.

If the program is already gone, do step 1 and run `uninstall` with that copy.

## Build from source

This needs Git, Rust 1.89 or newer and a C compiler. Check with `cargo --version`. Ask the owner before you install or update any of them: Rust from <https://rustup.rs>, and as compiler "Desktop development with C++" of the Visual Studio Build Tools on Windows (on Arm also "C++ Clang tools for Windows"), `xcode-select --install` on macOS, `gcc` or `clang` on Linux.

```text
git clone --depth 1 https://github.com/eerraa/image-bridge image-bridge-src
cd image-bridge-src
cargo build --release --locked
```

Work in a temporary folder and allow several minutes. `PROGRAM` is then `target/release/image-bridge`, on Windows `target\release\image-bridge.exe`. Continue with step 2.

## If something goes wrong

| Message or symptom | What to do |
| --- | --- |
| A folder "was not created by this installer" | Do not delete it. Ask the owner |
| `does not match the install record` | Another file is at the target path. Ask the owner, or choose `--bin-dir <folder>` |
| `is in use and could not be moved` | Close programs that use image-bridge, then repeat |
| macOS says the program cannot be opened | It was downloaded with a browser. Use the block in step 1 |
| The agent does not see the skill | Start a new session. Then compare the folder in step 2 with the output of `doctor` |
| `cannot read the credential store` after step 4 | This device has no credential store. Use a variable, as step 4 says |
