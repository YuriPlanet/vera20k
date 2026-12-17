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
    let surfaced = substrate.entities.update_cloak(target_id, |cloak| {
        cloak.start_uncloaking(now, cloaking_speed, cloaking_stages, false)
    });
    if surfaced.is_some_and(|result| result.play_sound) && sound_enabled {
        emit_configured_cloak_sound(&*substrate, &mut *sounds, target_id, rules, object, true);
    }
}

/// Kratos `SetAnimOwner(pAnim, pBullet)` / `SetAnimCreater(pAnim, pBullet)`
/// (`Ext/Helper/Status.cpp`): a bullet-created warhead animation takes the
/// bullet's retained source house (`pSourceHouse`, initialised from
/// `Owner->Owner` and overridden by `SetSourceHouse`) and the living firing
/// Techno as creator.
pub(in crate::sim::combat) fn kratos_bullet_anim_identity(
    entities: &EntityStore,
    projectiles: &ProjectileStore,
    detonation: &ProjectileDetonation,
) -> (Option<InternedId>, Option<u64>) {
    let owner_house = if detonation.payload.kratos_source_house_explicit() {
        // `SetSourceHouse(pBullet, pAnim->Owner)` overwrote the bullet
        // status's source house, preserving an explicit null.
        detonation.payload.source_house()
    } else {
        projectiles
            .get(detonation.projectile_id)
            .filter(|projectile| projectile.source_id() == detonation.source_id)
            .and_then(|projectile| projectile.phobos_firer_house())
            .or_else(|| detonation.payload.source_house())
            .or_else(|| {
                entities
                    .get(detonation.source_id)
                    .map(|source| source.owner())
            })
    };
    let creator = (!crate::sim::anim_class::kratos_damage::kratos_techno_dead(
        entities,
        detonation.source_id,
    ))
    .then_some(detonation.source_id);
    (owner_house, creator)
}

/// Resolve the firing house for a detonation, falling back to the projectile's
/// retained firer house when the firing unit has already expired. That
/// fallback belongs to Phobos and Kratos; both keep the source house on the
/// bullet and read it when the live object is gone (`Kratos` `0x469A75`).
pub(super) fn detonation_source_house(
    entities: &EntityStore,
    projectiles: &ProjectileStore,
    detonation: &ProjectileDetonation,
    rules: &RuleSet,
) -> Option<InternedId> {
    // Phobos `AnimClass::AI` picks the cached `InvokerHouse` before the
    // invoker's current owner (`Hooks.cpp:108-120`) and hands it to the
    // synthetic bullet as `FirerHouse`. Honour that explicit house before
    // consulting the live source object. Kratos's `SetSourceHouse` likewise
    // overrides the status source house, including an explicit null.
    if rules.phobos()
        && let Some(house) = detonation.payload.source_house()
    {
        return Some(house);
    }
    if rules.kratos() && detonation.payload.kratos_source_house_explicit() {
        return detonation.payload.source_house();
    }
    let retain_firer_house = rules.phobos() || rules.kratos();
    entities
        .get(detonation.source_id)
        .map(|source| source.owner())
        .or_else(|| {
            retain_firer_house.then(|| {
                detonation.payload.source_house().or_else(|| {
                    projectiles
                        .get(detonation.projectile_id)
                        .filter(|projectile| projectile.source_id() == detonation.source_id)
                        .and_then(|projectile| projectile.phobos_firer_house())
                })
            })?
        })
}
