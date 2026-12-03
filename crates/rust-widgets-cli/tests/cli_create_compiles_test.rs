// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! B32-S4-04: the five `rwui create` artifacts must **compile**, not merely exist.
//!
//! `cli_create_test.rs` proves the command writes the documented file set for every profile and
//! that the manifest names its profile. That is a text assertion, and the failure this item exists
//! to prevent is a text that reads correctly and does not build: the generated `app.rs` calls the
//! `create_*` family, which `mini` and `embedded` gate out in part, and a `&str` passed where
//! `alloc_frugal` has no standard prelude is an error only the compiler sees.
//!
//! So each case runs `cargo check` in the generated crate, against the profile the manifest
//! declares — the same method (and the same argument) as `tests/generator_output_compiles_test.rs`.
//!
//! # Cost, and why this is `#[ignore]`
//!
//! Five real crates compile a path dependency on this one. A shared `CARGO_TARGET_DIR` under the
//! workspace `target/` keeps the registry and the dependency builds for the next run, but a cold
//! first run is minutes. `tools/check_cli_create_output_compiles.sh` runs this file; the normal
//! suite skips it so an edit does not pay for it.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn rwui(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rwui")).args(args).output().expect("rwui must run")
}

fn code(output: &Output) -> i32 {
    output.status.code().unwrap_or(-1)
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// A scratch directory unique to this test, removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("rwui-compile-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("scratch dir");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The workspace root: this crate is `crates/rust-widgets-cli`, so two levels up.
fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").canonicalize().expect("workspace")
}

#[test]
#[ignore = "compiles five generated crates; run by tools/check_cli_create_output_compiles.sh"]
fn every_profile_artifact_compiles() {
    let root = workspace_root();
    let scratch = Scratch::new("profiles");
    // One target directory for all five, so the dependency graph is built once per profile rather
    // than once per test run from cold.
    let target_dir = root.join("target").join("rwui-create-compile");
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| String::from("cargo"));

    for profile in ["desktop", "tablet", "mobile", "embedded", "mini"] {
        let name = format!("demo_{profile}");
        let created = rwui(&[
            "create",
            &name,
            "--profile",
            profile,
            "-o",
            scratch.path().to_str().expect("scratch is utf8"),
            "--rust-widgets-path",
            root.to_str().expect("workspace is utf8"),
        ]);
        assert_eq!(code(&created), 0, "{profile}: create failed: {}", stderr(&created));

        let project = scratch.path().join(&name);
        assert!(project.join("Cargo.toml").is_file(), "{profile}: no manifest was written");

        let checked = Command::new(&cargo)
            .current_dir(&project)
            .env("CARGO_TARGET_DIR", &target_dir)
            // Offline: a path dependency plus the registry cache the workspace already built.
            // Reaching the network from a test would make the gate depend on connectivity.
            .args(["check", "--quiet", "--offline"])
            .output()
            .expect("cargo check must run");
        assert!(
            checked.status.success(),
            "{profile}: the generated project does not compile:\n{}",
            stderr(&checked)
        );
    }
}
