//! Port of `lib/utils/is-windows.js`.
//!
//! The JS file computes two module-level booleans from `process.platform`,
//! `process.env.MSYSTEM` and `process.env.TERM`. Rust has no module-init with
//! environment access, so the same expressions are functions of their inputs
//! and there are thin wrappers that read the current [`Process`].

use crate::process::Process;

/// `isGitBashMsystem(msystem)` — `true` for MINGW32/64, UCRT64, CLANG32/64/ARM64.
pub fn is_git_bash_msystem(msystem: Option<&str>) -> bool {
    // /^(MINGW(32|64)|UCRT64|CLANG(32|64|ARM64))$/.test(msystem || '')
    let Some(msystem) = msystem else {
        return false;
    };
    match msystem {
        "MINGW32" | "MINGW64" | "UCRT64" | "CLANG32" | "CLANG64" | "CLANGARM64" => true,
        _ => false,
    }
}

/// `isWindowsShell` — a real Windows shell, i.e. not Git Bash and not Cygwin.
pub fn is_windows_shell(platform: &str, msystem: Option<&str>, term: Option<&str>) -> bool {
    (platform == "win32") && !is_git_bash_msystem(msystem) && term != Some("cygwin")
}

/// Convenience wrapper reading the values from `process`.
pub fn is_windows_shell_process(process: &Process) -> bool {
    is_windows_shell(
        &process.platform,
        process.env_get("MSYSTEM"),
        process.env_get("TERM"),
    )
}

/// Convenience wrapper reading `MSYSTEM` from `process`.
pub fn is_git_bash_msystem_process(process: &Process) -> bool {
    is_git_bash_msystem(process.env_get("MSYSTEM"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_bash_is_not_a_windows_shell() {
        assert!(is_windows_shell("win32", Some("MINGW64"), None) == false);
        assert!(is_windows_shell("win32", None, None));
        assert!(is_windows_shell("win32", None, Some("cygwin")) == false);
        assert!(is_windows_shell("linux", None, None) == false);
    }
}
