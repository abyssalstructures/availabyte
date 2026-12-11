use std::ffi::CString;
use std::path::{Path, PathBuf};

use crate::{DriveKind, VolumeInfo, detect_cloud_virtual};

fn c_char_buf_to_string(buf: &[libc::c_char]) -> String {
    let bytes: Vec<u8> = buf
        .iter()
        .take_while(|&&c| c != 0)
        .map(|&c| c as u8)
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

fn friendly_fs_name(raw: &str) -> String {
    match raw.to_ascii_lowercase().as_str() {
        "apfs" => "APFS".to_string(),
        "hfs" => "HFS+".to_string(),
        "exfat" => "exFAT".to_string(),
        "msdos" => "FAT32".to_string(),
        "smbfs" => "SMB".to_string(),
        "nfs" => "NFS".to_string(),
        "webdav" => "WebDAV".to_string(),
        other => other.to_ascii_uppercase(),
    }
}

fn statfs_path(path: &Path) -> Option<(u64, u64, u64, String)> {
    let c_path = CString::new(path.as_os_str().as_encoded_bytes()).ok()?;
    let mut st: libc::statfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statfs(c_path.as_ptr(), &mut st) };
    if rc != 0 {
        return None;
    }
    let block_size = u64::from(st.f_bsize);
    let total = block_size.saturating_mul(st.f_blocks);
    let free = block_size.saturating_mul(st.f_bavail);
    let used = total.saturating_sub(free);
    let fs = friendly_fs_name(&c_char_buf_to_string(&st.f_fstypename));
    Some((total, free, used, fs))
}

pub fn list_volumes() -> Vec<VolumeInfo> {
    let count = unsafe { libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT) };
    let mut entries: Vec<libc::statfs> = if count > 0 {
        vec![unsafe { std::mem::zeroed() }; count as usize + 8]
    } else {
        Vec::new()
    };

    let filled = if !entries.is_empty() {
        let buf_bytes = (entries.len() * std::mem::size_of::<libc::statfs>()) as libc::c_int;
        let n = unsafe { libc::getfsstat(entries.as_mut_ptr(), buf_bytes, libc::MNT_NOWAIT) };
        if n > 0 { n as usize } else { 0 }
    } else {
        0
    };

    let mut out = Vec::new();
    let mut seen_mounts = std::collections::HashSet::new();

    for st in entries.into_iter().take(filled) {
        let mount_str = c_char_buf_to_string(&st.f_mntonname);
        if mount_str.is_empty() || !seen_mounts.insert(mount_str.clone()) {
            continue;
        }
        let fstype_raw = c_char_buf_to_string(&st.f_fstypename);
        if matches!(
            fstype_raw.to_ascii_lowercase().as_str(),
            "devfs" | "autofs" | "mtmfs" | "nullfs" | "fdesc" | "volfs"
        ) {
            continue;
        }

        let is_root = mount_str == "/";
        if !is_root
            && (mount_str.starts_with("/dev")
                || mount_str.starts_with("/System/Volumes/")
                || mount_str.starts_with("/private/var/vm")
                || mount_str.starts_with("/Library/Developer/CoreSimulator/"))
        {
            continue;
        }

        let flags = st.f_flags;
        if !is_root
            && ((flags & (libc::MNT_DONTBROWSE as u32)) != 0
                || (flags & (libc::MNT_SNAPSHOT as u32)) != 0)
        {
            continue;
        }

        let mount_path = PathBuf::from(&mount_str);
        // On APFS firmlinked macOS roots, query `/System/Volumes/Data` for accurate container usage.
        let (total_bytes, free_bytes, used_bytes, filesystem) = if is_root {
            statfs_path(Path::new("/System/Volumes/Data")).unwrap_or_else(|| {
                let bs = u64::from(st.f_bsize);
                let total = bs.saturating_mul(st.f_blocks);
                let free = bs.saturating_mul(st.f_bavail);
                (total, free, total.saturating_sub(free), friendly_fs_name(&fstype_raw))
            })
        } else {
            let bs = u64::from(st.f_bsize);
            let total = bs.saturating_mul(st.f_blocks);
            let free = bs.saturating_mul(st.f_bavail);
            (
                total,
                free,
                total.saturating_sub(free),
                friendly_fs_name(&fstype_raw),
            )
        };

        let drive_kind = if (flags & (libc::MNT_LOCAL as u32)) == 0 {
            DriveKind::Network
        } else if mount_str.starts_with("/Volumes/") {
            DriveKind::Removable
        } else {
            DriveKind::Fixed
        };

        let label = if is_root {
            "Macintosh HD".to_string()
        } else {
            mount_path
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(&mount_str)
                .to_string()
        };
        let display_name = if is_root {
            "Macintosh HD (/)".to_string()
        } else {
            label.clone()
        };
        let is_cloud_virtual = detect_cloud_virtual(&label, &display_name)
            || mount_str.contains("/Library/CloudStorage/");

        out.push(VolumeInfo {
            mount_point: mount_path,
            display_name,
            label,
            filesystem,
            total_bytes,
            free_bytes,
            used_bytes,
            drive_kind,
            supports_mft: false,
            is_cloud_virtual,
        });
    }

    // Sort root first, then local mounts, then network mounts.
    out.sort_by_key(|v| {
        let is_root = v.mount_point == Path::new("/");
        let kind_rank = match v.drive_kind {
            DriveKind::Fixed => 0u8,
            DriveKind::Removable => 1u8,
            DriveKind::Network => 2u8,
            DriveKind::Other => 3u8,
        };
        (!is_root, kind_rank, v.display_name.clone())
    });

    if let Some(home) = std::env::var_os("HOME") {
        let home_path = PathBuf::from(home);
        if home_path != Path::new("/") && !seen_mounts.contains(&*home_path.to_string_lossy()) {
            let (total_bytes, free_bytes, used_bytes, filesystem) =
                statfs_path(&home_path).unwrap_or((0, 0, 0, "APFS".to_string()));
            let insert_idx = usize::from(!out.is_empty() && out[0].mount_point == Path::new("/"));
            out.insert(
                insert_idx,
                VolumeInfo {
                    mount_point: home_path,
                    display_name: "Home Directory (~)".to_string(),
                    label: "Home".to_string(),
                    filesystem,
                    total_bytes,
                    free_bytes,
                    used_bytes,
                    drive_kind: DriveKind::Fixed,
                    supports_mft: false,
                    is_cloud_virtual: false,
                },
            );
        }
    }

    out
}

pub fn is_elevated() -> bool {
    unsafe { libc::geteuid() == 0 }
}

pub fn reveal_in_file_manager(path: &Path) -> anyhow::Result<()> {
    std::process::Command::new("open")
        .arg("-R")
        .arg(path)
        .spawn()?;
    Ok(())
}
