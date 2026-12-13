//! Shared network-map metadata, generated staging, and transfer identity
//! validation (`Layer::Match`).

use anyhow::{Result, anyhow, ensure};

use crate::app::frontend::skirmish_session::MultiplayerShellRuntime;
use crate::app::match_runtime::session::{MatchSession, NetworkMapMetadata};
use crate::map::source::TransferResource;
use crate::util::config::GameConfig;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AssetMetadata {
    pub source_sha256: String,
    pub byte_length: usize,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct GeneratedMapManifest {
    pub start_staging: String,
    pub preview: AssetMetadata,
}

/// The longest W record a room takes: thirty slots of four values, each at
/// most eleven characters and a comma, fit with room to spare.
pub const MAX_STAGING_TEXT: usize = 2048;

/// The native W parser remains authoritative. Network admission also requires a
/// complete canonical table for the selected seed, before any start is ready.
pub fn checked_staging(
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
pub fn generated_selection(session: &MatchSession) -> bool {
    // The host keeps its previous selection to restore after leaving a campaign.
    session.campaign_room().is_none()
        && session
            .network_setup()
            .and_then(|launch| launch.selected_map_file.as_deref())
            .is_some_and(crate::map::rmg::is_seed_selection)
}

/// A host's map name a room takes: a valid logical name, and no seed but
/// `RandMap.Sed`, the only seed the catalog lists and the one name the
/// guest's start staging (`AcceptedRmgStartStaging::from_retained_staging`)
/// and map admission (`0x005E5500`) take. Any other seed would pass setup as
/// a [`generated_selection`] and fail only at load.
pub fn validate_room_map_name(file: &str) -> Result<()> {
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
pub fn transfer_length(metadata: &NetworkMapMetadata) -> Result<usize> {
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

pub fn host_generated_manifest(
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

pub fn accept_generated_manifest(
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

pub fn staging_digest(runtime: &MultiplayerShellRuntime, session: &MatchSession) -> String {
    if generated_selection(session) {
        crate::util::sha256::sha256_hex(runtime.start_staging().to_w_text().as_bytes())
    } else {
        String::new()
    }
}
