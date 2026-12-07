// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Build script of the crates split from the engine and the client
//! (`src/<module>/Cargo.toml`): their test group cfgs.

#[path = "test_group_cfgs.rs"]
mod test_group_cfgs;

fn main() {
    println!("cargo::rerun-if-changed=../test_groups_build.rs");
    println!("cargo::rerun-if-changed=../test_group_cfgs.rs");
    test_group_cfgs::emit();
}
