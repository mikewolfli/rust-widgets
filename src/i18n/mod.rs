// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! i18n module - internationalization support with hot reload
//!
//! # Example
//!
//! ```rust
//! use rust_widgets::i18n::I18nManager;
//!
//! // Create an i18n manager
//! let mut manager = I18nManager::new();
//!
//! // Translate a key (returns the key itself if no translation found)
//! let greeting = manager.translate("hello");
//! assert_eq!(greeting, "hello");
//!
//! // Load translations from a JSON file
//! // manager.load_translations("path/to/en.json").unwrap();
//! ```
//!
//! # Reachability
//!
//! **State:** Production callers: `src/widget/base.rs:1378` (`crate::translate_key`, the
//! capability-correct entry point behind built-in tooltips), `src/widget/dialog/file_dialog.rs:28`
//! (`crate::i18n::RetranslatorHandle`, and `tr!()` at line 79 for built-in strings),
//! `src/platform/profile.rs:586` (`crate::i18n::init`).
mod global;
mod macros;
mod manager;
mod options;
// File-based tests need `tempfile`, which is unavailable on wasm32 (no FS).
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
mod types;
mod watcher;
pub use global::{
    check_and_reload_all, current_language, get_manager, init, init_with_options,
    language_generation, on_language_changed, register_retranslator, retranslate, set_language,
    translate, translate_into, translate_into_with_args, translate_into_with_context,
    translate_into_with_typed_args, translate_with_args, translate_with_context,
    translate_with_typed_args, RetranslatorHandle,
};
#[cfg(test)]
pub(crate) use global::{global_i18n_test_lock, init_call_count, GLOBAL_I18N};
pub use manager::{
    format_integer, format_number, interpolate_into, interpolate_typed_into, number_format_for,
    I18nManager, NumberFormat, PlaceholderArgument,
};
pub use options::{system_language, InitOptions, InitReport};
pub use types::{KeyAudit, LanguageChanged, ReloadEvent, Translation, TranslationFile};
pub use watcher::{
    disable_global_hot_reload, enable_global_hot_reload, pump_hot_reload, HOT_RELOAD_ENV_VAR,
};
pub use watcher::{init_with_hot_reload, process_reload_events, I18nFileWatcher};
