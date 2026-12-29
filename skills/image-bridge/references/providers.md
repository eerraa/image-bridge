# Providers

Providers are tried from top to bottom. Only enabled ones are used. A new installation has one:
`gpt` (OpenAI Images API, model `gpt-image-2.6-sunburst`).

Change providers only when the user asks. Before enabling a fallback, tell the user that it will
receive the prompt and the input images when the providers above it are unavailable, and that it
may have its own costs.

```text
image-bridge provider list
image-bridge provider add <id> --preset <preset>    adds at the end, disabled
image-bridge provider enable <id>
image-bridge provider disable <id>
image-bridge provider move <id> 1                   1 is tried first
image-bridge provider remove <id>
```

`<id>` is a name you choose, such as `backup`. `add ... --enable` does both steps at once.

## Presets

| Preset | What it does |
| --- | --- |
| `openai` | OpenAI Images API, or a compatible server with `--base-url` |
| `antigravity-cli` | Google's Nano Banana through the signed-in `agy` program. Works from any agent. Experimental: image generation in its print mode is not documented by Antigravity |
| `antigravity` | Handoff: an agent running inside Antigravity uses that session's image tool. No use in other agents |
| `claude` | Handoff: Claude uses an image tool the user connected, for example over MCP. Claude Code has no built-in one |
| `mock` | Writes the same offline placeholder every time and ignores the prompt and options. For tests only; never show it as a real result, and do not let it take the file name the user wants |

## Antigravity accounts

The fallback is optional. Without a signed-in account, leave it off; GPT images do not need it.

`image-bridge setup --json` finds the sign-ins of `agy`, T3 Code and Paseo. `setup --antigravity <name>,<name>`
uses exactly those accounts, `all` every person once, and `none` turns the fallback off.

```text
image-bridge account check                   what each account has left and which goes first; free
image-bridge account add <name> --current    the account agy is signed in with
image-bridge account add <name>              another one; the user then runs `account login <name>`
image-bridge account remove <name>           removing the last one turns the fallback off
```

`antigravity-cli` chooses the account by itself and moves on when one reaches its limit. Do not
choose or switch accounts for it, and do not repeat a request to reach another account.

## Server and model

```text
image-bridge provider set gpt --codex
image-bridge provider set gpt --base-url https://proxy.example/v1
image-bridge provider set gpt --base-url http://127.0.0.1:8080/v1
image-bridge provider set gpt --model <model>
```

- `--codex` uses the address and key from Codex's settings, as they are at each request. No key has
  to be entered. Do not open or change those settings.
- Plain `http` works only for this device (`127.0.0.1`, `localhost`, `::1`). A server on another computer
  needs an `https://` address. For CLIProxyAPI, see "From another computer" in
  https://github.com/eerraa/image-bridge/blob/main/docs/cliproxyapi.md
- Keys belong to one server. After changing the server, the user has to run
  `image-bridge key set --provider <id>` for it, or name a variable with `--api-key-env NAME`.
- `OPENAI_API_KEY` is used automatically only for `api.openai.com`.
- `--no-auth` is for local servers that need no key; `--auth` turns the key on again.
- `gpt-image-2.6-sunburst` (default) is made for detail and editing, `gpt-image-2.6-flare` for
  speed. A compatible server may not offer them; then a request ends with `not_found`,
  and `image-bridge doctor --connect` shows what it offers.
- OpenAI shuts down `gpt-image-2` on 2027-02-10.
- Ask the user before changing the model, because price and results differ.
- A name with a slash, such as `openai-api/gpt-image-2.6-sunburst`, selects an account at a proxy. Use
  names exactly as `doctor --connect` lists them.

## When keys or accounts change

Users add and remove API keys and accounts without telling you. Find out what is there now, for free:

```text
image-bridge doctor --connect --json    is the model offered, and how many Antigravity accounts can be used
image-bridge setup --json               every sign-in on this device; `changes` names what is different
```

**API keys.** image-bridge holds at most one key per server. If the server is a proxy such as
CLIProxyAPI, the user's keys are there, and the proxy chooses among them; CLIProxyAPI takes turns unless
its settings say otherwise. image-bridge cannot see how many there are or which one was used. Do not state a number, and do not open the proxy's settings to count them; say that they are
shown in the proxy's own settings.

| What happened | How it shows | What to do and say |
| --- | --- | --- |
| There is no key yet | `no_api_key` | Say that GPT images need an OpenAI API key, which is billed separately from a ChatGPT subscription. The user creates one at https://platform.openai.com/api-keys and enters it with `image-bridge key set` in their own terminal. If Codex runs through a server, offer `image-bridge provider set gpt --codex` instead. An enabled fallback makes the images until then |
| One of several keys at the proxy was removed or ran out | Usually nothing | Nothing to change here. The remaining keys carry on |
| The last key for the model was removed or turned off | `not_found`, and `doctor` says the server does not list the model. If `doctor` still lists it, the cause is another one, such as the address | Say that GPT images need a key again, and that an enabled fallback makes them until then. The user adds the key at the proxy, or chooses another model from the list. Do not switch the model by yourself: it may be made by another account, with other results or costs. If the user asked for an image and a fallback is enabled, go ahead; it is what the fallback is for |
| A key is out of credit or at a limit, and the proxy found no other | `rate_or_quota_limited` | The message may be about only one of several keys. Do not say that all are used up, or that the user has no credit left. Say that the proxy delivered no image, what the message says about a key, and that the proxy's own records show each key. Adding credit is done at OpenAI, not here |
| No credential store on this device, such as Linux without a desktop | `doctor`: "cannot read the credential store" | `image-bridge key set` cannot work. Choose a variable name, such as `IMAGE_BRIDGE_API_KEY`, and run `image-bridge provider set gpt --api-key-env IMAGE_BRIDGE_API_KEY`. The user sets the variable themselves where the agents get it too, and restarts them. Tell them that the key is then readable in that file |
| A key was revoked or replaced | `unauthorized` | At a proxy, the key is changed there. With a key in image-bridge, the user runs `image-bridge key set` in their own terminal; the new key replaces the old one |
| A key was added at the proxy | Nothing | Nothing to change here, if the new key offers the same model name as the others. In CLIProxyAPI that means the same `models` list with the same `alias`. A key without the list is also used for chats, which costs money. The entry to copy is in https://github.com/eerraa/image-bridge/blob/main/docs/cliproxyapi.md |
| A second key without a proxy | - | `image-bridge provider add second --preset openai --api-key-env NAME --enable`: a provider of its own that is tried when the first is unavailable |

**Antigravity accounts.**

| What happened | How it shows | What to do and say |
| --- | --- | --- |
| An account in use was signed out | `changes`: "in use but not signed in" | It is skipped and the others carry on. The user signs in again at the place in `sign_in`, or you leave it out |
| A new account was signed in | `changes`: "Signed in but not in use" | Ask whether it may be used. Then run `setup --antigravity` with **all** names that should be used, old and new |
| `agy` is gone | `doctor`: "the Antigravity CLI (agy) was not found"; `setup --json`: `sign_in_help` | Two choices for the user: install it again from the page that `sign_in_help` names, or `image-bridge setup --antigravity none`, which turns the fallback off |
| All are signed out | `doctor`: "0 of 2 can be used now"; `setup --json`: `sign_in_help` | Two choices for the user: sign in again, or `image-bridge setup --antigravity none`, which turns the fallback off |
| All are used up | `doctor` names the time of each reset | Nothing to repair. Say when the first one is back |

Tell the user in plain words: what changed, whether images still work and through what, and the one
thing they have to do, if any. Leave out codes and names of fields.

## Own programs

```text
image-bridge provider add my-tool --kind command -- /absolute/path/to/program --flag
```

The program gets the request as JSON on standard input. It sees no API keys unless the user
names variables with `--pass-env NAME`. The protocol and templates are in the project's
`docs/adapters.md`.

## When the next provider is used

Only when it is certain that nothing was processed: the server could not be reached, there is no
key, the server gave a complete 401, 404 or 429 answer, does not have the model or reported a spending limit, CLIProxyAPI
reported that it has no usable account, or an adapter reported `unavailable`.
A 401, 404 or 429 answer that mentions moderation, safety or a content policy stops the chain. A server that
refuses in unusual words and without a code may not be recognized; the next provider then gets the request.
Refusals, invalid requests, timeouts, cut-off answers and server errors (5xx) stop the chain.
