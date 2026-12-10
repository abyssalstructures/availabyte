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
    if req.prefer_mft
        && volumes::is_elevated()
        && let Some(drive_letter) = volumes::ntfs_root_drive_letter(&req.path)
        && let Ok(tree) = mft::scan_ntfs_mft(drive_letter, req, progress, cancel)
    {
        return Ok(tree);
    }

    walker::scan_path(req, progress, cancel)
}
