// Build script for rust_widgets.
//
// Two jobs:
//   1. Declare the `full_widgets` cfg alias, which is the single source of truth
//      for "this profile has the complete widget set". See `main` for why.
//   2. Detect required system libraries at build time and print helpful
//      installation instructions if they are missing.
//
// Feature-specific system dependencies:
//   audio-output  → libasound2-dev (Linux), CoreAudio (macOS), WASAPI (Windows)
//   linux-gtk     → libgtk-3-dev (Linux, via the `gtk` crate behind `gtk-native`)
//   video-codecs  → libavcodec-dev, ... (Linux), brew ffmpeg (macOS), vcpkg (Windows)

fn main() {
    validate_device_profiles();
    validate_target_backend_feature_combinations();
    declare_cfg_aliases();
    check_system_dependencies();
}

fn validate_device_profiles() {
    let enabled_profiles = ["desktop", "tablet", "mobile", "mini", "embedded"]
        .into_iter()
        .filter(|profile| feature_enabled(profile))
        .collect::<Vec<_>>();

    if enabled_profiles.len() > 1 {
        panic!(
            "device profiles are mutually exclusive; enable at most one, got: {}",
            enabled_profiles.join(", ")
        );
    }
}

fn validate_target_backend_feature_combinations() {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "android" && feature_enabled("harmony") {
        panic!(
            "the harmony preview backend cannot be combined with Android targets; \
             build Android without the harmony feature"
        );
    }
}

/// Declares derived cfgs so gating conditions cannot drift apart.
///
/// **Seven** aliases answer genuinely different questions, and the distinctions
/// matter — `--no-default-features --features gpu` selects no device profile at
/// all, and `--no-default-features --features embedded` has no OS runtime, so no
/// single `not(...)` expression substitutes for another:
///
/// - `device_profile` — `desktop`, `tablet` or `mobile` is on. The question
///   "is this a device build?", answered without repeating the three-feature
///   `any(..)` at every site.
/// - `alloc_frugal` — `mini` is on. The build has no platform singleton and runs
///   on a tight allocation budget. Its complement (`not(feature = "mini")`) was
///   hand-written at ~1000 call sites.
/// - `widgets_unstripped` — neither `mini` nor `embedded`. The widget set was not
///   deliberately reduced. This is the exact meaning of the
///   `not(any(feature = "mini", feature = "embedded"))` conjunction that was
///   hand-written at 350+ call sites.
/// - `full_widgets` — a real device profile **and** unstripped. Adds the
///   requirement that the transport/API layer for a device exists, so modules
///   needing `capability`/`app`/`json`/`view` are only built here.
/// - `stripped_widgets` — `mini` or `embedded` is on. The complement of the
///   second for every build that selects a profile.
/// - `declarative_view` — `full_widgets` **and** the caller has not opted out
///   with `no-declarative-view`. This is the gate for `crate::view`.
/// - `embedded_surface` — `embedded` is on. Names the bare-surface profile, the
///   companion to `alloc_frugal` for the stripped case.
///
/// Two further aliases are declared (and emitted) here for the same reason, but
/// are gated by a *feature conjunction* rather than by the profile matrix. Three
/// more are *target* aliases rather than profile or feature ones:
///
/// - `designer_tooling` — `full_widgets` and the `designer` feature. See its own
///   note below for why it is not folded into `full_widgets`.
/// - `cjk_outline_face` — `fonts-cjk`, a single shard, or a `fonts-cjk-shard-*`
///   shard. See its own note below.
/// - `apple_uikit` — an Apple target that uses UIKit (`ios`, `tvos`, `visionos`,
///   including Mac Catalyst) but not `macos`. See its own note below for why
///   watchOS is excluded.
/// - `unix_desktop` — a Unix-family target with an X11/Wayland session: Linux and
///   the BSDs, but not Apple, Android, Redox, OpenHarmony or wasm. This is winit's
///   `free_unix`, named once so the X11/Wayland gates cannot drift.
/// - `wasm_browser` — `wasm32` and not WASI. A browser page and WASI disagree on
///   nearly every capability question (clock, filesystem, threads), and the
///   conjunction was hand-written at 37 sites inside `src/platform/wasm/`; a site
///   that lost its WASI half would silently compile the browser arm for WASI.
///
/// Before these aliases existed, `widget/mod.rs` used
/// `not(any(mini, embedded)) + any(desktop, tablet, mobile)` while several
/// `capability/*.rs` importers used only `not(mini)`. The two conditions are not
/// equivalent under `embedded`, so those imports resolved to missing modules and
/// the `embedded` profile failed to compile with 370 errors. Having one name per
/// question makes that class of mismatch unrepresentable.
///
/// The names exist so a module can state its gate by *intent* (BLUE15 rule #57).
/// Writing the same conjunction at 1000+ call sites is what guarantees drift.
///
/// A retired alias is worth one sentence of history: `desktop_surface`
/// (`desktop && !embedded`) used to decide which `WidgetKind` the top-level
/// `create_menu_bar`/`create_menu`/`create_tool_bar`/`create_status_bar` aliases
/// targeted. It was the wrong question — those variants are gated
/// `widgets_unstripped`, which is true on `tablet`/`mobile` where
/// `desktop_surface` is false — so the four `create_*` calls silently produced a
/// `Panel` on those two profiles. The alias is gone so that the narrower
/// predicate cannot be reached for again; the kinds are routed on
/// `widgets_unstripped` in `src/lib.rs`.
fn declare_cfg_aliases() {
    // `cargo:rustc-check-cfg` keeps `--check-cfg` quiet on recent toolchains.
    println!("cargo:rustc-check-cfg=cfg(device_profile)");
    println!("cargo:rustc-check-cfg=cfg(full_widgets)");
    println!("cargo:rustc-check-cfg=cfg(stripped_widgets)");
    println!("cargo:rustc-check-cfg=cfg(widgets_unstripped)");
    println!("cargo:rustc-check-cfg=cfg(alloc_frugal)");
    println!("cargo:rustc-check-cfg=cfg(embedded_surface)");
    println!("cargo:rustc-check-cfg=cfg(browser_clock)");
    println!("cargo:rustc-check-cfg=cfg(gtk_probe)");
    println!("cargo:rustc-check-cfg=cfg(declarative_view)");
    // The designer gate (BLUE19 D7-b-3). Declared here so a `cfg(designer_tooling)`
    // typo is a build error rather than a silently-false condition.
    println!("cargo:rustc-check-cfg=cfg(designer_tooling)");
    // The CJK outline-face gate. The single `fonts-cjk` face and the sharded `fonts-cjk-shard-*`
    // faces are the same kind of thing — an outline face that `VectorSource`/`outline` can draw —
    // so every site that gates on "is there a CJK outline face?" must accept either. Spelled once
    // here because the disjunction appears at 20+ sites and a hand-written copy would drift the
    // moment a shard is added (rule #47).
    println!("cargo:rustc-check-cfg=cfg(cjk_outline_face)");
    // The Apple UIKit family: iOS, tvOS, visionOS and Mac Catalyst share one UIKit backend
    // (`winit-uikit` uses the same `target_vendor = "apple" && !macos` gate). Before this alias
    // every site spelled `target_os = "ios"`, so tvOS and visionOS silently fell through to the
    // unknown-runtime stub even though `objc2-ui-kit` supports them. watchOS is deliberately
    // excluded: `objc2-ui-kit` compiles `UIWindow` out there, so selecting this backend would
    // produce a backend that cannot own the window it paints into.
    //
    // Mac Catalyst reports `target_os = "ios"` with `target_abi = "macabi"`, so it was already
    // covered by the spelling this alias replaces; it is named here because the gate is about the
    // toolkit, not the device family.
    println!("cargo:rustc-check-cfg=cfg(apple_uikit)");
    let target_vendor = std::env::var("CARGO_CFG_TARGET_VENDOR").unwrap_or_default();
    let target_family = std::env::var("CARGO_CFG_TARGET_FAMILY").unwrap_or_default();
    let target_arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let apple_uikit =
        target_vendor == "apple" && matches!(target_os.as_str(), "ios" | "tvos" | "visionos");
    if apple_uikit {
        println!("cargo:rustc-cfg=apple_uikit");
    }

    // `unix_desktop` — every Unix-family host that runs the X11/GTK or Wayland backend.
    //
    // winit calls this `free_unix` (`all(unix, not(apple), not(android), not(emscripten))`) and
    // uses it for X11 and Wayland. The previous spelling here was `target_os = "linux"`, which
    // silently excluded the BSDs even though `gtk`, `gdk` and `wayland-client` all support them
    // and winit ships there. Naming the predicate once keeps the module gates, the backend
    // selection and the `runtime_gui_mode_for` answer from drifting apart as families are added.
    //
    // Redox is excluded because it has its own Orbital backend; OpenHarmony is excluded because
    // it reports `target_os = "linux"` but has no X11/Wayland server; wasm is excluded because
    // `target_family = "unix"` is true for WASI but there is no desktop session.
    println!("cargo:rustc-check-cfg=cfg(unix_desktop)");
    let unix_desktop = target_family == "unix"
        && !target_arch.starts_with("wasm")
        && target_env != "ohos"
        && !matches!(
            target_os.as_str(),
            "macos" | "ios" | "tvos" | "visionos" | "watchos" | "android" | "redox"
        );
    if unix_desktop {
        println!("cargo:rustc-cfg=unix_desktop");
    }

    // `wasm_browser` — `wasm32` and not WASI: the build runs inside a browser page.
    //
    // This is the single spelling of `all(target_arch = "wasm32", not(target_os = "wasi"))`,
    // which appeared 37 times in `src/platform/wasm/` before the alias existed (rule #47). The
    // comparison is `== "wasm32"`, not `starts_with("wasm")`, because the predicate it replaces
    // names that exact arch: a `wasm64` target is not the browser build these arms describe.
    println!("cargo:rustc-check-cfg=cfg(wasm_browser)");
    let wasm_browser = target_arch == "wasm32" && target_os != "wasi";
    if wasm_browser {
        println!("cargo:rustc-cfg=wasm_browser");
    }

    let has_profile =
        ["desktop", "tablet", "mobile"].iter().any(|feature| feature_enabled(feature));
    let is_mini = feature_enabled("mini");
    let is_embedded = feature_enabled("embedded");
    let is_stripped = is_mini || is_embedded;
    let view_opted_out = feature_enabled("no-declarative-view");
    // `gtk_probe` — the gate the X11 GUI probes use: a non-mini build with the GTK backend. It
    // replaces the same three-term expression repeated in every probe file (DEMO-006). The
    // probes are desktop-only checks, so `full_widgets` would be the wrong alias: a `tablet`
    // build has the widget tree but no GTK session to stage them against.
    if unix_desktop && !is_mini && feature_enabled("gtk-native") {
        println!("cargo:rustc-cfg=gtk_probe");
    }

    if is_mini {
        println!("cargo:rustc-cfg=alloc_frugal");
    }
    // `std::time::Instant` and `SystemTime` are unimplemented on
    // `wasm32-unknown-unknown`: reading either aborts with "time not implemented on
    // this platform". `compat` therefore reads the browser's own monotonic clock on
    // that target, and this cfg names exactly that build. WASI has a real clock and
    // is deliberately excluded.
    if target_arch.starts_with("wasm") && target_os != "wasi" && feature_enabled("wasm") {
        println!("cargo:rustc-cfg=browser_clock");
    }
    if is_embedded {
        println!("cargo:rustc-cfg=embedded_surface");
    }
    if has_profile {
        println!("cargo:rustc-cfg=device_profile");
    }
    if !is_stripped {
        println!("cargo:rustc-cfg=widgets_unstripped");
    }
    if has_profile && !is_stripped {
        println!("cargo:rustc-cfg=full_widgets");
    }
    if is_stripped {
        println!("cargo:rustc-cfg=stripped_widgets");
    }
    // The declarative layer is on for a device build unless the caller opted out.
    // Both halves are required: a stripped profile has no widget tree to carry it,
    // and an explicit opt-out must be able to remove it from a device build.
    if has_profile && !is_stripped && !view_opted_out {
        println!("cargo:rustc-cfg=declarative_view");
    }

    // ── `designer_tooling` — the code generator and its artifact writer ──
    //
    // A separate alias rather than a bare `feature = "designer"` at every `cfg`,
    // because the condition is a **conjunction** and rule #47 forbids hand-writing
    // one at more than a couple of call sites. The conjunction is:
    //
    //   * a real device profile with an unstripped widget set (`full_widgets`),
    //     because generating needs `serde_json` to parse a project; and
    //   * the caller asked for it (`designer`, which `desktop` turns on by
    //     default — see the feature's own note in `Cargo.toml`).
    //
    // # Why this is not folded into `full_widgets`
    //
    // `full_widgets` answers "does this build have the widget tree and the
    // capability table?", which a shipping application needs. This answers "is this
    // build **also** a design tool?", which it does not: linking the generator and
    // `std::fs::write` into every `tablet`/`mobile` build would put a
    // development-time facility in a delivery artifact, and mode 2 exists partly to
    // keep delivery artifacts free of exactly that kind of weight.
    let designer_opted_in = feature_enabled("designer");
    if has_profile && !is_stripped && designer_opted_in {
        println!("cargo:rustc-cfg=designer_tooling");
    }

    // `cjk_outline_face` — the single vector CJK face *or* any of its shards. They are different
    // packagings of the same capability (a CJK outline a `VectorSource` can rasterise), so a gate
    // asking "can this build draw CJK from outlines?" must accept either. See `declare_cfg_aliases`'s
    // doc for why this is a named alias rather than a written-out `any(...)`.
    let cjk_outline = feature_enabled("fonts-cjk")
        || feature_enabled("fonts-cjk-shard-latin")
        || feature_enabled("fonts-cjk-shard-symbols")
        || feature_enabled("fonts-cjk-shard-kana")
        || feature_enabled("fonts-cjk-shard-fullwidth")
        || feature_enabled("fonts-cjk-shard-han");
    if cjk_outline {
        println!("cargo:rustc-cfg=cjk_outline_face");
    }

    // ── The build's own target triple, for the capability snapshot (BLUE26 B26.01) ──
    //
    // A designer's manifest must record *which* target its facts describe, and the
    // target triple is the build's own fact — the compiler already knows it and
    // `CARGO_CFG_TARGET_OS` alone cannot distinguish `x86_64-apple-darwin` from
    // `aarch64-apple-darwin`, or `armv7-unknown-linux-ohos` from `aarch64-unknown-linux-ohos`.
    //
    // It travels as a **cfg whose value is the triple** rather than as a `rustc-env` value, so a
    // build script output that Cargo decides not to re-run degrades to `"unknown"` (a described
    // state, and one the crate's own test refuses) instead of failing the compile of an unrelated
    // target with "environment variable not defined at compile time".
    //
    // The list below is the **one** declaration of the triples this crate is built for: it is the
    // checker's value set *and* the gate below. `target_facts::current_triple` reads the very same
    // strings, and `target_triple_captured` makes the two impossible to drift apart — an earlier
    // revision listed `aarch64-linux-ohos`, which is not a triple this crate ever emits (the real
    // OpenHarmony spelling is `aarch64-unknown-linux-ohos`, see `tools/check_harmony_cross.sh`), so
    // every HarmonyOS build silently reported `"unknown"` for a target it does build.
    const TARGET_TRIPLES: &[&str] = &[
        // Hosts the crate is developed and tested on.
        "aarch64-apple-darwin",
        "x86_64-apple-darwin",
        "x86_64-unknown-linux-gnu",
        "aarch64-unknown-linux-gnu",
        "x86_64-pc-windows-msvc",
        // iOS, both the device and its simulator.
        "aarch64-apple-ios",
        "aarch64-apple-ios-sim",
        // OpenHarmony: the primary triple plus both others the cross gate links.
        "aarch64-unknown-linux-ohos",
        "armv7-unknown-linux-ohos",
        "x86_64-unknown-linux-ohos",
        // Android, the two ABIs CI checks under every profile.
        "aarch64-linux-android",
        "x86_64-linux-android",
        // Browser wasm.
        "wasm32-unknown-unknown",
    ];
    let mut values = String::new();
    for (index, triple) in TARGET_TRIPLES.iter().enumerate() {
        if index > 0 {
            values.push_str(", ");
        }
        values.push('"');
        values.push_str(triple);
        values.push('"');
    }
    println!("cargo:rustc-check-cfg=cfg(target_triple, values({values}))");
    // Declared so `cfg!(target_triple_captured)` in `target_facts` is not an unexpected cfg.
    println!("cargo:rustc-check-cfg=cfg(target_triple_captured)");
    if let Ok(target) = std::env::var("TARGET") {
        // The compiler's own spelling is authoritative, so the value is emitted verbatim.
        println!("cargo:rustc-cfg=target_triple=\"{target}\"");
        // Captured only when the reader can name it back: `target_facts` matches the arms below
        // against this list, so this flag is true exactly when `current_triple()` is not
        // `"unknown"`. A triple added to one side and not the other fails
        // `the_captured_triple_agrees_with_the_reader` rather than degrading quietly.
        if TARGET_TRIPLES.contains(&target.as_str()) {
            println!("cargo:rustc-cfg=target_triple_captured");
        }
    }

    // Re-run when any of the inputs change; Cargo tracks feature changes itself,
    // but the explicit list documents the dependency and keeps `cargo build`
    // correct for out-of-tree invocations that set the env vars directly.
    //
    // `NO_DECLARATIVE_VIEW` must be here: this script turns it into an `rustc-cfg`,
    // so without the rerun directive toggling the feature on an already-built tree
    // would reuse the cached aliases and appear to have no effect.
    //
    // Rule: every feature read through `feature_enabled` **that becomes an
    // `rustc-cfg`** must be listed here. Cargo already tracks features for a normal
    // build, but an out-of-tree invocation that sets `CARGO_FEATURE_*` directly would
    // otherwise reuse a cached alias that describes the previous configuration.
    // `portable` was listed for years without existing in `[features]`; a name that
    // no build can set is a stale dependency, not documentation.
    for feature in [
        "desktop",
        "tablet",
        "mobile",
        "mini",
        "embedded",
        "no-declarative-view",
        // The positive spelling (see the feature's own note in `Cargo.toml`). It does not generate a
        // `rustc-cfg` on its own — `declarative_view` is resolved from the opt-out — but it is
        // listed because toggling it changes the *feature set* the resolution reads, and a stale
        // cached alias would then describe a configuration this build is not.
        "declarative-view",
        // `designer` is in this list for the same reason as `no-declarative-view`: it
        // becomes an `rustc-cfg`, so without the directive, toggling it on an
        // already-built tree would reuse the cached aliases and appear to do nothing.
        "designer",
        // `gtk-native` and `wasm` each become an `rustc-cfg` (`gtk_probe` and
        // `browser_clock`), so they belong here for the same reason: an out-of-tree build that
        // sets `CARGO_FEATURE_*` directly must not reuse the alias cached for the previous
        // feature set.
        "gtk-native",
        "wasm",
        // `cjk_outline` (the `cjk_outline_face` rustc-cfg) is derived from the single
        // face **or any shard**, so all six inputs belong here.
        "fonts-cjk",
        "fonts-cjk-shard-latin",
        "fonts-cjk-shard-symbols",
        "fonts-cjk-shard-kana",
        "fonts-cjk-shard-fullwidth",
        "fonts-cjk-shard-han",
    ] {
        println!(
            "cargo:rerun-if-env-changed=CARGO_FEATURE_{}",
            feature.to_uppercase().replace('-', "_")
        );
    }
}

fn feature_enabled(name: &str) -> bool {
    let env_name = format!("CARGO_FEATURE_{}", name.to_uppercase().replace('-', "_"));
    std::env::var(env_name).is_ok()
}

fn check_system_dependencies() {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    match target_os.as_str() {
        "linux" => check_linux(),
        "macos" => check_macos(),
        "windows" => check_windows(),
        _ => {}
    }
    // Not part of the match above: the XComponent bridge is a *feature*, not a target, and it
    // can be enabled on any host. On an OpenHarmony target it links the SDK; on any other
    // host it compiles but stays inert, and the check warns there (see `check_xcomponent`).
    // Checking it here means the message appears whichever target is being built.
    check_xcomponent();
    // Unconditional on an OpenHarmony target: the harmony backend is selected by `target_env`,
    // not by a feature, and its pasteboard bodies call into the SDK.
    check_ohos_pasteboard();
    // Same rule for the display manager: `Platform::displays` is compiled on every OpenHarmony
    // target and calls into `libnative_display_manager`.
    check_ohos_display_manager();
}

fn check_linux() {
    if feature_enabled("audio-output") {
        check_pkg("alsa", "libasound2-dev", "sudo apt-get install -y libasound2-dev");
    }
    if feature_enabled("linux-gtk") {
        check_pkg("gtk+-3.0", "libgtk-3-dev", "sudo apt-get install -y libgtk-3-dev");
    }
    if feature_enabled("video-codecs") {
        check_ffmpeg();
    }
}

fn check_macos() {
    if feature_enabled("video-codecs") {
        check_ffmpeg();
    }
}

fn check_windows() {
    if feature_enabled("video-codecs") {
        warn("'video-codecs' feature requires FFmpeg. Install: vcpkg install ffmpeg");
    }
}

/// Emits the link directive for the ArkUI XComponent bridge, and warns when it cannot work.
///
/// # Why this is a build script concern and not a `#[link]` attribute
///
/// The library lives in the OpenHarmony SDK's sysroot, at a path only the environment knows.
/// `cargo-ohos` computes the sysroot and passes `-L` for it; a `#[link(name = "ace_ndk")]`
/// attribute would additionally require naming the library the same way on every SDK layout.
/// Emitting `cargo:rustc-link-lib` from here keeps the name in one place and lets the preflight
/// below explain a failure before the linker does — a link error alone reads as "undefined
/// symbol: OH_NativeXComponent_*", which does not tell a reader that the SDK is missing.
///
/// # The honest half
///
/// On a host build (`x86_64-unknown-linux-gnu`, not `*-ohos`) the link directives are
/// **not** emitted at all: the emission below is gated on `target_env == "ohos"`.
/// The bridge therefore compiles on the host (the FFI declarations it calls are
/// themselves `#[cfg(target_env = "ohos")]`) and links cleanly — it is simply
/// inert, because there is no `libace_ndk` to attach an accessibility provider
/// from. The warning makes that explicit up front so a host build does not look
/// like a working bridge.
fn check_xcomponent() {
    if !feature_enabled("xcomponent") {
        return;
    }
    // `OHOS_SDK_NATIVE` is read below and turns into `rustc-link-search` /
    // `rustc-link-arg` directives. Without this directive, changing the SDK
    // path on an already-built tree would reuse the cached build-script output
    // and link against the stale directory — the same hazard the feature list
    // in `declare_cfg_aliases` documents for its cfgs.
    println!("cargo:rerun-if-env-changed=OHOS_SDK_NATIVE");
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();

    // The link directives are emitted **only for an OpenHarmony target**.
    //
    // # Why the emission is gated and not just warned about
    //
    // `-lace_ndk.z` names a library that exists only in the OpenHarmony sysroot. Emitting it
    // for a host build asked the host linker for a library that is not there, so *every*
    // `cargo test` on a developer machine failed to link — which meant nothing in
    // `src/platform/harmony/` could be unit-tested anywhere, including CI. The module's own
    // tests are how a defect in the bridge's non-FFI half (the name store, the event-type
    // constants, the "no provider ⇒ nothing posted" rule) gets caught, so an untestable
    // module is the expensive outcome and a warning is the cheap one.
    //
    // `harmony xcomponent` remains a valid **host** configuration: the code still compiles,
    // because the declarations it calls are themselves `#[cfg(target_env = "ohos")]`. What
    // changes is that the host build no longer tries to link a device library it does not
    // have. The warning below still says the bridge is inert there.
    if target_env != "ohos" {
        warn(&format!(
            "'xcomponent' is enabled for target_os='{target_os}' target_env='{target_env}', which is \
             not an OpenHarmony target. The bridge compiles but is inert here: it will not link \
             the SDK's libace_ndk, so no accessibility provider is attached and no key, touch or \
             mouse callback can fire. Build for a '*-unknown-linux-ohos' target to use it."
        ));
        return;
    }

    // The library is `libace_ndk.z.so`, so the link name is `ace_ndk.z` and not `ace_ndk` —
    // the `.z` is part of the soname the SDK ships (`OHOS` uses it for the zh-CN build variant,
    // and it is present in every SDK layout). Getting this wrong compiles fine and then fails
    // with `unable to find library -lace_ndk`, which names a library that does not exist rather
    // than the one that does.
    println!("cargo:rustc-link-lib=ace_ndk.z");
    // The SDK's own sysroot is where the `.so` lives, and `cargo-ohos` sets `--sysroot` for the
    // compiler but does not add the arch-specific library directory to the linker's search
    // path. Adding it here is what makes the bridge linkable rather than merely compilable.
    let _ = ohos_sysroot_lib_dir("xcomponent");
}

/// Emits the linker search path for the OpenHarmony sysroot's library directory, once per build.
///
/// # Why one helper for both consumers
///
/// Two independent pieces of this crate link libraries from that directory: the ArkUI bridge
/// (`libace_ndk`) and the system pasteboard (`libpasteboard`, `libudmf`). The arch-to-directory
/// table is the half that is easy to get wrong — `aarch64` maps to `aarch64-linux-ohos`, not to
/// the target triple — so it exists here once rather than in two callers that would drift.
///
/// The directives are emitted once even when both consumers are active: a duplicate
/// `rustc-link-search` is noise, and a duplicate `-Wl,-rpath-link` invites a reader to wonder
/// whether two different paths are involved.
fn ohos_sysroot_lib_dir(consumer: &str) -> Option<String> {
    use std::sync::atomic::{AtomicBool, Ordering};
    static EMITTED: AtomicBool = AtomicBool::new(false);

    let native = match std::env::var("OHOS_SDK_NATIVE") {
        Ok(native) => native,
        Err(_) => {
            warn(&format!(
                "'{consumer}' is enabled for an OpenHarmony target but OHOS_SDK_NATIVE is not set."
            ));
            return None;
        }
    };
    let target = std::env::var("TARGET").unwrap_or_default();
    let arch_dir = match target.split('-').next().unwrap_or_default() {
        "aarch64" => "aarch64-linux-ohos",
        "armv7" | "arm" => "arm-linux-ohos",
        "x86_64" => "x86_64-linux-ohos",
        other => {
            warn(&format!(
                "'{consumer}' is enabled for target '{target}', whose OHOS library directory \
                 this build script does not know; expected one of aarch64/armv7/x86_64. \
                 Link will fail unless the SDK's lib directory is passed with -L."
            ));
            let _ = other;
            return None;
        }
    };
    let lib_dir = format!("{native}/sysroot/usr/lib/{arch_dir}");
    if !std::path::Path::new(&lib_dir).is_dir() {
        warn(&format!(
            "'{consumer}': expected the OpenHarmony libraries at '{lib_dir}', which does not \
             exist. Check that OHOS_SDK_NATIVE points at the SDK's 'native' directory."
        ));
        return None;
    }
    if !EMITTED.swap(true, Ordering::SeqCst) {
        println!("cargo:rustc-link-search=native={lib_dir}");
        // Rust needs to find the shared object at link time; the device supplies it at run
        // time from its own system libraries.
        println!("cargo:rustc-link-arg=-Wl,-rpath-link,{lib_dir}");
    }
    Some(lib_dir)
}

/// Emits the link directives for the OpenHarmony system pasteboard.
///
/// # Why this is unconditional on an OpenHarmony target
///
/// The harmony backend is compiled for every `*-unknown-linux-ohos` target (not behind a feature
/// switch — `target_env == "ohos"` is what selects it), and its clipboard bodies call
/// `OH_Pasteboard_*` / `OH_Udmf*` from `libpasteboard.so` and `libudmf.so`. Emitting the
/// directives from the build script rather than a `#[link]` attribute keeps the library names in
/// one place and works whatever layout the SDK uses, exactly as the ArkUI bridge does.
///
/// On a host build nothing is emitted, and nothing needs to be: the module's declarations are
/// `#[cfg(target_env = "ohos")]`, so a host compiles the inert stand-in instead.
fn check_ohos_pasteboard() {
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_env != "ohos" {
        return;
    }
    println!("cargo:rerun-if-env-changed=OHOS_SDK_NATIVE");
    if ohos_sysroot_lib_dir("pasteboard").is_none() {
        return;
    }
    // The sonames the SDK ships are `libpasteboard.so` and `libudmf.so`, so the link names are
    // `pasteboard` and `udmf` — no `.z` variant here, unlike `libace_ndk.z.so`.
    println!("cargo:rustc-link-lib=pasteboard");
    println!("cargo:rustc-link-lib=udmf");
}

/// Emits the link directive for the OpenHarmony display manager.
///
/// `Platform::displays` / `display_of_window` / `display_generation` call
/// `OH_NativeDisplayManager_*` from `libnative_display_manager.so`. The library is present in
/// every API level this crate targets (14+), and the sysroot helper supplies the arch-specific
/// search path. On a host build nothing is emitted: the module's FFI is gated on
/// `target_env == "ohos"` and the stand-in answers the honest absence.
fn check_ohos_display_manager() {
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_env != "ohos" {
        return;
    }
    println!("cargo:rerun-if-env-changed=OHOS_SDK_NATIVE");
    if ohos_sysroot_lib_dir("display manager").is_none() {
        return;
    }
    println!("cargo:rustc-link-lib=native_display_manager");
}

fn check_pkg(name: &str, dev_pkg: &str, install_cmd: &str) {
    let ok = std::process::Command::new("pkg-config")
        .args(["--exists", name])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);

    // Keep successful dependency probes silent; Cargo warnings are for actionable missing
    // dependencies only. Written as a single guarded branch rather than an empty `if` arm.
    if !ok {
        warn(&format!("Missing system library: {name} ({dev_pkg})"));
        warn(&format!("  Install: {install_cmd}"));
    }
}

fn check_ffmpeg() {
    let mut libs = vec![
        "libavcodec",
        "libavformat",
        "libavutil",
        "libavfilter",
        "libavdevice",
        "libswscale",
        "libswresample",
        "libpostproc",
    ];
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        // Homebrew's FFmpeg formula does not ship libpostproc; ffmpeg-next's
        // video path does not require it.
        libs.retain(|lib| *lib != "libpostproc");
    }
    let mut all_ok = true;
    for lib in &libs {
        let ok = std::process::Command::new("pkg-config")
            .args(["--exists", lib])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        // Successful probes stay silent; a missing library is reported below with an
        // actionable installation command.
        if !ok {
            println!("cargo:warning=  ❌ Missing: {lib}");
            all_ok = false;
        }
    }
    if !all_ok {
        warn("Missing FFmpeg development libraries. Install all:");
        warn("  sudo apt-get install -y libavcodec-dev libavformat-dev \\");
        warn("    libavutil-dev libavfilter-dev libavdevice-dev \\");
        warn("    libswscale-dev libswresample-dev libpostproc-dev");
    }
}

fn warn(msg: &str) {
    println!("cargo:warning={msg}");
}
