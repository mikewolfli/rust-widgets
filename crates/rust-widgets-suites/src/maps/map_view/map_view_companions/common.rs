// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT
//!
//! Shared paint-role resolution for the map companion controls.

use rust_widgets::core::Color;

/// Resolves the surface, border and ink a companion control paints with.
pub(super) fn companion_palette(
    style: &rust_widgets::style::WidgetStyle,
    role: &str,
) -> (Color, Color, Color) {
    let theme = rust_widgets::style::resolved_theme_style_shared(role);
    let ink = style
        .text_color
        .or_else(|| theme.as_ref().and_then(|t| t.text_color))
        .unwrap_or(Color::rgb(45, 58, 74));
    let border = style
        .border_color
        .or_else(|| theme.as_ref().and_then(|t| t.border_color))
        .unwrap_or(Color::rgb(168, 184, 201));
    let surface = style
        .background_color
        .or_else(|| theme.as_ref().and_then(|t| t.background_color))
        .unwrap_or(Color::rgb(235, 243, 250));
    (surface, border, ink)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_widgets::core::Color;
    use rust_widgets::style::WidgetStyle;

    #[test]
    fn an_explicit_style_wins_over_the_role_theme() {
        let style = WidgetStyle {
            background_color: Some(Color::rgb(1, 2, 3)),
            border_color: Some(Color::rgb(4, 5, 6)),
            text_color: Some(Color::rgb(7, 8, 9)),
            ..WidgetStyle::default()
        };
        let (surface, border, ink) = companion_palette(&style, "map_zoom_control");
        assert_eq!(surface, Color::rgb(1, 2, 3));
        assert_eq!(border, Color::rgb(4, 5, 6));
        assert_eq!(ink, Color::rgb(7, 8, 9));
    }

    #[test]
    fn an_unstyled_companion_still_resolves_three_opaque_colors() {
        let (surface, border, ink) = companion_palette(&WidgetStyle::default(), "map_zoom_control");
        for color in [surface, border, ink] {
            assert_eq!(color.a, 255, "a companion paints an opaque fallback");
        }
    }
}
