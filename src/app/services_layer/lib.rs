// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! VERA20k client services layer (`vera20k-app-services`): LAN service,
//! online HTTPS/relay live service, lobby phrase localization, services
//! protocol vocabulary, and external spawn room / spawn.ini request codecs.
//!
//! Sits strictly above `vera20k-app-match` and `vera20k-app-leaf` (`render`/
//! `ui`/`audio`/`i18n` and the engine crates up to `vera20k-sim` and
//! `vera20k-net`), and strictly below every higher client layer (`Messages`,
//! `Input`, `Presentation`, `Menus`, `Pages`, `Navigation`, `Entry`).

#![cfg_attr(
    all(feature = "test-support", not(test)),
    allow(
        dead_code,
        unused_imports,
        reason = "test-support compiles seams only higher crates' tests call"
    )
)]
#![cfg_attr(
    test_focus,
    allow(
        dead_code,
        unused_imports,
        reason = "a focused test build compiles only its group's tests"
    )
)]

#[cfg(all(target_arch = "wasm32", target_os = "unknown", not(feature = "wasm")))]
compile_error!("browser builds require --features wasm");

// Lower crates at the exact `crate::...` paths services-layer modules expect.
use vera20k_i18n::i18n;
use vera20k_map::{map, rules, skirmish_modes};
use vera20k_net::net;
use vera20k_sim::sim;
use vera20k_skirmish_launch::skirmish_launch;
use vera20k_ui::ui;
use vera20k_util::util;

use vera20k_rules::assets;
#[cfg(any(test, feature = "test-support"))]
use vera20k_rules::test_fixture;

#[path = ".."]
pub mod app {
    // Leaf and match modules re-exported at their exact `crate::app::...` paths.
    pub use vera20k_app_leaf::app::{
        PlatformState, audio_runtime, config, diagnostics, external_launch, lobby_http,
        mod_additions, mod_files, mods, persistence, process_assets, recent_replays, rules_parts,
        session_types, shell_route, strings, types, web_link,
    };
    pub use vera20k_app_match::app::{
        match_audio, match_bootstrap, match_diagnostics, match_protocol, match_runtime,
        shell_network_setup,
    };

    pub mod frontend {
        pub use vera20k_app_leaf::app::frontend::*;

        pub mod spawn_ini;
    }

    pub mod lan_service;
    pub mod services_protocol;

    pub mod shell_wol {
        pub mod live_service;
        pub mod lobby_phrases;

        pub use live_service::{
            DecodedRelayGrant, decode_external_relay_grant, decode_external_watch_grant,
            relay_ticket_is_watch,
        };
    }

    pub mod spawn_room;
}
