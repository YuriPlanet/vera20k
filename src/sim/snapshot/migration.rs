//! Explicit conversions between audited Milestone 2 player-save layouts.
//!
//! Milestone 2 starts a clean save-format epoch (`SNAPSHOT_ENVELOPE_VERSION = 3`).
//! Pre-Milestone-2 saves remain listable in the save browser via
//! [`GameSnapshot::read_metadata`], while layout conversion only admits audited
//! Milestone 2+ source layouts once added here.

use super::{
    GameSnapshot, GameSnapshotHeader, SnapshotError, save_codec, snapshot_layout,
};

/// The first epoch-3 writer. It stored the same dense entity state, but
/// predates corridor orders and several optional Phobos fields. A native
/// read can supply their defaults without rewriting the user's save.
pub(super) const INITIAL_EPOCH_3: u32 = 0xeb08_c6fb;

/// The writer with approach and arrival orders, before voluntary pacing.
pub(super) const BEFORE_PACING: u32 = 0xbdd4_9946;

pub(super) fn known_previous(layout: u32) -> bool {
    matches!(layout, INITIAL_EPOCH_3 | BEFORE_PACING)
}

pub(super) fn decode_previous(bytes: &[u8], source: u32) -> Result<GameSnapshot, SnapshotError> {
    let layout = match source {
        INITIAL_EPOCH_3 => initial_layout(),
        BEFORE_PACING => save_codec::PreviousLayout {
            absent_fields: &[("PathBatch", &["paced"])],
            common_absent_fields: &[],
            absent_fills: &[("PathBatch", "paced", &[0; 8])],
            removed_fields: &[],
            absent_variants: &[],
        },
        _ => return Err(SnapshotError::LayoutMismatch {
            expected: snapshot_layout(),
            found: source,
        }),
    };
    let (mut snapshot, rest): (GameSnapshot, _) = save_codec::deserialize_previous_with_removals(
        bytes,
        layout,
        &mut Vec::new(),
        &mut Vec::new(),
    )?;
    if !rest.is_empty() {
        return Err(save_codec::Error::Custom("trailing bytes in epoch-3 save".into()).into());
    }
    snapshot.layout = snapshot_layout();
    // New type defaults and the newer corridor rules enter the rules digest.
    // Use the converted-save policy only after the audited layout decoded.
    snapshot.rules_hash = CONVERTED_RULES_HASH;
    Ok(snapshot)
}

fn initial_layout() -> save_codec::PreviousLayout {
    save_codec::PreviousLayout {
        absent_fields: &[
            (
                "NativeRulesRegistryState",
                &["rules_timer_blink_color_scheme"],
            ),
            ("InfantryArt", &["secondary_fire_sequence_land_only"]),
            ("GameEntity", &["keep_target_on_move"]),
            (
                "TechnoTypeReferences",
                &[
                    "destroy_anim_random",
                    "deploying_anims",
                    "deploying_anim_keep_unit_visible",
                    "deploying_anim_reverse_for_undeploy",
                    "deploying_anim_use_unit_drawer",
                    "deploying_anim_allow_any_direction",
                    "deploy_dir",
                    "is_simple_deployer_consider_pathfinding",
                    "is_simple_deployer_disallowed_land_types",
                ],
            ),
            ("PathBatch", &["arrivals", "paced", "files"]),
        ],
        common_absent_fields: &[],
        absent_fills: &[
            (
                "NativeRulesRegistryState",
                "rules_timer_blink_color_scheme",
                &[5, 0, 0, 0],
            ),
            ("PathBatch", "arrivals", &[0; 8]),
            ("PathBatch", "paced", &[0; 8]),
            ("PathBatch", "files", &[0; 8]),
            (
                "TechnoTypeReferences",
                "deploying_anim_reverse_for_undeploy",
                &[1],
            ),
            (
                "TechnoTypeReferences",
                "deploying_anim_use_unit_drawer",
                &[1],
            ),
        ],
        removed_fields: &[],
        absent_variants: &[],
    }
}

/// Sentinel rules digest for a converted save: the loader uses the game's
/// active rules rather than demanding an older writer's digest.
pub const CONVERTED_RULES_HASH: u64 = 0;

#[derive(Debug, thiserror::Error)]
pub enum MigrationError {
    #[error("the save uses an unsupported source layout {0:#010x}")]
    UnsupportedSource(u32),
    #[error("the save is already in the current layout")]
    AlreadyCurrent,
    #[error("entity {0} has an invalid saved map tunnel or path cursor")]
    InvalidTunnelTransit(u64),
    #[error(transparent)]
    HeaderOrState(#[from] SnapshotError),
    #[error(transparent)]
    Decode(#[from] save_codec::Error),
}

/// Whether the header names an audited Milestone 2 source layout that this
/// build can convert. Clean epoch 3 admits no pre-Milestone-2 layouts.
pub fn supports(_header: &GameSnapshotHeader) -> bool {
    false
}

/// Validate a save's preamble for migration without mutating `bytes`.
///
/// Epoch 3 starts fresh with no pre-Milestone-2 converters: current saves return
/// [`MigrationError::AlreadyCurrent`], pre-Milestone-2 envelope versions return
/// [`MigrationError::HeaderOrState`] with
/// [`SnapshotError::EnvelopeVersionMismatch`], and unknown epoch-3 layouts
/// return [`MigrationError::UnsupportedSource`].
pub fn migrate(bytes: &mut Vec<u8>) -> Result<(), MigrationError> {
    let preamble = GameSnapshot::read_preamble(bytes)?;
    GameSnapshot::validate_version(preamble.envelope_version)?;
    if preamble.layout == snapshot_layout() {
        return Err(MigrationError::AlreadyCurrent);
    }
    Err(MigrationError::UnsupportedSource(preamble.layout))
}

/// Convert `bytes` to the current layout with a replacement save description.
pub fn migrate_named(mut bytes: Vec<u8>, _description: &str) -> Result<Vec<u8>, MigrationError> {
    migrate(&mut bytes)?;
    Ok(bytes)
}

#[cfg(all(test, tests_sim_snapshot))]
mod tests {
    use super::*;
    use crate::sim::snapshot::{
        GameSnapshotPreamble, SNAPSHOT_ENVELOPE_VERSION, SNAPSHOT_PRODUCT_MAGIC,
    };
    use crate::sim::world::Simulation;

    #[test]
    fn clean_milestone2_epoch_refuses_pre_m2_and_current_without_mutating_bytes() {
        let mut current = GameSnapshot::save_validated(&Simulation::new(), 1, 2, "epoch3", 3);
        let current_before = current.clone();
        let current_header = GameSnapshot::read_header(&current).unwrap();
        assert_eq!(current_header.envelope_version, SNAPSHOT_ENVELOPE_VERSION);
        assert!(!supports(&current_header));
        assert!(matches!(
            migrate(&mut current),
            Err(MigrationError::AlreadyCurrent)
        ));
        assert_eq!(current, current_before);

        let mut pre_m2 = save_codec::serialize(&GameSnapshotPreamble {
            product_magic: SNAPSHOT_PRODUCT_MAGIC,
            envelope_version: 2,
            layout: 0xE803_4946,
        })
        .unwrap();
        let pre_m2_before = pre_m2.clone();
        assert!(matches!(
            migrate(&mut pre_m2),
            Err(MigrationError::HeaderOrState(
                SnapshotError::EnvelopeVersionMismatch {
                    expected: SNAPSHOT_ENVELOPE_VERSION,
                    found: 2,
                }
            ))
        ));
        assert_eq!(pre_m2, pre_m2_before);

        let mut foreign_m2 = save_codec::serialize(&GameSnapshotPreamble {
            product_magic: SNAPSHOT_PRODUCT_MAGIC,
            envelope_version: SNAPSHOT_ENVELOPE_VERSION,
            layout: snapshot_layout() ^ 1,
        })
        .unwrap();
        let foreign_before = foreign_m2.clone();
        assert!(matches!(
            migrate(&mut foreign_m2),
            Err(MigrationError::UnsupportedSource(found)) if found == (snapshot_layout() ^ 1)
        ));
        assert_eq!(foreign_m2, foreign_before);
    }
}
