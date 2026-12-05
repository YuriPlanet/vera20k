use super::*;
use crate::app::input::commands::{PlaceAction, special_place_type};
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::superweapon::{SuperWeaponInstance, superweapon_views_for_owner};
use crate::sim::world::Simulation;
use crate::ui::sidebar::{self, SidebarAction, SidebarChromeLayoutSpec, SidebarItem, SidebarTab};

fn sidebar_item(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    section: &str,
) -> SidebarItem {
    let views = superweapon_views_for_owner(sim, rules, &owner);
    let cameos = sidebar::cameo_order::CameoStrips::layout_fixture(&[], &[], &views);
    let view = sidebar::build_sidebar_view_with_spec(
        SidebarChromeLayoutSpec::stock(),
        sidebar::SidebarFrame::native(800, 600),
        SidebarTab::Defense,
        0,
        0,
        0,
        None,
        &[],
        &[],
        &[],
        None,
        Some(sim.interner()),
        &views,
        &SidebarGadgetState::default(),
        None,
        None,
        None,
        None,
        [None; 2],
        &cameos,
    );
    view.items
        .into_iter()
        .find(|item| item.super_weapon_section.as_deref() == Some(section))
        .expect("visible Super cameo")
}

/// The chrome's cameo node and hit_test_item the retained driver uses.
/// Unavailable drawing does not disable the native press event.
fn gadget_press(item: &SidebarItem, right: bool) -> SidebarAction {
    let r = item.rect;
    let rect = vera20k_gui::Rect::new(r.x as i32, r.y as i32, r.w as i32, r.h as i32);
    let (slot, right_marker) = crate::app::input::chrome_input::press_cameo(
        &[rect],
        r.x as i32 + 2,
        r.y as i32 + 2,
        right,
    )
    .expect("the cameo fires on the press");
    assert_eq!(slot, 0, "the one cameo, id ID_CAMEO_BASE");
    sidebar::hit_test_item(item, right_marker, false)
}

#[test]
fn native_superweapon_cameo_controls_match_modes_and_requests() {
    for ares_way in [false, true] {
        let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
        let data = crate::test_fixture::json("tools/sidebar_oracle/superweapon_click.json");
        for row in data["cases"].as_array().unwrap() {
            let supplied = &row["input"];
            // The original CanFire-only ungranted/ready contrast is not a visible
            // cameo producer. The core comparison covers that literal body.
            if supplied["granted"] == false {
                continue;
            }
            // Ares hands MultiMissile, PsychicReveal and the Iron Curtain
            // (SW_Protect::HandlesType 0x10074B40) to handlers whose custom
            // action ignores Action= (`SuperWeaponType::action`); the Force
            // Shield keeps its stock owner in this port, and so the read.
            let kind = if ares_way {
                "ForceShield"
            } else {
                "MultiMissile"
            };
            let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
                "[SuperWeaponTypes]\n0=SUPER\n[SUPER]\nType={kind}\nAction={}\nUseChargeDrain={}\n",
                if supplied["action"] == 0 {
                    "None"
                } else {
                    "Nuke"
                },
                supplied["drain"].as_bool().unwrap_or(false)
            )))
            .unwrap();
            let mut sim = Simulation::new();
            let owner = sim.intern("Americans");
            sim.houses_mut_for_test()
                .register(crate::sim::house_state::HouseState::new(
                    owner, 0, None, true, 0, 10,
                ));
            let id = sim.intern("SUPER");
            let mut instance = SuperWeaponInstance::new(id, owner, 0);
            instance.set_is_active_for_test(true);
            instance.set_is_ready_for_test(supplied["ready"].as_bool().unwrap_or(true));
            instance.set_is_suspended_for_test(supplied["held"].as_bool().unwrap_or(false));
            instance
                .set_charge_drain_state_for_test(supplied["state"].as_i64().unwrap_or(0) as i32);
            sim.super_weapons_mut_for_test()
                .entry(owner)
                .or_default()
                .insert(id, instance);
            let item = sidebar_item(&sim, &rules, owner, "SUPER");
            let right = supplied["right"].as_bool().unwrap_or(false);
            let SidebarAction::SuperWeaponPress {
                section,
                right: routed_right,
            } = gadget_press(&item, right)
            else {
                panic!("Super press was lost");
            };
            assert_eq!(section, "SUPER");
            assert_eq!(right, routed_right);
            let mut input = MatchInputState::new(Default::default());
            let prior = supplied["selected"].as_i64().unwrap_or(-1);
            if prior == -1 {
                input.begin_building_placement("BUILDING", 7, owner);
            } else {
                input.targeting_mode = Some(TargetingMode::SuperWeapon(
                    if prior == 0 { "SUPER" } else { "OTHER" }.to_owned(),
                ));
            }
            let mut gadgets = SidebarGadgetState::default();
            gadgets.repair_mode_on = supplied["repair"].as_bool().unwrap_or(true);
            gadgets.sell_mode_on = supplied["sell"].as_bool().unwrap_or(true);
            let views = superweapon_views_for_owner(&sim, &rules, &owner);
            let result = press(
                &mut input,
                &mut gadgets,
                views.first(),
                rules.super_weapon("SUPER").unwrap().action.as_deref(),
                right,
            );
            let selected = input
                .targeting_mode
                .as_ref()
                .and_then(TargetingMode::as_super_weapon)
                .map_or(-1, |section| if section == "SUPER" { 0 } else { 5 });
            let expected = &row["expected"];
            assert_eq!(
                selected,
                expected["selected"].as_i64().unwrap(),
                "{supplied}"
            );
            assert_eq!(
                gadgets.repair_mode_on,
                expected["repair"].as_bool().unwrap(),
                "{supplied}"
            );
            assert_eq!(
                gadgets.sell_mode_on,
                expected["sell"].as_bool().unwrap(),
                "{supplied}"
            );
            if prior == -1 {
                assert_eq!(
                    input
                        .targeting_mode
                        .as_ref()
                        .and_then(TargetingMode::as_building_placement)
                        .is_some(),
                    expected["placement"][0] != 0,
                    "{supplied}"
                );
            }
            let emitted = expected["emitted"].as_array().unwrap();
            assert_eq!(
                result.gui_sound(),
                emitted.iter().any(|e| e["kind"] == "GUI"),
                "{supplied}"
            );
            assert_eq!(
                result == SuperWeaponClick::Target,
                emitted.iter().any(|e| e["name"] == "EVA_SelectTarget"),
                "{supplied}"
            );
            assert_eq!(
                matches!(result, SuperWeaponClick::Launch(_)),
                expected["event_count"] == 1,
                "{supplied}"
            );
        }
    }
}

#[test]
fn npatch_action_name_names_the_armed_type_and_drops_when_off() {
    let ini = IniFile::from_str(
        "[SuperWeaponTypes]\n0=IronCurtainSpecial\n\
         [IronCurtainSpecial]\nType=IronCurtain\nAction=NewIronCurtain\n",
    );
    let rules = RuleSet::from_ini(&ini).unwrap();
    assert_eq!(
        special_place_type(
            &rules,
            "IronCurtainSpecial",
            PlaceAction::Stock("NewIronCurtain"),
        ),
        Some("IronCurtainSpecial")
    );

    let off = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nNPatch=no\n\
         [SuperWeaponTypes]\n0=IronCurtainSpecial\n\
         [IronCurtainSpecial]\nType=IronCurtain\nAction=NewIronCurtain\n",
    ))
    .unwrap();
    assert_eq!(
        special_place_type(
            &off,
            "IronCurtainSpecial",
            PlaceAction::Stock("NewIronCurtain"),
        ),
        None
    );
}

#[path = "superweapon_cameo_retail_tests.rs"]
mod retail_tests;
