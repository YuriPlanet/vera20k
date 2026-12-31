//! The fire path: sonic gate, cooldown, range, infantry fire frames, garrison
//! fire, guard scans and acquisition, and live object order.

use super::*;

#[test]
fn sonic_active_wave_gate_precedes_target_resolution_and_all_shot_work() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=DLPH\n1=TARGET\n\n\
         [DLPH]\nStrength=200\nArmor=light\nSpeed=8\nPrimary=SonicZap\n\n\
         [TARGET]\nStrength=100\nArmor=wood\n\n\
         [SonicZap]\nDamage=4\nAmbientDamage=10\nROF=20\nRange=6\nWarhead=SonicWH\nIsSonic=yes\n\n\
         [SonicWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,0%,0%\n",
    ))
    .expect("Sonic whole-shot gate fixture");
    let mut entities = EntityStore::new();
    let mut firer = GameEntity::test_default(1, "DLPH", "Americans", 4, 5);
    firer.set_gunner_selection_for_test(1, -1);
    entities.insert(firer);
    entities
        .attack_target_mut_for_test(1)
        .unwrap()
        .set_for_test(Some(TargetKind::Entity(999)));
    let mut interner = test_interner();
    let snap = build_attacker_snapshot(
        entities.get(1).expect("Dolphin"),
        entities.body_facing(1).unwrap(),
        entities.mission(1).unwrap(),
        TargetKind::Entity(999),
        None,
    );
    let mut rng = SimRng::new(0x50_4e_49_43);
    let rng_before = rng.logical_state();
    let rearm_before = entities.rearm_timer(1).unwrap().timer();
    let mut hooks: Option<&mut FixtureTrace> = None;
    let mut emit = CombatEmit::default();

    resolve_attacker_fire(
        &snap,
        &mut entities,
        &rules,
        &mut interner,
        None,
        None,
        &OccupancyGrid::new(),
        None,
        None,
        None,
        None,
        None,
        false,
        17,
        67,
        true,
        &mut rng,
        None,
        &mut hooks,
        &mut emit,
    );

    assert!(emit.fire_events.is_empty());
    assert!(emit.damage_events.is_empty());
    assert_eq!(entities.rearm_timer(1).unwrap().timer(), rearm_before);
    assert!(emit.remove_attack.is_empty());
    assert_eq!(rng.logical_state(), rng_before);
    assert_eq!(entities.get(1).unwrap().current_weapon_number(), 1);
}

/// `InfantryClass::Fire_At_Target`'s tail (`0x00520A57..0x00520AC7`): on the
/// fire frame, a weapon 0 slower than `[CombatDamage] Incoming=` scatters the
/// target's cell away from the shooter. ReadSpeed makes `Incoming=10` 25 and
/// `Speed=5` 12, so a computer tank three cells east of the GI heads further
/// east with a queued Move; at `Speed=10` (25, not below) it stays put,
/// though the GI fires all the same. A shot refused on the fire frame (here
/// by a running rearm) takes the tail too (`0x005209FD..0x00520A51`).
#[test]
fn a_slow_infantry_shot_scatters_its_targets_cell_away_from_the_shooter() {
    use crate::sim::combat::world_fire::FireVisit;
    use crate::sim::components::NavTargetRef;
    for (speed, refused, scatters) in [(5, false, true), (5, true, true), (10, false, false)] {
        let rules = infantry_fire_frame_rules_with(&format!(
            "[CombatDamage]\nIncoming=10\n[M60]\nSpeed={speed}\n\
             [MTNK]\nArmor=light\nLocomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\n"
        ));
        assert_eq!(rules.combat_damage.incoming, 25);
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
        let gi = sim
            .spawn_object("E1", "Americans", 5, 5, 0, &rules)
            .unwrap();
        let tank = sim
            .spawn_object("MTNK", "Russians", 8, 5, 0, &rules)
            .unwrap();
        sim.substrate
            .entities
            .mission_mut_for_test(tank)
            .unwrap()
            .set_current_for_test(MissionId::from_known(MissionType::Guard), 0);
        assert!(install_entity_attack_target_for_test(
            &mut sim.substrate.entities,
            gi,
            tank
        ));
        let fire = |sim: &mut Simulation| {
            sim.commit_fire_visit(
                FireVisit::InfantryTarget(gi),
                &rules,
                None,
                &mut crate::sim::world::FrameEffects::empty(),
            );
        };
        fire(&mut sim);
        assert!(
            sim.substrate
                .entities
                .get(tank)
                .unwrap()
                .navigation
                .nav_com()
                .is_none(),
            "not the fire frame"
        );
        let rearm = crate::sim::timer::CdTimer::started(0, 40);
        if refused {
            sim.substrate
                .entities
                .rearm_timer_mut_for_test(gi)
                .unwrap()
                .set_for_test(rearm);
        }
        let (_, stage) = sim.substrate.entities.get_mut_with_stage(gi).unwrap();
        stage.set_value(2);
        fire(&mut sim);
        let rearm_after = sim.substrate.entities.rearm_timer(gi).unwrap().timer();
        if refused {
            assert_eq!(rearm_after, rearm, "Speed={speed}: the shot is refused");
        } else {
            assert!(rearm_after.duration() > 0, "Speed={speed}: the GI fired");
        }
        let (tank, tank_hot) = sim.substrate.entities.get_with_hot(tank).unwrap();
        if scatters {
            assert!(
                matches!(
                    tank.navigation.nav_com(),
                    Some(NavTargetRef::Cell { rx: 9, .. })
                ),
                "{:?}",
                tank.navigation.nav_com()
            );
            assert_eq!(
                tank_hot.mission().queued(),
                MissionId::from_known(MissionType::Move)
            );
        } else {
            assert_eq!(tank.navigation.nav_com(), None);
            assert_eq!(tank_hot.mission().queued(), MissionId::NONE);
        }
    }
}

#[test]
fn delayed_infantry_fire_cancels_when_target_dies_before_fire_frame() {
    let rules = infantry_fire_frame_rules();
    let mut store = EntityStore::new();
    insert_live(&mut store, make_infantry_entity(1, "E1", 5, 5, 125));
    insert_live(&mut store, make_infantry_entity(2, "E2", 8, 5, 125));
    let mut interner = test_interner();
    install_entity_attack_target_for_test(&mut store, 1, 2);
    let mut main_rng = SimRng::new(1);

    let result = tick(&mut store, &rules, &mut interner, 0, &mut main_rng);
    assert!(result.consequences.fire_events().is_empty());
    assert_eq!(
        store
            .get(1)
            .unwrap()
            .mission_leaf
            .foot_firing_sequence_latch(),
        1
    );
    store.health_mut_for_test(2).unwrap().set_for_test(0);
    set_infantry_stage(&mut store, 1, 2);

    let result = tick(&mut store, &rules, &mut interner, 1, &mut main_rng);

    assert_eq!(
        store
            .get(1)
            .unwrap()
            .mission_leaf
            .foot_firing_sequence_latch(),
        0
    );
    assert_eq!(store.health(2).unwrap().current(), 0);
    assert!(result.consequences.fire_events().is_empty());
    assert!(
        store.attack_target_of(1).is_none(),
        "dead target should cancel delayed shot instead of spawning stale damage"
    );
}

/// No fire path reads shroud or fog: GetFireError `0x006FC0B0`, the class
/// fire routines and Greatest_Threat never call `IsShrouded @ 0x00586360`,
/// and `IsFogged @ 0x005865E0` is a constant false. A target on a cell its
/// attacker's house cannot see is shot like any other.
#[test]
fn an_unseen_target_is_fired_at() {
    let rules: RuleSet = test_rules();
    let mut store = EntityStore::new();
    insert_live(
        &mut store,
        make_entity_owned(1, "MTNK", 5, 5, 300, "Americans"),
    );
    insert_live(
        &mut store,
        make_entity_owned(2, "MTNK", 8, 5, 300, "Soviet"),
    );
    let mut interner = test_interner();
    install_entity_attack_target_for_test(&mut store, 1, 2);
    align_attackers_to_targets(&mut store);

    let fog = FogState::default();
    assert!(!fog.is_cell_visible(test_intern("Americans"), 8, 5));
    let mut occupancy = mark_fixture_entities(&mut store);
    let mut main_rng = SimRng::new(1);
    let result = tick_combat_with_fog(
        &mut store,
        &mut occupancy,
        &rules,
        &mut interner,
        Some(&fog),
        &BTreeMap::<InternedId, PowerState>::new(),
        None,
        None,
        None,
        None,
        0u64,
        100,
        0u32,
        &[],
        None,
        &mut main_rng,
    );

    assert!(!result.consequences.fire_events().is_empty());
    assert!(store.health(2).expect("target alive").current() < 300);
}

/// A terrain-free Guard scan's pick between an enemy one cell away and one
/// five cells away, for an `ART` armed with `shell` (`Range=8`).
fn mapless_guard_pick(shell: &str) -> Option<u64> {
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[InfantryTypes]\n[VehicleTypes]\n0=ART\n1=MTNK\n[AircraftTypes]\n[BuildingTypes]\n\
         [ART]\nStrength=300\nArmor=heavy\nSpeed=6\nPrimary=Shell\n\
         [MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\n\
         [Shell]\nDamage=65\nROF=50\nRange=8\nWarhead=AP\n{shell}\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
    )))
    .expect("mapless scan rules");
    let mut store = EntityStore::new();
    insert_live(
        &mut store,
        make_entity_owned(10, "ART", 5, 5, 300, "Americans"),
    );
    insert_live(
        &mut store,
        make_entity_owned(20, "MTNK", 6, 5, 300, "Soviet"),
    );
    insert_live(
        &mut store,
        make_entity_owned(30, "MTNK", 10, 5, 300, "Soviet"),
    );
    let interner = test_interner();
    let mut fog = FogState::default();
    for x in [6, 10] {
        fog.mark_visible_for_owner(test_intern("Americans"), x, 5);
    }
    let occupancy = mark_fixture_entities(&mut store);
    crate::sim::combat::combat_targeting::greatest_threat_for_entity(
        &store,
        &occupancy,
        &rules,
        &interner,
        10,
        Some(&fog),
        None,
        false,
        crate::sim::combat::ScanMission::Guard,
        None,
        crate::sim::combat::line_of_fire::LineOfFireInputs {
            alliances: Some(&HouseAlliances::default()),
            ..Default::default()
        },
        None,
        None,
        None,
    )
    .object()
}

/// A mapless Guard scan by a human player's guarding `ART` (with `art`) of
/// one enemy `MTNK` (with `target`) a cell away.
fn guarding_pick(art: &str, target: &str, ra2: bool, controller: Option<u64>) -> Option<u64> {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[InfantryTypes]\n[VehicleTypes]\n0=ART\n1=MTNK\n[AircraftTypes]\n[BuildingTypes]\n\
         [ART]\nStrength=300\nArmor=heavy\nSpeed=6\nPrimary=Shell\n{art}\n\
         [MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\n{target}\n\
         [Shell]\nDamage=65\nROF=50\nRange=8\nWarhead=AP\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
    )))
    .expect("guard scan rules");
    rules.set_ra2_for_test(ra2);
    let mut store = EntityStore::new();
    let mut scanner = make_entity_owned(10, "ART", 5, 5, 300, "Americans");
    scanner.hot.mission_mut_for_test().set_current_for_test(
        crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Guard),
        0,
    );
    insert_live(&mut store, scanner);
    let mut vehicle = make_entity_owned(20, "MTNK", 6, 5, 300, "Soviet");
    if let Some(id) = controller {
        *vehicle.seldom.mind_control =
            crate::sim::capture_manager::MindControlLink::controlled_by_for_test(id);
    }
    insert_live(&mut store, vehicle);
    let interner = test_interner();
    let mut fog = FogState::default();
    fog.mark_visible_for_owner(test_intern("Americans"), 6, 5);
    let occupancy = mark_fixture_entities(&mut store);
    crate::sim::combat::combat_targeting::greatest_threat_for_entity(
        &store,
        &occupancy,
        &rules,
        &interner,
        10,
        Some(&fog),
        None,
        false,
        crate::sim::combat::ScanMission::Guard,
        None,
        crate::sim::combat::line_of_fire::LineOfFireInputs {
            alliances: Some(&HouseAlliances::default()),
            ..Default::default()
        },
        None,
        None,
        None,
    )
    .object()
}

#[test]
fn a_captured_school_bus_keeps_its_civilian_protection_only_in_ra2() {
    let bus = "Insignificant=yes\nThreatPosed=0\nPassengers=5";
    for ra2 in [true, false] {
        assert_eq!(guarding_pick("", bus, ra2, None), None);
        assert_eq!(guarding_pick("", "ThreatPosed=0", ra2, None), Some(20));
        assert_eq!(guarding_pick("", bus, ra2, Some(99)), (!ra2).then_some(20));
    }
}

/// Ares `CanPassiveAquire.Guard=no` stops a human player's guarding Foot
/// from scanning (hook 0x4D9920), and `CivilianEnemy=yes` makes an
/// `Insignificant=` candidate an enemy (hook 0x6F826E).
#[test]
fn ares_passive_acquire_and_civilian_enemy_gate_the_guard_scan() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let ares_guarding_pick = |art, target| guarding_pick(art, target, false, None);
    assert_eq!(ares_guarding_pick("", ""), Some(20));
    assert_eq!(ares_guarding_pick("CanPassiveAquire.Guard=no", ""), None);
    assert_eq!(ares_guarding_pick("", "Insignificant=yes"), None);
    assert_eq!(
        ares_guarding_pick("", "Insignificant=yes\nCivilianEnemy=yes"),
        Some(20)
    );
}

/// Without resolved terrain the Guard scan's CanFireAt arm asks the shared
/// mapless range (`in_range::mapless_in_range`), MinimumRange included: the
/// nearer enemy is refused inside it, and the scan takes the other.
#[test]
fn a_mapless_guard_scan_refuses_an_enemy_inside_minimum_range() {
    assert_eq!(mapless_guard_pick(""), Some(20), "the nearer enemy");
    assert_eq!(mapless_guard_pick("MinimumRange=3"), Some(30));
}

#[test]
fn gsi_08_01_unarmed_building_loses_to_a_tank_at_equal_distance() {
    let rules: RuleSet = test_rules();
    let mut store = EntityStore::new();
    insert_live(
        &mut store,
        make_entity_owned(10, "MTNK", 5, 5, 300, "Americans"),
    );
    insert_live(&mut store, make_entity_owned(99, "MTNK", 6, 5, 0, "Soviet")); // dead
    let mut building = make_entity_owned(1, "GAPOWR", 7, 5, 750, "Soviet");
    building.set_category_for_test(crate::map::entities::EntityCategory::Structure);
    insert_live(&mut store, building);
    insert_live(
        &mut store,
        make_entity_owned(200, "MTNK", 7, 5, 300, "Soviet"),
    );
    let interner = test_interner();

    let mut fog = FogState::default();
    fog.mark_visible_for_owner(test_intern("Americans"), 7, 5);
    let occupancy = mark_fixture_entities(&mut store);
    // `TechnoClass::Greatest_Threat @ 0x006F8DF0` with the passive mask.
    let pick = crate::sim::combat::combat_targeting::greatest_threat_for_entity(
        &store,
        &occupancy,
        &rules,
        &interner,
        10,
        Some(&fog),
        None,
        false,
        crate::sim::combat::ScanMission::Guard,
        None,
        crate::sim::combat::line_of_fire::LineOfFireInputs {
            alliances: Some(&HouseAlliances::default()),
            ..Default::default()
        },
        None,
        None,
        None,
    )
    .object();
    // Not a "threat class" tie-break — gamemd has none. `[GAPOWR]` carries no
    // weapon and `ThreatPosed=0`, so the human-attacker building gate at
    // `TechnoClass::Evaluate_Candidate @ 0x006F85AB` refuses it outright and
    // the tank is the only candidate the cell can offer that survives.
    assert!(
        pick == Some(200),
        "an unarmed enemy building is not a legal passive target for a human unit"
    );
}

/// The range in leptons of the weapon SelectWeapon picks against `target`, as
/// Approach reads it ([`combat_weapon::select_weapon_against`]); None for an
/// empty slot.
fn selected_weapon_range(
    attacker: &GameEntity,
    target: &TargetKind,
    sim: &crate::sim::world::Simulation,
    rules: &RuleSet,
    interner: &StringInterner,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> Option<i32> {
    let obj = interner.object_type(attacker.type_ref(), rules)?;
    combat_weapon::select_weapon_against(
        rules,
        attacker,
        obj,
        &combat_weapon::attacker_facts_with_gattling_stage(
            &sim.substrate.entities,
            attacker,
            sim.substrate
                .entities
                .mission(attacker.stable_id())
                .unwrap_or_default(),
            obj,
            sim.substrate.entities.gattling(attacker.stable_id()).stage(),
        ),
        Some(target),
        &sim.substrate.entities,
        &sim.terrain_objects,
        sim.map.overlay_grid.as_ref(),
        sim.session.binary_frame(),
        interner,
        terrain,
        None,
    )
    .and_then(|(_, selected)| selected)
    .map(|selected| selected.weapon.range_leptons)
}

/// `TechnoClass::CanFireAtTarget @ 0x006F7780` is `CanFireAt(target,
/// SelectWeapon(target))` (`0x006F77B0`, then `InRange @ 0x006F7220`), and
/// `FootClass::Approach_Target @ 0x004D5690` measures the same way: neither
/// asks GetFireError. A gun whose warhead cannot hurt the target (T54,
/// ILLEGAL) still has it in range, and Approach still measures with it.
#[test]
fn an_illegal_shot_is_still_in_range() {
    use crate::sim::combat::TargetKind;
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n[VehicleTypes]\n0=MTNK\n1=HTNK\n[AircraftTypes]\n[BuildingTypes]\n\
         [MTNK]\nStrength=300\nArmor=light\nSpeed=6\nPrimary=Pea\n\
         [HTNK]\nStrength=300\nArmor=heavy\nSpeed=6\n\
         [Pea]\nDamage=50\nROF=30\nRange=6\nWarhead=Soft\n\
         [Soft]\nVerses=100%,100%,100%,100%,100%,0%,100%,100%,100%,100%,100%\n",
    ))
    .expect("illegal-shot rules");
    let mut sim = crate::sim::world::Simulation::new();
    insert_live(
        &mut sim.substrate.entities,
        make_entity_owned(1, "MTNK", 2, 2, 300, "Soviet"),
    );
    insert_live(
        &mut sim.substrate.entities,
        make_entity_owned(2, "HTNK", 5, 2, 300, "Americans"),
    );
    sim.interner = test_interner();
    let cells = (0..16u16)
        .flat_map(|ry| {
            (0..16u16).map(move |rx| crate::map::resolved_terrain::test_flat_cell(rx, ry))
        })
        .collect();
    sim.map.resolved_terrain =
        Some(crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(16, 16, cells));
    let target = TargetKind::Entity(2);
    let tank = sim.substrate.entities.get(1).unwrap();
    let code = crate::sim::combat::fire_error_world::FireSubject {
        occupancy: &sim.substrate.occupancy,
        entities: &sim.substrate.entities,
        spawn_managers: &sim.substrate.spawn_managers,
        bombs: &sim.bombs,
        voxel_anims: &sim.substrate.voxel_anims,
        interner: &sim.interner,
        terrain_objects: &sim.terrain_objects,
        session: &sim.session,
        alliances: &sim.house_alliances,
        active_wave_links: &sim.active_wave_links,
        houses: &sim.houses,
        terrain: sim.map.resolved_terrain.as_ref(),
        overlays: sim.map.overlay_grid.as_ref(),
        power_states: &sim.power_states,
        rules: &rules,
        fog: None,
        firer: tank,
        obj: rules.object("MTNK").unwrap(),
        target: Some(target),
        weapon_index: 0,
    }
    .fire_error(false);
    assert_eq!(code, crate::sim::combat::fire_error::FireError::Illegal);

    assert!(can_fire_at_target(
        &sim.substrate.entities,
        &sim.terrain_objects,
        sim.map.overlay_grid.as_ref(),
        sim.session.binary_frame(),
        &rules,
        &sim.interner,
        1,
        &target,
        sim.map.resolved_terrain.as_ref().unwrap(),
        None,
        &crate::sim::combat::line_of_fire::LineOfFireInputs::default(),
    ));
    let range = selected_weapon_range(
        tank,
        &target,
        &sim,
        &rules,
        &sim.interner,
        sim.map.resolved_terrain.as_ref(),
    );
    assert_eq!(range, Some(6 * 256));
}
