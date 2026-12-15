// write_json.rs
use tokio::fs;
use serde::Serialize;
use serde_json::Value;
use crate::read_json::PackageJson;

pub async fn write_json(path: &str, mut pkg: PackageJson) -> Result<(), std::io::Error> {
    // delete pkg._id — same as JS `delete pkg._id`
    if let Value::Object(ref mut map) = pkg.value {
        map.remove("_id");
    }

    // serde_json has no built-in "stringify with custom indent string" —
    // only pretty (2-space fixed) or compact. Need serde_json::to_string_pretty
    // with a custom Formatter to honor pkg.indent exactly (e.g. tabs, 4-space).
    let raw = to_string_with_indent(&pkg.value, &pkg.indent) + "\n";

    let data = if pkg.newline == "\n" {
        raw
    } else {
        raw.replace('\n', &pkg.newline)
    };

    fs::write(path, data).await
}

fn to_string_with_indent(value: &Value, indent: &str) -> String {
    let mut buf = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(indent.as_bytes());
    let mut ser = serde_json::Serializer::with_formatter(&mut buf, formatter);
    value.serialize(&mut ser).unwrap();
    String::from_utf8(buf).unwrap()
}

// TODO flagged:
// 1. detect_indent() above is a rough guess, not a port of the real `detect-indent`
//    npm package. If json-parse-even-better-errors uses that package internally,
//    I need its source to match edge cases exactly (mixed tabs/spaces, no indent found, etc.)
// 2. serde's Serialize trait needs `use serde::Serialize;` import — omitted above for brevity,
//    add it or this won't compile.
// 3. Key order: serde_json::Value is backed by a Map that, WITHOUT the "preserve_order"
//    feature flag on the serde_json crate, does NOT preserve insertion order — it'll
//    alphabetize or hash-order keys, silently breaking the "minimal diff" goal this
//    whole file+read_json.rs pair exists for. MUST enable `serde_json = { features = ["preserve_order"] }`
//    in Cargo.toml or this entire effort produces wrong output that still "compiles fine."
