# Embedding `nth` in the IDE

This file describes how the IDE crate (`ide-ide`) embeds the `nth` library and
what is wired up today.

## How it is linked

`ide/Cargo.toml` adds these path dependencies from the `Nthsrc` workspace:

```toml
nth = { path = "../Nthsrc/nth" }
libnthsearch = { path = "../Nthsrc/libnthsearch" }
serde_json = "1"
tokio = { version = "1", features = ["full"] }
```

The `nth` crate is linked as a Rust library. The IDE does not call an `nth`
binary and does not start a JavaScript runtime for package management.
`libnthsearch` is used only for npm registry package search. `tokio` is used to
run that async search call on a worker thread. `serde_json` reads
`package.json` and `node_modules/<pkg>/package.json`.

`ide/src/nth_embed.rs` is the bridge between the UI and `nth`. The UI files
that call it are:

- `ide/src/app.rs` — app state, startup/open-folder sync, polling results.
- `ide/src/ui/sidebar.rs` — Packages tab, dependency list, Sync and Remove,
  npm package search and Add.
- `ide/src/ui/nth_toast.rs` — dependency toast with real project counts.
- `ide/src/ui/status_bar.rs` — real nth status indicator.
- `ide/src/ui/settings_window.rs` — nth settings, version, project status,
  Sync and Refresh.
- `ide/src/ui/command_palette.rs` — `nth: Sync Now` and
  `nth: Toggle Automatic Sync`.

## Calls into `nth`

Install, add, and sync use:

```rust
let nth = nth::api::Nth::new(project_root);
let report = nth.install_blocking(&nth::api::InstallRequest::default())?;
// Or for adding packages:
let report = nth.install_blocking(&nth::api::InstallRequest::add(specs))?;
```

Remove uses:

```rust
let report = nth.uninstall_blocking(&nth::api::UninstallRequest::remove([name]))?;
```

Every install, add, remove, and sync runs on a worker thread and sends an
event back to the UI through an `mpsc` channel. The UI polls that channel each
frame and refreshes the project snapshot after the job finishes.

Search uses:

```rust
let hits = libnthsearch::search(query, &SearchOpts { limit: Some(15), ..Default::default() }).await?;
```

The search runs against the default public npm registry endpoint
`https://registry.npmjs.org/-/v1/search`.

The library defaults are used: public registry, cache at
`<project>/.nth-cache`, normal install scripts, bin links, `package.json`
saving with the default `^` range, and lockfile version 3.

## What works

- **Project scan:** reads `package.json` and lists direct dependencies from
  `dependencies`, `devDependencies`, `optionalDependencies`, and
  `peerDependencies`. For each dependency it reads the installed version from
  `node_modules/<name>/package.json`. It checks for `package-lock.json` and
  counts top-level packages in `node_modules` (scoped packages are counted as
  packages). Nested packages are not counted in that number.
- **Sync project:** runs `Nth::install_blocking` with an empty request, which
  installs the project as declared in `package.json` and the lockfile. The
  result shows added, changed, and removed counts, or `up to date`.
- **Add package from search:** runs `Nth::install_blocking` with
  `InstallRequest::add(["name@version"])`. The search result version is used.
  The dependency is saved to `package.json` and the lockfile is updated.
- **Remove dependency:** runs `Nth::uninstall_blocking` with the dependency
  name. It removes the package from all dependency types, the lockfile, and
  `node_modules`.
- **Automatic sync:** when `Enable automatic sync` is on, opening a folder or
  starting the IDE runs a sync when the folder has a `package.json` and is not
  already synced. A project counts as synced when every direct dependency is
  installed and, if there are dependencies, `package-lock.json` exists.
- **Toast and status bar:** both use the real project snapshot and the latest
  nth result. The toast has a Sync project button. The status bar shows off,
  working, error, no package.json, synced, or needs sync. The status indicator
  is hidden when `Show status bar indicator` is off.
- **Settings:** shows the embedded nth version, project path, default cache
  path, dependency counts, last result, and Sync/Refresh buttons. Turning
  automatic sync off stops new nth work and blocks search/install/remove
  actions.
- **Command palette:** `nth: Sync Now` starts a project sync.
  `nth: Toggle Automatic Sync` toggles the setting and starts a sync when it is
  turned on for an unsynced project.
- **Saving `package.json` or `package-lock.json` in the editor:** refreshes the
  local project snapshot. If automatic sync is on and the project is not
  synced, it also starts a sync.

## What is not working or not included

- **No file watcher:** external edits are not detected automatically. Use the
  Refresh button or reopen the folder. Saving `package.json` or
  `package-lock.json` inside the IDE refreshes the snapshot and can start
  auto sync.
- **No cancellation:** a running install, uninstall, or search finishes even
  if automatic sync is turned off or another folder is opened. Only one
  install/uninstall runs at a time; opening another folder while one is running
  skips that folder's automatic sync.
- **`Run in background` toggle is stored only:** nth work always runs on a
  worker thread so the UI stays responsive. There is no background daemon or
  file watcher.
- **No private registry or auth UI:** the IDE always uses the public npm
  registry and the default per-project `.nth-cache` directory. Proxy, token,
  registry, and cache path settings are not exposed.
- **No version picker:** Add uses the version returned by search. Installing a
  specific version range must be done through the terminal or another caller.
- **No devDependency option:** the embedded API has no dev flag, and the CLI
  accepts `--save-dev` but saves the package under `dependencies`. In the
  Next.js test, `nth install eslint --save-dev` wrote `eslint` to
  `dependencies` instead of `devDependencies`.
- **Only npm packages are integrated:** Maven, Python, Android/Gradle, and
  other ecosystems are not handled by nth. The Packages tab searches npm only.
- **nth limits still apply:** global installs, workspaces, `update` requests,
  audit, hidden lockfile, patches, and bundle handling are not ported in nth
  and return errors or are absent. See `Nthsrc/api.md` for the library
  contract.
- **Lifecycle scripts:** nth does not provide Node.js. Install scripts run as
  nth normally does, but scripts that need `node` require Node.js to be
  installed and on `PATH`.
- **Terminal `nth` command:** the IDE terminal still runs the system shell. It
  does not add an `nth` or `ntx` executable to `PATH`; use the Packages tab,
  settings Sync buttons, or command palette for the embedded flow.
- **No GUI test in CI:** the bridge compiles with the IDE crate, and nth's
  library behavior is covered by the `Nthsrc` test suite. The IDE window and
  live network search were not launched in an automated test.

## Checks run

```sh
cargo fmt --manifest-path ide/Cargo.toml -- --check
cargo check --manifest-path ide/Cargo.toml --locked --offline
cd Nthsrc && cargo test --workspace --offline
```

Formatting passed. The IDE crate compiled with the embedded `nth` and
`libnthsearch` crates. The `Nthsrc` workspace test suite passed. The IDE
window and live npm search/install flow were not launched here.

For the full Next.js, ESLint, editor, and preview test report, see
[`TEST_REPORT.md`](TEST_REPORT.md).
