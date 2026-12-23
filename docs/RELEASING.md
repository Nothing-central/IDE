# Releasing Nothing IDE (`nth-ide`)

The IDE is released from this repository as `nth-ide`. Releases are built by
GitHub Actions in `.github/workflows/release.yml` and are always created as a
**draft pre-release**. Nothing is published until a maintainer opens the draft
on GitHub and presses **Publish release**.

## Version

The version comes from `ide/Cargo.toml` (`[package] version`). Tags use the
form `v<version>`, for example `v0.1.0-rc.1` for version `0.1.0-rc.1`.

## How a release happens

1. Make sure `main` (or the release branch) is green in CI.
2. Create and push an annotated tag on the commit you want to release:

   ```sh
   git tag -a v0.1.0-rc.1 -m "Nothing IDE v0.1.0-rc.1"
   git push origin v0.1.0-rc.1
   ```

3. The `Release` workflow runs on the tag:
   - `ubuntu-22.04`: builds the Linux release (older glibc gives wider
     compatibility), runs `--self-test`, runs the IDE and `nth` test suites,
     and packages `nth-ide-<ver>-linux-x86_64.tar.gz` with
     `scripts/package-linux.sh`.
   - `windows-latest` (MSVC): builds the Windows release, runs `--self-test`,
     runs the test suites, and packages
     `nth-ide-<ver>-windows-x86_64.zip` with `scripts/package-windows.ps1`.
   - The `release` job downloads both artifacts and runs
     `gh release create <tag> --draft --prerelease --generate-notes`, with the
     tarball, the zip and the `SHA256SUMS*` files attached.

4. Open the draft release on GitHub, check the generated notes and the
   attached files, and press **Publish release** only when you are satisfied.
   To discard it, delete the draft and the tag.

The workflow has minimal permissions: the build jobs only read the repository
(`contents: read`), and only the `release` job gets `contents: write`. The only
credential used is the automatic `GITHUB_TOKEN` (`github.token`). No npm or
cargo registry tokens are used, and the IDE never runs `npm publish` or
`cargo publish`.

## Testing the workflow with `workflow_dispatch`

You can run the same build and packaging steps without creating a release:

1. Open **Actions → Release → Run workflow** and pick a branch.
2. The `build` jobs run for Linux and Windows, including `--self-test`, the
   tests, and packaging. The packaged archives are uploaded as workflow
   artifacts (`nth-ide-linux-x86_64`, `nth-ide-windows-x86_64`).
3. The `release` job is skipped because the run is not on a `v*` tag. Manual
   runs never create a release.

## What is inside the packages

Linux tarball `nth-ide-<ver>-linux-x86_64.tar.gz`:

- `nth-ide` (the release binary)
- `README.md`
- `LICENSE-nth` (`Nthsrc/LICENSE`, the license of the embedded `nth` project;
  the top-level project license is not changed by the release process)
- `THIRD_PARTY_NOTICES.md` (`Nthsrc/THIRD_PARTY_NOTICES.md`)
- `licenses/` (verbatim texts from `Nthsrc/licenses/`)
- `nth-ide.desktop`

Windows zip `nth-ide-<ver>-windows-x86_64.zip`:

- `nth-ide.exe`
- `README.md`
- `LICENSE-nth`
- `THIRD_PARTY_NOTICES.md`
- `licenses/`

Each platform also writes `SHA256SUMS.linux` / `SHA256SUMS.windows`. Verify a
download with `sha256sum -c SHA256SUMS.linux` on Linux, or compare the hash
with `Get-FileHash <zip> -Algorithm SHA256` on Windows.

## Local Linux build and package

```sh
cargo build --manifest-path ide/Cargo.toml --release --locked
./ide/target/release/nth-ide --version
./ide/target/release/nth-ide --self-test
scripts/package-linux.sh
tar -tzf dist/nth-ide-*-linux-x86_64.tar.gz
(cd dist && sha256sum -c SHA256SUMS.linux)
```

`scripts/package-linux.sh` and `scripts/package-windows.ps1` are the same
scripts the workflow uses, so a local package matches a CI package.

## Known limits

- The Windows executable is not code-signed. SmartScreen will warn users on
  first launch until the project gets a code-signing certificate.
- macOS is not covered. There is no macOS job, package, or `.app` bundle.
- CI runs on GitHub-hosted runners only. The Ubuntu 22.04 job is the reference
  Linux build (glibc from Ubuntu 22.04); newer distributions work, older ones
  are not tested.
- Local Windows builds and runtime behavior cannot be verified on Linux. The
  Windows job runs `--self-test` on `windows-latest` to check the non-GUI code
  paths (git lookup, embedded `nth` install, template rendering, settings).
- The release workflow does not sign tags or artifacts and does not publish to
  any package registry.
