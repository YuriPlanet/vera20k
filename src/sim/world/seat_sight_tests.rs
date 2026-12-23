//! A Wasm module seat's map (RFC 0001 6i "Seat sight") changes nothing but
//! the fog and what a Gap Generator keeps for that map. Each test builds
//! the same world twice, once with the computer house `Russians` a seat,
//! and compares them.
use super::*;
use crate::sim::world::FrameEffects;
use crate::sim::world::gap_generator::building_operational_state;

/// [`super::reveal_to_all_tests::world_on`] under the retail Battle rules
/// (the human current house `Americans`, the computer houses `Russians`
/// and `Confederation`), with only the Size64x64 diamond real, as a map
/// load leaves it, and with `Russians` a seat whose map is admitted when
/// `seat`.
fn world(seat: bool) -> Option<(RuleSet, Simulation, InternedId)> {
    let rules = crate::rules::retail_ini_fixture::retail_battle_rules()?.rules;
    let (rules, mut sim, _) = super::reveal_to_all_tests::world_on(rules);
    let terrain = sim.map.resolved_terrain.as_mut().unwrap();
    let diamond: Vec<_> = terrain
        .native_cell_iterator(64)
        .map(|cell| (cell.rx, cell.ry))
        .collect();
    terrain.test_set_native_allocated_cells(&diamond);
    let russians = sim.interner.get("Russians").unwrap();
    if seat {
        let index = sim.houses.index_of(russians).unwrap();
        assert_eq!(sim.houses.seat_module_houses([index]), [russians]);
        sim.admit_module_seat_sight(russians, &rules);
        assert!(computer_seat_map(&sim.session, &sim.houses, russians));
    }
    Some((rules, sim, russians))
}

/// Every state hash owner but the fog's.
fn beyond_the_fog(sim: &Simulation) -> Vec<(&'static str, u64)> {
    sim.state_hash_owners()
        .into_iter()
        .filter(|(name, _)| *name != "fog_alliances")
        .collect()
}

/// Off the diamond a walk's lookups stamp the shared Dummy cell
/// (`NativeCellQuery::lookup`). A seat's walks of its map (its reactor's
/// sight as it unlimbos, the sight border, the 120-frame edge pass, the
/// whole map from a Spy Satellite) stamp a private copy of it
/// ([`seat_map_walk`]): with an American tank's target holding the Dummy,
/// so its coordinate is state, both worlds keep one Dummy and one state
/// beyond the fog after each step.
#[test]
fn a_seat_map_walk_leaves_a_held_dummy_cell_alone() {
    let Some(mut worlds) = [true, false]
        .map(world)
        .into_iter()
        .collect::<Option<Vec<_>>>()
    else {
        return;
    };
    let compare = |worlds: &[(RuleSet, Simulation, InternedId)], step: &str| {
        let [(_, seen, russians), (_, blind, _)] = worlds else {
            unreachable!()
        };
        assert_eq!(
            seen.effective_shared_cell_dummy().snapshot().coord,
            blind.effective_shared_cell_dummy().snapshot().coord,
            "{step}: the Dummy"
        );
        assert_eq!(beyond_the_fog(seen), beyond_the_fog(blind), "{step}");
        assert!(seen.fog.by_owner().contains_key(russians));
        assert!(!blind.fog.by_owner().contains_key(russians));
    };
    let mut reactors = Vec::new();
    for (rules, sim, _) in &mut worlds {
        // Their sight reaches past the diamond's edges.
        let (reactor, tank) = sim.with_object_placement_scope(|sim| {
            (
                sim.spawn_object("NAPOWR", "Russians", 40, 98, 0, rules)
                    .unwrap(),
                sim.spawn_object("MTNK", "Americans", 98, 40, 0, rules)
                    .unwrap(),
            )
        });
        let target = Some(crate::sim::combat::TargetKind::Cell(200, 200));
        sim.substrate
            .entities
            .attack_target_mut_for_test(tank)
            .unwrap()
            .set_for_test(target);
        reactors.push(reactor);
    }
    let (_, seen, russians) = &worlds[0];
    assert!(
        seen.fog.is_cell_revealed(*russians, 40, 98),
        "the reactor's sight reached the seat's map"
    );
    compare(&worlds, "unlimbo");
    for ((rules, sim, _), &reactor) in worlds.iter_mut().zip(&reactors) {
        refresh_object_sight_border(
            &sim.substrate.entities,
            &sim.session,
            &mut sim.fog,
            &sim.houses,
            &sim.reveal_viewers,
            &sim.map.resolved_terrain,
            reactor,
            UninitContext::new(rules),
        );
    }
    compare(&worlds, "sight border");
    for (rules, sim, _) in &mut worlds {
        assert_eq!(sim.session.binary_frame() % 120, 0);
        sim.tick_pending_shroud_conceal(UninitContext::new(rules));
    }
    compare(&worlds, "edge pass");
    for (rules, sim, russians) in &mut worlds {
        sim.house_maps().set_explored(*russians, true, rules);
    }
    compare(&worlds, "whole map");
    let (_, seen, russians) = &worlds[0];
    assert!(seen.fog.is_cell_revealed(*russians, 98, 40));
}

/// A hostile Gap Generator keeps a deposit for every map it shrouds
/// (`GapGeneratorRuntime::viewers`), a seat's among them, so a seat changes
/// the building's state (the `entities` hash owner) as well as the fog:
/// without that one deposit both worlds hold the same objects.
#[test]
fn a_hostile_gap_keeps_a_deposit_for_a_seat_map_and_changes_nothing_else() {
    let Some(mut worlds) = [true, false]
        .map(world)
        .into_iter()
        .collect::<Option<Vec<_>>>()
    else {
        return;
    };
    let mut gaps = Vec::new();
    for (rules, sim, _) in &mut worlds {
        sim.spawn_object("GAPOWR", "Americans", 50, 45, 0, rules)
            .unwrap();
        let gap = sim
            .spawn_object("GAGAP", "Americans", 48, 48, 0, rules)
            .unwrap();
        crate::sim::power_system::tick_power_states(
            &mut sim.power_states,
            &mut sim.substrate.entities,
            rules,
            &sim.interner,
            sim.session.binary_frame(),
        );
        assert_eq!(
            building_operational_state(
                &sim.substrate.entities,
                &sim.interner,
                &sim.power_states,
                sim.session.binary_frame(),
                gap,
                rules
            ),
            Some(true)
        );
        sim.visit_building_operational_for_test(gap, rules, None, &mut FrameEffects::default());
        gaps.push(gap);
    }
    let deposit = |sim: &Simulation, gap: u64, viewer: InternedId| {
        sim.substrate
            .entities
            .get(gap)
            .unwrap()
            .building
            .gap_generator
            .viewers()
            .get(&viewer)
            .map(|deposit| deposit.active())
    };
    let [(_, seen, russians), (_, blind, _)] = &mut worlds[..] else {
        unreachable!()
    };
    let russians = *russians;
    assert_eq!(deposit(seen, gaps[0], russians), Some(true));
    assert_eq!(deposit(blind, gaps[1], russians), None);
    let differ: Vec<_> = beyond_the_fog(seen)
        .into_iter()
        .zip(beyond_the_fog(blind))
        .filter(|(a, b)| a != b)
        .map(|(a, _)| a.0)
        .collect();
    assert_eq!(differ, ["entities"]);
    seen.substrate
        .entities
        .get_mut(gaps[0])
        .unwrap()
        .building
        .gap_generator
        .forget_viewer_for_test(russians);
    assert_eq!(beyond_the_fog(seen), beyond_the_fog(blind));
}

/// A release's maps (`release_viewers`) keep the seats last, where
/// [`fog_viewers`] puts them, also when another map that retained the
/// source joins them and the seat comes first in House order.
#[test]
fn a_release_keeps_the_seat_maps_last() {
    let mut interner = crate::sim::intern::StringInterner::new();
    let [seat, player, other] = ["Seat", "Player", "Other"].map(|name| interner.intern(name));
    let order = [seat, player, other];
    let clients = [player, seat];
    let ordered = super::object_sight::order_release_viewers(
        &clients,
        [other].into_iter(),
        &order,
        |viewer| viewer == seat,
    );
    assert_eq!(ordered, [player, other, seat]);
    let ordered = super::object_sight::order_release_viewers(
        &clients,
        std::iter::empty(),
        &order,
        |viewer| viewer == seat,
    );
    assert_eq!(ordered, clients, "the order of the clients alone");
}
