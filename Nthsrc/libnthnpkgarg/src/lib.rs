//! libnthnpkgarg — port of npm-package-arg (`lib/npa.js`).
//!
//! NEW CRATE. Name follows the locked convention; the package is not an
//! `@npmcli/*` package, so it is `libnth` + the package name.
//!
//! JS exports one function with properties:
//!   module.exports = npa
//!   module.exports.resolve = resolve
//!   module.exports.toPurl = toPurl
//!   module.exports.Result = Result
//! Here those are `npa`, `resolve`, `to_purl` and the `Spec` struct
//! (see the naming FLAG below).
//!
//! FLAG (naming): the JS class is `Result`. `Result` is Rust's prelude enum,
//! so the type is `Spec`; `Spec` is also what every caller in the JS codebase
//! calls a parsed "spec". Only the name differs.
//!
//! FLAG (object argument): JS `npa(arg)` accepts an object as well as a
//! string (`{ name, rawSpec, where, raw }`, or a previous Result). `npa` here
//! takes `&str`; `from_object` is the equivalent entry point for the
//! `{ name, rawSpec, where }` form.
//!
//! FLAG (paths): `where` is a `&Path`. JS `path` is `node:path` (or
//! `node:path/win32` on Windows). `absolute` / `lexical_normalize` /
//! `path_relative` are hand-written equivalents of `path.resolve` and
//! `path.relative`: lexical only, no symlink resolution (like Node), and
//! `path_relative` ignores a Windows drive-letter mismatch (Node returns the
//! absolute target in that case).
//!
//! FLAG (file: URLs): JS relies on the WHATWG `URL` class, including its
//! `file:` normalization. The `url` crate is a separate implementation; for a
//! `file:` URL without an authority the parsed path may lack the leading `/`,
//! which is normalized in `from_file` (flagged there).
//!
//! FLAG (decodeURIComponent): JS throws `URIError` on a malformed escape.
//! `decode_uri_component` returns `Err`; callers surface it as a plain error.

use libnthhostedgit::{FillOpts, GitHost};
use libnthsemver::{valid, valid_range};
use libnthvalidatename::validate;
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use serde_json::{Map, Value};
use std::fmt;
use std::path::{Component, Path, PathBuf};

const DEFAULT_REGISTRY: &str = "https://registry.npmjs.org";

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

/// JS errors carry `code` sometimes (`EINVALIDPACKAGENAME`, `EINVALIDTAGNAME`,
/// `EINVALIDPURLTYPE`, `EUNSUPPORTEDPROTOCOL`) and not other times.
#[derive(Debug, Clone)]
pub struct NpaError {
    pub code: Option<String>,
    pub message: String,
}

impl NpaError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        NpaError {
            code: Some(code.to_string()),
            message: message.into(),
        }
    }

    pub fn plain(message: impl Into<String>) -> Self {
        NpaError {
            code: None,
            message: message.into(),
        }
    }
}

impl fmt::Display for NpaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for NpaError {}

fn invalid_package_name(name: &str, errors: &[String], raw: &str) -> NpaError {
    NpaError::new(
        "EINVALIDPACKAGENAME",
        format!(
            "Invalid package name \"{name}\" of package \"{raw}\": {}.",
            errors.join("; ")
        ),
    )
}

fn invalid_tag_name(name: &str, raw: &str) -> NpaError {
    NpaError::new(
        "EINVALIDTAGNAME",
        format!(
            "Invalid tag name \"{name}\" of package \"{raw}\": Tags may not have any characters that encodeURIComponent encodes."
        ),
    )
}

/// JS `Result.type` — `undefined` is `None`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpecType {
    File,
    Directory,
    Git,
    Remote,
    Version,
    Range,
    Tag,
    Alias,
}

impl SpecType {
    pub fn as_str(self) -> &'static str {
        match self {
            SpecType::File => "file",
            SpecType::Directory => "directory",
            SpecType::Git => "git",
            SpecType::Remote => "remote",
            SpecType::Version => "version",
            SpecType::Range => "range",
            SpecType::Tag => "tag",
            SpecType::Alias => "alias",
        }
    }
}

/// `class Result` — see the naming FLAG in the file header.
#[derive(Debug, Clone)]
pub struct Spec {
    pub type_: Option<SpecType>,
    pub registry: Option<bool>,
    pub where_: PathBuf,
    pub raw: String,
    pub name: Option<String>,
    pub escaped_name: Option<String>,
    pub scope: Option<String>,
    pub raw_spec: Option<String>,
    /// JS `null`/`undefined` -> `None`
    pub save_spec: Option<String>,
    /// JS `null`/`undefined` -> `None`
    pub fetch_spec: Option<String>,
    pub git_range: Option<String>,
    pub git_committish: Option<String>,
    pub git_subdir: Option<String>,
    pub sub_spec: Option<Box<Spec>>,
    pub hosted: Option<GitHost>,
    pub from_argument: bool,
}

impl Spec {
    fn new(
        raw: Option<&str>,
        name: Option<&str>,
        raw_spec: Option<&str>,
        from_argument: bool,
    ) -> Spec {
        let raw = match raw {
            Some(r) => r.to_string(),
            None => match name {
                Some(n) => format!("{n}@{}", raw_spec.unwrap_or("")),
                None => raw_spec.unwrap_or("").to_string(),
            },
        };
        Spec {
            type_: None,
            registry: None,
            where_: PathBuf::new(),
            raw,
            name: None,
            escaped_name: None,
            scope: None,
            raw_spec: Some(raw_spec.unwrap_or("").to_string()),
            save_spec: None,
            fetch_spec: None,
            git_range: None,
            git_committish: None,
            git_subdir: None,
            sub_spec: None,
            hosted: None,
            from_argument,
        }
    }

    /// JS `setName(name)`.
    fn set_name(&mut self, name: &str) -> Result<(), NpaError> {
        let valid = validate(name);
        if !valid.valid_for_old_packages {
            return Err(invalid_package_name(
                name,
                &valid.errors.unwrap_or_default(),
                &self.raw,
            ));
        }

        self.name = Some(name.to_string());
        // JS: name.slice(0, name.indexOf('/')) when name[0] === '@'
        // (indexOf('/') is always > 0 for a valid scoped name).
        self.scope = if name.starts_with('@') {
            Some(match name.find('/') {
                Some(i) => name[..i].to_string(),
                None => name.to_string(),
            })
        } else {
            None
        };
        // scoped packages in couch must have slash url-encoded, e.g. @foo%2Fbar
        self.escaped_name = Some(name.replacen('/', "%2f", 1));
        Ok(())
    }

    /// JS `toString()`.
    pub fn to_string_js(&self) -> String {
        let mut full: Vec<String> = Vec::new();
        if let Some(name) = &self.name {
            if !name.is_empty() {
                full.push(name.clone());
            }
        }
        let spec = self
            .save_spec
            .clone()
            .or_else(|| self.fetch_spec.clone())
            .or_else(|| self.raw_spec.clone());
        if let Some(spec) = spec {
            if !spec.is_empty() {
                full.push(spec);
            }
        }
        if full.is_empty() {
            self.raw.clone()
        } else {
            full.join("@")
        }
    }

    /// JS `toJSON()` — every own field except `hosted`.
    pub fn to_json(&self) -> Value {
        let mut m = Map::new();
        if let Some(t) = self.type_ {
            m.insert("type".to_string(), Value::String(t.as_str().to_string()));
        }
        if let Some(r) = self.registry {
            m.insert("registry".to_string(), Value::Bool(r));
        }
        m.insert(
            "where".to_string(),
            Value::String(self.where_.to_string_lossy().into_owned()),
        );
        m.insert("raw".to_string(), Value::String(self.raw.clone()));
        if let Some(v) = &self.name {
            m.insert("name".to_string(), Value::String(v.clone()));
        }
        if let Some(v) = &self.escaped_name {
            m.insert("escapedName".to_string(), Value::String(v.clone()));
        }
        if let Some(v) = &self.scope {
            m.insert("scope".to_string(), Value::String(v.clone()));
        }
        m.insert(
            "rawSpec".to_string(),
            Value::String(self.raw_spec.clone().unwrap_or_default()),
        );
        if let Some(v) = &self.save_spec {
            m.insert("saveSpec".to_string(), Value::String(v.clone()));
        }
        if let Some(v) = &self.fetch_spec {
            m.insert("fetchSpec".to_string(), Value::String(v.clone()));
        }
        if let Some(v) = &self.git_range {
            m.insert("gitRange".to_string(), Value::String(v.clone()));
        }
        if let Some(v) = &self.git_committish {
            m.insert("gitCommittish".to_string(), Value::String(v.clone()));
        }
        if let Some(v) = &self.git_subdir {
            m.insert("gitSubdir".to_string(), Value::String(v.clone()));
        }
        m.insert("fromArgument".to_string(), Value::Bool(self.from_argument));
        Value::Object(m)
    }
}

// ---------------------------------------------------------------------------
// regex equivalents
// ---------------------------------------------------------------------------

fn has_slashes(s: &str) -> bool {
    if cfg!(windows) {
        s.contains('\\') || s.contains('/')
    } else {
        s.contains('/')
    }
}

/// JS `isURL = /^(?:git[+])?[a-z]+:/i`
fn is_url(s: &str) -> bool {
    let rest = if s.len() >= 4 && s.is_char_boundary(4) && s[..4].eq_ignore_ascii_case("git+") {
        &s[4..]
    } else {
        s
    };
    let end = rest.char_indices().find(|(_, c)| !c.is_ascii_alphabetic());
    match end {
        Some((i, c)) => i > 0 && c == ':',
        None => false,
    }
}

/// JS `isGit = /^[^@]+@[^:.]+\.[^:]+:.+$/i`
fn is_git(s: &str) -> bool {
    let at = match s.find('@') {
        Some(i) if i > 0 => i,
        _ => return false,
    };
    let rest = &s[at + 1..];
    let mut dot = None;
    for (i, c) in rest.char_indices() {
        if c == ':' {
            return false;
        }
        if c == '.' {
            dot = Some(i);
            break;
        }
    }
    let dot = match dot {
        Some(d) if d > 0 => d,
        _ => return false,
    };
    let after_dot = &rest[dot + 1..];
    match after_dot.find(':') {
        Some(i) if i > 0 => !after_dot[i + 1..].is_empty(),
        _ => false,
    }
}

/// JS `isFileType = /[.](?:tgz|tar\.gz|tar)$/i`
fn is_file_type(s: &str) -> bool {
    let lower = s.to_lowercase();
    lower.ends_with(".tgz") || lower.ends_with(".tar.gz") || lower.ends_with(".tar")
}

/// JS `isPortNumber = /:[0-9]+(\/|$)/i`
fn is_port_number(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b':' {
            let mut j = i + 1;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            if j > i + 1 && (j == b.len() || b[j] == b'/') {
                return true;
            }
        }
        i += 1;
    }
    false
}

/// JS `isWindowsFile = /^(?:[.]|~[/]|[/\\]|[a-zA-Z]:)/`
fn is_windows_file(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some('.') => true,
        Some('~') => s[1..].starts_with('/'),
        Some('/') | Some('\\') => true,
        Some(c) if c.is_ascii_alphabetic() => s[1..].starts_with(':'),
        _ => false,
    }
}

/// JS `isPosixFile = /^(?:[.]|~[/]|[/]|[a-zA-Z]:)/`
fn is_posix_file(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some('.') => true,
        Some('~') => s[1..].starts_with('/'),
        Some('/') => true,
        Some(c) if c.is_ascii_alphabetic() => s[1..].starts_with(':'),
        _ => false,
    }
}

fn is_file_spec(spec: &str) -> bool {
    if spec.is_empty() {
        return false;
    }
    if spec.to_lowercase().starts_with("file:") {
        return true;
    }
    if cfg!(windows) {
        is_windows_file(spec)
    } else {
        is_posix_file(spec)
    }
}

fn is_alias_spec(spec: &str) -> bool {
    !spec.is_empty() && spec.to_lowercase().starts_with("npm:")
}

// ---------------------------------------------------------------------------
// paths
// ---------------------------------------------------------------------------

/// JS `pathToFileURL`'s character table (`src/node_url.cc`).
fn encoded_path_char(c: char) -> Option<&'static str> {
    Some(match c {
        '\0' => "%00",
        '\t' => "%09",
        '\n' => "%0A",
        '\r' => "%0D",
        ' ' => "%20",
        '"' => "%22",
        '#' => "%23",
        '%' => "%25",
        '?' => "%3F",
        '[' => "%5B",
        '\\' => {
            if cfg!(windows) {
                "/"
            } else {
                "%5C"
            }
        }
        ']' => "%5D",
        '^' => "%5E",
        '|' => "%7C",
        '~' => "%7E",
        _ => return None,
    })
}

fn path_to_file_url(s: &str) -> String {
    let mut result = String::new();
    for c in s.chars() {
        match encoded_path_char(c) {
            Some(enc) => result.push_str(enc),
            None => result.push(c),
        }
    }
    if result.starts_with("file:") {
        result
    } else {
        format!("file:{result}")
    }
}

/// Lexical `path.resolve` normalization (no symlink resolution, like Node).
fn lexical_normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn absolute(p: &Path) -> PathBuf {
    if p.is_absolute() {
        lexical_normalize(p)
    } else {
        let cwd = std::env::current_dir().unwrap_or_default();
        lexical_normalize(&cwd.join(p))
    }
}

/// JS `path.relative(from, to)`.
fn path_relative(from: &Path, to: &Path) -> PathBuf {
    let from = absolute(from);
    let to = absolute(to);
    let f: Vec<Component<'_>> = from.components().collect();
    let t: Vec<Component<'_>> = to.components().collect();
    let mut i = 0;
    while i < f.len() && i < t.len() && f[i] == t[i] {
        i += 1;
    }
    let mut out = PathBuf::new();
    for _ in i..f.len() {
        out.push("..");
    }
    for c in &t[i..] {
        out.push(c.as_os_str());
    }
    out
}

fn homedir() -> PathBuf {
    // FLAG: node's os.homedir() consults the OS; these are the two variables
    // it effectively uses on unix/windows.
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_default()
}

/// JS `decodeURIComponent` — `Err` where JS throws `URIError`.
fn decode_uri_component(s: &str) -> Result<String, NpaError> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = bytes
                .get(i + 1..i + 3)
                .ok_or_else(|| NpaError::plain("URI malformed"))?;
            if !hex.iter().all(u8::is_ascii_hexdigit) {
                return Err(NpaError::plain("URI malformed"));
            }
            i += 3;
        } else {
            i += 1;
        }
    }
    percent_encoding::percent_decode_str(s)
        .decode_utf8()
        .map(|c| c.into_owned())
        .map_err(|_| NpaError::plain("URI malformed"))
}

// encodeURIComponent leaves unescaped: A-Z a-z 0-9 - _ . ! ~ * ' ( )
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

// The file: fixup regexes from from-file()
fn is_file_double_slash_with_host(s: &str) -> bool {
    // /^file:\/\/[^/]/
    s.starts_with("file://") && !s[7..].starts_with('/')
}

fn is_dotdot_prefix(rest: &str) -> bool {
    // /^\/{1,3}\.\.?(\/|$)/
    let slashes = rest.chars().take_while(|c| *c == '/').count();
    if !(1..=3).contains(&slashes) {
        return false;
    }
    let after = &rest[slashes..];
    if !after.starts_with('.') {
        return false;
    }
    let after = &after[1..];
    let after = after.strip_prefix('.').unwrap_or(after);
    after.is_empty() || after.starts_with('/')
}

fn strip_file_slashes(raw_spec: &str) -> String {
    // replace(/^file:\/{1,3}/, 'file:')
    let body = &raw_spec[5..];
    let n = body.chars().take_while(|c| *c == '/').count();
    format!("file:{}", &body[n..])
}

// ---------------------------------------------------------------------------
// resolve
// ---------------------------------------------------------------------------

/// JS `resolve(name, spec, where, arg)`.
pub fn resolve(
    name: Option<&str>,
    spec: Option<&str>,
    where_: Option<&Path>,
    arg: Option<&str>,
) -> Result<Spec, NpaError> {
    let raw_spec = spec.unwrap_or("");
    let mut res = Spec::new(arg, name, Some(raw_spec), arg.is_some());

    if let Some(name) = name {
        res.set_name(name)?;
    }

    let where_ = where_
        .map(Path::to_path_buf)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());

    if is_file_spec(raw_spec) {
        return from_file(res, &where_);
    } else if is_alias_spec(raw_spec) {
        return from_alias(res, &where_);
    }

    let hosted = GitHost::from_url(
        raw_spec,
        &FillOpts {
            no_git_plus: Some(true),
            no_committish: Some(true),
            ..Default::default()
        },
    );
    if let Some(hosted) = hosted {
        return from_hosted_git(res, hosted);
    } else if !raw_spec.is_empty() && is_url(raw_spec) {
        return from_url(res);
    } else if !raw_spec.is_empty() && (has_slashes(raw_spec) || is_file_type(raw_spec)) {
        return from_file(res, &where_);
    }

    from_registry(res)
}

/// JS `npa(arg, where)`.
pub fn npa(arg: &str, where_: Option<&Path>) -> Result<Spec, NpaError> {
    // Skip possible leading @
    let name_ends_at = arg[1.min(arg.len())..]
        .find('@')
        .map(|i| i + 1)
        .map(|i| i as isize)
        .unwrap_or(-1);
    let name_part = if name_ends_at > 0 {
        &arg[..name_ends_at as usize]
    } else {
        arg
    };

    let name: Option<String>;
    let spec: String;

    if is_url(arg) {
        name = None;
        spec = arg.to_string();
    } else if is_git(arg) {
        name = None;
        spec = format!("git+ssh://{arg}");
    } else if !name_part.starts_with('@') && (has_slashes(name_part) || is_file_type(name_part)) {
        name = None;
        spec = arg.to_string();
    } else if name_ends_at > 0 {
        name = Some(name_part.to_string());
        let rest = &arg[name_ends_at as usize + 1..];
        spec = if rest.is_empty() {
            "*".to_string()
        } else {
            rest.to_string()
        };
    } else {
        let valid = validate(arg);
        if valid.valid_for_old_packages {
            name = Some(arg.to_string());
            spec = "*".to_string();
        } else {
            name = None;
            spec = arg.to_string();
        }
    }

    resolve(name.as_deref(), Some(&spec), where_, Some(arg))
}

/// FLAG: the JS object-argument overload (`npa({ name, rawSpec, where })`).
pub fn from_object(
    name: Option<&str>,
    raw_spec: Option<&str>,
    where_: Option<&Path>,
) -> Result<Spec, NpaError> {
    match (name, raw_spec) {
        (Some(n), Some(s)) => resolve(Some(n), Some(s), where_, None),
        _ => Err(NpaError::plain(
            "object argument without name/rawSpec is not representable here",
        )),
    }
}

/// JS `toPurl(arg, reg = defaultRegistry)`.
pub fn to_purl(arg: &str, reg: Option<&str>) -> Result<String, NpaError> {
    let res = npa(arg, None)?;

    if res.type_ != Some(SpecType::Version) {
        return Err(NpaError::new(
            "EINVALIDPURLTYPE",
            format!(
                "Invalid type \"{}\" of package \"{}\": Purl can only be generated for \"version\" types.",
                res.type_.map(SpecType::as_str).unwrap_or("undefined"),
                res.raw
            ),
        ));
    }

    let name = res.name.clone().unwrap_or_default();
    let name = match name.strip_prefix('@') {
        Some(rest) => format!("%40{rest}"),
        None => name,
    };
    let mut purl = format!(
        "pkg:npm/{name}@{}",
        res.raw_spec.clone().unwrap_or_default()
    );
    if let Some(reg) = reg {
        if reg != DEFAULT_REGISTRY {
            purl.push_str(&format!("?repository_url={reg}"));
        }
    }
    Ok(purl)
}

// ---------------------------------------------------------------------------
// file specs
// ---------------------------------------------------------------------------

fn from_file(mut res: Spec, where_: &Path) -> Result<Spec, NpaError> {
    let raw_spec_input = res.raw_spec.clone().unwrap_or_default();
    res.type_ = Some(if is_file_type(&raw_spec_input) {
        SpecType::File
    } else {
        SpecType::Directory
    });
    res.where_ = where_.to_path_buf();

    let mut raw_spec = path_to_file_url(&raw_spec_input);

    if raw_spec.starts_with("file:/") {
        // XXX backwards compatibility lack of compliance with RFC 8089

        // turn file://path into file:/path
        if is_file_double_slash_with_host(&raw_spec) {
            raw_spec = format!("file:/{}", &raw_spec[5..]);
        }

        // turn file:/../path into file:../path
        // for 1 or 3 leading slashes (2 is already ruled out above)
        if is_dotdot_prefix(&raw_spec[5..]) {
            raw_spec = strip_file_slashes(&raw_spec);
        }
    }

    // always put the '/' on "where", or else file:foo from /path/to/bar goes
    // to /path/to/foo, when we want it to be /path/to/bar/foo
    let base = format!("{}/", path_to_file_url(&absolute(where_).to_string_lossy()));

    let resolved_url = url::Url::parse(&base)
        .and_then(|b| b.join(&raw_spec))
        .map_err(|_| NpaError::plain("Invalid file: URL, must comply with RFC 8089"))?;
    let spec_url = url::Url::parse(&raw_spec)
        .map_err(|_| NpaError::plain("Invalid file: URL, must comply with RFC 8089"))?;

    // FLAG: the `url` crate may parse an authority-less file: URL with a path
    // that lacks the leading '/', which JS's URL always has. Normalized here.
    let file_path = |u: &url::Url| -> String {
        let p = u.path();
        if u.scheme() == "file" && !p.starts_with('/') {
            format!("/{p}")
        } else {
            p.to_string()
        }
    };

    let spec_path = percent_encoding::percent_decode_str(&file_path(&spec_url))
        .decode_utf8_lossy()
        .into_owned();
    let resolved_path = percent_encoding::percent_decode_str(&file_path(&resolved_url))
        .decode_utf8_lossy()
        .into_owned();

    // FLAG: the `/C:/blah` -> `C:/blah` windows fixup is not applied; these are
    // unix paths.
    if cfg!(windows) {
        return Err(NpaError::plain(
            "windows file spec paths are not ported (see the file header)",
        ));
    }

    let resolved_path = if spec_path.starts_with("/~/") || spec_path == "/~" {
        // replace ~ with homedir, but keep the ~ in the saveSpec
        res.save_spec = Some(format!("file:{}", &spec_path[1..]));
        absolute(&homedir().join(spec_path.get(3..).unwrap_or("")))
    } else if !Path::new(&raw_spec[5..]).is_absolute() {
        res.save_spec = Some(format!(
            "file:{}",
            path_relative(where_, Path::new(&resolved_path)).to_string_lossy()
        ));
        PathBuf::from(&resolved_path)
    } else {
        res.save_spec = Some(format!(
            "file:{}",
            absolute(Path::new(&resolved_path)).to_string_lossy()
        ));
        PathBuf::from(&resolved_path)
    };

    res.fetch_spec = Some(absolute(&resolved_path).to_string_lossy().into_owned());
    res.save_spec = res.save_spec.map(|s| s.replace('\\', "/"));

    if let Some(save) = &res.save_spec {
        if save.starts_with("file://") {
            // normalization of \\win32\root paths can cause a double / which
            // we don't want
            res.save_spec = Some(format!("file:/{}", &save[7..]));
        }
    }

    Ok(res)
}

// ---------------------------------------------------------------------------
// hosted git / url / alias / registry
// ---------------------------------------------------------------------------

/// sets res.gitCommittish, res.gitRange, res.gitSubdir
fn set_git_attrs(res: &mut Spec, committish: Option<&str>) -> Result<(), NpaError> {
    let committish = match committish {
        Some(c) if !c.is_empty() => c,
        _ => {
            res.git_committish = None;
            return Ok(());
        }
    };

    for part in committish.split("::") {
        if !part.contains(':') {
            if res.git_range.is_some() {
                return Err(NpaError::plain(
                    "cannot override existing semver range with a committish",
                ));
            }
            if res.git_committish.is_some() {
                return Err(NpaError::plain(
                    "cannot override existing committish with a second committish",
                ));
            }
            res.git_committish = Some(part.to_string());
            continue;
        }

        // JS destructures `part.split(':')`, so a value containing ':' is
        // truncated at the second colon.
        let colon = part.find(':').unwrap_or(part.len());
        let name = &part[..colon];
        let value = part.get(colon + 1..).unwrap_or("");
        let value = value.split(':').next().unwrap_or("");
        if name == "semver" {
            if res.git_committish.is_some() {
                return Err(NpaError::plain(
                    "cannot override existing committish with a semver range",
                ));
            }
            if res.git_range.is_some() {
                return Err(NpaError::plain(
                    "cannot override existing semver range with a second semver range",
                ));
            }
            res.git_range = Some(decode_uri_component(value)?);
            continue;
        }
        if name == "path" {
            if res.git_subdir.is_some() {
                return Err(NpaError::plain(
                    "cannot override existing path with a second path",
                ));
            }
            res.git_subdir = Some(format!("/{value}"));
            continue;
        }
        // FLAG: proc-log warn — proc-log is not ported.
        eprintln!("warn npm-package-arg ignoring unknown key \"{name}\"");
    }

    Ok(())
}

fn from_hosted_git(mut res: Spec, hosted: GitHost) -> Result<Spec, NpaError> {
    res.type_ = Some(SpecType::Git);
    res.save_spec = hosted.to_string_js(&FillOpts {
        no_git_plus: Some(false),
        no_committish: Some(false),
        ..Default::default()
    });
    res.fetch_spec = if hosted.get_default_representation() == "shortcut" {
        None
    } else {
        hosted.to_string_js(&FillOpts::default())
    };
    let committish = hosted.committish.clone();
    res.hosted = Some(hosted);
    set_git_attrs(&mut res, committish.as_deref())?;
    Ok(res)
}

/// `/^git\+ssh:\/\/([^:#]+:[^#]+(?:\.git)?)(?:#(.*))?$/i`
fn match_git_ssh(raw: &str) -> Option<(String, Option<String>)> {
    if raw.len() < 10 || !raw.is_char_boundary(10) || !raw[..10].eq_ignore_ascii_case("git+ssh://")
    {
        return None;
    }
    let rest = &raw[10..];
    let (body, hash) = match rest.find('#') {
        Some(i) => (&rest[..i], Some(rest[i + 1..].to_string())),
        None => (rest, None),
    };
    let colon = body.find(':')?;
    if colon == 0 || body[colon + 1..].is_empty() {
        return None;
    }
    Some((body.to_string(), hash))
}

fn from_url(mut res: Spec) -> Result<Spec, NpaError> {
    let original_spec = res.raw_spec.clone().unwrap_or_default();
    let mut raw_spec = original_spec.clone();
    res.save_spec = Some(raw_spec.clone());

    if raw_spec.starts_with("git+ssh:") {
        // git ssh specifiers are overloaded to also use scp-style git
        // specifiers, so we have to parse those out and treat them special.
        if let Some((fetch, committish)) = match_git_ssh(&raw_spec) {
            // Filter out all-number "usernames" which are really port numbers
            if !is_port_number(&fetch) {
                res.type_ = Some(SpecType::Git);
                set_git_attrs(&mut res, committish.as_deref())?;
                res.fetch_spec = Some(fetch);
                return Ok(res);
            }
        }
    } else if raw_spec.starts_with("git+file://") {
        // URL can't handle windows paths
        raw_spec = raw_spec.replace('\\', "/");
    }

    let mut parsed = url::Url::parse(&raw_spec)
        .map_err(|_| NpaError::plain(format!("Invalid URL: {raw_spec}")))?;

    match parsed.scheme() {
        "git" | "git+http" | "git+https" | "git+rsync" | "git+ftp" | "git+file" | "git+ssh" => {
            res.type_ = Some(SpecType::Git);
            let hash = parsed.fragment().unwrap_or("").to_string();
            set_git_attrs(&mut res, Some(&hash))?;

            if parsed.scheme() == "git+file" && is_windows_git_file(&original_spec) {
                // URL can't handle drive letters on windows file paths
                res.fetch_spec = Some(format!(
                    "git+file://{}:{}",
                    parsed.host_str().unwrap_or("").to_lowercase(),
                    parsed.path()
                ));
            } else {
                parsed.set_fragment(None);
                let mut fetch = parsed.to_string();
                if let Some(stripped) = fetch.strip_prefix("git+") {
                    fetch = stripped.to_string();
                }
                res.fetch_spec = Some(fetch);
            }
        }
        "http" | "https" => {
            res.type_ = Some(SpecType::Remote);
            res.fetch_spec = res.save_spec.clone();
        }
        other => {
            return Err(NpaError::new(
                "EUNSUPPORTEDPROTOCOL",
                format!("Unsupported URL Type \"{other}:\": {raw_spec}"),
            ))
        }
    }

    Ok(res)
}

/// `/^git\+file:\/\/[a-z]:/i`
fn is_windows_git_file(raw: &str) -> bool {
    if raw.len() < 12 || !raw[..12].eq_ignore_ascii_case("git+file://") {
        return false;
    }
    let rest = &raw[12..];
    let mut chars = rest.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic()) && rest[1..].starts_with(':')
}

fn from_alias(res: Spec, where_: &Path) -> Result<Spec, NpaError> {
    let raw_spec = res.raw_spec.clone().unwrap_or_default();
    let sub_spec = npa(raw_spec.get(4..).unwrap_or(""), Some(where_))?;

    if sub_spec.type_ == Some(SpecType::Alias) {
        return Err(NpaError::plain("nested aliases not supported"));
    }
    if sub_spec.registry != Some(true) {
        return Err(NpaError::plain("aliases only work for registry deps"));
    }
    if sub_spec.name.is_none() {
        return Err(NpaError::plain("aliases must have a name"));
    }

    let mut res = res;
    res.sub_spec = Some(Box::new(sub_spec));
    res.registry = Some(true);
    res.type_ = Some(SpecType::Alias);
    res.save_spec = None;
    res.fetch_spec = None;
    Ok(res)
}

fn from_registry(mut res: Spec) -> Result<Spec, NpaError> {
    res.registry = Some(true);
    let spec = res.raw_spec.clone().unwrap_or_default().trim().to_string();

    // no save spec for registry components as we save based on the fetched
    // version, not on the argument so this can't compute that.
    res.save_spec = None;
    res.fetch_spec = Some(spec.clone());

    let version = valid(&spec, true);
    let range = valid_range(&spec, true);

    if version.is_some() {
        res.type_ = Some(SpecType::Version);
    } else if range.is_some() {
        res.type_ = Some(SpecType::Range);
    } else {
        if encode_uri_component(&spec) != spec {
            return Err(invalid_tag_name(&spec, &res.raw));
        }
        res.type_ = Some(SpecType::Tag);
    }

    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w() -> &'static Path {
        Path::new("/tmp/npa-test")
    }

    #[test]
    fn name_and_star() {
        let s = npa("foo", Some(w())).unwrap();
        assert_eq!(s.name.as_deref(), Some("foo"));
        assert_eq!(s.type_, Some(SpecType::Range));
        assert_eq!(s.raw_spec.as_deref(), Some("*"));
        assert_eq!(s.to_string_js(), "foo@*");
    }

    #[test]
    fn scoped_version() {
        let s = npa("@scope/pkg@1.2.3", Some(w())).unwrap();
        assert_eq!(s.name.as_deref(), Some("@scope/pkg"));
        assert_eq!(s.scope.as_deref(), Some("@scope"));
        assert_eq!(s.escaped_name.as_deref(), Some("@scope%2fpkg"));
        assert_eq!(s.type_, Some(SpecType::Version));
    }

    #[test]
    fn tags_and_ranges() {
        assert_eq!(
            npa("foo@latest", Some(w())).unwrap().type_,
            Some(SpecType::Tag)
        );
        assert_eq!(
            npa("foo@^1.0.0", Some(w())).unwrap().type_,
            Some(SpecType::Range)
        );
        let err = npa("foo@bad tag!", Some(w())).unwrap_err();
        assert_eq!(err.code.as_deref(), Some("EINVALIDTAGNAME"));
    }

    #[test]
    fn scp_and_ssh_urls() {
        let s = npa("git@github.com:npm/cli.git", Some(w())).unwrap();
        assert_eq!(s.type_, Some(SpecType::Git));
        assert_eq!(
            s.fetch_spec.as_deref(),
            Some("ssh://git@github.com/npm/cli.git")
        );

        let s = npa("git+ssh://git@github.com:npm/cli.git#main", Some(w())).unwrap();
        assert_eq!(s.type_, Some(SpecType::Git));
        assert_eq!(s.git_committish.as_deref(), Some("main"));
        // github is a known host, so hosted-git-info wins over from-url.js and
        // the fetchSpec is its sshurl (JS behaves the same way).
        assert_eq!(
            s.fetch_spec.as_deref(),
            Some("ssh://git@github.com/npm/cli.git")
        );
    }

    #[test]
    fn remote_and_unsupported() {
        let s = npa("https://example.com/x.tgz", Some(w())).unwrap();
        assert_eq!(s.type_, Some(SpecType::Remote));
        let err = npa("ftp://example.com/x", Some(w())).unwrap_err();
        assert_eq!(err.code.as_deref(), Some("EUNSUPPORTEDPROTOCOL"));
    }

    #[test]
    fn aliases() {
        let s = npa("alias@npm:foo@1.0.0", Some(w())).unwrap();
        assert_eq!(s.type_, Some(SpecType::Alias));
        assert_eq!(s.sub_spec.unwrap().name.as_deref(), Some("foo"));
        assert!(npa("alias@npm:git+https://x/y.git", Some(w())).is_err());
    }

    #[test]
    fn file_specs() {
        let s = npa("./local/path", Some(w())).unwrap();
        assert_eq!(s.type_, Some(SpecType::Directory));
        assert_eq!(s.fetch_spec.as_deref(), Some("/tmp/npa-test/local/path"));
        assert_eq!(s.save_spec.as_deref(), Some("file:local/path"));

        let s = npa("./pkg.tgz", Some(w())).unwrap();
        assert_eq!(s.type_, Some(SpecType::File));
    }

    #[test]
    fn purl() {
        assert_eq!(to_purl("foo@1.2.3", None).unwrap(), "pkg:npm/foo@1.2.3");
        assert_eq!(
            to_purl("@scope/foo@1.2.3", None).unwrap(),
            "pkg:npm/%40scope/foo@1.2.3"
        );
        assert_eq!(
            to_purl("foo@^1.0.0", None).unwrap_err().code.as_deref(),
            Some("EINVALIDPURLTYPE")
        );
    }

    #[test]
    fn git_attrs() {
        let s = npa("github:npm/cli#semver:^1.0.0", Some(w())).unwrap();
        assert_eq!(s.type_, Some(SpecType::Git));
        assert_eq!(s.git_range.as_deref(), Some("^1.0.0"));

        assert!(npa("github:npm/cli#main::semver:1", Some(w())).is_err());
    }
}
