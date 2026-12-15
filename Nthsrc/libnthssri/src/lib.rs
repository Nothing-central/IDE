//! Port of `ssri@13.x` (`lib/index.js`).
//!
//! Mapping notes:
//!
//! * JS `crypto.createHash` hashes are `Box<dyn digest::DynDigest>` here.
//!   `sha1`, `sha224`, `sha256`, `sha384` and `sha512` are supported.
//!   FLAG: `md5`, `whirlpool` and the `sha3` family are in Node's
//!   `crypto.getHashes()` but no Rust crate for them is in this workspace, so
//!   `is_supported_algorithm()` rejects them. npm uses sha512.
//! * JS `Minipass` streams are `std::io::Write`/`Read`. `IntegrityStream` is a
//!   writer that checks on `finish()`; `from_stream`/`check_stream` read to the
//!   end and return the result, because Rust has no `end` event.
//! * JS options objects (`strict`, `single`, `sep`, `algorithms`, `options`,
//!   `size`, `error`, `pickAlgorithm`) are explicit structs.
//! * `Buffer.from(x, 'hex'|'base64')` is the `base64` engine and a small hex
//!   decoder.

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use digest::DynDigest;
use indexmap::IndexMap;
use regex::Regex;
use std::io::{self, Read, Write};
use std::sync::OnceLock;

/// `SPEC_ALGORITHMS`
pub const SPEC_ALGORITHMS: [&str; 3] = ["sha512", "sha384", "sha256"];
/// `DEFAULT_ALGORITHMS`
pub const DEFAULT_ALGORITHMS: [&str; 1] = ["sha512"];
/// `DEFAULT_PRIORITY`, reduced to the algorithms this port implements.
/// FLAG: JS filters this list with `crypto.getHashes()`, which also has md5,
/// whirlpool and sha3.
pub const DEFAULT_PRIORITY: [&str; 5] = ["sha1", "sha224", "sha256", "sha384", "sha512"];

/// The subset of Node's `crypto.getHashes()` this crate can produce.
pub fn is_supported_algorithm(algorithm: &str) -> bool {
    matches!(algorithm, "sha1" | "sha224" | "sha256" | "sha384" | "sha512")
}

fn new_hasher(algorithm: &str) -> Option<Box<dyn DynDigest>> {
    match algorithm {
        "sha1" => Some(Box::new(sha1::Sha1::default())),
        "sha224" => Some(Box::new(sha2::Sha224::default())),
        "sha256" => Some(Box::new(sha2::Sha256::default())),
        "sha384" => Some(Box::new(sha2::Sha384::default())),
        "sha512" => Some(Box::new(sha2::Sha512::default())),
        _ => None,
    }
}

fn base64_digest(hasher: &mut dyn DynDigest) -> String {
    B64.encode(hasher.finalize_reset())
}

pub fn get_opt_string(options: &[String]) -> String {
    if options.is_empty() {
        String::new()
    } else {
        format!("?{}", options.join("?"))
    }
}

/// Options that affect parsing.
#[derive(Clone, Debug, Default)]
pub struct ParseOpts {
    pub strict: bool,
    pub options: Vec<String>,
}

/// Options that affect stringifying.
#[derive(Clone, Debug, Default)]
pub struct StringifyOpts {
    pub strict: bool,
    pub sep: Option<String>,
}

impl From<&ParseOpts> for StringifyOpts {
    fn from(opts: &ParseOpts) -> Self {
        StringifyOpts {
            strict: opts.strict,
            sep: None,
        }
    }
}

/// The JS errors carry these extra properties.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IntegrityError {
    pub message: String,
    pub code: &'static str,
    pub found: Option<String>,
    pub expected: Option<String>,
    pub algorithm: Option<String>,
    pub sri: Option<String>,
    pub size: Option<u64>,
    pub expected_size: Option<u64>,
}

impl IntegrityError {
    fn coded(message: impl Into<String>, code: &'static str) -> Self {
        IntegrityError {
            message: message.into(),
            code,
            found: None,
            expected: None,
            algorithm: None,
            sri: None,
            size: None,
            expected_size: None,
        }
    }
}

impl std::fmt::Display for IntegrityError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for IntegrityError {}

fn sri_regex() -> &'static Regex {
    static SRI: OnceLock<Regex> = OnceLock::new();
    SRI.get_or_init(|| Regex::new(r"^([a-z0-9]+)-([^?]+)(\?[?\S*]*)?$").unwrap())
}

fn strict_sri_regex() -> &'static Regex {
    static STRICT: OnceLock<Regex> = OnceLock::new();
    STRICT.get_or_init(|| {
        Regex::new(r"^([a-z0-9]+)-([A-Za-z0-9+/=]{44,88})(\?[\x21-\x7E]*)?$").unwrap()
    })
}

fn base64_regex() -> &'static Regex {
    static BASE64: OnceLock<Regex> = OnceLock::new();
    BASE64.get_or_init(|| Regex::new(r"(?i)^[a-z0-9+/]+(?:=?=?)$").unwrap())
}

fn vchar_regex() -> &'static Regex {
    static VCHAR: OnceLock<Regex> = OnceLock::new();
    VCHAR.get_or_init(|| Regex::new(r"^[\x21-\x7E]+$").unwrap())
}

/// One integrity hash (`ssri`'s `Hash` class).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hash {
    pub algorithm: String,
    pub digest: String,
    pub options: Vec<String>,
}

impl Hash {
    /// `new Hash(hash, opts)`. A non-matching source gives an empty hash, like
    /// the JS object with empty `algorithm`/`digest`.
    pub fn parse(source: &str, opts: &ParseOpts) -> Hash {
        let trimmed = source.trim();
        let mut hash = Hash {
            algorithm: String::new(),
            digest: String::new(),
            options: Vec::new(),
        };
        let captures = if opts.strict {
            strict_sri_regex().captures(trimmed)
        } else {
            sri_regex().captures(trimmed)
        };
        let Some(captures) = captures else {
            return hash;
        };
        let algorithm = captures.get(1).map(|m| m.as_str()).unwrap_or("");
        if opts.strict && !SPEC_ALGORITHMS.contains(&algorithm) {
            return hash;
        }
        if !is_supported_algorithm(algorithm) {
            return hash;
        }
        hash.algorithm = algorithm.to_string();
        hash.digest = captures.get(2).map(|m| m.as_str()).unwrap_or("").to_string();
        if let Some(raw) = captures.get(3) {
            hash.options = raw.as_str()[1..]
                .split('?')
                .map(str::to_string)
                .collect();
        }
        hash
    }

    pub fn is_hash(&self) -> bool {
        true
    }

    /// `hexDigest()`
    pub fn hex_digest(&self) -> String {
        match B64.decode(&self.digest) {
            Ok(bytes) => bytes.iter().map(|b| format!("{b:02x}")).collect(),
            Err(_) => String::new(),
        }
    }

    /// `toString(opts)`
    pub fn to_string_opts(&self, opts: &StringifyOpts) -> String {
        if opts.strict {
            let ok = SPEC_ALGORITHMS.contains(&self.algorithm.as_str())
                && base64_regex().is_match(&self.digest)
                && self.options.iter().all(|opt| vchar_regex().is_match(opt));
            if !ok {
                return String::new();
            }
        }
        format!(
            "{}-{}{}",
            self.algorithm,
            self.digest,
            get_opt_string(&self.options)
        )
    }

    /// `Hash#match(integrity, opts)` — returns the matching hash, or `None`.
    pub fn matches(&self, integrity: &str, opts: &ParseOpts) -> Option<Hash> {
        let other = parse(integrity, opts)?;
        let algo = other.pick_algorithm(&PickOpts::default(), &[self.algorithm.clone()])?;
        other
            .hashes
            .get(&algo)?
            .iter()
            .find(|hash| hash.digest == self.digest)
            .cloned()
    }
}

impl std::fmt::Display for Hash {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_string_opts(&StringifyOpts::default()))
    }
}

/// `class Integrity` — an insertion-ordered `algorithm -> hashes` object.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Integrity {
    pub hashes: IndexMap<String, Vec<Hash>>,
}

impl Integrity {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, hash: Hash) {
        if hash.algorithm.is_empty() || hash.digest.is_empty() {
            return;
        }
        self.hashes
            .entry(hash.algorithm.clone())
            .or_default()
            .push(hash);
    }

    pub fn is_integrity(&self) -> bool {
        true
    }

    pub fn is_empty(&self) -> bool {
        self.hashes.is_empty()
    }

    /// `toString(opts)`
    pub fn to_string_opts(&self, opts: &StringifyOpts) -> String {
        let raw_sep = opts.sep.clone().unwrap_or_else(|| " ".to_string());
        // `opts.strict` uses `sep.replace(/\S+/g, ' ')`. For a one-character
        // separator that is the same string; a longer one collapses to spaces.
        let sep = if opts.strict {
            let spaces = raw_sep.split_whitespace().count().max(1);
            " ".repeat(spaces)
        } else {
            raw_sep
        };
        let mut out = String::new();
        if opts.strict {
            for algo in SPEC_ALGORITHMS {
                if let Some(hashes) = self.hashes.get(algo) {
                    out = integrity_hash_to_string(&out, &sep, opts, hashes);
                }
            }
        } else {
            for hashes in self.hashes.values() {
                out = integrity_hash_to_string(&out, &sep, opts, hashes);
            }
        }
        out
    }

    /// `concat(integrity, opts)`
    pub fn concat(&self, integrity: &str, opts: &ParseOpts) -> Option<Integrity> {
        let other = stringify(integrity);
        let joined = format!("{} {other}", self.to_string_opts(&opts.into()));
        parse(&joined, opts)
    }

    /// `hexDigest()`
    pub fn hex_digest(&self) -> String {
        self.hashes
            .values()
            .flat_map(|hashes| hashes.iter())
            .next()
            .map(Hash::hex_digest)
            .unwrap_or_default()
    }

    /// `merge(integrity, opts)`
    pub fn merge(&mut self, integrity: &str, opts: &ParseOpts) -> Result<(), IntegrityError> {
        let Some(other) = parse(integrity, opts) else {
            return Ok(());
        };
        for (algo, other_hashes) in other.hashes {
            match self.hashes.get(&algo) {
                Some(hashes) => {
                    let ok = hashes.iter().any(|hash| {
                        other_hashes
                            .iter()
                            .any(|otherhash| hash.digest == otherhash.digest)
                    });
                    if !ok {
                        return Err(IntegrityError::coded(
                            "hashes do not match, cannot update integrity",
                            "EINTEGRITY",
                        ));
                    }
                }
                None => {
                    self.hashes.insert(algo, other_hashes);
                }
            }
        }
        Ok(())
    }

    /// `match(integrity, opts)`
    pub fn matches(&self, integrity: &str, opts: &PickOpts) -> Option<Hash> {
        let other = parse(integrity, &ParseOpts::default())?;
        let keys: Vec<String> = self.hashes.keys().cloned().collect();
        let algo = other.pick_algorithm(opts, &keys)?;
        let ours = self.hashes.get(&algo)?;
        ours.iter()
            .find(|hash| {
                other
                    .hashes
                    .get(&algo)
                    .is_some_and(|theirs| theirs.iter().any(|o| o.digest == hash.digest))
            })
            .cloned()
    }

    /// `pickAlgorithm(opts, hashes)`
    pub fn pick_algorithm(&self, opts: &PickOpts, hashes: &[String]) -> Option<String> {
        let mut keys: Vec<String> = self.hashes.keys().cloned().collect();
        if !hashes.is_empty() {
            keys.retain(|key| hashes.contains(key));
        }
        let mut iter = keys.into_iter();
        let mut acc = iter.next()?;
        let pick = opts.pick_algorithm.unwrap_or(get_prioritized_hash);
        for algo in iter {
            acc = pick(&acc, &algo);
        }
        Some(acc)
    }
}

impl std::fmt::Display for Integrity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_string_opts(&StringifyOpts::default()))
    }
}

fn integrity_hash_to_string(
    prefix: &str,
    sep: &str,
    opts: &StringifyOpts,
    hashes: &[Hash],
) -> String {
    let not_empty = !prefix.is_empty();
    let mut add_first_sep = false;
    let mut complement = String::new();
    let last_index = hashes.len().saturating_sub(1);
    for hash in &hashes[..last_index] {
        let text = hash.to_string_opts(opts);
        if !text.is_empty() {
            add_first_sep = true;
            complement.push_str(&text);
            complement.push_str(sep);
        }
    }
    let final_text = hashes
        .get(last_index)
        .map(|hash| hash.to_string_opts(opts))
        .unwrap_or_default();
    if !final_text.is_empty() {
        add_first_sep = true;
        complement.push_str(&final_text);
    }
    if not_empty && add_first_sep {
        format!("{prefix}{sep}{complement}")
    } else {
        format!("{prefix}{complement}")
    }
}

/// `pickAlgorithm` option type.
#[derive(Clone, Copy, Debug, Default)]
pub struct PickOpts {
    pub pick_algorithm: Option<fn(&str, &str) -> String>,
}

/// `getPrioritizedHash(algo1, algo2)` — the later entry in DEFAULT_PRIORITY
/// wins; an unknown algorithm ranks below `sha1` but equal to another unknown.
pub fn get_prioritized_hash(algo1: &str, algo2: &str) -> String {
    fn rank(algo: &str) -> isize {
        DEFAULT_PRIORITY
            .iter()
            .position(|a| *a == algo.to_lowercase())
            .map(|index| index as isize)
            .unwrap_or(-1)
    }
    if rank(algo1) >= rank(algo2) {
        algo1.to_string()
    } else {
        algo2.to_string()
    }
}

/// `parse(sri, opts)`
pub fn parse(sri: &str, opts: &ParseOpts) -> Option<Integrity> {
    if sri.is_empty() {
        return None;
    }
    let mut result = Integrity::new();
    for string in sri.trim().split_whitespace() {
        let hash = Hash::parse(string, opts);
        if !hash.algorithm.is_empty() && !hash.digest.is_empty() {
            result
                .hashes
                .entry(hash.algorithm.clone())
                .or_default()
                .push(hash);
        }
    }
    if result.is_empty() {
        None
    } else {
        Some(result)
    }
}

/// `parse(sri, { single: true })` — one `Hash` (JS returns a Hash here).
pub fn parse_single(sri: &str, opts: &ParseOpts) -> Option<Hash> {
    if sri.is_empty() {
        return None;
    }
    Some(Hash::parse(sri.trim(), opts))
}

/// `stringify(sri, opts)`
pub fn stringify(sri: &str) -> String {
    parse(sri, &ParseOpts::default())
        .map(|integrity| integrity.to_string())
        .unwrap_or_default()
}

/// `fromHex(hexDigest, algorithm, opts)`
pub fn from_hex(hex_digest: &str, algorithm: &str, opts: &ParseOpts) -> Option<Integrity> {
    let bytes = decode_hex(hex_digest)?;
    parse(
        &format!(
            "{algorithm}-{}{}",
            B64.encode(bytes),
            get_opt_string(&opts.options)
        ),
        opts,
    )
}

fn decode_hex(input: &str) -> Option<Vec<u8>> {
    if input.len() % 2 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(input.len() / 2);
    for pair in input.as_bytes().chunks(2) {
        let hi = (pair[0] as char).to_digit(16)?;
        let lo = (pair[1] as char).to_digit(16)?;
        out.push((hi * 16 + lo) as u8);
    }
    Some(out)
}

/// `fromData(data, opts)`
pub fn from_data(data: &[u8], algorithms: &[&str], options: &[String]) -> Integrity {
    let opt_string = get_opt_string(options);
    let mut result = Integrity::new();
    for algorithm in algorithms {
        let Some(mut hasher) = new_hasher(algorithm) else {
            continue;
        };
        hasher.update(data);
        let digest = base64_digest(hasher.as_mut());
        result.push(Hash {
            algorithm: (*algorithm).to_string(),
            digest,
            options: options.to_vec(),
        });
    }
    let _ = opt_string;
    result
}

/// Options for `check_data` and `IntegrityStream`.
#[derive(Clone, Debug, Default)]
pub struct CheckOpts {
    pub algorithms: Vec<String>,
    pub options: Vec<String>,
    pub size: Option<u64>,
    pub error: bool,
    pub pick: PickOpts,
    pub strict: bool,
}

impl CheckOpts {
    fn parse_opts(&self) -> ParseOpts {
        ParseOpts {
            strict: self.strict,
            options: self.options.clone(),
        }
    }
}

/// `checkData(data, sri, opts)` — `Ok(None)` means "no match, no error".
pub fn check_data(
    data: &[u8],
    sri: Option<&str>,
    opts: &CheckOpts,
) -> Result<Option<Hash>, IntegrityError> {
    let parse_opts = opts.parse_opts();
    let parsed = sri.and_then(|sri| parse(sri, &parse_opts));
    let no_hashes = || IntegrityError {
        message: "No valid integrity hashes to check against".into(),
        code: "EINTEGRITY",
        found: None,
        expected: None,
        algorithm: None,
        sri: sri.map(str::to_string),
        size: None,
        expected_size: opts.size,
    };
    let Some(parsed) = parsed else {
        if opts.error {
            return Err(no_hashes());
        }
        return Ok(None);
    };
    let Some(algorithm) = parsed.pick_algorithm(&opts.pick, &[]) else {
        if opts.error {
            return Err(no_hashes());
        }
        return Ok(None);
    };
    let Some(mut hasher) = new_hasher(&algorithm) else {
        return Ok(None);
    };
    hasher.update(data);
    let digest = base64_digest(hasher.as_mut());
    let new_sri = Integrity {
        hashes: IndexMap::from([(
            algorithm.clone(),
            vec![Hash {
                algorithm: algorithm.clone(),
                digest,
                options: opts.options.clone(),
            }],
        )]),
    };
    let expected = parsed.to_string();
    if let Some(found) = new_sri.matches(&expected, &opts.pick) {
        return Ok(Some(found));
    }
    if !opts.error {
        return Ok(None);
    }
    if let Some(size) = opts.size {
        if data.len() as u64 != size {
            return Err(IntegrityError {
                message: format!(
                    "data size mismatch when checking {expected}.\n  Wanted: {size}\n  Found: {}",
                    data.len()
                ),
                code: "EBADSIZE",
                found: Some(data.len().to_string()),
                expected: Some(size.to_string()),
                algorithm: Some(algorithm),
                sri: Some(expected),
                size: Some(data.len() as u64),
                expected_size: Some(size),
            });
        }
    }
    Err(IntegrityError {
        message: format!(
            "Integrity checksum failed when using {algorithm}: Wanted {expected}, but got {new_sri}. ({} bytes)",
            data.len()
        ),
        code: "EINTEGRITY",
        found: Some(new_sri.to_string()),
        expected: Some(expected.clone()),
        algorithm: Some(algorithm),
        sri: Some(expected),
        size: Some(data.len() as u64),
        expected_size: opts.size,
    })
}

/// `integrityStream(opts)` — a `Write` wrapper.
///
/// FLAG: JS emits `size`, `integrity` and `verified` events. `finish()` returns
/// the same three values instead.
pub struct IntegrityStream<W: Write> {
    inner: W,
    size: u64,
    algorithms: Vec<String>,
    hashers: Vec<Box<dyn DynDigest>>,
    opts: CheckOpts,
    expected: Option<String>,
}

impl<W: Write> IntegrityStream<W> {
    /// `new IntegrityStream(opts)` — hashers are created immediately, as in JS.
    pub fn new(inner: W, opts: CheckOpts) -> Self {
        let algorithms: Vec<String> = if opts.algorithms.is_empty() {
            DEFAULT_ALGORITHMS.iter().map(|s| s.to_string()).collect()
        } else {
            opts.algorithms.clone()
        };
        let hashers = algorithms
            .iter()
            .filter_map(|algorithm| new_hasher(algorithm))
            .collect();
        IntegrityStream {
            inner,
            size: 0,
            algorithms,
            hashers,
            opts,
            expected: None,
        }
    }

    /// JS reads the expected integrity from `opts.integrity`.
    pub fn with_integrity(mut self, integrity: Option<&str>) -> Self {
        self.expected = integrity.map(str::to_string);
        self
    }

    pub fn set_integrity(&mut self, integrity: Option<&str>) {
        self.expected = integrity.map(str::to_string);
    }

    /// `#onEnd()` — verify and return `(inner, size, integrity, verified)`.
    pub fn finish(mut self) -> Result<(W, u64, Integrity, Option<Hash>), IntegrityError> {
        let parts: Vec<String> = self
            .algorithms
            .iter()
            .zip(self.hashers.iter_mut())
            .map(|(algorithm, hasher)| {
                format!(
                    "{algorithm}-{}{}",
                    base64_digest(hasher.as_mut()),
                    get_opt_string(&self.opts.options)
                )
            })
            .collect();
        let parse_opts = self.opts.parse_opts();
        let new_sri = parse(&parts.join(" "), &parse_opts).unwrap_or_default();
        let parsed = self
            .expected
            .as_deref()
            .and_then(|sri| parse(sri, &parse_opts));
        let verified = parsed
            .as_ref()
            .and_then(|sri| new_sri.matches(&sri.to_string(), &self.opts.pick));

        if let Some(size) = self.opts.size {
            if self.size != size {
                return Err(IntegrityError {
                    message: format!(
                        "stream size mismatch when checking {}.\n  Wanted: {size}\n  Found: {}",
                        parsed.as_ref().map(ToString::to_string).unwrap_or_default(),
                        self.size
                    ),
                    code: "EBADSIZE",
                    found: Some(self.size.to_string()),
                    expected: Some(size.to_string()),
                    algorithm: None,
                    sri: parsed.as_ref().map(ToString::to_string),
                    size: Some(self.size),
                    expected_size: Some(size),
                });
            }
        }
        if parsed.is_some() && verified.is_none() {
            let algorithm = new_sri
                .pick_algorithm(&self.opts.pick, &[])
                .unwrap_or_default();
            let wanted = parsed
                .as_ref()
                .and_then(|sri| sri.hashes.get(&algorithm))
                .map(|hashes| {
                    hashes
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .unwrap_or_default();
            return Err(IntegrityError {
                message: format!(
                    "{} integrity checksum failed when using {algorithm}: wanted {wanted} but got {new_sri}. ({} bytes)",
                    parsed.as_ref().map(ToString::to_string).unwrap_or_default(),
                    self.size
                ),
                code: "EINTEGRITY",
                found: Some(new_sri.to_string()),
                expected: Some(wanted),
                algorithm: Some(algorithm),
                sri: parsed.as_ref().map(ToString::to_string),
                size: Some(self.size),
                expected_size: None,
            });
        }
        Ok((self.inner, self.size, new_sri, verified))
    }
}

impl<W: Write> Write for IntegrityStream<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.size += buf.len() as u64;
        for hasher in &mut self.hashers {
            hasher.update(buf);
        }
        self.inner.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// `fromStream(stream, opts)`
pub fn from_stream<R: Read>(
    mut reader: R,
    algorithms: &[&str],
    options: &[String],
) -> io::Result<(Integrity, u64)> {
    let mut data = Vec::new();
    reader.read_to_end(&mut data)?;
    Ok((from_data(&data, algorithms, options), data.len() as u64))
}

/// `checkStream(stream, sri, opts)`
pub fn check_stream<R: Read>(
    mut reader: R,
    sri: &str,
    opts: &CheckOpts,
) -> io::Result<Result<Option<Hash>, IntegrityError>> {
    let mut data = Vec::new();
    reader.read_to_end(&mut data)?;
    Ok(check_data(&data, Some(sri), opts))
}

/// `create(opts)` — incremental hasher.
pub struct Create {
    algorithms: Vec<String>,
    hashers: Vec<Box<dyn DynDigest>>,
    options: Vec<String>,
}

impl Create {
    pub fn new(algorithms: &[&str], options: &[String]) -> Self {
        Create {
            algorithms: algorithms.iter().map(|s| s.to_string()).collect(),
            hashers: algorithms
                .iter()
                .filter_map(|algorithm| new_hasher(algorithm))
                .collect(),
            options: options.to_vec(),
        }
    }

    pub fn update(&mut self, chunk: &[u8]) -> &mut Self {
        for hasher in &mut self.hashers {
            hasher.update(chunk);
        }
        self
    }

    pub fn digest(&mut self) -> Integrity {
        let mut result = Integrity::new();
        for (algorithm, hasher) in self.algorithms.iter().zip(self.hashers.iter_mut()) {
            result.push(Hash {
                algorithm: algorithm.clone(),
                digest: base64_digest(hasher.as_mut()),
                options: self.options.clone(),
            });
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_stringifies() {
        let sri = "sha512-abc?foo?bar";
        let parsed = parse(sri, &ParseOpts::default()).unwrap();
        assert_eq!(
            parsed.hashes["sha512"][0].options,
            vec!["foo".to_string(), "bar".to_string()]
        );
        assert_eq!(parsed.to_string(), sri);
    }

    #[test]
    fn strict_rejects_short_digests() {
        let opts = ParseOpts {
            strict: true,
            options: Vec::new(),
        };
        assert!(parse("sha512-abc", &opts).is_none());
    }

    #[test]
    fn check_data_detects_match_and_mismatch() {
        let data = b"hello";
        let sri = from_data(data, &["sha512"], &[]);
        let opts = CheckOpts::default();
        assert!(check_data(data, Some(&sri.to_string()), &opts)
            .unwrap()
            .is_some());
        let bad = "sha512-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
        assert!(check_data(b"x", Some(bad), &opts).unwrap().is_none());
    }

    #[test]
    fn priority_prefers_stronger() {
        let mut integrity = Integrity::new();
        for algo in ["sha256", "sha512", "sha1"] {
            integrity.push(Hash {
                algorithm: algo.into(),
                digest: "AA==".into(),
                options: Vec::new(),
            });
        }
        assert_eq!(
            integrity.pick_algorithm(&PickOpts::default(), &[]).as_deref(),
            Some("sha512")
        );
    }

    #[test]
    fn merge_rejects_conflicts() {
        // Disjoint digest sets conflict; a shared digest is allowed (JS's
        // `find` over the other list).
        let mut first = parse("sha512-CC==", &ParseOpts::default()).unwrap();
        assert!(first
            .merge("sha512-AA== sha512-BB==", &ParseOpts::default())
            .is_err());
        let mut shared = parse("sha512-AA==", &ParseOpts::default()).unwrap();
        assert!(shared
            .merge("sha512-AA== sha512-BB==", &ParseOpts::default())
            .is_ok());
    }

    #[test]
    fn stream_verifies() {
        let data = b"payload";
        let expected = from_data(data, &["sha512"], &[]).to_string();
        let mut opts = CheckOpts::default();
        opts.size = Some(data.len() as u64);
        let mut stream = IntegrityStream::new(Vec::new(), opts).with_integrity(Some(&expected));
        stream.write_all(data).unwrap();
        let (_, size, sri, verified) = stream.finish().unwrap();
        assert_eq!(size, 7);
        assert_eq!(sri.to_string(), expected);
        assert!(verified.is_some());
    }
}
