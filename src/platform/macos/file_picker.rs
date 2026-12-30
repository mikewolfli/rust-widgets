// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

// The `cocoa` 0.24 bindings are deprecated in favour of `objc2`, and every deprecated item this
// module names comes from them. That is a deliberate state, not drift: this is the **legacy**
// macOS backend, kept beside `platform/macos_objc2` so a host can choose either (see
// `docs/plans/platform_optional_backends.md`). Migrating these call sites one by one would
// recreate the objc2 backend a second time (principle #101), so the deprecation notices are
// silenced for this module only — never crate-wide, where they still guard new code.
#![allow(deprecated)]
use super::super::{PathFilter, PathPickerError, PathPurpose};
use crate::compat::Vec;
use cocoa::base::{id, nil, BOOL, NO, YES};
// `NSAutoreleasePool` is the trait that provides `autorelease()`: without it the call below does
// not resolve, which is how the first probe compile of this file failed.
use cocoa::foundation::{NSAutoreleasePool, NSString};
use objc::{class, msg_send, sel, sel_impl};

/// `NSModalResponseOK`: what a panel's `runModal` returns when the user accepted.
///
/// Named rather than written as a bare `1` at the comparison, because it is the one number a
/// reader has to know to read the result handling below.
const NS_MODAL_RESPONSE_OK: i64 = 1;

/// Converts filters into the single allowed-extension set AppKit supports.
///
/// `None` means unrestricted; `Some(empty)` means that no files are accepted.
fn allowed_extensions<'a>(
    purpose: &PathPurpose,
    filters: &'a [PathFilter],
) -> Option<Vec<&'a str>> {
    if !matches!(purpose, &PathPurpose::OpenFile | &PathPurpose::SaveFile) || filters.is_empty() {
        return None;
    }

    let mut unrestricted = false;
    let mut extensions = Vec::new();
    for filter in filters {
        for extension in &filter.extensions {
            let extension = extension.trim().trim_start_matches('.');
            if extension == "*" {
                unrestricted = true;
            } else if !extension.is_empty() {
                extensions.push(extension);
            }
        }
    }
    if unrestricted {
        None
    } else {
        Some(extensions)
    }
}

/// Applies the caller's filters to `panel`, as far as AppKit can express them (P-203).
///
/// `allowedFileTypes` is **one** allowed set, not a list of named filters: the panel has no filter
/// dropdown, so the per-filter descriptions cannot be shown and the union of every filter's
/// extensions is the only constraint the panel can enforce. A `*` entry means "every file", so a
/// list containing one leaves the panel unrestricted — narrowing it to the union of the other
/// entries would hide files the caller explicitly allowed.
///
/// A directory chooser ignores filters: `NSOpenPanel` in that mode picks a folder, which has no
/// extension to match.
///
/// # Safety
///
/// Called from [`choose_path_with_filters`] inside its AppKit main-thread block, with a live panel
/// and an autorelease pool in place (the two strings below are autoreleased into it).
unsafe fn apply_filters(panel: id, purpose: &PathPurpose, filters: &[PathFilter]) {
    let Some(extensions) = allowed_extensions(purpose, filters) else {
        return;
    };
    let allowed: id = msg_send![class!(NSMutableArray), array];
    for extension in extensions {
        // `init_str` returns +1; the enclosing pool takes it over.
        let extension = NSString::alloc(nil).init_str(extension).autorelease();
        let _: () = msg_send![allowed, addObject: extension];
    }
    let _: () = msg_send![panel, setAllowedFileTypes: allowed];
}

/// Presents AppKit's file picker and answers with what the user chose.
///
/// # AppKit is main-thread-only
///
/// `-[NSSavePanel runModal]` runs a modal session, which only the main thread may do; from any
/// other thread AppKit raises an Objective-C exception, which Rust cannot catch. That case is
/// reported as [`PathPickerError::Unavailable`]: a caller can ask again from the loop's thread,
/// whereas a raised exception ends the process.
///
/// # What is not claimed
///
/// The returned path is not checked for existence or writability. A save panel legitimately names
/// a file that does not exist yet, and whether this process may open what the user picked is what
/// the caller's own `open`/`create` reports — with the error the OS actually produced.
pub(crate) fn choose_path(
    purpose: PathPurpose,
    title: &str,
) -> Result<Option<std::path::PathBuf>, PathPickerError> {
    choose_path_with_filters(purpose, title, &[])
}

/// [`choose_path`] with the caller's filters offered in the panel (P-203).
///
/// See [`apply_filters`] for what AppKit can and cannot express.
pub(crate) fn choose_path_with_filters(
    purpose: PathPurpose,
    title: &str,
    filters: &[PathFilter],
) -> Result<Option<std::path::PathBuf>, PathPickerError> {
    // SAFETY: every message below is sent from the main thread (checked first, because a modal
    // session off-main raises) to objects AppKit owns for the duration of the call. The title
    // string is autoreleased and only read during `setTitle:`.
    unsafe {
        // The return type is annotated because `msg_send!` infers it from the comparison, and
        // `BOOL` is what the selector answers.
        let on_main_thread: BOOL = msg_send![class!(NSThread), isMainThread];
        if on_main_thread == NO {
            return Err(PathPickerError::Unavailable);
        }
        let panel: id = match purpose {
            // A save panel is the base class; asking for an open panel here would give the user a
            // chooser that cannot name a new file.
            PathPurpose::SaveFile => msg_send![class!(NSSavePanel), savePanel],
            _ => msg_send![class!(NSOpenPanel), openPanel],
        };
        if panel == nil {
            // AppKit answers nil only when it cannot allocate the panel. Reporting it as "no
            // picker on this backend" would send a host to its own fallback list for what is a
            // transient failure, so this is the other error.
            return Err(PathPickerError::Unavailable);
        }
        // An autoreleased `NSString` for the panel title. `init_str` returns +1, so it is handed
        // to the enclosing pool, which AppKit's main thread has.
        let title_object = NSString::alloc(nil).init_str(title).autorelease();
        let _: () = msg_send![panel, setTitle: title_object];
        apply_filters(panel, &purpose, filters);

        match purpose {
            PathPurpose::SelectDirectory => {
                let _: () = msg_send![panel, setCanChooseFiles: NO];
                let _: () = msg_send![panel, setCanChooseDirectories: YES];
            }
            PathPurpose::OpenFile => {
                let _: () = msg_send![panel, setCanChooseFiles: YES];
                let _: () = msg_send![panel, setCanChooseDirectories: NO];
            }
            // A save panel chooses a file by definition; the two flags do not apply to it.
            PathPurpose::SaveFile => {}
        }
        // One path is what `choose_path` answers with, so a panel that allowed many would throw
        // away the rest silently.
        let _: () = msg_send![panel, setAllowsMultipleSelection: NO];

        // Annotated for the same reason as the main-thread check above: `runModal` answers
        // `NSModalResponse`, which is an `NSInteger`.
        let response: i64 = msg_send![panel, runModal];
        if response != NS_MODAL_RESPONSE_OK {
            // Cancel is a complete answer, not a failure: see `PathPickerError`.
            return Ok(None);
        }
        let url: id = msg_send![panel, URL];
        if url == nil {
            return Ok(None);
        }
        let path_object: id = msg_send![url, path];
        if path_object == nil {
            return Ok(None);
        }
        let utf8: *const std::os::raw::c_char = msg_send![path_object, UTF8String];
        if utf8.is_null() {
            return Ok(None);
        }
        // The bytes belong to `NSString`; the path is copied out of them here rather than borrowed,
        // so nothing outlives the panel.
        let text = std::ffi::CStr::from_ptr(utf8).to_string_lossy().into_owned();
        Ok(Some(std::path::PathBuf::from(text)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_file_filter_means_no_appkit_restriction() {
        assert_eq!(allowed_extensions(&PathPurpose::OpenFile, &[]), None);
        assert_eq!(allowed_extensions(&PathPurpose::SelectDirectory, &[]), None);
    }

    #[test]
    fn empty_extensions_remain_an_empty_allowed_set() {
        let filters = [PathFilter { description: "none".into(), extensions: Vec::new() }];
        assert_eq!(allowed_extensions(&PathPurpose::OpenFile, &filters), Some(Vec::new()));
    }

    #[test]
    fn filters_union_extensions_and_wildcard_removes_the_restriction() {
        let filters = [
            PathFilter {
                description: "images".into(),
                extensions: vec![".png".into(), " jpg ".into()],
            },
            PathFilter { description: "text".into(), extensions: vec!["txt".into()] },
        ];
        assert_eq!(
            allowed_extensions(&PathPurpose::OpenFile, &filters),
            Some(vec!["png", "jpg", "txt"])
        );

        let wildcard = [PathFilter { description: "all".into(), extensions: vec!["*".into()] }];
        assert_eq!(allowed_extensions(&PathPurpose::OpenFile, &wildcard), None);
    }

    #[test]
    fn an_off_main_picker_request_is_unavailable_without_opening_a_panel() {
        let result = std::thread::spawn(|| choose_path(PathPurpose::OpenFile, "Choose"))
            .join()
            .expect("worker thread");
        assert_eq!(result, Err(PathPickerError::Unavailable));
    }
}
