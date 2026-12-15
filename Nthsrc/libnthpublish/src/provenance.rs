//! libnthpublish — provenance.rs
//! Port of libnpmpublish `lib/provenance.js`.
//!
//! NOT PORTED — FLAG (sigstore): `sigstore.attest(...)` and `sigstore.verify(...)`
//! are the actual signing/verification calls. The sigstore client is not
//! ported, so both functions return `ESIGSTORE` here instead of pretending to
//! sign. Everything leading up to those calls (payload construction, bundle
//! parsing, subject checks) is ported.
//!
//! FLAG (`env`): JS interpolates `env.X` into strings (a missing variable
//! prints `undefined`) and assigns others directly (a missing one makes
//! `JSON.stringify` DROP the key). Here every read is a string; a missing
//! variable becomes the literal `"undefined"`, which matches the interpolated
//! cases and not the dropped-key cases. Flagged because it is observable in the
//! payload only.
//!
//! FLAG (`Buffer.from(JSON.stringify(payload))`): the payload is serialized
//! with serde_json (preserve_order feature), which keeps insertion order like
//! JS objects; whitespace and non-ASCII escaping differ from JSON.stringify.

use crate::publish::{PublishError, PublishOpts};
use base64::Engine;
use serde_json::{json, Map, Value};

#[allow(dead_code)]
pub const INTOTO_PAYLOAD_TYPE: &str = "application/vnd.in-toto+json";
pub const INTOTO_STATEMENT_V01_TYPE: &str = "https://in-toto.io/Statement/v0.1";
pub const INTOTO_STATEMENT_V1_TYPE: &str = "https://in-toto.io/Statement/v1";
pub const SLSA_PREDICATE_V02_TYPE: &str = "https://slsa.dev/provenance/v0.2";
pub const SLSA_PREDICATE_V1_TYPE: &str = "https://slsa.dev/provenance/v1";

pub const GITHUB_BUILDER_ID_PREFIX: &str = "https://github.com/actions/runner";
pub const GITHUB_BUILD_TYPE: &str =
    "https://slsa-framework.github.io/github-actions-buildtypes/workflow/v1";

pub const GITLAB_BUILD_TYPE_PREFIX: &str = "https://github.com/npm/cli/gitlab";
pub const GITLAB_BUILD_TYPE_VERSION: &str = "v0alpha1";

fn env_str(key: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| "undefined".to_string())
}

fn is_set(key: &str) -> bool {
    std::env::var_os(key).is_some()
}

/// JS `env` object. GitLab's payload lists ~80 variables explicitly; this
/// builds the same map from a fixed list so the shape stays readable.
fn gitlab_params() -> Map<String, Value> {
    const KEYS: &[&str] = &[
        "CI",
        "CI_API_GRAPHQL_URL",
        "CI_API_V4_URL",
        "CI_BUILD_BEFORE_SHA",
        "CI_BUILD_ID",
        "CI_BUILD_NAME",
        "CI_BUILD_REF",
        "CI_BUILD_REF_NAME",
        "CI_BUILD_REF_SLUG",
        "CI_BUILD_STAGE",
        "CI_COMMIT_BEFORE_SHA",
        "CI_COMMIT_BRANCH",
        "CI_COMMIT_REF_NAME",
        "CI_COMMIT_REF_PROTECTED",
        "CI_COMMIT_REF_SLUG",
        "CI_COMMIT_SHA",
        "CI_COMMIT_SHORT_SHA",
        "CI_COMMIT_TIMESTAMP",
        "CI_COMMIT_TITLE",
        "CI_CONFIG_PATH",
        "CI_DEFAULT_BRANCH",
        "CI_DEPENDENCY_PROXY_DIRECT_GROUP_IMAGE_PREFIX",
        "CI_DEPENDENCY_PROXY_GROUP_IMAGE_PREFIX",
        "CI_DEPENDENCY_PROXY_SERVER",
        "CI_DEPENDENCY_PROXY_USER",
        "CI_JOB_ID",
        "CI_JOB_NAME",
        "CI_JOB_NAME_SLUG",
        "CI_JOB_STAGE",
        "CI_JOB_STARTED_AT",
        "CI_JOB_URL",
        "CI_NODE_TOTAL",
        "CI_PAGES_DOMAIN",
        "CI_PAGES_URL",
        "CI_PIPELINE_CREATED_AT",
        "CI_PIPELINE_ID",
        "CI_PIPELINE_IID",
        "CI_PIPELINE_SOURCE",
        "CI_PIPELINE_URL",
        "CI_PROJECT_CLASSIFICATION_LABEL",
        "CI_PROJECT_DESCRIPTION",
        "CI_PROJECT_ID",
        "CI_PROJECT_NAME",
        "CI_PROJECT_NAMESPACE",
        "CI_PROJECT_NAMESPACE_ID",
        "CI_PROJECT_PATH",
        "CI_PROJECT_PATH_SLUG",
        "CI_PROJECT_REPOSITORY_LANGUAGES",
        "CI_PROJECT_ROOT_NAMESPACE",
        "CI_PROJECT_TITLE",
        "CI_PROJECT_URL",
        "CI_PROJECT_VISIBILITY",
        "CI_REGISTRY",
        "CI_REGISTRY_IMAGE",
        "CI_REGISTRY_USER",
        "CI_RUNNER_DESCRIPTION",
        "CI_RUNNER_ID",
        "CI_RUNNER_TAGS",
        "CI_SERVER_HOST",
        "CI_SERVER_NAME",
        "CI_SERVER_PORT",
        "CI_SERVER_PROTOCOL",
        "CI_SERVER_REVISION",
        "CI_SERVER_SHELL_SSH_HOST",
        "CI_SERVER_SHELL_SSH_PORT",
        "CI_SERVER_URL",
        "CI_SERVER_VERSION",
        "CI_SERVER_VERSION_MAJOR",
        "CI_SERVER_VERSION_MINOR",
        "CI_SERVER_VERSION_PATCH",
        "CI_TEMPLATE_REGISTRY_HOST",
        "GITLAB_CI",
        "GITLAB_FEATURES",
        "GITLAB_USER_ID",
        "GITLAB_USER_LOGIN",
        "RUNNER_GENERATE_ARTIFACTS_METADATA",
    ];
    let mut map = Map::new();
    for k in KEYS {
        map.insert((*k).to_string(), Value::String(env_str(k)));
    }
    map
}

/// JS `generateProvenance(subject, opts)`.
pub async fn generate_provenance(
    subject: &[Value],
    _opts: &PublishOpts,
) -> Result<Value, PublishError> {
    let payload: Value = if is_set("GITHUB_ACTIONS") {
        let relative_ref = env_str("GITHUB_WORKFLOW_REF").replacen(
            &format!("{}/", env_str("GITHUB_REPOSITORY")),
            "",
            1,
        );
        let (workflow_path, workflow_ref) = match relative_ref.find('@') {
            Some(i) => (
                relative_ref[..i].to_string(),
                relative_ref[i + 1..].to_string(),
            ),
            None => {
                // JS: indexOf('@') === -1 -> slice(0, -1) and slice(0).
                // FLAG (kept): reproduced including the "-1" slice.
                let n = relative_ref.chars().count();
                (
                    relative_ref.chars().take(n.saturating_sub(1)).collect(),
                    relative_ref.clone(),
                )
            }
        };

        json!({
            "_type": INTOTO_STATEMENT_V1_TYPE,
            "subject": subject,
            "predicateType": SLSA_PREDICATE_V1_TYPE,
            "predicate": {
                "buildDefinition": {
                    "buildType": GITHUB_BUILD_TYPE,
                    "externalParameters": {
                        "workflow": {
                            "ref": workflow_ref,
                            "repository": format!("{}/{}", env_str("GITHUB_SERVER_URL"), env_str("GITHUB_REPOSITORY")),
                            "path": workflow_path,
                        },
                    },
                    "internalParameters": {
                        "github": {
                            "event_name": env_str("GITHUB_EVENT_NAME"),
                            "repository_id": env_str("GITHUB_REPOSITORY_ID"),
                            "repository_owner_id": env_str("GITHUB_REPOSITORY_OWNER_ID"),
                        },
                    },
                    "resolvedDependencies": [
                        {
                            "uri": format!(
                                "git+{}/{}@{}",
                                env_str("GITHUB_SERVER_URL"),
                                env_str("GITHUB_REPOSITORY"),
                                env_str("GITHUB_REF")
                            ),
                            "digest": {
                                "gitCommit": env_str("GITHUB_SHA"),
                            },
                        },
                    ],
                },
                "runDetails": {
                    "builder": {
                        "id": format!("{}/{}", GITHUB_BUILDER_ID_PREFIX, env_str("RUNNER_ENVIRONMENT")),
                    },
                    "metadata": {
                        "invocationId": format!(
                            "{}/{}/actions/runs/{}/attempts/{}",
                            env_str("GITHUB_SERVER_URL"),
                            env_str("GITHUB_REPOSITORY"),
                            env_str("GITHUB_RUN_ID"),
                            env_str("GITHUB_RUN_ATTEMPT")
                        ),
                    },
                },
            },
        })
    } else if is_set("GITLAB") || is_set("GITLAB_CI") {
        json!({
            "_type": INTOTO_STATEMENT_V01_TYPE,
            "subject": subject,
            "predicateType": SLSA_PREDICATE_V02_TYPE,
            "predicate": {
                "buildType": format!("{}/{}", GITLAB_BUILD_TYPE_PREFIX, GITLAB_BUILD_TYPE_VERSION),
                "builder": {
                    "id": format!("{}/-/runners/{}", env_str("CI_PROJECT_URL"), env_str("CI_RUNNER_ID")),
                },
                "invocation": {
                    "configSource": {
                        "uri": format!("git+{}", env_str("CI_PROJECT_URL")),
                        "digest": { "sha1": env_str("CI_COMMIT_SHA") },
                        "entryPoint": env_str("CI_JOB_NAME"),
                    },
                    "parameters": gitlab_params(),
                    "environment": {
                        "name": env_str("CI_RUNNER_DESCRIPTION"),
                        "architecture": env_str("CI_RUNNER_EXECUTABLE_ARCH"),
                        "server": env_str("CI_SERVER_URL"),
                        "project": env_str("CI_PROJECT_PATH"),
                        "job": { "id": env_str("CI_JOB_ID") },
                        "pipeline": {
                            "id": env_str("CI_PIPELINE_ID"),
                            "ref": env_str("CI_CONFIG_PATH"),
                        },
                    },
                },
                "metadata": {
                    "buildInvocationId": env_str("CI_JOB_URL"),
                    "completeness": {
                        "parameters": true,
                        "environment": true,
                        "materials": false,
                    },
                    "reproducible": false,
                },
                "materials": [
                    {
                        "uri": format!("git+{}", env_str("CI_PROJECT_URL")),
                        "digest": { "sha1": env_str("CI_COMMIT_SHA") },
                    },
                ],
            },
        })
    } else {
        // JS would call Buffer.from(JSON.stringify(undefined)) -> TypeError.
        return Err(PublishError::new(
            "ESIGSTORE",
            "provenance payload generation is not supported outside GitHub Actions / GitLab CI",
        ));
    };

    // JS: sigstore.attest(Buffer.from(JSON.stringify(payload)), INTOTO_PAYLOAD_TYPE, opts)
    let _serialized = payload.to_string();
    Err(PublishError::new(
        "ESIGSTORE",
        "sigstore is not ported: provenance signing (sigstore.attest) is unavailable",
    ))
}

/// JS `extractProvenance(bundle)`.
fn extract_provenance(bundle: &Value) -> Result<Value, PublishError> {
    let payload = bundle
        .get("dsseEnvelope")
        .and_then(|e| e.get("payload"))
        .and_then(Value::as_str)
        .ok_or_else(|| {
            PublishError::plain("No dsseEnvelope with payload found in sigstore bundle")
        })?;

    let bytes = base64::engine::general_purpose::STANDARD
        .decode(payload.as_bytes())
        .map_err(|e| {
            PublishError::plain(format!("Failed to parse payload from dsseEnvelope: {e}"))
        })?;

    serde_json::from_slice(&bytes)
        .map_err(|e| PublishError::plain(format!("Failed to parse payload from dsseEnvelope: {e}")))
}

fn subject_field<'a>(subject: &'a Value, a: &str, b: Option<&str>) -> Option<&'a Value> {
    let mut cur = subject.get(a)?;
    if let Some(b) = b {
        cur = cur.get(b)?;
    }
    Some(cur)
}

/// JS `verifyProvenance(subject, provenancePath)`.
pub fn verify_provenance(subject: &Value, provenance_path: &str) -> Result<Value, PublishError> {
    let text = std::fs::read_to_string(provenance_path)
        .map_err(|e| PublishError::plain(format!("Invalid provenance provided: {e}")))?;
    let provenance_bundle: Value = serde_json::from_str(&text)
        .map_err(|e| PublishError::plain(format!("Invalid provenance provided: {e}")))?;

    let payload = extract_provenance(&provenance_bundle)?;

    let subjects = payload.get("subject").and_then(Value::as_array);
    match subjects {
        None => {
            return Err(PublishError::plain(
                "No subject found in sigstore bundle payload",
            ))
        }
        Some(s) if s.is_empty() => {
            return Err(PublishError::plain(
                "No subject found in sigstore bundle payload",
            ))
        }
        Some(s) if s.len() > 1 => {
            return Err(PublishError::plain(
                "Found more than one subject in the sigstore bundle payload",
            ))
        }
        Some(_) => {}
    }
    let bundle_subject = &subjects.unwrap()[0];

    let our_name = subject_field(subject, "name", None);
    let bundle_name = subject_field(bundle_subject, "name", None);
    // JS template-literal interpolation of each name.
    if our_name != bundle_name {
        return Err(PublishError::plain(format!(
            "Provenance subject {} does not match the package: {}",
            bundle_name
                .map(Value::to_string)
                .unwrap_or_else(|| "undefined".into()),
            our_name
                .map(Value::to_string)
                .unwrap_or_else(|| "undefined".into())
        )));
    }

    if subject_field(subject, "digest", Some("sha512"))
        != subject_field(bundle_subject, "digest", Some("sha512"))
    {
        return Err(PublishError::plain(
            "Provenance subject digest does not match the package",
        ));
    }

    // JS: await sigstore.verify(provenanceBundle)
    Err(PublishError::new(
        "ESIGSTORE",
        "sigstore is not ported: provenance verification (sigstore.verify) is unavailable",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_bundle_payload_is_an_error() {
        let err = extract_provenance(&json!({})).unwrap_err();
        assert!(err.message.contains("No dsseEnvelope"));
    }

    #[test]
    fn subject_mismatch_is_reported() {
        let payload = json!({
            "subject": [{ "name": "pkg:npm/other@1.0.0", "digest": { "sha512": "ab" } }]
        });
        let encoded =
            base64::engine::general_purpose::STANDARD.encode(payload.to_string().as_bytes());
        let bundle = json!({ "dsseEnvelope": { "payload": encoded } });

        let dir = std::env::temp_dir().join("libnthpublish-provenance-test.json");
        std::fs::write(&dir, bundle.to_string()).unwrap();

        let subject = json!({ "name": "pkg:npm/mine@1.0.0", "digest": { "sha512": "ab" } });
        let err = verify_provenance(&subject, dir.to_str().unwrap()).unwrap_err();
        assert!(err.message.contains("does not match the package"));
        let _ = std::fs::remove_file(dir);
    }

    #[test]
    fn digest_mismatch_is_reported() {
        let payload = json!({
            "subject": [{ "name": "pkg:npm/mine@1.0.0", "digest": { "sha512": "ff" } }]
        });
        let encoded =
            base64::engine::general_purpose::STANDARD.encode(payload.to_string().as_bytes());
        let bundle = json!({ "dsseEnvelope": { "payload": encoded } });
        let dir = std::env::temp_dir().join("libnthpublish-provenance-digest.json");
        std::fs::write(&dir, bundle.to_string()).unwrap();

        let subject = json!({ "name": "pkg:npm/mine@1.0.0", "digest": { "sha512": "ab" } });
        let err = verify_provenance(&subject, dir.to_str().unwrap()).unwrap_err();
        assert_eq!(
            err.message,
            "Provenance subject digest does not match the package"
        );
        let _ = std::fs::remove_file(dir);
    }
}
