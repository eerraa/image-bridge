# Working in this repository

Reader: an agent changing image-bridge itself. To install it or set it up, read [INSTALL-AGENT.md](INSTALL-AGENT.md). To make images with an installed copy, use the installed skill.

[CONTRIBUTING.md](CONTRIBUTING.md) has the commands, the layout, the owner of each document, the behaviour that must not change by accident and the release steps. Read it before you change anything. In addition:

- Never make a paid request, read a stored key or open a sign-in file, neither in tests nor to try something out, unless the user asks for it.
- Never test the installer against the real home folder. `IMAGE_BRIDGE_HOME`, `HOME` and `USERPROFILE` point it elsewhere, but only while `CODEX_HOME`, `CLAUDE_CONFIG_DIR`, `T3CODE_HOME` and `PASEO_HOME` are unset, as in `scripts/smoke.sh`.
- Edit `skills/image-bridge/` here, never an installed copy. It is embedded in the program, so an edit takes effect after a build and `install`.
- Keep account names, private paths, server addresses and e-mail addresses out of every file, commit and test.
- State only what was tried. Give a date or a version for the behaviour of other programs.
- Commit, push and release only when the user asks.
