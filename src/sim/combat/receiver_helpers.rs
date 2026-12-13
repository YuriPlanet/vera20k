//! Damage-receiver uncloaking and detonation source-house lookup helpers.

use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::InternedId;
use crate::sim::projectile::{ProjectileDetonation, ProjectileStore};
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::techno_ai_cloak::emit_configured_cloak_sound;

/// Uncloak a damage receiver with sound enabled when damage lands.
pub(super) fn start_uncloaking_for_damage(
    substrate: &mut ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    target_id: u64,
    rules: &RuleSet,
    current_tick: u64,
    sound_enabled: bool,
) {
    let now = current_tick as i32;
    let object = substrate
        .entities
        .get(target_id)
        .and_then(|target| interner.object_type(target.type_ref(), rules));
    let cloaking_speed = object.map_or(1, |object| object.cloaking_speed);
    let cloaking_stages = object.map_or(rules.general.cloaking_stages, |object| {
        object.cloaking_stages(rules.general.cloaking_stages)
    });
    let surfaced = substrate.update_cloak(target_id, |cloak| {
        cloak.start_uncloaking(now, cloaking_speed, cloaking_stages, false)
    });
    if surfaced.is_some_and(|result| result.play_sound) && sound_enabled {
        emit_configured_cloak_sound(&*substrate, &mut *sounds, target_id, rules, object, true);
    }
}

/// Resolve the firing house for a detonation, falling back to the projectile's
/// retained firer house under Phobos when the firing unit has already expired.
pub(super) fn detonation_source_house(
    entities: &EntityStore,
    projectiles: &ProjectileStore,
    detonation: &ProjectileDetonation,
    phobos: bool,
) -> Option<InternedId> {
    entities
        .get(detonation.source_id)
        .map(|source| source.owner())
        .or_else(|| {
            phobos.then(|| {
                detonation.payload.source_house().or_else(|| {
                    projectiles
                        .get(detonation.projectile_id)
                        .filter(|projectile| projectile.source_id() == detonation.source_id)
                        .and_then(|projectile| projectile.phobos_firer_house())
                })
            })?
        })
}
