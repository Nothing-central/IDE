//! Find Node.js and report it to `nth` through `NTH_PROCESS_VERSION`.

use std::path::PathBuf;
use std::process::Command;

pub const INSTALL_NODE_MESSAGE: &str = "Node.js was not found. Install Node.js 18 or newer from https://nodejs.org, then restart the IDE. Node is needed for package scripts, npx and the embedded nth tool.";

#[derive(Clone, Debug, Default)]
pub struct NodeInfo {
    pub available: bool,
    pub program: Option<PathBuf>,
    pub version: Option<String>,
}

/// Look up an executable on PATH.
pub fn find_program(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let extensions: Vec<String> = program_extensions();
    for dir in std::env::split_paths(&path) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        for extension in &extensions {
            let candidate = dir.join(format!("{name}{extension}"));
            if is_executable(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

fn program_extensions() -> Vec<String> {
    #[cfg(windows)]
    {
        let mut list = vec![".exe".to_string(), ".cmd".to_string(), ".bat".to_string()];
        if let Ok(pathext) = std::env::var("PATHEXT") {
            for ext in pathext.split(';') {
                let ext = ext.trim().to_ascii_lowercase();
                if !ext.is_empty() && !list.contains(&ext) {
                    list.push(ext);
                }
            }
        }
        list
    }
    #[cfg(not(windows))]
    {
        vec![String::new()]
    }
}

fn is_executable(path: &std::path::Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Find `node` and read `node --version`.
pub fn detect_node() -> NodeInfo {
    let Some(program) = find_program("node") else {
        return NodeInfo::default();
    };
    match Command::new(&program).arg("--version").output() {
        Ok(output) if output.status.success() => {
            let version = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if version.is_empty() {
                NodeInfo {
                    available: false,
                    program: Some(program),
                    version: None,
                }
            } else {
                NodeInfo {
                    available: true,
                    program: Some(program),
                    version: Some(version),
                }
            }
        }
        _ => NodeInfo {
            available: false,
            program: Some(program),
            version: None,
        },
    }
}

/// Set `NTH_PROCESS_VERSION` from the detected Node version so embedded
/// `nth` reports the real Node version. Returns the version when it was set.
pub fn apply_node_version(info: &NodeInfo) -> Option<String> {
    let version = info.version.as_ref()?;
    if info.available {
        std::env::set_var("NTH_PROCESS_VERSION", version);
        Some(version.clone())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_sh_on_path() {
        #[cfg(unix)]
        assert!(find_program("sh").is_some());
    }

    #[test]
    fn apply_sets_version_only_when_available() {
        let info = NodeInfo {
            available: true,
            program: None,
            version: Some("v20.15.1".to_string()),
        };
        assert_eq!(apply_node_version(&info).as_deref(), Some("v20.15.1"));
        let missing = NodeInfo::default();
        assert_eq!(apply_node_version(&missing), None);
    }
}
