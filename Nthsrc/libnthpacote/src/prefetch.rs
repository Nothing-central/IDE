//! Background tarball download + store extraction started as soon as the
//! ideal tree places a package, so network downloads overlap resolution.

use crate::fetcher::Opts;
use crate::store::{self, PlacementParams};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::sync::{watch, Semaphore};

pub struct Prefetcher {
    limit: Arc<Semaphore>,
    slots: Mutex<HashMap<String, watch::Receiver<Option<std::result::Result<(), String>>>>>,
}

impl Prefetcher {
    pub fn new(limit: usize) -> Self {
        Self {
            limit: Arc::new(Semaphore::new(limit.max(1))),
            slots: Mutex::new(HashMap::new()),
        }
    }

    /// Start downloading and extracting one package, at most once per
    /// integrity. A package already in the store is skipped.
    pub fn schedule(&self, opts: &Opts, spec: String, resolved: String, integrity: String) {
        let mut slots = self
            .slots
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if slots.contains_key(&integrity) {
            return;
        }
        let (tx, rx) = watch::channel(None);
        slots.insert(integrity.clone(), rx);
        drop(slots);
        let limit = self.limit.clone();
        let opts = opts.clone();
        tokio::spawn(async move {
            let _permit = limit.acquire_owned().await.ok();
            crate::timing::trace(format_args!("prefetch_start {spec}"));
            let result = prefetch_one(&opts, &spec, &resolved, &integrity).await;
            crate::timing::trace(format_args!("prefetch_done {spec}"));
            let _ = tx.send(Some(result.map_err(|error| error.to_string())));
        });
    }

    /// Wait for a scheduled prefetch. Returns `None` when none was scheduled.
    pub async fn wait(&self, integrity: &str) -> Option<std::result::Result<(), String>> {
        let mut rx = {
            let slots = self
                .slots
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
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
}

async fn prefetch_one(
    opts: &Opts,
    spec: &str,
    resolved: &str,
    integrity: &str,
) -> crate::Result<()> {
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
        return Ok(());
    }
    let _ = spec;
    let data = crate::registry::prefetch_download(resolved, integrity, opts).await?;
    let cache = opts.cache.clone();
    let key2 = key.clone();
    let pop_started = crate::timing::start();
    let populated = tokio::task::spawn_blocking(move || store::populate(&data, &cache, &key2, &params))
        .await
        .map_err(|error| crate::PacoteError::Package(error.to_string()))??;
    crate::timing::add_extract(pop_started);
    drop(populated);
    Ok(())
}
