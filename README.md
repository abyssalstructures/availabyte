<p align="center">
  <img src="./crates/availabyte-app/assets/icon.png" width="80" height="80" alt="Availabyte logo" />
</p>

<h1 align="center">Availabyte</h1>

<p align="center">A fast, accurate, native Rust disk space analyzer.</p>

<p align="center">
  <a href="#download"><strong>Download</strong></a> ·
  <a href="#what-you-get">Features</a> ·
  <a href="#command-line">CLI</a> ·
  <a href="#build-from-source">Build from Source</a> ·
  <a href="#architecture">Architecture</a> ·
  <a href="./LICENSE">License</a>
</p>

<p align="center">
  <a href="https://buymeacoffee.com/abyssalstructures">
    <img src="https://img.shields.io/badge/Buy%20Me%20a%20Coffee-FFDD00?style=for-the-badge&logo=buy-me-a-coffee&logoColor=000000" height="28" alt="Buy Me a Coffee" />
  </a>
</p>

Availabyte scans drives and directories in seconds, renders them with a hardware-accelerated **GPUI** desktop interface, and pairs with a standalone **CLI** for scripted analysis and snapshot diffing.

Every number separates true physical storage (**Size on Disk**) from apparent size (**Logical Size**), accounting for cloud-only placeholders, hardlinks, compression, and sparse files so you never delete the wrong thing based on misleading byte counts.

## What you get

- **Sub-second NTFS `$MFT` scanning.** When run elevated on Windows NTFS volumes, Availabyte reads the raw Master File Table sequentially, falling back automatically to parallel Win32 (`FindFirstFileExW`) or parallel Unix directory traversal.
- **True disk-space accuracy.** Distinguishes **Size on Disk (Allocated)** from **Logical Size**, identifies cloud-only placeholders (such as OneDrive Files On-Demand and macOS `SF_DATALESS` at `0 B` on disk), deduplicates hardlinks, detects compressed and sparse files, and estimates hidden/VSS space.
- **Hardware-accelerated GPUI interface.** Dark and Light themes, interactive Sunburst and flat Squarified Treemap views, virtualized file table, resizable panes, and instant search filtering (`Ctrl+K` / `⌘K`).
- **Folder navigation.** Open a folder in either chart, then select **↑ Up one level** above the chart or press **Backspace** to return to its parent. In Sunburst you can also click the center. Navigation stops at the folder or drive you scanned.
- **Large folder breakdowns.** Both charts group entries that are too small or too numerous to draw individually. Hover over **Other** to see the combined size and item count. The table still lists the individual entries.
- **Actionable cleanup.** **Smart Insights** groups [cache suggestions by type](#review-cache-suggestions) and flags large cold files and old installers. A parallel **BLAKE3 Duplicate Finder** locates exact duplicates. **Snapshots & Diff** compares folder growth over time.
- **Safe by default.** Scanning is strictly read-only. Cleanup uses an explicit staging tray with confirmation before sending items to the OS Recycle Bin or Trash rather than deleting permanently.
- **Companion CLI.** Run `availabyte` from a terminal for drive inventory, `--json` scan reports, duplicate discovery, and saved snapshots.
- **Open source.** Pure Rust and licensed under the [Apache License 2.0](./LICENSE).

## Download

Pre-built binaries are published on [GitHub Releases](https://github.com/abyssalstructures/availabyte/releases). **Windows** is the primary release target; **macOS** and **Linux** builds live on their respective `experimental/*` branches while cross-platform polish continues.

| Platform | Status | Release | Notes |
| --- | --- | --- | --- |
| Windows (`x86_64`) | **Primary** | [v0.3.1](https://github.com/abyssalstructures/availabyte/releases/tag/v0.3.1) | Built from `master`. Portable ZIP (`availabyte-app.exe` + `availabyte.exe`). Run elevated to enable raw NTFS `$MFT` acceleration. |
| macOS (`arm64`) | **Experimental** | [v0.3.1-macos-exp.1](https://github.com/abyssalstructures/availabyte/releases/tag/v0.3.1-macos-exp.1) | Built from `experimental/macos`. Ad-hoc signed `Availabyte.app` + CLI ZIP. See first-launch note below. |
| Linux (`x86_64`) | **Experimental** | [v0.3.1-linux-exp.1](https://github.com/abyssalstructures/availabyte/releases/tag/v0.3.1-linux-exp.1) | Built from `experimental/linux`. Ubuntu 24.04 (`glibc 2.39+`), Wayland & X11. Includes `./install.sh` for `~/.local/bin` + desktop entry. |

### Platform notes

- **Windows:** Extract the ZIP anywhere and launch `availabyte-app.exe`. If Windows SmartScreen warns on an unsigned binary, choose **More info → Run anyway**, or use **Settings → Relaunch as Administrator** inside the app when you want `$MFT` scanning.
- **macOS (Experimental):** The archive is ad-hoc signed without Apple notarization. After extracting `Availabyte.app` (or moving it to `/Applications`), clear quarantine once before opening:
  ```sh
  xattr -cr Availabyte.app
  ```
  Grant **Full Disk Access** in System Settings → Privacy & Security if you want complete visibility into protected system directories.
- **Linux (Experimental):** Supports native Wayland (with CSD titlebar controls) and X11 (`--features wayland,x11`), requiring a working Vulkan driver (`libvulkan1` / Mesa or vendor ICD). Extract the `.tar.gz` and run `./availabyte-app` directly, or install user-wide with `./install.sh`.

## Command line

The `availabyte` CLI shares the same scanning engine, snapshot format, and duplicate detector as the desktop app:

```sh
# List detected drives and MFT acceleration support
availabyte drives

# Scan a path and show the top 15 entries (use C:\ on Windows)
availabyte scan . --top 15

# Run a filtered scan and emit JSON (modes: auto, mft, walk)
availabyte scan . --mode auto --query ">500mb ext:mp4 age:>6m" --json

# Show the largest archives under Downloads, skipping cache folders
availabyte scan . --query "ext:zip in:downloads -in:cache" --top 20

# Find exact duplicate files (10 MiB minimum threshold)
availabyte dupes . --min-size-mb 10

# Save, list, and diff snapshots over time
availabyte snapshot save .
availabyte snapshot list
availabyte snapshot diff <old_id> <new_id>
```

*(Experimental macOS and Linux builds also accept `availabyte volumes` as an alias for `drives`.)*

Filtered scans print full paths so you can tell files with the same name apart. JSON reports include `total_matches` before the `--top` limit. With an empty query this counts the immediate children of the scan root. Use `--top 0 --json` for totals without a list of entries.

Duplicate groups list the newest copy first. Ties go to the first path in lexical order. Estimated savings add up the space on disk used by the remaining copies, which can differ from their logical sizes. **Stage Extras (Keep Newest)** unstages the newest file if needed. If a parent folder is staged, choose **Unstage folder** in the warning before staging the extras. Moving files to the OS trash may not free space until you empty it.

## Review cache suggestions

Select **Review** beside a suggestion to see its paths, sizes, and what removing the folders could affect. Smart Insights groups folders of at least 5 MiB by type and names the sources found in your scan. Each group initially shows up to 40 paths. **Show more** reveals the next batch. The group staging button applies only to the paths shown.

Choose **Exclude type** to leave that type out of Overview, the review total, and the CLI's Smart Insights list across all drives. This also unstages matching folders, their contents, and any staged parent that would remove them, even if a folder is below the display threshold. Excluded groups stay available in **Smart Insights** for inspection. **Include type** restores suggestions without staging anything. To manage all types, go to **Settings → Cleanup & Safety → Cache suggestions**. Exclusions leave search results and manual file selection available.

**Local LLM caches are excluded by default.** Availabyte recognizes model stores by their folder layout, including `.ollama/models`, `.lmstudio/models`, `lm-studio/models`, and Hugging Face `hub/models--…` repositories. It also recognizes `llama.cpp` folders under `.cache`, `AppData/Local`, or `Library/Caches`. Custom storage paths may go unrecognized. Check the paths before staging, especially if you keep your own models.

Smart Insights keeps package stores together. For example, `node_modules` inside Yarn's download cache follows the **Package downloads** setting, and bytecode inside a virtual environment follows **Python environments**. Model stores always stay separate. Shared folders such as `.cache`, `.gradle`, and `.nuget` are never suggested as a whole.

On macOS, Smart Insights also groups `Xcode/DerivedData`, CocoaPods dependencies, and Carthage caches. It recognizes `Pods` folders with a `Manifest.lock`, `Carthage/Build`, and downloads under `Library/Caches/CocoaPods` and `Library/Caches/org.carthage.CarthageKit`. It leaves Carthage source checkouts alone.

## Search query syntax

Type in the search bar (`Ctrl+K` or `⌘K`) or pass `--query` to `availabyte scan`. Search covers the current folder and its descendants. The desktop initially shows the largest 500 matches and reports the full count. Use **Show more** to expand the list. Each row shows the containing folder, and hovering over the name shows the full path.

Combine filters with spaces. All conditions must hold, except that multiple extensions are alternatives. The `>` and `<` operators exclude the boundary. Use `>=` and `<=` to include it.

| Filter | Examples | Meaning |
| --- | --- | --- |
| Size bounds | `>500mb`, `<=10gb`, `>100k` | Use the selected desktop size metric or size on disk in the CLI. Units use powers of 1024. |
| Extension | `ext:mp4`, `ext:zip` | Match file extension (leading `.` optional) |
| Containing folder | `in:downloads`, `-in:cache` | Include or exclude entries by a substring of any parent folder name up to the scan root. |
| Age | `age:>6m`, `age:<=7d`, `age:>=1y` | Match time since last modification (`s`, `h`, `d`, `w`, `m`, `y`) |
| Type / Flag | `is:dir`, `is:file`, `is:cache`, `is:cloud` | Filter directories, files, recognized cache folders, or cloud placeholders |
| Name terms | `node_modules`, `backup` | Case-insensitive substring match against entry names |

## Keyboard shortcuts

| Shortcut | Action |
| --- | --- |
| `Ctrl+K` / `⌘K` | Focus search bar |
| `Ctrl+,` / `⌘,` | Open Settings |
| `1` / `2` | Switch between Sunburst and Treemap views |
| `Backspace` | Go up one folder in Overview when search is unfocused and no confirmation is open. On a Mac, use `⌫` (Delete). |
| `Esc` | Close confirmation modal or clear search |
| `Ctrl+Q` / `⌘Q` | Quit application (experimental Linux / macOS branches) |

## Build from source

Requires **Rust 1.100+** (`edition = "2024"`).

### Windows (`master`)

Requires the MSVC C++ build tools (`vswhere` / `rc.exe` / Windows SDK).

```powershell
cargo run -p availabyte-app
cargo test --workspace
```

### macOS (`experimental/macos`)

Requires Xcode Command Line Tools on Apple Silicon.

```sh
git checkout experimental/macos
cargo build --workspace
./packaging/macos/bundle.sh
open ./target/debug/Availabyte.app
```

### Linux (`experimental/linux`)

Install the X11, Wayland, Vulkan, and font system libraries (Ubuntu/Debian):

```sh
sudo apt-get update && sudo apt-get install -y \
  pkg-config libfontconfig1-dev libssl-dev libvulkan-dev \
  libwayland-dev libxcb1-dev libxcb-render0-dev libxcb-shape0-dev \
  libxcb-xfixes0-dev libxcb-xkb-dev libxkbcommon-dev libxkbcommon-x11-dev
```

Then build, run, or install user-wide:

```sh
git checkout experimental/linux
cargo build --workspace
./packaging/linux/smoke-test.sh
./packaging/linux/install-user.sh
```

## Architecture

| Crate | Purpose |
| --- | --- |
| [`crates/availabyte-core`](./crates/availabyte-core) | Platform-agnostic compact arena tree (`NodeId`), squarified treemap and sunburst solvers, query DSL parser, Smart Insights and system-path explainer, parallel BLAKE3 duplicate detector, snapshot diffs, and persisted settings. |
| [`crates/availabyte-platform`](./crates/availabyte-platform) | OS abstraction (`list_volumes`, `scan_path`, `move_to_trash`, `reveal_in_file_manager`, `pick_folder`) with Windows NTFS `$MFT` + parallel Win32 walker, plus APFS/Linux walkers on the experimental branches. |
| [`crates/availabyte-cli`](./crates/availabyte-cli) | Companion `availabyte` CLI for drive inspection, filtered JSON scans, duplicate sweeps, and snapshots. |
| [`crates/availabyte-app`](./crates/availabyte-app) | Native GPUI desktop application and visualizations. |

## Contributing

Pull requests are welcome against `master` (or against `experimental/macos` / `experimental/linux` for platform-branch work). Before opening a PR, please run:

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

CI automatically runs Linux and Windows checks on code changes, and runs macOS builds when `experimental/macos` or macOS-specific files change (or when a PR is labeled `ci:macos`).

## License

Availabyte is open-source software licensed under the [Apache License, Version 2.0](./LICENSE).
