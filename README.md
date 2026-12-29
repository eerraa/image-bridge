**English** | [한국어](README.ko.md)

# image-bridge

**A skill that gives your coding agents GPT Image.** Ask for a picture as usual, and the agent makes or edits it and saves it as a file. If GPT is unavailable, Google's Nano Banana can step in with the Antigravity accounts you are already signed in to. It works with Codex, Claude Code, Antigravity and Pi, on Windows, macOS and Linux.

**[Let an agent install it](#let-an-agent-install-it)** · [Install it yourself](INSTALL.md) · [Latest release](https://github.com/eerraa/image-bridge/releases/latest)

## What you can ask for

| You say | What happens |
| --- | --- |
| "Make a wide hero image of a quiet harbour at dawn and save it as assets/hero.png." | One image, saved where you said. |
| "Add light fog to hero.png." | An edited copy. The original stays. |
| "Put the product from a.png on the table in b.png." | Both pictures go into one edit. |
| "What do my Antigravity accounts have left?" | A free check of every account you chose. |
| "Set up image-bridge with me." | The agent shows what it found and asks where images should come from. |

You do not have to name the skill. To be sure it is used, write `$image-bridge` in Codex, `/image-bridge` in Claude Code and Antigravity, or `/skill:image-bridge` in Pi.

## Where images come from

1. **GPT Image**, by default `gpt-image-2.6-sunburst`. It uses the server Codex already runs through, if that offers the Images API, or OpenAI with an API key, or another compatible server.
2. **Nano Banana, if you allow it.** The setup finds the accounts signed in to the Antigravity CLI, T3 Code and Paseo, and you choose which may be used. The account with the most weekly allowance left for the time until its reset goes first, and used-up ones are skipped.

You can also add another server or [a program of your own](docs/adapters.md).

## What stays in your hands

- **Fallbacks are off until you turn them on.** They receive your prompt and your input images.
- **You do not pay twice by accident.** The next provider gets a request only when it is certain that nothing was made. After a timeout the program stops and tells you.
- **A refusal is final.** A refused prompt is not sent to another provider. A server that refuses in unusual words and without a code [may not be recognized](INSTALL.md#other-fallbacks).
- **You hear why there is no image.** When everything fails, the agent tells you what was tried, what it may have cost and what helps.
- **Your files are safe.** Nothing is overwritten unless you ask.
- **Keys stay out of the chat.** You type them in your own terminal, and they go to the credential store of your system.

## Get started

image-bridge is free: one executable, without Python, Node.js or an MCP server. The images are billed by the server or counted against the accounts you choose.

### What you need

| For | You need | If you do not have it |
| --- | --- | --- |
| GPT Image | A server that Codex already runs through and that offers images, or an OpenAI API key | A ChatGPT subscription is not enough, because OpenAI bills the API separately. Create a [key](https://platform.openai.com/api-keys), or use only Nano Banana |
| Nano Banana, optional | The Antigravity CLI and an account signed in to it | Leave it out. GPT Image works without it |

You do not have to sort this out first. The agent checks what is there, explains what is missing and gives you the choices.

### Let an agent install it

Paste this into an agent that can run commands on your computer.

```prompt
https://raw.githubusercontent.com/eerraa/image-bridge/main/INSTALL-AGENT.md
Read the full text of the page above, not a summary, and follow it to install and set up image-bridge for the agents on this computer.
If an API key or a sign-in is missing, explain what it is for and what my choices are.
When you are done, tell me what works now and what I still have to do myself.
```

The agent looks at what is there, asks you once, and does the rest. The same prompt updates an existing installation.

### Install it yourself

[Install image-bridge](INSTALL.md) takes four steps: download, install, connect, check.

## Learn more

| Question | Page |
| --- | --- |
| How do I install, update or remove it by hand? | [Install image-bridge](INSTALL.md) |
| How do I choose accounts for the fallback? | [Fallback accounts](INSTALL.md#fallback-accounts) |
| How do I change the server or the model? | [Server and model](INSTALL.md#server-and-model) |
| How do I get GPT Image 2.6 through CLIProxyAPI, also from another computer? | [CLIProxyAPI](docs/cliproxyapi.md) |
| How do I connect my own image tool? | [Adapters](docs/adapters.md) |
| What happens to my data and keys? | [Security](SECURITY.md) |

**For agents:** [INSTALL-AGENT.md](https://raw.githubusercontent.com/eerraa/image-bridge/main/INSTALL-AGENT.md) to install, set up or update, [SKILL.md](skills/image-bridge/SKILL.md) to use the skill, [AGENTS.md](AGENTS.md) to change this repository.

## Status

This is an early version. As of 29 December 2026:

- **Used for real, on Windows:** GPT Image 2.6 through CLIProxyAPI with an OpenAI API key, Nano Banana 3 with an Antigravity account, and Codex choosing the skill by itself.
- **Tested only with stand-ins:** switching between Antigravity accounts, and accounts from Paseo, which are found as Paseo's documentation describes them.
- **No ready-made file for Macs with Apple silicon:** the program has to be [built from source](CONTRIBUTING.md#build-and-test) there.
- **Relies on undocumented behaviour:** Antigravity does not document image generation in print mode or the option that selects an account folder. An update of `agy` can break the fallback.

This project is not affiliated with OpenAI, Google or Anthropic.

[Contributing](CONTRIBUTING.md) · [Changelog](CHANGELOG.md) · [MIT License](LICENSE)
