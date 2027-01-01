//! Phobos `SWTypeExt` fields beyond the availability gates.
//!
//! Source: Phobos `src/Ext/SWType/Body.h`, `Body.cpp` and
//! `FireSuperWeapon.cpp`. The ordered Rules pass retains every value per
//! superweapon type; the game reads them only while [`RuleSet::phobos`] is on.
//!
//! [`RuleSet::phobos`]: crate::rules::ruleset::RuleSet::phobos

use crate::rules::superweapon_influence::SuperWeaponInfluence;
use crate::rules::superweapon_targeting::HouseMask;
use crate::rules::superweapon_type::{PhobosSuperWeaponAvailability, TechnoTypeReference};
use crate::util::native_x87::NativeF64Bits;

/// `WeightedRollsHandler` inputs: roll chances and per-roll weight lists.
/// An empty weight list selects the deterministic path; otherwise an empty
/// chance list performs one roll with chance 1.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PhobosWeightedRolls {
    #[serde(default)]
    pub chances: Vec<NativeF64Bits>,
    #[serde(default)]
    pub weights: Vec<Vec<i32>>,
}

impl PhobosWeightedRolls {
    /// Whether the random path runs (`RandomWeightsData.size() > 0`).
    pub fn is_random(&self) -> bool {
        !self.weights.is_empty()
    }

    /// `WeightedRollsHandler`: for each roll `i`, draw one `RandomDouble`;
    /// skip when `!rollOnce && dice > chances[i]`; else choose an entry from
    /// `weights[min(weights.len() - 1, i)]`. An index past `item_count` is
    /// ignored, as Phobos does.
    pub fn rolled_indices(
        &self,
        item_count: usize,
        mut next_double: impl FnMut() -> f64,
    ) -> Vec<usize> {
        if self.weights.is_empty() {
            return (0..item_count).collect();
        }
        let (roll_count, roll_once) = if self.chances.is_empty() {
            (1, true)
        } else {
            (self.chances.len(), false)
        };
        let mut indices = Vec::new();
        for i in 0..roll_count {
            let dice = next_double();
            if !roll_once
                && self
                    .chances
                    .get(i)
                    .is_none_or(|chance| dice > f64::from_bits(chance.bits()))
            {
                continue;
            }
            let weight_index = self.weights.len().saturating_sub(1).min(i);
            let Some(choice) = choose_one_weighted(dice, &self.weights[weight_index]) else {
                continue;
            };
            if choice < item_count {
                indices.push(choice);
            }
        }
        indices
    }
}

/// `GeneralUtils::ChooseOneWeighted`: weighted choice over integer weights
/// with the native binary32 running sums and a binary64 `dice` comparison.
pub fn choose_one_weighted(dice: f64, weights: &[i32]) -> Option<usize> {
    let mut sum = 0.0_f32;
    for weight in weights {
        sum += *weight as f32;
    }
    let mut sum2 = 0.0_f32;
    for (index, weight) in weights.iter().enumerate() {
        sum2 += *weight as f32;
        if dice < f64::from(sum2 / sum) {
            return Some(index);
        }
    }
    None
}

/// `LimboDelivery.*`: building types created as virtual limbo-delivered
/// buildings, their IDs and weighted random delivery settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PhobosLimboDeliveryRules {
    #[serde(default)]
    pub types: Vec<TechnoTypeReference>,
    #[serde(default)]
    pub ids: Vec<i32>,
    #[serde(default)]
    pub rolls: PhobosWeightedRolls,
}

/// `LimboKill.*`: virtual buildings removed by ID per affected house.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PhobosLimboKillRules {
    #[serde(default = "owner_house_mask")]
    pub affects_house: HouseMask,
    #[serde(default)]
    pub ids: Vec<i32>,
    #[serde(default)]
    pub counts: Vec<i32>,
}

impl Default for PhobosLimboKillRules {
    fn default() -> Self {
        Self {
            affects_house: HouseMask::OWNER,
            ids: Vec::new(),
            counts: Vec::new(),
        }
    }
}

/// `SW.Next.*`: superweapons launched at the same target after this one.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PhobosSuperWeaponNext {
    #[serde(default)]
    pub next: Vec<String>,
    #[serde(default = "yes")]
    pub real_launch: bool,
    #[serde(default)]
    pub ignore_inhibitors: bool,
    #[serde(default = "yes")]
    pub ignore_designators: bool,
    #[serde(default)]
    pub rolls: PhobosWeightedRolls,
}

impl Default for PhobosSuperWeaponNext {
    fn default() -> Self {
        Self {
            next: Vec::new(),
            real_launch: true,
            ignore_inhibitors: false,
            ignore_designators: true,
            rolls: PhobosWeightedRolls::default(),
        }
    }
}

/// `SW.Link.*`: superweapons granted, made ready or reset after this one.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PhobosSuperWeaponLink {
    #[serde(default)]
    pub link: Vec<String>,
    #[serde(default)]
    pub grant: bool,
    #[serde(default)]
    pub ready: bool,
    #[serde(default)]
    pub reset: bool,
    #[serde(default)]
    pub rolls: PhobosWeightedRolls,
}

impl Default for PhobosSuperWeaponLink {
    fn default() -> Self {
        Self {
            link: Vec::new(),
            grant: false,
            ready: false,
            reset: false,
            rolls: PhobosWeightedRolls::default(),
        }
    }
}

/// `Detonate.*`: weapon or warhead released at the target cell or the firer.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PhobosDetonateRules {
    #[serde(default)]
    pub weapon: Option<String>,
    /// `Nullable<WarheadTypeClass*>`: outer `Some` is a reached read, inner
    /// `None` is an explicit `none`.
    #[serde(default)]
    pub warhead: Option<Option<String>>,
    /// `Nullable<int>`; defaults follow the chosen payload when unset.
    #[serde(default)]
    pub damage: Option<i32>,
    #[serde(default = "yes")]
    pub warhead_full: bool,
    #[serde(default)]
    pub at_firer: bool,
}

impl Default for PhobosDetonateRules {
    fn default() -> Self {
        Self {
            weapon: None,
            warhead: None,
            damage: None,
            warhead_full: true,
            at_firer: false,
        }
    }
}

/// One `ConvertN` pair: source techno types, destination type and the houses
/// whose units are converted.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PhobosConvertRule {
    #[serde(default)]
    pub from: Vec<TechnoTypeReference>,
    #[serde(default)]
    pub to: Option<TechnoTypeReference>,
    #[serde(default = "owner_house_mask")]
    pub affects_house: HouseMask,
}

/// Message/EVA selection for an activated superweapon by the local player's
/// relationship with the firer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PhobosActivatedAudience {
    Owner,
    Allies,
    Enemies,
}

/// `Message.*`/`EVA.*` labels carried by one Phobos superweapon.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PhobosActivatedPresentation {
    #[serde(default)]
    pub message_owner: String,
    #[serde(default)]
    pub message_allies: String,
    #[serde(default)]
    pub message_enemies: String,
    #[serde(default)]
    pub eva_owner: Option<String>,
    #[serde(default)]
    pub eva_allies: Option<String>,
    #[serde(default)]
    pub eva_enemies: Option<String>,
    #[serde(default)]
    pub message_linked_sw_acquired: String,
    #[serde(default)]
    pub eva_linked_sw_acquired: Option<String>,
}

impl PhobosActivatedPresentation {
    pub fn message(&self, audience: PhobosActivatedAudience) -> &str {
        match audience {
            PhobosActivatedAudience::Owner => &self.message_owner,
            PhobosActivatedAudience::Allies => &self.message_allies,
            PhobosActivatedAudience::Enemies => &self.message_enemies,
        }
    }

    pub fn eva(&self, audience: PhobosActivatedAudience) -> Option<&str> {
        match audience {
            PhobosActivatedAudience::Owner => self.eva_owner.as_deref(),
            PhobosActivatedAudience::Allies => self.eva_allies.as_deref(),
            PhobosActivatedAudience::Enemies => self.eva_enemies.as_deref(),
        }
    }
}

/// Complete Phobos `SWTypeExt` projection for one registered superweapon.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PhobosSuperWeaponMetadata {
    #[serde(default)]
    pub availability: PhobosSuperWeaponAvailability,
    #[serde(default)]
    pub influence: SuperWeaponInfluence,
    #[serde(default)]
    pub limbo_delivery: PhobosLimboDeliveryRules,
    #[serde(default)]
    pub limbo_kill: PhobosLimboKillRules,
    #[serde(default)]
    pub next: PhobosSuperWeaponNext,
    #[serde(default)]
    pub link: PhobosSuperWeaponLink,
    #[serde(default)]
    pub detonate: PhobosDetonateRules,
    #[serde(default)]
    pub convert: Vec<PhobosConvertRule>,
    #[serde(default = "default_tab_index")]
    pub tab_index: i32,
    /// `SW.InitialReady`: a one-time superweapon granted by `SW.Link.Grant`
    /// inherits this ready flag. Shared Ares name, read without selecting
    /// either extension switch.
    #[serde(default)]
    pub initial_ready: bool,
    #[serde(default)]
    pub empulse_weapon_index: i32,
    #[serde(default)]
    pub empulse_suspend_others: bool,
    /// `SW.Shots`: launches allowed per house, negative is unlimited.
    #[serde(default = "default_sw_shots")]
    pub shots: i32,
    #[serde(default)]
    pub activated: PhobosActivatedPresentation,
}

impl Default for PhobosSuperWeaponMetadata {
    fn default() -> Self {
        Self {
            availability: PhobosSuperWeaponAvailability::default(),
            influence: SuperWeaponInfluence::default(),
            limbo_delivery: PhobosLimboDeliveryRules::default(),
            limbo_kill: PhobosLimboKillRules::default(),
            next: PhobosSuperWeaponNext::default(),
            link: PhobosSuperWeaponLink::default(),
            detonate: PhobosDetonateRules::default(),
            convert: Vec::new(),
            tab_index: default_tab_index(),
            initial_ready: false,
            empulse_weapon_index: 0,
            empulse_suspend_others: false,
            shots: -1,
            activated: PhobosActivatedPresentation::default(),
        }
    }
}

impl PhobosSuperWeaponMetadata {
    /// `TabIndex` accepted range (0 building .. 3 vehicle), default 1.
    pub const TAB_INDEX_MIN: i32 = 0;
    pub const TAB_INDEX_MAX: i32 = 3;
    pub const TAB_INDEX_DEFAULT: i32 = 1;

    pub fn normalize_tab_index(value: i32) -> i32 {
        if (Self::TAB_INDEX_MIN..=Self::TAB_INDEX_MAX).contains(&value) {
            value
        } else {
            Self::TAB_INDEX_DEFAULT
        }
    }
}

fn yes() -> bool {
    true
}

fn default_tab_index() -> i32 {
    PhobosSuperWeaponMetadata::TAB_INDEX_DEFAULT
}

fn owner_house_mask() -> HouseMask {
    HouseMask::OWNER
}

fn default_sw_shots() -> i32 {
    -1
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;

    #[test]
    fn weighted_rolls_use_native_percent_and_last_weight() {
        let rolls = PhobosWeightedRolls {
            chances: vec![NativeF64Bits::ONE],
            weights: vec![vec![0, 0, 5]],
        };
        let mut dice = [0.2_f64, 0.9_f64];
        assert_eq!(
            rolls.rolled_indices(3, || {
                let value = dice[0];
                dice = [dice[1], 0.0];
                value
            }),
            vec![2]
        );
        assert_eq!(choose_one_weighted(0.5, &[1, 1, 1]), Some(1));
    }

    #[test]
    fn ordered_rules_pass_reads_phobos_superweapon_fields() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[Countries]\n0=Americans\n\
             [InfantryTypes]\n0=E1\n[VehicleTypes]\n[AircraftTypes]\n\
             [BuildingTypes]\n0=GACLAB\n[WarheadTypes]\n0=TESTWH\n[WeaponTypes]\n0=TESTWEAPON\n\
             [SuperWeaponTypes]\n0=GateSpecial\n\
             [E1]\nStrength=100\nSpeed=4\n\
             [GACLAB]\nStrength=1000\n\
             [TESTWH]\nVerses=100%,100%,100%\n\
             [TESTWEAPON]\nDamage=10\n\
             [GateSpecial]\nType=PsychicReveal\nRechargeTime=1\nIsPowered=no\n\
             SW.AllowPlayer=no\nSW.AllowAI=no\nSW.TechLevel=5\n\
             SW.AuxTechnos=E1\nSW.NegTechnos=GACLAB\n\
             SW.Designators=E1\nSW.Inhibitors=GACLAB\nSW.AnyDesignator=yes\nSW.AnyInhibitor=yes\n\
             LimboDelivery.Types=GACLAB\nLimboDelivery.IDs=4\n\
             LimboKill.AffectsHouse=enemies\nLimboKill.IDs=4\nLimboKill.Counts=1\n\
             SW.Next=GateSpecial\nSW.Next.RealLaunch=no\nSW.Next.IgnoreInhibitors=yes\n\
             SW.Next.IgnoreDesignators=no\n\
             SW.Link=GateSpecial\nSW.Link.Grant=yes\nSW.Link.Ready=yes\nSW.Link.Reset=yes\n\
             Message.Activated.Owner=MSG_OWN\nMessage.Activated.Allies=MSG_ALLY\n\
             Message.Activated.Enemies=MSG_ENEMY\nMessage.LinkedSWAcquired=MSG_LINKED\n\
             EVA.LinkedSWAcquired=EVA_Linked\nEVA.Activated.Owner=EVA_Own\n\
             Detonate.Weapon=TESTWEAPON\nDetonate.Damage=25\nDetonate.AtFirer=yes\n\
             Convert.From=E1\nConvert.To=E1\nConvert.AffectsHouse=enemies\n\
             TabIndex=9\nEMPulse.WeaponIndex=1\nEMPulse.SuspendOthers=yes\n",
        ))
        .expect("rules");
        assert!(rules.phobos(), "Phobos-only superweapon keys select Phobos");
        let metadata = rules
            .phobos_super_weapon_metadata("GateSpecial")
            .expect("registered superweapon metadata");
        assert!(!metadata.availability.allow_player());
        assert!(!metadata.availability.allow_ai());
        assert_eq!(metadata.availability.tech_level(), 5);
        assert_eq!(metadata.availability.aux_technos(), ["E1"]);
        assert_eq!(metadata.availability.neg_technos(), ["GACLAB"]);
        assert_eq!(metadata.influence.designators.len(), 1);
        assert_eq!(metadata.influence.inhibitors.len(), 1);
        assert!(metadata.influence.any_designator && metadata.influence.any_inhibitor);
        assert_eq!(metadata.limbo_delivery.ids, [4]);
        assert_eq!(metadata.limbo_kill.affects_house, HouseMask::ENEMIES);
        assert_eq!(metadata.limbo_kill.counts, [1]);
        assert_eq!(metadata.next.next, ["GateSpecial"]);
        assert!(!metadata.next.real_launch);
        assert!(metadata.next.ignore_inhibitors);
        assert!(!metadata.next.ignore_designators);
        assert!(metadata.link.grant && metadata.link.ready && metadata.link.reset);
        assert_eq!(metadata.activated.message_owner, "MSG_OWN");
        assert_eq!(metadata.activated.message_allies, "MSG_ALLY");
        assert_eq!(metadata.activated.message_enemies, "MSG_ENEMY");
        assert_eq!(metadata.activated.message_linked_sw_acquired, "MSG_LINKED");
        assert_eq!(metadata.detonate.weapon.as_deref(), Some("TESTWEAPON"));
        assert_eq!(metadata.detonate.damage, Some(25));
        assert!(metadata.detonate.at_firer);
        assert_eq!(metadata.convert.len(), 1);
        assert_eq!(metadata.convert[0].affects_house, HouseMask::ENEMIES);
        assert_eq!(metadata.tab_index, 1, "out-of-range TabIndex resets to 1");
        assert_eq!(metadata.empulse_weapon_index, 1);
        assert!(metadata.empulse_suspend_others);
    }
}
