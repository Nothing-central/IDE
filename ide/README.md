# Nothing IDE (`nth-ide`)

Nothing IDE is the desktop IDE of the Nothing Suite. It is a Rust eframe/egui
app with an embedded, slim `nth` package manager (no Node.js needed to install
packages). The binary is called `nth-ide`.

## Features

- **Editor**: tabs, save, line numbers, word wrap, tab width (2–8 spaces),
  caret position in the status bar, ESLint problems panel, Light/Dark theme.
- **Files / Search / Quick Open**: project tree, text search, Ctrl+P quick open.
- **Git panel** (uses the installed `git` CLI; no libgit2, no stored
  credentials): branch picker, create/switch branch (refuses a dirty tree),
  Fetch, Pull (ff-only), Push with a review dialog (branch, remote URL,
  commits going out, extra confirm for the default branch, set-upstream
  option), grouped changes (staged / changes / untracked / conflicted),
  Stage/Unstage, colored diff (truncated at 2 MB), commit box with a warning
  for risky files (`.env*`, `*.pem`, `id_rsa*`, `*.key`, files over 20 MB,
  `node_modules/`, `target/`), recent commits, and a collapsible "Git log" of
  raw commands and output. If `git` is missing the panel shows a download
  link. Auth failures show git's message and an "Open terminal here" button.
- **Release helper** (in the Git panel): Node (`package.json`) and/or Cargo
  (`Cargo.toml`, workspaces) project detection, patch/minor/major/prerelease/
  custom bump with live preview, preflight checks (clean tree, allowed branch,
  not detached, upstream not behind after fetch, tag absent locally and on the
  remote, optional test command), changelog draft from conventional commits
  (editable, prepended to `CHANGELOG.md`), a data plan with exact commands,
  Dry run that changes nothing, and Release (type the version to confirm).
  Formatting-preserving writes (`serde_json` preserve order, `toml_edit`).
  Execution stops at the first failure and never undoes a step automatically;
  manual undo commands are shown. The optional GitHub release uses `gh` as a
  draft when `gh` is installed and authenticated; otherwise the URL is shown.
  The helper never runs `npm publish` or `cargo publish`.
- **Project wizard**: 16 templates embedded as manifests + files:
  Next.js App Router (TS, JS), Vite + React (TS, JS), Vite vanilla, Node CLI,
  Express API, Node library (ESM), static HTML/CSS/JS site, Rust binary, Rust
  library, egui desktop app, plus the earlier Next.js, VitePress, Rust and
  Android entries. Search by name/tag, category chips, file-tree preview,
  variables (`{{name}}`, `{{description}}`, `{{author}}`, `{{q:ID}}`), escaped
  substitution for JSON/TOML, npm/crate name validation, path traversal
  refusal, non-empty target refusal, optional `git init` + first commit, and
  dependency install through the embedded `nth`.
- **Packages (nth)**: sync, dependency list, remove, npm search, and "Add as"
  Prod / Dev / Optional (sets `SaveType` on the install request). All work
  runs on worker threads; results come back over channels.
- **Android tools** (thin wrappers, real "tool not found" states):
  - Gradle: detects `gradlew` / `gradlew.bat` / `build.gradle*`, lists tasks
    (`gradlew tasks --all` parsed), filters them, and runs a task in a new
    terminal tab with streamed PTY output.
  - adb: lists devices (`adb devices -l`), installs an APK, launches an
    activity. Missing adb shows install instructions and a download button.
  - Logcat: streams `adb logcat -v threadtime` for a device with level filter,
    text filter, Pause, Clear and a bounded 2000-line buffer.
- **Terminal / Processes**: PTY terminal with tabs/splits and a process panel
  for run configurations (with local URL detection).

## Build and run

```sh
cargo build --manifest-path ide/Cargo.toml --release --locked
./ide/target/release/nth-ide --version
./ide/target/release/nth-ide --self-test   # no GUI needed; exits non-zero on failure
./ide/target/release/nth-ide
```

`--self-test` checks git availability, an offline embedded nth install into a
temp folder, template rendering, and settings load/save. It points package
caches at its own temp folder and deletes it afterwards.

Linux build dependencies (Ubuntu): `pkg-config libssl-dev libx11-dev
libxcursor-dev libxi-dev libxrandr-dev libxkbcommon-dev libwayland-dev
libgl1-mesa-dev libfontconfig1-dev`.

## Settings (`settings.toml`)

Stored in the platform config directory under `nth-ide/settings.toml`:
theme, editor (`font_size`, `tab_width`, `line_numbers`, `word_wrap`,
`lint_on_save`), layout, nth (`enable_auto_sync`, `show_status_indicator`)
and `[release]` (`allowed_branches`, default `main`, `master`, `release/*`;
`test_command`, default empty with a preflight warning; `test_timeout_secs`,
default 300).

## Tests and docs

- `cargo test --manifest-path ide/Cargo.toml --offline` — git (temp repos and
  a local bare origin), release plan, templates, Android parsers, settings.
  Network template tests run only with `NTH_NETWORK_TESTS=1`.
- `cd Nthsrc && cargo test --workspace --offline` — nth CLI with default
  features (`cli`).
- `cargo check --manifest-path Nthsrc/Cargo.toml -p nth --no-default-features --offline`
  — the slim embedded `nth` used by the IDE.
- `ide/FEATURES.md` — UI audit; `ide/MANUAL_TEST.md` — click-through test
  plan; `ide/OPEN_QUESTIONS.md` — spec/code contradictions;
  `docs/RELEASING.md` — release workflow; `ide/PROGRESS.md` — milestone state.
