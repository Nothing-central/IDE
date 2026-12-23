//! Port of `lib/utils/timers.js`.
//!
//! The JS class extends `EventEmitter`, but nothing in `lib/` emits on it; it is
//! an `EventEmitter` only because it was convenient. The port keeps the
//! behaviour that matters: it subscribes to proc-log's `time` events, tracks
//! unfinished timers, and optionally writes `timing.json` at the end of a run.
//!
//! `#unfinished` is a `Map` (insertion-ordered); `#finished` is a plain object
//! (integer-like keys would reorder in JS, but timer names are command names, so
//! a `BTreeMap` is equivalent in practice and stable).

use libnthproclog::{log, time, Emission, Event};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

const INITIAL_TIMER: &str = "nth";

#[derive(Debug, Default)]
struct State {
    file: Option<String>,
    timing: bool,
    unfinished: BTreeMap<String, u128>,
    finished: BTreeMap<String, u128>,
    started: u128,
}

/// `class Timers`
pub struct Timers {
    state: Arc<Mutex<State>>,
    listener: Mutex<Option<u64>>,
}

fn now_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

impl Timers {
    /// `constructor () { super(); this.on(); time.start(INITIAL_TIMER); this.started = ... }`
    pub fn new() -> Self {
        let timers = Timers {
            state: Arc::new(Mutex::new(State::default())),
            listener: Mutex::new(None),
        };
        timers.on();
        time::start(INITIAL_TIMER);
        timers
    }

    /// `on () { process.on('time', this.#timeHandler) }`
    pub fn on(&self) {
        let state = self.state.clone();
        let id = libnthproclog::on_fn(move |emission: &mut Emission| {
            if emission.event != Event::Time {
                return;
            }
            let name = match emission.args.first() {
                Some(name) => name.clone(),
                None => return,
            };
            let mut state = match state.lock() {
                Ok(lock) => lock,
                Err(_) => return,
            };
            let now = now_ms();
            match emission.level {
                "start" => {
                    state.unfinished.insert(name.clone(), now);
                    if name == INITIAL_TIMER && state.started == 0 {
                        state.started = now;
                    }
                }
                "end" => {
                    if let Some(start) = state.unfinished.get(&name).copied() {
                        let ms = now.saturating_sub(start);
                        state.finished.insert(name.clone(), ms);
                        state.unfinished.remove(&name);
                        drop(state);
                        log::timing(vec![name, format!("Completed in {ms}ms")]);
                    } else {
                        drop(state);
                        log::silly(vec![
                            "timing".to_string(),
                            format!("Tried to end timer that doesn't exist: {name}"),
                        ]);
                    }
                }
                _ => {}
            }
        });
        *self.listener.lock().unwrap() = Some(id);
        // `this.started = this.#unfinished.get(INITIAL_TIMER)` runs in the
        // constructor after time.start; recompute it here for the same reason.
        let mut state = self.state.lock().unwrap();
        if let Some(start) = state.unfinished.get(INITIAL_TIMER).copied() {
            state.started = start;
        }
    }

    /// `off () { process.off('time', this.#timeHandler) }`
    pub fn off(&self) {
        if let Some(id) = self.listener.lock().unwrap().take() {
            libnthproclog::off(id);
        }
    }

    /// `load ({ path, timing } = {})`
    ///
    /// `#file = \`${path}timing.json\`` is string concatenation in JS, not a path
    /// join; `path` is expected to carry its trailing separator.
    pub fn load(&self, path: &str, timing: bool) {
        let mut state = self.state.lock().unwrap();
        state.timing = timing;
        state.file = Some(format!("{path}timing.json"));
    }

    /// `finish (metadata)`
    pub fn finish(&self, metadata: Option<serde_json::Value>) {
        time::end(INITIAL_TIMER);

        let (unfinished, timing, file) = {
            let state = self.state.lock().unwrap();
            (state.unfinished.clone(), state.timing, state.file.clone())
        };

        for (name, timer) in &unfinished {
            log::silly(vec![
                "unfinished nth timer".to_string(),
                name.clone(),
                timer.to_string(),
            ]);
        }

        if !timing {
            // Not in timing mode, nothing else to do here
            return;
        }

        let Some(file) = file else {
            return;
        };

        match self.write_file(metadata) {
            Ok(()) => log::info(vec![
                "timing".to_string(),
                format!("Timing info written to: {file}"),
            ]),
            Err(e) => log::warn(vec![
                "timing".to_string(),
                format!("could not write timing file: {e}"),
            ]),
        }
    }

    /// `#writeFile (metadata)`
    fn write_file(&self, metadata: Option<serde_json::Value>) -> std::io::Result<()> {
        let state = self.state.lock().unwrap();
        let global_start = state.started;
        let global_end = state.finished.get(INITIAL_TIMER).copied().unwrap_or(0);

        let mut content = serde_json::Map::new();
        if let Some(metadata) = metadata {
            content.insert("metadata".to_string(), metadata);
        }

        let mut timers = serde_json::Map::new();
        for (name, ms) in &state.finished {
            timers.insert(name.clone(), serde_json::json!(ms));
        }
        content.insert("timers".to_string(), serde_json::Value::Object(timers));

        // add any unfinished timers with their relative start/end
        let mut unfinished = serde_json::Map::new();
        for (name, start) in &state.unfinished {
            unfinished.insert(
                name.clone(),
                serde_json::json!([
                    start.saturating_sub(global_start),
                    global_end.saturating_sub(global_start)
                ]),
            );
        }
        content.insert(
            "unfinishedTimers".to_string(),
            serde_json::Value::Object(unfinished),
        );

        let body = format!("{}\n", serde_json::Value::Object(content));
        let file = state.file.clone().unwrap_or_default();
        drop(state);
        std::fs::write(file, body)
    }
}

impl Default for Timers {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Timers {
    fn drop(&mut self) {
        // The JS object keeps its listener until the process ends; dropping the
        // last owner here must not leave a dangling listener behind.
        if let Ok(mut listener) = self.listener.lock() {
            if let Some(id) = listener.take() {
                libnthproclog::off(id);
            }
        }
    }
}
