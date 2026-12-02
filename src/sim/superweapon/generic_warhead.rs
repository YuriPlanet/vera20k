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
use crate::sim::combat::{CombatLightRequest, RAD_NO_ATTACKER, detonation_anim};
use crate::sim::intern::InternedId;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::world::Simulation;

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
    sim: &mut Simulation,
    rules: &'r RuleSet,
    owner: InternedId,
    sw: &SuperWeaponType,
    cell: (u16, u16),
) -> Option<GenericWarheadBlast<'r>> {
    if !can_launch(sim.map.resolved_terrain.as_ref(), rules, sw, cell) {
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
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &sim.power_states,
        &sim.super_weapons,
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
    let [x, y, z] = super::deck_coords(sim.map.resolved_terrain.as_ref(), cell);
    let warhead_ref = sim.interner.intern(&warhead.id);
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
    sim: &mut Simulation,
    rules: &RuleSet,
    blast: &GenericWarheadBlast<'_>,
    crit_active: bool,
) {
    // Ares selects its damage animation and flash after DamageArea (which
    // may synchronously destroy the source or change the target's land).
    let land = detonation_anim::land_at(
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        blast.impact,
    );
    if let Some(effect) = detonation_anim::explosion_effect(
        &mut sim.interner,
        &mut sim.scenario_rng,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        &sim.lightning_storm,
        rules,
        blast.warhead,
        blast.damage,
        land,
        blast.impact,
        blast.impact,
        crit_active,
    ) {
        crate::sim::world::damage_consequences::admit_explosion_effect(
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
            &mut sim.waves,
            &mut sim.houses,
            &sim.effect_anims,
            &mut sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            rules,
            effect,
        );
    }
    sim.combat_light_requests.emit(CombatLightRequest::Impact {
        target_id: None,
        damage: blast.damage,
        warhead_ref: blast.warhead_ref,
        coord: blast.impact,
        force_create: false,
        flags: 0,
    });
}
