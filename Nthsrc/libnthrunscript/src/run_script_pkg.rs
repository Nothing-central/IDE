// run_script_pkg.rs
// (was run-script-pkg.js)

// run_script_pkg.rs
use crate::make_spawn_args::{make_spawn_args, MakeSpawnArgsInput};
use crate::package_envs::package_envs;
use crate::validate_options::StdioMode;
use serde_json::Value;
use std::collections::HashMap;
use tokio::process::Command;

#[cfg(unix)]
use std::os::unix::process::ExitStatusExt;

// inlined from @npmcli/node-gyp/index.js — it's 3 lines, not worth a crate
const DEFAULT_GYP_INSTALL_SCRIPT: &str = "node-gyp rebuild";

async fn is_node_gyp_package(path: &str) -> bool {
    tokio::fs::metadata(format!("{}/binding.gyp", path))
        .await
        .map(|m| m.is_file())
        .unwrap_or(false)
}

pub struct RunScriptPkgOptions {
    pub args: Vec<String>,
    pub bin_paths: Option<Vec<String>>,
    pub env: HashMap<String, String>,
    pub event: String,
    pub node_gyp: Option<String>,
    pub path: String,
    pub pkg: Value,
    pub script_shell: Option<String>,
    pub signal_timeout: u64,
    pub stdio: StdioMode,
    pub stdio_string: Option<bool>,
    pub cmd: Option<String>,
}

pub struct ScriptOutput {
    pub code: i32,
    pub signal: Option<String>,
    pub stdout: String,
    pub stderr: String,
}

pub async fn run_script_pkg(options: RunScriptPkgOptions) -> Result<ScriptOutput, String> {
    let scripts = options.pkg.get("scripts").and_then(|s| s.as_object());
    let gypfile = options.pkg.get("gypfile");

    // resolve the command to run — mirrors JS's three-branch logic exactly
    let cmd = if let Some(c) = options.cmd {
        Some(c)
    } else if let Some(script) = scripts.and_then(|s| s.get(&options.event)) {
        script.as_str().map(|s| s.to_string())
    } else if options.event == "install"
        && scripts.and_then(|s| s.get("install")).is_none()
        && scripts.and_then(|s| s.get("preinstall")).is_none()
        && gypfile != Some(&Value::Bool(false))
        && is_node_gyp_package(&options.path).await
    {
        Some(DEFAULT_GYP_INSTALL_SCRIPT.to_string())
    } else {
        None
    };

    // JS: if (!cmd) return { code: 0, signal: null }
    let cmd = match cmd {
        Some(c) => c,
        None => {
            return Ok(ScriptOutput {
                code: 0,
                signal: None,
                stdout: String::new(),
                stderr: String::new(),
            })
        }
    };

    // JS: proc-log notice when stdio === 'inherit'
    // owed: proc-log port — stubbed to eprintln for now, consistent with rest of codebase
    if matches!(options.stdio, StdioMode::Inherit) {
        let pkg_id = options.pkg.get("_id").and_then(|v| v.as_str()).unwrap_or("");
        if !pkg_id.is_empty() {
            eprintln!("notice run {} {}", pkg_id, options.event);
        } else {
            eprintln!("notice run {}", options.event);
        }
        let args_str = options.args.join(" ");
        eprintln!("notice run {}", format!("{} {}", cmd.trim(), args_str).trim());
    }

    let pkg_env = package_envs(&options.pkg);
    let mut merged_env = options.env.clone();
    merged_env.extend(pkg_env);

    let spawn_args = make_spawn_args(MakeSpawnArgsInput {
        args: options.args.clone(),
        bin_paths: options.bin_paths.clone(),
        cmd: cmd.clone(),
        env: merged_env,
        event: options.event.clone(),
        node_gyp: options.node_gyp.clone(),
        path: options.path.clone(),
        script_shell: options.script_shell.clone(),
        stdio_string: options.stdio_string,
    });

    // Build the command — if script_shell is Some, prepend [shell, "-c", cmd]
    // If None, use system shell (sh -c on unix, cmd /c on windows)
    let mut child = match spawn_args.shell {
        Some(ref shell) => {
            let mut c = Command::new(shell);
            c.arg("-c").arg(&spawn_args.cmd);
            c
        }
        None => {
            #[cfg(unix)]
            {
                let mut c = Command::new("sh");
                c.arg("-c").arg(&spawn_args.cmd);
                c
            }
            #[cfg(windows)]
            {
                let mut c = Command::new("cmd");
                c.args(["/c", &spawn_args.cmd]);
                c
            }
        }
    };

    child.args(&spawn_args.args);
    child.envs(&spawn_args.env);
    child.current_dir(&spawn_args.cwd);

    match options.stdio {
        StdioMode::Inherit => {
            child.stdin(std::process::Stdio::inherit());
            child.stdout(std::process::Stdio::inherit());
            child.stderr(std::process::Stdio::inherit());
        }
        StdioMode::Pipe => {
            child.stdin(std::process::Stdio::null());
            child.stdout(std::process::Stdio::piped());
            child.stderr(std::process::Stdio::piped());
        }
    }

    let mut spawned = child.spawn().map_err(|e| e.to_string())?;

    // register with signal_manager when stdio == inherit
    #[cfg(unix)]
    let pid = if matches!(options.stdio, StdioMode::Inherit) {
        let pid = spawned.id();
        crate::signal_manager::add(&spawned);
        pid
    } else {
        None
    };

    let output = spawned.wait_with_output().await.map_err(|e| e.to_string())?;

    // cleanup signal_manager registration
    #[cfg(unix)]
    if matches!(options.stdio, StdioMode::Inherit) {
        if let Some(p) = pid {
            crate::signal_manager::remove(p);
        }
    }

    // JS: catch signal, re-raise to self after signal_timeout ms
    // FLAGGED: re-raising a signal to the current process in Rust requires
    // libc::kill(libc::getpid(), sig) — only meaningful on unix. On Windows
    // signals don't work this way. Wired for unix only.
    #[cfg(unix)]
    if matches!(options.stdio, StdioMode::Inherit) {
        if let Some(signal) = output.status.signal() {
            tokio::time::sleep(std::time::Duration::from_millis(options.signal_timeout)).await;
            unsafe { libc::kill(libc::getpid(), signal); }
        }
    }

    let code = output.status.code().unwrap_or(1);

    Ok(ScriptOutput {
        code,
        signal: {
            #[cfg(unix)]
            { output.status.signal().map(|s| s.to_string()) }
            #[cfg(not(unix))]
            { None }
        },
        stdout: String::from_utf8_lossy(&output.stdout).to_string(),
        stderr: String::from_utf8_lossy(&output.stderr).to_string(),
    })
}
