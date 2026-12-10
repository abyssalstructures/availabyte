use std::path::Path;

use crate::config::SizeMetric;
use crate::tree::{DiskTree, NodeId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InsightKind {
    DevCaches,
    LargeColdFiles,
    OldInstallers,
    HiddenSpace,
}

#[derive(Debug, Clone)]
pub struct InsightGroup {
    pub kind: InsightKind,
    pub title: String,
    pub subtitle: String,
    pub total_bytes: u64,
    pub items: Vec<NodeId>,
}

pub fn analyze_insights(
    tree: &DiskTree,
    root: NodeId,
    metric: SizeMetric,
    now_secs: i64,
) -> Vec<InsightGroup> {
    let mut dev_caches = Vec::new();
    let mut cold_files = Vec::new();
    let mut old_installers = Vec::new();

    let six_months_secs = 86_400 * 180;
    let one_year_secs = 86_400 * 365;
    let min_cache_bytes = 5 * 1024 * 1024;
    let min_cold_file_bytes = 250 * 1024 * 1024;
    let min_installer_bytes = 20 * 1024 * 1024;

    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        let node = tree.node(id);
        if node.is_removed() {
            continue;
        }
        let sz = tree.size_of(id, metric);

        if id != root && node.is_dir() && node.is_cache() {
            if sz >= min_cache_bytes {
                dev_caches.push((id, sz));
            }
            // Don't double-count nested caches inside an already-matched cache dir
            continue;
        }

        if node.is_dir() {
            let mut cur = node.first_child;
            while !cur.is_none() {
                stack.push(cur);
                cur = tree.node(cur).next_sibling;
            }
            continue;
        }

        if node.is_cloud_only() {
            continue;
        }

        let age = if node.mtime_secs > 0 {
            now_secs.saturating_sub(node.mtime_secs)
        } else {
            0
        };
        let lower_name = tree.name(id).to_ascii_lowercase();
        let is_installer = matches!(
            lower_name.rsplit_once('.').map(|(_, e)| e),
            Some("exe" | "msi" | "msix" | "iso" | "dmg" | "deb" | "rpm")
        );

        if is_installer && age >= one_year_secs && sz >= min_installer_bytes {
            old_installers.push((id, sz));
        } else if age >= six_months_secs && sz >= min_cold_file_bytes {
            cold_files.push((id, sz));
        }
    }

    dev_caches.sort_by_key(|a| std::cmp::Reverse(a.1));
    cold_files.sort_by_key(|a| std::cmp::Reverse(a.1));
    old_installers.sort_by_key(|a| std::cmp::Reverse(a.1));

    let mut groups = Vec::new();
    if !dev_caches.is_empty() {
        let total_bytes: u64 = dev_caches.iter().map(|x| x.1).sum();
        groups.push(InsightGroup {
            kind: InsightKind::DevCaches,
            title: "Dev & Shader Caches".to_string(),
            subtitle: format!(
                "{} rebuildable folders (node_modules, target, .venv, caches)",
                dev_caches.len()
            ),
            total_bytes,
            items: dev_caches.into_iter().take(100).map(|x| x.0).collect(),
        });
    }

    if !cold_files.is_empty() {
        let total_bytes: u64 = cold_files.iter().map(|x| x.1).sum();
        groups.push(InsightGroup {
            kind: InsightKind::LargeColdFiles,
            title: "Large Cold Files (>250 MB, 6+ mo)".to_string(),
            subtitle: format!("{} large files untouched for over 6 months", cold_files.len()),
            total_bytes,
            items: cold_files.into_iter().take(100).map(|x| x.0).collect(),
        });
    }

    if !old_installers.is_empty() {
        let total_bytes: u64 = old_installers.iter().map(|x| x.1).sum();
        groups.push(InsightGroup {
            kind: InsightKind::OldInstallers,
            title: "Old Installers & Disk Images (>1 yr)".to_string(),
            subtitle: format!("{} legacy .exe/.msi/.iso packages", old_installers.len()),
            total_bytes,
            items: old_installers.into_iter().take(100).map(|x| x.0).collect(),
        });
    }

    let hidden = tree.hidden_space_bytes();
    if root == NodeId::ROOT && hidden > 64 * 1024 * 1024 {
        groups.push(InsightGroup {
            kind: InsightKind::HiddenSpace,
            title: "Hidden / Shadow Copy / Restricted Space".to_string(),
            subtitle: "Volume Shadow Copies (VSS), other-user Recycle Bin, or restricted system areas".to_string(),
            total_bytes: hidden,
            items: Vec::new(),
        });
    }

    groups
}

#[derive(Debug, Clone, Copy)]
pub struct SystemExplanation {
    pub title: &'static str,
    pub summary: &'static str,
    pub safety: &'static str,
    pub tip: &'static str,
}

pub fn explain_item(name: &str, full_path: &Path) -> Option<SystemExplanation> {
    let lower = name.to_ascii_lowercase();
    let path_lower = full_path.to_string_lossy().to_ascii_lowercase();

    match lower.as_str() {
        "winsxs" => Some(SystemExplanation {
            title: "Windows Component Store (WinSxS)",
            summary: "Stores Windows update components and system files. Many entries are NTFS hardlinks to System32 rather than duplicate disk usage.",
            safety: "Do NOT delete manually.",
            tip: "Run `dism /Online /Cleanup-Image /StartComponentCleanup` in an elevated terminal to safely trim superseded updates.",
        }),
        "hiberfil.sys" => Some(SystemExplanation {
            title: "Windows Hibernation File (hiberfil.sys)",
            summary: "Reserves RAM contents on disk for Hibernation and Windows Fast Startup.",
            safety: "Protected OS file — cannot be deleted directly.",
            tip: "Disable hibernation with `powercfg /h off` (or shrink with `powercfg /h /type reduced`) in an admin terminal.",
        }),
        "pagefile.sys" => Some(SystemExplanation {
            title: "Windows Virtual Memory (pagefile.sys)",
            summary: "OS paging file backing virtual memory when RAM fills up and capturing crash dumps.",
            safety: "Managed by Windows — do not delete manually.",
            tip: "Adjust virtual memory limits under System Properties → Advanced → Performance → Virtual Memory.",
        }),
        "swapfile.sys" => Some(SystemExplanation {
            title: "Windows Modern App Swap (swapfile.sys)",
            summary: "Dedicated paging file used by Windows for suspended Universal Windows Apps.",
            safety: "Managed automatically by Windows.",
            tip: "Usually small; shrinks automatically when UWP apps are closed or virtual memory is adjusted.",
        }),
        "ext4.vhdx" => Some(SystemExplanation {
            title: "WSL2 / Docker Virtual Disk (ext4.vhdx)",
            summary: "Dynamic virtual hard disk storing your Linux distro or Docker Desktop containers/images. Sparse free blocks inside Linux aren't automatically returned to Windows.",
            safety: "Deleting wipes all containers/WSL data!",
            tip: "Run `docker system prune` inside Docker, then `wsl --shutdown` and `Optimize-VHD` / `diskpart compact vdisk` to reclaim space safely.",
        }),
        "system volume information" => Some(SystemExplanation {
            title: "System Volume Information (VSS & Restore Points)",
            summary: "Holds Volume Shadow Copies, System Restore points, and NTFS tracking databases.",
            safety: "Protected system folder.",
            tip: "Manage shadow copy quota cleanly via `vssadmin list shadowstorage` or Windows System Protection settings.",
        }),
        "$recycle.bin" => Some(SystemExplanation {
            title: "Windows Recycle Bin ($Recycle.Bin)",
            summary: "Contains deleted items held for recovery across user accounts on this drive.",
            safety: "Safe to empty once verified.",
            tip: "Empty Recycle Bin from Desktop or File Explorer to reclaim space permanently.",
        }),
        "node_modules" => Some(SystemExplanation {
            title: "JavaScript / Node Dependencies (node_modules)",
            summary: "Installed npm/pnpm/yarn packages for a project.",
            safety: "Safe to remove for inactive projects.",
            tip: "Can be restored anytime by running `npm install` / `pnpm install` inside the project.",
        }),
        "target" if path_lower.contains("rust") || path_lower.contains("cargo") || path_lower.contains("projects") => {
            Some(SystemExplanation {
                title: "Build Artifacts Directory (target/)",
                summary: "Compiled incremental debug/release build artifacts (commonly Cargo/Rust or Maven/Gradle).",
                safety: "Safe to delete — only contains rebuildable build outputs.",
                tip: "Delete `target/` for archived projects or run `cargo clean` to free gigabytes instantly.",
            })
        }
        "target" => Some(SystemExplanation {
            title: "Build Output Directory (target)",
            summary: "Often holds compiled Rust (`cargo`) or Java build artifacts that grow quickly during development.",
            safety: "Safe to remove if this is a code build folder (verify no custom assets live inside).",
            tip: "Run `cargo clean` in the repository root if it belongs to a Rust project.",
        }),
        ".venv" | "venv" => Some(SystemExplanation {
            title: "Python Virtual Environment",
            summary: "Isolated Python packages and interpreter binaries for a project.",
            safety: "Safe to delete when `requirements.txt` or `pyproject.toml` is present.",
            tip: "Recreate anytime with `python -m venv .venv` and reinstall packages.",
        }),
        _ => None,
    }
}
