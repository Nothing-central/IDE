// opts.rs
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::OnceLock;

static CACHED_CONFIG: OnceLock<HashMap<String, HashMap<String, String>>> = OnceLock::new();

fn git_config_path() -> PathBuf {
    // FLAG: the JS uses `os.homedir()`. There is no `dirs` crate in the
    // workspace, so HOME (unix) / USERPROFILE (windows) is used.
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_default()
        .join(".gitconfig")
}

pub fn load_git_config() -> &'static HashMap<String, HashMap<String, String>> {
    CACHED_CONFIG.get_or_init(|| {
        let path = git_config_path();
        if !path.exists() {
            return HashMap::new();
        }
        match fs::read_to_string(&path) {
            Ok(content) => parse_ini(&content),
            Err(_) => HashMap::new(),
        }
    })
}

fn parse_ini(content: &str) -> HashMap<String, HashMap<String, String>> {
    // NOTE: stub — always returns empty. Needs real INI parser (e.g. rust-ini).
    let _ = content;
    HashMap::new()
}

pub struct GitConfigFlags {
    pub ssh_command_set_in_config: bool,
    pub askpass_set_in_config: bool,
}

pub fn check_git_configs() -> GitConfigFlags {
    let config = load_git_config();
    let core = config.get("core");
    GitConfigFlags {
        ssh_command_set_in_config: core.and_then(|c| c.get("sshCommand")).is_some(),
        askpass_set_in_config: core.and_then(|c| c.get("askpass")).is_some(),
    }
}

// CHANGED: renamed from SpawnOpts -> GitSpawnOpts to avoid collision with
// spawn.rs's SpawnOpts. This is the output of make_opts, consumed by run_process.
#[derive(Clone)]
#[allow(dead_code)]
pub struct GitSpawnOpts {
    pub stdio_string: bool,
    pub shell: bool,
    pub env: Option<HashMap<String, String>>,
    pub cwd: Option<String>,
}

// CHANGED: takes (cwd, env) directly instead of &SpawnOpts to avoid circular
// import (opts.rs <- spawn.rs <- opts.rs). Same two fields, passed explicitly.
pub fn make_opts(cwd: Option<String>, env: Option<HashMap<String, String>>) -> GitSpawnOpts {
    let ssh_command_set_in_env = std::env::var("GIT_SSH_COMMAND").is_ok();
    let askpass_set_in_env = std::env::var("GIT_ASKPASS").is_ok();
    let flags = check_git_configs();

    let mut final_git_env: HashMap<String, String> = HashMap::new();
    if !(askpass_set_in_env || flags.askpass_set_in_config) {
        final_git_env.insert("GIT_ASKPASS".to_string(), "echo".to_string());
    }
    if !(ssh_command_set_in_env || flags.ssh_command_set_in_config) {
        final_git_env.insert(
            "GIT_SSH_COMMAND".to_string(),
            "ssh -oStrictHostKeyChecking=accept-new".to_string(),
        );
    }

    let resolved_env = match env {
        Some(e) => e,
        None => {
            let mut merged: HashMap<String, String> = std::env::vars().collect();
            merged.extend(final_git_env);
            merged
        }
    };

    GitSpawnOpts {
        stdio_string: true,
        shell: false,
        env: Some(resolved_env),
        cwd,
    }
}
