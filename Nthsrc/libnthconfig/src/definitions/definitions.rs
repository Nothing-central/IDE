//! Port of `lib/definitions/definitions.js`.
//!
//! The 191 `new Definition(...)` entries live verbatim in `table.rs`, which is
//! generated from the JS module (see the note at the top of that file). This
//! file contains the executable part: the runtime-computed defaults and every
//! `flatten` function.
//!
//! FLAGs, all because the corresponding Node API has no dependency in the
//! workspace:
//!
//! * `ciInfo` (`ci-info`) is reduced to env-var detection in [`ci_name`] /
//!   [`sub_ci_name`]. Provider-specific detection that needs vendor files
//!   (e.g. `now_vercel`, `azure_pipelines` file markers) is not ported.
//! * `process.version` / `process.arch` for `{node-version}` and `{arch}` in
//!   `user-agent` do not exist in a Rust binary. `{node-version}` reads
//!   `NTH_NODE_VERSION` (else `"unknown"`); `{arch}` maps the Rust target arch
//!   to the JS name (`x86_64` → `x64`, `aarch64` → `arm64`).
//! * `require.resolve('node-gyp/bin/node-gyp.js')` has no counterpart; the
//!   `node-gyp` default is `""`.
//! * `node:querystring.parse` is reimplemented in [`parse_querystring`].
//! * `process.env` mutation is `std::env::set_var`.
//!
//! Everything else (the values, the flatten state machines, the
//! `NODE_ENV=production` side effect) is a direct port.

use super::definition::{Definition, Flatten};
use super::table;
use crate::parse_allow_scripts_list::parse_allow_scripts_list;
use crate::type_defs::ConfigType;
use crate::value::{js_number, Map, Value};
use std::sync::OnceLock;

/// The definitions object: ordered entries plus a key index.
#[derive(Debug)]
pub struct Definitions {
    entries: Vec<Definition>,
    index: std::collections::HashMap<String, usize>,
}

impl Definitions {
    pub fn get(&self, key: &str) -> Option<&Definition> {
        self.index.get(key).map(|index| &self.entries[*index])
    }

    pub fn contains(&self, key: &str) -> bool {
        self.index.contains_key(key)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Definition> {
        self.entries.iter()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries
            .iter()
            .map(|definition| definition.key.as_str())
    }
}

/// `module.exports = definitions`
pub fn definitions() -> &'static Definitions {
    static DEFINITIONS: OnceLock<Definitions> = OnceLock::new();
    DEFINITIONS.get_or_init(build)
}

fn build() -> Definitions {
    let mut entries = table::table();

    for definition in &mut entries {
        let mut changed = true;
        match definition.key.as_str() {
            "editor" => definition.default = Value::String(default_editor()),
            "shell" => definition.default = Value::String(default_shell()),
            "cache" => definition.default = Value::String(default_cache()),
            "color" => definition.default = Value::Bool(default_color()),
            "progress" => definition.default = Value::Bool(default_progress()),
            "unicode" => definition.default = Value::Bool(default_unicode()),
            "omit" => {
                definition.default = if std::env::var("NODE_ENV").as_deref() == Ok("production") {
                    Value::List(vec![Value::str("dev")])
                } else {
                    Value::List(Vec::new())
                }
            }
            "node-gyp" => definition.default = Value::String(String::new()),
            "user-agent" => definition.default = Value::String(user_agent_template()),
            "local-address" => {
                definition.types = crate::type_defs::local_address_types();
            }
            _ => changed = false,
        }
        // `defaultDescription` / `typeDescription` are computed after
        // `Object.assign` in the JS constructor, so only runtime defaults that
        // changed need to recompute them.
        if changed {
            definition.recompute_descriptions();
        }
    }

    let index = entries
        .iter()
        .enumerate()
        .map(|(index, definition)| (definition.key.clone(), index))
        .collect();

    Definitions { entries, index }
}

// ---------------------------------------------------------------------------
// Runtime defaults
// ---------------------------------------------------------------------------

fn is_windows() -> bool {
    cfg!(windows)
}

fn env_or(name: &str, fallback: &str) -> String {
    match std::env::var(name) {
        Ok(value) if !value.is_empty() => value,
        _ => fallback.to_string(),
    }
}

fn default_editor() -> String {
    if let Ok(editor) = std::env::var("EDITOR") {
        if !editor.is_empty() {
            return editor;
        }
    }
    if let Ok(visual) = std::env::var("VISUAL") {
        if !visual.is_empty() {
            return visual;
        }
    }
    if is_windows() {
        format!("{}\\notepad.exe", env_or("SYSTEMROOT", ""))
    } else {
        "vi".to_string()
    }
}

fn default_shell() -> String {
    if is_windows() {
        env_or("ComSpec", "cmd")
    } else {
        env_or("SHELL", "sh")
    }
}

fn default_cache() -> String {
    if let Ok(xdg) = std::env::var("XDG_CACHE_HOME") {
        let xdg = xdg.trim_end_matches(['/', '\\']);
        if !xdg.is_empty() {
            return format!("{xdg}/nth");
        }
    }
    if is_windows() {
        match std::env::var("LOCALAPPDATA") {
            Ok(value) if !value.is_empty() => {
                return format!("{}/nth", value.trim_end_matches(['/', '\\']))
            }
            _ => return "~/.nth".to_string(),
        }
    }
    "~/.cache/nth".to_string()
}

fn default_color() -> bool {
    match std::env::var("NO_COLOR") {
        Ok(value) => value.is_empty() || value == "0",
        Err(_) => true,
    }
}

/// The reduced `ci-info` port, see the module flag.
fn is_ci() -> bool {
    ci_name().is_some()
}

/// Best-effort `ci-info` name (`ci_info.name`).
///
/// FLAG: reduced provider list and no vendor-file detection.
fn ci_name() -> Option<String> {
    let checks: [(&str, &str); 13] = [
        ("GITHUB_ACTIONS", "GitHub Actions"),
        ("GITLAB_CI", "GitLab CI"),
        ("CIRCLECI", "CircleCI"),
        ("TRAVIS", "Travis CI"),
        ("APPVEYOR", "AppVeyor"),
        ("BUILDKITE", "Buildkite"),
        ("TEAMCITY_VERSION", "TeamCity"),
        ("TF_BUILD", "Azure Pipelines"),
        ("JENKINS_URL", "Jenkins"),
        ("BITBUCKET_BUILD_NUMBER", "Bitbucket Pipelines"),
        ("CODEBUILD_BUILD_ID", "AWS CodeBuild"),
        ("DRONE", "Drone"),
        ("NETLIFY", "Netlify"),
    ];
    if let Ok(name) = std::env::var("CI_NAME") {
        if !name.is_empty() {
            return Some(name);
        }
    }
    for (variable, name) in checks {
        if std::env::var_os(variable).is_some() {
            return Some(name.to_string());
        }
    }
    if std::env::var("CI")
        .map(|value| value != "false")
        .unwrap_or(false)
    {
        return Some("ci".to_string());
    }
    None
}

/// The GitHub-specific `subCiName` from the JS `user-agent` flattener.
fn sub_ci_name() -> Option<&'static str> {
    if std::env::var_os("GITHUB_ACTIONS").is_none() {
        return None;
    }
    let server_url = std::env::var("GITHUB_SERVER_URL").unwrap_or_default();
    let server_url = server_url.trim();
    let runner_env = std::env::var("RUNNER_ENVIRONMENT").unwrap_or_default();
    let runner_env = runner_env.trim();
    let server_host = url::Url::parse(server_url)
        .ok()
        .and_then(|url| url.host_str().map(|host| host.to_lowercase()))
        .unwrap_or_default();
    if server_host == "github.com" {
        Some(match runner_env {
            "github-hosted" => "dotcom-hosted",
            "self-hosted" => "dotcom-selfhosted",
            _ => "dotcom",
        })
    } else if server_host == "ghe.com" || server_host.ends_with(".ghe.com") {
        Some("ghecom")
    } else if !server_host.is_empty() {
        Some("ghes")
    } else {
        None
    }
}

fn default_progress() -> bool {
    // `!(ciInfo.isCI || !process.stderr.isTTY || !process.stdout.isTTY || TERM === 'dumb')`
    use std::io::IsTerminal;
    !(is_ci()
        || !std::io::stderr().is_terminal()
        || !std::io::stdout().is_terminal()
        || std::env::var("TERM").as_deref() == Ok("dumb"))
}

fn default_unicode() -> bool {
    let locale = std::env::var("LC_ALL")
        .ok()
        .or_else(|| std::env::var("LC_CTYPE").ok())
        .or_else(|| std::env::var("LANG").ok())
        .unwrap_or_default();
    let lower = locale.to_lowercase();
    lower.ends_with("utf-8") || lower.ends_with("utf8")
}

fn user_agent_template() -> String {
    "nth/{nth-version} (npm-compat {npm-version}) node/{node-version} {platform} {arch} workspaces/{workspaces} {ci}"
        .to_string()
}

/// JS `process.arch` name for the compiled target.
fn process_arch() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        "x86" => "ia32",
        other => other,
    }
}

fn process_platform() -> &'static str {
    if is_windows() {
        "win32"
    } else if cfg!(target_os = "macos") {
        "darwin"
    } else if cfg!(target_os = "freebsd") {
        "freebsd"
    } else if cfg!(target_os = "openbsd") {
        "openbsd"
    } else {
        "linux"
    }
}

/// `process.version`, see the module flag. Uses the same `node --version`
/// detection as engine checks (with env overrides), falling back to `unknown`.
fn node_version() -> String {
    libnthinstallchecks::node_version().unwrap_or_else(|| "unknown".to_string())
}

// ---------------------------------------------------------------------------
// Object helpers (JS object property access with JS truthiness)
// ---------------------------------------------------------------------------

fn get<'a>(object: &'a Map, key: &str) -> Option<&'a Value> {
    object.get(key).filter(|value| !value.is_undefined())
}

fn truthy(object: &Map, key: &str) -> bool {
    get(object, key).map(Value::truthy).unwrap_or(false)
}

fn as_string(object: &Map, key: &str) -> Option<String> {
    get(object, key).map(Value::js_string)
}

fn as_number(object: &Map, key: &str) -> Option<f64> {
    match get(object, key) {
        Some(Value::Number(number)) => Some(*number),
        Some(other) => other.js_string().trim().parse::<f64>().ok(),
        None => None,
    }
}

fn as_bool(object: &Map, key: &str) -> bool {
    truthy(object, key)
}

fn put(flat: &mut Map, key: &str, value: Value) {
    flat.insert(key.to_string(), value);
}

fn put_bool(flat: &mut Map, key: &str, value: bool) {
    flat.insert(key.to_string(), Value::Bool(value));
}

/// `flatOptions.search = flatOptions.search || { ... }`
fn search_object(flat: &mut Map, default_limit: bool) -> &mut Map {
    let needs_init = !flat.get("search").map(Value::truthy).unwrap_or(false);
    if needs_init {
        let mut search = Map::new();
        if default_limit {
            search.insert("limit".to_string(), Value::Number(20.0));
        }
        flat.insert("search".to_string(), Value::Object(search));
    }
    match flat.get_mut("search").unwrap() {
        Value::Object(search) => search,
        slot => {
            *slot = Value::Object(Map::new());
            match slot {
                Value::Object(search) => search,
                _ => unreachable!(),
            }
        }
    }
}

/// `flatOptions.retry = flatOptions.retry || {}`
fn retry_object(flat: &mut Map) -> &mut Map {
    let needs_init = !flat.get("retry").map(Value::truthy).unwrap_or(false);
    if needs_init {
        flat.insert("retry".to_string(), Value::Object(Map::new()));
    }
    match flat.get_mut("retry").unwrap() {
        Value::Object(retry) => retry,
        slot => {
            *slot = Value::Object(Map::new());
            match slot {
                Value::Object(retry) => retry,
                _ => unreachable!(),
            }
        }
    }
}

/// `path.join(a, b)` for the cache flatten (string concatenation is enough for
/// the config values npm passes here; FLAG: redundant separators are not
/// collapsed the way `path.join` would).
fn join_path(left: &str, right: &str) -> String {
    let left = left.trim_end_matches('/');
    let right = right.trim_start_matches('/');
    if left.is_empty() {
        right.to_string()
    } else if right.is_empty() {
        left.to_string()
    } else {
        format!("{left}/{right}")
    }
}

/// The shared `flatten(key, obj, flatOptions)` in `definitions.js`.
fn flatten_generic(key: &str, object: &Map, flat: &mut Map) {
    let camel = camel_case(key);
    if let Some(value) = object.get(key) {
        flat.insert(camel, value.clone());
    }
}

/// `key.replace(/-([a-z])/g, (_, c) => c.toUpperCase())`
fn camel_case(key: &str) -> String {
    let mut out = String::with_capacity(key.len());
    let mut chars = key.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '-' {
            if let Some(next) = chars.peek() {
                if next.is_ascii_lowercase() {
                    let next = *next;
                    chars.next();
                    out.push(next.to_ascii_uppercase());
                    continue;
                }
            }
        }
        out.push(ch);
    }
    out
}

// ---------------------------------------------------------------------------
// The flattener
// ---------------------------------------------------------------------------

/// `definitions[key].flatten(key, obj, flatOptions)` for the definition kinds
/// that have one. Dispatches on the key; see `Flatten::Custom`.
pub fn flatten_definition(definition: &Definition, object: &mut Map, flat: &mut Map) {
    match definition.flatten {
        Flatten::None => {}
        Flatten::Generic => flatten_generic(&definition.key, object, flat),
        Flatten::Custom => flatten_custom(&definition.key, object, flat),
    }
}

fn flatten_custom(key: &str, object: &mut Map, flat: &mut Map) {
    match key {
        "access" => {
            let value = get(object, key).cloned().unwrap_or(Value::Null);
            let value = if value == Value::str("private") {
                Value::str("restricted")
            } else {
                value
            };
            put(flat, "access", value);
        }
        "allow-scripts" => {
            let raw = get(object, key).cloned().unwrap_or(Value::Undefined);
            put(
                flat,
                "allowScripts",
                Value::List(
                    parse_allow_scripts_list(&raw)
                        .into_iter()
                        .map(Value::String)
                        .collect(),
                ),
            );
        }
        // the deprecated aliases all delegate to the omit flattener
        "also" | "dev" | "include" | "only" | "optional" | "production" => {
            flatten_omit(object, flat);
        }
        "cache" => {
            let cache = as_string(object, "cache").unwrap_or_default();
            put(flat, "cache", Value::String(join_path(&cache, "_cacache")));
            put(flat, "npxCache", Value::String(join_path(&cache, "_npx")));
            put(flat, "tufCache", Value::String(join_path(&cache, "_tuf")));
        }
        "cache-max" => {
            if as_number(object, key).map(|n| n <= 0.0).unwrap_or(false) {
                put_bool(flat, "preferOnline", true);
            }
        }
        "cache-min" => {
            if as_number(object, key).map(|n| n >= 9999.0).unwrap_or(false) {
                put_bool(flat, "preferOffline", true);
            }
        }
        "cafile" => {
            let Some(file) = as_string(object, "cafile").filter(|file| !file.is_empty()) else {
                return;
            };
            let Some(raw) = maybe_read_file(&file) else {
                return;
            };
            const DELIM: &str = "-----END CERTIFICATE-----";
            let normalized = raw.replace("\r\n", "\n");
            let certificates: Vec<Value> = normalized
                .split(DELIM)
                .filter(|section| !section.trim().is_empty())
                .map(|section| Value::String(format!("{}{}", section.trim_start(), DELIM)))
                .collect();
            put(flat, "ca", Value::List(certificates));
        }
        "color" => {
            let value = get(object, "color").cloned().unwrap_or(Value::Undefined);
            let always = value == Value::str("always");
            let enabled = if !value.truthy() {
                false
            } else if always {
                true
            } else {
                use std::io::IsTerminal;
                std::io::stdout().is_terminal()
            };
            let log_enabled = if !value.truthy() {
                false
            } else if always {
                true
            } else {
                use std::io::IsTerminal;
                std::io::stderr().is_terminal()
            };
            put_bool(flat, "color", enabled);
            put_bool(flat, "logColor", log_enabled);
        }
        "description" => {
            let value = get(object, key).cloned().unwrap_or(Value::Undefined);
            search_object(flat, true).insert("description".to_string(), value);
        }
        "fetch-retries" => {
            let value = get(object, key).cloned().unwrap_or(Value::Undefined);
            retry_object(flat).insert("retries".to_string(), value);
        }
        "fetch-retry-factor" => {
            let value = get(object, key).cloned().unwrap_or(Value::Undefined);
            retry_object(flat).insert("factor".to_string(), value);
        }
        "fetch-retry-maxtimeout" => {
            let value = get(object, key).cloned().unwrap_or(Value::Undefined);
            retry_object(flat).insert("maxTimeout".to_string(), value);
        }
        "fetch-retry-mintimeout" => {
            let value = get(object, key).cloned().unwrap_or(Value::Undefined);
            retry_object(flat).insert("minTimeout".to_string(), value);
        }
        "fetch-timeout" => {
            let value = get(object, "fetch-timeout")
                .cloned()
                .unwrap_or(Value::Undefined);
            put(flat, "timeout", value);
        }
        "global" => {
            flatten_generic("global", object, flat);
            if truthy(flat, "global") {
                put(flat, "location", Value::str("global"));
            }
        }
        "global-style" => {
            if truthy(object, "global-style") {
                object.insert("install-strategy".to_string(), Value::str("shallow"));
                put(flat, "installStrategy", Value::str("shallow"));
            }
        }
        "ignore-scripts" => {
            let value = get(object, "ignore-scripts")
                .cloned()
                .unwrap_or(Value::Undefined);
            let enabled = value.truthy();
            put(flat, "ignoreScripts", value);
            if enabled {
                put_bool(flat, "ignoreExtension", true);
            }
        }
        "legacy-bundling" => {
            if truthy(object, "legacy-bundling") {
                object.insert("install-strategy".to_string(), Value::str("nested"));
                put(flat, "installStrategy", Value::str("nested"));
            }
        }
        "location" => {
            flatten_generic("location", object, flat);
            if truthy(flat, "global") {
                put(flat, "location", Value::str("global"));
            }
            if as_string(object, "location").as_deref() == Some("global") {
                put_bool(flat, "global", true);
            }
        }
        "lockfile-version" => {
            let value = get(object, key).cloned().unwrap_or(Value::Undefined);
            let result = if !value.truthy() {
                value
            } else {
                match parse_int(&value.js_string()) {
                    Some(number) => Value::Number(number),
                    None => Value::Number(f64::NAN),
                }
            };
            put(flat, "lockfileVersion", result);
        }
        "loglevel" => {
            let silent = as_string(object, "loglevel").as_deref() == Some("silent");
            put_bool(flat, "silent", silent);
        }
        "maxsockets" => {
            let value = get(object, key).cloned().unwrap_or(Value::Undefined);
            put(flat, "maxSockets", value);
        }
        "min-release-age" => {
            let age = match get(object, "min-release-age") {
                None | Some(Value::Null) => None,
                Some(value) => Some(value.clone()),
            };
            if let Some(age) = age {
                if !object.contains_key("before") {
                    if age.truthy() {
                        let days = as_number(object, "min-release-age").unwrap_or(0.0);
                        let now = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|duration| duration.as_millis() as f64)
                            .unwrap_or(0.0);
                        put(flat, "before", Value::Date(now - 86_400_000.0 * days));
                    } else {
                        put(flat, "before", Value::Null);
                    }
                }
            }
        }
        "min-release-age-exclude" => {
            let mut list = Vec::new();
            if let Some(value) = get(object, key) {
                let values: Vec<Value> = match value {
                    Value::List(items) => items.clone(),
                    other => vec![other.clone()],
                };
                for value in values {
                    for part in value.js_string().split(',') {
                        let trimmed = part.trim();
                        if !trimmed.is_empty() && !list.iter().any(|item| item == trimmed) {
                            list.push(trimmed.to_string());
                        }
                    }
                }
            }
            put(
                flat,
                "minReleaseAgeExclude",
                Value::List(list.into_iter().map(Value::String).collect()),
            );
        }
        "noproxy" => {
            let value = get(object, key).cloned().unwrap_or(Value::Undefined);
            let value = match value {
                Value::List(items) => Value::String(
                    items
                        .iter()
                        .map(Value::js_string)
                        .collect::<Vec<_>>()
                        .join(","),
                ),
                other => other,
            };
            put(flat, "noProxy", value);
        }
        "omit" => {
            flatten_omit(object, flat);
        }
        "otp" => {
            flatten_generic("otp", object, flat);
            if truthy(object, "otp") {
                object.insert("auth-type".to_string(), Value::str("legacy"));
                flatten_generic("auth-type", object, flat);
            }
        }
        "package-lock" | "package-lock-only" => {
            flatten_generic(key, object, flat);
            if truthy(flat, "packageLockOnly") {
                put_bool(flat, "packageLock", true);
            }
        }
        "progress" => {
            use std::io::IsTerminal;
            let enabled = truthy(object, "progress")
                && std::io::stderr().is_terminal()
                && std::io::stdout().is_terminal()
                && std::env::var("TERM").as_deref() != Ok("dumb");
            put_bool(flat, "progress", enabled);
        }
        "save-bundle" => {
            let enabled = as_bool(object, "save-bundle") && !as_bool(object, "save-peer");
            put_bool(flat, "saveBundle", enabled);
        }
        "save-dev" => {
            if !as_bool(object, "save-dev") {
                if flat.get("saveType") == Some(&Value::str("dev")) {
                    flat.shift_remove("saveType");
                }
                return;
            }
            put(flat, "saveType", Value::str("dev"));
        }
        "save-exact" => {
            flatten_custom("save-prefix", object, flat);
        }
        "save-optional" => {
            if !as_bool(object, "save-optional") {
                match flat.get("saveType").and_then(Value::as_str) {
                    Some("optional") => {
                        flat.shift_remove("saveType");
                    }
                    Some("peerOptional") => {
                        put(flat, "saveType", Value::str("peer"));
                    }
                    _ => {}
                }
                return;
            }
            match flat.get("saveType").and_then(Value::as_str) {
                Some("peerOptional") => {}
                Some("peer") => {
                    put(flat, "saveType", Value::str("peerOptional"));
                }
                _ => {
                    put(flat, "saveType", Value::str("optional"));
                }
            }
        }
        "save-peer" => {
            if !as_bool(object, "save-peer") {
                match flat.get("saveType").and_then(Value::as_str) {
                    Some("peer") => {
                        flat.shift_remove("saveType");
                    }
                    Some("peerOptional") => {
                        put(flat, "saveType", Value::str("optional"));
                    }
                    _ => {}
                }
                return;
            }
            match flat.get("saveType").and_then(Value::as_str) {
                Some("peerOptional") => {}
                Some("optional") => {
                    put(flat, "saveType", Value::str("peerOptional"));
                }
                _ => {
                    put(flat, "saveType", Value::str("peer"));
                }
            }
        }
        "save-prefix" => {
            let prefix = if as_bool(object, "save-exact") {
                Value::str("")
            } else {
                get(object, "save-prefix")
                    .cloned()
                    .unwrap_or(Value::Undefined)
            };
            put(flat, "savePrefix", prefix.clone());
            object.insert("save-prefix".to_string(), prefix);
        }
        "save-prod" => {
            if !as_bool(object, "save-prod") {
                if flat.get("saveType") == Some(&Value::str("prod")) {
                    flat.shift_remove("saveType");
                }
                return;
            }
            put(flat, "saveType", Value::str("prod"));
        }
        "scope" => {
            let value = get(object, "scope").cloned().unwrap_or(Value::Undefined);
            let scope = match &value {
                Value::String(text) if !text.is_empty() && !text.starts_with('@') => {
                    Value::String(format!("@{text}"))
                }
                other => other.clone(),
            };
            put(flat, "scope", scope.clone());
            put(flat, "projectScope", scope);
        }
        "script-shell" => {
            let value = get(object, "script-shell")
                .cloned()
                .unwrap_or(Value::Undefined);
            put(
                flat,
                "scriptShell",
                if value.truthy() {
                    value
                } else {
                    Value::Undefined
                },
            );
        }
        "searchexclude" => {
            let value = get(object, "searchexclude")
                .map(|value| Value::String(value.js_string().to_lowercase()))
                .unwrap_or(Value::Undefined);
            search_object(flat, true).insert("exclude".to_string(), value);
        }
        "searchlimit" => {
            let value = get(object, "searchlimit")
                .cloned()
                .unwrap_or(Value::Undefined);
            search_object(flat, false).insert("limit".to_string(), value);
        }
        "searchopts" => {
            let raw = as_string(object, "searchopts").unwrap_or_default();
            let parsed = parse_querystring(&raw);
            search_object(flat, true).insert("opts".to_string(), Value::Object(parsed));
        }
        "searchstaleness" => {
            let value = get(object, "searchstaleness")
                .cloned()
                .unwrap_or(Value::Undefined);
            search_object(flat, true).insert("staleness".to_string(), value);
        }
        "strict-ssl" => {
            let value = get(object, "strict-ssl")
                .cloned()
                .unwrap_or(Value::Undefined);
            put(flat, "strictSSL", value);
        }
        "tag" => {
            let value = get(object, "tag").cloned().unwrap_or(Value::Undefined);
            put(flat, "defaultTag", value);
        }
        "user-agent" | "workspace" | "workspaces" => {
            flatten_user_agent(object, flat);
            if key == "workspaces" {
                let enabled = get(object, "workspaces") != Some(&Value::Bool(false));
                put_bool(flat, "workspacesEnabled", enabled);
            }
        }
        _ => {
            // No custom flattener is registered for this key. This cannot
            // happen for the generated table; it is a programming error if a
            // `Flatten::Custom` definition is added without a branch here.
            debug_assert!(false, "missing custom flatten for {key}");
        }
    }
}

/// `definitions.omit.flatten('omit', obj, flatOptions)`
fn flatten_omit(object: &mut Map, flat: &mut Map) {
    let omit = build_omit_list(object);
    put(flat, "omit", omit);
}

/// `buildOmitList(obj)`
fn build_omit_list(object: &mut Map) -> Value {
    let mut include: Vec<String> = string_list(get(object, "include"));
    let mut omit: Vec<String> = string_list(get(object, "omit"));

    let only = as_string(object, "only").unwrap_or_default();
    if is_production_alias(&only) || truthy(object, "production") {
        omit.push("dev".to_string());
    } else if get(object, "production") == Some(&Value::Bool(false)) {
        include.push("dev".to_string());
    }

    if as_string(object, "also")
        .map(|value| value.starts_with("dev"))
        .unwrap_or(false)
    {
        include.push("dev".to_string());
    }

    if truthy(object, "dev") {
        include.push("dev".to_string());
    }

    match get(object, "optional") {
        Some(Value::Bool(false)) => omit.push("optional".to_string()),
        Some(Value::Bool(true)) => include.push("optional".to_string()),
        _ => {}
    }

    let mut omit: Vec<String> = dedupe(omit)
        .into_iter()
        .filter(|kind| !include.contains(kind))
        .collect();
    let include = dedupe(include);

    if omit.contains(&"dev".to_string()) {
        std::env::set_var("NODE_ENV", "production");
    }

    object.insert(
        "omit".to_string(),
        Value::List(omit.drain(..).map(Value::String).collect()),
    );
    object.insert(
        "include".to_string(),
        Value::List(include.into_iter().map(Value::String).collect()),
    );

    match object.get("omit") {
        Some(value) => value.clone(),
        None => Value::List(Vec::new()),
    }
}

/// `/^prod(uction)?$/`
fn is_production_alias(value: &str) -> bool {
    value == "prod" || value == "production"
}

fn string_list(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::List(items)) => items.iter().map(Value::js_string).collect(),
        Some(other) if !other.is_undefined() => vec![other.js_string()],
        _ => Vec::new(),
    }
}

fn dedupe(items: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in items {
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

/// `parseInt(value, 10)`
fn parse_int(value: &str) -> Option<f64> {
    let trimmed = value.trim_start();
    let mut end = 0;
    let bytes = trimmed.as_bytes();
    let mut index = 0;
    if index < bytes.len() && (bytes[index] == b'+' || bytes[index] == b'-') {
        index += 1;
    }
    let digits_start = index;
    while index < bytes.len() && bytes[index].is_ascii_digit() {
        index += 1;
        end = index;
    }
    if digits_start == end {
        return None;
    }
    trimmed[..end].parse::<f64>().ok()
}

/// `user-agent` flatten (also called by `workspace`/`workspaces`).
fn flatten_user_agent(object: &mut Map, flat: &mut Map) {
    let value = as_string(object, "user-agent").unwrap_or_default();
    let ci_name =
        ci_name().map(|name| name.to_lowercase().split(' ').collect::<Vec<_>>().join("-"));
    let sub = sub_ci_name();
    let ci = match &ci_name {
        Some(name) => match sub {
            Some(sub) => format!("ci/{name}/{sub}"),
            None => format!("ci/{name}"),
        },
        None => String::new(),
    };

    let in_workspaces = truthy(object, "workspaces")
        || get(object, "workspace")
            .and_then(Value::as_list)
            .map(|list| !list.is_empty())
            .unwrap_or(false);

    let mut user_agent = value;
    user_agent = replace_token(&user_agent, "{node-version}", &node_version());
    user_agent = replace_token(&user_agent, "{nth-version}", crate::NTH_VERSION);
    user_agent = replace_token(
        &user_agent,
        "{npm-version}",
        &get(object, "npm-version")
            .map(Value::js_string)
            .unwrap_or_else(|| crate::NPM_COMPAT_VERSION.to_string()),
    );
    user_agent = replace_token(&user_agent, "{platform}", process_platform());
    user_agent = replace_token(&user_agent, "{arch}", process_arch());
    user_agent = replace_token(
        &user_agent,
        "{workspaces}",
        if in_workspaces { "true" } else { "false" },
    );
    user_agent = replace_token(&user_agent, "{ci}", &ci);
    let user_agent = user_agent.trim().to_string();

    put(flat, "userAgent", Value::String(user_agent.clone()));
    // `process.env.npm_config_user_agent = flatOptions.userAgent`
    std::env::set_var("npm_config_user_agent", user_agent);
}

/// `String#replace(/\{token\}/gi, replacement)`
fn replace_token(value: &str, token: &str, replacement: &str) -> String {
    let lower = value.to_lowercase();
    let token_lower = token.to_lowercase();
    let mut out = String::with_capacity(value.len());
    let mut index = 0;
    while let Some(found) = lower[index..].find(&token_lower) {
        let start = index + found;
        out.push_str(&value[index..start]);
        out.push_str(replacement);
        index = start + token.len();
    }
    out.push_str(&value[index..]);
    out
}

/// `node:querystring.parse` — FLAG: inline port, only the default `&`/`=`
/// separators and repeated-key arrays.
fn parse_querystring(input: &str) -> Map {
    let mut out = Map::new();
    for pair in input.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (raw_key, raw_value) = match pair.split_once('=') {
            Some((key, value)) => (key, value),
            None => (pair, ""),
        };
        let key = percent_decode(&raw_key.replace('+', " "));
        let value = Value::String(percent_decode(&raw_value.replace('+', " ")));
        match out.get_mut(&key) {
            None => {
                out.insert(key, value);
            }
            Some(Value::List(items)) => items.push(value),
            Some(existing) => {
                let previous = existing.clone();
                *existing = Value::List(vec![previous, value]);
            }
        }
    }
    out
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let hex = &input[index + 1..index + 3];
            if let Ok(byte) = u8::from_str_radix(hex, 16) {
                out.push(byte);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `maybeReadFile(file)`
fn maybe_read_file(file: &str) -> Option<String> {
    match std::fs::read_to_string(file) {
        Ok(content) => Some(content),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        // JS rethrows anything that is not ENOENT.
        Err(error) => panic!("{error}"),
    }
}

/// Exposed for `Config` (`getTypesFromDefinitions` reads `def.type`).
pub fn definition_types(definition: &Definition) -> &[ConfigType] {
    &definition.types
}

/// `js_number` is used by `describeValue` via `Value`; re-exported here so the
/// generated table can format literal numbers with the same helper.
pub fn number_text(number: f64) -> String {
    js_number(number)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camel_case_matches_js() {
        assert_eq!(camel_case("save-dev"), "saveDev");
        assert_eq!(camel_case("allow-same-version"), "allowSameVersion");
        assert_eq!(camel_case("_auth"), "_auth");
    }

    #[test]
    fn omit_state_machine() {
        let mut object = Map::new();
        object.insert("omit".to_string(), Value::List(vec![]));
        object.insert("include".to_string(), Value::List(vec![]));
        object.insert("only".to_string(), Value::str("prod"));
        let omit = build_omit_list(&mut object);
        assert_eq!(omit, Value::List(vec![Value::str("dev")]));
        assert_eq!(std::env::var("NODE_ENV").as_deref(), Ok("production"));
        std::env::remove_var("NODE_ENV");
    }

    #[test]
    fn querystring_repeats_become_arrays() {
        let parsed = parse_querystring("a=1&a=2&b=x%20y");
        assert_eq!(
            parsed.get("a"),
            Some(&Value::List(vec![Value::str("1"), Value::str("2")]))
        );
        assert_eq!(parsed.get("b"), Some(&Value::str("x y")));
    }

    #[test]
    fn token_replacement_is_case_insensitive_and_global() {
        assert_eq!(replace_token("{CI}-{ci}", "{ci}", "x"), "x-x");
    }
}
