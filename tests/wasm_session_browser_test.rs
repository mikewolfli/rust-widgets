// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

#![cfg(all(target_arch = "wasm32", feature = "wasm"))]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use rust_widgets::platform::main_thread::schedule_in;
use rust_widgets::platform::wasm::WasmPlatform;
use rust_widgets::platform::Platform;
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::*;

wasm_bindgen_test_configure!(run_in_browser);

struct DropFlag(Arc<AtomicBool>);

impl Drop for DropFlag {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

async fn wait_for_frames() {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        web_sys::window()
            .expect("browser window")
            .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 300)
            .expect("frame wait timer");
    });
    JsFuture::from(promise).await.expect("frame wait must resolve");
}

#[wasm_bindgen_test(async)]
async fn raf_session_stops_once_and_keeps_the_next_sessions_work() {
    let frame = js_sys::Promise::new(&mut |resolve, _| {
        web_sys::window()
            .expect("browser window")
            .request_animation_frame(&resolve)
            .expect("browser must accept RAF");
    });
    JsFuture::from(frame).await.expect("browser RAF must fire");
    let backend = Arc::new(WasmPlatform::new());
    backend.run();

    let first = Arc::new(AtomicBool::new(false));
    let first_flag = Arc::clone(&first);
    schedule_in(Duration::ZERO, move || first_flag.store(true, Ordering::SeqCst));
    wait_for_frames().await;
    assert!(
        first.load(Ordering::SeqCst),
        "RAF must continue after run returns; loop ticked: {}",
        rust_widgets::platform::stop::loop_has_ticked()
    );

    let old = Arc::new(AtomicBool::new(false));
    let old_flag = Arc::clone(&old);
    let dropped = Arc::new(AtomicBool::new(false));
    let drop_flag = DropFlag(Arc::clone(&dropped));
    schedule_in(Duration::from_secs(60), move || {
        drop(drop_flag);
        old_flag.store(true, Ordering::SeqCst);
    });
    assert!(backend.quit());
    assert!(dropped.load(Ordering::SeqCst), "quitting must drop unstarted delayed work");
    let next = Arc::new(AtomicBool::new(false));
    let next_flag = Arc::clone(&next);
    schedule_in(Duration::ZERO, move || next_flag.store(true, Ordering::SeqCst));
    assert!(backend.quit());
    backend.run();
    wait_for_frames().await;
    assert!(next.load(Ordering::SeqCst), "the restarted RAF must run new work");
    assert!(!old.load(Ordering::SeqCst), "the old session's delayed work must be cancelled");

    let stopped_in_frame = Arc::new(AtomicBool::new(false));
    let stopped_flag = Arc::clone(&stopped_in_frame);
    let callback_backend = Arc::clone(&backend);
    schedule_in(Duration::ZERO, move || {
        assert!(callback_backend.quit());
        stopped_flag.store(true, Ordering::SeqCst);
    });
    wait_for_frames().await;
    assert!(stopped_in_frame.load(Ordering::SeqCst), "a frame must be able to stop itself");

    let restarted = Arc::new(AtomicBool::new(false));
    let restarted_flag = Arc::clone(&restarted);
    schedule_in(Duration::ZERO, move || restarted_flag.store(true, Ordering::SeqCst));
    backend.run();
    wait_for_frames().await;
    assert!(restarted.load(Ordering::SeqCst), "restart after a frame-local stop must work");
    assert!(backend.quit());
}
