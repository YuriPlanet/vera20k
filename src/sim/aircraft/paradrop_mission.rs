//! The paradrop plane's missions: `AircraftClass::Mission_ParadropApproach @
//! 0x004158E0` (mission 26) and `Mission_ParadropOverfly @ 0x00415960` (27).
//! `MissionClass::AI @ 0x005B3060` runs the current one when its timer is
//! due (jump table `0x005B34E8`, cases 26 and 27) and restarts the timer
//! with the frames it returns ([`super::dispatch_mission`]).
//!
//! Approach flies at its Target, the clicked cell, and turns into Overfly
//! within `[General] ParadropRadius=` (`Rules+0x54C`) of it, spending one of
//! the plane's passes (`+0x6D3`). Overfly latches `+0x6D2`, which freezes
//! the Fly heading so the plane flies on straight, and drops one passenger
//! a visit ([`super::drop_payload`]) while it is within the radius and over
//! the playfield. Past the radius it comes round again while passes remain;
//! with none left, or its passengers gone, it drops its Target and
//! destination and retreats ([`super::retreat_mission`]), and
//! [`super::leave_map`] removes it past the map's edge.
//!
//! Evidence: `tools/superweapon_oracle.py` section `paradrop_missions` runs
//! both handlers; `superweapon/paradrop_tests.rs` replays it.
//!
//! The handlers draw nothing and detach nothing. They write the mission
//! timer, `+0x6D2` and `+0x6D3`; the drop writes the rest.
//!
//! ## Dependency rules
//! - Part of sim/ — depends on rules/, sim/aircraft, sim/cell_rect,
//!   sim/combat, sim/mission, sim/movement, sim/world.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::ext_modules::ModuleEvent;
use crate::sim::ext_modules::module_target_before;
use crate::sim::mission::MissionType;
use crate::sim::projectile::ProjectileStore;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::CallFollowUp;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;

/// Every Approach visit's return (`0x00415907`, `0x00415925`, `0x00415956`).
const APPROACH_FRAMES: i32 = 3;

/// Every Overfly visit's return (`0x004159BE`, `0x00415A00`, `0x00415A39`).
const OVERFLY_FRAMES: i32 = 5;

/// `Mission_ParadropApproach @ 0x004158E0`:
/// - No Target (`+0x2B4`): no destination (vt+0x480(NULL, 1)) and Retreat
///   queued (`0x004158ED..0x00415901`).
/// - No NavCom (`+0x5A4`): the Target becomes the destination
///   (`0x00415918..0x0041591F`).
/// - Otherwise, within `ParadropRadius=` of the Target
///   (`ObjectClass::Distance_To @ 0x005F6440`, a signed `JG` at
///   `0x00415940`): Overfly queued and one pass taken (`0x00415942..
///   0x00415950`).
///
/// The destination, and the Retreat after it, are left for the world caller
/// ([`CallFollowUp::AircraftDestination`], [`CallFollowUp::QueueMission`]).
pub(super) fn approach(
    substrate: &mut ObjectSubstrate,
    terrain_objects: &TerrainObjectStore,
    projectiles: &ProjectileStore,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> i32 {
    if !substrate.entities.contains(id) {
        return APPROACH_FRAMES;
    }
    match substrate.entities.attack_target_of(id) {
        None => {
            let notes = &mut substrate.call_follow_ups;
            notes.push(CallFollowUp::AircraftDestination { id, target: None });
            notes.push(CallFollowUp::QueueMission {
                id,
                mission: MissionType::Retreat,
                commence: false,
            });
        }
        Some(target) if super::nav_com_absent(&substrate.entities, id) => {
            substrate
                .call_follow_ups
                .push(CallFollowUp::AircraftDestination {
                    id,
                    target: Some(target.into()),
                });
        }
        Some(target) => {
            if super::target_distance(
                &substrate.entities,
                terrain_objects,
                projectiles,
                terrain,
                id,
                Some(target),
            ) <= rules.general.paradrop_radius
            {
                crate::sim::mission::authority::queue_mission(
                    &mut substrate.entities,
                    id,
                    MissionType::ParadropOverfly,
                );
                if let Some(entity) = substrate.entities.get_mut(id) {
                    entity.mission_leaf.take_paradrop_pass();
                }
            }
        }
    }
    APPROACH_FRAMES
}

/// `Mission_ParadropOverfly @ 0x00415960`. It latches `+0x6D2` first
/// (`0x0041596C`).
/// - No Target, or no first passenger (`+0x118`): [`give_up`].
/// - Outside `ParadropRadius=`, clear the latch. With no passes left, call
///   [`give_up`]. Otherwise queue another approach. The optional fix may
///   change the target for that approach ([`aim_beside_crowd`]).
/// - Within it: one Drop_Payload (`0x004159FB`) while the plane's Location
///   (`+0x9C`) is over the playfield (`MapClass::IsCoordInPlayfield @
///   0x005785F0`).
pub(super) fn overfly(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    frame_effects: &mut FrameEffects<'_>,
) -> i32 {
    let target = sim.substrate.entities.attack_target_of(id);
    let Some(entity) = sim.substrate.entities.get_mut(id) else {
        return OVERFLY_FRAMES;
    };
    entity.mission_leaf.set_aircraft_action_latch(true);
    let carrying = entity
        .passenger_role()
        .cargo()
        .is_some_and(|cargo| cargo.count() > 0);
    let Some(target) = target.filter(|_| carrying) else {
        give_up(sim, id, rules, frame_effects);
        return OVERFLY_FRAMES;
    };
    if super::target_distance(
        &sim.substrate.entities,
        &sim.terrain_objects,
        &sim.projectiles,
        sim.map.resolved_terrain.as_ref(),
        id,
        Some(target),
    ) > rules.general.paradrop_radius
    {
        let Some(entity) = sim.substrate.entities.get_mut(id) else {
            return OVERFLY_FRAMES;
        };
        entity.mission_leaf.set_aircraft_action_latch(false);
        let passes_left = entity
            .mission_leaf
            .as_aircraft()
            .is_some_and(|leaf| leaf.paradrop_passes() > 0);
        if passes_left {
            aim_beside_crowd(sim, id, target, rules, frame_effects);
            crate::sim::mission::authority::queue_mission(
                &mut sim.substrate.entities,
                id,
                MissionType::ParadropApproach,
            );
        } else {
            give_up(sim, id, rules, frame_effects);
        }
        return OVERFLY_FRAMES;
    }
    let over_playfield =
        sim.substrate
            .entities
            .get_with_status(id)
            .is_some_and(|(plane, status)| {
                let location = crate::sim::movement::ground_pose::object_location(
                    plane,
                    status.on_bridge(),
                    sim.map.resolved_terrain.as_ref(),
                );
                crate::sim::cell_rect::cell_is_in_playfield_leptons(
                    (location.x, location.y, location.z),
                    sim.playfield_bounds(),
                    sim.map.resolved_terrain.as_ref(),
                )
            });
    if over_playfield {
        super::drop_payload::drop_payload(sim, id, rules, frame_effects);
        // Phobos hooks this visit's return (`0x00415A00`, the `MOV EAX,5`
        // after `Drop_Payload`): the type's or the global delay, and the end
        // delay once this drop emptied the cargo, `INT32_MAX` when negative.
        return drop_delay_frames(&sim.substrate.entities, &sim.interner, id, rules);
    }
    OVERFLY_FRAMES
}

/// A successful drop restores the pass used on approach. If the plane is
/// still short a pass, look for open ground near its last target. A crowd
/// that follows the plane can therefore make it change targets again.
fn aim_beside_crowd(
    sim: &mut Simulation,
    id: u64,
    target: TargetKind,
    rules: &RuleSet,
    frame_effects: &mut FrameEffects<'_>,
) {
    if !rules.paradrops_beside_crowd()
        || !sim
            .substrate
            .entities
            .get(id)
            .and_then(|plane| plane.mission_leaf.as_aircraft())
            .is_some_and(|leaf| leaf.lacks_paradrop_pass())
    {
        return;
    }
    let cells = sim
        .map
        .resolved_terrain
        .as_ref()
        .map(NativeCellQuery::canonical);
    let Some(center) = crate::sim::movement::ground_pose::target_get_coords(
        target,
        &sim.substrate.entities,
        sim.voxel_anims(),
        &sim.terrain_objects,
        cells.as_ref(),
    ) else {
        return;
    };
    let Some((x, y)) = super::drop_payload::open_ground_near(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.terrain_objects,
        &sim.interner,
        &sim.map,
        sim.session.binary_frame(),
        rules,
        id,
        (center.x / 256, center.y / 256),
    ) else {
        return;
    };
    let cell = TargetKind::Cell(x, y);
    if let Err(cause) = sim.assign_target_represented(id, Some(cell), rules, frame_effects) {
        log::debug!("paradrop plane {id} new target: {cause}");
        return;
    }
    sim.assign_aircraft_destination(id, Some(cell.into()), rules, frame_effects);
}

/// Phobos `AircraftClass__Mission_ParadropOverfly`: the frames this Overfly
/// visit returns, read after its drop.
fn drop_delay_frames(
    entities: &crate::sim::entity_store::EntityStore,
    interner: &crate::sim::intern::StringInterner,
    id: u64,
    rules: &RuleSet,
) -> i32 {
    if !rules.phobos() {
        return OVERFLY_FRAMES;
    }
    let Some(entity) = entities.get(id) else {
        return OVERFLY_FRAMES;
    };
    let object = interner.object_type(entity.type_ref(), rules);
    let carrying = entity
        .passenger_role()
        .cargo()
        .is_some_and(|cargo| cargo.count() > 0);
    if carrying {
        rules.paradrop_delay_for(object)
    } else {
        // The hook answers `INT32_MAX` for a negative end delay, so the
        // timer never comes back and [`super::leave_map`] takes the plane
        // once it is past the playfield.
        let end = rules.paradrop_end_delay_for(object);
        if end < 0 { i32::MAX } else { end }
    }
}

/// Overfly's way out (`0x00415A0A..0x00415A33`): the latch cleared, no
/// Target (vt+0x3C8(NULL)), no destination (vt+0x480(NULL, 1)) and Retreat
/// queued.
fn give_up(sim: &mut Simulation, id: u64, rules: &RuleSet, frame_effects: &mut FrameEffects<'_>) {
    let before = module_target_before(&sim.substrate.entities, &sim.trigger_runtime, id);
    let mission = sim.substrate.entities.mission(id).unwrap_or_default();
    let assigned = if let Some((entity, attack_target, passive_scan)) = sim
        .substrate
        .entities
        .get_mut_with_target_and_passive_scan(id)
    {
        entity.mission_leaf.set_aircraft_action_latch(false);
        crate::sim::mission::concrete_effects::represented_assign_target(
            entity,
            mission,
            attack_target,
            passive_scan,
            None,
            rules.ares_form(),
            rules.keeps_interrupted_burst(),
        )
    } else {
        false
    };
    if assigned {
        crate::sim::combat::gattling::apply_rate_down_target_reset(
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.fog,
            &sim.house_alliances,
            &mut sim.sound_events,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &sim.super_weapons,
            &sim.terrain_objects,
            id,
            rules,
            frame_effects,
        );
    }
    // Wasm module `TargetChanged` (`ext_modules::control`).
    if let Some(event) =
        ModuleEvent::target_changed(&sim.trigger_runtime, &sim.substrate.entities, id, before)
    {
        sim.raise_module_event(rules, frame_effects, event);
    }
    sim.assign_aircraft_destination(id, None, rules, frame_effects);
    crate::sim::mission::authority::queue_mission(
        &mut sim.substrate.entities,
        id,
        MissionType::Retreat,
    );
}
