use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/availabyte.rc");
    println!("cargo:rerun-if-changed=assets/availabyte.ico");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
        || std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc")
    {
        return;
    }

    let manifest_dir =
        PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR unset"));
    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR unset"));
    let assets_dir = manifest_dir.join("assets");
    let out_res = out_dir.join("availabyte.res");

    let host_arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        "x86" => "x86",
        other => {
            println!(
                "cargo:warning=Unsupported host architecture {other} for rc.exe; skipping icon"
            );
            return;
        }
    };

    let Some(rc_exe) = find_rc_exe(host_arch) else {
        println!(
            "cargo:warning=Windows SDK rc.exe not found for host {host_arch}; skipping application icon embedding"
        );
        return;
    };

    let output = Command::new(&rc_exe)
        .current_dir(&assets_dir)
        .arg("/nologo")
        .arg("/fo")
        .arg(&out_res)
        .arg("availabyte.rc")
        .output()
        .unwrap_or_else(|e| panic!("Failed to launch {}: {e}", rc_exe.display()));

    if !output.status.success() {
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        panic!(
            "{} failed ({}):\nstdout: {stdout}\nstderr: {stderr}",
            rc_exe.display(),
            output.status
        );
    }

    println!("cargo:rustc-link-arg-bin=availabyte-app={}", out_res.display());
}

fn find_rc_exe(arch: &str) -> Option<PathBuf> {
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join("rc.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    let mut candidates: Vec<(Vec<u32>, PathBuf)> = Vec::new();
    for kits_root in [
        Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin"),
        Path::new(r"C:\Program Files\Windows Kits\10\bin"),
    ] {
        let Ok(entries) = std::fs::read_dir(kits_root) else {
            continue;
        };
        for entry in entries.flatten() {
            let dir_path = entry.path();
            if !dir_path.is_dir() {
                continue;
            }
            let rc_path = dir_path.join(arch).join("rc.exe");
            if !rc_path.is_file() {
                continue;
            }
            let name = entry.file_name();
            let ver: Vec<u32> = name
                .to_string_lossy()
                .split('.')
                .map(|part| part.parse::<u32>().unwrap_or(0))
                .collect();
            candidates.push((ver, rc_path));
        }
    }

    candidates.sort_by(|a, b| a.0.cmp(&b.0));
    candidates.pop().map(|(_, path)| path)
}
