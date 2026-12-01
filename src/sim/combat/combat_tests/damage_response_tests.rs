//! Receiver responses to a hit: Building attack frames, the protected-Techno
//! response, infantry scatter and fear, berserk targeting and the hostile
//! Building hit latch for AI repair.

use super::*;

fn gsi_04_05_attack_frame_rules() -> RuleSet {
    let ini = IniFile::from_str(
        "[VehicleTypes]\n0=SOURCE\n1=PROTECTED\n\
         [BuildingTypes]\n0=NORMAL\n1=MOD1X1\n2=STOCK2X2\n3=SELFNO\n4=SELFYES\n5=IMMUNE\n6=PROTECTEDBLDG\n\
         [Warheads]\n0=HITWH\n1=SELFWH\n\
         [SOURCE]\nStrength=100\nArmor=heavy\n\
         [PROTECTED]\nStrength=100\nArmor=heavy\nToProtect=yes\n\
         [NORMAL]\nStrength=100\nArmor=wood\n\
         [MOD1X1]\nStrength=100\nArmor=wood\nUndeploysInto=MODUNIT\n\
         [STOCK2X2]\nStrength=100\nArmor=wood\nUndeploysInto=MODUNIT\n\
         [SELFNO]\nStrength=100\nArmor=wood\nDamageSelf=no\n\
         [SELFYES]\nStrength=100\nArmor=wood\nDamageSelf=yes\n\
         [IMMUNE]\nStrength=100\nArmor=wood\nImmune=yes\n\
         [PROTECTEDBLDG]\nStrength=100\nArmor=wood\nToProtect=yes\n\
         [HITWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [SELFWH]\nAllowDamageOnSelf=yes\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    );
    let art = IniFile::from_str(
        "[NORMAL]\nFoundation=2x2\n\
         [MOD1X1]\nFoundation=1x1\n\
         [STOCK2X2]\nFoundation=2x2\n\
         [SELFNO]\nFoundation=2x2\n\
         [SELFYES]\nFoundation=2x2\n\
         [IMMUNE]\nFoundation=2x2\n\
         [PROTECTEDBLDG]\nFoundation=2x2\n",
    );
    RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).expect("House attack-frame rules parse")
}

#[test]
fn gsi_04_05_building_attack_frame_prelude_obeys_object_and_type_gates() {
    let rules = gsi_04_05_attack_frame_rules();
    let mut entities = EntityStore::new();
    entities.insert(make_entity_owned(1, "SOURCE", 4, 4, 100, "Enemy"));
    for (id, type_name) in [
        (2, "NORMAL"),
        (3, "MOD1X1"),
        (4, "STOCK2X2"),
        (5, "SELFNO"),
        (6, "SELFYES"),
    ] {
        let mut target = make_entity_owned(id, type_name, id as u16 + 3, 4, 100, "Victim");
        target.set_category_for_test(EntityCategory::Structure);
        entities.insert(target);
    }
    let mut unit_target = make_entity_owned(7, "SOURCE", 10, 4, 100, "Victim");
    unit_target.set_category_for_test(EntityCategory::Unit);
    entities.insert(unit_target);
    entities.insert(make_entity_owned(8, "SOURCE", 11, 4, 100, "Victim"));
    let mut dead_target = make_entity_owned(9, "NORMAL", 12, 4, 0, "Victim");
    dead_target.set_category_for_test(EntityCategory::Structure);
    entities.insert(dead_target);

    let mut interner = test_interner();
    let victim_owner = interner.intern("Victim");
    let source_owner = interner.intern("Enemy");
    let wh = interner.intern("HITWH");
    let mut houses = computer_houses(&[victim_owner]);
    let frame = |houses: &crate::sim::houses::Houses| {
        houses[&victim_owner]
            .strategy_emergency()
            .last_building_attack_frame()
    };

    let event = EntityDamageEvent::area(2, -7, 0, 1, Some(source_owner), wh);
    assert_eq!(
        apply_building_receive_prelude(&event, &entities, &rules, &interner, &mut houses, 41),
        BuildingReceivePrelude::Respond
    );
    assert_eq!(
        frame(&houses),
        41,
        "negative damage still records the frame"
    );

    let event = EntityDamageEvent::area(2, 0, 0, 1, Some(victim_owner), wh);
    assert_eq!(
        apply_building_receive_prelude(&event, &entities, &rules, &interner, &mut houses, 42),
        BuildingReceivePrelude::Respond
    );
    assert_eq!(frame(&houses), 42, "alliance and zero damage are not gates");

    let null_attacker = EntityDamageEvent::area(2, 10, 0, RAD_NO_ATTACKER, Some(source_owner), wh);
    assert_eq!(
        apply_building_receive_prelude(
            &null_attacker,
            &entities,
            &rules,
            &interner,
            &mut houses,
            43,
        ),
        BuildingReceivePrelude::Continue,
        "0x0044227E skips the +0x54DC write and RespondToBaseAttack too"
    );
    assert_eq!(
        frame(&houses),
        42,
        "source House cannot replace a null object"
    );

    let removed_attacker = EntityDamageEvent::area(2, 10, 0, 999, None, wh);
    apply_building_receive_prelude(
        &removed_attacker,
        &entities,
        &rules,
        &interner,
        &mut houses,
        43,
    );
    assert_eq!(
        frame(&houses),
        43,
        "the retained non-null object argument does not require a live lookup"
    );

    let no_source_house = EntityDamageEvent::area(2, 10, 0, 1, None, wh);
    apply_building_receive_prelude(
        &no_source_house,
        &entities,
        &rules,
        &interner,
        &mut houses,
        44,
    );
    assert_eq!(
        frame(&houses),
        44,
        "source House is not required for the write"
    );

    let allied = EntityDamageEvent::area(2, 10, 0, 8, Some(victim_owner), wh);
    apply_building_receive_prelude(&allied, &entities, &rules, &interner, &mut houses, 45);
    assert_eq!(
        frame(&houses),
        45,
        "a distinct attacker owned by the victim House still writes"
    );

    let modded_skip = EntityDamageEvent::area(3, 10, 0, 1, Some(source_owner), wh);
    assert_eq!(
        apply_building_receive_prelude(&modded_skip, &entities, &rules, &interner, &mut houses, 46),
        BuildingReceivePrelude::Continue,
        "the vtable +0x80 skip covers +0x54DC and RespondToBaseAttack"
    );
    assert_eq!(
        frame(&houses),
        45,
        "a 1x1 undeployer takes vtable +0x80 skip"
    );

    let stock_shape = EntityDamageEvent::area(4, 10, 0, 1, Some(source_owner), wh);
    apply_building_receive_prelude(&stock_shape, &entities, &rules, &interner, &mut houses, 47);
    assert_eq!(
        frame(&houses),
        47,
        "larger retail-shaped undeployer records"
    );

    let already_dead = EntityDamageEvent::area(9, 10, 0, 1, Some(source_owner), wh);
    apply_building_receive_prelude(&already_dead, &entities, &rules, &interner, &mut houses, 48);
    assert_eq!(frame(&houses), 48, "Health zero is later than this prelude");

    let self_no = EntityDamageEvent::area(5, 10, 0, 5, Some(victim_owner), wh);
    assert_eq!(
        apply_building_receive_prelude(&self_no, &entities, &rules, &interner, &mut houses, 49,),
        BuildingReceivePrelude::ReturnZero
    );
    assert_eq!(frame(&houses), 48);

    let self_yes = EntityDamageEvent::area(6, 10, 0, 6, Some(victim_owner), wh);
    assert_eq!(
        apply_building_receive_prelude(
            &self_yes,
            &entities,
            &rules,
            &interner,
            &mut houses,
            0x1_8000_0001,
        ),
        BuildingReceivePrelude::Respond
    );
    assert_eq!(
        frame(&houses),
        i32::MIN + 1,
        "native stores the raw low dword"
    );

    let unit = EntityDamageEvent::area(7, 10, 0, 1, Some(source_owner), wh);
    apply_building_receive_prelude(&unit, &entities, &rules, &interner, &mut houses, 47);
    assert_eq!(frame(&houses), i32::MIN + 1, "the wrapper is Building-only");

    // Phobos `BuildingClass_ReceiveDamage_DamageSelf @ 0x0044224F` skips the
    // `0x00442262` self return when the warhead admits the firer.
    #[cfg(feature = "phobos")]
    {
        let allow_wh = interner.intern("SELFWH");
        let allow_self = EntityDamageEvent::area(5, 10, 0, 5, Some(victim_owner), allow_wh);
        assert_eq!(
            apply_building_receive_prelude(
                &allow_self,
                &entities,
                &rules,
                &interner,
                &mut houses,
                50,
            ),
            BuildingReceivePrelude::Respond,
            "DamageSelf=no building admits its own AllowDamageOnSelf warhead"
        );
    }
}

#[test]
fn gsi_04_05_building_attack_frame_precedes_immune_receiver_exit() {
    let rules = gsi_04_05_attack_frame_rules();
    let mut entities = EntityStore::new();
    entities.insert(make_entity_owned(1, "SOURCE", 4, 4, 100, "Enemy"));
    let mut target = make_entity_owned(2, "IMMUNE", 5, 4, 100, "Victim");
    target.set_category_for_test(EntityCategory::Structure);
    entities.insert(target);
    let mut interner = test_interner();
    let victim_owner = interner.intern("Victim");
    let source_owner = interner.intern("Enemy");
    let wh = interner.intern("HITWH");
    let mut houses = computer_houses(&[victim_owner, source_owner]);
    let mut trace_hook = FixtureTrace::default();

    commit_hits(
        &[EntityDamageEvent::area(2, 10, 0, 1, Some(source_owner), wh)],
        &mut entities,
        &rules,
        &mut interner,
        &mut houses,
        77,
        Some(&mut trace_hook),
    );

    assert_eq!(entities.get(2).unwrap().health.current(), 100);
    assert_eq!(
        trace_hook.entries,
        vec![BaseDefenseResponseTraceEntry {
            site: BaseDefenseResponseCallSite::BuildingPrelude,
            victim_id: 2,
            health: 100,
            last_attacker_house_index: 1,
        }],
        "Building response runs after the attacker-House index write and before immunity"
    );
    assert_eq!(
        houses[&victim_owner]
            .strategy_emergency()
            .last_building_attack_frame(),
        77,
        "the House write happens before ObjectClass immunity rejects damage"
    );
}

/// `0x00442358..0x004423A0`: a `LaserFence=` Building returns 0 before
/// Techno damage unless ignoreDefenses is set. Dormant in retail.
#[test]
fn laser_fence_building_returns_before_techno_damage_without_ignore_defenses() {
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[VehicleTypes]\n0=SOURCE\n[BuildingTypes]\n0=FENCE\n[Warheads]\n0=HITWH\n\
             [SOURCE]\nStrength=100\nArmor=heavy\n\
             [FENCE]\nStrength=100\nArmor=wood\nLaserFence=yes\n\
             [HITWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        ),
        &IniFile::from_str("[FENCE]\nFoundation=1x1\n"),
    )
    .expect("LaserFence rules parse");
    assert!(rules.object("FENCE").unwrap().laser_fence);
    let mut entities = EntityStore::new();
    entities.insert(make_entity_owned(1, "SOURCE", 4, 4, 100, "Enemy"));
    let mut fence = make_entity_owned(2, "FENCE", 5, 4, 100, "Victim");
    fence.set_category_for_test(EntityCategory::Structure);
    entities.insert(fence);
    let mut interner = test_interner();
    let victim_owner = interner.intern("Victim");
    let source_owner = interner.intern("Enemy");
    let wh = interner.intern("HITWH");
    let mut houses = computer_houses(&[victim_owner, source_owner]);

    commit_hits(
        &[EntityDamageEvent::area(2, 10, 0, 1, Some(source_owner), wh)],
        &mut entities,
        &rules,
        &mut interner,
        &mut houses,
        70,
        None,
    );
    assert_eq!(entities.get(2).unwrap().health.current(), 100);
    assert_eq!(
        houses[&victim_owner]
            .strategy_emergency()
            .last_building_attack_frame(),
        70,
        "the attacker bookkeeping precedes the gate"
    );

    commit_hits(
        &[EntityDamageEvent::direct_receiver(
            2,
            10,
            0,
            1,
            Some(source_owner),
            wh,
            ReceiverCallFlags {
                ignore_defenses: true,
                arg6: false,
            },
        )],
        &mut entities,
        &rules,
        &mut interner,
        &mut houses,
        71,
        None,
    );
    assert_eq!(entities.get(2).unwrap().health.current(), 90);
}

/// The protected-Techno call is the tail of result 1's own arm (switch
/// `0x00702D24` entry 1, `0x007027AE..0x007027EE`): a hit that crosses into
/// yellow or red, or kills, never reaches it (#1422). Nor does a result-1
/// hit on an object whose owner a human controls (`0x0050B730` at
/// `0x007027D2`): in GameMode 0 that includes a `PlayerControl=` house.
#[test]
fn gsi_04_05_protected_techno_response_runs_only_on_result_one() {
    let rules = gsi_04_05_attack_frame_rules();
    let mut entities = EntityStore::new();
    entities.insert(make_entity_owned(1, "SOURCE", 4, 4, 100, "Enemy"));
    for id in 2..=6 {
        let owner = if id == 6 { "Ally" } else { "Victim" };
        let mut victim = make_entity_owned(id, "PROTECTED", id as u16 + 3, 4, 100, owner);
        // A survivor's scatter tail asks its locomotor whether it moves.
        victim.locomotor = Some(
            crate::sim::movement::locomotor::LocomotorState::for_test_kind(
                crate::rules::locomotor_type::LocomotorKind::Drive,
            ),
        );
        entities.insert(victim);
    }
    let mut interner = test_interner();
    let victim_owner = interner.intern("Victim");
    let ally_owner = interner.intern("Ally");
    let source_owner = interner.intern("Enemy");
    let wh = interner.intern("HITWH");
    let mut ally = HouseState::new(ally_owner, 0, None, false, 0, 10);
    ally.set_player_control_for_test(true);
    let mut houses = [
        HouseState::new(victim_owner, 0, None, false, 0, 10),
        ally,
        HouseState::new(source_owner, 1, None, false, 0, 10),
    ]
    .into_iter()
    .collect::<crate::sim::houses::Houses>();
    let mut trace_hook = FixtureTrace::default();

    // Result 1, a yellow crossing, a red crossing, a kill, and result 1 on
    // the PlayerControl house's object.
    commit_hits(
        &[
            EntityDamageEvent::area(2, 10, 0, 1, Some(source_owner), wh),
            EntityDamageEvent::area(3, 60, 0, 1, Some(source_owner), wh),
            EntityDamageEvent::area(4, 80, 0, 1, Some(source_owner), wh),
            EntityDamageEvent::area(5, 100, 0, 1, Some(source_owner), wh),
            EntityDamageEvent::area(6, 10, 0, 1, Some(source_owner), wh),
        ],
        &mut entities,
        &rules,
        &mut interner,
        &mut houses,
        91,
        Some(&mut trace_hook),
    );

    assert_eq!(
        trace_hook.entries,
        vec![BaseDefenseResponseTraceEntry {
            site: BaseDefenseResponseCallSite::ProtectedTechno,
            victim_id: 2,
            health: 90,
            last_attacker_house_index: -1,
        }],
        "only the computer's result-1 hit reaches the protected-Techno call"
    );
    let health = |id| entities.get(id).map_or(0, |entity| entity.health.current());
    assert_eq!(
        [health(2), health(3), health(4), health(5), health(6)],
        [90, 40, 20, 0, 90]
    );
}

/// A hit without a source takes `TechnoClass::ReceiveDamage`'s refused
/// scatter arm (`ShouldRetaliate` answers 0; `0x00702BFE`): a computer's
/// guarding man scatters at once (`Scatter(null, 1, 0)`, whose null arm
/// spends a Scenario draw), a human's rookie does not. Either way
/// InfantryClass then skips its source Scatter and takes the fear ladder
/// (`0x00518C47`): 12 at 90% health, not the source latch's 100.
#[test]
fn sourceless_infantry_hit_takes_the_refused_scatter_arm_and_the_fear_ladder() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n0=GI\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
         [Warheads]\n0=HITWH\n[GI]\nStrength=100\nArmor=none\n\
         [HITWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap();
    for human in [false, true] {
        let mut victim = make_infantry_entity(2, "GI", 5, 5, 100);
        victim.locomotor = Some(
            crate::sim::movement::locomotor::LocomotorState::for_test_kind(
                crate::rules::locomotor_type::LocomotorKind::Walk,
            ),
        );
        set_mission(&mut victim, MissionType::Guard, MissionId::NONE);
        let mut entities = EntityStore::new();
        entities.insert(victim);
        let mut interner = test_interner();
        let owner = interner.intern("Test");
        let wh = interner.intern("HITWH");
        let mut houses = [HouseState::new(owner, 0, None, human, 0, 10)]
            .into_iter()
            .collect::<crate::sim::houses::Houses>();
        let mut main_rng = SimRng::new(5);
        let mut scenario_rng = SimRng::new(7);
        let scenario_before = scenario_rng.state();

        let _ = commit_damage_events(
            &[EntityDamageEvent::area(2, 10, 0, RAD_NO_ATTACKER, None, wh)],
            &mut entities,
            &mut OccupancyGrid::new(),
            &rules,
            &mut interner,
            &mut houses,
            &HouseAllianceMap::new(),
            &mut main_rng,
            &mut scenario_rng,
            &mut Vec::new(),
            None,
            None,
            None,
            40,
            &mut None,
            &mut None,
        );

        let victim = entities.get(2).unwrap();
        assert_eq!(victim.health.current(), 90);
        assert_eq!(
            victim.infantry.as_ref().unwrap().fear_level(),
            12,
            "human={human}"
        );
        assert_eq!(
            scenario_rng.state() != scenario_before,
            !human,
            "human={human}"
        );
    }
}

/// Through the frame's object AI: a berserk computer GI's time runs down one
/// per frame (`0x006F9F0D`), and in the frame it ends the GI calms down and
/// queues Hunt.
#[test]
fn retail_berserk_gi_calms_down_in_the_frame_its_time_ends() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
        return;
    };
    let mut sim = Simulation::with_seed(0x5CA7);
    let grid = crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
    let owner = sim.interner.intern("Russians");
    register_computer_houses(&mut sim.houses, &[owner]);
    let gi = sim
        .spawn_object("E1", "Russians", 10, 10, 0, &rules)
        .unwrap();
    let berserk = |active, timer| crate::sim::combat::BerserkState::for_test(active, timer);
    sim.substrate.entities.get_mut(gi).unwrap().berserk = berserk(true, 2);
    let frame = |sim: &mut Simulation| {
        sim.advance_tick(&[], Some(&rules), Some(&grid), None, 33);
        let gi = sim.substrate.entities.get(gi).unwrap();
        (
            gi.berserk,
            gi.mission
                .queued()
                .known()
                .or_else(|| gi.mission.current().known()),
        )
    };
    assert_eq!(frame(&mut sim).0, berserk(true, 1));
    assert_eq!(
        frame(&mut sim),
        (berserk(false, 0), Some(MissionType::Hunt))
    );
}

#[test]
fn gsi_04_05_building_self_damage_return_zero_stops_receiver_commit() {
    let rules = gsi_04_05_attack_frame_rules();
    let mut entities = EntityStore::new();
    let mut target = make_entity_owned(5, "SELFNO", 5, 4, 100, "Victim");
    target.set_category_for_test(EntityCategory::Structure);
    entities.insert(target);
    let mut interner = test_interner();
    let victim_owner = interner.intern("Victim");
    let wh = interner.intern("HITWH");
    let mut houses = computer_houses(&[victim_owner]);
    commit_hits(
        &[EntityDamageEvent::direct_receiver(
            5,
            10,
            0,
            5,
            Some(victim_owner),
            wh,
            ReceiverCallFlags {
                ignore_defenses: false,
                arg6: false,
            },
        )],
        &mut entities,
        &rules,
        &mut interner,
        &mut houses,
        88,
        None,
    );

    assert_eq!(entities.get(5).unwrap().health.current(), 100);
    assert_eq!(
        houses[&victim_owner]
            .strategy_emergency()
            .last_building_attack_frame(),
        0
    );
}
