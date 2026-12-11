#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/../.." && pwd)"
PROFILE="${1:-release}"
if [[ "$PROFILE" == "--debug" || "$PROFILE" == "debug" ]]; then
  CARGO_ARGS=""
  TARGET_SUBDIR="debug"
else
  CARGO_ARGS="--release"
  TARGET_SUBDIR="release"
fi

cargo build $CARGO_ARGS --workspace --manifest-path "$ROOT_DIR/Cargo.toml"

BIN_DIR="${XDG_BIN_HOME:-$HOME/.local/bin}"
DATA_DIR="${XDG_DATA_HOME:-$HOME/.local/share}"
APP_DIR="$DATA_DIR/applications"
ICON_DIR="$DATA_DIR/icons/hicolor/512x512/apps"

mkdir -p "$BIN_DIR" "$APP_DIR" "$ICON_DIR"

install -m 755 "$ROOT_DIR/target/$TARGET_SUBDIR/availabyte-app" "$BIN_DIR/availabyte-app"
if [[ -f "$ROOT_DIR/target/$TARGET_SUBDIR/availabyte" ]]; then
  install -m 755 "$ROOT_DIR/target/$TARGET_SUBDIR/availabyte" "$BIN_DIR/availabyte"
fi
install -m 644 "$ROOT_DIR/crates/availabyte-app/assets/icon.png" "$ICON_DIR/availabyte.png"
install -m 644 "$ROOT_DIR/packaging/linux/availabyte.desktop" "$APP_DIR/availabyte.desktop"

if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "$APP_DIR" || true
fi

echo "Installed Availabyte to $BIN_DIR and desktop entry to $APP_DIR/availabyte.desktop"
