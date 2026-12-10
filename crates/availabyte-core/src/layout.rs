use std::f32::consts::{FRAC_PI_2, TAU};

use crate::category::FileCategory;
use crate::config::SizeMetric;
use crate::tree::{DiskTree, NodeId};

#[derive(Debug, Clone, Copy)]
pub struct SunburstArc {
    pub node_id: NodeId,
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
}

pub fn compute_sunburst(
    tree: &DiskTree,
    root: NodeId,
    metric: SizeMetric,
    max_depth: u8,
    min_sweep_rad: f32,
) -> Vec<SunburstArc> {
    let root_total = tree.size_of(root, metric);
    if root_total == 0 {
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
        let mut cursor = parent_start;

        for child in tree.children(node_id) {
            let child_size = tree.size_of(child, metric);
            if child_size == 0 {
                continue;
            }
            let frac_of_parent = child_size as f64 / parent_total as f64;
            let sweep = (parent_sweep as f64 * frac_of_parent) as f32;
            if sweep < min_sweep_rad {
                continue;
            }
            let clamped_sweep = sweep.min(TAU - 0.002);
            let end_angle = cursor + clamped_sweep;
            let cat = tree.node(child).category;

            arcs.push(SunburstArc {
                node_id: child,
                depth,
                start_angle: cursor,
                end_angle,
                category: cat,
                size: child_size,
                fraction: (child_size as f64 / root_total as f64) as f32,
            });

            if depth < max_depth && tree.node(child).is_dir() {
                stack.push((child, depth + 1, cursor, cursor + sweep));
            }
            cursor += sweep;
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
    let ring = (rel_r / ring_thickness).floor() as u8 + 1;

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
            return SunburstHit::Arc(arc.node_id);
        }
    }

    SunburstHit::None
}

#[derive(Debug, Clone, Copy)]
pub struct TreemapRect {
    pub node_id: NodeId,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub category: FileCategory,
    pub size: u64,
}

#[derive(Debug, Clone, Copy)]
struct WeightedItem {
    node_id: NodeId,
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

    let mut entries: Vec<(NodeId, FileCategory, u64)> = tree
        .children(root)
        .into_iter()
        .filter_map(|id| {
            let sz = tree.size_of(id, metric);
            if sz > 0 {
                Some((id, tree.node(id).category, sz))
            } else {
                None
            }
        })
        .collect();

    if entries.is_empty() {
        return Vec::new();
    }

    entries.sort_by_key(|a| std::cmp::Reverse(a.2));
    entries.truncate(180);

    let total_size: u64 = entries.iter().map(|e| e.2).sum();
    if total_size == 0 {
        return Vec::new();
    }

    let total_area = width * height;
    let items: Vec<WeightedItem> = entries
        .into_iter()
        .filter_map(|(node_id, category, size)| {
            let area = ((size as f64 / total_size as f64) * total_area as f64) as f32;
            if area >= 2.0 {
                Some(WeightedItem {
                    node_id,
                    category,
                    size,
                    area,
                })
            } else {
                None
            }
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
    while idx < items.len() && w > 0.5 && h > 0.5 {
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
        if w >= h {
            let row_w = (row_area / h).min(w);
            let mut cy = y;
            for item in row {
                let ih = if row_area > 0.0 {
                    (item.area / row_area) * h
                } else {
                    0.0
                };
                if row_w > 0.5 && ih > 0.5 {
                    out.push(TreemapRect {
                        node_id: item.node_id,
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
            w -= row_w;
        } else {
            let row_h = (row_area / w).min(h);
            let mut cx = x;
            for item in row {
                let iw = if row_area > 0.0 {
                    (item.area / row_area) * w
                } else {
                    0.0
                };
                if iw > 0.5 && row_h > 0.5 {
                    out.push(TreemapRect {
                        node_id: item.node_id,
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
            h -= row_h;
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

pub fn hit_test_treemap(rects: &[TreemapRect], x: f32, y: f32) -> Option<NodeId> {
    rects
        .iter()
        .find(|r| x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h)
        .map(|r| r.node_id)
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
}
