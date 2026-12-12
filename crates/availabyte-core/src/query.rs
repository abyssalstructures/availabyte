use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::config::SizeMetric;
use crate::tree::{DiskTree, NodeId};

#[derive(Debug, Clone, Default)]
pub struct QueryFilter {
    pub name_terms: Vec<String>,
    pub in_folders: Vec<String>,
    pub excluded_folders: Vec<String>,
    pub extensions: Vec<String>,
    /// Comparisons are normalized to inclusive bounds when parsed.
    pub min_size: Option<u64>,
    pub max_size: Option<u64>,
    pub min_age_secs: Option<i64>,
    pub max_age_secs: Option<i64>,
    pub only_dirs: bool,
    pub only_files: bool,
    pub only_cache: bool,
    pub only_cloud: bool,
    pub impossible: bool,
}

impl QueryFilter {
    pub fn is_empty(&self) -> bool {
        self.name_terms.is_empty()
            && self.in_folders.is_empty()
            && self.excluded_folders.is_empty()
            && self.extensions.is_empty()
            && self.min_size.is_none()
            && self.max_size.is_none()
            && self.min_age_secs.is_none()
            && self.max_age_secs.is_none()
            && !self.only_dirs
            && !self.only_files
            && !self.only_cache
            && !self.only_cloud
            && !self.impossible
    }

    pub fn parse(raw: &str) -> Self {
        let mut filter = Self::default();
        for token in raw.split_whitespace() {
            let lower = token.to_ascii_lowercase();
            if let Some(ext) = lower
                .strip_prefix("ext:")
                .map(|s| s.trim_start_matches('.'))
                && !ext.is_empty()
            {
                filter.extensions.push(ext.to_owned());
            } else if let Some(term) = lower.strip_prefix("in:").filter(|s| !s.is_empty()) {
                filter.in_folders.push(term.to_owned());
            } else if let Some(term) = lower.strip_prefix("-in:").filter(|s| !s.is_empty()) {
                filter.excluded_folders.push(term.to_owned());
            } else if let Some(age_expr) = lower.strip_prefix("age:") {
                if !apply_comparison(
                    age_expr,
                    |s| parse_duration_secs(s).map(|secs| (secs, false)),
                    &mut filter.min_age_secs,
                    &mut filter.max_age_secs,
                    &mut filter.impossible,
                ) {
                    filter.name_terms.push(lower);
                }
            } else if let Some(kind) = lower.strip_prefix("is:") {
                match kind {
                    "dir" | "folder" => filter.only_dirs = true,
                    "file" => filter.only_files = true,
                    "cache" => filter.only_cache = true,
                    "cloud" => filter.only_cloud = true,
                    _ => filter.name_terms.push(lower),
                }
            } else if !apply_comparison(
                &lower,
                parse_size_bytes,
                &mut filter.min_size,
                &mut filter.max_size,
                &mut filter.impossible,
            ) {
                filter.name_terms.push(lower);
            }
        }
        filter
    }

    pub fn matches(&self, tree: &DiskTree, id: NodeId, metric: SizeMetric, now_secs: i64) -> bool {
        let node = tree.node(id);
        if self.impossible || node.is_removed() {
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
            let age = now_secs.saturating_sub(node.mtime_secs).max(0);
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
            let Some((_, ext)) = name.rsplit_once('.') else {
                return false;
            };
            if node.is_dir() || !self.extensions.iter().any(|e| e.eq_ignore_ascii_case(ext)) {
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

        let in_folder = |term: &str| {
            if term.is_empty() {
                return false;
            }
            let mut parent = node.parent;
            while !parent.is_none() {
                if tree
                    .name(parent)
                    .as_bytes()
                    .windows(term.len())
                    .any(|part| part.eq_ignore_ascii_case(term.as_bytes()))
                {
                    return true;
                }
                parent = tree.node(parent).parent;
            }
            false
        };
        self.in_folders.iter().all(|term| in_folder(term))
            && !self.excluded_folders.iter().any(|term| in_folder(term))
    }
}

/// Larger result windows are delivered once, avoiding repeated large sorts.
pub const FIRST_SEARCH_LIMIT: usize = 500;

#[derive(Debug, Clone, Copy)]
pub struct SearchParams {
    pub root: NodeId,
    pub metric: SizeMetric,
    pub now_secs: i64,
    pub limit: usize,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct SearchResults {
    pub nodes: Vec<NodeId>,
    /// Includes matches outside the displayed window.
    pub total_matches: usize,
}

pub fn search_tree(
    tree: &DiskTree,
    root: NodeId,
    filter: &QueryFilter,
    metric: SizeMetric,
    now_secs: i64,
    limit: usize,
) -> Vec<NodeId> {
    let params = SearchParams {
        root,
        metric,
        now_secs,
        limit,
    };
    search_tree_with_count(tree, filter, params).nodes
}

pub fn search_tree_with_count(
    tree: &DiskTree,
    filter: &QueryFilter,
    params: SearchParams,
) -> SearchResults {
    rank_matches(tree, filter, params, &AtomicBool::new(false), None).unwrap_or_default()
}

pub fn search_tree_streaming(
    tree: &DiskTree,
    filter: &QueryFilter,
    params: SearchParams,
    cancel: &AtomicBool,
    mut on_batch: impl FnMut(Vec<NodeId>),
) {
    search_tree_streaming_with_count(tree, filter, params, cancel, |batch| on_batch(batch.nodes));
}

/// Intermediate batches cover the part of the tree visited so far. The last
/// batch of a completed search always reports the full count, even for limit 0.
pub fn search_tree_streaming_with_count(
    tree: &DiskTree,
    filter: &QueryFilter,
    params: SearchParams,
    cancel: &AtomicBool,
    mut on_batch: impl FnMut(SearchResults),
) {
    if let Some(results) = rank_matches(tree, filter, params, cancel, Some(&mut on_batch)) {
        on_batch(results);
    }
}

// The worst retained item is on top. Equal sizes keep the tree's traversal
// order, so increasing the limit never replaces earlier ties with later ones.
type Ranked = BinaryHeap<(Reverse<u64>, usize, NodeId)>;

fn results(heap: Ranked, total_matches: usize) -> SearchResults {
    let nodes = heap
        .into_sorted_vec()
        .into_iter()
        .map(|(_, _, id)| id)
        .collect();
    SearchResults {
        nodes,
        total_matches,
    }
}

fn rank_matches(
    tree: &DiskTree,
    filter: &QueryFilter,
    params: SearchParams,
    cancel: &AtomicBool,
    mut progress: Option<&mut dyn FnMut(SearchResults)>,
) -> Option<SearchResults> {
    let SearchParams {
        root,
        metric,
        now_secs,
        limit,
    } = params;
    if cancel.load(Ordering::Relaxed) {
        return None;
    }
    if !tree.is_live(root) || filter.impossible {
        return Some(SearchResults::default());
    }

    let recursive = !filter.is_empty();
    let mut heap = Ranked::new();
    let mut total = 0;
    let mut last_flush = Instant::now();
    let mut emitted = false;
    // Only pending siblings along the current path need to be saved.
    let mut pending = vec![tree.node(root).first_child];
    while let Some(id) = pending.pop() {
        if id.is_none() {
            continue;
        }
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let node = tree.node(id);
        if !node.next_sibling.is_none() {
            pending.push(node.next_sibling);
        }
        if node.is_removed() {
            continue;
        }
        if recursive && !node.first_child.is_none() {
            pending.push(node.first_child);
        }
        if recursive && !filter.matches(tree, id, metric, now_secs) {
            continue;
        }
        total += 1;
        let entry = (Reverse(tree.size_of(id, metric)), total, id);
        if heap.len() < limit {
            heap.push(entry);
        } else if let Some(mut worst) = heap.peek_mut()
            && entry < *worst
        {
            *worst = entry;
        } else {
            continue;
        }

        // Avoid repeatedly sorting large pages as the user expands the list.
        if let Some(emit) = progress.as_mut()
            && limit <= FIRST_SEARCH_LIMIT
            && ((!emitted && heap.len() >= 20) || last_flush.elapsed() >= Duration::from_millis(40))
        {
            emit(results(heap.clone(), total));
            emitted = true;
            last_flush = Instant::now();
        }
    }
    if cancel.load(Ordering::Relaxed) {
        return None;
    }
    Some(results(heap, total))
}

/// Intersect a comparison with the existing bounds. Invalid tokens remain literal
/// name terms. A valid strict bound outside the representable range matches nothing.
fn apply_comparison<T: Copy + Ord + Into<i128> + TryFrom<i128>>(
    expr: &str,
    parse: impl FnOnce(&str) -> Option<(T, bool)>,
    min: &mut Option<T>,
    max: &mut Option<T>,
    impossible: &mut bool,
) -> bool {
    let Some(rest) = expr.strip_prefix(['>', '<']) else {
        return false;
    };
    let inclusive = rest.starts_with('=');
    let Some((whole, fractional)) = parse(rest.strip_prefix('=').unwrap_or(rest)) else {
        return false;
    };

    // Widen before adjusting so >u64::MAX and <0 cannot wrap or saturate.
    let floor: i128 = whole.into();
    if expr.starts_with('>') {
        let bound = floor + i128::from(!inclusive || fractional);
        if let Ok(value) = T::try_from(bound) {
            *min = Some(min.map_or(value, |prev| prev.max(value)));
        } else {
            *impossible = true;
        }
    } else {
        let bound = floor - i128::from(!inclusive && !fractional);
        if let Ok(value) = T::try_from(bound) {
            *max = Some(max.map_or(value, |prev| prev.min(value)));
        } else {
            *impossible = true;
        }
    }
    true
}

/// Returns whole bytes and whether a fractional byte remains.
fn parse_size_bytes(raw: &str) -> Option<(u64, bool)> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let split = s
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(s.len());
    let number = &s[..split];
    let (whole, fraction) = number.split_once('.').unwrap_or((number, ""));
    if whole.is_empty() && fraction.is_empty() || !fraction.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let unit = s[split..].trim();
    let mult = match unit {
        "" | "b" => 1,
        "k" | "kb" => 1 << 10,
        "m" | "mb" => 1 << 20,
        "g" | "gb" => 1 << 30,
        "t" | "tb" => 1 << 40,
        _ => return None,
    };
    let units = if whole.is_empty() {
        0
    } else {
        whole.parse::<u64>().ok()?
    };
    // Multiply decimal digits from right to left to avoid floating-point rounding.
    let mut carry = 0;
    let mut fractional = false;
    for digit in fraction.bytes().rev() {
        let product = u64::from(digit - b'0') * mult + carry;
        fractional |= !product.is_multiple_of(10);
        carry = product / 10;
    }
    Some((units.checked_mul(mult)?.checked_add(carry)?, fractional))
}

fn parse_duration_secs(raw: &str) -> Option<i64> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let split = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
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
    fn size_and_age_bounds_intersect_and_respect_equality() {
        let now = 1_750_000_000;
        let mut tree = DiskTree::new_with_root(PathBuf::from("data"));
        let file = tree.add_child(
            NodeId::ROOT,
            "item",
            1536,
            4096,
            now - 7 * 86_400,
            NodeFlags::NONE,
        );
        let matches =
            |query: &str| QueryFilter::parse(query).matches(&tree, file, SizeMetric::Logical, now);
        for query in [
            ">=1.5kb <=1536",
            ">1535.9 <1536.1",
            "age:>=7d age:<=1w",
            "age:>6d age:<8d",
        ] {
            assert!(matches(query), "{query}");
        }
        for query in [
            ">1536 >=1",
            "<1.5kb <=2kb",
            ">=1536.1",
            "<=1535.9",
            "age:>7d age:>=1d",
            "age:<7d age:<=1y",
            "age:>=8d age:<=6d",
        ] {
            assert!(!matches(query), "{query}");
        }
        assert!(QueryFilter::parse(">1536").matches(&tree, file, SizeMetric::Allocated, now));
    }

    #[test]
    fn zero_and_extreme_bounds_do_not_wrap_or_lose_precision() {
        let mut tree = DiskTree::new_with_root(PathBuf::from("data"));
        let zero = tree.add_child(NodeId::ROOT, "empty", 0, 0, 1, NodeFlags::NONE);
        let max = tree.add_child(NodeId::ROOT, "huge", u64::MAX, u64::MAX, 0, NodeFlags::NONE);
        let matches = |id, query: &str| {
            QueryFilter::parse(query).matches(&tree, id, SizeMetric::Allocated, 1)
        };
        assert!(matches(zero, ">=0 <=0 age:>=0s age:<=0s"));
        for query in [
            ">0",
            "<0",
            "age:>0s",
            "age:<0s",
            "age:>9223372036854775807s",
        ] {
            assert!(!matches(zero, query), "{query}");
        }
        assert!(matches(max, ">18446744073709551614 <=18446744073709551615"));
        assert!(!matches(max, ">18446744073709551615"));
        assert!(!matches(max, "age:>=0s")); // Unknown modification time.
    }

    #[test]
    fn malformed_filters_are_literal_name_terms() {
        for token in [
            "ext:",
            "ext:.",
            "in:",
            "-in:",
            "age:7d",
            "age:>=?",
            ">1.2.3",
            "<1zz",
            "age:>999999999999999y",
            ">18446744073709551616",
        ] {
            let filter = QueryFilter::parse(token);
            assert!(!filter.is_empty());
            assert_eq!(filter.name_terms, [token]);
        }
    }

    #[test]
    fn folder_terms_match_ancestors_and_respect_exclusions() {
        let mut tree = DiskTree::new_with_root(PathBuf::from("MyDownloads"));
        let docs = tree.add_child(NodeId::ROOT, "Docs", 0, 0, 1, NodeFlags::IS_DIR);
        let cache = tree.add_child(docs, "BuildCache", 0, 0, 1, NodeFlags::IS_DIR);
        let keep = tree.add_child(docs, "item.ZIP", 100, 100, 1, NodeFlags::NONE);
        let cached = tree.add_child(cache, "item.ZIP", 200, 200, 1, NodeFlags::NONE);
        tree.add_child(docs, "another.zip", 0, 0, 1, NodeFlags::IS_DIR);
        tree.finalize();

        let results = |tree: &DiskTree, query: &str| {
            let filter = QueryFilter::parse(query);
            search_tree(tree, NodeId::ROOT, &filter, SizeMetric::Allocated, 1, 50)
        };
        assert_eq!(
            results(&tree, "in:downloads in:DOC ext:.zip"),
            vec![cached, keep]
        );
        assert_eq!(results(&tree, "in:doc -in:CACHE ext:zip"), vec![keep]);
        assert_eq!(results(&tree, "in:cache item"), vec![cached]);
        assert!(results(&tree, "in:item").is_empty());
        tree.mark_removed(cache);
        assert_eq!(results(&tree, "in:doc ext:zip"), vec![keep]);
        tree.mark_removed(keep);
        assert!(results(&tree, "in:doc ext:zip").is_empty());
    }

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

        let mut top_results = SearchResults::default();
        search_tree_streaming_with_count(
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
        assert_eq!(top_results.total_matches, 2_501);
        assert_eq!(top_results.nodes.len(), 50);
        assert_eq!(top_results.nodes[0], huge_id);
        let expanded = search_tree_with_count(
            &big,
            &filter,
            SearchParams {
                limit: 1_000,
                ..params
            },
        );
        assert_eq!(expanded.total_matches, 2_501);
        assert!(expanded.nodes.starts_with(&top_results.nodes));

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

        let mut previews = 0;
        search_tree_streaming_with_count(&big, &filter, params, &cancel, |batch| {
            previews += 1;
            assert!(batch.total_matches < 2_501);
            cancel.store(true, Ordering::Relaxed);
        });
        assert_eq!(previews, 1);
    }

    #[test]
    fn direct_and_recursive_results_honor_the_metric_scope_and_limit() {
        let mut tree = DiskTree::new_with_root("root".into());
        let dir = tree.add_child(NodeId::ROOT, "folder", 0, 0, 1, NodeFlags::IS_DIR);
        let nested = tree.add_child(dir, "remote", 42, 0, 1, NodeFlags::IS_CLOUD_ONLY);
        let local = tree.add_child(NodeId::ROOT, "local", 1, 4096, 1, NodeFlags::NONE);
        tree.finalize();
        let mut params = SearchParams {
            root: NodeId::ROOT,
            metric: SizeMetric::Logical,
            now_secs: 1,
            limit: 1,
        };
        let empty = QueryFilter::parse("   ");
        let files = QueryFilter::parse("is:file");
        assert_eq!(search_tree_with_count(&tree, &empty, params).nodes, [dir]);
        assert_eq!(
            search_tree_with_count(&tree, &files, params).nodes,
            [nested]
        );
        params.metric = SizeMetric::Allocated;
        assert_eq!(search_tree_with_count(&tree, &files, params).nodes, [local]);
        params.limit = 0;
        for filter in [&files, &empty] {
            let result = search_tree_with_count(&tree, filter, params);
            assert!(result.nodes.is_empty());
            assert_eq!(result.total_matches, 2);
            let mut batches = Vec::new();
            search_tree_streaming_with_count(
                &tree,
                filter,
                params,
                &AtomicBool::new(false),
                |batch| {
                    batches.push(batch);
                },
            );
            assert_eq!(batches, [result]);
        }
        params.limit = usize::MAX;
        params.root = dir;
        assert_eq!(
            search_tree_with_count(&tree, &files, params).nodes,
            [nested]
        );
        tree.mark_removed(dir);
        assert_eq!(
            search_tree_with_count(&tree, &files, params).total_matches,
            0
        );
        params.root = NodeId::NONE;
        assert_eq!(
            search_tree_with_count(&tree, &empty, params).total_matches,
            0
        );
    }
}
