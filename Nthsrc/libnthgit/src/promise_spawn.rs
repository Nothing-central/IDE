// promise_spawn.rs
use crate::escape;
use std::collections::HashMap;
use std::process::Stdio;
use tokio::process::Command;

pub enum Output {
    Bytes(Vec<u8>),
    Text(String),
}

pub struct SpawnOpts {
    pub shell: Option<ShellOpt>,
    pub stdio_string: bool,
    pub cwd: Option<String>,
    pub env: Option<HashMap<String, String>>,
}

pub enum ShellOpt {
    PlatformDefault, // JS: opts.shell === true
    Path(String),    // JS: opts.shell === "/some/shell"
}

pub struct SpawnResult {
    pub cmd: String,
    pub args: Vec<String>,
    pub code: Option<i32>,
    pub signal: Option<String>,
    pub stdout: Option<Output>,
    pub stderr: Option<Output>,
    pub extra: HashMap<String, String>,
}

#[derive(Debug)]
pub struct SpawnError {
    pub message: String,
    pub cmd: String,
    pub args: Vec<String>,
    pub code: Option<i32>,
    pub signal: Option<String>,
}

pub async fn promise_spawn(
    cmd: &str,
    args: &[String],
    opts: &SpawnOpts,
    extra: HashMap<String, String>,
) -> Result<SpawnResult, SpawnError> {
    if opts.shell.is_some() {
        return spawn_with_shell(cmd, args, opts, extra).await;
    }

    let mut command = Command::new(cmd);
    command.args(args);
    command.stdout(Stdio::piped());
    command.stderr(Stdio::piped());

    if let Some(cwd) = &opts.cwd {
        command.current_dir(cwd);
    }
    if let Some(env) = &opts.env {
        command.envs(env);
    }

    // DESIGN CHOICE, not silently picked: the original JS exposes proc.stdin and
    // proc.process on the returned promise, so a caller can stream input to the
    // running process WHILE it's still executing, and inspect/signal it directly.
    // This port instead uses a single .output() call, which spawns, waits for
    // the whole process to finish, and only then returns captured stdout/stderr.
    // That's simpler and covers every current caller in libnthgit (git commands
    // that don't need interactive stdin), but it means: no live stdin writing,
    // no access to the child while running, no early-kill support. If any future
    // nth code needs those (likely for `nth exec` running arbitrary npx-style
    // binaries interactively), this function needs rewriting to use
    // Command::spawn() + manual async reads instead of Command::output().
    let output = command.output().await.map_err(|e| SpawnError {
        message: e.to_string(),
        cmd: cmd.to_string(),
        args: args.to_vec(),
        code: None,
        signal: None,
    })?;

    let code = output.status.code();
    let signal = None; // Rust's ExitStatus doesn't expose signal name directly on
                       // all platforms the way Node's child_process does; would need
                       // std::os::unix::process::ExitStatusExt on unix specifically.

    let stdout = Some(wrap_output(output.stdout, opts.stdio_string));
    let stderr = Some(wrap_output(output.stderr, opts.stdio_string));

    if code.unwrap_or(0) != 0 || signal.is_some() {
        return Err(SpawnError {
            message: "command failed".to_string(),
            cmd: cmd.to_string(),
            args: args.to_vec(),
            code,
            signal,
        });
    }

    Ok(SpawnResult {
        cmd: cmd.to_string(),
        args: args.to_vec(),
        code,
        signal,
        stdout,
        stderr,
        extra,
    })
}

fn wrap_output(bytes: Vec<u8>, stdio_string: bool) -> Output {
    if stdio_string {
        Output::Text(String::from_utf8_lossy(&bytes).trim().to_string())
    } else {
        Output::Bytes(bytes)
    }
}

async fn spawn_with_shell(
    cmd: &str,
    args: &[String],
    opts: &SpawnOpts,
    extra: HashMap<String, String>,
) -> Result<SpawnResult, SpawnError> {
    let shell_path = match &opts.shell {
        Some(ShellOpt::Path(p)) => p.clone(),
        Some(ShellOpt::PlatformDefault) | None => {
            if cfg!(windows) {
                std::env::var("ComSpec").unwrap_or_else(|_| "cmd.exe".to_string())
            } else {
                "sh".to_string()
            }
        }
    };

    let is_cmd = shell_path.to_lowercase().ends_with("cmd.exe")
        || shell_path.to_lowercase().ends_with("cmd");

    let mut script = cmd.to_string();
    let mut real_args: Vec<String> = Vec::new();

    if is_cmd {
        // double-escaping detection (is the target a .cmd/.bat shim, needing extra
        // escaping) — JS does a `which.sync` lookup here to check the resolved
        // executable's extension. Not ported: `which` crate lookup logic for this
        // specific case is skipped, defaulting double_escape to false always.
        // Flagged: this means .cmd/.bat script targets on Windows may be
        // under-escaped compared to the original. Low priority unless nth
        // specifically targets Windows batch-file execution.
        let double_escape = false;

        for arg in args {
            script.push(' ');
            script.push_str(&escape::cmd(arg, double_escape));
        }
        real_args.push("/d".to_string());
        real_args.push("/s".to_string());
        real_args.push("/c".to_string());
        real_args.push(script);
        // windowsVerbatimArguments equivalent not set — tokio::process::Command
        // has no direct equivalent flag; Windows verbatim-arg handling differs
        // from Node's child_process internals here. Flagged, not resolved.
    } else {
        for arg in args {
            script.push(' ');
            script.push_str(&escape::sh(arg));
        }
        real_args.push("-c".to_string());
        real_args.push(script);
    }

    let inner_opts = SpawnOpts {
        shell: None,
        stdio_string: opts.stdio_string,
        cwd: opts.cwd.clone(),
        env: opts.env.clone(),
    };

    Box::pin(promise_spawn(&shell_path, &real_args, &inner_opts, extra)).await
}

// `open()` — opens a URL/file with the OS's default application (browser, etc).
// NOT ported: this function has no current caller anywhere in libnthgit or
// libnthversion. It exists in the original package for things like `npm repo`
// (opens a package's repo URL in your browser) — a real nth feature eventually,
// but not blocking anything right now. Flagging as deliberately skipped, not
// forgotten, until nth has an equivalent command that needs it.
