//! Port of `lib/npm.js`.
//!
//! The class owns config, the display layer, argv and command dispatch.
//!
//! FLAG (`lib/utils/log-file.js`, `lib/utils/timers.js`): both modules are
//! required by `Npm` in JS. Neither is ported yet, so this port does not write
//! `_logs/*.log` files and `--timing` has no file output. `logPath`,
//! `logFiles` and `exitErrorMessage()` are kept so the exit handler can still
//! print the same shapes; they report "no files" instead of listing them.
//!
//! FLAG (`lib/utils/error-message.js`): `#getError()` formats EACCES, EJSONPARSE
//! and friends. That module is not ported, so errors reach the exit handler
//! with their plain message. The log-file attachment part of `#getError()` is
//! also gone with `LogFile`.
//!
//! FLAG (`@npmcli/package-json`): `#handleError()` reads the local package for
//! a friendlier message. Not ported, so that lookup is skipped (and
//! `localPackage` is `None`).
//!
//! FLAG: JS `process.title`, `process.env.COLOR` and `process.env.npm_command`
//! are process globals. The first has no Rust equivalent (setting the title is
//! not possible portably); the other two are set through `std::env`.

use crate::base_cmd::BaseCommand;
use crate::process::Process;
use crate::utils::cmd_list::{deref, COMMANDS};
use crate::utils::display::{Display, LoadOptions, StdStream};
use libnthconfig::{Config, ConfigOptions, Map, Value};
use libnthfetch::FetchOpts;
use libnthproclog::{log, output};
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The nth release version.
pub const VERSION: &str = crate::VERSION;
/// The npm compatibility version mirrored from `cli-latest`.
pub const NPM_COMPAT_VERSION: &str = crate::NPM_COMPAT_VERSION;

/// An `Error` from the CLI. The JS code carries ad-hoc properties on errors
/// (`code`, `exitCode`, `suppressError`, `usage`); this is that bag.
#[derive(Debug)]
pub struct NpmError {
    pub message: String,
    pub code: Option<String>,
    pub exit_code: Option<i32>,
    pub suppress_error: bool,
    kind: NpmErrorKind,
}

#[derive(Debug, PartialEq, Eq)]
pub enum NpmErrorKind {
    General,
    Usage,
}

impl NpmError {
    pub fn new(message: impl Into<String>, code: Option<&str>, kind: NpmErrorKind) -> Self {
        NpmError {
            message: message.into(),
            code: code.map(str::to_string),
            exit_code: None,
            suppress_error: false,
            kind,
        }
    }

    pub fn general(message: impl Into<String>) -> Self {
        NpmError::new(message, None, NpmErrorKind::General)
    }

    pub fn coded(message: impl Into<String>, code: &str) -> Self {
        NpmError::new(message, Some(code), NpmErrorKind::General)
    }

    pub fn from_config(err: libnthconfig::ConfigError) -> Self {
        NpmError {
            message: err.message,
            code: err.code,
            exit_code: None,
            suppress_error: false,
            kind: NpmErrorKind::General,
        }
    }

    pub fn from_fetch(err: libnthfetch::FetchError) -> Self {
        NpmError::general(err.to_string())
    }

    pub fn is_usage(&self) -> bool {
        self.kind == NpmErrorKind::Usage
    }
}

impl fmt::Display for NpmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for NpmError {}

/// `return { exec: true, command, args }`
pub struct LoadResult {
    pub exec: bool,
    pub command: Option<String>,
    pub args: Vec<String>,
}

pub struct Npm {
    pub config: Config,
    pub display: Display,
    pub argv: Vec<String>,
    pub update_notification: Option<String>,
    pub loaded: bool,
    command: Option<String>,
    npm_root: PathBuf,
    title: String,
}

fn value_str(value: &Value) -> Option<&str> {
    value.as_str()
}

fn value_bool(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => s != "false" && !s.is_empty(),
        Some(Value::Number(n)) => *n != 0.0,
        _ => false,
    }
}

impl Npm {
    /// `constructor({ stdout, stderr, npmRoot, argv, excludeNpmCwd })`
    pub fn new(process: &Process) -> Self {
        let npm_root = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));

        let (stdout_tty, stderr_tty) = terminal_info(process);
        let display = Display::new(
            Box::new(StdStream::new(std::io::stdout(), stdout_tty)),
            Box::new(StdStream::new(std::io::stderr(), stderr_tty)),
        );

        // JS `process.argv` is [node, npmCli, ...args]; Config slices the
        // first two. Rust `args()` starts at the binary, so synthesize the
        // missing node slot.
        let mut argv = vec![
            std::env::current_exe()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|_| "node".to_string()),
            "nth".to_string(),
        ];
        argv.extend(process.argv.iter().skip(1).cloned());

        let startup_trace = std::env::var_os("NTH_STARTUP_TRACE").is_some_and(|value| value == "1");
        let t_new = std::time::Instant::now();
        let options = ConfigOptions {
            definitions: libnthconfig::definitions::definitions(),
            shorthands: libnthconfig::definitions::DefinitionSet::shorthands(),
            flatten: libnthconfig::flatten,
            argv: argv.clone(),
            npm_path: npm_root.clone(),
            cwd: std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
            // JS passes `nerfDarts` from the definitions module; without it
            // scoped auth keys such as `//host/:_authToken` look unknown.
            nerf_darts: libnthconfig::definitions::DefinitionSet::nerf_darts()
                .into_iter()
                .map(str::to_string)
                .collect(),
            env: std::env::vars().collect(),
            platform: if cfg!(windows) {
                "win32".to_string()
            } else if cfg!(target_os = "macos") {
                "darwin".to_string()
            } else {
                "linux".to_string()
            },
            exec_path: std::env::current_exe().unwrap_or_else(|_| PathBuf::from("")),
            exclude_npm_cwd: false,
            warn: false,
        };
        let t_options = std::time::Instant::now();
        let config = Config::new(options);
        if startup_trace {
            eprintln!(
                "startup options={:.2}ms config_new={:.2}ms",
                (t_options - t_new).as_secs_f64() * 1000.0,
                t_options.elapsed().as_secs_f64() * 1000.0
            );
        }

        Npm {
            config,
            display,
            argv: Vec::new(),
            update_notification: None,
            loaded: false,
            command: None,
            npm_root,
            title: "nth".to_string(),
        }
    }

    /// `async load()` — JS wraps `#load()` in `time.start()` and funnels
    /// errors through `#handleError()`. Same order here, with `#handleError`
    /// reduced to `finish()` (see the file header).
    pub async fn load(&mut self) -> Result<LoadResult, NpmError> {
        let result = self.load_inner();
        match result {
            Ok(result) => Ok(result),
            Err(err) => {
                self.report_error(&err);
                self.finish(Some(&err));
                Err(err)
            }
        }
    }

    fn load_inner(&mut self) -> Result<LoadResult, NpmError> {
        let startup_trace = std::env::var_os("NTH_STARTUP_TRACE").is_some_and(|value| value == "1");
        let t_load = std::time::Instant::now();
        self.config.load().map_err(NpmError::from_config)?;
        if startup_trace {
            eprintln!(
                "startup config_load={:.2}ms",
                t_load.elapsed().as_secs_f64() * 1000.0
            );
        }

        // npm --versions
        let versions = self.config.get_in("versions", "cli");
        if value_bool(Some(&versions)) {
            self.argv = vec!["version".to_string()];
            self.config.set("usage", Value::Bool(false), "cli");
        } else {
            self.argv = self.config.parsed_argv().to_vec();
        }

        let command_arg = if self.argv.is_empty() {
            None
        } else {
            Some(self.argv.remove(0))
        };

        let loglevel = self.config.get("loglevel");
        let stdout_color = self.color();
        let stderr_color = self.log_color();
        let timing = value_bool(Some(&self.config.get("timing")));
        let unicode = value_bool(Some(&self.config.get("unicode")));
        let progress = value_bool(self.config.flat().get("progress"));
        let json = value_bool(Some(&self.config.get("json")));
        let heading = self.config.get("heading");
        self.display.load(LoadOptions {
            loglevel: value_str(&loglevel).unwrap_or("notice").to_string(),
            stdout_color,
            stderr_color,
            timing,
            unicode,
            progress,
            json,
            heading: value_str(&heading).unwrap_or("").to_string(),
        });

        std::env::set_var("COLOR", if self.color() { "1" } else { "0" });

        // nth -v
        if value_bool(Some(&self.config.get_in("version", "cli"))) {
            output::standard(crate::version_string());
            self.loaded = true;
            return Ok(LoadResult {
                exec: false,
                command: None,
                args: Vec::new(),
            });
        }

        let extension_file = self.config.get("extension-file");
        if !matches!(&extension_file, Value::Null | Value::Undefined) {
            let where_ = self.config.find("extension-file").unwrap_or_default();
            if !["cli", "project", "default"].contains(&where_.as_str()) {
                return Err(NpmError::coded(
                    format!("`extension-file` may only be set in project config or on the command line, not from {where_} config"),
                    "ENPMEXTENSIONCONFIG",
                ));
            }
        }

        // mkdir this separately since the logs dir can be set to a different location.
        let cache = self.cache();
        if let Err(e) = std::fs::create_dir_all(&cache) {
            log::verbose(vec![
                "cache".to_string(),
                format!("could not create cache: {e}"),
            ]);
        }

        if self
            .config
            .get("logs-max")
            .as_f64()
            .is_some_and(|n| n > 0.0)
        {
            if let Err(e) = std::fs::create_dir_all(self.logs_dir()) {
                log::verbose(vec![
                    "logfile".to_string(),
                    format!("could not create logs-dir: {e}"),
                ]);
            }
        }

        // `time.start('npm:load:setTitle', ...)`
        let remain = self.config.parsed_argv().to_vec();
        let cooked = self.config.parsed_argv().to_vec();
        let redacted_remain = libnthredact::redact_log_args(&remain);
        self.title = std::iter::once("nth".to_string())
            .chain(redacted_remain)
            .collect::<Vec<_>>()
            .join(" ")
            .trim()
            .to_string();
        let argv_clean = libnthredact::redact_log_args(&cooked);
        log::verbose(vec!["title".to_string(), self.title.clone()]);
        log::verbose(vec![
            "argv".to_string(),
            argv_clean
                .iter()
                .map(|a| serde_json::to_string(a).unwrap_or_default())
                .collect::<Vec<_>>()
                .join(" "),
        ]);

        let config_scope = self.config.get("scope");
        if let Some(scope) = value_str(&config_scope) {
            if !scope.is_empty() && !scope.starts_with('@') {
                let where_ = self.config.find("scope").unwrap_or_else(|| "cli".into());
                self.config
                    .set("scope", Value::String(format!("@{scope}")), &where_);
            }
        }

        if value_bool(Some(&self.config.get("force"))) {
            log::warn(vec![
                "using --force".to_string(),
                "Recommended protections disabled.".to_string(),
            ]);
        }

        self.loaded = true;
        Ok(LoadResult {
            exec: true,
            command: command_arg,
            args: self.argv.clone(),
        })
    }

    /// `async exec(cmd, args = this.argv)` — dispatch through `Npm.cmd`.
    ///
    /// FLAG: `Npm.cmd` requires `./commands/<name>`. Only the ported modules
    /// exist here; every other known command name fails with `ENOTPORTED`
    /// instead of "Unknown command".
    pub async fn exec(&mut self, cmd: &str, args: &[String]) -> Result<(), NpmError> {
        let Some(canonical) = deref(cmd) else {
            return Err(NpmError::coded(
                format!("Unknown command {cmd}"),
                "EUNKNOWNCOMMAND",
            ));
        };

        let command: Option<BaseCommand> = match canonical.as_str() {
            "cache" => Some(crate::commands::cache::COMMAND),
            "config" => Some(crate::commands::config::COMMAND),
            "exec" => Some(crate::commands::exec::COMMAND),
            "install" => Some(crate::commands::install::COMMAND),
            "pack" => Some(crate::commands::pack::COMMAND),
            "prefix" => Some(crate::commands::prefix::COMMAND),
            "ping" => Some(crate::commands::ping::COMMAND),
            "uninstall" => Some(crate::commands::uninstall::COMMAND),
            _ => None,
        };
        let Some(command) = command else {
            return Err(NpmError::coded(
                format!(
                    "The `{canonical}` command is not ported yet. Ported commands: {}.",
                    [
                        "cache",
                        "config",
                        "exec",
                        "install",
                        "pack",
                        "ping",
                        "prefix",
                        "uninstall"
                    ]
                    .join(", ")
                ),
                "ENOTPORTED",
            ));
        };

        if self.command.is_none() {
            self.command = Some(command.name.to_string());
            std::env::set_var("npm_command", command.name);
        }

        command.validate_cli(&mut self.config)?;

        let result = match canonical.as_str() {
            "cache" => crate::commands::cache::exec(self, args).await,
            "config" => crate::commands::config::exec(self, args).await,
            "exec" => crate::commands::exec::exec(self, args).await,
            "install" => crate::commands::install::exec(self, args).await,
            "pack" => crate::commands::pack::exec(self, args).await,
            "prefix" => crate::commands::prefix::exec(self),
            "ping" => crate::commands::ping::exec(self).await,
            "uninstall" => crate::commands::uninstall::exec(self, args).await,
            _ => unreachable!(),
        };

        // `exec()` in JS always ends in `#handleError(err)`, which formats the
        // error and calls `finish()`. Early errors (unknown/unported command)
        // are reported by `entry.rs`; this covers the success flush for
        // `--json` buffers.
        if result.is_ok() {
            self.finish(None);
        }
        result
    }

    /// `#getError()` / `outputError()` — the JS error formatter is not ported
    /// (see the file header). This emits the parts that matter to a reader:
    /// the `code` line followed by the message. The `--json` error shape is
    /// left to `finish()` once `error-message.js` lands.
    pub fn report_error(&self, err: &NpmError) {
        if let Some(code) = &err.code {
            log::error(vec!["code".to_string(), code.clone()]);
        }
        if !err.message.is_empty() {
            for line in err.message.split('\n') {
                log::error(vec![String::new(), line.to_string()]);
            }
        }
    }

    /// `logFiles` — `LogFile` is not ported, so the list is always empty.
    /// FLAG: callers must not print `exitErrorMessage()` as if a write failed.
    pub fn log_files(&self) -> &'static [String] {
        &[]
    }

    /// `finish(err)` — no timers and no log file in this port, so what is left
    /// is the final output flush (including the JSON error payload slot).
    pub fn finish(&mut self, err: Option<&NpmError>) {
        let _ = err;
        output::flush(());
    }

    /// `unload()`
    pub fn unload(&mut self) {
        self.display.off();
    }

    /// `exitErrorMessage()`
    pub fn exit_error_message(&self) -> String {
        let logs_max = self.config.get("logs-max");
        if logs_max.as_f64().is_some_and(|n| n <= 0.0) {
            return format!(
                "Log files were not written due to the config logs-max={}",
                logs_max.as_f64().unwrap_or(0.0)
            );
        }
        format!(
            "Log files were not written due to an error writing to the directory: {}\nYou can rerun the command with `--loglevel=verbose` to see the logs in your terminal",
            self.logs_dir().display()
        )
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn version(&self) -> &'static str {
        VERSION
    }

    pub fn command(&self) -> Option<&str> {
        self.command.as_deref()
    }

    /// `get flatOptions ()`
    pub fn flat_options(&mut self) -> Map {
        let mut flat = self.config.flat();
        flat.insert(
            "nodeVersion".to_string(),
            Value::String(libnthinstallchecks::node_version().unwrap_or_else(|| "v0.0.0".into())),
        );
        flat.insert(
            "npmVersion".to_string(),
            Value::String(NPM_COMPAT_VERSION.to_string()),
        );
        if let Some(command) = &self.command {
            flat.insert("npmCommand".to_string(), Value::String(command.clone()));
        }
        flat
    }

    /// Build the `npm-registry-fetch` options bag that JS spreads from
    /// `flatOptions`. FLAG: only the fields `libnthfetch::FetchOpts` models are
    /// mapped; cache/session/retry knobs have no counterpart there.
    pub fn fetch_options(&mut self) -> FetchOpts {
        let flat = self.flat_options();
        let get_str = |key: &str| flat.get(key).and_then(value_str).map(str::to_string);

        let config = flat
            .iter()
            .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
            .collect();

        FetchOpts {
            registry: get_str("registry"),
            timeout: flat
                .get("fetch-timeout")
                .and_then(Value::as_f64)
                .map(|ms| Duration::from_millis(ms as u64)),
            npm_command: self.command.clone(),
            strict_ssl: !matches!(flat.get("strict-ssl"), Some(Value::Bool(false))),
            ca: get_str("ca"),
            cert: get_str("certificate"),
            key: get_str("key"),
            proxy: get_str("proxy"),
            https_proxy: get_str("https-proxy"),
            no_proxy: get_str("noproxy"),
            config,
            ..FetchOpts::default()
        }
    }

    pub fn color(&mut self) -> bool {
        let flat = self.flat_options();
        value_bool(flat.get("color"))
    }

    pub fn log_color(&mut self) -> bool {
        let flat = self.flat_options();
        value_bool(flat.get("logcolor"))
    }

    pub fn silent(&mut self) -> bool {
        let flat = self.flat_options();
        value_bool(flat.get("silent"))
    }

    pub fn global(&mut self) -> bool {
        value_bool(Some(&self.config.get("global")))
            || value_str(&self.config.get("location")) == Some("global")
    }

    pub fn npm_root(&self) -> &Path {
        &self.npm_root
    }

    pub fn cache(&self) -> PathBuf {
        self.config
            .get("cache")
            .as_str()
            .map(PathBuf::from)
            .unwrap_or_else(|| self.npm_root.join("_cacache"))
    }

    fn logs_dir(&self) -> PathBuf {
        match self.config.get("logs-dir").as_str() {
            Some(dir) if !dir.is_empty() => PathBuf::from(dir),
            _ => self.cache().join("_logs"),
        }
    }

    pub fn global_prefix(&mut self) -> PathBuf {
        self.config
            .get("prefix")
            .as_str()
            .map(PathBuf::from)
            .unwrap_or_else(|| self.npm_root.clone())
    }

    pub fn local_prefix(&mut self) -> PathBuf {
        self.config.cwd().to_path_buf()
    }

    pub fn global_dir(&mut self) -> PathBuf {
        let prefix = self.global_prefix();
        if cfg!(windows) {
            prefix.join("node_modules")
        } else {
            prefix.join("lib").join("node_modules")
        }
    }

    pub fn local_dir(&mut self) -> PathBuf {
        self.local_prefix().join("node_modules")
    }

    pub fn dir(&mut self) -> PathBuf {
        if self.global() {
            self.global_dir()
        } else {
            self.local_dir()
        }
    }

    pub fn global_bin(&mut self) -> PathBuf {
        let prefix = self.global_prefix();
        if cfg!(windows) {
            prefix
        } else {
            prefix.join("bin")
        }
    }

    pub fn local_bin(&mut self) -> PathBuf {
        self.dir().join(".bin")
    }

    pub fn bin(&mut self) -> PathBuf {
        if self.global() {
            self.global_bin()
        } else {
            self.local_bin()
        }
    }

    pub fn prefix(&mut self) -> PathBuf {
        if self.global() {
            self.global_prefix()
        } else {
            self.local_prefix()
        }
    }

    /// `get usage ()`
    pub fn usage(&mut self) -> String {
        let userconfig = self
            .config
            .get("userconfig")
            .as_str()
            .unwrap_or("~/.npmrc")
            .to_string();
        let columns = terminal_columns();
        let format = crate::utils::npm_usage::usage(
            columns,
            &userconfig,
            self.version(),
            &self.npm_root.to_string_lossy(),
        );
        // Keep both spellings of the command list available to callers.
        if COMMANDS.is_empty() {
            unreachable!()
        }
        format
    }
}

/// Node's `process.stdout.isTTY` / `columns`. `Process` is filled by the
/// caller in JS; here the real file descriptors are probed with `isatty` and
/// `TIOCGWINSZ`.
fn terminal_info(process: &Process) -> (bool, bool) {
    let stdout_tty = process.stdout_is_tty || unsafe { libc::isatty(1) == 1 };
    let stderr_tty = process.stdin_is_tty || unsafe { libc::isatty(2) == 1 };
    (stdout_tty, stderr_tty)
}

fn terminal_columns() -> Option<usize> {
    unsafe {
        let mut size: libc::winsize = std::mem::zeroed();
        if libc::ioctl(1, libc::TIOCGWINSZ, &mut size) == 0 && size.ws_col > 0 {
            Some(size.ws_col as usize)
        } else {
            None
        }
    }
}
