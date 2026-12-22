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

## Phase 2 experiment 1 (restored): extracted package store + copy/reflink placement

Status: in progress.

Hypothesis: WARM and LOCKED re-untar all 26 packages (extract sum 11.7s
WARM, 19.1s LOCKED) on every run. An extracted package store under the
isolated HOME, populated atomically after sha512 verification and keyed by
tarball integrity plus extraction options, lets WARM/LOCKED place files
without downloading or untarring. Because ext4 has no reflink, placement
uses FICLONE when the filesystem supports it and a copy otherwise, so
editing node_modules can never change the store (invariant 4). Expected to
save about 3.5-4.0s in WARM and LOCKED.

## Cold metadata check

Status: complete. nth sends `Accept:
application/vnd.npm.install-v1+json; q=1.0, application/json; q=0.8, */*`
for abbreviated packuments (Corgi); the 404 fallback switches to
`application/json` full metadata. Registry responses were:

| Package | Abbreviated bytes |
|---|---:|
| next | 25,851,825 |
| react | 3,013,136 |
| react-dom | 3,285,258 |

Each response returned
`content-type: application/vnd.npm.install-v1+json`.
