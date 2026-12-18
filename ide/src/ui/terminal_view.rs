//! Terminal panel: tabs, pane tree, PTY screen rendering and keyboard input.

use crate::app::IdeApp;
use crate::terminal::{ColorSpec, PaneNode, Selection, SessionId, SplitDirection, TerminalSession};
use crate::theme::TerminalPalette;
use crate::theme;
use eframe::egui::text::LayoutJob;
use eframe::egui::{
    self, Align2, Color32, FontId, Key, Modifiers, PointerButton, Pos2, Rect, Sense, Stroke,
    StrokeKind, TextFormat,
};
use std::collections::HashMap;
use std::sync::atomic::Ordering;

pub fn show(app: &mut IdeApp, ui: &mut egui::Ui) {
    if app.terminal.tabs.is_empty() {
        let cwd = app.project_root.clone();
        let ctx = ui.ctx().clone();
        app.terminal.new_tab(&cwd, &ctx);
    }

    let titles: Vec<(String, bool, bool)> = app
        .terminal
        .tabs
        .iter()
        .map(|tab| {
            let mut leaves = Vec::new();
            tab.root.collect_leaves(&mut leaves);
            let alive = leaves
                .iter()
                .any(|id| app.terminal.sessions.get(id).is_some_and(|s| s.alive.load(Ordering::SeqCst)));
            let title = if leaves.len() == 1 {
                app.terminal
                    .sessions
                    .get(&leaves[0])
                    .map(|session| session.title())
                    .unwrap_or_else(|| tab.title.clone())
            } else {
                tab.title.clone()
            };
            (title, alive, leaves.is_empty())
        })
        .collect();

    let mut switch_tab: Option<usize> = None;
    let mut new_tab = false;
    let mut split: Option<SplitDirection> = None;
    let mut close_pane = false;
    let mut clear = false;
    let mut copy = false;
    let mut paste = false;

    ui.horizontal(|ui| {
        egui::ScrollArea::horizontal()
            .id_salt("terminal_tabs")
            .max_width(ui.available_width() * 0.55)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for (index, (title, alive, empty)) in titles.iter().enumerate() {
                    let active = index == app.terminal.active_tab;
                    let color = if active {
                        theme::gold_bright()
                    } else {
                        theme::text_muted()
                    };
                    let marker = if *alive { "" } else { " (exited)" };
                    let label = format!("{title}{marker}");
                    let response = ui.add(
                        egui::Button::new(egui::RichText::new(label).small().color(color))
                            .fill(if active {
                                theme::bg_raised()
                            } else {
                                Color32::TRANSPARENT
                            })
                            .stroke(if active {
                                Stroke::new(1.0, theme::border())
                            } else {
                                Stroke::new(0.0, Color32::TRANSPARENT)
                            }),
                    );
                    if response.clicked() {
                        switch_tab = Some(index);
                    }
                    if *empty {
                        switch_tab = Some(index);
                    }
                }
            });
        if ui
            .small_button("+")
            .on_hover_text("New terminal tab")
            .clicked()
        {
            new_tab = true;
        }
        ui.separator();
        if ui
            .small_button("Split right")
            .on_hover_text("Split the focused pane side by side")
            .clicked()
        {
            split = Some(SplitDirection::Horizontal);
        }
        if ui
            .small_button("Split down")
            .on_hover_text("Split the focused pane top and bottom")
            .clicked()
        {
            split = Some(SplitDirection::Vertical);
        }
        if ui
            .small_button("Close pane")
            .on_hover_text("Close the focused terminal pane")
            .clicked()
        {
            close_pane = true;
        }
        ui.separator();
        if ui.small_button("Copy").on_hover_text("Copy selection (Ctrl+Shift+C)").clicked() {
            copy = true;
        }
        if ui.small_button("Paste").on_hover_text("Paste (Ctrl+Shift+V)").clicked() {
            paste = true;
        }
        if ui
            .small_button("Clear")
            .on_hover_text("Clear the focused terminal screen and scrollback")
            .clicked()
        {
            clear = true;
        }
        if let Some(session) = app.terminal.focused() {
            if !session.alive.load(Ordering::SeqCst) {
                ui.label(
                    egui::RichText::new("process exited")
                        .small()
                        .color(theme::warn()),
                );
            }
        }
    });
    ui.separator();

    if let Some(index) = switch_tab {
        app.terminal.active_tab = index;
        if let Some(tab) = app.terminal.tabs.get(index) {
            let mut leaves = Vec::new();
            tab.root.collect_leaves(&mut leaves);
            if let Some(first) = leaves.first() {
                app.terminal.focused_session = Some(*first);
            }
        }
    }
    if new_tab {
        let cwd = app.project_root.clone();
        let ctx = ui.ctx().clone();
        app.terminal.new_tab(&cwd, &ctx);
    }
    if let Some(direction) = split {
        let cwd = app.project_root.clone();
        let ctx = ui.ctx().clone();
        app.terminal.split_focused(direction, &cwd, &ctx);
    }
    if close_pane {
        app.terminal.close_focused();
    }
    if clear {
        if let Some(id) = app.terminal.focused_session {
            if let Some(session) = app.terminal.sessions.get_mut(&id) {
                if let Ok(mut emu) = session.emulator.lock() {
                    emu.clear_screen();
                    emu.clear_scrollback();
                    emu.title.clear();
                }
                session.scroll_offset = 0;
            }
        }
    }
    if copy {
        if let Some(session) = app.terminal.focused() {
            copy_selection(ui.ctx(), session);
        }
    }
    if paste {
        if let Some(session) = app.terminal.focused() {
            paste_clipboard(session);
        }
    }

    if app.terminal.tabs.is_empty() {
        ui.centered_and_justified(|ui| {
            ui.label(
                egui::RichText::new("No terminal open. Use + to start one.")
                    .color(theme::text_muted()),
            );
        });
        return;
    }

    let available = ui.available_rect_before_wrap();
    if available.height() < 40.0 || available.width() < 40.0 {
        return;
    }
    let area = Rect::from_min_size(
        available.min,
        egui::vec2(
            available.width(),
            (available.height() - 2.0).max(40.0),
        ),
    );

    let palette = theme::terminal_palette();
    let font_size = app.settings.editor.font_size.clamp(9.0, 28.0);
    let mut focus_request: Option<SessionId> = None;
    let mut close_request: Option<SessionId> = None;

    {
        let active_tab = app.terminal.active_tab.min(app.terminal.tabs.len() - 1);
        let focused = app.terminal.focused_session;
        let sessions = &mut app.terminal.sessions;
        let root = &mut app.terminal.tabs[active_tab].root;
        render_node(
            ui,
            root,
            sessions,
            area,
            focused,
            palette,
            font_size,
            &mut focus_request,
            &mut close_request,
        );
    }

    if let Some(id) = focus_request {
        app.terminal.focused_session = Some(id);
    }
    if let Some(id) = close_request {
        app.terminal.close_session(id);
    }
}

#[allow(clippy::too_many_arguments)]
fn render_node(
    ui: &mut egui::Ui,
    node: &mut PaneNode,
    sessions: &mut HashMap<SessionId, TerminalSession>,
    rect: Rect,
    focused: Option<SessionId>,
    palette: TerminalPalette,
    font_size: f32,
    focus_request: &mut Option<SessionId>,
    close_request: &mut Option<SessionId>,
) {
    if rect.width() < 8.0 || rect.height() < 8.0 {
        return;
    }
    match node {
        PaneNode::Leaf { id } => {
            let session_id = *id;
            if let Some(session) = sessions.get_mut(&session_id) {
                render_leaf(
                    ui,
                    session,
                    rect,
                    focused == Some(session_id),
                    palette,
                    font_size,
                    focus_request,
                    close_request,
                );
            } else {
                ui.painter_at(rect)
                    .rect_filled(rect, 0.0, palette.background);
                ui.painter_at(rect).text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    "Terminal session ended",
                    FontId::proportional(12.0),
                    theme::text_muted(),
                );
            }
        }
        PaneNode::Split {
            direction,
            ratio,
            children,
        } => {
            let divider = 6.0;
            let r = ratio.clamp(0.05, 0.95);
            let (a_rect, divider_rect, b_rect) = match *direction {
                SplitDirection::Horizontal => {
                    let total = (rect.width() - divider).max(0.0);
                    let aw = total * r;
                    let a = Rect::from_min_size(rect.min, egui::vec2(aw, rect.height()));
                    let d = Rect::from_min_size(
                        egui::pos2(a.max.x, rect.min.y),
                        egui::vec2(divider, rect.height()),
                    );
                    let b = Rect::from_min_size(
                        egui::pos2(d.max.x, rect.min.y),
                        egui::vec2((rect.width() - aw - divider).max(0.0), rect.height()),
                    );
                    (a, d, b)
                }
                SplitDirection::Vertical => {
                    let total = (rect.height() - divider).max(0.0);
                    let ah = total * r;
                    let a = Rect::from_min_size(rect.min, egui::vec2(rect.width(), ah));
                    let d = Rect::from_min_size(
                        egui::pos2(rect.min.x, a.max.y),
                        egui::vec2(rect.width(), divider),
                    );
                    let b = Rect::from_min_size(
                        egui::pos2(rect.min.x, d.max.y),
                        egui::vec2(rect.width(), (rect.height() - ah - divider).max(0.0)),
                    );
                    (a, d, b)
                }
            };

            render_node(
                ui,
                &mut children[0],
                sessions,
                a_rect,
                focused,
                palette,
                font_size,
                focus_request,
                close_request,
            );
            render_node(
                ui,
                &mut children[1],
                sessions,
                b_rect,
                focused,
                palette,
                font_size,
                focus_request,
                close_request,
            );

            let divider_id = ui.scope_id().with((
                "terminal-divider",
                divider_rect.min.x.round() as i32,
                divider_rect.min.y.round() as i32,
            ));
            let response = ui.interact(divider_rect, divider_id, Sense::click_and_drag());
            let painter = ui.painter_at(divider_rect);
            let color = if response.hovered() || response.dragged() {
                theme::gold_bright()
            } else {
                theme::border()
            };
            painter.rect_filled(divider_rect, 0.0, color);
            match *direction {
                SplitDirection::Horizontal => {
                    if response.hovered() || response.dragged() {
                        ui.ctx()
                            .set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                    }
                }
                SplitDirection::Vertical => {
                    if response.hovered() || response.dragged() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
                    }
                }
            }
            if response.dragged() {
                let delta = ui.input(|i| i.pointer.delta());
                let span = match *direction {
                    SplitDirection::Horizontal => (rect.width() - divider).max(1.0),
                    SplitDirection::Vertical => (rect.height() - divider).max(1.0),
                };
                let change = match *direction {
                    SplitDirection::Horizontal => delta.x,
                    SplitDirection::Vertical => delta.y,
                };
                *ratio = (*ratio + change / span).clamp(0.05, 0.95);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_leaf(
    ui: &mut egui::Ui,
    session: &mut TerminalSession,
    rect: Rect,
    focused: bool,
    palette: TerminalPalette,
    font_size: f32,
    focus_request: &mut Option<SessionId>,
    close_request: &mut Option<SessionId>,
) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, palette.background);

    let header_h = 18.0_f32.min(rect.height());
    let header = Rect::from_min_size(rect.min, egui::vec2(rect.width(), header_h));
    painter.rect_filled(header, 0.0, theme::bg_raised());
    let title = session.title();
    let title_color = if focused {
        theme::gold_bright()
    } else {
        theme::text_muted()
    };
    let title_galley =
        ui.painter()
            .layout_no_wrap(title, FontId::proportional(11.0), title_color);
    painter.galley(
        egui::pos2(header.min.x + 6.0, header.center().y - title_galley.size().y / 2.0),
        title_galley,
        title_color,
    );

    let close_rect = Rect::from_min_size(
        egui::pos2(header.max.x - header_h, header.min.y),
        egui::vec2(header_h, header_h),
    );
    let close_response = ui.interact(
        close_rect,
        ui.scope_id().with(("terminal-close", session.id)),
        Sense::click(),
    );
    ui.painter_at(close_rect).text(
        close_rect.center(),
        Align2::CENTER_CENTER,
        "×",
        FontId::proportional(13.0),
        if close_response.hovered() {
            theme::err()
        } else {
            theme::text_muted()
        },
    );
    if close_response.clicked() {
        *close_request = Some(session.id);
    }

    let body = Rect::from_min_size(
        egui::pos2(rect.min.x, header.max.y),
        egui::vec2(rect.width(), (rect.height() - header_h).max(1.0)),
    );
    let response = ui.interact(
        body,
        ui.scope_id().with(("terminal-body", session.id)),
        Sense::click_and_drag(),
    );
    if response.clicked() || response.drag_started() {
        *focus_request = Some(session.id);
        response.request_focus();
    }

    let font_id = FontId::monospace(font_size);
    let probe = ui
        .painter()
        .layout_no_wrap("M".to_string(), font_id.clone(), palette.foreground);
    let cell_w = probe.size().x.max(4.0);
    let cell_h = (probe.size().y * 1.18).max(8.0);
    let cols = (((body.width() - 4.0) / cell_w).floor() as i64).max(2) as usize;
    let rows = (((body.height() - 2.0) / cell_h).floor() as i64).max(1) as usize;
    session.resize(cols, rows);

    if response.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll.abs() > 0.05 {
            let lines = (scroll / cell_h).round() as i32;
            let delta = if lines == 0 {
                if scroll > 0.0 {
                    1
                } else {
                    -1
                }
            } else {
                lines
            };
            let max_offset = session
                .emulator
                .lock()
                .map(|emu| emu.scrollback.len())
                .unwrap_or(0);
            session.scroll_offset =
                ((session.scroll_offset as i32 + delta).clamp(0, max_offset as i32)) as usize;
        }
    }

    if response.has_focus() {
        let events = ui.input(|i| i.events.clone());
        for event in events {
            match event {
                egui::Event::Text(text) => {
                    if !text.is_empty() {
                        session.write_input(text.as_bytes());
                        session.scroll_offset = 0;
                    }
                }
                egui::Event::Paste(text) => {
                    session.write_input(text.as_bytes());
                    session.scroll_offset = 0;
                }
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    if handle_key(ui.ctx(), session, key, modifiers, rows) {
                        session.scroll_offset = 0;
                    }
                }
                _ => {}
            }
        }
    }

    // Mouse selection.
    if response.drag_started_by(PointerButton::Primary)
        || response.dragged_by(PointerButton::Primary)
    {
        if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
            let rel = pos - body.min;
            let col = ((rel.x / cell_w).floor().max(0.0) as usize).min(cols.saturating_sub(1));
            let row = ((rel.y / cell_h).floor().max(0.0) as usize).min(rows.saturating_sub(1));
            if let Ok(emu) = session.emulator.lock() {
                let first_abs = emu.scrollback.len().saturating_sub(session.scroll_offset);
                let abs = (first_abs + row).min(emu.total_lines().saturating_sub(1));
                if response.drag_started_by(PointerButton::Primary) {
                    session.selection = Some(Selection {
                        anchor: (abs, col),
                        cursor: (abs, col),
                    });
                } else if let Some(selection) = session.selection.as_mut() {
                    selection.cursor = (abs, col);
                }
            }
        }
    }

    let Ok(emu) = session.emulator.lock() else {
        return;
    };
    let scroll_offset = session.scroll_offset.min(emu.scrollback.len());
    let first_abs = emu.scrollback.len() - scroll_offset;
    let selection_range = session.selection.map(|selection| selection.ordered());
    let base_bg = palette.background;
    let body_painter = ui.painter_at(body);

    for row in 0..rows {
        let abs = first_abs + row;
        let line = emu.abs_line(abs);
        let y = body.min.y + row as f32 * cell_h;
        for col in 0..cols {
            let cell = line
                .and_then(|line| line.get(col))
                .copied()
                .unwrap_or_default();
            let mut fg = resolve_color(cell.fg, palette, palette.foreground);
            let mut bg = resolve_color(cell.bg, palette, palette.background);
            if cell.inverse {
                std::mem::swap(&mut fg, &mut bg);
            }
            if let Some((start, end)) = selection_range {
                if (abs, col) >= start && (abs, col) <= end {
                    bg = palette.selection;
                }
            }
            if bg != base_bg {
                body_painter.rect_filled(
                    Rect::from_min_size(
                        egui::pos2(body.min.x + col as f32 * cell_w, y),
                        egui::vec2(cell_w + 0.5, cell_h),
                    ),
                    0.0,
                    bg,
                );
            }
        }
        if let Some(line) = line {
            let mut job = LayoutJob::default();
            job.wrap.max_width = f32::INFINITY;
            let mut run = String::new();
            let mut run_color = palette.foreground;
            for col in 0..cols {
                let cell = line
                    .get(col)
                    .copied()
                    .unwrap_or_default();
                let mut fg = resolve_color(cell.fg, palette, palette.foreground);
                let mut bg = resolve_color(cell.bg, palette, palette.background);
                if cell.inverse {
                    std::mem::swap(&mut fg, &mut bg);
                }
                let _ = bg;
                if fg != run_color {
                    append_run(&mut job, &mut run, run_color, &font_id);
                    run_color = fg;
                }
                let ch = if cell.ch.is_control() {
                    ' '
                } else {
                    cell.ch
                };
                run.push(ch);
            }
            append_run(&mut job, &mut run, run_color, &font_id);
            if !job.text.is_empty() {
                let galley = ui.painter().layout_job(job);
                let offset = ((cell_h - galley.size().y) * 0.5).max(0.0);
                body_painter.galley(
                    egui::pos2(body.min.x, y + offset),
                    galley,
                    palette.foreground,
                );
            }
        }
    }

    if emu.cursor_visible && scroll_offset == 0 && emu.cursor_row < rows && emu.cursor_col < cols {
        let cursor_rect = Rect::from_min_size(
            egui::pos2(
                body.min.x + emu.cursor_col as f32 * cell_w,
                body.min.y + emu.cursor_row as f32 * cell_h,
            ),
            egui::vec2(cell_w, cell_h),
        );
        if response.has_focus() {
            body_painter.rect_filled(cursor_rect, 0.0, palette.cursor.gamma_multiply(0.8));
        } else {
            body_painter.rect_stroke(
                cursor_rect,
                0.0,
                Stroke::new(1.5, palette.cursor),
                StrokeKind::Inside,
            );
        }
    }

    if focused {
        painter.rect_stroke(
            rect,
            0.0,
            Stroke::new(1.0, theme::gold()),
            StrokeKind::Inside,
        );
    }
}

fn append_run(job: &mut LayoutJob, run: &mut String, color: Color32, font_id: &FontId) {
    if run.is_empty() {
        return;
    }
    job.append(
        run,
        0.0,
        TextFormat {
            font_id: font_id.clone(),
            color,
            ..Default::default()
        },
    );
    run.clear();
}

fn resolve_color(spec: ColorSpec, palette: TerminalPalette, default: Color32) -> Color32 {
    match spec {
        ColorSpec::Default => default,
        ColorSpec::Indexed(index) => indexed_color(index, palette),
        ColorSpec::Rgb(r, g, b) => Color32::from_rgb(r, g, b),
    }
}

fn indexed_color(index: u8, palette: TerminalPalette) -> Color32 {
    if (index as usize) < 16 {
        palette.ansi[index as usize]
    } else if index < 232 {
        let i = index - 16;
        let r = i / 36;
        let g = (i / 6) % 6;
        let b = i % 6;
        let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
        Color32::from_rgb(level(r), level(g), level(b))
    } else {
        let v = 8 + (index - 232) * 10;
        Color32::from_rgb(v, v, v)
    }
}

fn handle_key(
    ctx: &egui::Context,
    session: &TerminalSession,
    key: Key,
    modifiers: Modifiers,
    rows: usize,
) -> bool {
    if modifiers.command && modifiers.shift {
        match key {
            Key::C => {
                copy_selection(ctx, session);
                return false;
            }
            Key::V => {
                paste_clipboard(session);
                return true;
            }
            _ => {}
        }
    }
    if modifiers.shift {
        match key {
            Key::PageUp => {
                let max_offset = session
                    .emulator
                    .lock()
                    .map(|emu| emu.scrollback.len())
                    .unwrap_or(0);
                // Scroll the view; handled by the caller via scroll_offset is not
                // possible from &TerminalSession, so use Up/Down keys.
                let _ = (max_offset, rows);
                return false;
            }
            _ => {}
        }
    }
    let sequence: Option<&[u8]> = match key {
        Key::Enter => Some(b"\r"),
        Key::Backspace => Some(b"\x7f"),
        Key::Tab => Some(b"\t"),
        Key::Escape => Some(b"\x1b"),
        Key::Delete => Some(b"\x1b[3~"),
        Key::Insert => Some(b"\x1b[2~"),
        Key::ArrowUp => Some(b"\x1b[A"),
        Key::ArrowDown => Some(b"\x1b[B"),
        Key::ArrowRight => Some(b"\x1b[C"),
        Key::ArrowLeft => Some(b"\x1b[D"),
        Key::Home => Some(b"\x1b[H"),
        Key::End => Some(b"\x1b[F"),
        Key::PageUp => Some(b"\x1b[5~"),
        Key::PageDown => Some(b"\x1b[6~"),
        Key::F1 => Some(b"\x1bOP"),
        Key::F2 => Some(b"\x1bOQ"),
        Key::F3 => Some(b"\x1bOR"),
        Key::F4 => Some(b"\x1bOS"),
        _ => None,
    };
    if let Some(sequence) = sequence {
        if modifiers.ctrl && !modifiers.alt && matches!(key, Key::ArrowLeft | Key::ArrowRight) {
            // word movement
            let sequence: &[u8] = if key == Key::ArrowLeft {
                b"\x1b[1;5D"
            } else {
                b"\x1b[1;5C"
            };
            session.write_input(sequence);
            return true;
        }
        session.write_input(sequence);
        return true;
    }
    if modifiers.ctrl && !modifiers.alt {
        if let Some(byte) = ctrl_byte(key) {
            session.write_input(&[byte]);
            return true;
        }
    }
    false
}

fn ctrl_byte(key: Key) -> Option<u8> {
    Some(match key {
        Key::A => 0x01,
        Key::B => 0x02,
        Key::C => 0x03,
        Key::D => 0x04,
        Key::E => 0x05,
        Key::F => 0x06,
        Key::G => 0x07,
        Key::H => 0x08,
        Key::I => 0x09,
        Key::J => 0x0a,
        Key::K => 0x0b,
        Key::L => 0x0c,
        Key::M => 0x0d,
        Key::N => 0x0e,
        Key::O => 0x0f,
        Key::P => 0x10,
        Key::Q => 0x11,
        Key::R => 0x12,
        Key::S => 0x13,
        Key::T => 0x14,
        Key::U => 0x15,
        Key::V => 0x16,
        Key::W => 0x17,
        Key::X => 0x18,
        Key::Y => 0x19,
        Key::Z => 0x1a,
        Key::Space => 0x00,
        _ => return None,
    })
}

fn copy_selection(ctx: &egui::Context, session: &TerminalSession) {
    let Some(selection) = session.selection else {
        return;
    };
    let (start, end) = selection.ordered();
    if let Ok(emu) = session.emulator.lock() {
        let text = emu.text_between(start, end);
        if !text.is_empty() {
            ctx.copy_text(text);
        }
    }
}

fn paste_clipboard(session: &TerminalSession) {
    if let Ok(mut clipboard) = arboard::Clipboard::new() {
        if let Ok(text) = clipboard.get_text() {
            session.write_input(text.as_bytes());
        }
    }
}

#[allow(dead_code)]
fn _pos2_used(_p: Pos2) {}
