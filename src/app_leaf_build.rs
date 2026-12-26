// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Build script of `vera20k-app-leaf` (`src/app/leaf/Cargo.toml`): the test
//! group cfgs, the client package version (`VERA20K_VERSION`), the startup
//! splash's source location (`VERA20K_SOURCE`), and the sprite atlas's
//! `picture_budget` cfg.

#[path = "test_group_cfgs.rs"]
mod test_group_cfgs;

fn main() {
    println!("cargo::rerun-if-changed=../../app_leaf_build.rs");
    println!("cargo::rerun-if-changed=../../test_group_cfgs.rs");
    test_group_cfgs::emit();
    client_version();
    source_location();
    picture_budget();
}

/// Read the client package version from the root `Cargo.toml` so release
/// workflows keep their literal `version = "..."` there while leaf modules
/// (`mods`, `lobby_http`) report the exact game version.
fn client_version() {
    let manifest_dir =
        std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let root_manifest = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .and_then(|p| p.parent())
        .expect("src/app/leaf sits three levels below workspace root")
        .join("Cargo.toml");
    println!("cargo::rerun-if-changed={}", root_manifest.display());
    let text = std::fs::read_to_string(&root_manifest).expect("read root Cargo.toml");
    let mut in_package = false;
    let mut version = None;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_package = trimmed == "[package]";
            continue;
        }
        if in_package
            && let Some(rest) = trimmed.strip_prefix("version")
            && let Some(rest) = rest.trim_start().strip_prefix('=')
        {
            let value = rest.trim().trim_matches('"');
            if !value.is_empty() {
                version = Some(value.to_owned());
                break;
            }
        }
    }
    let version = version.expect("root Cargo.toml declares [package] version");
    println!("cargo::rustc-env=VERA20K_VERSION={version}");
}

/// Matches `build.rs::source_location` for `startup_splash`.
fn source_location() {
    println!("cargo::rerun-if-env-changed=VERA20K_COMMIT");
    let commit = std::env::var("VERA20K_COMMIT")
        .unwrap_or_default()
        .trim()
        .to_owned();
    let source = if commit.is_empty() {
        "github.com/YuriPlanet/vera20k".to_owned()
    } else {
        format!("github.com/YuriPlanet/vera20k/tree/{commit}")
    };
    println!("cargo::rustc-env=VERA20K_SOURCE={source}");
}

/// Matches `build.rs` and `render_build.rs` for `picture_budget`.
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
