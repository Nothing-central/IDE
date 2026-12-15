# libnthvalidatename

Rust port of [`validate-npm-package-name`](https://github.com/npm/validate-npm-package-name)
for `nth`. Checks whether a string is an acceptable package name.

> **Status:** ported from the real `index.js` and `builtin-modules.json`. Not
> compiled yet (no `cargo build` has been run on this workspace).

## What this adds to `nth`

**No command of its own.** It is a library that other parts of `nth` call. It
is what makes `nth` refuse bad package names, and what produces the
warnings about names that used to be allowed.

Where it gets used (the call sites are from memory of the npm CLI, since only
`npm-package-arg` has been seen so far):

| Part of `nth` | Use | Seen? |
| --- | --- | --- |
| `libnthpackagearg` (npm-package-arg) | Rejects invalid names when a package spec is parsed. In `npa.js` this is `validatePackageName(...).validForOldPackages`, and a failure throws `EINVALIDPACKAGENAME`. | ✅ in `npa.js` |
| `nth install`, `nth view`, `nth publish`, `nth unpublish`, and any command that takes a package spec | Reached through `libnthpackagearg`, so a bad name fails early with a clear error. | via `npa` |
| `nth init` | Validates the name you type for a new package and shows the warnings. | from memory, not seen |

So it enables checks in commands that already exist. It does not add a new
command.

## Usage

```rust
use libnthvalidatename::{validate, NameInput, validate_input};

let r = validate("@scope/pkg");
assert!(r.valid_for_new_packages);

let r = validate("Foo");
assert!(r.valid_for_old_packages);        // still allowed...
assert!(!r.valid_for_new_packages);       // ...but warned about
println!("{:?}", r.warnings);             // Some(["name can no longer contain capital letters"])

let r = validate_input(NameInput::Null);  // JS accepts any value; this models null,
println!("{:?}", r.errors);               // undefined and non-strings too
```

## API

| JS | Rust |
| --- | --- |
| `validate(name)` | `validate(&str)` for the normal case, `validate_input(NameInput)` for JS `null` / `undefined` / non-string |
| result object | `ValidationResult { valid_for_new_packages, valid_for_old_packages, warnings, errors }` |

`warnings` and `errors` are `Option<Vec<String>>`. `None` means the JS deleted
that key because it was empty.

**Errors** (make the name invalid for old *and* new packages): null /
undefined / non-string, empty, starts with `.`, `-` or `_`, leading or
trailing spaces, `node_modules`, `favicon.ico`, and characters that are not
URL-friendly.

**Warnings** (still valid for old packages, not for new ones): Node core module
names, more than 214 characters, capital letters, and `~'!()*` in the last
path segment.

## JS quirks kept on purpose

- `trim()` follows JavaScript's whitespace set, not Rust's. JS strips U+FEFF
  and not U+0085, and Rust does the opposite.
- Length is counted in UTF-16 code units, like `name.length`.
- An unscoped name with unfriendly characters always gets the "URL-friendly"
  error, because `encodeURIComponent(undefined)` is the string `"undefined"` in
  JS.
- The core module list is Node's, kept 1:1 even though Rust has no such
  concept.

## Known gaps

- `toLowerCase()` (JS) and `to_lowercase()` (Rust) are separate Unicode
  implementations, so exotic input could differ.
- `src/builtin_modules.json` is a copy of Node's builtin list at the time the
  JS package was taken. It goes stale when Node adds modules, same as the JS.
- No tests have been run against the JS package's own test suite. The
  in-file unit tests are written from reading the source.

## Dependencies

```bash
cargo add regex serde_json
```

## License

ISC, matching upstream `validate-npm-package-name`. Add a `LICENSE` file to
this crate (FLAG: not yet created).
