// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Build script of `vera20k-util` (`src/util/Cargo.toml`): the test group cfgs
//! and the game's version.

#[path = "test_group_cfgs.rs"]
mod test_group_cfgs;

fn main() {
    println!("cargo::rerun-if-changed=../util_build.rs");
    println!("cargo::rerun-if-changed=../test_group_cfgs.rs");
    test_group_cfgs::emit();

    // `util::version::GAME_VERSION` is the game's version: the client
    // package's, in the checkout's root manifest, which the release workflow
    // reads and raises. This crate's own package version is its own.
    println!("cargo::rerun-if-changed=../../Cargo.toml");
    let manifest = std::fs::read_to_string("../../Cargo.toml").expect("read the root manifest");
    let version = package_version(&manifest).expect("the root manifest names a [package] version");
    println!("cargo::rustc-env=VERA20K_GAME_VERSION={version}");

    // The UCRT import library otherwise satisfies the executable's
    // `_seh_filter_exe` reference before the rlib object defining the override
    // is pulled in; root the symbol for Windows test binaries.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        let symbol = if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("x86") {
            "__seh_filter_exe"
        } else {
            "_seh_filter_exe"
        };
        println!("cargo::rustc-link-arg=/include:{symbol}");
        if std::env::var("CARGO_CFG_TARGET_FEATURE")
            .is_ok_and(|features| features.split(',').any(|feature| feature == "crt-static"))
        {
            // Static UCRT's exception_filter.obj also defines the override and is
            // still pulled in for its signal tables. Keep the first definition
            // (this crate's) instead of failing the link with a duplicate symbol.
            println!("cargo::rustc-link-arg=/force:multiple");
        }
    }
}

/// The `version` of a manifest's `[package]` table.
fn package_version(manifest: &str) -> Option<&str> {
    let mut package = false;
    for line in manifest.lines().map(str::trim) {
        if line.starts_with('[') {
            package = line == "[package]";
        } else if package && let Some(rest) = line.strip_prefix("version") {
            let value = rest.trim_start().strip_prefix('=')?.trim();
            return value.strip_prefix('"')?.strip_suffix('"');
        }
    }
    None
}
