#[cfg(not(any(windows, unix)))]
mod fallback_walker;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(all(unix, not(target_os = "macos")))]
mod unix;
#[cfg(unix)]
mod unix_walker;
#[cfg(windows)]
mod windows;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};

use availabyte_core::DiskTree;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriveKind {
    Fixed,
    Removable,
    Network,
    Other,
}

impl DriveKind {
    pub const fn badge(self) -> &'static str {
        match self {
            DriveKind::Fixed => "Local",
            DriveKind::Removable => "Removable",
            DriveKind::Network => "Network",
            DriveKind::Other => "Drive",
        }
    }
}

#[derive(Debug, Clone)]
pub struct VolumeInfo {
    pub mount_point: PathBuf,
    pub display_name: String,
    pub label: String,
    pub filesystem: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub used_bytes: u64,
    pub drive_kind: DriveKind,
    pub supports_mft: bool,
    pub is_cloud_virtual: bool,
}

impl VolumeInfo {
    pub fn kind_badge(&self) -> &'static str {
        if self.is_cloud_virtual {
            "Cloud"
        } else {
            self.drive_kind.badge()
        }
    }

    pub fn cloud_disclaimer(&self) -> Option<String> {
        if !self.is_cloud_virtual {
            return None;
        }
        let lower = format!(
            "{} {}",
            self.label.to_ascii_lowercase(),
            self.display_name.to_ascii_lowercase()
        );
        if lower.contains("google drive") {
            let cache_hint = if cfg!(target_os = "macos") {
                "Its local cache typically lives under ~/Library/CloudStorage or ~/Library/Application Support/Google/DriveFS."
            } else if cfg!(windows) {
                "Its local cache typically lives on C: (%LOCALAPPDATA%\\Google\\DriveFS)."
            } else {
                "Its local cache typically lives under ~/.cache or your cloud sync directory."
            };
            Some(format!(
                "Google Drive is a virtual cloud mount — reported space reflects cloud storage, not actual local disk consumption. {cache_hint}"
            ))
        } else {
            Some(
                "This appears to be a virtual cloud mount — reported capacity reflects cloud storage rather than local disk consumption, and cached files often reside on the main system drive."
                    .to_string(),
            )
        }
    }
}

pub fn normalize_scan_path(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let raw = path.to_string_lossy();
        let b = raw.as_bytes();
        if b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
            return PathBuf::from(format!("{raw}\\"));
        }
    }

    let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    #[cfg(windows)]
    {
        let raw = abs.to_string_lossy();
        let b = raw.as_bytes();
        if b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
            return PathBuf::from(format!("{raw}\\"));
        }
    }
    abs
}

pub fn detect_cloud_virtual(label: &str, display_name: &str) -> bool {
    let label_lower = label.trim().to_ascii_lowercase();
    if label_lower == "box" || label_lower == "mega" {
        return true;
    }
    let combined = format!("{label_lower} {}", display_name.to_ascii_lowercase());
    [
        "google drive",
        "onedrive",
        "dropbox",
        "pcloud",
        "box drive",
        "icloud",
        "megasync",
        "mega drive",
        "proton drive",
        "nextcloud",
    ]
    .iter()
    .any(|kw| combined.contains(kw))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ScanStage {
    Idle = 0,
    ReadingMft = 1,
    Walking = 2,
    Finalizing = 3,
    Done = 4,
}

impl ScanStage {
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => ScanStage::ReadingMft,
            2 => ScanStage::Walking,
            3 => ScanStage::Finalizing,
            4 => ScanStage::Done,
            _ => ScanStage::Idle,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            ScanStage::Idle => "Idle",
            ScanStage::ReadingMft => "Reading NTFS $MFT",
            ScanStage::Walking => "Scanning folders",
            ScanStage::Finalizing => "Building tree index",
            ScanStage::Done => "Complete",
        }
    }
}

#[derive(Debug, Default)]
pub struct ScanProgress {
    pub files_scanned: AtomicU64,
    pub dirs_scanned: AtomicU64,
    pub bytes_scanned: AtomicU64,
    pub errors: AtomicU64,
    pub stage: AtomicU8,
}

impl ScanProgress {
    pub fn set_stage(&self, stage: ScanStage) {
        self.stage.store(stage as u8, Ordering::Relaxed);
    }

    pub fn stage(&self) -> ScanStage {
        ScanStage::from_u8(self.stage.load(Ordering::Relaxed))
    }

    pub fn reset(&self) {
        self.files_scanned.store(0, Ordering::Relaxed);
        self.dirs_scanned.store(0, Ordering::Relaxed);
        self.bytes_scanned.store(0, Ordering::Relaxed);
        self.errors.store(0, Ordering::Relaxed);
        self.stage.store(ScanStage::Idle as u8, Ordering::Relaxed);
    }
}

#[derive(Debug, Clone)]
pub struct ScanRequest {
    pub path: PathBuf,
    pub prefer_mft: bool,
    pub volume_total_bytes: u64,
    pub volume_used_bytes: u64,
}

pub fn list_volumes() -> Vec<VolumeInfo> {
    #[cfg(windows)]
    {
        windows::volumes::list_volumes()
    }
    #[cfg(target_os = "macos")]
    {
        macos::list_volumes()
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        unix::list_volumes()
    }
    #[cfg(not(any(windows, unix)))]
    {
        Vec::new()
    }
}

pub fn is_elevated() -> bool {
    #[cfg(windows)]
    {
        windows::volumes::is_elevated()
    }
    #[cfg(target_os = "macos")]
    {
        macos::is_elevated()
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        unix::is_elevated()
    }
    #[cfg(not(any(windows, unix)))]
    {
        false
    }
}

pub fn relaunch_elevated() -> anyhow::Result<()> {
    #[cfg(windows)]
    {
        windows::volumes::relaunch_elevated()
    }
    #[cfg(not(windows))]
    {
        anyhow::bail!("Automatic elevation relaunch is only supported on Windows.")
    }
}

pub fn scan_path(
    req: &ScanRequest,
    progress: &Arc<ScanProgress>,
    cancel: &Arc<AtomicBool>,
) -> anyhow::Result<DiskTree> {
    progress.reset();

    #[cfg(windows)]
    {
        windows::scan_path(req, progress, cancel)
    }
    #[cfg(unix)]
    {
        unix_walker::scan_path(req, progress, cancel)
    }
    #[cfg(not(any(windows, unix)))]
    {
        fallback_walker::scan_path(req, progress, cancel)
    }
}

pub fn move_to_trash(paths: &[PathBuf]) -> Vec<(PathBuf, Result<(), String>)> {
    paths
        .iter()
        .map(|p| {
            let res = trash::delete(p).map_err(|e| e.to_string());
            (p.clone(), res)
        })
        .collect()
}

pub fn reveal_in_file_manager(path: &Path) -> anyhow::Result<()> {
    #[cfg(windows)]
    {
        windows::volumes::reveal_in_file_manager(path)
    }
    #[cfg(target_os = "macos")]
    {
        macos::reveal_in_file_manager(path)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        unix::reveal_in_file_manager(path)
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = path;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cloud_virtual_drive_detection() {
        assert!(detect_cloud_virtual("Google Drive", "Google Drive (G:)"));
        assert!(detect_cloud_virtual("Box Drive", "Box Drive (B:)"));
        assert!(!detect_cloud_virtual("Local Disk", "Local Disk (C:)"));
        assert!(!detect_cloud_virtual("Xbox Games", "Xbox Games (X:)"));
        assert!(!detect_cloud_virtual("Omega", "Omega (O:)"));

        let gdrive = VolumeInfo {
            mount_point: PathBuf::from("G:\\"),
            display_name: "Google Drive (G:)".to_string(),
            label: "Google Drive".to_string(),
            filesystem: "FAT32".to_string(),
            total_bytes: 100,
            free_bytes: 20,
            used_bytes: 80,
            drive_kind: DriveKind::Fixed,
            supports_mft: false,
            is_cloud_virtual: detect_cloud_virtual("Google Drive", "Google Drive (G:)"),
        };
        assert_eq!(gdrive.kind_badge(), "Cloud");
        let msg = gdrive.cloud_disclaimer().unwrap();
        assert!(msg.contains("virtual cloud mount"));
        #[cfg(windows)]
        {
            assert!(msg.contains("DriveFS"));
            assert!(msg.contains("C:"));
        }
        #[cfg(target_os = "macos")]
        {
            assert!(msg.contains("CloudStorage"));
        }
    }
}
