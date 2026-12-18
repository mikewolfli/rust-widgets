// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

// Hand-maintained const arrays for widget properties.
//
// This header used to claim the file was auto-generated from `properties.rs` with a
// "DO NOT EDIT DIRECTLY" instruction, but no generator exists in `tools/` or
// `scripts/` that writes `.in.rs` files. The only script that touches them
// (`generate_control_route_matrix.py`) *reads* the `create_widgets_*.in.rs` set to
// emit a report, which is a different family. Edit these directly.

macro_rules! impl_properties_base {
    () => {
        pub(crate) const BUTTON_PROPERTIES: &[PropertySchema] = &[
            PropertySchema::new("text", PropertyValueKind::String, true, true),
            PropertySchema::new("pressed", PropertyValueKind::Bool, true, true),
            PropertySchema::new("default", PropertyValueKind::Bool, true, true),
            PropertySchema::new("icon_source", PropertyValueKind::IconSpec, true, true),
            PropertySchema::new("icon_size", PropertyValueKind::UInt, true, true),
            // Which of the four slots the icon occupies. A geometry input like `icon_size`, not a
            // paint switch: the draw path and the intrinsic size both read it (WC6-05).
            PropertySchema::enumerated(
                "icon_position",
                true,
                true,
                &["leading", "trailing", "top", "bottom"],
            ),
            // The icon's own colour channel; `null` means "follow the label ink".
            PropertySchema::new("icon_tint", PropertyValueKind::Color, true, true),
            // The shortcut reads as its canonical text and writes as the same spelling; an
            // unset shortcut is `null`.
            PropertySchema::new("shortcut", PropertyValueKind::String, true, true),
            PropertySchema::new("auto_default", PropertyValueKind::Bool, true, true),
            PropertySchema::new("auto_exclusive", PropertyValueKind::Bool, true, true),
            PropertySchema::new("flat", PropertyValueKind::Bool, true, true),
            PropertySchema::enumerated("elide", true, true, &["none", "left", "middle", "right"]),
            PropertySchema::new("drag_enabled", PropertyValueKind::Bool, true, true),
            PropertySchema::new("accepts_drops", PropertyValueKind::Bool, true, true),
            // Held-press repetition: off by default (one press, one activation).
            PropertySchema::new("auto_repeat", PropertyValueKind::Bool, true, true),
            PropertySchema::new("auto_repeat_delay", PropertyValueKind::UInt, true, true),
            PropertySchema::new("auto_repeat_interval", PropertyValueKind::UInt, true, true),
            PropertySchema::new("menu_open", PropertyValueKind::Bool, true, true),
            PropertySchema::new("menu_item_count", PropertyValueKind::UInt, true, false),
            PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
            PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
            PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
            PropertySchema::new("geometry", PropertyValueKind::String, false, false),
            PropertySchema::new("popup_delay_ms", PropertyValueKind::UInt, true, true),
        ];

        pub(crate) const LABEL_PROPERTIES: &[PropertySchema] = &[
            PropertySchema::new("text", PropertyValueKind::String, true, true),
            PropertySchema::enumerated(
                "alignment",
                true,
                true,
                &["left", "centre", "right", "top", "bottom"],
            ),
            PropertySchema::new("word_wrap", PropertyValueKind::Bool, true, true),
            PropertySchema::enumerated("elide", true, true, &["none", "left", "middle", "right"]),
            PropertySchema::new("margin", PropertyValueKind::UInt, true, true),
            PropertySchema::new("scaled_contents", PropertyValueKind::Bool, true, true),
            // Inline links and rich text: opt-in, so plain labels keep their exact pixels.
            PropertySchema::new("indent", PropertyValueKind::UInt, true, true),
            PropertySchema::enumerated("text_format", true, true, &["plain", "rich"]),
            PropertySchema::new("open_external_links", PropertyValueKind::Bool, true, true),
            PropertySchema::new("link_count", PropertyValueKind::UInt, true, false),
            // R-23: the mnemonic is a one-character string; an empty write clears it. A
            // `CapabilityValue` has no character variant, and the string spelling is what a
            // document can carry without a second token table.
            PropertySchema::new("mnemonic", PropertyValueKind::String, true, true),
            // R-23: a buddy is an `ObjectId` (`u64`). The integer kind carries it; `null`
            // clears the binding. There is no widget-reference value variant, so the id stays
            // an opaque number rather than pretending to be a property path.
            PropertySchema::new("buddy", PropertyValueKind::UInt, true, true),
            // `pixmap` is intentionally absent: `Label::pixmap` returns an `Image`, and an
            // `Image` has no path or other scalar identity, so no `CapabilityValue` can read
            // it back. `set_pixmap` remains a programmatic setter rather than a property that
            // would have to lie about its value.
            PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
            PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
            PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
            PropertySchema::new("geometry", PropertyValueKind::String, false, false),
        ];

        pub(crate) const CHECK_BOX_PROPERTIES: &[PropertySchema] = &[
            PropertySchema::new("text", PropertyValueKind::String, true, true),
            // Whether a long caption wraps instead of being elided. The state is consumed by both
            // the painter and the hit area, so it is a real geometry input, not a paint switch
            // (WC6-04).
            PropertySchema::new("word_wrap", PropertyValueKind::Bool, true, true),
            // The tokens are the **reader's** vocabulary, not the writer's.
            //
            // This published `off` / `indeterminate` / `on` while `check_state_to_str` returns
            // `unchecked` / `partially_checked` / `checked`. The writer accepts both sets (it
            // parses the aliases deliberately), which is why the write-direction gate stayed
            // green on a genuinely mismatched pair. A consumer that builds a combo box from
            // this list — the designer's first requirement — would offer six values that
            // `get` never reports, and none of them would match the control's current state.
            // `readable_enum_properties_return_a_published_token` is the gate that keeps this
            // list honest in the direction that matters.
            PropertySchema::enumerated(
                "state",
                true,
                true,
                &["unchecked", "partially_checked", "checked"],
            ),
            PropertySchema::new("checked", PropertyValueKind::Bool, true, true),
            PropertySchema::new("tristate_enabled", PropertyValueKind::Bool, true, true),
            PropertySchema::new("auto_exclusive", PropertyValueKind::Bool, true, true),
            PropertySchema::new("auto_repeat", PropertyValueKind::Bool, true, true),
            PropertySchema::new("auto_repeat_delay", PropertyValueKind::UInt, true, true),
            PropertySchema::new("auto_repeat_interval", PropertyValueKind::UInt, true, true),
            PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
            PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
            PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
            PropertySchema::new("geometry", PropertyValueKind::String, false, false),
        ];

        pub(crate) const RADIO_BUTTON_PROPERTIES: &[PropertySchema] = &[
            PropertySchema::new("text", PropertyValueKind::String, true, true),
            // Same state, same consumers as `CHECK_BOX_PROPERTIES::word_wrap` (WC6-04).
            PropertySchema::new("word_wrap", PropertyValueKind::Bool, true, true),
            PropertySchema::new("checked", PropertyValueKind::Bool, true, true),
            PropertySchema::new("group_id", PropertyValueKind::String, true, true),
            PropertySchema::new("auto_exclusive", PropertyValueKind::Bool, true, true),
            PropertySchema::new("auto_repeat", PropertyValueKind::Bool, true, true),
            PropertySchema::new("auto_repeat_delay", PropertyValueKind::UInt, true, true),
            PropertySchema::new("auto_repeat_interval", PropertyValueKind::UInt, true, true),
            PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
            PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
            PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
            PropertySchema::new("geometry", PropertyValueKind::String, false, false),
        ];

        #[cfg(not(alloc_frugal))]
        pub(crate) const TOGGLE_BUTTON_PROPERTIES: &[PropertySchema] = &[
            PropertySchema::new("text", PropertyValueKind::String, true, true),
            PropertySchema::new("checked", PropertyValueKind::Bool, true, true),
            PropertySchema::new("auto_exclusive", PropertyValueKind::Bool, true, true),
            PropertySchema::new("auto_raise", PropertyValueKind::Bool, true, true),
            PropertySchema::new("group_id", PropertyValueKind::String, true, true),
            PropertySchema::new("auto_repeat", PropertyValueKind::Bool, true, true),
            PropertySchema::new("auto_repeat_delay", PropertyValueKind::UInt, true, true),
            PropertySchema::new("auto_repeat_interval", PropertyValueKind::UInt, true, true),
            PropertySchema::new("icon_source", PropertyValueKind::IconSpec, true, true),
            PropertySchema::enumerated(
                "arrow_type",
                true,
                true,
                &["none", "down", "up", "left", "right"],
            ),
            PropertySchema::enumerated(
                "popup_mode",
                true,
                true,
                &["instant", "menu_button", "delayed"],
            ),
            PropertySchema::new("menu_open", PropertyValueKind::Bool, true, true),
            PropertySchema::new("menu_item_count", PropertyValueKind::UInt, true, false),
            // Read-only, and the tokens are the reader's three.
            //
            // `ToggleButton::state()` is **derived** — `disabled` from `enabled`, and
            // `checked`/`normal` from `checked` — so there is no independent state for a writer
            // to set. Declaring it writable (as an earlier revision of this table did) promises
            // a `set` that the control cannot honour, and the write-direction gate rejects the
            // contradiction immediately. Callers change the state through `enabled` and
            // `checked`, which are the two properties it is computed from.
            //
            // The tokens are `normal`/`hover`/`pressed`/`checked`/`disabled` because that is what
            // `get` returns; this row previously published `normal`/`checked`/`disabled` while the
            // reader could also produce `hover` and `pressed` — the two momentary states a pointer
            // drives, which a `state()` read reaches as soon as the control is hovered or held.
            //
            // `state` stays read-only: it is derived from `enabled`, `checked` and the base's
            // hover/press flags, none of which is a `state` write.
            PropertySchema::enumerated(
                "state",
                true,
                false,
                &["normal", "hover", "pressed", "checked", "disabled"],
            ),
            PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
            PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
            PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
            PropertySchema::new("geometry", PropertyValueKind::String, false, false),
            PropertySchema::new("popup_delay_ms", PropertyValueKind::UInt, true, true),
        ];

        pub(crate) const LINE_PROPERTIES: &[PropertySchema] = &[
            PropertySchema::enumerated("orientation", true, true, &["horizontal", "vertical"]),
            PropertySchema::new("thickness", PropertyValueKind::UInt, true, true),
            // D2-009: the same three-state relief vocabulary `DIVIDER_PROPERTIES` publishes — one
            // set of tokens, and now one publishable surface for both separators.
            PropertySchema::enumerated("line_style", true, true, &["plain", "sunken", "raised"]),
            // The effective line colour: the explicit override when one is set, otherwise the
            // theme/style border colour the painter uses. A `Null` write clears the override.
            PropertySchema::new("color", PropertyValueKind::Color, true, true),
            PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
            PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
            PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
            PropertySchema::new("geometry", PropertyValueKind::String, false, false),
        ];
    };
}
