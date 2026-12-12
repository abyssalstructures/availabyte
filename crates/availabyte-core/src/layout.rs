use std::f32::consts::{FRAC_PI_2, TAU};

use crate::category::FileCategory;
use crate::config::SizeMetric;
use crate::tree::{DiskTree, NodeId};

/// A group represents the small, positive-size children of one directory.
/// It has no file identity and must never be passed to navigation or cleanup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChartItem {
    Node(NodeId),
    Other { parent: NodeId, count: usize },
}

impl ChartItem {
    pub fn node_id(self) -> Option<NodeId> {
        match self {
            Self::Node(id) => Some(id),
            Self::Other { .. } => None,
        }
    }
}

/// Keep only the children that fit the chart's resolution and budget. Account
/// for the rest in one group, so all proportions use the full directory size.
fn chart_items(
    tree: &DiskTree,
    parent: NodeId,
    metric: SizeMetric,
    min_size: f64,
    limit: usize,
) -> Vec<(ChartItem, FileCategory, u64)> {
    let mut ids = tree.children(parent);
    let mut count = 0;
    ids.retain(|&id| {
        let size = tree.size_of(id, metric);
        if size > 0 {
            count += 1;
        }
        size > 0 && size as f64 >= min_size
    });
    let rank = |&id: &NodeId| (std::cmp::Reverse(tree.size_of(id, metric)), tree.name(id));
    if count > limit && ids.len() >= limit {
        // Reserve one slot for the group without sorting millions of siblings.
        ids.select_nth_unstable_by_key(limit - 1, rank);
        ids.truncate(limit - 1);
    }
    ids.sort_unstable_by_key(rank);

    let mut remaining = tree.size_of(parent, metric);
    let mut items = Vec::with_capacity(ids.len() + 1);
    for id in ids {
        let size = tree.size_of(id, metric);
        remaining = remaining.saturating_sub(size);
        items.push((ChartItem::Node(id), tree.node(id).category, size));
    }
    if count > items.len() {
        let count = count - items.len();
        items.push((
            ChartItem::Other { parent, count },
            FileCategory::Other,
            remaining,
        ));
    }
    items
}

#[derive(Debug, Clone, Copy)]
pub struct SunburstArc {
    pub item: ChartItem,
    pub depth: u8,
    pub start_angle: f32,
    pub end_angle: f32,
    pub category: FileCategory,
    pub size: u64,
    pub fraction: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SunburstHit {
    None,
    Center,
    Arc(NodeId),
    Other {
        parent: NodeId,
        count: usize,
        size: u64,
    },
}

pub fn compute_sunburst(
    tree: &DiskTree,
    root: NodeId,
    metric: SizeMetric,
    max_depth: u8,
    min_sweep_rad: f32,
) -> Vec<SunburstArc> {
    let root_total = tree.size_of(root, metric);
    if root_total == 0 || max_depth == 0 {
        return Vec::new();
    }

    let mut arcs = Vec::new();
    let mut stack = vec![(root, 1u8, -FRAC_PI_2, -FRAC_PI_2 + TAU)];

    while let Some((node_id, depth, parent_start, parent_end)) = stack.pop() {
        let parent_total = tree.size_of(node_id, metric);
        if parent_total == 0 {
            continue;
        }
        let parent_sweep = parent_end - parent_start;
        let min_size = parent_total as f64 * min_sweep_rad as f64 / parent_sweep as f64;
        let mut cursor = parent_start;
        let mut covered = 0u64;

        for (item, category, size) in chart_items(tree, node_id, metric, min_size, usize::MAX) {
            covered = covered.saturating_add(size);
            let end_angle = if covered == parent_total {
                parent_end
            } else {
                parent_start + (parent_sweep as f64 * covered as f64 / parent_total as f64) as f32
            };

            arcs.push(SunburstArc {
                item,
                depth,
                start_angle: cursor,
                end_angle,
                category,
                size,
                fraction: (size as f64 / root_total as f64) as f32,
            });

            if depth < max_depth
                && let ChartItem::Node(child) = item
                && tree.node(child).is_dir()
            {
                stack.push((child, depth + 1, cursor, end_angle));
            }
            cursor = end_angle;
        }
    }

    arcs
}

pub fn hit_test_sunburst(
    arcs: &[SunburstArc],
    dx: f32,
    dy: f32,
    inner_radius: f32,
    ring_thickness: f32,
) -> SunburstHit {
    let dist = (dx * dx + dy * dy).sqrt();
    if dist < inner_radius {
        return SunburstHit::Center;
    }

    let rel_r = dist - inner_radius;
    if rel_r < 0.0 {
        return SunburstHit::Center;
    }
    let ring = ((rel_r / ring_thickness).floor() as u8).saturating_add(1);

    // Normalize angle into [-FRAC_PI_2, -FRAC_PI_2 + TAU)
    let mut angle = dy.atan2(dx);
    while angle < -FRAC_PI_2 {
        angle += TAU;
    }
    while angle >= -FRAC_PI_2 + TAU {
        angle -= TAU;
    }

    for arc in arcs {
        if arc.depth == ring && angle >= arc.start_angle && angle <= arc.end_angle {
            return match arc.item {
                ChartItem::Node(id) => SunburstHit::Arc(id),
                ChartItem::Other { parent, count } => SunburstHit::Other {
                    parent,
                    count,
                    size: arc.size,
                },
            };
        }
    }

    SunburstHit::None
}

#[derive(Debug, Clone, Copy)]
pub struct TreemapRect {
    pub item: ChartItem,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub category: FileCategory,
    pub size: u64,
}

#[derive(Debug, Clone, Copy)]
struct WeightedItem {
    item: ChartItem,
    category: FileCategory,
    size: u64,
    area: f32,
}

pub fn compute_treemap(
    tree: &DiskTree,
    root: NodeId,
    metric: SizeMetric,
    width: f32,
    height: f32,
) -> Vec<TreemapRect> {
    if width <= 4.0 || height <= 4.0 {
        return Vec::new();
    }

    let total_size = tree.size_of(root, metric);
    if total_size == 0 {
        return Vec::new();
    }

    let total_area = width * height;
    let min_size = 2.0 * total_size as f64 / total_area as f64;
    let mut entries = chart_items(tree, root, metric, min_size, 180);
    // The aggregate can be the largest rectangle. Squarify in descending area.
    entries.sort_by_key(|a| std::cmp::Reverse(a.2));
    let items: Vec<WeightedItem> = entries
        .into_iter()
        .map(|(item, category, size)| WeightedItem {
            item,
            category,
            size,
            area: ((size as f64 / total_size as f64) * total_area as f64) as f32,
        })
        .collect();

    let mut out = Vec::with_capacity(items.len());
    squarify(&items, 0.0, 0.0, width, height, &mut out);
    out
}

fn squarify(
    items: &[WeightedItem],
    mut x: f32,
    mut y: f32,
    mut w: f32,
    mut h: f32,
    out: &mut Vec<TreemapRect>,
) {
    let mut idx = 0;
    let mut bytes_left: u128 = items.iter().map(|item| item.size as u128).sum();
    while idx < items.len() && w > 0.0 && h > 0.0 {
        let short_side = w.min(h);
        let mut row_end = idx + 1;
        let mut best_worst = worst_aspect(&items[idx..row_end], short_side);

        while row_end < items.len() {
            let next_worst = worst_aspect(&items[idx..=row_end], short_side);
            if next_worst <= best_worst {
                best_worst = next_worst;
                row_end += 1;
            } else {
                break;
            }
        }

        let row = &items[idx..row_end];
        let row_area: f32 = row.iter().map(|i| i.area).sum();
        // Subtract bytes before converting to pixels. Subtracting a nearly
        // full-width f32 rectangle could otherwise erase a small remainder.
        let row_bytes: u128 = row.iter().map(|item| item.size as u128).sum();
        let row_fraction = (row_bytes as f64 / bytes_left as f64) as f32;
        let remaining_fraction = ((bytes_left - row_bytes) as f64 / bytes_left as f64) as f32;
        bytes_left -= row_bytes;
        if w >= h {
            let row_w = w * row_fraction;
            let mut cy = y;
            for item in row {
                let ih = if row_area > 0.0 {
                    (item.area / row_area) * h
                } else {
                    0.0
                };
                if row_w > 0.0 && ih > 0.0 {
                    out.push(TreemapRect {
                        item: item.item,
                        x,
                        y: cy,
                        w: row_w,
                        h: ih,
                        category: item.category,
                        size: item.size,
                    });
                }
                cy += ih;
            }
            x += row_w;
            w *= remaining_fraction;
        } else {
            let row_h = h * row_fraction;
            let mut cx = x;
            for item in row {
                let iw = if row_area > 0.0 {
                    (item.area / row_area) * w
                } else {
                    0.0
                };
                if iw > 0.0 && row_h > 0.0 {
                    out.push(TreemapRect {
                        item: item.item,
                        x: cx,
                        y,
                        w: iw,
                        h: row_h,
                        category: item.category,
                        size: item.size,
                    });
                }
                cx += iw;
            }
            y += row_h;
            h *= remaining_fraction;
        }

        idx = row_end;
    }
}

fn worst_aspect(row: &[WeightedItem], short_side: f32) -> f32 {
    if row.is_empty() || short_side <= 0.0 {
        return f32::MAX;
    }
    let sum: f32 = row.iter().map(|i| i.area).sum();
    if sum <= 0.0 {
        return f32::MAX;
    }
    let s2 = sum * sum;
    let w2 = short_side * short_side;
    let mut worst = 0.0_f32;
    for item in row {
        if item.area <= 0.0 {
            continue;
        }
        let r1 = (w2 * item.area) / s2;
        let r2 = s2 / (w2 * item.area);
        worst = worst.max(r1.max(r2));
    }
    worst
}

/// Includes aggregate blocks for inspection, even though they cannot be opened.
pub fn treemap_rect_at(rects: &[TreemapRect], x: f32, y: f32) -> Option<&TreemapRect> {
    rects
        .iter()
        .find(|r| x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h)
}

pub fn hit_test_treemap(rects: &[TreemapRect], x: f32, y: f32) -> Option<NodeId> {
    treemap_rect_at(rects, x, y)?.item.node_id()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::tree::NodeFlags;

    #[test]
    fn sunburst_and_treemap_layouts() {
        let mut tree = DiskTree::new_with_root(PathBuf::from("C:\\"));
        let a = tree.add_child(NodeId::ROOT, "Games", 0, 0, 100, NodeFlags::IS_DIR);
        let b = tree.add_child(NodeId::ROOT, "Media", 0, 0, 100, NodeFlags::IS_DIR);
        tree.add_child(a, "big.pak", 300_000, 300_000, 100, NodeFlags::NONE);
        tree.add_child(b, "clip.mp4", 100_000, 100_000, 100, NodeFlags::NONE);
        tree.finalize();

        let arcs = compute_sunburst(&tree, NodeId::ROOT, SizeMetric::Allocated, 3, 0.01);
        assert_eq!(arcs.len(), 4);
        assert_eq!(
            hit_test_sunburst(&arcs, 0.0, 0.0, 50.0, 30.0),
            SunburstHit::Center
        );
        // Right side (dx=+65, dy=0) falls inside ring 1 first quarter (Games)
        assert_eq!(
            hit_test_sunburst(&arcs, 65.0, 0.0, 50.0, 30.0),
            SunburstHit::Arc(a)
        );

        let rects = compute_treemap(&tree, NodeId::ROOT, SizeMetric::Allocated, 400.0, 200.0);
        assert_eq!(rects.len(), 2);
        let hit = hit_test_treemap(&rects, 10.0, 10.0);
        assert_eq!(hit, Some(a));
    }

    #[test]
    fn uniform_directory_retains_all_bytes_and_groups_are_inspectable_only() {
        let root = NodeId::ROOT;
        let mut tree = DiskTree::new_with_root(PathBuf::from("many"));
        for i in 0..1_000 {
            tree.add_child(root, &i.to_string(), 10, 10, 0, NodeFlags::NONE);
        }
        tree.finalize();
        let arcs = compute_sunburst(&tree, root, SizeMetric::Allocated, 3, 0.02);
        assert_eq!(arcs.len(), 1);
        assert_eq!(arcs[0].fraction, 1.0);
        assert!((arcs[0].end_angle - arcs[0].start_angle - TAU).abs() < 1e-5);
        assert_eq!(
            hit_test_sunburst(&arcs, 65.0, 0.0, 50.0, 30.0),
            SunburstHit::Other {
                parent: root,
                count: 1_000,
                size: 10_000
            }
        );

        let rects = compute_treemap(&tree, root, SizeMetric::Allocated, 400.0, 200.0);
        assert_eq!(rects.len(), 180);
        assert_eq!(rects.iter().map(|rect| rect.size).sum::<u64>(), 10_000);
        let group = treemap_rect_at(&rects, 10.0, 10.0).unwrap();
        assert_eq!(
            group.item,
            ChartItem::Other {
                parent: root,
                count: 821
            }
        );
        assert_eq!(hit_test_treemap(&rects, 10.0, 10.0), None);
        for rect in rects {
            assert!(rect.x >= 0.0 && rect.x + rect.w <= 400.001);
            assert!(rect.y >= 0.0 && rect.y + rect.h <= 200.001);
            let expected = 80_000.0 * rect.size as f32 / 10_000.0;
            assert!((rect.w * rect.h - expected).abs() < 0.01);
        }
    }

    #[test]
    fn subpixel_children_do_not_inflate_the_largest_file() {
        let root = NodeId::ROOT;
        let mut tree = DiskTree::new_with_root(PathBuf::from("uneven"));
        let big = tree.add_child(root, "large", 999_000, 999_000, 0, NodeFlags::NONE);
        for i in 0..100 {
            tree.add_child(root, &i.to_string(), 10, 10, 0, NodeFlags::NONE);
        }
        tree.finalize();
        let other = ChartItem::Other {
            parent: root,
            count: 100,
        };
        let arcs = compute_sunburst(&tree, root, SizeMetric::Allocated, 3, 0.02);
        assert_eq!(arcs.len(), 2);
        assert_eq!(arcs[0].item, ChartItem::Node(big));
        assert_eq!(arcs[1].item, other);
        assert_eq!(arcs[1].size, 1_000);
        assert!((arcs[1].end_angle - arcs[1].start_angle - TAU / 1_000.0).abs() < 1e-5);

        let rects = compute_treemap(&tree, root, SizeMetric::Allocated, 200.0, 100.0);
        assert_eq!(rects.len(), 2);
        assert_eq!(rects[1].item, other);
        assert!((rects[1].w * rects[1].h - 20.0).abs() < 0.001);
        assert_eq!(hit_test_treemap(&rects, 199.9, 50.0), None);
        assert_eq!(hit_test_treemap(&rects, 199.0, 50.0), Some(big));
    }

    #[test]
    fn nested_groups_follow_the_active_metric_and_exclude_removed_or_empty_files() {
        let root = NodeId::ROOT;
        let mut tree = DiskTree::new_with_root(PathBuf::from("mixed"));
        let dir = tree.add_child(root, "folder", 0, 0, 0, NodeFlags::IS_DIR);
        let local = tree.add_child(root, "local", 50, 50, 0, NodeFlags::NONE);
        tree.add_child(dir, "empty", 0, 0, 0, NodeFlags::NONE);
        let gone = tree.add_child(dir, "gone", 200, 200, 0, NodeFlags::NONE);
        for i in 0..500 {
            tree.add_child(dir, &i.to_string(), 1, 0, 0, NodeFlags::IS_CLOUD_ONLY);
        }
        tree.finalize();
        tree.mark_removed(gone);
        assert!(compute_sunburst(&tree, dir, SizeMetric::Allocated, 3, 0.02).is_empty());
        assert!(compute_treemap(&tree, dir, SizeMetric::Allocated, 200.0, 200.0).is_empty());
        let physical = compute_sunburst(&tree, root, SizeMetric::Allocated, 3, 0.02);
        assert_eq!(physical.len(), 1);
        assert_eq!(physical[0].item, ChartItem::Node(local));

        let arcs = compute_sunburst(&tree, root, SizeMetric::Logical, 3, 0.02);
        assert_eq!(arcs.len(), 3);
        assert_eq!(arcs[0].item, ChartItem::Node(dir));
        assert_eq!(
            arcs[2].item,
            ChartItem::Other {
                parent: dir,
                count: 500
            }
        );
        assert_eq!(arcs[2].depth, 2);
        assert_eq!(arcs[2].size, 500);
        assert_eq!(arcs[2].start_angle, arcs[0].start_angle);
        assert_eq!(arcs[2].end_angle, arcs[0].end_angle);
        let rects = compute_treemap(&tree, dir, SizeMetric::Logical, 20.0, 20.0);
        assert_eq!(rects.len(), 1);
        assert_eq!(rects[0].item, arcs[2].item);
        assert_eq!(rects[0].size, 500);
    }
}
