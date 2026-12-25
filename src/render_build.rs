// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Build script of `vera20k-render` (`src/render/Cargo.toml`): the test group
//! cfgs, the bundled fonts' coverage, the installer's English-only fonts and
//! the sprite atlas's byte budget.

#[cfg(feature = "ui-fonts")]
mod pack_resource;
#[path = "test_group_cfgs.rs"]
mod test_group_cfgs;

#[path = "util/sha256_hex.rs"]
mod sha256_hex;

use sha2::{Digest, Sha256};

fn main() {
    println!("cargo::rerun-if-changed=../render_build.rs");
    println!("cargo::rerun-if-changed=../test_group_cfgs.rs");
    println!("cargo::rerun-if-changed=../util/sha256_hex.rs");
    test_group_cfgs::emit();
    language_folder();
    println!("cargo::rerun-if-changed=../pack_resource.rs");
    println!("cargo::rustc-check-cfg=cfg(packed_fonts)");

    // The sprite atlas's picture pages within a byte budget, frames read
    // again when drawn (`render/sprite_atlas_budget.rs`): a browser tab and
    // a phone end the game near a memory limit, and a match keeps showing
    // new types whose pictures would otherwise stay on the GPU for good. The
    // client's build script emits the same cfg for its own readers.
    println!("cargo::rustc-check-cfg=cfg(picture_budget)");
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").expect("Cargo sets target OS");
    let browser = std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32")
        && target_os == "unknown"
        && std::env::var_os("CARGO_FEATURE_WASM").is_some();
    font_coverage();
    #[cfg(feature = "ui-fonts")]
    if !browser && std::env::var_os("VERA20K_LANGUAGE_FOLDER").is_none() {
        println!("cargo::rustc-cfg=packed_fonts");
    }
    if browser || target_os == "android" || target_os == "horizon" {
        println!("cargo::rustc-cfg=picture_budget");
    }
}

/// An installer's build sets `VERA20K_LANGUAGE_FOLDER`: it compiles in only
/// English (`src/i18n_build.rs`), and no fonts beyond what English needs (the
/// `language_folder` cfg, text_engine/fonts.rs); the installer puts
/// the rest in a folder (.github/release/languages.sh), where they can be
/// removed after the build.
fn language_folder() {
    println!("cargo::rerun-if-env-changed=VERA20K_LANGUAGE_FOLDER");
    println!("cargo::rustc-check-cfg=cfg(language_folder)");
    if std::env::var_os("VERA20K_LANGUAGE_FOLDER").is_some() {
        println!("cargo::rustc-cfg=language_folder");
    }
}

/// What each font in `src/render/fonts` draws, for the browser build, which
/// fetches the bundled fonts it leaves out when text first needs one
/// (src/render/text_engine/web_fonts.rs): every font file's name, the start
/// of its SHA-256, which versions its URL, and the code points its character
/// map gives a glyph, as sorted inclusive ranges; then the glyph tables'
/// names and versions.
fn font_coverage() {
    // The build script runs in this crate's folder, `src/render`.
    const DIRECTORY: &str = "fonts";
    println!("cargo::rerun-if-changed={DIRECTORY}");
    let mut files: Vec<String> = std::fs::read_dir(DIRECTORY)
        .expect("read src/render/fonts")
        .filter_map(|entry| {
            let name = entry.expect("read src/render/fonts entry").file_name();
            let name = name.into_string().ok()?;
            (name.ends_with(".ttf") || name.ends_with(".otf")).then_some(name)
        })
        .collect();
    files.sort();
    let mut code = String::from("pub(super) const FONTS: &[(&str, &str, &[(u32, u32)])] = &[\n");
    for file in &files {
        let data = std::fs::read(format!("{DIRECTORY}/{file}")).expect("read a bundled font");
        let version = &sha256_hex::digest_hex(Sha256::digest(&data).into())[..16];
        code.push_str(&format!("    ({file:?}, {version:?}, &["));
        for (start, end) in mapped_ranges(&data) {
            code.push_str(&format!("({start:#x}, {end:#x}),"));
        }
        code.push_str("]),\n");
    }
    code.push_str("];\n");
    // Glyph tables that are not fonts (`Unifont-CJK-15.bin`), with the same
    // URL versions.
    let mut tables: Vec<String> = std::fs::read_dir(DIRECTORY)
        .expect("read src/render/fonts")
        .filter_map(|entry| {
            let name = entry.expect("read src/render/fonts entry").file_name();
            let name = name.into_string().ok()?;
            name.ends_with(".bin").then_some(name)
        })
        .collect();
    tables.sort();
    code.push_str("pub(super) const TABLES: &[(&str, &str)] = &[\n");
    for file in &tables {
        let data = std::fs::read(format!("{DIRECTORY}/{file}")).expect("read a glyph table");
        let version = &sha256_hex::digest_hex(Sha256::digest(&data).into())[..16];
        code.push_str(&format!("    ({file:?}, {version:?}),\n"));
    }
    code.push_str("];\n");
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR"));
    #[cfg(feature = "ui-fonts")]
    {
        let mut packed = String::from("static PACKED: &[(&str, &[u8], usize)] = &[\n");
        for file in files.iter().chain(&tables) {
            let data = std::fs::read(format!("{DIRECTORY}/{file}")).expect("read a font resource");
            pack_resource::write(file, &data);
            packed.push_str(&format!(
                "    ({file:?}, include_bytes!(concat!(env!(\"OUT_DIR\"), \"/{file}.zst\")), {}),\n",
                data.len()
            ));
        }
        packed.push_str("];\n");
        std::fs::write(out.join("packed_fonts.rs"), packed).expect("write packed font index");
    }
    std::fs::write(out.join("font_coverage.rs"), code).expect("write font_coverage.rs");
}

/// The code points `font`'s Unicode character map gives a glyph other than
/// glyph 0, as sorted inclusive ranges: from its format-12 subtable where it
/// has one, else its format-4 one, as fonts ship them both for the same
/// characters. A font without either maps nothing.
fn mapped_ranges(font: &[u8]) -> Vec<(u32, u32)> {
    let u16_at = |at: usize| u16::from_be_bytes([font[at], font[at + 1]]);
    let u32_at =
        |at: usize| u32::from_be_bytes([font[at], font[at + 1], font[at + 2], font[at + 3]]);
    let Some(cmap) = (0..usize::from(u16_at(4)))
        .map(|table| 12 + 16 * table)
        .find(|&record| &font[record..record + 4] == b"cmap")
        .map(|record| u32_at(record + 8) as usize)
    else {
        return Vec::new();
    };
    let mut best: Option<(u16, usize)> = None;
    for subtable in 0..usize::from(u16_at(cmap + 2)) {
        let record = cmap + 4 + 8 * subtable;
        let unicode = match u16_at(record) {
            0 => true,
            3 => matches!(u16_at(record + 2), 1 | 10),
            _ => false,
        };
        let at = cmap + u32_at(record + 4) as usize;
        let format = u16_at(at);
        if unicode && matches!(format, 4 | 12) && best.is_none_or(|(known, _)| known < format) {
            best = Some((format, at));
        }
    }
    let mut codepoints = Vec::new();
    match best {
        Some((12, at)) => {
            for group in 0..u32_at(at + 12) as usize {
                let group = at + 16 + 12 * group;
                let (start, end, glyph) = (u32_at(group), u32_at(group + 4), u32_at(group + 8));
                codepoints.extend((start..=end).filter(|&cp| glyph + (cp - start) != 0));
            }
        }
        Some((_, at)) => {
            let segments = usize::from(u16_at(at + 6) / 2);
            let ends = at + 14;
            let starts = ends + 2 * segments + 2;
            let deltas = starts + 2 * segments;
            let offsets = deltas + 2 * segments;
            for segment in 0..segments {
                let (start, end) = (u16_at(starts + 2 * segment), u16_at(ends + 2 * segment));
                let delta = u16_at(deltas + 2 * segment);
                let offset = usize::from(u16_at(offsets + 2 * segment));
                for cp in start..=end {
                    let glyph = if offset == 0 {
                        cp.wrapping_add(delta)
                    } else {
                        match u16_at(offsets + 2 * segment + offset + 2 * usize::from(cp - start)) {
                            0 => 0,
                            glyph => glyph.wrapping_add(delta),
                        }
                    };
                    if glyph != 0 {
                        codepoints.push(u32::from(cp));
                    }
                }
            }
        }
        None => {}
    }
    codepoints.sort_unstable();
    codepoints.dedup();
    let mut ranges: Vec<(u32, u32)> = Vec::new();
    for cp in codepoints {
        match ranges.last_mut() {
            Some((_, end)) if *end + 1 == cp => *end = cp,
            _ => ranges.push((cp, cp)),
        }
    }
    ranges
}
