// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Shared by the font and language build scripts. Each resource has its own
//! frame so loading one language or script never inflates the others.

pub fn write(file: &str, data: &[u8]) {
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR"));
    let packed = zstd::bulk::compress(data, 19).expect("compress a bundled resource");
    let decoded = zstd::bulk::decompress(&packed, data.len()).expect("verify a bundled resource");
    assert!(decoded == data, "compression changed {file}");
    std::fs::write(out.join(format!("{file}.zst")), packed).expect("write a bundled resource");
}
