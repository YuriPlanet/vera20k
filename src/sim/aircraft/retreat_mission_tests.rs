//! Replays `tools/spatial_oracle/aircraft_idle_retreat.json`'s
//! `mission_retreat` rows: the original `0x00415A50` per NavCom, `Edge=`,
//! waypoint edge and picked cell.

use super::*;
use crate::sim::superweapon::chronosphere_tests::world_with;
use crate::sim::world::edge_cell::find_aircraft_edge_cell;
use serde_json::{Value, json};

fn rows() -> Vec<Value> {
    let oracle: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/aircraft_idle_retreat.json",
    ))
    .expect("aircraft_idle_retreat.json");
    oracle["mission_retreat"].as_array().unwrap().clone()
}

fn edge_index(edge: Edge) -> u8 {
    match edge {
        Edge::North => 0,
        Edge::East => 1,
        Edge::South => 2,
        Edge::West => 3,
    }
}

/// Logs PickCellOnEdge and the destination as the oracle's hooks do;
/// the pick answers the row's cell (its words as the map stores them).
struct Recorder {
    pick: (u16, u16),
    calls: Vec<Value>,
}

impl RetreatHost for Recorder {
    fn edge_cell(
        &mut self,
        edge: Edge,
        mode: AircraftEdgeMode,
        reference: Option<(i16, i16)>,
    ) -> Option<(u16, u16)> {
        assert_eq!(mode, AircraftEdgeMode::Owner);
        assert_eq!(reference, None);
        self.calls.push(json!([
            "pick_cell_on_edge",
            edge_index(edge),
            "empty_cell",
            "empty_cell",
            4,
            1,
            0
        ]));
        Some(self.pick)
    }

    fn assign_destination(&mut self, cell: Option<(u16, u16)>) {
        let cell = cell.map(|(x, y)| json!(["cell", x as i16, y as i16]));
        if let Some(cell) = &cell {
            self.calls.push(json!(["map_cell", [cell[1], cell[2]]]));
        }
        self.calls.push(json!(["assign_destination", cell, 1]));
    }
}

#[test]
fn closest_retreat_mode_reaches_the_edge_picker_with_a_reference() {
    struct PickArgs {
        edge: Option<Edge>,
        mode: Option<AircraftEdgeMode>,
        reference: Option<(i16, i16)>,
        destination: Option<Option<(u16, u16)>>,
    }

    impl RetreatHost for PickArgs {
        fn edge_cell(
            &mut self,
            edge: Edge,
            mode: AircraftEdgeMode,
            reference: Option<(i16, i16)>,
        ) -> Option<(u16, u16)> {
            self.edge = Some(edge);
            self.mode = Some(mode);
            self.reference = reference;
            Some((7, 9))
        }

        fn assign_destination(&mut self, cell: Option<(u16, u16)>) {
            self.destination = Some(cell);
        }
    }

    let mut host = PickArgs {
        edge: None,
        mode: None,
        reference: None,
        destination: None,
    };
    assert_eq!(
        retreat_visit(
            RetreatNavCom::None,
            3,
            2,
            AircraftEdgeMode::Closest,
            Some((33, 44)),
            &mut host,
        ),
        RETREAT_FRAMES
    );
    assert_eq!(host.edge, Some(Edge::West));
    assert_eq!(host.mode, Some(AircraftEdgeMode::Closest));
    assert_eq!(host.reference, Some((33, 44)));
    assert_eq!(host.destination, Some(Some((7, 9))));
}

/// The production `retreat` path, not just `retreat_visit`: an aircraft type
/// with `RetreatToEdge=closest` must receive the edge cell picked around its
/// current cell and place it as the NavCom.
#[test]
fn production_retreat_uses_the_type_edge_mode_and_the_aircraft_cell() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
        return;
    };
    let (mut rules, mut sim, americans) = world_with(rules, 64, &[]);
    sim.set_playfield_bounds_for_test(Some(PlayfieldBounds::from_raw_local_size(
        32,
        32,
        [2, 4, 28, 22],
    )));
    sim.set_playfield_size_height_for_test(Some(32));
    rules.set_phobos_for_test(true);
    rules
        .object_mut_for_test("PDPLANE")
        .expect("PDPLANE type")
        .retreat_to_edge = Some(AircraftEdgeMode::Closest);
    let plane = sim
        .spawn_object("PDPLANE", "Americans", 40, 40, 0, &rules)
        .expect("spawned plane");
    sim.substrate
        .entities
        .get_mut(plane)
        .unwrap()
        .navigation
        .set_nav_com_for_test(None);
    let bounds = sim.playfield_bounds();
    let house = sim.houses.get(&americans).expect("Americans house");
    let edge = Edge::authored_or_waypoint(house.authored_edge(), house.waypoint_edge());
    let mut expected_rng = sim.scenario_rng.clone();
    let expected = find_aircraft_edge_cell(
        bounds,
        sim.map.resolved_terrain.as_ref(),
        edge,
        AircraftEdgeMode::Closest,
        Some((40, 40)),
        &mut expected_rng,
    )
    .expect("edge cell");
    let _ = retreat(
        bounds,
        &sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &mut sim.scenario_rng,
        &sim.houses,
        &rules,
        &sim.interner,
        &sim.map,
        plane,
    );
    sim.apply_call_follow_ups_for_test(&rules);
    assert_eq!(
        sim.substrate
            .entities
            .get(plane)
            .unwrap()
            .navigation
            .nav_com(),
        Some(NavTargetRef::cell(expected.0, expected.1)),
        "the production retreat must use the Closest edge cell as its destination"
    );
}

/// Every row: the call log and the returned delay. GetCell (`vt+0x1BC`)
/// is the NavCom's classification, which the oracle logs as `get_cell`.
#[test]
fn mission_retreat_matches_the_original() {
    let rows = rows();
    assert_eq!(rows.len(), 51);
    for row in &rows {
        let input = &row["input"];
        let name = input["name"].as_str().unwrap();
        let nav_com = match &input["nav"] {
            Value::Null => RetreatNavCom::None,
            Value::String(kind) if kind == "own" => RetreatNavCom::OwnCell,
            nav if *nav == input["own"] => RetreatNavCom::OwnCell,
            _ => RetreatNavCom::Elsewhere,
        };
        let pick = input["pick"].as_array().unwrap();
        let word = |n: usize| pick[n].as_i64().unwrap() as i16 as u16;
        let mut host = Recorder {
            pick: (word(0), word(1)),
            calls: Vec::new(),
        };
        let delay = retreat_visit(
            nav_com,
            input["house_edge"].as_i64().unwrap() as i32,
            input["waypoint_edge"].as_i64().unwrap() as u8,
            AircraftEdgeMode::Owner,
            None,
            &mut host,
        );
        let expected: Vec<Value> = row["calls"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|call| call[0] != "get_cell")
            .cloned()
            .collect();
        assert_eq!(host.calls, expected, "{name}: calls");
        assert_eq!(i64::from(delay), row["ret"].as_i64().unwrap(), "{name}");
        // GetCell is read exactly when a NavCom is set.
        let reads_cell = row["calls"][0][0] == "get_cell";
        assert_eq!(reads_cell, nav_com != RetreatNavCom::None, "{name}");
    }
}
