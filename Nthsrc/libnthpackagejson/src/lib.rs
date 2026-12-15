//! Port of `@npmcli/package-json` (`lib/index.js`).
//!
//! `PackageJson` loads, edits, normalizes, prepares and fixes a `package.json`.
//! The JS file is split here exactly as upstream: `read_package`, `sort`,
//! `normalize`, `normalize_data`, `license`, `update_*`.
//!
//! FLAG: JS keeps `Symbol.for('indent')` / `Symbol.for('newline')` on the
//! manifest to round-trip the original formatting. `serde_json` does not keep
//! that information, so `save` always writes two-space indented JSON with a
//! newline. A file whose contents are equivalent is still not rewritten.

pub mod builtin_modules;
pub mod license;
pub mod normalize;
pub mod normalize_data;
pub mod read_package;
pub mod sort;
pub mod update_dependencies;
pub mod update_scripts;
pub mod update_workspaces;

use serde_json::{Map, Value};
use std::fmt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct PkgError {
    pub message: String,
    pub code: Option<String>,
}

impl PkgError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            code: None,
        }
    }

    pub fn coded(message: impl Into<String>, code: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            code: Some(code.into()),
        }
    }
}

impl fmt::Display for PkgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for PkgError {}

impl From<std::io::Error> for PkgError {
    fn from(err: std::io::Error) -> Self {
        Self::new(err.to_string())
    }
}

#[derive(Debug, Clone)]
pub struct NormalizeOpts {
    pub steps: Vec<String>,
    pub strict: bool,
    pub allow_legacy_case: bool,
    pub root: Option<bool>,
    /// The JS `changes` array, filled in order.
    pub changes: Vec<String>,
}

impl Default for NormalizeOpts {
    fn default() -> Self {
        Self {
            steps: Vec::new(),
            strict: false,
            allow_legacy_case: false,
            root: None,
            changes: Vec::new(),
        }
    }
}

fn steps(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

pub const FIX_STEPS: [&str; 8] = [
    "binRefs",
    "bundleDependencies",
    "fixName",
    "fixVersionField",
    "fixRepositoryField",
    "fixDependencies",
    "devDependencies",
    "scriptpath",
];

pub const NORMALIZE_STEPS: [&str; 10] = [
    "_id",
    "_attributes",
    "bundledDependencies",
    "bundleDependencies",
    "overrides",
    "optionalDedupe",
    "scripts",
    "funding",
    "bin",
    "binDir",
];

pub const PREPARE_STEPS: [&str; 16] = [
    "_id",
    "_attributes",
    "bundledDependencies",
    "bundleDependencies",
    "bundleDependenciesDeleteFalse",
    "overrides",
    "gypfile",
    "scriptpath",
    "authors",
    "readme",
    "mans",
    "binDir",
    "gitHead",
    "fillTypes",
    "normalizeData",
    "binRefs",
];

#[derive(Debug, Clone, Default)]
pub struct PackageJson {
    path: Option<PathBuf>,
    manifest: Option<Map<String, Value>>,
    read_file_content: String,
    can_save: bool,
}

impl PackageJson {
    pub fn new() -> Self {
        Self {
            can_save: true,
            ..Default::default()
        }
    }

    /// `static create(path, opts)` / `create(path, {data})`
    pub fn create(path: impl AsRef<Path>, data: Option<&Map<String, Value>>) -> Result<Self, PkgError> {
        let mut pkg = Self::new();
        pkg.create_at(path);
        if let Some(data) = data {
            return pkg.update(data);
        }
        Ok(pkg)
    }

    /// `static load(path, opts)` — `create_if_missing` is `opts.create`.
    pub fn load(path: impl AsRef<Path>, create_if_missing: bool) -> Result<Self, PkgError> {
        let mut pkg = Self::new();
        let path = path.as_ref().to_path_buf();
        if !create_if_missing {
            return pkg.load_at(path, false);
        }
        match pkg.load_at(path.clone(), false) {
            Ok(pkg) => Ok(pkg),
            Err(err) if err.message.starts_with("Could not read package.json") => {
                let _ = path;
                pkg.create_at(path);
                Ok(pkg)
            }
            Err(err) => Err(err),
        }
    }

    /// `load(path, parseIndex)`
    pub fn load_at(&mut self, path: impl AsRef<Path>, parse_index: bool) -> Result<Self, PkgError> {
        self.path = Some(path.as_ref().to_path_buf());
        let filename = self
            .filename()
            .ok_or_else(|| PkgError::new("No package.json path"))?;
        match read_package::read(&filename) {
            Ok(content) => {
                self.read_file_content = content.clone();
                self.from_json(&content)
            }
            Err(read_err) => {
                if !parse_index {
                    return Err(read_err);
                }
                let index_file = path.as_ref().join("index.js");
                let Ok(index_content) = std::fs::read_to_string(index_file) else {
                    return Err(read_err);
                };
                match self.from_comment(&index_content) {
                    Ok(pkg) => {
                        self.can_save = false;
                        Ok(pkg.clone())
                    }
                    Err(_) => Err(read_err),
                }
            }
        }
    }

    pub fn from_json(&mut self, data: &str) -> Result<Self, PkgError> {
        let parsed = read_package::parse(data)?;
        let Value::Object(map) = parsed else {
            return Err(PkgError::new("package.json must contain an object"));
        };
        self.manifest = Some(map);
        Ok(self.clone())
    }

    pub fn from_content(&mut self, data: Map<String, Value>) -> Result<Self, PkgError> {
        self.manifest = Some(data);
        self.can_save = false;
        Ok(self.clone())
    }

    /// `fromComment(data)` — `/**package { ... } **/`
    pub fn from_comment(&mut self, data: &str) -> Result<Self, PkgError> {
        let mut parts = data.split("/**package");
        parts.next();
        let Some(rest) = parts.next() else {
            return Err(PkgError::new("File has no package in comments"));
        };
        let body = rest
            .split("**/")
            .next()
            .ok_or_else(|| PkgError::new("File has no package in comments"))?;
        let cleaned: String = body
            .lines()
            .map(|line| line.trim_start().strip_prefix('*').unwrap_or(line))
            .collect::<Vec<_>>()
            .join("\n");
        let parsed = read_package::parse(&cleaned)?;
        let Value::Object(map) = parsed else {
            return Err(PkgError::new("package.json must contain an object"));
        };
        self.manifest = Some(map);
        Ok(self.clone())
    }

    pub fn content(&self) -> Option<&Map<String, Value>> {
        self.manifest.as_ref()
    }

    pub(crate) fn manifest_mut(&mut self) -> &mut Map<String, Value> {
        self.manifest.get_or_insert_with(Map::new)
    }

    pub fn path(&self) -> &Path {
        self.path.as_deref().unwrap_or_else(|| Path::new(""))
    }

    pub fn filename(&self) -> Option<PathBuf> {
        self.path.as_ref().map(|p| p.join("package.json"))
    }

    pub fn create_at(&mut self, path: impl AsRef<Path>) -> &mut Self {
        self.path = Some(path.as_ref().to_path_buf());
        self.manifest = Some(Map::new());
        self
    }

    /// `update(content)` — the only way to set manifest values.
    pub fn update(&mut self, content: &Map<String, Value>) -> Result<Self, PkgError> {
        let mut manifest = self
            .manifest
            .clone()
            .ok_or_else(|| PkgError::new("Can not update without content.  Please `load` or `create`"))?;

        // knownSteps: updateDependencies, updateScripts, updateWorkspaces
        manifest = update_dependencies::update_dependencies(content, &manifest);
        manifest = update_scripts::update_scripts(content, &manifest)?;
        manifest = update_workspaces::update_workspaces(content, &manifest)?;

        for (key, value) in content {
            let known = update_dependencies::DEP_TYPES.contains(&key.as_str())
                || key == "scripts"
                || key == "workspaces";
            if !known {
                manifest.insert(key.clone(), value.clone());
            }
        }
        self.manifest = Some(manifest);
        Ok(self.clone())
    }

    /// `save({ sort })`
    pub fn save(&mut self, sort: bool) -> Result<Option<()>, PkgError> {
        if !self.can_save {
            return Err(PkgError::new("No package.json to save to"));
        }
        let content = self
            .manifest
            .clone()
            .ok_or_else(|| PkgError::new("No package.json to save to"))?;
        let content = if sort {
            sort::package_sort(&content)
        } else {
            content
        };
        let mut file_content = serde_json::to_string_pretty(&Value::Object(content))
            .map_err(|err| PkgError::new(err.to_string()))?;
        file_content.push('\n');
        if file_content.trim() != self.read_file_content.trim() {
            let filename = self
                .filename()
                .ok_or_else(|| PkgError::new("No package.json to save to"))?;
            std::fs::write(filename, &file_content)?;
            self.read_file_content = file_content;
            return Ok(Some(()));
        }
        Ok(None)
    }

    pub fn sync_normalize(&mut self, mut opts: NormalizeOpts) -> Result<Self, PkgError> {
        opts.steps = NORMALIZE_STEPS
            .iter()
            .filter(|s| **s != "_attributes")
            .map(|s| s.to_string())
            .collect();
        normalize::sync_steps(self, &mut opts)?;
        Ok(self.clone())
    }

    pub fn normalize(&mut self, mut opts: NormalizeOpts) -> Result<Self, PkgError> {
        if opts.steps.is_empty() {
            opts.steps = steps(&NORMALIZE_STEPS);
        }
        self.run_normalize(opts)
    }

    pub fn prepare(&mut self, mut opts: NormalizeOpts) -> Result<Self, PkgError> {
        if opts.steps.is_empty() {
            opts.steps = steps(&PREPARE_STEPS);
        }
        self.run_normalize(opts)
    }

    pub fn fix(&mut self, mut opts: NormalizeOpts) -> Result<Self, PkgError> {
        opts.steps = steps(&FIX_STEPS);
        self.run_normalize(opts)
    }

    fn run_normalize(&mut self, mut opts: NormalizeOpts) -> Result<Self, PkgError> {
        if self.manifest.is_none() {
            return Err(PkgError::new("Can not normalize without content"));
        }
        normalize::async_steps(self, &mut opts)?;
        normalize::sync_steps(self, &mut opts)?;
        Ok(self.clone())
    }

    /// `static normalize(path, opts)` — read-package-json-fast behavior.
    pub fn normalize_file(
        path: impl AsRef<Path>,
        opts: NormalizeOpts,
    ) -> Result<Self, PkgError> {
        let mut pkg = Self::load(path, false)?;
        pkg.normalize(opts)
    }

    /// `static prepare(path, opts)`
    pub fn prepare_file(path: impl AsRef<Path>, opts: NormalizeOpts) -> Result<Self, PkgError> {
        let mut pkg = Self::load(path, true)?;
        pkg.prepare(opts)
    }

    /// `static fix(path, opts)`
    pub fn fix_file(path: impl AsRef<Path>, opts: NormalizeOpts) -> Result<Self, PkgError> {
        let mut pkg = Self::load(path, true)?;
        pkg.fix(opts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp_json(content: &str) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("package.json");
        std::fs::write(&path, content).unwrap();
        let dir_path = dir.path().to_path_buf();
        (dir, dir_path)
    }

    #[test]
    fn loads_and_normalizes_name_and_version() {
        let (_dir, path) = temp_json(r#"{"name":"  pkg  ","version":"=1.2.3"}"#);
        let mut pkg = PackageJson::load(&path, false).unwrap();
        let mut opts = NormalizeOpts::default();
        opts.steps = steps(&["_id", "fixName", "fixVersionField", "normalizeData"]);
        pkg.normalize(opts).unwrap();
        let content = pkg.content().unwrap();
        assert_eq!(content.get("name").unwrap(), "pkg");
        assert_eq!(content.get("version").unwrap(), "1.2.3");
        // JS computes `pkgId` before the name/version cleanups, so `_id` keeps them raw.
        assert_eq!(content.get("_id").unwrap(), "  pkg  @=1.2.3");
    }

    #[test]
    fn rejects_invalid_names_and_versions() {
        let (_dir, path) = temp_json(r#"{"name":"../evil","version":"1.0.0"}"#);
        let mut pkg = PackageJson::load(&path, false).unwrap();
        let mut opts = NormalizeOpts::default();
        opts.steps = steps(&["fixName"]);
        assert!(pkg.normalize(opts).is_err());

        let (_dir, path) = temp_json(r#"{"name":"ok","version":"nope"}"#);
        let mut pkg = PackageJson::load(&path, false).unwrap();
        let mut opts = NormalizeOpts::default();
        opts.steps = steps(&["fixVersionField"]);
        assert!(pkg.normalize(opts).is_err());
    }

    #[test]
    fn normalizes_bin_and_bundles() {
        let (_dir, path) = temp_json(
            r#"{"name":"pkg","version":"1.0.0","bin":"./cli.js","bundleDependencies":true,"dependencies":{"a":"1"}}"#,
        );
        let mut pkg = PackageJson::load(&path, false).unwrap();
        pkg.normalize(NormalizeOpts::default()).unwrap();
        let content = pkg.content().unwrap();
        assert_eq!(content["bin"]["pkg"], "cli.js");
        assert_eq!(content["bundleDependencies"], json!(["a"]));
    }

    #[test]
    fn update_merges_known_keys() {
        let (_dir, path) = temp_json(r#"{"name":"pkg","dependencies":{"b":"1"}}"#);
        let mut pkg = PackageJson::load(&path, false).unwrap();
        let content: Map<String, Value> = serde_json::from_value(json!({
            "scripts": {"test": "echo ok"},
            "dependencies": {"a": "2", "b": "3"},
            "custom": 1
        }))
        .unwrap();
        pkg.update(&content).unwrap();
        let manifest = pkg.content().unwrap();
        assert_eq!(manifest["scripts"]["test"], "echo ok");
        assert_eq!(manifest["dependencies"]["a"], "2");
        assert_eq!(manifest["custom"], 1);
    }

    #[test]
    fn update_rejects_bad_scripts_and_workspaces() {
        let (_dir, path) = temp_json(r#"{"name":"pkg"}"#);
        let mut pkg = PackageJson::load(&path, false).unwrap();
        let bad: Map<String, Value> = serde_json::from_value(json!({"scripts": {"x": 1}})).unwrap();
        assert_eq!(
            pkg.update(&bad).unwrap_err().code.as_deref(),
            Some("ESCRIPTSINVALID")
        );
        let bad: Map<String, Value> = serde_json::from_value(json!({"workspaces": []})).unwrap();
        assert_eq!(
            pkg.update(&bad).unwrap_err().code.as_deref(),
            Some("EWORKSPACESINVALID")
        );
    }

    #[test]
    fn save_sorts_and_writes() {
        let (_dir, path) = temp_json(r#"{"version":"1.0.0","name":"pkg"}"#);
        let mut pkg = PackageJson::load(&path, false).unwrap();
        pkg.save(true).unwrap().unwrap();
        let saved = std::fs::read_to_string(path.join("package.json")).unwrap();
        assert!(saved.starts_with("{\n  \"name\""));
        // Same content: no write.
        assert!(pkg.save(true).unwrap().is_none());
    }

    #[test]
    fn prepare_fills_readme_and_git_head() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("package.json"),
            r#"{"name":"pkg","version":"1.0.0"}"#,
        )
        .unwrap();
        std::fs::write(dir.path().join("README.md"), "# Hi\n\nSome text.\n").unwrap();
        let mut pkg = PackageJson::prepare_file(dir.path(), NormalizeOpts::default()).unwrap();
        let content = pkg.content().unwrap();
        assert_eq!(content["readme"], "# Hi\n\nSome text.\n");
        assert_eq!(content["readmeFilename"], "README.md");
        assert!(content.get("bin").is_none());
    }

    #[test]
    fn from_comment_parses_embedded_package() {
        let mut pkg = PackageJson::new();
        pkg.from_comment("/**package\n * { \"name\": \"c\", \"version\": \"1.0.0\" }\n **/")
            .unwrap();
        assert_eq!(pkg.content().unwrap()["name"], "c");
    }
}
