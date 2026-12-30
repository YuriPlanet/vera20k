use crate::sim::terrain_object::{TerrainObjectLifecycle, TerrainObjectState};

use super::*;
use crate::map::entities::EntityCategory;
use crate::map::bridge_facts::{BRIDGE_FLAG_STRUCTURAL, BridgeCellFacts};
use crate::map::houses::HouseAllianceMap;
use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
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
        listener.seldom.suspended_attack_target.set_for_test(saved);
        world.substrate.entities.insert(listener);
        let (_, mut listener_hot) = world
            .substrate
            .entities
            .hot_slot_mut_for_test(20)
            .unwrap();
        listener_hot
            .mission_mut()
            .apply_test_fixture(MissionTestFixture {
                current: MissionId::from_known(MissionType::Attack),
                suspended: MissionId::from_known(MissionType::Guard),
                queued: MissionId::NONE,
                movement_bypass_latch: 0,
                handler_state: 0,
                mission_start_frame: 0,
                ai_counter: 0,
                dispatch_timer: MissionDispatchTimer::at_frame(0),
            });
        listener_hot
            .attack_target_mut()
            .set_for_test(Some(TargetKind::Cell(8, 8)));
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
        let listener_mission = world.substrate.entities.mission(20).unwrap();
        assert_eq!(
            world.substrate.entities.attack_target_of(20),
            admitted.then_some(saved.unwrap()),
            "{label}"
        );
        assert_eq!(
            listener_mission.current(),
            MissionId::from_known(MissionType::Guard),
            "{label}"
        );
        assert_eq!(listener_mission.suspended(), MissionId::NONE, "{label}");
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
                entities.health(1).unwrap().current(),
                entities.health(2).unwrap().current(),
                entities.health(3).unwrap().current(),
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
        source.position.set_sub_x_for_test(SimFixed::from_num(128));
        source.position.set_sub_y_for_test(SimFixed::from_num(128));
        source.position.set_z_for_test(4);
        source.position.set_exact_z_leptons_for_test(Some(4 * 256));
        entities.insert(source);
        entities
            .status_mut_for_test(1)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_cell_marked_for_test(true);
        let bucket = crate::sim::occupancy::air_spatial_bucket_index(5, 5, 10, 10);
        entities.set_air_membership(1, Some(bucket), 1);

        let mut terrain = crate::map::resolved_terrain::test_grid(10, 10, test_terrain_cell);
        let occupancy = OccupancyGrid::new();
        let center = crate::sim::cell_rect::get_cellclass_fallback(Some(&terrain), 5, 5);
        assert_eq!(
            entities
                .airborne_in_query_order(&center, 0, (10, 10), false)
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
    bridge.position.set_z_for_test(4);

    let mut entities = EntityStore::new();
    entities.insert(ground);
    entities.insert(bridge);
    entities
        .status_mut_for_test(2)
        .unwrap()
        .set_on_bridge_for_test(true);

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

/// Phobos `DamageArea_DamageItemsFix1/2` (0x4896BF, 0x4899B3) replace the
/// original's one list per blast with the ground list and then the bridge
/// list of every cell. The radius still decides who is close enough.
#[test]
fn phobos_blasts_reach_both_sides_of_a_bridge() {
    let (mut entities, occupancy, mut terrain, mut rules, mut warhead, mut interner) =
        bridge_layer_test_fixture();
    let deck = crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS;
    for (phobos, spread, impact_z, expected) in [
        (false, 3.0, 0, vec![1]),
        (false, 3.0, deck, vec![2]),
        (true, 3.0, 0, vec![1, 2]),
        (true, 3.0, deck, vec![1, 2]),
        (true, 1.0, 0, vec![1]),
        (true, 1.0, deck, vec![2]),
    ] {
        rules.set_phobos_for_test(phobos);
        warhead.cell_spread_f64 = spread;
        let result = apply_aoe_damage(
            &mut entities,
            5,
            5,
            100,
            &warhead,
            &rules,
            &mut interner,
            "Americans",
            native_lists(&occupancy, &mut terrain, Some(impact_z)),
        );
        assert_eq!(
            hit_ids(&result.hits),
            expected,
            "phobos={phobos} spread={spread} z={impact_z}"
        );
    }
}

/// Phobos `MapClass_DamageArea_LowAirFix` (0x489710): a unit the aircraft
/// tracker holds is not taken from a cell's list by a blast that has already
/// asked the tracker (0x4893C3), found there or not. One on the ground is, and
/// so is a tracked one when the blast is on the ground and asks no tracker.
#[test]
fn phobos_takes_a_low_flyer_from_one_list_only() {
    let (_, _, mut terrain, mut rules, warhead, mut interner) = bridge_layer_test_fixture();
    // Unit 1 is tracked and 2 stands on the ground, both in the cell's list.
    // `queried` puts 1 into the tracker's bucket as well.
    for (phobos, impact_z, queried, expected) in [
        (false, 100, true, vec![1, 1, 2]),
        (true, 100, true, vec![1, 2]),
        (false, 100, false, vec![1, 2]),
        (true, 100, false, vec![2]),
        (false, 0, true, vec![1, 2]),
        (true, 0, true, vec![1, 2]),
    ] {
        rules.set_phobos_for_test(phobos);
        let mut entities = EntityStore::new();
        let mut occupancy = OccupancyGrid::new();
        for id in [2, 1] {
            let mut unit = GameEntity::test_default(id, "MTNK", "Soviet", 5, 5);
            if id == 1 {
                unit = unit.with_air_tracker_cell_for_test((5, 5));
            }
            entities.insert(unit);
            let status = entities.status_mut_for_test(id).unwrap();
            status
                .lifecycle_mut_for_test()
                .set_cell_marked_for_test(true);
            prepend_ground(&mut occupancy, 5, 5, id);
        }
        if queried {
            let bucket = crate::sim::occupancy::air_spatial_bucket_index(5, 5, 10, 10);
            entities.set_air_membership(1, Some(bucket), 1);
        }
        let result = apply_aoe_damage(
            &mut entities,
            5,
            5,
            100,
            &warhead,
            &rules,
            &mut interner,
            "Americans",
            native_lists(&occupancy, &mut terrain, Some(impact_z)),
        );
        assert_eq!(
            hit_ids(&result.hits),
            expected,
            "phobos={phobos} z={impact_z} queried={queried}"
        );
    }
}

fn test_terrain_cell(rx: u16, ry: u16) -> ResolvedTerrainCell {
    ResolvedTerrainCell {
        ..crate::map::resolved_terrain::test_flat_cell(rx, ry)
    }
}

/// Fix Original Gameplay Bugs sweeps the walls a spread cell's wall damage
/// destroyed beyond the cell AreaDamage's own sweep detached
/// (`0x004896B2..0x004896BA`): that cell is never swept a second time, and a
/// cell whose own wall stands (nothing detached) passes every destroyed wall.
#[test]
fn destroyed_walls_beyond_leave_out_the_cell_area_damage_detached() {
    let spread_cell = AoESpreadCell {
        identity: None,
        real_coord: Some((16, 16)),
        requested: (16, 16),
        target: WallPointerTarget::Real(16, 16),
        initial_overlay_present: true,
        center: true,
        wall_destroyed_cells: vec![(16, 16), (17, 16), (16, 17)],
    };
    assert_eq!(
        spread_cell
            .destroyed_walls_beyond(Some((16, 16)))
            .collect::<Vec<_>>(),
        vec![(17, 16), (16, 17)]
    );
    assert_eq!(
        spread_cell.destroyed_walls_beyond(None).collect::<Vec<_>>(),
        vec![(16, 16), (17, 16), (16, 17)]
    );
}

/// `0x00489377..0x004893BA`: the air phase compares the impact Z with the
/// ground at the impact cell's centre, not under the impact point.
#[test]
fn air_phase_floor_is_the_impact_cells_centre_ground() {
    use crate::sim::movement::ground_pose::query_ground_height;

    for ares in [false, true] {
        let _ares = crate::rules::ares_switch::read_ares_way(ares);
        let (rules, _) = cell_inset_fixture();
        assert_eq!(rules.ares(), ares);
        let warhead = rules.warhead("WH").unwrap();
        let mut terrain = crate::map::resolved_terrain::test_grid(10, 10, test_terrain_cell);
        // The four plain ramps: half a level at the centre, near zero or a
        // whole level at the two corners sampled here.
        for slope in [1, 2, 3, 4] {
            terrain.cell_mut_for_test(5, 5).unwrap().slope_type = slope;
            let mut surfaces = Vec::new();
            for sub in [16, 240] {
                let impact = |z_leptons| AoEAirImpact {
                    sub_x: SimFixed::from_num(sub),
                    sub_y: SimFixed::from_num(sub),
                    z_leptons,
                };
                surfaces.push(
                    query_ground_height(
                        &NativeCellQuery::canonical(&terrain),
                        impact(0).world_point(5, 5),
                    )
                    .unwrap(),
                );
                for (z_leptons, above) in [(52, false), (53, true)] {
                    assert_eq!(
                        impact_is_above_ground(&terrain, 5, 5, impact(z_leptons), warhead, &rules),
                        above,
                        "ares={ares} slope={slope} sub={sub} z={z_leptons}"
                    );
                }
            }
            surfaces.sort_unstable();
            assert!(
                surfaces[0] < 52 && surfaces[1] > 53,
                "{slope}: {surfaces:?}"
            );
        }
    }
}

/// The deck-or-ground list choice (`0x0048956D`) keeps the exact impact
/// point, so on a ramp under a bridge the two phases read different floors.
#[test]
fn object_list_floor_under_a_bridge_stays_at_the_exact_impact_point() {
    let _ares = crate::rules::ares_switch::read_ares_way(false);
    let (rules, _) = cell_inset_fixture();
    let warhead = rules.warhead("WH").unwrap();
    let mut terrain = crate::map::resolved_terrain::test_grid(10, 10, test_terrain_cell);
    let cell = terrain.cell_mut_for_test(5, 5).unwrap();
    cell.slope_type = 1;
    cell.bridge_facts.raw_flags = BRIDGE_FLAG_STRUCTURAL;
    let half_deck = crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS / 2;
    let impact = |sub_x, z_leptons| AoEAirImpact {
        sub_x: SimFixed::from_num(sub_x),
        sub_y: CELL_CENTER_LEPTON,
        z_leptons,
    };
    let mut layers = Vec::new();
    for sub_x in [16, 240] {
        layers.push(select_object_damage_layer(
            &terrain,
            5,
            5,
            impact(sub_x, half_deck + 52),
        ));
        let above = |z| impact_is_above_ground(&terrain, 5, 5, impact(sub_x, z), warhead, &rules);
        assert!(!above(52) && above(53));
    }
    layers.sort_unstable_by_key(|layer| *layer == ListLayer::Bridge);
    assert_eq!(layers, [ListLayer::Ground, ListLayer::Bridge]);
}
