//! The window's settings. They last only while Renom runs: every launch
//! starts from the defaults. Only where the window was (its place and size,
//! and whether it was maximised), and whether one window is allowed at a
//! time, are kept between runs, in
//! `~/.config/renom/window.json` (`$RENOM_HOME/window.json` when that is set).

use renom_core::files::SortOptions;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WindowPlace {
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub width: u32,
    pub height: u32,
}

/// What is kept between runs.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    window: Option<WindowPlace>,
    maximized: bool,
    single_instance: bool,
}

impl Default for Kept {
    fn default() -> Self {
        Self { window: None, maximized: false, single_instance: true }
    }
}

#[derive(Clone, Debug, PartialEq)]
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
    pub log_path: String,
    /// Starting Renom again (or opening a folder with it) brings the window
    /// already open to the front, showing that folder, rather than opening
    /// a second window.
    pub single_instance: bool,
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
            log_path: String::new(),
            single_instance: true,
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
    /// The defaults, in the window's place from last time.
    pub fn load() -> Self {
        let mut s = Self::default();
        let Some(path) = config_dir().map(|d| d.join("window.json")) else {
            return s;
        };
        if let Ok(data) = std::fs::read(&path) {
            match serde_json::from_slice::<Kept>(&data) {
                Ok(k) => {
                    s.window = k.window;
                    s.maximized = k.maximized;
                    s.single_instance = k.single_instance;
                }
                Err(e) => log::warn!("{}: {e}", path.display()),
            }
        }
        s
    }

    /// Keeps the window's place for next time (and whether one window is
    /// allowed at a time; nothing else).
    pub fn save(&self) {
        let Some(dir) = config_dir() else { return };
        let kept = Kept { window: self.window, maximized: self.maximized, single_instance: self.single_instance };
        let result = std::fs::create_dir_all(&dir).and_then(|_| {
            let tmp = dir.join("window.json.tmp");
            std::fs::write(&tmp, serde_json::to_vec_pretty(&kept).unwrap_or_default())?;
            std::fs::rename(tmp, dir.join("window.json"))
        });
        if let Err(e) = result {
            log::warn!("could not keep the window's place: {e}");
        }
    }
}
