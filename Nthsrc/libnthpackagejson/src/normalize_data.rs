//! Port of `lib/normalize-data.js` (originally `normalize-package-data`).

use crate::license;
use libnthhostedgit::{FillOpts, GitHost};
use serde_json::{Map, Value};

const TYPOS: [(&str, &str); 18] = [
    ("dependancies", "dependencies"),
    ("dependecies", "dependencies"),
    ("depdenencies", "dependencies"),
    ("devEependencies", "devDependencies"),
    ("depends", "dependencies"),
    ("dev-dependencies", "devDependencies"),
    ("devDependences", "devDependencies"),
    ("devDepenencies", "devDependencies"),
    ("devdependencies", "devDependencies"),
    ("repostitory", "repository"),
    ("repo", "repository"),
    ("prefereGlobal", "preferGlobal"),
    ("hompage", "homepage"),
    ("hampage", "homepage"),
    ("autohr", "author"),
    ("autor", "author"),
    ("contributers", "contributors"),
    ("publicationConfig", "publishConfig"),
];

fn opts() -> FillOpts {
    FillOpts::default()
}

fn is_email(s: &str) -> bool {
    if let Some(at) = s.find('@') {
        if let Some(dot) = s.rfind('.') {
            return at < dot;
        }
    }
    false
}

fn can_parse_url(s: &str) -> bool {
    url::Url::parse(s).is_ok()
}

/// `extractDescription(description)`
pub fn extract_description(description: &str) -> String {
    let lines: Vec<&str> = description.trim().split('\n').collect();
    let mut start = 0;
    while start < lines.len() {
        let line = lines[start].trim();
        if !(line.is_empty() || line.starts_with('#')) {
            break;
        }
        start += 1;
    }
    let mut end = start + 1;
    while end < lines.len() && !lines[end].trim().is_empty() {
        end += 1;
    }
    if start >= lines.len() {
        return String::new();
    }
    lines[start..end.min(lines.len())]
        .join(" ")
        .trim()
        .to_string()
}

/// `stringifyPerson(person)`
pub fn stringify_person(person: &Value) -> Value {
    let s = match person {
        Value::String(s) => s.clone(),
        Value::Object(obj) => {
            let name = obj.get("name").and_then(Value::as_str).unwrap_or("");
            let url = obj
                .get("url")
                .or_else(|| obj.get("web"))
                .and_then(Value::as_str);
            let email = obj
                .get("email")
                .or_else(|| obj.get("mail"))
                .and_then(Value::as_str);
            let wrapped_url = url.map(|u| format!(" ({u})")).unwrap_or_default();
            let wrapped_email = email.map(|e| format!(" <{e}>")).unwrap_or_default();
            format!("{name}{wrapped_email}{wrapped_url}")
        }
        _ => return person.clone(),
    };

    let mut parsed = Map::new();
    // FLAG: the JS regexes operate on UTF-16 code units; char handling matches
    // for the names npm stores.
    let name_end = s.find(|c| c == '(' || c == '<').unwrap_or(s.len());
    let name = s[..name_end].trim();
    if !name.is_empty() {
        parsed.insert("name".to_string(), Value::String(name.to_string()));
    }
    if let Some(start) = s.find('<') {
        if let Some(end) = s[start..].find('>') {
            parsed.insert(
                "email".to_string(),
                Value::String(s[start + 1..start + end].to_string()),
            );
        }
    }
    if let Some(start) = s.find('(') {
        if let Some(end) = s[start..].find(')') {
            parsed.insert(
                "url".to_string(),
                Value::String(s[start + 1..start + end].to_string()),
            );
        }
    }
    Value::Object(parsed)
}

fn s<'a>(data: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    data.get(key).and_then(Value::as_str)
}

/// `normalizeData(data, changes)`
pub fn normalize_data(data: &mut Map<String, Value>, changes: &mut Vec<String>) {
    // fixDescriptionField
    if data.get("description").is_some_and(|d| !d.is_string()) {
        changes.push("'description' field should be a string".to_string());
        data.shift_remove("description");
    }
    if data.get("readme").is_some_and(Value::is_string)
        && s(data, "description").is_none_or(str::is_empty)
        && data.get("readme").and_then(Value::as_str) != Some("ERROR: No README data found!")
    {
        let description = extract_description(data.get("readme").and_then(Value::as_str).unwrap_or(""));
        data.insert("description".to_string(), Value::String(description));
    }
    if !data.get("description").and_then(Value::as_str).is_some_and(|d| !d.is_empty()) {
        changes.push("No description".to_string());
    }

    // fixModulesField
    if data.shift_remove("modules").is_some() {
        changes.push("modules field is deprecated".to_string());
    }

    // fixFilesField
    match data.get("files") {
        Some(Value::Array(_)) => {
            let files = data.get_mut("files").unwrap();
            if let Value::Array(list) = files {
                let before = list.len();
                list.retain(|f| f.is_string() && !f.as_str().unwrap_or("").is_empty());
                for _ in list.len()..before {
                    changes.push("Invalid filename in 'files' list:".to_string());
                }
            }
        }
        Some(_) => {
            changes.push("Invalid 'files' member".to_string());
            data.shift_remove("files");
        }
        None => {}
    }

    // fixManField
    if let Some(Value::String(man)) = data.get("man") {
        data.insert("man".to_string(), Value::Array(vec![Value::String(man.clone())]));
    }

    // fixBugsField
    let mut remove_bugs = false;
    if data.get("bugs").is_none() {
        if let Some(repo_url) = data
            .get("repository")
            .and_then(|r| r.get("url"))
            .and_then(Value::as_str)
        {
            if let Some(hosted) = GitHost::from_url(repo_url, &opts()) {
                if let Some(bugs) = hosted.bugs(&opts()) {
                    let mut obj = Map::new();
                    obj.insert("url".to_string(), Value::String(bugs));
                    data.insert("bugs".to_string(), Value::Object(obj));
                }
            }
        }
    } else if let Some(bugs) = data.get("bugs").cloned() {
        match bugs {
            Value::String(bugs) => {
                if is_email(&bugs) {
                    let mut obj = Map::new();
                    obj.insert("email".to_string(), Value::String(bugs));
                    data.insert("bugs".to_string(), Value::Object(obj));
                } else if can_parse_url(&bugs) {
                    let mut obj = Map::new();
                    obj.insert("url".to_string(), Value::String(bugs));
                    data.insert("bugs".to_string(), Value::Object(obj));
                } else {
                    changes.push("Bug string field must be url, email, or {email,url}".to_string());
                }
            }
            Value::Object(old) => {
                let mut new_bugs = Map::new();
                for k in ["web", "name"] {
                    if let Some(v) = old.get(k) {
                        changes.push(format!("bugs['{k}'] should probably be bugs['url']."));
                        new_bugs.insert("url".to_string(), v.clone());
                        break;
                    }
                }
                if let Some(url) = old.get("url").and_then(Value::as_str) {
                    if can_parse_url(url) {
                        new_bugs.insert("url".to_string(), Value::String(url.to_string()));
                    } else {
                        changes.push("bugs.url field must be a string url. Deleted.".to_string());
                    }
                }
                if let Some(email) = old.get("email").and_then(Value::as_str) {
                    if is_email(email) {
                        new_bugs.insert("email".to_string(), Value::String(email.to_string()));
                    } else {
                        changes.push("bugs.email field must be a string email. Deleted.".to_string());
                    }
                }
                if new_bugs.is_empty() {
                    remove_bugs = true;
                    changes.push(
                        "Normalized value of bugs field is an empty object. Deleted.".to_string(),
                    );
                } else {
                    data.insert("bugs".to_string(), Value::Object(new_bugs));
                }
            }
            _ => {}
        }
    }
    if remove_bugs {
        data.shift_remove("bugs");
    }

    // fixKeywordsField
    if let Some(Value::String(keywords)) = data.get("keywords") {
        let split: Vec<Value> = keywords
            .split(", ")
            .map(|k| Value::String(k.to_string()))
            .collect();
        data.insert("keywords".to_string(), Value::Array(split));
    }
    match data.get("keywords").cloned() {
        Some(Value::Array(list)) => {
            for kw in &list {
                if !kw.is_string() || kw.as_str() == Some("") {
                    changes.push("keywords should be an array of strings".to_string());
                }
            }
            let filtered: Vec<Value> = list
                .into_iter()
                .filter(|kw| kw.is_string() && kw.as_str() != Some(""))
                .collect();
            data.insert("keywords".to_string(), Value::Array(filtered));
        }
        Some(_) => {
            changes.push("keywords should be an array of strings".to_string());
            data.shift_remove("keywords");
        }
        None => {}
    }

    // fixBundleDependenciesField
    let bdd = "bundledDependencies";
    let bd = "bundleDependencies";
    if data.get(bdd).is_some() && data.get(bd).is_none() {
        let value = data.shift_remove(bdd).unwrap();
        data.insert(bd.to_string(), value);
    }
    match data.get(bd).cloned() {
        Some(Value::Array(list)) => {
            let mut filtered = Vec::new();
            for item in list {
                if !item.is_string() || item.as_str() == Some("") {
                    changes.push(format!(
                        "Invalid bundleDependencies member: {}",
                        json_str(&item)
                    ));
                    continue;
                }
                let name = item.as_str().unwrap().to_string();
                let deps = data
                    .entry("dependencies".to_string())
                    .or_insert_with(|| Value::Object(Map::new()));
                if let Value::Object(deps) = deps {
                    if !deps.contains_key(&name) {
                        changes.push(format!("Non-dependency in bundleDependencies: {name}"));
                        deps.insert(name.clone(), Value::String("*".to_string()));
                    }
                }
                filtered.push(item);
            }
            data.insert(bd.to_string(), Value::Array(filtered));
        }
        Some(_) => {
            changes.push(
                "Invalid 'bundleDependencies' list. Must be array of package names".to_string(),
            );
            data.shift_remove(bd);
        }
        None => {}
    }

    // fixHomepageField
    if data
        .get("homepage")
        .and_then(Value::as_str)
        .is_none_or(str::is_empty)
    {
        if let Some(repo_url) = data
            .get("repository")
            .and_then(|r| r.get("url"))
            .and_then(Value::as_str)
        {
            if let Some(hosted) = GitHost::from_url(repo_url, &opts()) {
                if let Some(docs) = hosted.docs(&opts()) {
                    data.insert("homepage".to_string(), Value::String(docs));
                }
            }
        }
    }
    if let Some(homepage) = data.get("homepage").cloned() {
        match homepage {
            Value::String(homepage) => {
                if !can_parse_url(&homepage) {
                    data.insert("homepage".to_string(), Value::String(format!("http://{homepage}")));
                }
            }
            _ => {
                changes.push("homepage field must be a string url. Deleted.".to_string());
                data.shift_remove("homepage");
            }
        }
    }

    // fixReadmeField
    if !data.get("readme").and_then(Value::as_str).is_some_and(|r| !r.is_empty()) {
        changes.push("No README data".to_string());
        data.insert(
            "readme".to_string(),
            Value::String("ERROR: No README data found!".to_string()),
        );
    }

    // fixLicenseField
    let license = data
        .get("license")
        .or_else(|| data.get("licence"))
        .and_then(Value::as_str);
    match license {
        None => changes.push("No license field.".to_string()),
        Some(license) => {
            if license.trim().is_empty() || !license::valid_for_new_package(license) {
                changes.push("license should be a valid SPDX license expression".to_string());
            }
        }
    }

    // fixPeople
    if let Some(author) = data.get("author").cloned() {
        data.insert("author".to_string(), stringify_person(&author));
    }
    for set in ["maintainers", "contributors"] {
        if let Some(Value::Array(list)) = data.get(set).cloned() {
            let mapped = list.iter().map(stringify_person).collect();
            data.insert(set.to_string(), Value::Array(mapped));
        }
    }

    // fixTypos
    for (typo, fix) in TYPOS {
        if data.contains_key(typo) {
            changes.push(format!("{typo} should probably be {fix}."));
        }
    }
}

fn json_str(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}
