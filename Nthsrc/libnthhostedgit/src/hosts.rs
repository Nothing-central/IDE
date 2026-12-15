//! libnthhostedgit — hosts.rs
//! Port of hosted-git-info `lib/hosts.js`.
//!
//! Cargo deps (for the crate, cumulative with parse_url.rs):
//!   cargo add url percent-encoding
//!
//! JS shape: an object of default template functions, and one object per host
//! (github, bitbucket, gitlab, gist, sourcehut) merged over the defaults with
//! `Object.assign({}, defaults, host)`. Here: `Host` is a struct of function
//! pointers, `DEFAULTS` is the defaults object, and each host is built with
//! struct-update syntax (`..DEFAULTS`), which is the same layering.
//!
//! FLAG (design): in JS every template is a function that receives ONE options
//! object (`{...this, ...this.opts, ...opts}`, built by `GitHost.#fill` in
//! index.js). Here that object is `TemplateArgs`. JS lets callers put ANY key
//! into `opts`; only the keys the templates here actually read are
//! representable.
//!
//! FLAG (null / undefined rendering): JS template literals print a null user
//! as the text `null` and a missing value as `undefined`. A gist shortcut with
//! no user, e.g. `gist:abc`, therefore produces URLs containing `/null/`.
//! That is reproduced on purpose (`nul()` / `und()` below), not a bug in the
//! port.
//!
//! FLAG (null results): `bugstemplate: () => null` (sourcehut) returns `None`.
//! `index.js`'s `#fill` would throw a TypeError if `noGitPlus` is set and a
//! template returns null (`null.startsWith`). Handle that when porting
//! index.rs; it is not decided here.
//!
//! FLAG (whole file): `toLowerCase` (JS) vs `to_lowercase` (Rust) are separate
//! Unicode implementations; exotic input could differ.

use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use url::Url;

// ---------------------------------------------------------------------------
// encodeURIComponent
// ---------------------------------------------------------------------------

// JS encodeURIComponent leaves unescaped: A-Z a-z 0-9 - _ . ! ~ * ' ( )
const EU_SET: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');

fn encode_uri_component(s: &str) -> String {
    utf8_percent_encode(s, EU_SET).to_string()
}

// ---------------------------------------------------------------------------
// helpers from the top of hosts.js
// ---------------------------------------------------------------------------

/// JS: const maybeJoin = (...args) => args.every(arg => arg) ? args.join('') : ''
/// `None` and `Some("")` are the falsy values (JS null/undefined/'').
fn maybe_join(args: &[Option<&str>]) -> String {
    if args.iter().all(|a| matches!(a, Some(s) if !s.is_empty())) {
        args.iter().map(|a| a.unwrap()).collect::<String>()
    } else {
        String::new()
    }
}

/// JS: const maybeEncode = (arg) => arg ? encodeURIComponent(arg) : ''
fn maybe_encode(arg: Option<&str>) -> String {
    match arg {
        Some(s) if !s.is_empty() => encode_uri_component(s),
        _ => String::new(),
    }
}

/// `maybeEncode(committish || 'HEAD')`
fn encode_commit_or_head(a: &TemplateArgs) -> String {
    let c = match a.committish.as_deref() {
        Some(s) if !s.is_empty() => s,
        _ => "HEAD",
    };
    maybe_encode(Some(c))
}

/// `maybeEncode(committish)`
fn encode_commit(a: &TemplateArgs) -> String {
    maybe_encode(a.committish.as_deref())
}

/// `maybeEncode(committish) || 'HEAD'` (sourcehut; note the different
/// placement of `|| 'HEAD'` compared to the other hosts)
fn encode_commit_then_head(a: &TemplateArgs) -> String {
    let e = encode_commit(a);
    if e.is_empty() {
        "HEAD".to_string()
    } else {
        e
    }
}

/// How a JS template literal prints a possibly-null string.
fn nul(o: &Option<String>) -> &str {
    o.as_deref().unwrap_or("null")
}

/// How a JS template literal prints a possibly-undefined string.
fn und(o: Option<&'static str>) -> &'static str {
    o.unwrap_or("undefined")
}

/// JS:
///   const formatHashFragment = (f) => f.toLowerCase()
///     .replace(/^\W+/g, '')        // strip leading non-characters
///     .replace(/(?<!\W)\W+$/, '')  // strip trailing non-characters
///     .replace(/\//g, '')          // strip all slashes
///     .replace(/\W+/g, '-')        // replace remaining non-characters with '-'
///
/// `\W` (no `u` flag) is anything outside [A-Za-z0-9_].
/// FLAG: the second replace uses a lookbehind, which Rust's `regex` crate does
/// not support. `(?<!\W)\W+$` can only match the maximal run of non-word
/// characters at the very end (a start inside the run would be preceded by a
/// `\W`, which the lookbehind forbids), so it is equivalent to trimming that
/// trailing run. Done by hand instead of with a regex.
pub fn format_hash_fragment(f: &str) -> String {
    fn is_non_word(c: char) -> bool {
        !(c.is_ascii_alphanumeric() || c == '_')
    }
    let lower = f.to_lowercase();
    let s = lower.trim_start_matches(is_non_word); // ^\W+
    let s = s.trim_end_matches(is_non_word); // (?<!\W)\W+$
    let s: String = s.chars().filter(|c| *c != '/').collect(); // \/ -> ''
                                                               // \W+ -> '-'
    let mut out = String::with_capacity(s.len());
    let mut in_run = false;
    for c in s.chars() {
        if is_non_word(c) {
            if !in_run {
                out.push('-');
                in_run = true;
            }
        } else {
            out.push(c);
            in_run = false;
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

/// The options object every template receives. See the file header.
#[derive(Clone)]
pub struct TemplateArgs {
    /// the host name ("github", ...) — JS `type`
    pub type_: String,
    pub domain: String,
    /// JS `null` or a string
    pub user: Option<String>,
    /// JS `null` or a string
    pub auth: Option<String>,
    pub project: String,
    /// JS `null` / `undefined` / string
    pub committish: Option<String>,
    /// `#fill` sets this to `''` when missing and strips one leading `/`
    pub path: String,
    pub fragment: Option<String>,
    pub treepath: Option<&'static str>,
    pub blobpath: Option<&'static str>,
    pub editpath: Option<&'static str>,
    pub hashformat: fn(&str) -> String,
}

/// A template function. `None` is a JS `null` result.
pub type Template = fn(&TemplateArgs) -> Option<String>;

/// What a host's `extract` returns. JS returns `undefined` for "no match",
/// modelled as `Option<Extracted>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Extracted {
    /// JS `null` or a string
    pub user: Option<String>,
    pub project: String,
    /// `None` is JS `undefined`. FLAG for from_url.rs: JS then does
    /// `decodeURIComponent(segments.committish)`, and
    /// `decodeURIComponent(undefined)` is the STRING `"undefined"`. That
    /// happens for github URLs like `https://github.com/u/p/tree`.
    pub committish: Option<String>,
}

pub type Extract = fn(&Url) -> Option<Extracted>;

#[derive(Debug)]
pub struct Host {
    pub protocols: &'static [&'static str],
    pub domain: &'static str,
    pub treepath: Option<&'static str>,
    pub blobpath: Option<&'static str>,
    pub editpath: Option<&'static str>,

    pub sshtemplate: Template,
    pub sshurltemplate: Template,
    pub edittemplate: Template,
    pub browsetemplate: Template,
    pub browsetreetemplate: Template,
    pub browseblobtemplate: Template,
    pub docstemplate: Template,
    pub httpstemplate: Template,
    pub filetemplate: Template,
    pub shortcuttemplate: Template,
    pub pathtemplate: Template,
    pub bugstemplate: Template,
    /// Not in `defaults`; only github and gist define it.
    pub gittemplate: Option<Template>,
    /// Not in `defaults`; all five hosts define it.
    pub tarballtemplate: Option<Template>,

    pub hashformat: fn(&str) -> String,
    pub extract: Extract,
}

// ---------------------------------------------------------------------------
// defaults
// ---------------------------------------------------------------------------

fn d_ssh(a: &TemplateArgs) -> Option<String> {
    Some(format!(
        "git@{}:{}/{}.git{}",
        a.domain,
        nul(&a.user),
        a.project,
        maybe_join(&[Some("#"), a.committish.as_deref()])
    ))
}

fn d_sshurl(a: &TemplateArgs) -> Option<String> {
    Some(format!(
        "git+ssh://git@{}/{}/{}.git{}",
        a.domain,
        nul(&a.user),
        a.project,
        maybe_join(&[Some("#"), a.committish.as_deref()])
    ))
}

fn d_edit(a: &TemplateArgs) -> Option<String> {
    let enc = encode_commit_or_head(a);
    Some(format!(
        "https://{}/{}/{}{}",
        a.domain,
        nul(&a.user),
        a.project,
        maybe_join(&[
            Some("/"),
            a.editpath,
            Some("/"),
            Some(&enc),
            Some("/"),
            Some(&a.path),
        ])
    ))
}

fn d_browse(a: &TemplateArgs) -> Option<String> {
    let enc = encode_commit(a);
    Some(format!(
        "https://{}/{}/{}{}",
        a.domain,
        nul(&a.user),
        a.project,
        maybe_join(&[Some("/"), a.treepath, Some("/"), Some(&enc)])
    ))
}

fn d_browsetree(a: &TemplateArgs) -> Option<String> {
    let enc = encode_commit_or_head(a);
    let hf = (a.hashformat)(
        a.fragment
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(""),
    );
    Some(format!(
        "https://{}/{}/{}/{}/{}/{}{}",
        a.domain,
        nul(&a.user),
        a.project,
        und(a.treepath),
        enc,
        a.path,
        maybe_join(&[Some("#"), Some(&hf)])
    ))
}

fn d_browseblob(a: &TemplateArgs) -> Option<String> {
    let enc = encode_commit_or_head(a);
    let hf = (a.hashformat)(
        a.fragment
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(""),
    );
    Some(format!(
        "https://{}/{}/{}/{}/{}/{}{}",
        a.domain,
        nul(&a.user),
        a.project,
        und(a.blobpath),
        enc,
        a.path,
        maybe_join(&[Some("#"), Some(&hf)])
    ))
}

fn d_docs(a: &TemplateArgs) -> Option<String> {
    let enc = encode_commit(a);
    Some(format!(
        "https://{}/{}/{}{}#readme",
        a.domain,
        nul(&a.user),
        a.project,
        maybe_join(&[Some("/"), a.treepath, Some("/"), Some(&enc)])
    ))
}

fn d_https(a: &TemplateArgs) -> Option<String> {
    Some(format!(
        "git+https://{}{}/{}/{}.git{}",
        maybe_join(&[a.auth.as_deref(), Some("@")]),
        a.domain,
        nul(&a.user),
        a.project,
        maybe_join(&[Some("#"), a.committish.as_deref()])
    ))
}

fn d_file(a: &TemplateArgs) -> Option<String> {
    Some(format!(
        "https://{}/{}/{}/raw/{}/{}",
        a.domain,
        nul(&a.user),
        a.project,
        encode_commit_or_head(a),
        a.path
    ))
}

fn d_shortcut(a: &TemplateArgs) -> Option<String> {
    Some(format!(
        "{}:{}/{}{}",
        a.type_,
        nul(&a.user),
        a.project,
        maybe_join(&[Some("#"), a.committish.as_deref()])
    ))
}

fn d_path(a: &TemplateArgs) -> Option<String> {
    Some(format!(
        "{}/{}{}",
        nul(&a.user),
        a.project,
        maybe_join(&[Some("#"), a.committish.as_deref()])
    ))
}

fn d_bugs(a: &TemplateArgs) -> Option<String> {
    Some(format!(
        "https://{}/{}/{}/issues",
        a.domain,
        nul(&a.user),
        a.project
    ))
}

/// No JS default for `protocols`, `domain` or `extract`: every host defines
/// them. The values here are placeholders required only because Rust structs
/// have no "missing" field; every host below overrides all three.
fn no_extract(_: &Url) -> Option<Extracted> {
    None
}

const DEFAULTS: Host = Host {
    protocols: &[],
    domain: "",
    treepath: None,
    blobpath: None,
    editpath: None,
    sshtemplate: d_ssh,
    sshurltemplate: d_sshurl,
    edittemplate: d_edit,
    browsetemplate: d_browse,
    browsetreetemplate: d_browsetree,
    browseblobtemplate: d_browseblob,
    docstemplate: d_docs,
    httpstemplate: d_https,
    filetemplate: d_file,
    shortcuttemplate: d_shortcut,
    pathtemplate: d_path,
    bugstemplate: d_bugs,
    gittemplate: None,
    tarballtemplate: None,
    hashformat: format_hash_fragment,
    extract: no_extract,
};

// ---------------------------------------------------------------------------
// extract helpers
// ---------------------------------------------------------------------------

/// JS `url.hash.slice(1)`: the fragment without `#`, `""` when there is none.
/// (JS `hash` is `""` for both "no fragment" and an empty fragment, so both
/// give `""`.)
fn hash_slice1(url: &Url) -> String {
    url.fragment().unwrap_or("").to_string()
}

/// JS `url.pathname.split('/', limit)`. NOTE: JS `limit` TRUNCATES the result
/// (it does not keep the remainder in the last element), which is what
/// `take(limit)` does.
fn split_path(url: &Url, limit: usize) -> Vec<&str> {
    url.path().split('/').take(limit).collect()
}

/// `project.slice(0, -4)` after `project.endsWith('.git')`
fn strip_dot_git(s: &str) -> &str {
    s.strip_suffix(".git").unwrap_or(s)
}

fn non_empty(s: Option<&str>) -> Option<&str> {
    s.filter(|x| !x.is_empty())
}

// ---------------------------------------------------------------------------
// github
// ---------------------------------------------------------------------------

fn github_file(a: &TemplateArgs) -> Option<String> {
    Some(format!(
        "https://{}raw.githubusercontent.com/{}/{}/{}/{}",
        maybe_join(&[a.auth.as_deref(), Some("@")]),
        nul(&a.user),
        a.project,
        encode_commit_or_head(a),
        a.path
    ))
}

fn github_git(a: &TemplateArgs) -> Option<String> {
    Some(format!(
        "git://{}{}/{}/{}.git{}",
        maybe_join(&[a.auth.as_deref(), Some("@")]),
        a.domain,
        nul(&a.user),
        a.project,
        maybe_join(&[Some("#"), a.committish.as_deref()])
    ))
}

fn github_tarball(a: &TemplateArgs) -> Option<String> {
    Some(format!(
        "https://codeload.{}/{}/{}/tar.gz/{}",
        a.domain,
        nul(&a.user),
        a.project,
        encode_commit_or_head(a)
    ))
}

fn github_extract(url: &Url) -> Option<Extracted> {
    // let [, user, project, type, committish] = url.pathname.split('/', 5)
    let parts = split_path(url, 5);
    let user = parts.get(1).copied();
    let project = parts.get(2).copied();
    let typ = parts.get(3).copied();
    let mut committish: Option<String> = parts.get(4).map(|s| s.to_string());

    if let Some(t) = non_empty(typ) {
        if t != "tree" {
            return None;
        }
    }

    if non_empty(typ).is_none() {
        committish = Some(hash_slice1(url));
    }

    let project = project.map(strip_dot_git);

    let user = non_empty(user)?;
    let project = non_empty(project)?;

    Some(Extracted {
        user: Some(user.to_string()),
        project: project.to_string(),
        committish,
    })
}

// ---------------------------------------------------------------------------
// bitbucket
// ---------------------------------------------------------------------------

fn bitbucket_edit(a: &TemplateArgs) -> Option<String> {
    Some(format!(
        "https://{}/{}/{}{}",
        a.domain,
        nul(&a.user),
        a.project,
        maybe_join(&[
            Some("/"),
            a.treepath,
            Some("/"),
            Some(&encode_commit_or_head(a)),
            Some("/"),
            Some(&a.path),
            a.editpath,
        ])
    ))
}

fn bitbucket_tarball(a: &TemplateArgs) -> Option<String> {
    Some(format!(
        "https://{}/{}/{}/get/{}.tar.gz",
        a.domain,
        nul(&a.user),
        a.project,
        encode_commit_or_head(a)
    ))
}

fn bitbucket_extract(url: &Url) -> Option<Extracted> {
    // let [, user, project, aux] = url.pathname.split('/', 4)
    let parts = split_path(url, 4);
    let user = parts.get(1).copied();
    let project = parts.get(2).copied();
    let aux = parts.get(3).copied();

    if aux == Some("get") {
        return None;
    }

    let project = project.map(strip_dot_git);

    let user = non_empty(user)?;
    let project = non_empty(project)?;

    Some(Extracted {
        user: Some(user.to_string()),
        project: project.to_string(),
        committish: Some(hash_slice1(url)),
    })
}

// ---------------------------------------------------------------------------
// gitlab
// ---------------------------------------------------------------------------

fn gitlab_tarball(a: &TemplateArgs) -> Option<String> {
    // maybeEncode(user + '/' + project): a null user concatenates as "null"
    let up = format!("{}/{}", nul(&a.user), a.project);
    Some(format!(
        "https://{}/api/v4/projects/{}/repository/archive.tar.gz?sha={}",
        a.domain,
        maybe_encode(Some(&up)),
        encode_commit_or_head(a)
    ))
}

fn gitlab_extract(url: &Url) -> Option<Extracted> {
    // const path = url.pathname.slice(1)   (drops the first UTF-16 unit; a
    // hierarchical path always starts with '/', so one char is equivalent)
    let full = url.path();
    let mut it = full.chars();
    it.next();
    let path = it.as_str();

    if path.contains("/-/") || path.contains("/archive.tar.gz") {
        return None;
    }

    // const segments = path.split('/'); let project = segments.pop()
    let mut segments: Vec<&str> = path.split('/').collect();
    let project = segments.pop().unwrap_or("");
    let project = strip_dot_git(project);

    let user = segments.join("/");
    if user.is_empty() || project.is_empty() {
        return None;
    }

    Some(Extracted {
        user: Some(user),
        project: project.to_string(),
        committish: Some(hash_slice1(url)),
    })
}

// ---------------------------------------------------------------------------
// gist
// ---------------------------------------------------------------------------

fn gist_ssh(a: &TemplateArgs) -> Option<String> {
    Some(format!(
        "git@{}:{}.git{}",
        a.domain,
        a.project,
        maybe_join(&[Some("#"), a.committish.as_deref()])
    ))
}

fn gist_sshurl(a: &TemplateArgs) -> Option<String> {
    Some(format!(
        "git+ssh://git@{}/{}.git{}",
        a.domain,
        a.project,
        maybe_join(&[Some("#"), a.committish.as_deref()])
    ))
}

fn gist_edit(a: &TemplateArgs) -> Option<String> {
    Some(format!(
        "https://{}/{}/{}{}/{}",
        a.domain,
        nul(&a.user),
        a.project,
        maybe_join(&[Some("/"), Some(&encode_commit(a))]),
        und(a.editpath)
    ))
}

fn gist_browse(a: &TemplateArgs) -> Option<String> {
    Some(format!(
        "https://{}/{}{}",
        a.domain,
        a.project,
        maybe_join(&[Some("/"), Some(&encode_commit(a))])
    ))
}

fn gist_browsetree(a: &TemplateArgs) -> Option<String> {
    let hf = (a.hashformat)(&a.path);
    Some(format!(
        "https://{}/{}{}{}",
        a.domain,
        a.project,
        maybe_join(&[Some("/"), Some(&encode_commit(a))]),
        maybe_join(&[Some("#"), Some(&hf)])
    ))
}

// browseblobtemplate is identical to browsetreetemplate in the JS
fn gist_browseblob(a: &TemplateArgs) -> Option<String> {
    gist_browsetree(a)
}

fn gist_docs(a: &TemplateArgs) -> Option<String> {
    Some(format!(
        "https://{}/{}{}",
        a.domain,
        a.project,
        maybe_join(&[Some("/"), Some(&encode_commit(a))])
    ))
}

fn gist_https(a: &TemplateArgs) -> Option<String> {
    Some(format!(
        "git+https://{}/{}.git{}",
        a.domain,
        a.project,
        maybe_join(&[Some("#"), a.committish.as_deref()])
    ))
}

fn gist_file(a: &TemplateArgs) -> Option<String> {
    Some(format!(
        "https://gist.githubusercontent.com/{}/{}/raw{}/{}",
        nul(&a.user),
        a.project,
        maybe_join(&[Some("/"), Some(&encode_commit(a))]),
        a.path
    ))
}

fn gist_shortcut(a: &TemplateArgs) -> Option<String> {
    Some(format!(
        "{}:{}{}",
        a.type_,
        a.project,
        maybe_join(&[Some("#"), a.committish.as_deref()])
    ))
}

fn gist_path(a: &TemplateArgs) -> Option<String> {
    Some(format!(
        "{}{}",
        a.project,
        maybe_join(&[Some("#"), a.committish.as_deref()])
    ))
}

fn gist_bugs(a: &TemplateArgs) -> Option<String> {
    Some(format!("https://{}/{}", a.domain, a.project))
}

fn gist_git(a: &TemplateArgs) -> Option<String> {
    Some(format!(
        "git://{}/{}.git{}",
        a.domain,
        a.project,
        maybe_join(&[Some("#"), a.committish.as_deref()])
    ))
}

fn gist_tarball(a: &TemplateArgs) -> Option<String> {
    Some(format!(
        "https://codeload.github.com/gist/{}/tar.gz/{}",
        a.project,
        encode_commit_or_head(a)
    ))
}

/// JS: function (fragment) { return fragment && 'file-' + formatHashFragment(fragment) }
/// An empty fragment returns `''` (the falsy value itself).
fn gist_hashformat(fragment: &str) -> String {
    if fragment.is_empty() {
        String::new()
    } else {
        format!("file-{}", format_hash_fragment(fragment))
    }
}

fn gist_extract(url: &Url) -> Option<Extracted> {
    // let [, user, project, aux] = url.pathname.split('/', 4)
    let parts = split_path(url, 4);
    let user = parts.get(1).copied();
    let project = parts.get(2).copied();
    let aux = parts.get(3).copied();

    if aux == Some("raw") {
        return None;
    }

    let (user, project): (Option<&str>, &str) = match non_empty(project) {
        Some(p) => (user, p),
        None => {
            // if (!project) { if (!user) return; project = user; user = null }
            let u = non_empty(user)?;
            (None, u)
        }
    };

    let project = strip_dot_git(project);

    Some(Extracted {
        user: user.map(|s| s.to_string()),
        project: project.to_string(),
        committish: Some(hash_slice1(url)),
    })
}

// ---------------------------------------------------------------------------
// sourcehut
// ---------------------------------------------------------------------------

fn sourcehut_file(a: &TemplateArgs) -> Option<String> {
    Some(format!(
        "https://{}/{}/{}/blob/{}/{}",
        a.domain,
        nul(&a.user),
        a.project,
        encode_commit_then_head(a),
        a.path
    ))
}

fn sourcehut_https(a: &TemplateArgs) -> Option<String> {
    Some(format!(
        "https://{}/{}/{}{}",
        a.domain,
        nul(&a.user),
        a.project,
        maybe_join(&[Some("#"), a.committish.as_deref()])
    ))
}

fn sourcehut_tarball(a: &TemplateArgs) -> Option<String> {
    Some(format!(
        "https://{}/{}/{}/archive/{}.tar.gz",
        a.domain,
        nul(&a.user),
        a.project,
        encode_commit_then_head(a)
    ))
}

/// JS: bugstemplate: () => null
fn sourcehut_bugs(_: &TemplateArgs) -> Option<String> {
    None
}

fn sourcehut_extract(url: &Url) -> Option<Extracted> {
    // let [, user, project, aux] = url.pathname.split('/', 4)
    let parts = split_path(url, 4);
    let user = parts.get(1).copied();
    let project = parts.get(2).copied();
    let aux = parts.get(3).copied();

    // tarball url
    if aux == Some("archive") {
        return None;
    }

    let project = project.map(strip_dot_git);

    let user = non_empty(user)?;
    let project = non_empty(project)?;

    Some(Extracted {
        user: Some(user.to_string()),
        project: project.to_string(),
        committish: Some(hash_slice1(url)),
    })
}

// ---------------------------------------------------------------------------
// the hosts object
// ---------------------------------------------------------------------------

/// JS `hosts`, in insertion order (github, bitbucket, gitlab, gist,
/// sourcehut). Order matters: index.js registers hosts by iterating
/// `Object.entries(hosts)`.
pub static HOSTS: [(&str, Host); 5] = [
    (
        "github",
        Host {
            // First two are insecure and generally shouldn't be used any more,
            // but they are still supported.
            protocols: &["git:", "http:", "git+ssh:", "git+https:", "ssh:", "https:"],
            domain: "github.com",
            treepath: Some("tree"),
            blobpath: Some("blob"),
            editpath: Some("edit"),
            filetemplate: github_file,
            gittemplate: Some(github_git),
            tarballtemplate: Some(github_tarball),
            extract: github_extract,
            ..DEFAULTS
        },
    ),
    (
        "bitbucket",
        Host {
            protocols: &["git+ssh:", "git+https:", "ssh:", "https:"],
            domain: "bitbucket.org",
            treepath: Some("src"),
            blobpath: Some("src"),
            editpath: Some("?mode=edit"),
            edittemplate: bitbucket_edit,
            tarballtemplate: Some(bitbucket_tarball),
            extract: bitbucket_extract,
            ..DEFAULTS
        },
    ),
    (
        "gitlab",
        Host {
            protocols: &["git+ssh:", "git+https:", "ssh:", "https:"],
            domain: "gitlab.com",
            treepath: Some("tree"),
            blobpath: Some("tree"),
            editpath: Some("-/edit"),
            tarballtemplate: Some(gitlab_tarball),
            extract: gitlab_extract,
            ..DEFAULTS
        },
    ),
    (
        "gist",
        Host {
            protocols: &["git:", "git+ssh:", "git+https:", "ssh:", "https:"],
            domain: "gist.github.com",
            editpath: Some("edit"),
            sshtemplate: gist_ssh,
            sshurltemplate: gist_sshurl,
            edittemplate: gist_edit,
            browsetemplate: gist_browse,
            browsetreetemplate: gist_browsetree,
            browseblobtemplate: gist_browseblob,
            docstemplate: gist_docs,
            httpstemplate: gist_https,
            filetemplate: gist_file,
            shortcuttemplate: gist_shortcut,
            pathtemplate: gist_path,
            bugstemplate: gist_bugs,
            gittemplate: Some(gist_git),
            tarballtemplate: Some(gist_tarball),
            extract: gist_extract,
            hashformat: gist_hashformat,
            ..DEFAULTS
        },
    ),
    (
        "sourcehut",
        Host {
            protocols: &["git+ssh:", "https:"],
            domain: "git.sr.ht",
            treepath: Some("tree"),
            blobpath: Some("tree"),
            filetemplate: sourcehut_file,
            httpstemplate: sourcehut_https,
            tarballtemplate: Some(sourcehut_tarball),
            bugstemplate: sourcehut_bugs,
            extract: sourcehut_extract,
            ..DEFAULTS
        },
    ),
];

/// Look up a host by name (`hosts.github`, ...).
pub fn host(name: &str) -> Option<&'static Host> {
    HOSTS.iter().find(|(n, _)| *n == name).map(|(_, h)| h)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(
        name: &str,
        user: Option<&str>,
        project: &str,
        committish: Option<&str>,
    ) -> TemplateArgs {
        let h = host(name).unwrap();
        TemplateArgs {
            type_: name.to_string(),
            domain: h.domain.to_string(),
            user: user.map(|s| s.to_string()),
            auth: None,
            project: project.to_string(),
            committish: committish.map(|s| s.to_string()),
            path: String::new(),
            fragment: None,
            treepath: h.treepath,
            blobpath: h.blobpath,
            editpath: h.editpath,
            hashformat: h.hashformat,
        }
    }

    fn u(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn host_order_and_protocols() {
        let names: Vec<&str> = HOSTS.iter().map(|(n, _)| *n).collect();
        assert_eq!(
            names,
            ["github", "bitbucket", "gitlab", "gist", "sourcehut"]
        );
        assert_eq!(
            host("sourcehut").unwrap().protocols,
            &["git+ssh:", "https:"]
        );
        assert!(host("nope").is_none());
    }

    #[test]
    fn hash_fragment() {
        assert_eq!(format_hash_fragment("Hello World!"), "hello-world");
        assert_eq!(format_hash_fragment("  Foo/Bar  "), "foobar");
        assert_eq!(format_hash_fragment("a--b__c"), "a-b__c");
        assert_eq!(format_hash_fragment("///"), "");
        assert_eq!(format_hash_fragment("/a/b/"), "ab");
        assert_eq!(gist_hashformat(""), "");
        assert_eq!(gist_hashformat("Foo Bar"), "file-foo-bar");
    }

    #[test]
    fn github_templates() {
        let h = host("github").unwrap();
        let a = args("github", Some("npm"), "cli", Some("v1"));
        assert_eq!(
            (h.sshtemplate)(&a).unwrap(),
            "git@github.com:npm/cli.git#v1"
        );
        assert_eq!(
            (h.sshurltemplate)(&a).unwrap(),
            "git+ssh://git@github.com/npm/cli.git#v1"
        );
        assert_eq!(
            (h.httpstemplate)(&a).unwrap(),
            "git+https://github.com/npm/cli.git#v1"
        );
        assert_eq!((h.shortcuttemplate)(&a).unwrap(), "github:npm/cli#v1");
        assert_eq!((h.pathtemplate)(&a).unwrap(), "npm/cli#v1");
        assert_eq!(
            (h.bugstemplate)(&a).unwrap(),
            "https://github.com/npm/cli/issues"
        );
        assert_eq!(
            (h.tarballtemplate.unwrap())(&a).unwrap(),
            "https://codeload.github.com/npm/cli/tar.gz/v1"
        );
        assert_eq!(
            (h.gittemplate.unwrap())(&a).unwrap(),
            "git://github.com/npm/cli.git#v1"
        );
        assert_eq!(
            (h.browsetemplate)(&a).unwrap(),
            "https://github.com/npm/cli/tree/v1"
        );
        assert_eq!(
            (h.docstemplate)(&a).unwrap(),
            "https://github.com/npm/cli/tree/v1#readme"
        );

        // with auth
        let mut b = a.clone();
        b.auth = Some("u:p".to_string());
        assert_eq!(
            (h.httpstemplate)(&b).unwrap(),
            "git+https://u:p@github.com/npm/cli.git#v1"
        );

        // no committish
        let c = args("github", Some("npm"), "cli", None);
        assert_eq!(
            (h.tarballtemplate.unwrap())(&c).unwrap(),
            "https://codeload.github.com/npm/cli/tar.gz/HEAD"
        );
        assert_eq!(
            (h.browsetemplate)(&c).unwrap(),
            "https://github.com/npm/cli"
        );
    }

    #[test]
    fn github_file_edit_and_browsetree() {
        let h = host("github").unwrap();
        let mut a = args("github", Some("npm"), "cli", Some("v1"));
        a.path = "package.json".to_string();
        assert_eq!(
            (h.filetemplate)(&a).unwrap(),
            "https://raw.githubusercontent.com/npm/cli/v1/package.json"
        );

        a.path = "a.js".to_string();
        assert_eq!(
            (h.edittemplate)(&a).unwrap(),
            "https://github.com/npm/cli/edit/v1/a.js"
        );
        // QUIRK kept: an empty path makes maybeJoin return '' for the whole tail
        a.path = String::new();
        assert_eq!((h.edittemplate)(&a).unwrap(), "https://github.com/npm/cli");

        a.path = "lib".to_string();
        assert_eq!(
            (h.browsetreetemplate)(&a).unwrap(),
            "https://github.com/npm/cli/tree/v1/lib"
        );
        a.fragment = Some("Some Heading".to_string());
        assert_eq!(
            (h.browsetreetemplate)(&a).unwrap(),
            "https://github.com/npm/cli/tree/v1/lib#some-heading"
        );
    }

    #[test]
    fn bitbucket_gitlab_sourcehut_templates() {
        let h = host("bitbucket").unwrap();
        let mut a = args("bitbucket", Some("u"), "p", None);
        a.path = "f".to_string();
        assert_eq!(
            (h.edittemplate)(&a).unwrap(),
            "https://bitbucket.org/u/p/src/HEAD/f?mode=edit"
        );

        let h = host("gitlab").unwrap();
        let a = args("gitlab", Some("a/b"), "c", None);
        assert_eq!(
            (h.tarballtemplate.unwrap())(&a).unwrap(),
            "https://gitlab.com/api/v4/projects/a%2Fb%2Fc/repository/archive.tar.gz?sha=HEAD"
        );

        let h = host("sourcehut").unwrap();
        let a = args("sourcehut", Some("~u"), "p", None);
        assert_eq!((h.bugstemplate)(&a), None);
        assert_eq!(
            (h.tarballtemplate.unwrap())(&a).unwrap(),
            "https://git.sr.ht/~u/p/archive/HEAD.tar.gz"
        );
        let a = args("sourcehut", Some("~u"), "p", Some("v1"));
        assert_eq!(
            (h.tarballtemplate.unwrap())(&a).unwrap(),
            "https://git.sr.ht/~u/p/archive/v1.tar.gz"
        );
    }

    #[test]
    fn gist_templates_and_null_quirk() {
        let h = host("gist").unwrap();
        let a = args("gist", None, "abc", None);
        assert_eq!((h.sshtemplate)(&a).unwrap(), "git@gist.github.com:abc.git");
        assert_eq!((h.shortcuttemplate)(&a).unwrap(), "gist:abc");
        let mut a = a;
        a.path = "x.js".to_string();
        // QUIRK kept: a null user prints as the text "null"
        assert_eq!(
            (h.filetemplate)(&a).unwrap(),
            "https://gist.githubusercontent.com/null/abc/raw/x.js"
        );
    }

    #[test]
    fn github_extract_cases() {
        let e = github_extract(&u("https://github.com/npm/cli.git")).unwrap();
        assert_eq!(e.user.as_deref(), Some("npm"));
        assert_eq!(e.project, "cli");
        assert_eq!(e.committish.as_deref(), Some(""));

        let e = github_extract(&u("https://github.com/npm/cli/tree/main")).unwrap();
        assert_eq!(e.committish.as_deref(), Some("main"));

        let e = github_extract(&u("https://github.com/npm/cli#abc")).unwrap();
        assert_eq!(e.committish.as_deref(), Some("abc"));

        assert!(github_extract(&u("https://github.com/npm/cli/blob/x")).is_none());
        assert!(github_extract(&u("https://github.com/npm")).is_none());

        // type === 'tree' with no 5th segment: committish is JS `undefined`
        let e = github_extract(&u("https://github.com/npm/cli/tree")).unwrap();
        assert_eq!(e.committish, None);
    }

    #[test]
    fn other_extract_cases() {
        let e = gitlab_extract(&u("https://gitlab.com/g/sub/proj.git")).unwrap();
        assert_eq!(e.user.as_deref(), Some("g/sub"));
        assert_eq!(e.project, "proj");
        assert!(gitlab_extract(&u("https://gitlab.com/g/p/-/tree/x")).is_none());
        assert!(gitlab_extract(&u("https://gitlab.com/g/p/archive.tar.gz")).is_none());

        let e = gist_extract(&u("https://gist.github.com/abc123")).unwrap();
        assert_eq!(e.user, None);
        assert_eq!(e.project, "abc123");
        let e = gist_extract(&u("https://gist.github.com/me/abc123")).unwrap();
        assert_eq!(e.user.as_deref(), Some("me"));
        assert!(gist_extract(&u("https://gist.github.com/me/abc123/raw")).is_none());

        assert!(bitbucket_extract(&u("https://bitbucket.org/u/p/get/x")).is_none());
        let e = bitbucket_extract(&u("https://bitbucket.org/u/p.git")).unwrap();
        assert_eq!(e.project, "p");

        let e = sourcehut_extract(&u("https://git.sr.ht/~u/p")).unwrap();
        assert_eq!(e.user.as_deref(), Some("~u"));
        assert!(sourcehut_extract(&u("https://git.sr.ht/~u/p/archive/x")).is_none());
    }
}
