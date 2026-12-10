use std::path::{Path, PathBuf};

use crate::{DriveKind, VolumeInfo};

pub fn list_volumes() -> Vec<VolumeInfo> {
    let mut out = Vec::new();
    let root = PathBuf::from("/");
    out.push(VolumeInfo {
        mount_point: root.clone(),
        display_name: "System Root (/)".to_string(),
        label: "Root".to_string(),
        filesystem: if cfg!(target_os = "macos") {
            "APFS".to_string()
        } else {
            "Unix".to_string()
        },
        total_bytes: 0,
        free_bytes: 0,
        used_bytes: 0,
        drive_kind: DriveKind::Fixed,
        supports_mft: false,
        is_cloud_virtual: false,
    });
    if let Some(home) = std::env::var_os("HOME") {
        let p = PathBuf::from(home);
        if p != root {
            out.push(VolumeInfo {
                mount_point: p,
                display_name: "Home Directory".to_string(),
                label: "Home".to_string(),
                filesystem: "User".to_string(),
                total_bytes: 0,
                free_bytes: 0,
                used_bytes: 0,
                drive_kind: DriveKind::Fixed,
                supports_mft: false,
                is_cloud_virtual: false,
            });
        }
    }
    out
}

pub fn is_elevated() -> bool {
    false
}

pub fn reveal_in_file_manager(path: &Path) -> anyhow::Result<()> {
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg("-R")
            .arg(path)
            .spawn()?;
    }
    #[cfg(not(target_os = "macos"))]
    {
        let target = if path.is_dir() {
            path
        } else {
            path.parent().unwrap_or(path)
        };
        std::process::Command::new("xdg-open").arg(target).spawn()?;
    }
    Ok(())
}
