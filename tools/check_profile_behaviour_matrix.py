#!/usr/bin/env python3
# SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
# SPDX-License-Identifier: MIT
"""Gate + generator: the profile x behaviour matrix for every `WidgetKind` (B32-S3-10 / F-08).

# The defect class this closes

`WidgetKind` has 231 variants and two thirds of them are `#[cfg(widgets_unstripped)]`. Three
different profile classes therefore see three different enums, three different naming paths and
three different constructor surfaces, and a change that is green in one class can leave another
half-implemented (F-08). Concretely: `canonical_name_for_kind` — the *only* name source for a
build that ships the widget set without the capability registry (`android` without a device
profile) — had a `_ => ""` arm while its own documentation claimed it covered every kind whose
variant spelling is its factory name. Two hundred kinds fell through it, so
`theme::apply_active_theme` skipped them, and no profile gate could see it because that profile
class did not compile at all.

# What this checks

1. **Completeness and drift of the registry-free name table.** The expected name of every
   variant is derived from three source facts — the enum declaration, the capability rows
   (`kind:` + `canonical_name:`), and the variant-keyed alias table — and compared with the
   table `canonical_name_for_kind` actually holds. A variant added, removed, or re-spelled
   without updating the table fails here. The table has no wildcard arm either, so the compiler
   catches a *missing* variant; this gate catches a *wrong string*.
2. **Honesty of the names.** Every name in the table must be a canonical capability name, or
   belong to a variant that publishes no capability row of its own (a child-only row such as
   `MenuItem`, or a control another package registers such as `Form`). A name the factory would
   not answer is as broken as no name.
3. **A closed designer-category vocabulary.** `WidgetKind::designer_category` groups the palette,
   so a category outside the documented set is a designer bug. The set is closed here.
4. **The matrix document.** `docs/plans/profile_behaviour_matrix.md` is regenerated and compared
   byte for byte. It is the per-control register the plan asks for: which profile ships the
   control, and which name path resolves it there.

Usage:  python3 tools/check_profile_behaviour_matrix.py           # verify
        python3 tools/check_profile_behaviour_matrix.py --write   # regenerate the document
Exit 0 = the table, the names, the vocabulary and the document all agree with the source.
"""

from __future__ import annotations

import pathlib
import re
import sys

REPO = pathlib.Path(__file__).resolve().parent.parent
KIND = REPO / "src/widget/kind.rs"
CAP = REPO / "src/widget/capability.rs"
DOC = REPO / "docs/plans/profile_behaviour_matrix.md"

# The palette grouping vocabulary `WidgetKind::designer_category` is allowed to answer.
CATEGORIES = {
    "advanced",
    "basic",
    "chart",
    "companion",
    "container",
    "cupertino",
    "dialog",
    "display",
    "external",
    "input",
    "layout",
    "media",
    "menu",
    "misc",
    "navigation",
    "overlay",
    "special",
    "view",
    "window",
}


def snake(name: str) -> str:
    """The runtime transform in `KindNameWriter`: a capital after a non-capital starts a word."""
    out = []
    prev_upper = False
    for i, ch in enumerate(name):
        if ch.isupper() and i > 0 and not prev_upper:
            out.append("_")
        out.append(ch.lower())
        prev_upper = ch.isupper()
    return "".join(out)


def parse_variants(text: str) -> list[tuple[str, bool]]:
    """(variant, stripped_only) in declaration order."""
    start = text.index("pub enum WidgetKind {")
    body = text[start : text.index("\n}", start)]
    rows: list[tuple[str, bool]] = []
    pending = False
    for line in body.splitlines()[1:]:
        stripped = line.strip()
        if stripped.startswith("#[cfg(widgets_unstripped)]"):
            pending = True
            continue
        match = re.match(r"^([A-Z]\w*),\s*$", stripped)
        if match:
            rows.append((match.group(1), pending))
            pending = False
    return rows


def parse_categories(text: str) -> dict[str, str]:
    start = text.index("pub const fn designer_category(self)")
    body = text[start : text.index("\n    }", start)]
    return dict(re.findall(r"Self::(\w+)\s*=>\s*\"(\w+)\"", body))


def parse_capabilities() -> dict[str, list[str]]:
    """kind -> canonical names of the capability rows that declare it, in source order.

    Covers this crate's rows and the suite package's rows: a control whose constructor lives in
    `rust-widgets-suites` (`candlestick_chart`, `video_player`, `form`, the maps companions) is
    still named here, and the name must be the one that package registers. `target/` is skipped
    because those are packaged copies of the same sources.
    """
    sources = sorted(REPO.glob("src/widget/capability/**/*.rs"))
    sources += sorted(REPO.glob("crates/*/src/**/*.rs"))
    rows: dict[str, list[str]] = {}
    for path in sources:
        if "target" in path.parts:
            continue
        text = path.read_text(encoding="utf-8")
        for match in re.finditer(
            r"fn (\w+)_capability\(\)\s*->\s*WidgetCapability\s*\{(.*?)\n\}", text, re.S
        ):
            body = match.group(2)
            kind = re.search(r"kind:\s*WidgetKind::(\w+)", body)
            name = re.search(r'canonical_name:\s*"([^"]+)"', body)
            if kind and name:
                rows.setdefault(kind.group(1), []).append(name.group(1))
    return rows


def parse_alias_table(text: str) -> dict[str, str]:
    start = text.index("fn alias_factory_name(")
    body = text[start : text.index("other =>", start)]
    return {
        snake(variant): target
        for variant, target in re.findall(r"WidgetKind::(\w+)\s*=>\s*\"([^\"]+)\"", body)
    }


def parse_canonical_table(text: str) -> dict[str, str]:
    start = text.index("fn canonical_name_for_kind(")
    end = text.index("\n}\n", start)
    return dict(
        re.findall(r"WidgetKind::(\w+)\s*=>\s*\"([^\"]+)\"", text[start:end])
    )


def expected_name(variant: str, alias: dict[str, str], caps: dict[str, list[str]]) -> str:
    """The name the registry answers for `variant`, or its own spelling when it has no row."""
    spelling = snake(variant)
    if spelling in alias:
        return alias[spelling]
    names = caps.get(variant, [])
    if spelling in names:
        return spelling
    if len(names) == 1:
        return names[0]
    if len(names) > 1:
        # `capability_by_kind` refuses to pick a representative for a kind whose rows share no
        # spelling with the variant (`Panel`); every such kind must have an alias row instead.
        raise ValueError(f"ambiguous kind {variant}: {names} needs an alias row")
    return spelling


def render_doc(
    rows: list[tuple[str, bool]],
    categories: dict[str, str],
    names: dict[str, str],
    caps: dict[str, list[str]],
) -> str:
    out = [
        "# Profile x behaviour matrix — every `WidgetKind` per profile class (B32-S3-10 / F-08)",
        "",
        "<!-- Generated by `python3 tools/check_profile_behaviour_matrix.py --write`.",
        "     Do not edit by hand: the gate regenerates and compares this file byte for byte. -->",
        "",
        "## Profile classes",
        "",
        "| Class | `cfg` | `WidgetKind` | capability registry | name source |",
        "|---|---|---|---|---|",
        "| full | `full_widgets` | every variant | present | the registered capability row |",
        "| registry-less | `widgets_unstripped && !full_widgets` | every variant | absent | `canonical_name_for_kind` / `alias_for_name` |",
        "| stripped | `mini` / `embedded` | only the ungated variants | absent | no name function exists |",
        "",
        "## Honesty rules",
        "",
        "1. A control that a profile does not ship has **no variant at all** there: `WidgetKind`",
        "   gates it out, so nothing can construct, name or theme a half-built copy. That is why the",
        "   stripped column below reads `absent` exactly for the variants marked `unstripped-only`.",
        "2. A control that a profile *does* ship is **nameable there**, by the same name the",
        "   registry answers in a full build. The registry-less profile has no capability table, so",
        "   `canonical_name_for_kind` is its only name source and must be exhaustive.",
        "3. A name is either a canonical capability name or the variant's own spelling for a kind",
        "   that publishes no capability row (a child-only row, or a control another package",
        "   registers). The gate checks both directions.",
        "",
        "## Rows",
        "",
        "| # | control | `WidgetKind` | designer category | full | registry-less | stripped | registry-free name |",
        "|---|---|---|---|---|---|---|---|",
    ]
    for index, (variant, stripped_only) in enumerate(rows, start=1):
        stripped = "absent" if stripped_only else "present"
        out.append(
            f"| {index} | `{names[variant]}` | `{variant}` | `{categories[variant]}` "
            f"| present | present | {stripped} | `{names[variant]}` |"
        )
    present = sum(1 for _, stripped_only in rows if not stripped_only)
    out += [
        "",
        "## Totals",
        "",
        "| Measure | Count |",
        "|---|---|",
        f"| `WidgetKind` variants | {len(rows)} |",
        f"| shipped by the stripped profiles | {present} |",
        f"| shipped only by the unstripped profiles | {len(rows) - present} |",
        f"| distinct capability rows consulted | {sum(len(v) for v in caps.values())} |",
        "",
    ]
    return "\n".join(out)


def main(argv: list[str]) -> int:
    kind_text = KIND.read_text(encoding="utf-8")
    cap_text = CAP.read_text(encoding="utf-8")

    try:
        variants = parse_variants(kind_text)
        categories = parse_categories(kind_text)
        alias = parse_alias_table(cap_text)
        canonical = parse_canonical_table(cap_text)
    except ValueError as error:
        print(f"FAIL  could not parse the matrix inputs: {error}")
        return 1
    if not variants:
        print("FAIL  `WidgetKind` yielded no variants; the parser no longer matches the enum")
        return 1
    if not alias or not canonical:
        print("FAIL  an alias/name table yielded no rows; the parser no longer matches")
        return 1

    caps = parse_capabilities()
    if not caps:
        print("FAIL  no capability rows were parsed; the capability layout changed")
        return 1
    all_names = {name for names in caps.values() for name in names} | set(alias.values())

    findings: list[str] = []

    # 1 + 2: completeness of the table and honesty of every name.
    derived: dict[str, str] = {}
    for variant, _ in variants:
        try:
            derived[variant] = expected_name(variant, alias, caps)
        except ValueError as error:
            findings.append(str(error))
            continue
    for variant, name in derived.items():
        if name in all_names:
            continue
        if variant not in caps:
            # A kind that publishes no capability row of its own (a child-only row, or a control
            # a suite package registers) can only be named by its own spelling.
            if name != snake(variant):
                findings.append(f"`{variant}` is named `{name}`, which no capability row answers")
            continue
        findings.append(f"`{variant}` is named `{name}`, which no capability row answers")
    for variant in sorted(set(canonical) - {v for v, _ in variants}):
        findings.append(f"`canonical_name_for_kind` names `{variant}`, which is not a variant")
    for variant, name in derived.items():
        if variant not in canonical:
            findings.append(f"`canonical_name_for_kind` has no arm for `{variant}` (want `{name}`)")
        elif canonical[variant] != name:
            findings.append(
                f"`canonical_name_for_kind({variant})` is `{canonical[variant]}`, want `{name}`"
            )

    # 3: the palette vocabulary is closed.
    for variant, _ in variants:
        if variant not in categories:
            findings.append(f"`{variant}` has no `designer_category` arm")
        elif categories[variant] not in CATEGORIES:
            findings.append(
                f"`{variant}` is categorised `{categories[variant]}`, outside the closed set"
            )

    if findings:
        print(f"profile behaviour matrix: {len(findings)} finding(s)")
        for finding in findings[:40]:
            print(f"  FAIL  {finding}")
        if len(findings) > 40:
            print(f"  ... {len(findings) - 40} more")
        return 1

    if not derived:
        print("FAIL  the derivation produced no rows")
        return 1

    document = render_doc(variants, categories, derived, caps)
    if "--write" in argv:
        DOC.write_text(document, encoding="utf-8")
        print(f"wrote {DOC.relative_to(REPO)}: {len(variants)} variants")
        return 0

    if not DOC.exists():
        print(f"FAIL  {DOC.relative_to(REPO)} is missing; run with --write")
        return 1
    if DOC.read_text(encoding="utf-8") != document:
        print(
            "FAIL  docs/plans/profile_behaviour_matrix.md is out of date; "
            "run `python3 tools/check_profile_behaviour_matrix.py --write`"
        )
        return 1

    stripped_only = sum(1 for _, gated in variants if gated)
    print(
        f"  PASS  {len(variants)} variants: {len(variants) - stripped_only} shipped by every "
        f"profile class, {stripped_only} unstripped-only, all named and categorised"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
