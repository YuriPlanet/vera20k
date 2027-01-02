//! Runtime coverage for the Phobos building extensions' spy superweapon path
//! and the Ares-off vs Ares-on `SpyEffect.Custom` boundary.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::power_system::PowerState;
use crate::sim::spy_infiltration::InfiltrationEffect;
use crate::sim::superweapon::SuperWeaponInstance;
use crate::sim::world::{SimSoundEvent, intern_rule_type_ids};

const FRAME: u32 = 400;

fn fixture(
    general: &str,
    building_extra: &str,
    building_type: &str,
    building_house: &str,
    spy_house: &str,
) -> (Simulation, RuleSet, u64, u64, InternedId, InternedId) {
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(&format!(
            "[General]\nPhobos=yes\n{general}\
             [InfantryTypes]\n0=SPY\n\
             [BuildingTypes]\n0=HOST\n1=PLAIN\n\
             [SPY]\nStrength=100\nAgent=yes\nSight=5\n\
             [HOST]\nStrength=1000\nSpyable=yes\nRadar=yes\n{building_extra}\
             [PLAIN]\nStrength=1000\nSpyable=yes\nRadar=yes\nSpyEffect.Custom=no\n\
             [SuperWeaponTypes]\n0=VSW\n1=ISW\n\
             [VSW]\nType=PsychicReveal\nRechargeTime=50\nIsPowered=no\nAction=PsychicReveal\n\
             [ISW]\nType=PsychicReveal\nRechargeTime=50\nIsPowered=no\nAction=PsychicReveal\n"
        )),
        &IniFile::from_str("[HOST]\nFoundation=2x2\n"),
    )
    .unwrap();
    let mut sim = Simulation::new();
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    for (name, human, credits) in [("H0", false, 2000), ("H1", true, 0)] {
        let id = sim.interner.intern(name);
        sim.houses
            .register(HouseState::new(id, 0, None, human, credits, 10));
    }
    let owner = sim.interner.intern("H0");
    let spy_house_id = sim.interner.intern("H1");
    sim.power_states
        .map_mut_for_test()
        .insert(owner, PowerState::settled_for_test());
    sim.power_states
        .map_mut_for_test()
        .insert(spy_house_id, PowerState::settled_for_test());
    sim.session.set_binary_frame_for_test(FRAME);
    let building = sim
        .spawn_object(building_type, building_house, 20, 20, 0, &rules)
        .expect("building");
    let spy = sim
        .spawn_object("SPY", spy_house, 14, 20, 0, &rules)
        .expect("spy");
    sim.take_sound_events_for_test();
    for house in sim.houses.values_mut() {
        house.take_tech_recheck();
    }
    let building_house = sim.interner.intern(building_house);
    let spy_house = sim.interner.intern(spy_house);
    (sim, rules, building, spy, building_house, spy_house)
}

fn install_sw(sim: &mut Simulation, owner: InternedId, name: &str, start: i32, duration: i32) {
    let sw = sim.interner.intern(name);
    let mut instance = SuperWeaponInstance::new(sw, owner, 0);
    instance.set_is_active_for_test(true);
    instance.set_charge_start_tick_for_test(start);
    instance.set_charge_duration_for_test(duration);
    sim.super_weapons
        .map_mut_for_test()
        .entry(owner)
        .or_default()
        .insert(sw, instance);
}

fn run_infiltrator(
    sim: &mut Simulation,
    rules: &RuleSet,
    spy: u64,
    building: u64,
    agent: bool,
) -> Vec<SimSoundEvent> {
    let mut frame_effects = crate::sim::world::FrameEffects::default();
    let _entered = sim
        .infantry_per_cell_infiltrator_entry(spy, building, agent, rules, None, &mut frame_effects)
        .expect("infiltrator entry");
    sim.take_sound_events_for_test()
}

fn launches(events: &[SimSoundEvent]) -> Vec<(InternedId, InternedId, (u16, u16))> {
    events
        .iter()
        .filter_map(|event| match event {
            SimSoundEvent::SuperWeaponLaunched {
                owner,
                sw_type,
                world,
            } => {
                let (rx, ry, ..) = world.to_cell_sub_z();
                Some((*owner, *sw_type, (rx, ry)))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn spy_custom_launches_victim_then_infiltrator_at_center_and_keeps_timers() {
    let _ares = crate::rules::ares_switch::read_ares_way(false);
    let (mut sim, rules, building, spy, owner, infiltrator) = fixture(
        "Ares=no\n",
        "SpyEffect.Custom=yes\nSpyEffect.VictimSuperWeapon=VSW\n\
         SpyEffect.InfiltratorSuperWeapon=ISW\n",
        "HOST",
        "H0",
        "H1",
    );
    let vsw = sim.interner.intern("VSW");
    let isw = sim.interner.intern("ISW");
    install_sw(&mut sim, owner, "VSW", 350, 120);
    install_sw(&mut sim, infiltrator, "ISW", 310, 90);

    let events = run_infiltrator(&mut sim, &rules, spy, building, true);

    assert_eq!(
        launches(&events),
        vec![(owner, vsw, (21, 21)), (infiltrator, isw, (21, 21)),],
        "victim first, then infiltrator, both at the 2x2 foundation center"
    );
    let victim = &sim.super_weapons[&owner][&vsw];
    assert_eq!(
        (victim.charge_start_tick(), victim.charge_duration()),
        (350, 120)
    );
    let attacker = &sim.super_weapons[&infiltrator][&isw];
    assert_eq!(
        (attacker.charge_start_tick(), attacker.charge_duration()),
        (310, 90)
    );
    assert!(
        events.iter().any(|event| matches!(
            event,
            SimSoundEvent::BuildingInfiltrated {
                effect: InfiltrationEffect::Radar { .. },
                ..
            }
        )),
        "without Ares the stock YR infiltration effect still executes"
    );
    sim.process_pending_delete_with(&rules, &mut FrameEffects::default(), 1, true);
    assert!(
        sim.substrate.entities.get(spy).is_none(),
        "the spy is consumed"
    );
}

#[test]
fn spy_custom_with_ares_replaces_the_stock_effect_and_still_launches() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (mut sim, rules, building, spy, owner, infiltrator) = fixture(
        "Ares=yes\n",
        "SpyEffect.Custom=yes\nSpyEffect.VictimSuperWeapon=VSW\n\
         SpyEffect.InfiltratorSuperWeapon=ISW\n",
        "HOST",
        "H0",
        "H1",
    );
    let vsw = sim.interner.intern("VSW");
    let isw = sim.interner.intern("ISW");
    install_sw(&mut sim, owner, "VSW", 350, 120);
    install_sw(&mut sim, infiltrator, "ISW", 310, 90);

    let events = run_infiltrator(&mut sim, &rules, spy, building, true);

    assert_eq!(
        launches(&events),
        vec![(owner, vsw, (21, 21)), (infiltrator, isw, (21, 21)),]
    );
    assert!(
        events.iter().any(|event| matches!(
            event,
            SimSoundEvent::BuildingInfiltrated {
                effect: InfiltrationEffect::Ares(_),
                ..
            }
        )),
        "Ares takes the custom infiltration effect path"
    );
    assert!(
        !events.iter().any(|event| matches!(
            event,
            SimSoundEvent::BuildingInfiltrated {
                effect: InfiltrationEffect::Radar { .. },
                ..
            }
        )),
        "Ares custom logic must not run the stock Radar arm"
    );
    let victim = &sim.super_weapons[&owner][&vsw];
    assert_eq!(
        (victim.charge_start_tick(), victim.charge_duration()),
        (350, 120)
    );
    let attacker = &sim.super_weapons[&infiltrator][&isw];
    assert_eq!(
        (attacker.charge_start_tick(), attacker.charge_duration()),
        (310, 90)
    );
}

#[test]
fn spy_custom_off_does_not_launch_superweapons() {
    let _ares = crate::rules::ares_switch::read_ares_way(false);
    let (mut sim, rules, building, spy, owner, infiltrator) = fixture(
        "Ares=no\n",
        "SpyEffect.Custom=no\nSpyEffect.VictimSuperWeapon=VSW\n\
         SpyEffect.InfiltratorSuperWeapon=ISW\n",
        "PLAIN",
        "H0",
        "H1",
    );
    install_sw(&mut sim, owner, "VSW", 350, 120);
    install_sw(&mut sim, infiltrator, "ISW", 310, 90);

    let events = run_infiltrator(&mut sim, &rules, spy, building, true);

    assert!(launches(&events).is_empty());
    let vsw = sim.interner.intern("VSW");
    let isw = sim.interner.intern("ISW");
    let victim = &sim.super_weapons[&owner][&vsw];
    assert_eq!(
        (victim.charge_start_tick(), victim.charge_duration()),
        (350, 120)
    );
    let attacker = &sim.super_weapons[&infiltrator][&isw];
    assert_eq!(
        (attacker.charge_start_tick(), attacker.charge_duration()),
        (310, 90)
    );
}

#[test]
fn same_owner_entry_does_not_launch_superweapons() {
    let _ares = crate::rules::ares_switch::read_ares_way(false);
    let (mut sim, rules, building, spy, _owner, spy_house) = fixture(
        "Ares=no\n",
        "SpyEffect.Custom=yes\nSpyEffect.VictimSuperWeapon=VSW\n\
         SpyEffect.InfiltratorSuperWeapon=ISW\n",
        "HOST",
        "H1",
        "H1",
    );
    install_sw(&mut sim, spy_house, "VSW", 350, 120);
    install_sw(&mut sim, spy_house, "ISW", 310, 90);

    let events = run_infiltrator(&mut sim, &rules, spy, building, true);

    assert!(launches(&events).is_empty());
    sim.process_pending_delete_with(&rules, &mut FrameEffects::default(), 1, true);
    assert!(sim.substrate.entities.get(spy).is_none());
}
