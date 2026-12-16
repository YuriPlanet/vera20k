//! Repairable reach (`RepairableReach=`), its refresh (`ReachRefresh=`) and
//! the bridges worth mending (`MendRoutes=`).

use super::*;
use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid, zone_class};
use crate::rules::ruleset::RuleSet;
use crate::rules::vera_ai::{AiProfile, BrainTuning};
use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
use crate::sim::command::Command;
use crate::sim::house_state::{HouseDifficulty, HouseState};
use crate::sim::pathfinding::{PathGrid, passability::LandType, zone_map::ZoneGrid};
use crate::sim::vera_commander::army::tests::{engineer_at, huts_view};
use crate::sim::vera_commander::{CommanderState, Dice, think, think_with};

const SIZE: u16 = 64;
/// The river (or the wall) runs north to south over these columns.
const CUT: std::ops::RangeInclusive<u16> = 30..=33;
/// The rows of the bridge across it.
const DECK: std::ops::RangeInclusive<u16> = 20..=22;
/// The fallen bridge's caps, at its west and east ends.
const WEST_CAP: u16 = 29;
const EAST_CAP: u16 = 34;
/// A collapsed cap of a low bridge whose overlay lies north to south: the
/// bridge runs east to west.
const CAP: crate::rules::overlay_types::OverlayId = 100;
/// Repair huts beside the west and the east end.
const WEST_HUT: (u16, u16) = (27, 18);
const EAST_HUT: (u16, u16) = (36, 18);
/// A tank of it in sight of the west hut.
const LOOKOUT: (u16, u16) = (24, 18);
/// Its base (west) and the enemy's (east).
const HOME: (u16, u16) = (10, 21);
const ENEMY: (u16, u16) = (52, 21);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Split {
    /// Water no land unit crosses.
    River,
    /// A wall Normal units stop at; Destroyer units break or crush it.
    Wall,
}

/// The map: open ground, cut north to south by `split`, with the bridge's
/// rows open again when `deck` (the bridge mended).
fn terrain(split: Split, deck: bool) -> ResolvedTerrainGrid {
    let mut cells = Vec::with_capacity(usize::from(SIZE) * usize::from(SIZE));
    for y in 0..SIZE {
        for x in 0..SIZE {
            let mut cell = ResolvedTerrainCell::clear_for_test(x, y);
            // A tile of no bridge set: the fallen bridge is its overlay.
            cell.final_tile_index = 1000;
            // Infantry walk it too.
            cell.speed_costs.foot = cell.speed_costs.wheel;
            cell.base_speed_costs = cell.speed_costs;
            if CUT.contains(&x) && !(deck && DECK.contains(&y)) {
                match split {
                    Split::River => {
                        cell.zone_type = zone_class::WATER;
                        cell.land_type = LandType::Water.as_index();
                        cell.ground_walk_blocked = true;
                    }
                    Split::Wall => cell.zone_type = zone_class::WALL,
                }
            }
            cells.push(cell);
        }
    }
    ResolvedTerrainGrid::from_cells(SIZE, SIZE, cells)
}

fn zones(terrain: &ResolvedTerrainGrid) -> ZoneGrid {
    ZoneGrid::build_with_terrain(&PathGrid::from_resolved_terrain(terrain), terrain, &[], SIZE, SIZE)
}

fn set_ground(sim: &mut Simulation, split: Split, deck: bool) {
    let terrain = terrain(split, deck);
    *sim.zone_grid_mut_for_test() = Some(zones(&terrain).into());
    *sim.resolved_terrain_mut_for_test() = Some(terrain);
}

/// The fallen bridge's caps at both ends.
fn lay_caps(sim: &mut Simulation) {
    let grid = sim
        .overlay_grid_mut_for_test()
        .get_or_insert_with(|| crate::sim::overlay_grid::OverlayGrid::new(SIZE, SIZE));
    for y in DECK {
        for x in [WEST_CAP, EAST_CAP] {
            grid.cell_mut_for_test(x, y).overlay_id = Some(CAP);
        }
    }
}

fn rules() -> RuleSet {
    RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n2=Neutral\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [InfantryTypes]\n0=ENGINEER\n\
         [VehicleTypes]\n0=TANK\n\
         [BuildingTypes]\n0=NAHAND\n1=NAWEAP\n2=CABHUT\n3=GAPOWR\n\
         [Shell]\nDamage=60\nROF=40\nRange=5\nWarhead=AP\nProjectile=Invisible\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [ENGINEER]\nStrength=75\nCost=500\nSpeed=4\nSight=4\nOwner=Russians\nPrerequisite=NAHAND\n\
         Engineer=yes\nTechLevel=1\n\
         [TANK]\nStrength=400\nCost=900\nSpeed=6\nSight=6\nOwner=Russians\nPrerequisite=NAWEAP\n\
         TechLevel=1\nPrimary=Shell\n\
         [NAHAND]\nStrength=500\nCost=500\nFactory=InfantryType\nOwner=Russians\nSight=50\nTechLevel=1\n\
         [NAWEAP]\nStrength=1000\nCost=2000\nFactory=UnitType\nOwner=Russians\nSight=50\nTechLevel=1\n\
         [CABHUT]\nStrength=1000\nBridgeRepairHut=yes\nInsignificant=yes\n\
         [GAPOWR]\nStrength=600\nCost=800\nPower=200\n",
    ))
    .unwrap()
}

/// The river map with its fallen bridge, a Russian base (barracks, war
/// factory and `tanks` tanks at home) facing an American power plant over
/// the river, and the bridge's repair huts at `huts`. Returns the power
/// plant's id too.
fn arena(rules: &RuleSet, huts: &[(u16, u16)], tanks: usize) -> (Simulation, InternedId, u64) {
    let mut sim = rival_arena_with_size(rules, 17, SIZE);
    let neutral = sim.intern("Neutral");
    let mut civilians = HouseState::new(neutral, 2, Some(neutral), false, 0, 10);
    crate::sim::commander_bridge::fixtures::resolve_multiplay_passive(
        &mut civilians,
        rules,
        Some("Neutral"),
    );
    sim.register_house(civilians);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    sim.set_input_delay_ticks(0);
    let owner = sim.interner().get("Russians").unwrap();
    {
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Adaptive, rules, 0, 0);
        house.economy_mut().add_credits(5000);
    }
    set_ground(&mut sim, Split::River, false);
    lay_caps(&mut sim);
    // The map is open to it: what it knows is in its memory.
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(SIZE, SIZE);
    sim.fog_mut_for_test().reveal_all_for_owner(owner);
    sim.spawn_object("NAHAND", "Russians", 8, 16, 0, rules)
        .unwrap();
    sim.spawn_object("NAWEAP", "Russians", 8, 24, 0, rules)
        .unwrap();
    for i in 0..tanks {
        sim.spawn_object("TANK", "Russians", 12 + i as u16 % 4, 19 + i as u16 / 4, 0, rules)
            .unwrap();
    }
    let enemy = sim
        .spawn_object("GAPOWR", "Americans", ENEMY.0, ENEMY.1, 0, rules)
        .unwrap();
    for &hut in huts {
        sim.spawn_object("CABHUT", "Neutral", hut.0, hut.1, 0, rules)
            .unwrap();
    }
    // A tank that has the huts in sight.
    if !huts.is_empty() {
        sim.spawn_object("TANK", "Russians", LOOKOUT.0, LOOKOUT.1, 0, rules)
            .unwrap();
    }
    // The start places: the enemy's base is where it starts.
    let waypoint = |index: u32, (rx, ry): (u16, u16)| {
        (index, crate::map::waypoints::Waypoint { index, rx, ry })
    };
    sim.session_mut_for_test()
        .install_waypoints(&std::collections::HashMap::from([
            waypoint(0, HOME),
            waypoint(1, ENEMY),
        ]));
    (sim, owner, enemy)
}

/// It remembers the enemy's power plant `enemy`.
fn remembers(sim: &Simulation, state: &mut CommanderState, enemy: u64) {
    state.memory.objects.insert(
        enemy,
        crate::sim::commander_state::Remembered {
            owner: sim.interner().get("Americans").unwrap(),
            type_id: sim.interner().get("GAPOWR").unwrap(),
            cell: ENEMY,
            hp: 600,
            seen: 1,
            building: true,
            lost: false,
            cargo: Vec::new(),
        },
    );
}

fn keys(on: bool) -> BrainTuning {
    BrainTuning {
        repairable_reach: on,
        reach_refresh: on,
        mend_routes: on,
        ..BrainTuning::default()
    }
}

fn normal(sim: &Simulation) -> &ZoneMap {
    sim.zone_grid()
        .unwrap()
        .map_for(MovementZone::Normal)
        .unwrap()
}

fn zone(sim: &Simulation, cell: (u16, u16)) -> ZoneId {
    normal(sim).zone_at(cell.0, cell.1, MovementLayer::Ground)
}

fn home_reach(sim: &Simulation) -> Reach {
    Reach::new(MovementZone::Normal, zone(sim, HOME))
}

fn plain_arena() -> Simulation {
    let mut sim = rival_arena_with_size(&rules(), 17, SIZE);
    set_ground(&mut sim, Split::River, false);
    lay_caps(&mut sim);
    sim
}

/// The view of a commander at home that has seen the huts `huts`.
fn home_view(huts: Vec<(u64, (u16, u16))>) -> View {
    let mut view = huts_view(100, Vec::new(), huts);
    view.base_center = HOME;
    view.map_size = (SIZE, SIZE);
    view
}

/// The zones of the two banks.
fn zones_of(banks: Option<[(ZoneId, (u16, u16)); 2]>) -> Option<(ZoneId, ZoneId)> {
    banks.map(|[a, b]| (a.0, b.0))
}

#[test]
fn a_fallen_bridges_banks_are_the_zones_on_either_side_of_its_gap() {
    let mut sim = plain_arena();
    let (west, east) = (zone(&sim, HOME), zone(&sim, ENEMY));
    assert_ne!(west, east, "the river splits the map");
    let map = normal(&sim);
    // From the west cap along the bridge, from the east cap, from the water.
    assert_eq!(
        banks(map, (WEST_CAP, 21), Some((1, 0))),
        Some([(west, (WEST_CAP, 21)), (east, (EAST_CAP, 21))])
    );
    assert_eq!(zones_of(banks(map, (EAST_CAP, 21), Some((1, 0)))), Some((east, west)));
    assert_eq!(zones_of(banks(map, (31, 21), Some((1, 0)))), Some((west, east)));
    // A bridge given the wrong way along still finds its banks.
    assert_eq!(zones_of(banks(map, (WEST_CAP, 21), Some((0, 1)))), Some((west, east)));
    // Along the bank, no gap: no banks.
    assert_eq!(banks_along(map, (WEST_CAP, 21), (0, 1)), None);
    // A standing (mended) bridge joins the banks: one zone, no crossing.
    set_ground(&mut sim, Split::River, true);
    assert_eq!(banks(normal(&sim), (WEST_CAP, 21), Some((1, 0))), None);
}

fn bank(zone: ZoneId, mends: bool) -> Bank {
    Bank {
        zone,
        cell: (0, 0),
        mends,
    }
}

#[test]
fn a_hut_mends_from_the_bank_it_stands_on() {
    let (home, far, enemy) = (1, 2, 3);
    let near_hut = Crossing {
        banks: [bank(home, true), bank(far, false)],
        hut: Some((7, (0, 0))),
    };
    let far_hut = Crossing {
        banks: [bank(home, false), bank(far, true)],
        hut: Some((8, (0, 0))),
    };
    let unseen = Crossing {
        banks: [bank(home, true), bank(far, true)],
        hut: None,
    };
    let on = Crossing {
        banks: [bank(enemy, false), bank(far, true)],
        hut: Some((9, (0, 0))),
    };
    assert_eq!(way(home, &[home], &[]), Some(Vec::new()));
    assert_eq!(way(home, &[far], &[near_hut.clone()]), Some(vec![(0, 0)]));
    // The hut stands on the far bank: an engineer on foot does not get there.
    assert_eq!(way(home, &[far], &[far_hut.clone()]), None);
    // A hut not seen yet may stand on either bank.
    assert_eq!(way(home, &[far], &[unseen]), Some(vec![(0, 0)]));
    // Once over the first bridge, the second's hut on that bank mends it.
    assert_eq!(
        way(home, &[enemy], &[on.clone(), far_hut, near_hut]),
        Some(vec![(2, 0), (0, 1)])
    );
    assert_eq!(way(home, &[enemy], &[on]), None);
}

fn eval_land_reach(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    state: &ArmyState,
    reaches: &[Reach],
    to: (u16, u16),
    blocked: bool,
) -> LandReach {
    let ends = broken_ends(sim, view.map_size);
    land_reach(sim, rules, view, memory, profiles, state, &ends, reaches, to, blocked)
}

#[test]
fn the_land_way_opens_after_mending_a_seen_hut_not_one_on_the_far_bank() {
    let rules = rules();
    let mut sim = plain_arena();
    let profiles = Profiles::new(sim.interner(), &rules);
    let state = ArmyState::default();
    let memory = Memory::default();
    let reaches = [home_reach(&sim)];
    let hut = (77, WEST_HUT);
    // The hut on its own bank: the way opens once the bridge is mended.
    let land = eval_land_reach(&sim, &rules, &home_view(vec![hut]), &memory, &profiles, &state, &reaches, ENEMY, false);
    let fix = land.fix().expect("a fix opens the way");
    assert_eq!(fix.huts, vec![hut]);
    assert!(fix.unseen.is_empty() && !fix.walls);
    assert!(land.open());
    // Its attacks' marks do not close a way the bridge cut.
    assert!(eval_land_reach(&sim, &rules, &home_view(vec![hut]), &memory, &profiles, &state, &reaches, ENEMY, true).open());
    // A hut given up by its engineers is not counted as an open fix.
    let mut shunned = ArmyState::default();
    shunned.hut_fails.push((hut.0, 50));
    let mut looked_west = home_view(vec![hut]);
    looked_west.sight.add_source((WEST_CAP - 1, 21), 2);
    assert_eq!(
        eval_land_reach(&sim, &rules, &looked_west, &memory, &profiles, &shunned, &reaches, ENEMY, false),
        LandReach::No
    );
    // Seeing only the far-bank hut while our own bank is still unseen still
    // scouts our own bank for a near-side repair hut.
    let far_only_unseen = eval_land_reach(
        &sim,
        &rules,
        &home_view(vec![(78, EAST_HUT)]),
        &memory,
        &profiles,
        &state,
        &reaches,
        ENEMY,
        false,
    );
    assert_eq!(
        far_only_unseen.fix().map(|fix| fix.unseen.len()),
        Some(1),
        "seen far-bank hut must not suppress scouting an unseen near bank"
    );
    // Once its own bank's hut neighborhood is looked at with no hut there, only
    // the far-bank hut remains: nothing it can mend on foot.
    let mut far_only = home_view(vec![(78, EAST_HUT)]);
    far_only.sight.add_source((WEST_CAP - 3, 20), 7);
    assert_eq!(
        eval_land_reach(&sim, &rules, &far_only, &memory, &profiles, &state, &reaches, ENEMY, false),
        LandReach::No
    );
    // No fallen bridge at all: water only.
    *sim.overlay_grid_mut_for_test() = None;
    assert_eq!(
        eval_land_reach(&sim, &rules, &home_view(Vec::new()), &memory, &profiles, &state, &reaches, ENEMY, false),
        LandReach::No
    );
    // Mended: reached by land, unless its attacks found every building out
    // of reach.
    set_ground(&mut sim, Split::River, true);
    let reaches = [home_reach(&sim)];
    assert_eq!(
        eval_land_reach(&sim, &rules, &home_view(vec![hut]), &memory, &profiles, &state, &reaches, ENEMY, false),
        LandReach::Yes
    );
    assert_eq!(
        eval_land_reach(&sim, &rules, &home_view(vec![hut]), &memory, &profiles, &state, &reaches, ENEMY, true),
        LandReach::No
    );
}

#[test]
fn a_fallen_bridge_whose_hut_it_has_not_looked_for_is_a_way_to_look_at() {
    let rules = rules();
    let mut sim = plain_arena();
    let profiles = Profiles::new(sim.interner(), &rules);
    let state = ArmyState::default();
    let reaches = [home_reach(&sim)];
    let land = eval_land_reach(&sim, &rules, &home_view(Vec::new()), &Memory::default(), &profiles, &state, &reaches, ENEMY, false);
    let fix = land.fix().expect("a fix opens the way");
    assert!(fix.huts.is_empty());
    assert_eq!(fix.unseen.len(), 1, "one bridge to look at: {:?}", fix.unseen);
    let look = fix.unseen[0];
    assert!(look.0 == WEST_CAP && DECK.contains(&look.1), "its own end of the bridge: {look:?}");
    // Both ends looked at and no hut seen: nothing mends that bridge.
    let mut view = home_view(Vec::new());
    view.sight.add_source((WEST_CAP, 21), 8);
    assert_eq!(
        eval_land_reach(&sim, &rules, &view, &Memory::default(), &profiles, &state, &reaches, ENEMY, false),
        LandReach::No
    );
    // Its own end's hut neighborhood looked at: a hut can only stand on the far
    // bank, where an engineer on foot does not get.
    let mut view = home_view(Vec::new());
    view.sight.add_source((WEST_CAP - 3, 20), 7);
    assert_eq!(
        eval_land_reach(&sim, &rules, &view, &Memory::default(), &profiles, &state, &reaches, ENEMY, false),
        LandReach::No
    );
    // Under Fog of War, an explored empty bridge-bank neighborhood stays
    // looked-at even after the scout leaves sight, avoiding infinite engineer
    // ping-pong loops.
    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .fog_of_war = true;
    let mut mem = Memory::default();
    mem.explored_width = SIZE / crate::sim::commander_state::BLOCK + 1;
    for y in 14..=27u16 {
        for x in (WEST_CAP - 6)..=WEST_CAP {
            mem.mark_explored((x, y), 50);
        }
    }
    assert_eq!(
        eval_land_reach(&sim, &rules, &home_view(Vec::new()), &mem, &profiles, &state, &reaches, ENEMY, false),
        LandReach::No
    );
    // The far end looked at: the hut may stand on its own bank.
    let mut view = home_view(Vec::new());
    view.sight.add_source((EAST_CAP + 1, 21), 2);
    let land = eval_land_reach(&sim, &rules, &view, &Memory::default(), &profiles, &state, &reaches, ENEMY, false);
    assert_eq!(land.fix().map(|fix| fix.unseen.len()), Some(1));
}

/// A fallen high bridge leaves no caps: its two ends come from the map's
/// bridge records, and its own end not looked at yet is where to look for
/// its hut.
#[test]
fn a_fallen_high_bridge_is_read_from_the_bridge_records() {
    use crate::sim::bridge_state::{BridgeEndpointRecord, BridgeRecordKind, BridgeRuntimeState};

    let rules = rules();
    let mut sim = plain_arena();
    let profiles = Profiles::new(sim.interner(), &rules);
    let state = ArmyState::default();
    *sim.overlay_grid_mut_for_test() = None;
    let reaches = [home_reach(&sim)];
    let land = |sim: &Simulation, view: &View| {
        eval_land_reach(sim, &rules, view, &Memory::default(), &profiles, &state, &reaches, ENEMY, false)
    };
    let records = |sim: &mut Simulation, active: bool| {
        let mut bridges = BridgeRuntimeState::default();
        bridges.test_set_endpoint_records(vec![BridgeEndpointRecord {
            endpoint_a: (EAST_CAP, 21),
            endpoint_b: (WEST_CAP, 21),
            active,
            bridge_kind: BridgeRecordKind::High,
        }]);
        *sim.bridge_state_mut_for_test() = Some(bridges);
    };
    // A standing high bridge's record is no fallen bridge: water only.
    records(&mut sim, true);
    assert_eq!(land(&sim, &home_view(Vec::new())), LandReach::No);
    records(&mut sim, false);
    let fix = land(&sim, &home_view(Vec::new()))
        .fix()
        .cloned()
        .expect("a fallen high bridge opens the way once mended");
    assert_eq!(fix.unseen, vec![(WEST_CAP, 21)], "its own end");
    // Its own end's hut neighborhood looked at, no hut there: nothing it mends on foot.
    let mut view = home_view(Vec::new());
    view.sight.add_source((WEST_CAP - 3, 21), 7);
    assert_eq!(land(&sim, &view), LandReach::No);
}

#[test]
fn walls_it_can_break_through_open_the_way() {
    let wall_rules = RuleSet::from_ini(&clear_ground_ini(
        "[Sides]\nGDI=Americans\nNod=Russians\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [InfantryTypes]\n0=E1\n1=BRUTE\n\
         [VehicleTypes]\n0=TANK\n\
         [BuildingTypes]\n0=NAHAND\n1=NAWEAP\n\
         [E1]\nStrength=100\nCost=200\nSpeed=4\nOwner=Russians,Americans\nPrerequisite=NAHAND\nTechLevel=1\n\
         [BRUTE]\nStrength=300\nCost=500\nSpeed=5\nMovementZone=InfantryDestroyer\nOwner=Russians\nRequiredHouses=Russians\nPrerequisite=NAHAND\nTechLevel=1\n\
         [TANK]\nStrength=400\nCost=900\nSpeed=6\nMovementZone=Destroyer\nOwner=Russians\nRequiredHouses=Russians\nPrerequisite=NAWEAP\nTechLevel=1\n\
         [NAHAND]\nStrength=500\nCost=500\nFactory=InfantryType\nOwner=Russians,Americans\nTechLevel=1\n\
         [NAWEAP]\nStrength=1000\nCost=2000\nFactory=UnitType\nOwner=Russians\nTechLevel=1\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&wall_rules, 17, SIZE);
    sim.intern_rule_type_ids(&wall_rules);
    sim.resolve_type_handles(&wall_rules);
    set_ground(&mut sim, Split::Wall, false);
    sim.spawn_object("NAWEAP", "Russians", 8, 24, 0, &wall_rules)
        .unwrap();
    sim.spawn_object("NAHAND", "Russians", 8, 16, 0, &wall_rules)
        .unwrap();
    sim.spawn_object("NAHAND", "Americans", 52, 16, 0, &wall_rules)
        .unwrap();
    let profiles = Profiles::new(sim.interner(), &wall_rules);
    let state = ArmyState::default();
    let russians = sim.interner().get("Russians").unwrap();
    let americans = sim.interner().get("Americans").unwrap();
    let mut rus_view = View::read(&sim, &wall_rules, &profiles, russians, false, false).unwrap();
    rus_view.base_center = HOME;
    let mut usa_view = View::read(&sim, &wall_rules, &profiles, americans, false, false).unwrap();
    usa_view.base_center = HOME;

    let reaches = [home_reach(&sim)];
    assert!(!super::reaches(&sim, reaches[0], ENEMY, 5), "the wall cuts the way");
    let land = eval_land_reach(&sim, &wall_rules, &rus_view, &Memory::default(), &profiles, &state, &reaches, ENEMY, false);
    assert_eq!(land.fix().map(|fix| fix.walls), Some(true));
    // Once attacks marked every known enemy building unreachable (e.g. Immune=yes
    // walls or impassable trees), wall promotion must not deadlock land mode.
    assert_eq!(
        eval_land_reach(&sim, &wall_rules, &rus_view, &Memory::default(), &profiles, &state, &reaches, ENEMY, true),
        LandReach::No
    );
    // Americans cannot build a Destroyer vehicle: no wall deadlock.
    assert_eq!(
        eval_land_reach(&sim, &wall_rules, &usa_view, &Memory::default(), &profiles, &state, &reaches, ENEMY, false),
        LandReach::No
    );
    // Infantry with a buildable InfantryDestroyer (BRUTE) opens walls; a house
    // with no InfantryDestroyer infantry does not.
    let infantry = sim
        .zone_grid()
        .unwrap()
        .map_for(MovementZone::Infantry)
        .unwrap()
        .zone_at(HOME.0, HOME.1, MovementLayer::Ground);
    let inf_reaches = [Reach::new(MovementZone::Infantry, infantry)];
    let land = eval_land_reach(&sim, &wall_rules, &rus_view, &Memory::default(), &profiles, &state, &inf_reaches, ENEMY, false);
    assert_eq!(land.fix().map(|fix| fix.walls), Some(true));
    assert_eq!(
        eval_land_reach(&sim, &wall_rules, &usa_view, &Memory::default(), &profiles, &state, &inf_reaches, ENEMY, false),
        LandReach::No
    );
}

#[test]
fn a_bridge_to_ore_beyond_the_river_is_worth_an_engineer() {
    let rules = rules();
    let (sim, owner, _) = arena(&rules, &[], 0);
    let profiles = Profiles::new(sim.interner(), &rules);
    let mut view = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    view.huts = vec![(77, WEST_HUT)];
    // Ore beyond the river.
    assert_eq!(ore_huts(&sim, &view, &profiles, &[(50, 40)]), vec![77]);
    // A hut standing only on the far bank cannot be reached by an engineer on foot.
    view.huts = vec![(78, EAST_HUT)];
    assert!(ore_huts(&sim, &view, &profiles, &[(50, 40)]).is_empty());
    view.huts = vec![(77, WEST_HUT)];
    // Ore on its own bank, or none: nothing to open.
    assert!(ore_huts(&sim, &view, &profiles, &[(5, 40)]).is_empty());
    assert!(ore_huts(&sim, &view, &profiles, &[]).is_empty());
    let mends = Mends {
        ore: vec![77],
        way: vec![78],
        ..Mends::default()
    };
    assert_eq!((mends.rank(78), mends.rank(77), mends.rank(79)), (0, 1, 2));
}

/// An engineer mends first the bridge that joins its home to ore, not the
/// nearer one that opens nothing (`MendRoutes=`).
#[test]
fn an_engineer_mends_the_bridge_to_ore_before_a_nearer_one() {
    let rules = rules();
    let mut sim = rival_arena_with_size(&rules, 17, SIZE);
    sim.intern_rule_type_ids(&rules);
    let engineer = Own {
        type_id: sim.interner().get("ENGINEER").unwrap(),
        ..engineer_at(5, (10, 10))
    };
    let profiles = Profiles::new(sim.interner(), &rules);
    let view = huts_view(
        100,
        vec![engineer],
        vec![(77, (40, 40)), (78, (12, 12))],
    );
    let sent = |mends: &Mends| {
        let mut state = ArmyState::default();
        let mut orders = Orders::new(view.owner, 0, 100);
        let mut log = Vec::new();
        super::super::engineers(
            &sim,
            &rules,
            &profiles,
            &view,
            &BrainTuning {
                mend_bridges: true,
                ..keys(true)
            },
            &mut state,
            &mut orders,
            None,
            None,
            mends,
            &mut log,
        );
        state.hut_trips.get(&5).map(|trip| trip.hut)
    };
    assert_eq!(sent(&Mends::default()), Some(78), "the nearer hut, as before");
    let mends = Mends {
        ore: vec![77],
        ..Mends::default()
    };
    assert_eq!(sent(&mends), Some(77));
}

fn commands(groups: Vec<Vec<crate::sim::command::CommandEnvelope>>) -> Vec<Command> {
    groups
        .into_iter()
        .flatten()
        .map(|envelope| envelope.payload)
        .collect()
}

/// With the bridge down and its hut seen on its own bank, a big army goes on
/// building tanks (`RepairableReach=`); the stable profile stops, as on an
/// island map.
#[test]
fn a_cut_it_can_mend_keeps_its_war_factory_building_tanks() {
    let rules = rules();
    let (sim, owner, _) = arena(&rules, &[WEST_HUT], 8);
    let profiles = Profiles::new(sim.interner(), &rules);
    let tank = rules
        .type_array_index(crate::rules::object_type::ObjectCategory::Vehicle, "TANK")
        .unwrap();
    let plan = |on: bool| {
        let mut state = CommanderState::default();
        think(&sim, &rules, &profiles, &keys(on), owner, &mut state, Dice::new(1), true);
        (state.plan.unit.contains(&tank), state.army.land_reach)
    };
    assert_eq!(plan(false), (false, Some(false)), "the stable profile stops");
    assert_eq!(plan(true), (true, Some(false)), "the cut is still a cut");
}

/// With the way cut at a fallen bridge whose hut it has not seen, it trains
/// an engineer, and the engineer goes to look for the hut (`MendRoutes=`).
#[test]
fn an_engineer_goes_to_look_for_the_hut_of_a_bridge_on_the_way() {
    let rules = rules();
    let (mut sim, owner, _) = arena(&rules, &[], 0);
    let profiles = Profiles::new(sim.interner(), &rules);
    let engineer = rules
        .type_array_index(crate::rules::object_type::ObjectCategory::Infantry, "ENGINEER")
        .unwrap();
    let wants = |sim: &Simulation, on: bool| {
        let mut state = CommanderState::default();
        think(sim, &rules, &profiles, &keys(on), owner, &mut state, Dice::new(1), true);
        state.plan.infantry.contains(&engineer)
    };
    assert!(!wants(&sim, false));
    assert!(wants(&sim, true));
    let id = sim
        .spawn_object("ENGINEER", "Russians", 14, 21, 0, &rules)
        .unwrap();
    let mut state = CommanderState::default();
    let sent = commands(think(
        &sim, &rules, &profiles, &keys(true), owner, &mut state, Dice::new(1), true,
    ));
    let to = sent.iter().find_map(|command| match command {
        Command::Move {
            entity_id,
            target_rx,
            target_ry,
        } if *entity_id == id => Some((*target_rx, *target_ry)),
        _ => None,
    });
    let to = to.unwrap_or_else(|| panic!("the engineer moves: {id} {sent:?}"));
    assert!(
        distance_sq(to, (WEST_CAP, 21)) <= 5 * 5,
        "toward the bridge's west end: {to:?}"
    );
}

/// The same with a fallen high bridge, read from the map's bridge records:
/// it trains an engineer to look for the hut (`MendRoutes=`); a standing one
/// asks for none.
#[test]
fn a_fallen_high_bridge_on_the_way_wants_an_engineer_to_look_for_its_hut() {
    use crate::sim::bridge_state::{BridgeEndpointRecord, BridgeRecordKind, BridgeRuntimeState};

    let rules = rules();
    let (mut sim, owner, _) = arena(&rules, &[], 0);
    *sim.overlay_grid_mut_for_test() = None;
    let profiles = Profiles::new(sim.interner(), &rules);
    let engineer = rules
        .type_array_index(crate::rules::object_type::ObjectCategory::Infantry, "ENGINEER")
        .unwrap();
    let wants = |sim: &mut Simulation, active: bool, on: bool| {
        let mut bridges = BridgeRuntimeState::default();
        bridges.test_set_endpoint_records(vec![BridgeEndpointRecord {
            endpoint_a: (WEST_CAP, 21),
            endpoint_b: (EAST_CAP, 21),
            active,
            bridge_kind: BridgeRecordKind::High,
        }]);
        *sim.bridge_state_mut_for_test() = Some(bridges);
        let mut state = CommanderState::default();
        think(sim, &rules, &profiles, &keys(on), owner, &mut state, Dice::new(1), true);
        state.plan.infantry.contains(&engineer)
    };
    assert!(wants(&mut sim, false, true));
    assert!(!wants(&mut sim, false, false), "the stable profile waits for a hut");
    assert!(!wants(&mut sim, true, true), "a standing bridge: nothing to mend");
}

/// When the way opens (the bridge mended), the buildings its attacks could
/// not get at are tried again (`ReachRefresh=`), and the reach follows at
/// once. The stable profile keeps them and looks again in 900 frames.
#[test]
fn a_mended_bridge_takes_back_what_its_attacks_could_not_get_at() {
    let rules = rules();
    let (mut sim, owner, enemy) = arena(&rules, &[WEST_HUT], 1);
    let profiles = Profiles::new(sim.interner(), &rules);
    let run = |sim: &mut Simulation, on: bool| {
        let mut state = CommanderState::default();
        remembers(sim, &mut state, enemy);
        let mut memo = Memo::default();
        set_ground(sim, Split::River, false);
        think_with(sim, &rules, &profiles, &keys(on), owner, &mut state, Dice::new(1), true, &mut memo);
        state.army.stalled.push(enemy);
        state.army.unreachable.push(enemy);
        set_ground(sim, Split::River, true);
        think_with(sim, &rules, &profiles, &keys(on), owner, &mut state, Dice::new(1), true, &mut memo);
        (state.army.unreachable.is_empty(), state.army.land_reach, memo)
    };
    assert_eq!(
        run(&mut sim, true),
        (true, Some(true), Memo { zones: Some(true) })
    );
    assert_eq!(run(&mut sim, false), (false, Some(false), Memo::default()));
}

/// Nothing of the reach is saved: after a load the first think finds the
/// same cut and the same fix, takes the zones it sees as its memo without
/// taking anything back, and a later opening takes back as in a game played
/// on.
#[test]
fn after_a_load_the_reach_is_read_again_from_the_match() {
    use crate::sim::snapshot::GameSnapshot;

    crate::test_fixture::on_game_stack(|| {
        let rules = rules();
        let (sim, owner, enemy) = arena(&rules, &[WEST_HUT], 1);
        let profiles = Profiles::new(sim.interner(), &rules);
        let mut state = CommanderState::default();
        remembers(&sim, &mut state, enemy);
        let mut memo = Memo::default();
        let before = commands(think_with(
            &sim, &rules, &profiles, &keys(true), owner, &mut state, Dice::new(1), true, &mut memo,
        ));
        assert_eq!(memo.zones, Some(false));
        state.army.unreachable.push(enemy);
        let bytes = GameSnapshot::save_validated(&sim, 1, 2, "reach", 0);
        let mut loaded = GameSnapshot::load(&bytes)
            .unwrap()
            .restore_references_for_test()
            .unwrap();
        loaded.intern_rule_type_ids(&rules);
        loaded.resolve_type_handles(&rules);
        let profiles = Profiles::new(loaded.interner(), &rules);
        // The loaded game: the same think, no memo.
        let mut loaded_state = state.clone();
        let mut fresh = Memo::default();
        let mut continued_state = state.clone();
        let continued = commands(think_with(
            &sim, &rules, &profiles, &keys(true), owner, &mut continued_state, Dice::new(1), true,
            &mut memo,
        ));
        let after = commands(think_with(
            &loaded, &rules, &profiles, &keys(true), owner, &mut loaded_state, Dice::new(1), true,
            &mut fresh,
        ));
        assert_eq!(fresh, memo, "the memo is taken again from the zones");
        assert_eq!(after, continued, "a loaded game orders as one played on");
        assert_eq!(loaded_state.army.unreachable, vec![enemy], "nothing taken back yet");
        assert!(!before.is_empty());
        // The bridge mended after the load: taken back as in a game played on.
        set_ground(&mut loaded, Split::River, true);
        think_with(
            &loaded, &rules, &profiles, &keys(true), owner, &mut loaded_state, Dice::new(1), true,
            &mut fresh,
        );
        assert!(loaded_state.army.unreachable.is_empty());
        // When zones already connect (`zones == true`) and all known enemy
        // buildings are marked `unreachable` (`blocked == true`, setting
        // `land_reach = Some(false)`), saving and loading must keep
        // `unreachable` intact instead of falsely clearing it on the first think.
        let mut blocked_state = state.clone();
        blocked_state.army.land_reach = Some(false);
        blocked_state.army.unreachable = vec![enemy];
        let mut empty_memo = Memo::default();
        think_with(
            &loaded, &rules, &profiles, &keys(true), owner, &mut blocked_state, Dice::new(1),
            true, &mut empty_memo,
        );
        assert_eq!(
            blocked_state.army.unreachable,
            vec![enemy],
            "blocked state with connected zones must stay blocked across save/load"
        );
        // When `zones == true` and `!blocked` (e.g. a bridge mended before the
        // first think and an additional building is reachable), a stale
        // `unreachable` entry is cleared on the first think after load.
        let mut partial_state = state.clone();
        partial_state.army.land_reach = Some(false);
        partial_state.army.unreachable = vec![enemy + 999];
        let mut empty_memo = Memo::default();
        think_with(
            &loaded, &rules, &profiles, &keys(true), owner, &mut partial_state, Dice::new(1),
            true, &mut empty_memo,
        );
        assert!(partial_state.army.unreachable.is_empty());
    });
}

/// A high bridge spanning a passable canyon floor connects the two cliff
/// plateaus via its `BridgeEndpointRecord`, not the valley floor underneath.
#[test]
fn canyon_high_bridge_hut_resolves_plateau_banks_over_passable_valley() {
    use crate::sim::bridge_state::{BridgeEndpointRecord, BridgeRecordKind, BridgeRuntimeState};

    let rules = rules();
    let mut sim = rival_arena_with_size(&rules, 17, SIZE);
    let mut cells = Vec::with_capacity(usize::from(SIZE) * usize::from(SIZE));
    for y in 0..SIZE {
        for x in 0..SIZE {
            let mut cell = ResolvedTerrainCell::clear_for_test(x, y);
            cell.final_tile_index = 1000;
            cell.speed_costs.foot = cell.speed_costs.wheel;
            cell.base_speed_costs = cell.speed_costs;
            // Impassable cliffs at x=30 and x=35 separating West plateau (x<=29),
            // passable valley floor (31..=34), and East plateau (x>=36).
            if x == 30 || x == 35 {
                cell.zone_type = zone_class::WATER;
                cell.land_type = LandType::Rock.as_index();
                cell.ground_walk_blocked = true;
            }
            // Mark west bridge tile beside WEST_HUT (27, 18) with a wood high-bridge tile.
            if (x, y) == (29, 20) {
                cell.final_tile_index = 0;
            }
            cells.push(cell);
        }
    }
    let mut terrain = ResolvedTerrainGrid::from_cells(SIZE, SIZE, cells);
    terrain.test_set_high_bridge_set_starts(Some(100), Some(0));
    *sim.zone_grid_mut_for_test() = Some(zones(&terrain).into());
    *sim.resolved_terrain_mut_for_test() = Some(terrain);

    let mut bridges = BridgeRuntimeState::default();
    bridges.test_set_endpoint_records(vec![BridgeEndpointRecord {
        endpoint_a: (29, 20),
        endpoint_b: (36, 20),
        active: false,
        bridge_kind: BridgeRecordKind::High,
    }]);
    *sim.bridge_state_mut_for_test() = Some(bridges);

    let west = zone(&sim, HOME);
    let valley = zone(&sim, (32, 20));
    let east = zone(&sim, ENEMY);
    assert_ne!(west, valley);
    assert_ne!(east, valley);
    assert_ne!(west, east);

    let profiles = Profiles::new(sim.interner(), &rules);
    let state = ArmyState::default();
    let reaches = [home_reach(&sim)];
    let hut = (91, (28, 19));
    let land = eval_land_reach(
        &sim,
        &rules,
        &home_view(vec![hut]),
        &Memory::default(),
        &profiles,
        &state,
        &reaches,
        ENEMY,
        false,
    );
    let fix = land.fix().expect("canyon high-bridge hut opens west->east plateau");
    assert_eq!(fix.huts, vec![hut]);
    assert!(fix.unseen.is_empty());

    // A standing canyon high bridge must NOT fall back to GroundScan and report
    // a bogus cliff-to-valley broken crossing.
    let mut standing = BridgeRuntimeState::default();
    standing.test_set_endpoint_records(vec![BridgeEndpointRecord {
        endpoint_a: (29, 20),
        endpoint_b: (36, 20),
        active: true,
        bridge_kind: BridgeRecordKind::High,
    }]);
    *sim.bridge_state_mut_for_test() = Some(standing);
    assert!(bridge_by(&sim, hut.1).is_none());
}

/// Under Fog of War, an explored bridge repair hut remains in `view.huts` after
/// the scout moves away, staying symmetric with `looked_at`.
#[test]
fn fog_of_war_retains_explored_bridge_repair_hut() {
    let rules = rules();
    let (mut sim, owner, _) = arena(&rules, &[WEST_HUT], 0);
    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .fog_of_war = true;
    // Remove the lookout tank so WEST_HUT is outside live sight, while marking
    // WEST_HUT explored in memory.
    let lookout_ids: Vec<u64> = sim
        .entities()
        .iter_sorted()
        .filter(|(_, e)| e.owner() == owner && (e.position.rx(), e.position.ry()) == LOOKOUT)
        .map(|(id, _)| id)
        .collect();
    for id in lookout_ids {
        sim.despawn_entity_for_test(id);
    }
    let profiles = Profiles::new(sim.interner(), &rules);
    let mut memory = Memory::default();
    memory.explored_width = SIZE / crate::sim::commander_state::BLOCK + 1;
    memory.mark_explored(WEST_HUT, 10);
    let view =
        View::read_with_memory(&sim, &rules, &profiles, owner, false, false, Some(&memory))
            .unwrap();
    assert!(
        !view.sight.sees(WEST_HUT),
        "WEST_HUT is outside live sight under fog"
    );
    assert!(
        view.huts.iter().any(|&(_, cell)| cell == WEST_HUT),
        "explored static bridge repair hut must stay known under Fog of War"
    );
}

#[test]
fn overlay_grid_collapsed_ordinary_bridge_presence_skips_clean_maps() {
    let mut grid = crate::sim::overlay_grid::OverlayGrid::new(16, 16);
    assert!(!grid.has_collapsed_ordinary_bridge());
    grid.place_overlay(4, 4, 100, 0);
    assert!(grid.has_collapsed_ordinary_bridge());
    grid.place_overlay(4, 4, 102, 0);
    assert!(!grid.has_collapsed_ordinary_bridge());
    grid.place_overlay(5, 5, 232, 0);
    assert!(grid.has_collapsed_ordinary_bridge());
}

#[test]
fn bank_looked_at_requires_hut_near_neighborhood_before_cancelling_bridge_scout() {
    let rules = rules();
    let (mut sim, owner, _) = arena(&rules, &[], 0);
    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .fog_of_war = true;
    // Remove the lookout unit so nothing is in live sight; control exploration
    // strictly through Memory blocks.
    let lookout_ids: Vec<u64> = sim
        .entities()
        .iter_sorted()
        .filter(|(_, e)| e.owner() == owner && (e.position.rx(), e.position.ry()) == LOOKOUT)
        .map(|(id, _)| id)
        .collect();
    for id in lookout_ids {
        sim.despawn_entity_for_test(id);
    }
    let profiles = Profiles::new(sim.interner(), &rules);
    let state = ArmyState::default();
    let reaches = [home_reach(&sim)];

    // Find the west bank cell from an unexplored Memory first.
    let mut memory = Memory::default();
    memory.explored_width = SIZE / crate::sim::commander_state::BLOCK + 1;
    let view =
        View::read_with_memory(&sim, &rules, &profiles, owner, false, false, Some(&memory))
            .unwrap();
    let initial = eval_land_reach(
        &sim,
        &rules,
        &view,
        &memory,
        &profiles,
        &state,
        &reaches,
        ENEMY,
        false,
    );
    let bank = initial
        .fix()
        .expect("broken bridge needs hut scout")
        .unseen[0];

    // Exploring ONLY the single bank cell (as happens when an approaching
    // Engineer's Sight=4 touches `bank` while a hut 5-6 cells away is still in
    // an unseen block) must NOT cancel the bridge scout.
    memory.mark_explored(bank, 10);
    let view_partial =
        View::read_with_memory(&sim, &rules, &profiles, owner, false, false, Some(&memory))
            .unwrap();
    let partial = eval_land_reach(
        &sim,
        &rules,
        &view_partial,
        &memory,
        &profiles,
        &state,
        &reaches,
        ENEMY,
        false,
    );
    let partial_fix = partial
        .fix()
        .expect("partial bank exploration must keep bridge repairable/unseen");
    assert!(
        partial_fix.unseen.contains(&bank),
        "bank {bank:?} must remain in unseen until its HUT_NEAR neighborhood is explored"
    );
    let step = next_look_cell(&sim, &view_partial, &memory, bank);
    assert_ne!(
        step, bank,
        "once bank itself is seen, next_look_cell must advance to an unseen cell in HUT_NEAR"
    );

    // Once the entire HUT_NEAR neighborhood around `bank` is explored with no
    // hut found, the bridge is finally marked looked-at and dropped.
    for dy in -HUT_NEAR..=HUT_NEAR {
        for dx in -HUT_NEAR..=HUT_NEAR {
            if dx * dx + dy * dy <= HUT_NEAR * HUT_NEAR
                && let (Ok(nx), Ok(ny)) = (
                    u16::try_from(i32::from(bank.0) + dx),
                    u16::try_from(i32::from(bank.1) + dy),
                )
            {
                memory.mark_explored((nx, ny), 20);
            }
        }
    }
    let view_full =
        View::read_with_memory(&sim, &rules, &profiles, owner, false, false, Some(&memory))
            .unwrap();
    let full = eval_land_reach(
        &sim,
        &rules,
        &view_full,
        &memory,
        &profiles,
        &state,
        &reaches,
        ENEMY,
        false,
    );
    assert!(
        full.fix().is_none_or(|f| !f.unseen.contains(&bank)),
        "after full HUT_NEAR neighborhood is explored with no hut, bank must no longer be unseen"
    );
}
