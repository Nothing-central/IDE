# nth Performance Experiments

## Baseline

Copied from [`results/2026-12-19_130444.txt`](results/2026-12-19_130444.txt).

- Package set: `next react react-dom`
- Tools: nth 12.2.3, npm 10.9.8, bun 1.4.3
- Runs: 3 measured runs after 1 discarded warm-up; all runs valid
- Median wall-clock time in seconds:

| Tool | COLD | WARM | LOCKED | Top-level entries |
|---|---:|---:|---:|---:|
| nth | 59.372874 | 4.647979 | 4.823087 | 21 |
| npm | 52.624518 | 32.771463 | 32.344080 | 22 |
| bun | 33.141678 | 0.289536 | 0.227466 | 19 |

Baseline nth COLD `NTH_TIMING`: metadata 28.483s, download sum 90.953s,
extract sum 8.057s, 67 registry requests, 26 tarballs / 95.44 MiB downloaded,
and peak 15 in-flight downloads. The full raw baseline is preserved in the
linked results file; do not re-measure it.

## Experiments

Experiment statuses and results are recorded by phase below.

## Phase 0

Status: complete.

- Network floor: `next-16.5.3.tgz` downloaded 45,597,980 bytes in 25.761s
  (1,770,040 bytes/s, about 1.69 MiB/s; HTTP 200). This exceeds the
  approximately 1 MiB/s skip threshold.
- Package comparison: isolated installs of `next@16.5.3`, `react@19.3.1`,
  and `react-dom@19.3.1` produced 21 nth and 19 bun `node_modules` top-level
  entries. The only name differences were nth's root `@emnapi` directory
  (containing `runtime`) and root `tslib@2.9.1`; bun had neither at the root.
  These are top-level layout differences, not proof of a missing transitive
  package. Installs were sequential in one comparison run; nth reported 26
  packages added in 132s, bun 27 packages installed in 86.21s.
- Metadata concurrency: nth manifest resolution uses `buffer_unordered(15)`
  in `libntharborist/src/build_ideal_tree.rs`; reification also uses a limit
  of 15. Installed npm reports `maxsockets=15`, its HTTP request/socket cap.
  The limits match numerically but are applied at different layers.
- 21 vs 19 entries: nth matches npm (npm shows 22 including
  `.package-lock.json`); bun is the outlier. Not a bug, no change.
  npm parity is the rule.
- Network: 1.69 MiB/s tonight, slower than the baseline night. Cold results
  are network-dominated.

## Phase 2 experiment 1

Status: reverted.

Hypothesis: an extracted package store rooted inside the isolated HOME,
populated atomically after tarball sha512 verification, plus hardlinks for
non-script packages and plain copies for script packages or hardlink failures,
will substantially reduce repeated WARM and LOCKED extraction/link time while
preserving cold sha512 verification and lockfile parity.

Result: unit store tests passed and `parity_lockfile_matches_npm` passed, but
the interleaved WARM/LOCKED target was missed. In three WARM runs, nth measured
0.752467s, 0.763714s, and 0.670950s (median 0.752467s); bun measured
0.280750s, 0.311015s, and 0.296846s (median 0.296846s). In three LOCKED runs,
nth measured 0.496412s, 0.576977s, and 0.629361s (median 0.576977s); bun
measured 0.295082s and 0.201947s in the two completed runs (no median claimed
for a partial third run). nth did not beat bun in WARM or LOCKED. Reverted.

## Phase 2 experiment 1 (restored, kept): extracted store, prefetch, caches, HTTP client split

Status: kept, committed by the human as WIP commit `9c81f0c` and verified in
the verification pass below.

Hypothesis: WARM and LOCKED re-untar all packages on every run. An extracted
store under the isolated HOME, populated atomically after sha512 verification
and keyed by tarball integrity plus extraction options, lets WARM/LOCKED place
files without downloading or untarring. File placement links read-only store
files for script-less packages (see hardlink note) and copies script packages.

Included changes in `9c81f0c`:
- Extracted package store (`libnthpacote/src/store.rs`) with marker
  `.nth-store-ok`, NUL-separated `.nth-store-files`, atomic rename publish,
  batch parallel placement (`place_many`).
- Background tarball download + store extraction during resolution
  (`prefetch.rs`, `warm_manifest`), platform check before scheduling.
- Packument singleflight and in-memory `Arc<Value>` caches; manifest memory
  cache; packument parse/put moved to `spawn_blocking`.
- Ideal-tree disk cache for WARM runs without a lockfile (key and freshness
  listed in the cache audit below).
- HTTP client split for tarball vs metadata requests, HTTP/2 adaptive window.
- `flate2` backend switched to `zlib-rs`; optional peers skipped in
  `warm_dependencies`.
- `libnthconfig` release `opt-level` 0 -> 1 (kept after startup measurement).

## Verification and hygiene pass (2026-12-21)

Status: complete. New changes for this pass are in the verification commit
(following `9c81f0c`).

### A. Tests and dependencies

- `cd Nthsrc && cargo test --workspace --offline`: PASS, including
  `parity_lockfile_matches_npm` and `parity_save_dev_matches_npm`
  (`libnthpack` parity 1 passed; `libnthpacote` 13 passed; `libntharborist`
  12 passed; all workspace tests green).
- Dependency/feature diff against `29fe1fb`:
  - `libntharborist/Cargo.toml`: tokio features `fs` -> `fs, rt, sync`
    (for `tokio::sync::Semaphore` used by metadata warm-up limiting).
  - `libnthpacote/Cargo.toml`: path dep `libnthinstallchecks` (platform check
    for prefetch), `libc = "0.2"` (for `copy_file_range` placement), tokio
    features `process, rt` -> `process, rt, sync`.
  - `libnthtar/Cargo.toml` and `libnthfetch/Cargo.toml`: `flate2` with
    `default-features = false, features = ["zlib-rs"]` (replaces the default
    `miniz_oxide`/`adler2`/`crc32fast` chain with `zlib-rs`; lockfile removes
    `adler2`, `crc32fast`, `miniz_oxide`, `simd-adler32`). `zlib-rs` was
    already in `Cargo.lock`.
  - `Nthsrc/Cargo.toml`: `[profile.release.package.libnthconfig] opt-level`
    0 -> 1 (startup, see D).
  - No other new external crates were added.

### B. Invariants

1. Hardlink safety: script-less packages are hardlinked to store files whose
   write bits are cleared. An in-place edit (`writeFileSync`, `> file`) fails
   with `EACCES`/`PermissionDenied`; an atomic rename replaces only the
   `node_modules` path, leaving the store untouched. Unit tests
   `editing_node_modules_does_not_change_store_copy` and
   `script_packages_are_copied_and_edits_stay_local` assert this. Because
   read-only links break workflows that patch dependencies in place, placement
   now uses writable copies when the root project has `preinstall`/`install`/
   `postinstall` scripts, lists `patch-package` in dependencies, or when
   `NTH_STORE_COPY=1` is set (`store_copy` option, `place_from_store_opt`,
   `place_many(..., force_copy)`, test
   `forced_copy_keeps_store_untouched_and_is_writable`). Store files remain
   read-only in the default fast path; this protects the store only by file
   mode, not physically (a root user or chmod can change it).
2. Crash safety: `store::populate` writes to `_nth_store/tmp/<pid>-<seq>` and
   publishes by atomic rename only after marker + file list are written;
   incomplete temp dirs are never trusted (`incomplete_entries_and_temp_dirs_are_not_trusted`).
   Killing nth during population (SIGKILL while a temp extraction dir had
   partial files) left 2 published valid entries and 1 temp dir, 0 invalid
   published entries; rerun completed and matched the baseline tree hash
   (`cdf828c2...`, 10,932 files). Killing during placement initially exposed a
   real gap: a partially placed package could look installed on rerun. Fixed
   with `node_modules/.nth-install-in-progress`: written before any removal or
   placement and removed only after lockfile save; a rerun that finds the
   marker wipes and rebuilds `node_modules`. Retest: kill at 1 pending file
   during placement, rerun rc=0, 10,932 files, identical tree hash, store had
   26 valid entries and 0 invalid. Marker is absent after normal runs (entry
   count checks are unaffected).
3. Determinism: `NTH_META_CONCURRENCY=1` (controls both resolve-wave
   `buffer_unordered(15)` and warm-up semaphore 32; default unchanged) vs
   default, 5 runs each, fresh fake HOME per run, `--package-lock-only`, NEXT
   and BIG:
   - NEXT: 10/10 runs same sha256
     `3c55d46f24287d52cca6a0c4aab7a0890d6901a3682bd5de9a8b181ff0f7b103`
     (67 package entries). Default ~12.5-15.6s; conc=1 ~24.6-30.3s.
   - BIG: 10/10 runs same sha256
     `7169abb24309a841376248fa8d3d8c73cc0cc6fafaffd7937867eb55dc4e280c`
     (504 package entries). Default ~30.5-48.9s; conc=1 ~102-237s.
   - Byte-identical lockfiles across default and concurrency 1.
4. Real npm parity on BIG (reference check, fake HOME,
   `npm install --package-lock-only --no-audit --no-fund`, npm 10.9.8 on Node
   20.15.1): npm 529 `packages` entries / 528 name@version vs nth 504 entries
   / 503 name@version. Common 465 name@version entries match on resolved,
   integrity, dependencies, peerDependencies, optionalDependencies, bin,
   engines, os, cpu, funding; nth omits the `license` field in lockfile
   entries (465 field differences). All resolved-set differences come from
   one version choice: npm selected `vite@6.4.6` while nth selected
   `vite@8.4.4` for vitest's non-optional peer range
   `^6.4.0 || ^7.0.0 || ^8.0.0`. vite 6 uses `esbuild` + `rollup` and their
   platform packages (26 `@esbuild/*`, 26 `@rollup/*`, esbuild, rollup = 54
   names only in npm); vite 8 uses `rolldown` + `lightningcss` (+
   `@rolldown/*` 17, `lightningcss*` 12, `@oxc-project/types`,
   `napi-windows-process-start-time` = 32 names only in nth, plus
   `@rolldown/pluginutils` = 33 name@version differences). vite 8.4.4 declares
   `engines.node: ^20.19.0 || >=22.12.0`, which Node 20.15.1 does not satisfy;
   npm's range selection picked the older engine-compatible vite 6.4.6, while
   nth does not consult `engines.node` when resolving ranges (and warns/does
   not fail later). Direct pinned versions match npm.
5. `next build` + `next start` on a sample app installed by the final nth
   binary (store, prefetch and tree cache enabled, fresh fake HOME): build rc=0
   (33.9s earlier; final run rc=0 still), `next start -p 3123 -H 127.0.0.1`
   served HTML containing `nth sample ok`; read-only hardlinked
   `node_modules` worked. Top-level `node_modules` entries: 21; no
   `.nth-install-in-progress` marker left.
6. Prefetch audit (`NTH_PREFETCH_AUDIT=1`, fresh fake HOME, final binary):
   - NEXT: scheduled=26 completed=26 discarded=0 wasted_bytes=0.
   - BIG: scheduled=413 completed=413 discarded=2 wasted_bytes=1,246,574
     (~1.19 MiB out of ~114 MiB downloaded; about 1.0%).
   The 2 BIG discards are packages scheduled from warm manifests that did not
   end in the final tree (e.g. replaced/pruned optional platform/peer nodes).

### C. Ideal-tree cache audit

- Freshness window: `IDEAL_CACHE_TTL_SECS = 300` (5 minutes), checked from
  the cache file mtime. After 5 minutes it is a miss and the tree is resolved
  again. A cache hit does not refresh mtime (`used_ideal_cache` skips save).
  Reason: within 5 minutes a re-resolution can only differ if the registry
  published newer versions; npm's own metadata cache also serves stale data.
- Cache key (format version `v2`) includes: full `package.json` bytes (so
  deps/devDeps/optionalDependencies/peerDependencies and `overrides` are
  covered), ordered add/rm specs, save type, registry, `before`,
  `default_tag`, sorted resolution-affecting config values from
  `install.rs` (`before`, `tag`, `omit`, `include`, `os`, `cpu`, `libc`,
  `legacy-peer-deps`, `strict-peer-deps`, `install-strategy`,
  `prefer-dedupe`, `force`, `min-release-age`, `min-release-age-exclude`,
  `workspace`, `workspaces`, `include-workspace-root`), nth version string
  (`nth <crate version> (npm 12.2.3)`), libntharborist crate version,
  `std::env::consts` OS/ARCH/FAMILY/target_env and platform
  os/cpu/libc values. File/git/url specs disable the cache.
- Off switch: `NTH_NO_TREE_CACHE=1` skips both load and save. Unit tests
  `cache_key_changes_with_manifest_registry_flags_version_and_platform` and
  `changed_manifest_registry_or_flag_misses_and_switch_disables_cache` prove
  that a changed package.json, registry, resolution flag, tag, before, add/rm,
  save type or nth version is a miss, and that the switch disables load/save.
- Difference from npm without a lockfile: npm re-resolves from the registry
  (subject to its HTTP metadata cache and `prefer-offline`/`prefer-online`);
  nth may reuse a previously resolved tree for up to 5 minutes, skipping all
  registry metadata requests, so a newly published version within the window
  is not picked up until a lockfile exists or the window expires. With
  `NTH_NO_TREE_CACHE=1` nth behaves like a normal fresh resolution.
- WARM with vs without cache (fresh fake HOME, one COLD prep, 3 WARM samples;
  no-cache forces full metadata re-resolution):
  | Project | With cache (median / min / max) | Without cache (`NTH_NO_TREE_CACHE=1`) |
  |---|---|---:|
  | NEXT | 0.293476s / 0.277315s / 0.343634s (5 samples) | 0.318330s (1 sample, rc=0) |
  | BIG | 0.740892s / 0.712399s / 0.808495s (5 samples) | 10.525076s (1 sample, rc=0) |

  With-cache samples are the interleaved benchmark WARM runs above. The
  no-cache runs used the same fake HOME with a populated store and HTTP cache
  (NEXT after one COLD prep; BIG after a prep retry that hit the metadata HTTP
  cache, 13.19s; an earlier prep attempt failed once with a transient
  `error decoding response body` network error). NEXT still resolves in
  0.318s because its 67 packages come from the warm metadata HTTP cache;
  BIG spends 10.53s re-resolving 504 packages in-process and placing files,
  about 14x its with-cache time but still without registry network waits.

### D. Startup cost

- `nth --version` 20 runs, clean env, empty cwd, idle machine:
  - `libnthconfig` opt-level 0 (pre-change baseline build): median 49.76 ms
    (min 40.75, max 62.54) clean env; inherited env median 51.63 ms.
  - opt-level 1 (WIP build): median 35.21 ms (min 29.25, max 43.30) clean
    env; inherited 35.25 ms. Improvement ~14.5 ms > spread; kept.
  - After verification/startup optimizations: idle median 29.81 ms
    (min 27.42, max 40.00).
- Startup breakdown (`NTH_STARTUP_TRACE=1`, idle): process init ~0.06 ms,
  tokio multi-thread runtime ~2.2-3.4 ms, definitions+options ~2.0-2.6 ms,
  config load ~5.0-6.0 ms (of which `load_cli` ~3.1-3.5 ms and
  `load_defaults` ~1.0-1.7 ms), remainder in CLI/load/exit.
- What runs: `definitions()` builds the 191-entry table (all large description
  strings and derived descriptions) and `load_cli` built `abbrev()` maps over
  all 191 option names and all shorthands on every invocation. Changes:
  `definitions()` now recomputes derived descriptions only for the 10
  runtime-default definitions (saved ~1 ms); `nopt::parse` builds abbreviation
  maps lazily: exact option names (not a prefix of another option) and exact
  shorthands resolve without building the full ~1100-entry map, so ordinary
  commands like `nth install` skip it; the map is still built for abbreviated
  or unknown options (preserving `abbrev` semantics). `ConfigOptions` in
  `Npm::new` is constructed directly instead of via a discarded
  `..Default::default()` value. Definitions table itself is still built at
  startup (lazy recompute/static cache only); further startup work is to make
  the generated table static data.
- All startup trace code is gated by `NTH_STARTUP_TRACE=1`.

## E. Fair re-measurement (2026-12-21)

BIG `scripts/bench/projects/big/package.json` frozen as-is (21 pinned deps).
Machine idle (no cargo/rustc during runs); fake HOME per tool per round; tools
interleaved (nth then bun) in every round; 1 discarded warm-up + 5 measured
runs for COLD/WARM/LOCKED; exit codes and top-level entry counts recorded.
Network check before COLD: `next-16.5.3.tgz` 45,597,980 bytes in 13.78s =
3,309,307 B/s (3.16 MiB/s; HTTP 200), above the 1 MiB/s floor.
Scripts: neither the installed NEXT set (26 packages) nor the BIG set (416
packages, recursive scan) contains any package with `preinstall`, `install` or
`postinstall`; nth/npm would run them and bun skips scripts by default, but no
script ran for either tool on these two sets.

NEXT (next react react-dom), results `results/2026-12-21_final_next.txt`:
| tool | mode | median(s) | min(s) | max(s) | valid | nm_entries |
|---|---|---:|---:|---:|---:|---:|
| nth | COLD | 39.913148 | 36.038282 | 56.161404 | 5/5 | 21 |
| bun | COLD | 40.114679 | 35.277945 | 49.140909 | 5/5 | 19 |
| nth | WARM | 0.293476 | 0.277315 | 0.343634 | 5/5 | 21 |
| bun | WARM | 0.372203 | 0.349530 | 0.394514 | 5/5 | 19 |
| nth | LOCKED | 0.271612 | 0.247759 | 0.315039 | 5/5 | 21 |
| bun | LOCKED | 0.286563 | 0.251084 | 0.298537 | 5/5 | 19 |

All exit codes 0; no INVALID runs; no `.nth-*` marker left.

BIG, results `results/2026-12-21_final_big.txt`:
| tool | mode | median(s) | min(s) | max(s) | valid | nm_entries |
|---|---|---:|---:|---:|---:|---:|
| nth | COLD | 77.383562 | 64.464164 | 93.000089 | 5/5 | 327 |
| bun | COLD | 90.006675 | 80.305624 | 154.096851 | 5/5 | 327 |
| nth | WARM | 0.740892 | 0.712399 | 0.808495 | 5/5 | 327 |
| bun | WARM | 0.942826 | 0.904509 | 0.987822 | 5/5 | 327 |
| nth | LOCKED | 0.782697 | 0.728359 | 0.805127 | 5/5 | 327 |
| bun | LOCKED | 0.710962 | 0.651346 | 0.713667 | 5/5 | 327 |

All exit codes 0; no INVALID runs. COLD was affected by a slow network
period (bun max 154.1s, nth max 93.0s); big COLD spreads are wide.

Bandwidth floor (parallel curl, 16 workers, exact lockfile tarballs):
- NEXT: 66 lockfile tarballs, 16 parallel curl workers, `--max-time 60`:
  57 ok, 9 timed out, wall 82.192s, 170,388,005 bytes (~162.5 MiB).
- BIG: 498 lockfile tarballs, 16 parallel curl workers, `--max-time 60`:
  484 ok, 14 timed out, wall 215.525s, 410,615,679 bytes (~391.6 MiB).
- The network was slow/degraded during this measurement (throughput fell
  below 2 MiB/s; timeouts at 60s). The lockfile tarballs include optional
  platform packages for other OS/CPU (66 URLs for NEXT vs 26 tarballs
  actually installed), so these numbers are an upper-bound parallel-download
  reference, not the exact installed subset. Treat them as a floor estimate
  only.

bun alone 5 times on NEXT WARM (one COLD cache prep in a fresh fake HOME,
then 5 WARM samples removing node_modules/lockfile and resetting package.json):
COLD prep rc=0 in 55.130s. WARM samples: 0.316403s, 0.316935s,
0.316376s, 0.267320s, 0.316319s; median 0.316376s, min 0.267320s, max
0.316935s; all rc=0 and 19 top-level entries. Drift explanation: bun WARM
is sensitive to machine/disk state; the interleaved run gave a median 0.372s
and this solo run 0.316s, while the old baseline was 0.290s. The 0.47s value
was one noisy run under load, not a persistent bun regression; observed bun
WARM range is about 0.27-0.39s and nth WARM wins both interleaved and solo
measurements of bun.

Scripts caveat: bun skips lifecycle scripts by default unless
`trustedDependencies`; nth and npm run them by default. The BIG lockfile
marks `fsevents@2.3.3` with `hasInstallScript: true` (script `install`:
`node-gyp rebuild`, `os: ["darwin"]`). It is a macOS-only optional package;
the lockfile includes it for platform metadata. No install script ran on
Linux in these measurements (fsevents is not usable on Linux). The earlier
recursive node_modules scan reported one package with an install script but
failed to print its name; this is tracked for re-check in the next pass.

## Round 2: correctness, resolution without tree cache, LOCKED

### 1. Close-out of the previous round

- Crash-safety script rerun on the final binary (`target/release/nth`, lazy
  nopt build): `CRASH_SAFETY_OK`. Baseline 10,932 files, hash `cdf828c2...`,
  26 store entries. Kill during store population: 3 valid entries, 0 invalid,
  1 tmp dir; rerun identical. Kill during placement (1 partial file): rerun
  identical.
- The BIG package with an install script found by the recursive scan of the
  pre-engine-fix vite 8 tree was `ljharb-monorepo-symlink-test@0.0.0`
  (`postinstall`). It is not in the engine-fixed BIG tree (it came from the
  vite 8 dependency chain). `fsevents@2.3.3` (`os: darwin`, `install:
  node-gyp rebuild`) is in the lockfile as optional and inert on Linux; it is
  not installed.
- After engine-aware picking (below), BIG resolves `esbuild@0.25.12`
  (`postinstall: node install.js`). The current BIG installed tree has one
  real package with an install script: `esbuild` (postinstall). nth runs it;
  bun skips lifecycle scripts by default. NEXT still has none. A recursive
  scan also finds `ljharb-monorepo-symlink-test@0.0.0` (`postinstall: lerna
  bootstrap`), but that is a test fixture file inside the `resolve` tarball
  (`node_modules/resolve/test/resolver/multirepo/package.json`), not an
  installed package.

### 2. Engine-aware version picking (commit `10e6676`)

npm behavior (read from local npm 10.9.8 source, `npm-pick-manifest`,
`npm-install-checks`, `@npmcli/arborist`):

- `npm-pick-manifest` calls `checkEngine(manifest, npmVersion, nodeVersion)`.
  `checkEngine` checks only `engines.node` against the Node version and
  `engines.npm` against the npm version, using semver with
  `{ includePrerelease: true }`. `engines.os/cpu/libc` are ignored by picking.
- Pacote passes its options (`nodeVersion`, `npmVersion`) into pickManifest;
  Arborist defaults `nodeVersion` to `process.version`, and npm's
  `flatOptions` sets `nodeVersion = process.version`, `npmVersion =
  pkg.version`.
- Sorting prefers: not avoided, not restricted, not staged, (not deprecated
  and engine ok), engine ok, not deprecated, highest semver. The default tag
  version is used only if the range fits, it is not deprecated, and engine ok.
  An exact version request returns that version without an engine check
  (Arborist checks engines later).
- If no version fits engines, pickManifest still returns the highest
  semver matching version; it does not throw. Arborist's
  `#checkEngineAndPlatform` then checks every non-optional node:
  - default: warning `EBADENGINE` and install continues;
  - `--engine-strict`: throws `EBADENGINE` and the install fails;
  - `--force`: passes `force` to `checkEngine`, which sets `nodev = null`
    (ignores `engines.node`) but still checks `engines.npm`;
  - no version matches the range at all: `ETARGET`.
  In reify, optional nodes are checked with `force = false` (ignores
  `--force`/`--engine-strict`), and an engine/platform failure removes the
  optional package.

What nth did and changed:

- nth always reported Node `v0.0.0`: `Process::current`, `flat_options`,
  exit handler, config debug output read only `NTH_PROCESS_VERSION` with a
  `v0.0.0` fallback, and `definitions.rs` read only `NTH_NODE_VERSION` with
  `unknown`. `libnthpickmanifest` already had the npm engine sort code, but
  registry.rs built `PickOpts` with `..Default::default()`, so
  `node_version`/`npm_version` were always `None`.
- Fix: `libnthinstallchecks::node_version()` runs `node --version` once
  (validated `vX.Y.Z[-...]`), with `NTH_PROCESS_VERSION`/`NTH_NODE_VERSION`
  overrides. If `node` is absent it returns `None`: the CLI prints one notice
  `npm warn nth Node.js was not found on PATH; skipping engine checks.` and
  skips the npm self-engine warning; engine filtering is skipped. No Node.js
  is bundled and no install work shells out to node.
- Pacote options now carry node/npm versions, engine-strict and force; they
  reach `PickOpts`, manifest cache key (v2) and ideal-tree cache key (v3);
  `engine-strict` is in the cache key's resolution flags. Arborist now checks
  engines/warns/fails as above (optional mismatches become inert).
- Verified CLI: `nth --version` warns about Node `v20.15.1` (npm 12.2.3 does
  not support Node 20); `nth config ls` shows `; node version = v20.15.1`;
  with `PATH` set to an empty directory it prints exactly one
  `Node.js was not found on PATH; skipping engine checks.` notice and prints
  `12.2.3`.
- Tests added in libnthpickmanifest: vite-like packument picks `6.4.6` on
  `v20.15.1` for `^6.4.0 || ^7.0.0 || ^8.0.0` and default tag, `8.4.4` on
  `v22.12.0`, `8.4.4` when node version is `None`, checks engines.npm,
  ignores engines.os, falls back to newest when nothing fits, and returns an
  exact version even when its engine fails. Tests pass.

BIG npm-vs-nth reference after the fix (`npm install --package-lock-only`
with npm 10.9.8 on Node 20.15.1, fake HOMEs):

- nth: 525 package entries, 520 distinct name@version; npm: 528 entries,
  520 distinct name@version.
- Resolved name@version set difference: **only npm = 0, only nth = 0**.
  Both choose `vite@6.4.6`; both include the esbuild/rollup chain now.
- Remaining differences:
  - `license`: npm has it for 520 packages, nth omits it (521 lock
    locations including root?); npm's Arborist `#fetchManifest` uses
    `fullMetadata: true`, while nth fetches the corgi document which omits
    `license`. Fetching full packuments for every package for this field is
    not cheap (next's full document is tens of MB), so it is left documented.
  - `libc`: 48 `@img/sharp-libvips-*` entries have `libc: ["glibc"]` in nth;
    npm's lockfile has no `libc` there. nth fetches the full version document
    when corgi omits libc, so it records the real field.
  - Scoped `name` fields: 202 scoped entries had a redundant `name` in nth;
    fixed in commit `6cfe27a` (`nameFromFolder` includes `@scope`; matches
    `@npmcli/name-from-folder`). Checked by unit test.
  - Hoisting/location layout: 4 nth-only locations and 7 npm-only locations
    for `globals`, `json5`, `picomatch`, `fdir`; the set of name@version is
    identical, but npm nests some copies differently (e.g. json5 1.0.2 under
    tsconfig-paths vs nth under @babel/core). This is the existing simplified
    placement/peer algorithm, not the version picker.
  - `optional`/`peer` flag differences on 2 name@version entries
    (`semver@7.8.6` optional, `fdir@6.5.0` peer).
- `README.md` now documents read-only hardlinks/EACCES, `NTH_STORE_COPY=1` and
  copy fallback, and Node detection (commit `1c48633`).

### 3. BIG WARM without the tree cache

3 interleaved runs, nth `NTH_NO_TREE_CACHE=1` vs bun, each tool with its own
fresh fake HOME and one COLD prep, node_modules/lockfile/package.json reset
before each WARM sample:

| Tool | run 1 | run 2 | run 3 | median | min | max |
|---|---:|---:|---:|---:|---:|---:|
| nth no tree cache | 15.326701s | 14.648913s | 15.013471s | 15.013471s | 14.648913s | 15.326701s |
| bun WARM | 1.223991s | 1.175545s | 1.177212s | 1.177212s | 1.175545s | 1.223991s |

Profile (`NTH_TIMING=1`, traced run 15.356s): resolve/metadata 14.168s,
download 0, extract sum 0.477s, link 0.007s, scripts 0.002s; registry
requests 0; tarballs downloaded 0. Trace: fetch waves took 64ms/122ms/312ms/
328ms/78ms/19ms/5ms/2ms/2ms, but gaps after waves were up to 5.2s. Cause:
`place_dep` calls `tree.resolve_all_edges()` after every single placement,
and `resolve_all_edges` re-runs `dep_valid` (npm-package-arg + semver parse)
for every edge on every call (about 414 full passes over a growing 1,000+
edge tree). The metadata/manifests were already disk-cache hits; this was
CPU in edge resolution.

Experiment 4 (kept, commit `df870ea`): memoize each edge's `dep_valid`
result by a fingerprint of all inputs (target removed/is_link/name/pkg_name/
version/resolved/integrity/realpath, requester path, edge spec/accept). Reuse
it in `resolve_all_edges` while the inputs are unchanged.

- 3 runs, same warm HOME/store, `NTH_NO_TREE_CACHE=1`, node_modules/lockfile
  reset each run: 4.060380s, 4.025293s, 3.816355s; median **4.025293s**
  (from 15.013471s; 3.7x faster). `NTH_TIMING`: resolve/metadata 2.983s,
  total wall 3.559s.
- Lockfile: 525 entries, 520 distinct name@version, `only_new = 0,
  only_old = 0` against the saved pre-fix parity lock. Scoped redundant
  `name` fields: 0 (was 202).
- Remaining trace gaps were still per-placement edge passes (same `dep_valid`
  fingerprinting on ~400k edge visits).

Experiment 5 (kept, commit `3ef8782`): after `place_dep` adds/replaces a
child, resolve only the edges that can see the new child (same name, requester
in the child's parent subtree), edges pointing at a replaced node, and the
new node's own edges. Maintain `edges_in` incrementally; deactivate edges
drop out of `edges_in`. The loop-top full pass remains as a safety net.

- 3 runs, same setup: 2.293716s, 2.009522s, 2.041072s; median **2.041072s**
  (7.4x faster than 15.013s; 1.97x faster than Experiment 4).
  `NTH_TIMING` run: resolve/metadata 1.228s, extract sum 0.460s, total wall
  1.772s. Trace: waves fetch 2-369ms; remaining inter-wave gaps 6-108ms.
- Lockfile JSON is **exactly equal** to the Experiment 4 lockfile (same
  265,839 bytes, same packages map). Resolution results are unchanged.
- First attempt (removing `resolve_all_edges` without incremental resolve)
  failed with `unable to resolve semver@^6.3.1` because new edges were not
  marked pending and `edges_in` was stale; replaced by the incremental pass.
- Remaining BIG WARM no-cache gap to bun (1.177s median): ~0.86s, mostly
  per-wave manifest disk-cache reads/JSON parsing (~0.8s) and placement
  (~0.49s).

Experiment 6 (reverted): parallelize the per-entry preparation in
`place_many` (marker read, file-list parse, directory creation) across the
same 8 workers as file placement. 3 LOCKED runs: 0.997512s, 0.930916s,
0.877458s; median **0.930916s** against baseline 1.030741s, 0.980857s,
0.974276s (median 0.980857s). Trace showed prep 234ms -> 184ms. The 50ms
median gain is smaller than the 57ms baseline spread, so the KEEP rule
rejects it; reverted. The installed-tree content hash also differed between
the two runs, so it was not kept without that check.

Experiment 7 (kept, commit `a5fcd62`): startup of every nth process
paid `node --version` (~170-245ms measured; `nth --version` 0.246s with Node
on PATH versus 0.068s with `NTH_PROCESS_VERSION` or no Node on PATH). That
is why LOCKED external wall time (~0.93s) was ~0.25s more than the internal
`NTH_TIMING` wall (`0.716s`). Cache the detected version in nth's own cache
directory (`$npm_config_cache` or `~/.npm`, file `_nth_node_version`) with
the resolved node path, size and mtime; any change re-runs detection. Unit
tests cover valid formats, first-line parsing and identity mismatch. README
documents the cache.

- Measured (`nth --version`, same fake HOME): first run 0.2099s (runs Node
  and writes the cache), next runs 0.0484s and 0.0477s. Cache content:
  `v20.15.1 | /usr/bin/node | 26704 | 1720512124 | 0`. With `PATH` set to
  an empty directory: rc=0, stdout `12.2.3`, one stderr notice
  `npm warn nth Node.js was not found on PATH; skipping engine checks.`
- BIG LOCKED 3 runs: 0.891139s, 0.881116s, 0.880353s; median **0.881116s**
  (from 0.981s baseline; 100ms gain, beyond the 57ms baseline spread).
  Installed tree hash deterministic across runs: `5e8d89a7b07d3114`
  (34,617 files, 2,440 dirs, including 30 bin symlinks). Two identical runs
  gave the same hash; the earlier baseline hash file was recorded before the
  exp6 experiment and did not match, so final hash was verified on repeated
  final-binary runs.
- BIG WARM no-cache final binary 3 runs: 2.374737s, 1.991028s, 1.947402s;
  median **1.991028s**, lockfile exactly equal to the Experiment 4/5 lock.
  `NTH_TIMING` run: resolve 1.277s, extract sum 0.484s, total wall 1.855s.

Experiment 8 (kept, commit `088ca82`): trace of final LOCKED run:
resolve 0.223s, batch place 0.477s (prep ~0.24s + 34,587 links 0.216s on 8
threads), link 0.006s, scripts 0.002s, internal wall 0.771s, external 0.877s.
`save_cached_ideal` still serialized and wrote the `_nth_ideal` tree cache at
the end of every run, including runs that loaded a package-lock; those runs
never read the tree cache (it is only read in the no-lockfile branch). A test
with `NTH_NO_TREE_CACHE=1` (skip save) gave 0.827146s, 0.832420s, 0.831314s,
median 0.831314s, about 50ms faster. Change: save the ideal tree cache only
when the run did not load a lockfile.

- BIG LOCKED 3 runs: 0.836689s, 0.833016s, 0.779289s; median **0.833016s**
  (from 0.981s baseline; 148ms total gain across Experiments 7 and 8).
- `_nth_ideal` files/mtimes unchanged during LOCKED runs. Fresh no-lockfile
  WARM resolution without an ideal cache wrote one `_nth_ideal` file (2.20s);
  the next no-lockfile run reused it in 0.83s.

### Round 2 result summary and caveats

- Correctness: BIG resolved name@version sets equal to npm (`only npm = 0,
  only nth = 0`; 520 each; vite 6.4.6). Remaining lock differences: license
  omitted by nth (corgi metadata; npm fetches full packuments), libc extra in
  nth, hoisting locations for 4/7 nested copies, two optional/peer flag
  differences, scoped `name` fields fixed. Engine tests pass; no-PATH notice
  verified.
- BIG WARM with `NTH_NO_TREE_CACHE=1`: 15.013s -> 4.025s (Exp 4) -> 2.041s
  (Exp 5); final binary with Node version cache: median 1.991s (runs
  2.375s, 1.991s, 1.947s). Resolution lockfile is byte-for-byte identical to
  the fresh resolution lock after Exp 4. Still slower than bun (1.177s
  median) by ~0.8s; remaining cost is per-wave manifest disk-cache reads and
  JSON parsing (~0.8s) plus placement (~0.5s).
- BIG LOCKED: 0.981s baseline -> 0.881s (Exp 7) -> **0.833s** median
  (Exp 8); compatible bun target from the previous round was 0.71s, so the
  gap is not closed (about 0.12s remains; internal breakdown resolve 0.22s,
  placement ~0.48s, process/startup ~0.10s).
- NEXT LOCKED/WARM/COLD and BIG COLD not re-measured this round (network
  degraded ~1.17 MB/s); no new regression expected in those paths, but the
  engine-aware tree changed BIG dependencies (esbuild chain added).
- Unverified: real install on Windows/macOS; node version cache behavior if
  `node` is replaced but keeps same size/mtime (identity check uses path,
  size, mtime); lockfile license/full-metadata parity; bun install-script
  behavior differences; cross-platform hardlink fallback.
- Test command: `cd Nthsrc && CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0
  cargo test --workspace --offline` (see final run log).
