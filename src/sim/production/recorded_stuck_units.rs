//! Vehicles stuck in a War Factory of a match played from a CnCNet recording.

use crate::map::entities::EntityCategory;
use crate::rules::object_type::FactoryType;
use crate::rules::ruleset::RuleSet;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::movement::{self, ground_pose};
use crate::sim::radio::{self, RadioMessage, RadioPayload};
use crate::sim::world::{FrameEffects, Simulation, entity_object_type};

/// A land War Factory with nothing to deliver that a vehicle is stuck in: its
/// first radio contact, standing still and untethered, is let go to Guard.
/// Without one, the first own vehicle on the exit cell or the cell east of it
/// is linked again and the factory queues Unload, which drives it out. One
/// vehicle per visit.
///
/// Phobos 0.4.0.2 (hook `0x00450248`), which visits every 15 frames.
pub(super) fn release_stuck_unit(
    sim: &mut Simulation,
    rules: &RuleSet,
    building: u64,
    effects: &mut FrameEffects<'_>,
) {
    if !rules.frees_stuck_vehicles_on_a_timer() || sim.session.binary_frame() % 15 != 0 {
        return;
    }
    let Some((factory, hot)) = sim.substrate.entities.get_with_hot(building) else {
        return;
    };
    let Some(ty) = entity_object_type(&sim.interner, factory, rules) else {
        return;
    };
    let mission = hot.mission();
    if ty.factory_type() != Some(FactoryType::UnitType)
        || !ty.weapons_factory
        || ty.naval
        || mission.queued().known() == Some(MissionType::Unload)
        || !match mission.current().known() {
            Some(MissionType::Guard) => !hot.status().in_limbo(),
            Some(MissionType::Unload) => mission.handler_state() == 1,
            _ => false,
        }
    {
        return;
    }

    // Slot zero has priority and no owner, distance or height test.
    let stopped = factory.seldom.radio_contacts.slot(0).filter(|&id| {
        sim.substrate.entities.get(id).is_some_and(|unit| {
            unit.category() == EntityCategory::Unit
                && unit.seldom.tether.partner().is_none()
                && movement::owner_current_speed(
                    unit,
                    sim.interner.object_type(unit.type_ref(), rules),
                    rules.general.veteran_speed,
                    &sim.houses,
                ) <= 0
        })
    });
    let (unit, message, receiver, next) = if let Some(id) = stopped {
        (id, RadioMessage::Break, id, MissionType::Guard)
    } else {
        let terrain = sim.map.resolved_terrain.as_ref();
        let exit = movement::building_exit_coordinate(
            ground_pose::position_world_coord(&factory.position),
            ty,
            || ground_pose::object_get_coords(factory, hot.status().on_bridge(), terrain),
        );
        let (x, y) = movement::coord_cell(exit);
        let Some(id) = [x, x.wrapping_add(1)].into_iter().find_map(|cx| {
            sim.substrate
                .occupancy
                .get(cx as u16, y as u16)?
                .iter_layer(MovementLayer::Ground)
                .find_map(|entry| {
                    let (unit, status) = sim.substrate.entities.get_with_status(entry.entity_id)?;
                    if unit.category() != EntityCategory::Unit
                        || unit.owner() != factory.owner()
                        || unit.seldom.tether.partner().is_some()
                    {
                        return None;
                    }
                    let height = movement::air_movement::current_fly_height(
                        unit,
                        status.on_bridge(),
                        terrain,
                    );
                    (0..=crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS)
                        .contains(&height)
                        .then_some(entry.entity_id)
                })
        }) else {
            return;
        };
        (id, RadioMessage::Hello, building, MissionType::Unload)
    };

    if sim.team_script_vm.team_of(unit).is_some() {
        crate::sim::teams::leave_team(
            sim.object_placement_scope_depth(),
            &mut sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.session,
            &mut *sim.team_script_vm,
            &sim.houses,
            &mut sim.trigger_runtime,
            unit,
            false,
        );
        sim.apply_call_follow_ups(rules, effects);
    }
    // Queue even if the link request failed. The next mission tick commences it.
    radio::transmit(
        sim,
        building,
        unit,
        message,
        RadioPayload::default(),
        rules,
        effects,
    );
    let _ = sim.mission_queue_exact(
        receiver,
        MissionId::from_known(next),
        0,
        sim.session.binary_frame(),
        &LiveReadyInputProvider { rules },
    );
}
