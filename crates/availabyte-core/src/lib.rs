pub mod cache;
pub mod category;
pub mod config;
pub mod dupes;
pub mod format;
pub mod insights;
pub mod layout;
pub mod query;
pub mod snapshot;
pub mod tree;

pub use cache::CacheType;
pub use category::{FileCategory, classify_file};
pub use config::{
    AppSettings, DEFAULT_OVERVIEW_TOP_HEIGHT, DEFAULT_SIDEBAR_WIDTH, DEFAULT_SUGGESTIONS_WIDTH,
    RowDensity, ScanEnginePref, SizeMetric, ThemeMode, VizMode, WindowFrameMode, crash_log_path,
    load_settings, save_settings, settings_path,
};
pub use dupes::{DuplicateGroup, DuplicateProgress, find_duplicates};
pub use format::{format_bytes, format_count, format_relative_time, format_signed_bytes};
pub use insights::{
    InsightGroup, InsightKind, SystemExplanation, analyze_insights, explain_item,
};
pub use layout::{
    SunburstArc, SunburstHit, TreemapRect, compute_sunburst, compute_treemap, hit_test_sunburst,
    hit_test_treemap,
};
pub use query::{
    FIRST_SEARCH_LIMIT, QueryFilter, SearchParams, SearchResults, search_tree, search_tree_streaming,
    search_tree_streaming_with_count, search_tree_with_count,
};
pub use snapshot::{
    Snapshot, SnapshotDiff, SnapshotDiffEntry, create_snapshot, diff_snapshots, list_snapshots,
    save_snapshot, snapshots_dir,
};
pub use tree::{DiskTree, Node, NodeFlags, NodeId};
