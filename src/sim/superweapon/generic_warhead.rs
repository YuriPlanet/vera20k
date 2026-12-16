//! Ares `Type=GenericWarhead`: a synchronous detonation, not a projectile.
//!
//! Source: Ares `src/Misc/SWTypes/GenericWarhead.cpp::Activate` and
//! `src/Misc/SWTypes.cpp::IsLaunchSite`. Payload dispatch also follows
//! ra2-mono TryQueueSupportWarheadSuperweapon's resolved-WH / damage / owner
//! boundary; deferred support effects are intentionally not copied here.
//! Reuse the combat receiver, animation and light owners; Ares-specific
//! warhead extensions (EMP, attached effects, etc.) are not introduced here.

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::SuperWeaponType;
use crate::rules::warhead_type::WarheadType;
use crate::sim::anim_class::EffectAnims;
use crate::sim::combat::{CombatLightRequest, RAD_NO_ATTACKER, detonation_anim};
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::superweapon::lightning_storm::LightningStorm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
#[cfg(all(test, tests_sim_superweapon))]
use crate::sim::world::Simulation;
use crate::sim::world::WorldMap;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::ObjectPlacementScope;

#[cfg(all(test, tests_sim_superweapon))]
#[path = "generic_warhead_tests.rs"]
mod tests;

pub(super) fn can_launch(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    sw: &SuperWeaponType,
    (x, y): (u16, u16),
) -> bool {
    rules.super_weapon_target_policy(&sw.id).is_some()
        && sw
            .generic_warhead
            .as_ref()
            .and_then(|settings| settings.warhead.as_deref())
            .and_then(|id| rules.warhead(id))
            .is_some()
        && resolved_terrain.is_some_and(|terrain| terrain.cell(x, y).is_some())
}

/// The DamageArea a GenericWarhead launch makes ([`aim`]): `damage` of
/// `warhead` at `impact`, from `source` and the launching House.
pub(super) struct GenericWarheadBlast<'r> {
    pub(super) impact: ProjectileCoord,
    pub(super) damage: i32,
    pub(super) warhead: &'r WarheadType,
    pub(super) warhead_ref: InternedId,
    /// The first launch site in range, else none.
    pub(super) source: u64,
}

/// `GenericWarhead.cpp::Activate` for `owner`'s `sw` at `cell`, up to its
/// DamageArea: None when [`can_launch`] refuses. Otherwise answers the blast
/// at the cell's deck coordinate. Its world caller (`fire.rs`'s `launch`)
/// makes the DamageArea (`apply_area_damage`, from the blast's source and
/// `owner`), then [`detonate`].
#[must_use = "apply_area_damage the blast, then detonate it"]
pub(super) fn aim<'r>(
    entities: &EntityStore,
    interner: &mut StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    map: &WorldMap,
    power_states: &PowerStates,
    super_weapons: &SuperWeapons,
    rules: &'r RuleSet,
    owner: InternedId,
    sw: &SuperWeaponType,
    cell: (u16, u16),
) -> Option<GenericWarheadBlast<'r>> {
    if !can_launch(map.resolved_terrain.as_ref(), rules, sw, cell) {
        return None;
    }
    // ClickFire validates these before consuming readiness.
    let settings = sw
        .generic_warhead
        .as_ref()
        .expect("GenericWarhead settings");
    let warhead = rules
        .warhead(settings.warhead.as_deref().expect("bound warhead"))
        .expect("resolved warhead");
    let source = super::targeting::launch_sites(
        entities,
        interner,
        session,
        houses,
        map.resolved_terrain.as_ref(),
        power_states,
        super_weapons,
        rules,
        owner,
        sw,
    )
    .into_iter()
    .find(|(_, site)| {
        site.admits(
            (i32::from(cell.0), i32::from(cell.1)),
            rules
                .super_weapon_target_policy(&sw.id)
                .expect("extension policy")
                .range(),
        )
    })
    .map(|(id, _)| id)
    .unwrap_or(RAD_NO_ATTACKER);
    let [x, y, z] = super::deck_coords(map.resolved_terrain.as_ref(), cell);
    let warhead_ref = interner.intern(&warhead.id);
    Some(GenericWarheadBlast {
        impact: ProjectileCoord::new(x, y, z),
        damage: settings.damage,
        warhead,
        warhead_ref,
        source,
    })
}

/// The rest of Activate after the `blast`'s DamageArea, whose `crit_active`
/// it reads: the warhead's damage animation and explosion at the impact,
/// then its light.
pub(super) fn detonate(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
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
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    lightning_storm: &LightningStorm,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    blast: &GenericWarheadBlast<'_>,
    crit_active: bool,
) {
    // Ares selects its damage animation and flash after DamageArea (which
    // may synchronously destroy the source or change the target's land).
    let land = detonation_anim::land_at(
        map.resolved_terrain.as_ref(),
        &map.shared_cell_dummy,
        blast.impact,
    );
    if let Some(effect) = detonation_anim::explosion_effect(
        interner,
        rng,
        map.resolved_terrain.as_ref(),
        &map.shared_cell_dummy,
        lightning_storm,
        rules,
        blast.warhead,
        blast.damage,
        land,
        blast.impact,
        blast.impact,
        crit_active,
    ) {
        crate::sim::world::damage_consequences::admit_explosion_effect(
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
            waves,
            houses,
            effect_anims,
            &mut map.resolved_terrain,
            &map.shared_cell_dummy,
            &mut map.overlay_grid,
            &mut map.smudge_grid,
            dirty_cells,
            alpha_shapes,
            rules,
            effect,
        );
    }
    if CombatLightRequest::phobos_flash_chance_passes(rules.phobos(), Some(blast.warhead), main_rng)
    {
        combat_light_requests.emit(CombatLightRequest::Impact {
            target_id: None,
            damage: blast.damage,
            warhead_ref: blast.warhead_ref,
            coord: blast.impact,
            force_create: false,
            flags: 0,
        });
    }
}
