//! The Ares `WarheadTypeExt::Detonate` boundary around area damage.
//!
//! Ares runs `applyRipples`, `applyIronCurtain`, `applyEMP` and
//! `applyAttachedEffect` ahead of `MapClass::DamageArea`, so a warhead's own
//! `AttachEffect` — an armour multiplier included — reaches the target for
//! that same strike.

use super::ReceiverRun;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::warhead_type::WarheadType;
use crate::sim::combat::DeathEffects;
use crate::sim::intern::InternedId;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::world::Simulation;

/// `applyRipples` and `applyAttachedEffect`, before the receivers.
pub(super) fn before_damage(
    world: &mut Simulation,
    rules: &RuleSet,
    impact: ProjectileCoord,
    warhead: &WarheadType,
    source_house: Option<InternedId>,
) {
    world.ares_apply_ripples([impact.x, impact.y, impact.z], warhead);
    world.apply_ares_attach_effect_detonation(impact, source_house, warhead, rules);
}

/// `applyIronCurtain` and `applyEMP`, after the receivers.
///
/// Neither changes this strike's damage. Ares' curtain branch deals its own
/// `damage` before curtaining, so the grant passes zero here and a curtain
/// warhead bites once instead of twice.
pub(super) fn after_damage(
    world: &mut Simulation,
    run: &mut ReceiverRun<'_>,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    impact: ProjectileCoord,
    warhead: &WarheadType,
    source: u64,
    source_house: Option<InternedId>,
    death: &mut DeathEffects,
) {
    world.apply_ares_iron_curtain_detonation(
        run,
        impact,
        source_house,
        warhead,
        0,
        rules,
        overlay_registry,
        death,
    );
    world.apply_ares_emp_detonation(impact, Some(source), warhead, rules, run.effects());
}
