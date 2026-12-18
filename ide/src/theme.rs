//! Cinema Noir Gold: deep blacks, gold accents, bold typography.
#![allow(dead_code)]

use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle};

pub const BG_DEEPEST: Color32 = Color32::from_rgb(0x07, 0x07, 0x09); // activity bar, title bar, status bar
pub const BG_BASE: Color32 = Color32::from_rgb(0x0D, 0x0D, 0x10); // editor
pub const BG_PANEL: Color32 = Color32::from_rgb(0x12, 0x12, 0x16); // sidebar, bottom panel
pub const BG_RAISED: Color32 = Color32::from_rgb(0x1C, 0x1C, 0x22); // cards, inputs
pub const BG_ELEVATED: Color32 = Color32::from_rgb(0x24, 0x24, 0x2C); // hover, selection
pub const BORDER: Color32 = Color32::from_rgb(0x2B, 0x2B, 0x34);
pub const BORDER_SOFT: Color32 = Color32::from_rgb(0x1F, 0x1F, 0x26);

pub const GOLD: Color32 = Color32::from_rgb(0xD4, 0xAF, 0x37);
pub const GOLD_BRIGHT: Color32 = Color32::from_rgb(0xF2, 0xCF, 0x5C);
pub const GOLD_DIM: Color32 = Color32::from_rgb(0x8A, 0x71, 0x24);

pub const TEXT: Color32 = Color32::from_rgb(0xE8, 0xE4, 0xD8);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0x8C, 0x88, 0x7E);

pub const OK: Color32 = Color32::from_rgb(0x6F, 0xBF, 0x73);
pub const WARN: Color32 = Color32::from_rgb(0xE5, 0xA0, 0x3B);
pub const ERR: Color32 = Color32::from_rgb(0xE0, 0x5A, 0x4F);

pub fn card_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(BG_RAISED)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(10.0)
        .inner_margin(12.0)
}

pub fn apply(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();

    v.panel_fill = BG_PANEL;
    v.window_fill = BG_PANEL;
    v.extreme_bg_color = BG_BASE; // text edit backgrounds
    v.faint_bg_color = BG_RAISED;
    v.window_stroke = Stroke::new(1.0, BORDER);
    v.override_text_color = Some(TEXT);
    v.hyperlink_color = GOLD_BRIGHT;
    v.selection.bg_fill = GOLD_DIM.gamma_multiply(0.55);
    v.selection.stroke = Stroke::new(1.0, GOLD);

    let r = CornerRadius::same(6);
    v.widgets.noninteractive.bg_fill = BG_PANEL;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_MUTED);
    v.widgets.noninteractive.corner_radius = r;

    v.widgets.inactive.bg_fill = BG_RAISED;
    v.widgets.inactive.weak_bg_fill = BG_RAISED;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.inactive.corner_radius = r;

    v.widgets.hovered.bg_fill = BG_ELEVATED;
    v.widgets.hovered.weak_bg_fill = BG_ELEVATED;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, GOLD_DIM);
    v.widgets.hovered.fg_stroke = Stroke::new(1.5, GOLD_BRIGHT);
    v.widgets.hovered.corner_radius = r;

    v.widgets.active.bg_fill = GOLD_DIM;
    v.widgets.active.weak_bg_fill = GOLD_DIM;
    v.widgets.active.bg_stroke = Stroke::new(1.0, GOLD);
    v.widgets.active.fg_stroke = Stroke::new(1.5, Color32::BLACK);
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
            .color(GOLD_DIM),
    );
}

pub fn file_badge(name: &str) -> (&'static str, Color32) {
    let lower = name.to_ascii_lowercase();
    match lower.rsplit('.').next().unwrap_or(&lower).as_ref() {
        "rs" => ("RS", Color32::from_rgb(0xC7, 0x72, 0x35)),
        "toml" => ("T", GOLD),
        "md" => ("M", Color32::from_rgb(0x73, 0xA7, 0xD8)),
        "json" => ("{}", GOLD_BRIGHT),
        "js" | "mjs" | "cjs" => ("JS", Color32::from_rgb(0xDE, 0xC9, 0x5C)),
        "jsx" => ("JSX", Color32::from_rgb(0xDE, 0xC9, 0x5C)),
        "ts" | "mts" | "cts" => ("TS", Color32::from_rgb(0x50, 0x91, 0xC2)),
        "tsx" => ("TSX", Color32::from_rgb(0x50, 0x91, 0xC2)),
        "py" => ("PY", Color32::from_rgb(0x65, 0x99, 0xC6)),
        "kt" | "kts" => ("KT", Color32::from_rgb(0xA8, 0x7F, 0xC4)),
        "java" => ("JV", Color32::from_rgb(0xD7, 0x9A, 0x66)),
        "html" => ("<>", Color32::from_rgb(0xE0, 0x80, 0x57)),
        "css" | "scss" => ("#", Color32::from_rgb(0x78, 0xA8, 0xD8)),
        "yaml" | "yml" => ("Y", Color32::from_rgb(0xC8, 0x75, 0x75)),
        "gitignore" => ("GH", Color32::from_rgb(0xB4, 0xB4, 0xB4)),
        _ => ("•", TEXT_MUTED),
    }
}
