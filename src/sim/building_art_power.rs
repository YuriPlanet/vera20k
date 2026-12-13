//! Original4545D0/4547C0/4549B0: retained Building slots and common Anim pause.
//! Native comparisons: tools/spatial_oracle/building_slot_power*.json.
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::{art_data::BuildingAnimPowerFlags, ruleset::RuleSet};
use crate::sim::building_art::building_anim_delayed_fire;
use crate::sim::building_art::clear_building_anim_slot;
use crate::sim::building_art::set_building_anim_slot;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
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
use crate::sim::world::building_power_outage;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::{building_art::requested_damage_state, world::Simulation};

pub(crate) fn building_anim_power_flags(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    slot: u8,
    rules: &RuleSet,
) -> BuildingAnimPowerFlags {
    let Some(entity) = entities.get(id) else {
        return Default::default();
    };
    let name = interner.resolve(entity.type_ref());
    rules
        .object(name)
        .and_then(|object| rules.art().resolve_metadata_entry(name, &object.image))
        .map_or_else(Default::default, |entry| {
            entry.building_anim_power[usize::from(slot)]
        })
}

fn create_power_slot(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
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
    id: u64,
    slot: u8,
    rules: &RuleSet,
) {
    let Some((entity, core)) = substrate.entities.get_with_core(id) else {
        return;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    let damaged = requested_damage_state(
        core.health(),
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
        id,
        slot,
        damaged,
        false,
        0,
        rules,
    );
}

/// Restore4545D0 clears SuperLowPower20 before ascending visits. Loss4547C0
/// uses Powered/Light/Effect precedence and marks replay before scalar delete.
pub(crate) fn apply_building_anim_power(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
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
    id: u64,
    restoring: bool,
    rules: &RuleSet,
) {
    if restoring {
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
            id,
            20,
        );
    }
    for slot in 0..21u8 {
        let flags = building_anim_power_flags(&substrate.entities, &*interner, id, slot, rules);
        let Some(entity) = substrate.entities.get(id) else {
            return;
        };
        let anim = entity.building_art.anim_slots[usize::from(slot)];
        let placed = entity.building_art.actually_placed;
        let replay = entity.building_art.anim_effect_replay[usize::from(slot)];
        if flags.powered {
            if let Some(anim) = anim.and_then(|anim| substrate.anims.get_mut(anim)) {
                if restoring {
                    anim.resume();
                } else {
                    anim.pause();
                }
            }
        } else if flags.powered_light {
            if restoring {
                if anim.is_none()
                    && placed
                    && !(slot == 10
                        && building_anim_delayed_fire(&substrate.entities, &*interner, id, rules))
                {
                    create_power_slot(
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
                        id,
                        slot,
                        rules,
                    );
                }
            } else if anim.is_some() {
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
                    id,
                    slot,
                );
                if slot == 10
                    && building_anim_delayed_fire(&substrate.entities, &*interner, id, rules)
                    && building_anim_power_flags(&substrate.entities, &*interner, id, 3, rules)
                        .powered
                {
                    create_power_slot(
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
                        id,
                        3,
                        rules,
                    );
                }
            }
        } else if flags.powered_effect {
            if restoring && replay {
                substrate
                    .entities
                    .get_mut(id)
                    .unwrap()
                    .building_art
                    .anim_effect_replay[usize::from(slot)] = false;
                create_power_slot(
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
                    id,
                    slot,
                    rules,
                );
            } else if !restoring && anim.is_some() {
                substrate
                    .entities
                    .get_mut(id)
                    .unwrap()
                    .building_art
                    .anim_effect_replay[usize::from(slot)] = true;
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
                    id,
                    slot,
                );
                if slot == 16 {
                    create_power_slot(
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
                        id,
                        20,
                        rules,
                    );
                }
            }
        }
    }
}

impl Simulation {
    /// The building anim power policy's `Powered=` test (`0x004467D0`,
    /// `0x00451A54`, `0x00454BF7`).
    ///
    /// VERA improvement (`[General] PauseUncapturedTechAnims=`, default true)
    /// and Ares 3.0 `BuildingClass_Place_NeedsEngineer` (`100143C0`, hook
    /// `0x004467D6`), `_PlayAnim_NeedsEngineer` (`10014400`, `0x00451A54`) and
    /// `_UpdatePowered_NeedsEngineer` (`100145F0`, `0x00454BF7`): an
    /// unengineered `NeedsEngineer=` building (`+0x6CC` clear) pauses its
    /// powered active anims (e.g. `CAOILD`'s pump) at opening and on damage
    /// replacement until captured, without skipping anim allocation or shifting
    /// entity IDs. Yields to `NPatch=yes` (where `#2971` keeps passive tech
    /// buildings idle while letting real-house openings run unpaused); setting
    /// `PauseUncapturedTechAnims=no` runs gamemd's path unchanged (unless Ares
    /// is on).
    pub(crate) fn anim_power_policy(
        object: &crate::rules::object_type::ObjectType,
        entity: &crate::sim::game_entity::GameEntity,
        rules: &RuleSet,
    ) -> bool {
        if (rules.ares_form()
            || (rules.general.pause_uncaptured_tech_anims && !rules.npatch_fixes()))
            && object.needs_engineer
            && !entity.building.building_has_engineer.is_set()
        {
            return true;
        }
        object.powered
    }
}

///4549B0 slot tail, after the gap publication. Ordinary low power and the
///PoweredSpecial House outage are distinct conditions in the original.
pub(crate) fn update_building_anim_power(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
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
    id: u64,
    operational: bool,
    rules: &RuleSet,
) {
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    if crate::sim::world::Simulation::anim_power_policy(object, entity, rules)
        && object.power_drain() > 0
    {
        apply_building_anim_power(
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
            id,
            operational,
            rules,
        );
    }
    if !object.powered_special {
        return;
    }
    if operational {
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
            id,
            19,
        );
        for slot in 0..21u8 {
            if building_anim_power_flags(&substrate.entities, &*interner, id, slot, rules)
                .powered_special
            {
                create_power_slot(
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
                    id,
                    slot,
                    rules,
                );
            }
        }
    } else if building_power_outage(
        &substrate.entities,
        power_states,
        session.binary_frame(),
        id,
    ) {
        create_power_slot(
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
            id,
            19,
            rules,
        );
        for slot in 0..21u8 {
            if building_anim_power_flags(&substrate.entities, &*interner, id, slot, rules)
                .powered_special
            {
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
                    id,
                    slot,
                );
            }
        }
    }
}

#[cfg(all(test, tests_sim_a_b))]
mod tests {
    use super::*;
    use crate::rules::{art_data::ArtRegistry, ini_parser::IniFile};
    use crate::sim::{game_entity::GameEntity, timer::CdTimer};

    fn rules(strength: i32, extra: &str) -> RuleSet {
        let mut text = String::from("[B]\n");
        let keys = [
            "PowerUp1Anim",
            "PowerUp2Anim",
            "PowerUp3Anim",
            "ActiveAnim",
            "ActiveAnimTwo",
            "ActiveAnimThree",
            "ActiveAnimFour",
            "PreProductionAnim",
            "ProductionAnim",
            "TurretAnim",
            "SpecialAnim",
            "SpecialAnimTwo",
            "SpecialAnimThree",
            "SpecialAnimFour",
            "SuperAnim",
            "SuperAnimTwo",
            "SuperAnimThree",
            "SuperAnimFour",
            "IdleAnim",
            "LowPower",
            "SuperLowPower",
        ];
        for (slot, key) in keys.iter().enumerate() {
            let damaged = if slot < 3 {
                format!("PowerUp{}DamagedAnim", slot + 1)
            } else {
                format!("{key}Damaged")
            };
            text.push_str(&format!("{key}=N\n{damaged}=D\n"));
        }
        text.push_str("[N]\nLoopCount=-1\nRate=300\n[D]\nLoopCount=-1\nRate=300\n");
        let ini = IniFile::from_str(&text);
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(&format!(
                "[BuildingTypes]\n0=B\n[B]\nStrength={strength}\nUpgrades=3\nTurretAnim=N\nTurretAnimDamaged=D\n{extra}\n[Animations]\n0=N\n1=D\n"
            )),
            &ini,
        )
        .unwrap();
        let mut art = ArtRegistry::from_ini(&ini);
        for name in ["N", "D"] {
            art.bind_anim_frame_count_for_test(name, 100);
        }
        rules.install_art_data(art);
        rules
    }

    fn building(current: i32) -> (Simulation, u64) {
        let mut sim = Simulation::new();
        let id = sim.substrate.allocate_stable_id();
        let mut entity = GameEntity::test_default_of_category(
            id,
            "B",
            "A",
            2,
            2,
            crate::map::entities::EntityCategory::Structure,
        );
        entity.set_type_ref_for_test(sim.interner.intern("B"));
        entity.set_owner_for_test(sim.interner.intern("A"));
        sim.substrate.entities.insert(entity);
        sim.substrate
            .entities
            .health_mut_for_test(id)
            .unwrap()
            .set_for_test(current);
        sim.substrate
            .entities
            .status_mut_for_test(id)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(false);
        (sim, id)
    }

    #[test]
    fn original_1728_power_rows_use_real_slots_pause_and_scalar_deletion() {
        #[derive(serde::Deserialize)]
        struct Input {
            restoring: bool,
            slot: u8,
            flags: u8,
            occupied: bool,
            replay: bool,
            placed: bool,
            delayed: bool,
            current: i32,
            strength: i32,
            active_powered: bool,
        }
        #[derive(serde::Deserialize)]
        struct Replacement {
            slot: u8,
            name: String,
            damaged: u8,
            garrisoned: u8,
            extra: u32,
        }
        #[derive(serde::Deserialize)]
        struct Output {
            occupied: Vec<bool>,
            replay: Vec<u8>,
            paused: u8,
            deleted: Vec<u8>,
            replacements: Vec<Replacement>,
        }
        #[derive(serde::Deserialize)]
        struct Row {
            input: Input,
            output: Output,
        }
        let rows: Vec<Row> = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/building_slot_power.json",
        ))
        .unwrap();
        assert_eq!(rows.len(), 1728);
        let mut normal = rules(100, "");
        let mut zero = rules(0, "");
        for (index, row) in rows.into_iter().enumerate() {
            let i = row.input;
            let rules = if i.strength == 0 {
                &mut zero
            } else {
                &mut normal
            };
            let entry = rules.art_entry_mut_for_test("B").unwrap();
            entry.building_anim_power = [BuildingAnimPowerFlags {
                powered: false,
                ..Default::default()
            }; 21];
            entry.building_anim_power[3].powered = i.active_powered;
            entry.building_anim_power[usize::from(i.slot)] = BuildingAnimPowerFlags {
                powered: i.flags & 1 != 0,
                powered_light: i.flags & 2 != 0,
                powered_effect: i.flags & 4 != 0,
                powered_special: false,
            };
            entry.is_anim_delayed_fire = i.delayed;
            let (mut sim, id) = building(i.current);
            let damaged = requested_damage_state(
                sim.entities().health(id).unwrap(),
                i.strength,
                rules.general.condition_yellow,
            );
            // Native corpus hooks451890 at the allocation boundary. Match its
            // no nested flag-transition domain while using real constructors.
            sim.substrate
                .entities
                .get_mut(id)
                .unwrap()
                .building_art
                .damage_state_active = damaged;
            let old = i.occupied.then(|| {
                crate::sim::building_art::set_building_anim_slot(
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
                    id,
                    i.slot,
                    damaged,
                    false,
                    0,
                    rules,
                )
                .unwrap()
            });
            if let Some(old) = old {
                sim.substrate
                    .anims
                    .get_mut(old)
                    .unwrap()
                    .runtime_mut_for_test()
                    .paused = i.restoring;
            }
            let entity = sim.substrate.entities.get_mut(id).unwrap();
            entity.building_art.actually_placed = i.placed;
            entity.building_art.anim_effect_replay[usize::from(i.slot)] = i.replay;
            apply_building_anim_power(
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
                id,
                i.restoring,
                rules,
            );
            let entity = sim.entities().get(id).unwrap();
            assert_eq!(
                entity
                    .building_art
                    .anim_slots
                    .map(|id| id.is_some())
                    .as_slice(),
                row.output.occupied,
                "occupied row {index}"
            );
            assert_eq!(
                entity
                    .building_art
                    .anim_effect_replay
                    .map(u8::from)
                    .as_slice(),
                row.output.replay,
                "replay row {index}"
            );
            if let Some(old) = old {
                // The policy corpus hooks451890 before its old-slot destructor.
                // Actual construction additionally deletes a replaced slot at
                //451A1B..451A2F, covered by the replacement corpus.
                assert_eq!(
                    sim.anim(old).is_none(),
                    row.output.deleted.contains(&i.slot)
                        || row.output.replacements.iter().any(|r| r.slot == i.slot),
                    "policy deletion or constructor replacement row {index}"
                );
                if let Some(anim) = sim.anim(old) {
                    assert_eq!(
                        u8::from(anim.runtime().paused),
                        row.output.paused,
                        "pause row {index}"
                    );
                }
            }
            let created: Vec<_> = sim
                .substrate
                .anims
                .iter()
                .filter(|(anim, _)| Some(**anim) != old)
                .map(|(_, anim)| {
                    (
                        anim.building_slot().unwrap().1,
                        sim.interner.resolve(anim.type_id()).to_string(),
                    )
                })
                .collect();
            let expected: Vec<_> = row
                .output
                .replacements
                .into_iter()
                .map(|r| {
                    assert_eq!((r.garrisoned, r.extra), (0, 0));
                    assert_eq!(r.damaged != 0, r.name.starts_with('D'));
                    (r.slot, r.name[..1].to_string())
                })
                .collect();
            assert_eq!(created, expected, "constructors row {index}");
        }
    }

    /// VERA improvement (`[General] PauseUncapturedTechAnims=`, default true)
    /// and Ares 100143C0 (hook 0x4467D6): an unpowered-type `NeedsEngineer=`
    /// building opens with its powered anims paused until an engineer enters;
    /// explicit `PauseUncapturedTechAnims=no` leaves stock running unpaused.
    #[test]
    fn needs_engineer_opening_pauses_until_engineered() {
        let mut rules = rules(100, "NeedsEngineer=yes");
        let (mut sim, id) = building(100);
        let neutral = sim.interner.intern("A");
        let americans = sim.interner.intern("Americans");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                neutral, 0, None, false, 0, 10,
            ));
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                americans, 1, None, true, 0, 10,
            ));
        sim.grand_opening(
            id,
            false,
            true,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        let anim = sim.entities().get(id).unwrap().building_art.anim_slots[3].unwrap();
        assert!(
            sim.anim(anim).unwrap().runtime().paused,
            "default PauseUncapturedTechAnims pauses unengineered opening anim"
        );
        // Capturing/owner change sets HasEngineer and resumes the paused anim.
        sim.change_owner_with_rules(
            id,
            americans,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert!(
            !sim.anim(anim).unwrap().runtime().paused,
            "capture resumes the powered opening anim"
        );

        // Explicit `PauseUncapturedTechAnims=no` runs gamemd's path unchanged
        // (unpaused in stock, still paused under Ares).
        rules.general.pause_uncaptured_tech_anims = false;
        let (mut stock_sim, stock_id) = building(100);
        stock_sim.grand_opening(
            stock_id,
            false,
            true,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        let stock_anim = stock_sim
            .entities()
            .get(stock_id)
            .unwrap()
            .building_art
            .anim_slots[3]
            .unwrap();
        assert_eq!(
            stock_sim.anim(stock_anim).unwrap().runtime().paused,
            rules.ares_form()
        );
    }

    #[test]
    fn operational_edge_pauses_real_animation_without_stopping_its_timer() {
        let rules = rules(100, "Powered=yes\nPower=-10");
        let (mut sim, id) = building(100);
        let owner = sim.entities().get(id).unwrap().owner();
        sim.grand_opening(
            id,
            false,
            true,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        let anim = sim.entities().get(id).unwrap().building_art.anim_slots[3].unwrap();
        assert!(
            sim.anim(anim).unwrap().runtime().paused,
            "4467D0 initial pause"
        );
        sim.visit_building_operational_for_test(
            id,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert!(!sim.anim(anim).unwrap().runtime().paused);
        sim.substrate
            .anims
            .get_mut(anim)
            .unwrap()
            .runtime_mut_for_test()
            .first_ai_guard = false;
        sim.substrate
            .anims
            .get_mut(anim)
            .unwrap()
            .runtime_mut_for_test()
            .frame_timer = CdTimer::started(0, 3);
        sim.power_states
            .map_mut_for_test()
            .entry(owner)
            .or_default()
            .set_total_drain_for_test(100);
        sim.session.set_binary_frame_for_test(20);
        sim.visit_building_operational_for_test(
            id,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        sim.visit_anim(
            anim,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
        assert_eq!(sim.anim(anim).unwrap().runtime().current_frame, 0);
        assert_eq!(
            sim.anim(anim).unwrap().runtime().frame_timer.start_frame(),
            0
        );
        sim.power_states
            .get_mut(&owner)
            .unwrap()
            .set_total_output_for_test(100);
        sim.visit_building_operational_for_test(
            id,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        sim.visit_anim(
            anim,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
        assert_eq!(sim.anim(anim).unwrap().runtime().current_frame, 1);
        assert_eq!(
            sim.anim(anim).unwrap().runtime().frame_timer.start_frame(),
            20
        );
    }

    /// Retail inputs and the normal House assessment / Building / Anim Logic
    /// visits. Native 4555D0 + 4549B0 require Type.Powered and positive drain;
    /// 4547C0 pauses each Powered slot, 4545D0 resumes it. GAAIRC/AMRADR omit
    /// Powered (constructor 45E04B defaults false), unlike NARADR/NAPSIS.
    #[test]
    #[ignore = "slow; CI runs it"]
    fn retail_building_animations_follow_house_power_loss_and_restore() {
        fn settle(sim: &mut Simulation, rules: &RuleSet) {
            for _ in 0..300 {
                sim.advance_tick(&[], Some(rules), None, None, 67);
            }
        }
        fn assert_motion(
            sim: &mut Simulation,
            rules: &RuleSet,
            id: u64,
            slots: &[usize],
            paused: bool,
            phase: &str,
        ) {
            let name = sim
                .interner
                .resolve(sim.entities().get(id).unwrap().type_ref())
                .to_owned();
            let anims: Vec<_> = slots
                .iter()
                .map(|&slot| {
                    let anim = sim.entities().get(id).unwrap().building_art.anim_slots[slot]
                        .unwrap_or_else(|| panic!("{name} slot {slot} missing: {phase}"));
                    let runtime = sim.anim(anim).unwrap().runtime();
                    assert_eq!(runtime.paused, paused, "{name} slot {slot}: {phase}");
                    (slot, anim, runtime.current_frame, false)
                })
                .collect();
            let mut anims = anims;
            for _ in 0..96 {
                sim.advance_tick(&[], Some(rules), None, None, 67);
                for (_, anim, held, advanced) in &mut anims {
                    *advanced |= sim.anim(*anim).unwrap().runtime().current_frame != *held;
                }
            }
            for (slot, _, _, advanced) in anims {
                assert_eq!(advanced, !paused, "{name} slot {slot} frames: {phase}");
            }
        }
        let Some(mut battle) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let Some((_, mut assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let theater = crate::map::theater::load_theater(&mut assets, "TEMPERATE").unwrap();
        let mut roots =
            crate::rules::effect_asset_catalog::tolerant_anim_class_roots(&battle.rules);
        roots.extend(
            battle
                .rules
                .general
                .damage_fire_types
                .iter()
                .map(|anim| anim.name.clone()),
        );
        battle
            .rules
            .bind_anim_class_assets(&roots, &assets, theater.extension, "TEMPERATE");
        battle
            .rules
            .bind_effect_assets(&assets, theater.extension, "TEMPERATE");
        let rules = battle.rules;
        for (name, powered, slots) in [
            ("NARADR", true, &[3][..]),
            ("NAPSIS", true, &[3][..]),
            ("GASPYSAT", true, &[3][..]),
            ("NAINDP", true, &[18][..]),
            ("GAROBO", true, &[3][..]),
            ("GAAIRC", false, &[3, 4, 5][..]),
            ("AMRADR", false, &[3, 4, 5][..]),
        ] {
            assert_eq!(rules.object(name).unwrap().powered, powered, "{name}");
            let mut sim = Simulation::new();
            sim.session
                .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
            sim.install_resolved_terrain_for_new_map(
                crate::map::resolved_terrain::test_flat_ground_grid(32),
            );
            crate::sim::arena_fixture::supply_native_map(&mut sim);
            let owner = sim.interner.intern("Americans");
            sim.houses
                .register(crate::sim::house_state::HouseState::new(
                    owner, 0, None, true, 10_000, 10,
                ));
            crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
            sim.resolve_type_handles(&rules);
            sim.resolve_rule_animation_lists(&rules);
            let plant = sim
                .spawn_object("NANRCT", "Americans", 4, 4, 0, &rules)
                .unwrap();
            let id = sim
                .spawn_object(name, "Americans", 16, 16, 0, &rules)
                .unwrap();
            settle(&mut sim, &rules);
            assert!(
                sim.power_states[&owner].has_full_power(),
                "{name} initial power"
            );
            assert_motion(&mut sim, &rules, id, slots, false, "initial power");

            sim.uninit_with_rules(plant, &rules);
            settle(&mut sim, &rules);
            assert!(
                !sim.power_states[&owner].has_full_power(),
                "{name} lost power"
            );
            assert_motion(&mut sim, &rules, id, slots, powered, "lost power");

            // Replacing a normal slot with its damaged variant must retain the
            // constructor's operational gate (451A36..451A6B), even though the
            // building's last operational sample does not change.
            sim.substrate
                .entities
                .health_mut_for_test(id)
                .unwrap()
                .set_for_test(rules.object(name).unwrap().strength / 4);
            crate::sim::building_art::refresh_building_damage_state(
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
                id,
                &rules,
            );
            assert_motion(
                &mut sim,
                &rules,
                id,
                slots,
                powered,
                "damaged during outage",
            );

            sim.spawn_object("NANRCT", "Americans", 4, 4, 0, &rules)
                .unwrap();
            settle(&mut sim, &rules);
            assert!(
                sim.power_states[&owner].has_full_power(),
                "{name} restored power"
            );
            assert_motion(&mut sim, &rules, id, slots, false, "restored power");
            sim.substrate
                .entities
                .health_mut_for_test(id)
                .unwrap()
                .set_for_test(rules.object(name).unwrap().strength);
            crate::sim::building_art::refresh_building_damage_state(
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
                id,
                &rules,
            );
            assert_motion(
                &mut sim,
                &rules,
                id,
                slots,
                false,
                "repaired after restoration",
            );
        }
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn original_192_building_edges_keep_normal_and_special_outages_distinct() {
        let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/building_power_dispatch.json",
        ))
        .unwrap();
        assert_eq!(rows.len(), 192);
        for (index, row) in rows.into_iter().enumerate() {
            let i = &row["input"];
            let o = &row["output"];
            let current = i["current"].as_i64().unwrap() as i32;
            let mut rules = rules(
                100,
                &format!(
                    "Powered={}\nPoweredSpecial={}\nPower={}",
                    i["powered"],
                    i["special"],
                    (i["drain"].as_i64().unwrap() as i32).wrapping_neg()
                ),
            );
            let entry = rules.art_entry_mut_for_test("B").unwrap();
            entry.building_anim_power = [BuildingAnimPowerFlags {
                powered: false,
                ..Default::default()
            }; 21];
            entry.building_anim_power[3].powered = true;
            entry.building_anim_power[10].powered_special = true;
            let (mut sim, id) = building(current);
            let damaged = requested_damage_state(
                sim.entities().health(id).unwrap(),
                100,
                rules.general.condition_yellow,
            );
            sim.substrate
                .entities
                .get_mut(id)
                .unwrap()
                .building_art
                .damage_state_active = damaged;
            let old3 = crate::sim::building_art::set_building_anim_slot(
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
                id,
                3,
                damaged,
                false,
                0,
                &rules,
            )
            .unwrap();
            let old10 = crate::sim::building_art::set_building_anim_slot(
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
                id,
                10,
                damaged,
                false,
                0,
                &rules,
            )
            .unwrap();
            sim.substrate
                .anims
                .get_mut(old3)
                .unwrap()
                .runtime_mut_for_test()
                .paused = false;
            let entity = sim.substrate.entities.get_mut(id).unwrap();
            entity.building_art.actually_placed = true;
            entity
                .building
                .building_last_operational
                .set_for_test(i["old"].as_bool().unwrap());
            let owner = entity.owner();
            let state = sim
                .power_states
                .map_mut_for_test()
                .entry(owner)
                .or_default();
            state.set_total_output_for_test(i["output"].as_i64().unwrap() as i32);
            state.set_total_drain_for_test(100);
            state.set_is_low_power_for_test(state.total_output() < 100);
            state.start_blackout(
                sim.session.binary_frame(),
                i["outage"].as_u64().unwrap() as i32,
            );
            sim.visit_building_operational_for_test(
                id,
                &rules,
                None,
                &mut crate::sim::world::FrameEffects::default(),
            );
            let entity = sim.entities().get(id).unwrap();
            assert_eq!(
                entity.building.building_last_operational.is_operational(),
                o["operational"].as_bool().unwrap(),
                "sample row {index}"
            );
            assert_eq!(
                sim.anim(old3).unwrap().runtime().paused,
                o["paused"].as_bool().unwrap(),
                "pause row {index}"
            );
            let occupied: Vec<bool> = serde_json::from_value(o["occupied"].clone()).unwrap();
            assert_eq!(
                entity
                    .building_art
                    .anim_slots
                    .map(|slot| slot.is_some())
                    .as_slice(),
                occupied,
                "slots row {index}"
            );
            let replacements = o["replacements"].as_array().unwrap();
            let actual: Vec<_> = sim
                .substrate
                .anims
                .iter()
                .filter(|(anim, _)| **anim != old3 && **anim != old10)
                .map(|(_, anim)| {
                    (
                        anim.building_slot().unwrap().1,
                        sim.interner.resolve(anim.type_id()).to_string(),
                    )
                })
                .collect();
            let expected: Vec<_> = replacements
                .iter()
                .map(|r| {
                    (
                        r["slot"].as_u64().unwrap() as u8,
                        r["name"].as_str().unwrap()[..1].to_string(),
                    )
                })
                .collect();
            assert_eq!(actual, expected, "constructors row {index}");
        }
    }

    #[test]
    fn slot_power_metadata_changes_configuration_identity() {
        let mut rules = rules(100, "");
        let base = rules.simulation_config_hash();
        rules
            .art_entry_mut_for_test("B")
            .unwrap()
            .building_anim_power[10]
            .powered_effect = true;
        assert_ne!(base, rules.simulation_config_hash());
        rules
            .art_entry_mut_for_test("B")
            .unwrap()
            .building_anim_power[10]
            .powered_effect = false;
        rules
            .art_entry_mut_for_test("B")
            .unwrap()
            .is_anim_delayed_fire = true;
        assert_ne!(base, rules.simulation_config_hash());
    }
}
