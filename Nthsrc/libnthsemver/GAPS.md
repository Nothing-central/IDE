# Port gaps

Source inspected: npm `semver` 7.8.6 at `cli-latest/cli-latest/node_modules/semver`.

| File | Gap |
|---|---|
| `src/classes/semver.rs` | `// FLAG:` JS string length is UTF-16 code units; the length guard uses `encode_utf16()` to match the limit, but internal string storage and slicing remain Rust UTF-8. |
| `src/classes/range.rs` | `// FLAG:` Loose parsing drops expansion errors broadly rather than validating each resulting comparator with the exact upstream `COMPARATORLOOSE` regular expression. Some malformed loose ranges may therefore normalize differently. |
| `src/classes/range.rs` | `// FLAG:` Range satisfaction/intersection and comparator reduction are implemented with direct Rust helpers rather than all upstream regex transformation and null-set paths; edge cases involving malformed ranges, prereleases, and comparator intersections need differential verification. |
| `src/classes/range.rs` | Upstream uses one shared process-wide LRU cache. This port uses a thread-local cache, so cache sharing across threads differs. |
| `src/functions/parse.rs` | `// FLAG:` JS parse returns an existing SemVer instance unchanged. The typed Rust API accepts only source text and cannot preserve JS object identity. |
| `src/internal/debug.rs` | `// FLAG:` `NODE_DEBUG` enables the diagnostic gate, but only a small Rust formatting helper is provided; upstream's variadic `console.error('SEMVER', ...)` call sites are not reproduced. Default remains a no-op. |
| `src/internal/re.rs` | `// FLAG:` Token patterns are exposed as ordered strings, not compiled JavaScript-compatible `RegExp` objects; only this Rust crate's parser uses manual parsing. Lookaround/backreference behavior is therefore not applicable to the source list. |
| `src/internal/trim_comparator_whitespace.rs` | `// FLAG:` This is a character-based replacement for upstream's bounded scanner. It removes whitespace after operator characters but does not reproduce every matching boundary or scanner optimization in the 438-line source file. |
| `src/functions/coerce.rs` | `// FLAG:` Coercion uses Rust `regex` patterns equivalent to the upstream plain/full token sources, plus a manual RTL overlap loop. Differential edge cases involving Unicode boundary characters or overlong components should still be verified. |
| `src/functions/sort.rs`, `src/functions/rsort.rs` | `// FLAG:` The API returns `Result<(), _>` rather than returning the mutated JavaScript array; Rust's stable slice sort preserves order for equal comparator results. |
| `src/ranges/subset.rs` | `// FLAG:` The full prerelease-aware `simpleSubset` implementation from upstream is not ported; current boundary checking is approximate for nontrivial range unions. |
| `src/ranges/outside.rs` | `// FLAG:` The implementation simplifies upstream's flipped-comparator checks; unusual prerelease boundaries may classify differently. |
| `src/ranges/simplify.rs` | `// FLAG:` The implementation covers the common sorting and interval simplification path; JS mutation/string-object handling and unusual version inputs are not represented in the Rust API. |
| `src/bin/semver.rs` | `// FLAG:` CLI argument parsing and help output are a compact Rust translation, not a byte-for-byte reproduction of Node's process/console behavior. |
| `src/lib.rs` | `// FLAG:` JavaScript `re` is represented as an ordered source-string list rather than compiled regular expressions. Rust functions also use typed return values and cannot preserve JavaScript object identity. |
| `tests` | The installed npm distribution does not include `test/` or `test/fixtures/`. Per user direction, the port proceeds without copying upstream tests; embedded Rust unit tests cover the implemented API, but the upstream fixture suite has not been ported. |

## Coverage note

Every `.js` source file in the installed package has a Rust counterpart or is
represented by the crate root: `index.js` and `preload.js` by `src/lib.rs`,
`classes/index.js` by `src/classes/index.rs`, and `bin/semver.js` by
`src/bin/semver.rs`. No upstream test files were present in that package.
