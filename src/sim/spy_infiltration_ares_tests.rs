//! Ares' infiltration wrapper, `BuildingExt::ExtData::InfiltratedBy @
//! 10012000` (hook `0x004571E0`), and the veterancy it leaves the spy's house.

use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::power_system::PowerState;
use crate::sim::spy_infiltration::infiltrate_building;
use crate::sim::spy_infiltration::{AresInfiltrationArms, InfiltrationEffect};
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::{SimSoundEvent, Simulation};

const FRAME: u32 = 400;

/// `H0` owns the buildings with 2000 credits; the human `H1` sends the spy.
fn fixture(ini: &str) -> (Simulation, RuleSet, InternedId, InternedId) {
    let rules = RuleSet::from_ini(&IniFile::from_str(ini)).unwrap();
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
    let (owner, spy) = (sim.interner.intern("H0"), sim.interner.intern("H1"));
    sim.power_states
        .map_mut_for_test()
        .insert(owner, PowerState::settled_for_test());
    sim.session.set_binary_frame_for_test(FRAME);
    (sim, rules, owner, spy)
}

fn effects(sim: &mut Simulation) -> Vec<InfiltrationEffect> {
    sim.take_sound_events_for_test()
        .into_iter()
        .filter_map(|event| match event {
            SimSoundEvent::BuildingInfiltrated { effect, .. } => Some(effect),
            _ => None,
        })
        .collect()
}

/// A `SpyEffect.Custom=` power plant war factory takes the Ares arms its
/// keys name, not the original power arm (`SpyPowerBlackout=`): its own
/// outage, half the owner's money capped at the amount, a C4 fuse of
/// `C4Delay=` for the negative delay without C4AppliedBy, and the vehicle
/// (by `Factory=`) and naval veterancy.
#[test]
fn custom_infiltration_takes_the_ares_arms_instead_of_the_original() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (mut sim, rules, owner, spy) = fixture(
        "[General]\nSpyPowerBlackout=1000\nC4Delay=.03\n\
         [BuildingTypes]\n0=B\n\
         [B]\nStrength=800\nPower=100\nFactory=UnitType\nSpyEffect.Custom=yes\n\
         SpyEffect.PowerOutageDuration=300\nSpyEffect.StolenMoneyPercentage=50%\n\
         SpyEffect.StolenMoneyAmount=700\nSpyEffect.SabotageDelay=-1\n\
         SpyEffect.UnitVeterancy=yes\nSpyEffect.NavalVeterancy=yes\n",
    );
    let building = sim.spawn_object("B", "H0", 37, 52, 0, &rules).unwrap();
    sim.take_sound_events_for_test();
    for house in sim.houses.values_mut() {
        house.take_tech_recheck();
    }

    infiltrate_building(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.sound_events,
        &mut sim.houses,
        &sim.reveal_viewers,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        &mut sim.map.native_allocated_cell_cursor,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &mut sim.super_weapons,
        &sim.trigger_runtime,
        building,
        spy,
        &rules,
    );

    let blackout = sim.power_states[&owner].blackout_timer_for_test();
    assert_eq!(
        [blackout.start_frame(), blackout.duration()],
        [FRAME as i32, 300]
    );
    assert_eq!(sim.houses[&owner].economy().credits(), 1300);
    assert_eq!(sim.houses[&spy].economy().credits(), 700);
    let fuse = sim.substrate.entities.get(building).unwrap();
    let pending = fuse
        .building
        .pending_c4_detonation
        .pending()
        .expect("armed");
    assert_eq!(
        [pending.timer().start_frame(), pending.timer().duration()],
        [FRAME as i32, rules.c4_delay_frames()]
    );
    assert_eq!(pending.source_entity_id(), None);
    let house = &sim.houses[&spy];
    assert!(house.veteran_units() && house.naval_veterancy());
    assert!(!house.veteran_infantry() && !house.aircraft_veterancy());
    assert!(house.tech_recheck_pending());
    assert_eq!(
        effects(&mut sim),
        [InfiltrationEffect::Ares(AresInfiltrationArms {
            power_outage: true,
            cash_stolen: true,
            veterancy_stolen: true,
            ..Default::default()
        })]
    );
}

/// End-to-end regression test for #6751: base rules keep `Spyable=no` on the
/// ConYard and Tech Center (and omit `Owner=`/`Prerequisite.StolenTechs=` on
/// the stolen-tech unit), so spies cannot enter and the unit cannot be built;
/// once a client `GameOptions.ini` overlay sets `Spyable=yes` and
/// `Prerequisite.StolenTechs=1,11`, spies can infiltrate both buildings and
/// unlocking both bits makes the unit buildable.
#[test]
fn stolen_tech_infiltration_requires_spyable_and_unlocks_multi_bit_unit() {
    use crate::sim::production::{CanBuild, can_build};
    use crate::sim::world::world_orders::{InfiltrateAction, infiltrate_action};

    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let base_ini = "[Countries]\n0=H0\n1=H1\n\
         [InfantryTypes]\n0=SPY\n\
         [VehicleTypes]\n0=QUICK\n\
         [BuildingTypes]\n0=GACNST\n1=GATECH\n2=GAWEAP\n\
         [SPY]\nStrength=100\nInfiltrate=yes\nAgent=yes\n\
         [GAWEAP]\nStrength=1000\nFactory=UnitType\nOwner=H0,H1\n\
         [GACNST]\nStrength=1000\nSpyable=no\nSpyEffect.Custom=yes\nSpyEffect.StolenTechIndex=11\n\
         [GATECH]\nStrength=1000\nSpyable=no\nSpyEffect.Custom=yes\nSpyEffect.StolenTechIndex=1\n\
         [QUICK]\nStrength=250\nTechLevel=10\nCost=2000\n";

    // 1. Without the Game Options overlay, Spyable=no blocks spy entry and
    //    the unit is unbuildable.
    {
        let (mut sim, rules, _owner, spy_house) = fixture(base_ini);
        let enemy_cnst = sim.spawn_object("GACNST", "H0", 20, 20, 0, &rules).unwrap();
        let enemy_tech = sim.spawn_object("GATECH", "H0", 25, 20, 0, &rules).unwrap();
        let _own_weap = sim.spawn_object("GAWEAP", "H1", 10, 10, 0, &rules).unwrap();
        let spy_unit = sim.spawn_object("SPY", "H1", 12, 12, 0, &rules).unwrap();

        assert_eq!(
            infiltrate_action(
                &sim.substrate.entities,
                &sim.interner,
                &sim.house_alliances,
                spy_unit,
                enemy_cnst,
                &rules,
            ),
            InfiltrateAction::None
        );
        assert_eq!(
            infiltrate_action(
                &sim.substrate.entities,
                &sim.interner,
                &sim.house_alliances,
                spy_unit,
                enemy_tech,
                &rules,
            ),
            InfiltrateAction::None
        );
        let quick = rules.object("QUICK").unwrap();
        assert_eq!(
            can_build(
                &sim.substrate.entities,
                &sim.interner,
                &sim.type_tech_levels,
                &sim.production,
                &sim.session,
                &sim.debug_tools,
                &sim.houses,
                &sim.trigger_runtime,
                &sim.ext_modules,
                &rules,
                spy_house,
                quick,
                false,
                false,
            ),
            CanBuild::No
        );
    }

    // 2. With the Stolen Tech overlay merged (two-pass rules load, matching
    //    map additions), spies can enter both buildings and stealing bits 1
    //    and 11 unlocks QUICK.
    let mut scenario_ini = IniFile::from_str("");
    scenario_ini.merge_source_sections(
        &IniFile::from_str(
            "[GACNST]\nSpyable=yes\n\
             [GATECH]\nSpyable=yes\n\
             [QUICK]\nPrerequisite=GAWEAP\nPrerequisite.StolenTechs=1,11\nOwner=H1\n",
        ),
        true,
    );
    let mut layers =
        crate::rules::native_processing::RulesLayerStack::new(IniFile::from_str(base_ini));
    layers.push(
        crate::rules::native_processing::RulesLayerKind::Scenario,
        scenario_ini,
    );
    let rules = RuleSet::from_rules_layers(&layers).unwrap();
    let mut sim = Simulation::new();
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    for (name, human, credits) in [("H0", false, 2000), ("H1", true, 5000)] {
        let id = sim.interner.intern(name);
        sim.houses
            .register(HouseState::new(id, 0, None, human, credits, 10));
    }
    let spy_house = sim.interner.intern("H1");
    sim.session.set_binary_frame_for_test(FRAME);

    let enemy_cnst = sim.spawn_object("GACNST", "H0", 20, 20, 0, &rules).unwrap();
    let enemy_tech = sim.spawn_object("GATECH", "H0", 25, 20, 0, &rules).unwrap();
    let _own_weap = sim.spawn_object("GAWEAP", "H1", 10, 10, 0, &rules).unwrap();
    let spy_unit = sim.spawn_object("SPY", "H1", 12, 12, 0, &rules).unwrap();
    sim.take_sound_events_for_test();
    for house in sim.houses.values_mut() {
        house.take_tech_recheck();
    }

    assert_eq!(
        infiltrate_action(
            &sim.substrate.entities,
            &sim.interner,
            &sim.house_alliances,
            spy_unit,
            enemy_cnst,
            &rules,
        ),
        InfiltrateAction::Spy
    );
    assert_eq!(
        infiltrate_action(
            &sim.substrate.entities,
            &sim.interner,
            &sim.house_alliances,
            spy_unit,
            enemy_tech,
            &rules,
        ),
        InfiltrateAction::Spy
    );

    let quick = rules.object("QUICK").unwrap();
    let quick_buildable = |sim: &Simulation| {
        can_build(
            &sim.substrate.entities,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.production,
            &sim.session,
            &sim.debug_tools,
            &sim.houses,
            &sim.trigger_runtime,
            &sim.ext_modules,
            &rules,
            spy_house,
            quick,
            false,
            false,
        )
    };
    assert_eq!(quick_buildable(&sim), CanBuild::No);

    // First infiltration: Tech Center (bit 1) alone is not enough.
    infiltrate_building(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.sound_events,
        &mut sim.houses,
        &sim.reveal_viewers,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        &mut sim.map.native_allocated_cell_cursor,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &mut sim.super_weapons,
        &sim.trigger_runtime,
        enemy_tech,
        spy_house,
        &rules,
    );
    assert!(sim.houses[&spy_house].tech_recheck_pending());
    sim.houses.get_mut(&spy_house).unwrap().take_tech_recheck();
    assert_eq!(
        effects(&mut sim),
        [InfiltrationEffect::Ares(AresInfiltrationArms {
            tech_stolen: true,
            ..Default::default()
        })]
    );
    assert_eq!(quick_buildable(&sim), CanBuild::No);

    // Second infiltration: Construction Yard (bit 11) completes 1,11 -> buildable!
    infiltrate_building(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.sound_events,
        &mut sim.houses,
        &sim.reveal_viewers,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        &mut sim.map.native_allocated_cell_cursor,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &mut sim.super_weapons,
        &sim.trigger_runtime,
        enemy_cnst,
        spy_house,
        &rules,
    );
    assert!(sim.houses[&spy_house].tech_recheck_pending());
    assert_eq!(
        effects(&mut sim),
        [InfiltrationEffect::Ares(AresInfiltrationArms {
            tech_stolen: true,
            ..Default::default()
        })]
    );
    assert_eq!(quick_buildable(&sim), CanBuild::Yes);
}

/// Extreme multi-bit Ares Stolen Tech case (#6751): unlocking a secret
/// infantry unit requires stealing all four faction Tech Centers
/// (`Prerequisite.StolenTechs=1,2,3,4`) *and* owning all four faction barracks
/// (`[GenericPrerequisites]` `ALLRAX,SOVRAX,YURRAX,FOERAX`) plus `TECH`, with
/// `BuildLimit=1`.
#[test]
fn stolen_tech_infiltration_unlocks_cycom_after_all_four_tech_centers_and_barracks() {
    use crate::sim::production::{CanBuild, can_build};
    use crate::sim::world::world_orders::{InfiltrateAction, infiltrate_action};

    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let base_ini = "[Countries]\n0=H0\n1=H1\n\
         [General]\nPrerequisiteTech=GATECH,NATECHR,YATECH,FACLDP\n\
         [GenericPrerequisites]\n\
         ALLRAX=GAPILE\nSOVRAX=NAHAND\nYURRAX=YABRCK\nFOERAX=FABARR\n\
         [InfantryTypes]\n0=SPY\n1=CYCOM\n\
         [BuildingTypes]\n0=GAPILE\n1=NAHAND\n2=YABRCK\n3=FABARR\n\
         4=GATECH\n5=NATECHR\n6=YATECH\n7=FACLDP\n8=GACNST\n\
         [SPY]\nStrength=100\nInfiltrate=yes\nAgent=yes\n\
         [GAPILE]\nStrength=800\nFactory=InfantryType\nOwner=H0,H1\n\
         [NAHAND]\nStrength=800\nFactory=InfantryType\nOwner=H0,H1\n\
         [YABRCK]\nStrength=800\nFactory=InfantryType\nOwner=H0,H1\n\
         [FABARR]\nStrength=800\nFactory=InfantryType\nOwner=H0,H1\n\
         [GATECH]\nStrength=1000\nSpyable=no\nSpyEffect.Custom=yes\nSpyEffect.StolenTechIndex=1\n\
         [NATECHR]\nStrength=1000\nSpyable=no\nSpyEffect.Custom=yes\nSpyEffect.StolenTechIndex=2\n\
         [YATECH]\nStrength=1000\nSpyable=no\nSpyEffect.Custom=yes\nSpyEffect.StolenTechIndex=3\n\
         [FACLDP]\nStrength=1000\nSpyable=no\nSpyEffect.Custom=yes\nSpyEffect.StolenTechIndex=4\n\
         [GACNST]\nStrength=1000\nSpyable=no\nSpyEffect.Custom=yes\nSpyEffect.StolenTechIndex=11\n\
         [CYCOM]\nStrength=2500\nTechLevel=10\nBuildLimit=1\nCost=2500\n";

    let mut scenario_ini = IniFile::from_str("");
    scenario_ini.merge_source_sections(
        &IniFile::from_str(
            "[GATECH]\nSpyable=yes\n\
             [NATECHR]\nSpyable=yes\n\
             [YATECH]\nSpyable=yes\n\
             [FACLDP]\nSpyable=yes\n\
             [GACNST]\nSpyable=yes\n\
             [CYCOM]\nPrerequisite=ALLRAX,SOVRAX,YURRAX,FOERAX,TECH\n\
             Prerequisite.StolenTechs=1,2,3,4\nOwner=H0,H1\n",
        ),
        true,
    );
    let mut layers =
        crate::rules::native_processing::RulesLayerStack::new(IniFile::from_str(base_ini));
    layers.push(
        crate::rules::native_processing::RulesLayerKind::Scenario,
        scenario_ini,
    );
    let rules = RuleSet::from_rules_layers(&layers).unwrap();
    let mut sim = Simulation::new();
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    for (name, human, credits) in [("H0", false, 2000), ("H1", true, 10000)] {
        let id = sim.interner.intern(name);
        sim.houses
            .register(HouseState::new(id, 0, None, human, credits, 10));
    }
    let spy_house = sim.interner.intern("H1");
    sim.session.set_binary_frame_for_test(FRAME);

    let enemy_gatech = sim.spawn_object("GATECH", "H0", 20, 20, 0, &rules).unwrap();
    let enemy_natechr = sim
        .spawn_object("NATECHR", "H0", 24, 20, 0, &rules)
        .unwrap();
    let enemy_yatech = sim.spawn_object("YATECH", "H0", 28, 20, 0, &rules).unwrap();
    let enemy_facldp = sim.spawn_object("FACLDP", "H0", 32, 20, 0, &rules).unwrap();
    let enemy_gacnst = sim.spawn_object("GACNST", "H0", 36, 20, 0, &rules).unwrap();
    let spy_unit = sim.spawn_object("SPY", "H1", 12, 12, 0, &rules).unwrap();

    // Own 3 of the 4 barracks plus TECH initially (missing FOERAX / FABARR).
    let _own_gpile = sim.spawn_object("GAPILE", "H1", 6, 10, 0, &rules).unwrap();
    let _own_nhand = sim.spawn_object("NAHAND", "H1", 10, 10, 0, &rules).unwrap();
    let _own_ybrck = sim.spawn_object("YABRCK", "H1", 14, 10, 0, &rules).unwrap();
    let _own_tech = sim.spawn_object("GATECH", "H1", 18, 10, 0, &rules).unwrap();

    for target in [
        enemy_gatech,
        enemy_natechr,
        enemy_yatech,
        enemy_facldp,
        enemy_gacnst,
    ] {
        assert_eq!(
            infiltrate_action(
                &sim.substrate.entities,
                &sim.interner,
                &sim.house_alliances,
                spy_unit,
                target,
                &rules,
            ),
            InfiltrateAction::Spy
        );
    }

    let cycom = rules.object("CYCOM").unwrap();
    let cycom_buildable = |sim: &Simulation| {
        can_build(
            &sim.substrate.entities,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.production,
            &sim.session,
            &sim.debug_tools,
            &sim.houses,
            &sim.trigger_runtime,
            &sim.ext_modules,
            &rules,
            spy_house,
            cycom,
            false,
            false,
        )
    };
    let spy_into = |sim: &mut Simulation, building_id: u64| {
        infiltrate_building(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &sim.interner,
            &sim.session,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.sound_events,
            &mut sim.houses,
            &sim.reveal_viewers,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            &mut sim.map.native_allocated_cell_cursor,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &mut sim.super_weapons,
            &sim.trigger_runtime,
            building_id,
            spy_house,
            &rules,
        );
    };

    assert_eq!(cycom_buildable(&sim), CanBuild::No);

    // Stealing 3 of the 4 Tech Centers plus a ConYard (bit 11) is still short of bit 4.
    spy_into(&mut sim, enemy_gatech);
    spy_into(&mut sim, enemy_natechr);
    spy_into(&mut sim, enemy_yatech);
    spy_into(&mut sim, enemy_gacnst);
    assert_eq!(cycom_buildable(&sim), CanBuild::No);

    // Stealing the 4th Tech Center completes bits 1,2,3,4, but missing FABARR still blocks.
    spy_into(&mut sim, enemy_facldp);
    assert_eq!(cycom_buildable(&sim), CanBuild::No);

    // Owning the 4th faction's barracks completes ALLRAX,SOVRAX,YURRAX,FOERAX,TECH -> unlocked!
    let _own_fbarr = sim.spawn_object("FABARR", "H1", 22, 10, 0, &rules).unwrap();
    assert_eq!(cycom_buildable(&sim), CanBuild::Yes);

    // BuildLimit=1 prevents queuing a second Cyborg Commando once one exists.
    let _spawned_cycom = sim.spawn_object("CYCOM", "H1", 8, 14, 0, &rules).unwrap();
    assert_eq!(cycom_buildable(&sim), CanBuild::AtLimit);
}
