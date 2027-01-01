//! Phobos HouseExt::CountOwnedPresentAndLimboed and its lifecycle hooks.
//! Source: https://github.com/Phobos-developers/Phobos/tree/661f8bcafbe82ec9592972277dbcfd57ddaddf83/src/Ext/House

use super::*;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;

/// Hooks.cpp's Enabled/IsBeingDeleted controls. Only synchronous loading and
/// UnInit change these; stable save/tick boundaries are enabled at depth zero.
#[derive(Debug, Clone)]
pub struct PhobosLimboControl {
    enabled: bool,
    deletion_depth: u32,
}

impl PhobosLimboControl {
    /// Whether the Limbo and Unlimbo hooks count.
    #[cfg(any(test, feature = "test-support"))]
    pub fn counts_limbo_for_test(&self) -> bool {
        self.enabled
    }
}

impl Default for PhobosLimboControl {
    fn default() -> Self {
        Self {
            enabled: true,
            deletion_depth: 0,
        }
    }
}

fn category_index(category: EntityCategory) -> usize {
    match category {
        EntityCategory::Unit => 0,
        EntityCategory::Infantry => 1,
        EntityCategory::Structure => 2,
        EntityCategory::Aircraft => 3,
    }
}

impl HouseTracking {
    /// HouseExt::CountOwnedPresentAndLimboed (Body.cpp): retain the native
    /// active-counter quirks, then add the distinct signed limbo count.
    pub(crate) fn count_owned_present_and_limboed(
        &self,
        category: EntityCategory,
        type_id: InternedId,
    ) -> i32 {
        self.active_count(category, type_id).wrapping_add(
            self.phobos_limbo_counts[category_index(category)]
                .get(&type_id)
                .copied()
                .unwrap_or(0),
        )
    }

    fn change_phobos_limbo_count(&mut self, entity: &GameEntity, delta: i32) {
        if entity.tracking_facts().insignificant() || entity.tracking_facts().dont_score() {
            return;
        }
        let count = self.phobos_limbo_counts[category_index(entity.category())]
            .entry(entity.type_ref())
            .or_default();
        *count = count.wrapping_add(delta);
    }

    /// `AddToLimboTracking` for one delivered building: its type's separate
    /// limbo counter rises by one. Callers skip types with Insignificant or
    /// DontScore, as `LimboCreate` does.
    pub(crate) fn add_limbo_delivered_tracking(
        &mut self,
        category: EntityCategory,
        type_id: InternedId,
    ) {
        let count = self.phobos_limbo_counts[category_index(category)]
            .entry(type_id)
            .or_default();
        *count = count.wrapping_add(1);
    }

    /// `RemoveFromLimboTracking` for one delivered building: its type's
    /// separate limbo counter drops by one.
    pub(crate) fn remove_limbo_delivered_tracking(
        &mut self,
        category: EntityCategory,
        type_id: InternedId,
    ) {
        let count = self.phobos_limbo_counts[category_index(category)]
            .entry(type_id)
            .or_default();
        *count = count.wrapping_add(-1);
    }
}

impl HouseState {
    /// `AddToLimboTracking` for a delivered building.
    pub(crate) fn add_limbo_delivered_tracking(
        &mut self,
        category: EntityCategory,
        type_id: InternedId,
    ) {
        self.tracking_mut(WRITE)
            .add_limbo_delivered_tracking(category, type_id);
    }

    /// `RemoveFromLimboTracking` for a delivered building.
    pub(crate) fn remove_limbo_delivered_tracking(
        &mut self,
        category: EntityCategory,
        type_id: InternedId,
    ) {
        self.tracking_mut(WRITE)
            .remove_limbo_delivered_tracking(category, type_id);
    }
}

/// ScenarioClass_ReadINI_StartTracking @ 0x00687B18 seeds limboed Foot
/// objects after the authored readers, ignoring discarded map Buildings.
pub(crate) fn begin_phobos_map_objects(
    phobos_limbo_control: &mut crate::sim::world::gated::PhobosLimboControl,
    houses: &mut Houses,
    _active: bool,
) {
    phobos_limbo_control.enabled = false;
    for house in houses.values_mut() {
        house.tracking_mut(WRITE).phobos_limbo_counts = Default::default();
    }
}

pub(crate) fn finish_phobos_map_objects(
    entities: &EntityStore,
    phobos_limbo_control: &mut crate::sim::world::gated::PhobosLimboControl,
    houses: &mut Houses,
    active: bool,
) {
    if !active {
        phobos_limbo_control.enabled = false;
        return;
    }
    for (id, entity) in entities.iter_sorted() {
        if entity.category().is_foot()
            && entities.in_limbo(id)
            && let Some(house) = houses.get_mut(&entity.owner())
        {
            house
                .tracking_mut(WRITE)
                .change_phobos_limbo_count(entity, 1);
        }
    }
    phobos_limbo_control.enabled = true;
}

/// The controls between frames: on exactly when the game plays Phobos, whose
/// StartTracking hook (`0x00687B18`) turns them on once the scenario is read.
/// A new game settles them after its map objects, which a map without any
/// skips; a load settles them again, as they are not saved and decode on.
/// Neither runs inside an UnInit, so no deletion is under way.
pub(crate) fn settle_phobos_limbo_control(
    phobos_limbo_control: &mut crate::sim::world::gated::PhobosLimboControl,
    phobos: bool,
) {
    *phobos_limbo_control = PhobosLimboControl {
        enabled: phobos,
        deletion_depth: 0,
    };
}

/// TechnoClass_Unlimbo_RemoveTracking @ 0x006F6D85 precedes Added_To_Game.
/// First placement never subtracts: construction alone added no limbo count.
pub(crate) fn phobos_tracking_before_unlimbo(
    entities: &mut EntityStore,
    phobos_limbo_control: &crate::sim::world::gated::PhobosLimboControl,
    houses: &mut Houses,
    auto_death: bool,
    auto_death_objects: &mut crate::sim::auto_death::AutoDeathObjects,
    id: u64,
) {
    if let Some(entity) = entities.get_mut(id) {
        if phobos_limbo_control.enabled
            && entity.seldom.phobos_placement.has_been_placed()
            && let Some(house) = houses.get_mut(&entity.owner())
        {
            house
                .tracking_mut(WRITE)
                .change_phobos_limbo_count(entity, -1);
        }
        // `TechnoClass_Unlimbo_RemoveTracking @ 0x006F6D85`: the first
        // placement also registers a type with `AutoDeath.Behavior=` in
        // `ScenarioExt::AutoDeathObjects`, so a later limbo still receives
        // the scenario sweep.
        if !entity.seldom.phobos_placement.has_been_placed() && auto_death {
            auto_death_objects.register(id);
        }
        entity.seldom.phobos_placement.place();
    }
}

/// TechnoClass_Limbo_AddTracking @ 0x006F6BC9 precedes Removed_From_Game.
/// UnInit's nested Limbo calls must not turn deleted objects into presence.
pub(crate) fn phobos_tracking_before_limbo(
    entities: &EntityStore,
    phobos_limbo_control: &crate::sim::world::gated::PhobosLimboControl,
    houses: &mut Houses,
    id: u64,
) {
    let control = phobos_limbo_control;
    if control.enabled
        && control.deletion_depth == 0
        && let Some(entity) = entities.get(id)
        && let Some(house) = houses.get_mut(&entity.owner())
    {
        house
            .tracking_mut(WRITE)
            .change_phobos_limbo_count(entity, 1);
    }
}

impl PhobosLimboControl {
    /// TechnoClass_UnInit_Wrapper at Foot call 0x004DE60B / Building vt 0x007E3FB4.
    /// Like Phobos, decrement a limboed object even if it was never placed;
    /// signed counter history must not be rebuilt from the surviving objects.
    pub(crate) fn begin_uninit(&mut self, entities: &EntityStore, houses: &mut Houses, id: u64) {
        if self.enabled
            && let Some((entity, status)) = entities.get_with_status(id)
            && status.in_limbo()
            && let Some(house) = houses.get_mut(&entity.owner())
        {
            house
                .tracking_mut(WRITE)
                .change_phobos_limbo_count(entity, -1);
        }
        self.deletion_depth += 1;
    }

    pub(crate) fn end_uninit(&mut self) {
        self.deletion_depth -= 1;
    }
}

/// Phobos `LimboCreate` virtual buildings that count as Ares KeepAlive
/// buildings for `owner`: Ares' house survival and its KeepAlive trigger
/// events (87/88) read these once Phobos is active.
pub(crate) fn phobos_limbo_keep_alive_count(
    houses: &Houses,
    owner: InternedId,
    interner: &StringInterner,
    rules: &crate::rules::ruleset::RuleSet,
) -> i32 {
    if !rules.ares_form() || !rules.phobos() {
        return 0;
    }
    let Some(house) = houses.get(&owner) else {
        return 0;
    };
    house
        .phobos_limbo_buildings()
        .iter()
        .filter(|building| {
            interner
                .object_type(building.type_id, rules)
                .is_some_and(|object| {
                    super::TrackingFacts::of(
                        crate::map::entities::EntityCategory::Structure,
                        object,
                        rules,
                    )
                    .keep_alive()
                })
        })
        .count()
        .try_into()
        .unwrap_or(i32::MAX)
}

/// TechnoClass_Captured_UpdateTracking @ 0x007015C9 transfers limbo counts
/// while the old owner is still installed, before stock Remove/Add_Tracking.
/// Like the Limbo and Unlimbo hooks that keep those counts, the transfer runs
/// only while the limbo control is enabled, which map loading turns off in a
/// game without Phobos. `phobos` says whether this game plays Phobos
/// ([`RuleSet::phobos`](crate::rules::ruleset::RuleSet::phobos)), whose hook
/// also asks both houses to recheck their tech trees.
pub(crate) fn phobos_tracking_change_owner(
    entities: &EntityStore,
    phobos_limbo_control: &crate::sim::world::gated::PhobosLimboControl,
    houses: &mut Houses,
    id: u64,
    new_owner: InternedId,
    phobos: bool,
) {
    if phobos_limbo_control.enabled
        && let Some((entity, status)) = entities.get_with_status(id)
        && status.in_limbo()
    {
        if let Some(house) = houses.get_mut(&entity.owner()) {
            house
                .tracking_mut(WRITE)
                .change_phobos_limbo_count(entity, -1);
        }
        if let Some(house) = houses.get_mut(&new_owner) {
            house
                .tracking_mut(WRITE)
                .change_phobos_limbo_count(entity, 1);
        }
    }
    // The same 0x007015C9 hook requests both Foot houses independently
    // of limbo and Ares prerequisite-alternate membership. A game without
    // Phobos has no such hook: its Foot owner change requests neither here.
    if phobos
        && let Some(entity) = entities.get(id)
        && entity.category().is_foot()
    {
        let old_owner = entity.owner();
        houses.request_house_tech_tree_recheck(old_owner);
        houses.request_house_tech_tree_recheck(new_owner);
    }
}
