//! libnthpublish — unpublish.rs
//! Port of libnpmpublish `lib/unpublish.js`.
//!
//! FLAG (`npa`): npm-package-arg is not ported. `parse_spec` reproduces only
//! what unpublish.js reads from it: `escapedName` and `rawSpec` (the version).
//! The last `@` splits name from spec, except a leading `@` (scope).
//!
//! FLAG (`opts`): JS receives the full fetch opts bag. Here `fetch` carries
//! them and `registry` is only needed for `getPathname`.
//!
//! FLAG (return): JS resolves `true` for every non-throwing path, including
//! "was already unpublished". `bool` keeps that shape; there is no `false`.

use crate::publish::PublishError;
use libnthfetch::{FetchBody, FetchOpts};
use serde_json::Value;

#[derive(Clone, Debug, Default)]
pub struct UnpublishOpts {
    pub force: bool,
    pub registry: Option<String>,
    pub fetch: FetchOpts,
}

/// JS `npa(spec)` stand-in.
fn parse_spec(raw: &str) -> (String, String) {
    match raw.rfind('@') {
        Some(i) if i > 0 => (raw[..i].to_string(), raw[i + 1..].to_string()),
        _ => (raw.to_string(), String::new()),
    }
}

/// JS `getPathname(tarball, registry)`.
///
/// Given a tarball URL and a registry URL, returns just the relevant pathname
/// portion, so npm-registry-fetch (which expects pathnames) can resolve it.
fn get_pathname(tarball: &str, registry: &str) -> Result<String, PublishError> {
    let parsed_registry = url::Url::parse(registry)
        .map_err(|e| PublishError::new("EUSAGE", e.to_string()))?;
    let registry_path = parsed_registry.path().to_string();
    let registry_url = registry_path
        .strip_prefix('/')
        .unwrap_or(&registry_path)
        .to_string();
    let tarball_url = url::Url::parse(tarball)
        .map_err(|e| PublishError::new("EUSAGE", e.to_string()))?
        .path()
        .strip_prefix('/')
        .unwrap_or_default()
        .to_string();

    // JS slices by length without checking the prefix; reproduced.
    let path = if !registry_url.is_empty() {
        tarball_url
            .get(registry_url.len()..)
            .unwrap_or_default()
            .to_string()
    } else {
        tarball_url
    };
    Ok(path)
}

/// JS `const unpublish = async (spec, opts) => { ... }`
pub async fn unpublish(spec: &str, opts: &UnpublishOpts) -> Result<bool, PublishError> {
    let (name, raw_spec) = parse_spec(spec);
    // spec is used to pick the appropriate registry/auth combo.
    let mut fetch = opts.fetch.clone();
    fetch.query = Some(libnthfetch::Query::Pairs(vec![(
        "write".to_string(),
        "true".to_string(),
    )]));
    fetch.spec_scope = super::publish::PublishSpec::resolve(&name, &raw_spec).scope;
    fetch.spec_display = Some(spec.to_string());

    let pkg_uri = name.replace('/', "%2f");

    let result = async {
        let pkg = libnthfetch::json(&pkg_uri, &fetch)
            .await
            .map_err(PublishError::from)?;
        let pkg = match pkg {
            Value::Object(o) => o,
            _ => return Err(PublishError::new("EFETCH", "packument is not an object")),
        };

        let version = raw_spec.clone();
        let all_versions = pkg
            .get("versions")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let version_data = all_versions.get(&version);

        let raw_specs = raw_spec.is_empty() || raw_spec == "*";
        let only_version = all_versions.len() == 1;
        let no_versions = all_versions.is_empty();

        // if missing specific version, assumed unpublished
        if version_data.is_none() && !raw_specs && !no_versions {
            return Ok(true);
        }

        // unpublish all versions of a package
        if raw_specs || only_version || no_versions {
            let rev = pkg.get("_rev").and_then(Value::as_str).unwrap_or("");
            let mut del = fetch.clone();
            del.method = Some("DELETE".to_string());
            del.ignore_body = true;
            libnthfetch::reg_fetch(&format!("{pkg_uri}/-rev/{rev}"), &del).await?;
            return Ok(true);
        }

        let dist = all_versions
            .get(&version)
            .and_then(|v| v.get("dist"))
            .cloned()
            .unwrap_or(Value::Null);

        let mut pkg = pkg.clone();
        let mut all_versions = all_versions.clone();
        all_versions.remove(&version);

        let latest_ver = pkg
            .get("dist-tags")
            .and_then(Value::as_object)
            .and_then(|d| d.get("latest"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();

        if let Some(Value::Object(dist_tags)) = pkg.get_mut("dist-tags") {
            let remove: Vec<String> = dist_tags
                .iter()
                .filter(|(_, v)| v.as_str() == Some(version.as_str()))
                .map(|(k, _)| k.clone())
                .collect();
            for k in remove {
                dist_tags.remove(&k);
            }
        }

        if latest_ver == version {
            // JS: Object.keys(allVersions).sort(semver.compareLoose).pop()
            let mut keys: Vec<String> = all_versions.keys().cloned().collect();
            keys.sort_by(|a, b| match libnthsemver::compare_loose(a, b) {
                Ok(o) => o.cmp(&0),
                // FLAG: semver.compareLoose never throws on invalid input in
                // JS (returns null/NaN ordering); an Err here sorts as equal.
                Err(_) => std::cmp::Ordering::Equal,
            });
            if let Some(Value::Object(dist_tags)) = pkg.get_mut("dist-tags") {
                match keys.last() {
                    // JS assigns `undefined`, which JSON.stringify drops.
                    Some(k) => {
                        dist_tags.insert("latest".to_string(), Value::String(k.clone()));
                    }
                    None => {
                        dist_tags.remove("latest");
                    }
                }
            }
        }

        pkg.remove("_revisions");
        pkg.remove("_attachments");
        pkg.insert("versions".to_string(), Value::Object(all_versions));

        let rev = pkg
            .get("_rev")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();

        // Update packument with removed versions
        let mut put = fetch.clone();
        put.method = Some("PUT".to_string());
        put.body = FetchBody::Json(Value::Object(pkg));
        put.ignore_body = true;
        put.query = None;
        libnthfetch::reg_fetch(&format!("{pkg_uri}/-rev/{rev}"), &put).await?;

        // Remove the tarball itself
        let rev = {
            let mut get = fetch.clone();
            get.query = Some(libnthfetch::Query::Pairs(vec![(
                "write".to_string(),
                "true".to_string(),
            )]));
            libnthfetch::json(&pkg_uri, &get).await?
        };
        let rev = rev
            .get("_rev")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();

        let registry = opts
            .registry
            .clone()
            .or_else(|| fetch.registry.clone())
            .unwrap_or_else(|| libnthfetch::default_opts().registry.to_string());
        let tarball_url = get_pathname(
            dist.get("tarball").and_then(Value::as_str).unwrap_or(""),
            &registry,
        )?;

        let mut del = fetch.clone();
        del.method = Some("DELETE".to_string());
        del.ignore_body = true;
        del.query = None;
        libnthfetch::reg_fetch(&format!("{tarball_url}/-rev/{rev}"), &del).await?;

        Ok::<bool, PublishError>(true)
    }
    .await;

    match result {
        Ok(v) => Ok(v),
        Err(err) => {
            // FLAG: JS catches by `err.code !== 'E404'`. libnthfetch maps an
            // HTTP 404 to code "E404" (see errors.rs), so that is the check.
            if err.code.as_deref() == Some("E404") {
                Ok(true)
            } else {
                Err(err)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec_parsing() {
        assert_eq!(parse_spec("foo@1.2.3"), ("foo".into(), "1.2.3".into()));
        assert_eq!(parse_spec("foo"), ("foo".into(), String::new()));
        assert_eq!(
            parse_spec("@scope/foo@1.0.0"),
            ("@scope/foo".into(), "1.0.0".into())
        );
        assert_eq!(
            parse_spec("@scope/foo"),
            ("@scope/foo".into(), String::new())
        );
    }

    #[test]
    fn pathname_strips_registry_prefix() {
        assert_eq!(
            get_pathname(
                "https://registry.npmjs.org/foo/-/foo-1.0.0.tgz",
                "https://registry.npmjs.org/"
            )
            .unwrap(),
            "foo/-/foo-1.0.0.tgz"
        );
        assert_eq!(
            get_pathname(
                "https://cdn.example/foo/-/foo-1.0.0.tgz",
                "https://registry.npmjs.org/"
            )
            .unwrap(),
            "foo/-/foo-1.0.0.tgz"
        );
    }
}
