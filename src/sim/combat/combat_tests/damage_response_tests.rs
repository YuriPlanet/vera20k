//! Receiver responses to a hit: Building attack frames, the protected-Techno
//! response, infantry scatter and fear, berserk targeting and the hostile
//! Building hit latch for AI repair.

use super::*;
use crate::sim::world::greatest_threat_represented;

fn gsi_04_05_attack_frame_rules() -> RuleSet {
    gsi_04_05_attack_frame_rules_with_general("")
}

fn gsi_04_05_attack_frame_rules_with_general(general: &str) -> RuleSet {
    let general_section = if general.is_empty() {
        String::new()
    } else {
        format!("[General]\n{general}\n")
    };
    let ini = IniFile::from_str(&format!(
        "{general_section}[VehicleTypes]\n0=SOURCE\n1=PROTECTED\n\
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
         [SELFWH]\nAllowDamageOnSelf=yes\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
    ));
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
    insert_live(
        &mut entities,
        make_entity_owned(1, "SOURCE", 4, 4, 100, "Enemy"),
    );
    for (id, type_name) in [
        (2, "NORMAL"),
        (3, "MOD1X1"),
        (4, "STOCK2X2"),
        (5, "SELFNO"),
        (6, "SELFYES"),
    ] {
        let mut target = make_entity_owned(id, type_name, id as u16 + 3, 4, 100, "Victim");
        target.set_category_for_test(EntityCategory::Structure);
        insert_live(&mut entities, target);
    }
    let mut unit_target = make_entity_owned(7, "SOURCE", 10, 4, 100, "Victim");
    unit_target.set_category_for_test(EntityCategory::Unit);
    insert_live(&mut entities, unit_target);
    insert_live(
        &mut entities,
        make_entity_owned(8, "SOURCE", 11, 4, 100, "Victim"),
    );
    let mut dead_target = make_entity_owned(9, "NORMAL", 12, 4, 0, "Victim");
    dead_target.set_category_for_test(EntityCategory::Structure);
    insert_live(&mut entities, dead_target);

    let mut interner = test_interner();
    let victim_owner = interner.intern("Victim");
    let source_owner = interner.intern("Enemy");
    let wh = interner.intern("HITWH");
    let mut houses = computer_houses(&[victim_owner]);
    let alliances = crate::sim::house_diplomacy::HouseAlliances::default();
    let frame = |houses: &crate::sim::houses::Houses| {
        houses[&victim_owner]
            .strategy_emergency()
            .last_building_attack_frame()
    };

    let event = EntityDamageEvent::area(2, -7, 0, 1, Some(source_owner), wh);
    assert_eq!(
        apply_building_receive_prelude(
            &event,
            &entities,
            &rules,
            &interner,
            &alliances,
            &mut houses,
            41
        ),
        BuildingReceivePrelude::Respond
    );
    assert_eq!(
        frame(&houses),
        41,
        "negative damage still records the frame"
    );

    let event = EntityDamageEvent::area(2, 0, 0, 1, Some(victim_owner), wh);
    assert_eq!(
        apply_building_receive_prelude(
            &event,
            &entities,
            &rules,
            &interner,
            &alliances,
            &mut houses,
            42
        ),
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
            &alliances,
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
        &alliances,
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
        &alliances,
        &mut houses,
        44,
    );
    assert_eq!(
        frame(&houses),
        44,
        "source House is not required for the write"
    );

    let allied = EntityDamageEvent::area(2, 10, 0, 8, Some(victim_owner), wh);
    apply_building_receive_prelude(
        &allied,
        &entities,
        &rules,
        &interner,
        &alliances,
        &mut houses,
        45,
    );
    assert_eq!(
        frame(&houses),
        45,
        "a distinct attacker owned by the victim House still writes"
    );

    let modded_skip = EntityDamageEvent::area(3, 10, 0, 1, Some(source_owner), wh);
    assert_eq!(
        apply_building_receive_prelude(
            &modded_skip,
            &entities,
            &rules,
            &interner,
            &alliances,
            &mut houses,
            46
        ),
        BuildingReceivePrelude::Continue,
        "the vtable +0x80 skip covers +0x54DC and RespondToBaseAttack"
    );
    assert_eq!(
        frame(&houses),
        45,
        "a 1x1 undeployer takes vtable +0x80 skip"
    );

    let stock_shape = EntityDamageEvent::area(4, 10, 0, 1, Some(source_owner), wh);
    apply_building_receive_prelude(
        &stock_shape,
        &entities,
        &rules,
        &interner,
        &alliances,
        &mut houses,
        47,
    );
    assert_eq!(
        frame(&houses),
        47,
        "larger retail-shaped undeployer records"
    );

    let already_dead = EntityDamageEvent::area(9, 10, 0, 1, Some(source_owner), wh);
    apply_building_receive_prelude(
        &already_dead,
        &entities,
        &rules,
        &interner,
        &alliances,
        &mut houses,
        48,
    );
    assert_eq!(frame(&houses), 48, "Health zero is later than this prelude");

    let self_no = EntityDamageEvent::area(5, 10, 0, 5, Some(victim_owner), wh);
    assert_eq!(
        apply_building_receive_prelude(
            &self_no,
            &entities,
            &rules,
            &interner,
            &alliances,
            &mut houses,
            49,
        ),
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
            &alliances,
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
    apply_building_receive_prelude(
        &unit,
        &entities,
        &rules,
        &interner,
        &alliances,
        &mut houses,
        47,
    );
    assert_eq!(frame(&houses), i32::MIN + 1, "the wrapper is Building-only");

    // Phobos `BuildingClass_ReceiveDamage_DamageSelf @ 0x0044224F` skips the
    // `0x00442262` self return when the warhead admits the firer. The
    // `SELFWH` key also turns Phobos on for this fixture.
    let allow_wh = interner.intern("SELFWH");
    let allow_self = EntityDamageEvent::area(5, 10, 0, 5, Some(victim_owner), allow_wh);
    assert_eq!(
        apply_building_receive_prelude(
            &allow_self,
            &entities,
            &rules,
            &interner,
            &alliances,
            &mut houses,
            50,
        ),
        BuildingReceivePrelude::Respond,
        "DamageSelf=no building admits its own AllowDamageOnSelf warhead"
    );
    assert_eq!(frame(&houses), 50);

    // `[General] Phobos=no` must keep the building's native self return even
    // though the warhead section still carries AllowDamageOnSelf.
    let phobos_off = gsi_04_05_attack_frame_rules_with_general("Phobos=no");
    assert!(
        !phobos_off.phobos(),
        "the data master switch keeps Phobos off"
    );
    assert_eq!(
        apply_building_receive_prelude(
            &allow_self,
            &entities,
            &phobos_off,
            &interner,
            &alliances,
            &mut houses,
            51,
        ),
        BuildingReceivePrelude::ReturnZero,
        "Phobos=no keeps the building self-damage return"
    );
    assert_eq!(frame(&houses), 50);
}

/// Fix Original Gameplay Bugs
/// ([`RuleSet::fixes_original_ai_friendly_base_attack`]): a building hit by
/// its own house or by a house its owner counts an ally records no attack
/// and calls no RespondToBaseAttack, whether the attacker is live or only
/// its source house is known. An enemy's hit still records, and so does one
/// by a house that counts the victim an ally when the victim does not
/// (RespondToBaseAttack's gate asks the victim's house). Without the switch
/// every hit records, as natively.
#[test]
fn fix_original_bugs_skips_the_base_attack_record_for_own_and_allied_attackers() {
    let mut entities = EntityStore::new();
    insert_live(
        &mut entities,
        make_entity_owned(1, "SOURCE", 4, 4, 100, "Enemy"),
    );
    insert_live(
        &mut entities,
        make_entity_owned(3, "SOURCE", 5, 4, 100, "Friend"),
    );
    insert_live(
        &mut entities,
        make_entity_owned(8, "SOURCE", 11, 4, 100, "Victim"),
    );
    insert_live(
        &mut entities,
        make_entity_owned(6, "SOURCE", 6, 4, 100, "Stranger"),
    );
    let mut target = make_entity_owned(2, "NORMAL", 5, 4, 100, "Victim");
    target.set_category_for_test(EntityCategory::Structure);
    insert_live(&mut entities, target);

    let mut interner = test_interner();
    let victim_owner = interner.intern("Victim");
    let enemy_owner = interner.intern("Enemy");
    let friend_owner = interner.intern("Friend");
    let stranger_owner = interner.intern("Stranger");
    let wh = interner.intern("HITWH");
    let mut alliances = crate::sim::house_diplomacy::HouseAlliances::default();
    alliances.as_map_mut_for_test().insert(
        "VICTIM".to_owned(),
        std::collections::BTreeSet::from(["FRIEND".to_owned()]),
    );
    // Stranger counts Victim an ally; Victim does not count Stranger one.
    alliances.as_map_mut_for_test().insert(
        "STRANGER".to_owned(),
        std::collections::BTreeSet::from(["VICTIM".to_owned()]),
    );
    for fix in [false, true] {
        let rules = gsi_04_05_attack_frame_rules_with_general(if fix {
            "FixOriginalBugs=yes"
        } else {
            "FixOriginalBugs=no"
        });
        assert_eq!(rules.fixes_original_ai_friendly_base_attack(), fix);
        let mut houses = computer_houses(&[victim_owner]);
        let mut hit = |attacker: u64, source: InternedId, frame: u64| {
            let event = EntityDamageEvent::area(2, 10, 0, attacker, Some(source), wh);
            let answer = apply_building_receive_prelude(
                &event,
                &entities,
                &rules,
                &interner,
                &alliances,
                &mut houses,
                frame,
            );
            let recorded = houses[&victim_owner]
                .strategy_emergency()
                .last_building_attack_frame();
            (answer, recorded)
        };
        let respond = BuildingReceivePrelude::Respond;
        let skip = BuildingReceivePrelude::Continue;
        assert_eq!(hit(1, enemy_owner, 41), (respond, 41), "fix={fix}: enemy");
        let own = hit(8, victim_owner, 42);
        let ally = hit(3, friend_owner, 43);
        // An attacker no longer in the store answers by its source house.
        let gone = hit(999, friend_owner, 44);
        if fix {
            assert_eq!(own, (skip, 41), "own");
            assert_eq!(ally, (skip, 41), "ally");
            assert_eq!(gone, (skip, 41), "ally by source");
            assert_eq!(hit(6, stranger_owner, 45), (respond, 45), "one-way");
            assert_eq!(hit(998, enemy_owner, 46), (respond, 46), "gone enemy");
        } else {
            assert_eq!(own, (respond, 42), "own");
            assert_eq!(ally, (respond, 43), "ally");
            assert_eq!(gone, (respond, 44), "ally by source");
        }
    }
}

#[test]
fn gsi_04_05_building_attack_frame_precedes_immune_receiver_exit() {
    let rules = gsi_04_05_attack_frame_rules();
    let mut entities = EntityStore::new();
    insert_live(
        &mut entities,
        make_entity_owned(1, "SOURCE", 4, 4, 100, "Enemy"),
    );
    let mut target = make_entity_owned(2, "IMMUNE", 5, 4, 100, "Victim");
    target.set_category_for_test(EntityCategory::Structure);
    insert_live(&mut entities, target);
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

    assert_eq!(entities.health(2).unwrap().current(), 100);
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

/// Fix Original Gameplay Bugs through the receiver: a building its own
/// house's unit hits takes the damage either way, but only without the
/// switch does the hit write the base-attack record and call
/// RespondToBaseAttack (which then refuses it, `0x007080DF..0x007080ED`).
#[test]
fn fix_original_bugs_own_fire_on_a_building_is_no_base_attack() {
    for fix in [false, true] {
        let rules = gsi_04_05_attack_frame_rules_with_general(if fix {
            "FixOriginalBugs=yes"
        } else {
            "FixOriginalBugs=no"
        });
        let mut entities = EntityStore::new();
        insert_live(
            &mut entities,
            make_entity_owned(1, "SOURCE", 4, 4, 100, "Victim"),
        );
        let mut target = make_entity_owned(2, "NORMAL", 5, 4, 100, "Victim");
        target.set_category_for_test(EntityCategory::Structure);
        insert_live(&mut entities, target);
        let mut interner = test_interner();
        let victim_owner = interner.intern("Victim");
        let wh = interner.intern("HITWH");
        let mut houses = computer_houses(&[victim_owner]);
        let before = houses[&victim_owner]
            .strategy_emergency()
            .last_building_attack_frame();
        let mut trace_hook = FixtureTrace::default();

        commit_hits(
            &[EntityDamageEvent::area(2, 10, 0, 1, Some(victim_owner), wh)],
            &mut entities,
            &rules,
            &mut interner,
            &mut houses,
            77,
            Some(&mut trace_hook),
        );

        assert_eq!(entities.health(2).unwrap().current(), 90, "fix={fix}");
        let recorded = houses[&victim_owner]
            .strategy_emergency()
            .last_building_attack_frame();
        if fix {
            assert_eq!(recorded, before, "own fire records no base attack");
            assert!(trace_hook.entries.is_empty(), "no RespondToBaseAttack");
        } else {
            assert_eq!(recorded, 77, "natively own fire records the attack");
            assert_eq!(trace_hook.entries.len(), 1, "RespondToBaseAttack runs");
        }
    }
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
    insert_live(
        &mut entities,
        make_entity_owned(1, "SOURCE", 4, 4, 100, "Enemy"),
    );
    let mut fence = make_entity_owned(2, "FENCE", 5, 4, 100, "Victim");
    fence.set_category_for_test(EntityCategory::Structure);
    insert_live(&mut entities, fence);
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
    assert_eq!(entities.health(2).unwrap().current(), 100);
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
    assert_eq!(entities.health(2).unwrap().current(), 90);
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
    insert_live(
        &mut entities,
        make_entity_owned(1, "SOURCE", 4, 4, 100, "Enemy"),
    );
    for id in 2..=6 {
        let owner = if id == 6 { "Ally" } else { "Victim" };
        let mut victim = make_entity_owned(id, "PROTECTED", id as u16 + 3, 4, 100, owner);
        // A survivor's scatter tail asks its locomotor whether it moves.
        victim.locomotor = Some(
            crate::sim::movement::locomotor::LocomotorState::for_test_kind(
                crate::rules::locomotor_type::LocomotorKind::Drive,
            ),
        );
        insert_live(&mut entities, victim);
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
    let health = |id| entities.health(id).map_or(0, Health::current);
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
        set_mission(
            victim.hot.mission_mut_for_test(),
            MissionType::Guard,
            MissionId::NONE,
        );
        let mut entities = EntityStore::new();
        insert_live(&mut entities, victim);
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

        let (victim, victim_core) = entities.get_with_core(2).unwrap();
        assert_eq!(victim_core.health().current(), 90);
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

/// Stock rules through the production receiver (#1327). Retail
/// `PlayerScatter=no` and `[TANY] VeteranAbilities=...SCATTER`: a human's
/// veteran Tanya hit without a source passes the refused arm's rank gate
/// (`0x00702CA2..0x00702CFC`) and steps to a nearby cell; as a rookie, or
/// with a NavCom, she stays. A computer's rookie GI passes by ownership
/// alone (`0x00702C8A`). Each Scatter spends the null arm's Scenario draw.
#[test]
fn retail_damage_scatter_tail_admits_by_rank_ability_and_ownership() {
    use crate::sim::components::NavTargetRef;
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
        return;
    };
    assert!(!rules.general.player_scatter);
    let run = |type_id: &str, human: bool, rank: u16, nav: bool| {
        let mut sim = crate::sim::world::Simulation::with_seed(0x5CA7);
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        let owner = sim.interner.intern("Americans");
        sim.houses
            .register(HouseState::new(owner, 0, None, human, 0, 10));
        let id = sim
            .spawn_object(type_id, "Americans", 10, 10, 0, &rules)
            .unwrap();
        let (actor, actor_mission) = sim.substrate.entities.get_mut_with_mission(id).unwrap();
        assert_eq!(
            actor_mission.current(),
            MissionId::from_known(MissionType::Guard)
        );
        actor.veterancy.set_rank_for_test(rank);
        if nav {
            actor
                .navigation
                .set_nav_com_for_test(Some(NavTargetRef::cell(14, 10)));
        }
        let rng = sim.scenario_rng.state();
        let warhead = sim.interner.intern("SA");
        crate::sim::combat::world_receiver::commit_entities(
            &mut sim,
            &mut crate::sim::combat::world_receiver::ReceiverRun::default(),
            &[EntityDamageEvent::area(
                id,
                10,
                0,
                RAD_NO_ATTACKER,
                None,
                warhead,
            )],
            None,
            &rules,
            None,
            &mut Vec::new(),
        );
        let (actor, actor_core) = sim.substrate.entities.get_with_core(id).unwrap();
        assert!(actor_core.health().current() < rules.object(type_id).unwrap().strength);
        (sim.scenario_rng.state() != rng, actor.navigation.nav_com())
    };
    let (drew, nav) = run("TANY", true, 100, false);
    assert!(drew && nav.is_some(), "veteran Tanya steps aside: {nav:?}");
    assert_eq!(run("TANY", true, 0, false), (false, None), "rookie Tanya");
    assert_eq!(
        run("TANY", true, 100, true),
        (false, Some(NavTargetRef::cell(14, 10))),
        "a NavCom refuses"
    );
    let (drew, nav) = run("E1", false, 0, false);
    assert!(
        drew && nav.is_some(),
        "a computer's GI steps aside: {nav:?}"
    );
}

/// One 10-point `SA` hit on stock rules through the production receiver. The
/// `actors` spawn on row 10 of a flat arena: the first is the victim and, when
/// `sourced`, the second is the source. `setup` adjusts the world before the
/// hit. Answers the world, the actors' ids and the Scenario RNG state just
/// before the hit.
fn retail_arena_hit(
    rules: &RuleSet,
    actors: &[(&str, &str, bool, u16)],
    sourced: bool,
    setup: impl FnOnce(&mut Simulation, &[u64]),
) -> (Simulation, Vec<u64>, u64) {
    let (sim, ids, rng, _) = retail_arena_hit_by(rules, actors, sourced, ("SA", 10), setup);
    (sim, ids, rng)
}

/// [`retail_arena_hit`] with a hit of `damage` by `warhead`, also answering
/// the hit's under-attack pings.
fn retail_arena_hit_by(
    rules: &RuleSet,
    actors: &[(&str, &str, bool, u16)],
    sourced: bool,
    (warhead, damage): (&str, i32),
    setup: impl FnOnce(&mut Simulation, &[u64]),
) -> (Simulation, Vec<u64>, u64, Vec<UnderAttackEvent>) {
    let mut sim = Simulation::with_seed(0x5CA7);
    crate::sim::arena_fixture::flat_ground(&mut sim, rules);
    let mut ids = Vec::new();
    for &(type_id, house, human, rx) in actors {
        let owner = sim.interner.intern(house);
        sim.houses
            .get_or_register_for_test(owner, || HouseState::new(owner, 0, None, human, 0, 10));
        ids.push(sim.spawn_object(type_id, house, rx, 10, 0, rules).unwrap());
    }
    setup(&mut sim, &ids);
    let (source, source_owner) = if sourced {
        (
            ids[1],
            Some(sim.substrate.entities.get(ids[1]).unwrap().owner()),
        )
    } else {
        (RAD_NO_ATTACKER, None)
    };
    let rng = sim.scenario_rng.state();
    let warhead = sim.interner.intern(warhead);
    let mut pings = Vec::new();
    crate::sim::combat::world_receiver::commit_entities(
        &mut sim,
        &mut crate::sim::combat::world_receiver::ReceiverRun::default(),
        &[EntityDamageEvent::area(
            ids[0],
            damage,
            0,
            source,
            source_owner,
            warhead,
        )],
        None,
        rules,
        None,
        &mut pings,
    );
    (sim, ids, rng, pings)
}

/// A source the victim answers takes the scatter tail's accepted arm
/// (`0x00702B47`). In reach, `Override_Mission` (`0x00702B41`) first gives a
/// human's veteran Tanya her Target, which refuses the tail. Beyond weapon
/// range and Sight (`0x00702A58..0x00702B2F`) she has none, and her rank's
/// SCATTER admits the Scatter and its draw; a rookie's rank does not.
#[test]
fn retail_damage_scatter_tail_follows_the_retaliation_answer() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
        return;
    };
    let run = |source_x: u16, rank: u16| {
        let (sim, ids, rng) = retail_arena_hit(
            &rules,
            &[
                ("TANY", "Americans", true, 10),
                ("E2", "Russians", false, source_x),
            ],
            true,
            |sim, ids| {
                sim.substrate
                    .entities
                    .get_mut(ids[0])
                    .unwrap()
                    .veterancy
                    .set_rank_for_test(rank)
            },
        );
        let tanya = sim.substrate.entities.get(ids[0]).unwrap();
        (
            sim.substrate
                .entities
                .attack_target_of(ids[0])
                .is_some_and(|target| target == TargetKind::Entity(ids[1])),
            tanya.navigation.nav_com().is_some(),
            sim.scenario_rng.state() != rng,
        )
    };
    let (target, nav, _) = run(12, 100);
    assert!(target && !nav, "in reach she attacks: {target} {nav}");
    assert_eq!(
        run(30, 100),
        (false, true, true),
        "out of reach she steps aside"
    );
    assert_eq!(run(30, 0), (false, false, false), "a rookie stays");
}

/// A computer's Fraidycat civilian hit by a source scatters twice in one
/// receiver: the Techno tail's `Scatter(null, 1, 0)` (`0x00702D0B`; an
/// unarmed man refuses retaliation), then InfantryClass's
/// `Scatter(source, 0, 0)` (`0x00518C56`), whose `Queue_Mission(Move)` and
/// away-from-the-source destination replace the first. Each spends a Scenario
/// draw. Without a source only the first runs.
#[test]
fn retail_fraidycat_hit_by_a_source_scatters_twice() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
        return;
    };
    assert!(rules.object("CIV1").unwrap().fraidycat);
    let run = |sourced: bool| {
        let (sim, ids, rng) = retail_arena_hit(
            &rules,
            &[
                ("CIV1", "Neutral", false, 10),
                ("E2", "Russians", false, 14),
            ],
            sourced,
            |_, _| {},
        );
        let (civilian, civilian_hot) = sim.substrate.entities.get_with_hot(ids[0]).unwrap();
        (
            civilian.navigation.nav_com(),
            civilian_hot.mission().queued().known(),
            sim.scenario_rng.state(),
            rng,
        )
    };
    let (tail_nav, tail_queued, tail_rng, rng) = run(false);
    assert!(tail_nav.is_some() && tail_rng != rng, "the tail scatters");
    assert_eq!(tail_queued, None, "the found-cell arm queues nothing");
    let (nav, queued, both_rng, _) = run(true);
    assert!(nav.is_some());
    assert_eq!(
        queued,
        Some(MissionType::Move),
        "the source Scatter queues Move"
    );
    assert_ne!(both_rng, tail_rng, "a second draw");
}

fn phobos_psychedelic_rules(global: &str, warhead: &str) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\nPhobos=yes\n\
         [CombatDamage]\n{global}\n\
         [VehicleTypes]\n0=TESTUNIT\n\
         [Warheads]\n0=TESTWH\n\
         [TESTUNIT]\nStrength=100\nArmor=heavy\n\
         [TESTWH]\nPsychedelic=yes\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         {warhead}\n"
    )))
    .expect("psychedelic fixture rules")
}

fn psychedelic_hit(
    rules: &RuleSet,
    active: bool,
    timer: i32,
    damage: i32,
) -> (bool, i32, Option<MissionType>) {
    let (sim, ids, _, pings) = retail_arena_hit_by(
        rules,
        &[
            ("TESTUNIT", "Russians", false, 10),
            ("TESTUNIT", "Americans", false, 14),
        ],
        false,
        ("TESTWH", damage),
        |sim, ids| {
            sim.substrate
                .entities
                .set_berserk_for_test(ids[0], crate::sim::combat::BerserkState::for_test(active, timer));
        },
    );
    assert!(pings.is_empty());
    let berserk = sim.substrate.entities.berserk(ids[0]);
    let queued = sim
        .substrate
        .entities
        .get_with_hot(ids[0])
        .unwrap()
        .1
        .mission()
        .queued()
        .known();
    (berserk.is_active(), berserk.timer(), queued)
}

#[test]
fn phobos_psychedelic_stacking_modes_combine_the_active_timer() {
    let add = phobos_psychedelic_rules("Psychedelic.StackingMode=add", "");
    assert_eq!(
        psychedelic_hit(&add, true, 30, 25),
        (true, 55, None),
        "add sums the active timer"
    );
    assert_eq!(
        psychedelic_hit(&add, false, 0, 25),
        (true, 25, Some(MissionType::Hunt)),
        "a positive result activates berserk and queues Hunt"
    );

    let override_global = phobos_psychedelic_rules(
        "Psychedelic.StackingMode=add",
        "Psychedelic.StackingMode=subtract",
    );
    assert_eq!(
        psychedelic_hit(&override_global, true, 30, 25),
        (true, 5, None),
        "a per-warhead subtract overrides global add"
    );
    assert_eq!(
        psychedelic_hit(&override_global, true, 10, 25),
        (true, 0, None),
        "subtract clamps at zero and keeps an already active state"
    );
    assert_eq!(
        psychedelic_hit(&override_global, false, 0, 25),
        (false, 0, None),
        "a zero result does not activate or queue Hunt"
    );

    let max = phobos_psychedelic_rules("Psychedelic.StackingMode=max", "");
    assert_eq!(psychedelic_hit(&max, true, 30, 25), (true, 30, None));
    assert_eq!(psychedelic_hit(&max, true, 30, 40), (true, 40, None));

    let set_if_zero = phobos_psychedelic_rules("Psychedelic.StackingMode=setifzero", "");
    assert_eq!(
        psychedelic_hit(&set_if_zero, false, 0, 40),
        (true, 40, Some(MissionType::Hunt))
    );
    assert_eq!(
        psychedelic_hit(&set_if_zero, true, 100, 40),
        (true, 100, None)
    );

    let multiply = phobos_psychedelic_rules("Psychedelic.StackingMode=multiply", "");
    assert_eq!(psychedelic_hit(&multiply, true, 10, 3), (true, 30, None));
    assert_eq!(
        psychedelic_hit(&multiply, false, 0, 3),
        (false, 0, None),
        "multiply keeps zero and does not activate"
    );

    let min = phobos_psychedelic_rules("Psychedelic.StackingMode=min", "");
    assert_eq!(psychedelic_hit(&min, true, 30, 40), (true, 30, None));
    assert_eq!(psychedelic_hit(&min, true, 40, 30), (true, 30, None));

    let divide = phobos_psychedelic_rules("Psychedelic.StackingMode=divide", "");
    assert_eq!(psychedelic_hit(&divide, true, 30, 3), (true, 10, None));
    assert_eq!(
        psychedelic_hit(&divide, true, 30, 0),
        (true, 30, None),
        "divide by zero leaves the timer unchanged"
    );

    let default_override = phobos_psychedelic_rules("", "");
    assert_eq!(
        psychedelic_hit(&default_override, true, 100, 30),
        (true, 30, None),
        "Phobos default StackingMode is override"
    );
    let stock_override = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=TESTUNIT\n[Warheads]\n0=TESTWH\n\
         [TESTUNIT]\nStrength=100\nArmor=heavy\n\
         [TESTWH]\nPsychedelic=yes\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap();
    assert!(!stock_override.phobos());
    assert_eq!(
        psychedelic_hit(&stock_override, true, 100, 30),
        (true, 30, None),
        "stock Psychedelic overwrites the timer too"
    );
}

/// Phobos `[CombatDamage] BerzerkMission=` (`Ext/Rules/Body.cpp:615`,
/// hook `0x701DAE`): the berserk onset queues the authored mission, an
/// unknown name keeps the constructor Hunt, and the hook's
/// `SetDestination(NULL, false)` clears NavCom while keeping NavQueue.
#[test]
fn phobos_berzerk_mission_is_configurable_and_clears_the_destination() {
    assert_eq!(
        phobos_psychedelic_rules("", "").phobos_globals.berzerk_mission,
        MissionType::Hunt
    );
    let authored = phobos_psychedelic_rules("BerzerkMission=Area Guard", "");
    assert_eq!(authored.phobos_globals.berzerk_mission, MissionType::AreaGuard);
    assert_eq!(
        psychedelic_hit(&authored, false, 0, 25).2,
        Some(MissionType::AreaGuard)
    );
    let unknown = phobos_psychedelic_rules("BerzerkMission=NotAMission", "");
    assert_eq!(unknown.phobos_globals.berzerk_mission, MissionType::Hunt);
    assert_eq!(
        psychedelic_hit(&unknown, false, 0, 25).2,
        Some(MissionType::Hunt)
    );
    let rules = phobos_psychedelic_rules("", "");
    let (sim, ids, _, _) = retail_arena_hit_by(
        &rules,
        &[
            ("TESTUNIT", "Russians", false, 10),
            ("TESTUNIT", "Americans", false, 14),
        ],
        false,
        ("TESTWH", 20),
        |sim, ids| {
            sim.substrate
                .entities
                .get_mut(ids[0])
                .unwrap()
                .navigation
                .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::cell(9, 9)));
        },
    );
    let victim = sim.substrate.entities.get(ids[0]).unwrap();
    assert!(sim.substrate.entities.berserk(ids[0]).is_active());
    assert_eq!(
        victim.navigation.nav_com(),
        None,
        "SetDestination(NULL, false) clears NavCom before QueueMission"
    );
}

/// A Chaos Drone's gas (`PsychGasCreate`, `Psychedelic=yes`) returns result 1
/// from TechnoClass's Psychedelic arm (`0x00701DBA`), and the Infantry
/// receiver's tail follows (`0x00518BB2..`). With a source a Fraidycat
/// scatters from it (`0x00518C56`; the unforced Scatter refuses anyone
/// else), whose Move replaces the berserk Hunt, and fear latches (100, or
/// 300 for a Fraidycat); without one it climbs the health ladder (12 at full
/// strength). Before them the Foot tail runs: a teamless man on a NoThreat
/// mission (`[Harmless]`) takes `Enter_Idle_Mode(0, 1)` (`0x004D749F`), whose
/// Guard replaces the Hunt. The Unit tail pings for a `Harvester=` vehicle
/// (`0x007384B9`); only the map-placed miners (HORV, CMON, SMON) lack
/// `ImmuneToPsionics=`.
#[test]
fn retail_gassed_infantry_scatters_and_fears() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
        return;
    };
    assert!(rules.object("CIV1").unwrap().fraidycat);
    let gassed = |type_id: &str, sourced: bool, mission: Option<MissionType>| {
        let (sim, ids, _, pings) = retail_arena_hit_by(
            &rules,
            &[
                (type_id, "Russians", false, 10),
                ("CAOS", "YuriCountry", false, 14),
            ],
            sourced,
            ("PsychGasCreate", 600),
            |sim, ids| {
                if let Some(mission) = mission {
                    let victim_mission =
                        sim.substrate.entities.mission_mut_for_test(ids[0]).unwrap();
                    set_mission(victim_mission, mission, MissionId::NONE);
                }
            },
        );
        let (victim, victim_hot) = sim.substrate.entities.get_with_hot(ids[0]).unwrap();
        assert!(
            sim.substrate.entities.berserk_is_active(ids[0]),
            "{type_id} goes berserk"
        );
        assert_eq!(
            victim_hot.health().current(),
            rules.object(type_id).unwrap().strength,
            "gas does no damage"
        );
        assert!(pings.is_empty(), "miner warnings are submitted inline");
        (
            victim.infantry.as_ref().map(|man| man.fear_level()),
            victim.navigation.nav_com().is_some(),
            victim_hot.mission().queued().known(),
            sim.sound_events().iter().any(|event| {
                matches!(
                    event,
                    crate::sim::world::SimSoundEvent::UnderAttack { miner: true, .. }
                )
            }),
        )
    };
    use MissionType::{Guard, Harmless, Hunt, Move};
    assert_eq!(
        gassed("E1", true, None),
        (Some(100), false, Some(Hunt), false)
    );
    assert_eq!(
        gassed("CIV1", true, None),
        (Some(300), true, Some(Move), false)
    );
    assert_eq!(
        gassed("E1", false, None),
        (Some(12), false, Some(Hunt), false)
    );
    assert_eq!(
        gassed("E1", true, Some(Harmless)),
        (Some(100), false, Some(Guard), false)
    );
    assert!(gassed("HORV", false, None).3, "a gassed miner pings");
}

/// The gas's target clear is the class setter (`vt+0x3C8(0)` at
/// `0x00701DA6`): Infantry's (`0x0051B1F0`) also drops a firing man's
/// action and his path head.
#[test]
fn retail_gassed_infantry_drops_its_fire_and_path() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
        return;
    };
    let (sim, ids, _, _) = retail_arena_hit_by(
        &rules,
        &[
            ("E1", "Russians", false, 10),
            ("CAOS", "YuriCountry", false, 14),
        ],
        false,
        ("PsychGasCreate", 600),
        |sim, ids| {
            let (man, attack_target) = sim
                .substrate
                .entities
                .get_mut_with_attack_target(ids[0])
                .unwrap();
            attack_target.set_for_test(Some(TargetKind::Entity(ids[1])));
            man.mission_leaf.set_infantry_doing_verified(0).unwrap();
            man.mission_leaf.set_foot_firing_sequence(1);
            man.navigation
                .path_replay_mut()
                .set_directions_for_test(vec![0, 1, 2]);
            man.navigation.path_replay_mut().set_cursor_for_test(0);
        },
    );
    let man = sim.substrate.entities.get(ids[0]).unwrap();
    assert!(sim.substrate.entities.berserk_is_active(ids[0]));
    assert!(sim.substrate.entities.attack_target_of(ids[0]).is_none());
    assert_eq!(man.mission_leaf.foot_firing_sequence_latch(), 0);
    assert!(
        man.navigation
            .path_replay()
            .remaining_directions()
            .is_empty()
    );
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
    sim.substrate
        .entities
        .set_berserk_for_test(gi, berserk(true, 2));
    let frame = |sim: &mut Simulation| {
        sim.advance_tick(&[], Some(&rules), Some(&grid), None, 33);
        let berserk = sim.substrate.entities.berserk(gi);
        let (_gi, gi_hot) = sim.substrate.entities.get_with_hot(gi).unwrap();
        (
            berserk,
            gi_hot
                .mission()
                .queued()
                .known()
                .or_else(|| gi_hot.mission().current().known()),
        )
    };
    assert_eq!(frame(&mut sim).0, berserk(true, 1));
    assert_eq!(
        frame(&mut sim),
        (berserk(false, 0), Some(MissionType::Hunt))
    );
}

/// A berserk GI takes its own house's man as it takes an enemy, on stock
/// rules: the ring walk's cell walk passes the first Techno, ally or not
/// (`0x006F8AAA`, `0x006F8BD0`), Hunt's Techno walk admits allies
/// (`0x006F9C92..`), and Evaluate_Candidate skips its ally test
/// (`0x006F7F0C`). Calm, it finds nothing.
#[test]
fn retail_berserk_gi_targets_its_own_house() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
        return;
    };
    let mut sim = Simulation::with_seed(0x5CA7);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let owner = sim.interner.intern("Russians");
    register_computer_houses(&mut sim.houses, &[owner]);
    let gi = sim
        .spawn_object("E1", "Russians", 10, 10, 0, &rules)
        .unwrap();
    let ally = sim
        .spawn_object("E1", "Russians", 11, 10, 0, &rules)
        .unwrap();
    let scan = |sim: &mut Simulation, mask| {
        greatest_threat_represented(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.substrate,
            &sim.bombs,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.terrain_objects,
            &sim.session,
            &mut sim.scenario_rng,
            &sim.fog,
            &sim.house_alliances,
            &sim.active_wave_links,
            &*sim.team_script_vm,
            &sim.houses,
            sim.map.zone_grid.as_ref(),
            sim.map.path_grid.as_deref(),
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &sim.power_states,
            &rules,
            None,
            gi,
            mask,
            None,
        )
        .and_then(crate::sim::combat::TargetKind::object_id)
    };
    let masks = [ScanMission::Guard, ScanMission::Hunt];
    for mask in masks {
        assert_eq!(scan(&mut sim, mask), None, "calm, {mask:?}");
    }
    sim.substrate
        .entities
        .set_berserk_for_test(gi, crate::sim::combat::BerserkState::for_test(true, 0));
    for mask in masks {
        assert_eq!(scan(&mut sim, mask), Some(ally), "berserk, {mask:?}");
    }
}

/// Phobos `MindControl.ThreatDelay=` (`0x6F88BF` in the candidate scan): a
/// mind-controlled enemy is skipped by its original house's scanner until
/// `CurrentFrame + delay`, then selected normally once the frame expires.
#[test]
fn phobos_mind_control_threat_delay_scan_gate_uses_retail_weapons() {
    let Some(base) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
        return;
    };
    let mut rules = base.clone();
    rules.set_phobos_for_test(true);
    let mut sim = Simulation::with_seed(0x5CA7);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let russians = sim.interner.intern("Russians");
    let yuri_owner = sim.interner.intern("YuriCountry");
    register_computer_houses(&mut sim.houses, &[russians, yuri_owner]);
    let scanner = sim
        .spawn_object("E1", "Russians", 11, 10, 0, &rules)
        .unwrap();
    let victim = sim
        .spawn_object("E1", "Russians", 12, 10, 0, &rules)
        .unwrap();
    let yuri = sim
        .spawn_object("YURI", "YuriCountry", 30, 30, 0, &rules)
        .unwrap();
    let scan = |sim: &mut Simulation| {
        sim.greatest_threat_represented_with_bridge_state(
            &rules,
            None,
            scanner,
            ScanMission::Guard,
            None,
        )
        .and_then(crate::sim::combat::TargetKind::object_id)
    };
    let dummy = sim
        .spawn_object("E1", "YuriCountry", 13, 10, 0, &rules)
        .unwrap();
    assert_eq!(scan(&mut sim), Some(dummy), "enemy is targetable");
    sim.substrate.entities.remove(dummy);
    assert_eq!(scan(&mut sim), None, "same-house victim is an ally");
    assert!(
        !sim.house_alliances
            .is_allied(&sim.interner, russians, yuri_owner)
    );
    let victim_pos = sim.substrate.entities.get(victim).unwrap().position;
    let scanner_pos = sim.substrate.entities.get(scanner).unwrap().position;
    assert!(sim.capture_unit_with_ring(
        yuri,
        victim,
        None,
        120,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    ));
    assert_eq!(
        sim.substrate.entities.get(victim).unwrap().owner(),
        yuri_owner
    );
    assert!(!sim.substrate.entities.in_limbo(victim));
    assert!(sim.substrate.entities.is_live_on_map(victim));
    {
        let hot = sim.substrate.entities.hot_of(victim).unwrap();
        assert!(hot.health().current() > 0, "captured unit keeps health");
        assert!(!hot.status().is_dying());
        assert!(hot.status().in_playfield(), "captured unit is in playfield");
    }
    assert_eq!(
        (
            sim.substrate.entities.get(victim).unwrap().position.rx(),
            sim.substrate.entities.get(victim).unwrap().position.ry(),
        ),
        (victim_pos.rx(), victim_pos.ry()),
    );
    assert_eq!(
        (
            sim.substrate.entities.get(scanner).unwrap().position.rx(),
            sim.substrate.entities.get(scanner).unwrap().position.ry(),
        ),
        (scanner_pos.rx(), scanner_pos.ry()),
    );
    assert!(
        sim.substrate
            .occupancy
            .get(12, 10)
            .is_some_and(|cell| cell.iter().any(|occupant| occupant.entity_id == victim)),
        "victim remains in cell 12,10 occupancy"
    );
    assert!(
        sim.substrate
            .occupancy
            .get(11, 10)
            .is_some_and(|cell| cell.iter().any(|occupant| occupant.entity_id == scanner)),
        "scanner remains in cell 11,10 occupancy"
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(yuri)
            .unwrap()
            .capture_manager()
            .unwrap()
            .original_owner(victim),
        Some(russians)
    );
    assert_eq!(scan(&mut sim), None, "delayed");
    let post = sim
        .spawn_object("E1", "YuriCountry", 14, 10, 0, &rules)
        .unwrap();
    assert_eq!(scan(&mut sim), Some(post), "scanner works after capture");
    sim.substrate.entities.remove(post);
    let expires = sim
        .substrate
        .entities
        .get(victim)
        .unwrap()
        .seldom
        .mind_control
        .controlled_threat_frame();
    assert!(expires > 0, "capture records an absolute expiry frame");
    assert!(expires > sim.session.binary_frame() as i32);
    sim.session
        .set_binary_frame_for_test(u32::try_from(expires - 1).unwrap());
    assert_eq!(
        scan(&mut sim),
        None,
        "still delayed one frame before expiry"
    );
    sim.session
        .set_binary_frame_for_test(u32::try_from(expires).unwrap());
    assert_eq!(scan(&mut sim), Some(victim), "delay expires on its frame");
}

#[test]
fn phobos_mind_control_threat_delay_does_not_block_manual_attack_order() {
    let Some(base) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
        return;
    };
    let mut rules = base.clone();
    rules.set_phobos_for_test(true);
    let mut sim = Simulation::with_seed(0x5CA8);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let russians = sim.interner.intern("Russians");
    let yuri_owner = sim.interner.intern("YuriCountry");
    register_computer_houses(&mut sim.houses, &[russians, yuri_owner]);
    let scanner = sim
        .spawn_object("E1", "Russians", 11, 10, 0, &rules)
        .unwrap();
    let victim = sim
        .spawn_object("E1", "Russians", 12, 10, 0, &rules)
        .unwrap();
    let yuri = sim
        .spawn_object("YURI", "YuriCountry", 30, 30, 0, &rules)
        .unwrap();
    assert!(sim.capture_unit_with_ring(
        yuri,
        victim,
        None,
        120,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    ));
    let scan = |sim: &mut Simulation| {
        sim.greatest_threat_represented_with_bridge_state(
            &rules,
            None,
            scanner,
            ScanMission::Guard,
            None,
        )
        .and_then(crate::sim::combat::TargetKind::object_id)
    };
    assert_eq!(scan(&mut sim), None, "automatic targeting is delayed");
    sim.assign_target_represented(
        scanner,
        Some(TargetKind::Entity(victim)),
        &rules,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .expect("manual order authority accepts the target");
    assert_eq!(
        sim.substrate.entities.attack_target_of(scanner),
        Some(TargetKind::Entity(victim)),
        "the manual attack order is not delayed"
    );
}

/// The scan's ally test is the scanner's house asking (`0x006F7F22`): a GI
/// takes a man whose house allies its own only one way, as a paranoid
/// computer's GIs take the Neutral house's, and spares one its own house
/// allies.
#[test]
fn retail_gi_scan_asks_only_its_own_house_about_allies() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
        return;
    };
    let mut sim = Simulation::with_seed(0x5CA7);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    for name in ["Russians", "Americans"] {
        let id = sim.interner.intern(name);
        sim.houses
            .register(HouseState::new(id, 0, None, false, 0, 10));
    }
    let gi = sim
        .spawn_object("E1", "Russians", 10, 10, 0, &rules)
        .unwrap();
    let other = sim
        .spawn_object("E1", "Americans", 11, 10, 0, &rules)
        .unwrap();
    let one_way = |sim: &mut Simulation, asker: &str, ally: &str| {
        let alliances = crate::map::houses::HouseAllianceMap::from([(
            asker.to_ascii_uppercase(),
            std::collections::BTreeSet::from([ally.to_ascii_uppercase()]),
        )]);
        sim.install_house_alliances(
            crate::sim::house_diplomacy::HouseAllianceAdmission::Admitted(alliances),
            &rules,
        );
    };
    let scan = |sim: &mut Simulation, mask| {
        greatest_threat_represented(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.substrate,
            &sim.bombs,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.terrain_objects,
            &sim.session,
            &mut sim.scenario_rng,
            &sim.fog,
            &sim.house_alliances,
            &sim.active_wave_links,
            &*sim.team_script_vm,
            &sim.houses,
            sim.map.zone_grid.as_ref(),
            sim.map.path_grid.as_deref(),
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &sim.power_states,
            &rules,
            None,
            gi,
            mask,
            None,
        )
        .and_then(crate::sim::combat::TargetKind::object_id)
    };
    let masks = [ScanMission::Guard, ScanMission::Hunt];
    one_way(&mut sim, "Americans", "Russians");
    for mask in masks {
        assert_eq!(
            scan(&mut sim, mask),
            Some(other),
            "allied one way, {mask:?}"
        );
    }
    one_way(&mut sim, "Russians", "Americans");
    for mask in masks {
        assert_eq!(scan(&mut sim, mask), None, "its own ally, {mask:?}");
    }
}

/// Through the frame: a berserk computer GI on the Hunt the gas queued shoots
/// its own house's man. Hunt's scan takes him, the allied-target drop spares
/// a berserk owner (`0x006FA45D`) and GetFireError admits the shot
/// (`0x006FC1CC`).
#[test]
fn retail_berserk_gi_shoots_its_own_house() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art() else {
        return;
    };
    let mut sim = Simulation::with_seed(0x5CA7);
    let grid = crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
    let owner = sim.interner.intern("Russians");
    register_computer_houses(&mut sim.houses, &[owner]);
    let gi = sim
        .spawn_object("E1", "Russians", 10, 10, 0, &rules)
        .unwrap();
    let friend = sim
        .spawn_object("E1", "Russians", 12, 10, 0, &rules)
        .unwrap();
    let strength = rules.object("E1").unwrap().strength;
    sim.substrate
        .entities
        .set_berserk_for_test(gi, crate::sim::combat::BerserkState::for_test(true, 900));
    let _ = sim.mission_queue_exact(
        gi,
        MissionId::from_known(MissionType::Hunt),
        0,
        sim.session.binary_frame(),
        &crate::sim::mission::authority::LiveReadyInputProvider { rules: &rules },
    );
    let shot = |sim: &Simulation| {
        sim.substrate
            .entities
            .health(friend)
            .is_none_or(|health| health.current() < strength)
    };
    for _ in 0..150 {
        if shot(&sim) {
            break;
        }
        sim.advance_tick(&[], Some(&rules), Some(&grid), None, 33);
    }
    assert!(shot(&sim), "the berserk GI shoots his friend");
}

#[test]
fn gsi_04_05_building_self_damage_return_zero_stops_receiver_commit() {
    let rules = gsi_04_05_attack_frame_rules();
    let mut entities = EntityStore::new();
    let mut target = make_entity_owned(5, "SELFNO", 5, 4, 100, "Victim");
    target.set_category_for_test(EntityCategory::Structure);
    insert_live(&mut entities, target);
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

    assert_eq!(entities.health(5).unwrap().current(), 100);
    assert_eq!(
        houses[&victim_owner]
            .strategy_emergency()
            .last_building_attack_frame(),
        0
    );
}
/// Phobos `Nonprovocative=yes` (`WarheadTypeExt::Nonprovocative`, hooks
/// `0x442290` and `0x7027E6`): the building prelude skips the house attack
/// warning and `RespondToBaseAttack`, and a result-1 hit no longer calls the
/// protected-Techno defense response. Both stay active on the Phobos master
/// switch off.
#[test]
fn phobos_nonprovocative_skips_building_prelude_and_protected_response() {
    let mut rules = gsi_04_05_attack_frame_rules();
    rules.set_phobos_for_test(true);
    rules
        .warhead_mut("HITWH")
        .unwrap()
        .set_nonprovocative_for_test(true);

    let mut entities = EntityStore::new();
    insert_live(
        &mut entities,
        make_entity_owned(1, "SOURCE", 4, 4, 100, "Enemy"),
    );
    let mut building = make_entity_owned(2, "NORMAL", 5, 4, 100, "Victim");
    building.set_category_for_test(EntityCategory::Structure);
    insert_live(&mut entities, building);
    let mut interner = test_interner();
    let victim_owner = interner.intern("Victim");
    let source_owner = interner.intern("Enemy");
    let wh = interner.intern("HITWH");
    let mut houses = computer_houses(&[victim_owner]);
    let alliances = crate::sim::house_diplomacy::HouseAlliances::default();
    let event = EntityDamageEvent::area(2, -7, 0, 1, Some(source_owner), wh);
    assert_eq!(
        apply_building_receive_prelude(
            &event,
            &entities,
            &rules,
            &interner,
            &alliances,
            &mut houses,
            41,
        ),
        BuildingReceivePrelude::Continue
    );
    assert_eq!(
        houses[&victim_owner]
            .strategy_emergency()
            .last_building_attack_frame(),
        0,
        "Nonprovocative skips the attack-frame write even on zero/negative damage"
    );

    let mut off_rules = rules.clone();
    off_rules.set_phobos_for_test(false);
    assert_eq!(
        apply_building_receive_prelude(
            &event,
            &entities,
            &off_rules,
            &interner,
            &alliances,
            &mut houses,
            42,
        ),
        BuildingReceivePrelude::Respond,
        "the key is inert with the Phobos master switch off"
    );
    assert_eq!(
        houses[&victim_owner]
            .strategy_emergency()
            .last_building_attack_frame(),
        42
    );

    let mut protected_rules = gsi_04_05_attack_frame_rules();
    protected_rules.set_phobos_for_test(true);
    protected_rules
        .warhead_mut("HITWH")
        .unwrap()
        .set_nonprovocative_for_test(true);
    let mut protected_entities = EntityStore::new();
    insert_live(
        &mut protected_entities,
        make_entity_owned(1, "SOURCE", 4, 4, 100, "Enemy"),
    );
    let mut protected = make_entity_owned(2, "PROTECTED", 5, 4, 100, "Victim");
    protected.locomotor = Some(
        crate::sim::movement::locomotor::LocomotorState::for_test_kind(
            crate::rules::locomotor_type::LocomotorKind::Drive,
        ),
    );
    insert_live(&mut protected_entities, protected);
    let mut protected_interner = test_interner();
    let protected_owner = protected_interner.intern("Victim");
    let protected_source = protected_interner.intern("Enemy");
    let protected_wh = protected_interner.intern("HITWH");
    let mut protected_houses = computer_houses(&[protected_owner]);
    let mut trace_hook = FixtureTrace::default();
    commit_hits(
        &[EntityDamageEvent::area(
            2,
            10,
            0,
            1,
            Some(protected_source),
            protected_wh,
        )],
        &mut protected_entities,
        &protected_rules,
        &mut protected_interner,
        &mut protected_houses,
        91,
        Some(&mut trace_hook),
    );
    assert!(
        trace_hook.entries.is_empty(),
        "Nonprovocative suppresses the protected-Techno base-defense response"
    );
}

/// Phobos `Nonprovocative=yes` hooks `0x442956` and `0x7384BD`: a building
/// hit and a gassed miner submit no under-attack ping. The Phobos master
/// switch off keeps the stock alerts.
#[test]
fn phobos_nonprovocative_suppresses_building_and_miner_alerts() {
    let Some(base) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
        return;
    };
    let building_pings = |rules: &RuleSet| {
        let (sim, _, _, _) = retail_arena_hit_by(
            rules,
            &[
                ("GAPOWR", "Russians", false, 10),
                ("MTNK", "Americans", false, 14),
            ],
            true,
            ("SA", 10),
            |_, _| {},
        );
        sim.sound_events()
            .iter()
            .filter(|event| {
                matches!(
                    event,
                    crate::sim::world::SimSoundEvent::UnderAttack { miner: false, .. }
                )
            })
            .count()
    };
    let miner_alert = |rules: &RuleSet| {
        let (sim, _, _, _) = retail_arena_hit_by(
            rules,
            &[
                ("HORV", "Russians", false, 10),
                ("CAOS", "YuriCountry", false, 14),
            ],
            false,
            ("PsychGasCreate", 600),
            |_, _| {},
        );
        sim.sound_events().iter().any(|event| {
            matches!(
                event,
                crate::sim::world::SimSoundEvent::UnderAttack { miner: true, .. }
            )
        })
    };

    let mut phobos = base.clone();
    phobos.set_phobos_for_test(true);
    assert!(building_pings(&phobos) > 0, "stock building hit pings");
    assert!(miner_alert(&phobos), "stock gassed miner warns");

    let mut nonprovocative = phobos.clone();
    nonprovocative
        .warhead_mut("SA")
        .unwrap()
        .set_nonprovocative_for_test(true);
    nonprovocative
        .warhead_mut("PsychGasCreate")
        .unwrap()
        .set_nonprovocative_for_test(true);
    assert_eq!(
        building_pings(&nonprovocative),
        0,
        "Nonprovocative suppresses the building under-attack ping"
    );
    assert!(
        !miner_alert(&nonprovocative),
        "Nonprovocative suppresses the miner under-attack warning"
    );

    let mut off = nonprovocative.clone();
    off.set_phobos_for_test(false);
    assert!(
        building_pings(&off) > 0,
        "the key is inert with the Phobos master switch off"
    );
    assert!(miner_alert(&off));
}

/// Phobos `Nonprovocative=yes` hook `0x708B0B`: the native `ShouldRetaliate`
/// answer is false, so a human's Tanya in range does not target the source;
/// the Phobos master switch off restores retaliation.
#[test]
fn phobos_nonprovocative_suppresses_retaliation_only_with_the_switch_on() {
    let Some(base) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
        return;
    };
    let attacks = |rules: &RuleSet| {
        let (sim, ids, _, _) = retail_arena_hit_by(
            rules,
            &[
                ("TANY", "Americans", true, 10),
                ("E2", "Russians", false, 12),
            ],
            true,
            ("SA", 10),
            |_, _| {},
        );
        sim.substrate
            .entities
            .attack_target_of(ids[0])
            .is_some_and(|target| target == TargetKind::Entity(ids[1]))
    };
    let mut plain = base.clone();
    plain.set_phobos_for_test(true);
    assert!(attacks(&plain), "stock Tanya retaliates in range");

    let mut nonprovocative = plain.clone();
    nonprovocative
        .warhead_mut("SA")
        .unwrap()
        .set_nonprovocative_for_test(true);
    assert!(
        !attacks(&nonprovocative),
        "Nonprovocative suppresses the native retaliation answer"
    );

    let mut off = nonprovocative.clone();
    off.set_phobos_for_test(false);
    assert!(
        attacks(&off),
        "the warhead key is inert when the Phobos master switch is off"
    );
}
