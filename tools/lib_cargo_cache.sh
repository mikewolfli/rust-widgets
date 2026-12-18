#!/usr/bin/env bash
# SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
# SPDX-License-Identifier: MIT
#
# ============================================================================
# lib_cargo_cache.sh — run a `cargo` verification step once per build identity
# ============================================================================
# # The problem this solves
#
# `tools/run_all_gates.sh` walks every `tools/check_*.sh`, and several of them need the *same*
# compilation. Measured statically across the tree: `cargo check --features mini` is run by four
# gates, `--features embedded` by five, `--features desktop` by fourteen. `cargo`'s own target-dir
# cache cannot help, because a different feature set is a **different compilation unit** — so a
# full sweep recompiles the same configuration over and over. That is the "every run takes
# forever" report, and the fix is to make the second caller reuse the first caller's answer.
#
# # ⚠️ The one thing this must never do
#
# A cache that returns a stale answer makes a gate pass for code it never looked at, and unlike an
# ordinary false green it is **invisible**: the output says the step ran and succeeded. So the key
# is built from everything that can change a compilation's verdict:
#
#   * the exact `cargo` argv (feature set, targets, profile flags);
#   * `Cargo.lock` (dependency graph);
#   * `Cargo.toml` (feature definitions — a `features` edit changes what a flag means);
#   * the toolchain version (`rustc -Vv`);
#   * the exported environment, since Cargo, compiler, and test behavior can be configured there;
#   * a digest of the source tree (`src/`, `examples/`, `tests/`, `benches/`) **without** the build
#     directory.
#
# Keying on the source digest is what makes this safe rather than merely fast: touching a source
# file changes the key, so the step reruns. The cache is therefore not "skip the work", it is
# "don't repeat work that provably has the same inputs".
#
# # What it is NOT
#
# It is not a way to make a gate check less. Only successful results are cached; failures and
# timeouts are always rerun so a transient failure cannot become a persistent verdict. A cache hit
# replays the successful output. `--no-cache` (or `RW_GATE_NO_CACHE=1`) bypasses it, which is how
# you debug a step you do not trust.
#
# # `rw_cargo_cached` is for **pure** steps only — a generator must not use it
#
# The cache stores an exit status and the two output streams. Replaying them is indistinguishable
# from re-running the command **except for side effects**, which a replay does not perform. That is
# fine for every step this file was written for (`check`, `test`, `clippy` — they write only inside
# `target/`), and it is a real defect for a step that writes into the working tree.
#
# Measured: `tools/check_generated_sources.sh` calls `designer_generate` through this cache, and
# `designer_generate` **writes** `examples/generated_project/src/generated/*.rs`. Its
# `REGENERATE_IN_PLACE` does `rm -rf $dir` and then runs the generator. On a cache hit the generator
# never runs, so the directory is left **deleted** and the next step reports "commits no generated
# source" — a false failure caused entirely by the cache, and one that only appears once the cache
# is warm. `RW_GATE_NO_CACHE=1` hid it, which is why it survived until the cache was populated.
#
# The rule: a step whose purpose is to *produce* files must not be cached. Run it directly (or with
# `RW_GATE_NO_CACHE=1` in scope) so the side effect actually happens.
#
# # Usage
#
#   . "$ROOT_DIR/tools/lib_cargo_cache.sh"
#   rw_cargo_cached check --no-default-features --features mini --all-targets
#
# Exit status is the cargo invocation's own, or 124 when the bound fired.

# `rw_run_bounded` (and its default budget) comes from `tools/lib_timeout.sh`. Sourced here so
# this file's own probes (`rustc -Vv`) are bounded whether or not the caller sourced the timeout
# helper first; sourcing it twice is harmless because it only defines functions and a default.
# shellcheck source=tools/lib_timeout.sh
. "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/lib_timeout.sh"

# Where the cache lives. Inside `target/` so `cargo clean` removes it too, and so it is already
# excluded from the source digest below.
#
# # Why the directory is created eagerly
#
# `target/` may not exist yet on a fresh checkout, and a cache that assumed it did would fail on
# the first run rather than helping. Creating both levels up front is also what makes the entry
# writes below unconditional — a partially-created cache is worse than no cache, because the hit
# test would find one file of an entry and report a verdict that was never computed.
RW_CACHE_DIR="${RW_CACHE_DIR:-target/gate-cache}"
mkdir -p "$RW_CACHE_DIR" 2>/dev/null || true

# Set RW_GATE_NO_CACHE=1 to bypass (debugging a step whose result you distrust).
RW_GATE_NO_CACHE="${RW_GATE_NO_CACHE:-0}"

# The `cargo` this cache drives. `check_profile_builds.sh` documents a `CARGO`
# override, so the cache must honour it rather than quietly running the default
# binary on a cache miss and replaying it on a hit.
RW_CACHE_CARGO="${CARGO:-cargo}"

# Exported variables the *gate harness* owns, which must not take part in the key.
#
# # Why this exists — the measured failure
#
# The environment digest used to cover every exported variable, which is correct
# but made the key depend on things no compiler ever reads. `run_all_gates.sh`
# explicitly tells a developer to raise its budgets from the environment
# (`RW_GATE_TIMEOUT`, `RW_RUN_TIMEOUT`), so following that advice invalidated
# **every** cached step: a repeat run recompiled the whole tree and looked like a
# hang. Measured on this tree, with an identical argv digest and an identical
# source digest, `_rw_cache_key check --lib` returned
#
#   9ba3…/c93b…/5e3e…   no override
#   9ba3…/e50e…/5e3e…   RW_RUN_TIMEOUT=7200
#   9ba3…/8668…/5e3e…   RW_GATE_TIMEOUT=1200
#
# — three keys for one compilation. Only the middle line differed, and it is the
# *environment* line. That is the whole reason a warm tree still took an hour.
#
# # Why the list is exact names rather than `RW_*`
#
# A prefix match would also drop variables a test legitimately reads
# (`RW_PRINT_BACKEND` in `src/print/print_impl.rs`, `RW_WL_COPY` in the Wayland
# tests), and would make an unrelated export silently reuse a verdict it should
# not. `RW_CACHE_HARNESS_ENV` below is unexported, so it never appears in the
# digest itself; `tools/test_cargo_cache.sh` pins both halves of the rule — a
# harness knob must *not* change the key, an arbitrary exported variable must.
RW_CACHE_HARNESS_ENV=" RW_GATE_TIMEOUT RW_RUN_TIMEOUT RW_CACHE_DIR RW_GATE_NO_CACHE "

# The digest of everything that can change a compilation's verdict.
#
# `git hash-object` is not used: the tree is often dirty while gates run, and a cache that only
# worked on a clean checkout would be useless exactly when it is most wanted. A content digest
# over the whole build surface (minus build output and local tooling) is both correct and cheap.
#
# `_rw_source_digest` prints one hex string. It is deliberately tolerant of a missing directory
# (a stripped checkout may have no `benches/`), because a cache key that errors is worse than a
# cache key that is merely conservative.
_rw_source_digest() {
  # Hash the entire build surface: every source file, embedded asset
  # (`include_bytes!`/`include_str!` .ttf/.json/.svg payloads), manifest, build
  # script, cargo config, declared `tools/` target, test fixture and committed
  # snapshot. Anything that can change a `cargo check`/`test`/`clippy` verdict
  # must invalidate the key. The earlier version hashed only `.rs`/`.toml` under
  # src/examples/tests/benches plus a few root manifests, so a change to
  # `build.rs`, `.cargo/config.toml`, a `tools/` target, an embedded `.ttf`, a
  # `language/*.json`, a theme file or a snapshot replayed a stale verdict.
  #
  # `target` (which holds this very cache), `.git` and `.venv` are pruned so the
  # digest does not chase build output or a developer's local venv. `find | sort`
  # makes the digest independent of directory iteration order.
  #
  # `.xwin-cache` is pruned for the same reason, and it is not a hypothetical: the
  # directory had come back (an `xwin` run whose working directory was this
  # repository — nothing in the tree reads it), and `.gitignore` already documented
  # it as "downloaded .msi/.cab/.vsix blobs, **not source**". It is a 1 GB download
  # cache, and the digest is computed *before* the cache lookup, so every step of
  # every gate that sources this file paid for it. The SDK that actually reaches the
  # compiler is the *splat*, an external path (`XWIN_SPLAT` / `~/xwin-splat`) whose
  # location is already part of the key through the exported environment, so nothing
  # about a verdict is lost by skipping this cache. Keep this list in step with the
  # "not source" entries in `.gitignore`; a new cache directory left out of it is a
  # per-step cost, not a correctness bug.
  # Hash only build inputs. The earlier version walked every file in the tree, including
  # `docs/`, `cookbook/`, `.github/`, `skills/` and the gate scripts themselves. That made
  # every documentation or tooling edit invalidate the whole cache and re-run dozens of
  # unchanged cargo steps, and it made each cache lookup hash tens of megabytes of prose
  # and books. `docs/` and `cookbook/` can never affect a cargo verdict; the few root
  # documents some tests transcribe are listed explicitly.
  #
  # Kept in the key: manifests/lockfiles/build script/config, all Rust sources and
  # fixtures (`src`, `crates`, `examples`, `tests`, `benches`, `demo`), embedded language
  # data, committed snapshots, and the crate's declared `tools/*.rs` targets.
  local list
  list="$({
    find src crates examples tests benches demo language snapshots \
      -name target -prune -o -type f -print 2>/dev/null
    find tools -maxdepth 1 -type f -name '*.rs' -print 2>/dev/null
    for file in Cargo.toml Cargo.lock build.rs rustfmt.toml clippy.toml \
      .cargo/config.toml README.md README.zh-CN.md CHANGELOG.md docs/MIGRATION_GUIDE.md; do
      [ -f "$file" ] && printf '%s\n' "$file"
    done
  } | LC_ALL=C sort)"
  {
    # The names are part of the digest, so a rename invalidates the key even when no
    # byte of content changed.
    printf '%s\n' "$list"
    # ...and the contents arrive through **one** `xargs` batch rather than one `cat`
    # per file. That per-file `cat` was the whole cost of this function: a fork+exec
    # per file measured ~2 ms on macOS, i.e. ~4 s for this tree's ~1900 files, paid by
    # every `rw_cargo_cached` call whether it then hit or missed the cache. The
    # filename split is by newline, which the previous `find -print` form assumed too;
    # `sort -z` (which would make it exact) is not on every host this repo builds on.
    printf '%s\n' "$list" | tr '\n' '\0' | xargs -0 cat 2>/dev/null
  } | _rw_digest_stream
}

# A content digest, with the algorithm chosen by what the host actually has.
#
# `shasum -a 256` and `sha256sum` are not both present on every host (`lib_timeout.sh` records the
# same class of problem for GNU `timeout`), and a missing hasher that silently degraded to
# "constant" would make every key identical — the one failure mode this file exists to prevent. So
# a missing hasher is a hard error, not a fallback to something weaker.
_rw_digest_stream() {
  if command -v shasum >/dev/null 2>&1; then
    shasum -a 256 | awk '{print $1}'
  elif command -v sha256sum >/dev/null 2>&1; then
    sha256sum | awk '{print $1}'
  else
    echo "lib_cargo_cache: no sha256 tool (shasum / sha256sum) on this host; refusing to run" >&2
    return 3
  fi
}

# The full cache key for a cargo argv: toolchain + argv + environment + source digest.
#
# # Why this prints with `printf` rather than relying on the last command's status
#
# A function used as `key="$(f)"` inherits whatever status its last command produced, and callers
# here test it with `if ! key="$(...)"`. The last command is a pipe (`… | _rw_digest_stream`), and
# under `set -o pipefail` a pipe's status is the rightmost **non-zero** one — so a hasher that
# exits 0 still yields a non-zero function status whenever `find` reports a missing directory or
# `while read` hits EOF oddly. That made every call look like a failure and silently sent the
# caller down its uncached path, which is why the first version never cached anything. Ending on a
# `printf` makes the status depend only on the printf.
_rw_cache_key() {
  local toolchain nightly_toolchain
  # `rustc -Vv` rather than `cargo -V`: the compiler is what produces the artifacts.
  # Bounded: this runs on every `rw_cargo_cached` call, so an unbounded probe here would
  # hang every gate that uses the cache (principle #58).
  toolchain="$(rw_run_bounded 120 rustc -Vv 2>/dev/null | tr '\n' ' ')"
  # A `+nightly` invocation (Redox's `-Z build-std`) uses a different compiler than the
  # default `rustc`; keying only the default would replay a result after a nightly bump.
  nightly_toolchain="$(rw_run_bounded 120 rustc +nightly -Vv 2>/dev/null | tr '\n' ' ')"
  # The cargo binary is part of the identity: a different one can resolve a
  # different compiler, wrapper or default profile even when `rustc -Vv` matches.
  local argv_digest
  argv_digest="$(printf '%s\n%s\n%s\n%s\n' "$RW_CACHE_CARGO" "$toolchain" "$nightly_toolchain" "$*" | _rw_digest_stream)"
  local environment_digest
  environment_digest="$(_rw_environment_digest)"
  local source_digest
  source_digest="$(_rw_source_digest)"
  printf '%s\n%s\n%s\n' "$argv_digest" "$environment_digest" "$source_digest"
}

# The digest of the environment variables that can affect a build.
#
# # Why this is a function instead of an inline `$( … )`
#
# The exact-match test `case … in *" $name "*)` — a quoted word inside a command substitution —
# is a bash 3.2 parse error (macOS's `/bin/bash`): the shell reads the quote as opening a string
# that never closes and rejects the whole file. Moving the loop into a function keeps the same
# semantics (the harness list is space-padded so `HOME` cannot match `HOMEDIR`) while the pattern
# sits outside a command substitution, where bash 3.2 parses it correctly.
_rw_environment_digest() {
  local name
  while IFS= read -r name; do
    # Harness-owned knobs do not affect the verdict of a compilation; see
    # `RW_CACHE_HARNESS_ENV` above for what including them cost.
    case "$RW_CACHE_HARNESS_ENV" in
      *" $name "*) continue ;;
    esac
    printf '%s=%q\n' "$name" "${!name}"
  done < <(compgen -e) | LC_ALL=C sort | _rw_digest_stream
}

# rw_cargo_cached <seconds> <cargo args…>
#
# Runs cargo under a wall-clock bound, reusing a previous successful result when the key matches.
# Prints the captured output to stdout and stderr so a cache hit remains auditable.
rw_cargo_cached() {
  local budget="${1:-900}"
  shift || true
  if [ "$#" -eq 0 ]; then
    echo "rw_cargo_cached: no cargo arguments given" >&2
    return 2
  fi

  if [ "$RW_GATE_NO_CACHE" = "1" ]; then
    rw_run_bounded "$budget" "$RW_CACHE_CARGO" "$@"
    return $?
  fi

  local key
  if ! key="$(_rw_cache_key "$@")"; then
    echo "rw_cargo_cached: could not compute a cache key; running uncached" >&2
    rw_run_bounded "$budget" "$RW_CACHE_CARGO" "$@"
    return $?
  fi
  # A key is three lines (argv, environment, and source digests); join it for the filename.
  local slug
  slug="$(printf '%s' "$key" | tr '\n' '-')"

  local entry="$RW_CACHE_DIR/$slug"
  if [ -f "$entry.status" ]; then
    # A hit: replay both streams and return the stored status. Replaying rather than staying
    # silent is what keeps a cached run auditable — a reviewer reading the gate log sees the same
    # lines a cold run prints.
    [ -f "$entry.out" ] && cat "$entry.out"
    [ -f "$entry.err" ] && cat "$entry.err" >&2
    local cached_status
    cached_status="$(cat "$entry.status")"
    echo "  (cargo result reused from cache: $RW_CACHE_CARGO $*)" >&2
    return "$cached_status"
  fi

  mkdir -p "$RW_CACHE_DIR"
  # Write to temp files and rename, so a step killed by its own bound cannot leave a
  # half-written entry that a later run would read as a verdict.
  #
  # Two separate `mktemp` calls rather than one plus a suffix: asking `mktemp` for
  # `name.XXXXXX.out` creates only `name.XXXXXX.out`'s directory entry semantics once, and the
  # `mv` below then moved a file the redirection had never created — the first version failed with
  # `cat: …/.pending.XXXXXX.out: No such file or directory` on the **second** cargo step of the
  # gate, which is exactly the kind of bug a rewrite must be run, not reviewed, to find.
  local tmp_out tmp_err
  tmp_out="$(mktemp "$RW_CACHE_DIR/.pending-out.XXXXXX")"
  tmp_err="$(mktemp "$RW_CACHE_DIR/.pending-err.XXXXXX")"

  local status=0
  rw_run_bounded "$budget" "$RW_CACHE_CARGO" "$@" >"$tmp_out" 2>"$tmp_err" || status=$?

  cat "$tmp_out"
  cat "$tmp_err" >&2

  # Any failure can be transient (lock contention, resource pressure, flaky tests), so only
  # persist successful verification results. A timeout must never prevent the next run from
  # actually checking the inputs again.
  if [ "$status" -ne 0 ]; then
    rm -f "$tmp_out" "$tmp_err"
    return "$status"
  fi

  mv "$tmp_out" "$entry.out"
  mv "$tmp_err" "$entry.err"
  printf '%s\n' "$status" > "$entry.status"
  return "$status"
}

# rw_cargo_cached_failure <seconds> <extended-regex> <cargo args…>
#
# For a gate whose *expected* verdict is a compile failure it then inspects (the
# compile-fail probe in `check_view_platform_gate.sh`). `rw_cargo_cached` never stores a
# non-zero result because a normal gate's failure can be transient; here the failure IS
# the answer, but only when the output matches the caller's regex. A failure that does
# not match is run again next time and never replayed as the expected verdict.
rw_cargo_cached_failure() {
  local budget="${1:-900}"
  local pattern="${2:-}"
  shift 2 || true
  if [ "$#" -eq 0 ] || [ -z "$pattern" ]; then
    echo "rw_cargo_cached_failure: usage: <seconds> <regex> <cargo args…>" >&2
    return 2
  fi
  if [ "$RW_GATE_NO_CACHE" = "1" ]; then
    rw_run_bounded "$budget" "$RW_CACHE_CARGO" "$@"
    return $?
  fi
  local key
  if ! key="$(_rw_cache_key "$@")"; then
    echo "rw_cargo_cached_failure: could not compute a cache key; running uncached" >&2
    rw_run_bounded "$budget" "$RW_CACHE_CARGO" "$@"
    return $?
  fi
  local slug entry
  slug="$(printf '%s' "$key" | tr '\n' '-')-expect-failure"
  entry="$RW_CACHE_DIR/$slug"
  if [ -f "$entry.status" ]; then
    [ -f "$entry.out" ] && cat "$entry.out"
    [ -f "$entry.err" ] && cat "$entry.err" >&2
    local cached_status
    cached_status="$(cat "$entry.status")"
    echo "  (expected cargo failure reused from cache: $RW_CACHE_CARGO $*)" >&2
    return "$cached_status"
  fi
  mkdir -p "$RW_CACHE_DIR"
  local tmp_out tmp_err
  tmp_out="$(mktemp "$RW_CACHE_DIR/.pending-out.XXXXXX")"
  tmp_err="$(mktemp "$RW_CACHE_DIR/.pending-err.XXXXXX")"
  local status=0
  rw_run_bounded "$budget" "$RW_CACHE_CARGO" "$@" >"$tmp_out" 2>"$tmp_err" || status=$?
  cat "$tmp_out"
  cat "$tmp_err" >&2
  if [ "$status" -ne 0 ] && grep -Eq -- "$pattern" "$tmp_out" "$tmp_err"; then
    mv "$tmp_out" "$entry.out"
    mv "$tmp_err" "$entry.err"
    printf '%s\n' "$status" > "$entry.status"
  else
    rm -f "$tmp_out" "$tmp_err"
  fi
  return "$status"
}
