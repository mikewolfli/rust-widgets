#!/usr/bin/env python3
"""Every published capability event must resolve to a signal its own widget really emits.

# Why this gate exists

`src/widget/capability/properties/` publishes, for each capability, a list of event *names*:

    events: &["clicked", "pressed", "released", "state_changed"],

Those names are a public contract. `WidgetFactory::connect_event` accepts a name by comparing it
against this list, and `EventSignalBinder` turns a name into a live subscription. Three separate
things therefore have to agree:

  1. the name published in the capability table,
  2. a signal field (or accessor) that the name resolves to,
  3. an `.emit(..)` / `.emit_at(..)` call site in the widget's **own** code that fires it.

Nothing checked any of the three against each other. Two real defects were found by hand:

  * `button`/`toggle_button` published `pressed`/`released` while their fields are
    `pressed_signal`/`released_signal`, so `connect_event("button", "pressed", ..)` returned `Ok`
    and no code path ever emitted under that name.
  * `find_replace_dialog` published five names (`find_next`, `find_previous`, `replace`,
    `replace_all`, `close`) that its signals do not carry — they are `find_next_signal`, ... and
    `close_signal` — so a consumer subscribed to five names nothing emits.

# Why the emission check is scoped per struct

An earlier draft of this gate asked only "does *any* file emit this name?". That is too weak, and
it was measured to be too weak: deleting `Switch`'s only `self.toggled.emit(..)` still passed,
because `CheckBox`, `GroupBox`, `CollapsiblePane`, `Action` and `SplitButton` all emit `toggled`
too. A name emitted by *some other control* is not a producer for this one — the same lesson
`tools/check_event_producers.py` records for gesture variants.

So the emission side is attributed to the struct: the capability's `canonical_name` is mapped to
the crate's own struct-name convention (`switch` -> `Switch`, `find_replace_dialog` ->
`FindReplaceDialog`), and only `.emit(..)` calls inside that struct's `impl` blocks count. When
the convention does not resolve to a known struct the pair is reported as unverifiable rather
than silently accepted.

Two deliberate exemptions, each requiring a reason so the list cannot become a silent escape
hatch:

  * `DATA_SOURCE_SIGNALS` — signals owned by a *model/data-source* trait. `TreeView` and friends
    subscribe to `model.data_changed_signal()`; the model emits it, so correctly there is no
    `.emit()` in the widget layer.
  * `ACCESSOR_ALIASES` — an accessor returning a differently-named field
    (`on_theme_changed()` returns `theme_changed`), where the name mismatch is the only reason a
    textual match fails.

# Duplicate struct names

The attribution above is by bare type name, and the crate has a few names that two types share.
`input_companions::Chip` (the COMP-C02 companion a host draws) and `special_widgets::Chip` (the
control the `chip` capability serves) are both `Chip`; `code_editor::palette::CommandPalette` (the
editor's own popup) and `special_widgets::command_palette::CommandPalette` are both
`CommandPalette`. Merging their signal sets attributes a helper's events to the control, which
reported `chip_clicked`/`remove_requested`/`drag_finished` and `committed`/`dismissed` as
unpublished events of controls that never declare or emit them.

`control_only_files` resolves that without an exemption table: when a name is defined in more than
one file and exactly one of those files implements `Widget` for it, only that file's body counts.
A capability event must be emitted by a *control*, so a same-named helper cannot own one. Names
defined in one file, and names whose duplicate definitions both implement `Widget`, keep the
previous merged behaviour.

Run from the repo root.
"""

from __future__ import annotations

import pathlib
import re
import sys

PROPERTIES_DIR = pathlib.Path("src/widget/capability/properties")
PROPERTIES = PROPERTIES_DIR / "mod.rs"
EVENT_PAYLOADS = pathlib.Path("src/widget/capability/event_payloads.rs")
SRC = pathlib.Path("src")
# The plots package owns its own capability table and event schema constants. It is a separate
# crate rather than a child module of `src`, so the gate reads both roots instead of silently
# skipping the controls that moved there (W9-15).
PLOTS_SRC = pathlib.Path("crates/rust-widgets-plots/src")
PLOTS_CAPABILITY_DIR = PLOTS_SRC / "capability"
SRC_ROOTS = (SRC, PLOTS_SRC)


def source_files():
    """Every Rust source file under the roots this gate covers."""
    for root in SRC_ROOTS:
        if not root.exists():
            continue
        yield from sorted(root.rglob("*.rs"))


def read_properties() -> str:
    """The capability module as one text: the entry file plus its child modules."""
    children = sorted(path for path in PROPERTIES_DIR.glob("*.rs") if path != PROPERTIES)
    return "\n".join(
        [PROPERTIES.read_text(encoding="utf-8")]
        + [path.read_text(encoding="utf-8") for path in children]
    )


def read_plots_capability_module() -> str:
    """The plots package's capability constructors, when the package is present."""
    module = PLOTS_CAPABILITY_DIR / "mod.rs"
    return module.read_text(encoding="utf-8") if module.exists() else ""


def read_plots_capability_schemas() -> str:
    """The plots capability schema files as one text."""
    if not PLOTS_CAPABILITY_DIR.exists():
        return ""
    files = sorted(path for path in PLOTS_CAPABILITY_DIR.glob("*.rs") if path.name != "mod.rs")
    return "\n".join(path.read_text(encoding="utf-8") for path in files)


PLOTS_CAPABILITY_RE = re.compile(r"fn \w+\(\) -> WidgetCapability \{(.*?)\n\}", re.S)
PLOTS_EVENT_CONST_RE = re.compile(
    r"const\s+(EV_[A-Z0-9_]+)\s*:\s*&\[EventSchema\]\s*=\s*(.*?);", re.S
)
PLOTS_CONST_REF_RE = re.compile(r"^\s*(EV_[A-Z0-9_]+)\s*$")
PLOTS_EVENTS_FIELD_RE = re.compile(r"events:\s*(&\[\s*\]|EV_[A-Z0-9_]+)")


def collect_plots_event_constants(text: str) -> dict[str, list[str] | None]:
    """`EV_*` constant name -> published event names.

    Unlike the root crate's capability tables, plots spells the list as an `EventSchema` constant
    (and may alias another constant, e.g. `EV_RANGE_GAUGE = EV_GAUGE`). A constant that cannot be
    resolved maps to `None` so the caller reports it as unverifiable instead of treating it as an
    empty list.
    """
    raw: dict[str, tuple[str, str | list[str]]] = {}
    for match in PLOTS_EVENT_CONST_RE.finditer(text):
        name, body = match.group(1), match.group(2)
        alias = PLOTS_CONST_REF_RE.match(body)
        if alias is not None:
            raw[name] = ("alias", alias.group(1))
            continue
        names = re.findall(r'name:\s*"([^"]+)"', body)
        names += re.findall(r'EventSchema::unit\(\s*"([^"]+)"\s*\)', body)
        raw[name] = ("names", names)

    resolved: dict[str, list[str] | None] = {}
    for name in raw:
        cursor = name
        seen: set[str] = set()
        while cursor in raw and raw[cursor][0] == "alias" and cursor not in seen:
            seen.add(cursor)
            cursor = str(raw[cursor][1])
        if cursor in raw and raw[cursor][0] == "names":
            resolved[name] = list(raw[cursor][1])  # type: ignore[arg-type]
        else:
            resolved[name] = None
    return resolved


def plots_published_events(body: str, constants: dict[str, list[str] | None]):
    """The event names a plots capability publishes, resolved from its `events:` constant."""
    match = PLOTS_EVENTS_FIELD_RE.search(body)
    if match is None:
        return [], True
    token = match.group(1)
    if token.startswith("&["):
        return [], True
    names = constants.get(token)
    if names is None:
        return [], False
    return names, True

# Signals owned by a data-source trait, emitted by the model rather than the widget layer.
DATA_SOURCE_SIGNALS: dict[str, str] = {
    "data_changed_signal": "trait method; the model owns and emits this signal",
}

# Accessors whose underlying field is named differently, with the field that is emitted.
# Published names whose signal field is spelled differently. Keyed by (capability, event) so one
# control's spelling cannot silently satisfy another's.
PUBLISHED_EVENT_ALIASES: dict[tuple[str, str], str] = {
    ("key_sequence_editor", "sequence_changed"): "key_sequence_changed",
}

ACCESSOR_ALIASES: dict[str, str] = {
    "on_theme_changed": "theme_changed",
    "hover_signal": "hover",
    "mouse_down_signal": "mouse_down",
    "mouse_up_signal": "mouse_up",
    "key_down_signal": "key_down",
    "key_up_signal": "key_up",
    "focus_gained_signal": "focus_gained",
    "focus_lost_signal": "focus_lost",
    "redraw_requested_signal": "redraw_requested",
    "layout_requested_signal": "layout_requested",
}

# Capabilities whose events are produced by a *helper* type rather than the widget struct itself,
# or whose struct name genuinely differs from the `canonical_name` convention. Aliases declared in
# the crate (`pub type Panel = GroupBox;`) are resolved automatically by `collect_type_aliases`, so
# only real mismatches belong here. The value is the emitting type and the reason.
PRODUCER_ELSEWHERE: dict[str, tuple[str, str]] = {
    "cupertino_switch": ("Switch", "the iOS wrapper forwards every event to its inner `Switch`"),
    "chart": ("ChartWidget", "`WidgetKind::Chart` is served by the `ChartWidget` struct"),
    "table": ("TableWidget", "the `table` capability is served by `TableWidget`"),
    "order_book": ("OrderBookWidget", "the `order_book` capability is served by `OrderBookWidget`"),
    "freeform_shape": (
        "FreeformShapeWidget",
        "the `freeform_shape` capability is served by `FreeformShapeWidget`",
    ),
    "fab": ("FAB", "`fab` is the short name for the `FAB` struct"),
    "lcd_number": ("LCDNumber", "the type is spelled `LCDNumber`, not `LcdNumber`"),
    "key_sequence_editor": (
        "KeySequenceEdit",
        "the chord recorder publishes its capability under the longer canonical name",
    ),
    "map_attribution": (
        "MapAttributionOverlay",
        "the map attribution overlay publishes its capability under the shorter name",
    ),
    "map_overview": (
        "MapOverviewPanel",
        "the overview panel publishes its capability under the shorter name",
    ),
    "password_edit": (
        "LineEdit",
        "the password field is a `LineEdit` in password echo mode",
    ),
    "phone_input": (
        "LineEdit",
        "the phone field is a `LineEdit` carrying the phone grammar",
    ),
    "email_input": (
        "LineEdit",
        "the email field is a `LineEdit` carrying the email grammar",
    ),
    "split_layout": (
        "Splitter",
        "`split_layout` is the two-pane spelling of the `Splitter` control",
    ),
    "time_picker": (
        "TimeEdit",
        "`time_picker` is the kind's own spelling of the `TimeEdit` control",
    ),
    "context_menu": (
        "Menu",
        "`context_menu` is the role spelling of `Menu` (`pub type ContextMenu = Menu;`)",
    ),
    # Plots controls whose emitting type does not match the `canonical_name` convention. The
    # struct names live in `crates/rust-widgets-plots/src`; the gate covers both roots.
    "plot2d": ("Plot2D", "the type is spelled `Plot2D`, not `Plot2d`"),
    "chart3d": ("Chart3D", "the type is spelled `Chart3D`, not `Chart3d`"),
    "plot_legend": (
        "PlotLegendItem",
        "`PlotLegendControl` adapts `PlotLegendItem`, which owns and emits `entry_toggled`",
    ),
    "range_gauge": (
        "Gauge",
        "`RangeGauge` wraps `Gauge` and forwards every signal from its inner gauge",
    ),
}

# Emitting type -> the capability whose events it owns, for types that serve two capabilities.
SHARED_PRODUCERS: dict[str, str] = {
    "GridWidget": "grid",
    "GridTableWidget": "grid_table",
    "VirtualList": "data_view",
}

CAPABILITY_RE = re.compile(r"pub\(crate\) fn \w+\(\) -> WidgetCapability \{(.*?)\n\}", re.S)
NAME_RE = re.compile(r'canonical_name:\s*"([^"]+)"')
# Two spellings of the events field, and both must be read. The original `events: &[...]`
# inline form was replaced by `events: events_of!("...")`, which looks the names up in the
# generated `EVENT_SCHEMAS` table via `CONTROL_STARTS`. A parser that only knew the inline
# form matched **nothing** after that change (163 constructors, 0 matches), so the whole
# gate ran over zero pairs and could never fail — see `tools/gates_reverse_injection.md`,
# "BLUE25 C-wave 3". Both forms are recognised so neither revision is silently unread.
INLINE_EVENTS_RE = re.compile(r"events:\s*&\[(.*?)\]", re.S)
EVENTS_OF_RE = re.compile(r'events:\s*events_of!\(\s*"([^"]+)"\s*\)')
QUOTED_RE = re.compile(r'"([^"]+)"')

FIELD_RE = re.compile(r"pub\s+(\w+)\s*:\s*[^;=\n]*Signal[^;=\n]*")
ACCESSOR_RE = re.compile(r"pub fn (\w+)\(&self\)\s*->\s*&[^;{\n]*Signal")
# Every `pub struct` definition, so a name two files share can be told apart (see
# `control_only_files`).
STRUCT_DEF_RE = re.compile(r"\npub struct (\w+)[^{]*\{")
# `impl Widget for Type`, path-qualified or not. Used only to identify which definition of a
# duplicated name is a control.
WIDGET_IMPL_RE = re.compile(r"\nimpl\s+(?:(?:[A-Za-z_]\w*::)*Widget)\s+for\s+(\w+)\b")


def strip_test_modules(text: str) -> str:
    """Drop everything from the file's test module onward.

    A signal emitted only from a test is not emitted: the point is that the production path fires
    it. `ChartWidget`'s hover had tests and (before it was fixed) no `MouseLeave` arm.
    """
    for marker in ("\nmod tests {", "\n#[cfg(test)]\nmod tests {"):
        cut = text.find(marker)
        if cut != -1:
            return text[:cut]
    return text


def pascal_case(name: str) -> str:
    """`find_replace_dialog` -> `FindReplaceDialog`, the crate's own struct convention."""
    return "".join(part.capitalize() for part in re.split(r"[_\s]+", name) if part)


def collect_signals() -> set[str]:
    names: set[str] = set()
    for path in source_files():
        text = path.read_text()
        for match in FIELD_RE.finditer(text):
            names.add(match.group(1))
        for match in ACCESSOR_RE.finditer(text):
            names.add(match.group(1))
    return names


def collect_type_aliases() -> dict[str, str]:
    """`pub type Panel = GroupBox;` -> {"Panel": "GroupBox"}, so an alias resolves to its target.

    The crate declares several controls as aliases rather than distinct structs (`Panel` for
    `GroupBox`, `Grid` for `GridWidget`, `DataView` for `VirtualList`). Hardcoding those would make
    the gate stale the moment one is added; reading them keeps the convention honest.
    """
    aliases: dict[str, str] = {}
    for path in source_files():
        for match in re.finditer(r"\npub type (\w+)\s*=\s*(\w+)\s*;", path.read_text()):
            aliases[match.group(1)] = match.group(2)
    return aliases


def control_only_files() -> dict[str, set[str]]:
    """Struct name -> the one file allowed to own its signals, for duplicated names.

    The crate has a handful of type names that two definitions share, and one of the pair is
    sometimes a helper rather than a control (`input_companions::Chip` vs the `Chip` control,
    `code_editor::palette::CommandPalette` vs the `CommandPalette` control). Attribution is by
    bare name, so without this both signal sets land on the capability and the helper's events
    are reported as events of a control that never emits them.

    The rule is narrow on purpose: it applies only to a name defined in **more than one** file,
    and only when **exactly one** of those files implements `Widget` for it. That file is the
    control, so it is the one whose emits and declarations a capability may claim. A name defined
    once is unchanged, and a duplicate whose definitions both implement `Widget` keeps the
    previous (merged) treatment rather than guessing which one a capability means.
    """
    definitions: dict[str, set[str]] = {}
    widget_impls: dict[str, set[str]] = {}
    for path in source_files():
        text = path.read_text()
        for match in STRUCT_DEF_RE.finditer(text):
            definitions.setdefault(match.group(1), set()).add(str(path))
        for match in WIDGET_IMPL_RE.finditer(text):
            widget_impls.setdefault(match.group(1), set()).add(str(path))

    allowed: dict[str, set[str]] = {}
    for name, paths in definitions.items():
        if len(paths) < 2:
            continue
        implementing = paths & widget_impls.get(name, set())
        if len(implementing) == 1:
            allowed[name] = implementing
    return allowed


def collect_struct_emits() -> dict[str, set[str]]:
    """Type name -> the signal names emitted inside its own `impl` blocks, tests excluded.

    `impl` headers are parsed in both spellings: `impl Type {` (inherent) and
    `impl Trait for Type {` (trait). Attributing on the *first* identifier after `impl` was wrong
    and was caught by the gate reporting `Canvas`/`AppBar`/`Menu` as never emitting their events —
    for a trait impl the first identifier is the **trait**, so `impl EventHandler for Canvas` was
    filed under `EventHandler` and the emits never reached `Canvas`.
    """
    emits: dict[str, set[str]] = {}
    control_files = control_only_files()
    # `impl Trait for Type` first (longer, more specific), then the inherent `impl Type`. The trait
    # may itself be path-qualified (`impl crate::event::EventHandler for Foo`), which an earlier
    # `[A-Za-z_]\w*` pattern did not match — that silently dropped every emit in files whose trait
    # impls are written with a path, reporting `OrderBookWidget`, `LCDNumber` and `FAB` as never
    # emitting the events they in fact emit.
    header_re = re.compile(
        r"\nimpl(?:<[^>]*>)?\s+(?:(?:[A-Za-z_]\w*::)*[A-Za-z_]\w*\s+for\s+)?([A-Za-z_]\w*)\b[^{;]*\{"
    )
    for path in source_files():
        production = strip_test_modules(path.read_text())
        for match in header_re.finditer(production):
            # With the optional trait part made non-capturing, group 1 is always the type.
            struct = match.group(1)
            # A same-named helper type's emits belong to the helper, not to the control the
            # capability serves; see `control_only_files`.
            if struct in control_files and str(path) not in control_files[struct]:
                continue
            depth = 1
            index = match.end()
            while index < len(production) and depth > 0:
                char = production[index]
                if char == "{":
                    depth += 1
                elif char == "}":
                    depth -= 1
                index += 1
            body = production[match.end() : index]
            # A `.emit(..)` may be written on its own line after a long receiver chain
            # (`self.replace_requested\n    .emit(..)`), so whitespace before the dot is part of
            # the call rather than evidence that no call exists.
            #
            # `.emit_lazy(..)` counts: it is the same emission, with the payload built only when a
            # subscriber exists (`Signal1::emit_lazy`). A gate that only knew `.emit(` would force
            # every text-change signal back to cloning its payload for nobody.
            for call in re.finditer(r"(\w+)\s*\.\s*(?:emit|emit_at|emit_lazy)\(", body):
                emits.setdefault(struct, set()).add(call.group(1))
    return emits


def collect_struct_declares() -> dict[str, set[str]]:
    """Type name -> the `pub` signal fields / accessors *it* declares.

    The reverse-direction counterpart of `collect_struct_emits`: a name this type both declares and
    emits is a public event of that control, so the capability table has to publish it.
    """
    declares: dict[str, set[str]] = {}
    control_files = control_only_files()
    for path in source_files():
        production = strip_test_modules(path.read_text())
        for match in re.finditer(r"\npub struct (\w+)[^{]*\{", production):
            struct = match.group(1)
            # A same-named helper type's fields are not the control's events; see
            # `control_only_files`.
            if struct in control_files and str(path) not in control_files[struct]:
                continue
            depth = 1
            index = match.end()
            while index < len(production) and depth > 0:
                char = production[index]
                if char == "{":
                    depth += 1
                elif char == "}":
                    depth -= 1
                index += 1
            body = production[match.end() : index]
            for field in re.finditer(r"pub\s+(\w+)\s*:\s*[^;=\n]*Signal", body):
                declares.setdefault(struct, set()).add(field.group(1))
    return declares


def collect_control_spans() -> dict[str, tuple[int, int]]:
    """Control canonical name -> `(start, len)` into `EVENT_SCHEMAS`.

    Mirrors the generated `CONTROL_STARTS` table in `src/widget/capability/event_payloads.rs`,
    which is what `events_of!("…")` indexes at compile time. Reading it here is what lets the
    gate resolve the `events_of!` spelling of the `events` field, rather than silently skipping
    every capability that uses it.
    """
    if not EVENT_PAYLOADS.exists():
        return {}
    text = EVENT_PAYLOADS.read_text()
    table_match = re.search(
        r"static CONTROL_STARTS:[^=]*=\s*&\[(.*?)\n\];", text, re.S
    )
    if not table_match:
        return {}
    spans: dict[str, tuple[int, int]] = {}
    for row in re.finditer(r'\("([^"]+)"\s*,\s*(\d+)\s*,\s*(\d+)\)', table_match.group(1)):
        spans[row.group(1)] = (int(row.group(2)), int(row.group(3)))
    return spans


def collect_schema_names() -> list[str]:
    """The `name` of every row in the generated `EVENT_SCHEMAS` table, in order.

    The index into this list is what `CONTROL_STARTS`' `(start, len)` pair ranges over, so the
    two together give the published names for a control whose `events` field is the
    `events_of!("…")` spelling.
    """
    if not EVENT_PAYLOADS.exists():
        return []
    text = EVENT_PAYLOADS.read_text()
    table_match = re.search(r"static EVENT_SCHEMAS:[^=]*=\s*&\[(.*?)\n\];", text, re.S)
    if not table_match:
        return []
    return [m.group(1) for m in re.finditer(r'name:\s*"([^"]+)"', table_match.group(1))]


def published_events(body: str, spans: dict[str, tuple[int, int]], schema_names: list[str]):
    """The event names a capability constructor body publishes, in either spelling.

    Returns `(names, resolved)`. `resolved` is `False` when the body uses the `events_of!`
    spelling but the lookup could not be performed (a missing table, or a control absent from
    `CONTROL_STARTS`) — the caller reports that rather than treating it as “publishes nothing”,
    which is the failure mode that made the whole gate vacuous.
    """
    inline = INLINE_EVENTS_RE.search(body)
    if inline:
        return QUOTED_RE.findall(inline.group(1)), True

    macro = EVENTS_OF_RE.search(body)
    if not macro:
        return [], True  # no events field at all

    control = macro.group(1)
    span = spans.get(control)
    if span is None:
        return [], False
    start, length = span
    if start + length > len(schema_names):
        return [], False
    return schema_names[start : start + length], True


def main() -> int:
    if not PROPERTIES.exists():
        print(f"❌ {PROPERTIES} not found (run from the repo root)")
        return 1

    source = read_properties()
    plots_module = read_plots_capability_module()
    plots_constants = collect_plots_event_constants(read_plots_capability_schemas())
    signals = collect_signals()
    struct_emits = collect_struct_emits()
    struct_declares = collect_struct_declares()
    aliases = collect_type_aliases()
    spans = collect_control_spans()
    schema_names = collect_schema_names()

    def capability_bodies():
        """Yield `(body, is_plots)` for every capability constructor in both roots."""
        for match in CAPABILITY_RE.finditer(source):
            yield match.group(1), False
        for match in PLOTS_CAPABILITY_RE.finditer(plots_module):
            yield match.group(1), True

    def events_for(body: str, is_plots: bool):
        if is_plots:
            return plots_published_events(body, plots_constants)
        return published_events(body, spans, schema_names)

    def resolve_owner(capability: str) -> tuple[str, bool]:
        """The struct that should carry this capability's emit sites, and whether it was named
        explicitly (a convention guess that resolves to nothing is reported, not accepted)."""
        if capability in PRODUCER_ELSEWHERE:
            return PRODUCER_ELSEWHERE[capability][0], True
        candidate = pascal_case(capability)
        # Follow crate type aliases (`Grid` -> `GridWidget`) however many hops.
        seen = set()
        while candidate in aliases and candidate not in seen:
            seen.add(candidate)
            candidate = aliases[candidate]
        return candidate, False

    unresolved: list[tuple[str, str]] = []
    unemitted: list[tuple[str, str, str, str]] = []
    unattributable: list[tuple[str, str, str]] = []
    unpublished: list[tuple[str, str, str]] = []
    pairs = 0
    distinct: set[str] = set()

    for body, is_plots in capability_bodies():
        name_match = NAME_RE.search(body)
        if not name_match:
            continue
        capability = name_match.group(1)
        events, resolved_ok = events_for(body, is_plots)
        if not resolved_ok:
            # The `events_of!` lookup could not be performed, so this capability's published
            # names are *unknown*, not empty. Skipping it here is exactly the vacuity this gate
            # was fixed to remove, so it is a finding rather than a silent `continue`.
            unattributable.append((capability, "<events_of! lookup failed>", "EVENT_SCHEMAS"))
            continue
        if not events:
            continue

        struct, explicit = resolve_owner(capability)
        if capability in SHARED_PRODUCERS:
            struct = SHARED_PRODUCERS[capability]
            explicit = True
        owned = struct_emits.get(struct)

        for event in events:
            pairs += 1
            distinct.add(event)

            resolved = {event, f"{event}_signal"} & signals
            if not resolved:
                published = PUBLISHED_EVENT_ALIASES.get((capability, event))
                if published and published in signals:
                    resolved = {published}
            if not resolved:
                alias = ACCESSOR_ALIASES.get(event)
                if alias and alias in signals:
                    resolved = {alias}
            if not resolved:
                unresolved.append((capability, event))
                continue

            # An accessor named `<field>_signal` reads the field `<field>`. The emit set records
            # the field a `.emit(..)` was called on, so include that base name; otherwise a
            # wrapper signal (`CanvasPointerEvent`) looks unemitted even though its accessor and
            # its `emit_at` call site are both present.
            resolved |= {
                name[: -len("_signal")] for name in resolved if name.endswith("_signal")
            }

            if event in DATA_SOURCE_SIGNALS:
                continue

            if owned is None:
                # The struct-name convention did not find a type with impl blocks, so the
                # emission cannot be attributed. Reported rather than assumed correct.
                unattributable.append((capability, event, struct))
                continue

            if not (resolved & owned):
                unemitted.append((capability, event, ", ".join(sorted(resolved)), struct))

    # ── Reverse direction ─────────────────────────────────────────────────────
    #
    # The checks above ask whether every *published* name is backed by an emit. Nothing asked the
    # mirror question: is every name a control *emits* actually published? A signal that is
    # declared `pub`, emitted from production code, and documented — but absent from the table —
    # is rejected by `connect_event` with `UnknownCommand`, so the control's own documented event
    # cannot be subscribed to by name at all. 24 such names were found across 13 capabilities when
    # this direction was added; `Slider::slider_pressed`/`slider_released`, `ToolButton::triggered`,
    # `ChartWidget::data_point_unhovered` and `FileDialog::current_changed` are all emitted and
    # tested, so each was reachable by a Rust field accessor and by nothing else.
    #
    # Only names the struct **both declares and emits** count, which is what keeps framework noise
    # out: `BaseWidget`'s `hover`/`mouse_down`/`focus_gained` are declared there but emitted by
    # `BaseWidget` rather than by the control, so no capability owns them.
    for body, is_plots in capability_bodies():
        name_match = NAME_RE.search(body)
        if not name_match:
            continue
        capability = name_match.group(1)
        published, resolved_ok = events_for(body, is_plots)
        if not resolved_ok:
            continue
        published = set(published)
        struct, _ = resolve_owner(capability)
        if capability in SHARED_PRODUCERS:
            struct = SHARED_PRODUCERS[capability]
        declared = struct_declares.get(struct, set())
        emitted = struct_emits.get(struct, set())
        for signal in sorted(declared & emitted):
            base = signal[: -len("_signal")] if signal.endswith("_signal") else signal
            if signal in published or base in published:
                continue
            if signal in DATA_SOURCE_SIGNALS:
                continue
            unpublished.append((capability, signal, struct))

    failures = 0
    print(f"Published events: {pairs} pairs across {len(distinct)} distinct names")
    print(f"Public signal names discovered: {len(signals)}")
    print(f"Structs with attributed emit sites: {len(struct_emits)}")
    print()

    if unresolved:
        failures += 1
        print(f"❌ {len(unresolved)} published event(s) resolve to NO signal:")
        for capability, event in unresolved:
            print(f"   {capability}: {event}")
        print()
        print("   Such a name is accepted by `connect_event` and never delivered.")

    if unemitted:
        failures += 1
        print(f"❌ {len(unemitted)} published event(s) have a signal their widget never emits:")
        for capability, event, signal, struct in unemitted:
            print(f"   {capability}: {event}  (signal `{signal}`, struct `{struct}`)")
        print()
        print("   The signal exists, so a caller can subscribe and will never be called.")

    if unattributable:
        failures += 1
        print(f"❌ {len(unattributable)} published event(s) could not be attributed to a struct:")
        for capability, event, struct in sorted(set(unattributable)):
            print(f"   {capability}: {event}  (expected struct `{struct}`)")
        print()
        print("   Add the capability to PRODUCER_ELSEWHERE with the type that emits its events,")
        print("   or fix the `canonical_name` so the convention resolves.")

    if unpublished:
        failures += 1
        print(f"❌ {len(unpublished)} emitted signal(s) are NOT published by their capability:")
        for capability, signal, struct in sorted(unpublished):
            print(f"   {capability}: {signal}  (struct `{struct}`)")
        print()
        print("   The control emits and documents it, but `connect_event(name, event)` answers")
        print("   `UnknownCommand`, so it can only be reached through the Rust field accessor.")
        print("   Add the name to the capability's `events:` list, or mark the signal internal.")

    if failures:
        return 1

    print("✅ capability events: every published name resolves to a signal its own widget emits")
    return 0


if __name__ == "__main__":
    sys.exit(main())
