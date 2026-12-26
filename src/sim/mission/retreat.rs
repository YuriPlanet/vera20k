//! FootClass::Mission_Retreat (`0x004DA2C0`), shared by map-authored Units
//! and Infantry. The Foot destination and MissionClass timer remain owned by
//! their ordinary virtual-dispatch paths.

use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::NavTargetRef;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::ground_pose::object_center_xy;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::world::edge_cell::{Edge, pick_retreat_edge_cell};
use crate::sim::world::{ObjectSubstrate, WorldMap, entity_object_type};

/// The destination the Retreat handler asks its caller to assign before the
/// handler state and cadence epilogue are written.
pub(crate) struct MissionRetreatOutcome {
    pub(crate) destination: Option<NavTargetRef>,
    pub(crate) next_state: Option<u32>,
}

pub(crate) fn mission_retreat(
    playfield_bounds: Option<PlayfieldBounds>,
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    houses: &Houses,
    team_script_vm: &dyn TeamRoster,
    session: &ScenarioSession,
    map: &WorldMap,
    scenario_rng: &mut SimRng,
    id: u64,
    rules: &RuleSet,
) -> MissionRetreatOutcome {
    let actor = substrate
        .entities
        .get(id)
        .expect("live Foot mission receiver");
    let has_destination = actor.navigation.nav_com().is_some();
    let mut destination = None;
    let next_state = match substrate
        .entities
        .mission(id)
        .expect("live Foot mission receiver")
        .handler_state()
    {
        0 => {
            if !has_destination && let Some(object) = entity_object_type(interner, actor, rules) {
                let speed = object.speed_type;
                let edge = houses.get(&actor.owner()).map_or(Edge::North, |house| {
                    // HouseClass::GetStartingEdge50DAA0 reads authored Edge.
                    u8::try_from(house.authored_edge())
                        .ok()
                        .and_then(Edge::from_index)
                        .unwrap_or(Edge::North)
                });
                let [x, y] = object_center_xy(actor);
                let current = ((x / 256) as i16, (y / 256) as i16);
                let team_origin = team_script_vm
                    .member_team_type(id)
                    .and_then(|team| {
                        session.waypoint_cell(team_script_vm.team_type_waypoint(team.id))
                    })
                    .filter(|&cell| cell != (0, 0));
                let mut pick_edge = |reference| {
                    pick_retreat_edge_cell(
                        playfield_bounds,
                        map,
                        substrate,
                        scenario_rng,
                        edge,
                        reference,
                        speed,
                    )
                };
                let picked = team_origin
                    .and_then(&mut pick_edge)
                    .filter(|&cell| cell != (0, 0))
                    .or_else(|| pick_edge(current));
                if let Some((rx, ry)) = picked
                    && let Some(terrain) = map.resolved_terrain.as_ref()
                {
                    // Even the empty result goes through Map5657A0 and
                    // Assign_Destination(vt+480, mode 1), including Dummy.
                    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
                    let (x, y) = cells.coord(cells.lookup((rx as i16, ry as i16)));
                    destination = Some(NavTargetRef::cell(x as u16, y as u16));
                }
            }
            Some(1)
        }
        1 if !has_destination => Some(0),
        _ => None,
    };
    MissionRetreatOutcome {
        destination,
        next_state,
    }
}

#[cfg(all(test, tests_sim_h_o))]
mod tests {
    use super::*;
    use crate::map::basic::BridgeDestroyabilityMode;
    use crate::map::entities::EntityCategory;
    use crate::map::map_file::MapFile;
    use crate::map::resolved_terrain::test_flat_ground_grid;
    use crate::sim::mission::MissionDispatchTimer;
    use crate::sim::mission::MissionType;
    use crate::sim::runtime::{SimResources, SimRuntime, populate_staged_fixture};
    use crate::sim::scenario_session::ScenarioDescriptor;
    use crate::sim::world::TickLane;
    use crate::sim::world::{FrameEffects, Simulation};

    fn run_mission_retreat(
        sim: &mut Simulation,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let outcome = mission_retreat(
            sim.playfield_bounds(),
            &sim.substrate,
            &sim.interner,
            &sim.houses,
            &*sim.team_script_vm,
            &sim.session,
            &sim.map,
            &mut sim.scenario_rng,
            id,
            rules,
        );
        if let Some(destination) = outcome.destination {
            let _ = sim.assign_destination_represented(id, Some(destination), rules, effects);
        }
        if let Some(state) = outcome.next_state
            && let Some(mission) = sim.substrate.entities.mission_mut(id)
        {
            mission.set_handler_state(state);
        }
        let _ = Simulation::mission_rate_epilogue_for(
            &mut sim.scenario_rng,
            &sim.substrate,
            rules,
            id,
            MissionType::Retreat,
        );
    }

    fn authored_retreat_runtime() -> SimRuntime {
        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[Retreat]\nRate=.1\nRecruitable=no\n\
             [InfantryTypes]\n0=FOOT\n[FOOT]\nStrength=100\nSpeed=4\nMovementZone=Infantry\n\
             Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
             [VehicleTypes]\n0=TRACK\n1=FOOT\n[TRACK]\nStrength=100\nSpeed=6\nSpeedType=Track\nMovementZone=Normal\n\
             Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
        )).unwrap();
        let map = MapFile::from_bytes(
            b"[Map]\nTheater=TEMPERATE\nSize=0,0,64,64\nLocalSize=2,4,60,50\n\
              [Basic]\nNewINIFormat=4\nPlayer=Americans\n\
              [Units]\n0=Americans,TRACK,256,40,33,0,Retreat,None,0,-1,0,-1,1,1\n\
              [Infantry]\n0=Americans,FOOT,256,40,32,0,Retreat,0,None,0,-1,0,1,1\n\
              [IsoMapPack5]\n1=CAAEABUAAAAAEQAA\n",
        )
        .unwrap();
        let descriptor = ScenarioDescriptor {
            map_width: 128,
            map_height: 128,
            ..Default::default()
        };
        let mut sim = Simulation::from_descriptor(&descriptor);
        sim.native_unique_ids =
            Some(crate::sim::native_identity::NativeUniqueIdCursor::for_synthetic_simulation());
        populate_staged_fixture(
            &mut sim,
            &map,
            &test_flat_ground_grid(128),
            "TEMPERATE",
            &rules,
            Some(rules.overlay_registry()),
            None,
            BridgeDestroyabilityMode::CampaignOrEditor,
            &descriptor,
            None,
            |sim| {
                let owner = sim.interner.intern("Americans");
                sim.houses
                    .register(crate::sim::house_state::HouseState::new(
                        owner, 0, None, true, 0, 10,
                    ));
            },
        )
        .unwrap();
        let path = crate::sim::pathfinding::PathGrid::from_resolved_terrain(
            sim.map.resolved_terrain.as_ref().unwrap(),
        );
        sim.rebuild_zone_grid(&path);
        SimRuntime {
            simulation: sim,
            resources: std::sync::Arc::new(SimResources::new(rules)),
        }
    }

    #[test]
    fn authored_ground_retreat_reaches_bound_mission_dispatch() {
        let mut runtime = authored_retreat_runtime();
        let before = runtime.simulation.session().binary_frame();
        runtime
            .advance_frame(&[], 67, TickLane::Ordinary, &mut FrameEffects::default())
            .unwrap();
        let sim = &runtime.simulation;
        for category in [EntityCategory::Unit, EntityCategory::Infantry] {
            let actor = sim
                .substrate
                .entities
                .values()
                .find(|actor| actor.category() == category)
                .expect("placed Foot");
            let mission = sim.substrate.entities.mission(actor.stable_id()).unwrap();
            assert_eq!(mission.current().known(), Some(MissionType::Retreat));
            assert_eq!(mission.handler_state(), 1);
            let timer: MissionDispatchTimer = mission.dispatch_timer();
            assert_eq!(timer.start_frame(), before as i32);
            assert!((90..=92).contains(&timer.delay()));
            assert!(matches!(
                actor.navigation.nav_com(),
                Some(NavTargetRef::Cell { .. })
            ));
        }
    }

    #[test]
    fn infantry_retreat_with_a_shared_type_name_uses_foot_passability() {
        let mut runtime = authored_retreat_runtime();
        let rules = &runtime.resources.rules;
        let sim = &mut runtime.simulation;
        // Isolate the land and occupancy gates as in the supplied-cell
        // native controls. The first north pair admits only foot traffic.
        sim.map.zone_grid = None;
        let entry = sim
            .map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(36, 31)
            .unwrap();
        entry.speed_costs.track = None;
        entry.speed_costs.wheel = None;
        entry.base_speed_costs = entry.speed_costs;
        let (id, _) = sim
            .entities()
            .iter_sorted()
            .find(|(_, actor)| actor.category() == EntityCategory::Infantry)
            .unwrap();
        run_mission_retreat(sim, id, rules, &mut FrameEffects::default());
        assert_eq!(
            sim.entities().get(id).unwrap().navigation.nav_com(),
            Some(NavTargetRef::cell(36, 31))
        );
    }

    #[test]
    fn empty_south_retreat_stamps_the_dummy_before_the_drive_reads_its_destination() {
        use crate::map::resolved_terrain::NativeCellQuery;
        use crate::sim::movement::track_process::TrackFamily;
        let mut runtime = authored_retreat_runtime();
        let sim = &mut runtime.simulation;
        let rules = &runtime.resources.rules;
        let id = sim
            .spawn_object("TRACK", "Americans", 72, 83, 0, rules)
            .unwrap();
        let terrain = sim.map.resolved_terrain.as_mut().unwrap();
        // The self-occupied south reference is real; (0,0) is outside the
        // map's allocation and must overwrite a previous Dummy coordinate.
        terrain.test_set_native_allocated_cells(&[(72, 83)]);
        NativeCellQuery::canonical(terrain).lookup((-3, 8));
        run_mission_retreat(sim, id, rules, &mut FrameEffects::default());
        let actor = sim.entities().get(id).unwrap();
        assert_eq!(actor.navigation.nav_com(), Some(NavTargetRef::cell(0, 0)));
        let dest = actor
            .locomotor
            .as_ref()
            .unwrap()
            .track_destination(TrackFamily::Drive)
            .unwrap();
        assert_eq!((dest.x, dest.y), (128, 128));
    }
}
