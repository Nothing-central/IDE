//! Port of `lib/index.js` — the `Config` class.
//!
//! Mapping notes (also see `lib.rs`):
//!
//! * `Config#load()` and the `load*` methods are synchronous here; the JS
//!   `async` only wraps `fs/promises`. The order of the loads is unchanged.
//! * `#loaded`, `#flatOptions`, `#warnings`, `#unknownConfigs` are private
//!   fields in JS and plain fields here.
//! * `data` is an ordered map; the JS prototype chain between layers
//!   (`default` → `builtin` → `global` → `user` → `project` → `env` → `cli`) is
//!   modelled by [`Config::effective_get`] walking the same order. `find()`
//!   checks own properties only, as in the JS.
//! * `nopt`'s global handler hooks are replaced by replaying the events
//!   [`crate::nopt::parse`] returns (see `load_cli`); the order of warnings is
//!   the only observable difference and is noted there.
//! * `ConfigData`'s `globalconfig` / `global-ignore-file` getters are
//!   [`Lazy`] entries that resolve against the current prefix until they are
//!   explicitly set, which is the JS `Object.defineProperty` behaviour.
//!
//! FLAGs:
//!
//! * `@npmcli/package-json` + `@npmcli/map-workspaces` are not ported, so the
//!   workspace-root detection in `loadLocalPrefix` is not implemented; the
//!   loop behaves as if a parent directory's `package.json` has no
//!   `workspaces`. See the `FLAG` at that call site.
//! * `chmod` uses unix permissions and is a no-op elsewhere.
//! * `Error` throws for programmer misuse (`call config.load() before ...`,
//!   double loading) are panics here, with the JS message text.

use crate::definitions::definitions as global_definitions;
use crate::definitions::index::flatten as flatten_definitions;
use crate::definitions::Definitions;
use crate::env_replace::env_replace;
use crate::errors::{AuthProblem, ErrInvalidAuth};
use crate::ini;
use crate::nerf_dart::nerf_dart;
use crate::nopt;
use crate::parse_field::{parse_field, ParseFieldOptions};
use crate::type_defs::ConfigType;
use crate::type_description::type_descriptions;
use crate::value::{Map, Value};
use libnthproclog::log;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// `confFileTypes`
pub const CONF_FILE_TYPES: [&str; 3] = ["global", "user", "project"];
/// `confTypes` (insertion order, lowest priority first)
pub const CONF_TYPES: [&str; 7] = [
    "default", "builtin", "global", "user", "project", "env", "cli",
];

/// `internalEnv`
const INTERNAL_ENV: [&str; 3] = ["npm-version", "global-prefix", "local-prefix"];

/// A configuration error that the JS throws as a plain `Error` with a `code`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError {
    pub message: String,
    pub code: Option<String>,
}

impl ConfigError {
    fn new(message: impl Into<String>) -> Self {
        ConfigError {
            message: message.into(),
            code: None,
        }
    }

    fn code(message: impl Into<String>, code: &str) -> Self {
        ConfigError {
            message: message.into(),
            code: Some(code.to_string()),
        }
    }
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ConfigError {}

/// A computed default that the JS installs with `Object.defineProperty`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lazy {
    GlobalConfig,
    GlobalIgnoreFile,
}

/// `class ConfigData`
#[derive(Debug, Clone)]
pub struct ConfigData {
    data: Map,
    source: Option<String>,
    raw: Map,
    /// `[_valid]`: `Some(true)` initially, `Some(false)` after an invalid set,
    /// `None` means the JS `null` (revalidate on next `valid`).
    valid: Option<bool>,
    load_error: Option<String>,
    lazy: Map<Lazy>,
}

impl ConfigData {
    fn new() -> Self {
        ConfigData {
            data: Map::new(),
            source: None,
            raw: Map::new(),
            valid: Some(true),
            load_error: None,
            lazy: Map::new(),
        }
    }

    pub fn data(&self) -> &Map {
        &self.data
    }

    pub fn raw(&self) -> &Map {
        &self.raw
    }

    pub fn source(&self) -> Option<&str> {
        self.source.as_deref()
    }

    pub fn load_error(&self) -> Option<&str> {
        self.load_error.as_deref()
    }

    pub fn valid(&self) -> Option<bool> {
        self.valid
    }
}

/// A queued warning (`#warnings`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Warning {
    pub kind: String,
    pub args: Vec<String>,
}

/// `#unknownConfigs` entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnknownConfig {
    pub where_: String,
    pub key: String,
    pub base_key: Option<String>,
    pub source: Option<String>,
}

/// Constructor options. Defaults match the JS defaults
/// (`process.env`, `process.argv`, ...).
#[derive(Clone)]
pub struct ConfigOptions {
    pub definitions: &'static Definitions,
    pub shorthands: Map<Vec<String>>,
    pub flatten: fn(&mut Map, &mut Map),
    pub nerf_darts: Vec<String>,
    pub npm_path: PathBuf,
    pub env: Map<String>,
    pub argv: Vec<String>,
    pub platform: String,
    pub exec_path: PathBuf,
    pub cwd: PathBuf,
    pub exclude_npm_cwd: bool,
    pub warn: bool,
}

impl Default for ConfigOptions {
    fn default() -> Self {
        ConfigOptions {
            definitions: global_definitions(),
            shorthands: crate::definitions::DefinitionSet::shorthands(),
            flatten: flatten_definitions,
            nerf_darts: Vec::new(),
            npm_path: PathBuf::from("."),
            env: std::env::vars().collect(),
            argv: std::env::args().collect(),
            platform: if cfg!(windows) {
                "win32".to_string()
            } else if cfg!(target_os = "macos") {
                "darwin".to_string()
            } else {
                "linux".to_string()
            },
            exec_path: std::env::current_exe().unwrap_or_else(|_| PathBuf::from("")),
            cwd: std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
            exclude_npm_cwd: false,
            warn: true,
        }
    }
}

/// `getTypesFromDefinitions(definitions)`
pub struct TypesFromDefinitions {
    pub types: Map<Vec<ConfigType>>,
    pub defaults: Map,
    pub deprecated: HashMap<String, String>,
}

pub fn get_types_from_definitions(definitions: &Definitions) -> TypesFromDefinitions {
    let mut types = Map::new();
    let mut defaults = Map::new();
    let mut deprecated = HashMap::new();
    for definition in definitions.iter() {
        defaults.insert(definition.key.clone(), definition.default.clone());
        types.insert(definition.key.clone(), definition.types.clone());
        if let Some(message) = &definition.deprecated {
            let trimmed = message.trim();
            // `/^\n +/` → `\n` after trim
            let normalized = match trimmed.find('\n') {
                Some(index) => {
                    let mut end = index + 1;
                    while trimmed.as_bytes().get(end) == Some(&b' ') {
                        end += 1;
                    }
                    format!("{}{}", &trimmed[..index], &trimmed[end..])
                }
                None => trimmed.to_string(),
            };
            deprecated.insert(definition.key.clone(), normalized);
        }
    }
    TypesFromDefinitions {
        types,
        defaults,
        deprecated,
    }
}

/// Credentials accepted by `setCredentialsByURI`.
#[derive(Clone, Debug, Default)]
pub struct Credentials {
    pub token: Option<String>,
    pub username: Option<String>,
    pub password: Option<String>,
    pub certfile: Option<String>,
    pub keyfile: Option<String>,
}

/// `class Config`
pub struct Config {
    loaded: bool,
    flatten_fn: fn(&mut Map, &mut Map),
    flat_options: Option<Map>,
    warnings: Vec<Warning>,
    unknown_configs: Vec<UnknownConfig>,

    definitions: &'static Definitions,
    types: Map<Vec<ConfigType>>,
    deprecated: HashMap<String, String>,
    shorthands: Map<Vec<String>>,
    defaults: Map,
    nerf_darts: Vec<String>,

    npm_path: PathBuf,
    npm_bin: PathBuf,
    argv: Vec<String>,
    env: Map<String>,
    exec_path: PathBuf,
    platform: String,
    cwd: PathBuf,
    exclude_npm_cwd: bool,
    warn: bool,

    global_prefix: Option<PathBuf>,
    local_prefix: Option<PathBuf>,
    local_package: Option<bool>,
    home: Option<PathBuf>,

    data: Map<ConfigData>,
    sources: HashMap<String, String>,
    parsed_argv: Vec<String>,
}

impl Config {
    /// `new Config({...})`
    pub fn new(options: ConfigOptions) -> Config {
        let from_definitions = get_types_from_definitions(options.definitions);
        let npm_bin = options.npm_path.join("bin/npm-cli.js");

        let mut data = Map::new();
        for where_ in CONF_TYPES {
            data.insert(where_.to_string(), ConfigData::new());
        }

        let config = Config {
            loaded: false,
            flatten_fn: options.flatten,
            flat_options: None,
            warnings: Vec::new(),
            unknown_configs: Vec::new(),
            definitions: options.definitions,
            types: from_definitions.types,
            deprecated: from_definitions.deprecated,
            shorthands: options.shorthands,
            defaults: from_definitions.defaults,
            nerf_darts: options.nerf_darts,
            npm_path: options.npm_path,
            npm_bin,
            argv: options.argv,
            env: options.env,
            exec_path: options.exec_path,
            platform: options.platform,
            cwd: options.cwd,
            exclude_npm_cwd: options.exclude_npm_cwd,
            warn: options.warn,
            global_prefix: None,
            local_prefix: None,
            local_package: None,
            home: None,
            data,
            sources: HashMap::new(),
            parsed_argv: Vec::new(),
        };

        // the prototype chain is walked by `effective_get`, lowest → highest
        config
    }

    // -- accessors used by set-envs ---------------------------------------

    pub fn env(&self) -> &Map<String> {
        &self.env
    }

    pub fn replace_env(&mut self, env: Map<String>) {
        self.env = env;
    }

    pub fn defaults(&self) -> &Map {
        &self.defaults
    }

    pub fn definitions(&self) -> &'static Definitions {
        self.definitions
    }

    pub fn cwd(&self) -> &Path {
        &self.cwd
    }

    pub fn npm_bin(&self) -> &Path {
        &self.npm_bin
    }

    pub fn exec_path(&self) -> &Path {
        &self.exec_path
    }

    pub fn home(&self) -> Option<&Path> {
        self.home.as_deref()
    }

    pub fn global_prefix(&self) -> Option<&Path> {
        self.global_prefix.as_deref()
    }

    pub fn local_prefix(&self) -> Option<&Path> {
        self.local_prefix.as_deref()
    }

    pub fn cli_and_env_data(&self) -> (&Map, &Map) {
        (
            &self.data.get("cli").expect("cli layer").data,
            &self.data.get("env").expect("env layer").data,
        )
    }

    pub fn parsed_argv(&self) -> &[String] {
        &self.parsed_argv
    }

    /// `this.data` — the per-location layers in load order
    /// (default, builtin, global, user, project, env, cli).
    pub fn data(&self) -> &Map<ConfigData> {
        &self.data
    }

    /// `get list` — highest priority first: cli, env, project, user, global,
    /// builtin, default.
    pub fn list(&self) -> Vec<(&str, &ConfigData)> {
        CONF_TYPES
            .iter()
            .rev()
            .map(|where_| (*where_, self.data.get(*where_).expect("config layer")))
            .collect()
    }

    pub fn loaded(&self) -> bool {
        self.loaded
    }

    /// `get prefix`
    pub fn prefix(&self) -> Option<PathBuf> {
        if self.effective_get("global").truthy() {
            self.global_prefix.clone()
        } else {
            self.local_prefix.clone()
        }
    }

    // -- lookups -----------------------------------------------------------

    /// `find(key)` — the highest-priority layer that has its *own* key.
    pub fn find(&self, key: &str) -> Option<String> {
        if !self.loaded {
            panic!("call config.load() before reading values");
        }
        for where_ in self.list() {
            if where_.1.data.contains_key(key) {
                return Some(where_.0.to_string());
            }
        }
        None
    }

    /// `get(key, where)`
    pub fn get(&self, key: &str) -> Value {
        if !self.loaded {
            panic!("call config.load() before reading values");
        }
        self.effective_get(key)
    }

    /// `get(key, where)` with an explicit layer: own property only.
    pub fn get_in(&self, key: &str, where_: &str) -> Value {
        if !self.loaded {
            panic!("call config.load() before reading values");
        }
        if !CONF_TYPES.contains(&where_) {
            panic!("invalid config location param: {where_}");
        }
        self.own_value(where_, key)
    }

    /// `#get(key, where = null)`
    fn effective_get(&self, key: &str) -> Value {
        for where_ in CONF_TYPES.iter().rev() {
            if let Some(value) = self.own_value_opt(where_, key) {
                return value;
            }
        }
        Value::Undefined
    }

    fn own_value(&self, where_: &str, key: &str) -> Value {
        self.own_value_opt(where_, key).unwrap_or(Value::Undefined)
    }

    fn own_value_opt(&self, where_: &str, key: &str) -> Option<Value> {
        let layer = self.data.get(where_)?;
        if let Some(value) = layer.data.get(key) {
            return Some(value.clone());
        }
        match layer.lazy.get(key) {
            Some(Lazy::GlobalConfig) => Some(Value::String(
                self.prefix()
                    .unwrap_or_else(|| PathBuf::from(""))
                    .join("etc/npmrc")
                    .to_string_lossy()
                    .into_owned(),
            )),
            Some(Lazy::GlobalIgnoreFile) => Some(Value::String(
                self.prefix()
                    .unwrap_or_else(|| PathBuf::from(""))
                    .join("etc/npmignore")
                    .to_string_lossy()
                    .into_owned(),
            )),
            None => None,
        }
    }

    // -- mutation ----------------------------------------------------------

    /// `set(key, val, where = 'cli')`
    pub fn set(&mut self, key: &str, value: Value, where_: &str) {
        if !self.loaded {
            panic!("call config.load() before setting values");
        }
        if !CONF_TYPES.contains(&where_) {
            panic!("invalid config location param: {where_}");
        }
        self.check_deprecated(key);
        let layer = self.data.get_mut(where_).expect("config layer");
        layer.data.insert(key.to_string(), value.clone());
        layer.lazy.shift_remove(key);
        if CONF_FILE_TYPES.contains(&where_) {
            layer.raw.insert(key.to_string(), value);
        }
        let layer = self.data.get_mut(where_).expect("config layer");
        layer.valid = None;
        self.flat_options = None;
    }

    /// `delete(key, where = 'cli')`
    pub fn delete(&mut self, key: &str, where_: &str) {
        if !self.loaded {
            panic!("call config.load() before deleting values");
        }
        if !CONF_TYPES.contains(&where_) {
            panic!("invalid config location param: {where_}");
        }
        let layer = self.data.get_mut(where_).expect("config layer");
        layer.data.shift_remove(key);
        layer.lazy.shift_remove(key);
        if CONF_FILE_TYPES.contains(&where_) {
            layer.raw.shift_remove(key);
        }
        let layer = self.data.get_mut(where_).expect("config layer");
        layer.valid = None;
        self.flat_options = None;
    }

    /// `get flat`
    ///
    /// FLAG: the JS getter returns the shared `#flatOptions` object; a Rust
    /// getter cannot hand out a mutable reference safely here, so this returns
    /// a copy of the cached map.
    pub fn flat(&mut self) -> Map {
        if let Some(flat) = &self.flat_options {
            return flat.clone();
        }
        let time_end = libnthproclog::time::start("config:load:flatten");
        let flatten_fn = self.flatten_fn;
        let mut flat = Map::new();
        for where_ in CONF_TYPES {
            let key = where_.to_string();
            let layer = self.data.get_mut(&key).expect("config layer");
            flatten_fn(&mut layer.data, &mut flat);
        }
        flat.insert(
            "nodeBin".to_string(),
            Value::String(self.exec_path.to_string_lossy().into_owned()),
        );
        flat.insert(
            "npmBin".to_string(),
            Value::String(self.npm_bin.to_string_lossy().into_owned()),
        );
        time_end.end();
        self.flat_options = Some(flat.clone());
        flat
    }

    // -- loading -----------------------------------------------------------

    /// `load()`
    pub fn load(&mut self) -> Result<(), ConfigError> {
        if self.loaded {
            panic!("attempting to load nth config multiple times");
        }

        let trace = std::env::var_os("NTH_STARTUP_TRACE").is_some_and(|value| value == "1");
        let mark = |name: &str, start: &mut std::time::Instant| {
            if trace {
                eprintln!(
                    "startup load_{name}={:.2}ms",
                    start.elapsed().as_secs_f64() * 1000.0
                );
                *start = std::time::Instant::now();
            }
        };
        let mut t = std::time::Instant::now();
        self.load_defaults();
        mark("defaults", &mut t);
        self.load_builtin_config();
        mark("builtin", &mut t);
        self.load_cli()?;
        mark("cli", &mut t);
        self.load_env();
        mark("env", &mut t);
        self.load_project_config();
        mark("project", &mut t);
        self.load_user_config();
        mark("user", &mut t);
        self.load_global_config();
        mark("global", &mut t);

        self.loaded = true;
        self.global_prefix = self.prefix();
        crate::set_envs::set_envs(self);
        mark("set_envs", &mut t);
        Ok(())
    }

    /// `loadDefaults()`
    fn load_defaults(&mut self) {
        self.load_global_prefix();
        self.load_home();

        let mut defaults = self.defaults.clone();
        defaults.insert(
            "prefix".to_string(),
            Value::String(
                self.global_prefix
                    .as_ref()
                    .map(|prefix| prefix.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            ),
        );
        // This does not have an actual definition because it is not user
        // definable. nth has no npm package.json, so report the mirrored npm
        // compatibility version.
        defaults.insert(
            "npm-version".to_string(),
            Value::String(crate::NPM_COMPAT_VERSION.to_string()),
        );

        self.load_object(defaults, "default", "default values", None);

        let layer = self.data.get_mut("default").expect("default layer");
        // `globalconfig` and `global-ignore-file` are getters until set
        layer
            .lazy
            .insert("globalconfig".to_string(), Lazy::GlobalConfig);
        layer
            .lazy
            .insert("global-ignore-file".to_string(), Lazy::GlobalIgnoreFile);
    }

    /// `loadHome()`
    fn load_home(&mut self) {
        let from_env = self
            .env
            .get("HOME")
            .cloned()
            .filter(|home| !home.is_empty());
        let home = from_env
            .or_else(|| std::env::var("USERPROFILE").ok())
            .unwrap_or_default();
        self.home = Some(PathBuf::from(home));
    }

    /// `loadGlobalPrefix()`
    fn load_global_prefix(&mut self) {
        if self.global_prefix.is_some() {
            panic!("cannot load default global prefix more than once");
        }

        if let Some(prefix) = self.env.get("PREFIX").filter(|prefix| !prefix.is_empty()) {
            self.global_prefix = Some(PathBuf::from(prefix));
        } else if self.platform == "win32" {
            // c:\node\node.exe --> prefix=c:\node\
            self.global_prefix = self.exec_path.parent().map(Path::to_path_buf);
        } else {
            // /usr/local/bin/node --> prefix=/usr/local
            let mut prefix = self
                .exec_path
                .parent()
                .and_then(Path::parent)
                .map(Path::to_path_buf);
            // destdir only is respected on Unix
            if let Some(destdir) = self.env.get("DESTDIR").filter(|dir| !dir.is_empty()) {
                if let Some(current) = &prefix {
                    prefix = Some(PathBuf::from(destdir).join(current));
                }
            }
            self.global_prefix = prefix;
        }
    }

    /// `loadEnv()`
    fn load_env(&mut self) {
        let mut conf = Map::new();
        for (env_key, env_value) in &self.env {
            if !env_key.to_lowercase().starts_with("npm_config_") || env_value.is_empty() {
                continue;
            }
            let mut key = env_key["npm_config_".len()..].to_string();
            if !key.starts_with("//") {
                // `/(?!^)_/g` — underscores that are not at the start
                let mut normalized = String::with_capacity(key.len());
                for (index, character) in key.chars().enumerate() {
                    if character == '_' && index > 0 {
                        normalized.push('-');
                    } else {
                        normalized.push(character);
                    }
                }
                key = normalized.to_lowercase();
            }
            conf.insert(key, Value::String(env_value.clone()));
        }
        self.load_object(conf, "env", "environment", None);
    }

    /// `loadCLI()`
    fn load_cli(&mut self) -> Result<(), ConfigError> {
        for short in self.shorthands.keys() {
            if short.len() > 1 && self.argv.iter().any(|arg| arg == &format!("-{short}")) {
                return Err(ConfigError::code(
                    format!(
                        "-{short} is not a valid single-hyphen cli flag. Did you mean --{short}?"
                    ),
                    "EUNKNOWNCONFIG",
                ));
            }
        }

        // `nopt(types, shorthands, argv)` slices argv by 2 in JS
        let args: Vec<String> = if self.argv.len() > 2 {
            self.argv[2..].to_vec()
        } else {
            Vec::new()
        };
        let result = nopt::parse(&args, &self.types, &self.shorthands);

        if let Some((short, long)) = result.abbrevs.first() {
            return Err(ConfigError::code(
                format!("Invalid abbreviated flag \"--{short}\". Did you mean \"--{long}\"?"),
                "EUNKNOWNCONFIG",
            ));
        }

        for (key, next) in &result.unknown {
            self.unknown_handler(key, next.as_deref());
        }
        for invalid in &result.invalid {
            self.invalid_handler(
                &invalid.key,
                &invalid.value,
                &invalid.types,
                "command line options",
                "cli",
            );
        }

        self.parsed_argv = result.remain.clone();
        // FLAG: the JS deletes `conf.argv` and stores it on `parsedArgv`
        // before loadObject; the Rust nopt result keeps `remain` separately.
        self.load_object(result.data, "cli", "command line options", None);
        Ok(())
    }

    /// `get valid`
    pub fn valid(&mut self) -> Result<bool, ErrInvalidAuth> {
        for where_ in CONF_TYPES {
            let (valid_flag, needs_check) = {
                let layer = self.data.get(where_).expect("config layer");
                (layer.valid, layer.valid.is_none())
            };
            if valid_flag == Some(false) || (needs_check && !self.validate(Some(where_))?) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// `validate(where)`
    pub fn validate(&mut self, where_: Option<&str>) -> Result<bool, ErrInvalidAuth> {
        match where_ {
            None => {
                let mut valid = true;
                let mut auth_problems = Vec::new();

                for entry_where in CONF_TYPES {
                    if entry_where == "default" || entry_where == "builtin" || entry_where == "cli"
                    {
                        continue;
                    }
                    valid = self.validate(Some(entry_where))? && valid;

                    if CONF_FILE_TYPES.contains(&entry_where) {
                        for key in ["_authtoken", "-authtoken"] {
                            if self.get_in(key, entry_where).truthy() {
                                auth_problems.push(AuthProblem::delete(key, entry_where));
                            }
                        }

                        let nerfed_reg = nerf_dart(&self.effective_get("registry").js_string())
                            .unwrap_or_default();
                        for key in ["_auth", "_authToken", "username", "_password"] {
                            if self.get_in(key, entry_where).truthy() {
                                if key == "username"
                                    && !self.get_in("_password", entry_where).truthy()
                                {
                                    auth_problems.push(AuthProblem::delete(key, entry_where));
                                } else if key == "_password"
                                    && !self.get_in("username", entry_where).truthy()
                                {
                                    auth_problems.push(AuthProblem::delete(key, entry_where));
                                } else {
                                    auth_problems.push(AuthProblem::rename(
                                        key,
                                        format!("{nerfed_reg}:{key}"),
                                        entry_where,
                                    ));
                                }
                            }
                        }

                        if self.get_in("email", entry_where).truthy() {
                            auth_problems.push(AuthProblem::rename(
                                "email",
                                format!("{nerfed_reg}:email"),
                                entry_where,
                            ));
                        }
                        for key in ["certfile", "keyfile"] {
                            if self.get_in(key, entry_where).truthy() {
                                let pair = if key == "certfile" {
                                    "keyfile"
                                } else {
                                    "certfile"
                                };
                                if !self.get_in(pair, entry_where).truthy() {
                                    auth_problems.push(AuthProblem::delete(key, entry_where));
                                } else {
                                    auth_problems.push(AuthProblem::rename(
                                        key,
                                        format!("{nerfed_reg}:{key}"),
                                        entry_where,
                                    ));
                                }
                            }
                        }
                    }
                }

                if !auth_problems.is_empty() {
                    return Err(ErrInvalidAuth::new(auth_problems));
                }
                Ok(valid)
            }
            Some(where_) => {
                let (data, source) = {
                    let layer = self.data.get_mut(where_).expect("config layer");
                    layer.valid = Some(true);
                    (std::mem::take(&mut layer.data), layer.source.clone())
                };
                let mut data = data;
                let invalid = nopt::clean(&mut data, &self.types);
                for entry in invalid {
                    self.invalid_handler(
                        &entry.key,
                        &entry.value,
                        &entry.types,
                        source.as_deref().unwrap_or(""),
                        where_,
                    );
                }
                let layer = self.data.get_mut(where_).expect("config layer");
                layer.data = data;
                Ok(layer.valid.unwrap_or(true))
            }
        }
    }

    /// `repair(problems)`
    pub fn repair(&mut self, problems: Option<Vec<AuthProblem>>) -> Result<(), ErrInvalidAuth> {
        let problems = match problems {
            Some(problems) => problems,
            None => match self.validate(None) {
                Ok(_) => Vec::new(),
                // `validate()` only throws `ErrInvalidAuth`; the JS rethrows
                // any other error from this block.
                Err(error) => error.problems,
            },
        };

        for problem in problems {
            match problem.action {
                crate::errors::AuthAction::Delete => self.delete(&problem.key, &problem.where_),
                crate::errors::AuthAction::Rename => {
                    let from = problem.from.clone().unwrap_or_default();
                    let to = problem.to.clone().unwrap_or_default();
                    if self.find(&to).is_some() {
                        self.delete(&from, &problem.where_);
                    } else {
                        let raw = self
                            .data
                            .get(&problem.where_)
                            .and_then(|layer| layer.raw.get(&from))
                            .cloned();
                        let calculated = self.get_in(&from, &problem.where_);
                        let value = raw.filter(Value::truthy).unwrap_or(calculated);
                        self.set(&to, value, &problem.where_);
                        self.delete(&from, &problem.where_);
                    }
                }
            }
        }
        Ok(())
    }

    /// `isDefault(key)`
    pub fn is_default(&self, key: &str) -> bool {
        let default_data = &self.data.get("default").expect("default layer").data;
        default_data.contains_key(key)
            && CONF_TYPES[1..].iter().all(|where_| {
                !self
                    .data
                    .get(*where_)
                    .expect("config layer")
                    .data
                    .contains_key(key)
            })
    }

    /// `invalidHandler(k, val, type, source, where)`
    fn invalid_handler(
        &mut self,
        key: &str,
        value: &Value,
        types: &[ConfigType],
        source: &str,
        where_: &str,
    ) {
        log::warn(vec![
            "invalid config".to_string(),
            format!("{key}={}", value.json_string()),
            format!("set in {source}"),
        ]);
        if let Some(layer) = self.data.get_mut(where_) {
            layer.valid = Some(false);
        }

        let mut reported_types: Vec<ConfigType> = types.to_vec();
        if types.contains(&ConfigType::Url) {
            reported_types = vec![ConfigType::Url];
        } else if types.contains(&ConfigType::Path) {
            reported_types = vec![ConfigType::Path];
        }

        let type_desc = type_descriptions(&reported_types);
        let must_be: Vec<String> = type_desc
            .iter()
            .filter(|entry| *entry != "Array")
            .cloned()
            .collect();
        let msg = format!("Must be{}", get_one_of_keywords(&must_be, &type_desc));
        let desc = if must_be.len() == 1 {
            must_be[0].clone()
        } else {
            let mut seen = Vec::new();
            for entry in &must_be {
                if !seen.contains(entry) {
                    seen.push(entry.clone());
                }
            }
            seen.join(", ")
        };
        log::warn(vec!["invalid config".to_string(), msg, desc]);
    }

    /// `abbrevHandler(short, long)`
    fn abbrev_handler(&self, short: &str, long: &str) -> ConfigError {
        ConfigError::code(
            format!("Invalid abbreviated flag \"--{short}\". Did you mean \"--{long}\"?"),
            "EUNKNOWNCONFIG",
        )
    }

    /// `unknownHandler(key, next)`
    fn unknown_handler(&mut self, _key: &str, next: Option<&str>) {
        if let Some(next) = next {
            self.queue_warning(
                format!("unknown:{next}"),
                vec![format!(
                    "\"{next}\" is being parsed as a normal command line argument."
                )],
            );
        }
    }

    /// `#loadObject(obj, where, source, er = null)`
    fn load_object(&mut self, object: Map, where_: &str, source: &str, error: Option<String>) {
        {
            let layer = self.data.get(where_).expect("config layer");
            if let Some(existing) = &layer.source {
                panic!(
                    "double-loading \"{where_}\" configs from {source}, previously loaded from {existing}"
                );
            }
        }
        if let Some(previous) = self.sources.get(source) {
            panic!(
                "double-loading config \"{source}\" as \"{where_}\", previously loaded as \"{previous}\""
            );
        }

        self.data.get_mut(where_).expect("config layer").source = Some(source.to_string());
        self.sources.insert(source.to_string(), where_.to_string());

        if let Some(error) = error {
            let is_not_found = error.starts_with("ENOENT");
            let layer = self.data.get_mut(where_).expect("config layer");
            layer.load_error = Some(error.clone());
            if !is_not_found {
                log::verbose(vec![
                    "config".to_string(),
                    format!("error loading {where_} config"),
                    error,
                ]);
            }
            return;
        }

        self.data.get_mut(where_).expect("config layer").raw = object.clone();

        let entries: Vec<(String, Value)> = object
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        for (key, value) in entries {
            let k = env_replace(&key, &|name| self.env.get(name).cloned());
            let v = self.parse_field(&value, &k, false);
            if where_ != "default" {
                self.check_deprecated(&k);
                if let Some(definition) = self.definitions.get(&key) {
                    if !definition.exclusive.is_empty() {
                        let mut skip = false;
                        for exclusive in definition.exclusive.clone() {
                            if !self.is_default(&exclusive) {
                                // when loading from env, skip only if the
                                // sibling was explicitly set via CLI
                                if where_ == "env"
                                    && self
                                        .data
                                        .get("cli")
                                        .expect("cli layer")
                                        .data
                                        .contains_key(&exclusive)
                                {
                                    skip = true;
                                    break;
                                }
                                panic!("--{key} cannot be provided when using --{exclusive}");
                            }
                        }
                        if skip {
                            continue;
                        }
                    }
                }
            }
            if where_ != "default" || key == "npm-version" {
                self.check_unknown(where_, &key, Some(source));
            }
            self.data
                .get_mut(where_)
                .expect("config layer")
                .data
                .insert(k, v);
        }
    }

    /// `checkUnknown(where, key, source = null)`
    pub fn check_unknown(&mut self, where_: &str, key: &str, source: Option<&str>) {
        if self.definitions.contains(key) {
            return;
        }
        if INTERNAL_ENV.contains(&key) {
            return;
        }
        let scoped = key.contains(':');
        let mut base_key = None;
        if scoped {
            base_key = key.split(':').last().map(str::to_string);
            if base_key
                .as_deref()
                .map(|base| {
                    self.definitions.contains(base)
                        || self.nerf_darts.iter().any(|item| item == base)
                })
                .unwrap_or(false)
            {
                return;
            }
        }

        let entry = UnknownConfig {
            where_: where_.to_string(),
            key: key.to_string(),
            base_key: base_key.clone(),
            source: source
                .map(str::to_string)
                .or_else(|| self.data.get(where_).and_then(|layer| layer.source.clone())),
        };
        self.unknown_configs.push(entry);

        let hint = " See `nth help npmrc` for supported config options.";
        if where_ == "publishConfig" {
            let name = if scoped {
                base_key.clone().unwrap_or_default()
            } else {
                key.to_string()
            };
            let msg = if scoped {
                format!("Unknown {where_} config \"{name}\" ({key}). This will stop working in the next major version of nth.{hint}")
            } else {
                format!("Unknown {where_} config \"{key}\". This will stop working in the next major version of nth.{hint}")
            };
            self.queue_warning(name, vec![msg]);
            return;
        }

        if where_ == "env" {
            let name = if scoped {
                base_key.clone().unwrap_or_default()
            } else {
                key.to_string()
            };
            let msg = if scoped {
                format!("Unknown {where_} config \"{name}\" ({key}). This will error in a future major version of nth.{hint}")
            } else {
                format!("Unknown {where_} config \"{key}\". This will error in a future major version of nth.{hint}")
            };
            self.queue_warning(name, vec![msg]);
        }
    }

    /// `getUnknownConfigs(where)`
    pub fn get_unknown_configs(&self, where_: Option<&str>) -> Vec<UnknownConfig> {
        match where_ {
            Some(where_) => self
                .unknown_configs
                .iter()
                .filter(|entry| entry.where_ == where_)
                .cloned()
                .collect(),
            None => self
                .unknown_configs
                .iter()
                .filter(|entry| entry.where_ != "env" && entry.where_ != "publishConfig")
                .cloned()
                .collect(),
        }
    }

    /// `#checkDeprecated(key)`
    fn check_deprecated(&self, key: &str) {
        if let Some(message) = self.deprecated.get(key) {
            log::warn(vec!["config".to_string(), key.to_string(), message.clone()]);
        }
    }

    /// `parseField(f, key, listElement = false)`
    pub fn parse_field(&self, field: &Value, key: &str, list_element: bool) -> Value {
        let home = self
            .home
            .as_ref()
            .map(|home| home.to_string_lossy().into_owned());
        let options = ParseFieldOptions {
            platform: &self.platform,
            types: &self.types,
            home: home.as_deref(),
            env: &self.env,
        };
        parse_field(field, key, &options, list_element)
    }

    /// `#loadFile(file, type)`
    fn load_file(&mut self, file: &Path, where_: &str) {
        log::silly(vec![
            "config".to_string(),
            format!("load:file:{}", file.display()),
        ]);
        match std::fs::read_to_string(file) {
            Ok(content) => {
                let parsed = ini::parse(&content);
                if where_ == "project" && parsed.get("prefix").map(Value::truthy).unwrap_or(false) {
                    log::error(vec![
                        "config".to_string(),
                        format!(
                            "prefix cannot be changed from project config: {}.",
                            file.display()
                        ),
                    ]);
                }
                self.load_object(parsed, where_, &file.to_string_lossy(), None);
            }
            Err(error) => {
                let code = match error.kind() {
                    std::io::ErrorKind::NotFound => "ENOENT",
                    std::io::ErrorKind::PermissionDenied => "EACCES",
                    _ => "EIO",
                };
                self.load_object(
                    Map::new(),
                    where_,
                    &file.to_string_lossy(),
                    Some(format!("{code}: {}", error)),
                );
            }
        }
    }

    /// `loadBuiltinConfig()`
    fn load_builtin_config(&mut self) {
        let file = self.npm_path.join("npmrc");
        self.load_file(&file, "builtin");
    }

    /// `loadProjectConfig()`
    fn load_project_config(&mut self) {
        self.load_local_prefix();

        if self.local_package.is_none() {
            self.local_package = Some(
                self.local_prefix
                    .as_ref()
                    .map_or(false, |prefix| file_exists(prefix.join("package.json"))),
            );
        }

        if self.effective_get("global").truthy()
            || self.effective_get("location").as_str() == Some("global")
        {
            self.mark_layer_ignored("project", "(global mode enabled, ignored)");
            return;
        }

        let project_file = self
            .local_prefix
            .as_ref()
            .map(|prefix| prefix.join(".npmrc"))
            .unwrap_or_else(|| PathBuf::from(".npmrc"));
        let project_file_text = project_file.to_string_lossy().into_owned();
        if project_file_text != self.effective_get("userconfig").js_string() {
            self.load_file(&project_file, "project");
        } else {
            self.mark_layer_ignored("project", "(same as \"user\" config, ignored)");
        }
    }

    fn mark_layer_ignored(&mut self, where_: &str, source: &str) {
        let layer = self.data.get_mut(where_).expect("config layer");
        layer.source = Some(source.to_string());
        self.sources.insert(source.to_string(), where_.to_string());
    }

    /// `loadLocalPrefix()`
    fn load_local_prefix(&mut self) {
        let cli_prefix = self.own_value("cli", "prefix");
        if cli_prefix.truthy() {
            self.local_prefix = Some(PathBuf::from(cli_prefix.js_string()));
            return;
        }

        let cli_workspaces = self.own_value("cli", "workspaces");
        let is_global = self.effective_get("global").truthy()
            || self.effective_get("location").as_str() == Some("global");

        let mut current = Some(self.cwd.clone());
        while let Some(directory) = current {
            if self.exclude_npm_cwd && directory == self.npm_path {
                break;
            }

            let has_package_json = file_exists(directory.join("package.json"));

            if self.local_prefix.is_none()
                && (has_package_json || dir_exists(directory.join("node_modules")))
            {
                self.local_prefix = Some(directory.clone());
                self.local_package = Some(has_package_json);

                // if workspaces are disabled, or we're in global mode, return
                if cli_workspaces == Value::Bool(false) || is_global {
                    return;
                }
                current = directory.parent().map(Path::to_path_buf);
                continue;
            }

            if self.local_prefix.is_some() && has_package_json {
                // FLAG: `@npmcli/package-json` + `@npmcli/map-workspaces` are
                // not ported. The JS reads this package.json and, if it has a
                // `workspaces` field, maps the workspaces to see whether the
                // current `localPrefix` is one of them, then moves the prefix
                // to the workspace root. Without those crates the loop treats
                // every package.json as a non-root, which only differs for a
                // project inside a declared workspace.
                current = directory.parent().map(Path::to_path_buf);
                continue;
            }

            current = directory.parent().map(Path::to_path_buf);
        }

        if self.local_prefix.is_none() {
            self.local_prefix = Some(self.cwd.clone());
        }
    }

    /// `loadUserConfig()`
    fn load_user_config(&mut self) {
        let file = PathBuf::from(self.effective_get("userconfig").js_string());
        self.load_file(&file, "user");
    }

    /// `loadGlobalConfig()`
    fn load_global_config(&mut self) {
        let file = PathBuf::from(self.effective_get("globalconfig").js_string());
        self.load_file(&file, "global");
    }

    /// `save(where)`
    pub fn save(&mut self, where_: &str) -> std::io::Result<()> {
        if !self.loaded {
            panic!("call config.load() before saving");
        }
        if !CONF_FILE_TYPES.contains(&where_) {
            panic!("invalid config location param: {where_}");
        }

        let layer = self.data.get_mut(where_).expect("config layer");
        layer.load_error = None;
        let source = layer.source.clone().unwrap_or_default();
        let ini_data = format!("{}\n", ini::stringify(&layer.raw).trim());
        if ini_data.trim().is_empty() {
            let _ = std::fs::remove_file(Path::new(&source));
            return Ok(());
        }
        let path = PathBuf::from(&source);
        if let Some(directory) = path.parent() {
            std::fs::create_dir_all(directory)?;
        }
        std::fs::write(&path, &ini_data)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = if where_ == "user" { 0o600 } else { 0o666 };
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode));
        }
        Ok(())
    }

    /// `clearCredentialsByURI(uri, level = 'user')`
    pub fn clear_credentials_by_uri(&mut self, uri: &str, level: &str) {
        let nerfed = nerf_dart(uri).unwrap_or_default();
        let default_registry =
            nerf_dart(&self.effective_get("registry").js_string()).unwrap_or_default();
        if default_registry == nerfed {
            for key in [
                "-authtoken",
                "_authToken",
                "_authtoken",
                "_auth",
                "_password",
                "username",
            ] {
                self.delete(key, level);
            }
        }
        for key in [
            "_authToken",
            "_auth",
            "_password",
            "username",
            "email",
            "certfile",
            "keyfile",
        ] {
            self.delete(&format!("{nerfed}:{key}"), level);
        }
    }

    /// `setCredentialsByURI(uri, { token, username, password, certfile, keyfile })`
    pub fn set_credentials_by_uri(
        &mut self,
        uri: &str,
        credentials: Credentials,
    ) -> Result<(), ConfigError> {
        let nerfed = nerf_dart(uri).unwrap_or_default();

        // field that hasn't been used as documented for a LONG time
        self.delete(&format!("{nerfed}:always-auth"), "user");

        if let (Some(certfile), Some(keyfile)) = (&credentials.certfile, &credentials.keyfile) {
            self.set(
                &format!("{nerfed}:certfile"),
                Value::String(certfile.clone()),
                "user",
            );
            self.set(
                &format!("{nerfed}:keyfile"),
                Value::String(keyfile.clone()),
                "user",
            );
        }
        if let Some(token) = &credentials.token {
            self.set(
                &format!("{nerfed}:_authToken"),
                Value::String(token.clone()),
                "user",
            );
            self.delete(&format!("{nerfed}:_password"), "user");
            self.delete(&format!("{nerfed}:username"), "user");
        } else if credentials.username.is_some() || credentials.password.is_some() {
            let username = credentials
                .username
                .clone()
                .ok_or_else(|| ConfigError::new("must include username"))?;
            let password = credentials
                .password
                .clone()
                .ok_or_else(|| ConfigError::new("must include password"))?;
            self.delete(&format!("{nerfed}:_authToken"), "user");
            self.set(
                &format!("{nerfed}:username"),
                Value::String(username),
                "user",
            );
            // note: not encrypted, no idea why we bothered to do this
            let encoded = base64_encode(password.as_bytes());
            self.set(
                &format!("{nerfed}:_password"),
                Value::String(encoded),
                "user",
            );
        } else if credentials.certfile.is_none() || credentials.keyfile.is_none() {
            return Err(ConfigError::new("No credentials to set."));
        }
        Ok(())
    }

    /// `getCredentialsByURI(uri)`
    pub fn get_credentials_by_uri(&self, uri: &str) -> Map {
        let nerfed = nerf_dart(uri).unwrap_or_default();
        let mut credentials = Map::new();

        let email = self
            .effective_get(&format!("{nerfed}:email"))
            .truthy()
            .then(|| self.effective_get(&format!("{nerfed}:email")))
            .or_else(|| {
                self.effective_get("email")
                    .truthy()
                    .then(|| self.effective_get("email"))
            });
        if let Some(email) = email {
            credentials.insert("email".to_string(), email);
        }

        let certfile = self.effective_get(&format!("{nerfed}:certfile"));
        let keyfile = self.effective_get(&format!("{nerfed}:keyfile"));
        if certfile.truthy() && keyfile.truthy() {
            credentials.insert("certfile".to_string(), certfile);
            credentials.insert("keyfile".to_string(), keyfile);
        }

        let token = self.effective_get(&format!("{nerfed}:_authToken"));
        if token.truthy() {
            credentials.insert("token".to_string(), token);
            return credentials;
        }

        let username = self.effective_get(&format!("{nerfed}:username"));
        let password = self.effective_get(&format!("{nerfed}:_password"));
        if username.truthy() && password.truthy() {
            credentials.insert("username".to_string(), username.clone());
            let decoded =
                String::from_utf8_lossy(&base64_decode(&password.js_string())).into_owned();
            credentials.insert("password".to_string(), Value::String(decoded.clone()));
            let auth = format!("{}:{}", username.js_string(), decoded);
            credentials.insert(
                "auth".to_string(),
                Value::String(base64_encode(auth.as_bytes())),
            );
            return credentials;
        }

        let auth = self.effective_get(&format!("{nerfed}:_auth"));
        if auth.truthy() {
            let decoded = String::from_utf8_lossy(&base64_decode(&auth.js_string())).into_owned();
            let mut parts = decoded.split(':');
            credentials.insert(
                "username".to_string(),
                Value::String(parts.next().unwrap_or("").to_string()),
            );
            credentials.insert(
                "password".to_string(),
                Value::String(parts.collect::<Vec<_>>().join(":")),
            );
            credentials.insert("auth".to_string(), auth);
            return credentials;
        }

        credentials
    }

    /// `queueWarning(type, ...args)`
    pub fn queue_warning(&mut self, kind: impl Into<String>, args: Vec<String>) {
        let kind = kind.into();
        if !self.warn {
            self.warnings.push(Warning { kind, args });
        } else {
            log::warn(args.clone());
        }
    }

    /// `removeWarning(key)`
    pub fn remove_warning(&mut self, key: &str) {
        self.warnings.retain(|warning| warning.kind != key);
    }

    /// `getUnknownPositionals()`
    pub fn get_unknown_positionals(&self) -> Vec<String> {
        self.warnings
            .iter()
            .filter(|warning| warning.kind.starts_with("unknown:"))
            .map(|warning| warning.kind["unknown:".len()..].to_string())
            .collect()
    }

    /// `removeUnknownPositional(value)`
    pub fn remove_unknown_positional(&mut self, value: &str) {
        self.remove_warning(&format!("unknown:{value}"));
    }

    /// `logWarnings()`
    pub fn log_warnings(&mut self) {
        for warning in std::mem::take(&mut self.warnings) {
            log::warn(warning.args.clone());
        }
    }

    /// `abbrevHandler` accessor for tests.
    pub fn abbrev_error(&self, short: &str, long: &str) -> ConfigError {
        self.abbrev_handler(short, long)
    }
}

fn get_one_of_keywords(must_be: &[String], type_desc: &[String]) -> String {
    let has_array = type_desc.iter().any(|entry| entry == "Array");
    if must_be.len() == 1 && has_array {
        " one or more".to_string()
    } else if must_be.len() > 1 && has_array {
        " one or more of:".to_string()
    } else if must_be.len() > 1 {
        " one of:".to_string()
    } else {
        String::new()
    }
}

fn file_exists(path: impl AsRef<Path>) -> bool {
    std::fs::metadata(path)
        .map(|metadata| metadata.is_file())
        .unwrap_or(false)
}

fn dir_exists(path: impl AsRef<Path>) -> bool {
    std::fs::metadata(path)
        .map(|metadata| metadata.is_dir())
        .unwrap_or(false)
}

fn base64_encode(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn base64_decode(text: &str) -> Vec<u8> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD
        .decode(text)
        .unwrap_or_default()
}
