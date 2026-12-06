// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! B32-S7-10: the same control, rendered and announced under two locales.
//!
//! One `CheckBox` is mounted twice — once under English (`en`) and once under Simplified
//! Chinese (`zh-cn`) — and the test proves that its announced name, its published text and its
//! painted output all follow the active catalogue. The control's label is resolved through
//! [`rust_widgets::translate_key`], the runtime form of the crate's `tr!` lookup, so the string
//! is the catalogue's, not a constant written in this file.
//!
//! # Real public i18n API used
//!
//! * [`rust_widgets::i18n::init`] builds the embedded English catalogue.
//! * [`rust_widgets::i18n::get_manager`] hands over the one global [`I18nManager`], whose public
//!   `load_translations` installs the shipped `language/zh-cn.json` beside the embedded English.
//! * [`rust_widgets::i18n::set_language`] / [`rust_widgets::i18n::current_language`] switch and read
//!   the process-wide active locale.
//! * [`rust_widgets::translate_key`] resolves a key against that locale.
//! * [`rust_widgets::platform::accessibility::A11yState::from_widget`] derives what a screen
//!   reader would hear; the control's own `Widget::accessible_name` is what fills its `label`.
//!
//! The catalogue key is `widget.check_box.label` — the built-in per-control label the
//! `accessible_name` fallback already reads (see `widget/widget_trait.rs`), so this test exercises
//! the production path rather than a test-only gloss.
//!
//! # Boundaries (documented, not fabricated)
//!
//! * **No public i18n test guard.** The crate's own `global_i18n_test_lock` is `#[cfg(test)]
//!   pub(crate)` in `src/i18n/global.rs`, so an integration test cannot reach it. This file holds
//!   the crate's public `theme_test_guard` (rendering reads the process-wide theme) and contains
//!   exactly **one** test, so there is no second test in this binary for the global locale to race
//!   against.
//! * **Stored text, not live retranslation.** A switch reaches the catalogue for subsequent
//!   lookups but does not re-resolve text a control already stored, because no built-in control
//!   registers a retranslator (documented in `src/i18n/global.rs`). The honest public contract is
//!   therefore "build the control under the locale it should show", which is what each probe does.
//! * **Glyph coverage is the build's, not the test's.** The painting assertions compare the whole
//!   SVG and the whole frame, not a CJK ink count: whether the active face covers Han depends on
//!   the build's font features. The strings still differ, and the layout/label ink follows them.
//! * **No public catalogue removal.** `I18nManager` has no public "unload" call, so the injected
//!   `zh-cn` catalogue stays loaded (inactive) after the test; only the active locale is restored.
//!
//! `#![cfg(full_widgets)]`: the headless mount/paint harness and the unstripped catalogue label
//! fallback exist only on a real device profile.

#![cfg(full_widgets)]

mod uat_headless;

use rust_widgets::core::Rect;
use rust_widgets::platform::accessibility::A11yState;
use rust_widgets::widget::runtime::{with_widget, with_widget_mut};
use rust_widgets::widget::svg::render_widget_to_svg;
use rust_widgets::widget::CheckBox;

use uat_headless::HeadlessScene;

/// The catalogue key whose value is the check box's own name in the active language.
const LABEL_KEY: &str = "widget.check_box.label";
/// The geometry every probe mounts and paints at: wide enough that the label is never elided.
const CONTROL: Rect = Rect { x: 16, y: 16, width: 320, height: 48 };
/// The headless window is the control plus a 16 px margin on every side.
const WINDOW_WIDTH: u32 = 352;
const WINDOW_HEIGHT: u32 = 80;

/// What one locale produces for the identical control.
struct Probe {
    /// The accessible name a screen reader announces.
    announced: String,
    /// The text the control publishes through the capability contract.
    text: String,
    /// The vector painting of the control.
    svg: String,
    /// The rasterised window frame the control is part of.
    frame: Vec<u8>,
}

/// Mounts a fresh check box whose label is resolved from the active catalogue, then measures it.
fn probe() -> Probe {
    let mut scene = HeadlessScene::open("i18n dual language", WINDOW_WIDTH, WINDOW_HEIGHT);
    let mut control = CheckBox::new(CONTROL);
    control.set_text(rust_widgets::translate_key(LABEL_KEY));
    let id = scene.mount(control);

    let announced = with_widget(id, |widget| A11yState::from_widget(widget).label)
        .expect("the mounted check box must be reachable through the runtime");
    let text = scene.text_of(id);
    let svg = with_widget_mut(id, |widget| {
        let drawable = widget.as_draw_mut().expect("a check box paints itself");
        render_widget_to_svg(drawable, CONTROL)
    })
    .expect("the mounted check box must be reachable for painting");
    let frame = scene.frame();
    scene.close();

    Probe { announced, text, svg, frame }
}

/// Puts the process-wide active locale back when the test ends, even if it panics.
struct LocaleRestore(Option<String>);

impl Drop for LocaleRestore {
    fn drop(&mut self) {
        if let Some(language) = self.0.as_deref() {
            rust_widgets::i18n::set_language(language);
        }
    }
}

#[test]
fn the_same_check_box_announces_and_paints_in_two_locales() {
    // The crate has no public i18n guard; this public theme guard serialises the paint path, and
    // this binary holds a single test so the process-global locale cannot be raced.
    let _theme = rust_widgets::theme::theme_test_guard();

    // `init` builds the embedded English catalogue; the shipped Simplified Chinese catalogue is
    // then installed beside it through the manager's public loader.
    rust_widgets::i18n::init();
    let _restore = LocaleRestore(rust_widgets::i18n::current_language());
    let zh_cn = concat!(env!("CARGO_MANIFEST_DIR"), "/language/zh-cn.json");
    {
        let mut guard = rust_widgets::i18n::get_manager();
        let manager = guard.as_mut().expect("init() installed the embedded manager");
        manager.load_translations(zh_cn).expect("the shipped zh-cn catalogue must load");
    }

    // Locale A: English.
    rust_widgets::i18n::set_language("en");
    let english = probe();

    // Locale B: Simplified Chinese. The switch must report that the language actually changed.
    assert!(
        rust_widgets::i18n::set_language("zh-cn"),
        "switching from en to zh-cn must change the active language"
    );
    let chinese = probe();

    // 1 & 2: the announced name and the published text are each locale's catalogue value.
    assert_eq!(english.announced, "CheckBox", "English announces the catalogue value");
    assert_eq!(chinese.announced, "复选框", "Chinese announces the catalogue value");
    assert_eq!(english.text, "CheckBox", "English publishes the catalogue value");
    assert_eq!(chinese.text, "复选框", "Chinese publishes the catalogue value");

    // 3: the two locales are genuinely different strings.
    assert_ne!(english.announced, chinese.announced, "the two locales must differ");

    // 4: the same control paints differently because its visible text differs.
    assert_ne!(english.svg, chinese.svg, "the vector painting must follow the language");
    assert_ne!(english.frame, chinese.frame, "the rasterised frame must follow the language");

    // The catalogue fallback itself, with no host-supplied text: a bare check box is announced
    // from the same key, so the production `accessible_name` path is proven too.
    rust_widgets::i18n::set_language("en");
    assert_eq!(
        A11yState::from_widget(&CheckBox::new(CONTROL)).label,
        "CheckBox",
        "an unlabelled check box is announced from the English catalogue"
    );
    rust_widgets::i18n::set_language("zh-cn");
    assert_eq!(
        A11yState::from_widget(&CheckBox::new(CONTROL)).label,
        "复选框",
        "an unlabelled check box is announced from the Chinese catalogue"
    );

    // 5: `_restore` drops here and puts the original locale back.
}
