//! Port of `pacote/lib/file.js`.

use crate::fetcher::{Fetcher, Manifest, Tarball};
use crate::Result;
use serde_json::{json, Value};

pub async fn manifest(fetcher: &mut Fetcher) -> Result<Manifest> {
    if let Some(pkg) = &fetcher.package {
        return Ok(pkg.clone());
    }
    let dir = tempfile::tempdir()?;
    fetcher.extract(dir.path()).await?;
    let mut pkg = fetcher.read_package_json(dir.path())?;
    pkg.insert(
        "_integrity".to_string(),
        fetcher
            .integrity_string()
            .map(Value::String)
            .unwrap_or(Value::Null),
    );
    // JS `_resolved: this.resolved` — always a string for a file fetcher.
    pkg.insert(
        "_resolved".to_string(),
        Value::String(
            fetcher
                .resolved
                .clone()
                .or_else(|| fetcher.spec.fetch_spec.clone())
                .unwrap_or_default(),
        ),
    );
    pkg.insert("_from".to_string(), Value::String(fetcher.from.clone()));
    fetcher.package = Some(pkg.clone());
    Ok(pkg)
}

pub async fn packument(fetcher: &mut Fetcher) -> Result<Value> {
    let mani = Box::pin(fetcher.manifest()).await?;
    let name = mani
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let version = mani
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let mut versions = serde_json::Map::new();
    let mut entry = mani.clone();
    entry.insert(
        "dist".to_string(),
        json!({
            "tarball": format!("file:{}", fetcher.resolved.clone().unwrap_or_default()),
            "integrity": fetcher.integrity_string(),
        }),
    );
    versions.insert(version.clone(), Value::Object(entry));
    // `{ ...mani, name, 'dist-tags': ..., versions: ... }`
    let mut doc = mani;
    doc.insert("name".to_string(), Value::String(name));
    doc.insert(
        "dist-tags".to_string(),
        json!({ fetcher.opts.default_tag.clone(): version }),
    );
    doc.insert("versions".to_string(), Value::Object(versions));
    Ok(Value::Object(doc))
}

pub fn tarball_data(fetcher: &Fetcher) -> Result<Vec<u8>> {
    let file = fetcher
        .resolved
        .clone()
        .or_else(|| fetcher.spec.fetch_spec.clone())
        .ok_or_else(|| crate::PacoteError::Spec("file spec has no path".to_string()))?;
    Ok(std::fs::read(file)?)
}

pub fn _unused(_t: &Tarball) {}
