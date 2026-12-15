//! Port of `lib/utils/output-error.js`.
//!
//! Two helpers used by the exit handler: print a caught error's pre-rendered
//! lines, and build the `--json` shape for one.

use libnthproclog::{log, output};

/// The `{ standard, verbose, error, summary, detail }` object the CLI builds on
/// thrown errors. Every entry is an argument list because proc-log is variadic
/// in JS (`log.verbose(...line)`).
#[derive(Debug, Default, Clone)]
pub struct OutputError {
    pub standard: Vec<String>,
    pub verbose: Vec<Vec<String>>,
    pub error: Vec<Vec<String>>,
    pub summary: Vec<Vec<String>>,
    pub detail: Vec<Vec<String>>,
}

/// `outputError({ standard, verbose, error, summary, detail })`
pub fn output_error(err: &OutputError) {
    for line in &err.standard {
        // Each output line is just a single string
        output::standard(line.clone());
    }
    for line in &err.verbose {
        log::verbose(line.clone());
    }
    for line in err
        .error
        .iter()
        .chain(err.summary.iter())
        .chain(err.detail.iter())
    {
        log::error(line.clone());
    }
}

/// The parts of an `Error` that `jsonError` reads.
#[derive(Debug, Default, Clone)]
pub struct ErrorLike {
    pub code: Option<String>,
    pub summary: Option<Vec<Vec<String>>>,
    pub detail: Option<Vec<Vec<String>>>,
    /// `error.json` — spread last in JS, so its keys win.
    pub json: Option<serde_json::Value>,
}

/// The parts of `npm` that `jsonError` reads.
#[derive(Debug, Default, Clone)]
pub struct NpmJsonState {
    pub loaded: bool,
    pub json: bool,
}

/// `jsonError(error, npm)`
///
/// JS returns `undefined` (falsy) unless the error exists, npm is loaded and
/// `--json` is set.
pub fn json_error(
    error: Option<&ErrorLike>,
    npm: Option<&NpmJsonState>,
) -> Option<serde_json::Value> {
    let error = error?;
    let npm = npm?;
    if !(npm.loaded && npm.json) {
        return None;
    }

    let summary = join_detail(error.summary.as_deref());
    let detail = join_detail(error.detail.as_deref());

    let mut object = serde_json::Map::new();
    if let Some(code) = &error.code {
        object.insert("code".to_string(), serde_json::Value::String(code.clone()));
    }
    if !summary.is_empty() {
        object.insert("summary".to_string(), serde_json::Value::String(summary));
    }
    if !detail.is_empty() {
        object.insert("detail".to_string(), serde_json::Value::String(detail));
    }

    // `...error.json` last
    if let Some(serde_json::Value::Object(extra)) = &error.json {
        for (key, value) in extra {
            object.insert(key.clone(), value.clone());
        }
    }

    Some(serde_json::Value::Object(object))
}

/// `(lines || []).map(l => l.slice(1).join(' ')).join('\n').trim()`
fn join_detail(lines: Option<&[Vec<String>]>) -> String {
    let joined = lines
        .unwrap_or(&[])
        .iter()
        .map(|line| {
            if line.is_empty() {
                String::new()
            } else {
                line[1..].join(" ")
            }
        })
        .collect::<Vec<String>>()
        .join("\n");
    joined.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_error_needs_loaded_json() {
        let error = ErrorLike {
            code: Some("EUSAGE".into()),
            summary: Some(vec![vec!["EUSAGE".into(), "bad".into(), "thing".into()]]),
            ..Default::default()
        };
        assert!(json_error(Some(&error), Some(&NpmJsonState::default())).is_none());
        let value = json_error(
            Some(&error),
            Some(&NpmJsonState {
                loaded: true,
                json: true,
            }),
        )
        .unwrap();
        assert_eq!(value["code"], "EUSAGE");
        assert_eq!(value["summary"], "bad thing");
    }
}
