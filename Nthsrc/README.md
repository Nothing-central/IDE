# nth

`nth` is an embeddable npm-compatible package manager written in Rust. It is a
port of the npm CLI, so it runs real npm behavior, not a look-alike. Each npm
JavaScript file becomes one Rust file, and each npm package becomes one
`libnth*` crate.

`nth` is a Rust library first and a CLI second. It needs **no JavaScript
runtime**: no Node.js, no embedded JS engine, no JavaScript files at runtime.
The library installs packages, writes `package.json` and `package-lock.json`
and links bins, all from Rust. The API contract is in [`api.md`](api.md).

## Embed it

```rust
use nth::api::{InstallRequest, Nth};

let nth = Nth::new("/path/to/project");
let report = nth.install_blocking(&InstallRequest::add(["chalk@4.1.2"]))?;
println!("added {} packages", report.added);
```

The async form is `nth.install(&request).await`. A `Nth` holds no global state,
so several projects can be handled in one process. `api.md` documents the
types, the npm option mapping and the test contract.

## What works today

```sh
cargo run -p nth -- --version     # prints the npm version it ports (12.2.3)
cargo run -p nth -- prefix
cargo run -p nth -- config list
cargo run -p nth -- ping
cargo run -p nth -- install        # install from package.json / lockfile
cargo run -p nth -- install chalk  # add a package
cargo run -p nth -- rm chalk       # remove it again (also `uninstall`)
cargo run -p nth -- exec -- next   # run a package binary (needs Node for JS bins)
```

`ntx` is the npx wrapper. It runs a local `node_modules/.bin` binary, a
`package.json` `bin` entry, or a package it installs into the `_npx` cache:

```sh
ntx next --version                # asks before installing a missing package
ntx --yes next --version          # install without asking
ntx --no next --version           # cancel instead of downloading
ntx -c 'eslint .'                 # shell command with local bins on PATH
ntx -p prettier prettier --check .
ntx --no-install some-bin         # fail instead of downloading
```

Ported commands:

- `config` — `set`, `get`, `delete`, `list`, `edit`, `fix`
- `exec` — the `npx` command, also reachable as `nth x` and the `ntx` binary
- `install` — local projects: `install`, `install <spec>`, `--dry-run`,
  `--package-lock-only`, `--save-exact`, `--ignore-scripts`, `--no-bin-links`
- `uninstall` — also `rm`, `remove`, `un`: remove a package from
  `package.json`, `package-lock.json` and `node_modules`; `--dry-run`,
  `--no-save`, `--ignore-scripts`
- `pack`
- `prefix`
- `ping`
- `--version` / `-v`

Every other command name ends with `ENOTPORTED`. The command is known, but its
module is not written yet.

## Installed store and read-only files

`nth` keeps an extracted package store under the cache directory (by default
`$HOME/.npm/_nth_store/`). For packages without install scripts, files in
`node_modules` are read-only hardlinks to store files. An in-place edit of such
a file fails with `EACCES` (Permission denied on Windows); an atomic editor
save replaces only the `node_modules` path and leaves the store unchanged.

If a workflow edits dependencies in place (for example `patch-package`), use
`NTH_STORE_COPY=1` to copy files instead of hardlinking them. Copies are also
used automatically when the project's `package.json` has a `preinstall`,
`install` or `postinstall` script, or depends on `patch-package`. Install
scripts themselves always receive writable copies.

## Node.js version for engine checks

`nth` is a Rust binary and does not start a JavaScript runtime. For
`engines.node` / `engines.npm` resolution it runs `node --version` once when
`node` is on `PATH`. If `node` is not on `PATH`, engine filtering is skipped
and one notice is printed. `NTH_PROCESS_VERSION` (or `NTH_NODE_VERSION`)
overrides the detected version.

The detected version is cached in nth's own cache directory
(`$npm_config_cache` or `~/.npm`, file `_nth_node_version`) with the resolved
`node` path, file size and modification time. A changed `node` executable
invalidates the record and runs detection again. This avoids paying the
`node --version` process startup cost on every nth run.

## What is not available

- `install` and `uninstall` for global installs (`-g`) and workspaces. Both
  return `ENOTPORTED`; local project use works.
- The `libntharborist` crate ports the in-memory node/edge model, link
  relationships, dependency validation and flags, node inventory indexes, a
  partial `load-actual` filesystem scan, a partial `load-virtual` loader for
  package-lock `packages` data and basic v1 dependency trees, a first
  `build-ideal-tree` pass (including `install <spec>` add and `rm` remove
  requests), a partial reifier (extract, links, bin links, install scripts),
  and lockfile saving for `lockfileVersion` 1 to 3. Recursive peer-set conflict
  resolution, `update` requests, workspace mapping, audit, patches, bundle
  handling and the hidden lockfile are not ported. Placement is a single hoisting pass, so
  forcing a downgrade of an already-hoisted transitive dependency can fail
  where npm would nest it.
- Registry signature and attestation verification. Both options default to
  off, like npm outside `npm audit signatures`. Turning them on returns
  `NotPorted`; it does not skip the check.
- Log files and `--timing` output. The `LogFile` and `Timers` modules are not
  wired up yet.

`nth` reads the Node version from `NTH_PROCESS_VERSION`. If it is unset, the
version check sees `v0.0.0` and prints a warning.

## Layout

- `nth/` — the package: `src/lib.rs` is the embeddable library (`api.rs` is
  the public surface), `src/main.rs` is the `nth` CLI, `src/bin/ntx.rs` is the
  `npx` wrapper, `tests/` holds the API, parity and command tests
- `api.md` — the API specification and test contract
- `CONTRIBUTING.md` — the rules for the port
- `LICENSE` — MIT, with the npm attribution note
- `libnth*` — ports of npm packages (`libnpm<x>` -> `libnth<x>`)
- `libnthtar` — tar create and extract, built on the Rust `tar` and `flate2`
  crates because node-tar is not ported

Ported packages include `@npmcli/config`, `semver`, `npm-registry-fetch`,
`ssri`, `cacache`, `@npmcli/package-json`, `pacote` (partial),
`npm-packlist`, `ignore-walk`, `npm-pick-manifest`, `npm-package-arg`,
`hosted-git-info`, `@npmcli/run-script`, `libnpmpublish`, `libnpmaccess`,
`libnpmorg`, `libnpmsearch`, `libnpmteam`, `@npmcli/redact`, `proc-log`,
`chalk`, `abbrev`, `validate-npm-package-name`, `npm-install-checks`,
`npm-bundled` and `@npmcli/installed-package-contents`.
`@npmcli/arborist` is partially ported and wired into `nth install`.

## Build and test

```sh
cd Nthsrc
cargo build -p nth
cargo test --workspace --offline
```

Every test must pass. `nth/tests/api.rs` covers the embeddable API with local
packages only, plus one parity test that compares the lockfile with the real
npm CLI.

Some tests compare the Rust port with the real npm package through Node. They
use the npm CLI source in `../cli-latest/cli-latest`, and they skip themselves
when that tree or Node is missing. `NTH_NPM_CLI_DIR` can point at another npm
checkout.

## Conventions

- One npm JS file maps to one Rust file. Gaps and assumptions are marked
  `FLAG` in the file header.
- Real Rust crates replace only dependencies that have no port, such as
  `reqwest`, `tar` and `flate2`.
- Names use snake_case. The CLI is `nth`.
