# Progress (branch `ide-v1`)

Base commit: `942b6fc` (branch `ide-v1` created from HEAD).
Last update: 2026-12-23 (M0–M7 code written; test/verification run in progress).

## Milestones

| Milestone | Status | Notes |
| --- | --- | --- |
| M0 audit | done | `ide/FEATURES.md` (before-state table, crate tree, how work is done) |
| M1 Git integration | code written, tests running | `ide/src/git/{mod,worker,release,release_state}.rs`, `git_bridge.rs`, `ui/git_panel.rs` |
| M2 Templates | code written, tests running | 12 new template dirs under `ide/templates/<id>/`, `build.rs` embeds `files/**`, wizard search + preview + variables + name rules |
| M3 Releases | code written, package pending | `--version`, `--self-test`, `nth-ide` package name, Windows subsystem + console attach, `scripts/package-linux.sh`, `scripts/package-windows.ps1`, `.github/workflows/release.yml`, `ide/assets/nth-ide.desktop`, `docs/RELEASING.md` |
| M4 Slim nth | code written, check pending | `nth` feature `cli` (default) gates command/CLI modules and CLI-only crates; IDE uses `default-features = false` |
| M5 Release helper | code written in M1 files | project detect, bump, preflight, changelog, data plan, dry run, execute, gh optional draft, UI section in Git panel |
| M6 Android/Gradle/Logcat | code written, tests running | `ide/src/android.rs`, `android_bridge.rs`, `ui/android_panel.rs`; Gradle tasks tab, devices/APK/launch, streaming logcat |
| M7 Placeholder purge + docs | code written, re-audit pending | editor tab width/line numbers/word wrap/cursor; removed stored-only "Run in background"; `ide/MANUAL_TEST.md`; FEATURES.md re-audit after verification |

## Measurements

### Baseline release build (before M3/M4)

Command: `cargo build --manifest-path ide/Cargo.toml --release --locked --offline`
(existing release profile: opt-level 3, lto thin, codegen-units 1, strip true).

- Started from a warm `ide/target/release` with all dependencies compiled.
- `rustc --crate-name libnthconfig` alone ran at opt-level 3 + thin LTO for
  more than 12 minutes before the run was stopped at 35+ minutes wall time.
  Result: **build did not finish; baseline size not measured.**
- This is why M3 adds `[profile.release.package.libnthconfig] opt-level = 1`.

### Other numbers

- Unique packages in `cargo tree --manifest-path ide/Cargo.toml -e normal --prefix none`
  before M4: 430 (M0).
- After M4: see final report (recorded after the release build).

## Next steps for a new agent

1. `git switch ide-v1`
2. Read this file, `git log --oneline -10`, `ide/OPEN_QUESTIONS.md`.
3. Run the verification list at the end of the task and fix what fails.
