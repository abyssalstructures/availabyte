use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::Security::{
    GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
};
use windows_sys::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDiskFreeSpaceW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::{DriveKind, VolumeInfo, detect_cloud_virtual};

const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;
const DRIVE_REMOTE: u32 = 4;
const DRIVE_CDROM: u32 = 5;
const DRIVE_RAMDISK: u32 = 6;

pub fn to_wide_null(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

pub fn list_volumes() -> Vec<VolumeInfo> {
    let mask = unsafe { GetLogicalDrives() };
    let mut volumes = Vec::new();

    for bit in 0..26u8 {
        if (mask & (1 << bit)) == 0 {
            continue;
        }
        let letter = (b'A' + bit) as char;
        let root_str = format!("{letter}:\\");
        let root_w = to_wide_null(OsStr::new(&root_str));

        let dtype = unsafe { GetDriveTypeW(root_w.as_ptr()) };
        if dtype == DRIVE_CDROM || dtype < 2 {
            continue;
        }
        let drive_kind = match dtype {
            DRIVE_FIXED | DRIVE_RAMDISK => DriveKind::Fixed,
            DRIVE_REMOVABLE => DriveKind::Removable,
            DRIVE_REMOTE => DriveKind::Network,
            _ => DriveKind::Other,
        };

        let mut total_bytes: u64 = 0;
        let mut free_bytes: u64 = 0;
        let space_ok = unsafe {
            GetDiskFreeSpaceExW(
                root_w.as_ptr(),
                std::ptr::null_mut(),
                &mut total_bytes,
                &mut free_bytes,
            ) != 0
        };
        if !space_ok || total_bytes == 0 {
            continue;
        }

        let mut vol_name = [0u16; 128];
        let mut fs_name = [0u16; 64];
        let info_ok = unsafe {
            GetVolumeInformationW(
                root_w.as_ptr(),
                vol_name.as_mut_ptr(),
                vol_name.len() as u32,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                fs_name.as_mut_ptr(),
                fs_name.len() as u32,
            ) != 0
        };

        let label = if info_ok {
            utf16_cstr(&vol_name)
        } else {
            String::new()
        };
        let filesystem = if info_ok {
            utf16_cstr(&fs_name)
        } else {
            String::new()
        };

        let display_name = if label.is_empty() {
            match drive_kind {
                DriveKind::Fixed => format!("Local Disk ({letter}:)"),
                DriveKind::Removable => format!("Removable ({letter}:)"),
                DriveKind::Network => format!("Network ({letter}:)"),
                DriveKind::Other => format!("Drive ({letter}:)"),
            }
        } else {
            format!("{label} ({letter}:)")
        };

        let supports_mft = filesystem.eq_ignore_ascii_case("NTFS");
        let used_bytes = total_bytes.saturating_sub(free_bytes);
        let is_cloud_virtual = detect_cloud_virtual(&label, &display_name);

        volumes.push(VolumeInfo {
            mount_point: PathBuf::from(root_str),
            display_name,
            label,
            filesystem,
            total_bytes,
            free_bytes,
            used_bytes,
            drive_kind,
            supports_mft,
            is_cloud_virtual,
        });
    }

    volumes
}

pub fn ntfs_root_drive_letter(path: &Path) -> Option<char> {
    let s = path.to_string_lossy();
    let trimmed = s.trim_end_matches(['\\', '/']);
    let bytes = trimmed.as_bytes();
    if bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let letter = (bytes[0] as char).to_ascii_uppercase();
        let root_str = format!("{letter}:\\");
        let root_w = to_wide_null(OsStr::new(&root_str));
        let mut fs_name = [0u16; 32];
        let ok = unsafe {
            GetVolumeInformationW(
                root_w.as_ptr(),
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                fs_name.as_mut_ptr(),
                fs_name.len() as u32,
            ) != 0
        };
        if ok && utf16_cstr(&fs_name).eq_ignore_ascii_case("NTFS") {
            return Some(letter);
        }
    }
    None
}

pub fn volume_cluster_size(path: &Path) -> u64 {
    let s = path.to_string_lossy();
    let bytes = s.as_bytes();
    let root_w = if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let root = format!("{}:\\", bytes[0] as char);
        to_wide_null(OsStr::new(&root))
    } else {
        return 4096;
    };

    let mut sectors_per_cluster = 0u32;
    let mut bytes_per_sector = 0u32;
    let mut free_clusters = 0u32;
    let mut total_clusters = 0u32;
    let ok = unsafe {
        GetDiskFreeSpaceW(
            root_w.as_ptr(),
            &mut sectors_per_cluster,
            &mut bytes_per_sector,
            &mut free_clusters,
            &mut total_clusters,
        ) != 0
    };
    if ok && sectors_per_cluster > 0 && bytes_per_sector > 0 {
        (sectors_per_cluster as u64) * (bytes_per_sector as u64)
    } else {
        4096
    }
}

pub fn is_elevated() -> bool {
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut ret_len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            (&mut elevation as *mut TOKEN_ELEVATION).cast(),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        );
        CloseHandle(token);
        ok != 0 && elevation.TokenIsElevated != 0
    }
}

pub fn relaunch_elevated() -> anyhow::Result<()> {
    let exe = std::env::current_exe()?;
    let verb = to_wide_null(OsStr::new("runas"));
    let file = to_wide_null(exe.as_os_str());
    let res = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if (res as usize) <= 32 {
        if res as usize == 5 {
            anyhow::bail!("Elevation was cancelled or denied");
        }
        anyhow::bail!("Windows refused elevation request (code {})", res as usize);
    }
    Ok(())
}

pub fn reveal_in_file_manager(path: &Path) -> anyhow::Result<()> {
    let arg = format!("/select,{}", path.display());
    std::process::Command::new("explorer.exe")
        .arg(arg)
        .spawn()?;
    Ok(())
}

fn utf16_cstr(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}
