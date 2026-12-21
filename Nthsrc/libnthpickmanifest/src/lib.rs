//! Port of `npm-pick-manifest` (`lib/index.js`).
//!
//! FLAG: `new Date(before)` / `Date.parse` are replaced by [`parse_date_ms`],
//! which accepts ISO-8601 timestamps (`Z` or `±hh:mm`) and the date-only form.
//! Other JavaScript date formats are not parsed.
//! FLAG: the error text uses the ISO date where JS calls `toLocaleString()`.

use libnthinstallchecks::check_engine;
use libnthnpkgarg::{resolve, SpecType};
use libnthsemver::{clean, rcompare, satisfies, Options};
use serde_json::{Map, Value};

pub type Manifest = Map<String, Value>;

#[derive(Debug, Clone)]
pub struct PickOpts {
    pub default_tag: String,
    pub before: Option<String>,
    pub node_version: Option<String>,
    pub npm_version: Option<String>,
    pub include_staged: bool,
    pub avoid: Option<String>,
    pub avoid_strict: bool,
}

impl Default for PickOpts {
    fn default() -> Self {
        Self {
            default_tag: "latest".to_string(),
            before: None,
            node_version: None,
            npm_version: None,
            include_staged: false,
            avoid: None,
            avoid_strict: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PickError {
    pub message: String,
    pub code: String,
    pub name: Option<String>,
    pub wanted: Option<String>,
    pub versions: Vec<String>,
    pub dist_tags: Option<Value>,
    pub default_tag: String,
}

impl std::fmt::Display for PickError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for PickError {}

fn loose() -> Options {
    Options {
        loose: true,
        ..Default::default()
    }
}

fn avoid_opts() -> Options {
    Options {
        include_prerelease: true,
        loose: true,
        ..Default::default()
    }
}

/// JavaScript `Date.parse` for the ISO forms npm uses. Returns milliseconds.
pub fn parse_date_ms(input: &str) -> Option<i64> {
    let s = input.trim();
    let (date, rest) = s.split_once('T')?;
    let mut d = date.split('-');
    let year: i64 = d.next()?.parse().ok()?;
    let month: i64 = d.next()?.parse().ok()?;
    let day: i64 = d.next()?.parse().ok()?;

    let (time, offset_min) = if let Some(t) = rest.strip_suffix('Z') {
        (t, 0)
    } else if let Some(pos) = rest.rfind(['+', '-']) {
        let (time, offset) = rest.split_at(pos);
        let sign = if offset.starts_with('-') { -1 } else { 1 };
        let mut parts = offset[1..].split(':');
        let hh: i64 = parts.next()?.parse().ok()?;
        let mm: i64 = parts.next().unwrap_or("0").parse().ok()?;
        (time, sign * (hh * 60 + mm))
    } else {
        (rest, 0)
    };

    let mut t = time.split(':');
    let hour: i64 = t.next()?.parse().ok()?;
    let minute: i64 = t.next().unwrap_or("0").parse().ok()?;
    let seconds_part = t.next().unwrap_or("0");
    let seconds: i64 = seconds_part.split('.').next()?.parse().ok()?;
    let millis: i64 = seconds_part
        .split_once('.')
        .and_then(|(_, frac)| {
            let frac: String = frac.chars().take(3).collect();
            format!("{frac:0<3}").parse().ok()
        })
        .unwrap_or(0);

    // days since Unix epoch (civil-from-days algorithm)
    let y = year - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(days * 86_400_000 + (hour * 60 + minute) * 60_000 + seconds * 1000 + millis
        - offset_min * 60_000)
}

fn is_before(ver_times: Option<&Value>, ver: Option<&str>, time: i64) -> bool {
    let Some(ver_times) = ver_times.and_then(Value::as_object) else {
        return true;
    };
    let Some(ver) = ver else {
        return true;
    };
    let Some(stamp) = ver_times.get(ver).and_then(Value::as_str) else {
        return true;
    };
    parse_date_ms(stamp).is_some_and(|t| t <= time)
}

fn should_avoid(version: &str, avoid: Option<&str>) -> bool {
    avoid.is_some_and(|avoid| satisfies(version, avoid, avoid_opts()))
}

fn decorate_avoid(mut result: Manifest, avoid: Option<&str>) -> Manifest {
    let version = result.get("version").and_then(Value::as_str).unwrap_or("");
    if should_avoid(version, avoid) {
        result.insert("_shouldAvoid".to_string(), Value::Bool(true));
    }
    result
}

fn manifest(value: Option<&Value>) -> Option<Manifest> {
    value.and_then(Value::as_object).cloned()
}

fn engine_ok(manifest: &Manifest, npm_version: Option<&str>, node_version: Option<&str>) -> bool {
    check_engine(manifest, npm_version, node_version, false).is_ok()
}

fn pick_manifest_inner(
    packument: &Manifest,
    wanted: Option<&str>,
    opts: &PickOpts,
) -> Result<Option<Manifest>, PickError> {
    let name = packument.get("name").and_then(Value::as_str).unwrap_or("");
    let ver_times = packument.get("time");
    let empty = Map::new();
    let versions = packument
        .get("versions")
        .and_then(Value::as_object)
        .unwrap_or(&empty);

    if opts.avoid_strict {
        let mut loose_opts = opts.clone();
        loose_opts.avoid_strict = false;

        let result = pick_manifest_inner(packument, wanted, &loose_opts)?;
        match result {
            None => return Ok(None),
            Some(result) if result.get("_shouldAvoid").is_none() => return Ok(Some(result)),
            Some(result) => {
                let version = result
                    .get("version")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let caret = pick_manifest_inner(
                    packument,
                    Some(&format!("^{version}")),
                    &loose_opts,
                )?;
                if let Some(mut caret) = caret {
                    if caret.get("_shouldAvoid").is_none() {
                        caret.insert("_outsideDependencyRange".to_string(), Value::Bool(true));
                        caret.insert("_isSemVerMajor".to_string(), Value::Bool(false));
                        return Ok(Some(caret));
                    }
                }
                let star = pick_manifest_inner(packument, Some("*"), &loose_opts)?;
                if let Some(mut star) = star {
                    if star.get("_shouldAvoid").is_none() {
                        star.insert("_outsideDependencyRange".to_string(), Value::Bool(true));
                        star.insert("_isSemVerMajor".to_string(), Value::Bool(true));
                        return Ok(Some(star));
                    }
                }
                return Err(PickError {
                    message: format!("No avoidable versions for {name}"),
                    code: "ETARGET".to_string(),
                    name: Some(name.to_string()),
                    wanted: wanted.map(str::to_string),
                    versions: versions.keys().cloned().collect(),
                    dist_tags: None,
                    default_tag: opts.default_tag.clone(),
                });
            }
        }
    }

    let staged = if opts.include_staged {
        packument
            .get("stagedVersions")
            .and_then(|s| s.get("versions"))
            .and_then(Value::as_object)
            .unwrap_or(&empty)
    } else {
        &empty
    };
    let restricted = packument
        .get("policyRestrictions")
        .and_then(|p| p.get("versions"))
        .and_then(Value::as_object)
        .unwrap_or(&empty);

    let time = opts
        .before
        .as_deref()
        .and_then(parse_date_ms)
        .unwrap_or(i64::MAX);
    let _ = ver_times;
    let wanted_spec = wanted.unwrap_or(&opts.default_tag);
    let spec = resolve(Some(name), Some(wanted_spec), None, None).ok();
    let spec_type = spec.as_ref().and_then(|s| s.type_);
    let dist_tags = packument
        .get("dist-tags")
        .and_then(Value::as_object)
        .unwrap_or(&empty);

    if !matches!(
        spec_type,
        Some(SpecType::Tag) | Some(SpecType::Version) | Some(SpecType::Range)
    ) {
        return Err(PickError {
            message: "Only tag, version, and range are supported".to_string(),
            code: "ETARGET".to_string(),
            name: Some(name.to_string()),
            wanted: wanted.map(str::to_string),
            versions: versions.keys().cloned().collect(),
            dist_tags: Some(Value::Object(dist_tags.clone())),
            default_tag: opts.default_tag.clone(),
        });
    }

    if wanted.is_some() && spec_type == Some(SpecType::Tag) {
        let tag = wanted.unwrap_or("");
        if let Some(tag_ver) = dist_tags.get(tag).and_then(Value::as_str) {
            if is_before(ver_times, Some(tag_ver), time) {
                return Ok(manifest(versions.get(tag_ver))
                    .or_else(|| manifest(staged.get(tag_ver)))
                    .or_else(|| manifest(restricted.get(tag_ver)))
                    .map(|m| decorate_avoid(m, opts.avoid.as_deref())));
            }
            return pick_manifest_inner(packument, Some(&format!("<={tag_ver}")), opts);
        }
        return Ok(None);
    }

    if wanted.is_some() && spec_type == Some(SpecType::Version) {
        let wanted = wanted.unwrap_or("");
        let Some(cleaned) = clean(wanted, true) else {
            return Ok(None);
        };
        if !is_before(ver_times, Some(&cleaned), time) {
            return Ok(None);
        }
        return Ok(manifest(versions.get(&cleaned))
            .or_else(|| manifest(staged.get(&cleaned)))
            .or_else(|| manifest(restricted.get(&cleaned)))
            .map(|m| decorate_avoid(m, opts.avoid.as_deref())));
    }

    let range = if spec_type == Some(SpecType::Range) {
        wanted.unwrap_or("*")
    } else {
        "*"
    };

    if let Some(default_ver) = dist_tags.get(&opts.default_tag).and_then(Value::as_str) {
        let in_range = range == "*" || satisfies(default_ver, range, loose());
        if in_range
            && restricted.get(default_ver).is_none()
            && !should_avoid(default_ver, opts.avoid.as_deref())
        {
            if let Some(mani) = versions.get(default_ver).and_then(Value::as_object) {
                let ok = is_before(ver_times, Some(default_ver), time)
                    && engine_ok(
                        mani,
                        opts.npm_version.as_deref(),
                        opts.node_version.as_deref(),
                    )
                    && mani.get("deprecated").is_none_or(|d| d.is_null())
                    && staged.get(default_ver).is_none();
                if ok {
                    return Ok(Some(mani.clone()));
                }
            }
        }
    }

    let mut entries: Vec<(&str, &Manifest)> = Vec::new();
    for source in [versions, staged, restricted] {
        for (version, value) in source {
            if is_before(ver_times, Some(version), time) {
                if let Some(m) = value.as_object() {
                    entries.push((version.as_str(), m));
                }
            }
        }
    }

    if entries.is_empty() {
        return Err(PickError {
            message: format!("No versions available for {name}"),
            code: "ENOVERSIONS".to_string(),
            name: Some(name.to_string()),
            wanted: wanted.map(str::to_string),
            versions: versions.keys().cloned().collect(),
            dist_tags: Some(Value::Object(dist_tags.clone())),
            default_tag: opts.default_tag.clone(),
        });
    }

    entries.retain(|(version, _)| satisfies(version, range, loose()));
    entries.sort_by(|&(vera, mania), &(verb, manib)| {
        let notavoida = !should_avoid(vera, opts.avoid.as_deref());
        let notavoidb = !should_avoid(verb, opts.avoid.as_deref());
        let notrestra = restricted.get(vera).is_none();
        let notrestrb = restricted.get(verb).is_none();
        let notstagea = staged.get(vera).is_none();
        let notstageb = staged.get(verb).is_none();
        let notdepra = mania.get("deprecated").is_none_or(|d| d.is_null());
        let notdeprb = manib.get("deprecated").is_none_or(|d| d.is_null());
        let enginea = engine_ok(
            mania,
            opts.npm_version.as_deref(),
            opts.node_version.as_deref(),
        );
        let engineb = engine_ok(
            manib,
            opts.npm_version.as_deref(),
            opts.node_version.as_deref(),
        );
        (notavoidb as i32 - notavoida as i32)
            .cmp(&0)
            .then_with(|| (notrestrb as i32 - notrestra as i32).cmp(&0))
            .then_with(|| (notstageb as i32 - notstagea as i32).cmp(&0))
            .then_with(|| {
                ((notdeprb && engineb) as i32 - (notdepra && enginea) as i32).cmp(&0)
            })
            .then_with(|| (engineb as i32 - enginea as i32).cmp(&0))
            .then_with(|| (notdeprb as i32 - notdepra as i32).cmp(&0))
            .then_with(|| {
                rcompare(vera, verb, loose())
                    .map(|c| c as i32)
                    .unwrap_or(0)
                    .cmp(&0)
            })
    });

    Ok(entries
        .into_iter()
        .next()
        .map(|(_, m)| decorate_avoid(m.clone(), opts.avoid.as_deref())))
}

/// `normalizePackageBin(manifest)` from `npm-normalize-package-bin`.
///
/// FLAG: ported here as a helper instead of a separate crate; the JS module is
/// small and only this call site needs it.
pub fn normalize_package_bin(mut manifest: Manifest) -> Manifest {
    match manifest.get("bin").cloned() {
        Some(Value::String(path)) => {
            if let Some(name) = manifest.get("name").and_then(Value::as_str) {
                let mut obj = Map::new();
                obj.insert(name.to_string(), Value::String(clean_bin_path(&path)));
                manifest.insert("bin".to_string(), Value::Object(obj));
            }
        }
        Some(Value::Array(items)) => {
            let mut obj = Map::new();
            for item in items {
                if let Some(item) = item.as_str() {
                    obj.insert(
                        item.rsplit('/').next().unwrap_or(item).to_string(),
                        Value::String(clean_bin_path(item)),
                    );
                }
            }
            manifest.insert("bin".to_string(), Value::Object(obj));
        }
        _ => {}
    }
    manifest
}

fn clean_bin_path(path: &str) -> String {
    path.replace('\\', "/")
        .trim_start_matches("./")
        .to_string()
}

/// The module's default export: pick, normalize bins, then apply policy.
pub fn pick_manifest(
    packument: &Manifest,
    wanted: Option<&str>,
    opts: &PickOpts,
) -> Result<Manifest, PickError> {
    let picked = pick_manifest_inner(packument, wanted, opts)?
        .map(normalize_package_bin);
    let empty = Map::new();
    let restricted = packument
        .get("policyRestrictions")
        .and_then(|p| p.get("versions"))
        .and_then(Value::as_object)
        .unwrap_or(&empty);

    if let Some(picked) = &picked {
        let version = picked.get("version").and_then(Value::as_str).unwrap_or("");
        if restricted.get(version).is_none() {
            return Ok(picked.clone());
        }
    }

    let name = packument.get("name").and_then(Value::as_str).unwrap_or("");
    let wanted_text = wanted.unwrap_or("");
    let before = opts.before.as_deref();
    let pckg = format!(
        "{name}@{wanted_text}{}",
        before
            .map(|b| format!(" with a date before {b}"))
            .unwrap_or_default()
    );

    let is_forbidden = picked
        .as_ref()
        .and_then(|p| p.get("version"))
        .and_then(Value::as_str)
        .is_some_and(|v| restricted.contains_key(v));

    let message = if is_forbidden {
        let policy_message = packument
            .get("policyRestrictions")
            .and_then(|p| p.get("message"))
            .and_then(Value::as_str)
            .unwrap_or("");
        format!("Could not download {pckg} due to policy violations:\n{policy_message}")
    } else {
        format!("No matching version found for {pckg}.")
    };

    Err(PickError {
        message,
        code: if is_forbidden { "E403" } else { "ETARGET" }.to_string(),
        name: Some(name.to_string()),
        wanted: wanted.map(str::to_string),
        versions: packument
            .get("versions")
            .and_then(Value::as_object)
            .map(|v| v.keys().cloned().collect())
            .unwrap_or_default(),
        dist_tags: packument.get("dist-tags").cloned(),
        default_tag: opts.default_tag.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn packument() -> Manifest {
        json!({
            "name": "pkg",
            "dist-tags": {"latest": "2.0.0"},
            "versions": {
                "1.0.0": {"name": "pkg", "version": "1.0.0", "bin": "./cli.js"},
                "1.5.0": {"name": "pkg", "version": "1.5.0"},
                "2.0.0": {"name": "pkg", "version": "2.0.0"}
            },
            "time": {
                "1.0.0": "2020-01-01T00:00:00.000Z",
                "1.5.0": "2020-06-01T00:00:00.000Z",
                "2.0.0": "2021-01-01T00:00:00.000Z"
            }
        })
        .as_object()
        .unwrap()
        .clone()
    }

    #[test]
    fn picks_tag_range_and_version() {
        let p = packument();
        let opts = PickOpts::default();
        assert_eq!(
            pick_manifest(&p, None, &opts).unwrap()["version"],
            "2.0.0"
        );
        assert_eq!(
            pick_manifest(&p, Some("^1.0.0"), &opts).unwrap()["version"],
            "1.5.0"
        );
        assert_eq!(
            pick_manifest(&p, Some("1.0.0"), &opts).unwrap()["version"],
            "1.0.0"
        );
    }

    #[test]
    fn before_date_limits_versions() {
        let p = packument();
        let opts = PickOpts {
            before: Some("2020-07-01T00:00:00.000Z".to_string()),
            ..Default::default()
        };
        assert_eq!(
            pick_manifest(&p, None, &opts).unwrap()["version"],
            "1.5.0"
        );
    }

    #[test]
    fn normalizes_string_bin() {
        let p = packument();
        let picked = pick_manifest(&p, Some("1.0.0"), &PickOpts::default()).unwrap();
        assert_eq!(picked["bin"]["pkg"], "cli.js");
    }

    #[test]
    fn missing_version_errors() {
        let p = packument();
        let err = pick_manifest(&p, Some("3.0.0"), &PickOpts::default()).unwrap_err();
        assert_eq!(err.code, "ETARGET");
    }

    #[test]
    fn strict_avoid_returns_outside_range() {
        let p = packument();
        let opts = PickOpts {
            avoid: Some("^2.0.0".to_string()),
            avoid_strict: true,
            ..Default::default()
        };
        let picked = pick_manifest(&p, Some("^2.0.0"), &opts).unwrap();
        assert_eq!(picked["version"], "1.5.0");
        assert_eq!(picked["_outsideDependencyRange"], true);
        assert_eq!(picked["_isSemVerMajor"], true);
    }

    fn engine_packument() -> Manifest {
        json!({
            "name": "vite",
            "dist-tags": {"latest": "8.4.4"},
            "versions": {
                "6.4.6": {
                    "name": "vite",
                    "version": "6.4.6",
                    "engines": {"node": "^18.0.0 || ^20.0.0 || >=22.0.0"}
                },
                "8.4.4": {
                    "name": "vite",
                    "version": "8.4.4",
                    "engines": {"node": "^20.19.0 || >=22.12.0"}
                }
            }
        })
        .as_object()
        .unwrap()
        .clone()
    }

    #[test]
    fn engine_incompatible_versions_sort_below_compatible_ones() {
        let p = engine_packument();
        let node20 = PickOpts {
            node_version: Some("v20.15.1".to_string()),
            npm_version: Some("v10.9.8".to_string()),
            ..Default::default()
        };
        // Peer range used by vitest: latest vite 8 does not fit Node 20.15.1.
        let picked = pick_manifest(&p, Some("^6.4.0 || ^7.0.0 || ^8.0.0"), &node20).unwrap();
        assert_eq!(picked["version"], "6.4.6");
        let picked = pick_manifest(&p, None, &node20).unwrap();
        assert_eq!(picked["version"], "6.4.6");

        let node22 = PickOpts {
            node_version: Some("v22.12.0".to_string()),
            ..node20.clone()
        };
        let picked = pick_manifest(&p, Some("^6.4.0 || ^7.0.0 || ^8.0.0"), &node22).unwrap();
        assert_eq!(picked["version"], "8.4.4");

        // No Node version detected: skip engine filtering, pick latest.
        let no_node = PickOpts {
            node_version: None,
            npm_version: None,
            ..Default::default()
        };
        let picked = pick_manifest(&p, None, &no_node).unwrap();
        assert_eq!(picked["version"], "8.4.4");
    }

    #[test]
    fn engine_checks_node_and_npm_not_os() {
        let p = json!({
            "name": "tool",
            "dist-tags": {"latest": "2.0.0"},
            "versions": {
                "1.0.0": {"name": "tool", "version": "1.0.0"},
                "2.0.0": {
                    "name": "tool",
                    "version": "2.0.0",
                    "engines": {"node": ">=18", "npm": ">=99", "os": ["nope"]}
                }
            }
        })
        .as_object()
        .unwrap()
        .clone();
        let opts = PickOpts {
            node_version: Some("v20.15.1".to_string()),
            npm_version: Some("v12.2.3".to_string()),
            ..Default::default()
        };
        let picked = pick_manifest(&p, None, &opts).unwrap();
        assert_eq!(picked["version"], "1.0.0");
        // engines.os is not part of npm-pick-manifest engineOk.
        let p2 = json!({
            "name": "tool",
            "dist-tags": {"latest": "2.0.0"},
            "versions": {
                "2.0.0": {"name": "tool", "version": "2.0.0", "engines": {"os": ["nope"]}}
            }
        })
        .as_object()
        .unwrap()
        .clone();
        assert_eq!(pick_manifest(&p2, None, &opts).unwrap()["version"], "2.0.0");
    }

    #[test]
    fn no_engine_compatible_version_falls_back_to_newest() {
        let p = json!({
            "name": "bad",
            "dist-tags": {"latest": "2.0.0"},
            "versions": {
                "1.0.0": {"name": "bad", "version": "1.0.0", "engines": {"node": ">=30"}},
                "2.0.0": {"name": "bad", "version": "2.0.0", "engines": {"node": ">=30"}}
            }
        })
        .as_object()
        .unwrap()
        .clone();
        let opts = PickOpts {
            node_version: Some("v20.15.1".to_string()),
            ..Default::default()
        };
        // npm-pick-manifest does not throw when no version fits engines; the
        // arborist engine check later warns (or fails with engine-strict).
        assert_eq!(pick_manifest(&p, None, &opts).unwrap()["version"], "2.0.0");
        // An exact version request is returned as-is regardless of engines.
        assert_eq!(pick_manifest(&p, Some("1.0.0"), &opts).unwrap()["version"], "1.0.0");
    }
}
