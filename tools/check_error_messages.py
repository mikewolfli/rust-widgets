"""Sweeps the crate for error messages and reports the ones that are not actionable.

# rw-report-only

This file is a report, not a gate: it has no wrapper and no exit-1 verdict by design (see the
closing paragraph). `check_gates_are_worth_running.sh` reads this marker rather than treating the
missing wrapper as an orphan (W8-12).

`docs/plans/TODO.md` asks to "ensure all error messages are user-friendly and
actionable". As written that can neither pass nor fail, so it is restated as a
checkable rule (principle #4) — an error a *caller* can see must do both of these:

1. **Name the input that failed.** The specific value, path, or identifier, so the
   reader does not have to guess which call site rejected it.
2. **State the expected form.** What the input should have looked like, or what the
   reader can do next.

A message that only names the *operation* ("parse failed", "invalid configuration")
satisfies neither, and is what this looks for. This is a report, not a gate: a
message can be terse and still be correct, and deciding that is a human judgement.
The output is grouped so the judgement can be made in one pass.

# What counts as a user-facing message

Only strings that leave the crate as an error:

* the argument of `Err(...)`, including `Err(format!(...))`;
* the payload of `Result::err`-side constructors, e.g. `map_err(|_| "...")`;
* `.expect("...")` / `.expect(&format!(...))` — these panic, and the message is what a
  user or a bug report sees.

Deliberately **not** counted: `assert!` messages and `#[should_panic]` strings (test
fixtures), and prose inside doc comments (examples the reader is meant to copy). An
earlier version matched any string near an error-ish word and reported 1163 "problems",
almost all of them test assertions — a report nobody would act on.

Usage: tools/check_error_messages.py [--verbose] [--json | --baseline-out PATH]

The default output is the human report described above. `--json` writes the same
findings as machine-readable JSON instead, with one entry per (file, message) pair and
an occurrence count, and no line numbers: lines shift whenever code above a message
changes, so a line-anchored fingerprint cannot be a stable baseline. That shape is what
`tools/check_error_messages_ratchet.sh` freezes (B32-S8-04).
"""

from __future__ import annotations

import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
# W25-110: scan the root crate and the nested packages, not only `src/`, so the
# unactionable-message ratchet covers the whole shipped Rust surface.
SCAN_ROOTS = (
    ROOT / "src",
    ROOT / "crates" / "rust-widgets-suites" / "src",
    ROOT / "crates" / "rust-widgets-icons" / "src",
    ROOT / "crates" / "rust-widgets-font" / "src",
    ROOT / "crates" / "rust-widgets-cli" / "src",
    ROOT / "crates" / "rust-widgets-plots" / "src",
    ROOT / "crates" / "mobile-services" / "src",
)


# A string literal that becomes an error the crate returns or panics with.
LEAVES_THE_CRATE = re.compile(
    r"""(?:
        \bErr\(\s*(?:format!\(|&?format!\(|String::from\(|\.into\(\)|)?
      | \bmap_err\(\s*\|[^|]*\|\s*(?:format!\(|String::from\()?
      | \bok_or_else\(\s*\|[^|]*\|\s*(?:format!\()?
      | \bexpect\(\s*
      | \bunwrap_or_else\(\s*\|\s*\|\s*panic!\(\s*
    )""",
    re.VERBOSE,
)
MESSAGE = re.compile(r"""["'](?P<message>[^"']{4,200})["']""")
# A Rust string literal, including the `'` characters that appear *inside* it.
# `["']([^"']{4,200})["']` cannot match `"muxer '{name}' could not ..."`: it stops at the
# closing quote of the inner `{name}`, so the message is reported as the fragment
# `muxer ` alone — which then looks like it names nothing. Accepting a `{...}`
# interpolation as part of the body is what lets the scanner see the whole message.
STRING_LITERAL = re.compile(r'"(?P<message>(?:\\.|\{[^"{}]*\}|[^"\\]){4,400})"')

# Names a concrete value, location, or domain term the reader can act on.
#
# A quoted interpolation counts: `'{encoder_name}' is not an audio encoder` names the
# offending value as clearly as `unsupported encoder '{name}'` does, so the pattern
# accepts a `{…}` reference even when the surrounding word is generic. Also accepts a
# bare domain noun, which tells the reader *what* was rejected when there is exactly one
# candidate in context (`No audio frames found in MP3 data`).
NAMES_INPUT = re.compile(
    r"""\{|\b0x|/|_|'\{"""
    r"""|\b(?:path|file|url|line|column|index|offset|key|name|id|field|
    type|range|value|argument|parameter|input|spec|format|size|width|height|
    utf-?8|http|json|csv|xml|wav|png|mp3|pcm|color|widget|event|signal|timer|
    cookie|domain|printer|page|font|image|asset|backend|feature|channel|rate|
    device|stream|codec|encoder|decoder|buffer|thread|socket|port|host)\b""",
    re.IGNORECASE | re.VERBOSE,
)
# States what is expected, or what the reader should do.
STATES_EXPECTATION = re.compile(
    r"""\b(?:must|should|expected|expects|requires?|cannot|can't|unsupported|
    not\s+supported|at\s+least|at\s+most|between|greater|less\s+than|non-?empty|
    instead|try\s|use\s|set\s|provide|specify|check|ensure|valid|invalid|only|either|
    misalign|truncat|missing|overflow|underflow|too\s+(?:large|small|long|short)|over)\b""",
    re.IGNORECASE | re.VERBOSE,
)


def strip_non_production(source: str) -> str:
    """Blanks out test code and doc comments, keeping line numbers intact.

    Line numbers must survive so a finding points at a real location, so removed text is
    replaced by blank space rather than deleted.

    Handles an inline `#[cfg(test)] mod ... { ... }`; a whole-file test module is handled
    by the caller, which knows the path (see `is_test_file`).
    """
    out = []
    in_test_module = False
    depth = 0
    for line in source.split("\n"):
        stripped = line.strip()
        if not in_test_module and re.match(r"^#\[cfg\([^]]*\btest\b[^]]*\)\]$", stripped):
            in_test_module = True
            out.append("")
            continue
        if in_test_module:
            depth += line.count("{") - line.count("}")
            out.append("")
            if depth <= 0 and "{" in line:
                in_test_module = False
            continue
        if stripped.startswith("///") or stripped.startswith("//!"):
            out.append("")
            continue
        out.append(line)
    return "\n".join(out)


# `.expect("...")` on a lock or channel: an invariant failure, not a user-facing message.
# `Mutex::lock()` returns `Err` only when another thread panicked while holding it, and
# the `expect` text is a bug-report breadcrumb rather than something a caller can act on.
# The convention is standard enough that flagging it would mean hundreds of entries whose
# only correct resolution is "leave it alone".
INVARIANT_EXPECT = re.compile(
    r"""(?:lock|mutex|rwlock|poisoned|channel|receiver|sender|send|recv|join|
    poisoned_call|as_str|to_str)\b""",
    re.IGNORECASE | re.VERBOSE,
)

# A literal the code itself constructs and then unwraps: `from_ymd_opt(1900, 1, 1)`,
# `with_day(1)`, `Layout::from_size_align(capacity, 8)`. These `expect("...")` calls
# cannot fail for any *input a caller can supply* — refusing them is a compiler-level
# impossibility, and the text exists to explain that impossibility in a crash trace.
# Treating them as user-facing messages asks for information the caller cannot use,
# which is why this file reports them separately instead of as findings.
INVARIANT_CONSTRUCT = re.compile(
    r"""(?:from_ymd_opt|with_day|with_month|from_size_align|from_secs|
    from_millis|from_nanos|new_with_defaults|NonZeroU\d+::new)\s*\(""",
    re.VERBOSE,
)


def is_test_file(path: Path) -> bool:
    """Whether the whole file is test code.

    A `mod tests;` declaration is gated on `test`, but the module body lives in its own
    file, so no inline gate marks it. Built as `src/pdf/tests.rs`. These files hold most
    of the `.expect("page exists")`-style strings, and a report dominated by test
    fixtures is one nobody reads.
    """
    name = path.name
    return name in {"tests.rs", "test.rs"} or name.endswith("_tests.rs")


def first_literal_in_call(source: str, start: int, anchor_text: str) -> str | None:
    """The first string literal inside the call whose `(` the anchor ended after.

    The old collector searched only the anchor's physical line. rustfmt legitimately wraps a
    long argument (`Err(String::from(\n "..."))`), and a wrapped literal then vanished from
    the report — the message was neither fixed nor counted, which is the one outcome a gate
    must never produce. This walks the call instead: it starts at the delimiter depth the
    anchor already consumed and returns the first double-quoted literal before the call
    closes. Bounded, and it stops at a statement terminator so it cannot drift into the next
    expression.
    """
    depth = anchor_text.count("(") - anchor_text.count(")")
    if depth <= 0:
        depth = 1
    i = start
    limit = min(len(source), start + 4000)
    while i < limit:
        c = source[i]
        if c == '"':
            j = i + 1
            body: list[str] = []
            while j < len(source):
                cj = source[j]
                if cj == "\\":
                    body.append(source[j : j + 2])
                    j += 2
                    continue
                if cj == '"':
                    break
                body.append(cj)
                j += 1
            literal = "".join(body)
            if literal:
                return literal
            i = j + 1
            continue
        if c == "(":
            depth += 1
        elif c == ")":
            depth -= 1
            if depth <= 0:
                return None
        elif c == ";" and depth == 1:
            return None
        i += 1
    return None


def collect(source: str) -> list[tuple[int, str, str]]:
    """Returns `(line_number, message, anchor)` for every error message that escapes."""
    found = []
    for anchor in LEAVES_THE_CRATE.finditer(source):
        message = first_literal_in_call(source, anchor.end(), anchor.group(0))
        if message is None:
            line_end = source.find("\n", anchor.end())
            window = source[anchor.end() : line_end if line_end > 0 else len(source)]
            fallback = MESSAGE.search(window)
            message = fallback.group("message") if fallback else None
        if message is None:
            continue
        line = source.count("\n", 0, anchor.start()) + 1
        found.append((line, message, anchor.group(0)))
    return found


def normalise(message: str) -> str:
    """The stable half of a fingerprint: whitespace runs collapse to one space.

    Re-wrapping a literal (rustfmt, a rename that shortens a line) must not read as a
    new finding, and line numbers are excluded for the same reason — every insertion
    above a message would otherwise move it and break the baseline.
    """
    return " ".join(message.split())


def findings_payload(scanned: int, panics: int, incomplete: list[tuple[str, int, str, list[str]]]) -> dict:
    """Groups `incomplete` by (file, normalised message) with an occurrence count."""
    grouped: dict[tuple[str, str], dict] = {}
    for name, _line, message, missing in incomplete:
        key = (name, normalise(message))
        entry = grouped.get(key)
        if entry is None:
            grouped[key] = {
                "file": name,
                "message": key[1],
                "count": 1,
                "missing": sorted(set(missing)),
            }
        else:
            entry["count"] += 1
            entry["missing"] = sorted(set(entry["missing"]) | set(missing))
    return {
        "schema": 1,
        "scanned_total": scanned,
        "invariant_panics_skipped": panics,
        "finding_total": len(incomplete),
        "findings": [grouped[key] for key in sorted(grouped)],
    }


def emit_machine_readable(payload: dict) -> int:
    """Handles `--json` and/or `--baseline-out PATH`; the default report is untouched."""
    text = json.dumps(payload, indent=2, ensure_ascii=False) + "\n"
    if "--json" in sys.argv:
        sys.stdout.write(text)
    if "--baseline-out" in sys.argv:
        index = sys.argv.index("--baseline-out")
        if len(sys.argv) <= index + 1:
            print("--baseline-out needs a PATH", file=sys.stderr)
            return 2
        target = Path(sys.argv[index + 1])
        target.write_text(text, encoding="utf-8")
        print(
            f"wrote {target} ({payload['finding_total']} finding(s) across "
            f"{len(payload['findings'])} key(s))"
        )
    return 0


def main() -> int:
    verbose = "--verbose" in sys.argv
    incomplete: list[tuple[str, int, str, list[str]]] = []
    total = 0
    invariant_panics = 0

    for scan_root in SCAN_ROOTS:
        if not scan_root.is_dir():
            continue
        for path in sorted(scan_root.rglob("*.rs")):
            if is_test_file(path):
                continue
            production = strip_non_production(path.read_text(encoding="utf-8"))
            for line, message, anchor in collect(production):
                if INVARIANT_EXPECT.search(message):
                    continue
                # `.expect(...)` immediately after constructing a value from literals is a
                # documented impossibility, not a message a caller acts on.
                if anchor.startswith("expect") and INVARIANT_CONSTRUCT.search(production):
                    context_line = production.split("\n")[line - 1]
                    invariant_panics += 1
                    del context_line
                    continue
                total += 1
                missing = []
                if not NAMES_INPUT.search(message):
                    missing.append("does not name the input")
                if not STATES_EXPECTATION.search(message):
                    missing.append("does not state the expected form")
                if missing:
                    incomplete.append((str(path.relative_to(ROOT)), line, message, missing))

    if "--json" in sys.argv or "--baseline-out" in sys.argv:
        return emit_machine_readable(findings_payload(total, invariant_panics, incomplete))

    print(f"Scanned {total} error message(s) that leave the crate from src/ and crates/.")
    print(f"{len(incomplete)} do not satisfy both parts of the rule.")
    if invariant_panics:
        print(
            f"{invariant_panics} invariant `.expect(...)` panic(s) skipped: they can only be "
            f"reached by a bug in the crate, not by caller input."
        )
    print()

    if incomplete:
        by_file: dict[str, list[tuple[int, str, list[str]]]] = {}
        for name, line, message, missing in incomplete:
            by_file.setdefault(name, []).append((line, message, missing))
        for name, entries in sorted(by_file.items()):
            print(f"{name}  ({len(entries)})")
            shown = entries if verbose else entries[:5]
            for line, message, missing in shown:
                print(f"  {line}: {message[:100]}")
                print(f"      -> {'; '.join(missing)}")
            if not verbose and len(entries) > 5:
                print(f"  ... and {len(entries) - 5} more (--verbose for all)")
            print()

    print("This is a report, not a gate: every entry still needs a human decision.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
