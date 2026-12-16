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
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::superweapon::lightning_storm::LightningStorm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::wave::WaveStore;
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
    waves: &mut WaveStore,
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
    trigger_explosion_at_cell(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        main_rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        combat_light_requests,
        projectiles,
        waves,
        houses,
        effect_anims,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        lightning_storm,
        alpha_shapes,
        rules,
        weapon,
        cell,
        (RAD_NO_ATTACKER, None),
    )
}

/// [`trigger_explosion_at_waypoint`] after the waypoint's cell and
/// the weapon are resolved. A Wasm module's `DetonateWeapon`
/// ([`super::Simulation::detonate_weapon_at_cell`]) passes its cell and an
/// optional `source` (object, house) for kill credit, which the trigger
/// action never has.
fn trigger_explosion_at_cell(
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
    waves: &mut WaveStore,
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
    weapon: &WeaponType,
    cell: (i16, i16),
    source: (u64, Option<InternedId>),
) -> Option<()> {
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
            &mut *waves,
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
    let (attacker, attacker_house) = source;
    substrate.call_follow_ups.damage(DamageNote::Area {
        impact: coordinate,
        damage,
        affects_tiberium: true,
        origin: (attacker, attacker_house, warhead_ref),
    });
    Some(())
}

impl super::Simulation {
    /// A Wasm module's `DetonateWeapon`: the trigger explosion of `weapon` at
    /// `cell` (`trigger_explosion_at_cell`), crediting `source` and its
    /// house with the kills, then the damage's follow-ups, so the module
    /// reads the result at once. `false` when nothing detonates there.
    pub fn detonate_weapon_at_cell(
        &mut self,
        rules: &RuleSet,
        weapon: &WeaponType,
        cell: (i16, i16),
        source: Option<u64>,
        frame_effects: &mut super::FrameEffects<'_>,
    ) -> bool {
        let source_house = source.and_then(|id| self.substrate.entities.get(id).map(|e| e.owner()));
        let detonated = trigger_explosion_at_cell(
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &mut self.terrain_objects,
            &self.ore_growth_config,
            &mut self.ore_growth_state,
            &self.session,
            &mut self.scenario_rng,
            &mut self.main_rng,
            &mut self.native_unique_ids,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &mut self.combat_light_requests,
            &mut self.projectiles,
            &mut self.waves,
            &mut self.houses,
            &self.effect_anims,
            &mut self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            &mut self.map.overlay_grid,
            &mut self.map.smudge_grid,
            &mut self.dirty_cells,
            &self.lightning_storm,
            &mut self.alpha_shapes,
            rules,
            weapon,
            cell,
            (source.unwrap_or(RAD_NO_ATTACKER), source_house),
        );
        self.apply_call_follow_ups(rules, frame_effects);
        detonated.is_some()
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
