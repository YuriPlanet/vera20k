//! AP-013: immutable policy knowledge derived from the finished native rules.
//! Role weights, seat facts, weapon effects and armor interaction remain in
//! their existing owners. A semantic hint is not a weapon, rule or permission.

use std::collections::BTreeMap;
use serde::{Deserialize, Serialize};
use super::capabilities::Capabilities;
use super::combat_capability::{self, UnitProfile, WeaponEffect};
use super::object_type::ObjectCategory;
use super::prerequisite::Prerequisite;
use super::ruleset::RuleSet;
use super::unit_role::{RoleTable, RoleWeights};
use super::locomotor_type::MovementZone;

pub const MAX_KNOWLEDGE_BYTES: usize = 65_536;
const MAX_HINTS: usize = 256;

#[derive(Clone, Debug)]
pub struct WeaponMode {
    pub slot: usize,
    pub elite: bool,
    pub weapon: String,
    pub effect: WeaponEffect,
}

/// Static possibilities, not a live unit or a native CanBuild result.
#[derive(Clone, Debug)]
pub struct CapabilityProfile {
    pub category: ObjectCategory,
    pub roles: RoleWeights,
    pub tags: Capabilities,
    pub service: UnitProfile,
    pub strength: i32,
    pub cost: i32,
    pub speed: i32,
    pub zone: MovementZone,
    pub tech_level: i32,
    pub power: i32,
    pub refinery: bool,
    pub ore_purifier: bool,
    pub prerequisites: Vec<Prerequisite>,
    pub prerequisite_override: Vec<Prerequisite>,
    pub modes: Vec<WeaponMode>,
    pub unknown_weapon_records: usize,
}

/// A limited vocabulary for explaining a complex MOD. No numeric override,
/// action script, invented weapon slot, price or build authorization.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HintKind {
    StandOffSupport, Screening, AirCover, TransportSupport, CompositeService,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HintCondition { Any, Loaded, Deployed, LoadedAndDeployed }

impl HintCondition {
    pub fn applies(self, loaded: bool, deployed: bool) -> bool {
        match self {
            Self::Any => true,
            Self::Loaded => loaded,
            Self::Deployed => deployed,
            Self::LoadedAndDeployed => loaded && deployed,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SemanticHint {
    pub type_key: String,
    pub kind: HintKind,
    pub condition: HintCondition,
    pub evidence: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct HintFile {
    schema_version: u32,
    mod_id: String,
    rule_identity: String,
    hints: Vec<SemanticHint>,
}

#[derive(Debug)]
pub struct Knowledge {
    pub rule_identity: u64,
    profiles: BTreeMap<String, CapabilityProfile>,
    hints: BTreeMap<String, SemanticHint>,
}

impl Knowledge {
    pub fn compile(rules: &RuleSet, roles: &RoleTable) -> Self {
        let mut profiles = BTreeMap::new();
        for ty in rules.all_objects() {
            if !matches!(ty.category, ObjectCategory::Infantry | ObjectCategory::Vehicle |
                ObjectCategory::Aircraft | ObjectCategory::Building) { continue; }
            let mut modes = Vec::new();
            let mut unknown_weapon_records = 0;
            for slot in 0..ty.weapon_mode_count() {
                for (elite, name) in [(false, ty.weapon_at(slot)), (true, ty.elite_weapon_at(slot))] {
                    let Some(name) = name else { continue; };
                    let Some(weapon) = rules.weapon(name) else {
                        unknown_weapon_records += 1;
                        continue;
                    };
                    let effect = combat_capability::weapon_effect(rules, weapon);
                    unknown_weapon_records += usize::from(effect == WeaponEffect::Unknown);
                    modes.push(WeaponMode { slot, elite, weapon: weapon.id.clone(), effect });
                }
            }
            profiles.entry(ty.id.to_ascii_uppercase()).or_insert_with(|| CapabilityProfile {
                category: ty.category, roles: roles.weights(&ty.id),
                tags: Capabilities::of(rules, ty), service: UnitProfile::of(ty),
                strength: ty.strength, cost: ty.cost, speed: ty.speed,
                zone: ty.movement_zone, tech_level: ty.tech_level, power: ty.power,
                refinery: ty.resource_destination, ore_purifier: ty.ore_purifier,
                prerequisites: ty.prerequisite.clone(),
                prerequisite_override: ty.prerequisite_override.clone(),
                modes, unknown_weapon_records,
            });
        }
        Self { rule_identity: rules.simulation_config_hash(), profiles, hints: BTreeMap::new() }
    }

    pub fn profile(&self, key: &str) -> Option<&CapabilityProfile> {
        self.profiles.get(&key.to_ascii_uppercase())
    }
    pub fn hint(&self, key: &str) -> Option<&SemanticHint> {
        self.hints.get(&key.to_ascii_uppercase())
    }
    pub fn profile_count(&self) -> usize { self.profiles.len() }
    pub fn hint_count(&self) -> usize { self.hints.len() }
    pub fn unknown_records(&self) -> usize {
        self.profiles.values().map(|p| p.unknown_weapon_records).sum()
    }

    /// Atomic replacement: a malformed/foreign file cannot partly change the
    /// knowledge model. No original rule fact is ever overwritten.
    pub fn load_hints(&mut self, bytes: &[u8]) -> Result<usize, String> {
        if bytes.len() > MAX_KNOWLEDGE_BYTES { return Err("knowledge size limit".into()); }
        let file: HintFile = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        if file.schema_version != 1 || file.rule_identity != format!("{:016x}", self.rule_identity) {
            return Err("unsupported schema or different effective rule identity".into());
        }
        if file.mod_id.trim().is_empty() || file.mod_id.len() > 128 || file.hints.len() > MAX_HINTS {
            return Err("invalid MOD id or hint count".into());
        }
        let mut next = BTreeMap::new();
        for hint in file.hints {
            let key = hint.type_key.to_ascii_uppercase();
            if hint.type_key.len() > 128 || hint.evidence.trim().is_empty() || hint.evidence.len() > 512 {
                return Err("invalid hint key/evidence".into());
            }
            let Some(profile) = self.profiles.get(&key) else { return Err("unknown type".into()); };
            if matches!(hint.condition, HintCondition::Loaded | HintCondition::LoadedAndDeployed)
                && profile.service.seats == 0 {
                return Err("loaded hint on a type without a native seat".into());
            }
            if next.insert(key, hint).is_some() { return Err("duplicate type hint".into()); }
        }
        self.hints = next;
        Ok(self.hints.len())
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::*;
    use crate::rules::combat_capability::{WeaponMatch, weapon_match};

    fn fixture() -> RuleSet {
        // The rules crate cannot reach sim::arena_fixture; build its minimal
        // clear-ground prefix here with the same INI reader.
        let mut ini = crate::rules::ini_parser::IniFile::from_str("[Clear]\nBuildable=yes\n");
        ini.merge(&crate::rules::ini_parser::IniFile::from_str(
            "[VehicleTypes]\n0=GUN\n1=PLATE\n[InfantryTypes]\n0=SOFT\n[GUN]\nStrength=300\nSpeed=5\nPrimary=Rifle\n[PLATE]\nStrength=500\nArmor=heavy\n[SOFT]\nStrength=100\nArmor=none\n[Rifle]\nDamage=100\nROF=30\nRange=8\nWarhead=Hit\nProjectile=Ground\n[Ground]\nAG=yes\nAA=no\nInviso=yes\n[Hit]\nVerses=100%,100%,100%,10%,10%,10%,10%,10%,10%,10%,10%\n"
        ));
        RuleSet::from_ini(&ini).expect("knowledge rules")
    }
    #[test]
    fn ap021_weapon_capability_scans_past_eight_and_counts_elite_alternatives() {
        use crate::rules::capabilities::Tag;
        let rules = fixture();
        let mut ty = rules.object("GUN").unwrap().clone();
        ty.weapon_list = vec![None; 17];
        ty.elite_weapon_list = vec![None; 19];
        ty.weapon_list[16] = Some("Rifle".to_owned());
        ty.elite_weapon_list[18] = Some("Rifle".to_owned());
        assert_eq!(ty.weapon_mode_count(), 19);
        assert!(Capabilities::of(&rules, &ty).has(Tag::Armed));
        ty.weapon_list[16] = None;
        assert!(!Capabilities::of(&rules, &ty).has(Tag::Armed),
            "elite potential is not a new base pilot weapon");
        assert_eq!(ty.elite_weapon_at(18), Some("Rifle"));
    }

    #[test]
    fn ap013_absolute_output_is_not_a_normalized_role() {
        let rules = fixture();
        let k = Knowledge::compile(&rules, &RoleTable::build(&rules));
        assert_eq!(k.profile("gun").unwrap().strength, 300);
        let gun = rules.weapon("Rifle").unwrap();
        let WeaponMatch::Direct(soft) = weapon_match(&rules, gun, rules.object("SOFT").unwrap(), false) else { panic!("soft") };
        let WeaponMatch::Direct(hard) = weapon_match(&rules, gun, rules.object("PLATE").unwrap(), false) else { panic!("hard") };
        assert!(soft.output90_milli > 8 * hard.output90_milli);
        assert!(matches!(weapon_match(&rules, gun, rules.object("SOFT").unwrap(), true), WeaponMatch::Incompatible));
    }
    #[test]
    fn ap013_hints_are_identity_scoped_atomic_and_cannot_grant_seats() {
        let rules = fixture();
        let mut k = Knowledge::compile(&rules, &RoleTable::build(&rules));
        let mut file = serde_json::json!({"schema_version":1,"mod_id":"fixture",
            "rule_identity":format!("{:016x}",k.rule_identity),"hints":[{
            "type_key":"gun","kind":"stand_off_support","condition":"any","evidence":"fixture"}]});
        assert_eq!(k.load_hints(&serde_json::to_vec(&file).unwrap()).unwrap(),1);
        assert_eq!(k.hint("GUN").unwrap().kind,HintKind::StandOffSupport);
        file["hints"][0]["condition"]=serde_json::json!("loaded");
        assert!(k.load_hints(&serde_json::to_vec(&file).unwrap()).is_err());
        file["rule_identity"]=serde_json::json!("foreign");
        assert!(k.load_hints(&serde_json::to_vec(&file).unwrap()).is_err());
        assert_eq!(k.hint_count(),1);
        assert_eq!(k.profile("GUN").unwrap().service.seats,0);
        assert!(!HintCondition::LoadedAndDeployed.applies(true,false));
        assert!(HintCondition::LoadedAndDeployed.applies(true,true));
    }
}
