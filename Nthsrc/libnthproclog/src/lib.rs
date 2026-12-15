//! Port of `proc-log@7.x`.
//!
//! `proc-log` is a thin wrapper around `process.emit(...)`: every call is an
//! event with a level and a variadic argument list, and the CLI installs
//! listeners (`lib/utils/display.js`, `lib/utils/log-file.js`, `lib/npm.js`)
//! that format and route them.
//!
//! Rust mapping, and the deviations it forces:
//!
//! * `process` is not global. The emitter below is a process-wide registry
//!   (`on`/`off`), which is the closest equivalent of `process.on`/`process.off`.
//! * JS's `...args` are `Vec<String>` here. Everything `lib/` logs is a string
//!   or is stringified by the caller; `IntoArgs` gives the ergonomics of the
//!   variadic call.
//! * `META` is a `Symbol` used as an object key on the last argument
//!   (`{ [META]: true, redact: false }`). Here it is the separate `Meta` struct
//!   carried on the emission. `redact: None` means "not specified", which is
//!   what JS's missing property means.
//! * `input.read()` returns a promise that the registered `read` listener
//!   resolves. Here the emission carries a one-shot responder closure. If no
//!   listener responds, the JS promise stays pending forever; a Rust call has to
//!   return, so an unanswered read returns `InputError::NoHandler` and the
//!   caller (utils/read-user-info.js) surfaces it.
//!
//! `log.LEVELS` / `output.LEVELS` / `time.KEYS` / `input.KEYS` are exposed as
//! constants with the same values.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

/// The four `output.LEVELS`.
pub const OUTPUT_LEVELS: [&str; 4] = ["standard", "error", "buffer", "flush"];
/// The ten `log.LEVELS`.
pub const LOG_LEVELS: [&str; 10] = [
    "notice", "error", "warn", "info", "verbose", "http", "silly", "timing", "pause", "resume",
];
/// `time.LEVELS`.
pub const TIME_LEVELS: [&str; 2] = ["start", "end"];
/// `input.LEVELS`.
pub const INPUT_LEVELS: [&str; 3] = ["start", "end", "read"];

/// The `{ [META]: true, ... }` argument shape from JS.
// FLAG: this was `Copy` until `json_error` (a JSON value) was added; a JSON
// value is not `Copy`, so code that read a `Meta` out of a shared place now
// needs `.clone()`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Meta {
    /// `redact: false` disables redaction for this call site.
    pub redact: Option<bool>,
    /// `silent: true` asks the input reader not to echo.
    pub silent: Option<bool>,
    /// `force: true` from `display.js` (level bypass).
    pub force: Option<bool>,
    /// `json: true/false` from `display.js` (per-call JSON mode).
    pub json: Option<bool>,
    /// `jsonError`: merged into `--json` output by `display.js`.
    pub json_error: Option<serde_json::Value>,
}

impl Meta {
    pub fn redact_false() -> Self {
        Meta {
            redact: Some(false),
            ..Meta::default()
        }
    }

    pub fn silent(silent: bool) -> Self {
        Meta {
            silent: Some(silent),
            ..Meta::default()
        }
    }
}

/// Which `process` event an emission belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Output,
    Log,
    Time,
    Input,
}

impl Event {
    pub fn name(self) -> &'static str {
        match self {
            Event::Output => "output",
            Event::Log => "log",
            Event::Time => "time",
            Event::Input => "input",
        }
    }
}

/// One-shot reply channel for `input.read`. `Err` carries the rejection value's
/// message, matching the `reject` callback the JS listener receives.
pub type Responder = Box<dyn FnOnce(Result<String, String>) + Send + Sync>;

/// The function a caller hands to `input.read`: in JS it is the first variadic
/// argument (`() => read(options)`) that the display layer invokes and awaits.
pub type ReadTask = Box<dyn FnOnce() -> Result<String, String> + Send>;

/// A single emitted event.
pub struct Emission {
    pub event: Event,
    /// The level string, e.g. `"standard"`, `"warn"`, `"start"`, `"read"`.
    pub level: &'static str,
    pub args: Vec<String>,
    pub meta: Option<Meta>,
    /// Only set for `input` / `read`.
    pub responder: Option<Responder>,
    /// Only set for `input` / `read`: the `p` argument of the JS handler.
    pub task: Option<ReadTask>,
    /// The object argument of an `output.buffer(obj)` call.
    ///
    /// FLAG: the JS buffer keeps the whole variadic argument list, objects
    /// included; the string-argument model here keeps only the single object
    /// that `display.js`'s JSON merge reads. Callers that buffer more than one
    /// object per call would lose the extras.
    pub payload: Option<serde_json::Value>,
}

impl Emission {
    fn new(event: Event, level: &'static str, args: Vec<String>, meta: Option<Meta>) -> Self {
        Emission {
            event,
            level,
            args,
            meta,
            responder: None,
            task: None,
            payload: None,
        }
    }
}

pub type Listener = std::sync::Arc<dyn Fn(&mut Emission) + Send + Sync>;

fn listeners() -> &'static Mutex<Vec<(u64, Listener)>> {
    static LISTENERS: OnceLock<Mutex<Vec<(u64, Listener)>>> = OnceLock::new();
    LISTENERS.get_or_init(|| Mutex::new(Vec::new()))
}

fn next_id() -> u64 {
    static ID: AtomicU64 = AtomicU64::new(1);
    ID.fetch_add(1, Ordering::Relaxed)
}

/// `process.on(event, listener)`. Returns the id needed by [`off`].
///
/// The listener receives `&mut Emission` so an `input` listener can take the
/// one-shot responder.
pub fn on(listener: Listener) -> u64 {
    let id = next_id();
    if let Ok(mut lock) = listeners().lock() {
        lock.push((id, listener));
    }
    id
}

/// Convenience form of [`on`] for the `Box::new(|e| ...)` shape.
pub fn on_fn<F>(listener: F) -> u64
where
    F: Fn(&mut Emission) + Send + Sync + 'static,
{
    on(std::sync::Arc::new(listener))
}

/// `process.off(event, listener)`.
pub fn off(id: u64) {
    if let Ok(mut lock) = listeners().lock() {
        lock.retain(|(existing, _)| *existing != id);
    }
}

/// `process.emit(event, ...)`. Synchronous, like Node's.
pub fn emit(emission: &mut Emission) {
    // Snapshot the listener list so a handler may add or remove handlers (as in
    // Node) without deadlocking or mutating the call order mid-emit.
    let snapshot: Vec<Listener> = match listeners().lock() {
        Ok(lock) => lock.iter().map(|(_, listener)| listener.clone()).collect(),
        Err(_) => return,
    };
    for listener in snapshot {
        listener(emission);
    }
}

/// `(...args)` coercion helper so call sites read like the JS ones.
pub trait IntoArgs {
    fn into_args(self) -> Vec<String>;
}

impl IntoArgs for String {
    fn into_args(self) -> Vec<String> {
        vec![self]
    }
}

impl IntoArgs for &str {
    fn into_args(self) -> Vec<String> {
        vec![self.to_string()]
    }
}

impl IntoArgs for Vec<String> {
    fn into_args(self) -> Vec<String> {
        self
    }
}

impl IntoArgs for &[&str] {
    fn into_args(self) -> Vec<String> {
        self.iter().map(|s| s.to_string()).collect()
    }
}

impl<const N: usize> IntoArgs for [&str; N] {
    fn into_args(self) -> Vec<String> {
        self.iter().map(|s| s.to_string()).collect()
    }
}

impl<const N: usize> IntoArgs for [String; N] {
    fn into_args(self) -> Vec<String> {
        self.into_iter().collect()
    }
}

impl<const N: usize> IntoArgs for &[&str; N] {
    fn into_args(self) -> Vec<String> {
        self.iter().map(|s| s.to_string()).collect()
    }
}

impl IntoArgs for &[String] {
    fn into_args(self) -> Vec<String> {
        self.to_vec()
    }
}

impl IntoArgs for () {
    fn into_args(self) -> Vec<String> {
        Vec::new()
    }
}

fn emit_simple(event: Event, level: &'static str, args: Vec<String>, meta: Option<Meta>) {
    let mut emission = Emission::new(event, level, args, meta);
    emit(&mut emission);
}

pub mod output {
    use super::*;

    pub fn standard<A: IntoArgs>(args: A) {
        emit_simple(Event::Output, "standard", args.into_args(), None);
    }

    pub fn error<A: IntoArgs>(args: A) {
        emit_simple(Event::Output, "error", args.into_args(), None);
    }

    pub fn buffer<A: IntoArgs>(args: A) {
        emit_simple(Event::Output, "buffer", args.into_args(), None);
    }

    pub fn flush<A: IntoArgs>(args: A) {
        emit_simple(Event::Output, "flush", args.into_args(), None);
    }

    /// The meta-carrying variants used by `utils/key-values.js` and
    /// `utils/open-url.js` (`{ [META]: true, redact: false }`).
    pub fn standard_with<A: IntoArgs>(args: A, meta: Meta) {
        emit_simple(Event::Output, "standard", args.into_args(), Some(meta));
    }

    pub fn buffer_with<A: IntoArgs>(args: A, meta: Meta) {
        emit_simple(Event::Output, "buffer", args.into_args(), Some(meta));
    }

    /// `output.buffer(obj, { [META]: true })` where `obj` is an object whose
    /// identity matters (`display.js` merges it into `--json` output).
    pub fn buffer_json(value: serde_json::Value, meta: Meta) {
        let mut emission = Emission::new(Event::Output, "buffer", Vec::new(), Some(meta));
        emission.payload = Some(value);
        emit(&mut emission);
    }
}

pub mod log {
    use super::*;

    macro_rules! log_fn {
        ($name:ident, $level:literal) => {
            pub fn $name<A: IntoArgs>(args: A) {
                emit_simple(Event::Log, $level, args.into_args(), None);
            }
        };
    }

    log_fn!(error, "error");
    log_fn!(notice, "notice");
    log_fn!(warn, "warn");
    log_fn!(info, "info");
    log_fn!(verbose, "verbose");
    log_fn!(http, "http");
    log_fn!(silly, "silly");
    log_fn!(timing, "timing");

    /// `log[level](...args, { [META]: ... })` — the port's explicit `Meta`.
    pub fn emit_with<A: IntoArgs>(level: &'static str, args: A, meta: Meta) {
        emit_simple(Event::Log, level, args.into_args(), Some(meta));
    }

    /// `log.pause()` emits the level with no arguments.
    pub fn pause() {
        emit_simple(Event::Log, "pause", Vec::new(), None);
    }

    /// `log.resume()` emits the level with no arguments.
    pub fn resume() {
        emit_simple(Event::Log, "resume", Vec::new(), None);
    }
}

pub mod time {
    use super::*;

    /// `time.start(name)` returns the `end` function in JS. The handle below is
    /// that function; call `.end()`, or just call [`end`] with the same name.
    pub struct EndHandle {
        name: String,
    }

    impl EndHandle {
        pub fn end(self) {
            end(&self.name);
        }
    }

    pub fn start(name: &str) -> EndHandle {
        emit_simple(Event::Time, "start", vec![name.to_string()], None);
        EndHandle {
            name: name.to_string(),
        }
    }

    pub fn end(name: &str) {
        emit_simple(Event::Time, "end", vec![name.to_string()], None);
    }
}

pub mod input {
    use super::*;

    pub fn start<A: IntoArgs>(args: A) {
        emit_simple(Event::Input, "start", args.into_args(), None);
    }

    pub fn end<A: IntoArgs>(args: A) {
        emit_simple(Event::Input, "end", args.into_args(), None);
    }

    /// `input.end(args, { [META]: true, silent })` — the meta-carrying form
    /// used by `display.js` when a silent prompt finishes.
    pub fn end_with<A: IntoArgs>(args: A, meta: Meta) {
        emit_simple(Event::Input, "end", args.into_args(), Some(meta));
    }

    /// `input.read(...args)` — emits `read` with a one-shot responder and waits
    /// for a listener to answer it.
    ///
    /// JS passes `resolve, reject` ahead of the caller's args; here they are the
    /// responder closure. The JS `p` argument (the function that performs the
    /// read) is `task`, because it cannot live in a `Vec<String>`.
    pub fn read<A: IntoArgs>(args: A, task: ReadTask) -> Result<String, InputError> {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut emission = Emission::new(Event::Input, "read", args.into_args(), None);
        let responder: Responder = Box::new(move |result| {
            let _ = tx.send(result);
        });
        emission.responder = Some(responder);
        emission.task = Some(task);
        emit(&mut emission);
        match rx.recv_timeout(std::time::Duration::from_secs(60 * 60)) {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(message)) => Err(InputError::Rejected(message)),
            Err(_) => Err(InputError::NoHandler),
        }
    }
}

/// Failure modes of [`input::read`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputError {
    /// No listener answered within the wait. In JS the promise would simply
    /// never settle; a Rust call cannot hang forever.
    NoHandler,
    /// The listener rejected with this message.
    Rejected(String),
}

impl std::fmt::Display for InputError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            InputError::NoHandler => write!(f, "no input handler registered"),
            InputError::Rejected(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for InputError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_events_reach_listeners() {
        let seen = std::sync::Arc::new(Mutex::new(Vec::<String>::new()));
        let sink = seen.clone();
        let id = on_fn(move |e| {
            if e.event == Event::Output {
                sink.lock().unwrap().push(format!("{}:{}", e.level, e.args.join(" ")));
            }
        });
        output::standard(&["hello", "world"]);
        assert_eq!(seen.lock().unwrap().as_slice(), ["standard:hello world"]);
        off(id);
        output::standard("ignored");
        assert_eq!(seen.lock().unwrap().len(), 1);
    }

    #[test]
    fn read_is_answered_by_a_listener() {
        let id = on_fn(|e| {
            let task = e.task.take();
            let result = match task {
                Some(task) => task(),
                None => Ok("42".to_string()),
            };
            if let Some(respond) = e.responder.take() {
                respond(result);
            }
        });
        assert_eq!(
            input::read("Enter OTP: ", Box::new(|| Ok("42".to_string()))).unwrap(),
            "42"
        );
        off(id);
    }
}
