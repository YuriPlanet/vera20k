//! Building slot producers formerly approximated by presentation predicates.
use super::*;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::building_art::power::building_anim_power_flags;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::light_sources::LightingSources;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::sensor_lifecycle::update_ares_sensor_array;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::CallFollowUp;
use crate::sim::world::CallFollowUps;
use crate::sim::world::ExpiryListeners;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::WorldMap;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::LifecycleOutput;

/// HasEngineer, `BuildingClass+0x6CC`. The constructor clears it; every
/// changed-owner Building path sets it (`0x004484AF`), including transfers
/// without an engineer. An authored `NeedsEngineer=` building without it
/// starts disabled. Never infer it from the owner.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct HasEngineer {
    set: bool,
}

impl HasEngineer {
    /// The building has had an engineer, or a new owner.
    pub(crate) const fn is_set(self) -> bool {
        self.set
    }
}

/// Building452480 / ChangeOwner4484C6: this differs from Type.Powered
/// constructor policy. Light614 and powered-slot pause share this owner;
/// DisableStuff also removes an active gap immediately, before the later
/// operational visit. Dormant LaserFencePost/CloakGenerator tails still
/// require their separate, currently unported mechanisms.
pub(crate) fn set_building_stuff_enabled(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    lighting_sources: &mut LightingSources,
    houses: &Houses,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    power_states: &PowerStates,
    id: u64,
    enabled: bool,
    rules: &RuleSet,
) {
    // Ares BuildingClass_DisableThings10016D00 (hook4524A3) updates a
    // sensor array at DisableStuff452480's head.
    if rules.ares_form() && !enabled {
        update_ares_sensor_array(
            &substrate.occupancy,
            &mut substrate.entities,
            &mut substrate.call_follow_ups,
            interner,
            session,
            fog,
            lifecycle_outputs,
            houses,
            power_states,
            id,
            rules,
            Some(rules.overlay_registry()),
        );
    }
    let Some(entity) = substrate.entities.get_mut(id) else {
        return;
    };
    entity.building_art.stuff_enabled = enabled;
    let slots = entity.building_art.anim_slots;
    let gap = interner
        .object_type(entity.type_ref(), rules)
        .is_some_and(|object| object.gap_generator);
    lighting_sources.set_building_light_active(id, enabled);
    if !enabled && gap {
        crate::sim::world::Simulation::remove_building_gap(
            interner,
            &mut *fog,
            alliances,
            &mut *substrate,
            houses,
            resolved_terrain,
            id,
        );
    }
    for (slot, anim_id) in slots.into_iter().enumerate() {
        if building_anim_power_flags(&substrate.entities, interner, id, slot as u8, rules).powered
            && let Some(anim) = anim_id.and_then(|id| substrate.anims.get_mut(id))
        {
            if enabled {
                anim.resume();
            } else {
                anim.pause();
            }
        }
    }
}

/// Authored ReadINI44FD35 runs after successful Unlimbo and slot creation.
pub(crate) fn finish_authored_building_enable(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    lighting_sources: &mut LightingSources,
    houses: &Houses,
    map: &WorldMap,
    power_states: &PowerStates,
    id: u64,
    rules: &RuleSet,
) {
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };
    if entity.category() == crate::map::entities::EntityCategory::Structure
        && !entity.building.building_has_engineer.is_set()
        && interner
            .object_type(entity.type_ref(), rules)
            .is_some_and(|o| o.needs_engineer)
    {
        set_building_stuff_enabled(
            &mut *substrate,
            interner,
            session,
            &mut *fog,
            alliances,
            &mut *lifecycle_outputs,
            &mut *lighting_sources,
            houses,
            &map.resolved_terrain,
            power_states,
            id,
            false,
            rules,
        );
    }
}

/// Ares 3.0 `10024150` after a structure's return to its first owner: a
/// `NeedsEngineer=` one loses HasEngineer and is disabled again
/// (`DisableStuff @ 0x00452480`), as an unengineered tech building is.
pub(crate) fn disable_returned_tech_building(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    id: u64,
) {
    let Some(entity) = entities.get_mut(id) else {
        return;
    };
    entity.building.building_has_engineer.set = false;
    // Left for the world caller ([`CallFollowUp::BuildingStuff`]), which
    // makes it when its call returns.
    call_follow_ups.push(CallFollowUp::BuildingStuff { id, enabled: false });
}

/// Every changed-owner Building path writes HasEngineer (4484AF), including
/// non-engineer transfers. Same-owner calls return before this entry.
pub(crate) fn enable_building_after_owner_change(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) {
    let Some(entity) = entities.get_mut(id) else {
        return;
    };
    if entity.category() != crate::map::entities::EntityCategory::Structure {
        return;
    }
    entity.building.building_has_engineer.set = true;
    if interner
        .object_type(entity.type_ref(), rules)
        .is_some_and(|o| o.needs_engineer)
    {
        call_follow_ups.push(CallFollowUp::BuildingStuff { id, enabled: true });
    }
}

/// `BuildingClass::UpdateAnimation @ 0x004509D0`, its depot block
/// `0x00450A86..0x00450B34`: a non-naval UnitRepair building whose
/// Get_Mission (vt+0x184: current, else queued) is not Repair but which
/// still holds slot 8 or 11 (ProductionAnim, SpecialAnimTwo) raises its
/// arm: SpecialAnimThree, damaged at ConditionYellow, into slot 12, then
/// clears 8 and 11. It runs every UpdateAnimation, so it also restores a
/// depot whose Repair mission was replaced mid-service; the mission's own
/// exits restore through `building_dock`'s idle service art.
pub(crate) fn update_depot_raise_anim(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut crate::sim::rng::SimRng,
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
    rules: &RuleSet,
) {
    let Some((entity, hot)) = substrate.entities.get_with_hot(id) else {
        return;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    let slots = entity.building_art.anim_slots();
    if entity.category() != crate::map::entities::EntityCategory::Structure
        || !object.unit_repair
        || hot.mission().effective().known() == Some(crate::sim::mission::MissionType::Repair)
        || (slots[8].is_none() && slots[11].is_none())
        || object.naval
    {
        return;
    }
    let damaged = requested_damage_state(
        hot.health(),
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
        12,
        damaged,
        false,
        0,
        rules,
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
        id,
        8,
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
        id,
        11,
    );
}

/// Original450B34..450CB7: absorbed cargo selects Active/ActiveTwo before
/// the Silo update. No desired-slot recreation or extra timer ownership.
pub(crate) fn update_building_absorb_anim(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut crate::sim::rng::SimRng,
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
    rules: &RuleSet,
) {
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    if entity.category() != crate::map::entities::EntityCategory::Structure
        || !object.infantry_absorb
        || object.extra_power.output() <= 0
        || !entity.building_art.actually_placed
        || entity.in_construction_bstate()
    {
        return;
    }
    // UpdateAnimation450B72..450B7F selects the slot from true Cargo
    // total Size, independently of the garrison vector.
    let occupied = entity
        .passenger_role()
        .cargo()
        .is_some_and(|cargo| cargo.total_size() > 0);
    let (remove, keep) = if occupied { (3, 4) } else { (4, 3) };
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
        remove,
    );
    if substrate.entities.get(id).unwrap().building_art.anim_slots[usize::from(keep)].is_none() {
        // 450BCC/450C66 read true Occupants+694 after clearing the old
        // slot; both native arms supply it to CreateAnim451890. Damage
        // takes precedence over the garrison variant in that shared owner.
        let (entity, core) = substrate.entities.get_with_core(id).unwrap();
        let damaged = requested_damage_state(
            core.health(),
            object.strength,
            rules.general.condition_yellow,
        );
        let garrisoned = entity.passenger_role().occupants().count() > 0;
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
            keep,
            damaged,
            garrisoned,
            0,
            rules,
        );
    }
}

#[cfg(all(test, tests_sim_a_b))]
mod tests {
    use super::*;
    use crate::map::entities::{EntityCategory, MapEntity};
    use crate::rules::{art_data::ArtRegistry, ini_parser::IniFile};

    fn fixture(extra: &str) -> (Simulation, RuleSet, u64) {
        let art = IniFile::from_str(
            "[B]\nActiveAnim=N\nActiveAnimDamaged=D\nActiveAnimTwo=M\nActiveAnimTwoDamaged=MD\nActiveAnimPowered=yes\nActiveAnimTwoPowered=yes\n[N]\nLoopCount=-1\nRate=900\n[D]\nLoopCount=-1\nRate=900\n[M]\nLoopCount=-1\nRate=900\n[MD]\nLoopCount=-1\nRate=900\n",
        );
        let ini = IniFile::from_str(&format!(
            "[BuildingTypes]\n0=B\n[InfantryTypes]\n0=E1\n[B]\nStrength=100\n{extra}\n[E1]\nStrength=100\nSpeed=4\n[Animations]\n0=N\n1=D\n2=M\n3=MD\n"
        ));
        // Native ART bodies can be read after their type was registered by the
        // prior pass. Exercise looping animations, not the first-pass defaults.
        let mut layers = crate::rules::native_processing::RulesLayerStack::new(ini);
        layers.push(
            crate::rules::native_processing::RulesLayerKind::Scenario,
            IniFile::from_str(""),
        );
        let processed = layers.process_with_fixed_art(&art).unwrap();
        let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
        let mut registry = ArtRegistry::from_ini(&art);
        for name in ["N", "D", "M", "MD"] {
            registry.bind_anim_frame_count_for_test(name, 40);
        }
        rules.install_art_data(registry);
        let mut sim = Simulation::new();
        // Authored Fill establishes Houses before its concrete buildings.
        // The AI owner is required by the shared Unlimbo discovery callback.
        let neutral = sim.interner.intern("Neutral");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                neutral, 0, None, false, 0, 10,
            ));
        assert_eq!(
            sim.spawn_from_map(
                &[MapEntity {
                    owner: "Neutral".into(),
                    type_id: "B".into(),
                    health: 256,
                    cell_x: 2,
                    cell_y: 2,
                    facing: 0,
                    category: EntityCategory::Structure,
                    sub_cell: 0,
                    veterancy: None,
                    high: false,
                    mission: None,
                    recruitable_a: true,
                    recruitable_b: true,
                    group: -1,
                    follows: None,
                    structure_columns: Default::default(),
                    structure_ai_sellable: false,
                    structure_ai_repairable: false,
                    structure_online: true,
                    trigger_tag: None,
                }],
                Some(&rules),
            ),
            1
        );
        let id = sim.entities().keys_sorted()[0];
        (sim, rules, id)
    }

    fn tick(sim: &mut Simulation, rules: &RuleSet) {
        sim.advance_tick(&[], Some(rules), None, None, 33);
    }

    #[test]
    fn authored_tech_slots_pause_then_changed_owner_resumes_and_restore_retains_latch() {
        let (mut sim, rules, id) = fixture("NeedsEngineer=yes\nCapturable=yes\nPowered=no");
        let anim = sim.entities().get(id).unwrap().building_art.anim_slots[3].unwrap();
        // Rate=900 produces one frame per native timer tick; Rate=0 freezes.
        assert_eq!(sim.anim(anim).unwrap().runtime().rate_reload, 1);
        assert!(sim.anim(anim).unwrap().effective_end() > 3);
        let frame = sim.anim(anim).unwrap().runtime().current_frame;
        assert!(!sim.entities().get(id).unwrap().building_art.stuff_enabled);
        assert_eq!(
            crate::sim::world::building_operational_state(
                &sim.substrate.entities,
                &sim.interner,
                &sim.power_states,
                sim.session.binary_frame(),
                id,
                &rules
            ),
            Some(false)
        );
        for _ in 0..6 {
            tick(&mut sim, &rules);
        }
        assert!(sim.anim(anim).unwrap().runtime().paused);
        assert_eq!(sim.anim(anim).unwrap().runtime().current_frame, frame);
        let old_owner = sim.entities().get(id).unwrap().owner();
        sim.change_owner_with_rules(
            id,
            old_owner,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert!(
            !sim.entities()
                .get(id)
                .unwrap()
                .building
                .building_has_engineer
                .is_set()
        );
        let owner = sim.interner.intern("Americans");
        sim.change_owner_with_rules(
            id,
            owner,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert!(
            sim.entities()
                .get(id)
                .unwrap()
                .building
                .building_has_engineer
                .is_set()
        );
        assert!(sim.entities().get(id).unwrap().building_art.stuff_enabled);
        assert!(!sim.anim(anim).unwrap().runtime().paused);
        for _ in 0..3 {
            tick(&mut sim, &rules);
        }
        assert_ne!(sim.anim(anim).unwrap().runtime().current_frame, frame);
        sim.scenario_rng = crate::sim::rng::SimRng::new(0);
        let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "", 0);
        let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
            .unwrap()
            .sim;
        crate::sim::world::retain_process_state_for_load(
            &mut restored.substrate.raw_cell_occupation,
            &mut restored.session,
            &mut restored.main_rng,
            &mut restored.mapgen_rng,
            &mut restored.map.resolved_terrain,
            &mut restored.map.shared_cell_dummy,
            crate::sim::world::SnapshotProcessState::Live(&sim),
        );
        restored.restore_after_snapshot_load().unwrap();
        assert!(
            restored
                .entities()
                .get(id)
                .unwrap()
                .building
                .building_has_engineer
                .is_set()
        );
        assert_eq!(restored.state_hash(), sim.state_hash());
    }

    #[test]
    fn offline_damage_replacement_uses_constructor_power_gate() {
        let (mut sim, rules, id) = fixture("NeedsEngineer=yes\nCapturable=yes\nPowered=no");
        let old = sim.entities().get(id).unwrap().building_art.anim_slots[3].unwrap();
        assert!(sim.anim(old).unwrap().runtime().paused);
        sim.substrate
            .entities
            .health_mut_for_test(id)
            .unwrap()
            .set_for_test(25);
        refresh_building_damage_state(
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
        let replaced = sim.entities().get(id).unwrap().building_art.anim_slots[3].unwrap();
        // VERA improvement (`[General] PauseUncapturedTechAnims=`, default
        // true) and Ares 3.0 10014400 (hook 0x451A54) count the unengineered
        // NeedsEngineer type as Powered, so its damaged replacement starts paused.
        assert!(
            sim.anim(replaced).unwrap().runtime().paused,
            "default PauseUncapturedTechAnims keeps damaged uncaptured replacement paused"
        );
        assert!(!sim.entities().get(id).unwrap().building_art.stuff_enabled);

        // Capturing resumes the damaged replacement anim.
        let americans = sim.interner.intern("Americans");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                americans, 1, None, true, 0, 10,
            ));
        sim.change_owner_with_rules(
            id,
            americans,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert!(
            !sim.anim(replaced).unwrap().runtime().paused,
            "capture resumes the damaged replacement anim"
        );

        // Explicit `PauseUncapturedTechAnims=no` runs gamemd's path unchanged.
        let (mut stock_sim, mut stock_rules, stock_id) =
            fixture("NeedsEngineer=yes\nCapturable=yes\nPowered=no");
        stock_rules.general.pause_uncaptured_tech_anims = false;
        stock_sim
            .substrate
            .entities
            .health_mut_for_test(stock_id)
            .unwrap()
            .set_for_test(25);
        refresh_building_damage_state(
            stock_sim.object_placement_scope_depth(),
            &mut stock_sim.substrate,
            &mut stock_sim.interner,
            &stock_sim.building_upgrade_art_names,
            &mut stock_sim.terrain_objects,
            &stock_sim.ore_growth_config,
            &mut stock_sim.ore_growth_state,
            &stock_sim.session,
            &mut stock_sim.scenario_rng,
            &mut stock_sim.native_unique_ids,
            &mut stock_sim.fog,
            &mut stock_sim.lifecycle_test_events,
            &mut stock_sim.sound_events,
            &mut stock_sim.projectiles,
            &mut stock_sim.waves,
            &mut stock_sim.expiry_listeners,
            &mut stock_sim.map.resolved_terrain,
            &stock_sim.map.shared_cell_dummy,
            &mut stock_sim.map.overlay_grid,
            &mut stock_sim.map.smudge_grid,
            &mut stock_sim.dirty_cells,
            &stock_sim.power_states,
            &mut stock_sim.alpha_shapes,
            stock_id,
            &stock_rules,
        );
        let stock_replaced = stock_sim
            .entities()
            .get(stock_id)
            .unwrap()
            .building_art
            .anim_slots[3]
            .unwrap();
        assert_eq!(
            stock_sim.anim(stock_replaced).unwrap().runtime().paused,
            stock_rules.ares_form(),
            "PauseUncapturedTechAnims=no runs stock replacement; TypePowered is false"
        );
        assert!(
            !stock_sim
                .entities()
                .get(stock_id)
                .unwrap()
                .building_art
                .stuff_enabled
        );
    }

    #[test]
    fn absorb_slots_follow_cargo_through_logic_damage_and_restore() {
        let (mut sim, rules, id) = fixture("InfantryAbsorb=yes\nExtraPower=100\nPassengers=5");
        tick(&mut sim, &rules);
        let empty = sim.entities().get(id).unwrap().building_art.anim_slots[3].unwrap();
        assert!(sim.entities().get(id).unwrap().building_art.anim_slots[4].is_none());
        tick(&mut sim, &rules);
        assert_eq!(
            sim.entities().get(id).unwrap().building_art.anim_slots[3],
            Some(empty)
        );
        let passenger = sim.spawn_object("E1", "Neutral", 6, 6, 0, &rules).unwrap();
        sim.conceal(passenger);
        sim.substrate
            .entities
            .get_mut(passenger)
            .unwrap()
            .set_passenger_role_for_test(crate::sim::passenger::PassengerRole::inside_for_test(
                id, false,
            ));
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .passenger_role_mut_for_test()
            .cargo_mut()
            .unwrap()
            .board_forced_chain(&[(passenger, 1.0)]);
        tick(&mut sim, &rules);
        let occupied = sim.entities().get(id).unwrap().building_art.anim_slots[4].unwrap();
        assert!(sim.anim(empty).is_none());
        assert_eq!(
            sim.interner.resolve(sim.anim(occupied).unwrap().type_id()),
            "M"
        );
        sim.substrate
            .entities
            .health_mut_for_test(id)
            .unwrap()
            .set_for_test(25);
        refresh_building_damage_state(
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
        let damaged = sim.entities().get(id).unwrap().building_art.anim_slots[4].unwrap();
        assert_eq!(
            sim.interner.resolve(sim.anim(damaged).unwrap().type_id()),
            "MD"
        );
        sim.scenario_rng = crate::sim::rng::SimRng::new(0);
        let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "", 0);
        let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
            .unwrap()
            .sim;
        crate::sim::world::retain_process_state_for_load(
            &mut restored.substrate.raw_cell_occupation,
            &mut restored.session,
            &mut restored.main_rng,
            &mut restored.mapgen_rng,
            &mut restored.map.resolved_terrain,
            &mut restored.map.shared_cell_dummy,
            crate::sim::world::SnapshotProcessState::Live(&sim),
        );
        restored.restore_after_snapshot_load().unwrap();
        assert_eq!(
            restored.entities().get(id).unwrap().building_art.anim_slots[4],
            Some(damaged)
        );
        // Exercise the empty transition after restoring its actual slot identity.
        let cargo = restored
            .substrate
            .entities
            .get_mut(id)
            .unwrap()
            .passenger_role_mut_for_test()
            .cargo_mut()
            .unwrap();
        cargo.clear_contents();
        tick(&mut restored, &rules);
        let empty = restored.entities().get(id).unwrap().building_art.anim_slots[3].unwrap();
        assert!(restored.entities().get(id).unwrap().building_art.anim_slots[4].is_none());
        assert_eq!(
            restored
                .interner
                .resolve(restored.anim(empty).unwrap().type_id()),
            "D"
        );
    }
}
