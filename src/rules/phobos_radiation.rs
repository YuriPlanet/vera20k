//! Phobos custom radiation types, retained by the Rules registry.
//!
//! Native identity: Phobos `RadTypeClass` (`src/New/Type/RadTypeClass.{h,cpp}`),
//! an `Enumerable<RadTypeClass>` whose main section is `RadiationTypes` and
//! whose `AddDefaults` seeds the `Radiation` entry (`GameStrings::Radiation`).
//! `RadTypeClass::LoadFromINI` reads the type's own section with `Nullable`
//! fields, so an absent key falls back to the global value: the vanilla
//! `RulesClass` `Rad*` fields for the original keys, and
//! `RulesExt::Global()`'s `[Radiation]` keys for `UseGlobalRadApplicationDelay`,
//! `RadApplicationDelay.Building`, `RadBuildingDamageMaxCount`,
//! `RadSiteWarhead.Detonate`, `RadSiteWarhead.Detonate.Full`, `RadHasOwner`
//! and `RadHasInvoker` (defaults true/0/-1/false/true/false/false).
//! `WeaponTypeExt::RadType` (`RadType=`, default the `Radiation` type,
//! `src/Ext/WeaponType/Body.cpp`) binds a weapon's field;
//! `RadSiteExt::CreateInstance` stores the bound `Type` and clamps the site
//! level with `min(radLevel, GetLevelMax())`; `BulletClass::ApplyRadiation
//! @ 0x46ADE0` merges only a site with matching spread and type; and the Foot
//! AI loop (`0x004DA554`) plus the building loop group each cell's sites by
//! type, cap the summed level at the type's `RadLevelMax` and apply the
//! type's `RadLevelFactor`, `RadSiteWarhead` and `RadApplicationDelay`.
//!
//! This module owns catalog reads and the effective-value projection. The
//! retained `NativeRulesRegistryState` owns the catalog's lifetime and the
//! reached passes; `sim::radiation` owns site and damage consumption. The
//! per-type `RadSiteWarhead.Detonate(.Full)`, `RadHasOwner` and `RadHasInvoker`
//! keys are consumed by the receivers in `sim::combat::receiver_radiation`.
//! Every read is a Phobos-key read, so a game whose rules hold one of these
//! keys turns the Phobos switch on; the values are otherwise ignored while
//! [`RuleSet::phobos`](crate::rules::ruleset::RuleSet::phobos) is off.

use crate::rules::ini_parser::IniFile;
use crate::rules::ini_value::truncate_native_bytes;
use crate::rules::phobos_switch::phobos_read;
use crate::rules::ruleset::RadiationRules;
use crate::util::fixed_math::SimFixed;

/// Phobos `GameStrings::Radiation`: the default type every weapon binds and
/// the section the vanilla `[Radiation]` keys also name.
pub const DEFAULT_RADIATION_TYPE: &str = "Radiation";

/// The reserved `WarheadType` VERA registers for Phobos `FindOrAllocate`
/// answers to unknown `RadSiteWarhead=` names. Its empty section gives the
/// constructor defaults (`Damage=0`), so a typo neither drops the site's
/// damage nor inherits the real `[Radiation]` warhead.
pub const DEFAULT_RADIATION_WARHEAD_ID: &str = "<RadiationDefault>";

/// `Enumerable` stores `Name[32]` with `_TRUNCATE`, so the payload is 31
/// bytes (`RadTypeClass` shares `Utilities/TemplateDef.h`'s readers).
pub const NAME_PAYLOAD_BYTES: usize = 0x1F;

/// One `[RadiationTypes]` entry. Every field is `Nullable` in native terms:
/// `None` falls back to the global value at effective resolution, so a later
/// Rules pass that omits a key retains the earlier pass's read.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct RadiationType {
    name: String,
    duration_multiple: Option<i32>,
    application_delay: Option<i32>,
    application_delay_building: Option<i32>,
    building_damage_max_count: Option<i32>,
    level_max: Option<i32>,
    level_delay: Option<i32>,
    light_delay: Option<i32>,
    level_factor: Option<f64>,
    light_factor: Option<f64>,
    tint_factor: Option<f64>,
    color: Option<(u8, u8, u8)>,
    site_warhead: Option<String>,
    site_warhead_detonate: Option<bool>,
    site_warhead_detonate_full: Option<bool>,
    has_owner: Option<bool>,
    has_invoker: Option<bool>,
}

impl RadiationType {
    fn named(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            ..Self::default()
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }
}

/// Float fields hash by bits so equal entries hash equal, as the retained
/// registry's config hash requires.
impl std::hash::Hash for RadiationType {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.name.hash(state);
        self.duration_multiple.hash(state);
        self.application_delay.hash(state);
        self.application_delay_building.hash(state);
        // `RadBuildingDamageMaxCount` is a later part of the rules digest
        // (`RadiationTypeCatalog::building_damage_max_counts`), so rules that
        // never set it keep the digest they had.
        self.level_max.hash(state);
        self.level_delay.hash(state);
        self.light_delay.hash(state);
        self.level_factor.map(f64::to_bits).hash(state);
        self.light_factor.map(f64::to_bits).hash(state);
        self.tint_factor.map(f64::to_bits).hash(state);
        self.color.hash(state);
        self.site_warhead.hash(state);
        self.site_warhead_detonate.hash(state);
        self.site_warhead_detonate_full.hash(state);
        self.has_owner.hash(state);
        self.has_invoker.hash(state);
    }
}

/// One radiation type's effective values: the type's own reads over the
/// globals, exactly as `RadTypeClass`'s `Get*` accessors resolve them.
/// `site_warhead` borrows the owning rules so hot paths allocate nothing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EffectiveRadiation<'a> {
    pub duration_multiple: i32,
    /// 0 disables damage to feet when `UseGlobalRadApplicationDelay` is off
    /// (native `delay == 0` skips the site); the global clamp to >= 1 keeps
    /// the shared modulo well-defined.
    pub application_delay: i32,
    pub application_delay_building: i32,
    pub building_damage_max_count: i32,
    pub level_max: i32,
    pub level_delay: i32,
    pub light_delay: i32,
    pub level_factor: f64,
    pub light_factor: SimFixed,
    pub tint_factor: SimFixed,
    pub color: (u8, u8, u8),
    /// Empty when no warhead is bound: the damage path skips the type
    /// entirely, as native `!GetWarhead()` does.
    pub site_warhead: &'a str,
    pub site_warhead_detonate: bool,
    pub site_warhead_detonate_full: bool,
    pub has_owner: bool,
    pub has_invoker: bool,
}

impl EffectiveRadiation<'_> {
    /// Every value from the globals: what a game without the Phobos switch,
    /// or a catalog without the bound entry, resolves to.
    pub(crate) fn from_globals(rules: &RadiationRules) -> EffectiveRadiation<'_> {
        EffectiveRadiation {
            duration_multiple: rules.duration_multiple,
            application_delay: rules.application_delay,
            application_delay_building: rules.application_delay_building,
            building_damage_max_count: rules.building_damage_max_count,
            level_max: rules.level_max,
            level_delay: rules.level_delay,
            light_delay: rules.light_delay,
            level_factor: rules.level_factor,
            light_factor: rules.light_factor,
            tint_factor: rules.tint_factor,
            color: rules.color,
            site_warhead: &rules.site_warhead,
            site_warhead_detonate: rules.site_warhead_detonate,
            site_warhead_detonate_full: rules.site_warhead_detonate_full,
            has_owner: rules.has_owner,
            has_invoker: rules.has_invoker,
        }
    }
}

/// Ordered Phobos `Enumerable<RadTypeClass>::Array`. The retained Rules
/// registry owns this value; `RuleSet` borrows its projection and the
/// simulation resolves sites against it.
#[derive(Debug, Clone, PartialEq, Hash, serde::Serialize, serde::Deserialize)]
pub struct RadiationTypeCatalog {
    types: Vec<RadiationType>,
}

impl Default for RadiationTypeCatalog {
    fn default() -> Self {
        Self::with_default()
    }
}

impl RadiationTypeCatalog {
    /// `AddDefaults` seeds the `Radiation` entry before any INI read.
    pub(crate) fn with_default() -> Self {
        Self {
            types: vec![RadiationType::named(DEFAULT_RADIATION_TYPE)],
        }
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.types.iter().map(|entry| entry.name.as_str())
    }

    /// The types that set their own `RadBuildingDamageMaxCount`, for the rules
    /// digest.
    pub(super) fn building_damage_max_counts(&self) -> impl Iterator<Item = (&str, i32)> {
        self.types
            .iter()
            .filter_map(|entry| Some((entry.name(), entry.building_damage_max_count?)))
    }

    /// Native case-insensitive lookup retaining the first spelling. The
    /// stored `Name[32]` is what `Enumerable::Find` compares, so a full
    /// `RadType=` spelling is truncated for the lookup but still kept full on
    /// the weapon and the site identity.
    pub fn entry(&self, name: &str) -> Option<&RadiationType> {
        let lookup = truncate_native_bytes(name, NAME_PAYLOAD_BYTES);
        self.types
            .iter()
            .find(|entry| entry.name.eq_ignore_ascii_case(&lookup))
    }

    /// The entry whose effective parameters a weapon or site uses: its
    /// `RadType=` name, or the default `Radiation` entry when the name is
    /// absent or unlisted. An unlisted name is still a distinct native type
    /// (`FindOrAllocate`); callers that compare site identity use
    /// [`entry`](Self::entry), not this parameter-resolution fallback.
    pub(crate) fn bound_entry(&self, name: Option<&str>) -> Option<&RadiationType> {
        match name {
            Some(name) => self
                .entry(name)
                .or_else(|| self.entry(DEFAULT_RADIATION_TYPE)),
            None => self.entry(DEFAULT_RADIATION_TYPE),
        }
    }

    /// Effective values for a bound type name. An empty catalog resolves
    /// entirely from the globals; an unlisted name falls back to the default
    /// `Radiation` entry, whose section is the same `[Radiation]` source as
    /// those globals.
    pub fn effective<'a>(
        &'a self,
        rules: &'a RadiationRules,
        name: Option<&str>,
    ) -> EffectiveRadiation<'a> {
        let Some(entry) = self.bound_entry(name) else {
            return EffectiveRadiation::from_globals(rules);
        };
        EffectiveRadiation {
            duration_multiple: entry.duration_multiple.unwrap_or(rules.duration_multiple),
            application_delay: entry.application_delay.unwrap_or(rules.application_delay),
            application_delay_building: entry
                .application_delay_building
                .unwrap_or(rules.application_delay_building),
            building_damage_max_count: entry
                .building_damage_max_count
                .unwrap_or(rules.building_damage_max_count),
            level_max: entry.level_max.unwrap_or(rules.level_max),
            level_delay: entry.level_delay.unwrap_or(rules.level_delay),
            light_delay: entry.light_delay.unwrap_or(rules.light_delay),
            level_factor: entry.level_factor.unwrap_or(rules.level_factor),
            // The global readers widen the scanned double through f32 into
            // the stored fixed value; a type read takes the same path.
            light_factor: SimFixed::saturating_from_num(
                entry
                    .light_factor
                    .unwrap_or(rules.light_factor.to_num::<f64>()) as f32,
            ),
            tint_factor: SimFixed::saturating_from_num(
                entry
                    .tint_factor
                    .unwrap_or(rules.tint_factor.to_num::<f64>()) as f32,
            ),
            color: entry.color.unwrap_or(rules.color),
            site_warhead: entry
                .site_warhead
                .as_deref()
                .filter(|name| !name.is_empty())
                .unwrap_or(&rules.site_warhead),
            site_warhead_detonate: entry
                .site_warhead_detonate
                .unwrap_or(rules.site_warhead_detonate),
            site_warhead_detonate_full: entry
                .site_warhead_detonate_full
                .unwrap_or(rules.site_warhead_detonate_full),
            has_owner: entry.has_owner.unwrap_or(rules.has_owner),
            has_invoker: entry.has_invoker.unwrap_or(rules.has_invoker),
        }
    }

    /// Read one reached Rules pass. `LoadFromINIList` allocates the pass's
    /// `[RadiationTypes]` list and then calls every retained type's
    /// `LoadFromINI` on the same pass, so the per-type section reads run
    /// whether or not this pass carries the list. `Nullable` reads keep
    /// prior values when the key is absent, so a nonempty read replaces and
    /// an omitted one retains.
    ///
    /// Every read is inside [`phobos_read`], so a present `[RadiationTypes]`
    /// list, a registered custom type's key or a per-type `[Radiation]` key
    /// turns the Phobos switch on for this game. Stock `[Radiation]` keys are
    /// also read by the stock projection, so they remain stock keys and do
    /// not open the switch by themselves.
    pub fn apply_pass(&mut self, pass: &IniFile) {
        phobos_read(|| self.apply_pass_inner(pass));
    }

    fn apply_pass_inner(&mut self, pass: &IniFile) {
        if let Some(list) = pass.section("RadiationTypes") {
            // Phobos Enumerable::LoadFromINIList reads each physical key
            // through ReadString with Phobos::readBuffer[2048] before lookup.
            // Source: Phobos b90ab4bc, src/Utilities/Enumerable.h:49-60,
            // src/Phobos.h:23-24; CCINIClass::ReadString @0x00528A10.
            for key in list.physical_keys() {
                let Some(name) = list.read_name(key, 2048) else {
                    continue;
                };
                // `FindOrAllocate` compares the full incoming key before
                // storing `Name[32]` with `_TRUNCATE`. VERA keeps one entry per
                // truncated identity because every such native duplicate
                // reads the same `[Name]` section; the full spelling still
                // stays on the weapon and the site identity.
                if self.entry(name).is_none() {
                    self.types.push(RadiationType::named(&truncate_native_bytes(
                        name,
                        NAME_PAYLOAD_BYTES,
                    )));
                }
            }
        }
        // A weapon's `RadType=` is a Phobos `Valueable<RadTypeClass*>::Read`
        // with `FindOrAllocate=true`: the name joins the enumerable even when
        // it is absent from `[RadiationTypes]`, and the rules layer then runs
        // that type's `LoadFromINI` on its own section. Scan the pass before
        // the per-type loop so its `[Name]` keys take effect here.
        for section_name in pass.section_names() {
            let Some(section) = pass.section(section_name) else {
                continue;
            };
            let Some(name) = section.read_name("RadType", 0x80) else {
                continue;
            };
            if self.entry(name).is_none() {
                self.types.push(RadiationType::named(&truncate_native_bytes(
                    name,
                    NAME_PAYLOAD_BYTES,
                )));
            }
        }
        // Every retained type re-reads its own section from this pass,
        // including the default `Radiation` entry, whose section is the
        // vanilla `[Radiation]` the globals also name.
        for index in 0..self.types.len() {
            let name = self.types[index].name.clone();
            let Some(section) = pass.section(&name) else {
                continue;
            };
            let entry = &mut self.types[index];
            // The default entry's section is the stock `[Radiation]` the
            // vanilla `RadiationRules` reader also owns. Its stock keys stay
            // absent here and fall back to those globals; reading them here
            // would record them as Phobos-only pass reads and turn the switch
            // on for retail data. A custom type's own section has no stock
            // reader, so every key there is a Phobos key.
            let stock_section = name.eq_ignore_ascii_case(DEFAULT_RADIATION_TYPE);
            if !stock_section {
                // Every field is a native `Nullable`: an absent key retains
                // the prior pass's value and `<default>`/`none` clears it, so
                // the effective projection falls back to the global. Routing
                // through the Phobos readers keeps those semantics; reading a
                // present-but-empty key as `0` would turn an explicit reset
                // into a real override.
                entry.duration_multiple = section
                    .read_phobos_nullable_int("RadDurationMultiple", entry.duration_multiple);
                entry.application_delay = section
                    .read_phobos_nullable_int("RadApplicationDelay", entry.application_delay);
                entry.level_max = section.read_phobos_nullable_int("RadLevelMax", entry.level_max);
                // Both are divisors (`RadSiteClass::Activate @ 0x0065B726`); the
                // global reader clamps them to 1 and a type's own value gets the
                // same floor, where gamemd would divide by zero.
                entry.level_delay = section
                    .read_phobos_nullable_int("RadLevelDelay", entry.level_delay)
                    .map(|value| value.max(1));
                entry.light_delay = section
                    .read_phobos_nullable_int("RadLightDelay", entry.light_delay)
                    .map(|value| value.max(1));
                entry.level_factor =
                    section.read_phobos_nullable_double("RadLevelFactor", entry.level_factor);
                entry.light_factor =
                    section.read_phobos_nullable_double("RadLightFactor", entry.light_factor);
                entry.tint_factor =
                    section.read_phobos_nullable_double("RadTintFactor", entry.tint_factor);
                entry.color = section
                    .read_phobos_nullable_color(
                        "RadColor",
                        entry.color.map(|(red, green, blue)| [red, green, blue]),
                    )
                    .map(|[red, green, blue]| (red, green, blue));
                entry.site_warhead = section.read_phobos_nullable_with(
                    "RadSiteWarhead",
                    entry.site_warhead.clone(),
                    |raw| Some(raw.to_owned()),
                );
            }
            entry.application_delay_building = section.read_phobos_nullable_int(
                "RadApplicationDelay.Building",
                entry.application_delay_building,
            );
            entry.building_damage_max_count = section.read_phobos_nullable_int(
                "RadBuildingDamageMaxCount",
                entry.building_damage_max_count,
            );
            entry.site_warhead_detonate = section
                .read_phobos_nullable_bool("RadSiteWarhead.Detonate", entry.site_warhead_detonate);
            entry.site_warhead_detonate_full = section.read_phobos_nullable_bool(
                "RadSiteWarhead.Detonate.Full",
                entry.site_warhead_detonate_full,
            );
            entry.has_owner = section.read_phobos_nullable_bool("RadHasOwner", entry.has_owner);
            entry.has_invoker =
                section.read_phobos_nullable_bool("RadHasInvoker", entry.has_invoker);
        }
    }
}

/// Resolve one site's effective radiation values. A Phobos game resolves the
/// bound catalog entry; a game with the switch off, or a catalog without the
/// bound entry, resolves the globals.
pub fn effective_radiation<'a>(
    rules: &'a crate::rules::ruleset::RuleSet,
    rad_type: Option<&str>,
) -> EffectiveRadiation<'a> {
    if rules.phobos() {
        rules
            .radiation
            .radiation_types
            .effective(&rules.radiation, rad_type)
    } else {
        EffectiveRadiation::from_globals(&rules.radiation)
    }
}

#[cfg(all(test, tests_rules_o_z))]
#[path = "phobos_radiation_tests.rs"]
mod tests;
