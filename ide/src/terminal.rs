//! PTY-backed terminal emulator and pane tree.
//!
//! `portable-pty` gives each terminal leaf its own PTY and shell process.
//! `vte` parses the escape stream into a screen grid with scrollback. The
//! terminal is themed from the active [`crate::theme::Theme`] terminal palette.

use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use eframe::egui;
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};

pub const SCROLLBACK_LIMIT: usize = 4000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ColorSpec {
    Default,
    Indexed(u8),
    Rgb(u8, u8, u8),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Cell {
    pub ch: char,
    pub fg: ColorSpec,
    pub bg: ColorSpec,
    pub bold: bool,
    pub underline: bool,
    pub italic: bool,
    pub inverse: bool,
}

impl Default for Cell {
    fn default() -> Self {
        Cell {
            ch: ' ',
            fg: ColorSpec::Default,
            bg: ColorSpec::Default,
            bold: false,
            underline: false,
            italic: false,
            inverse: false,
        }
    }
}

fn blank_row(cols: usize) -> Vec<Cell> {
    vec![Cell::default(); cols.max(1)]
}

/// Screen grid and scrollback.
pub struct Emulator {
    pub cols: usize,
    pub rows: usize,
    screen: Vec<Vec<Cell>>,
    pub scrollback: VecDeque<Vec<Cell>>,
    pub cursor_row: usize,
    pub cursor_col: usize,
    pub cursor_visible: bool,
    saved_cursor: (usize, usize),
    scroll_top: usize,
    scroll_bottom: usize,
    fg: ColorSpec,
    bg: ColorSpec,
    bold: bool,
    italic: bool,
    underline: bool,
    inverse: bool,
    main_screen: Option<(Vec<Vec<Cell>>, usize, usize)>,
    pub title: String,
    pub bell_count: u64,
}

impl Emulator {
    pub fn new(cols: usize, rows: usize) -> Self {
        let cols = cols.max(2);
        let rows = rows.max(1);
        Emulator {
            cols,
            rows,
            screen: vec![blank_row(cols); rows],
            scrollback: VecDeque::new(),
            cursor_row: 0,
            cursor_col: 0,
            cursor_visible: true,
            saved_cursor: (0, 0),
            scroll_top: 0,
            scroll_bottom: rows - 1,
            fg: ColorSpec::Default,
            bg: ColorSpec::Default,
            bold: false,
            italic: false,
            underline: false,
            inverse: false,
            main_screen: None,
            title: String::new(),
            bell_count: 0,
        }
    }

    pub fn total_lines(&self) -> usize {
        self.scrollback.len() + self.screen.len()
    }

    pub fn abs_line(&self, abs: usize) -> Option<&Vec<Cell>> {
        if abs < self.scrollback.len() {
            self.scrollback.get(abs)
        } else {
            self.screen.get(abs - self.scrollback.len())
        }
    }

    fn push_scrollback(&mut self, line: Vec<Cell>) {
        self.scrollback.push_back(line);
        while self.scrollback.len() > SCROLLBACK_LIMIT {
            self.scrollback.pop_front();
        }
    }

    pub fn resize(&mut self, new_cols: usize, new_rows: usize) {
        let new_cols = new_cols.max(2);
        let new_rows = new_rows.max(1);
        if new_cols != self.cols {
            for line in self.screen.iter_mut().chain(self.scrollback.iter_mut()) {
                line.resize(new_cols, Cell::default());
            }
            self.cols = new_cols;
        }
        if new_rows != self.rows {
            if new_rows < self.rows {
                let remove = self.rows - new_rows;
                for _ in 0..remove {
                    if !self.screen.is_empty() {
                        let line = self.screen.remove(0);
                        self.push_scrollback(line);
                    }
                }
                self.cursor_row = self.cursor_row.saturating_sub(remove);
            } else {
                let add = new_rows - self.rows;
                for _ in 0..add {
                    self.screen.push(blank_row(self.cols));
                }
            }
            self.rows = new_rows;
        }
        while self.screen.len() < self.rows {
            self.screen.push(blank_row(self.cols));
        }
        while self.screen.len() > self.rows {
            self.screen.pop();
        }
        self.cursor_row = self.cursor_row.min(self.rows - 1);
        self.cursor_col = self.cursor_col.min(self.cols - 1);
        self.scroll_top = 0;
        self.scroll_bottom = self.rows - 1;
    }

    pub fn clear_screen(&mut self) {
        self.screen = vec![blank_row(self.cols); self.rows];
        self.cursor_row = 0;
        self.cursor_col = 0;
    }

    pub fn clear_scrollback(&mut self) {
        self.scrollback.clear();
    }

    /// Text between two absolute line/column positions (inclusive end column).
    pub fn text_between(&self, start: (usize, usize), end: (usize, usize)) -> String {
        let total = self.total_lines();
        if total == 0 {
            return String::new();
        }
        let mut a = start;
        let mut b = end;
        if a > b {
            std::mem::swap(&mut a, &mut b);
        }
        let mut out = String::new();
        for line_idx in a.0..=b.0.min(total - 1) {
            let Some(line) = self.abs_line(line_idx) else {
                continue;
            };
            let from = if line_idx == a.0 { a.1 } else { 0 };
            let to = if line_idx == b.0 {
                b.1.min(line.len().saturating_sub(1))
            } else {
                line.len().saturating_sub(1)
            };
            if from > to {
                continue;
            }
            let mut text = String::new();
            for cell in &line[from..=to] {
                text.push(cell.ch);
            }
            out.push_str(text.trim_end());
            if line_idx != b.0.min(total - 1) {
                out.push('\n');
            }
        }
        out
    }

    fn reset_attrs(&mut self) {
        self.fg = ColorSpec::Default;
        self.bg = ColorSpec::Default;
        self.bold = false;
        self.italic = false;
        self.underline = false;
        self.inverse = false;
    }

    fn line_feed(&mut self) {
        if self.cursor_row == self.scroll_bottom {
            self.scroll_up_region(1);
        } else if self.cursor_row + 1 < self.rows {
            self.cursor_row += 1;
        }
    }

    fn reverse_index(&mut self) {
        if self.cursor_row == self.scroll_top {
            self.scroll_down_region(1);
        } else if self.cursor_row > 0 {
            self.cursor_row -= 1;
        }
    }

    fn scroll_up_region(&mut self, n: usize) {
        let top = self.scroll_top.min(self.rows - 1);
        let bottom = self.scroll_bottom.min(self.rows - 1);
        if top > bottom {
            return;
        }
        for _ in 0..n.max(1) {
            let line = self.screen.remove(top);
            if top == 0 && bottom == self.rows - 1 {
                self.push_scrollback(line);
            }
            self.screen.insert(bottom, blank_row(self.cols));
        }
    }

    fn scroll_down_region(&mut self, n: usize) {
        let top = self.scroll_top.min(self.rows - 1);
        let bottom = self.scroll_bottom.min(self.rows - 1);
        if top > bottom {
            return;
        }
        for _ in 0..n.max(1) {
            let mut line = self.screen.remove(bottom);
            line.iter_mut().for_each(|cell| *cell = Cell::default());
            self.screen.insert(top, line);
        }
    }

    fn erase_display(&mut self, mode: u16) {
        match mode {
            0 => {
                for col in self.cursor_col..self.cols {
                    self.screen[self.cursor_row][col] = Cell::default();
                }
                for row in self.cursor_row + 1..self.rows {
                    self.screen[row] = blank_row(self.cols);
                }
            }
            1 => {
                for row in 0..self.cursor_row {
                    self.screen[row] = blank_row(self.cols);
                }
                for col in 0..=self.cursor_col.min(self.cols - 1) {
                    self.screen[self.cursor_row][col] = Cell::default();
                }
            }
            2 | 3 => {
                self.screen = vec![blank_row(self.cols); self.rows];
                if mode == 3 {
                    self.scrollback.clear();
                }
            }
            _ => {}
        }
    }

    fn erase_line(&mut self, mode: u16) {
        match mode {
            0 => {
                for col in self.cursor_col..self.cols {
                    self.screen[self.cursor_row][col] = Cell::default();
                }
            }
            1 => {
                for col in 0..=self.cursor_col.min(self.cols - 1) {
                    self.screen[self.cursor_row][col] = Cell::default();
                }
            }
            2 => {
                self.screen[self.cursor_row] = blank_row(self.cols);
            }
            _ => {}
        }
    }

    fn sgr(&mut self, flat: &[&[u16]]) {
        if flat.is_empty() {
            self.reset_attrs();
            return;
        }
        let mut i = 0;
        while i < flat.len() {
            let slice = flat[i];
            if slice.is_empty() {
                i += 1;
                continue;
            }
            let code = slice[0];
            match code {
                0 => self.reset_attrs(),
                1 => self.bold = true,
                2 => {}
                3 => self.italic = true,
                4 => self.underline = true,
                7 => self.inverse = true,
                21 | 22 => self.bold = false,
                23 => self.italic = false,
                24 => self.underline = false,
                27 => self.inverse = false,
                30..=37 => self.fg = ColorSpec::Indexed((code - 30) as u8),
                39 => self.fg = ColorSpec::Default,
                40..=47 => self.bg = ColorSpec::Indexed((code - 40) as u8),
                49 => self.bg = ColorSpec::Default,
                90..=97 => self.fg = ColorSpec::Indexed((code - 90 + 8) as u8),
                100..=107 => self.bg = ColorSpec::Indexed((code - 100 + 8) as u8),
                38 | 48 => {
                    let (spec, consumed) = parse_extended_color(slice, flat, i);
                    if let Some(spec) = spec {
                        if code == 38 {
                            self.fg = spec;
                        } else {
                            self.bg = spec;
                        }
                        i += consumed;
                    }
                }
                _ => {}
            }
            i += 1;
        }
    }
}

fn parse_extended_color(
    slice: &[u16],
    flat: &[&[u16]],
    index: usize,
) -> (Option<ColorSpec>, usize) {
    // Colon form: 38:5:n or 38:2:r:g:b in one parameter slice.
    if slice.len() >= 3 {
        let mode = slice[1];
        if mode == 5 {
            return (Some(ColorSpec::Indexed(slice[2] as u8)), 0);
        }
        if mode == 2 && slice.len() >= 5 {
            return (
                Some(ColorSpec::Rgb(
                    slice[2] as u8,
                    slice[3] as u8,
                    slice[4] as u8,
                )),
                0,
            );
        }
    }
    // Semicolon form: 38;5;n or 38;2;r;g;b across parameters.
    let Some(mode_slice) = flat.get(index + 1) else {
        return (None, 0);
    };
    let Some(mode) = mode_slice.first().copied() else {
        return (None, 0);
    };
    if mode == 5 {
        if let Some(value) = flat.get(index + 2).and_then(|s| s.first()) {
            return (Some(ColorSpec::Indexed(*value as u8)), 2);
        }
    } else if mode == 2 {
        let r = flat.get(index + 2).and_then(|s| s.first());
        let g = flat.get(index + 3).and_then(|s| s.first());
        let b = flat.get(index + 4).and_then(|s| s.first());
        if let (Some(r), Some(g), Some(b)) = (r, g, b) {
            return (Some(ColorSpec::Rgb(*r as u8, *g as u8, *b as u8)), 4);
        }
    }
    (None, 0)
}

impl vte::Perform for Emulator {
    fn print(&mut self, c: char) {
        if self.cursor_col >= self.cols {
            self.cursor_col = 0;
            self.line_feed();
        }
        if self.cursor_row < self.screen.len() && self.cursor_col < self.cols {
            self.screen[self.cursor_row][self.cursor_col] = Cell {
                ch: c,
                fg: self.fg,
                bg: self.bg,
                bold: self.bold,
                underline: self.underline,
                italic: self.italic,
                inverse: self.inverse,
            };
        }
        self.cursor_col += 1;
    }

    fn execute(&mut self, byte: u8) {
        match byte {
            0x07 => self.bell_count = self.bell_count.wrapping_add(1),
            0x08 => {
                self.cursor_col = self.cursor_col.saturating_sub(1);
            }
            0x09 => {
                self.cursor_col = ((self.cursor_col / 8 + 1) * 8).min(self.cols - 1);
            }
            0x0a | 0x0b | 0x0c => self.line_feed(),
            0x0d => self.cursor_col = 0,
            _ => {}
        }
    }

    fn csi_dispatch(
        &mut self,
        params: &vte::Params,
        intermediates: &[u8],
        _ignore: bool,
        action: char,
    ) {
        let private = intermediates.contains(&b'?');
        let flat: Vec<&[u16]> = params.iter().collect();
        let raw = |idx: usize| -> Option<u16> { flat.get(idx).and_then(|s| s.first()).copied() };
        let p = |idx: usize, default: usize| -> usize {
            raw(idx)
                .map(|v| v as usize)
                .filter(|v| *v != 0)
                .unwrap_or(default)
        };
        match action {
            'm' => self.sgr(&flat),
            'A' => self.cursor_row = self.cursor_row.saturating_sub(p(0, 1)),
            'B' => self.cursor_row = (self.cursor_row + p(0, 1)).min(self.rows - 1),
            'C' => self.cursor_col = (self.cursor_col + p(0, 1)).min(self.cols - 1),
            'D' => self.cursor_col = self.cursor_col.saturating_sub(p(0, 1)),
            'E' => {
                self.cursor_row = (self.cursor_row + p(0, 1)).min(self.rows - 1);
                self.cursor_col = 0;
            }
            'F' => {
                self.cursor_row = self.cursor_row.saturating_sub(p(0, 1));
                self.cursor_col = 0;
            }
            'G' | '`' => self.cursor_col = (p(0, 1) - 1).min(self.cols - 1),
            'd' => self.cursor_row = (p(0, 1) - 1).min(self.rows - 1),
            'H' | 'f' => {
                self.cursor_row = (p(0, 1) - 1).min(self.rows - 1);
                self.cursor_col = (p(1, 1) - 1).min(self.cols - 1);
            }
            'J' => self.erase_display(raw(0).unwrap_or(0)),
            'K' => self.erase_line(raw(0).unwrap_or(0)),
            'L' => {
                let n = p(0, 1).min(self.rows);
                let row = self.cursor_row;
                for _ in 0..n {
                    self.screen.remove(self.rows - 1);
                    self.screen.insert(row, blank_row(self.cols));
                }
            }
            'M' => {
                let n = p(0, 1).min(self.rows);
                let row = self.cursor_row;
                for _ in 0..n {
                    self.screen.remove(row);
                    self.screen.push(blank_row(self.cols));
                }
            }
            'P' => {
                let n = p(0, 1);
                let row = &mut self.screen[self.cursor_row];
                let col = self.cursor_col.min(self.cols.saturating_sub(1));
                for _ in 0..n {
                    if col < row.len() {
                        row.remove(col);
                        row.push(Cell::default());
                    }
                }
            }
            '@' => {
                let n = p(0, 1);
                let row = &mut self.screen[self.cursor_row];
                let col = self.cursor_col.min(self.cols.saturating_sub(1));
                for _ in 0..n {
                    row.insert(col.min(row.len()), Cell::default());
                }
                row.truncate(self.cols);
            }
            'X' => {
                let n = p(0, 1);
                for col in self.cursor_col..(self.cursor_col + n).min(self.cols) {
                    self.screen[self.cursor_row][col] = Cell::default();
                }
            }
            'S' => self.scroll_up_region(p(0, 1)),
            'T' => self.scroll_down_region(p(0, 1)),
            'r' => {
                let top = p(0, 1) - 1;
                let bottom = p(1, self.rows).saturating_sub(1).min(self.rows - 1);
                if top < bottom {
                    self.scroll_top = top;
                    self.scroll_bottom = bottom;
                    self.cursor_row = top;
                    self.cursor_col = 0;
                }
            }
            's' => {
                self.saved_cursor = (self.cursor_row, self.cursor_col);
            }
            'u' => {
                self.cursor_row = self.saved_cursor.0.min(self.rows - 1);
                self.cursor_col = self.saved_cursor.1.min(self.cols - 1);
            }
            'h' | 'l' => {
                if private {
                    let enable = action == 'h';
                    for slice in &flat {
                        let Some(mode) = slice.first() else { continue };
                        match *mode {
                            25 => self.cursor_visible = enable,
                            47 | 1047 | 1049 => self.set_alt_screen(enable),
                            _ => {}
                        }
                    }
                }
            }
            'I' => {
                let n = p(0, 1);
                for _ in 0..n {
                    self.cursor_col = ((self.cursor_col / 8 + 1) * 8).min(self.cols - 1);
                }
            }
            'Z' => {
                let n = p(0, 1);
                for _ in 0..n {
                    self.cursor_col = self.cursor_col.saturating_sub(8);
                }
            }
            'b' => {
                let n = p(0, 1);
                if let Some(cell) = self
                    .screen
                    .get(self.cursor_row)
                    .and_then(|r| r.get(self.cursor_col.saturating_sub(1)))
                    .copied()
                {
                    for _ in 0..n {
                        self.print(cell.ch);
                    }
                }
            }
            _ => {}
        }
    }

    fn esc_dispatch(&mut self, _intermediates: &[u8], _ignore: bool, byte: u8) {
        match byte {
            b'7' => self.saved_cursor = (self.cursor_row, self.cursor_col),
            b'8' => {
                self.cursor_row = self.saved_cursor.0.min(self.rows - 1);
                self.cursor_col = self.saved_cursor.1.min(self.cols - 1);
            }
            b'D' => self.line_feed(),
            b'E' => {
                self.line_feed();
                self.cursor_col = 0;
            }
            b'M' => self.reverse_index(),
            b'c' => {
                self.screen = vec![blank_row(self.cols); self.rows];
                self.scrollback.clear();
                self.cursor_row = 0;
                self.cursor_col = 0;
                self.scroll_top = 0;
                self.scroll_bottom = self.rows - 1;
                self.reset_attrs();
            }
            _ => {}
        }
    }

    fn osc_dispatch(&mut self, params: &[&[u8]], _bell_terminated: bool) {
        if let Some(cmd) = params.first() {
            if *cmd == b"0" || *cmd == b"2" {
                if let Some(title) = params.get(1) {
                    self.title = String::from_utf8_lossy(title).trim().to_string();
                }
            }
        }
    }
}

impl Emulator {
    fn set_alt_screen(&mut self, enable: bool) {
        if enable {
            if self.main_screen.is_none() {
                self.main_screen = Some((
                    std::mem::replace(&mut self.screen, vec![blank_row(self.cols); self.rows]),
                    self.cursor_row,
                    self.cursor_col,
                ));
                self.cursor_row = 0;
                self.cursor_col = 0;
            }
        } else if let Some((screen, row, col)) = self.main_screen.take() {
            self.screen = screen;
            self.cursor_row = row.min(self.rows - 1);
            self.cursor_col = col.min(self.cols - 1);
        }
    }
}

/// Feed bytes through a `vte` parser into an emulator.
pub fn feed(parser: &mut vte::Parser, emulator: &mut Emulator, bytes: &[u8]) {
    parser.advance(emulator, bytes);
}

/// A selection in absolute (scrollback + screen) line coordinates.
#[derive(Clone, Copy, Debug)]
pub struct Selection {
    pub anchor: (usize, usize),
    pub cursor: (usize, usize),
}

impl Selection {
    pub fn ordered(&self) -> ((usize, usize), (usize, usize)) {
        if self.anchor <= self.cursor {
            (self.anchor, self.cursor)
        } else {
            (self.cursor, self.anchor)
        }
    }
}

pub type SessionId = u64;

/// One PTY-backed terminal.
pub struct TerminalSession {
    pub id: SessionId,
    pub name: String,
    pub emulator: Arc<Mutex<Emulator>>,
    master: Mutex<Box<dyn MasterPty + Send>>,
    writer: Mutex<Box<dyn Write + Send>>,
    child: Arc<Mutex<Box<dyn Child + Send + Sync>>>,
    pub alive: Arc<AtomicBool>,
    pid: Option<i32>,
    size: Mutex<(u16, u16)>,
    pub scroll_offset: usize,
    pub selection: Option<Selection>,
}

impl TerminalSession {
    pub fn spawn(
        id: SessionId,
        name: String,
        cwd: &Path,
        cols: usize,
        rows: usize,
        ctx: egui::Context,
    ) -> Result<Self, String> {
        let shell = default_shell();
        let command = CommandBuilder::new(&shell);
        Self::spawn_with_command(id, name, cwd, command, &shell, cols, rows, ctx)
    }

    /// Spawn one program directly in the PTY (used for Gradle tasks).
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_command(
        id: SessionId,
        name: String,
        cwd: &Path,
        program: &Path,
        args: &[String],
        cols: usize,
        rows: usize,
        ctx: egui::Context,
    ) -> Result<Self, String> {
        let mut command = CommandBuilder::new(program);
        for arg in args {
            command.arg(arg);
        }
        let label = program.display().to_string();
        Self::spawn_with_command(id, name, cwd, command, &label, cols, rows, ctx)
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_with_command(
        id: SessionId,
        name: String,
        cwd: &Path,
        mut command: CommandBuilder,
        label: &str,
        cols: usize,
        rows: usize,
        ctx: egui::Context,
    ) -> Result<Self, String> {
        let pty_system = native_pty_system();
        let cols = cols.max(2) as u16;
        let rows = rows.max(1) as u16;
        let pair = pty_system
            .openpty(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|error| format!("Could not open a PTY: {error}"))?;

        command.cwd(cwd);
        command.env("TERM", "xterm-256color");
        command.env("COLORTERM", "truecolor");

        let child = pair
            .slave
            .spawn_command(command)
            .map_err(|error| format!("Could not start {label}: {error}"))?;
        drop(pair.slave);

        let pid = {
            #[cfg(unix)]
            {
                pair.master.process_group_leader()
            }
            #[cfg(not(unix))]
            {
                None
            }
        };
        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|error| format!("Could not read from the PTY: {error}"))?;
        let writer = pair
            .master
            .take_writer()
            .map_err(|error| format!("Could not write to the PTY: {error}"))?;

        let emulator = Arc::new(Mutex::new(Emulator::new(cols as usize, rows as usize)));
        let alive = Arc::new(AtomicBool::new(true));
        let child = Arc::new(Mutex::new(child));

        {
            let emulator = emulator.clone();
            let alive = alive.clone();
            let child = child.clone();
            std::thread::spawn(move || {
                let mut parser = vte::Parser::new();
                let mut buffer = [0u8; 8192];
                loop {
                    match reader.read(&mut buffer) {
                        Ok(0) | Err(_) => break,
                        Ok(count) => {
                            if let Ok(mut emu) = emulator.lock() {
                                feed(&mut parser, &mut emu, &buffer[..count]);
                            }
                            ctx.request_repaint();
                        }
                    }
                }
                alive.store(false, Ordering::SeqCst);
                let summary = child
                    .lock()
                    .ok()
                    .and_then(|mut child| child.wait().ok())
                    .map(|status| {
                        if status.success() {
                            "process exited".to_string()
                        } else {
                            format!("process exited: {status}")
                        }
                    })
                    .unwrap_or_else(|| "process exited".to_string());
                if let Ok(mut emu) = emulator.lock() {
                    let message = format!("\r\n[{summary}]\r\n");
                    feed(&mut parser, &mut emu, message.as_bytes());
                }
                ctx.request_repaint();
            });
        }

        Ok(TerminalSession {
            id,
            name,
            emulator,
            master: Mutex::new(pair.master),
            writer: Mutex::new(writer),
            child,
            alive,
            pid,
            size: Mutex::new((cols, rows)),
            scroll_offset: 0,
            selection: None,
        })
    }

    pub fn write_input(&self, bytes: &[u8]) {
        if let Ok(mut writer) = self.writer.lock() {
            let _ = writer.write_all(bytes);
            let _ = writer.flush();
        }
    }

    pub fn resize(&self, cols: usize, rows: usize) {
        let cols = cols.max(2) as u16;
        let rows = rows.max(1) as u16;
        let Ok(mut size) = self.size.lock() else {
            return;
        };
        if *size == (cols, rows) {
            return;
        }
        *size = (cols, rows);
        if let Ok(master) = self.master.lock() {
            let _ = master.resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            });
        }
        if let Ok(mut emu) = self.emulator.lock() {
            emu.resize(cols as usize, rows as usize);
        }
    }

    pub fn title(&self) -> String {
        let osc = self
            .emulator
            .lock()
            .map(|emu| emu.title.trim().to_string())
            .unwrap_or_default();
        if osc.is_empty() {
            self.name.clone()
        } else {
            osc
        }
    }

    pub fn kill(&self) {
        if let Some(pid) = self.pid {
            #[cfg(unix)]
            {
                let group = format!("-{pid}");
                let _ = std::process::Command::new("kill")
                    .args(["-TERM", "--", group.as_str()])
                    .status();
            }
        }
        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
        }
    }
}

impl Drop for TerminalSession {
    fn drop(&mut self) {
        self.kill();
    }
}

fn default_shell() -> String {
    #[cfg(windows)]
    {
        std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".to_string())
    }
    #[cfg(not(windows))]
    {
        if let Ok(shell) = std::env::var("SHELL") {
            if !shell.trim().is_empty() && Path::new(&shell).exists() {
                return shell;
            }
        }
        for candidate in ["/bin/bash", "/bin/zsh", "/bin/sh"] {
            if Path::new(candidate).exists() {
                return candidate.to_string();
            }
        }
        "sh".to_string()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SplitDirection {
    /// Children side by side (vertical divider).
    Horizontal,
    /// Children stacked (horizontal divider).
    Vertical,
}

/// Pane tree: `Split { direction, children }` or `Leaf(session)`.
#[derive(Clone, Debug)]
pub enum PaneNode {
    Leaf {
        id: SessionId,
    },
    Split {
        direction: SplitDirection,
        ratio: f32,
        children: [Box<PaneNode>; 2],
    },
}

impl PaneNode {
    pub fn leaf(id: SessionId) -> Self {
        PaneNode::Leaf { id }
    }

    pub fn collect_leaves(&self, out: &mut Vec<SessionId>) {
        match self {
            PaneNode::Leaf { id } => out.push(*id),
            PaneNode::Split { children, .. } => {
                children[0].collect_leaves(out);
                children[1].collect_leaves(out);
            }
        }
    }

    pub fn split_leaf(
        &mut self,
        target: SessionId,
        new_id: SessionId,
        direction: SplitDirection,
    ) -> bool {
        match self {
            PaneNode::Leaf { id } if *id == target => {
                let old = PaneNode::Leaf { id: *id };
                *self = PaneNode::Split {
                    direction,
                    ratio: 0.5,
                    children: [Box::new(old), Box::new(PaneNode::Leaf { id: new_id })],
                };
                true
            }
            PaneNode::Leaf { .. } => false,
            PaneNode::Split { children, .. } => {
                children[0].split_leaf(target, new_id, direction)
                    || children[1].split_leaf(target, new_id, direction)
            }
        }
    }

    /// Remove a leaf. Returns `None` when the whole tree should be dropped.
    pub fn remove_leaf(&mut self, target: SessionId) -> Option<PaneNode> {
        match self {
            PaneNode::Leaf { id } => {
                if *id == target {
                    None
                } else {
                    Some(self.clone())
                }
            }
            PaneNode::Split {
                direction,
                ratio,
                children,
            } => {
                let left = children[0].remove_leaf(target);
                let right = children[1].remove_leaf(target);
                match (left, right) {
                    (Some(a), Some(b)) => Some(PaneNode::Split {
                        direction: *direction,
                        ratio: *ratio,
                        children: [Box::new(a), Box::new(b)],
                    }),
                    (Some(only), None) | (None, Some(only)) => Some(only),
                    (None, None) => None,
                }
            }
        }
    }
}

pub struct TerminalTab {
    pub id: u64,
    pub title: String,
    pub root: PaneNode,
}

/// All terminal tabs, sessions and focus.
pub struct TerminalState {
    pub sessions: HashMap<SessionId, TerminalSession>,
    pub tabs: Vec<TerminalTab>,
    pub active_tab: usize,
    pub focused_session: Option<SessionId>,
    next_session_id: SessionId,
    next_tab_id: u64,
}

impl TerminalState {
    pub fn new(cwd: &Path, ctx: &egui::Context) -> Self {
        let mut state = TerminalState {
            sessions: HashMap::new(),
            tabs: Vec::new(),
            active_tab: 0,
            focused_session: None,
            next_session_id: 1,
            next_tab_id: 1,
        };
        state.new_tab(cwd, ctx);
        state
    }

    pub fn new_tab(&mut self, cwd: &Path, ctx: &egui::Context) -> Option<SessionId> {
        let session_id = self.spawn_session(cwd, ctx)?;
        let tab_id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(TerminalTab {
            id: tab_id,
            title: format!("Terminal {tab_id}"),
            root: PaneNode::leaf(session_id),
        });
        self.active_tab = self.tabs.len() - 1;
        self.focused_session = Some(session_id);
        Some(session_id)
    }

    /// Open a new tab that runs one program (for example a Gradle task).
    pub fn new_command_tab(
        &mut self,
        cwd: &Path,
        program: &Path,
        args: &[String],
        title: &str,
        ctx: &egui::Context,
    ) -> Option<SessionId> {
        let id = self.next_session_id;
        self.next_session_id += 1;
        match TerminalSession::spawn_command(
            id,
            title.to_string(),
            cwd,
            program,
            args,
            80,
            24,
            ctx.clone(),
        ) {
            Ok(session) => {
                self.sessions.insert(id, session);
                let tab_id = self.next_tab_id;
                self.next_tab_id += 1;
                self.tabs.push(TerminalTab {
                    id: tab_id,
                    title: title.to_string(),
                    root: PaneNode::leaf(id),
                });
                self.active_tab = self.tabs.len() - 1;
                self.focused_session = Some(id);
                Some(id)
            }
            Err(error) => {
                eprintln!("terminal: {error}");
                None
            }
        }
    }

    fn spawn_session(&mut self, cwd: &Path, ctx: &egui::Context) -> Option<SessionId> {
        let id = self.next_session_id;
        self.next_session_id += 1;
        match TerminalSession::spawn(id, format!("Terminal {id}"), cwd, 80, 24, ctx.clone()) {
            Ok(session) => {
                self.sessions.insert(id, session);
                Some(id)
            }
            Err(error) => {
                eprintln!("terminal: {error}");
                None
            }
        }
    }

    pub fn split_focused(&mut self, direction: SplitDirection, cwd: &Path, ctx: &egui::Context) {
        let Some(focused) = self.focused_session else {
            return;
        };
        let Some(session_id) = self.spawn_session(cwd, ctx) else {
            return;
        };
        let Some(tab) = self.tabs.get_mut(self.active_tab) else {
            return;
        };
        if tab.root.split_leaf(focused, session_id, direction) {
            self.focused_session = Some(session_id);
        } else {
            self.sessions.remove(&session_id);
        }
    }

    pub fn close_session(&mut self, session_id: SessionId) {
        if let Some(session) = self.sessions.remove(&session_id) {
            session.kill();
        }
        let mut index = 0;
        while index < self.tabs.len() {
            let root = std::mem::replace(&mut self.tabs[index].root, PaneNode::leaf(0));
            let new_root = {
                let mut root = root;
                root.remove_leaf(session_id)
            };
            match new_root {
                Some(node) => self.tabs[index].root = node,
                None => {
                    self.tabs.remove(index);
                    if self.active_tab >= self.tabs.len() && self.active_tab > 0 {
                        self.active_tab -= 1;
                    }
                    continue;
                }
            }
            index += 1;
        }
        if self.focused_session == Some(session_id) {
            let next = self
                .tabs
                .get(self.active_tab)
                .and_then(|tab| {
                    let mut leaves = Vec::new();
                    tab.root.collect_leaves(&mut leaves);
                    leaves.first().copied().or_else(|| leaves.last().copied())
                })
                .or_else(|| self.sessions.keys().next().copied());
            self.focused_session = next;
        }
        if self.active_tab >= self.tabs.len() && !self.tabs.is_empty() {
            self.active_tab = self.tabs.len() - 1;
        }
    }

    pub fn close_focused(&mut self) {
        if let Some(id) = self.focused_session {
            self.close_session(id);
        }
    }

    pub fn focused(&self) -> Option<&TerminalSession> {
        let id = self.focused_session?;
        self.sessions.get(&id)
    }

    pub fn focused_title(&self) -> String {
        self.focused()
            .map(|session| session.title())
            .unwrap_or_else(|| "No terminal".to_string())
    }

    pub fn kill_all(&mut self) {
        for (_, session) in self.sessions.drain() {
            session.kill();
        }
        self.tabs.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(input: &[u8], cols: usize, rows: usize) -> Emulator {
        let mut emulator = Emulator::new(cols, rows);
        let mut parser = vte::Parser::new();
        feed(&mut parser, &mut emulator, input);
        emulator
    }

    fn line_text(emu: &Emulator, row: usize) -> String {
        let start = emu.scrollback.len() + row;
        emu.abs_line(start)
            .map(|line| {
                line.iter()
                    .map(|cell| cell.ch)
                    .collect::<String>()
                    .trim_end()
                    .to_string()
            })
            .unwrap_or_default()
    }

    #[test]
    fn prints_text_and_handles_carriage_return_and_newline() {
        let emu = run(b"hello\r\nworld", 20, 4);
        assert_eq!(line_text(&emu, 0), "hello");
        assert_eq!(line_text(&emu, 1), "world");
        assert_eq!(emu.cursor_row, 1);
        assert_eq!(emu.cursor_col, 5);
    }

    #[test]
    fn parses_sgr_colors_and_attributes() {
        let emu = run(b"\x1b[1;31;44mred\x1b[0m plain", 30, 2);
        let line = emu.abs_line(emu.scrollback.len()).unwrap();
        assert_eq!(line[0].ch, 'r');
        assert!(line[0].bold);
        assert_eq!(line[0].fg, ColorSpec::Indexed(1));
        assert_eq!(line[0].bg, ColorSpec::Indexed(4));
        assert_eq!(line[3].fg, ColorSpec::Default);
        let end = run(b"\x1b[38;5;200mX\x1b[48;2;10;20;30mY", 10, 2);
        let line = end.abs_line(end.scrollback.len()).unwrap();
        assert_eq!(line[0].fg, ColorSpec::Indexed(200));
        assert_eq!(line[1].bg, ColorSpec::Rgb(10, 20, 30));
    }

    #[test]
    fn scrolls_lines_into_scrollback() {
        let emu = run(b"1\r\n2\r\n3\r\n4", 10, 3);
        assert_eq!(emu.scrollback.len(), 1);
        assert_eq!(line_text(&emu, 0), "2");
        assert_eq!(line_text(&emu, 1), "3");
        assert_eq!(line_text(&emu, 2), "4");
        let all = emu.text_between((0, 0), (emu.total_lines() - 1, 9));
        assert!(all.starts_with("1\n2\n3\n4"), "got {all:?}");
    }

    #[test]
    fn cursor_movement_and_erase() {
        // `2D` moves from column 5 to column 3. `EL 1` erases from the start
        // of the line through the cursor cell, inclusive (VT100).
        let emu = run(b"abcde\x1b[2D\x1b[1K", 10, 2);
        assert_eq!(emu.cursor_col, 3);
        assert_eq!(line_text(&emu, 0), "    e");
        let emu = run(b"top\x1b[2;3Hmid\x1b[1;1H\x1b[2J", 10, 3);
        assert_eq!(line_text(&emu, 0), "");
        assert_eq!(line_text(&emu, 1), "");
    }

    #[test]
    fn osc_sets_title_and_resize_keeps_content() {
        let mut emu = run(b"\x1b]0;my shell\x07prompt$ ", 20, 3);
        assert_eq!(emu.title, "my shell");
        emu.resize(6, 4);
        assert_eq!(emu.cols, 6);
        assert_eq!(emu.rows, 4);
        assert_eq!(line_text(&emu, 0), "prompt");
    }

    #[test]
    fn selection_text_spanning_lines() {
        let emu = run(b"alpha\r\nbeta", 10, 3);
        let start = emu.scrollback.len();
        let text = emu.text_between((start, 0), (start + 1, 3));
        assert_eq!(text, "alpha\nbeta");
    }

    #[test]
    fn spawns_a_pty_shell_and_reads_command_output() {
        let ctx = egui::Context::default();
        let cwd = std::env::current_dir().unwrap();
        let session = TerminalSession::spawn(99, "test".into(), &cwd, 80, 24, ctx).unwrap();
        session.write_input(b"echo hello-from-pty\r");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let mut found = false;
        while std::time::Instant::now() < deadline {
            if let Ok(emu) = session.emulator.lock() {
                let total = emu.total_lines();
                for index in 0..total {
                    if let Some(line) = emu.abs_line(index) {
                        let text: String = line.iter().map(|cell| cell.ch).collect();
                        if text.contains("hello-from-pty") {
                            found = true;
                            break;
                        }
                    }
                }
            }
            if found {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        session.kill();
        assert!(found, "expected shell output in the terminal emulator");
    }

    #[test]
    fn pane_tree_split_and_remove() {
        let mut root = PaneNode::leaf(1);
        assert!(root.split_leaf(1, 2, SplitDirection::Horizontal));
        let mut leaves = Vec::new();
        root.collect_leaves(&mut leaves);
        assert_eq!(leaves, vec![1, 2]);
        let root = root.remove_leaf(2).unwrap();
        let mut leaves = Vec::new();
        root.collect_leaves(&mut leaves);
        assert_eq!(leaves, vec![1]);
        assert!(PaneNode::leaf(1).remove_leaf(1).is_none());
    }
}
