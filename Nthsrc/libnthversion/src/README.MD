# libnthversion

Port of `libnpmversion` for the `nth` toolchain.

Bumps the version field in `package.json`, optionally commits and tags with
git, and runs `preversion`/`version`/`postversion` lifecycle scripts.

This is the library that powers `nth version <bump>` — when you run
`nth version patch` or `nth version 2.0.0`, this crate is what actually
does the work: reads your `package.json`, computes the new version, writes
it back, stages and commits the change, creates the git tag, and fires your
lifecycle scripts in the right order. Without this crate, `nth` has no
version-bumping capability at all.

## Usage

```rust
use libnthversion::{nth_version, VersionOpts};

#[tokio::main]
async fn main() {
    let new_version = nth_version("minor", VersionOpts {
        path: Some("/path/to/package".to_string()),
        message: "v%s".to_string(),
        ..VersionOpts::default()
    })
    .await
    .unwrap();

    println!("bumped to {}", new_version);
}
```

## Files

| Rust file | Original JS file |
|---|---|
| `lib.rs` | `index.js` |
| `version.rs` | `lib/version.js` |
| `commit.rs` | `lib/commit.js` |
| `tag.rs` | `lib/tag.js` |
| `enforce_clean.rs` | `lib/enforce-clean.js` |
| `retrieve_tag.rs` | `lib/retrieve-tag.js` |
| `read_json.rs` | `lib/read-json.js` |
| `write_json.rs` | `lib/write-json.js` |

## Known gaps

- `semver_inc`, `coerce_version`, `is_valid_loose` — semver handling is
  close but not a 1:1 match to node-semver's `coerce()` and loose parsing.
  Pathological version strings and preid switching in `prerelease` bumps
  are not fully handled. Will be addressed in a dedicated semver pass.
- `proc-log` calls are stubbed to `eprintln!` throughout — no structured
  logging yet, consistent with the rest of the codebase.
- `PackageJson.normalize()` (from `@npmcli/package-json`) is replaced with
  a bare `serde_json` parse in `lib.rs` — missing field normalization.
- `serde_json` must be added with `features = ["preserve_order"]` in
  `Cargo.toml` or key order in `package.json` will be scrambled on write.
- `libnthrunscript` env vars use `nth_old_version`/`nth_new_version` —
  open question from the spec: whether ALL `npm_*` vars get renamed to
  `nth_*` is still undecided. These two are renamed; others are not yet.
