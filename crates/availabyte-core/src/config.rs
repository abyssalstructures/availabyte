use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::Context;
use serde::{Deserialize, Serialize};

use crate::cache::CacheType;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

impl ThemeMode {
    pub const fn label(self) -> &'static str {
        match self {
            ThemeMode::Dark => "Dark",
            ThemeMode::Light => "Light",
        }
    }

    pub const fn toggled(self) -> Self {
        match self {
            ThemeMode::Dark => ThemeMode::Light,
            ThemeMode::Light => ThemeMode::Dark,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SizeMetric {
    #[default]
    Allocated,
    Logical,
}

impl SizeMetric {
    pub const fn label(self) -> &'static str {
        match self {
            SizeMetric::Allocated => "Size on Disk",
            SizeMetric::Logical => "Logical Size",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum VizMode {
    #[default]
    Sunburst,
    Treemap,
}

impl VizMode {
    pub const fn label(self) -> &'static str {
        match self {
            VizMode::Sunburst => "Sunburst",
            VizMode::Treemap => "Treemap",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ScanEnginePref {
    #[default]
    AutoMft,
    StandardParallel,
}

impl ScanEnginePref {
    pub const fn label(self) -> &'static str {
        match self {
            ScanEnginePref::AutoMft => "Auto (MFT Turbo + Parallel Fallback)",
            ScanEnginePref::StandardParallel => "Standard Parallel Walker",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum RowDensity {
    #[default]
    Comfortable,
    Compact,
}

impl RowDensity {
    pub const fn label(self) -> &'static str {
        match self {
            RowDensity::Comfortable => "Comfortable",
            RowDensity::Compact => "Compact",
        }
    }

    pub const fn row_height_px(self) -> f32 {
        match self {
            RowDensity::Comfortable => 40.0,
            RowDensity::Compact => 30.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum WindowFrameMode {
    #[default]
    Integrated,
    System,
}

impl WindowFrameMode {
    pub const fn label(self) -> &'static str {
        match self {
            WindowFrameMode::Integrated => "Integrated",
            WindowFrameMode::System => "System",
        }
    }
}

pub const DEFAULT_SIDEBAR_WIDTH: f32 = 252.0;
pub const DEFAULT_OVERVIEW_TOP_HEIGHT: f32 = 350.0;
pub const DEFAULT_SUGGESTIONS_WIDTH: f32 = 390.0;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub theme: ThemeMode,
    pub size_metric: SizeMetric,
    pub default_viz: VizMode,
    pub scan_engine: ScanEnginePref,
    pub row_density: RowDensity,
    pub window_frame: WindowFrameMode,
    pub confirm_before_trash: bool,
    #[serde(deserialize_with = "read_cache_exclusions")]
    pub excluded_cache_types: BTreeSet<CacheType>,
    pub show_system_hints: bool,
    pub min_dupe_size_mb: u64,
    pub sidebar_width: f32,
    pub overview_top_height: f32,
    pub suggestions_width: f32,
}

// Ports can add cache types independently. An unfamiliar key must not reset
// the rest of the settings, including explicit exclusions for known types.
fn read_cache_exclusions<'de, D>(deserializer: D) -> Result<BTreeSet<CacheType>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let values = Vec::<serde_json::Value>::deserialize(deserializer)?;
    Ok(values
        .into_iter()
        .filter_map(|value| serde_json::from_value(value).ok())
        .collect())
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: ThemeMode::Dark,
            size_metric: SizeMetric::Allocated,
            default_viz: VizMode::Sunburst,
            scan_engine: ScanEnginePref::AutoMft,
            row_density: RowDensity::Comfortable,
            window_frame: WindowFrameMode::Integrated,
            confirm_before_trash: true,
            excluded_cache_types: BTreeSet::from([CacheType::LocalModels]),
            show_system_hints: true,
            min_dupe_size_mb: 10,
            sidebar_width: DEFAULT_SIDEBAR_WIDTH,
            overview_top_height: DEFAULT_OVERVIEW_TOP_HEIGHT,
            suggestions_width: DEFAULT_SUGGESTIONS_WIDTH,
        }
    }
}

impl AppSettings {
    pub fn reset_layout(&mut self) {
        self.sidebar_width = DEFAULT_SIDEBAR_WIDTH;
        self.overview_top_height = DEFAULT_OVERVIEW_TOP_HEIGHT;
        self.suggestions_width = DEFAULT_SUGGESTIONS_WIDTH;
    }

    pub fn has_custom_layout(&self) -> bool {
        (self.sidebar_width - DEFAULT_SIDEBAR_WIDTH).abs() > 0.5
            || (self.overview_top_height - DEFAULT_OVERVIEW_TOP_HEIGHT).abs() > 0.5
            || (self.suggestions_width - DEFAULT_SUGGESTIONS_WIDTH).abs() > 0.5
    }

    pub fn clamp_layout(&mut self) {
        self.sidebar_width = self.sidebar_width.clamp(190.0, 420.0);
        self.overview_top_height = self.overview_top_height.clamp(200.0, 640.0);
        self.suggestions_width = self.suggestions_width.clamp(240.0, 640.0);
    }
}

static TMP_FILE_SEQ: AtomicU64 = AtomicU64::new(0);

pub fn settings_path() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("Availabyte").join("settings.json"))
}

pub fn crash_log_path() -> Option<PathBuf> {
    dirs::data_local_dir()
        .or_else(dirs::config_dir)
        .map(|d| d.join("Availabyte").join("crash.log"))
}

pub fn write_file_atomic(path: &Path, contents: &str) -> anyhow::Result<()> {
    let parent = path
        .parent()
        .context("Target path has no parent directory")?;
    std::fs::create_dir_all(parent)
        .with_context(|| format!("Failed to create directory {}", parent.display()))?;

    let seq = TMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let tmp_name = format!(
        ".{}.tmp.{pid}.{seq}",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("availabyte")
    );
    let tmp_path = parent.join(tmp_name);

    std::fs::write(&tmp_path, contents.as_bytes())
        .with_context(|| format!("Failed to write temporary file {}", tmp_path.display()))?;

    if let Err(first_err) = std::fs::rename(&tmp_path, path) {
        if path.exists() {
            let _ = std::fs::remove_file(path);
        }
        if let Err(second_err) = std::fs::rename(&tmp_path, path) {
            let _ = std::fs::remove_file(&tmp_path);
            anyhow::bail!(
                "Failed to replace {} atomically: {first_err}; retry failed: {second_err}",
                path.display()
            );
        }
    }

    Ok(())
}

pub fn load_settings() -> AppSettings {
    let Some(path) = settings_path() else {
        return AppSettings::default();
    };
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return AppSettings::default();
    };
    let mut settings: AppSettings = serde_json::from_str(&raw).unwrap_or_default();
    settings.clamp_layout();
    settings
}

pub fn save_settings(settings: &AppSettings) -> anyhow::Result<PathBuf> {
    let path = settings_path().context("Could not determine OS config directory")?;
    let json = serde_json::to_string_pretty(settings)?;
    write_file_atomic(&path, &json)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_frame_defaults_to_integrated_and_roundtrips() {
        let legacy: AppSettings = serde_json::from_str("{}").expect("valid legacy JSON");
        assert_eq!(legacy.window_frame, WindowFrameMode::Integrated);
        assert_eq!(legacy.window_frame.label(), "Integrated");
        assert_eq!(WindowFrameMode::System.label(), "System");

        for mode in [WindowFrameMode::Integrated, WindowFrameMode::System] {
            let settings = AppSettings {
                window_frame: mode,
                ..AppSettings::default()
            };
            let json = serde_json::to_string(&settings).expect("serialize");
            let decoded: AppSettings = serde_json::from_str(&json).expect("deserialize");
            assert_eq!(decoded.window_frame, mode);
        }
    }

    #[test]
    fn unfamiliar_cache_keys_preserve_other_preferences_and_known_exclusions() {
        let settings: AppSettings = serde_json::from_str(
            r#"{"theme":"Light","excluded_cache_types":["node_modules","newer_port_cache"]}"#,
        )
        .unwrap();
        assert_eq!(settings.theme, ThemeMode::Light);
        assert_eq!(
            settings.excluded_cache_types,
            BTreeSet::from([CacheType::NodeModules])
        );
    }

    #[test]
    fn old_settings_protect_local_models_and_save_explicit_choices() {
        let mut settings: AppSettings = serde_json::from_str(r#"{"theme":"Light"}"#).unwrap();
        assert_eq!(settings.theme, ThemeMode::Light);
        assert_eq!(
            settings.excluded_cache_types,
            BTreeSet::from([CacheType::LocalModels])
        );
        settings
            .excluded_cache_types
            .remove(&CacheType::LocalModels);
        settings.excluded_cache_types.insert(CacheType::NodeModules);
        settings.reset_layout();
        let json = serde_json::to_string(&settings).unwrap();
        let loaded: AppSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(
            loaded.excluded_cache_types,
            BTreeSet::from([CacheType::NodeModules])
        );
        assert_eq!(loaded.theme, ThemeMode::Light);
    }
}
