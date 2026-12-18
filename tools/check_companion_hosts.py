#!/usr/bin/env python3
# SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
# SPDX-License-Identifier: MIT
"""Cross-checks `designer_manifest::companion_hosts` against real `attach_*` wiring.

W25-60 and S4-01: the table is the designer's pairing source, and the `attach_*`
methods are the runtime wiring. A companion that gains an attach method (or a host
that gains one) must be named in the table, or the manifest offers a pairing that
does not exist / hides one that does.

Usage:
    python3 tools/check_companion_hosts.py            # verify the table
    python3 tools/check_companion_hosts.py --inject   # mutation self-test
"""

from __future__ import annotations

import pathlib
import re
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import setter_census as sc  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parent.parent
MANIFEST = ROOT / "src/widget/capability/designer_manifest.rs"

SKIP_TYPES = {
    "Widget",
    "Box",
    "Option",
    "Self",
    "String",
    "Arc",
    "Mutex",
    "Rect",
    "Point",
    "ObjectId",
    "Into",
    "None",
    "bool",
    "usize",
    "Dynamic",
}
ATTACH = re.compile(r"pub\s+fn\s+attach_([a-z0-9_]+)\s*\(([^)]*)\)", re.S)
CAMEL = re.compile(r"\b([A-Z][A-Za-z0-9_]*)\b")
ARM = re.compile(r'((?:"[a-z0-9_]+"\s*\|?\s*)+)\s*=>\s*(?:\{\s*)?&\[([^\]]*)\]', re.S)


def snake(name: str) -> str:
    first = re.sub(r"(.)([A-Z][a-z]+)", r"\1_\2", name)
    return re.sub(r"([a-z0-9])([A-Z])", r"\1_\2", first).lower()


def canonical_by_struct() -> dict[str, set[str]]:
    """Map Rust type name -> canonical control name(s) across all packages."""
    result: dict[str, set[str]] = {}

    def add(canonical: str, struct: str | None) -> None:
        if canonical and struct:
            result.setdefault(struct, set()).add(canonical)

    # Core registry via the setter census's own parsers (same source of truth).
    caps = sc.parse_capabilities()
    ctors = sc.parse_constructor_structs()
    for cap_fn, ctor in sc.parse_registrations():
        capability = caps.get(cap_fn)
        if capability:
            add(capability["canonical"], ctors.get(ctor))

    # Package suites / plots: parse capability literals and their create_* constructors.
    for root in (
        ROOT / "crates/rust-widgets-plots/src",
        ROOT / "crates/rust-widgets-suites/src",
        ROOT / "crates/mobile-services/src",
    ):
        if not root.is_dir():
            continue
        for path in sorted(root.rglob("*.rs")):
            text = sc.strip_comments(path.read_text(encoding="utf-8"))
            for match in re.finditer(
                r"fn\s+([a-z0-9_]+_capability)\s*\(\s*\)\s*->\s*WidgetCapability\s*\{", text
            ):
                body = sc.brace_block(text, text.index("{", match.end() - 1))
                canonical = re.search(r'canonical_name\s*:\s*"([^"]+)"', body)
                if not canonical:
                    continue
                name = match.group(1)[: -len("_capability")]
                ctor = re.search(
                    r"fn\s+create_" + re.escape(name) + r"\s*\([^)]*\)\s*->[^{]*\{", text
                )
                if not ctor:
                    continue
                ctor_body = sc.brace_block(text, text.index("{", ctor.end() - 1))
                types = re.findall(
                    r"\b([A-Z][A-Za-z0-9_]*)\s*::\s*(?:new|with_[a-z0-9_]+|default)\b", ctor_body
                )
                if not types:
                    types = re.findall(r"Box::new\(\s*(?:crate::)?([A-Z][A-Za-z0-9_]*)", ctor_body)
                for struct in types:
                    add(canonical.group(1), struct)
    return result


def parse_table() -> dict[str, set[str]]:
    text = sc.strip_comments(MANIFEST.read_text(encoding="utf-8"))
    start = re.search(
        r"pub\s+fn\s+companion_hosts\s*\([^)]*\)\s*->\s*&'static\s*\[&'static\s*str\]\s*\{", text
    )
    if not start:
        raise SystemExit("FAIL could not locate companion_hosts in designer_manifest.rs")
    body = sc.brace_block(text, text.index("{", start.end() - 1))
    table: dict[str, set[str]] = {}
    for left, right in ARM.findall(body):
        companions = re.findall(r'"([a-z0-9_]+)"', left)
        hosts = re.findall(r'"([a-z0-9_]+)"', right)
        for companion in companions:
            table.setdefault(companion, set()).update(hosts)
    return table


def attach_pairs(structs: dict[str, set[str]]) -> list[tuple[str, str, str, str, str]]:
    """Returns (file, host_struct, method, companion_struct, companion_canonical)."""
    pairs = []
    roots = (
        ROOT / "src/widget",
        ROOT / "crates/rust-widgets-plots/src",
        ROOT / "crates/rust-widgets-suites/src",
    )
    for root in roots:
        if not root.is_dir():
            continue
        for path in sorted(root.rglob("*.rs")):
            text = sc.strip_comments(path.read_text(encoding="utf-8"))
            for match in sc.IMPL.finditer(text):
                host = match.group(2)
                try:
                    body = sc.brace_block(text, text.index("{", match.end() - 1))
                except ValueError:
                    continue
                for method in ATTACH.finditer(body):
                    suffix, params = method.group(1), method.group(2)
                    candidates = [c for c in CAMEL.findall(params) if c not in SKIP_TYPES]
                    if not candidates:
                        continue
                    companion = candidates[-1]
                    pairs.append(
                        (
                            str(path.relative_to(ROOT)),
                            host,
                            suffix,
                            companion,
                            snake(companion),
                        )
                    )
    return pairs


def findings(inject: bool = False) -> tuple[list[str], int, int, int]:
    by_struct = canonical_by_struct()
    table = parse_table()
    if inject:
        hosts = table.get("column_chooser")
        if not hosts or "tree_table" not in hosts:
            return ["INJECT self-test: column_chooser does not list tree_table"], 0, 0, 0
        hosts.discard("tree_table")

    known = {name for names in by_struct.values() for name in names}
    problems: list[str] = []
    for companion in sorted(table):
        if companion not in known:
            problems.append(
                f"{companion}: companion_hosts names a control the registry does not export"
            )
        for host in sorted(table[companion]):
            if host not in known:
                problems.append(
                    f"{companion}: companion_hosts names unknown host `{host}`"
                )

    checked = 0
    for path, host_struct, suffix, companion_struct, companion_snake in attach_pairs(by_struct):
        host_canonicals = by_struct.get(host_struct)
        if not host_canonicals:
            continue
        companion_canonicals = by_struct.get(companion_struct) or {companion_snake}
        relevant = (
            any(c in table for c in companion_canonicals)
            or any(h in table for h in host_canonicals)
        )
        if not relevant:
            continue
        checked += 1
        satisfied = any(
            companion in table and any(host in table[companion] for host in host_canonicals)
            for companion in companion_canonicals
        ) or any(
            host in table and any(companion in table[host] for companion in companion_canonicals)
            for host in host_canonicals
        )
        if not satisfied:
            problems.append(
                f"{path}: {host_struct}::attach_{suffix}({companion_struct}) pairs "
                f"{companion_canonicals} with host {host_canonicals}, but companion_hosts "
                "does not state the pair"
            )
    relations = sum(len(hosts) for hosts in table.values())
    return problems, len(table), relations, checked


def main() -> int:
    inject = "--inject" in sys.argv[1:]
    problems, companions, relations, checked = findings(inject=inject)
    if inject:
        if not problems:
            print("FAIL --inject did not produce a finding; the comparison is vacuous")
            return 1
        print(f"injection detected: {problems[0]}")
        return 0
    for problem in problems:
        print(f"FAIL {problem}")
    if problems:
        print(f"check_companion_hosts: FAILED ({len(problems)} finding(s))")
        return 1
    print(
        f"check_companion_hosts: OK ({companions} companion(s), {relations} host relation(s), "
        f"{checked} attach pair(s) agree with companion_hosts)"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
