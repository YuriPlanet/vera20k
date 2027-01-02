//! The `Bouncer=` chunk: its constructor launch, its `BounceClass` flight,
//! its contact and landing anims and the Tiberium a landing leaves.

use super::{AnimId, AnimWorldCoord, bounce_spawn_count};
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::art_data::AnimTypeRuntimeConfig;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::kratos_damage::KratosAnimSnapshot;
use crate::sim::anim_class::lifecycle::anim_absolute_coord;
use crate::sim::anim_class::lifecycle::destroy_anim;
use crate::sim::anim_class::spawn::{
    NamedAnimOwner, phobos_water_splash, phobos_water_wake, spawn_named_anim,
    spawn_named_anim_with_owner,
};
use crate::sim::bounce::{BounceOutcome, BounceState};
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::light_sources::LightingSources;
use crate::sim::movement::ground_pose::deck_surface_z;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_mark_host::{OverlayRecalc, RuntimeOverlayError};
use crate::sim::projectile::ProjectileStore;
use crate::sim::projectile::{ProjectileCoord, projectile_ground_z};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::LoadObjectLifecycle;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::WorldMap;
use crate::sim::world::anim_bounce_update;
use crate::sim::world::bounce_cell_is_water;
use crate::sim::world::dig_meteor_craters;
use crate::sim::world::effective_shared_cell_dummy;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::sim::world::{FrameEffects, SimSoundEvent, Simulation};
use crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS;
use crate::util::native_x87::{NativeF64Bits, NativeX87Error, X87Chop53};

/// `AnimTypeClass+0x320` MaxZVel: no INI key reads it; the AnimType
/// constructor writes 3.5 (`0x00427627`).
const BOUNCER_MAX_Z_VEL: NativeF64Bits = NativeF64Bits::from_bits(0x400c_0000_0000_0000);
/// The gravity the Bouncer arm hands `BounceClass::Init` as two literal pushes
/// (`0x3FF66666`/`0x60000000`, the double 1.4).
pub(super) const BOUNCER_GRAVITY: NativeF64Bits = NativeF64Bits::from_bits(0x3ff6_6666_6000_0000);
/// The `+ 1.0` bias of the Z divisor (`0x007E1718`).
const BOUNCER_Z_RANGE_BIAS: NativeF64Bits = NativeF64Bits::from_bits(0x3ff0_0000_0000_0000);
/// The body starts this far above the anim's coordinate.
const BOUNCER_LAUNCH_LIFT_LEPTONS: i32 = 10;
/// `AnimClass` constructor `drawFlags` for the anims a landing chunk makes:
/// `BounceAnim=`, `Wake=` and the splash (`0x600`), `ExpireAnim=` (`0x2600`,
/// zAdjust -30).
const BOUNCE_CONTACT_DRAW_FLAGS: u32 = 0x600;
const BOUNCE_EXPIRE_DRAW_FLAGS: u32 = 0x2600;
const BOUNCE_EXPIRE_Z_ADJUST: i32 = -30;
/// A water splash rises 3 leptons above the chunk (`ADD EDI, 3`, `0x00423DBE`).
const BOUNCE_SPLASH_LIFT_LEPTONS: i32 = 3;

/// The `Bouncer=` arm of `AnimClass::AnimClass` (`0x004224D9..0x00422648`):
/// three `Random__Next()` draws, Z then Y then X, each taken as `|draw| %
/// divisor` (`CDQ/XOR/SUB`, `IDIV`):
/// - `Velocity.Z = |a| % ftol(MaxZVel - MinZVel + 1.0) + MinZVel`
/// - `Velocity.Y = |b| % ftol(MaxXYVel + MaxXYVel) - MaxXYVel`, X likewise;
///
/// then `BounceClass::Init` from 10 leptons above the coordinate with the
/// type's `Elasticity=`, gravity 1.4 and no spin, which draws three more.
/// With the stock chunks' `MinZVel` above the fixed `MaxZVel` 3.5, the Z
/// divisor is negative (-20 large, -15 small).
///
/// Native execution: `tools/spatial_oracle/anim_bouncer_launch.py`.
pub(super) fn bouncer_launch(
    config: &AnimTypeRuntimeConfig,
    coord: AnimWorldCoord,
    rng: &mut crate::sim::rng::SimRng,
) -> Result<BounceState, NativeX87Error> {
    use crate::sim::rng::abs_before_modulo;

    let z_draw = rng.next_u32();
    let y_draw = rng.next_u32();
    let x_draw = rng.next_u32();
    let max_xy = X87Chop53::load_f64(config.max_xy_vel)?;
    let min_z = X87Chop53::load_f64(config.min_z_vel)?;
    let xy_divisor = X87Chop53::ftol_i64(X87Chop53::add(max_xy, max_xy))? as i32;
    let z_divisor = X87Chop53::ftol_i64(X87Chop53::add(
        X87Chop53::sub(X87Chop53::load_f64(BOUNCER_MAX_Z_VEL)?, min_z),
        X87Chop53::load_f64(BOUNCER_Z_RANGE_BIAS)?,
    ))? as i32;
    let velocity_z = X87Chop53::store_f32(X87Chop53::add(
        X87Chop53::load_i32(abs_before_modulo(z_draw, z_divisor)),
        min_z,
    ))?;
    let velocity_y = X87Chop53::store_f32(X87Chop53::sub(
        X87Chop53::load_i32(abs_before_modulo(y_draw, xy_divisor)),
        max_xy,
    ))?;
    let velocity_x = X87Chop53::store_f32(X87Chop53::sub(
        X87Chop53::load_i32(abs_before_modulo(x_draw, xy_divisor)),
        max_xy,
    ))?;
    BounceState::init(
        glam::IVec3::new(
            coord.x,
            coord.y,
            coord.z.wrapping_add(BOUNCER_LAUNCH_LIFT_LEPTONS),
        ),
        config.elasticity,
        BOUNCER_GRAVITY,
        NativeF64Bits::POSITIVE_ZERO,
        [velocity_x, velocity_y, velocity_z],
        NativeF64Bits::POSITIVE_ZERO,
        rng,
    )
}

/// Anim423C4A and VoxelAnim749FA2 use the same Z cutoff for water
/// expiry. Preserve the native ground probe (including a Dummy miss)
/// and its +4 cutoff when the cell has no live fixed deck.
pub(crate) fn bounce_landing_deck_z(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    position: glam::IVec3,
) -> i32 {
    let ground = projectile_ground_z(
        resolved_terrain,
        &effective_shared_cell_dummy(resolved_terrain, shared_cell_dummy),
        ProjectileCoord::new(position.x, position.y, position.z),
    );
    let Some(terrain) = resolved_terrain else {
        return ground.wrapping_add(BRIDGE_DECK_HEIGHT_LEPTONS);
    };
    let cells = NativeCellQuery::canonical(terrain);
    let cell = cells.lookup_world(position.x, position.y);
    deck_surface_z(&cells, cell, ground)
}

impl Simulation {
    /// `AnimClass::ProcessBounceResult @ 0x00423930` and the landing arm of
    /// `AnimClass::AI` (`0x00423C3C..0x00424298`). Returns true when the chunk
    /// touched down, which always destroys it: Bounced and Stopped both take
    /// the landing arm.
    ///
    /// Each tick the body integrates (`BounceClass::Update`) and the anim's
    /// Location follows it, truncated (`vtable+0x1B4`, `0x00423AA8`). Bounced
    /// first builds `BounceAnim=` and hits every object in the landing cell
    /// within `DamageRadius=` (Manhattan leptons) directly; Stopped destroys
    /// the anim there (`0x00423976`), before the landing arm. Then:
    /// - in water (`CellClass+0xEC == 2`) below the resolved deck plane:
    ///   `Wake=` at the Location and the first `SplashList=` 3 leptons
    ///   up, no damage;
    /// - otherwise, only when the type names an `ExpireAnim=`: that anim
    ///   (flags `0x2600`, zAdjust -30), then `Apply_area_damage @ 0x00489280`
    ///   with `ftol(Damage=)` and the type's `Warhead=`, sourceless and
    ///   houseless, then the combat light (`0x0048A620`, not forced).
    ///
    /// A type that sets Tiberian Sun's `BounceSound=` or `ExpireSound=`
    /// also plays them, as Firestorm does, after the `BounceAnim=` and after
    /// the dry landing's damage.
    ///
    pub(super) fn anim_bounce_step(
        &mut self,
        id: AnimId,
        config: &AnimTypeRuntimeConfig,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<bool, RuntimeOverlayError> {
        // Phobos `AnimClass_BounceAI_AttachedSystem` (`0x00423939`): a
        // Bouncer=/IsMeteor= anim (`HasExtras`) creates its `AttachedSystem=`
        // here instead of the constructor (`AnimExt::InitializeConstants`).
        if rules.phobos()
            && let Some(system_type) = config
                .phobos_attached_system
                .as_deref()
                .and_then(|name| rules.ps_type_id_by_name(name))
            && self
                .substrate
                .anims
                .get(id)
                .is_some_and(|anim| anim.attached_system.is_none())
        {
            let coord = self
                .anim_absolute_coord(id)
                .unwrap_or(crate::sim::anim_class::AnimWorldCoord { x: 0, y: 0, z: 0 });
            crate::sim::anim_class::spawn::phobos_create_attached_system(
                &mut self.substrate,
                &self.interner,
                &mut self.terrain_objects,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.projectiles,
                &self.map.resolved_terrain,
                &mut self.alpha_shapes,
                system_type,
                id,
                coord,
                rules,
            );
        }
        let Some(mut body) = self.anim(id).and_then(|anim| anim.bounce) else {
            return Ok(false);
        };
        let outcome = anim_bounce_update(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.interner,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            &mut body,
            rules,
        );
        if config.is_meteor
            && let Err(error) = body.compensate_meteor_gravity()
        {
            log::warn!("meteor anim left the verified x87 domain: {error}");
            destroy_anim(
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
                id,
                rules,
            );
            return Ok(true);
        }
        let position = body.position_leptons();
        let location = AnimWorldCoord {
            x: position.x,
            y: position.y,
            z: position.z,
        };
        // A chunk still in the air runs nothing between the body's store and
        // the Location's (`0x00423AA8`), so one read of the anim takes both.
        let falling = outcome == BounceOutcome::Falling;
        if let Some(anim) = self.substrate.anims.get_mut(id) {
            anim.bounce = Some(body);
            if falling {
                anim.world_coord = location;
            }
        }
        if falling {
            return Ok(false);
        }
        let mut landing_snapshot = None;
        if outcome == BounceOutcome::Bounced {
            if let Some((damage, warhead_ref)) = anim_bounce_contact(
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &self.object_placement_scope,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.map,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                id,
                config,
                rules,
            ) {
                self.apply_bounce_contact_damage(
                    position,
                    config.damage_radius,
                    crate::sim::world::BounceContactDamage::Anim(damage),
                    warhead_ref,
                    rules,
                    frame_effects,
                );
            }
        } else {
            // Stopped (`0x00423976`).
            landing_snapshot =
                KratosAnimSnapshot::capture(&self.substrate.anims, &self.substrate.entities, id);
            destroy_anim(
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
                id,
                rules,
            );
        }
        if let Some(anim) = self.substrate.anims.get_mut(id) {
            anim.world_coord = location;
        }
        // The Stopped arm above destroyed the anim; `landing_snapshot` keeps
        // its owner/creator and Kratos damage state for the landing arm.
        self.anim_bounce_landing_with_snapshot(
            id,
            config,
            rules,
            overlay_registry,
            position,
            landing_snapshot,
            frame_effects,
        )?;
        destroy_anim(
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
            id,
            rules,
        );
        Ok(true)
    }
}

/// The Bounced arm of `AnimClass::ProcessBounceResult` (`0x00423981..
/// 0x00423A88`): `BounceAnim=` at GetCoords, then a direct
/// `ReceiveDamage(ftol(Damage=), AdjustForZ(distance), Warhead=)` on each
/// object of the landing cell's FirstObject list within `DamageRadius=`,
/// measured `|dx| + |dy|` from the body to the object's GetCoords. Makes
/// the anim (and the sound below) and answers `ftol(Damage=)` and the
/// `Warhead=` of that damage, which the caller deals next
/// ([`Simulation::apply_bounce_contact_damage`]); `None` damages nothing.
#[must_use = "deal the contact damage (apply_bounce_contact_damage)"]
pub(super) fn anim_bounce_contact(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    id: AnimId,
    config: &AnimTypeRuntimeConfig,
    rules: &RuleSet,
) -> Option<(i32, Option<InternedId>)> {
    let coord = anim_absolute_coord(
        &substrate.entities,
        &substrate.anims,
        map.resolved_terrain.as_ref(),
        id,
    );
    if let (Some(bounce_anim), Some(coord)) = (config.bounce_anim.as_deref(), coord) {
        // Kratos hook 0x423991 sets the BounceAnim's Owner from the bouncing
        // anim; stock leaves it houseless.
        let bounce_owner = if rules.kratos() {
            substrate.anims.get(id).and_then(|anim| anim.owner_house)
        } else {
            None
        };
        spawn_named_anim_with_owner(
            object_placement_scope.depth(),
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
            &mut map.resolved_terrain,
            &map.shared_cell_dummy,
            &mut map.overlay_grid,
            &mut map.smudge_grid,
            dirty_cells,
            alpha_shapes,
            rules,
            bounce_anim,
            coord,
            0,
            BOUNCE_CONTACT_DRAW_FLAGS,
            0,
            NamedAnimOwner::Direct(bounce_owner),
        );
    }
    // Tiberian Sun's BounceSound= at the same coordinates, with or without
    // a BounceAnim=, before the contact damage: Firestorm 2.0's bounce
    // step 0x00414CE8..0x00414D0C (Sound_Effect 0x00664AE0). gamemd has
    // no such sound.
    if let (Some(sound), Some(coord)) = (config.bounce_sound.as_deref(), coord) {
        sounds.emit(SimSoundEvent::voc_at_world_coord(
            rules.sound_name(sound),
            coord,
        ));
    }
    let damage = match X87Chop53::load_f64(config.damage).and_then(X87Chop53::ftol_i64) {
        Ok(damage) => damage as i32,
        Err(_) => return None,
    };
    // Ares 3.0 AnimClass_UpdateBounce_Damage (1005C410, hook 0x4239F0):
    // a negative DamageRadius or a Damage of zero damages nothing.
    if rules.ares() && (config.damage_radius < 0 || damage == 0 || config.warhead.is_none()) {
        return None;
    }
    let warhead_ref = config.warhead.as_deref().map(|name| interner.intern(name));
    Some((damage, warhead_ref))
}

impl Simulation {
    /// The landing arm proper (`0x00423C4A..0x00423EF8`); see
    /// [`Self::anim_bounce_step`].
    #[cfg(test)]
    pub(super) fn anim_bounce_landing(
        &mut self,
        id: AnimId,
        config: &AnimTypeRuntimeConfig,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        position: glam::IVec3,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), RuntimeOverlayError> {
        self.anim_bounce_landing_with_snapshot(
            id,
            config,
            rules,
            overlay_registry,
            position,
            None,
            frame_effects,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn anim_bounce_landing_with_snapshot(
        &mut self,
        id: AnimId,
        config: &AnimTypeRuntimeConfig,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        position: glam::IVec3,
        snapshot: Option<KratosAnimSnapshot>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), RuntimeOverlayError> {
        let location = AnimWorldCoord {
            x: position.x,
            y: position.y,
            z: position.z,
        };
        let above_deck = position.z
            >= bounce_landing_deck_z(
                self.map.resolved_terrain.as_ref(),
                &self.map.shared_cell_dummy,
                position,
            );
        let kratos_takeover =
            rules.kratos() && rules.combat_damage.allow_anim_damage_take_over_by_kratos;
        let owner_house = snapshot
            .and_then(KratosAnimSnapshot::owner_house)
            .or_else(|| {
                self.substrate
                    .anims
                    .get(id)
                    .and_then(|anim| anim.owner_house)
            })
            .or_else(|| {
                // Phobos `AnimExt::GetOwnerHouse`: falls back to the owner
                // object's house when `AnimClass::Owner` is unset.
                let owner = self.substrate.anims.get(id)?.owner_entity?;
                self.substrate
                    .entities
                    .get(owner)
                    .map(|entity| entity.owner())
            });
        let is_water = bounce_cell_is_water(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.interner,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            position,
            rules,
        );
        let water = is_water && !above_deck;
        if water && rules.phobos() && !config.phobos_explode_on_water {
            // Phobos hook `AnimClass_AI_HasExtras_Expired` @ 0x423CC7:
            // `HandleDebrisImpact` water branch when `ExplodeOnWater` is off.
            let object_placement_scope_depth = self.object_placement_scope_depth();
            phobos_anim_debris_impact_water(
                object_placement_scope_depth,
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
                &self.houses,
                &mut self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                &mut self.map.overlay_grid,
                &mut self.map.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                config,
                rules,
                location,
                owner_house,
            );
            return Ok(());
        }
        if water && !rules.phobos() {
            if rules.kratos() {
                // Kratos `0x423CD5` hook (`src/Hooks/AnimExtHook.cpp`):
                // Explosion_Damage(true, false) applies the anim's area
                // damage (or its `Weapon=` bullet) with its own house as
                // source but no warhead light, only when both
                // AllowDamageIfDebrisHitWater and
                // AllowAnimDamageTakeOverByKratos are on; then Wake (custom or
                // stock, even for a meteor) and the custom Splash or stock
                // SplashList pick, each owned by the landing anim.
                if kratos_takeover && rules.combat_damage.allow_damage_if_debris_hit_water {
                    self.kratos_anim_damage(
                        id,
                        config,
                        rules,
                        true,
                        false,
                        overlay_registry,
                        frame_effects,
                        snapshot,
                    );
                }
                let wake = if let Some(name) = config.kratos_wake_anim_on_water.as_deref() {
                    rules.has_anim_type(name).then_some(name)
                } else {
                    Some(rules.general.wake.name.as_str())
                };
                if let Some(wake) = wake {
                    spawn_named_anim_with_owner(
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
                        &mut self.map.resolved_terrain,
                        &self.map.shared_cell_dummy,
                        &mut self.map.overlay_grid,
                        &mut self.map.smudge_grid,
                        &mut self.dirty_cells,
                        &mut self.alpha_shapes,
                        rules,
                        wake,
                        location,
                        0,
                        BOUNCE_CONTACT_DRAW_FLAGS,
                        0,
                        NamedAnimOwner::Direct(owner_house),
                    );
                }
                let splash = if let Some(name) = config.kratos_expire_anim_on_water.as_deref() {
                    rules.has_anim_type(name).then_some(name)
                } else if config.is_meteor {
                    rules.combat_damage.splash_list.last().map(String::as_str)
                } else {
                    rules.combat_damage.splash_list.first().map(String::as_str)
                };
                if let Some(splash) = splash {
                    let splash_coord = AnimWorldCoord {
                        z: location.z.wrapping_add(BOUNCE_SPLASH_LIFT_LEPTONS),
                        ..location
                    };
                    spawn_named_anim_with_owner(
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
                        &mut self.map.resolved_terrain,
                        &self.map.shared_cell_dummy,
                        &mut self.map.overlay_grid,
                        &mut self.map.smudge_grid,
                        &mut self.dirty_cells,
                        &mut self.alpha_shapes,
                        rules,
                        splash,
                        splash_coord,
                        0,
                        BOUNCE_CONTACT_DRAW_FLAGS,
                        0,
                        NamedAnimOwner::Direct(owner_house),
                    );
                }
                return Ok(());
            }
            //423CDB..423DE2: a meteor uses the LAST splash, without a Wake.
            if !config.is_meteor {
                let wake = &rules.general.wake.name;
                spawn_named_anim(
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
                    &mut self.map.resolved_terrain,
                    &self.map.shared_cell_dummy,
                    &mut self.map.overlay_grid,
                    &mut self.map.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.alpha_shapes,
                    rules,
                    wake,
                    location,
                    0,
                    BOUNCE_CONTACT_DRAW_FLAGS,
                    0,
                );
            }
            let splash = if config.is_meteor {
                rules.combat_damage.splash_list.last()
            } else {
                rules.combat_damage.splash_list.first()
            };
            if let Some(splash) = splash {
                let splash_coord = AnimWorldCoord {
                    z: location.z.wrapping_add(BOUNCE_SPLASH_LIFT_LEPTONS),
                    ..location
                };
                spawn_named_anim(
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
                    &mut self.map.resolved_terrain,
                    &self.map.shared_cell_dummy,
                    &mut self.map.overlay_grid,
                    &mut self.map.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.alpha_shapes,
                    rules,
                    splash,
                    splash_coord,
                    0,
                    BOUNCE_CONTACT_DRAW_FLAGS,
                    0,
                );
            }
            return Ok(());
        }
        //423C4A..423EFD: only the explosion prefix requires ExpireAnim.
        //The Spawns/IsTiberium continuation still runs without it or a Warhead.
        // Kratos' owner hooks 0x423E75 (ExpireAnim) and 0x423F8C (Spawns)
        // copy the landing anim's Owner to each spawned anim whenever Kratos
        // is on; stock leaves them houseless.
        let kratos_owner = if rules.kratos() { owner_house } else { None };
        if rules.phobos() {
            // Phobos `AnimExt::HandleDebrisImpact` dry branch
            // (`Ext/Anim/Body.cpp`): the warhead first — full
            // `WarheadTypeExt::DetonateAt` when `Warhead.Detonate=`, else area
            // damage plus flashbang — then the `ExpireAnim` with draw flags
            // `0x2600` and z-adjust 0.
            if let Some(warhead_name) = config.warhead.as_deref()
                && let Some(warhead) = rules.warhead(warhead_name)
                && let Ok(damage) = X87Chop53::load_f64(config.damage).and_then(X87Chop53::ftol_i64)
            {
                let damage = damage as i32;
                let warhead_ref = self.interner.intern(warhead_name);
                let impact = ProjectileCoord::new(position.x, position.y, position.z);
                if config.phobos_warhead_detonate {
                    let detonation = crate::sim::projectile::ProjectileDetonation {
                        projectile_id: 0,
                        source_id: crate::sim::combat::RAD_NO_ATTACKER,
                        target: crate::sim::projectile::ProjectileTarget::None,
                        impact,
                        payload: crate::sim::projectile::ProjectilePayload::new(
                            damage,
                            warhead_ref,
                            None,
                            warhead.bright,
                        ),
                        reason: crate::sim::projectile::ProjectileDetonationReason::CritWarhead,
                    };
                    self.commit_projectile_detonations(
                        rules,
                        overlay_registry,
                        &[detonation],
                        frame_effects,
                    );
                } else {
                    crate::sim::combat::world_receiver::apply_area_damage(
                        self,
                        rules,
                        overlay_registry,
                        impact,
                        damage,
                        warhead,
                        warhead.tiberium,
                        (
                            crate::sim::combat::RAD_NO_ATTACKER,
                            owner_house,
                            warhead_ref,
                        ),
                        frame_effects,
                    );
                    if crate::sim::combat::CombatLightRequest::phobos_flash_chance_passes(
                        rules.phobos(),
                        Some(warhead),
                        &mut self.main_rng,
                    ) {
                        self.combat_light_requests.emit(
                            crate::sim::combat::CombatLightRequest::Impact {
                                target_id: None,
                                damage,
                                warhead_ref,
                                coord: impact,
                                force_create: false,
                                flags: 0,
                            },
                        );
                    }
                }
            }
            if let Some(expire) = config.expire_anim.as_deref() {
                spawn_named_anim_with_owner(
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
                    &mut self.map.resolved_terrain,
                    &self.map.shared_cell_dummy,
                    &mut self.map.overlay_grid,
                    &mut self.map.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.alpha_shapes,
                    rules,
                    expire,
                    location,
                    0,
                    BOUNCE_EXPIRE_DRAW_FLAGS,
                    0,
                    NamedAnimOwner::PhobosSetAnimOwnerHouseKind {
                        owner: owner_house,
                        houses: &self.houses,
                    },
                );
            }
        } else {
            if let Some(expire) = config.expire_anim.as_deref() {
                spawn_named_anim_with_owner(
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
                    &mut self.map.resolved_terrain,
                    &self.map.shared_cell_dummy,
                    &mut self.map.overlay_grid,
                    &mut self.map.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.alpha_shapes,
                    rules,
                    expire,
                    location,
                    0,
                    BOUNCE_EXPIRE_DRAW_FLAGS,
                    BOUNCE_EXPIRE_Z_ADJUST,
                    NamedAnimOwner::Direct(kratos_owner),
                );
                if kratos_takeover {
                    // Kratos hook 0x423E7B: dry landing uses
                    // `Explosion_Damage(true, true)` and skips stock/Ares damage
                    // and flash, then continues after the ExpireAnim prefix.
                    self.kratos_anim_damage(
                        id,
                        config,
                        rules,
                        true,
                        true,
                        overlay_registry,
                        frame_effects,
                        snapshot,
                    );
                } else if let (Some(warhead_name), Ok(damage)) = (
                    config.warhead.as_deref(),
                    X87Chop53::load_f64(config.damage).and_then(X87Chop53::ftol_i64),
                ) && let Some(warhead) = rules.warhead(warhead_name)
                {
                    let damage = damage as i32;
                    let warhead_ref = self.interner.intern(warhead_name);
                    let impact = crate::sim::projectile::ProjectileCoord::new(
                        position.x, position.y, position.z,
                    );
                    crate::sim::combat::world_receiver::apply_area_damage(
                        self,
                        rules,
                        overlay_registry,
                        impact,
                        damage,
                        warhead,
                        true,
                        (crate::sim::combat::RAD_NO_ATTACKER, None, warhead_ref),
                        frame_effects,
                    );
                    if crate::sim::combat::CombatLightRequest::phobos_flash_chance_passes(
                        rules.phobos(),
                        Some(warhead),
                        &mut self.main_rng,
                    ) {
                        self.combat_light_requests.emit(
                            crate::sim::combat::CombatLightRequest::Impact {
                                target_id: None,
                                damage,
                                warhead_ref,
                                coord: impact,
                                force_create: false,
                                flags: 0,
                            },
                        );
                    }
                }
            }
        }
        if water {
            return Ok(());
        }
        // Tiberian Sun's ExpireSound= on every dry landing, with or without an
        // ExpireAnim=: Firestorm 2.0 AnimClass::AI 0x004150D3..0x004150F6 plays
        // it at the anim's coordinates after the expiry damage. gamemd has no
        // such sound.
        if let Some(sound) = config.expire_sound.as_deref() {
            self.sound_events.emit(SimSoundEvent::voc_at_world_coord(
                rules.sound_name(sound),
                location,
            ));
        }
        //423F37..423FC4: two inclusive draws precede the live constructor loop.
        //Each child completes constructor/Start before constructing the next.
        if let Some(child) = config.spawns.as_deref().filter(|_| config.spawn_count > 0) {
            let first = self
                .scenario_rng
                .next_range_i32_inclusive(0, config.spawn_count);
            let second = self
                .scenario_rng
                .next_range_i32_inclusive(0, config.spawn_count);
            let count = bounce_spawn_count(true, config.spawn_count, first, second);
            for _ in 0..count {
                spawn_named_anim_with_owner(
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
                    &mut self.map.resolved_terrain,
                    &self.map.shared_cell_dummy,
                    &mut self.map.overlay_grid,
                    &mut self.map.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.alpha_shapes,
                    rules,
                    child,
                    location,
                    0,
                    BOUNCE_CONTACT_DRAW_FLAGS,
                    0,
                    NamedAnimOwner::Direct(kratos_owner),
                );
            }
        }
        // Firestorm's meteor craters (Firestorm 2.0 0x4151B1), VERA's terrain
        // deformation.
        if config.is_meteor && !above_deck {
            dig_meteor_craters(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &self.interner,
                &self.building_upgrade_art_names,
                &self.terrain_objects,
                &self.session,
                &mut self.scenario_rng,
                &self.fog,
                &mut self.lifecycle_test_events,
                &mut self.lighting_sources,
                &mut self.houses,
                &mut self.map,
                &mut self.dirty_cells,
                &mut self.power_states,
                &self.trigger_runtime,
                position,
                rules,
                frame_effects,
            );
        }
        if config.is_tiberium && !above_deck {
            anim_landing_tiberium(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &self.debug_tools,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.load_objects,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.lighting_sources,
                &mut self.projectiles,
                &self.houses,
                &mut self.map,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                config,
                rules,
                overlay_registry,
                position,
            )?;
        }
        Ok(())
    }
}

/// Phobos `AnimExt::HandleDebrisImpact` water branch: the splash pick
/// happens first (consuming its random index), then the custom wake's
/// random pick (`CreateRandomAnim`), then wake and splash at the stored
/// location with flags `0x600`.
#[allow(clippy::too_many_arguments)]
fn phobos_anim_debris_impact_water(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    scenario_rng: &mut crate::sim::rng::SimRng,
    native_unique_ids: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sound_events: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    houses: &Houses,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<crate::sim::overlay_grid::OverlayGrid>,
    smudge_grid: &mut Option<crate::sim::smudge_grid::SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    config: &AnimTypeRuntimeConfig,
    rules: &RuleSet,
    location: AnimWorldCoord,
    owner_house: Option<InternedId>,
) {
    let splash = phobos_water_splash(
        interner,
        scenario_rng,
        rules,
        config.phobos_splash_anims.as_deref(),
        config.phobos_splash_anims_pick_random,
        config.is_meteor,
    );
    let wake = phobos_water_wake(
        interner,
        scenario_rng,
        rules,
        &config.phobos_wake_anim,
        config.is_meteor,
    );
    for name in [wake, splash].into_iter().flatten() {
        spawn_named_anim_with_owner(
            object_placement_scope_depth,
            substrate,
            interner,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            scenario_rng,
            native_unique_ids,
            lifecycle_test_events,
            sound_events,
            projectiles,
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid,
            dirty_cells,
            alpha_shapes,
            rules,
            name,
            location,
            0,
            BOUNCE_CONTACT_DRAW_FLAGS,
            0,
            NamedAnimOwner::PhobosSetAnimOwnerHouseKind {
                owner: owner_house,
                houses,
            },
        );
    }
}

/// AnimAI423FD0..424269. The radius gates a squared-distance loop, but
/// the placement direction is ONLY outer_x&7 (89F688), not (x,y).
/// Repeated visits and CanGerminate-before-null-SpawnType are intentional.
fn anim_landing_tiberium(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    load_objects: &mut LoadObjectLifecycle,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    lighting_sources: &mut LightingSources,
    projectiles: &mut ProjectileStore,
    houses: &Houses,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    config: &AnimTypeRuntimeConfig,
    rules: &RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    position: glam::IVec3,
) -> Result<(), RuntimeOverlayError> {
    use crate::sim::tiberium::{NewTiberiumAdmission, TiberiumPlacementObjectContext};
    let Some(registry) = registry else {
        return Ok(());
    };
    let radius = config.tiberium_spread_radius;
    let first = radius.wrapping_neg();
    if first > radius {
        return Ok(());
    }
    for x in first..=radius {
        for y in first..=radius {
            if crate::util::native_x87::sqrt_approx_length([x, y]) > radius {
                continue;
            }
            let (dx, dy) = crate::sim::tiberium::ADJACENT_OFFSETS[(x & 7) as usize];
            let cell = (
                (position.x / 256).wrapping_add(dx) as u16,
                (position.y / 256).wrapping_add(dy) as u16,
            );
            let admitted = {
                let (Some(terrain), Some(grid)) =
                    (map.resolved_terrain.as_ref(), map.overlay_grid.as_ref())
                else {
                    return Ok(());
                };
                let objects = TiberiumPlacementObjectContext::new(
                    &substrate.entities,
                    &substrate.occupancy,
                    &substrate.raw_cell_occupation,
                    rules,
                    &*interner,
                    terrain_objects.cell_index(),
                );
                crate::sim::tiberium::admit_new_tiberium_target(
                    grid,
                    terrain_objects.spawning_cells(),
                    NewTiberiumAdmission::runtime(terrain, objects),
                    cell,
                )
            };
            let Some(cell) = admitted else {
                continue;
            };
            let Some(base) = config
                .tiberium_spawn_type
                .as_deref()
                .and_then(|name| registry.id_for_name(name))
            else {
                continue;
            };
            let variant = rng.next_range_i32_inclusive(0, 3);
            if let Ok(selected) = crate::rules::overlay_types::OverlayId::try_from(
                i32::from(base).wrapping_add(variant),
            ) {
                crate::sim::crates::construct_runtime_overlay(
                    playfield_bounds,
                    playfield_size_height,
                    object_placement_scope_depth,
                    substrate,
                    interner,
                    terrain_objects,
                    ore_growth_config,
                    ore_growth_state,
                    session,
                    debug_tools,
                    rng,
                    native_unique_ids_slot,
                    load_objects,
                    lifecycle_test_events,
                    sounds,
                    lighting_sources,
                    projectiles,
                    houses,
                    map,
                    dirty_cells,
                    alpha_shapes,
                    &rules.crate_rules,
                    rules,
                    registry,
                    cell,
                    selected,
                    OverlayRecalc::Immediate,
                )?;
            }
            //424140 executes even when Overlay Unlimbo refused the cell.
            let density = rng.next_range_i32_inclusive(0, 2) as u8;
            if let Some(grid) = map.overlay_grid.as_mut() {
                //424155: like Place487190's post-constructor store, a
                //literal Cell+11E write even when no overlay was installed.
                grid.write_cell_data(cell.0, cell.1, density);
            }
            dirty_cells.mark_tactical_once(cell);
            //Anim's ore arm does not call AddToGrowthQueue or radar6551C0.
        }
    }
    Ok(())
}
