"""Every control must have tests for at least three of the five behaviour elements.

# Why this gate exists

`check_control_has_tests.py` is a floor: one test that builds the control. That floor
does not distinguish a control whose contract is proven from one that was only ever
constructed. BLUE32 §5 S2 fixes the five elements every control's behaviour contract is
made of:

  ① properties  — a setter (or property contract write) and its read-back/paint
  ② events      — a routed input (`handle_event` / `Event::*` / `dispatch_*`)
  ③ boundaries  — empty / zero / clamp / range / NaN / overflow edges
  ④ disabled    — a disabled control is inert (and still paints)
  ⑤ theme       — the control follows the active light/dark appearance

The gate reports a count table and names every control below the floor, so a gap is a
list of controls rather than an impression (principle #105).

# What counts as evidence (anchored shapes)

Evidence is read at **test-module** granularity, the same unit as
`check_control_has_tests.py`, because tests legitimately build their subject through a
helper (`fn editor() -> CodeEditor`). A module counts only when it constructs the
control (`Type::new` / `Type::with_*` / the factory's canonical name), so an enum
listing that merely mentions every kind contributes nothing.

Inside those modules the five categories are matched on API **shapes**, not on prose:

  ① `.set_*(`, `write_property`, `read_property`, `property`
  ② `handle_event`, `Event::`, `dispatch_pointer_event` / `_event` / `_text_char` /
     `_wheel_event` / `_resize`
  ③ test names or calls containing clamp / boundary / degenerate / empty / zero /
     overflow / nan / invalid / out_of / min / max / range / limit / saturating
  ④ `set_enabled(false`, `disabled`, `is_enabled`
  ⑤ `theme`, `AppearanceMode`, `dark`, `light`

These are the same markers the round used to find the nine controls that were below the
floor; the gate now keeps them there.

# Non-vacuity

A gate that matches nothing must not pass. The run fails when no controls are discovered,
when any control has no test module at all, or when one of the five categories matches
**zero** controls (a rotted marker would silently stop seeing a whole element).

# Reverse injection

Removing the disabled-state tests of one control (`CodeEditor`'s `tests_batch11.rs`) makes
this gate fail naming that control and element ④. Recorded in
`tools/gates_reverse_injection.md`.

Run from the repo root with `python3 tools/check_control_five_element_coverage.py`.
"""
from __future__ import annotations

import importlib.util
import pathlib
import re
import sys

ELEMENTS = ("properties", "events", "boundaries", "disabled", "theme")

MARKERS: dict[str, re.Pattern[str]] = {
    "properties": re.compile(r"\.set_[a-z_]+\(|write_property|read_property|property"),
    "events": re.compile(
        r"handle_event|Event::|dispatch_(pointer_event|event|text_char|wheel_event|resize)"
    ),
    "boundaries": re.compile(
        r"clamp|boundary|degenerate|empty|zero|overflow|nan|invalid|out_of|min|max|"
        r"range|limit|saturat",
        re.IGNORECASE,
    ),
    "disabled": re.compile(r"set_enabled\s*\(\s*false|disabled|is_enabled", re.IGNORECASE),
    "theme": re.compile(r"theme|AppearanceMode|dark|light", re.IGNORECASE),
}

FLOOR = 3


def load_helper():
    """The sibling gate's enumeration and test-module reader, reused rather than copied."""
    path = pathlib.Path(__file__).with_name("check_control_has_tests.py")
    spec = importlib.util.spec_from_file_location("check_control_has_tests", path)
    if spec is None or spec.loader is None:
        raise SystemExit(f"FAIL: cannot load {path}")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def main() -> int:
    helper = load_helper()
    bodies = helper.test_bodies()
    controls = helper.control_types()
    if not controls:
        print("FAIL no controls were discovered; the gate would pass vacuously", file=sys.stderr)
        return 1

    below: list[tuple[str, str, int, list[str]]] = []
    distribution: dict[int, int] = {count: 0 for count in range(0, len(ELEMENTS) + 1)}
    category_counts = {element: 0 for element in ELEMENTS}
    missing_modules: list[tuple[str, str]] = []

    for name, path in sorted(controls.items()):
        if name in helper.ALLOWLIST:
            continue
        construction = helper.construction_pattern(name)
        modules = [body for body in bodies.values() if construction.search(body)]
        if not modules:
            missing_modules.append((name, path))
            continue
        text = "\n".join(modules)
        present = [element for element in ELEMENTS if MARKERS[element].search(text)]
        for element in present:
            category_counts[element] += 1
        distribution[len(present)] += 1
        if len(present) < FLOOR:
            missing = [element for element in ELEMENTS if element not in present]
            below.append((name, path, len(present), missing))

    total = len(controls)
    print(f"controls discovered: {total}")
    print("five-element coverage (≥3 required):")
    for count in range(len(ELEMENTS), -1, -1):
        print(f"  {count} of 5 elements: {distribution[count]:3d} control(s)")
    print("category coverage:")
    for element in ELEMENTS:
        print(f"  {element:10s}: {category_counts[element]:3d} / {total}")

    if missing_modules:
        print("\ncontrols with no test module that constructs them:", file=sys.stderr)
        for name, path in missing_modules:
            print(f"  {name}  ({path})", file=sys.stderr)
        return 1

    # Non-vacuity: a marker that matches nothing has rotted and must be fixed, not ignored.
    empty_categories = [element for element in ELEMENTS if category_counts[element] == 0]
    if empty_categories:
        print(
            f"\nFAIL no control matched these elements, so the marker is vacuous: "
            f"{', '.join(empty_categories)}",
            file=sys.stderr,
        )
        return 1

    if below:
        print(f"\ncontrols below the {FLOOR}-element floor:", file=sys.stderr)
        for name, path, count, missing in below:
            print(f"  {name}  ({path})  {count}/5 — missing: {', '.join(missing)}", file=sys.stderr)
        print(
            "\nA control must be tested for at least three of: properties, events, "
            "boundaries, disabled, theme (BLUE32 S2-01).",
            file=sys.stderr,
        )
        return 1

    print(f"\n✅ every control has at least {FLOOR} of the 5 behaviour elements")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
