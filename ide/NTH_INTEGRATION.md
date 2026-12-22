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

`ide/src/scaffold.rs` also calls `nth` directly when a New Project wizard
template has `install: true` (see below).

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

The embedded `Nth::new` sets `prefer_online: true` (see
`Nthsrc/nth/src/api.rs`). This makes every manifest pick try the registry
first, so a stale local packument cache cannot pin an old `latest` version.
The cost is that large packuments such as `next` (about 25 MB) are refetched
and parsed during resolution, so `next` installs stay slow even with a warm
tarball cache. This was observed with the CLI too
(`nth install --prefer-online --dry-run`), not only in the IDE.

New Project templates use the same call:

```rust
if template.install && project_dir.join("package.json").is_file() {
    let nth = Nth::new(project_dir.clone());
    nth.install_blocking(&InstallRequest::default())?;
}
```

The wizard shows the install log lines and any error in the dialog. Next.js
runs `create-next-app --skip-install`, then the IDE runs the same embedded
install. The VitePress template writes its files, then the IDE installs
`vitepress` with `nth`.

Search uses:

```rust
let hits = libnthsearch::search(query, &SearchOpts { limit: Some(15), ..Default::default() }).await?;
```

The search runs against the default public npm registry endpoint
`https://registry.npmjs.org/-/v1/search`.

The library defaults are used: public registry, cache at
`<project>/.nth-cache`, normal install scripts, bin links, `package.json`
saving with the default `^` range, and lockfile version 3.

## Node.js detection

At startup `ide/src/node.rs` finds `node` on `PATH`, runs `node --version`, and
sets `NTH_PROCESS_VERSION` from that value so embedded `nth` reports the real
Node version. When Node is missing, the top bar shows an amber banner with a
link to `https://nodejs.org` (the Install Node button). The IDE does not bundle
Node.js; the terminal shell still starts without Node.

Package scripts (`dev`, `build`, `start`, or template `run_configs`) run through
the system shell (`sh -c` on Unix, `cmd /C` on Windows) with
`node_modules/.bin` added to `PATH`, like `npm run`. `nth` has no `run`
command, so the IDE reads the script body from `package.json` and runs it
directly. Direct program run configs (for example `cargo run`) use
`Command::new` without a shell.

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
- **Wizard installs:** VitePress and Rust templates (and Next.js after
  `create-next-app --skip-install`) install through the embedded `nth` and show
  the result in the wizard and the nth toast.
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

- **ESLint 10 peer conflict in Next.js:** with `create-next-app --eslint`,
  `package.json` asks for `eslint: ^10` while `eslint-plugin-import@2.32.0`
  (a dependency of `eslint-config-next@16.5.3`) declares the peer range
  `^2 || ^3 || ^4 || ^5 || ^6 || ^7.2.0 || ^8 || ^9`. Both `nth` and
  `npm@10.9.8` reject this tree (`unable to resolve ...` / `ERESOLVE`). The
  Next.js template therefore defaults the linter to `None`; `Biome` and `None`
  install cleanly. Users can still choose ESLint and will see the error in the
  wizard.
- **Stale CLI cache:** the standalone `nth` CLI uses `~/.npm` unless
  `npm_config_cache` is set. A stale packument there once made
  `nth install next@16.5.3` fail with `No matching version found`. The
  embedded `Nth` is not affected because it uses `prefer_online: true`. Set
  `npm_config_cache` to a fresh folder for CLI runs.
- **Slow big installs:** a first `next` install can take 1-2 minutes or more
  because of the large packument and many packages. The IDE is not frozen
  during the install; the wizard waits on its worker thread.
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
  accepts `--save-dev` but saves the package under `dependencies`.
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
  settings Sync buttons, wizard, or command palette for the embedded flow.

## Checks run

```sh
cargo check --manifest-path ide/Cargo.toml --offline
cargo test --manifest-path ide/Cargo.toml --offline
cd Nthsrc && cargo test --workspace --offline
```

Results are recorded in [`TEST_REPORT.md`](TEST_REPORT.md). Install timings
for `npm`, `bun`, and release `nth` are in [`BENCHMARK.md`](BENCHMARK.md).
