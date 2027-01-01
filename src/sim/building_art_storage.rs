//! Building storage-derived animation callers; original6C9650/445FE4/450CCB.
#[cfg(all(test, tests_sim_a_b))]
use super::Simulation;
use super::{RuleSet, requested_damage_state};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::ares_tiberium_storage::ares_ledger_store;
use crate::sim::building_art::clear_building_anim_slot;
use crate::sim::building_art::set_building_anim_slot;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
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
use crate::sim::world::gated::LifecycleTestEvents;
#[cfg(test)]
use crate::util::native_x87::NativeF32Bits;

pub(crate) use vera20k_sim_world::sim::building_art_state::BuildingStorage;

fn active_slot(tier: i32) -> Option<u8> {
    match tier {
        i32::MIN..=-1 => None,
        0 => Some(3),
        1 => Some(4),
        2 => Some(5),
        _ => Some(6),
    }
}
/// The building's storage as the art reads it: a store its House holds
/// in game (only while the money takes its Ares form) comes from that
/// House ([`Simulation::ares_ledger_store`]).
pub(crate) fn storage_view(
    entities: &EntityStore,
    houses: &Houses,
    id: u64,
) -> Option<BuildingStorage> {
    let storage = *entities.get(id)?.building_art.storage();
    if let Some(store) = ares_ledger_store(entities, houses, id) {
        return Some(storage.with_amounts(store.amounts()));
    }
    Some(storage)
}

/// `GetHealthRatio <= ConditionYellow` picks the slot's name and flag for `0x00451890`:
/// OnConstructionComplete `0x00446021..0x0044605A`, UpdateAnimation `0x00450D2B..0x00450D5E`.
fn allocate_storage_slot(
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

/// Which came first for a refinery the map places, its opening or its idle
/// mode. `TechnoClass::Unlimbo` (`0x006F6E2A`) puts the building in its idle
/// mode, and under ScenarioInit that fills the Idle and all four Active slots in
/// slot order, a refinery's too (`0x004477DB..0x00447A5E`). The opening makes
/// the tier's own slot. A slot made twice keeps the later animation, and the
/// last one made draws on top of the rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MapRefineryOpening {
    /// A human's: CellPUT (`0x0047E9DC`) or its own sight (`0x006F6D27`)
    /// discovers and opens it.
    BeforeIdleMode,
    /// A computer's: only `0x00440E76` opens it.
    AfterIdleMode,
}

/// `BuildingClass::OnConstructionComplete @ 0x00445F80`, `0x00445FE4..0x00446019`: the
/// refinery tier, the `+0x33C` storage total times 4 over `Storage=`, into `+0x6F0`.
/// A refinery the map places (`map_opening`) also has every other slot
/// ([`MapRefineryOpening`]).
pub(super) fn initialize_refinery_storage_anim(
    map_opening: Option<MapRefineryOpening>,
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
    houses: &Houses,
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
    let capacity = object.storage;
    let Some(storage) = storage_view(&substrate.entities, houses, id) else {
        return;
    };
    let tier = storage.tier(capacity);
    substrate
        .entities
        .get_mut(id)
        .expect("storage_view found the building just above")
        .building_art
        .show_refinery_tier(tier);
    let tier_slot = active_slot(tier);
    let (idle_mode_slots, tier_slot): (&[u8], _) = match map_opening {
        None => (&[], tier_slot),
        Some(MapRefineryOpening::BeforeIdleMode) => (&[18, 3, 4, 5, 6], None),
        Some(MapRefineryOpening::AfterIdleMode) => (&[18, 3, 4, 5, 6], tier_slot),
    };
    let others = idle_mode_slots.iter().copied();
    let others = others.filter(|&slot| Some(slot) != tier_slot);
    for slot in others.chain(tier_slot) {
        allocate_storage_slot(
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

///UpdateAnimation450CCB then450DAA, before the shared Techno update. This
/// owns no inferred harvest fill; the raw saved storage is authoritative.
pub(crate) fn update_building_storage_anims(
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
    houses: &Houses,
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
    if !entity.category().is_structure() {
        return;
    }
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    let (capacity, refinery) = (object.storage, object.refinery);
    // The type's ART resolved from its own ID, which names it as the
    // entity's type reference does.
    if object.silo_damage(rules) {
        let frame = storage_view(&substrate.entities, houses, id)
            .map_or(0, |storage| storage.silo_frame(capacity));
        if frame == 0 {
            clear_building_anim_slot(
                &mut *substrate,
                &mut *terrain_objects,
                &mut *fog,
                &mut *sounds,
                &mut *projectiles,
                &mut *expiry_listeners,
                &mut *alpha_shapes,
                id,
                10,
            );
        } else {
            let slot_anim = |entities: &EntityStore| {
                entities
                    .get(id)
                    .expect("building checked live at the top of this update")
                    .building_art
                    .anim_slots()[10]
            };
            if slot_anim(&substrate.entities).is_none() {
                allocate_storage_slot(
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
                    10,
                    rules,
                );
            }
            // 450D7B..450D81 stores the frame through Anims[10] without a
            // null test, so an ART with no slot-10 anim (or no damaged
            // variant once damaged) faults gamemd. VERA writes no frame
            // instead, as the slot-9 store 45127B..451286 in this same
            // function does for its null Anim; the silo shows no fill
            // anim and the next update retries the allocation, as native
            // re-enters 451890 while the slot stays null.
            if let Some(anim) = slot_anim(&substrate.entities) {
                substrate
                    .anims
                    .get_mut(anim)
                    .expect("retained SiloDamage Anim exists")
                    .jump_to_frame(frame);
            }
        }
    }
    if !refinery || object.refinery_use_normal_active_anim(rules) {
        return;
    }
    let storage = storage_view(&substrate.entities, houses, id)
        .expect("building checked live at the top of this update");
    let tier = storage.tier(capacity);
    if tier == storage.refinery_tier() {
        return;
    }
    if let Some(slot) = active_slot(storage.refinery_tier()) {
        clear_building_anim_slot(
            &mut *substrate,
            &mut *terrain_objects,
            &mut *fog,
            &mut *sounds,
            &mut *projectiles,
            &mut *expiry_listeners,
            &mut *alpha_shapes,
            id,
            slot,
        );
    }
    //450E12 re-reads storage after the synchronous old Anim destructor.
    let tier = storage_view(&substrate.entities, houses, id)
        .expect("building checked live at the top of this update")
        .tier(capacity);
    substrate
        .entities
        .get_mut(id)
        .expect("building checked live at the top of this update")
        .building_art
        .show_refinery_tier(tier);
    if let Some(slot) = active_slot(tier) {
        allocate_storage_slot(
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

#[cfg(all(test, tests_sim_a_b))]
mod tests {
    use super::*;
    use crate::rules::{art_data::ArtRegistry, ini_parser::IniFile};
    use crate::sim::game_entity::GameEntity;
    fn rules(capacity: i32, silo: bool) -> RuleSet {
        let ini = IniFile::from_str(&format!(
            "[BuildingTypes]\n0=B\n[B]\nStrength=100\nStorage={capacity}\nRefinery={}\n[Animations]\n0=N\n1=D\n",
            !silo
        ));
        let art = IniFile::from_str(&format!(
            "[B]\nSiloDamage={silo}\nActiveAnim=N\nActiveAnimDamaged=D\nActiveAnimTwo=N\nActiveAnimTwoDamaged=D\nActiveAnimThree=N\nActiveAnimThreeDamaged=D\nActiveAnimFour=N\nActiveAnimFourDamaged=D\nSpecialAnim=N\nSpecialAnimDamaged=D\n[N]\nRate=300\nLoopCount=-1\n[D]\nRate=300\nLoopCount=-1\n"
        ));
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
        let mut registry = ArtRegistry::from_ini(&art);
        for name in ["N", "D"] {
            registry.bind_anim_frame_count_for_test(name, 100);
        }
        rules.install_art_data(registry);
        rules
    }
    #[test]
    fn silo_without_slot_10_anim_skips_the_frame_write() {
        let ini = IniFile::from_str(
            "[BuildingTypes]\n0=B\n[B]\nStrength=100\nStorage=100\n[Animations]\n0=N\n",
        );
        let art = IniFile::from_str("[B]\nSiloDamage=yes\nActiveAnim=N\n[N]\nRate=300\n");
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
        let mut registry = ArtRegistry::from_ini(&art);
        registry.bind_anim_frame_count_for_test("N", 100);
        rules.install_art_data(registry);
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
        *entity.building_art.storage_mut_for_test() =
            BuildingStorage::from_raw_for_test([NativeF32Bits::from_bits(50.0f32.to_bits()); 4], 0);
        sim.substrate.entities.insert(entity);
        sim.substrate
            .entities
            .health_mut_for_test(id)
            .unwrap()
            .set_for_test(100);
        sim.substrate
            .entities
            .status_mut_for_test(id)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(false);
        for _ in 0..2 {
            update_building_storage_anims(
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
                &sim.houses,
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
        }
        assert_eq!(
            sim.entities().get(id).unwrap().building_art.anim_slots()[10],
            None
        );
        assert_eq!(sim.substrate.anims.iter().count(), 0);
    }

    /// ART `Refinery.UseNormalActiveAnim=` (Phobos): a refinery opens with the
    /// ordinary `IdleAnim`/`ActiveAnim`..`Four` slots and keeps them as the
    /// storage total changes. The BuildingType ART key is the feature's own
    /// switch; without it the same building swaps one storage-tier slot
    /// (`0x445FE4`, `0x450DAA`).
    fn refinery_active_anim_rules(use_normal: bool, phobos: bool) -> RuleSet {
        let ini = IniFile::from_str(&format!(
            "[General]\n{}\n[BuildingTypes]\n0=B\n[B]\nStrength=100\nStorage=100\nRefinery=yes\n[Animations]\n0=N\n1=D\n",
            if phobos { "Phobos=yes" } else { "" }
        ));
        let art = IniFile::from_str(&format!(
            "[B]\nRefinery.UseNormalActiveAnim={}\nActiveAnim=N\nActiveAnimDamaged=D\nActiveAnimTwo=N\nActiveAnimTwoDamaged=D\nActiveAnimThree=N\nActiveAnimThreeDamaged=D\nActiveAnimFour=N\nActiveAnimFourDamaged=D\nIdleAnim=N\nIdleAnimDamaged=D\n[N]\nRate=300\nLoopCount=-1\n[D]\nRate=300\nLoopCount=-1\n",
            if use_normal { "yes" } else { "no" }
        ));
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
        let mut registry = ArtRegistry::from_ini(&art);
        for name in ["N", "D"] {
            registry.bind_anim_frame_count_for_test(name, 100);
        }
        rules.install_art_data(registry);
        rules
    }

    /// A refinery's slots after its opening, then after its store fills up,
    /// with the tier it shows last.
    fn refinery_storage_animation(
        phobos: bool,
        use_normal: bool,
        scenario_initialization: bool,
        frame: u32,
    ) -> ([Option<u64>; 21], [Option<u64>; 21], i32) {
        let rules = refinery_active_anim_rules(use_normal, phobos);
        let mut sim = Simulation::new();
        sim.session.set_binary_frame_for_test(frame);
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
            .set_for_test(100);
        sim.substrate
            .entities
            .status_mut_for_test(id)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(false);
        sim.grand_opening(
            id,
            false,
            scenario_initialization,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        let opening = *sim.entities().get(id).unwrap().building_art.anim_slots();
        // A full store: total 100 over Storage=100 is tier 4, slot 6.
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .building_art
            .storage_mut_for_test()
            .set_amounts_for_test([NativeF32Bits::from_bits(25.0f32.to_bits()); 4]);
        update_building_storage_anims(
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
            &sim.houses,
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
        let entity = sim.entities().get(id).unwrap();
        (
            opening,
            *entity.building_art.anim_slots(),
            entity.building_art.storage().refinery_tier(),
        )
    }

    #[test]
    fn refinery_use_normal_active_anim_keeps_the_opening_slots() {
        // Phobos on and the ART key: the ordinary fill, untouched by storage.
        let (opening, after, tier) = refinery_storage_animation(true, true, false, 0);
        for slot in [18, 3, 4, 5, 6] {
            assert!(opening[slot].is_some(), "slot {slot}: {opening:?}");
        }
        assert_eq!(after, opening, "a storage change leaves the slots alone");
        assert_eq!(tier, 0, "the storage tier is never written");
        // Phobos on, key absent: the original single storage-tier slot.
        let (opening, after, tier) = refinery_storage_animation(true, false, false, 0);
        assert!(opening[3].is_some());
        for slot in [4, 5, 6, 18] {
            assert!(opening[slot].is_none(), "slot {slot}: {opening:?}");
        }
        assert_eq!(after[3], None, "the old tier slot is cleared");
        assert!(after[6].is_some(), "the full store takes slot 6");
        assert_eq!(tier, 4, "a full store still switches the storage tier");
        // Key present, Phobos off: the ART key is the feature's own switch, so
        // it keeps the ordinary slots too.
        let (opening, after, tier) = refinery_storage_animation(false, true, false, 0);
        for slot in [18, 3, 4, 5, 6] {
            assert!(opening[slot].is_some(), "slot {slot}: {opening:?}");
        }
        assert_eq!(after, opening, "a storage change leaves the slots alone");
        assert_eq!(tier, 0, "the storage tier is never written");
    }

    /// Begin_Mode under ScenarioInit (`0x004477DB..0x00447A5E`) fills the Idle
    /// and every Active slot of a map-placed refinery; `0x00450DAA` later swaps
    /// only the tier's own slot.
    #[test]
    fn map_placed_refinery_opens_every_slot_and_swaps_only_the_tier_slot() {
        let (opening, after, tier) = refinery_storage_animation(false, false, true, 0);
        for slot in [18, 3, 4, 5, 6] {
            assert!(opening[slot].is_some(), "slot {slot}: {opening:?}");
        }
        assert_eq!(tier, 4);
        assert_eq!(after[3], None, "the empty tier's slot is cleared");
        for slot in [18, 4, 5] {
            assert_eq!(after[slot], opening[slot], "slot {slot} stays");
        }
        assert!(after[6].is_some());
        assert_ne!(after[6], opening[6], "the full tier's slot is made again");

        // Built in the match, or put back later inside a placement scope.
        for (scenario_initialization, frame) in [(false, 0), (false, 900), (true, 900)] {
            let (opening, _, _) =
                refinery_storage_animation(false, false, scenario_initialization, frame);
            assert!(opening[3].is_some());
            for slot in [18, 4, 5, 6] {
                assert_eq!(opening[slot], None, "slot {slot}: {opening:?}");
            }
        }
    }

    /// Empty refineries side by side, their animations listed in draw order.
    /// The map's own play all four `ActiveAnim`s: a human's has the full tier on
    /// top, a computer's the empty one. A refinery that joins during the match
    /// plays only the empty tier. Crossing half health makes every slot again in
    /// slot order (`0x00451EE0`), which leaves the full tier on top.
    #[test]
    fn map_refineries_play_all_storage_anims_and_a_built_one_plays_the_empty_tier() {
        use crate::map::entities::{EntityCategory, MapEntity};
        use crate::sim::scenario_session::ScenarioGameMode;

        let ini = crate::sim::arena_fixture::clear_ground_ini(
            "[BuildingTypes]\n0=B\n[B]\nStrength=100\nStorage=100\nRefinery=yes\nPowered=no\nSight=6\n[Animations]\n0=L1\n1=L2\n2=L3\n3=L4\n4=L1D\n5=L2D\n6=L3D\n7=L4D\n",
        );
        let art = IniFile::from_str(
            "[B]\nActiveAnim=L1\nActiveAnimDamaged=L1D\nActiveAnimTwo=L2\nActiveAnimTwoDamaged=L2D\nActiveAnimThree=L3\nActiveAnimThreeDamaged=L3D\nActiveAnimFour=L4\nActiveAnimFourDamaged=L4D\n[L1]\nLoopCount=-1\n[L2]\nLoopCount=-1\n[L3]\nLoopCount=-1\n[L4]\nLoopCount=-1\n[L1D]\nLoopCount=-1\n[L2D]\nLoopCount=-1\n[L3D]\nLoopCount=-1\n[L4D]\nLoopCount=-1\n",
        );
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
        let mut registry = ArtRegistry::from_ini(&art);
        for name in ["L1", "L2", "L3", "L4", "L1D", "L2D", "L3D", "L4D"] {
            registry.bind_anim_frame_count_for_test(name, 4);
        }
        rules.install_art_data(registry);
        let refinery = |owner: &str, cell: u16| MapEntity {
            owner: owner.into(),
            type_id: "B".into(),
            health: 256,
            cell_x: cell,
            cell_y: cell,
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
        };
        // Bottom to top: equal ground keys draw in submission order.
        let playing = |sim: &Simulation, id: u64| -> Vec<String> {
            let mut anims: Vec<_> = (sim.entities().get(id).unwrap().building_art)
                .anim_slots()
                .iter()
                .flatten()
                .map(|&anim| sim.anim(anim).unwrap())
                .filter(|anim| !anim.runtime().inactive)
                .collect();
            anims.sort_by_key(|anim| {
                let order = sim.substrate.display.submission_order(anim.stable_id());
                order.expect("a playing anim is on a layer")
            });
            anims
                .iter()
                .map(|anim| sim.interner.resolve(anim.type_id()).to_owned())
                .collect()
        };

        // A campaign's human refinery opens from its own sight, any other
        // mode's from its cells. A standard skirmish skips the local player's
        // map buildings (`0x0044F8CB`); LAN games keep them.
        for mode in [ScenarioGameMode::Campaign, ScenarioGameMode::Skirmish] {
            let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
            sim.session.set_game_mode(mode);
            let player = sim.interner.intern("Americans");
            sim.session.set_current_house_for_test(Some(player));
            sim.fog = FogState::new(32, 32);
            sim.fog.ensure_viewer(player);
            let map = [refinery("Americans", 18), refinery("Russians", 24)];
            assert_eq!(sim.spawn_from_map(&map, Some(&rules)), 2);
            let [human, computer] = sim.entities().keys_sorted()[..] else {
                panic!("two refineries");
            };
            for _ in 0..30 {
                sim.advance_tick(&[], Some(&rules), None, None, 33);
            }
            let built = sim
                .spawn_object("B", "Americans", 21, 21, 0, &rules)
                .unwrap();
            for _ in 0..30 {
                sim.advance_tick(&[], Some(&rules), None, None, 33);
            }
            assert_eq!(playing(&sim, human), ["L1", "L2", "L3", "L4"], "{mode:?}");
            assert_eq!(
                playing(&sim, computer),
                ["L2", "L3", "L4", "L1"],
                "{mode:?}"
            );
            assert_eq!(playing(&sim, built), ["L1"], "{mode:?}");
            for (health, shown) in [
                (40, ["L1D", "L2D", "L3D", "L4D"]),
                (100, ["L1", "L2", "L3", "L4"]),
            ] {
                for id in [human, computer, built] {
                    (sim.substrate.entities.health_mut_for_test(id).unwrap()).set_for_test(health);
                    sim.refresh_building_damage_state(id, &rules);
                }
                assert_eq!(playing(&sim, human), shown, "{mode:?}");
                assert_eq!(playing(&sim, computer), shown, "{mode:?}");
                assert_eq!(playing(&sim, built), shown[..1], "{mode:?}");
            }
        }
    }

    #[test]
    fn refinery_normal_active_anim_joins_the_phobos_config_hash() {
        let stock_plain = refinery_active_anim_rules(false, false).simulation_config_hash();
        let stock_key = refinery_active_anim_rules(true, false).simulation_config_hash();
        let phobos_plain = refinery_active_anim_rules(false, true).simulation_config_hash();
        let phobos_key = refinery_active_anim_rules(true, true).simulation_config_hash();
        assert_ne!(
            stock_plain, stock_key,
            "the ART key alone changes the animation, so it changes the identity"
        );
        assert_ne!(
            phobos_key, phobos_plain,
            "the key changes the game whether or not Phobos is otherwise on"
        );
    }

    #[test]
    fn original_1176_storage_rows_drive_real_initial_and_update_slots() {
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/building_storage_animation.json",
        ))
        .unwrap();
        let mut configs = std::collections::BTreeMap::new();
        for capacity in [i32::MIN, -100, -1, 0, 1, 100, i32::MAX] {
            for silo in [false, true] {
                configs.insert((capacity, silo), rules(capacity, silo));
            }
        }
        let rows = corpus["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 1176);
        let mut faults = 0;
        for (index, row) in rows.iter().enumerate() {
            let input = &row["input"];
            let output = &row["output"];
            let capacity = input["capacity"].as_i64().unwrap() as i32;
            let source = input["source"].as_str().unwrap();
            let current = input["current"].as_i64().unwrap() as i32;
            let tier = input["old_tier"].as_i64().unwrap() as i32;
            let rules = &configs[&(capacity, source == "silo")];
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
            entity
                .building_art
                .set_damage_state_active_for_test(current <= 50);
            *entity.building_art.storage_mut_for_test() = BuildingStorage::from_raw_for_test(
                std::array::from_fn(|i| {
                    NativeF32Bits::from_bits(
                        u32::from_str_radix(input["amount_bits"][i].as_str().unwrap(), 16).unwrap(),
                    )
                }),
                tier,
            );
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
            let old = if source == "update" {
                active_slot(tier).map(|slot| {
                    (
                        slot,
                        sim.set_building_anim_slot(id, slot, current <= 50, false, 0, rules)
                            .unwrap(),
                    )
                })
            } else {
                None
            };
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                if source == "initial" {
                    sim.grand_opening(
                        id,
                        false,
                        false,
                        rules,
                        None,
                        &mut crate::sim::world::FrameEffects::default(),
                    );
                } else {
                    update_building_storage_anims(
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
                        &sim.houses,
                        &mut sim.expiry_listeners,
                        &mut sim.map.resolved_terrain,
                        &sim.map.shared_cell_dummy,
                        &mut sim.map.overlay_grid,
                        &mut sim.map.smudge_grid,
                        &mut sim.dirty_cells,
                        &sim.power_states,
                        &mut sim.alpha_shapes,
                        id,
                        rules,
                    );
                }
            }));
            // gamemd's IDIV traps on these rows; VERA carries on with the
            // empty tier.
            if output["fault"].is_string() {
                assert!(result.is_ok(), "native IDIV row{index}: {row}");
                faults += 1;
                continue;
            }
            result.unwrap();
            assert_eq!(
                sim.entities()
                    .get(id)
                    .unwrap()
                    .building_art
                    .storage()
                    .refinery_tier(),
                output["tier"].as_i64().unwrap() as i32,
                "tier row{index}"
            );
            if let Some((slot, old)) = old {
                assert_eq!(
                    sim.anim(old).is_none(),
                    output["deletions"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|s| s.as_u64() == Some(u64::from(slot))),
                    "old lifetime row{index}"
                );
            }
            let actual: Vec<_> = sim
                .substrate
                .anims
                .iter()
                .filter(|(a, _)| old.is_none_or(|(_, old)| **a != old))
                .map(|(_, a)| {
                    (
                        a.building_slot().unwrap().1,
                        sim.interner.resolve(a.type_id()).to_owned(),
                    )
                })
                .collect();
            let expected: Vec<_> = output["replacements"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| {
                    (
                        r["slot"].as_u64().unwrap() as u8,
                        r["name"].as_str().unwrap()[..1].to_owned(),
                    )
                })
                .collect();
            assert_eq!(actual, expected, "allocation row{index}");
            let silo_frame = sim.entities().get(id).unwrap().building_art.anim_slots()[10]
                .map(|a| sim.anim(a).unwrap().runtime().current_frame);
            assert_eq!(
                silo_frame,
                output["silo_frame"].as_i64().map(|f| f as i32),
                "Silo frame row{index}"
            );
        }
        assert_eq!(faults, 120);
    }
}
