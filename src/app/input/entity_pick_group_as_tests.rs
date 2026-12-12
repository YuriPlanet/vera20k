//! Ares IDMatches732C30/1004A490, CollectSelectedIDs732D47/10041990,
//! click/band4ABD6C..4ABE58/10041760 and PlayerOwnedAlive7327AA/10041CD0.
use super::*;
use crate::{
    rules::ini_parser::IniFile,
    sim::{combat::Health, game_entity::GameEntity, world::Simulation},
};

fn rules(deploy: &str) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "[InfantryTypes]\n0=ALPHA\n1=COMMON\n\
         [VehicleTypes]\n0=BETA\n\
         [BuildingTypes]\n0=DEPLOYED\n\
         [General]\nTypeSelectUseDeploy={deploy}\n\
         [ALPHA]\nGroupAs=COMMON\nDeploysInto=DEPLOYED\n\
         [BETA]\nGroupAs=common\n\
         [DEPLOYED]\nUndeploysInto=BETA\n"
    )))
    .unwrap()
}

fn scene() -> Simulation {
    let mut sim = Simulation::new();
    let owner = sim.intern("me");
    let enemy = sim.intern("enemy");
    for (id, name, category) in [
        (1, "ALPHA", EntityCategory::Infantry),
        (2, "BETA", EntityCategory::Unit),
        (3, "COMMON", EntityCategory::Infantry),
        (4, "DEPLOYED", EntityCategory::Structure),
        (5, "ALPHA", EntityCategory::Infantry),
        (6, "BETA", EntityCategory::Unit),
    ] {
        let ty = sim.intern(name);
        let e = GameEntity::new_at_frame_zero_for_test(
            id,
            10,
            10,
            0,
            0,
            if id == 5 { enemy } else { owner },
            Health::new(100),
            ty,
            category,
            0,
            5,
            false,
        );
        sim.entities_mut_for_test().insert(e);
        let status = sim
            .entities_mut_for_test()
            .status_mut_for_test(id)
            .unwrap();
        status
            .lifecycle_mut_for_test()
            .set_object_alive_for_test(true);
        status
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(id == 6);
    }
    sim
}

/// Action 8's toggle needs the first selected House to be the player's
/// (0x004ABD35..0x004ABD57). A lone selected enemy makes the click action 7,
/// which unselects all (0x004ABE4A) before T's batch (0x004ABE67).
#[test]
fn shift_t_click_on_a_selected_enemy_replaces_it_with_the_players_type() {
    for ares_way in [false, true] {
        shift_t_click_replaces_a_selected_enemy(ares_way);
    }
}

fn shift_t_click_replaces_a_selected_enemy(ares_way: bool) {
    let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
    let rules = rules("no");
    let ares = rules.ares();
    assert_eq!(ares, ares_way);
    let sim = scene();
    let click = compute_type_select_click_mutation_with_playfield(
        sim.entities(),
        &[1, 2, 3, 4, 5, 6],
        &[5],
        5,
        true,
        Some("me"),
        Some(&rules),
        Some(sim.interner()),
        false,
    );
    assert!(click.clear && click.deselect.is_empty());
    let grouped = if ares { vec![1, 2, 3] } else { vec![1] };
    assert_eq!(click.select, grouped);
}
