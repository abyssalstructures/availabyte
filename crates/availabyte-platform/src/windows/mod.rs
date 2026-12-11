pub mod mft;
pub mod volumes;
pub mod walker;

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use availabyte_core::DiskTree;

use crate::{ScanProgress, ScanRequest};

pub fn scan_path(
    req: &ScanRequest,
    progress: &Arc<ScanProgress>,
    cancel: &Arc<AtomicBool>,
) -> anyhow::Result<DiskTree> {
    let normalized = crate::normalize_scan_path(&req.path);
    let normalized_req;
    let effective_req = if normalized != req.path {
        normalized_req = ScanRequest {
            path: normalized,
            ..req.clone()
        };
        &normalized_req
    } else {
        req
    };

    if effective_req.prefer_mft
        && volumes::is_elevated()
        && let Some(drive_letter) = volumes::ntfs_root_drive_letter(&effective_req.path)
        && let Ok(tree) = mft::scan_ntfs_mft(drive_letter, effective_req, progress, cancel)
    {
        return Ok(tree);
    }

    progress.reset();
    walker::scan_path(effective_req, progress, cancel)
}
