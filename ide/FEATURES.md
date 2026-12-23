# IDE feature audit (M0 + M7 re-audit)

Date: 2026-12-23. Base commit: `942b6fc` on branch `ide-v1`.
M0 recorded the before-state (placeholders marked **stub**). This version is
the M7 re-audit after M1–M7: every visible element is either **working** or
was removed.

## How the IDE is put together

- **UI:** `ide/src/ui/*.rs` (egui 0.38, eframe). `ide/src/theme.rs` is the only
  file that defines colors (Dark "Cinema Noir Gold", Light "Paper Gold").
- **Background work:** worker threads started from `IdeApp` methods
  (`nth_embed.rs`, `scaffold.rs`, `lint.rs`, `process.rs`, `terminal.rs`,
  `git/worker.rs`, `git/release_state.rs`, `android_bridge.rs`) send events over
  `std::sync::mpsc` channels. `IdeApp::logic` polls the receivers each frame
  and asks egui for a repaint while work is running. Git work uses one queue +
  worker thread; release preflight/dry-run/execute use a generation counter so
  stale results after a folder change are dropped. The terminal and Gradle
  task runs use `portable-pty` + `vte`.
- **Wizard templates:** `ide/templates/*.json` (old inline manifests) and
  `ide/templates/<id>/template.json` + `files/**` (new directory templates),
  embedded by `ide/build.rs` into `MANIFEST_SOURCES` and `DIR_FILE_SOURCES`.
  Fields: category, order, name, description, icon, tags, variables,
  name_rule (`npm`/`crate`/`any`), questions, optional scaffold command,
  starter `files` map, `install`, `post_create` (`git_init`), `run_configs`.
- **`nth_embed`:** `ide/src/nth_embed.rs` (module, not a separate crate). It
  links `nth` with `default-features = false` (slim, `cli` feature off) and
  `libnthsearch` as path dependencies. It reads project state, runs
  `Nth::install_blocking` / `uninstall_blocking` on worker threads, and
  searches the public npm registry with `libnthsearch`. Add-as-Prod/Dev/
  Optional sets `SaveType` on `InstallRequest`.
- **Git:** `ide/src/git/{mod,worker,release,release_state}.rs` (UI-free logic +
  tests), `ide/src/git_bridge.rs` (worker/state wiring), `ide/src/ui/git_panel.rs`
  (panel + dialogs). Shells out to the `git` CLI.
- **Android:** `ide/src/android.rs` (parsers + tool wrappers), `android_bridge.rs`,
  `ide/src/ui/android_panel.rs` (Android sidebar tab, Gradle and Logcat tabs).
- **`libnth*` crates linked by the IDE after M4:** see the M4 section of
  `PROGRESS.md` / final report (`cargo tree` count changed from 430).

## Top bar (`ide/src/ui/top_bar.rs`)

| Element | Status | Implementation |
| --- | --- | --- |
| NOTHING IDE title | working | static brand label |
| Project chip | working | `app.project_root` file name |
| `⋯` menu → New Project… | working | `open_new_project` → `scaffold.rs` |
| Run config combo | working | `run_toolbar.rs`, `templates::load_run_configs` |
| Run / Stop | working | `process.rs` (shell + `node_modules/.bin` on PATH) |
| Build | working | build run config via `process.rs` |
| Open in browser | working | `process::open_in_browser` |
| Commands button | working | opens command palette |
| Packages button | working | selects Packages sidebar tab |
| Sync | working | `start_nth_sync` → embedded `nth` |
| Light/Dark mode button | working | `toggle_theme`, saved in settings |
| Settings button | working | opens settings window |
| Node.js missing banner + Install Node | working (opens nodejs.org) | `show_node_banner` |

## Activity bar (`ide/src/ui/activity_bar.rs`)

| Element | Status | Implementation |
| --- | --- | --- |
| Files | working | `sidebar::files` |
| Search | working | `sidebar::search` (text search, capped 500) |
| Git | working | `ui/git_panel.rs` (was a stub at M0) |
| Packages (nth) | working | `sidebar::packages` |
| Android | working | `ui/android_panel::sidebar` (was a stub at M0) |
| Settings gear | working | opens settings |

## Status bar (`ide/src/ui/status_bar.rs`)

| Element | Status | Implementation |
| --- | --- | --- |
| Project name | working | `project_root` |
| Git summary: branch, ↑ahead, ↓behind, dirty ●, spinner | working | `git_status`, `git_worker.is_busy()` |
| Status message | working | `status_message` |
| nth indicator | working | snapshot + busy/error |
| `UTF-8` | working | encoding is always UTF-8 |
| `Ln X, Col Y` | working | live caret from the editor (`editor_cursor`) |

## Sidebar: Files (`ide/src/ui/sidebar.rs`)

| Element | Status | Implementation |
| --- | --- | --- |
| Open folder button | working | `rfd` folder dialog → `open_folder` |
| Folder path edit + Go | working | `open_folder` |
| Project tree | working | `show_directory`, lazy collapsing |
| File rows | working | `open_file` into editor |
| Material icons | working | `icons.rs` + vendored PKief set |

## Sidebar: Search

| Element | Status | Implementation |
| --- | --- | --- |
| Search box + match list | working | `collect_matches`, click opens file |

## Sidebar: Git (`ide/src/ui/git_panel.rs`)

| Element | Status | Implementation |
| --- | --- | --- |
| Missing git message + Download Git | working | `git::git_available`, opens git-scm.com |
| Not-a-repo message + Initialize repository | working | `GitRequest::InitRepo` |
| Branch picker (local + remote) | working | `git_branches`, switch refused on dirty tree |
| New branch field + Create | working | `GitRequest::CreateBranch` |
| Fetch / Pull (ff-only) / Push… / Refresh | working | worker requests; Push opens review dialog |
| Commit message + Commit (disabled rules) | working | `GitRequest::Commit`; risky files → confirm dialog |
| Changed file groups (Staged/Changes/Untracked/Conflicted) | working | `status.entries` |
| Stage / Unstage | working | `GitRequest::Stage` / `Unstage` |
| Colored diff viewer + size/truncated note + Open/× | working | `GitRequest::Diff`, theme tokens |
| Recent commits (collapsible) | working | `GitRequest::Log` |
| Git log (collapsible, raw commands + output) | working | `git_command_log` |
| Release helper (project info, bump, preview, preflight, checks, changelog editor, plan, Dry run, Release, outcome, undo, output) | working | `git/release.rs`, `git/release_state.rs` |
| Commit risky-files dialog | working | `dialogs` |
| Push review dialog (branch, remote, upstream, default-branch confirm, set-upstream, commits) | working | `dialogs` |
| Release confirm dialog (type the version) | working | `dialogs` |

## Sidebar: Packages

| Element | Status | Implementation |
| --- | --- | --- |
| Sync project | working | `Nth::install_blocking` on worker |
| Refresh | working | `refresh_nth_snapshot` |
| Dependency list + Remove | working | `start_nth_uninstall` |
| npm package search | working (network) | `libnthsearch::search` |
| Add as Prod / Dev / Optional | working | `pkg_save_type` → `SaveType` on `InstallRequest`; section label in message |
| Add button | working (network) | `start_nth_install_to` |

## Sidebar: Android (`ide/src/ui/android_panel.rs`)

| Element | Status | Implementation |
| --- | --- | --- |
| adb missing message + Get platform-tools | working | `detect_adb`, opens Android download page |
| Refresh devices | working | `adb devices -l` on worker |
| Device list with state colors + selection | working | `parse_adb_devices` |
| APK path + Browse… + Install APK | working | `adb -s <serial> install -r` on worker |
| Activity field + Launch activity | working | `adb -s <serial> shell am start -n` |
| Gradle status (wrapper/PATH/missing) + List tasks + Open Gradle tab | working | `detect_gradle`, `list_gradle_tasks` |
| Result message | working | `android_message` |

## Bottom panel (`ide/src/ui/bottom_panel.rs`)

| Element | Status | Implementation |
| --- | --- | --- |
| Terminal tab | working | PTY `terminal.rs` + `terminal_view.rs`; tabs, split, close, Copy/Paste/Clear |
| Processes tab | working | `process.rs`, chips, Stop/Stop all, URL open, output |
| Problems tab | working | ESLint runner `lint.rs`, Lint file/project, open diagnostic |
| Gradle tab | working | `android_panel::gradle_tab`: tool state, List tasks, filter, task list, Run → new `Gradle: <task>` terminal tab |
| Logcat tab | working | `android_panel::logcat_tab`: adb state, device combo, Start/Stop, Pause, Clear, level combo, text filter, counter, bounded 2000-line colored view |

## Editor (`ide/src/ui/editor.rs`)

| Element | Status | Implementation |
| --- | --- | --- |
| Welcome: Open folder… | working | `rfd` → `open_folder` |
| Welcome: New project… | working | opens wizard |
| Welcome: shortcut/feature text | working | matches real shortcuts |
| Tab strip + close | working | `files`, refuses dirty close |
| Save button / Ctrl+S | working | writes file, refreshes nth/run configs |
| Lint button | working | `lint_active_file` (needs project eslint) |
| Text editor: font size | working | `editor.font_size` |
| Line numbers gutter | working | `editor.line_numbers` |
| Word wrap | working | `editor.word_wrap` (vertical-only scroll + width fill) |
| Tab width | working | Tab key inserts spaces to the next tab stop (`editor.tab_width`, 2–8) |
| Caret tracking | working | `TextEditOutput::cursor_range` → status bar |

## Settings (`ide/src/ui/settings_window.rs`)

| Element | Status | Implementation |
| --- | --- | --- |
| Editor: Font size | working | applied to editor font |
| Editor: Tab width | working | applied when Tab inserts spaces |
| Editor: Line numbers | working | drawn by the editor |
| Editor: Word wrap | working | changes editor scroll/wrap |
| Editor: Run ESLint on save | working | `save_active_file` → `start_eslint` |
| nth: Enable automatic sync | working | gates install/search/remove and auto sync |
| nth: Show status bar indicator | working | hides/shows indicator |
| nth: Sync project / Refresh | working | same as sidebar |
| Appearance: Dark / Light / Switch | working | `theme::set_mode`, saved |

Removed in M7: the "Run in background" checkbox (and `NthSettings.run_in_background`),
which was stored only; nth work always runs on a worker thread.

## Dialogs and overlays

| Element | Status | Implementation |
| --- | --- | --- |
| New Project wizard picker: search box, Clear, category chips, cards, tags, Use template | working | `ui/new_project.rs`, `templates::matches_query` |
| Wizard form: name + live validation, parent + Browse, variables, questions, file-tree preview (+ git init note), Create (disabled on invalid name), Back, log | working | `scaffold.rs`, `ui/new_project.rs` |
| Quick Open (Ctrl+P, Enter opens first) | working | `ui/quick_open.rs` |
| Command palette (Ctrl+Shift+P) | working | `ui/command_palette.rs`; all entries dispatch |
| nth toast (×, counts, Sync project) | working | `ui/nth_toast.rs` |

## Command palette entries (`ide/src/ui/command_palette.rs`)

Open Settings, Quick Open File, New Project…, Toggle Theme, Terminal: New
Terminal / Split Right / Split Down / Close Pane, Toggle Sidebar, Toggle Bottom
Panel, nth: Sync Now / Toggle Automatic Sync / Open Packages, ESLint: Lint
Active File / Lint Project, Save File, Git: Commit, Git: Push…, Git: Fetch,
Git: Pull (ff-only), Android: Refresh Devices / Show Android Tab / List Gradle
Tasks, Android: New Project — all wired.

## Changes from M0

1. Git sidebar tab + status-bar git summary implemented (M1); Release helper
   implemented (M5).
2. 12 new directory templates with tags, variables, name rules, post-create
   git init, wizard search + file preview + validation (M2).
3. `--version`, `--self-test`, `nth-ide` name, Windows console attach,
   packaging scripts, release workflow, desktop file, `docs/RELEASING.md` (M3).
4. `nth` slimmed with the `cli` feature; IDE drops CLI modules and their crates
   (M4).
5. Android sidebar, Gradle tab and Logcat tab are real tool wrappers (M6).
6. Settings stubs fixed (Tab width, Line numbers, Word wrap); "Run in
   background" removed; status bar caret is live (M7).
7. Packages "Add" got the Prod / Dev / Optional selector that sets `SaveType`
   (M4 requirement).
