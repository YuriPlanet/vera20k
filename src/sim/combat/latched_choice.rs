//! Whether a latched infantryman skips its weapon choice on a frame neither
//! slot fires ([`skips_latched_choice`]), and what makes a choice quiet
//! ([`selection_is_quiet`]).

use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::terrain_object::TerrainObjectStore;

use super::TargetKind;

/// Whether SelectWeapon against `target`
/// ([`super::combat_weapon::select_weapon_against`]) finds it and stamps
/// nothing: an object's type resolves, and its flight height, the only
/// lookup the ladder may make, reads a real cell or none. A cell or a Terrain
/// object needs no lookup. Debug builds check the choice this lets
/// [`super::admit_attacker_fire`] skip.
pub(in crate::sim::combat) fn selection_is_quiet(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    target: TargetKind,
) -> bool {
    match target {
        TargetKind::Cell(..) => true,
        TargetKind::Entity(id) => match entities.get_with_status(id) {
            Some((target, status)) => {
                interner.object_type(target.type_ref(), rules).is_some()
                    && super::super::in_range::flight_height_is_quiet(
                        target,
                        status.on_bridge(),
                        resolved_terrain.map(NativeCellQuery::canonical).as_ref(),
                    )
            }
            None => terrain_objects.objects().get(&id).is_some(),
        },
    }
}

#[cfg(test)]
thread_local! {
    /// Test builds: whether a latched infantryman's quiet choice is skipped,
    /// and the choices met; see [`count_latched_skips`].
    static LATCHED_SKIPS: std::cell::Cell<Option<(bool, LatchedChoices)>> =
        const { std::cell::Cell::new(None) };
}

/// Test builds: how many choices a latched infantryman met on frames neither
/// slot fires, and how many of them were quiet ([`selection_is_quiet`]).
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct LatchedChoices {
    pub(super) met: u32,
    pub(super) quiet: u32,
}

/// Test builds: `work`, where a latched infantryman's quiet choice is
/// skipped only if `skip`, and the choices it met.
#[cfg(test)]
pub(super) fn count_latched_skips<R>(skip: bool, work: impl FnOnce() -> R) -> (R, LatchedChoices) {
    let enclosing = LATCHED_SKIPS.replace(Some((skip, LatchedChoices::default())));
    let result = work();
    let met = LATCHED_SKIPS
        .replace(enclosing)
        .map_or_else(LatchedChoices::default, |(_, met)| met);
    (result, met)
}

/// Test builds: whether [`count_latched_skips`] is active on this thread.
#[cfg(test)]
pub(in crate::sim::combat) fn is_counting_for_test() -> bool {
    LATCHED_SKIPS.get().is_some()
}

/// Whether a latched infantryman skips a choice on a frame neither slot
/// fires: when the choice is `quiet`, unless a test says otherwise
/// ([`count_latched_skips`]).
pub(super) fn skips_latched_choice(quiet: bool) -> bool {
    #[cfg(test)]
    {
        if let Some((skip, met)) = LATCHED_SKIPS.get() {
            let met = LatchedChoices {
                met: met.met + 1,
                quiet: met.quiet + u32::from(quiet),
            };
            LATCHED_SKIPS.set(Some((skip, met)));
            return skip && quiet;
        }
    }
    quiet
}
