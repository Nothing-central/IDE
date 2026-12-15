// lib.rs
// libnthrunscript — port of @npmcli/run-script

pub mod make_spawn_args;
pub mod package_envs;
pub mod run_script;
pub mod run_script_pkg;
pub mod set_path;
pub mod signal_manager;
pub mod validate_options;

// public API — mirrors @npmcli/run-script's exports:
// module.exports = runScript (the default export is just runScript)
pub use run_script::run_script;

// re-export the options and output types callers need to build a call
pub use run_script_pkg::ScriptOutput;
pub use validate_options::{RunScriptOptions, StdioMode};
