use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Instant, UNIX_EPOCH};

use availabyte_core::{DiskTree, NodeFlags, NodeId};

use crate::{ScanProgress, ScanRequest, ScanStage};

#[allow(dead_code)]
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

    let mut tree = DiskTree::new_with_root(root_path.clone());
    tree.volume_total_bytes = req.volume_total_bytes;
    tree.volume_used_bytes = req.volume_used_bytes;
    tree.scan_mode_label = "Parallel Scan".to_string();

    let tree_mutex = Mutex::new(tree);

    rayon::scope(|s| {
        walk_dir_task(s, NodeId::ROOT, root_path, &tree_mutex, progress, cancel);
    });

    if cancel.load(Ordering::Relaxed) {
        anyhow::bail!("Scan cancelled");
    }

    progress.set_stage(ScanStage::Finalizing);
    let mut tree = tree_mutex
        .into_inner()
        .map_err(|_| anyhow::anyhow!("Tree mutex poisoned"))?;
    tree.finalize();
    tree.scan_duration_ms = start.elapsed().as_millis() as u64;
    tree.errors_count = progress.errors.load(Ordering::Relaxed);
    progress.set_stage(ScanStage::Done);
    Ok(tree)
}

fn walk_dir_task<'scope>(
    scope: &rayon::Scope<'scope>,
    parent_id: NodeId,
    dir_path: PathBuf,
    tree_mutex: &'scope Mutex<DiskTree>,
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
        mtime_secs: i64,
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
        let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
            progress.errors.fetch_add(1, Ordering::Relaxed);
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let is_dir = meta.is_dir();
        let size = if is_dir { 0 } else { meta.len() };
        let mtime_secs = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        if is_dir {
            dirs_count += 1;
        } else {
            files_count += 1;
            bytes_sum = bytes_sum.saturating_add(size);
        }

        batch.push(PendingEntry {
            name: entry.file_name().to_string_lossy().into_owned(),
            path: entry.path(),
            is_dir,
            logical_size: size,
            mtime_secs,
        });
    }

    progress.files_scanned.fetch_add(files_count, Ordering::Relaxed);
    progress.dirs_scanned.fetch_add(dirs_count, Ordering::Relaxed);
    progress.bytes_scanned.fetch_add(bytes_sum, Ordering::Relaxed);

    let mut subdirs = Vec::new();
    if let Ok(mut tree) = tree_mutex.lock() {
        for item in batch {
            let flags = if item.is_dir {
                NodeFlags::IS_DIR
            } else {
                NodeFlags::NONE
            };
            let id = tree.add_child(
                parent_id,
                &item.name,
                item.logical_size,
                item.logical_size,
                item.mtime_secs,
                flags,
            );
            if item.is_dir {
                subdirs.push((id, item.path));
            }
        }
    }

    for (sub_id, sub_path) in subdirs {
        scope.spawn(move |s| {
            walk_dir_task(s, sub_id, sub_path, tree_mutex, progress, cancel);
        });
    }
}
