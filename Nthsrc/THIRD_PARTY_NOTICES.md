# Third-party notices

`nth` is an independent Rust implementation that mirrors npm behavior. It is
not affiliated with npm, Inc., and it does not present itself as npm or use the
npm name or logo as its own branding.

Each `libnth*` crate is a Rust port of an npm CLI package (or of a package it
depends on). The table below lists the upstream project, the license stated by
that project, and the copyright line found in its license file or
`package.json`. Upstream license texts that were found are copied verbatim
under [`licenses/`](licenses/). The top-level [`LICENSE`](LICENSE) of this
repository is unchanged.

Versions come from the mirrored npm CLI tree (`cli-latest/cli-latest`,
npm 12.2.3).

| nth crate | Upstream package / project | Upstream license | Upstream copyright line | License text |
| --- | --- | --- | --- | --- |
| `nth` | npm CLI 12.2.3 | Artistic-2.0 (`package.json`) | `Copyright (c) npm, Inc. and Contributors` | `licenses/npm-cli/LICENSE` (Artistic License 2.0) |
| `libnthabbrev` | abbrev 5.0.0 | ISC (`package.json`); LICENSE text offers ISC or MIT | `Copyright (c) Isaac Z. Schlueter and Contributors` (ISC part); `Copyright Isaac Z. Schlueter and Contributors` (MIT part) | `licenses/abbrev/LICENSE` |
| `libnthaccess` | libnpmaccess 11.0.0 | ISC | `Copyright npm, Inc` | `licenses/libnpmaccess/LICENSE` |
| `libntharborist` | @npmcli/arborist 10.0.5 | ISC | `Copyright npm, Inc.` | `licenses/npmcli__arborist/LICENSE.md` |
| `libntharborist` (also ports `bin-links.rs`) | bin-links 7.0.1 | ISC | `Copyright (c) npm, Inc.` | `licenses/bin-links/LICENSE` |
| `libnthbundled` | npm-bundled 6.0.0 | ISC | `Copyright (c) npm, Inc. and Contributors` | `licenses/npm-bundled/LICENSE` |
| `libnthcacache` | cacache 21.0.1 | ISC | `Copyright (c) npm, Inc.` | `licenses/cacache/LICENSE.md` |
| `libnthchalk` | chalk 5.6.2 | MIT | `Copyright (c) Sindre Sorhus <sindresorhus@gmail.com> (https://sindresorhus.com)` | `licenses/chalk/license` |
| `libnthconfig` | @npmcli/config 11.2.1 | ISC | `Copyright (c) npm, Inc.` | `licenses/npmcli__config/LICENSE` |
| `libnthconfig` (also ports `nopt.rs`) | nopt 10.0.1 | ISC | `Copyright (c) Isaac Z. Schlueter and Contributors` | `licenses/nopt/LICENSE` |
| `libnthconfig` (also ports `ini.rs`) | ini 7.0.0 | ISC | `Copyright (c) Isaac Z. Schlueter and Contributors` | `licenses/ini/LICENSE` |
| `libnthfetch` | npm-registry-fetch 20.0.1 | ISC | `Copyright npm, Inc.` | `licenses/npm-registry-fetch/LICENSE.md` |
| `libnthfetch` (stand-in reference) | make-fetch-happen 16.0.1 | ISC | `Copyright 2017-2022 (c) npm, Inc.` | `licenses/make-fetch-happen/LICENSE` |
| `libnthgit` | @npmcli/git 8.0.0 | ISC | `Copyright (c) npm, Inc.` | `licenses/npmcli__git/LICENSE` |
| `libnthhostedgit` | hosted-git-info 10.1.1 | ISC | `Copyright (c) 2015, Rebecca Turner` | `licenses/hosted-git-info/LICENSE` |
| `libnthignorewalk` | ignore-walk 9.0.0 | ISC | `Copyright (c) Isaac Z. Schlueter and Contributors` | `licenses/ignore-walk/LICENSE` |
| `libnthignorewalk` (minimatch subset) | minimatch 10.2.5 | BlueOak-1.0.0 | `Isaac Z. Schlueter` (`package.json` author; Blue Oak text has no separate copyright line) | `licenses/minimatch/LICENSE.md` |
| `libnthinstallchecks` | npm-install-checks 9.0.0 | BSD-2-Clause | `Copyright (c) Robert Kowalski and Isaac Z. Schlueter ("Authors")` | `licenses/npm-install-checks/LICENSE` |
| `libnthinstalledcontents` | @npmcli/installed-package-contents 5.0.0 | ISC | `Copyright (c) npm, Inc.` | `licenses/npmcli__installed-package-contents/LICENSE` |
| `libnthnpkgarg` | npm-package-arg 14.0.0 | ISC | `Copyright (c) npm, Inc.` | `licenses/npm-package-arg/LICENSE` |
| `libnthorg` | libnpmorg 9.0.0 | ISC | `Copyright npm, Inc` | `licenses/libnpmorg/LICENSE` |
| `libnthpack` | libnpmpack 10.0.5 | ISC | `Copyright npm, Inc` | `licenses/libnpmpack/LICENSE` |
| `libnthpackagejson` | @npmcli/package-json 8.0.0 | ISC | `Copyright GitHub Inc.` | `licenses/npmcli__package-json/LICENSE` |
| `libnthpackagejson` (`normalize_data.rs`, subset) | normalize-package-data | Undetermined | Undetermined | Not found in `cli-latest/cli-latest`; no license text copied |
| `libnthpacklist` | npm-packlist 11.3.0 | ISC | `Copyright (c) Isaac Z. Schlueter and Contributors` | `licenses/npm-packlist/LICENSE` |
| `libnthpacote` | pacote 22.0.1 | ISC | `Copyright (c) Isaac Z. Schlueter, Kat Marchán, npm, Inc., and Contributors` | `licenses/pacote/LICENSE` |
| `libnthpickmanifest` | npm-pick-manifest 12.0.0 | ISC | `Copyright (c) npm, Inc.` | `licenses/npm-pick-manifest/LICENSE.md` |
| `libnthpickmanifest`, `libnthpublish` (helper) | npm-normalize-package-bin 6.0.0 | ISC | `Copyright (c) npm, Inc.` | `licenses/npm-normalize-package-bin/LICENSE` |
| `libnthproclog` | proc-log 7.0.0 | ISC | `Copyright (c) GitHub, Inc.` | `licenses/proc-log/LICENSE` |
| `libnthpublish` | libnpmpublish 12.0.1 | ISC | `Copyright npm, Inc` | `licenses/libnpmpublish/LICENSE` |
| `libnthredact` | @npmcli/redact 5.0.0 | ISC in `package.json`; LICENSE file says MIT | `Copyright (c) 2024 npm` (LICENSE file) | `licenses/npmcli__redact/LICENSE` (MIT text from the package) |
| `libnthrunscript` | @npmcli/run-script 11.0.0 | ISC | `Copyright (c) npm, Inc.` | `licenses/npmcli__run-script/LICENSE` |
| `libnthsearch` | libnpmsearch 10.0.0 | ISC | `Copyright npm, Inc` | `licenses/libnpmsearch/LICENSE` |
| `libnthsemver` | semver 7.8.6 | ISC | `Copyright (c) Isaac Z. Schlueter and Contributors` | `libnthsemver/LICENSE` (already in the crate) and `licenses/semver/LICENSE` |
| `libnthssri` | ssri 14.0.0 | ISC | `Copyright 2021 (c) npm, Inc.` | `licenses/ssri/LICENSE.md` |
| `libnthtar` | Not a port of node-tar; built on Rust `tar` and `flate2`. node-tar 7.5.22 is kept as a behavior reference | BlueOak-1.0.0 (node-tar); Rust `tar`/`flate2` not vendored here | `Isaac Z. Schlueter` (node-tar `package.json` author; Blue Oak text has no separate copyright line) | `licenses/tar/LICENSE.md` (node-tar reference; Rust crate licenses undetermined in this report) |
| `libnthteam` | libnpmteam 9.0.0 | ISC | `Copyright npm, Inc` | `licenses/libnpmteam/LICENSE` |
| `libnthvalidatename` | validate-npm-package-name 8.0.0 | ISC | `Copyright (c) 2015, npm, Inc` | `licenses/validate-npm-package-name/LICENSE` |
| `libnthversion` | libnpmversion 9.0.0 | ISC (`package.json` only) | Undetermined (no LICENSE file; `package.json` author is `GitHub Inc.`) | No license text found |

## Notes and undetermined licenses

- **`libnpmversion` (`libnthversion`)**: `package.json` declares `ISC` and
  `author: "GitHub Inc."`, but the workspace has no LICENSE file. The license
  text and the exact copyright line are undetermined.
- **`normalize-package-data` (`libnthpackagejson/src/normalize_data.rs`)**: the
  upstream package is not present in `cli-latest/cli-latest`; license and
  copyright are undetermined.
- **`@npmcli/redact` (`libnthredact`)**: `package.json` says `ISC`, while the
  package LICENSE file contains the MIT license (`Copyright (c) 2024 npm`).
  The found text is copied as `licenses/npmcli__redact/LICENSE`.
- **`libnthtar`**: the crate is not a line-by-line port. It is built on the
  Rust `tar` and `flate2` crates. The license of node-tar (BlueOak-1.0.0) was
  found and copied for reference; the licenses of the Rust `tar` and `flate2`
  crates are not vendored in this repository.
- **`libnthfetch`**: `make-fetch-happen` is replaced by `reqwest`; its license
  is listed because the crate header names it as the stand-in reference.
- **`libnthinstallchecks`**: `node_version.rs` (Node.js version detection and
  its cache) is nth-specific code, not part of npm-install-checks.
- **`nth`**: npm CLI itself is Artistic-2.0. The notice section of the npm CLI
  `LICENSE` also lists Node.js and npm logo/typeface notices; they are kept in
  `licenses/npm-cli/LICENSE` so the full text stays verbatim.
