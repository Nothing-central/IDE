# nth API specification

Status: draft. This document is the contract for `nth` used as a library.
The CLI is one caller of the same API.

## Goal

`nth` is an embeddable npm-compatible package manager written in Rust.
It installs packages into a project directory and leaves the same files npm
leaves: `package.json` dependency specs, `package-lock.json`, `node_modules/`
and `node_modules/.bin` links.

`nth` must not need a JavaScript runtime at any point:

- no Node.js binary,
- no embedded JS engine,
- no JavaScript source files at runtime,
- no child process that runs JavaScript.

The npm behavior is ported to Rust. The one-JS-file-to-one-Rust-file rule and
the `FLAG` convention stay in force for the ported modules.

## Design rules

1. **npm behavior first.** Where npm and this crate disagree, npm is right.
   Write a test that shows the difference, then fix the port.
2. **No hidden global state.** No module changes the working directory, the
   process environment or a process-wide config. Everything a call needs comes
   from the `Nth` value and the `InstallRequest`.
3. **Same result through CLI and library.** The `nth install` command builds
   an `InstallRequest` and calls the API. Do not keep two install paths.
4. **Unported behavior fails loudly.** A caller must never get a silent partial
   install. Unported options return an error that names the missing feature.
5. **Async is the core, blocking is the convenience.** Every filesystem or
   network operation has an `async` form. `install_blocking` is a thin wrapper
   for callers without an async runtime.
6. **Stable surface.** The types and functions in this document are the public
   API. Anything else in the crate is ported npm code and may change with the
   port.

## Public crate

Add the crate as a path or git dependency:

```toml
[dependencies]
nth = { path = "../Nthsrc/nth" }
```

There is no feature flag to turn the CLI off: the binary and the library are
the same package, and the library has no JavaScript dependency.

## Types

### `Nth`

The project handle.

```rust
impl Nth {
    pub fn new(dir: impl Into<PathBuf>) -> Nth;
    pub fn with_pacote_options(self, options: PacoteOpts) -> Nth;
    pub fn dir(&self) -> &Path;
    pub fn version(&self) -> &'static str;                     // nth version (0.3.0)
    pub async fn install(&self, request: &InstallRequest) -> Result<InstallReport, ApiError>;
    pub fn install_blocking(&self, request: &InstallRequest) -> Result<InstallReport, ApiError>;
    pub async fn uninstall(&self, request: &UninstallRequest) -> Result<InstallReport, ApiError>;
    pub fn uninstall_blocking(&self, request: &UninstallRequest) -> Result<InstallReport, ApiError>;
}
```

- `new` defaults: public npm registry, cache in `<dir>/.nth-cache`. The CLI
  default cache is `$XDG_CACHE_HOME/nth` or `~/.cache/nth` (see README).
- `with_pacote_options` replaces cache, registry, proxy and auth settings.
  The request still controls `ignore_scripts` and `foreground_scripts`.
- `install` calls `reify` on the project tree. It creates `node_modules`,
  extracts changed packages, links bins, runs lifecycle scripts unless asked
  not to, and writes the lockfile.
- `install_blocking` must return `ApiError::Runtime` when it is called from
  inside an async runtime. Do not panic there.
- `uninstall` removes each name from every dependency type in `package.json`
  (unless `save` is false), from `package-lock.json`, and from
  `node_modules`. Empty `names` returns `ApiError::Spec`.
- `uninstall_blocking` has the same runtime rule as `install_blocking`.

### `InstallRequest`

One install pass. `Default` matches `npm install` in a project.

| Field | npm option | Default |
| --- | --- | --- |
| `specs` | positional package specs | empty |
| `save` | `--save` / `--no-save` | `true` |
| `save_exact` | `--save-exact` | `false` |
| `save_prefix` | `--save-prefix` | `"^"` |
| `dry_run` | `--dry-run` | `false` |
| `package_lock_only` | `--package-lock-only` | `false` |
| `ignore_scripts` | `--ignore-scripts` | `false` |
| `foreground_scripts` | `--foreground-scripts` | `false` |
| `bin_links` | `--bin-links` | `true` |
| `save_lockfile` | `--package-lock` | `true` |
| `lockfile_version` | `--lockfile-version` | `3` |

Helper: `InstallRequest::add(["chalk"])` sets specs and leaves the rest at the
default.

### `UninstallRequest`

One uninstall pass. `Default` matches `npm uninstall` in a project.

| Field | npm option | Default |
| --- | --- | --- |
| `names` | positional package names | empty |
| `save` | `--save` / `--no-save` | `true` |
| `dry_run` | `--dry-run` | `false` |
| `package_lock_only` | `--package-lock-only` | `false` |
| `ignore_scripts` | `--ignore-scripts` | `false` |
| `foreground_scripts` | `--foreground-scripts` | `false` |
| `bin_links` | `--bin-links` | `true` |
| `save_lockfile` | `--package-lock` | `true` |
| `lockfile_version` | `--lockfile-version` | `3` |

Helper: `UninstallRequest::remove(["chalk"])` sets names and leaves the rest
at the default.

### `InstallReport`

```rust
pub struct InstallReport {
    pub added: usize,
    pub removed: usize,
    pub changed: usize,
    pub changes: Vec<Change>,
}
```

`Change` has `action: ChangeAction` (`Add`, `Change`, `Remove`), `name`,
`from: Option<String>` and `to: Option<String>`.
`is_up_to_date()` is true when all three counters are zero.

### `ApiError`

```rust
pub enum ApiError {
    Spec(String),     // a package spec did not parse
    Fetch(String),    // a manifest, packument or tarball could not be read
    Install(String),  // the install pass failed
    Save(String),     // package.json could not be read or written
    Runtime(String),  // the blocking wrapper cannot run here
}
```

The `Display` text is the npm-shaped message the CLI prints. Variants are
stable; new variants may be added in a minor release.

## Behavior contract

| API action | npm equivalent |
| --- | --- |
| `install(&default)` | `npm install` |
| `install(&InstallRequest::add(["chalk"]))` | `npm install chalk` |
| `dry_run` | `npm install --dry-run` |
| `package_lock_only` | `npm install --package-lock-only` |
| `ignore_scripts` | `npm install --ignore-scripts` |
| `bin_links = false` | `npm install --no-bin-links` |
| `uninstall(&UninstallRequest::remove(["chalk"]))` | `npm uninstall chalk` / `npm rm chalk` |
| `uninstall` with `dry_run` | `npm uninstall chalk --dry-run` |
| `uninstall` with `save = false` | `npm uninstall chalk --no-save` |

Rules that must hold, because npm holds them:

- `install` with no specs uses `package.json` and `package-lock.json`, and
  falls back to resolving the ranges when the lockfile is absent or stale.
- New versions are saved with `save_prefix`, or exactly with `save_exact`.
  A `file:`, git or URL spec is saved verbatim.
- `dry_run` writes nothing: no `node_modules`, no lockfile, no `package.json`.
- `package_lock_only` writes the lockfile and leaves `node_modules` alone.
- The lockfile is `lockfileVersion` 3 by default. Versions 1 and 2 are written
  when asked. The root entry starts with `name`, then `version`.
- Directory `file:` specs install as a link plus a target entry, as npm does.
- Bin links land in `node_modules/.bin` with the executable bit set.
- A second install with no changes reports `up to date` (all counters zero).
- Removing a dependency from `package.json` and installing removes it.
- `uninstall` removes the name from `dependencies`, `devDependencies`,
  `optionalDependencies` and `peerDependencies`, deletes its lockfile entry
  and its `node_modules` directory, and keeps dependencies that others need.
- `uninstall` with no names is an error; the CLI prints the npm usage error.

## Run a package binary: `nth exec` and `ntx`

`ntx` is the `npx` wrapper: `ntx <cmd> [args...]` is `nth exec -- <cmd> [args...]`.
It is part of the CLI, not the library, because it starts another process.

Lookup order, like `libnpmexec`:

1. `<project>/node_modules/.bin/<cmd>`
2. a `bin` entry in the project `package.json`
3. the global bin directory
4. `--package`/`-p` specs, installed into `<cache>/_npx/<hash>`, then their bin

Flags: `-p <pkg>`, `-c <shell-cmd>` (`--call`), `--no-install` (never fetch,
fail if the bin is missing), `--yes` and `--no`. A package that is not
installed asks first, like npx. `--yes` installs without a prompt, `--no`
cancels, and a non-interactive process refuses unless `--yes` is set.

The command's exit code becomes the `ntx` exit code.

Not in the surface yet, and reported as unported when reached:
global installs and uninstalls, workspaces, audit, signature and attestation
verification, `update` requests, the hidden lockfile, patches and bundles.

## Examples

```rust
use nth::api::{InstallRequest, Nth};

# async fn example() -> Result<(), nth::api::ApiError> {
let nth = Nth::new("/path/to/project");
let report = nth
    .install(&InstallRequest::add(["chalk@4.1.2"]))
    .await?;
println!("added {} packages", report.added);
# Ok(())
# }
```

Blocking, for a non-async caller:

```rust
use nth::api::{InstallRequest, Nth};

let nth = Nth::new("/path/to/project");
let report = nth.install_blocking(&InstallRequest::default())?;
assert!(report.is_up_to_date() || report.added > 0);
# Ok::<(), nth::api::ApiError>(())
```

## Test contract

The port must be tested against the behavior npm does. Every test in the
workspace must pass (green).

Commands:

```sh
cd Nthsrc
cargo build -p nth
cargo test --workspace --offline
```

Test rules:

1. **Unit tests** live next to the ported module and test that module's npm
   behavior (lockfile shapes, spec saving, bin links, placement, ...).
2. **API and CLI tests** live in `nth/tests/`. They are hermetic: local
   directories, tarballs and shell scripts, no registry. `api.rs` covers the
   library, `exec.rs` runs `ntx` and `nth exec` as real processes, and
   `commands.rs` covers the command list, aliases and the ported set.
3. **Parity tests** run real npm and compare its output with the port: lockfile
   version, root entry, dependency keys, package versions. The npm CLI from
   `NTH_NPM_CLI_DIR` (or `../cli-latest/cli-latest`) is tried first, then the
   npm on `PATH`. A parity test may skip only when no npm CLI can run here.
   It must never skip because the output differs.
4. **A red test is a bug.** Fix the port. Do not weaken an assertion, delete a
   test, mark it ignored, or add a retry to make the run green.
5. Every new public behavior in this document gets an API test in the same
   change.

## Work order for the next agent

- [x] Split the CLI into `nth` library + thin binary.
- [x] Add `nth::api` with `Nth`, `InstallRequest`, `InstallReport`, `ApiError`.
- [x] Move `install` behavior out of the CLI into the API; the CLI calls it.
- [x] Add `nth/tests/api.rs` with directory, dry-run, lockfile-only,
      up-to-date and npm parity tests (lockfile version, root entry,
      dependency specs, resolved path and integrity hash).
- [x] Update the README with the embedding example and this document.
- [x] Add `exec`/`ntx` with tests for local bins, project bins, `-c`, `-p`
      and `--no-install`, plus a command-list test over all 68 npm commands.
- [x] Add `uninstall`/`rm`: remove names from `package.json`, the lockfile
      and `node_modules`, with API and CLI tests.
- [ ] Next: `update` requests, global installs and uninstalls, workspaces,
      hidden lockfile, audit. Each one starts by writing the npm behavior
      test, then the port, then keeps the suite green.
