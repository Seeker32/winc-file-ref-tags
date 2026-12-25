#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CORE_DIR="$ROOT_DIR/core"
PLUGIN_DIR="$ROOT_DIR/plugin"
DIST_DIR="$ROOT_DIR/dist"

echo "==> Building winc-file-ref-tags (release)..."
cargo build --release --manifest-path "$CORE_DIR/Cargo.toml"

mkdir -p "$PLUGIN_DIR/bin"
cp "$CORE_DIR/target/release/winc-file-ref-tags" "$PLUGIN_DIR/bin/winc-file-ref-tags"
chmod +x "$PLUGIN_DIR/bin/winc-file-ref-tags"

echo "==> Running winc plugin check..."
winc plugin check "$PLUGIN_DIR"

if [[ "${1:-}" == "--pack" ]]; then
  mkdir -p "$DIST_DIR"
  echo "==> Packing plugin zip..."
  winc plugin pack "$PLUGIN_DIR" -o "$DIST_DIR/local.file-ref-tags-0.1.0.zip"
  ls -lh "$DIST_DIR/local.file-ref-tags-0.1.0.zip"
fi

echo "==> Done. Load in Winc via: Settings -> Plugins -> Add Plugin -> Load Development Plugin -> $PLUGIN_DIR"
