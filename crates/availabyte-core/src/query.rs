use std::cmp::Reverse;
use std::collections::{BinaryHeap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::config::SizeMetric;
use crate::tree::{DiskTree, NodeId};

#[derive(Debug, Clone, Default)]
pub struct QueryFilter {
    pub name_terms: Vec<String>,
    pub extensions: Vec<String>,
    pub min_size: Option<u64>,
    pub max_size: Option<u64>,
    pub min_age_secs: Option<i64>,
    pub max_age_secs: Option<i64>,
    pub only_dirs: bool,
    pub only_files: bool,
    pub only_cache: bool,
    pub only_cloud: bool,
}

impl QueryFilter {
    pub fn is_empty(&self) -> bool {
        self.name_terms.is_empty()
            && self.extensions.is_empty()
            && self.min_size.is_none()
            && self.max_size.is_none()
            && self.min_age_secs.is_none()
            && self.max_age_secs.is_none()
            && !self.only_dirs
            && !self.only_files
            && !self.only_cache
            && !self.only_cloud
    }

    pub fn parse(raw: &str) -> Self {
        let mut filter = Self::default();
        for token in raw.split_whitespace() {
            let lower = token.to_ascii_lowercase();
            if let Some(ext) = lower.strip_prefix("ext:") {
                let clean = ext.trim_start_matches('.').to_string();
                if !clean.is_empty() {
                    filter.extensions.push(clean);
                }
            } else if let Some(age_expr) = lower.strip_prefix("age:") {
                if let Some(secs) = age_expr.strip_prefix('>').and_then(parse_duration_secs) {
                    filter.min_age_secs = Some(secs);
                } else if let Some(secs) = age_expr.strip_prefix('<').and_then(parse_duration_secs) {
                    filter.max_age_secs = Some(secs);
                }
            } else if let Some(kind) = lower.strip_prefix("is:") {
                match kind {
                    "dir" | "folder" => filter.only_dirs = true,
                    "file" => filter.only_files = true,
                    "cache" => filter.only_cache = true,
                    "cloud" => filter.only_cloud = true,
                    _ => filter.name_terms.push(lower),
                }
            } else if let Some(rest) = lower.strip_prefix(">=").or_else(|| lower.strip_prefix('>')) {
                if let Some(sz) = parse_size_bytes(rest) {
                    filter.min_size = Some(sz);
                } else {
                    filter.name_terms.push(lower);
                }
            } else if let Some(rest) = lower.strip_prefix("<=").or_else(|| lower.strip_prefix('<')) {
                if let Some(sz) = parse_size_bytes(rest) {
                    filter.max_size = Some(sz);
                } else {
                    filter.name_terms.push(lower);
                }
            } else {
                filter.name_terms.push(lower);
            }
        }
        filter
    }

    pub fn matches(&self, tree: &DiskTree, id: NodeId, metric: SizeMetric, now_secs: i64) -> bool {
        let node = tree.node(id);
        if node.is_removed() {
            return false;
        }
        if self.only_dirs && !node.is_dir() {
            return false;
        }
        if self.only_files && node.is_dir() {
            return false;
        }
        if self.only_cache && !node.is_cache() {
            return false;
        }
        if self.only_cloud && !node.is_cloud_only() {
            return false;
        }

        let size = tree.size_of(id, metric);
        if let Some(min_s) = self.min_size
            && size < min_s
        {
            return false;
        }
        if let Some(max_s) = self.max_size
            && size > max_s
        {
            return false;
        }

        if self.min_age_secs.is_some() || self.max_age_secs.is_some() {
            if node.mtime_secs <= 0 {
                return false;
            }
            let age = now_secs.saturating_sub(node.mtime_secs);
            if let Some(min_a) = self.min_age_secs
                && age < min_a
            {
                return false;
            }
            if let Some(max_a) = self.max_age_secs
                && age > max_a
            {
                return false;
            }
        }

        let name = tree.name(id);
        if !self.extensions.is_empty() {
            let ext = name
                .rsplit_once('.')
                .map(|(_, e)| e.to_ascii_lowercase())
                .unwrap_or_default();
            if !self.extensions.iter().any(|wanted| wanted == &ext) {
                return false;
            }
        }

        if !self.name_terms.is_empty() {
            let name_lower = name.to_ascii_lowercase();
            for term in &self.name_terms {
                if !name_lower.contains(term) {
                    return false;
                }
            }
        }

        true
    }
}

pub fn search_tree(
    tree: &DiskTree,
    root: NodeId,
    filter: &QueryFilter,
    metric: SizeMetric,
    now_secs: i64,
    limit: usize,
) -> Vec<NodeId> {
    if filter.is_empty() {
        return tree.children(root);
    }

    let mut matches = Vec::new();
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        let node = tree.node(id);
        if node.is_removed() {
            continue;
        }
        if id != root && filter.matches(tree, id, metric, now_secs) {
            matches.push(id);
        }
        if node.is_dir() {
            let mut cur = node.first_child;
            while !cur.is_none() {
                stack.push(cur);
                cur = tree.node(cur).next_sibling;
            }
        }
    }

    matches.sort_by_key(|&a| std::cmp::Reverse(tree.size_of(a, metric)));
    matches.truncate(limit);
    matches
}

#[derive(Debug, Clone, Copy)]
pub struct SearchParams {
    pub root: NodeId,
    pub metric: SizeMetric,
    pub now_secs: i64,
    pub limit: usize,
}

pub fn search_tree_streaming<F>(
    tree: &DiskTree,
    filter: &QueryFilter,
    params: SearchParams,
    cancel: &AtomicBool,
    mut on_batch: F,
) where
    F: FnMut(Vec<NodeId>),
{
    let SearchParams {
        root,
        metric,
        now_secs,
        limit,
    } = params;
    if filter.is_empty() {
        on_batch(tree.children(root));
        return;
    }
    if !tree.is_live(root) {
        on_batch(Vec::new());
        return;
    }

    let cap = limit.max(1);
    let mut heap: BinaryHeap<Reverse<(u64, u32)>> = BinaryHeap::with_capacity(cap + 1);
    let mut queue = VecDeque::with_capacity(256);
    queue.push_back(root);

    let mut visited = 0usize;
    let mut dirty = false;
    let mut emitted_any = false;
    let mut last_flush = Instant::now();

    let emit_snapshot = |heap: &BinaryHeap<Reverse<(u64, u32)>>| -> Vec<NodeId> {
        let mut items: Vec<(u64, NodeId)> = heap
            .iter()
            .map(|&Reverse((sz, raw))| (sz, NodeId(raw)))
            .collect();
        items.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.0.cmp(&b.1.0)));
        items.into_iter().map(|(_, id)| id).collect()
    };

    while let Some(id) = queue.pop_front() {
        visited += 1;
        if (visited == 1 || visited.is_multiple_of(1024)) && cancel.load(Ordering::Relaxed) {
            return;
        }

        let node = tree.node(id);
        if node.is_removed() {
            continue;
        }

        if id != root && filter.matches(tree, id, metric, now_secs) {
            let sz = tree.size_of(id, metric);
            if heap.len() < cap {
                heap.push(Reverse((sz, id.0)));
                dirty = true;
            } else if let Some(&Reverse((min_sz, _))) = heap.peek()
                && sz > min_sz
            {
                heap.pop();
                heap.push(Reverse((sz, id.0)));
                dirty = true;
            }
        }

        if dirty {
            let interval = if !emitted_any {
                Duration::from_millis(12)
            } else {
                Duration::from_millis(40)
            };
            if (!emitted_any && heap.len() >= cap.min(20)) || last_flush.elapsed() >= interval {
                on_batch(emit_snapshot(&heap));
                dirty = false;
                emitted_any = true;
                last_flush = Instant::now();
            }
        }

        if node.is_dir() {
            let mut cur = node.first_child;
            while !cur.is_none() {
                queue.push_back(cur);
                cur = tree.node(cur).next_sibling;
            }
        }
    }

    if (dirty || !emitted_any) && !cancel.load(Ordering::Relaxed) {
        on_batch(emit_snapshot(&heap));
    }
}

fn parse_size_bytes(raw: &str) -> Option<u64> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let split = s
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(s.len());
    let num: f64 = s[..split].parse().ok()?;
    let unit = s[split..].trim();
    let mult = match unit {
        "" | "b" => 1.0,
        "k" | "kb" => 1024.0,
        "m" | "mb" => 1024.0 * 1024.0,
        "g" | "gb" => 1024.0 * 1024.0 * 1024.0,
        "t" | "tb" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    Some((num * mult) as u64)
}

fn parse_duration_secs(raw: &str) -> Option<i64> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let split = s
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(s.len());
    let num: i64 = s[..split].parse().ok()?;
    let unit = s[split..].trim();
    let mult = match unit {
        "s" => 1,
        "h" => 3600,
        "d" | "" => 86_400,
        "w" => 86_400 * 7,
        "m" | "mo" => 86_400 * 30,
        "y" | "yr" => 86_400 * 365,
        _ => return None,
    };
    num.checked_mul(mult)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::tree::NodeFlags;

    #[test]
    fn query_dsl_parses_and_filters() {
        let now = 1_750_000_000;
        let mut tree = DiskTree::new_with_root(PathBuf::from("C:\\"));
        let f1 = tree.add_child(
            NodeId::ROOT,
            "old_movie.mp4",
            600 * 1024 * 1024,
            600 * 1024 * 1024,
            now - 86_400 * 240,
            NodeFlags::NONE,
        );
        let _f2 = tree.add_child(
            NodeId::ROOT,
            "tiny.mp4",
            1024,
            4096,
            now - 86_400 * 240,
            NodeFlags::NONE,
        );
        let _f3 = tree.add_child(
            NodeId::ROOT,
            "fresh_clip.mp4",
            700 * 1024 * 1024,
            700 * 1024 * 1024,
            now - 86_400 * 10,
            NodeFlags::NONE,
        );
        tree.finalize();

        let filter = QueryFilter::parse(">500mb ext:mp4 age:>6m");
        let results = search_tree(&tree, NodeId::ROOT, &filter, SizeMetric::Allocated, now, 50);
        assert_eq!(results, vec![f1]);
    }

    #[test]
    fn streaming_search_emits_matches_and_respects_cancel() {
        let now = 1_750_000_000;
        let mut tree = DiskTree::new_with_root(PathBuf::from("C:\\"));
        let dir = tree.add_child(NodeId::ROOT, "Media", 0, 0, now, NodeFlags::IS_DIR);
        let mut expected = Vec::new();
        for i in 0..30 {
            let id = tree.add_child(
                dir,
                &format!("clip_{i}.mp4"),
                (i as u64 + 1) * 1024,
                (i as u64 + 1) * 4096,
                now,
                NodeFlags::NONE,
            );
            expected.push(id);
        }
        tree.finalize();

        let filter = QueryFilter::parse("ext:mp4");
        let cancel = AtomicBool::new(false);
        let mut collected = Vec::new();
        let params = SearchParams {
            root: NodeId::ROOT,
            metric: SizeMetric::Allocated,
            now_secs: now,
            limit: 50,
        };
        search_tree_streaming(&tree, &filter, params, &cancel, |batch| {
            collected = batch;
        });
        assert_eq!(collected.len(), expected.len());

        // Deep/late large match past 2,500 smaller matches must still appear #1.
        let mut big = DiskTree::new_with_root(PathBuf::from("C:\\"));
        for i in 0..2_500 {
            big.add_child(
                NodeId::ROOT,
                &format!("file_{i}.mp4"),
                1024,
                4096,
                now,
                NodeFlags::NONE,
            );
        }
        let deep_dir = big.add_child(NodeId::ROOT, "Deep", 0, 0, now, NodeFlags::IS_DIR);
        let huge_id = big.add_child(
            deep_dir,
            "huge_archive.mp4",
            100_000_000,
            100_000_000,
            now,
            NodeFlags::NONE,
        );
        big.finalize();

        let mut top_results = Vec::new();
        search_tree_streaming(
            &big,
            &filter,
            SearchParams {
                root: NodeId::ROOT,
                metric: SizeMetric::Allocated,
                now_secs: now,
                limit: 50,
            },
            &cancel,
            |batch| top_results = batch,
        );
        assert_eq!(top_results.len(), 50);
        assert_eq!(top_results[0], huge_id);

        let pre_cancelled = AtomicBool::new(true);
        let mut none_collected = Vec::new();
        search_tree_streaming(
            &big,
            &filter,
            SearchParams {
                root: NodeId::ROOT,
                metric: SizeMetric::Allocated,
                now_secs: now,
                limit: 2000,
            },
            &pre_cancelled,
            |batch| none_collected = batch,
        );
        assert!(none_collected.is_empty());
    }

    #[test]
    fn huge_age_filter_does_not_overflow() {
        let f = QueryFilter::parse("age:>999999999999999y");
        assert!(f.min_age_secs.is_none());
    }
}
