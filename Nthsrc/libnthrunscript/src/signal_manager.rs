// signal_manager.rs
// (was signal-manager.js)

use std::sync::{Arc, Mutex};
use tokio::process::Child;
use tokio::signal::unix::{signal, SignalKind};

// JS uses a module-level Set and a boolean — Rust uses a shared Arc<Mutex<...>>
// so the signal handler task and the add() callers can both touch it safely.
// CHANGED: JS installs/removes process.on listeners dynamically as procs are
// added/removed. In Rust we spawn one background task per signal kind that
// lives for the process lifetime and forwards to whatever is in the set at
// that moment. Behavior is equivalent — signals are forwarded to all running
// children — but the listener is never "removed" the way JS does it.
// Flagged: this means the signal task stays alive even with no children, which
// is harmless but differs from JS's cleanup behavior.

// NOTE: unix-only. SIGINT/SIGTERM do not exist on Windows.
// FLAGGED: Windows support would need a separate impl using
// tokio::signal::ctrl_c() for the Ctrl-C case; SIGTERM has no Windows equivalent.
// Not ported — flagged, not silently dropped.

#[cfg(unix)]
static RUNNING_PROCS: once_cell::sync::Lazy<Arc<Mutex<Vec<u32>>>> =
    once_cell::sync::Lazy::new(|| Arc::new(Mutex::new(Vec::new())));

#[cfg(unix)]
static HANDLERS_INSTALLED: once_cell::sync::Lazy<Mutex<bool>> =
    once_cell::sync::Lazy::new(|| Mutex::new(false));

#[cfg(unix)]
#[allow(dead_code)]
fn forward_signal(sig: SignalKind) {
    let pids = RUNNING_PROCS.lock().unwrap().clone();
    for pid in pids {
        unsafe {
            libc::kill(pid as libc::pid_t, sig.as_raw_value());
        }
    }
}

#[cfg(unix)]
fn setup_listeners() {
    let procs_sigint = Arc::clone(&RUNNING_PROCS);
    let procs_sigterm = Arc::clone(&RUNNING_PROCS);

    tokio::spawn(async move {
        let mut sigint = signal(SignalKind::interrupt()).expect("failed to install SIGINT handler");
        loop {
            sigint.recv().await;
            let pids = procs_sigint.lock().unwrap().clone();
            for pid in pids {
                unsafe { libc::kill(pid as libc::pid_t, libc::SIGINT); }
            }
        }
    });

    tokio::spawn(async move {
        let mut sigterm = signal(SignalKind::terminate()).expect("failed to install SIGTERM handler");
        loop {
            sigterm.recv().await;
            let pids = procs_sigterm.lock().unwrap().clone();
            for pid in pids {
                unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM); }
            }
        }
    });
}

// Called from run_script_pkg.rs when stdio == inherit, same as JS's signalManager.add(p.process)
// Takes the Child so we can get its pid and register an on-exit cleanup.
#[cfg(unix)]
pub fn add(child: &Child) {
    let pid = match child.id() {
        Some(id) => id,
        None => return, // child already exited
    };

    {
        let mut procs = RUNNING_PROCS.lock().unwrap();
        procs.push(pid);
    }

    {
        let mut installed = HANDLERS_INSTALLED.lock().unwrap();
        if !*installed {
            setup_listeners();
            *installed = true;
        }
    }

    // JS: proc.once('exit', () => { runningProcs.delete(proc); cleanupListeners() })
    // In Rust we can't attach a callback to Child directly — run_script_pkg.rs
    // must call signal_manager::remove(pid) after awaiting the child.
    // FLAGGED: this is a small API difference — callers must remember to call remove().
}

#[cfg(unix)]
pub fn remove(pid: u32) {
    let mut procs = RUNNING_PROCS.lock().unwrap();
    procs.retain(|&p| p != pid);
}
