use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use availabyte_core::{
    AppSettings, CacheType, DEFAULT_OVERVIEW_TOP_HEIGHT, DEFAULT_SIDEBAR_WIDTH,
    DEFAULT_SUGGESTIONS_WIDTH, DiskTree, DuplicateGroup, DuplicateProgress, FIRST_SEARCH_LIMIT,
    InsightGroup, InsightKind, NodeId, QueryFilter, ScanEnginePref, SearchParams, SearchResults,
    SizeMetric, Snapshot, SnapshotDiff, SunburstArc, ThemeMode, TreemapRect, VizMode,
    analyze_insights, compute_sunburst, create_snapshot, diff_snapshots, find_duplicates,
    format_bytes, list_snapshots, load_settings, save_settings, save_snapshot,
    search_tree_streaming_with_count,
};
use availabyte_platform::{
    ScanProgress, ScanRequest, VolumeInfo, is_elevated, list_volumes, move_to_trash,
    normalize_scan_path, relaunch_elevated, scan_path,
};
use gpui::{
    Bounds, Context, FocusHandle, KeyDownEvent, MouseButton, MouseMoveEvent, PathPromptOptions,
    Pixels, Point, Render, ScrollHandle, UniformListScrollHandle, Window, div, point, prelude::*,
    px,
};

use crate::theme::ThemePalette;
use crate::ui;
use crate::ui::scrollbar::{ActiveScrollbarDrag, apply_scrollbar_pointer};

const MAX_CACHED_SCANS: usize = 4;
pub const INSIGHT_PAGE_SIZE: usize = 40;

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

#[derive(Clone)]
pub struct CachedScan {
    pub tree: Arc<DiskTree>,
    pub insights: Vec<InsightGroup>,
    pub insights_metric: SizeMetric,
    pub last_used: u64,
}

pub struct TreemapCache {
    pub tree_gen: u64,
    pub root: NodeId,
    pub metric: SizeMetric,
    pub width: u32,
    pub height: u32,
    pub rects: Vec<TreemapRect>,
}

impl Default for TreemapCache {
    fn default() -> Self {
        Self {
            tree_gen: 0,
            root: NodeId::NONE,
            metric: SizeMetric::Allocated,
            width: 0,
            height: 0,
            rects: Vec::new(),
        }
    }
}

pub struct AvailabyteApp {
    pub volumes: Vec<VolumeInfo>,
    pub is_loading_volumes: bool,
    pub is_elevated: bool,
    pub is_elevating: bool,
    pub active_tab: NavTab,
    pub viz_mode: VizMode,

    pub tree: Option<Arc<DiskTree>>,
    pub cached_scans: HashMap<PathBuf, CachedScan>,
    pub cache_clock: u64,
    pub tree_generation: u64,
    pub active_target: Option<PathBuf>,
    pub current_root: NodeId,
    pub hovered_node: Option<NodeId>,
    /// Parent folder, number of grouped entries and their total bytes.
    pub hovered_other: Option<(NodeId, usize, u64)>,
    pub selected_node: Option<NodeId>,

    pub search_query: String,
    pub search_focused: bool,
    pub root_focus_handle: FocusHandle,
    pub filtered_nodes: Arc<Vec<NodeId>>,
    pub search_matches: usize,
    pub search_cancel: Arc<AtomicBool>,
    pub search_generation: u64,
    pub is_searching_tree: bool,

    pub staged_nodes: HashSet<NodeId>,
    pub confirm_trash_open: bool,
    pub is_trashing: bool,
    pub status_toast: Option<String>,

    pub insights: Vec<InsightGroup>,
    pub insights_generation: u64,
    pub expanded_insight: Option<InsightKind>,
    pub insight_limit: usize,

    pub dupe_groups: Vec<DuplicateGroup>,
    pub is_finding_dupes: bool,
    pub dupe_progress: Arc<DuplicateProgress>,
    pub dupe_cancel: Arc<AtomicBool>,
    pub dupe_generation: u64,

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
    pub sunburst_arcs: Arc<Vec<SunburstArc>>,
    pub treemap_bounds: Rc<Cell<Bounds<Pixels>>>,
    pub treemap_cache: Rc<RefCell<TreemapCache>>,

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

        let is_elevated = is_elevated();
        let default_viz = settings.default_viz;

        let (init_tx, init_rx) = mpsc::channel();
        std::thread::spawn(move || {
            let volumes = list_volumes();
            let snapshots = list_snapshots();
            let _ = init_tx.send((volumes, snapshots));
        });

        let (volumes, snapshots, is_loading_volumes) =
            match init_rx.recv_timeout(Duration::from_millis(150)) {
                Ok((volumes, snapshots)) => (volumes, snapshots, false),
                Err(mpsc::RecvTimeoutError::Disconnected) => (Vec::new(), Vec::new(), false),
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    cx.spawn(async move |this, cx| {
                        loop {
                            cx.background_executor()
                                .timer(Duration::from_millis(40))
                                .await;
                            match init_rx.try_recv() {
                                Ok((volumes, snapshots)) => {
                                    let _ = this.update(cx, |app, cx| {
                                        app.volumes = volumes;
                                        app.snapshots = snapshots;
                                        app.is_loading_volumes = false;
                                        cx.notify();
                                    });
                                    break;
                                }
                                Err(mpsc::TryRecvError::Disconnected) => {
                                    let _ = this.update(cx, |app, cx| {
                                        app.is_loading_volumes = false;
                                        cx.notify();
                                    });
                                    break;
                                }
                                Err(mpsc::TryRecvError::Empty) => {}
                            }
                        }
                    })
                    .detach();
                    (Vec::new(), Vec::new(), true)
                }
            };

        Self {
            volumes,
            is_loading_volumes,
            is_elevated,
            is_elevating: false,
            active_tab: NavTab::Overview,
            viz_mode: default_viz,
            tree: None,
            cached_scans: HashMap::new(),
            cache_clock: 0,
            tree_generation: 0,
            active_target: None,
            current_root: NodeId::ROOT,
            hovered_node: None,
            hovered_other: None,
            selected_node: None,
            search_query: String::new(),
            search_focused: false,
            root_focus_handle,
            filtered_nodes: Arc::new(Vec::new()),
            search_matches: 0,
            search_cancel: Arc::new(AtomicBool::new(false)),
            search_generation: 0,
            is_searching_tree: false,
            staged_nodes: HashSet::new(),
            confirm_trash_open: false,
            is_trashing: false,
            status_toast: None,
            insights: Vec::new(),
            insights_generation: 0,
            expanded_insight: None,
            insight_limit: INSIGHT_PAGE_SIZE,
            dupe_groups: Vec::new(),
            is_finding_dupes: false,
            dupe_progress: Arc::new(DuplicateProgress::default()),
            dupe_cancel: Arc::new(AtomicBool::new(false)),
            dupe_generation: 0,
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
            sunburst_arcs: Arc::new(Vec::new()),
            treemap_bounds: Rc::new(Cell::new(Bounds::default())),
            treemap_cache: Rc::new(RefCell::new(TreemapCache::default())),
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

    pub fn reset_view_state(&mut self) {
        self.search_cancel.store(true, Ordering::Relaxed);
        self.dupe_cancel.store(true, Ordering::Relaxed);
        self.tree_generation = self.tree_generation.wrapping_add(1);
        self.search_generation = self.search_generation.wrapping_add(1);
        self.dupe_generation = self.dupe_generation.wrapping_add(1);
        self.insights_generation = self.insights_generation.wrapping_add(1);

        self.current_root = NodeId::ROOT;
        self.hovered_node = None;
        self.hovered_other = None;
        self.selected_node = None;
        self.staged_nodes.clear();
        self.confirm_trash_open = false;
        self.expanded_insight = None;
        self.insight_limit = INSIGHT_PAGE_SIZE;
        self.insights_scroll.set_offset(point(px(0.0), px(0.0)));
        self.suggestions_scroll.set_offset(point(px(0.0), px(0.0)));
        self.search_query.clear();
        self.filtered_nodes = Arc::new(Vec::new());
        self.search_matches = 0;
        self.is_searching_tree = false;
        self.dupe_groups.clear();
        self.is_finding_dupes = false;
        self.sunburst_arcs = Arc::new(Vec::new());
        let mut tcache = self.treemap_cache.borrow_mut();
        tcache.rects.clear();
        tcache.root = NodeId::NONE;
        drop(tcache);
        self.reset_table_scroll();
    }

    fn store_cached_scan(
        &mut self,
        path: PathBuf,
        tree: Arc<DiskTree>,
        insights: Vec<InsightGroup>,
        metric: SizeMetric,
    ) {
        self.cache_clock = self.cache_clock.wrapping_add(1);
        self.cached_scans.insert(
            path,
            CachedScan {
                tree,
                insights,
                insights_metric: metric,
                last_used: self.cache_clock,
            },
        );
        while self.cached_scans.len() > MAX_CACHED_SCANS {
            let victim = self
                .cached_scans
                .iter()
                .filter(|(k, _)| self.active_target.as_ref() != Some(*k))
                .min_by_key(|(_, v)| v.last_used)
                .map(|(k, _)| k.clone());
            if let Some(k) = victim {
                self.cached_scans.remove(&k);
            } else {
                break;
            }
        }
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

    pub fn refresh_volumes(&mut self, cx: &mut Context<Self>) {
        if self.is_loading_volumes {
            return;
        }
        self.is_loading_volumes = true;
        cx.notify();

        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(list_volumes());
        });

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(60))
                    .await;
                match rx.try_recv() {
                    Ok(volumes) => {
                        let _ = this.update(cx, |app, cx| {
                            app.volumes = volumes;
                            app.is_loading_volumes = false;
                            cx.notify();
                        });
                        break;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        let _ = this.update(cx, |app, cx| {
                            app.is_loading_volumes = false;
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

    pub fn jump_to_active_scan(&mut self, cx: &mut Context<Self>) {
        self.reset_view_state();
        self.active_target = self.scanning_path.clone();
        self.tree = None;
        self.insights.clear();
        self.active_tab = NavTab::Overview;
        cx.notify();
    }

    pub fn select_or_scan_volume(&mut self, vol: &VolumeInfo, cx: &mut Context<Self>) {
        if self.is_scanning && self.scanning_path.as_ref() == Some(&vol.mount_point) {
            self.jump_to_active_scan(cx);
            return;
        }

        if let Some(entry) = self.cached_scans.get_mut(&vol.mount_point) {
            self.cache_clock = self.cache_clock.wrapping_add(1);
            entry.last_used = self.cache_clock;
            let cached_tree = entry.tree.clone();
            let cached_insights = entry.insights.clone();
            let cached_metric = entry.insights_metric;

            self.reset_view_state();
            self.active_target = Some(vol.mount_point.clone());
            self.tree = Some(cached_tree);
            self.active_tab = NavTab::Overview;
            if cached_metric == self.settings.size_metric {
                self.insights = cached_insights;
            } else {
                self.insights.clear();
                self.recompute_insights_async(cx);
            }
            self.recompute_filtered(cx);
            self.recompute_layouts();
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
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Scan Folder".into()),
        });

        cx.spawn(async move |this, cx| {
            let selected = match rx.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                _ => None,
            };
            let _ = this.update(cx, |app, cx| {
                app.is_picking_folder = false;
                if let Some(path) = selected {
                    let label = path.to_string_lossy().into_owned();
                    app.start_scan(path, 0, 0, label, cx);
                } else {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn rescan_current(&mut self, cx: &mut Context<Self>) {
        let Some(tree) = &self.tree else {
            return;
        };
        let path = tree.root_path.clone();
        let matched_vol = self.volumes.iter().find(|v| v.mount_point == path);
        let total = matched_vol
            .map(|v| v.total_bytes)
            .unwrap_or(tree.volume_total_bytes);
        let used = matched_vol
            .map(|v| v.used_bytes)
            .unwrap_or(tree.volume_used_bytes);
        let label = path.to_string_lossy().into_owned();
        self.refresh_volumes(cx);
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
        let path = normalize_scan_path(&path);
        self.scan_cancel.store(true, Ordering::Relaxed);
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
        self.reset_view_state();
        self.tree = None;
        self.insights.clear();

        self.active_tab = NavTab::Overview;
        self.status_toast = None;

        let prefer_mft = self.settings.scan_engine == ScanEnginePref::AutoMft;
        let metric = self.settings.size_metric;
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
            let result = scan_path(&req, &progress, &cancel).map(|scanned_tree| {
                let insights = analyze_insights(&scanned_tree, NodeId::ROOT, metric, unix_now_secs());
                (scanned_tree, insights, metric)
            });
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
                        match received {
                            Ok(Ok((scanned_tree, insights, insights_metric))) => {
                                app.is_scanning = false;
                                app.scanning_path = None;
                                let errors_count = scanned_tree.errors_count;
                                let arc_tree = Arc::new(scanned_tree);
                                app.store_cached_scan(
                                    scanned_path.clone(),
                                    arc_tree.clone(),
                                    insights.clone(),
                                    insights_metric,
                                );

                                if app.active_target.as_ref() == Some(&scanned_path) {
                                    app.reset_view_state();
                                    app.tree = Some(arc_tree);
                                    if insights_metric == app.settings.size_metric {
                                        app.insights = insights;
                                    } else {
                                        app.insights.clear();
                                        app.recompute_insights_async(cx);
                                    }
                                    app.recompute_filtered(cx);
                                    app.recompute_layouts();
                                    if errors_count > 0 {
                                        app.status_toast = Some(format!(
                                            "Scan completed ({errors_count} unreadable entries skipped)"
                                        ));
                                    }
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
        self.scan_generation = self.scan_generation.wrapping_add(1);
        self.scan_cancel.store(true, Ordering::Relaxed);
        self.is_scanning = false;
        let cancelled_path = self.scanning_path.take();
        if self.active_target == cancelled_path {
            self.reset_view_state();
            if let Some(p) = &cancelled_path
                && let Some(entry) = self.cached_scans.get_mut(p)
            {
                self.cache_clock = self.cache_clock.wrapping_add(1);
                entry.last_used = self.cache_clock;
                let cached_tree = entry.tree.clone();
                let cached_insights = entry.insights.clone();
                let cached_metric = entry.insights_metric;
                self.tree = Some(cached_tree);
                if cached_metric == self.settings.size_metric {
                    self.insights = cached_insights;
                } else {
                    self.insights.clear();
                    self.recompute_insights_async(cx);
                }
                self.recompute_filtered(cx);
                self.recompute_layouts();
            } else {
                self.active_target = None;
                self.tree = None;
                self.insights.clear();
            }
        }
        self.status_toast = Some("Scan cancelled".to_string());
        cx.notify();
    }

    pub fn recompute_insights_async(&mut self, cx: &mut Context<Self>) {
        self.insights_generation = self.insights_generation.wrapping_add(1);
        let insights_gen = self.insights_generation;
        let tree_gen = self.tree_generation;
        let Some(tree) = self.tree.clone() else {
            self.insights.clear();
            return;
        };
        let metric = self.settings.size_metric;
        let now = unix_now_secs();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let groups = analyze_insights(&tree, NodeId::ROOT, metric, now);
            let _ = tx.send((groups, tree.root_path.clone()));
        });

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(40))
                    .await;
                match rx.try_recv() {
                    Ok((groups, root_path)) => {
                        let _ = this.update(cx, |app, cx| {
                            if app.insights_generation == insights_gen
                                && app.tree_generation == tree_gen
                            {
                                app.insights = groups.clone();
                                if let Some(entry) = app.cached_scans.get_mut(&root_path) {
                                    entry.insights = groups;
                                    entry.insights_metric = metric;
                                }
                                cx.notify();
                            }
                        });
                        break;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => break,
                    Err(mpsc::TryRecvError::Empty) => {}
                }
            }
        })
        .detach();
    }

    pub fn recompute_filtered(&mut self, cx: &mut Context<Self>) {
        self.reset_table_scroll();
        self.run_search(FIRST_SEARCH_LIMIT, cx);
    }

    pub fn show_more_matches(&mut self, cx: &mut Context<Self>) {
        let shown = self.filtered_nodes.len();
        if !self.is_searching_tree && shown < self.search_matches {
            self.run_search(shown.saturating_mul(2).min(self.search_matches), cx);
            cx.notify();
        }
    }

    fn run_search(&mut self, limit: usize, cx: &mut Context<Self>) {
        self.search_cancel.store(true, Ordering::Relaxed);
        self.search_generation = self.search_generation.wrapping_add(1);
        self.search_matches = 0;
        let search_gen = self.search_generation;
        let tree_gen = self.tree_generation;

        let Some(tree) = self.tree.clone() else {
            self.filtered_nodes = Arc::new(Vec::new());
            self.is_searching_tree = false;
            return;
        };

        let metric = self.settings.size_metric;
        let filter = QueryFilter::parse(&self.search_query);
        if filter.is_empty() {
            let mut children = tree.children(self.current_root);
            if metric == SizeMetric::Logical {
                children
                    .sort_by_key(|&id| std::cmp::Reverse(tree.size_of(id, SizeMetric::Logical)));
            }
            self.filtered_nodes = Arc::new(children);
            self.is_searching_tree = false;
            return;
        }

        let now = unix_now_secs();
        // Bound work on the UI thread even when the open folder contains
        // millions of files. Keep the current page in place during expansion.
        if limit == FIRST_SEARCH_LIMIT {
            let preview = self
                .filtered_nodes
                .iter()
                .copied()
                .take(limit)
                .filter(|&id| tree.is_live(id) && filter.matches(&tree, id, metric, now))
                .collect();
            self.filtered_nodes = Arc::new(preview);
        }
        self.is_searching_tree = true;

        let cancel = Arc::new(AtomicBool::new(false));
        self.search_cancel = cancel.clone();
        let root = self.current_root;

        let (tx, rx) = mpsc::channel::<SearchResults>();
        std::thread::spawn(move || {
            search_tree_streaming_with_count(
                &tree,
                &filter,
                SearchParams {
                    root,
                    metric,
                    now_secs: now,
                    limit,
                },
                &cancel,
                |snapshot| {
                    let _ = tx.send(snapshot);
                },
            );
        });

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(20))
                    .await;
                let mut latest_snapshot = None;
                let mut disconnected = false;
                loop {
                    match rx.try_recv() {
                        Ok(snap) => latest_snapshot = Some(snap),
                        Err(mpsc::TryRecvError::Empty) => break,
                        Err(mpsc::TryRecvError::Disconnected) => {
                            disconnected = true;
                            break;
                        }
                    }
                }

                let should_stop = this
                    .update(cx, |app, cx| {
                        if app.search_generation != search_gen || app.tree_generation != tree_gen {
                            return true;
                        }
                        let mut changed = false;
                        if let Some(snap) = latest_snapshot {
                            app.search_matches = snap.total_matches;
                            app.filtered_nodes = Arc::new(snap.nodes);
                            changed = true;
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
        self.hovered_other = None;
        self.hovered_node = None;
        let Some(tree) = &self.tree else {
            self.sunburst_arcs = Arc::new(Vec::new());
            let mut tcache = self.treemap_cache.borrow_mut();
            tcache.rects.clear();
            tcache.root = NodeId::NONE;
            return;
        };
        let metric = self.settings.size_metric;
        self.sunburst_arcs = Arc::new(compute_sunburst(tree, self.current_root, metric, 3, 0.02));
        let mut tcache = self.treemap_cache.borrow_mut();
        tcache.rects.clear();
        tcache.root = NodeId::NONE;
    }

    pub fn drill_into(&mut self, id: NodeId, cx: &mut Context<Self>) {
        let Some(tree) = &self.tree else {
            return;
        };
        if !tree.is_live(id) {
            return;
        }
        if !tree.node(id).is_dir() {
            self.selected_node = Some(id);
            cx.notify();
            return;
        }
        self.current_root = id;
        self.selected_node = Some(id);
        self.search_focused = false;
        self.search_query.clear();
        self.recompute_filtered(cx);
        self.recompute_layouts();
        cx.notify();
    }

    pub fn parent_folder(&self) -> Option<NodeId> {
        parent_folder(self.tree.as_deref()?, self.current_root)
    }

    pub fn drill_up(&mut self, cx: &mut Context<Self>) {
        let Some(parent) = self.parent_folder() else {
            return;
        };
        self.current_root = parent;
        self.selected_node = Some(parent);
        self.search_focused = false;
        self.recompute_filtered(cx);
        self.recompute_layouts();
        cx.notify();
    }

    pub fn toggle_stage(&mut self, id: NodeId, cx: &mut Context<Self>) {
        if toggle_staged(
            self.tree.as_deref(),
            id,
            self.is_trashing,
            &mut self.staged_nodes,
        ) {
            cx.notify();
        }
    }

    pub fn included_insights(&self) -> impl Iterator<Item = (usize, &InsightGroup)> {
        self.insights
            .iter()
            .enumerate()
            .filter(|(_, group)| group.is_included(&self.settings))
    }

    pub fn review_insight(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(group) = self.insights.get(index) else {
            return;
        };
        self.active_tab = NavTab::Insights;
        self.search_focused = false;
        self.expanded_insight = (!group.items.is_empty()).then_some(group.kind);
        self.insight_limit = INSIGHT_PAGE_SIZE;
        self.insights_scroll.scroll_to_top_of_item(index);
        cx.notify();
    }

    pub fn toggle_cache_type(&mut self, kind: CacheType, cx: &mut Context<Self>) {
        if self.is_trashing {
            return;
        }
        if !self.settings.excluded_cache_types.remove(&kind) {
            self.settings.excluded_cache_types.insert(kind);
            if let Some(tree) = &self.tree {
                let before = self.staged_nodes.len();
                unstage_cache_type(tree, kind, &mut self.staged_nodes);
                if self.staged_nodes.len() < before {
                    self.confirm_trash_open = false;
                    self.status_toast = Some("Unstaged overlapping selections".into());
                }
            }
        }
        if save_settings(&self.settings).is_err() {
            self.status_toast = Some("Could not save cache preferences".into());
        }
        cx.notify();
    }

    pub fn stage_insight(&mut self, kind: InsightKind, cx: &mut Context<Self>) {
        if self.is_trashing || self.expanded_insight != Some(kind) {
            return;
        }
        if let Some(tree) = &self.tree
            && let Some(group) = self.insights.iter().find(|g| g.kind == kind)
        {
            stage_suggestions(
                tree,
                group,
                &self.settings,
                self.insight_limit,
                &mut self.staged_nodes,
            );
        }
        cx.notify();
    }

    pub fn clear_staged(&mut self, cx: &mut Context<Self>) {
        if clear_staged(self.is_trashing, &mut self.staged_nodes) {
            self.confirm_trash_open = false;
            cx.notify();
        }
    }

    pub fn coalesced_staged_nodes(&self) -> Vec<NodeId> {
        let Some(tree) = &self.tree else {
            return Vec::new();
        };
        let mut out: Vec<NodeId> = self
            .staged_nodes
            .iter()
            .copied()
            .filter(|&id| {
                if id == NodeId::ROOT || !tree.is_live(id) {
                    return false;
                }
                staged_ancestor(tree, id, &self.staged_nodes).is_none()
            })
            .collect();
        out.sort_by_key(|a| a.0);
        out
    }

    pub fn staged_summary(&self) -> (usize, u64) {
        let Some(tree) = &self.tree else {
            return (0, 0);
        };
        let staged = self.coalesced_staged_nodes();
        let bytes = staged
            .iter()
            .map(|&id| tree.size_of(id, self.settings.size_metric))
            .fold(0u64, u64::saturating_add);
        (staged.len(), bytes)
    }

    pub fn request_trash_staged(&mut self, cx: &mut Context<Self>) {
        if self.is_trashing {
            return;
        }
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
        if self.is_trashing {
            return;
        }
        let Some(tree_arc) = self.tree.clone() else {
            return;
        };
        let mut pairs: Vec<(NodeId, PathBuf)> = self
            .coalesced_staged_nodes()
            .into_iter()
            .map(|id| (id, tree_arc.full_path(id)))
            .collect();

        if pairs.is_empty() {
            self.confirm_trash_open = false;
            cx.notify();
            return;
        }

        // Trash deeper paths first if any unrelated siblings differ in depth.
        pairs.sort_by_key(|a| std::cmp::Reverse(a.1.components().count()));

        let tree_gen = self.tree_generation;
        let metric = self.settings.size_metric;
        self.is_trashing = true;
        self.confirm_trash_open = false;
        cx.notify();

        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(trash_batch(&tree_arc, pairs, metric, move_to_trash));
        });

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(60))
                    .await;
                match rx.try_recv() {
                    Ok(TrashOutcome {
                        updated_tree,
                        updated_insights,
                        trashed_count,
                        freed_bytes,
                        failures,
                    }) => {
                        let _ = this.update(cx, |app, cx| {
                            app.is_trashing = false;
                            if app.tree_generation != tree_gen {
                                cx.notify();
                                return;
                            }

                            let updated_arc = Arc::new(updated_tree);
                            if let Some(entry) = app.cached_scans.get_mut(&updated_arc.root_path) {
                                entry.tree = updated_arc.clone();
                                entry.insights = updated_insights.clone();
                                entry.insights_metric = metric;
                            }
                            app.tree = Some(updated_arc.clone());
                            app.insights = updated_insights;

                            app.staged_nodes.retain(|&id| updated_arc.is_live(id));
                            while app.current_root != NodeId::ROOT
                                && !updated_arc.is_live(app.current_root)
                            {
                                let p = updated_arc.node(app.current_root).parent;
                                app.current_root = if p.is_none() { NodeId::ROOT } else { p };
                            }
                            if let Some(h) = app.hovered_node
                                && !updated_arc.is_live(h)
                            {
                                app.hovered_node = None;
                            }
                            if let Some(s) = app.selected_node
                                && !updated_arc.is_live(s)
                            {
                                app.selected_node = None;
                            }
                            DuplicateGroup::refresh_after_removals(
                                &mut app.dupe_groups,
                                &updated_arc,
                            );

                            app.recompute_filtered(cx);
                            app.recompute_layouts();

                            let bin_name = if cfg!(windows) {
                                "Recycle Bin"
                            } else {
                                "Trash"
                            };
                            app.status_toast = Some(if failures == 0 {
                                format!(
                                    "Moved {trashed_count} item(s) ({}) to {bin_name}",
                                    format_bytes(freed_bytes)
                                )
                            } else {
                                format!(
                                    "Moved {trashed_count} item(s) to {bin_name}; {failures} failed (check permissions)"
                                )
                            });
                            cx.notify();
                        });
                        break;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        let _ = this.update(cx, |app, cx| {
                            app.is_trashing = false;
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

    pub fn stage_duplicate_extras(&mut self, index: usize, keeper: NodeId, cx: &mut Context<Self>) {
        let (Some(tree), Some(group)) = (&self.tree, self.dupe_groups.get(index)) else {
            return;
        };
        // Trash may already be in flight or the group order may have changed since render.
        if !self.is_trashing
            && group.nodes.first() == Some(&keeper)
            && stage_extras(tree, &group.nodes, &mut self.staged_nodes)
        {
            cx.notify();
        }
    }

    pub fn start_dupe_scan(&mut self, cx: &mut Context<Self>) {
        let Some(tree) = self.tree.clone() else {
            return;
        };
        self.dupe_cancel.store(true, Ordering::Relaxed);
        self.dupe_generation = self.dupe_generation.wrapping_add(1);
        let dupe_gen = self.dupe_generation;
        let tree_gen = self.tree_generation;

        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(DuplicateProgress::default());
        self.dupe_cancel = cancel.clone();
        self.dupe_progress = progress.clone();
        self.is_finding_dupes = true;
        self.dupe_groups.clear();

        let min_bytes = self
            .settings
            .min_dupe_size_mb
            .clamp(1, 1024 * 1024)
            .saturating_mul(1024 * 1024);
        let root = self.current_root;

        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let groups = find_duplicates(&tree, root, min_bytes, &cancel, &progress);
            let _ = tx.send((tree, groups));
        });

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(80))
                    .await;
                let received = rx.try_recv();
                let done = this
                    .update(cx, |app, cx| {
                        if app.dupe_generation != dupe_gen || app.tree_generation != tree_gen {
                            return true;
                        }
                        match received {
                            Ok((scanned_tree, mut groups)) => {
                                // Trash can replace the tree during hashing without a new scan.
                                if let Some(tree) = &app.tree
                                    && !Arc::ptr_eq(tree, &scanned_tree)
                                {
                                    DuplicateGroup::refresh_after_removals(&mut groups, tree);
                                }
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
        let root_path = snap.root_path.clone();
        match save_snapshot(&snap) {
            Ok(_) => {
                self.snapshots = list_snapshots();
                let new_idx = self.snapshots.iter().position(|s| s.id == snap.id);
                let prev_idx = new_idx.and_then(|ni| {
                    ((ni + 1)..self.snapshots.len())
                        .find(|&j| self.snapshots[j].root_path.eq_ignore_ascii_case(&root_path))
                });
                if let (Some(ni), Some(pi)) = (new_idx, prev_idx) {
                    let diff = diff_snapshots(&self.snapshots[pi], &self.snapshots[ni]);
                    self.selected_diff = Some((pi, ni, diff));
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
        if !tree.is_live(id) {
            return;
        }
        let path = tree.full_path(id);
        cx.reveal_path(&path);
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
        let prev_viz = self.settings.default_viz;
        f(&mut self.settings);
        if self.settings.default_viz != prev_viz {
            self.hovered_other = None;
            self.hovered_node = None;
        }
        let _ = save_settings(&self.settings);
        if self.settings.size_metric != prev_metric {
            self.recompute_insights_async(cx);
            self.recompute_filtered(cx);
            self.recompute_layouts();
        }
        cx.notify();
    }

    pub fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &ev.keystroke;
        let is_primary_mod = ks.modifiers.secondary(cx) || ks.modifiers.control;
        #[cfg(target_os = "macos")]
        if ks.modifiers.platform && ks.key.eq_ignore_ascii_case("q") {
            cx.quit();
            return;
        }
        if is_primary_mod && ks.key.eq_ignore_ascii_case("k") {
            self.search_focused = true;
            self.active_tab = NavTab::Overview;
            window.focus(&self.root_focus_handle, cx);
            cx.notify();
            return;
        }
        if is_primary_mod && ks.key == "," {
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
                && !ks.modifiers.platform
                && let Some(ch) = &ks.key_char
                && !ch.chars().any(|c| c.is_control())
            {
                self.search_query.push_str(ch);
                self.recompute_filtered(cx);
                cx.notify();
            }
            return;
        }

        if ks.key == "backspace" && self.active_tab == NavTab::Overview && !self.confirm_trash_open {
            self.drill_up(cx);
        } else if ks.key == "1" {
            self.viz_mode = VizMode::Sunburst;
            self.hovered_node = None;
            self.hovered_other = None;
            cx.notify();
        } else if ks.key == "2" {
            self.viz_mode = VizMode::Treemap;
            self.recompute_layouts();
            cx.notify();
        }
    }
}

fn suggestions_width_limit(viewport: f32, sidebar: f32) -> f32 {
    // Reserve a usable chart including its navigation, both dividers and
    // the two 20 px workspace insets. Keep the existing pane limits.
    let available = viewport - sidebar - 6.0 - 40.0 - 10.0;
    (available - 320.0).clamp(240.0, 640.0)
}

impl Render for AvailabyteApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let width_limit = suggestions_width_limit(
            f32::from(window.viewport_size().width),
            self.settings.sidebar_width,
        );
        let show_staging = self.staged_summary().0 > 0 || self.is_trashing;
        let dragging_sidebar = matches!(
            self.active_resize.map(|r| r.target),
            Some(ResizeTarget::Sidebar)
        );

        div()
            .id("availabyte-root")
            .track_focus(&self.root_focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                if let Some(sb) = this.active_scrollbar.clone() {
                    if ev.pressed_button != Some(MouseButton::Left) {
                        this.active_scrollbar = None;
                    } else {
                        apply_scrollbar_pointer(
                            &sb.handle,
                            sb.track_top,
                            sb.track_height,
                            f32::from(ev.position.y),
                            sb.grab_offset_px,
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
                        // A smaller window may show less than the saved width.
                        this.settings.suggestions_width =
                            (drag.start_value.min(width_limit) - dx).clamp(240.0, width_limit);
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
                                    ui::overview::render_overview(
                                        self,
                                        self.settings.suggestions_width.min(width_limit),
                                        cx,
                                    )
                                    .into_any_element()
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

fn parent_folder(tree: &DiskTree, current: NodeId) -> Option<NodeId> {
    if current == NodeId::ROOT || !tree.is_live(current) {
        return None;
    }
    let parent = tree.node(current).parent;
    (!parent.is_none()).then_some(parent)
}

pub(crate) fn staged_ancestor(
    tree: &DiskTree,
    id: NodeId,
    staged: &HashSet<NodeId>,
) -> Option<NodeId> {
    if staged.is_empty() {
        return None;
    }
    let mut parent = tree.node(id).parent;
    while !parent.is_none() {
        if staged.contains(&parent) {
            return Some(parent);
        }
        parent = tree.node(parent).parent;
    }
    None
}

/// Returns whether the tray changed. The trash worker holds a fixed batch, so
/// an edit made while it runs could not affect what gets moved.
fn toggle_staged(
    tree: Option<&DiskTree>,
    id: NodeId,
    is_trashing: bool,
    staged: &mut HashSet<NodeId>,
) -> bool {
    if is_trashing || id == NodeId::ROOT {
        return false;
    }
    if staged.remove(&id) {
        return true;
    }
    if tree.is_some_and(|tree| !tree.is_live(id)) {
        return false;
    }
    staged.insert(id)
}

/// Returns whether clearing was allowed. See [`toggle_staged`].
fn clear_staged(is_trashing: bool, staged: &mut HashSet<NodeId>) -> bool {
    if !is_trashing {
        staged.clear();
    }
    !is_trashing
}

struct TrashOutcome {
    updated_tree: DiskTree,
    updated_insights: Vec<InsightGroup>,
    trashed_count: usize,
    freed_bytes: u64,
    failures: usize,
}

/// Failed items stay live in the updated tree, which keeps them staged for a retry.
fn trash_batch(
    tree: &DiskTree,
    batch: Vec<(NodeId, PathBuf)>,
    metric: SizeMetric,
    move_paths: impl FnOnce(&[PathBuf]) -> Vec<(PathBuf, Result<(), String>)>,
) -> TrashOutcome {
    let paths: Vec<PathBuf> = batch.iter().map(|p| p.1.clone()).collect();
    let results = move_paths(&paths);
    let mut updated_tree = tree.clone();
    let mut trashed_count = 0usize;
    let mut freed_bytes = 0u64;
    let mut failures = 0usize;

    for ((id, _), (_, res)) in batch.into_iter().zip(results) {
        match res {
            Ok(()) => {
                freed_bytes = freed_bytes.saturating_add(updated_tree.size_of(id, metric));
                updated_tree.mark_removed(id);
                trashed_count += 1;
            }
            Err(_) => {
                failures += 1;
            }
        }
    }

    let updated_insights = analyze_insights(&updated_tree, NodeId::ROOT, metric, unix_now_secs());
    TrashOutcome {
        updated_tree,
        updated_insights,
        trashed_count,
        freed_bytes,
        failures,
    }
}

fn stage_suggestions(
    tree: &DiskTree,
    group: &InsightGroup,
    settings: &AppSettings,
    limit: usize,
    staged: &mut HashSet<NodeId>,
) {
    if group.is_included(settings) {
        staged.extend(
            group
                .items
                .iter()
                .copied()
                .take(limit)
                .filter(|&id| id != NodeId::ROOT && tree.is_live(id)),
        );
    }
}

/// An already staged parent would move the excluded folder too. Remove all
/// overlapping selections, leaving other folders and files alone.
fn unstage_cache_type(tree: &DiskTree, kind: CacheType, staged: &mut HashSet<NodeId>) {
    if staged.is_empty() {
        return;
    }
    let root_store = tree.root_cache_type();
    if root_store == Some(kind) {
        staged.clear();
        return;
    }
    if root_store.is_some_and(|owner| owner.owns(kind)) {
        return;
    }
    let folders: HashSet<_> = tree
        .cache_folders()
        .filter_map(|(id, ty)| (ty == kind).then_some(id))
        .collect();
    if folders.is_empty() {
        return;
    }
    staged.retain(|&id| staged_ancestor(tree, id, &folders).is_none());
    for mut id in folders {
        while !id.is_none() {
            staged.remove(&id);
            id = tree.node(id).parent;
        }
    }
}

fn stage_extras(tree: &DiskTree, nodes: &[NodeId], staged: &mut HashSet<NodeId>) -> bool {
    let Some((&keeper, extras)) = nodes.split_first() else {
        return false;
    };
    if !tree.is_live(keeper) || staged_ancestor(tree, keeper, staged).is_some() {
        return false;
    }
    let mut live_extras = extras
        .iter()
        .copied()
        .filter(|&id| tree.is_live(id))
        .peekable();
    if live_extras.peek().is_none() {
        return false;
    }
    staged.remove(&keeper);
    staged.extend(live_extras);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use availabyte_core::NodeFlags;

    #[test]
    fn narrow_windows_reserve_space_for_chart_navigation() {
        assert_eq!(suggestions_width_limit(1380.0, 252.0), 640.0);
        assert_eq!(suggestions_width_limit(1032.0, 252.0), 404.0);
        assert_eq!(suggestions_width_limit(1032.0, 420.0), 240.0);
    }

    #[test]
    fn up_follows_live_parents_and_stops_at_the_scan_root() {
        let mut tree = DiskTree::new_with_root("scan".into());
        let outer = tree.add_child(NodeId::ROOT, "outer", 0, 0, 0, NodeFlags::IS_DIR);
        let inner = tree.add_child(outer, "inner", 0, 0, 0, NodeFlags::IS_DIR);
        assert_eq!(parent_folder(&tree, inner), Some(outer));
        assert_eq!(parent_folder(&tree, outer), Some(NodeId::ROOT));
        assert_eq!(parent_folder(&tree, NodeId::ROOT), None);
        tree.mark_removed(outer);
        assert_eq!(parent_folder(&tree, inner), None);
        assert_eq!(parent_folder(&tree, NodeId::NONE), None);
    }

    #[test]
    fn stage_extras_unstages_keeper_without_changing_other_selections() {
        let mut tree = DiskTree::new_with_root("root".into());
        let keep = tree.add_child(NodeId::ROOT, "a", 1, 1, 3, NodeFlags::NONE);
        let extra = tree.add_child(NodeId::ROOT, "b", 1, 1, 2, NodeFlags::NONE);
        let removed = tree.add_child(NodeId::ROOT, "c", 1, 1, 1, NodeFlags::NONE);
        let other = tree.add_child(NodeId::ROOT, "d", 2, 2, 0, NodeFlags::NONE);
        tree.mark_removed(removed);
        let mut staged = HashSet::from([keep, other]);

        assert!(stage_extras(&tree, &[keep, removed, extra], &mut staged));
        assert_eq!(staged, HashSet::from([extra, other]));
        assert!(!stage_extras(&tree, &[removed, keep, extra], &mut staged));
        assert!(!stage_extras(&tree, &[extra, removed], &mut staged));
        assert_eq!(staged, HashSet::from([extra, other]));
    }

    #[test]
    fn stage_extras_refuses_a_staged_ancestor_without_changing_the_tray() {
        let mut tree = DiskTree::new_with_root("root".into());
        let outer = tree.add_child(NodeId::ROOT, "outer", 0, 0, 0, NodeFlags::IS_DIR);
        let inner = tree.add_child(outer, "inner", 0, 0, 0, NodeFlags::IS_DIR);
        let keep = tree.add_child(inner, "a", 1, 1, 2, NodeFlags::NONE);
        let extra = tree.add_child(NodeId::ROOT, "b", 1, 1, 1, NodeFlags::NONE);
        let mut staged = HashSet::from([outer, keep]);

        assert_eq!(staged_ancestor(&tree, keep, &staged), Some(outer));
        assert!(!stage_extras(&tree, &[keep, extra], &mut staged));
        assert_eq!(staged, HashSet::from([outer, keep]));
    }
}

#[cfg(test)]
mod trash_tests {
    use super::*;
    use availabyte_core::NodeFlags;

    #[test]
    fn tray_is_frozen_while_the_worker_runs_and_keeps_failures_for_a_retry() {
        let mut tree = DiskTree::new_with_root("root".into());
        let moved = tree.add_child(NodeId::ROOT, "moved", 5, 5, 1, NodeFlags::NONE);
        let locked = tree.add_child(NodeId::ROOT, "locked", 3, 3, 1, NodeFlags::NONE);
        let late = tree.add_child(NodeId::ROOT, "late", 1, 1, 1, NodeFlags::NONE);
        tree.finalize();
        let tree = Arc::new(tree);
        let mut staged = HashSet::from([moved, locked]);

        let batch = [moved, locked].map(|id| (id, tree.full_path(id))).to_vec();
        let (started_tx, started_rx) = mpsc::channel();
        let (resume_tx, resume_rx) = mpsc::channel::<()>();
        let worker_tree = tree.clone();
        let worker = std::thread::spawn(move || {
            trash_batch(&worker_tree, batch, SizeMetric::Allocated, |paths| {
                started_tx.send(paths.to_vec()).unwrap();
                resume_rx.recv().unwrap();
                vec![
                    (paths[0].clone(), Ok(())),
                    (paths[1].clone(), Err("in use".into())),
                ]
            })
        });

        let handed_over = started_rx.recv().unwrap();
        assert_eq!(handed_over, [tree.full_path(moved), tree.full_path(locked)]);
        assert!(!toggle_staged(Some(&tree), moved, true, &mut staged));
        assert!(!toggle_staged(Some(&tree), late, true, &mut staged));
        assert!(!clear_staged(true, &mut staged));
        assert_eq!(staged, HashSet::from([moved, locked]));

        resume_tx.send(()).unwrap();
        let outcome = worker.join().unwrap();
        assert_eq!((outcome.trashed_count, outcome.failures), (1, 1));
        assert_eq!(outcome.freed_bytes, 5);
        staged.retain(|&id| outcome.updated_tree.is_live(id));
        assert_eq!(staged, HashSet::from([locked]));

        let tree = &outcome.updated_tree;
        assert!(!toggle_staged(Some(tree), moved, false, &mut staged));
        assert!(toggle_staged(Some(tree), late, false, &mut staged));
        assert_eq!(staged, HashSet::from([locked, late]));
        assert!(toggle_staged(Some(tree), late, false, &mut staged));
        assert!(!toggle_staged(Some(tree), NodeId::ROOT, false, &mut staged));
        assert_eq!(staged, HashSet::from([locked]));
        assert!(clear_staged(false, &mut staged));
        assert!(staged.is_empty());
    }
}

#[cfg(test)]
mod insight_tests {
    use super::*;
    use availabyte_core::NodeFlags;

    #[test]
    fn bulk_stage_is_limited_to_live_reviewed_items_of_included_types() {
        let mut tree = DiskTree::new_with_root("root".into());
        for i in 0..=INSIGHT_PAGE_SIZE {
            let project = tree.add_child(NodeId::ROOT, &i.to_string(), 0, 0, 1, NodeFlags::IS_DIR);
            let folder = tree.add_child(project, "node_modules", 0, 0, 1, NodeFlags::IS_DIR);
            tree.add_child(folder, "code.js", 6 << 20, 6 << 20, 1, NodeFlags::NONE);
        }
        tree.finalize();
        let groups = analyze_insights(&tree, NodeId::ROOT, SizeMetric::Allocated, 1);
        let group = &groups[0];
        let mut settings = AppSettings::default();
        let mut staged = HashSet::new();
        stage_suggestions(&tree, group, &settings, INSIGHT_PAGE_SIZE, &mut staged);
        assert_eq!(staged.len(), INSIGHT_PAGE_SIZE);
        assert!(!staged.contains(group.items.last().unwrap()));
        staged.clear();
        settings.excluded_cache_types.insert(CacheType::NodeModules);
        stage_suggestions(&tree, group, &settings, usize::MAX, &mut staged);
        assert!(staged.is_empty());
        settings.excluded_cache_types.clear();
        tree.mark_removed(group.items[0]);
        stage_suggestions(&tree, group, &settings, usize::MAX, &mut staged);
        assert_eq!(staged, group.items[1..].iter().copied().collect());
    }

    #[test]
    fn excluding_the_store_containing_a_custom_scan_unstages_its_files() {
        for (root, kind) in [
            ("project/node_modules", CacheType::NodeModules),
            ("home/.ollama/models/blobs", CacheType::LocalModels),
            ("home/.cache/yarn/v6/pkg/node_modules", CacheType::PackageDownloads),
            ("project/.next/standalone/node_modules", CacheType::WebBuilds),
        ] {
            let mut tree = DiskTree::new_with_root(root.into());
            let file = tree.add_child(NodeId::ROOT, "file", 1, 1, 1, NodeFlags::NONE);
            tree.finalize();
            let mut staged = HashSet::from([file]);
            unstage_cache_type(&tree, CacheType::Gradle, &mut staged);
            assert!(staged.contains(&file));
            unstage_cache_type(&tree, kind, &mut staged);
            assert!(staged.is_empty());
        }
    }

    #[test]
    fn cocoa_pods_exclusion_requires_a_live_manifest_at_the_scan_root() {
        let mut tree = DiskTree::new_with_root("project/Pods".into());
        let manifest = tree.add_child(NodeId::ROOT, "Manifest.lock", 1, 1, 1, NodeFlags::NONE);
        let file = tree.add_child(NodeId::ROOT, "dependency", 1, 1, 1, NodeFlags::NONE);
        tree.finalize();
        let mut staged = HashSet::from([file]);
        unstage_cache_type(&tree, CacheType::CocoaPods, &mut staged);
        assert!(staged.is_empty());

        tree.mark_removed(manifest);
        staged.insert(file);
        unstage_cache_type(&tree, CacheType::CocoaPods, &mut staged);
        assert!(staged.contains(&file));
    }

    #[test]
    fn changing_an_internal_dependency_type_does_not_unstage_its_package_store() {
        let mut tree = DiskTree::new_with_root("home".into());
        let cache = tree.add_child(NodeId::ROOT, ".cache", 0, 0, 1, NodeFlags::IS_DIR);
        let yarn = tree.add_child(cache, "yarn", 0, 0, 1, NodeFlags::IS_DIR);
        let contents = tree.add_child(yarn, "node_modules", 0, 0, 1, NodeFlags::IS_DIR);
        let project = tree.add_child(NodeId::ROOT, "node_modules", 0, 0, 1, NodeFlags::IS_DIR);
        for folder in [contents, project] {
            tree.add_child(folder, "main.js", 8 << 20, 8 << 20, 1, NodeFlags::NONE);
        }
        tree.finalize();
        let mut staged = HashSet::from([yarn, project]);
        unstage_cache_type(&tree, CacheType::NodeModules, &mut staged);
        assert_eq!(staged, HashSet::from([yarn]));
        unstage_cache_type(&tree, CacheType::PackageDownloads, &mut staged);
        assert!(staged.is_empty());
    }

    #[test]
    fn excluding_after_a_metric_switch_clears_a_now_hidden_suggestion() {
        let mut tree = DiskTree::new_with_root("root".into());
        let project = tree.add_child(NodeId::ROOT, "project", 0, 0, 1, NodeFlags::IS_DIR);
        let cache = tree.add_child(project, "node_modules", 0, 0, 1, NodeFlags::IS_DIR);
        let sparse = tree.add_child(cache, "data", 32 << 20, 4096, 1, NodeFlags::NONE);
        let other = tree.add_child(project, "file", 1, 1, 1, NodeFlags::NONE);
        tree.finalize();
        let logical = analyze_insights(&tree, NodeId::ROOT, SizeMetric::Logical, 1);
        let mut staged = HashSet::from([project, sparse, other]);
        stage_suggestions(&tree, &logical[0], &AppSettings::default(), 40, &mut staged);
        assert!(staged.contains(&cache));
        let allocated = analyze_insights(&tree, NodeId::ROOT, SizeMetric::Allocated, 1);
        assert!(allocated.is_empty());
        unstage_cache_type(&tree, CacheType::NodeModules, &mut staged);
        assert_eq!(staged, HashSet::from([other]));
    }

    #[test]
    fn excluding_a_type_clears_overlapping_selections_only() {
        let mut tree = DiskTree::new_with_root("root".into());
        let home = tree.add_child(NodeId::ROOT, "home", 0, 0, 1, NodeFlags::IS_DIR);
        let ollama = tree.add_child(home, ".ollama", 0, 0, 1, NodeFlags::IS_DIR);
        let models = tree.add_child(ollama, "models", 0, 0, 1, NodeFlags::IS_DIR);
        let weights = tree.add_child(models, "weights", 1, 1, 1, NodeFlags::NONE);
        let other = tree.add_child(home, "notes.txt", 1, 1, 1, NodeFlags::NONE);
        let mut staged = HashSet::from([home, ollama, models, weights, other]);
        unstage_cache_type(&tree, CacheType::LocalModels, &mut staged);
        assert_eq!(staged, HashSet::from([other]));
    }
}
