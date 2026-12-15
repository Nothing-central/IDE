# libnthrunscript

Port of `@npmcli/run-script` for the `nth` toolchain.

Runs lifecycle scripts from a `package.json` file — `preversion`, `version`,
`postversion`, `install`, etc. — in a child process with the correct environment
and PATH set up.

## Usage

```rust
use libnthrunscript::{run_script, RunScriptOptions, StdioMode};
use std::collections::HashMap;

#[tokio::main]
async fn main() {
    let result = run_script(RunScriptOptions {
        event: "version".to_string(),
        path: "/path/to/package".to_string(),
        env: HashMap::new(),
        stdio: StdioMode::Pipe,
        args: vec![],
        cmd: None,
        pkg: None, // loads package.json from path automatically
        script_shell: None,
        bin_paths: None,
        node_gyp: None,
        stdio_string: None,
        signal_timeout: 500,
    })
    .await
    .unwrap();

    println!("exit code: {}", result.code);
}
```

## Files

| Rust file | Original JS file |
|---|---|
| `run_script.rs` | `run-script.js` |
| `run_script_pkg.rs` | `run-script-pkg.js` |
| `make_spawn_args.rs` | `make-spawn-args.js` |
| `package_envs.rs` | `package-envs.js` |
| `set_path.rs` | `set-path.js` |
| `signal_manager.rs` | `signal-manager.js` |
| `validate_options.rs` | `validate-options.js` |

## Known gaps

- `PackageJson.normalize()` is replaced with a bare `serde_json` parse — missing
  field normalization and defaults that the JS version applies.
- `proc-log` calls are stubbed to `eprintln!` throughout — no structured logging yet.
- `node-gyp-bin` path in `set_path.rs` resolves via `which` at runtime — the JS
  version resolves relative to `__dirname` at install time.
- Signal forwarding (`signal_manager.rs`) is unix-only. Windows has no `SIGTERM`
  equivalent and `SIGINT` handling there is not ported.
- `script_shell: Some(path)` runs as `[shell, "-c", cmd]` — the JS version passes
  `shell: scriptShell` directly to `@npmcli/promise-spawn` which handles more edge
  cases (quoting, escaping) than our tokio `Command` does.
