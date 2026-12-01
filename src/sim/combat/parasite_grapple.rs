//! Naval+Organic Parasite progression, original6297F0/629720/629E90.
//! This is part of the Parasite owner, not another relationship or damage store.

use super::*;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::anim_class::AnimWorldCoord;
use crate::sim::anim_class::destroy_anim_with_context;
use crate::sim::anim_class::set_anim_owner_object;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::components::AnimClassSpawnDescriptor;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::light_sources::retain_anim_cell_light;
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
use crate::sim::world::begin_living_ship_sinking;
use crate::sim::world::cost_of;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::util::fixed_math::SimFixed;
use crate::util::native_x87::{NativeF32Bits, NativeF64Bits, X87Chop53 as X, X87Value};
use crate::util::retail_trig::TrigTable;

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(super) struct GrappleState {
    /// +44, cleared synchronously by the dedicated Anim expiry callback.
    /// Only [`FootParasite::begin_grapple`] stores an Anim here.
    anim: Option<u64>,
    /// +48: entry0, initial animation1, roll2/3, impact4.
    phase: i32,
    stage: i32,
    delay: i32,
    /// +54: the held animation expired; not an independent liveness query.
    invalidated: bool,
}

impl GrappleState {
    /// +44, the held Anim.
    pub(super) fn anim(&self) -> Option<u64> {
        self.anim
    }
}

impl FootParasite {
    /// UpdateSquidGrapple6297F0's entry phase publishes its Anim at +44
    /// (none when the type is absent) and starts phase 1, through
    /// [`EntityStore::begin_parasite_grapple`](crate::sim::entity_store::EntityStore::begin_parasite_grapple).
    pub(in crate::sim) fn begin_grapple(
        &mut self,
        anim: Option<u64>,
        _: crate::sim::entity_store::AnimHolderAuthority,
    ) -> Option<()> {
        let grapple = &mut self.class_mut()?.grapple;
        grapple.anim = anim;
        grapple.phase = 1;
        grapple.stage = 0;
        grapple.delay = 0;
        Some(())
    }
}

#[cfg(any(test, feature = "test-support"))]
impl ParasiteState {
    pub(crate) fn grapple_timers_for_test(&self) -> (CdTimer, CdTimer) {
        (self.suppression, self.damage)
    }

    pub(crate) fn grapple_progress_for_test(&self) -> (i32, i32, i32, bool) {
        let progress = &self.grapple;
        (
            progress.phase,
            progress.stage,
            progress.delay,
            progress.invalidated,
        )
    }
}

impl Simulation {
    /// [`reset_parasite_grapple`] on the world's owners, for callers that hold the world.
    pub(crate) fn reset_parasite_grapple(&mut self, owner: u64, rules: &RuleSet) {
        reset_parasite_grapple(
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &self.building_upgrade_art_names,
            &mut self.terrain_objects,
            &self.ore_growth_config,
            &mut self.ore_growth_state,
            &self.session,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.fog,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &mut self.projectiles,
            &mut self.waves,
            &mut self.expiry_listeners,
            &mut self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            &mut self.map.overlay_grid,
            &mut self.map.smudge_grid,
            &mut self.dirty_cells,
            &self.power_states,
            &mut self.alpha_shapes,
            owner,
            rules,
        )
    }
}

/// Shared AttachTo/ExitUnit/grapple cleanup. Delete broadcasts expiry before
/// the held pointer and invalidation latch clear (62A7E0..62A84B).
pub(crate) fn reset_parasite_grapple(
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
    owner: u64,
    rules: &RuleSet,
) {
    let anim = substrate
        .entities
        .get_mut(owner)
        .and_then(|entity| entity.parasite.class_mut())
        .and_then(|state| {
            state.grapple.phase = 0;
            state.grapple.stage = 0;
            state.grapple.delay = 0;
            state.grapple.anim
        });
    if let Some(anim) = anim {
        destroy_anim_with_context(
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
            anim,
            rules,
        );
    }
    if let Some(state) = substrate
        .entities
        .get_mut(owner)
        .and_then(|entity| entity.parasite.class_mut())
    {
        state.grapple = Default::default();
    }
}

impl Simulation {
    /// Helper629720: only a stage advance writes the Anim frame/timer.
    /// Reaching stage10 returns before writing; the new phase gets its own
    /// immediate helper visit in the caller.
    fn advance_grapple_stage(
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        owner: u64,
        victim: u64,
    ) -> bool {
        let facing = substrate.entities.get(victim).map_or(0, |entity| {
            entity.body_facing_current(session.binary_frame())
        });
        let Some(state) = substrate
            .entities
            .get_mut(owner)
            .and_then(|entity| entity.parasite.class_mut())
        else {
            return false;
        };
        let (base, cadence) = match state.grapple.phase {
            0 | 1 => (0, 3),
            2 => (80, 4),
            _ => (160, 4),
        };
        state.grapple.delay = state.grapple.delay.wrapping_add(1);
        if state.grapple.delay < cadence {
            return false;
        }
        state.grapple.delay = 0;
        state.grapple.stage = state.grapple.stage.wrapping_add(1);
        if state.grapple.stage >= 10 {
            return true;
        }
        let frame = base + i32::from(dir_from_facing16(facing)) * 10 + state.grapple.stage;
        if let Some(anim) = state.grapple.anim {
            Self::set_anim_manual_frame(session, substrate, anim, frame, 128);
        }
        false
    }
}

fn start_grapple_roll(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    owner: u64,
    victim: u64,
    origin: AnimWorldCoord,
    rules: &RuleSet,
) {
    let choice = rng.next_range_i32_inclusive(0, 1);
    if let Some(state) = substrate
        .entities
        .get_mut(owner)
        .and_then(|entity| entity.parasite.class_mut())
    {
        state.grapple.phase = if choice == 0 { 3 } else { 2 };
        state.grapple.stage = 0;
        state.grapple.delay = 0;
    }
    crate::sim::world::Simulation::advance_grapple_stage(session, &mut *substrate, owner, victim);
    grapple_wakes(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        victim,
        origin,
        rules,
    );
}

impl Simulation {
    pub(super) fn parasite_grapple(
        &mut self,
        owner: u64,
        victim: u64,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(source) = self.substrate.entities.get(owner) else {
            return;
        };
        let Some(kind) = self.object_type(source.type_ref(), rules) else {
            return;
        };
        let Some(weapon) = weapon_zero(rules, kind, source.veterancy.rank()) else {
            return;
        };
        let Some(warhead_name) = weapon.warhead.as_deref() else {
            return;
        };
        let Some(warhead) = rules.weapon_warhead(weapon) else {
            return;
        };
        let Some(target) = self.substrate.entities.get(victim) else {
            return;
        };
        let origin = ground_pose::position_world_coord(&target.position);
        let origin = AnimWorldCoord {
            x: origin.x,
            y: origin.y,
            z: origin.z,
        };
        //62983A: a present unsuitable Cell releases. MapClass's shared dummy
        // is present too; only an absent map in a component fixture skips it.
        if self.map.resolved_terrain.as_ref().is_some_and(|terrain| {
            !terrain.native_cell_is_water_set_tile(
                terrain.native_cell_identity((
                    target.position.rx() as i16,
                    target.position.ry() as i16,
                )),
            )
        }) {
            self.parasite_exit_unit(owner, rules, effects);
            if let Some(source) = self.substrate.entities.get_mut(owner) {
                source.parasite.end_paralysis(self.session.binary_frame());
            }
            return;
        }
        self.substrate
            .entities
            .get_mut(victim)
            .unwrap()
            .parasite
            .paralysis = CdTimer::started(self.session.binary_frame() as i32, warhead.paralyzes);
        let phase = self
            .substrate
            .entities
            .get(owner)
            .unwrap()
            .parasite
            .class()
            .unwrap()
            .grapple
            .phase;
        match phase {
            0 => {
                self.substrate.write_grapple_roll(victim, SimFixed::ZERO);
                let name = crate::rules::effect_asset_catalog::SQUID_GRAPPLE_ANIM;
                // Lookup-only427CB0, not a factory creating an unknown type.
                let anim = if rules.anim_type_names.contains(name) {
                    let type_id = self.interner.intern(name);
                    let (rx, ry, sx, sy, z) = origin.to_cell_sub_z();
                    let descriptor = AnimClassSpawnDescriptor {
                        draw_flags: 0x600,
                        ..AnimClassSpawnDescriptor::new(type_id, rx, ry, sx, sy, z)
                    };
                    spawn_anim_at_world(
                        self.object_placement_scope_depth(),
                        &mut self.substrate,
                        &mut self.interner,
                        &mut self.terrain_objects,
                        &self.ore_growth_config,
                        &mut self.ore_growth_state,
                        &self.session,
                        &mut self.scenario_rng,
                        &mut self.native_unique_ids,
                        &mut self.lifecycle_test_events,
                        &mut self.sound_events,
                        &mut self.projectiles,
                        &mut self.waves,
                        &mut self.map.resolved_terrain,
                        &self.map.shared_cell_dummy,
                        &mut self.map.overlay_grid,
                        &mut self.map.smudge_grid,
                        &mut self.dirty_cells,
                        &mut self.alpha_shapes,
                        rules,
                        descriptor,
                        origin,
                    )
                    .ok()
                } else {
                    None
                };
                self.substrate
                    .entities
                    .begin_parasite_grapple(owner, anim)
                    .unwrap();
                Self::advance_grapple_stage(&self.session, &mut self.substrate, owner, victim);
            }
            1 => {
                if Self::advance_grapple_stage(&self.session, &mut self.substrate, owner, victim) {
                    start_grapple_roll(
                        self.object_placement_scope_depth(),
                        &mut self.substrate,
                        &mut self.interner,
                        &mut self.terrain_objects,
                        &self.ore_growth_config,
                        &mut self.ore_growth_state,
                        &self.session,
                        &mut self.scenario_rng,
                        &mut self.native_unique_ids,
                        &mut self.lifecycle_test_events,
                        &mut self.sound_events,
                        &mut self.projectiles,
                        &mut self.waves,
                        &mut self.map.resolved_terrain,
                        &self.map.shared_cell_dummy,
                        &mut self.map.overlay_grid,
                        &mut self.map.smudge_grid,
                        &mut self.dirty_cells,
                        &mut self.alpha_shapes,
                        owner,
                        victim,
                        origin,
                        rules,
                    );
                }
            }
            2 | 3 => {
                if Self::advance_grapple_stage(&self.session, &mut self.substrate, owner, victim) {
                    let state = self
                        .substrate
                        .entities
                        .get_mut(owner)
                        .unwrap()
                        .parasite
                        .class_mut()
                        .unwrap();
                    state.grapple.phase = 4;
                    state.grapple.stage = 0;
                    state.grapple.delay = 0;
                    Self::advance_grapple_stage(&self.session, &mut self.substrate, owner, victim);
                }
                let state = &self
                    .substrate
                    .entities
                    .get(owner)
                    .unwrap()
                    .parasite
                    .class()
                    .unwrap()
                    .grapple;
                self.substrate
                    .write_grapple_roll(victim, grapple_roll(state.stage, phase == 2));
            }
            4 => {
                self.substrate.write_grapple_roll(victim, SimFixed::ZERO);
                grapple_splashes(
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &mut self.interner,
                    &mut self.terrain_objects,
                    &self.ore_growth_config,
                    &mut self.ore_growth_state,
                    &self.session,
                    &mut self.scenario_rng,
                    &mut self.native_unique_ids,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &mut self.projectiles,
                    &mut self.waves,
                    &mut self.map.resolved_terrain,
                    &self.map.shared_cell_dummy,
                    &mut self.map.overlay_grid,
                    &mut self.map.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.alpha_shapes,
                    victim,
                    origin,
                    rules,
                );
                if warhead.culling
                    && grapple_cull_admitted(
                        &self.substrate.entities,
                        &self.interner,
                        &mut self.scenario_rng,
                        owner,
                        victim,
                        warhead,
                        rules,
                    )
                {
                    self.grapple_cull(owner, victim, rules, effects);
                    return;
                }
                let event = crate::sim::combat::EntityDamageEvent::direct_receiver(
                    victim,
                    weapon.damage,
                    0,
                    owner,
                    None,
                    self.interner.intern(warhead_name),
                    crate::sim::combat::ReceiverCallFlags {
                        ignore_defenses: false,
                        arg6: true,
                    },
                );
                self.commit_direct_damage_receiver(rules, registry, event, effects);
                if self
                    .substrate
                    .entities
                    .get(owner)
                    .and_then(|entity| entity.parasite.class())
                    .and_then(|state| state.victim)
                    == Some(victim)
                {
                    start_grapple_roll(
                        self.object_placement_scope_depth(),
                        &mut self.substrate,
                        &mut self.interner,
                        &mut self.terrain_objects,
                        &self.ore_growth_config,
                        &mut self.ore_growth_state,
                        &self.session,
                        &mut self.scenario_rng,
                        &mut self.native_unique_ids,
                        &mut self.lifecycle_test_events,
                        &mut self.sound_events,
                        &mut self.projectiles,
                        &mut self.waves,
                        &mut self.map.resolved_terrain,
                        &self.map.shared_cell_dummy,
                        &mut self.map.overlay_grid,
                        &mut self.map.smudge_grid,
                        &mut self.dirty_cells,
                        &mut self.alpha_shapes,
                        owner,
                        victim,
                        origin,
                        rules,
                    );
                } else {
                    reset_parasite_grapple(
                        self.object_placement_scope_depth(),
                        &mut self.substrate,
                        &mut self.interner,
                        &self.building_upgrade_art_names,
                        &mut self.terrain_objects,
                        &self.ore_growth_config,
                        &mut self.ore_growth_state,
                        &self.session,
                        &mut self.scenario_rng,
                        &mut self.native_unique_ids,
                        &mut self.fog,
                        &mut self.lifecycle_test_events,
                        &mut self.sound_events,
                        &mut self.projectiles,
                        &mut self.waves,
                        &mut self.expiry_listeners,
                        &mut self.map.resolved_terrain,
                        &self.map.shared_cell_dummy,
                        &mut self.map.overlay_grid,
                        &mut self.map.smudge_grid,
                        &mut self.dirty_cells,
                        &self.power_states,
                        &mut self.alpha_shapes,
                        owner,
                        rules,
                    );
                }
            }
            _ => self.parasite_exit_unit(owner, rules, effects),
        }
        //629D97: attachment/remap only when the Anim changes owner.
        let Some(anim) = self
            .substrate
            .entities
            .get(owner)
            .and_then(|entity| entity.parasite.class())
            .and_then(|state| state.grapple.anim)
        else {
            return;
        };
        if self
            .anim(anim)
            .is_some_and(|anim| anim.owner_entity() != Some(victim))
        {
            set_anim_owner_object(
                &mut self.substrate,
                &self.interner,
                &mut self.terrain_objects,
                self.map.resolved_terrain.as_ref(),
                anim,
                Some(victim),
                rules,
            );
            if let Some(source) = self.substrate.entities.get(owner) {
                self.substrate
                    .anims
                    .set_anim_house_remap(anim, source.owner());
            }
            // Original ParasiteUpdateSquidGrapple629DE5 copies Cell+10A
            // into Anim+FC only at this owner-change edge, not on later ticks.
            let cell = self
                .substrate
                .entities
                .get(victim)
                .map(|entity| (entity.position.rx(), entity.position.ry()));
            if let Some(cell) = cell {
                retain_anim_cell_light(&mut self.lighting_sources, anim, Some(cell));
            }
        }
    }
}

fn grapple_wakes(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    victim: u64,
    origin: AnimWorldCoord,
    rules: &RuleSet,
) {
    let facing = substrate
        .entities
        .get(victim)
        .unwrap()
        .body_facing_current(session.binary_frame());
    for _ in 0..3 {
        let offset = [
            rng.next_range_i32_inclusive(-180, 180),
            rng.next_range_i32_inclusive(-64, 64),
        ];
        let [x, y] = rotate_grapple_offset(facing, offset);
        let position = AnimWorldCoord {
            x: origin.x.wrapping_add(x),
            y: origin.y.wrapping_add(y),
            z: origin.z,
        };
        spawn_grapple_effect(
            object_placement_scope_depth,
            substrate,
            interner,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            rng,
            native_unique_ids_slot,
            lifecycle_test_events,
            sounds,
            projectiles,
            waves,
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            alpha_shapes,
            &rules.general.wake.name,
            position,
            0,
            0,
            rules,
        );
    }
}

fn grapple_splashes(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    victim: u64,
    origin: AnimWorldCoord,
    rules: &RuleSet,
) {
    let facing = substrate
        .entities
        .get(victim)
        .unwrap()
        .body_facing_current(session.binary_frame());
    for index in 0..3 {
        let lateral = if rng.next_range_i32_inclusive(0, 1) == 0 {
            64
        } else {
            -64
        };
        let [x, y] = rotate_grapple_offset(facing, [index * 128 - 128, lateral]);
        let selected =
            rng.next_range_i32_inclusive(0, rules.combat_damage.splash_list.len() as i32 - 1);
        if let Some(name) = rules.combat_damage.splash_list.get(selected as usize) {
            let position = AnimWorldCoord {
                x: origin.x.wrapping_add(x),
                y: origin.y.wrapping_add(y),
                z: origin.z,
            };
            spawn_grapple_effect(
                object_placement_scope_depth,
                substrate,
                interner,
                terrain_objects,
                ore_growth_config,
                ore_growth_state,
                session,
                rng,
                native_unique_ids_slot,
                lifecycle_test_events,
                sounds,
                projectiles,
                waves,
                resolved_terrain,
                shared_cell_dummy,
                overlay_grid,
                smudge_grid_slot,
                dirty_cells,
                alpha_shapes,
                name,
                position,
                2,
                -10,
                rules,
            );
        }
    }
}

fn spawn_grapple_effect(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    name: &str,
    position: AnimWorldCoord,
    delay: i32,
    z_adjust: i32,
    rules: &RuleSet,
) {
    let type_id = interner.intern(name);
    let (rx, ry, sx, sy, z) = position.to_cell_sub_z();
    let descriptor = AnimClassSpawnDescriptor {
        delay: delay as u16,
        draw_flags: 0x600,
        z_adjust,
        ..AnimClassSpawnDescriptor::new(type_id, rx, ry, sx, sy, z)
    };
    if let Err(error) = spawn_anim_at_world(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        descriptor,
        position,
    ) {
        log::debug!("grapple effect [{name}] did not construct: {error}");
    }
}

fn grapple_cull_admitted(
    entities: &EntityStore,
    interner: &StringInterner,
    rng: &mut SimRng,
    owner: u64,
    victim: u64,
    warhead: &crate::rules::warhead_type::WarheadType,
    rules: &RuleSet,
) -> bool {
    let Some(target) = entities.get(victim) else {
        return false;
    };
    let Some(kind) = interner.object_type(target.type_ref(), rules) else {
        return false;
    };
    // Ares ParasiteClass_UpdateSquiddy_Culling (10053AC0, hook 0x629BC0)
    // replaces the red/elite-at-yellow test with CanCull 10052590.
    let admitted = if rules.ares() {
        let (health, strength) = (target.health, kind.strength);
        let Some(veterancy) = entities.get(owner).map(|source| source.veterancy.raw()) else {
            return false;
        };
        crate::sim::combat::object_health::ares_can_cull(
            warhead,
            veterancy,
            health,
            strength,
            rules.general.condition_red,
            rules.general.condition_yellow,
            &mut *rng,
        )
    } else {
        match crate::sim::combat::health_category(
            target.health.current(),
            kind.strength,
            rules.general.condition_red,
            rules.general.condition_yellow,
        ) {
            0 => true,
            1 => entities.get(owner).is_some_and(|source| {
                super::super::veterancy::raw_is_elite(source.veterancy.raw())
            }),
            _ => false,
        }
    };
    admitted
}

impl Simulation {
    fn grapple_cull(
        &mut self,
        owner: u64,
        victim: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(source) = self.substrate.entities.get(owner) else {
            return;
        };
        let Some(source_type) = self.object_type(source.type_ref(), rules) else {
            return;
        };
        let Some(target) = self.substrate.entities.get(victim) else {
            return;
        };
        let Some(target_type) = self.object_type(target.type_ref(), rules) else {
            return;
        };
        let source_cost = cost_of(
            &self.interner,
            &self.houses,
            source.owner(),
            source_type,
            rules,
        );
        let target_cost = cost_of(
            &self.interner,
            &self.houses,
            target.owner(),
            target_type,
            rules,
        );
        // Ares 10053AC0 resumes past this experience block (0x629C5D) when
        // the victim's house counts the squid's house an ally (the owner
        // itself included), else at the block (0x629BF3).
        let gains = !rules.ares()
            || !self
                .house_alliances
                .is_allied(&self.interner, target.owner(), source.owner());
        if gains && source_type.trainable {
            self.substrate
                .entities
                .get_mut(owner)
                .unwrap()
                .veterancy
                .award_kill(
                    source_cost,
                    target_cost,
                    true,
                    rules.general.veteran_ratio,
                    rules.general.veteran_cap,
                );
        }
        self.parasite_exit_unit(owner, rules, effects);
        begin_living_ship_sinking(
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &mut self.interner,
            &self.session,
            &mut self.sound_events,
            &self.houses,
            victim,
            crate::sim::world::LivingSinkTrigger::ParasiteCull,
            rules,
        );
        self.apply_call_follow_ups(rules, effects);
        reset_parasite_grapple(
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &self.building_upgrade_art_names,
            &mut self.terrain_objects,
            &self.ore_growth_config,
            &mut self.ore_growth_state,
            &self.session,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.fog,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &mut self.projectiles,
            &mut self.waves,
            &mut self.expiry_listeners,
            &mut self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            &mut self.map.overlay_grid,
            &mut self.map.smudge_grid,
            &mut self.dirty_cells,
            &self.power_states,
            &mut self.alpha_shapes,
            owner,
            rules,
        );
        if let Some(source) = self.substrate.entities.get_mut(owner) {
            source.parasite.end_paralysis(self.session.binary_frame());
        }
    }
}

impl crate::sim::world::ObjectSubstrate {
    /// PointerExpired62A484..62A490, reached by Anim's dedicated subscribers.
    pub(crate) fn parasite_anim_pointer_expired(&mut self, owner: u64, expired: u64) {
        if let Some(state) = self
            .entities
            .get_mut(owner)
            .and_then(|entity| entity.parasite.class_mut())
            && state.grapple.anim == Some(expired)
        {
            state.grapple.anim = None;
            state.grapple.invalidated = true;
        }
    }
    fn write_grapple_roll(&mut self, victim: u64, angle: SimFixed) {
        if let Some(entity) = self.entities.get_mut(victim) {
            // Native Techno6F2EB0..6F2EC2 initializes these inline fields to zero.
            // Rust stores them sparsely until a producer first writes them;
            // an ordinary admitted ship has no crash-created component yet.
            entity.rocking_mut().set_angle_sideways(angle);
        }
    }
}

///629A1A..629A46: stage * sign * double7E8AF0, table-sin, float7EF8F8.
/// Native stores binary32; the existing deterministic RockingState retains
/// I16F16, so the roll is quantized by at most one fixed-point unit.
fn grapple_roll(stage: i32, negative: bool) -> SimFixed {
    let stage = if negative {
        stage.wrapping_neg()
    } else {
        stage
    };
    let angle = X::mul(
        X::load_i32(stage),
        X::load_f64(NativeF64Bits::from_bits(0x3fd4_1b2f_769c_f0e0)).unwrap(),
    );
    let angle = X::load_f64(X::store_f64(angle).unwrap()).unwrap();
    let value = X::mul(
        TrigTable::embedded().sin_from_table(angle),
        X::load_f32(NativeF32Bits::from_bits(0x3f49_0fdb)).unwrap(),
    );
    SimFixed::from_num(f32::from_bits(X::store_f32(value).unwrap().bits()))
}

///629E90 and629A73 share the facing and final truncation. Use the existing
/// native word-to-radians owner, then FCHS, and the shared table lookup owner.
fn rotate_grapple_offset(facing: u16, [x, y]: [i32; 2]) -> [i32; 2] {
    let angle =
        X::neg(X::load_f64(crate::util::direction_tables::radians_from_facing16(facing)).unwrap());
    let table = TrigTable::embedded();
    let sin = table.sin_from_table(angle);
    let cos = table.cos_from_table(angle);
    let x: X87Value = X::load_i32(x);
    let y: X87Value = X::load_i32(y);
    [
        X::ftol_i64(X::sub(X::mul(x, cos), X::mul(y, sin))).unwrap() as i32,
        X::ftol_i64(X::add(X::mul(x, sin), X::mul(y, cos))).unwrap() as i32,
    ]
}
