//! Port of `pacote/lib/remote.js`.

use crate::fetcher::{self, Fetcher};
use crate::{PacoteError, Result};
use libnthfetch::{reg_fetch, FetchOpts};

fn headers(fetcher: &Fetcher) -> Vec<(String, String)> {
    let mut headers = vec![
        (
            "user-agent".to_string(),
            fetcher
                .opts
                .user_agent
                .clone()
                .unwrap_or_else(|| "pacote/rust".to_string()),
        ),
        ("pacote-version".to_string(), "rust".to_string()),
        ("pacote-req-type".to_string(), "tarball".to_string()),
        (
            "pacote-pkg-id".to_string(),
            format!(
                "remote:{}{}",
                fetcher
                    .spec
                    .name
                    .as_ref()
                    .map(|n| format!("{n}@"))
                    .unwrap_or_default(),
                fetcher.resolved.clone().unwrap_or_default()
            ),
        ),
    ];
    if let Some(integrity) = fetcher.integrity_string() {
        headers.push(("pacote-integrity".to_string(), integrity));
    }
    headers.extend(fetcher.opts.headers.iter().cloned());
    headers
}

pub async fn tarball_data(fetcher: &Fetcher) -> Result<Vec<u8>> {
    let url = fetcher
        .resolved
        .clone()
        .or_else(|| fetcher.spec.fetch_spec.clone())
        .ok_or_else(|| PacoteError::Spec("remote spec has no URL".to_string()))?;

    let opts = FetchOpts {
        headers: headers(fetcher),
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

/// Both `manifest` and `packument` behave like the file fetcher.
pub async fn manifest(fetcher: &mut Fetcher) -> Result<fetcher::Manifest> {
    crate::file::manifest(fetcher).await
}

pub async fn packument(fetcher: &mut Fetcher) -> Result<serde_json::Value> {
    crate::file::packument(fetcher).await
}

/// `replaceRegistryHost`: default `npmjs` rewrites the npmjs registry host to
/// the configured registry, `always` rewrites any host, `never` leaves it.
pub fn prepare(fetcher: &mut Fetcher) {
    // Cached tarball bodies from `make-fetch-happen` are not duplicated in
    // pacote's cache (JS `cacheFetches` is false), so `tarball()` stores them
    // under this fetcher's `from` key instead. FLAG: that is an extra cache
    // entry compared with JS.
    let Some(resolved) = fetcher
        .resolved
        .clone()
        .or_else(|| fetcher.spec.fetch_spec.clone())
    else {
        return;
    };
    let Ok(parsed) = url::Url::parse(&resolved) else {
        return;
    };
    let registry = fetcher
        .opts
        .registry
        .clone()
        .or_else(|| fetcher.opts.fetch.registry.clone());
    if let Some(registry) = registry {
        // JS keeps the option as a hostname (`registry.npmjs.org` by default),
        // not as the literal string `npmjs`.
        let replace = match fetcher.opts.replace_registry_host.as_str() {
            "never" => false,
            "always" => true,
            host => parsed.host_str() == Some(host),
        };
        if replace {
            if let Ok(base) = url::Url::parse(&registry) {
                if let Ok(mut joined) = base.join(parsed.path()) {
                    joined.set_query(parsed.query());
                    fetcher.resolved = Some(joined.to_string());
                }
            }
        }
    }
}
