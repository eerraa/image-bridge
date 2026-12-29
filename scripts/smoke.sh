#!/usr/bin/env bash
# Installs a packed release into a temporary folder and uses it. Offline and free.
# usage: scripts/smoke.sh dist/<archive>
set -euo pipefail

archive=$1
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

case $archive in
  *.zip)
    "$(cygpath -u "$SYSTEMROOT")/System32/tar.exe" -xf "$archive" -C "$(cygpath -w "$work")"
    exe=image-bridge.exe
    root=$(cygpath -m "$work")
    ;;
  *)
    tar -xzf "$archive" -C "$work"
    exe=image-bridge
    root=$work
    ;;
esac

# Nothing below may touch the real settings, skills or keys.
mkdir "$work/home"
export HOME="$root/home" USERPROFILE="$root/home" IMAGE_BRIDGE_HOME="$root/ib"
export IMAGE_BRIDGE_SECRET_STORE=none TEMP="$root" TMP="$root"
unset OPENAI_API_KEY CLAUDE_CONFIG_DIR CODEX_HOME T3CODE_HOME PASEO_HOME

step() { echo "== $*"; }
packed=("$work"/image-bridge-*/"$exe")
installed="$work/ib/bin/$exe"

step "install"
"${packed[0]}" install --agent codex --agent claude --agent antigravity --agent pi
rm -rf "$work"/image-bridge-*
cd "$work"

step "installed copy works without the archive"
"$installed" --version
grep -q "image-bridge" "$work/home/.agents/skills/image-bridge/SKILL.md"
test -f "$work/home/.claude/skills/image-bridge/references/providers.md"

step "doctor reports the missing key and nothing worse"
if report=$("$installed" doctor); then echo "expected a problem"; exit 1; fi
echo "$report"
echo "$report" | grep -q "no enabled provider is ready"

step "dry run"
"$installed" generate --prompt test --out dry.png --dry-run
test ! -e dry.png

step "fallback chain with the offline mock"
"$installed" provider add backup --preset mock --enable
"$installed" generate --prompt test --out made.png
test -s made.png
if "$installed" generate --prompt test --out made.png; then echo "overwrote a file"; exit 1; fi

step "uninstall"
"$installed" uninstall
test ! -e "$installed"
test ! -e "$work/home/.agents/skills/image-bridge"
test ! -e "$work/home/.claude/skills/image-bridge"
step "all good"
