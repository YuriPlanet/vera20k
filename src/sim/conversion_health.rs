//! Conversion health ownership: native5F5C60, Unit73992B..953 and Building
//! 449E64..74/44A010..39. Original-byte comparisons: spatial_oracle/conversion_health.
//! Actual health and Object+70 reset together; source reservations are not copied.

use crate::rules::object_type::ObjectType;
use crate::sim::game_entity::GameEntity;
use crate::util::native_x87::X87Chop53;

#[derive(Debug, Clone, Copy)]
pub(crate) enum ConversionKind {
    Unit,
    Building,
}

/// Original signed-dword result, including _ftol's low-EAX consumption.
/// The native health ratio reads source ObjectType.Strength, not Health.max.
pub(crate) fn native_health(
    current: i32,
    source_strength: i32,
    destination_strength: i32,
    kind: ConversionKind,
) -> i32 {
    // 5F5C60 has no zero-divisor branch. Masked x87 produces infinity/NaN;
    // _ftol returns integer indefinite (low EAX0), then the caller clamps1.
    // Both zero/nonzero numerator paths execute in the original-byte corpus.
    if source_strength == 0 {
        return 1;
    }
    let ratio = X87Chop53::div(
        X87Chop53::load_i32(current),
        X87Chop53::load_i32(source_strength),
    )
    .expect("nonzero signed Strength produces a finite ratio");
    let ratio = match kind {
        ConversionKind::Unit => ratio,
        ConversionKind::Building => X87Chop53::load_f64(
            X87Chop53::store_f64(ratio).expect("signed-dword ratio fits binary64"),
        )
        .expect("stored finite ratio"),
    };
    let product = X87Chop53::mul(ratio, X87Chop53::load_i32(destination_strength));
    let integer = X87Chop53::ftol_i64(product)
        .expect("product of signed-dword ratio and Strength fits signed64");
    (integer as i32).max(1)
}

/// Under [`crate::rules::ruleset::RuleSet::rounds_deploy_health`]: the
/// destination keeps the source's share of its Strength rounded to the
/// nearest point, at least 1, so a damaged unit that deploys or undeploys
/// between types of the same Strength keeps its Health. Natively the chopped
/// ratio and product ([`native_health`]) lose a point from nearly every
/// damaged value (999 of 1000 becomes 998). A non-positive Strength or
/// Health (no retail type) keeps the native result.
pub(crate) fn rounded_health(
    current: i32,
    source_strength: i32,
    destination_strength: i32,
    kind: ConversionKind,
) -> i32 {
    if current <= 0 || source_strength <= 0 || destination_strength <= 0 {
        return native_health(current, source_strength, destination_strength, kind);
    }
    let source = i64::from(source_strength);
    let rounded =
        (2 * i64::from(current) * i64::from(destination_strength) + source) / (2 * source);
    i32::try_from(rounded).unwrap_or(i32::MAX).max(1)
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ConversionHealth(i32);

impl ConversionHealth {
    /// Ares in-place conversion1004370E..10043752 stores the source ratio
    /// as a double before calling ObjectClass::SetHealthFraction5F5C80.
    /// Keep that setter with Health; deploy conversions have another clamp.
    pub(crate) fn capture_in_place(
        source_health: crate::sim::combat::Health,
        source_type: &ObjectType,
        destination_type: &ObjectType,
    ) -> Self {
        let fraction = crate::util::native_x87::MaskedX87Chop53::store_f64_masked_chop(
            source_health.ratio(source_type.strength),
        );
        let mut health = source_health;
        health.set_fraction(fraction, destination_type.strength);
        Self(health.current())
    }

    pub(crate) fn capture(
        source_health: crate::sim::combat::Health,
        source_type: &ObjectType,
        destination_type: &ObjectType,
        kind: ConversionKind,
        rounds: bool,
    ) -> Self {
        let convert = if rounds {
            rounded_health
        } else {
            native_health
        };
        Self(convert(
            source_health.current(),
            source_type.strength,
            destination_type.strength,
            kind,
        ))
    }

    /// Health on a newly constructed, not-yet-inserted object: updates the
    /// constructed row's health and seeds `EstimatedHealth` from it.
    pub(crate) fn apply_before_store(self, destination_hot: &mut crate::sim::entity_store::HotRow) {
        destination_hot.health_mut().set(self.0);
        destination_hot.sync_constructed_estimated_health(self.0);
    }

    /// Health and EstimatedHealth on an already-stored converted object:
    /// `UnitClass::Deploy` stores them at `0x00739946..0x00739953`,
    /// `BuildingClass::Mission_Selling` (undeploy) at `0x0044A02C..0x0044A039`.
    pub(crate) fn apply_in_store(
        self,
        entities: &mut crate::sim::entity_store::EntityStore,
        id: u64,
    ) {
        if let Some(health) = entities.health_mut(id) {
            health.set(self.0);
        }
        if let Some(estimated) = entities.estimated_health_mut(id) {
            estimated.reset(self.0);
        }
    }
}

#[cfg(all(test, tests_sim_c_g))]
#[path = "conversion_health_tests.rs"]
mod tests;
