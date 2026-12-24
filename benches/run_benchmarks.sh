#!/bin/bash
# Run all benchmarks (BLUE11 R3.7, R9.4)
# Usage: bash benches/run_benchmarks.sh
#
# This script runs all registered benchmarks with --quick for CI usage.
# For full precision benchmarks, omit the --quick flag.
#
# Criterion targets must print a `time:` measurement. The custom wgpu target is
# checked for a numeric workload row instead.
#
# Exit code: 0 if all benchmarks pass, 1 on failure.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
SUMMARY_FILE="${PROJECT_DIR}/target/benchmark_summary.txt"
mkdir -p "${PROJECT_DIR}/target"
rm -f "$SUMMARY_FILE"

cd "$PROJECT_DIR"
. "$PROJECT_DIR/tools/lib_timeout.sh"

# Benchmarks are the documented case in `tools/lib_timeout.sh` for an explicit budget
# above `RW_TIMEOUT_DEFAULT`: a criterion run's cost is not bounded in principle the way
# a single `cargo check` is. 1200 s stays inside `benchmark.yml`'s 60-minute job timeout,
# so a wedged bench reports its timeout here instead of the job being cancelled with no
# verdict (principles #58 and #104).
BENCH_BUDGET="${RW_BENCH_TIMEOUT:-1200}"
FONT_FEATURES="desktop,fonts-vector-latin,fonts-complex,fonts-cjk"

prepare_bench_group() {
    local name="$1"
    shift
    echo "Preparing $name benchmark targets..."
    local output
    if output="$(rw_run_bounded "$BENCH_BUDGET" cargo bench --no-run "$@" 2>&1)"; then
        printf '%s\n' "$output"
    else
        local status=$?
        printf '%s\n' "$output" >&2
        echo "  ✗ $name benchmark preparation FAILED (exit code $status)" >&2
        exit 1
    fi
}

prepare_bench_group "default" \
    --bench render_bench --bench signal_bench --bench layout_bench --bench json_bench --bench event_bench
prepare_bench_group "font" --no-default-features --features "$FONT_FEATURES" --bench font_bench
prepare_bench_group "tree index" --no-default-features --features desktop --bench tree_index_bench
prepare_bench_group "capability" --no-default-features --features "desktop,declarative-view" --bench capability_bench
prepare_bench_group "WGPU" --no-default-features --features gpu --bench wgpu_bench

run_bench() {
    local name="$1"
    local bench_name="$2"
    shift 2
    TOTAL=$((TOTAL + 1))
    echo ""
    echo "╔═══════════════════════════════════════════════════════╗"
    printf "║  %-53s ║\n" "Running $name Benchmark..."
    echo "╚═══════════════════════════════════════════════════════╝"
    echo ""
    local output
    if output="$(rw_run_bounded "$BENCH_BUDGET" cargo bench "$@" --bench "$bench_name" -- --quick 2>&1)"; then
        printf '%s\n' "$output"
        # A bench compiled under the default libtest harness exits 0 after "running 0 tests".
        # Criterion always prints a `time:` line; requiring one makes that empty run a failure
        # instead of a green "completed" (T3-02).
        if ! grep -q "time:" <<<"$output"; then
            echo "  ✗ $name benchmark produced no criterion measurement (harness ran 0 benchmarks)" >&2
            return 1
        fi
        echo "  ✓ $name benchmark completed successfully"
        return 0
    else
        local status=$?
        printf '%s\n' "$output" >&2
        echo "  ✗ $name benchmark FAILED (exit code $status)" >&2
        return 1
    fi
}

run_wgpu_bench() {
    TOTAL=$((TOTAL + 1))
    echo ""
    echo "╔═══════════════════════════════════════════════════════╗"
    printf "║  %-53s ║\n" "Running Wgpu Benchmark..."
    echo "╚═══════════════════════════════════════════════════════╝"
    echo ""
    local output
    if output="$(rw_run_bounded "$BENCH_BUDGET" cargo bench --no-default-features --features gpu --bench wgpu_bench -- --quick 2>&1)"; then
        printf '%s\n' "$output"
        if ! grep -Eq '^[[:alpha:]][[:alnum:]_-]*[[:space:]]+[0-9]+x[0-9]+[[:space:]]+[0-9]+([.][0-9]+)?' <<<"$output"; then
            echo "  ✗ Wgpu benchmark produced no numeric workload measurement" >&2
            return 1
        fi
        echo "  ✓ Wgpu benchmark completed successfully"
        return 0
    else
        local status=$?
        printf '%s\n' "$output" >&2
        echo "  ✗ Wgpu benchmark FAILED (exit code $status)" >&2
        return 1
    fi
}

FAILURES=0
# Incremented by each `run_bench*` call, so the summary follows the execution list instead of
# hardcoding the count it happened to have (BN-1).
TOTAL=0

run_bench "Render" "render_bench" || FAILURES=$((FAILURES + 1))
echo "---"
run_bench "Signal" "signal_bench" || FAILURES=$((FAILURES + 1))
echo "---"
run_bench "Layout" "layout_bench" || FAILURES=$((FAILURES + 1))
echo "---"
run_bench "JSON" "json_bench" || FAILURES=$((FAILURES + 1))
echo "---"
run_bench "Event" "event_bench" || FAILURES=$((FAILURES + 1))
echo "---"
run_bench "Font" "font_bench" --no-default-features --features "$FONT_FEATURES" || FAILURES=$((FAILURES + 1))
echo "---"
run_bench "Tree Index" "tree_index_bench" --no-default-features --features desktop || FAILURES=$((FAILURES + 1))
echo "---"
run_bench "Capability" "capability_bench" --no-default-features --features "desktop,declarative-view" || FAILURES=$((FAILURES + 1))
echo "---"
run_wgpu_bench || FAILURES=$((FAILURES + 1))

echo ""
echo "═══════════════════════════════════════════════════════════"
echo "  Benchmarks Complete: $((TOTAL - FAILURES))/$TOTAL passed"
echo "═══════════════════════════════════════════════════════════"

if [ "$FAILURES" -gt 0 ]; then
    echo "  ❌ $FAILURES benchmark(s) FAILED" >&2
    exit 1
fi

# Save summary for CI artifact comparison
{
    echo "Benchmark Run: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
    echo "Passed: $((TOTAL - FAILURES))"
    echo "Failed: ${FAILURES}"
} > "$SUMMARY_FILE"
echo "  → Summary saved to $SUMMARY_FILE"
