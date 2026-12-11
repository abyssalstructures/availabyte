use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use rayon::prelude::*;

use crate::tree::{DiskTree, NodeId};

#[derive(Debug, Clone)]
pub struct DuplicateGroup {
    pub hash_hex: String,
    pub file_size: u64,
    pub reclaimable_bytes: u64,
    pub nodes: Vec<NodeId>,
}

#[derive(Debug, Default)]
pub struct DuplicateProgress {
    pub files_hashed: AtomicU64,
    pub total_candidates: AtomicU64,
}

const PARTIAL_CHUNK: usize = 16 * 1024;

pub fn find_duplicates(
    tree: &DiskTree,
    root: NodeId,
    min_size: u64,
    cancel: &AtomicBool,
    progress: &DuplicateProgress,
) -> Vec<DuplicateGroup> {
    progress.files_hashed.store(0, Ordering::Relaxed);
    progress.total_candidates.store(0, Ordering::Relaxed);
    if !tree.is_live(root) {
        return Vec::new();
    }

    // Stage 1: Group candidate node IDs by exact logical size without building paths up front.
    let mut by_size: HashMap<u64, Vec<NodeId>> = HashMap::new();
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        if cancel.load(Ordering::Relaxed) {
            return Vec::new();
        }
        let node = tree.node(id);
        if node.is_removed() {
            continue;
        }
        if node.is_dir() {
            let mut cur = node.first_child;
            while !cur.is_none() {
                stack.push(cur);
                cur = tree.node(cur).next_sibling;
            }
            continue;
        }
        if node.is_cloud_only() || node.is_hardlink_deduped() || node.logical_size < min_size {
            continue;
        }
        by_size.entry(node.logical_size).or_default().push(id);
    }

    let size_candidates: Vec<(u64, NodeId, PathBuf)> = by_size
        .into_iter()
        .filter(|(_, list)| list.len() >= 2)
        .flat_map(|(sz, list)| {
            list.into_iter()
                .map(move |id| (sz, id, tree.full_path(id)))
        })
        .collect();

    if size_candidates.is_empty() {
        return Vec::new();
    }

    type PartialEntry = (u64, [u8; 32], NodeId, PathBuf);
    type PartialMap = HashMap<(u64, [u8; 32]), Vec<(NodeId, PathBuf)>>;

    // Stage 2: Parallel partial BLAKE3 hash (first 16 KB + last 16 KB).
    let partial_results: Vec<Option<PartialEntry>> = size_candidates
        .into_par_iter()
        .map(|(sz, id, path)| {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let h = partial_hash(&path, sz).ok()?;
            Some((sz, h, id, path))
        })
        .collect();

    let mut by_partial: PartialMap = HashMap::new();
    for item in partial_results.into_iter().flatten() {
        by_partial
            .entry((item.0, item.1))
            .or_default()
            .push((item.2, item.3));
    }

    let full_candidates: Vec<(u64, NodeId, PathBuf)> = by_partial
        .into_iter()
        .filter(|(_, list)| list.len() >= 2)
        .flat_map(|((sz, _), list)| list.into_iter().map(move |(id, path)| (sz, id, path)))
        .collect();

    progress
        .total_candidates
        .store(full_candidates.len() as u64, Ordering::Relaxed);

    if full_candidates.is_empty() {
        return Vec::new();
    }

    // Stage 3: Parallel full streaming BLAKE3 hash.
    let full_results: Vec<Option<(u64, [u8; 32], NodeId)>> = full_candidates
        .into_par_iter()
        .map(|(sz, id, path)| {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let hash = full_hash(&path, cancel).ok()?;
            progress.files_hashed.fetch_add(1, Ordering::Relaxed);
            Some((sz, hash, id))
        })
        .collect();

    let mut by_full: HashMap<(u64, [u8; 32]), Vec<NodeId>> = HashMap::new();
    for item in full_results.into_iter().flatten() {
        by_full.entry((item.0, item.1)).or_default().push(item.2);
    }

    let mut groups: Vec<DuplicateGroup> = by_full
        .into_iter()
        .filter(|(_, ids)| ids.len() >= 2)
        .map(|((file_size, hash), mut nodes)| {
            // Put newest file first so staging extras keeps the newest copy by default
            nodes.sort_by_key(|&a| std::cmp::Reverse(tree.node(a).mtime_secs));
            let reclaimable_bytes = file_size.saturating_mul((nodes.len() - 1) as u64);
            DuplicateGroup {
                hash_hex: blake3::Hash::from_bytes(hash).to_hex().to_string(),
                file_size,
                reclaimable_bytes,
                nodes,
            }
        })
        .collect();

    groups.sort_by_key(|a| std::cmp::Reverse(a.reclaimable_bytes));
    groups
}

fn partial_hash(path: &PathBuf, file_size: u64) -> std::io::Result<[u8; 32]> {
    let mut file = File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = [0u8; PARTIAL_CHUNK];

    let read_head = file.read(&mut buf)?;
    hasher.update(&buf[..read_head]);

    if file_size > (PARTIAL_CHUNK * 2) as u64 {
        file.seek(SeekFrom::End(-(PARTIAL_CHUNK as i64)))?;
        let read_tail = file.read(&mut buf)?;
        hasher.update(&buf[..read_tail]);
    }

    Ok(*hasher.finalize().as_bytes())
}

fn full_hash(path: &PathBuf, cancel: &AtomicBool) -> std::io::Result<[u8; 32]> {
    let mut file = File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = [0u8; 64 * 1024];

    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "cancelled",
            ));
        }
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }

    Ok(*hasher.finalize().as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::NodeFlags;

    #[test]
    fn duplicate_detection_finds_exact_matches_only() {
        let tmp = std::env::temp_dir().join("availabyte_dupes_test");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let payload_a = vec![42u8; 70_000];
        let mut payload_b = vec![42u8; 70_000];
        payload_b[35_000] = 99; // differs only in middle (beyond partial head/tail)

        let p1 = tmp.join("copy1.bin");
        let p2 = tmp.join("copy2.bin");
        let p3 = tmp.join("diff_mid.bin");
        std::fs::write(&p1, &payload_a).unwrap();
        std::fs::write(&p2, &payload_a).unwrap();
        std::fs::write(&p3, &payload_b).unwrap();

        let mut tree = DiskTree::new_with_root(tmp.clone());
        let n1 = tree.add_child(NodeId::ROOT, "copy1.bin", 70_000, 73_728, 100, NodeFlags::NONE);
        let n2 = tree.add_child(NodeId::ROOT, "copy2.bin", 70_000, 73_728, 200, NodeFlags::NONE);
        let _n3 = tree.add_child(
            NodeId::ROOT,
            "diff_mid.bin",
            70_000,
            73_728,
            150,
            NodeFlags::NONE,
        );
        tree.finalize();

        let cancel = AtomicBool::new(false);
        let progress = DuplicateProgress::default();
        let groups = find_duplicates(&tree, NodeId::ROOT, 1024, &cancel, &progress);

        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].nodes.len(), 2);
        assert!(groups[0].nodes.contains(&n1));
        assert!(groups[0].nodes.contains(&n2));
        assert_eq!(groups[0].reclaimable_bytes, 70_000);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
