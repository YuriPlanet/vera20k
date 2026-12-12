//! A docked unit standing on a building: Yuri's Revenge keeps it out of a
//! band box (`0x006FC05D..0x006FC07E`, CellClass::GetBuilding `0x0047C520` on
//! its cell), while RA2 mode admits it, as game.exe's band callback
//! (`0x0049C3F0`) has no docked test.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::Health;
use crate::sim::game_entity::GameEntity;
use crate::sim::world::Simulation;

fn rules(ra2: bool) -> RuleSet {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=DEPOT\n[DEPOT]\nStrength=100\nFoundation=1x1\n\
         [InfantryTypes]\n0=E1\n[E1]\nStrength=100\nSpeed=4\n",
    ))
    .unwrap();
    rules.set_ra2_for_test(ra2);
    rules
}

/// A docked tank parked on a one-cell depot at (12,10). The tether flag plus a
/// building covering the same cell are both required for the YR refusal.
fn docked_on_depot(ra2: bool) -> (Simulation, RuleSet, u64) {
    let rules = rules(ra2);
    let mut sim = Simulation::with_seed(0xC9_0201);
    sim.resolve_type_handles(&rules);

    let owner = sim.intern("Russians");
    let (mut depot, mut depot_hot) = GameEntity::new_at_frame_zero_for_test(
        1,
        12,
        10,
        0,
        0,
        owner,
        Health::new(100),
        sim.intern("DEPOT"),
        EntityCategory::Structure,
        0,
        0,
        false,
    );
    depot
        .seldom
        .type_facts
        .set_foundation_for_test("1x1".to_owned().into());
    let status = depot_hot.status_mut_for_test();
    status
        .lifecycle_mut_for_test()
        .set_object_alive_for_test(true);
    status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
    sim.entities_mut_for_test().insert_pair((depot, depot_hot));

    let (mut tank, mut tank_hot) = GameEntity::new_at_frame_zero_for_test(
        2,
        12,
        10,
        0,
        0,
        owner,
        Health::new(100),
        sim.intern("E1"),
        EntityCategory::Unit,
        0,
        5,
        false,
    );
    tank.seldom.tether.set_for_test(Some(1));
    let status = tank_hot.status_mut_for_test();
    status
        .lifecycle_mut_for_test()
        .set_object_alive_for_test(true);
    status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
    sim.entities_mut_for_test().insert_pair((tank, tank_hot));

    (sim, rules, 2)
}

#[test]
fn ra2_admits_a_docked_unit_standing_on_a_building_but_yr_refuses() {
    let (yr_sim, yr_rules, yr_id) = docked_on_depot(false);
    assert!(!yr_rules.ra2());
    let yr_unit = yr_sim.entities().get(yr_id).unwrap();
    assert!(
        !super::selection_dynamic_prefix(
            yr_unit,
            yr_sim.entities(),
            Some(&yr_rules),
            Some(yr_sim.interner()),
        ),
        "YR refuses the docked unit on a building (0x006FC073)"
    );

    let (ra2_sim, ra2_rules, ra2_id) = docked_on_depot(true);
    assert!(ra2_rules.ra2());
    let ra2_unit = ra2_sim.entities().get(ra2_id).unwrap();
    assert!(
        super::selection_dynamic_prefix(
            ra2_unit,
            ra2_sim.entities(),
            Some(&ra2_rules),
            Some(ra2_sim.interner()),
        ),
        "RA2's band callback has no docked test and admits the same unit"
    );
}

#[test]
fn docked_unit_off_the_building_stays_selectable_in_both_modes() {
    // The dock flag alone is not enough: the YR gate also needs the unit to
    // stand on a building footprint. Both modes must keep that narrow rule.
    for ra2 in [false, true] {
        let rules = rules(ra2);
        let mut sim = Simulation::with_seed(0xC9_0202);
        sim.resolve_type_handles(&rules);
        let owner = sim.intern("Russians");

        let (mut tank, mut tank_hot) = GameEntity::new_at_frame_zero_for_test(
            1,
            12,
            10,
            0,
            0,
            owner,
            Health::new(100),
            sim.intern("E1"),
            EntityCategory::Unit,
            0,
            5,
            false,
        );
        tank.seldom.tether.set_for_test(Some(999));
        let status = tank_hot.status_mut_for_test();
        status
            .lifecycle_mut_for_test()
            .set_object_alive_for_test(true);
        status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
        sim.entities_mut_for_test().insert_pair((tank, tank_hot));

        let unit = sim.entities().get(1).unwrap();
        assert!(
            super::selection_dynamic_prefix(
                unit,
                sim.entities(),
                Some(&rules),
                Some(sim.interner()),
            ),
            "off-building docked unit stays selectable, ra2={ra2}"
        );
    }
}
