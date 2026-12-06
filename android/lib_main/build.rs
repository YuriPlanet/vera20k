// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

fn main() {
    // The game's threads get bigger stacks through `__wrap_pthread_create`.
    // Android only: the host linkers a desktop `cargo test --workspace` uses
    // for this crate's test binary have no `--wrap`.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        println!("cargo:rustc-link-arg=-Wl,--wrap=pthread_create");
    }
}
