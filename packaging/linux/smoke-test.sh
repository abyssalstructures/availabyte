#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT_DIR"

echo "==> Running workspace tests"
cargo test --workspace

echo "==> Running clippy (-D warnings)"
cargo clippy --workspace --all-targets -- -D warnings

echo "==> Building workspace binaries"
cargo build --workspace

echo "==> Verifying CLI volumes & scan"
./target/debug/availabyte volumes
./target/debug/availabyte scan . --top 5 --json | head -n 25

APP_BIN="./target/debug/availabyte-app"
if [[ -n "${WAYLAND_DISPLAY:-}" || -n "${DISPLAY:-}" ]]; then
  echo "==> Launching GUI smoke test on active display (WAYLAND_DISPLAY=${WAYLAND_DISPLAY:-unset}, DISPLAY=${DISPLAY:-unset})"
  "$APP_BIN" &
  PID=$!
  sleep 3
  if ! kill -0 "$PID" 2>/dev/null; then
    echo "ERROR: availabyte-app exited prematurely" >&2
    exit 1
  fi
  kill "$PID" 2>/dev/null || true
  wait "$PID" 2>/dev/null || true
  echo "GUI_ALIVE=true"
elif command -v xvfb-run >/dev/null 2>&1; then
  echo "==> Launching headless GUI smoke test under Xvfb + Mesa software Vulkan"
  LIBGL_ALWAYS_SOFTWARE=1 xvfb-run -a -s "-screen 0 1280x800x24" timeout 4s "$APP_BIN" || rc=$?
  if [[ "${rc:-0}" -ne 0 && "${rc:-0}" -ne 124 ]]; then
    echo "ERROR: headless GUI run failed with exit code ${rc}" >&2
    exit 1
  fi
  echo "HEADLESS_GUI_SMOKE=ok"
else
  echo "WARN: No WAYLAND_DISPLAY, DISPLAY, or xvfb-run found; skipped GUI runtime launch."
fi
