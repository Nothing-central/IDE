//! Port of `pacote/lib/registry.js`.
//!
//! FLAG: `dist.attestations` verification needs `sigstore`, which has no Rust
//! port here. It only runs when the caller sets `verify_attestations` (npm
//! does that in `npm audit signatures`, never in a normal install), and it
//! returns `NotPorted` instead of skipping the check.
//!
//! FLAG: `dist.signatures` verification needs the registry public keys
//! (`opts[`${regKey}:_keys`]`), which npm fills from `npm-registry-fetch`.
//! This port has no key option yet, so verification is not written; the
//! default (`verify_signatures: false`, as in npm) copies `_signatures`
//! without checking, and `verify_signatures: true` returns `NotPorted`.
//!
//! Also not ported from this file: `stagedVersions` / `policyRestrictions`
//! identity checks (npm registry extensions) and `tufCache` plumbing.

use crate::fetcher::{Fetcher, Manifest};
use crate::{PacoteError, Result};
use libnthcacache::get::GetOpts;
use libnthcacache::put::PutOpts;
use libnthfetch::{reg_fetch, FetchError, FetchOpts};
use libnthssri::{check_data, CheckOpts};
use libnthpackagejson::{NormalizeOpts, PackageJson, NORMALIZE_STEPS};
use libnthpickmanifest::{pick_manifest, PickOpts};
use serde_json::Value;

const CORGI_DOC: &str = "application/vnd.npm.install-v1+json; q=1.0, application/json; q=0.8, */*";
const FULL_DOC: &str = "application/json";
/// `MISSING_TIME_CUTOFF` — only used by the signature checks that are not
/// ported; kept so the constant is not lost.
const MISSING_TIME_CUTOFF: &str = "2015-01-01T00:00:00.000Z";

fn trim_slashes(url: &str) -> String {
    url.trim_end_matches('/').to_string()
}

pub fn registry(fetcher: &Fetcher) -> String {
    trim_slashes(
        fetcher
            .opts
            .registry
            .as_deref()
            .or(fetcher.opts.fetch.registry.as_deref())
            .unwrap_or("https://registry.npmjs.org"),
    )
}

fn packument_url(fetcher: &Fetcher) -> String {
    let name = fetcher
        .spec
        .escaped_name
        .clone()
        .or_else(|| fetcher.spec.name.clone())
        .unwrap_or_default();
    format!("{}/{}", registry(fetcher), name)
}

fn cache_key(fetcher: &Fetcher) -> String {
    format!(
        "{}:{}",
        if fetcher.opts.full_metadata {
            "full"
        } else {
            "corgi"
        },
        packument_url(fetcher)
    )
}

fn headers(fetcher: &Fetcher) -> Vec<(String, String)> {
    // JS order: user-agent, then caller headers, then the pacote-* fields.
    let mut headers = vec![(
        "user-agent".to_string(),
        fetcher
            .opts
            .user_agent
            .clone()
            .unwrap_or_else(|| "pacote/rust".to_string()),
    )];
    headers.extend(fetcher.opts.headers.iter().cloned());
    headers.push(("pacote-version".to_string(), "rust".to_string()));
    headers.push(("pacote-req-type".to_string(), "packument".to_string()));
    headers.push((
        "pacote-pkg-id".to_string(),
        format!("registry:{}", fetcher.spec.name.clone().unwrap_or_default()),
    ));
    headers.push((
        "accept".to_string(),
        if fetcher.opts.full_metadata {
            FULL_DOC.to_string()
        } else {
            CORGI_DOC.to_string()
        },
    ));
    headers
}

pub async fn packument(fetcher: &mut Fetcher) -> Result<Value> {
    Ok((*packument_arc(fetcher).await?).clone())
}

async fn packument_arc(fetcher: &mut Fetcher) -> Result<std::sync::Arc<Value>> {
    let key = cache_key(fetcher);
    if let Some(doc) = fetcher.packument_cache.get(&key) {
        return Ok(doc.clone());
    }
    if let Some(shared) = &fetcher.opts.packument_cache {
        if let Ok(cache) = shared.lock() {
            if let Some(doc) = cache.get(&key) {
                fetcher.packument_cache.insert(key.clone(), doc.clone());
                return Ok(doc.clone());
            }
        }
    }

    // Singleflight: concurrent edges that need the same packument wait for
    // one request instead of each fetching the same document.
    if let Some(flights) = fetcher.opts.packument_flights.clone() {
        let cell = {
            let mut map = flights
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            map.entry(key.clone())
                .or_insert_with(|| std::sync::Arc::new(tokio::sync::OnceCell::new()))
                .clone()
        };
        let result = cell
            .get_or_init(|| async {
                load_packument(fetcher, &key)
                    .await
                    .map_err(|error| error.to_string())
            })
            .await
            .clone();
        return match result {
            Ok(doc) => Ok(doc),
            Err(message) => Err(PacoteError::Package(message)),
        };
    }
    load_packument(fetcher, &key).await
}

async fn load_packument(fetcher: &mut Fetcher, key: &str) -> Result<std::sync::Arc<Value>> {
    let key = key.to_string();
    // Persistent packument cache in the npm cache directory, so a second
    // install does not download the same packument again.
    let disk_key = format!("pacote:packument:{key}");
    if !fetcher.opts.prefer_online {
        if let Ok(entry) = libnthcacache::get::get(
            &fetcher.opts.cache,
            &disk_key,
            &GetOpts::default(),
        ) {
            if let Ok(doc) = serde_json::from_slice::<Value>(&entry.data) {
                let doc = std::sync::Arc::new(doc);
                fetcher.packument_cache.insert(key.clone(), doc.clone());
                if let Some(shared) = &fetcher.opts.packument_cache {
                    if let Ok(mut cache) = shared.lock() {
                        cache.insert(key, doc.clone());
                    }
                }
                return Ok(doc);
            }
        }
    }
    if fetcher.opts.offline {
        return Err(PacoteError::Cache(libnthcacache::Error::not_found(
            &fetcher.opts.cache,
            &disk_key,
        )));
    }

    let url = packument_url(fetcher);
    let opts = FetchOpts {
        headers: headers(fetcher),
        timeout: Some(fetcher.opts.timeout),
        ..fetcher.opts.fetch.clone()
    };
    crate::timing::record_registry_request();
    let meta_started = std::time::Instant::now();
    crate::timing::trace(format_args!("meta_start {url}"));
    let res = match reg_fetch(&url, &opts).await {
        Ok(res) => res,
        Err(FetchError::Http(err)) if err.status_code == 404 && !fetcher.opts.full_metadata => {
            // possible that corgis are not supported by this registry
            fetcher.opts.full_metadata = true;
            return Box::pin(packument_arc(fetcher)).await;
        }
        Err(err) => return Err(err.into()),
    };
    crate::timing::trace(format_args!(
        "meta_done {url} bytes={} ms={}",
        res.body.len(),
        meta_started.elapsed().as_millis()
    ));

    let content_length = res
        .header("content-length")
        .and_then(|value| value.parse::<u64>().ok());
    let body = res.body;
    let cache = fetcher.opts.cache.clone();
    let offline = fetcher.opts.offline;
    let disk_key_bg = disk_key.clone();
    // Parsing and serializing a large packument is CPU-bound; keep it off
    // the async workers so other responses keep flowing.
    let doc = tokio::task::spawn_blocking(move || -> Result<Value> {
        let mut doc: Value =
            serde_json::from_slice(&body).map_err(|e| PacoteError::Json(e.to_string()))?;
        if let Some(length) = content_length {
            if let Some(map) = doc.as_object_mut() {
                map.insert("_contentLength".to_string(), Value::from(length));
            }
        }
        if !offline {
            if let Ok(bytes) = serde_json::to_vec(&doc) {
                let _ = libnthcacache::put::put(
                    &cache,
                    &disk_key_bg,
                    &bytes,
                    &PutOpts::default(),
                );
            }
        }
        Ok(doc)
    })
    .await
    .map_err(|e| PacoteError::Package(e.to_string()))??;
    let doc = std::sync::Arc::new(doc);
    fetcher.packument_cache.insert(key.clone(), doc.clone());
    if let Some(shared) = &fetcher.opts.packument_cache {
        if let Ok(mut cache) = shared.lock() {
            cache.insert(key.clone(), doc.clone());
        }
    }
    Ok(doc)
}

/// `verifyManifestIdentity` — the manifest must claim the requested name and
/// must be listed under its own version in the packument.
fn verify_manifest_identity(
    fetcher: &Fetcher,
    packument: &serde_json::Map<String, Value>,
    picked: &Manifest,
    picked_id: &str,
) -> Result<()> {
    let name = fetcher.spec.name.clone().unwrap_or_default();
    let picked_name = picked.get("name").and_then(Value::as_str).unwrap_or("");
    if picked_name != name {
        return Err(PacoteError::ManifestMismatch(format!(
            "{name} registry manifest has mismatched package name: expected {name} but got {picked_id}"
        )));
    }
    if let Some(id) = picked.get("_id").and_then(Value::as_str) {
        if id != picked_id {
            return Err(PacoteError::ManifestMismatch(format!(
                "{picked_id} registry manifest has mismatched id: expected {picked_id} but got {id}"
            )));
        }
    }

    if !picked.get("dist").is_some_and(Value::is_object) {
        return Ok(());
    }

    // `manifest.dist === picked.dist`: compare by value because Rust has no
    // object identity after `pick_manifest` copies.
    let dist = picked.get("dist");
    let versions = packument
        .get("versions")
        .and_then(Value::as_object)
        .into_iter()
        .chain(
            packument
                .get("stagedVersions")
                .and_then(|v| v.get("versions"))
                .and_then(Value::as_object),
        )
        .chain(
            packument
                .get("policyRestrictions")
                .and_then(|v| v.get("versions"))
                .and_then(Value::as_object),
        );
    let mut matching_keys = Vec::new();
    for manifests_by_version in versions {
        for (version, manifest) in manifests_by_version {
            if manifest.get("dist").is_some() && manifest.get("dist") == dist {
                matching_keys.push(version.clone());
            }
        }
    }
    let picked_version = picked.get("version").and_then(Value::as_str).unwrap_or("");
    if matching_keys.iter().any(|key| key != picked_version) {
        return Err(PacoteError::ManifestMismatch(format!(
            "{picked_id} registry manifest has mismatched version: listed in the packument as {}",
            matching_keys.join(", ")
        )));
    }
    Ok(())
}

fn manifest_cache_key(fetcher: &Fetcher) -> Option<String> {
    if fetcher.opts.before.is_some()
        || fetcher.opts.verify_signatures
        || fetcher.opts.verify_attestations
    {
        return None;
    }
    let raw_spec = fetcher.spec.raw_spec.as_deref().unwrap_or("");
    Some(format!(
        "pacote:manifest:v2:{}:{}:{}|{}|{}|{}|{}",
        if fetcher.opts.full_metadata { "full" } else { "corgi" },
        packument_url(fetcher),
        raw_spec,
        fetcher.opts.default_tag,
        fetcher.opts.node_version.as_deref().unwrap_or(""),
        fetcher.opts.npm_version.as_deref().unwrap_or(""),
        fetcher.from,
    ))
}

pub async fn manifest(fetcher: &mut Fetcher) -> Result<Manifest> {
    if let Some(pkg) = &fetcher.package {
        return Ok(pkg.clone());
    }

    // Signatures need the publish time, which the corgi document omits.
    if fetcher.opts.verify_signatures {
        fetcher.opts.full_metadata = true;
    }

    // Cache the selected, normalized manifest separately from the packument.
    // A warm install then avoids parsing every huge packument again.
    let manifest_key = manifest_cache_key(fetcher);
    if let Some(key) = &manifest_key {
        if let Some(mem) = &fetcher.opts.manifest_mem_cache {
            if let Ok(cache) = mem.lock() {
                if let Some(mani) = cache.get(key) {
                    if let Some(resolved) = mani.get("_resolved").and_then(Value::as_str) {
                        fetcher.resolved = Some(resolved.to_string());
                    }
                    fetcher.package = Some(mani.clone());
                    return Ok(mani.clone());
                }
            }
        }
        if !fetcher.opts.prefer_online {
            if let Ok(entry) =
                libnthcacache::get::get(&fetcher.opts.cache, key, &GetOpts::default())
            {
                if let Ok(mani) = serde_json::from_slice::<Manifest>(&entry.data) {
                    if let Some(resolved) = mani.get("_resolved").and_then(Value::as_str) {
                        fetcher.resolved = Some(resolved.to_string());
                    }
                    fetcher.package = Some(mani.clone());
                    if let Some(mem) = &fetcher.opts.manifest_mem_cache {
                        if let Ok(mut cache) = mem.lock() {
                            cache.insert(key.clone(), mani.clone());
                        }
                    }
                    return Ok(mani);
                }
            }
        }
    }

    let packument = packument_arc(fetcher).await?;
    let Some(packument_map) = packument.as_object() else {
        return Err(PacoteError::Package(
            "packument is not an object".to_string(),
        ));
    };
    let before = fetcher.opts.before.clone();
    let picked = pick_manifest(
        packument_map,
        fetcher.spec.raw_spec.as_deref(),
        &PickOpts {
            default_tag: fetcher.opts.default_tag.clone(),
            before,
            // Skip engine filtering entirely when Node.js is unavailable;
            // otherwise use the same node/npm versions npm passes.
            node_version: fetcher.opts.node_version.clone(),
            npm_version: if fetcher.opts.node_version.is_some() {
                fetcher.opts.npm_version.clone()
            } else {
                None
            },
            ..Default::default()
        },
    )?;

    let picked_name = picked.get("name").and_then(Value::as_str).unwrap_or("");
    let picked_version = picked.get("version").and_then(Value::as_str).unwrap_or("");
    let picked_id = format!("{picked_name}@{picked_version}");
    if fetcher.opts.verify_signatures || fetcher.opts.verify_attestations {
        verify_manifest_identity(fetcher, packument_map, &picked, &picked_id)?;
    }
    // `PackageJson.normalizeSteps.filter(s => s !== '_attributes')`
    let steps: Vec<String> = NORMALIZE_STEPS
        .iter()
        .filter(|s| **s != "_attributes")
        .map(|s| s.to_string())
        .collect();
    let mut pkg = PackageJson::new();
    pkg.from_content(picked.clone())?;
    pkg.normalize(NormalizeOpts {
        steps,
        ..Default::default()
    })?;
    let mut mani: Manifest = pkg
        .content()
        .cloned()
        .ok_or_else(|| PacoteError::Package("no package.json content".to_string()))?;

    // Corgi packuments omit `libc`. Platform-specific packages need it for
    // the install check and the lockfile; fetch the small version document
    // instead of the whole full packument.
    if (mani.contains_key("os") || mani.contains_key("cpu")) && !mani.contains_key("libc") {
        let url = format!("{}/{}", packument_url(fetcher), picked_version);
        let version_key = format!("pacote:version:{url}");
        let mut doc: Option<Value> = None;
        if !fetcher.opts.prefer_online {
            if let Ok(entry) = libnthcacache::get::get(
                &fetcher.opts.cache,
                &version_key,
                &GetOpts::default(),
            ) {
                doc = serde_json::from_slice::<Value>(&entry.data).ok();
            }
        }
        if doc.is_none() && !fetcher.opts.offline {
            let mut hdr = headers(fetcher);
            hdr.retain(|(k, _)| k != "accept");
            hdr.push(("accept".to_string(), FULL_DOC.to_string()));
            let opts = FetchOpts {
                headers: hdr,
                timeout: Some(fetcher.opts.timeout),
                ..fetcher.opts.fetch.clone()
            };
            let res = reg_fetch(&url, &opts).await?;
            let value: Value =
                serde_json::from_slice(&res.body).map_err(|e| PacoteError::Json(e.to_string()))?;
            if !fetcher.opts.offline {
                if let Ok(bytes) = serde_json::to_vec(&value) {
                    let _ = libnthcacache::put::put(
                        &fetcher.opts.cache,
                        &version_key,
                        &bytes,
                        &PutOpts::default(),
                    );
                }
            }
            doc = Some(value);
        }
        if let Some(Value::Object(meta)) = doc {
            for field in ["os", "cpu", "libc"] {
                if let Some(value) = meta.get(field) {
                    mani.insert(field.to_string(), value.clone());
                }
            }
        }
    }

    // `_time` comes from the full packument.
    if let Some(time) = packument_map
        .get("time")
        .and_then(Value::as_object)
        .and_then(|time| time.get(picked_version))
        .and_then(Value::as_str)
    {
        mani.insert("_time".to_string(), Value::String(time.to_string()));
    }

    let dist = picked.get("dist").and_then(Value::as_object).cloned();
    if let Some(dist) = &dist {
        if let Some(tarball) = dist.get("tarball").and_then(Value::as_str) {
            fetcher.resolved = Some(tarball.to_string());
            mani.insert("_resolved".to_string(), Value::String(tarball.to_string()));
        }
        mani.insert("_from".to_string(), Value::String(fetcher.from.clone()));
        fetcher.apply_dist_integrity(dist)?;
    }

    if let Some(integrity) = fetcher.integrity_string() {
        mani.insert("_integrity".to_string(), Value::String(integrity));
        if let Some(dist) = &dist {
            if dist.get("signatures").is_some_and(Value::is_array) {
                if fetcher.opts.verify_signatures {
                    return Err(PacoteError::NotPorted(
                        "registry signature verification needs registry public keys",
                    ));
                }
                mani.insert(
                    "_signatures".to_string(),
                    dist.get("signatures").cloned().unwrap_or(Value::Null),
                );
            }
            if dist.get("attestations").is_some_and(Value::is_object) {
                if fetcher.opts.verify_attestations {
                    return Err(PacoteError::NotPorted(
                        "attestation verification needs sigstore",
                    ));
                }
                mani.insert(
                    "_attestations".to_string(),
                    dist.get("attestations").cloned().unwrap_or(Value::Null),
                );
            }
        }
    }

    if let Some(resolved) = &fetcher.resolved {
        mani.insert("_resolved".to_string(), Value::String(resolved.clone()));
    }
    mani.insert("_from".to_string(), Value::String(fetcher.from.clone()));
    if mani.get("_id").is_none() {
        mani.insert("_id".to_string(), Value::String(picked_id));
    }
    let _ = MISSING_TIME_CUTOFF;

    if let Some(key) = &manifest_key {
        if let Some(mem) = &fetcher.opts.manifest_mem_cache {
            if let Ok(mut cache) = mem.lock() {
                cache.insert(key.clone(), mani.clone());
            }
        }
        if !fetcher.opts.offline {
            if let Ok(bytes) = serde_json::to_vec(&mani) {
                let _ = libnthcacache::put::put(
                    &fetcher.opts.cache,
                    key,
                    &bytes,
                    &PutOpts::default(),
                );
            }
        }
    }

    fetcher.package = Some(mani.clone());
    Ok(mani)
}

pub async fn resolve(fetcher: &mut Fetcher) -> Result<String> {
    manifest(fetcher).await?;
    fetcher.resolved.clone().ok_or_else(|| {
        PacoteError::Package("Invalid package manifest: no `dist.tarball` field".to_string())
    })
}

/// Download and verify a registry tarball directly, for background prefetch.
/// This avoids the generic `Fetcher` future, which is not `Send` because of
/// the git fetcher.
pub async fn prefetch_download(
    resolved: &str,
    integrity: &str,
    opts: &crate::fetcher::Opts,
) -> Result<Vec<u8>> {
    if !opts.prefer_online {
        if let Ok(data) = libnthcacache::get::by_digest(
            &opts.cache,
            integrity,
            &GetOpts {
                integrity: None,
                size: None,
                memoize: false,
            },
        ) {
            return Ok(data);
        }
    }
    let mut headers = vec![(
        "user-agent".to_string(),
        opts.user_agent
            .clone()
            .unwrap_or_else(|| "pacote/rust".to_string()),
    )];
    headers.extend(opts.headers.iter().cloned());
    headers.push(("pacote-version".to_string(), "rust".to_string()));
    headers.push(("pacote-req-type".to_string(), "tarball".to_string()));
    headers.push((
        "pacote-pkg-id".to_string(),
        format!("registry:@{resolved}"),
    ));
    headers.push(("pacote-integrity".to_string(), integrity.to_string()));
    let fetch_opts = FetchOpts {
        headers,
        timeout: Some(opts.timeout),
        ..opts.fetch.clone()
    };
    let _guard = crate::timing::DownloadGuard::enter();
    let dl_started = std::time::Instant::now();
    let dl_timer = crate::timing::start();
    crate::timing::trace(format_args!("tar_start {resolved}"));
    let res = reg_fetch(resolved, &fetch_opts).await?;
    if res.status >= 400 {
        return Err(PacoteError::Http {
            code: format!("E{}", res.status),
            message: format!("{} from {resolved}", res.status),
        });
    }
    crate::timing::record_tarball_download(res.body.len() as u64);
    crate::timing::trace(format_args!(
        "tar_done {resolved} bytes={} ms={}",
        res.body.len(),
        dl_started.elapsed().as_millis()
    ));
    crate::timing::add_download(dl_timer);
    let data = res.body;
    let cache = opts.cache.clone();
    let offline = opts.offline;
    let integrity_owned = integrity.to_string();
    let resolved_owned = resolved.to_string();
    tokio::task::spawn_blocking(move || -> Result<Vec<u8>> {
        let check = check_data(
            data.as_slice(),
            Some(&integrity_owned),
            &CheckOpts::default(),
        );
        match check {
            Ok(Some(_)) => {}
            Ok(None) => {
                return Err(PacoteError::Integrity {
                    expected: integrity_owned,
                    message: "integrity check failed".to_string(),
                })
            }
            Err(err) => {
                let _ = libnthcacache::rm_content(&cache, &integrity_owned);
                return Err(PacoteError::Integrity {
                    expected: integrity_owned,
                    message: err.message,
                });
            }
        }
        if !offline {
            let put_opts = PutOpts {
                integrity: Some(integrity_owned.clone()),
                algorithms: vec!["sha512".to_string()],
                ..Default::default()
            };
            let _ = libnthcacache::put::put(
                &cache,
                &format!("pacote:tarball:{resolved_owned}"),
                &data,
                &put_opts,
            );
        }
        Ok(data)
    })
    .await
    .map_err(|e| PacoteError::Package(e.to_string()))?
}

pub async fn tarball_data(fetcher: &Fetcher) -> Result<Vec<u8>> {
    // JS builds a RemoteFetcher with `pkgid: registry:<name>@<resolved>`.
    let url = fetcher
        .resolved
        .clone()
        .ok_or_else(|| PacoteError::Spec("no resolved tarball URL".to_string()))?;
    let mut headers = vec![(
        "user-agent".to_string(),
        fetcher
            .opts
            .user_agent
            .clone()
            .unwrap_or_else(|| "pacote/rust".to_string()),
    )];
    headers.extend(fetcher.opts.headers.iter().cloned());
    headers.push(("pacote-version".to_string(), "rust".to_string()));
    headers.push(("pacote-req-type".to_string(), "tarball".to_string()));
    headers.push((
        "pacote-pkg-id".to_string(),
        format!(
            "registry:{}@{}",
            fetcher.spec.name.clone().unwrap_or_default(),
            url
        ),
    ));
    if let Some(integrity) = fetcher.integrity_string() {
        headers.push(("pacote-integrity".to_string(), integrity));
    }

    let opts = FetchOpts {
        headers,
        timeout: Some(fetcher.opts.timeout),
        ..fetcher.opts.fetch.clone()
    };
    let _guard = crate::timing::DownloadGuard::enter();
    let res = reg_fetch(&url, &opts).await?;
    if res.status >= 400 {
        return Err(PacoteError::Http {
            code: format!("E{}", res.status),
            message: format!("{} from {url}", res.status),
        });
    }
    crate::timing::record_tarball_download(res.body.len() as u64);
    Ok(res.body)
}
