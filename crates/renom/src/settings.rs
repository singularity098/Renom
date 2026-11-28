//! The window's settings, kept between runs in `~/.config/renom/settings.json`
//! (`$RENOM_HOME/settings.json` when that is set).

use renom_core::files::SortOptions;
use renom_core::Rules;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WindowPlace {
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Settings {
    /// The theme's name (Laser, Ember…).
    pub theme: String,
    pub zoom: f32,
    pub window: Option<WindowPlace>,
    pub maximized: bool,
    pub folder: String,
    pub tree_width: f32,
    pub split: f32,
    pub show_tree: bool,
    pub show_viewer: bool,
    pub show_size: bool,
    pub show_kind: bool,
    pub show_modified: bool,
    pub show_created: bool,
    pub show_accessed: bool,
    pub grid: bool,
    pub sort: SortOptions,
    /// Renamed files listed first when sorting.
    pub group_affected: bool,
    pub confirm_before: bool,
    pub confirm_after: bool,
    pub auto_select: bool,
    pub remember_rules: bool,
    pub log_path: String,
    /// The rules as they were when Renom closed.
    pub rules: Option<Rules>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: "Laser".into(),
            zoom: 1.0,
            window: None,
            maximized: false,
            folder: String::new(),
            tree_width: 260.0,
            split: 0.48,
            show_tree: true,
            show_viewer: false,
            show_size: true,
            show_kind: true,
            show_modified: true,
            show_created: false,
            show_accessed: false,
            grid: false,
            sort: SortOptions::default(),
            group_affected: false,
            confirm_before: true,
            confirm_after: false,
            auto_select: false,
            remember_rules: true,
            log_path: String::new(),
            rules: None,
        }
    }
}

pub fn config_dir() -> Option<PathBuf> {
    if let Some(h) = std::env::var_os("RENOM_HOME") {
        return Some(PathBuf::from(h));
    }
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .map(|d| d.join("renom"))
}

impl Settings {
    pub fn load() -> Self {
        let Some(path) = config_dir().map(|d| d.join("settings.json")) else {
            return Self::default();
        };
        match std::fs::read(&path) {
            Ok(data) => serde_json::from_slice(&data).unwrap_or_else(|e| {
                log::warn!("{}: {e}; starting afresh", path.display());
                Self::default()
            }),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) {
        let Some(dir) = config_dir() else { return };
        let result = std::fs::create_dir_all(&dir).and_then(|_| {
            let tmp = dir.join("settings.json.tmp");
            std::fs::write(&tmp, serde_json::to_vec_pretty(self).unwrap_or_default())?;
            std::fs::rename(tmp, dir.join("settings.json"))
        });
        if let Err(e) = result {
            log::warn!("could not save the settings: {e}");
        }
    }
}
