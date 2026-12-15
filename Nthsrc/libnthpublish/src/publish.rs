//! libnthpublish — publish.rs
//! Port of libnpmpublish `lib/publish.js`.
//!
//! FLAG (`npa`): npm-package-arg is not ported. `PublishSpec` reproduces the
//! three fields publish.js uses — `name`, `version`, `scope`, `escapedName`,
//! and `toPurl` — using the same rules as npa.js:
//!   escapedName = name.replace('/', '%2f')
//!   toPurl      = 'pkg:npm/' + name.replace(/^@/, '%40') + '@' + version
//!
//! FLAG (`@npmcli/package-json`): only `normalize({ steps: ['fixName'] })` is
//! reproduced (the `fixNameField` block of normalize.js), because that is all
//! publish.js asks for. The following are NOT ported and are called out inline:
//!   - the `_nodeVersion` field (`process.versions.node` has no Rust analogue);
//!   - the builtin-module conflict warning for `fixName`;
//!   - `PackageJson`'s JSONC/duplicate-key parsing (the manifest arrives parsed).
//!
//! FLAG (`ssri`): not ported. publish.js uses `fromData` only to read the
//! sha512 `toString()` and the sha1 `hexDigest()`; both are computed directly
//! here. `algorithms` is accepted but only sha512/sha1 are produced.
//!
//! FLAG (`ci-info`): only `GITHUB_ACTIONS` / `GITLAB` / `name` are detected
//! (the fields publish.js branches on). `name` is used in a log line only.
//!
//! FLAG (input mutation): JS mutates the caller's `manifest` object. Here the
//! manifest is cloned, so the caller's value is unchanged.
//!
//! FLAG (response): JS attaches `transparencyLogUrl` and `stageId` to the
//! Response object. Rust cannot add fields to a struct, so they are returned
//! beside the response in `PublishResponse`.

use crate::provenance::{generate_provenance, verify_provenance};
use base64::Engine;
use libnthfetch::{FetchBody, FetchError, FetchOpts, RegistryResponse};
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use serde_json::{Map, Value};
use sha1::Sha1;
use sha2::{Digest, Sha512};
use std::fmt;

const TLOG_BASE_URL: &str = "https://search.sigstore.dev/";

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

/// JS throws `Error` plus a `code` property (or a bare `Error`).
#[derive(Debug, Clone)]
pub struct PublishError {
    pub code: Option<String>,
    pub message: String,
}

impl PublishError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        PublishError {
            code: Some(code.to_string()),
            message: message.into(),
        }
    }

    /// A JS error with no `code` (e.g. `Invalid name: ...`).
    pub fn plain(message: impl Into<String>) -> Self {
        PublishError {
            code: None,
            message: message.into(),
        }
    }
}

impl fmt::Display for PublishError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for PublishError {}

impl From<FetchError> for PublishError {
    fn from(e: FetchError) -> Self {
        match e {
            FetchError::Http(h) => PublishError {
                code: Some(h.code),
                message: h.message,
            },
            other => PublishError::new("EFETCH", other.to_string()),
        }
    }
}

// ---------------------------------------------------------------------------
// npm-package-arg stand-in
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct PublishSpec {
    pub name: String,
    pub version: String,
    pub scope: Option<String>,
    /// npa `escapedName`.
    pub escaped_name: String,
}

impl PublishSpec {
    pub fn resolve(name: &str, version: &str) -> Self {
        let scope = name
            .strip_prefix('@')
            .and_then(|rest| rest.split_once('/'))
            .map(|(s, _)| format!("@{s}"));
        PublishSpec {
            name: name.to_string(),
            version: version.to_string(),
            scope,
            escaped_name: name.replace('/', "%2f"),
        }
    }

    /// npa `toPurl`.
    pub fn to_purl(&self) -> String {
        let name = match self.name.strip_prefix('@') {
            Some(rest) => format!("%40{rest}"),
            None => self.name.clone(),
        };
        format!("pkg:npm/{name}@{}", self.version)
    }
}

// ---------------------------------------------------------------------------
// Options / result
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct PublishOpts {
    pub access: Option<String>,
    /// JS default `['sha512']`.
    pub algorithms: Option<Vec<String>>,
    /// JS default `'latest'`.
    pub default_tag: Option<String>,
    /// `manifest.tag` wins over this.
    pub tag: Option<String>,
    pub npm_version: Option<String>,
    pub provenance: Option<bool>,
    pub provenance_file: Option<String>,
    /// JS default `'publish'` (used in log lines).
    pub command: Option<String>,
    pub stage: bool,
    /// `opts.registry` override; also falls back to `fetch.registry`.
    pub registry: Option<String>,
    pub fetch: FetchOpts,
}

impl PublishOpts {
    fn algorithms(&self) -> Vec<String> {
        self.algorithms
            .clone()
            .unwrap_or_else(|| vec!["sha512".to_string()])
    }

    fn default_tag(&self) -> String {
        self.default_tag
            .clone()
            .unwrap_or_else(|| "latest".to_string())
    }
}

pub struct PublishResponse {
    pub res: RegistryResponse,
    pub transparency_log_url: Option<String>,
    pub stage_id: Option<Value>,
}

// ---------------------------------------------------------------------------
// helpers
// ---------------------------------------------------------------------------

// JS encodeURIComponent leaves unescaped: A-Z a-z 0-9 - _ . ! ~ * ' ( )
const EU_SET: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');

fn encode_uri_component(s: &str) -> String {
    utf8_percent_encode(s, EU_SET).to_string()
}

/// normalize.js `isCorrectlyEncodedName`.
fn is_correctly_encoded_name(spec: &str) -> bool {
    // FLAG: JS `\s` vs Rust `is_whitespace` (see libnthhostedgit's note).
    let has_forbidden = spec
        .chars()
        .any(|c| matches!(c, '/' | '@' | '+' | '%' | ':') || c.is_whitespace());
    !has_forbidden && spec == encode_uri_component(spec)
}

/// normalize.js `isValidScopedPackageName`.
fn is_valid_scoped_package_name(spec: &str) -> bool {
    if !spec.starts_with('@') {
        return false;
    }
    let rest: Vec<&str> = spec[1..].split('/').collect();
    if rest.len() != 2 {
        return false;
    }
    !rest[0].is_empty()
        && !rest[1].is_empty()
        && rest[0] == encode_uri_component(rest[0])
        && rest[1] == encode_uri_component(rest[1])
}

/// JS truthiness for the values publish.js tests (`manifest.private`).
fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().map(|f| f != 0.0).unwrap_or(true),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(_)) => true,
    }
}

fn sha512_b64(data: &[u8]) -> String {
    let digest = Sha512::digest(data);
    base64::engine::general_purpose::STANDARD.encode(digest)
}

fn sha512_hex(data: &[u8]) -> String {
    let digest = Sha512::digest(data);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

fn sha1_hex(data: &[u8]) -> String {
    let digest = Sha1::digest(data);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// `ci-info`, reduced to the fields publish.js uses.
struct Ci {
    name: &'static str,
    github_actions: bool,
    gitlab: bool,
}

fn ci_info() -> Ci {
    if std::env::var_os("GITHUB_ACTIONS").is_some() {
        Ci {
            name: "GitHub Actions",
            github_actions: true,
            gitlab: false,
        }
    } else if std::env::var_os("GITLAB_CI").is_some() || std::env::var_os("GITLAB").is_some() {
        Ci {
            name: "GitLab CI",
            github_actions: false,
            gitlab: true,
        }
    } else {
        Ci {
            name: "unknown",
            github_actions: false,
            gitlab: false,
        }
    }
}

// ---------------------------------------------------------------------------
// publish.js
// ---------------------------------------------------------------------------

/// JS `const publish = async (manifest, tarballData, opts) => { ... }`
pub async fn publish(
    manifest: &Value,
    tarball_data: &[u8],
    opts: &PublishOpts,
) -> Result<PublishResponse, PublishError> {
    let obj = manifest
        .as_object()
        .ok_or_else(|| PublishError::plain("manifest must be an object"))?;

    if truthy(obj.get("private")) {
        return Err(PublishError::new(
            "EPRIVATE",
            "This package has been marked as private\nRemove the 'private' field from the package.json to publish it.",
        ));
    }

    // packageExtensions is root-only project policy and must never reach the
    // registry manifest or the published tarball
    if obj.contains_key("packageExtensions") {
        return Err(PublishError::new(
            "EPACKAGEEXTENSIONS",
            "packageExtensions is only honored at the project root and must not be published.",
        ));
    }

    // spec is used to pick the appropriate registry/auth combo
    let name = match obj.get("name") {
        Some(Value::String(s)) => s.clone(),
        Some(_) => {
            return Err(PublishError::plain(
                "manifest.name must be a string (npm-package-arg validation is not ported)",
            ))
        }
        None => {
            return Err(PublishError::plain(
                "manifest.name is missing (npm-package-arg validation is not ported)",
            ))
        }
    };
    let version = obj
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let spec = PublishSpec::resolve(&name, &version);

    let mut fetch = opts.fetch.clone();
    if let Some(r) = &opts.registry {
        fetch.registry = Some(r.clone());
    }
    fetch.spec_scope = spec.scope.clone();
    // FLAG: `spec.toString()` (npa) is `name@rawSpec` for registry specs.
    fetch.spec_display = Some(format!("{}@{}", spec.name, spec.version));

    let reg = libnthfetch::pick_registry(spec.scope.as_deref(), &fetch);
    let pub_manifest = patch_manifest(manifest, opts)?;

    // registry-frontdoor cares about the access level,
    // which is only configurable for scoped packages
    if spec.scope.is_none() && opts.access.as_deref() == Some("restricted") {
        return Err(PublishError::new(
            "EUNSCOPED",
            "Can't restrict access to unscoped packages.",
        ));
    }

    let (metadata, transparency_log_url) =
        build_metadata(&reg, &pub_manifest, tarball_data, &spec, opts, &mut fetch).await?;

    let stage_route = format!("/-/stage/package/{}", spec.escaped_name);
    fetch.method = Some(if opts.stage { "POST" } else { "PUT" }.to_string());
    fetch.body = FetchBody::Json(metadata);
    fetch.ignore_body = !opts.stage;

    let res = libnthfetch::reg_fetch(
        if opts.stage {
            &stage_route
        } else {
            &spec.escaped_name
        },
        &fetch,
    )
    .await?;

    let stage_id = if opts.stage {
        let json = res
            .json()
            .map_err(|e| PublishError::new("EFETCH", e.to_string()))?;
        Some(json.get("stageId").cloned().unwrap_or(Value::Null))
    } else {
        None
    };

    Ok(PublishResponse {
        res,
        transparency_log_url,
        stage_id,
    })
}

/// JS `patchManifest`.
fn patch_manifest(manifest: &Value, opts: &PublishOpts) -> Result<Value, PublishError> {
    let mut data: Map<String, Value> = manifest
        .as_object()
        .cloned()
        .ok_or_else(|| PublishError::plain("manifest must be an object"))?;

    // FLAG: JS adds `_nodeVersion: process.versions.node`. There is no Node
    // runtime here and inventing a version would publish a false claim.
    if let Some(npm_version) = &opts.npm_version {
        data.insert(
            "_npmVersion".to_string(),
            Value::String(npm_version.clone()),
        );
    }

    // steps: ['fixName'] -- the fixNameField block of normalize.js
    match data.get("name").cloned() {
        None | Some(Value::Null) => {
            data.insert("name".to_string(), Value::String(String::new()));
        }
        Some(Value::String(name)) => {
            let trimmed = name.trim().to_string();
            if trimmed != name {
                data.insert("name".to_string(), Value::String(trimmed.clone()));
            }

            let lower = trimmed.to_lowercase();
            if trimmed.starts_with('.')
                || !(is_valid_scoped_package_name(&trimmed) || is_correctly_encoded_name(&trimmed))
                || lower == "node_modules"
                || lower == "favicon.ico"
            {
                // JS: new Error('Invalid name: ' + JSON.stringify(name))
                return Err(PublishError::plain(format!(
                    "Invalid name: {}",
                    Value::String(trimmed).to_string()
                )));
            }
        }
        Some(_) => return Err(PublishError::plain("name field must be a string.")),
    }

    // FLAG: the builtin-module conflict warning (`log.warn`) is not emitted:
    // @npmcli/package-json's builtin module list is not ported (libnthvalidatename
    // ships the same JSON but does not export it).

    let raw_version = data
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let version = libnthsemver::clean(&raw_version, false).ok_or_else(|| {
        // JS: 'invalid semver: ' + manifest.version (undefined prints as such)
        PublishError::new("EBADSEMVER", format!("invalid semver: {raw_version}"))
    })?;
    data.insert("version".to_string(), Value::String(version));

    // patchedDependencies is consumer-side state and must never be published
    data.remove("patchedDependencies");

    Ok(Value::Object(data))
}

/// JS `buildMetadata`.
async fn build_metadata(
    registry: &str,
    manifest: &Value,
    tarball_data: &[u8],
    spec: &PublishSpec,
    opts: &PublishOpts,
    fetch: &mut FetchOpts,
) -> Result<(Value, Option<String>), PublishError> {
    let algorithms = opts.algorithms();

    let mut manifest_obj = manifest
        .as_object()
        .cloned()
        .ok_or_else(|| PublishError::plain("manifest must be an object"))?;

    let name = manifest_obj
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let version = manifest_obj
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let mut root: Map<String, Value> = Map::new();
    root.insert("_id".to_string(), Value::String(name.clone()));
    root.insert("name".to_string(), Value::String(name.clone()));
    if let Some(description) = manifest_obj.get("description") {
        root.insert("description".to_string(), description.clone());
    }
    root.insert("dist-tags".to_string(), Value::Object(Map::new()));
    root.insert("versions".to_string(), Value::Object(Map::new()));
    root.insert(
        "access".to_string(),
        match &opts.access {
            Some(a) => Value::String(a.clone()),
            None => Value::Null,
        },
    );

    let tag = manifest_obj
        .get("tag")
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .or_else(|| opts.tag.clone())
        .unwrap_or_else(|| opts.default_tag());

    let tarball_name = format!("{name}-{version}.tgz");
    let provenance_bundle_name = format!("{name}-{version}.sigstore");
    let tarball_uri = format!("{name}/-/{tarball_name}");

    // FLAG: see the file header — only sha512 / sha1 are computed. If
    // `algorithms` excludes sha512, JS would fail on `integrity.sha512[0]`.
    let _ = algorithms;
    let integrity_sha512 = sha512_b64(tarball_data);
    let integrity_shasum = sha1_hex(tarball_data);
    let integrity_sha512_hex = sha512_hex(tarball_data);

    manifest_obj.insert(
        "_id".to_string(),
        Value::String(format!("{name}@{version}")),
    );

    let existing_dist = manifest_obj
        .get("dist")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut dist = existing_dist;
    dist.insert(
        "integrity".to_string(),
        Value::String(format!("sha512-{integrity_sha512}")),
    );
    // Legacy shasum support
    dist.insert("shasum".to_string(), Value::String(integrity_shasum));

    let registry_url =
        url::Url::parse(registry).map_err(|e| PublishError::new("EUSAGE", e.to_string()))?;
    let tarball_url = registry_url
        .join(&tarball_uri)
        .map_err(|e| PublishError::new("EUSAGE", e.to_string()))?
        .to_string()
        // NB: the CLI always fetches via HTTPS if the registry is HTTPS,
        // regardless of what's here.
        .replacen("https://", "http://", 1);
    dist.insert("tarball".to_string(), Value::String(tarball_url));

    manifest_obj.insert("dist".to_string(), Value::Object(dist));

    // root.versions[manifest.version] = manifest
    if let Some(Value::Object(versions)) = root.get_mut("versions") {
        versions.insert(version.clone(), Value::Object(manifest_obj.clone()));
    }
    // root['dist-tags'][tag] = manifest.version
    if let Some(Value::Object(dist_tags)) = root.get_mut("dist-tags") {
        dist_tags.insert(tag, Value::String(version.clone()));
    }

    let mut attachments = Map::new();
    attachments.insert(
        tarball_name,
        serde_json::json!({
            "content_type": "application/octet-stream",
            "data": base64::engine::general_purpose::STANDARD.encode(tarball_data),
            "length": tarball_data.len(),
        }),
    );

    // Handle case where --provenance flag was set to true
    let mut transparency_log_url = None;

    if opts.provenance == Some(true) && opts.provenance_file.is_some() {
        return Err(PublishError::new(
            "EUSAGE",
            "provenance and provenanceFile cannot be used together",
        ));
    }

    if opts.provenance == Some(true) || opts.provenance_file.is_some() {
        let subject = serde_json::json!({
            "name": spec.to_purl(),
            "digest": { "sha512": integrity_sha512_hex },
        });

        let provenance_bundle =
            if opts.provenance == Some(true) {
                ensure_provenance_generation(registry, spec, opts, fetch).await?;
                let bundle = generate_provenance(&[subject], opts).await?;

                // FLAG: proc-log notice is stderr (same as the other crates).
                eprintln!(
                "notice {} Signed provenance statement with source and build information from {}",
                opts.command.clone().unwrap_or_else(|| "publish".to_string()),
                ci_info().name
            );

                let tlog_entry = bundle
                    .get("verificationMaterial")
                    .and_then(|v| v.get("tlogEntries"))
                    .and_then(|v| v.as_array())
                    .and_then(|a| a.first());
                if let Some(entry) = tlog_entry {
                    if let Some(log_index) = entry.get("logIndex") {
                        let url = format!("{TLOG_BASE_URL}?logIndex={log_index}");
                        eprintln!(
                            "notice {} Provenance statement published to transparency log: {url}",
                            opts.command
                                .clone()
                                .unwrap_or_else(|| "publish".to_string())
                        );
                        transparency_log_url = Some(url);
                    }
                }
                bundle
            } else {
                verify_provenance(
                    &subject,
                    opts.provenance_file.as_deref().unwrap_or_default(),
                )?
            };

        let media_type = provenance_bundle
            .get("mediaType")
            .cloned()
            .unwrap_or(Value::Null);
        let serialized = provenance_bundle.to_string();
        // FLAG: JS uses `serializedBundle.length`, i.e. UTF-16 code units.
        let length = serialized.encode_utf16().count();
        attachments.insert(
            provenance_bundle_name,
            serde_json::json!({
                "content_type": media_type,
                "data": serialized,
                "length": length,
            }),
        );
    }

    root.insert("_attachments".to_string(), Value::Object(attachments));

    Ok((Value::Object(root), transparency_log_url))
}

/// JS `ensureProvenanceGeneration`.
async fn ensure_provenance_generation(
    registry: &str,
    spec: &PublishSpec,
    opts: &PublishOpts,
    fetch: &mut FetchOpts,
) -> Result<(), PublishError> {
    let ci = ci_info();

    if ci.github_actions {
        // Ensure that the GHA OIDC token is available
        if std::env::var_os("ACTIONS_ID_TOKEN_REQUEST_URL").is_none() {
            return Err(PublishError::new(
                "EUSAGE",
                "Provenance generation in GitHub Actions requires \"write\" access to the \"id-token\" permission",
            ));
        }
    } else if ci.gitlab {
        // Ensure that the Sigstore OIDC token is available
        if std::env::var_os("SIGSTORE_ID_TOKEN").is_none() {
            return Err(PublishError::new(
                "EUSAGE",
                "Provenance generation in GitLab CI requires \"SIGSTORE_ID_TOKEN\" with \"sigstore\" audience to be present in \"id_tokens\". For more info see:\nhttps://docs.gitlab.com/ee/ci/secrets/id_token_authentication.html",
            ));
        }
    } else {
        return Err(PublishError::new(
            "EUSAGE",
            format!(
                "Automatic provenance generation not supported for provider: {}",
                ci.name
            ),
        ));
    }

    // Some registries (e.g. GH packages) require auth to check visibility,
    // and always return 404 when no auth is supplied. In this case we assume
    // the package is always private and require `--access public` to publish
    // with provenance.
    let mut visibility_public = false;
    if opts.access.as_deref() != Some("public") {
        fetch.registry = Some(registry.to_string());
        let path = format!("/-/package/{}/visibility", spec.escaped_name);
        match libnthfetch::json(&path, fetch).await {
            Ok(res) => {
                visibility_public = res.get("public").and_then(Value::as_bool).unwrap_or(false)
            }
            Err(err) => {
                let is_404 = matches!(&err, FetchError::Http(h) if h.code == "E404");
                if !is_404 {
                    return Err(err.into());
                }
            }
        }
    }

    if !visibility_public
        && opts.provenance == Some(true)
        && opts.access.as_deref() != Some("public")
    {
        return Err(PublishError::new(
            "EUSAGE",
            "Can't generate provenance for new or private package, you must set `access` to public.",
        ));
    }

    Ok(())
}
