// run_script.rs
// (was run-script.js)

use crate::run_script_pkg::{run_script_pkg, RunScriptPkgOptions, ScriptOutput};
use crate::validate_options::{validate_options, RunScriptOptions};
use std::path::Path;

pub async fn run_script(options: RunScriptOptions) -> Result<ScriptOutput, String> {
    validate_options(&options)?;

    let pkg = match options.pkg {
        Some(p) => p,
        None => {
            // JS: const { content: pkg } = await PackageJson.normalize(options.path)
            // Read and parse package.json from options.path
            let pkg_path = Path::new(&options.path).join("package.json");
            let raw = tokio::fs::read_to_string(&pkg_path)
                .await
                .map_err(|e| format!("failed to read package.json: {}", e))?;
            serde_json::from_str(&raw)
                .map_err(|e| format!("failed to parse package.json: {}", e))?
            // FLAGGED: JS uses PackageJson.normalize() which does more than
            // just parse — it fills in missing fields, normalizes bin, etc.
            // We're doing a bare parse here. If normalize behavior is needed
            // (e.g. defaulting missing scripts/bin fields) that's a gap.
        }
    };

    run_script_pkg(RunScriptPkgOptions {
        args: options.args,
        bin_paths: options.bin_paths,
        env: options.env,
        event: options.event,
        node_gyp: options.node_gyp,
        path: options.path,
        pkg,
        script_shell: options.script_shell,
        signal_timeout: options.signal_timeout,
        stdio: options.stdio,
        stdio_string: options.stdio_string,
        cmd: options.cmd,
    })
    .await
}
