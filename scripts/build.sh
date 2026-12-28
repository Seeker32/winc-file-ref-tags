#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CORE_DIR="$ROOT_DIR/core"
PLUGIN_DIR="$ROOT_DIR/plugin"
DIST_DIR="$ROOT_DIR/dist"

echo "==> Building winc-file-ref-tags (release)..."
cargo build --release --manifest-path "$CORE_DIR/Cargo.toml"

mkdir -p "$PLUGIN_DIR/bin"
# Use a temp file + atomic mv so macOS arm64 gets a fresh inode and never
# trips AMFI code-signature invalidation (SIGKILL / exit 137) when overwriting
# a binary that Winc already mapped into memory.
TMP_BIN="$PLUGIN_DIR/bin/.winc-file-ref-tags.tmp.$$"
rm -f "$TMP_BIN"
cp "$CORE_DIR/target/release/winc-file-ref-tags" "$TMP_BIN"
chmod +x "$TMP_BIN"
mv -f "$TMP_BIN" "$PLUGIN_DIR/bin/winc-file-ref-tags"

echo "==> Running winc plugin check..."
winc plugin check "$PLUGIN_DIR"

if [[ "${1:-}" == "--pack" ]]; then
  mkdir -p "$DIST_DIR"
  VERSION="$(sed -n 's/^[[:space:]]*"version"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$PLUGIN_DIR/plugin.json" | head -n1)"
  echo "==> Packing plugin zip (v${VERSION})..."
  winc plugin pack "$PLUGIN_DIR" -o "$DIST_DIR/local.file-ref-tags-${VERSION}.zip"
  ls -lh "$DIST_DIR/local.file-ref-tags-${VERSION}.zip"
fi

echo "==> Done. Load in Winc via: Settings -> Plugins -> Add Plugin -> Load Development Plugin -> $PLUGIN_DIR"
