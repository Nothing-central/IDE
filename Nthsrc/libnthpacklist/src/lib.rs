//! Port of `npm-packlist` (`lib/index.js`).
//!
//! `PackWalker` in JS extends `ignore-walk`'s `Walker`. This port is one
//! recursive function and reuses `libnthignorewalk::filter_entry`, so the
//! rule precedence and the parent chain are the same code.
//!
//! FLAG: the JS walker is an `EventEmitter` (`done`, `error`). Here `walk`
//! returns the list or an `io::Error`. The JS `sort()` override for
//! compressibility is kept for directory traversal.
//!
//! FLAG: `tree` is a small local stand-in for an Arborist node. The JS file
//! reads `tree.package`, `tree.edgesOut`, `tree.workspaces`,
//! `tree.isProjectRoot`, and on child nodes `path`, `target`, `isLink`.
//! Those fields are here; the rest of Arborist is not.
//!
//! FLAG: `files[]` glob expansion uses `libnthignorewalk`'s minimatch subset,
//! not the `glob` package. Literal paths, `*`, `?`, `**`, braces and character
//! classes work. Extended globs (`+(a|b)`, `@(x)`) do not.
//!
//! FLAG: `log.warn` calls for the `.gitignore` fallback and for
//! `patchedDependencies` are not emitted; there is no proc-log sink here.

use libnthignorewalk::{filter_entry, glob_rule, parse_rules, Frame, IgnoreRule, Rules};
use libnthpackagejson::PackageJson;
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};

/// Synthetic rule set names. They cannot collide with ignore file names.
const DEFAULT_RULES: &str = "npm-packlist.rules.default";
const GLOBAL_RULES: &str = "npm-packlist.rules.global";
const STRICT_RULES: &str = "npm-packlist.rules.strict";

/// `const defaults = [...]`
const DEFAULTS: [&str; 22] = [
    ".npmignore",
    ".gitignore",
    "**/.git",
    "**/.svn",
    "**/.hg",
    "**/CVS",
    "**/.git/**",
    "**/.svn/**",
    "**/.hg/**",
    "**/CVS/**",
    "/.lock-wscript",
    "/.wafpickle-*",
    "/build/config.gypi",
    "npm-debug.log",
    "**/.npmrc",
    ".*.swp",
    ".DS_Store",
    "**/.DS_Store/**",
    "._*",
    "**/._*/**",
    "*.orig",
    "/archived-packages/**",
];

/// `const strictDefaults = ['/.git']`
const STRICT_DEFAULTS: [&str; 1] = ["/.git"];

// ---------------------------------------------------------------------------
// Tree
// ---------------------------------------------------------------------------

/// The subset of an Arborist `Node` that `npm-packlist` reads.
#[derive(Debug, Clone, Default)]
pub struct Tree {
    /// `node.path` — for a link, the location of the link.
    pub path: PathBuf,
    /// `node.package`
    pub package: Map<String, Value>,
    /// `node.edgesOut`
    pub edges_out: HashMap<String, Edge>,
    /// `tree.workspaces` — the JS field is a Map or `null`. An empty list is
    /// still `Some`, which is truthy in JS and selects the workspace-aware
    /// child ignore-file list.
    pub workspaces: Option<Vec<PathBuf>>,
    /// `tree.isProjectRoot`
    pub is_project_root: bool,
    /// `node.isLink`
    pub is_link: bool,
    /// `node.target`, only set for links.
    pub target: Option<Box<Tree>>,
}

#[derive(Debug, Clone, Default)]
pub struct Edge {
    pub peer: bool,
    pub dev: bool,
    /// `edge.to`
    pub to: Option<Box<Tree>>,
}

#[allow(dead_code)]
fn io_err(err: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, err.to_string())
}

fn read_package(dir: &Path) -> Option<Map<String, Value>> {
    PackageJson::load(dir, false)
        .ok()
        .and_then(|pkg| pkg.content().cloned())
}

fn keys_of(package: &Map<String, Value>, key: &str) -> Vec<String> {
    package
        .get(key)
        .and_then(Value::as_object)
        .map(|map| map.keys().cloned().collect())
        .unwrap_or_default()
}

/// `Object.keys(pkg.bundleDependencies || [])`, with `true` meaning every
/// dependency, like `@npmcli/package-json` normalization produces.
fn bundle_dependencies(package: &Map<String, Value>) -> Vec<String> {
    let value = package
        .get("bundleDependencies")
        .or_else(|| package.get("bundledDependencies"));
    match value {
        Some(Value::Bool(true)) => {
            let mut names = keys_of(package, "dependencies");
            names.extend(keys_of(package, "optionalDependencies"));
            names
        }
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    }
}

/// `new Arborist({ path }).loadActual()`, reduced to what packlist reads: the
/// package manifest, direct edges, workspaces and link targets.
impl Tree {
    pub fn load(path: impl AsRef<Path>) -> io::Result<Tree> {
        let path = std::path::absolute(path.as_ref()).unwrap_or_else(|_| path.as_ref().into());
        let mut seen = HashSet::new();
        load_tree(&path, true, 0, &mut seen)
    }

    /// The package at `path` with no edges or workspaces. Use this when the
    /// caller already knows the tree.
    pub fn from_package(path: impl AsRef<Path>, package: Map<String, Value>) -> Tree {
        Tree {
            path: path.as_ref().to_path_buf(),
            package,
            ..Default::default()
        }
    }
}

fn load_tree(
    path: &Path,
    is_project_root: bool,
    depth: usize,
    seen: &mut HashSet<PathBuf>,
) -> io::Result<Tree> {
    let package = read_package(path).unwrap_or_default();
    let workspaces = Some(workspaces_of(path, &package));
    let mut tree = Tree {
        path: path.to_path_buf(),
        package,
        edges_out: HashMap::new(),
        workspaces,
        is_project_root,
        is_link: false,
        target: None,
    };
    if depth >= 32 {
        return Ok(tree);
    }
    let mut edges = HashMap::new();
    for (kind, peer, dev) in [
        ("dependencies", false, false),
        ("optionalDependencies", false, false),
        ("peerDependencies", true, false),
        ("devDependencies", false, true),
    ] {
        for name in keys_of(&tree.package, kind) {
            edges.entry(name).or_insert(Edge {
                peer,
                dev,
                to: None,
            });
        }
    }
    for name in bundle_dependencies(&tree.package) {
        edges.entry(name).or_insert(Edge::default());
    }

    for (name, edge) in edges.iter_mut() {
        if edge.peer {
            continue;
        }
        // Every edge gets a node when it is installed in this directory's
        // node_modules. Peer edges are left alone, like `edgesOut` for an
        // uninstalled peer.
        let node_path = path.join("node_modules").join(name);
        let Ok(meta) = std::fs::symlink_metadata(&node_path) else {
            continue;
        };
        let is_link = meta.file_type().is_symlink();
        let real = if is_link {
            std::fs::canonicalize(&node_path).unwrap_or_else(|_| node_path.clone())
        } else {
            node_path.clone()
        };
        if !real.is_dir() {
            continue;
        }
        if !seen.insert(real.clone()) {
            continue;
        }
        let loaded = match load_tree(&real, false, depth + 1, seen) {
            Ok(tree) => tree,
            Err(_) => continue,
        };
        let node = if is_link {
            Tree {
                path: node_path,
                package: loaded.package.clone(),
                edges_out: loaded.edges_out.clone(),
                workspaces: loaded.workspaces.clone(),
                is_project_root: false,
                is_link: true,
                target: Some(Box::new(loaded)),
            }
        } else {
            loaded
        };
        edge.to = Some(Box::new(node));
    }
    tree.edges_out = edges;
    Ok(tree)
}

fn workspace_patterns(package: &Map<String, Value>) -> Vec<String> {
    let value = package.get("workspaces");
    let list = match value {
        Some(Value::Array(items)) => Some(items),
        Some(Value::Object(map)) => map.get("packages").and_then(Value::as_array),
        _ => None,
    };
    list.map(|items| {
        items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect()
    })
    .unwrap_or_default()
}

fn workspaces_of(path: &Path, package: &Map<String, Value>) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for pattern in workspace_patterns(package) {
        for dir in expand_dirs(path, &pattern) {
            out.push(dir);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Paths and globs
// ---------------------------------------------------------------------------

fn normalize_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn rel_path(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .map(normalize_path)
        .unwrap_or_else(|_| normalize_path(path))
}

fn join_rel(base: &str, file: &str) -> String {
    if base.is_empty() {
        file.to_string()
    } else {
        format!("{base}/{file}")
    }
}

fn has_magic(pattern: &str) -> bool {
    pattern.contains(['*', '?', '[', '{'])
}

/// `globSync(pattern, { cwd, withFileTypes: true, dot: true })`. Returns
/// `(relative path, is_dir)`.
fn expand_glob(root: &Path, pattern: &str) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    if pattern.is_empty() {
        return out;
    }
    if !has_magic(pattern) {
        let path = root.join(pattern);
        if let Ok(meta) = std::fs::metadata(&path) {
            out.push((pattern.trim_start_matches('/').to_string(), meta.is_dir()));
        }
        return out;
    }
    let rule: IgnoreRule = glob_rule(pattern.trim_start_matches('/'));
    scan_glob(root, root, &rule, &mut out);
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn scan_glob(root: &Path, dir: &Path, rule: &IgnoreRule, out: &mut Vec<(String, bool)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|entry| entry.file_name().to_str().map(str::to_string))
        .collect();
    names.sort();
    for name in names {
        let path = dir.join(&name);
        let rel = rel_path(root, &path);
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        if rule.matches(&rel, false) {
            out.push((rel, meta.is_dir()));
        }
        if meta.is_dir()
            && !std::fs::symlink_metadata(&path)
                .map(|m| m.file_type().is_symlink())
                .unwrap_or(false)
        {
            scan_glob(root, &path, rule, out);
        }
    }
}

fn expand_dirs(root: &Path, pattern: &str) -> Vec<PathBuf> {
    expand_glob(root, pattern)
        .into_iter()
        .filter(|(_, is_dir)| *is_dir)
        .map(|(rel, _)| root.join(rel))
        .collect()
}

// ---------------------------------------------------------------------------
// Package rules (`processPackage`)
// ---------------------------------------------------------------------------

struct PackageRules {
    /// `files` is present (even an empty array is truthy in JS).
    files_present: bool,
    files_text: String,
    strict_text: String,
}

fn package_rules(tree: &Tree, dir: &Path) -> PackageRules {
    let files = tree.package.get("files").and_then(Value::as_array);
    let mut ignores: Vec<String> = Vec::new();

    if let Some(entries) = files {
        for entry in entries.iter().filter_map(Value::as_str) {
            let is_negation = entry.starts_with('!');
            let mut pattern = if is_negation {
                entry.trim_start_matches('!').to_string()
            } else {
                entry.to_string()
            };
            // `.replace(/^\.?\//, '').replace(/\/+$/, '')`
            if let Some(rest) = pattern.strip_prefix("./") {
                pattern = rest.to_string();
            } else if let Some(rest) = pattern.strip_prefix('/') {
                pattern = rest.to_string();
            }
            pattern = pattern.trim_end_matches('/').to_string();
            if pattern.is_empty() {
                continue;
            }

            let prefix = if is_negation { "" } else { "!" };
            for (rel, is_dir) in expand_glob(dir, &pattern) {
                if rel.is_empty() {
                    continue;
                }
                if is_dir {
                    ignores.push(format!("{prefix}/{rel}"));
                    ignores.push(format!("{prefix}/{rel}/**"));
                } else {
                    ignores.push(format!("{prefix}/{rel}"));
                }
            }
        }
    }

    let mut strict: Vec<String> = STRICT_DEFAULTS.iter().map(|s| s.to_string()).collect();
    strict.extend(
        [
            "!/package.json",
            "!/readme{,.*[^~$]}",
            "!/copying{,.*[^~$]}",
            "!/license{,.*[^~$]}",
            "!/licence{,.*[^~$]}",
            "/.git",
            "/node_modules",
            ".npmrc",
            "/package-lock.json",
            "/npm-shrinkwrap.json",
            "/yarn.lock",
            "/pnpm-lock.yaml",
            "/bun.lockb",
            "/bun.lock",
            "/.npm-extension.mjs",
            "/.npm-extension.cjs",
        ]
        .iter()
        .map(|s| s.to_string()),
    );

    if let Some(browser) = tree.package.get("browser").and_then(Value::as_str) {
        strict.push(format!("!/{browser}"));
    }
    if let Some(main) = tree.package.get("main").and_then(Value::as_str) {
        strict.push(format!("!/{main}"));
    }
    if let Some(bin) = tree.package.get("bin").and_then(Value::as_object) {
        for path in bin.values().filter_map(Value::as_str) {
            strict.push(format!("!/{path}"));
        }
    }

    if tree.is_project_root {
        if let Some(patched) = tree
            .package
            .get("patchedDependencies")
            .and_then(Value::as_object)
        {
            for patch in patched.values().filter_map(Value::as_str) {
                let mut rel = patch.replace('\\', "/");
                if let Some(rest) = rel.strip_prefix("./") {
                    rel = rest.to_string();
                } else if let Some(rest) = rel.strip_prefix('/') {
                    rel = rest.to_string();
                }
                rel = rel.trim_end_matches('/').to_string();
                if rel.is_empty()
                    || rel.starts_with('/')
                    || rel == ".."
                    || rel.starts_with("../")
                    || rel.contains("/../")
                {
                    continue;
                }
                strict.push(format!("/{rel}"));
            }
        }
    }

    let mut rules: Vec<String> = Vec::new();
    if files.is_some() {
        rules.push("*".to_string());
        rules.extend(ignores);
        rules.push(String::new());
    }
    PackageRules {
        files_present: files.is_some(),
        files_text: rules.join("\n"),
        strict_text: format!("{}\n", strict.join("\n")),
    }
}

fn default_rules_text(additional: &[String]) -> String {
    let mut rules: Vec<String> = DEFAULTS.iter().map(|s| s.to_string()).collect();
    rules.extend(additional.iter().cloned());
    format!("{}\n", rules.join("\n"))
}

// ---------------------------------------------------------------------------
// Walker
// ---------------------------------------------------------------------------

/// `packlist(tree, opts)`. JS options are `path`, `prefix`, `workspaces`,
/// `globalIgnoreFile`, `isPackage` and `ignoreFiles`.
#[derive(Debug, Clone, Default)]
pub struct WalkOptions {
    pub path: Option<PathBuf>,
    pub prefix: Option<PathBuf>,
    pub workspaces: Option<Vec<PathBuf>>,
    pub global_ignore_file: Option<PathBuf>,
    /// Internal; the public `walk()` always passes `true`.
    pub is_package: bool,
    /// Internal; set by `gatherBundles`.
    pub ignore_files: Option<Vec<String>>,
    /// Internal; the text of `global_ignore_file`, read once by `walk()`.
    pub global_ignore_rules: Option<String>,
}

/// `walk(tree, options)` — paths relative to the tree, in traversal order.
pub fn walk(tree: &Tree, opts: &WalkOptions) -> io::Result<Vec<String>> {
    let root = opts.path.clone().unwrap_or_else(|| tree.path.clone());
    let root = std::path::absolute(&root).unwrap_or(root);
    let ignore_files = opts.ignore_files.clone().unwrap_or_else(|| {
        vec![
            DEFAULT_RULES.to_string(),
            GLOBAL_RULES.to_string(),
            "package.json".to_string(),
            ".npmignore".to_string(),
            ".gitignore".to_string(),
            STRICT_RULES.to_string(),
        ]
    });
    let mut opts = opts.clone();
    if opts.global_ignore_rules.is_none() {
        if let Some(file) = &opts.global_ignore_file {
            opts.global_ignore_rules = Some(std::fs::read_to_string(file).unwrap_or_default());
        }
    }
    let mut seen = HashSet::new();
    walk_package(tree, &root, &ignore_files, &opts, &mut seen)
}

/// `walk` starting from a directory with no Arborist tree: reads
/// `package.json` and `node_modules` itself.
pub fn pack_dir(dir: impl AsRef<Path>, opts: &WalkOptions) -> io::Result<Vec<String>> {
    let tree = Tree::load(dir)?;
    walk(&tree, opts)
}

fn walk_package(
    tree: &Tree,
    root: &Path,
    ignore_files: &[String],
    opts: &WalkOptions,
    seen: &mut HashSet<PathBuf>,
) -> io::Result<Vec<String>> {
    let mut result = Vec::new();
    let mut set = HashSet::new();
    let additional = additional_defaults(root, opts);
    walk_dir(
        tree,
        root,
        root,
        &[],
        ignore_files,
        &additional,
        false,
        opts,
        &mut result,
        &mut set,
    )?;

    gather_bundles(tree, root, seen, &mut result, &mut set)?;
    Ok(result)
}

fn additional_defaults(dir: &Path, opts: &WalkOptions) -> Vec<String> {
    let (Some(prefix), Some(workspaces)) = (&opts.prefix, &opts.workspaces) else {
        return Vec::new();
    };
    let path = normalize_path(dir);
    let prefix = normalize_path(prefix);
    let workspaces: Vec<String> = workspaces.iter().map(|w| normalize_path(w)).collect();
    if path != prefix && workspaces.iter().any(|w| *w == path) {
        // Read the ignore files between the workspaces root and this
        // workspace, so the workspace does not lose their rules.
        let rel = dir
            .parent()
            .and_then(|parent| parent.strip_prefix(prefix.as_str()).ok())
            .map(normalize_path)
            .unwrap_or_default();
        read_out_of_tree_ignore_files(Path::new(&prefix), &rel)
    } else if path == prefix {
        workspaces
            .iter()
            .filter_map(|workspace| {
                Path::new(workspace)
                    .strip_prefix(&path)
                    .ok()
                    .map(normalize_path)
            })
            .collect()
    } else {
        Vec::new()
    }
}

fn read_out_of_tree_ignore_files(root: &Path, rel: &str) -> Vec<String> {
    let mut result = Vec::new();
    let mut current = root.to_path_buf();
    let mut current_rel = rel.to_string();
    loop {
        for file in [".npmignore", ".gitignore"] {
            if let Ok(content) = std::fs::read_to_string(current.join(file)) {
                result.push(content);
                break;
            }
        }
        if current_rel.is_empty() {
            break;
        }
        let first = current_rel
            .split('/')
            .next()
            .unwrap_or_default()
            .to_string();
        current = current.join(&first);
        current_rel = current_rel
            .strip_prefix(&first)
            .unwrap_or_default()
            .trim_start_matches('/')
            .to_string();
    }
    result
}

#[allow(clippy::too_many_arguments)]
fn walk_dir(
    tree: &Tree,
    dir: &Path,
    root: &Path,
    chain: &[Frame],
    ignore_files: &[String],
    additional: &[String],
    exact: bool,
    opts: &WalkOptions,
    result: &mut Vec<String>,
    set: &mut HashSet<String>,
) -> io::Result<()> {
    let mut names = read_names(dir)?;
    names.sort_by(|a, b| pack_sort(a, b));
    if names.is_empty() {
        return Ok(());
    }

    let rules = dir_rules(tree, dir, ignore_files, additional, opts)?;

    let mut kept = Vec::new();
    for name in &names {
        // `stat()`: refuse names that are invalid on Windows.
        if name.contains('*') {
            continue;
        }
        let file = filter_entry(chain, &rules, ignore_files, name, false, None, exact);
        let as_dir = filter_entry(chain, &rules, ignore_files, name, true, None, exact);
        if file || as_dir {
            kept.push((name.clone(), file, as_dir));
        }
    }

    for (name, file, as_dir) in kept {
        let abs = dir.join(&name);
        let Ok(meta) = std::fs::symlink_metadata(&abs) else {
            continue;
        };
        // `onstat`: only files and directories; symlinks are skipped.
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            if !as_dir {
                continue;
            }
            let child_exact = file
                || filter_entry(
                    chain,
                    &rules,
                    ignore_files,
                    &format!("{name}/"),
                    false,
                    None,
                    exact,
                );
            let mut child_chain = chain.to_vec();
            child_chain.push(Frame {
                basename: name.clone(),
                rules: rules.clone(),
                exact,
            });
            let child_ignore = child_ignore_files(tree, dir, &name);
            let child_additional = additional_defaults(&abs, opts);
            walk_dir(
                tree,
                &abs,
                root,
                &child_chain,
                &child_ignore,
                &child_additional,
                child_exact,
                opts,
                result,
                set,
            )?;
        } else if meta.is_file() && file {
            let rel = rel_path(root, &abs);
            if set.insert(rel.clone()) {
                result.push(rel);
            }
        }
    }
    Ok(())
}

fn read_names(dir: &Path) -> io::Result<Vec<String>> {
    Ok(std::fs::read_dir(dir)?
        .flatten()
        .filter_map(|entry| entry.file_name().to_str().map(str::to_string))
        .collect())
}

fn dir_rules(
    tree: &Tree,
    dir: &Path,
    ignore_files: &[String],
    additional: &[String],
    opts: &WalkOptions,
) -> io::Result<Rules> {
    let pkg = package_rules(tree, dir);
    let mut rules: Rules = HashMap::new();
    for name in ignore_files {
        match name.as_str() {
            DEFAULT_RULES => {
                rules.insert(name.clone(), parse_rules(&default_rules_text(additional)));
            }
            GLOBAL_RULES => {
                if let Some(text) = &opts.global_ignore_rules {
                    if !text.is_empty() {
                        rules.insert(name.clone(), parse_rules(text));
                    }
                }
            }
            STRICT_RULES => {
                rules.insert(name.clone(), parse_rules(&pkg.strict_text));
            }
            "package.json" => {
                if pkg.files_present {
                    rules.insert(name.clone(), parse_rules(&pkg.files_text));
                }
            }
            other => {
                let path = dir.join(other);
                if path.is_file() {
                    rules.insert(name.clone(), parse_rules(&std::fs::read_to_string(path)?));
                }
            }
        }
    }

    // `filterEntries`: package.json means no .npmignore or .gitignore;
    // .npmignore means no .gitignore.
    if rules.contains_key("package.json") {
        rules.remove(".npmignore");
        rules.remove(".gitignore");
    } else if rules.contains_key(".npmignore") {
        rules.remove(".gitignore");
    }
    Ok(rules)
}

fn child_ignore_files(tree: &Tree, dir: &Path, name: &str) -> Vec<String> {
    let mut workspace = false;
    if let Some(workspaces) = &tree.workspaces {
        let entry = normalize_path(&dir.join(name));
        workspace = workspaces
            .iter()
            .any(|workspace| normalize_path(workspace) == entry);
    }
    if workspace {
        vec![
            DEFAULT_RULES.to_string(),
            "package.json".to_string(),
            ".npmignore".to_string(),
            ".gitignore".to_string(),
            STRICT_RULES.to_string(),
        ]
    } else {
        vec![
            DEFAULT_RULES.to_string(),
            ".npmignore".to_string(),
            ".gitignore".to_string(),
            STRICT_RULES.to_string(),
        ]
    }
}

/// `sort(a, b)` — extname, then basename, then the whole path. JS uses
/// `localeCompare(..., 'en')`; for ASCII names byte order matches.
fn pack_sort(a: &str, b: &str) -> std::cmp::Ordering {
    let key = |name: &str| {
        let path = Path::new(name);
        (
            path.extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default(),
            path.file_name()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default(),
        )
    };
    let (ext_a, base_a) = key(a);
    let (ext_b, base_b) = key(b);
    ext_a.cmp(&ext_b).then(base_a.cmp(&base_b)).then(a.cmp(b))
}

// ---------------------------------------------------------------------------
// Bundled dependencies
// ---------------------------------------------------------------------------

fn gather_bundles(
    tree: &Tree,
    pack_root: &Path,
    seen: &mut HashSet<PathBuf>,
    result: &mut Vec<String>,
    set: &mut HashSet<String>,
) -> io::Result<()> {
    if !seen.insert(tree.path.clone()) {
        return Ok(());
    }

    let to_bundle: Vec<String> = if tree.is_project_root {
        bundle_dependencies(&tree.package)
    } else {
        let mut names = keys_of(&tree.package, "dependencies");
        names.extend(keys_of(&tree.package, "optionalDependencies"));
        names
    };

    for dep in to_bundle {
        let Some(edge) = tree.edges_out.get(&dep) else {
            continue;
        };
        if edge.peer || edge.dev {
            continue;
        }
        let Some(node) = &edge.to else {
            continue;
        };
        let node_path = node.path.clone();
        let target = node.target.as_deref().unwrap_or(node);

        // Link nodes get default rules; regular bundled deps rely on the
        // parent package's rules, and their own .npmignore is not read.
        let mut ignore_files = Vec::new();
        if node.is_link {
            ignore_files.push(DEFAULT_RULES.to_string());
        }
        ignore_files.push("package.json".to_string());
        if node.is_link {
            ignore_files.push(".npmignore".to_string());
            ignore_files.push(".gitignore".to_string());
        }
        ignore_files.push(STRICT_RULES.to_string());

        let mut sub_result = Vec::new();
        let mut sub_set = HashSet::new();
        walk_dir(
            target,
            &node_path,
            &node_path,
            &[],
            &ignore_files,
            &[],
            false,
            &WalkOptions::default(),
            &mut sub_result,
            &mut sub_set,
        )?;
        gather_bundles(target, &node_path, seen, &mut sub_result, &mut sub_set)?;

        let relative_from = rel_path(pack_root, &node_path);
        for file in sub_result {
            let joined = join_rel(&relative_from, &file);
            if set.insert(joined.clone()) {
                result.push(joined);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

    fn write(path: &Path, content: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    #[allow(dead_code)]
    fn tree_for(root: &Path) -> Tree {
        Tree::from_package(
            root,
            serde_json::from_value(json!({"name": "fixture", "version": "1.0.0"})).unwrap(),
        )
    }

    #[test]
    fn applies_defaults_and_files_field() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(
            &root.join("package.json"),
            r#"{"name":"pkg","version":"1.0.0","files":["lib"]}"#,
        );
        write(&root.join("lib/index.js"), "");
        write(&root.join("lib/sub/deep.js"), "");
        write(&root.join("test.js"), "");
        write(&root.join(".npmignore"), "lib\n");
        write(&root.join("node_modules/dep/index.js"), "");
        write(&root.join(".git/config"), "");

        let mut tree = Tree::load(root).unwrap();
        tree.is_project_root = true;
        let files = walk(&tree, &WalkOptions::default()).unwrap();
        // `sort()` compares extensions first: `sub` (no extension) before
        // `index.js`, so the nested directory is walked first.
        assert_eq!(
            files,
            vec![
                "lib/sub/deep.js".to_string(),
                "lib/index.js".to_string(),
                "package.json".to_string(),
            ]
        );
    }

    #[test]
    fn npmignore_beats_gitignore() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(
            &root.join("package.json"),
            r#"{"name":"pkg","version":"1.0.0"}"#,
        );
        write(&root.join(".npmignore"), "other.txt\n");
        write(&root.join(".gitignore"), "secret.txt\n");
        write(&root.join("other.txt"), "");
        write(&root.join("secret.txt"), "");

        let files = pack_dir(root, &WalkOptions::default()).unwrap();
        assert!(files.contains(&"package.json".to_string()));
        assert!(!files.contains(&"other.txt".to_string()));
        // .npmignore wins, so .gitignore rules are not applied.
        assert!(files.contains(&"secret.txt".to_string()));
    }

    #[test]
    fn gitignore_applies_without_npmignore() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(
            &root.join("package.json"),
            r#"{"name":"pkg","version":"1.0.0"}"#,
        );
        write(&root.join(".gitignore"), "secret.txt\n");
        write(&root.join("secret.txt"), "");
        write(&root.join("open.txt"), "");

        let files = pack_dir(root, &WalkOptions::default()).unwrap();
        assert!(files.contains(&"open.txt".to_string()));
        assert!(!files.contains(&"secret.txt".to_string()));
    }

    #[test]
    fn strict_rules_keep_main_bin_and_readme() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(
            &root.join("package.json"),
            r#"{"name":"pkg","version":"1.0.0","main":"index.js","bin":{"pkg":"cli.js"},"files":["lib"]}"#,
        );
        write(&root.join("index.js"), "");
        write(&root.join("cli.js"), "");
        write(&root.join("README.md"), "# hi\n");
        write(&root.join("lib/a.js"), "");
        write(&root.join("package-lock.json"), "{}");

        let files = pack_dir(root, &WalkOptions::default()).unwrap();
        assert!(files.contains(&"index.js".to_string()));
        assert!(files.contains(&"cli.js".to_string()));
        assert!(files.contains(&"README.md".to_string()));
        assert!(files.contains(&"lib/a.js".to_string()));
        assert!(!files.contains(&"package-lock.json".to_string()));
    }

    #[test]
    fn bundles_dependency_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(
            &root.join("package.json"),
            r#"{"name":"pkg","version":"1.0.0","bundleDependencies":["dep"],"dependencies":{"dep":"1"}}"#,
        );
        write(&root.join("index.js"), "");
        write(
            &root.join("node_modules/dep/package.json"),
            r#"{"name":"dep","version":"1.0.0"}"#,
        );
        write(&root.join("node_modules/dep/index.js"), "");
        write(&root.join("node_modules/dep/.npmignore"), "ignored.js\n");
        write(&root.join("node_modules/dep/ignored.js"), "");

        let files = pack_dir(root, &WalkOptions::default()).unwrap();
        assert!(files.contains(&"index.js".to_string()));
        assert!(files.contains(&"node_modules/dep/index.js".to_string()));
        assert!(files.contains(&"node_modules/dep/package.json".to_string()));
        // Bundled deps do not read their own .npmignore.
        assert!(files.contains(&"node_modules/dep/ignored.js".to_string()));
    }

    #[test]
    fn scoped_files_pattern_expands() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(
            &root.join("package.json"),
            r#"{"name":"pkg","version":"1.0.0","files":["dist-*"]}"#,
        );
        write(&root.join("dist-a/a.js"), "");
        write(&root.join("dist-b/b.js"), "");
        write(&root.join("other.js"), "");

        let files = pack_dir(root, &WalkOptions::default()).unwrap();
        assert!(files.contains(&"dist-a/a.js".to_string()));
        assert!(files.contains(&"dist-b/b.js".to_string()));
        assert!(!files.contains(&"other.js".to_string()));
    }
}
