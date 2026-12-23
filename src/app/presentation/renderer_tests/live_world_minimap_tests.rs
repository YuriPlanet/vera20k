//! The minimap's object pass reads the live world whenever no world copy
//! stands (`SimHost::presentation`): a release build draws it between two
//! ticks it ran inline. What the pass looks up must not reach the
//! simulation, or a peer that draws then and one that does not start the
//! next tick from different worlds and desync.

use crate::app::presentation::frame::PresentationFrame;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::render::radar::minimap::logic_order_updates;
use crate::render::radar::tracker::RadarProjectionFacts;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::LandType;
use crate::sim::components::NavTargetRef;
use crate::sim::house_state::HouseState;
use crate::sim::runtime::SimRuntime;
use crate::sim::world::{FrameEffects, Simulation, TickLane};

const RULES: &str = "[InfantryTypes]\n[VehicleTypes]\n0=AMCV\n[AircraftTypes]\n[BuildingTypes]\n\
     [AMCV]\nStrength=1000\nSpeed=4\nSight=0\n\
     Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n\
     [Clear]\nFoot=100%\nTrack=100%\nWheel=100%\nFloat=0%\n";

const SIDE: u16 = 64;
/// The corner a gamemd map's diamond leaves out of its rectangle: cells
/// the map does not allocate, which every lookup answers with the Dummy.
const CORNER: u16 = 4;
/// Where Beta's vehicle stands, in that corner.
const STRAY: (u16, u16) = (1, 1);
/// The off-map cell Alpha's vehicle holds as its destination. Its NavCom
/// is the Dummy, whose live coordinate it drives to
/// (`navcom::retained_cell_coord`), as gamemd's pointer to the Dummy does.
const DESTINATION: (u16, u16) = (2, 0);
const TICKS: u32 = 30;

/// One peer's world: Alpha's vehicle in open ground, holding an off-map
/// destination, and Beta's standing in the corner the map does not
/// allocate.
fn peer(rules: &RuleSet) -> (SimRuntime, u64) {
    let mut sim = Simulation::with_seed(0x0065_5C50);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    for (index, name) in ["Alpha", "Beta"].into_iter().enumerate() {
        let owner = sim.interner_mut_for_test().intern(name);
        sim.houses_mut_for_test()
            .register(HouseState::new(owner, index as u8, None, true, 0, 10));
    }
    let alpha = sim.interner().get("Alpha").unwrap();
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(alpha));
    let costs = rules
        .terrain_rules
        .semantics_for_land_type(LandType::Clear.as_index())
        .unwrap()
        .speed_costs;
    let cells = (0..SIDE)
        .flat_map(|y| {
            (0..SIDE).map(move |x| {
                let mut cell = crate::map::resolved_terrain::test_flat_cell(x, y);
                cell.speed_costs = costs;
                cell.base_speed_costs = costs;
                cell
            })
        })
        .collect();
    sim.install_resolved_terrain_for_new_map(ResolvedTerrainGrid::from_cells(SIDE, SIDE, cells));
    assert!(sim.rebuild_dynamic_navigation(rules));
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    let walker = sim.spawn_object("AMCV", "Alpha", 30, 30, 0, rules).unwrap();
    sim.spawn_object("AMCV", "Beta", STRAY.0, STRAY.1, 0, rules)
        .unwrap();
    let allocated: Vec<_> = (0..SIDE)
        .flat_map(|y| (0..SIDE).map(move |x| (x, y)))
        .filter(|&(x, y)| x >= CORNER || y >= CORNER)
        .collect();
    sim.resolved_terrain_mut_for_test()
        .as_mut()
        .unwrap()
        .test_set_native_allocated_cells(&allocated);
    sim.entity_mut_for_test(walker)
        .unwrap()
        .navigation
        .set_nav_com_for_test(Some(NavTargetRef::cell(DESTINATION.0, DESTINATION.1)));
    (SimRuntime::from_simulation(sim), walker)
}

/// One tick, after which the simulation's last lookup is the walker's
/// destination: the Dummy holds that cell's coordinate.
fn tick(runtime: &mut SimRuntime) {
    runtime
        .advance_frame(
            &[],
            crate::app::types::SIM_TICK_MS,
            TickLane::Ordinary,
            &mut FrameEffects::default(),
        )
        .unwrap();
    let terrain = runtime.simulation.resolved_terrain().unwrap();
    NativeCellQuery::canonical(terrain).lookup((DESTINATION.0 as i16, DESTINATION.1 as i16));
}

/// The minimap's object pass (`MinimapRenderer::update_unit_dots`) over
/// `runtime`'s live world, as the app runs it when no world copy stands.
fn draw_minimap(runtime: &SimRuntime, rules: &RuleSet) {
    let view = runtime.view();
    let frame = PresentationFrame::of_test(view.simulation(), rules);
    let terrain = view.resolved_terrain();
    let cells = terrain.map(NativeCellQuery::isolated);
    let projection = RadarProjectionFacts {
        native_surface: None,
        world_origin_x: 0.0,
        world_origin_y: 0.0,
        world_width: 1.0,
        world_height: 1.0,
        map_offset_x: 0.0,
        map_offset_y: 0.0,
        map_pixel_w: 1.0,
        map_pixel_h: 1.0,
    };
    assert_eq!(
        crate::render::snapshot::SnapshotObjects::radar_order(&frame),
        runtime.simulation.logic_order()
    );
    let updates = logic_order_updates(
        &frame,
        view.session().current_house(),
        view.fog(),
        view.house_alliances(),
        false,
        &view.control_projection(),
        Some(rules),
        Some(view.interner()),
        projection,
        view.playfield_authority().0,
        terrain,
        cells.as_ref(),
        false,
    );
    assert_eq!(
        updates.iter().flatten().count(),
        2,
        "both vehicles reach the pass"
    );
}

/// The parts of the state hash in which two worlds differ.
fn differing_parts(a: &Simulation, b: &Simulation) -> Vec<&'static str> {
    a.state_hash_owners()
        .iter()
        .zip(b.state_hash_owners().iter())
        .filter(|(mine, theirs)| mine.1 != theirs.1)
        .map(|(mine, _)| mine.0)
        .collect()
}

/// Where the walker drives: its off-map destination's live coordinate.
fn destination(runtime: &SimRuntime) -> (i32, i32) {
    let coord = runtime
        .simulation
        .effective_shared_cell_dummy()
        .snapshot()
        .coord;
    (coord.0, coord.1)
}

/// Two peers run the same ticks; one draws its minimap from the live world
/// after each. Beta's vehicle stands off the map, so the pass asks the map
/// about a cell it does not allocate. Before the pass kept every lookup to
/// an isolated query, that stamped the simulation's Dummy with the stray's
/// cell: the drawing peer's walker then drove to the stray instead of its
/// destination, and the peers' state hashes parted.
#[test]
fn drawing_the_minimap_from_the_live_world_keeps_peers_in_step() {
    let rules = RuleSet::from_ini(&IniFile::from_str(RULES)).unwrap();
    let (mut drawn, walker) = peer(&rules);
    let (mut other, other_walker) = peer(&rules);
    assert_eq!(walker, other_walker);
    for frame in 0..TICKS {
        tick(&mut drawn);
        tick(&mut other);
        assert_eq!(
            destination(&drawn),
            (i32::from(DESTINATION.0), i32::from(DESTINATION.1)),
            "frame {frame}: the walker's destination"
        );
        draw_minimap(&drawn, &rules);
        assert_eq!(
            destination(&drawn),
            destination(&other),
            "frame {frame}: drawing the minimap moved the walker's destination"
        );
        assert_eq!(
            differing_parts(&drawn.simulation, &other.simulation),
            Vec::<&str>::new(),
            "frame {frame}: drawing the minimap changed the live world"
        );
        assert_eq!(
            drawn.simulation.state_hash(),
            other.simulation.state_hash(),
            "frame {frame}"
        );
    }
}
