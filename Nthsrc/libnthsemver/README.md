# libnthsemver

Rust port of npm `semver` for `nth`.

**Ported source version:** 7.8.6  
**Source:** `cli-latest/cli-latest/node_modules/semver`

| Area | Status |
|---|---|
| Version parsing, comparison, and increments | Implemented; see `GAPS.md` |
| Range parsing and helpers | Implemented; some 1:1 differences are flagged |
| Public API exports | Implemented in `src/lib.rs` |
| Upstream fixture tests | Not available in the installed npm package; local unit tests included |

This crate is licensed under ISC. Differences and unported upstream behavior are recorded in `GAPS.md`.
