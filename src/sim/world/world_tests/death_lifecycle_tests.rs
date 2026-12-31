//! Death and removal lifecycle: fatal transport damage with nested death weapons,
//! ore reduction around crater anims, the deferred-delete dying window, and death
//! debris joining the live order, the hash and the snapshot.

use super::*;
use crate::sim::native_identity::native_identity_cursor;
use crate::sim::native_identity::next_native_runtime_id;

#[test]
fn gsi_04_07_damage_fatal_transport_lifecycle_brackets_nested_death_weapon() {
    fn run(carrier_hp: i32) -> (Simulation, crate::sim::combat::CombatTickResult, u64) {
        let ini = IniFile::from_str(
            "[InfantryTypes]\n0=PASSENGER\n\
             [VehicleTypes]\n0=BOOMER\n1=SHOOTER\n\
             [AircraftTypes]\n\
             [BuildingTypes]\n0=LISTENER\n\
             [Warheads]\n0=KillWH\n1=NoDamageWH\n2=WallWH\n\
             [OverlayTypes]\n0=TESTWALL\n\
             [BOOMER]\nStrength=11\nArmor=heavy\nExplodes=yes\nDeathWeapon=DeathBoom\n\
             [SHOOTER]\nStrength=100\nArmor=heavy\nPrimary=Gun\n\
             [PASSENGER]\nStrength=50\nArmor=none\n\
             [LISTENER]\nStrength=300\nArmor=wood\n\
             [DeathBoom]\nDamage=214\nWarhead=WallWH\n\
             [Gun]\nDamage=1\nROF=50\nRange=8\nWarhead=NoDamageWH\n\
             [KillWH]\nCellSpread=0\nVerses=100%,100%,100%,100%,100%,100%,0%,100%,100%,100%,100%\n\
             [NoDamageWH]\nCellSpread=0\nVerses=100%,100%,100%,0%,100%,100%,100%,100%,100%,100%,100%\n\
             [WallWH]\nCellSpread=.5\nWall=yes\nVerses=100%,100%,100%,100%,100%,100%,50%,100%,100%,100%,100%\n\
             [TESTWALL]\nWall=yes\nArmor=concrete\nStrength=400\n",
        );
        let art = IniFile::from_str("[TESTWALL]\nDamageLevels=2\n");
        let rules = RuleSet::from_ini(&ini).expect("fatal lifecycle rules");
        let registry = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(&ini, Some(&art));
        let mut sim = Simulation::with_seed(1);
        let owner = sim.interner.intern("Americans");
        let enemy = sim.interner.intern("Soviet");

        let mut cargo = crate::sim::passenger::PassengerCargo::new(2, 1.0);
        cargo.board_forced_chain(&[(11, 1.0)]);
        let mut carrier = GameEntity::test_default(10, "BOOMER", "Soviet", 8, 5);
        carrier.set_owner_for_test(enemy);
        carrier.set_type_ref_for_test(sim.interner.intern("BOOMER"));
        carrier.set_passenger_role_for_test(crate::sim::passenger::PassengerRole::transport(cargo));
        sim.substrate.entities.insert(carrier);
        sim.substrate
            .entities
            .health_mut_for_test(10)
            .unwrap()
            .set_for_test(carrier_hp);
        let _ = sim.reveal(10);

        let mut passenger = GameEntity::test_default(11, "PASSENGER", "Soviet", 8, 5);
        passenger.set_owner_for_test(enemy);
        passenger.set_type_ref_for_test(sim.interner.intern("PASSENGER"));
        passenger.set_category_for_test(EntityCategory::Infantry);
        passenger.mission_leaf = crate::sim::mission::leaf::MissionLeafState::for_entity_category(
            EntityCategory::Infantry,
        );
        passenger.set_is_voxel_for_test(false);
        passenger.set_passenger_role_for_test(
            crate::sim::passenger::PassengerRole::inside_for_test(10, false),
        );
        sim.substrate.entities.insert(passenger);

        let mut listener = GameEntity::test_default_of_category(
            30,
            "LISTENER",
            "Americans",
            8,
            5,
            EntityCategory::Structure,
        );
        listener.set_owner_for_test(owner);
        listener.set_type_ref_for_test(sim.interner.intern("LISTENER"));
        listener.set_is_voxel_for_test(false);
        sim.substrate.entities.insert(listener);
        sim.substrate
            .entities
            .health_mut_for_test(30)
            .unwrap()
            .set_for_test(300);
        let _ = sim.reveal(30);

        let mut nested_fatal = GameEntity::test_default_of_category(
            31,
            "LISTENER",
            "Americans",
            8,
            5,
            EntityCategory::Structure,
        );
        nested_fatal.set_owner_for_test(owner);
        nested_fatal.set_type_ref_for_test(sim.interner.intern("LISTENER"));
        nested_fatal.set_is_voxel_for_test(false);
        sim.substrate.entities.insert(nested_fatal);
        sim.substrate
            .entities
            .health_mut_for_test(31)
            .unwrap()
            .set_for_test(107);
        let _ = sim.reveal(31);

        let mut attacker = GameEntity::test_default(20, "SHOOTER", "Americans", 6, 5);
        attacker.set_owner_for_test(owner);
        attacker.set_type_ref_for_test(sim.interner.intern("SHOOTER"));
        sim.substrate.entities.insert(attacker);
        let _ = sim.reveal(20);
        let (attacker, mut hot) = sim
            .substrate
            .entities
            .hot_slot_mut_for_test(20)
            .unwrap();
        hot.attack_target_mut()
            .set_for_test(Some(TargetKind::Entity(10)));
        attacker.seldom.radio_contacts.insert(10);
        hot.mission_mut()
            .apply_test_fixture(crate::sim::mission::state::MissionTestFixture {
                current: crate::sim::mission::MissionId::from_known(
                    crate::sim::mission::MissionType::Attack,
                ),
                suspended: crate::sim::mission::MissionId::NONE,
                queued: crate::sim::mission::MissionId::NONE,
                movement_bypass_latch: 0,
                handler_state: 0,
                mission_start_frame: 0,
                ai_counter: 0,
                dispatch_timer: crate::sim::mission::MissionDispatchTimer::at_frame(0),
            });

        let mut overlays = crate::sim::overlay_grid::OverlayGrid::new(16, 16);
        overlays.place_overlay(8, 5, 0, 0);
        sim.map.overlay_grid = Some(overlays);
        sim.map.resolved_terrain = Some(crate::sim::tiberium::test_support::flat_terrain(16, 16));
        let detonation = crate::sim::projectile::ProjectileDetonation {
            projectile_id: 1,
            source_id: 99,
            target: crate::sim::projectile::ProjectileTarget::Entity(10),
            impact: crate::sim::projectile::ProjectileCoord::new(8 * 256 + 128, 5 * 256 + 128, 0),
            payload: crate::sim::projectile::ProjectilePayload::new(
                10,
                sim.interner.intern("KillWH"),
                None,
                false,
            ),
            reason: crate::sim::projectile::ProjectileDetonationReason::ReachedTarget,
        };
        let result = sim.tick_combat_with_fatal_lifecycle(
            &rules,
            Some(&registry),
            100,
            &[10, 20],
            &BTreeSet::new(),
            &[detonation],
            &mut crate::sim::world::FrameEffects::default(),
        );
        let rng = sim.scenario_rng.state();
        (sim, result, rng)
    }

    let (fatal, result, fatal_rng) = run(10);
    assert_eq!(
        fatal.substrate.pending_delete.object_ids(),
        vec![11, 31, 10]
    );
    for id in [11, 31, 10] {
        let (entity, core) = fatal.substrate.entities.get_with_core(id).unwrap();
        let status = core.status();
        // KillPassengers (`0x00707CB0`) stores no Health: the passenger
        // keeps its own through RecordKill and UnInit.
        let health = if id == 11 { 100 } else { 0 };
        assert_eq!(core.health().current(), health, "object {id}");
        assert!(!status.is_object_alive());
        assert!(!fatal.in_logic_vector(entity.stable_id()));
    }
    assert_eq!(
        fatal.substrate.entities.health(30).unwrap().current(),
        193,
        "wood Verses scales 214 to 107"
    );
    let nested_fatal = fatal.substrate.entities.get(31).unwrap();
    assert_eq!(
        fatal
            .interner
            .resolve(nested_fatal.seldom.kill_record.killer().unwrap()),
        "Soviet"
    );
    // Only the surviving listener (30) pings. The nested-fatal building (31)
    // takes `BuildingClass::ReceiveDamage` case 4, whose stock 8-frame timer
    // runs `ObjectClass::UnInit` (`0x005F6625` clears `IsAlive +0x90`) before
    // the `0x00442905` re-test, so `NotifyUnderAttack` never runs for it.
    assert!(result.consequences.effects().under_attack_events.is_empty());
    let listener_owner = fatal.substrate.entities.get(30).unwrap().owner();
    assert_eq!(
        fatal
            .sound_events
            .iter()
            .filter_map(|event| match event {
                SimSoundEvent::UnderAttack {
                    owner,
                    miner,
                    rx,
                    ry,
                    ..
                } => Some((*owner, *miner, *rx, *ry)),
                _ => None,
            })
            .collect::<Vec<_>>(),
        [(listener_owner, false, 8, 5)]
    );
    assert!(!fatal.substrate.occupancy.contains_entity(8, 5, 10));
    let attacker = fatal.substrate.entities.get(20).unwrap();
    assert!(!attacker.seldom.radio_contacts.contains(10));
    assert!(fatal.substrate.entities.attack_target_of(20).is_none());
    assert!(
        result
            .consequences
            .effects()
            .immediate_uninit_ids
            .is_empty()
    );
    assert_eq!(
        fatal
            .map
            .overlay_grid
            .as_ref()
            .unwrap()
            .cell(8, 5)
            .overlay_id,
        None
    );
    assert_eq!(
        fatal.dirty_cells.radar(),
        vec![
            (8, 5),
            (8, 3),
            (9, 4),
            (7, 4),
            (8, 4),
            (7, 6),
            (6, 5),
            (7, 5),
            (9, 6),
            (8, 7),
            (8, 6),
            (10, 5),
            (9, 5),
        ],
        "combat-result commit projects the complete DestroyOverlay visit stencil",
    );
    // ObjectClass::ReceiveDamage's exact-zero Destroy broadcast (0x005F57AF)
    // re-arms the attacker's passive scan (4..8) before TechnoClass's death
    // arm fires the DeathWeapon whose wall hit draws 0..400.
    let mut one_draw = SimRng::new(1);
    let _ = one_draw.next_range_u32_inclusive(4, 8);
    let _ = one_draw.next_range_u32_inclusive(0, 400);
    assert_eq!(fatal_rng, one_draw.state());

    let (boundary, boundary_result, boundary_rng) = run(11);
    assert!(boundary.substrate.pending_delete.is_empty());
    assert!(boundary.substrate.occupancy.contains_entity(8, 5, 10));
    for id in [30, 31] {
        assert_eq!(
            boundary.substrate.entities.health(id).unwrap().current(),
            if id == 30 { 300 } else { 107 }
        );
    }
    assert!(
        boundary_result
            .consequences
            .effects()
            .under_attack_events
            .is_empty()
    );
    assert_eq!(
        boundary
            .substrate
            .entities
            .get(10)
            .unwrap()
            .passenger_role()
            .cargo()
            .unwrap()
            .passengers(),
        vec![11]
    );
    assert!(boundary.substrate.entities.is_alive(11));
    assert!(
        boundary
            .substrate
            .entities
            .get(20)
            .unwrap()
            .seldom
            .radio_contacts
            .contains(10)
    );
    assert_eq!(
        boundary
            .map
            .overlay_grid
            .as_ref()
            .unwrap()
            .cell(8, 5)
            .overlay_id,
        Some(0)
    );
    assert!(boundary.dirty_cells.radar().is_empty());
    assert_eq!(boundary_rng, SimRng::new(1).state());
}

/// Rocket Detonate (`0x00663030`) constructs its explosion before
/// `Apply_area_damage`: the crater Anim starts while the ore still lies in the
/// cell, and the area damage then reduces it in the same Process.
#[test]
fn gsi_04_11_missile_outer_anim_precedes_per_cell_ore_reduction() {
    let ini = IniFile::from_str(
        "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
         [General]\nDMislDamage=100\nDMislBodyLength=0\n\
         [CombatDamage]\nDMislWarhead=MISSILEWH\n\
         [Warheads]\n0=MISSILEWH\n[OverlayTypes]\n0=ORE\n\
         [SmudgeTypes]\n0=CR1\n[Tiberiums]\n0=Riparius\n\
         [MISSILEWH]\nCellSpread=0\nAnimList=EXPLOSION\nTiberium=yes\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [ORE]\nTiberium=yes\nChainReaction=yes\n\
         [Riparius]\nImage=1\nValue=25\n\
         [CR1]\nCrater=yes\nWidth=1\nHeight=1\n",
    );
    let ini = crate::rules::tiberium_type::with_tiberium_image_slots(&ini);
    let mut rules = RuleSet::from_ini(&ini).expect("missile ore-order rules");
    rules.replace_art_registry_for_test(crate::rules::art_data::ArtRegistry::from_ini(
        &IniFile::from_str("[EXPLOSION]\nCrater=yes\nScorch=no\nFrameWidth=100\nFrameHeight=100\n"),
    ));
    let registry = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(&ini, None);
    let ore_id = registry.id_for_name("ORE").unwrap();
    let mut sim = Simulation::with_seed(7);
    let mut terrain = gsi_04_10_clear_terrain(10, 10);
    for cell in terrain.cells_mut_for_test() {
        cell.filled_clear = true;
        cell.accepts_smudge = true;
        cell.allows_tiberium = true;
    }
    sim.map.resolved_terrain = Some(terrain);
    sim.map.smudge_grid = Some(crate::sim::smudge_grid::SmudgeGrid::new(10, 10));
    sim.ore_growth_state = crate::sim::ore_growth::OreGrowthState::new(10, 10);
    let mut overlay = crate::sim::overlay_grid::OverlayGrid::new(10, 10);
    overlay.place_overlay(5, 5, ore_id, 9);
    sim.map.overlay_grid = Some(overlay);
    // A cruising missile on the ground of the ore cell detonates at once.
    let mut missile = GameEntity::test_default_of_category(
        1,
        "DMISL",
        "Americans",
        5,
        5,
        EntityCategory::Aircraft,
    );
    missile.set_owner_for_test(sim.interner.intern("Americans"));
    missile.set_type_ref_for_test(sim.interner.intern("DMISL"));
    let mut locomotor = LocomotorState::for_test_kind(LocomotorKind::Rocket);
    locomotor
        .rocket_runtime_mut()
        .unwrap()
        .set_mission_state_for_test(4);
    missile.locomotor = Some(locomotor);
    sim.substrate.entities.insert(missile);
    sim.reveal(1);
    let mut expected_rng = sim.scenario_rng.clone();
    // When Ares plays, Ares 3.0 CellChainReact (10050DD0, hook 0x48964F):
    // the ChainReaction ore's RandomRanged(0, 99) roll in the spread walk;
    // with Power 0 a reaction deals nothing and the ore still clears.
    if rules.ares() {
        let _ = expected_rng.next_range_i32_inclusive(0, 99);
    }

    sim.process_rocket(1, &rules, &mut crate::sim::world::FrameEffects::default());

    assert!(
        !sim.substrate.entities.is_object_alive(1),
        "Detonate UnInits the missile"
    );
    assert_eq!(
        sim.map.overlay_grid.as_ref().unwrap().cell(5, 5).overlay_id,
        None
    );
    assert!(
        sim.map
            .smudge_grid
            .as_ref()
            .unwrap()
            .cell(5, 5)
            .type_id
            .is_none(),
        "RocketLocomotion starts its crater Anim before the later ore sweep"
    );
    assert_eq!(sim.scenario_rng.state(), expected_rng.state());
    assert_eq!(sim.combat_light_requests.len(), 1);
}

// --- Slice 6: deferred-delete Dying-window behavior ---

/// Insert a revealed, occupancy-marked 2x2 structure owned by `Americans`.
fn insert_revealed_structure(sim: &mut Simulation, id: u64, rx: u16, ry: u16) {
    let mut s = GameEntity::test_default_of_category(
        id,
        "GAPOWR",
        "Americans",
        rx,
        ry,
        EntityCategory::Structure,
    );
    s.set_owner_for_test(sim.interner.intern("Americans"));
    s.set_type_ref_for_test(sim.interner.intern("GAPOWR"));
    s.seldom
        .type_facts
        .set_foundation_for_test("2x2".to_string().into());
    sim.substrate.entities.insert(s);
    sim.reveal(id);
}

/// Mutual same-tick death: both structures resolve as `Dying` in death order until
/// the flush, and the pre-flush state is replay-deterministic across two runs.
#[test]
fn mutual_same_tick_death_both_dying_then_flushed() {
    fn build() -> Simulation {
        let mut sim = Simulation::new();
        insert_revealed_structure(&mut sim, 1, 4, 5);
        insert_revealed_structure(&mut sim, 2, 8, 5);
        sim
    }

    let mut a = build();
    a.uninit(1);
    a.uninit(2);
    assert!(
        a.substrate
            .entities
            .status(1)
            .is_some_and(crate::sim::entity_store::HotStatus::is_dying)
    );
    assert!(
        a.substrate
            .entities
            .status(2)
            .is_some_and(crate::sim::entity_store::HotStatus::is_dying)
    );
    // Drain order = death (enqueue) order, deterministic.
    assert_eq!(a.substrate.pending_delete.object_ids(), vec![1, 2]);

    // Determinism: an identical second run hashes equal at the pre-flush point.
    let mut b = build();
    b.uninit(1);
    b.uninit(2);
    assert_eq!(
        a.state_hash(),
        b.state_hash(),
        "pre-flush mutual-death state must be replay-deterministic",
    );

    a.flush_pending_delete();
    assert!(a.substrate.entities.get(1).is_none());
    assert!(a.substrate.entities.get(2).is_none());
    assert!(a.substrate.pending_delete.is_empty());
}

/// A death in the object pass (here: a sold power plant, UnInit'd by the
/// Selling mission's completing visit in its LogicVector slot) remains
/// resolvable until the ordinary tail drain. Later systems of the frame must
/// gate on lifecycle authority rather than counting the dead-limbo object
/// merely because it is still stored.
#[test]
fn sale_death_is_ignored_before_ordinary_tail_drain() {
    use crate::sim::combat::Health;

    let ini_str: &str = "\
[VehicleTypes]\n\n\
[BuildingTypes]\n0=GAPOWR\n\n\
[InfantryTypes]\n\n\
[AircraftTypes]\n\n\
[GAPOWR]\nStrength=750\nArmor=wood\nPower=100\n";
    let ini = IniFile::from_str(ini_str);
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &ini,
        &IniFile::from_str("[GAPOWR]\nFoundation=2x2\n"),
    )
    .expect("power rules parse");
    // Retail GAPOWRMK: a building sells only with a Buildup SHP.
    rules.set_buildup_control_for_test("GAPOWR", [0, 25, 2]);

    let mut sim = Simulation::new();
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    sim.input_delay_ticks = 0;
    let grid = PathGrid::test_all_passable(64, 64);

    // A represented House retains its power assessment after one of its two
    // plants sells. Its ordered AI visit must skip the dead-limbo plant.
    // Force the strings into the thread-local interner before snapshotting it.
    let _ = (
        crate::sim::intern::test_intern("GAPOWR"),
        crate::sim::intern::test_intern("Americans"),
    );
    sim.interner = crate::sim::intern::test_interner();
    let owner_id = sim.interner.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner_id, 0, None, true, 0, 10,
        ));
    for (id, rx, ry) in [(1u64, 10u16, 10u16), (2u64, 20u16, 20u16)] {
        let mut bld = GameEntity::test_default_of_category(
            id,
            "GAPOWR",
            "Americans",
            rx,
            ry,
            EntityCategory::Structure,
        );
        bld.seldom
            .type_facts
            .set_foundation_for_test("2x2".to_string().into());
        sim.unlimbo(bld);
        *sim.substrate.entities.health_mut_for_test(id).unwrap() = Health::new(750);
    }

    // Tick 1: power registers both plants.
    sim.advance_tick(&[], Some(&rules), Some(&grid), None, 100);
    assert_eq!(
        sim.power_states.get(&owner_id).map(|s| s.total_output()),
        Some(200),
        "two power plants should produce 200 before sale",
    );

    // Tick 2: sell plant 1 via command: its Selling mission starts at the
    // command tail and packs it up; power still counts it.
    let sell = CommandEnvelope::new(
        owner_id,
        sim.session.tick() + 1,
        Command::SellBuilding { entity_id: 1 },
    );
    sim.advance_tick(&[sell], Some(&rules), Some(&grid), None, 100);
    assert!(
        sim.substrate
            .entities
            .get_with_hot(1)
            .is_some_and(|(plant, hot)| plant.building_down(hot.mission())),
        "the sale packs the plant up"
    );

    // The completing visit (2 + 24 * 2 frames on) UnInits it in the object
    // pass; the power phase runs while it is still stored, and the tail
    // drains it the same tick.
    let mut frames = 0;
    while sim.substrate.entities.get(1).is_some() && frames < 60 {
        sim.advance_tick(&[], Some(&rules), Some(&grid), None, 100);
        frames += 1;
    }
    assert_eq!(frames, 50, "sold plant freed at its completing visit");
    assert!(
        sim.substrate.entities.get(2).is_some(),
        "surviving plant still present"
    );
    assert!(
        sim.substrate.pending_delete.is_empty(),
        "sale-death queue drained"
    );
    assert_eq!(
        sim.power_states.get(&owner_id).map(|s| s.total_output()),
        Some(100),
        "power skips the dead-limbo plant the tail has not yet drained",
    );
}

/// Combat-death counterpart: a structure killed in combat in the object pass
/// lives in the Dying window through the factory sweep and is freed only by the
/// single end-of-tick drain. Its repair took its step in the building's own
/// visit, before its death, and none after.
#[test]
fn combat_death_after_its_repair_visit_is_freed_at_end_of_tick() {
    use crate::sim::combat::Health;
    use crate::sim::house_state::HouseState;

    let ini_str: &str = "\
[VehicleTypes]\n0=MTNK\n\n\
[BuildingTypes]\n0=TARGB\n\n\
[InfantryTypes]\n\n\
[AircraftTypes]\n\n\
[MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nPrimary=105mm\n\n\
[TARGB]\nStrength=750\nArmor=wood\nCost=1000\n\n\
[105mm]\nDamage=65\nROF=20\nRange=6\nWarhead=AP\n\n\
[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n";
    let ini = IniFile::from_str(ini_str);
    let rules = RuleSet::from_ini(&ini).expect("repair rules parse");

    let mut sim = Simulation::new();
    sim.input_delay_ticks = 0;
    let grid = PathGrid::test_all_passable(64, 64);

    let atk = GameEntity::test_default(1, "MTNK", "Americans", 5, 5);
    // The fixture `MTNK` authors no `Turret=`, so the native body gate
    // (`UnitClass::GetFireError @ 0x00740FD0` step 17) compares its HULL
    // `+0x388`. Face it east at the building so the death/drain ordering under
    // test happens on the first tick instead of after a turn-to-fire.
    // Damaged, auto-repairing enemy building MTNK destroys this tick in the
    // object pass.
    let mut bld =
        GameEntity::test_default_of_category(2, "TARGB", "Russia", 7, 5, EntityCategory::Structure);
    bld.seldom
        .type_facts
        .set_foundation_for_test("1x1".to_string().into());
    bld.building.repairing.set_for_test(true);
    sim.interner = crate::sim::intern::test_interner();
    let russia = sim.interner.intern("Russia");
    sim.houses
        .register(HouseState::new(russia, 0, None, false, 1000, 10));
    sim.substrate.entities.insert(atk);
    sim.substrate.entities.insert(bld);
    *sim.substrate.entities.health_mut_for_test(1).unwrap() = Health::new(300);
    *sim.substrate.entities.health_mut_for_test(2).unwrap() = Health::new(50);
    sim.reveal_entity_with_rules(1, &rules);
    sim.reveal_entity_with_rules(2, &rules);
    sim.substrate
        .entities
        .body_facing_mut_for_test(1)
        .unwrap()
        .snap(0x4000, 0);
    sim.substrate
        .entities
        .attack_target_mut_for_test(1)
        .unwrap()
        .set_for_test(Some(TargetKind::Entity(2)));

    sim.advance_tick(&[], Some(&rules), Some(&grid), None, 100);

    assert!(
        sim.substrate.entities.get(2).is_none(),
        "building destroyed + freed by the end-of-tick drain"
    );
    assert!(
        sim.substrate.pending_delete.is_empty(),
        "end-of-tick drain emptied the queue"
    );
    // The repair step belongs to the building's own LogicVector visit
    // (`BuildingClass::UpdateRepairAndPower`, `0x004401B6`), which runs
    // before the MTNK's shot kills it: frame 0 takes one step (Cost 1000 over
    // 150 steps at 25% costs 1) while the building lives, and none after.
    assert_eq!(
        sim.houses.get(&russia).map(|h| h.economy().credits()),
        Some(999),
        "one repair step in the building's visit, none after its death",
    );
}

/// The `VoxelAnimClass` store is a live scheduler citizen, not a side table.
///
/// gamemd-derived: `VoxelAnimClass::Constructor @ 0x007493B0` assigns the
/// shared unique id, appends to the VoxelAnim registry, and `ObjectClass::
/// Unlimbo` reveals the piece into the LogicClass vector; `LogicClass::AI`
/// then visits it in that order every frame until `VoxelAnimClass::AI @
/// 0x00749F30` reaches `vtable+0xF8`. This pins the four wiring facts a
/// desync would ride in on: the id comes from the shared allocator, the piece
/// enters the live order, the state hash folds it, and a snapshot restores
/// both the store and its logic membership.
#[test]
fn gsi_05_14_death_debris_joins_the_live_order_the_hash_and_the_snapshot() {
    // The visits read the piece's type (its IsMeteor at expiry) from the rules
    // they are given, so the spawn and the visits share one RuleSet.
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VoxelAnims]\n0=TIRE\n\
         [TIRE]\nElasticity=0.8\nMinAngularVelocity=12.0\nMaxAngularVelocity=24.0\n\
         MinZVel=28.0\nMaxZVel=32.0\nMaxXYVel=10.0\nDuration=150\n",
    ))
    .expect("TIRE rules parse");
    let tire = rules.voxel_anim_type_id_by_name("TIRE").unwrap();
    let voxel_type = rules.voxel_anim_type(tire);

    let mut sim = Simulation::new();
    let empty_hash = sim.state_hash();
    sim.native_unique_ids =
        Some(crate::sim::native_identity::NativeUniqueIdCursor::test_at_current_value(1000));
    let mut deferred = Vec::new();
    for _ in 0..3 {
        emit_debris_voxel(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.terrain_objects,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            &sim.map.resolved_terrain,
            &mut sim.alpha_shapes,
            tire,
            voxel_type,
            None,
            glam::IVec3::new(1280, 2560, 0),
            true,
            &mut deferred,
            &rules,
        )
        .expect("in domain");
    }
    assert!(deferred.is_empty());
    assert_eq!(
        native_identity_cursor(sim.native_unique_ids.as_ref()),
        Some(1003)
    );
    assert_eq!(
        sim.voxel_anims()
            .iter()
            .map(|(_, piece)| piece.native_unique_id())
            .collect::<Vec<_>>(),
        [1001, 1002, 1003],
        "constructor native IDs are independent of stable handles"
    );

    assert_eq!(sim.substrate.voxel_anims.len(), 3);
    let ids: Vec<u64> = sim.substrate.voxel_anims.ids();
    assert_eq!(
        sim.substrate
            .display
            .members(super::display_layers::DisplayLayer::AIR),
        ids
    );
    assert_eq!(
        sim.live_object_order_snapshot(),
        ids,
        "each piece is revealed into the live order in spawn order"
    );
    assert_ne!(
        sim.state_hash(),
        empty_hash,
        "the store folds into the state hash"
    );

    // The fold reads the physics body, not just the identity: a single tick of
    // the duration has to move the hash.
    let before_tick = sim.state_hash();
    let first_id = ids[0];
    let debris = sim.substrate.voxel_anims.get_mut(first_id).unwrap();
    debris.set_duration_for_test(debris.duration() - 1);
    assert_ne!(sim.state_hash(), before_tick);
    let debris = sim.substrate.voxel_anims.get_mut(first_id).unwrap();
    debris.set_duration_for_test(debris.duration() + 1);
    assert_eq!(sim.state_hash(), before_tick);

    let expected_order = sim.live_object_order_snapshot();
    let expected_store = sim.substrate.voxel_anims.clone();
    let bytes =
        crate::sim::snapshot::GameSnapshot::save_validated(&sim, 17, 23, "live voxel debris", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load_validated(&bytes, 17, 23, "")
        .expect("current envelope preserves VoxelAnimStore")
        .sim;
    restored
        .restore_after_snapshot_load()
        .expect("restore live debris");
    assert_eq!(restored.live_object_order_snapshot(), expected_order);
    assert_eq!(
        restored.substrate.voxel_anims, expected_store,
        "every piece and its physics body survive the snapshot"
    );
    restored.object_stores_for_test().debug_assert_membership();
    assert_eq!(
        native_identity_cursor(restored.native_unique_ids.as_ref()),
        native_identity_cursor(sim.native_unique_ids.as_ref())
    );
    assert_eq!(
        next_native_runtime_id(&mut restored.native_unique_ids),
        1004
    );

    // The scheduler slot advances the physics body, and a piece leaves the live
    // order once its AI reaches Delete.
    let first = first_id;
    let before = sim.substrate.voxel_anims.get(first).unwrap().world_coord();
    sim.visit_voxel_anim(
        first,
        &rules,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    sim.process_pending_delete_with(
        &rules,
        &mut crate::sim::world::FrameEffects::default(),
        1,
        sim.session().started(),
    );
    let after = sim.substrate.voxel_anims.get(first).unwrap().world_coord();
    assert_ne!(before, after, "one AI visit moves the body");
    for _ in 0..200 {
        if !sim.substrate.voxel_anims.contains_key(first) {
            break;
        }
        sim.visit_voxel_anim(
            first,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
        sim.process_pending_delete_with(
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
            1,
            sim.session().started(),
        );
    }
    assert!(
        !sim.substrate.voxel_anims.contains_key(first),
        "the piece expires inside its Duration"
    );
    assert!(
        !sim.live_object_order_snapshot().contains(&first),
        "Delete leaves the LogicVector"
    );
    assert_eq!(
        sim.substrate.display.layer_of(first),
        None,
        "Delete leaves Display too"
    );
    sim.object_stores_for_test().debug_assert_membership();
}

#[test]
fn drain_links_clear_on_detach_all() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\n\
         [VehicleTypes]\n0=DRAINER\n\
         [BuildingTypes]\n0=POWERPLANT\n\
         [DRAINER]\nStrength=200\nArmor=light\n\
         [POWERPLANT]\nStrength=500\nArmor=wood\nPower=200\n",
    ))
    .expect("drain rules");
    let mut sim = Simulation::with_seed(7);
    let drainer_owner = sim.interner.intern("YuriCountry");
    let target_owner = sim.interner.intern("Americans");

    let mut drainer = GameEntity::test_default(10, "DRAINER", "YuriCountry", 4, 4);
    drainer.set_owner_for_test(drainer_owner);
    drainer.set_type_ref_for_test(sim.interner.intern("DRAINER"));
    sim.substrate.entities.insert(drainer);
    sim.substrate
        .entities
        .set_drain_target_for_test(10, Some(20));
    let _ = sim.reveal(10);

    let mut plant = GameEntity::test_default_of_category(
        20,
        "POWERPLANT",
        "Americans",
        6,
        4,
        EntityCategory::Structure,
    );
    plant.set_owner_for_test(target_owner);
    plant.set_type_ref_for_test(sim.interner.intern("POWERPLANT"));
    sim.substrate.entities.insert(plant);
    sim.substrate
        .entities
        .set_drain_draining_me_for_test(20, Some(10));
    let _ = sim.reveal(20);

    sim.detach_all_pointer_expired(10, &rules, &mut crate::sim::world::FrameEffects::default());

    assert_eq!(
        sim.substrate.entities.drain(10).target(),
        None,
        "cloaking/limbo detach clears the drainer's drain target"
    );
    assert_eq!(
        sim.substrate.entities.drain(20).draining_me(),
        None,
        "cloaking/limbo detach clears the building's drainer link"
    );
}

#[test]
fn dead_unit_skips_post_foot_repair_seek_and_visceroid_rng() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\n\
         [VehicleTypes]\n0=VISC\n1=DRON\n\
         [BuildingTypes]\n0=DEPOT\n\
         [Warheads]\n0=DroneWH\n\
         [VISC]\nStrength=100\nArmor=light\nSmallVisceroid=yes\nAmmo=4\nInitialAmmo=0\nReload=1\n\
         [DRON]\nStrength=100\nArmor=light\nPrimary=DroneJump\n\
         [DroneJump]\nDamage=50\nROF=10\nRange=4\nWarhead=DroneWH\n\
         [DroneWH]\nParasite=yes\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [DEPOT]\nStrength=500\nArmor=wood\nUnitRepair=yes\nNumberOfDocks=1\n",
    ))
    .expect("dead unit tail rules");
    let mut sim = Simulation::with_seed(11);
    let owner = sim.interner.intern("Russians");
    let enemy = sim.interner.intern("Americans");
    sim.houses.register(crate::sim::house_state::HouseState::new(
        owner, 0, None, false, 1000, 10,
    ));
    sim.houses.register(crate::sim::house_state::HouseState::new(
        enemy, 1, None, false, 1000, 10,
    ));

    let mut depot = GameEntity::test_default_of_category(
        20,
        "DEPOT",
        "Russians",
        6,
        5,
        EntityCategory::Structure,
    );
    depot.set_owner_for_test(owner);
    depot.set_type_ref_for_test(sim.interner.intern("DEPOT"));
    depot.seldom.radio_contacts.set_capacity(1);
    sim.substrate.entities.insert(depot);
    let _ = sim.reveal_entity_with_rules(20, &rules);

    let mut unit = GameEntity::test_default(10, "VISC", "Russians", 4, 5);
    unit.set_owner_for_test(owner);
    unit.set_type_ref_for_test(sim.interner.intern("VISC"));
    unit.initialize_ammo_from_type(rules.object("VISC").expect("VISC type"));
    unit.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
    sim.substrate.entities.insert(unit);
    sim.substrate
        .entities
        .health_mut_for_test(10)
        .unwrap()
        .set_for_test(1);
    let _ = sim.reveal_entity_with_rules(10, &rules);

    let mut drone = GameEntity::test_default(30, "DRON", "Americans", 4, 5);
    drone.set_owner_for_test(enemy);
    drone.set_type_ref_for_test(sim.interner.intern("DRON"));
    drone.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
    drone.parasite_mut().allocate_class(0);
    sim.substrate.entities.insert(drone);
    let _ = sim.reveal_entity_with_rules(30, &rules);

    let mut effects = crate::sim::world::FrameEffects::default();
    sim.parasite_attach(30, Some(10), &rules, &mut effects);
    // Advance the binary frame past the parasite's initial bite delay so the
    // lethal parasite tick kills the 1-HP vehicle inside Foot AI.
    sim.session.set_binary_frame_for_test(16);

    let mut ctx = crate::sim::world::techno_ai::ObjectAiCtx::default();
    let _ = sim.advance_live_object_turn(10, &rules, &mut ctx);

    assert!(
        !sim.substrate.entities.is_object_alive(10),
        "parasite tick must kill the 1-HP vehicle during Foot AI"
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(10)
            .unwrap()
            .ammo()
            .map(|ammo| ammo.current()),
        Some(0),
        "dead unit must not reload ammo after lethal Foot tick"
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(20)
            .unwrap()
            .seldom
            .radio_contacts
            .slot(0),
        None,
        "dead AI unit must not acquire a Service Depot radio slot"
    );
}

#[test]
fn stationary_transport_closes_door_unless_loading_passenger_answers_roger() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\n\
         [InfantryTypes]\n0=GI\n\
         [VehicleTypes]\n0=APC\n\
         [GI]\nStrength=100\nArmor=none\nSpeed=4\n\
         [APC]\nStrength=200\nArmor=heavy\nPassengers=5\nSizeLimit=5\nDeployTime=0\n",
    ))
    .expect("apc door rules");
    let mut sim = Simulation::with_seed(13);
    let owner = sim.interner.intern("Americans");

    let mut apc = GameEntity::test_default(10, "APC", "Americans", 5, 5);
    apc.set_owner_for_test(owner);
    apc.set_type_ref_for_test(sim.interner.intern("APC"));
    apc.open_door(0, 0);
    apc.advance_door(0);
    assert_eq!(apc.door_phase(), crate::sim::door::DoorPhase::OpenStable);
    apc.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
    sim.substrate.entities.insert(apc);
    let _ = sim.reveal(10);

    let mut gi = GameEntity::test_default_of_category(
        11,
        "GI",
        "Americans",
        4,
        5,
        EntityCategory::Infantry,
    );
    gi.set_owner_for_test(owner);
    gi.set_type_ref_for_test(sim.interner.intern("GI"));
    sim.substrate.entities.insert(gi);
    let _ = sim.reveal(11);

    // Link GI on Mission::Enter as contact 0: door must stay open.
    sim.substrate
        .entities
        .get_mut(10)
        .unwrap()
        .seldom
        .radio_contacts
        .set_slot(0, 11);
    sim.substrate
        .entities
        .mission_mut_for_test(11)
        .unwrap()
        .set_current_for_test(
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Enter),
            0,
        );
    let mut ctx = crate::sim::world::techno_ai::ObjectAiCtx::default();
    let _ = sim.advance_live_object_turn(10, &rules, &mut ctx);
    assert_eq!(
        sim.substrate.entities.get(10).unwrap().door_phase(),
        crate::sim::door::DoorPhase::OpenStable,
        "door stays open while linked passenger is entering"
    );

    // Once the passenger switches to Guard, the stationary transport closes its door.
    sim.substrate
        .entities
        .mission_mut_for_test(11)
        .unwrap()
        .set_current_for_test(
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Guard),
            0,
        );
    let mut ctx = crate::sim::world::techno_ai::ObjectAiCtx::default();
    let _ = sim.advance_live_object_turn(10, &rules, &mut ctx);
    assert_eq!(
        sim.substrate.entities.get(10).unwrap().door_phase(),
        crate::sim::door::DoorPhase::Closing,
        "stationary transport closes open door when no passenger is loading"
    );
}

#[test]
fn imbue_locomotor_rejects_tunnel_and_mech_and_ship_piggyback_can_end() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\n\
         [VehicleTypes]\n0=VICTIM\n1=FIRER\n\
         [VICTIM]\nStrength=200\nArmor=heavy\n\
         [FIRER]\nStrength=200\nArmor=heavy\n",
    ))
    .expect("locomotor imbue rules");
    let mut sim = Simulation::with_seed(17);
    let owner = sim.interner.intern("YuriCountry");
    let enemy = sim.interner.intern("Americans");

    let mut firer = GameEntity::test_default(1, "FIRER", "YuriCountry", 4, 4);
    firer.set_owner_for_test(owner);
    firer.set_type_ref_for_test(sim.interner.intern("FIRER"));
    sim.substrate.entities.insert(firer);
    let _ = sim.reveal(1);

    let mut victim = GameEntity::test_default(2, "VICTIM", "Americans", 5, 4);
    victim.set_owner_for_test(enemy);
    victim.set_type_ref_for_test(sim.interner.intern("VICTIM"));
    victim.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
    sim.substrate.entities.insert(victim);
    let _ = sim.reveal(2);

    let mut effects = crate::sim::world::FrameEffects::default();
    let jumpjet_override = crate::rules::jumpjet_params::JumpjetOverride::default();
    for kind in [LocomotorKind::Tunnel, LocomotorKind::Mech] {
        sim.imbue_locomotor(1, 2, kind, &jumpjet_override, &rules, None, &mut effects);
        let loco = sim
            .substrate
            .entities
            .get(2)
            .unwrap()
            .locomotor
            .as_ref()
            .unwrap();
        assert_eq!(
            loco.active_kind(),
            LocomotorKind::Drive,
            "{kind:?} does not support piggyback and must not be imbued"
        );
    }

    let mut ship_carrier = GameEntity::test_default(3, "VICTIM", "Americans", 6, 4);
    let mut loco = LocomotorState::for_test_kind(LocomotorKind::Drive);
    assert!(loco.begin_piggyback(LocomotorKind::Ship, 0));
    ship_carrier.locomotor = Some(loco);
    assert!(
        crate::sim::movement::locomotor_owner::piggyback_end_admitted(&ship_carrier),
        "idle piggybacked Ship locomotor must be allowed to end"
    );
}

#[test]
fn mcv_deploy_and_undeploy_move_attached_trigger_tag() {
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[VehicleTypes]\n0=AMCV\n\
             [BuildingTypes]\n0=GACNST\n\
             [AMCV]\nStrength=600\nArmor=heavy\nSpeed=4\nDeploysInto=GACNST\n\
             [GACNST]\nStrength=1000\nArmor=wood\nConstructionYard=yes\nUndeploysInto=AMCV\nDeployFacing=0\n\
             [Clear]\nBuildable=yes\n",
        ),
        &IniFile::from_str("[GACNST]\nFoundation=3x3\n"),
    )
    .expect("mcv tag rules");
    rules.set_buildup_control_for_test("GACNST", [0, 17, 3]);
    let mut sim = Simulation::with_seed(19);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let owner = sim.interner.intern("Americans");
    sim.houses.register(crate::sim::house_state::HouseState::new(
        owner, 0, None, true, 5000, 10,
    ));

    let mcv = sim
        .spawn_object_at_height("AMCV", "Americans", 10, 10, 0, 0, &rules)
        .expect("spawn MCV");
    let tag_ty = sim
        .trigger_runtime
        .tag_type_for_test("mcv-objective")
        .expect("tag type");
    let tag = sim.construct_trigger_tag_for_test(tag_ty);
    sim.trigger_runtime.replace_trigger_tag_attachment_for_test(
        crate::sim::trigger_runtime::TagAttachment::Object(mcv),
        Some(tag),
    );
    assert_eq!(sim.trigger_runtime.object_tag(mcv), Some(tag));
    assert_eq!(sim.trigger_runtime.tag(tag).unwrap().refs_for_test(), 1);

    assert!(sim.deploy_mcv(
        mcv,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let yard = sim
        .substrate
        .entities
        .values()
        .find(|e| sim.interner.resolve(e.type_ref()) == "GACNST")
        .expect("deployed yard")
        .stable_id();
    assert_eq!(
        sim.trigger_runtime.object_tag(yard),
        Some(tag),
        "MCV deploy must move its trigger tag onto the deployed building"
    );
    assert_eq!(sim.trigger_runtime.object_tag(mcv), None);
    assert_eq!(sim.trigger_runtime.tag(tag).unwrap().refs_for_test(), 1);

    sim.finish_undeploy(
        yard,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let repacked = sim
        .substrate
        .entities
        .values()
        .find(|e| {
            sim.interner.resolve(e.type_ref()) == "AMCV"
                && sim.substrate.entities.is_object_alive(e.stable_id())
        })
        .expect("repacked MCV")
        .stable_id();
    assert_eq!(
        sim.trigger_runtime.object_tag(repacked),
        Some(tag),
        "building undeploy must move its trigger tag back onto the repacked vehicle"
    );
    assert_eq!(sim.trigger_runtime.object_tag(yard), None);
    assert_eq!(sim.trigger_runtime.tag(tag).unwrap().refs_for_test(), 1);
}

#[test]
fn unplaced_building_limbo_preserves_house_self_heal_count() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=CAHOSP\n\
         [CAHOSP]\nStrength=600\nArmor=wood\nInfantryGainSelfHeal=1\nUnitsGainSelfHeal=1\n\
         [Clear]\nBuildable=yes\n",
    ))
    .expect("self-heal rules");
    let mut sim = Simulation::with_seed(23);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let owner = sim.interner.intern("Americans");
    sim.houses.register(crate::sim::house_state::HouseState::new(
        owner, 0, None, true, 5000, 10,
    ));

    let placed = sim
        .spawn_object("CAHOSP", "Americans", 8, 8, 0, &rules)
        .expect("placed hospital");
    assert!(
        sim.substrate
            .entities
            .get(placed)
            .unwrap()
            .building_art
            .actually_placed()
    );
    assert_eq!(sim.houses[&owner].self_heal_infantry(), 1);
    assert_eq!(sim.houses[&owner].self_heal_units(), 1);

    // Construct a second hospital in Construction (so it enters the map
    // without running building opening / setting actually_placed), then limbo it.
    let unplaced = sim
        .construct_object_limbo_at_height(
            "CAHOSP",
            "Americans",
            12,
            12,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("unplaced hospital");
    sim.substrate
        .entities
        .mission_mut_for_test(unplaced)
        .unwrap()
        .set_current_for_test(
            crate::sim::mission::MissionId::from_known(
                crate::sim::mission::MissionType::Construction,
            ),
            0,
        );
    let _ = sim.reveal_entity_with_rules(unplaced, &rules);
    assert!(
        !sim.substrate.entities.status(unplaced).unwrap().in_limbo(),
        "constructing hospital must be on the map before limbo"
    );
    assert!(
        !sim.substrate
            .entities
            .get(unplaced)
            .unwrap()
            .building_art
            .actually_placed(),
        "constructing hospital must not be marked actually_placed"
    );
    let _ = sim.techno_limbo_with_context(unplaced, crate::sim::world::UninitContext::new(&rules));

    assert_eq!(
        sim.houses[&owner].self_heal_infantry(),
        1,
        "limboing a building that was never opened must not revoke house infantry self-heal"
    );
    assert_eq!(
        sim.houses[&owner].self_heal_units(),
        1,
        "limboing a building that was never opened must not revoke house unit self-heal"
    );
}

#[test]
fn cloakable_unit_revealed_outside_playfield_cloaks_immediately() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=SUB\n\
         [SUB]\nStrength=200\nArmor=heavy\nCloakable=yes\n",
    ))
    .expect("cloak rules");
    let mut sim = Simulation::with_seed(29);
    sim.set_playfield_bounds_for_test(Some(crate::sim::cell_rect::PlayfieldBounds {
        base: 70,
        off_fc: 2,
        off_100: 8,
        off_104: 65,
        off_108: 62,
    }));
    let owner = sim.interner.intern("Russians");
    sim.houses.register(crate::sim::house_state::HouseState::new(
        owner, 0, None, true, 5000, 10,
    ));

    // Place at (1, 1), which lies outside the configured playfield diamond.
    let sub = sim
        .construct_object_limbo_at_height(
            "SUB",
            "Russians",
            1,
            1,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("construct SUB");
    let outcome = sim.reveal_entity_with_rules(sub, &rules);
    assert!(matches!(
        outcome,
        crate::sim::world::RevealOutcome::Revealed { .. }
    ));
    assert!(
        !sim.substrate.entities.status(sub).unwrap().in_playfield(),
        "test coordinate must be outside playfield"
    );
    assert_eq!(
        sim.substrate.entities.cloak(sub).map(|c| c.state()),
        Some(2),
        "cloakable vehicle revealed off-playfield must immediately enter Cloaked state"
    );
}

#[test]
fn foot_reveal_restores_locomotor_power_clears_path_and_syncs_open_topped_riders() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n0=GI\n\
         [VehicleTypes]\n0=BFRT\n\
         [GI]\nStrength=100\nArmor=none\nSpeed=4\n\
         [BFRT]\nStrength=400\nArmor=heavy\nSpeed=4\nPassengers=5\nOpenTopped=yes\n",
    ))
    .expect("open-topped reveal rules");
    let mut sim = Simulation::with_seed(31);
    let owner = sim.interner.intern("Americans");
    sim.houses.register(crate::sim::house_state::HouseState::new(
        owner, 0, None, true, 5000, 10,
    ));

    let mut rider = GameEntity::test_default_of_category(
        20,
        "GI",
        "Americans",
        2,
        2,
        EntityCategory::Infantry,
    );
    rider.set_owner_for_test(owner);
    rider.set_type_ref_for_test(sim.interner.intern("GI"));
    rider.set_passenger_role_for_test(crate::sim::passenger::PassengerRole::inside_for_test(
        10, false,
    ));
    sim.substrate.entities.insert(rider);

    let mut cargo = crate::sim::passenger::PassengerCargo::new(5, 1.0);
    cargo.board_forced_chain(&[(20, 1.0)]);
    let mut bfrt = GameEntity::test_default(10, "BFRT", "Americans", 15, 18);
    bfrt.set_owner_for_test(owner);
    bfrt.set_type_ref_for_test(sim.interner.intern("BFRT"));
    bfrt.set_passenger_role_for_test(crate::sim::passenger::PassengerRole::transport(cargo));
    let mut loco = LocomotorState::for_test_kind(LocomotorKind::Drive);
    loco.power_off();
    bfrt.locomotor = Some(loco);
    bfrt.navigation
        .set_path_replay_for_test(crate::sim::components::FootPathQueue::for_test(
            vec![3],
            0,
            Some((15, 18)),
        ));
    sim.substrate.entities.insert(bfrt);

    let outcome = sim.reveal_entity_with_rules(10, &rules);
    assert!(matches!(
        outcome,
        crate::sim::world::RevealOutcome::Revealed { .. }
    ));

    let revealed = sim.substrate.entities.get(10).unwrap();
    assert!(
        revealed.locomotor.as_ref().unwrap().is_powered(),
        "revealing a foot object restores locomotor power"
    );
    assert_eq!(
        revealed.navigation.path_replay().first_direction(),
        None,
        "revealing a foot object clears its stale path head"
    );
    let synced_rider = sim.substrate.entities.get(20).unwrap();
    assert_eq!(
        (synced_rider.position.rx(), synced_rider.position.ry()),
        (15, 18),
        "revealing a loaded OpenTopped transport syncs rider coordinates"
    );
}

#[test]
fn placement_scope_limbo_preserves_base_reservation_and_unplaced_purifier_excluded() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=GAOREP\n\
         [GAOREP]\nStrength=1000\nArmor=wood\nOrePurifier=yes\n\
         [Clear]\nBuildable=yes\n",
    ))
    .expect("purifier rules");
    let mut sim = Simulation::with_seed(37);
    let owner = sim.interner.intern("Americans");
    sim.houses.register(crate::sim::house_state::HouseState::new(
        owner, 0, None, true, 5000, 10,
    ));

    let mut purifier = GameEntity::test_default_of_category(
        10,
        "GAOREP",
        "Americans",
        10,
        10,
        EntityCategory::Structure,
    );
    purifier.set_owner_for_test(owner);
    purifier.set_type_ref_for_test(sim.interner.intern("GAOREP"));
    purifier
        .seldom
        .type_facts
        .set_base_reservation_spacing_for_test(Some(1));
    sim.substrate.entities.insert(purifier);
    let _ = sim.reveal_entity_with_rules(10, &rules);
    assert_eq!(sim.substrate.base_reservations.raw_mask(None, 10, 10), 1);

    // Put the purifier on Guard so only actually_placed distinguishes it from an
    // opened purifier. Before building opening marks actually_placed, it must not count.
    let _ = sim.substrate.mission_assign_exact(
        10,
        crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Guard),
        0,
    );
    let (entity, status, mission) = (
        sim.substrate.entities.get(10).unwrap(),
        sim.substrate.entities.status(10).unwrap(),
        sim.substrate.entities.mission(10).unwrap(),
    );
    assert!(
        !crate::sim::miner::miner_system::counts_as_purifier(
            &sim.interner,
            &rules,
            entity,
            status,
            mission,
        ),
        "purifier not yet opened onto the map must not count for deposit bonus"
    );

    // Concealing inside an active placement scope must preserve base reservations.
    sim.with_object_placement_scope(|sim| {
        let _ = sim.techno_limbo_with_context(10, crate::sim::world::UninitContext::new(&rules));
    });
    assert_eq!(
        sim.substrate.base_reservations.raw_mask(None, 10, 10),
        1,
        "limbo during scenario placement scope must not release base area reservations"
    );

    // Re-reveal in Guard, open onto map, verify purifier counts, then conceal outside scope.
    let _ = sim.reveal_entity_with_rules(10, &rules);
    let _ = sim.substrate.mission_assign_exact(
        10,
        crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Guard),
        0,
    );
    sim.grand_opening(
        10,
        false,
        false,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let (entity, status, mission) = (
        sim.substrate.entities.get(10).unwrap(),
        sim.substrate.entities.status(10).unwrap(),
        sim.substrate.entities.mission(10).unwrap(),
    );
    assert!(
        crate::sim::miner::miner_system::counts_as_purifier(
            &sim.interner,
            &rules,
            entity,
            status,
            mission,
        ),
        "opened purifier must count for deposit bonus"
    );

    let _ = sim.techno_limbo_with_context(10, crate::sim::world::UninitContext::new(&rules));
    assert_eq!(
        sim.substrate.base_reservations.raw_mask(None, 10, 10),
        0,
        "normal limbo outside placement scope releases base area reservations"
    );
}

#[test]
fn grand_opening_activates_operational_gap_generator_immediately() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=GAGAP\n\
         [GAGAP]\nStrength=600\nArmor=wood\nGapGenerator=yes\nGapRadiusInCells=8\nPowered=no\n\
         [Clear]\nBuildable=yes\n",
    ))
    .expect("gap rules");
    let mut sim = Simulation::with_seed(41);
    sim.fog.set_width_for_test(32);
    sim.fog.set_height_for_test(32);
    let owner = sim.interner.intern("Americans");
    let enemy = sim.interner.intern("Russians");
    sim.houses.register(crate::sim::house_state::HouseState::new(
        owner, 0, None, true, 5000, 10,
    ));
    sim.houses.register(crate::sim::house_state::HouseState::new(
        enemy, 1, None, true, 5000, 10,
    ));
    sim.fog.ensure_viewer(enemy);

    let mut gap = GameEntity::test_default_of_category(
        10,
        "GAGAP",
        "Americans",
        16,
        16,
        EntityCategory::Structure,
    );
    gap.set_owner_for_test(owner);
    gap.set_type_ref_for_test(sim.interner.intern("GAGAP"));
    sim.substrate.entities.insert(gap);
    let _ = sim.reveal_entity_with_rules(10, &rules);
    let _ = sim.substrate.mission_assign_exact(
        10,
        crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Guard),
        0,
    );

    sim.grand_opening(
        10,
        false,
        false,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );

    let active_for_enemy = sim
        .substrate
        .entities
        .get(10)
        .unwrap()
        .building
        .gap_generator
        .viewers()
        .get(&enemy)
        .is_some_and(|deposit| deposit.active());
    assert!(
        active_for_enemy,
        "operational GapGenerator=yes structure must activate its shroud gap immediately in grand_opening"
    );
}

#[test]
fn deploy_order_refuses_emp_disabled_unit_until_emp_clears() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=AMCV\n\
         [BuildingTypes]\n0=GACNST\n\
         [AMCV]\nStrength=600\nArmor=heavy\nSpeed=4\nDeploysInto=GACNST\n\
         [GACNST]\nStrength=1000\nArmor=wood\n",
    ))
    .expect("deploy emp rules");
    let mut sim = Simulation::with_seed(43);
    let owner = sim.interner.intern("Americans");
    sim.houses.register(crate::sim::house_state::HouseState::new(
        owner, 0, None, true, 5000, 10,
    ));

    let mut mcv = GameEntity::test_default(10, "AMCV", "Americans", 10, 10);
    mcv.set_owner_for_test(owner);
    mcv.set_type_ref_for_test(sim.interner.intern("AMCV"));
    mcv.set_emp_remaining_for_test(15);
    sim.substrate.entities.insert(mcv);
    let _ = sim.reveal_entity_with_rules(10, &rules);

    let mut effects = crate::sim::world::FrameEffects::default();
    assert!(
        !crate::sim::deploy::issue_order(&mut sim, 10, &rules, &mut effects),
        "deploy order must be refused while the actor is disabled by EMP"
    );

    sim.substrate
        .entities
        .get_mut(10)
        .unwrap()
        .set_emp_remaining_for_test(0);
    assert!(
        crate::sim::deploy::issue_order(&mut sim, 10, &rules, &mut effects),
        "deploy order succeeds once EMP lock expires"
    );
}

#[test]
fn victim_side_detach_all_clears_drainers_link_and_power() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\n\
         [VehicleTypes]\n0=DRAINER\n\
         [BuildingTypes]\n0=POWERPLANT\n\
         [DRAINER]\nStrength=200\nArmor=light\n\
         [POWERPLANT]\nStrength=500\nArmor=wood\nPower=200\n",
    ))
    .expect("victim drain rules");
    let mut sim = Simulation::with_seed(53);
    let drainer_owner = sim.interner.intern("YuriCountry");
    let target_owner = sim.interner.intern("Americans");
    sim.houses.register(crate::sim::house_state::HouseState::new(
        drainer_owner,
        0,
        None,
        false,
        1000,
        10,
    ));
    sim.houses.register(crate::sim::house_state::HouseState::new(
        target_owner,
        1,
        None,
        true,
        1000,
        10,
    ));

    let mut drainer = GameEntity::test_default(10, "DRAINER", "YuriCountry", 4, 4);
    drainer.set_owner_for_test(drainer_owner);
    drainer.set_type_ref_for_test(sim.interner.intern("DRAINER"));
    sim.substrate.entities.insert(drainer);
    sim.substrate
        .entities
        .set_drain_target_for_test(10, Some(20));
    let _ = sim.reveal(10);

    let mut plant = GameEntity::test_default_of_category(
        20,
        "POWERPLANT",
        "Americans",
        6,
        4,
        EntityCategory::Structure,
    );
    plant.set_owner_for_test(target_owner);
    plant.set_type_ref_for_test(sim.interner.intern("POWERPLANT"));
    sim.substrate.entities.insert(plant);
    sim.substrate
        .entities
        .set_drain_draining_me_for_test(20, Some(10));
    let _ = sim.reveal(20);

    // Detaching the drained victim building must also clear the drainer's link.
    sim.detach_all_pointer_expired(20, &rules, &mut crate::sim::world::FrameEffects::default());

    assert_eq!(
        sim.substrate.entities.drain(10).target(),
        None,
        "victim-side detach must clear the drainer's active drain target"
    );
    assert_eq!(
        sim.substrate.entities.drain(20).draining_me(),
        None,
        "victim-side detach must clear the building's drainer link"
    );
}

#[test]
fn hover_pad_opening_spawns_pad_aircraft_at_building_center_with_tether_and_balanced_scope() {
    let art = IniFile::from_str("[HPAD]\nFoundation=2x2\nDockingOffset0=256,128,0\n");
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[General]\nSeparateAircraft=no\nPadAircraft=ORCA\n\
             [Countries]\n0=Americans\n\
             [AircraftTypes]\n0=ORCA\n\
             [BuildingTypes]\n0=HPAD\n\
             [ORCA]\nStrength=150\nSpeed=12\nArmor=light\nDock=HPAD\n\
             [HPAD]\nStrength=600\nArmor=wood\nHelipad=yes\nHoverPad=yes\nNumberOfDocks=1\n\
             [Clear]\nBuildable=yes\n",
        ),
        &art,
    )
    .expect("hover pad rules");
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    let mut sim = Simulation::with_seed(59);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner.intern("Americans");
    sim.houses.register(crate::sim::house_state::HouseState::new(
        owner, 0, None, true, 5000, 10,
    ));

    let pad = sim
        .construct_object_limbo_at_height(
            "HPAD",
            "Americans",
            10,
            10,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("construct HPAD");
    sim.substrate
        .entities
        .mission_mut_for_test(pad)
        .unwrap()
        .set_current_for_test(
            crate::sim::mission::MissionId::from_known(
                crate::sim::mission::MissionType::Construction,
            ),
            0,
        );
    let _ = sim.reveal_constructed_object_at_coord_with_overlay_context(
        pad,
        crate::sim::components::DriveCoord {
            x: 10 * 256,
            y: 10 * 256,
            z: 0,
        },
        0,
        crate::sim::world::PlacementEvidence::EvaluateMark,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let pad_center = {
        let (building, status) = sim.substrate.entities.get_with_status(pad).unwrap();
        crate::sim::movement::ground_pose::object_get_coords(
            building,
            status.on_bridge(),
            sim.map.resolved_terrain.as_ref(),
        )
    };
    let pad_dock = crate::sim::movement::building_dock_coordinate(
        &sim.substrate.entities,
        pad,
        None,
        sim.map.resolved_terrain.as_ref(),
        &rules,
        &sim.interner,
    )
    .expect("dock coordinate");
    assert_ne!(
        (pad_center.x, pad_center.y),
        (pad_dock.x, pad_dock.y),
        "test fixture must have a non-zero DockingOffset0"
    );

    sim.grand_opening(
        pad,
        false,
        false,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );

    assert_eq!(
        sim.object_placement_scope_depth(),
        0,
        "placement scope around bundled PadAircraft spawn must close cleanly"
    );
    let aircraft = sim
        .substrate
        .entities
        .values()
        .find(|e| sim.interner.resolve(e.type_ref()) == "ORCA")
        .expect("HoverPad opening must spawn bundled PadAircraft");
    let air_id = aircraft.stable_id();
    let (air_entity, air_status) = sim.substrate.entities.get_with_status(air_id).unwrap();
    let air_coord = crate::sim::movement::ground_pose::object_get_coords(
        air_entity,
        air_status.on_bridge(),
        sim.map.resolved_terrain.as_ref(),
    );
    assert_eq!(
        (air_coord.x, air_coord.y),
        (pad_center.x, pad_center.y),
        "bundled PadAircraft must spawn at building center rather than DockingOffset0"
    );
    assert_eq!(
        air_entity.seldom.radio_contacts.slot(0),
        Some(pad),
        "bundled PadAircraft must establish Hello radio contact with its pad"
    );
    assert_eq!(
        air_entity.seldom.tether.partner(),
        Some(pad),
        "bundled PadAircraft must be tethered to its pad"
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(pad)
            .unwrap()
            .seldom
            .tether
            .partner(),
        Some(air_id),
        "pad must record reciprocal tether with its bundled PadAircraft"
    );
}

#[test]
fn phobos_attach_effect_lethal_expire_bails_out_of_common_turn_steps() {
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[Countries]\n0=Americans\n\
         [VehicleTypes]\n0=VICTIM\n\
         [VICTIM]\nStrength=10\nSpeed=6\nArmor=none\nDamageSelf=yes\n\
         AttachEffect.AttachTypes=DOOM\nAttachEffect.Delays=-1\n\
         [HIT]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [EXPW]\nDamage=100\nRange=1\nWarhead=HIT\n\
         [AttachEffectTypes]\n0=DOOM\n\
         [DOOM]\nDuration=2\nExpireWeapon=EXPW\nExpireWeapon.TriggerOn=expire\n",
    ))
    .expect("attach effect bailout rules");
    assert!(rules.phobos());
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 67);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let victim = sim
        .spawn_object("VICTIM", "Americans", 12, 12, 0, &rules)
        .expect("spawn victim");
    assert_eq!(sim.substrate.entities.health(victim).unwrap().current(), 10);

    // Tick until Duration=2 expires mid-turn inside techno_common_steps and kills
    // the victim; the post-AttachEffect alive guard must bail out cleanly.
    for _ in 0..4 {
        sim.advance_tick(&[], Some(&rules), None, None, 67);
    }
    assert!(
        sim.substrate.entities.get(victim).is_none()
            || !sim
                .substrate
                .entities
                .status(victim)
                .unwrap()
                .is_object_alive(),
        "lethal ExpireWeapon during AttachEffect update must kill the owner and bail out cleanly"
    );
}

#[test]
fn repeat_uninit_on_smudge_and_spotlight_skips_second_limbo_expiry_broadcast() {
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[Countries]\n0=Americans\n\
         [BuildingTypes]\n0=GUARD\n\
         [GUARD]\nStrength=500\nHasSpotlight=yes\n",
    ))
    .expect("spotlight rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 71);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let tower = sim
        .spawn_object("GUARD", "Americans", 10, 10, 0, &rules)
        .expect("spawn spotlight tower");
    let spotlight_id = sim
        .substrate
        .entities
        .get(tower)
        .unwrap()
        .building
        .building_light
        .light()
        .expect("HasSpotlight=yes building must create a spotlight");

    // Register tower as an explicit expiry listener for its spotlight to count
    // broadcasts across first vs repeat UnInit.
    sim.lifecycle_test_events.clear();
    sim.uninit(spotlight_id);
    let first_visits = sim
        .lifecycle_test_events
        .iter()
        .filter(|event| {
            matches!(
                event,
                crate::sim::world::LifecycleTestEvent::UninitRemovalListenerVisited {
                    expired_id,
                    ..
                } if *expired_id == spotlight_id
            )
        })
        .count();
    assert_eq!(
        first_visits, 2,
        "first active Spotlight UnInit broadcasts both direct and limbo-phase expiry"
    );
    assert!(
        !sim.substrate.spotlights.get(spotlight_id).unwrap().alive(),
        "Spotlight must be marked not alive after UnInit"
    );

    // Repeat UnInit while already retired must skip the limbo-phase broadcast.
    let before_repeat = sim.lifecycle_test_events.len();
    sim.uninit(spotlight_id);
    let repeat_visits = sim.lifecycle_test_events[before_repeat..]
        .iter()
        .filter(|event| {
            matches!(
                event,
                crate::sim::world::LifecycleTestEvent::UninitRemovalListenerVisited {
                    expired_id,
                    ..
                } if *expired_id == spotlight_id
            )
        })
        .count();
    assert_eq!(
        repeat_visits, 1,
        "repeat Spotlight UnInit while already retired must skip the limbo-phase broadcast"
    );

    // Smudge marks in_limbo on first UnInit so repeat UnInit likewise skips the limbo broadcast.
    sim.map.smudge_grid = Some(crate::sim::smudge_grid::SmudgeGrid::new(8, 8));
    let smudge_id = sim
        .map
        .smudge_grid
        .as_mut()
        .unwrap()
        .insert_object_for_test(
            900,
            0,
            crate::sim::smudge_grid::SimCoord {
                x: 512,
                y: 512,
                z: 0,
            },
        );
    assert!(!sim.map.smudge_grid.as_ref().unwrap().object(smudge_id).unwrap().in_limbo());
    let before_smudge_first = sim.lifecycle_test_events.len();
    sim.uninit(smudge_id);
    let smudge_first_visits = sim.lifecycle_test_events[before_smudge_first..]
        .iter()
        .filter(|event| {
            matches!(
                event,
                crate::sim::world::LifecycleTestEvent::UninitRemovalListenerVisited {
                    expired_id,
                    listener_id,
                    ..
                } if *expired_id == smudge_id && *listener_id == tower
            )
        })
        .count();
    assert_eq!(
        smudge_first_visits, 2,
        "first active Smudge UnInit broadcasts both direct and limbo-phase expiry"
    );
    assert!(sim.map.smudge_grid.as_ref().unwrap().object(smudge_id).unwrap().in_limbo());
    let before_smudge_repeat = sim.lifecycle_test_events.len();
    sim.uninit(smudge_id);
    let smudge_repeat_visits = sim.lifecycle_test_events[before_smudge_repeat..]
        .iter()
        .filter(|event| {
            matches!(
                event,
                crate::sim::world::LifecycleTestEvent::UninitRemovalListenerVisited {
                    expired_id,
                    listener_id,
                    ..
                } if *expired_id == smudge_id && *listener_id == tower
            )
        })
        .count();
    assert_eq!(
        smudge_repeat_visits, 1,
        "repeat Smudge UnInit while already in limbo must skip the limbo-phase broadcast"
    );
    assert!(sim.map.smudge_grid.as_ref().unwrap().object(smudge_id).unwrap().in_limbo());
}
