//! Read the three local column-store writers. Keep the released save
//! format on disk, including all of its existing migration paths.

use std::sync::OnceLock;

use super::migration::{self, CONVERTED_RULES_HASH};
use super::{GameSnapshot, SNAPSHOT_ENVELOPE_VERSION, SnapshotError, save_codec, snapshot_layout};

/// The first epoch-3 writer. It stored the same dense entity state, but
/// predates corridor orders and several optional Phobos fields. A native
/// read can supply their defaults without rewriting the user's save.
pub(super) const INITIAL_EPOCH_3: u32 = 0xeb08_c6fb;

/// The writer with approach and arrival orders, before voluntary pacing.
pub(super) const BEFORE_PACING: u32 = 0xbdd4_9946;

/// The coordinated movement writer predates the optional adaptive AI state.
pub(super) const BEFORE_ADAPTIVE: u32 = 0x83c8d9ba;

pub(super) fn accepts(version: u32, layout: u32) -> bool {
    version == 3 && matches!(layout, INITIAL_EPOCH_3 | BEFORE_PACING | BEFORE_ADAPTIVE)
}

pub(super) fn decode(bytes: &[u8], source: u32) -> Result<GameSnapshot, SnapshotError> {
    let Some(layout) = layout(source) else {
        return Err(SnapshotError::LayoutMismatch {
            expected: snapshot_layout(),
            found: source,
        });
    };
    let (mut snapshot, rest): (GameSnapshot, _) =
        crate::sim::game_entity::read_early_columns(|| {
            save_codec::deserialize_previous_with_removals(
                bytes,
                layout,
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

/// A struct and the fields of it a column writer lacked.
type Fields = (&'static str, &'static [&'static str]);

/// What the column format kept elsewhere or not at all, whatever the released
/// writers of its day stored.
const COLUMN_ONLY: &[Fields] = &[
    ("HouseState", &["command_driven", "driver_policy"]),
    ("ChronoWarp", &["warped_out"]),
    // The early writer stored this beside the last shot.
    ("Seldom", &["rearm_timer"]),
];

/// Values that later released writers added and no column writer stored, yet
/// which column saves are read as holding: a known mistake, kept because
/// correcting it changes what this build makes of those saves. A column save
/// holding a terrain type, a terrain object or an animation is misread from
/// there on. Removing an entry reads its values as absent.
const UNLISTED: &[Fields] = &[
    ("TerrainTypeReadState", &["phobos_terrain_ext"]),
    (
        "TerrainAnimationState",
        &["animation_length", "has_damaged_frames"],
    ),
    (
        "TerrainObjectType",
        &[
            "is_passable",
            "can_be_built_on",
            "has_crumbling_frames",
            "crumbling_sound",
        ],
    ),
    (
        "TerrainTypeReadState",
        &["is_passable", "can_be_built_on", "has_crumbling_frames"],
    ),
    ("TerrainObjectState", &["crumbling", "passable"]),
    (
        "AnimObject",
        &["phobos_firepower_mult", "phobos_attached_position"],
    ),
];

/// What a column writer's saves lack, or `None` for any other layout: what
/// the released writer of the same day lacked, less [`UNLISTED`], and
/// [`COLUMN_ONLY`]. A field a later writer adds needs no entry here. A variant
/// one appends to `AiProfile` does: name it below, after `Adaptive`.
fn layout(source: u32) -> Option<save_codec::PreviousLayout> {
    static LACKS: [OnceLock<Vec<Fields>>; 3] = [const { OnceLock::new() }; 3];
    let (writer, same_day) = match source {
        INITIAL_EPOCH_3 => (0, migration::PHOBOS_TEAM_CONSIDERED_AS),
        BEFORE_PACING => (1, migration::ASTAR_CORRIDOR),
        BEFORE_ADAPTIVE => (2, migration::MOVE_TOGETHER),
        _ => return None,
    };
    let released = migration::previous_layout(same_day)?;
    let lacks = LACKS[writer].get_or_init(|| {
        released
            .absent_fields
            .iter()
            .filter(|fields| !UNLISTED.contains(fields))
            .copied()
            .collect()
    });
    Some(save_codec::PreviousLayout {
        absent_fields: lacks,
        common_absent_fields: COLUMN_ONLY,
        always_absent_fields: &[],
        absent_fills: released.absent_fills,
        removed_fields: &[],
        // Older commanders keep their original profile.
        absent_variants: &[("AiProfile", "Adaptive")],
    })
}

#[cfg(all(test, tests_sim_snapshot))]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    fn lacks(source: u32) -> BTreeSet<(&'static str, &'static str)> {
        let layout = layout(source).expect("a column writer");
        layout
            .absent_fields
            .iter()
            .chain(layout.common_absent_fields)
            .flat_map(|&(owner, fields)| fields.iter().map(move |&field| (owner, field)))
            .collect()
    }

    #[test]
    fn each_column_writer_lacks_what_the_released_writer_of_its_day_lacked() {
        let (first, corridor, paced) = (
            lacks(INITIAL_EPOCH_3),
            lacks(BEFORE_PACING),
            lacks(BEFORE_ADAPTIVE),
        );
        // The three followed one another: orders and arrivals, then pacing.
        assert!(first.is_superset(&corridor) && corridor.is_superset(&paced));
        assert!(first.contains(&("PathBatch", "arrivals")));
        assert!(!corridor.contains(&("PathBatch", "arrivals")));
        assert!(corridor.contains(&("PathBatch", "paced")));
        assert!(!paced.contains(&("PathBatch", "paced")));
        for writer in [&first, &corridor, &paced] {
            // What only the column format left out, and what came later.
            assert!(writer.contains(&("Seldom", "rearm_timer")));
            assert!(writer.contains(&("ArmyState", "strategy")));
            assert!(writer.contains(&("GameEntity", "kratos_aircraft_attitude")));
        }
        assert!(layout(migration::MOVE_TOGETHER).is_none());
    }

    #[test]
    fn the_column_exceptions_stay_as_they_are() {
        let count =
            |groups: &[Fields]| -> usize { groups.iter().map(|&(_, fields)| fields.len()).sum() };
        assert_eq!((COLUMN_ONLY.len(), count(COLUMN_ONLY)), (3, 4));
        assert_eq!((UNLISTED.len(), count(UNLISTED)), (6, 14));
        for (source, same_day) in [
            (INITIAL_EPOCH_3, migration::PHOBOS_TEAM_CONSIDERED_AS),
            (BEFORE_PACING, migration::ASTAR_CORRIDOR),
            (BEFORE_ADAPTIVE, migration::MOVE_TOGETHER),
        ] {
            let released = migration::previous_layout(same_day).unwrap();
            let column = layout(source).unwrap();
            // All the released writer lacked but the unlisted groups.
            assert_eq!(
                column.absent_fields.len() + UNLISTED.len(),
                released.absent_fields.len()
            );
            assert_eq!(column.common_absent_fields, COLUMN_ONLY);
            assert!(column.always_absent_fields.is_empty());
            assert_eq!(column.absent_fills, released.absent_fills);
            assert!(column.removed_fields.is_empty());
            assert_eq!(column.absent_variants, [("AiProfile", "Adaptive")]);
        }
    }

    #[test]
    fn the_unlisted_values_are_ones_later_writers_added() {
        let released = migration::previous_layout(migration::MOVE_TOGETHER).unwrap();
        for fields in UNLISTED {
            assert!(released.absent_fields.contains(fields), "{fields:?}");
            for source in [INITIAL_EPOCH_3, BEFORE_PACING, BEFORE_ADAPTIVE] {
                assert!(!layout(source).unwrap().absent_fields.contains(fields));
            }
        }
    }
}
