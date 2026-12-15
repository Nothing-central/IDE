# Contributing to nth

Thank you for helping the port. Read `README.md` for the layout and `api.md`
for the embeddable API contract.

## Rules

- One npm JavaScript file maps to one Rust file. Put the source path in the
  file header and mark every gap with `FLAG`.
- npm names the behavior. When a port and npm disagree, npm is right.
- Do not add a JavaScript runtime, a Node.js dependency or a subprocess that
  runs JavaScript. This project is a pure Rust package manager.
- Use a real Rust crate only when npm's dependency has no port, such as
  `reqwest`, `tar` and `flate2`.

## Before you send a change

```sh
cd Nthsrc
cargo build -p nth
cargo test --workspace --offline
```

Every test must pass. Do not disable, weaken or ignore a test to get a green
run. If a test needs the npm sources for a parity check, it skips itself when
`NTH_NPM_CLI_DIR` (or `../cli-latest/cli-latest`) and Node are missing; that is
the only allowed skip.

## Commit messages

One short sentence that says why the change exists. Keep unrelated changes in
separate commits.
