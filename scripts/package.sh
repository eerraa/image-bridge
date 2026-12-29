#!/usr/bin/env bash
# Builds the release program and packs it into dist/. Prints the archive path.
# usage: scripts/package.sh [target-triple]
set -euo pipefail
cd "$(dirname "$0")/.."

host=$(rustc -vV | sed -n 's/^host: //p')
target=${1:-$host}
# No version in the name, so that releases/latest/download/<name> always works.
name="image-bridge-$target"

# Panic messages contain source paths. Keep the builder's folders out of the program.
native() { if command -v cygpath >/dev/null; then cygpath -w "$1"; else echo "$1"; fi; }
cargo_home=$(native "${CARGO_HOME:-$HOME/.cargo}")
source_dir=$(native "$PWD")
sep=$'\x1f'
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$cargo_home=cargo${sep}--remap-path-prefix=$source_dir=image-bridge"

case $target in
  # The same for file names in the C code of the TLS library. Its build uses short 8.3 names
  # such as CARGO~1, so the folder above is the longest reliable prefix.
  x86_64-pc-windows-msvc) export CFLAGS_x86_64_pc_windows_msvc="/d1trimfile:${cargo_home%\\*}\\" ;;
esac

if [ "$target" = "$host" ]; then
  cargo build --release --locked >&2
  built=target/release
else
  cargo build --release --locked --target "$target" >&2
  built=target/$target/release
fi

exe=image-bridge
case $target in *windows*) exe=image-bridge.exe ;; esac

# Folder names on a hosted CI runner are not private, so only local builds are checked.
# Removing zero bytes also makes UTF-16 text searchable.
for private in "$(native "$HOME")" "$source_dir"; do
  if [ -z "${CI:-}" ] && tr -d '\0' <"$built/$exe" | grep -aF -- "$private" >/dev/null; then
    echo "error: the program contains the build path $private" >&2
    exit 1
  fi
done

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/$name" dist
cp "$built/$exe" README.md README.ko.md INSTALL.md INSTALL.ko.md LICENSE CHANGELOG.md "$stage/$name/"
# The other documents are not in the archive, so links to them lead to the repository.
for page in README.md README.ko.md INSTALL.md INSTALL.ko.md; do
  sed -E 's#\]\((docs/|skills/|SECURITY|CONTRIBUTING|AGENTS)#](https://github.com/eerraa/image-bridge/blob/main/\1#g' \
    "$page" >"$stage/$name/$page"
done

case $target in
  *windows*)
    archive="dist/$name.zip"
    rm -f "$archive"
    # The tar that ships with Windows writes zip files; Git's own tar does not.
    "$(cygpath -u "$SYSTEMROOT")/System32/tar.exe" -a -c -f "$archive" \
      -C "$(cygpath -w "$stage")" "$name"
    ;;
  *)
    archive="dist/$name.tar.gz"
    tar -czf "$archive" -C "$stage" "$name"
    ;;
esac
echo "$archive"
