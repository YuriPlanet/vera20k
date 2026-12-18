//! Naval+Organic Parasite progression, original6297F0/629720/629E90.
//! This is part of the Parasite owner, not another relationship or damage store.

use super::*;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::anim_class::destroy_anim_with_context;
use crate::sim::anim_class::set_anim_owner_object;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::light_sources::{LightingSources, retain_anim_cell_light};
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
use crate::sim::world::SimSoundEvent;
use crate::sim::world::cost_of;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::util::fixed_math::SimFixed;
use crate::util::native_x87::{NativeF32Bits, NativeF64Bits, X87Chop53 as X, X87Value};
use crate::util::retail_trig::TrigTable;

/// Shared AttachTo/ExitUnit/grapple cleanup, for a caller without the world.
/// Delete broadcasts expiry before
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
    if let Some(anim) = reset_grapple_progress(&mut substrate.entities, owner) {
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
    clear_grapple(&mut substrate.entities, owner);
}

/// Put the grapple's phase, stage and delay back. Answers the held animation,
/// which the caller destroys before [`clear_grapple`].
pub(super) fn reset_grapple_progress(entities: &mut EntityStore, owner: u64) -> Option<u64> {
    let state = entities.get_mut(owner)?.parasite_class_mut()?;
    state.grapple_mut().reset_progress()
}

/// Clear the held pointer and the invalidation latch with the rest.
pub(super) fn clear_grapple(entities: &mut EntityStore, owner: u64) {
    if let Some(state) = entities
        .get_mut(owner)
        .and_then(|entity| entity.parasite_class_mut())
    {
        state.grapple_mut().clear_all();
    }
}

/// Helper629720: only a stage advance writes the Anim frame/timer.
/// Reaching stage10 returns before writing; the new phase gets its own
/// immediate helper visit in the caller.
fn advance_grapple_stage(
    session: &ScenarioSession,
    substrate: &mut ObjectSubstrate,
    owner: u64,
    victim: u64,
) -> bool {
    let facing = substrate
        .entities
        .body_facing_current(victim, session.binary_frame())
        .unwrap_or(0);
    let Some(state) = substrate
        .entities
        .get_mut(owner)
        .and_then(|entity| entity.parasite_class_mut())
    else {
        return false;
    };
    let (base, cadence) = match state.grapple().phase() {
        0 | 1 => (0, 3),
        2 => (80, 4),
        _ => (160, 4),
    };
    let Some((stage, anim)) = state.grapple_mut().step_cadence(cadence) else {
        return false;
    };
    if stage >= 10 {
        return true;
    }
    let frame = base + i32::from(dir_from_facing16(facing)) * 10 + stage;
    if let Some(anim) = anim {
        Simulation::set_anim_manual_frame(session, substrate, anim, frame, 128);
    }
    false
}

pub(super) fn start_grapple_roll(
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
        .and_then(|entity| entity.parasite_class_mut())
    {
        state
            .grapple_mut()
            .enter_phase(if choice == 0 { 3 } else { 2 });
    }
    advance_grapple_stage(session, substrate, owner, victim);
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

/// What a grapple visit's phase leaves for the class AI, which holds the
/// world.
pub(super) enum GrappleStep {
    Hold,
    /// Phase 0 makes the grapple's animation, if its warhead has one, then
    /// opens the grapple with it ([`open_grapple`]).
    Open(Option<AnimClassSpawnDescriptor>),
    /// The victim starts to roll ([`start_grapple_roll`]).
    Roll,
    /// The roll is over: splashes, then the cull or the squeeze.
    Squeeze,
    /// No phase of the grapple: it lets go.
    Release,
}

/// Where the grappled victim is, and whether that is ashore.
pub(super) fn grapple_site(
    entities: &EntityStore,
    terrain: Option<&ResolvedTerrainGrid>,
    victim: u64,
) -> Option<(AnimWorldCoord, bool)> {
    let target = entities.get(victim)?;
    let origin = ground_pose::position_world_coord(&target.position);
    let origin = AnimWorldCoord {
        x: origin.x,
        y: origin.y,
        z: origin.z,
    };
    //62983A: a present unsuitable Cell releases. MapClass's shared dummy
    // is present too; only an absent map in a component fixture skips it.
    let ashore = terrain.is_some_and(|terrain| {
        !terrain.native_cell_is_water_set_tile(
            terrain
                .native_cell_identity((target.position.rx() as i16, target.position.ry() as i16)),
        )
    });
    Some((origin, ashore))
}

/// Paralyze the victim and run the grapple's current phase, up to what the
/// world must do for it.
pub(super) fn grapple_step(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    session: &ScenarioSession,
    visit: &ParasiteVisit<'_>,
    origin: AnimWorldCoord,
    rules: &RuleSet,
) -> GrappleStep {
    let ParasiteVisit { owner, victim, .. } = *visit;
    substrate
        .entities
        .get_mut(victim)
        .unwrap()
        .parasite_mut()
        .arm_paralysis(session.binary_frame(), visit.warhead.paralyzes);
    let grapple = |substrate: &ObjectSubstrate| {
        let state = substrate.entities.get(owner).unwrap().parasite().class();
        let grapple = state.unwrap().grapple();
        (grapple.phase(), grapple.stage())
    };
    let (phase, _) = grapple(substrate);
    match phase {
        0 => {
            substrate.write_grapple_roll(victim, SimFixed::ZERO);
            // Phobos `ParasiteClass_AI_GrippleAnim` hooks gamemd
            // `ParasiteClass::UpdateSquidGrapple` (0x6297F0; hook at
            // 0x6298CC): the warhead's nullable animation, then
            // `[AudioVisual] Parasite.GrappleAnim`, then the stock SQDG.
            // Lookup-only 427CB0 (`findIndex`), not a factory creating an
            // unknown type.
            let name = rules.parasite_grapple_anim_for(visit.warhead);
            GrappleStep::Open(name.map(|name| anim_at(interner, name, origin)))
        }
        1 if advance_grapple_stage(session, substrate, owner, victim) => GrappleStep::Roll,
        1 => GrappleStep::Hold,
        2 | 3 => {
            if advance_grapple_stage(session, substrate, owner, victim) {
                let state = substrate.entities.get_mut(owner).unwrap();
                let state = state.parasite_class_mut().unwrap();
                state.grapple_mut().enter_phase(4);
                advance_grapple_stage(session, substrate, owner, victim);
            }
            let (_, stage) = grapple(substrate);
            substrate.write_grapple_roll(victim, grapple_roll(stage, phase == 2));
            GrappleStep::Hold
        }
        4 => {
            substrate.write_grapple_roll(victim, SimFixed::ZERO);
            GrappleStep::Squeeze
        }
        _ => GrappleStep::Release,
    }
}

/// Start phase 1 with the animation its maker spawned for it.
pub(super) fn open_grapple(
    substrate: &mut ObjectSubstrate,
    session: &ScenarioSession,
    owner: u64,
    victim: u64,
    anim: Option<u64>,
) {
    substrate
        .entities
        .begin_parasite_grapple(owner, anim)
        .unwrap();
    advance_grapple_stage(session, substrate, owner, victim);
}

/// Whether `owner` still holds `victim`.
pub(super) fn grapple_holds(entities: &EntityStore, owner: u64, victim: u64) -> bool {
    entities
        .get(owner)
        .and_then(|entity| entity.parasite().class())
        .and_then(|state| state.victim())
        == Some(victim)
}

/// A squid that let go can act at once.
pub(super) fn end_owner_paralysis(entities: &mut EntityStore, owner: u64, frame: u32) {
    if let Some(source) = entities.get_mut(owner) {
        source.parasite_mut().end_paralysis(frame);
    }
}

/// `0x00629D97`: attachment and remap only when the Anim changes owner.
pub(super) fn attach_grapple_anim(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    lighting_sources: &mut LightingSources,
    owner: u64,
    victim: u64,
    rules: &RuleSet,
) {
    let Some(anim) = substrate
        .entities
        .get(owner)
        .and_then(|entity| entity.parasite().class())
        .and_then(|state| state.grapple().anim())
    else {
        return;
    };
    if substrate
        .anims
        .get(anim)
        .is_none_or(|anim| anim.owner_entity() == Some(victim))
    {
        return;
    }
    set_anim_owner_object(
        substrate,
        interner,
        terrain_objects,
        terrain,
        anim,
        Some(victim),
        rules,
    );
    if let Some(source) = substrate.entities.get(owner) {
        substrate.anims.set_anim_house_remap(anim, source.owner());
    }
    // Original ParasiteUpdateSquidGrapple629DE5 copies Cell+10A
    // into Anim+FC only at this owner-change edge, not on later ticks.
    if let Some(victim) = substrate.entities.get(victim) {
        let cell = (victim.position.rx(), victim.position.ry());
        retain_anim_cell_light(lighting_sources, anim, Some(cell));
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
    // Phobos 0x629FA3 keeps the victim (`pThis` saved at 0x629E9B) and reads
    // `Wake_Grapple`, else `[General] Wake.Grapple`, else its `Wake`, else
    // `[General] Wake`.
    let (victim_slot, victim_entity) = substrate.entities.get_in_hot_slot(victim).unwrap();
    let wake_name = interner
        .object_type(victim_entity.type_ref(), rules)
        .map(|object| object.grapple_wake_name(rules).to_owned())
        .unwrap_or_else(|| rules.general.wake.name.clone());
    let facing = substrate
        .entities
        .body_facing_current_at(victim_slot, session.binary_frame());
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
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            alpha_shapes,
            &wake_name,
            position,
            0,
            0,
            rules,
            None,
        );
    }
}

pub(super) fn grapple_splashes(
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
        .body_facing_current(victim, session.binary_frame())
        .unwrap();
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
                None,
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
    houses: Option<&crate::sim::houses::Houses>,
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
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        descriptor,
        position,
        houses,
    ) {
        log::debug!("grapple effect [{name}] did not construct: {error}");
    }
}

pub(super) fn grapple_cull_admitted(
    entities: &EntityStore,
    interner: &StringInterner,
    rng: &mut SimRng,
    visit: &ParasiteVisit<'_>,
    rules: &RuleSet,
) -> bool {
    let ParasiteVisit {
        owner,
        victim,
        warhead,
        ..
    } = *visit;
    let Some((target, target_core)) = entities.get_with_core(victim) else {
        return false;
    };
    let target_health = target_core.health();
    let Some(kind) = interner.object_type(target.type_ref(), rules) else {
        return false;
    };
    // Ares ParasiteClass_UpdateSquiddy_Culling (10053AC0, hook 0x629BC0)
    // replaces the red/elite-at-yellow test with CanCull 10052590.
    let admitted = if rules.ares() {
        let (health, strength) = (target_health, kind.strength);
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
            target_health.current(),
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

/// How a squid's cull ends its victim, once it let go of it.
pub(super) struct GrappleCull {
    /// The stock `IsSinking=1` / Destroyed / Stun block.
    pub(super) sinks: bool,
    source_house: InternedId,
    victim_strength: i32,
}

impl GrappleCull {
    /// The cull's own half, before ExitUnit: the squid's kill experience and
    /// how its victim ends.
    pub(super) fn begin(
        entities: &mut EntityStore,
        interner: &StringInterner,
        houses: &Houses,
        alliances: &HouseAlliances,
        owner: u64,
        victim: u64,
        rules: &RuleSet,
    ) -> Option<Self> {
        let source = entities.get(owner)?;
        let source_type = interner.object_type(source.type_ref(), rules)?;
        let target = entities.get(victim)?;
        let target_type = interner.object_type(target.type_ref(), rules)?;
        let source_house = source.owner();
        let target_house = target.owner();
        let target_is_unit = target.category() == EntityCategory::Unit;
        let source_cost = cost_of(interner, houses, source_house, source_type, rules);
        let target_cost = cost_of(interner, houses, target_house, target_type, rules);
        // Ares 10053AC0 resumes past this experience block (0x629C5D) when
        // the victim's house counts the squid's house an ally (the owner
        // itself included), else at the block (0x629BF3).
        let gains = !rules.ares() || !alliances.is_allied(interner, target_house, source_house);
        if gains && source_type.trainable {
            entities.get_mut(owner).unwrap().veterancy.award_kill(
                source_cost,
                target_cost,
                true,
                rules.general.veteran_ratio,
                rules.general.veteran_cap,
            );
        }
        let sinks = if target_is_unit && rules.phobos() {
            target_type
                .sinkable_squid_grab()
                .unwrap_or(rules.general.sinkable_squid_grab)
        } else {
            // Phobos `Sinkable_SquidGrab` belongs to UnitTypeExt; a non-Unit
            // victim, or a game with Phobos off, keeps the stock
            // `IsSinking=1` / Destroyed / Stun block.
            true
        };
        Some(Self {
            sinks,
            source_house,
            victim_strength: target_type.strength,
        })
    }

    /// Phobos `0x629C67`, for a victim that does not sink directly:
    /// `ReceiveDamage(&Strength, 0, C4Warhead, pOwner, true, false,
    /// pOwner->Owner)`. The ordinary death receiver then applies
    /// `UnitTypeExt::Sinkable` and the Water/warp checks instead of forcing
    /// the living sink here.
    pub(super) fn damage_event(
        &self,
        interner: &mut StringInterner,
        owner: u64,
        victim: u64,
        rules: &RuleSet,
    ) -> EntityDamageEvent {
        EntityDamageEvent::direct_receiver(
            victim,
            self.victim_strength,
            0,
            owner,
            Some(self.source_house),
            interner.intern(&rules.bridge_warheads.c4_name),
            ReceiverCallFlags {
                ignore_defenses: true,
                arg6: false,
            },
        )
    }
}

impl crate::sim::world::ObjectSubstrate {
    /// PointerExpired62A484..62A490, reached by Anim's dedicated subscribers.
    pub(crate) fn parasite_anim_pointer_expired(&mut self, owner: u64, expired: u64) {
        if let Some(state) = self
            .entities
            .get_mut(owner)
            .and_then(|entity| entity.parasite_class_mut())
        {
            state.grapple_mut().expire_anim(expired);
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
