//! What a death sets off: death weapons, postmortem callbacks, death and
//! detonation anims, and debris.

use super::*;

#[test]
fn gsi_04_07_damage_postmortem_exact_zero_callbacks_precede_restore() {
    use crate::sim::world::LifecycleTestEvent;

    let ini = IniFile::from_str(
        "[InfantryTypes]\n\
         [VehicleTypes]\n0=SOURCE\n\
         [AircraftTypes]\n\
         [BuildingTypes]\n0=BARREL\n\
         [Warheads]\n0=DelayWH\n\
         [SOURCE]\nStrength=100\nArmor=heavy\nCost=100\n\
         [BARREL]\nStrength=5\nArmor=concrete\nCost=700\nCanC4=yes\n\
         EligibleForDelayKill=yes\n\
         [DelayWH]\nCellSpread=1\nPercentAtMax=1\nCausesDelayKill=yes\n\
         DelayKillFrames=5\nDelayKillAtMax=1\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    );
    let rules = RuleSet::from_ini(&ini).expect("PostMortem callback rules");
    let mut sim = crate::sim::world::Simulation::new();
    let source_id = sim
        .spawn_object("SOURCE", "SourceHouse", 6, 5, 0, &rules)
        .expect("source spawns");
    let target_id = sim
        .spawn_object("BARREL", "VictimHouse", 8, 5, 0, &rules)
        .expect("eligible target spawns");
    let source_owner = sim.substrate.entities.get(source_id).unwrap().owner();
    let victim_owner = sim.substrate.entities.get(target_id).unwrap().owner();
    register_computer_houses(&mut sim.houses, &[source_owner, victim_owner]);
    let arm_source_target = |sim: &mut crate::sim::world::Simulation| {
        let (_, mut source_hot) = sim
            .substrate
            .entities
            .hot_slot_mut_for_test(source_id)
            .unwrap();
        set_mission(
            source_hot.mission_mut(),
            MissionType::Attack,
            MissionId::from_known(MissionType::Guard),
        );
        source_hot
            .attack_target_mut()
            .set_for_test(Some(TargetKind::Entity(target_id)));
    };
    arm_source_target(&mut sim);
    sim.substrate
        .entities
        .set_selected_for_test(target_id, true);
    let delay_wh = sim.interner.intern("DelayWH");

    let hit = |sim: &mut crate::sim::world::Simulation| {
        sim.commit_noncombat_aoe_hits(
            &rules,
            None,
            &[EntityDamageEvent::area(
                target_id,
                10,
                0,
                source_id,
                Some(source_owner),
                delay_wh,
            )],
            &mut crate::sim::world::FrameEffects::default(),
        );
    };
    hit(&mut sim);

    let pending = sim
        .substrate
        .entities
        .get(target_id)
        .unwrap()
        .building
        .pending_c4_detonation
        .pending()
        .expect("PostMortem arms the shared timer after callbacks");
    assert_eq!(pending.timer().start_frame(), 0);
    assert_eq!(pending.timer().duration(), 5);
    assert_eq!(pending.source_entity_id(), None);
    let (target, target_core) = sim.substrate.entities.get_with_core(target_id).unwrap();
    let target_status = target_core.status();
    assert_eq!(target_core.health().current(), 1);
    assert!(target_status.is_object_alive() && !target_status.in_limbo());
    assert!(sim.in_logic_vector(target.stable_id()) && target_status.cell_marked());
    assert!(
        !sim.substrate.entities.is_selected(target_id),
        "ObjectClass::Detach_All(1) deselects before detach"
    );
    assert!(sim.substrate.occupancy.contains_entity(8, 5, target_id));
    assert!(!sim.substrate.pending_delete.contains_object(&target_id));
    assert_eq!(
        target.seldom.kill_record.killer(),
        None,
        "the synchronous callback consumes attribution before HP1 restore"
    );
    let source_mission = sim.substrate.entities.mission(source_id).unwrap();
    assert_eq!(
        source_mission.current().known(),
        Some(MissionType::Guard)
    );
    assert!(sim.substrate.entities.attack_target_of(source_id).is_none());
    assert_eq!(sim.houses[&victim_owner].stats().buildings_lost(), 1);
    assert_eq!(sim.houses[&source_owner].stats().buildings_killed(), 1);
    assert_eq!(sim.houses[&source_owner].economy().score(), 700);

    let events = sim.lifecycle_test_events_for_test();
    let kill_index = events
        .iter()
        .position(|event| {
            *event
                == (LifecycleTestEvent::RecordKillBookkeeping {
                    stable_id: target_id,
                })
        })
        .expect("kill callback was traced");
    let destroy_index = events
        .iter()
        .position(|event| {
            *event
                == LifecycleTestEvent::DestroyNotifyBoundary {
                    stable_id: target_id,
                }
        })
        .expect("Destroy notify boundary was traced");
    let radio_index = events
        .iter()
        .position(|event| {
            *event
                == (LifecycleTestEvent::DestroyRadioBreakCompleted {
                    stable_id: target_id,
                })
        })
        .expect("Building Destroy broadcasts BREAK");
    let deselect_index = events
        .iter()
        .position(|event| {
            *event
                == (LifecycleTestEvent::DestroyDeselected {
                    stable_id: target_id,
                })
        })
        .expect("Object Destroy deselects");
    let source_detach_index = events
        .iter()
        .position(|event| {
            matches!(
                event,
                LifecycleTestEvent::UninitRemovalListenerVisited {
                    expired_id,
                    listener_id,
                    target_alive: true,
                    target_in_limbo: false,
                } if *expired_id == target_id && *listener_id == source_id
            )
        })
        .expect("represented source receives pointer expiry");
    assert!(
        kill_index < radio_index
            && radio_index < deselect_index
            && deselect_index < destroy_index
            && destroy_index < source_detach_index
    );
    assert!(!events.iter().any(|event| {
        matches!(
            event,
            LifecycleTestEvent::UninitClassPre { stable_id }
                | LifecycleTestEvent::UninitAliveCleared { stable_id }
                | LifecycleTestEvent::PendingDeleteQueued { stable_id }
                if *stable_id == target_id
        )
    }));

    // A later equal candidate is longer than the four frames remaining. Native
    // keeps the original timer bytes, but reruns Object's exact-zero callbacks.
    let original_pending = pending;
    sim.session.set_binary_frame_for_test(1);
    arm_source_target(&mut sim);
    sim.clear_lifecycle_test_events_for_test();
    hit(&mut sim);
    let (target, target_core) = sim.substrate.entities.get_with_core(target_id).unwrap();
    let target_status = target_core.status();
    assert_eq!(target_core.health().current(), 1);
    assert_eq!(
        target.building.pending_c4_detonation.pending(),
        Some(original_pending)
    );
    assert!(target_status.is_object_alive() && sim.in_logic_vector(target.stable_id()));
    assert!(sim.substrate.occupancy.contains_entity(8, 5, target_id));
    assert!(!sim.substrate.pending_delete.contains_object(&target_id));
    assert_eq!(sim.houses[&victim_owner].stats().buildings_lost(), 2);
    assert_eq!(sim.houses[&source_owner].stats().buildings_killed(), 2);
    assert_eq!(sim.houses[&source_owner].economy().score(), 1_400);
    assert!(sim.lifecycle_test_events_for_test().iter().any(|event| {
        *event
            == (LifecycleTestEvent::RecordKillBookkeeping {
                stable_id: target_id,
            })
    }));
    assert!(
        sim.substrate
            .entities
            .attack_target_of(source_id)
            .is_none()
    );
}

/// The death arm's gate, then the payload it admits.
fn death_arm_payload(
    rules: &RuleSet,
    obj: &crate::rules::object_type::ObjectType,
    veterancy: u16,
    current_weapon_number: i32,
    current_weapon: Option<&str>,
    interner: &mut StringInterner,
) -> Option<(i32, InternedId, InternedId)> {
    let numbered_weapon =
        super::combat_weapon::weapon_for_index(obj, veterancy, current_weapon_number)
            .and_then(|record| record.weapon_id)
            .and_then(|weapon_id| rules.weapon(weapon_id));
    let current_weapon = current_weapon.and_then(|weapon_id| rules.weapon(weapon_id));
    super::death_arm_explodes(obj, veterancy, numbered_weapon)
        .then(|| super::fire_death_weapon_payload(rules, obj, current_weapon, interner))
        .flatten()
        .map(|payload| (payload.damage, payload.warhead, payload.weapon_ref))
}

#[test]
fn gsi_04_07_damage_death_weapon_gate_selection_and_native_damage() {
    let ini = IniFile::from_str(
        "[InfantryTypes]\n\
         [VehicleTypes]\n0=FV\n1=NANRCT\n2=SLOTGATE\n3=DEFAULTED\n4=CURRENT\n5=EARLYDEFAULT\n\
         [AircraftTypes]\n\
         [BuildingTypes]\n\
         [FV]\nStrength=200\nArmor=light\nPrimary=HoverMissile\nDeathWeapon=CRNuke\n\
         [NANRCT]\nStrength=1000\nArmor=concrete\nExplodes=yes\nDeathWeapon=NukePayload\nDeathWeaponDamageModifier=.5\n\
         [SLOTGATE]\nStrength=100\nArmor=light\nPrimary=Ordinary\nSecondary=SuicideGun\nDeathWeapon=SlotBoom\n\
         [DEFAULTED]\nStrength=601\nArmor=light\nExplodes=yes\n\
         [CURRENT]\nStrength=100\nArmor=light\nExplodes=yes\nPrimary=Ordinary\nDeathWeaponDamageModifier=.5\n\
         [EARLYDEFAULT]\nStrength=1\nSecondary=DefaultDeath\n\
         [HoverMissile]\nDamage=25\nWarhead=OrdinaryWH\n\
         [CRNuke]\nDamage=999\nWarhead=NukeWH\n\
         [NukePayload]\nDamage=600\nWarhead=NukeWH\n\
         [Ordinary]\nDamage=40\nWarhead=OrdinaryWH\n\
         [SuicideGun]\nDamage=40\nWarhead=OrdinaryWH\nSuicide=yes\n\
         [SlotBoom]\nDamage=225\nWarhead=SlotWH\n\
         [DefaultDeath]\nDamage=999\nWarhead=DefaultWH\n\
         [CombatDamage]\nDeathWeapon=DefaultDeath\n\
         [OrdinaryWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [NukeWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [SlotWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [DefaultWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    );
    let rules = RuleSet::from_ini(&ini).expect("death-weapon producer rules");
    let mut interner = test_interner();

    assert_eq!(
        death_arm_payload(
            &rules,
            rules.object("FV").unwrap(),
            0,
            0,
            None,
            &mut interner,
        ),
        None,
        "DeathWeapon without Explodes/current Suicide is inert (stock FV shape)"
    );

    let (nanrct_damage, nanrct_wh, nanrct_weapon) = death_arm_payload(
        &rules,
        rules.object("NANRCT").unwrap(),
        0,
        0,
        None,
        &mut interner,
    )
    .unwrap();
    assert_eq!(nanrct_damage, 300, "ftol(600 * 0.5f) must be 300");
    assert_eq!(interner.resolve(nanrct_wh), "NukeWH");
    assert_eq!(interner.resolve(nanrct_weapon), "NukePayload");

    assert_eq!(
        death_arm_payload(
            &rules,
            rules.object("SLOTGATE").unwrap(),
            0,
            0,
            None,
            &mut interner,
        ),
        None,
        "ordinary current Primary does not admit the helper"
    );
    // The gate reads the weapon at CurrentWeaponNumber (`GetWeapon(+0x138)`).
    let (suicide_damage, suicide_wh, suicide_weapon) = death_arm_payload(
        &rules,
        rules.object("SLOTGATE").unwrap(),
        0,
        1,
        Some("Ordinary"),
        &mut interner,
    )
    .unwrap();
    assert_eq!(suicide_damage, 225);
    assert_eq!(interner.resolve(suicide_wh), "SlotWH");
    assert_eq!(interner.resolve(suicide_weapon), "SlotBoom");

    // The payload fires GetCurrentWeapon (vtable `+0x3F4`).
    let (current_damage, current_wh, current_weapon) = death_arm_payload(
        &rules,
        rules.object("CURRENT").unwrap(),
        0,
        0,
        Some("Ordinary"),
        &mut interner,
    )
    .unwrap();
    assert_eq!(current_damage, 20);
    assert_eq!(interner.resolve(current_wh), "OrdinaryWH");
    assert_eq!(interner.resolve(current_weapon), "Ordinary");

    let (default_damage, default_wh, default_weapon) = death_arm_payload(
        &rules,
        rules.object("DEFAULTED").unwrap(),
        0,
        0,
        None,
        &mut interner,
    )
    .unwrap();
    assert_eq!(
        default_damage, 300,
        "Rules fallback is ftol(Strength * 0.5)"
    );
    assert_eq!(interner.resolve(default_wh), "DefaultWH");
    assert_eq!(interner.resolve(default_weapon), "DefaultDeath");
}

#[test]
fn v3_killing_aoe_emits_exactly_one_detonation_anim() {
    // V3 splash kills a low-HP target with no Explosion= list. Only ONE
    // detonation occurred, so ONE AnimList anim starts; the kill adds none.
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n\n\
         [VehicleTypes]\n0=MTNK\n1=WEAK\n\n\
         [AircraftTypes]\n\n\
         [BuildingTypes]\n\n\
         [MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nPrimary=V3W\n\n\
         [WEAK]\nStrength=10\nArmor=heavy\nSpeed=6\n\n\
         [V3W]\nDamage=200\nROF=20\nRange=10\nWarhead=V3WH\n\n\
         [Animations]\n0=V3EXP\n\
         [V3WH]\nCellSpread=1\nPercentAtMax=1\nAnimList=V3EXP\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("v3 kill test rules should parse");
    initialize_fixture_anim_types(&mut rules);

    let mut store = EntityStore::new();
    insert_live(&mut store, make_entity(1, "MTNK", 5, 5, 300));
    insert_live(&mut store, make_entity(2, "WEAK", 8, 5, 10)); // dies in one hit
    let mut interner = test_interner();
    install_entity_attack_target_for_test(&mut store, 1, 2);

    align_attackers_to_targets(&mut store);
    let result = tick(&mut store, &rules, &mut interner, 0, &mut SimRng::new(1));

    assert_eq!(
        result.consequences.effects().despawned_ids.len(),
        1,
        "target must die (test setup invariant)"
    );
    assert_eq!(
        result.fixture_anims.len(),
        1,
        "kill must start exactly one anim — no double from the kill handler"
    );
}

/// Fire_Death_Weapon's bullet takes DetonateAtCoord's tail (`0x00469AA4`)
/// inside the dying object's ReceiveDamage: an Inviso death weapon scatters
/// its anim by one raw Scenario draw, ahead of the outer shot's anim, and
/// draws no cluster successor (`0x0070D782` calls DetonateAtCoord directly).
// Phobos `ROF.RandomDelay` (`0x006FD0B5`) redraws the full-rearm jitter, so
// this stock golden only holds without the capability.
#[cfg(not(feature = "phobos"))]
#[test]
fn an_inviso_death_weapon_scatters_its_anim_inside_the_receiver() {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n\n\
         [VehicleTypes]\n0=TNK\n1=DEMO\n\n\
         [AircraftTypes]\n\n\
         [BuildingTypes]\n\n\
         [TNK]\nStrength=300\nArmor=heavy\nSpeed=6\nPrimary=TANKW\n\n\
         [DEMO]\nStrength=100\nArmor=light\nSpeed=6\nPrimary=DEMOW\nExplodes=yes\n\n\
         [TANKW]\nDamage=100\nROF=20\nRange=10\nWarhead=TANKHIT\n\n\
         [DEMOW]\nDamage=200\nROF=50\nRange=4\nProjectile=DEMOP\nWarhead=DEMOWH\n\n\
         [DEMOP]\nInviso=yes\n\n\
         [TANKHIT]\nCellSpread=0\nPercentAtMax=1\nAnimList=TANKEXP\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\n\
         [Animations]\n0=TANKEXP\n1=UCEXPLOD\n\
         [DEMOWH]\nCellSpread=2\nPercentAtMax=0.5\nAnimList=UCEXPLOD\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("Inviso demo rules should parse");
    initialize_fixture_anim_types(&mut rules);

    let mut store = EntityStore::new();
    insert_live(&mut store, make_entity(1, "TNK", 5, 5, 300));
    insert_live(&mut store, make_entity(2, "DEMO", 8, 5, 100));
    let mut interner = test_interner();
    install_entity_attack_target_for_test(&mut store, 1, 2);

    let mut scenario_rng = SimRng::new(1);
    let mut expected_rng = scenario_rng.clone();
    // FireAt's GetROF jitter, then the death weapon's scatter around its
    // GetCoords. The tank's shot names no BulletType: no scatter, no cluster.
    expected_rng.next_range_u32_inclusive(0, 2);
    let demo = (8, 5, SimFixed::from_num(128), SimFixed::from_num(128));
    let death_anim = inviso_scatter::scatter_inviso_effect_coord(
        crate::map::cell_index::CellGrid::Retail,
        &mut expected_rng,
        demo.0,
        demo.1,
        demo.2,
        demo.3,
    );
    align_attackers_to_targets(&mut store);
    let result = tick(&mut store, &rules, &mut interner, 0, &mut scenario_rng);

    assert_eq!(scenario_rng.logical_state(), expected_rng.logical_state());
    assert_eq!(store.health(2).unwrap().current(), 0);
    let ucexplod = interner.intern("UCEXPLOD");
    let tankexp = interner.intern("TANKEXP");
    assert_eq!(
        result
            .fixture_anims
            .iter()
            .map(|anim| anim.type_id)
            .collect::<Vec<_>>(),
        vec![ucexplod, tankexp]
    );
    assert_eq!(constructed_anim_coord(&result.fixture_anims[0]), death_anim);
    assert_ne!(death_anim, demo, "seed 1 moves the anim");
}

/// A dying building throws its debris from its GetCoords (`vtable+0x48` at
/// `0x007024FC`), which for a building is the foundation centre
/// (`BuildingClass::GetCoords @ 0x00447AC0`: Location + (W*128 - 128,
/// H*128 - 128)), 20 leptons up — not from its top-left cell.
#[test]
fn a_dying_buildings_debris_leaves_from_its_centre() {
    let ini = IniFile::from_str(
        "[General]\nMetallicDebris=DBRIS1LG\n\
         [VehicleTypes]\n0=MTNK\n\
         [BuildingTypes]\n0=BIG\n\
         [MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nCost=700\nPrimary=105mm\n\
         [BIG]\nStrength=1\nArmor=heavy\nMinDebris=1\nMaxDebris=2\n\
         [105mm]\nDamage=65\nROF=50\nRange=6\nWarhead=AP\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    );
    let art = IniFile::from_str("[BIG]\nFoundation=3x3\n");
    let rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art)
        .expect("building debris fixture parses");

    let mut store = EntityStore::new();
    let _ = test_intern("BIG");
    let mut building = make_structure_entity(2, "BIG", 8, 5, 0, 1);
    // Construction stamps the type's `Foundation=3x3`.
    building
        .seldom
        .type_facts
        .set_foundation_for_test("3x3".to_string().into());
    let location = (
        8 * 256 + building.position.sub_x().to_num::<i32>(),
        5 * 256 + building.position.sub_y().to_num::<i32>(),
    );
    insert_live(&mut store, building);
    let mut interner = test_interner();

    let effects = run_combat_death_handoff(&mut store, &rules, &mut interner, &[2], &[]);

    let debris = interner.intern("DBRIS1LG");
    let spawns: Vec<_> = effects
        .explosion_effects
        .iter()
        .filter(|effect| effect.shp_name == debris)
        .map(|effect| effect.death.expect("an exact construction").coord)
        .collect();
    assert_eq!(spawns.len(), 1, "MinDebris=1, MaxDebris=2 pins one piece");
    assert_eq!(
        (spawns[0].x, spawns[0].y),
        (location.0 + 256, location.1 + 256),
        "one cell in from the top-left for a 3x3"
    );
}

/// A destroyed harvester throws `[VoxelAnims]` tyres, and its budget never
/// reaches the SHP arms.
///
/// gamemd-derived: with `DebrisTypes.Count > 0` the loop at `0x007022FE`
/// drains the budget to zero before either SHP arm is tested, so a type that
/// names `DebrisTypes=` throws VXL debris and nothing else. All 36 stock
/// `DebrisTypes=` lines name `TIRE`, and 32 of the 36 reach the block in gamemd
/// — `CMON`, `FV`, `HORV` and `HTK` spell `Maxdebris=` and so get the default 0.
/// `[HARV]` spells `MaxDebris=6` exactly, with `DebrisMaximums=4`.
#[test]
fn gsi_05_14_a_dying_harvester_throws_voxel_tires_and_no_shp_debris() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nMetallicDebris=DBRIS1LG,DBRIS2LG,DBRIS3LG\n\
         [VoxelAnims]\n1=TIRE\n\
         [TIRE]\nElasticity=0.8\nMinAngularVelocity=12.0\nMaxAngularVelocity=24.0\n\
         MinZVel=28.0\nMaxZVel=32.0\nMaxXYVel=10.0\nDuration=150\n\
         [VehicleTypes]\n0=MTNK\n1=HTNK\n\
         [MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nCost=700\nPrimary=105mm\n\
         [HTNK]\nStrength=1\nArmor=heavy\nSpeed=4\nCost=900\nPrimary=105mm\n\
         MinDebris=5\nMaxDebris=6\nDebrisTypes=TIRE\nDebrisMaximums=4\n\
         [105mm]\nDamage=65\nROF=50\nRange=6\nWarhead=AP\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("voxel-debris fixture parses");

    let mut store = EntityStore::new();
    insert_live(
        &mut store,
        make_entity_owned(1, "MTNK", 5, 5, 300, "Soviet"),
    );
    let _ = test_intern("HTNK");
    insert_live(
        &mut store,
        make_entity_owned(2, "HTNK", 8, 5, 1, "Americans"),
    );
    let mut interner = test_interner();
    install_entity_attack_target_for_test(&mut store, 1, 2);
    align_attackers_to_targets(&mut store);

    let result = tick(&mut store, &rules, &mut interner, 0, &mut SimRng::new(5));

    // MinDebris == MaxDebris - 1 pins the budget at 5 with no draw, and the
    // loop drains exactly that many.
    assert_eq!(result.consequences.effects().voxel_debris.len(), 5);
    let names: Vec<&str> = result
        .consequences
        .effects()
        .explosion_effects
        .iter()
        .map(|effect| interner.resolve(effect.shp_name))
        .collect();
    assert!(
        !names.iter().any(|n| n.starts_with("DBRI")),
        "the voxel loop spends the whole budget: {names:?}"
    );
    // ObjectUnlimbo7494E9 retains the wreck Location; only Bounce gets
    // the constructor's ten-lepton lift74950C before its first AI visit.
    for piece in &result.consequences.effects().voxel_debris {
        assert_eq!(piece.object.duration(), 150);
        assert_eq!(piece.object.world_coord().z, 0);
        assert_eq!(piece.object.bounce().position_leptons().z, 10);
    }
}

/// A type with `MaxDebris=0` costs the shared stream nothing.
///
/// `TEST ECX,ECX / JLE 0x00702572` at `0x00702291` skips the whole block above
/// the budget draw. No `[InfantryTypes]` section authors `MaxDebris=` at all —
/// 0 of the 65 — so this is the common case, and consuming a draw here would
/// shift the cursor for every later consumer in the tick.
#[test]
fn gsi_05_14_a_type_without_maxdebris_takes_no_draw() {
    let ini = "[General]\nMetallicDebris=DBRIS1LG,DBRIS2LG,DBRIS3LG\n\
         [VehicleTypes]\n0=MTNK\n1=HTNK\n\
         [MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nCost=700\nPrimary=105mm\n\
         [HTNK]\nStrength=1\nArmor=heavy\nSpeed=4\nCost=900\nPrimary=105mm\n\
         [105mm]\nDamage=65\nROF=50\nRange=6\nWarhead=AP\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n";
    let rules = RuleSet::from_ini(&IniFile::from_str(ini)).expect("no-debris fixture parses");

    let mut store = EntityStore::new();
    insert_live(
        &mut store,
        make_entity_owned(1, "MTNK", 5, 5, 300, "Soviet"),
    );
    let _ = test_intern("HTNK");
    insert_live(
        &mut store,
        make_entity_owned(2, "HTNK", 8, 5, 1, "Americans"),
    );
    let mut interner = test_interner();
    install_entity_attack_target_for_test(&mut store, 1, 2);
    align_attackers_to_targets(&mut store);

    let result = tick(&mut store, &rules, &mut interner, 0, &mut SimRng::new(64));
    assert!(result.consequences.effects().voxel_debris.is_empty());
    let names: Vec<&str> = result
        .consequences
        .effects()
        .explosion_effects
        .iter()
        .map(|effect| interner.resolve(effect.shp_name))
        .collect();
    assert!(
        !names.iter().any(|n| n.starts_with("DBRI")),
        "no MaxDebris= means no debris at all: {names:?}"
    );
}

/// Phobos `Explodes.KillPassengers=false` (hook `0x702603`) skips only the
/// inlined KillPassengers loop, so the transport's passengers escape instead
/// of dying with it. The unset key and an explicit `yes` keep the stock death.
fn passenger_survives_transport_death(kill_passengers: Option<bool>) -> bool {
    use crate::sim::passenger::{PassengerCargo, PassengerRole};

    let key = match kill_passengers {
        Some(value) => format!(
            "Explodes.KillPassengers={}\n",
            if value { "yes" } else { "no" }
        ),
        None => String::new(),
    };
    let ini = crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[VehicleTypes]\n0=TRAN\n1=SOURCE\n\
         [InfantryTypes]\n0=E1\n\
         [BuildingTypes]\n\
         [Warheads]\n0=WH\n\
         [TRAN]\nStrength=100\nArmor=heavy\nPassengers=1\nSizeLimit=1\nExplodes=yes\n{key}\
         [SOURCE]\nStrength=100\nArmor=heavy\n\
         [E1]\nStrength=100\nArmor=none\nSpeed=4\n\
         Locomotor={{4A582744-9839-11D1-B709-00A024DDAFD1}}\nMovementZone=Infantry\nSpeedType=Foot\n\
         [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
    ));
    let rules = RuleSet::from_ini(&ini).expect("passenger fixture parses");
    let mut sim = crate::sim::world::Simulation::new();
    let _path_grid = crate::sim::arena_fixture::flat_arena(&mut sim, &rules);

    let source = sim
        .spawn_object("SOURCE", "Owner", 9, 10, 0, &rules)
        .expect("source spawns");
    let transport = sim
        .spawn_object("TRAN", "Owner", 10, 10, 0, &rules)
        .expect("transport spawns");
    let passenger = sim
        .spawn_object("E1", "Owner", 11, 10, 0, &rules)
        .expect("passenger spawns");
    let owner = sim.substrate.entities.get(transport).unwrap().owner();
    register_computer_houses(&mut sim.houses, &[owner]);

    assert_eq!(
        sim.techno_limbo_with_rules(passenger, &rules),
        crate::sim::world::ConcealOutcome::Concealed
    );
    sim.substrate
        .entities
        .get_mut(passenger)
        .unwrap()
        .set_passenger_role_for_test(PassengerRole::boarded_for_test(transport, false));
    let mut cargo = PassengerCargo::new(1, 1.0);
    cargo.board_forced_chain(&[(passenger, 1.0)]);
    sim.substrate
        .entities
        .get_mut(transport)
        .unwrap()
        .set_passenger_role_for_test(PassengerRole::transport(cargo));

    let warhead = sim.interner.intern("WH");
    sim.commit_noncombat_aoe_hits(
        &rules,
        None,
        &[EntityDamageEvent::area(
            transport, 1000, 0, source, None, warhead,
        )],
        &mut crate::sim::world::FrameEffects::default(),
    );

    sim.substrate
        .entities
        .status(passenger)
        .is_some_and(|status| status.is_object_alive() && !status.in_limbo())
}

#[test]
fn phobos_explodes_kill_passengers_keeps_the_cargo_alive() {
    assert!(
        !passenger_survives_transport_death(None),
        "stock Explodes=yes kills the passengers"
    );
    assert!(
        !passenger_survives_transport_death(Some(true)),
        "an explicit yes keeps the stock death"
    );
    assert!(
        passenger_survives_transport_death(Some(false)),
        "Explodes.KillPassengers=no lets the passengers escape"
    );
}

/// Phobos `Explodes.DuringBuildup=false` (hook `0x702603`) makes a building
/// being built or sold skip its passenger loop and death weapon, like
/// `Explodes=no`. The nearby victim is in the death weapon's blast.
fn building_death_weapon_hits_victim(during_buildup: Option<bool>, mission: MissionType) -> bool {
    let key = match during_buildup {
        Some(value) => format!(
            "Explodes.DuringBuildup={}\n",
            if value { "yes" } else { "no" }
        ),
        None => String::new(),
    };
    let ini = crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[BuildingTypes]\n0=BUILD\n\
         [VehicleTypes]\n0=TANK\n1=SOURCE\n\
         [AircraftTypes]\n\
         [Weapons]\n0=BOOM\n\
         [Warheads]\n0=WH\n\
         [BUILD]\nStrength=1000\nArmor=concrete\nExplodes=yes\nDeathWeapon=BOOM\n{key}\
         [TANK]\nStrength=1000\nArmor=heavy\n\
         [SOURCE]\nStrength=1000\nArmor=heavy\n\
         [BOOM]\nDamage=1000\nRange=2\nWarhead=WH\n\
         [WH]\nCellSpread=1\nPercentAtMax=1\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
    ));
    let rules = RuleSet::from_ini(&ini).expect("buildup fixture parses");
    let mut sim = crate::sim::world::Simulation::new();
    let _path_grid = crate::sim::arena_fixture::flat_arena(&mut sim, &rules);

    let building = sim
        .spawn_object("BUILD", "Owner", 10, 10, 0, &rules)
        .expect("building spawns");
    let victim = sim
        .spawn_object("TANK", "Victim", 11, 10, 0, &rules)
        .expect("victim spawns");
    let source = sim
        .spawn_object("SOURCE", "Owner", 9, 10, 0, &rules)
        .expect("source spawns");
    let building_owner = sim.substrate.entities.get(building).unwrap().owner();
    let victim_owner = sim.substrate.entities.get(victim).unwrap().owner();
    register_computer_houses(&mut sim.houses, &[building_owner, victim_owner]);
    set_mission(
        sim.substrate
            .entities
            .mission_mut_for_test(building)
            .unwrap(),
        mission,
        MissionId::from_known(mission),
    );

    let warhead = sim.interner.intern("WH");
    sim.commit_noncombat_aoe_hits(
        &rules,
        None,
        &[EntityDamageEvent::area(
            building, 5000, 0, source, None, warhead,
        )],
        &mut crate::sim::world::FrameEffects::default(),
    );

    sim.substrate
        .entities
        .health(victim)
        .is_none_or(|health| health.current() <= 0)
}

/// A building with a `TargetCoordOffset=` two cells east of its centre, and a
/// vehicle with the same key, both `Explodes=yes`.
fn offset_death_weapon_rules(phobos: bool, shot: &str, warhead: &str) -> RuleSet {
    let ini = crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[BuildingTypes]\n0=BUILD\n[VehicleTypes]\n0=TANK\n1=BOMB\n\
         [BUILD]\nStrength=1000\nArmor=concrete\nExplodes=yes\nDeathWeapon=BOOM\n\
         TargetCoordOffset=512,0,0\n\
         [BOMB]\nStrength=1000\nArmor=heavy\nExplodes=yes\nDeathWeapon=BOOM\n\
         TargetCoordOffset=512,0,0\n\
         [TANK]\nStrength=10000\nArmor=heavy\n\
         [BOOM]\nDamage=1000\nWarhead=WH\nProjectile=SHOT\n\
         [SHOT]\n{shot}\
         [WH]\nCellSpread=1\nPercentAtMax=1\n{warhead}\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
    ));
    let mut rules = RuleSet::from_ini(&ini).expect("offset fixture parses");
    rules.set_phobos_for_test(phobos);
    rules
}

/// Phobos has a death weapon's bullet reach its owner like any shot
/// (`0x0070D77F`), so a destroyed Shipyard goes off at the point where shots
/// hit it, beside the ships in front of it, not at its centre.
#[test]
fn with_phobos_a_building_blows_up_at_its_target_offset() {
    for (phobos, hit) in [(false, [true, false]), (true, [false, true])] {
        let rules = offset_death_weapon_rules(phobos, "Inviso=yes\n", "");
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 11);
        let building = sim
            .spawn_object("BUILD", "Americans", 10, 10, 0, &rules)
            .unwrap();
        // One cell from the centre, and one from the point two cells east.
        let tanks = [9, 13].map(|x| {
            sim.spawn_object("TANK", "Russians", x, 10, 0, &rules)
                .unwrap()
        });
        let warhead = sim.interner.intern("WH");
        let blow = EntityDamageEvent::area(building, 5000, 0, tanks[0], None, warhead);
        let effects = &mut crate::sim::world::FrameEffects::default();
        sim.commit_noncombat_aoe_hits(&rules, None, &[blow], effects);
        let hurt =
            tanks.map(|tank| sim.substrate.entities.health(tank).unwrap().current() < 10_000);
        assert_eq!(hurt, hit, "Phobos {phobos}");
    }
}

/// `BulletClass::Explode` (`0x00468D80`) leaves the bullet where it is for an
/// `Inaccurate=`, `Airburst=` or `Splits=` shot and an `EMEffect=` warhead,
/// and only a building has the offset. Of these Phobos asks an `Inviso=` shot
/// for `Inaccurate=` only (`0x00468E61`, `0x00468E9F`).
#[test]
fn a_death_weapon_takes_the_offset_only_where_any_shot_does() {
    let moved = |phobos, kind: &str, shot: &str, warhead: &str| {
        let rules = offset_death_weapon_rules(phobos, shot, warhead);
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 11);
        let id = sim
            .spawn_object(kind, "Americans", 10, 10, 0, &rules)
            .unwrap();
        let impact = crate::sim::combat::death_weapon_detonation(
            &mut sim.interner,
            &sim.substrate,
            &sim.map.resolved_terrain,
            id,
            &rules,
            None,
        )
        .unwrap()
        .impact;
        let at = |x| crate::sim::projectile::ProjectileCoord::new(x, 10 * 256 + 128, impact.z);
        assert!([at(10 * 256 + 128), at(12 * 256 + 128)].contains(&impact));
        impact == at(12 * 256 + 128)
    };
    assert!(moved(true, "BUILD", "", ""));
    assert!(!moved(false, "BUILD", "", ""));
    assert!(!moved(true, "BOMB", "", ""));
    assert!(!moved(true, "BUILD", "Inaccurate=yes\n", ""));
    assert!(!moved(true, "BUILD", "Inviso=yes\nInaccurate=yes\n", ""));
    for (shot, warhead) in [
        ("Airburst=yes\n", ""),
        ("Splits=yes\n", ""),
        ("", "EMEffect=yes\n"),
    ] {
        assert!(!moved(true, "BUILD", shot, warhead), "{shot}{warhead}");
        let shot = format!("Inviso=yes\n{shot}");
        assert!(moved(true, "BUILD", &shot, warhead), "{shot}{warhead}");
    }
}

#[test]
fn phobos_explodes_during_buildup_skips_the_death_weapon() {
    assert!(
        building_death_weapon_hits_victim(None, MissionType::Construction),
        "stock explodes while the building is being built"
    );
    assert!(
        building_death_weapon_hits_victim(Some(true), MissionType::Construction),
        "an explicit yes keeps the stock death weapon"
    );
    assert!(
        !building_death_weapon_hits_victim(Some(false), MissionType::Construction),
        "Explodes.DuringBuildup=no suppresses the death weapon while building"
    );
    assert!(
        !building_death_weapon_hits_victim(Some(false), MissionType::Selling),
        "Explodes.DuringBuildup=no suppresses the death weapon while selling"
    );
    assert!(
        building_death_weapon_hits_victim(Some(false), MissionType::Guard),
        "the key only covers construction and selling"
    );
}

/// A building's death weapon next to a tank: the damage the tank takes, the
/// next object ID and the random numbers after it.
fn building_death_weapon_bullet(
    phobos: bool,
    client: Option<crate::rules::cncnet_client::CncnetClient>,
    cluster: i32,
    anims: &str,
) -> (i32, i32, crate::sim::rng::SimRng) {
    use crate::rules::art_data::ArtRegistry;
    use crate::sim::native_identity::{NativeUniqueIdCursor, next_native_runtime_id};
    let ini = crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[BuildingTypes]\n0=BUILD\n[VehicleTypes]\n0=TANK\n\
         [BUILD]\nStrength=1000\nArmor=concrete\nExplodes=yes\nDeathWeapon=BOOM\n\
         [TANK]\nStrength=10000\nArmor=heavy\n\
         [BOOM]\nDamage=1000\nWarhead=WH\nProjectile=SHOT\n\
         [SHOT]\nInviso=yes\nCluster={cluster}\n\
         [Animations]\n0=BANG\n\
         [WH]\nCellSpread=6\nPercentAtMax=1\nAnimList={anims}\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
    ));
    let mut rules = RuleSet::from_ini(&ini).expect("death weapon fixture parses");
    rules.replace_art_registry_for_test(ArtRegistry::from_ini(&IniFile::from_str(
        "[BANG]\nEnd=10\nRate=100\n",
    )));
    rules.bind_anim_frame_count_for_test("BANG", 10);
    rules.set_phobos_for_test(phobos);
    rules.set_recording_for_test(client.map(crate::rules::recording_rules::RecordingRules::new));
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 11);
    sim.native_unique_ids = Some(NativeUniqueIdCursor::for_synthetic_simulation());
    let building = sim
        .spawn_object("BUILD", "Americans", 10, 10, 0, &rules)
        .unwrap();
    let tank = sim
        .spawn_object("TANK", "Russians", 11, 10, 0, &rules)
        .unwrap();
    let warhead = sim.interner.intern("WH");
    let hit = EntityDamageEvent::area(building, 5000, 0, tank, None, warhead);
    let effects = &mut crate::sim::world::FrameEffects::default();
    sim.commit_noncombat_aoe_hits(&rules, None, &[hit], effects);
    let health = sim.substrate.entities.health(tank).unwrap().current();
    let next = next_native_runtime_id(&mut sim.native_unique_ids);
    (10_000 - health, next, sim.scenario_rng.clone())
}

/// In a recorded match the death weapon's bullet takes an object ID, and the
/// clients' Phobos makes it burst once per `Cluster=` and draw the next place
/// after each. In any other match it is one blast that draws nothing.
#[test]
fn a_recorded_death_weapon_goes_off_like_any_bullet() {
    use crate::rules::cncnet_client::CncnetClient::{V9_5_3, V9_5_4};
    let blast = |phobos, client, cluster| building_death_weapon_bullet(phobos, client, cluster, "");
    let (damage, next, rng) = blast(true, None, 1);
    assert_eq!(damage, 1000);
    for client in [V9_5_3, V9_5_4] {
        let (recorded_damage, recorded_next, recorded_rng) = blast(true, Some(client), 1);
        assert_eq!((recorded_damage, recorded_next), (damage, next + 1));
        let mut expected = rng.clone();
        // The invisible impact's own scatter, then the next place.
        expected.next_u32();
        expected.next_range_i32_inclusive(0x100, 0x200);
        expected.next_u32();
        assert_eq!(recorded_rng.native_state_hex(), expected.native_state_hex());
        // Its animation stays where that scatter put it and draws nothing.
        let (_, shown_next, shown_rng) =
            building_death_weapon_bullet(true, Some(client), 1, "BANG");
        assert_eq!(shown_next, recorded_next + 1);
        assert_eq!(shown_rng.native_state_hex(), expected.native_state_hex());
        let twice = blast(true, Some(client), 2);
        assert_eq!(twice.0, 2000);
    }
    assert_eq!(blast(true, None, 2).0, 1000);
    // The bullet is the original's; only its burst comes from Phobos.
    let (_, _, plain) = blast(false, None, 1);
    let (_, plain_next, plain_rng) = blast(false, Some(V9_5_3), 1);
    assert_eq!(plain_next, next + 1);
    assert_eq!(plain_rng.native_state_hex(), plain.native_state_hex());
}
