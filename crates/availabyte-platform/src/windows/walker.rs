use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use availabyte_core::{DiskTree, NodeFlags, NodeId};
use windows_sys::Win32::Foundation::{ERROR_NO_MORE_FILES, FILETIME, GetLastError, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_COMPRESSED, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN,
    FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SPARSE_FILE, FILE_ATTRIBUTE_SYSTEM,
    FIND_FIRST_EX_LARGE_FETCH, FindClose, FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW,
    FindNextFileW, GetCompressedFileSizeW, WIN32_FIND_DATAW,
};

use crate::windows::volumes::{to_wide_null, volume_cluster_size};
use crate::{ScanProgress, ScanRequest, ScanStage};

pub fn scan_path(
    req: &ScanRequest,
    progress: &Arc<ScanProgress>,
    cancel: &Arc<AtomicBool>,
) -> anyhow::Result<DiskTree> {
    let start = Instant::now();
    progress.set_stage(ScanStage::Walking);

    let root_path = crate::normalize_scan_path(&req.path);
    let cluster_size = volume_cluster_size(&root_path).max(512);
    let mut tree = DiskTree::new_with_root(root_path.clone());
    tree.volume_total_bytes = req.volume_total_bytes;
    tree.volume_used_bytes = req.volume_used_bytes;
    tree.scan_mode_label = "Parallel Scan".to_string();

    let tree_mutex = Mutex::new(tree);
    let root_error: Mutex<Option<String>> = Mutex::new(None);

    rayon::scope(|s| {
        walk_dir_task(
            s,
            NodeId::ROOT,
            root_path,
            cluster_size,
            &tree_mutex,
            &root_error,
            progress,
            cancel,
        );
    });

    if let Ok(mut err) = root_error.lock()
        && let Some(msg) = err.take()
    {
        anyhow::bail!("{msg}");
    }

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

const REPARSE_TAG_NAME_SURROGATE_BIT: u32 = 0x2000_0000;

struct PendingEntry {
    name: String,
    path: PathBuf,
    is_dir: bool,
    skip_recurse: bool,
    logical_size: u64,
    allocated_size: u64,
    mtime_secs: i64,
    flags: NodeFlags,
}

#[allow(clippy::too_many_arguments)]
fn walk_dir_task<'scope>(
    scope: &rayon::Scope<'scope>,
    parent_id: NodeId,
    dir_path: PathBuf,
    cluster_size: u64,
    tree_mutex: &'scope Mutex<DiskTree>,
    root_error: &'scope Mutex<Option<String>>,
    progress: &'scope Arc<ScanProgress>,
    cancel: &'scope Arc<AtomicBool>,
) {
    if cancel.load(Ordering::Relaxed) {
        return;
    }

    let pattern_w = make_extended_search_pattern(&dir_path);
    let mut data: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
    let handle = unsafe {
        FindFirstFileExW(
            pattern_w.as_ptr(),
            FindExInfoBasic,
            (&mut data as *mut WIN32_FIND_DATAW).cast(),
            FindExSearchNameMatch,
            std::ptr::null(),
            FIND_FIRST_EX_LARGE_FETCH,
        )
    };

    if handle == INVALID_HANDLE_VALUE {
        let code = unsafe { GetLastError() };
        progress.errors.fetch_add(1, Ordering::Relaxed);
        if parent_id == NodeId::ROOT
            && let Ok(mut slot) = root_error.lock()
        {
            *slot = Some(format!(
                "Cannot open directory {} (Win32 error {code})",
                dir_path.display()
            ));
        }
        return;
    }

    let mut batch = Vec::with_capacity(32);
    let mut files_count = 0u64;
    let mut dirs_count = 0u64;
    let mut bytes_sum = 0u64;

    loop {
        if cancel.load(Ordering::Relaxed) {
            unsafe { FindClose(handle) };
            return;
        }

        let name_len = data
            .cFileName
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(data.cFileName.len());
        let name = String::from_utf16_lossy(&data.cFileName[..name_len]);

        if name != "." && name != ".." {
            let attrs = data.dwFileAttributes;
            let is_dir = (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0;
            let is_reparse = (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0;
            let is_cloud = (attrs
                & (FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS
                    | FILE_ATTRIBUTE_RECALL_ON_OPEN
                    | FILE_ATTRIBUTE_OFFLINE))
                != 0;
            let is_compressed = (attrs & FILE_ATTRIBUTE_COMPRESSED) != 0;
            let is_sparse = (attrs & FILE_ATTRIBUTE_SPARSE_FILE) != 0;

            let mut flags = NodeFlags::NONE;
            if is_dir {
                flags.insert(NodeFlags::IS_DIR);
            }
            if is_reparse {
                flags.insert(NodeFlags::IS_REPARSE);
            }
            if is_cloud {
                flags.insert(NodeFlags::IS_CLOUD_ONLY);
            }
            if is_compressed {
                flags.insert(NodeFlags::IS_COMPRESSED);
            }
            if (attrs & FILE_ATTRIBUTE_HIDDEN) != 0 {
                flags.insert(NodeFlags::IS_HIDDEN);
            }
            if (attrs & FILE_ATTRIBUTE_SYSTEM) != 0 {
                flags.insert(NodeFlags::IS_SYSTEM);
            }

            let entry_path = dir_path.join(&name);
            let logical_size = if is_dir {
                0
            } else {
                ((data.nFileSizeHigh as u64) << 32) | (data.nFileSizeLow as u64)
            };

            let allocated_size = if is_dir || is_cloud {
                0
            } else if is_compressed || is_sparse {
                compressed_file_size(&entry_path, logical_size)
            } else {
                round_up_cluster(logical_size, cluster_size)
            };

            let mtime_secs = filetime_to_unix_secs(data.ftLastWriteTime);

            if is_dir {
                dirs_count += 1;
            } else {
                files_count += 1;
                bytes_sum = bytes_sum.saturating_add(allocated_size);
            }

            batch.push(PendingEntry {
                name,
                path: entry_path,
                is_dir,
                skip_recurse: is_reparse && (data.dwReserved0 & REPARSE_TAG_NAME_SURROGATE_BIT) != 0,
                logical_size,
                allocated_size,
                mtime_secs,
                flags,
            });
        }

        let has_next = unsafe { FindNextFileW(handle, &mut data) != 0 };
        if !has_next {
            let err = unsafe { GetLastError() };
            if err != ERROR_NO_MORE_FILES {
                progress.errors.fetch_add(1, Ordering::Relaxed);
            }
            break;
        }
    }

    unsafe { FindClose(handle) };

    progress.files_scanned.fetch_add(files_count, Ordering::Relaxed);
    progress.dirs_scanned.fetch_add(dirs_count, Ordering::Relaxed);
    progress.bytes_scanned.fetch_add(bytes_sum, Ordering::Relaxed);

    let mut subdirs = Vec::new();
    if let Ok(mut tree) = tree_mutex.lock() {
        for item in batch {
            let id = tree.add_child(
                parent_id,
                &item.name,
                item.logical_size,
                item.allocated_size,
                item.mtime_secs,
                item.flags,
            );
            if item.is_dir && !item.skip_recurse {
                subdirs.push((id, item.path));
            }
        }
    }

    for (sub_id, sub_path) in subdirs {
        scope.spawn(move |s| {
            walk_dir_task(
                s,
                sub_id,
                sub_path,
                cluster_size,
                tree_mutex,
                root_error,
                progress,
                cancel,
            );
        });
    }
}

fn make_extended_search_pattern(dir: &Path) -> Vec<u16> {
    let raw = dir.to_string_lossy();
    let mut extended = if raw.starts_with(r"\\?\") {
        raw.into_owned()
    } else if let Some(rest) = raw.strip_prefix(r"\\") {
        format!(r"\\?\UNC\{rest}")
    } else {
        format!(r"\\?\{raw}")
    };
    if !extended.ends_with('\\') {
        extended.push('\\');
    }
    extended.push('*');
    to_wide_null(OsStr::new(&extended))
}

fn compressed_file_size(path: &Path, fallback: u64) -> u64 {
    let raw = path.to_string_lossy();
    let ext = if raw.starts_with(r"\\?\") {
        raw.into_owned()
    } else if let Some(rest) = raw.strip_prefix(r"\\") {
        format!(r"\\?\UNC\{rest}")
    } else {
        format!(r"\\?\{raw}")
    };
    let w = to_wide_null(OsStr::new(&ext));
    let mut high: u32 = 0;
    let low = unsafe { GetCompressedFileSizeW(w.as_ptr(), &mut high) };
    if low == u32::MAX {
        fallback
    } else {
        ((high as u64) << 32) | (low as u64)
    }
}

#[inline]
fn round_up_cluster(size: u64, cluster_size: u64) -> u64 {
    if size == 0 {
        return 0;
    }
    let rem = size % cluster_size;
    if rem == 0 {
        size
    } else {
        size.saturating_add(cluster_size - rem)
    }
}

#[inline]
pub fn filetime_to_unix_secs(ft: FILETIME) -> i64 {
    let ticks = (((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)) as i64;
    if ticks <= 116_444_736_000_000_000 {
        return 0;
    }
    (ticks / 10_000_000) - 11_644_473_600
}
