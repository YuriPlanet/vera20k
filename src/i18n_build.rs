// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Build script of `vera20k-i18n` (`src/i18n/Cargo.toml`): the test group cfgs
//! and the language files this build compiles in.

#[cfg(feature = "packed-languages")]
mod pack_resource;
#[path = "test_group_cfgs.rs"]
mod test_group_cfgs;

fn main() {
    println!("cargo::rerun-if-changed=../i18n_build.rs");
    println!("cargo::rerun-if-changed=../test_group_cfgs.rs");
    println!("cargo::rerun-if-changed=../pack_resource.rs");
    test_group_cfgs::emit();
    shipped_languages();
}

/// The language files VERA ships (`src/i18n/vera20k.<tag>.ini`), which
/// src/i18n/mod.rs compiles in: shipping a language is adding its file.
/// English, which holds every label, comes first. An installer's build sets
/// `VERA20K_LANGUAGE_FOLDER` and compiles in only English (and the client's
/// build script leaves out the fonts English does not need): the installer
/// puts the rest in a folder (.github/release/languages.sh), where they can be
/// removed after the build.
fn shipped_languages() {
    // The build script runs in this crate's folder, `src/i18n`.
    const DIRECTORY: &str = ".";
    println!("cargo::rerun-if-changed={DIRECTORY}");
    println!("cargo::rerun-if-env-changed=VERA20K_LANGUAGE_FOLDER");
    let mut tags: Vec<String> = std::fs::read_dir(DIRECTORY)
        .expect("read src/i18n")
        .filter_map(|entry| {
            let name = entry.expect("read src/i18n entry").file_name();
            let name = name.to_str()?;
            Some(
                name.strip_prefix("vera20k.")?
                    .strip_suffix(".ini")?
                    .to_owned(),
            )
        })
        .collect();
    tags.sort_by_key(|tag| (tag != "en", tag.clone()));
    assert_eq!(
        tags.first().map(String::as_str),
        Some("en"),
        "src/i18n needs vera20k.en.ini"
    );
    if std::env::var_os("VERA20K_LANGUAGE_FOLDER").is_some() {
        tags.truncate(1);
    }
    let mut code = String::new();
    for (constant, suffix) in [
        ("FILES", "ini"),
        ("SUBTITLES", "subtitles.txt"),
        ("CAMEO_LABELS", "cameos"),
    ] {
        code.push_str(&format!(
            "pub(super) const {constant}: &[(&str, &[u8])] = &[\n"
        ));
        for tag in &tags {
            let file = format!("vera20k.{tag}.{suffix}");
            if !std::path::Path::new(&file).exists() {
                continue;
            }
            let data = std::fs::read(&file).expect("read a language file");
            if suffix == "ini" {
                std::str::from_utf8(&data).expect("language files must be UTF-8");
            }
            #[cfg(feature = "packed-languages")]
            let (dir, file) = {
                pack_resource::write(&file, &data);
                ("OUT_DIR", format!("{file}.zst"))
            };
            #[cfg(not(feature = "packed-languages"))]
            let dir = "CARGO_MANIFEST_DIR";
            code.push_str(&format!(
                "    ({tag:?}, include_bytes!(concat!(env!({dir:?}), \"/{file}\")) as &[u8]),\n"
            ));
        }
        code.push_str("];\n");
    }
    // VERA's built-in English cues, one table per game edition (issue 6058).
    // Unlike a language's own `subtitles.txt` above these are a last-resort
    // fallback for installs whose retail file holds only a mark, so they get
    // their own suffix and are never a language's `subtitle_file`. The two
    // editions share movie names with different dialogue, so each has its
    // own table and they are never merged. English is always shipped, so these
    // stay in even when the installers compile in only the English ini.
    for (constant, file) in [
        ("BUILTIN_SUBTITLES_RA2", "vera20k.en.builtin-subtitles-ra2.txt"),
        ("BUILTIN_SUBTITLES_MD", "vera20k.en.builtin-subtitles-md.txt"),
    ] {
        assert!(
            std::path::Path::new(DIRECTORY).join(file).exists(),
            "src/i18n needs {file}"
        );
        code.push_str(&format!(
            "pub(super) const {constant}: &[u8] = include_bytes!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/{file}\"));\n"
        ));
    }
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR"));
    std::fs::write(out.join("shipped_languages.rs"), code).expect("write shipped_languages.rs");
}
