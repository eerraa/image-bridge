# Changelog

## 0.1.4 - 2026-12-29

What this version can do:

**Images**

- Generate and edit images through the OpenAI Images API or a compatible server, by default with
  `gpt-image-2.6-sunburst`
- Can use the server and key that Codex is set up for, and servers on another computer over `https`
- Model names that select an account at a proxy, such as `openai-api/gpt-image-2.6-sunburst`
- A warning if an image has another model or size than requested

**Fallbacks**

- Off until you turn them on: Nano Banana through the Antigravity CLI, compatible servers, programs of your
  own, handoff to the calling agent
- Shares work between several Antigravity accounts by what each has left
- The next provider gets a request only when it is certain that nothing was made. Refusals and unknown
  outcomes end the run

**Setup and diagnostics**

- `setup` finds the connection of Codex and the Antigravity accounts signed in to `agy`, T3 Code and Paseo,
  and asks what to use
- `doctor --connect` checks the server, the model and the accounts without making an image
- When no image could be made, every result says why, what it may have cost and what helps

**Safety**

- Protection against overwriting files and against paying twice
- Keys come from the credential store or from environment variables and never appear in arguments or output

**Installation**

- One program for Windows, macOS and Linux, with an installer for the skill folders of Codex, Claude Code,
  Antigravity and Pi. On Macs with Apple silicon it has to be built from source
- Installing for Codex turns off its built-in `imagegen` skill; `--codex-imagegen keep` leaves it on
