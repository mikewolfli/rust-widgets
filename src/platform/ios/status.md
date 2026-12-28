<!-- SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com) -->
<!-- SPDX-License-Identifier: MIT -->

# iOS Backend Status

## UIKit family

This backend is the UIKit backend for **iOS, tvOS, visionOS and Mac Catalyst**, selected by the
`apple_uikit` cfg alias (`build.rs`): `target_vendor = "apple"` and `target_os` in
`{ios, tvos, visionos}`. It used to be selected by `target_os = "ios"`, which meant tvOS and
visionOS compiled the module but `create_native_platform` never chose it — they silently fell
through to `unknown-runtime-stub`. watchOS is excluded because `objc2-ui-kit` does not provide
`UIWindow` there. All four targets (plus the two Simulator targets) are `cargo check`-clean;
see `docs/log/log-20261019-1.md` §10.

## Current Status

The iOS backend (`src/platform/ios/`) is a **state-driven** backend. It
implements the `Platform` contract — widget creation, geometry, text,
visibility, enablement, menu tree, list/combo data, clipboard, drag/drop, IME
and accessibility metadata — through `BackendState<IosHandleKind>`.

The one thing the host owes the library is a **window** to paint into. That is
the single UIKit object this backend creates (`native::create_ui_window` in
`src/platform/ios/native.rs`), and it is gated behind
`#[cfg(all(apple_uikit, feature = "ios-uikit-ffi"))]`. Elsewhere the
backend runs in pure state mode.

## BLUE15: no per-kind UIKit controls

The backend used to instantiate a real `UIView` per logical widget —
`UIButton`, `UILabel`, `UISwitch`, `UITextField`, `UIPickerView`,
`UITableView`, `UIProgressView`, `UISlider`, `UIScrollView`,
`UIAlertController`, `UIStackView`, `UIActivityIndicatorView` — and mirror every
state mutation into it through `native::*` helpers (`store_native_view`,
`add_as_subview`, `wire_button_action`, `set_native_text`, `set_native_frame`,
`set_native_hidden`, `set_native_enabled`).

Under the self-drawn strategy (BLUE15 #55/#56) the library paints every
`WidgetKind`, so the host supplies a **window plus a drawing surface** and
nothing per-kind. The control creators, the view registry, the `ButtonTarget`
Objective-C class and its event queue existed only to serve that path and have
been **deleted** (#59: delete means delete).

The host attaches its view with `MobilePlatformExtension::attach_to_native_view`,
and widgets are then displayed through `Platform::mount_surface` — see below.

## What is implemented

| Area | Status | Notes |
|---|---|---|
| `Platform` contract (`create_window` + full window contract) | ✅ Implemented | state-backed, with parent/kind validation |
| `UIWindow` creation | ✅ Implemented | real `UIWindow` with a root view controller, visible |
| Per-kind UIKit controls (`UIButton` / `UILabel` / …) | ⛔ Deleted | BLUE15 #59 — the library paints them |
| **Widget surfaces** (`mount_surface` + repaint queue) | ✅ Implemented | records which widgets are displayed and returns their frames |
| Menu tree (MenuBar/Menu/MenuItem) | ✅ Implemented | in-process tree + injectable trigger queue |
| ComboBox / ListBox data paths | ✅ Implemented | shared list-data tables |
| Show / hide / geometry / text / enabled | ✅ Implemented | logical state round-trips |
| Clipboard | ✅ Implemented | system `UIPasteboard`: text, HTML, and **application-defined pasteboard types** (`setData:forPasteboardType:` with a read-back) |
| Displays | ✅ Implemented | `UIScreen.screens()`/`mainScreen()` on the main thread; bounds, scale and primary flag; empty off the main thread or without the UIKit FFI. `display_of_window` reads the window's own `UIWindow.screen()` (winit's lookup) rather than guessing the primary screen |
| Safe area | ✅ Implemented | `safe_area_insets(window_id)` reads the recorded `UIWindow`'s `UIView.safeAreaInsets` on the main thread. `None` when the window is unknown, the call is off the main thread, or the UIKit FFI is absent — never the widget's portrait-phone default, which would fabricate a notch |
| System appearance | ✅ Implemented | `system_theme()` reads `UITraitCollection.currentTraitCollection().userInterfaceStyle`; `Some(true)` = dark, `Some(false)` = light, `None` for `Unspecified`, off-main-thread, or no FFI |
| Drag & drop | ✅ Implemented | injectable drop-event queue |
| IME / accessibility **metadata** (the per-widget flags and names) | ✅ Implemented | `BackendState` fields: `set_widget_ime_enabled` and `set_widget_accessibility_name` round-trip a boolean and a string |
| IME **bridge** | 🔶 Library callbacks available; host wiring required | `ime_bridge()` keeps composition state; `ime` remains false until the host reports that its input component and both callbacks are connected. The sample host does not yet forward marked text |
| Accessibility **bridge** | ⛔ Not implemented | `accessibility_bridge()` returns `None` and `accessibility` is false |
| Print facts | ✅ Implemented | honest error: `UIPrintInteractionController` is not bound |
| **Input delivery into widgets** | 🔶 Library entry ready — host forwarding not wired | The Rust side provides `widget::runtime::dispatch_pointer_event(root, event, point)` (focus/hover/capture included) and `dispatch_event(id, event)`; both are implemented and host-tested. What is missing is the UIKit host side: the view's `touchesBegan`/`touchesMoved`/`pressesBegan` handlers must translate and forward events into those entry points. This distinction replaces the earlier bare `⬜ Not wired`, which did not say that the library entry point already exists |

### How a widget reaches the screen

The host owns the pixels; the library hands them over as a frame.

```text
1. host:  attach_to_native_view(ui_view_handle)
2. host:  mount_surface(parent, widget_id, rect)   -> true
3. library: invalidate_surface(widget_id)          -> queued (coalesced)
4. host:  take_pending_repaint()                   -> Some(widget_id)
5. host:  render_frame(widget_id, size, clear)     -> RGBA, blit it
6. host:  unmount_surface(widget_id) on teardown
```

In step 3-4 the queue is the backend's, so the host learns *which* widget went
stale rather than repainting everything. Pinned by
`ios_hosts_widget_surfaces_and_queues_repaints`.

### Input is not yet delivered into widgets

`mount_surface` makes a widget **visible**; it does not make it **interactive**.

The **library** entry point already exists and is exercised by the host test suite:
`crate::widget::runtime::dispatch_pointer_event(root, event, point)` translates a pointer into
focus, hover, pointer capture and the target widget's `handle_event`, and
`dispatch_event(id, event)` delivers to an already-known target. The gap is on the **host** side,
not in the library: a UIKit host must translate its touches and keys and forward them into those
entry points. Until that wiring exists in the host layer, this backend paints but does not react.

## Capabilities (honest contract)

`IosMobilePlatform::capabilities()` declares the flags explicitly rather than
inheriting desktop defaults:

- `dpi_scaling: cfg!(all(apple_uikit, feature = "ios-uikit-ffi"))` — `true` exactly
  when `dpi_scale_factor()` can read `UIScreen.scale` (2x/3x on real devices). A preview build
  without the UIKit FFI reports `false` rather than the fabricated `1.0`.
- `ime` — false until the host has connected its text input to both
  `rw_ios_ime_marked_text` and `rw_ios_ime_commit` and calls `rw_ios_set_ime_ready(1)`.
  Call `rw_ios_set_ime_ready(0)` before detaching or destroying that input. The setter returns
  `1` for these values and `0` for any other value without changing the state. This declaration
  is process-wide; hosts must coordinate it if they have multiple input components. It does not
  indicate current focus or prove an IME event has been delivered. The bridge and existing
  callbacks remain callable while the flag is false. Existing hosts that previously relied on
  an unconditional true bit must explicitly report readiness after completing the wiring and
  re-read bit 1 of `rw_platform_capabilities()` when it changes. The IME diagnostic checks the
  declaration and bridge presence, not native event delivery.
  The repository's UIKit sample forwards committed text only and must not report readiness yet.
  The mobile host ABI is separate from the generated shared C header; iOS host code can declare
  the entry points as:

  ```c
  #include <stdint.h>
  int32_t rw_ios_set_ime_ready(int32_t ready);
  int32_t rw_ios_ime_marked_text(const char *text, int32_t cursor_utf16);
  int32_t rw_ios_ime_commit(const char *text);
  ```
- `accessibility: false` — `accessibility_bridge()` is not implemented. Per-widget metadata is
  a flag store, not an accessibility bridge.
- `native_menu: false` — the menu is an in-process tree served through an
  injectable queue, **not** an OS menu. This is asserted by
  `ios_platform_reports_explicit_mobile_capabilities`.
- `clipboard: cfg!(all(apple_uikit, feature = "ios-uikit-ffi"))`, `open_external: false` —
  the two host services, now answered separately. The clipboard is `UIPasteboard`
  (`super::native`), reached through objc2-ui-kit; the flag and the trait method bodies are
  produced from the same `cfg`, so a build without the UIKit FFI reports `false` and keeps the
  in-process record. Writes are confirmed by a read-back, because `setString:` reports nothing.
  `open_external` stays `false`: opening a URL needs the app's own `UIApplicationDelegate`.
  Asserted by `ios_platform_reports_explicit_mobile_capabilities` and
  `the_clipboard_flag_matches_its_backend`.
- `text_scale: 1.0` — iOS's `UIContentSizeCategory` is a category name rather than a multiplier,
  and mapping it needs the app's preferred content size, which this backend cannot observe. The
  trait's honest default is kept rather than guessing a factor from the category.

## Build and test

```bash
# Host (feature-gated preview backend; UIKit code is compiled out)
cargo test --lib --no-default-features --features "mobile-api" platform::ios

# iOS target cross-compile (installs: rustup target add aarch64-apple-ios-sim)
cargo check --target aarch64-apple-ios-sim --no-default-features \
  --features "ios ios-uikit-ffi"
```

## Honest boundaries

Client-verified facts for this revision:

- The **host** test suite runs the state backend and is green on every host
  (`cargo test --no-default-features --features desktop --lib`).
- The **Simulator probe** (`tools/run_ios_testapp.sh`) was re-run on a real Mac
  host (macOS 15.7.3 / Apple M4, Xcode 26.2) against the iOS 26.2 (`iPhone 17
  Pro`) simulator on 2026-10-15: the current check set — including
  `destroy_unmounts`, `dpi_claim_matches_the_measurement` and `quit_is_clean` —
  passes (`RESULT: PASS`, 12 checks). The `ios-uikit-ffi` build and the
  `aarch64-apple-ios-sim` cross-compile are covered by that run; the raw output
  is in `docs/platform/real-device-verification.md` §4.
- **Physical device is still unverified**: every run is on the Simulator
  (`aarch64-apple-ios-sim`), never a physical iPhone.
- `create_ui_window` uses `initWithFrame:` (scene-less) because the library has
  no access to a `UIWindowScene` instance; `initWithWindowScene:` would be the
  modern path once a scene is threaded through by the host app.
- The library ships no AndroidX-equivalent framework dependency; UIKit is the
  system framework, so no bundling is required.
