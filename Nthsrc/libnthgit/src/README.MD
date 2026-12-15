# libnthgit

Rust port of `@npmcli/git` — the git-spawning layer `nth` uses for cloning,
tagging, committing, and checking repo state.

## Status: in progress, not yet buildable end-to-end

This crate is being ported file-by-file from the original npm JS source.
Some pieces are complete and consistent with each other; some are stubs.
This README tracks which is which so nothing gets lost.

## Ported files

| File | Status | Notes |
|---|---|---|
| `lib.rs` (index) | done | re-exports the 7 public functions |
| `spawn.rs` | mostly done | retry loop + backoff logic is a guessed approximation of `@gar/promise-retry`, not a verified port |
| `is.rs` | done | cheap `.git` folder existence check |
| `find.rs` | done | walks up directories looking for a git repo |
| `is_clean.rs` | done | wraps `git status --porcelain` |
| `errors.rs` | done | `GitError` enum, now carries `stderr` on each variant |
| `make_error.rs` | done | classifies raw spawn failures into `GitError` variants |
| `clone.rs` | done, low priority | full `git clone` logic (shallow/branch/mirror strategies); not currently used by any version-bump file, only needed for `nth install git+url` style installs |
| `revs.rs` | done | wraps `git ls-remote` + in-memory LRU-style cache (hand-rolled, not using the `lru` crate yet) |
| `lines_to_revs.rs` | done | parses `ls-remote` output into a structured `Revs` object |
| `opts.rs` | done, with a stub inside | builds git spawn options (env vars, ssh/askpass defaults); `parse_ini` does not actually parse `~/.gitconfig` yet — always returns empty |
| `which.rs` | done | locates the `git` binary on `$PATH`, returns `GitError::NoGit` if missing |
| `utils.rs` | done | `is_windows()` platform check |

## Known gaps — not hidden, not yet fixed

1. **`parse_ini` in `opts.rs` is a stub.** It never reads real `~/.gitconfig`
   content. This means the "don't override the user's own ssh/askpass
   config" safety check currently never finds anything, even if the user
   has those settings. Needs a real INI parser (`rust-ini`, `configparser`,
   or hand-written) before this is trustworthy.

2. **`@npmcli/promise-spawn` was not ported.** `spawn.rs`'s `run_process`
   function uses a direct `tokio::process::Command` call instead — covers
   the basic case (run command, capture stdout/stderr) but likely misses
   details the real package handles (stdin piping, signal forwarding,
   richer error shaping).

3. **`@gar/promise-retry`'s backoff formula was not ported**, only
   approximated (`min_timeout * factor^attempt`, clamped to `max_timeout`).
   Retry *timing* may not match the original package exactly, though retry
   *count* and the retryable/non-retryable classification do match.

4. **`spawn.rs`'s `SpawnOpts` and `opts.rs`'s `SpawnOpts` are two separate,
   non-identical structs that currently share a name.** This has not been
   resolved yet and will cause a real compile error when `spawn.rs` calls
   `make_opts(opts)`. Needs merging or an explicit conversion before this
   crate builds.

5. **`npm-pick-manifest`** (used by `clone.rs` for `spec.gitRange` — picking
   a tag that matches a semver range) is not ported. That code path
   currently returns `None` unconditionally.

6. **Rust's `semver` crate has no equivalent to node-semver's `coerce()` /
   loose parsing.** Tags like `v1.2.3` need manual `v`-stripping before
   `Version::parse` will accept them; this is handled inconsistently
   across files right now (some strip `v`, some don't yet).

## Build

Not yet attempted. The gaps above are expected to surface as real compile
errors on first `cargo build` — that's intentional, errors will be fixed
as they come up rather than guessed at in advance.

## License

MIT (matching the original `@npmcli/git` license)
