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
        let (e, mut hot) = GameEntity::new_at_frame_zero_for_test(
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
        let status = hot.status_mut_for_test();
        status
            .lifecycle_mut_for_test()
            .set_object_alive_for_test(true);
        status
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(id == 6);
        sim.entities_mut_for_test().insert_pair((e, hot));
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

fn ifv_rules(global: &str, extra: &str) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "[VehicleTypes]\n0=IFV\n1=TANK\n\
         [General]\nTypeSelectUseIFVMode={global}\n\
         [IFV]\nGunner=yes\nWeaponCount=3\nGroupAs=IFV_GROUP\n{extra}\
         [TANK]\nGroupAs=IFV_GROUP\n"
    )))
    .unwrap()
}

fn ifv_scene(rules: &RuleSet, modes: &[(u64, i32)]) -> Simulation {
    let modes: Vec<_> = modes.iter().map(|&(id, mode)| (id, "IFV", mode)).collect();
    ifv_scene_for(rules, &modes)
}

fn ifv_scene_for(rules: &RuleSet, modes: &[(u64, &str, i32)]) -> Simulation {
    let mut sim = Simulation::new();
    let owner = sim.intern("me");
    for &(id, type_name, mode) in modes {
        let ifv = rules.object(type_name).expect("the fixture Gunner");
        let ty = sim.intern(type_name);
        let (mut entity, mut hot) = GameEntity::new_at_frame_zero_for_test(
            id,
            10,
            10,
            0,
            0,
            owner,
            Health::new(100),
            ty,
            EntityCategory::Unit,
            0,
            5,
            false,
        );
        hot.status_mut_for_test()
            .lifecycle_mut_for_test()
            .set_object_alive_for_test(true);
        hot.status_mut_for_test()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(false);
        entity.set_gunner_weapon(mode, ifv, rules.ares());
        sim.entities_mut_for_test().insert_pair((entity, hot));
    }
    sim
}

fn ifv_click(rules: &RuleSet, sim: &Simulation, clicked: u64, client: bool) -> Vec<u64> {
    compute_type_select_click_mutation_with_playfield(
        sim.entities(),
        &[1, 2, 3],
        &[],
        clicked,
        false,
        Some("me"),
        Some(rules),
        Some(sim.interner()),
        client,
        false,
    )
    .select
}

#[test]
fn ifv_modes_are_separate_groups_only_when_both_switches_are_on() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = ifv_rules("yes", "");
    let sim = ifv_scene(&rules, &[(1, 0), (2, 1), (3, 2)]);
    assert!(rules.ares(), "fixture plays through Ares");
    assert_eq!(
        rules.type_selection_key(crate::rules::object_type::ObjectCategory::Vehicle, "IFV"),
        "IFV_GROUP"
    );
    assert_eq!(
        rules
            .ifv_selection_group(
                crate::rules::object_type::ObjectCategory::Vehicle,
                "IFV",
                0,
                true,
            )
            .map(|group| group.into_owned())
            .as_deref(),
        Some("1")
    );
    assert!(sim.entities().is_object_alive(1));

    assert_eq!(ifv_click(&rules, &sim, 1, true), vec![1]);
    assert_eq!(ifv_click(&rules, &sim, 2, true), vec![2]);

    assert_eq!(
        ifv_click(&rules, &sim, 1, false),
        vec![1, 2, 3],
        "the client switch off merges every default group"
    );
    let rules = ifv_rules("no", "");
    assert_eq!(
        ifv_click(&rules, &sim, 1, true),
        vec![1, 2, 3],
        "the rules switch off merges every default group"
    );
}

#[test]
fn ifv_weapon_group_as_labels_filter_even_when_the_defaults_are_disabled() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = ifv_rules("no", "WeaponGroupAs1=SHARED\nWeaponGroupAs2=SHARED\n");
    let sim = ifv_scene(&rules, &[(1, 0), (2, 1), (3, 2)]);

    // N is 1-based: mode 0 reads WeaponGroupAs1 and mode 1 reads
    // WeaponGroupAs2. Both authored labels equal SHARED, so the two modes
    // still select together while mode 2's default group 0 stays out.
    assert_eq!(ifv_click(&rules, &sim, 1, true), vec![1, 2]);
}

#[test]
fn ifv_t_tap_selects_units_in_the_same_mode_group() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = ifv_rules("yes", "");
    let sim = ifv_scene(&rules, &[(1, 0), (2, 0), (3, 1)]);
    let tap = compute_type_select_tap_with_playfield(
        sim.entities(),
        &[1, 2, 3],
        &[1, 2, 3],
        &[1],
        None,
        Some("me"),
        Some(&rules),
        Some(sim.interner()),
        true,
        false,
        false,
    );
    assert_eq!(
        tap.mutation.select,
        vec![1, 2],
        "mode 0 must add its same-mode unit and leave mode 1 out"
    );
}

#[test]
fn ifv_group_filter_matches_the_phobos_global_ifv_groups() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=IFV_A\n1=IFV_B\n\
         [General]\nTypeSelectUseIFVMode=yes\n\
         [IFV_A]\nGunner=yes\nWeaponCount=2\nGroupAs=FAMILY_A\nWeaponGroupAs1=ONE\n\
         [IFV_B]\nGunner=yes\nWeaponCount=2\nGroupAs=FAMILY_B\n",
    ))
    .unwrap();
    let sim = ifv_scene_for(
        &rules,
        &[
            (1, "IFV_A", 0),
            (2, "IFV_B", 1),
            (3, "IFV_A", 1),
            (4, "IFV_B", 0),
        ],
    );
    let tap = compute_type_select_tap_with_playfield(
        sim.entities(),
        &[1, 2, 3, 4],
        &[1, 2, 3, 4],
        &[1, 2],
        None,
        Some("me"),
        Some(&rules),
        Some(sim.interner()),
        true,
        false,
        false,
    );
    // `IFVGroups` is one set for the whole operation: IFV_A's default mode
    // group "2" matches IFV_B's contribution, while IFV_B's mode 0 group "1"
    // matches neither "ONE" nor "2".
    assert!(
        tap.mutation.select.contains(&3),
        "{:?}",
        tap.mutation.select
    );
    assert!(
        !tap.mutation.select.contains(&4),
        "{:?}",
        tap.mutation.select
    );
}

#[test]
fn ifv_group_as_does_not_filter_a_non_gunner_in_the_same_base_group() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = ifv_rules("yes", "WeaponGroupAs1=ONE\n");
    let mut sim = ifv_scene(&rules, &[(1, 0), (2, 1)]);
    let owner = sim.intern("me");
    let tank = sim.intern("TANK");
    let (entity, mut hot) = GameEntity::new_at_frame_zero_for_test(
        3,
        10,
        10,
        0,
        0,
        owner,
        Health::new(100),
        tank,
        EntityCategory::Unit,
        0,
        5,
        false,
    );
    hot.status_mut_for_test()
        .lifecycle_mut_for_test()
        .set_object_alive_for_test(true);
    hot.status_mut_for_test()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
    sim.entities_mut_for_test().insert_pair((entity, hot));

    // The candidate tank has no Gunner group, so Phobos' extra layer does not
    // gate it; its Ares GroupAs key still matches the selected IFV.
    assert_eq!(ifv_click(&rules, &sim, 1, true), vec![1, 3]);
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
        false,
    );
    assert!(click.clear && click.deselect.is_empty());
    let grouped = if ares { vec![1, 2, 3] } else { vec![1] };
    assert_eq!(click.select, grouped);
}
