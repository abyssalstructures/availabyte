use std::collections::HashSet;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Instant, UNIX_EPOCH};

use availabyte_core::{DiskTree, NodeFlags, NodeId};

use crate::{ScanProgress, ScanRequest, ScanStage};

struct SharedWalkState {
    tree: DiskTree,
    seen_inodes: HashSet<(u64, u64)>,
}

pub fn scan_path(
    req: &ScanRequest,
    progress: &Arc<ScanProgress>,
    cancel: &Arc<AtomicBool>,
) -> anyhow::Result<DiskTree> {
    let start = Instant::now();
    progress.set_stage(ScanStage::Walking);

    let root_path = crate::normalize_scan_path(&req.path);
    if let Err(e) = std::fs::read_dir(&root_path) {
        anyhow::bail!("Cannot open directory {}: {e}", root_path.display());
    }

    let root_meta = std::fs::symlink_metadata(&root_path)
        .map_err(|e| anyhow::anyhow!("Cannot stat {}: {e}", root_path.display()))?;
    let root_dev = root_meta.dev();
    let scanning_fs_root = root_path == Path::new("/");

    let mut tree = DiskTree::new_with_root(root_path.clone());
    tree.volume_total_bytes = req.volume_total_bytes;
    tree.volume_used_bytes = req.volume_used_bytes;
    tree.scan_mode_label = "Parallel Scan".to_string();

    let state = Mutex::new(SharedWalkState {
        tree,
        seen_inodes: HashSet::new(),
    });

    rayon::scope(|s| {
        walk_dir_task(
            s,
            NodeId::ROOT,
            root_path,
            scanning_fs_root,
            root_dev,
            &state,
            progress,
            cancel,
        );
    });

    if cancel.load(Ordering::Relaxed) {
        anyhow::bail!("Scan cancelled");
    }

    progress.set_stage(ScanStage::Finalizing);
    let mut guard = state
        .into_inner()
        .map_err(|_| anyhow::anyhow!("Tree mutex poisoned"))?;
    guard.tree.finalize();
    guard.tree.scan_duration_ms = start.elapsed().as_millis() as u64;
    guard.tree.errors_count = progress.errors.load(Ordering::Relaxed);
    progress.set_stage(ScanStage::Done);
    Ok(guard.tree)
}

fn should_skip_root_virtual_path(path: &Path) -> bool {
    matches!(path.to_str(), Some("/proc" | "/sys" | "/dev" | "/run"))
}

#[allow(clippy::too_many_arguments)]
fn walk_dir_task<'scope>(
    scope: &rayon::Scope<'scope>,
    parent_id: NodeId,
    dir_path: PathBuf,
    scanning_fs_root: bool,
    root_dev: u64,
    state: &'scope Mutex<SharedWalkState>,
    progress: &'scope Arc<ScanProgress>,
    cancel: &'scope Arc<AtomicBool>,
) {
    if cancel.load(Ordering::Relaxed) {
        return;
    }

    let entries = match std::fs::read_dir(&dir_path) {
        Ok(rd) => rd,
        Err(_) => {
            progress.errors.fetch_add(1, Ordering::Relaxed);
            return;
        }
    };

    struct PendingEntry {
        name: String,
        path: PathBuf,
        is_dir: bool,
        logical_size: u64,
        allocated_size: u64,
        mtime_secs: i64,
        flags: NodeFlags,
        inode_key: Option<(u64, u64)>,
    }

    let mut batch = Vec::new();
    let mut files_count = 0u64;
    let mut dirs_count = 0u64;
    let mut bytes_sum = 0u64;

    for entry in entries {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        let Ok(entry) = entry else {
            progress.errors.fetch_add(1, Ordering::Relaxed);
            continue;
        };
        let entry_path = entry.path();
        if scanning_fs_root && should_skip_root_virtual_path(&entry_path) {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(&entry_path) else {
            progress.errors.fetch_add(1, Ordering::Relaxed);
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let is_dir = meta.is_dir();
        if is_dir && meta.dev() != root_dev {
            continue;
        }

        let mtime_secs = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        let mut flags = if is_dir {
            NodeFlags::IS_DIR
        } else {
            NodeFlags::NONE
        };

        let (logical_size, allocated_size, inode_key) = if is_dir {
            (0u64, 0u64, None)
        } else {
            let logical = meta.len();
            let raw_alloc = meta.blocks().saturating_mul(512);
            if logical > 0 && raw_alloc < logical.saturating_sub(4096) {
                flags.insert(NodeFlags::IS_COMPRESSED);
            }
            let key = if meta.nlink() > 1 {
                Some((meta.dev(), meta.ino()))
            } else {
                None
            };
            (logical, raw_alloc, key)
        };

        if is_dir {
            dirs_count += 1;
        } else {
            files_count += 1;
        }

        batch.push(PendingEntry {
            name: entry.file_name().to_string_lossy().into_owned(),
            path: entry_path,
            is_dir,
            logical_size,
            allocated_size,
            mtime_secs,
            flags,
            inode_key,
        });
    }

    let mut subdirs = Vec::new();
    if let Ok(mut guard) = state.lock() {
        for mut item in batch {
            if !item.is_dir
                && let Some(key) = item.inode_key
                && !guard.seen_inodes.insert(key)
            {
                item.flags.insert(NodeFlags::IS_HARDLINK_DEDUPED);
                item.allocated_size = 0;
            }
            if !item.is_dir {
                bytes_sum = bytes_sum.saturating_add(item.allocated_size);
            }
            let id = guard.tree.add_child(
                parent_id,
                &item.name,
                item.logical_size,
                item.allocated_size,
                item.mtime_secs,
                item.flags,
            );
            if item.is_dir {
                subdirs.push((id, item.path));
            }
        }
    }

    progress.files_scanned.fetch_add(files_count, Ordering::Relaxed);
    progress.dirs_scanned.fetch_add(dirs_count, Ordering::Relaxed);
    progress.bytes_scanned.fetch_add(bytes_sum, Ordering::Relaxed);

    for (sub_id, sub_path) in subdirs {
        scope.spawn(move |s| {
            walk_dir_task(
                s,
                sub_id,
                sub_path,
                scanning_fs_root,
                root_dev,
                state,
                progress,
                cancel,
            );
        });
    }
}
