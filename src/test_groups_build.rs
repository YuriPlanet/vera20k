// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Build script of the crates split from the engine and the client
//! (`src/<module>/Cargo.toml`, `src/sim/<subcrate>/Cargo.toml`,
//! `src/app/<subcrate>/Cargo.toml`): their test group cfgs.

#[path = "test_group_cfgs.rs"]
mod test_group_cfgs;

fn main() {
    let manifest_dir = std::path::PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"),
    );
    let mut dir = manifest_dir.as_path();
    let mut prefix = String::new();
    while !dir.join("test_group_cfgs.rs").is_file() {
        dir = dir
            .parent()
            .expect("ancestor directory containing test_group_cfgs.rs");
        prefix.push_str("../");
    }
    println!("cargo::rerun-if-changed={prefix}test_groups_build.rs");
    println!("cargo::rerun-if-changed={prefix}test_group_cfgs.rs");
    test_group_cfgs::emit();
}
