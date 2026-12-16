use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use availabyte_core::{
    DiskTree, DuplicateProgress, NodeId, QueryFilter, SearchParams, SizeMetric, analyze_insights,
    create_snapshot, diff_snapshots, find_duplicates, format_bytes, format_count,
    format_relative_time, format_signed_bytes, list_snapshots, load_settings, save_snapshot,
    search_tree_with_count,
};
use availabyte_platform::{
    ScanProgress, ScanRequest, is_elevated, list_volumes, normalize_scan_path, scan_path,
};
use clap::{Parser, Subcommand, ValueEnum};
use serde::Serialize;

#[derive(Parser)]
#[command(
    name = "availabyte",
    version,
    about = "Availabyte — High-speed open-source disk space analyzer CLI"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// List detected volumes and MFT acceleration status
    #[command(visible_alias = "volumes")]
    Drives,
    /// Scan a drive or folder and display disk usage breakdown
    Scan {
        /// Target drive root or directory path
        path: PathBuf,
        /// Scanning mode
        #[arg(long, value_enum, default_value_t = ScanModeArg::Auto)]
        mode: ScanModeArg,
        /// Number of top entries to show
        #[arg(long, default_value_t = 15)]
        top: usize,
        /// Search recursively (e.g. ">500mb ext:mp4 in:downloads -in:cache")
        #[arg(long, allow_hyphen_values = true)]
        query: Option<String>,
        /// Output machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// Scan a path and find exact duplicate files using BLAKE3
    Dupes {
        /// Target drive root or directory path
        path: PathBuf,
        /// Minimum file size in MiB to consider
        #[arg(long, default_value_t = 1)]
        min_size_mb: u64,
    },
    /// Manage compact directory snapshots and diffs
    Snapshot {
        #[command(subcommand)]
        action: SnapshotCmd,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum ScanModeArg {
    Auto,
    Mft,
    Walk,
}

#[derive(Subcommand)]
enum SnapshotCmd {
    /// Scan a path and save a snapshot
    Save { path: PathBuf },
    /// List saved snapshots
    List,
    /// Compare two saved snapshots by ID
    Diff { old_id: String, new_id: String },
}

#[derive(Serialize)]
struct JsonEntry {
    name: String,
    path: String,
    is_dir: bool,
    allocated_bytes: u64,
    logical_bytes: u64,
    file_count: u32,
}

#[derive(Serialize)]
struct JsonScanReport {
    root: String,
    mode: String,
    duration_ms: u64,
    files: u64,
    allocated_bytes: u64,
    logical_bytes: u64,
    errors_count: u64,
    arena_memory_bytes: usize,
    total_matches: usize,
    entries: Vec<JsonEntry>,
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Drives => cmd_drives(),
        Commands::Scan {
            path,
            mode,
            top,
            query,
            json,
        } => cmd_scan(path, mode, top, query, json),
        Commands::Dupes { path, min_size_mb } => cmd_dupes(path, min_size_mb),
        Commands::Snapshot { action } => cmd_snapshot(action),
    }
}

fn cmd_drives() -> anyhow::Result<()> {
    let elevated = is_elevated();
    let volumes = list_volumes();
    let privileges = match (cfg!(windows), elevated) {
        (true, true) => "Administrator (NTFS MFT Turbo ready)",
        (true, false) => "Standard User (Parallel Win32 fallback)",
        (false, true) => "Administrator",
        (false, false) => "Standard User",
    };
    println!("Availabyte — Privileges: {privileges}");
    println!();
    for v in volumes {
        let pct = if v.total_bytes > 0 {
            (v.used_bytes as f64 / v.total_bytes as f64) * 100.0
        } else {
            0.0
        };
        println!(
            "{:<24} [{:<5}] {:>9} / {:>9} ({:>5.1}%)  free: {:>9}  MFT: {}",
            v.display_name,
            v.filesystem,
            format_bytes(v.used_bytes),
            format_bytes(v.total_bytes),
            pct,
            format_bytes(v.free_bytes),
            if v.supports_mft { "Yes" } else { "No" }
        );
    }
    Ok(())
}

fn run_scan_with_volumes(path: &Path, prefer_mft: bool) -> anyhow::Result<DiskTree> {
    let normalized = normalize_scan_path(path);
    let volumes = list_volumes();
    let norm_str = normalized.to_string_lossy();
    let matched = volumes.into_iter().find(|v| {
        v.mount_point
            .to_string_lossy()
            .eq_ignore_ascii_case(norm_str.as_ref())
    });

    let req = ScanRequest {
        path: normalized,
        prefer_mft,
        volume_total_bytes: matched.as_ref().map(|v| v.total_bytes).unwrap_or(0),
        volume_used_bytes: matched.as_ref().map(|v| v.used_bytes).unwrap_or(0),
    };
    let progress = Arc::new(ScanProgress::default());
    let cancel = Arc::new(AtomicBool::new(false));
    scan_path(&req, &progress, &cancel)
}

fn cmd_scan(
    path: PathBuf,
    mode: ScanModeArg,
    top: usize,
    query: Option<String>,
    json: bool,
) -> anyhow::Result<()> {
    let prefer_mft = !matches!(mode, ScanModeArg::Walk);
    if matches!(mode, ScanModeArg::Mft) && !is_elevated() {
        eprintln!("Warning: --mode mft requested without Administrator privileges; falling back to parallel walker.");
    }

    let tree = run_scan_with_volumes(&path, prefer_mft)?;
    let now = unix_now();
    let root_node = tree.node(NodeId::ROOT);

    let filter = QueryFilter::parse(query.as_deref().unwrap_or_default());
    let results = search_tree_with_count(
        &tree,
        &filter,
        SearchParams {
            root: NodeId::ROOT,
            metric: SizeMetric::Allocated,
            now_secs: now,
            limit: top,
        },
    );
    let nodes = results.nodes;

    if json {
        let report = JsonScanReport {
            root: tree.root_path.to_string_lossy().into_owned(),
            mode: tree.scan_mode_label.clone(),
            duration_ms: tree.scan_duration_ms,
            files: root_node.file_count as u64,
            allocated_bytes: root_node.allocated_size,
            logical_bytes: root_node.logical_size,
            errors_count: tree.errors_count,
            arena_memory_bytes: tree.approx_memory_bytes(),
            total_matches: results.total_matches,
            entries: nodes
                .into_iter()
                .map(|id| {
                    let n = tree.node(id);
                    JsonEntry {
                        name: tree.name(id).to_string(),
                        path: tree.full_path(id).to_string_lossy().into_owned(),
                        is_dir: n.is_dir(),
                        allocated_bytes: n.allocated_size,
                        logical_bytes: n.logical_size,
                        file_count: n.file_count,
                    }
                })
                .collect(),
        };
        println!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(());
    }

    println!(
        "Scanned {} in {:.2}s ({})",
        tree.root_path.display(),
        tree.scan_duration_ms as f64 / 1000.0,
        tree.scan_mode_label
    );
    println!(
        "Total: {} on disk ({} logical) · {} files · {} nodes · Arena RAM: {}",
        format_bytes(root_node.allocated_size),
        format_bytes(root_node.logical_size),
        format_count(root_node.file_count as u64),
        format_count(tree.node_count() as u64),
        format_bytes(tree.approx_memory_bytes() as u64),
    );
    if tree.errors_count > 0 {
        println!("Skipped/inaccessible entries: {}", tree.errors_count);
    }

    println!();
    if filter.is_empty() {
        println!(
            "{:<36} {:<16} {:>12} {:>12}",
            "Name", "Category", "Size on Disk", "Modified"
        );
    } else {
        println!(
            "Showing {} of {} matches",
            format_count(nodes.len() as u64),
            format_count(results.total_matches as u64)
        );
        println!(
            "{:>12} {:>12}  {:<16} Path",
            "Size on Disk", "Modified", "Category"
        );
    }
    println!("{}", "-".repeat(80));
    for id in nodes {
        let n = tree.node(id);
        if !filter.is_empty() {
            println!(
                "{:>12} {:>12}  {:<16} {}{}",
                format_bytes(n.allocated_size),
                format_relative_time(n.mtime_secs, now),
                n.category.label(),
                if n.is_dir() { "[D] " } else { "" },
                tree.full_path(id).display()
            );
            continue;
        }
        let name = tree.name(id);
        let label = if n.is_dir() {
            format!("[D] {name}")
        } else {
            name.to_string()
        };
        println!(
            "{:<36} {:<16} {:>12} {:>12}",
            truncate(&label, 35),
            n.category.label(),
            format_bytes(n.allocated_size),
            format_relative_time(n.mtime_secs, now)
        );
    }

    let settings = load_settings();
    let mut insights = analyze_insights(&tree, NodeId::ROOT, SizeMetric::Allocated, now);
    insights.retain(|group| group.is_included(&settings));
    if !insights.is_empty() {
        println!();
        println!("Smart Insights:");
        for g in insights {
            println!(
                "  • {:<40} {:>10}  ({})",
                g.title,
                format_bytes(g.total_bytes),
                g.subtitle
            );
        }
    }

    Ok(())
}

fn cmd_dupes(path: PathBuf, min_size_mb: u64) -> anyhow::Result<()> {
    let min_bytes = min_size_mb
        .max(1)
        .checked_mul(1024 * 1024)
        .ok_or_else(|| anyhow::anyhow!("--min-size-mb is too large"))?;
    let tree = run_scan_with_volumes(&path, true)?;
    let cancel = AtomicBool::new(false);
    let progress = DuplicateProgress::default();
    let groups = find_duplicates(&tree, NodeId::ROOT, min_bytes, &cancel, &progress);

    let total_reclaimable = groups
        .iter()
        .map(|g| g.reclaimable_bytes)
        .fold(0, u64::saturating_add);
    println!(
        "Found {} duplicate {} · estimated {} reclaimable on disk (min size: {} MiB)",
        groups.len(),
        if groups.len() == 1 { "group" } else { "groups" },
        format_bytes(total_reclaimable),
        min_size_mb.max(1)
    );
    for (idx, g) in groups.iter().take(20).enumerate() {
        println!(
            "\n#{:<2} {} logical each · {} copies · extras use {} on disk · blake3:{}...",
            idx + 1,
            format_bytes(g.file_size),
            g.nodes.len(),
            format_bytes(g.reclaimable_bytes),
            &g.hash_hex[..12]
        );
        for (index, &id) in g.nodes.iter().enumerate() {
            let label = if index == 0 { "Keep " } else { "     " };
            println!("    {label}{}", tree.full_path(id).display());
        }
    }
    Ok(())
}

fn cmd_snapshot(action: SnapshotCmd) -> anyhow::Result<()> {
    match action {
        SnapshotCmd::Save { path } => {
            let tree = run_scan_with_volumes(&path, true)?;
            let snap = create_snapshot(&tree);
            let out = save_snapshot(&snap)?;
            println!(
                "Saved snapshot {} ({} on disk) -> {}",
                snap.id,
                format_bytes(snap.total_allocated),
                out.display()
            );
        }
        SnapshotCmd::List => {
            let snaps = list_snapshots();
            if snaps.is_empty() {
                println!("No saved snapshots yet.");
                return Ok(());
            }
            for s in snaps {
                println!(
                    "{}  {}  {}  ({} files)",
                    s.id,
                    s.root_path,
                    format_bytes(s.total_allocated),
                    format_count(s.file_count)
                );
            }
        }
        SnapshotCmd::Diff { old_id, new_id } => {
            let snaps = list_snapshots();
            let old = snaps
                .iter()
                .find(|s| s.id == old_id)
                .ok_or_else(|| anyhow::anyhow!("Snapshot {old_id} not found"))?;
            let new = snaps
                .iter()
                .find(|s| s.id == new_id)
                .ok_or_else(|| anyhow::anyhow!("Snapshot {new_id} not found"))?;
            let diff = diff_snapshots(old, new);
            println!("Net change: {}", format_signed_bytes(diff.net_delta));
            for entry in diff.entries.iter().take(30) {
                println!(
                    "  {:>12}  {}",
                    format_signed_bytes(entry.delta_bytes),
                    entry.rel_path
                );
            }
        }
    }
    Ok(())
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}
