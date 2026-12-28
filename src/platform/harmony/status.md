<!-- SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com) -->
<!-- SPDX-License-Identifier: MIT -->

# HarmonyOS Backend Status

## Current Status

The HarmonyOS backend (`src/platform/harmony/`) is a **state-driven** backend.
It implements the full `Platform` contract — widget creation, geometry, text,
visibility, enablement, menu tree, list data, clipboard, drag/drop, IME and
accessibility metadata — entirely in-process through
`BackendState<HarmonyHandleKind>`.

No ArkUI object is created. The library paints every `WidgetKind` itself
(`src/widget/`), so a native ArkUI control has no role. What the backend owes a
widget is a surface, and it supplies one: `mount_surface` records that the widget
is being displayed and queues a repaint the ArkTS host drains to fetch the frame.
The host is what puts pixels on screen, and with `feature = "xcomponent"` the reverse
direction is wired too: ArkUI's own `XComponent` delivers touch, mouse, key and focus
into the widget tree (see "The XComponent bridge" below).

The backend's *compile and link* state has been verified for a long time. Since
2026-10-15 the library also **runs** on a real OpenHarmony 6.0.0 (API 20) aarch64
target: `tools/run_harmony_testapp.sh` copies a native ELF to a connected emulator
over `hdc` and asserts what it prints there. That run covers the portable surface,
not ArkUI — "Runtime on a live target" below states what it does and does not
prove.

## How the backend is selected

This is the part that is easy to get wrong, and was wrong before the OpenHarmony
SDK made it testable.

| | Discriminator | Value |
|---|---|---|
| OpenHarmony target | `target_env` | `"ohos"` |
| OpenHarmony target | `target_os` | **`"linux"`** |
| OpenHarmony target | `target_family` | `"unix"` |

Every `*-unknown-linux-ohos` target reports `target_os = "linux"`. A backend
selected with `cfg(target_os = "ohos")` therefore **never** matches, and the
build silently fails to select any backend (or, worse, picks the GTK-only
`LinuxPlatform`, which cannot exist on OpenHarmony).

The single source of truth is
[`crate::platform::profile::is_openharmony_target`](../profile.rs), and the
selection in `src/platform/runtime.rs` uses `target_env = "ohos"`. The `harmony`
Cargo feature remains the way to select the backend on a *non*-OpenHarmony host
for development and testing.

## What is implemented

| Area | Status | Notes |
|---|---|---|
| `Platform` contract (all `create_*`) | ✅ Implemented | state-backed, with parent/kind validation |
| Menu tree (MenuBar/Menu/MenuItem) | ✅ Implemented | in-process tree + injectable trigger queue |
| ComboBox / ListBox data paths | ✅ Implemented | shared list-data table |
| Show / hide / geometry / text / enabled | ✅ Implemented | logical state round-trips |
| Clipboard | ✅ Implemented | the system `OH_Pasteboard` over UDMF, including **application-defined MIME types** through `OH_UdmfRecord_AddGeneralEntry`/`GetGeneralEntry` (with a UTD lookup fallback for MIME types the platform registers) |
| Displays | ✅ Implemented | `OH_NativeDisplayManager_CreateAllDisplays` + `GetDisplayPosition` + `GetDefaultDisplayId`; empty on a host build, real metrics on a device target |
| System appearance | ⛔ Not implemented | the native SDK exposes `OH_ArkUI_RegisterSystemColorModeChangeEvent` (a callback on an `ArkUI_NodeHandle`), not a synchronous query. Reporting `None` is the honest answer until the XComponent bridge caches the last callback value; inventing a light default would claim a preference the OS did not state |
| Text scale | ⛔ Not implemented | the native surface exposes no `fontScale` equivalent without the ArkTS `Configuration`; the trait's `1.0` ("no preference reported") is kept |
| Safe area | ⛔ Not implemented | `OH_WindowManager_GetWindowAvoidArea(windowId, …)` exists (API 15+), but it needs the ArkTS-created window id. The bridge holds an ArkUI `XComponent` (`OH_NativeWindow`), not a window-manager id, so `safe_area_insets()` answers `None` instead of guessing on-screen insets. Supplying the id is a host-contract extension, not a backend fix |
| Drag & drop | ✅ Implemented | injectable drop-event queue |
| IME / accessibility **metadata** (per-widget flags and names) | ✅ Implemented | `BackendState` fields that round-trip a boolean and a string |
| Accessibility **bridge** | ✅ Implemented (`feature = "xcomponent"`) | `HarmonyAccessibilityBridge` over the XComponent's `ArkUI_AccessibilityProvider`; see below |
| IME **bridge** | 🔶 Library callbacks available; host wiring required | `ime_bridge()` keeps composition state; `ime` remains false until the host reports that its input component and both callbacks are connected. XComponent key handling alone is not composition input |
| Typed widget-trigger events | ✅ Implemented | delegated to the shared `BackendState` queue |
| Backend auto-selection on `ohos` target | ✅ Implemented | via `target_env`, see above |
| **Widget surfaces** (`mount_surface` + repaint queue) | ✅ Implemented | records which widgets are displayed; the ArkTS side pulls frames, **and the bridge is told** so input can be routed |
| **ArkUI XComponent bridge** (`feature = "xcomponent"`) | ✅ Implemented | binds `OH_NativeXComponent`; see below |
| **Input delivery into widgets** | ✅ Implemented via the bridge | touch / mouse / key / focus callbacks route into the widget tree |

## The XComponent bridge

`src/platform/harmony/xcomponent.rs` closes the two gaps this table used to record as
"⬜ Not implemented" and "⬜ Not wired" — they were one gap, because without an
`OH_NativeXComponent` the backend could neither receive a surface nor an event.

ArkUI's `XComponent` hands its native side an `OH_NativeXComponent*`; the ArkTS `onLoad` passes
that pointer to `rw_harmony_bind_xcomponent`, and from there the bridge registers:

| Native entry point | Callback | What the library gains |
|---|---|---|
| `OH_NativeXComponent_RegisterCallback` | `OnSurfaceCreated` / `Changed` / `Destroyed` | a surface to draw into, and its size and offset |
| the same block, `DispatchTouchEvent` | `OH_NativeXComponent_GetTouchEvent` | multi-contact input → `Event::Touch*` |
| `OH_NativeXComponent_RegisterMouseEventCallback` | `DispatchMouseEvent` / `DispatchHoverEvent` | click, move, hover → `Event::Mouse*` |
| `OH_NativeXComponent_RegisterKeyEventCallback` | key down | typing → `Event::KeyPress`, with the modifier state from `OH_NativeXComponent_GetKeyEventModifierKeyStates` |
| `OH_NativeXComponent_RegisterFocusEventCallback` / `Blur` | focus / blur | the library's focus model |
| `OH_NativeXComponent_GetNativeAccessibilityProvider` (`@since 13`) | — | the component's `ArkUI_AccessibilityProvider`, which `accessibility_bridge()` posts through |
| `OH_NativeXComponent_SetNeedSoftKeyboard` (`@since 12`) | — | ArkUI raises the on-screen keyboard for this component when a text control takes focus |

Design points worth knowing before editing it:

- **The modifier bits must be translated, not passed through.** ArkUI's
  `ArkUI_ModifierKeyName` is `CTRL=1, SHIFT=2, ALT=4`; the widget layer's encoding (see
  `windows/canvas.rs::current_modifiers`) is `SHIFT=1, CTRL=2, ALT=4`. Passing ArkUI's word
  through would swap Control and Shift, so each bit is mapped explicitly. `FN` has no
  widget-layer counterpart and is dropped rather than folded into another key.
- **Only an OpenHarmony target links the SDK.** `build.rs` emits `-lace_ndk.z` for
  `target_env = "ohos"` only, and the declarations and call sites are gated to match. On any
  other target `feature = "xcomponent"` still compiles and its unit tests still run; the
  bridge is simply inert, and says so. Without that split no host `cargo test` could link at
  all, so nothing in this directory was testable on a developer machine.
- **A device profile is required for the bridge to have an entry point.**
  `rw_harmony_bind_xcomponent` lives in `src/bindings/`, which `src/lib.rs` gates on
  `any(desktop, jni, mobile-api)`. A build with `xcomponent` but no device profile compiles
  the bridge out and links no `libace_ndk.z` while still succeeding —
  `tools/check_harmony_cross.sh` builds the bridge and asserts the library is `NEEDED`, that
  the SDK symbols are referenced, and that the C entry point is **exported**.
- **Hand-written `extern "C"`, not bindgen.** The declarations are a few dozen lines and this
  crate has no bindgen dependency. Each function records the header's own `@since`, and the
  module documents the SDK version it was transcribed from
  (OpenHarmony 6.0.0.46 Beta1).
- **Enums are mapped explicitly, never `transmute`d.** `TouchEventType` and
  `MouseEventAction` are `repr(C)` over SDK enums, so an out-of-range value reaching a
  `transmute` would be undefined behaviour. `from_raw` keeps an `Unknown`/`None` arm for it.
- **`touch` is orthogonal.** `Event::Touch*` is itself gated on `feature = "touch"`, so the
  bridge's touch arms carry the same gate and drop contacts at `debug` when it is off —
  identical to how the Windows canvas treats `WM_TOUCH`.
- **A thread guard refuses foreign callbacks.** The widget runtime is thread-local and ArkUI
  calls back on its own main thread; a callback from elsewhere would dispatch into a
  *different* registry and the events would vanish with no error, so it is refused and logged.
- **`on_surface_changed` does not run layout.** It queues a resize trigger and lets the
  message loop re-run the layout — re-entering a control tree's layout from inside ArkUI's own
  layout pass is how a resize becomes a stall.
- **Off by default.** `xcomponent` links `ace_ndk` and needs the SDK's headers, so a build
  without the SDK must still compile; that is principle #37's "honest absence" applied to a
  build configuration. `rw_harmony_bind_xcomponent` returns `false` with a logged reason in
  such a build, rather than failing to link.

Verified with the SDK's real headers:

```bash
OHOS_SDK_NATIVE=<sdk>/linux/native cargo ohos check -t aarch64 --lib \
  --no-default-features --features "harmony xcomponent desktop-runtime controls-custom"
OHOS_SDK_NATIVE=<sdk>/linux/native cargo ohos check -t aarch64 --lib \
  --no-default-features --features "harmony xcomponent touch i18n controls-native desktop-runtime"
```

Both pass, and `cargo check --lib --features "harmony xcomponent desktop-runtime"` on the host
is warning-free.

## How a widget reaches the screen

The ArkTS host owns the pixels; the library hands them over as a frame.

```text
1. ArkTS: rw_harmony_bind_node(node_handle, widget_id)
2. ArkTS: rw_mount_surface(parent, widget_id, x, y, w, h)   -> true
3. library: invalidate_surface(widget_id)                    -> queued (coalesced)
4. ArkTS: id = rw_take_pending_repaint()                     -> the stale widget
5. ArkTS: rw_render_surface_frame(id, w, h, ...)             -> RGBA bytes
6. ArkTS: blit the RGBA into its Canvas, then rw_free_bytes(...)
7. ArkTS: rw_unmount_surface(widget_id) on teardown
```

Because the queue lives in the backend, the host learns *which* widget went stale
instead of repainting everything. Pinned by
`widget_surfaces_are_advertised_and_round_trip`.

Steps 2 and 4–6 cross the C ABI, and **before this round they had no entry point**:
`Platform::mount_surface`/`invalidate_surface` are Rust trait methods, and no
function produced frame pixels at all, so a host holding only the C ABI could not
display anything while this backend reported `supports_surfaces() == true`. The
surface functions now exist (`rw_mount_surface`, `rw_resize_surface`,
`rw_unmount_surface`, `rw_invalidate_surface`, `rw_supports_surfaces`,
`rw_take_pending_repaint`, `rw_render_surface_frame`) and are published in
`include/rw_generated.h`, so the flow above is executable rather than aspirational.

`rw_report_window_resize(window_id, w, h)` is the seventh piece: OpenHarmony
delivers a size change to the ArkTS component's `onAreaChange`, not to this backend,
so without forwarding it here the window's layout never re-runs after a resize.

`mount_surface` makes a widget **visible**; it does not by itself make it
**interactive**. Interactivity comes from the bridge: `mount_surface` now also tells
`xcomponent::set_mounted_widget`, and the component's callbacks route touches and
keys into the widget tree through `dispatch_pointer_event` / `dispatch_event`.

That call was missing until 2.8.3, and its absence was invisible: every callback
opens with `mounted_widget() else { return; }`, so the bridge bound its callbacks
successfully, reported success, and then dropped every event on the first line. The
`rw_harmony_on_*` entry points remain for a host that drives input itself.

## Capabilities (honest contract)

`HarmonyPlatform::capabilities()` declares the flags explicitly rather than
inheriting desktop defaults:

- `accessibility` — true on OpenHarmony when the `xcomponent` bridge has an attached
  `ArkUI_AccessibilityProvider` (`@since 13`); false on preview hosts and after the
  component is destroyed. The bridge object may exist without a provider. The provider
  posts notifications but does not yet answer accessibility tree queries.
- `dpi_scaling: cfg!(target_env = "ohos")` — `true` exactly when the
  `OH_NativeDisplayManager` binding is compiled in (an OpenHarmony target). The method behind
  it, `dpi_scale_factor()`, reads the primary display's `densityPixels`; on a host preview build
  the stand-in reports no display, so both the flag and the reading are honestly absent.
- `ime` — false until the ArkTS host has connected its text input to both
  `rw_harmony_ime_marked_text` and `rw_harmony_ime_commit` and calls
  `rw_harmony_set_ime_ready(1)`. Call `rw_harmony_set_ime_ready(0)` before detaching or
  destroying that input. The setter returns `1` for these values and `0` for any other value
  without changing the state. This declaration is process-wide; hosts must coordinate it if
  they have multiple input components. It does not indicate current focus or prove an IME event
  has been delivered. The bridge and existing callbacks remain callable while the flag is false.
  Existing hosts that previously relied on an unconditional true bit must explicitly report
  readiness after completing the wiring and re-read bit 1 of `rw_platform_capabilities()` when it
  changes. The IME diagnostic checks the declaration and bridge presence, not native event
  delivery. The embedded ELF test app is not an ArkUI host and cannot demonstrate that wiring.

  The mobile host ABI is separate from the generated shared C header; a native bridge used by
  the ArkTS host can declare the entry points as:

  ```c
  #include <stdint.h>
  int32_t rw_harmony_set_ime_ready(int32_t ready);
  int32_t rw_harmony_ime_marked_text(const char *text, int32_t cursor_utf16);
  int32_t rw_harmony_ime_commit(const char *text);
  ```
- `native_menu: false` — the menu is an in-process tree served through an injectable
  queue, **not** an OS menu. This is asserted by `capabilities_are_explicit_and_honest`.
- `typed_widget_trigger: true` — implemented by this backend
  (`inject_widget_trigger_event`, `poll_widget_trigger_event`) over the shared queue,
  so it cannot be absent.
- `clipboard: cfg!(target_env = "ohos")`, `open_external: false` — the two host services, now
  answered separately. The clipboard is the system pasteboard: `super::pasteboard` binds
  `OH_Pasteboard` over UDMF from the SDK's `libpasteboard`/`libudmf`, and the flag is produced
  from the *same* `PASTEBOARD_AVAILABLE` constant the trait method bodies use, so a host build
  (where the inert stand-in compiles instead) reports `false` and an OpenHarmony target reports
  `true`. `open_external` stays `false`: opening a URL needs an `AbilityContext` this backend has
  no handle on. Asserted by `capabilities_are_explicit_and_honest` and
  `the_clipboard_flag_matches_its_backend`.

`supports_surfaces()` returns `true`: the backend records mounted surfaces and
queues repaints for the host to drain. That claim is now reachable from outside the
process, which it was not before — see "How a widget reaches the screen".

## Accessibility

`src/platform/harmony/accessibility.rs` implements `AccessibilityBridge` over the
component's `ArkUI_AccessibilityProvider`, obtained with
`OH_NativeXComponent_GetNativeAccessibilityProvider` at `bind` time. Each `notify_*`
method creates an event object, stamps the type and element id, sends it, and
destroys it — a real notification, not a log line.

It deliberately does **not** register the provider's query callbacks
(`ArkUI_AccessibilityProviderCallbacks`). Those must answer the accessibility
service's questions over C callbacks, and this crate has no C-ABI-stable view of its
own tree to answer with. A provider that can only reply "not found" is worse than
none: the service would treat it as authoritative and report the surface as having no
content, rather than falling back. Until the tree can be answered for, this half stays
unimplemented on purpose.

## Build and test

### Host (feature-gated preview backend)

```bash
cargo test --lib --no-default-features --features "harmony" platform::harmony
```

### OpenHarmony cross-compile

Requires the OpenHarmony SDK and [`cargo-ohos`](https://crates.io/crates/cargo-ohos),
which computes the cross environment (sysroot, per-target clang, cc-rs / bindgen /
pkg-config flags, `-D__MUSL__`) so that **C dependencies compile against the
OpenHarmony sysroot instead of the host's headers**.

```bash
cargo install cargo-ohos --locked
export OHOS_SDK_NATIVE=/path/to/ohos-sdk/linux/native   # the SDK's `native` dir

# Backend auto-selected from the target — no `harmony` feature needed.
cargo ohos build -t aarch64 --no-default-features \
  --features "desktop,touch,i18n,serde,serde_json"
```

The `-t` short names are `aarch64`, `armv7`, `x86_64` (and `loongarch64`, see
below); the full triples are also accepted.

Verified: `aarch64`, `armv7` and `x86_64` each **build and link** a real
`librust_widgets.so` whose ELF machine type matches the triple, with 0 warnings;
`cargo ohos clippy --all-targets -- -D warnings` is clean; and the host test
suite covers the widget lifecycle, menu tree, dialogs, extended controls, trigger
events and the capability contract.

**Two failure modes worth knowing**, both of which cost real debugging time:

1. **`cargo check` never links.** It type-checks only, so it cannot catch a
   missing sysroot — the C dependencies in the graph (`minimp3-sys`, …) only fail
   when they are actually compiled. Use `cargo ohos build`.
2. **Setting just `CARGO_TARGET_*_LINKER` is not enough.** That leaves C
   compilations using the *host* headers (no sysroot, no `-D__MUSL__`), and the
   resulting `--target` mismatch surfaces as
   `Relocations in generic ELF (EM: 183)` / `file in wrong format`, or as
   `bits/alltypes.h: file not found`. Let `cargo ohos` set the whole environment.

### Runtime on a live target

`tools/run_harmony_testapp.sh` is the OpenHarmony analogue of the iOS and Android
test-app runners: build → copy over `hdc` → run → assert. It consumes a target that
is **already connected** (booting is DevEco's job — see the host notes below).

```bash
bash tools/run_harmony_testapp.sh
```

Verified 2026-10-15 on a DevEco emulator instance (`Pura X View`, HarmonyOS
6.0.0(20)); the guest identifies itself as `OpenHarmony-6.0.0.47`, API 20, kernel
5.10.210 aarch64. `examples/embedded_host.rs` ran to completion there:

```text
[4/4] Checking the run
      ok   DEMO_PROFILE=embedded
      ok   SUPPORTS_SURFACES=true
      ok   DONE
✅ OpenHarmony runtime verification PASSED (embedded_host, target=127.0.0.1:5555)
```

**What this proves.** The library's portable surface executes on a real OpenHarmony
userland: the build-identity queries, the frame budget, the frame-paced task queue,
surface allocation with an explicit stride, the row copier, the engine registry and
the capability contract.

**What it does not prove.** No ArkUI object, `XComponent` or NAPI callback is
exercised — that needs a `.hap` carrying an ArkTS host, which this repository does
not build (see `docs/plans/harmony_integration.md`). The probe therefore uses the
`embedded` profile: a `desktop` build for this triple links `libace_napi.z.so`, whose
own dependency `libark_jsruntime.so` is not resolvable from an `hdc shell` process
(there is no ArkTS VM outside an application sandbox), so it dies in the loader with
`rc=127` before `main` runs. It is the *execution context* that limits this, not the
code.

Three host facts, each of which cost real time:

1. **The emulator must already be running.** Its `emulator-crash-service` watchdog
   kills a cold-booting instance about 21 s after launch (`Emulator snapshot boot
   timeout, try to restart`), which is *before* the guest finishes booting, so the
   instance cannot be supervised from a script.
2. **`unsupported host` is the no-target outcome.** With nothing connected the
   runner preflights and exits 2 rather than waiting for a timeout (principle #103).
3. **`hdc is not connected, hdc not init` in the emulator's own log is not a
   failure signal.** It is printed during startup even when `hdc list targets`
   reports the instance and every `hdc` command succeeds.

### Target support

| Triple | Status |
|---|---|
| `aarch64-unknown-linux-ohos` | ✅ builds and links (Tier 2) |
| `armv7-unknown-linux-ohos` | ✅ builds and links (Tier 2) |
| `x86_64-unknown-linux-ohos` | ✅ builds and links (Tier 2) |
| `loongarch64-unknown-linux-ohos` | ❌ cannot build with this SDK |

`loongarch64` is blocked for two independent reasons, neither of them this
crate's: rustup ships **no prebuilt std** (it is a Tier 3 target — “official
builds are not available”), and the SDK sysroot ships **no loongarch64 libc**, so
its C headers are incomplete (`bits/alltypes.h` is absent). Even past that, the
link would fail for want of `crti.o` / `-lc`. `cargo-ohos` documents the same
limitation independently: *“`loongarch64` is not supported in the latest SDK
(CMake) at the time of writing.”* `tools/check_harmony_cross.sh` asserts this
state positively, so if upstream ever fixes it the gate asks to be updated.

## Next Steps

1. Bind the ArkUI `Canvas` through N-API so the ArkTS side can act on the repaint
   queue directly. Input itself no longer needs this: the XComponent bridge delivers
   touch, mouse, key and focus into the widget tree.
2. Answer the accessibility provider's query callbacks, so a screen reader can walk
   the tree rather than only be told that nodes changed. This needs a C-ABI-stable
   view of `widget::runtime`'s tree, which is the reason it is unimplemented rather
   than merely unwritten — see "Accessibility" above.
3. Wire the native window/event loop to the `ohos` lifecycle callbacks; the
   ArkTS side drives the loop and polls `rw_poll_*` (see
   `docs/plans/harmony_integration.md`).
4. The cross-compile job in `.github/workflows/ci.yml`
   (`harmony-cross-check`) keeps the backend-selection contract from regressing, and
   `tools/check_harmony_cross.sh` now also builds and symbol-checks the
   `xcomponent` bridge on all three linkable ABIs.
