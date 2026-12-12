// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Build script of `vera20k-app-tactical-capture`
//! (`src/app/tactical_capture_layer/Cargo.toml`): emits only the crate's
//! test-group cfgs so edits outside the tactical-capture layer never rerun
//! this build script or recompile the crate.

#[path = "test_group_cfgs.rs"]
mod test_group_cfgs;

fn main() {
    println!("cargo::rerun-if-changed=../../app_tactical_capture_build.rs");
    println!("cargo::rerun-if-changed=../../test_group_cfgs.rs");
    test_group_cfgs::emit();
}
