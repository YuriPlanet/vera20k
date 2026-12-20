use super::*;
use crate::sim::house_state::HouseDifficulty;

#[test]
fn mirage_flash_sample_is_once_and_inside_even_the_elite_window() {
    for duration in [5, 15] {
        for start in 0..PERIOD {
            let samples: Vec<_> = (0..=24u32)
                .filter(|&f| {
                    f.is_multiple_of(PERIOD)
                        && first_sample(
                            f,
                            start as i32,
                            (start + duration).saturating_sub(f) as i32,
                        )
                })
                .collect();
            assert_eq!(samples, [4]);
        }
    }
    assert!(!first_sample(4, 3, 0));
}

#[test]
fn mirage_flash_orders_between_thinks() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("amazon.mmx")
    else {
        return;
    };
    // Retail names MirageGunE as EliteSecondary. Put it in the firing
    // slot for one case to exercise the actual five-frame weapon.
    let patch = crate::rules::ini_parser::IniFile::from_str("[MGTK]\nElitePrimary=MirageGunE\n");
    let short = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
        "amazon.mmx",
        &patch,
    )
    .unwrap();
    for (profile, represented, elite, fire) in [
        (AiProfile::Adaptive, false, false, true),
        (AiProfile::Adaptive, true, false, true),
        (AiProfile::Adaptive, false, true, true),
        (AiProfile::Adaptive, false, false, false),
        (AiProfile::Vera, false, false, true),
        (AiProfile::Original, false, false, true),
    ] {
        let rules = if elite { &short.rules } else { &retail.rules };
        let mut sim = crate::sim::arena_fixture::rival_arena(rules, 1);
        sim.attach_drivers(crate::sim::drivers::SimDrivers {
            commander: Some(driver()),
            ext: None,
            teams: None,
        });
        sim.intern_rule_type_ids(rules);
        sim.resolve_type_handles(rules);
        let owner = sim.interner().get("Russians").unwrap();
        *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(32, 32);
        if represented {
            sim.session_mut_for_test()
                .set_current_house_for_test(Some(owner));
        }
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(profile, rules, 0, 0);
        let m = sim
            .spawn_object("MGTK", "Americans", 16, 16, 64, rules)
            .unwrap();
        if elite {
            sim.entity_mut_for_test(m).unwrap().veterancy.set_elite();
        }
        let a = sim
            .spawn_object("HTNK", "Russians", 19, 16, 64, rules)
            .unwrap();
        let b = sim
            .spawn_object("HTNK", "Russians", 19, 17, 64, rules)
            .unwrap();
        sim.spawn_object("HTNK", "Russians", 28, 17, 64, rules)
            .unwrap();
        sim.spawn_object("ENGINEER", "Russians", 18, 17, 64, rules)
            .unwrap();
        if fire {
            assert!(sim.apply_command(
                "Americans",
                &Command::Attack {
                    attacker_id: m,
                    target_id: a
                },
                Some(rules)
            ));
        } else {
            sim.house_alliances_mut_for_test()
                .insert("AMERICANS".into(), ["RUSSIANS".into()].into());
        }
        let react = fire && profile == AiProfile::Adaptive;
        for f in 0..=16 {
            let e = sim.entities();
            let t = e.get(m).unwrap();
            let blink = t.disguise_state().map_or(0, |d| d.blink_remaining(f));
            if f > 0 {
                assert!(t.active_disguise().is_some());
                let duration = if !fire {
                    0
                } else if elite {
                    5
                } else {
                    15
                };
                assert_eq!(blink, (duration - f as i32).max(0));
            }
            let groups = orders(&sim, rules);
            if f == 4 && react {
                assert_eq!(sim.fog().by_owner().contains_key(&owner), represented);
                assert!(sim.houses()[&owner].vera_commander().unwrap().next_think > f);
                let mut allied = sim.clone();
                allied
                    .house_alliances_mut_for_test()
                    .insert("RUSSIANS".into(), ["AMERICANS".into()].into());
                assert!(orders(&allied, rules).is_empty());
                let mut hidden = sim.clone();
                let mut cloak = crate::sim::cloak_disguise::CloakRuntime::new(0);
                cloak.set_state_for_test(2);
                hidden
                    .entity_mut_for_test(m)
                    .unwrap()
                    .install_cloak(Some(Box::new(cloak)));
                assert!(orders(&hidden, rules).is_empty());
                assert_eq!(groups.len(), 1);
                assert_eq!(groups[0].len(), 2);
                for (cmd, id) in groups[0].iter().zip([a, b]) {
                    assert!(
                        matches!(cmd.payload,Command::Attack{attacker_id,target_id} if attacker_id==id && target_id==m)
                    );
                }
            } else {
                assert!(groups.is_empty());
            }
            if f == 5 && react {
                for id in [a, b] {
                    assert_eq!(e.attack_target_of(id), Some(TargetKind::Entity(m)));
                }
            }
            sim.advance_tick(&[], Some(rules), None, None, 67);
        }
    }
}
