//! Explicit conversions between audited player-save layouts.

use super::{
    GameSnapshot, GameSnapshotHeader, GameSnapshotPreamble, SNAPSHOT_ENVELOPE_VERSION,
    SNAPSHOT_PRODUCT_MAGIC, SNAPSHOT_TAIL_FIELDS, SnapshotError, save_codec, snapshot_layout,
};
use crate::sim::snapshot_restore::ManagerStores;

mod history;

use history::NewValue;
#[cfg(test)]
pub(super) use history::layouts;
pub(super) use history::{CURRENT, lacking};

/// `KratosAeState::default()` as the codec writes it: empty lists and options,
/// zero clocks and flags, and identity stat multipliers (1.0 for firepower,
/// armor, speed, rate of fire and range multiplier).
pub(super) const KRATOS_AE_STATE_DEFAULT: &[u8] = &[
    0, 0, 0, 0, 0, 0, 0, 0, // instances: empty Vec
    0, // stand_link: None
    0, 0, 0, 0, 0, 0, 0, 0, // delay_timers: empty Vec
    0, // initial_attach_done
    0, 0, 0, 0, 0, 0, 0, 0, // passenger_ids: empty Vec
    0, 0, 0, 0, // body_spin_time
    0, // body_spin_flip
    0, 0, 0, 0, // turret_spin_time
    0, // turret_spin_flip
    0, // attack_beacon_recruited
    0, 0, 0, 0, 0, 0, 0, 0, // simulate_bursts: empty Vec
    0, 0, 0, 0, 0, 0, 0, 0, // stand_train_marks: empty Vec
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // stand_train_last_location
    0, 0, 0, 0, 0, 0, 0, 0, // stand_train_total_mileage
    0, 0, 0, 0, 0, 0, 0xF0, 0x3F, // firepower: 1.0
    0, 0, 0, 0, 0, 0, 0xF0, 0x3F, // armor: 1.0
    0, 0, 0, 0, 0, 0, 0xF0, 0x3F, // speed: 1.0
    0, 0, 0, 0, 0, 0, 0xF0, 0x3F, // rof: 1.0
    0, 0, 0, 0, 0, 0, 0xF0, 0x3F, // range_multiplier: 1.0
    0, 0, 0, 0, 0, 0, 0, 0, // range_cell: 0.0
    0, 0, 0, 0, 0, // cloakable, force_decloak, disable_weapon, deselect, freeze
    0, 0, 0, 0, // no_money_no_talk
    0, // paintball: None
    0, // immune: None
];
/// `Some(KratosAeCatalog::default())` as the codec writes it: the `Some` tag
/// followed by an empty type list.
pub(super) const KRATOS_AE_CATALOG_DEFAULT: &[u8] = &[1, 0, 0, 0, 0, 0, 0, 0, 0];
/// `PhobosSuperWeaponMetadata::default()` as the codec writes it: empty
/// techno lists and collections, `AllowPlayer`/`AllowAI` on,
/// `LimboKill.AffectsHouse=owner`, the `Next`/`Link`/`Detonate` constructor
/// switches, `TabIndex=1`, `SW.Shots=-1` and empty activation messages.
/// Zero bytes would turn availability and the effect defaults off.
pub(super) const PHOBOS_SUPER_WEAPON_METADATA_DEFAULT: &[u8] = &[
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 1, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 255, 255, 255, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];

const MIGRATION_ENVELOPE_VERSION: u32 = 2;
/// The stock desktop v0.3.8 and v0.3.9 writers share this layout.
const V0_3_8_AND_0_3_9: u32 = 0xFD30_A463;

/// The rules digest of an ordinary converted save: the loader takes the rules the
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

/// Layouts that shipped with a release, and the label shown beside saves in
/// that layout. Adjacent releases sharing one layout name both releases.
const RELEASED_LAYOUT_VERSIONS: &[(u32, &str)] = &[
    (0xFD30_A463, "v0.3.8/v0.3.9"),
    (0x9BB2_0D64, "v0.4.0"),
    (0xCADF_6067, "v0.4.1"),
    (0x9909_B4E7, "v0.4.2"),
    (0xC347_5E7D, "v0.4.3"),
    (0xD745_1610, "v0.4.4"),
    (0xCB17_F74B, "v0.4.5"),
    (0xE4D8_B70C, "v0.4.6"),
    (0x9F61_3D16, "v0.4.7"),
    (0xCD11_912E, "v0.4.8"),
    (0xC63F_75CC, "v0.4.9"),
    (0xDAF7_AA05, "v0.5.0"),
    (0xE752_322A, "v0.5.1"),
    (0xE6BC_4DF9, "v0.5.2"),
    (0x8FD1_415D, "v0.5.3"),
    (0xBCC8_2534, "v0.5.4"),
];

/// The release label shown beside a saved game. New saves carry their writer's
/// version in the header; older saves fall back to their saved layout id, and
/// `current_version` labels this build's not-yet-released layout.
pub fn save_version_label(header: &GameSnapshotHeader, current_version: &str) -> Option<String> {
    let stored = header.build_version.trim();
    if !stored.is_empty() {
        return Some(if stored.starts_with('v') {
            stored.to_owned()
        } else {
            format!("v{stored}")
        });
    }
    if header.layout == snapshot_layout() {
        Some(format!("v{current_version}"))
    } else {
        RELEASED_LAYOUT_VERSIONS
            .iter()
            .find_map(|&(released, version)| {
                (released == header.layout).then_some(version.to_owned())
            })
    }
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
        && snapshot_layout() == CURRENT
}

/// What a save with layout `source` lacks, for the layouts a conversion reads.
/// The column writers' saves are read in place by `early_columns`.
pub(super) fn previous_layout(source: u32) -> Option<save_codec::PreviousLayout> {
    if super::early_columns::LAYOUTS.contains(&source) {
        return None;
    }
    lacking(source)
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
    if SNAPSHOT_ENVELOPE_VERSION != MIGRATION_ENVELOPE_VERSION || target != CURRENT {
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
    let mut rewritten_fields = Vec::new();
    let mut snapshot;
    {
        let (mut decoded, remainder): (GameSnapshot, _) =
            save_codec::deserialize_previous_with_removals(
                bytes,
                previous,
                &mut missing_fields,
                &mut removed_fields,
                &mut rewritten_fields,
            )?;
        if !remainder.is_empty() {
            return Err(MigrationError::TrailingBytes);
        }
        // A writer that knew neither value cannot have stored it, so a save
        // of its layout that holds one is not what it claims to be.
        if !history::can_hold(preamble.layout, NewValue::DerelictPower) {
            validate_old_power_latches(&decoded)?;
        }
        if !history::can_hold(preamble.layout, NewValue::CommanderFactoryOrder)
            && decoded.sim.has_commander_ordered_factory()
        {
            return Err(MigrationError::InvalidFactoryCompletion);
        }
        GameSnapshot::validate_admitted(&mut decoded)?;
        let resources = decoded.require_player_resources()?;
        if preamble.layout == V0_3_8_AND_0_3_9 {
            for (id, _entity) in decoded.sim.entities().iter_sorted() {
                if let Some(transit) = decoded.sim.entities().low_bridge_tube_state(id)
                    && !valid_old_transit(transit, resources.terrain())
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
    // A legacy save has no manager-stores block, so the converter appends it after
    // the old bytes. Fields declared after `manager_stores` must still follow that
    // block: hold their missing-field fills to append after it.
    let mut tail_fills = Vec::new();
    if !manager_block.is_empty() {
        let missing_tail = SNAPSHOT_TAIL_FIELDS
            .iter()
            .filter(|field| {
                previous
                    .absent_fields
                    .iter()
                    .chain(previous.common_absent_fields.iter())
                    .chain(previous.always_absent_fields.iter())
                    .any(|(owner, fields)| *owner == "GameSnapshot" && fields.contains(field))
            })
            .count();
        let split = missing_fields
            .len()
            .checked_sub(missing_tail)
            .ok_or(MigrationError::OverlappingEdits)?;
        for (offset, fill) in missing_fields.split_off(split) {
            if offset != bytes.len() {
                return Err(MigrationError::OverlappingEdits);
            }
            tail_fills.push(fill);
        }
    }

    let target_preamble = save_codec::serialize(&GameSnapshotPreamble {
        layout: target,
        ..preamble
    })?;
    // Copy every surviving byte once, supplying the bytes each new field read
    // as, widening fields the old writer stored narrower, and dropping the
    // old manager caches, then append the stores block.
    enum Edit<'a> {
        Insert(usize, &'a [u8]),
        Remove(usize, usize),
        Replace(usize, usize, &'a [u8]),
    }
    let mut edits = Vec::new();
    for &(offset, fill) in &missing_fields {
        edits.push(Edit::Insert(offset, fill));
    }
    for &(offset, width) in &removed_fields {
        edits.push(Edit::Remove(offset, width));
    }
    for field in &rewritten_fields {
        edits.push(Edit::Replace(field.offset, field.span, &field.replacement));
    }
    edits.sort_by_key(|edit| {
        let (offset, order) = match edit {
            Edit::Insert(offset, _) => (*offset, 0),
            Edit::Remove(offset, _) | Edit::Replace(offset, _, _) => (*offset, 1),
        };
        (offset, order)
    });
    let added = edits
        .iter()
        .try_fold(0usize, |total, edit| match edit {
            Edit::Insert(_, fill) => total.checked_add(fill.len()),
            _ => Some(total),
        })
        .ok_or(MigrationError::OverlappingEdits)?;
    let removed = removed_fields
        .iter()
        .try_fold(0usize, |total, &(_, width)| total.checked_add(width))
        .ok_or(MigrationError::OverlappingEdits)?;
    let replaced_old = rewritten_fields
        .iter()
        .try_fold(0usize, |total, field| total.checked_add(field.span))
        .ok_or(MigrationError::OverlappingEdits)?;
    let replaced_new = rewritten_fields
        .iter()
        .try_fold(0usize, |total, field| {
            total.checked_add(field.replacement.len())
        })
        .ok_or(MigrationError::OverlappingEdits)?;
    let tail_added = tail_fills
        .iter()
        .try_fold(0usize, |total, fill| total.checked_add(fill.len()))
        .ok_or(MigrationError::OverlappingEdits)?;
    let capacity = bytes
        .len()
        .checked_sub(removed)
        .and_then(|length| length.checked_sub(replaced_old))
        .and_then(|length| length.checked_add(added))
        .and_then(|length| length.checked_add(replaced_new))
        .and_then(|length| length.checked_add(tail_added))
        .and_then(|length| length.checked_add(manager_block.len()))
        .ok_or(MigrationError::OverlappingEdits)?;
    let mut converted = Vec::with_capacity(capacity);
    let mut cursor = 0;
    for edit in edits {
        match edit {
            Edit::Insert(offset, fill) => {
                if offset < cursor || offset > bytes.len() {
                    return Err(MigrationError::OverlappingEdits);
                }
                converted.extend_from_slice(&bytes[cursor..offset]);
                converted.extend_from_slice(fill);
                cursor = offset;
            }
            Edit::Remove(offset, width) => {
                let end = offset
                    .checked_add(width)
                    .filter(|&end| offset >= cursor && end <= bytes.len())
                    .ok_or(MigrationError::OverlappingEdits)?;
                converted.extend_from_slice(&bytes[cursor..offset]);
                cursor = end;
            }
            Edit::Replace(offset, width, replacement) => {
                let end = offset
                    .checked_add(width)
                    .filter(|&end| offset >= cursor && end <= bytes.len())
                    .ok_or(MigrationError::OverlappingEdits)?;
                converted.extend_from_slice(&bytes[cursor..offset]);
                converted.extend_from_slice(replacement);
                cursor = end;
            }
        }
    }
    converted.extend_from_slice(&bytes[cursor..]);
    converted.extend_from_slice(&manager_block);
    for fill in tail_fills {
        converted.extend_from_slice(fill);
    }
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
    let (tail, keep_rules_hash) = {
        let preamble = GameSnapshot::read_preamble(&bytes)?;
        GameSnapshot::validate_version(preamble.envelope_version)?;
        if SNAPSHOT_ENVELOPE_VERSION != MIGRATION_ENVELOPE_VERSION || snapshot_layout() != CURRENT {
            return Err(MigrationError::UnsupportedTarget(snapshot_layout()));
        }
        if preamble.layout == snapshot_layout() {
            return Err(MigrationError::AlreadyCurrent);
        }
        let previous = previous_layout(preamble.layout)
            .ok_or(MigrationError::UnsupportedSource(preamble.layout))?;
        let mut missing_fields = Vec::new();
        let mut removed_fields = Vec::new();
        let mut rewritten_fields = Vec::new();
        let (snapshot, tail) = save_codec::deserialize_previous_with_removals::<GameSnapshot>(
            &bytes,
            previous,
            &mut missing_fields,
            &mut removed_fields,
            &mut rewritten_fields,
        )?;
        // The offline profile requires an exact match on load. Preserve
        // the writer's digest, including any mismatch the loader must reject.
        let keep_rules_hash = snapshot
            .scenario_resources
            .as_ref()
            .is_some_and(|saved| saved.processed_rules().has_match_cheat_record());
        let body_len = bytes.len() - tail.len();
        (bytes.split_off(body_len), keep_rules_hash)
    };
    migrate(&mut bytes)?;
    let (mut header, world): (GameSnapshotHeader, _) =
        save_codec::deserialize_with_remainder(&bytes)?;
    let header_len = bytes.len() - world.len();
    header.description = description.to_owned();
    header.build_version = crate::util::version::GAME_VERSION.to_owned();
    if !keep_rules_hash {
        header.rules_hash = CONVERTED_RULES_HASH;
    }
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
