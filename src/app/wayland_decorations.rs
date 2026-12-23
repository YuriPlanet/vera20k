// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Wayland compositor decoration quirk detection (Linux).
//!
//! Deepin's `treeland` compositor honors `xdg-decoration`'s server-side
//! decoration request and draws its own title bar, but does not emit the
//! follow-up `zxdg_toplevel_decoration_v1.configure` event. That leaves
//! winit's client-side Adwaita frame visible below the compositor's title bar.
//! Detecting `treeland_decoration_manager_v1` in the Wayland registry lets
//! startup hide winit's duplicate client frame on treeland without affecting
//! other Wayland compositors.

#[cfg(target_os = "linux")]
use wayland_client::globals::{GlobalListContents, registry_queue_init};
#[cfg(target_os = "linux")]
use wayland_client::protocol::wl_registry;
#[cfg(target_os = "linux")]
use wayland_client::{Connection, Dispatch, QueueHandle};

const TREELAND_DECORATION_MANAGER: &str = "treeland_decoration_manager_v1";

#[cfg(target_os = "linux")]
struct GlobalProbe;

#[cfg(target_os = "linux")]
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for GlobalProbe {
    fn event(
        _state: &mut Self,
        _proxy: &wl_registry::WlRegistry,
        _event: wl_registry::Event,
        _data: &GlobalListContents,
        _conn: &Connection,
        _qhandle: &QueueHandle<Self>,
    ) {
    }
}

/// Returns whether a Wayland compositor advertising `globals` needs winit's
/// client-side frame hidden to avoid a stacked duplicate title bar.
pub(crate) fn hides_client_frame_on(globals: &[String]) -> bool {
    globals
        .iter()
        .any(|interface| interface == TREELAND_DECORATION_MANAGER)
}

/// Connects briefly to the active Wayland display to enumerate its advertised
/// globals and decide whether winit's client-side decoration frame should be
/// hidden. Fails closed (`false`) if the Wayland connection or registry probe
/// is unavailable.
#[cfg(target_os = "linux")]
pub(crate) fn should_hide_client_frame() -> bool {
    let conn = match Connection::connect_to_env() {
        Ok(conn) => conn,
        Err(err) => {
            log::debug!("Wayland decoration probe could not connect: {err}");
            return false;
        }
    };
    let (globals, _queue) = match registry_queue_init::<GlobalProbe>(&conn) {
        Ok(result) => result,
        Err(err) => {
            log::debug!("Wayland decoration probe could not read registry: {err}");
            return false;
        }
    };
    let interfaces: Vec<String> = globals
        .contents()
        .with_list(|list| list.iter().map(|global| global.interface.clone()).collect());
    hides_client_frame_on(&interfaces)
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::hides_client_frame_on;

    #[test]
    fn hides_winit_frame_only_when_treeland_advertises_its_decoration_manager() {
        assert!(!hides_client_frame_on(&[]));

        let standard_compositor = vec![
            "wl_compositor".to_owned(),
            "xdg_wm_base".to_owned(),
            "zxdg_decoration_manager_v1".to_owned(),
        ];
        assert!(!hides_client_frame_on(&standard_compositor));

        let near_miss = vec![
            "wl_compositor".to_owned(),
            "treeland_decoration_manager".to_owned(),
            "treeland_decoration_manager_v2".to_owned(),
        ];
        assert!(!hides_client_frame_on(&near_miss));

        let treeland = vec![
            "wl_compositor".to_owned(),
            "xdg_wm_base".to_owned(),
            "zxdg_decoration_manager_v1".to_owned(),
            "treeland_decoration_manager_v1".to_owned(),
        ];
        assert!(hides_client_frame_on(&treeland));
    }
}
