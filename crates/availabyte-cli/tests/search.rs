use std::fs;
use std::process::Command;

#[test]
fn filtered_scans_report_full_paths_and_counts_before_limiting_results() {
    let root = std::env::temp_dir().join(format!("availabyte-search-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let name = "Same Report.zip";
    for folder in ["Work", "Home", "Cache"] {
        let dir = root.join(folder);
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join(name), b"report").unwrap();
    }

    let scan = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_availabyte"))
            .arg("scan")
            .arg(&root)
            .args(["--mode", "walk", "--query", "-in:cache ext:ZIP"])
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };
    let text = scan(&[]);
    let json = scan(&["--top", "1", "--json"]);
    let count_only = scan(&["--top", "0", "--json"]);
    fs::remove_dir_all(&root).unwrap();

    assert!(text.contains("Showing 2 of 2 matches"));
    for folder in ["Work", "Home"] {
        assert!(text.contains(&root.join(folder).join(name).display().to_string()));
    }
    for (raw, shown) in [(json, 1), (count_only, 0)] {
        let report: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(report["total_matches"], 2);
        assert_eq!(report["entries"].as_array().unwrap().len(), shown);
    }
}
