use std::collections::HashMap;
use std::path::PathBuf;

use crate::cache::{CacheType, cache_type_from_markers};
use crate::category::{FileCategory, classify_file};
use crate::config::SizeMetric;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(pub u32);

impl NodeId {
    pub const ROOT: NodeId = NodeId(0);
    pub const NONE: NodeId = NodeId(u32::MAX);

    #[inline]
    pub const fn is_none(self) -> bool {
        self.0 == u32::MAX
    }

    #[inline]
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NodeFlags(pub u16);

impl NodeFlags {
    pub const NONE: Self = Self(0);
    pub const IS_DIR: Self = Self(1 << 0);
    pub const IS_CLOUD_ONLY: Self = Self(1 << 1);
    pub const IS_COMPRESSED: Self = Self(1 << 2);
    pub const IS_HARDLINK_DEDUPED: Self = Self(1 << 3);
    pub const IS_REPARSE: Self = Self(1 << 4);
    pub const IS_HIDDEN: Self = Self(1 << 5);
    pub const IS_SYSTEM: Self = Self(1 << 6);
    pub const IS_CACHE: Self = Self(1 << 7);
    pub const IS_REMOVED: Self = Self(1 << 8);

    #[inline]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    #[inline]
    pub fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }

    #[inline]
    pub const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

#[derive(Debug, Clone)]
pub struct Node {
    pub logical_size: u64,
    pub allocated_size: u64,
    pub mtime_secs: i64,
    pub parent: NodeId,
    pub first_child: NodeId,
    pub next_sibling: NodeId,
    pub file_count: u32,
    pub name_offset: u32,
    pub name_len: u16,
    pub flags: NodeFlags,
    pub category: FileCategory,
}

impl Node {
    #[inline]
    pub const fn is_dir(&self) -> bool {
        self.flags.contains(NodeFlags::IS_DIR)
    }

    #[inline]
    pub const fn is_removed(&self) -> bool {
        self.flags.contains(NodeFlags::IS_REMOVED)
    }

    #[inline]
    pub const fn is_cloud_only(&self) -> bool {
        self.flags.contains(NodeFlags::IS_CLOUD_ONLY)
    }

    #[inline]
    pub const fn is_compressed(&self) -> bool {
        self.flags.contains(NodeFlags::IS_COMPRESSED)
    }

    #[inline]
    pub const fn is_hardlink_deduped(&self) -> bool {
        self.flags.contains(NodeFlags::IS_HARDLINK_DEDUPED)
    }

    #[inline]
    pub const fn is_cache(&self) -> bool {
        self.flags.contains(NodeFlags::IS_CACHE)
    }
}

#[derive(Debug, Clone)]
pub struct DiskTree {
    pub root_path: PathBuf,
    pub nodes: Vec<Node>,
    pub name_arena: Vec<u8>,
    // Keep recognition independent of the active size metric and display
    // threshold. Changing a preference must not require a full tree walk.
    cache_folders: HashMap<NodeId, CacheType>,
    pub volume_total_bytes: u64,
    pub volume_used_bytes: u64,
    pub scan_duration_ms: u64,
    pub scan_mode_label: String,
    pub errors_count: u64,
}

impl DiskTree {
    pub fn new_with_root(root_path: PathBuf) -> Self {
        let root_name = root_path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| root_path.to_string_lossy().into_owned());

        let mut name_arena = Vec::with_capacity(64 * 1024);
        let root_bytes = truncate_utf8(&root_name, u16::MAX as usize);
        name_arena.extend_from_slice(root_bytes);

        let root = Node {
            logical_size: 0,
            allocated_size: 0,
            mtime_secs: 0,
            parent: NodeId::NONE,
            first_child: NodeId::NONE,
            next_sibling: NodeId::NONE,
            file_count: 0,
            name_offset: 0,
            name_len: root_bytes.len() as u16,
            flags: NodeFlags::IS_DIR,
            category: FileCategory::Other,
        };

        Self {
            root_path,
            nodes: vec![root],
            name_arena,
            cache_folders: HashMap::new(),
            volume_total_bytes: 0,
            volume_used_bytes: 0,
            scan_duration_ms: 0,
            scan_mode_label: "Parallel Scan".to_string(),
            errors_count: 0,
        }
    }

    pub fn reserve_hint(&mut self, estimated_nodes: usize) {
        self.nodes.reserve(estimated_nodes);
        self.name_arena.reserve(estimated_nodes.saturating_mul(20));
    }

    pub fn add_child(
        &mut self,
        parent: NodeId,
        name: &str,
        logical_size: u64,
        allocated_size: u64,
        mtime_secs: i64,
        mut flags: NodeFlags,
    ) -> NodeId {
        let id = NodeId(self.nodes.len() as u32);
        let is_dir = flags.contains(NodeFlags::IS_DIR);
        if is_dir {
            let grandparent = self.node(parent).parent;
            let container = if grandparent.is_none() {
                self.root_path
                    .parent()
                    .and_then(|path| path.file_name()?.to_str())
                    .unwrap_or("")
            } else {
                self.name(grandparent)
            };
            if let Some(kind) = CacheType::for_directory(container, self.name(parent), name) {
                flags.insert(NodeFlags::IS_CACHE);
                self.cache_folders.insert(id, kind);
            }
        }

        let name_bytes = truncate_utf8(name, u16::MAX as usize);
        let name_offset = self.name_arena.len() as u32;
        self.name_arena.extend_from_slice(name_bytes);

        let truncated_name = std::str::from_utf8(name_bytes).unwrap_or("");
        let category = classify_file(truncated_name, is_dir);

        let prev_first = self.nodes[parent.index()].first_child;
        self.nodes[parent.index()].first_child = id;

        self.nodes.push(Node {
            logical_size,
            allocated_size,
            mtime_secs,
            parent,
            first_child: NodeId::NONE,
            next_sibling: prev_first,
            file_count: if is_dir { 0 } else { 1 },
            name_offset,
            name_len: name_bytes.len() as u16,
            flags,
            category,
        });

        id
    }

    #[inline]
    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id.index()]
    }

    #[inline]
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    pub(crate) fn cache_type(&self, id: NodeId) -> Option<CacheType> {
        let kind = *self.cache_folders.get(&id)?;
        if self.node(id).is_cache() {
            Some(kind)
        } else {
            // A build marker might have been moved to the trash since the scan.
            cache_type_from_markers(self, id)
        }
    }

    /// A custom scan can start at a marker-confirmed store such as Pods, or
    /// inside a larger store that manages its contents.
    pub fn root_cache_type(&self) -> Option<CacheType> {
        let marker = self.cache_type(NodeId::ROOT);
        CacheType::containing(&self.root_path)
            .filter(|outer| marker.is_none_or(|inner| outer.owns(inner)))
            .or(marker)
    }

    /// Both suggestions and exclusions operate on independently managed stores.
    /// For example, Yarn's internal node_modules follows the Yarn cache setting.
    pub fn cache_folders(&self) -> impl Iterator<Item = (NodeId, CacheType)> + '_ {
        self.cache_folders.keys().filter_map(|&id| {
            if id == NodeId::ROOT || self.node(id).is_removed() {
                return None;
            }
            let kind = self.cache_type(id)?;
            let mut parent = self.node(id).parent;
            while !parent.is_none() {
                if self.node(parent).is_removed()
                    || self
                        .cache_type(parent)
                        .is_some_and(|outer| outer.owns(kind))
                {
                    return None;
                }
                parent = self.node(parent).parent;
            }
            Some((id, kind))
        })
    }

    pub fn is_live(&self, id: NodeId) -> bool {
        if id.is_none() || id.index() >= self.nodes.len() {
            return false;
        }
        let mut cur = id;
        while !cur.is_none() {
            let node = &self.nodes[cur.index()];
            if node.is_removed() {
                return false;
            }
            cur = node.parent;
        }
        true
    }

    #[inline]
    pub fn name(&self, id: NodeId) -> &str {
        let node = &self.nodes[id.index()];
        let start = node.name_offset as usize;
        let end = start + node.name_len as usize;
        std::str::from_utf8(&self.name_arena[start..end]).unwrap_or("")
    }

    #[inline]
    pub fn size_of(&self, id: NodeId, metric: SizeMetric) -> u64 {
        let node = &self.nodes[id.index()];
        match metric {
            SizeMetric::Allocated => node.allocated_size,
            SizeMetric::Logical => node.logical_size,
        }
    }

    pub fn children(&self, id: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut cur = self.nodes[id.index()].first_child;
        while !cur.is_none() {
            let n = &self.nodes[cur.index()];
            if !n.is_removed() {
                out.push(cur);
            }
            cur = n.next_sibling;
        }
        out
    }

    pub fn ancestors(&self, mut id: NodeId) -> Vec<NodeId> {
        let mut chain = Vec::new();
        while !id.is_none() {
            chain.push(id);
            id = self.nodes[id.index()].parent;
        }
        chain.reverse();
        chain
    }

    pub fn full_path(&self, id: NodeId) -> PathBuf {
        if id == NodeId::ROOT {
            return self.root_path.clone();
        }
        let chain = self.ancestors(id);
        let mut path = self.root_path.clone();
        for anc in chain.into_iter().skip(1) {
            path.push(self.name(anc));
        }
        path
    }

    /// Aggregates folder sizes, counts, timestamps, and categories iteratively (no recursion),
    /// and sorts every directory's children descending by allocated size.
    pub fn finalize(&mut self) {
        if self.nodes.is_empty() {
            return;
        }

        let mut order = Vec::with_capacity(self.nodes.len());
        let mut stack = vec![NodeId::ROOT];
        while let Some(id) = stack.pop() {
            order.push(id);
            let mut cur = self.nodes[id.index()].first_child;
            while !cur.is_none() {
                if self.nodes[cur.index()].is_dir() {
                    stack.push(cur);
                }
                cur = self.nodes[cur.index()].next_sibling;
            }
        }

        let mut children_buf: Vec<NodeId> = Vec::new();
        for id in order.into_iter().rev() {
            if !self.nodes[id.index()].is_dir() {
                continue;
            }

            // Project markers may appear after their sibling build directory.
            if let Some(kind) = cache_type_from_markers(self, id) {
                self.cache_folders.insert(id, kind);
            }

            children_buf.clear();
            let mut logical_sum: u64 = 0;
            let mut alloc_sum: u64 = 0;
            let mut file_sum: u32 = 0;
            let mut max_mtime = self.nodes[id.index()].mtime_secs;
            let mut cat_weights = [0u64; 8];

            let mut cur = self.nodes[id.index()].first_child;
            while !cur.is_none() {
                let child = &self.nodes[cur.index()];
                if !child.is_removed() {
                    logical_sum = logical_sum.saturating_add(child.logical_size);
                    alloc_sum = alloc_sum.saturating_add(child.allocated_size);
                    file_sum = file_sum.saturating_add(child.file_count);
                    if child.mtime_secs > max_mtime {
                        max_mtime = child.mtime_secs;
                    }
                    let weight = if child.allocated_size > 0 {
                        child.allocated_size
                    } else {
                        child.logical_size
                    };
                    let cidx = child.category.index();
                    cat_weights[cidx] = cat_weights[cidx].saturating_add(weight);
                    children_buf.push(cur);
                }
                cur = child.next_sibling;
            }

            children_buf.sort_by(|&a, &b| {
                let na = &self.nodes[a.index()];
                let nb = &self.nodes[b.index()];
                nb.allocated_size
                    .cmp(&na.allocated_size)
                    .then_with(|| nb.logical_size.cmp(&na.logical_size))
                    .then_with(|| self.name(a).cmp(self.name(b)))
            });

            if children_buf.is_empty() {
                self.nodes[id.index()].first_child = NodeId::NONE;
            } else {
                self.nodes[id.index()].first_child = children_buf[0];
                for i in 0..children_buf.len() {
                    let next = if i + 1 < children_buf.len() {
                        children_buf[i + 1]
                    } else {
                        NodeId::NONE
                    };
                    self.nodes[children_buf[i].index()].next_sibling = next;
                }
            }

            let dir_node = &mut self.nodes[id.index()];
            dir_node.logical_size = logical_sum;
            dir_node.allocated_size = alloc_sum;
            dir_node.file_count = file_sum;
            dir_node.mtime_secs = max_mtime;

            // Keep an explicit directory category (e.g. System/Games/Dev) if non-Other,
            // otherwise adopt the dominant category of its children.
            if dir_node.category == FileCategory::Other {
                let mut best_idx = FileCategory::Other.index();
                let mut best_weight = 0;
                for (idx, &w) in cat_weights.iter().enumerate() {
                    if w > best_weight {
                        best_weight = w;
                        best_idx = idx;
                    }
                }
                if best_weight > 0 {
                    dir_node.category = FileCategory::from_index(best_idx);
                }
            }
        }
    }

    /// Marks a node as removed (after moving to Trash) and updates ancestor totals in O(depth).
    pub fn mark_removed(&mut self, id: NodeId) {
        if id == NodeId::ROOT || !self.is_live(id) {
            return;
        }
        let (logical, alloc, files, parent) = {
            let n = &mut self.nodes[id.index()];
            n.flags.insert(NodeFlags::IS_REMOVED);
            (n.logical_size, n.allocated_size, n.file_count, n.parent)
        };

        let mut cur = parent;
        while !cur.is_none() {
            let n = &mut self.nodes[cur.index()];
            n.logical_size = n.logical_size.saturating_sub(logical);
            n.allocated_size = n.allocated_size.saturating_sub(alloc);
            n.file_count = n.file_count.saturating_sub(files);
            cur = n.parent;
        }
    }

    pub fn hidden_space_bytes(&self) -> u64 {
        let root_alloc = self.nodes[NodeId::ROOT.index()].allocated_size;
        self.volume_used_bytes.saturating_sub(root_alloc)
    }

    pub fn approx_memory_bytes(&self) -> usize {
        self.nodes.capacity() * std::mem::size_of::<Node>()
            + self.name_arena.capacity()
            + self.cache_folders.capacity() * std::mem::size_of::<(NodeId, CacheType)>()
    }

    pub fn category_breakdown(&self, root: NodeId, metric: SizeMetric) -> [(FileCategory, u64); 8] {
        let mut totals = [0u64; 8];
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            let node = &self.nodes[id.index()];
            if node.is_removed() {
                continue;
            }
            if node.is_dir() {
                let mut cur = node.first_child;
                while !cur.is_none() {
                    stack.push(cur);
                    cur = self.nodes[cur.index()].next_sibling;
                }
            } else {
                let sz = match metric {
                    SizeMetric::Allocated => node.allocated_size,
                    SizeMetric::Logical => node.logical_size,
                };
                totals[node.category.index()] = totals[node.category.index()].saturating_add(sz);
            }
        }
        let mut res = [(FileCategory::Other, 0u64); 8];
        for (i, cat) in FileCategory::ALL.into_iter().enumerate() {
            res[i] = (cat, totals[i]);
        }
        res
    }
}

fn truncate_utf8(s: &str, max_bytes: usize) -> &[u8] {
    if s.len() <= max_bytes {
        return s.as_bytes();
    }
    let mut end = max_bytes;
    while !s.is_char_boundary(end) && end > 0 {
        end -= 1;
    }
    &s.as_bytes()[..end]
}

pub fn is_known_cache_dir_name(name: &str) -> bool {
    CacheType::for_directory("", "", name).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arena_tree_finalize_and_remove() {
        let mut tree = DiskTree::new_with_root(PathBuf::from("C:\\Test"));
        let dir_a = tree.add_child(NodeId::ROOT, "Projects", 0, 0, 100, NodeFlags::IS_DIR);
        let dir_b = tree.add_child(NodeId::ROOT, "Media", 0, 0, 200, NodeFlags::IS_DIR);
        let nm = tree.add_child(dir_a, "node_modules", 0, 0, 150, NodeFlags::IS_DIR);
        let f1 = tree.add_child(nm, "bundle.js", 1_000, 4_096, 150, NodeFlags::NONE);
        let f2 = tree.add_child(dir_b, "movie.mp4", 50_000, 53_248, 300, NodeFlags::NONE);
        let _cloud = tree.add_child(
            dir_b,
            "cloud_backup.zip",
            99_000,
            0,
            100,
            NodeFlags::IS_CLOUD_ONLY,
        );

        tree.finalize();

        assert_eq!(tree.node(NodeId::ROOT).allocated_size, 57_344);
        assert_eq!(tree.node(NodeId::ROOT).logical_size, 150_000);
        assert_eq!(tree.node(NodeId::ROOT).file_count, 3);
        assert!(tree.node(nm).is_cache());

        let top = tree.children(NodeId::ROOT);
        assert_eq!(top, vec![dir_b, dir_a]);
        assert_eq!(
            tree.full_path(f2),
            PathBuf::from("C:\\Test").join("Media").join("movie.mp4")
        );

        tree.mark_removed(f2);
        assert_eq!(tree.node(NodeId::ROOT).allocated_size, 4_096);
        assert_eq!(tree.node(NodeId::ROOT).file_count, 2);
        assert_eq!(tree.children(dir_b).len(), 1);

        assert!(tree.is_live(f1));
        tree.mark_removed(dir_a);
        assert!(!tree.is_live(dir_a));
        assert!(!tree.is_live(nm));
        assert!(!tree.is_live(f1));
        assert_eq!(tree.node(NodeId::ROOT).allocated_size, 0);
        assert_eq!(tree.node(NodeId::ROOT).file_count, 1);

        // Removing a descendant whose ancestor was already removed must not double-subtract.
        tree.mark_removed(f1);
        assert_eq!(tree.node(NodeId::ROOT).allocated_size, 0);
        assert_eq!(tree.node(NodeId::ROOT).file_count, 1);
    }
}
