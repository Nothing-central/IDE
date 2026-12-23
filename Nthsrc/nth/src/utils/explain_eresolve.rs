//! Port of `lib/utils/explain-eresolve.js`.
//!
//! `expl` is Arborist's explanation object. As in `explain_dep`, it is taken as
//! a `serde_json::Value` with the same camelCase keys until `libntharborist`
//! exists and supplies concrete types.

use super::explain_dep::{explain_edge, explain_node, print_node};
use libnthchalk::Chalk;
use serde_json::Value;
use std::collections::BTreeSet;

fn truthy(value: Option<&Value>) -> Option<&Value> {
    match value {
        Some(Value::Null) | None => None,
        Some(Value::Bool(false)) => None,
        Some(other) => Some(other),
    }
}

/// `explain(expl, chalk, depth)`
pub fn explain(expl: &Value, chalk: &Chalk, depth: i64) -> String {
    let edge = expl.get("edge");
    let dep = expl.get("dep");
    let current = expl.get("current");
    let peer_conflict = expl.get("peerConflict");
    let current_edge = expl.get("currentEdge");

    let mut out: Vec<String> = Vec::new();

    let while_installing = truthy(dep.and_then(|d| d.get("whileInstalling")))
        .or_else(|| truthy(current.and_then(|c| c.get("whileInstalling"))))
        .or_else(|| {
            truthy(
                edge.and_then(|e| e.get("from"))
                    .and_then(|f| f.get("whileInstalling")),
            )
        });
    if let Some(while_installing) = while_installing {
        out.push(format!(
            "While resolving: {}",
            print_node(while_installing, chalk)
        ));
    }

    // It "should" be impossible for an ERESOLVE explanation to lack both
    // current and currentEdge, but better a less helpful error than a crash.
    let mut seen = BTreeSet::new();
    if let Some(current) = truthy(current) {
        out.push(format!(
            "Found: {}",
            explain_node(current, depth, chalk, &mut seen)
        ));
    } else if let Some(pc_current) = truthy(peer_conflict.and_then(|pc| pc.get("current"))) {
        out.push(format!(
            "Found: {}",
            explain_node(pc_current, depth, chalk, &mut seen)
        ));
    } else if let Some(current_edge) = truthy(current_edge) {
        out.push(format!(
            "Found: {}",
            explain_edge(current_edge, depth, chalk, &mut seen)
        ));
    } else if let Some(edge) = truthy(edge) {
        out.push(format!(
            "Found: {}",
            explain_edge(edge, depth, chalk, &mut seen)
        ));
    }

    let edge_ref = edge.cloned().unwrap_or(Value::Null);
    out.push(format!(
        "\nCould not resolve dependency:\n{}",
        explain_edge(&edge_ref, depth, chalk, &mut seen)
    ));

    if let Some(peer_conflict) = truthy(peer_conflict) {
        let heading = "\nConflicting peer dependency:";
        let pc = explain_node(
            peer_conflict.get("peer").unwrap_or(&Value::Null),
            depth,
            chalk,
            &mut seen,
        );
        out.push(format!("{heading} {pc}"));
    }

    out.join("\n")
}

/// `{ explanation, file }`
pub struct Report {
    pub explanation: String,
    pub file: String,
}

/// `or(arr)`: two items join with "or", more get a serial "or" on the last.
fn join_or(values: &[&str]) -> String {
    if values.len() <= 2 {
        return values.join(" or ");
    }
    let last = values.len() - 1;
    values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            if i == last {
                format!("or {v}")
            } else {
                (*v).to_string()
            }
        })
        .collect::<Vec<String>>()
        .join(", ")
}

/// `report(expl, chalk, noColorChalk)`
pub fn report(expl: &Value, chalk: &Chalk, no_color_chalk: &Chalk) -> Report {
    let strict = expl
        .get("strictPeerDeps")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let mut flags: Vec<&str> = Vec::new();
    if strict {
        flags.push("--no-strict-peer-deps");
    }
    flags.push("--force");
    flags.push("--legacy-peer-deps");

    let fix = format!(
        "Fix the upstream dependency conflict, or retry this command with {} to accept an incorrect (and potentially broken) dependency resolution.",
        join_or(&flags)
    );

    Report {
        explanation: format!("{}\n\n{fix}", explain(expl, chalk, 4)),
        file: format!(
            "# nth resolution error report\n\n{}\n\n{fix}",
            explain(expl, no_color_chalk, i64::MAX)
        ),
    }
}
