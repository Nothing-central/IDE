//! Central theme system with light and dark variants.
//!
//! All UI colors come from the active [`Theme`]. Nothing in the UI hardcodes a
//! color. The active theme is stored in a process-wide slot so that the many
//! small `ui::*` modules can read it without threading it through every call.
//! The chosen mode is persisted in `settings.toml`.

use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle};
use serde::{Deserialize, Serialize};
use std::sync::{OnceLock, RwLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

impl ThemeMode {
    pub fn toggled(self) -> Self {
        match self {
            ThemeMode::Dark => ThemeMode::Light,
            ThemeMode::Light => ThemeMode::Dark,
        }
    }
}

/// Editor, panel, border and text colors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemeColors {
    pub bg_deepest: Color32,
    pub bg_base: Color32,
    pub bg_panel: Color32,
    pub bg_raised: Color32,
    pub bg_elevated: Color32,
    pub border: Color32,
    pub border_soft: Color32,
    pub accent: Color32,
    pub accent_bright: Color32,
    pub accent_dim: Color32,
    pub on_accent: Color32,
    pub text: Color32,
    pub text_muted: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub err: Color32,
}

/// Terminal ANSI palette: 16 colors plus foreground, background, cursor and
/// selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalPalette {
    pub foreground: Color32,
    pub background: Color32,
    pub cursor: Color32,
    pub selection: Color32,
    pub ansi: [Color32; 16],
}

#[derive(Debug, Clone)]
pub struct Theme {
    pub name: &'static str,
    pub mode: ThemeMode,
    pub colors: ThemeColors,
    pub terminal: TerminalPalette,
}

impl Theme {
    pub fn dark() -> Self {
        let rgb = Color32::from_rgb;
        Theme {
            name: "Cinema Noir Gold",
            mode: ThemeMode::Dark,
            colors: ThemeColors {
                bg_deepest: rgb(0x07, 0x07, 0x09),
                bg_base: rgb(0x0D, 0x0D, 0x10),
                bg_panel: rgb(0x12, 0x12, 0x16),
                bg_raised: rgb(0x1C, 0x1C, 0x22),
                bg_elevated: rgb(0x24, 0x24, 0x2C),
                border: rgb(0x2B, 0x2B, 0x34),
                border_soft: rgb(0x1F, 0x1F, 0x26),
                accent: rgb(0xD4, 0xAF, 0x37),
                accent_bright: rgb(0xF2, 0xCF, 0x5C),
                accent_dim: rgb(0x8A, 0x71, 0x24),
                on_accent: rgb(0x07, 0x07, 0x09),
                text: rgb(0xE8, 0xE4, 0xD8),
                text_muted: rgb(0x8C, 0x88, 0x7E),
                ok: rgb(0x6F, 0xBF, 0x73),
                warn: rgb(0xE5, 0xA0, 0x3B),
                err: rgb(0xE0, 0x5A, 0x4F),
            },
            terminal: TerminalPalette {
                foreground: rgb(0xE8, 0xE4, 0xD8),
                background: rgb(0x0B, 0x0B, 0x0E),
                cursor: rgb(0xF2, 0xCF, 0x5C),
                selection: rgb(0x3A, 0x33, 0x1E),
                ansi: [
                    rgb(0x1C, 0x1C, 0x22),
                    rgb(0xE0, 0x5A, 0x4F),
                    rgb(0x6F, 0xBF, 0x73),
                    rgb(0xE5, 0xA0, 0x3B),
                    rgb(0x5B, 0x8F, 0xD6),
                    rgb(0xB4, 0x7E, 0xD8),
                    rgb(0x4E, 0xB6, 0xC4),
                    rgb(0xE8, 0xE4, 0xD8),
                    rgb(0x5C, 0x5C, 0x66),
                    rgb(0xF0, 0x7A, 0x6F),
                    rgb(0x8F, 0xD6, 0x8F),
                    rgb(0xF2, 0xCF, 0x5C),
                    rgb(0x7F, 0xAE, 0xEA),
                    rgb(0xD0, 0xA2, 0xEE),
                    rgb(0x72, 0xD5, 0xE2),
                    rgb(0xFF, 0xFF, 0xFF),
                ],
            },
        }
    }

    pub fn light() -> Self {
        let rgb = Color32::from_rgb;
        Theme {
            name: "Paper Gold",
            mode: ThemeMode::Light,
            colors: ThemeColors {
                bg_deepest: rgb(0xE4, 0xDF, 0xD2),
                bg_base: rgb(0xFB, 0xF9, 0xF2),
                bg_panel: rgb(0xF1, 0xED, 0xE2),
                bg_raised: rgb(0xE8, 0xE2, 0xD4),
                bg_elevated: rgb(0xDD, 0xD5, 0xC3),
                border: rgb(0xC5, 0xBC, 0xA8),
                border_soft: rgb(0xDD, 0xD6, 0xC5),
                accent: rgb(0x8A, 0x6A, 0x10),
                accent_bright: rgb(0x9C, 0x75, 0x10),
                accent_dim: rgb(0x6B, 0x52, 0x0C),
                on_accent: rgb(0xFF, 0xFF, 0xFF),
                text: rgb(0x24, 0x22, 0x1E),
                text_muted: rgb(0x6B, 0x66, 0x5C),
                ok: rgb(0x2F, 0x7D, 0x3A),
                warn: rgb(0xA3, 0x5F, 0x00),
                err: rgb(0xB3, 0x26, 0x1E),
            },
            terminal: TerminalPalette {
                foreground: rgb(0x24, 0x22, 0x1E),
                background: rgb(0xFB, 0xF9, 0xF2),
                cursor: rgb(0x8A, 0x6A, 0x10),
                selection: rgb(0xE0, 0xD3, 0xA8),
                ansi: [
                    rgb(0x24, 0x22, 0x1E),
                    rgb(0xB3, 0x26, 0x1E),
                    rgb(0x2F, 0x7D, 0x3A),
                    rgb(0xA3, 0x5F, 0x00),
                    rgb(0x1F, 0x5F, 0xA8),
                    rgb(0x7B, 0x3F, 0xA8),
                    rgb(0x0F, 0x7B, 0x86),
                    rgb(0x6B, 0x66, 0x5C),
                    rgb(0x6B, 0x66, 0x5C),
                    rgb(0xD0, 0x3A, 0x30),
                    rgb(0x3E, 0x94, 0x4A),
                    rgb(0xB8, 0x7A, 0x10),
                    rgb(0x3B, 0x7C, 0xC4),
                    rgb(0x97, 0x5B, 0xC2),
                    rgb(0x1E, 0x99, 0xA5),
                    rgb(0x8A, 0x84, 0x78),
                ],
            },
        }
    }

    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self::dark(),
            ThemeMode::Light => Self::light(),
        }
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::dark()
    }
}

static ACTIVE: OnceLock<RwLock<Theme>> = OnceLock::new();

fn active_lock() -> &'static RwLock<Theme> {
    ACTIVE.get_or_init(|| RwLock::new(Theme::default()))
}

pub fn set_theme(theme: Theme) {
    if let Ok(mut guard) = active_lock().write() {
        *guard = theme;
    }
}

pub fn set_mode(mode: ThemeMode) {
    set_theme(Theme::for_mode(mode));
}

pub fn current() -> Theme {
    active_lock()
        .read()
        .map(|guard| guard.clone())
        .unwrap_or_default()
}

pub fn mode() -> ThemeMode {
    current().mode
}

pub fn colors() -> ThemeColors {
    current().colors
}

pub fn terminal_palette() -> TerminalPalette {
    current().terminal
}

pub fn bg_deepest() -> Color32 {
    colors().bg_deepest
}
pub fn bg_base() -> Color32 {
    colors().bg_base
}
pub fn bg_panel() -> Color32 {
    colors().bg_panel
}
pub fn bg_raised() -> Color32 {
    colors().bg_raised
}
pub fn bg_elevated() -> Color32 {
    colors().bg_elevated
}
pub fn border() -> Color32 {
    colors().border
}
pub fn border_soft() -> Color32 {
    colors().border_soft
}
pub fn gold() -> Color32 {
    colors().accent
}
pub fn gold_bright() -> Color32 {
    colors().accent_bright
}
pub fn gold_dim() -> Color32 {
    colors().accent_dim
}
pub fn on_accent() -> Color32 {
    colors().on_accent
}
pub fn text() -> Color32 {
    colors().text
}
pub fn text_muted() -> Color32 {
    colors().text_muted
}
pub fn ok() -> Color32 {
    colors().ok
}
pub fn warn() -> Color32 {
    colors().warn
}
pub fn err() -> Color32 {
    colors().err
}

pub fn card_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(bg_raised())
        .stroke(Stroke::new(1.0, border()))
        .corner_radius(10.0)
        .inner_margin(12.0)
}

pub fn apply(ctx: &egui::Context) {
    let theme = current();
    let c = theme.colors;
    let mut v = match theme.mode {
        ThemeMode::Dark => egui::Visuals::dark(),
        ThemeMode::Light => egui::Visuals::light(),
    };

    v.panel_fill = c.bg_panel;
    v.window_fill = c.bg_panel;
    v.extreme_bg_color = c.bg_base; // text edit backgrounds
    v.faint_bg_color = c.bg_raised;
    v.window_stroke = Stroke::new(1.0, c.border);
    v.override_text_color = Some(c.text);
    v.hyperlink_color = c.accent_bright;
    v.selection.bg_fill = c.accent_dim.gamma_multiply(0.55);
    v.selection.stroke = Stroke::new(1.0, c.accent);

    let r = CornerRadius::same(6);
    v.widgets.noninteractive.bg_fill = c.bg_panel;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, c.border);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, c.text_muted);
    v.widgets.noninteractive.corner_radius = r;

    v.widgets.inactive.bg_fill = c.bg_raised;
    v.widgets.inactive.weak_bg_fill = c.bg_raised;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, c.border);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, c.text);
    v.widgets.inactive.corner_radius = r;

    v.widgets.hovered.bg_fill = c.bg_elevated;
    v.widgets.hovered.weak_bg_fill = c.bg_elevated;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, c.accent_dim);
    v.widgets.hovered.fg_stroke = Stroke::new(1.5, c.accent_bright);
    v.widgets.hovered.corner_radius = r;

    v.widgets.active.bg_fill = c.accent_dim;
    v.widgets.active.weak_bg_fill = c.accent_dim;
    v.widgets.active.bg_stroke = Stroke::new(1.0, c.accent);
    v.widgets.active.fg_stroke = Stroke::new(1.5, c.on_accent);
    v.widgets.active.corner_radius = r;

    v.widgets.open = v.widgets.active;

    ctx.set_visuals(v);

    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(12.0, 6.0);
        s.spacing.interact_size.y = 26.0;
        s.text_styles = [
            (
                TextStyle::Heading,
                FontId::new(21.0, FontFamily::Proportional),
            ),
            (TextStyle::Body, FontId::new(13.5, FontFamily::Proportional)),
            (
                TextStyle::Button,
                FontId::new(13.0, FontFamily::Proportional),
            ),
            (
                TextStyle::Small,
                FontId::new(11.5, FontFamily::Proportional),
            ),
            (
                TextStyle::Monospace,
                FontId::new(14.0, FontFamily::Monospace),
            ),
        ]
        .into();
    });
}

/// Small all-caps section label in muted gold (sidebar headers etc).
pub fn section_label(ui: &mut egui::Ui, text: &str) {
    ui.label(
        egui::RichText::new(text.to_uppercase())
            .small()
            .strong()
            .color(gold_dim()),
    );
}

pub fn file_badge(name: &str) -> (&'static str, Color32) {
    let c = colors();
    let rgb = Color32::from_rgb;
    let badge = |r: u8, g: u8, b: u8| -> Color32 {
        match mode() {
            ThemeMode::Dark => rgb(r, g, b),
            ThemeMode::Light => {
                // Darken light-theme badges so they stay readable on paper.
                rgb((r as f32 * 0.62) as u8, (g as f32 * 0.62) as u8, (b as f32 * 0.62) as u8)
            }
        }
    };
    let lower = name.to_ascii_lowercase();
    match lower.rsplit('.').next().unwrap_or(&lower).as_ref() {
        "rs" => ("RS", badge(0xC7, 0x72, 0x35)),
        "toml" => ("T", c.accent),
        "md" => ("M", badge(0x73, 0xA7, 0xD8)),
        "json" => ("{}", c.accent_bright),
        "js" | "mjs" | "cjs" => ("JS", badge(0xDE, 0xC9, 0x5C)),
        "jsx" => ("JSX", badge(0xDE, 0xC9, 0x5C)),
        "ts" | "mts" | "cts" => ("TS", badge(0x50, 0x91, 0xC2)),
        "tsx" => ("TSX", badge(0x50, 0x91, 0xC2)),
        "py" => ("PY", badge(0x65, 0x99, 0xC6)),
        "kt" | "kts" => ("KT", badge(0xA8, 0x7F, 0xC4)),
        "java" => ("JV", badge(0xD7, 0x9A, 0x66)),
        "html" => ("<>", badge(0xE0, 0x80, 0x57)),
        "css" | "scss" => ("#", badge(0x78, 0xA8, 0xD8)),
        "yaml" | "yml" => ("Y", badge(0xC8, 0x75, 0x75)),
        "gitignore" => ("GH", badge(0xB4, 0xB4, 0xB4)),
        _ => ("•", c.text_muted),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_themes_have_full_terminal_palettes() {
        for theme in [Theme::dark(), Theme::light()] {
            assert_eq!(theme.terminal.ansi.len(), 16);
            assert_ne!(theme.terminal.foreground, theme.terminal.background);
            assert_ne!(theme.colors.bg_base, theme.colors.bg_panel);
        }
    }

    #[test]
    fn mode_round_trips_through_settings_text() {
        #[derive(Serialize, Deserialize, PartialEq, Debug)]
        struct Wrapper {
            theme: ThemeMode,
        }
        let dark = ThemeMode::Dark;
        let light = ThemeMode::Light;
        assert_eq!(dark.toggled(), light);
        assert_eq!(light.toggled(), dark);
        let text = toml::to_string(&Wrapper { theme: light }).unwrap();
        let parsed: Wrapper = toml::from_str(&text).unwrap();
        assert_eq!(parsed.theme, light);
    }

    #[test]
    fn switching_theme_updates_accessors() {
        set_mode(ThemeMode::Dark);
        let dark_bg = bg_base();
        set_mode(ThemeMode::Light);
        assert_ne!(bg_base(), dark_bg);
        assert_eq!(mode(), ThemeMode::Light);
        set_mode(ThemeMode::Dark);
    }
}
