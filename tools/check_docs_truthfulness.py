#!/usr/bin/env python3
# SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
# SPDX-License-Identifier: MIT
"""Cross-checks the plan/document status claims against the tree (BLUE34 S8-02).

The checks are intentionally narrow and mechanical:

* `docs/plans/TODO.md` and `docs/plans/FUTURE.md` line-leading checklist counts
  against the counts stated in `docs/plans/README.md`;
* the BLUE31 status row in README against the status table in `blue31.md`;
* the generated `control.md` control count and the example row in its header;
* the plots/core counts stated in `docs/plans/codemap.md`,
  `docs/plans/widget_classification.md` and `docs/WIDGET_GALLERY.md`;
* the FUTURE ITEM 7 review note for `ime_macos` (W25-109).

Usage: python3 tools/check_docs_truthfulness.py
"""

from __future__ import annotations

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent


def line_leading_counts(path: pathlib.Path) -> dict[str, int]:
    counts = {"x": 0, " ": 0, "~": 0}
    for line in path.read_text(encoding="utf-8").splitlines():
        match = re.match(r"^\s*-\s+\[([ x~])\]", line)
        if match:
            counts[match.group(1)] += 1
    return counts


def capability_counts() -> tuple[int, set[str], set[str]]:
    props = ROOT / "src/widget/capability/properties"
    texts = [props / "mod.rs"] + [p for p in sorted(props.glob("*.rs")) if p.name != "mod.rs"]
    source = "\n".join(p.read_text(encoding="utf-8") for p in texts)
    names = set(re.findall(r'canonical_name:\s*"([^"]+)"', source))
    kinds = set(re.findall(r"kind:\s*WidgetKind::(\w+)", source))
    return len(names), names, kinds


def plots_counts(root_names: set[str], root_kinds: set[str]) -> dict[str, int]:
    source = (ROOT / "crates/rust-widgets-plots/src/capability/mod.rs").read_text(encoding="utf-8")
    bodies = re.findall(r"fn \w+\(\) -> WidgetCapability \{(.*?)\n\}", source, re.S)
    names = []
    kinds = set()
    for body in bodies:
        name = re.search(r'canonical_name:\s*"([^"]+)"', body)
        kind = re.search(r"kind:\s*WidgetKind::(\w+)", body)
        if name:
            names.append(name.group(1))
        if kind:
            kinds.add(kind.group(1))
    return {
        "controls": len(names),
        "plot_only_controls": len(set(names) - root_names),
        "kinds": len(kinds),
        "shared_kinds": len(kinds & root_kinds),
        "additional_kinds": len(kinds - root_kinds),
    }


def main() -> int:
    findings: list[str] = []
    readme = (ROOT / "docs/plans/README.md").read_text(encoding="utf-8")
    todo = line_leading_counts(ROOT / "docs/plans/TODO.md")
    future = line_leading_counts(ROOT / "docs/plans/FUTURE.md")

    # 1. TODO counts stated in README.
    todo_match = re.search(
        r"行首口径\s*`\[x\]`\s*(\d+)\s*/\s*`\[ \]`\s*(\d+)\s*/\s*`\[~\]`\s*(\d+)", readme
    )
    if not todo_match:
        findings.append("docs/plans/README.md: TODO line-leading count declaration is missing")
    else:
        stated = tuple(int(todo_match.group(i)) for i in (1, 2, 3))
        actual = (todo["x"], todo[" "], todo["~"])
        if stated != actual:
            findings.append(f"TODO counts in README {stated} != actual {actual}")

    # 2. FUTURE counts stated in README.
    future_match = re.search(
        r"12 项中有\s*(\d+)\s*项已关闭.*?`\[x\]`\s*(\d+)\s*/\s*`\[ \]`\s*(\d+)", readme, re.S
    )
    if not future_match:
        findings.append("docs/plans/README.md: FUTURE count declaration is missing")
    else:
        closed, x, blank = (int(future_match.group(i)) for i in (1, 2, 3))
        if x != future["x"] or blank != future[" "] or closed != future["x"]:
            findings.append(
                f"FUTURE counts in README closed={closed} x={x} open={blank} != actual "
                f"x={future['x']} open={future[' ']}"
            )

    # 3. BLUE31 status row agrees with blue31 §3.
    blue31 = (ROOT / "docs/plans/blue31.md").read_text(encoding="utf-8")
    p1p2_row = re.search(r"\|\s*§1 P1\s*/\s*P2\s*\|\s*([^|]+)\|", blue31)
    p1p2_stated = p1p2_row.group(1).strip() if p1p2_row else ""
    if "P1/P2 未开始" in readme:
        if p1p2_stated != "未开始":
            findings.append(
                f"README says BLUE31 P1/P2 is not started, blue31 §3 says {p1p2_stated!r}"
            )
    elif "P1/P2 部分" in readme:
        if not p1p2_stated.startswith("部分"):
            findings.append(
                f"README says BLUE31 P1/P2 is partial, blue31 §3 says {p1p2_stated!r}"
            )
    elif "P1/P2 已" in readme or "P1/P2 完成" in readme:
        if p1p2_stated.startswith("未"):
            findings.append(
                f"README claims BLUE31 P1/P2 progressed, blue31 §3 says {p1p2_stated!r}"
            )

    # 4. FUTURE ITEM 7 records the ime_macos closure.
    future_text = (ROOT / "docs/plans/FUTURE.md").read_text(encoding="utf-8")
    if "ime_macos" not in future_text or "W25-109" not in future_text:
        findings.append("docs/plans/FUTURE.md: ITEM 7 W25-109 ime_macos review note is missing")

    # 5. control.md header counts and example.
    control = (ROOT / "control.md").read_text(encoding="utf-8")
    total, root_names, root_kinds = capability_counts()
    control_total = re.search(r"本页共\s*\*\*(\d+)\*\*\s*个控件", control)
    if not control_total or int(control_total.group(1)) != total:
        stated = control_total.group(1) if control_total else "missing"
        findings.append(f"control.md control count {stated} != registry {total}")
    if "九种图表都报告" in control:
        findings.append("control.md still carries the stale 'nine charts share Chart' example")
    if "例如 `table` / `table_widget` / `data_grid` / `virtual_table` 共享 `WidgetKind::Table`" not in control:
        findings.append("control.md header example does not match the current shared kinds")

    # 6. Shared classifier / codemap / gallery plots counts.
    plots = plots_counts(root_names, root_kinds)
    classification = (ROOT / "docs/plans/widget_classification.md").read_text(encoding="utf-8")
    expected_cls = f"registers {plots['controls']} controls (canonical names) using {plots['kinds']} distinct `WidgetKind`"
    if expected_cls not in classification:
        findings.append(f"widget_classification.md plots count is stale (expected: {expected_cls})")
    codemap = (ROOT / "docs/plans/codemap.md").read_text(encoding="utf-8")
    if f"registers {plots['controls']} canonical controls" not in codemap:
        findings.append(f"codemap.md plots count is stale (expected {plots['controls']} canonical controls)")
    gallery = (ROOT / "docs/WIDGET_GALLERY.md").read_text(encoding="utf-8")
    for needle in (
        f"covers {total} of the",
        f"{total} canonical controls",
        f"registers {plots['controls']} controls (canonical names) using",
        f"{plots['kinds']} distinct `WidgetKind` variants",
        f"{plots['shared_kinds']} of those kinds are shared with the core registry and {plots['additional_kinds']} are",
    ):
        if needle not in gallery:
            findings.append(f"docs/WIDGET_GALLERY.md missing tree-derived count phrase: {needle}")

    for finding in findings:
        print(f"FAIL {finding}")
    if findings:
        print(f"docs truthfulness: FAILED ({len(findings)} finding(s))")
        return 1
    print(
        "docs truthfulness: PASS "
        f"(TODO x={todo['x']} open={todo[' ']}, FUTURE x={future['x']} open={future[' ']}, "
        f"controls={total}, plots={plots['controls']}/{plots['kinds']} kinds)"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
