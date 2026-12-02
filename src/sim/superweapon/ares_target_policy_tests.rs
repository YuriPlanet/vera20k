//! Small production-rule/command scenes for the shared Ares policy. No mod
//! names or assets, native-execution corpus, or duplicate selector in tests.
use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::rules::superweapon_targeting::TargetReject;
use crate::sim::command::Command;
use crate::sim::superweapon::targeting::super_weapon_target_check;
use crate::sim::world::intern_rule_type_ids;

fn scene(extra: &str, late: &str) -> (RuleSet, Simulation, InternedId, InternedId, u64, u64) {
    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n[VehicleTypes]\n0=TARGET\n\
         [TARGET]\nStrength=100\nArmor=light\nImmuneToPsionics=no\n\
         [BuildingTypes]\n0=DESIGNATOR\n[DESIGNATOR]\nStrength=500\nSight=3\n\
         DesignatorRange=3\nSuperWeapon=Strike\n[SuperWeaponTypes]\n0=Strike\n\
         [Strike]\nType=GenericWarhead\nIsPowered=no\nRechargeTime=1\n\
         SW.Warhead=Payload\nSW.Damage=25\nSW.UseAITargeting=yes\n\
         SW.AITargeting=PsychicDominator\nSW.Designators=DESIGNATOR\n\
         SW.RequiresHouse=owner\nSW.AIRequiresHouse=enemies\nSW.RangeMaximum=100.25\n\
         [Warheads]\n0=Payload\n[Payload]\nCellSpread=0\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    );
    let mut layers = RulesLayerStack::new(ini);
    layers.push(RulesLayerKind::Scenario, IniFile::from_str(extra));
    layers.push(RulesLayerKind::Scenario, IniFile::from_str(late));
    let processed = layers
        .process_with_fixed_art(&IniFile::from_str("[DESIGNATOR]\nFoundation=1x1\n"))
        .unwrap();
    let rules = RuleSet::from_processed_rules(&processed).unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner.get("Americans").unwrap();
    let enemy = sim.interner.get("Russians").unwrap();
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .set_enemy_house_for_test(Some(enemy));
    let source = sim
        .spawn_object_at_height("DESIGNATOR", "Americans", 12, 15, 0, 0, &rules)
        .unwrap();
    let target = sim
        .spawn_object_at_height("TARGET", "Russians", 15, 15, 0, 0, &rules)
        .unwrap();
    let sw = sim.interner.get("Strike").unwrap();
    let mut instance = SuperWeaponInstance::new(sw, owner, 0);
    instance.is_active = true;
    instance.is_ready = true;
    sim.super_weapons
        .map_mut_for_test()
        .entry(owner)
        .or_default()
        .insert(sw, instance);
    (rules, sim, owner, sw, source, target)
}

#[test]
fn no_target_selector_bypasses_designators_and_uses_empty_cell() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (rules, mut sim, owner, sw, _, _) = scene(
        "[Strike]\nSW.AITargeting=NoTarget\nSW.Designators=TARGET\n",
        "",
    );
    assert_eq!(
        super_weapon_target_check(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.fog,
            &sim.house_alliances,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &sim.power_states,
            &sim.super_weapons,
            &rules,
            owner,
            sw,
            (12, 15),
            false
        ),
        Err(TargetReject::NoEligibleDesignator)
    );
    assert!(
        (sim.apply_command_with_overlays(
            crate::sim::command::CommandSender::Player(None),
            "Americans",
            &Command::LaunchSuperWeapon {
                sw_type_id: sw,
                target_rx: 15,
                target_ry: 15,
            },
            &rules,
            None,
            &mut FrameEffects::default()
        ))
        .is_ok()
    );
    assert!(sim.sound_events.iter().any(|event| matches!(event,
        SimSoundEvent::SuperWeaponLaunched { world, .. } if world.to_cell_sub_z().0 == 0 && world.to_cell_sub_z().1 == 0)));
    assert!(!sim.super_weapons[&owner][&sw].is_ready());
}
