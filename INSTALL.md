**English** | [한국어](INSTALL.ko.md)

# Install image-bridge

You can also [let an agent do this](README.md#let-an-agent-install-it).

## 1. Download

Get the file for your computer from the [latest release](https://github.com/eerraa/image-bridge/releases/latest).

| Computer | File |
| --- | --- |
| Windows | [image-bridge-x86_64-pc-windows-msvc.zip](https://github.com/eerraa/image-bridge/releases/latest/download/image-bridge-x86_64-pc-windows-msvc.zip) |
| Windows on Arm | [image-bridge-aarch64-pc-windows-msvc.zip](https://github.com/eerraa/image-bridge/releases/latest/download/image-bridge-aarch64-pc-windows-msvc.zip) |
| Mac with Apple silicon | No ready-made file in this version. [Build it from source](CONTRIBUTING.md#build-and-test) |
| Mac with Intel | `image-bridge-x86_64-apple-darwin.tar.gz` |
| Linux x64, glibc 2.35 or newer | `image-bridge-x86_64-unknown-linux-gnu.tar.gz` |
| Linux Arm64, glibc 2.35 or newer | `image-bridge-aarch64-unknown-linux-gnu.tar.gz` |

On a Mac or Linux, download and extract it in the terminal. On a Mac this matters: the program is not signed by Apple, and macOS blocks it if a browser downloaded it.

```sh
name=image-bridge-x86_64-unknown-linux-gnu   # the name from the table, without .tar.gz
curl -fsSL https://github.com/eerraa/image-bridge/releases/latest/download/$name.tar.gz | tar -xz
cd $name
```

On Windows, extract the ZIP and open a terminal in the `image-bridge-...` folder inside it.

For another system, [build it from source](CONTRIBUTING.md#build-and-test).

## 2. Install

Name the agents you use: `codex`, `claude`, `antigravity`, `pi`.

```powershell
# Windows
.\image-bridge.exe install --agent codex --agent claude
```

```sh
# macOS or Linux
./image-bridge install --agent codex --agent claude
```

**Check:** the output shows where the program and the skill are. You can now delete the download.

For Codex, this also turns off its built-in `imagegen` skill, because Codex would otherwise nearly always use that one. Add `--codex-imagegen keep` if you want to keep it, and then write `$image-bridge` in your requests.

If `image-bridge` is not found in the next steps, use the full path from the output.

## 3. Connect

```text
image-bridge setup
```

It shows what it found on your computer and asks two questions.

1. **Where GPT images come from.** If Codex already runs through a server or proxy of yours, choose its connection. You do not need a key, but that server has to offer the Images API. A ChatGPT sign-in of Codex itself does not work. Otherwise choose OpenAI or another compatible server.
2. **Whether Nano Banana may step in** when GPT is unavailable, and with which Antigravity accounts. See [Fallback accounts](#fallback-accounts).

If you chose a server that needs a key, enter it now. Typing is hidden.

```text
image-bridge key set
```

No key yet? Create one at [platform.openai.com](https://platform.openai.com/api-keys). The API is billed separately from a ChatGPT subscription, so the account needs credit or a payment method. If you want only Nano Banana, choose its accounts in the setup and run `image-bridge provider disable gpt`.

You can skip this if `OPENAI_API_KEY` is set and you use OpenAI. Run `image-bridge setup` again at any time to change your choices.

## 4. Check

```text
image-bridge doctor --connect
```

This is free. **Check:** the lines `program`, `skill`, `provider gpt` and `provider gpt connection` start with `[ok]`. With a fallback, look at `provider antigravity accounts` too. If you use only Nano Banana, that line counts and `provider gpt` says `disabled`. A line with `[warn]` says what is missing.

Start a new session in your agent and say "Make a wide image of a quiet harbour at dawn and save it as hero.png". Or make one yourself:

```text
image-bridge generate --prompt "A quiet harbour at dawn" --out hero.png --size 1536x1024
image-bridge edit --image hero.png --prompt "Add light fog" --out hero-fog.png
```

Every image is billed. `--dry-run` shows the plan for free.

## Update

Download the new version as in step 1. In its folder, run `.\image-bridge.exe install` on Windows or `./image-bridge install` on macOS and Linux, without naming agents. The copy that is already installed cannot update itself. This updates every place it was installed to. Settings and keys stay.

## Remove

```text
image-bridge uninstall           the program and the skill; turns Codex's imagegen on again if the installer turned it off
image-bridge uninstall --purge   also settings, stored keys, records of open requests and sign-ins made with `account login`
```

## Fallback accounts

`image-bridge setup` finds these Antigravity sign-ins. It needs the Antigravity CLI (`agy`), which makes the images.

| Signed in with | How it is found |
| --- | --- |
| The Antigravity CLI | Its normal sign-in, and the separate one it uses in SSH sessions |
| T3 Code | Every Antigravity account you added there |
| Paseo | The sign-in of `agy` that Paseo uses, and provider entries that point `agy` to another folder |

Nothing found? You do not need the fallback; GPT images work without it. If you want it, run `agy login`, or sign in inside T3 Code or Paseo, and repeat the setup. Sign-ins on another computer or inside WSL are not found; install image-bridge there as well. To add an account that is signed in nowhere else:

```text
image-bridge account add second             a name of a-z, 0-9 and -
image-bridge account login second           opens the browser
image-bridge account check                  what each account has left and which goes first, free
```

Then run `image-bridge setup` and choose the accounts to use.

For each image, the account with the most weekly allowance left for the time until its reset goes first, so that little expires unused. Accounts close to a limit wait, and used-up or signed-out ones are left out. If an account reports a limit and no image was made, the next one gets the request, and the first one rests for an hour.

Use only accounts of your own. Antigravity's terms do not allow several people to share or pool theirs.

Antigravity chooses the image model, `gemini-nano-banana-3` on 29 December 2026, and the result names it. It ignores `--quality` and does not support `--mask`.

## Server and model

```text
image-bridge provider set gpt --base-url https://proxy.example/v1
image-bridge provider set gpt --model gpt-image-2.6-flare
```

- `gpt-image-2.6-sunburst`, the default, is made for detailed images and editing, `gpt-image-2.6-flare` for speed. Avoid `gpt-image-2`: OpenAI shuts it down on 10 February 2027 ([deprecations](https://developers.openai.com/api/docs/deprecations), checked on 28 December 2026).
- Addresses on your own computer may use `http`, all others need `https`. To use a proxy on another computer of yours, see [CLIProxyAPI](docs/cliproxyapi.md#from-another-computer).
- Keys are stored per server, so run `image-bridge key set` after a change. A key for one server is never sent to another.
- A proxy may accept a model or size and still use its own. If its answer says so, you see a warning. CLIProxyAPI with ChatGPT sign-ins does this; see [CLIProxyAPI](docs/cliproxyapi.md).

## When keys or accounts change

`image-bridge doctor --connect` shows for free whether your server still offers the model and how many Antigravity accounts can be used now. You can also ask your agent, "I removed an API key, does image-bridge still work?"

| You did this | What to do |
| --- | --- |
| Replaced the key you entered here | `image-bridge key set` again. The new key replaces the old one |
| Added or removed a key at your proxy | Usually nothing. For a new key in CLIProxyAPI, [limit it to the image model](docs/cliproxyapi.md#several-keys-and-keys-that-come-and-go), or it is used for chats too |
| Removed the last key for the model | Add one again, or choose another model. A fallback you turned on makes the images until then |
| Signed out of an account, or into a new one | `image-bridge setup` and choose again |
| No longer want the fallback | `image-bridge setup --antigravity none` |

## Other fallbacks

`setup` covers the usual case. You can also manage every provider and its order yourself.

```text
image-bridge provider list
image-bridge provider add backup --preset openai --base-url https://other.example/v1 --enable
image-bridge provider move backup 1
image-bridge provider disable backup
image-bridge provider remove backup
```

| Preset | How it works |
| --- | --- |
| `openai` | Another OpenAI-compatible server |
| `antigravity-cli` | Nano Banana through `agy`; the one `setup` turns on |
| `antigravity` | An agent inside Antigravity uses the image tool of its own session |
| `claude` | Claude uses an image tool that you connected, for example over MCP. Claude Code has no built-in one |
| `mock` | Writes a placeholder offline, to try out the order |

A fallback is used only when it is certain that nothing was processed: the server was unreachable, there was no key, the server answered 401, 404 or 429, does not have the model or reported a spending limit, or CLIProxyAPI had no usable account. If an answer with 401, 404 or 429 mentions moderation, safety or a content policy, the run stops instead. **Known limit:** a server that refuses in unusual words and without a code may not be recognized, and the fallback then gets the request.

## Good to know

- An image that was paid for but could not be saved is kept in a recovery folder, and the message says where.
- On Linux without a desktop there may be no credential store. Use an environment variable instead: `image-bridge provider set gpt --api-key-env MY_KEY_VARIABLE`.
- macOS may ask for Keychain access again after an update, because the program is not signed by Apple.
- Settings are in `%APPDATA%\image-bridge` on Windows and `~/.config/image-bridge` elsewhere.
- This is the entry in `~/.codex/config.toml` that turns `imagegen` off:

  ```toml
  [[skills.config]]
  path = "/full/path/to/.codex/skills/.system/imagegen/SKILL.md"
  enabled = false
  ```
