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
#[cfg(all(test, tests_sim_a_b))]
pub(crate) use vera20k_sim_world::sim::attach_effect_state::range_modifier_source;
pub use vera20k_sim_world::sim::attach_effect_state::{
    range_with_attach_effects, range_with_modifiers,
};
pub use vera20k_sim_world::sim::game_entity::attach_effect_state::EffectOrigin;

use vera20k_sim_world::sim::attach_effect_state::paired;
pub use vera20k_sim_world::sim::attach_effect_state::{
    AttachAnimState, AttachEffectInstance, AttachEffectList, AttachEffectParams, AttachOutcome,
    AttachPolicy, AttachSource, divide_i32, scale_i32,
};
pub(crate) use vera20k_sim_world::sim::attach_effect_state::{
    AttachEffectDurationFactors, AttachEffectWeaponShot,
};

mod combat;
mod stats;
mod update;

pub(crate) use combat::apply_unkillable_clamp;
pub(crate) use combat::attach_effect_armor_multiplier;
pub(crate) use combat::{apply_warhead_attach_effects, apply_weapon_attach_effects};
pub(crate) use combat::{attach_effect_death_detonations, attach_effect_revenge_detonations};
pub(crate) use combat::{weapon_attach_effects_allow, weapon_attach_effects_allow_with_view};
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
    effect_admits_type(category, object, effect)
}

/// `AffectsTarget`, `AffectTypes` and `IgnoreTypes` against a techno's class
/// and type. A conversion re-checks a held effect with these alone
/// (`TechnoExt::UpdateSelfOwnedAttachEffects`).
fn effect_admits_type(
    category: crate::rules::object_type::ObjectCategory,
    object: &crate::rules::object_type::ObjectType,
    effect: &AttachEffectType,
) -> bool {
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
) -> ListedEffects {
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
) -> ListedEffects {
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

/// What attaching a type's or a country's list did.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct ListedEffects {
    /// How many effects were added, at the end of the list.
    pub(crate) attached: usize,
    /// The instances that took a refresh instead.
    pub(crate) refreshed: Vec<usize>,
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
) -> ListedEffects {
    let mut listed = ListedEffects::default();
    if !rules.phobos() || names.is_empty() {
        return listed;
    }
    let policy = AttachPolicy {
        replace_longer_duration: rules.attach_effect_globals().replace_longer_duration,
        ..AttachPolicy::default()
    };
    let catalog = rules.attach_effect_types();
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
            listed.attached += 1;
            factors.push(incoming);
        }
        listed
            .refreshed
            .extend_from_slice(outcome.refreshed_indices());
    }
    listed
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
