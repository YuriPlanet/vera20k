//! Foot Mission_Eaten4D4CB0..4D4DB8, inherited by Infantry and Unit.
//! Original Steam gamemd; dispatcher5B332C calls
//! vt+218 (both class tables contain4D4CB0). Arrival belongs to PerCell.
//! The aircraft dispatch runs this body too (`sim::aircraft::dispatch_mission`):
//! AircraftClass keeps `4D4CB0` in its own slot (the retail table at
//! `0x007E22A4` holds it at `vt+0x218`).

use crate::map::entities::EntityCategory;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::{TargetKind, veterancy};
use crate::sim::components::NavTargetRef;
use crate::sim::mission::MissionType;
use crate::sim::movement::ScatterFlags;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::world::{FrameEffects, Simulation};

pub(crate) fn mission_eaten(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    id: u64,
    effects: &mut FrameEffects<'_>,
) -> i32 {
    let Some(entity) = sim.substrate.entities.get(id) else {
        return 1;
    };
    // Phobos 0x4D4CD3: a Grinding destination that no longer admits this
    // Foot loses that destination before the mission continues.
    let mut denied_destination = false;
    let destination = entity
        .navigation
        .nav_com()
        .and_then(crate::sim::components::NavTargetRef::object_id);
    if let Some(building_id) = destination
        && rules.phobos()
        && sim
            .substrate
            .entities
            .get(building_id)
            .and_then(|building| sim.object_type(building.type_ref(), rules))
            .is_some_and(|object| object.grinding)
        && !sim.can_grind_techno(building_id, id, rules)
    {
        let _ = sim.assign_destination_represented(id, None, rules, effects);
        denied_destination = true;
        let Some(entity) = sim.substrate.entities.get(id) else {
            return 1;
        };
        if entity.navigation.nav_com().is_some() {
            return 1;
        }
    }
    let Some(entity) = sim.substrate.entities.get(id) else {
        return 1;
    };
    let building_target = match sim.substrate.entities.attack_target_of(id) {
        Some(TargetKind::Entity(target)) => sim
            .substrate
            .entities
            .get(target)
            .filter(|object| object.category() == EntityCategory::Structure)
            .map(|_| target),
        _ => None,
    };
    //4D4CE7..4D4D33: only C4-capable or Engineer Infantry restore a
    //missing destination from TarCom. Ordinary civilians keep their NavCom.
    // Phobos' LoseDestination (0x4D4D43) skips this restore and goes straight
    // to the idle/scatter tail, so a cleared denied destination stays cleared.
    if !denied_destination
        && let Some(building) = building_target
        && entity.navigation.nav_com().is_none()
        && entity.category() == EntityCategory::Infantry
        && sim
            .object_type(entity.type_ref(), rules)
            .is_some_and(|object| {
                veterancy::holds_c4(entity.veterancy.rank_kind(), object) || object.engineer
            })
    {
        let _ = sim.assign_destination_represented(
            id,
            Some(NavTargetRef::object(building)),
            rules,
            effects,
        );
    }
    if sim
        .substrate
        .entities
        .get(id)
        .is_some_and(|entity| entity.navigation.nav_com().is_none())
    {
        crate::sim::world::enter_idle_mode(sim, id, rules, registry, effects);
        let on_building = sim.substrate.entities.get(id).is_some_and(|entity| {
            sim.substrate
                .occupancy
                .first_building_on_layer(
                    entity.position.rx(),
                    entity.position.ry(),
                    MovementLayer::Ground,
                )
                .is_some()
        });
        if on_building
            && let Err(cause) = sim.scatter(
                id,
                None,
                ScatterFlags::new(true, false),
                rules,
                registry,
                effects,
            )
        {
            log::debug!("Eaten foot {id} did not scatter off its building: {cause}");
        }
    }
    Simulation::mission_rate_epilogue_for(
        &mut sim.scenario_rng,
        &sim.substrate,
        rules,
        id,
        MissionType::Eaten,
    )
}
