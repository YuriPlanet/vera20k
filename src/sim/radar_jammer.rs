//! Ares radar jammers (#305): a `RadarJamRadius=` techno registers itself
//! with every enemy Radar/SpySat building in range, and a building with any
//! registered jammer stops providing radar or the spy satellite.
//!
//! Installed Ares sources: TechnoClass_Update1004B320 (hook6F9E50) creates
//! the JammerClass (TechnoExt+18: LastScan 0, Registered false) of an active
//! jammer and runs JammerClass::Update10068500; a deactivated jammer only
//! runs UnjamAll10068460. Jam/Unjam100683F0 keep BuildingExt+40
//! RegisteredJammers and raise the building owner's RecheckRadar (+5779) when
//! the list becomes nonempty or empty. TechnoClass_ChangeOwnership10049FB0
//! (hook7014D5) and Remove1004B140 (hook6F6AC9) unjam; Building ChangeOwner
//! 100163B0 (hook448277) clears the building's list, except for a
//! `PrismForwarding.ToAllies` tower that stays in its network
//! (`Simulation::ares_prism_change_owner`). The radar and SpySat
//! scans skip a jammed provider (HouseClass_Radar_Update_CheckEligible
//! 10024550, hook508EBC; SpySat 10024620, hook508F91).
//!
//! Ledger: no RNG draws, no DetachAll; the only timer is LastScan.

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::intern::StringInterner;
use crate::sim::power_system::PowerStates;
#[cfg(all(test, tests_sim_p_s))]
use crate::sim::world::Simulation;
use crate::sim::world::entity_object_type;

/// TechnoExt+18 JammerClass: LastScan and Registered ("jammed anything").
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
struct RadarJammer {
    last_scan: i32,
    registered: bool,
}

/// One object's radar-jam state: its own JammerClass and, for a Building,
/// BuildingExt+40 RegisteredJammers in registration order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct RadarJamState {
    jammer: Option<RadarJammer>,
    registered_jammers: Vec<u64>,
}

impl RadarJamState {
    /// A Radar/SpySat building some jammer has registered with.
    pub(crate) fn is_jammed(&self) -> bool {
        !self.registered_jammers.is_empty()
    }

    /// Whether this entity currently holds an active jammer record.
    pub(crate) fn has_active_jammer(&self) -> bool {
        self.jammer.is_some()
    }

    pub(crate) fn is_default(&self) -> bool {
        self.jammer.is_none() && self.registered_jammers.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn registered_jammers(&self) -> &[u64] {
        &self.registered_jammers
    }
}

/// JammerClass::ScanInterval: Update scans when more than 29 frames passed.
const SCAN_INTERVAL: i32 = 30;

/// TechnoClass_Update1004B320's jammer arm, after the operator update: a
/// deactivated object unjams its existing jammer; an active
/// `RadarJamRadius=` type creates one and updates it.
pub(crate) fn update_ares_radar_jammer(
    entities: &mut EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    terrain: Option<&ResolvedTerrainGrid>,
    power_states: &mut PowerStates,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) {
    let Some((entity, status)) = entities.get_with_status(id) else {
        return;
    };
    if status.is_offline() {
        if entity.seldom.ares.radar_jam.jammer.is_some() {
            unjam_all(entities, power_states, id);
        }
        return;
    }
    let radius = entity_object_type(interner, entity, rules)
        .map_or(0, |object| object.cloak_power().radar_jam_radius());
    if radius == 0 {
        return;
    }
    let frame = binary_frame as i32;
    let on_bridge = status.on_bridge();
    let entity = entities.get_mut(id).expect("same jammer");
    let jammer = entity.seldom.ares.radar_jam.jammer.get_or_insert_default();
    if frame.wrapping_sub(jammer.last_scan) < SCAN_INTERVAL {
        return;
    }
    jammer.last_scan = frame;
    let owner = entity.owner();
    let location =
        crate::sim::movement::ground_pose::object_location(entity, on_bridge, terrain);
    // 10068500 compares the binary64 distance of the two Locations with
    // radius * 256.0; with integral leptons that is this exact squared
    // comparison, and a negative radius reaches no building.
    let reach = i128::from(radius) * 256;
    let buildings: Vec<u64> = entities
        .iter_sorted()
        .filter(|&(_, target)| {
            target.category() == EntityCategory::Structure
                // IsEligible: the jammer's house is not allied with the
                // building's, which provides Radar or SpySat.
                && !crate::sim::combat::combat_weapon::is_ally_by_object(
                    Some(alliances),
                    interner,
                    owner,
                    target.owner(),
                )
                && entity_object_type(interner, target, rules)
                    .is_some_and(|object| object.radar || object.spy_sat)
        })
        .map(|(building, _)| building)
        .collect();
    for building in buildings {
        let (target, target_status) = entities.get_with_status(building).expect("listed above");
        let at = crate::sim::movement::ground_pose::object_location(
            target,
            target_status.on_bridge(),
            terrain,
        );
        let [dx, dy, dz] = [at.x - location.x, at.y - location.y, at.z - location.z]
            .map(|delta| i128::from(delta));
        let in_range = reach >= 0 && dx * dx + dy * dy + dz * dz <= reach * reach;
        if in_range {
            jam(entities, power_states, id, building);
        } else {
            unjam(entities, power_states, id, building);
        }
    }
}

/// JammerClass::Jam: a new registration marks the jammer and, as the
/// first one, rechecks the building owner's radar.
fn jam(entities: &mut EntityStore, power_states: &mut PowerStates, jammer: u64, building: u64) {
    let Some(target) = entities.get_mut(building) else {
        return;
    };
    if target
        .seldom
        .ares
        .radar_jam
        .registered_jammers
        .contains(&jammer)
    {
        return;
    }
    target.seldom.ares.radar_jam.registered_jammers.push(jammer);
    let first = target.seldom.ares.radar_jam.registered_jammers.len() == 1;
    let owner = target.owner();
    if first {
        power_states.house_mut(owner).recheck_radar();
    }
    if let Some(state) = entities
        .get_mut(jammer)
        .and_then(|entity| entity.seldom.ares.radar_jam.jammer.as_mut())
    {
        state.registered = true;
    }
}

/// JammerClass::Unjam100683F0: removing the last registration rechecks
/// the building owner's radar.
fn unjam(entities: &mut EntityStore, power_states: &mut PowerStates, jammer: u64, building: u64) {
    let Some(target) = entities.get_mut(building) else {
        return;
    };
    let Some(index) = target
        .seldom
        .ares
        .radar_jam
        .registered_jammers
        .iter()
        .position(|&registered| registered == jammer)
    else {
        return;
    };
    target
        .seldom
        .ares
        .radar_jam
        .registered_jammers
        .remove(index);
    if target.seldom.ares.radar_jam.registered_jammers.is_empty() {
        let owner = target.owner();
        power_states.house_mut(owner).recheck_radar();
    }
}

/// JammerClass::UnjamAll10068460: a jammer that registered anything
/// unregisters from every building.
pub(crate) fn unjam_all(entities: &mut EntityStore, power_states: &mut PowerStates, jammer: u64) {
    let Some(state) = entities
        .get_mut(jammer)
        .and_then(|entity| entity.seldom.ares.radar_jam.jammer.as_mut())
    else {
        return;
    };
    if !state.registered {
        return;
    }
    state.registered = false;
    // Unjam neither adds nor removes an object nor changes a category, so
    // the Structures listed first are the ones the walk would reach.
    let buildings = entities.ids_of_categories(|category| category == EntityCategory::Structure);
    for building in buildings {
        unjam(entities, power_states, jammer, building);
    }
}

/// TechnoClass_Remove1004B140: freeing the JammerClass unjams it first.
pub(crate) fn remove_radar_jammer(
    entities: &mut EntityStore,
    power_states: &mut PowerStates,
    jammer: u64,
) {
    unjam_all(entities, power_states, jammer);
    if let Some(entity) = entities.get_mut(jammer) {
        entity.seldom.ares.radar_jam.jammer = None;
    }
}

/// Building ChangeOwner100163B0: the captured building forgets its
/// jammers without a radar recheck; they register again on their next
/// scan.
pub(crate) fn clear_registered_jammers(entities: &mut EntityStore, building: u64) {
    if let Some(entity) = entities.get_mut(building) {
        entity.seldom.ares.radar_jam.registered_jammers.clear();
    }
}

#[cfg(all(test, tests_sim_p_s))]
#[path = "radar_jammer_tests.rs"]
mod tests;
