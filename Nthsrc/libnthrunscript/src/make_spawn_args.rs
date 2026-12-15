// make_spawn_args.rs
// (was make-spawn-args.js)

use crate::set_path::set_path;
use std::collections::HashMap;

pub struct SpawnArgs {
    pub cmd: String,
    pub args: Vec<String>,
    pub env: HashMap<String, String>,
    pub cwd: String,
    /// `scriptShell`: `None` = the JS `true` (system shell), `Some(path)` =
    /// run the command through that shell.
    pub shell: Option<String>,
    pub stdio_string: Option<bool>,
    // NOTE: stdio is not carried here — it's consumed by run_script_pkg.rs
    // before this point. JS passes it into spawnOpts; we keep it on
    // RunScriptOptions and let run_script_pkg handle it directly.
}

pub struct MakeSpawnArgsInput {
    pub args: Vec<String>,
    pub bin_paths: Option<Vec<String>>,
    pub cmd: String,
    pub env: HashMap<String, String>,
    pub event: String,
    pub node_gyp: Option<String>,
    pub path: String,
    pub script_shell: Option<String>, // None = true in JS (use shell)
    pub stdio_string: Option<bool>,
}

pub fn make_spawn_args(options: MakeSpawnArgsInput) -> SpawnArgs {
    // Resolve node-gyp path — mirrors JS's three-branch logic exactly:
    // 1. caller passed nodeGyp explicitly
    // 2. env has npm_config_node_gyp (legacy standalone mode)
    // 3. default: resolve node-gyp/bin/node-gyp.js
    let npm_config_node_gyp = if let Some(ref ng) = options.node_gyp {
        ng.clone()
    } else if let Some(val) = options.env.get("npm_config_node_gyp") {
        val.clone()
    } else {
        // JS: require.resolve('node-gyp/bin/node-gyp.js')
        // FLAGGED: no require.resolve equivalent in Rust. Stubbed to a bare
        // name that will only work if node-gyp is on PATH. Real fix: resolve
        // from the executable's install prefix, same gap as node_gyp_bin_path()
        // in set_path.rs.
        "node-gyp".to_string()
    };

    // Merge process env + caller env + lifecycle vars, then set PATH
    let mut spawn_env: HashMap<String, String> = std::env::vars().collect();
    spawn_env.extend(options.env.clone());
    spawn_env.insert(
        "npm_package_json".to_string(),
        format!("{}/package.json", options.path),
        // JS: resolve(path, 'package.json') — using simple string join here.
        // On Windows this will produce forward slashes; use std::path::Path
        // if that matters.
    );
    spawn_env.insert("npm_lifecycle_event".to_string(), options.event.clone());
    spawn_env.insert("npm_lifecycle_script".to_string(), options.cmd.clone());
    spawn_env.insert("npm_config_node_gyp".to_string(), npm_config_node_gyp);

    set_path(&options.path, options.bin_paths.as_ref(), &mut spawn_env);

    // JS: `shell: scriptShell`, where `null`/absent means "use the system
    // shell". `run_script_pkg.rs` turns `Some(path)` into `[path, "-c", cmd]`
    // and `None` into `sh -c` / `cmd /c`.
    SpawnArgs {
        cmd: options.cmd,
        args: options.args,
        env: spawn_env,
        cwd: options.path,
        shell: options.script_shell,
        stdio_string: options.stdio_string,
    }
}
