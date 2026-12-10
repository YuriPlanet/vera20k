//! The object property `OnMap` (RFC 0001 0.4.3): a passenger in a transport
//! is off the map, the transport and a soldier standing beside it are on
//! it, and an `OnMap=1` clause leaves the passenger out of a `find`.

use super::SimExtModulesExt;
use super::tests::{gi_duel, install, mem_i32, prop, query_wat};
use super::{ModuleSource, house_ref};
use crate::sim::passenger::{BoardingArm, board_passenger};
use crate::sim::world::FrameEffects;
use vera20k_wasm_ext::Status;

#[test]
#[ignore = "slow; CI runs it"]
fn on_map_leaves_out_a_passenger() {
    let Some((mut scene, soldier, _)) = gi_duel() else {
        return;
    };
    let (transport, rider, americans) = {
        let crate::sim::runtime::SimRuntime {
            simulation: sim,
            resources,
        } = &mut scene.runtime;
        let rules = &resources.rules;
        let (x, y) = sim
            .entities()
            .get(soldier)
            .map(|e| (e.position.rx(), e.position.ry()))
            .expect("the soldier");
        let transport = sim
            .spawn_object("HTK", "Americans", x + 1, y + 1, 0, rules)
            .expect("a transport");
        let rider = sim
            .spawn_object("E1", "Americans", x - 1, y + 1, 0, rules)
            .expect("a rider");
        sim.resolve_type_handles(rules);
        assert!(board_passenger(
            sim,
            rules,
            rider,
            transport,
            BoardingArm::InfantryTransport,
            None,
            &mut FrameEffects::default()
        ));
        let americans = sim.interner().get("Americans").expect("Americans");
        let index = sim.houses().index_of(americans).expect("index");
        (transport, rider, house_ref(index))
    };
    let on_map = prop("OnMap");
    let runtime = &mut scene.runtime;
    let read: Vec<_> = [soldier, transport, rider]
        .iter()
        .map(|&id| {
            runtime
                .simulation
                .with_module_host(&runtime.resources.rules, ModuleSource::Map, |host| {
                    host.reader().read(id as i64, on_map)
                })
                .expect("a valid read")
        })
        .collect();
    assert_eq!(read, [(1, Status::Ok), (1, Status::Ok), (0, Status::Ok)]);
    // `has_kind` reports it, so a module can test for it.
    assert!(super::has_kind(
        &scene.runtime.resources.rules,
        vera20k_wasm_ext::TABLE_PROPERTY,
        on_map
    ));
    // Every American object, then those with `OnMap=1`: one fewer.
    let mut body = query_wat(1024, 0, None, americans, 0, &[]);
    body += &query_wat(1280, 0, None, americans, 0, &[("OnMap", 1)]);
    body += "(i32.store (i32.const 256) (call $find (i32.const 1024) (i32.const 64) (i32.const 4096) (i32.const 64) (i32.const 64)))\n\
             (i32.store (i32.const 260) (call $find (i32.const 1280) (i32.const 80) (i32.const 4608) (i32.const 64) (i32.const 80)))\n";
    let module = wat::parse_str(format!(
        r#"(module
  (import "vera:sim@1.0" "find" (func $find (param i32 i32 i32 i32 i32) (result i32)))
  (memory (export "memory") 1)
  (func (export "on_scenario_start")
    {body}))"#
    ))
    .expect("test module parses");
    install(&mut scene, ModuleSource::Map, &module);
    scene.tick();
    let log = scene.runtime.simulation.ext_modules_mut().take_log();
    assert_eq!(scene.sim().ext_modules().status()[0].1, None, "{log:?}");
    assert_eq!([mem_i32(&scene, 0, 256), mem_i32(&scene, 0, 260)], [0, 0]);
    let (all, placed) = (mem_i32(&scene, 0, 64), mem_i32(&scene, 0, 80));
    assert!(
        all >= 4,
        "the soldier, the transport, its rider and a plant"
    );
    assert_eq!(placed, all - 1, "the rider is left out");
}
