//! Phobos `SWTypeExt`'s techno gates: `SW.TechLevel`, `SW.AuxTechnos` and
//! `SW.NegTechnos` (`src/Ext/SWType/SWHelpers.cpp::IsAvailable`). Synthetic
//! Rust regressions over the shared availability owner, not native executable
//! comparisons.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::house_state::HouseState;
use crate::sim::world::intern_rule_type_ids;

const OWNER: &str = "Americans";
const BASE: &str = "[InfantryTypes]\n0=E1\n1=DESO\n[VehicleTypes]\n0=MTNK\n\
[AircraftTypes]\n[BuildingTypes]\n0=GACLAB\n1=NATIVEAUX\n\
[GACLAB]\nStrength=1000\n\
[NATIVEAUX]\nStrength=1000\n\
[E1]\nStrength=100\nSpeed=4\n\
[DESO]\nStrength=100\nSpeed=4\n\
[MTNK]\nStrength=300\nSpeed=6\n\
[SuperWeaponTypes]\n0=GateSpecial\n\
[GateSpecial]\nType=PsychicReveal\nRechargeTime=1\nIsPowered=no\n";
const ART: &str = "[GACLAB]\nFoundation=1x1\n[NATIVEAUX]\nFoundation=1x1\n";
const SW: &str = "GateSpecial";

fn rules_with(extra: &str) -> RuleSet {
    let mut ini = crate::sim::arena_fixture::clear_ground_ini(BASE);
    ini.merge(&IniFile::from_str(extra));
    RuleSet::from_ini_with_fixed_art_for_test(&ini, &IniFile::from_str(ART))
        .expect("rules with the Phobos gates parse")
}

fn world(rules: &RuleSet) -> Simulation {
    let mut sim = Simulation::with_seed(23);
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let owner = sim.interner.intern(OWNER);
    sim.houses
        .register(HouseState::new(owner, 0u8, None, true, 2000, 10));
    construct_house_supers(
        &mut sim.interner,
        &mut sim.native_unique_ids,
        &mut sim.super_weapons,
        sim.session.binary_frame(),
        rules,
        owner,
        false,
    );
    sim.session.game_options_mut_for_test().super_weapons = true;
    sim.map.resolved_terrain = Some(crate::map::resolved_terrain::test_grid(32, 32, |x, y| {
        super::cell_receiver_tests::test_terrain_cell(x, y)
    }));
    sim.set_playfield_bounds_for_test(Some(super::cell_receiver_tests::test_playfield_bounds()));
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    sim
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, name: &str, x: u16) {
    sim.spawn_object_at_height(name, OWNER, x, 10, 0, 0, rules)
        .expect("techno spawns");
}

fn allowed(sim: &Simulation, rules: &RuleSet) -> bool {
    super_weapon_available(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        &sim.super_weapons,
        rules,
        sim.interner.get(OWNER).unwrap(),
        SW,
    )
}

fn recheck(sim: &mut Simulation, rules: &RuleSet, owner: InternedId) {
    sim.recheck_house_tech_tree(owner, rules, &mut Default::default());
    sim.recheck_house_tech_tree(owner, rules, &mut Default::default());
    assert!(!sim.houses[&owner].tech_recheck_pending());
}

fn active(sim: &Simulation, owner: InternedId) -> bool {
    sim.super_weapons[&owner][&sim.interner.get(SW).unwrap()].is_active
}

#[test]
fn phobos_limbo_gates_survive_save_transfer_and_uninit() {
    let rules = rules_with("[GateSpecial]\nSW.NegTechnos=E1\n[GACLAB]\nSuperWeapon=GateSpecial\n");
    let mut sim = world(&rules);
    let other = sim.interner.intern("Other");
    sim.houses
        .register(HouseState::new(other, 1u8, None, true, 2000, 10));
    construct_house_supers(
        &mut sim.interner,
        &mut sim.native_unique_ids,
        &mut sim.super_weapons,
        sim.session.binary_frame(),
        &rules,
        other,
        false,
    );
    let owner = sim.interner.get(OWNER).unwrap();
    spawn(&mut sim, &rules, "GACLAB", 4);
    sim.spawn_object_at_height("GACLAB", "Other", 20, 10, 0, 0, &rules)
        .unwrap();
    let id = sim
        .spawn_object_at_height("E1", OWNER, 12, 10, 0, 0, &rules)
        .unwrap();
    sim.techno_limbo_with_rules(id, &rules);
    sim.techno_limbo_with_rules(id, &rules);
    sim.spawn_from_map(&[], Some(&rules));
    assert!(
        !allowed(&sim, &rules),
        "ordinary and repeated limbo retain one neg techno"
    );
    recheck(&mut sim, &rules, owner);
    recheck(&mut sim, &rules, other);
    assert!(!active(&sim, owner));
    assert!(active(&sim, other));
    let bytes = crate::sim::snapshot::GameSnapshot::save(
        &sim,
        0,
        rules.simulation_config_hash(),
        "phobos-limbo",
        0,
    );
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    restored.map.resolved_terrain = sim.map.resolved_terrain.clone();
    restored.restore_after_snapshot_load().unwrap();
    assert!(!allowed(&restored, &rules));
    restored
        .reveal_constructed_object_at_height(
            id,
            12,
            10,
            0,
            0,
            crate::sim::world::PlacementEvidence::EvaluateMark,
            &rules,
            &mut FrameEffects::default(),
        )
        .unwrap();
    restored.techno_limbo_with_rules(id, &rules);
    restored.change_owner_with_rules(id, other, &rules, None, &mut FrameEffects::default());
    assert!(restored.houses[&owner].tech_recheck_pending());
    assert!(restored.houses[&other].tech_recheck_pending());
    recheck(&mut restored, &rules, owner);
    recheck(&mut restored, &rules, other);
    assert!(active(&restored, owner));
    assert!(!active(&restored, other));
    assert!(
        allowed(&restored, &rules),
        "capture removes the old owner's limbo count"
    );
    assert!(!super_weapon_available(
        &restored.substrate.entities,
        &restored.interner,
        &restored.session,
        &restored.houses,
        &restored.super_weapons,
        &rules,
        other,
        SW
    ));
    restored.uninit_with_rules(id, &rules);
    assert!(
        super_weapon_available(
            &restored.substrate.entities,
            &restored.interner,
            &restored.session,
            &restored.houses,
            &restored.super_weapons,
            &rules,
            other,
            SW
        ),
        "UnInit removes limbo presence before the pending-delete drain"
    );
}

#[test]
fn phobos_limbo_delivery_and_kill_change_virtual_buildings() {
    let rules = rules_with(
        "[SuperWeaponTypes]\n0=DeliverSpecial\n1=KillSpecial\n\
         [DeliverSpecial]\nType=PsychicReveal\nRechargeTime=1\nIsPowered=no\n\
         LimboDelivery.Types=GACLAB\nLimboDelivery.IDs=7\n\
         [KillSpecial]\nType=PsychicReveal\nRechargeTime=1\nIsPowered=no\n\
         LimboKill.AffectsHouse=owner\nLimboKill.IDs=7\n",
    );
    assert!(rules.phobos());
    let mut sim = world(&rules);
    let owner = sim.interner.get(OWNER).unwrap();
    let deliver_id = sim.interner.get("DeliverSpecial").unwrap();
    let deliver = rules.super_weapon("DeliverSpecial").unwrap().clone();
    super::phobos_launch::fire_super_weapon_ext(
        &mut sim,
        &rules,
        owner,
        deliver_id,
        &deliver,
        (5, 5),
        None,
        &mut Default::default(),
        super::fire::LaunchRoute::Engine,
        0,
    );
    assert_eq!(sim.houses[&owner].phobos_limbo_buildings().len(), 1);
    assert_eq!(sim.houses[&owner].phobos_limbo_buildings()[0].limbo_id, 7);
    assert_eq!(
        sim.houses[&owner].phobos_limbo_building_count(sim.interner.get("GACLAB").unwrap()),
        1
    );
    let kill_id = sim.interner.get("KillSpecial").unwrap();
    let kill = rules.super_weapon("KillSpecial").unwrap().clone();
    super::phobos_launch::fire_super_weapon_ext(
        &mut sim,
        &rules,
        owner,
        kill_id,
        &kill,
        (5, 5),
        None,
        &mut Default::default(),
        super::fire::LaunchRoute::Engine,
        0,
    );
    assert!(sim.houses[&owner].phobos_limbo_buildings().is_empty());
}

#[test]
fn phobos_link_grants_and_resets_linked_superweapon() {
    let rules = rules_with(
        "[SuperWeaponTypes]\n0=SourceSpecial\n1=LinkedSpecial\n\
         [SourceSpecial]\nType=PsychicReveal\nRechargeTime=1\nIsPowered=no\n\
         SW.Link=LinkedSpecial\nSW.Link.Grant=yes\nSW.Link.Reset=yes\n\
         [LinkedSpecial]\nType=PsychicReveal\nRechargeTime=100\nIsPowered=no\n",
    );
    assert!(rules.phobos());
    let mut sim = world(&rules);
    let owner = sim.interner.get(OWNER).unwrap();
    let source_id = sim.interner.get("SourceSpecial").unwrap();
    let linked_id = sim.interner.get("LinkedSpecial").unwrap();
    let source = rules.super_weapon("SourceSpecial").unwrap().clone();
    super::phobos_launch::fire_super_weapon_ext(
        &mut sim,
        &rules,
        owner,
        source_id,
        &source,
        (5, 5),
        None,
        &mut Default::default(),
        super::fire::LaunchRoute::Engine,
        0,
    );
    let instance = &sim.super_weapons[&owner][&linked_id];
    assert!(instance.is_active());
    assert!(instance.is_one_time());
    assert!(!instance.is_ready());
}

#[test]
fn phobos_limbo_kill_respects_affects_house_mask() {
    let rules = rules_with(
        "[SuperWeaponTypes]\n0=DeliverSpecial\n1=KillSpecial\n\
         [DeliverSpecial]\nType=PsychicReveal\nRechargeTime=1\nIsPowered=no\n\
         LimboDelivery.Types=GACLAB\nLimboDelivery.IDs=7\n\
         [KillSpecial]\nType=PsychicReveal\nRechargeTime=1\nIsPowered=no\n\
         LimboKill.AffectsHouse=enemies\nLimboKill.IDs=7\n",
    );
    let mut sim = world(&rules);
    let owner = sim.interner.get(OWNER).unwrap();
    let deliver_id = sim.interner.get("DeliverSpecial").unwrap();
    let deliver = rules.super_weapon("DeliverSpecial").unwrap().clone();
    super::phobos_launch::fire_super_weapon_ext(
        &mut sim,
        &rules,
        owner,
        deliver_id,
        &deliver,
        (5, 5),
        None,
        &mut Default::default(),
        super::fire::LaunchRoute::Engine,
        0,
    );
    assert_eq!(sim.houses[&owner].phobos_limbo_buildings().len(), 1);
    let kill_id = sim.interner.get("KillSpecial").unwrap();
    let kill = rules.super_weapon("KillSpecial").unwrap().clone();
    super::phobos_launch::fire_super_weapon_ext(
        &mut sim,
        &rules,
        owner,
        kill_id,
        &kill,
        (5, 5),
        None,
        &mut Default::default(),
        super::fire::LaunchRoute::Engine,
        0,
    );
    assert_eq!(
        sim.houses[&owner].phobos_limbo_buildings().len(),
        1,
        "an enemies-only LimboKill must not remove the firing house's buildings"
    );
}

#[test]
fn phobos_linked_sw_without_action_does_not_notify() {
    let rules = rules_with(
        "[SuperWeaponTypes]\n0=GrantSpecial\n1=RepeatSpecial\n2=LinkedSpecial\n\
         [GrantSpecial]\nType=PsychicReveal\nRechargeTime=1\nIsPowered=no\n\
         SW.Link=LinkedSpecial\nSW.Link.Grant=yes\nSW.Link.Ready=yes\n\
         [RepeatSpecial]\nType=PsychicReveal\nRechargeTime=1\nIsPowered=no\n\
         SW.Link=LinkedSpecial\n\
         [LinkedSpecial]\nType=PsychicReveal\nRechargeTime=100\nIsPowered=no\n",
    );
    let mut sim = world(&rules);
    let owner = sim.interner.get(OWNER).unwrap();
    let linked_id = sim.interner.get("LinkedSpecial").unwrap();
    for name in ["GrantSpecial", "RepeatSpecial"] {
        let source_id = sim.interner.get(name).unwrap();
        let source = rules.super_weapon(name).unwrap().clone();
        super::phobos_launch::fire_super_weapon_ext(
            &mut sim,
            &rules,
            owner,
            source_id,
            &source,
            (5, 5),
            None,
            &mut Default::default(),
            super::fire::LaunchRoute::Engine,
            0,
        );
        if name == "GrantSpecial" {
            assert!(sim.super_weapons[&owner][&linked_id].is_active());
            assert!(sim.super_weapons[&owner][&linked_id].is_ready());
            let _ = sim.take_sound_events_for_test();
        }
    }
    let events = sim.take_sound_events_for_test();
    assert!(
        !events.iter().any(|event| matches!(
            event,
            crate::sim::world::SimSoundEvent::PhobosSuperWeaponLinkedAcquired { .. }
        )),
        "an already-present linked superweapon with no Grant/Ready/Reset must not notify"
    );
    assert!(sim.super_weapons[&owner][&linked_id].is_active());
    assert!(sim.super_weapons[&owner][&linked_id].is_ready());
}

#[test]
fn phobos_sw_next_without_real_launch_clears_readiness_and_keeps_active() {
    let rules = rules_with(
        "[SuperWeaponTypes]\n0=GrantSpecial\n1=NextSpecial\n2=LinkedSpecial\n\
         [GrantSpecial]\nType=PsychicReveal\nRechargeTime=1\nIsPowered=no\n\
         SW.Link=LinkedSpecial\nSW.Link.Grant=yes\nSW.Link.Ready=yes\n\
         [NextSpecial]\nType=PsychicReveal\nRechargeTime=1\nIsPowered=no\n\
         SW.Next=LinkedSpecial\nSW.Next.RealLaunch=no\n\
         [LinkedSpecial]\nType=PsychicReveal\nRechargeTime=100\nIsPowered=no\n",
    );
    let mut sim = world(&rules);
    let owner = sim.interner.get(OWNER).unwrap();
    let linked_id = sim.interner.get("LinkedSpecial").unwrap();
    let grant_id = sim.interner.get("GrantSpecial").unwrap();
    let grant = rules.super_weapon("GrantSpecial").unwrap().clone();
    super::phobos_launch::fire_super_weapon_ext(
        &mut sim,
        &rules,
        owner,
        grant_id,
        &grant,
        (5, 5),
        None,
        &mut Default::default(),
        super::fire::LaunchRoute::Engine,
        0,
    );
    assert!(sim.super_weapons[&owner][&linked_id].is_active());
    assert!(sim.super_weapons[&owner][&linked_id].is_ready());
    let next_id = sim.interner.get("NextSpecial").unwrap();
    let next = rules.super_weapon("NextSpecial").unwrap().clone();
    super::phobos_launch::fire_super_weapon_ext(
        &mut sim,
        &rules,
        owner,
        next_id,
        &next,
        (5, 5),
        None,
        &mut Default::default(),
        super::fire::LaunchRoute::Engine,
        0,
    );
    let instance = &sim.super_weapons[&owner][&linked_id];
    assert!(
        instance.is_active(),
        "a non-RealLaunch SW.Next must not drop or regrant the target's active state"
    );
    assert!(
        !instance.is_ready(),
        "the linked launch's Reset action must clear readiness"
    );
}

#[test]
fn phobos_type_conversion_applies_groups_in_order() {
    let base = BASE.replace("1=DESO\n", "1=DESO\n2=CIV1\n");
    let mut ini = crate::sim::arena_fixture::clear_ground_ini(&base);
    ini.merge(&IniFile::from_str(
        "[CIV1]\nStrength=100\nSpeed=4\n\
         [SuperWeaponTypes]\n0=ConvertSpecial\n\
         [ConvertSpecial]\nType=PsychicReveal\nRechargeTime=1\nIsPowered=no\n\
         Convert0.From=E1\nConvert0.To=DESO\nConvert1.From=DESO\nConvert1.To=CIV1\n",
    ));
    let rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &IniFile::from_str(ART))
        .expect("rules with ordered conversions parse");
    let mut sim = world(&rules);
    let owner = sim.interner.get(OWNER).unwrap();
    let unit = sim
        .spawn_object_at_height("E1", OWNER, 4, 10, 0, 0, &rules)
        .expect("infantry spawns");
    let source_id = sim.interner.get("ConvertSpecial").unwrap();
    let source = rules.super_weapon("ConvertSpecial").unwrap().clone();
    super::phobos_launch::fire_super_weapon_ext(
        &mut sim,
        &rules,
        owner,
        source_id,
        &source,
        (5, 5),
        None,
        &mut Default::default(),
        super::fire::LaunchRoute::Engine,
        0,
    );
    let entity = sim
        .substrate
        .entities
        .get(unit)
        .expect("converted entity remains");
    let converted = sim
        .interner
        .object_type(entity.type_ref(), &rules)
        .map(|object| object.id.clone());
    assert_eq!(
        converted.as_deref(),
        Some("CIV1"),
        "an entity converted by an earlier group must also be converted by a later matching group"
    );
}

fn fire_named(sim: &mut Simulation, rules: &RuleSet, owner: InternedId, name: &str) {
    let sw_id = sim.interner.get(name).unwrap();
    let sw = rules.super_weapon(name).unwrap().clone();
    super::phobos_launch::fire_super_weapon_ext(
        sim,
        rules,
        owner,
        sw_id,
        &sw,
        (5, 5),
        None,
        &mut Default::default(),
        super::fire::LaunchRoute::Engine,
        0,
    );
}

fn type_name(sim: &Simulation, rules: &RuleSet, id: u64) -> String {
    let entity = sim.substrate.entities.get(id).expect("entity exists");
    sim.interner
        .object_type(entity.type_ref(), rules)
        .map(|object| object.id.clone())
        .unwrap_or_default()
}

#[test]
fn phobos_convert_converts_carried_and_garrisoned_infantry_not_the_building() {
    let base = BASE
        .replace(
            "[VehicleTypes]\n0=MTNK\n",
            "[VehicleTypes]\n0=MTNK\n1=APC\n",
        )
        .replace(
            "[BuildingTypes]\n0=GACLAB\n1=NATIVEAUX\n",
            "[BuildingTypes]\n0=GACLAB\n1=NATIVEAUX\n2=BUNKER\n",
        )
        .replace(
            "[E1]\nStrength=100\nSpeed=4\n",
            "[E1]\nStrength=100\nSpeed=4\nSize=1\n",
        )
        .replace(
            "[DESO]\nStrength=100\nSpeed=4\n",
            "[DESO]\nStrength=100\nSpeed=4\nSize=2\n",
        );
    let mut ini = crate::sim::arena_fixture::clear_ground_ini(&base);
    ini.merge(&IniFile::from_str(
        "[SuperWeaponTypes]\n0=ConvertSpecial\n\
         [ConvertSpecial]\nType=PsychicReveal\nRechargeTime=1\nIsPowered=no\n\
         Convert0.From=E1\nConvert0.To=DESO\n\
         Convert1.From=MTNK\nConvert1.To=APC\n\
         [APC]\nStrength=300\nSpeed=6\nPassengers=4\nSizeLimit=6\n\
         [BUNKER]\nStrength=500\nInfantryAbsorb=yes\n",
    ));
    let art = IniFile::from_str(
        "[GACLAB]\nFoundation=1x1\n[NATIVEAUX]\nFoundation=1x1\n[BUNKER]\nFoundation=1x1\n",
    );
    let rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).expect("rules parse");
    assert!(
        rules
            .phobos_super_weapon_metadata("ConvertSpecial")
            .unwrap()
            .convert[0]
            .affects_house
            .intersects(crate::rules::superweapon_targeting::HouseMask::OWNER),
        "Convert defaults to the owner's house"
    );
    let mut sim = world(&rules);
    let owner = sim.interner.get(OWNER).unwrap();
    let carrier = sim
        .spawn_object_at_height("MTNK", OWNER, 4, 10, 0, 0, &rules)
        .expect("carrier spawns");
    let passenger_a = sim
        .spawn_object_at_height("E1", OWNER, 5, 10, 0, 0, &rules)
        .expect("passenger A spawns");
    let passenger_b = sim
        .spawn_object_at_height("E1", OWNER, 6, 10, 0, 0, &rules)
        .expect("passenger B spawns");
    let garrisoned = sim
        .spawn_object_at_height("E1", OWNER, 7, 10, 0, 0, &rules)
        .expect("garrisoned infantry spawns");
    let bunker = sim
        .spawn_object_at_height("BUNKER", OWNER, 8, 10, 0, 0, &rules)
        .expect("bunker spawns");
    {
        use crate::sim::passenger::{PassengerCargo, PassengerRole};
        let mut cargo = PassengerCargo::new(4, 6.0);
        cargo.board_forced_chain(&[(passenger_a, 1.0), (passenger_b, 1.0)]);
        let entities = &mut sim.substrate.entities;
        entities
            .get_mut(carrier)
            .unwrap()
            .set_passenger_role_for_test(PassengerRole::transport(cargo));
        entities
            .get_mut(passenger_a)
            .unwrap()
            .set_passenger_role_for_test(PassengerRole::inside_for_test(carrier, false));
        entities
            .get_mut(passenger_b)
            .unwrap()
            .set_passenger_role_for_test(PassengerRole::inside_for_test(carrier, false));
        entities
            .get_mut(bunker)
            .unwrap()
            .passenger_role_mut()
            .set_occupants_for_test(vec![garrisoned], 0);
        entities
            .get_mut(garrisoned)
            .unwrap()
            .set_passenger_role_for_test(PassengerRole::inside_for_test(bunker, false));
    }
    fire_named(&mut sim, &rules, owner, "ConvertSpecial");
    assert_eq!(type_name(&sim, &rules, passenger_a), "DESO");
    assert_eq!(type_name(&sim, &rules, passenger_b), "DESO");
    assert_eq!(type_name(&sim, &rules, garrisoned), "DESO");
    assert_eq!(type_name(&sim, &rules, carrier), "APC");
    assert_eq!(
        type_name(&sim, &rules, bunker),
        "BUNKER",
        "Convert does not convert the building itself"
    );
    let cargo = sim
        .substrate
        .entities
        .get(carrier)
        .unwrap()
        .passenger_role()
        .cargo()
        .expect("APC remains a transport");
    assert_eq!(cargo.count(), 2);
    assert_eq!(
        cargo.total_size(),
        4,
        "passenger sizes follow the new DESO type"
    );
    assert!(
        cargo.passenger_sizes().iter().all(|&size| size == 2.0),
        "both carried E1 sizes are refreshed to DESO Size=2"
    );
}

#[test]
fn phobos_limbo_providers_prerequisites_and_build_limit_survive_kill_special() {
    let rules = rules_with(
        "[General]\nAISuperWeaponDelay=10\n\
         [BuildingTypes]\n2=ALLIN\n\
         [ALLIN]\nStrength=1000\nCost=100\nTechLevel=1\n\
         FactoryPlant=yes\nUnitsCostBonus=0.5\nOrePurifier=yes\nSpySat=yes\nBuildLimit=1\n\
         [VehicleTypes]\n1=Q\n\
         [Q]\nStrength=100\nSpeed=5\nCost=100\nTechLevel=1\nPrerequisite=ALLIN\n\
         [SuperWeaponTypes]\n0=DeliverSpecial\n1=KillSpecial\n\
         [DeliverSpecial]\nType=PsychicReveal\nRechargeTime=1\nIsPowered=no\n\
         LimboDelivery.Types=ALLIN\nLimboDelivery.IDs=7\n\
         [KillSpecial]\nType=PsychicReveal\nRechargeTime=1\nIsPowered=no\n\
         LimboKill.AffectsHouse=owner\nLimboKill.IDs=7\n",
    );
    assert!(rules.phobos());
    let mut sim = world(&rules);
    let owner = sim.interner.get(OWNER).unwrap();
    let can_build = |sim: &Simulation, name: &str| {
        crate::sim::production::can_build(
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
            owner,
            rules.object(name).unwrap(),
            false,
            true,
        )
    };
    assert_eq!(can_build(&sim, "Q"), crate::sim::production::CanBuild::No);
    assert_eq!(
        can_build(&sim, "ALLIN"),
        crate::sim::production::CanBuild::Yes
    );
    assert_eq!(
        crate::sim::miner::miner_system::effective_purifier_count(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            &rules,
            owner,
        ),
        0
    );
    assert!(
        !crate::sim::world::sim_frame_upkeep::house_has_spy_sat_provider(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            owner,
            &rules,
            None,
        )
    );
    fire_named(&mut sim, &rules, owner, "DeliverSpecial");
    assert_eq!(sim.houses[&owner].phobos_limbo_buildings().len(), 1);
    let factors = sim.houses[&owner]
        .base_projection()
        .factory_plant_factors()
        .map(crate::util::native_x87::NativeF32Bits::bits);
    assert!(
        factors.contains(&0.5f32.to_bits()),
        "Limbo FactoryPlant contributes UnitsCostBonus to the house cost factors"
    );
    assert_eq!(
        crate::sim::miner::miner_system::effective_purifier_count(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            &rules,
            owner,
        ),
        1
    );
    assert!(
        crate::sim::world::sim_frame_upkeep::house_has_spy_sat_provider(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            owner,
            &rules,
            None,
        )
    );
    assert_eq!(can_build(&sim, "Q"), crate::sim::production::CanBuild::Yes);
    assert_eq!(
        can_build(&sim, "ALLIN"),
        crate::sim::production::CanBuild::AtLimit,
        "BuildLimit counts the limbo building"
    );
    fire_named(&mut sim, &rules, owner, "KillSpecial");
    assert!(sim.houses[&owner].phobos_limbo_buildings().is_empty());
    let factors = sim.houses[&owner]
        .base_projection()
        .factory_plant_factors()
        .map(crate::util::native_x87::NativeF32Bits::bits);
    assert!(factors.iter().all(|&bits| bits == 1.0f32.to_bits()));
    assert_eq!(
        crate::sim::miner::miner_system::effective_purifier_count(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            &rules,
            owner,
        ),
        0
    );
    assert_eq!(can_build(&sim, "Q"), crate::sim::production::CanBuild::No);
}

#[test]
fn phobos_limbo_keep_alive_holds_house_until_killed() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules_with(
        "[General]\nAres=yes\nDegrade.Enabled=no\nAISuperWeaponDelay=10\n\
         [BuildingTypes]\n2=KEEP\n\
         [KEEP]\nStrength=1000\n\
         [SuperWeaponTypes]\n0=DeliverSpecial\n1=KillSpecial\n\
         [DeliverSpecial]\nType=PsychicReveal\nRechargeTime=1\nIsPowered=no\n\
         LimboDelivery.Types=KEEP\nLimboDelivery.IDs=9\n\
         [KillSpecial]\nType=PsychicReveal\nRechargeTime=1\nIsPowered=no\n\
         LimboKill.AffectsHouse=owner\nLimboKill.IDs=9\n",
    );
    assert!(rules.ares_form() && rules.phobos());
    let mut sim = world(&rules);
    let owner = sim.interner.get(OWNER).unwrap();
    assert!(crate::sim::world::house_holds_nothing(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        owner,
        &rules,
    ));
    fire_named(&mut sim, &rules, owner, "DeliverSpecial");
    assert!(!crate::sim::world::house_holds_nothing(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        owner,
        &rules,
    ));
    fire_named(&mut sim, &rules, owner, "KillSpecial");
    assert!(crate::sim::world::house_holds_nothing(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        owner,
        &rules,
    ));
}

#[test]
fn phobos_emp_weapon_index_selects_weapon_and_cleans_stale_suspension() {
    let rules = rules_with(
        "[General]\nAISuperWeaponDelay=10\n\
         [WeaponTypes]\n0=SHORT\n1=LONG\n\
         [SHORT]\nDamage=10\nROF=100\nRange=2\n\
         [LONG]\nDamage=10\nROF=100\nRange=6\n\
         [GACLAB]\nStrength=1000\nSuperWeapon=EMP1\nPrimary=SHORT\nSecondary=LONG\nLandTargeting=2\n\
         [SuperWeaponTypes]\n0=EMP1\n1=EMP2\n2=GateSpecial\n\
         [EMP1]\nType=EMPulse\nRechargeTime=1\nIsPowered=no\n\
         EMPulse.WeaponIndex=-1\nEMPulse.SuspendOthers=yes\n\
         [EMP2]\nType=EMPulse\nRechargeTime=1\nIsPowered=no\n",
    );
    assert!(rules.phobos());
    let mut sim = world(&rules);
    let owner = sim.interner.get(OWNER).unwrap();
    let firer = sim
        .spawn_object_at_height("GACLAB", OWNER, 5, 5, 0, 0, &rules)
        .expect("EMP cannon spawns");
    sim.houses.get_mut(&owner).unwrap().aim_emp_cannons((9, 5));
    let emp1_id = sim.interner.get("EMP1").unwrap();
    let firing_index = rules
        .super_weapon_order
        .iter()
        .position(|name| name == "EMP1")
        .expect("EMP1 in order") as i32;
    assert_eq!(
        super::phobos_launch::emp_weapon_index(&rules, firing_index),
        -1
    );
    let slot = crate::sim::world::techno_ai::emp_weapon_slot_for(
        &sim.substrate.entities,
        &sim.substrate.occupancy,
        &sim.interner,
        &sim.house_alliances,
        &sim.session,
        sim.map.overlay_grid.as_ref(),
        sim.map.resolved_terrain.as_ref(),
        &sim.terrain_objects,
        &rules,
        firer,
        firing_index,
        (5, 5),
    );
    assert_eq!(
        slot, 1,
        "a negative WeaponIndex runs SelectWeapon against the EMP target"
    );
    assert!(sim.super_weapons[&owner][&emp1_id].is_active == false);
    let emp2_id = sim.interner.get("EMP2").unwrap();
    sim.super_weapons
        .instance_mut(&owner, &emp2_id)
        .expect("EMP2 instance exists")
        .is_suspended = true;
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .add_phobos_suspended_empulse(firing_index, vec![1]);
    super::tick_house_superweapon_instances(&mut sim, &rules, owner, &mut Default::default());
    assert!(
        sim.houses[&owner]
            .phobos_suspended_empulse_entries()
            .is_empty()
    );
    assert!(
        !sim.super_weapons[&owner][&emp2_id].is_suspended,
        "a suspension whose firing structure died is released on the next house tick"
    );
}
