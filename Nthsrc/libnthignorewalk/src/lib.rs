//! Port of `ignore-walk` (`lib/index.js`).
//!
//! FLAG: the JS `EventEmitter` walkers are one recursive function here. Errors
//! propagate with `?` instead of `error` events, and the walker is blocking.
//! The `.ignore`/`.npmignore` parsing and parent `filterEntry` chain follow the
//! JS order.

mod glob;

use glob::Rule;
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

pub use glob::Rule as IgnoreRule;

/// Parse ignore-file text into rules, one per non-empty, non-comment line.
pub fn parse_rules(text: &str) -> Vec<IgnoreRule> {
    text.split('\n')
        .map(|line| line.trim_end_matches('\r'))
        .filter(|line| {
            let trimmed = line.trim();
            !(trimmed.starts_with('#') || trimmed.is_empty())
        })
        .map(|line| glob::rule(line.trim()))
        .collect()
}

/// A glob rule for `files` field expansion (no `matchBase`).
pub fn glob_rule(pattern: &str) -> IgnoreRule {
    glob::glob(pattern)
}

#[derive(Debug, Clone)]
pub struct WalkOpts {
    pub path: PathBuf,
    pub ignore_files: Vec<String>,
    pub include_empty: bool,
    pub follow: bool,
    pub exact: bool,
}

impl Default for WalkOpts {
    fn default() -> Self {
        Self {
            path: PathBuf::from("."),
            ignore_files: vec![".ignore".to_string()],
            include_empty: false,
            follow: false,
            exact: false,
        }
    }
}

pub type Rules = HashMap<String, Vec<Rule>>;

#[derive(Clone)]
pub struct Frame {
    pub basename: String,
    pub rules: Rules,
    pub exact: bool,
}

/// `walk(opts)` — relative paths, sorted with `localeCompare` order.
pub fn walk(opts: &WalkOpts) -> io::Result<Vec<String>> {
    let root = std::path::absolute(&opts.path).unwrap_or_else(|_| opts.path.clone());
    let mut result = Vec::new();
    let chain: Vec<Frame> = Vec::new();
    walk_dir(&root, &chain, opts, &root, &mut result)?;
    let mut files: Vec<String> = result
        .into_iter()
        .map(|entry| {
            if entry.starts_with('@') {
                format!("./{entry}")
            } else {
                entry
            }
        })
        .collect();
    files.sort();
    Ok(files)
}

fn walk_dir(
    path: &Path,
    chain: &[Frame],
    opts: &WalkOpts,
    root: &Path,
    result: &mut Vec<String>,
) -> io::Result<()> {
    let mut entries: Vec<String> = std::fs::read_dir(path)?
        .flatten()
        .filter_map(|e| e.file_name().to_str().map(str::to_string))
        .collect();
    entries.sort();

    if entries.is_empty() {
        if opts.include_empty {
            result.push(relative(path, root));
        }
        return Ok(());
    }

    let rules = read_rules(path, &entries, &opts.ignore_files)?;
    let exact = opts.exact;

    let mut kept: Vec<(String, bool, bool)> = Vec::new();
    for entry in &entries {
        let pass_file = filter_entry(chain, &rules, &opts.ignore_files, entry, false, None, exact);
        let pass_dir = filter_entry(chain, &rules, &opts.ignore_files, entry, true, None, exact);
        if pass_file || pass_dir {
            kept.push((entry.clone(), pass_file, pass_dir));
        }
    }

    for (entry, file, dir) in kept {
        let abs = path.join(&entry);
        let metadata = if opts.follow {
            std::fs::metadata(&abs)
        } else {
            std::fs::symlink_metadata(&abs)
        };
        let metadata = match metadata {
            Ok(m) => m,
            Err(_) => continue,
        };
        if !metadata.is_dir() {
            if file {
                result.push(relative(&abs, root));
            }
            continue;
        }
        if !dir {
            continue;
        }
        let child_exact = file
            || filter_entry(
                chain,
                &rules,
                &opts.ignore_files,
                &format!("{entry}/"),
                false,
                None,
                exact,
            );
        let mut child_chain = chain.to_vec();
        child_chain.push(Frame {
            basename: entry.clone(),
            rules: rules.clone(),
            exact,
        });
        let child_opts = WalkOpts {
            path: abs.clone(),
            ignore_files: opts.ignore_files.clone(),
            include_empty: opts.include_empty,
            follow: opts.follow,
            exact: child_exact,
        };
        walk_dir(&abs, &child_chain, &child_opts, root, result)?;
    }

    Ok(())
}

fn relative(path: &Path, root: &Path) -> String {
    path.strip_prefix(root)
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| path.to_string_lossy().to_string())
}

fn read_rules(dir: &Path, entries: &[String], ignore_files: &[String]) -> io::Result<Rules> {
    let mut rules = HashMap::new();
    for file in ignore_files {
        if !entries.iter().any(|e| e == file) {
            continue;
        }
        let data = std::fs::read_to_string(dir.join(file))?;
        rules.insert(file.clone(), parse_rules(&data));
    }
    Ok(rules)
}

/// `IgnoreWalker#filterEntry(entry, partial)` — walks the parent chain
/// outermost first, then the current directory's rules in `ignore_files`
/// order.
#[allow(clippy::too_many_arguments)]
pub fn filter_entry(
    chain: &[Frame],
    rules: &Rules,
    ignore_files: &[String],
    entry: &str,
    partial: bool,
    entry_basename: Option<&str>,
    exact: bool,
) -> bool {
    let mut included = true;

    if let Some((parent, rest)) = chain.split_last() {
        let trimmed = entry.trim_end_matches('/');
        let parent_entry = format!("{}/{}", parent.basename, trimmed);
        let parent_basename = entry_basename.unwrap_or(entry);
        included = filter_entry(
            rest,
            &parent.rules,
            ignore_files,
            &parent_entry,
            partial,
            Some(parent_basename),
            parent.exact,
        );
        if !included && !exact {
            return false;
        }
    }

    let e = entry.trim_end_matches('/');
    let eb = entry_basename.unwrap_or(entry).trim_end_matches('/');

    for file in ignore_files {
        let Some(file_rules) = rules.get(file) else {
            continue;
        };
        for rule in file_rules {
            if rule.negate == included {
                continue;
            }
            let is_relative = entry_basename.is_some() && rule.is_relative();
            let matched = rule.matches(&format!("/{e}"), false)
                || rule.matches(e, false)
                || (partial
                    && (rule.matches(&format!("/{e}/"), false)
                        || rule.matches(&format!("{e}/"), false)
                        || (rule.negate
                            && (rule.matches(&format!("/{e}"), true) || rule.matches(e, true)))
                        || (is_relative
                            && (rule.matches(&format!("/{eb}/"), false)
                                || rule.matches(&format!("{eb}/"), false)
                                || (rule.negate
                                    && (rule.matches(&format!("/{eb}"), true)
                                        || rule.matches(eb, true)))))));
            if matched {
                included = rule.negate;
            }
        }
    }

    included
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write(path: &Path, content: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    #[test]
    fn honors_ignore_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(&root.join(".ignore"), "*.log\n!keep.log\n");
        write(&root.join("a.log"), "");
        write(&root.join("keep.log"), "");
        write(&root.join("lib/index.js"), "");
        let opts = WalkOpts {
            path: root.to_path_buf(),
            ..Default::default()
        };
        let files = walk(&opts).unwrap();
        assert!(files.contains(&"lib/index.js".to_string()));
        assert!(files.contains(&"keep.log".to_string()));
        assert!(!files.contains(&"a.log".to_string()));
    }

    #[test]
    fn parent_rules_apply_to_children() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(&root.join(".ignore"), "sub/secret.js\n");
        write(&root.join("sub/secret.js"), "");
        write(&root.join("sub/open.js"), "");
        let opts = WalkOpts {
            path: root.to_path_buf(),
            ..Default::default()
        };
        let files = walk(&opts).unwrap();
        assert!(files.contains(&"sub/open.js".to_string()));
        assert!(!files.contains(&"sub/secret.js".to_string()));
    }

    #[test]
    fn nested_ignore_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(&root.join("a/.ignore"), "*.tmp\n");
        write(&root.join("a/x.tmp"), "");
        write(&root.join("a/x.js"), "");
        write(&root.join("b/x.tmp"), "");
        let opts = WalkOpts {
            path: root.to_path_buf(),
            ..Default::default()
        };
        let files = walk(&opts).unwrap();
        assert!(files.contains(&"a/x.js".to_string()));
        assert!(!files.contains(&"a/x.tmp".to_string()));
        assert!(files.contains(&"b/x.tmp".to_string()));
    }

    #[test]
    fn include_empty_dirs() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir(root.join("empty")).unwrap();
        let opts = WalkOpts {
            path: root.to_path_buf(),
            include_empty: true,
            ..Default::default()
        };
        let files = walk(&opts).unwrap();
        assert_eq!(files, vec!["empty".to_string()]);
    }
}
