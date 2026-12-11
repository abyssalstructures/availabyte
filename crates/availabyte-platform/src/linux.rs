use std::collections::HashMap;
#[cfg(target_os = "linux")]
use std::path::{Path, PathBuf};

#[cfg(target_os = "linux")]
use crate::{DriveKind, VolumeInfo, detect_cloud_virtual};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedMount {
    pub source: String,
    pub mount_point: String,
    pub fstype: String,
}

pub fn unescape_octal(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\'
            && i + 3 < bytes.len()
            && (b'0'..=b'7').contains(&bytes[i + 1])
            && (b'0'..=b'7').contains(&bytes[i + 2])
            && (b'0'..=b'7').contains(&bytes[i + 3])
        {
            let oct = &input[i + 1..i + 4];
            if let Ok(val) = u8::from_str_radix(oct, 8) {
                out.push(val);
                i += 4;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn is_pseudo_fs(fstype: &str) -> bool {
    matches!(
        fstype,
        "proc"
            | "sysfs"
            | "tmpfs"
            | "devtmpfs"
            | "devpts"
            | "cgroup"
            | "cgroup2"
            | "pstore"
            | "securityfs"
            | "debugfs"
            | "tracefs"
            | "configfs"
            | "fusectl"
            | "mqueue"
            | "hugetlbfs"
            | "autofs"
            | "overlay"
            | "squashfs"
            | "efivarfs"
            | "binfmt_misc"
            | "bpf"
            | "nsfs"
            | "ramfs"
            | "rootfs"
            | "rpc_pipefs"
            | "fuse.portal"
            | "fuse.gvfsd-fuse"
            | "selinuxfs"
    )
}

fn is_internal_mount_path(mount_point: &str) -> bool {
    if mount_point == "/" {
        return false;
    }
    if mount_point.starts_with("/mnt/wslg")
        || mount_point.starts_with("/usr/lib/wsl")
        || mount_point == "/init"
        || mount_point.starts_with("/snap/")
        || mount_point == "/snap"
        || mount_point.starts_with("/proc")
        || mount_point.starts_with("/sys")
        || mount_point.starts_with("/dev")
    {
        return true;
    }
    if mount_point.starts_with("/run/") && !mount_point.starts_with("/run/media/") {
        return true;
    }
    false
}

pub fn parse_proc_mounts(content: &str) -> Vec<ParsedMount> {
    let mut by_source: HashMap<String, ParsedMount> = HashMap::new();
    let mut order: Vec<String> = Vec::new();

    for line in content.lines() {
        let mut cols = line.split_ascii_whitespace();
        let (Some(raw_src), Some(raw_target), Some(raw_fs)) =
            (cols.next(), cols.next(), cols.next())
        else {
            continue;
        };

        let fstype = raw_fs.to_ascii_lowercase();
        if is_pseudo_fs(&fstype) {
            continue;
        }

        let source = unescape_octal(raw_src);
        let mount_point = unescape_octal(raw_target);
        if mount_point.is_empty() || is_internal_mount_path(&mount_point) {
            continue;
        }

        let candidate = ParsedMount {
            source: source.clone(),
            mount_point,
            fstype,
        };

        if let Some(existing) = by_source.get_mut(&source) {
            let candidate_better = candidate.mount_point == "/"
                || (existing.mount_point != "/"
                    && candidate.mount_point.len() < existing.mount_point.len());
            if candidate_better {
                *existing = candidate;
            }
        } else {
            order.push(source.clone());
            by_source.insert(source, candidate);
        }
    }

    order
        .into_iter()
        .filter_map(|k| by_source.remove(&k))
        .collect()
}

#[cfg(target_os = "linux")]
fn friendly_fs_name(raw: &str) -> String {
    match raw.to_ascii_lowercase().as_str() {
        "ext4" | "ext3" | "ext2" => raw.to_ascii_lowercase(),
        "btrfs" => "Btrfs".to_string(),
        "xfs" => "XFS".to_string(),
        "zfs" => "ZFS".to_string(),
        "vfat" | "msdos" => "FAT32".to_string(),
        "exfat" => "exFAT".to_string(),
        "ntfs" | "ntfs3" | "fuseblk" => "NTFS".to_string(),
        "nfs" | "nfs4" => "NFS".to_string(),
        "cifs" | "smb3" | "smbfs" => "SMB".to_string(),
        "sshfs" | "fuse.sshfs" => "SSHFS".to_string(),
        other => other.to_string(),
    }
}

#[cfg(target_os = "linux")]
fn statvfs_path(path: &Path) -> Option<(u64, u64, u64)> {
    let c_path = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statvfs(c_path.as_ptr(), &mut st) };
    if rc != 0 {
        return None;
    }
    let unit = if st.f_frsize > 0 {
        st.f_frsize as u64
    } else {
        st.f_bsize as u64
    };
    let total = unit.saturating_mul(st.f_blocks as u64);
    let free = unit.saturating_mul(st.f_bavail as u64);
    let used = total.saturating_sub(free);
    Some((total, free, used))
}

#[cfg(target_os = "linux")]
pub fn list_volumes() -> Vec<VolumeInfo> {
    let mounts = std::fs::read_to_string("/proc/self/mounts")
        .map(|s| parse_proc_mounts(&s))
        .unwrap_or_default();

    let mut out = Vec::new();
    let mut seen_mounts = std::collections::HashSet::new();

    for m in mounts {
        if !seen_mounts.insert(m.mount_point.clone()) {
            continue;
        }
        let mount_path = PathBuf::from(&m.mount_point);
        let (total_bytes, free_bytes, used_bytes) = statvfs_path(&mount_path).unwrap_or((0, 0, 0));

        let drive_kind = if matches!(
            m.fstype.as_str(),
            "nfs"
                | "nfs4"
                | "cifs"
                | "smb3"
                | "smbfs"
                | "sshfs"
                | "fuse.sshfs"
                | "davfs"
                | "glusterfs"
                | "ceph"
        ) {
            DriveKind::Network
        } else if m.mount_point.starts_with("/media/") || m.mount_point.starts_with("/run/media/")
        {
            DriveKind::Removable
        } else {
            DriveKind::Fixed
        };

        let label = if m.mount_point == "/" {
            "Filesystem Root".to_string()
        } else {
            mount_path
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(&m.mount_point)
                .to_string()
        };
        let display_name = if m.mount_point == "/" {
            "Filesystem Root (/)".to_string()
        } else {
            format!("{} ({})", label, m.mount_point)
        };
        let is_cloud_virtual = detect_cloud_virtual(&label, &display_name);

        out.push(VolumeInfo {
            mount_point: mount_path,
            display_name,
            label,
            filesystem: friendly_fs_name(&m.fstype),
            total_bytes,
            free_bytes,
            used_bytes,
            drive_kind,
            supports_mft: false,
            is_cloud_virtual,
        });
    }

    if out.is_empty() {
        let root = PathBuf::from("/");
        let (total_bytes, free_bytes, used_bytes) = statvfs_path(&root).unwrap_or((0, 0, 0));
        out.push(VolumeInfo {
            mount_point: root,
            display_name: "Filesystem Root (/)".to_string(),
            label: "Root".to_string(),
            filesystem: "Linux".to_string(),
            total_bytes,
            free_bytes,
            used_bytes,
            drive_kind: DriveKind::Fixed,
            supports_mft: false,
            is_cloud_virtual: false,
        });
    }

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
            let (total_bytes, free_bytes, used_bytes) =
                statvfs_path(&home_path).unwrap_or((0, 0, 0));
            let insert_idx = usize::from(!out.is_empty() && out[0].mount_point == Path::new("/"));
            out.insert(
                insert_idx,
                VolumeInfo {
                    mount_point: home_path,
                    display_name: "Home Directory (~)".to_string(),
                    label: "Home".to_string(),
                    filesystem: "Home".to_string(),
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

#[cfg(target_os = "linux")]
pub fn is_elevated() -> bool {
    unsafe { libc::geteuid() == 0 }
}

#[cfg(target_os = "linux")]
fn encode_file_uri(path: &Path) -> String {
    let mut uri = String::from("file://");
    for &b in path.as_os_str().as_encoded_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'.' | b'_' | b'~') {
            uri.push(b as char);
        } else {
            uri.push_str(&format!("%{b:02X}"));
        }
    }
    uri
}

#[cfg(target_os = "linux")]
pub fn reveal_in_file_manager(path: &Path) -> anyhow::Result<()> {
    let abs = crate::normalize_scan_path(path);
    if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some() {
        let uri = encode_file_uri(&abs);
        let status = std::process::Command::new("dbus-send")
            .args([
                "--session",
                "--dest=org.freedesktop.FileManager1",
                "--type=method_call",
                "--print-reply",
                "/org/freedesktop/FileManager1",
                "org.freedesktop.FileManager1.ShowItems",
            ])
            .arg(format!("array:string:{uri}"))
            .arg("string:")
            .status();
        if matches!(status, Ok(s) if s.success()) {
            return Ok(());
        }
    }

    let target = if abs.is_dir() {
        abs.as_path()
    } else {
        abs.parent().unwrap_or(abs.as_path())
    };
    std::process::Command::new("xdg-open").arg(target).spawn()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unescapes_proc_mount_octal_sequences() {
        assert_eq!(unescape_octal(r"/mnt/My\040Drive"), "/mnt/My Drive");
        assert_eq!(
            unescape_octal(r"/media/tab\011name\134dir"),
            "/media/tab\tname\\dir"
        );
    }

    #[test]
    fn parses_filters_and_dedups_proc_mounts() {
        let sample = "\
proc /proc proc rw,nosuid 0 0
sysfs /sys sysfs rw 0 0
tmpfs /run tmpfs rw 0 0
/dev/nvme0n1p2 / btrfs rw,relatime 0 0
/dev/nvme0n1p2 /home btrfs rw,relatime 0 0
/dev/loop0 /snap/core22/100 squashfs ro 0 0
none /mnt/wslg/distro overlay rw 0 0
none /usr/lib/wsl/drivers 9p ro 0 0
rootfs /init rootfs ro 0 0
/dev/sda1 /media/user/USB\\040Disk exfat rw 0 0
//nas/share /mnt/nas cifs rw 0 0
";
        let parsed = parse_proc_mounts(sample);
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[0].mount_point, "/");
        assert_eq!(parsed[1].mount_point, "/media/user/USB Disk");
        assert_eq!(parsed[1].fstype, "exfat");
        assert_eq!(parsed[2].mount_point, "/mnt/nas");
        assert_eq!(parsed[2].fstype, "cifs");
    }
}
