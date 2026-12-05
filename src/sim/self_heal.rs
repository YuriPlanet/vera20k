//! Phobos `TechnoExt::ApplyGainedSelfHeal` / `DrawSelfHealPips` shared
//! decisions: which stock house-heal arm a techno receives and how many
//! contributing buildings its owner may draw on.
//!
//! The stock arm counters (`HouseClass+0x164/+0x168`) remain their owner in
//! `HouseState`; this module only sums them in native House-array order and
//! applies Phobos' optional cap and sharing rules.

use crate::rules::object_type::{ObjectType, SelfHealGainType};
use crate::rules::ruleset::RuleSet;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::house_state::HouseState;
use crate::sim::houses::Houses;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::scenario_session::ScenarioSession;

/// The stock house self-heal arm a techno uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelfHealArm {
    Infantry,
    Units,
}

impl SelfHealArm {
    pub fn frames(self, rules: &RuleSet) -> i32 {
        match self {
            Self::Infantry => rules.general.self_heal_infantry_frames,
            Self::Units => rules.general.self_heal_unit_frames,
        }
    }

    pub fn amount(self, rules: &RuleSet) -> i32 {
        match self {
            Self::Infantry => rules.general.self_heal_infantry_amount,
            Self::Units => rules.general.self_heal_unit_amount,
        }
    }

    fn count(self, house: &HouseState) -> i32 {
        match self {
            Self::Infantry => house.self_heal_infantry(),
            Self::Units => house.self_heal_units(),
        }
    }
}

/// `TechnoExt::SelfHealGainType.Get(default)`: the explicit type first, then
/// the original class default. `None` means no house self-heal at all.
pub fn gain_arm(object: &ObjectType) -> Option<SelfHealArm> {
    match object.self_heal_gain_type()? {
        SelfHealGainType::NoHeal => None,
        SelfHealGainType::Infantry => Some(SelfHealArm::Infantry),
        SelfHealGainType::Units => Some(SelfHealArm::Units),
    }
}

/// The house count `countSelfHealing` / `hasSelfHeal` accumulates for `arm`.
///
/// `cap` is `None` for the pip test and `Some(max(value, 1))` for healing;
/// each contribution is tested after the add, so a cap can stop the walk
/// before later houses are visited. Houses are visited in native registration
/// order, and `IsAlliedWith` is asked on the contributing house about the
/// owner, as Phobos does.
pub fn contributor_count(
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    alliances: &HouseAlliances,
    owner: InternedId,
    arm: SelfHealArm,
    rules: &RuleSet,
    cap: Option<i32>,
) -> i32 {
    let Some(owner_house) = houses.get(&owner) else {
        return 0;
    };
    if !rules.general.gain_self_heal_allow_multiplay_passive && owner_house.multiplay_passive() {
        return 0;
    }

    let mut count = arm.count(owner_house);
    if let Some(cap) = cap
        && count >= cap
    {
        return cap;
    }

    // Admitted once at session construction; not a live raw GameMode read.
    let is_campaign = !session.rule_policy().bootstrap().uses_multiplayer_rules();
    let from_player = rules.general.gain_self_heal_from_player_control
        && is_campaign
        && (owner_house.is_human() || owner_house.player_control());
    let from_allies = rules.general.gain_self_heal_from_allies;
    if !from_player && !from_allies {
        return count;
    }

    for other in houses.order() {
        if *other == owner {
            continue;
        }
        let Some(house) = houses.get(other) else {
            continue;
        };
        let player_controlled = house.is_human() || house.player_control();
        let admitted = (from_player && player_controlled)
            || (from_allies
                && (!is_campaign || !player_controlled)
                && alliances.is_allied(interner, *other, owner));
        if !admitted {
            continue;
        }
        count = count.wrapping_add(arm.count(house));
        if let Some(cap) = cap
            && count >= cap
        {
            return cap;
        }
    }
    count
}
