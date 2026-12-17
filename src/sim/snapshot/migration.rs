//! Explicit conversions between audited player-save layouts.

use super::{
    GameSnapshot, GameSnapshotHeader, GameSnapshotPreamble, SNAPSHOT_ENVELOPE_VERSION,
    SNAPSHOT_PRODUCT_MAGIC, SnapshotError, save_codec, snapshot_layout,
};
use crate::sim::snapshot_restore::ManagerStores;

pub(super) mod writer_lists;

pub(super) use writer_lists::previous_layout;
use writer_lists::{
    COMMANDER_FACTORY_ORDERS, COMMANDER_ORDERS_AND_NPATCH_SIDES, DERELICT_POWER_LATCH,
    KRATOS_AIRCRAFT_ATTITUDE, NPATCH_MANAGER_STORES, RA2_BASE_DEFENSE, V0_3_8_AND_0_3_9,
};

const MIGRATION_ENVELOPE_VERSION: u32 = 2;

/// The rules digest a converted save carries: the loader takes the rules the
/// game has instead of proving the digest the old writer computed, whose
/// recipe changes with most rules ports. The world keeps its saved processed
/// rules; the next ordinary save records the current digest.
pub const CONVERTED_RULES_HASH: u64 = 0;

#[derive(Debug, thiserror::Error)]
pub enum MigrationError {
    #[error("this build cannot write the audited migration target (layout {0:#010x})")]
    UnsupportedTarget(u32),
    #[error("the save uses an unsupported source layout {0:#010x}")]
    UnsupportedSource(u32),
    #[error("the save is already in the current layout")]
    AlreadyCurrent,
    #[error("unexpected bytes after the saved world")]
    TrailingBytes,
    #[error("the older factory record contains an invalid completion flag")]
    InvalidFactoryCompletion,
    #[error("the older save contains an invalid building power latch")]
    InvalidBuildingPower,
    #[error("converted save edits overlap or overflow")]
    OverlappingEdits,
    #[error("entity {0} has an invalid saved map tunnel or path cursor")]
    InvalidTunnelTransit(u64),
    #[error(transparent)]
    HeaderOrState(#[from] SnapshotError),
    #[error(transparent)]
    Decode(#[from] save_codec::Error),
}

/// Whether the header names a supported source for this build. Eligibility
/// only uses metadata. Conversion must still validate the saved world.
pub fn supports(header: &GameSnapshotHeader) -> bool {
    header.product_magic == SNAPSHOT_PRODUCT_MAGIC
        && header.envelope_version == MIGRATION_ENVELOPE_VERSION
        && header.layout != snapshot_layout()
        && previous_layout(header.layout).is_some()
        && header.compatibility().matches_build()
        && SNAPSHOT_ENVELOPE_VERSION == MIGRATION_ENVELOPE_VERSION
        && snapshot_layout() == KRATOS_AIRCRAFT_ATTITUDE
}

fn validate_old_power_latches(snapshot: &GameSnapshot) -> Result<(), MigrationError> {
    if snapshot.sim.has_derelict_building() {
        return Err(MigrationError::InvalidBuildingPower);
    }
    Ok(())
}

/// Decode the entire historical world, then publish only the audited wire
/// changes. Older AlphaShapes belonged to Technos and never listened for
/// Anim expiry. Before alternate-theater art support, each retained image had
/// only its stock Arctic setting and latch. Keep both exactly as saved.
pub fn migrate(bytes: &mut Vec<u8>) -> Result<(), MigrationError> {
    // A failed earlier conversion can leave bombs decoded from its entity
    // caches in the thread-local compatibility map. Every conversion starts
    // from its own bytes, so drop that state before this decode can add to it.
    crate::sim::game_entity::clear_legacy_bomb_decode();
    crate::sim::game_entity::clear_legacy_miner_decode();
    crate::sim::game_entity::clear_legacy_slave_manager_decode();
    crate::sim::game_entity::clear_legacy_spawn_manager_decode();
    let target = snapshot_layout();
    if SNAPSHOT_ENVELOPE_VERSION != MIGRATION_ENVELOPE_VERSION || target != KRATOS_AIRCRAFT_ATTITUDE
    {
        return Err(MigrationError::UnsupportedTarget(target));
    }

    let preamble = GameSnapshot::read_preamble(bytes)?;
    GameSnapshot::validate_version(preamble.envelope_version)?;
    if preamble.layout == target {
        return Err(MigrationError::AlreadyCurrent);
    }
    let previous = previous_layout(preamble.layout)
        .ok_or(MigrationError::UnsupportedSource(preamble.layout))?;
    GameSnapshot::read_compatible_header(bytes)?;

    let mut missing_fields = Vec::new();
    let mut removed_fields = Vec::new();
    let mut snapshot;
    {
        let (mut decoded, remainder): (GameSnapshot, _) =
            save_codec::deserialize_previous_with_removals(
                bytes,
                previous,
                &mut missing_fields,
                &mut removed_fields,
            )?;
        if !remainder.is_empty() {
            return Err(MigrationError::TrailingBytes);
        }
        // Manager stores came after commander orders. Only the first
        // manager-store layout predates the derelict power latch. Keep
        // the older branches explicit so later saves retain both flags.
        let legacy = previous.uses_legacy_entity_manager_caches();
        if (legacy && preamble.layout != DERELICT_POWER_LATCH)
            || preamble.layout == NPATCH_MANAGER_STORES
        {
            validate_old_power_latches(&decoded)?;
        }
        if legacy
            && !matches!(
                preamble.layout,
                COMMANDER_FACTORY_ORDERS
                    | COMMANDER_ORDERS_AND_NPATCH_SIDES
                    | RA2_BASE_DEFENSE
                    | DERELICT_POWER_LATCH
            )
            && decoded.sim.has_commander_ordered_factory()
        {
            return Err(MigrationError::InvalidFactoryCompletion);
        }
        GameSnapshot::validate_admitted(&mut decoded)?;
        let resources = decoded.require_player_resources()?;
        if preamble.layout == V0_3_8_AND_0_3_9 {
            for (id, entity) in decoded.sim.entities().iter_sorted() {
                if let Some(transit) = entity.low_bridge_tube_state()
                    && !valid_old_transit(*transit, resources.terrain())
                {
                    return Err(MigrationError::InvalidTunnelTransit(id));
                }
            }
        }
        snapshot = decoded;
    }

    let manager_block = if !previous.uses_legacy_entity_manager_caches() {
        Vec::new()
    } else {
        // The old entity caches are the only copies of the six manager records in
        // this save. Move them into their stores, then write the current block.
        let stores = ManagerStores::from_entity_caches(&snapshot.sim);
        stores.install(&mut snapshot.sim);
        snapshot.manager_stores = ManagerStores::capture(&snapshot.sim);
        save_codec::serialize(&snapshot.manager_stores)?
    };

    let target_preamble = save_codec::serialize(&GameSnapshotPreamble {
        layout: target,
        ..preamble
    })?;
    // Both edit lists are produced by the successful sequential decoder, in
    // wire order. Copy every surviving byte once, supplying the bytes each new
    // field read as and dropping the old manager caches, then append the
    // stores block.
    let added: usize = missing_fields.iter().map(|&(_, fill)| fill.len()).sum();
    let removed: usize = removed_fields.iter().map(|&(_, width)| width).sum();
    if missing_fields.iter().any(|&(offset, _)| {
        removed_fields
            .iter()
            .any(|&(start, width)| offset > start && offset < start + width)
    }) {
        return Err(MigrationError::OverlappingEdits);
    }
    missing_fields.sort_by_key(|&(offset, _)| offset);
    removed_fields.sort_by_key(|&(offset, _)| offset);
    let capacity = bytes
        .len()
        .checked_sub(removed)
        .and_then(|length| length.checked_add(added))
        .and_then(|length| length.checked_add(manager_block.len()))
        .ok_or(MigrationError::OverlappingEdits)?;
    let mut converted = Vec::with_capacity(capacity);
    let mut cursor = 0;
    let mut missing = missing_fields.iter().peekable();
    let mut removed = removed_fields.iter().peekable();
    loop {
        let next_missing = missing.peek().map_or(usize::MAX, |&&(offset, _)| offset);
        let next_removed = removed.peek().map_or(usize::MAX, |&&(offset, _)| offset);
        if next_missing == usize::MAX && next_removed == usize::MAX {
            break;
        }
        if next_missing <= next_removed {
            let &(offset, fill) = missing.next().expect("peeked missing field");
            converted.extend_from_slice(&bytes[cursor..offset]);
            converted.extend_from_slice(fill);
            cursor = offset;
        } else {
            let &(offset, width) = removed.next().expect("peeked removed field");
            converted.extend_from_slice(&bytes[cursor..offset]);
            cursor = offset + width;
        }
    }
    converted.extend_from_slice(&bytes[cursor..]);
    converted.extend_from_slice(&manager_block);
    converted
        .get_mut(..target_preamble.len())
        .ok_or(save_codec::Error::UnexpectedEnd)?
        .copy_from_slice(&target_preamble);
    *bytes = converted;
    Ok(())
}

/// Convert the world, then replace its variable-length browser description.
/// Keep all bytes following the metadata, including state the runtime resets
/// when a player loads the result.
pub fn migrate_named(mut bytes: Vec<u8>, description: &str) -> Result<Vec<u8>, MigrationError> {
    let tail = {
        let preamble = GameSnapshot::read_preamble(&bytes)?;
        GameSnapshot::validate_version(preamble.envelope_version)?;
        if SNAPSHOT_ENVELOPE_VERSION != MIGRATION_ENVELOPE_VERSION
            || snapshot_layout() != KRATOS_AIRCRAFT_ATTITUDE
        {
            return Err(MigrationError::UnsupportedTarget(snapshot_layout()));
        }
        if preamble.layout == snapshot_layout() {
            return Err(MigrationError::AlreadyCurrent);
        }
        let previous = previous_layout(preamble.layout)
            .ok_or(MigrationError::UnsupportedSource(preamble.layout))?;
        let mut missing_fields = Vec::new();
        let mut removed_fields = Vec::new();
        let (_, tail) = save_codec::deserialize_previous_with_removals::<GameSnapshot>(
            &bytes,
            previous,
            &mut missing_fields,
            &mut removed_fields,
        )?;
        let body_len = bytes.len() - tail.len();
        bytes.split_off(body_len)
    };
    migrate(&mut bytes)?;
    let (mut header, world): (GameSnapshotHeader, _) =
        save_codec::deserialize_with_remainder(&bytes)?;
    let header_len = bytes.len() - world.len();
    header.description = description.to_owned();
    header.rules_hash = CONVERTED_RULES_HASH;
    let replacement = save_codec::serialize(&header)?;
    // A longer name needs only a few extra bytes, even for a very large world.
    bytes.reserve_exact(replacement.len().saturating_sub(header_len));
    bytes.splice(..header_len, replacement);
    bytes.extend_from_slice(&tail);
    Ok(bytes)
}

// v0.3.8 and v0.3.9's tube_word admitted only IDs 0..=127 and explicit
// nonempty paths. UnitClass::TubeMovement (0x007359F0) and its infantry
// counterpart (0x0051B350) still consume the same cursor and target XYZ.
// A blocked exit legitimately holds cursor == path length between turns.
fn valid_old_transit(
    state: crate::sim::movement::tube_movement::LowBridgeTubeMovementState,
    terrain: &crate::map::resolved_terrain::SavedTerrainTemplate,
) -> bool {
    state.tube_id().0 <= i8::MAX as u16
        && terrain.tube(state.tube_id()).is_some_and(|tube| {
            tube.source == crate::map::tube_facts::TubeSource::ExplicitMap
                && tube.path_len() > 0
                && usize::from(state.cursor()) <= tube.path_len()
        })
}

#[cfg(all(test, tests_sim_snapshot))]
mod tests;
