# IDE and Next.js test report

Date: 2026-12-17

## What was tested

- IDE formatting, compile check, and unit tests.
- `nth` library and workspace tests.
- Real Next.js project install with the `nth` binary.
- ESLint install, clean check, and intentional error check.
- Sample Next.js site production build and static server preview.
- Interactive button in the sample site.
- JavaScript file edit reflected by the Next.js dev server.
- IDE ESLint JSON parser and dependency snapshot bridge tests.

## Environment

- Linux host, no computer-use control available.
- Node.js `v20.15.1` (system install).
- `nth` built from `Nthsrc` (reports npm `12.2.3`).
- Test project path: `/tmp/ide-next-site`.
- Next.js `16.5.2`, React `19.3.1`, React DOM `19.3.1`, ESLint `10.17.0`.
- The IDE does not bundle Node.js or ESLint yet. The `ide/components/`
  manifests are still metadata only. This test used system Node.js and
  project-local ESLint installed into the test project by `nth`.

## Results

### `nth` install

`nth install next react react-dom` in an empty project with a minimal
`package.json`:

- Exit code 0.
- Installed 26 packages.
- Took 345 seconds.
- Wrote `dependencies` with `next`, `react`, and `react-dom`.
- Created `package-lock.json` and `node_modules/.bin/next`.

`nth install eslint --save-dev`:

- Exit code 0.
- Installed 76 packages.
- Took 53 seconds.
- **Problem found:** `--save-dev` was ignored. `eslint` was saved under
  `dependencies`, not `devDependencies`. The embedded `nth` API has no dev
  option.

### Next.js sample site

Created these files in `/tmp/ide-next-site`:

- `app/layout.js`
- `app/page.js`
- `app/counter.js`
- `app/globals.css`
- `eslint.config.mjs`

`next build` result:

- Exit code 0.
- Compiled successfully in 43 seconds.
- Generated static pages successfully: `/` and `/_not-found`.
- No TypeScript errors (the project uses JavaScript files).

Static server `next start -p 3107`:

- Served on `http://127.0.0.1:3107/`.
- Page title: `Nova · Build calm software`.
- Main heading, links, feature cards, workflow section, and footer rendered.
- Browser snapshot showed all sections and the `Ship one more` button.
- Clicking `Ship one more` changed the button text to
  `Ship one more · 1 shipped`.
- At a 648 px viewport, page width was 633 px, so no horizontal overflow was
  seen.

Dev server `next dev -p 3108`:

- Served on `http://127.0.0.1:3108/`.
- Edited `app/page.js` headline from `Build calm` to `Ship calm`.
- The dev server response updated to include `Ship calm`.
- ESLint still passed on the edited file.
- Restored the original file and the response returned to `Build calm`.
- This tests editing and hot reload at the file level, not typing inside the
  IDE editor window.

### ESLint

- `./node_modules/.bin/eslint app/layout.js app/page.js app/counter.js` exited
  0 with no output.
- Piping `const unused = 1;` as `app/probe.js` through ESLint exited 1 and
  returned JSON with:
  - rule `no-unused-vars`
  - severity 2 (error)
  - line 1, column 7
  - message `'unused' is assigned a value but never used.`
- The IDE `lint.rs` parser accepts this JSON shape and turns it into Problems
  entries. Three parser tests passed.

### IDE checks

- `cargo fmt --manifest-path ide/Cargo.toml -- --check` passed.
- `cargo check --manifest-path ide/Cargo.toml --locked --offline` passed.
- `cargo test --manifest-path ide/Cargo.toml --offline lint::tests` passed
  (3 tests).
- `nth_embed` snapshot tests cover `package.json`, installed versions,
  lockfile detection, top-level `node_modules` count, and the unsynced state.
- `cargo test --workspace --offline` in `Nthsrc` passed earlier for the
  embedded package manager code.

## What was not tested

- The IDE window was not opened or visually inspected. This desktop cannot use
  computer control, so mouse and keyboard testing inside the IDE is not
  available. Update Freebuff Desktop to use computer control for that.
- JavaScript editing inside the IDE text editor and the Save shortcut were not
  exercised through the GUI. The underlying save/lint code compiles and the
  ESLint parser is unit tested.
- The live npm package search and Add button in the IDE were not clicked. The
  embedded search code compiles, and the test project was installed through
  the `nth` CLI from the same crate.
- The Android, Git, Gradle, and Logcat tabs are still placeholders.
- The `nth` `--save-dev` bug remains. Packages added from the IDE Packages tab
  are saved to `dependencies`.
- The IDE does not bundle Node.js, TypeScript, or ESLint binaries yet.

## Running the sample preview

The production server is left running for the preview at:

```text
http://127.0.0.1:3107/
```

The temporary project is at `/tmp/ide-next-site`.

---

# Project wizard milestones

## Assumptions

- The `nth` workspace is `Nthsrc/` (`cargo build -p nth`, `cargo test --workspace --offline`). `nothing-pm-main/` is left untouched.
- `NTH_NPM_CLI_DIR` points at `cli-latest/cli-latest` when parity tests need the real npm source.
- All scratch data lives in `./.work/` (ignored by git); `TMPDIR`, `CARGO_TARGET_DIR` and `XDG_CACHE_HOME` point inside it.
- The IDE UI is built with eframe/egui 0.38. Terminal emulation uses `portable-pty` for the PTY and `vte` for escape parsing.
- GUI preview is checked with the available X display (`DISPLAY=:0`) when possible; logic that cannot be exercised in a headless run is covered by unit tests.

## M1 — Theme system

- Added a central `Theme` struct in `ide/src/theme.rs` with two variants:
  - Dark: Cinema Noir Gold.
  - Light: Paper Gold.
- Each theme carries editor, panel, border, text, accent, status colors and a terminal palette (16 ANSI colors plus foreground, background, cursor, selection).
- Replaced all hardcoded UI color constants with accessors that read the active theme. `theme.rs` is the only file that defines colors.
- Added a theme toggle button in the top bar, a Dark/Light selector in Settings -> Appearance, and a `Toggle Theme` command palette entry. The mode is persisted in `settings.toml` under `theme = "dark" | "light"`.
- `cargo check --manifest-path ide/Cargo.toml --offline` passed.

## M2 — PTY terminal with tabs and splits

- Added `ide/src/terminal.rs`: `portable-pty` 0.9 spawns the default shell (`$SHELL`, `/bin/bash`, or `cmd.exe`), `vte` 0.15 parses escape sequences into an own screen grid with scrollback, SGR attributes, cursor movement, erase, OSC title, selection, and resize. Tabs and split panes are kept in a pane tree (`PaneTree` split/remove).
- Terminal colors come from the active `Theme` terminal palette (16 ANSI colors, foreground, background, cursor, selection) instead of hard-coded colors. Copy/paste uses `arboard`.
- UI: `ide/src/ui/terminal_view.rs` renders the grid, selection, and handles keyboard input; the bottom panel has Terminal/Processes/Problems/Gradle/Logcat tabs. The command palette has terminal actions.
- Unit tests (8 in `terminal`): text/newline/CR, SGR colors and attributes, scrollback, cursor/erase, OSC title and resize, selection spanning lines, pane split/remove, and a real PTY shell that runs `echo` and reads output. All passed.
- Manual GUI check: the terminal panel starts a shell and shows the prompt (also with Node missing; see M8). Full typing inside the short terminal panel was not fully visible; the PTY path itself is covered by the unit test.

## M3 — Process runner

- Added `ide/src/process.rs`: `ProcessManager` runs package scripts (`sh -c` on Unix, `cmd /C` on Windows, with `node_modules/.bin` prepended to `PATH`) or direct programs in their own process group. Stop sends SIGTERM to the group, then SIGKILL after 1.5 s. `Drop` stops all children.
- Output from stdout/stderr streams through a channel into `ProcessRecord`. `strip_ansi` removes CSI/OSC escapes for display. `detect_url` finds local URLs (`localhost`, `127.0.0.1`, `0.0.0.0`, `[::]` normalized to `localhost`). `open_in_browser` uses `xdg-open`, `open`, or `cmd start`.
- UI: `ide/src/ui/process_panel.rs` shows process chips, selected process details, detected URL with Open in browser, and output.
- Unit tests (4 in `process`): URL detection and ANSI stripping, CSI/OSC stripping, missing script record, and spawning/stopping a process group. All passed.
- GUI check: VitePress `docs:dev` started a real dev server, showed output in Processes, detected `http://localhost:5173`, opened it in the browser (status `Opened http://localhost:5173/ in browser`), stopped the process and closed the port; `vitepress build docs` exited 0.

## M4 — Material Icon Theme (PKief)

- Vendored real `PKief.material-icon-theme` 5.41.0 assets from Open VSX into `ide/assets/material-icons`: `material-icons.json` index, 1261 SVGs in `icons/`, `LICENSE` (MIT), and `NOTICE` crediting Philipp Kief and contributors. Only runtime assets are included.
- Added `scripts/fetch-icons.sh` and `scripts/fetch-icons.ps1` to re-download the extension into the same folder.
- Added `ide/src/icons.rs`: resolves file and folder names from the real index (longest extension wins), supports `_light` overrides for the light theme, rasterizes SVG with `resvg` 0.48.1 once per size into cached egui textures, and returns a fallback icon for unknown names without panicking. Tests cover required names, folder names, longest extension, light overrides, fallback, and texture caching (6 tests passed).
- GUI check: sidebar and editor tabs show real Material icons (Rust, TypeScript, JSON, TOML, folder and open-folder icons).

## M5 — Data-driven project templates

- Added `ide/templates/{nextjs,vitepress,rust,android}.json` manifests with categories, questions, command builders, file templates, `run_configs`, and install flag. `ide/build.rs` embeds the manifests into `MANIFEST_SOURCES`.
- Categories are ordered with Web Service first; Android (90) and Rust (100) are last. Adding a template needs only a new manifest file (no Rust changes).
- `ide/src/templates.rs` parses manifests, expands placeholders in commands (`{projectDir}` and flags from answers) and files (`{{projectName}}`, `{{projectNameSafe}}`, `{{q:id}}`, `{{q:id_path}}`), reads `.ide-template.json` run configs, and falls back to `package.json` scripts (`dev`, `start`, `build`) or `Cargo.toml` for run configs. Tests cover ordering, Next.js flags from real `create-next-app --help`, empty text answers, and placeholder expansion (4 passed).
- `.ide-template.json` stores the template id and run configs in the new project.

## M6 — New Project wizard (Next.js, VitePress, Rust, Android)

- Added `ide/src/scaffold.rs` and `ide/src/ui/new_project.rs`: reachable from the welcome screen, the `⋯` menu, and the command palette. The picker lists categories and template cards with icons and descriptions; the form renders the manifest questions as checkboxes, choice dropdowns, or text fields. The create view streams the scaffold log.
- The wizard rejects an existing non-empty project folder, runs the scaffold command non-interactively, writes template files, saves `.ide-template.json`, and runs `Nth::new(dir).install_blocking(&InstallRequest::default())` when the template sets `install: true` (Next.js runs `create-next-app --skip-install`, VitePress writes files and installs `vitepress`). Projects go to `./.work/projects` (or `IDE_PROJECTS_DIR`). On success the folder opens in the IDE and run configs refresh. Errors stay in the form in red.
- Tests (4 in `scaffold`): file writing and config, script-body lookup, rejecting non-empty folders, and streaming a failing command. All passed.
- GUI checks:
  - Picker shows Web Service, Android, Rust with Android and Rust last; Next.js and VitePress cards and their questions render.
  - VitePress project created end-to-end: files written, nth installed 2/2 deps, lockfile and bins created, nth toast synced, folder auto-opened, run combo showed `docs:dev`.
  - Next.js project created end-to-end with default linter `None`: `npx --yes create-next-app@latest ... --skip-install --use-npm --disable-git --yes --ts --no-eslint --no-biome --tailwind --src-dir --app --import-alias @/*`; nth installed 54 packages; `package-lock.json`, `node_modules/.bin/next`, `.ide-template.json` and nth toast (9/9 deps, lockfile found, 54 top-level packages, synced) were shown.
  - Error UI: choosing ESLint with Next.js fails in nth (`nth install failed: unable to resolve eslint@^2 || ^3 || ^4 || ^5 || ^6 || ^7.2.0 || ^8 || ^9`) and the wizard returns to the form with the message. This is the same upstream ESLint 10 peer conflict that makes npm fail with ERESOLVE for `eslint@^10` + `eslint-plugin-import@2.32.0` (verified with `npm install --package-lock-only`), so the template default was changed to `None`.

## M7 — Run/Stop/Build toolbar

- Added `ide/src/ui/run_toolbar.rs`: run configuration dropdown, Run↔Stop button, Build button (enabled when a build config exists), and Open in browser (shown when the selected config has a detected URL). Build spawns the build config as a process (not a hidden shell), so its output appears in Processes.
- `spawn_run_config` reads the script body from `package.json` and runs it through the shell with `node_modules/.bin` on `PATH` (`nth` has no `run` command). `refresh_run_configs` prefers the first non-build config.
- GUI checks for Next.js: dev run (`dev` selected) started `next dev`, Listen port and output appeared, detected `http://localhost:42695`, Open in browser updated status to `Opened http://localhost:42695 in browser`, Stop showed `Stop requested for dev` and ended the process tree, and Build ran `next build` to `Exited with code 0` with `.next/BUILD_ID` created. Process output no longer shows raw ANSI codes.

## M8 — Node.js detection and NTH_PROCESS_VERSION

- Added `ide/src/node.rs`: `detect_node()` finds `node` on `PATH` and runs `node --version`; `apply_node_version()` sets `NTH_PROCESS_VERSION` from the real version so embedded nth reports it. `find_program` handles Windows executable extensions.
- When Node is missing, `ide/src/ui/top_bar.rs` shows an amber banner with `INSTALL_NODE_MESSAGE` and an Install Node button that opens `https://nodejs.org`. The terminal shell still starts.
- Settings shows `Node.js <version> · NTH_PROCESS_VERSION set` when available.
- Tests (2 in `node`): finds `sh` on PATH, and sets the version only when Node is available. Passed.
- GUI check: launched with an empty `PATH`; the amber banner appeared with the Install Node button and the shell prompt still started in the terminal.

## M9 — Integration fixes

- Run configurations execute the package script body through the shell (fixed after initial commit), and output strips ANSI escapes.
- Sidebar and quick open skip `.nth-cache` so the nth cache is hidden from the project tree.
- Added `package_script_lookup_returns_the_script_body` test.
- `cargo test --manifest-path ide/Cargo.toml --offline`: 36 passed, 0 failed.
- `cd Nthsrc && cargo test --workspace --offline` (with `NTH_NPM_CLI_DIR=Nthsrc/cli-latest/cli-latest`): 316 passed, 0 failed.
- `cargo build --manifest-path ide/Cargo.toml --offline`: succeeded.

## M10 — Install benchmark (npm vs bun vs nth)

See [`BENCHMARK.md`](BENCHMARK.md) for the environment, method, raw timings, and limits. `scripts/bench-install.sh` runs three scenarios (puppeteer 26.3.0, next 16.5.3 + react/react-dom 19.3.1, vitepress 1.6.4) in fresh and lockfile modes with separate caches under `./.work/cache/{npm,bun,nth}`, `PUPPETEER_SKIP_DOWNLOAD=1`, a warm-up, and 5 timed runs. The script gives nth its own cache through `npm_config_cache`.

No nth source change was needed for the IDE work. Findings that affect results are recorded in BENCHMARK.md.

## Not tested in this round

- Android template scaffold/install was not run end-to-end (no Android SDK/emulator on this machine).
- Rust template scaffold/install was not run end-to-end in the GUI.
- Terminal split panes and quick open were not re-checked in the GUI after the last build; their logic is unit tested.
- Light theme rendering of the new wizard/process UI was not visually checked; dark theme screenshots were used.
- No automated GUI test exists; GUI checks were manual on `DISPLAY=:0` with screenshots.
