use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Context;
use serde::{Deserialize, Serialize};

use crate::config::write_file_atomic;
use crate::format::unix_now_secs;
use crate::tree::{DiskTree, NodeId};

static SNAPSHOT_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Snapshot {
    pub id: String,
    pub root_path: String,
    pub timestamp_secs: i64,
    pub total_allocated: u64,
    pub total_logical: u64,
    pub file_count: u64,
    pub folders: BTreeMap<String, u64>,
}

#[derive(Debug, Clone)]
pub struct SnapshotDiffEntry {
    pub rel_path: String,
    pub old_bytes: u64,
    pub new_bytes: u64,
    pub delta_bytes: i64,
}

#[derive(Debug, Clone)]
pub struct SnapshotDiff {
    pub old_timestamp: i64,
    pub new_timestamp: i64,
    pub net_delta: i64,
    pub entries: Vec<SnapshotDiffEntry>,
}

pub fn create_snapshot(tree: &DiskTree) -> Snapshot {
    let now = unix_now_secs();
    let root_node = tree.node(NodeId::ROOT);
    let mut folders = BTreeMap::new();

    // Record directories up to depth 4 and >= 1 MB so snapshots stay compact and fast.
    let mut stack = vec![(NodeId::ROOT, 0u8, String::new())];
    while let Some((id, depth, rel)) = stack.pop() {
        if depth > 0 && !rel.is_empty() {
            folders.insert(rel.clone(), tree.node(id).allocated_size);
        }
        if depth >= 4 {
            continue;
        }
        let mut cur = tree.node(id).first_child;
        while !cur.is_none() {
            let child = tree.node(cur);
            if child.is_dir() && !child.is_removed() && child.allocated_size >= 1024 * 1024 {
                let name = tree.name(cur);
                let next_rel = if rel.is_empty() {
                    name.to_string()
                } else {
                    format!("{rel}/{name}")
                };
                stack.push((cur, depth + 1, next_rel));
            }
            cur = child.next_sibling;
        }
    }

    let root_str = tree.root_path.to_string_lossy().into_owned();
    let slug: String = root_str
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let seq = SNAPSHOT_SEQ.fetch_add(1, Ordering::Relaxed);
    let id = format!("snap_{slug}_{millis}_{seq}");

    Snapshot {
        id,
        root_path: root_str,
        timestamp_secs: now,
        total_allocated: root_node.allocated_size,
        total_logical: root_node.logical_size,
        file_count: root_node.file_count as u64,
        folders,
    }
}

pub fn snapshots_dir() -> Option<PathBuf> {
    dirs::data_local_dir()
        .or_else(dirs::config_dir)
        .map(|d| d.join("Availabyte").join("snapshots"))
}

pub fn save_snapshot(snap: &Snapshot) -> anyhow::Result<PathBuf> {
    let dir = snapshots_dir().context("Could not determine OS data directory for snapshots")?;
    let path = dir.join(format!("{}.json", snap.id));
    let json = serde_json::to_string_pretty(snap)?;
    write_file_atomic(&path, &json)?;
    Ok(path)
}

pub fn list_snapshots() -> Vec<Snapshot> {
    let Some(dir) = snapshots_dir() else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) == Some("json")
            && let Ok(raw) = std::fs::read_to_string(&path)
            && let Ok(snap) = serde_json::from_str::<Snapshot>(&raw)
        {
            out.push(snap);
        }
    }
    out.sort_by_key(|a| std::cmp::Reverse(a.timestamp_secs));
    out
}

pub fn diff_snapshots(old: &Snapshot, new: &Snapshot) -> SnapshotDiff {
    let mut keys: BTreeSet<&String> = BTreeSet::new();
    for k in old.folders.keys() {
        keys.insert(k);
    }
    for k in new.folders.keys() {
        keys.insert(k);
    }

    let mut entries: Vec<SnapshotDiffEntry> = keys
        .into_iter()
        .filter_map(|rel| {
            let old_b = old.folders.get(rel).copied().unwrap_or(0);
            let new_b = new.folders.get(rel).copied().unwrap_or(0);
            let delta = new_b as i64 - old_b as i64;
            if delta == 0 {
                None
            } else {
                Some(SnapshotDiffEntry {
                    rel_path: rel.clone(),
                    old_bytes: old_b,
                    new_bytes: new_b,
                    delta_bytes: delta,
                })
            }
        })
        .collect();

    entries.sort_by_key(|a| std::cmp::Reverse(a.delta_bytes.abs()));
    entries.truncate(200);

    SnapshotDiff {
        old_timestamp: old.timestamp_secs,
        new_timestamp: new.timestamp_secs,
        net_delta: new.total_allocated as i64 - old.total_allocated as i64,
        entries,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::NodeFlags;

    #[test]
    fn snapshot_diff_computes_deltas() {
        let mut t1 = DiskTree::new_with_root(PathBuf::from("C:\\"));
        let d1 = t1.add_child(NodeId::ROOT, "Logs", 0, 0, 100, NodeFlags::IS_DIR);
        t1.add_child(d1, "app.log", 2_000_000, 2_000_000, 100, NodeFlags::NONE);
        t1.finalize();
        let s1 = create_snapshot(&t1);

        let mut t2 = DiskTree::new_with_root(PathBuf::from("C:\\"));
        let d2 = t2.add_child(NodeId::ROOT, "Logs", 0, 0, 200, NodeFlags::IS_DIR);
        t2.add_child(d2, "app.log", 5_000_000, 5_000_000, 200, NodeFlags::NONE);
        t2.finalize();
        let s2 = create_snapshot(&t2);

        let diff = diff_snapshots(&s1, &s2);
        assert_eq!(diff.net_delta, 3_000_000);
        assert_eq!(diff.entries.len(), 1);
        assert_eq!(diff.entries[0].rel_path, "Logs");
        assert_eq!(diff.entries[0].delta_bytes, 3_000_000);

        let s3 = create_snapshot(&t2);
        assert_ne!(s2.id, s3.id);
    }
}
