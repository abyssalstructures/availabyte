use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use crate::cache::CacheType;
use crate::config::{AppSettings, SizeMetric};
use crate::tree::{DiskTree, NodeId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InsightKind {
    Cache(CacheType),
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

impl InsightGroup {
    /// Keep scan results independent of preferences, including cached scans.
    pub fn is_included(&self, settings: &AppSettings) -> bool {
        match self.kind {
            InsightKind::Cache(kind) => !settings.excluded_cache_types.contains(&kind),
            _ => true,
        }
    }
}

pub fn analyze_insights(
    tree: &DiskTree,
    root: NodeId,
    metric: SizeMetric,
    now_secs: i64,
) -> Vec<InsightGroup> {
    // A custom scan can start inside a cache. Its root is never a cleanup
    // target, and its files must not be suggested under another rule.
    if !tree.is_live(root) || CacheType::containing(&tree.full_path(root)).is_some() {
        return Vec::new();
    }
    let mut cold_files = Vec::new();
    let mut old_installers = Vec::new();

    // The cache index accounts for nested stores. Skip their subtrees here
    // so their files never resurface as installers or cold files.
    if tree.cache_type(root).is_some() {
        return Vec::new();
    }
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        let node = tree.node(id);
        let mut cur = node.first_child;
        while !cur.is_none() {
            let child = tree.node(cur);
            let child_id = cur;
            cur = child.next_sibling;
            if child.is_removed() {
                continue;
            }
            if child.is_dir() {
                if tree.cache_type(child_id).is_none() {
                    stack.push(child_id);
                }
            } else if !child.is_cloud_only() && child.mtime_secs > 0 {
                let age = now_secs.saturating_sub(child.mtime_secs);
                let size = tree.size_of(child_id, metric);
                if age >= 365 * 86_400
                    && size >= 20 * 1024 * 1024
                    && is_installer(tree.name(child_id))
                {
                    old_installers.push((child_id, size));
                } else if age >= 180 * 86_400 && size >= 250 * 1024 * 1024 {
                    cold_files.push((child_id, size));
                }
            }
        }
    }

    cold_files.sort_by_key(|a| std::cmp::Reverse(a.1));
    old_installers.sort_by_key(|a| std::cmp::Reverse(a.1));

    let mut groups = cache_groups(tree, root, metric);

    if !cold_files.is_empty() {
        let total_bytes: u64 = cold_files.iter().map(|x| x.1).sum();
        groups.push(InsightGroup {
            kind: InsightKind::LargeColdFiles,
            title: "Large Cold Files (>250 MB, 6+ mo)".to_string(),
            subtitle: format!(
                "{} {} last modified at least 6 months ago",
                cold_files.len(),
                if cold_files.len() == 1 {
                    "file"
                } else {
                    "files"
                }
            ),
            total_bytes,
            items: cold_files.into_iter().map(|x| x.0).collect(),
        });
    }

    if !old_installers.is_empty() {
        let total_bytes: u64 = old_installers.iter().map(|x| x.1).sum();
        groups.push(InsightGroup {
            kind: InsightKind::OldInstallers,
            title: "Old Installers & Disk Images (>1 yr)".to_string(),
            subtitle: format!(
                "{} {} at least a year old",
                old_installers.len(),
                if old_installers.len() == 1 {
                    "file"
                } else {
                    "files"
                }
            ),
            total_bytes,
            items: old_installers.into_iter().map(|x| x.0).collect(),
        });
    }

    let hidden = tree.hidden_space_bytes();
    if root == NodeId::ROOT && hidden > 64 * 1024 * 1024 {
        groups.push(InsightGroup {
            kind: InsightKind::HiddenSpace,
            title: "Hidden / Shadow Copy / Restricted Space".to_string(),
            subtitle:
                "Volume Shadow Copies (VSS), other-user Recycle Bin, or restricted system areas"
                    .to_string(),
            total_bytes: hidden,
            items: Vec::new(),
        });
    }

    groups
}

fn is_installer(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, ext)| {
        ["exe", "msi", "msix", "iso", "dmg", "deb", "rpm"]
            .iter()
            .any(|suffix| ext.eq_ignore_ascii_case(suffix))
    })
}

fn cache_groups(tree: &DiskTree, root: NodeId, metric: SizeMetric) -> Vec<InsightGroup> {
    let mut by_type: BTreeMap<CacheType, Vec<NodeId>> = BTreeMap::new();
    let mut mixed = HashSet::new();
    for (id, kind) in tree.cache_folders() {
        let mut parent = tree.node(id).parent;
        while !parent.is_none() && parent != root {
            if tree.cache_type(parent).is_some() {
                // Even a tiny protected store must block staging its parent.
                mixed.insert(parent);
            }
            parent = tree.node(parent).parent;
        }
        if parent == root && tree.size_of(id, metric) >= 5 * 1024 * 1024 {
            by_type.entry(kind).or_default().push(id);
        }
    }

    let mut groups = Vec::new();
    for (kind, mut items) in by_type {
        items.retain(|id| !mixed.contains(id));
        if items.is_empty() {
            continue;
        }
        items.sort_by_key(|&id| (std::cmp::Reverse(tree.size_of(id, metric)), id));
        let total_bytes = items
            .iter()
            .map(|&id| tree.size_of(id, metric))
            .fold(0, u64::saturating_add);
        let mut sources: Vec<_> = items
            .iter()
            .map(|&id| kind.source(tree.name(tree.node(id).parent), tree.name(id)))
            .collect();
        sources.sort_by_cached_key(|name| name.to_ascii_lowercase());
        sources.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        let count = items.len();
        let unit = if count == 1 { "folder" } else { "folders" };
        let names = sources.join(", ");
        groups.push(InsightGroup {
            kind: InsightKind::Cache(kind),
            title: kind.label().to_string(),
            subtitle: format!("{count} {unit} · {names}"),
            total_bytes,
            items,
        });
    }
    groups.sort_by_key(|group| std::cmp::Reverse(group.total_bytes));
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
        "deriveddata" => Some(SystemExplanation {
            title: "Xcode DerivedData (DerivedData)",
            summary: "Stores Xcode build intermediates, module caches, and prebuilt indexes for macOS/iOS projects.",
            safety: "Safe to delete — Xcode rebuilds cleanly on next compile.",
            tip: "Clean old derived build products regularly to reclaim tens of gigabytes.",
        }),
        "coresimulator" => Some(SystemExplanation {
            title: "Xcode iOS/watchOS Simulators (CoreSimulator)",
            summary: "Stores installed iOS, iPadOS, and watchOS simulator runtimes and virtual device disk images.",
            safety: "Avoid manual rm inside live devices — prune via `xcrun simctl`.",
            tip: "Run `xcrun simctl delete unavailable` to remove obsolete simulator images safely.",
        }),
        ".trash" => Some(SystemExplanation {
            title: "User Trash (~/.Trash)",
            summary: "Stores items moved to Trash on macOS or Linux that have not yet been permanently emptied.",
            safety: "Safe to empty once verified.",
            tip: "Empty Trash in Finder or your desktop file manager to reclaim space.",
        }),
        "mobilesync" => Some(SystemExplanation {
            title: "iPhone / iPad Local Backups (MobileSync)",
            summary: "Stores local iOS device backups managed by Finder.",
            safety: "Keep if you rely on local backups rather than iCloud.",
            tip: "Manage or remove old device backups from Finder → Manage Backups.",
        }),
        "caches" => Some(SystemExplanation {
            title: "Application Caches (Caches)",
            summary: "Regenerable application, browser, and package-manager caches (e.g. ~/Library/Caches or ~/.cache).",
            safety: "Mostly safe to trim inactive app caches; avoid deleting active runtime locks.",
            tip: "Inspect subfolders before staging large stale cache directories.",
        }),
        "homebrew" => Some(SystemExplanation {
            title: "Homebrew Package Store (Homebrew)",
            summary: "Stores installed Homebrew formulas, casks, and downloaded source bottles.",
            safety: "Safe to prune old versions with `brew cleanup`.",
            tip: "Run `brew cleanup -s` in Terminal to clear stale downloads and old kegs.",
        }),
        "node_modules" => Some(SystemExplanation {
            title: "JavaScript / Node Dependencies (node_modules)",
            summary: "Installed npm/pnpm/yarn packages for a project.",
            safety: "Safe to remove for inactive projects.",
            tip: "Can be restored anytime by running `npm install` / `pnpm install` inside the project.",
        }),
        "target"
            if path_lower.contains("rust")
                || path_lower.contains("cargo")
                || path_lower.contains("projects") =>
        {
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

    const MB: u64 = 1024 * 1024;
    const NOW: i64 = 500 * 86_400;

    fn dir(tree: &mut DiskTree, parent: NodeId, name: &str) -> NodeId {
        tree.add_child(parent, name, 0, 0, 1, NodeFlags::IS_DIR)
    }

    fn folder_with_file(tree: &mut DiskTree, parent: NodeId, name: &str, mb: u64) -> NodeId {
        let folder = dir(tree, parent, name);
        tree.add_child(folder, "data.bin", mb * MB, mb * MB, 1, NodeFlags::NONE);
        folder
    }

    fn group(groups: &[InsightGroup], kind: CacheType) -> &InsightGroup {
        groups
            .iter()
            .find(|g| g.kind == InsightKind::Cache(kind))
            .unwrap()
    }

    #[test]
    fn apple_developer_caches_require_context_and_can_be_excluded_separately() {
        let mut tree = DiskTree::new_with_root("home".into());
        let xcode = dir(&mut tree, NodeId::ROOT, "Xcode");
        let derived = folder_with_file(&mut tree, xcode, "DerivedData", 500);
        let pods = folder_with_file(&mut tree, NodeId::ROOT, "Pods", 100);
        tree.add_child(pods, "Manifest.lock", 1, 1, 1, NodeFlags::NONE);
        let library = dir(&mut tree, NodeId::ROOT, "Library");
        let caches = dir(&mut tree, library, "Caches");
        let downloads = folder_with_file(&mut tree, caches, "CocoaPods", 25);
        let frameworks = folder_with_file(&mut tree, caches, "org.carthage.CarthageKit", 12);
        let carthage = dir(&mut tree, NodeId::ROOT, "Carthage");
        let build = folder_with_file(&mut tree, carthage, "Build", 45);
        folder_with_file(&mut tree, carthage, "Checkouts", 70);
        let docs = dir(&mut tree, NodeId::ROOT, "Documents");
        folder_with_file(&mut tree, docs, "org.carthage.CarthageKit", 12);
        for name in ["Pods", "CocoaPods", "DerivedData", "Build", "Carthage"] {
            folder_with_file(&mut tree, docs, name, 30);
        }
        tree.finalize();
        let groups = analyze_insights(&tree, NodeId::ROOT, SizeMetric::Allocated, NOW);
        let mut settings = AppSettings::default();
        settings.excluded_cache_types.insert(CacheType::CocoaPods);
        assert_eq!(
            group(&groups, CacheType::CocoaPods).items,
            [pods, downloads]
        );
        assert!(!group(&groups, CacheType::CocoaPods).is_included(&settings));
        assert_eq!(group(&groups, CacheType::Xcode).items, [derived]);
        assert!(group(&groups, CacheType::Xcode).is_included(&settings));
        assert_eq!(
            group(&groups, CacheType::Carthage).items,
            [build, frameworks]
        );
    }

    #[test]
    fn groups_name_actual_matches_and_use_the_selected_metric() {
        let mut tree = DiskTree::new_with_root("scan".into());
        let dx = folder_with_file(&mut tree, NodeId::ROOT, "DXCache", 8);
        let gl = folder_with_file(&mut tree, NodeId::ROOT, "GLCache", 16);
        let python = folder_with_file(&mut tree, NodeId::ROOT, ".venv", 5);
        let removed = folder_with_file(&mut tree, NodeId::ROOT, "ShaderCache", 22);
        let small = dir(&mut tree, NodeId::ROOT, ".next");
        tree.add_child(small, "chunk.js", 50 * MB, 4 * MB, 1, NodeFlags::NONE);
        tree.finalize();
        tree.mark_removed(removed);

        let groups = analyze_insights(&tree, NodeId::ROOT, SizeMetric::Allocated, NOW);
        assert_eq!(groups.len(), 2);
        let shaders = group(&groups, CacheType::Shaders);
        assert_eq!(shaders.items, [gl, dx]);
        assert_eq!(shaders.total_bytes, 24 * MB);
        assert_eq!(shaders.subtitle, "2 folders · DXCache, GLCache");
        assert_eq!(
            group(&groups, CacheType::PythonEnvironments).items,
            [python]
        );
        let logical = analyze_insights(&tree, NodeId::ROOT, SizeMetric::Logical, NOW);
        assert_eq!(logical[0].items, [small]);
        assert_eq!(logical[0].total_bytes, 50 * MB);
    }

    #[test]
    fn shared_cache_homes_and_unrelated_model_directories_are_never_suggested() {
        let mut tree = DiskTree::new_with_root("home".into());
        dir(&mut tree, NodeId::ROOT, ".config");
        let shared = dir(&mut tree, NodeId::ROOT, ".cache");
        tree.add_child(shared, "CACHEDIR.TAG", 1, 1, 1, NodeFlags::NONE);
        let pip = folder_with_file(&mut tree, shared, "pip", 32);
        let hf = dir(&mut tree, shared, "huggingface");
        tree.add_child(hf, "token", 12, 12, 1, NodeFlags::NONE);
        let hub = dir(&mut tree, hf, "hub");
        let model = folder_with_file(&mut tree, hub, "models--demo--llm", 512);
        folder_with_file(&mut tree, hub, "datasets--demo--data", 20);
        let ollama = dir(&mut tree, NodeId::ROOT, ".OLLAMA");
        let ollama_models = folder_with_file(&mut tree, ollama, "Models", 1024);
        tree.add_child(
            ollama_models,
            "setup.exe",
            90 * MB,
            90 * MB,
            1,
            NodeFlags::NONE,
        );
        let lm = dir(&mut tree, NodeId::ROOT, ".lmstudio");
        let lm_models = folder_with_file(&mut tree, lm, "models", 256);
        let docs = dir(&mut tree, NodeId::ROOT, "Documents");
        folder_with_file(&mut tree, docs, "models", 42);
        folder_with_file(&mut tree, docs, "pip", 17);
        let large = tree.add_child(docs, "archive.zip", 520 * MB, 520 * MB, 1, NodeFlags::NONE);
        tree.finalize();
        let groups = analyze_insights(&tree, NodeId::ROOT, SizeMetric::Allocated, NOW);
        let models = group(&groups, CacheType::LocalModels);
        assert_eq!(models.items, [ollama_models, model, lm_models]);
        assert_eq!(
            models.subtitle,
            "3 folders · Hugging Face, LM Studio, Ollama"
        );
        assert_eq!(models.total_bytes, (1024 + 90 + 512 + 256) * MB);
        let mut settings = AppSettings::default();
        let included: Vec<_> = groups
            .iter()
            .filter(|g| g.is_included(&settings))
            .flat_map(|g| g.items.iter().copied())
            .collect();
        assert_eq!(included, [pip, large]);
        settings.excluded_cache_types.clear();
        assert!(models.is_included(&settings));
        assert!(!tree.node(shared).is_cache());
        assert!(tree.node(model).is_cache());
    }

    #[test]
    fn platform_cache_roots_protect_models_without_matching_source_checkouts() {
        for (home, base) in [
            ("home/.cache", "pip"),
            ("home/Library/Caches", "pip"),
            ("home/AppData/Local", "pnpm-cache"),
        ] {
            let mut tree = DiskTree::new_with_root(home.into());
            let models = dir(&mut tree, NodeId::ROOT, "llama.cpp");
            tree.add_child(models, "model.gguf", 512 * MB, 512 * MB, 1, NodeFlags::NONE);
            let download = folder_with_file(&mut tree, NodeId::ROOT, base, 12);
            tree.finalize();
            let groups = analyze_insights(&tree, NodeId::ROOT, SizeMetric::Allocated, NOW);
            assert_eq!(groups.len(), 2);
            let llms = group(&groups, CacheType::LocalModels);
            assert_eq!(llms.items, [models]);
            assert!(!llms.is_included(&AppSettings::default()));
            assert_eq!(
                group(&groups, CacheType::PackageDownloads).items,
                [download]
            );
            assert_eq!(
                CacheType::containing(&Path::new(home).join("llama.cpp/models")),
                Some(CacheType::LocalModels)
            );
        }
        let mut tree = DiskTree::new_with_root("home".into());
        let appdata = dir(&mut tree, NodeId::ROOT, "AppData");
        let local = dir(&mut tree, appdata, "Local");
        let yarn = dir(&mut tree, local, "Yarn");
        let cache = folder_with_file(&mut tree, yarn, "Cache", 45);
        folder_with_file(&mut tree, yarn, "bin", 45);
        let docs = dir(&mut tree, NodeId::ROOT, "Documents");
        for name in ["Local", "Caches", "Projects"] {
            let parent = dir(&mut tree, docs, name);
            folder_with_file(&mut tree, parent, "llama.cpp", 10);
        }
        tree.finalize();
        let groups = analyze_insights(&tree, NodeId::ROOT, SizeMetric::Allocated, NOW);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].items, [cache]);
        assert_eq!(groups[0].subtitle, "1 folder · Yarn");
    }

    #[test]
    fn source_names_are_deduplicated_case_insensitively() {
        let mut tree = DiskTree::new_with_root("home".into());
        let a = dir(&mut tree, NodeId::ROOT, "a");
        let b = dir(&mut tree, NodeId::ROOT, "b");
        folder_with_file(&mut tree, a, "DXCache", 12);
        folder_with_file(&mut tree, b, "dxcache", 6);
        tree.finalize();
        let groups = analyze_insights(&tree, NodeId::ROOT, SizeMetric::Allocated, NOW);
        assert_eq!(groups[0].subtitle, "2 folders · DXCache");
    }

    #[test]
    fn custom_scan_inside_a_model_store_does_not_suggest_old_weights() {
        for path in [
            "home/.ollama/models",
            "home/.ollama/models/blobs",
            "home/AppData/Local/llama.cpp",
            "home/Library/Caches/llama.cpp/snapshots",
            "home/.cache/huggingface/hub/models--lab--model/snapshots",
        ] {
            let mut tree = DiskTree::new_with_root(path.into());
            tree.add_child(
                NodeId::ROOT,
                "weights.bin",
                600 * MB,
                600 * MB,
                1,
                NodeFlags::NONE,
            );
            tree.finalize();
            assert!(analyze_insights(&tree, NodeId::ROOT, SizeMetric::Allocated, NOW).is_empty());
        }
    }

    #[test]
    fn nested_caches_neither_double_count_nor_hide_a_different_type() {
        let mut tree = DiskTree::new_with_root("scan".into());
        let outer = folder_with_file(&mut tree, NodeId::ROOT, "node_modules", 12);
        folder_with_file(&mut tree, outer, "node_modules", 15);
        let mixed = folder_with_file(&mut tree, NodeId::ROOT, ".next", 80);
        let ollama = dir(&mut tree, mixed, ".ollama");
        let models = folder_with_file(&mut tree, ollama, "models", 600);
        folder_with_file(&mut tree, models, "node_modules", 18);
        let nested = folder_with_file(&mut tree, NodeId::ROOT, ".turbo", 25);
        let home = dir(&mut tree, nested, ".lmstudio");
        folder_with_file(&mut tree, home, "models", 1);
        tree.finalize();
        let groups = analyze_insights(&tree, NodeId::ROOT, SizeMetric::Allocated, NOW);
        assert_eq!(groups.len(), 2);
        let dependencies = group(&groups, CacheType::NodeModules);
        assert_eq!(dependencies.items, [outer]);
        assert_eq!(dependencies.total_bytes, 27 * MB);
        assert_eq!(group(&groups, CacheType::LocalModels).items, [models]);

        tree.mark_removed(ollama);
        let refreshed = analyze_insights(&tree, NodeId::ROOT, SizeMetric::Allocated, NOW);
        assert_eq!(group(&refreshed, CacheType::WebBuilds).items, [mixed]);
        assert_eq!(group(&refreshed, CacheType::WebBuilds).total_bytes, 80 * MB);
        assert!(
            !refreshed
                .iter()
                .any(|g| g.kind == InsightKind::Cache(CacheType::LocalModels))
        );
    }

    #[test]
    fn standalone_web_builds_own_bundled_dependencies_but_never_models() {
        let mut tree = DiskTree::new_with_root("home".into());
        let next = folder_with_file(&mut tree, NodeId::ROOT, ".next", 25);
        let output = dir(&mut tree, next, "standalone");
        folder_with_file(&mut tree, output, "node_modules", 12);
        tree.finalize();
        let groups = analyze_insights(&tree, NodeId::ROOT, SizeMetric::Allocated, NOW);
        assert_eq!(groups.len(), 1);
        assert_eq!(group(&groups, CacheType::WebBuilds).items, [next]);
        assert_eq!(groups[0].total_bytes, 37 * MB);
        let home = dir(&mut tree, output, ".ollama");
        folder_with_file(&mut tree, home, "models", 1);
        tree.finalize();
        assert!(analyze_insights(&tree, NodeId::ROOT, SizeMetric::Allocated, NOW).is_empty());
    }

    #[test]
    fn dependency_stores_keep_their_internal_files_together() {
        let mut tree = DiskTree::new_with_root("home".into());
        let modules = folder_with_file(&mut tree, NodeId::ROOT, "node_modules", 300);
        let gyp = dir(&mut tree, modules, "node-gyp");
        let bytecode = dir(&mut tree, gyp, "__pycache__");
        tree.add_child(bytecode, "a.pyc", 4096, 4096, 1, NodeFlags::NONE);
        let cache = dir(&mut tree, NodeId::ROOT, ".cache");
        let yarn = dir(&mut tree, cache, "yarn");
        let v6 = dir(&mut tree, yarn, "v6");
        let package = dir(&mut tree, v6, "npm-example");
        folder_with_file(&mut tree, package, "node_modules", 12);
        let uv = folder_with_file(&mut tree, cache, "uv", 50);
        let ollama = dir(&mut tree, uv, ".ollama");
        folder_with_file(&mut tree, ollama, "models", 1);
        let python = folder_with_file(&mut tree, NodeId::ROOT, ".venv", 72);
        folder_with_file(&mut tree, python, "node_modules", 1);
        let target = folder_with_file(&mut tree, NodeId::ROOT, "target", 60);
        tree.add_child(NodeId::ROOT, "Cargo.toml", 512, 4096, 1, NodeFlags::NONE);
        folder_with_file(&mut tree, target, "__pycache__", 1);
        tree.finalize();

        let groups = analyze_insights(&tree, NodeId::ROOT, SizeMetric::Allocated, NOW);
        assert_eq!(group(&groups, CacheType::NodeModules).items, [modules]);
        assert_eq!(group(&groups, CacheType::PackageDownloads).items, [yarn]);
        assert_eq!(
            group(&groups, CacheType::PythonEnvironments).items,
            [python]
        );
        assert_eq!(group(&groups, CacheType::BuildOutputs).items, [target]);
        assert_eq!(groups.len(), 4);
    }

    #[test]
    fn virtual_environment_includes_its_own_bytecode() {
        let mut tree = DiskTree::new_with_root("project".into());
        let environment = folder_with_file(&mut tree, NodeId::ROOT, ".venv", 25);
        let package = dir(&mut tree, environment, "Lib");
        folder_with_file(&mut tree, package, "__pycache__", 2);
        let standalone = folder_with_file(&mut tree, NodeId::ROOT, "__pycache__", 9);
        tree.finalize();
        let groups = analyze_insights(&tree, NodeId::ROOT, SizeMetric::Allocated, NOW);
        assert_eq!(groups.len(), 2);
        assert_eq!(
            group(&groups, CacheType::PythonEnvironments).items,
            [environment]
        );
        assert_eq!(
            group(&groups, CacheType::PythonEnvironments).total_bytes,
            27 * MB
        );
        assert_eq!(
            group(&groups, CacheType::PythonBytecode).items,
            [standalone]
        );
    }

    #[test]
    fn only_specific_subfolders_of_package_and_model_homes_are_candidates() {
        let mut tree = DiskTree::new_with_root("home".into());
        let gradle = folder_with_file(&mut tree, NodeId::ROOT, ".gradle", 12);
        let nuget = folder_with_file(&mut tree, NodeId::ROOT, ".nuget", 12);
        let cache = folder_with_file(&mut tree, NodeId::ROOT, ".cache", 12);
        let builds = folder_with_file(&mut tree, gradle, "caches", 98);
        let packages = folder_with_file(&mut tree, nuget, "packages", 23);
        let llama = folder_with_file(&mut tree, cache, "llama.cpp", 550);
        let studio = dir(&mut tree, cache, "lm-studio");
        let models = folder_with_file(&mut tree, studio, "models", 700);
        for name in ["packages", "caches", "llama.cpp", "models--demo"] {
            folder_with_file(&mut tree, NodeId::ROOT, name, 30);
        }
        tree.finalize();
        let groups = analyze_insights(&tree, NodeId::ROOT, SizeMetric::Allocated, NOW);
        assert_eq!(groups.len(), 3);
        assert_eq!(group(&groups, CacheType::Gradle).items, [builds]);
        assert_eq!(group(&groups, CacheType::NuGet).items, [packages]);
        assert_eq!(
            group(&groups, CacheType::LocalModels).items,
            [models, llama]
        );
    }

    #[test]
    fn old_installers_and_cold_files_are_distinct_and_skip_cache_contents() {
        let mut tree = DiskTree::new_with_root("home".into());
        let root = NodeId::ROOT;
        let cache = dir(&mut tree, root, "node_modules");
        tree.add_child(cache, "setup.exe", 300 * MB, 300 * MB, 1, NodeFlags::NONE);
        let setup = tree.add_child(root, "setup.MSI", 300 * MB, 300 * MB, 1, NodeFlags::NONE);
        let video = tree.add_child(root, "clip.mov", 250 * MB, 250 * MB, 1, NodeFlags::NONE);
        tree.add_child(root, "new.exe", 400 * MB, 400 * MB, NOW, NodeFlags::NONE);
        tree.add_child(
            root,
            "online.zip",
            300 * MB,
            300 * MB,
            1,
            NodeFlags::IS_CLOUD_ONLY,
        );
        tree.finalize();
        let groups = analyze_insights(&tree, root, SizeMetric::Allocated, NOW);
        assert_eq!(groups.len(), 3);
        assert_eq!(groups[0].items, [cache]);
        assert_eq!(groups[1].kind, InsightKind::LargeColdFiles);
        assert_eq!(groups[1].items, [video]);
        assert_eq!(groups[2].kind, InsightKind::OldInstallers);
        assert_eq!(groups[2].items, [setup]);
    }

    #[test]
    fn every_cache_counted_in_a_large_group_is_reviewable() {
        let mut tree = DiskTree::new_with_root("scan".into());
        for i in 0..125 {
            let project = dir(&mut tree, NodeId::ROOT, &i.to_string());
            folder_with_file(&mut tree, project, "node_modules", 5);
        }
        tree.finalize();
        let groups = analyze_insights(&tree, NodeId::ROOT, SizeMetric::Allocated, NOW);
        let dependencies = group(&groups, CacheType::NodeModules);
        assert_eq!(dependencies.items.len(), 125);
        assert_eq!(dependencies.total_bytes, 625 * MB);
    }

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
        let manifest = tree.add_child(proj, "Cargo.toml", 512, 4096, 100, NodeFlags::NONE);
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
            .find(|g| g.kind == InsightKind::Cache(CacheType::BuildOutputs))
            .expect("expected build outputs");
        assert_eq!(cache_group.items, vec![proj_target]);
        assert!(!cache_group.items.contains(&docs_target));
        tree.mark_removed(manifest);
        assert!(tree.cache_folders().next().is_none());
        assert!(analyze_insights(&tree, NodeId::ROOT, SizeMetric::Allocated, 200).is_empty());
    }
}
