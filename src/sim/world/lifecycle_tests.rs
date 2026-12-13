//! Focused regression tests for ordered lifecycle authority.

use std::collections::BTreeMap;

use crate::map::bridge_facts::{
    BRIDGE_FLAG_ANCHOR_SELF, BRIDGE_FLAG_STRUCTURAL, BridgeCellFacts, BridgeStampFamily,
};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::rule_policy::RulePolicy;
use crate::rules::terrain_rules::SpeedCostProfile;
use crate::sim::anim_class::{AnimObject, AnimRuntime, AnimWorldCoord};
use crate::sim::combat::{Health, TargetKind};
use crate::sim::components::NavTargetRef;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};
use crate::sim::movement::locomotor::{AirMovePhase, LocomotorState, MovementLayer};
use crate::sim::particles::ParticleSystem;
use crate::sim::passenger::{PassengerCargo, PassengerRole};
use crate::sim::projectile::{
    ProjectileCollisionPolicy, ProjectileCoord, ProjectileGuidance, ProjectilePayload,
    ProjectileSpawn, ProjectileTarget, ProjectileTrajectory, ProjectileVelocity,
    ProjectileVisualState, TargetExpiryPolicy, cell_target_coord,
};
#[cfg(test)]
use crate::sim::snapshot::GameSnapshot;
use crate::sim::snapshot_restore::SnapshotRestoreError;
use crate::sim::terrain_object::{TerrainObjectLifecycle, TerrainObjectState};
use crate::sim::wave::{Wave, WaveRecordedCell};
use crate::util::fixed_math::SimFixed;
use crate::util::native_x87::NativeF64Bits;
use crate::util::save_codec;
use glam::IVec3;

use super::techno_ai::ObjectAiCtx;
use super::{ConcealOutcome, DeferredDeleteQueue, DeferredDeleteTicket, FrameEffects, TickLane};
use super::{
    LifecycleTestEvent, PlacementEvidence, RevealFailure, RevealOutcome, RevealPosition,
    RevealRequest, Simulation,
};
use super::{UninitContext, bridge_orchestrator, display_layers, lifecycle};
use crate::sim::world::lifecycle::lose_projectile_targets;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_object_admission::admit_projectile;

#[cfg(all(test, tests_sim_world_c_o))]
mod authority_order_tests;
#[cfg(all(test, tests_sim_world_c_o))]
mod base_reservation_tests;
#[cfg(all(test, tests_sim_world_c_o))]
mod detach_and_ownership_tests;
#[cfg(all(test, tests_sim_world_c_o))]
mod display_and_layers_tests;
#[cfg(all(test, tests_sim_world_c_o))]
mod pointer_expiry_tests;
#[cfg(all(test, tests_sim_world_c_o))]
mod projectile_logic_tests;
#[cfg(all(test, tests_sim_world_c_o))]
mod raw_occupation_tests;
#[cfg(all(test, tests_sim_world_c_o))]
mod reveal_placement_tests;
#[cfg(all(test, tests_sim_world_c_o))]
mod score_stats_tests;
#[cfg(all(test, tests_sim_world_c_o))]
mod teardown_tests;
#[cfg(all(test, tests_sim_world_c_o))]
mod wave_tests;

pub(super) fn insert_entity(sim: &mut Simulation, stable_id: u64, category: EntityCategory) {
    let owner = sim.interner.intern("Americans");
    let type_ref = sim.interner.intern("TEST");
    let (mut entity, entity_hot) = GameEntity::new_at_frame_zero_for_test(
        stable_id,
        2,
        3,
        0,
        0,
        owner,
        Health::new(100),
        type_ref,
        category,
        0,
        5,
        category != EntityCategory::Infantry,
    );
    entity.set_category_for_test(category);
    sim.substrate
        .entities
        .insert_with_hot_for_test(entity, entity_hot);
}

/// An Infantry fixture on the Walk locomotor, whose Limbo hook clears his
/// sub-cell.
pub(super) fn insert_walker(sim: &mut Simulation, stable_id: u64) {
    insert_entity(sim, stable_id, EntityCategory::Infantry);
    sim.substrate.entities.get_mut(stable_id).unwrap().locomotor =
        Some(LocomotorState::for_test_kind(LocomotorKind::Walk));
}

fn insert_reservation_building(
    sim: &mut Simulation,
    stable_id: u64,
    owner_name: &str,
    rx: u16,
    ry: u16,
    foundation: &crate::rules::foundation::Foundation,
    spacing: i32,
) -> crate::sim::intern::InternedId {
    let owner = sim.interner.intern(owner_name);
    sim.houses.get_or_register_for_test(owner, || {
        HouseState::new(
            owner,
            0,
            None,
            owner_name.eq_ignore_ascii_case("Americans"),
            0,
            10,
        )
    });
    let type_ref = sim.interner.intern(&format!("BUILDING{stable_id}"));
    let (mut entity, entity_hot) = GameEntity::new_at_frame_zero_for_test(
        stable_id,
        rx,
        ry,
        0,
        0,
        owner,
        Health::new(100),
        type_ref,
        EntityCategory::Structure,
        0,
        5,
        false,
    );
    entity
        .seldom
        .type_facts
        .set_foundation_for_test(foundation.clone());
    entity
        .seldom
        .type_facts
        .set_base_reservation_spacing_for_test(Some(spacing));
    sim.substrate
        .entities
        .insert_with_hot_for_test(entity, entity_hot);
    owner
}

fn request(rx: u16, ry: u16, placement: PlacementEvidence) -> RevealRequest {
    RevealRequest {
        position: RevealPosition::new(
            rx,
            ry,
            2,
            None,
            SimFixed::from_num(128),
            SimFixed::from_num(64),
        ),
        placement,
        logic_eligible: true,
    }
}

fn receiver_authority_rules() -> crate::rules::ruleset::RuleSet {
    crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[VehicleTypes]\n0=TEST\n[InfantryTypes]\n0=TEST\n[BuildingTypes]\n0=BUILDING41\n\
         [TEST]\nStrength=100\nArmor=light\n\
         [BUILDING41]\nStrength=100\nArmor=concrete\n\
         [Warheads]\n0=KILLWH\n[KILLWH]\nCellSpread=0\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("receiver world-authority rules")
}

fn commit_receiver_authority_lethal_hit(sim: &mut Simulation, target_id: u64) {
    let rules = receiver_authority_rules();
    let warhead = sim.interner.intern("KILLWH");
    let hit = crate::sim::combat::EntityDamageEvent::direct_receiver(
        target_id,
        100,
        0,
        crate::sim::combat::RAD_NO_ATTACKER,
        None,
        warhead,
        crate::sim::combat::ReceiverCallFlags {
            ignore_defenses: true,
            arg6: false,
        },
    );
    sim.commit_noncombat_aoe_hits(
        &rules,
        None,
        &[hit],
        &mut crate::sim::world::FrameEffects::default(),
    );
}

fn common_raw_request(rx: u16, ry: u16, z: u8, sub_x: i32, sub_y: i32) -> RevealRequest {
    RevealRequest {
        position: RevealPosition::new(
            rx,
            ry,
            z,
            None,
            SimFixed::from_num(sub_x),
            SimFixed::from_num(sub_y),
        ),
        placement: PlacementEvidence::MarkSucceeded,
        logic_eligible: true,
    }
}

/// A retail Clear cell at `level`, optionally under a structural bridge deck.
pub fn common_raw_terrain_cell(
    rx: u16,
    ry: u16,
    level: u8,
    has_bridge_deck: bool,
) -> ResolvedTerrainCell {
    let bridge_facts = if has_bridge_deck {
        BridgeCellFacts {
            raw_flags: BRIDGE_FLAG_ANCHOR_SELF | BRIDGE_FLAG_STRUCTURAL,
            family: BridgeStampFamily::Nesw,
            direction: Some(0),
            ..BridgeCellFacts::default()
        }
    } else {
        BridgeCellFacts::default()
    };
    ResolvedTerrainCell {
        level,
        template_height: level,
        has_bridge_deck,
        bridge_walkable: has_bridge_deck,
        bridge_deck_level: if has_bridge_deck {
            level.saturating_add(4)
        } else {
            level
        },
        bridge_facts,
        ..crate::map::resolved_terrain::test_retail_clear_cell(rx, ry)
    }
}

pub fn install_common_raw_terrain(
    sim: &mut Simulation,
    width: u16,
    height: u16,
    level: u8,
    bridge_cell: Option<(u16, u16)>,
) {
    let cells = (0..height)
        .flat_map(|ry| {
            (0..width).map(move |rx| {
                common_raw_terrain_cell(rx, ry, level, bridge_cell == Some((rx, ry)))
            })
        })
        .collect();
    let mut terrain = ResolvedTerrainGrid::from_cells(width, height, cells);
    terrain.set_land_speed_rules_for_test(&crate::map::resolved_terrain::test_retail_clear_rules());
    terrain.bind_shared_cell_dummy(sim.map.shared_cell_dummy.clone());
    sim.map.bridge_state = Some(
        crate::sim::bridge_state::BridgeRuntimeState::from_resolved_terrain(&terrain, true, 1500),
    );
    sim.map.resolved_terrain = Some(terrain);
}

/// A Fly aircraft in limbo holding `target_height`. A Reveal without rules
/// commits no exact Z, so a caller lifts it afterwards through SetHeight.
fn install_fly_aircraft(sim: &mut Simulation, stable_id: u64, target_height: SimFixed) {
    insert_entity(sim, stable_id, EntityCategory::Aircraft);
    let mut locomotor = LocomotorState::for_test_kind(LocomotorKind::Fly);
    locomotor.set_fly_target_height(target_height.to_num::<i32>());
    // Process steps the height of a moving Fly only (`0x004CDA0B`); a null
    // destination keeps Horizontal_Step and the landing drift out of it.
    locomotor.fly_runtime_mut().unwrap().retain_destination(
        crate::sim::components::DriveCoord { x: 0, y: 0, z: 0 },
        None,
        || 0,
    );
    sim.substrate
        .entities
        .get_mut(stable_id)
        .expect("aircraft")
        .locomotor = Some(locomotor);
}

fn insert_anim(sim: &mut Simulation, stable_id: u64, inactive: bool) {
    let type_id = sim.interner.intern("TESTANIM");
    let anim = AnimObject::new_unattached_for_test(
        stable_id,
        stable_id as i32,
        type_id,
        AnimWorldCoord { x: 0, y: 0, z: 0 },
        AnimRuntime {
            current_frame: 0,
            frame_step: 1,
            delay_remaining: 0,
            rate_reload: 1,
            frame_timer: crate::sim::timer::CdTimer::started(0, 1),
            loop_remaining: 0,
            first_ai_guard: false,
            constructor_reverse: false,
            inactive,
            paused: false,
            is_veins: false,
            temporal_paused: false,
        },
    );
    assert!(sim.substrate.anims.insert(anim).is_none());
}

fn insert_particle_system(sim: &mut Simulation, stable_id: u64) {
    sim.substrate.particle_systems.insert({
        let mut system = ParticleSystem::test_fixture(
            stable_id,
            crate::rules::particle_system_type::ParticleSystemTypeId(0),
            IVec3::ZERO,
        );
        system.set_facing_for_test(0);
        system
    });
}

pub(super) fn gsi_05_02_projectile(source_id: u64, fuse_frames: Option<u16>) -> ProjectileSpawn {
    ProjectileSpawn {
        native_unique_id: 0,
        line_trail: None,
        flat: false,
        source_id,
        origin: ProjectileCoord::new(0, 0, 0),
        target: ProjectileTarget::Cell { rx: 16, ry: 0 },
        initial_target_position: ProjectileCoord::new(4096, 0, 0),
        payload: ProjectilePayload::new(
            1,
            crate::sim::intern::InternedId::from_index(0),
            None,
            false,
        ),
        speed_leptons_per_frame: 64,
        velocity: ProjectileVelocity::new(64, 0, 0),
        trajectory: ProjectileTrajectory::Straight,
        guidance: None,
        visual: ProjectileVisualState::new(0, 0, 0),
        arm_frames: 0,
        fuse_frames,
        ranged_fuse: false,
        tracks_target: false,
        target_expiry: TargetExpiryPolicy::Expire,
        collision: ProjectileCollisionPolicy::NONE,
    }
}

/// NPatch (NPExt bug-fix changelog item 99, issue #2951): a dying or docking
/// aircraft's PointerExpired repair loses the missile's target instead of
/// substituting the pad's ground cell — native's low-flying repair flew the
/// shot into the airbase.
fn npatch_a_downed_landing_aircraft_does_not_repair_to_the_pad_with(npatch: bool, fix: bool) {
    let mut rules =
        crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            "[AircraftTypes]\n0=HORV\n[HORV]\nStrength=200\n\n\
         [VehicleTypes]\n0=NAMISL\n[NAMISL]\nStrength=1000\n\n\
         [Warheads]\n0=AP\n[AP]\nVersus=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        ))
        .unwrap();
    rules.set_npatch_for_test(npatch);
    rules.general.fix_original_bugs = fix;
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
    intern_rule_type_ids(&mut sim.interner, &rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    // The firer and its downed landing target.
    insert_entity(&mut sim, 1, crate::map::entities::EntityCategory::Unit);
    insert_entity(&mut sim, 2, crate::map::entities::EntityCategory::Aircraft);
    let aircraft = 2;
    // The downed landing aircraft: dying, docked at its pad.
    let (entity, status) = sim
        .substrate
        .entities
        .get_mut_with_status_for_test(aircraft)
        .unwrap();
    status.death_mut_for_test().set_dying_for_test(true);
    let mut ammo = crate::sim::ammo::TechnoAmmo::new(2);
    ammo.set_dock(Some(999), crate::sim::game_entity::NameNote::fixture());
    entity.install_ammo_for_test(Some(ammo));
    let mut shot = gsi_05_02_projectile(1, None);
    shot.target = ProjectileTarget::Entity(aircraft);
    admit_projectile(
        &mut sim.substrate,
        &mut sim.terrain_objects,
        &mut sim.lifecycle_outputs,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        &mut sim.waves,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        sim.map.smudge_grid.as_ref(),
        sim.session.binary_frame(),
        77,
        shot,
    );
    lose_projectile_targets(
        &sim.substrate.entities,
        &sim.substrate.spotlights,
        &sim.substrate.particle_systems,
        &sim.interner,
        &sim.terrain_objects,
        sim.object_placement_scope.depth(),
        &mut sim.projectiles,
        sim.map.resolved_terrain.as_ref(),
        sim.map.smudge_grid.as_ref(),
        aircraft,
        &rules,
    );
    let bullet = sim.projectiles.get(77).unwrap();
    assert_eq!(
        bullet.target(),
        ProjectileTarget::None,
        "the missile loses its target instead of the pad cell"
    );
}

#[cfg(tests_sim_world_c_o)]
#[test]
fn npatch_a_downed_landing_aircraft_does_not_repair_to_the_pad() {
    npatch_a_downed_landing_aircraft_does_not_repair_to_the_pad_with(true, false);
}

/// Fix Original Gameplay Bugs plays the same fix without NPatch.
#[cfg(tests_sim_world_c_o)]
#[test]
fn fix_original_bugs_a_downed_landing_aircraft_does_not_repair_to_the_pad() {
    npatch_a_downed_landing_aircraft_does_not_repair_to_the_pad_with(false, true);
}

#[cfg(any(test, feature = "test-support"))]
pub fn refinery_dock_world_with_for_test(
    rules: &crate::rules::ruleset::RuleSet,
    ini: &crate::rules::ini_parser::IniFile,
    edit: impl FnOnce(&mut crate::map::resolved_terrain::ResolvedTerrainGrid),
) -> crate::sim::world::Simulation {
    use crate::map::resolved_terrain::ResolvedTerrainGrid;
    use crate::rules::locomotor_type::MovementZone;
    use crate::sim::bridge_state::BridgeRuntimeState;
    use crate::sim::overlay_grid::OverlayGrid;
    use crate::sim::pathfinding::PathGrid;
    use crate::sim::pathfinding::zone_map::ZoneGrid;
    use crate::sim::world::Simulation;
    use crate::sim::world::sim_construction::{intern_rule_type_ids, resolve_type_handles};
    use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
    use std::sync::Arc;

    let mut terrain = ResolvedTerrainGrid::from_cells(
        33,
        33,
        (0..33)
            .flat_map(|y| (0..33).map(move |x| common_raw_terrain_cell(x, y, 0, false)))
            .collect(),
    );
    crate::map::resolved_terrain::install_clear_test_catalog(&mut terrain, 0);
    let terrain_rules = crate::rules::terrain_rules::TerrainRules::from_ini(ini);
    let costs = terrain_rules
        .semantics_for_land_type(0)
        .unwrap()
        .speed_costs;
    for y in 0..33 {
        for x in 0..33 {
            let c = terrain.cell_mut_for_test(x, y).unwrap();
            c.speed_costs = costs;
            c.base_speed_costs = costs;
        }
    }
    edit(&mut terrain);
    let bounds =
        crate::map::playfield::PlayfieldBounds::from_normalized_local_size(12, 0, 0, 32, 32);
    let bridges =
        BridgeRuntimeState::from_resolved_terrain_with_map_size(&terrain, true, 300, (32, 32));
    let path = PathGrid::from_resolved_terrain(&terrain);
    let zones = ZoneGrid::build_with_native_map_context(
        &path,
        &terrain,
        bridges.endpoint_records(),
        Some((32, 32)),
        Some(bounds),
    );
    assert!(zones.hierarchy_for(MovementZone::Normal).is_some());
    let mut sim = Simulation::with_seed(31);
    intern_rule_type_ids(&mut sim.interner, rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, rules);
    sim.playfield_bounds = Some(bounds);
    sim.playfield_size_height = Some(32);
    sim.session.set_map_width_for_test(33);
    sim.session.set_map_height_for_test(33);
    sim.map.overlay_grid = Some(OverlayGrid::new(33, 33));
    sim.map.bridge_state = Some(bridges);
    sim.map.zone_grid = Some(zones.into());
    sim.map.path_grid = Some(Arc::new(path));
    install_resolved_terrain_for_new_map(
        &mut sim.terrain_objects,
        &mut sim.houses,
        &mut sim.movement_pass_cache,
        &mut sim.map.resolved_terrain,
        &mut sim.map.shared_cell_dummy,
        &mut sim.map.real_cell_bridge_flags_0x1180,
        &mut sim.map.dynamic_terrain_cells,
        &mut sim.map.ice_cracks,
        terrain,
    );
    sim
}
