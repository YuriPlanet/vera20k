// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

#[path = "src/ice_build.rs"]
mod ice_build;
#[path = "src/app/shell_network_setup/network_build.rs"]
mod network_build;
#[path = "src/util/sha256_hex.rs"]
mod sha256_hex;
#[path = "src/test_group_cfgs.rs"]
mod test_group_cfgs;

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    test_group_cfgs::emit();
    multiplayer_build_identity();
    source_location();

    // Build scripts run on the host; inspect Cargo's target for cross-builds.
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").expect("Cargo sets target OS");
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if let Some(argument) = game_stack_link_arg(&target_os, &target_env) {
        // Only the game needs the larger startup stack. Leave resource tools,
        // tests, libraries and non-Windows targets at their existing defaults.
        println!("cargo::rustc-link-arg-bin=vera20k={argument}");
    }
    // The UCRT import library otherwise satisfies the executable's
    // `_seh_filter_exe` reference before the rlib object defining the
    // unhandled-crash filter override is pulled in.
    if target_os == "windows" && target_env == "msvc" {
        let symbol = if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("x86") {
            "__seh_filter_exe"
        } else {
            "_seh_filter_exe"
        };
        println!("cargo::rustc-link-arg-bin=vera20k=/include:{symbol}");
        if links_crt_statically() {
            // Static UCRT's exception_filter.obj also defines the override and is
            // still pulled in for its signal tables. Keep the first definition
            // (this crate's) instead of failing the link with a duplicate symbol.
            println!("cargo::rustc-link-arg-bin=vera20k=/force:multiple");
        }
    }
    if target_os == "windows" {
        embed_windows_resources();
    }
    // The sprite atlas's picture pages within a byte budget, frames read
    // again when drawn (`render/sprite_atlas_budget.rs`): a browser tab and
    // a phone end the game near a memory limit, and a match keeps showing
    // new types whose pictures would otherwise stay on the GPU for good.
    println!("cargo::rustc-check-cfg=cfg(picture_budget)");
    let browser = std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32")
        && target_os == "unknown"
        && std::env::var_os("CARGO_FEATURE_WASM").is_some();
    if browser || target_os == "android" || target_os == "horizon" {
        println!("cargo::rustc-cfg=picture_budget");
    }
}

/// `VERA20K_NETWORK_BUILD`, which decides with the package version which
/// builds play together (docs/en/Networking.md, "Build check"). A package version
/// alone cannot identify two different development builds. Hash portable
/// source inputs (`network_build::add_source`), never paths on the build
/// machine, retail data, credentials or timestamps. `network_build::add_features`
/// counts enabled features except for test selection and specific platform
/// capabilities that leave multiplayer gameplay unchanged.
fn multiplayer_build_identity() {
    use sha2::{Digest, Sha256};
    use std::path::{Path, PathBuf};
    fn sources(directory: &Path, files: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(directory).expect("read build source directory") {
            let entry = entry.expect("read build source entry");
            let kind = entry.file_type().expect("read build source type");
            if kind.is_dir() {
                sources(&entry.path(), files);
            } else if kind.is_file() && !entry.file_name().to_string_lossy().starts_with('.') {
                // Compiled lookup tables and shader sources are inputs too.
                // Restricting this walk to Rust misses include_bytes!/include_str!.
                files.push(entry.path());
            }
        }
    }
    let root =
        PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("Cargo manifest directory"));
    let mut files = Vec::new();
    for directory in ["src", "services/relay-protocol/src"] {
        println!("cargo::rerun-if-changed={directory}");
        sources(&root.join(directory), &mut files);
    }
    for file in [
        "Cargo.toml",
        "Cargo.lock",
        "src/Cargo.toml",
        "build.rs",
        "services/relay-protocol/Cargo.toml",
    ] {
        println!("cargo::rerun-if-changed={file}");
        files.push(root.join(file));
    }
    files.sort();
    // Keep v1's byte stream, but discard each source as soon as it is hashed.
    let mut input = Sha256::new();
    input.update(b"VERA20k multiplayer build v1\0");
    let mut add = |bytes: &[u8]| input.update(bytes);
    for file in files {
        network_build::add_source(
            &mut add,
            &file
                .strip_prefix(&root)
                .expect("source below root")
                .to_string_lossy(),
            &std::fs::read(&file).expect("read multiplayer build source"),
        );
    }
    // The MIX is binary; hash its raw identity instead of normalizing CRLF
    // as the source walk does. The runtime checks these exact release bytes.
    for (name, _, digest) in ice_build::identities(&root.join("data/Terrain"), |bytes| {
        Sha256::digest(bytes).into()
    }) {
        let hex = sha256_hex::digest_hex(digest);
        network_build::add_source(&mut add, &format!("Terrain/{name}"), hex.as_bytes());
    }
    let variables = std::env::vars().map(|(name, _)| name);
    for feature in network_build::add_features(add, variables) {
        println!("cargo::rerun-if-env-changed={feature}");
    }
    println!(
        "cargo::rustc-env=VERA20K_NETWORK_BUILD={}",
        sha256_hex::digest_hex(input.finalize().into())
    );
}

/// Where the startup splash's license notice says this build's source is: the
/// commit a release build was made from (`VERA20K_COMMIT`, which the Release
/// workflow and a launcher's engine build set), otherwise the repository. The
/// commit is also `VERA20K_BUILD_COMMIT`, which `--version` reports (empty
/// when unset). Neither is in the network build: the sources are.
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
    println!("cargo::rustc-env=VERA20K_BUILD_COMMIT={commit}");
}

/// The game's icon and version details, which Explorer, the Start menu and
/// Task Manager show for vera20k.exe. `winresource` compiles them with the
/// Windows SDK's resource compiler, which only a Windows host has; a build on
/// another host leaves them out.
#[cfg(windows)]
fn embed_windows_resources() {
    // Red Alert 2's own icon: the 32-bit images of retail game.exe's icon group.
    const ICON: &str = r".github\release\windows\vera20k.ico";
    println!("cargo::rerun-if-changed={ICON}");
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon(ICON)
        .set("ProductName", "VERA20k")
        .set("FileDescription", "VERA20k")
        .set("OriginalFilename", "vera20k.exe")
        .set(
            "LegalCopyright",
            "Copyright © 2026 Halvor Nikolai Rusten and VERA20k contributors. \
             Free software under the GNU GPL version 3. \
             Not affiliated with or endorsed by Electronic Arts.",
        );
    // Only the game, like the stack size. It runs without them, so a missing
    // resource compiler costs a warning rather than the build; the Release
    // workflow checks that the shipped program has them.
    if let Err(error) = resource.compile_for("vera20k") {
        println!("cargo::warning=vera20k.exe has no icon or version details: {error}");
    }
}

#[cfg(not(windows))]
fn embed_windows_resources() {}

fn links_crt_statically() -> bool {
    std::env::var("CARGO_CFG_TARGET_FEATURE")
        .is_ok_and(|features| features.split(',').any(|feature| feature == "crt-static"))
}

fn game_stack_link_arg(target_os: &str, target_env: &str) -> Option<String> {
    if target_os != "windows" {
        return None;
    }

    // Startup retains large App/AppState values across the event-loop and
    // rules-loading calls. Reserve 8 MiB without raising initial commitment.
    const RESERVE_BYTES: usize = 8 * 1024 * 1024;
    match target_env {
        "msvc" => Some(format!("/STACK:{RESERVE_BYTES}")),
        "gnu" => Some(format!("-Wl,--stack,{RESERVE_BYTES}")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::game_stack_link_arg;

    #[test]
    fn msvc_reserves_eight_mib_without_overriding_commit() {
        assert_eq!(
            game_stack_link_arg("windows", "msvc").as_deref(),
            Some("/STACK:8388608")
        );
    }

    #[test]
    fn gnu_windows_uses_the_pe_linker_option() {
        assert_eq!(
            game_stack_link_arg("windows", "gnu").as_deref(),
            Some("-Wl,--stack,8388608")
        );
    }

    #[test]
    fn other_targets_do_not_receive_windows_linker_options() {
        for (os, environment) in [("linux", "gnu"), ("macos", ""), ("windows", "")] {
            assert_eq!(game_stack_link_arg(os, environment), None);
        }
    }
}
