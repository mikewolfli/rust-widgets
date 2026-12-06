#!/usr/bin/env python3
"""Shape-anchored scan for mechanism words in the public API (principle #52).

# What this gate is for

Principle #52: a public name states the *intent* the caller has in mind, not the
*mechanism* the library happens to use to satisfy it. A caller reading
`bar.set_native(true)` is being told *how* the bar is produced; what the caller
means is "the host bridged this bar to the platform's menu bar", which is why
`set_platform_bridged` exists beside it. A name is the contract, so a mechanism
word in the name is a mechanism leak in the contract.

# Why the scan is anchored to shapes, not prose

`native` and `engine` are honest words in this repository's documentation: the
platform layer really does wrap native handles, and `ViewEngine` really is an
engine. Counting the words in prose would flag thousands of correct comments and
no defects, which is a gate nobody can read. So only *declarations* are scanned —
the text that actually becomes the published surface:

  * `pub fn NAME` / `pub async fn NAME` (and the `const` / `unsafe` / `extern`
    modifiers),
  * `pub struct|enum|trait|type NAME`,
  * `pub const|static NAME`,
  * every `WidgetKind` variant (the enum in `src/widget/kind.rs`).

`pub(crate)`, `pub(super)` and `pub(in …)` are not scanned: they are not the
public API. An inline `#[cfg(test)] mod tests { … }` is not scanned either — a
`pub fn` inside a test module is not part of the published surface — and the scan
stops at the first such module, the same production/test boundary
`tools/check_source_structure.sh` uses.

Exported FFI/JNI symbols (`pub extern "C" fn`, `pub extern "system" fn`) are out
of scope. Their names are not the library's to choose: JNI requires
`Java_<package>_<method>` to mirror a Java `native` method, and the C ABI names
are the published binding surface, so renaming one breaks a caller in another
language. There the mechanism word is the binding's subject, not a leak on the
Rust-facing API.

# The word set

Focused and deliberately small: `native` and `engine`. Both name a mechanism.
Generic words (`backend`, `bridge`, `impl`) are *not* included: inspection showed
they carry intent in this tree (`PlatformBackend` is the layer's subject), and
including them would make the gate noisy enough to ignore. Matching is a
case-insensitive *substring* test on the identifier, so `ViewEngine`,
`NATIVE_METHOD_COUNT` and `set_native_pump` all match.

# The allowlist format

`tools/mechanism_words_allowlist.txt`, one entry per line:

    # a comment; blank lines are ignored
    <path>::<identifier>  <one-line reason>

`<path>` is the repo-relative Rust file (`src/...`) and `<identifier>` is the
declared name. The key and the reason are separated by whitespace (a tab is the
convention). A `WidgetKind` variant is keyed
`src/widget/kind.rs::WidgetKind::<Variant>`.

Every current finding must appear here. A reason beginning with `TODO(debt):`
marks a name that is real debt (it should be renamed) rather than an accepted
exception; anything else records why the word is the name's subject rather than a
leak. The list is bidirectional: an entry that no longer matches a finding is an
error, so a fixed name cannot keep passing on a stale excuse and the list can only
shrink.

# Exit status

0 — every finding is allowlisted and every allowlist entry is still needed.
1 — an unallowlisted finding, a stale allowlist entry, a malformed allowlist, or
    a scan that found no shapes at all (a broken scan must not look like a pass).
"""

from __future__ import annotations

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
SRC = ROOT / "src"
ALLOWLIST = ROOT / "tools" / "mechanism_words_allowlist.txt"
KIND_FILE = SRC / "widget" / "kind.rs"

# The mechanism words this gate starts with. Additions belong in the docstring
# above (with a reason), not silently in the tuple.
WORDS = ("native", "engine")

# `pub` then the item-level modifiers then the item kind then the name.
# `pub(crate)` cannot match: the pattern requires whitespace immediately after
# `pub`, which excludes the parenthesised visibilities. `extern` is deliberately
# not a modifier here, so an ABI-exported symbol is not scanned (see the module
# docstring: its name is fixed by the foreign ABI, not by this library).
DECL = re.compile(
    r"^[ \t]*pub[ \t]+"
    r"(?:(?:async|const|unsafe|default)[ \t]+)*"
    r"(fn|struct|enum|trait|type|const|static)[ \t]+"
    r"([A-Za-z_][A-Za-z0-9_]*)"
)

# The first inline `#[cfg(test)] mod NAME {` ends the production region.
CFG_TEST = re.compile(r"^[ \t]*#\[cfg\([^\]]*\btest\b[^\]]*\)\][ \t]*$")
TEST_MOD = re.compile(r"^[ \t]*mod[ \t]+[A-Za-z_][A-Za-z0-9_]*[ \t]*\{[ \t]*$")

# A `WidgetKind` variant: an indented CamelCase name followed by a comma (an
# optional `= discriminant` is tolerated). Attribute and doc lines do not match.
KIND_ENUM = re.compile(r"^[ \t]*pub[ \t]+enum[ \t]+WidgetKind\b")
VARIANT = re.compile(
    r"^[ \t]+([A-Z][A-Za-z0-9_]*)[ \t]*(?:=[^,){}]+)?,[ \t]*$"
)


class Finding:
    """One public declaration whose name contains a mechanism word."""

    __slots__ = ("key", "path", "line", "kind", "word", "snippet")

    def __init__(
        self,
        key: str,
        path: str,
        line: int,
        kind: str,
        word: str,
        snippet: str,
    ) -> None:
        self.key = key
        self.path = path
        self.line = line
        self.kind = kind
        self.word = word
        self.snippet = snippet


def production_end(lines: list[str]) -> int:
    """Index of the first line of the first inline test module, or len(lines)."""
    for index in range(len(lines) - 1):
        if CFG_TEST.match(lines[index]) and TEST_MOD.match(lines[index + 1]):
            return index
    return len(lines)


def offending_word(identifier: str) -> str | None:
    """The mechanism word inside `identifier`, case-insensitively, or None."""
    lowered = identifier.lower()
    for word in WORDS:
        if word in lowered:
            return word
    return None


def relative(path: pathlib.Path) -> str:
    return path.resolve().relative_to(ROOT).as_posix()


def scan_declarations() -> tuple[list[Finding], int, set[str], list[str]]:
    """Scan `src/**/*.rs` for public declaration shapes."""
    findings: list[Finding] = []
    shapes = 0
    files: set[str] = set()
    errors: list[str] = []

    for path in sorted(SRC.rglob("*.rs")):
        rel = relative(path)
        try:
            lines = path.read_text(encoding="utf-8").splitlines()
        except UnicodeDecodeError as error:
            errors.append(f"{rel}: cannot decode as UTF-8 ({error})")
            continue

        files.add(rel)
        end = production_end(lines)
        for index in range(end):
            match = DECL.match(lines[index])
            if match is None:
                continue
            shapes += 1
            kind, name = match.group(1), match.group(2)
            word = offending_word(name)
            if word is None:
                continue
            findings.append(
                Finding(
                    key=f"{rel}::{name}",
                    path=rel,
                    line=index + 1,
                    kind=kind,
                    word=word,
                    snippet=lines[index].strip(),
                )
            )

    return findings, shapes, files, errors


def scan_widget_kind() -> tuple[list[Finding], int, list[str]]:
    """Scan the `WidgetKind` variant names."""
    findings: list[Finding] = []
    shapes = 0
    errors: list[str] = []

    if not KIND_FILE.is_file():
        errors.append(f"{relative(KIND_FILE)}: missing — the WidgetKind scan has nothing to read")
        return findings, shapes, errors

    rel = relative(KIND_FILE)
    lines = KIND_FILE.read_text(encoding="utf-8").splitlines()

    start = next((i for i, line in enumerate(lines) if KIND_ENUM.match(line)), None)
    if start is None:
        errors.append(f"{rel}: no `pub enum WidgetKind` declaration found")
        return findings, shapes, errors

    # The enum is top-level, so its closing brace is the first line that is only
    # `}`. Restricting the variant scan to that span keeps a nested struct or an
    # unrelated declaration later in the file out of the result.
    end = next(
        (i for i in range(start + 1, len(lines)) if lines[i].rstrip() == "}"),
        len(lines),
    )
    if end == len(lines) and lines[-1].rstrip() != "}":
        errors.append(f"{rel}: the `WidgetKind` enum body is not closed")
        return findings, shapes, errors

    for index in range(start + 1, end):
        match = VARIANT.match(lines[index])
        if match is None:
            continue
        shapes += 1
        name = match.group(1)
        word = offending_word(name)
        if word is None:
            continue
        findings.append(
            Finding(
                key=f"{rel}::WidgetKind::{name}",
                path=rel,
                line=index + 1,
                kind="variant",
                word=word,
                snippet=lines[index].strip(),
            )
        )

    return findings, shapes, errors


def load_allowlist() -> tuple[dict[str, tuple[str, int]], list[str]]:
    """Parse the allowlist. Returns (key -> (reason, line), errors)."""
    entries: dict[str, tuple[str, int]] = {}
    errors: list[str] = []

    if not ALLOWLIST.is_file():
        errors.append(
            f"{relative(ALLOWLIST)}: missing — every finding needs a reasoned entry"
        )
        return entries, errors

    text = ALLOWLIST.read_text(encoding="utf-8")
    for number, raw in enumerate(text.splitlines(), 1):
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        parts = re.match(r"^(\S+)\s+(.*)$", line)
        if parts is None:
            errors.append(
                f"{relative(ALLOWLIST)}:{number}: expected "
                "`<path>::<identifier>  <reason>`"
            )
            continue
        key, reason = parts.group(1), parts.group(2).strip()
        if not key or "::" not in key:
            errors.append(
                f"{relative(ALLOWLIST)}:{number}: `{key}` is not a `<path>::<identifier>` key"
            )
            continue
        if not reason:
            errors.append(
                f"{relative(ALLOWLIST)}:{number}: `{key}` has no reason (a silent exclusion is the defect)"
            )
            continue
        if key in entries:
            errors.append(
                f"{relative(ALLOWLIST)}:{number}: `{key}` is already listed on line "
                f"{entries[key][1]}"
            )
            continue
        entries[key] = (reason, number)

    return entries, errors


def main() -> int:
    decl_findings, decl_shapes, files, errors = scan_declarations()
    kind_findings, kind_shapes, kind_errors = scan_widget_kind()
    errors.extend(kind_errors)

    findings = decl_findings + kind_findings
    shapes = decl_shapes + kind_shapes

    if shapes == 0:
        errors.append(
            "the scan matched no public shapes at all — an empty scan must not pass"
        )

    allow, allow_errors = load_allowlist()
    errors.extend(allow_errors)

    # A key can occur more than once (an item compiled under two `cfg`s); the
    # allowlist is keyed by name, so report each distinct name once.
    unique: dict[str, Finding] = {}
    for finding in findings:
        unique.setdefault(finding.key, finding)

    unallowlisted = [key for key in unique if key not in allow]
    stale = [key for key in allow if key not in unique]
    debt = [key for key, (reason, _) in allow.items() if reason.startswith("TODO(debt):")]
    allowlisted = len(unique) - len(unallowlisted)

    print(
        f"check_public_api_mechanism_words: word set = {', '.join(WORDS)} "
        f"(case-insensitive, substring of the identifier)"
    )

    for key in sorted(unallowlisted):
        finding = unique[key]
        print(
            f"❌ {finding.path}:{finding.line}  {finding.snippet}  "
            f"[mechanism word: {finding.word}]"
        )
        print(
            f"   rename the {finding.kind} to state the intent, or add "
            f"`{key}` with a reason to {relative(ALLOWLIST)}"
        )

    for key in sorted(stale):
        _, number = allow[key]
        print(
            f"❌ stale allowlist entry at {relative(ALLOWLIST)}:{number}: `{key}` "
            "no longer matches a public shape — remove it (the list may only shrink)"
        )

    for error in errors:
        print(f"❌ {error}")

    if debt:
        print(f"⚠️  {len(debt)} entry(ies) are recorded as TODO(debt):")
        for key in sorted(debt):
            print(f"   {key}")

    print(
        f"SUMMARY scanned={shapes} findings={len(unique)} allowlisted={allowlisted} "
        f"unallowlisted={len(unallowlisted)} stale={len(stale)} debt={len(debt)}"
    )
    print(
        f"check_public_api_mechanism_words: scanned {shapes} public shape(s) across "
        f"{len(files)} source file(s); {len(unique)} finding(s), {allowlisted} allowlisted, "
        f"{len(unallowlisted)} unallowlisted"
        + (f", {len(debt)} TODO(debt)" if debt else "")
    )

    if unallowlisted or stale or errors:
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
