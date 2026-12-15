//! Port of `lib/utils/display.js`.
//!
//! The class buffers proc-log events until `load()` is called, then writes
//! colored, redacted lines to stdout/stderr, merges `--json` buffers, and drives
//! the progress spinner.
//!
//! Rust adaptations, all flagged:
//!
//! * Streams are a [`Stream`] trait. JS streams carry `write`, `cursorTo`,
//!   `clearLine`, `isTTY` and an internal `_handle` for `setBlocking`; the trait
//!   models the first four. `set-blocking` has no effect on a Rust `Write` and is
//!   a no-op here.
//! * `load()` is `async` in JS only because it dynamically imports chalk and
//!   supports-color. Both are real crates now, so the port is synchronous.
//! * `Progress` has no worker thread. JS uses `setTimeout` plus `setInterval`;
//!   here the frame is derived from elapsed time and rendered by
//!   [`Progress::tick`], which the display layer calls whenever it writes
//!   (each log line) and which callers may call from their own loop. The
//!   200 ms delay before the first frame and the per-frame duration are
//!   preserved. FLAG: with no timer the spinner only advances when something
//!   calls `tick`; a completely idle process shows the last rendered frame
//!   instead of animating on its own. `unref()` has no counterpart.
//! * `Display` holds its state in a `Mutex` because the proc-log listeners are
//!   `Fn` closures. Emissions that happen re-entrantly (log.resume inside the
//!   input handler, the JSON overwrite warning) are issued after the lock is
//!   released.

use super::explain_eresolve::explain;
use super::format::{format_with_options, FormatOptions};
use libnthchalk::Chalk;
use libnthproclog::{input, log, output, Emission, Event, Meta};
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The stream surface `display.js` uses.
pub trait Stream: Send {
    fn write(&mut self, value: &str);
    /// `stream.cursorTo(0)`
    fn cursor_to(&mut self, x: u16);
    /// `stream.clearLine(dir)`
    fn clear_line(&mut self, dir: i32);
    fn is_tty(&self) -> bool;
}

/// A [`Stream`] over any [`Write`].
pub struct StdStream<W: Write + Send> {
    inner: W,
    tty: bool,
}

impl<W: Write + Send> StdStream<W> {
    pub fn new(inner: W, tty: bool) -> Self {
        StdStream { inner, tty }
    }
}

impl<W: Write + Send> Stream for StdStream<W> {
    fn write(&mut self, value: &str) {
        let _ = self.inner.write_all(value.as_bytes());
        let _ = self.inner.flush();
    }

    fn cursor_to(&mut self, x: u16) {
        if self.tty {
            let _ = write!(self.inner, "\u{1b}[{}G", x + 1);
            let _ = self.inner.flush();
        }
    }

    fn clear_line(&mut self, dir: i32) {
        if self.tty {
            // 0 = right, 1 = left, -1 = whole line
            let code = match dir {
                0 => 0,
                1 => 1,
                _ => 2,
            };
            let _ = write!(self.inner, "\u{1b}[{code}K");
            let _ = self.inner.flush();
        }
    }

    fn is_tty(&self) -> bool {
        self.tty
    }
}

type SharedStream = Arc<Mutex<Box<dyn Stream>>>;

/// `setBlocking(stream)` — see the module note.
fn set_blocking(stream: SharedStream) -> SharedStream {
    stream
}

/// `ERROR_KEY = 'error'`
const ERROR_KEY: &str = "error";

/// `LEVEL_OPTIONS`
fn level_index(level: &str) -> Option<usize> {
    Some(match level {
        "silent" => 0,
        "error" => 1,
        "warn" => 2,
        "notice" => 3,
        "http" => 4,
        "info" => 5,
        "verbose" => 6,
        "silly" => 7,
        _ => return None,
    })
}

/// `COLOR_PALETTE({ chalk })`
#[derive(Clone, Copy)]
struct LogColors {
    heading: &'static [&'static str],
    title: &'static [&'static str],
    timing: &'static [&'static str],
    error: &'static [&'static str],
    warn: &'static [&'static str],
    notice: &'static [&'static str],
    http: &'static [&'static str],
    info: &'static [&'static str],
    verbose: &'static [&'static str],
    silly: &'static [&'static str],
}

const LOG_COLORS: LogColors = LogColors {
    heading: &["bold"],
    title: &["blueBright"],
    timing: &["magentaBright"],
    // loglevels
    error: &["red"],
    warn: &["yellow"],
    notice: &["cyanBright"],
    http: &["green"],
    info: &["cyan"],
    verbose: &["blue"],
    silly: &["blue", "dim"],
};

#[derive(Clone)]
struct Item {
    level: &'static str,
    meta: Option<Meta>,
    args: Vec<String>,
    payload: Option<Value>,
}

impl Item {
    fn from_emission(emission: &Emission) -> Self {
        Item {
            level: emission.level,
            meta: emission.meta.clone(),
            args: emission.args.clone(),
            payload: emission.payload.clone(),
        }
    }

    /// `args.slice(1)` — the argument list after a title.
    fn rest(&self) -> Vec<String> {
        self.args.iter().skip(1).cloned().collect()
    }
}

struct LogState {
    buffering: bool,
    buffer: Vec<Item>,
}

struct OutputState {
    buffering: bool,
    buffer: Vec<Item>,
}

struct Inner {
    stdout: SharedStream,
    stderr: SharedStream,
    progress: Arc<Progress>,
    log_state: LogState,
    output_state: OutputState,

    // colors
    no_color_chalk: Chalk,
    stdout_chalk: Chalk,
    stdout_color: bool,
    stderr_chalk: Chalk,
    stderr_color: bool,

    // options
    level_index: usize,
    timing: bool,
    json: bool,
    heading: String,
    silent: bool,

    seen_notices: BTreeSet<String>,
}

/// `isPlainObject(v)` — a non-array object.
fn is_plain_object(value: &Value) -> bool {
    value.is_object()
}

/// `getArrayOrObject(items)`
fn get_array_or_object(items: &[Value]) -> Value {
    if !items.is_empty() {
        if let Some(found_non_object) = items.iter().find(|item| !is_plain_object(item)) {
            // Non-objects and arrays cant be merged, so just return the first item
            return found_non_object.clone();
        }
        // We use objects with 0,1,2,etc keys to merge array
        if items
            .iter()
            .enumerate()
            .all(|(i, item)| item.get(i.to_string()).is_some())
        {
            let mut array = Vec::new();
            for item in items {
                if let Value::Object(map) = item {
                    for value in map.values() {
                        array.push(value.clone());
                    }
                }
            }
            return Value::Array(array);
        }
    }
    // Otherwise its an object with all object items merged together
    let mut merged = Map::new();
    for item in items {
        if let Value::Object(map) = item {
            for (key, value) in map {
                merged.insert(key.clone(), value.clone());
            }
        }
    }
    Value::Object(merged)
}

/// `redactValue(obj)` — `JSON.parse(redactLog(JSON.stringify(obj)))`.
///
/// A parse failure is a throw in JS; here the unredacted value is kept and the
/// caller's output is unaffected, which is the only non-panicking option.
fn redact_value(value: &Value) -> Value {
    let text = value.to_string();
    let redacted = libnthredact::redact_log(&text);
    serde_json::from_str(&redacted).unwrap_or_else(|_| value.clone())
}

/// `getJsonBuffer({ jsonError }, buffer)`
fn get_json_buffer(meta_error: Option<&Value>, buffer: &[Item]) -> Option<Value> {
    let mut items: Vec<Value> = Vec::new();
    let mut errors: Vec<Value> = Vec::new();
    if let Some(meta_error) = meta_error {
        errors.push(meta_error.clone());
    }

    // index 1 is the meta, 2 is the logged argument in JS; here the object lives
    // in `payload` and the meta in `meta`.
    for item in buffer {
        let redact = item
            .meta
            .as_ref()
            .and_then(|meta| meta.redact)
            .unwrap_or(true);
        if let Some(obj) = &item.payload {
            items.push(if redact {
                redact_value(obj)
            } else {
                obj.clone()
            });
        }
        if let Some(error) = item.meta.as_ref().and_then(|meta| meta.json_error.clone()) {
            errors.push(error);
        }
    }

    if items.is_empty() && errors.is_empty() {
        return None;
    }

    let mut res = get_array_or_object(&items);

    if is_plain_object(&res) && !errors.is_empty() {
        if res.get(ERROR_KEY).is_some() {
            log::warn(vec![
                String::new(),
                format!("overwriting existing {ERROR_KEY} on json output"),
            ]);
        }
        if let Value::Object(map) = &mut res {
            map.insert(ERROR_KEY.to_string(), get_array_or_object(&errors));
        }
    }

    Some(res)
}

impl Inner {
    fn write(&mut self, is_stdout: bool, options: &FormatOptions, args: &[String]) {
        // No timer thread: advance the spinner to the frame for the current
        // time whenever a line is about to be written.
        self.progress.tick();
        let colors = if is_stdout {
            self.stdout_color
        } else {
            self.stderr_color
        };
        let mut options = FormatOptions {
            prefix: options.prefix.clone(),
            eol: options.eol.clone(),
            redact: options.redact,
            util_options: options.util_options.clone(),
        };
        options
            .util_options
            .push(("colors".to_string(), colors.to_string()));
        let value = format_with_options(&options, args);
        let stream = if is_stdout {
            self.stdout.clone()
        } else {
            self.stderr.clone()
        };
        // `this.#progress.write(() => stream.write(value))`
        self.progress.write(move || {
            if let Ok(mut stream) = stream.lock() {
                stream.write(&value);
            }
        });
    }

    fn write_output(&mut self, item: &Item) {
        match item.level {
            "standard" => self.write(true, &FormatOptions::default(), &item.args),
            "error" => self.write(false, &FormatOptions::default(), &item.args),
            _ => {}
        }
    }

    fn try_write_log(&mut self, item: &Item) {
        // Also (and this is a really inexcusable kludge), when we see a
        // peerDep override explanation from Arborist, replace the object with a
        // highly abbreviated explanation of what's being overridden.
        if item.level == "warn" && item.args.first().map(String::as_str) == Some("ERESOLVE") {
            // JS checks `args[2]` is an object; that object arrives as `payload`.
            if let Some(expl) = item.payload.as_ref() {
                if item.args.len() >= 2 {
                    let heading = item.args[0].clone();
                    let message = item.args[1].clone();
                    self.write_log(&Item {
                        level: "warn",
                        meta: item.meta.clone(),
                        args: vec![heading, message],
                        payload: None,
                    });
                    let explained = explain(expl, &self.stderr_chalk, 2);
                    self.write_log(&Item {
                        level: "warn",
                        meta: item.meta.clone(),
                        args: vec!["".to_string(), explained],
                        payload: None,
                    });
                    return;
                }
            }
        }
        self.write_log(item);
    }

    fn write_log(&mut self, item: &Item) {
        let level = item.level;

        let show = if level == "timing" {
            self.timing && self.level_index != 0
        } else {
            match level_index(level) {
                Some(level_index) => level_index <= self.level_index,
                None => false,
            }
        };
        let force = item
            .meta
            .as_ref()
            .and_then(|meta| meta.force)
            .unwrap_or(false)
            && !self.silent;

        if !(force || show) {
            return;
        }

        // this mutates the array so we can pass args directly to format later
        let title = item.args.first().cloned();
        let level_style = match level {
            "error" => LOG_COLORS.error,
            "warn" => LOG_COLORS.warn,
            "notice" => LOG_COLORS.notice,
            "http" => LOG_COLORS.http,
            "info" => LOG_COLORS.info,
            "verbose" => LOG_COLORS.verbose,
            "silly" => LOG_COLORS.silly,
            "timing" => LOG_COLORS.timing,
            _ => &[],
        };
        let prefix = vec![
            Some(self.stderr_chalk.apply(LOG_COLORS.heading, &self.heading)),
            Some(self.stderr_chalk.apply(level_style, level)),
            title
                .as_ref()
                .map(|title| self.stderr_chalk.apply(LOG_COLORS.title, title)),
        ];

        let mut options = FormatOptions {
            prefix,
            eol: "\n".to_string(),
            redact: true,
            util_options: Vec::new(),
        };

        // notice logs typically come from `npm-notice` headers in responses.
        // Some of them have 2fa login links so we skip redaction.
        if level == "notice" {
            options.redact = false;
            // Deduplicate notices within a single command execution, unless in
            // verbose mode
            if self.level_index < level_index("verbose").unwrap_or(6) {
                let mut key_parts = vec![title.clone().unwrap_or_default()];
                key_parts.extend(item.rest());
                let notice_key = serde_json::to_string(&key_parts).unwrap_or_default();
                if self.seen_notices.contains(&notice_key) {
                    return;
                }
                self.seen_notices.insert(notice_key);
            }
        }

        self.write(false, &options, &item.rest());
    }
}

/// `class Display`
pub struct Display {
    inner: Arc<Mutex<Inner>>,
    progress: Arc<Progress>,
    listeners: Vec<u64>,
}

/// `get chalk ()`
pub struct ChalkSet {
    pub no_color: Chalk,
    pub stdout: Chalk,
    pub stderr: Chalk,
}

/// The `load()` options object.
pub struct LoadOptions {
    pub heading: String,
    pub json: bool,
    pub loglevel: String,
    pub progress: bool,
    pub stderr_color: bool,
    pub stdout_color: bool,
    pub timing: bool,
    pub unicode: bool,
}

impl Display {
    /// `constructor({ stdout, stderr })`
    pub fn new(stdout: Box<dyn Stream>, stderr: Box<dyn Stream>) -> Self {
        let stdout_color = stdout.is_tty();
        let stderr_color = stderr.is_tty();
        let stdout: SharedStream = set_blocking(Arc::new(Mutex::new(stdout)));
        let stderr: SharedStream = set_blocking(Arc::new(Mutex::new(stderr)));

        let progress = Arc::new(Progress::new(stderr.clone()));

        let inner = Arc::new(Mutex::new(Inner {
            stdout: stdout.clone(),
            stderr: stderr.clone(),
            progress: progress.clone(),
            log_state: LogState {
                buffering: true,
                buffer: Vec::new(),
            },
            output_state: OutputState {
                buffering: true,
                buffer: Vec::new(),
            },
            no_color_chalk: Chalk::new(0),
            stdout_chalk: Chalk::new(0),
            stdout_color,
            stderr_chalk: Chalk::new(0),
            stderr_color,
            level_index: 0,
            timing: false,
            json: false,
            heading: String::new(),
            silent: true,
            seen_notices: BTreeSet::new(),
        }));

        let mut listeners = Vec::new();

        {
            let inner = inner.clone();
            listeners.push(libnthproclog::on_fn(move |emission: &mut Emission| {
                if emission.event != Event::Log {
                    return;
                }
                match emission.level {
                    "resume" => {
                        let pending = {
                            let mut inner = match inner.lock() {
                                Ok(inner) => inner,
                                Err(_) => return,
                            };
                            inner.log_state.buffering = false;
                            std::mem::take(&mut inner.log_state.buffer)
                        };
                        if let Ok(mut inner) = inner.lock() {
                            for item in &pending {
                                inner.try_write_log(item);
                            }
                        }
                    }
                    "pause" => {
                        if let Ok(mut inner) = inner.lock() {
                            inner.log_state.buffering = true;
                        }
                    }
                    _ => {
                        let item = Item::from_emission(emission);
                        let mut inner = match inner.lock() {
                            Ok(inner) => inner,
                            Err(_) => return,
                        };
                        if inner.log_state.buffering {
                            inner.log_state.buffer.push(item);
                        } else {
                            inner.try_write_log(&item);
                        }
                    }
                }
            }));
        }

        {
            let inner = inner.clone();
            listeners.push(libnthproclog::on_fn(move |emission: &mut Emission| {
                if emission.event != Event::Output {
                    return;
                }
                match emission.level {
                    "flush" => {
                        let (pending, json_mode, json_error) = {
                            let mut inner = match inner.lock() {
                                Ok(inner) => inner,
                                Err(_) => return,
                            };
                            if let Some(meta) = emission.meta.clone() {
                                if let Some(json) = meta.json {
                                    inner.json = json;
                                }
                            }
                            inner.output_state.buffering = false;
                            (
                                std::mem::take(&mut inner.output_state.buffer),
                                inner.json,
                                emission
                                    .meta
                                    .as_ref()
                                    .and_then(|meta| meta.json_error.clone()),
                            )
                        };

                        if json_mode {
                            if let Some(json) = get_json_buffer(json_error.as_ref(), &pending) {
                                let text = serde_json::to_string_pretty(&json)
                                    .unwrap_or_else(|_| "null".to_string());
                                if let Ok(mut inner) = inner.lock() {
                                    inner.write(
                                        true,
                                        &FormatOptions {
                                            prefix: Vec::new(),
                                            eol: "\n".to_string(),
                                            redact: false,
                                            util_options: Vec::new(),
                                        },
                                        &[text],
                                    );
                                }
                            }
                        } else if let Ok(mut inner) = inner.lock() {
                            for item in &pending {
                                inner.write_output(item);
                            }
                        }
                    }
                    "buffer" => {
                        if let Ok(mut inner) = inner.lock() {
                            inner.output_state.buffer.push(Item {
                                level: "standard",
                                ..Item::from_emission(emission)
                            });
                        }
                    }
                    _ => {
                        let item = Item::from_emission(emission);
                        let mut inner = match inner.lock() {
                            Ok(inner) => inner,
                            Err(_) => return,
                        };
                        if inner.output_state.buffering {
                            inner.output_state.buffer.push(item);
                        } else {
                            inner.write_output(&item);
                        }
                    }
                }
            }));
        }

        {
            let progress = progress.clone();
            let inner = inner.clone();
            listeners.push(libnthproclog::on_fn(move |emission: &mut Emission| {
                if emission.event != Event::Input {
                    return;
                }
                match emission.level {
                    "start" => {
                        if let Ok(mut inner) = inner.lock() {
                            inner.output_state.buffering = true;
                        }
                        log::pause();
                        progress.off();
                    }
                    "end" => {
                        let silent = emission
                            .meta
                            .as_ref()
                            .and_then(|meta| meta.silent)
                            .unwrap_or(false);
                        log::resume();
                        // For silent prompts (like password), add newline to
                        // preserve output
                        if silent {
                            output::standard(());
                        }
                        output::flush(());
                        progress.resume();
                    }
                    "read" => {
                        let responder = emission.responder.take();
                        let task = emission.task.take();
                        let silent = emission
                            .meta
                            .as_ref()
                            .and_then(|meta| meta.silent)
                            .unwrap_or(false);

                        // Use sequential input management to avoid a race that
                        // causes issues with the spinner and adding newlines.
                        input::start(());

                        let result = match task {
                            Some(task) => task(),
                            None => Err("input.read called without a read task".to_string()),
                        };

                        match result {
                            Ok(value) => {
                                input::end_with((), Meta::silent(silent));
                                if let Some(respond) = responder {
                                    respond(Ok(value));
                                }
                            }
                            Err(error) => {
                                // If user hits ctrl+c, add newline to preserve
                                // output.
                                output::standard(());
                                input::end(());
                                if let Some(respond) = responder {
                                    respond(Err(error));
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }));
        }

        Display {
            inner,
            progress,
            listeners,
        }
    }

    /// `off ()`
    pub fn off(&self) {
        for id in &self.listeners {
            libnthproclog::off(*id);
        }
        if let Ok(mut inner) = self.inner.lock() {
            inner.log_state.buffer.clear();
            inner.output_state.buffer.clear();
            inner.seen_notices.clear();
        }
        self.progress.off();
    }

    /// Advance the progress spinner. FLAG: JS animates through `setInterval`;
    /// this port animates only when `tick()` is called (the display calls it
    /// for every written line). A caller that waits for a long operation can
    /// call this from its own loop.
    pub fn tick(&self) {
        self.progress.tick();
    }

    /// `get chalk ()`
    pub fn chalk(&self) -> ChalkSet {
        match self.inner.lock() {
            Ok(inner) => ChalkSet {
                no_color: inner.no_color_chalk,
                stdout: inner.stdout_chalk,
                stderr: inner.stderr_chalk,
            },
            Err(_) => ChalkSet {
                no_color: Chalk::new(0),
                stdout: Chalk::new(0),
                stderr: Chalk::new(0),
            },
        }
    }

    /// `async load({ heading, json, loglevel, progress, stderrColor,
    /// stdoutColor, timing, unicode })`
    pub fn load(&self, options: LoadOptions) {
        // We get the chalk level based on a null stream, meaning chalk will only
        // use what it knows about the environment to get color support.
        let env: std::collections::BTreeMap<String, String> = std::env::vars().collect();
        let argv: Vec<String> = std::env::args().collect();
        let detected = libnthchalk::supports_color::create_supports_color(false, None, &env, &argv)
            .map(|c| c.level)
            .unwrap_or(0);
        let level = detected.max(1);

        let no_color = Chalk::new(0);
        let stdout_chalk = if options.stdout_color {
            Chalk::new(level)
        } else {
            no_color
        };
        let stderr_chalk = if options.stderr_color {
            Chalk::new(level)
        } else {
            no_color
        };

        let level_index = level_index(&options.loglevel).unwrap_or(0);

        if let Ok(mut inner) = self.inner.lock() {
            inner.no_color_chalk = no_color;
            inner.stdout_color = options.stdout_color;
            inner.stdout_chalk = stdout_chalk;
            inner.stderr_color = options.stderr_color;
            inner.stderr_chalk = stderr_chalk;
            inner.level_index = level_index;
            inner.timing = options.timing;
            inner.json = options.json;
            inner.heading = options.heading;
            inner.silent = level_index == 0;
        }

        // Emit resume event on the logs which will flush output
        log::resume();
        output::flush(());
        self.progress
            .load(options.progress && level_index > 0, options.unicode);
    }
}

// ---------------------------------------------------------------------------
// Progress
// ---------------------------------------------------------------------------

/// `static dots` / `static lines` from cli-spinners.
#[derive(Clone, Copy)]
struct Spinner {
    duration: u64,
    frames: &'static [&'static str],
}

const DOTS: Spinner = Spinner {
    duration: 80,
    frames: &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"],
};
const LINES: Spinner = Spinner {
    duration: 130,
    frames: &["-", "\\", "|", "/"],
};

struct ProgressState {
    enabled: bool,
    frame_index: usize,
    /// `#lastUpdate` in epoch milliseconds; 0 means "never".
    last_update: u128,
    spinner: Spinner,
    /// `#interval !== null` in JS; here "a frame has been shown".
    spinning: bool,
    /// The 200 ms grace period before the first frame.
    waiting: bool,
    rendered: bool,
    /// When the spinner was enabled; frames are derived from this.
    started: Option<Instant>,
}

pub struct Progress {
    state: Arc<Mutex<ProgressState>>,
    stream: SharedStream,
}

/// The JS `setTimeout(..., 200)` before the interval starts.
const FIRST_FRAME_DELAY: Duration = Duration::from_millis(200);

fn now_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

/// `#renderFrame(next, resuming)` with an explicit frame index.
fn render_at(state: &mut ProgressState, index: usize, resuming: bool, stream: &SharedStream) {
    if !resuming {
        clear_spinner(state, stream);
    }
    if let Ok(mut stream) = stream.lock() {
        stream.write(state.spinner.frames[index]);
    }
    state.frame_index = index;
    state.last_update = now_ms();
    state.rendered = true;
}

/// `#clearSpinner()`
fn clear_spinner(state: &mut ProgressState, stream: &SharedStream) {
    if !state.rendered {
        return;
    }
    if let Ok(mut stream) = stream.lock() {
        // Move to the start of the line and clear the rest of the line
        stream.cursor_to(0);
        stream.clear_line(1);
    }
    state.rendered = false;
}

impl Progress {
    fn new(stream: SharedStream) -> Self {
        Progress {
            state: Arc::new(Mutex::new(ProgressState {
                enabled: false,
                frame_index: 0,
                last_update: 0,
                spinner: LINES,
                spinning: false,
                waiting: false,
                rendered: false,
                started: None,
            })),
            stream,
        }
    }

    /// `load({ enabled, unicode })`
    ///
    /// Starts the 200 ms grace period. No timer is created; [`Progress::tick`]
    /// advances the animation.
    fn load(&self, enabled: bool, unicode: bool) {
        let mut state = match self.state.lock() {
            Ok(state) => state,
            Err(_) => return,
        };
        state.enabled = enabled;
        state.spinner = if unicode { DOTS } else { LINES };
        state.frame_index = 0;
        state.last_update = 0;
        state.spinning = false;
        state.rendered = false;
        state.waiting = enabled;
        state.started = if enabled { Some(Instant::now()) } else { None };
    }

    /// Render the frame that belongs to the current wall-clock time.
    ///
    /// This replaces the JS `setTimeout` + `setInterval`: the frame index is
    /// `elapsed / duration` (modulo the frame count) rather than a counter, so
    /// a tick after a long pause shows the frame that would be current instead
    /// of catching up one frame at a time.
    fn tick(&self) {
        let mut state = match self.state.lock() {
            Ok(state) => state,
            Err(_) => return,
        };
        if !state.enabled {
            return;
        }
        let Some(started) = state.started else {
            return;
        };
        let elapsed = started.elapsed();
        if state.waiting {
            if elapsed < FIRST_FRAME_DELAY {
                return;
            }
            state.waiting = false;
        }
        let duration = state.spinner.duration.max(1);
        let active_ms = elapsed
            .as_millis()
            .saturating_sub(FIRST_FRAME_DELAY.as_millis());
        let index = ((active_ms / duration as u128) as usize) % state.spinner.frames.len();

        if !state.spinning {
            render_at(&mut state, index, false, &self.stream);
            state.spinning = true;
        } else if now_ms().saturating_sub(state.last_update) >= duration as u128 {
            render_at(&mut state, index, false, &self.stream);
        }
    }

    /// `off ()`
    fn off(&self) {
        let mut state = match self.state.lock() {
            Ok(state) => state,
            Err(_) => return,
        };
        if !state.enabled {
            return;
        }
        state.waiting = false;
        state.spinning = false;
        state.frame_index = 0;
        state.last_update = 0;
        state.started = None;
        clear_spinner(&mut state, &self.stream);
    }

    /// `resume ()` — `#render(true)`
    fn resume(&self) {
        {
            let state = match self.state.lock() {
                Ok(state) => state,
                Err(_) => return,
            };
            if !state.enabled || state.waiting {
                return;
            }
        }
        self.tick();
    }

    /// `write (write)` — clear the spinner, write, re-render.
    fn write(&self, write: impl FnOnce()) {
        let spinning = match self.state.lock() {
            Ok(state) => state.enabled && state.spinning,
            Err(_) => false,
        };
        if spinning {
            if let Ok(mut state) = self.state.lock() {
                clear_spinner(&mut state, &self.stream);
            }
        }
        write();
        if spinning {
            self.resume();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn json_buffers_merge_objects() {
        let item = |payload: Value| Item {
            level: "standard",
            meta: Some(Meta::redact_false()),
            args: Vec::new(),
            payload: Some(payload),
        };
        let buffer = vec![item(json!({"a": 1})), item(json!({"b": 2}))];
        let merged = get_json_buffer(None, &buffer).unwrap();
        assert_eq!(merged, json!({"a": 1, "b": 2}));
    }

    #[test]
    fn array_of_objects_is_not_merged() {
        assert_eq!(get_array_or_object(&[json!([1]), json!([2])]), json!([1]));
    }

    struct Capture(Arc<Mutex<Vec<String>>>);

    impl Stream for Capture {
        fn write(&mut self, value: &str) {
            self.0.lock().unwrap().push(value.to_string());
        }
        fn cursor_to(&mut self, _x: u16) {}
        fn clear_line(&mut self, _dir: i32) {}
        fn is_tty(&self) -> bool {
            true
        }
    }

    #[test]
    fn tick_waits_200ms_then_advances_without_a_thread() {
        let out = Arc::new(Mutex::new(Vec::new()));
        let stream: SharedStream = Arc::new(Mutex::new(Box::new(Capture(out.clone()))));
        let progress = Progress::new(stream);
        progress.load(true, false);

        // Inside the grace period nothing is drawn.
        std::thread::sleep(Duration::from_millis(100));
        progress.tick();
        assert!(out.lock().unwrap().is_empty());

        // Past 200 ms the first frame appears.
        std::thread::sleep(Duration::from_millis(130));
        progress.tick();
        assert_eq!(out.lock().unwrap().len(), 1);

        // A tick one frame duration later redraws (frame index from elapsed).
        std::thread::sleep(Duration::from_millis(140));
        progress.tick();
        let drawn = out.lock().unwrap().clone();
        assert_eq!(drawn.len(), 2);
        assert!(["-", "\\", "|", "/"].contains(&drawn[1].as_str()));
    }
}
