//! Direct-spawn setup driver (`Layer::Entry`).

use crate::app::App;
use crate::app::AppState;
use crate::app::lan_service::LanService;
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
use crate::app::lan_service::DirectAdmission;
use crate::app::online_steps::ClientStep;

/// Enter a direct multiplayer spawn (docs/en/spawn.md): the launcher's session
/// as a LAN setup without a dialog, every endpoint bound from the launch
/// file, then the ordinary LAN GO handshake (host source 0), loading and
/// gameplay. Desktop only.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
#[allow(clippy::too_many_arguments)]
pub(crate) fn begin_direct_spawn(
    game_config: Option<&crate::util::config::GameConfig>,
    frontend: &mut crate::app::frontend::state::FrontendState,
    shell_layout: &crate::app::frontend::shell_layout::ShellLayout,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    process_assets: &mut crate::app::process_assets::ProcessAssets,
    launch: crate::skirmish_launch::SkirmishLaunchSession,
    direct: crate::app::frontend::cncnet_spawn::DirectSpawn,
    seed: u32,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        match_state.lan_service.is_none() && match_state.live_network.is_none(),
        "a network service is already open"
    );
    let map_file = launch
        .selected_map_file
        .clone()
        .ok_or_else(|| anyhow::anyhow!("direct launch has no map"))?;
    let map = crate::util::file_system::read(std::path::Path::new(&map_file))
        .map_err(|error| anyhow::anyhow!("could not read {map_file}: {error}"))?;
    let admission = DirectAdmission::derive(&launch, seed, &direct.peers, &map)?;
    let names: Vec<_> = launch
        .humans
        .iter()
        .map(|human| human.name.clone())
        .collect();
    let session_mode = match_state.session_mode();
    crate::app::shell_network_setup::install_external_setup(
        game_config,
        frontend.wol.as_ref(),
        &mut frontend.network_setup_protocol,
        shell_layout,
        &mut match_state.session,
        session_mode,
        process_assets,
        launch,
        crate::app::match_runtime::session::NetworkReturnContext::LanLobby,
        None,
    )?;
    for (name, peer) in names.iter().zip(&direct.peers) {
        if let Some(endpoint) = peer {
            match_state.session.bind_network_endpoint(name, *endpoint)?;
        }
    }
    match_state.session.set_network_start_seed(seed)?;
    let build_version = crate::app::network_build_version();
    let mut service = LanService::open_direct(direct.local_port, &admission, build_version.clone())
        .map_err(|error| {
            anyhow::anyhow!("could not open UDP port {}: {error}", direct.local_port)
        })?;
    service.start_io_pump()?;
    // The agreement reads the installed setup, not the service, so it is
    // made first and installed with the service.
    service.set_setup_agreement(Some(crate::app::shell_network_setup::agreement::local(
        &build_version,
        game_config,
        &match_state.session,
        process_assets,
    )?));
    match_state.lan_service = Some(service);
    Ok(())
}

/// The direct spawn host starts the ordinary LAN GO once every guest is up.
/// A failed launch (`launch_failed`) never does: the participant that ended
/// it is retired, so the rest may all have answered. A GO that cannot start
/// returns the step that fails the launch.
#[must_use]
pub(super) fn poll_direct_start(
    frontend: &mut crate::app::frontend::state::FrontendState,
    shell_layout: &crate::app::frontend::shell_layout::ShellLayout,
    launch_failed: bool,
    match_state: &mut crate::app::match_runtime::state::MatchState,
) -> Option<ClientStep> {
    if !match_state.session.host()
        || launch_failed
        || !crate::app::shell_network_setup::external(frontend.network_setup_protocol.as_ref())
        || !frontend
            .network_setup_protocol
            .as_ref()
            .is_some_and(|protocol| protocol.editable())
        || !match_state
            .lan_service
            .as_ref()
            .is_some_and(LanService::direct_peers_heard)
    {
        return None;
    }
    let session_mode = match_state.session_mode();
    if let Err(error) = crate::app::shell_network_setup::begin_external_lan_go(
        frontend.wol.as_ref(),
        &mut frontend.network_setup_protocol,
        shell_layout,
        &mut match_state.lan_service,
        &mut match_state.session,
        session_mode,
    ) {
        log::warn!("Direct LAN start failed: {error:#}");
        return Some(ClientStep::Now(Box::new(|state: &mut AppState| {
            App::fail_external_launch(state, &crate::i18n::tr("VERA:StartRefusedSetup"))
        })));
    }
    None
}
