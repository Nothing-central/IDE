//! Background tarball download + store extraction started as soon as the
//! ideal tree places a package, so network downloads overlap resolution.

use crate::fetcher::Opts;
use crate::store::{self, PlacementParams};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use tokio::sync::{watch, Semaphore};
use tokio::task::JoinHandle;

/// Result of a prefetch audit: tarballs scheduled and finished, how many were
/// not used by the final tree, and the bytes wasted on those.
#[derive(Debug, Clone, Copy, Default)]
pub struct PrefetchAudit {
    pub scheduled: usize,
    pub completed: usize,
    pub discarded: usize,
    pub wasted_bytes: u64,
}

pub struct Prefetcher {
    limit: Arc<Semaphore>,
    slots: Mutex<HashMap<String, watch::Receiver<Option<std::result::Result<(), String>>>>>,
    scheduled: Mutex<Vec<String>>,
    outcomes: Arc<Mutex<HashMap<String, (bool, u64)>>>,
    handles: Mutex<Vec<JoinHandle<()>>>,
}

fn guard<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poison| poison.into_inner())
}

impl Prefetcher {
    pub fn new(limit: usize) -> Self {
        Self {
            limit: Arc::new(Semaphore::new(limit.max(1))),
            slots: Mutex::new(HashMap::new()),
            scheduled: Mutex::new(Vec::new()),
            outcomes: Arc::new(Mutex::new(HashMap::new())),
            handles: Mutex::new(Vec::new()),
        }
    }

    /// Start downloading and extracting one package, at most once per
    /// integrity. A package already in the store is skipped.
    pub fn schedule(&self, opts: &Opts, spec: String, resolved: String, integrity: String) {
        let mut slots = guard(&self.slots);
        if slots.contains_key(&integrity) {
            return;
        }
        let (tx, rx) = watch::channel(None);
        slots.insert(integrity.clone(), rx);
        drop(slots);
        guard(&self.scheduled).push(integrity.clone());
        let limit = self.limit.clone();
        let opts = opts.clone();
        let slot_integrity = integrity.clone();
        let handle = tokio::spawn(async move {
            let _permit = limit.acquire_owned().await.ok();
            crate::timing::trace(format_args!("prefetch_start {spec}"));
            let result = prefetch_one(&opts, &spec, &resolved, &integrity).await;
            crate::timing::trace(format_args!("prefetch_done {spec}"));
            let _ = tx.send(Some(
                result.as_ref().map(|_| ()).map_err(|error| error.to_string()),
            ));
            (slot_integrity, result.map_err(|error| error.to_string()))
        });
        let outcomes = self.outcomes.clone();
        let wrapped = tokio::spawn(async move {
            if let Ok((integrity, result)) = handle.await {
                let bytes = result.as_ref().copied().unwrap_or(0);
                guard(&outcomes).insert(integrity, (result.is_ok(), bytes));
            }
        });
        guard(&self.handles).push(wrapped);
    }

    /// Wait for a scheduled prefetch. Returns `None` when none was scheduled.
    pub async fn wait(&self, integrity: &str) -> Option<std::result::Result<(), String>> {
        let mut rx = {
            let slots = guard(&self.slots);
            slots.get(integrity)?.clone()
        };
        loop {
            if let Some(value) = rx.borrow().clone() {
                return Some(value);
            }
            if rx.changed().await.is_err() {
                return Some(Err("prefetch task stopped".to_string()));
            }
        }
    }

    /// Wait for every scheduled prefetch, then report which downloaded
    /// tarballs are absent from the final tree (`used` integrities).
    pub async fn audit(&self, used: &HashSet<String>) -> PrefetchAudit {
        loop {
            let handle = guard(&self.handles).pop();
            let Some(handle) = handle else {
                break;
            };
            let _ = handle.await;
        }
        let scheduled = guard(&self.scheduled);
        let outcomes = guard(&self.outcomes);
        let mut audit = PrefetchAudit {
            scheduled: scheduled.len(),
            ..Default::default()
        };
        let mut seen = HashSet::new();
        for integrity in scheduled.iter() {
            if !seen.insert(integrity.as_str()) {
                continue;
            }
            let Some((ok, bytes)) = outcomes.get(integrity) else {
                continue;
            };
            if *ok {
                audit.completed += 1;
            }
            if !used.contains(integrity) {
                audit.discarded += 1;
                audit.wasted_bytes += bytes;
            }
        }
        audit
    }
}

async fn prefetch_one(
    opts: &Opts,
    spec: &str,
    resolved: &str,
    integrity: &str,
) -> crate::Result<u64> {
    let params = PlacementParams {
        fmode: opts.fmode,
        dmode: opts.dmode,
        umask: opts.umask,
        allow_git_ignore: opts.allow_git_ignore,
        exec_paths: Default::default(),
    };
    let key = store::key(integrity, &params);
    let entry = store::entry_path(&opts.cache, &key);
    if store::is_valid(&entry, &key) {
        return Ok(0);
    }
    let _ = spec;
    let data = crate::registry::prefetch_download(resolved, integrity, opts).await?;
    let bytes = data.len() as u64;
    let cache = opts.cache.clone();
    let key2 = key.clone();
    let pop_started = crate::timing::start();
    let populated =
        tokio::task::spawn_blocking(move || store::populate(&data, &cache, &key2, &params))
            .await
            .map_err(|error| crate::PacoteError::Package(error.to_string()))??;
    crate::timing::add_extract(pop_started);
    drop(populated);
    Ok(bytes)
}
