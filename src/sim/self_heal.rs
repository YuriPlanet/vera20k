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

/// Phobos' `checkHouse`: whether a house other than the owner contributes
/// through one of the two sharing switches.
struct SharingPolicy {
    is_campaign: bool,
    from_player: bool,
    from_allies: bool,
}

impl SharingPolicy {
    fn new(session: &ScenarioSession, owner: &HouseState, rules: &RuleSet) -> Self {
        // Admitted once at session construction; not a live raw GameMode read.
        let is_campaign = !session.rule_policy().bootstrap().uses_multiplayer_rules();
        Self {
            is_campaign,
            from_player: rules.general.gain_self_heal_from_player_control
                && is_campaign
                && (owner.is_human() || owner.player_control()),
            from_allies: rules.general.gain_self_heal_from_allies,
        }
    }

    fn active(&self) -> bool {
        self.from_player || self.from_allies
    }

    fn admits(
        &self,
        interner: &StringInterner,
        alliances: &HouseAlliances,
        owner: InternedId,
        contributor: InternedId,
        house: &HouseState,
    ) -> bool {
        if contributor == owner {
            return false;
        }
        let player_controlled = house.is_human() || house.player_control();
        (self.from_player && player_controlled)
            || (self.from_allies
                && (!self.is_campaign || !player_controlled)
                && alliances.is_allied(interner, contributor, owner))
    }
}

/// The house count `countSelfHealing` accumulates for `arm`.
///
/// `cap` is `Some(max(value, 1))` for healing; each contribution is tested
/// after the add, so a cap can stop the walk before later houses are visited.
/// Houses are visited in native registration order, and `IsAlliedWith` is
/// asked on the contributing house about the owner, as Phobos does.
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

    let sharing = SharingPolicy::new(session, owner_house, rules);
    if !sharing.active() {
        return count;
    }

    for other in houses.order() {
        let Some(house) = houses.get(other) else {
            continue;
        };
        if !sharing.admits(interner, alliances, owner, *other, house) {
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

/// Phobos `DrawSelfHealPips`' `hasSelfHeal`: true when the owner or any
/// admitted house has a positive `arm` counter. The pip is a per-house test,
/// not the signed sum [`contributor_count`] returns; a negative contributor
/// cannot hide a positive owner or ally.
pub fn has_positive_contributor(
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    alliances: &HouseAlliances,
    owner: InternedId,
    arm: SelfHealArm,
    rules: &RuleSet,
) -> bool {
    let Some(owner_house) = houses.get(&owner) else {
        return false;
    };
    if !rules.general.gain_self_heal_allow_multiplay_passive && owner_house.multiplay_passive() {
        return false;
    }
    if arm.count(owner_house) > 0 {
        return true;
    }

    let sharing = SharingPolicy::new(session, owner_house, rules);
    if !sharing.active() {
        return false;
    }

    houses.order().iter().any(|other| {
        houses.get(other).is_some_and(|house| {
            sharing.admits(interner, alliances, owner, *other, house) && arm.count(house) > 0
        })
    })
}
