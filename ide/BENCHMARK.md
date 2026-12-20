# Install benchmark: npm vs bun vs nth

Date: 2026-12-18
Machine: Linux 6.18.48-amd64-desktop-rolling (single desktop machine, not an
isolated benchmark host).
Versions: Node.js `v20.15.1`, npm `10.9.8`, bun `1.4.3`, Python `3.12.13`.
`nth` is the release binary built from `Nthsrc/` (`cargo build -p nth --release`),
version `12.2.3`, run with `NTH_PROCESS_VERSION=v20.15.1`.

## Method

`scripts/bench-install.sh --runs 5` runs:

- Scenarios (exact versions in `package.json`):
  - `next-app`: `next@16.5.3`, `react@19.3.1`, `react-dom@19.3.1` as dependencies.
  - `puppeteer`: `puppeteer@26.3.0` as a dependency.
  - `vitepress`: `vitepress@1.6.4` as a devDependency.
- Modes:
  - `fresh`: no lockfile. Before every timed run, `node_modules` and lockfiles
    are removed. Resolution runs again; the lockfile is recreated.
  - `lockfile`: the lockfile from the warm-up is kept. Before every timed run
    only `node_modules` is removed.
- Managers: `npm install`, `bun install`, `nth install`.
- Caches are separate and warm for each manager:
  - npm: `npm_config_cache=<repo>/.work/cache/npm`
  - bun: `BUN_INSTALL_CACHE_DIR=<repo>/.work/cache/bun`
  - nth: `npm_config_cache=<repo>/.work/cache/nth` (the nth CLI uses `~/.npm`
    unless this is set)
- `PUPPETEER_SKIP_DOWNLOAD=1`, so Chromium is not downloaded. Puppeteer times
  cover the npm packages only.
- For each scenario, mode, and manager: one untimed warm-up install, then 5
  timed runs. Timings use `date +%s%N` around the install command only.
- Projects and logs are under `.work/bench/` (ignored by git).
- Correctness checks after every run: exit code 0, the main package
  (`next`, `puppeteer`, or `vitepress`) exists at `node_modules/<pkg>/package.json`,
  and a lockfile exists (`package-lock.json` for npm/nth, `bun.lock` or
  `bun.lockb` for bun). In lockfile mode the lockfile must still exist after
  the run; in fresh mode a new lockfile must be written.

## Results

Median milliseconds over 5 timed runs (min-max in parentheses). All 90 timed
runs (3 scenarios x 2 modes x 3 managers x 5 runs) succeeded with status `ok`.

| Scenario | Mode | npm | bun | nth (release) |
| --- | --- | ---: | ---: | ---: |
| next-app (next 16.5.3 + react/react-dom 19.3.1) | fresh | 37853 (36734-39074) | 693 (611-718) | 5051 (4950-5080) |
| next-app | lockfile | 34078 (31987-38280) | 641 (623-697) | 5311 (4532-5612) |
| puppeteer 26.3.0 | fresh | 9256 (9062-9774) | 1076 (1047-1121) | 403 (391-535) |
| puppeteer 26.3.0 | lockfile | 7019 (6952-9522) | 1104 (1080-1171) | 409 (372-437) |
| vitepress 1.6.4 | fresh | 21756 (21485-23700) | 327 (316-348) | 1315 (1237-1407) |
| vitepress 1.6.4 | lockfile | 10045 (9728-11331) | 276 (237-382) | 820 (729-860) |

Installed versions checked after the runs: `next@16.5.3`, `puppeteer@26.3.0`,
and `vitepress@1.6.4` for all three managers. Lockfiles found:
`package-lock.json` for npm and nth, `bun.lock` for bun. In fresh mode nth and
npm regenerated `package-lock.json`; bun regenerated `bun.lock`.

Raw rows are in `.work/bench/results.tsv` (not committed). Each row has the
scenario, manager, mode, run, milliseconds, and status.

## What the numbers show

- bun is fastest in every scenario and mode.
- nth is faster than npm in all six scenario/mode pairs. It is second to bun
  for next-app and vitepress, and fastest overall for puppeteer (both modes).
- Warm-cache `nth` resolution is quick for these trees: fresh and lockfile
  medians are close (next-app 5051 vs 5311 ms, vitepress 1315 vs 820 ms,
  puppeteer 403 vs 409 ms). npm benefits much more from the lockfile for
  next-app and vitepress (37853 -> 34078 ms, 21756 -> 10045 ms).
- For nth, the largest cost is extraction/linking of next-app packages, not
  registry resolution, with a warm cache.

## Limits and honest notes

- These are **warm-cache** numbers. First-ever installs need network downloads
  and take much longer. During earlier manual work with a cold cache, a `next`
  install through the nth CLI did not finish within a 120 s limit, then
  completed in about 27 s when rerun with the now-warm cache. The IDE Next.js
  wizard install took about 95 s with embedded `nth` and a fresh project cache.
- The embedded `Nth` in the IDE (`Nthsrc/nth/src/api.rs`) sets
  `prefer_online: true`, so it refetches large packuments like `next` during
  resolution. The CLI benchmark runs do **not** use `--prefer-online`; they use
  the warm cache through `npm_config_cache`. Embedded Next.js installs are
  therefore slower than the nth numbers in this table.
- The benchmark uses `npm_config_cache` for nth. Without it, the nth CLI reads
  `~/.npm` and a stale packument there once caused
  `No matching version found for next@16.5.3`. Reusing a fresh cache folder
  fixed that.
- Network and disk were shared with normal desktop use; single runs vary (for
  example npm next-app lockfile 31.9 s to 38.3 s).
- Only these three small-to-medium trees are measured. Workspaces, native
  addons, git dependencies, registry outages, and `--omit=dev` are not tested.
- No nth source change was needed for the IDE work or for this benchmark.
  The earlier ESLint 10 peer conflict in the Next.js ESLint template affects
  both nth and npm equally (`ERESOLVE` for npm), so the Next.js template
  defaults its linter to None; that template is not part of this benchmark.

## Reproduce

```sh
# Release nth binary (already built at .work/cargo-target/release/nth):
CARGO_TARGET_DIR=$PWD/.work/cargo-target cargo build --manifest-path Nthsrc/Cargo.toml -p nth --release

scripts/bench-install.sh --runs 5
```

Environment used for all runs: `TMPDIR`, `TEMP`, `TMP` inside `./.work/tmp`;
`XDG_CACHE_HOME=./.work/cache`; `CARGO_TARGET_DIR=./.work/cargo-target`.
