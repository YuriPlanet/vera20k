//! Explicit conversions between audited Milestone 2 player-save layouts.
//!
//! Milestone 2 starts a clean save-format epoch (`SNAPSHOT_ENVELOPE_VERSION = 3`).
//! Pre-Milestone-2 saves remain listable in the save browser via
//! [`GameSnapshot::read_metadata`], while layout conversion only admits audited
//! Milestone 2+ source layouts once added here.

use super::{
    GameSnapshot, GameSnapshotHeader, SNAPSHOT_ENVELOPE_VERSION, SnapshotError, save_codec,
    snapshot_layout,
};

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
    use crate::sim::snapshot::GameSnapshotPreamble;
    use crate::sim::snapshot::SNAPSHOT_PRODUCT_MAGIC;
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
