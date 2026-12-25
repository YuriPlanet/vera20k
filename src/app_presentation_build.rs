// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Build script of `vera20k-app-presentation` (`src/app/presentation_layer/Cargo.toml`):
//! emits only the crate's test-group cfgs so edits outside the presentation layer
//! never rerun this build script or recompile the crate.

#[path = "test_group_cfgs.rs"]
mod test_group_cfgs;

fn main() {
    println!("cargo::rerun-if-changed=../../app_presentation_build.rs");
    println!("cargo::rerun-if-changed=../../test_group_cfgs.rs");
    picture_budget();
    test_group_cfgs::emit();
}

/// Matches `build.rs`, `render_build.rs`, and `app_leaf_build.rs` for `picture_budget`.
fn picture_budget() {
    println!("cargo::rustc-check-cfg=cfg(picture_budget)");
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").expect("Cargo sets target OS");
    let browser = std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32")
        && target_os == "unknown"
        && std::env::var_os("CARGO_FEATURE_WASM").is_some();
    if browser || target_os == "android" || target_os == "horizon" {
        println!("cargo::rustc-cfg=picture_budget");
    }
}
