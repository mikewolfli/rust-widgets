// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

#![cfg(all(
    stripped_widgets,
    not(alloc_frugal),
    any(feature = "desktop", feature = "jni", feature = "mobile-api")
))]

use rust_widgets::bindings::{rw_error_code, rw_get_widget_property, rw_set_widget_property};
use rust_widgets::error::ErrorId;
use std::ffi::CString;

#[test]
fn stripped_property_access_returns_an_explicit_error() {
    let name = CString::new("text").unwrap();
    let mut kind = -1;
    let mut number = -1;
    let mut text = std::ptr::null_mut();

    // SAFETY: name is NUL-terminated and the output pointers address live local values.
    unsafe {
        assert!(!rw_get_widget_property(1, name.as_ptr(), &mut kind, &mut number, &mut text));
        assert_eq!(rw_error_code(0), ErrorId::UNSUPPORTED_OPERATION.0);
        assert_eq!((kind, number, text), (-1, -1, std::ptr::null_mut()));
        assert!(!rw_set_widget_property(1, name.as_ptr(), 0, 0, std::ptr::null()));
        assert_eq!(rw_error_code(0), ErrorId::UNSUPPORTED_OPERATION.0);
    }
}
