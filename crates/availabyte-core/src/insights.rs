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

        if id != root && node.is_dir() && (node.is_cache() || is_contextual_cache_dir(tree, id)) {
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
        let is_installer = tree.name(id).rsplit_once('.').is_some_and(|(_, ext)| {
            ext.eq_ignore_ascii_case("exe")
                || ext.eq_ignore_ascii_case("msi")
                || ext.eq_ignore_ascii_case("msix")
                || ext.eq_ignore_ascii_case("iso")
                || ext.eq_ignore_ascii_case("dmg")
                || ext.eq_ignore_ascii_case("deb")
                || ext.eq_ignore_ascii_case("rpm")
        });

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

fn has_child_named(tree: &DiskTree, dir_id: NodeId, target_name: &str) -> bool {
    let mut cur = tree.node(dir_id).first_child;
    while !cur.is_none() {
        let child = tree.node(cur);
        if !child.is_removed() && tree.name(cur).eq_ignore_ascii_case(target_name) {
            return true;
        }
        cur = child.next_sibling;
    }
    false
}

fn is_contextual_cache_dir(tree: &DiskTree, id: NodeId) -> bool {
    let name = tree.name(id);
    let parent = tree.node(id).parent;

    if name.eq_ignore_ascii_case("target") {
        let sibling_marker = !parent.is_none()
            && (has_child_named(tree, parent, "Cargo.toml")
                || has_child_named(tree, parent, "pom.xml"));
        return sibling_marker
            || has_child_named(tree, id, ".rustc_info.json")
            || has_child_named(tree, id, "CACHEDIR.TAG");
    }

    if name.eq_ignore_ascii_case(".cache") || name.eq_ignore_ascii_case("build_cache") {
        if has_child_named(tree, id, "CACHEDIR.TAG") {
            return true;
        }
        if !parent.is_none() {
            let parent_name = tree.name(parent);
            return parent_name.eq_ignore_ascii_case("appdata")
                || parent_name.eq_ignore_ascii_case("local")
                || parent_name.eq_ignore_ascii_case("caches")
                || has_child_named(tree, parent, ".config")
                || has_child_named(tree, parent, ".local");
        }
    }

    false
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
        "journal" => Some(SystemExplanation {
            title: "systemd Journal Logs (/var/log/journal)",
            summary: "Stores structured persistent system and service logs managed by systemd-journald.",
            safety: "Do NOT delete active files manually — vacuum cleanly via journalctl.",
            tip: "Run `sudo journalctl --vacuum-size=200M` to cap journal disk usage safely.",
        }),
        "docker" => Some(SystemExplanation {
            title: "Docker Engine Data (/var/lib/docker)",
            summary: "Stores container writable layers, images, volumes, and buildx caches.",
            safety: "Do NOT delete manually while Docker is running.",
            tip: "Run `docker system df` and `docker system prune` (or `docker builder prune`) to reclaim space cleanly.",
        }),
        "flatpak" => Some(SystemExplanation {
            title: "Flatpak App Runtimes (flatpak)",
            summary: "Stores sandboxed Linux applications, shared runtimes, and OSTree repo objects.",
            safety: "Avoid deleting manually — use the `flatpak` CLI.",
            tip: "Run `flatpak uninstall --unused` to remove orphaned runtimes safely.",
        }),
        "snap" => Some(SystemExplanation {
            title: "Snap Packages (snap)",
            summary: "Stores compressed snap revisions and app user data.",
            safety: "Managed by snapd — avoid manual edits inside /var/lib/snapd.",
            tip: "Remove disabled old revisions cleanly or lower `refresh.retain` via `snap set system refresh.retain=2`.",
        }),
        "trash" | ".trash" => Some(SystemExplanation {
            title: "Linux Desktop Trash (~/.local/share/Trash)",
            summary: "Contains items moved to Trash following the FreeDesktop Trash specification.",
            safety: "Safe to empty once verified.",
            tip: "Empty Trash in your file manager (`trash-empty` CLI if installed) to free space.",
        }),
        "apt" => Some(SystemExplanation {
            title: "APT Package Cache (/var/cache/apt)",
            summary: "Stores downloaded `.deb` package archives and APT package lists.",
            safety: "Downloaded package archives in `/var/cache/apt/archives` can be cleared cleanly.",
            tip: "Run `sudo apt clean` or `sudo apt autoclean` to clear cached `.deb` installers.",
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

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::tree::NodeFlags;

    #[test]
    fn target_dir_requires_build_context() {
        let mut tree = DiskTree::new_with_root(PathBuf::from("C:\\"));
        let docs = tree.add_child(NodeId::ROOT, "Documents", 0, 0, 100, NodeFlags::IS_DIR);
        let docs_target = tree.add_child(docs, "target", 0, 0, 100, NodeFlags::IS_DIR);
        tree.add_child(
            docs_target,
            "campaign.pdf",
            10 * 1024 * 1024,
            10 * 1024 * 1024,
            100,
            NodeFlags::NONE,
        );

        let proj = tree.add_child(NodeId::ROOT, "MyCrate", 0, 0, 100, NodeFlags::IS_DIR);
        tree.add_child(proj, "Cargo.toml", 512, 4096, 100, NodeFlags::NONE);
        let proj_target = tree.add_child(proj, "target", 0, 0, 100, NodeFlags::IS_DIR);
        tree.add_child(
            proj_target,
            "debug.rlib",
            12 * 1024 * 1024,
            12 * 1024 * 1024,
            100,
            NodeFlags::NONE,
        );
        tree.finalize();

        let groups = analyze_insights(&tree, NodeId::ROOT, SizeMetric::Allocated, 200);
        let cache_group = groups
            .iter()
            .find(|g| g.kind == InsightKind::DevCaches)
            .expect("expected DevCaches group");
        assert_eq!(cache_group.items, vec![proj_target]);
        assert!(!cache_group.items.contains(&docs_target));
    }
}
