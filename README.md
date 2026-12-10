# Availabyte

**Availabyte** is a free, open-source (**Apache-2.0**), native Rust disk space analyzer designed for speed, accuracy, and modern clarity. Built with **GPUI** for hardware-accelerated desktop rendering and a clean OS backend trait layer for Windows first with straightforward porting to macOS and Linux.

## Highlights

- **Ultra-Fast Scanning**: Sequential raw NTFS `$MFT` scanner when elevated on NTFS volumes, with an automatic parallel Win32 (`FindFirstFileExW` + `FIND_FIRST_EX_LARGE_FETCH`) fallback and cross-platform parallel walker.
- **Filesystem Accuracy**: Distinguishes **Size on Disk (Allocated)** from **Logical Size**, identifies cloud-only placeholders (e.g., OneDrive Files On-Demand at `0 B` on disk), deduplicates NTFS hardlinks, detects compressed/sparse files, and calculates hidden/VSS space.
- **Modern GPUI Interface**: Dark mode by default with an instant Light mode toggle, GPU-accelerated Sunburst & Flat Squarified Treemap views, virtualized file table, `Ctrl+K` query filtering (`>500mb ext:mp4 age:>6m`), Smart Insights, BLAKE3 Duplicate Finder, Snapshots & Diffs, safe Recycle Bin staging, and Settings.

## Architecture

- `crates/availabyte-core` — Platform-agnostic compact arena tree (`NodeId`), squarified treemap & sunburst layout solvers, search query DSL, Smart Insights & system item explainer, parallel BLAKE3 duplicate finder, snapshot diffing, and persisted settings.
- `crates/availabyte-platform` — Cross-platform OS abstraction (`list_volumes`, `scan_path`, `move_to_trash`, `reveal_in_file_manager`, `pick_folder`) with Windows NTFS `$MFT` + Win32 parallel walker and Unix/fallback implementations.
- `crates/availabyte-cli` — Companion CLI for benchmarks, automated scans, duplicate discovery, and snapshots.
- `crates/availabyte-app` — Native GPUI desktop application.

## Build & Run

Requires **Rust 1.100+** (Windows MSVC toolchain on Windows).

```powershell
# Run the native GPUI desktop app
cargo run -p availabyte-app

# Run the CLI
cargo run -p availabyte-cli -- drives
cargo run -p availabyte-cli -- scan C:\ --top 15
cargo run -p availabyte-cli -- dupes D:\Videos --min-size-mb 10

# Run tests across all crates
cargo test --workspace
```

## License

Licensed under the [Apache License, Version 2.0](LICENSE).
