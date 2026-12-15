// lines_to_revs.rs
use semver::Version;
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct RevDoc {
    pub sha: String,
    pub ref_name: String,
    pub raw_ref: String,
    pub rev_type: RefType,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RefType {
    Tag,
    Branch,
    Pull,
    Head,
    Other,
}

#[derive(Debug, Default, Clone)]
pub struct Revs {
    pub versions: HashMap<String, RevDoc>,
    pub dist_tags: HashMap<String, String>,
    pub refs: HashMap<String, RevDoc>,
    pub shas: HashMap<String, Vec<String>>,
}

pub fn lines_to_revs(lines: &[&str]) -> Revs {
    let mut revs = Revs::default();
    for line in lines {
        reduce_line(&mut revs, line);
    }
    finish(revs)
}

fn ref_type(r: &str) -> RefType {
    if r.starts_with("refs/tags/") {
        RefType::Tag
    } else if r.starts_with("refs/heads/") {
        RefType::Branch
    } else if r.starts_with("refs/pull/") {
        RefType::Pull
    } else if r == "HEAD" {
        RefType::Head
    } else {
        RefType::Other
    }
}

fn line_to_rev_doc(line: &str) -> Option<RevDoc> {
    let trimmed = line.trim();
    let mut parts = trimmed.splitn(2, char::is_whitespace);
    let sha = parts.next()?.trim().to_string();
    let raw_ref = parts.next()?.trim().to_string();
    if sha.is_empty() || raw_ref.is_empty() {
        return None;
    }

    let rev_type = ref_type(&raw_ref);

    let ref_name = match rev_type {
        RefType::Tag => raw_ref
            .strip_prefix("refs/tags/")
            .unwrap_or(&raw_ref)
            .to_string(),
        RefType::Branch => raw_ref
            .strip_prefix("refs/heads/")
            .unwrap_or(&raw_ref)
            .to_string(),
        RefType::Pull => {
            let stripped = raw_ref.strip_prefix("refs/").unwrap_or(&raw_ref);
            stripped
                .strip_suffix("/head")
                .unwrap_or(stripped)
                .to_string()
        }
        RefType::Head => "HEAD".to_string(),
        RefType::Other => raw_ref.clone(),
    };

    Some(RevDoc {
        sha,
        ref_name,
        raw_ref,
        rev_type,
    })
}

fn reduce_line(revs: &mut Revs, line: &str) {
    let doc = match line_to_rev_doc(line) {
        Some(d) => d,
        None => return,
    };

    revs.refs.insert(doc.ref_name.clone(), doc.clone());
    revs.refs.insert(doc.raw_ref.clone(), doc.clone());

    if doc.rev_type == RefType::Tag {
        let is_peeled = doc.ref_name.ends_with("^{}");
        if !is_peeled {
            if let Some(ver_str) = extract_semver_suffix(&doc.ref_name) {
                if let Ok(ver) = Version::parse(&ver_str) {
                    revs.versions.insert(ver.to_string(), doc.clone());
                }
            }
        }
    }
}

fn extract_semver_suffix(s: &str) -> Option<String> {
    // JS regex: /v?(\d+\.\d+\.\d+(?:[-+].+)?)$/ — matches an optional 'v' prefix
    // followed by a semver-shaped string at the END of the ref name.
    // Rust's `regex` crate isn't added yet for this crate — using it here.
    // NOTE: needs `regex` added to libnthgit's Cargo.toml (`cargo add regex`).
    use regex::Regex;
    let re = Regex::new(r"v?(\d+\.\d+\.\d+(?:[-+].+)?)$").ok()?;
    let caps = re.captures(s)?;
    Some(caps.get(1)?.as_str().to_string())
}

fn peel_tags(mut revs: Revs) -> Revs {
    let peeled_refs: Vec<String> = revs
        .refs
        .keys()
        .filter(|r| r.ends_with("^{}"))
        .cloned()
        .collect();

    for peeled_ref in peeled_refs {
        let peeled_sha = revs.refs.get(&peeled_ref).map(|d| d.sha.clone());
        let unpeeled_name = peeled_ref.trim_end_matches("^{}").to_string();

        if let Some(sha) = peeled_sha {
            if let Some(unpeeled) = revs.refs.get_mut(&unpeeled_name) {
                unpeeled.sha = sha;
                revs.refs.remove(&peeled_ref);
            }
        }
    }
    revs
}

fn sha_list(mut revs: Revs) -> Revs {
    let entries: Vec<(String, String)> = revs
        .refs
        .iter()
        .map(|(ref_name, doc)| (ref_name.clone(), doc.sha.clone()))
        .collect();

    for (ref_name, sha) in entries {
        revs.shas.entry(sha).or_insert_with(Vec::new).push(ref_name);
    }
    revs
}

fn dist_tags(mut revs: Revs) -> Revs {
    let head_sha = revs.refs.get("HEAD").map(|d| d.sha.clone());
    let latest_sha = revs.refs.get("latest").map(|d| d.sha.clone());

    let versions: Vec<String> = revs.versions.keys().cloned().collect();
    for v in versions {
        let ver_sha = revs.versions.get(&v).map(|d| d.sha.clone());

        if let (Some(ver_sha), Some(latest_sha)) = (&ver_sha, &latest_sha) {
            if ver_sha == latest_sha {
                revs.dist_tags.insert("latest".to_string(), v.clone());
                continue;
            }
        }

        if let (Some(ver_sha), Some(head_sha)) = (&ver_sha, &head_sha) {
            if ver_sha == head_sha {
                revs.dist_tags.insert("HEAD".to_string(), v.clone());
                if latest_sha.is_none() {
                    revs.dist_tags.insert("latest".to_string(), v.clone());
                }
            }
        }
    }
    revs
}

fn finish(revs: Revs) -> Revs {
    dist_tags(sha_list(peel_tags(revs)))
}
