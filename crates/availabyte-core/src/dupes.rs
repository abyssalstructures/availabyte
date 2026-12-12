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
    /// Estimated space on disk occupied by all copies except the first.
    pub reclaimable_bytes: u64,
    /// Newest first, breaking ties by path so parallel scan order cannot pick the keeper.
    pub nodes: Vec<NodeId>,
}

impl DuplicateGroup {
    fn new(tree: &DiskTree, file_size: u64, hash: [u8; 32], mut nodes: Vec<NodeId>) -> Self {
        nodes.sort_by_cached_key(|&id| {
            (
                std::cmp::Reverse(tree.node(id).mtime_secs),
                tree.full_path(id),
            )
        });
        Self {
            hash_hex: blake3::Hash::from_bytes(hash).to_hex().to_string(),
            file_size,
            reclaimable_bytes: allocated_extras(tree, &nodes),
            nodes,
        }
    }

    /// Removing the keeper promotes the next newest live copy before estimating savings.
    pub fn refresh_after_removals(groups: &mut Vec<Self>, tree: &DiskTree) {
        groups.retain_mut(|group| {
            group.nodes.retain(|&id| tree.is_live(id));
            group.reclaimable_bytes = allocated_extras(tree, &group.nodes);
            group.nodes.len() >= 2
        });
        sort_groups(groups);
    }
}

fn allocated_extras(tree: &DiskTree, nodes: &[NodeId]) -> u64 {
    nodes
        .iter()
        .skip(1)
        .map(|&id| tree.node(id).allocated_size)
        .fold(0, u64::saturating_add)
}

fn sort_groups(groups: &mut [DuplicateGroup]) {
    groups.sort_by(|a, b| {
        b.reclaimable_bytes
            .cmp(&a.reclaimable_bytes)
            .then_with(|| a.hash_hex.cmp(&b.hash_hex))
    });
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
        .map(|((size, hash), nodes)| DuplicateGroup::new(tree, size, hash, nodes))
        .collect();

    sort_groups(&mut groups);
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
        assert_eq!(groups[0].nodes, [n2, n1]);
        assert_eq!(groups[0].reclaimable_bytes, 73_728);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn duplicate_estimates_follow_live_copies_and_break_ties_by_path() {
        let mut tree = DiskTree::new_with_root("root".into());
        let dir = tree.add_child(NodeId::ROOT, "a", 0, 0, 0, NodeFlags::IS_DIR);
        let second = tree.add_child(
            NodeId::ROOT,
            "b",
            50_000,
            4096,
            20,
            NodeFlags::IS_COMPRESSED,
        );
        let oldest = tree.add_child(NodeId::ROOT, "c", 50_000, 8192, 10, NodeFlags::NONE);
        let keeper = tree.add_child(dir, "z", 50_000, 53_248, 20, NodeFlags::NONE);
        tree.finalize();

        let mut groups = vec![DuplicateGroup::new(
            &tree,
            50_000,
            [0; 32],
            vec![oldest, second, keeper],
        )];
        assert_eq!(groups[0].nodes, [keeper, second, oldest]);
        assert_eq!(groups[0].reclaimable_bytes, 4096 + 8192);

        tree.mark_removed(dir);
        DuplicateGroup::refresh_after_removals(&mut groups, &tree);
        assert_eq!(groups[0].nodes, [second, oldest]);
        assert_eq!(groups[0].reclaimable_bytes, 8192);

        tree.mark_removed(oldest);
        DuplicateGroup::refresh_after_removals(&mut groups, &tree);
        assert!(groups.is_empty());
    }

    #[test]
    fn duplicate_estimate_saturates_and_excludes_the_keeper() {
        let mut tree = DiskTree::new_with_root("root".into());
        let a = tree.add_child(NodeId::ROOT, "a", u64::MAX, 4096, 3, NodeFlags::NONE);
        let b = tree.add_child(NodeId::ROOT, "b", u64::MAX, u64::MAX, 2, NodeFlags::NONE);
        let c = tree.add_child(NodeId::ROOT, "c", u64::MAX, 0, 1, NodeFlags::NONE);
        assert_eq!(allocated_extras(&tree, &[b, a, c]), 4096);
        assert_eq!(allocated_extras(&tree, &[c, a, b]), u64::MAX);
    }
}
