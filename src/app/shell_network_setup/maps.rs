//! Shared network-map metadata, generated staging and verified-source admission.
//! Transports supply physical bytes; source/catalog/session remain authoritative
//! for decoding, effective rules, map identity and retained loading sources.

use crate::app::PlatformState;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::skirmish_session::MultiplayerShellRuntime;
use crate::app::frontend::state::FrontendState;
use crate::app::maps::Maps;
use crate::app::match_runtime::session::{MatchSession, NetworkMapMetadata};
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::shell_network_setup::NetworkSetupProtocol;
use crate::map::source::{
    LoadedMapIni, LoadedMapSource, LoadedTransferAsset, TransferContent, TransferResource,
};
use crate::util::config::GameConfig;
use anyhow::{Result, anyhow, ensure};

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct AssetMetadata {
    pub source_sha256: String,
    pub byte_length: usize,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct GeneratedMapManifest {
    pub start_staging: String,
    pub preview: AssetMetadata,
}

/// The longest W record a room takes: thirty slots of four values, each at
/// most eleven characters and a comma, fit with room to spare.
pub(crate) const MAX_STAGING_TEXT: usize = 2048;

/// The native W parser remains authoritative. Network admission also requires a
/// complete canonical table for the selected seed, before any start is ready.
pub(crate) fn checked_staging(
    text: &str,
    capacity: i32,
) -> Result<crate::map::preview::ScenarioStartStaging> {
    ensure!(
        text.len() <= MAX_STAGING_TEXT
            && text.bytes().filter(|&byte| byte == b',').count()
                <= 4 + 4 * crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT,
        "generated start staging is too large"
    );
    let staging = crate::map::preview::ScenarioStartStaging::parse_w_text(text)
        .ok_or_else(|| anyhow!("generated start staging is missing"))?;
    ensure!(
        staging.to_w_text() == text
            && (2..=crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT as i32)
                .contains(&staging.count)
            && staging.count == capacity
            && staging.width > 0
            && staging.height > 0
            && staging.cells[..staging.count as usize]
                .iter()
                .all(|cell| *cell != (0, 0)),
        "generated start staging differs from seed capacity"
    );
    Ok(staging)
}

/// Whether the room's map is a generated seed, whose transfer is the seed
/// and a [`GeneratedMapManifest`]. LAN and online decide it by the loader's
/// rule; gamemd's own `RandMap.Sed` name checks keep their name.
pub(crate) fn generated_selection(session: &MatchSession) -> bool {
    session
        .network_setup()
        .and_then(|launch| launch.selected_map_file.as_deref())
        .is_some_and(crate::map::rmg::is_seed_selection)
}

/// A host's map name a room takes: a valid logical name, and no seed but
/// `RandMap.Sed`, the only seed the catalog lists and the one name the
/// guest's start staging (`AcceptedRmgStartStaging::from_retained_staging`)
/// and map admission (`0x005E5500`) take. Any other seed would pass setup as
/// a [`generated_selection`] and fail only at load.
pub(crate) fn validate_room_map_name(file: &str) -> Result<()> {
    crate::map::source::validate_network_map_name(file)?;
    ensure!(
        !crate::map::rmg::is_seed_selection(file)
            || file.eq_ignore_ascii_case(crate::map::skirmish_scenarios::RANDMAP_SED),
        "a room's random map is not {}",
        crate::map::skirmish_scenarios::RANDMAP_SED
    );
    Ok(())
}

/// The selected map's byte length, once its identity is one a transfer can
/// carry.
pub(crate) fn transfer_length(metadata: &NetworkMapMetadata) -> Result<usize> {
    let total = usize::try_from(metadata.byte_length)?;
    ensure!(
        crate::map::source::valid_source_sha256(&metadata.source_sha256)
            && crate::map::source::valid_source_sha256(&metadata.effective_digest)
            && total > 0
            && total <= TransferResource::Map.limit(),
        "invalid map transfer identity"
    );
    Ok(total)
}

pub(crate) fn host_generated_manifest(
    game_config: Option<&GameConfig>,
    runtime: &MultiplayerShellRuntime,
    session: &MatchSession,
) -> Result<Option<GeneratedMapManifest>> {
    if !generated_selection(session) {
        return Ok(None);
    }
    let capacity = session
        .network_map_metadata()
        .ok_or_else(|| anyhow!("seed metadata missing"))?
        .player_capacity;
    let text = runtime.start_staging().to_w_text();
    checked_staging(&text, capacity)?;
    let root = &game_config
        .ok_or_else(|| anyhow!("no asset directory"))?
        .paths
        .ra2_dir;
    let source = crate::map::source::transfer_file_source(
        &crate::map::source::random_map_dir(root)
            .join(crate::map::skirmish_scenarios::RANDMAP_PREVIEW),
        TransferResource::Preview,
    )?;
    let (length, digest) = source.physical_identity().expect("physical preview");
    Ok(Some(GeneratedMapManifest {
        start_staging: text,
        preview: AssetMetadata {
            source_sha256: digest.to_owned(),
            byte_length: length,
        },
    }))
}

pub(crate) fn accept_generated_manifest(
    runtime: &mut MultiplayerShellRuntime,
    session: &mut MatchSession,
    previous: Option<&GeneratedMapManifest>,
    generated: Option<&GeneratedMapManifest>,
) -> Result<()> {
    ensure!(
        generated_selection(session) == generated.is_some(),
        "generated map manifest does not match selected map"
    );
    if let Some(manifest) = generated {
        let capacity = session
            .network_map_metadata()
            .ok_or_else(|| anyhow!("seed metadata missing"))?
            .player_capacity;
        let staging = checked_staging(&manifest.start_staging, capacity)?;
        ensure!(
            crate::map::source::valid_source_sha256(&manifest.preview.source_sha256)
                && manifest.preview.byte_length > 0
                && manifest.preview.byte_length <= TransferResource::Preview.limit(),
            "invalid generated preview identity"
        );
        // Existing Scenario+11C0 owner, also read by commit_start's staging token.
        runtime.stage_generated_starts(staging);
    }
    if previous != generated {
        session.clear_network_random_map_preview();
    }
    Ok(())
}

pub(crate) fn staging_digest(runtime: &MultiplayerShellRuntime, session: &MatchSession) -> String {
    if generated_selection(session) {
        crate::util::sha256::sha256_hex(runtime.start_staging().to_w_text().as_bytes())
    } else {
        String::new()
    }
}

pub(crate) fn local_transfer_source(
    game_config: Option<&GameConfig>,
    frontend: &mut FrontendState,
    maps: &Maps,
    session: &MatchSession,
    process_assets: &ProcessAssets,
    resource: TransferResource,
) -> Result<Option<LoadedMapSource>> {
    let config = game_config.ok_or_else(|| anyhow!("no asset directory"))?;
    if resource == TransferResource::Preview {
        return if session.host() {
            Ok(Some(crate::map::source::transfer_file_source(
                &crate::map::source::random_map_dir(&config.paths.ra2_dir)
                    .join(crate::map::skirmish_scenarios::RANDMAP_PREVIEW),
                resource,
            )?))
        } else {
            Ok(None)
        };
    }
    let assets = process_assets
        .manager()
        .ok_or_else(|| anyhow!("assets missing"))?;
    let file = session
        .network_setup()
        .and_then(|setup| setup.selected_map_file.as_deref())
        .ok_or_else(|| anyhow!("selected map missing"))?;
    let metadata = session
        .network_map_metadata()
        .ok_or_else(|| anyhow!("map metadata missing"))?;
    let ares = process_assets.reads_ares_way();
    let loaded = maps.catalog().verify_network_map_input(
        file,
        metadata,
        &config.paths.ra2_dir,
        assets,
        ares,
    );
    if resource == TransferResource::Map {
        if let Some(loaded) = &loaded {
            install_authored_preview(&mut frontend.network_setup_protocol, loaded)?;
        }
    }
    Ok(loaded.map(|loaded| loaded.source))
}

pub(crate) fn accept_transfer_asset(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    maps: &mut Maps,
    session: &mut MatchSession,
    process_assets: &ProcessAssets,
    loaded: LoadedTransferAsset,
    resource: TransferResource,
    generated: Option<&GeneratedMapManifest>,
) -> Result<()> {
    match loaded.content {
        TransferContent::Preview(image) => {
            ensure!(
                resource == TransferResource::Preview,
                "preview received as scenario"
            );
            let manifest = generated.ok_or_else(|| anyhow!("preview has no generated manifest"))?;
            ensure!(
                loaded.source.physical_identity()
                    == Some((
                        manifest.preview.byte_length,
                        manifest.preview.source_sha256.as_str()
                    )),
                "preview differs from the selected generated map"
            );
            let digest = session
                .network_map_metadata()
                .ok_or_else(|| anyhow!("seed selection ended"))?
                .source_sha256
                .clone();
            super::accept_network_random_map_preview(
                &mut frontend.network_setup_protocol,
                session,
                &digest,
                loaded.source,
                image,
            )?;
        }
        TransferContent::Scenario(ini) => {
            ensure!(
                resource != TransferResource::Preview,
                "scenario received as preview"
            );
            let assets = process_assets
                .manager()
                .ok_or_else(|| anyhow!("assets missing"))?;
            let file = session
                .network_setup()
                .and_then(|setup| setup.selected_map_file.as_deref())
                .ok_or_else(|| anyhow!("selected map missing"))?;
            ensure!(
                (resource == TransferResource::Seed) == crate::map::rmg::is_seed_selection(file),
                "scenario resource differs from selected map kind"
            );
            let loaded = crate::map::source::resolve_network_map_ini(
                LoadedMapIni {
                    source: loaded.source,
                    ini,
                },
                assets,
                resource == TransferResource::Seed,
                file,
            )?;
            let ares = process_assets.reads_ares_way();
            let expected = session
                .network_map_metadata()
                .ok_or_else(|| anyhow!("map selection ended"))?;
            let seed = resource == TransferResource::Seed;
            let verified = |ares| {
                crate::app::scenario_catalog::ScenarioCatalog::verify_transferred_network_map(
                    &loaded, expected, seed, ares,
                )
            };
            // A seed that verifies only with the other answer is the host's
            // file read by a game whose Ares answer differs. It is accepted,
            // so the rules agreement, which covers that answer, refuses the
            // game and its text names the Ares setting
            // (`agreement::rules_differ_text`).
            ensure!(
                verified(ares) || (seed && verified(!ares)),
                "downloaded map differs"
            );
            let effective = expected.effective_digest.clone();
            let keep = (resource == TransferResource::Map && !expected.official)
                .then(|| (file.to_owned(), expected.source_sha256.clone()));
            if resource == TransferResource::Map {
                install_authored_preview(&mut frontend.network_setup_protocol, &loaded)?;
            }
            if let Some((file, digest)) = keep {
                keep_for_choose_map(
                    platform,
                    config,
                    renderer,
                    shell_art,
                    frontend,
                    maps,
                    process_assets,
                    &file,
                    &loaded.source,
                    &digest,
                );
            }
            session.accept_verified_network_map_source(loaded.source, effective)?;
        }
    }
    Ok(())
}

/// A received custom map stays for later: it is saved into VERA's maps folder
/// and listed in Choose Map, so the player can host it. Best effort; the room
/// never waits on it, and a file the player already has is left alone.
fn keep_for_choose_map(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    maps: &mut Maps,
    process_assets: &ProcessAssets,
    host_file: &str,
    source: &crate::map::source::LoadedMapSource,
    digest: &str,
) {
    let crate::map::source::LoadedMapSource::Loose { path, .. } = source else {
        return;
    };
    let kept = crate::util::file_system::read(path)
        .map_err(anyhow::Error::from)
        .and_then(|bytes| {
            ensure!(
                crate::util::sha256::sha256_hex(&bytes) == digest,
                "received map changed"
            );
            crate::app::shell_maps::keep_map(
                platform,
                config,
                renderer,
                shell_art,
                frontend,
                maps,
                process_assets,
                host_file,
                &bytes,
            )
        });
    match kept {
        Ok(path) => log::info!("Kept the received map {host_file} as {}", path.display()),
        Err(error) => log::warn!("Could not keep the received map {host_file}: {error:#}"),
    }
}

/// A transferred authored map keeps derived marker bounds with its received
/// preview, without adding a chooser record. Header metadata uses its existing
/// reader; maps without a Header reuse the loading compositor's sole cell and
/// playfield projection over the admitted MapFile.
pub(crate) fn install_authored_preview(
    protocol: &mut Option<NetworkSetupProtocol>,
    loaded: &LoadedMapIni,
) -> Result<()> {
    let bounds = authored_preview_bounds(loaded)?;
    match crate::map::preview::decode_preview_image_from_ini(&loaded.ini) {
        Ok(Some(image)) => super::service::install_received_preview_image(protocol, image)?,
        Ok(None) => {}
        Err(error) => log::warn!("Received map preview did not decode: {error}"),
    }
    if let Some(protocol) = protocol.as_mut() {
        protocol.accept_preview_bounds(bounds);
    }
    Ok(())
}

fn authored_preview_bounds(
    loaded: &LoadedMapIni,
) -> Result<Option<crate::map::preview::PreviewSourceBounds>> {
    if let Some(bounds) =
        crate::map::scenario_menu::preview_source_bounds_from_verified_source(&loaded.ini)
    {
        return Ok(Some(bounds));
    }
    let map = crate::map::map_file::MapFile::from_ini(loaded.ini.clone())?;
    let Some(bounds) = crate::app::loading::composition::projected_playfield_bounds(&map) else {
        return Ok(None);
    };
    if bounds.extent_x <= 0 || bounds.extent_y <= 0 {
        return Ok(None);
    }
    let capacity = crate::map::waypoints::skirmish_player_capacity(&loaded.ini);
    let starts =
        crate::map::waypoints::multiplayer_start_waypoints_for_capacity(&map.waypoints, capacity);
    let start_points = starts
        .into_iter()
        .map(|waypoint| {
            let point = crate::app::loading::composition::project_waypoint(waypoint);
            crate::map::preview::PreviewStartPoint {
                x: point.x,
                y: point.y,
            }
        })
        .collect();
    Ok(Some(crate::map::preview::PreviewSourceBounds {
        origin_x: bounds.min_x,
        origin_y: bounds.min_y,
        width: bounds.extent_x as u32,
        height: bounds.extent_y as u32,
        start_points,
    }))
}

pub(crate) fn republish_changed_map(
    effective: String,
    session: &mut MatchSession,
    protocol: &mut Option<NetworkSetupProtocol>,
) -> Result<bool> {
    let current = session
        .network_map_metadata()
        .ok_or_else(|| anyhow!("no current map"))?;
    if current.effective_digest == effective {
        return Ok(false);
    }
    let verified = NetworkMapMetadata {
        effective_digest: effective,
        ..current.clone()
    };
    let protocol = protocol.as_mut().ok_or_else(|| anyhow!("room closed"))?;
    session.accept_network_map_metadata(verified, None, true)?;
    protocol
        .requests
        .push(super::NetworkSetupRequest::PublishOptions);
    Ok(true)
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;
    #[test]
    fn completing_a_campaign_rules_download_reports_the_verified_map_for_host_and_guest() {
        use crate::app::shell_network_setup::NetworkSetupRequest;
        use crate::ui::multiplayer_setup::{SetupDialog, SetupFlavor};
        for host in [true, false] {
            let mut protocol = NetworkSetupProtocol::new(
                SetupDialog {
                    host,
                    flavor: SetupFlavor::Lan,
                    modern: false,
                },
                false,
            );
            protocol.take_service_requests();
            protocol.transfer_progress = Some((10, 20));
            protocol.report_map_status(0);
            protocol.finish_campaign_rules(true, false);
            assert_eq!(protocol.transfer_progress(), None);
            assert!(protocol.accept_eligible);
            assert!(matches!(
                protocol.take_service_requests().as_slice(),
                [NetworkSetupRequest::MapStatus(1)]
            ));
            protocol.finish_campaign_rules(false, false);
            assert!(!protocol.accept_eligible);
            assert!(matches!(
                protocol.take_service_requests().as_slice(),
                [NetworkSetupRequest::MapStatus(0)]
            ));
            protocol.finish_campaign_rules(true, true);
            assert!(protocol.take_service_requests().is_empty());
        }
    }

    #[test]
    fn host_republishes_an_effective_map_digest_changed_by_the_official_inputs() {
        use crate::app::match_runtime::session::{
            MatchSession, NetworkMapMetadata, NetworkReturnContext,
        };
        use crate::app::shell_network_setup::{NetworkSetupProtocol, NetworkSetupRequest};
        use crate::ui::multiplayer_setup::{SetupDialog, SetupFlavor};
        let fixture = crate::test_fixture::json("tools/map_observation.command-bar.example.json");
        let launch = serde_json::from_value(fixture["launch"].clone()).unwrap();
        let mut session = MatchSession::default();
        session.enter_network(NetworkReturnContext::Wol);
        session
            .accept_network_setup(launch, true, None, false)
            .unwrap();
        let before = NetworkMapMetadata {
            display_name: "Map".into(),
            player_capacity: 8,
            official: false,
            byte_length: 9,
            digest: "map".into(),
            source_sha256: "a".repeat(64),
            effective_digest: "b".repeat(64),
        };
        session
            .accept_network_map_metadata(before.clone(), None, true)
            .unwrap();
        let mut protocol = Some(NetworkSetupProtocol::new(
            SetupDialog {
                host: true,
                flavor: SetupFlavor::Lan,
                modern: false,
            },
            false,
        ));
        protocol.as_mut().unwrap().take_service_requests();
        assert!(
            !republish_changed_map(before.effective_digest.clone(), &mut session, &mut protocol)
                .unwrap()
        );
        let after = NetworkMapMetadata {
            effective_digest: "c".repeat(64),
            ..before
        };
        assert!(
            republish_changed_map(after.effective_digest.clone(), &mut session, &mut protocol)
                .unwrap()
        );
        assert_eq!(
            session.network_map_metadata().unwrap().effective_digest,
            after.effective_digest
        );
        assert!(matches!(
            protocol
                .as_mut()
                .unwrap()
                .take_service_requests()
                .as_slice(),
            [NetworkSetupRequest::PublishOptions]
        ));
    }

    #[test]
    fn verified_prefetch_preserves_local_preview() {
        let dialog = crate::ui::multiplayer_setup::SetupDialog {
            host: false,
            flavor: crate::ui::multiplayer_setup::SetupFlavor::Lan,
            modern: false,
        };
        let mut local = super::super::NetworkSetupProtocol::new(dialog, false);
        local.local_map_verified = true;
        local.transfer_progress = Some((0, 100));
        local.accept_verified_map_source();
        assert!(
            local.local_preview(),
            "local catalog preview was incorrectly replaced by an absent received preview"
        );
        assert!(local.transfer_progress.is_none());
        let mut received = super::super::NetworkSetupProtocol::new(dialog, false);
        received.accept_verified_map_source();
        assert!(
            !received.local_preview(),
            "a received physical source must not borrow a stale chooser thumbnail"
        );
    }

    #[test]
    fn unchanged_host_map_selection_retains_verified_preview_bounds() {
        use crate::app::match_runtime::session::{
            MatchSession, NetworkMapMetadata, NetworkReturnContext,
        };
        let fixture: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/map_observation.command-bar.example.json",
        ))
        .unwrap();
        let launch: crate::skirmish_launch::SkirmishLaunchSession =
            serde_json::from_value(fixture["launch"].clone()).unwrap();
        let mut session = MatchSession::default();
        session.enter_network(NetworkReturnContext::Wol);
        session
            .accept_network_setup(launch.clone(), true, None, false)
            .unwrap();
        let mut metadata = NetworkMapMetadata {
            display_name: "Authored map".into(),
            player_capacity: 8,
            official: false,
            byte_length: 1234,
            digest: "native digest".into(),
            source_sha256: "a".repeat(64),
            effective_digest: "b".repeat(64),
        };
        session
            .accept_network_map_metadata(metadata.clone(), None, true)
            .unwrap();
        let bounds = crate::map::preview::PreviewSourceBounds {
            origin_x: 200,
            origin_y: 10,
            width: 80,
            height: 90,
            start_points: vec![crate::map::preview::PreviewStartPoint { x: 220, y: 30 }],
        };
        let mut protocol = super::super::NetworkSetupProtocol::new(
            crate::ui::multiplayer_setup::SetupDialog {
                host: true,
                flavor: crate::ui::multiplayer_setup::SetupFlavor::Wol,
                modern: false,
            },
            false,
        );
        protocol.received_preview = Some((
            1,
            crate::map::preview::DecodedPreview {
                width: 1,
                height: 1,
                rgba: vec![0, 0, 0, 255],
            },
        ));
        protocol.accept_preview_bounds(Some(bounds.clone()));
        let mut selected = launch;
        selected.options.short_game = !selected.options.short_game;
        let changed = session
            .network_map_requires_verification(&selected, &metadata)
            .unwrap();
        assert!(!changed);
        protocol.invalidate_received_preview(changed);
        assert_eq!(protocol.received_preview_bounds(), Some(&bounds));
        assert!(
            protocol.received_preview().is_some(),
            "same-source Use Map lost the completed preview"
        );
        metadata.effective_digest = "c".repeat(64);
        let changed = session
            .network_map_requires_verification(&selected, &metadata)
            .unwrap();
        assert!(
            changed,
            "changed include closure must invalidate the image and markers"
        );
        protocol.invalidate_received_preview(changed);
        assert!(
            protocol.received_preview_bounds().is_none() && protocol.received_preview().is_none()
        );
    }

    /// VERA: a room's seed of any name is a generated map, as the loader and
    /// the rules agreement read it, so LAN and online transfer it alike.
    #[test]
    fn every_seed_name_is_a_generated_selection() {
        use crate::app::match_runtime::session::NetworkReturnContext;
        let fixture = crate::test_fixture::json("tools/map_observation.command-bar.example.json");
        for (file, generated) in [
            ("RandMap.Sed", true),
            ("Saved.sed", true),
            ("Authored.map", false),
        ] {
            let mut launch: crate::skirmish_launch::SkirmishLaunchSession =
                serde_json::from_value(fixture["launch"].clone()).unwrap();
            launch.selected_map_file = Some(file.into());
            let mut session = MatchSession::default();
            session.enter_network(NetworkReturnContext::Wol);
            session
                .accept_network_setup(launch, true, None, false)
                .unwrap();
            assert_eq!(generated_selection(&session), generated, "{file}");
        }
    }

    /// A seed other than `RandMap.Sed` would pass setup as generated and
    /// fail only at load, without the guest's start staging.
    #[test]
    fn a_room_takes_no_seed_but_randmap_sed() {
        assert!(validate_room_map_name("randmap.sed").is_ok());
        assert!(validate_room_map_name("Authored.map").is_ok());
        assert!(validate_room_map_name("Saved.sed").is_err());
    }

    /// A room takes only a seed's complete canonical record, which for a
    /// generated map for thirty (VERA) runs past the native 37 numbers and
    /// 512 characters. The lobby checks the record with its own copy of
    /// these rules, and its tests read the same cases.
    #[test]
    fn generated_staging_gives_the_shared_cases_their_answers() {
        let cases = &crate::test_fixture::json("tests/fixtures/lobby/start_staging.json")["cases"];
        for case in cases.as_array().unwrap() {
            let text = case["start_staging"].as_str().unwrap();
            let capacity = case["capacity"].as_i64().unwrap() as i32;
            let accepted = checked_staging(text, capacity).is_ok();
            assert_eq!(
                Some(accepted),
                case["accepted"].as_bool(),
                "{}",
                case["case"]
            );
        }
    }
}
