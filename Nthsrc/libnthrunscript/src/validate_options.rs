// validate_options.rs
// (was validate-options.js)

// CHANGED from JS: validation is done at the type level where possible.
// JS throws TypeError at runtime for missing/wrong-type fields — Rust enforces
// most of that at compile time via the type system. What's left here is the
// runtime logic JS couldn't avoid: empty strings, None where Some is required.

#[derive(Debug)]
pub enum StdioMode {
    Pipe,
    Inherit,
    // JS also allows an array of stdio configs per fd — not ported.
    // Flagging: if that's ever needed, this enum needs an Array(Vec<String>) variant.
}

pub struct RunScriptOptions {
    pub event: String,
    pub path: String,
    pub script_shell: Option<String>, // None = use shell default (JS: scriptShell = true)
    pub env: std::collections::HashMap<String, String>,
    pub stdio: StdioMode,
    pub args: Vec<String>,
    pub cmd: Option<String>, // None = derive from pkg.scripts[event]
    pub pkg: Option<serde_json::Value>, // None = load from path/package.json
    pub bin_paths: Option<Vec<String>>,
    pub node_gyp: Option<String>,
    pub stdio_string: Option<bool>,
    pub signal_timeout: u64, // ms; default 500
}

impl Default for RunScriptOptions {
    fn default() -> Self {
        Self {
            event: String::new(),
            path: String::new(),
            script_shell: None,
            env: std::collections::HashMap::new(),
            stdio: StdioMode::Pipe,
            args: Vec::new(),
            cmd: None,
            pkg: None,
            bin_paths: None,
            node_gyp: None,
            stdio_string: None,
            signal_timeout: 500,
        }
    }
}

pub fn validate_options(opts: &RunScriptOptions) -> Result<(), String> {
    // JS: !event || typeof event !== 'string' — in Rust event is always a String,
    // so we only need to check it's non-empty.
    if opts.event.is_empty() {
        return Err("valid event not provided to runScript".to_string());
    }
    if opts.path.is_empty() {
        return Err("valid path not provided to runScript".to_string());
    }
    // script_shell: JS checks typeof !== 'string' when defined — Rust's Option<String>
    // already enforces that; nothing left to validate here.

    // JS also validates env, stdio, args, cmd — all enforced by Rust types.
    // No runtime checks needed for those.

    Ok(())
}
