//! Production decisions that require a specific building in a large base.

use super::*;
use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
use crate::sim::mission::MissionType;
use crate::sim::world::intern_rule_type_ids;
use vera20k_wasm_ext::{Clause, Op, property_id};

#[test]
fn owned_building_queries_only_examine_the_requested_airfields() {
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[BuildingTypes]\n0=GAPOWR\n1=GAAIRC\n2=AMRADR\n\
         [GAPOWR]\nStrength=100\nFoundation=1x1\n\
         [GAAIRC]\nStrength=100\nFoundation=1x1\n\
         [AMRADR]\nStrength=100\nFoundation=1x1\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 42);
    intern_rule_type_ids(sim.interner_mut_for_test(), &rules);
    sim.resolve_type_handles(&rules);
    for i in 0..400 {
        sim.spawn_object("GAPOWR", "Americans", 4 + i % 20, 4 + i / 20, 0, &rules)
            .unwrap();
    }
    sim.spawn_object("GAAIRC", "Russians", 24, 24, 0, &rules)
        .unwrap();
    let hq = sim
        .spawn_object("AMRADR", "Americans", 25, 25, 0, &rules)
        .unwrap() as i64;
    let owner = house_ref(
        sim.houses()
            .index_of(sim.interner().get("Americans").unwrap())
            .unwrap(),
    );
    sim.with_module_host(&rules, ModuleSource::Mod, |host| {
        // Extended's Treasury checks both HQs in one synchronous decision.
        // Even a one-candidate budget should reach the last building.
        let mut find = |name: &str, after| {
            let query = Query {
                scope: SCOPE_OBJECTS,
                area: Area::Map,
                type_ref: type_ref(NAME_TECHNO_TYPE, rules.type_handle(name).unwrap().0),
                owner,
                viewpoint: 0,
                after,
                clauses: [
                    ("OnMap", Op::Eq, 1),
                    ("Health", Op::Gt, 0),
                    ("UnderConstruction", Op::Eq, 0),
                    ("Mission", Op::Ne, MissionType::Selling as i64),
                ]
                .map(|(prop, op, value)| Clause {
                    subject: ClauseSubject::Property(property_id(prop).unwrap()),
                    op,
                    value,
                })
                .to_vec(),
                max_scan: 1,
            };
            let (page, status) = host.find(&query, 1).unwrap();
            assert_eq!(status, Status::Ok);
            assert_eq!(page.resume, None);
            (page.scanned, page.found)
        };
        assert_eq!(find("GAAIRC", 0), (0, vec![]));
        assert_eq!(find("AMRADR", 0), (1, vec![(hq, hq)]));
        assert_eq!(find("AMRADR", hq + 1), (0, vec![]));
    });
}
