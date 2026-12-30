// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

#![cfg(all(feature = "desktop", not(target_arch = "wasm32")))]

use std::sync::atomic::AtomicBool;
use std::sync::{Barrier, OnceLock};

use rust_widgets::platform::{self, main_thread, stop, Platform};

struct BlockingRefusal {
    backend: platform::android::AndroidPlatform,
    entered: Barrier,
    resume: Barrier,
}

struct BlockingReturn {
    backend: platform::android::AndroidPlatform,
    running: AtomicBool,
    entered: Barrier,
    resume: Barrier,
}

impl Platform for BlockingReturn {
    fn backend_name(&self) -> &'static str {
        "blocking-return-test"
    }

    fn family(&self) -> rust_widgets::core::PlatformFamily {
        self.backend.family()
    }

    fn init(&self) {
        self.backend.init();
    }

    fn run(&self) {
        let _session = main_thread::begin_session(&self.running).expect("session must start");
        self.entered.wait();
        self.resume.wait();
    }

    fn quit(&self) -> bool {
        main_thread::end_session(&self.running)
    }

    fn create_window(&self, title: &str, x: i32, y: i32, width: u32, height: u32) -> u64 {
        self.backend.create_window(title, x, y, width, height)
    }
}

impl Platform for BlockingRefusal {
    fn backend_name(&self) -> &'static str {
        "blocking-refusal-test"
    }

    fn family(&self) -> rust_widgets::core::PlatformFamily {
        self.backend.family()
    }

    fn init(&self) {
        self.backend.init();
    }

    fn run(&self) {
        self.backend.run();
    }

    fn quit(&self) -> bool {
        self.entered.wait();
        self.resume.wait();
        false
    }

    fn create_window(&self, title: &str, x: i32, y: i32, width: u32, height: u32) -> u64 {
        self.backend.create_window(title, x, y, width, height)
    }
}

#[test]
fn repeated_quit_after_a_session_ends_before_its_first_frame_is_not_replayed() {
    static BACKEND: OnceLock<platform::android::AndroidPlatform> = OnceLock::new();
    let backend = BACKEND.get_or_init(platform::android::AndroidPlatform::new);
    platform::with_platform(backend, || {
        assert!(!platform::quit(), "a pre-session request has no reader yet");
        assert!(stop::take(), "a pre-session request must remain pending");

        let running = AtomicBool::new(false);
        let session = main_thread::begin_session(&running).expect("session must start");
        assert!(main_thread::end_session(&running), "session must end before its first frame");
        assert!(platform::quit(), "a repeated stop is idempotent");
        assert!(!stop::is_requested(), "a repeated stop must not end the next session");
        drop(session);
    });

    static REFUSING: OnceLock<BlockingRefusal> = OnceLock::new();
    let refusing = REFUSING.get_or_init(|| BlockingRefusal {
        backend: platform::android::AndroidPlatform::new(),
        entered: Barrier::new(2),
        resume: Barrier::new(2),
    });
    let running = AtomicBool::new(false);
    let session = main_thread::begin_session(&running).expect("session must start");
    let requester = std::thread::spawn(|| platform::with_platform(refusing, platform::quit));
    refusing.entered.wait();
    assert!(main_thread::end_session(&running));
    refusing.resume.wait();
    requester.join().expect("requester must return");
    assert!(!stop::is_requested(), "a delayed refusal must not stop the next session");
    drop(session);

    let session = main_thread::begin_session(&running).expect("session must start");
    stop::request();
    assert!(main_thread::end_session(&running));
    assert!(!stop::is_requested(), "a request for the ending session must be consumed");
    stop::request();
    let next = main_thread::begin_session(&running).expect("next session must start");
    assert!(stop::take(), "a request after the boundary belongs to the next session");
    drop(next);
    drop(session);

    static RETURNING: OnceLock<BlockingReturn> = OnceLock::new();
    let returning = RETURNING.get_or_init(|| BlockingReturn {
        backend: platform::android::AndroidPlatform::new(),
        running: AtomicBool::new(false),
        entered: Barrier::new(2),
        resume: Barrier::new(2),
    });
    let old_loop = std::thread::spawn(|| platform::with_platform(returning, platform::run));
    returning.entered.wait();
    assert!(returning.quit());
    stop::request();
    returning.resume.wait();
    old_loop.join().expect("old loop must return");
    assert!(stop::take(), "old run cleanup must not consume the next session's request");
}
