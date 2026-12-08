use super::super::ordinary::test_host::Host;
use super::*;
use serde_json::{Value, json};

impl OrdinaryDamageHost for Host {
    fn notify_span(&mut self, first: CellCoord, end: CellCoord) -> Result<(), ()> {
        self.trace
            .push(json!({"kind":"notify", "endpoints":[first, end]}));
        super::super::rim::visit_span_cells(first, end, |point| {
            let cell = self.lookup(point);
            self.coord(cell)
        });
        Ok(())
    }
}

#[test]
fn concrete_damage_matches_original_all_overlay_states_and_width_entries() {
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/bridge_ordinary_damage.json",
    ))
    .unwrap();
    compare_cases(&corpus, Family::High);
}

#[test]
fn wooden_damage_matches_original_all_overlay_states_width_entries_and_physical_sequence() {
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/shrapnel_damage/scalar_test_vectors.json",
    ))
    .unwrap();
    compare_cases(&corpus, Family::Low);
    for sequence in corpus["physical_sequences"].as_array().unwrap() {
        compare_sequence(
            &sequence["input"],
            sequence["steps"].as_array().unwrap(),
            Family::Low,
        );
    }
}

fn compare_cases(corpus: &Value, family: Family) {
    for case in corpus["cases"].as_array().unwrap() {
        compare_sequence(
            &case["input"],
            std::slice::from_ref(&case["result"]),
            family,
        );
    }
}

fn compare_sequence(input: &Value, results: &[Value], family: Family) {
    let coord = |row: &Value| {
        (
            row[0].as_i64().unwrap() as i16,
            row[1].as_i64().unwrap() as i16,
        )
    };
    let mut host = Host {
        cells: input["cells"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                (
                    coord(row),
                    row[5].as_i64().map_or(-1, |overlay| overlay as i32),
                )
            })
            .collect(),
        dummy: ((0, 0), -1),
        variant: 0,
        trace: vec![],
    };
    for (step, expected) in results.iter().enumerate() {
        host.trace.clear();
        let returned = damage(&mut host, coord(&input["start"]), family).unwrap();
        let final_cells: Vec<_> = input["cells"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                let (x, y) = coord(row);
                [i32::from(x), i32::from(y), host.cells[&(x, y)]]
            })
            .collect();
        assert_eq!(
            json!({"returned":u8::from(returned), "trace":host.trace, "final":final_cells,
            "dummy":[i32::from(host.dummy.0.0),i32::from(host.dummy.0.1),host.dummy.1]}),
            *expected,
            "{} step{step}",
            input["name"]
        );
    }
}

fn make_span_host(
    family: Family,
    ns: bool,
    length: i16,
    with_ramps: bool,
) -> (Host, i32, i32, i32) {
    let family_base = match family {
        Family::Low => 74,
        Family::High => 205,
    };
    let body = family_base + if ns { 0 } else { 9 };
    let ramp_a = family_base + if ns { 18 } else { 22 };
    let ramp_b = ramp_a + 2;
    let destroyed = family_base + if ns { 26 } else { 27 };
    let mut cells = std::collections::BTreeMap::new();
    for along in 0..length {
        let overlay = if with_ramps && along == 0 {
            ramp_a
        } else if with_ramps && along == length - 1 {
            ramp_b
        } else {
            body
        };
        for across in -1..=1i16 {
            let coord = if ns {
                (10 + along, 10 + across)
            } else {
                (10 + across, 10 + along)
            };
            cells.insert(coord, overlay);
        }
    }
    let host = Host {
        cells,
        dummy: ((0, 0), -1),
        variant: 0,
        trace: Vec::new(),
    };
    (host, ramp_a, ramp_b, destroyed)
}

#[test]
fn destroying_both_ends_of_ordinary_bridge_collapses_floating_middle_span() {
    for family in [Family::Low, Family::High] {
        for ns in [true, false] {
            let (mut host, ramp_a, ramp_b, destroyed) = make_span_host(family, ns, 10, true);
            let cell_at = |along: i16, across: i16| -> CellCoord {
                if ns {
                    (10 + along, 10 + across)
                } else {
                    (10 + across, 10 + along)
                }
            };

            // Destroy gap 1 at along=2 (two hits: damage then collapse).
            assert!(!damage(&mut host, cell_at(2, 0), family).unwrap());
            assert!(damage(&mut host, cell_at(2, 0), family).unwrap());
            // Single gap: middle cells along=3..=6 remain standing.
            for along in 3..=6 {
                assert_ne!(
                    host.cells[&cell_at(along, 0)],
                    destroyed,
                    "single gap must not collapse shore-connected span ({family:?}, ns={ns}, along={along})"
                );
            }

            // Now destroy gap 2 at along=6, detaching along=3..=5 from both banks.
            assert!(!damage(&mut host, cell_at(6, 0), family).unwrap());
            host.trace.clear();
            assert!(damage(&mut host, cell_at(6, 0), family).unwrap());

            // Both gaps AND the entire detached middle (along=2..=6, all 3 lanes) must be destroyed.
            for along in 2..=6 {
                for across in -1..=1i16 {
                    assert_eq!(
                        host.cells[&cell_at(along, across)],
                        destroyed,
                        "detached middle must collapse ({family:?}, ns={ns}, along={along}, across={across})"
                    );
                }
            }
            // Shore ramps and shore-attached segments (along=0..=1, along=7..=9) stay standing.
            assert_eq!(host.cells[&cell_at(0, 0)], ramp_a);
            assert_ne!(host.cells[&cell_at(1, 0)], destroyed);
            assert_ne!(host.cells[&cell_at(7, 0)], destroyed);
            assert_ne!(host.cells[&cell_at(8, 0)], destroyed);
            assert_eq!(host.cells[&cell_at(9, 0)], ramp_b);

            // Occupants on every detached middle cell (all 3 lanes) received collapse mode=1.
            for along in 3..=5 {
                for across in -1..=1i16 {
                    let c = cell_at(along, across);
                    assert!(
                        host.trace
                            .contains(&json!({"kind":"occupants","coord":c,"mode":1})),
                        "expected collapse occupant pass at {c:?} ({family:?}, ns={ns})"
                    );
                }
            }

            // Rebuild rectangle covers every collapsed cell along=3..=6 across all 3 lanes.
            let rebuild_cells = host
                .trace
                .iter()
                .rev()
                .find(|entry| entry["kind"] == "rebuild")
                .expect("zone rectangle rebuild")["cells"]
                .as_array()
                .unwrap();
            for along in 3..=6 {
                for across in -1..=1i16 {
                    let c = cell_at(along, across);
                    assert!(
                        rebuild_cells.contains(&json!([c.0, c.1])),
                        "rebuild rect must cover {c:?} ({family:?}, ns={ns})"
                    );
                }
            }
        }
    }
}

#[test]
fn rampless_bridge_collapses_middle_when_both_outer_ends_are_destroyed() {
    let (mut host, _, _, destroyed) = make_span_host(Family::Low, true, 6, false);
    // Destroy west end (along=0): east-connected body (1..=5) survives.
    assert!(!damage(&mut host, (10, 10), Family::Low).unwrap());
    assert!(damage(&mut host, (10, 10), Family::Low).unwrap());
    for x in 11..=15 {
        assert_ne!(host.cells[&(x, 10)], destroyed);
    }
    // Destroy east end (along=5): middle (1..=4) is now detached and collapses.
    assert!(!damage(&mut host, (15, 10), Family::Low).unwrap());
    assert!(damage(&mut host, (15, 10), Family::Low).unwrap());
    for x in 10..=15 {
        for y in 9..=11 {
            assert_eq!(host.cells[&(x, y)], destroyed, "({x},{y})");
        }
    }
}

struct StrictRetailHost(Host);

impl OrdinaryBridgeHost for StrictRetailHost {
    type Cell = <Host as OrdinaryBridgeHost>::Cell;
    type Error = <Host as OrdinaryBridgeHost>::Error;
    fn lookup(&mut self, point: CellCoord) -> Self::Cell {
        self.0.lookup(point)
    }
    fn coord(&self, cell: Self::Cell) -> CellCoord {
        self.0.coord(cell)
    }
    fn overlay(&self, cell: Self::Cell) -> i32 {
        self.0.overlay(cell)
    }
    fn write_overlay(&mut self, cell: Self::Cell, overlay: u8) {
        self.0.write_overlay(cell, overlay);
    }
    fn radar(&mut self, point: CellCoord) {
        self.0.radar(point);
    }
    fn redraw(&mut self, cell: Self::Cell) {
        self.0.redraw(cell);
    }
    fn recalc(&mut self, cell: Self::Cell) -> Result<(), Self::Error> {
        self.0.recalc(cell)
    }
    fn occupants(&mut self, cell: Self::Cell, mode: u8) -> Result<(), Self::Error> {
        self.0.occupants(cell, mode)
    }
    fn connectivity(&mut self) -> Result<(), Self::Error> {
        self.0.connectivity()
    }
    fn rebuild_rectangle(&mut self, rect: super::super::ramp_repair::Rect) -> Result<(), Self::Error> {
        self.0.rebuild_rectangle(rect)
    }
}

impl OrdinaryDamageHost for StrictRetailHost {
    fn collapse_detached_spans(&self) -> bool {
        false
    }
    fn notify_span(&mut self, first: CellCoord, end: CellCoord) -> Result<(), ()> {
        self.0.notify_span(first, end)
    }
}

#[test]
fn disabling_detached_bridge_collapse_keeps_retail_floating_middle() {
    let (host, _, _, destroyed) = make_span_host(Family::Low, true, 10, true);
    let mut strict = StrictRetailHost(host);
    // Destroy both ends along=2 and along=6.
    assert!(!damage(&mut strict, (12, 10), Family::Low).unwrap());
    assert!(damage(&mut strict, (12, 10), Family::Low).unwrap());
    assert!(!damage(&mut strict, (16, 10), Family::Low).unwrap());
    assert!(damage(&mut strict, (16, 10), Family::Low).unwrap());
    // Retail gamemd leaves the 3-cell floating middle (along=3..=5) standing.
    for x in 13..=15 {
        assert_ne!(
            strict.0.cells[&(x, 10)],
            destroyed,
            "strict retail mode must keep floating middle cell ({x},10) standing"
        );
    }
}
