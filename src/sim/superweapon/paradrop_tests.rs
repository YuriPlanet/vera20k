//! The paradrops (`paradrop`, `aircraft::paradrop_mission`,
//! `aircraft::drop_payload`): their native comparisons against
//! `tools/superweapon_oracle.json` (`paradrop_launch`, `send_paradrop_planes`,
//! `paradrop_missions`, `drop_payload`, `spawn_parachuted`; `--check`
//! regenerates them), and drops on retail rules through production frames.

use super::{ParaDropKind, Payload, board_passengers, launch, retarget, send_planes};
use crate::map::playfield::PlayfieldBounds;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::rules::ini_parser::IniFile;
use crate::rules::object_type::AircraftEdgeMode;
use crate::rules::ruleset::RuleSet;
use crate::sim::aircraft::drop_payload::{OBSERVED, Observed, drop_payload};
use crate::sim::combat::TargetKind;
use crate::sim::intern::InternedId;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::fresh_oracle_seam::{self, FreshCallRecord};
use crate::sim::superweapon::chronosphere_tests::charge_super;
use crate::sim::superweapon::spy_plane_tests::{
    edge, events, expected_pick, flag, install_campaign_edge, int, oracle, rows, world,
};
use crate::sim::world::edge_cell::{Edge, find_aircraft_edge_cell};
use crate::sim::world::{PlacementEvidence, SimSoundEvent, Simulation};
use crate::util::fixed_math::SimFixed;
use serde_json::{Value, json};

const PARADROP: &str = "ParaDropSpecial";
const AMER_PARADROP: &str = "AmericanParaDropSpecial";
/// The oracle's target cell (`PD_TARGET_CELL`).
const TARGET: (u16, u16) = (40, 40);
/// The fixture theater's WaterSet base (`PD_WATER_SET`).
const WATER_SET: i32 = 50;
/// The oracle's fixture InfantryTypes by index.
const INFANTRY: [&str; 3] = ["E1", "E2", "INIT"];
/// What the oracle's Launch finds reading a count list past its end
/// (`PD_PAST_THE_VECTOR`).
const PAST_THE_VECTOR: i32 = 0x5EED;
const FLY: &str = "{4A582746-9839-11D1-B709-00A024DDAFD1}";

/// Retail's single list entries (`PD_RETAIL_LISTS`).
fn retail_lists() -> Value {
    json!({"amer": [[0], [8]], "ally": [[0], [6]], "sov": [[1], [9]], "yuri": [[2], [6]]})
}

/// The `[General]` keys of an oracle row's `lists`: each side's types by
/// fixture index and its counts. An empty list is left unauthored.
fn list_keys(lists: &Value) -> String {
    let mut keys = String::new();
    for (side, prefix) in [
        ("amer", "Amer"),
        ("ally", "Ally"),
        ("sov", "Sov"),
        ("yuri", "Yuri"),
    ] {
        let entries = |at: usize| lists[side][at].as_array().unwrap().iter().map(int);
        let types: Vec<&str> = entries(0)
            .map(|index| INFANTRY[usize::try_from(index).unwrap()])
            .collect();
        let nums: Vec<String> = entries(1).map(|num| num.to_string()).collect();
        if !types.is_empty() {
            keys += &format!("{prefix}ParaDropInf={}\n", types.join(","));
        }
        if !nums.is_empty() {
            keys += &format!("{prefix}ParaDropNum={}\n", nums.join(","));
        }
    }
    keys
}

/// Whether a list names an InfantryType whose ArrayIndex (`+0xDF8`) is -1,
/// which Launch skips (e.g. `0x006CD405`). No type has one: its constructor
/// records its slot in the type array (`0x0052387E`), -1 only when that
/// array cannot grow (`0x00523816..0x0052385C`).
fn names_unallocated_type(lists: &Value) -> bool {
    ["amer", "ally", "sov", "yuri"].iter().any(|side| {
        lists[side][0]
            .as_array()
            .unwrap()
            .iter()
            .any(|index| int(index) < 0)
    })
}

/// A replay's rules: PDPLANE as retail authors it (unless `plane` is false),
/// E1, E2 and INIT, both paradrop Supers, the `[General]` list keys and
/// `ParadropRadius=radius`.
fn rules_text(lists: &str, plane: bool, radius: i32) -> String {
    let aircraft = if plane { "0=PDPLANE\n" } else { "" };
    format!(
        "[General]\n{lists}FlightLevel=1500\nParadropRadius={radius}\n\
         [InfantryTypes]\n0=E1\n1=E2\n2=INIT\n[VehicleTypes]\n[AircraftTypes]\n{aircraft}\
         [BuildingTypes]\n[SuperWeaponTypes]\n0={PARADROP}\n1={AMER_PARADROP}\n\
         [{PARADROP}]\nType=ParaDrop\n[{AMER_PARADROP}]\nType=AmerParaDrop\n\
         [E1]\nStrength=125\n[E2]\nStrength=125\n[INIT]\nStrength=125\n\
         [PDPLANE]\nStrength=400\nSpeed=15\nROT=2\nAmmo=100\nLandable=no\nSelectable=no\n\
         Spawned=yes\nSight=0\nLocomotor={FLY}\n",
    )
}

fn rules(lists: &str, plane: bool, radius: i32) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(&rules_text(lists, plane, radius))).unwrap()
}

fn retail_list_rules(radius: i32) -> RuleSet {
    rules(&list_keys(&retail_lists()), true, radius)
}

/// `rules` on [`world`]'s map with its theater's WaterSet at [`WATER_SET`],
/// so the test grid's tile 0 is land.
fn paradrop_world(rules: RuleSet) -> (RuleSet, Simulation, InternedId) {
    let (rules, mut sim, americans) = world(rules);
    sim.map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .set_projectile_water_set_base(WATER_SET);
    (rules, sim, americans)
}

/// Gives `cell` the WaterSet base's tile plus `offset`.
fn set_tile(sim: &mut Simulation, cell: (u16, u16), offset: i32) {
    sim.map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(cell.0, cell.1)
        .unwrap()
        .final_tile_index = WATER_SET + offset;
}

/// The paradrop planes, oldest first.
fn planes(sim: &Simulation) -> Vec<u64> {
    let mut planes: Vec<u64> = sim
        .substrate
        .entities
        .values_with_status()
        .filter(|(entity, status)| {
            sim.interner.resolve(entity.type_ref()) == "PDPLANE" && !status.is_dying()
        })
        .map(|(entity, _)| entity.stable_id())
        .collect();
    planes.sort_unstable();
    planes
}

/// The cell `send_planes` picks after its one constructor draw, for the
/// requested mode. `PDPLANE`'s constructor spends one Scenario word before
/// the edge pick (`send_paradrop_planes_matches_native`).
fn expected_reinforcement_edge_cell(
    sim: &Simulation,
    owner: InternedId,
    mode: AircraftEdgeMode,
    target: (u16, u16),
) -> (u16, u16) {
    let mut rng = sim.scenario_rng.clone();
    rng.next_u32();
    let house = sim.houses.get(&owner).expect("owner house");
    let edge = Edge::authored_or_waypoint(house.authored_edge(), house.waypoint_edge());
    find_aircraft_edge_cell(
        sim.playfield_bounds(),
        sim.map.resolved_terrain.as_ref(),
        edge,
        mode,
        Some((target.0 as i16, target.1 as i16)),
        &mut rng,
    )
    .expect("edge cell")
}

/// The plane's passengers, head first.
fn cargo(sim: &Simulation, plane: u64) -> Vec<u64> {
    sim.substrate
        .entities
        .get(plane)
        .unwrap()
        .passenger_role()
        .cargo()
        .map_or_else(Vec::new, |cargo| cargo.passengers().to_vec())
}

/// A PDPLANE as SendParadropPlanes builds one (mission-only before its
/// Unlimbo) over `at`'s centre, 1500 leptons up, with `passengers` E1
/// aboard.
fn plane_at(sim: &mut Simulation, rules: &RuleSet, at: (u16, u16), passengers: u32) -> u64 {
    let id = sim
        .with_object_placement_scope(|sim| {
            sim.construct_object_limbo_at_height(
                "PDPLANE",
                "Americans",
                0,
                0,
                0,
                0,
                rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
        })
        .unwrap();
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .seldom
        .mission_only
        .mark();
    sim.with_object_placement_scope(|sim| {
        sim.reveal_constructed_object_at_height(
            id,
            at.0,
            at.1,
            0,
            0,
            PlacementEvidence::MarkSucceeded,
            rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
    })
    .unwrap();
    board_passengers(
        sim,
        rules,
        id,
        "Americans",
        crate::rules::object_type::ObjectCategory::Infantry,
        "E1",
        passengers,
        &mut Default::default(),
    );
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .position
        .set_exact_z_leptons_for_test(Some(1500));
    id
}

/// A playfield holding none of the drop rows' cells: only cells whose
/// `x - y` is below -12 (`MapClass::IsCoordInPlayfield @ 0x005785F0`).
const NO_DROP_PLAYFIELD: PlayfieldBounds =
    PlayfieldBounds::from_normalized_local_size(32, 2, 4, 8, 8);

/// Runs `drop` with the passenger's Can_Enter_Cell answering `can_enter`,
/// returning what Drop_Payload called and the Can_Enter_Cell calls.
fn observe(can_enter: u8, drop: impl FnOnce()) -> (Vec<Observed>, Vec<FreshCallRecord>) {
    fresh_oracle_seam::install(vec![can_enter], Vec::new());
    OBSERVED.with(|log| *log.borrow_mut() = Some(Vec::new()));
    drop();
    let observed = OBSERVED.with(|log| log.borrow_mut().take()).unwrap();
    let (records, _) = fresh_oracle_seam::finish();
    (observed, records)
}

/// Launch cases 5 and 6: a charged Super with a known PDPLANE and a real
/// cell sends one plane per entry of its lists (case 6 the American ones,
/// case 5 those of the house's side: 0 Allied, 2 Yuri, any other Soviet),
/// each with mission 26, the cell and the entry's infantry and count. The
/// Allied, Yuri and American lists send nothing unless both have as many
/// entries; the Soviet one walks its infantry and reads past its counts.
/// The player's tail clears the selected Super and drops a queued
/// `EVA_ReinforcementsReady` after every charged launch; VERA reports each
/// launch and the app does both (`super_selection`, `sound_dispatch`).
#[test]
fn launch_cases_five_and_six_match_native() {
    let oracle = oracle();
    let rows = rows(&oracle, "paradrop_launch");
    assert!(rows.len() > 40);
    let mut replayed = 0;
    for row in rows {
        let sends: Vec<&Value> = events(row, "send").collect();
        let charged = flag(row, "charged");
        if charged {
            assert_eq!(
                events(row, "find_aircraft_type").next(),
                Some(&json!(["find_aircraft_type", "PDPLANE"])),
                "{row}"
            );
            assert_eq!(
                events(row, "map_cell").next(),
                Some(&json!(["map_cell", [40, 40]])),
                "{row}"
            );
            let player = flag(row, "player");
            let eva: Vec<&Value> = events(row, "vox_find").collect();
            let expected = json!(["vox_find", "EVA_ReinforcementsReady"]);
            assert_eq!(eva, vec![&expected; usize::from(player)], "{row}");
            let selected = if player { -1 } else { 9 };
            assert_eq!(int(&row["selected_super"]), selected, "{row}");
        } else {
            // ClickFire admits only a charged Super; the cases check again.
            assert_eq!(row["events"], json!([]), "{row}");
        }
        for send in &sends {
            // One PDPLANE (index 3), mission 26, no destination.
            assert_eq!(
                send.as_array().unwrap()[1..4],
                [json!(3), json!(1), json!(26)],
                "{row}"
            );
            assert_eq!(send[5], 0, "{row}");
        }
        if names_unallocated_type(&row["lists"]) {
            continue;
        }
        let target = &row["cells"][0];
        assert_eq!(target[0], json!([40, 40]));
        // MapClass::operator[] answers the shared dummy off the map; VERA's
        // lookup never answers NULL.
        let (cell, tile) = match &target[1] {
            Value::String(_) => ((200, 200), None),
            tile => (TARGET, Some(int(tile))),
        };
        if tile.is_some_and(|tile| (0..14).contains(&tile)) {
            // A WaterSet target: `a_water_target_moves_as_native_does`.
            assert!(events(row, "nearby").next().is_some(), "{row}");
            continue;
        }
        assert!(events(row, "nearby").next().is_none(), "{row}");
        let (kind, name) = match int(&row["kind"]) {
            5 => (ParaDropKind::Generic, PARADROP),
            6 => (ParaDropKind::American, AMER_PARADROP),
            other => panic!("Type={other}"),
        };
        let plane_known = int(&row["plane_index"]) != -1;
        let (rules, mut sim, americans) =
            paradrop_world(rules(&list_keys(&row["lists"]), plane_known, 1024));
        if let Some(tile) = tile {
            set_tile(&mut sim, TARGET, tile);
        }
        sim.houses
            .get_mut(&americans)
            .unwrap()
            .set_side_index_for_test(int(&row["side"]) as i32);
        let sw_type = if charged {
            charge_super(&mut sim, americans, name)
        } else {
            sim.interner.intern(name)
        };

        assert_eq!(
            stock_launch(&mut sim, &rules, americans, cell, kind, sw_type),
            charged,
            "{row}"
        );

        let reports = sim
            .sound_events
            .iter()
            .filter(|event| matches!(event, SimSoundEvent::SuperWeaponLaunched { .. }))
            .count();
        assert_eq!(reports, usize::from(charged), "{row}");
        let planes = planes(&sim);
        assert_eq!(planes.len(), sends.len(), "{row}");
        for (&plane, send) in planes.iter().zip(&sends) {
            let sent_to = TargetKind::Cell(int(&send[4][0]) as u16, int(&send[4][1]) as u16);
            assert_eq!(
                sim.substrate.entities.attack_target_of(plane),
                Some(sent_to),
                "{row}"
            );
            // The counts RESIDUAL in `paradrop`'s module doc: a count read
            // past the list or a negative one sends the plane empty.
            let num = int(&send[7]);
            let expected = if num == PAST_THE_VECTOR {
                0
            } else {
                num.max(0)
            };
            let aboard = cargo(&sim, plane);
            assert_eq!(aboard.len(), expected as usize, "{row}");
            let infantry = INFANTRY[usize::try_from(int(&send[6])).unwrap()];
            for &passenger in &aboard {
                let passenger = sim.substrate.entities.get(passenger).unwrap();
                assert_eq!(sim.interner.resolve(passenger.type_ref()), infantry);
                assert_eq!(passenger.owner(), americans);
            }
        }
        replayed += 1;
    }
    assert!(replayed > 25, "{replayed}");
}

/// A WaterSet target (`0x00485060`) moves to Find_Nearby_Passable_Cell's
/// answer (Foot, no zone, Normal, no alt, 1x1, no overlay, height or
/// burrowing test, bridges allowed, no target cell), unless that is the
/// empty cell, the dummy or WaterSet again ([`retarget`]). The oracle stubs
/// the search, so its answers replay into `retarget` on a map whose tiles
/// the row names; the search is the shared port (`find_nearby_cell`).
#[test]
fn a_water_target_moves_as_native_does() {
    let oracle = oracle();
    let mut replayed = 0;
    for row in rows(&oracle, "paradrop_launch") {
        let Some(nearby) = events(row, "nearby").next() else {
            continue;
        };
        assert_eq!(
            nearby,
            &json!([
                "nearby",
                [40, 40],
                [0, -1, 0, 0, 1, 1, 0, 0, 0, 1],
                [0, 0],
                0,
                0
            ]),
            "{row}"
        );
        let [send] = events(row, "send").collect::<Vec<_>>()[..] else {
            panic!("one plane: {row}");
        };
        let found = (int(&row["nearby"][0]) as u16, int(&row["nearby"][1]) as u16);
        let (_, mut sim, _) = paradrop_world(retail_list_rules(1024));
        let mut answer = found;
        for cell in row["cells"].as_array().unwrap() {
            let at = (int(&cell[0][0]) as u16, int(&cell[0][1]) as u16);
            match &cell[1] {
                // A NULL or dummy answer: VERA's is the dummy, off the map.
                Value::String(_) => {
                    assert_eq!(at, found);
                    answer = (200, 200);
                }
                tile => set_tile(&mut sim, at, int(tile)),
            }
        }
        let terrain = sim.map.resolved_terrain.as_ref().unwrap();
        let cells = NativeCellQuery::canonical(terrain);
        assert!(terrain.native_cell_is_water_set_tile(cells.lookup((40, 40))));

        let moved = retarget(&cells, TARGET, Some(answer));

        assert_eq!(json!([moved.0, moved.1]), send[4], "{row}");
        replayed += 1;
    }
    assert!(replayed > 10, "{replayed}");
}

/// The production path of a WaterSet click (Rust integration, not a native
/// comparison: the search order is the shared Find_Nearby_Passable_Cell
/// port's own evidence). (40, 40) is water no Foot can enter, among land, so
/// Launch case 5 sends the plane to a land cell beside it.
#[test]
fn a_water_click_sends_the_plane_to_land_beside_it() {
    let (rules, mut sim, americans) = paradrop_world(retail_list_rules(1024));
    set_tile(&mut sim, TARGET, 3);
    let cell = sim
        .map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(TARGET.0, TARGET.1)
        .unwrap();
    // Water: Foot's speed there is 0.
    cell.land_type = 2;
    cell.speed_costs.foot = Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO);
    cell.base_speed_costs.foot = Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO);
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    let sw_type = charge_super(&mut sim, americans, PARADROP);

    assert!(stock_launch(
        &mut sim,
        &rules,
        americans,
        TARGET,
        ParaDropKind::Generic,
        sw_type
    ));

    let [plane] = planes(&sim)[..] else {
        panic!("one plane");
    };
    let target = sim.substrate.entities.attack_target_of(plane);
    let Some(TargetKind::Cell(x, y)) = target else {
        panic!("a cell target: {target:?}");
    };
    assert_ne!((x, y), TARGET);
    assert!(
        x.abs_diff(TARGET.0) <= 1 && y.abs_diff(TARGET.1) <= 1,
        "{x},{y}"
    );
}

/// SendParadropPlanes with case 5's arguments: the plane is constructed in
/// the ScenarioInit bracket and is mission-only at its edge pick (the
/// house's own edge, `GetEdge`); it queues mission 26, targets the cell,
/// Unlimbos at the picked cell's centre facing North in the bracket again,
/// takes its passengers (each at the cargo's head, so the last built drops
/// first) and starts its mission.
#[test]
fn send_planes_applies_the_closest_spawn_edge() {
    let (mut rules, mut sim, americans) = paradrop_world(retail_list_rules(1024));
    let (mut stock_rules, mut stock_sim, stock_americans) = paradrop_world(retail_list_rules(1024));
    rules.set_phobos_for_test(true);
    stock_rules.set_phobos_for_test(true);
    let plane_type = rules
        .object_list
        .iter_mut()
        .find(|object| object.id.eq_ignore_ascii_case("PDPLANE"))
        .expect("PDPLANE");
    plane_type.spawn_from_edge = Some(AircraftEdgeMode::Closest);
    // Stock would leave from the house edge; closest must ignore it and pick
    // the side nearest the target at (5, 5).
    install_campaign_edge(&mut sim, americans, 1);
    install_campaign_edge(&mut stock_sim, stock_americans, 1);
    let expected =
        expected_reinforcement_edge_cell(&sim, americans, AircraftEdgeMode::Closest, (5, 5));
    assert!(send_planes(
        &mut sim,
        &rules,
        americans,
        "PDPLANE",
        MissionType::ParadropApproach,
        (5, 5),
        Payload::Infantry("E1", 1),
        &mut crate::sim::world::FrameEffects::default(),
    ));
    assert!(send_planes(
        &mut stock_sim,
        &stock_rules,
        stock_americans,
        "PDPLANE",
        MissionType::ParadropApproach,
        (5, 5),
        Payload::Infantry("E1", 1),
        &mut crate::sim::world::FrameEffects::default(),
    ));
    let featured = sim
        .substrate
        .entities
        .get(planes(&sim)[0])
        .map(|entity| (entity.position.rx(), entity.position.ry()));
    let stock = stock_sim
        .substrate
        .entities
        .get(planes(&stock_sim)[0])
        .map(|entity| (entity.position.rx(), entity.position.ry()));
    assert_eq!(
        featured,
        Some(expected),
        "closest must place the plane on its exact scattered closest-side cell"
    );
    assert_ne!(
        featured, stock,
        "closest must choose a different edge from the house's east edge"
    );
}

#[test]
fn send_planes_applies_a_random_spawn_edge() {
    let (mut rules, mut sim, americans) = paradrop_world(retail_list_rules(1024));
    let (mut stock_rules, mut stock_sim, stock_americans) = paradrop_world(retail_list_rules(1024));
    rules.set_phobos_for_test(true);
    stock_rules.set_phobos_for_test(true);
    let plane_type = rules
        .object_list
        .iter_mut()
        .find(|object| object.id.eq_ignore_ascii_case("PDPLANE"))
        .expect("PDPLANE");
    plane_type.spawn_from_edge = Some(AircraftEdgeMode::Random);
    install_campaign_edge(&mut sim, americans, 1);
    install_campaign_edge(&mut stock_sim, stock_americans, 1);
    let expected =
        expected_reinforcement_edge_cell(&sim, americans, AircraftEdgeMode::Random, (40, 40));
    assert!(send_planes(
        &mut sim,
        &rules,
        americans,
        "PDPLANE",
        MissionType::ParadropApproach,
        (40, 40),
        Payload::Infantry("E1", 1),
        &mut crate::sim::world::FrameEffects::default(),
    ));
    assert!(send_planes(
        &mut stock_sim,
        &stock_rules,
        stock_americans,
        "PDPLANE",
        MissionType::ParadropApproach,
        (40, 40),
        Payload::Infantry("E1", 1),
        &mut crate::sim::world::FrameEffects::default(),
    ));
    let featured = sim
        .substrate
        .entities
        .get(planes(&sim)[0])
        .map(|entity| (entity.position.rx(), entity.position.ry()));
    let stock = stock_sim
        .substrate
        .entities
        .get(planes(&stock_sim)[0])
        .map(|entity| (entity.position.rx(), entity.position.ry()));
    assert_eq!(
        featured,
        Some(expected),
        "random must place the plane on the exact picked random-side cell"
    );
    assert_ne!(
        featured, stock,
        "random must consume the side-index draw before the stock scan"
    );
}

#[test]
fn send_paradrop_planes_matches_native() {
    let oracle = oracle();
    let rows = rows(&oracle, "send_paradrop_planes");
    let mut replayed = 0;
    let mut authored_replayed = 0;
    for row in rows {
        let calls: Vec<&Value> = row["events"].as_array().unwrap().iter().collect();
        assert_eq!(calls[0][0], "create");
        assert_eq!(calls[0][1], 1, "{row}");
        if calls[0][2] == false {
            // No plane, so nothing else runs. CreateObject answers NULL only
            // past the object limits, which VERA does not model.
            assert_eq!(calls.len(), 1, "{row}");
            continue;
        }
        let pick = calls[1];
        assert_eq!(pick[0], "pick_cell_on_edge");
        assert_eq!(
            pick.as_array().unwrap()[2..],
            [
                json!("0xb04c38"),
                json!("0xb04c38"),
                json!(4),
                json!(1),
                json!(0),
                json!(1)
            ],
            "{row}"
        );
        assert_eq!(calls[2], &json!(["queue", 26, 0]), "{row}");
        assert_eq!(calls[3], &json!(["target", "target"]), "{row}");
        let centre = |axis: usize| int(&row["pick"][axis]) * 256 + 128;
        assert_eq!(
            calls[4],
            &json!(["unlimbo", [centre(0), centre(1), 0], 0, 1]),
            "{row}"
        );
        let built = events(row, "create_infantry").count();
        if int(&row["returned"]) != 1 {
            // A refused Unlimbo deletes the plane, as `send_planes`
            // discards it; aircraft Unlimbo refuses nothing VERA can stage.
            assert_eq!(calls[5], &json!(["delete", 1]), "{row}");
            continue;
        }
        if int(&row["what_am_i"]) != 2 || int(&row["inf_index"]) == -1 {
            // PDPLANE is an AircraftType, and no InfantryType's ArrayIndex
            // is -1 (`names_unallocated_type`): the passengers always board.
            assert_eq!(built, 0, "{row}");
            continue;
        }
        if events(row, "create_infantry").any(|call| call[2] == false) {
            // An infantry's CreateObject answers NULL only past the limits.
            continue;
        }
        let house_edge = int(&row["edge"]);
        let (rules, mut sim, americans) = paradrop_world(retail_list_rules(1024));
        if (0..=3).contains(&house_edge) {
            super::super::spy_plane_tests::install_campaign_edge(&mut sim, americans, house_edge);
            authored_replayed += 1;
        }
        let waypoint_edge = u8::try_from(int(&row["waypoint_edge"])).unwrap_or(u8::MAX);
        sim.houses
            .get_mut(&americans)
            .unwrap()
            .set_waypoint_edge_for_test(waypoint_edge);
        let own = edge(pick);
        if !(0..=3).contains(&house_edge) {
            assert_eq!(own, Edge::own_edge(waypoint_edge), "{row}");
        }
        // The plane's constructor draws one word before the pick.
        let expected = expected_pick(&sim, own, 1);
        // A NULL InfantryType slot builds nothing; so does a name VERA has
        // no type for.
        let infantry = if flag(row, "inf_type") {
            "E1"
        } else {
            "NOSUCH"
        };
        let num = u32::try_from(int(&row["num"])).unwrap();

        assert!(send_planes(
            &mut sim,
            &rules,
            americans,
            "PDPLANE",
            MissionType::ParadropApproach,
            TARGET,
            Payload::Infantry(infantry, num),
            &mut crate::sim::world::FrameEffects::default(),
        ));

        let [plane] = planes(&sim)[..] else {
            panic!("one plane: {row}");
        };
        let (entity, hot) = sim.substrate.entities.get_with_hot(plane).unwrap();
        assert!(entity.is_mission_only());
        assert_eq!(
            hot.mission().current(),
            MissionId::from_known(MissionType::ParadropApproach)
        );
        assert_eq!(hot.mission().queued(), MissionId::NONE);
        assert_eq!(
            sim.substrate.entities.attack_target_of(plane),
            Some(TargetKind::Cell(TARGET.0, TARGET.1))
        );
        assert_eq!(entity.navigation.nav_com(), None);
        assert_eq!(
            (entity.position.rx(), entity.position.ry()),
            expected,
            "{row}"
        );
        assert_eq!(
            (entity.position.sub_x(), entity.position.sub_y()),
            (SimFixed::from_num(128), SimFixed::from_num(128))
        );
        assert_eq!(
            sim.substrate
                .entities
                .body_facing_current(plane, sim.session.binary_frame())
                .unwrap(),
            0
        );
        let mut infantry: Vec<u64> = sim
            .substrate
            .entities
            .values()
            .filter(|entity| entity.category().is_infantry())
            .map(|entity| entity.stable_id())
            .collect();
        infantry.sort_unstable();
        infantry.reverse();
        assert_eq!(cargo(&sim, plane), infantry, "{row}");
        assert_eq!(infantry.len(), int(&row["cargo"][0]) as usize, "{row}");
        for &passenger in &infantry {
            let (passenger, status) = sim.substrate.entities.get_with_status(passenger).unwrap();
            assert!(status.in_limbo());
            assert_eq!(
                passenger.passenger_role().inside_transport_id(),
                Some(plane)
            );
        }
        replayed += 1;
    }
    assert!(replayed > 8, "{replayed}");
    assert_eq!(authored_replayed, 1);
}

/// SpawnParachuted: ObjectClass::Paradrop places the passenger, then Guard
/// for a house controlled by a human (`HouseClass::IsControlledByHuman`:
/// human, or PlayerControl outside a multiplayer game mode), else Hunt, and
/// a forced Paradrop action; a refused Paradrop does neither.
#[test]
fn spawn_parachuted_matches_native() {
    let oracle = oracle();
    let rows = rows(&oracle, "spawn_parachuted");
    assert!(rows.len() > 10);
    for row in rows {
        let (rules, mut sim, americans) = paradrop_world(retail_list_rules(1024));
        let plane = plane_at(&mut sim, &rules, TARGET, 1);
        let [passenger] = cargo(&sim, plane)[..] else {
            panic!("one passenger");
        };
        let house = sim.houses.get_mut(&americans).unwrap();
        house.set_is_human_for_test(flag(row, "human"));
        house.set_player_control_for_test(flag(row, "player_control"));
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(
                int(&row["game_mode"]) != 0,
            ),
        );
        if !flag(row, "paradropped") {
            sim.set_playfield_bounds_for_test(Some(NO_DROP_PLAYFIELD));
        }

        let (observed, _) = observe(0, || {
            drop_payload(
                &mut sim,
                plane,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
        });

        let spawned = observed
            .iter()
            .position(|call| matches!(call, Observed::SpawnParachuted(..)))
            .expect("SpawnParachuted ran");
        let after: Vec<Observed> = observed[spawned + 1..]
            .iter()
            .filter(|call| matches!(call, Observed::Queue(..) | Observed::DoAction(..)))
            .cloned()
            .collect();
        let expected: Vec<Observed> = row["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|call| match call[0].as_str().unwrap() {
                "paradrop" => None,
                "queue" => {
                    assert_eq!(call[2], 0);
                    Some(Observed::Queue(
                        passenger,
                        MissionId::from_raw(int(&call[1])),
                    ))
                }
                "do_action" => {
                    // The random-frame argument is 0, as VERA's Do_Action.
                    assert_eq!(call[3], 0);
                    Some(Observed::DoAction(passenger, int(&call[1]), call[2] == 1))
                }
                other => panic!("{other}"),
            })
            .collect();
        assert_eq!(after, expected, "{row}");
        if let Some(Observed::Queue(_, mission)) = expected.first() {
            let entity_mission = sim.substrate.entities.mission(passenger).unwrap();
            assert_eq!(entity_mission.queued(), *mission, "{row}");
        }
    }
}

/// Launch case 5 or 6 ([`launch`]) for `owner`'s Super `sw_type` at `cell`,
/// as the Super's launch makes it: the planes it leaves fly right after.
fn stock_launch(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    cell: (u16, u16),
    kind: ParaDropKind,
    sw_type: InternedId,
) -> bool {
    let charged = launch(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &sim.terrain_objects,
        &mut sim.sound_events,
        &sim.houses,
        &sim.map,
        &sim.super_weapons,
        sim.session.binary_frame(),
        rules,
        owner,
        cell.0,
        cell.1,
        kind,
        sw_type,
    );
    sim.apply_call_follow_ups_for_test(rules);
    charged
}

/// SW_ParaDrop::Activate (Ares.dll 10073CD0) for `owner`'s Super `sw_type`
/// at [`TARGET`], as the Super's launch makes it: the planes it leaves fly
/// right after.
fn ares_launch(
    rules: &RuleSet,
    sim: &mut Simulation,
    owner: InternedId,
    sw_type: InternedId,
) -> bool {
    let name = sim.interner.resolve(sw_type).to_owned();
    let activated = super::ares_launch(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &sim.interner,
        &sim.terrain_objects,
        &sim.houses,
        &sim.map,
        &sim.super_weapons,
        sim.session.binary_frame(),
        rules,
        owner,
        sw_type,
        rules.super_weapon(&name).unwrap(),
        TARGET,
    );
    sim.apply_call_follow_ups_for_test(rules);
    activated
}

/// Ares 3.0 `[Country] ParaDrop.Types/Num=` for the acting house's country.
/// `GetParadropContent @ 0x1001BC20` prefers it over the side's lists, and
/// SendPDPlane (100741A0) sends nothing for types without counts. The
/// country's side is the house's: the Super's list for it counts as many
/// planes as its Side's (10073F70).
fn ares_country_paradrop_rules(country: &str) -> RuleSet {
    let text = format!(
        "{}
[Sides]
GDI=x
Nod=x
ThirdSide=x
Fourth=x
         [Fourth]
ParaDrop.Types=E2
ParaDrop.Num=2
ParaDrop.Aircraft=PDPLANE
         [Countries]
0=Greece
[Greece]
Side=Fourth
{}
",
        rules_text(
            "AllyParaDropInf=E1
AllyParaDropNum=6
",
            true,
            1024
        ),
        country
    );
    let processed = crate::rules::native_processing::RulesLayerStack::new(IniFile::from_str(&text))
        .process()
        .expect("country paradrop rules process");
    RuleSet::from_processed_rules(&processed).expect("country paradrop projection")
}

fn ares_country_paradrop_world(country: &str) -> (RuleSet, Simulation, InternedId) {
    let (rules, mut sim, owner) = paradrop_world(ares_country_paradrop_rules(country));
    let country = sim.interner.intern("Greece");
    let house = sim.houses.get_mut(&owner).unwrap();
    house.set_side_index_for_test(3);
    house.set_country_for_test(Some(country));
    (rules, sim, owner)
}

/// The recorded clients' Phobos does not touch paradrops: their planes enter
/// facing away from their edge, at it and at `FlightLevel=`, also with keys
/// that a newer Phobos obeys and turns them to the target by.
#[test]
fn a_recorded_ares_paradrop_enters_as_without_phobos() {
    use crate::rules::{cncnet_client::CncnetClient, recording_rules::RecordingRules};
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let plane = |phobos: bool, client: Option<CncnetClient>| {
        let (mut rules, mut sim, owner) = ares_country_paradrop_world("");
        rules.set_phobos_for_test(phobos);
        rules.set_recording_for_test(client.map(RecordingRules::new));
        let ty = rules.object_mut_for_test("PDPLANE").expect("PDPLANE");
        ty.spawn_distance_from_target = Some(512);
        ty.spawn_height = Some(300);
        // The west edge, so that neither north nor the target is the answer.
        install_campaign_edge(&mut sim, owner, 3);
        let sw_type = charge_super(&mut sim, owner, PARADROP);
        assert!(ares_launch(&rules, &mut sim, owner, sw_type));
        let id = planes(&sim)[0];
        let entities = &sim.substrate.entities;
        let facing = entities.body_facing(id).unwrap();
        let (entity, status) = entities.get_with_status(id).unwrap();
        (
            facing.current(sim.session.binary_frame()) >> 8,
            facing.destination() >> 8,
            (entity.position.rx(), entity.position.ry()),
            crate::sim::movement::air_movement::current_fly_height(
                entity,
                status.on_bridge(),
                sim.map.resolved_terrain.as_ref(),
            ),
        )
    };
    let without = plane(false, None);
    assert_eq!((without.0, without.1), (0x40, 0x40));
    assert_ne!(plane(true, None), without);
    for client in [CncnetClient::V9_5_3, CncnetClient::V9_5_4] {
        assert_eq!(plane(true, Some(client)), without, "{client:?}");
    }
}

#[test]
fn ares_country_types_without_counts_send_nothing() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (rules, mut sim, owner) = ares_country_paradrop_world(
        "ParaDrop.Types=E1
",
    );
    let sw_type = charge_super(&mut sim, owner, PARADROP);
    assert!(
        ares_launch(&rules, &mut sim, owner, sw_type),
        "the launch is still consumed"
    );
    assert!(
        planes(&sim).is_empty(),
        "no side fallback after a false resolver"
    );
}

/// A passenger count past VERA's own bound boards only the bound: the loop
/// that constructs them stops there instead of running a mod's huge count.
#[test]
fn a_huge_passenger_count_boards_only_the_bound() {
    let limit = super::PARADROP_PASSENGER_LIMIT;
    let (rules, mut sim, _) = paradrop_world(retail_list_rules(1024));
    let plane = plane_at(&mut sim, &rules, TARGET, limit + 1);
    assert_eq!(cargo(&sim, plane).len(), limit as usize);
}

/// Rules with the Phobos delay keys: `global` goes into `[General]`, `plane`
/// into `[PDPLANE]`; the paradrop lists stay retail's.
fn delay_rules(global: &str, plane: &str) -> RuleSet {
    let text = format!(
        "[General]\n{}FlightLevel=1500\nParadropRadius=1024\n{global}\
         [InfantryTypes]\n0=E1\n[VehicleTypes]\n[AircraftTypes]\n0=PDPLANE\n\
         [BuildingTypes]\n[SuperWeaponTypes]\n\
         [E1]\nStrength=125\n\
         [PDPLANE]\nStrength=400\nSpeed=15\nROT=2\nAmmo=100\nLandable=no\nSelectable=no\n\
         Spawned=yes\nSight=0\nLocomotor={FLY}\n{plane}",
        list_keys(&retail_lists()),
    );
    let processed = crate::rules::native_processing::RulesLayerStack::new(IniFile::from_str(&text))
        .process()
        .expect("delay rules process");
    RuleSet::from_processed_rules(&processed).expect("delay rules projection")
}

/// The plane over `at` with `passengers`, aimed at `at` and standing on the
/// Overfly visit its timer has already reached. `at` must sit inside the
/// fixture's isometric playfield; `(25, 25)` is its centre, local `(14, 14)`.
fn overfly_plane(sim: &mut Simulation, rules: &RuleSet, at: (u16, u16), passengers: u32) -> u64 {
    let plane = plane_at(sim, rules, at, passengers);
    sim.assign_target_represented(
        plane,
        Some(TargetKind::Cell(at.0, at.1)),
        rules,
        &mut Default::default(),
    )
    .unwrap();
    plane
}

/// The Overfly visit's return, as the mission timer it restarts holds it.
fn dispatch_overfly(sim: &mut Simulation, plane: u64, rules: &RuleSet) -> i32 {
    sim.substrate_mut_for_test()
        .mission_assign_exact(
            plane,
            MissionId::from_known(MissionType::ParadropOverfly),
            0,
        )
        .unwrap();
    crate::sim::test_hooks::dispatch_mission_for_test(
        sim,
        plane,
        rules,
        &mut crate::sim::world::ObjectAiCtx::default(),
    );
    sim.substrate
        .entities
        .mission(plane)
        .unwrap()
        .dispatch_timer()
        .delay()
}

/// A drop visit answers the type's `ParadropDelay=` while a passenger
/// remains, then the global `ParadropEndDelay=` after the one that empties
/// the cargo, and `INT32_MAX` when that end delay is negative.
#[test]
fn a_drop_visit_answers_the_configured_delays() {
    let (rules, mut sim, _) = paradrop_world(delay_rules(
        "ParadropDelay=9\nParadropEndDelay=13\n",
        "ParadropDelay=7\n",
    ));
    let plane = overfly_plane(&mut sim, &rules, (25, 25), 3);
    assert!(rules.phobos(), "the delay keys turn Phobos on");
    for (index, expected) in [7, 7, 13].into_iter().enumerate() {
        assert_eq!(dispatch_overfly(&mut sim, plane, &rules), expected);
        assert_eq!(cargo(&sim, plane).len(), 2 - index, "one unit per drop");
    }

    let (rules, mut sim, _) = paradrop_world(delay_rules("ParadropEndDelay=-1\n", ""));
    let plane = overfly_plane(&mut sim, &rules, (25, 25), 1);
    assert_eq!(dispatch_overfly(&mut sim, plane, &rules), i32::MAX);
    let (_, plane_state) = sim.substrate.entities.get_with_hot(plane).unwrap();
    assert!(cargo(&sim, plane).is_empty());
    assert_eq!(
        plane_state.mission().current(),
        MissionId::from_known(MissionType::ParadropOverfly),
        "no give-up visit runs behind the standing timer"
    );
    assert!(
        plane_state.attack_target().target().is_some(),
        "the Target the plane flew at is kept"
    );
}

/// A negative end delay flies the plane straight off the map: past the
/// playfield it is removed although `0x0041B890` still refuses its
/// paradrop mission. A non-negative one, or Phobos off, keeps it.
#[test]
fn a_negative_end_delay_flies_the_empty_plane_off_the_map() {
    for (global, plane, removed, expected) in [
        ("ParadropEndDelay=-1\n", "", true, i32::MAX),
        ("", "ParadropEndDelay=-1\n", true, i32::MAX),
        ("ParadropEndDelay=0\n", "", false, 0),
        ("", "", false, 5),
        // The AircraftType's own value wins over a negative global.
        ("ParadropEndDelay=-1\n", "ParadropEndDelay=3\n", false, 3),
    ] {
        let (rules, mut sim, _) = paradrop_world(delay_rules(global, plane));
        let plane = overfly_plane(&mut sim, &rules, (25, 25), 1);
        assert_eq!(dispatch_overfly(&mut sim, plane, &rules), expected);
        // One cell outside the playfield, still inside the map's Size diamond.
        let plane_state = sim.substrate.entities.get_mut(plane).unwrap();
        plane_state.position.set_rx_for_test(0);
        plane_state.position.set_ry_for_test(0);
        assert_eq!(
            sim.remove_aircraft_off_map_for_test(plane, &rules),
            removed,
            "{global:?} {plane:?}"
        );
    }

    // A plane that still carries a passenger stays even with a negative end
    // delay: Phobos' condition asks for an empty cargo.
    let (rules, mut sim, _) = paradrop_world(delay_rules("ParadropEndDelay=-1\n", ""));
    let plane = overfly_plane(&mut sim, &rules, (25, 25), 2);
    assert_eq!(
        dispatch_overfly(&mut sim, plane, &rules),
        rules.general.paradrop_delay,
        "a remaining passenger still answers the drop delay"
    );
    let plane_state = sim.substrate.entities.get_mut(plane).unwrap();
    plane_state.position.set_rx_for_test(0);
    plane_state.position.set_ry_for_test(0);
    assert!(!sim.remove_aircraft_off_map_for_test(plane, &rules));
}

/// VERA `DropshipDelivery=Paradrop`: on the battle's first frame each
/// player's loadout flies in on a paradrop plane to the player's start, once.
#[test]
fn a_dropship_loadout_paradrops_at_the_start_on_the_battles_first_frame() {
    use crate::rules::object_type::ObjectCategory;
    use crate::sim::dropship_loadout::LoadoutType;

    let text = rules_text(
        "DropshipDelivery=paradrop\nDropshipStartCountdown=0\n",
        true,
        1024,
    )
    .replace(
        "[E1]\n",
        "[Countries]\n0=Americans\n[E1]\nOwner=Americans\n",
    )
    .replace("[E2]\n", "[E2]\nOwner=Americans\n");
    let (rules, mut sim, americans) =
        paradrop_world(RuleSet::from_ini(&IniFile::from_str(&text)).unwrap());
    let basic = crate::map::basic::parse_basic_section(&IniFile::from_str(
        "[Basic]\nStartingDropships=2\nAllowableUnits=E1,E2\n",
    ));
    sim.read_map_dropship_loadouts(&basic, &rules);
    sim.houses
        .get_mut(&americans)
        .unwrap()
        .set_base_center_for_test(Some(TARGET));
    sim.session.set_tick_for_test(0);
    sim.begin_dropship_phase();
    assert!(sim.dropship_phase_active());
    let deliver = |sim: &mut Simulation| {
        sim.deliver_dropship_loadouts(&rules, None, &mut Default::default());
        planes(sim).len()
    };
    assert_eq!(deliver(&mut sim), 0, "the players still choose");
    let unit = |id: &str| LoadoutType {
        category: ObjectCategory::Infantry,
        id: id.to_owned(),
    };
    let picks = [unit("E1"), unit("E2"), unit("E1")];
    assert_eq!(sim.commit_dropship_loadout(americans, &picks, &rules), 3);
    sim.step_dropship_phase(&rules);
    assert!(!sim.dropship_phase_active());
    assert_eq!(deliver(&mut sim), 0, "the phase's last frame is not over");
    sim.session.set_tick_for_test(1);
    assert_eq!(
        deliver(&mut sim),
        1,
        "one plane for the one filled dropship"
    );
    let plane = planes(&sim)[0];
    assert_eq!(cargo(&sim, plane).len(), 3);
    let owner = sim.substrate.entities.get(plane).unwrap().owner();
    assert_eq!(owner, americans);
    assert!(
        sim.session
            .dropship_loadouts()
            .loadout(americans, 0)
            .is_empty()
    );
    assert_eq!(deliver(&mut sim), 1, "a loadout arrives once");
}

/// One Overfly visit past `ParadropRadius=` of [`TARGET`] by a plane with
/// `passes` left and two passengers, every cell `taken` answers for holding an
/// infantryman, in a world `prepare` changed: the plane's Target afterwards. The plane always turns back.
fn target_after_a_pass(
    fix: bool,
    passes: i8,
    prepare: impl FnOnce(&mut Simulation),
    taken: impl Fn(u16, u16) -> bool,
) -> (u16, u16) {
    let mut rules = retail_list_rules(1024);
    rules.general.fix_original_bugs = fix;
    let (rules, mut sim, americans) = paradrop_world(rules);
    for x in 0..64 {
        for y in 0..64 {
            if taken(x, y) {
                sim.substrate
                    .raw_cell_occupation
                    .mark_ground_infantry_for_test(x, y, 0x04, americans);
            }
        }
    }
    prepare(&mut sim);
    let plane = plane_at(&mut sim, &rules, (40, 46), 2);
    sim.assign_target_represented(
        plane,
        Some(TargetKind::Cell(TARGET.0, TARGET.1)),
        &rules,
        &mut Default::default(),
    )
    .unwrap();
    sim.substrate
        .entities
        .get_mut(plane)
        .unwrap()
        .mission_leaf
        .set_paradrop_passes_for_test(passes);
    let draws = sim.scenario_rng.logical_state();
    dispatch_overfly(&mut sim, plane, &rules);
    assert_eq!(
        sim.scenario_rng.logical_state(),
        draws,
        "the search draws no random number"
    );
    assert_eq!(cargo(&sim, plane).len(), 2);
    let entities = &sim.substrate.entities;
    assert_eq!(
        entities.mission(plane).unwrap().queued(),
        MissionId::from_known(MissionType::ParadropApproach)
    );
    let Some(TargetKind::Cell(x, y)) = entities.attack_target_of(plane) else {
        panic!("the plane keeps a cell to fly at");
    };
    if fix && (x, y) != TARGET {
        assert_eq!(
            entities.get(plane).unwrap().navigation.nav_com(),
            Some(crate::sim::components::NavTargetRef::cell(x, y)),
            "Approach flies at the new Target"
        );
    }
    (x, y)
}

/// Fix Original Gameplay Bugs: after a pass that dropped no one, the plane
/// aims beside the crowd; the original aims at the clicked cell every time.
#[test]
fn a_pass_without_a_drop_aims_the_next_beside_the_crowd() {
    let away = |x: u16, y: u16| x.abs_diff(TARGET.0).max(y.abs_diff(TARGET.1));
    let crowd = |x, y| away(x, y) <= 6;
    assert_eq!(target_after_a_pass(false, 4, |_| (), crowd), TARGET);
    // The nearest three by three block clear of a crowd six cells deep.
    let (x, y) = target_after_a_pass(true, 4, |_| (), crowd);
    assert_eq!(away(x, y), 8, "({x}, {y})");
    // A drop this pass restored all five: the clicked cell still has room.
    assert_eq!(target_after_a_pass(true, 5, |_| (), crowd), TARGET);
    // No block is clear, but one cell is.
    assert_eq!(
        target_after_a_pass(true, 4, |_| (), |x, y| (x, y) != (45, 40)),
        (45, 40)
    );
    assert_eq!(target_after_a_pass(true, 4, |_| (), |_, _| true), TARGET);
}

/// Paradrop refuses a bridge cell and one outside the playfield, so neither is
/// the middle of the block the plane aims at: an open cell beside it is.
#[test]
fn a_crowded_plane_aims_neither_at_a_bridge_nor_off_the_playfield() {
    let block = |(x, y): (u16, u16)| move |cx: u16, cy: u16| cx.abs_diff(x).max(cy.abs_diff(y)) > 1;
    let middle = (48, 34);
    assert_eq!(target_after_a_pass(true, 4, |_| (), block(middle)), middle);
    let bridge = |sim: &mut Simulation| {
        let terrain = sim.map.resolved_terrain.as_mut().unwrap();
        let cell = terrain.cell_mut_for_test(middle.0, middle.1).unwrap();
        cell.bridge_facts.raw_flags = crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
        cell.has_bridge_deck = true;
        cell.bridge_deck_level = 4;
    };
    let beside = target_after_a_pass(true, 4, bridge, block(middle));
    assert_ne!(beside, middle);
    assert!(!block(middle)(beside.0, beside.1), "{beside:?}");

    let (_, sim, _) = paradrop_world(retail_list_rules(1024));
    let inside = |cell: u16| {
        let at = i32::from(cell) * 256 + 128;
        crate::sim::cell_rect::cell_is_in_playfield_leptons(
            (at, at, 0),
            sim.playfield_bounds(),
            sim.map.resolved_terrain.as_ref(),
        )
    };
    let last = (TARGET.0..63)
        .take_while(|&cell| inside(cell))
        .last()
        .unwrap();
    let outside = (last + 1, last + 1);
    let aimed = target_after_a_pass(true, 4, |_| (), block(outside));
    assert_ne!(aimed, outside);
    assert!(!block(outside)(aimed.0, aimed.1), "{aimed:?}");
}

/// With no ground connected to the target open, any other will do.
#[test]
fn a_crowded_plane_takes_unconnected_ground_when_no_other_is_open() {
    let no_zones = |sim: &mut Simulation| sim.map.zone_grid = None;
    let single = |x, y| (x, y) != (45, 40);
    assert_eq!(target_after_a_pass(true, 4, no_zones, single), (45, 40));
}
