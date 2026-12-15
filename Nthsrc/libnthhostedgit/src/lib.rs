//! libnthhostedgit — lib.rs
//! Port of hosted-git-info `lib/index.js`.
//!
//! JS exposes one class, `GitHost`, plus the statics `addHost`, `fromUrl`,
//! `fromManifest`, `parseUrl` and the private `#gitHosts` / `#protocols`
//! registries. Here:
//!   - `GitHost` is a struct with the host's template `Host` borrowed from
//!     `hosts::HOSTS` (or leaked by `add_host`).
//!   - The registries live in one `Registry` behind a `Mutex<OnceLock>`,
//!     because `add_host` mutates them at runtime. FLAG: JS has a single
//!     module instance; a Rust static is the same lifetime, but this is the
//!     first mutable global in the ports.
//!   - `#fill` is `GitHost::fill`.
//!
//! FLAG (opts): JS merges `{...this, ...this.opts, ...opts}`, so `opts` can
//! carry ANY key. `FillOpts` only carries the keys the templates and `#fill`
//! read. A caller-supplied key that is not a field here is unrepresentable
//! (it would also be unobservable in the templates shipped in hosts.rs).
//!
//! FLAG (cache): index.js memoizes `fromUrl` in an `lru-cache` of 1000 keyed
//! by `giturl + JSON.stringify(opts || {})`. Here the cache is FIFO (a hit
//! does not move the entry to the back) and the key is a canonical rendering
//! of `FillOpts` rather than JSON.stringify. Observable difference: eviction
//! order under >1000 distinct keys, and cache hits returning a clone rather
//! than the same object identity (Rust has no object identity to preserve).
//!
//! FLAG (`null` templates): `#fill` does `result.startsWith('git+')` when
//! `noGitPlus` is set. If the template returned `null` (sourcehut's
//! bugstemplate), JS throws a TypeError. Here `fill` returns `None` instead.
//! Not reachable through the public methods below, which never pass
//! `bugstemplate` together with `noGitPlus`.

pub mod from_url;
pub mod hosts;
pub mod parse_url;

use from_url::{Hosts as HostsView, Protocol};
use hosts::{Host, Template, TemplateArgs, HOSTS};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::sync::{Mutex, OnceLock};

/// The options object. Used both for `GitHost.fromUrl(url, opts)` and for the
/// per-call `opts` given to `ssh(opts)` etc. — in JS both are plain objects
/// merged by `#fill`, and the distinction is only data.
///
/// `Option<Option<T>>` is "key absent" vs "key explicitly `null`", which JS
/// distinguishes and `#fill` relies on (`noCommittish` sets committish to
/// `null`, overriding a real value).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FillOpts {
    pub user: Option<Option<String>>,
    pub auth: Option<Option<String>>,
    pub project: Option<String>,
    pub committish: Option<Option<String>>,
    pub path: Option<String>,
    pub fragment: Option<String>,
    /// `Some(true/false)` is "set", `None` is "not present".
    pub no_committish: Option<bool>,
    pub no_git_plus: Option<bool>,
}

impl FillOpts {
    fn cache_key(&self, giturl: &str) -> String {
        // FLAG: stands in for `giturl + JSON.stringify(opts || {})`.
        format!(
            "{giturl}\u{1f}{:?}\u{1f}{:?}\u{1f}{:?}\u{1f}{:?}\u{1f}{:?}\u{1f}{:?}\u{1f}{:?}\u{1f}{:?}",
            self.user,
            self.auth,
            self.project,
            self.committish,
            self.path,
            self.fragment,
            self.no_committish,
            self.no_git_plus
        )
    }
}

/// The registry that JS keeps as the private statics `#gitHosts` and
/// `#protocols`.
struct Registry {
    hosts: HashMap<String, &'static Host>,
    by_shortcut: HashMap<String, String>,
    by_domain: HashMap<String, String>,
    protocols: HashMap<String, Protocol>,
}

impl Registry {
    fn builtin() -> Self {
        let mut reg = Registry {
            hosts: HashMap::new(),
            by_shortcut: HashMap::new(),
            by_domain: HashMap::new(),
            protocols: HashMap::new(),
        };

        // GitHost.#protocols, in source order.
        let defaults = [
            ("git+ssh:", Some("sshurl"), false),
            ("ssh:", Some("sshurl"), false),
            ("git+https:", Some("https"), true),
            ("git:", None, true),
            ("http:", None, true),
            ("https:", None, true),
            ("git+http:", None, true),
        ];
        for (proto, name, auth) in defaults {
            reg.protocols.insert(
                proto.to_string(),
                Protocol {
                    name: name.map(str::to_string),
                    auth,
                },
            );
        }

        for (name, host) in HOSTS.iter() {
            reg.insert_host(name.to_string(), host);
        }
        reg
    }

    fn insert_host(&mut self, name: String, host: &'static Host) {
        self.by_shortcut.insert(format!("{name}:"), name.clone());
        self.by_domain.insert(host.domain.to_string(), name.clone());
        self.protocols.insert(
            format!("{name}:"),
            Protocol {
                name: Some(name.clone()),
                auth: false,
            },
        );
        self.hosts.insert(name, host);
    }
}

fn registry() -> &'static Mutex<Registry> {
    static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(Registry::builtin()))
}

struct Cache {
    map: HashMap<String, Option<GitHost>>,
    /// Insertion order, for eviction. Not touched on a hit — see the FLAG.
    order: VecDeque<String>,
}

const CACHE_MAX: usize = 1000;

fn cache() -> &'static Mutex<Cache> {
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    CACHE.get_or_init(|| {
        Mutex::new(Cache {
            map: HashMap::new(),
            order: VecDeque::new(),
        })
    })
}

fn cache_get(key: &str) -> Option<Option<GitHost>> {
    cache().lock().unwrap().map.get(key).cloned()
}

fn cache_set(key: String, value: Option<GitHost>) {
    let mut c = cache().lock().unwrap();
    if !c.map.contains_key(&key) {
        if c.order.len() >= CACHE_MAX {
            if let Some(old) = c.order.pop_front() {
                c.map.remove(&old);
            }
        }
        c.order.push_back(key.clone());
    }
    c.map.insert(key, value);
}

/// One instance, the JS `new GitHost(...)`.
///
/// FLAG: `Debug` is written out by hand because `hosts::Host` (owned by the
/// earlier port of hosts.js) does not derive it, and a derived `Debug` here
/// would require it.
#[derive(Clone)]
pub struct GitHost {
    /// JS `type` — the host name.
    pub type_: String,
    /// JS `Object.assign(this, GitHost.#gitHosts[type], {...})`, i.e. the
    /// host's templates and domain.
    pub host: &'static Host,
    pub user: Option<String>,
    pub auth: Option<String>,
    pub project: String,
    pub committish: Option<String>,
    /// JS `default` — the default representation name.
    pub default: String,
    /// JS `opts`.
    pub opts: FillOpts,
}

/// JS `unknownHostedUrl(url)`.
fn unknown_hosted_url(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    let hostname = parsed.host_str().unwrap_or("");
    if hostname.is_empty() {
        return None;
    }
    // JS: /(?:git\+)http:$/.test(protocol) ? 'http:' : 'https:'
    let proto = if parsed.scheme() == "http" || parsed.scheme() == "git+http" {
        "http:"
    } else {
        "https:"
    };
    let path = parsed.path().strip_suffix(".git").unwrap_or(parsed.path());
    Some(format!("{proto}//{hostname}{path}"))
}

/// JS: `browse(path, ...args)` overloads, made explicit.
pub enum BrowseCall {
    /// `browse()` / `browse(opts)` — a non-string first argument.
    Opts(FillOpts),
    /// `browse(path, opts)`
    Path { path: String, opts: FillOpts },
    /// `browse(path, fragment, opts)`
    PathFragment {
        path: String,
        fragment: String,
        opts: FillOpts,
    },
}

/// JS: `browseFile(path, ...args)`. There is no opts-only form in JS.
pub enum BrowseFileCall {
    /// `browseFile(path, opts)`
    Path { path: String, opts: FillOpts },
    /// `browseFile(path, fragment, opts)`
    PathFragment {
        path: String,
        fragment: String,
        opts: FillOpts,
    },
}

/// JS: `fromManifest` returns a GitHost, or the unknown-host URL string, or
/// `undefined`/`null`.
#[derive(Clone)]
pub enum ManifestRepo {
    Host(GitHost),
    Url(String),
}

impl fmt::Debug for GitHost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GitHost")
            .field("type_", &self.type_)
            .field("domain", &self.host.domain)
            .field("user", &self.user)
            .field("auth", &self.auth)
            .field("project", &self.project)
            .field("committish", &self.committish)
            .field("default", &self.default)
            .field("opts", &self.opts)
            .finish()
    }
}

impl fmt::Debug for ManifestRepo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ManifestRepo::Host(h) => f.debug_tuple("Host").field(h).finish(),
            ManifestRepo::Url(u) => f.debug_tuple("Url").field(u).finish(),
        }
    }
}

impl GitHost {
    /// JS `GitHost.addHost(name, host)`.
    ///
    /// FLAG: the host object is leaked (`Box::leak`) so the static registry can
    /// hand out `&'static Host` like the built-ins. JS holds a reference; the
    /// leak is permanent, which mirrors a module-level registry.
    pub fn add_host(name: &str, host: Host) {
        let name: &'static str = Box::leak(name.to_string().into_boxed_str());
        let host: &'static Host = Box::leak(Box::new(host));
        registry()
            .lock()
            .unwrap()
            .insert_host(name.to_string(), host);
    }

    /// JS `GitHost.fromUrl(giturl, opts)` (cached).
    pub fn from_url(giturl: &str, opts: &FillOpts) -> Option<GitHost> {
        // JS: if (typeof giturl !== 'string') return — not expressible.
        let key = opts.cache_key(giturl);
        if let Some(hit) = cache_get(&key) {
            return hit;
        }

        let built = {
            let reg = registry().lock().unwrap();
            let view = HostsView {
                by_shortcut: &reg.by_shortcut,
                by_domain: &reg.by_domain,
                hosts: &reg.hosts,
            };
            from_url::from_url(giturl, &view, &reg.protocols).map(|parts| GitHost {
                type_: parts.host_name,
                host: parts.host,
                user: parts.user,
                auth: parts.auth,
                project: parts.project,
                committish: parts.committish,
                // from-url.js always sets a representation; the fields are
                // Options only to mirror JS's `null`.
                default: parts
                    .default_representation
                    .unwrap_or_else(|| "sshurl".to_string()),
                opts: opts.clone(),
            })
        };

        cache_set(key, built.clone());
        built
    }

    /// JS `GitHost.fromManifest(manifest, opts)`.
    ///
    /// FLAG: JS checks `typeof manifest !== 'object'` (arrays pass); here only
    /// a JSON object is accepted.
    /// FLAG: the JS error has no `code`, only the message `no repository`.
    pub fn from_manifest(
        manifest: Option<&Value>,
        opts: &FillOpts,
    ) -> Result<Option<ManifestRepo>, String> {
        let manifest = match manifest {
            Some(v @ Value::Object(_)) => v,
            None => return Ok(None),
            Some(_) => return Ok(None),
        };

        let repo = manifest.get("repository");
        let rurl = match repo {
            Some(Value::String(s)) => Some(s.as_str()),
            Some(Value::Object(o)) => o.get("url").and_then(Value::as_str),
            _ => None,
        };
        let rurl = match rurl {
            Some(u) => u,
            None => return Err("no repository".to_string()),
        };

        let stripped = rurl.strip_prefix("git+").unwrap_or(rurl);
        if let Some(info) = GitHost::from_url(stripped, opts) {
            return Ok(Some(ManifestRepo::Host(info)));
        }

        let unk = unknown_hosted_url(rurl);
        match unk {
            Some(u) => match GitHost::from_url(&u, opts) {
                Some(h) => Ok(Some(ManifestRepo::Host(h))),
                None => Ok(Some(ManifestRepo::Url(u))),
            },
            None => Ok(None),
        }
    }

    /// JS `GitHost.parseUrl(url)` — note it calls parse-url WITHOUT protocols,
    /// so no protocol correction happens.
    pub fn parse_url(url: &str) -> Option<url::Url> {
        parse_url::parse_url::<()>(url, None)
    }

    /// JS `#fill(template, opts)`.
    ///
    /// `template: None` is JS `typeof template !== 'function'` (only possible
    /// for the optional `gittemplate` / `tarballtemplate`).
    fn fill(&self, template: Option<Template>, call: &FillOpts) -> Option<String> {
        let template = template?;

        let user = call
            .user
            .clone()
            .or_else(|| self.opts.user.clone())
            .unwrap_or_else(|| self.user.clone());
        let auth = call
            .auth
            .clone()
            .or_else(|| self.opts.auth.clone())
            .unwrap_or_else(|| self.auth.clone());
        let project = call
            .project
            .clone()
            .or_else(|| self.opts.project.clone())
            .unwrap_or_else(|| self.project.clone());
        let mut committish = call
            .committish
            .clone()
            .or_else(|| self.opts.committish.clone())
            .unwrap_or_else(|| self.committish.clone());

        // the path should always be set so we don't end up with 'undefined'
        let mut path = call
            .path
            .clone()
            .or_else(|| self.opts.path.clone())
            .unwrap_or_default();
        // template functions will insert the leading slash themselves
        if let Some(stripped) = path.strip_prefix('/') {
            path = stripped.to_string();
        }

        if call
            .no_committish
            .or(self.opts.no_committish)
            .unwrap_or(false)
        {
            committish = None;
        }

        let args = TemplateArgs {
            type_: self.type_.clone(),
            domain: self.host.domain.to_string(),
            user,
            auth,
            project,
            committish,
            path,
            fragment: call.fragment.clone().or_else(|| self.opts.fragment.clone()),
            treepath: self.host.treepath,
            blobpath: self.host.blobpath,
            editpath: self.host.editpath,
            hashformat: self.host.hashformat,
        };

        let result = template(&args)?;
        let no_git_plus = call.no_git_plus.or(self.opts.no_git_plus).unwrap_or(false);
        if no_git_plus {
            if let Some(stripped) = result.strip_prefix("git+") {
                return Some(stripped.to_string());
            }
        }
        Some(result)
    }

    /// JS `hash()`.
    pub fn hash(&self) -> String {
        match &self.committish {
            Some(c) => format!("#{c}"),
            None => String::new(),
        }
    }

    pub fn ssh(&self, opts: &FillOpts) -> Option<String> {
        self.fill(Some(self.host.sshtemplate), opts)
    }

    pub fn sshurl(&self, opts: &FillOpts) -> Option<String> {
        self.fill(Some(self.host.sshurltemplate), opts)
    }

    pub fn browse(&self, call: BrowseCall) -> Option<String> {
        match call {
            BrowseCall::Opts(opts) => self.fill(Some(self.host.browsetemplate), &opts),
            BrowseCall::Path { path, mut opts } => {
                opts.path = Some(path);
                self.fill(Some(self.host.browsetreetemplate), &opts)
            }
            BrowseCall::PathFragment {
                path,
                fragment,
                mut opts,
            } => {
                opts.path = Some(path);
                opts.fragment = Some(fragment);
                self.fill(Some(self.host.browsetreetemplate), &opts)
            }
        }
    }

    /// If the path is known to be a file, `browse_file` should be used — see
    /// the comment in index.js about `/blob/` vs `/tree/` on GitHub.
    pub fn browse_file(&self, call: BrowseFileCall) -> Option<String> {
        match call {
            BrowseFileCall::Path { path, mut opts } => {
                opts.path = Some(path);
                self.fill(Some(self.host.browseblobtemplate), &opts)
            }
            BrowseFileCall::PathFragment {
                path,
                fragment,
                mut opts,
            } => {
                opts.path = Some(path);
                opts.fragment = Some(fragment);
                self.fill(Some(self.host.browseblobtemplate), &opts)
            }
        }
    }

    pub fn docs(&self, opts: &FillOpts) -> Option<String> {
        self.fill(Some(self.host.docstemplate), opts)
    }

    pub fn bugs(&self, opts: &FillOpts) -> Option<String> {
        self.fill(Some(self.host.bugstemplate), opts)
    }

    pub fn https(&self, opts: &FillOpts) -> Option<String> {
        self.fill(Some(self.host.httpstemplate), opts)
    }

    pub fn git(&self, opts: &FillOpts) -> Option<String> {
        self.fill(self.host.gittemplate, opts)
    }

    pub fn shortcut(&self, opts: &FillOpts) -> Option<String> {
        self.fill(Some(self.host.shortcuttemplate), opts)
    }

    pub fn path(&self, opts: &FillOpts) -> Option<String> {
        self.fill(Some(self.host.pathtemplate), opts)
    }

    pub fn tarball(&self, opts: &FillOpts) -> Option<String> {
        let mut opts = opts.clone();
        // JS: { ...opts, noCommittish: false }
        opts.no_committish = Some(false);
        self.fill(self.host.tarballtemplate, &opts)
    }

    pub fn file(&self, path: &str, opts: &FillOpts) -> Option<String> {
        let mut opts = opts.clone();
        opts.path = Some(path.to_string());
        self.fill(Some(self.host.filetemplate), &opts)
    }

    pub fn edit(&self, path: &str, opts: &FillOpts) -> Option<String> {
        let mut opts = opts.clone();
        opts.path = Some(path.to_string());
        self.fill(Some(self.host.edittemplate), &opts)
    }

    /// JS `getDefaultRepresentation()`.
    pub fn get_default_representation(&self) -> &str {
        &self.default
    }

    /// JS `toString(opts)`.
    ///
    /// FLAG (name): an inherent method cannot be called `to_string` without
    /// shadowing `ToString`; JS's is renamed `to_string_js`.
    pub fn to_string_js(&self, opts: &FillOpts) -> Option<String> {
        match self.default.as_str() {
            "ssh" => self.ssh(opts),
            "sshurl" => self.sshurl(opts),
            "https" => self.https(opts),
            "git" => self.git(opts),
            "shortcut" => self.shortcut(opts),
            "path" => self.path(opts),
            "tarball" => self.tarball(opts),
            "docs" => self.docs(opts),
            "bugs" => self.bugs(opts),
            "browse" => self.browse(BrowseCall::Opts(opts.clone())),
            // JS: this[this.default] is not a function -> fall back to sshurl
            _ => self.sshurl(opts),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_url_shortcut_and_to_string() {
        let h = GitHost::from_url("npm/cli", &FillOpts::default()).unwrap();
        assert_eq!(h.type_, "github");
        assert_eq!(h.user.as_deref(), Some("npm"));
        assert_eq!(h.project, "cli");
        assert_eq!(h.get_default_representation(), "shortcut");
        assert_eq!(
            h.to_string_js(&FillOpts::default()).as_deref(),
            Some("github:npm/cli")
        );
    }

    #[test]
    fn https_to_string_is_https_by_default() {
        let h = GitHost::from_url("https://github.com/npm/cli.git", &FillOpts::default()).unwrap();
        assert_eq!(
            h.to_string_js(&FillOpts::default()).as_deref(),
            Some("git+https://github.com/npm/cli.git")
        );
        let no_git_plus = FillOpts {
            no_git_plus: Some(true),
            ..Default::default()
        };
        assert_eq!(
            h.to_string_js(&no_git_plus).as_deref(),
            Some("https://github.com/npm/cli.git")
        );
    }

    #[test]
    fn browse_overloads() {
        let h = GitHost::from_url("npm/cli#main", &FillOpts::default()).unwrap();
        assert_eq!(
            h.browse(BrowseCall::Opts(FillOpts::default())).as_deref(),
            Some("https://github.com/npm/cli/tree/main")
        );
        assert_eq!(
            h.browse(BrowseCall::Path {
                path: "lib".into(),
                opts: FillOpts::default()
            })
            .as_deref(),
            Some("https://github.com/npm/cli/tree/main/lib")
        );
        assert_eq!(
            h.browse(BrowseCall::PathFragment {
                path: "lib".into(),
                fragment: "Some Heading".into(),
                opts: FillOpts::default()
            })
            .as_deref(),
            Some("https://github.com/npm/cli/tree/main/lib#some-heading")
        );
    }

    #[test]
    fn tarball_forces_committish() {
        let h = GitHost::from_url("npm/cli#v1", &FillOpts::default()).unwrap();
        let o = FillOpts {
            no_committish: Some(true),
            ..Default::default()
        };
        assert_eq!(
            h.tarball(&o).as_deref(),
            Some("https://codeload.github.com/npm/cli/tar.gz/v1")
        );
    }

    #[test]
    fn manifest_forms() {
        let manifest = serde_json::json!({ "repository": "npm/cli" });
        match GitHost::from_manifest(Some(&manifest), &FillOpts::default()) {
            Ok(Some(ManifestRepo::Host(h))) => assert_eq!(h.project, "cli"),
            other => panic!("unexpected: {other:?}"),
        }

        let manifest =
            serde_json::json!({ "repository": { "url": "git+https://github.com/npm/cli.git" } });
        assert!(matches!(
            GitHost::from_manifest(Some(&manifest), &FillOpts::default()),
            Ok(Some(ManifestRepo::Host(_)))
        ));

        let bare = serde_json::json!({ "name": "x" });
        match GitHost::from_manifest(Some(&bare), &FillOpts::default()) {
            Err(e) => assert_eq!(e, "no repository"),
            other => panic!("unexpected: {other:?}"),
        }

        // unknown host: the URL string comes back
        let manifest = serde_json::json!({ "repository": "https://example.com/a/b.git" });
        match GitHost::from_manifest(Some(&manifest), &FillOpts::default()) {
            Ok(Some(ManifestRepo::Url(u))) => assert_eq!(u, "https://example.com/a/b"),
            other => panic!("unexpected: {other:?}"),
        }

        assert!(matches!(
            GitHost::from_manifest(None, &FillOpts::default()),
            Ok(None)
        ));
    }

    #[test]
    fn cache_distinguishes_opts() {
        let a = GitHost::from_url("npm/cli", &FillOpts::default()).unwrap();
        let no_git_plus = FillOpts {
            no_git_plus: Some(true),
            ..Default::default()
        };
        let b = GitHost::from_url("npm/cli", &no_git_plus).unwrap();
        // separate cache entries, so the stored opts differ
        assert_eq!(a.opts, FillOpts::default());
        assert_eq!(b.opts, no_git_plus);
    }
}
