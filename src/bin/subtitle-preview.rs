// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Render a PNG contact sheet of the shipped movie subtitles through the
//! game's own text pipeline, for reviewing issue 5381 (clipped CJK tops and
//! the optional dark outline) over dark and light movie frames.
//!
//! ```text
//! cargo run --bin subtitle-preview -- --out target/subtitle-preview.png
//! ```
//!
//! Writes the PNG at `--out` and a row-by-row `.tsv` beside it mapping every
//! picture row to the language, movie, cue colour and text it shows.

use std::path::PathBuf;

fn main() -> anyhow::Result<()> {
    let mut out = PathBuf::from("target/subtitle-preview.png");
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_string_lossy().as_ref() {
            "--out" => {
                out = PathBuf::from(
                    args.next()
                        .ok_or_else(|| anyhow::anyhow!("--out needs a path"))?,
                );
            }
            other => anyhow::bail!("unknown argument {other}; usage: --out <path>"),
        }
    }
    vera20k::subtitle_preview::run(&out)
}
