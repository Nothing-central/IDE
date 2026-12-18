//! Persistent settings, stored as TOML in the platform config dir.
//! Loading is a single small file read at startup. No watchers, no services.

use crate::theme::ThemeMode;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct NthSettings {
    pub enable_auto_sync: bool,
    pub run_in_background: bool,
    pub show_status_indicator: bool,
}

impl Default for NthSettings {
    fn default() -> Self {
        // README: nth is on by default, with an off switch.
        Self {
            enable_auto_sync: true,
            run_in_background: true,
            show_status_indicator: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorSettings {
    pub font_size: f32,
    pub tab_width: u8,
    pub line_numbers: bool,
    pub word_wrap: bool,
    pub lint_on_save: bool,
}

impl Default for EditorSettings {
    fn default() -> Self {
        Self {
            font_size: 14.0,
            tab_width: 4,
            line_numbers: true,
            word_wrap: false,
            lint_on_save: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LayoutSettings {
    pub sidebar_visible: bool,
    pub sidebar_width: f32,
    pub bottom_panel_visible: bool,
    pub bottom_panel_height: f32,
}

impl Default for LayoutSettings {
    fn default() -> Self {
        Self {
            sidebar_visible: true,
            sidebar_width: 260.0,
            bottom_panel_visible: true,
            bottom_panel_height: 200.0,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub nth: NthSettings,
    pub editor: EditorSettings,
    pub layout: LayoutSettings,
    pub theme: ThemeMode,
}

impl Settings {
    pub fn path() -> Option<PathBuf> {
        dirs::config_dir().map(|d| d.join("ide-ide").join("settings.toml"))
    }

    pub fn load() -> Self {
        Self::path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| toml::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let Some(path) = Self::path() else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(s) = toml::to_string_pretty(self) {
            let _ = std::fs::write(path, s);
        }
    }
}
