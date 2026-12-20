//! Zero-overhead opt-in timing counters activated by `NTH_TIMING=1`.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

static ENABLED: OnceLock<bool> = OnceLock::new();
static TRACE: OnceLock<bool> = OnceLock::new();
static TRACE_START: OnceLock<Instant> = OnceLock::new();

static RESOLVE_NS: AtomicU64 = AtomicU64::new(0);
static DOWNLOAD_NS: AtomicU64 = AtomicU64::new(0);
static EXTRACT_NS: AtomicU64 = AtomicU64::new(0);
static LINK_NS: AtomicU64 = AtomicU64::new(0);
static SCRIPTS_NS: AtomicU64 = AtomicU64::new(0);

static REGISTRY_REQUESTS: AtomicUsize = AtomicUsize::new(0);
static TARBALL_COUNT: AtomicUsize = AtomicUsize::new(0);
static TARBALL_BYTES: AtomicU64 = AtomicU64::new(0);
static IN_FLIGHT_DOWNLOADS: AtomicUsize = AtomicUsize::new(0);
static PEAK_IN_FLIGHT_DOWNLOADS: AtomicUsize = AtomicUsize::new(0);

/// Returns true only when `NTH_TIMING=1` is set in the environment.
#[inline]
pub fn enabled() -> bool {
    *ENABLED.get_or_init(|| std::env::var("NTH_TIMING").as_deref() == Ok("1"))
}

/// Emit a trace line to stderr when `NTH_TRACE=1` is set.
#[inline]
pub fn trace(args: std::fmt::Arguments<'_>) {
    let enabled = *TRACE.get_or_init(|| std::env::var("NTH_TRACE").as_deref() == Ok("1"));
    if enabled {
        let start = TRACE_START.get_or_init(Instant::now);
        eprintln!("[{:7.3}] {}", start.elapsed().as_secs_f64(), args);
    }
}

/// Start a timer only when `NTH_TIMING=1` is active.
#[inline]
pub fn start() -> Option<Instant> {
    if enabled() {
        Some(Instant::now())
    } else {
        None
    }
}

#[inline]
pub fn add_resolve(started: Option<Instant>) {
    if let Some(t) = started {
        RESOLVE_NS.fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
    }
}

#[inline]
pub fn add_download(started: Option<Instant>) {
    if let Some(t) = started {
        DOWNLOAD_NS.fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
    }
}

#[inline]
pub fn add_extract(started: Option<Instant>) {
    if let Some(t) = started {
        EXTRACT_NS.fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
    }
}

#[inline]
pub fn add_link(started: Option<Instant>) {
    if let Some(t) = started {
        LINK_NS.fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
    }
}

#[inline]
pub fn add_scripts(started: Option<Instant>) {
    if let Some(t) = started {
        SCRIPTS_NS.fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
    }
}

#[inline]
pub fn record_registry_request() {
    if enabled() {
        REGISTRY_REQUESTS.fetch_add(1, Ordering::Relaxed);
    }
}

#[inline]
pub fn record_tarball_download(bytes: u64) {
    if enabled() {
        TARBALL_COUNT.fetch_add(1, Ordering::Relaxed);
        TARBALL_BYTES.fetch_add(bytes, Ordering::Relaxed);
    }
}

/// RAII guard tracking concurrent in-flight tarball downloads.
pub struct DownloadGuard(bool);

impl DownloadGuard {
    #[inline]
    pub fn enter() -> Self {
        if !enabled() {
            return Self(false);
        }
        let current = IN_FLIGHT_DOWNLOADS.fetch_add(1, Ordering::Relaxed) + 1;
        let mut peak = PEAK_IN_FLIGHT_DOWNLOADS.load(Ordering::Relaxed);
        while current > peak {
            match PEAK_IN_FLIGHT_DOWNLOADS.compare_exchange_weak(
                peak,
                current,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => break,
                Err(actual) => peak = actual,
            }
        }
        Self(true)
    }
}

impl Drop for DownloadGuard {
    #[inline]
    fn drop(&mut self) {
        if self.0 {
            IN_FLIGHT_DOWNLOADS.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

fn fmt_secs(ns: u64) -> String {
    format!("{:.3}s", ns as f64 / 1_000_000_000.0)
}

/// Print the timing table to stderr when `NTH_TIMING=1` is set.
pub fn print_report(total_wall: Duration) {
    if !enabled() {
        return;
    }
    let resolve_ns = RESOLVE_NS.load(Ordering::Relaxed);
    let download_ns = DOWNLOAD_NS.load(Ordering::Relaxed);
    let extract_ns = EXTRACT_NS.load(Ordering::Relaxed);
    let link_ns = LINK_NS.load(Ordering::Relaxed);
    let scripts_ns = SCRIPTS_NS.load(Ordering::Relaxed);
    let sum_ns = resolve_ns + download_ns + extract_ns + link_ns + scripts_ns;

    let registry_requests = REGISTRY_REQUESTS.load(Ordering::Relaxed);
    let tarballs = TARBALL_COUNT.load(Ordering::Relaxed);
    let bytes = TARBALL_BYTES.load(Ordering::Relaxed);
    let peak = PEAK_IN_FLIGHT_DOWNLOADS.load(Ordering::Relaxed);

    eprintln!();
    eprintln!("=== NTH_TIMING breakdown ===");
    eprintln!("{:<22} {:>10}", "phase", "time");
    eprintln!("{:<22} {:>10}", "resolve/metadata", fmt_secs(resolve_ns));
    eprintln!("{:<22} {:>10}", "download (sum)", fmt_secs(download_ns));
    eprintln!("{:<22} {:>10}", "extract (sum)", fmt_secs(extract_ns));
    eprintln!("{:<22} {:>10}", "link", fmt_secs(link_ns));
    eprintln!("{:<22} {:>10}", "scripts", fmt_secs(scripts_ns));
    eprintln!("{:<22} {:>10}", "SUM of phases", fmt_secs(sum_ns));
    eprintln!(
        "{:<22} {:>10}",
        "total wall clock",
        format!("{:.3}s", total_wall.as_secs_f64())
    );
    eprintln!("----------------------------");
    eprintln!("{:<26} {}", "registry requests", registry_requests);
    eprintln!("{:<26} {}", "tarballs downloaded", tarballs);
    eprintln!(
        "{:<26} {} ({:.2} MiB)",
        "total bytes downloaded",
        bytes,
        bytes as f64 / (1024.0 * 1024.0)
    );
    eprintln!("{:<26} {}", "peak in-flight downloads", peak);
}

