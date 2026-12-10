use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use availabyte_core::{
    AppSettings, DEFAULT_OVERVIEW_TOP_HEIGHT, DEFAULT_SIDEBAR_WIDTH, DEFAULT_SUGGESTIONS_WIDTH,
    DiskTree, DuplicateGroup, DuplicateProgress, InsightGroup, NodeId, QueryFilter, ScanEnginePref,
    SearchParams, Snapshot, SnapshotDiff, SunburstArc, ThemeMode, TreemapRect, VizMode,
    analyze_insights, compute_sunburst, compute_treemap, create_snapshot, diff_snapshots,
    find_duplicates, format_bytes, list_snapshots, load_settings, save_settings, save_snapshot,
    search_tree_streaming,
};
use availabyte_platform::{
    ScanProgress, ScanRequest, VolumeInfo, is_elevated, list_volumes, move_to_trash, pick_folder,
    relaunch_elevated, reveal_in_file_manager, scan_path,
};
use gpui::{
    Bounds, Context, FocusHandle, KeyDownEvent, MouseButton, MouseMoveEvent, Pixels, Point, Render,
    ScrollHandle, UniformListScrollHandle, Window, div, point, prelude::*, px,
};

use crate::theme::ThemePalette;
use crate::ui;
use crate::ui::scrollbar::{ActiveScrollbarDrag, apply_scrollbar_pointer};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavTab {
    Overview,
    Insights,
    Duplicates,
    History,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResizeTarget {
    Sidebar,
    OverviewTopHeight,
    SuggestionsWidth,
}

#[derive(Debug, Clone, Copy)]
pub struct ActiveResize {
    pub target: ResizeTarget,
    pub start_pos: Point<Pixels>,
    pub start_value: f32,
}

pub struct AvailabyteApp {
    pub volumes: Vec<VolumeInfo>,
    pub is_elevated: bool,
    pub is_elevating: bool,
    pub active_tab: NavTab,
    pub viz_mode: VizMode,

    pub tree: Option<Arc<DiskTree>>,
    pub cached_scans: HashMap<PathBuf, Arc<DiskTree>>,
    pub active_target: Option<PathBuf>,
    pub current_root: NodeId,
    pub hovered_node: Option<NodeId>,
    pub selected_node: Option<NodeId>,

    pub search_query: String,
    pub search_focused: bool,
    pub root_focus_handle: FocusHandle,
    pub filtered_nodes: Vec<NodeId>,
    pub search_cancel: Arc<AtomicBool>,
    pub search_generation: u64,
    pub is_searching_tree: bool,

    pub staged_nodes: HashSet<NodeId>,
    pub confirm_trash_open: bool,
    pub status_toast: Option<String>,

    pub insights: Vec<InsightGroup>,
    pub expanded_insight: Option<usize>,

    pub dupe_groups: Vec<DuplicateGroup>,
    pub is_finding_dupes: bool,
    pub dupe_progress: Arc<DuplicateProgress>,
    pub dupe_cancel: Arc<AtomicBool>,

    pub is_scanning: bool,
    pub scanning_label: String,
    pub scanning_path: Option<PathBuf>,
    pub scan_progress: Arc<ScanProgress>,
    pub scan_cancel: Arc<AtomicBool>,
    pub scan_generation: u64,
    pub is_picking_folder: bool,

    pub snapshots: Vec<Snapshot>,
    pub selected_diff: Option<(usize, usize, SnapshotDiff)>,

    pub settings: AppSettings,
    pub theme_blend: f32,
    pub theme_anim_gen: u64,
    pub active_resize: Option<ActiveResize>,
    pub active_scrollbar: Option<ActiveScrollbarDrag>,

    // Cached geometry for GPU canvas hit testing
    pub sunburst_bounds: Rc<Cell<Bounds<Pixels>>>,
    pub sunburst_arcs: Vec<SunburstArc>,
    pub treemap_bounds: Rc<Cell<Bounds<Pixels>>>,
    pub treemap_rects: Vec<TreemapRect>,

    pub drives_scroll: ScrollHandle,
    pub suggestions_scroll: ScrollHandle,
    pub dupes_scroll: ScrollHandle,
    pub insights_scroll: ScrollHandle,
    pub history_scroll: ScrollHandle,
    pub settings_scroll: ScrollHandle,
    pub table_scroll: UniformListScrollHandle,
}

impl AvailabyteApp {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = load_settings();
        let theme_blend = match settings.theme {
            ThemeMode::Dark => 0.0,
            ThemeMode::Light => 1.0,
        };
        let root_focus_handle = cx.focus_handle();
        window.focus(&root_focus_handle, cx);

        let volumes = list_volumes();
        let is_elevated = is_elevated();
        let snapshots = list_snapshots();
        let default_viz = settings.default_viz;

        Self {
            volumes,
            is_elevated,
            is_elevating: false,
            active_tab: NavTab::Overview,
            viz_mode: default_viz,
            tree: None,
            cached_scans: HashMap::new(),
            active_target: None,
            current_root: NodeId::ROOT,
            hovered_node: None,
            selected_node: None,
            search_query: String::new(),
            search_focused: false,
            root_focus_handle,
            filtered_nodes: Vec::new(),
            search_cancel: Arc::new(AtomicBool::new(false)),
            search_generation: 0,
            is_searching_tree: false,
            staged_nodes: HashSet::new(),
            confirm_trash_open: false,
            status_toast: None,
            insights: Vec::new(),
            expanded_insight: Some(0),
            dupe_groups: Vec::new(),
            is_finding_dupes: false,
            dupe_progress: Arc::new(DuplicateProgress::default()),
            dupe_cancel: Arc::new(AtomicBool::new(false)),
            is_scanning: false,
            scanning_label: String::new(),
            scanning_path: None,
            scan_progress: Arc::new(ScanProgress::default()),
            scan_cancel: Arc::new(AtomicBool::new(false)),
            scan_generation: 0,
            is_picking_folder: false,
            snapshots,
            selected_diff: None,
            settings,
            theme_blend,
            theme_anim_gen: 0,
            active_resize: None,
            active_scrollbar: None,
            sunburst_bounds: Rc::new(Cell::new(Bounds::default())),
            sunburst_arcs: Vec::new(),
            treemap_bounds: Rc::new(Cell::new(Bounds::default())),
            treemap_rects: Vec::new(),
            drives_scroll: ScrollHandle::new(),
            suggestions_scroll: ScrollHandle::new(),
            dupes_scroll: ScrollHandle::new(),
            insights_scroll: ScrollHandle::new(),
            history_scroll: ScrollHandle::new(),
            settings_scroll: ScrollHandle::new(),
            table_scroll: UniformListScrollHandle::new(),
        }
    }

    pub fn palette(&self) -> ThemePalette {
        ThemePalette::for_blend(self.theme_blend)
    }

    pub fn is_dragging_scrollbar(&self, id: &str) -> bool {
        self.active_scrollbar.as_ref().is_some_and(|d| d.id == id)
    }

    pub fn reset_table_scroll(&self) {
        let handle = self.table_scroll.0.borrow().base_handle.clone();
        handle.set_offset(point(px(0.0), px(0.0)));
    }

    pub fn is_viewing_active_scan(&self) -> bool {
        self.is_scanning
            && self.active_target.is_some()
            && self.active_target == self.scanning_path
    }

    pub fn active_volume_disclaimer(&self) -> Option<String> {
        let target = self.active_target.as_ref().or(self.scanning_path.as_ref())?;
        self.volumes
            .iter()
            .find(|v| &v.mount_point == target)
            .and_then(|v| v.cloud_disclaimer())
    }

    pub fn select_or_scan_volume(&mut self, vol: &VolumeInfo, cx: &mut Context<Self>) {
        if self.is_scanning && self.scanning_path.as_ref() == Some(&vol.mount_point) {
            self.search_cancel.store(true, Ordering::Relaxed);
            self.is_searching_tree = false;
            self.active_target = Some(vol.mount_point.clone());
            self.tree = None;
            self.filtered_nodes.clear();
            self.insights.clear();
            self.sunburst_arcs.clear();
            self.treemap_rects.clear();
            self.staged_nodes.clear();
            self.hovered_node = None;
            self.selected_node = None;
            self.active_tab = NavTab::Overview;
            cx.notify();
            return;
        }

        if let Some(cached) = self.cached_scans.get(&vol.mount_point).cloned() {
            self.search_cancel.store(true, Ordering::Relaxed);
            self.is_searching_tree = false;
            self.active_target = Some(vol.mount_point.clone());
            self.tree = Some(cached);
            self.current_root = NodeId::ROOT;
            self.hovered_node = None;
            self.selected_node = None;
            self.staged_nodes.clear();
            self.dupe_groups.clear();
            self.search_query.clear();
            self.active_tab = NavTab::Overview;
            self.reset_table_scroll();
            self.recompute_derived(cx);
            cx.notify();
            return;
        }

        self.start_scan_volume(vol, cx);
    }

    pub fn start_scan_volume(&mut self, vol: &VolumeInfo, cx: &mut Context<Self>) {
        self.start_scan(
            vol.mount_point.clone(),
            vol.total_bytes,
            vol.used_bytes,
            vol.display_name.clone(),
            cx,
        );
    }

    pub fn start_scan_custom_folder(&mut self, cx: &mut Context<Self>) {
        if self.is_picking_folder {
            return;
        }
        self.is_picking_folder = true;
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(pick_folder());
        });

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(60))
                    .await;
                match rx.try_recv() {
                    Ok(maybe_path) => {
                        let _ = this.update(cx, |app, cx| {
                            app.is_picking_folder = false;
                            if let Some(path) = maybe_path {
                                let label = path.to_string_lossy().into_owned();
                                app.start_scan(path, 0, 0, label, cx);
                            } else {
                                cx.notify();
                            }
                        });
                        break;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        let _ = this.update(cx, |app, cx| {
                            app.is_picking_folder = false;
                            cx.notify();
                        });
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => {}
                }
            }
        })
        .detach();
    }

    pub fn rescan_current(&mut self, cx: &mut Context<Self>) {
        let Some(tree) = &self.tree else {
            return;
        };
        let path = tree.root_path.clone();
        let total = tree.volume_total_bytes;
        let used = tree.volume_used_bytes;
        let label = path.to_string_lossy().into_owned();
        self.start_scan(path, total, used, label, cx);
    }

    pub fn start_scan(
        &mut self,
        path: PathBuf,
        volume_total_bytes: u64,
        volume_used_bytes: u64,
        label: String,
        cx: &mut Context<Self>,
    ) {
        self.scan_cancel.store(true, Ordering::Relaxed);
        self.search_cancel.store(true, Ordering::Relaxed);
        self.is_searching_tree = false;
        self.scan_generation = self.scan_generation.wrapping_add(1);
        let generation = self.scan_generation;

        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(ScanProgress::default());
        self.scan_cancel = cancel.clone();
        self.scan_progress = progress.clone();
        self.is_scanning = true;
        self.scanning_label = label.clone();
        self.scanning_path = Some(path.clone());
        self.active_target = Some(path.clone());

        // Clear the active scan view immediately so the scan indicator replaces any old drive data.
        self.tree = None;
        self.current_root = NodeId::ROOT;
        self.hovered_node = None;
        self.selected_node = None;
        self.staged_nodes.clear();
        self.dupe_groups.clear();
        self.filtered_nodes.clear();
        self.insights.clear();
        self.sunburst_arcs.clear();
        self.treemap_rects.clear();
        self.search_query.clear();
        self.reset_table_scroll();

        self.active_tab = NavTab::Overview;
        self.status_toast = None;

        let prefer_mft = self.settings.scan_engine == ScanEnginePref::AutoMft;
        let req = ScanRequest {
            path: path.clone(),
            prefer_mft,
            volume_total_bytes,
            volume_used_bytes,
        };

        let scanned_path = path;
        let scanned_label = label;
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = scan_path(&req, &progress, &cancel);
            let _ = tx.send(result);
        });

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(60))
                    .await;
                let received = rx.try_recv();
                let should_stop = this
                    .update(cx, |app, cx| {
                        if app.scan_generation != generation {
                            return true;
                        }
                        match &received {
                            Ok(Ok(scanned_tree)) => {
                                app.is_scanning = false;
                                app.scanning_path = None;
                                let arc_tree = Arc::new(scanned_tree.clone());
                                app.cached_scans
                                    .insert(scanned_path.clone(), arc_tree.clone());

                                if app.active_target.as_ref() == Some(&scanned_path) {
                                    app.tree = Some(arc_tree);
                                    app.current_root = NodeId::ROOT;
                                    app.hovered_node = None;
                                    app.selected_node = None;
                                    app.staged_nodes.clear();
                                    app.dupe_groups.clear();
                                    app.search_query.clear();
                                    app.recompute_derived(cx);
                                } else {
                                    app.status_toast =
                                        Some(format!("Finished scanning {scanned_label}"));
                                }
                                cx.notify();
                                true
                            }
                            Ok(Err(err)) => {
                                app.is_scanning = false;
                                app.scanning_path = None;
                                app.status_toast = Some(format!("Scan stopped: {err}"));
                                cx.notify();
                                true
                            }
                            Err(mpsc::TryRecvError::Disconnected) => {
                                app.is_scanning = false;
                                app.scanning_path = None;
                                cx.notify();
                                true
                            }
                            Err(mpsc::TryRecvError::Empty) => {
                                cx.notify();
                                false
                            }
                        }
                    })
                    .unwrap_or(true);
                if should_stop {
                    break;
                }
            }
        })
        .detach();

        cx.notify();
    }

    pub fn cancel_scan(&mut self, cx: &mut Context<Self>) {
        self.scan_cancel.store(true, Ordering::Relaxed);
        self.is_scanning = false;
        let cancelled_path = self.scanning_path.take();
        if self.active_target == cancelled_path {
            if let Some(cached) = cancelled_path.and_then(|p| self.cached_scans.get(&p).cloned()) {
                self.tree = Some(cached);
                self.recompute_derived(cx);
            } else {
                self.active_target = None;
                self.tree = None;
            }
        }
        self.status_toast = Some("Scan cancelled".to_string());
        cx.notify();
    }

    pub fn recompute_derived(&mut self, cx: &mut Context<Self>) {
        let Some(tree) = &self.tree else {
            self.filtered_nodes.clear();
            self.insights.clear();
            self.sunburst_arcs.clear();
            self.treemap_rects.clear();
            return;
        };

        let now = unix_now_secs();
        let metric = self.settings.size_metric;
        self.insights = analyze_insights(tree, NodeId::ROOT, metric, now);
        self.recompute_filtered(cx);
        self.recompute_layouts();
    }

    pub fn recompute_filtered(&mut self, cx: &mut Context<Self>) {
        self.search_cancel.store(true, Ordering::Relaxed);
        self.search_generation = self.search_generation.wrapping_add(1);
        let search_gen = self.search_generation;

        let Some(tree) = self.tree.clone() else {
            self.filtered_nodes.clear();
            self.is_searching_tree = false;
            return;
        };

        let trimmed = self.search_query.trim();
        if trimmed.is_empty() {
            self.filtered_nodes = tree.children(self.current_root);
            self.is_searching_tree = false;
            return;
        }

        let now = unix_now_secs();
        let metric = self.settings.size_metric;
        let filter = QueryFilter::parse(trimmed);
        if filter.is_empty() {
            self.filtered_nodes = tree.children(self.current_root);
            self.is_searching_tree = false;
            return;
        }

        // Optimistic instant pass over currently visible items (or direct children) so typing feels 0ms.
        let mut seen: HashSet<NodeId> = HashSet::with_capacity(64);
        let seed: Vec<NodeId> = if self.filtered_nodes.is_empty() {
            tree.children(self.current_root)
        } else {
            std::mem::take(&mut self.filtered_nodes)
        };
        let mut instant = Vec::new();
        for id in seed {
            if id != self.current_root
                && filter.matches(&tree, id, metric, now)
                && seen.insert(id)
            {
                instant.push(id);
            }
        }
        instant.sort_by_key(|&a| std::cmp::Reverse(tree.size_of(a, metric)));
        instant.truncate(500);
        self.filtered_nodes = instant;
        self.is_searching_tree = true;

        let cancel = Arc::new(AtomicBool::new(false));
        self.search_cancel = cancel.clone();
        let root = self.current_root;

        let (tx, rx) = mpsc::channel::<Vec<NodeId>>();
        std::thread::spawn(move || {
            search_tree_streaming(
                &tree,
                &filter,
                SearchParams {
                    root,
                    metric,
                    now_secs: now,
                    limit: 500,
                },
                &cancel,
                |batch| {
                    let _ = tx.send(batch);
                },
            );
        });

        cx.spawn(async move |this, cx| {
            let mut seen = seen;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(20))
                    .await;
                let mut batches = Vec::new();
                let mut disconnected = false;
                loop {
                    match rx.try_recv() {
                        Ok(batch) => batches.push(batch),
                        Err(mpsc::TryRecvError::Empty) => break,
                        Err(mpsc::TryRecvError::Disconnected) => {
                            disconnected = true;
                            break;
                        }
                    }
                }

                let should_stop = this
                    .update(cx, |app, cx| {
                        if app.search_generation != search_gen {
                            return true;
                        }
                        let mut changed = false;
                        if let Some(tree) = &app.tree {
                            let metric = app.settings.size_metric;
                            for batch in batches {
                                for id in batch {
                                    if seen.insert(id) {
                                        app.filtered_nodes.push(id);
                                        changed = true;
                                    }
                                }
                            }
                            if changed {
                                app.filtered_nodes
                                    .sort_by_key(|&a| std::cmp::Reverse(tree.size_of(a, metric)));
                                app.filtered_nodes.truncate(500);
                            }
                        }
                        if disconnected {
                            app.is_searching_tree = false;
                            cx.notify();
                            return true;
                        }
                        if changed {
                            cx.notify();
                        }
                        false
                    })
                    .unwrap_or(true);
                if should_stop {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn recompute_layouts(&mut self) {
        let Some(tree) = &self.tree else {
            self.sunburst_arcs.clear();
            self.treemap_rects.clear();
            return;
        };
        let metric = self.settings.size_metric;
        self.sunburst_arcs = compute_sunburst(tree, self.current_root, metric, 3, 0.02);

        let tb = self.treemap_bounds.get();
        let w = f32::from(tb.size.width).max(320.0);
        let h = f32::from(tb.size.height).max(200.0);
        self.treemap_rects = compute_treemap(tree, self.current_root, metric, w, h);
    }

    pub fn drill_into(&mut self, id: NodeId, cx: &mut Context<Self>) {
        let Some(tree) = &self.tree else {
            return;
        };
        if !tree.node(id).is_dir() {
            self.selected_node = Some(id);
            cx.notify();
            return;
        }
        self.current_root = id;
        self.hovered_node = None;
        self.selected_node = Some(id);
        self.search_query.clear();
        self.reset_table_scroll();
        self.recompute_filtered(cx);
        self.recompute_layouts();
        cx.notify();
    }

    pub fn drill_up(&mut self, cx: &mut Context<Self>) {
        let Some(tree) = &self.tree else {
            return;
        };
        if self.current_root == NodeId::ROOT {
            return;
        }
        let parent = tree.node(self.current_root).parent;
        if !parent.is_none() {
            self.current_root = parent;
            self.hovered_node = None;
            self.selected_node = Some(parent);
            self.reset_table_scroll();
            self.recompute_filtered(cx);
            self.recompute_layouts();
            cx.notify();
        }
    }

    pub fn toggle_stage(&mut self, id: NodeId, cx: &mut Context<Self>) {
        if id == NodeId::ROOT {
            return;
        }
        if !self.staged_nodes.remove(&id) {
            self.staged_nodes.insert(id);
        }
        cx.notify();
    }

    pub fn stage_many(&mut self, ids: &[NodeId], cx: &mut Context<Self>) {
        for &id in ids {
            if id != NodeId::ROOT {
                self.staged_nodes.insert(id);
            }
        }
        cx.notify();
    }

    pub fn clear_staged(&mut self, cx: &mut Context<Self>) {
        self.staged_nodes.clear();
        self.confirm_trash_open = false;
        cx.notify();
    }

    pub fn staged_summary(&self) -> (usize, u64) {
        let Some(tree) = &self.tree else {
            return (0, 0);
        };
        let mut count = 0usize;
        let mut bytes = 0u64;
        for &id in &self.staged_nodes {
            if id.index() < tree.node_count() && !tree.node(id).is_removed() {
                count += 1;
                bytes = bytes.saturating_add(tree.size_of(id, self.settings.size_metric));
            }
        }
        (count, bytes)
    }

    pub fn request_trash_staged(&mut self, cx: &mut Context<Self>) {
        let (count, _) = self.staged_summary();
        if count == 0 {
            return;
        }
        if self.settings.confirm_before_trash {
            self.confirm_trash_open = true;
            cx.notify();
        } else {
            self.commit_trash_staged(cx);
        }
    }

    pub fn commit_trash_staged(&mut self, cx: &mut Context<Self>) {
        let Some(tree_arc) = self.tree.take() else {
            return;
        };
        let mut tree = (*tree_arc).clone();
        let mut pairs: Vec<(NodeId, PathBuf)> = self
            .staged_nodes
            .iter()
            .copied()
            .filter(|&id| id.index() < tree.node_count() && !tree.node(id).is_removed())
            .map(|id| (id, tree.full_path(id)))
            .collect();

        if pairs.is_empty() {
            self.tree = Some(Arc::new(tree));
            self.confirm_trash_open = false;
            cx.notify();
            return;
        }

        // Trash deeper paths first in case both parent and child were staged.
        pairs.sort_by_key(|a| std::cmp::Reverse(a.1.components().count()));
        let paths: Vec<PathBuf> = pairs.iter().map(|p| p.1.clone()).collect();
        let results = move_to_trash(&paths);

        let mut trashed_count = 0usize;
        let mut freed_bytes = 0u64;
        let mut failures = 0usize;

        for ((id, _), (_, res)) in pairs.into_iter().zip(results) {
            match res {
                Ok(()) => {
                    freed_bytes =
                        freed_bytes.saturating_add(tree.size_of(id, self.settings.size_metric));
                    tree.mark_removed(id);
                    self.staged_nodes.remove(&id);
                    trashed_count += 1;
                }
                Err(_) => {
                    failures += 1;
                }
            }
        }

        let updated_arc = Arc::new(tree);
        self.cached_scans
            .insert(updated_arc.root_path.clone(), updated_arc.clone());
        self.tree = Some(updated_arc);
        self.confirm_trash_open = false;
        self.recompute_derived(cx);

        self.status_toast = Some(if failures == 0 {
            format!(
                "Moved {trashed_count} item(s) ({}) to Recycle Bin",
                format_bytes(freed_bytes)
            )
        } else {
            format!(
                "Moved {trashed_count} item(s) to Recycle Bin; {failures} failed (check permissions)"
            )
        });
        cx.notify();
    }

    pub fn start_dupe_scan(&mut self, cx: &mut Context<Self>) {
        let Some(tree) = self.tree.clone() else {
            return;
        };
        self.dupe_cancel.store(true, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(DuplicateProgress::default());
        self.dupe_cancel = cancel.clone();
        self.dupe_progress = progress.clone();
        self.is_finding_dupes = true;
        self.dupe_groups.clear();

        let min_bytes = self.settings.min_dupe_size_mb.max(1) * 1024 * 1024;
        let root = self.current_root;

        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let groups = find_duplicates(&tree, root, min_bytes, &cancel, &progress);
            let _ = tx.send(groups);
        });

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(80))
                    .await;
                let received = rx.try_recv();
                let done = this
                    .update(cx, |app, cx| match received {
                        Ok(groups) => {
                            app.dupe_groups = groups;
                            app.is_finding_dupes = false;
                            cx.notify();
                            true
                        }
                        Err(mpsc::TryRecvError::Disconnected) => {
                            app.is_finding_dupes = false;
                            cx.notify();
                            true
                        }
                        Err(mpsc::TryRecvError::Empty) => {
                            cx.notify();
                            false
                        }
                    })
                    .unwrap_or(true);
                if done {
                    break;
                }
            }
        })
        .detach();

        cx.notify();
    }

    pub fn save_current_snapshot(&mut self, cx: &mut Context<Self>) {
        let Some(tree) = &self.tree else {
            return;
        };
        let snap = create_snapshot(tree);
        match save_snapshot(&snap) {
            Ok(_) => {
                self.snapshots = list_snapshots();
                if self.snapshots.len() >= 2 {
                    let diff = diff_snapshots(&self.snapshots[1], &self.snapshots[0]);
                    self.selected_diff = Some((1, 0, diff));
                }
                self.status_toast = Some(format!("Saved snapshot {}", snap.id));
            }
            Err(e) => {
                self.status_toast = Some(format!("Failed to save snapshot: {e}"));
            }
        }
        cx.notify();
    }

    pub fn compare_snapshots(&mut self, old_idx: usize, new_idx: usize, cx: &mut Context<Self>) {
        if let (Some(old), Some(new)) = (self.snapshots.get(old_idx), self.snapshots.get(new_idx)) {
            let diff = diff_snapshots(old, new);
            self.selected_diff = Some((old_idx, new_idx, diff));
            cx.notify();
        }
    }

    pub fn reveal_node(&mut self, id: NodeId, cx: &mut Context<Self>) {
        let Some(tree) = &self.tree else {
            return;
        };
        let path = tree.full_path(id);
        if let Err(e) = reveal_in_file_manager(&path) {
            self.status_toast = Some(format!("Could not open folder: {e}"));
            cx.notify();
        }
    }

    pub fn trigger_elevated_relaunch(&mut self, cx: &mut Context<Self>) {
        if self.is_elevated || self.is_elevating {
            return;
        }
        self.is_elevating = true;
        cx.notify();

        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(relaunch_elevated());
        });

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(80))
                    .await;
                match rx.try_recv() {
                    Ok(Ok(())) => {
                        let _ = this.update(cx, |app, cx| {
                            app.is_elevating = false;
                            app.scan_cancel.store(true, Ordering::Relaxed);
                            app.search_cancel.store(true, Ordering::Relaxed);
                            app.dupe_cancel.store(true, Ordering::Relaxed);
                            cx.quit();
                        });
                        break;
                    }
                    Ok(Err(e)) => {
                        let _ = this.update(cx, |app, cx| {
                            app.is_elevating = false;
                            app.status_toast = Some(format!("{e}"));
                            cx.notify();
                        });
                        break;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        let _ = this.update(cx, |app, cx| {
                            app.is_elevating = false;
                            cx.notify();
                        });
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => {}
                }
            }
        })
        .detach();
    }

    pub fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        let next = self.settings.theme.toggled();
        self.set_theme(next, cx);
    }

    pub fn set_theme(&mut self, target: ThemeMode, cx: &mut Context<Self>) {
        self.settings.theme = target;
        let _ = save_settings(&self.settings);

        self.theme_anim_gen = self.theme_anim_gen.wrapping_add(1);
        let anim_gen = self.theme_anim_gen;
        let start_blend = self.theme_blend;
        let target_blend = match target {
            ThemeMode::Dark => 0.0_f32,
            ThemeMode::Light => 1.0_f32,
        };

        if (start_blend - target_blend).abs() < 0.005 {
            self.theme_blend = target_blend;
            cx.notify();
            return;
        }

        let started_at = Instant::now();
        let total_dur = Duration::from_millis(280);

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(12))
                    .await;
                let elapsed = started_at.elapsed();
                let raw_t = (elapsed.as_secs_f32() / total_dur.as_secs_f32()).clamp(0.0, 1.0);
                // Cubic ease-in-out
                let eased = if raw_t < 0.5 {
                    4.0 * raw_t * raw_t * raw_t
                } else {
                    1.0 - (-2.0 * raw_t + 2.0).powi(3) / 2.0
                };
                let finished = raw_t >= 1.0;

                let stop = this
                    .update(cx, |app, cx| {
                        if app.theme_anim_gen != anim_gen {
                            return true;
                        }
                        app.theme_blend = if finished {
                            target_blend
                        } else {
                            start_blend + (target_blend - start_blend) * eased
                        };
                        cx.notify();
                        finished
                    })
                    .unwrap_or(true);
                if stop {
                    break;
                }
            }
        })
        .detach();

        cx.notify();
    }

    pub fn begin_resize(
        &mut self,
        target: ResizeTarget,
        start_pos: Point<Pixels>,
        _cx: &mut Context<Self>,
    ) {
        let start_value = match target {
            ResizeTarget::Sidebar => self.settings.sidebar_width,
            ResizeTarget::OverviewTopHeight => self.settings.overview_top_height,
            ResizeTarget::SuggestionsWidth => self.settings.suggestions_width,
        };
        self.active_resize = Some(ActiveResize {
            target,
            start_pos,
            start_value,
        });
    }

    pub fn reset_single_split(&mut self, target: ResizeTarget, cx: &mut Context<Self>) {
        match target {
            ResizeTarget::Sidebar => self.settings.sidebar_width = DEFAULT_SIDEBAR_WIDTH,
            ResizeTarget::OverviewTopHeight => {
                self.settings.overview_top_height = DEFAULT_OVERVIEW_TOP_HEIGHT;
            }
            ResizeTarget::SuggestionsWidth => {
                self.settings.suggestions_width = DEFAULT_SUGGESTIONS_WIDTH;
            }
        }
        self.active_resize = None;
        let _ = save_settings(&self.settings);
        self.recompute_layouts();
        cx.notify();
    }

    pub fn reset_layout(&mut self, cx: &mut Context<Self>) {
        self.settings.reset_layout();
        self.active_resize = None;
        let _ = save_settings(&self.settings);
        self.recompute_layouts();
        cx.notify();
    }

    pub fn update_settings(&mut self, f: impl FnOnce(&mut AppSettings), cx: &mut Context<Self>) {
        let prev_metric = self.settings.size_metric;
        f(&mut self.settings);
        let _ = save_settings(&self.settings);
        if self.settings.size_metric != prev_metric {
            self.recompute_derived(cx);
        }
        cx.notify();
    }

    pub fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &ev.keystroke;
        if ks.modifiers.control && ks.key.eq_ignore_ascii_case("k") {
            self.search_focused = true;
            self.active_tab = NavTab::Overview;
            window.focus(&self.root_focus_handle, cx);
            cx.notify();
            return;
        }
        if ks.modifiers.control && ks.key == "," {
            self.active_tab = NavTab::Settings;
            self.search_focused = false;
            cx.notify();
            return;
        }

        if ks.key == "escape" {
            if self.confirm_trash_open {
                self.confirm_trash_open = false;
            } else if !self.search_query.is_empty() {
                self.search_query.clear();
                self.search_focused = false;
                self.recompute_filtered(cx);
            } else {
                self.search_focused = false;
            }
            cx.notify();
            return;
        }

        if self.search_focused {
            if ks.key == "backspace" {
                self.search_query.pop();
                self.recompute_filtered(cx);
                cx.notify();
                return;
            }
            if ks.key == "enter" {
                self.search_focused = false;
                cx.notify();
                return;
            }
            if !ks.modifiers.control
                && !ks.modifiers.alt
                && let Some(ch) = &ks.key_char
                && !ch.chars().any(|c| c.is_control())
            {
                self.search_query.push_str(ch);
                self.recompute_filtered(cx);
                cx.notify();
            }
            return;
        }

        if ks.key == "backspace" {
            self.drill_up(cx);
        } else if ks.key == "1" {
            self.viz_mode = VizMode::Sunburst;
            cx.notify();
        } else if ks.key == "2" {
            self.viz_mode = VizMode::Treemap;
            self.recompute_layouts();
            cx.notify();
        }
    }
}

impl Render for AvailabyteApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let show_staging = self.staged_summary().0 > 0;
        let dragging_sidebar = matches!(
            self.active_resize.map(|r| r.target),
            Some(ResizeTarget::Sidebar)
        );

        div()
            .id("availabyte-root")
            .track_focus(&self.root_focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                if let Some(sb) = this.active_scrollbar.clone() {
                    if ev.pressed_button != Some(MouseButton::Left) {
                        this.active_scrollbar = None;
                    } else {
                        apply_scrollbar_pointer(
                            &sb.handle,
                            sb.track_top,
                            sb.track_height,
                            f32::from(ev.position.y),
                        );
                    }
                    cx.notify();
                    return;
                }

                let Some(drag) = this.active_resize else {
                    return;
                };
                if ev.pressed_button != Some(MouseButton::Left) {
                    this.active_resize = None;
                    let _ = save_settings(&this.settings);
                    this.recompute_layouts();
                    cx.notify();
                    return;
                }
                let dx = f32::from(ev.position.x - drag.start_pos.x);
                let dy = f32::from(ev.position.y - drag.start_pos.y);
                match drag.target {
                    ResizeTarget::Sidebar => {
                        this.settings.sidebar_width = (drag.start_value + dx).clamp(190.0, 420.0);
                    }
                    ResizeTarget::OverviewTopHeight => {
                        this.settings.overview_top_height =
                            (drag.start_value + dy).clamp(200.0, 640.0);
                    }
                    ResizeTarget::SuggestionsWidth => {
                        this.settings.suggestions_width =
                            (drag.start_value - dx).clamp(240.0, 640.0);
                    }
                }
                cx.notify();
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    let mut changed = false;
                    if this.active_scrollbar.take().is_some() {
                        changed = true;
                    }
                    if this.active_resize.take().is_some() {
                        let _ = save_settings(&this.settings);
                        this.recompute_layouts();
                        changed = true;
                    }
                    if changed {
                        cx.notify();
                    }
                }),
            )
            .size_full()
            .flex()
            .flex_row()
            .bg(p.canvas)
            .text_color(p.text_primary)
            .relative()
            .child(ui::sidebar::render_sidebar(self, cx))
            // Sidebar vertical resize splitter
            .child(
                div()
                    .id("resize-sidebar")
                    .w(px(6.0))
                    .h_full()
                    .flex_none()
                    .bg(p.sidebar)
                    .cursor_col_resize()
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(|s| s.bg(p.hover))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                            if ev.click_count >= 2 {
                                this.reset_single_split(ResizeTarget::Sidebar, cx);
                            } else {
                                this.begin_resize(ResizeTarget::Sidebar, ev.position, cx);
                            }
                        }),
                    )
                    .child(
                        div()
                            .w(px(1.0))
                            .h_full()
                            .bg(if dragging_sidebar { p.accent } else { p.border }),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(ui::header::render_header(self, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .flex()
                            .flex_col()
                            .overflow_hidden()
                            .p_5()
                            .child(match self.active_tab {
                                NavTab::Overview => {
                                    ui::overview::render_overview(self, cx).into_any_element()
                                }
                                NavTab::Insights => {
                                    ui::insights::render_insights(self, cx).into_any_element()
                                }
                                NavTab::Duplicates => {
                                    ui::duplicates::render_duplicates(self, cx).into_any_element()
                                }
                                NavTab::History => {
                                    ui::history::render_history(self, cx).into_any_element()
                                }
                                NavTab::Settings => {
                                    ui::settings::render_settings(self, cx).into_any_element()
                                }
                            }),
                    )
                    .when(show_staging, |this| {
                        this.child(ui::staging_bar::render_staging_bar(self, cx))
                    }),
            )
            .when(self.confirm_trash_open, |this| {
                this.child(ui::staging_bar::render_confirm_modal(self, cx))
            })
    }
}

pub fn unix_now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
