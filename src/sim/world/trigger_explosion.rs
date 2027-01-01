//! TAction42's direct detonation uses the existing coordinate, animation,
//! flash and synchronous area-damage owners. It does not construct a Bullet.

use super::DamageNote;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::warhead_type::WarheadType;
use crate::rules::weapon_type::WeaponType;
use crate::sim::anim_class::EffectAnims;
use crate::sim::combat::world_receiver::apply_area_damage;
use crate::sim::combat::{CombatLightRequest, RAD_NO_ATTACKER, detonation_anim};
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::projectile::ProjectileDetonation;
use crate::sim::projectile::ProjectileDetonationReason;
use crate::sim::projectile::ProjectilePayload;
use crate::sim::projectile::ProjectileStore;
use crate::sim::projectile::ProjectileTarget;
use crate::sim::projectile::SpecialDetonationAction;
use crate::sim::projectile::SpecialDetonationFlags;
use crate::sim::projectile::SpecialDetonationTarget;
use crate::sim::projectile::projectile_special_detonation_action;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::superweapon::lightning_storm::LightningStorm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::trigger_camera::trigger_cell_coord;

/// Original DoExplosionAt6E2390..6E251B, reached by Execute42 at6DECDD.
/// `weapon_index` is an ordinal in the live WeaponType array88756C;
/// neither the incoming Trigger House nor an attacker's modifiers apply.
/// The array's order, Damage and Warhead are native goldens
/// (tools/spatial_oracle/trigger_do_explosion.{json,meta.json}); the
/// body's call order and arguments rest on instruction reading.
///
/// The area damage is a note the dispatcher commits on return; its commit
/// asks navigation for any bridge change itself. Unavailable safe Rust
/// inputs return None; original unchecked array/null accesses are outside
/// the comparison coverage.
pub(crate) fn trigger_explosion_at_waypoint(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    main_rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    combat_light_requests: &mut FrameChannel<CombatLightRequest>,
    projectiles: &mut ProjectileStore,
    houses: &mut Houses,
    effect_anims: &EffectAnims,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    lightning_storm: &LightningStorm,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    weapon_index: i32,
    waypoint: i32,
) -> Option<()> {
    let cell = session.waypoint_cell(waypoint)?;
    let weapon = rules.weapon_by_array_index(weapon_index)?;
    // 6E23A8..6E2426: signed centre, ground, then separate raw bridge
    // flag queries. Share their existing owner, including Dummy writes.
    let [x, y, z] = trigger_cell_coord(resolved_terrain.as_ref(), cell)?;
    let coordinate = ProjectileCoord::new(x, y, z);
    let damage = weapon.damage;
    // A null Warhead makes SelectAnim (48A4FF), Flash (48A652) and
    // AreaDamage (4892D7) each return early; 6E2513 still succeeds.
    let Some(warhead) = rules.weapon_warhead(weapon) else {
        return Some(());
    };

    // 6E244F..6E24B8: raw cell land feeds SelectAnim48A4F0. Construct
    // immediately (2600h/-15), so Anim.Start precedes the outer damage.
    let land = detonation_anim::land_at(resolved_terrain.as_ref(), shared_cell_dummy, coordinate);
    if let Some(effect) = detonation_anim::explosion_effect(
        &mut *interner,
        &mut *rng,
        resolved_terrain.as_ref(),
        shared_cell_dummy,
        lightning_storm,
        rules,
        warhead,
        damage,
        land,
        coordinate,
        coordinate,
        false,
    ) {
        super::damage_consequences::admit_explosion_effect(
            object_placement_scope_depth,
            &mut *substrate,
            &mut *interner,
            &mut *terrain_objects,
            ore_growth_config,
            &mut *ore_growth_state,
            session,
            &mut *rng,
            &mut *native_unique_ids_slot,
            &mut *lifecycle_test_events,
            &mut *sounds,
            &mut *projectiles,
            &mut *houses,
            effect_anims,
            &mut *resolved_terrain,
            shared_cell_dummy,
            &mut *overlay_grid,
            &mut *smudge_grid_slot,
            &mut *dirty_cells,
            &mut *alpha_shapes,
            rules,
            effect,
        );
    }

    // 6E24BD..6E250B: Flash48A620, then AreaDamage489280. Rules remain
    // immutable during a VERA action; both consume the same selected WH.
    let warhead_ref = interner.intern(&warhead.id);
    if CombatLightRequest::phobos_flash_chance_passes(rules.phobos(), Some(warhead), main_rng) {
        combat_light_requests.emit(CombatLightRequest::Impact {
            target_id: None,
            damage,
            warhead_ref,
            coord: coordinate,
            force_create: false,
            flags: 0,
        });
    }
    substrate.call_follow_ups.damage(DamageNote::Area {
        impact: coordinate,
        damage,
        affects_tiberium: true,
        origin: (RAD_NO_ATTACKER, None, warhead_ref),
    });
    Some(())
}

impl super::Simulation {
    /// A Wasm module's `DetonateWeapon`: a bullet of `weapon` that is created
    /// at the centre of `cell`, on a bridge's deck, and explodes there at
    /// once, as Phobos `WeaponTypeExt::DetonateAt` does. Unlike the trigger
    /// action above it goes through the Bullet receiver chain, so the
    /// weapon's radiation, its projectile's shrapnel and its warhead's
    /// effects apply too; a warhead whose arm claims the impact (mind
    /// control, Temporal and so on) deals no area damage, as when fired.
    /// The bullet's target is `target`, an object standing in the cell, or
    /// the cell. `source` and its house get the credit. A bridge it breaks
    /// publishes `BridgeStateChanged`, as a trigger action's damage does.
    /// `false` when the cell has no coordinate.
    ///
    /// A `Parasite=` warhead has no source here: its arm takes the owner to
    /// be in limbo on its way to the victim (LimboLaunch) and puts it back
    /// on the map or removes it, which would lose a source that never left.
    ///
    /// RESIDUAL: an `Airburst=` projectile does not split here; its children
    /// need the live bullet, which no shot detonated in place has in VERA.
    pub fn detonate_weapon_at_cell(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        weapon: &WeaponType,
        cell: (i16, i16),
        target: Option<u64>,
        source: Option<u64>,
        frame_effects: &mut super::FrameEffects<'_>,
    ) -> bool {
        let Some([x, y, z]) = trigger_cell_coord(self.map.resolved_terrain.as_ref(), cell) else {
            return false;
        };
        let Some(warhead) = rules.weapon_warhead(weapon) else {
            return true;
        };
        let source_house = source.and_then(|id| self.substrate.entities.get(id).map(|e| e.owner()));
        let parasite = projectile_special_detonation_action(
            SpecialDetonationFlags::of(warhead),
            SpecialDetonationTarget::default(),
        ) == SpecialDetonationAction::Parasite;
        let source_id = source.filter(|_| !parasite).unwrap_or(RAD_NO_ATTACKER);
        let payload = ProjectilePayload::new(
            weapon.damage,
            self.interner.intern(&warhead.id),
            weapon
                .projectile
                .as_deref()
                .map(|name| self.interner.intern(name)),
            weapon.bright,
        )
        .with_installed_weapon(Some(self.interner.intern(&weapon.id)))
        .with_source_house(source_house);
        self.detonate_payload_at(
            rules,
            overlay_registry,
            payload,
            target,
            cell,
            ProjectileCoord::new(x, y, z),
            source_id,
            frame_effects,
        )
    }

    /// Phobos `WeaponTypeExt::DetonateAt` / `WarheadTypeExt::DetonateAt`:
    /// construct a bullet at `impact` with `firing_house` as its firing house
    /// and `source` as its owner, then run the ordinary bullet detonation
    /// receiver chain. `weapon == None` uses the default bullet and `damage`
    /// or zero.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn detonate_phobos_weapon_at(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        weapon: Option<&WeaponType>,
        warhead: &WarheadType,
        impact: ProjectileCoord,
        cell: (i16, i16),
        source: Option<u64>,
        firing_house: Option<crate::sim::intern::InternedId>,
        damage: Option<i32>,
        frame_effects: &mut super::FrameEffects<'_>,
    ) -> bool {
        let parasite = projectile_special_detonation_action(
            SpecialDetonationFlags::of(warhead),
            SpecialDetonationTarget::default(),
        ) == SpecialDetonationAction::Parasite;
        let source_id = source.filter(|_| !parasite).unwrap_or(RAD_NO_ATTACKER);
        let (base_damage, projectile, bright, installed_weapon) = match weapon {
            Some(weapon) => (
                damage.unwrap_or(weapon.damage),
                weapon
                    .projectile
                    .as_deref()
                    .map(|name| self.interner.intern(name)),
                weapon.bright,
                Some(self.interner.intern(&weapon.id)),
            ),
            None => (damage.unwrap_or(0), None, warhead.bright, None),
        };
        let mut payload = ProjectilePayload::new(
            base_damage,
            self.interner.intern(&warhead.id),
            projectile,
            bright,
        );
        if let Some(installed_weapon) = installed_weapon {
            payload = payload.with_installed_weapon(Some(installed_weapon));
        }
        payload = payload.with_source_house(firing_house);
        self.detonate_payload_at(
            rules,
            overlay_registry,
            payload,
            None,
            cell,
            impact,
            source_id,
            frame_effects,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn detonate_payload_at(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        payload: ProjectilePayload,
        target: Option<u64>,
        cell: (i16, i16),
        impact: ProjectileCoord,
        source_id: u64,
        frame_effects: &mut super::FrameEffects<'_>,
    ) -> bool {
        let detonation = ProjectileDetonation {
            // No bullet flies: like the other shots exploded in place, it
            // stands at its target, or nowhere for a cell.
            projectile_id: target.unwrap_or(0),
            source_id,
            target: target.map_or_else(
                || {
                    ProjectileTarget::looked_up_cell(
                        self.map.resolved_terrain.as_ref(),
                        cell.0 as u16,
                        cell.1 as u16,
                    )
                },
                ProjectileTarget::Entity,
            ),
            impact,
            payload,
            reason: ProjectileDetonationReason::ModuleWeapon,
        };
        let bridge_changed = self.commit_projectile_detonations(
            rules,
            overlay_registry,
            &[detonation],
            frame_effects,
        );
        self.apply_call_follow_ups(rules, frame_effects);
        if bridge_changed {
            self.publish_trigger_effects([
                crate::sim::trigger_runtime::TriggerEffect::BridgeStateChanged,
            ]);
        }
        true
    }

    /// A Wasm module's `DetonateWarhead`: `damage` of `warhead` around
    /// `impact` as [`apply_area_damage`] deals it outside a damage
    /// transaction, crediting `source` and its house; a bridge it breaks
    /// or mends publishes `BridgeStateChanged`, as a trigger action's
    /// damage does.
    pub fn detonate_warhead_at(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        impact: ProjectileCoord,
        damage: i32,
        warhead: &WarheadType,
        source: Option<u64>,
        frame_effects: &mut super::FrameEffects<'_>,
    ) {
        let source_house = source.and_then(|id| self.substrate.entities.get(id).map(|e| e.owner()));
        let warhead_ref = self.interner.intern(&warhead.id);
        let applied = apply_area_damage(
            self,
            rules,
            overlay_registry,
            impact,
            damage,
            warhead,
            true,
            (source.unwrap_or(RAD_NO_ATTACKER), source_house, warhead_ref),
            frame_effects,
        );
        if applied.bridge_state_changed() {
            self.publish_trigger_effects([
                crate::sim::trigger_runtime::TriggerEffect::BridgeStateChanged,
            ]);
        }
    }
}

#[cfg(all(test, tests_sim_world_t_z))]
#[path = "trigger_explosion_tests.rs"]
mod tests;
