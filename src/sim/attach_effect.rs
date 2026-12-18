//! One attached AttachEffect instance: its remaining duration and the delays
//! that re-create or end it.
//!
//! Native identity: Phobos `AttachEffectClass`
//! (`src/New/Entity/AttachEffectClass.{h,cpp}`). `AI()` runs one phase per
//! frame in a fixed order: an initial delay, then a pending re-creation delay,
//! then a queued duration refresh, then the duration tick. `RefreshDuration`
//! takes the override, the type's `Duration` and the two duration multipliers.
//!
//! This module owns the timing state and the per-frame AI walk, including the
//! animation each effect shows. Stat multipliers, tint rendering and discard
//! conditions read this state from their own owners.

use crate::rules::attach_effect::AttachEffectType;
use crate::rules::phobos_shields::AffectedHouse;
#[cfg(all(test, tests_sim_a_b))]
use crate::sim::world::Simulation;

pub use vera20k_sim_world::sim::attach_effect_state::{
    AttachAnimState, AttachEffectInstance, AttachEffectList, AttachEffectParams, AttachOutcome,
    AttachPolicy, AttachSource, divide_i32, scale_i32,
};
pub(crate) use vera20k_sim_world::sim::attach_effect_state::{
    AttachEffectDurationFactors, AttachEffectWeaponShot,
};
use vera20k_sim_world::sim::attach_effect_state::{cpp_i32, paired};

mod combat;
mod stats;
mod update;

pub(crate) use combat::apply_unkillable_clamp;
pub(crate) use combat::apply_weapon_attach_effects;
pub(crate) use combat::attach_effect_armor_multiplier;
pub(crate) use combat::weapon_attach_effects_allow;
pub(crate) use stats::PhobosStatMultipliers;
pub(crate) use update::phobos_attach_effects_on_owner_change;
pub(crate) use update::record_phobos_attach_damage;
pub(crate) use update::record_phobos_attach_firing;
pub(crate) use update::{AttachEffectAnimOwners, update_phobos_attach_effects_temporal};

/// The duration factors of one instance from its own invoker and the target.
/// The invoker is absent for a self-owned effect, as `Invoker` is null there.
pub(crate) fn attach_effect_duration_factors(
    entities: &crate::sim::entity_store::EntityStore,
    interner: &crate::sim::intern::StringInterner,
    houses: &crate::sim::houses::Houses,
    target_id: u64,
    invoker: Option<u64>,
    rules: &crate::rules::ruleset::RuleSet,
) -> AttachEffectDurationFactors {
    let armor = entities.get(target_id).map_or(1.0, |target| {
        crate::sim::combat::current_armor_multiplier(
            entities,
            interner,
            houses,
            rules,
            target_id,
            target.phobos_armor_multiplier(),
        )
    });
    let firepower = invoker
        .and_then(|id| entities.get(id))
        .map_or(1.0, |entity| {
            crate::sim::combat::crit::current_firepower_multiplier(
                entities, interner, houses, rules, entity,
            )
        });
    AttachEffectDurationFactors { firepower, armor }
}

/// `AttachEffectClass::CreateAndAttach` (`AttachEffectClass.cpp:883..898`)
/// gates every attach site before the cumulative decision: an active Iron
/// Curtain or Force Shield needs the type's matching penetration flag,
/// `AffectsTarget` must admit the target's class, and `AffectTypes` (when
/// non-empty) then `IgnoreTypes` filter the target's type id.
pub fn can_attach_effect(
    category: crate::rules::object_type::ObjectCategory,
    invulnerability: Option<&crate::sim::superweapon::invulnerability::InvulnerabilityState>,
    object: &crate::rules::object_type::ObjectType,
    effect: &AttachEffectType,
    frame: u32,
) -> bool {
    if crate::sim::superweapon::invulnerability::is_invulnerable(invulnerability, frame) {
        // `pTarget->ForceShielded ? PenetratesForceShield.Get(PenetratesIronCurtain) : PenetratesIronCurtain`.
        let kind = invulnerability.expect("active invulnerability").kind();
        let penetrates =
            if kind == crate::sim::superweapon::invulnerability::InvulnKind::ForceShield {
                effect.penetrates_force_shield()
            } else {
                effect.penetrates_iron_curtain
            };
        if !penetrates {
            return false;
        }
    }
    if !effect.affects_target.allows(category) {
        return false;
    }
    if !effect.affect_types.is_empty()
        && !effect
            .affect_types
            .iter()
            .any(|name| name.eq_ignore_ascii_case(&object.id))
    {
        return false;
    }
    !effect
        .ignore_types
        .iter()
        .any(|name| name.eq_ignore_ascii_case(&object.id))
}

/// Phobos attaches a techno type's `AttachEffect.AttachTypes` once when the
/// entity is created, pairing `DurationOverrides`, `Delays`, `InitialDelays`
/// and `RecreationDelays` by index. `source` is the invoking pair when the
/// attachment came from outside (a warhead or weapon); a type's own list has
/// none. Each entry passes [`can_attach_effect`] first, as `CreateAndAttach`
/// does for every attach site.
pub(crate) fn attach_initial_effects(
    list: &mut AttachEffectList,
    category: crate::rules::object_type::ObjectCategory,
    invulnerability: Option<&crate::sim::superweapon::invulnerability::InvulnerabilityState>,
    object: &crate::rules::object_type::ObjectType,
    rules: &crate::rules::ruleset::RuleSet,
    frame: u32,
    source: Option<AttachSource>,
    existing_factors: &[AttachEffectDurationFactors],
    incoming: AttachEffectDurationFactors,
) -> usize {
    attach_named_effects(
        list,
        object.attach_effect_attach_types(),
        object.attach_effect_duration_overrides(),
        object.attach_effect_delays(),
        object.attach_effect_initial_delays(),
        object.attach_effect_recreation_delays(),
        category,
        invulnerability,
        object,
        rules,
        frame,
        source,
        existing_factors,
        incoming,
    )
}

/// The owner country's `AttachEffect.AttachTypes` list, attached to a created
/// techno as the type's own list is: a self-owned effect with no warhead
/// source (`TechnoExt::InitializeAttachEffects`, `Body.Internal.cpp:157`).
pub(crate) fn attach_country_effects(
    list: &mut AttachEffectList,
    category: crate::rules::object_type::ObjectCategory,
    invulnerability: Option<&crate::sim::superweapon::invulnerability::InvulnerabilityState>,
    object: &crate::rules::object_type::ObjectType,
    rules: &crate::rules::ruleset::RuleSet,
    frame: u32,
    country: &str,
    existing_factors: &[AttachEffectDurationFactors],
    incoming: AttachEffectDurationFactors,
) -> usize {
    attach_named_effects(
        list,
        rules.country_attach_effect_types(country),
        rules.country_attach_effect_duration_overrides(country),
        rules.country_attach_effect_delays(country),
        rules.country_attach_effect_initial_delays(country),
        rules.country_attach_effect_recreation_delays(country),
        category,
        invulnerability,
        object,
        rules,
        frame,
        None,
        existing_factors,
        incoming,
    )
}

#[allow(clippy::too_many_arguments)]
fn attach_named_effects(
    list: &mut AttachEffectList,
    names: &[String],
    overrides: &[i32],
    delays: &[i32],
    initial_delays: &[i32],
    recreation_delays: &[i32],
    category: crate::rules::object_type::ObjectCategory,
    invulnerability: Option<&crate::sim::superweapon::invulnerability::InvulnerabilityState>,
    object: &crate::rules::object_type::ObjectType,
    rules: &crate::rules::ruleset::RuleSet,
    frame: u32,
    source: Option<AttachSource>,
    existing_factors: &[AttachEffectDurationFactors],
    incoming: AttachEffectDurationFactors,
) -> usize {
    if !rules.phobos() || names.is_empty() {
        return 0;
    }
    let policy = AttachPolicy {
        replace_longer_duration: rules.attach_effect_globals().replace_longer_duration,
        ..AttachPolicy::default()
    };
    let catalog = rules.attach_effect_types();
    let mut attached = 0;
    let mut factors = existing_factors.to_vec();
    for (index, name) in names.iter().enumerate() {
        let Some(type_index) = catalog.index_of(name) else {
            continue;
        };
        let effect = &catalog.types()[type_index];
        if !can_attach_effect(category, invulnerability, object, effect, frame) {
            continue;
        }
        let params = AttachEffectParams {
            duration_override: paired(overrides, index, 0),
            delay: paired(delays, index, 0),
            initial_delay: paired(initial_delays, index, 0),
            recreation_delay: paired(recreation_delays, index, -1),
        };
        let outcome = list.attach(
            type_index, params, effect, policy, source, &factors, incoming,
        );
        if outcome.attached_index().is_some() {
            attached += 1;
            factors.push(incoming);
        }
    }
    attached
}

/// Phobos `GeneralUtils::SafeMultiply(int, double)`: the product clamped to
/// the `int` range, then MSVC's cast. The Wasm module range multiplier uses
/// it in every build.
fn safe_multiply(value: i32, multiplier: f64) -> i32 {
    let product = f64::from(value) * multiplier;
    if product > f64::from(i32::MAX) {
        i32::MAX
    } else if product < f64::from(i32::MIN) {
        i32::MIN
    } else {
        cpp_i32(product)
    }
}

/// Choose whose range effects apply to a shot. An open-topped transport
/// can lend its modifiers while the boarding link survives, including
/// after aircraft unload. Cargo and garrison membership alone never
/// qualify. The type setting overrides the global default.
pub(crate) fn range_modifier_source<'a>(
    entity: &'a crate::sim::game_entity::GameEntity,
    entities: Option<&'a crate::sim::entity_store::EntityStore>,
    rules: &crate::rules::ruleset::RuleSet,
    interner: &crate::sim::intern::StringInterner,
) -> &'a crate::sim::game_entity::GameEntity {
    if !rules.phobos() {
        return entity;
    }
    let Some(entities) = entities else {
        return entity;
    };
    let Some(transport_id) = entity.passenger_role().transporter() else {
        return entity;
    };
    let Some(transport) = entities.get(transport_id) else {
        return entity;
    };
    let Some(kind) = interner.object_type(transport.type_ref(), rules) else {
        return entity;
    };
    let enabled = kind.open_topped_use_transport_range_modifiers().unwrap_or(
        rules
            .attach_effect_globals()
            .open_topped_use_transport_range_modifiers,
    );
    if enabled && kind.open_topped {
        transport
    } else {
        entity
    }
}

/// Phobos `WeaponTypeExt::GetRangeWithModifiers`'s AttachEffect arm: every
/// active effect whose weapon lists admit `weapon` multiplies the range (in
/// leptons, clamped) and sums its `WeaponRange.ExtraRange`; the summed cells
/// are converted to leptons and added after every multiplier, and the result
/// floors at zero. The `-512` always-in-range sentinel returns before the
/// fold, and a type with nothing to add leaves the range untouched.
/// `entity` is the fold source [`range_modifier_source`] resolved.
///
/// Wasm module `WeaponRangeMultiplier` and `WeaponRangeExtra` modifiers on
/// `entity` (`ext_modules::modifiers`) compose as one more effect for every
/// weapon: their multiplier after the effects' multipliers, their leptons
/// beside the summed extra range, then the same floor. With the Phobos switch
/// off and no modules, the range reads as before.
pub fn range_with_attach_effects(
    entity: &crate::sim::game_entity::GameEntity,
    weapon: &str,
    range: i32,
    rules: &crate::rules::ruleset::RuleSet,
) -> i32 {
    const WEAPON_RANGE_ALWAYS_IN_RANGE_LEPTONS: i32 = -512;
    if range == WEAPON_RANGE_ALWAYS_IN_RANGE_LEPTONS {
        return range;
    }
    // VERA's Extra Upgrade Crates: the Range crates taken, before the
    // effects; none leaves the range untouched.
    let crates = &entity.seldom.crate_multipliers;
    let range = if range > 0 && crates.has_range() {
        (f64::from(range) * crates.range_factor()).min(f64::from(i32::MAX / 2)) as i32
    } else {
        range
    };
    let module = entity.module_range_terms();
    let mut range = if rules.phobos() && entity.phobos_stat_multipliers().has_range_modifier {
        let effects = rules.attach_effect_types().types();
        let mut range = range;
        let mut extra_range = 0.0;
        for (_, effect) in entity.phobos_attach_effects().active_effects(effects) {
            if !effect.has_range_modifier() {
                continue;
            }
            if !effect.weapon_range_allow_weapons.is_empty()
                && !effect
                    .weapon_range_allow_weapons
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case(weapon))
            {
                continue;
            }
            if effect
                .weapon_range_disallow_weapons
                .iter()
                .any(|name| name.eq_ignore_ascii_case(weapon))
            {
                continue;
            }
            range = safe_multiply(range, effect.weapon_range_multiplier.max(0.0));
            extra_range += effect.weapon_range_extra_range;
        }
        let (range, module_extra) = match module {
            Some((multiplier, extra)) => (safe_multiply(range, multiplier), extra),
            None => (range, 0),
        };
        // `Math::max(range, 0)` (`WeaponType/Body.cpp:467`).
        range
            .wrapping_add(cpp_i32(extra_range * 256.0))
            .wrapping_add(module_extra)
            .max(0)
    } else {
        match module {
            None => range,
            Some((multiplier, extra)) => {
                safe_multiply(range, multiplier).wrapping_add(extra).max(0)
            }
        }
    };
    // Kratos `TechnoClass::In_WeaponRange` / `In_Range` (`0x7012DF`,
    // `0x6F72E3`): `range += (int)(RangeCell * 256); range = (int)(range *
    // RangeMultiplier)` after the stock value, independent of Phobos.
    if rules.kratos() && !entity.kratos_attach_effects().is_empty() {
        let stats = entity.kratos_ae_stats();
        if stats.range_multiplier != 1.0 || stats.range_cell != 0.0 {
            let cell = (stats.range_cell * 256.0) as i32;
            range = (f64::from(range.wrapping_add(cell)) * stats.range_multiplier) as i32;
        }
    }
    range.max(0)
}

/// Phobos `EnumFunctions::CanTargetHouse` with a nullable source: the
/// shared port handles a known source; a hit with none follows the enemy
/// bucket, as the AttachEffect branch has always read it.
fn affects_house(
    flags: AffectedHouse,
    source: Option<crate::sim::intern::InternedId>,
    target: crate::sim::intern::InternedId,
    houses: &crate::sim::houses::Houses,
    alliances: &crate::sim::house_diplomacy::HouseAlliances,
    interner: &crate::sim::intern::StringInterner,
) -> bool {
    let Some(source) = source else {
        return flags.contains(AffectedHouse::ENEMIES);
    };
    crate::sim::combat::can_target_house(flags, source, target, houses, alliances, interner)
}

#[cfg(all(test, tests_sim_a_b))]
mod tests;
