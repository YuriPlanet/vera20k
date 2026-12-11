//! Team-script tests moved from `sim/trigger_runtime_house_directive_tests.rs`.

use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::team_script_vm::passes::TeamRosterVm;
use crate::sim::trigger_runtime::*;
use crate::sim::world::FrameEffects;
use crate::sim::world::Simulation;
use crate::sim::world::rng_state;

fn scene() -> (Simulation, RuleSet, OverlayTypeRegistry, [InternedId; 3]) {
    let (mut sim, rules, registry) = crate::sim::world::entry_test_fixture::fixture_with_rules(
        "[General]\nParanoid=no\n[MultiplayerDialogSettings]\nAlliesAllowed=yes\n\
         [Countries]\n0=Country0\n1=Country1\n2=Country2\n[Sides]\nA=Country0\nB=Country1\nC=Country2\n[Country0]\n[Country1]\n[Country2]\n\
         [VehicleTypes]\n0=TANK\n[TANK]\nStrength=300\nSpeed=5\nSpeedType=Track\nMovementZone=Normal\nPrimary=GUN\nLeadershipRating=10\nOwner=Country0,Country1,Country2\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         [BuildingTypes]\n1=BASE\n[BASE]\nStrength=600\nFoundation=1x1\nImmuneToPsionics=no\nPrimary=MIND\nOwner=Country0,Country1,Country2\n\
         [GUN]\nDamage=10\nROF=30\nRange=6\nProjectile=INVIS\nWarhead=SA\n\
         [MIND]\nDamage=1\nROF=30\nRange=6\nProjectile=INVIS\nWarhead=CONTROL\n\
         [Projectiles]\n0=INVIS\n[INVIS]\nInviso=yes\nAA=yes\nAG=yes\n\
         [Warheads]\n2=CONTROL\n[CONTROL]\nMindControl=yes\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [SuperWeaponTypes]\n0=REVEAL\n[REVEAL]\nType=PsychicReveal\nRechargeTime=.1\nIsPowered=no\nRevealRadius=1\n",
    );
    sim.session_mut_for_test()
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    let houses = std::array::from_fn(|i| {
        let name = sim.interner_mut_for_test().intern(&format!("H{i}"));
        let country = sim.interner_mut_for_test().intern(&format!("Country{i}"));
        sim.houses_mut_for_test().register(HouseState::new(
            name,
            i as u8,
            Some(country),
            false,
            10000,
            10,
        ));
        name
    });
    crate::sim::trigger_runtime::ingress_fixture::install_event_ingress_map(
        &mut sim,
        &rules,
        "[Triggers]\nCONTROL=Country0,<none>,CONTROL,0,1,1,1,0\n[Events]\nCONTROL=1,8,0,0\n[Actions]\nCONTROL=1,0,0,0,0,0,0,0,A\n[Tags]\nCONTROLTAG=2,CONTROL,CONTROL\n",
    );
    (sim, rules, registry, houses)
}

fn run(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: &OverlayTypeRegistry,
    owner: Option<InternedId>,
    kind: i32,
    value: &str,
    live: bool,
) -> bool {
    let ini = crate::rules::ini_parser::IniFile::from_str(&format!(
        "[Actions]\nA=1,{kind},0,{value},0,0,0,0,A\n"
    ));
    let entry = crate::map::actions::parse_actions(&ini)
        .remove("A")
        .unwrap()
        .entries()[0]
        .clone();
    let action = RuntimeDefinitions::default().resolve_action_for_test(entry);
    let live_index = live.then(|| sim.trigger_runtime().trigger_order_for_test()[0]);
    sim.apply_live_trigger_action_for_test(
        &action,
        live_index,
        owner,
        &mut Vec::new(),
        rules,
        Some(registry),
        &mut FrameEffects::default(),
    )
}

#[test]
fn house_directive_target_kind_reaches_first_own_team_threat_scan_and_real_super_launch() {
    let (mut sim, rules, registry, houses) = scene();
    crate::sim::team_script_vm::attach(&mut sim);
    let leader = sim.spawn_object("TANK", "H0", 15, 15, 0, &rules).unwrap();
    let enemy = sim.spawn_object("TANK", "H1", 17, 15, 0, &rules).unwrap();
    let other = sim.spawn_object("TANK", "H2", 16, 15, 0, &rules).unwrap();
    let script = sim.interner_mut_for_test().intern("EMPTY");
    sim.team_script_vm_mut().vm_mut().register_script(
        crate::sim::team_script_vm::TeamScriptDefinition {
            id: script,
            actions: Vec::new(),
            source: crate::rules::team_ai_ini::TeamAiDefinitionSource::FixedAimd,
        },
    );
    sim.team_script_vm_mut()
        .vm_mut()
        .create_team(houses[2], script, vec![other], 0);
    let team = sim
        .team_script_vm_mut()
        .vm_mut()
        .create_team(houses[0], script, vec![leader], 0);
    sim.houses_mut_for_test()
        .get_mut(&houses[0])
        .unwrap()
        .set_enemy_house_for_test(Some(houses[1]));
    assert!(run(
        &mut sim,
        &rules,
        &registry,
        Some(houses[0]),
        35,
        "5",
        false
    ));
    let sw =
        crate::sim::superweapon::chronosphere::charge_super_for_test(&mut sim, houses[0], "REVEAL");
    crate::sim::test_hooks::try_fire_for_test(
        &mut sim,
        &rules,
        houses[0],
        Some(&registry),
        &mut FrameEffects::default(),
    );
    assert!(sim.sound_events().iter().any(|e| matches!(e,crate::sim::world::SimSoundEvent::SuperWeaponLaunched { owner,sw_type,world } if *owner==houses[0] && *sw_type==sw && world.to_cell_sub_z().0==17 && world.to_cell_sub_z().1==15)), "the closer third House is excluded by native arg3=true");
    assert!(
        !crate::sim::superweapon::superweapon_views_for_owner(&sim, &rules, &houses[0])
            .iter()
            .any(|view| view.type_id == sw && view.is_ready)
    );
    assert_eq!(sim.entities().get(enemy).unwrap().owner(), houses[1]);
    // A scripted cell wins over the quarry and bypasses the ground +2 offset.
    sim.sound_events_mut_for_test().clear_for_test();
    sim.houses_mut_for_test()
        .get_mut(&houses[0])
        .unwrap()
        .set_preferred_super_weapon_target_for_test((16, 15));
    crate::sim::superweapon::chronosphere::charge_super_for_test(&mut sim, houses[0], "REVEAL");
    crate::sim::test_hooks::try_fire_for_test(
        &mut sim,
        &rules,
        houses[0],
        Some(&registry),
        &mut FrameEffects::default(),
    );
    assert!(sim.sound_events().iter().any(|e| matches!(
        e,
        crate::sim::world::SimSoundEvent::SuperWeaponLaunched { world, .. }
            if world.to_cell_sub_z().0 == 16 && world.to_cell_sub_z().1 == 15
    )));
    sim.houses_mut_for_test()
        .get_mut(&houses[0])
        .unwrap()
        .clear_preferred_super_weapon_target_for_test();
    sim.destroy_team(team, &rules);
    sim.apply_call_follow_ups_for_test(&rules);
    sim.sound_events_mut_for_test().clear_for_test();
    crate::sim::superweapon::chronosphere::charge_super_for_test(&mut sim, houses[0], "REVEAL");
    let rng = rng_state(sim.scenario_rng(), sim.main_rng(), sim.mapgen_rng());
    crate::sim::test_hooks::try_fire_for_test(
        &mut sim,
        &rules,
        houses[0],
        Some(&registry),
        &mut FrameEffects::default(),
    );
    assert!(
        crate::sim::superweapon::superweapon_views_for_owner(&sim, &rules, &houses[0])
            .iter()
            .any(|view| view.type_id == sw && view.is_ready)
    );
    assert!(!sim.sound_events().iter().any(|e| matches!(
        e,
        crate::sim::world::SimSoundEvent::SuperWeaponLaunched { .. }
    )));
    assert_eq!(
        rng_state(sim.scenario_rng(), sim.main_rng(), sim.mapgen_rng()),
        rng
    );
}
