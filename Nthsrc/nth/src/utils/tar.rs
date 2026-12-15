//! Port of `lib/utils/tar.js`.

use crate::utils::format_bytes::format_bytes;
use libnthproclog::{log, output, Meta};
use libnthssri::from_data;
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;
use std::io;

#[derive(Debug, Clone, Serialize)]
pub struct TarballFile {
    pub path: String,
    pub size: u64,
    pub mode: u32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TarballContents {
    pub id: String,
    pub name: String,
    pub version: String,
    pub size: usize,
    pub unpacked_size: u64,
    pub shasum: String,
    pub integrity: String,
    pub filename: String,
    pub files: Vec<TarballFile>,
    pub entry_count: usize,
    pub bundled: Vec<String>,
}

fn bundled_package_name(path: &str) -> Option<String> {
    let rest = path.strip_prefix("package/node_modules/")?;
    if rest.is_empty() {
        return None;
    }
    let mut parts = rest.split('/');
    let first = parts.next()?;
    if first.starts_with('@') {
        let second = parts.next()?;
        Some(format!("{first}/{second}"))
    } else {
        Some(first.to_string())
    }
}

pub fn get_contents(manifest: &Map<String, Value>, tarball: &[u8]) -> io::Result<TarballContents> {
    let entries = libnthtar::list_entries(tarball)?;
    let mut files = Vec::with_capacity(entries.len());
    let mut bundled = BTreeSet::new();
    let mut total_entries = 0usize;
    let mut total_entry_size = 0u64;

    for entry in entries {
        total_entries += 1;
        total_entry_size += entry.size;
        if let Some(pkg_name) = bundled_package_name(&entry.path) {
            bundled.insert(pkg_name);
        }
        let stripped = entry
            .path
            .strip_prefix("package/")
            .unwrap_or(&entry.path)
            .to_string();
        files.push(TarballFile {
            path: stripped,
            size: entry.size,
            mode: entry.mode,
        });
    }

    let integrity_obj = from_data(tarball, &["sha1", "sha512"], &[]);
    let shasum = integrity_obj
        .hashes
        .get("sha1")
        .and_then(|v| v.first())
        .map(|h| h.hex_digest())
        .unwrap_or_default();
    let integrity = integrity_obj
        .hashes
        .get("sha512")
        .and_then(|v| v.first())
        .map(|h| format!("sha512-{}", h.digest))
        .unwrap_or_default();

    let mut uppers = Vec::new();
    let mut others = Vec::new();
    for file in files {
        let is_upper = file
            .path
            .chars()
            .next()
            .is_some_and(|c| c == c.to_uppercase().next().unwrap_or(c));
        if is_upper {
            uppers.push(file);
        } else {
            others.push(file);
        }
    }

    let cmp = |a: &TarballFile, b: &TarballFile| {
        a.path
            .to_lowercase()
            .cmp(&b.path.to_lowercase())
            .then_with(|| a.path.cmp(&b.path))
    };
    uppers.sort_by(cmp);
    others.sort_by(cmp);
    uppers.extend(others);

    let name = manifest
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("package")
        .to_string();
    let version = manifest
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or("0.0.0")
        .to_string();
    let id = manifest
        .get("_id")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| format!("{name}@{version}"));
    let filename = format!(
        "{}-{version}.tgz",
        name.replacen('@', "", 1).replacen('/', "-", 1)
    );

    Ok(TarballContents {
        id,
        name,
        version,
        size: tarball.len(),
        unpacked_size: total_entry_size,
        shasum,
        integrity,
        filename,
        files: uppers,
        entry_count: total_entries,
        bundled: bundled.into_iter().collect(),
    })
}

pub fn log_tar(tarball: &TarballContents, unicode: bool, json: bool, key: &str) {
    if json {
        output::buffer_json(json!({ key: tarball }), Meta::default());
        return;
    }

    log::notice(vec!["".to_string()]);
    let prefix = if unicode { "📦 " } else { "package:" };
    log::notice(vec![
        "".to_string(),
        format!("{prefix} {}@{}", tarball.name, tarball.version),
    ]);
    log::notice(vec!["Tarball Contents".to_string()]);
    if !tarball.files.is_empty() {
        let lines: Vec<String> = tarball
            .files
            .iter()
            .filter(|f| !f.path.starts_with("node_modules/"))
            .map(|f| format!("{} {}", format_bytes(f.size as f64, false), f.path))
            .collect();
        if !lines.is_empty() {
            log::notice(vec!["".to_string(), lines.join("\n")]);
        }
    }
    if !tarball.bundled.is_empty() {
        log::notice(vec!["Bundled Dependencies".to_string()]);
        for name in &tarball.bundled {
            log::notice(vec!["".to_string(), name.clone()]);
        }
    }
    log::notice(vec!["Tarball Details".to_string()]);
    log::notice(vec!["".to_string(), format!("name: {}", tarball.name)]);
    log::notice(vec![
        "".to_string(),
        format!("version: {}", tarball.version),
    ]);
    if !tarball.filename.is_empty() {
        log::notice(vec![
            "".to_string(),
            format!("filename: {}", tarball.filename),
        ]);
    }
    log::notice(vec![
        "".to_string(),
        format!("package size: {}", format_bytes(tarball.size as f64, true)),
    ]);
    log::notice(vec![
        "".to_string(),
        format!(
            "unpacked size: {}",
            format_bytes(tarball.unpacked_size as f64, true)
        ),
    ]);
    log::notice(vec!["".to_string(), format!("shasum: {}", tarball.shasum)]);
    let integrity_preview = if tarball.integrity.len() > 80 {
        format!(
            "{}[...]{}",
            &tarball.integrity[..20],
            &tarball.integrity[80..]
        )
    } else {
        tarball.integrity.clone()
    };
    log::notice(vec![
        "".to_string(),
        format!("integrity: {integrity_preview}"),
    ]);
    if !tarball.bundled.is_empty() {
        log::notice(vec![
            "".to_string(),
            format!("bundled deps: {}", tarball.bundled.len()),
        ]);
        log::notice(vec![
            "".to_string(),
            format!(
                "bundled files: {}",
                tarball.entry_count.saturating_sub(tarball.files.len())
            ),
        ]);
        log::notice(vec![
            "".to_string(),
            format!("own files: {}", tarball.files.len()),
        ]);
    }
    log::notice(vec![
        "".to_string(),
        format!("total files: {}", tarball.entry_count),
    ]);
    log::notice(vec!["".to_string(), "".to_string()]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use libnthtar::CreateOptions;

    #[test]
    fn get_contents_sorts_uppers_first_and_detects_bundled() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("package.json"),
            r#"{"name":"@scope/pkg","version":"1.2.3"}"#,
        )
        .unwrap();
        std::fs::write(dir.path().join("README.md"), "hi\n").unwrap();
        std::fs::write(dir.path().join("index.js"), "module.exports = 1\n").unwrap();
        std::fs::create_dir_all(dir.path().join("node_modules/@b/dep")).unwrap();
        std::fs::write(
            dir.path().join("node_modules/@b/dep/index.js"),
            "module.exports = 2\n",
        )
        .unwrap();

        let opts = CreateOptions::portable(dir.path());
        let data = libnthtar::create(
            &opts,
            &[
                "package.json".to_string(),
                "README.md".to_string(),
                "index.js".to_string(),
                "node_modules/@b/dep/index.js".to_string(),
            ],
        )
        .unwrap();

        let mani: Map<String, Value> =
            serde_json::from_str(r#"{"name":"@scope/pkg","version":"1.2.3"}"#).unwrap();
        let contents = get_contents(&mani, &data).unwrap();
        assert_eq!(contents.filename, "scope-pkg-1.2.3.tgz");
        assert_eq!(contents.entry_count, 4);
        assert_eq!(contents.bundled, vec!["@b/dep"]);
        assert_eq!(contents.files[0].path, "README.md");
        assert!(contents.integrity.starts_with("sha512-"));
        assert_eq!(contents.shasum.len(), 40);
    }
}
