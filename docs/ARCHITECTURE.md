# Rust Widgets — Architecture Overview

> Last updated: 2026-11-11
>
> This is a snapshot of the current tree, not a roadmap. Counts and layout claims carry the gate
> that checks them; prose that no gate reads is written as prose, not as a CI guarantee.

## High-Level Architecture

```
┌─────────────────────────────────────────────────────────┐
│                    Application Layer                     │
│  (app, json_engine, c_abi)                              │
├─────────────────────────────────────────────────────────┤
│                    Widget Layer                          │
│  241 registered widget kinds                              │
│  Each: Widget + Draw + EventHandler + Signals           │
│  Sub-modules: base_widgets, input_widgets,               │
│               container_widgets, display_widgets,        │
│               special_widgets, view_widgets,             │
│               advanced_widgets, misc_widgets,            │
│               menu_toolbar, dialog, media_widgets,       │
│               nav_widgets, overlay_widgets, cupertino,   │
│               macos, companions  (charts: rust-widgets-plots)│
├─────────────────────────────────────────────────────────┤
│   Layout        │  Event       │  Style / Theme / Anims │
│   Absolute/Box  │  Mouse/Touch │  ThemeManager          │
│   Flow/Form     │  Keyboard    │  ThemeOverrides        │
│   Grid/Splitter │  Focus       │  Easing Functions      │
│   Stack/Uniform │  IME         │  - Keyframes           │
│                  │  Timer       │  - Transitions         │
├─────────────────────────────────────────────────────────┤
│                  Rendering Pipeline                      │
│  RenderCommand → PaintBackend (Software/SVG/WGPU)       │
│  RenderScene → SceneLayer → compose_with_backend()      │
│  GpuRenderer trait → WgpuRenderer (w/ WgpuDrawCommand)  │
├─────────────────────────────────────────────────────────┤
│                  Control Backend                        │
│  Routes every kind to its painting mechanism             │
│  ControlRoutePreference: CustomRequired for every kind   │
├─────────────────────────────────────────────────────────┤
│                  Platform Layer                          │
│  Windows (Win32) │ macOS (Cocoa / objc2) │ Linux (GTK) │
│  Wayland (verified against weston — wayland-compositor)  │
│  iOS (Simulator app — apple-native) │ Android (JNI)      │
│  HarmonyOS (state) │ wasm32 (browser) │ Embedded (engine)│
├─────────────────────────────────────────────────────────┤
│                  Core Infrastructure                    │
│  ObjectId, Rect/Size/Point, Color, Font, Signal, Error  │
│  i18n, Accessibility, Gesture Recognition, GPU Mgmt     │
└─────────────────────────────────────────────────────────┘
```

## Key Design Decisions

### One Creation Mechanism: the Library Paints Every Control
The host supplies a **window** and a **drawing surface**; the library paints every
`WidgetKind` itself. `ControlRoutePreference` keeps both variants declared —
`NativePreferred` and `CustomRequired` — so a deliberate future change is visible rather
than impossible, but the **policy** returns `CustomRequired` for every kind, and no backend
overrides a per-kind `create_*`. `tools/check_single_creation_mechanism.sh` fails if either
half of that stops being true.

> This section previously read "Native-First, Custom-Fallback", describing
> `NativePreferred` for Button/Label. That described the pre-BLUE15 model, where each
> logical widget became a real platform control. Under the self-drawn strategy that is
> exactly the duplication BLUE15 removes, and the gate has been asserting the opposite
> of this paragraph since. Corrected here rather than left as a description of machinery
> that no longer exists (principle #91).

### Dual Rendering Pipeline
Render commands flow through a unified `RenderCommand` enum but are executed by
different backends: `SoftwarePaintBackend` (CPU raster), `SvgPaintBackend` (SVG output),
or `WgpuRenderer` (GPU via wgpu — WIP for full feature parity).

### Signal System

Widgets use generic signals (`Signal1<T>`, `GenericSignal`) for event notification.
Signals are emitted on state changes and can be connected to closures or other widgets.

#### Signals vs. `EventHandler`: which one to use

Every widget has **two** notification mechanisms, and they answer different questions.
Knowing which is which is the difference between wiring a control correctly and
subscribing to something that never fires.

| | `EventHandler::handle_event` | Signals (`Signal1<T>`, …) |
|---|---|---|
| **Direction** | *Inbound* — the platform or the router hands the widget an `Event`. | *Outbound* — the widget tells the application something happened. |
| **Who implements it** | The widget. It is how a control turns a raw `Event` into its own behaviour (arming, toggling, editing, scrolling). | The application. Callers `connect(..)` a closure. |
| **Multiplicity** | Exactly one handler per widget — it is the widget's own event path. | Many subscribers per signal, all invoked. |
| **Reentrancy** | Called under the widget registry borrow, so an implementor must not mount or unmount widgets. | Callbacks run **unlocked**, so a callback may itself `connect` or `emit` (see `src/signal/`). |
| **Typical question it answers** | "What should this control do when the user presses it?" | "How does the application learn the user pressed it?" |

**The rule of thumb:** a widget `impl EventHandler` to *change its own state*, and
then *emits a signal* so the application can react. A widget that handles input but
never emits is not necessarily wrong (a `Label` has nothing to announce), but a widget
that announces something must do so through a signal.

#### Where the boundary runs inside `BaseWidget`

`BaseWidget` is the one place both mechanisms meet, so the split is defined there and
every control inherits it (`src/widget/base.rs`):

* `BaseWidget` holds seven **primitive** signals — `hover`, `mouse_down`, `mouse_up`,
  `key_down`, `key_up`, `focus_gained`, `focus_lost` — and its `handle_event` emits
  exactly those.
* It deliberately does **not** emit the **semantic** signals `clicked` or `changed`.
  Whether a click happened depends on the control's own gesture: a `Button` needs a
  press *and* a release while still armed, a `CheckBox` toggles, a `Slider` changes its
  value on drag. Only the control knows its gesture, so each emits these itself.

That is why "my widget never emits `clicked`" is usually not a bug: the control either
has no click concept (`Label`, `Panel`) or drives a different signal
(`Slider::value_changed`). Read the concrete control's own signals rather than expecting
the base to supply one.

#### Why they are not merged

`BaseWidget` supporting both is a deliberate design, not two systems that drifted
together. The inbound path (routing every raw platform event into a control) and the
outbound path (letting an application subscribe to *one* fact it cares about) have
different lifetimes, different multiplicity, and different locking requirements — a
single mechanism would have to be the weakest of all three. The cost is that the same
underlying fact ("the button was pressed") can be observed in more than one place; the
benefit is that neither path is forced to carry the other's constraints.

### Opt-in State Persistence

A settings file is the one artifact a user keeps across releases, so the library never writes one
implicitly. Restoring a session is a **host decision**, and the contract is deliberately narrow:

* A control implements `widget::save_state::SaveState` when it has user-visible state, declaring a
  format version plus `save_state`/`restore_state`. Bump the version to change the format; an older
  blob is then refused instead of misread.
* The framework moves bytes and nothing else. `widget::save_state::collect_save_state` walks a
  window (tree children **and** surfaces mounted under it) and returns `SavedState { key, version,
  bytes }` entries sorted by key; `restore_save_state` applies the entries whose version matches.
* The **key is supplied by the host**. `ObjectId`s are allocated at run time and cannot survive a
  restart, and a key derived from tree position would silently reattach state after a reorder.

Adopters are `Splitter`, `TabWidget`, `DockWidget`, `CollapsiblePane` and `Pagination`. The trait
is reached through `Widget::save_state_dyn`/`save_state_dyn_mut`, which default to `None`, so a
control opts out by doing nothing. This is the opt-in half of the decision recorded in
`docs/issues/issue-20261023.md` (C25); the automatic, reflective variant was rejected because it
would persist data the host owns and couple the settings format to private field layout.

### Where the `rw_` Prefix Belongs

The `rw_` prefix names the **C ABI** (`src/bindings/`), and stays there. A C caller gets
flat global symbols, so `create_button` would collide with anything else in the process —
the prefix is necessary at that boundary. Rust does not need it: a module path
(`rust_widgets::view::Node`) already provides the namespace, and a type prefix is the C
idiom rather than the Rust one. The prefix is therefore *confined*, not *spread*.

| Layer | Naming | Example |
|---|---|---|
| Rust API | module path, no prefix | `rust_widgets::view::Node`, `Button`, `WidgetKind` |
| C ABI | `rw_` prefix | `rw_create_widget_of_kind`, `rw_set_widget_property` |
| JNI bridge | the JVM's `Java_*` form | `Java_rust_1widgets_RustWidgets_nativeInit` |

`tools/check_rw_prefix_is_abi_only.sh` enforces it: no new `rw_*` **definition** outside
`src/bindings/`, and no ABI export outside `src/bindings/` or the JNI bridge. One accepted
exception is listed in the script with its reason (`RwError`/`RwResult`, settled public API).

### Device Profiles
Five mutually-exclusive profiles: `desktop` (default), `tablet`, `mobile`, `mini`,
`embedded`. Interaction add-ons (`touch`, `holographic`, `projection`) compose on top.

`build.rs` derives seven cfg aliases from them, and a module states its gate by *intent*
through those names rather than by re-deriving a conjunction at each call site:

| Alias | Condition | Meaning |
|---|---|---|
| `device_profile` | `desktop\|tablet\|mobile` | is this a device build? |
| `desktop_surface` | `desktop && !embedded` | a desktop build with a real OS runtime |
| `full_widgets` | `device_profile && !(mini\|embedded)` | full widget set + device transport |
| `widgets_unstripped` | `!(mini\|embedded)` | widget set not reduced |
| `stripped_widgets` | `mini\|embedded` | reduced set |
| `alloc_frugal` | `mini` | allocation budget applies |
| `embedded_surface` | `embedded` | embedded drawing surface |
| `declarative_view` | `full_widgets && !no-declarative-view` | the declarative view layer |

### Declarative View Layer, and Where It Is Available
The library is **retained**: a control is a long-lived object with an `ObjectId`. On top of
that, `rust_widgets::view` offers a **declarative** description of the tree (`View::build`
→ `Node` → `diff` → `Patch` → `apply`). React, Flutter and SwiftUI are declarative *and*
retained; the two axes are orthogonal.

| Profile | Declarative `view` layer |
|---|---|
| `desktop` / `tablet` / `mobile` | ✅ compiled **by default** — declarative and imperative may be mixed. Add `no-declarative-view` to leave it out |
| `mini` / `embedded` | ❌ **absent** — `add_child` only (allocation budget, and no caller that re-evaluates a view per frame) |

The gate is the single alias `declarative_view`, defined once in `build.rs` as
`device_profile && !stripped && !no-declarative-view`, so `crate::view`, `crate::json`
and `crate::app` cannot drift apart. `tools/check_view_platform_gate.sh` asserts all
four states: present by default, absent with the opt-out, absent on a stripped profile,
and absent on a build with no device profile.

## Module Map

| Directory | Purpose | File Count |
|-----------|---------|------------|
| `src/widget/` | All widget structs + traits | ~101 .rs files |
| `src/platform/` | Platform backends (8 platforms) | ~40 .rs files |
| `src/render/` | Rendering pipeline | ~20 .rs files |
| `src/event/` | Event system | ~9 .rs files |
| `src/layout/` | Layout engines | ~10 .rs files |
| `src/control_backend/` | Control creation routing | ~9 .rs files |
| `src/style/` | Animation + styling | ~5 .rs files |
| `src/theme/` | Theme management | ~3 .rs files |
| `src/gpu/` | GPU adapter management | ~3 .rs files |
| `src/quality/` | Adaptive quality system | ~5 .rs files |
| `src/core/` | Core types (Rect, Color, etc.) | ~9 .rs files |
| `src/wgpu_backend/` | WGPU renderer | ~5 .rs files |

### Editor layer and its features (BLUE31)

`src/widget/special_widgets/editor/` is the **shared lower layer** of the two editor controls.
It is not a third public editor:

| Path | Contents |
|---|---|
| `editor::syntax` | `LanguageId` (21 families), `LineState`, `TokenKind`, `TokenSpan`, `SyntaxHighlighter`, `BuiltinHighlighter` |
| `editor::caret` | `CaretStyle` |
| `editor::companions` | `FindBar` (the control that used to live in `markdown_editor`) |
| `editor::text` (private) | `TextPosition`, `DEFAULT_TAB_WIDTH` |

Dependency direction is one-way: `editor ← code_editor`, `editor ← markdown_editor`,
`editor ← crates/rust-widgets-suites`; the two widgets do not depend on each other. Each widget
re-exports the shared types, so `code_editor::syntax::*`, `code_editor::CaretStyle` and
`markdown_editor::FindBar` remain valid paths.

Cargo features: `code-editor`, `markdown-editor` and `builtin-languages` are independent; the
`default` set enables all three, while a profile-only build
(`--no-default-features --features desktop`) compiles neither editor. `builtin-languages` off
leaves `BuiltinHighlighter` as a stub that reports its language and produces no tokens.

`crates/rust-widgets-cli` (`rwui`) is the host-side tool built on the same generator: `check`
validates a project bundle, `json2rust --check` compares committed sources, and `fmt` normalises a
document.

## BLUE11 Improvements

### Completed
- **R10.1-R10.7**: Switch, SearchBox, Chip, Badge, SkeletonLoader, FAB, PullToRefresh
- **R10.8-R10.13**: BottomSheet, BottomNavigationBar, NavigationDrawer, AppBar, MobileDatePicker
- **R4.1**: Cargo.toml enhanced (authors, categories, include/exclude)
- **R4.2**: deny.toml created

### In Progress
- **R1.5-R1.6**: macOS objc2 migration (macos_objc2/ preview exists)
- **R3.1**: Test coverage expansion
- **R9.4**: pipeline/containers.rs splitting

## Restoring a scroll position (RW-58)

A saved workspace stores either a pixel offset (`ScrollableSurface`) or a row index
(`ScrollableRows`). Both are reachable from any widget handle — no downcast and no per-control
branch:

```rust
use rust_widgets::app::{SurfaceHandle, WidgetHandle};

enum SavedScroll {
    Pixels { x: i32, y: i32 },
    Rows { row: usize },
}

fn restore_scroll(handle: &SurfaceHandle, saved: SavedScroll) {
    match saved {
        // Pixel containers (ScrollArea, MdiArea) answer the ordinary property route.
        SavedScroll::Pixels { x, y } => {
            let _ = handle.set_scroll_position(x, y);
        }
        // Row containers (tables, lists, trees, list boxes) answer `scroll_row`.
        SavedScroll::Rows { row } => {
            let _ = handle.set_scroll_row(row);
        }
    }
    // Read back what the control accepted: it clamps against its own content/row count.
    let _accepted = (handle.scroll_position(), handle.scroll_row());
}
```

`set_scroll_row` writes the `scroll_row` property; every row container answers it through its own
`ScrollableRows` implementation, so the clamp and the unit stay in the control. A control that is
not a row container refuses the write and `scroll_row()` answers `None` — distinct from row `0`.
