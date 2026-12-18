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
