#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd -- "$SCRIPT_DIR/../.." && pwd)"
RESULTS_DIR="$SCRIPT_DIR/results"
mkdir -p "$RESULTS_DIR"

PACKAGES="${BENCH_PACKAGES:-next react react-dom}"
PROJECT_JSON="${BENCH_PROJECT_JSON:-}"
RUNS="${BENCH_RUNS:-3}"
WARMUP="${BENCH_WARMUP:-1}"
TIMEOUT_SECS="${BENCH_TIMEOUT:-900}"
STAMP="${BENCH_STAMP:-$(date +%Y-%m-%d_%H%M%S)}"
OUT_FILE="$RESULTS_DIR/${STAMP}.txt"
RAW_DIR="$(mktemp -d)"

# Strict safety check before any rm -rf.
TMP_BASE="${TMPDIR:-/tmp}"
TMP_BASE="${TMP_BASE%/}"
safe_rm_rf() {
  local target="${1:-}"
  if [[ -z "$target" ]]; then
    echo "SAFETY ABORT: safe_rm_rf called with empty path" >&2
    exit 1
  fi
  case "$target" in
    "$TMP_BASE"/*|/tmp/*) ;;
    *)
      echo "SAFETY ABORT: refusing to rm -rf outside temp dir: $target" >&2
      exit 1
      ;;
  esac
  if [[ "$target" == "$TMP_BASE" || "$target" == "/tmp" || "$target" == "/" ]]; then
    echo "SAFETY ABORT: refusing to rm -rf root/temp base: $target" >&2
    exit 1
  fi
  rm -rf -- "$target"
}

CREATED_TEMP_DIRS=("$RAW_DIR")
cleanup() {
  for d in "${CREATED_TEMP_DIRS[@]}"; do
    if [[ -n "$d" && -e "$d" ]]; then
      safe_rm_rf "$d"
    fi
  done
}
trap cleanup EXIT

make_temp_dir() {
  local d
  d="$(mktemp -d)"
  CREATED_TEMP_DIRS+=("$d")
  printf '%s\n' "$d"
}

now_mono() {
  python3 -c 'import time; print(f"{time.monotonic():.6f}")'
}

elapsed_secs() {
  python3 -c "print(f'{float(\"$2\") - float(\"$1\"):.6f}')"
}

# Resolve every tool to an absolute path BEFORE faking HOME.
NTH_BIN="$REPO_ROOT/Nthsrc/target/release/nth"
if [[ ! -x "$NTH_BIN" ]]; then
  echo "ERROR: release nth binary not found at $NTH_BIN" >&2
  echo "Run: cd Nthsrc && cargo build --release -p nth" >&2
  exit 1
fi

NPM_BIN="$(command -v npm 2>/dev/null || true)"
PNPM_BIN="$(command -v pnpm 2>/dev/null || true)"
BUN_BIN="$(command -v bun 2>/dev/null || true)"
TIMEOUT_BIN="$(command -v timeout 2>/dev/null || true)"
if [[ -z "$TIMEOUT_BIN" ]]; then
  echo "ERROR: timeout command not found" >&2
  exit 1
fi

TOOLS=()
SKIPPED=()
if [[ -n "${BENCH_TOOLS:-}" ]]; then
  for t in $BENCH_TOOLS; do
    case "$t" in
      nth) TOOLS+=("nth") ;;
      npm) if [[ -n "$NPM_BIN" ]]; then TOOLS+=("npm"); else SKIPPED+=("npm"); fi ;;
      pnpm) if [[ -n "$PNPM_BIN" ]]; then TOOLS+=("pnpm"); else SKIPPED+=("pnpm"); fi ;;
      bun) if [[ -n "$BUN_BIN" ]]; then TOOLS+=("bun"); else SKIPPED+=("bun"); fi ;;
      *) echo "ERROR: unknown tool in BENCH_TOOLS: $t" >&2; exit 1 ;;
    esac
  done
else
  TOOLS+=("nth")
  if [[ -n "$NPM_BIN" ]]; then TOOLS+=("npm"); else SKIPPED+=("npm"); fi
  if [[ -n "$PNPM_BIN" ]]; then TOOLS+=("pnpm"); else SKIPPED+=("pnpm"); fi
  if [[ -n "$BUN_BIN" ]]; then TOOLS+=("bun"); else SKIPPED+=("bun"); fi
fi

tool_bin() {
  case "$1" in
    nth)  printf '%s\n' "$NTH_BIN" ;;
    npm)  printf '%s\n' "$NPM_BIN" ;;
    pnpm) printf '%s\n' "$PNPM_BIN" ;;
    bun)  printf '%s\n' "$BUN_BIN" ;;
  esac
}

lockfile_present() {
  local proj="$1" tool="$2"
  case "$tool" in
    nth|npm) [[ -f "$proj/package-lock.json" ]] && echo "yes(package-lock.json)" || echo "no" ;;
    pnpm)    [[ -f "$proj/pnpm-lock.yaml" ]] && echo "yes(pnpm-lock.yaml)" || echo "no" ;;
    bun)
      if [[ -f "$proj/bun.lock" ]]; then
        echo "yes(bun.lock)"
      elif [[ -f "$proj/bun.lockb" ]]; then
        echo "yes(bun.lockb)"
      else
        echo "no"
      fi
      ;;
  esac
}

count_nm_entries() {
  local proj="$1"
  if [[ -d "$proj/node_modules" ]]; then
    find "$proj/node_modules" -mindepth 1 -maxdepth 1 2>/dev/null | wc -l | tr -d ' '
  else
    echo "0"
  fi
}

# Build a clean environment for a run using a throwaway HOME.
run_isolated() {
  local root="$1" proj="$2" tool="$3" mode="$4" log_file="$5" timing_flag="${6:-0}"
  local home="$root/home"
  local tmp="$root/tmp"
  mkdir -p "$home" "$home/.cache" "$home/.local/share" "$home/.config" "$home/.local/state" "$tmp"

  local bin
  bin="$(tool_bin "$tool")"
  local -a args=()
  local -a pkg_arr=()
  read -r -a pkg_arr <<< "$PACKAGES"

  if [[ "$mode" == "LOCKED" || -n "$PROJECT_JSON" ]]; then
    case "$tool" in
      nth)  args=(install) ;;
      npm)  args=(install --no-audit --no-fund) ;;
      pnpm) args=(install) ;;
      bun)  args=(install) ;;
    esac
  else
    case "$tool" in
      nth)  args=(install "${pkg_arr[@]}") ;;
      npm)  args=(install --no-audit --no-fund "${pkg_arr[@]}") ;;
      pnpm) args=(add "${pkg_arr[@]}") ;;
      bun)  args=(add "${pkg_arr[@]}") ;;
    esac
  fi

  local -a env_args=(
    "PATH=$PATH"
    "HOME=$home"
    "XDG_CACHE_HOME=$home/.cache"
    "XDG_DATA_HOME=$home/.local/share"
    "XDG_CONFIG_HOME=$home/.config"
    "XDG_STATE_HOME=$home/.local/state"
    "TMPDIR=$tmp"
    "LANG=${LANG:-C.UTF-8}"
    "TERM=${TERM:-xterm}"
  )
  if [[ -n "${SSL_CERT_FILE:-}" ]]; then env_args+=("SSL_CERT_FILE=$SSL_CERT_FILE"); fi
  if [[ -n "${SSL_CERT_DIR:-}" ]]; then env_args+=("SSL_CERT_DIR=$SSL_CERT_DIR"); fi
  if [[ "$timing_flag" == "1" && "$tool" == "nth" ]]; then
    env_args+=("NTH_TIMING=1")
  fi
  if [[ "$tool" == "nth" ]]; then
    for passthrough in NTH_NO_TREE_CACHE NTH_STORE_COPY NTH_PREFETCH_AUDIT; do
      if [[ -n "${!passthrough:-}" ]]; then
        env_args+=("$passthrough=${!passthrough}")
      fi
    done
  fi

  (
    cd "$proj"
    env -i "${env_args[@]}" "$TIMEOUT_BIN" "$TIMEOUT_SECS" "$bin" "${args[@]}"
  ) >"$log_file" 2>&1
}

write_pkg_json() {
  if [[ -n "$PROJECT_JSON" ]]; then
    cp "$PROJECT_JSON" "$1/package.json"
  else
    printf '{"name":"b","version":"1.0.0"}\n' > "$1/package.json"
  fi
}

remove_lockfiles() {
  local proj="$1"
  rm -f -- "$proj/package-lock.json" "$proj/pnpm-lock.yaml" "$proj/bun.lock" "$proj/bun.lockb"
}

# Print output to both stdout and results file.
exec > >(tee "$OUT_FILE") 2>&1

echo "=== nth benchmark ==="
echo "Date:      $(date -Iseconds)"
if [[ -n "$PROJECT_JSON" ]]; then
  echo "Project:   $PROJECT_JSON (pinned package.json)"
else
  echo "Packages:  $PACKAGES"
fi
echo "Runs:      $RUNS (+ $WARMUP discarded warmup round(s))"
echo "Timeout:   ${TIMEOUT_SECS}s per command"
echo "Scripts:   default (no --ignore-scripts passed for any tool)"
echo "  Note on script defaults: npm/nth run lifecycle scripts by default;"
echo "  bun only runs trustedDependencies scripts by default; pnpm v10+ restricts build scripts."
echo "Tools:"
echo "  nth:  $NTH_BIN ($("$NTH_BIN" --version 2>/dev/null || echo unknown))"
if [[ -n "$NPM_BIN" ]]; then echo "  npm:  $NPM_BIN ($("$NPM_BIN" --version 2>/dev/null || echo unknown))"; else echo "  npm:  SKIPPED (not installed)"; fi
if [[ -n "$PNPM_BIN" ]]; then echo "  pnpm: $PNPM_BIN ($("$PNPM_BIN" --version 2>/dev/null || echo unknown))"; else echo "  pnpm: SKIPPED (not installed)"; fi
if [[ -n "$BUN_BIN" ]]; then echo "  bun:  $BUN_BIN ($("$BUN_BIN" --version 2>/dev/null || echo unknown))"; else echo "  bun:  SKIPPED (not installed)"; fi
echo "Skipped tools: ${SKIPPED[*]:-none}"
echo "Results file:  $OUT_FILE"
echo ""

# Sanity check: prove nth and npm resolve different cache paths under fake HOME.
echo "=== Cache isolation sanity check (fake HOME) ==="
CHECK_ROOT="$(make_temp_dir)"
CHECK_HOME="$CHECK_ROOT/home"
mkdir -p "$CHECK_HOME" "$CHECK_HOME/.cache" "$CHECK_HOME/.local/share" "$CHECK_HOME/.config" "$CHECK_HOME/.local/state"
NTH_CACHE="$(env -i PATH="$PATH" HOME="$CHECK_HOME" XDG_CACHE_HOME="$CHECK_HOME/.cache" XDG_DATA_HOME="$CHECK_HOME/.local/share" "$NTH_BIN" config get cache 2>/dev/null || echo "<error>")"
echo "nth config get cache: $NTH_CACHE"
if [[ -n "$NPM_BIN" ]]; then
  NPM_CACHE="$(env -i PATH="$PATH" HOME="$CHECK_HOME" XDG_CACHE_HOME="$CHECK_HOME/.cache" XDG_DATA_HOME="$CHECK_HOME/.local/share" "$NPM_BIN" config get cache 2>/dev/null || echo "<error>")"
  echo "npm config get cache: $NPM_CACHE"
  EXPECTED_NTH_CACHE="$CHECK_HOME/.cache/nth"
  if [[ "$NTH_CACHE" == "$EXPECTED_NTH_CACHE" ]]; then
    echo "OK: nth uses its own cache at \$XDG_CACHE_HOME/nth."
  else
    echo "WARN: expected nth cache $EXPECTED_NTH_CACHE, got $NTH_CACHE"
  fi
  if [[ "$NTH_CACHE" == "$NPM_CACHE" ]]; then
    echo "ERROR: nth and npm report the same cache path: $NTH_CACHE" >&2
    exit 1
  else
    echo "OK: nth and npm cache paths differ."
  fi
fi
safe_rm_rf "$CHECK_ROOT"
echo ""

RAW_TSV="$RAW_DIR/raw.tsv"
printf 'tool\tmode\trun\tsecs\texit_code\tnm_entries\tlockfile\tvalid\n' > "$RAW_TSV"

# Optional discarded warm-up round (warms registry CDN).
if [[ "$WARMUP" -gt 0 ]]; then
  echo "=== Warm-up round (discarded) ==="
  for w in $(seq 1 "$WARMUP"); do
    for tool in "${TOOLS[@]}"; do
      wroot="$(make_temp_dir)"
      mkdir -p "$wroot/proj" "$wroot/home"
      write_pkg_json "$wroot/proj"
      wlog="$RAW_DIR/warmup_${w}_${tool}.log"
      t0="$(now_mono)"
      set +e
      run_isolated "$wroot" "$wroot/proj" "$tool" "COLD" "$wlog" "0"
      rc=$?
      set -e
      t1="$(now_mono)"
      dt="$(elapsed_secs "$t0" "$t1")"
      nm="$(count_nm_entries "$wroot/proj")"
      lf="$(lockfile_present "$wroot/proj" "$tool")"
      echo "  warmup #$w $tool COLD: ${dt}s exit=$rc nm_entries=$nm lockfile=$lf"
      safe_rm_rf "$wroot"
    done
  done
  echo ""
fi

echo "=== Measured runs (interleaved) ==="
CACHE_REPORTED=""
NTH_TIMING_DIR="$RAW_DIR/timing"
mkdir -p "$NTH_TIMING_DIR"

for r in $(seq 1 "$RUNS"); do
  declare -A ROUND_ROOTS=()
  declare -A ROUND_HAS_LOCK=()
  for tool in "${TOOLS[@]}"; do
    rroot="$(make_temp_dir)"
    mkdir -p "$rroot/proj" "$rroot/home"
    write_pkg_json "$rroot/proj"
    ROUND_ROOTS["$tool"]="$rroot"
    ROUND_HAS_LOCK["$tool"]="no"
  done

  for mode in COLD WARM LOCKED; do
    for tool in "${TOOLS[@]}"; do
      rroot="${ROUND_ROOTS[$tool]}"
      proj="$rroot/proj"
      rlog="$RAW_DIR/${tool}_${mode}_r${r}.log"
      timing_flag=0
      if [[ "$tool" == "nth" && "$r" == "1" ]]; then
        timing_flag=1
      fi

      if [[ "$mode" == "WARM" ]]; then
        safe_rm_rf "$proj/node_modules"
        remove_lockfiles "$proj"
        write_pkg_json "$proj"
      elif [[ "$mode" == "LOCKED" ]]; then
        safe_rm_rf "$proj/node_modules"
        if [[ "${ROUND_HAS_LOCK[$tool]}" == "no" ]]; then
          echo "  run #$r $tool LOCKED: SKIPPED/INVALID (no lockfile from WARM run)"
          printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$tool" "$mode" "$r" "NA" "NO_LOCK" "0" "no" "INVALID" >> "$RAW_TSV"
          continue
        fi
      fi

      t0="$(now_mono)"
      set +e
      run_isolated "$rroot" "$proj" "$tool" "$mode" "$rlog" "$timing_flag"
      rc=$?
      set -e
      t1="$(now_mono)"
      dt="$(elapsed_secs "$t0" "$t1")"
      nm="$(count_nm_entries "$proj")"
      lf="$(lockfile_present "$proj" "$tool")"

      exit_label="$rc"
      if [[ "$rc" -eq 124 ]]; then
        exit_label="TIMEOUT"
      fi

      status="OK"
      if [[ "$rc" -ne 0 || "$nm" -eq 0 ]]; then
        status="INVALID"
      fi

      if [[ "$mode" == "WARM" && "$lf" != "no" ]]; then
        ROUND_HAS_LOCK["$tool"]="yes"
      fi

      echo "  run #$r $tool $mode: ${dt}s exit=$exit_label nm_entries=$nm lockfile=$lf status=$status"
      if [[ "$status" == "INVALID" ]]; then
        echo "    --- last 10 lines of log ---"
        tail -n 10 "$rlog" | sed 's/^/    /'
      fi

      printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$tool" "$mode" "$r" "$dt" "$exit_label" "$nm" "$lf" "$status" >> "$RAW_TSV"

      if [[ "$timing_flag" == "1" ]]; then
        cp "$rlog" "$NTH_TIMING_DIR/nth_${mode}_r1.log"
      fi

      # On run #1 COLD, show where the tool populated its fake HOME.
      if [[ "$r" == "1" && "$mode" == "COLD" ]]; then
        CACHE_REPORTED+="$tool:"$'\n'
        while IFS= read -r line; do
          CACHE_REPORTED+="  $line"$'\n'
        done < <(find "$rroot/home" -maxdepth 3 -mindepth 1 2>/dev/null | sed "s|$rroot/home|\$HOME|" | sort | head -n 25)
      fi
    done
  done

  for tool in "${TOOLS[@]}"; do
    safe_rm_rf "${ROUND_ROOTS[$tool]}"
  done
  unset ROUND_ROOTS ROUND_HAS_LOCK
done

echo ""
echo "=== Where each tool populated fake \$HOME (run #1 COLD) ==="
printf '%s' "$CACHE_REPORTED"

echo ""
echo "=== nth NTH_TIMING=1 breakdown (run #1) ==="
for mode in COLD WARM LOCKED; do
  tlog="$NTH_TIMING_DIR/nth_${mode}_r1.log"
  if [[ -f "$tlog" ]]; then
    echo "--- nth $mode (run #1) ---"
    awk '/=== NTH_TIMING breakdown ===/{flag=1} flag{print}' "$tlog"
  fi
done

echo ""
echo "=== Raw per-run results ==="
cat "$RAW_TSV"

echo ""
echo "=== Summary table (median / min / max in seconds) ==="
python3 - "$RAW_TSV" "${TOOLS[@]}" <<'PY'
import sys, statistics
from collections import defaultdict

tsv_path = sys.argv[1]
tools = sys.argv[2:]
modes = ["COLD", "WARM", "LOCKED"]

data = defaultdict(list)
nm_by_tool_mode = defaultdict(list)
invalid_rows = []

with open(tsv_path) as f:
    header = f.readline()
    for line in f:
        parts = line.rstrip("\n").split("\t")
        if len(parts) != 8:
            continue
        tool, mode, run, secs, exit_code, nm_entries, lockfile, valid = parts
        if valid == "OK":
            data[(tool, mode)].append(float(secs))
            nm_by_tool_mode[(tool, mode)].append(int(nm_entries))
        else:
            invalid_rows.append(parts)

print(f"{'tool':<8} {'mode':<8} {'median(s)':>10} {'min(s)':>10} {'max(s)':>10} {'valid':>7} {'nm_entries':>12}")
print("-" * 70)
for mode in modes:
    counts_for_mode = {}
    for tool in tools:
        vals = data.get((tool, mode), [])
        nms = nm_by_tool_mode.get((tool, mode), [])
        if vals:
            med = statistics.median(vals)
            mn = min(vals)
            mx = max(vals)
            nm_str = str(int(statistics.median(nms)))
            counts_for_mode[tool] = int(statistics.median(nms))
            print(f"{tool:<8} {mode:<8} {med:>10.6f} {mn:>10.6f} {mx:>10.6f} {f'{len(vals)}/{len(vals)+sum(1 for r in invalid_rows if r[0]==tool and r[1]==mode)}':>7} {nm_str:>12}")
        else:
            inv = sum(1 for r in invalid_rows if r[0] == tool and r[1] == mode)
            print(f"{tool:<8} {mode:<8} {'INVALID':>10} {'-':>10} {'-':>10} {f'0/{inv}':>7} {'-':>12}")
    if len(counts_for_mode) >= 2:
        hi = max(counts_for_mode.values())
        lo = min(counts_for_mode.values())
        if lo > 0 and hi > lo * 1.5:
            print(f"  WARNING: node_modules top-level entry counts differ significantly in {mode}: {counts_for_mode}")

if invalid_rows:
    print("\nINVALID runs:")
    for r in invalid_rows:
        print(f"  tool={r[0]} mode={r[1]} run={r[2]} secs={r[3]} exit={r[4]} nm_entries={r[5]} lockfile={r[6]}")
else:
    print("\nINVALID runs: none")
PY

echo ""
echo "Done. Saved to $OUT_FILE"

