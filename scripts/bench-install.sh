#!/usr/bin/env bash
# Benchmark install speed: npm vs bun vs nth (release build from Nthsrc).
#
# Scenarios (exact pinned versions):
#   puppeteer  - puppeteer 26.3.0 (large single dependency tree)
#   next-app   - next 16.5.3 + react 19.3.1 + react-dom 19.3.1
#   vitepress  - vitepress 1.6.4
#
# Modes:
#   fresh      - no lockfile: dependency resolution runs every time
#   lockfile   - lockfile present: resolution reuses the lockfile
#
# Every manager has its own cache under ./.work/cache:
#   npm -> .work/cache/npm, bun -> .work/cache/bun, nth -> .work/cache/nth
# PUPPETEER_SKIP_DOWNLOAD=1 so Chromium is not downloaded.
#
# Usage: scripts/bench-install.sh [--runs N] [--scenario NAME] [--manager NAME]
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
WORK="$ROOT/.work/bench"
CACHE="$ROOT/.work/cache"
NTH_BIN="${NTH_BIN:-$ROOT/.work/cargo-target/release/nth}"
RUNS=5
ONLY_SCENARIO=""
ONLY_MANAGER=""

while [ $# -gt 0 ]; do
  case "$1" in
    --runs) RUNS="$2"; shift 2 ;;
    --scenario) ONLY_SCENARIO="$2"; shift 2 ;;
    --manager) ONLY_MANAGER="$2"; shift 2 ;;
    *) echo "Unknown option: $1" >&2; exit 2 ;;
  esac
done

mkdir -p "$WORK" "$CACHE/npm" "$CACHE/bun" "$CACHE/nth" "$ROOT/.work/tmp"
export TMPDIR="$ROOT/.work/tmp" TEMP="$ROOT/.work/tmp" TMP="$ROOT/.work/tmp"
export XDG_CACHE_HOME="$CACHE"
export PUPPETEER_SKIP_DOWNLOAD=1
export npm_config_cache="$CACHE/npm"
export BUN_INSTALL_CACHE_DIR="$CACHE/bun"
export npm_config_update_notifier=false

NODE_VERSION="$(node --version 2>/dev/null || echo v20.0.0)"
export NTH_PROCESS_VERSION="$NODE_VERSION"

if [ ! -x "$NTH_BIN" ]; then
  echo "Missing release nth binary at $NTH_BIN" >&2
  echo "Build it first: cargo build --manifest-path Nthsrc/Cargo.toml -p nth --release" >&2
  exit 1
fi
for tool in npm bun node python3; do
  if ! command -v "$tool" >/dev/null 2>&1; then
    echo "Missing required tool: $tool" >&2
    exit 1
  fi
done

SCENARIOS=(puppeteer next-app vitepress)
MANAGERS=(npm bun nth)
RESULTS="$WORK/results.tsv"

package_json() {
  case "$1" in
    puppeteer)
      cat <<'JSON'
{
  "name": "bench-puppeteer",
  "private": true,
  "dependencies": {
    "puppeteer": "26.3.0"
  }
}
JSON
      ;;
    next-app)
      cat <<'JSON'
{
  "name": "bench-next-app",
  "private": true,
  "dependencies": {
    "next": "16.5.3",
    "react": "19.3.1",
    "react-dom": "19.3.1"
  }
}
JSON
      ;;
    vitepress)
      cat <<'JSON'
{
  "name": "bench-vitepress",
  "private": true,
  "devDependencies": {
    "vitepress": "1.6.4"
  }
}
JSON
      ;;
    *) return 1 ;;
  esac
}

check_package() {
  case "$1" in
    puppeteer) echo "puppeteer" ;;
    next-app) echo "next" ;;
    vitepress) echo "vitepress" ;;
  esac
}

# Run one install in project dir $1 with manager $2. Output goes to the log.
run_install() {
  local dir="$1" manager="$2" log="$3"
  case "$manager" in
    npm) (cd "$dir" && npm install --no-audit --no-fund --loglevel=error >"$log" 2>&1) ;;
    bun) (cd "$dir" && bun install --no-progress >"$log" 2>&1) ;;
    nth) (cd "$dir" && npm_config_cache="$CACHE/nth" "$NTH_BIN" install >"$log" 2>&1) ;;
  esac
}

remove_lockfiles() {
  local dir="$1"
  rm -f "$dir/package-lock.json" "$dir/bun.lock" "$dir/bun.lockb" "$dir/npm-shrinkwrap.json"
}

remove_node_modules() {
  rm -rf "$1/node_modules"
}

now_ms() {
  echo $(( $(date +%s%N) / 1000000 ))
}

echo -e "scenario\tmanager\tmode\trun\tms\tstatus" > "$RESULTS"

for scenario in "${SCENARIOS[@]}"; do
  [ -n "$ONLY_SCENARIO" ] && [ "$ONLY_SCENARIO" != "$scenario" ] && continue
  pkg="$(check_package "$scenario")"
  for mode in fresh lockfile; do
    for manager in "${MANAGERS[@]}"; do
      [ -n "$ONLY_MANAGER" ] && [ "$ONLY_MANAGER" != "$manager" ] && continue
      dir="$WORK/work/$scenario/$mode/$manager"
      logdir="$WORK/logs/$scenario/$mode"
      mkdir -p "$dir" "$logdir"
      package_json "$scenario" > "$dir/package.json"
      remove_node_modules "$dir"
      remove_lockfiles "$dir"
      # nth uses npm_config_cache="$CACHE/nth" (its own cache root), not
      # ~/.npm and not a project-local .nth-cache directory.

      # Warm the cache and create the lockfile once. Not timed.
      echo "warming $scenario/$mode/$manager ..."
      if ! run_install "$dir" "$manager" "$logdir/warm.log"; then
        echo -e "$scenario\t$manager\t$mode\twarm\t-\tFAILED" >> "$RESULTS"
        echo "  warmup failed; see $logdir/warm.log" >&2
        continue
      fi
      if [ ! -f "$dir/node_modules/$pkg/package.json" ]; then
        echo -e "$scenario\t$manager\t$mode\twarm\t-\tMISSING_PACKAGE" >> "$RESULTS"
        echo "  package $pkg missing after warmup" >&2
        continue
      fi

      for run in $(seq 1 "$RUNS"); do
        remove_node_modules "$dir"
        if [ "$mode" = "fresh" ]; then
          remove_lockfiles "$dir"
        fi
        start="$(now_ms)"
        if run_install "$dir" "$manager" "$logdir/run-$run.log"; then
          status="ok"
        else
          status="FAILED"
        fi
        end="$(now_ms)"
        ms=$(( end - start ))
        if [ "$status" = "ok" ]; then
          if [ ! -f "$dir/node_modules/$pkg/package.json" ]; then
            status="MISSING_PACKAGE"
          elif [ "$mode" = "lockfile" ]; then
            case "$manager" in
              npm) [ -f "$dir/package-lock.json" ] || status="NO_LOCKFILE" ;;
              bun) { [ -f "$dir/bun.lock" ] || [ -f "$dir/bun.lockb" ]; } || status="NO_LOCKFILE" ;;
              nth) [ -f "$dir/package-lock.json" ] || status="NO_LOCKFILE" ;;
            esac
          fi
        fi
        echo -e "$scenario\t$manager\t$mode\t$run\t$ms\t$status" >> "$RESULTS"
        echo "  run $run: ${ms}ms ($status)"
      done
    done
  done
done

echo
echo "=== Summary (median ms over runs) ==="
python3 - "$RESULTS" <<'PY'
import csv, statistics, sys
from collections import defaultdict
rows = list(csv.DictReader(open(sys.argv[1]), delimiter="\t"))
groups = defaultdict(list)
for row in rows:
    if row["run"] == "warm":
        continue
    groups[(row["scenario"], row["manager"], row["mode"])].append(row)
print(f"{'scenario':<10} {'mode':<9} {'manager':<5} {'n':>2} {'median':>8} {'min':>8} {'max':>8}  status")
for key in sorted(groups):
    entries = groups[key]
    ok = [int(e["ms"]) for e in entries if e["status"] == "ok"]
    bad = sorted(set(e["status"] for e in entries if e["status"] != "ok"))
    if ok:
        print(f"{key[0]:<10} {key[2]:<9} {key[1]:<5} {len(ok):>2} {statistics.median(ok):>8.0f} {min(ok):>8} {max(ok):>8}  {'ok' if not bad else ','.join(bad)}")
    else:
        print(f"{key[0]:<10} {key[2]:<9} {key[1]:<5}  0 {'-':>8} {'-':>8} {'-':>8}  {','.join(bad)}")
PY
echo
echo "Raw results: $RESULTS"
