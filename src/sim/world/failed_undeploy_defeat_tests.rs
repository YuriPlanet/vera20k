//! Selling44A16B's refused Unit Unlimbo and the ShortGame defeat gate
//! under NPatch or Fix Original Gameplay Bugs (issue #2965): a synthetic
//! Track-on-Water refusal whose never-placed MCV the fix removes, so the
//! emptied house can be defeated; under Ares the switch keeps Ares's forced
//! Put. The stock retention is pinned by `failed_yard_repack_tests`.

use super::*;
use crate::map::resolved_terrain::{ResolvedTerrainGrid, test_clear_cell};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::{LandType, SpeedCostProfile};
use crate::sim::house_state::HouseState;
use crate::sim::world::FrameEffects;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;

fn rules() -> RuleSet {
    // `Foundation=` is an ART read; the synthetic rules carry the fixed art
    // section that gives the yard its 4x4 footprint.
    let ini = IniFile::from_str(
        "[Countries]\n0=Country0\n[Country0]\n[Sides]\nSide0=Country0\n\
         [General]\nBaseUnit=MCV\n\
         [VehicleTypes]\n0=MCV\n\
         [BuildingTypes]\n0=YARD\n\
         [MCV]\nStrength=1000\nSpeedType=Track\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         [YARD]\nStrength=1000\nCost=1500\nUndeploysInto=MCV\n\
         ConstructionYard=yes\nPlaceAnywhere=yes\n",
    );
    let art = IniFile::from_str("[YARD]\nFoundation=4x4\n");
    RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).expect("undeploy defeat rules")
}

/// A 16x16 clear plane whose cell (11, 11) is water. That is the repack
/// cell of a 4x4 yard standing at (10, 10): the same >2-foundation
/// `+1, +1` step the retail fixture exercises.
fn terrain() -> ResolvedTerrainGrid {
    const WIDTH: u16 = 16;
    const HEIGHT: u16 = 16;
    let mut cells: Vec<_> = (0..HEIGHT)
        .flat_map(|y| (0..WIDTH).map(move |x| test_clear_cell(x, y)))
        .collect();
    let blocked = &mut cells[usize::from(11 * WIDTH + 11)];
    blocked.land_type = LandType::Water.as_index();
    blocked.speed_costs = SpeedCostProfile::ZERO;
    blocked.speed_costs.track = Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO);
    ResolvedTerrainGrid::from_cells_with_tubes(WIDTH, HEIGHT, cells, Vec::new())
}

/// A redeploy-enabled short-game skirmish whose single human house holds
/// one yard at (10, 10), with the pack-up control installed for the
/// Selling mission. Returns the rules, the sim, the yard and the cached
/// refund.
fn scene() -> (RuleSet, Simulation, InternedId, u64, i32) {
    let mut rules = rules();
    rules.set_npatch_for_test(true);
    scene_with(rules)
}

fn scene_with(mut rules: RuleSet) -> (RuleSet, Simulation, InternedId, u64, i32) {
    let mut sim = Simulation::with_seed(0x2965);
    sim.session.set_binary_frame_for_test(100);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    sim.session.game_options_mut_for_test().mcv_redeploy = true;
    sim.session.game_options_mut_for_test().short_game = true;
    let owner = sim.interner.intern("house0");
    let country = sim.interner.intern("Country0");
    sim.houses
        .register(HouseState::new(owner, 0, Some(country), true, 0, 10));
    sim.session.set_current_house_for_test(Some(owner));
    sim.map.resolved_terrain = Some(terrain());
    intern_rule_type_ids(&mut sim.interner, &rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    // The conversion runs through the Selling mission, which needs the
    // pack-up control a real yard carries.
    rules.set_buildup_control_for_test("YARD", [0, 2, 2]);
    let yard = sim
        .spawn_object_at_height("YARD", "house0", 10, 10, 0, 0, &rules)
        .expect("the PlaceAnywhere yard stands on its clear origin");
    assert!(sim.entities().status(yard).unwrap().cell_marked());
    let refund = production::techno_refund(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        &rules,
        yard,
    )
    .expect("the conversion caches a refund");
    (rules, sim, owner, yard, refund)
}

/// Drive the player's repack order through the Selling mission until the
/// conversion retires the yard.
fn run_repack(sim: &mut Simulation, rules: &RuleSet, yard: u64) {
    assert!(sim.undeploy_building(yard, false, rules, None, &mut FrameEffects::default()));
    let [_, frames, rate] = rules.buildup_control("YARD");
    for _ in 0..(frames * rate * 4 + 240) {
        sim.advance_tick(&[], Some(rules), None, None, 67);
        if sim.entities().get(yard).is_none() {
            return;
        }
    }
    panic!("the Selling mission never completed the conversion");
}

fn base_units<'a>(sim: &'a Simulation, rules: &'a RuleSet) -> Vec<Option<InternedId>> {
    rules
        .general
        .base_unit_types
        .iter()
        .map(|name| sim.interner().get(name))
        .collect()
}

/// NPatch #2965 (NPExt changelog item 6): the refused repack deletes the
/// never-placed MCV, so its BaseUnit count goes with it and the emptied
/// house is defeated. The refund is untouched.
#[test]
fn npatch_refused_repack_stops_counting_the_phantom_and_the_house_falls() {
    refused_repack_stops_counting_the_phantom(scene());
}

/// Fix Original Gameplay Bugs plays NPatch's half without NPatch: the
/// refund stays, and the phantom goes.
#[test]
fn fix_original_bugs_refused_repack_stops_counting_the_phantom_and_the_house_falls() {
    let mut rules = rules();
    rules.general.fix_original_bugs = true;
    assert!(!rules.npatch_fixes() && !rules.ares());
    refused_repack_stops_counting_the_phantom(scene_with(rules));
}

fn refused_repack_stops_counting_the_phantom(
    (rules, mut sim, owner, yard, refund): (RuleSet, Simulation, InternedId, u64, i32),
) {
    let initial = i32::MAX - 1000;
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .economy_mut()
        .set_credits_for_test(initial);
    run_repack(&mut sim, &rules, yard);
    assert_eq!(
        sim.houses.get(&owner).unwrap().economy().credits(),
        initial.wrapping_add(refund),
        "the fix changes the accounting, not the refund"
    );
    assert!(
        sim.entities()
            .values()
            .all(|entity| sim.interner().resolve(entity.type_ref()) != "MCV"),
        "the unreachable limbo constructor is gone"
    );
    let mcv_type = sim.interner().get("MCV").unwrap();
    let tracked = sim.houses.get(&owner).unwrap().tracking();
    assert_eq!(tracked.owned_count(EntityCategory::Unit, mcv_type), 0);
    assert_eq!(tracked.buildings(), 0);
    let units = base_units(&sim, &rules);
    assert!(
        !tracked.game_alive(true, true, units.iter().copied(), None, |_| false),
        "the defeat gate's counts say the house holds nothing"
    );
    sim.check_defeat(Some(&rules), None);
    assert!(
        sim.houses.get(&owner).unwrap().is_defeated(),
        "the emptied house is no longer immortal"
    );
}

/// Under Ares the switch keeps Ares's own path for the repack, on or off:
/// the forced Put (`1005C5D0`, hook `0x449FF8`) places the MCV on the
/// refused cell and nothing is refunded. Without Ares the switch never
/// forces the Put (the test above).
#[test]
fn fix_original_bugs_keeps_the_ares_forced_repack_put_under_ares() {
    for fix in [false, true] {
        ares_forced_repack_put(fix);
    }
}

fn ares_forced_repack_put(fix: bool) {
    let mut rules = rules();
    rules.general.fix_original_bugs = fix;
    rules.set_ares_for_test(true);
    let (rules, mut sim, owner, yard, _refund) = scene_with(rules);
    let initial = i32::MAX - 1000;
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .economy_mut()
        .set_credits_for_test(initial);
    run_repack(&mut sim, &rules, yard);
    assert_eq!(
        sim.houses.get(&owner).unwrap().economy().credits(),
        initial,
        "Ares refunds nothing"
    );
    let (mcv, mcv_status) = sim
        .entities()
        .values_with_status()
        .find(|(entity, _)| sim.interner().resolve(entity.type_ref()) == "MCV")
        .expect("Ares's forced Put places the MCV");
    let _ = mcv;
    assert!(!mcv_status.in_limbo(), "the forced Put placed it");
    assert!(sim.entities().get(yard).is_none(), "the yard is gone");
    sim.check_defeat(Some(&rules), None);
    assert!(!sim.houses.get(&owner).unwrap().is_defeated());
}
