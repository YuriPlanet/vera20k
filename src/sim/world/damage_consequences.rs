//! Consuming delivery of receiver consequences at explicit world boundaries.
//!
//! VERA-internal ownership protocol, gamemd equivalent UNCHECKED. Callers own
//! live-object or remaining global delivery timing; this module does not choose
//! damage callbacks, radiation targets, death sounds, or shared object IDs.

use super::{FrameEffects, SimFireEvent, SimSoundEvent, Simulation, UninitContext};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::EffectAnims;
use crate::sim::anim_class::effect_anim_constructor;
use crate::sim::anim_class::spawn_anim_at_world_with_constructor;
use crate::sim::anim_class::spawn_combat_explosion_anim_with_z_adjust;
use crate::sim::anim_class::{AnimId, assign_combat_explosion_owner_house};
use crate::sim::combat::destruction_effects::admit_death_anim;
use crate::sim::combat::{DeathEffects, UnderAttackEvent};
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::WorldMap;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::sim_combat_commit::dispatch_unit_lost_events;
use crate::sim::world::sim_navigation_rebuild::finish_terrain_navigation_changes;
use crate::sim::world::sim_object_admission::admit_death_debris;

enum DamageDelivery {
    Immediate,
    Ordinary { fire_events: Vec<SimFireEvent> },
}

/// Pending work has one owner and is consumed once by its world commit.
#[must_use]
pub(crate) struct DamageConsequences {
    effects: DeathEffects,
    terrain_navigation_changed_cells: Vec<(u16, u16)>,
    delivery: DamageDelivery,
}

#[derive(Default)]
pub struct DamageCommitReceipt {
    pub(super) structure_destroyed: bool,
    pub(crate) bridge_state_changed: bool,
}

impl DamageCommitReceipt {
    /// Whether the damage changed a bridge's state: the trigger runtime's
    /// `BridgeStateChanged` is the caller's to publish.
    pub(crate) const fn bridge_state_changed(&self) -> bool {
        self.bridge_state_changed
    }

    /// A nested transaction already delivered its effects. Retain only its
    /// frame notifications in the outer transaction; never replay its work.
    pub(crate) fn retain_frame_notifications(self, effects: &mut DeathEffects) {
        effects.structure_destroyed |= self.structure_destroyed;
        effects.bridge_state_changed |= self.bridge_state_changed;
    }
}

impl DamageConsequences {
    #[cfg(test)]
    pub(super) fn finish_navigation(&mut self, cells: Vec<(u16, u16)>) {
        self.terrain_navigation_changed_cells = cells;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn effects(&self) -> &DeathEffects {
        &self.effects
    }

    /// Fold a combat fixture's tail detonations into this frame's effects.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn append_tail_for_test(
        &mut self,
        mut effects: DeathEffects,
        under_attack_events: Vec<UnderAttackEvent>,
    ) {
        effects.under_attack_events = under_attack_events;
        self.effects.append(effects);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn prepend_live_fire_events_for_test(&mut self, mut earlier: Vec<SimFireEvent>) {
        if let DamageDelivery::Ordinary { fire_events } = &mut self.delivery {
            earlier.append(fire_events);
            *fire_events = earlier;
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn fire_events(&self) -> &[SimFireEvent] {
        match &self.delivery {
            DamageDelivery::Ordinary { fire_events, .. } => fire_events,
            DamageDelivery::Immediate => &[],
        }
    }

    /// A damage transaction outside a shot's own visit. The physical death
    /// consequences already happened recursively in combat; the commit delivers
    /// the same lifecycle, presentation and terrain outputs without leaving an
    /// alternate zero-HP object registered for the next LogicClass visit.
    pub(crate) fn immediate(
        mut effects: DeathEffects,
        under_attack_events: Vec<UnderAttackEvent>,
        terrain_navigation_changed_cells: Vec<(u16, u16)>,
    ) -> Self {
        // The caller's ordered receiver pings are the existing delivery source.
        effects.under_attack_events = under_attack_events;
        Self {
            effects,
            terrain_navigation_changed_cells,
            delivery: DamageDelivery::Immediate,
        }
    }

    /// The receiver fixture's combat pass result, whose radiation and death
    /// sounds the pass already delivered.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn ordinary(
        mut effects: DeathEffects,
        under_attack_events: Vec<UnderAttackEvent>,
        terrain_navigation_changed_cells: Vec<(u16, u16)>,
        fire_events: Vec<SimFireEvent>,
    ) -> Self {
        // Disabled fixture sinks formerly discarded them; carrying the
        // accumulator whole must not replay those leftovers here.
        effects.rad_detonations.clear();
        effects.death_sounds.clear();
        Self::live_fire(
            effects,
            under_attack_events,
            terrain_navigation_changed_cells,
            fire_events,
        )
    }

    /// A shot committed inside its actor's Logic visit, its radiation and
    /// death sounds delivered with the same ordinary fire-event and effect
    /// delivery owner.
    pub(crate) fn live_fire(
        mut effects: DeathEffects,
        under_attack_events: Vec<UnderAttackEvent>,
        terrain_navigation_changed_cells: Vec<(u16, u16)>,
        fire_events: Vec<SimFireEvent>,
    ) -> Self {
        effects.under_attack_events = under_attack_events;
        Self {
            effects,
            terrain_navigation_changed_cells,
            delivery: DamageDelivery::Ordinary { fire_events },
        }
    }

    /// A visit that fires nothing: no consequences, but its commit still
    /// delivers the overlay grid's pending navigation receipts and the smudge
    /// grid's dirty cells, as [`Simulation::commit_fire_visit`]'s does. `None`
    /// with neither pending, as for most visits: there is nothing to commit.
    pub(super) fn no_fire(map: &WorldMap) -> Option<Self> {
        commit_work_pending(map.overlay_grid.as_ref(), map.smudge_grid.as_ref())
            .then(|| Self::live_fire(DeathEffects::default(), Vec::new(), Vec::new(), Vec::new()))
    }

    /// Whether every step of [`Self::commit`] would find its input empty. The
    /// effects are listed whole, so a new one needs a decision here; those
    /// bound to `_` are records no delivery reads.
    fn carries_nothing(&self) -> bool {
        let DeathEffects {
            despawned_ids: _,
            immediate_uninit_ids,
            structure_destroyed,
            explosion_effects,
            voxel_debris,
            combat_light_requests,
            bridge_state_changed,
            #[cfg(any(test, feature = "test-support"))]
                wall_mutations: _,
            #[cfg(any(test, feature = "test-support"))]
                cell_target_detaches: _,
            #[cfg(any(test, feature = "test-support"))]
            tiberium_reduction_requests,
            death_sounds,
            smudge_spawn_requests,
            rad_detonations,
            under_attack_events,
            unit_lost_events,
            #[cfg(any(test, feature = "test-support"))]
                receiver_stage_trace: _,
        } = &self.effects;
        #[cfg(any(test, feature = "test-support"))]
        if !tiberium_reduction_requests.is_empty() {
            return false;
        }
        immediate_uninit_ids.is_empty()
            && !structure_destroyed
            && explosion_effects.is_empty()
            && voxel_debris.is_empty()
            && combat_light_requests.is_empty()
            && !bridge_state_changed
            && death_sounds.is_empty()
            && smudge_spawn_requests.is_empty()
            && rad_detonations.is_empty()
            && under_attack_events.is_empty()
            && unit_lost_events.is_empty()
            && self.terrain_navigation_changed_cells.is_empty()
            && match &self.delivery {
                DamageDelivery::Immediate => true,
                DamageDelivery::Ordinary { fire_events } => fire_events.is_empty(),
            }
    }

    pub(crate) fn commit(
        self,
        world: &mut Simulation,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> DamageCommitReceipt {
        // A commit that carries nothing, with no navigation receipt or smudge
        // dirt pending, writes nothing (VERA-only, results unchanged).
        if self.carries_nothing()
            && !commit_work_pending(
                world.map.overlay_grid.as_ref(),
                world.map.smudge_grid.as_ref(),
            )
        {
            return DamageCommitReceipt::default();
        }
        let Self {
            mut effects,
            terrain_navigation_changed_cells,
            delivery,
        } = self;
        let ordinary = matches!(&delivery, DamageDelivery::Ordinary { .. });
        for &dead_id in &effects.immediate_uninit_ids {
            world.uninit_with_context(
                dead_id,
                UninitContext::new(rules).with_effects(frame_effects),
            );
        }

        // Apply_area_damage already completed its bridge callbacks before
        // returning to the caller's animation/cluster tail. Delivery carries
        // only the resulting frame notification, never deferred gameplay.
        let bridge_state_changed = effects.bridge_state_changed;
        #[cfg(any(test, feature = "test-support"))]
        debug_assert!(effects.tiberium_reduction_requests.is_empty());
        let mut light_deltas = Vec::new();
        for detonation in effects.rad_detonations.drain(..) {
            world.radiation.apply_detonation(
                detonation,
                world.session.binary_frame(),
                &world.session.theater(),
                rules,
                world.map.resolved_terrain.as_ref(),
                &mut light_deltas,
            );
        }
        world.lighting_sources.apply_radiation_deltas(light_deltas);

        finish_terrain_navigation_changes(
            world.playfield_bounds(),
            &world.substrate.entities,
            &world.interner,
            world.object_placement_scope.depth(),
            &mut world.map.zone_grid,
            &mut world.map.path_grid,
            &mut world.map.structure_navigation_cells,
            world.map.resolved_terrain.as_ref(),
            world.map.bridge_state.as_ref(),
            &mut world.map.overlay_grid,
            &mut world.dirty_cells,
            rules,
            &terrain_navigation_changed_cells,
        );

        admit_death_debris(
            &mut world.substrate,
            &world.interner,
            &mut world.terrain_objects,
            &mut world.native_unique_ids,
            &mut world.lifecycle_test_events,
            &mut world.projectiles,
            &world.map.resolved_terrain,
            &mut world.alpha_shapes,
            std::mem::take(&mut effects.voxel_debris),
            rules,
        );
        // Explicit callback-disabled fixtures retain their effect packets;
        // production death producers already admitted each birth inline.
        // Remaining effects are `AnimClass` instances, not legacy world effects: only the real
        // constructor reaches `AnimClass::Start @ 0x00424CE0`, which is what
        // plays the art type's `Report=`/`StartSound=`, and only the real
        // AnimType carries its `Translucent=` and `Rate=`.
        for fx in std::mem::take(&mut effects.explosion_effects) {
            admit_explosion_effect(
                world.object_placement_scope_depth(),
                &mut world.substrate,
                &mut world.interner,
                &mut world.terrain_objects,
                &world.ore_growth_config,
                &mut world.ore_growth_state,
                &world.session,
                &mut world.scenario_rng,
                &mut world.native_unique_ids,
                &mut world.lifecycle_test_events,
                &mut world.sound_events,
                &mut world.projectiles,
                &mut world.houses,
                &world.effect_anims,
                &mut world.map.resolved_terrain,
                &world.map.shared_cell_dummy,
                &mut world.map.overlay_grid,
                &mut world.map.smudge_grid,
                &mut world.dirty_cells,
                &mut world.alpha_shapes,
                rules,
                fx,
            );
        }
        // A channel is written only for a fact it takes (`util::forked`).
        if !effects.combat_light_requests.is_empty() {
            world
                .combat_light_requests
                .emit_all(effects.combat_light_requests.drain(..));
        }
        // RevealOnFire only lifts the shooter's shroud above. gamemd reaches
        // `CreateRadarEvent @ 0x0065FA70` from no weapon-fire path: its 24
        // constant-type call sites never pass type 0 (the 25th,
        // `TriggerAction::Execute`, takes its type from map data), and the one
        // in `BulletClass::AI` (`0x00467EA7`) is the silent type 13 of the
        // `NUKE` payload (`sim::superweapon::nuke::impact`).
        if let DamageDelivery::Ordinary { fire_events, .. } = delivery
            && !fire_events.is_empty()
        {
            world.fire_events.emit_all(fire_events);
        }
        for (die_sound_id, location) in effects.death_sounds.drain(..) {
            world.sound_events.emit(SimSoundEvent::EntityDied {
                die_sound_id,
                world: location,
            });
        }
        Simulation::dispatch_under_attack_events(
            &world.interner,
            &world.session,
            &world.house_alliances,
            &mut world.sound_events,
            &world.houses,
            &effects.under_attack_events,
            rules,
        );
        dispatch_unit_lost_events(
            &mut world.interner,
            &world.session,
            &mut world.sound_events,
            &world.houses,
            &effects.unit_lost_events,
        );
        debug_assert!(effects.smudge_spawn_requests.is_empty());
        if ordinary {
            Simulation::flush_smudge_dirty(&mut world.map.smudge_grid, &mut world.dirty_cells);
        }
        // Every commit tells the frame's end what it changed, as the receipt
        // tells a caller that threads it: a note's commit has no caller to
        // read the receipt. The cells themselves are already published:
        // Mark(REMOVE) recalculates a building's cells (`unmark_entity_remove`)
        // and each bridge driver publishes its own.
        if effects.structure_destroyed {
            world.navigation_requests.structure_left();
        }
        if bridge_state_changed {
            world.navigation_requests.bridge_changed();
        }
        DamageCommitReceipt {
            structure_destroyed: effects.structure_destroyed,
            bridge_state_changed,
        }
    }
}

/// Whether a commit that carries nothing still has work: every commit
/// publishes the overlay grid's pending navigation receipts, and an
/// ordinary one the smudge grid's dirty cells.
fn commit_work_pending(overlays: Option<&OverlayGrid>, smudge_grid: Option<&SmudgeGrid>) -> bool {
    overlays.is_some_and(|grid| grid.has_synchronous_navigation_cells())
        || smudge_grid.is_some_and(|grid| grid.has_dirty())
}

/// Result of [`admit_explosion_effect`]: the constructed ordinary animation,
/// when one was admitted. Deliberately not `#[must_use]`: most call sites only
/// need the admission side effect.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ExplosionAdmission {
    pub anim: Option<AnimId>,
}

/// One constructor authority for immediate native tails and deferred receiver
/// packets. Bullet469C40 calls this before its next Cluster draw469057.
pub(crate) fn admit_explosion_effect(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    houses: &mut Houses,
    effect_anims: &EffectAnims,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    fx: crate::sim::combat::ExplosionEffect,
) -> ExplosionAdmission {
    match fx.death {
        Some(spawn) => {
            admit_death_anim(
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
                houses,
                resolved_terrain,
                shared_cell_dummy,
                overlay_grid,
                smudge_grid_slot,
                dirty_cells,
                alpha_shapes,
                rules,
                fx.shp_name,
                spawn,
            );
            ExplosionAdmission::default()
        }
        None => {
            let anim = spawn_combat_explosion_anim_with_z_adjust(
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
                &*houses,
                effect_anims,
                resolved_terrain,
                shared_cell_dummy,
                overlay_grid,
                smudge_grid_slot,
                dirty_cells,
                alpha_shapes,
                rules,
                fx.shp_name,
                fx.rx,
                fx.ry,
                fx.sub_x,
                fx.sub_y,
                fx.z,
                fx.world_z,
                fx.z_adjust,
                fx.owner_house,
                false, // The impact packet keeps no hold on its anim.
            );
            if let (Some(id), Some(creator)) = (anim, fx.kratos_creator) {
                substrate.set_anim_kratos_creator(id, Some(creator));
            }
            // Phobos `SetInvoker(pOwner)` for AnimList/SplashList animations:
            // the invoker House is the firing Techno's owner at that moment.
            if rules.phobos()
                && let (Some(id), Some(invoker)) = (anim, fx.invoker)
                && let Some(house) = substrate.entities.get(invoker).map(|entity| entity.owner())
            {
                substrate.set_anim_invoker(id, Some(invoker), Some(house));
            }
            ExplosionAdmission { anim }
        }
    }
}

/// The world fields needed to admit and own one combat explosion animation.
/// Bundled so the Phobos Bullet animation tail can construct an animation and
/// then resolve its owner House between constructor and next scatter draws.
pub(crate) struct ExplosionAdmissionContext<'a> {
    pub object_placement_scope_depth: u32,
    pub substrate: &'a mut ObjectSubstrate,
    pub interner: &'a mut StringInterner,
    pub terrain_objects: &'a mut TerrainObjectStore,
    pub ore_growth_config: &'a OreGrowthConfig,
    pub ore_growth_state: &'a mut OreGrowthState,
    pub session: &'a ScenarioSession,
    pub rng: &'a mut SimRng,
    pub native_unique_ids_slot: &'a mut Option<NativeUniqueIdCursor>,
    pub lifecycle_test_events: &'a mut LifecycleTestEvents,
    pub sounds: &'a mut FrameChannel<SimSoundEvent>,
    pub projectiles: &'a mut ProjectileStore,
    pub warhead_anim_runtime: &'a mut crate::sim::world::gated::WarheadAnimRuntime,
    pub houses: &'a mut Houses,
    pub effect_anims: &'a EffectAnims,
    pub resolved_terrain: &'a mut Option<ResolvedTerrainGrid>,
    pub shared_cell_dummy: &'a SharedCellDummy,
    pub overlay_grid: &'a mut Option<OverlayGrid>,
    pub smudge_grid_slot: &'a mut Option<SmudgeGrid>,
    pub dirty_cells: &'a mut DirtyCells,
    pub alpha_shapes: &'a mut AlphaShapes,
    pub rules: &'a RuleSet,
    /// Kratos `SetAnimOwner(pAnim, pBullet)`: the bullet's retained source
    /// house for the animation this detonation constructs.
    pub kratos_owner_house: Option<InternedId>,
    /// Kratos `SetAnimCreater(pAnim, pBullet)`: the living firing Techno.
    pub kratos_creator: Option<u64>,
}

impl ExplosionAdmissionContext<'_> {
    pub(crate) fn admit(&mut self, fx: crate::sim::combat::ExplosionEffect) -> ExplosionAdmission {
        admit_explosion_effect(
            self.object_placement_scope_depth,
            &mut *self.substrate,
            &mut *self.interner,
            &mut *self.terrain_objects,
            self.ore_growth_config,
            &mut *self.ore_growth_state,
            self.session,
            &mut *self.rng,
            &mut *self.native_unique_ids_slot,
            &mut *self.lifecycle_test_events,
            &mut *self.sounds,
            &mut *self.projectiles,
            &mut *self.houses,
            self.effect_anims,
            &mut *self.resolved_terrain,
            self.shared_cell_dummy,
            &mut *self.overlay_grid,
            &mut *self.smudge_grid_slot,
            &mut *self.dirty_cells,
            &mut *self.alpha_shapes,
            self.rules,
            fx,
        )
    }

    /// Phobos `0x469C46`: construction precedes `SetAnimOwnerHouseKind`, so
    /// apply the already-selected owner (and its LightConvert remap) to the
    /// constructed animation rather than baking it into the constructor.
    pub(crate) fn apply_anim_owner_house(
        &mut self,
        type_name: InternedId,
        animation: Option<AnimId>,
        owner_house: Option<InternedId>,
    ) {
        let (Some(animation), Some(owner_house)) = (animation, owner_house) else {
            return;
        };
        assign_combat_explosion_owner_house(
            &mut *self.substrate,
            &mut *self.interner,
            &*self.houses,
            self.rules,
            type_name,
            animation,
            owner_house,
        );
    }
}

/// `AnimClass` draw flags of a muzzle animation (`PUSH 0x600`, `0x006FF3B1`).
const MUZZLE_ANIM_DRAW_FLAGS: u32 = 0x600;

/// Construct one shot's muzzle animation, inside FireAt after GetROF.
///
/// gamemd-derived, the tail of `TechnoClass::Fire_At` (`0x006FF394..0x006FF43F`):
/// `AnimClass(type, &fireCoord, delay 0, loopCount 1, drawFlags 0x600,
/// zAdjust 0, reverse 0)` at `0x006FF3C2`. A building firer (`WhatAmI == 6`)
/// then stores the anim's `ZAdjust` (`+0x100`); every other firer becomes the
/// anim's owner through `AnimClass::SetOwnerObject @ 0x00424B50`, so the flash
/// rides a moving or airborne firer. Weapon `Anim=` and occupant
/// `OccupantAnim=` flashes are this one block; the type is chosen by
/// `fire_coord::muzzle_anim_name`.
///
/// An art type that never bound constructs nothing, as elsewhere in the store.
///
pub(crate) fn admit_muzzle_anim(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    effect_anims: &EffectAnims,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    event: &SimFireEvent,
    houses: Option<&crate::sim::houses::Houses>,
) {
    let Some(type_name) = event.muzzle_anim else {
        return;
    };
    // Phobos `0x6FF42B` (`Ext/Anim/Hooks.cpp:724-744`): a weapon with
    // `Anim=` whose `Anim.Update=` resolves on (`[WeaponType] Anim.Update`,
    // else `[AudioVisual] FiringAnim.Update`; only under the Phobos switch)
    // arms firing-anim tracking on the fresh anim. The hook replaces the
    // `WhatAmI == 6` check at `0x6FF432..0x6FF437`, so the tail's
    // `SetOwnerObject` (`0x6FF43A`) then runs for a building firer too.
    let track_firing_anim = interner
        .weapon_type(event.weapon_id, rules)
        .is_some_and(|weapon| {
            !weapon.anim.is_empty()
                && weapon.anim_update(rules.phobos(), rules.phobos_globals.firing_anim_update)
        });
    let coord = crate::sim::anim_class::AnimWorldCoord {
        x: event.fire_coord.x,
        y: event.fire_coord.y,
        z: event.fire_coord.z,
    };
    let is_building = event.firer_category == EntityCategory::Structure;
    let (rx, ry, sub_x, sub_y, level) = coord.to_cell_sub_z();
    let descriptor = crate::sim::components::AnimClassSpawnDescriptor {
        delay: 0,
        loop_count: 1,
        draw_flags: MUZZLE_ANIM_DRAW_FLAGS,
        z_adjust: if is_building {
            crate::sim::combat::fire_coord::building_muzzle_z_adjust(
                event.fire_offset_y,
                event.occupied_building,
            )
        } else {
            0
        },
        reverse: false,
        owner: (!is_building || track_firing_anim).then_some(event.attacker_id),
        ..crate::sim::components::AnimClassSpawnDescriptor::new(
            type_name, rx, ry, sub_x, sub_y, level,
        )
    };
    let constructor = effect_anim_constructor(&*interner, effect_anims, rules, type_name);
    match spawn_anim_at_world_with_constructor(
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
        coord,
        constructor,
        houses,
    ) {
        Ok(anim_id) => {
            if track_firing_anim {
                // `CurrentBurstIndex` at the hook: Fire_At already stored
                // this shot's burst remainder (`0x006FF2C5`).
                let burst_index = substrate
                    .entities
                    .get(event.attacker_id)
                    .map_or(0, |attacker| attacker.seldom.weapon_burst.index());
                if let Some(anim) = substrate.anims.get_mut(anim_id) {
                    anim.track_firing_anim(event.weapon_id, event.weapon_index, burst_index);
                }
            }
        }
        Err(error) => log::debug!(
            "muzzle anim [{}] did not construct: {error}",
            interner.resolve(type_name)
        ),
    }
}

#[cfg(all(test, tests_sim_world_c_o))]
mod muzzle_anim_tests {
    use super::*;
    use crate::rules::art_data::ArtRegistry;
    use crate::rules::ini_parser::IniFile;

    use crate::sim::anim_class::{AnimId, AnimWorldCoord};
    use crate::sim::combat::Health;
    use crate::sim::combat::fire_coord::{FireSource, fire_coordinate};
    use crate::sim::game_entity::GameEntity;
    use crate::sim::movement::FacingClass;
    use crate::sim::projectile::ProjectileCoord;
    use crate::sim::touch_log::Touched;
    use crate::sim::world::FrameEffects;
    use crate::sim::world::display_layers::DisplayLayer;

    fn fixture(category: EntityCategory) -> (Simulation, RuleSet, u64) {
        let mut rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=TANK\n[BuildingTypes]\n0=TOWER\n[TANK]\nStrength=100\n[TOWER]\nStrength=100\n",
        ))
        .expect("rules");
        // FLASH is a presentation anim; Scorch= keeps GUNFIRE an ordinary
        // one (its Middle never runs here).
        let mut art = ArtRegistry::from_ini(&IniFile::from_str(
            "[GUNFIRE]\nRate=900\nScorch=yes\n[FLASH]\nRate=900\n",
        ));
        art.bind_anim_frame_count_for_test("GUNFIRE", 6);
        art.bind_anim_frame_count_for_test("FLASH", 6);
        // Synthetic fixture supplies ART directly, without native read-admission replay.
        rules.install_art_fixture(art);

        let mut sim = Simulation::new();
        let owner = sim.interner.intern("A");
        let type_ref = sim
            .interner
            .intern(if category == EntityCategory::Structure {
                "TOWER"
            } else {
                "TANK"
            });
        let id = sim.substrate.allocate_stable_id();
        sim.substrate
            .entities
            .insert_pair(GameEntity::new_at_frame_zero_for_test(
                id,
                10,
                10,
                0,
                0,
                owner,
                Health::new(100),
                type_ref,
                category,
                0,
                5,
                false,
            ));
        (sim, rules, id)
    }

    fn shot(
        interner: &mut StringInterner,
        attacker_id: u64,
        category: EntityCategory,
    ) -> SimFireEvent {
        let mut event = SimFireEvent::for_test(attacker_id);
        event.firer_category = category;
        event.muzzle_anim = Some(interner.intern("GUNFIRE"));
        event.fire_coord = ProjectileCoord::new(10 * 256 + 200, 10 * 256 + 60, 105);
        event
    }

    /// Firer expiry425150 removes Display and clears ownership without
    /// converting stored relative coordinates. The hidden flash remains in
    /// storage until its own AI reaches Destroy. Native owner histories are
    /// preserved in tools/spatial_oracle/display_anim_owner.json.
    #[test]
    fn firer_expiry_hides_the_flash_without_converting_its_relative_coordinate() {
        let (mut sim, rules, tank) = fixture(EntityCategory::Unit);
        sim.reveal(tank);
        let event = shot(&mut sim.interner, tank, EntityCategory::Unit);
        admit_muzzle_anim(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &sim.effect_anims,
            &mut sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            &rules,
            &event,
            Some(&sim.houses),
        );
        let id = *sim.substrate.anims.iter().next().expect("muzzle anim").0;
        let relative = sim.anim(id).unwrap().world_coord();

        sim.uninit_with_rules(tank, &rules);

        let anim = sim.anim(id).expect("the anim is still stored this frame");
        assert_eq!(anim.owner_entity(), None, "the teardown detached it");
        assert!(
            anim.runtime().inactive,
            "native19B requests expiry on its next AI"
        );
        assert!(!sim.substrate.pending_delete.contains_object(&id));
        assert_eq!(
            crate::sim::anim_class::anim_absolute_coord(
                &sim.substrate.entities,
                &sim.substrate.anims,
                sim.map.resolved_terrain.as_ref(),
                id
            ),
            Some(relative),
            "expiry preserves the stored delta after clearing the owner"
        );
        assert_eq!(sim.substrate.display.layer_of(id), None);
    }

    /// A flash of a presentation type rides its firer outside Display and
    /// Logic, spends no unique id, leaves the firer's Object+84 alone and
    /// ends with the firer's UnInit.
    #[test]
    fn a_presentation_flash_rides_its_firer_outside_display_and_ends_with_it() {
        let (mut sim, rules, tank) = fixture(EntityCategory::Unit);
        crate::sim::anim_class::present_effect_anims(&mut sim.effect_anims);
        sim.reveal(tank);
        let unique_before =
            crate::sim::native_identity::next_native_runtime_id(&mut sim.native_unique_ids);
        let mut event = shot(&mut sim.interner, tank, EntityCategory::Unit);
        event.muzzle_anim = Some(sim.interner.intern("FLASH"));
        admit_muzzle_anim(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &sim.effect_anims,
            &mut sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            &rules,
            &event,
            Some(&sim.houses),
        );

        assert_eq!(
            sim.substrate.anims.iter().count(),
            0,
            "not in the Anim array"
        );
        let drawn: Vec<_> =
            crate::sim::anim_class::presentation_anims(&sim.substrate.anims).collect();
        assert_eq!(drawn.len(), 1);
        let (id, layer) = drawn[0];
        assert_eq!(
            layer,
            DisplayLayer::GROUND,
            "an attached anim draws in Ground"
        );
        assert_eq!(sim.substrate.display.layer_of(id), None);
        assert_eq!(sim.anim(id).unwrap().owner_entity(), Some(tank));
        assert!(!sim.substrate.entities.get(tank).unwrap().is_parachuted());
        assert_eq!(
            crate::sim::native_identity::next_native_runtime_id(&mut sim.native_unique_ids),
            unique_before + 1
        );
        assert!(!crate::sim::anim_class::presentation_anim_orphaned(
            &sim.substrate.entities,
            &sim.substrate.anims,
            id
        ));

        // A squid leaves the map as soon as its weapon fires. It stays
        // alive inside the target, but the directional launch art must end.
        let mut launched = sim.clone();
        launched.techno_limbo_with_rules(tank, &rules);
        let status = launched.substrate.entities.status(tank).unwrap();
        assert!(status.in_limbo() && status.is_object_alive());
        assert_eq!(launched.presentation_anims().count(), 0);
        assert_eq!(launched.anim(id).unwrap().owner_entity(), None);
        assert!(crate::sim::anim_class::presentation_anim_orphaned(
            &launched.substrate.entities,
            &launched.substrate.anims,
            id
        ));
        launched.reveal(tank);
        assert_eq!(launched.presentation_anims().count(), 0);
        assert_eq!(sim.presentation_anims().count(), 1);

        sim.uninit_with_rules(tank, &rules);
        assert!(crate::sim::anim_class::presentation_anim_orphaned(
            &sim.substrate.entities,
            &sim.substrate.anims,
            id
        ));
    }

    fn admit(sim: &mut Simulation, rules: &RuleSet, event: &SimFireEvent) {
        admit_muzzle_anim(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &sim.effect_anims,
            &mut sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            rules,
            event,
            Some(&sim.houses),
        );
    }

    /// FiringAnim.Update fixture: a `TANK` (Unit) or `TOWER` (Structure) whose
    /// `Primary=` and `Secondary=` are `GUNP`; `GUNP`'s `Anim=` names the
    /// eight direction anims `G0..G7`. `globals` opens the rules (`[General]`,
    /// `[AudioVisual]`) and `gunp` appends keys to the single `[GUNP]` section.
    fn firing_anim_fixture(
        category: EntityCategory,
        globals: &str,
        gunp: &str,
    ) -> (Simulation, RuleSet, u64) {
        let rules_ini = IniFile::from_str(&format!(
            "{globals}\
             [VehicleTypes]\n0=TANK\n[BuildingTypes]\n0=TOWER\n[WeaponTypes]\n0=GUNP\n\
             [TANK]\nImage=TANKART\nStrength=100\nTurret=no\nPrimary=GUNP\nSecondary=GUNP\n\
             [TOWER]\nImage=TOWERART\nStrength=100\nPrimary=GUNP\n\
             [GUNP]\nDamage=10\nROF=20\nRange=20\nProjectile=Shell\nWarhead=WH\n{gunp}\
             [Shell]\nROT=0\nInviso=no\n\
             [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
        ));
        let mut art_text = String::from(
            "[TANKART]\nPrimaryFireFLH=64,16,100\nSecondaryFireFLH=128,32,200\n\
             [TOWERART]\nPrimaryFireFLH=48,0,96\n",
        );
        for bucket in 0..8 {
            art_text.push_str(&format!("[G{bucket}]\nRate=900\nScorch=yes\n"));
        }
        let art_ini = IniFile::from_str(&art_text);
        let mut rules =
            RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini).expect("rules");
        let mut art = ArtRegistry::from_ini(&art_ini);
        for bucket in 0..8 {
            art.bind_anim_frame_count_for_test(&format!("G{bucket}"), 6);
        }
        rules.install_art_fixture(art);

        let mut sim = Simulation::new();
        let owner = sim.interner.intern("A");
        let type_ref = sim
            .interner
            .intern(if category == EntityCategory::Structure {
                "TOWER"
            } else {
                "TANK"
            });
        let id = sim.substrate.allocate_stable_id();
        sim.substrate
            .entities
            .insert_pair(GameEntity::new_at_frame_zero_for_test(
                id,
                10,
                10,
                0,
                0,
                owner,
                Health::new(100),
                type_ref,
                category,
                0,
                5,
                false,
            ));
        (sim, rules, id)
    }

    fn firing_event(sim: &mut Simulation, firer: u64, category: EntityCategory) -> SimFireEvent {
        let mut event = shot(&mut sim.interner, firer, category);
        event.muzzle_anim = Some(sim.interner.intern("G1"));
        event.weapon_id = sim.interner.intern("GUNP");
        event
    }

    fn anim_type_name(sim: &Simulation, id: AnimId) -> &str {
        sim.interner.resolve(sim.anim(id).unwrap().type_id())
    }

    /// Phobos `Anim.Update` (`Ext/Anim/Body.cpp:72-105`, hook `0x423B95`,
    /// attach hook `0x6FF42B`): a tracked muzzle flash switches to the weapon
    /// `Anim=` entry for the owner's new facing (`GetItemForDirection`'s
    /// eight-way bucket: 0x4000 is east, index 3) without resetting its
    /// progress, and returns to the owner's FLH using the `Fire_At` weapon
    /// index and burst remainder saved at the shot.
    #[test]
    fn firing_anim_update_follows_owner_facing_and_muzzle() {
        let (mut sim, rules, tank) = firing_anim_fixture(
            EntityCategory::Unit,
            "[General]\nPhobos=yes\n",
            "Anim=G0,G1,G2,G3,G4,G5,G6,G7\nAnim.Update=yes\n",
        );
        let mut event = firing_event(&mut sim, tank, EntityCategory::Unit);
        event.weapon_index = 1;
        sim.substrate
            .entities
            .get_mut(tank)
            .unwrap()
            .seldom
            .weapon_burst_mut_for_test()
            .advance();
        admit(&mut sim, &rules, &event);
        let id = *sim.substrate.anims.iter().next().expect("muzzle anim").0;
        assert_eq!(anim_type_name(&sim, id), "G1");
        assert_eq!(sim.anim(id).unwrap().owner_entity(), Some(tank));

        let expected = |sim: &Simulation, weapon_index: i32, burst_index: i32| -> AnimWorldCoord {
            let (owner, row) = sim.substrate.entities.get_with_hot(tank).unwrap();
            let obj = sim.interner.object_type(owner.type_ref(), &rules).unwrap();
            let source =
                FireSource::of_entity(owner, row.body_facing(), row.attack_target().target());
            let flh = fire_coordinate(
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                sim.map.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                &rules,
                &source,
                obj,
                weapon_index,
                burst_index,
                Default::default(),
            )
            .coord;
            let owner_coords = crate::sim::movement::ground_pose::object_get_coords(
                owner,
                false,
                sim.map.resolved_terrain.as_ref(),
            );
            AnimWorldCoord {
                x: flh.x.wrapping_sub(owner_coords.x),
                y: flh.y.wrapping_sub(owner_coords.y),
                z: flh.z.wrapping_sub(owner_coords.z),
            }
        };
        assert_ne!(
            expected(&sim, 0, 1),
            expected(&sim, 1, 1),
            "the secondary FLH differs from the primary FLH"
        );
        assert_ne!(
            expected(&sim, 1, 0),
            expected(&sim, 1, 1),
            "the burst remainder mirrors the FLH"
        );

        // LastCoords starts zeroed, so even the first visit moves the flame
        // to GetFLH(weapon index, burst remainder) - owner.
        sim.visit_anim(id, &rules, None, &mut FrameEffects::default())
            .unwrap();
        assert_eq!(sim.anim(id).unwrap().world_coord(), expected(&sim, 1, 1));
        assert_eq!(anim_type_name(&sim, id), "G1", "facing 0 did not change");

        let frame_before = sim.anim(id).unwrap().runtime().current_frame;
        *sim.substrate
            .entities
            .body_facing_mut_for_test(tank)
            .unwrap() = FacingClass::new(0x4000, 0);
        sim.visit_anim(id, &rules, None, &mut FrameEffects::default())
            .unwrap();
        assert_eq!(anim_type_name(&sim, id), "G3");
        assert_eq!(sim.anim(id).unwrap().runtime().current_frame, frame_before);
        assert_eq!(sim.anim(id).unwrap().world_coord(), expected(&sim, 1, 1));

        *sim.substrate
            .entities
            .body_facing_mut_for_test(tank)
            .unwrap() = FacingClass::new(0x8000, 0);
        sim.visit_anim(id, &rules, None, &mut FrameEffects::default())
            .unwrap();
        assert_eq!(anim_type_name(&sim, id), "G5");
        assert_eq!(sim.anim(id).unwrap().runtime().current_frame, frame_before);
    }

    /// Phobos `UpdateAsFiringAnim` stores `LastFacing` and swaps the type
    /// before asking the owner for `GetFLH`. An owner type missing from the
    /// rules skips only the position: the facing change still switches the
    /// animation type and records `LastFacing`, so the same facing does not
    /// run the type update again.
    #[test]
    fn firing_anim_update_follows_facing_when_the_owner_type_is_missing() {
        let (mut sim, rules, tank) = firing_anim_fixture(
            EntityCategory::Unit,
            "[General]\nPhobos=yes\n",
            "Anim=G0,G1,G2,G3,G4,G5,G6,G7\nAnim.Update=yes\n",
        );
        let event = firing_event(&mut sim, tank, EntityCategory::Unit);
        admit(&mut sim, &rules, &event);
        let id = *sim.substrate.anims.iter().next().expect("muzzle anim").0;
        let admitted = sim.anim(id).unwrap().world_coord();
        assert_eq!(anim_type_name(&sim, id), "G1");
        sim.take_looks();

        sim.substrate
            .entities
            .get_mut(tank)
            .unwrap()
            .set_type_ref_for_test(sim.interner.intern("GHOST"));
        *sim.substrate
            .entities
            .body_facing_mut_for_test(tank)
            .unwrap() = FacingClass::new(0x4000, 0);
        sim.visit_anim(id, &rules, None, &mut FrameEffects::default())
            .unwrap();
        assert_eq!(
            anim_type_name(&sim, id),
            "G3",
            "the facing type update does not need the owner's type"
        );
        assert_eq!(
            sim.anim(id).unwrap().world_coord(),
            admitted,
            "no GetFLH without an owner type: the position stays as admitted"
        );
        assert_ne!(
            sim.take_looks().anims,
            Touched::Ids(Vec::new()),
            "the type change is a new look"
        );

        // LastFacing is 0x4000 now: the same facing asks for no new type.
        sim.visit_anim(id, &rules, None, &mut FrameEffects::default())
            .unwrap();
        assert_eq!(anim_type_name(&sim, id), "G3");
        assert_eq!(sim.anim(id).unwrap().world_coord(), admitted);
        assert!(
            matches!(sim.take_looks().anims, Touched::Ids(ids) if ids.is_empty()),
            "LastFacing was stored: no repeated type update at the same facing"
        );
    }

    /// `[AudioVisual] FiringAnim.Update=yes` alone arms tracking (the weapon
    /// inherits it), and a tracked building firer's flash is attached to the
    /// building: the `0x6FF42B` hook replaces the `WhatAmI == 6` branch that
    /// kept a building flash unattached. The tracked building flash follows
    /// the building's facing with `BuildingClass::GetFLH`.
    #[test]
    fn firing_anim_update_inherits_global_and_attaches_building_flashes() {
        let (mut sim, rules, tower) = firing_anim_fixture(
            EntityCategory::Structure,
            "[General]\nPhobos=yes\n[AudioVisual]\nFiringAnim.Update=yes\n",
            "Anim=G0,G1,G2,G3,G4,G5,G6,G7\n",
        );
        let event = firing_event(&mut sim, tower, EntityCategory::Structure);
        admit(&mut sim, &rules, &event);
        let id = *sim.substrate.anims.iter().next().expect("muzzle anim").0;
        assert_eq!(
            sim.anim(id).unwrap().owner_entity(),
            Some(tower),
            "a tracked building firer keeps SetOwnerObject"
        );

        *sim.substrate
            .entities
            .body_facing_mut_for_test(tower)
            .unwrap() = FacingClass::new(0x8000, 0);
        sim.visit_anim(id, &rules, None, &mut FrameEffects::default())
            .unwrap();
        assert_eq!(anim_type_name(&sim, id), "G5");
        assert_eq!(sim.anim(id).unwrap().owner_entity(), Some(tower));
    }

    /// Without the switch — Phobos off (`[General] Phobos=no` even with the
    /// keys written), `[AudioVisual] FiringAnim.Update` unset, or the weapon's
    /// own `Anim.Update=no` — the flash stays stock: a building's is not
    /// attached, and an attached unit flash keeps its type and coordinate
    /// through a facing change.
    #[test]
    fn firing_anim_update_stays_off_below_the_switch() {
        let cases = [
            (
                "[General]\nPhobos=no\n[AudioVisual]\nFiringAnim.Update=yes\n",
                "Anim=G0,G1,G2,G3,G4,G5,G6,G7\nAnim.Update=yes\n",
            ),
            ("[General]\nPhobos=yes\n", "Anim=G0,G1,G2,G3,G4,G5,G6,G7\n"),
            (
                "[General]\nPhobos=yes\n[AudioVisual]\nFiringAnim.Update=yes\n",
                "Anim=G0,G1,G2,G3,G4,G5,G6,G7\nAnim.Update=no\n",
            ),
        ];
        for (globals, gunp) in cases {
            let (mut sim, rules, tank) = firing_anim_fixture(EntityCategory::Unit, globals, gunp);
            let event = firing_event(&mut sim, tank, EntityCategory::Unit);
            admit(&mut sim, &rules, &event);
            let id = *sim.substrate.anims.iter().next().expect("muzzle anim").0;
            let admitted = sim.anim(id).unwrap().world_coord();
            let admitted_type = sim.anim(id).unwrap().type_id();
            *sim.substrate
                .entities
                .body_facing_mut_for_test(tank)
                .unwrap() = FacingClass::new(0x4000, 0);
            sim.visit_anim(id, &rules, None, &mut FrameEffects::default())
                .unwrap();
            assert_eq!(
                sim.anim(id).unwrap().type_id(),
                admitted_type,
                "{globals} {gunp}"
            );
            assert_eq!(
                sim.anim(id).unwrap().world_coord(),
                admitted,
                "{globals} {gunp}"
            );

            let (mut sim, rules, tower) =
                firing_anim_fixture(EntityCategory::Structure, globals, gunp);
            let event = firing_event(&mut sim, tower, EntityCategory::Structure);
            admit(&mut sim, &rules, &event);
            let id = *sim.substrate.anims.iter().next().expect("muzzle anim").0;
            assert_eq!(
                sim.anim(id).unwrap().owner_entity(),
                None,
                "stock building flash stays unattached: {globals} {gunp}"
            );
        }
    }
}
