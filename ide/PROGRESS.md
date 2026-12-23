# Progress (branch `ide-v1`)

Base commit: `942b6fc` (branch `ide-v1` created from HEAD).
Last update: 2026-12-24 (M0–M7 code done; verification results below).

## Milestones and commits

| Milestone | Status | Commit | Notes |
| --- | --- | --- | --- |
| M0 audit | done | `5982e01` | `ide/FEATURES.md` (before-state table + re-audit after M7) |
| M1 Git integration | done | `ffb792e` | `ide/src/git/{mod,worker,release,release_state}.rs`, `git_bridge.rs`, `ui/git_panel.rs`; shared wiring files are in this commit |
| M2 Templates | done | `b0ea10f` | 12 new template dirs, `build.rs` embeds `files/**`, wizard search/preview/variables/name rules, post-create git init |
| M3 Releases | done | `5f19bf1` | `--version`, `--self-test`, `nth-ide` name, Windows subsystem + console attach, packaging scripts, `release.yml`, desktop file, `docs/RELEASING.md` |
| M4 Slim nth | done | `6875334` | `nth` feature `cli` (default) gates CLI modules and CLI-only crates; IDE uses `default-features = false` |
| M5 Release helper | done | `ffb792e` | project detect, bump, preflight, changelog, data plan, dry run, execute, gh optional draft, UI section in Git panel |
| M6 Android/Gradle/Logcat | done | `51016f2` | `android.rs`, `android_bridge.rs`, `ui/android_panel.rs` |
| M7 Placeholder purge + docs | done | `9904a82` + later test fix commit | editor tab width/line numbers/word wrap/caret; removed stored-only "Run in background"; `FEATURES.md`, `MANUAL_TEST.md`, `OPEN_QUESTIONS.md`, README |

Note: several shared files (`app.rs`, `main.rs`, `Cargo.toml`, `ui/*`,
`settings.rs`, `terminal.rs`, `nth_embed.rs`, `build.rs`) carry wiring for
several milestones, so they were committed by explicit path with the M1+M5
commit. Later milestones add their own exclusive files.

## Measurements

### Before/after M3 (release build)

Command: `cargo build --manifest-path ide/Cargo.toml --release --locked --offline`
(profile: opt-level 3, lto thin, codegen-units 1, strip true).

- **Before:** started from a warm `ide/target/release` with all dependencies
  compiled. `rustc --crate-name libnthconfig` alone ran at opt-level 3 + thin
  LTO for more than 12 minutes (CPU-bound); the run was stopped after 35+
  minutes wall time. The baseline build did not finish, so **no baseline
  binary size was measured**.
- **After** (`[profile.release.package.libnthconfig] opt-level = 1`, no other
  profile change): build finished in **795 s** (`ELAPSED=795`, exit 0) from a
  warm dependency cache and produced `ide/target/release/nth-ide` =
  **33,251,224 bytes** (~31.7 MiB). The run overlapped for ~2 minutes with
  the `Nthsrc` test build, so 795 s is an upper bound for the IDE build alone.

### Before/after M4 (slim nth)

Method: `cargo tree --manifest-path ide/Cargo.toml -e normal --prefix none
--offline`, unique lines after removing ` (*)` dedup markers. "Before" uses
`--features nth/cli` (the default-on feature), "after" is the normal IDE
dependency (`default-features = false`).

- **Before:** 430 packages.
- **After:** 426 packages.
- **Removed from the graph:** `libnthchalk`, `libnthpack`, `libnthredact`,
  `libnthversion`. The other CLI-only crates gated behind `cli` (`libnthgit`,
  `libnthfetch`, `libnthsemver`, `libnthtar`, `libnthssri`, `libnthabbrev`)
  stay in the graph because `libntharborist` / `libnthpacote` /
  `libnthconfig` also depend on them.
- **Code no longer compiled into nth:** `base_cmd`, `commands/*`, `npm`,
  `utils/*`, `cli::{entry, exit_handler, update_notifier}`; binaries `nth`
  and `ntx` require feature `cli`.
- **Verify:** `cargo check -p nth --no-default-features --offline` exits 0;
  `cargo test --workspace --offline` in `Nthsrc` exits 0 with default features.

## Verification run (this machine, Linux)

- `cargo test --manifest-path ide/Cargo.toml --offline` — 76 passed, 0 failed.
- `Nthsrc`: `cargo test --workspace --offline` — exit 0 (all workspace tests).
- `Nthsrc`: `cargo check -p nth --no-default-features --offline` — exit 0.
- `cargo fmt --check` for the touched Rust files — clean (untouched legacy
  files still differ from rustfmt and were left alone).
- Release build — exit 0, 795 s, 33,251,224 bytes.
- `nth-ide --version` → `nth-ide 0.1.0`; `--self-test` → 4 checks ok, exit 0.
- `scripts/package-linux.sh` → `dist/nth-ide-0.1.0-linux-x86_64.tar.gz`,
  `sha256sum -c SHA256SUMS.linux` → OK; tarball also holds `README.md`,
  `LICENSE-nth`, `THIRD_PARTY_NOTICES.md`, `licenses/`, `nth-ide.desktop`.
- GUI launch with `DISPLAY=:0`: ran under `timeout 12`, exit 124 (still
  running when stopped), stderr/stdout empty. Not viewed visually.
- Network template test (`NTH_NETWORK_TESTS=1`): Next.js TS + Vite React TS
  (nth install + build) and Node CLI (nth install + smoke run) — passed in
  139.10 s.

## Next steps for a new agent

1. `git switch ide-v1`
2. Read this file, `git log --oneline -10`, `ide/OPEN_QUESTIONS.md`,
   `ide/MANUAL_TEST.md`.
3. Run the manual checklist with a display; run CI on a tag to build Windows.
