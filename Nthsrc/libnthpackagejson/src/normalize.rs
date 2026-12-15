//! Port of `lib/normalize.js`.
//!
//! FLAG: the JS glob calls (`*.gyp`, `{README,README.*}`, `**/*.[0-9]`, `**`)
//! are replaced by small directory walks here. They cover the same files for
//! the layouts npm sees; a `glob` dependency is not in the workspace.
//! FLAG: `@npmcli/git`'s `find()` is replaced by an upward `.git` search. It
//! returns the same root for normal checkouts and worktrees; submodule edge
//! cases are not handled.

use crate::normalize_data::normalize_data;
use crate::builtin_modules::BUILTIN_MODULES;
use crate::{NormalizeOpts, PackageJson, PkgError};
use libnthhostedgit::{FillOpts, GitHost};
use libnthsemver::{clean, valid};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

fn ho() -> FillOpts {
    FillOpts::default()
}

fn unixify_path(path: &str) -> String {
    path.replace(['\\', ':'], "/")
}

/// Node's `path.join('.', x)` restricted to the shapes this module builds.
fn posix_normalize(path: &str) -> String {
    let absolute = path.starts_with('/');
    let mut segs: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if let Some(last) = segs.last() {
                    if *last != ".." {
                        segs.pop();
                        continue;
                    }
                }
                if !absolute {
                    segs.push("..");
                }
            }
            other => segs.push(other),
        }
    }
    let joined = segs.join("/");
    if absolute {
        format!("/{joined}")
    } else if joined.is_empty() {
        ".".to_string()
    } else {
        joined
    }
}

fn secure_and_unixify_path(reference: &str) -> String {
    let unixified = unixify_path(reference);
    let inner = posix_normalize(&format!("/{unixified}"));
    let secured = posix_normalize(&format!("./{inner}"));
    if secured.starts_with("./") {
        String::new()
    } else {
        secured
    }
}

// ---- name helpers ---------------------------------------------------------

fn encode_uri_component(s: &str) -> String {
    let mut out = String::new();
    for byte in s.bytes() {
        let c = byte as char;
        if c.is_ascii_alphanumeric() || "-_.!~*'()".contains(c) {
            out.push(c);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn is_correctly_encoded_name(spec: &str) -> bool {
    !spec.contains(['/', '@', ' ', '+', '%', ':', '\t', '\n', '\r'])
        && spec == encode_uri_component(spec)
}

fn is_valid_scoped_package_name(spec: &str) -> bool {
    let Some(rest) = spec.strip_prefix('@') else {
        return false;
    };
    let parts: Vec<&str> = rest.split('/').collect();
    if parts.len() != 2 {
        return false;
    }
    !parts[0].is_empty()
        && !parts[1].is_empty()
        && parts[0] == encode_uri_component(parts[0])
        && parts[1] == encode_uri_component(parts[1])
}

// ---- bin / man ------------------------------------------------------------

fn normalize_package_bin(data: &mut Map<String, Value>, changes: &mut Vec<String>) {
    if let Some(bin) = data.get("bin").cloned() {
        let string_bin = bin.as_str().map(str::to_string);
        let name = data.get("name").and_then(Value::as_str).map(str::to_string);
        if let (Some(bin), Some(name)) = (string_bin.as_deref(), name.as_deref()) {
            if data.get("bin").and_then(Value::as_str) == Some(bin) {
                changes.push("\"bin\" was converted to an object".to_string());
                let mut obj = Map::new();
                obj.insert(name.to_string(), Value::String(bin.to_string()));
                data.insert("bin".to_string(), Value::Object(obj));
            }
        } else if let Some(Value::Array(items)) = data.get("bin").cloned() {
            changes.push("\"bin\" was converted to an object".to_string());
            let mut obj = Map::new();
            for item in items {
                if let Some(item) = item.as_str() {
                    obj.insert(
                        base_name(item).to_string(),
                        Value::String(item.to_string()),
                    );
                }
            }
            data.insert("bin".to_string(), Value::Object(obj));
        }

        if let Some(Value::Object(bin)) = data.get("bin").cloned() {
            let mut out = Map::new();
            for (key, value) in &bin {
                let Some(target) = value.as_str() else {
                    changes.push(format!("removed invalid \"bin[{key}]\""));
                    continue;
                };
                let base = base_name(&secure_and_unixify_path(key));
                if base.is_empty() {
                    changes.push(format!("removed invalid \"bin[{key}]\""));
                    continue;
                }
                let bin_target = secure_and_unixify_path(target);
                if bin_target.is_empty() {
                    changes.push(format!("removed invalid \"bin[{key}]\""));
                    continue;
                }
                if base != *key {
                    changes.push(format!("\"bin[{key}]\" was renamed to \"bin[{base}]\""));
                }
                if bin_target != target {
                    changes.push(format!(
                        "\"bin[{base}]\" script name {bin_target} was invalid and removed"
                    ));
                }
                // JS deletes the old key then writes the sanitized value.
                out.remove(&base);
                out.insert(base.to_string(), Value::String(bin_target));
            }
            if out.is_empty() {
                changes.push("empty \"bin\" was removed".to_string());
                data.shift_remove("bin");
            } else {
                data.insert("bin".to_string(), Value::Object(out));
            }
            return;
        }
    }
    data.shift_remove("bin");
}

fn normalize_package_man(data: &mut Map<String, Value>, changes: &mut Vec<String>) {
    if let Some(man) = data.get("man").cloned() {
        let items = match man {
            Value::Array(items) => items,
            other => vec![other],
        };
        let mut mans = Vec::new();
        for item in items {
            match item.as_str() {
                Some(text) => mans.push(Value::String(secure_and_unixify_path(text))),
                None => changes.push(format!("removed invalid \"man [{item}]\"")) ,
            }
        }
        if mans.is_empty() {
            changes.push("empty \"man\" was removed".to_string());
        } else {
            data.insert("man".to_string(), Value::Array(mans));
            return;
        }
    }
    data.shift_remove("man");
}

fn base_name(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    trimmed
        .rsplit('/')
        .next()
        .unwrap_or("")
        .to_string()
}

// ---- syncSteps ------------------------------------------------------------

pub(crate) fn sync_steps(pkg: &mut PackageJson, opts: &mut NormalizeOpts) -> Result<(), PkgError> {
    let steps = opts.steps.clone();
    let has = |name: &str| steps.iter().any(|s| s == name);
    let strict = opts.strict;
    let allow_legacy_case = opts.allow_legacy_case;
    let changes = &mut opts.changes;
    let data = pkg.manifest_mut();

    let name_at_start = data.get("name").and_then(Value::as_str).unwrap_or("").to_string();
    let version_at_start = data.get("version").and_then(Value::as_str).unwrap_or("").to_string();
    let pkg_id = format!("{name_at_start}@{version_at_start}");

    // name and version are load bearing
    if has("fixName") || has("fixNameField") || has("normalizeData") {
        if data.get("name").is_none_or(Value::is_null) && !strict {
            changes.push("Missing \"name\" field was set to an empty string".to_string());
            data.insert("name".to_string(), Value::String(String::new()));
        } else {
            let Some(Value::String(name)) = data.get("name").cloned() else {
                return Err(PkgError::new("name field must be a string."));
            };
            let mut name = name;
            if !strict {
                let trimmed = name.trim().to_string();
                if trimmed != name {
                    changes.push("Whitespace was trimmed from \"name\"".to_string());
                    name = trimmed;
                }
            }
            if name.starts_with('.')
                || !(is_valid_scoped_package_name(&name) || is_correctly_encoded_name(&name))
                || (strict && !allow_legacy_case && name != name.to_lowercase())
                || name.to_lowercase() == "node_modules"
                || name.to_lowercase() == "favicon.ico"
            {
                return Err(PkgError::new(format!(
                    "Invalid name: {}",
                    serde_json::to_string(&name).unwrap_or_default()
                )));
            }
            data.insert("name".to_string(), Value::String(name));
        }
    }

    if has("fixName") {
        if let Some(name) = data.get("name").and_then(Value::as_str) {
            if BUILTIN_MODULES.contains(&name) {
                libnthproclog::log::warn(vec![
                    "package-json".to_string(),
                    pkg_id.clone(),
                    format!("Package name \"{name}\" conflicts with a Node.js built-in module name"),
                ]);
            }
        }
    }

    if has("fixVersionField") || has("normalizeData") {
        let loose = !strict;
        match data.get("version").cloned() {
            None | Some(Value::Null) => {
                data.insert("version".to_string(), Value::String(String::new()));
            }
            Some(Value::String(version)) => {
                if valid(&version, loose).is_none() {
                    return Err(PkgError::new(format!("Invalid version: \"{version}\"")));
                }
                if let Some(cleaned) = clean(&version, loose) {
                    if cleaned != version {
                        changes.push(format!(
                            "\"version\" was cleaned and set to \"{cleaned}\""
                        ));
                        data.insert("version".to_string(), Value::String(cleaned));
                    }
                }
            }
            Some(_) => {
                return Err(PkgError::new(format!(
                    "Invalid version: \"{}\"",
                    data.get("version").unwrap()
                )));
            }
        }
    }

    if has("_attributes") {
        let keys: Vec<String> = data
            .keys()
            .filter(|key| key.starts_with('_'))
            .cloned()
            .collect();
        for key in keys {
            changes.push(format!("\"{key}\" was removed"));
            data.shift_remove(&key);
        }
    }

    if has("_id") {
        let name = data.get("name").and_then(Value::as_str).unwrap_or("");
        let version = data.get("version").and_then(Value::as_str).unwrap_or("");
        if !name.is_empty() && !version.is_empty() {
            changes.push(format!("\"_id\" was set to {pkg_id}"));
            data.insert("_id".to_string(), Value::String(pkg_id.clone()));
        }
    }

    if has("bundledDependencies") {
        if data.get("bundleDependencies").is_none() && data.get("bundledDependencies").is_some() {
            let value = data.shift_remove("bundledDependencies").unwrap();
            data.insert("bundleDependencies".to_string(), value);
            changes.push("Deleted incorrect \"bundledDependencies\"".to_string());
        }
        data.shift_remove("bundledDependencies");
    }

    if has("bundleDependencies") {
        let bd = data.get("bundleDependencies").cloned();
        match bd {
            Some(Value::Bool(false)) if !has("bundleDependenciesDeleteFalse") => {
                changes.push(
                    "\"bundleDependencies\" was changed from \"false\" to \"[]\"".to_string(),
                );
                data.insert("bundleDependencies".to_string(), Value::Array(Vec::new()));
            }
            Some(Value::Bool(true)) => {
                changes.push(
                    "\"bundleDependencies\" was auto-populated from \"dependencies\"".to_string(),
                );
                let names: Vec<Value> = data
                    .get("dependencies")
                    .and_then(Value::as_object)
                    .map(|deps| deps.keys().map(|k| Value::String(k.clone())).collect())
                    .unwrap_or_default();
                data.insert("bundleDependencies".to_string(), Value::Array(names));
            }
            Some(Value::Object(obj)) => {
                changes.push(
                    "\"bundleDependencies\" was changed from an object to an array".to_string(),
                );
                let names = obj.keys().map(|k| Value::String(k.clone())).collect();
                data.insert("bundleDependencies".to_string(), Value::Array(names));
            }
            Some(_) => {
                changes.push("\"bundleDependencies\" was removed".to_string());
                data.shift_remove("bundleDependencies");
            }
            None => {}
        }
    }

    if has("overrides") {
        if let Some(overrides) = data.get("overrides").cloned() {
            let is_object = overrides.is_object();
            if !is_object {
                changes.push("\"overrides\" was removed (must be an object)".to_string());
                data.shift_remove("overrides");
            } else if overrides.as_object().is_some_and(Map::is_empty) {
                changes.push("Empty \"overrides\" was removed".to_string());
                data.shift_remove("overrides");
            }
        }
    }

    if has("optionalDedupe") {
        let optional_names: Vec<String> = data
            .get("optionalDependencies")
            .and_then(Value::as_object)
            .map(|o| o.keys().cloned().collect())
            .unwrap_or_default();
        if data.get("dependencies").is_some() && !optional_names.is_empty() {
            {
                let deps = data.get_mut("dependencies").unwrap();
                if let Value::Object(deps) = deps {
                    for name in optional_names {
                        changes.push(format!("optionalDependencies.\"{name}\" was removed"));
                        deps.shift_remove(&name);
                    }
                }
            }
            if data
                .get("dependencies")
                .and_then(Value::as_object)
                .is_some_and(Map::is_empty)
            {
                changes.push("Empty \"optionalDependencies\" was removed".to_string());
                data.shift_remove("dependencies");
            }
        }
    }

    if (has("scripts") || has("scriptpath")) && data.get("scripts").is_some() {
        match data.get("scripts").cloned() {
            Some(Value::Object(scripts)) => {
                let mut out = scripts.clone();
                let mut removed = Vec::new();
                for (name, command) in &scripts {
                    let Some(command) = command.as_str() else {
                        removed.push(name.clone());
                        changes.push(format!("Invalid scripts.\"{name}\" was removed"));
                        continue;
                    };
                    if has("scriptpath") {
                        if let Some(stripped) = strip_node_modules_bin(command) {
                            out.insert(name.clone(), Value::String(stripped));
                            changes.push(format!(
                                "scripts entry \"{name}\" was fixed to remove node_modules/.bin reference"
                            ));
                        }
                    }
                }
                for name in removed {
                    out.shift_remove(&name);
                }
                data.insert("scripts".to_string(), Value::Object(out));
            }
            _ => {
                changes.push("Removed invalid \"scripts\"".to_string());
                data.shift_remove("scripts");
            }
        }
    }

    if has("funding") {
        if let Some(Value::String(url)) = data.get("funding").cloned() {
            let mut obj = Map::new();
            obj.insert("url".to_string(), Value::String(url));
            data.insert("funding".to_string(), Value::Object(obj));
            changes.push("\"funding\" was changed to an object with a url attribute".to_string());
        }
    }

    if has("fixRepositoryField") || has("normalizeData") {
        if let Some(Value::Array(repositories)) = data.get("repositories").cloned() {
            if let Some(first) = repositories.first() {
                changes.push(format!(
                    "\"repository\" was set to the first entry in \"repositories\" ({})",
                    data.get("repository").cloned().unwrap_or(Value::Null)
                ));
                data.insert("repository".to_string(), first.clone());
            }
        }
        if let Some(repository) = data.get("repository").cloned() {
            if let Some(url) = repository.as_str() {
                changes.push("\"repository\" was changed from a string to an object".to_string());
                let mut obj = Map::new();
                obj.insert("type".to_string(), Value::String("git".to_string()));
                obj.insert("url".to_string(), Value::String(url.to_string()));
                data.insert("repository".to_string(), Value::Object(obj));
            }
            if let Some(url) = data
                .get("repository")
                .and_then(|r| r.get("url"))
                .and_then(Value::as_str)
                .map(str::to_string)
            {
                if let Some(hosted) = GitHost::from_url(&url, &ho()) {
                    let r = if hosted.get_default_representation() == "shortcut" {
                        hosted.https(&ho())
                    } else {
                        hosted.to_string_js(&ho())
                    };
                    if let Some(r) = r {
                        if r != url {
                            changes.push(format!("\"repository.url\" was normalized to \"{r}\""));
                            if let Some(Value::Object(repo)) = data.get_mut("repository") {
                                repo.insert("url".to_string(), Value::String(r));
                            }
                        }
                    }
                }
            }
        }
    }

    if has("fixDependencies") || has("normalizeData") {
        for dep_type in ["dependencies", "devDependencies", "optionalDependencies"] {
            if let Some(deps) = data.get(dep_type).cloned() {
                let mut second_warning = true;
                if let Some(text) = deps.as_str() {
                    changes.push(format!("\"{dep_type}\" was converted from a string into an object"));
                    let list: Vec<Value> = text
                        .trim()
                        .split(['\n', '\r', ' ', '\t', ','])
                        .filter(|s| !s.is_empty())
                        .map(|s| Value::String(s.to_string()))
                        .collect();
                    data.insert(dep_type.to_string(), Value::Array(list));
                    second_warning = false;
                }
                if let Some(Value::Array(list)) = data.get(dep_type).cloned() {
                    if second_warning {
                        changes.push(format!(
                            "\"{dep_type}\" was converted from an array into an object"
                        ));
                    }
                    let mut obj = Map::new();
                    for dep in list {
                        if let Some(dep) = dep.as_str() {
                            let (name, version) = split_dep(dep.trim());
                            obj.insert(name, Value::String(version));
                        }
                    }
                    data.insert(dep_type.to_string(), Value::Object(obj));
                }
            }
        }

        for deps in ["dependencies", "devDependencies"] {
            if data.contains_key(deps) {
                let valid_object = data.get(deps).is_some_and(Value::is_object);
                if !valid_object {
                    changes.push(format!("Removed invalid \"{deps}\""));
                    data.shift_remove(deps);
                } else {
                    let mut invalid = Vec::new();
                    let mut normalized: Vec<(String, Value)> = Vec::new();
                    if let Some(obj) = data.get(deps).and_then(Value::as_object) {
                        for (name, value) in obj {
                            if !value.is_string() {
                                changes.push(format!("Removed invalid \"{deps}.{name}\""));
                                invalid.push(name.clone());
                                continue;
                            }
                            let original = value.as_str().unwrap();
                            let hosted = GitHost::from_url(original, &ho())
                                .and_then(|h| h.to_string_js(&ho()));
                            if let Some(hosted) = hosted {
                                if hosted != original {
                                    changes.push(format!(
                                        "Normalized git reference to \"{deps}.{name}\""
                                    ));
                                    normalized.push((name.clone(), Value::String(hosted)));
                                }
                            }
                        }
                    }
                    if !invalid.is_empty() {
                        if let Some(Value::Object(obj)) = data.get_mut(deps) {
                            for name in invalid {
                                obj.shift_remove(&name);
                            }
                        }
                    }
                    if !normalized.is_empty() {
                        if let Some(Value::Object(obj)) = data.get_mut(deps) {
                            for (name, value) in normalized {
                                obj.insert(name, value);
                            }
                        }
                    }
                }
            }
        }
    }

    if has("normalizeData") {
        normalize_data(data, changes);
    }

    Ok(())
}

fn strip_node_modules_bin(command: &str) -> Option<String> {
    let lower_prefixes = ["./node_modules/.bin/", ".node_modules/.bin/", "node_modules/.bin/"];
    let normalized = command.replace(['\\', '/'], "/");
    for prefix in [
        "./node_modules/.bin/",
        "node_modules/.bin/",
        ".node_modules/.bin/",
    ] {
        if let Some(rest) = normalized.strip_prefix(prefix) {
            let _ = lower_prefixes;
            return Some(rest.to_string());
        }
    }
    None
}

/// `d.trim().split(/(:?[@\s><=])/)` then name = first, version = rest.
fn split_dep(dep: &str) -> (String, String) {
    let mut name = String::new();
    let mut version = String::new();
    let mut chars = dep.chars().peekable();
    while let Some(c) = chars.peek().copied() {
        if c == '@' && name.is_empty() {
            name.push(c);
            chars.next();
            continue;
        }
        if matches!(c, '@' | ' ' | '\t' | '\n' | '\r' | '>' | '<' | '=') {
            break;
        }
        name.push(c);
        chars.next();
    }
    for c in chars {
        version.push(c);
    }
    let version = version.trim_start_matches('@').trim().to_string();
    (name, version)
}

// ---- asyncSteps -----------------------------------------------------------

pub(crate) fn async_steps(pkg: &mut PackageJson, opts: &mut NormalizeOpts) -> Result<(), PkgError> {
    let steps = opts.steps.clone();
    let has = |name: &str| steps.iter().any(|s| s == name);
    let path = pkg.path().to_path_buf();
    let changes = &mut opts.changes;
    let data = pkg.manifest_mut();
    let name_at_start = data.get("name").and_then(Value::as_str).unwrap_or("").to_string();
    let version_at_start = data.get("version").and_then(Value::as_str).unwrap_or("").to_string();
    let pkg_id = format!("{name_at_start}@{version_at_start}");

    let scripts = data
        .get("scripts")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();

    // gypfile
    if has("gypfile")
        && scripts.get("install").is_none()
        && scripts.get("preinstall").is_none()
        && data.get("gypfile").and_then(Value::as_bool) != Some(false)
    {
        let files = list_dir(&path)?;
        if files.iter().any(|f| f.ends_with(".gyp")) {
            let mut scripts = scripts.clone();
            scripts.insert(
                "install".to_string(),
                Value::String("node-gyp rebuild".to_string()),
            );
            data.insert("scripts".to_string(), Value::Object(scripts));
            data.insert("gypfile".to_string(), Value::Bool(true));
            changes.push("\"scripts.install\" was set to \"node-gyp rebuild\"".to_string());
            changes.push("\"gypfile\" was set to \"true\"".to_string());
        }
    }

    // authors
    if has("authors") && data.get("contributors").is_none() {
        if let Ok(authors_data) = std::fs::read_to_string(path.join("AUTHORS")) {
            let authors: Vec<Value> = authors_data
                .split('\n')
                .map(|line| line.trim_end_matches('\r'))
                .map(|line| {
                    if line.trim_start().starts_with('#') {
                        ""
                    } else {
                        line.trim()
                    }
                })
                .filter(|line| !line.is_empty())
                .map(|line| Value::String(line.to_string()))
                .collect();
            data.insert("contributors".to_string(), Value::Array(authors));
            changes.push(
                "\"contributors\" was auto-populated with the contents of the \"AUTHORS\" file"
                    .to_string(),
            );
        }
    }

    // readme
    if has("readme") && data.get("readme").is_none_or(Value::is_null) {
        let files = list_dir(&path)?;
        let mut readme_file: Option<String> = None;
        for file in &files {
            let lower = file.to_lowercase();
            if !(lower == "readme" || lower.starts_with("readme.")) {
                continue;
            }
            let extension = file.rsplit('.').next().unwrap_or("");
            if !file.contains('.') {
                if file.ends_with("README") {
                    readme_file = Some(file.clone());
                }
            } else if is_markdown_like(extension) {
                readme_file = Some(file.clone());
                break;
            } else if file.ends_with("README") {
                readme_file = Some(file.clone());
            }
        }
        if let Some(readme_file) = readme_file {
            if let Ok(readme) = std::fs::read_to_string(path.join(&readme_file)) {
                data.insert("readme".to_string(), Value::String(readme));
                data.insert(
                    "readmeFilename".to_string(),
                    Value::String(readme_file.clone()),
                );
                changes.push(format!("\"readme\" was set to the contents of {readme_file}"));
                changes.push(format!("\"readmeFilename\" was set to {readme_file}"));
            }
        }
        if data.get("readme").is_none_or(Value::is_null) {
            data.insert(
                "readme".to_string(),
                Value::String("ERROR: No README data found!".to_string()),
            );
        }
    }

    // mans
    if has("mans") {
        let man_dir = data
            .get("directories")
            .and_then(|d| d.get("man"))
            .and_then(Value::as_str)
            .map(secure_and_unixify_path);
        if let (Some(man_dir), None) = (man_dir, data.get("man")) {
            let cwd = path.join(&man_dir);
            let mut mans = Vec::new();
            walk_files(&cwd, &mut |relative| {
                if relative
                    .rsplit('.')
                    .next()
                    .is_some_and(|ext| ext.len() == 1 && ext.chars().all(|c| c.is_ascii_digit()))
                {
                    mans.push(Value::String(relative.to_string()));
                }
            });
            data.insert("man".to_string(), Value::Array(mans));
        }
        normalize_package_man(data, changes);
    }

    // binDir / bin / binRefs
    if has("binDir")
        && data
            .get("directories")
            .and_then(|d| d.get("bin"))
            .and_then(Value::as_str)
            .is_some()
        && data.get("bin").is_none()
    {
        let bin_path = secure_and_unixify_path(
            data.get("directories")
                .and_then(|d| d.get("bin"))
                .and_then(Value::as_str)
                .unwrap_or(""),
        );
        let mut bins = Map::new();
        walk_all(&path.join(&bin_path), "", &mut |relative| {
            if relative.is_empty() || relative.starts_with('.') {
                return;
            }
            bins.insert(
                base_name(relative),
                Value::String(format!("{bin_path}/{relative}")),
            );
        });
        data.insert("bin".to_string(), Value::Object(bins));
    } else if has("bin") || has("binDir") || has("binRefs") {
        normalize_package_bin(data, changes);
    }

    // gitHead
    if has("gitHead") && data.get("gitHead").is_none() {
        let git_root = find_git_root(&path, opts.root.unwrap_or(false));
        let mut head_data = None;
        if let Some(git_root) = git_root {
            if let Ok(head) = std::fs::read_to_string(git_root.join(".git/HEAD")) {
                let head = head.trim();
                if let Some(head_ref) = head.strip_prefix("ref: ") {
                    let head_file = git_root.join(".git").join(head_ref);
                    if let Ok(content) = std::fs::read_to_string(head_file) {
                        head_data = Some(content.trim().to_string());
                    }
                    if head_data.is_none() {
                        if let Ok(refs) = std::fs::read_to_string(git_root.join(".git/packed-refs")) {
                            for line in refs.lines() {
                                let mut parts = line.splitn(2, ' ');
                                let (Some(hash), Some(name)) = (parts.next(), parts.next()) else {
                                    continue;
                                };
                                if hash.len() == 40 && name.trim() == head_ref {
                                    head_data = Some(hash.to_string());
                                    break;
                                }
                            }
                        }
                    }
                } else {
                    head_data = Some(head.to_string());
                }
            }
        }
        if let Some(head) = head_data {
            data.insert("gitHead".to_string(), Value::String(head));
        }
    }

    // fillTypes
    if has("fillTypes") {
        let index = data
            .get("main")
            .cloned()
            .unwrap_or_else(|| Value::String("index.js".to_string()));
        let Some(index) = index.as_str().map(str::to_string) else {
            return Err(PkgError::new(
                "The \"main\" attribute must be of type string.",
            ));
        };
        let has_dts = data.contains_key("types") || data.contains_key("typings");
        if !has_dts {
            let stem = if let Some(pos) = index.rfind('/') {
                &index[pos + 1..]
            } else {
                index.as_str()
            };
            let stem = stem.rsplit_once('.').map(|(s, _)| s).unwrap_or(stem);
            let extless = if let Some(pos) = index.rfind('/') {
                format!("{}/{}", &index[..pos], stem)
            } else {
                stem.to_string()
            };
            let dts = format!("./{extless}.d.ts");
            if path.join(&dts).exists() {
                data.insert("types".to_string(), Value::String(dts));
            }
        }
    }

    // binRefs
    if has("binRefs") && data.get("bin").is_some_and(Value::is_object) {
        if let Some(bin) = data.get("bin").and_then(Value::as_object) {
            for value in bin.values() {
                if let Some(target) = value.as_str() {
                    if !path.join(target).exists() {
                        libnthproclog::log::warn(vec![
                            "package-json".to_string(),
                            pkg_id.clone(),
                            format!("No bin file found at {target}"),
                        ]);
                    }
                }
            }
        }
    }

    Ok(())
}

fn is_markdown_like(extension: &str) -> bool {
    // /\\.m?a?r?k?d?o?w?n?$/i — the suffix must be a subsequence of "markdown".
    let ext = extension.to_lowercase();
    let mut chars = "markdown".chars();
    for c in ext.chars() {
        if !chars.by_ref().any(|m| m == c) {
            return false;
        }
    }
    true
}

fn list_dir(path: &Path) -> Result<Vec<String>, PkgError> {
    let mut names = Vec::new();
    let entries = std::fs::read_dir(path).map_err(|err| PkgError::new(err.to_string()))?;
    for entry in entries.flatten() {
        if let Some(name) = entry.file_name().to_str() {
            names.push(name.to_string());
        }
    }
    names.sort();
    Ok(names)
}

fn walk_files(dir: &Path, callback: &mut dyn FnMut(&str)) {
    fn walk(base: &Path, dir: &Path, callback: &mut dyn FnMut(&str)) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(relative) = path.strip_prefix(base) else {
                continue;
            };
            let relative = relative.to_string_lossy().replace('\\', "/");
            if path.is_dir() {
                walk(base, &path, callback);
            } else {
                callback(&relative);
            }
        }
    }
    walk(dir, dir, callback);
}

fn walk_all(dir: &Path, prefix: &str, callback: &mut dyn FnMut(&str)) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let relative = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        callback(&relative);
        if entry.path().is_dir() {
            walk_all(&entry.path(), &relative, callback);
        }
    }
}

fn find_git_root(path: &Path, root_only: bool) -> Option<PathBuf> {
    let mut current = path.to_path_buf();
    loop {
        if current.join(".git").exists() {
            return Some(current);
        }
        if root_only {
            return None;
        }
        current = current.parent()?.to_path_buf();
    }
}
