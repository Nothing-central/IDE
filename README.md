# Nothing Suite IDE

Rust desktop IDE workspace for the Nothing Suite. The current repository also
contains the `nth` Rust package manager and the supplied npm CLI source tree.

## Android devices

Android device discovery, logcat, and deployment use the installed Android
Debug Bridge (`adb`). IDE ide does not create, launch, or manage emulators.

## Project layout

- `ide/` — desktop application crate and UI modules
- `nothing-pm-main/nothing-pm-main/` — `nth` source and its Rust build
- `cli-latest/cli-latest/` — npm CLI source supplied as a reference
- `tools/python/` — location for a locally downloaded Python package manager

## Build

```sh
cargo check --manifest-path ide/Cargo.toml
cargo build --manifest-path nothing-pm-main/nothing-pm-main/Cargo.toml --release
```

See `tools/python/README.md` for the recommended Python package manager.

See `ide/NTH_INTEGRATION.md` for how the `nth` package manager is embedded in
the IDE and what is working and not. See `ide/TEST_REPORT.md` for the Next.js,
ESLint, and preview test results.
