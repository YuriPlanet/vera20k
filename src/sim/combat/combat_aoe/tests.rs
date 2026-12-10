use crate::sim::team_script_vm::passes::TeamRosterVm;
use crate::sim::terrain_object::{TerrainObjectLifecycle, TerrainObjectState};

use super::*;
use crate::map::bridge_facts::{BRIDGE_FLAG_STRUCTURAL, BridgeCellFacts};
use crate::map::houses::HouseAllianceMap;
use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::intern::{StringInterner, test_intern, test_interner};
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::{CellListInsertion, OccupancyGrid};
use crate::sim::world::Simulation;

const CELL_INSET_FIXTURE_RULES: &str = "[VehicleTypes]\n0=FIRER\n1=SPRAY\n2=NOAREA\n3=EMPTY\n4=TARGET\n\
         [WeaponTypes]\n0=AREA\n1=DIRECT\n[Projectiles]\n0=INVIS\n\
         [Warheads]\n0=WH\n[FIRER]\nSecondary=AREA\n\
         [SPRAY]\nSprayAttack=yes\nPrimary=AREA\nSecondary=DIRECT\n\
         [NOAREA]\nSecondary=DIRECT\n\
         [AREA]\nProjectile=INVIS\nWarhead=WH\nAreaFire=yes\n\
         [DIRECT]\nProjectile=INVIS\nWarhead=WH\nAreaFire=no\n\
         [INVIS]\n[WH]\nCellSpread=3\nCellInset=2\n";

fn cell_inset_fixture() -> (RuleSet, Simulation) {
    let ini = IniFile::from_str(CELL_INSET_FIXTURE_RULES);
    let rules = RuleSet::from_ini(&ini).expect("CellInset fixture rules parse");
    cell_inset_world(rules)
}

fn cell_inset_world(rules: RuleSet) -> (RuleSet, Simulation) {
    let mut world = Simulation::new();
    let entities = [
        (1, "FIRER", 10, 10),
        (2, "TARGET", 11, 10),
        (3, "TARGET", 12, 10),
        (4, "SPRAY", 10, 10),
        (5, "NOAREA", 10, 10),
        (6, "EMPTY", 10, 10),
    ];
    for (stable_id, type_id, rx, ry) in entities {
        let type_ref = world.interner.intern(type_id);
        let mut entity = GameEntity::test_default(stable_id, type_id, "House", rx, ry);
        entity.set_type_ref_for_test(type_ref);
        world.substrate.entities.insert(entity);
    }
    world.interner.bind_types(&rules);
    (rules, world)
}

fn hit_ids(hits: &[EntityDamageEvent]) -> Vec<u64> {
    hits.iter().map(|event| event.target_id).collect()
}

#[test]
fn techno_triggers_cell_inset_includes_threshold_and_uses_native_deploy_slot() {
    let (rules, world) = cell_inset_fixture();

    assert!(techno_triggers_cell_inset(
        &world.substrate.entities,
        &world.substrate.voxel_anims,
        &world.interner,
        &world.terrain_objects,
        world.map.resolved_terrain.as_ref(),
        1,
        TargetKind::Entity(2),
        &rules,
    ));
    assert!(!techno_triggers_cell_inset(
        &world.substrate.entities,
        &world.substrate.voxel_anims,
        &world.interner,
        &world.terrain_objects,
        world.map.resolved_terrain.as_ref(),
        1,
        TargetKind::Entity(3),
        &rules,
    ));
    assert!(techno_triggers_cell_inset(
        &world.substrate.entities,
        &world.substrate.voxel_anims,
        &world.interner,
        &world.terrain_objects,
        world.map.resolved_terrain.as_ref(),
        4,
        TargetKind::Entity(2),
        &rules,
    ));

    let mut layers = crate::rules::native_processing::RulesLayerStack::new(IniFile::from_str(
        CELL_INSET_FIXTURE_RULES,
    ));
    layers.push(
        crate::rules::native_processing::RulesLayerKind::Scenario,
        IniFile::from_str("[WH]\nCellSpread=1e999\nCellInset=1e999\n"),
    );
    let nan_rules = RuleSet::from_rules_layers(&layers).expect("NaN threshold rules");
    let (nan_rules, nan_world) = cell_inset_world(nan_rules);
    assert!(techno_triggers_cell_inset(
        &nan_world.substrate.entities,
        &nan_world.substrate.voxel_anims,
        &nan_world.interner,
        &nan_world.terrain_objects,
        nan_world.map.resolved_terrain.as_ref(),
        1,
        TargetKind::Entity(2),
        &nan_rules,
    ));
}

#[test]
fn techno_triggers_cell_inset_requires_area_fire_and_a_deploy_weapon() {
    let (rules, world) = cell_inset_fixture();

    assert!(!techno_triggers_cell_inset(
        &world.substrate.entities,
        &world.substrate.voxel_anims,
        &world.interner,
        &world.terrain_objects,
        world.map.resolved_terrain.as_ref(),
        5,
        TargetKind::Entity(2),
        &rules,
    ));
    assert!(!techno_triggers_cell_inset(
        &world.substrate.entities,
        &world.substrate.voxel_anims,
        &world.interner,
        &world.terrain_objects,
        world.map.resolved_terrain.as_ref(),
        6,
        TargetKind::Entity(2),
        &rules,
    ));
}

fn wall_aoe_fixture(
    cell_spread: &str,
    warhead_flags: &str,
) -> (RuleSet, WarheadType, OverlayTypeRegistry) {
    let ini = IniFile::from_str(&format!(
        "[InfantryTypes]\n\
         [VehicleTypes]\n0=MTNK\n\
         [AircraftTypes]\n\
         [BuildingTypes]\n\
         [Warheads]\n0=WH\n\
         [OverlayTypes]\n0=GASAND\n1=CYCL\n2=GAWALL\n\
         [WH]\nCellSpread={cell_spread}\n{warhead_flags}\n\
         [MTNK]\nStrength=300\n\
         [GASAND]\nWall=yes\nArmor=wood\nStrength=400\n\
         [CYCL]\nWall=yes\nArmor=wood\nStrength=400\n\
         [GAWALL]\nWall=yes\nArmor=concrete\nStrength=400\n"
    ));
    let art = IniFile::from_str(
        "[GASAND]\nDamageLevels=2\n\
         [CYCL]\nDamageLevels=2\n\
         [GAWALL]\nDamageLevels=3\n",
    );
    let rules = RuleSet::from_ini(&ini).expect("wall AoE rules parse");
    let warhead = WarheadType::from_ini_section("WH", ini.section("WH").expect("WH section"));
    let registry = OverlayTypeRegistry::from_ini(&ini, Some(&art));
    (rules, warhead, registry)
}

/// Exact detonation coordinate at the impact cell's centre.
fn center_impact(z_leptons: i32) -> AoEAirImpact {
    AoEAirImpact {
        sub_x: CELL_CENTER_LEPTON,
        sub_y: CELL_CENTER_LEPTON,
        z_leptons,
    }
}

/// Native cell-list collection. `air_z` is the exact centre impact Z;
/// `None` takes the whole-Level adapter at level 0.
fn native_lists<'a>(
    occupancy: &'a OccupancyGrid,
    terrain: &'a mut ResolvedTerrainGrid,
    air_z: Option<i32>,
) -> AoELayerContext<'a> {
    AoELayerContext {
        occupancy: Some(occupancy),
        terrain: Some(terrain),
        air_impact: air_z.map(center_impact),
        ..AoELayerContext::default()
    }
}

/// Native AddContent on the ground list: a nonbuilding at the head.
fn prepend_ground(occupancy: &mut OccupancyGrid, rx: u16, ry: u16, id: u64) {
    occupancy.add(
        rx,
        ry,
        id,
        MovementLayer::Ground,
        None,
        CellListInsertion::PrependNonBuilding,
    );
}

/// State the production ordered receiver commit (`commit_damage_events`)
/// keeps across calls; no house order, overlays or traces.
struct ReceiverCommit {
    houses: crate::sim::houses::Houses,
    alliances: HouseAllianceMap,
    main_rng: SimRng,
    scenario_rng: SimRng,
    handled_deaths: Vec<u64>,
    sounds: Option<Vec<crate::sim::world::SimSoundEvent>>,
}

impl ReceiverCommit {
    fn new() -> Self {
        Self {
            houses: crate::sim::houses::Houses::default(),
            alliances: HouseAllianceMap::new(),
            main_rng: SimRng::new(1),
            scenario_rng: SimRng::new(2),
            handled_deaths: Vec::new(),
            sounds: None,
        }
    }

    fn run(
        &mut self,
        hits: &[EntityDamageEvent],
        entities: &mut EntityStore,
        occupancy: &mut OccupancyGrid,
        rules: &RuleSet,
        interner: &mut StringInterner,
        terrain: &mut ResolvedTerrainGrid,
    ) -> (
        crate::sim::combat::DeathEffects,
        Vec<crate::sim::combat::UnderAttackEvent>,
    ) {
        crate::sim::combat::commit_damage_events(
            hits,
            entities,
            occupancy,
            rules,
            interner,
            &mut self.houses,
            &self.alliances,
            &mut self.main_rng,
            &mut self.scenario_rng,
            &mut self.handled_deaths,
            None,
            None,
            Some(terrain),
            0,
            &mut None,
            &mut self.sounds.as_mut(),
        )
    }
}

/// Ares 3.0 DamageArea_CellSpread1/2/3 (`100531F0`/`10053250`/`10053270`,
/// hooks `0x4895B8`/`0x4895C7`/`0x4899BE`): the CellSpreadEnumerator's
/// first ring visits `(-1,-1)` before `(1,-1)`; the stock table visits
/// `(1,-1)` first.
#[test]
fn ares_area_damage_walks_the_cell_spread_enumerator_ring_order() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let ini = IniFile::from_str(
        "[InfantryTypes]\n\
         [VehicleTypes]\n0=TESTUNIT\n\
         [AircraftTypes]\n\
         [BuildingTypes]\n\
         [Warheads]\n0=RINGWH\n\
         [TESTUNIT]\nStrength=100\nArmor=heavy\n\
         [RINGWH]\nCellSpread=1\nPercentAtMax=1\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    );
    let rules = RuleSet::from_ini(&ini).expect("ring rules");
    let warhead = rules.warhead("RINGWH").unwrap().clone();
    let make_ground = |stable_id, rx, ry, sub_x, sub_y| {
        let mut entity = GameEntity::test_default(stable_id, "TESTUNIT", "Soviet", rx, ry);
        entity
            .position
            .set_sub_x_for_test(SimFixed::from_num(sub_x));
        entity
            .position
            .set_sub_y_for_test(SimFixed::from_num(sub_y));
        entity
    };
    let mut entities = EntityStore::new();
    entities.insert(make_ground(100, 20, 20, 128, 128));
    // (1,-1) and (-1,-1), each about 182 leptons from the impact.
    entities.insert(make_ground(200, 21, 19, 0, 255));
    entities.insert(make_ground(300, 19, 19, 255, 255));
    let mut occupancy = OccupancyGrid::new();
    for &(id, rx, ry) in &[(100, 20, 20), (200, 21, 19), (300, 19, 19)] {
        prepend_ground(&mut occupancy, rx, ry, id);
    }
    let mut terrain = crate::map::resolved_terrain::test_grid(48, 48, test_terrain_cell);
    let mut interner = test_interner();
    let _handles =
        crate::sim::type_handle_table::ResolvedRuleHandles::resolve(&rules, &mut interner);
    let warhead_ref = interner.intern("RINGWH");
    let result = apply_aoe_damage(
        &mut entities,
        20,
        20,
        30,
        &warhead,
        &rules,
        &mut interner,
        (crate::sim::combat::RAD_NO_ATTACKER, warhead_ref),
        native_lists(&occupancy, &mut terrain, None),
    );
    assert_eq!(hit_ids(&result.hits), vec![100, 300, 200]);
}

/// AreaDamage restores before conditionally clearing the Cell target.
/// Excluding Terrain receivers must not remove live Terrain from target admission.
#[test]
fn cell_expiry_restores_terrain_target_independently_of_damage_collection() {
    use crate::sim::combat::receiver_fixture::{FixturePolicy, FixtureTrace};
    use crate::sim::world::Simulation;

    for (label, health, lifecycle, present, collect_terrain, admitted) in [
        (
            "live excluded",
            100,
            TerrainObjectLifecycle::Live,
            true,
            false,
            true,
        ),
        (
            "live included",
            100,
            TerrainObjectLifecycle::Live,
            true,
            true,
            true,
        ),
        (
            "zero health",
            0,
            TerrainObjectLifecycle::Live,
            true,
            false,
            false,
        ),
        (
            "limbo",
            100,
            TerrainObjectLifecycle::Limbo,
            true,
            false,
            true,
        ),
        (
            "uninitialized",
            100,
            TerrainObjectLifecycle::Destroyed,
            true,
            false,
            false,
        ),
        (
            "missing",
            100,
            TerrainObjectLifecycle::Live,
            false,
            false,
            false,
        ),
    ] {
        let (rules, warhead, registry) =
            wall_aoe_fixture("1", "WallAbsoluteDestroyer=yes\nWall=yes");
        let mut world = Simulation::with_seed(5);
        world.interner = test_interner();
        world.map.resolved_terrain = Some(crate::sim::tiberium::test_support::flat_terrain(16, 16));
        let mut overlays = OverlayGrid::new(16, 16);
        overlays.place_overlay(8, 8, 2, 0);
        world.map.overlay_grid = Some(overlays);
        world.receiver_fixture = Some(FixturePolicy {
            current_tick: 0,
            require_playfield_membership: false,
            fog_enabled: false,
            radiation_enabled: false,
            sound_enabled: false,
            terrain_collection: collect_terrain,
            trace: FixtureTrace::default(),
            deferred_tiberium: Vec::new(),
            tail_effects: Vec::new(),
            admitted_spawns: Vec::new(),
        });

        let saved = Some(TargetKind::Entity(100));
        let mut listener = GameEntity::test_default(20, "MTNK", "Americans", 2, 2);
        listener
            .attack_target
            .set_for_test(Some(TargetKind::Cell(8, 8)));
        listener.seldom.suspended_attack_target.set_for_test(saved);
        listener.mission.apply_test_fixture(MissionTestFixture {
            current: MissionId::from_known(MissionType::Attack),
            suspended: MissionId::from_known(MissionType::Guard),
            queued: MissionId::NONE,
            movement_bypass_latch: 0,
            handler_state: 0,
            mission_start_frame: 0,
            ai_counter: 0,
            dispatch_timer: MissionDispatchTimer::at_frame(0),
        });
        world.substrate.entities.insert(listener);
        if present {
            // Explicit admission controls, not a simulated death/limbo
            // transition. Terrain remains in its real owning store.
            let type_ref = world.interner.intern("TREE01");
            let mut tree = TerrainObjectState::for_test(100, type_ref, 9, 8);
            tree.set_health_for_test(health);
            tree.set_lifecycle_for_test(lifecycle);
            world
                .terrain_objects
                .objects_mut_for_test()
                .insert(100, tree);
            world
                .terrain_objects
                .cell_index_mut_for_test()
                .insert((9, 8), 100);
        }
        let warhead_ref = world.interner.intern("WH");
        let result = super::super::world_receiver::collect_area(
            &mut world,
            &rules,
            Some(&registry),
            (8, 8),
            1,
            &warhead,
            true,
            (super::super::RAD_NO_ATTACKER, None, warhead_ref),
            Some(center_impact(0)),
            0,
            &mut crate::sim::world::FrameEffects::default(),
        );

        assert_eq!(
            world
                .map
                .overlay_grid
                .as_ref()
                .unwrap()
                .cell(8, 8)
                .overlay_id,
            None,
            "{label}"
        );
        let listener = world.substrate.entities.get(20).unwrap();
        assert_eq!(
            listener.attack_target.target(),
            admitted.then_some(saved.unwrap()),
            "{label}"
        );
        assert_eq!(
            listener.mission.current(),
            MissionId::from_known(MissionType::Guard),
            "{label}"
        );
        assert_eq!(listener.mission.suspended(), MissionId::NONE, "{label}");
        assert_eq!(
            result.cell_target_detaches,
            vec![CellTargetDetach {
                listener_id: 20,
                restored: true,
                cleared: false,
            }],
            "{label}: Restore replaces the Cell target before the conditional clear"
        );
        assert_eq!(
            result.receivers.iter().any(|receiver| matches!(
                receiver, AreaDamageReceiver::Terrain(event) if event.stable_id == 100
            )),
            collect_terrain,
            "{label}: receiver inclusion is independent of target admission"
        );
    }
}

#[test]
fn bridge_object_layer_keeps_fixed_stride_alias_and_live_dummy_floor() {
    let (_, _, terrain, _, _, _) = bridge_layer_test_fixture();
    // (517,4) aliases the allocated native512-stride slot(5,5).
    assert_eq!(
        select_object_damage_layer(&terrain, 517, 4, center_impact(209)),
        ListLayer::Bridge
    );
    let dummy = terrain.shared_cell_dummy();
    dummy.test_set_retained_bridge_flags(BRIDGE_FLAG_STRUCTURAL);
    terrain.test_set_dummy_cell_level_slope(-1, 1);
    terrain.stamp_dummy_cell_requested_coord(77, 88);
    for (z_leptons, expected) in [(106, ListLayer::Ground), (107, ListLayer::Bridge)] {
        // Native signed levelFF ramp1 at local(1,0) is-102; Map578080
        // stamps this same retained Dummy and adds no deck to its floor.
        let impact = AoEAirImpact {
            sub_x: SimFixed::from_num(1),
            sub_y: SimFixed::ZERO,
            z_leptons,
        };
        assert_eq!(
            select_object_damage_layer(&terrain, 20, 20, impact),
            expected
        );
        assert_eq!(dummy.snapshot().coord, (20, 20));
    }
    assert_eq!(terrain.dummy_cell_level_slope(), (-1, 1));
    // Whole-Level compatibility uses the same canonical lookup/floor arm.
    let legacy = air_impact_from_layer_z(
        Some(&terrain),
        20,
        20,
        SimFixed::from_num(1),
        SimFixed::ZERO,
        1,
    )
    .unwrap();
    assert_eq!(legacy.z_leptons, 106);
    assert_eq!(
        select_object_damage_layer(&terrain, 20, 20, legacy),
        ListLayer::Ground
    );
}

// Stock house admission only. Ares replaces the ally gate with
// WarheadExt 10051B70 on the live attacker's owner (receiver_call.rs, with
// its own tests), where a same-owner target follows AffectsAllies.
#[test]
fn gsi_04_07_damage_receiver_pipeline_source_admission_and_house_snapshot() {
    fn run(
        damage_self: bool,
        warhead_name: &str,
    ) -> (
        Vec<u64>,
        Vec<Option<crate::sim::intern::InternedId>>,
        [i32; 3],
    ) {
        let ini = IniFile::from_str(&format!(
            "[InfantryTypes]\n\
             [VehicleTypes]\n0=SOURCE\n1=TARGET\n\
             [AircraftTypes]\n\
             [BuildingTypes]\n\
             [Warheads]\n0=OrdinaryWH\n1=CrushWH\n2=SelfWH\n\
             [CombatDamage]\nCrushWarhead=CrushWH\nMaxDamage=10000\n\
             [SOURCE]\nStrength=100\nArmor=heavy\nDamageSelf={}\n\
             [TARGET]\nStrength=100\nArmor=heavy\n\
             [OrdinaryWH]\nCellSpread=0\nAffectsAllies=no\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [CrushWH]\nCellSpread=0\nAffectsAllies=no\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [SelfWH]\nCellSpread=0\nAffectsAllies=no\nAllowDamageOnSelf=yes\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
            if damage_self { "yes" } else { "no" }
        ));
        let rules = RuleSet::from_ini(&ini).expect("receiver admission fixture");
        let warhead = rules.warhead(warhead_name).unwrap().clone();
        let mut interner = test_interner();
        let _handles =
            crate::sim::type_handle_table::ResolvedRuleHandles::resolve(&rules, &mut interner);
        let warhead_ref = interner.intern(warhead_name);
        let source_house = interner.intern("SourceHouse");
        let ally_house = interner.intern("AllyHouse");
        let enemy_house = interner.intern("EnemyHouse");
        let source_type = interner.intern("SOURCE");
        let target_type = interner.intern("TARGET");

        let mut entities = EntityStore::new();
        let mut source = GameEntity::test_default(1, "SOURCE", "SourceHouse", 1, 1);
        source.set_type_ref_for_test(source_type);
        source.set_owner_for_test(source_house);
        entities.insert(source);
        let mut ally = GameEntity::test_default(2, "TARGET", "AllyHouse", 1, 1);
        ally.set_type_ref_for_test(target_type);
        ally.set_owner_for_test(ally_house);
        entities.insert(ally);
        let mut enemy = GameEntity::test_default(3, "TARGET", "EnemyHouse", 1, 1);
        enemy.set_type_ref_for_test(target_type);
        enemy.set_owner_for_test(enemy_house);
        entities.insert(enemy);
        let mut occupancy = OccupancyGrid::new();
        for stable_id in [3, 2, 1] {
            prepend_ground(&mut occupancy, 1, 1, stable_id);
        }
        let mut terrain = crate::map::resolved_terrain::test_grid(3, 3, test_terrain_cell);
        let aoe = apply_aoe_damage(
            &mut entities,
            1,
            1,
            40,
            &warhead,
            &rules,
            &mut interner,
            (1, Some(source_house), warhead_ref),
            native_lists(&occupancy, &mut terrain, None),
        );
        let ids = hit_ids(&aoe.hits);
        let captured_houses = aoe.hits.iter().map(|event| event.source_house).collect();

        // The event keeps the detonation's House, but stock AffectsAllies
        // (TechnoClass::ReceiveDamage 0x701CAC) asks the live attacker's
        // current House: after the source changes owner, EnemyHouse
        // answers, so the ally is hit and EnemyHouse's own units are not.
        entities.change_owner(1, enemy_house);
        let mut commit = ReceiverCommit::new();
        commit
            .alliances
            .entry("SOURCEHOUSE".to_string())
            .or_default()
            .insert("ALLYHOUSE".to_string());
        let (death, pings) = commit.run(
            &aoe.hits,
            &mut entities,
            &mut occupancy,
            &rules,
            &mut interner,
            &mut terrain,
        );
        assert!(death.despawned_ids.is_empty());
        assert!(pings.is_empty());
        (
            ids,
            captured_houses,
            [
                entities.get(1).unwrap().health.current(),
                entities.get(2).unwrap().health.current(),
                entities.get(3).unwrap().health.current(),
            ],
        )
    }

    let source_house = test_intern("SourceHouse");
    let (ordinary_ids, ordinary_houses, ordinary_hp) = run(false, "OrdinaryWH");
    assert_eq!(ordinary_ids, vec![2, 3]);
    assert_eq!(ordinary_houses, vec![Some(source_house); 2]);
    assert_eq!(ordinary_hp, [100, 60, 100]);

    // The collected source is its own attacker, so its now-EnemyHouse
    // owner counts it an ally too.
    let (damage_self_ids, _, damage_self_hp) = run(true, "OrdinaryWH");
    assert_eq!(damage_self_ids, vec![1, 2, 3]);
    assert_eq!(damage_self_hp, [100, 60, 100]);

    let (crush_ids, _, crush_hp) = run(false, "CrushWH");
    assert_eq!(crush_ids, vec![1, 2, 3]);
    assert_eq!(crush_hp, [100, 60, 100]);

    // Phobos `Explosion_Damage_DamageSelf @ 0x004896EC` skips the source
    // exclusion, so a DamageSelf=no source still collects its own hit. The
    // key also turns Phobos on for this fixture.
    let (allow_ids, _, allow_hp) = run(false, "SelfWH");
    assert_eq!(allow_ids, vec![1, 2, 3]);
    assert_eq!(allow_hp, [100, 60, 100]);
}

/// `MapClass_DamageArea_AirDamageSelfFix @ 0x00489416`: while Phobos plays,
/// the airborne list applies the same source rule as the ground list, but
/// `CrushWarhead` does not admit the source there.
#[test]
fn gsi_04_07_airborne_source_admission_applies_phobos_fix() {
    fn run(
        phobos_master: bool,
        damage_self: bool,
        global_allow: bool,
        warhead_name: &str,
    ) -> (Vec<u64>, bool) {
        let general = if global_allow {
            "Phobos=yes\nAllowDamageOnSelf=yes"
        } else if phobos_master {
            "Phobos=yes"
        } else {
            "FixtureOnly=1"
        };
        let self_allow = if warhead_name == "SelfWH" {
            "AllowDamageOnSelf=yes\n"
        } else {
            ""
        };
        let ini = IniFile::from_str(&format!(
            "[General]\n{general}\n\
             [VehicleTypes]\n\
             [InfantryTypes]\n\
             [AircraftTypes]\n0=SOURCE\n\
             [BuildingTypes]\n\
             [Warheads]\n0=OrdinaryWH\n1=SelfWH\n2=CrushWH\n\
             [CombatDamage]\nCrushWarhead=CrushWH\nMaxDamage=10000\n\
             [SOURCE]\nStrength=100\nArmor=heavy\nDamageSelf={}\n\
             [OrdinaryWH]\nCellSpread=0\nAffectsAllies=no\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [SelfWH]\nCellSpread=0\nAffectsAllies=no\n{self_allow}\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [CrushWH]\nCellSpread=0\nAffectsAllies=no\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
            if damage_self { "yes" } else { "no" }
        ));
        let rules = RuleSet::from_ini(&ini).expect("airborne self-damage fixture");
        let warhead = rules.warhead(warhead_name).unwrap().clone();
        let mut interner = test_interner();
        let _handles =
            crate::sim::type_handle_table::ResolvedRuleHandles::resolve(&rules, &mut interner);
        let warhead_ref = interner.intern(warhead_name);
        let source_house = interner.intern("SourceHouse");
        let source_type = interner.intern("SOURCE");

        let mut entities = EntityStore::new();
        let mut source = GameEntity::test_default(1, "SOURCE", "SourceHouse", 5, 5);
        source.set_type_ref_for_test(source_type);
        source.set_category_for_test(EntityCategory::Aircraft);
        source.lifecycle.set_cell_marked_for_test(true);
        source.position.set_sub_x_for_test(SimFixed::from_num(128));
        source.position.set_sub_y_for_test(SimFixed::from_num(128));
        source.position.set_z_for_test(4);
        source.position.set_exact_z_leptons_for_test(Some(4 * 256));
        entities.insert(source);
        let bucket = crate::sim::occupancy::air_spatial_bucket_index(5, 5, 10, 10);
        entities.set_air_membership(1, Some(bucket), 1);

        let mut terrain = crate::map::resolved_terrain::test_grid(10, 10, test_terrain_cell);
        let occupancy = OccupancyGrid::new();
        let center = crate::sim::cell_rect::get_cellclass_fallback(Some(&terrain), 5, 5);
        assert_eq!(
            entities
                .airborne_in_query_order(&center, 0, (10, 10))
                .collect::<Vec<_>>(),
            vec![1],
            "the fixture source is in the centre air bucket"
        );
        assert!(
            impact_is_above_ground(&terrain, 5, 5, center_impact(4 * 256), &warhead, &rules),
            "the fixture impact is above the ground"
        );
        let aoe = apply_aoe_damage(
            &mut entities,
            5,
            5,
            10,
            &warhead,
            &rules,
            &mut interner,
            (1, Some(source_house), warhead_ref),
            native_lists(&occupancy, &mut terrain, Some(4 * 256)),
        );
        (hit_ids(&aoe.hits), rules.phobos())
    }

    let (retail_ids, retail_phobos) = run(false, false, false, "OrdinaryWH");
    assert!(!retail_phobos);
    assert_eq!(
        retail_ids,
        vec![1],
        "retail's airborne phase admits the source unconditionally"
    );

    let (fixed_ids, fixed_phobos) = run(true, false, false, "OrdinaryWH");
    assert!(fixed_phobos);
    assert!(
        fixed_ids.is_empty(),
        "the Phobos air fix drops a DamageSelf=no source"
    );

    let (crush_ids, crush_phobos) = run(true, false, false, "CrushWH");
    assert!(crush_phobos);
    assert!(
        crush_ids.is_empty(),
        "CrushWarhead is ground-only and does not admit the airborne source"
    );

    let (own_ids, _) = run(true, true, false, "OrdinaryWH");
    assert_eq!(own_ids, vec![1], "DamageSelf=yes still admits the source");

    let (allow_ids, allow_phobos) = run(false, false, false, "SelfWH");
    assert!(allow_phobos, "the warhead key opens the switch");
    assert_eq!(
        allow_ids,
        vec![1],
        "AllowDamageOnSelf admits the source in the air phase"
    );

    let (global_ids, global_phobos) = run(false, false, true, "OrdinaryWH");
    assert!(global_phobos, "the global key opens the switch");
    assert_eq!(
        global_ids,
        vec![1],
        "the global AllowDamageOnSelf admits the source in the air phase"
    );
}

#[test]
fn gsi_04_07_damage_nonfatal_infantry_scatter_precedes_fear() {
    #[derive(Debug)]
    struct Outcome {
        health: i32,
        fear: u16,
        destination: Option<(u16, u16)>,
        queued_mission: MissionId,
        rng_changed: bool,
        rng_indices: serde_json::Value,
        setter: serde_json::Value,
    }

    #[derive(Default)]
    struct ScatterFixture {
        doing: i32,
        animation: Option<crate::sim::animation::SequenceKind>,
        first_bridge: bool,
        all_bridges: bool,
        head: Option<crate::sim::components::DriveCoord>,
        outside: bool,
        entry_case: Option<serde_json::Value>,
    }

    fn run(
        mission: MissionType,
        attacker_present: bool,
        health: i32,
        fraidycat: bool,
        human_control: Option<bool>,
        team: bool,
        nav: bool,
    ) -> Outcome {
        run_fixture(
            mission,
            attacker_present,
            health,
            fraidycat,
            human_control,
            team,
            nav,
            ScatterFixture {
                doing: -1,
                ..Default::default()
            },
        )
    }

    fn run_fixture(
        mission: MissionType,
        attacker_present: bool,
        health: i32,
        fraidycat: bool,
        human_control: Option<bool>,
        team: bool,
        nav: bool,
        fixture: ScatterFixture,
    ) -> Outcome {
        let ini = IniFile::from_str(&format!(
            "[General]\nFixture=1\n[InfantryTypes]\n0=E1\n\
             [VehicleTypes]\n0=ATTACKER\n\
             [AircraftTypes]\n\
             [BuildingTypes]\n\
             [Warheads]\n0=WH\n\
             [IQ]\nScatter=99\n\
             [CombatDamage]\nPlayerScatter=no\nMaxDamage=10000\n\
             [Guard]\nScatter=yes\n[Enter]\nScatter=yes\n\
             [Attack]\nScatter=no\n\
             [E1]\nStrength=125\nArmor=none\nSpeed=4\nFraidycat={fraidycat}\n\
             Locomotor={{4A582744-9839-11d1-B709-00A024DDAFD1}}\n\
             MovementZone=Infantry\nSpeedType=Foot\n\
             [ATTACKER]\nStrength=100\nArmor=none\nOpenTopped=yes\n\
             [WH]\nCellSpread=0\nPercentAtMax=1\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        ));
        let mut rules = RuleSet::from_ini(&ini).expect("damage-scatter fixture");
        rules.general.blockage_path_delay_ticks = 22;
        let mut interner = test_interner();
        let attacker_house = interner.intern("AttackerHouse");
        let victim_house = interner.intern("VictimHouse");
        let attacker_type = interner.intern("ATTACKER");
        let victim_type = interner.intern("E1");
        let warhead_ref = interner.intern("WH");

        let mut entities = EntityStore::new();
        let mut attacker = GameEntity::test_default(1, "ATTACKER", "AttackerHouse", 3, 5);
        attacker.set_owner_for_test(attacker_house);
        attacker.set_type_ref_for_test(attacker_type);
        entities.insert(attacker);

        let mut victim = GameEntity::test_default(2, "E1", "VictimHouse", 5, 5);
        victim.set_owner_for_test(victim_house);
        victim.set_type_ref_for_test(victim_type);
        victim.set_category_for_test(EntityCategory::Infantry);
        victim.mission_leaf = crate::sim::mission::leaf::MissionLeafState::for_entity_category(
            EntityCategory::Infantry,
        );
        victim
            .mission_leaf
            .set_infantry_doing_verified(fixture.doing)
            .unwrap();
        victim.animation = fixture.animation.map(crate::sim::animation::Animation::new);
        victim.health.set_for_test(health);
        victim.set_sub_cell(Some(2));
        victim.set_on_bridge(
            fixture
                .entry_case
                .as_ref()
                .and_then(|case| case["on_bridge"].as_bool())
                .unwrap_or(false),
        );
        victim.infantry = Some(crate::sim::infantry::InfantryRuntime::new());
        if nav {
            victim
                .navigation
                .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::cell(8, 8)));
        }
        victim.locomotor = Some(
            crate::sim::movement::locomotor::LocomotorState::from_object_type(
                rules.object("E1").expect("E1 type"),
                0,
            ),
        );
        if let Some(head) = fixture.head {
            victim.locomotor.as_mut().unwrap().set_step_head(Some(head));
        }
        victim.mission.apply_test_fixture(MissionTestFixture {
            current: MissionId::from_known(mission),
            suspended: MissionId::NONE,
            queued: MissionId::NONE,
            movement_bypass_latch: 0,
            handler_state: 0,
            mission_start_frame: 0,
            ai_counter: 0,
            dispatch_timer: MissionDispatchTimer::at_frame(0),
        });
        if let Some(case) = fixture
            .entry_case
            .as_ref()
            .filter(|c| c["live_setter"] == true)
        {
            use crate::sim::components::{DriveCoord, FootPathQueue};
            use crate::sim::timer::CdTimer;
            victim.body_facing.snap(0x4000, 0);
            victim
                .infantry
                .as_mut()
                .unwrap()
                .set_cell_entry_blocked_for_test(true);
            victim
                .navigation
                .set_nav_com_aux_for_test(Some(crate::sim::components::NavTargetRef::cell(1, 1)));
            victim
                .navigation
                .set_path_replay_for_test(FootPathQueue::for_test(
                    vec![2, 3, 4, 5],
                    0,
                    Some((9, 8)),
                ));
            let path = victim.navigation.path_runtime_mut();
            path.set_movement_timer_for_test(CdTimer::started(50, 5));
            path.set_blocked_timer_for_test(CdTimer::started(40, 6));
            path.set_path_blocked_for_test(true);
            path.set_retries_left_for_test(7);
            let loco = victim.locomotor.as_mut().unwrap();
            loco.set_powered_for_test(case["power_off"] != true);
            if let Some(head) = case["head"].as_array() {
                loco.set_step_head(Some(DriveCoord {
                    x: head[0].as_i64().unwrap() as i32 - 1280,
                    y: head[1].as_i64().unwrap() as i32 - 1280,
                    z: head[2].as_i64().unwrap() as i32,
                }));
            }
            if case["moving"] == true {
                loco.set_walk_destination(Some(DriveCoord {
                    x: 6528,
                    y: 1408,
                    z: 0,
                }));
            }
            victim
                .lift
                .set_swap_active_for_test(case["swap_active"] == true);
            if case["bunker"] == true {
                victim.bunker.set_bunker_link_for_test(
                    crate::sim::docking::bunker_link::BunkerLink::Installed(1),
                );
            }
            // BeingWarpedOut (`+0x270`) through a Temporal chain's
            // head, WarpingIn (`+0x271`) through the teleport's warp-in.
            if case["warp_out"] == true {
                victim.set_temporal_for_test(
                    crate::sim::temporal::TemporalState::warped_by_for_test(99),
                );
            }
            if case["warp_in"] == true {
                use crate::sim::movement::teleport_movement::{TeleportPhase, TeleportState};
                victim.install_teleport_state_for_test(Some(TeleportState::for_test(
                    TeleportPhase::ChronoDelay,
                    8,
                    8,
                    3,
                )));
            }
            if case["open_transport"] == true {
                victim.set_passenger_role_for_test(
                    crate::sim::passenger::PassengerRole::inside_for_test(1, true),
                );
            }
        }
        entities.insert(victim);

        let mut occupancy = OccupancyGrid::new();
        occupancy.add(
            5,
            5,
            2,
            MovementLayer::Ground,
            Some(2),
            CellListInsertion::PrependNonBuilding,
        );
        let cells = (0..10)
            .flat_map(|ry| {
                (0..10).map(move |rx| {
                    let mut cell = test_terrain_cell(rx, ry);
                    cell.speed_costs.foot = Some(crate::util::native_x87::NativeF32Bits::ONE);
                    cell
                })
            })
            .collect();
        let mut terrain = ResolvedTerrainGrid::from_cells(10, 10, cells);
        if fixture.first_bridge {
            terrain
                .cell_mut_for_test(6, 4)
                .unwrap()
                .bridge_facts
                .raw_flags = 0x100;
        }
        if fixture.all_bridges {
            for (dx, dy) in crate::util::direction::DIRECTION_DELTAS {
                terrain
                    .cell_mut_for_test((5 + dx) as u16, (5 + dy) as u16)
                    .unwrap()
                    .bridge_facts
                    .raw_flags = 0x100;
            }
        }
        let mut raw = crate::sim::occupancy::RawCellOccupationGrid::new();
        if let Some(case) = fixture.entry_case.as_ref() {
            // Translate the native witness from (10,10) to this damage
            // receiver fixture's (5,5); source heading and neighbours agree.
            let xy = |v: &serde_json::Value| {
                (
                    (v[0].as_u64().unwrap() - 5) as u16,
                    (v[1].as_u64().unwrap() - 5) as u16,
                )
            };
            for cell in case["cells"].as_array().into_iter().flatten() {
                let (x, y) = xy(cell);
                let out = terrain.cell_mut_for_test(x, y).unwrap();
                out.level = cell[2].as_i64().unwrap() as u8;
                out.bridge_facts.raw_flags = cell[3].as_u64().unwrap() as u32;
            }
            for cell in case["slopes"].as_array().into_iter().flatten() {
                let (x, y) = xy(cell);
                terrain.cell_mut_for_test(x, y).unwrap().slope_type =
                    cell[2].as_u64().unwrap() as u8;
            }
            for cell in case["blocked_terrain"].as_array().into_iter().flatten() {
                let (x, y) = xy(cell);
                terrain.cell_mut_for_test(x, y).unwrap().speed_costs.foot =
                    Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO);
            }
            for cell in case["raw"].as_array().into_iter().flatten() {
                let (x, y) = xy(cell);
                raw.mark_ground(x, y, cell[2].as_u64().unwrap() as u8);
                raw.mark_deck(x, y, cell[3].as_u64().unwrap() as u8);
            }
        }
        let mut event = EntityDamageEvent::area(
            2,
            10,
            0,
            if attacker_present {
                1
            } else {
                crate::sim::combat::RAD_NO_ATTACKER
            },
            attacker_present.then_some(attacker_house),
            warhead_ref,
        );
        if fixture
            .entry_case
            .as_ref()
            .is_some_and(|c| c["warp_out"] == true || c["bunker"] == true)
        {
            // Ordinary damage is immune before Scatter in these states.
            // Explicit ignore-defenses input reaches the same production
            // receiver continuation so the native setter refusal is tested.
            event.receiver_flags.ignore_defenses = true;
        }
        let mut world = crate::sim::world::Simulation::new();
        crate::sim::team_script_vm::attach(&mut world);
        world.substrate.entities = entities;
        world.substrate.occupancy = occupancy;
        world.substrate.raw_cell_occupation = raw;
        world.interner = interner;
        world.map.resolved_terrain = Some(terrain);
        world.set_playfield_bounds_for_test(Some(
            crate::sim::cell_rect::PlayfieldBounds::from_normalized_local_size(
                16, -16, -16, 64, 64,
            ),
        ));
        if fixture.outside {
            world.set_playfield_bounds_for_test(Some(
                crate::sim::cell_rect::PlayfieldBounds::from_normalized_local_size(16, 0, 0, 1, 1),
            ));
        }
        world.session.set_binary_frame_for_test(100);
        world.main_rng = SimRng::new(7);
        world.scenario_rng = SimRng::new(1);
        // Some(false) models campaign PlayerControl without IsHuman.
        world.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(false),
        );
        let mut house = HouseState::new(victim_house, 0, None, human_control == Some(true), 0, 10);
        house.set_player_control_for_test(human_control.is_some());
        world.houses.register(house);
        if team {
            let script = world.interner.intern("ScatterFixture");
            world
                .team_script_vm
                .vm_mut()
                .create_team(victim_house, script, vec![2], 0);
        }
        let before_rng = world.scenario_rng.state();
        let mut receiver = crate::sim::combat::world_receiver::ReceiverRun::default();
        crate::sim::combat::world_receiver::commit_entities(
            &mut world,
            &mut receiver,
            std::slice::from_ref(&event),
            None,
            &rules,
            None,
            &mut Vec::new(),
        );
        let victim = world
            .substrate
            .entities
            .get(2)
            .expect("victim remains represented");
        Outcome {
            health: victim.health.current(),
            fear: victim
                .infantry
                .as_ref()
                .expect("Infantry runtime")
                .fear_level(),
            destination: victim
                .locomotor
                .as_ref()
                .and_then(|l| l.walk_destination_cell()),
            queued_mission: victim.mission.queued(),
            rng_changed: world.scenario_rng.state() != before_rng,
            rng_indices: {
                let state = world.scenario_rng.logical_state();
                serde_json::json!([state.index_a, state.index_b])
            },
            setter: {
                let loco = victim.locomotor.as_ref().unwrap();
                let path = victim.navigation.path_runtime();
                let coord = |value: Option<crate::sim::components::DriveCoord>| {
                    value.map_or([0, 0, 0], |v| [v.x + 1280, v.y + 1280, v.z])
                };
                let nav = victim.navigation.nav_com().and_then(|target| match target {
                    crate::sim::components::NavTargetRef::Cell { rx, ry } => Some([rx + 5, ry + 5]),
                    _ => None,
                });
                serde_json::json!({
                    "nav": nav, "aux": if victim.navigation.nav_com_aux().is_none() { 0 } else { 123 },
                    "destination": coord(loco.walk_destination()), "head": coord(loco.step_head()),
                    "queue": victim.navigation.path_replay().directions().iter().map(|&v| if v == 255 { -1 } else { i32::from(v) }).collect::<Vec<_>>(),
                    "reference": victim.navigation.path_replay().reference_cell(),
                    "queued_mission": victim.mission.queued().raw(),
                    "facing": u32::from(victim.body_facing.destination()) * 65537,
                    "moving": u8::from(loco.walk_is_moving().unwrap()), "powered": u8::from(loco.is_powered()),
                    "blocked": u8::from(path.path_blocked()),
                    "movement_timer": [path.movement_timer().start_frame(), path.movement_timer().duration()],
                    "blocked_timer": [path.blocked_timer().start_frame(), path.blocked_timer().duration()],
                    "retries": path.retries_left(),
                    "entry_blocked": u8::from(victim.infantry.as_ref().unwrap().cell_entry_blocked()),
                })
            },
        }
    }

    // A human's Fraidycat in a Team: TechnoClass::ReceiveDamage's own
    // scatter tail refuses him (no PlayerScatter= or SCATTER,
    // `0x00702C8A..0x00702CBC`) and the Team report returns at once for an
    // unarmed head, so the source Scatter these witnesses execute is the
    // receiver's only one. The Team admits it (`0x0051D200`); a computer's
    // man would take the tail's null Scatter first.
    let run_scene = |fixture| {
        run_fixture(
            MissionType::Guard,
            true,
            125,
            true,
            Some(true),
            true,
            false,
            fixture,
        )
    };
    let fixture = || ScatterFixture {
        doing: -1,
        ..Default::default()
    };
    // These witnesses execute original Scatter51D0D0 and Infantry51BF90
    // together. Exercise the production damage receiver, including HP,
    // queue/destination writes and fear, with the same entry prestates.
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/infantry_scatter_entry.json",
    ))
    .unwrap();
    assert_eq!(corpus.as_array().unwrap().len(), 14);
    for row in corpus.as_array().unwrap() {
        let output = run_scene(ScatterFixture {
            entry_case: Some(row["input"].clone()),
            ..fixture()
        });
        let expected = row["destination"].as_array().map(|xy| {
            (
                (xy[0].as_u64().unwrap() - 5) as u16,
                (xy[1].as_u64().unwrap() - 5) as u16,
            )
        });
        assert_eq!(output.destination, expected, "{}", row["input"]);
        assert_eq!(
            output.rng_indices, row["random_indices"],
            "{}",
            row["input"]
        );
        assert_eq!(output.health, 115);
        assert_eq!(output.fear, 300);
        assert_eq!(
            output.queued_mission,
            expected.map_or(MissionId::NONE, |_| {
                MissionId::from_known(MissionType::Move)
            })
        );
    }
    let destinations: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/infantry_scatter_destination.json",
    ))
    .unwrap();
    assert_eq!(destinations.as_array().unwrap().len(), 18);
    for row in destinations.as_array().unwrap() {
        let mission = if row["input"]["mission"] == 7 {
            MissionType::Enter
        } else {
            MissionType::Guard
        };
        let output = run_fixture(
            mission,
            true,
            125,
            true,
            Some(true),
            true,
            false,
            ScatterFixture {
                entry_case: Some(row["input"].clone()),
                ..fixture()
            },
        );
        assert_eq!(output.setter, row["setter"], "{}", row["input"]);
        assert_eq!(
            output.rng_indices, row["random_indices"],
            "{}",
            row["input"]
        );
        assert_eq!((output.health, output.fear), (115, 300));
    }
    let displayed_death = run_scene(ScatterFixture {
        animation: Some(crate::sim::animation::SequenceKind::Die1),
        ..fixture()
    });
    assert_eq!(
        displayed_death.destination,
        Some((6, 4)),
        "display does not own Doing"
    );
    let refused_doing = run_scene(ScatterFixture {
        doing: 7,
        animation: Some(crate::sim::animation::SequenceKind::Stand),
        ..fixture()
    });
    assert_eq!(refused_doing.destination, None);
    assert!(!refused_doing.rng_changed);
    let later_preferred = run_scene(ScatterFixture {
        first_bridge: true,
        ..fixture()
    });
    assert_eq!(later_preferred.destination, Some((6, 5)));
    let fallback = run_scene(ScatterFixture {
        all_bridges: true,
        ..fixture()
    });
    assert_eq!(fallback.destination, Some((6, 4)));
    let from_head = run_scene(ScatterFixture {
        head: Some(crate::sim::components::DriveCoord {
            x: 7 * 256 + 128,
            y: 7 * 256 + 128,
            z: 0,
        }),
        ..fixture()
    });
    assert_eq!(
        from_head.destination,
        Some((8, 6)),
        "scan follows Foot head; heading follows physical source"
    );
    let outside = run_scene(ScatterFixture {
        outside: true,
        ..fixture()
    });
    assert_eq!(outside.destination, None);
    assert!(
        outside.rng_changed,
        "selection failure keeps the preceding native draw"
    );

    // Seed 1 yields RandomRanged(0,4)==1. With the attacker due west,
    // native base direction is E (2), so start=NE (1) and the first open
    // cell is (6,4). The Move/NavCom write is already visible when fear is
    // subsequently latched to 300 for Fraidycat (native518C7B).
    let guard = run(MissionType::Guard, true, 125, true, Some(true), true, false);
    assert_eq!(guard.health, 115);
    assert_eq!(guard.destination, Some((6, 4)));
    assert_eq!(
        guard.queued_mission,
        MissionId::from_known(MissionType::Move)
    );
    assert_eq!(guard.fear, 300);
    assert!(guard.rng_changed);

    // A human's man hit without a source takes neither Scatter; the
    // computer's tail Scatter is the production receiver test's.
    let null_attacker = run(
        MissionType::Guard,
        false,
        125,
        true,
        Some(true),
        false,
        false,
    );
    assert_eq!(null_attacker.destination, None);
    assert!(!null_attacker.rng_changed);

    let fatal = run(MissionType::Guard, true, 10, true, None, false, false);
    assert_eq!(fatal.health, 0);
    assert_eq!(fatal.destination, None);

    let attack_mission = run(MissionType::Attack, true, 125, true, None, false, false);
    assert_eq!(attack_mission.destination, None);
    assert!(!attack_mission.rng_changed);

    // Unforced damage must not make an ordinary combat infantryman flee,
    // even if an AI owns it or its human owner has a Team and NavCom.
    for control in [None, Some(true), Some(false)] {
        let soldier = run(MissionType::Guard, true, 125, false, control, true, true);
        assert_eq!(soldier.health, 115);
        assert_eq!(soldier.destination, None);
        assert!(!soldier.rng_changed, "{soldier:?}");
    }
    for control in [Some(true), Some(false)] {
        let moving_civilian = run(MissionType::Guard, true, 125, true, control, false, true);
        assert_eq!(moving_civilian.destination, None);
        assert!(
            !moving_civilian.rng_changed,
            "NavCom cannot substitute for Team"
        );
        let team_civilian = run(MissionType::Guard, true, 125, true, control, true, false);
        assert_eq!(team_civilian.destination, Some((6, 4)));
        assert!(team_civilian.rng_changed);
    }
}

fn bridge_layer_test_fixture() -> (
    EntityStore,
    OccupancyGrid,
    ResolvedTerrainGrid,
    RuleSet,
    WarheadType,
    StringInterner,
) {
    let ini = IniFile::from_str(
        "\
[VehicleTypes]\n0=MTNK\n\n\
[InfantryTypes]\n\n\
[AircraftTypes]\n\n\
[BuildingTypes]\n\n\
[Warheads]\n0=BridgeSplash\n\n\
[MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\n\n\
[BridgeSplash]\nCellSpread=1\nPercentAtMax=1\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,0%,0%\n",
    );
    let rules = RuleSet::from_ini(&ini).expect("rules parse");
    let warhead =
        WarheadType::from_ini_section("BridgeSplash", ini.section("BridgeSplash").unwrap());

    let ground = GameEntity::test_default(1, "MTNK", "Soviet", 5, 5);
    let mut bridge = GameEntity::test_default(2, "MTNK", "Soviet", 5, 5);
    bridge.set_on_bridge(true);
    bridge.position.set_z_for_test(4);

    let mut entities = EntityStore::new();
    entities.insert(ground);
    entities.insert(bridge);

    let mut occupancy = OccupancyGrid::new();
    prepend_ground(&mut occupancy, 5, 5, 1);
    occupancy.add(
        5,
        5,
        2,
        MovementLayer::Bridge,
        None,
        CellListInsertion::PrependNonBuilding,
    );

    let mut cells = Vec::new();
    for ry in 0..10 {
        for rx in 0..10 {
            cells.push(test_terrain_cell(rx, ry));
        }
    }
    let idx = 5 * 10 + 5;
    cells[idx].bridge_facts = BridgeCellFacts {
        raw_flags: BRIDGE_FLAG_STRUCTURAL,
        ..BridgeCellFacts::default()
    };
    cells[idx].has_bridge_deck = true;
    cells[idx].bridge_walkable = true;
    cells[idx].bridge_deck_level = 4;
    let terrain = ResolvedTerrainGrid::from_cells(10, 10, cells);

    test_intern("Americans");
    let interner = test_interner();

    (entities, occupancy, terrain, rules, warhead, interner)
}

fn test_terrain_cell(rx: u16, ry: u16) -> ResolvedTerrainCell {
    ResolvedTerrainCell {
        ..crate::map::resolved_terrain::test_flat_cell(rx, ry)
    }
}
