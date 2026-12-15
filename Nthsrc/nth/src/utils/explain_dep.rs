//! Port of `lib/utils/explain-dep.js`.
//!
//! Arborist passes real `Node`/`Edge` instances into this module. Those classes
//! are not ported yet, and half their surface (getters, links, metadata) is not
//! needed to render an explanation — JS only reads a dozen fields. The port
//! therefore takes `serde_json::Value` for nodes and edges, using the same
//! camelCase key names, and will be retyped against `libntharborist` once it
//! exists. FLAG: field access is checked at run time here, not compile time.

use libnthchalk::Chalk;
use serde_json::Value;
use std::collections::BTreeSet;

fn truthy(node: &Value, key: &str) -> bool {
    node.get(key)
        .map(|v| v.as_bool().unwrap_or(false))
        .unwrap_or(false)
}

fn string_field<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn array_field<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

/// `colorType(type, chalk)`
fn color_type(type_: &str, chalk: &Chalk) -> String {
    let styled = match type_ {
        "extraneous" => chalk.red(type_),
        "dev" => chalk.blue(type_),
        "optional" => chalk.magenta(type_),
        "peer" => chalk.magenta_bright(type_),
        "bundled" => chalk.apply(&["underline", "cyan"], type_),
        "workspace" => chalk.blue_bright(type_),
        "overridden" => chalk.dim(type_),
        // / istanbul ignore next / s => s
        _ => type_.to_string(),
    };
    styled
}

/// `printNode(node, chalk)`
pub fn print_node(node: &Value, chalk: &Chalk) -> String {
    let mut extra = String::new();

    for meta in [
        "extraneous",
        "dev",
        "optional",
        "peer",
        "bundled",
        "overridden",
    ] {
        if truthy(node, meta) {
            extra.push(' ');
            extra.push_str(&color_type(meta, chalk));
        }
    }

    let name = string_field(node, "name").unwrap_or("");
    let version = string_field(node, "version").unwrap_or("");
    let pkgid = if truthy(node, "isWorkspace") {
        chalk.blue_bright(&format!("{name}@{version}"))
    } else {
        format!("{name}@{version}")
    };

    let location =
        string_field(node, "location").map(|location| chalk.dim(&format!("\n{location}")));
    match location {
        Some(location) => format!("{pkgid}{extra}{location}"),
        None => format!("{pkgid}{extra}"),
    }
}

/// `explainLinksIn({ linksIn }, depth, chalk, seen)`
fn explain_links_in(
    node: &Value,
    depth: i64,
    chalk: &Chalk,
    seen: &mut BTreeSet<String>,
) -> String {
    let links_in = array_field(node, "linksIn");
    if links_in.is_empty() || depth <= 0 {
        return String::new();
    }

    let messages: Vec<String> = links_in
        .iter()
        .map(|link| explain_node(link, depth - 1, chalk, seen))
        .collect();
    let joined = format!("\n{}", messages.join("\n"));
    joined.split('\n').collect::<Vec<_>>().join("\n  ")
}

/// `explainDependents({ dependents }, depth, chalk, seen)`
fn explain_dependents(
    node: &Value,
    depth: i64,
    chalk: &Chalk,
    seen: &mut BTreeSet<String>,
) -> String {
    let dependents = array_field(node, "dependents");
    if dependents.is_empty() || depth <= 0 {
        return String::new();
    }

    let max = ((depth as f64) / 2.0).ceil() as usize;
    let mut messages: Vec<String> = dependents
        .iter()
        .take(max)
        .map(|edge| explain_edge(edge, depth, chalk, seen))
        .collect();

    // show just the names of the first 5 deps that overflowed the list
    if dependents.len() > max {
        let mut len = 0usize;
        let max_len = 50usize;
        let mut show_names: Vec<String> = Vec::new();
        for (i, edge) in dependents.iter().enumerate().skip(max) {
            let dep_name = edge
                .get("from")
                .and_then(|from| from.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("the root project")
                .to_string();
            len += dep_name.chars().count();
            if len >= max_len && i < dependents.len() - 1 {
                show_names.push("...".to_string());
                break;
            }
            show_names.push(dep_name);
        }
        let show = format!("({})", show_names.join(", "));
        messages.push(format!("{} more {show}", dependents.len() - max));
    }

    let joined = format!("\n{}", messages.join("\n"));
    joined.split('\n').collect::<Vec<_>>().join("\n  ")
}

/// `explainFrom(from, depth, chalk, seen)`
fn explain_from(from: &Value, depth: i64, chalk: &Chalk, seen: &mut BTreeSet<String>) -> String {
    let name = string_field(from, "name");
    let version = string_field(from, "version");
    if name.is_none() && version.is_none() {
        return "the root project".to_string();
    }

    // Prevent infinite recursion from cycles in the dependency graph. Stack
    // based tracking keeps diamond dependencies explained but breaks cycles.
    let node_id = format!(
        "{}@{}:{}",
        name.unwrap_or(""),
        version.unwrap_or(""),
        string_field(from, "location").unwrap_or("")
    );
    if seen.contains(&node_id) {
        return print_node(from, chalk);
    }
    seen.insert(node_id.clone());

    let result = format!(
        "{}{}{}",
        print_node(from, chalk),
        explain_dependents(from, depth - 1, chalk, seen),
        explain_links_in(from, depth - 1, chalk, seen)
    );

    seen.remove(&node_id);
    result
}

/// `explainNode(node, depth, chalk, seen)`
pub fn explain_node(
    node: &Value,
    depth: i64,
    chalk: &Chalk,
    seen: &mut BTreeSet<String>,
) -> String {
    format!(
        "{}{}{}",
        print_node(node, chalk),
        explain_dependents(node, depth, chalk, seen),
        explain_links_in(node, depth, chalk, seen)
    )
}

/// `explainEdge({...}, depth, chalk, seen)`
pub fn explain_edge(
    edge: &Value,
    depth: i64,
    chalk: &Chalk,
    seen: &mut BTreeSet<String>,
) -> String {
    let name = string_field(edge, "name").unwrap_or("");
    let type_ = string_field(edge, "type").unwrap_or("");
    let bundled = truthy(edge, "bundled");
    let from = edge.get("from").cloned().unwrap_or(Value::Null);
    let spec = string_field(edge, "spec").unwrap_or("");
    let raw_spec = string_field(edge, "rawSpec").unwrap_or("");
    let overridden = truthy(edge, "overridden");

    let mut dep = if type_ == "workspace" {
        let file_spec = spec.strip_prefix("file:").unwrap_or(spec);
        chalk.bold(&path_relative(
            string_field(&from, "location").unwrap_or(""),
            file_spec,
        ))
    } else {
        format!("{name}@\"{spec}\"")
    };

    if overridden {
        dep = format!(
            "{} {dep} (was \"{raw_spec}\")",
            color_type("overridden", chalk)
        );
    }

    let from_msg = format!(" from {}", explain_from(&from, depth, chalk, seen));

    // note an edge created by a root packageExtensions repair
    let ext_msg = match edge.get("packageExtensions") {
        Some(package_extensions) if !package_extensions.is_null() => {
            let selector = string_field(package_extensions, "selector").unwrap_or("");
            let field = string_field(package_extensions, "field").unwrap_or("");
            chalk.dim(&format!(
                " (added by packageExtensions[\"{selector}\"].{field}.{name})"
            ))
        }
        _ => String::new(),
    };

    // note an edge created or changed by a root .npm-extension repair
    let npm_ext_msg = match edge.get("npmExtension") {
        Some(npm_extension) if !npm_extension.is_null() => {
            let extension_point = string_field(npm_extension, "extensionPoint").unwrap_or("");
            let field = string_field(npm_extension, "field").unwrap_or("");
            chalk.dim(&format!(
                " (changed by .npm-extension {extension_point} {field}.{name})"
            ))
        }
        _ => String::new(),
    };

    let mut out = String::new();
    if type_ != "prod" {
        out.push_str(&color_type(type_, chalk));
        out.push(' ');
    }
    if bundled {
        out.push_str(&color_type("bundled", chalk));
        out.push(' ');
    }
    out.push_str(&format!("{dep}{from_msg}{ext_msg}{npm_ext_msg}"));
    out
}

/// `path.relative(from, to)` for the `file:` workspace case.
///
/// `std` has no `relative`; this walks common components and emits `..` for each
/// remaining ancestor. When both paths are absolute and unrelated, the JS and
/// this port agree; when `to` is not absolute JS resolves it against cwd, which
/// is not reproduced here (flagged — workspace specs are absolute in practice).
fn path_relative(from: &str, to: &str) -> String {
    use std::path::{Component, Path};
    let from_path = Path::new(from);
    let to_path = Path::new(to);
    let from_parts: Vec<Component<'_>> = from_path.components().collect();
    let to_parts: Vec<Component<'_>> = to_path.components().collect();

    let mut common = 0usize;
    while common < from_parts.len()
        && common < to_parts.len()
        && from_parts[common] == to_parts[common]
    {
        common += 1;
    }

    if common == 0 {
        return to.to_string();
    }

    let mut parts: Vec<String> = Vec::new();
    for _ in common..from_parts.len() {
        parts.push("..".to_string());
    }
    for component in &to_parts[common..] {
        parts.push(component.as_os_str().to_string_lossy().to_string());
    }
    if parts.is_empty() {
        return ".".to_string();
    }
    parts.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn root_project_and_plain_nodes() {
        let plain = Chalk::new(0);
        let mut seen = BTreeSet::new();
        assert_eq!(
            explain_from(&json!({}), 2, &plain, &mut seen),
            "the root project"
        );
        assert_eq!(
            print_node(&json!({"name": "a", "version": "1.0.0"}), &plain),
            "a@1.0.0"
        );
    }
}
