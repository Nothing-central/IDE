//! Bridge between the IDE UI and the embedded `nth` package manager.
//!
//! The IDE links `nth` as a Rust library. Install, uninstall, and sync work
//! runs on worker threads through `Nth::install_blocking` and
//! `Nth::uninstall_blocking`. Package search uses `libnthsearch` against the
//! public npm registry. No JavaScript runtime is started by this module.

use crate::app::IdeApp;
use libnthsearch::{SearchItem, SearchOpts};
use nth::api::{InstallReport, InstallRequest, Nth, UninstallRequest};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::thread;

#[derive(Debug, Clone)]
pub struct DependencyInfo {
    pub name: String,
    pub requirement: String,
    pub kind: &'static str,
    pub installed: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ProjectSnapshot {
    pub dir: PathBuf,
    pub has_package_json: bool,
    pub has_lockfile: bool,
    pub package_count: usize,
    pub dependencies: Vec<DependencyInfo>,
}

impl ProjectSnapshot {
    pub fn installed_count(&self) -> usize {
        self.dependencies
            .iter()
            .filter(|dependency| dependency.installed.is_some())
            .count()
    }

    /// A project counts as synced when every direct dependency is installed
    /// and, if it has dependencies, `package-lock.json` exists.
    pub fn is_synced(&self) -> bool {
        self.has_package_json
            && self.installed_count() == self.dependencies.len()
            && (self.dependencies.is_empty() || self.has_lockfile)
    }
}

#[derive(Debug, Clone)]
pub struct PackageHit {
    pub name: String,
    pub version: String,
    pub description: String,
}

pub enum NthEvent {
    InstallFinished {
        root: PathBuf,
        label: String,
        result: Result<String, String>,
        snapshot: ProjectSnapshot,
    },
    SearchFinished {
        query: String,
        result: Result<Vec<PackageHit>, String>,
    },
}

/// Read local project state without touching the network or files.
pub fn read_project_snapshot(root: &Path) -> ProjectSnapshot {
    let mut snapshot = ProjectSnapshot {
        dir: root.to_path_buf(),
        has_lockfile: root.join("package-lock.json").is_file(),
        package_count: count_top_level_packages(root),
        ..ProjectSnapshot::default()
    };
    let Ok(text) = std::fs::read_to_string(root.join("package.json")) else {
        return snapshot;
    };
    snapshot.has_package_json = true;
    let Ok(manifest) = serde_json::from_str::<Value>(&text) else {
        return snapshot;
    };
    for (kind, key) in [
        ("dep", "dependencies"),
        ("dev", "devDependencies"),
        ("opt", "optionalDependencies"),
        ("peer", "peerDependencies"),
    ] {
        let Some(dependencies) = manifest.get(key).and_then(Value::as_object) else {
            continue;
        };
        for (name, requirement) in dependencies {
            snapshot.dependencies.push(DependencyInfo {
                name: name.clone(),
                requirement: requirement.as_str().unwrap_or_default().to_string(),
                kind,
                installed: installed_version(root, name),
            });
        }
    }
    snapshot
}

fn installed_version(root: &Path, name: &str) -> Option<String> {
    let manifest = root.join("node_modules").join(name).join("package.json");
    let text = std::fs::read_to_string(manifest).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    value
        .get("version")
        .and_then(Value::as_str)
        .map(str::to_owned)
}

fn count_top_level_packages(root: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(root.join("node_modules")) else {
        return 0;
    };
    let mut count = 0;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        if name.starts_with('@') {
            if let Ok(scoped) = std::fs::read_dir(entry.path()) {
                count += scoped
                    .flatten()
                    .filter(|child| child.path().is_dir())
                    .count();
            }
        } else if entry.path().is_dir() {
            count += 1;
        }
    }
    count
}

fn format_report(label: &str, report: &InstallReport) -> String {
    if report.is_up_to_date() {
        format!("{label}: up to date")
    } else {
        format!(
            "{label}: {} added, {} changed, {} removed",
            report.added, report.changed, report.removed
        )
    }
}

fn search_hit(item: SearchItem) -> Option<PackageHit> {
    let package = match item {
        SearchItem::Package(package) => package,
        SearchItem::Detailed(detailed) => detailed.package,
    };
    let name = package.fields.get("name")?.as_str()?.to_string();
    let version = package
        .fields
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let description = package
        .fields
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .lines()
        .next()
        .unwrap_or_default()
        .to_string();
    Some(PackageHit {
        name,
        version,
        description,
    })
}

impl IdeApp {
    pub fn refresh_nth_snapshot(&mut self) {
        self.nth_snapshot = read_project_snapshot(&self.project_root);
    }

    pub fn clear_nth_project_state(&mut self) {
        self.nth_error = None;
        self.nth_last_message = None;
        self.pkg_results.clear();
        self.pkg_search_error = None;
        self.pkg_search_sent.clear();
    }

    pub fn toggle_nth_auto_sync(&mut self) {
        self.settings.nth.enable_auto_sync ^= true;
        if !self.settings.nth.enable_auto_sync {
            self.pkg_search_busy = false;
            return;
        }
        if self.nth_snapshot.has_package_json && !self.nth_snapshot.is_synced() && !self.nth_busy {
            self.start_nth_sync("Auto sync");
        }
    }

    pub fn start_nth_sync(&mut self, label: &str) {
        self.start_nth_install(Vec::new(), label);
    }

    pub fn start_nth_install(&mut self, specs: Vec<String>, label: &str) {
        self.start_nth_install_to(specs, label, nth::SaveType::Infer);
    }

    /// Install one or more package specs and write them to the chosen
    /// package.json section (`dependencies`, `devDependencies` or
    /// `optionalDependencies`).
    pub fn start_nth_install_to(
        &mut self,
        specs: Vec<String>,
        label: &str,
        save_type: nth::SaveType,
    ) {
        if !self.settings.nth.enable_auto_sync {
            self.status_message = Some(("nth is off in Settings".into(), true));
            return;
        }
        if self.nth_busy {
            return;
        }
        if specs.is_empty() && !self.nth_snapshot.has_package_json {
            self.nth_error = Some("No package.json in this folder".into());
            return;
        }
        let root = self.project_root.clone();
        let label = label.to_string();
        self.nth_busy = true;
        self.nth_error = None;
        self.nth_last_message = None;
        self.nth_operation = Some(label.clone());
        self.status_message = Some((format!("nth: {label} started"), false));
        let tx = self.nth_tx.clone();
        let label_for_thread = label.clone();
        thread::spawn(move || {
            let nth = Nth::new(root.clone());
            let request = if specs.is_empty() {
                InstallRequest::default()
            } else {
                let mut request = InstallRequest::add(specs);
                request.save_type = save_type;
                request
            };
            let result = nth
                .install_blocking(&request)
                .map(|report| format_report(&label_for_thread, &report))
                .map_err(|error| error.to_string());
            let snapshot = read_project_snapshot(&root);
            let _ = tx.send(NthEvent::InstallFinished {
                root,
                label: label_for_thread,
                result,
                snapshot,
            });
        });
    }

    pub fn start_nth_uninstall(&mut self, name: String) {
        if !self.settings.nth.enable_auto_sync {
            self.status_message = Some(("nth is off in Settings".into(), true));
            return;
        }
        if self.nth_busy {
            return;
        }
        let root = self.project_root.clone();
        let label = format!("Remove {name}");
        self.nth_busy = true;
        self.nth_error = None;
        self.nth_last_message = None;
        self.nth_operation = Some(label.clone());
        self.status_message = Some((format!("nth: {label} started"), false));
        let tx = self.nth_tx.clone();
        let label_for_thread = label.clone();
        thread::spawn(move || {
            let nth = Nth::new(root.clone());
            let request = UninstallRequest::remove([name]);
            let result = nth
                .uninstall_blocking(&request)
                .map(|report| format_report(&label_for_thread, &report))
                .map_err(|error| error.to_string());
            let snapshot = read_project_snapshot(&root);
            let _ = tx.send(NthEvent::InstallFinished {
                root,
                label: label_for_thread,
                result,
                snapshot,
            });
        });
    }

    pub fn start_nth_search(&mut self) {
        let query = self.pkg_query.trim().to_string();
        if query.is_empty() || self.pkg_search_busy || !self.settings.nth.enable_auto_sync {
            return;
        }
        self.pkg_search_busy = true;
        self.pkg_search_error = None;
        self.pkg_results.clear();
        self.pkg_search_sent = query.clone();
        let tx = self.nth_tx.clone();
        let query_for_thread = query.clone();
        thread::spawn(move || {
            let result = (|| -> Result<Vec<PackageHit>, String> {
                let runtime = tokio::runtime::Builder::new_multi_thread()
                    .enable_all()
                    .build()
                    .map_err(|error| error.to_string())?;
                let opts = SearchOpts {
                    limit: Some(15),
                    ..SearchOpts::default()
                };
                let items = runtime
                    .block_on(libnthsearch::search(query_for_thread.clone(), &opts))
                    .map_err(|error| error.to_string())?;
                Ok(items.into_iter().filter_map(search_hit).collect())
            })();
            let _ = tx.send(NthEvent::SearchFinished { query, result });
        });
    }

    pub fn poll_nth(&mut self) {
        while let Ok(event) = self.nth_rx.try_recv() {
            match event {
                NthEvent::InstallFinished {
                    root,
                    label,
                    result,
                    snapshot,
                } => {
                    self.nth_busy = false;
                    self.nth_operation = None;
                    if root != self.project_root {
                        continue;
                    }
                    self.nth_snapshot = snapshot;
                    match result {
                        Ok(message) => {
                            self.nth_error = None;
                            self.nth_last_message = Some(message.clone());
                            self.status_message = Some((message, false));
                        }
                        Err(error) => {
                            self.nth_error = Some(error.clone());
                            self.status_message = Some((format!("{label} failed: {error}"), true));
                        }
                    }
                }
                NthEvent::SearchFinished { query, result } => {
                    if self.pkg_search_sent == query {
                        self.pkg_search_busy = false;
                        if !self.settings.nth.enable_auto_sync {
                            continue;
                        }
                        if self.pkg_query.trim() == query {
                            match result {
                                Ok(hits) => {
                                    self.pkg_results = hits;
                                    self.pkg_search_error = None;
                                }
                                Err(error) => {
                                    self.pkg_results.clear();
                                    self.pkg_search_error = Some(error);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_project(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("ide-nth-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn snapshot_reads_dependencies_installed_versions_and_lockfile() {
        let root = temp_project("snapshot");
        std::fs::create_dir_all(root.join("node_modules/demo")).unwrap();
        std::fs::write(
            root.join("package.json"),
            r#"{"dependencies":{"demo":"^1.0.0","missing":"^2.0.0"},"devDependencies":{"tool":"^3.0.0"}}"#,
        )
        .unwrap();
        std::fs::write(
            root.join("node_modules/demo/package.json"),
            r#"{"name":"demo","version":"1.2.3"}"#,
        )
        .unwrap();
        std::fs::write(root.join("package-lock.json"), "{}").unwrap();

        let snapshot = read_project_snapshot(&root);
        assert!(snapshot.has_package_json);
        assert!(snapshot.has_lockfile);
        assert_eq!(snapshot.dependencies.len(), 3);
        assert_eq!(snapshot.installed_count(), 1);
        assert_eq!(snapshot.package_count, 1);
        assert!(!snapshot.is_synced());
        let demo = snapshot
            .dependencies
            .iter()
            .find(|dependency| dependency.name == "demo")
            .unwrap();
        assert_eq!(demo.installed.as_deref(), Some("1.2.3"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn snapshot_without_package_json_is_not_synced() {
        let root = temp_project("empty");
        let snapshot = read_project_snapshot(&root);
        assert!(!snapshot.has_package_json);
        assert!(!snapshot.is_synced());
        assert!(snapshot.dependencies.is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }
}
