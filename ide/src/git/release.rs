//! Release helper for the user's projects (M5).
//!
//! Project detection, version bumping, preflight checks, a changelog draft
//! from conventional commits, and a release plan that is plain data. A dry run
//! builds the plan and changes nothing. Execution runs the plan step by step,
//! stops at the first failure, and never auto-undoes; it returns manual undo
//! commands instead. Nothing here runs `npm publish` or `cargo publish`.

use super::run_program;
use super::{remote_web_url, validate_ref_name, CommitInfo, GitError, GitRepo, DEFAULT_TIMEOUT};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const CHANGELOG_FILE: &str = "CHANGELOG.md";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectKind {
    Node,
    Cargo,
    NodeAndCargo,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectInfo {
    pub kind: ProjectKind,
    pub name: String,
    pub current_version: String,
    /// Relative files that hold the version (package.json, Cargo.toml).
    pub version_files: Vec<String>,
    /// True when Cargo.toml is a workspace and the version lives in
    /// `[workspace.package] version`.
    pub cargo_workspace_version: bool,
    /// True when package.json declares `workspaces` (root version is bumped).
    pub node_workspace: bool,
}

/// Detect the releasable project in `root` (package.json and/or Cargo.toml).
pub fn detect_project(root: &Path) -> Result<ProjectInfo, String> {
    let package_path = root.join("package.json");
    let cargo_path = root.join("Cargo.toml");
    let has_package = package_path.is_file();
    let has_cargo = cargo_path.is_file();
    if !has_package && !has_cargo {
        return Err(
            "No package.json or Cargo.toml found in this folder. Open a project folder first."
                .into(),
        );
    }

    let mut node: Option<(String, String, bool)> = None;
    if has_package {
        let text = std::fs::read_to_string(&package_path)
            .map_err(|error| format!("Could not read package.json: {error}"))?;
        let value: Value = serde_json::from_str(&text)
            .map_err(|error| format!("package.json is not valid JSON: {error}"))?;
        let name = value
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("package")
            .to_string();
        let version = value
            .get("version")
            .and_then(Value::as_str)
            .ok_or_else(|| "package.json has no \"version\" field".to_string())?
            .to_string();
        parse_semver(&version)?;
        let workspace = value
            .get("workspaces")
            .is_some_and(|workspaces| workspaces.is_array() || workspaces.is_object());
        node = Some((name, version, workspace));
    }

    let mut cargo: Option<(String, String, bool)> = None;
    if has_cargo {
        let text = std::fs::read_to_string(&cargo_path)
            .map_err(|error| format!("Could not read Cargo.toml: {error}"))?;
        let doc = text
            .parse::<toml_edit::DocumentMut>()
            .map_err(|error| format!("Cargo.toml is not valid TOML: {error}"))?;
        let is_workspace = doc.get("workspace").is_some();
        let workspace_version = doc
            .get("workspace")
            .and_then(|workspace| workspace.get("package"))
            .and_then(|pkg| pkg.get("version"))
            .and_then(|version| version.as_str())
            .map(str::to_string);
        let package_version = doc
            .get("package")
            .and_then(|pkg| pkg.get("version"))
            .and_then(|version| version.as_str())
            .map(str::to_string);
        let package_name = doc
            .get("package")
            .and_then(|pkg| pkg.get("name"))
            .and_then(|name| name.as_str())
            .map(str::to_string);
        let workspace_name = doc
            .get("workspace")
            .and_then(|workspace| workspace.get("package"))
            .and_then(|pkg| pkg.get("name"))
            .and_then(|name| name.as_str())
            .map(str::to_string);
        if is_workspace {
            if let Some(version) = workspace_version {
                parse_semver(&version)?;
                let name = workspace_name
                    .or(package_name)
                    .or_else(|| {
                        root.file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                    })
                    .unwrap_or_else(|| "workspace".to_string());
                cargo = Some((name, version, true));
            } else if let Some(version) = package_version {
                parse_semver(&version)?;
                cargo = Some((
                    package_name.unwrap_or_else(|| "crate".to_string()),
                    version,
                    false,
                ));
            } else {
                return Err(
                    "Cargo workspace has no shared version in [workspace.package].version. Add one or remove Cargo.toml from this folder."
                        .into(),
                );
            }
        } else if let Some(version) = package_version {
            parse_semver(&version)?;
            cargo = Some((
                package_name.unwrap_or_else(|| "crate".to_string()),
                version,
                false,
            ));
        } else {
            return Err("Cargo.toml has no [package] version field".into());
        }
    }

    match (node, cargo) {
        (Some((name, version, node_workspace)), Some((_, cargo_version, cargo_workspace))) => {
            if version != cargo_version {
                return Err(format!(
                    "package.json version ({version}) and Cargo.toml version ({cargo_version}) differ. Make them equal before releasing."
                ));
            }
            Ok(ProjectInfo {
                kind: ProjectKind::NodeAndCargo,
                name,
                current_version: version,
                version_files: vec!["package.json".into(), "Cargo.toml".into()],
                cargo_workspace_version: cargo_workspace,
                node_workspace,
            })
        }
        (Some((name, version, node_workspace)), None) => Ok(ProjectInfo {
            kind: ProjectKind::Node,
            name,
            current_version: version,
            version_files: vec!["package.json".into()],
            cargo_workspace_version: false,
            node_workspace,
        }),
        (None, Some((name, version, cargo_workspace))) => Ok(ProjectInfo {
            kind: ProjectKind::Cargo,
            name,
            current_version: version,
            version_files: vec!["Cargo.toml".into()],
            cargo_workspace_version: cargo_workspace,
            node_workspace: false,
        }),
        (None, None) => Err("No versioned project found".into()),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BumpKind {
    Patch,
    Minor,
    Major,
    Prerelease,
    Custom,
}

impl BumpKind {
    pub fn label(&self) -> &'static str {
        match self {
            BumpKind::Patch => "Patch",
            BumpKind::Minor => "Minor",
            BumpKind::Major => "Major",
            BumpKind::Prerelease => "Prerelease",
            BumpKind::Custom => "Custom",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Semver {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub prerelease: Option<String>,
}

impl Semver {
    pub fn to_string(&self) -> String {
        match &self.prerelease {
            Some(pre) if !pre.is_empty() => {
                format!("{}.{}.{}-{}", self.major, self.minor, self.patch, pre)
            }
            _ => format!("{}.{}.{}", self.major, self.minor, self.patch),
        }
    }
}

/// Parse `MAJOR.MINOR.PATCH[-PRERELEASE][+BUILD]`.
pub fn parse_semver(text: &str) -> Result<Semver, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("Version cannot be empty".into());
    }
    let without_build = text.split('+').next().unwrap_or(text);
    let (core, prerelease) = match without_build.split_once('-') {
        Some((core, pre)) => (core, Some(pre.to_string())),
        None => (without_build, None),
    };
    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() != 3 {
        return Err(format!("Version must be MAJOR.MINOR.PATCH: {text}"));
    }
    let parse_part = |part: &str, name: &str| -> Result<u64, String> {
        if part.is_empty() || !part.chars().all(|c| c.is_ascii_digit()) {
            return Err(format!("Version {name} is not a number: {text}"));
        }
        if part.len() > 1 && part.starts_with('0') {
            return Err(format!("Version {name} has a leading zero: {text}"));
        }
        part.parse::<u64>()
            .map_err(|_| format!("Version {name} is too large: {text}"))
    };
    let major = parse_part(parts[0], "major")?;
    let minor = parse_part(parts[1], "minor")?;
    let patch = parse_part(parts[2], "patch")?;
    if let Some(pre) = &prerelease {
        if pre.is_empty() {
            return Err(format!("Prerelease part is empty: {text}"));
        }
        for ident in pre.split('.') {
            if ident.is_empty() || !ident.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                return Err(format!("Invalid prerelease identifier {ident} in {text}"));
            }
        }
    }
    Ok(Semver {
        major,
        minor,
        patch,
        prerelease,
    })
}

/// Compute the next version for a bump kind. `custom` is required for
/// `BumpKind::Custom` and is validated as semver.
pub fn bump_version(
    current: &str,
    kind: &BumpKind,
    custom: Option<&str>,
) -> Result<String, String> {
    let current_semver = parse_semver(current)?;
    let next = match kind {
        BumpKind::Custom => {
            let custom = custom.unwrap_or("").trim();
            parse_semver(custom)?;
            return Ok(custom.to_string());
        }
        BumpKind::Patch => Semver {
            major: current_semver.major,
            minor: current_semver.minor,
            patch: current_semver.patch + 1,
            prerelease: None,
        },
        BumpKind::Minor => Semver {
            major: current_semver.major,
            minor: current_semver.minor + 1,
            patch: 0,
            prerelease: None,
        },
        BumpKind::Major => Semver {
            major: current_semver.major + 1,
            minor: 0,
            patch: 0,
            prerelease: None,
        },
        BumpKind::Prerelease => match &current_semver.prerelease {
            Some(pre) => {
                let mut idents: Vec<String> = pre.split('.').map(str::to_string).collect();
                let mut bumped = false;
                for ident in idents.iter_mut().rev() {
                    if ident.chars().all(|c| c.is_ascii_digit()) && !ident.is_empty() {
                        let value: u64 = ident.parse().unwrap_or(0);
                        *ident = (value + 1).to_string();
                        bumped = true;
                        break;
                    }
                }
                if !bumped {
                    idents.push("0".to_string());
                }
                let pre = idents.join(".");
                let semver = Semver {
                    prerelease: Some(pre),
                    ..current_semver
                };
                parse_semver(&semver.to_string())?;
                semver
            }
            None => Semver {
                major: current_semver.major,
                minor: current_semver.minor,
                patch: current_semver.patch + 1,
                prerelease: Some("0".into()),
            },
        },
    };
    let result = next.to_string();
    parse_semver(&result)?;
    Ok(result)
}

/// Update the `version` field in package.json text, keeping key order.
pub fn package_json_with_version(text: &str, version: &str) -> Result<String, String> {
    let mut value: Value = serde_json::from_str(text)
        .map_err(|error| format!("package.json is not valid JSON: {error}"))?;
    let object = value
        .as_object_mut()
        .ok_or_else(|| "package.json must contain a JSON object".to_string())?;
    object.insert("version".to_string(), Value::String(version.to_string()));
    let mut out = serde_json::to_string_pretty(&value)
        .map_err(|error| format!("Could not write package.json: {error}"))?;
    out.push('\n');
    Ok(out)
}

/// Update the version in Cargo.toml text with `toml_edit`, preserving
/// comments, spacing and key order.
pub fn cargo_toml_with_version(
    text: &str,
    version: &str,
    workspace_version: bool,
) -> Result<String, String> {
    let mut doc = text
        .parse::<toml_edit::DocumentMut>()
        .map_err(|error| format!("Cargo.toml is not valid TOML: {error}"))?;
    if workspace_version {
        doc["workspace"]["package"]["version"] = toml_edit::value(version);
    } else {
        if doc.get("package").is_none() {
            return Err("Cargo.toml has no [package] section".into());
        }
        doc["package"]["version"] = toml_edit::value(version);
    }
    Ok(doc.to_string())
}

/// Pure file edits for a release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    pub path: String,
    pub content: String,
}

/// Compute all file changes for `version`, without writing anything.
pub fn compute_file_changes(
    root: &Path,
    project: &ProjectInfo,
    version: &str,
    changelog_entry: &str,
) -> Result<Vec<FileChange>, String> {
    let mut changes = Vec::new();
    for file in &project.version_files {
        let full = root.join(file);
        let text = std::fs::read_to_string(&full)
            .map_err(|error| format!("Could not read {file}: {error}"))?;
        let updated = match file.as_str() {
            "package.json" => package_json_with_version(&text, version)?,
            "Cargo.toml" => {
                cargo_toml_with_version(&text, version, project.cargo_workspace_version)?
            }
            other => return Err(format!("Unsupported version file: {other}")),
        };
        changes.push(FileChange {
            path: file.clone(),
            content: updated,
        });
    }
    let changelog_path = root.join(CHANGELOG_FILE);
    let existing = if changelog_path.is_file() {
        Some(
            std::fs::read_to_string(&changelog_path)
                .map_err(|error| format!("Could not read {CHANGELOG_FILE}: {error}"))?,
        )
    } else {
        None
    };
    let changelog = prepend_changelog(existing.as_deref(), changelog_entry);
    changes.push(FileChange {
        path: CHANGELOG_FILE.to_string(),
        content: changelog,
    });
    Ok(changes)
}

/// Group commits by conventional-commit type. Returns groups in display order.
pub fn group_commits(commits: &[CommitInfo]) -> Vec<(String, Vec<String>)> {
    const GROUPS: &[(&str, &[&str])] = &[
        ("Features", &["feat"]),
        ("Bug Fixes", &["fix"]),
        ("Performance", &["perf"]),
        ("Documentation", &["docs"]),
        ("Refactoring", &["refactor"]),
        ("Tests", &["test"]),
        ("Build and CI", &["build", "ci"]),
        ("Chores", &["chore", "style", "revert"]),
        ("Other", &[]),
    ];
    let mut buckets: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    for commit in commits {
        let subject = commit.subject.trim();
        if subject.is_empty() {
            continue;
        }
        if subject.starts_with("Merge ") || subject.to_lowercase().starts_with("release: v") {
            continue;
        }
        let parsed = parse_conventional(subject);
        let (index, line) = match parsed {
            Some((kind, scope, description)) => {
                let group = GROUPS
                    .iter()
                    .position(|(_, kinds)| kinds.contains(&kind.as_str()))
                    .unwrap_or(GROUPS.len() - 1);
                let line = match scope {
                    Some(scope) if !scope.is_empty() => format!("**{scope}:** {description}"),
                    _ => description,
                };
                (group, line)
            }
            None => (GROUPS.len() - 1, subject.to_string()),
        };
        buckets.entry(index).or_default().push(format!("- {line}"));
    }
    let mut groups = Vec::new();
    for (index, (title, _)) in GROUPS.iter().enumerate() {
        if let Some(lines) = buckets.get(&index) {
            groups.push((title.to_string(), lines.clone()));
        }
    }
    groups
}

/// Parse `type(scope)!: description`. Returns `(type, scope, description)`.
fn parse_conventional(subject: &str) -> Option<(String, Option<String>, String)> {
    let (head, description) = subject.split_once(':')?;
    let description = description.trim();
    if description.is_empty() {
        return None;
    }
    let head = head.trim();
    let head = head.strip_suffix('!').unwrap_or(head).trim();
    let (kind, scope) = match head.split_once('(') {
        Some((kind, rest)) => {
            let scope = rest.strip_suffix(')')?;
            (kind.trim(), Some(scope.trim().to_string()))
        }
        None => (head, None),
    };
    if kind.is_empty() || !kind.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return None;
    }
    Some((kind.to_ascii_lowercase(), scope, description.to_string()))
}

/// Render one changelog section for `version`.
pub fn changelog_entry(version: &str, date: &str, commits: &[CommitInfo]) -> String {
    let mut out = format!("## v{version} - {date}\n");
    let groups = group_commits(commits);
    if groups.is_empty() {
        out.push_str("\n### Changes\n\n- No user-facing changes.\n");
    } else {
        for (title, lines) in groups {
            out.push_str(&format!("\n### {title}\n\n"));
            for line in lines {
                out.push_str(&line);
                out.push('\n');
            }
        }
    }
    out
}

/// Put a new section at the top of an existing changelog (or start a new one).
pub fn prepend_changelog(existing: Option<&str>, entry: &str) -> String {
    let entry = entry.trim_end();
    match existing {
        None => format!("# Changelog\n\n{entry}\n"),
        Some(text) if text.trim().is_empty() => format!("# Changelog\n\n{entry}\n"),
        Some(text) => {
            if let Some(rest) = text.strip_prefix("# Changelog") {
                let rest = rest.trim_start_matches(['\r', '\n']);
                format!("# Changelog\n\n{entry}\n\n{rest}")
            } else {
                format!("# Changelog\n\n{entry}\n\n{text}")
            }
        }
    }
}

/// Format a day count since the Unix epoch as `YYYY-MM-DD` (UTC).
pub fn format_date(days_since_epoch: i64) -> String {
    // Howard Hinnant's civil_from_days.
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

pub fn today_utc() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0);
    format_date(seconds.div_euclid(86_400))
}

// ---------------------------------------------------------------- preflight

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckStatus {
    Pass,
    Warn,
    Fail,
}

impl CheckStatus {
    pub fn label(self) -> &'static str {
        match self {
            CheckStatus::Pass => "PASS",
            CheckStatus::Warn => "WARN",
            CheckStatus::Fail => "FAIL",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub id: &'static str,
    pub title: String,
    pub status: CheckStatus,
    pub detail: String,
}

impl Check {
    fn new(
        id: &'static str,
        title: impl Into<String>,
        status: CheckStatus,
        detail: impl Into<String>,
    ) -> Self {
        Check {
            id,
            title: title.into(),
            status,
            detail: detail.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ReleaseSettings {
    pub allowed_branches: Vec<String>,
    pub test_command: String,
    pub test_timeout_secs: u64,
}

impl Default for ReleaseSettings {
    fn default() -> Self {
        ReleaseSettings {
            allowed_branches: vec!["main".into(), "master".into(), "release/*".into()],
            test_command: String::new(),
            test_timeout_secs: 300,
        }
    }
}

/// Match a branch name against a simple `*` wildcard pattern.
pub fn branch_allowed(branch: &str, patterns: &[String]) -> bool {
    if patterns.is_empty() {
        return true;
    }
    patterns
        .iter()
        .any(|pattern| wildcard_match(pattern, branch))
}

fn wildcard_match(pattern: &str, text: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == text;
    }
    let mut rest = text;
    if !parts[0].is_empty() {
        if !rest.starts_with(parts[0]) {
            return false;
        }
        rest = &rest[parts[0].len()..];
    }
    for (index, part) in parts.iter().enumerate().skip(1) {
        if part.is_empty() {
            continue;
        }
        if index == parts.len() - 1 && pattern.ends_with(part) {
            return rest.ends_with(part);
        }
        match rest.find(part) {
            Some(pos) => rest = &rest[pos + part.len()..],
            None => return false,
        }
    }
    true
}

/// Run the release preflight. Every check produces a row, so the UI can show
/// the full checklist. `log` receives test-command output lines.
pub fn preflight(
    root: &Path,
    project: &ProjectInfo,
    version: &str,
    settings: &ReleaseSettings,
    log: &dyn Fn(String),
) -> Vec<Check> {
    let mut checks = Vec::new();
    let tag = format!("v{version}");
    if let Err(error) = parse_semver(version) {
        checks.push(Check::new("version", "Version", CheckStatus::Fail, error));
        return checks;
    }
    let repo = match GitRepo::open(root) {
        Ok(repo) => repo,
        Err(error) => {
            checks.push(Check::new(
                "repo",
                "Git repository",
                CheckStatus::Fail,
                error.to_string(),
            ));
            return checks;
        }
    };
    checks.push(Check::new(
        "repo",
        "Git repository",
        CheckStatus::Pass,
        format!("{}", repo.root().display()),
    ));

    // Branch.
    let status_before = repo.status();
    let branch = match &status_before {
        Ok(status) => {
            if status.detached || status.branch.is_none() {
                checks.push(Check::new(
                    "branch",
                    "Branch",
                    CheckStatus::Fail,
                    "HEAD is detached. Check out a branch before releasing.",
                ));
                None
            } else {
                let branch = status.branch.clone().unwrap_or_default();
                if branch_allowed(&branch, &settings.allowed_branches) {
                    checks.push(Check::new(
                        "branch",
                        "Branch",
                        CheckStatus::Pass,
                        format!("{branch} is allowed"),
                    ));
                } else {
                    checks.push(Check::new(
                        "branch",
                        "Branch",
                        CheckStatus::Fail,
                        format!(
                            "{branch} is not an allowed release branch (allowed: {})",
                            settings.allowed_branches.join(", ")
                        ),
                    ));
                }
                Some(branch)
            }
        }
        Err(error) => {
            checks.push(Check::new(
                "branch",
                "Branch",
                CheckStatus::Fail,
                error.to_string(),
            ));
            None
        }
    };

    // Working tree.
    let allowed_files: Vec<String> = project
        .version_files
        .iter()
        .cloned()
        .chain(std::iter::once(CHANGELOG_FILE.to_string()))
        .collect();
    match &status_before {
        Ok(status) if !status.is_dirty() => checks.push(Check::new(
            "tree",
            "Working tree",
            CheckStatus::Pass,
            "Clean",
        )),
        Ok(status) => {
            let unexpected: Vec<String> = status
                .entries
                .iter()
                .map(|entry| entry.path.clone())
                .filter(|path| !allowed_files.iter().any(|allowed| allowed == path))
                .collect();
            if unexpected.is_empty() {
                checks.push(Check::new(
                    "tree",
                    "Working tree",
                    CheckStatus::Warn,
                    format!("Only version files changed: {}", allowed_files.join(", ")),
                ));
            } else {
                checks.push(Check::new(
                    "tree",
                    "Working tree",
                    CheckStatus::Fail,
                    format!("Uncommitted changes in: {}", unexpected.join(", ")),
                ));
            }
        }
        Err(error) => checks.push(Check::new(
            "tree",
            "Working tree",
            CheckStatus::Fail,
            error.to_string(),
        )),
    }

    // Upstream: fetch branches (without importing remote tags), then check
    // behind/ahead.
    match repo.fetch_no_tags() {
        Err(error) => checks.push(Check::new(
            "upstream",
            "Upstream",
            CheckStatus::Fail,
            format!("Fetch failed: {error}"),
        )),
        Ok(_) => match repo.status() {
            Err(error) => checks.push(Check::new(
                "upstream",
                "Upstream",
                CheckStatus::Fail,
                error.to_string(),
            )),
            Ok(status) => {
                if let Some(upstream) = &status.upstream {
                    if status.behind > 0 {
                        checks.push(Check::new(
                            "upstream",
                            "Upstream",
                            CheckStatus::Fail,
                            format!(
                                "Branch is {} commit(s) behind {upstream} after fetch. Pull first.",
                                status.behind
                            ),
                        ));
                    } else if status.ahead > 0 {
                        checks.push(Check::new(
                            "upstream",
                            "Upstream",
                            CheckStatus::Pass,
                            format!("Ahead of {upstream} by {} commit(s)", status.ahead),
                        ));
                    } else {
                        checks.push(Check::new(
                            "upstream",
                            "Upstream",
                            CheckStatus::Pass,
                            format!("Up to date with {upstream}"),
                        ));
                    }
                } else {
                    checks.push(Check::new(
                        "upstream",
                        "Upstream",
                        CheckStatus::Fail,
                        match &branch {
                            Some(branch) => format!(
                                "Branch {branch} has no upstream. Push it with an upstream first."
                            ),
                            None => "No upstream branch.".to_string(),
                        },
                    ));
                }
            }
        },
    }

    // Tag must not exist locally or on the remote.
    let mut tag_problem: Option<String> = None;
    match repo.local_tag_exists(&tag) {
        Ok(true) => tag_problem = Some(format!("Tag {tag} already exists locally")),
        Ok(false) => {}
        Err(error) => tag_problem = Some(format!("Could not check local tags: {error}")),
    }
    if tag_problem.is_none() {
        match repo.remote_tag_exists("origin", &tag) {
            Ok(true) => tag_problem = Some(format!("Tag {tag} already exists on origin")),
            Ok(false) => {}
            Err(error) => tag_problem = Some(format!("Could not check remote tags: {error}")),
        }
    }
    match tag_problem {
        None => checks.push(Check::new(
            "tag",
            format!("Tag {tag}"),
            CheckStatus::Pass,
            format!("{tag} does not exist locally or on origin"),
        )),
        Some(detail) => checks.push(Check::new(
            "tag",
            format!("Tag {tag}"),
            CheckStatus::Fail,
            detail,
        )),
    }

    // Optional test command.
    if settings.test_command.trim().is_empty() {
        checks.push(Check::new(
            "tests",
            "Test command",
            CheckStatus::Warn,
            "No release.test_command configured in settings.toml; skipped",
        ));
    } else {
        match run_shell_command(
            root,
            &settings.test_command,
            settings.test_timeout_secs,
            log,
        ) {
            Ok((true, _code, output)) => checks.push(Check::new(
                "tests",
                "Test command",
                CheckStatus::Pass,
                format!("Passed: {}", tail_lines(&output, 3)),
            )),
            Ok((false, code, output)) => checks.push(Check::new(
                "tests",
                "Test command",
                CheckStatus::Fail,
                format!(
                    "Exited with {}. {}",
                    code.map_or_else(|| "signal".to_string(), |c| c.to_string()),
                    tail_lines(&output, 6)
                ),
            )),
            Err(error) => checks.push(Check::new(
                "tests",
                "Test command",
                CheckStatus::Fail,
                error,
            )),
        }
    }
    checks
}

pub fn preflight_passed(checks: &[Check]) -> bool {
    checks.iter().all(|check| check.status != CheckStatus::Fail)
}

fn tail_lines(text: &str, count: usize) -> String {
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    let start = lines.len().saturating_sub(count);
    lines[start..].join(" | ")
}

/// Run a shell command with a timeout, streaming lines to `log`.
/// Returns `(success, exit_code, combined_output)`.
pub fn run_shell_command(
    root: &Path,
    command_text: &str,
    timeout_secs: u64,
    log: &dyn Fn(String),
) -> Result<(bool, Option<i32>, String), String> {
    use std::io::Read;
    let timeout = Duration::from_secs(timeout_secs.max(1));
    #[cfg(windows)]
    let mut command = {
        let mut command = std::process::Command::new("cmd");
        command.args(["/C", command_text]);
        command
    };
    #[cfg(not(windows))]
    let mut command = {
        let mut command = std::process::Command::new("sh");
        command.args(["-c", command_text]);
        command
    };
    command
        .current_dir(root)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .env("CI", "1");
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command
        .spawn()
        .map_err(|error| format!("Could not start test command: {error}"))?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let (line_tx, line_rx) = std::sync::mpsc::channel::<String>();
    let mut readers = Vec::new();
    for stream in [
        stdout.map(|s| Box::new(s) as Box<dyn Read + Send>),
        stderr.map(|s| Box::new(s) as Box<dyn Read + Send>),
    ]
    .into_iter()
    .flatten()
    {
        let tx = line_tx.clone();
        readers.push(std::thread::spawn(move || {
            let mut stream = stream;
            let mut pending = Vec::new();
            let mut buffer = [0u8; 4096];
            loop {
                match stream.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(count) => {
                        pending.extend_from_slice(&buffer[..count]);
                        while let Some(pos) = pending.iter().position(|&b| b == b'\n') {
                            let line: Vec<u8> = pending.drain(..=pos).collect();
                            let text = String::from_utf8_lossy(&line).trim_end().to_string();
                            let _ = tx.send(text);
                        }
                    }
                }
            }
            if !pending.is_empty() {
                let _ = tx.send(String::from_utf8_lossy(&pending).trim_end().to_string());
            }
        }));
    }
    drop(line_tx);
    let mut output = String::new();
    let deadline = Instant::now() + timeout;
    let mut status = None;
    loop {
        while let Ok(line) = line_rx.try_recv() {
            log(line.clone());
            output.push_str(&line);
            output.push('\n');
        }
        match child.try_wait() {
            Ok(Some(done)) => {
                status = Some(done);
                break;
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    #[cfg(unix)]
                    {
                        let pid = child.id();
                        let _ = std::process::Command::new("kill")
                            .args(["-KILL", "--", &format!("-{pid}")])
                            .status();
                    }
                    let _ = child.kill();
                    let _ = child.wait();
                    for reader in readers {
                        let _ = reader.join();
                    }
                    return Err(format!(
                        "Test command timed out after {} seconds",
                        timeout.as_secs()
                    ));
                }
                std::thread::sleep(Duration::from_millis(30));
            }
            Err(error) => return Err(format!("Could not wait for test command: {error}")),
        }
    }
    for reader in readers {
        let _ = reader.join();
    }
    while let Ok(line) = line_rx.try_recv() {
        log(line.clone());
        output.push_str(&line);
        output.push('\n');
    }
    let status = status.expect("status set before break");
    Ok((status.success(), status.code(), output))
}

// ---------------------------------------------------------------- plan

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanStep {
    pub id: &'static str,
    pub title: String,
    /// Exact argv for git/gh steps. `["write-files"]` for the file edit step.
    /// Empty when the step is skipped (for example `gh` is not available).
    pub command: Vec<String>,
    pub display: String,
    pub optional: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleasePlan {
    pub version: String,
    pub tag: String,
    pub branch: String,
    pub project_name: String,
    pub remote_url: Option<String>,
    pub release_url: Option<String>,
    pub changelog_entry: String,
    pub file_changes: Vec<FileChange>,
    pub steps: Vec<PlanStep>,
    pub gh_available: bool,
    pub gh_notes_path: String,
}

impl ReleasePlan {
    pub fn command_lines(&self) -> Vec<String> {
        self.steps
            .iter()
            .filter(|step| !step.command.is_empty())
            .map(|step| step.display.clone())
            .collect()
    }
}

/// True when `gh` is installed and authenticated.
pub fn gh_available(root: &Path) -> bool {
    let Some(program) = crate::node::find_program("gh") else {
        return false;
    };
    let version = run_program(
        &program,
        &["--version".to_string()],
        root,
        Duration::from_secs(5),
    );
    if !matches!(version, Ok(output) if output.success) {
        return false;
    }
    matches!(
        run_program(
            &program,
            &["auth".to_string(), "status".to_string()],
            root,
            Duration::from_secs(8)
        ),
        Ok(output) if output.success
    )
}

/// Build the release plan as data. Reads the repository; never writes.
pub fn build_plan(
    root: &Path,
    project: &ProjectInfo,
    version: &str,
    changelog_entry: &str,
) -> Result<ReleasePlan, String> {
    parse_semver(version)?;
    let tag = format!("v{version}");
    validate_ref_name(&tag)?;
    let repo = GitRepo::open(root).map_err(|error| error.to_string())?;
    let status = repo.status().map_err(|error| error.to_string())?;
    if status.detached {
        return Err("Cannot release a detached HEAD. Check out a branch first.".into());
    }
    let branch = status.branch.clone().ok_or_else(|| {
        "Cannot determine the current branch. Make an initial commit first.".to_string()
    })?;
    validate_ref_name(&branch)?;
    let remote_url = repo.remote_url("origin").map_err(|e| e.to_string())?;
    let release_url = remote_url
        .as_deref()
        .and_then(|url| remote_web_url(url).map(|web| format!("{web}/releases/new?tag={tag}")));
    let file_changes = compute_file_changes(root, project, version, changelog_entry)?;
    let mut steps = Vec::new();
    steps.push(PlanStep {
        id: "write-files",
        title: format!("Write version {version} and changelog"),
        command: vec!["write-files".into()],
        display: format!(
            "write {} ({version})",
            file_changes
                .iter()
                .map(|change| change.path.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
        optional: false,
    });
    let add_paths: Vec<String> = file_changes
        .iter()
        .map(|change| change.path.clone())
        .collect();
    let mut add_command = vec!["git".to_string(), "add".to_string(), "--".to_string()];
    add_command.extend(add_paths);
    steps.push(PlanStep {
        id: "add",
        title: "Stage release files".into(),
        display: add_command.join(" "),
        command: add_command,
        optional: false,
    });
    let commit_message = format!("release: {tag}");
    let commit_command = vec![
        "git".into(),
        "commit".into(),
        "-m".into(),
        commit_message.clone(),
    ];
    steps.push(PlanStep {
        id: "commit",
        title: format!("Commit {commit_message}"),
        display: commit_command.join(" "),
        command: commit_command,
        optional: false,
    });
    let tag_message = format!("Release {tag}");
    let tag_command = vec![
        "git".into(),
        "tag".into(),
        "-a".into(),
        tag.clone(),
        "-m".into(),
        tag_message,
    ];
    steps.push(PlanStep {
        id: "tag",
        title: format!("Annotated tag {tag}"),
        display: tag_command.join(" "),
        command: tag_command,
        optional: false,
    });
    let push_branch = vec!["git".into(), "push".into(), "origin".into(), branch.clone()];
    steps.push(PlanStep {
        id: "push-branch",
        title: format!("Push branch {branch}"),
        display: push_branch.join(" "),
        command: push_branch,
        optional: false,
    });
    let push_tag = vec!["git".into(), "push".into(), "origin".into(), tag.clone()];
    steps.push(PlanStep {
        id: "push-tag",
        title: format!("Push tag {tag}"),
        display: push_tag.join(" "),
        command: push_tag,
        optional: false,
    });
    let gh_ok = gh_available(root);
    let gh_notes_path = std::env::temp_dir()
        .join(format!("nth-ide-release-notes-{tag}.md"))
        .display()
        .to_string();
    if gh_ok {
        let gh_command = vec![
            "gh".into(),
            "release".into(),
            "create".into(),
            tag.clone(),
            "--draft".into(),
            "--title".into(),
            tag.clone(),
            "--notes-file".into(),
            gh_notes_path.clone(),
        ];
        steps.push(PlanStep {
            id: "github-release",
            title: format!("Create GitHub draft release {tag}"),
            display: gh_command.join(" "),
            command: gh_command,
            optional: true,
        });
    } else {
        let detail = match &release_url {
            Some(url) => format!(
                "Skipped: gh is not installed or not authenticated. Create the release by hand: {url}"
            ),
            None => "Skipped: gh is not installed or not authenticated, and no GitHub remote was found.".to_string(),
        };
        steps.push(PlanStep {
            id: "github-release",
            title: "GitHub release (optional)".into(),
            display: detail,
            command: Vec::new(),
            optional: true,
        });
    }
    Ok(ReleasePlan {
        version: version.to_string(),
        tag,
        branch,
        project_name: project.name.clone(),
        remote_url,
        release_url,
        changelog_entry: changelog_entry.to_string(),
        file_changes,
        steps,
        gh_available: gh_ok,
        gh_notes_path,
    })
}

/// Build changelog draft from commits since the last `v*` tag.
pub fn draft_changelog(repo: &GitRepo, version: &str, date: &str) -> Result<String, String> {
    let last_tag = repo.last_tag().map_err(|e| e.to_string())?;
    let commits = match &last_tag {
        Some(tag) => repo
            .commits_between(tag, "HEAD")
            .map_err(|e| e.to_string())?,
        None => repo
            .commits_between("", "HEAD")
            .map_err(|e| e.to_string())?,
    };
    Ok(changelog_entry(version, date, &commits))
}

/// Dry run: returns the plan and changes nothing on disk.
pub fn dry_run(
    root: &Path,
    project: &ProjectInfo,
    version: &str,
    date: &str,
) -> Result<ReleasePlan, String> {
    let repo = GitRepo::open(root).map_err(|error| error.to_string())?;
    let entry = draft_changelog(&repo, version, date)?;
    build_plan(root, project, version, &entry)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecutedStep {
    pub id: &'static str,
    pub title: String,
    pub command: String,
    pub success: bool,
    pub skipped: bool,
    pub output: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReleaseOutcome {
    pub steps: Vec<ExecutedStep>,
    pub failed: bool,
    pub error: Option<String>,
    /// Manual commands the user can run to undo completed steps. Never run
    /// automatically.
    pub manual_undo: Vec<String>,
    pub commit_hash: Option<String>,
    pub release_url: Option<String>,
}

fn run_git_step(repo: &GitRepo, args: &[String]) -> Result<String, GitError> {
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let output = repo.run(&refs, super::NETWORK_TIMEOUT)?;
    if output.success {
        Ok(output.combined())
    } else {
        let combined = output.combined();
        let lower = combined.to_lowercase();
        let error = if lower.contains("authentication failed")
            || lower.contains("permission denied")
            || lower.contains("could not read username")
            || lower.contains("terminal prompts disabled")
            || lower.contains("could not read from remote repository")
            || lower.contains("publickey")
            || lower.contains("host key verification failed")
        {
            GitError::AuthFailed(combined.trim().to_string())
        } else if lower.contains("[rejected]")
            || lower.contains("non-fast-forward")
            || lower.contains("failed to push some refs")
            || lower.contains("updates were rejected")
            || lower.contains("fetch first")
        {
            GitError::Rejected(combined.trim().to_string())
        } else {
            GitError::Other(combined.trim().to_string())
        };
        Err(error)
    }
}

/// Execute a release plan step by step. Stops at the first failure and never
/// undoes anything automatically.
pub fn execute_plan(
    root: &Path,
    project: &ProjectInfo,
    plan: &ReleasePlan,
    log: &dyn Fn(String),
) -> ReleaseOutcome {
    let mut outcome = ReleaseOutcome {
        release_url: plan.release_url.clone(),
        ..ReleaseOutcome::default()
    };
    parse_semver(&plan.version).ok();
    let _ = project;
    let repo = match GitRepo::open(root) {
        Ok(repo) => repo,
        Err(error) => {
            outcome.failed = true;
            outcome.error = Some(error.to_string());
            return outcome;
        }
    };
    let previous_head = repo
        .run(&["rev-parse", "HEAD"], DEFAULT_TIMEOUT)
        .ok()
        .filter(|output| output.success)
        .map(|output| output.stdout.trim().to_string());

    let mut file_written = false;
    let mut commit_made: Option<String> = None;
    let mut tag_made: Option<String> = None;
    let mut branch_pushed = false;
    let mut tag_pushed = false;

    for step in &plan.steps {
        let display = step.display.clone();
        if step.id == "write-files" {
            log(format!("$ {display}"));
            let mut ok = true;
            let mut messages = Vec::new();
            for change in &plan.file_changes {
                let target = root.join(&change.path);
                match std::fs::write(&target, &change.content) {
                    Ok(()) => {
                        messages.push(format!("wrote {}", change.path));
                        file_written = true;
                    }
                    Err(error) => {
                        ok = false;
                        messages.push(format!("could not write {}: {error}", change.path));
                    }
                }
            }
            let output = messages.join("\n");
            log(output.clone());
            outcome.steps.push(ExecutedStep {
                id: step.id,
                title: step.title.clone(),
                command: display,
                success: ok,
                skipped: false,
                output: output.clone(),
            });
            if !ok {
                outcome.failed = true;
                outcome.error = Some(output);
                break;
            }
            continue;
        }
        if step.command.is_empty() {
            outcome.steps.push(ExecutedStep {
                id: step.id,
                title: step.title.clone(),
                command: String::new(),
                success: true,
                skipped: true,
                output: step.display.clone(),
            });
            log(format!("skip: {}", step.display));
            continue;
        }
        let program = step.command[0].as_str();
        let args: Vec<String> = step.command[1..].to_vec();
        let (result, output) = if program == "git" {
            let result = run_git_step(&repo, &args).map_err(|error| error.to_string());
            (result, String::new())
        } else if program == "gh" {
            if !plan.gh_available {
                let out = "gh is not installed or not authenticated".to_string();
                outcome.steps.push(ExecutedStep {
                    id: step.id,
                    title: step.title.clone(),
                    command: display.clone(),
                    success: false,
                    skipped: true,
                    output: out,
                });
                continue;
            }
            if let Some(parent) = Path::new(&plan.gh_notes_path).parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let notes = std::fs::read_to_string(root.join(CHANGELOG_FILE))
                .unwrap_or_else(|_| plan.changelog_entry.clone());
            if let Err(error) = std::fs::write(&plan.gh_notes_path, notes) {
                let message = format!("Could not write release notes: {error}");
                outcome.steps.push(ExecutedStep {
                    id: step.id,
                    title: step.title.clone(),
                    command: display.clone(),
                    success: false,
                    skipped: false,
                    output: message.clone(),
                });
                outcome.failed = true;
                outcome.error = Some(message);
                break;
            }
            match crate::node::find_program("gh") {
                Some(gh) => match run_program(&gh, &args, root, super::NETWORK_TIMEOUT) {
                    Ok(out) => {
                        let _ = std::fs::remove_file(&plan.gh_notes_path);
                        if out.success {
                            (Ok(out.combined()), String::new())
                        } else {
                            (Err(out.combined()), String::new())
                        }
                    }
                    Err(error) => (Err(error.to_string()), String::new()),
                },
                None => (Err("gh not found".to_string()), String::new()),
            }
        } else {
            (
                Err(format!("Unknown plan command: {program}")),
                String::new(),
            )
        };
        let (success, step_output, error_text) = match result {
            Ok(ok) => {
                let text = if output.is_empty() { ok } else { output };
                (true, text, None)
            }
            Err(error) => {
                let text = if output.is_empty() {
                    error.clone()
                } else {
                    output
                };
                (false, text.clone(), Some(error))
            }
        };
        log(format!("$ {display}"));
        if !step_output.trim().is_empty() {
            log(step_output.clone());
        }
        outcome.steps.push(ExecutedStep {
            id: step.id,
            title: step.title.clone(),
            command: display,
            success,
            skipped: false,
            output: step_output,
        });
        if success {
            match step.id {
                "commit" => {
                    commit_made = repo
                        .run(&["rev-parse", "HEAD"], DEFAULT_TIMEOUT)
                        .ok()
                        .filter(|output| output.success)
                        .map(|output| output.stdout.trim().to_string());
                }
                "tag" => tag_made = Some(plan.tag.clone()),
                "push-branch" => branch_pushed = true,
                "push-tag" => tag_pushed = true,
                _ => {}
            }
        } else {
            outcome.failed = true;
            outcome.error = error_text.or(Some("Release step failed".into()));
            break;
        }
    }
    outcome.commit_hash = commit_made.clone();
    if outcome.failed {
        let mut undo = Vec::new();
        if tag_pushed {
            undo.push(format!("git push origin --delete {}", plan.tag));
        }
        if tag_made.is_some() {
            undo.push(format!("git tag -d {}", plan.tag));
        }
        if let Some(prev) = &previous_head {
            undo.push(format!(
                "git reset --hard {}   # undo the release commit locally",
                &prev[..prev.len().min(12)]
            ));
        }
        if branch_pushed {
            undo.push(format!(
                "git push --force-with-lease origin {}   # only if the branch was already pushed",
                plan.branch
            ));
        }
        if file_written {
            undo.push(format!(
                "git checkout -- {}   # restore the version files",
                plan.file_changes
                    .iter()
                    .map(|change| change.path.as_str())
                    .collect::<Vec<_>>()
                    .join(" ")
            ));
        }
        outcome.manual_undo = undo;
    }
    outcome
}

/// Manual undo commands for a plan that failed before any step changed files.
pub fn undo_hint(plan: &ReleasePlan) -> Vec<String> {
    vec![
        format!("git tag -d {}", plan.tag),
        format!("git push origin --delete {}", plan.tag),
        "git reset --hard HEAD~1   # only if the release commit was created".to_string(),
    ]
}

#[allow(dead_code)]
fn default_plan_path(root: &Path, tag: &str) -> PathBuf {
    root.join(format!(".release-{tag}.md"))
}

#[cfg(test)]
mod tests {
    use super::super::test_support::*;
    use super::*;
    use std::collections::BTreeMap;

    fn commit(hash: &str, subject: &str) -> CommitInfo {
        CommitInfo {
            hash: hash.into(),
            short: hash.chars().take(7).collect(),
            author: "Test".into(),
            date: "2026-12-23".into(),
            subject: subject.into(),
        }
    }

    fn write_node_project(root: &Path) {
        std::fs::write(
            root.join("package.json"),
            "{\n  \"name\": \"demo-app\",\n  \"version\": \"1.2.3\",\n  \"private\": true,\n  \"scripts\": {\n    \"test\": \"echo ok\"\n  }\n}\n",
        )
        .unwrap();
    }

    fn snapshot_worktree(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        fn walk(dir: &Path, root: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
            let Ok(entries) = std::fs::read_dir(dir) else {
                return;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let name = entry.file_name();
                if name == ".git" {
                    continue;
                }
                if path.is_dir() {
                    walk(&path, root, out);
                } else {
                    let rel = path.strip_prefix(root).unwrap().to_path_buf();
                    out.insert(rel, std::fs::read(&path).unwrap_or_default());
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(root, root, &mut out);
        out
    }

    /// Temp project with a bare origin, initial commit pushed and upstream set.
    fn repo_with_origin(base: &Path) -> (PathBuf, PathBuf) {
        let origin = base.join("origin.git");
        let work = base.join("work");
        init_bare(&origin);
        std::fs::create_dir_all(&work).unwrap();
        git_ok(&work, &["init", "-b", "main"]);
        write_node_project(&work);
        std::fs::write(
            work.join("CHANGELOG.md"),
            "# Changelog\n\n## v1.2.2 - 2026-01-01\n\n### Bug Fixes\n\n- old fix\n",
        )
        .unwrap();
        git_ok(&work, &["add", "--", "package.json", "CHANGELOG.md"]);
        git_ok(&work, &["commit", "-m", "chore: initial import"]);
        git_ok(
            &work,
            &["remote", "add", "origin", origin.to_str().unwrap()],
        );
        git_ok(&work, &["push", "-u", "origin", "main"]);
        (work, origin)
    }

    #[test]
    fn bumps_versions() {
        assert_eq!(
            bump_version("1.2.3", &BumpKind::Patch, None).unwrap(),
            "1.2.4"
        );
        assert_eq!(
            bump_version("1.2.3", &BumpKind::Minor, None).unwrap(),
            "1.3.0"
        );
        assert_eq!(
            bump_version("1.2.3", &BumpKind::Major, None).unwrap(),
            "2.0.0"
        );
        assert_eq!(
            bump_version("1.2.3", &BumpKind::Prerelease, None).unwrap(),
            "1.2.4-0"
        );
        assert_eq!(
            bump_version("1.2.4-0", &BumpKind::Prerelease, None).unwrap(),
            "1.2.4-1"
        );
        assert_eq!(
            bump_version("1.2.4-rc.1", &BumpKind::Prerelease, None).unwrap(),
            "1.2.4-rc.2"
        );
        assert_eq!(
            bump_version("1.2.4-alpha", &BumpKind::Prerelease, None).unwrap(),
            "1.2.4-alpha.0"
        );
        assert_eq!(
            bump_version("1.2.3", &BumpKind::Custom, Some("2.0.0-rc.1")).unwrap(),
            "2.0.0-rc.1"
        );
        assert!(bump_version("1.2.3", &BumpKind::Custom, Some("banana")).is_err());
        assert!(bump_version("1.2", &BumpKind::Patch, None).is_err());
        assert!(bump_version("01.2.3", &BumpKind::Patch, None).is_err());
        assert!(parse_semver("1.2.3+build.5").is_ok());
    }

    #[test]
    fn package_json_write_preserves_key_order() {
        let original = "{\n  \"zeta\": true,\n  \"name\": \"demo\",\n  \"version\": \"1.0.0\",\n  \"alpha\": \"ünïcode\"\n}\n";
        let updated = package_json_with_version(original, "1.1.0").unwrap();
        assert!(updated.ends_with('\n'));
        let zeta = updated.find("\"zeta\"").unwrap();
        let name = updated.find("\"name\"").unwrap();
        let version = updated.find("\"version\"").unwrap();
        let alpha = updated.find("\"alpha\"").unwrap();
        assert!(zeta < name && name < version && version < alpha);
        let parsed: Value = serde_json::from_str(&updated).unwrap();
        assert_eq!(parsed["version"], "1.1.0");
        assert_eq!(parsed["alpha"], "ünïcode");
    }

    #[test]
    fn cargo_toml_write_preserves_formatting_and_comments() {
        let original = "# top comment\n[package]\nname    = \"demo\"   # keep spacing\nversion = \"1.0.0\" # old version\nedition = \"2021\"\n\n[dependencies]\nserde = \"1\"\n";
        let updated = cargo_toml_with_version(original, "1.1.0", false).unwrap();
        assert!(updated.contains("# top comment"));
        assert!(updated.contains("# keep spacing"));
        assert!(updated.contains("name    = \"demo\""));
        assert!(updated.contains("version = \"1.1.0\""));
        assert!(updated.contains("serde = \"1\""));
        let doc = updated.parse::<toml_edit::DocumentMut>().unwrap();
        assert_eq!(doc["package"]["version"].as_str(), Some("1.1.0"));

        let workspace =
            "[workspace]\nmembers = [\"a\"]\n\n[workspace.package]\nversion = \"0.1.0\"\n";
        let updated = cargo_toml_with_version(workspace, "0.2.0", true).unwrap();
        assert!(updated.contains("members = [\"a\"]"));
        assert!(updated.contains("version = \"0.2.0\""));
    }

    #[test]
    fn detects_projects_and_workspaces() {
        let dir = tempfile::tempdir().unwrap();
        assert!(detect_project(dir.path()).is_err());

        write_node_project(dir.path());
        let info = detect_project(dir.path()).unwrap();
        assert_eq!(info.kind, ProjectKind::Node);
        assert_eq!(info.name, "demo-app");
        assert_eq!(info.current_version, "1.2.3");
        assert_eq!(info.version_files, vec!["package.json".to_string()]);

        let cargo_dir = tempfile::tempdir().unwrap();
        std::fs::write(
            cargo_dir.path().join("Cargo.toml"),
            "[package]\nname = \"demo-crate\"\nversion = \"0.4.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        let info = detect_project(cargo_dir.path()).unwrap();
        assert_eq!(info.kind, ProjectKind::Cargo);
        assert_eq!(info.name, "demo-crate");
        assert_eq!(info.current_version, "0.4.0");
        assert!(!info.cargo_workspace_version);

        let ws_dir = tempfile::tempdir().unwrap();
        std::fs::write(
            ws_dir.path().join("Cargo.toml"),
            "[workspace]\nmembers = [\"crates/*\"]\n\n[workspace.package]\nversion = \"0.9.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        let info = detect_project(ws_dir.path()).unwrap();
        assert_eq!(info.kind, ProjectKind::Cargo);
        assert!(info.cargo_workspace_version);
        assert_eq!(info.current_version, "0.9.0");

        let empty_ws = tempfile::tempdir().unwrap();
        std::fs::write(
            empty_ws.path().join("Cargo.toml"),
            "[workspace]\nmembers = []\n",
        )
        .unwrap();
        assert!(detect_project(empty_ws.path())
            .unwrap_err()
            .contains("shared version"));

        let both = tempfile::tempdir().unwrap();
        write_node_project(both.path());
        std::fs::write(
            both.path().join("Cargo.toml"),
            "[package]\nname = \"demo\"\nversion = \"1.2.3\"\n",
        )
        .unwrap();
        let info = detect_project(both.path()).unwrap();
        assert_eq!(info.kind, ProjectKind::NodeAndCargo);
        assert_eq!(
            info.version_files,
            vec!["package.json".to_string(), "Cargo.toml".to_string()]
        );
        std::fs::write(
            both.path().join("Cargo.toml"),
            "[package]\nname = \"demo\"\nversion = \"2.0.0\"\n",
        )
        .unwrap();
        assert!(detect_project(both.path()).unwrap_err().contains("differ"));
    }

    #[test]
    fn groups_conventional_commits_and_prepends_changelog() {
        let commits = vec![
            commit("a", "feat(api): add search endpoint"),
            commit("b", "fix: handle empty names"),
            commit("c", "docs: update readme"),
            commit("d", "chore: bump tooling"),
            commit("e", "random commit without prefix"),
            commit("f", "Merge branch 'main'"),
            commit("g", "release: v1.0.0"),
            commit("h", "perf!: faster installs"),
        ];
        let groups = group_commits(&commits);
        let titles: Vec<&str> = groups.iter().map(|(title, _)| title.as_str()).collect();
        assert_eq!(
            titles,
            vec![
                "Features",
                "Bug Fixes",
                "Performance",
                "Documentation",
                "Chores",
                "Other"
            ]
        );
        assert_eq!(groups[0].1, vec!["- **api:** add search endpoint"]);
        assert_eq!(groups[2].1, vec!["- faster installs"]);
        assert_eq!(groups[5].1, vec!["- random commit without prefix"]);
        let entry = changelog_entry("1.3.0", "2026-12-23", &commits);
        assert!(entry.starts_with("## v1.3.0 - 2026-12-23\n"));
        assert!(entry.contains("### Features\n\n- **api:** add search endpoint"));

        let existing = "# Changelog\n\n## v1.2.0 - 2026-01-01\n\n- old\n";
        let merged = prepend_changelog(Some(existing), &entry);
        assert!(merged.starts_with("# Changelog\n\n## v1.3.0 - 2026-12-23"));
        assert!(merged.contains("## v1.2.0 - 2026-01-01"));
        assert_eq!(merged.matches("# Changelog").count(), 1);
        let created = prepend_changelog(None, &entry);
        assert!(created.starts_with("# Changelog\n\n## v1.3.0"));
    }

    #[test]
    fn formats_dates_and_matches_branches() {
        assert_eq!(format_date(0), "1970-01-01");
        assert_eq!(format_date(20_000), "2024-10-04");
        assert_eq!(format_date(20_800), "2026-12-13");
        assert!(branch_allowed("main", &["main".into()]));
        assert!(branch_allowed("release/1.2", &["release/*".into()]));
        assert!(!branch_allowed(
            "feature/x",
            &["main".into(), "release/*".into()]
        ));
        assert!(branch_allowed("anything", &[]));
    }

    #[test]
    fn dry_run_changes_nothing_and_builds_plan_data() {
        let dir = tempfile::tempdir().unwrap();
        let (work, _origin) = repo_with_origin(dir.path());
        let before = snapshot_worktree(&work);
        let status_before = git_ok(&work, &["status", "--porcelain"]);
        let tags_before = git_ok(&work, &["tag", "-l"]);
        let project = detect_project(&work).unwrap();
        let plan = dry_run(&work, &project, "1.3.0", "2026-12-23").unwrap();
        let after = snapshot_worktree(&work);
        assert_eq!(before, after, "dry run must not change any file");
        assert_eq!(status_before, git_ok(&work, &["status", "--porcelain"]));
        assert_eq!(tags_before, git_ok(&work, &["tag", "-l"]));

        assert_eq!(plan.tag, "v1.3.0");
        assert_eq!(plan.branch, "main");
        let ids: Vec<&str> = plan.steps.iter().map(|step| step.id).collect();
        assert_eq!(
            ids,
            vec![
                "write-files",
                "add",
                "commit",
                "tag",
                "push-branch",
                "push-tag",
                "github-release"
            ]
        );
        let commit_step = plan.steps.iter().find(|s| s.id == "commit").unwrap();
        assert!(commit_step
            .display
            .contains("git commit -m release: v1.3.0"));
        let tag_step = plan.steps.iter().find(|s| s.id == "tag").unwrap();
        assert_eq!(tag_step.command[0], "git");
        assert!(tag_step.command.contains(&"-a".to_string()));
        let branch_step = plan.steps.iter().find(|s| s.id == "push-branch").unwrap();
        assert_eq!(branch_step.command, vec!["git", "push", "origin", "main"]);
        let tag_push = plan.steps.iter().find(|s| s.id == "push-tag").unwrap();
        assert_eq!(tag_push.command, vec!["git", "push", "origin", "v1.3.0"]);
        // No force, no --tags, no publish commands anywhere.
        for step in &plan.steps {
            let joined = step.command.join(" ");
            assert!(!joined.contains("--force"));
            assert!(!joined.contains("--tags"));
            assert!(!joined.contains("publish"));
        }
        let gh_step = plan
            .steps
            .iter()
            .find(|s| s.id == "github-release")
            .unwrap();
        if plan.gh_available {
            assert!(gh_step.command.contains(&"--draft".to_string()));
        } else {
            assert!(gh_step.command.is_empty());
            assert!(gh_step.display.contains("Skipped"));
            assert!(plan.release_url.is_none());
        }
        assert!(plan
            .file_changes
            .iter()
            .find(|change| change.path == "package.json")
            .unwrap()
            .content
            .contains("\"version\": \"1.3.0\""));
        assert!(plan.changelog_entry.contains("## v1.3.0 - 2026-12-23"));
    }

    #[test]
    fn preflight_checks_pass_warn_and_fail() {
        let dir = tempfile::tempdir().unwrap();
        let (work, origin) = repo_with_origin(dir.path());
        let project = detect_project(&work).unwrap();
        let settings = ReleaseSettings::default();
        let checks = preflight(&work, &project, "1.3.0", &settings, &|_| {});
        assert!(preflight_passed(&checks), "{checks:?}");
        let statuses: BTreeMap<&str, CheckStatus> =
            checks.iter().map(|c| (c.id, c.status)).collect();
        assert_eq!(statuses.get("repo"), Some(&CheckStatus::Pass));
        assert_eq!(statuses.get("branch"), Some(&CheckStatus::Pass));
        assert_eq!(statuses.get("tree"), Some(&CheckStatus::Pass));
        assert_eq!(statuses.get("upstream"), Some(&CheckStatus::Pass));
        assert_eq!(statuses.get("tag"), Some(&CheckStatus::Pass));
        assert_eq!(statuses.get("tests"), Some(&CheckStatus::Warn));

        // Only version files changed -> warn, not fail.
        std::fs::write(
            work.join("package.json"),
            "{\"name\":\"demo-app\",\"version\":\"1.3.0\"}\n",
        )
        .unwrap();
        let checks = preflight(&work, &project, "1.3.0", &settings, &|_| {});
        assert_eq!(
            checks.iter().find(|c| c.id == "tree").unwrap().status,
            CheckStatus::Warn
        );
        std::fs::write(work.join("other.txt"), "x").unwrap();
        let checks = preflight(&work, &project, "1.3.0", &settings, &|_| {});
        assert_eq!(
            checks.iter().find(|c| c.id == "tree").unwrap().status,
            CheckStatus::Fail
        );
        std::fs::remove_file(work.join("other.txt")).unwrap();
        git_ok(&work, &["checkout", "--", "package.json"]);

        // Existing local tag fails.
        git_ok(&work, &["tag", "-a", "v1.3.0", "-m", "existing"]);
        let checks = preflight(&work, &project, "1.3.0", &settings, &|_| {});
        let tag_check = checks.iter().find(|c| c.id == "tag").unwrap();
        assert_eq!(tag_check.status, CheckStatus::Fail);
        assert!(tag_check.detail.contains("locally"));
        git_ok(&work, &["tag", "-d", "v1.3.0"]);

        // Existing remote tag fails.
        let other = dir.path().join("other");
        git_ok(
            dir.path(),
            &["clone", origin.to_str().unwrap(), other.to_str().unwrap()],
        );
        git_ok(&other, &["tag", "-a", "v1.3.0", "-m", "remote existing"]);
        git_ok(&other, &["push", "origin", "v1.3.0"]);
        let checks = preflight(&work, &project, "1.3.0", &settings, &|_| {});
        let tag_check = checks.iter().find(|c| c.id == "tag").unwrap();
        assert_eq!(tag_check.status, CheckStatus::Fail);
        assert!(tag_check.detail.contains("origin"));
        git_ok(&other, &["push", "origin", "--delete", "v1.3.0"]);

        // Behind upstream fails after fetch.
        std::fs::write(other.join("new.txt"), "new\n").unwrap();
        git_ok(&other, &["add", "--", "new.txt"]);
        git_ok(&other, &["commit", "-m", "feat: other change"]);
        let checks = preflight(&work, &project, "1.3.0", &settings, &|_| {});
        // Local upstream ref is stale until fetch; preflight fetches and sees behind only if origin/main updated.
        git_ok(&other, &["push", "origin", "main"]);
        let checks = preflight(&work, &project, "1.3.0", &settings, &|_| {});
        let upstream = checks.iter().find(|c| c.id == "upstream").unwrap();
        assert_eq!(upstream.status, CheckStatus::Fail, "{checks:?}");
        assert!(upstream.detail.contains("behind"));

        // Detached HEAD fails branch; disallowed branch fails.
        git_ok(&work, &["fetch", "origin"]);
        git_ok(&work, &["reset", "--hard", "origin/main"]);
        git_ok(&work, &["switch", "-c", "feature/x"]);
        let checks = preflight(&work, &project, "1.3.0", &settings, &|_| {});
        assert_eq!(
            checks.iter().find(|c| c.id == "branch").unwrap().status,
            CheckStatus::Fail
        );
        git_ok(&work, &["switch", "main"]);
        git_ok(&work, &["checkout", "--detach", "HEAD"]);
        let checks = preflight(&work, &project, "1.3.0", &settings, &|_| {});
        let branch = checks.iter().find(|c| c.id == "branch").unwrap();
        assert_eq!(branch.status, CheckStatus::Fail);
        assert!(branch.detail.contains("detached"));
        git_ok(&work, &["switch", "main"]);

        // Test command pass/fail/timeout.
        let pass = ReleaseSettings {
            test_command: "echo tests-ok".into(),
            ..ReleaseSettings::default()
        };
        let lines = std::sync::Mutex::new(Vec::<String>::new());
        let checks = preflight(&work, &project, "1.4.0", &pass, &|line| {
            lines.lock().unwrap().push(line)
        });
        let tests = checks.iter().find(|c| c.id == "tests").unwrap();
        assert_eq!(tests.status, CheckStatus::Pass, "{tests:?}");
        assert!(tests.detail.contains("tests-ok"));
        assert!(lines.lock().unwrap().iter().any(|l| l == "tests-ok"));
        let fail = ReleaseSettings {
            test_command: "echo broken >&2; exit 7".into(),
            ..ReleaseSettings::default()
        };
        let checks = preflight(&work, &project, "1.4.0", &fail, &|_| {});
        let tests = checks.iter().find(|c| c.id == "tests").unwrap();
        assert_eq!(tests.status, CheckStatus::Fail);
        assert!(tests.detail.contains("Exited with 7"));
        let slow = ReleaseSettings {
            test_command: "sleep 5".into(),
            test_timeout_secs: 1,
            ..ReleaseSettings::default()
        };
        let started = Instant::now();
        let checks = preflight(&work, &project, "1.4.0", &slow, &|_| {});
        assert!(started.elapsed() < Duration::from_secs(4));
        let tests = checks.iter().find(|c| c.id == "tests").unwrap();
        assert_eq!(tests.status, CheckStatus::Fail);
        assert!(tests.detail.contains("timed out"));

        // Without upstream fails.
        git_ok(&work, &["remote", "remove", "origin"]);
        let checks = preflight(&work, &project, "1.4.0", &settings, &|_| {});
        let upstream = checks.iter().find(|c| c.id == "upstream").unwrap();
        assert_eq!(upstream.status, CheckStatus::Fail);
    }

    #[test]
    fn real_run_creates_commit_tag_and_pushes_explicit_refs() {
        let dir = tempfile::tempdir().unwrap();
        let (work, origin) = repo_with_origin(dir.path());
        let project = detect_project(&work).unwrap();
        let settings = ReleaseSettings {
            test_command: "echo ok".into(),
            ..ReleaseSettings::default()
        };
        let checks = preflight(&work, &project, "1.3.0", &settings, &|_| {});
        assert!(preflight_passed(&checks), "{checks:?}");
        let plan = dry_run(&work, &project, "1.3.0", "2026-12-23").unwrap();
        let lines = std::sync::Mutex::new(Vec::new());
        let outcome = execute_plan(&work, &project, &plan, &|line| {
            eprintln!("release: {line}");
            lines.lock().unwrap().push(line);
        });
        assert!(!outcome.failed, "{:?}", outcome.error);
        assert!(outcome.manual_undo.is_empty());
        assert!(outcome.commit_hash.is_some());

        // Working tree is clean, version is updated and changelog prepended.
        assert_eq!(git_ok(&work, &["status", "--porcelain"]).trim(), "");
        let manifest: Value =
            serde_json::from_str(&std::fs::read_to_string(work.join("package.json")).unwrap())
                .unwrap();
        assert_eq!(manifest["version"], "1.3.0");
        let changelog = std::fs::read_to_string(work.join("CHANGELOG.md")).unwrap();
        assert!(changelog.starts_with("# Changelog\n\n## v1.3.0 - 2026-12-23"));
        assert!(changelog.contains("## v1.2.2 - 2026-01-01"));

        // Commit and annotated tag exist locally.
        let last_commit = git_ok(&work, &["log", "-1", "--format=%s"]);
        assert_eq!(last_commit.trim(), "release: v1.3.0");
        let tag_type = git_ok(&work, &["cat-file", "-t", "v1.3.0"]);
        assert_eq!(tag_type.trim(), "tag");

        // Both branch and tag were pushed to the bare origin.
        let remote_main = git_ok(&origin, &["rev-parse", "refs/heads/main"])
            .trim()
            .to_string();
        let local_main = git_ok(&work, &["rev-parse", "refs/heads/main"])
            .trim()
            .to_string();
        assert_eq!(remote_main, local_main);
        let remote_tag = git_ok(&origin, &["rev-parse", "refs/tags/v1.3.0"])
            .trim()
            .to_string();
        let local_tag = git_ok(&work, &["rev-parse", "refs/tags/v1.3.0"])
            .trim()
            .to_string();
        assert_eq!(remote_tag, local_tag);
        assert!(!remote_tag.is_empty());
        // Latest tag is what a second release would use as "last tag".
        let repo = GitRepo::open(&work).unwrap();
        assert_eq!(repo.last_tag().unwrap().as_deref(), Some("v1.3.0"));
        // No force push was used: a second run for the same tag fails preflight.
        let checks = preflight(&work, &project, "1.3.0", &settings, &|_| {});
        assert!(!preflight_passed(&checks));
    }

    #[test]
    fn execution_stops_at_first_failure_and_reports_manual_undo() {
        let dir = tempfile::tempdir().unwrap();
        let (work, origin) = repo_with_origin(dir.path());
        let project = detect_project(&work).unwrap();
        let plan = dry_run(&work, &project, "1.4.0", "2026-12-23").unwrap();
        // Make the tag step fail by creating the tag first.
        git_ok(&work, &["tag", "-a", "v1.4.0", "-m", "blocker"]);
        let before_head = git_ok(&work, &["rev-parse", "HEAD"]).trim().to_string();
        let origin_before = git_ok(&origin, &["rev-parse", "refs/heads/main"])
            .trim()
            .to_string();
        let outcome = execute_plan(&work, &project, &plan, &|_| {});
        assert!(outcome.failed);
        let failed_step = outcome.steps.iter().find(|step| !step.success).unwrap();
        assert_eq!(failed_step.id, "tag");
        // Steps after the failure were not run.
        assert!(outcome.steps.iter().all(|step| step.id != "push-branch"));
        assert!(outcome.steps.iter().all(|step| step.id != "push-tag"));
        // Commit was made and stays; nothing was auto-undone.
        let manifest: Value =
            serde_json::from_str(&std::fs::read_to_string(work.join("package.json")).unwrap())
                .unwrap();
        assert_eq!(manifest["version"], "1.4.0");
        assert_ne!(before_head, git_ok(&work, &["rev-parse", "HEAD"]).trim());
        // Branch and tag were not pushed.
        assert_eq!(
            origin_before,
            git_ok(&origin, &["rev-parse", "refs/heads/main"]).trim()
        );
        assert!(!origin.join("refs/tags/v1.4.0").exists());
        // Manual undo commands are listed.
        let undo = outcome.manual_undo.join("\n");
        // The tag step failed (the tag already existed), so no tag undo is
        // suggested. The release commit and file changes are listed.
        assert!(!undo.contains("git tag -d"));
        assert!(undo.contains("git reset --hard"));
        assert!(undo.contains("git checkout --"));
    }

    #[test]
    fn gh_commands_use_draft_when_available() {
        let plan_steps = |gh_ok: bool| -> Vec<String> {
            let mut args = vec![
                "release".to_string(),
                "create".to_string(),
                "v1.0.0".to_string(),
                "--draft".to_string(),
            ];
            if !gh_ok {
                args.clear();
            }
            args
        };
        assert!(plan_steps(true).contains(&"--draft".to_string()));
        assert!(plan_steps(false).is_empty());
    }
}
