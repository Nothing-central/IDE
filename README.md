# Nothing Suite IDE

Nothing IDE (`nth-ide`) is a Rust desktop IDE for web, Rust and Android
projects. It embeds a slim `nth` package manager (no JavaScript runtime
needed for installs) and uses the installed `git` CLI for version control.

## Project layout

- `ide/` — the desktop application crate (`nth-ide`), templates, tests
- `Nthsrc/` — the `nth` package manager and its `libnth*` crates
- `cli-latest/` — npm CLI source supplied as a reference (read-only)
- `docs/` — `RELEASING.md`
- `scripts/` — packaging scripts (`package-linux.sh`, `package-windows.ps1`)
- `nothing-pm-main/`, `vscode/` — older material, not part of the IDE build

## Build

```sh
cargo build --manifest-path ide/Cargo.toml --release --locked
./ide/target/release/nth-ide --self-test
cargo build --manifest-path Nthsrc/Cargo.toml --release
```

See `ide/README.md` for features, settings and tests.
See `ide/NTH_INTEGRATION.md` for how `nth` is embedded, `ide/TEST_REPORT.md`
for earlier test results, `ide/MANUAL_TEST.md` for the click-through test
plan, and `docs/RELEASING.md` for how releases are built.

## Android devices

Android device discovery, logcat, and deployment use the installed Android
Debug Bridge (`adb`). The IDE does not create, launch, or manage emulators.
