// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! `WebView` is an alias for `WebEngineView`.

/// Re-export: `WebView` is the same control as [`crate::webview::web_engine::WebEngineView`].
pub use crate::webview::web_engine::WebEngineView as WebView;

#[cfg(test)]
mod tests {
    use super::*;
    use rust_widgets::core::Rect;
    use rust_widgets::widget::Widget;

    #[test]
    fn the_alias_builds_the_engine_control() {
        let view = WebView::new(Rect::new(0, 0, 320, 240));
        assert_eq!(view.capability_name(), Some("web_engine_view"));
        assert_eq!(view.geometry(), Rect::new(0, 0, 320, 240));
    }
}
