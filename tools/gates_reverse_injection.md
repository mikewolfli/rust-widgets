# Gates — reverse-injection evidence

> **What this file is.** One line per `tools/check_*.sh`, recording **what was injected** to
> make the gate fail and **what it reported**. A gate that has never been shown to go red is
> indistinguishable from a gate that always passes, so a missing line is treated the same as a
> `NOT-RUN` gate: **unverified**.
>
> **Why it is not in the plans.** It is the gate suite's own record, not a requirement. It lives
> beside `tools/run_all_gates.sh`, which is the runner that consumes the suite, and
> `tools/check_gates_are_worth_running.sh` is what insists every gate has a line here.
>
> **Format.** `| <gate> | <injected> | <reported> |`. The `reported` column quotes the gate's own
> output, because "it failed" is a claim and the quote is the evidence.
>
> **Status column.** `✔` = verified in this round or a recorded earlier round; `—` = not yet
> injected. A `—` is an honest gap, not a pass.
>
> **Coverage is checked in both directions.** `tools/check_gates_are_worth_running.sh` fails when a
> `tools/check_*.sh` gate has no row here **and** when a row names a gate that is not on disk. A
> stale row describes a gate that cannot be run, so it is not evidence; delete it rather than
> leaving a phantom entry. The number of `—` rows, not a hand-maintained total, is the backlog.

## BLUE35 cross-gate preflight (2026-12-25)

The injections use private fake executables through `tools/test_cross_gate_preflight.py`;
they test gate classification, not the actual cross-compiled implementations.

| gate | injected | reported |
|---|---|---|
| `check_android_cross.sh` | installed ARM target; fake cargo exits 42 | exit 1; `FAIL: \`aarch64-linux-android\` does not compile with the APK's feature set.` |
| `check_ios_cross.sh` | installed device target; fake cargo exits 42 | exit 1; `FAIL: \`aarch64-apple-ios\` does not type-check with the iOS feature set.` |
| `check_macos_cross.sh` | installed x86_64 target; fake cargo exits 42 | exit 1; `FAIL: \`x86_64-apple-darwin\` does not type-check with the macOS backend feature set.` |
| `check_bsd_cross.sh` | installed FreeBSD target; fake cargo exits 42 | exit 42; `FAIL x86_64-unknown-freebsd: cargo check exited 42` |
| `check_macos_backends_clippy.sh` | installed target; fake cargo exits 42 | exit 1; `objc2 (macos) clippy command failed (exit 42); reproduce with:` |
| `check_profile_target_matrix.sh` | fake rustup target probe exits 42 | exit 1; `FAIL: cannot query installed Rust targets` |
| `check_harmony_cross.sh` | fake rustup target probe exits 42 | exit 1; `FAIL: cannot query installed Rust targets` |
| `check_gates_are_worth_running.sh` | isolated fixture: fake Python passes interpreter detection but returns 1 for the preflight tests | exit 1 after `[6/6] platform gate and iOS runner tests`; no final `check_gates_are_worth_running: OK` |
| `check_apple_native.sh` | isolated fixture: static thread-safety gate exits 42 | exit 42; `FAIL: Apple thread-safety check exited 42` |
| `check_redox_cross.sh` | isolated fixture: rustup toolchain query exits 42 | exit 1; `FAIL: cannot query Rust toolchains` |
| `check_redox_cross.sh` | isolated fixture: cargo cross-check exits 124 | exit 124; `TIMEOUT`, not a host-limited skip |
| `check_harmony_cross.sh` | isolated fixture: rustc target query exits 42 | exit 1; `FAIL: rustc cannot describe` |
| `check_harmony_cross.sh` | isolated fixture: SDK `llvm-readelf` exits 124 | exit 124; `TIMEOUT: inspecting`, not a successful bridge check |
| `check_present_matrix.sh` | isolated fixture: adb device query exits 42 | exit 1; `FAIL: adb device query exited 42`, not a host-limited skip |

`tools.test_cross_gate_preflight` also injects a gate exit 1 following an
`unsupported host` line into an isolated copy of `run_all_gates.sh`; the runner
reports `FAIL`, not `SKIP`. The fixtures do not establish native or cross-target
behavior.
The same fixture exercises `run_present_macos.sh`: two skipped backends exit 2;
a successful process without `present_smoke: PASS` exits 1. Neither fixture
establishes actual presentation.

The facts-matrix extraction regressions in `tools/test_platform_facts_matrix.py`
also exercise an impl-external method, a comment-only state macro, a macro variant,
a missing impl, and a stale matrix. Before the extraction fix, the tests reported
two failures and one error, including Windows `set_widget_value` marked `M` rather
than the default `·`; the updated facts gate runs the tests before checking the
generated document.

`tools/test_capability_flags_match_their_methods.py` additionally injects nested
`cfg!` claims, shorthand and block expressions, and incomplete clipboard and
asynchronous picker method pairs. The former parser omitted these expressions;
the capability gate now runs these fixtures before scanning backend source.

## Designer generator / registry agreement round (2026-09-30)

| gate | injected | reported |
|---|---|---|
| `check_generator_agrees_with_registry.sh` | removed the `btn` alias from `button_capability` in `src/widget/capability/properties.rs` (`aliases: &["pushbutton", "btn"]` → `&["pushbutton"]`) | `generator/registry agreement FAILED:` / `  - [0] the documented alias \`btn\` (for \`button\`) is no longer creatable, so a document spelling the control \`btn\` would generate a program that builds nothing for it` / `  - [0] the documented alias \`btn\` resolves to \`btn\` instead of \`button\`` / `FAIL: the generator and the registry disagree about what can be constructed` |
| `check_event_variants_have_a_producer.sh` (strengthened, 2026-09-30) | renamed every real `Event::KeyRelease` construction site across the six backends **and** the `src/test/harness.rs` helper call | `event variant audit FAILED: these variants have no producer (principle #75):` / `  - Event::KeyRelease` / `FAIL: an Event variant has no producer` |

> Two notes on the injections above, recorded because a reader will otherwise assume they
> were first-try successes.
>
> `check_generator_agrees_with_registry.sh` did **not** fire on its first design. The first probe
> iterated only the aliases *currently registered*, so removing `btn` merely shortened the list and
> everything left passed — the gate stayed green on the very defect it was written for. The probe
> now asserts a **fixed list of documented aliases** (`btn`, `pushbutton`, `text_label`,
> `main_window`, `toggle`), which is what makes an alias that is *removed* detectable.
>
> `check_event_variants_have_a_producer.sh` passed for a long time while `Event::KeyRelease` had no
> backend producer at all. Two holes let it: `src/test/harness.rs` is a **production** module
> (`pub mod test;`) whose synthetic-event builders counted as producers, and a sibling `tests.rs`
> gated by `#[cfg(test)] mod tests;` in its *parent* file carries no `#[cfg(test)]` of its own. Both
> are now excluded, which is what turned the gate red on a variant that had only ever been built by
> test code.

## Version and documentation-consistency round (2026-09-30)

| gate | injected | reported |
|---|---|---|
| `check_version_consistency.sh` | bumped only `Cargo.toml`: `version = "2.8.3"` → `version = "9.9.9"`, leaving every README, cookbook locale, changelog and lockfile at 2.8.3 | `declared version: 9.9.9` / `FAIL README.md names no version, expected 9.9.9` / `FAIL README.zh-CN.md …` / `FAIL cookbook/en/src/README.md …` / `version consistency: 26 problem(s).` |
| `check_capability_flags_match_their_methods.sh` | flipped `ime: false` → `ime: true` in `src/platform/harmony/platform_impl.rs`, which defines no `ime_bridge` | `❌ a capability flag promises a method the backend does not define (1):` / `harmony: src/platform/harmony/platform_impl.rs declares \`ime: true\` but defines none of ('ime_bridge',) — the trait default would answer for it, so the flag promises a method that cannot answer. The flag escapes the process through \`rw_platform_capabilities()\`.` |
| `check_status_docs_name_real_types.sh` | added `\| Window hosting \| ✅ Implemented \| creates a real \`OH_NativeWindow\` for every widget \|` to `src/platform/harmony/status.md` | `❌ a status page claims a native object its backend does not create (1):` / `src/platform/harmony/status.md:48 claims \`OH_NativeWindow\` in a ✅ row, but that identifier appears in none of ['src/platform/harmony'] — the row describes an object this backend does not create` |
| `check_no_native_control_creation.sh` | appended a `_probe_native_control` creating `CreateWindowExW(.., WC_BUTTON, ..)` to `src/platform/windows/canvas.rs` | `❌ a host control creator appears in the widget path (1):` / `src/platform/windows/canvas.rs:637 creates a win32 control (\`WC_BUTTON\`). The library paints every \`WidgetKind\` itself on every backend, so no host control creator may appear in a widget path` |

> Two notes on the injections above, recorded because a reader will otherwise assume they
> were first-try successes.
>
> `check_status_docs_name_real_types.sh` did **not** report on the first two attempts. The
> first named `NSWindow`/`HWND` in a harmony row, and the second put the row in a section the
> scan skips; neither type is in the gate's harmony list. Reading
> `NATIVE_TYPES` in `check_status_docs_name_real_types.py` and injecting a **listed** name
> (`OH_NativeWindow`) is what produced the finding. An injection that does not fire is
> evidence about the injection, not about the gate — the same distinction this file's own
> header draws for `—` (not yet injected).
>
> `check_no_native_control_creation.sh` likewise missed on the first attempt: the probe was
> inserted at `src/platform/windows/types.rs`, where the marker substring did not exist, so
> nothing was injected at all and the gate passed for the honest reason.

## Control-gallery and icon-gate round (2026-09-28)

| gate | injected | reported |
|---|---|---|
| `check_icons_not_symbol_glyphs.sh` | reverted `app_bar`'s back affordance to the symbol glyph it no longer draws: `crate::widget::draw_icon_at(context, back_rect, text_color, IconName::ArrowLeft);` → `context.draw_text(Point::new(back_x, back_y), "\u{2190}", &Font::default(), text_color, HorizontalAlignment::Left);` in `src/widget/nav_widgets/app_bar.rs` | `finding: src/widget/nav_widgets/app_bar.rs:343: draws U+2190 '←' (Arrows) as text; use an IconName outline (crate::widget::draw_icon_at) instead — no bundled face covers Arrows, so the glyph degrades to an 8x8 bitmap` / `scanned=641 failed=1` |

## BLUE25 — gates added this round (2026-09-27)

| gate | injected | reported |
|---|---|---|
| `check_semantic_state_has_a_consumer.sh` | added `"text_edit"` to the `:error` kind table in `preset_states.rs` (a kind with no `semantic_state`/`resolved_semantic_border` consumer) | `FAIL  a declared \`:error\` kind has no consumer:` / `text_edit: no control reads \`resolved_semantic_border("text_edit", ..)\`` |
| `check_alias_tables_agree.sh` | deleted the `"wizard" => "wizard_dialog"` row from `alias_for_name` in `capability.rs` | `FAIL  \`wizard\` -> \`wizard_dialog\` is in alias_factory_name but not alias_for_name` |

## BLUE25 FONT — gates added this round (2026-09-28)

| gate | injected | reported |
|---|---|---|
| `check_cjk_shards_cover_the_face.sh` | narrowed the `han` shard's range in `tools/cjk_vector_shards.txt` from `4E00..511F` to `4E00..4FFF`, dropping 288 codepoints the face still declares | `[2/4] the shards partition the fonts-cjk coverage` / `  288 codepoint(s) in the face but in no shard: U+5000, U+5001, U+5002, U+5003, U+5004, U+5005, U+5006, U+5007, U+5008, U+5009` / `  FAIL  the shards do not partition the face` |
| `check_runtime_fonts_is_opt_in.sh` | emptied the feature's implication in `Cargo.toml`: `runtime-fonts = ["text-shaping"]` → `runtime-fonts = []` | `[1/3] \`runtime-fonts\` is declared and implies \`text-shaping\`` / `  FAIL  Cargo.toml does not declare \`runtime-fonts = ["text-shaping"]\`` |
| `check_cookbook.sh` | renamed a real method in one chapter to one the crate does not define: `` `BaseWidget::request_redraw` `` → `` `BaseWidget::request_redraw_renamed_probe` `` in `cookbook/en/src/chapters/performance-quality.md` | `[1/3] every cookbook-declared API name exists in src/` / `finding: cookbook/en/src/chapters/performance-quality.md:623: \`BaseWidget::request_redraw_renamed_probe\` — \`request_redraw_renamed_probe\` is not defined as a method, constant, type, field or variant anywhere in src/ or examples/` / `checked=196 failed=1` |
| `check_cookbook.sh` (step 3, control images) | appended one byte to `cookbook/en/src/images/button.svg`, the copy the chapter embeds | `[3/3] cookbook control images are the committed dark snapshots` / `FAIL  cookbook/en/src/images/button.svg drifted from snapshots/svg/button.svg`, exit 1. Restored from `snapshots/svg/button.svg`; re-run `every cookbook control image matches its dark snapshot and every reference resolves`, exit 0 |

## BLUE25 C-wave 1 — gates injected (2026-09-28)

| gate | injected | reported |
|---|---|---|
| `check_event_producers.sh` | renamed the `DoubleTap` construction site in its producing module: `Event::DoubleTap {` → `Event::DoubleTapX {` in `src/gesture/tap.rs` (the variant's event is then produced nowhere in its own recognizer) | `event producer audit FAILED:` / `  - DoubleTap: no production construction site in src/gesture/tap.rs. A recognizer that cannot emit its event is unreachable, not merely untested — see principle #75` / `FAIL: a gesture event has no reachable producer` |
| `check_declarative_path_repaints.sh` | renamed the repaint call on the declarative write path: `request_repaint(` → `request_repaint_disabled_probe(` in `src/view/apply.rs` (the name is now only mentioned, never called) | `src/view/apply.rs: mentions \`request_repaint\` but never calls it, so the repaint contract is documented rather than honoured` / `FAIL: the declarative property-write path does not request a repaint` |
| `check_control_has_tests.sh` | renamed the control's own type everywhere in the file that declares it: `Toast` → `ASTEROID` in `src/widget/special_widgets/toast/single.rs` (the `pub struct` and its `impl Widget` are renamed, so no test constructs `Toast` any more) | `controls with a test that names them: 185 / 186` / `controls with no test mentioning them:` / `  ASTEROID  (src/widget/special_widgets/toast/single.rs)` / `FAIL: a control has no test that builds it` |
| `check_control_route_matrix.sh` | renamed the trait contract method the matrix cross-checks: `fn create_button` → `fn create_button_probe_missing` in `src/control_backend/trait_def/trait_def.rs` | `control route matrix report written to .../control_route_matrix.md` / `trait contract missing expected create methods for: Button` (exit 4) |
| `check_capability_matrix_truthfulness.sh` | made the generator emit a `✅` claim it cannot back: `CELLS = [CUSTOM] * len(PLATFORMS)` → `CELLS = [NATIVE if p == "Windows" else CUSTOM for p in PLATFORMS]` in `tools/generate_platform_capability_matrix.py` (marking every Windows cell native, while `windows/platform_impl.rs` defines no per-widget `create_*` at all) | `❌ Action on Windows: doc=✅ but create_action (via create_button) grade is Missing in ['windows']` … `❌ WizardDialog on Windows: doc=✅ but create_wizard_dialog (via create_wizard_dialog) grade is Missing in ['windows']` / `capability-matrix truthfulness: checked 189 ✅ desktop cells, 188 contradiction(s)` |
| `check_feature_completeness_matrix.sh` | ✅ **REPAIRED 2026-09-28 — was always-pass by construction.** The script only wrapped a generator (`generate_feature_completeness_matrix.py` has no failure branch and returned 0 on any tree), so no production edit could make it red. **Fix:** the generator gained `--assert-allowlist-is-live`, which fails when a `tools/feature_completeness_allowlist.toml` row suppresses a finding its file/module no longer has; the gate now runs it as step [2]. Running the new assertion immediately found **4 stale rows** (`src/pdf/mod.rs` fallback+placeholder, `src/platform/mod.rs` fallback, `src/xml/mod.rs` — a module that no longer exists), all removed. Injection: appended `[files."src/web/mod.rs"] placeholder = 3` to the allowlist | `❌ the feature-completeness allowlist has stale entries — each suppresses a finding its file or module no longer has, so it excuses nothing while reading as if it does:` / `  src/web/mod.rs: allows 3 \`placeholder\` but the file has 0` / `  FAIL  the feature-completeness allowlist excuses findings that are no longer present` (exit 1) |
| `check_declared_tokens_have_consumers.sh` | declared a new colour role nothing reads: added `pub scratch_probe_colour: Color,` inside `pub struct Colors {` in `src/theme/types.rs` (no `.scratch_probe_colour` consumer exists outside the declaration file) | `FAIL: these \`Colors\` roles are declared but never read by production code:` / `  colors.scratch_probe_colour` / `  Either consume it (a control reads it) or add it to ALLOWED in` |
| `check_focus_ring_respects_reason.sh` | removed both ways the file can honour the rule: renamed `visual_focus` → `visual_focus_probe` and `draws_focus_ring` → `draws_focus_ring_probe` throughout `src/widget/base_widgets/button.rs`, so its two `FocusRing::for_control` sites are guarded by neither arm (line 945's ring is guarded by `self.default_button`) | `FAIL: these controls paint a focus ring without asking the focus reason, so a pointer` / `      click would leave a ring under the cursor:` / `src/widget/base_widgets/button.rs:945: constructs a focus ring without asking \`visual_focus()\`/\`draws_focus_ring()\`, so a pointer press would paint one` / `src/widget/base_widgets/button.rs:964: constructs a focus ring without asking \`visual_focus()\`/\`draws_focus_ring()\`, so a pointer press would paint one` / `check_focus_ring_respects_reason: checked=188 failed=2 sites=4` |

## BLUE25 C-wave 2 — gates injected (2026-09-28)

| gate | injected | reported |
|---|---|---|
| `check_text_model_is_single_sourced.sh` | appended a second `fn is_wide_scalar(..)` (with different ranges) to `src/render/svg/backend.rs`, so a renderer re-implements the wide-scalar table | `finding: the wide-scalar table is defined 2 times (src/render/svg/backend.rs:1378, src/render/text/line.rs:179); exactly one definition is required` / `singletons=3 failed=1` |
| `check_text_origin_is_a_top_edge.sh` | added an `ascent` term to a text origin in `src/widget/media_widgets/video_player.rs`: `(control_bar_height as i32 - time_metrics.height as i32) / 2` → `... / 2 + time_metrics.ascent as i32` | `failed: 1` / `  src/widget/media_widgets/video_player.rs:459` / `      context.draw_text(` / `FAIL: a text origin carries an \`ascent\` term` |
| `check_text_vertically_centred.sh` | replaced a label's text origin with a halved band height in `src/widget/base_widgets/label.rs`: `Point::new(text_x, line.y)` → `Point::new(text_x, rect.y + rect.height as i32 / 2)` | `failed: 1` / `  src/widget/base_widgets/label.rs:222` / `      context.draw_text(` / `FAIL: a text origin is a halved band height` |
| `check_state_source_is_the_base.sh` | declared widget-level interaction state outside `BaseWidget`: added a private `hovered: bool` field to `Spinner` in `src/widget/display_widgets/spinner.rs` | `FAIL: widget-level hover/press/focus state is declared outside BaseWidget:` / `  src/widget/display_widgets/spinner.rs:33: hovered` |
| `check_spacing_is_not_sibling_layout.sh` | read the shared `spacing` field from a control that has no `label_gap` accessor: inserted `let _probe_gap = self.style().spacing.unwrap_or(0);` into `Spinner::draw` in `src/widget/display_widgets/spinner.rs` | `FAIL: these controls read the style's \`spacing\` without confining it to the` / `      indicator-to-text role, so a theme cannot change one gap without the other:` / `src/widget/display_widgets/spinner.rs:272: reads \`Style::spacing\` without a \`label_gap\` accessor, so the field is not confined to the indicator-to-text role` / `check_spacing_is_not_sibling_layout: checked=188 failed=1` |
| `check_view_failures_are_local.sh` | changed the failure sink's element type so failures cannot accumulate: `pub errors: Vec<ViewError>,` → `pub errors: Vec<()>,` in `src/view/apply.rs` | `finding: apply.rs has no \`Vec<ViewError>\` sink: failures cannot be accumulated, so the only alternative left is to return the first one out of the whole apply` / `checks=3 failures_pushed=4 failed=1` |
| `check_view_keys_are_unique.sh` | duplicated a sibling key in one builder chain in `tests/view_data_binding_closure_test.rs`: `Node::new("group_box").key("root")` → `...key("root").key("root")` | `❌ duplicate sibling keys found:` / `   tests/view_data_binding_closure_test.rs:60  build  key='root'` |
| `check_mode_consistency.sh` | made the mode-2 generator emit a fixed wrong widget name in `src/designer/generator.rs`: `Node::new({})", quote(&node.widget)` → `quote("__probe_renamed__")`, so mode 2's tree no longer matches mode 1's | `test both_modes_agree_on_the_control_tree ... FAILED` / `assertion \`left == right\` failed: mode 1 and mode 2 must describe the same controls in the same order.` / `  left: ["window", "label", "button", "slider"]` / ` right: ["__probe_renamed__", …]` / `FAIL: mode 1 and mode 2 disagree about the tree, the properties or the handlers.` |

## BLUE25 C-wave 3 — gates injected (2026-09-28)

| gate | injected | reported |
|---|---|---|
| `check_capability_feature_gates.sh` | gated a core module on a capability feature it must not be gated by: `#[cfg(all(feature = "desktop", feature = "i18n"))]` prepended to `src/widget/base.rs` | `❌ src/widget/base.rs:1:#[cfg(all(feature = "desktop", feature = "i18n"))]` … `capability feature gates: FAILED (1 finding(s))` |
| `check_changelog_sync.sh` | added a line to only one of the two changelog copies: `<!-- reverse-injection probe -->` prepended to `CHANGELOG.md` | `❌ the two changelog copies have drifted. First differences:` / `1d0` / `< <!-- reverse-injection probe -->` |
| `check_binding_symbol_coverage.sh` | renamed a published symbol in the generated C header: `rw_backend_name` → `rw_backend_name_missing` in `include/rw_generated.h` | `FAIL python (bindings/python/rust_widgets/__init__.py) is missing 1/131 published symbols: rw_backend_name_missing` / `FAIL nodejs (bindings/nodejs/index.js) is missing 1/131 published symbols: rw_backend_name_missing` |
| `check_json_event_route.sh` | cut the link the route check requires: `control_publishes` → `checks_the_registry` in `src/json/loader.rs` | `❌ the JSON event route and the capability table have diverged (1):` / ` src/json/loader.rs no longer calls 'control_publishes', so nothing validates a declared 'events' name against the capability table` / `FAIL: the JSON event route has drifted from the capability event table` |
| `check_lifecycle_hooks_are_not_build_time.sh` | invoked a lifecycle hook from a build/describe path: inserted `fn __probe(node: &Node) { let _ = node.on_mount(1); }` into `src/view/node.rs` | `FAIL: a lifecycle hook is invoked while a tree is described or compared:` / ` src/view/node.rs` |
| `check_mechanism_has_a_consumer.sh` | gave an acknowledged-unconnected abstraction a consumer: `use crate::style::animation::AnimationDriver as _;` prepended to `src/widget/base.rs` | `AnimationDriver: 1 consumer(s), e.g. src/widget/base.rs` … `AnimationDriver is in ACKNOWLEDGED as unconnected (…) but now has a consumer: src/widget/base.rs` / `FAIL: an abstraction is built and nothing calls it` |
| `check_module_reachability.sh` | removed the required consumer-state section: `//! # Reachability` → `//! # ReachabilityXX` in `src/compat.rs` | `Module reachability violations (principle #72):` / `❌ …/src/compat.rs: declares no '# Reachability' section, so its consumer state is unstated` |
| `check_capability_events_are_emitted.sh` | ✅ **REPAIRED 2026-09-28, now genuinely trippable.** The checker's `EVENTS_RE = r"events:\s*&\[(.*?)\]"` could not read the current `events: events_of!("…")` spelling — all 163 constructors use it, `events: &[` appears 0 times — so it parsed **0 pairs** and could never fail (4 injections, incl. renaming all 188 `*_capability()` fns, all exited 0). **Fix:** added `INLINE_EVENTS_RE` + `EVENTS_OF_RE` and a `published_events()` resolver that reads the generated `CONTROL_STARTS`/`EVENT_SCHEMAS` tables; an unresolvable `events_of!` lookup is now a finding, not a silent `continue`. It parses **333 pairs** and immediately found **2 real defects** (`button: canceled`, `time_edit: popup_visibility_changed` — both `pub` + emitted but absent from the census), fixed by adding them to `tools/event_published_census.txt` and regenerating. Injection: removed the emit sites (`self.canceled.emit();`) from `src/widget/base_widgets/button.rs` | `❌ 1 published event(s) have a signal their widget never emits:` / `   button: canceled  (signal \`canceled\`, struct \`Button\`)` / `   The signal exists, so a caller can subscribe and will never be called.` / `FAIL: a published capability event cannot be delivered` (exit 1) |

## BLUE25 C-wave 4 — gates injected (2026-09-28)

| gate | injected | reported |
|---|---|---|
| `check_font_data_is_opt_in.sh` | enabled font data in the `default` profile: added `"fonts-cjk-bitmap"` to `default` in `Cargo.toml` | `finding: profile 'default' enables font data via 'fonts-cjk-bitmap'` / `fonts=11 payloads=9 findings=1` / `A profile enables font data, or a payload sits outside the gated directory.` |
| `check_font_licenses.sh` | broke the licence record of a generated font table: `//     SHA-256 (decompressed .hex):` → `//     digest (decompressed .hex):` in `src/render/text/cjk_bitmap_data.rs` | `finding: src/render/text/cjk_bitmap_data.rs: no SHA-256 of the upstream source` / `checked=11 failed=1` / `A generated font table ships without a complete licence record.` |
| `check_generated_font_table_integrity.sh` | broke codepoint ordering in the generated table: `0x4E00` → `0x7FFF` in `src/render/text/cjk_bitmap_data.rs` | `finding: src/render/text/cjk_bitmap_data.rs: codepoints not strictly ascending at 257 (0x7FFF then 0x4E01)` / `glyphs=2361 rows=75552 failed=1` |
| `check_glyph_source_is_the_only_glyph_path.sh` | reached a face table from outside the one glyph path: inserted `use font8x8::BASIC_FONTS;` into `src/widget/media_widgets/audio_visualizer.rs` | `finding: src/widget/media_widgets/audio_visualizer.rs:11: reaches a face table outside src/render/text/glyph_source.rs` (×10) / `scanned=655 failed=10` |
| `check_control_feature_visible_in_own_snapshot.sh` | removed a required feature marker from a snapshot: `rgba(155,155,155,1.00)` → `rgba(154,155,155,1.00)` in `snapshots/svg/floating_label.svg` | `floating_label: 2 marker(s) required, 1 present` … `failed: 1` … `missing feature marker: 'fill="rgba(155,155,155,1.00)"'` … `FAIL: a control does not show its own feature in its snapshot` |
| `check_svg_snapshots.sh` | (a) hand-corrupted a byte in `snapshots/svg/floating_label.svg`; (b) added a rogue `snapshots/svg/rogue_probe_control.svg` | (a) `FAIL  the committed snapshots differ from a fresh export (byte-for-byte):` / `124c124` / `< a58978da…9183  snapshots/svg/floating_label.svg` / `> 3e760281…ca4a  snapshots/svg/floating_label.svg`; (b) `FAIL  expected 390 committed SVGs (188 controls x 2 appearances + 6 extra state(s) x 2 + 2 icon sheet(s)), found 391` |
| `check_wire_rules_are_data.sh` | made the compatibility check stop walking the shared table: `for candidate in WIRE_RULES {` → `for candidate in WIRE_RULES.iter().take(0) {` in `src/widget/capability/wire_rules.rs` | `❌ the wire-compatibility rules are not the shared data source (2):` / `compatibility does not iterate WIRE_RULES directly…` / `compatibility truncates its walk over WIRE_RULES…` / `FAIL: the wire-compatibility rules are not a shared data table` |
| `check_generator_reuses_wire_rules.sh` | gave the generator its own compatibility verdict: planted `fn injected_local_verdict() -> WireCompatibility { WireCompatibility::Rejected("local") }` in `src/designer/generator.rs` | `❌ the generator does not reuse the shared wire rules (1):` / `the generator constructs WireCompatibility::Rejected itself, so it has its own compatibility verdict…` / `FAIL: the generator has its own wire-compatibility rules` |

> Two notes from this wave. `check_control_has_tests.sh` is not trippable by *renaming a constructor* alone — the scan also accepts a bare canonical-name string (`"toast"`) anywhere in a test module (e.g. `src/render/surface.rs`), which is arguably the vacuity the gate's own docstring warns about; the injection that does trip it renames the control type itself. `check_feature_completeness_matrix.sh` is additionally always-pass by construction: it has no failure branch (its generator returns 0 on any scanned tree), so the only external injection that trips it is one that breaks the generator, which is what is recorded.

## BLUE25 C-wave 5 — gates injected (2026-09-28)

| gate | injected | reported |
|---|---|---|
| `check_abi.sh` | renamed a required symbol in the published header: `rw_create_radio_button` → `rw_create_radio_button_X` in `include/rw_generated.h` (the generator then regenerates the true name, so the snapshot no longer matches the on-disk copy) | `ABI header drift detected in include/rw_generated.h: regenerate with tools/generate_c_header.py --output include/rw_generated.h` + unified diff `-uint64_t rw_create_radio_button_X(...)` / `+uint64_t rw_create_radio_button(...)` |
| `check_android_cross.sh` | renamed one shipped ABI in the gate's own target list: `  aarch64-linux-android` → `  aarch64-linux-android_Z` | `unsupported host: these Android targets are not installed, so this gate cannot check them:` / `  - aarch64-linux-android_Z` / `Install them with:` / `  rustup target add aarch64-linux-android_Z` |
| `check_harmony_cross.sh` | renamed the primary triple in the gate: `PRIMARY="aarch64-unknown-linux-ohos"` → `PRIMARY="aarch64-unknown-linux-ohos_Z"` | `HOST-GATED: rust target aarch64-unknown-linux-ohos_Z is not installed` / `  install with: rustup target add aarch64-unknown-linux-ohos_Z` (exit 2 — HOST-GATED, the file's documented contract) |
| `check_ios_cross.sh` | renamed the simulator target in the gate's list: `  aarch64-apple-ios-sim` → `  aarch64-apple-ios-sim_Z` | `unsupported host: these iOS targets are not installed, so this gate cannot check them:` / `  - aarch64-apple-ios-sim_Z` / `Install them with:` / `  rustup target add aarch64-apple-ios-sim_Z` |
| `check_jni_signatures.sh` | added an unbacked Java declaration next to the `// Lifecycle` marker in `bindings/java/RustWidgets.java`: `static native void nativeInjectedProbe();` (58 Java decls vs 57 Rust exports) | `[1/3] Generic Java binding (io.github.rustwidgets.RustWidgets)` / `❌ Java native \`nativeInjectedProbe\` has no Rust export \`Java_io_github_rustwidgets_RustWidgets_nativeInjectedProbe\`` / `JNI signature check: 58 declarations, 1 error(s)` |
| `check_profiles.sh` | made step [7]'s Rust test filter stale: `platform::tests::embedded_profile_selection_state_roundtrip` → `..._nonexistent` in the gate | `[7/9] embedded P4c regression gate` / `  - running: embedded selection-state roundtrip` / `❌ QA case ran zero tests: embedded selection-state roundtrip` / `   (cargo test exits 0 on a filter that matches nothing — fix the filter)` |
| `check_rw_prefix_is_abi_only.sh` | added an `rw_`-prefixed definition outside the ABI: `pub fn rw_injected_probe() {}` in `src/core/mod.rs` | `❌ src/core/mod.rs:68:pub fn rw_injected_probe() {}` / `       the 'rw_' prefix belongs to the C ABI; a Rust-level name should` / `       rely on its module path instead (see this script's header)` / `rw-prefix gate: FAILED (1 finding(s))` |
| `check_binding_symbol_coverage.sh` | renamed a value-kind the binding must name: `RW_VALUE_RECT` → `XW_VALUE_RECT` in `bindings/nodejs/index.js` (a rename, not a comment-out — the scanner matches tokens anywhere, including comments) | `FAIL nodejs (bindings/nodejs/index.js) cannot name 1/8 value kinds: RW_VALUE_RECT — a reader that cannot match a kind returns 'no such property' and leaks the payload it did not free` |
| `check_declared_targets_ship.sh` | pointed a declared target at a non-existent path in `Cargo.toml`: `tools/widget_gallery.rs` → `tools/widget_gallery_missing.rs` | `❌ Cargo.toml declares a target at 'tools/widget_gallery_missing.rs' but no such file exists` … `❌ 'tools/widget_gallery_missing.rs' is a declared Cargo target but is NOT in the published package; add it to the 'include' list in Cargo.toml` / `❌ check_declared_targets_ship: 2 problem(s)` |
| `check_platform_capability_matrix.sh` | appended an extra row to `docs/plans/platform_capability_matrix.md` (coverage stays satisfied; drift from the generator does not): a `**InjectedProbeKind**` row marked ✅ on every platform | `❌ docs/plans/platform_capability_matrix.md is stale — regenerate with: python3 tools/generate_platform_capability_matrix.py --output docs/plans/platform_capability_matrix.md` + diff showing the extra `\| **InjectedProbeKind** \| ✅ …` line / `❌ 1 error(s) found in platform capability matrix.` |
| `check_platform_impl_matrix.sh` | turned a state-backed `create_*` body into an unclassifiable one in `src/platform/ios/platform_impl.rs`: `self.insert_widget(IosHandleKind::Menu, text, x, y, width, height)` → `log::debug!("ios menu created"); 0` | `error: 1 unclassifiable implemented create methods` |

## BLUE25 C-wave 6 — gates injected (2026-09-28)

| gate | injected | reported |
|---|---|---|
| `check_widget_kind_count.sh` | made a doc disagree with the enum: `180 kinds everywhere` → `181 kinds everywhere` in `README.md` | `WidgetKind variants (parsed from src/widget/kind.rs): 180` / `❌ README.md:17 states '181' but the enum has 180` / `check_widget_kind_count: FAILED (1 mismatch(es))` |
| `check_widget_registration_fidelity.sh` | removed a kind's only constructor mapping in `src/widget/capability.rs`: `WidgetKind::DirectoryDialog => "file_dialog",` → `=> "",` | `Unreachable WidgetKind variants:` / `  ❌ DirectoryDialog (alias of FileDialog, which has no constructor)` / `Every kind must be registered in the factory, declared a pub type alias of a registered kind, or carry a // kind-role: base\|child marker in src/widget/kind.rs.` |
| `check_control_rendering.sh` | made a control paint nothing: early `return;` at the top of `Button::draw` in `src/widget/base_widgets/button.rs` | `[1/4] census: rendering every published control in light and dark` / `  FAIL  control_rendering_census_test` / `test p1_every_control_paints_something_unless_known_invisible ... FAILED` / `test p3_chrome_follows_the_appearance_unless_exempted_as_data ... FAILED` / `these controls painted nothing and are not recorded as known-invisible: ["button"]` |
| `check_declaration_implementation_alignment.sh` | made the checked-in census stale: `controls   ` → `controls  999 ` in `tools/declaration_alignment_census.txt` | `[2/2] census: the counted table is present and consistent with the registry` / `the alignment census is stale: the source and the checked-in table disagree.` / `  FAIL  a declaration does not match its implementation` |
| `check_behavior_matrix.sh` | forced a selected contract to fail: added `assert!(false, "INJECTED PROBE FAILURE");` to `consistency_capability_contract_by_profile` in `src/platform/tests.rs` | `[1/14] default profile capability contract` / `test platform::tests::consistency_capability_contract_by_profile ... FAILED` / `panicked at src/platform/tests.rs:113:5: INJECTED PROBE FAILURE` / `❌ case failed or exceeded 900s: default capability contract` |
| `check_enabled_is_honoured.sh` | removed a control's enabled guard: `is_enabled()` → `is_enabled_probe_x()` in `src/widget/input_widgets/cascader.rs` | `EventHandler impls found: 173` / `  guarded by is_enabled(): 145` / `❌ 1 input-handling control(s) never consult enabled:` / `   Cascader  (src/widget/input_widgets/cascader.rs)` / `FAIL: a control ignores its  state` |
| `check_enabled_is_honoured_containers.sh` | removed an in-file justification for an ungated emitting mutator: deleted `deliberately not gated by \`enabled\`` from `src/widget/display_widgets/arc.rs` | `Passive/container files with ungated emitting mutators: 6` / `❌ 2 programmatic emit(s) ignore enabled in allowlist file(s):` / `   src/widget/display_widgets/arc.rs::set_value() emits 'changed' while the control may be disabled` / `   src/widget/display_widgets/arc.rs::set_range() emits 'changed' while the control may be disabled` / `FAIL: a container emits a programmatic signal while it may be disabled` |
| `check_test_guard_uniqueness.sh` | ✅ see "BLUE25 C-wave 6"; **REPAIRED and re-injected**: broadened `DECLARES_LOCK`/`GUARD_SIG` in `check_test_guard_uniqueness.py` to tolerate path-qualified spells (`std::sync::OnceLock<std::sync::Mutex<()>>`, `crate::compat::MutexGuard`), which the old bare-name regex missed — exactly the modules the defect lives in. Injection: added a `static QUALIFIED_LOCK: std::sync::OnceLock<std::sync::Mutex<()>>` to `embedded_engine.rs`'s `test_guard()` | `These functions declare their own \`OnceLock<Mutex<()>>\` instead of delegating to the canonical \`pub *_test_guard\` …` / `  ❌ src/render_engine/embedded_engine.rs:108: \`fn test_guard()\`` / `Fix: delete the local static and delegate to the canonical guard …` (old regex on the injected line: `False`; new: `True`) |
| `check_visual_regression.sh` | changed a value a snapshot pins: `chart.set_x_tick_count(4)` → `5` in `svg_snapshot_line_chart_stable` (`src/widget/chart_widgets/tests.rs`) | `[*] line chart SVG snapshot stable (widget::chart_widgets::tests::svg_snapshot_line_chart_stable)` / `test widget::chart_widgets::tests::svg_snapshot_line_chart_stable ... FAILED` / `panicked at src/widget/chart_widgets/tests.rs:218:5:` / `❌ line chart SVG snapshot stable FAILED (see above)` / `Visual regression checks FAILED.` |
| `check_view_platform_gate.sh` | ✅ **REPAIRED 2026-09-28, then injected.** The script's heredoc (`cat > "$PROBE" <<'PROBE'` at line 83) had **no closing `PROBE`**, so bash consumed lines 83–237 as heredoc text: `check_profile()` and all six invocations were never defined/run, and the gate exited 0 printing nothing. **Fix:** added the missing `PROBE` terminator (now line 100). It now runs all five steps. Injection: re-spelled `src/lib.rs`'s `#[cfg(declarative_view)] pub mod view;` as a hand-written `#[cfg(all(any(feature="desktop", "tablet", "mobile"), widgets_unstripped))]` conjunction (dropping the opt-out) | `=== [5] The gate must be stated as the single 'declarative_view' alias ===` / `  ❌ src/lib.rs's \`pub mod view\` does not use the \`declarative_view\` alias:` / `       275-#[cfg(all(any(feature = "desktop", …), feature = "widgets_unstripped"))]` / `view platform gate: FAILED (4 finding(s))` (exit 1) — exactly the failure the gate's own footer predicts |

## BLUE25 C-wave 7 — gates injected (2026-09-28)

| gate | injected | reported |
|---|---|---|
| `check_animation_has_a_driver.sh` | declared an animation `tick` with no `Widget::tick` bridge: prepended `pub fn tick(&mut self, delta_us: u64) -> bool { … }` to `src/widget/base_widgets/label.rs` | `FAIL: these controls declare an animation \`tick\` with no \`Widget::tick\`` / `      bridge, so \`runtime::tick_animations\` cannot advance them:` / `  src/widget/base_widgets/label.rs` / `  The bus is the ONLY frame driver (BLUE23 §3.3): a per-control timer would not` / `  be frame-aligned, and driving from each backend would advance a control twice a` / `  frame. Bridge the control instead.` |
| `check_click_requires_release_inside.sh` | added a production `MouseRelease`→`clicked.emit()` arm with no containment and no `MouseLeave` latch to `src/widget/base_widgets/label.rs` | `FAIL: these controls can emit a click from a release outside themselves. Their release` / `      path has no containment test, no MouseLeave latch-clear, and no exemption:` / `src/widget/base_widgets/label.rs:1: emits \`clicked\` from a release path with no containment, no \`MouseLeave\` latch-clear, and no exemption: …` / `check_click_requires_release_inside: checked=188 failed=1` |
| `check_designer_feature_gate.sh` | dropped `&& designer_opted_in` from the `designer_tooling` cfg condition in `build.rs`, so `tablet`/`mobile` activate the designer | `=== [2/3] every other profile must NOT resolve it ===` / `  LEAK: \`tablet\` resolves \`rust_widgets::designer\`` / `  LEAK: \`mobile\` resolves \`rust_widgets::designer\`` / `  absent on mini (correct)` / `  absent on embedded (correct)` / `FAIL: the designer tooling leaks into a delivery profile.` |
| `check_designer_manifest_roundtrip.sh` | changed the event `keys::NAME` key literal to `"name_injected"` in `write_manifest` (`src/widget/capability/designer_manifest.rs`) | `FAIL: the designer manifest does not round-trip` / `panicked at tests/designer_manifest_roundtrip_test.rs:141:5: \`slider.value_changed\` is the payload sentinel and must be in the document` / `panicked … :172:63: the document parses: ManifestParseError { detail: "unexpected key \`name_injected\` in an event" }` / `panicked … :98:5: only 25 controls were checked, so this proves little` |
| `check_embedded_demo_schema.sh` | added an extra output key to a demo: prepended `printf("INJECTED_EXTRA=1\n");` to `examples/c_abi_embedded_engine_demo.c` | `[FAIL] C demo: output schema mismatch` / `  file: examples/c_abi_embedded_engine_demo.c` / `  expected: ['DEMO_PROFILE', 'ABI_VERSION', …]` / `  found:    ['INJECTED_EXTRA', 'DEMO_PROFILE', …]` / `[OK] Python demo: schema and order match` / `[OK] Java demo: schema and order match` |
| `check_event_model_signal_first.sh` | introduced a wxWidgets-style event table: prepended a string containing `BEGIN_EVENT_TABLE … EVT_BUTTON(…) … END_EVENT_TABLE` to `src/widget/base_widgets/label.rs` | `src/widget/base_widgets/label.rs:1:const _INJECTED_TABLE: &str = "…";` / `❌ Found blocked event-table patterns.` / `Use signal/slot routes (Signal<T>/GenericSignal + connect/emit), not wxWidgets-style tables.` |
| `check_generated_sources.sh` | introduced committed-output drift: inserted `// INJECTED DRIFT BY PROBE` into `examples/generated_project/src/generated/ui_default.rs` | `=== [2/4] regenerating reproduces the committed bytes ===` / `Generated source drift: examples/generated_project/src/generated/ui_default.rs` / `--- …ui_default.rs` / `+++ /tmp/…/ui_default.rs` / `@@ -1,5 +1,4 @@` / `-// INJECTED DRIFT BY PROBE` / `FAIL: … does not match examples/generated_project/project.json.` |
| `check_generator_output_compiles.sh` | made the generator emit an import that does not compile on a stripped profile: added `use rust_widgets::view::Node;` to the stripped template in `src/designer/generator.rs` | `error[E0432]: unresolved import \`rust_widgets::view\`` / `… #[cfg(declarative_view)] … pub mod view;` / `error: could not compile \`rw_generated_probe\` (lib) due to 1 previous error` / `panicked at tests/generator_output_compiles_test.rs:201:5: the generated mini program must compile.` / `FAIL: a generated program does not compile on its target profile.` |
| `check_implicit_size_uses_metrics.sh` | made a size hint derive from literals: prepended `fn size_hint` returning `Size::new(self.text.len() as u32 * 8 + 24, 24)` to `src/widget/base_widgets/label.rs` | `FAIL: these size hints derive an answer from literals instead of the shared metric system,` / `src/widget/base_widgets/label.rs:1: \`size_hint\` derives its answer without ControlMetrics, estimate_text_width/estimate_line_height or dimensions::` / `check_implicit_size_uses_metrics: checked=188 failed=1` |
| `check_readable_flag_is_true_when_get_answers.sh` | flagged a property unreadable while its `get` answers it: flipped the first `message_box` `PropertySchema::new("text", …)` row from `true, true` to `false, true` in `properties_dialog.in.rs` | `failed: 1` / `  message_box: \`text\` is flagged \`readable: false, writable: true\`, so a caller can \`set\` it and \`read_property\` will refuse to read it back while \`get\` in src/widget/dialog/message_box.rs has a "text" => arm` / `FAIL: a property is flagged unreadable while its control's get answers it` |

## BLUE25 C-wave 8 — gates injected (2026-09-28)

| gate | injected | reported |
|---|---|---|
| `check_apple_thread_safety.sh` | removed the main-thread guard: renamed `objc2::MainThreadMarker::new()` → `new_unchecked()` in `src/platform/macos_objc2/platform_impl.rs` | `❌ src/platform/macos_objc2/platform_impl.rs: expected >=1 MainThreadMarker guard, found 0` / `check_apple_thread_safety: FAILED with 1 issue(s)` |
| `check_error_messages.py` | added a vague message: `return Err("operation failed".to_string());` at the top of `ffmpeg_encode` in `src/audio/ffmpeg_encoder.rs`. **This file is a REPORT, not a gate — it always exits 0** (its own docstring says so), so the observable change is a delta in reported output | baseline `Scanned 147 error message(s)… 43 do not satisfy` → injected `Scanned 148 … 44 do not satisfy`, with the new row `src/audio/ffmpeg_encoder.rs (2)` / `228: operation failed` / `      -> does not name the input; does not state the expected form` (exit 0 both runs) |
| `check_locking.sh` | introduced a blocking primitive into widget state: added `use std::sync::Mutex as WidgetMutex;` to `src/widget/a11y_submit.rs` | `FAIL: 1 synchronisation primitive(s) in widget state:` / `  src/widget/a11y_submit.rs:47: use std::sync::Mutex as WidgetMutex;` |
| `check_platform_create_coverage.sh` | declared a factory with no capability: added `fn create_zzzprobe_widget(&self, …, width: u32, height: u32) -> ObjectId;` to `src/platform/types.rs` | `UNRESOLVED (1): ['zzzprobe_widget']` / `zzzprobe_widget              UNRESOLVED` / `check_platform_create_coverage: FAILED` |
| `check_routing_match_is_exhaustive.sh` | added a wildcard arm to the routing match: `_ => ControlRoutePreference::CustomRequired,` in `route_is_library_painted` (`src/control_backend/routing.rs`) | `finding: route_is_library_painted has 1 wildcard arm(s). …` / `matches=1 wildcards=1 findings=1` / `The routing decision no longer fails the build for an unrouted WidgetKind.` |
| `check_single_creation_mechanism.sh` | restored a second creation path: made `route_preference_for_widget_kind` return `NativePreferred` for `WidgetKind::Button` (`src/control_backend/routing.rs`) | `❌ route_preference_for_widget_kind still returns NativePreferred —` / `     that arm is the second creation path (BLUE15 §2.5 / G-4).` / `single-creation-mechanism gate: FAILED (1 finding(s))` |
| `check_text_coverage_claim_matches_features.sh` | removed the script-coverage token from the docs: stripped every `ASCII` token from `src/lib.rs` | `finding: src/lib.rs: does not mention 'ASCII', which names the default script coverage` / `docs=2 features=1 failed=1` |
| `check_theme_fixtures.sh` | drifted a fixture from its preset: `background.r` `240` → `241` in `themes/default.json` | `test tests::fixtures_match_the_built_in_presets ... FAILED` / `assertion left == right failed: themes/default.json: background colour drifted` / `themes/default.json: OUT OF DATE (regenerate with themes/generate.sh)` / `Theme fixture checks FAILED.` |
| `check_web_engine_honest.sh` | hardcoded the degradation answer: replaced the body of `has_real_engine` with a literal `false` (`src/web/web_engine.rs`), defeating the platform query | `[3/4] the widget's degradation is queryable and agrees with the platform` / `  FAIL  has_real_engine does not ask the platform, so it is a hardcoded answer` |
| `check_apple_native.sh` | ⚠️ **NOT TRIPPABLE ON THIS HOST — host-gated by design.** No injection is possible: its criterion is macOS-only | `check_apple_native: unsupported host 'Linux' (Apple native verification requires macOS)` (exit 2). The guard `[[ "$(uname -s)" != "Darwin" ]]` returns before any assertion runs; everything past it is a macOS/iOS-Simulator probe. Recorded as a legitimate host-gated observation, not a fake trip. |

## BLUE25 ICON — gates added this round (2026-09-28)

| gate | injected | reported |
|---|---|---|
| `check_icon_data_is_opt_in.sh` | added `"icons"` to the `default` feature list | `FAIL  \`icons\` is in the \`default\` feature list` |
| `check_icon_licenses.sh` | (a) removed the Material Symbols section from a copy of `NOTICE`; (b) ran `tools/gen_icon_data.py` with no `--license` and with `--license=not-a-real-licence`; (c) hand-edited one `d` in `src/widget/icon_data.rs` | (a) `finding: NOTICE: no section headed 'Material Symbols — SVG path subsets for \`icons\`'` / `checked=31 failed=1` (b) both exit 2 (c) `FAIL: src/widget/icon_data.rs is stale; regenerate with` |
| `check_implicit_size_uses_metrics.sh` | dropped the `src/widget/advanced_widgets/dial.rs Dial` row from `tools/implicit_size_exemptions.txt` | `src/widget/advanced_widgets/dial.rs:268: \`size_hint\` derives its answer without ControlMetrics, estimate_text_width/estimate_line_height or dimensions::` / `checked=188 failed=1` |

## BLUE24 — gates added or verified this round (2026-09-24)

| gate | injected | reported |
|---|---|---|
| `check_elevation_is_not_one_value.sh` | put a `Shadow { x: 0, y: 2, blur: 6, .. }` literal back into `role_base_style` | `FAIL  role_base_style builds a Shadow literal instead of reading a level:` |
| `check_single_frame_driver.sh` | (a) swapped `drive_frame`'s `drain_triggers` back to a bare call in the Linux loop; (b) drove the animation bus from the macOS tick | (a) `FAIL  drain_triggers is called outside the frame driver:` (b) `FAIL  tick_animations is driven from outside the frame driver:` |
| `check_animation_state_is_one_type.sh` | re-added `interaction_target: f32` to `Button` | `FAIL  a control keeps its own copy of an animation target: src/widget/base_widgets/button.rs:86` |
| `check_transition_durations_are_tokens.sh` | inserted `from_millis(250)` into `Button::tick` | `FAIL  ... button.rs:337: \`from_millis(250)\` is a hardcoded duration literal` |
| `check_animation_durations_are_tokens.sh` | three separate injections, each observed: added `PropertyDriver::at_ms(value, ms: u32)`; added `TransitionTempo::Millis(u32)`; replaced `duration_ms`'s body with per-arm literals `100/200/300` | `FAIL` on each, escalating: `animation.rs:1824: PropertyDriver::at_ms is a constructor whose tempo parameter is not MotionSlot` → `animation.rs:1574/1564: TransitionTempo::Millis(u32) carries a payload` + `variants are ['Fast','Normal','Slow','Millis']` → `animation.rs:1582/1587/1588/1589: duration_ms does not call motion_tokens() / returns the literal 100 for Fast` |
| `check_first_value_not_zero.sh` | changed a driver's initial value to the target end (`PropertyDriver::at(1.0, ..)`) | reported the offending construction site |
| `check_semantic_state_is_not_in_the_interaction_chain.sh` | returned `WidgetState::Error` from `LineEdit::widget_state` | `FAIL  a widget_state implementation returns a semantic variant: src/widget/input_widgets/lineedit.rs:590` |
| `check_a11y_has_a_producer.sh` | removed the `submit_mounted` / `submit_unmounted` calls from `runtime::{register,unregister}` | `FAIL  \`runtime::register\` no longer submits a mounted control` |
| `check_breakpoints_are_not_in_draw.sh` | inserted `if rect.width < 600 { return; }` into `Label::draw` | `FAIL  a widget branches on a width against a literal: src/widget/base_widgets/label.rs:152` |
| `check_plan_archive_has_index.sh` | dropped an unindexed `.md` into `docs/plans/archive/` | `FAIL  these archived plans are not named in docs/plans/README.md:` |
| `check_generated_files_have_a_runnable_producer.sh` | changed one coordinate in the committed `src/widget/icon_fallback_data.rs` (`382` → `383`) | `FAIL  src/widget/icon_fallback_data.rs does not match tools/gen_icon_fallback.py` |
| `check_generated_files_have_a_runnable_producer.sh` (2026-09-30, `[4/4]` reverse check) | removed the `src/widget/capability/event_payloads.rs` line from `PAIRS`, so a file whose header says `— **generated**` has no declared producer | `FAIL  src/widget/capability/event_payloads.rs carries a generated-file header but no producer is declared for it` / `exit=1` |
| `check_event_variants_have_a_producer.sh` (new, 2026-09-30) | added a variant with no producer to `Event`: `ReverseInjectionProbe { value: u32 }` | `event variant audit FAILED:` / `  - Event::ReverseInjectionProbe` / `exit=1` |
| `check_composite_assembly_rules.sh` | its own `--inject` mode (runs as part of the gate): removes the layout call, then the factory call, from `split_button` | `✅ reverse injection: removing the layout call from split_button is detected` / `…the factory from split_button…` / `…a one-sided child link…` |
| `check_mousepress_carries_modifiers.sh` | replaced `super::types::map_modifiers(ns_event_modifier_flags(event))` with `0` in the macOS press (`src/platform/macos/canvas.rs`) | `❌ src/platform/macos/canvas.rs: reads no live modifier state (expected a platform helper call)` |
| `check_no_write_only_fields.sh` | declared `probe_write_only_field: u32` on `WidgetStyle` and wrote it **only through a struct literal** (`shadow: None,` region), never read | `❌ write-only fields: 1\n   src/style/primitives.rs: \`probe_write_only_field\` is written but never read (principle #99)` |
| `check_environment_is_single_sourced.sh` | (earlier round) relabelled a device fact as a wall-clock read | `FAIL  wall-clock inference of an appearance` |
| `check_native_redraw_goes_through_the_runtime.sh` | removed the `note_platform_surface_repaint(id)` pairing from a macOS event handler (`forward_mouse`) | `FAIL  these files queue more platform redraws than they announce: src/platform/macos/canvas.rs:453 in forward_mouse()` |
| `check_no_anonymous_repaint.sh` | inserted a bare `crate::invalidate_surface(self.base().id());` into `progressbar.rs`'s `draw` | `FAIL  these repaints name no cause: src/widget/display_widgets/progressbar.rs:431 in draw()` |
| `check_conclusion_covers_the_gap_table.sh` | four injections, each observed: (a) removed the `§5 Breakpoint` cell from `blue24.md` §13's dimension table; (b) renamed every `§0B` mention inside §13 away; (c) added the count word `五件事` back to §13's opening sentence; (d) removed the `| 8 面的材质 |` mapping row from §14.2 step 4 | (a) `FAIL  §5 is not named in §13 (no \`Breakpoint\`)…` (b) `FAIL  §13 does not name §0B…` (c) `FAIL  §13 opens a sentence with a count word, which must be kept in sync by hand:` (d) `FAIL  §0B row 8 (…面…的材质没有声明通道…) is not in §14.2 step 4's merge table` |

## Earlier gates (BLUE12–BLUE23)

> The gates below predate this file. Their injections were recorded in the round logs under
> `docs/log/`; each is listed here so the coverage is visible, and the ones not yet re-verified
> in this file's own format are marked `—` rather than claimed. `check_gates_are_worth_running.sh`
> counts the `—` rows and prints them, so the backlog is a number rather than an impression.

| gate | injected | reported |
|---|---|---|
| `check_widget_kind_count.sh` | ✅ see "BLUE25 C-wave 6" | ✅ |
| `check_view_platform_gate.sh` | ✅ REPAIRED (missing heredoc terminator) then injected — see "BLUE25 C-wave 6" | ✅ `view platform gate: FAILED (4 finding(s))` |
| `check_profiles.sh` | ✅ see "BLUE25 C-wave 5" | ✅ |
| `check_behavior_matrix.sh` | ✅ see "BLUE25 C-wave 6" | ✅ |
| `check_android_cross.sh` | ✅ see "BLUE25 C-wave 5" | ✅ |
| `check_locking.sh` | — (now injected — see "BLUE25 C-wave 8") | — |
| `check_error_messages.py` | — (a report, not a gate — see "BLUE25 C-wave 8") | — |
| `check_theme_fixtures.sh` | — (now injected — see "BLUE25 C-wave 8") | — |
| `check_surface_style_is_declared_not_hand_rolled.sh` | appended `fn _probe() -> Color { Color::RED.blend(&Color::WHITE, 0.3) }` to `src/widget/base_widgets/label.rs` | `FAIL  29 files hand-derive a bevel; the ceiling is 28.` then `Offending files not already on the list: src/widget/base_widgets/label.rs` |

> **How to add a line.** Run the gate, inject something that must trip it, run it again, and paste
> the gate's own failure text into the `reported` column. If it does not fail, the gate is either
> too narrow or wrong — both are findings.

> **Full suite coverage.** The rows below list every `check_*.sh` that has not yet been
> injected in this file's own format. Each is an honest `—`, and
> `check_gates_are_worth_running.sh` counts them, so the backlog is a number rather than
> an impression. Replace a `—` by running the gate, injecting something that must trip it,
> and pasting the gate's own failure text.

| gate | injected | reported |
|---|---|---|
| `check_abi.sh` | ✅ see "BLUE25 C-wave 5" | ✅ |
| `check_drawn_types_are_covered.sh` | — (added 2026-09-28; carries a built-in `--inject=<Type>` self-test — see its header) | — |
| `check_animation_has_a_driver.sh` | ✅ see "BLUE25 C-wave 7" | ✅ |
| `check_apple_native.sh` | ⚠️ host-gated (macOS-only) — see "BLUE25 C-wave 8" | ⚠️ `unsupported host 'Linux'` (exit 2) |
| `check_apple_thread_safety.sh` | ✅ see "BLUE25 C-wave 8" | ✅ |
| `check_binding_symbol_coverage.sh` | ✅ see "BLUE25 C-wave 5" | ✅ |
| `check_capability_events_are_emitted.sh` | ✅ REPAIRED (parser could not read `events_of!`) then injected — see "BLUE25 C-wave 3" | ✅ `1 published event(s) ... never emits` |
| `check_capability_feature_gates.sh` | ✅ see "BLUE25 C-wave 3" | ✅ |
| `check_capability_matrix_truthfulness.sh` | ✅ see "BLUE25 C-wave 1" | ✅ |
| `check_changelog_sync.sh` | ✅ see "BLUE25 C-wave 3" | ✅ |
| `check_click_requires_release_inside.sh` | ✅ see "BLUE25 C-wave 7" | ✅ |
| `check_control_feature_visible_in_own_snapshot.sh` | ✅ see "BLUE25 C-wave 4" | ✅ |
| `check_control_has_tests.sh` | ✅ see "BLUE25 C-wave 1" | ✅ |
| `check_control_rendering.sh` | ✅ see "BLUE25 C-wave 6" | ✅ |
| `check_control_route_matrix.sh` | ✅ see "BLUE25 C-wave 1" | ✅ |
| `check_declaration_implementation_alignment.sh` | ✅ see "BLUE25 C-wave 6" | ✅ |
| `check_declarative_path_repaints.sh` | ✅ see "BLUE25 C-wave 1" | ✅ |
| `check_declared_targets_ship.sh` | ✅ see "BLUE25 C-wave 5" | ✅ |
| `check_declared_tokens_have_consumers.sh` | ✅ see "BLUE25 C-wave 1" | ✅ |
| `check_designer_feature_gate.sh` | ✅ see "BLUE25 C-wave 7" | ✅ |
| `check_designer_manifest_roundtrip.sh` | ✅ see "BLUE25 C-wave 7" | ✅ |
| `check_embedded_demo_schema.sh` | ✅ see "BLUE25 C-wave 7" | ✅ |
| `check_enabled_is_honoured.sh` | ✅ see "BLUE25 C-wave 6" | ✅ |
| `check_enabled_is_honoured_containers.sh` | ✅ see "BLUE25 C-wave 6" | ✅ |
| `check_event_model_signal_first.sh` | ✅ see "BLUE25 C-wave 7" | ✅ |
| `check_event_producers.sh` | ✅ see "BLUE25 C-wave 1" | ✅ |
| `check_event_payload_types.sh` | ✅ see "BLUE25 C-wave 1" | ✅ |
| `check_event_signal_dyn.sh` | ✅ see "BLUE25 C-wave 1" | ✅ |
| `check_feature_completeness_matrix.sh` | ✅ REPAIRED (added a real assertion) then injected — see "BLUE25 C-wave 1" | ✅ `allowlist has stale entries` |
| `check_focus_ring_respects_reason.sh` | ✅ see "BLUE25 C-wave 1" | ✅ |
| `check_font_data_is_opt_in.sh` | ✅ see "BLUE25 C-wave 4" | ✅ |
| `check_font_licenses.sh` | ✅ see "BLUE25 C-wave 4" | ✅ |
| `check_generated_font_table_integrity.sh` | ✅ see "BLUE25 C-wave 4" | ✅ |
| `check_generated_sources.sh` | ✅ see "BLUE25 C-wave 7" | ✅ |
| `check_generator_output_compiles.sh` | ✅ see "BLUE25 C-wave 7" | ✅ |
| `check_generator_agrees_with_registry.sh` | ✅ see "Designer generator / registry agreement round" | ✅ |
| `check_generator_reuses_wire_rules.sh` | ✅ see "BLUE25 C-wave 4" | ✅ |
| `check_glyph_source_is_the_only_glyph_path.sh` | ✅ see "BLUE25 C-wave 4" | ✅ |
| `check_harmony_cross.sh` | ✅ see "BLUE25 C-wave 5" | ✅ |
| `check_implicit_size_uses_metrics.sh` | ✅ see "BLUE25 C-wave 7" | ✅ |
| `check_ios_cross.sh` | ✅ see "BLUE25 C-wave 5" | ✅ |
| `check_jni_signatures.sh` | ✅ see "BLUE25 C-wave 5" | ✅ |
| `check_json_event_route.sh` | ✅ see "BLUE25 C-wave 3" | ✅ |
| `check_lifecycle_hooks_are_not_build_time.sh` | ✅ see "BLUE25 C-wave 3" | ✅ |
| `check_locking.sh` | ✅ see "BLUE25 C-wave 8" | ✅ |
| `check_mechanism_has_a_consumer.sh` | ✅ see "BLUE25 C-wave 3" | ✅ |
| `check_mode_consistency.sh` | ✅ see "BLUE25 C-wave 2" | ✅ |
| `check_module_reachability.sh` | ✅ see "BLUE25 C-wave 3" | ✅ |
| `check_platform_capability_matrix.sh` | ✅ see "BLUE25 C-wave 5" | ✅ |
| `check_platform_create_coverage.sh` | ✅ see "BLUE25 C-wave 8" | ✅ |
| `check_platform_impl_matrix.sh` | ✅ see "BLUE25 C-wave 5" | ✅ |
| `check_readable_flag_is_true_when_get_answers.sh` | ✅ see "BLUE25 C-wave 7" | ✅ |
| `check_routing_match_is_exhaustive.sh` | ✅ see "BLUE25 C-wave 8" | ✅ |
| `check_rw_prefix_is_abi_only.sh` | ✅ see "BLUE25 C-wave 5" | ✅ |
| `check_single_creation_mechanism.sh` | ✅ see "BLUE25 C-wave 8" | ✅ |
| `check_spacing_is_not_sibling_layout.sh` | ✅ see "BLUE25 C-wave 2" | ✅ |
| `check_state_source_is_the_base.sh` | ✅ see "BLUE25 C-wave 2" | ✅ |
| `check_svg_snapshots.sh` | ✅ see "BLUE25 C-wave 4" | ✅ |
| `check_test_guard_uniqueness.sh` | ✅ see "BLUE25 C-wave 6" (parser also repaired) | ✅ |
| `check_text_coverage_claim_matches_features.sh` | ✅ see "BLUE25 C-wave 8" | ✅ |
| `check_text_model_is_single_sourced.sh` | ✅ see "BLUE25 C-wave 2" | ✅ |
| `check_text_origin_is_a_top_edge.sh` | ✅ see "BLUE25 C-wave 2" | ✅ |
| `check_text_vertically_centred.sh` | ✅ see "BLUE25 C-wave 2" | ✅ |
| `check_view_failures_are_local.sh` | ✅ see "BLUE25 C-wave 2" | ✅ |
| `check_view_keys_are_unique.sh` | ✅ see "BLUE25 C-wave 2" | ✅ |
| `check_visual_regression.sh` | ✅ see "BLUE25 C-wave 6" | ✅ |
| `check_web_engine_honest.sh` | ✅ see "BLUE25 C-wave 8" | ✅ |
| `check_widget_registration_fidelity.sh` | ✅ see "BLUE25 C-wave 6" | ✅ |
| `check_wire_rules_are_data.sh` | ✅ see "BLUE25 C-wave 4" | ✅ |

## Android runtime round (2026-10-01)

| gate | injected | reported |
|---|---|---|
| `check_jni_signatures.sh` (strengthened, 2026-10-01) | changed `public static native int nativeMethodCount();` in `bindings/android/java/rust_widgets/RustWidgets.java` to `String nativeMethodCount()` | `  -- Android testapp wrapper` / `❌ \`nativeMethodCount\` return: Java implies jstring, Rust declares jni::sys::jint (Java_rust_1widgets_RustWidgets_nativeMethodCount)` / `JNI signature check: 8 declarations, 1 error(s)` |
| `check_android_runtime.sh` (new) | replaced the macOS SDK-layout fallback in `tools/run_android_testapp.sh` with `SDK_ROOT="/nonexistent-sdk-for-injection"`, i.e. re-created the state the gate was written for (the scripts could only find the SDK on the Linux layout) | the gate's own banner still printed (`SDK=/Users/mikewolfli/Library/Android/sdk AVD=Medium_Phone_API_36.1`) and the probe then refused: `error: adb not found at /nonexistent-sdk-for-injection/platform-tools/adb`; exit status **2** with **no** `unsupported host` marker, so `run_all_gates.sh` classifies it `FAIL` rather than `SKIP` |
| `check_status_docs_name_real_types.sh` | added `external fun nativeCreateSeekBar(parent: Long): Long` to the ```kotlin``` sample in `src/platform/android/activity_integration.md` (whose `package rust_widgets` attributes it to the Android wrapper) | `platform docs: 38 native type name(s) checked across 6 document(s); 57 JNI entry point(s) derived from src/bindings/java_jni.rs` / `❌ a status page claims a native object its backend does not create (1):` / `   src/platform/android/activity_integration.md:32 sample (package rust_widgets) calls \`nativeCreateSeekBar\`, which bindings/android/java/rust_widgets/RustWidgets.java does not declare` |
| `check_gates_are_worth_running.sh` | adding `tools/check_android_runtime.sh` without a line here | `FAIL  these gates have no line in tools/gates_reverse_injection.md:` / `        check_android_runtime.sh` |

> **Why this gate did not exist before, and what it would have caught.** `check_android_cross.sh`
> compiles the four Android ABIs and `check_profiles.sh` compiles the JNI feature set, but nothing
> **ran** the probe. Five defects were therefore sitting behind green compile gates, each one fatal
> to the first real run on a macOS host: the NDK toolchain directory hardcoded to `linux-x86_64`;
> a JDK resolved as `command -v javac` (11) where `avdmanager` demands 17+; `$JAVA_HOME/bin/keytool`
> read while `JAVA_HOME` was unset (aborting under `set -u`); `mapfile` (bash 4+) used where macOS
> ships bash 3.2; and the system-image package hardcoded to `android-34`. All five are type-clean
> and run-fatal, which is precisely the asymmetry `check_apple_native.sh` covers on the Apple side.

> **The Java-wrapper check is the same lesson one level up.** `activity_integration.md` quoted the
> *desktop* wrapper's 44-method surface as an Android sample, while the Android class it names
> declares 8 and only one of them was in the sample. The existing JNI check passed because every
> name *is* exported from `src/bindings/java_jni.rs` — the wrong question. A document that shows a
> host what to bind against has to be checked against **that** wrapper's declarations, and the
> sample's `package` line is the only thing that says which wrapper it means.

## BLUE27 icon entry contract round (2026-10-13)

`check_icon_entry_contract.sh` landed with the U0 entry inventory and had no line here, which
`check_gates_are_worth_running.sh` reported as criterion 3 — a gate that has never been shown to go
red is indistinguishable from one that always passes. All four of its checks were injected
separately, each restored byte-identically (`cmp`-verified) before the next.

| gate | injected | reported |
|---|---|---|
| `check_icon_entry_contract.sh` (A1) | reverted `Button`'s refusal to the pre-U1 shape: the getter's `Err(CapabilityAccessError::IconSourceNotPersistable)` → `UnknownProperty`, leaving the test's `assert_eq!` mention in place (the defect the check exists for is a getter that reports no icon instead of refusing) | `❌ button.rs publishes icon_source but its getter never returns IconSourceNotPersistable` |
| `check_icon_entry_contract.sh` (A2) | removed `Chip`'s icon draw so the typed setter stores a value nothing paints: `paint_icon(` → `sketch_icon(` in `src/widget/special_widgets/chip.rs` | `❌ chip.rs has set_item_icon_source but no icon draw call (dead state)` |
| `check_icon_entry_contract.sh` (A3) | removed `Chip`'s row-channel marker so a collection with typed item icons had neither a document channel nor a named reason: every `RecordField::optional(` → `RecordField::required(` in `src/widget/special_widgets/chip.rs` | `❌ chip.rs has no record channel and no documented reason` |
| `check_icon_entry_contract.sh` (A4) | removed one `from_name` arm so the closed token vocabulary had a hole: `"info" => Some(Self::Info),` deleted from `src/widget/display_widgets/icon_names.rs` | `❌ token 'info' from tools/icon_tokens.txt has no from_name arm` |
| `check_icon_entry_contract.sh` (A5, added 2026-10-13) | made the committed inventory stale: deleted one entry line from `tools/icon_entry_inventory.txt` | `❌ tools/icon_entry_inventory.txt is stale; regenerate with tools/gen_icon_entry_inventory.py` / `check_icon_entry_contract: 1 finding(s)` (exit 1; exit 0 after restoring) |
| `check_node_icon_contract.sh` (added 2026-10-13) | made the JS encoder emit a token the library does not know: `wire = \`builtin\|${value.name}\`` → `+ "X"` in `bindings/nodejs/index.js` | `❌ FAIL writing a built-in descriptor succeeds` / `❌ FAIL the built-in descriptor round-trips through the JS wire form — null` / `NODE-ICON-PROBE: FAIL (2)` / `check_node_icon_contract: the Node binding failed the icon contract` (exit 1; exit 0 after restoring) |
| `check_node_icon_contract.sh` (re-run 2026-10-13 after the koffi port) | the same injection, to confirm the port did not weaken the gate: `wire = \`builtin\|${value.name}\`` → `+ "X"` in `bindings/nodejs/index.js` (now koffi-based) | `❌ FAIL writing a built-in descriptor succeeds` / `❌ FAIL the built-in descriptor round-trips through the JS wire form — null` / `NODE-ICON-PROBE: FAIL (2)` (exit 1; `cmp`-verified restore → `NODE-ICON-PROBE: PASS`, exit 0) |

> **Two injections that did NOT fire, recorded because they are the more useful part.** The first
> attempts at `check_node_icon_contract.sh` reverted `encodePropertyValue`'s 64-bit slots to raw
> BigInts — the shape that originally threw `writeInt64: Number/String 64-bit value required`. Both
> passed. The reason is that the fix *is* a conversion at the call boundary
> (`withWireArguments` → `int64Argument`), so a BigInt produced inside the encoder never reaches
> `ref-napi`; the injection was neutralised by the very code it was meant to test. The hook that
> still discriminates is the **encoder's output** (the row above), not its internal representation —
> and the same lesson applies to the id fix, whose `Number()` rounding is also converted at the
> boundary. Recorded here so the next person does not spend the same time re-deriving it.

After all four restorations the gate exits 0.

> **A1 was strengthened because that injection did not fire on the first attempt.** The original A1
> test was `grep -q 'IconSourceNotPersistable' "$control"`, which the **test** assertion
> (`assert_eq!(control.get("icon_source"), Err(...))`) satisfies just as well as the production arm
> does; deleting only the production arm left the gate green, which is the one thing a gate must
> never do. It now requires the refusal to *be* the line — `^[[:space:]]*(return[[:space:]]+)?Err\(CapabilityAccessError::IconSourceNotPersistable\)`
> — a shape no `assert_eq!` line has, measured above: production arm deleted → `❌`, restored
> byte-identically (`cmp`) → `✅`. The rule this yields: a text gate must anchor on the shape of the
> the code it is about, not on a token that appears anywhere in the file. The behavioural proof is still
> `tests/icon_record_roundtrip_test.rs::a_runtime_only_source_refuses_the_row_read_on_every_channel`
> (entry level) and the per-control property tests (control level); A1 is the text-level smoke check
> that the refusal has not been deleted outright.

## macOS cross-target round (2026-10-16)

`check_macos_cross.sh` landed with the macOS display module (`src/platform/macos/displays.rs`, the
§十二 answer for this backend). It compiles every `cfg(target_os = "macos")` + `cocoa-legacy`/`macos`
module for both darwin ABIs on a Linux host, which needs no Apple toolchain (`--all-targets` and the
`desktop` set do: `alloca` and `minimp3-sys` compile C for the target — recorded in the gate's
header, not a defect).

| gate | injected | reported |
|---|---|---|
| `check_macos_cross.sh` | added `let _injection: u32 = "deliberate type error to prove the cross-check covers this module";` to `src/platform/macos/displays.rs` | `error[E0308]: mismatched types` / `--> src/platform/macos/displays.rs:106:31` / `expected \`u32\`, found \`&str\`` / `error: could not compile \`rust_widgets\` (lib)` (exit 1; restored byte-identically → exit 0) |
| `check_macos_cross.sh` (a genuine defect it found on its first cold run, not an injection) | nothing — the gate was simply run for the first time | `error[E0054]: cannot cast \`i32\` as \`bool\`` / `--> src/platform/macos/file_picker.rs:65:71` and `:68:65` / `FAIL: \`aarch64-apple-darwin\` does not type-check with the macOS backend feature set` (exit 1 on aarch64 only) |

> **The second row is the point of the gate, and it is a real finding.** `objc` 0.2 defines
> `BOOL = c_schar` (`i8`) on **every arch except aarch64**, where it is `bool`
> (`objc-0.2.7/src/runtime.rs`), so `1 as BOOL` compiles for `x86_64-apple-darwin` and fails for
> `aarch64-apple-darwin`. `src/platform/macos/file_picker.rs` had exactly two such casts, and they
> are the same lines `feedback-20261015.md` §十.1 quoted as *fixed* by `8178d048` — that fix was only
> ever complete for the Intel slice, because `x86_64-apple-darwin` was the only one being checked.
> Both now use `cocoa::base::YES` (the arch-correct constant). `grep -rn 'as BOOL' src/` is the
> iceberg scan and returns nothing else. Which is the lesson worth keeping: a cross gate that checks
> **one** ABI is a gate that can hide a break in the other, exactly as `check_ios_cross.sh` records
> for the device/simulator split.

## Structural-rules round (2026-10-22): HX-02 / HX-03 / HX-07

Two gates were added with the structural issues, and both were injected before being
recorded here. Each injection is a line of source that is a defect by the gate's own rule,
removed immediately after the run so the working tree is unchanged.

| gate | injected | reported |
|---|---|---|
| `check_wildcard_exports.sh` | re-added `pub use crate::platform::types::*;` to `src/platform/contract.rs` (the exact cross-module wildcard HX-07 removed) | `❌ src/platform/contract.rs:101 forwards \`crate::platform::types::*\`, but \`types\` is not a module declared in this file. Declare it here or re-export the specific names (\`pub use crate::platform::types::{A, B};\`) so this file's surface stays its own.` / `check_wildcard_exports: FAILED (1 unowned wildcard(s))` |
| `check_source_structure.sh` | added `pub(crate) fn _probe() {}` to `src/widget/advanced_widgets/mod.rs`, a `mod.rs` that had just been cleaned to declarations only | `❌ src/widget/advanced_widgets/mod.rs: defines 1 item(s) in a \`mod.rs\` (first: \`pub(crate) fn _probe() {}\`). Principle #8: declare and re-export here, define in a sibling file.` / `check_source_structure: FAILED (1 finding(s))` |

> **What these injections do not prove.** Neither gate was injected in its *second*
> direction (the stale-allowlist one: an entry that stays in `MOD_RS_PENDING` or
> `TOO_LONG_PENDING` after the file is fixed). That branch shipped with a live proof
> instead — `src/widget/advanced_widgets/mod.rs` was extracted to `range.rs`, its
> allowlist entry was deleted in the same edit, and the gate's own message for the
> opposite case is the one it would have printed had the deletion been forgotten:
> "no longer defines items — remove it from MOD_RS_PENDING (a stale allowlist entry
> excuses nothing and hides the next regression)". Recorded as a gap rather than claimed
> as a pass.

## Demo crate compile round (2026-10-26)

The three demo crates under `demo/` depend on this library by path and are not workspace
members, so no root target compiled them. Two of them were broken (a `Layout` impl that
predated the `arrange` / `arrange_with_context` / `update_with_context` entries the trait
requires with no default) and nothing reported it. `check_demo_crates.sh` is the gate.

| gate | injected | reported |
|---|---|---|
| `check_demo_crates.sh` | renamed `fn arrange(` → `fn arrange_removed(` in `demo/control/src/app.rs`, so that crate no longer implements the required `Layout::arrange` | `═══ DEMO CRATE: demo/control ═══` / `error[E0046]: not all trait items implemented, missing: \`arrange\`` / `  ❌ demo/control does not compile` / `check_demo_crates: passed=2 failed=1` |

## Round 12 (2026-11-06) — regression round (appearance, caches, cross targets)

| gate | injected | reported |
|---|---|---|
| `check_platform_facts_matrix.sh` | removed the `reports_window_moves` row from `docs/plans/platform_facts_matrix.md`, which the gate regenerates from the `Platform` trait | `FAIL: .../docs/plans/platform_facts_matrix.md is stale; run tools/generate_platform_facts_matrix.py` / `RESULT: FAIL` (after restoring the file: `PASS: ... matches the source`) |
| `check_profile_target_matrix.sh` | added a nonexistent `not-a-feature` to the `desktop@windows` cell feature list | `error: the package 'rust_widgets' does not contain this feature: not-a-feature` / `FAIL desktop@windows (exit 101)` (restored byte-identical; the gate passes 14/14 cells) |
| `check_platform_probe.sh` | removed the `"open_external",` row from `DIAGNOSTIC_NAMES` in `src/platform/diagnostics.rs` | `FAIL: bit names/order drifted: got [clipboard_mime … file_dialog ], expected [… file_dialog open_external ]` / `RESULT: FAIL` (restored: `RESULT: PASS`) |
| `check_target_backend_selection.sh` | first: renamed `WasmPlatform::default()` to `WasmBackend::default()` while the gate still matched the bare type name — **the gate stayed green**, exposing a substring-only judgement; after anchoring every pattern to its `Box::new(...)` construction shape, the same rename was repeated | `FAIL: wasm32 selects WasmPlatform (missing 'Box::new(crate::platform::wasm::WasmPlatform::default())' in runtime.rs)` / `RESULT: FAIL` (restored: `RESULT: PASS`) |
| `check_platform_docs_truthfulness.sh` | first version was vacuous: the source pattern equalled the claim token, so the claiming doc comment satisfied it. After anchoring to call shapes, renamed the real `window.setContentMinSize_(size)` call to `setContentMinSizeRenamed_` | `claiming file without a boundary: src/platform/macos_objc2/native.rs` / `FAIL: setContentMinSize is claimed without a source call or an explicit unsupported note` / `RESULT: FAIL` (restored: `RESULT: PASS`) |
| `check_native_control_paths.sh` | two probes. First appended `// get_platform().create_button()` to `src/lib.rs` and the gate **stayed green** (prose satisfied it). After anchoring to non-comment lines, appended a real `fn _injected_probe() { let _ = ...get_platform().create_button(); }` | code probe: `FAIL: src/lib.rs calls a Platform::create_* directly` / `RESULT: FAIL`; the comment probe still: `RESULT: PASS` (restored: `RESULT: PASS`) |

### Bookkeeping: gates named but not yet injected

`check_gates_are_worth_running.sh` step [3/3] fails when a gate has **no line at all** here.
These two gates still exist without one, and both are **host-limited**: the BSD and Redox targets
are not installed on this machine (a Rust target for Redox is not distributed through rustup), so
there is nothing to inject them into. The `—` rows record them as the honest backlog the file's
own status column defines, rather than inventing an injection that was never run.

The other six of the original eight were injected in round 12 (four are recorded above; two of
those probes first **stayed green** and exposed vacuous assertions, which is why the gates were
anchored before the successful injection).

| gate | injected | reported |
|---|---|---|

## Round 11 (2026-10-28) — gates that had no record

| gate | injected | reported |
|---|---|---|
| `check_profile_builds.sh` | appended a profile-gated compile error to `src/lib.rs`: `#[cfg(feature = "mini")] compile_error!("reverse-injection probe: the mini profile must not compile");` — the reduced profile is the last arm the gate reaches, so this also proves the desktop/tablet/mobile/embedded arms ran first | `── mini: check` / `error: reverse-injection probe: the mini profile must not compile` / `3672 \| compile_error!("reverse-injection probe: the mini profile must not compile");` / `❌ mini: check failed: cargo check --lib --no-default-features --features mini` |
| `check_profile_compatibility.sh` | temporarily removed `validate_profile_features()` from `build.rs` | exit 1 at the first pair: `FAIL: unsupported profile combination was accepted: desktop,tablet` (restored guard: all 11 invalid profile combinations rejected with the explicit diagnostic) |

## Round 12 (2026-10-28) — macOS canvas lifecycle (PF-X03 / PF-X06)

| gate | injected | reported |
|---|---|---|
| `check_macos_canvas_lifecycle.sh` (A: cache reuse) | in `src/platform/macos_objc2/native.rs::cached_bitmap_context`, replaced the staleness test with `let stale = true;` so every paint rebuilds the bitmap context | `platform::macos_objc2::native::canvas_bitmap_cache_tests::a_same_size_repaint_reuses_the_cached_bitmap_context --- FAILED` / `assertion \`left == right\` failed: a same-size repaint must not build another context` / `test result: FAILED. 2 passed; 1 failed` |
| `check_macos_canvas_lifecycle.sh` (B: lifecycle wiring) | in `src/platform/macos_objc2/platform_impl.rs::mount_surface`, restored the pre-fix gate `if !self.state.mount_surface_record(id, rect) { return false; }` — the backend widget record the public `mount_widget_object` path never creates, i.e. the exact defect the new probe found | `[3/3] objc2 surface lifecycle (2000 distinct + 200 reused ids)` / `macos_canvas_lifecycle_probe: FAIL cycle 0: mounted=false unmounted=false unregistered=true` |

> Both injections were reverted immediately after capturing the output, and the gate was re-run green
> (`PASS cycles=2000 reuse_cycles=200` on `cocoa` and on `macos-objc2-preview`). The lifecycle probe
> deliberately does **not** assert resident memory: with this crate's bookkeeping entirely disabled a
> bare AppKit `alloc`/`addSubview:`/`removeFromSuperview`/`release` cycle still grows peak RSS by
> ~4 KB/cycle on macOS 15, so an RSS assertion would fail a correct build (see the gate header).

## Round 13 (2026-11-02) — present matrix failure propagation

| gate | injected | reported |
|---|---|---|
| `check_present_matrix.sh` | temporarily replaced `tools/run_present_macos.sh` with a stub that exits 1 (the probe-failure path a missing/broken surface takes) | `--- [1/4] macOS (real window) ---` / `macOS  RUN  FAIL (exit 1)` / `check_present_matrix: FAIL (1 platform(s))` (exit 1) |

> The helper was restored and the gate re-run green immediately after the capture. The injection
> proves the FAIL arm is reachable; SKIP(host-limited) remains a separate, named outcome.

## Round 14 (2026-11-02) — RW-44 / RW-58 censuses

| gate | injected | reported |
|---|---|---|
| `check_setter_census.sh` | `tools/check_setter_census.py --inject=button.set_text` — pretends a classified setter is absent from `PROGRAMMATIC_ONLY_SETTERS` | `FAIL: injected unclassified setter button.set_text` (exit 1) |
| `check_scrollable_census.sh` | `tools/check_scrollable_census.py --inject=tab_bar` — removes a named exclusion on paper | `FAIL: injected unclassified control tab_bar` (exit 1) |

> Both injections are computed by the gate itself (the setter/control must currently be classified,
> otherwise the injection is reported as proving nothing), and both were re-run green immediately
> after the capture: `setter census: OK (controls=240, ledger=777, unclassified=0)` and
> `scrollable census: candidates=48 rows=31 pixels=2 excluded=15 gaps=0` (after round 9 closed the row-unit gaps).

## Round 15 (2026-11-08) — modal-loop heartbeat and macOS backends clippy

| gate | injected | reported |
|---|---|---|
| `check_modal_loop_frame_heartbeat.sh` | changed the shared heartbeat's enrolment from `kCFRunLoopCommonModes` to `kCFRunLoopDefaultMode` in `src/platform/macos_heartbeat.rs` (the exact regression the module was written to prevent) | `[1/5] the macOS heartbeat lives in the run-loop modes AppKit's modal loops run` / `  ❌ src/platform/macos_heartbeat.rs does not add its timer in kCFRunLoopCommonModes; a drag would not drain` / `check_modal_loop_frame_heartbeat: 1 finding(s)` (exit 1) |
| `check_macos_backends_clippy.sh` | added `let injection_probe_unused = 1;` to `MacOSObjc2Platform::backend_name` in `src/platform/macos_objc2/platform_impl.rs` | `error: unused variable: 'injection_probe_unused'` / `error: could not compile 'rust_widgets' (lib) due to 1 previous error` / `  ❌ both (macos,macos-legacy) has a clippy finding; reproduce with:` / `check_macos_backends_clippy: 3 finding(s)` (exit 1) |

> Both injections were reverted immediately and the gates re-run green in the same round:
> `modal-loop frame heartbeat: OK (macOS common modes + Win32 size/move loop, both guarded)` and
> `macOS backends clippy: OK (objc2, cocoa and the two-backend combination are warning-free)`.
> The clippy record shows three findings because the `desktop` cell also compiles the objc2 module
> on an Apple target, so the injected warning is visible in every configuration that includes it.

## Round 16 (2026-11-09) — Linux/GTK type-check closure (GV4-02)

| gate | injected | reported |
|---|---|---|
| `check_linux_gtk_check.sh` | added a probe function to `src/platform/linux/platform_impl.rs` under `cfg(all(unix_desktop, feature = "gtk-native"))`: `fn _reverse_injection_probe() -> u8 { "this is not a u8" }` | `error[E0308]: mismatched types` / `  --> src/platform/linux/platform_impl.rs:48:5` / `   \|     "this is not a u8"` / `   \|     ^^^^^^^^^^^^^^^^^^ expected \`u8\`, found \`&str\`` / `❌ Linux/GTK type-check failed` (exit 1) |

> The probe was reverted immediately and the gate re-run green in the same round:
> `✅ Linux/GTK type-check passed (compile only; no link)` (28.1 s, zero warnings). The gate is
> host-gated: without the Linux target, pkg-config or gtk+3 it prints `unsupported host (…)` and
> exits 2 (recorded as SKIP by the runner), which is the honest host limit rather than a timeout.

## Work-log index round (2026-11-12)

AG6-13 / A3-01: `docs/log/` had 21 live and 118 archived logs with no index and no gate, which
is how 21 of 27 log references in the instruction surface came to point at files that had moved.
`docs/log/README.md` is now the index and `check_log_archive_has_index.sh` compares it with the
directory in both directions.

| gate | injected | reported |
|---|---|---|
| `check_log_archive_has_index.sh` | created `docs/log/archive/log-29991231-1.md` with no index row | `[3/4] every archived log is named in the index` / `  FAIL  these archived logs are not linked from docs/log/README.md:` / `          log-29991231-1.md` / exit 1 |
| `check_log_archive_has_index.sh` (dangling branch) | appended a row linking `archive/log-29991231-9.md`, which does not exist | `[4/4] the index names no log that is not on disk` / `  FAIL  docs/log/README.md links logs that do not exist:` / `          archive/log-29991231-9.md` / exit 1 |

## Event-name vocabulary round (2026-11-12)

DX-10: `on_` is a listener-method prefix in other toolkits, not an event name. The root crate
published three such names (`on_line_crossed`, `on_category_toggled`, `on_header_clicked`); all
three are now published without the prefix, with the old spelling recorded in `EVENT_ALIASES` and
still answered by `event_signal_dyn`. The new gate also freezes the suites crate's remaining
prefixed names as an explicit backlog.

| gate | injected | reported |
|---|---|---|
| `check_event_names_follow_the_convention.sh` | added `on_bogus` to the `chart_reference_line` row of `tools/event_published_census.txt` | `published event names checked: 773 (across 221 controls)` / `FAIL  these published event names carry the listener prefix:` / `  chart_reference_line: on_bogus` / exit 1 |

Two findings from building it, recorded because neither was visible before:

* the gate's first version also scanned the **suites** crate and found eight more prefixed names
  there (`on_matches_changed`, `on_overview_drag`, `on_entry_activated`, `on_chapter_entered`,
  `on_chapter_selected`, `on_header_clicked`, `on_task_selected`, `on_window_requested`). They went
  into `SUITES_BACKLOG` so a new one could not ship while the backlog was measured; all eight have
  since been migrated (field + arm + `EventSchema` + alias), so the backlog is now the **empty
  set** and the gate fails if a name is ever added back without a decision.
* `tools/check_event_signal_dyn.py::resolved_names` matched only the literal immediately before
  `=>`, so an arm spelled `"canonical" | "legacy" =>` was seen as resolving **only** the legacy
  name. That is the direction the gate exists to catch, so the reader now reads every alternative
  (and accepts a legacy spelling that `EVENT_ALIASES` maps to a published name).

## Machine-readable capability document (2026-11-12)

AG-13: "what properties and events does this control have?" required reading two ~1500-line source
files. `docs/capability_schema.json` now commits the answer the factory already holds, produced by
`examples/export_capability_schema.rs`. The exporter pins `profile`/`triple` to `"any"` so the
document does not depend on the machine that regenerated it.

| gate | injected | reported |
|---|---|---|
| `check_capability_schema_is_current.sh` | appended one byte to the committed `docs/capability_schema.json` | `❌ docs/capability_schema.json does not match a fresh export (1077699 committed bytes, 1077698 regenerated).` / `Run ... and commit the result.` / exit 1 |

The sentinel steps ([3/4], [4/4]) are not separately injected: they exist for the case where the
**exporter** stops carrying a fact (a control losing the shared `a11y_role` row, a renamed event
reverting), which a byte comparison cannot see because the exporter is internally consistent in
both states.

## Event-wiring registration (2026-11-12)

The 39 controls whose `event_signal_dyn` was already implemented but unregistered were added to
`CONVERTED` + `STRUCT_IMPL`. Two injections now prove both failure directions, including the new
direction-2 branch:

| gate | injected | reported |
|---|---|---|
| `check_event_signal_dyn.sh` (`--inject=`) | pretended `tree_find_bar.match_changed` had no arm | `tree_find_bar: \`match_changed\` is published but \`event_signal_dyn\` does not resolve it` / `tree_find_bar: \`event_signal_dyn\` resolves \`__injected__\`, which neither this control nor any control sharing its struct publishes — nothing can subscribe to it` / exit 1 |
| `check_event_signal_dyn.sh` (`--inject-unconverted=`) | pretended `tree_find_bar` was not registered in `CONVERTED` | `tree_find_bar: publishes 1 event(s) but is neither converted nor listed in NOT_YET_CONVERTED with a reason` / exit 1 |

The `--inject-unconverted` mode exists because `NOT_YET_CONVERTED` is now empty: without it the
hard-failure branch could only be observed by a real regression. Registering the 39 controls also
put their arms under `check_event_payload_types.sh` for the first time, which found two real
carrier mismatches (`badge.count_changed` delivered `Int` for a declared `UInt`;
`key_sequence_editor.key_sequence_changed` delivered the compatibility tuple for a declared scalar
string). Both arms were fixed; the second has a regression test.

## Suite control count (2026-11-12)

T3-03/T3-52: the maps group gained `map_marker_detail` (8 controls) while the suites and both root
READMEs still said 7/39. `check_suite_control_count.sh` derives each group's count from its install
table's array length and compares it with the documents, so the table cannot drift from the code.

| gate | injected | reported |
|---|---|---|
| `check_suite_control_count.sh` | changed the suites README total from `**40 controls in 7 groups**` to `**39 controls in 7 groups**` | `FAIL suites README total says 39, install registers 40` / `suite control count: FAILED (1 finding(s))` |
| `check_suite_control_count.sh` (`--inject=form`) | the gate's own self-check pretends the form install table gained a row while every document stayed put | `FAIL suites README says 2 for \`form\`, install registers 3` / `FAIL suites README total says 40, install registers 41` / `FAIL README.md suites total says 40, install registers 41` / `FAIL README.zh-CN.md suites total says 40, install registers 41` / `suite control count: FAILED (4 finding(s))` |
| `check_suite_control_count.sh` (`--inject=no_such_group`) | names a group the gate does not scan | `--inject=no_such_group: not a scanned group` / exit 2 |

The `--inject` mode exists so the check's ability to fail is exercised on every run instead of
depending on a hand edit to the tree. The per-group comparison is not separately injected: it reads
the same install tables that produce the total, so a per-group mismatch is the same code path with a
smaller left-hand side.

## Strengthened positive assertions (2026-11-12) — W4-36

Both gates had a positive assertion that a comment or a call site could satisfy. The injections
below remove only the **real code shape** and leave those distractors in place, so they prove the
new anchors fail for the right reason.

| gate | injected | reported |
|---|---|---|
| `check_apple_thread_safety.sh` | renamed the only code-line `setFrame:` selector to `setFrameX:` in `src/platform/macos/canvas.rs`; the five comment occurrences of `setFrame:` stayed put | `❌ src/platform/macos/canvas.rs: expected a setFrame: call for the surface view` / `check_apple_thread_safety: FAILED with 1 issue(s)` / exit 1 (restored: `✅ check_apple_thread_safety: all Apple native FFI guards present`) |
| `check_platform_docs_truthfulness.sh` | renamed the Linux `fn set_window_state` declaration to `set_window_state_renamed`, leaving its `self.state.set_window_state(..)` call sites and doc prose intact | `FAIL: src/platform/linux/platform_impl.rs: does not declare set_window_state` / `RESULT: FAIL` (restored: `RESULT: PASS`) |

Before the change, the first injection still satisfied `grep -q 'setFrame:'` (five comment lines),
and the second still satisfied the bare-token `grep -q set_window_state` (the call sites), which is
the failure mode principle #106 names.

## Gate-weakness batch (2026-11-13) — W6-15 / W6-35

Seven gates judged an implementation by a token, a fixed window or a slice that ran past the
function it named. Each was re-anchored to the asserted code's shape with
`tools/lib_source_scan.sh` (`rw_strip_line_comments`, `rw_slice_function_body`,
`rw_enclosing_function_name`) and then re-injected. The `reported` column quotes the run.

| gate | injected | reported |
|---|---|---|
| `check_native_redraw_goes_through_the_runtime.sh` | added an unannounced `self.native.lock_guard().widgets.values().next().map(\|w\| w.queue_draw());` to `create_file_dialog` in `src/platform/linux/platform_impl.rs` — the *neighbouring* function of `create_window`, whose announcement the old slice swallowed | `FAIL  these files queue more platform redraws than they announce:` / `src/platform/linux/platform_impl.rs:1195 in create_file_dialog()` / exit 1. The old extractor on the same tree produced a 1126-line slice and `old_verdict=PASS` (measured after the injection). Restored: `PASS` at each of the three steps, exit 0 |
| `check_web_engine_honest.sh` | changed the `supports_web_engine` default body to `true // false` (the old `grep false` was satisfied by the trailing comment) | `FAIL  the default body does not answer 'false'; got: true`. Old extractor on the same tree: `DEFAULT_LINE='        true // false'`, `old_verdict=PASS`. Restored: `PASS supports_web_engine() exists and defaults to false`, exit 0 |
| `check_semantic_state_is_not_in_the_interaction_chain.sh` | inserted `return WidgetState::Error;` as the first statement of `widget_state` in `src/widget/input_widgets/text_entry/lineedit/events.rs` | `FAIL  a widget_state implementation returns a semantic variant:` / `src/widget/input_widgets/text_entry/lineedit/events.rs:113:        return WidgetState::Error;` (restored: `PASS`, exit 0) |
| `check_single_creation_mechanism.sh` | replaced the `self.insert_widget(LinuxHandleKind::FileDialog, …)` handle record in linux's `create_file_dialog` with `let _ = (x, y, width, height); 0` | `❌ src/platform/linux/platform_impl.rs:1187 overrides create_file_dialog — the host must create no per-kind control` / `single-creation-mechanism gate: FAILED (1 finding(s))` (restored: four `✅ … records a logical state handle` lines, exit 0) |
| `check_elevation_is_not_one_value.sh` | added `let _probe_shadow = Shadow { x: 0, y: 2, blur: 6, color: Color::rgba(0, 0, 0, 60) };` as the first statement of `role_base_style` | `FAIL  role_base_style builds a Shadow literal instead of reading a level:` / `2:        let _probe_shadow = Shadow { … }` (restored: `PASS`, exit 0) |
| `check_apple_thread_safety.sh` | removed `mtm: MainThreadMarker,` from `create_ui_window` in `src/platform/ios/native.rs` | `❌ src/platform/ios/native.rs:106: entry point has neither a MainThreadMarker parameter nor a marker check` / `check_apple_thread_safety: FAILED with 1 issue(s)` (restored: `all Apple native FFI guards present`, exit 0). The slice for `create_ns_window` is the whole 56-line body; the old window was 14 lines (measured) |
| `check_single_frame_driver.sh` | added `tick_animations(1);` as the first statement of `count_animating_widgets` in `src/widget/runtime/frame.rs` | `FAIL  tick_animations is called from runtime.rs but outside drive_frame:` / `src/widget/runtime/frame.rs:501:    tick_animations(1);` (restored: `OK (one driver, no competing call sites)`, exit 0) |
| `check_abi.sh` | changed README.md's bolded claim `**152 \`rw_*\` functions**` to `**151 \`rw_*\` functions**` | `README.md documents 151 rw_* functions but include/rw_generated.h declares 152.`, exit 1 (restored: `ABI checks passed.`, exit 0). Anchor check: inserting the prose line `Prose decoy: 999 rw_* functions are mentioned here before the real claim.` *before* the claim leaves the gate green, while the old `grep -oE '[0-9]+ …rw_…' \| head -1` read `999` on that same tree |

`check_first_value_not_zero.sh` is not in the seven, but its comment-strip refactor exposed a
pre-existing defect worth recording: the file's `sed … \| grep -q …` under `pipefail` made it exit 1
on a correct tree in 3 of 6 runs (naming `pie_chart.rs` / `line_chart.rs` at random). The pipeline
now reads its matches before testing them, and the visibility anchor requires the control's *own*
read (`self.is_visible()`, `self.base.is_visible()`, or a non-assignment `self.visible`), not
`legend.is_visible()` — which is why the chart constructors now pass deterministically: 6 of 6 runs
exit 0 with `PASS  55 PropertyDriver constructions audited`.

## New-gate injection records (2026-11-13) — W6 round

Seven gates landed without an injection record; `check_gates_are_worth_running.sh`
criterion 3 counts a missing record. Each was injected, observed red, and reverted.

| gate | injected | reported |
|---|---|---|
| `check_codemap_counts.sh` | changed `| Rust source files | 1,020 |` to `1,021` in `docs/plans/codemap.md` (the derivation was 1,021 after a new source file landed, so this row also proved the gate detects the real drift) | `FAIL: codemap §9 counts drifted; regenerate with …` / `Rust source files: derived 1021`, exit 1. Table regenerated with `python3 tools/gen_codemap_counts.py`; re-run `✅ codemap §9 counts match their derivations`, exit 0 |
| `check_disabled_state_covers_kinds.sh` | removed the first entry (`"about_dialog"`) from `DISABLED_STATE_KINDS` in `src/theme/preset_states.rs` | `checked=242 listed=241 missing=1 stale=0`, exit 1 (restored: `missing=0 stale=0`, exit 0) |
| `check_focus_reachable_key_arms.sh` | created `src/widget/zz_probe.rs` with `Event::KeyPress { key, .. } if self.base().focus_reason().is_some()` on a `WidgetKind::Label` control and no `is_focusable` override | `FAIL: these keyboard arms are gated on focus, but the control can never become the focus owner` / `src/widget/zz_probe.rs: kind(s) Label answer \`wants_keyboard_focus() == false\`…`, `checked=44 failed=1`, exit 1. Probe deleted; re-run `checked=43 failed=0`, exit 0 |
| `check_error_enums_implement_display_and_error.sh` | created `src/zz_probe_error.rs` declaring `pub enum ProbeError { A }` with no `Display`/`Error` impl | finding naming `src/zz_probe_error.rs` for the missing halves, exit 1 (probe deleted: `checked=30 failed=0`, exit 0) |
| `check_large_file_ratchet.sh` | created `src/zz_probe_big.rs` with 2005 comment lines (a file over the 2000-line limit the budget does not name) | finding naming `src/zz_probe_big.rs`, exit 1 (probe deleted: `✅ the >2000-line census holds`, exit 0) |
| `check_skill_copies_agree.sh` | appended `<!-- drift probe -->` to `dsh-plugin/assets/rust-widgets-maintainer/SKILL.md` | `skill copies have drifted; the two must say the same thing (W4-22):` / `+<!-- drift probe -->`, exit 1 (restored: `✅ skill copies agree`, exit 0) |
| `check_suites_conventions.sh` | created `crates/rust-widgets-suites/src/zz_probe.rs` with a raw `32 => {}` key arm | `checked files=96 raw_key_arms=1 modules=16 findings=1`, exit 1 (probe deleted: `raw_key_arms=0 findings=0`, exit 0) |

## Declaration-layer and wiring round (2026-11-15, W7/W8)

| gate | injected | reported |
|---|---|---|
| `check_module_reachability.sh` | changed `src/compat.rs`'s citation `src/widget/base.rs:142` to `:43` (a line 99 away from every `compat` mention) | `claims caller src/widget/base.rs:43, but +/-5 lines there never mention \`compat\`; the nearest mention is src/widget/base.rs:142 (line 99 away)`, exit 1. Restored: `✅ module reachability: 41 \`pub mod\` declarations all state their state` |
| `check_plan_archive_has_index.sh` | changed the §4 heading from `归档（37 份）` to `归档（38 份）` | `FAIL  archived plan files (§4 heading): README says 38, the tree has 37`, exit 1 (restored: four PASS rows, exit 0) |
| `check_i18n_catalogue.sh` | added a `widget.no_such_control.label` key to `language/en.json` only | language key-set drift and `names no registered control`, exit 1 (restored: `✅ i18n catalogue: languages agree and every control label is canonical`) |
| `check_plan_tables.sh` | removed one cell from a row of a table in `docs/plans/README.md` | `rows whose cell count disagrees with their header: 1` naming the file and line, exit 1 (restored: 0, exit 0) |
| `check_icon_entry_contract.sh` | `RW_ICON_ENTRY_CONTRACT_INJECT_MISSING=1` adds a pair for `__reverse_injection__.rs` | `__reverse_injection__.rs does not exist (and no <name>/api.rs) — the failure is the gate, not the control`, exit 1 |

## Repair round — gates that fired on the round's own change (2026-11-15/16, W7/W8)

Six of these are *not* synthetic injections: each gate failed on a real defect the repair round had
just introduced, and the fix changed the code rather than the judgement. They are recorded here
because "the gate caught me" is the only evidence that a gate is load-bearing.

| gate | what the round introduced | reported |
|---|---|---|
| `check_no_write_only_fields.sh` | `header_menu_scope: Option<ConnectionScope>` (held only for its `Drop`) in `table_widget/widget.rs` and `virtual_table/widget.rs` | `❌ write-only fields: 2` naming both fields (principle #99); fixed by renaming to `_header_menu_scope`, the `data_grid::bindings` `_scope` precedent |
| `check_control_rendering.sh` | the `avatar` sample arm set an explicit indigo disc colour, so the control rendered identically in light and dark | `these controls render identically in light and dark and are not recorded as theme-blind …: ["avatar"]`; fixed by letting `Avatar::disc_fill()` derive the colour from the theme |
| `check_capability_events_are_emitted.sh` | `TableWidget::sort_requested` was added to the census `table_widget:` row but not to the `table:` alias row | `❌ 1 emitted signal(s) are NOT published by their capability: table: sort_requested`; fixed by adding the name to both rows and re-deriving payloads |
| `check_large_file_ratchet.sh` | the keyboard label cache pushed `input_widgets/keyboard.rs` to 2012 lines | `crossed 2000 lines (total_lines_over_2000); split it or record why`; fixed by extracting `input_widgets/keyboard_labels.rs` (back to 1994) |
| `check_drawn_types_are_covered.sh` | `StepStrip` is a public `impl Draw` type with no factory row | `FAIL these impl Draw types are covered by no gate: StepStrip`; fixed by registering `step_strip` (capability, constructor, tie-break, census, snapshot) |
| `check_capability_schema_is_current.sh` | the new control and its properties made the committed schema stale | `1080405 committed bytes, 1087394 regenerated`; fixed with `cargo run --example export_capability_schema` |

Two follow-on gates fired inside the *fix* and are recorded with them:

| gate | reported | resolution |
|---|---|---|
| `check_setter_census.sh` + `properties_tests` (`no derivable typed schema`, `UnknownCommand`) | `set_step_state(index, completed, optional)` was published as a command but is a three-argument write, so no `set_<property>` shape describes it | removed from `commands:`, added to `programmatic_setters.rs` as `C: composite write … the steps records property carries the same state` |
| `check_event_signal_dyn.sh` | `step_strip` published `step_activated` with no `event_signal_dyn` arm | added the arm (`UInt(index)`), plus the two name maps in `check_event_signal_dyn.py` |

Non-injectable defect found while running the gates: five gate scripts had their first header line
outside the comment block (`check_behavior_matrix.sh`, `check_control_route_matrix.sh`,
`check_embedded_demo_schema.sh`, `check_event_model_signal_first.sh`, `check_visual_regression.sh`),
so bash printed `command not found` on every run and would have executed a same-named file from
`PATH`. All five now start the line with `#`.

## Classification page (issue-20261115 §6.4 plan A, 2026-11-16)

| gate | injected | reported |
|---|---|---|
| `check_widget_classification.sh` | changed the derived `base_widgets` count in `docs/plans/widget_classification.md` from `6` to `7` | `FAIL docs/plans/widget_classification.md is stale; run python3 tools/gen_widget_classification.py` plus `first difference at line 31` naming both spellings, exit 1. Regenerated: `✅ docs/plans/widget_classification.md matches its derivation`, exit 0 |

Two more gates fired on the same round (per-control sweeps re-run after `step_strip` registered):

| gate | what the round introduced | reported |
|---|---|---|
| `check_implicit_size_uses_metrics.sh` | `StepStrip::size_hint` returned literal sizes (`Size::new(240, 56)`) instead of deriving them | `these size hints derive an answer from literals … src/widget/companions/step_strip.rs:465`; fixed by routing through `ControlMetrics::implicit_size` + `estimate_line_height` (the `zoom_strip` precedent), and the now-unused `STRIP_HEIGHT` constant was deleted |
| `check_theme_fixtures.sh` | `step_strip` joined `DISABLED_STATE_KINDS`, so `themes/default.json` and `themes/dark.json` were missing its `step_strip:disabled` entry | `themes/default.json: OUT OF DATE (regenerate with themes/generate.sh)` with the missing block in the diff; fixed with `themes/generate.sh` |

While reading those failures, four gate scripts were found printing broken advice: the lines the
W8-14 rewrite added put **unescaped backticks inside double-quoted `echo`**, so bash ran
`Button::implicit_size`, `CheckBox::size_hint`, `CheckBox::label_gap`, … as commands and printed
`command not found` instead of the guidance (`check_implicit_size_uses_metrics.sh`,
`check_spacing_is_not_sibling_layout.sh`, `check_transition_durations_are_tokens.sh`,
`check_focus_ring_respects_reason.sh`). All five lines now escape the backtick.

Follow-up on the same gate: `check_theme_fixtures.sh` step [1] claimed "every built-in preset has a
checked-in fixture" while its loop covered only `default`/`dark`. It now checks presence for
`macos-light`/`macos-dark` too (presence is host-independent; only the byte comparison stays at two
presets, because those files carry the host's system UI family). The committed macos fixtures were
also missing the new `step_strip:disabled` row; it was inserted without the host-specific font
change the local regeneration would have brought along.

## Embedded-raster format (user-reported blank cards, 2026-11-16)

| gate | injected | reported |
|---|---|---|
| `check_svg_snapshots.sh` `[6/6]` | switched `encode_raster` back to BMP **and regenerated the snapshots**, so the committed bytes equalled their producer (step [3/3] green by construction) | `FAIL  these snapshots embed a BMP raster, which most SVG renderers drop:` naming all ten (`animated_image`, `image_gallery`, `image_view`, `pair_image_gallery`, …), exit 1. Restored: `PASS  10 snapshot(s) embed a raster, all of them PNG`, exit 0 |

Two unit tests cover the same contract at the source: `embedded_rasters_use_a_format_every_svg_renderer_understands`
(PNG signature, one encoder) and `detect_svg_format_after_a_prolog_comment` (a snapshot that starts with a
`<!-- … -->` prolog is still an SVG to this crate's own detector).

## Snapshot raster floor (issue-20261115 §10.3, 2026-11-16)

| gate | injected | reported |
|---|---|---|
| `check_snapshot_rasters.sh` | pointed it at a directory holding one SVG whose `<image>` embeds a 1×1 PNG (`--dir /tmp/rasterprobe`) | `FAIL these snapshots embed a placeholder instead of a picture:` / `placeholder.svg: embedded raster is 1x1 (1 px), smaller than the 8px / 128px placeholder floor`, exit 1. On the real tree: `20 embedded raster(s) across 546 snapshot(s), smallest 192 px`, exit 0 |

The `--dir` form is what makes this injectable: the real gate reads `snapshots/svg`, and a
hand-edited snapshot would be caught by `check_svg_snapshots`' byte comparison first, so the
placeholder case is only reachable by pointing the scan at a directory where the bytes *are* what
the producer would write.

## Suite snapshot set (2026-11-13)

The optional suites register controls the parent's exporter cannot see, so their pictures live
in `snapshots/suite-svg/` and need their own gate.

| gate | injected | reported |
|---|---|---|
| `check_suite_snapshots.sh` | appended one byte to `snapshots/suite-svg/map_view.svg` | `[2/3] regenerate with the suite exporter and compare byte for byte` / `FAIL  the committed suite snapshots differ from a fresh export:` (the SHA-256 line for `map_view.svg` changes), exit 1. Restored from the saved copy; re-run `PASS  regeneration reproduces every committed byte` / `checked=40`, exit 0 |

## Plot control snapshot set (2026-12-17)

The plots package registers controls the core and suite exporters cannot see, so their pictures live
in `snapshots/plots-svg/` and need their own gate (`tools/check_plots_snapshots.sh`).

| gate | injected | reported |
|---|---|---|
| `check_plots_snapshots.sh` | appended one byte to `snapshots/plots-svg/bar_chart.svg` | `[2/3] regenerate with the plots exporter and compare byte for byte` / `FAIL  the committed plot snapshots differ from a fresh export:` (the SHA-256 line for `bar_chart.svg` changes), exit 1. Re-run `PASS  regeneration reproduces every committed byte` / `checked=29`, exit 0 |

## Control five-element coverage (BLUE32 S2-01, 2026-12-03)

| gate | injected | reported |
|---|---|---|
| `check_control_five_element_coverage.sh` | removed `Gauge`'s `#[cfg(test)]` module, so no test module constructs the control | `controls with no test module that constructs them:` / `Gauge  (src/widget/chart_widgets/gauge.rs)`, then `FAIL: a control has fewer than 3 of the 5 behaviour elements`, exit 1. Restored: `✅ every control has at least 3 of the 5 behaviour elements`, exit 0 |

## Profile x behaviour matrix (BLUE32 S3-10 / F-08, 2026-12-04)

`tools/check_profile_behaviour_matrix.py` re-derives the registry-free name table from the enum,
the capability rows (this crate and the suite package) and the alias table, then compares it with
`canonical_name_for_kind` and with the generated `docs/plans/profile_behaviour_matrix.md`.

| gate | injected | reported |
|---|---|---|
| `check_profile_behaviour_matrix.sh` | deleted the `WidgetKind::ToggleButton => "toggle_button"` arm | `profile behaviour matrix: 1 finding(s)` / ``FAIL  `canonical_name_for_kind` has no arm for `ToggleButton` (want `toggle_button`)``, exit 1. Restored: `PASS 231 variants: 58 shipped by every profile class, 173 unstripped-only, all named and categorised`, exit 0 |
| `check_profile_behaviour_matrix.sh` | renamed the `Toolbox` arm's string from `tool_box` to `toolbox` | ``FAIL  `canonical_name_for_kind(Toolbox)` is `toolbox`, want `tool_box` `` — both spellings named, exit 1. Restored: PASS |

The second injection is the one that matters: the compiler cannot see a wrong `&'static str`, and
`toolbox` is a spelling the registry does not answer, so `theme::apply_active_theme` would have
skipped every `Toolbox` in a registry-less build with no diagnostic above `debug!`.

## Designer mode-consistency sweep (BLUE32 S4-01, 2026-12-04)

`tests/mode_consistency_test.rs::every_registered_control_agrees_between_the_two_modes` runs every
registered control through both modes: the loader must mount a live control of the registry's kind,
and the generator must anchor a node for it in both templates.

| target | injected | reported |
|---|---|---|
| the sweep | `emit_node` in `src/designer/generator.rs` returned an `__inject__` placeholder for `slider` before emitting it | `the two modes disagree for 1 control(s):` / `slider: the default template emitted no node (1 nodes, …, 0 unsupported, …)`, exit 1. Restored: `test result: ok. 9 passed`, exit 0 |

The dropped node is reported as a *missing anchor*, not as an `unsupported` gap, which is the point:
the sweep does not trust the generator's own report about what it emitted.

## rwui create artifacts compile (BLUE32 S4-04, 2026-12-04)

`tools/check_cli_create_output_compiles.sh` runs `cli_create_compiles_test`, which creates one
project per profile (`desktop/tablet/mobile/embedded/mini`) through the shipped `rwui` binary and
runs `cargo check --offline` in each, against the profile its manifest declares.

| gate | injected | reported |
|---|---|---|
| `check_cli_create_output_compiles.sh` | renamed the `app.init()` call in the generated `app.rs` template to `app.init_typo_for_injection()` | `desktop: the generated project does not compile:` / `error[E0599]: no method named `init_typo_for_injection` found for struct `App` in the current scope`, exit 1 (fails in 0.4 s because the shared target directory has the dependency graph warm). Restored: `test result: ok. 1 passed`, exit 0 |

The injected failure lands in the *generated* crate, not in this workspace, which is the point: a
text assertion on the template cannot see it.

## IME commit after input stops (BLUE32 S5-05, 2026-12-04)

`tests/ime_end_to_end_test.rs` pins that a composition never outlives a commit the control cannot
apply (the control was disabled, or the field flipped read-only, between the preedit and its commit).

| target | injected | reported |
|---|---|---|
| the three controls' `handle_event` IME guards | removed the "drop the composition when disabled/read-only" block from `LineEdit::handle_event` | `a_commit_into_a_disabled_line_edit_leaves_no_composition` … FAILED and `a_commit_into_a_read_only_line_edit_leaves_no_composition` … FAILED (`6 passed; 2 failed`). Restored: `8 passed`, exit 0 |

The two failures are the residue itself: without the guard, `composition()` still answered
`Some("にほん")` after a commit the field refused, so the underline survived text the value never
received. `CodeEditor` and `MarkdownEditor` carry the same guard and the same tests.

## Public-API mechanism words (BLUE32 S8-06, 2026-12-07)

`tools/check_public_api_mechanism_words.sh` scans the public-API declaration shapes in `src/`
(plus the `WidgetKind` variants) for `native`/`engine`, and requires every hit to be listed in
`tools/mechanism_words_allowlist.txt`. Both directions were injected without touching `src/`:

| gate | injected | reported |
|---|---|---|
| `check_public_api_mechanism_words.sh` | (1) removed the `src/widget/menu_toolbar/menu/menu_bar.rs::set_native` entry from the allowlist; (2) appended a stale `src/view/engine.rs::NoSuchPublicName` entry | (1) `[mechanism word: native]` on `pub fn set_native(..)` and `SUMMARY scanned=16138 findings=47 allowlisted=46 unallowlisted=1 stale=0 debt=12`, exit 1; (2) `stale allowlist entry at tools/mechanism_words_allowlist.txt:77: src/view/engine.rs::NoSuchPublicName ... remove it (the list may only shrink)` and `SUMMARY ... stale=1`, exit 1. Restored: `47 finding(s), 47 allowlisted, 0 unallowlisted`, exit 0 |

The stale direction matters as much as the missing one: an allowlist that only excuses would keep
the same entry passing after the name is fixed, which is exactly how a gate stops covering the code
it was written for.

## Error-message ratchet (BLUE32 S8-04, 2026-12-07)

`tools/check_error_messages_ratchet.sh` compares the report's findings to
`tools/error_messages_baseline.json`; it fails when the unactionable set grows and passes when it is
equal or smaller. Injected by removing one current finding from the baseline (no `src/` edit):

| gate | injected | reported |
|---|---|---|
| `check_error_messages_ratchet.sh` | deleted the `src/action/definition.rs: action JSON has no \`id\` string field` entry from the baseline | `current=271 baseline=270`, `NEW  src/action/definition.rs: action JSON has no \`id\` string field`, `FAIL the unactionable-message set grew: 1 new key(s), 0 grown count(s)`, exit 1. Restored baseline: `current=271 baseline=271`, exit 0 |

## Docs truthfulness (BLUE34 W25-46/W25-100/W25-106/W25-107/W25-108/W25-109, 2026-12-18)

`tools/check_docs_truthfulness.sh` cross-checks the plan/document counts against the tree
(`TODO`/`FUTURE` checklist totals, BLUE31 status, `control.md` control count and example,
plots/core counts in `widget_classification.md`, `codemap.md` and `WIDGET_GALLERY.md`, and
the FUTURE ITEM 7 `ime_macos` review note). Injected by editing a committed document and
restoring it in the same probe:

| gate | injected | reported |
|---|---|---|
| `check_docs_truthfulness.sh` | changed `docs/WIDGET_GALLERY.md` count phrase `covers 232 of the 241` to `covers 231 of the 241` | `FAIL docs/WIDGET_GALLERY.md missing tree-derived count phrase: covers 232 of the` / `docs truthfulness: FAILED (1 finding(s))`, exit 1. Restored: `docs truthfulness: PASS (TODO x=127 open=0, FUTURE x=7 open=5, controls=232, plots=29/24 kinds)` / `check_docs_truthfulness: OK`, exit 0 |
| `check_companion_hosts.sh` | in-memory mutation (`check_companion_hosts.py --inject`) removes `tree_table` from the `column_chooser` hosts list before comparing | `injection detected: src/widget/view_widgets/tree/tree_table.rs: TreeTable::attach_column_chooser(ColumnChooser) pairs {'column_chooser'} with host {'tree_table'}, but companion_hosts does not state the pair`; the wrapper runs the mutated check and exits 0 only when it finds the mutation |

## BLUE35 platform preflight regression fixtures

`tools/test_cross_gate_preflight.py` runs these injections in isolated temporary directories;
they check gate exit-status handling, not the underlying platform behavior.

The same fixture exercises `run_wayland_compositor_tests.sh` and
`run_wayland_clipboard_paste.sh`: absent live markers, zero tests and ignored-only results fail;
command failures and timeouts remain nonzero.

| gate | injected | asserted |
|---|---|---|
| `check_linux_gtk_check.sh` | fake `pkg-config` returns 1, 42, or 124 | respectively host-limited exit 2, failure exit 1, and timeout exit 124; cargo is not invoked |
| `check_android_runtime.sh` | fake emulator AVD query returns 42 or 124 | failure exit 1 or timeout exit 124; runtime probe is not invoked |
| `check_android_runtime.sh` | fake adb returns invalid output, multiple devices, failure, or timeout | explicit failure or timeout; runtime probe is not invoked |
| `check_macos_canvas_lifecycle.sh` | fake cargo reports zero/ignored bitmap tests, omits a PASS marker, or reports Cocoa for the objc2 probe | gate exits 1 before reporting success |
| `check_platform_create_coverage.sh` | fake Python scanner returns 42 or 124 | failure exit 1 or timeout exit 124 |
| `check_platform_impl_matrix.sh` | fake Python scanner returns 42 or 124 | failure exit 1 or timeout exit 124 |

## Not yet injected (honest backlog)

None.
