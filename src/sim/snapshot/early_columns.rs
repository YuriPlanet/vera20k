//! Read the three local column-store writers. Keep the released save
//! format on disk, including all of its existing migration paths.

use super::migration::{CONVERTED_RULES_HASH, lacking};
use super::{GameSnapshot, SNAPSHOT_ENVELOPE_VERSION, SnapshotError, save_codec, snapshot_layout};

/// The first epoch-3 writer. It stored the same dense entity state, but
/// predates corridor orders and several optional Phobos fields. A native
/// read can supply their defaults without rewriting the user's save.
pub(super) const INITIAL_EPOCH_3: u32 = 0xeb08_c6fb;

/// The writer with approach and arrival orders, before voluntary pacing.
pub(super) const BEFORE_PACING: u32 = 0xbdd4_9946;

/// The coordinated movement writer predates the optional adaptive AI state.
pub(super) const BEFORE_ADAPTIVE: u32 = 0x83c8d9ba;

/// The layouts this module reads. What each lacks is in the migration's history
/// with every other layout's.
pub(super) const LAYOUTS: [u32; 3] = [INITIAL_EPOCH_3, BEFORE_PACING, BEFORE_ADAPTIVE];

pub(super) fn accepts(version: u32, layout: u32) -> bool {
    version == 3 && LAYOUTS.contains(&layout)
}

pub(super) fn decode(bytes: &[u8], source: u32) -> Result<GameSnapshot, SnapshotError> {
    let layout = LAYOUTS
        .contains(&source)
        .then(|| lacking(source))
        .flatten()
        .ok_or(SnapshotError::LayoutMismatch {
            expected: snapshot_layout(),
            found: source,
        })?;

    let (mut snapshot, rest): (GameSnapshot, _) =
        crate::sim::game_entity::read_early_columns(|| {
            save_codec::deserialize_previous_with_removals(
                bytes,
                layout,
                &mut Vec::new(),
                &mut Vec::new(),
                &mut Vec::new(),
            )
        })?;
    if !rest.is_empty() {
        return Err(save_codec::Error::Custom("trailing bytes in epoch-3 save".into()).into());
    }
    snapshot.envelope_version = SNAPSHOT_ENVELOPE_VERSION;
    snapshot.layout = snapshot_layout();
    // New type defaults and the newer corridor rules enter the rules digest.
    // Use the converted-save policy only after the audited layout decoded.
    snapshot.rules_hash = CONVERTED_RULES_HASH;
    Ok(snapshot)
}
