//! The single Foot Enter mission owner (gamemd.exe 0x004D9290).
//!
//! Refinery, repair-depot, transport and absorber entry share
//! contact/archive admission, pending entry parking, navigation handoff and
//! the current-mission Rate/RNG tail. The class radio receiver owns docking
//! decisions (a transport's DOCKING is `radio::receive`'s Unit 0x0E arm);
//! this mission does not repeat them. Evidence:
//! tools/spatial_oracle/refinery_dock.json and .md. Infantry inherit the body
//! (InfantryClass vt+0x240; `techno_ai::mission_handlers`). The
//! nav-queue and `Teleporter=` arms take the receiver's class setter
//! (vt+0x480, [`Simulation::assign_destination_represented`]) whatever its
//! class: no class test precedes them (`0x004D92C2..0x004D93FA`).

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::components::NavTargetRef;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionType;
use crate::sim::mission::authority::leave_destination_represented;
use crate::sim::movement::locomotor_owner::try_end_piggyback;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::radio::{self, RadioMessage, RadioPayload, RadioResponse};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameEffects;
use crate::sim::world::Simulation;

/// Whether the passenger keeps waiting for a transport that has set out to
/// fetch it and so answers CAN_DOCK with DOCKING. gamemd takes that for a
/// refusal (`0x004D92CE`); Phobos (`FootClass_Mission_Enter_CheckLink`, hook
/// `0x004D92BF`) leaves a passenger without a tether alone.
fn waits_for_pickup(phobos: bool, tethered: bool, reply: RadioResponse) -> bool {
    phobos && !tethered && reply == RadioResponse::Docking
}

/// `FootClass::Mission_Enter @ 0x004D9290`, shared by refinery and depot
/// callers and infantry. The MissionClass dispatcher owns the returned delay
/// timer. The idle exits run the class receiver (vt+0x484,
/// [`crate::sim::world::enter_idle_mode`]).
pub(crate) fn mission_enter(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    id: u64,
    effects: &mut FrameEffects<'_>,
) -> i32 {
    let now = sim.session.binary_frame();
    let Some(entity) = sim.substrate.entities.get(id) else {
        return 1;
    };
    // 0x004D9294..0x004D92AC: Contacts[0], else the Techno behind ArchiveTarget.
    let target = entity
        .seldom
        .radio_contacts
        .slot(0)
        .or(match entity.archive_target() {
            Some(crate::sim::combat::TargetKind::Entity(archived)) => Some(archived),
            _ => None,
        });
    match target {
        None => {
            // 4D9425..9466: pending entry may queue Move. Otherwise an
            // object destination to a Unit/Aircraft suppresses idle. Every
            // path commences before sampling the CURRENT mission's Rate.
            let parked = crate::sim::docking::building_dock::park_pending_entry(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &mut sim.substrate.entities,
                &mut sim.substrate.call_follow_ups,
                &sim.substrate.voxel_anims,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.house_alliances,
                &sim.houses,
                sim.map.zone_grid.as_ref(),
                sim.map.path_grid.as_deref(),
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                rules,
                id,
            );
            sim.apply_call_follow_ups(rules, effects);
            let nav = sim
                .substrate
                .entities
                .get(id)
                .and_then(|entity| entity.navigation.nav_com());
            let nav_is_mover = match nav {
                Some(NavTargetRef::Object { id: nav }) => {
                    sim.substrate.entities.get(nav).is_some_and(|other| {
                        matches!(
                            other.category(),
                            EntityCategory::Unit | EntityCategory::Aircraft
                        )
                    })
                }
                _ => false,
            };
            if !parked && !nav_is_mover {
                crate::sim::world::enter_idle_mode(sim, id, rules, registry, effects);
            }
            let _ = sim.substrate.mission_commence_exact(id, now);
        }
        Some(target) => {
            let reply = radio::transmit(
                sim,
                id,
                target,
                RadioMessage::CanDock,
                RadioPayload::default(),
                rules,
                effects,
            );
            let tethered = sim
                .substrate
                .entities
                .get(id)
                .is_some_and(|entity| entity.seldom.tether.partner().is_some());
            if waits_for_pickup(rules.phobos(), tethered, reply) {
                // 0x004D946C: neither the link nor the waypoints change.
            } else if reply != RadioResponse::Roger && !tethered {
                // 0x004D92CE..0x004D92E8.
                radio::transmit_to_contact(sim, id, RadioMessage::Break, rules, effects);
                crate::sim::world::enter_idle_mode(sim, id, rules, registry, effects);
            } else {
                let popped = pop_nav_queue(
                    &sim.substrate.occupancy,
                    &mut sim.substrate.entities,
                    &sim.substrate.miners,
                    &mut sim.substrate.call_follow_ups,
                    &sim.substrate.voxel_anims,
                    &sim.interner,
                    &sim.terrain_objects,
                    &sim.session,
                    &sim.house_alliances,
                    &sim.houses,
                    sim.map.resolved_terrain.as_ref(),
                    sim.map.overlay_grid.as_ref(),
                    rules,
                    id,
                );
                sim.apply_call_follow_ups(rules, effects);
                if !popped {
                    teleporter_reassign(
                        &mut sim.substrate.entities,
                        &mut sim.substrate.call_follow_ups,
                        &sim.substrate.voxel_anims,
                        &sim.interner,
                        &sim.terrain_objects,
                        &sim.session,
                        &sim.house_alliances,
                        &sim.houses,
                        sim.map.resolved_terrain.as_ref(),
                        sim.map.overlay_grid.as_ref(),
                        rules,
                        id,
                    );
                    sim.apply_call_follow_ups(rules, effects);
                }
            }
        }
    }
    // 0x004D946C..0x004D9497: the CURRENT mission's Rate (a Commence above may
    // have changed it).
    Simulation::mission_rate_epilogue_for(
        &mut sim.scenario_rng,
        &sim.substrate,
        rules,
        id,
        MissionType::Enter,
    )
}

/// `0x004D92ED..0x004D93E3`: with no NavCom and a waypoint queued, a
/// piggyback that `Is_Ok_To_End` allows ends first (`0x004D9309..0x004D937C`,
/// no `Is_Piggybacking` test), then the class setter takes `NavQueue[0]` with
/// the flag 0 (the queue is kept) and the first entry is deleted, both as
/// the caller's last acts: left for it
/// ([`crate::sim::world::CallFollowUp::Destination`], whose preflight
/// answers here, then [`crate::sim::world::CallFollowUp::NavQueuePop`]),
/// which makes them when its call returns. Returns whether this arm ran.
fn pop_nav_queue(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    miners: &crate::sim::miner::MinerStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    id: u64,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return false;
    };
    if entity.navigation.nav_com().is_some() || entity.navigation.nav_queue().is_empty() {
        return false;
    }
    let _ = try_end_piggyback(
        occupancy,
        &mut *entities,
        miners,
        &mut *call_follow_ups,
        interner,
        houses,
        terrain,
        session.binary_frame(),
        id,
        rules,
    );
    let Some(entity) = entities.get(id) else {
        return false;
    };
    let first = entity.navigation.nav_queue()[0];
    // 0x004D939A: vt+0x480(NavQueue[0], 0).
    let _ = crate::sim::mission::authority::leave_destination_represented(
        &*entities,
        &mut *call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        id,
        Some(first),
        rules,
        true,
    );
    // The shift deletes the first entry of the queue the setter left; the
    // UnitRepair arm's modified NULL (`0x007423CA`) may have emptied it.
    call_follow_ups.push(crate::sim::world::CallFollowUp::NavQueuePop { id });
    true
}

/// `0x004D93E8..0x004D941D`: a `Teleporter=` type (TechnoType+0xCD4) drops
/// NavCom and NavComAux raw and hands the old NavCom, whatever it names, back
/// to the class setter with the flag 1. On a Unit's pad approach that re-runs
/// the Teleporter arm and the Teleport Move_To; after the warp NavCom is NULL
/// and the setter returns at once (`0x00741A80`).
fn teleporter_reassign(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    id: u64,
) {
    let Some(entity) = entities.get(id) else {
        return;
    };
    if !interner
        .object_type(entity.type_ref(), rules)
        .is_some_and(|object| object.teleporter)
    {
        return;
    }
    let nav = entity.navigation.nav_com();
    if let Some(entity) = entities.get_mut(id) {
        entity.navigation.stop_moving();
    }
    let _ = leave_destination_represented(
        &*entities,
        call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        id,
        nav,
        rules,
        false,
    );
}

#[cfg(all(test, tests_sim_h_o))]
mod pickup_tests {
    use super::{Simulation, waits_for_pickup};
    use crate::rules::ruleset::RuleSet;
    use crate::rules::terrain_rules::LandType;
    use crate::sim::combat::TargetKind;
    use crate::sim::command::Command;
    use crate::sim::mission::MissionType;
    use crate::sim::radio::RadioResponse;

    #[test]
    fn only_an_untethered_docking_answer_waits_and_only_with_phobos() {
        assert!(waits_for_pickup(true, false, RadioResponse::Docking));
        assert!(!waits_for_pickup(false, false, RadioResponse::Docking));
        assert!(!waits_for_pickup(true, true, RadioResponse::Docking));
        for reply in [
            RadioResponse::Roger,
            RadioResponse::Negatory,
            RadioResponse::None,
        ] {
            assert!(!waits_for_pickup(true, false, reply));
        }
    }

    fn rules(phobos: bool) -> RuleSet {
        let mut rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[General]\nFixtureOnly=1\n[VehicleTypes]\n0=MTNK\n1=LCRF\n\
             [Clear]\nFoot=100%\nTrack=100%\nWheel=100%\nHover=100%\nAmphibious=80%\n\
             [Water]\nFoot=0%\nTrack=0%\nWheel=0%\nFloat=100%\nHover=100%\nAmphibious=80%\n\
             [Rock]\nFoot=0%\nTrack=0%\nWheel=0%\nFloat=0%\nHover=0%\nAmphibious=0%\n\
             [MTNK]\nStrength=300\nArmor=heavy\nSpeed=7\nROT=5\nSize=3\nMovementZone=Normal\n\
             Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
             [LCRF]\nStrength=300\nArmor=light\nSpeed=6\nROT=5\nNaval=yes\nPassengers=12\n\
             SizeLimit=6\nSize=16\nSpeedType=Hover\nMovementZone=Amphibious\n\
             Locomotor={4A582742-9839-11d1-B709-00A024DDAFD1}\n",
        ))
        .unwrap();
        rules.set_phobos_for_test(phobos);
        rules
    }

    /// `count` tanks on the shore, ordered together into a landing craft
    /// afloat. `walled` shuts the craft in where it floats.
    fn ordered(rules: &RuleSet, count: u16, walled: bool) -> (Simulation, u64, Vec<u64>) {
        let mut sim = crate::sim::arena_fixture::rival_arena(rules, 7);
        crate::sim::arena_fixture::flood(
            &mut sim,
            rules,
            32,
            (0..32).flat_map(|y| (16..32).map(move |x| (x, y))),
        );
        if walled {
            let rock = rules
                .terrain_rules
                .semantics_for_land_type(LandType::Rock.as_index())
                .unwrap();
            let terrain = sim.map.resolved_terrain.as_mut().unwrap();
            for (dx, dy) in crate::util::direction::DIRECTION_DELTAS {
                let cell = terrain
                    .cell_mut_for_test((20 + dx) as u16, (10 + dy) as u16)
                    .unwrap();
                cell.land_type = LandType::Rock.as_index();
                cell.base_land_type = cell.land_type;
                cell.speed_costs = rock.speed_costs;
                cell.base_speed_costs = rock.speed_costs;
                cell.ground_walk_blocked = true;
                cell.base_ground_walk_blocked = true;
                cell.zone_type = crate::map::resolved_terrain::recalc_zone_type(
                    false,
                    None,
                    cell.land_type,
                    cell.speed_costs.wheel,
                    None,
                );
            }
            assert!(sim.rebuild_dynamic_navigation(rules));
        }
        sim.set_input_delay_ticks(0);
        let craft = sim
            .spawn_object("LCRF", "Americans", 20, 10, 192, rules)
            .unwrap();
        let tanks: Vec<u64> = (0..count)
            .map(|index| {
                sim.spawn_object("MTNK", "Americans", 10, 8 + index * 2, 64, rules)
                    .unwrap()
            })
            .collect();
        for &tank in &tanks {
            assert!(sim.apply_command(
                "Americans",
                &Command::clicked_mission(tank, MissionType::Enter, TargetKind::Entity(craft)),
                Some(rules),
            ));
        }
        (sim, craft, tanks)
    }

    fn run(sim: &mut Simulation, rules: &RuleSet, frames: u32) {
        for _ in 0..frames {
            let grid = crate::sim::world::path_grid_snapshot(&sim.map.path_grid).unwrap();
            let _ = sim.advance_tick(&[], Some(rules), Some(&grid), None, 33);
        }
    }

    /// Which of `count` tanks end up inside the craft.
    fn boarded(phobos: bool, count: u16) -> Vec<bool> {
        let rules = rules(phobos);
        let (mut sim, _, tanks) = ordered(&rules, count, false);
        run(&mut sim, &rules, 1200);
        tanks
            .iter()
            .map(|&id| {
                sim.substrate
                    .entities
                    .get(id)
                    .unwrap()
                    .passenger_role()
                    .is_inside_transport()
            })
            .collect()
    }

    fn mission(sim: &Simulation, id: u64) -> MissionType {
        sim.substrate.entities.mission(id).unwrap().known_current()
    }

    /// A tank waits for good for a craft that cannot come, but the player and
    /// the craft's fate can still end the wait.
    #[test]
    fn a_waiting_vehicle_leaves_on_a_new_order_or_without_its_transport() {
        let rules = rules(true);
        for walled in [true, false] {
            for event in ["none", "order", "craft lost", "craft ordered away"] {
                let (mut sim, craft, tanks) = ordered(&rules, 1, walled);
                let tank = tanks[0];
                run(&mut sim, &rules, if walled { 600 } else { 60 });
                assert_eq!(mission(&sim, tank), MissionType::Enter, "{event} {walled}");
                let go = |entity_id, target_rx, target_ry| Command::Move {
                    entity_id,
                    target_rx,
                    target_ry,
                };
                match event {
                    "order" => {
                        assert!(sim.apply_command("Americans", &go(tank, 5, 15), Some(&rules)));
                    }
                    "craft lost" => {
                        let context = crate::sim::world::UninitContext::new(&rules);
                        sim.uninit_with_context(craft, context);
                    }
                    "craft ordered away" => {
                        assert!(sim.apply_command("Americans", &go(craft, 28, 20), Some(&rules)));
                    }
                    _ if walled => {}
                    _ => continue,
                }
                run(&mut sim, &rules, 200);
                let (now, at) = (mission(&sim, tank), &sim.substrate.entities);
                let at = at.get(tank).unwrap().position;
                let expected = match event {
                    "none" => (MissionType::Enter, (10, 8)),
                    "order" => (MissionType::Guard, (5, 15)),
                    _ => (MissionType::Guard, (10, 8)),
                };
                assert_eq!((now, (at.rx(), at.ry())), expected, "{event} {walled}");
            }
        }
    }

    #[test]
    fn vehicles_wait_for_the_landing_craft_that_comes_for_them_with_phobos() {
        // Without Phobos the first one gives up, and stays behind.
        assert_eq!(boarded(false, 1), [false]);
        assert_eq!(boarded(false, 3), [false, true, true]);
        assert_eq!(boarded(true, 1), [true]);
        assert_eq!(boarded(true, 3), [true; 3]);
    }
}
