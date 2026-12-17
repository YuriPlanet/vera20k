//! State that `miner` owns.

/// Ore/gem presentation classification; not a native TiberiumClass identity.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum ResourceType {
    Ore,
    Gem,
}

/// One discrete cargo bale carried by a miner.
///
/// Each harvest tick pops one bale worth of resource from the map cell and
/// pushes it into the miner's cargo hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CargoBale {
    /// Native StorageClass slot. Grouping and payment use this identity;
    /// multiple types can have the same ore/gem presentation classification.
    pub tiberium_type: crate::rules::tiberium_type::TiberiumTypeId,
    /// Presentation only: native Storage slot 1 is gems; the other slots are ore.
    pub resource_type: ResourceType,
    pub value: u16,
}

impl CargoBale {
    /// Unit Harvest_Ore_Tick73D450 and Infantry Harvest522E70 preserve the
    /// Cell's native Tiberium index when storing the reduction. Value comes
    /// from that TiberiumClass; Image does not change Storage slot identity.
    /// Native executions: spatial_oracle/harvest_field.json ore_tick rows.
    pub fn from_reduction(
        reduction: crate::sim::tiberium::tiberium_state::ReduceTiberiumOutcome,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> Option<Self> {
        if reduction.removed_amount == 0 {
            return None;
        }
        Self::of_type(reduction.tiberium_type?, reduction.resource_type?, rules)
    }

    /// One bale of a native Tiberium index, valued from that TiberiumClass.
    pub fn of_type(
        tiberium_type: crate::rules::tiberium_type::TiberiumTypeId,
        resource_type: ResourceType,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> Option<Self> {
        let ty = rules.tiberium_types.get(tiberium_type)?;
        Some(Self {
            tiberium_type,
            resource_type,
            // Retain the existing whole-bale/u16 credit representation.
            value: ty.value.clamp(0, i32::from(u16::MAX)) as u16,
        })
    }
}

/// StorageClass::AddAmount @ 0x006C9690, represented as whole bales.
/// Native adds to the selected slot without clearing or capacity clamping;
/// harvesting owns its admission limit, while Full reinforcements add the
/// positive Type.Storage to a freshly zeroed hold (CreateMembers65DE7B).
/// Both holds that stand for Techno Storage (`+0x33C`), the [`Miner`]'s and
/// the [`crate::sim::slave_manager_state::SlaveLink`]'s, add through it.
pub fn add_amount(hold: &mut Vec<CargoBale>, bale: CargoBale, amount: u16) {
    hold.extend(std::iter::repeat_n(bale, usize::from(amount)));
}
