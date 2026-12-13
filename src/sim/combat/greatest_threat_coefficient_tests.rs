//! TechnoType::ReadINI71551E..715720 stores threat weights during each
//! admitted type read. Later General defaults do not rewrite a read type.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::combat::threat_range::ScanMission;
use crate::sim::world::greatest_threat_represented;
use crate::sim::world::intern_rule_type_ids;

fn guard_pick(rules: &RuleSet) -> (Option<u64>, u64) {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 1);
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let gi = sim
        .spawn_object("E1", "Americans", 10, 10, 64, rules)
        .expect("GI");
    let tank = sim
        .spawn_object("MTNK", "Russians", 12, 10, 64, rules)
        .expect("wounded Grizzly");
    // The player has seen both enemies: the campaign scan gate needs +0x41B.
    crate::sim::arena_fixture::discover(&mut sim, tank);
    let target_health = sim.substrate.entities.health_mut_for_test(tank).unwrap();
    target_health.set_for_test(target_health.current() / 2);
    let enemy_gi = sim
        .spawn_object("E1", "Russians", 12, 12, 64, rules)
        .expect("healthy enemy GI in the same scan ring");
    crate::sim::arena_fixture::discover(&mut sim, enemy_gi);
    (
        greatest_threat_represented(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.substrate,
            &sim.bombs,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.terrain_objects,
            &sim.session,
            &mut sim.scenario_rng,
            &sim.fog,
            &sim.house_alliances,
            &sim.active_wave_links,
            &*sim.team_script_vm,
            &sim.houses,
            sim.map.zone_grid.as_ref(),
            sim.map.path_grid.as_deref(),
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &sim.power_states,
            rules,
            None,
            gi,
            ScanMission::Guard,
            None,
        )
        .and_then(crate::sim::combat::TargetKind::object_id),
        tank,
    )
}

#[test]
fn map_general_default_does_not_retarget_a_previously_read_gi() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let (pick, tank) = guard_pick(&retail.rules);
    assert_eq!(pick, Some(tank), "the GI prefers the wounded tank");
    let Some(patched) = crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(
        &IniFile::from_str("[General]\nMyEffectivenessCoefficientDefault=600\n"),
    ) else {
        return;
    };
    assert_eq!(
        patched
            .rules
            .general
            .threat_coefficient_defaults()
            .my_effectiveness(),
        600.0,
    );
    let (pick, tank) = guard_pick(&patched.rules);
    assert_eq!(
        pick,
        Some(tank),
        "ReadINI kept E1's nonzero root coefficient despite the new General default",
    );
}
