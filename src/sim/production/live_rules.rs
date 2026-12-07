//! In-match production rules, VERA-only (RFC 0001 section 8, 0.3.0): the
//! values a Wasm module's `rules_set` wrote during a match over the
//! immutable, scenario-bound reader output, as [`TypeTechLevels`] holds the
//! live TechLevels. Sparse; saved and hashed with the production state.
//!
//! The allowlist is the keys Time_To_Build (`0x006F47A0`) reads on every
//! build start and rate pass, so a write needs no cache invalidation
//! beyond the rate pass the module host's `rules_set` runs at once for
//! every house (`HouseClass::RecalcFactoryRates @ 0x004CA6E0`, as a power
//! change runs it):
//!
//! | Key | Readers |
//! | --- | --- |
//! | `[General] BuildSpeed=` | `time_to_build_inputs` (stock and Ares when the type has no `BuildTime.Speed`), the sidebar's pending clock (`type_build_time`) |
//! | `<TechnoType> BuildTimeMultiplier=` | `time_to_build_inputs` |
//!
//! Values are parsed by the same native readers as the rules load
//! (ReadDouble into the double and float fields).
//!
//! [`TypeTechLevels`]: crate::sim::world::type_tech_levels

use std::collections::BTreeMap;

use crate::rules::ini_parser::IniFile;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::util::native_x87::{NativeF32Bits, NativeF64Bits};

/// The live values, by key. Raw bits keep saves and hashes exact.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct LiveProductionRules {
    /// `[General] BuildSpeed=` (double bits).
    #[serde(default)]
    build_speed: Option<u64>,
    /// `BuildTimeMultiplier=` (float bits) by TechnoType ID.
    #[serde(default)]
    build_time_multipliers: BTreeMap<String, u32>,
}

/// What a live write did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveWrite {
    Written,
    /// Not an allowlisted key.
    NotAllowed,
    /// A TechnoType section that names no TechnoType.
    NoSuchType,
}

impl LiveProductionRules {
    pub fn is_empty(&self) -> bool {
        self.build_speed.is_none() && self.build_time_multipliers.is_empty()
    }

    /// `BuildSpeed=` in force.
    pub fn build_speed(&self, rules: &RuleSet) -> NativeF64Bits {
        self.build_speed
            .map_or(rules.production.build_speed, NativeF64Bits::from_bits)
    }

    /// `object`'s `BuildTimeMultiplier=` in force.
    pub fn build_time_multiplier(&self, object: &ObjectType) -> NativeF32Bits {
        self.build_time_multipliers
            .get(object.id.as_str())
            .map_or(object.build_time_multiplier, |&bits| {
                NativeF32Bits::from_bits(bits)
            })
    }

    /// Writes `value` (INI text) to `key` of `section`, read as the rules
    /// load reads it over the value in force. Section and key names are
    /// ASCII case-insensitive, as INI lookups are.
    pub fn write(&mut self, rules: &RuleSet, section: &str, key: &str, value: &str) -> LiveWrite {
        let Some(read) = single_key(key, value) else {
            return LiveWrite::NotAllowed;
        };
        let Some(read) = read.section("S") else {
            return LiveWrite::NotAllowed;
        };
        if section.eq_ignore_ascii_case("General") && key.eq_ignore_ascii_case("BuildSpeed") {
            let bits = read.read_double_bits(key, self.build_speed(rules)).bits();
            self.build_speed = (bits != rules.production.build_speed.bits()).then_some(bits);
            return LiveWrite::Written;
        }
        if !key.eq_ignore_ascii_case("BuildTimeMultiplier") {
            return LiveWrite::NotAllowed;
        }
        let Some(object) = rules.object(section) else {
            return LiveWrite::NoSuchType;
        };
        let bits = read
            .read_double_to_float(key, self.build_time_multiplier(object))
            .bits();
        if bits == object.build_time_multiplier.bits() {
            self.build_time_multipliers.remove(object.id.as_str());
        } else {
            self.build_time_multipliers.insert(object.id.clone(), bits);
        }
        LiveWrite::Written
    }
}

/// A one-key INI document holding `key=value`, for the native readers;
/// `None` for text a line cannot hold.
fn single_key(key: &str, value: &str) -> Option<IniFile> {
    if [key, value].iter().any(|text| text.contains(['\n', '\r'])) {
        return None;
    }
    Some(IniFile::from_str(&format!("[S]\n{key}={value}\n")))
}
