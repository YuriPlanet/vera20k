//! Ordered building animation producers. Slot identity and animation runtime
//! belong to building_art and AnimStore; this finalizer owns no frame timer.

#[cfg(all(test, tests_sim_world_a_b))]
use super::Simulation;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ruleset::RuleSet;
use crate::sim::building_art::clear_building_anim_slot;
use crate::sim::building_art::set_building_anim_slot;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::dirty_cells::DirtyCells;
#[cfg(all(test, tests_sim_world_a_b))]
use crate::sim::entity_store::EntityStore;
#[cfg(all(test, tests_sim_world_a_b))]
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::particles::spawn::spawn_particle_system;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::ExpiryListeners;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::gated::LifecycleTestEvents;

/// Drop the test observation packets after their synchronous producers have
/// run. PLACE radio C owns the yard's Production8 animation at43CC4C;
/// replaying it here would allocate another animation, IDs and RNG at the
/// frame tail.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn finalize(
    bale_events: &mut crate::sim::world::gated::BaleEvents,
    bunker_wall_events: &mut crate::sim::world::gated::BunkerWallEvents,
) {
    bale_events.clear();
    bunker_wall_events.clear();
}

fn at_or_below_condition_yellow(current: i32, strength: i32, yellow: f64) -> bool {
    crate::sim::building_art::requested_damage_state(
        crate::sim::combat::Health::new(current),
        strength,
        yellow,
    )
}

/// Mission_Unload's first pass (`0x0073E013..0x0073E08E`): the unload
/// building's PreProductionAnim (slot 7) with the live damaged argument. No
/// stock refinery art defines it, so this plays nothing in retail.
pub(crate) fn start_refinery_unload(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    expiry_listeners: &mut ExpiryListeners,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    building_id: u64,
) {
    let Some((building, core)) = substrate.entities.get_with_core(building_id) else {
        return;
    };
    let Some(object) = interner.object_type(building.type_ref(), rules) else {
        return;
    };
    let damaged = at_or_below_condition_yellow(
        core.health().current(),
        object.strength,
        rules.general.condition_yellow,
    );
    set_building_anim_slot(
        object_placement_scope_depth,
        substrate,
        interner,
        building_upgrade_art_names,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        fog,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        expiry_listeners,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        power_states,
        alpha_shapes,
        building_id,
        7,
        damaged,
        false,
        0,
        rules,
    );
}

/// Unit73E37A: emit smoke on every due gate, then if Special slot10 is null
/// call451750 with the live damaged argument. The empty gate clears it after
/// that call, so its constructor/identity/RNG effects are retained even empty.
pub(crate) fn begin_refinery_unload_gate(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    expiry_listeners: &mut ExpiryListeners,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    building_id: u64,
) {
    let Some((building, core)) = substrate.entities.get_with_core(building_id) else {
        return;
    };
    let Some(object) = interner.object_type(building.type_ref(), rules) else {
        return;
    };
    let damaged = at_or_below_condition_yellow(
        core.health().current(),
        object.strength,
        rules.general.condition_yellow,
    );
    emit_refinery_smoke(
        &mut *substrate,
        &*interner,
        &mut *terrain_objects,
        &mut *native_unique_ids_slot,
        &mut *lifecycle_test_events,
        &mut *projectiles,
        &mut *waves,
        resolved_terrain.as_ref(),
        smudge_grid_slot.as_ref(),
        &mut *alpha_shapes,
        rules,
        building_id,
    );
    if substrate
        .entities
        .get(building_id)
        .is_some_and(|entity| entity.building_art.anim_slots()[10].is_none())
    {
        set_building_anim_slot(
            object_placement_scope_depth,
            substrate,
            interner,
            building_upgrade_art_names,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            rng,
            native_unique_ids_slot,
            fog,
            lifecycle_test_events,
            sounds,
            projectiles,
            waves,
            expiry_listeners,
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            power_states,
            alpha_shapes,
            building_id,
            10,
            damaged,
            false,
            0,
            rules,
        );
    }
}

/// `BuildingClass` `vt+0x468` (`0x00459900`): a particle system of the
/// type's `RefinerySmokeParticleSystem=` at each set `RefinerySmokeOffset`,
/// each living `RefinerySmokeFrames`. Reached from the unload gate and from
/// a slave's deposit (`0x00522E55`).
pub(crate) fn emit_refinery_smoke(
    substrate: &mut ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    terrain: Option<&ResolvedTerrainGrid>,
    smudge_grid: Option<&SmudgeGrid>,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    building_id: u64,
) {
    let Some(building) = substrate.entities.get(building_id) else {
        return;
    };
    let Some(object) = interner.object_type(building.type_ref(), rules) else {
        return;
    };
    let raw = crate::sim::movement::ground_pose::position_world_coord(&building.position);
    let origin = glam::IVec3::new(raw.x, raw.y, raw.z);
    let lifetime = object.refinery_smoke_frames;
    let particle_type = object
        .refinery_smoke_particle_system
        .as_deref()
        .and_then(|name| rules.ps_type_id_by_name(name));
    let offsets = object.refinery_smoke_offsets;
    if let Some(particle_type) = particle_type {
        for coord in refinery_smoke_coords(origin, offsets) {
            if let Some(system) = spawn_particle_system(
                substrate,
                interner,
                terrain_objects,
                native_unique_ids_slot,
                lifecycle_test_events,
                projectiles,
                waves,
                terrain,
                smudge_grid,
                alpha_shapes,
                particle_type,
                coord,
                None,
                Some(building_id),
                glam::IVec3::ZERO,
                None,
                rules,
            ) {
                // Original4599CD calls6301F0 after each constructor.
                substrate
                    .particle_systems
                    .get_mut(system)
                    .unwrap()
                    .override_lifetime(lifetime);
            }
        }
    }
}

/// Original459900's four ordered calls. The global empty-coordinate sentinel
/// is initialized to128,128,0 by43B110, separately from the zero offset.
fn refinery_smoke_coords(
    origin: glam::IVec3,
    offsets: [glam::IVec3; 4],
) -> impl Iterator<Item = glam::IVec3> {
    offsets
        .into_iter()
        .filter(|offset| *offset != glam::IVec3::ZERO && *offset != glam::IVec3::new(128, 128, 0))
        .map(move |offset| {
            glam::IVec3::new(
                origin.x.wrapping_add(offset.x),
                origin.y.wrapping_add(offset.y),
                origin.z.wrapping_add(offset.z),
            )
        })
}

/// Unit73E4DC..73E534 starts Production8 before clearing Special10.
pub(crate) fn end_refinery_unload_empty(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    expiry_listeners: &mut ExpiryListeners,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    building_id: u64,
) {
    let Some((building, core)) = substrate.entities.get_with_core(building_id) else {
        return;
    };
    let Some(object) = interner.object_type(building.type_ref(), rules) else {
        return;
    };
    let damaged = at_or_below_condition_yellow(
        core.health().current(),
        object.strength,
        rules.general.condition_yellow,
    );
    if object.refinery {
        set_building_anim_slot(
            object_placement_scope_depth,
            substrate,
            interner,
            building_upgrade_art_names,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            rng,
            native_unique_ids_slot,
            fog,
            lifecycle_test_events,
            sounds,
            projectiles,
            waves,
            expiry_listeners,
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            power_states,
            alpha_shapes,
            building_id,
            8,
            damaged,
            false,
            0,
            rules,
        );
    }
    clear_building_anim_slot(
        &mut *substrate,
        &mut *terrain_objects,
        &mut *fog,
        &mut *sounds,
        &mut *projectiles,
        &mut *waves,
        &mut *expiry_listeners,
        smudge_grid_slot.as_ref(),
        &mut *alpha_shapes,
        building_id,
        10,
    );
}

/// Building459254..459665 executes these constructor/deletion calls inline.
pub(crate) fn set_bunker_wall_slots(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    expiry_listeners: &mut ExpiryListeners,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    building_id: u64,
    up: bool,
    damaged: bool,
) {
    let slots: &[u8] = if up { &[10, 11] } else { &[12, 13] };
    if !up {
        clear_building_anim_slot(
            &mut *substrate,
            &mut *terrain_objects,
            &mut *fog,
            &mut *sounds,
            &mut *projectiles,
            &mut *waves,
            &mut *expiry_listeners,
            smudge_grid_slot.as_ref(),
            &mut *alpha_shapes,
            building_id,
            10,
        );
        clear_building_anim_slot(
            &mut *substrate,
            &mut *terrain_objects,
            &mut *fog,
            &mut *sounds,
            &mut *projectiles,
            &mut *waves,
            &mut *expiry_listeners,
            smudge_grid_slot.as_ref(),
            &mut *alpha_shapes,
            building_id,
            11,
        );
    }
    for &slot in slots {
        set_building_anim_slot(
            object_placement_scope_depth,
            substrate,
            interner,
            building_upgrade_art_names,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            rng,
            native_unique_ids_slot,
            fog,
            lifecycle_test_events,
            sounds,
            projectiles,
            waves,
            expiry_listeners,
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            power_states,
            alpha_shapes,
            building_id,
            slot,
            damaged,
            false,
            0,
            rules,
        );
    }
}

#[cfg(all(test, tests_sim_world_a_b))]
mod tests {
    use super::*;
    use crate::rules::art_data::ArtRegistry;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::components::BaleDepositEvent;
    use crate::sim::game_entity::GameEntity;
    #[test]
    fn original_210_refinery_smoke_rows_and_140_represented_producer_calls() {
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/refinery_smoke.json",
        ))
        .unwrap();
        let vector = |value: &serde_json::Value| {
            glam::IVec3::new(
                value[0].as_i64().unwrap() as i32,
                value[1].as_i64().unwrap() as i32,
                value[2].as_i64().unwrap() as i32,
            )
        };
        let rows = corpus["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 210);
        let mut represented = 0;
        for row in rows {
            let input = &row["input"];
            let origin = vector(&input["origin"]);
            let offsets = std::array::from_fn(|n| vector(&input["offsets"][n]));
            let expected = row["output"].as_array().unwrap();
            let coords: Vec<_> = if input["has_type"] == true {
                refinery_smoke_coords(origin, offsets).collect()
            } else {
                Vec::new()
            };
            assert_eq!(
                coords,
                expected
                    .iter()
                    .map(|call| vector(&call["coords"]))
                    .collect::<Vec<_>>(),
                "{row}"
            );
            // Position's retained cell/subcell XY cannot represent the final
            // signed-MAX/MIN origin; the same production wrapping kernel above
            // covers those70 rows without claiming an unavailable adapter.
            if !(0..=0x00ff_ffff).contains(&origin.x) || !(0..=0x00ff_ffff).contains(&origin.y) {
                continue;
            }
            let mut text = format!(
                "[BuildingTypes]\n0=GAREFN\n[GAREFN]\nStrength=100\nRefinery=yes\nDockUnload=yes\nRefinerySmokeFrames={}\n",
                input["frames"]
            );
            if input["has_type"] == true {
                text.push_str("RefinerySmokeParticleSystem=Sys\n");
            }
            for (suffix, offset) in ["One", "Two", "Three", "Four"].into_iter().zip(offsets) {
                text.push_str(&format!(
                    "RefinerySmokeOffset{suffix}={},{},{}\n",
                    offset.x, offset.y, offset.z
                ));
            }
            text.push_str("[Particles]\n0=Smk\n[ParticleSystems]\n0=Sys\n[Smk]\nBehavesLike=Smoke\nMaxEC=10\n[Sys]\nBehavesLike=Smoke\nHoldsWhat=Smk\nLifetime=200\n");
            let rules = RuleSet::from_ini(&IniFile::from_str(&text)).unwrap();
            let mut sim = Simulation::new();
            let id = sim.substrate.allocate_stable_id();
            let mut entity = GameEntity::test_default(
                id,
                "GAREFN",
                "A",
                (origin.x >> 8) as u16,
                (origin.y >> 8) as u16,
            );
            entity.set_type_ref_for_test(sim.interner.intern("GAREFN"));
            entity.set_owner_for_test(sim.interner.intern("A"));
            entity
                .position
                .set_sub_x_for_test(crate::util::fixed_math::SimFixed::from_num(origin.x & 255));
            entity
                .position
                .set_sub_y_for_test(crate::util::fixed_math::SimFixed::from_num(origin.y & 255));
            entity.position.set_exact_z_leptons_for_test(Some(origin.z));
            sim.substrate.entities.insert(entity);
            begin_refinery_unload_gate(
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &sim.building_upgrade_art_names,
                &mut sim.terrain_objects,
                &sim.ore_growth_config,
                &mut sim.ore_growth_state,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.fog,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &mut sim.projectiles,
                &mut sim.waves,
                &mut sim.expiry_listeners,
                &mut sim.map.resolved_terrain,
                &sim.map.shared_cell_dummy,
                &mut sim.map.overlay_grid,
                &mut sim.map.smudge_grid,
                &mut sim.dirty_cells,
                &sim.power_states,
                &mut sim.alpha_shapes,
                &rules,
                id,
            );
            let actual: Vec<_> = sim
                .particle_systems()
                .iter()
                .map(|(_, system)| system)
                .collect();
            assert_eq!(actual.len(), expected.len(), "{row}");
            for (system, call) in actual.into_iter().zip(expected) {
                assert_eq!(system.coords(), vector(&call["coords"]), "{row}");
                assert_eq!(system.target_coords(), vector(&call["target"]));
                assert_eq!(system.lifetime(), call["lifetime"].as_i64().unwrap() as i32);
                assert_eq!(system.owner_entity(), Some(id));
                assert_eq!(system.target_ref(), None);
                assert_eq!(system.owner_house(), None);
            }
            represented += 1;
        }
        assert_eq!(represented, 140);
    }
    fn insert_building(
        entities: &mut EntityStore,
        interner: &mut StringInterner,
        id: u64,
        name: &str,
        rx: u16,
        ry: u16,
    ) {
        let mut entity = GameEntity::test_default_of_category(
            id,
            name,
            "Americans",
            rx,
            ry,
            crate::map::entities::EntityCategory::Structure,
        );
        entity.set_type_ref_for_test(interner.intern(name));
        entity.set_owner_for_test(interner.intern("Americans"));
        entities.insert(entity);
        entities.health_mut_for_test(id).unwrap().set_for_test(100);
    }
    fn refinery_sim_with_bale() -> Simulation {
        let mut sim = Simulation::new();
        insert_building(
            &mut sim.substrate.entities,
            &mut sim.interner,
            41,
            "GAREFN",
            7,
            9,
        );
        sim.bale_events.push(BaleDepositEvent {
            building_id: 41,
            tick: 12,
            drained: true,
            empty: false,
        });
        sim
    }
    fn refinery_rules_and_art() -> RuleSet {
        let rules_ini = IniFile::from_str(
            "[BuildingTypes]\n\
             0=GAREFN\n\
             1=GAWALL\n\
             [Particles]\n\
             0=RefSmokeParticle\n\
             [ParticleSystems]\n\
             0=RefSmokeSystem\n\
             [Animations]\n\
             0=GAREFN_B\n\
             [GAREFN]\n\
             Refinery=yes\nDockUnload=yes\n\
             Strength=100\n\
             Image=GAREFN\n\
             RefinerySmokeParticleSystem=RefSmokeSystem\n\
             RefinerySmokeOffsetOne=10,-20,30\n\
             [GAWALL]\n\
             Wall=yes\n\
             [RefSmokeParticle]\n\
             BehavesLike=Smoke\n\
             MaxEC=10\n\
             MaxDC=4\n\
             StartStateAI=0\n\
             EndStateAI=10\n\
             StateAIAdvance=4\n\
             [RefSmokeSystem]\n\
             BehavesLike=Smoke\n\
             HoldsWhat=RefSmokeParticle\n\
             Spawns=yes\n\
             ParticleCap=10\n\
             SpawnFrames=1\n\
             Lifetime=200\n",
        );
        let art_ini = IniFile::from_str(
            "[GAREFN]\n\
             SpecialAnim=GAREFN_B\n\
             [GAREFN_B]\n\
             Start=2\n\
             LoopStart=1\n\
             LoopEnd=5\n\
             Rate=300\n",
        );
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini)
            .expect("refinery animation rules");
        let mut art = ArtRegistry::from_ini(&art_ini);
        art.bind_anim_frame_count_for_test("GAREFN_B", 12);
        rules.install_art_data(art);
        rules
    }
    #[test]
    fn placement_owner_fact_requires_success_and_skips_walls() {
        use crate::sim::command::{Command, CommandEnvelope};

        let rules = refinery_rules_and_art();
        let mut sim = Simulation::new();
        let owner = sim.interner.intern("Americans");
        let refinery = sim.interner.intern("GAREFN");
        let wall = sim.interner.intern("GAWALL");
        let refinery_command = CommandEnvelope::new(
            owner,
            1,
            Command::PlaceReadyBuilding {
                type_id: refinery,
                rx: 4,
                ry: 5,
            },
        );
        let wall_command = CommandEnvelope::new(
            owner,
            2,
            Command::PlaceReadyBuilding {
                type_id: wall,
                rx: 6,
                ry: 5,
            },
        );

        assert_eq!(
            crate::sim::world::command_schedule::successful_non_wall_placement_owner(
                &sim.interner,
                &sim.production,
                &sim.session,
                &sim.houses,
                &refinery_command,
                false,
                &rules
            ),
            None,
            "a rejected placement cannot borrow an unrelated spawn signal"
        );
        assert_eq!(
            crate::sim::world::command_schedule::successful_non_wall_placement_owner(
                &sim.interner,
                &sim.production,
                &sim.session,
                &sim.houses,
                &wall_command,
                true,
                &rules
            ),
            None,
            "wall overlays do not arm a producer crane"
        );
        assert_eq!(
            crate::sim::world::command_schedule::successful_non_wall_placement_owner(
                &sim.interner,
                &sim.production,
                &sim.session,
                &sim.houses,
                &refinery_command,
                true,
                &rules
            ),
            Some(owner)
        );
    }

    #[test]
    fn headless_and_app_frames_share_synchronous_bale_authority() {
        let rules = refinery_rules_and_art();
        let mut app_sim = refinery_sim_with_bale();
        let mut headless_sim = refinery_sim_with_bale();
        crate::sim::world::sim_frame_upkeep::hash_state_every(
            &mut app_sim.state_hash_interval,
            std::num::NonZeroU64::MIN,
        );
        crate::sim::world::sim_frame_upkeep::hash_state_every(
            &mut headless_sim.state_hash_interval,
            std::num::NonZeroU64::MIN,
        );
        begin_refinery_unload_gate(
            app_sim.object_placement_scope_depth(),
            &mut app_sim.substrate,
            &mut app_sim.interner,
            &app_sim.building_upgrade_art_names,
            &mut app_sim.terrain_objects,
            &app_sim.ore_growth_config,
            &mut app_sim.ore_growth_state,
            &app_sim.session,
            &mut app_sim.scenario_rng,
            &mut app_sim.native_unique_ids,
            &mut app_sim.fog,
            &mut app_sim.lifecycle_test_events,
            &mut app_sim.sound_events,
            &mut app_sim.projectiles,
            &mut app_sim.waves,
            &mut app_sim.expiry_listeners,
            &mut app_sim.map.resolved_terrain,
            &app_sim.map.shared_cell_dummy,
            &mut app_sim.map.overlay_grid,
            &mut app_sim.map.smudge_grid,
            &mut app_sim.dirty_cells,
            &app_sim.power_states,
            &mut app_sim.alpha_shapes,
            &rules,
            41,
        );
        begin_refinery_unload_gate(
            headless_sim.object_placement_scope_depth(),
            &mut headless_sim.substrate,
            &mut headless_sim.interner,
            &headless_sim.building_upgrade_art_names,
            &mut headless_sim.terrain_objects,
            &headless_sim.ore_growth_config,
            &mut headless_sim.ore_growth_state,
            &headless_sim.session,
            &mut headless_sim.scenario_rng,
            &mut headless_sim.native_unique_ids,
            &mut headless_sim.fog,
            &mut headless_sim.lifecycle_test_events,
            &mut headless_sim.sound_events,
            &mut headless_sim.projectiles,
            &mut headless_sim.waves,
            &mut headless_sim.expiry_listeners,
            &mut headless_sim.map.resolved_terrain,
            &headless_sim.map.shared_cell_dummy,
            &mut headless_sim.map.overlay_grid,
            &mut headless_sim.map.smudge_grid,
            &mut headless_sim.dirty_cells,
            &headless_sim.power_states,
            &mut headless_sim.alpha_shapes,
            &rules,
            41,
        );

        let app_output = app_sim
            .advance_app_frame(
                &[],
                &rules,
                67,
                crate::sim::world::TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("fixture frame must complete");
        let headless_tick = headless_sim.advance_tick(&[], Some(&rules), None, None, 67);

        assert_eq!(app_output.tick.state_hash, headless_tick.state_hash);
        assert_eq!(app_output.tick.state_hash, Some(app_sim.state_hash()));
        assert_eq!(headless_tick.state_hash, Some(headless_sim.state_hash()));
        assert_eq!(headless_sim.particle_systems().len(), 1);
        assert!(headless_sim.bale_events.is_empty());
        assert!(app_sim.bale_events.is_empty());
    }

    #[test]
    fn original_health_ratio_corpus_selects_real_refinery_slot_variant() {
        for row in crate::sim::health_ratio_fixture::rows() {
            let art_ini = IniFile::from_str(
                "[GAREFN]\nSpecialAnim=NORMAL\nSpecialAnimDamaged=DAMAGED\n[NORMAL]\nLoopEnd=5\n[DAMAGED]\nLoopEnd=5\n",
            );
            let mut rules=RuleSet::from_ini_with_fixed_art_for_test(&IniFile::from_str(&format!(
                "[BuildingTypes]\n0=GAREFN\n[GAREFN]\nStrength={}\n[Animations]\n0=NORMAL\n1=DAMAGED\n",
                row.input.strength)), &art_ini).unwrap();
            rules.general.condition_yellow = row.input.yellow();
            let mut art = ArtRegistry::from_ini(&art_ini);
            for name in ["NORMAL", "DAMAGED"] {
                art.bind_anim_frame_count_for_test(name, 10);
            }
            rules.install_art_data(art);
            let mut sim = refinery_sim_with_bale();
            sim.substrate
                .entities
                .health_mut_for_test(41)
                .unwrap()
                .set_for_test(row.input.current);
            begin_refinery_unload_gate(
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &sim.building_upgrade_art_names,
                &mut sim.terrain_objects,
                &sim.ore_growth_config,
                &mut sim.ore_growth_state,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.fog,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &mut sim.projectiles,
                &mut sim.waves,
                &mut sim.expiry_listeners,
                &mut sim.map.resolved_terrain,
                &sim.map.shared_cell_dummy,
                &mut sim.map.overlay_grid,
                &mut sim.map.smudge_grid,
                &mut sim.dirty_cells,
                &sim.power_states,
                &mut sim.alpha_shapes,
                &rules,
                41,
            );
            finalize(&mut sim.bale_events, &mut sim.bunker_wall_events);
            let id = sim.entities().get(41).unwrap().building_art.anim_slots()[10].unwrap();
            assert_eq!(
                sim.interner.resolve(sim.anim(id).unwrap().type_id()),
                if row.output.refinery_special_damaged {
                    "DAMAGED"
                } else {
                    "NORMAL"
                },
                "{row:?}"
            );
            assert_eq!(
                at_or_below_condition_yellow(
                    row.input.current,
                    row.input.strength,
                    row.input.yellow()
                ),
                row.output.refinery_active_damaged,
                "{row:?}"
            );
        }
    }
    /// Without `SpecialAnimDamaged=`, ReadINI's copy at `0x00462DDE` leaves the
    /// damaged name `GAREFN_B`: `0x00451750` takes it for a damaged building,
    /// and `0x00451890` raises the damaged flag and constructs it.
    #[test]
    fn missing_damaged_name_constructs_the_normal_anim_and_sets_flag() {
        let rules = refinery_rules_and_art();
        let mut sim = refinery_sim_with_bale();
        sim.substrate
            .entities
            .health_mut_for_test(41)
            .unwrap()
            .set_for_test(50);
        begin_refinery_unload_gate(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &sim.building_upgrade_art_names,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.expiry_listeners,
            &mut sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.smudge_grid,
            &mut sim.dirty_cells,
            &sim.power_states,
            &mut sim.alpha_shapes,
            &rules,
            41,
        );
        finalize(&mut sim.bale_events, &mut sim.bunker_wall_events);
        assert!(sim.bale_events.is_empty());
        assert_eq!(sim.particle_systems().len(), 1);
        let building = sim.entities().get(41).unwrap();
        let anim = building.building_art.anim_slots()[10].expect("damaged SpecialAnim");
        assert_eq!(
            sim.interner.resolve(sim.anim(anim).unwrap().type_id()),
            "GAREFN_B"
        );
        assert!(building.building_art.damage_state_active());
    }
    #[test]
    fn empty_bale_constructs_then_scalar_deletes_and_drain_only_emits_once() {
        let rules = refinery_rules_and_art();
        let mut sim = refinery_sim_with_bale();
        sim.bale_events[0].empty = true;
        begin_refinery_unload_gate(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &sim.building_upgrade_art_names,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.expiry_listeners,
            &mut sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.smudge_grid,
            &mut sim.dirty_cells,
            &sim.power_states,
            &mut sim.alpha_shapes,
            &rules,
            41,
        );
        end_refinery_unload_empty(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &sim.building_upgrade_art_names,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.expiry_listeners,
            &mut sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.smudge_grid,
            &mut sim.dirty_cells,
            &sim.power_states,
            &mut sim.alpha_shapes,
            &rules,
            41,
        );
        finalize(&mut sim.bale_events, &mut sim.bunker_wall_events);
        assert!(sim.bale_events.is_empty());
        assert_eq!(sim.particle_systems().len(), 1);
        assert_eq!(
            sim.entities().get(41).unwrap().building_art.anim_slots()[10],
            None
        );
        assert_eq!(sim.anims().count(), 0);
        let hash = sim.state_hash();
        finalize(&mut sim.bale_events, &mut sim.bunker_wall_events);
        assert_eq!(hash, sim.state_hash());
    }
}
