//! Port of `lib/current-env.js`.
//!
//! FLAG: JS falls back to `process.report.getReport()` when `/usr/bin/ldd` is
//! unreadable. Rust has no process report, so the fallback checks the usual
//! musl loader paths. A system with neither source reports `None`.

use std::sync::OnceLock;

pub fn os() -> String {
    match std::env::consts::OS {
        "linux" => "linux",
        "macos" => "darwin",
        "windows" => "win32",
        "freebsd" => "freebsd",
        "openbsd" => "openbsd",
        "netbsd" => "netbsd",
        "android" => "android",
        "ios" => "darwin",
        other => other,
    }
    .to_string()
}

pub fn cpu() -> String {
    match std::env::consts::ARCH {
        "x86_64" => "x64",
        "x86" => "ia32",
        "aarch64" => "arm64",
        "arm" => "arm",
        "powerpc64" => "ppc64",
        "s390x" => "s390x",
        "riscv64" => "riscv64",
        other => other,
    }
    .to_string()
}

fn family_from_filesystem() -> Option<Option<String>> {
    let content = std::fs::read_to_string("/usr/bin/ldd").ok()?;
    if content.contains("musl") {
        return Some(Some("musl".to_string()));
    }
    if content.contains("GNU C Library") {
        return Some(Some("glibc".to_string()));
    }
    Some(None)
}

fn family_from_loaders() -> Option<String> {
    for path in ["/lib/ld-musl-x86_64.so.1", "/lib/ld-musl-aarch64.so.1"] {
        if std::path::Path::new(path).exists() {
            return Some("musl".to_string());
        }
    }
    if std::path::Path::new("/lib64/ld-linux-x86-64.so.2").exists() {
        return Some("glibc".to_string());
    }
    None
}

static FAMILY: OnceLock<Option<String>> = OnceLock::new();

pub fn libc(os_name: &str) -> Option<String> {
    if os_name != "linux" {
        return None;
    }
    FAMILY
        .get_or_init(|| match family_from_filesystem() {
            Some(family) => family,
            None => family_from_loaders(),
        })
        .clone()
}

/// `devEngines(env)` — the current environment as `devEngines` objects compare it.
pub fn dev_engines(env: &DevEnginesEnv) -> serde_json::Value {
    let os_name = env.os.clone().unwrap_or_else(os);
    let cpu_name = env.cpu.clone().unwrap_or_else(cpu);
    let libc_name = env.libc.clone().or_else(|| libc(&os_name));
    let os_version = env
        .os_version
        .clone()
        .or_else(|| uname_release());
    serde_json::json!({
        "cpu": {"name": cpu_name},
        "libc": {"name": libc_name},
        "os": {"name": os_name, "version": os_version},
        "packageManager": {"name": "npm", "version": env.npm_version},
        "runtime": {"name": "node", "version": env.node_version},
    })
}

#[derive(Debug, Clone, Default)]
pub struct DevEnginesEnv {
    pub os: Option<String>,
    pub cpu: Option<String>,
    pub libc: Option<String>,
    pub os_version: Option<String>,
    pub npm_version: Option<String>,
    pub node_version: Option<String>,
}

fn uname_release() -> Option<String> {
    let uname = std::fs::read_to_string("/proc/sys/kernel/osrelease").ok()?;
    Some(uname.trim().to_string())
}
