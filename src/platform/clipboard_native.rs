// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Native rich-clipboard bindings and the platform-independent CF_HTML codec.
//!
//! # About the file name
//!
//! This module used to be called `clipboard_stubs`, but it never contained stubs: the macOS
//! `NSPasteboard`, Windows `OpenClipboard`, Linux and WASM implementations are the production
//! bindings, and `cf_html` is the real byte-offset encoder/decoder. It was renamed to say what it
//! is (PLAT-13). The old forwarding alias was removed once a repository-wide search showed it had
//! no caller (P-302), so this name is now the only path to these bindings.

// The `cocoa` 0.24 bindings are deprecated in favour of `objc2`, and every deprecated item this
// module names is one of them. This is the production clipboard bridge for the **legacy** macOS
// backend, kept beside the objc2 one by design (see `docs/plans/platform_optional_backends.md`).
// Rewriting these calls against objc2 would duplicate that backend (principle #101), so the
// notices are silenced for this module only — never crate-wide.
#![allow(deprecated)]

/// The CF_HTML wire format used by the Windows clipboard's `HTML Format`.
///
/// Kept as a platform-independent module (gated to compile on Windows and under
/// `cfg(test)`) so the byte-offset codec can be unit-tested on a macOS host, where
/// the `windows` backend below never compiles. The codec itself touches no Win32 API.
#[cfg(any(target_os = "windows", test))]
pub(crate) mod cf_html {
    use crate::compat::{format, String, ToString, Vec};

    /// The literal HTML envelope CF_HTML wraps a fragment in.
    const PREFIX: &str = "<html><body>";
    const START_MARKER: &str = "<!--StartFragment-->";
    const END_MARKER: &str = "<!--EndFragment-->";
    const SUFFIX: &str = "</body></html>";

    /// Formats an HTML fragment into the Windows CF_HTML clipboard document.
    ///
    /// `StartFragment`/`EndFragment` are **byte** offsets from the start of the whole
    /// document into the fragment. They must therefore include the `<html><body>` prefix
    /// plus the start marker, not just the marker — counting only the marker made both
    /// offsets 12 bytes early, so a paste carried the marker's tail and truncated the
    /// body.
    pub(crate) fn format_cf_html(html: &str) -> Vec<u8> {
        let full_html = format!("{PREFIX}{START_MARKER}{html}{END_MARKER}{SUFFIX}");

        let start_fragment_offset = PREFIX.len() + START_MARKER.len();
        let end_fragment_offset = start_fragment_offset + html.len();

        // Build the header with a fixed-width placeholder, then substitute the real
        // offsets. Every offset is zero-padded to the same width, so the header length
        // is identical in both passes and the byte arithmetic stays exact.
        let placeholder = "0000000000";
        let header_template = format!(
            "Version:0.9\r\nStartHTML:{placeholder}\r\nEndHTML:{placeholder}\r\nStartFragment:{placeholder}\r\nEndFragment:{placeholder}\r\n"
        );

        let start_html = header_template.len();
        let end_html = start_html + full_html.len();
        let start_fragment = start_html + start_fragment_offset;
        let end_fragment = start_html + end_fragment_offset;

        format!(
            "Version:0.9\r\nStartHTML:{start_html:010}\r\nEndHTML:{end_html:010}\r\nStartFragment:{start_fragment:010}\r\nEndFragment:{end_fragment:010}\r\n{full_html}"
        )
        .into_bytes()
    }

    /// Extracts the HTML fragment from a CF_HTML document.
    ///
    /// Prefers the header's `StartFragment`/`EndFragment` offsets; when they are absent or
    /// invalid, falls back to scanning for the markers, and finally to the whole document.
    pub(crate) fn parse_cf_html(cf_html: &str) -> String {
        let mut start_fragment = 0usize;
        let mut end_fragment = 0usize;
        let mut end_html = None;
        let mut header_end = cf_html.len();
        let mut header_fields_end = 0usize;
        let mut line_start = 0;

        for line in cf_html.split_inclusive(['\r', '\n']) {
            if line_start >= header_end {
                break;
            }
            line_start += line.len();
            let line_ending_end = line_start
                + usize::from(
                    line.ends_with('\r') && cf_html.as_bytes().get(line_start) == Some(&b'\n'),
                );
            let line = line.trim_end_matches(['\r', '\n']);
            if [
                "Version:",
                "StartHTML:",
                "EndHTML:",
                "StartFragment:",
                "EndFragment:",
                "StartSelection:",
                "EndSelection:",
                "SourceURL:",
            ]
            .iter()
            .any(|field| line.starts_with(field))
            {
                header_fields_end = line_ending_end;
            }
            if let Some(val) = line.strip_prefix("StartHTML:") {
                if let Ok(start_html) = val.trim().parse::<usize>() {
                    if start_html >= line_start {
                        header_end = header_end.min(start_html);
                    }
                }
            } else if let Some(val) = line.strip_prefix("EndHTML:") {
                end_html = val.trim().parse::<usize>().ok();
            } else if let Some(val) = line.strip_prefix("StartFragment:") {
                start_fragment = val.trim().parse().unwrap_or(0);
                if start_fragment >= line_start {
                    header_end = header_end.min(start_fragment);
                }
            } else if let Some(val) = line.strip_prefix("EndFragment:") {
                end_fragment = val.trim().parse().unwrap_or(0);
            }
        }

        if start_fragment > 0
            && start_fragment >= header_end
            && start_fragment >= header_fields_end
            && end_fragment >= start_fragment
            && end_html.is_none_or(|end| end_fragment <= end)
        {
            if let Some(fragment) = cf_html.get(start_fragment..end_fragment) {
                return fragment.to_string();
            }
        }

        let start_tag = "<!--StartFragment-->";
        let end_tag = "<!--EndFragment-->";

        if let Some(start) = cf_html.find(start_tag) {
            let content_start = start + start_tag.len();
            if let Some(end) = cf_html[content_start..].find(end_tag) {
                return cf_html[content_start..content_start + end].to_string();
            }
        }
        cf_html.to_string()
    }

    pub(crate) fn parse_cf_html_bytes(bytes: &[u8]) -> Option<String> {
        let end = bytes.iter().position(|&byte| byte == 0).unwrap_or(bytes.len());
        let document = match core::str::from_utf8(&bytes[..end]) {
            Ok(document) => document,
            Err(error) => {
                log::warn!("[Windows clipboard] CF_HTML is not UTF-8: {error}");
                return None;
            }
        };
        Some(parse_cf_html(document))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn ascii_fragment_round_trips_without_marker_or_truncation() {
            let encoded = format_cf_html("<b>bold</b>");
            let doc = String::from_utf8(encoded).unwrap();
            assert_eq!(parse_cf_html(&doc), "<b>bold</b>");
            // The header's offsets must point exactly at the fragment, not 12 bytes early.
            let start = doc.find("<b>bold</b>").unwrap();
            for line in doc.lines() {
                if let Some(val) = line.strip_prefix("StartFragment:") {
                    assert_eq!(val.trim().parse::<usize>().unwrap(), start);
                }
            }
        }

        #[test]
        fn chinese_fragment_round_trips_with_byte_offsets() {
            let encoded = format_cf_html("中文内容");
            let doc = String::from_utf8(encoded).unwrap();
            assert_eq!(parse_cf_html(&doc), "中文内容");
        }

        #[test]
        fn empty_fragment_round_trips_as_empty() {
            let encoded = format_cf_html("");
            let doc = String::from_utf8(encoded).unwrap();
            assert_eq!(parse_cf_html(&doc), "");
        }

        #[test]
        fn empty_fragment_with_offsets_and_no_markers_is_empty() {
            let header = "Version:1.0\r\nStartFragment:0000000000\r\nEndFragment:0000000000\r\n";
            let offset = header.len() + "<html>".len();
            let doc = format!(
                "Version:1.0\r\nStartFragment:{offset:010}\r\nEndFragment:{offset:010}\r\n<html></html>"
            );
            assert_eq!(parse_cf_html(&doc), "");
        }

        #[test]
        fn empty_offset_range_takes_precedence_over_nonempty_markers() {
            let doc = String::from_utf8(format_cf_html("not selected")).unwrap();
            let start = doc.find("not selected").unwrap();
            let end = start + "not selected".len();
            let doc =
                doc.replace(&format!("EndFragment:{end:010}"), &format!("EndFragment:{start:010}"));
            assert_eq!(parse_cf_html(&doc), "");
        }

        #[test]
        fn invalid_empty_offsets_fall_back_to_markers() {
            let doc = String::from_utf8(format_cf_html("中文")).unwrap();
            let start = doc.find("中文").unwrap();
            let end = start + "中文".len();
            for invalid in [0, start + 1, doc.len() + 1] {
                let invalid_doc = doc
                    .replace(
                        &format!("StartFragment:{start:010}"),
                        &format!("StartFragment:{invalid:010}"),
                    )
                    .replace(
                        &format!("EndFragment:{end:010}"),
                        &format!("EndFragment:{invalid:010}"),
                    );
                assert_eq!(parse_cf_html(&invalid_doc), "中文");
            }
        }

        #[test]
        fn malformed_utf8_is_rejected_without_changing_byte_offsets() {
            let mut document = format_cf_html("<b>ok</b>");
            let html_start = document.windows(6).position(|bytes| bytes == b"<html>").unwrap();
            document[html_start + 1] = 0xff;
            assert_eq!(parse_cf_html_bytes(&document), None);
        }

        #[test]
        fn bytes_after_nul_do_not_affect_utf8_validation() {
            let mut document = format_cf_html("中文");
            assert_eq!(parse_cf_html_bytes(&document).as_deref(), Some("中文"));
            document.extend_from_slice(&[0, 0xff]);
            assert_eq!(parse_cf_html_bytes(&document).as_deref(), Some("中文"));
        }

        #[test]
        fn malformed_offsets_inside_utf8_fall_back_to_fragment_markers() {
            let doc = String::from_utf8(format_cf_html("中文")).unwrap();
            let start = doc.find("中文").unwrap();
            let end = start + "中文".len();
            let bad_start = doc.replace(
                &format!("StartFragment:{start:010}"),
                &format!("StartFragment:{:010}", start + 1),
            );
            let bad_end = doc.replace(
                &format!("EndFragment:{end:010}"),
                &format!("EndFragment:{:010}", end - 1),
            );
            assert_eq!(parse_cf_html(&bad_start), "中文");
            assert_eq!(parse_cf_html(&bad_end), "中文");
        }

        #[test]
        fn fragment_offsets_inside_the_header_fall_back_to_markers() {
            let doc = String::from_utf8(format_cf_html("<b>ok</b>")).unwrap();
            let start = doc.find("<b>ok</b>").unwrap();
            let end = start + "<b>ok</b>".len();
            for (bad_start, bad_end) in [(1, 2), (1, 1)] {
                let invalid_doc = doc
                    .replace(
                        &format!("StartFragment:{start:010}"),
                        &format!("StartFragment:{bad_start:010}"),
                    )
                    .replace(
                        &format!("EndFragment:{end:010}"),
                        &format!("EndFragment:{bad_end:010}"),
                    );
                assert_eq!(parse_cf_html(&invalid_doc), "<b>ok</b>");
            }
        }

        #[test]
        fn reversed_fragment_headers_cannot_select_their_own_contents() {
            let template = "Version:1.0\r\nStartHTML:-1\r\nEndFragment:0000000000\r\nStartFragment:0000000000\r\n<!--StartFragment-->ok<!--EndFragment-->";
            let start = template.find("StartFragment:").unwrap() + 1;
            let end = start + 1;
            let doc = template
                .replace("EndFragment:0000000000", &format!("EndFragment:{end:010}"))
                .replace("StartFragment:0000000000", &format!("StartFragment:{start:010}"));
            assert_eq!(parse_cf_html(&doc), "ok");
        }

        #[test]
        fn fragment_offsets_cannot_select_a_later_header_field() {
            let template = "Version:1.0\r\nStartHTML:-1\r\nEndFragment:0000000000\r\nStartFragment:0000000000\r\nSourceURL:secret\r\n<!--StartFragment-->ok<!--EndFragment-->";
            let start = template.find("secret").unwrap();
            let end = start + 1;
            let doc = template
                .replace("EndFragment:0000000000", &format!("EndFragment:{end:010}"))
                .replace("StartFragment:0000000000", &format!("StartFragment:{start:010}"));
            assert_eq!(parse_cf_html(&doc), "ok");

            let start = template.find(">ok<").unwrap() + 1;
            let end = start + 2;
            let doc = template
                .replace("EndFragment:0000000000", &format!("EndFragment:{end:010}"))
                .replace("StartFragment:0000000000", &format!("StartFragment:{start:010}"));
            assert_eq!(parse_cf_html(&doc), "ok");
        }

        #[test]
        fn fragment_cannot_extend_past_the_html_context() {
            let mut doc = String::from_utf8(format_cf_html("<b>ok</b>")).unwrap();
            let start = doc.find("<b>ok</b>").unwrap();
            let end = start + "<b>ok</b>".len();
            let context_end = doc.len();
            let at_context_end = doc.replace(
                &format!("EndFragment:{end:010}"),
                &format!("EndFragment:{context_end:010}"),
            );
            assert_eq!(parse_cf_html(&at_context_end), doc[start..]);

            let outside = doc.len() + "trailing".len();
            doc = doc
                .replace(&format!("EndFragment:{end:010}"), &format!("EndFragment:{outside:010}"));
            doc.push_str("trailing");
            assert_eq!(parse_cf_html(&doc), "<b>ok</b>");
        }

        #[test]
        fn fragment_offsets_accept_all_documented_header_line_endings() {
            for newline in ["\r", "\n", "\r\n"] {
                let prefix = format!(
                    "Version:1.0{newline}StartFragment:0000000000{newline}EndFragment:0000000000{newline}"
                );
                let start = prefix.len() + "<html>".len();
                let end = start + "中文".len();
                let doc = format!(
                    "Version:1.0{newline}StartFragment:{start:010}{newline}EndFragment:{end:010}{newline}<html>中文</html>"
                );
                assert_eq!(parse_cf_html(&doc), "中文", "newline {newline:?}");
            }
        }

        #[test]
        fn fragment_lines_cannot_override_header_offsets() {
            let fragment = "<pre>\nStartFragment:1\nEndFragment:2\n</pre>";
            let doc = String::from_utf8(format_cf_html(fragment)).unwrap();
            assert_eq!(parse_cf_html(&doc), fragment);

            let header = "Version:1.0\r\nStartHTML:-1\r\nEndHTML:-1\r\nStartFragment:0000000000\r\nEndFragment:0000000000\r\n";
            let start = header.len();
            let end = start + fragment.len();
            let doc = format!(
                "Version:1.0\r\nStartHTML:-1\r\nEndHTML:-1\r\nStartFragment:{start:010}\r\nEndFragment:{end:010}\r\n{fragment}"
            );
            assert_eq!(parse_cf_html(&doc), fragment);
        }
    }
}

#[cfg(any(target_os = "windows", test))]
fn decode_windows_unicode_text(wide: &[u16]) -> Option<crate::compat::String> {
    let end = wide.iter().position(|&unit| unit == 0)?;
    Some(crate::compat::String::from_utf16_lossy(&wide[..end]))
}

#[cfg(test)]
mod windows_unicode_text_tests {
    use super::decode_windows_unicode_text;

    #[test]
    fn terminated_text_preserves_empty_unicode_and_ignores_padding() {
        assert_eq!(decode_windows_unicode_text(&[0]), Some("".into()));
        assert_eq!(
            decode_windows_unicode_text(&[0x4e2d, 0xd83d, 0xde00, 0, 0x41]),
            Some("中😀".into())
        );
    }

    #[test]
    fn unterminated_text_is_not_reported_as_an_empty_clip() {
        assert_eq!(decode_windows_unicode_text(&[]), None);
        assert_eq!(decode_windows_unicode_text(&[0x41, 0x42]), None);
    }
}

#[cfg(any(
    target_os = "windows",
    all(target_os = "macos", any(feature = "cocoa-legacy", feature = "macos"))
))]
fn prepare_supported_clipboard_content<T>(
    content: &crate::platform::clipboard::ClipboardContent,
    prepare: impl FnOnce() -> T,
) -> Option<T> {
    use crate::platform::clipboard::ClipboardContent;

    match content {
        ClipboardContent::Text(_)
        | ClipboardContent::Html { .. }
        | ClipboardContent::Custom { .. } => Some(prepare()),
        other => {
            log::warn!("[clipboard] {} is not supported by this backend", other.content_type());
            None
        }
    }
}

#[cfg(any(
    target_os = "windows",
    all(test, target_os = "macos", any(feature = "cocoa-legacy", feature = "macos"))
))]
pub(crate) fn windows_clipboard_text_valid(text: &str) -> bool {
    if text.contains('\0') {
        log::warn!("[Windows clipboard] text contains an embedded NUL");
        false
    } else {
        true
    }
}

#[cfg(any(
    target_os = "windows",
    all(test, target_os = "macos", any(feature = "cocoa-legacy", feature = "macos"))
))]
fn prepare_windows_clipboard_content<T>(
    content: &crate::platform::clipboard::ClipboardContent,
    register: impl FnOnce(&str) -> u32,
    prepare: impl FnOnce(u32) -> T,
) -> Option<(u32, T)> {
    use crate::platform::clipboard::ClipboardContent;

    prepare_supported_clipboard_content(content, || {
        let format = match content {
            ClipboardContent::Text(text) if windows_clipboard_text_valid(text) => 0,
            ClipboardContent::Html { html, plain }
                if windows_clipboard_text_valid(html) && windows_clipboard_text_valid(plain) =>
            {
                register("HTML Format")
            }
            ClipboardContent::Custom { content_type, .. } => register(content_type),
            _ => return None,
        };
        if !matches!(content, ClipboardContent::Text(_)) && format == 0 {
            log::warn!("[Windows clipboard] clipboard format registration failed");
            return None;
        }
        Some((format, prepare(format)))
    })
    .flatten()
}

#[cfg(any(
    target_os = "windows",
    all(test, target_os = "macos", any(feature = "cocoa-legacy", feature = "macos"))
))]
fn prepare_windows_clipboard_write<P, O>(
    prepare: impl FnOnce() -> Option<P>,
    open: impl FnOnce() -> Option<O>,
) -> Option<(P, O)> {
    let prepared = prepare()?;
    let clipboard = open()?;
    Some((prepared, clipboard))
}

#[cfg(any(
    target_os = "windows",
    all(test, target_os = "macos", any(feature = "cocoa-legacy", feature = "macos"))
))]
fn open_and_empty_clipboard(
    open: impl FnOnce() -> bool,
    empty: impl FnOnce() -> bool,
    close: impl FnOnce(),
) -> bool {
    if !open() {
        return false;
    }
    if !empty() {
        close();
        return false;
    }
    true
}

#[cfg(all(
    test,
    any(
        target_os = "windows",
        all(target_os = "macos", any(feature = "cocoa-legacy", feature = "macos"))
    )
))]
mod supported_content_tests {
    use super::open_and_empty_clipboard;
    use super::prepare_supported_clipboard_content;
    use super::prepare_windows_clipboard_content;
    use super::prepare_windows_clipboard_write;
    use crate::platform::clipboard::ClipboardContent;
    use std::cell::Cell;

    #[test]
    fn unsupported_content_never_starts_a_system_write() {
        let contents = [
            ClipboardContent::Rtf(vec![1]),
            ClipboardContent::Image { width: 1, height: 1, data: vec![0, 0, 0, 255] },
            #[cfg(not(alloc_frugal))]
            ClipboardContent::Files(vec!["example".into()]),
        ];
        for content in contents {
            let called = Cell::new(false);
            assert!(prepare_supported_clipboard_content(&content, || {
                called.set(true);
                true
            })
            .is_none());
            assert!(!called.get(), "{} started a system write", content.content_type());
        }
    }

    #[test]
    fn supported_content_preserves_the_system_write_result() {
        let contents = [
            ClipboardContent::Text("text".into()),
            ClipboardContent::Html { html: "<b>text</b>".into(), plain: "text".into() },
            ClipboardContent::Custom { content_type: "application/test".into(), data: vec![1] },
        ];
        for content in contents {
            for expected in [false, true] {
                let called = Cell::new(false);
                assert_eq!(
                    prepare_supported_clipboard_content(&content, || {
                        called.set(true);
                        expected
                    }),
                    Some(expected)
                );
                assert!(called.get(), "{} did not start a system write", content.content_type());
            }
        }
    }

    #[test]
    fn clipboard_open_and_empty_failures_stop_the_write() {
        for (opened, emptied, expected, empty_calls, close_calls) in
            [(false, false, false, 0, 0), (true, false, false, 1, 1), (true, true, true, 1, 0)]
        {
            let empty_count = Cell::new(0);
            let close_count = Cell::new(0);
            assert_eq!(
                open_and_empty_clipboard(
                    || opened,
                    || {
                        empty_count.set(empty_count.get() + 1);
                        emptied
                    },
                    || close_count.set(close_count.get() + 1)
                ),
                expected
            );
            assert_eq!(empty_count.get(), empty_calls);
            assert_eq!(close_count.get(), close_calls);
        }
    }

    #[test]
    fn preparation_failure_does_not_open_and_open_failure_drops_prepared_data() {
        struct Prepared<'a>(&'a Cell<bool>);
        impl Drop for Prepared<'_> {
            fn drop(&mut self) {
                self.0.set(true);
            }
        }

        let opened = Cell::new(false);
        let failed = prepare_windows_clipboard_write(
            || None::<Prepared<'_>>,
            || {
                opened.set(true);
                Some(())
            },
        );
        assert!(failed.is_none());
        assert!(!opened.get());

        let dropped = Cell::new(false);
        let failed = prepare_windows_clipboard_write(
            || Some(Prepared(&dropped)),
            || {
                assert!(!dropped.get());
                None::<()>
            },
        );
        assert!(failed.is_none());
        assert!(dropped.get());
    }

    #[test]
    fn invalid_windows_content_is_rejected_before_opening() {
        let contents = [
            ClipboardContent::Text("before\0after".into()),
            ClipboardContent::Html { html: "<b>ok</b>".into(), plain: "bad\0text".into() },
            ClipboardContent::Html { html: "<b>\0</b>".into(), plain: "ok".into() },
            ClipboardContent::Custom { content_type: "bad\0type".into(), data: vec![1] },
            ClipboardContent::Html { html: "<b>ok</b>".into(), plain: "ok".into() },
        ];
        for content in contents {
            let opened = Cell::new(false);
            assert!(
                prepare_windows_clipboard_content(&content, |_| 0, |_| opened.set(true)).is_none()
            );
            assert!(!opened.get(), "invalid content opened the clipboard");
        }

        for content in [
            ClipboardContent::Text("中文".into()),
            ClipboardContent::Html { html: "<b>ok</b>".into(), plain: "ok".into() },
            ClipboardContent::Custom { content_type: "application/test".into(), data: vec![0] },
        ] {
            let opened = Cell::new(false);
            let result = prepare_windows_clipboard_content(
                &content,
                |_| 123,
                |_| {
                    opened.set(true);
                    false
                },
            );
            assert_eq!(result.map(|(_, opened)| opened), Some(false));
            assert!(opened.get());
        }
    }
}

#[cfg(all(target_os = "macos", feature = "cocoa-legacy"))]
pub mod macos {
    //! Real macOS clipboard using NSPasteboard rich content APIs.
    //! Reference: NSPasteboard, NSPasteboardItem, NSPasteboardItemDataProvider

    use super::super::clipboard::{ClipboardContent, RichClipboardBackend};
    // `compat` rather than the prelude: `#![no_std]` removes the prelude on the
    // `mini` profile, and this module is reachable from `mini,cocoa-legacy`.
    // `String` and `Vec` are both used (the typed read returns `Vec<u8>`);
    // `CStr::to_string_lossy` resolves inherently.
    use crate::compat::{String, Vec};
    use cocoa::base::{id, nil, BOOL, YES};
    use cocoa::foundation::{NSAutoreleasePool, NSString};
    use objc::{class, msg_send, sel, sel_impl};

    pub(crate) fn clipboard_text_from_contents(
        contents: Option<ClipboardContent>,
    ) -> Option<String> {
        match contents {
            Some(ClipboardContent::Text(text)) => Some(text),
            Some(ClipboardContent::Html { plain, .. }) => Some(plain),
            _ => None,
        }
    }

    /// An autoreleased `NSString` for a Rust `&str`.
    ///
    /// `NSString::init_str` returns a +1-retained object, so every pasteboard type string and every
    /// value written to the pasteboard used to leak one. `autorelease` hands ownership to the
    /// enclosing pool, so the string is reclaimed after the current run-loop turn — the correct
    /// lifetime for a value that is only read during the following `NSPasteboard` call.
    /// # Safety
    /// Must be called on a thread with an active autorelease pool (AppKit's main thread has one).
    unsafe fn nsstring(s: &str) -> id {
        NSString::alloc(nil).init_str(s).autorelease()
    }

    /// The pasteboard type name for one of this crate's MIME spellings.
    ///
    /// `text/plain` and `text/html` are the crate's MIME names; `NSPasteboard` calls the same two
    /// channels by their UTIs. Every other type — including an application-defined one such as
    /// `application/vnd.example.payload+json` — is used verbatim, which is exactly what makes a
    /// custom type negotiable by name instead of smuggled through `text/plain`.
    fn pasteboard_type_name(content_type: &str) -> &str {
        match content_type {
            "text/plain" => "public.utf8-plain-text",
            "text/html" => "public.html",
            other => other,
        }
    }

    /// macOS rich clipboard backed by the general `NSPasteboard`.
    pub struct MacOsClipboard;

    impl MacOsClipboard {
        /// Get the general pasteboard and clear its contents.
        ///
        /// # Safety
        /// Must run on AppKit main thread, which owns the pasteboard objects used here.
        unsafe fn prepare_pasteboard() -> id {
            let pb: id = msg_send![class!(NSPasteboard), generalPasteboard];
            let _: i64 = msg_send![pb, clearContents];
            pb
        }

        /// Read plain text from NSPasteboard.
        ///
        /// # Safety
        /// `pb` must be a live `NSPasteboard` obtained on the calling (main) thread.
        unsafe fn read_plain_text(pb: id) -> Option<String> {
            let items: id = msg_send![pb, pasteboardItems];
            let count: usize = msg_send![items, count];
            if count == 0 {
                return None;
            }
            let item: id = msg_send![items, objectAtIndex: 0u64];
            let str_id: id = msg_send![item, stringForType: nsstring("public.utf8-plain-text")];
            if str_id == nil {
                return None;
            }
            let c_str: *const std::os::raw::c_char = msg_send![str_id, UTF8String];
            if c_str.is_null() {
                return None;
            }
            Some(std::ffi::CStr::from_ptr(c_str).to_string_lossy().into_owned())
        }
    }

    impl RichClipboardBackend for MacOsClipboard {
        fn set_contents(&self, content: ClipboardContent) -> bool {
            if !crate::platform::macos::types::is_main_thread() {
                log::debug!("[macOS clipboard] refusing a write off the AppKit main thread");
                return false;
            }
            // SAFETY: FFI transition inside `catch_unwind`; the enclosing method checks thread affinity and contains any panic.
            let result = std::panic::catch_unwind(|| unsafe {
                let Some(pb) = super::prepare_supported_clipboard_content(&content, || {
                    Self::prepare_pasteboard()
                }) else {
                    return false;
                };
                match &content {
                    ClipboardContent::Text(text) => {
                        let item: id = msg_send![class!(NSPasteboardItem), alloc];
                        let item: id = msg_send![item, init];
                        // `init` hands back a +1 reference; `writeObjects:` only retains what it
                        // keeps, so ownership is handed to the enclosing pool like `nsstring` above.
                        let item: id = item.autorelease();
                        let ns_string = nsstring(text);
                        let success: BOOL = msg_send![item, setString: ns_string forType: nsstring("public.utf8-plain-text")];
                        if success == YES {
                            let arr: id = msg_send![class!(NSArray), arrayWithObject: item];
                            // The **writeObjects** result is the actual system write. A successful
                            // `setString:forType:` only built the item; it says nothing about whether
                            // the pasteboard accepted it. Returning the write result is what makes a
                            // failed system write report false rather than a success that never
                            // reached the clipboard.
                            let written: BOOL = msg_send![pb, writeObjects: arr];
                            written == YES
                        } else {
                            false
                        }
                    }
                    ClipboardContent::Html { html, plain } => {
                        let item: id = msg_send![class!(NSPasteboardItem), alloc];
                        let item: id = msg_send![item, init];
                        // Same ownership rule as the `Text` arm: the pasteboard is not the owner of
                        // the alloc/init reference, so the pool takes it over.
                        let item: id = item.autorelease();

                        let ns_html = nsstring(html);
                        let html_ok: BOOL =
                            msg_send![item, setString: ns_html forType: nsstring("public.html")];

                        let ns_plain = nsstring(plain);
                        let plain_ok: BOOL = msg_send![item, setString: ns_plain forType: nsstring("public.utf8-plain-text")];

                        if html_ok == YES || plain_ok == YES {
                            let arr: id = msg_send![class!(NSArray), arrayWithObject: item];
                            // See the `Text` arm: the system write is the source of truth for success.
                            let written: BOOL = msg_send![pb, writeObjects: arr];
                            written == YES
                        } else {
                            false
                        }
                    }
                    // An application-defined (or any other) type is carried under its own type
                    // name, verbatim.
                    //
                    // # Why this arm does not use the `NSPasteboardItem`/`writeObjects:` pair
                    //
                    // The item API validates the type as a **UTI** and refuses an application MIME
                    // name: `setData:forType:` on `NSPasteboardItem` answers `NO` (and AppKit logs
                    // "not a valid UTI string") for `application/vnd.example.nodes+json`, because
                    // the `/` and `+` are not UTI syntax. The pasteboard's own
                    // `declareTypes:owner:`/`setData:forType:` pair accepts an arbitrary type string
                    // and round-trips it (measured on macOS 15: `setData:` `YES`, `dataForType:`
                    // returns the bytes), which is the mechanism that makes the caller's type name
                    // negotiable exactly as written.
                    ClipboardContent::Custom { content_type, data } => {
                        let ty = nsstring(content_type);
                        let types: id = msg_send![class!(NSArray), arrayWithObject: ty];
                        let _: i64 = msg_send![pb, declareTypes: types owner: nil];
                        let ns_data: id = msg_send![
                            class!(NSData),
                            dataWithBytes: data.as_ptr() as *const std::os::raw::c_void
                            length: data.len()
                        ];
                        let set_ok: BOOL = msg_send![pb, setData: ns_data forType: ty];
                        set_ok == YES
                    }
                    other => {
                        log::warn!(
                            "[macOS clipboard] {} is not carried by this backend; the write is \
                             reported as refused rather than pretended",
                            other.content_type()
                        );
                        false
                    }
                }
            });
            result.unwrap_or(false)
        }

        fn get_contents(&self) -> Option<ClipboardContent> {
            if !crate::platform::macos::types::is_main_thread() {
                return None;
            }
            // SAFETY: FFI transition inside `catch_unwind`; the enclosing method checks thread affinity and contains any panic.
            let result = std::panic::catch_unwind(|| unsafe {
                let pb: id = msg_send![class!(NSPasteboard), generalPasteboard];
                let items: id = msg_send![pb, pasteboardItems];
                let count: usize = msg_send![items, count];
                if count == 0 {
                    return None;
                }
                let item: id = msg_send![items, objectAtIndex: 0u64];

                // Try HTML first
                let html_id: id = msg_send![item, stringForType: nsstring("public.html")];
                if html_id != nil {
                    let c_str: *const std::os::raw::c_char = msg_send![html_id, UTF8String];
                    if !c_str.is_null() {
                        let html = std::ffi::CStr::from_ptr(c_str).to_string_lossy().into_owned();
                        let plain = Self::read_plain_text(pb).unwrap_or_default();
                        return Some(ClipboardContent::Html { html, plain });
                    }
                }

                // Fall back to plain text
                Self::read_plain_text(pb).map(ClipboardContent::Text)
            });
            result.unwrap_or(None)
        }

        fn has_format(&self, content_type: &str) -> bool {
            if !crate::platform::macos::types::is_main_thread() {
                return false;
            }
            // SAFETY: FFI transition inside `catch_unwind`; the enclosing method checks thread affinity and contains any panic.
            let result = std::panic::catch_unwind(|| unsafe {
                let pb: id = msg_send![class!(NSPasteboard), generalPasteboard];
                let ns_type = nsstring(pasteboard_type_name(content_type));
                let arr: id = msg_send![class!(NSArray), arrayWithObject: ns_type];
                let available: id = msg_send![pb, availableTypeFromArray: arr];
                available != nil
            });
            result.unwrap_or(false)
        }

        /// Reads by type directly, rather than from [`Self::get_contents`].
        ///
        /// The structured accessor only recognizes the two kinds this backend writes itself
        /// (`text`/`html`); a custom type has to be asked for by name. The two fixed byte-oriented
        /// kinds are read through their pasteboard UTIs, while every other type goes through the
        /// pasteboard's own `dataForType:`, which is the accessor that carries an arbitrary type
        /// string verbatim (see `set_contents`' `Custom` arm).
        fn get_contents_for_type(&self, content_type: &str) -> Option<Vec<u8>> {
            if !crate::platform::macos::types::is_main_thread() {
                return None;
            }
            // SAFETY: FFI transition inside `catch_unwind`; the enclosing method checks thread affinity and contains any panic.
            let result = std::panic::catch_unwind(|| unsafe {
                let pb: id = msg_send![class!(NSPasteboard), generalPasteboard];
                match content_type {
                    // The two the backend writes itself, read through the item that holds them.
                    "text/plain" => Self::read_plain_text(pb).map(String::into_bytes),
                    "text/html" => {
                        let items: id = msg_send![pb, pasteboardItems];
                        let count: usize = msg_send![items, count];
                        if count == 0 {
                            return None;
                        }
                        let item: id = msg_send![items, objectAtIndex: 0u64];
                        let html_id: id = msg_send![item, stringForType: nsstring("public.html")];
                        if html_id == nil {
                            return None;
                        }
                        let c_str: *const std::os::raw::c_char = msg_send![html_id, UTF8String];
                        if c_str.is_null() {
                            return None;
                        }
                        Some(
                            std::ffi::CStr::from_ptr(c_str)
                                .to_string_lossy()
                                .into_owned()
                                .into_bytes(),
                        )
                    }
                    other => {
                        let data: id = msg_send![pb, dataForType: nsstring(other)];
                        if data == nil {
                            return None;
                        }
                        let len: usize = msg_send![data, length];
                        let bytes: *const u8 = msg_send![data, bytes];
                        if bytes.is_null() {
                            return None;
                        }
                        // `NSData`'s buffer is valid for the object's lifetime, which is this
                        // call's; the bytes are copied out before it is released.
                        Some(std::slice::from_raw_parts(bytes, len).to_vec())
                    }
                }
            });
            result.unwrap_or(None)
        }
    }
}

#[cfg(all(test, target_os = "macos", any(feature = "cocoa-legacy", feature = "macos")))]
mod macos_thread_tests {
    use super::super::clipboard::{ClipboardContent, RichClipboardBackend};
    use crate::platform::Platform;

    #[cfg(feature = "cocoa-legacy")]
    #[test]
    fn cocoa_clipboard_text_distinguishes_empty_from_unavailable() {
        use super::macos::clipboard_text_from_contents;

        assert_eq!(
            clipboard_text_from_contents(Some(ClipboardContent::Text(String::new()))),
            Some(String::new())
        );
        assert_eq!(clipboard_text_from_contents(None), None);
        assert_eq!(
            clipboard_text_from_contents(Some(ClipboardContent::Html {
                html: "<b>text</b>".into(),
                plain: "text".into(),
            })),
            Some("text".into())
        );
        assert_eq!(clipboard_text_from_contents(Some(ClipboardContent::Rtf(Vec::new()))), None);
    }

    fn assert_off_main_refused(clipboard: &dyn RichClipboardBackend) {
        assert!(!clipboard.set_contents(ClipboardContent::Text("thread-probe".into())));
        assert!(clipboard.get_contents().is_none());
        assert!(!clipboard.has_format("text/plain"));
        assert!(clipboard.get_contents_for_type("text/plain").is_none());
    }

    fn assert_off_main_local_text(platform: &dyn Platform) {
        for text in ["thread-probe", "中文 🦀", ""] {
            assert!(platform.set_clipboard_text(text));
            assert_eq!(platform.get_clipboard_text(), text);
        }
    }

    #[cfg(feature = "cocoa-legacy")]
    #[test]
    fn cocoa_rich_clipboard_refuses_worker_thread_access() {
        std::thread::spawn(|| {
            let platform = crate::platform::macos::MacOSPlatform::new();
            assert_off_main_refused(platform.clipboard_backend().expect("clipboard backend"));
            assert_off_main_local_text(&platform);
        })
        .join()
        .expect("clipboard worker");
    }

    #[cfg(feature = "macos")]
    #[test]
    fn objc2_rich_clipboard_refuses_worker_thread_access() {
        std::thread::spawn(|| {
            let platform = crate::platform::macos_objc2::MacOSObjc2Platform::new();
            assert_off_main_refused(platform.clipboard_backend().expect("clipboard backend"));
            assert_off_main_local_text(&platform);
        })
        .join()
        .expect("clipboard worker");
    }
}

#[cfg(target_os = "windows")]
pub mod windows {
    //! Real Windows clipboard using Win32 clipboard API.
    //! Reference: OpenClipboard, SetClipboardData, GetClipboardData, CF_TEXT

    use super::super::clipboard::{ClipboardContent, RichClipboardBackend};
    // Alloc types come from the compat bridge: `mini` is `no_std`, so the std
    // prelude that normally supplies `String`/`Vec`/`to_string` is suppressed
    // and this module failed to compile with 8 errors under
    // `--target x86_64-pc-windows-msvc --features mini`.
    use crate::compat::{String, Vec};
    use winapi::shared::minwindef::{FALSE, HGLOBAL, UINT};
    use winapi::shared::windef::HWND;
    use winapi::um::errhandlingapi::GetLastError;
    use winapi::um::libloaderapi::GetModuleHandleW;
    use winapi::um::winbase::GlobalAlloc;
    use winapi::um::winbase::{GlobalFree, GlobalLock, GlobalSize, GlobalUnlock, GHND};
    use winapi::um::winuser::CF_UNICODETEXT;
    use winapi::um::winuser::{
        CloseClipboard, CreateWindowExW, DestroyWindow, EmptyClipboard, GetClipboardData,
        OpenClipboard, RegisterClipboardFormatA, SetClipboardData, HWND_MESSAGE,
    };

    // Every format is rendered before CloseClipboard, so the owner need only outlive the write.
    struct ClipboardOwner(HWND);

    impl ClipboardOwner {
        fn new() -> Option<Self> {
            const STATIC_CLASS: [u16; 7] = [83, 84, 65, 84, 73, 67, 0];
            // SAFETY: STATIC is a predefined class, its name is NUL-terminated, and the
            // message-only window has no borrowed data or caller-owned parent.
            unsafe {
                let module = GetModuleHandleW(std::ptr::null());
                if module.is_null() {
                    log::error!("[Windows clipboard] GetModuleHandleW failed: {}", GetLastError());
                    return None;
                }
                let hwnd = CreateWindowExW(
                    0,
                    STATIC_CLASS.as_ptr(),
                    std::ptr::null(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    HWND_MESSAGE,
                    std::ptr::null_mut(),
                    module,
                    std::ptr::null_mut(),
                );
                if hwnd.is_null() {
                    log::error!("[Windows clipboard] owner creation failed: {}", GetLastError());
                    None
                } else {
                    Some(Self(hwnd))
                }
            }
        }
    }

    impl Drop for ClipboardOwner {
        fn drop(&mut self) {
            // SAFETY: this window is created and destroyed on the calling thread.
            unsafe {
                if DestroyWindow(self.0) == FALSE {
                    log::error!("[Windows clipboard] owner destruction failed: {}", GetLastError());
                }
            }
        }
    }

    struct ClipboardWrite {
        _owner: ClipboardOwner,
        open: bool,
    }

    impl ClipboardWrite {
        fn open() -> Option<Self> {
            let owner = ClipboardOwner::new()?;
            // SAFETY: owner is a live window on this thread and each failure closes the clipboard
            // if it was opened. Success transfers responsibility to the returned guard.
            let ready = unsafe {
                super::open_and_empty_clipboard(
                    || OpenClipboard(owner.0) != FALSE,
                    || EmptyClipboard() != FALSE,
                    || {
                        if CloseClipboard() == FALSE {
                            log::error!(
                                "[Windows clipboard] close after empty failure failed: {}",
                                GetLastError()
                            );
                        }
                    },
                )
            };
            if ready {
                Some(Self { _owner: owner, open: true })
            } else {
                log::warn!("[Windows clipboard] failed to open or empty clipboard");
                None
            }
        }

        fn close(mut self) -> bool {
            // SAFETY: the guard owns the clipboard opened on this thread.
            let closed = unsafe { CloseClipboard() != FALSE };
            if closed {
                self.open = false;
            } else {
                log::error!("[Windows clipboard] close failed: {}", unsafe { GetLastError() });
            }
            closed
        }
    }

    impl Drop for ClipboardWrite {
        fn drop(&mut self) {
            if self.open {
                // SAFETY: this guard has not yet closed the clipboard it opened on this thread.
                unsafe {
                    if CloseClipboard() == FALSE {
                        log::error!("[Windows clipboard] close failed: {}", GetLastError());
                    }
                }
            }
        }
    }

    struct ClipboardMemory(HGLOBAL);

    impl ClipboardMemory {
        fn from_bytes(bytes: &[u8], terminator: bool) -> Option<Self> {
            let Some(size) = bytes.len().checked_add(usize::from(terminator)) else {
                log::error!("[Windows clipboard] payload size overflow");
                return None;
            };
            // SAFETY: GHND allocates movable, zero-initialized memory; the guard owns it until
            // SetClipboardData succeeds, and the copy is bounded by the allocation size.
            unsafe {
                let handle = GlobalAlloc(GHND, size.max(1));
                if handle.is_null() {
                    log::error!("[Windows clipboard] allocation failed: {}", GetLastError());
                    return None;
                }
                let memory = Self(handle);
                let ptr = GlobalLock(handle);
                if ptr.is_null() {
                    log::error!("[Windows clipboard] allocation lock failed: {}", GetLastError());
                    return None;
                }
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr.cast::<u8>(), bytes.len());
                GlobalUnlock(handle);
                Some(memory)
            }
        }

        fn from_wide(wide: &[u16]) -> Option<Self> {
            let size = std::mem::size_of_val(wide);
            // SAFETY: every u16 is initialized and the byte slice borrows exactly its storage.
            let bytes = unsafe { std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), size) };
            Self::from_bytes(bytes, false)
        }

        fn transfer(mut self, format: UINT) -> bool {
            // SAFETY: the clipboard is open on this thread, and self owns a movable allocation.
            unsafe {
                if SetClipboardData(format, self.0).is_null() {
                    log::error!("[Windows clipboard] format submission failed: {}", GetLastError());
                    return false;
                }
            }
            self.0 = std::ptr::null_mut();
            true
        }
    }

    impl Drop for ClipboardMemory {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: ownership remains with this guard until a successful transfer.
                unsafe {
                    if !GlobalFree(self.0).is_null() {
                        log::error!(
                            "[Windows clipboard] allocation release failed: {}",
                            GetLastError()
                        );
                    }
                }
            }
        }
    }

    #[cfg(test)]
    mod owner_tests {
        use super::{ClipboardMemory, ClipboardOwner, WindowsClipboard};
        use crate::compat::Vec;
        use crate::platform::clipboard::{ClipboardContent, RichClipboardBackend};
        use crate::platform::Platform;
        use winapi::shared::minwindef::FALSE;
        use winapi::um::winbase::{GlobalLock, GlobalUnlock};
        use winapi::um::winuser::IsWindow;

        fn read_memory(memory: &ClipboardMemory, len: usize) -> Vec<u8> {
            // SAFETY: the test supplies a length within the allocation prepared below.
            unsafe {
                let ptr = GlobalLock(memory.0);
                assert!(!ptr.is_null());
                let bytes = std::slice::from_raw_parts(ptr.cast::<u8>(), len).to_vec();
                GlobalUnlock(memory.0);
                bytes
            }
        }

        #[test]
        fn prepared_html_and_plain_text_are_terminated() {
            let content =
                ClipboardContent::Html { html: "<b>中文</b>".into(), plain: "中文".into() };
            let buffers = WindowsClipboard::prepare_data(&content, 0xC001).unwrap();
            assert_eq!(buffers.len(), 2);
            assert_eq!(buffers[0].0, 0xC001);
            let encoded = super::super::cf_html::format_cf_html("<b>中文</b>");
            let bytes = read_memory(&buffers[0].1, encoded.len() + 1);
            assert_eq!(&bytes[..encoded.len()], encoded);
            assert_eq!(bytes[encoded.len()], 0);

            let wide: Vec<u16> = "中文".encode_utf16().chain(std::iter::once(0)).collect();
            let expected: Vec<u8> = wide.iter().flat_map(|unit| unit.to_ne_bytes()).collect();
            assert_eq!(read_memory(&buffers[1].1, expected.len()), expected);
        }

        #[test]
        fn message_only_owner_is_destroyed_after_use() {
            let owner = ClipboardOwner::new().expect("message-only clipboard owner");
            let hwnd = owner.0;
            // SAFETY: hwnd was just created on this thread.
            assert_ne!(unsafe { IsWindow(hwnd) }, FALSE);
            drop(owner);
            // SAFETY: IsWindow accepts a stale handle and does not dereference it.
            assert_eq!(unsafe { IsWindow(hwnd) }, FALSE);
        }

        #[test]
        #[ignore = "requires an isolated Windows system clipboard"]
        fn rendered_contents_survive_owner_and_writer_thread() {
            let clipboard = WindowsClipboard;
            let text = "中文 🦀";
            assert!(std::thread::spawn(move || {
                WindowsClipboard.set_contents(ClipboardContent::Text(text.into()))
            })
            .join()
            .expect("clipboard writer"));
            assert_eq!(clipboard.get_contents(), Some(ClipboardContent::Text(text.into())));

            let platform = crate::platform::windows::WindowsPlatform::new();
            assert!(platform.set_clipboard_text("platform text"));
            assert!(!platform.set_clipboard_text("bad\0text"));
            assert!(!clipboard.set_contents(ClipboardContent::Custom {
                content_type: "bad\0type".into(),
                data: vec![1],
            }));
            assert_eq!(platform.clipboard_text().as_deref(), Some("platform text"));

            let html =
                ClipboardContent::Html { html: "<b>中文</b>".into(), plain: "中文".into() };
            assert!(clipboard.set_contents(html.clone()));
            assert_eq!(clipboard.get_contents(), Some(html));
        }
    }

    /// Pure-text clipboard backend for Windows, backed by the real Win32
    /// clipboard API (`OpenClipboard`/`SetClipboardData`).
    ///
    /// Only compiled on Windows targets: the `use` block above imports the Win32
    /// symbols unconditionally, so this type cannot exist elsewhere.
    pub struct WindowsClipboard;

    impl WindowsClipboard {
        fn prepare_data(
            content: &ClipboardContent,
            registered_format: UINT,
        ) -> Option<Vec<(UINT, ClipboardMemory)>> {
            let mut buffers = Vec::new();
            match content {
                ClipboardContent::Text(text) => {
                    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
                    buffers.push((CF_UNICODETEXT, ClipboardMemory::from_wide(&wide)?));
                }
                ClipboardContent::Html { html, plain } => {
                    let html_bytes = Self::format_cf_html(html);
                    buffers
                        .push((registered_format, ClipboardMemory::from_bytes(&html_bytes, true)?));
                    let wide: Vec<u16> = plain.encode_utf16().chain(std::iter::once(0)).collect();
                    buffers.push((CF_UNICODETEXT, ClipboardMemory::from_wide(&wide)?));
                }
                ClipboardContent::Custom { data, .. } => {
                    buffers.push((registered_format, ClipboardMemory::from_bytes(data, false)?));
                }
                other => {
                    log::warn!("[Windows clipboard] {} is not supported", other.content_type());
                    return None;
                }
            }
            Some(buffers)
        }

        /// The clipboard text, or `None` when it holds none.
        ///
        /// # Safety
        /// The clipboard must already be open on the calling thread; callers own that state.
        pub(crate) unsafe fn read_unicode_text() -> Option<String> {
            let h_mem = GetClipboardData(CF_UNICODETEXT);
            if h_mem.is_null() {
                return None;
            }
            let byte_size = GlobalSize(h_mem);
            if byte_size < std::mem::size_of::<u16>() || byte_size > isize::MAX as usize {
                log::warn!("[Windows clipboard] invalid Unicode text allocation size");
                return None;
            }
            let ptr = GlobalLock(h_mem);
            if ptr.is_null() {
                return None;
            }
            // SAFETY: GlobalLock returned the live, aligned allocation; GlobalSize bounds
            // the number of complete UTF-16 units read until GlobalUnlock below.
            let wide_slice = std::slice::from_raw_parts(
                ptr as *const u16,
                byte_size / std::mem::size_of::<u16>(),
            );
            let result = super::decode_windows_unicode_text(wide_slice);
            GlobalUnlock(h_mem);
            if result.is_none() {
                log::warn!("[Windows clipboard] Unicode text is missing its terminator");
            }
            result
        }

        /// The CF_HTML fragment the clipboard holds, or `None` when it holds none.
        ///
        /// The clipboard must already be open: `GetClipboardData` is only valid between
        /// `OpenClipboard` and `CloseClipboard`, and this leaves that ownership with the caller.
        ///
        /// # Safety
        /// The clipboard must already be open on the calling thread, as documented above.
        unsafe fn read_html_fragment() -> Option<String> {
            let cf_html_format = Self::html_format_id();
            let h_html = GetClipboardData(cf_html_format);
            if h_html.is_null() {
                return None;
            }
            let ptr = GlobalLock(h_html);
            if ptr.is_null() {
                return None;
            }
            let byte_size = GlobalSize(h_html);
            let slice = std::slice::from_raw_parts(ptr as *const u8, byte_size as usize);
            let fragment = super::cf_html::parse_cf_html_bytes(slice);
            GlobalUnlock(h_html);
            fragment
        }

        /// Format HTML content into the Windows CF_HTML clipboard format.
        ///
        /// Delegates to the platform-independent [`super::cf_html`] codec so the byte
        /// offsets stay testable on a non-Windows host.
        fn format_cf_html(html: &str) -> Vec<u8> {
            super::cf_html::format_cf_html(html)
        }

        /// Get the registered clipboard format ID for "HTML Format".
        ///
        /// # Safety
        /// No caller invariants: the format name is a static literal with no interior NUL.
        unsafe fn html_format_id() -> UINT {
            let name = std::ffi::CString::new("HTML Format").unwrap();
            // winapi's *-A entry points take `*const i8` (CHAR); `c_char` is
            // `i8` on Windows MSVC, matching the C ABI.
            RegisterClipboardFormatA(name.as_ptr() as *const std::os::raw::c_char)
        }

        /// The registered Win32 clipboard format id for an application-defined MIME type.
        ///
        /// `RegisterClipboardFormatA` names any string and returns the same id for the same name
        /// for the life of the process, so this is the Win32 mechanism a custom type is carried
        /// under (the CF_* constants only cover the formats Windows itself defines). A name that
        /// can be encoded as a NUL-terminated C string, or one whose registration fails,
        /// answers `0`, which no real format id is (registered ids start at `0xC000`).
        ///
        /// # Safety
        /// No caller invariants: the name is encoded here and the call mutates only process clipboard registration state.
        unsafe fn registered_format_id(content_type: &str) -> UINT {
            let Ok(name) = std::ffi::CString::new(content_type) else {
                return 0;
            };
            RegisterClipboardFormatA(name.as_ptr() as *const std::os::raw::c_char)
        }
    }

    impl RichClipboardBackend for WindowsClipboard {
        fn set_contents(&self, content: ClipboardContent) -> bool {
            let result = std::panic::catch_unwind(|| {
                let Some((_, Some((buffers, clipboard)))) =
                    super::prepare_windows_clipboard_content(
                        &content,
                        // SAFETY: registration converts the supplied name to a C string.
                        |name| unsafe { Self::registered_format_id(name) },
                        |format| {
                            super::prepare_windows_clipboard_write(
                                || Self::prepare_data(&content, format),
                                ClipboardWrite::open,
                            )
                        },
                    )
                else {
                    return false;
                };
                let mut success = true;
                for (format, memory) in buffers {
                    if !memory.transfer(format) {
                        success = false;
                    }
                }
                let closed = clipboard.close();
                success && closed
            });
            result.unwrap_or_else(|_| {
                log::error!("[Windows clipboard] write panicked");
                false
            })
        }

        fn get_contents(&self) -> Option<ClipboardContent> {
            // SAFETY: FFI transition inside `catch_unwind`; the enclosing method checks thread affinity and contains any panic.
            let result = std::panic::catch_unwind(|| unsafe {
                if OpenClipboard(std::ptr::null_mut()) == FALSE {
                    return None;
                }

                // Try HTML Format first
                if let Some(html_content) = Self::read_html_fragment() {
                    let plain = Self::read_unicode_text().unwrap_or_default();
                    CloseClipboard();
                    return Some(ClipboardContent::Html { html: html_content, plain });
                }

                // Fall back to plain text
                let text = Self::read_unicode_text();
                CloseClipboard();
                text.map(ClipboardContent::Text)
            });
            result.unwrap_or(None)
        }

        fn has_format(&self, content_type: &str) -> bool {
            // SAFETY: FFI transition inside `catch_unwind`; the enclosing method checks thread affinity and contains any panic.
            let result = std::panic::catch_unwind(|| unsafe {
                if OpenClipboard(std::ptr::null_mut()) == FALSE {
                    return false;
                }
                let has =
                    if content_type == "text/plain" || content_type == "public.utf8-plain-text" {
                        let h = GetClipboardData(CF_UNICODETEXT);
                        !h.is_null()
                    } else if content_type == "text/html" {
                        let cf_html_format = Self::html_format_id();
                        let h = GetClipboardData(cf_html_format);
                        !h.is_null()
                    } else {
                        // Any application-defined type is a registered clipboard format, so it is
                        // asked for by name. A format no writer ever registered answers `false`,
                        // which is the honest "this type is not on the clipboard".
                        let format = Self::registered_format_id(content_type);
                        format != 0 && !GetClipboardData(format).is_null()
                    };
                CloseClipboard();
                has
            });
            result.unwrap_or(false)
        }

        /// Reads by type directly from Win32, rather than from [`Self::get_contents`].
        ///
        /// The structured accessor only recognises the fixed kinds it knows; a custom type has to
        /// be asked for by its registered clipboard format. That typed channel is the request in
        /// `docs/issues/feedback-20261015.md` §十一, and it is why a designer's own payload
        /// (`application/vnd.rustage.nodes+json`) can be read back by name instead of sniffed out
        /// of `text/plain`. The fixed byte-oriented kinds are served too, so a caller that reads
        /// everything by type gets a uniform answer.
        fn get_contents_for_type(&self, content_type: &str) -> Option<Vec<u8>> {
            // SAFETY: FFI transition inside `catch_unwind`; the enclosing method checks thread affinity and contains any panic.
            let result = std::panic::catch_unwind(|| unsafe {
                if OpenClipboard(std::ptr::null_mut()) == FALSE {
                    return None;
                }
                let answer =
                    if content_type == "text/plain" || content_type == "public.utf8-plain-text" {
                        Self::read_unicode_text().map(String::into_bytes)
                    } else if content_type == "text/html" {
                        // The HTML *fragment*, not the CF_HTML envelope: the same bytes
                        // `ClipboardContent::Html` reports through `raw_bytes`, so the typed read and
                        // the structured read agree on what `text/html` means.
                        Self::read_html_fragment().map(String::into_bytes)
                    } else {
                        let format = Self::registered_format_id(content_type);
                        if format == 0 {
                            None
                        } else {
                            let h_mem = GetClipboardData(format);
                            if h_mem.is_null() {
                                None
                            } else {
                                let ptr = GlobalLock(h_mem);
                                if ptr.is_null() {
                                    None
                                } else {
                                    let size = GlobalSize(h_mem) as usize;
                                    let bytes =
                                        std::slice::from_raw_parts(ptr as *const u8, size).to_vec();
                                    GlobalUnlock(h_mem);
                                    Some(bytes)
                                }
                            }
                        }
                    };
                CloseClipboard();
                answer
            });
            result.unwrap_or(None)
        }
    }
}

// ── macOS objc2 clipboard (feature = "macos") ──

/// macOS clipboard backend using objc2 (NSPasteboard via objc2-app-kit).
#[cfg(all(target_os = "macos", feature = "macos"))]
pub mod objc2_macos {
    // macOS clipboard using objc2 NSPasteboard APIs.
    // Uses objc2 runtime messaging with NSPasteboard, NSPasteboardItem, and NSArray.

    use super::super::clipboard::{ClipboardContent, RichClipboardBackend};
    // `read_plain_text` returns `compat::String`, which under `mini` is
    // `alloc::string::String` — not the prelude's, because `#![no_std]` removes
    // that prelude. The typed read returns `Vec<u8>`, so `Vec` comes from the same
    // bridge. `CStr::to_string_lossy` resolves inherently, so its name needs no import.
    use crate::compat::{String, Vec};
    use objc2::class;
    use objc2::msg_send;
    use objc2::runtime::AnyObject;
    use objc2_foundation::{NSData, NSString};

    /// The pasteboard type name for one of this crate's MIME spellings.
    ///
    /// `text/plain` and `text/html` are the crate's MIME names; `NSPasteboard` calls the same two
    /// channels by their UTIs. Every other type — including an application-defined one — is used
    /// verbatim, which is what makes a custom type negotiable by name (feedback §十一).
    fn pasteboard_type_name(content_type: &str) -> &str {
        match content_type {
            "text/plain" => "public.utf8-plain-text",
            "text/html" => "public.html",
            other => other,
        }
    }

    /// macOS clipboard backend using objc2 NSPasteboard bindings.
    pub struct MacOsObjc2Clipboard;

    /// Whether the current thread is the AppKit main thread.
    ///
    /// `NSPasteboard` is a window-server singleton, so the same rule the cocoa backend applies
    /// (see `clipboard_native::macos`) applies here: the thread that may touch it is the one the
    /// app was started on. The check is what keeps this backend from turning a call from a worker
    /// thread into an AppKit access off the main thread; the caller then gets `false` / `None`,
    /// which is the honest "no host clipboard from here" answer, and its own record is the
    /// fallback.
    pub fn on_main_thread() -> bool {
        objc2::MainThreadMarker::new().is_some()
    }

    /// The general pasteboard's change counter, or `0` off the main thread.
    ///
    /// `NSPasteboard.changeCount` increments on every write by any process, which is the same
    /// signal the clipboard-manager pattern polls (BLUE28 B28.22).
    pub fn generation() -> u64 {
        if !on_main_thread() {
            return 0;
        }
        // SAFETY: the pasteboard is an AppKit singleton read from the main thread; `changeCount`
        // is a scalar accessor.
        unsafe {
            let pb: *mut AnyObject = msg_send![class!(NSPasteboard), generalPasteboard];
            let count: i64 = msg_send![pb, changeCount];
            count.max(0) as u64
        }
    }

    /// Puts `text` on the general pasteboard as plain text, and reports the system write.
    ///
    /// A thin wrapper over [`RichClipboardBackend::set_contents`] so that the text path and the
    /// rich path are the *same* code: two implementations of "write text to the clipboard" is
    /// precisely the drift this crate's principles forbid.
    pub fn write_text(text: &str) -> bool {
        if !on_main_thread() {
            return false;
        }
        RichClipboardBackend::set_contents(
            &MacOsObjc2Clipboard,
            ClipboardContent::Text(text.into()),
        )
    }

    /// The general pasteboard's plain text, or `None` when it holds none.
    pub fn read_text() -> Option<String> {
        if !on_main_thread() {
            return None;
        }
        // SAFETY: FFI transition inside `catch_unwind`; `on_main_thread` was checked above and any panic is contained.
        let result = std::panic::catch_unwind(|| unsafe {
            let pb: *mut AnyObject = msg_send![class!(NSPasteboard), generalPasteboard];
            MacOsObjc2Clipboard::read_plain_text(pb)
        });
        result.unwrap_or(None)
    }

    impl MacOsObjc2Clipboard {
        /// Get the general pasteboard and clear its contents.
        ///
        /// # Safety
        /// Must run on AppKit main thread; `msg_send!` requires the receiver to stay live for the call.
        unsafe fn prepare_pasteboard() -> *mut AnyObject {
            let pb: *mut AnyObject = msg_send![class!(NSPasteboard), generalPasteboard];
            let _: i64 = msg_send![pb, clearContents];
            pb
        }

        /// Read plain text from NSPasteboard.
        ///
        /// # Safety
        /// `pb` must be a live `NSPasteboard` obtained on the calling (main) thread.
        unsafe fn read_plain_text(pb: *mut AnyObject) -> Option<String> {
            let items: *mut AnyObject = msg_send![pb, pasteboardItems];
            let count: usize = msg_send![items, count];
            if count == 0 {
                return None;
            }
            let item: *mut AnyObject = msg_send![items, objectAtIndex: 0u64];
            let type_str = NSString::from_str("public.utf8-plain-text");
            let str_id: *mut AnyObject = msg_send![item, stringForType: &*type_str];
            if str_id.is_null() {
                return None;
            }
            let c_str: *const std::os::raw::c_char = msg_send![str_id, UTF8String];
            if c_str.is_null() {
                return None;
            }
            Some(std::ffi::CStr::from_ptr(c_str).to_string_lossy().into_owned())
        }
    }

    impl RichClipboardBackend for MacOsObjc2Clipboard {
        fn set_contents(&self, content: ClipboardContent) -> bool {
            if !on_main_thread() {
                log::debug!(
                    "[macOS objc2 clipboard] refusing a write off the AppKit main thread; the \
                     caller's own record is the fallback"
                );
                return false;
            }
            // SAFETY: FFI transition inside `catch_unwind`; the enclosing method checks thread affinity and contains any panic.
            let result = std::panic::catch_unwind(|| unsafe {
                let Some(pb) = super::prepare_supported_clipboard_content(&content, || {
                    Self::prepare_pasteboard()
                }) else {
                    return false;
                };

                match &content {
                    ClipboardContent::Text(text) => {
                        let item: *mut AnyObject = msg_send![class!(NSPasteboardItem), alloc];
                        let item: *mut AnyObject = msg_send![item, init];
                        let ns_string = NSString::from_str(text);
                        let ns_type = NSString::from_str("public.utf8-plain-text");
                        let success: bool =
                            msg_send![item, setString: &*ns_string, forType: &*ns_type];
                        if success {
                            // The item must be written, not the bare string: `writeObjects:` takes an
                            // array of `NSPasteboardItem`s, and passing a string wrote nothing. The
                            // return value is the actual system write, which is henceforth the success
                            // answer — a built item is not a delivered one.
                            let arr: *mut AnyObject =
                                msg_send![class!(NSArray), arrayWithObject: item];
                            let written: bool = msg_send![pb, writeObjects: arr];
                            written
                        } else {
                            false
                        }
                    }
                    ClipboardContent::Html { html, plain } => {
                        let item: *mut AnyObject = msg_send![class!(NSPasteboardItem), alloc];
                        let item: *mut AnyObject = msg_send![item, init];

                        let ns_html = NSString::from_str(html);
                        let ns_html_type = NSString::from_str("public.html");
                        let html_ok: bool =
                            msg_send![item, setString: &*ns_html, forType: &*ns_html_type];

                        let ns_plain = NSString::from_str(plain);
                        let ns_plain_type = NSString::from_str("public.utf8-plain-text");
                        let plain_ok: bool =
                            msg_send![item, setString: &*ns_plain, forType: &*ns_plain_type];

                        if html_ok || plain_ok {
                            // See the `Text` arm: write the prepared `item` (not the raw strings) and
                            // report the system write's own result.
                            let arr: *mut AnyObject =
                                msg_send![class!(NSArray), arrayWithObject: item];
                            let written: bool = msg_send![pb, writeObjects: arr];
                            written
                        } else {
                            false
                        }
                    }
                    // An application-defined type travels as `NSData` under its own pasteboard type
                    // name, verbatim.
                    //
                    // # Why this arm does not use the `NSPasteboardItem`/`writeObjects:` pair
                    //
                    // The item API validates the type as a **UTI** and refuses an application MIME
                    // name (`application/vnd.example.nodes+json` has no UTI syntax). The pasteboard's
                    // own `declareTypes:owner:`/`setData:forType:` pair accepts an arbitrary type
                    // string and round-trips it — the same mechanism the cocoa arm documents.
                    ClipboardContent::Custom { content_type, data } => {
                        let ty = NSString::from_str(content_type);
                        let types: *mut AnyObject =
                            msg_send![class!(NSArray), arrayWithObject: &*ty];
                        let _: i64 = msg_send![pb, declareTypes: types, owner: std::ptr::null_mut::<AnyObject>()];
                        let ns_data = NSData::with_bytes(data);
                        let set_ok: bool = msg_send![pb, setData: &*ns_data, forType: &*ty];
                        set_ok
                    }
                    other => {
                        log::warn!(
                            "[macOS objc2 clipboard] {} is not carried by this backend; the write \
                             is reported as refused rather than pretended",
                            other.content_type()
                        );
                        false
                    }
                }
            });
            result.unwrap_or(false)
        }

        fn get_contents(&self) -> Option<ClipboardContent> {
            if !on_main_thread() {
                return None;
            }
            // SAFETY: FFI transition inside `catch_unwind`; the enclosing method checks thread affinity and contains any panic.
            let result = std::panic::catch_unwind(|| unsafe {
                let pb: *mut AnyObject = msg_send![class!(NSPasteboard), generalPasteboard];
                let items: *mut AnyObject = msg_send![pb, pasteboardItems];
                let count: usize = msg_send![items, count];
                if count == 0 {
                    return None;
                }
                let item: *mut AnyObject = msg_send![items, objectAtIndex: 0u64];

                // Try HTML first
                let html_type = NSString::from_str("public.html");
                let html_id: *mut AnyObject = msg_send![item, stringForType: &*html_type];
                if !html_id.is_null() {
                    let c_str: *const std::os::raw::c_char = msg_send![html_id, UTF8String];
                    if !c_str.is_null() {
                        let html = std::ffi::CStr::from_ptr(c_str).to_string_lossy().into_owned();
                        let plain = Self::read_plain_text(pb).unwrap_or_default();
                        return Some(ClipboardContent::Html { html, plain });
                    }
                }

                // Fall back to plain text
                Self::read_plain_text(pb).map(ClipboardContent::Text)
            });
            result.unwrap_or(None)
        }

        fn has_format(&self, content_type: &str) -> bool {
            if !on_main_thread() {
                return false;
            }
            // SAFETY: FFI transition inside `catch_unwind`; the enclosing method checks thread affinity and contains any panic.
            let result = std::panic::catch_unwind(|| unsafe {
                let pb: *mut AnyObject = msg_send![class!(NSPasteboard), generalPasteboard];
                let ns_type = NSString::from_str(pasteboard_type_name(content_type));
                let arr: *mut AnyObject = msg_send![class!(NSArray), arrayWithObject: &*ns_type];
                let available: *mut AnyObject = msg_send![pb, availableTypeFromArray: arr];
                !available.is_null()
            });
            result.unwrap_or(false)
        }

        /// Reads by type directly, rather than from [`Self::get_contents`].
        ///
        /// Mirrors the cocoa backend's override: the two fixed byte-oriented kinds are read through
        /// their pasteboard UTIs, while every other type goes through the pasteboard's own
        /// `dataForType:`, which carries an arbitrary type string verbatim.
        fn get_contents_for_type(&self, content_type: &str) -> Option<Vec<u8>> {
            if !on_main_thread() {
                return None;
            }
            // SAFETY: FFI transition inside `catch_unwind`; the enclosing method checks thread affinity and contains any panic.
            let result = std::panic::catch_unwind(|| unsafe {
                let pb: *mut AnyObject = msg_send![class!(NSPasteboard), generalPasteboard];
                match content_type {
                    "text/plain" => Self::read_plain_text(pb).map(String::into_bytes),
                    "text/html" => {
                        let items: *mut AnyObject = msg_send![pb, pasteboardItems];
                        let count: usize = msg_send![items, count];
                        if count == 0 {
                            return None;
                        }
                        let item: *mut AnyObject = msg_send![items, objectAtIndex: 0u64];
                        let html_type = NSString::from_str("public.html");
                        let html_id: *mut AnyObject = msg_send![item, stringForType: &*html_type];
                        if html_id.is_null() {
                            return None;
                        }
                        let c_str: *const std::os::raw::c_char = msg_send![html_id, UTF8String];
                        if c_str.is_null() {
                            return None;
                        }
                        Some(
                            std::ffi::CStr::from_ptr(c_str)
                                .to_string_lossy()
                                .into_owned()
                                .into_bytes(),
                        )
                    }
                    other => {
                        let ns_type = NSString::from_str(other);
                        let data: *mut AnyObject = msg_send![pb, dataForType: &*ns_type];
                        if data.is_null() {
                            return None;
                        }
                        let len: usize = msg_send![data, length];
                        // objc2 checks the selector's return encoding (`-[NSData bytes]` returns
                        // `const void *`, `^v`), so the declared type must be `*const c_void` and
                        // the cast to a byte pointer happens here.
                        let bytes: *const std::os::raw::c_void = msg_send![data, bytes];
                        if bytes.is_null() {
                            return None;
                        }
                        // `NSData`'s buffer is valid for the object's lifetime, which is this
                        // call's; the bytes are copied out before it is released.
                        Some(std::slice::from_raw_parts(bytes as *const u8, len).to_vec())
                    }
                }
            });
            result.unwrap_or(None)
        }
    }
}

// ── Linux clipboard (session-local store) ──

/// Linux clipboard backend (session-local store).
///
/// # Why `set_contents` returns `false`
///
/// Native Linux clipboard access needs a live desktop session (GTK / Wayland data-device / X11
/// selections), which this build tree does not link. The store below is genuinely useful **within
/// one process** — it round-trips text, HTML and images — but it never reaches the system clipboard,
/// so claiming success would be exactly the "reported success for something that did not happen"
/// failure rules #41/#53 forbid. `set_contents` therefore stores the value (so a same-process
/// `get_contents` works) and returns `false`, and no `Platform` backend returns this type from
/// `clipboard_backend()`. A real GTK/Wayland path can replace it without changing the contract.
#[cfg(unix_desktop)]
pub mod linux {

    use super::super::clipboard::{ClipboardContent, RichClipboardBackend};
    use crate::compat::{lock, Mutex};

    /// Session-local clipboard store for Linux.
    #[derive(Debug, Default)]
    pub struct LinuxClipboard {
        content: Mutex<Option<ClipboardContent>>,
    }

    impl LinuxClipboard {
        /// Create a new empty Linux clipboard backend.
        pub fn new() -> Self {
            Self::default()
        }
    }

    impl RichClipboardBackend for LinuxClipboard {
        fn set_contents(&self, content: ClipboardContent) -> bool {
            // Stored for same-process reads, but this is not the system clipboard.
            *lock(&self.content) = Some(content);
            false
        }

        fn get_contents(&self) -> Option<ClipboardContent> {
            lock(&self.content).clone()
        }

        fn has_format(&self, content_type: &str) -> bool {
            lock(&self.content).as_ref().is_some_and(|c| c.content_type() == content_type)
        }
    }
}

// ── WASM clipboard (session-local store) ──

/// WASM/WebAssembly clipboard backend (session-local store).
///
/// The browser `navigator.clipboard` API is entirely Promise-based, so it cannot be driven from the
/// synchronous trait methods without blocking the event loop. This store is fully functional within
/// a single WASM session but never touches the browser clipboard, so — like the Linux store above —
/// `set_contents` returns `false` rather than claiming a system-clipboard write that did not happen.
#[cfg(feature = "wasm")]
pub mod wasm {
    use super::super::clipboard::{ClipboardContent, RichClipboardBackend};
    use crate::compat::{lock, Mutex};

    /// Session-local clipboard store for WASM.
    #[derive(Debug, Default)]
    pub struct WasmClipboard {
        content: Mutex<Option<ClipboardContent>>,
    }

    impl WasmClipboard {
        /// Create a new empty WASM clipboard backend.
        pub fn new() -> Self {
            Self::default()
        }
    }

    impl RichClipboardBackend for WasmClipboard {
        fn set_contents(&self, content: ClipboardContent) -> bool {
            // Stored for same-session reads, but this is not the browser clipboard.
            *lock(&self.content) = Some(content);
            false
        }

        fn get_contents(&self) -> Option<ClipboardContent> {
            lock(&self.content).clone()
        }

        fn has_format(&self, content_type: &str) -> bool {
            lock(&self.content).as_ref().is_some_and(|c| c.content_type() == content_type)
        }
    }
}
