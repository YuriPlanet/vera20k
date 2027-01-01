//! Persistence bridge between portable [`PlayProfile`] files and VERA20k's
//! live settings (`RetailOptionsProfile`, Skirmish `[Skirmish]` session options,
//! and `ProcessAssets` personal rules).
//!
//! Profiles are **pure sparse overlays** backed by a local pre-override
//! baseline (`<settings_dir>/PlayProfiles/_baseline.json`):
//! - Activating a profile only changes keys explicitly present in that profile
//!   (plus `superweapon_limits` when specified) and captures the player's
//!   pre-override live values into `_baseline.json` — never mutating or
//!   polluting outgoing profiles.
//! - Leaving a profile restores every overridden key that the new profile omits
//!   back from `_baseline.json` (falling back to stock defaults), so unrelated
//!   personal preferences (accessibility, controls, HUD, visuals) and global
//!   machine-local settings (`VERA.INI` paths, hardware picks, credentials,
//!   language, mods, hotkeys) are never lost or leaked on Share.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;

use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::persistence::profile_file;
use crate::app::process_assets::ProcessAssets;
use crate::rules::house_colors::clamped_strength;
use crate::rules::ini_parser::IniFile;
use crate::rules::personal_rules::admitted_superweapon_limit;
use crate::sim::game_options::admitted_upgrade_crate_limit;
use crate::skirmish_launch::SessionOptions;
use crate::ui::main_menu_dialogs::options::{
    ColorVisionMode, HealthBarMode, LauncherCheckboxId as C, LeftSupportPowerLayout,
    LeftSupportPowerScale, SidebarColumns, SidebarSize,
};
use crate::ui::skirmish_shell::{SkirmishProfileChoice, SkirmishShellState};
use crate::util::ini_writer::set_ini_values;
use crate::util::play_profiles::{
    ADVANCED_PROFILE_ID, ActiveModProfile, CLASSIC_YR_PROFILE_ID, CRATE_COUNT_STEPS,
    CRATE_REGEN_STEPS, DEFAULT_PROFILE_ID, MOD_PROFILE_ID, MenuPlan, OptionsControlKey,
    PlayProfile, ProfileBaseline, SETTING_SPECS, SKIRMISH_SANDBOX_PROFILE_ID,
    TIBERIUM_PERCENT_STEPS, SettingSpec, SettingValue, SkirmishControlKey, UiElement,
    is_built_in_preset_id, is_modified_from_default, is_regular_baseline_file,
    nearest_step,
    list_profiles_with_mod, load_exact_profile, load_exact_profile_with_mod, load_profile,
    load_profile_with_mod, profile_exists_on_disk, resolve_deletable_profile_path, save_baseline,
    save_profile, setting_spec, try_load_baseline, unique_copy_name, unique_custom_id,
    backup_corrupt_baseline, baseline_file_path,
};

const SKIRMISH_SECTION: &str = "Skirmish";
const SKIRMISH_SETUPS_FILE_NAME: &str = "SkirmishSetups.ini";
const LAST_SETUP_SECTION: &str = "Last Setup";

/// Specific mutation performed in the Customize view so saving only updates
/// the affected live key and local baseline without re-applying unrelated keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditChange {
    /// Skirmish Menu or Options Menu visibility changed; live settings do not need re-applying.
    VisibilityOnly,
    /// A single setting key was explicitly set to `value` on this profile.
    SetSetting {
        key: &'static str,
        value: SettingValue,
    },
    /// A single setting key was unset (removed from this profile's overrides).
    UnsetSetting { key: &'static str },
}

/// Result of saving edits from the Customize view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditSaveOutcome {
    /// True when editing a read-only built-in preset cloned it into a new custom copy.
    pub cloned: bool,
    /// True when the saved change updated active live settings.
    pub applied_live: bool,
}

fn shipped_of(mod_ctx: Option<&ActiveModProfile>) -> Option<&PlayProfile> {
    mod_ctx.and_then(|ctx| ctx.shipped_profile.as_ref())
}

/// Load the currently active [`PlayProfile`] (falling back to `Default`).
pub fn active_profile(
    settings_dir: Option<&Path>,
    mod_ctx: Option<&ActiveModProfile>,
    options: &RetailOptionsProfile,
) -> PlayProfile {
    let shipped = shipped_of(mod_ctx);
    match settings_dir {
        Some(dir) => load_profile_with_mod(dir, shipped, options.active_profile_id()),
        None => built_in_or_default(shipped, options.active_profile_id()),
    }
}

fn built_in_or_default(shipped: Option<&PlayProfile>, id: &str) -> PlayProfile {
    if id.eq_ignore_ascii_case(MOD_PROFILE_ID)
        && let Some(mod_profile) = shipped
    {
        mod_profile.clone()
    } else if id.eq_ignore_ascii_case(ADVANCED_PROFILE_ID) {
        PlayProfile::advanced_profile()
    } else {
        PlayProfile::legacy_preset(id).unwrap_or_else(PlayProfile::default_profile)
    }
}

/// Effective active profile id after resolving missing/deleted custom ids to `"default"`.
pub fn resolved_active_profile_id(
    settings_dir: Option<&Path>,
    mod_ctx: Option<&ActiveModProfile>,
    options: &RetailOptionsProfile,
) -> String {
    active_profile(settings_dir, mod_ctx, options).id
}

fn built_in_profile_name_key(id: &str) -> Option<&'static str> {
    if id.eq_ignore_ascii_case(DEFAULT_PROFILE_ID) {
        Some("VERA:ProfileNameDefault")
    } else if id.eq_ignore_ascii_case(ADVANCED_PROFILE_ID) {
        Some("VERA:ProfileNameAdvanced")
    } else if id.eq_ignore_ascii_case(CLASSIC_YR_PROFILE_ID) {
        Some("VERA:ProfileNameClassicYr")
    } else if id.eq_ignore_ascii_case(SKIRMISH_SANDBOX_PROFILE_ID) {
        Some("VERA:ProfileNameSandbox")
    } else {
        None
    }
}

fn localized_profile_description_key(profile: &PlayProfile) -> Option<&'static str> {
    if profile.id.eq_ignore_ascii_case(DEFAULT_PROFILE_ID) {
        Some("VERA:ProfileDescDefault")
    } else if profile.id.eq_ignore_ascii_case(ADVANCED_PROFILE_ID) {
        Some("VERA:ProfileDescAdvanced")
    } else if profile.id.eq_ignore_ascii_case(CLASSIC_YR_PROFILE_ID) {
        Some("VERA:ProfileDescClassicYr")
    } else if profile.id.eq_ignore_ascii_case(SKIRMISH_SANDBOX_PROFILE_ID) {
        Some("VERA:ProfileDescSandbox")
    } else if profile.id.eq_ignore_ascii_case(MOD_PROFILE_ID) && profile.description.is_empty() {
        Some("VERA:ProfileDescMod")
    } else {
        None
    }
}

/// Built-in names follow the current language. Identically named copies get a label.
pub fn localized_profile_name(profile: &PlayProfile) -> String {
    match built_in_profile_name_key(&profile.id) {
        Some(key) => crate::i18n::tr(key),
        // Older players may have already created a profile called Basic or
        // Advanced. Distinguish it in the selectors without renaming its file.
        None if !profile.built_in_preset
            && ["VERA:ProfileNameDefault", "VERA:ProfileNameAdvanced"]
                .iter()
                .any(|key| crate::i18n::tr(key).eq_ignore_ascii_case(&profile.name)) =>
        {
            format!(
                "{} ({})",
                profile.name,
                crate::i18n::tr("VERA:ProfileStatusCustom")
            )
        }
        None => profile.name.clone(),
    }
}

/// Localized short description for a Play Profile (translating the built-in
/// entries and empty mod profile descriptions while preserving custom text).
pub fn localized_profile_description(profile: &PlayProfile) -> String {
    match localized_profile_description_key(profile) {
        Some(key) => crate::i18n::tr(key),
        None => profile.description.clone(),
    }
}

/// Missing or removed profiles fall back to Basic on every screen.
pub fn active_id_in<'a>(profiles: &[PlayProfile], options: &'a RetailOptionsProfile) -> &'a str {
    let wanted = options.active_profile_id();
    if profiles.iter().any(|p| p.id.eq_ignore_ascii_case(wanted)) {
        wanted
    } else {
        DEFAULT_PROFILE_ID
    }
}

/// Both quick selectors use the same ordering, translations and fallback.
pub fn profile_choices(
    settings_dir: Option<&Path>,
    mod_ctx: Option<&ActiveModProfile>,
    options: &RetailOptionsProfile,
) -> Vec<SkirmishProfileChoice> {
    if !options.play_profiles_enabled() {
        return Vec::new();
    }
    let profiles = available_profiles(settings_dir, mod_ctx, options);
    let active_id = active_id_in(&profiles, options);
    profiles
        .iter()
        .map(|profile| SkirmishProfileChoice {
            id: profile.id.clone(),
            label: localized_profile_name(profile),
            description: localized_profile_description(profile),
            description_key: localized_profile_description_key(profile),
            active: profile.id.eq_ignore_ascii_case(active_id),
        })
        .collect()
}

pub fn refresh_skirmish_profile_choices(
    settings_dir: Option<&Path>,
    mod_ctx: Option<&ActiveModProfile>,
    skirmish_shell: &mut SkirmishShellState,
    options: &RetailOptionsProfile,
) {
    skirmish_shell.set_profile_choices(profile_choices(settings_dir, mod_ctx, options));
    let plan = skirmish_menu_plan(settings_dir, mod_ctx, options, skirmish_shell.session());
    skirmish_shell.set_menu_plan(plan);
}

/// Re-translate already-loaded Skirmish Profile dropdown labels and built-in/mod
/// fallback descriptions after a live language or string-keys toggle.
pub fn relocalize_skirmish_profile_choices(skirmish_shell: &mut SkirmishShellState) {
    if skirmish_shell.profile_choices().is_empty() {
        return;
    }
    let updated = skirmish_shell
        .profile_choices()
        .iter()
        .cloned()
        .map(|mut choice| {
            if let Some(name_key) = built_in_profile_name_key(&choice.id) {
                choice.label = crate::i18n::tr(name_key);
            }
            if let Some(desc_key) = choice.description_key {
                choice.description = crate::i18n::tr(desc_key);
            }
            choice
        })
        .collect();
    skirmish_shell.set_profile_choices(updated);
}

/// Previous releases also offered gameplay presets. Keep a saved selection
/// visible until the player switches, without adding it to a new player's list.
pub fn available_profiles(
    settings_dir: Option<&Path>,
    mod_ctx: Option<&ActiveModProfile>,
    options: &RetailOptionsProfile,
) -> Vec<PlayProfile> {
    let shipped = shipped_of(mod_ctx);
    let mut profiles = match settings_dir {
        Some(dir) => list_profiles_with_mod(dir, shipped),
        None => shipped
            .cloned()
            .into_iter()
            .chain([
                PlayProfile::default_profile(),
                PlayProfile::advanced_profile(),
            ])
            .collect(),
    };
    if let Some(legacy) = PlayProfile::legacy_preset(options.active_profile_id()) {
        profiles.push(legacy);
    }
    profiles
}

/// Use the same profile for the menu preview and the actual menu.
pub fn profile_menu_plan(profile: &PlayProfile) -> MenuPlan {
    let mut plan = MenuPlan::resolve(&profile.visible);
    if cfg!(target_os = "android") {
        plan.surface_element(UiElement::Options(OptionsControlKey::ExtensionsPage));
    }
    plan
}

/// Whether live `PerFactoryQueues` (active only under `ExperimentalMaster`)
/// differs from the active profile's reference so a gameplay-changing toggle
/// is never silently hidden behind a closed `Experimental` page in Basic.
fn effective_per_factory_queues_differs_from_reference(
    active: &PlayProfile,
    options: &RetailOptionsProfile,
) -> bool {
    let expected_master = active
        .settings
        .get("ExperimentalMaster")
        .and_then(SettingValue::as_bool)
        .unwrap_or(false);
    let expected_per_factory = active
        .settings
        .get("PerFactoryQueues")
        .and_then(SettingValue::as_bool)
        .unwrap_or(false);
    options.effective_per_factory_queues() != (expected_master && expected_per_factory)
}

fn menu_plan_for_active(active: &PlayProfile, options: &RetailOptionsProfile) -> MenuPlan {
    let mut plan = profile_menu_plan(active);
    if effective_per_factory_queues_differs_from_reference(active, options) {
        plan.surface_element(UiElement::Options(OptionsControlKey::ExperimentalPage));
    }
    plan
}

pub fn menu_plan(
    settings_dir: Option<&Path>,
    mod_ctx: Option<&ActiveModProfile>,
    options: &RetailOptionsProfile,
) -> MenuPlan {
    if !options.play_profiles_enabled() {
        return MenuPlan::standard();
    }
    menu_plan_for_active(&active_profile(settings_dir, mod_ctx, options), options)
}

/// Whether `spec`'s live value differs from its reference under `active`:
/// if `active` explicitly sets `spec.key`, that value is the reference (so a
/// preset such as `Classic YR` setting `VeraPathfinding=false` does not surface an
/// extra control). Otherwise the stock default is the reference.
fn skirmish_rule_differs_from_reference(
    spec: &SettingSpec,
    active: &PlayProfile,
    options: &RetailOptionsProfile,
    skirmish: &SessionOptions,
) -> bool {
    let Some(live) = read_live_setting(spec.key, options, skirmish) else {
        return false;
    };
    if let Some(expected) = active.settings.get(spec.key) {
        live != *expected
    } else {
        is_modified_from_default(spec, &live)
    }
}

/// Resolve the [`MenuPlan`] for Skirmish Setup and Skirmish Game Options,
/// automatically surfacing any live match rule whose value differs from its
/// reference so active non-standard match rules are never silently hidden.
pub fn skirmish_menu_plan(
    settings_dir: Option<&Path>,
    mod_ctx: Option<&ActiveModProfile>,
    options: &RetailOptionsProfile,
    skirmish: &SessionOptions,
) -> MenuPlan {
    if !options.play_profiles_enabled() {
        return MenuPlan::standard();
    }
    let active = active_profile(settings_dir, mod_ctx, options);
    let mut plan = menu_plan_for_active(&active, options);
    for spec in SETTING_SPECS {
        let Some(control) = spec.skirmish_control else {
            continue;
        };
        if skirmish_rule_differs_from_reference(spec, &active, options, skirmish) {
            plan.surface_rule(control);
        }
    }
    let sw_overrides_differ = match &active.superweapon_limits {
        Some(expected) => options.superweapon_limits() != expected,
        None => !options.superweapon_limits().is_empty(),
    };
    if sw_overrides_differ {
        plan.surface_rule(SkirmishControlKey::SuperweaponLimit);
    }
    plan
}

/// Ordered Skirmish Game Options controls, including modified match rules.
pub fn visible_skirmish_controls(
    settings_dir: Option<&Path>,
    mod_ctx: Option<&ActiveModProfile>,
    options: &RetailOptionsProfile,
    skirmish: &SessionOptions,
) -> Vec<SkirmishControlKey> {
    skirmish_menu_plan(settings_dir, mod_ctx, options, skirmish).skirmish_rules()
}

/// Read the value shown for `spec` on `profile` in the Customize → Settings view:
/// live value when editing the currently active profile, explicit profile value
/// when inspecting an inactive profile, otherwise the stock default.
pub fn displayed_setting_value(
    profile: &PlayProfile,
    is_active: bool,
    spec: &SettingSpec,
    options: &RetailOptionsProfile,
    skirmish: &SessionOptions,
) -> SettingValue {
    if is_active
        && let Some(live) = read_live_setting(spec.key, options, skirmish)
    {
        return live;
    }
    if let Some(explicit) = profile.settings.get(spec.key) {
        return explicit.clone();
    }
    spec.default.to_value()
}

/// Copy the live non-default settings and per-superweapon limits when the
/// player duplicates the active Basic or Advanced profile.
pub fn snapshot_live_overrides_into_copy(
    copy: &mut PlayProfile,
    options: &RetailOptionsProfile,
    skirmish: &SessionOptions,
) {
    for spec in SETTING_SPECS {
        if let Some(live) = read_live_setting(spec.key, options, skirmish)
            && is_modified_from_default(spec, &live)
        {
            copy.settings.insert(spec.key.to_owned(), live);
        }
    }
    if !options.superweapon_limits().is_empty() {
        copy.superweapon_limits = Some(options.superweapon_limits().clone());
    }
}

/// Apply ONLY the settings explicitly carried by `profile` (sparse overlay)
/// plus `profile.superweapon_limits` if set. Every omitted personal preference
/// and every global machine-local setting stays untouched.
pub fn apply_portable_settings(
    profile: &PlayProfile,
    options: &mut RetailOptionsProfile,
    skirmish: &mut SessionOptions,
) {
    for (key, value) in &profile.settings {
        write_live_setting(key, value, options, skirmish);
    }
    if let Some(limits) = &profile.superweapon_limits {
        options.set_superweapon_limits(limits.clone());
    }
}

/// Push `options`' personal gameplay rule switches and per-superweapon limits into `process_assets`.
pub fn sync_process_assets_from_options(
    options: &RetailOptionsProfile,
    process_assets: &mut ProcessAssets,
) {
    process_assets.set_superweapon_limit(i32::from(options.superweapon_limit()));
    process_assets.set_superweapon_limits(options.superweapon_limits());
    process_assets.set_terrain_deformation(options.terrain_deformation());
    process_assets.set_fix_original_bugs(options.fix_original_bugs());
    process_assets.set_unit_rebalance(options.unit_rebalance());
    process_assets.set_dropship_loadout(options.dropship_loadout());
    process_assets.set_production_queue_limit(options.production_queue_limit());
    process_assets.set_crate_and_tiberium_settings(
        options.crate_maximum(),
        options.crate_minimum(),
        options.crate_regen_minutes(),
        options.tiberium_value_percent(),
        options.tiberium_growth_percent(),
    );
    process_assets.set_retail_pathfinding(options.retail_pathfinding());
    process_assets.set_building_production_queue(options.building_production_queue());
    process_assets.set_per_factory_queues(options.effective_per_factory_queues());
    process_assets.set_automation_allowed(options.automation_allowed());
}

/// Persist both `RetailOptionsProfile` and `[Skirmish]`'s 8 session option keys
/// in one atomic `VERA.INI` update.
pub fn commit_options_and_skirmish(
    settings_dir: &Path,
    options: &RetailOptionsProfile,
    skirmish: &SessionOptions,
) -> io::Result<()> {
    commit_options_and_skirmish_with_short_game(settings_dir, options, skirmish, None)
}

fn commit_options_and_skirmish_with_short_game(
    settings_dir: &Path,
    options: &RetailOptionsProfile,
    skirmish: &SessionOptions,
    short_game_override: Option<bool>,
) -> io::Result<()> {
    profile_file::update(settings_dir, |input| {
        let output = options.transform_settings(input);
        apply_skirmish_session_to_ini_with_short_game(&output, skirmish, short_game_override)
    })
}

fn read_session_options_from_section(
    section: &crate::rules::ini_parser::IniSection,
    session: &mut SessionOptions,
) {
    session.tech_level = section
        .read_int("TechLevel", session.tech_level)
        .clamp(1, 10);
    session.bases = section.read_bool("Bases", session.bases);
    session.fog_of_war = section.read_bool("FogOfWar", session.fog_of_war);
    session.multi_engineer = section.read_bool("MultiEngineer", session.multi_engineer);
    session.harvester_truce = section.read_bool("HarvesterTruce", session.harvester_truce);
    session.no_harvester_auto_attack =
        section.read_bool("NoHarvesterAutoAttack", session.no_harvester_auto_attack);
    session.upgrade_crate_limit = admitted_upgrade_crate_limit(
        section
            .read_int("UpgradeCrateLimit", i32::from(session.upgrade_crate_limit))
            .into(),
    );
    session.extra_upgrade_crates =
        section.read_bool("ExtraUpgradeCrates", session.extra_upgrade_crates);
}

/// Read the player's currently persisted Skirmish Game Options (`[Last Setup]`
/// in `SkirmishSetups.ini` if present, else `[Skirmish]` in `VERA.INI`).
fn read_saved_skirmish_session(settings_dir: &Path) -> SessionOptions {
    let mut session = SessionOptions::default();
    let setups_path = settings_dir.join(SKIRMISH_SETUPS_FILE_NAME);
    if let Ok(bytes) = crate::util::file_system::read(&setups_path)
        && let Ok(ini) = IniFile::from_bytes(&bytes)
        && let Some(section) = ini.section(LAST_SETUP_SECTION)
        && section.read_list("Player", 0x200).is_some()
    {
        read_session_options_from_section(section, &mut session);
        return session;
    }
    if let Ok(bytes) = crate::util::file_system::read(profile_file::path(settings_dir))
        && let Ok(ini) = IniFile::from_bytes(&bytes)
        && let Some(section) = ini.section(SKIRMISH_SECTION)
    {
        read_session_options_from_section(section, &mut session);
    }
    session
}

/// Read the player's currently persisted `ShortGame` value (`[Last Setup]` in
/// `SkirmishSetups.ini` if present, else `[Skirmish]` in `VERA.INI`).
fn read_saved_short_game(settings_dir: &Path) -> Option<bool> {
    let setups_path = settings_dir.join(SKIRMISH_SETUPS_FILE_NAME);
    if let Ok(bytes) = crate::util::file_system::read(&setups_path)
        && let Ok(ini) = IniFile::from_bytes(&bytes)
        && let Some(section) = ini.section(LAST_SETUP_SECTION)
        && section.read_list("Player", 0x200).is_some()
        && section.is_present("ShortGame")
    {
        return Some(section.read_bool("ShortGame", true));
    }
    read_ini_short_game(settings_dir)
}

/// Read `[Skirmish] ShortGame` directly from `VERA.INI` when present.
pub fn read_ini_short_game(settings_dir: &Path) -> Option<bool> {
    let bytes = crate::util::file_system::read(profile_file::path(settings_dir)).ok()?;
    let ini = IniFile::from_bytes(&bytes).ok()?;
    let section = ini.section(SKIRMISH_SECTION)?;
    section
        .is_present("ShortGame")
        .then(|| section.read_bool("ShortGame", true))
}

/// Snapshot prior `ShortGame` into `baseline.saved_short_game` when a profile
/// transition turns `Bases` off (`true -> false`), and restore it when `Bases`
/// turns back on (`false -> true`).
fn reconcile_short_game_for_bases_transition(
    settings_dir: &Path,
    baseline: &mut ProfileBaseline,
    prev_bases: bool,
    next_bases: bool,
) -> Option<bool> {
    match (prev_bases, next_bases) {
        (true, false) => {
            let prior = read_saved_short_game(settings_dir).unwrap_or(true);
            baseline.saved_short_game = Some(prior);
            Some(false)
        }
        (false, false) => None,
        (false, true) => baseline.saved_short_game.take(),
        (true, true) => {
            baseline.saved_short_game = None;
            None
        }
    }
}

fn capture_vanilla_before_entering_mod(
    baseline: &mut ProfileBaseline,
    mod_ctx: Option<&ActiveModProfile>,
    previous_id: &str,
) {
    let in_mod = mod_ctx.is_some_and(|ctx| !ctx.mod_folder.is_empty());
    if in_mod && baseline.last_mod.is_none() && !previous_id.eq_ignore_ascii_case(MOD_PROFILE_ID) {
        let trimmed = previous_id.trim();
        let vanilla_id = if trimmed.is_empty() {
            DEFAULT_PROFILE_ID.to_owned()
        } else {
            trimmed.to_owned()
        };
        baseline.vanilla_profile = Some(vanilla_id);
    }
}

/// Selective Skirmish Game Option overrides produced by startup Play Profile
/// reconciliation so untouched keys keep a mod's `[MultiplayerDialogSettings]`
/// defaults while touched keys stay in sync across `VERA.INI` and `SkirmishSetups.ini`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReconciledSkirmishPatch {
    pub tech_level: Option<i32>,
    pub bases: Option<bool>,
    pub short_game: Option<bool>,
    pub fog_of_war: Option<bool>,
    pub multi_engineer: Option<bool>,
    pub harvester_truce: Option<bool>,
    pub no_harvester_auto_attack: Option<bool>,
    pub upgrade_crate_limit: Option<u16>,
    pub extra_upgrade_crates: Option<bool>,
}

impl ReconciledSkirmishPatch {
    fn from_touched_keys(keys: &BTreeSet<String>, session: &SessionOptions) -> Self {
        Self {
            tech_level: keys
                .contains("TechLevel")
                .then_some(session.tech_level.clamp(1, 10)),
            bases: keys.contains("Bases").then_some(session.bases),
            short_game: None,
            fog_of_war: keys.contains("FogOfWar").then_some(session.fog_of_war),
            multi_engineer: keys
                .contains("MultiEngineer")
                .then_some(session.multi_engineer),
            harvester_truce: keys
                .contains("HarvesterTruce")
                .then_some(session.harvester_truce),
            no_harvester_auto_attack: keys
                .contains("NoHarvesterAutoAttack")
                .then_some(session.no_harvester_auto_attack),
            upgrade_crate_limit: keys
                .contains("UpgradeCrateLimit")
                .then_some(session.upgrade_crate_limit),
            extra_upgrade_crates: keys
                .contains("ExtraUpgradeCrates")
                .then_some(session.extra_upgrade_crates),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.tech_level.is_none()
            && self.bases.is_none()
            && self.short_game.is_none()
            && self.fog_of_war.is_none()
            && self.multi_engineer.is_none()
            && self.harvester_truce.is_none()
            && self.no_harvester_auto_attack.is_none()
            && self.upgrade_crate_limit.is_none()
            && self.extra_upgrade_crates.is_none()
    }

    pub fn clears_short_game(&self) -> bool {
        self.short_game_override() == Some(false)
    }

    pub fn short_game_override(&self) -> Option<bool> {
        if self.bases == Some(false) {
            Some(false)
        } else {
            self.short_game
        }
    }

    pub fn apply_to(&self, session: &mut SessionOptions) {
        if let Some(v) = self.tech_level {
            session.tech_level = v.clamp(1, 10);
        }
        if let Some(v) = self.bases {
            session.bases = v;
        }
        if let Some(v) = self.fog_of_war {
            session.fog_of_war = v;
        }
        if let Some(v) = self.multi_engineer {
            session.multi_engineer = v;
        }
        if let Some(v) = self.harvester_truce {
            session.harvester_truce = v;
        }
        if let Some(v) = self.no_harvester_auto_attack {
            session.no_harvester_auto_attack = v;
        }
        if let Some(v) = self.upgrade_crate_limit {
            session.upgrade_crate_limit = v;
        }
        if let Some(v) = self.extra_upgrade_crates {
            session.extra_upgrade_crates = v;
        }
    }

    /// Update only the touched `[Skirmish]` keys in `VERA.INI` bytes, leaving
    /// absent keys untouched so `[MultiplayerDialogSettings]` defaults remain intact.
    pub fn apply_to_ini(&self, content: &[u8]) -> Vec<u8> {
        if self.is_empty() {
            return content.to_vec();
        }
        let yes_no = |v: bool| if v { "yes" } else { "no" };
        let tech_level = self.tech_level.map(|v| v.clamp(1, 10).to_string());
        let crate_limit = self.upgrade_crate_limit.map(|v| v.to_string());
        let mut pairs: Vec<(&str, &str)> = Vec::new();
        if let Some(ref v) = tech_level {
            pairs.push(("TechLevel", v.as_str()));
        }
        if let Some(v) = self.bases {
            pairs.push(("Bases", yes_no(v)));
        }
        if let Some(v) = self.short_game_override() {
            pairs.push(("ShortGame", yes_no(v)));
        }
        if let Some(v) = self.fog_of_war {
            pairs.push(("FogOfWar", yes_no(v)));
        }
        if let Some(v) = self.multi_engineer {
            pairs.push(("MultiEngineer", yes_no(v)));
        }
        if let Some(v) = self.harvester_truce {
            pairs.push(("HarvesterTruce", yes_no(v)));
        }
        if let Some(v) = self.no_harvester_auto_attack {
            pairs.push(("NoHarvesterAutoAttack", yes_no(v)));
        }
        if let Some(ref v) = crate_limit {
            pairs.push(("UpgradeCrateLimit", v.as_str()));
        }
        if let Some(v) = self.extra_upgrade_crates {
            pairs.push(("ExtraUpgradeCrates", yes_no(v)));
        }
        set_ini_values(content, SKIRMISH_SECTION, &pairs)
    }
}

fn remember_context_profile(
    baseline: &mut ProfileBaseline,
    mod_ctx: Option<&ActiveModProfile>,
    active_id: &str,
    force_record_mod: bool,
) {
    if !active_id.eq_ignore_ascii_case(MOD_PROFILE_ID) {
        baseline.applied_mod_fingerprint = None;
    }
    match mod_ctx.filter(|ctx| !ctx.mod_folder.is_empty()) {
        Some(ctx) => {
            baseline.last_mod = Some(ctx.mod_folder.clone());
            if force_record_mod
                || ctx.shipped_profile.is_some()
                || baseline.mod_profiles.contains_key(&ctx.mod_folder)
            {
                baseline
                    .mod_profiles
                    .insert(ctx.mod_folder.clone(), active_id.to_owned());
            }
        }
        None => {
            baseline.last_mod = None;
            if (!baseline.mod_profiles.is_empty() || baseline.vanilla_profile.is_some())
                && !active_id.eq_ignore_ascii_case(MOD_PROFILE_ID)
            {
                baseline.vanilla_profile = Some(active_id.to_owned());
            }
        }
    }
}

fn apply_sparse_overlay_transition(
    baseline: &mut ProfileBaseline,
    prev_owned_keys: &BTreeSet<String>,
    prev_owned_limits: bool,
    target: &PlayProfile,
    options: &mut RetailOptionsProfile,
    skirmish: &mut SessionOptions,
) {
    // 1. Capture pre-override live values into `_baseline.json` for any key
    //    `target` is about to override that the outgoing overlay did not own.
    for key in target.settings.keys() {
        if !prev_owned_keys.contains(key)
            && let Some(live) = read_live_setting(key, options, skirmish)
        {
            baseline.settings.insert(key.clone(), live);
        }
    }
    if target.superweapon_limits.is_some() && !prev_owned_limits {
        baseline.superweapon_limits = Some(options.superweapon_limits().clone());
    }

    // 2. Revert keys that the outgoing overlay owned but `target` omits,
    //    restoring the player's exact pre-override baseline value.
    for key in prev_owned_keys {
        if target.settings.contains_key(key) {
            continue;
        }
        if let Some(spec) = setting_spec(key) {
            let restored = baseline
                .settings
                .remove(spec.key)
                .unwrap_or_else(|| spec.default.to_value());
            write_live_setting(spec.key, &restored, options, skirmish);
        }
    }
    if prev_owned_limits && target.superweapon_limits.is_none() {
        let restored = baseline.superweapon_limits.take().unwrap_or_default();
        options.set_superweapon_limits(restored);
    }

    // 3. Apply `target`'s explicit keys sparsely and record the active overlay.
    apply_portable_settings(target, options, skirmish);
    baseline.applied_keys = target.settings.keys().cloned().collect();
    baseline.applied_superweapon_limits = target.superweapon_limits.is_some();
    baseline.applied_mod_fingerprint = target
        .id
        .eq_ignore_ascii_case(MOD_PROFILE_ID)
        .then(|| target.overlay_fingerprint());
    options.set_active_profile_id(&target.id);
}

/// Reconcile the active Play Profile at launch when switching between vanilla
/// and a mod, launching a mod that ships `veraprofile.json`, or loading an
/// updated/removed `veraprofile.json`.
///
/// Returns `Ok(Some(patch))` when any Skirmish Game Option key was touched so
/// startup applies ONLY those keys to `MultiplayerShellRuntime` (preserving
/// untouched `[MultiplayerDialogSettings]` defaults and syncing `[Last Setup]`).
pub fn reconcile_startup_profile(
    settings_dir: &Path,
    mod_ctx: Option<&ActiveModProfile>,
    options: &mut RetailOptionsProfile,
) -> io::Result<Option<ReconciledSkirmishPatch>> {
    let mut baseline = try_load_baseline(settings_dir)?;
    let current_mod = mod_ctx
        .map(|ctx| ctx.mod_folder.as_str())
        .filter(|folder| !folder.is_empty());
    let shipped = shipped_of(mod_ctx);
    let previous_mod = baseline.last_mod.as_deref();
    let context_changed = previous_mod != current_mod;
    let current_active_id = options.active_profile_id().trim().to_owned();
    let on_mod_profile = current_active_id.eq_ignore_ascii_case(MOD_PROFILE_ID);
    let newly_shipped_for_mod = current_mod
        .is_some_and(|folder| shipped.is_some() && !baseline.mod_profiles.contains_key(folder));

    if !context_changed && !on_mod_profile && !newly_shipped_for_mod {
        return Ok(None);
    }

    // Same mod relaunch with an unchanged `veraprofile.json`: do not re-apply
    // over manual or Desktop Launcher edits to `VERA.INI`.
    if !context_changed
        && on_mod_profile
        && let Some(mod_preset) = shipped
        && let Some(previous) = baseline.applied_mod_fingerprint.as_deref()
    {
        let current = mod_preset.overlay_fingerprint();
        if previous == current {
            return Ok(None);
        }
        // Only the list of portable settings changed. Retire the old hash
        // without applying unrelated mod defaults over the player's edits.
        if mod_preset
            .legacy_mod_fingerprints
            .iter()
            .any(|hash| hash == previous)
        {
            baseline.applied_mod_fingerprint = Some(current);
            save_baseline(settings_dir, &baseline)?;
            return Ok(None);
        }
    }

    let original_baseline = baseline.clone();
    capture_vanilla_before_entering_mod(&mut baseline, mod_ctx, &current_active_id);

    let vanilla_fallback = || {
        let id = baseline
            .vanilla_profile
            .as_deref()
            .unwrap_or(DEFAULT_PROFILE_ID);
        load_profile(settings_dir, id)
    };

    let target = match current_mod {
        Some(folder) => match baseline.mod_profiles.get(folder) {
            Some(remembered_id) => load_exact_profile_with_mod(settings_dir, shipped, remembered_id)
                .or_else(|| shipped.cloned())
                .unwrap_or_else(vanilla_fallback),
            None => shipped.cloned().unwrap_or_else(vanilla_fallback),
        },
        None => vanilla_fallback(),
    };

    let mut skirmish = read_saved_skirmish_session(settings_dir);

    let mut prev_owned_keys = baseline.applied_keys.clone();
    let mut prev_owned_limits = baseline.applied_superweapon_limits;
    // Union with the outgoing profile's own keys ONLY for non-mod profiles
    // (e.g., upgrading from a baseline written before `applied_keys`).
    // Never pass the newly loaded `shipped` mod profile here: `baseline.applied_keys`
    // is always the exact ground truth for what the previous `mod-default` applied.
    if let Some(prev) = load_exact_profile(settings_dir, &current_active_id) {
        prev_owned_keys.extend(prev.settings.keys().cloned());
        prev_owned_limits |= prev.superweapon_limits.is_some();
    }

    let target_keys: BTreeSet<String> = target.settings.keys().cloned().collect();
    let id_changed = !current_active_id.eq_ignore_ascii_case(&target.id);
    let keys_changed =
        prev_owned_keys != target_keys || prev_owned_limits != target.superweapon_limits.is_some();
    let values_differ = target.settings.iter().any(|(key, wanted)| {
        read_live_setting(key, options, &skirmish).as_ref() != Some(wanted)
    }) || target
        .superweapon_limits
        .as_ref()
        .is_some_and(|wanted| wanted != options.superweapon_limits());
    let target_fingerprint = target
        .id
        .eq_ignore_ascii_case(MOD_PROFILE_ID)
        .then(|| target.overlay_fingerprint());
    let fingerprint_changed = baseline.applied_mod_fingerprint != target_fingerprint;

    if !id_changed && !keys_changed && !values_differ {
        baseline.applied_mod_fingerprint = target_fingerprint;
        remember_context_profile(&mut baseline, mod_ctx, &target.id, false);
        if baseline != original_baseline {
            save_baseline(settings_dir, &baseline)?;
        }
        return Ok(None);
    }

    let touched_skirmish_keys: BTreeSet<String> = prev_owned_keys
        .iter()
        .chain(target.settings.keys())
        .filter(|key| is_skirmish_session_key(key))
        .cloned()
        .collect();

    let prev_bases = skirmish.bases;
    let mut next_options = options.clone();
    apply_sparse_overlay_transition(
        &mut baseline,
        &prev_owned_keys,
        prev_owned_limits,
        &target,
        &mut next_options,
        &mut skirmish,
    );
    let short_game_override = reconcile_short_game_for_bases_transition(
        settings_dir,
        &mut baseline,
        prev_bases,
        skirmish.bases,
    );
    remember_context_profile(&mut baseline, mod_ctx, &target.id, false);
    let baseline_changed = fingerprint_changed || baseline != original_baseline;
    if baseline_changed {
        save_baseline(settings_dir, &baseline)?;
    }

    let mut patch = ReconciledSkirmishPatch::from_touched_keys(&touched_skirmish_keys, &skirmish);
    patch.short_game = short_game_override;
    let write_result = if !patch.is_empty() {
        profile_file::update(settings_dir, |input| {
            let output = next_options.transform_settings(input);
            patch.apply_to_ini(&output)
        })
    } else {
        next_options.commit_settings(settings_dir)
    };
    if let Err(error) = write_result {
        if baseline_changed
            && let Err(rollback_error) = save_baseline(settings_dir, &original_baseline)
        {
            log::warn!(
                "Could not restore Play Profile baseline after startup reconcile error: {rollback_error}"
            );
        }
        return Err(error);
    }
    *options = next_options;
    Ok((!patch.is_empty()).then_some(patch))
}

/// Switch the active Play Profile to `target` using pure sparse overlay
/// semantics backed by `<settings_dir>/PlayProfiles/_baseline.json`:
///
/// 1. Looks up the outgoing profile strictly by exact id (never clobbering
///    `Default` or mutating/polluting the outgoing profile file).
/// 2. For every key `target` is about to override that `previous` did NOT
///    override, captures the player's current live value into `_baseline.json`.
/// 3. For every key `previous` explicitly overrode that `target` does NOT
///    override, restores the player's pre-override value from `_baseline.json`
///    (falling back to stock defaults).
/// 4. Applies ONLY `target`'s explicit keys (and `superweapon_limits` when set),
///    records the active context choice, and commits `VERA.INI`.
pub fn switch_active_profile(
    settings_dir: &Path,
    mod_ctx: Option<&ActiveModProfile>,
    target: &PlayProfile,
    options: &mut RetailOptionsProfile,
    skirmish: &mut SessionOptions,
) -> io::Result<()> {
    let shipped = shipped_of(mod_ctx);
    let previous_id = options.active_profile_id().to_owned();
    let previous = load_exact_profile_with_mod(settings_dir, shipped, &previous_id);
    let mut baseline = try_load_baseline(settings_dir)?;
    let original_baseline = baseline.clone();

    capture_vanilla_before_entering_mod(&mut baseline, mod_ctx, &previous_id);

    let mut prev_owned_keys = baseline.applied_keys.clone();
    let mut prev_owned_limits = baseline.applied_superweapon_limits;
    if let Some(prev) = previous.as_ref() {
        prev_owned_keys.extend(prev.settings.keys().cloned());
        prev_owned_limits |= prev.superweapon_limits.is_some();
    }

    // Resolve into a draft. A failed save must leave the visible profile and rules intact.
    let mut next = options.clone();
    let mut next_session = *skirmish;
    let switching_ids = previous
        .as_ref()
        .is_none_or(|prev| !prev.id.eq_ignore_ascii_case(&target.id));
    let target_keys: BTreeSet<String> = target.settings.keys().cloned().collect();
    let keys_changed =
        prev_owned_keys != target_keys || prev_owned_limits != target.superweapon_limits.is_some();

    if switching_ids || keys_changed {
        apply_sparse_overlay_transition(
            &mut baseline,
            &prev_owned_keys,
            prev_owned_limits,
            target,
            &mut next,
            &mut next_session,
        );
    } else {
        apply_portable_settings(target, &mut next, &mut next_session);
        next.set_active_profile_id(&target.id);
    }

    let short_game_override = reconcile_short_game_for_bases_transition(
        settings_dir,
        &mut baseline,
        skirmish.bases,
        next_session.bases,
    );
    remember_context_profile(&mut baseline, mod_ctx, &target.id, true);
    commit_profile_state(
        settings_dir,
        &original_baseline,
        &baseline,
        &next,
        (next_session != *skirmish || short_game_override.is_some())
            .then_some((&next_session, short_game_override)),
    )?;
    *options = next;
    *skirmish = next_session;
    Ok(())
}

/// Publish the saved selection and any changed session rules together. The
/// shell can still hold an uninitialized session when coming from Options.
fn commit_profile_state(
    settings_dir: &Path,
    original_baseline: &ProfileBaseline,
    baseline: &ProfileBaseline,
    next: &RetailOptionsProfile,
    changed_session: Option<(&SessionOptions, Option<bool>)>,
) -> io::Result<()> {
    if baseline != original_baseline {
        save_baseline(settings_dir, baseline)?;
    }
    let result = match changed_session {
        Some((session, short_game_override)) => commit_options_and_skirmish_with_short_game(
            settings_dir,
            next,
            session,
            short_game_override,
        ),
        None => next.commit_settings(settings_dir),
    };
    if let Err(error) = result {
        if baseline != original_baseline
            && let Err(rollback_error) = save_baseline(settings_dir, original_baseline)
        {
            log::warn!(
                "Could not restore Play Profile baseline after commit error: {rollback_error}"
            );
        }
        return Err(error);
    }
    Ok(())
}

/// Save one edit without reapplying unrelated settings. The caller only sees
/// the new copy, active selection and live value after every write succeeds.
pub fn save_edited_profile(
    settings_dir: &Path,
    mod_ctx: Option<&ActiveModProfile>,
    profile: &mut PlayProfile,
    was_active: bool,
    change: EditChange,
    options: &mut RetailOptionsProfile,
    skirmish: &mut SessionOptions,
) -> io::Result<EditSaveOutcome> {
    let mut candidate = profile.clone();
    let edited_key = match change {
        EditChange::VisibilityOnly => None,
        EditChange::SetSetting { key, value } => {
            if !candidate.set_setting(key, value) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Invalid profile setting",
                ));
            }
            Some(key)
        }
        EditChange::UnsetSetting { key } if candidate.settings.remove(key).is_some() => Some(key),
        EditChange::UnsetSetting { key } => {
            // Resetting an inherited value changes a personal preference.
            // There is no override to remove and no reason to create a copy.
            let mut applied_live = false;
            if was_active
                && let Some(spec) = setting_spec(key)
                && let Some(live) = read_live_setting(spec.key, options, skirmish)
                && is_modified_from_default(spec, &live)
            {
                let mut next = options.clone();
                let mut session = *skirmish;
                write_live_setting(spec.key, &spec.default.to_value(), &mut next, &mut session);
                if session == *skirmish {
                    next.commit_settings(settings_dir)?;
                } else if skirmish.bases != session.bases {
                    let original_baseline = try_load_baseline(settings_dir)?;
                    let mut baseline = original_baseline.clone();
                    let short_game_override = reconcile_short_game_for_bases_transition(
                        settings_dir,
                        &mut baseline,
                        skirmish.bases,
                        session.bases,
                    );
                    commit_profile_state(
                        settings_dir,
                        &original_baseline,
                        &baseline,
                        &next,
                        Some((&session, short_game_override)),
                    )?;
                } else {
                    commit_options_and_skirmish(settings_dir, &next, &session)?;
                }
                *options = next;
                *skirmish = session;
                applied_live = true;
            }
            return Ok(EditSaveOutcome {
                cloned: false,
                applied_live,
            });
        }
    };

    let cloned = clone_preset_if_needed(settings_dir, mod_ctx, &mut candidate);
    let needs_live_commit = was_active && (cloned || edited_key.is_some());
    let original = if needs_live_commit {
        Some(try_load_baseline(settings_dir)?)
    } else {
        None
    };
    let path = save_profile(settings_dir, &candidate)?;
    if let Some(original) = original {
        let mut baseline = original.clone();
        let mut next = options.clone();
        let mut session = *skirmish;
        capture_vanilla_before_entering_mod(&mut baseline, mod_ctx, options.active_profile_id());
        if let Some(key) = edited_key {
            if let Some(value) = candidate.settings.get(key) {
                if !profile.settings.contains_key(key)
                    && let Some(live) = read_live_setting(key, options, skirmish)
                {
                    baseline.settings.insert(key.to_owned(), live);
                }
                write_live_setting(key, value, &mut next, &mut session);
            } else if let Some(value) = baseline
                .settings
                .remove(key)
                .or_else(|| setting_spec(key).map(|spec| spec.default.to_value()))
            {
                write_live_setting(key, &value, &mut next, &mut session);
            }
            baseline.applied_keys = candidate.settings.keys().cloned().collect();
            baseline.applied_superweapon_limits = candidate.superweapon_limits.is_some();
        }
        let short_game_override = reconcile_short_game_for_bases_transition(
            settings_dir,
            &mut baseline,
            skirmish.bases,
            session.bases,
        );
        remember_context_profile(&mut baseline, mod_ctx, &candidate.id, true);
        next.set_active_profile_id(&candidate.id);
        if let Err(error) = commit_profile_state(
            settings_dir,
            &original,
            &baseline,
            &next,
            (session != *skirmish || short_game_override.is_some())
                .then_some((&session, short_game_override)),
        ) {
            let rollback = if cloned {
                crate::util::file_system::remove_regular_file(&path).map(|_| ())
            } else {
                save_profile(settings_dir, profile).map(|_| ())
            };
            if let Err(rollback_error) = rollback {
                log::warn!(
                    "Could not roll back Play Profile {} after commit error: {rollback_error}",
                    candidate.id
                );
            }
            return Err(error);
        }
        *options = next;
        *skirmish = session;
    }
    *profile = candidate;
    Ok(EditSaveOutcome {
        cloned,
        applied_live: was_active && edited_key.is_some(),
    })
}

fn clone_preset_if_needed(
    settings_dir: &Path,
    mod_ctx: Option<&ActiveModProfile>,
    profile: &mut PlayProfile,
) -> bool {
    if !profile.built_in_preset {
        return false;
    }
    let existing = list_profiles_with_mod(settings_dir, shipped_of(mod_ctx));
    let desired_name = unique_copy_name(
        existing.iter().map(|p| p.name.as_str()),
        &profile.name,
        "Custom",
    );
    let id = unique_custom_id(settings_dir, &desired_name);
    *profile = profile.duplicate_as(&desired_name, id);
    true
}

/// Reset the built-in writable `Default` profile back to stock defaults.
/// Never touches `<settings_dir>/veraui.ini`.
/// Returns `Ok(true)` if `Default` was active and live state was reset.
pub fn reset_default_profile(
    settings_dir: &Path,
    mod_ctx: Option<&ActiveModProfile>,
    options: &mut RetailOptionsProfile,
    skirmish: &mut SessionOptions,
) -> io::Result<bool> {
    let previous = load_exact_profile(settings_dir, DEFAULT_PROFILE_ID)
        .unwrap_or_else(PlayProfile::default_profile);
    // Clear the old writable Default file without deleting it.
    let fresh = PlayProfile {
        built_in_preset: false,
        ..PlayProfile::default_profile()
    };
    let was_active = resolved_active_profile_id(Some(settings_dir), mod_ctx, options)
        .eq_ignore_ascii_case(DEFAULT_PROFILE_ID);
    if !was_active {
        match try_load_baseline(settings_dir) {
            Ok(_) => {}
            Err(error)
                if error.kind() == io::ErrorKind::InvalidData
                    && is_regular_baseline_file(settings_dir) =>
            {
                log::warn!(
                    "Corrupt Play Profile baseline {} detected during Reset Default; backing up and clearing baseline: {error}",
                    baseline_file_path(settings_dir).display()
                );
                backup_corrupt_baseline(settings_dir);
                save_baseline(settings_dir, &ProfileBaseline::default())?;
            }
            Err(error) => return Err(error),
        }
        save_profile(settings_dir, &fresh)?;
        return Ok(false);
    }

    let (original_baseline, corrupt_baseline_recovery) = match try_load_baseline(settings_dir) {
        Ok(baseline) => (baseline, false),
        Err(error)
            if error.kind() == io::ErrorKind::InvalidData
                && is_regular_baseline_file(settings_dir) =>
        {
            log::warn!(
                "Corrupt Play Profile baseline {} detected during Reset Default; backing up and resetting baseline: {error}",
                baseline_file_path(settings_dir).display()
            );
            (ProfileBaseline::default(), true)
        }
        Err(error) => return Err(error),
    };
    let mut baseline = original_baseline.clone();
    let mut next_options = options.clone();
    let mut next_skirmish = *skirmish;
    // Revert every key `Default` explicitly carried (plus all Skirmish rules
    // and per-superweapon overrides) back to stock defaults while preserving
    // unrelated personal/global settings.
    for key in previous.settings.keys() {
        if let Some(spec) = setting_spec(key) {
            write_live_setting(
                spec.key,
                &spec.default.to_value(),
                &mut next_options,
                &mut next_skirmish,
            );
            baseline.settings.remove(spec.key);
        }
    }
    for spec in SETTING_SPECS {
        if spec.skirmish_control.is_some() {
            write_live_setting(
                spec.key,
                &spec.default.to_value(),
                &mut next_options,
                &mut next_skirmish,
            );
            baseline.settings.remove(spec.key);
        }
    }
    next_options.set_superweapon_limits(BTreeMap::new());
    baseline.superweapon_limits.take();
    baseline.applied_keys.clear();
    baseline.applied_superweapon_limits = false;
    let short_game_override = reconcile_short_game_for_bases_transition(
        settings_dir,
        &mut baseline,
        skirmish.bases,
        next_skirmish.bases,
    );
    remember_context_profile(&mut baseline, mod_ctx, DEFAULT_PROFILE_ID, true);
    next_options.set_active_profile_id(DEFAULT_PROFILE_ID);

    // Commit baseline and VERA.INI before wiping `default.veraprofile.json` so
    // a failed VERA.INI or baseline write never destroys the saved Default file.
    if corrupt_baseline_recovery {
        commit_options_and_skirmish_with_short_game(
            settings_dir,
            &next_options,
            &next_skirmish,
            short_game_override,
        )?;
        backup_corrupt_baseline(settings_dir);
        if let Err(error) = save_baseline(settings_dir, &baseline) {
            if let Err(rollback_error) = commit_options_and_skirmish(settings_dir, options, skirmish)
            {
                log::warn!(
                    "Could not restore VERA.INI after Play Profile baseline recovery error: {rollback_error}"
                );
            }
            return Err(error);
        }
    } else {
        commit_profile_state(
            settings_dir,
            &original_baseline,
            &baseline,
            &next_options,
            Some((&next_skirmish, short_game_override)),
        )?;
    }
    if let Err(error) = save_profile(settings_dir, &fresh) {
        if let Err(rollback_error) = commit_options_and_skirmish(settings_dir, options, skirmish) {
            log::warn!(
                "Could not restore VERA.INI after Default profile reset error: {rollback_error}"
            );
        }
        if baseline != original_baseline
            && let Err(rollback_error) = save_baseline(settings_dir, &original_baseline)
        {
            log::warn!(
                "Could not restore Play Profile baseline after Default profile reset error: {rollback_error}"
            );
        }
        return Err(error);
    }
    *options = next_options;
    *skirmish = next_skirmish;
    Ok(true)
}

/// Delete a custom profile and, if it was active, switch cleanly back to
/// `Default` through [`switch_active_profile`] so the player's local baseline
/// values are restored before removing the file.
/// Returns `Ok((deleted, switched_live))`.
pub fn delete_profile_and_switch_if_active(
    settings_dir: &Path,
    mod_ctx: Option<&ActiveModProfile>,
    picked: &PlayProfile,
    options: &mut RetailOptionsProfile,
    skirmish: &mut SessionOptions,
) -> io::Result<(bool, bool)> {
    // Validate and resolve the single deletable regular file BEFORE mutating
    // live state, `VERA.INI`, or `_baseline.json` so a symlink or ambiguous
    // colliding target never switches the player away to `Default`.
    let Some(target_path) = resolve_deletable_profile_path(settings_dir, &picked.id)? else {
        return Ok((false, false));
    };
    let was_active = resolved_active_profile_id(Some(settings_dir), mod_ctx, options)
        .eq_ignore_ascii_case(&picked.id);
    if was_active {
        let fallback = load_exact_profile(settings_dir, DEFAULT_PROFILE_ID)
            .unwrap_or_else(PlayProfile::default_profile);
        switch_active_profile(settings_dir, mod_ctx, &fallback, options, skirmish)?;
    }
    let deleted = crate::util::file_system::remove_regular_file(&target_path)?;
    if deleted && let Ok(mut baseline) = try_load_baseline(settings_dir) {
        let original_baseline = baseline.clone();
        if baseline
            .vanilla_profile
            .as_deref()
            .is_some_and(|id| id.eq_ignore_ascii_case(&picked.id))
        {
            baseline.vanilla_profile = None;
        }
        baseline
            .mod_profiles
            .retain(|_, id| !id.eq_ignore_ascii_case(&picked.id));
        if baseline != original_baseline {
            save_baseline(settings_dir, &baseline)?;
        }
    }
    Ok((deleted, deleted && was_active))
}

/// Sync ONLY Skirmish Game Options keys that actually changed while the popup
/// was open (`before_*` vs current) into the active profile cleanly in one pass.
///
/// - When nothing changed in the popup, returns `None` immediately without
///   forking presets or touching disk.
/// - If a read-only built-in or mod preset (`Classic YR`, `Skirmish Sandbox`,
///   or a mod's `veraprofile.json`) is active and the player changed a Skirmish
///   rule or superweapon limit, forks the preset into a uniquely-named writable
///   custom copy, records pre-edit baselines for any newly-added keys, updates
///   `ActiveProfile` and per-mod memory, and returns `Some(forked_name)`.
/// - Basic and Advanced leave ordinary edits in `VERA.INI`. Basic also syncs
///   settings the player explicitly added to it through Customize.
pub fn sync_skirmish_game_options_into_active_profile(
    settings_dir: &Path,
    mod_ctx: Option<&ActiveModProfile>,
    before_options: &RetailOptionsProfile,
    before_skirmish: &SessionOptions,
    options: &mut RetailOptionsProfile,
    skirmish: &SessionOptions,
) -> Option<String> {
    if !options.play_profiles_enabled() {
        return None;
    }
    sync_skirmish_game_options_into_active_profile_with(
        settings_dir,
        mod_ctx,
        before_options,
        before_skirmish,
        options,
        skirmish,
        save_baseline,
    )
}

fn sync_skirmish_game_options_into_active_profile_with(
    settings_dir: &Path,
    mod_ctx: Option<&ActiveModProfile>,
    before_options: &RetailOptionsProfile,
    before_skirmish: &SessionOptions,
    options: &mut RetailOptionsProfile,
    skirmish: &SessionOptions,
    save_baseline_fn: impl Fn(&Path, &ProfileBaseline) -> io::Result<()>,
) -> Option<String> {
    let mut changed_keys = Vec::new();
    for spec in SETTING_SPECS {
        if spec.skirmish_control.is_none() {
            continue;
        }
        let before = read_live_setting(spec.key, before_options, before_skirmish);
        let after = read_live_setting(spec.key, options, skirmish);
        if before != after
            && let Some(val) = after
        {
            changed_keys.push((spec.key, before, val));
        }
    }
    let limits_changed = before_options.superweapon_limits() != options.superweapon_limits();
    if changed_keys.is_empty() && !limits_changed {
        return None;
    }

    let id = options.active_profile_id().to_owned();
    let shipped = shipped_of(mod_ctx);
    let mut current = load_exact_profile_with_mod(settings_dir, shipped, &id)?;

    // The two menu profiles use the player's normal live settings. A match
    // edit must never turn Advanced into a custom gameplay preset.
    if current.id == ADVANCED_PROFILE_ID {
        return None;
    }
    // Basic is the base layer in `VERA.INI`: only keep keys it already
    // explicitly carries in sync without accumulating every live Skirmish click.
    if current.id.eq_ignore_ascii_case(DEFAULT_PROFILE_ID) {
        let mut default_dirty = false;
        for (key, _, after) in &changed_keys {
            if current.settings.contains_key(*key)
                && current.settings.get(*key) != Some(after)
            {
                current.settings.insert((*key).to_owned(), after.clone());
                default_dirty = true;
            }
        }
        if limits_changed && current.superweapon_limits.is_some() {
            current.superweapon_limits = Some(options.superweapon_limits().clone());
            default_dirty = true;
        }
        if default_dirty && let Err(error) = save_profile(settings_dir, &current) {
            log::warn!("Could not sync Play Profile {}: {error}", current.id);
        }
        return None;
    }

    let Ok(mut baseline) = try_load_baseline(settings_dir) else {
        return None;
    };
    let original_baseline = baseline.clone();

    if current.built_in_preset {
        let existing = list_profiles_with_mod(settings_dir, shipped);
        let desired_name = unique_copy_name(
            existing.iter().map(|p| p.name.as_str()),
            &current.name,
            "Custom",
        );
        let new_id = unique_custom_id(settings_dir, &desired_name);
        let mut forked = current.duplicate_as(&desired_name, new_id);
        for (key, before, after) in changed_keys {
            if !forked.settings.contains_key(key)
                && let Some(prev_val) = before
            {
                baseline.settings.insert(key.to_owned(), prev_val);
            }
            forked.settings.insert(key.to_owned(), after);
        }
        if limits_changed {
            if forked.superweapon_limits.is_none() {
                baseline.superweapon_limits = Some(before_options.superweapon_limits().clone());
            }
            forked.superweapon_limits = Some(options.superweapon_limits().clone());
        }
        return match save_profile(settings_dir, &forked) {
            Ok(saved_path) => {
                capture_vanilla_before_entering_mod(&mut baseline, mod_ctx, &id);
                baseline.applied_keys = forked.settings.keys().cloned().collect();
                baseline.applied_superweapon_limits = forked.superweapon_limits.is_some();
                remember_context_profile(&mut baseline, mod_ctx, &forked.id, true);
                if baseline != original_baseline
                    && let Err(error) = save_baseline_fn(settings_dir, &baseline)
                {
                    log::warn!("Could not save Play Profile baseline: {error}");
                    if let Err(rollback_error) =
                        crate::util::file_system::remove_regular_file(&saved_path)
                    {
                        log::warn!(
                            "Could not roll back forked Play Profile {} after baseline error: {rollback_error}",
                            forked.id
                        );
                    }
                    return None;
                }
                options.set_active_profile_id(&forked.id);
                Some(forked.name)
            }
            Err(error) => {
                log::warn!("Could not fork Play Profile {}: {error}", current.id);
                None
            }
        };
    }

    let previous_profile = current.clone();
    // Writable custom profile: record only keys actually edited in this popup.
    for (key, before, after) in changed_keys {
        if !current.settings.contains_key(key)
            && let Some(prev_val) = before
        {
            baseline.settings.insert(key.to_owned(), prev_val);
        }
        current.settings.insert(key.to_owned(), after);
    }
    if limits_changed {
        if current.superweapon_limits.is_none() {
            baseline.superweapon_limits = Some(before_options.superweapon_limits().clone());
        }
        current.superweapon_limits = Some(options.superweapon_limits().clone());
    }
    // Persist the profile before updating `_baseline.json` so a failed save
    // never records unpersisted `applied_keys`. If saving `_baseline.json`
    // subsequently fails, roll back the profile so disk stays consistent.
    if let Err(error) = save_profile(settings_dir, &current) {
        log::warn!("Could not sync Play Profile {}: {error}", current.id);
        return None;
    }
    baseline.applied_keys = current.settings.keys().cloned().collect();
    baseline.applied_superweapon_limits = current.superweapon_limits.is_some();
    if baseline != original_baseline
        && let Err(error) = save_baseline_fn(settings_dir, &baseline)
    {
        log::warn!("Could not save Play Profile baseline: {error}");
        if let Err(rollback_error) = save_profile(settings_dir, &previous_profile) {
            log::warn!(
                "Could not roll back Play Profile {} after baseline error: {rollback_error}",
                current.id
            );
        }
    }
    None
}

/// Sync Options / hotkey edits into the active profile when one of the keys
/// explicitly owned by that profile changed.
///
/// - If a read-only built-in or mod preset is active and the player changed one
///   of its owned Options keys (e.g. `HealthBars` or `AutoRepair`), forks the
///   preset into a uniquely-named writable custom profile and updates
///   `ActiveProfile` (plus per-mod memory) so the edit persists cleanly across
///   profile and mod switches (returns `true`).
/// - Changing keys the active profile does NOT own leaves the preset intact.
pub fn sync_options_edits_into_active_profile_mut(
    settings_dir: &Path,
    mod_ctx: Option<&ActiveModProfile>,
    options: &mut RetailOptionsProfile,
) -> bool {
    if !options.play_profiles_enabled() {
        return false;
    }
    sync_options_edits_into_active_profile_mut_with(settings_dir, mod_ctx, options, save_baseline)
}

fn sync_options_edits_into_active_profile_mut_with(
    settings_dir: &Path,
    mod_ctx: Option<&ActiveModProfile>,
    options: &mut RetailOptionsProfile,
    save_baseline_fn: impl Fn(&Path, &ProfileBaseline) -> io::Result<()>,
) -> bool {
    let id = options.active_profile_id().to_owned();
    let shipped = shipped_of(mod_ctx);
    let Some(mut current) = load_exact_profile_with_mod(settings_dir, shipped, &id) else {
        return false;
    };
    let dummy_skirmish = SessionOptions::default();
    let mut diffs = Vec::new();
    for spec in SETTING_SPECS {
        if is_skirmish_session_key(spec.key) || !current.settings.contains_key(spec.key) {
            continue;
        }
        if let Some(live_value) = read_live_setting(spec.key, options, &dummy_skirmish)
            && current.settings.get(spec.key) != Some(&live_value)
        {
            diffs.push((spec.key, live_value));
        }
    }
    if diffs.is_empty() {
        return false;
    }

    if current.built_in_preset {
        let Ok(mut baseline) = try_load_baseline(settings_dir) else {
            return false;
        };
        let original_baseline = baseline.clone();
        let existing = list_profiles_with_mod(settings_dir, shipped);
        let desired_name = unique_copy_name(
            existing.iter().map(|p| p.name.as_str()),
            &current.name,
            "Custom",
        );
        let new_id = unique_custom_id(settings_dir, &desired_name);
        let mut forked = current.duplicate_as(&desired_name, new_id);
        for (key, value) in diffs {
            forked.settings.insert(key.to_owned(), value);
        }
        match save_profile(settings_dir, &forked) {
            Ok(saved_path) => {
                capture_vanilla_before_entering_mod(&mut baseline, mod_ctx, &id);
                baseline.applied_keys = forked.settings.keys().cloned().collect();
                baseline.applied_superweapon_limits = forked.superweapon_limits.is_some();
                remember_context_profile(&mut baseline, mod_ctx, &forked.id, true);
                if baseline != original_baseline
                    && let Err(error) = save_baseline_fn(settings_dir, &baseline)
                {
                    log::warn!("Could not save Play Profile baseline: {error}");
                    if let Err(rollback_error) =
                        crate::util::file_system::remove_regular_file(&saved_path)
                    {
                        log::warn!(
                            "Could not roll back forked Play Profile {} after baseline error: {rollback_error}",
                            forked.id
                        );
                    }
                    return false;
                }
                options.set_active_profile_id(&forked.id);
                return true;
            }
            Err(error) => {
                log::warn!("Could not fork Play Profile {}: {error}", current.id);
                return false;
            }
        }
    }

    for (key, value) in diffs {
        current.settings.insert(key.to_owned(), value);
    }
    if let Err(error) = save_profile(settings_dir, &current) {
        log::warn!("Could not sync Options edits into Play Profile {}: {error}", current.id);
    }
    false
}

/// Prepared external Options sync that computes any preset fork or custom
/// profile update purely in memory so the caller can verify `VERA.INI` commit
/// preconditions before touching `PlayProfiles/` and roll back cleanly on error.
pub struct ExternalOptionsProfileSync {
    target: PlayProfile,
    previous: Option<PlayProfile>,
    forked: bool,
    original_baseline: ProfileBaseline,
    next_baseline: Option<ProfileBaseline>,
}

/// Rollback handle returned by [`ExternalOptionsProfileSync::commit`].
pub struct ExternalOptionsProfileRollback {
    saved_path: std::path::PathBuf,
    previous: Option<PlayProfile>,
    forked: bool,
    forked_id: Option<String>,
    original_baseline: Option<ProfileBaseline>,
}

impl ExternalOptionsProfileSync {
    /// New `ActiveProfile` id if committing this sync forks a read-only preset.
    pub fn forked_active_profile_id(&self) -> Option<&str> {
        self.forked.then_some(self.target.id.as_str())
    }

    /// Persist the prepared profile (and baseline when forking). If saving
    /// `_baseline.json` fails after writing the profile, rolls back the profile
    /// before returning the original error.
    pub fn commit(self, settings_dir: &Path) -> io::Result<ExternalOptionsProfileRollback> {
        let saved_path = save_profile(settings_dir, &self.target)?;
        if let Some(next_baseline) = &self.next_baseline
            && let Err(error) = save_baseline(settings_dir, next_baseline)
        {
            let rollback = if self.forked {
                crate::util::file_system::remove_regular_file(&saved_path).map(|_| ())
            } else if let Some(prev) = &self.previous {
                save_profile(settings_dir, prev).map(|_| ())
            } else {
                Ok(())
            };
            if let Err(rollback_error) = rollback {
                log::warn!(
                    "Could not roll back Play Profile {} after baseline error: {rollback_error}",
                    self.target.id
                );
            }
            return Err(error);
        }
        Ok(ExternalOptionsProfileRollback {
            saved_path,
            previous: self.previous,
            forked: self.forked,
            forked_id: self.forked.then_some(self.target.id),
            original_baseline: self.next_baseline.is_some().then_some(self.original_baseline),
        })
    }
}

impl ExternalOptionsProfileRollback {
    pub fn forked_active_profile_id(&self) -> Option<&str> {
        self.forked_id.as_deref()
    }

    /// Best-effort rollback when the caller's final `VERA.INI` publish fails.
    pub fn rollback(self, settings_dir: &Path) {
        if let Some(original_baseline) = &self.original_baseline
            && let Err(error) = save_baseline(settings_dir, original_baseline)
        {
            log::warn!("Could not restore Play Profile baseline after commit error: {error}");
        }
        let profile_rollback = if self.forked {
            crate::util::file_system::remove_regular_file(&self.saved_path).map(|_| ())
        } else if let Some(prev) = &self.previous {
            save_profile(settings_dir, prev).map(|_| ())
        } else {
            Ok(())
        };
        if let Err(error) = profile_rollback {
            log::warn!(
                "Could not roll back Play Profile {} after commit error: {error}",
                self.saved_path.display()
            );
        }
    }
}

/// Prepare any active Play Profile update required by external Options edits
/// (such as the Desktop Launcher Options UI) without writing to disk yet.
///
/// Returns `None` if no allowlisted non-Skirmish key changed, `_baseline.json`
/// is unreadable/corrupt, `mod_ctx` does not match `baseline.last_mod`, or no
/// key owned by the active profile changed.
pub fn prepare_external_options_edits_for_active_profile(
    settings_dir: &Path,
    mod_ctx: Option<&ActiveModProfile>,
    before: &RetailOptionsProfile,
    after: &RetailOptionsProfile,
) -> Option<ExternalOptionsProfileSync> {
    let dummy_skirmish = SessionOptions::default();
    let mut changed_keys = Vec::new();
    for spec in SETTING_SPECS {
        if is_skirmish_session_key(spec.key) {
            continue;
        }
        let prev_val = read_live_setting(spec.key, before, &dummy_skirmish);
        let next_val = read_live_setting(spec.key, after, &dummy_skirmish);
        if prev_val != next_val
            && let Some(val) = next_val
        {
            changed_keys.push((spec.key, val));
        }
    }
    if changed_keys.is_empty() {
        return None;
    }

    let original_baseline = try_load_baseline(settings_dir).ok()?;
    let requested_mod = mod_ctx
        .map(|ctx| ctx.mod_folder.as_str())
        .filter(|folder| !folder.is_empty());
    if original_baseline.last_mod.as_deref() != requested_mod {
        return None;
    }

    let id = after.active_profile_id().to_owned();
    let shipped = shipped_of(mod_ctx);
    let current = load_exact_profile_with_mod(settings_dir, shipped, &id)?;
    let diffs: Vec<(&'static str, SettingValue)> = changed_keys
        .into_iter()
        .filter(|(key, val)| {
            current.settings.contains_key(*key) && current.settings.get(*key) != Some(val)
        })
        .collect();
    if diffs.is_empty() {
        return None;
    }

    if current.built_in_preset {
        let existing = list_profiles_with_mod(settings_dir, shipped);
        let desired_name = unique_copy_name(
            existing.iter().map(|p| p.name.as_str()),
            &current.name,
            "Custom",
        );
        let new_id = unique_custom_id(settings_dir, &desired_name);
        let mut forked = current.duplicate_as(&desired_name, new_id);
        for (key, value) in diffs {
            forked.settings.insert(key.to_owned(), value);
        }
        let mut next_baseline = original_baseline.clone();
        capture_vanilla_before_entering_mod(&mut next_baseline, mod_ctx, &id);
        next_baseline.applied_keys = forked.settings.keys().cloned().collect();
        next_baseline.applied_superweapon_limits = forked.superweapon_limits.is_some();
        remember_context_profile(&mut next_baseline, mod_ctx, &forked.id, true);
        return Some(ExternalOptionsProfileSync {
            target: forked,
            previous: None,
            forked: true,
            original_baseline,
            next_baseline: Some(next_baseline),
        });
    }

    let mut updated = current.clone();
    for (key, value) in diffs {
        updated.settings.insert(key.to_owned(), value);
    }
    Some(ExternalOptionsProfileSync {
        target: updated,
        previous: Some(current),
        forked: false,
        original_baseline,
        next_baseline: None,
    })
}

/// Sync external Options edits (such as the Desktop Launcher Options UI) into
/// the active Play Profile only when:
///
/// 1. At least one allowlisted non-Skirmish setting actually changed between
///    `before` and `after` (unrelated edits like audio volume never fork presets).
/// 2. `mod_ctx` matches `baseline.last_mod` (confirming `VERA.INI` actually
///    belongs to that mod/vanilla context rather than an unlaunched mod picked
///    in the launcher before starting it).
pub fn sync_external_options_edits_into_active_profile_mut(
    settings_dir: &Path,
    mod_ctx: Option<&ActiveModProfile>,
    before: &RetailOptionsProfile,
    after: &mut RetailOptionsProfile,
) -> bool {
    let Some(plan) =
        prepare_external_options_edits_for_active_profile(settings_dir, mod_ctx, before, after)
    else {
        return false;
    };
    let target_id = plan.target.id.clone();
    match plan.commit(settings_dir) {
        Ok(committed) => {
            if let Some(forked_id) = committed.forked_active_profile_id() {
                after.set_active_profile_id(forked_id);
                true
            } else {
                false
            }
        }
        Err(error) => {
            log::warn!("Could not sync external Options edits into Play Profile {target_id}: {error}");
            false
        }
    }
}

/// Read-only variant for immutable callers (e.g. quit persistence): keeps keys
/// already tracked by a saved writable profile in sync.
pub fn sync_options_edits_into_active_profile(
    settings_dir: &Path,
    options: &RetailOptionsProfile,
) {
    let id = options.active_profile_id();
    if !options.play_profiles_enabled()
        || is_built_in_preset_id(id)
        || !profile_exists_on_disk(settings_dir, id)
    {
        return;
    }
    let Some(mut current) = load_exact_profile(settings_dir, id) else {
        return;
    };
    if current.built_in_preset {
        return;
    }
    let dummy_skirmish = SessionOptions::default();
    let mut changed = false;
    for spec in SETTING_SPECS {
        if is_skirmish_session_key(spec.key) || !current.settings.contains_key(spec.key) {
            continue;
        }
        if let Some(live_value) = read_live_setting(spec.key, options, &dummy_skirmish)
            && current.settings.get(spec.key) != Some(&live_value)
        {
            current.settings.insert(spec.key.to_owned(), live_value);
            changed = true;
        }
    }
    if changed && let Err(error) = save_profile(settings_dir, &current) {
        log::warn!("Could not sync Options edits into Play Profile {}: {error}", current.id);
    }
}

fn is_skirmish_session_key(key: &str) -> bool {
    matches!(
        key,
        "TechLevel"
            | "UpgradeCrateLimit"
            | "ExtraUpgradeCrates"
            | "Bases"
            | "FogOfWar"
            | "MultiEngineer"
            | "HarvesterTruce"
            | "NoHarvesterAutoAttack"
    )
}

/// Update `[Skirmish]`'s 8 session-option keys inside `VERA.INI` bytes.
/// When `Bases` is disabled, also clears `ShortGame=no` so launching without
/// bases cannot trigger immediate Short Game defeat.
pub fn apply_skirmish_session_to_ini(content: &[u8], skirmish: &SessionOptions) -> Vec<u8> {
    apply_skirmish_session_to_ini_with_short_game(content, skirmish, None)
}

fn apply_skirmish_session_to_ini_with_short_game(
    content: &[u8],
    skirmish: &SessionOptions,
    short_game_override: Option<bool>,
) -> Vec<u8> {
    let yes_no = |v: bool| if v { "yes" } else { "no" };
    let tech_level = skirmish.tech_level.to_string();
    let crate_limit = skirmish.upgrade_crate_limit.to_string();
    let mut pairs = vec![
        ("TechLevel", tech_level.as_str()),
        ("Bases", yes_no(skirmish.bases)),
        ("FogOfWar", yes_no(skirmish.fog_of_war)),
        ("MultiEngineer", yes_no(skirmish.multi_engineer)),
        ("HarvesterTruce", yes_no(skirmish.harvester_truce)),
        (
            "NoHarvesterAutoAttack",
            yes_no(skirmish.no_harvester_auto_attack),
        ),
        ("UpgradeCrateLimit", crate_limit.as_str()),
        ("ExtraUpgradeCrates", yes_no(skirmish.extra_upgrade_crates)),
    ];
    if !skirmish.bases {
        pairs.push(("ShortGame", "no"));
    } else if let Some(short_game) = short_game_override {
        pairs.push(("ShortGame", yes_no(short_game)));
    }
    set_ini_values(content, SKIRMISH_SECTION, &pairs)
}

/// Read one allowlisted setting from `options` / `skirmish`.
pub fn read_live_setting(
    key: &str,
    options: &RetailOptionsProfile,
    skirmish: &SessionOptions,
) -> Option<SettingValue> {
    Some(match key {
        "SuperweaponLimit" => SettingValue::Int(i32::from(options.superweapon_limit())),
        "ProductionQueueLimit" => SettingValue::Int(options.production_queue_limit()),
        "TechLevel" => SettingValue::Int(skirmish.tech_level.clamp(1, 10)),
        "UpgradeCrateLimit" => SettingValue::Int(i32::from(skirmish.upgrade_crate_limit)),
        "ExtraUpgradeCrates" => SettingValue::Bool(skirmish.extra_upgrade_crates),
        "TerrainDeformation" => SettingValue::Bool(options.terrain_deformation()),
        "FixOriginalBugs" => SettingValue::Bool(options.fix_original_bugs()),
        "UnitRebalance" => SettingValue::Bool(options.unit_rebalance()),
        "DropshipLoadout" => SettingValue::Bool(options.dropship_loadout()),
        "VeraPathfinding" => SettingValue::Bool(!options.retail_pathfinding()),
        "Bases" => SettingValue::Bool(skirmish.bases),
        "FogOfWar" => SettingValue::Bool(skirmish.fog_of_war),
        "MultiEngineer" => SettingValue::Bool(skirmish.multi_engineer),
        "HarvesterTruce" => SettingValue::Bool(skirmish.harvester_truce),
        "NoHarvesterAutoAttack" => SettingValue::Bool(skirmish.no_harvester_auto_attack),
        "SkirmishCheats" => SettingValue::Bool(options.box_ticked(C::AllowCheats)),
        "BuildingProductionQueue" => SettingValue::Bool(options.building_production_queue()),
        "AutoRepair" => SettingValue::Bool(options.auto_repair()),
        "CrateMaximum" => SettingValue::Int(nearest_step(
            &CRATE_COUNT_STEPS,
            options.crate_maximum(),
        )),
        "CrateMinimum" => SettingValue::Int(nearest_step(
            &CRATE_COUNT_STEPS,
            options.crate_minimum(),
        )),
        "CrateRegen" => SettingValue::Int(nearest_step(
            &CRATE_REGEN_STEPS,
            options.crate_regen_minutes(),
        )),
        "TiberiumValuePercent" => SettingValue::Int(nearest_step(
            &TIBERIUM_PERCENT_STEPS,
            i32::from(options.tiberium_value_percent()),
        )),
        "TiberiumGrowthPercent" => SettingValue::Int(nearest_step(
            &TIBERIUM_PERCENT_STEPS,
            i32::from(options.tiberium_growth_percent()),
        )),
        "Sidebar" => SettingValue::Choice(sidebar_to_choice(options.sidebar()).to_owned()),
        "SidebarColumns" => SettingValue::Int(options.sidebar_columns().ini_value()),
        "HealthBars" => {
            SettingValue::Choice(health_bars_to_choice(options.health_bars()).to_owned())
        }
        "UpgradeSymbols" => SettingValue::Bool(options.upgrade_symbols()),
        "HdRadar" => SettingValue::Bool(options.box_ticked(C::HdRadar)),
        "CompactSuperTimers" => SettingValue::Bool(options.compact_super_timers()),
        "GroupedSuperTimers" => SettingValue::Bool(options.grouped_super_timers()),
        "SuperweaponBuildingTimers" => SettingValue::Bool(options.superweapon_building_timers()),
        "DetailedEvaText" => SettingValue::Bool(options.detailed_eva_text()),
        "EvaNotificationCompensation" => {
            SettingValue::Int(i32::from(options.eva_notification_compensation()))
        }
        "ConvenienceHelp" => SettingValue::Bool(options.convenience_help()),
        "BuildPerimeter" => SettingValue::Bool(options.build_perimeter()),
        "PlacementPreview" => SettingValue::Bool(options.placement_preview()),
        "Tooltips" => SettingValue::Bool(options.tooltips()),
        "UnitActionLines" => SettingValue::Bool(options.unit_action_lines()),
        "ShowHidden" => SettingValue::Bool(options.show_hidden()),
        "ExperimentalMaster" => SettingValue::Bool(options.box_ticked(C::ExperimentalMaster)),
        "SidebarSixTabs" => SettingValue::Bool(options.box_ticked(C::SidebarSixTabs)),
        "PerFactoryQueues" => SettingValue::Bool(options.box_ticked(C::PerFactoryQueues)),
        "LeftSupportPowerBar" => SettingValue::Bool(options.box_ticked(C::LeftSupportPowerBar)),
        "LeftSupportPowerLayout" => {
            SettingValue::Choice(options.left_support_power_layout().ini_value().to_owned())
        }
        "LeftSupportPowerScale" => {
            SettingValue::Choice(options.left_support_power_scale().ini_value().to_string())
        }
        "LeftSupportPowerNumbers" => SettingValue::Bool(options.left_support_power_numbers()),
        "HouseColorStrength" => SettingValue::Int(i32::from(options.house_color_strength())),
        "ColorVisionMode" => {
            SettingValue::Choice(color_vision_to_choice(options.color_vision()).to_owned())
        }
        "YROriginalStyle" => SettingValue::Bool(options.box_ticked(C::YrOriginalStyle)),
        "OriginalShape" => SettingValue::Bool(options.original_shape()),
        "RenderInterpolation" => SettingValue::Bool(options.render_interpolation()),
        "SmoothOnlineMenus" => SettingValue::Bool(options.box_ticked(C::SmoothOnlineMenus)),
        "HdMapPreviews" => SettingValue::Bool(options.box_ticked(C::HdMapPreviews)),
        "CommanderFeedback" => SettingValue::Bool(options.commander_feedback()),
        "CustomEndGameBanner" => SettingValue::Bool(options.custom_end_game_banner()),
        "CustomEndGameScore" => SettingValue::Bool(options.custom_end_game_score()),
        "CustomEndGameMovie" => SettingValue::Bool(options.custom_end_game_movie()),
        "MinimapBeacons" => SettingValue::Bool(options.minimap_beacons()),
        "TeammateCursors" => SettingValue::Bool(options.teammate_cursors()),
        _ => return None,
    })
}

/// Write one allowlisted setting into `options` / `skirmish`.
pub fn write_live_setting(
    key: &str,
    value: &SettingValue,
    options: &mut RetailOptionsProfile,
    skirmish: &mut SessionOptions,
) {
    match key {
        "SuperweaponLimit" => {
            if let Some(limit) = value.as_int() {
                options.keep_skirmish_rules(
                    admitted_superweapon_limit(limit),
                    options.terrain_deformation(),
                    options.fix_original_bugs(),
                    options.retail_pathfinding(),
                    options.box_ticked(C::AllowCheats),
                );
            }
        }
        "TechLevel" => {
            if let Some(level) = value.as_int() {
                skirmish.tech_level = level.clamp(1, 10);
            }
        }
        "UpgradeCrateLimit" => {
            if let Some(limit) = value.as_int() {
                skirmish.upgrade_crate_limit = admitted_upgrade_crate_limit(i64::from(limit));
            }
        }
        "ExtraUpgradeCrates" => {
            if let Some(on) = value.as_bool() {
                skirmish.extra_upgrade_crates = on;
            }
        }
        "TerrainDeformation" => {
            if let Some(on) = value.as_bool() {
                options.keep_skirmish_rules(
                    options.superweapon_limit(),
                    on,
                    options.fix_original_bugs(),
                    options.retail_pathfinding(),
                    options.box_ticked(C::AllowCheats),
                );
            }
        }
        "FixOriginalBugs" => {
            if let Some(on) = value.as_bool() {
                options.keep_skirmish_rules(
                    options.superweapon_limit(),
                    options.terrain_deformation(),
                    on,
                    options.retail_pathfinding(),
                    options.box_ticked(C::AllowCheats),
                );
            }
        }
        "ProductionQueueLimit" => {
            if let Some(total) = value.as_int() {
                options.set_production_queue_limit(total);
            }
        }
        "UnitRebalance" => {
            if let Some(on) = value.as_bool() {
                options.set_unit_rebalance(on);
            }
        }
        "DropshipLoadout" => {
            if let Some(on) = value.as_bool() {
                options.set_dropship_loadout(on);
            }
        }
        "VeraPathfinding" => {
            if let Some(on) = value.as_bool() {
                options.keep_skirmish_rules(
                    options.superweapon_limit(),
                    options.terrain_deformation(),
                    options.fix_original_bugs(),
                    !on,
                    options.box_ticked(C::AllowCheats),
                );
            }
        }
        "Bases" => {
            if let Some(on) = value.as_bool() {
                skirmish.bases = on;
            }
        }
        "FogOfWar" => {
            if let Some(on) = value.as_bool() {
                skirmish.fog_of_war = on;
            }
        }
        "MultiEngineer" => {
            if let Some(on) = value.as_bool() {
                skirmish.multi_engineer = on;
            }
        }
        "HarvesterTruce" => {
            if let Some(on) = value.as_bool() {
                skirmish.harvester_truce = on;
            }
        }
        "NoHarvesterAutoAttack" => {
            if let Some(on) = value.as_bool() {
                skirmish.no_harvester_auto_attack = on;
            }
        }
        "SkirmishCheats" => {
            if let Some(on) = value.as_bool() {
                options.tick_box(C::AllowCheats, on);
            }
        }
        "BuildingProductionQueue" => {
            if let Some(on) = value.as_bool() {
                options.tick_box(C::BuildingProductionQueue, on);
            }
        }
        "AutoRepair" => {
            if let Some(on) = value.as_bool() {
                options.tick_box(C::AutoRepair, on);
            }
        }
        "CrateMaximum" => {
            if let Some(value) = value.as_int() {
                options.set_crate_maximum(nearest_step(&CRATE_COUNT_STEPS, value));
            }
        }
        "CrateMinimum" => {
            if let Some(value) = value.as_int() {
                options.set_crate_minimum(nearest_step(&CRATE_COUNT_STEPS, value));
            }
        }
        "CrateRegen" => {
            if let Some(value) = value.as_int() {
                options.set_crate_regen_minutes(nearest_step(&CRATE_REGEN_STEPS, value));
            }
        }
        "TiberiumValuePercent" => {
            if let Some(value) = value.as_int() {
                options.set_tiberium_value_percent(
                    nearest_step(&TIBERIUM_PERCENT_STEPS, value) as u16
                );
            }
        }
        "TiberiumGrowthPercent" => {
            if let Some(value) = value.as_int() {
                options.set_tiberium_growth_percent(
                    nearest_step(&TIBERIUM_PERCENT_STEPS, value) as u16
                );
            }
        }
        "Sidebar" => {
            if let Some(choice) = value.as_choice() {
                options.choose_sidebar(choice_to_sidebar(choice));
            }
        }
        "SidebarColumns" => {
            if let Some(columns) = value.as_int() {
                options.choose_sidebar_columns(SidebarColumns::from_ini_value(columns));
            }
        }
        "HealthBars" => {
            if let Some(choice) = value.as_choice() {
                options.choose_health_bars(choice_to_health_bars(choice));
            }
        }
        "UpgradeSymbols" => {
            if let Some(on) = value.as_bool() {
                options.set_upgrade_symbols(on);
            }
        }
        "HdRadar" => tick(options, C::HdRadar, value),
        "CompactSuperTimers" => tick(options, C::CompactSuperTimers, value),
        "GroupedSuperTimers" => tick(options, C::GroupedSuperTimers, value),
        "SuperweaponBuildingTimers" => {
            if let Some(on) = value.as_bool() {
                options.show_superweapon_building_timers(on);
            }
        }
        "DetailedEvaText" => tick(options, C::DetailedEvaText, value),
        "EvaNotificationCompensation" => {
            if let Some(level) = value.as_int() {
                options.choose_eva_notification_compensation(level.clamp(0, 3) as u8);
            }
        }
        "ConvenienceHelp" => tick(options, C::ConvenienceHelp, value),
        "BuildPerimeter" => tick(options, C::BuildPerimeter, value),
        "PlacementPreview" => tick(options, C::PlacementPreview, value),
        "Tooltips" => tick(options, C::Tooltips, value),
        "UnitActionLines" => tick(options, C::TargetLines, value),
        "ShowHidden" => tick(options, C::ShowHidden, value),
        "ExperimentalMaster" => tick(options, C::ExperimentalMaster, value),
        "SidebarSixTabs" => tick(options, C::SidebarSixTabs, value),
        "PerFactoryQueues" => tick(options, C::PerFactoryQueues, value),
        "LeftSupportPowerBar" => tick(options, C::LeftSupportPowerBar, value),
        "LeftSupportPowerLayout" => {
            if let Some(choice) = value.as_choice() {
                options.choose_left_support_power_layout(LeftSupportPowerLayout::from_ini_value(
                    choice,
                ));
            }
        }
        "LeftSupportPowerScale" => {
            if let Some(choice) = value.as_choice() {
                let scale = if choice == "100" { 100 } else { 75 };
                options.choose_left_support_power_scale(LeftSupportPowerScale::from_ini_value(
                    scale,
                ));
            }
        }
        "LeftSupportPowerNumbers" => tick(options, C::LeftSupportPowerNumbers, value),
        "HouseColorStrength" => {
            if let Some(strength) = value.as_int() {
                options.choose_house_color_strength(clamped_strength(strength));
            }
        }
        "ColorVisionMode" => {
            if let Some(choice) = value.as_choice() {
                options.choose_color_vision(choice_to_color_vision(choice));
            }
        }
        "YROriginalStyle" => tick(options, C::YrOriginalStyle, value),
        "OriginalShape" => tick(options, C::OriginalShape, value),
        "RenderInterpolation" => tick(options, C::RenderInterpolation, value),
        "SmoothOnlineMenus" => tick(options, C::SmoothOnlineMenus, value),
        "HdMapPreviews" => tick(options, C::HdMapPreviews, value),
        "CommanderFeedback" => tick(options, C::CommanderFeedback, value),
        "CustomEndGameBanner" => tick(options, C::CustomEndGameBanner, value),
        "CustomEndGameScore" => tick(options, C::CustomEndGameScore, value),
        "CustomEndGameMovie" => tick(options, C::CustomEndGameMovie, value),
        "MinimapBeacons" => tick(options, C::MinimapBeacons, value),
        "TeammateCursors" => tick(options, C::TeammateCursors, value),
        _ => {}
    }
}

fn tick(options: &mut RetailOptionsProfile, id: C, value: &SettingValue) {
    if let Some(on) = value.as_bool() {
        options.tick_box(id, on);
    }
}

fn sidebar_to_choice(size: SidebarSize) -> &'static str {
    match size {
        SidebarSize::Normal => "Normal",
        SidebarSize::Large => "Large",
        SidebarSize::ExtraLarge => "XL",
    }
}

fn choice_to_sidebar(choice: &str) -> SidebarSize {
    if choice.eq_ignore_ascii_case("Large") {
        SidebarSize::Large
    } else if choice.eq_ignore_ascii_case("XL") {
        SidebarSize::ExtraLarge
    } else {
        SidebarSize::Normal
    }
}

fn health_bars_to_choice(mode: HealthBarMode) -> &'static str {
    match mode {
        HealthBarMode::Vanilla => "Original",
        HealthBarMode::Always => "AllUnits",
        HealthBarMode::AlwaysExceptFull => "AllUnitsNotFull",
    }
}

fn choice_to_health_bars(choice: &str) -> HealthBarMode {
    if choice.eq_ignore_ascii_case("AllUnits") {
        HealthBarMode::Always
    } else if choice.eq_ignore_ascii_case("AllUnitsNotFull") {
        HealthBarMode::AlwaysExceptFull
    } else {
        HealthBarMode::Vanilla
    }
}

fn color_vision_to_choice(mode: ColorVisionMode) -> &'static str {
    match mode {
        ColorVisionMode::Off => "Off",
        ColorVisionMode::Generic => "Generic",
        ColorVisionMode::Deuteranopia => "Deuteranopia",
        ColorVisionMode::Protanopia => "Protanopia",
        ColorVisionMode::Tritanopia => "Tritanopia",
    }
}

fn choice_to_color_vision(choice: &str) -> ColorVisionMode {
    if choice.eq_ignore_ascii_case("Generic") {
        ColorVisionMode::Generic
    } else if choice.eq_ignore_ascii_case("Deuteranopia") {
        ColorVisionMode::Deuteranopia
    } else if choice.eq_ignore_ascii_case("Protanopia") {
        ColorVisionMode::Protanopia
    } else if choice.eq_ignore_ascii_case("Tritanopia") {
        ColorVisionMode::Tritanopia
    } else {
        ColorVisionMode::Off
    }
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;
    use crate::app::frontend::startup_options::RetailStartupOptions;
    use crate::app::persistence::options_profile::RetailOptionsLoad;
    use crate::ui::main_menu_dialogs::options::DisplayTarget;
    use crate::util::play_profiles::load_baseline;
    use std::path::PathBuf;

    fn options_with_profiles() -> RetailOptionsProfile {
        let mut options = RetailOptionsProfile::default();
        options.enable_play_profiles();
        options
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "vera-play-profiles-persist-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn standard_menus_show_all_controls_regardless_of_saved_profile() {
        let session = SessionOptions::default();
        let mut shell = SkirmishShellState::default();
        for selection in [
            "",
            "ActiveProfile=default",
            "ActiveProfile=@advanced",
            "ActiveProfile=classic-yr",
            "ActiveProfile=skirmish-sandbox",
            "ActiveProfile=mod-default",
            "ActiveProfile=missing",
            "MenuLevel=Full",
        ] {
            let options = RetailOptionsProfile::from_ini_text(&format!("[VERA]\n{selection}\n"));
            let plan = menu_plan(None, None, &options);
            assert!(plan.is_full(), "{selection}");
            assert!(!plan.shows_profiles(), "{selection}");
            assert!(!options.skirmish_cheats());
            assert!(!options.box_ticked(C::ExperimentalMaster));
            assert_eq!(
                visible_skirmish_controls(None, None, &options, &session),
                SkirmishControlKey::ALL
            );
            refresh_skirmish_profile_choices(None, None, &mut shell, &options);
            assert_eq!(shell.menu_plan(), plan);
            assert!(shell.profile_choices().is_empty());
        }
    }

    #[test]
    fn standard_menu_edits_persist_without_rewriting_a_saved_profile() {
        let dir = temp_dir("standard-menu-edits");
        let mut custom = PlayProfile::default_profile().duplicate_as("Mine", "mine".into());
        custom.set_setting("AutoRepair", SettingValue::Bool(false));
        custom.set_setting("FogOfWar", SettingValue::Bool(false));
        let path = save_profile(&dir, &custom).unwrap();
        let original = std::fs::read(&path).unwrap();
        let mut options = RetailOptionsProfile::from_ini_text("[VERA]\nActiveProfile=mine\n");
        assert!(menu_plan(Some(&dir), None, &options).is_full());
        assert!(profile_choices(Some(&dir), None, &options).is_empty());
        let before = options.clone();
        options.tick_box(C::AutoRepair, true);
        let session = SessionOptions::default();
        let mut edited = session;
        edited.fog_of_war = true;
        assert!(!sync_options_edits_into_active_profile_mut(
            &dir,
            None,
            &mut options
        ));
        assert_eq!(
            sync_skirmish_game_options_into_active_profile(
                &dir, None, &before, &session, &mut options, &edited,
            ),
            None
        );
        commit_options_and_skirmish(&dir, &options, &edited).unwrap();
        sync_options_edits_into_active_profile(&dir, &options);
        let saved = RetailOptionsLoad::from_settings(&dir, &RetailStartupOptions::default())
            .retained_profile;
        assert!(saved.auto_repair());
        assert!(read_saved_skirmish_session(&dir).fog_of_war);
        assert_eq!(saved.active_profile_id(), "mine");
        assert!(!saved.play_profiles_enabled());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert!(!baseline_file_path(&dir).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sparse_profile_switching_preserves_personal_and_global_settings() {
        let dir = temp_dir("sparse-isolation");
        let mut options = RetailOptionsProfile::default();
        options.choose_language("de".to_owned());
        options.choose_audio_output("Studio Speakers".to_owned());
        options.choose_display(DisplayTarget::from_ini_value("DISPLAY2"));
        options.remember_online_name("CommanderHalvor");
        options.choose_online_locale(7);
        options.tick_box(C::VSync, false);
        // Personal accessibility & control preferences NOT in presets:
        options.choose_color_vision(ColorVisionMode::Deuteranopia);
        options.tick_box(C::RightClickOrders, true);
        options.tick_box(C::MouseWheelZoom, true);
        options.choose_sidebar(SidebarSize::Large);
        options.tick_box(C::ShiftQueue, true);
        let mut skirmish = SessionOptions::default();

        // Seed VERA.INI with machine-local Paths and Hotkeys to prove they stay untouched.
        std::fs::write(
            profile_file::path(&dir),
            b"[Paths]\nGameDir=/games/yr\n[Hotkey]\nStopObject=83\n",
        )
        .unwrap();

        // Switch Default -> Skirmish Sandbox: personal accessibility/controls MUST survive!
        let sandbox = PlayProfile::skirmish_sandbox_preset();
        switch_active_profile(&dir, None, &sandbox, &mut options, &mut skirmish).unwrap();
        assert_eq!(options.active_profile_id(), "skirmish-sandbox");
        assert!(skirmish.extra_upgrade_crates);
        assert_eq!(skirmish.upgrade_crate_limit, 64);
        assert_eq!(options.superweapon_limit(), 10);
        assert!(options.terrain_deformation());
        assert!(options.auto_repair());
        assert_eq!(options.health_bars(), HealthBarMode::AlwaysExceptFull);
        // Personal preferences untouched:
        assert_eq!(options.color_vision(), ColorVisionMode::Deuteranopia);
        assert!(options.right_click_orders());
        assert!(options.mouse_wheel_zoom());
        assert_eq!(options.sidebar(), SidebarSize::Large);
        assert!(options.shift_queue());
        // Global machine-local settings untouched:
        assert_eq!(options.language(), Some("de"));
        assert_eq!(options.audio_output(), "Studio Speakers");
        assert_eq!(
            *options.display(),
            DisplayTarget::from_ini_value("DISPLAY2")
        );
        assert_eq!(options.online_name(), "CommanderHalvor");
        assert_eq!(options.online_locale(), 7);
        assert!(!options.vsync());

        // Switch Skirmish Sandbox -> Classic YR: personal preferences STILL untouched,
        // while Sandbox match rules revert cleanly to Classic YR.
        let classic = PlayProfile::classic_yr_preset();
        switch_active_profile(&dir, None, &classic, &mut options, &mut skirmish).unwrap();
        assert_eq!(options.active_profile_id(), "classic-yr");
        assert!(options.retail_pathfinding());
        assert_eq!(options.superweapon_limit(), 0);
        assert!(!skirmish.extra_upgrade_crates);
        assert_eq!(options.color_vision(), ColorVisionMode::Deuteranopia);
        assert!(options.right_click_orders());
        assert!(options.mouse_wheel_zoom());
        assert_eq!(options.sidebar(), SidebarSize::Large);

        // Switching back restores the default pathfinder and keeps personal preferences.
        let default = load_profile(&dir, DEFAULT_PROFILE_ID);
        switch_active_profile(&dir, None, &default, &mut options, &mut skirmish).unwrap();
        assert_eq!(options.active_profile_id(), DEFAULT_PROFILE_ID);
        assert!(!options.retail_pathfinding());
        assert!(!skirmish.extra_upgrade_crates);
        assert_eq!(options.superweapon_limit(), 0);
        assert_eq!(options.color_vision(), ColorVisionMode::Deuteranopia);
        assert!(options.right_click_orders());
        assert!(options.mouse_wheel_zoom());

        // VERA.INI preserved [Paths] and [Hotkey] and saved ActiveProfile.
        let ini_text = std::fs::read_to_string(profile_file::path(&dir)).unwrap();
        assert!(ini_text.contains("GameDir=/games/yr"));
        assert!(ini_text.contains("StopObject=83"));
        let reloaded =
            RetailOptionsLoad::from_settings(&dir, &RetailStartupOptions::default())
                .retained_profile;
        assert_eq!(reloaded.active_profile_id(), DEFAULT_PROFILE_ID);
        assert!(reloaded.right_click_orders());
        assert_eq!(reloaded.color_vision(), ColorVisionMode::Deuteranopia);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn production_queue_limit_can_be_saved_and_reset_from_a_basic_profile() {
        let mut options = options_with_profiles();
        let mut skirmish = SessionOptions::default();
        let key = "ProductionQueueLimit";
        for total in [0, 100, 500, 0] {
            let value = SettingValue::Int(total);
            write_live_setting(key, &value, &mut options, &mut skirmish);
            assert_eq!(read_live_setting(key, &options, &skirmish), Some(value));
            let visible = visible_skirmish_controls(None, None, &options, &skirmish);
            assert_eq!(
                visible.contains(&SkirmishControlKey::ProductionQueueLimit),
                total != 0
            );
            assert!(!options.building_production_queue());
        }
    }

    #[test]
    fn superweapon_limits_travel_with_profiles_and_non_default_hidden_rules_surface() {
        let dir = temp_dir("superweapon-limits-and-hidden");
        let mut options = options_with_profiles();
        let mut skirmish = SessionOptions::default();

        // Stock Basic shows no extra Game Options rules.
        assert!(visible_skirmish_controls(Some(&dir), None, &options, &skirmish).is_empty());

        // Advanced exposes every supported Skirmish rule.
        options.set_active_profile_id(ADVANCED_PROFILE_ID);
        assert_eq!(
            visible_skirmish_controls(Some(&dir), None, &options, &skirmish),
            SkirmishControlKey::ALL.to_vec()
        );
        options.set_active_profile_id(DEFAULT_PROFILE_ID);

        // Newly hidden controls automatically surface when their live values differ
        // from stock defaults, so active rules are never hidden silently.
        write_live_setting(
            "TerrainDeformation",
            &SettingValue::Bool(true),
            &mut options,
            &mut skirmish,
        );
        options.tick_box(C::AllowCheats, true);
        skirmish.upgrade_crate_limit = 8;
        skirmish.tech_level = 5;
        options.set_superweapon_limits([("NukeSpecial".to_owned(), 0u8)].into_iter().collect());
        let visible = visible_skirmish_controls(Some(&dir), None, &options, &skirmish);
        assert!(visible.contains(&SkirmishControlKey::TerrainDeformation));
        assert!(visible.contains(&SkirmishControlKey::SkirmishCheats));
        assert!(visible.contains(&SkirmishControlKey::UpgradeCrateLimit));
        assert!(visible.contains(&SkirmishControlKey::TechLevel));
        assert!(visible.contains(&SkirmishControlKey::SuperweaponLimit));

        // Switching to Classic YR clears NukeSpecial=0 (so banned nukes never leak
        // into Classic YR behind a hidden Superweapons page), and preserves Default's copy.
        let classic = PlayProfile::classic_yr_preset();
        switch_active_profile(&dir, None, &classic, &mut options, &mut skirmish).unwrap();
        assert!(options.superweapon_limits().is_empty());

        // Switching back to Default restores NukeSpecial=0!
        let default = load_profile(&dir, DEFAULT_PROFILE_ID);
        switch_active_profile(&dir, None, &default, &mut options, &mut skirmish).unwrap();
        assert_eq!(options.superweapon_limits().get("NukeSpecial"), Some(&0));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn editing_inactive_preset_clones_without_hijacking_and_game_options_edit_forks_active_preset() {
        let dir = temp_dir("preset-clone-and-fork");
        let mut options = options_with_profiles();
        let mut skirmish = SessionOptions::default();

        // Editing an INACTIVE preset creates a custom copy without hijacking Default!
        let mut classic = PlayProfile::classic_yr_preset();
        let outcome = save_edited_profile(
            &dir,
            None,
            &mut classic,
            false,
            EditChange::SetSetting {
                key: "AutoRepair",
                value: SettingValue::Bool(true),
            },
            &mut options,
            &mut skirmish,
        )
        .unwrap();
        assert!(outcome.cloned);
        assert!(!outcome.applied_live);
        assert_eq!(classic.name, "Classic YR (Custom)");
        assert_eq!(options.active_profile_id(), DEFAULT_PROFILE_ID);
        assert!(!options.auto_repair());
        assert!(!options.retail_pathfinding());

        // Repeat clone of Classic YR gets a unique display name ("Classic YR (Custom 2)").
        let mut classic2 = PlayProfile::classic_yr_preset();
        let outcome2 = save_edited_profile(
            &dir,
            None,
            &mut classic2,
            false,
            EditChange::VisibilityOnly,
            &mut options,
            &mut skirmish,
        )
        .unwrap();
        assert!(outcome2.cloned);
        assert_eq!(classic2.name, "Classic YR (Custom 2)");

        // Activate Classic YR with an unrelated non-default Skirmish option (MultiEngineer):
        // closing Game Options with NO changes must NOT fork Classic YR!
        skirmish.multi_engineer = true;
        let preset = PlayProfile::classic_yr_preset();
        switch_active_profile(&dir, None, &preset, &mut options, &mut skirmish).unwrap();
        assert_eq!(options.active_profile_id(), CLASSIC_YR_PROFILE_ID);
        assert!(skirmish.multi_engineer);
        let before_opt = options.clone();
        let before_sk = skirmish;
        assert_eq!(
            sync_skirmish_game_options_into_active_profile(
                &dir,
                None,
                &before_opt,
                &before_sk,
                &mut options,
                &skirmish
            ),
            None
        );
        assert_eq!(options.active_profile_id(), CLASSIC_YR_PROFILE_ID);

        // Now actually change FogOfWar in Game Options: must fork into a writable custom copy
        // carrying FogOfWar without sucking in untouched MultiEngineer!
        skirmish.fog_of_war = true;
        let forked_name = sync_skirmish_game_options_into_active_profile(
            &dir,
            None,
            &before_opt,
            &before_sk,
            &mut options,
            &skirmish,
        );
        assert!(forked_name.is_some());
        assert_ne!(options.active_profile_id(), CLASSIC_YR_PROFILE_ID);
        let forked = load_exact_profile(&dir, options.active_profile_id()).unwrap();
        assert_eq!(forked.settings.get("FogOfWar"), Some(&SettingValue::Bool(true)));
        assert!(!forked.settings.contains_key("MultiEngineer"));

        // Changing an Options key explicitly owned by Classic YR forks Classic YR cleanly,
        // while changing an unowned personal key leaves Classic YR intact.
        switch_active_profile(&dir, None, &preset, &mut options, &mut skirmish).unwrap();
        assert_eq!(options.active_profile_id(), CLASSIC_YR_PROFILE_ID);
        options.choose_color_vision(ColorVisionMode::Deuteranopia);
        assert!(!sync_options_edits_into_active_profile_mut(
            &dir,
            None,
            &mut options
        ));
        assert_eq!(options.active_profile_id(), CLASSIC_YR_PROFILE_ID);
        options.choose_health_bars(HealthBarMode::Always);
        assert!(sync_options_edits_into_active_profile_mut(
            &dir,
            None,
            &mut options
        ));
        assert_ne!(options.active_profile_id(), CLASSIC_YR_PROFILE_ID);
        let forked_opt = load_exact_profile(&dir, options.active_profile_id()).unwrap();
        assert_eq!(
            forked_opt.settings.get("HealthBars"),
            Some(&SettingValue::Choice("AllUnits".to_owned()))
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn baseline_preserves_personal_values_across_preset_and_custom_chains_without_polluting_profiles()
    {
        let dir = temp_dir("baseline-no-pollution");
        let mut options = RetailOptionsProfile::default();
        let mut skirmish = SessionOptions::default();

        // Player's personal ColorVision = Deuteranopia.
        options.choose_color_vision(ColorVisionMode::Deuteranopia);

        // Two small custom profiles: A sets only AutoRepair; B overrides ColorVision=Protanopia.
        let mut prof_a = PlayProfile::default_profile().duplicate_as("A", "prof-a".to_owned());
        prof_a.set_setting("AutoRepair", SettingValue::Bool(true));
        save_profile(&dir, &prof_a).unwrap();

        let mut prof_b = PlayProfile::default_profile().duplicate_as("B", "prof-b".to_owned());
        prof_b.set_setting(
            "ColorVisionMode",
            SettingValue::Choice("Protanopia".to_owned()),
        );
        save_profile(&dir, &prof_b).unwrap();

        // Repro A: Classic YR (read-only) -> B (overrides ColorVision) -> Classic YR:
        // Deuteranopia MUST be restored!
        let classic = PlayProfile::classic_yr_preset();
        switch_active_profile(&dir, None, &classic, &mut options, &mut skirmish).unwrap();
        assert_eq!(options.color_vision(), ColorVisionMode::Deuteranopia);
        switch_active_profile(&dir, None, &prof_b, &mut options, &mut skirmish).unwrap();
        assert_eq!(options.color_vision(), ColorVisionMode::Protanopia);
        switch_active_profile(&dir, None, &classic, &mut options, &mut skirmish).unwrap();
        assert_eq!(options.color_vision(), ColorVisionMode::Deuteranopia);

        // Repro B: Default -> A -> B -> Default:
        // A MUST NOT absorb ColorVisionMode, Default MUST NOT be polluted, and Deuteranopia survives!
        let default = load_profile(&dir, DEFAULT_PROFILE_ID);
        switch_active_profile(&dir, None, &default, &mut options, &mut skirmish).unwrap();
        switch_active_profile(&dir, None, &prof_a, &mut options, &mut skirmish).unwrap();
        switch_active_profile(&dir, None, &prof_b, &mut options, &mut skirmish).unwrap();
        assert_eq!(options.color_vision(), ColorVisionMode::Protanopia);
        switch_active_profile(&dir, None, &default, &mut options, &mut skirmish).unwrap();
        assert_eq!(options.color_vision(), ColorVisionMode::Deuteranopia);

        let a_on_disk = load_exact_profile(&dir, "prof-a").unwrap();
        assert_eq!(a_on_disk.settings.len(), 1);
        assert!(a_on_disk.settings.contains_key("AutoRepair"));
        assert!(!a_on_disk.settings.contains_key("ColorVisionMode"));

        // Unsetting ColorVisionMode on active B via Customize removes the key AND restores Deuteranopia!
        switch_active_profile(&dir, None, &prof_b, &mut options, &mut skirmish).unwrap();
        assert_eq!(options.color_vision(), ColorVisionMode::Protanopia);
        let mut editing_b = load_exact_profile(&dir, "prof-b").unwrap();
        let outcome = save_edited_profile(
            &dir,
            None,
            &mut editing_b,
            true,
            EditChange::UnsetSetting {
                key: "ColorVisionMode",
            },
            &mut options,
            &mut skirmish,
        )
        .unwrap();
        assert!(outcome.applied_live);
        assert!(!editing_b.settings.contains_key("ColorVisionMode"));
        assert_eq!(options.color_vision(), ColorVisionMode::Deuteranopia);

        // Activating a profile with Bases=false clears ShortGame=no in VERA.INI.
        std::fs::write(profile_file::path(&dir), b"[Skirmish]\nShortGame=yes\nBases=yes\n")
            .unwrap();
        let mut no_bases =
            PlayProfile::default_profile().duplicate_as("No Bases", "no-bases".to_owned());
        no_bases.set_setting("Bases", SettingValue::Bool(false));
        save_profile(&dir, &no_bases).unwrap();
        switch_active_profile(&dir, None, &no_bases, &mut options, &mut skirmish).unwrap();
        assert!(!skirmish.bases);
        let ini_text = std::fs::read_to_string(profile_file::path(&dir)).unwrap();
        assert!(ini_text.contains("Bases=no"));
        assert!(ini_text.contains("ShortGame=no"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dangling_active_profile_never_clobbers_default_and_reset_keeps_veraui_intact() {
        let dir = temp_dir("dangling-and-reset");
        let mut options = RetailOptionsProfile::default();
        let mut skirmish = SessionOptions::default();

        // Save Default with an explicit setting.
        let mut def = PlayProfile {
            built_in_preset: false,
            ..PlayProfile::default_profile()
        };
        def.set_setting("AutoRepair", SettingValue::Bool(true));
        save_profile(&dir, &def).unwrap();

        // Simulate a deleted custom ActiveProfile id while live AutoRepair is false:
        // switching to Classic YR MUST NOT overwrite Default with live AutoRepair=false!
        options.set_active_profile_id("deleted-custom-profile");
        let classic = PlayProfile::classic_yr_preset();
        switch_active_profile(&dir, None, &classic, &mut options, &mut skirmish).unwrap();
        assert_eq!(
            load_exact_profile(&dir, DEFAULT_PROFILE_ID)
                .unwrap()
                .settings
                .get("AutoRepair"),
            Some(&SettingValue::Bool(true))
        );

        // Reset Default never touches veraui.ini on disk!
        let veraui = dir.join("veraui.ini");
        std::fs::write(&veraui, b"[Layout]\nCustom=1\n").unwrap();
        let default = load_profile(&dir, DEFAULT_PROFILE_ID);
        switch_active_profile(&dir, None, &default, &mut options, &mut skirmish).unwrap();
        assert!(reset_default_profile(&dir, None, &mut options, &mut skirmish).unwrap());
        assert_eq!(
            std::fs::read_to_string(&veraui).unwrap(),
            "[Layout]\nCustom=1\n"
        );
        assert_eq!(
            load_profile(&dir, DEFAULT_PROFILE_ID),
            PlayProfile::default_profile()
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_setting_spec_matches_live_defaults_and_round_trips_a_cycled_value() {
        let mut options = RetailOptionsProfile::default();
        let mut skirmish = SessionOptions::default();

        for spec in SETTING_SPECS {
            let live_default = read_live_setting(spec.key, &options, &skirmish)
                .unwrap_or_else(|| panic!("missing read_live_setting arm for {}", spec.key));
            assert_eq!(
                live_default,
                spec.default.to_value(),
                "default mismatch for {}",
                spec.key
            );
            let next = crate::util::play_profiles::cycle_setting_value(spec, &live_default);
            assert_ne!(next, live_default, "cycle did not change {}", spec.key);
            write_live_setting(spec.key, &next, &mut options, &mut skirmish);
            let read_back = read_live_setting(spec.key, &options, &skirmish).unwrap();
            assert_eq!(read_back, next, "round-trip mismatch for {}", spec.key);
        }
    }

    #[test]
    fn mod_shipped_profile_reconciles_updates_forks_and_restores_vanilla_cleanly() {
        let dir = temp_dir("mod-shipped-lifecycle");
        let mut options = options_with_profiles();
        options.choose_health_bars(HealthBarMode::Always);
        options.choose_color_vision(ColorVisionMode::Deuteranopia);
        options.commit_settings(&dir).unwrap();

        // Pure vanilla startup with no mod history is a no-op.
        assert_eq!(
            reconcile_startup_profile(&dir, None, &mut options).unwrap(),
            None
        );
        assert_eq!(options.active_profile_id(), DEFAULT_PROFILE_ID);

        // Launch Mod A shipping veraprofile.json (v1): activates mod-default,
        // applies HealthBars=Original, SuperweaponLimit=2, FogOfWar=true,
        // preserves unrelated ColorVision=Deuteranopia, and returns updated session.
        let mod_a_v1 = PlayProfile::from_mod_json_bytes(
            br#"{
                "version": 1,
                "name": "Mental Omega",
                "settings": {
                    "HealthBars": "Original",
                    "SuperweaponLimit": 2,
                    "FogOfWar": true
                },
                "visible": { "skirmish_game_options": ["Bases", "FogOfWar"] }
            }"#,
            "Mental Omega",
        )
        .unwrap();
        let ctx_a_v1 = ActiveModProfile::new("MentalOmega", Some(mod_a_v1));
        let updated_skirmish =
            reconcile_startup_profile(&dir, Some(&ctx_a_v1), &mut options).unwrap();
        assert_eq!(options.active_profile_id(), MOD_PROFILE_ID);
        assert_eq!(options.health_bars(), HealthBarMode::Vanilla);
        assert_eq!(options.superweapon_limit(), 2);
        assert_eq!(options.color_vision(), ColorVisionMode::Deuteranopia);
        assert!(updated_skirmish.is_some_and(|patch| patch.fog_of_war == Some(true)
            && patch.tech_level.is_none()
            && patch.bases.is_none()));

        // Second launch of Mod A (unchanged v1) is an idempotent no-op.
        assert_eq!(
            reconcile_startup_profile(&dir, Some(&ctx_a_v1), &mut options).unwrap(),
            None
        );

        // Mod A updates veraprofile.json (v2): drops FogOfWar, changes HealthBars
        // to AllUnitsNotFull, adds AutoRepair=true. FogOfWar must revert to false,
        // while baseline must STILL remember player's pre-mod HealthBars=AllUnits!
        let mod_a_v2 = PlayProfile::from_mod_json_bytes(
            br#"{
                "version": 1,
                "name": "Mental Omega",
                "settings": {
                    "HealthBars": "AllUnitsNotFull",
                    "SuperweaponLimit": 2,
                    "AutoRepair": true
                }
            }"#,
            "Mental Omega",
        )
        .unwrap();
        let ctx_a_v2 = ActiveModProfile::new("MentalOmega", Some(mod_a_v2));
        let reverted_skirmish =
            reconcile_startup_profile(&dir, Some(&ctx_a_v2), &mut options).unwrap();
        assert_eq!(options.active_profile_id(), MOD_PROFILE_ID);
        assert_eq!(options.health_bars(), HealthBarMode::AlwaysExceptFull);
        assert!(options.auto_repair());
        assert!(reverted_skirmish.is_some_and(|patch| patch.fog_of_war == Some(false)
            && patch.tech_level.is_none()));

        // Switch directly from Mod A -> Mod B (different veraprofile.json):
        // Mod A's AutoRepair & SuperweaponLimit revert; Mod B's BuildingProductionQueue applies.
        let mod_b = PlayProfile::from_mod_json_bytes(
            br#"{
                "version": 1,
                "name": "Mod B",
                "settings": { "BuildingProductionQueue": true }
            }"#,
            "Mod B",
        )
        .unwrap();
        let ctx_b = ActiveModProfile::new("ModB", Some(mod_b));
        assert_eq!(
            reconcile_startup_profile(&dir, Some(&ctx_b), &mut options).unwrap(),
            None
        );
        assert_eq!(options.active_profile_id(), MOD_PROFILE_ID);
        assert!(!options.auto_repair());
        assert_eq!(options.superweapon_limit(), 0);
        assert_eq!(options.health_bars(), HealthBarMode::Always);
        assert!(options.building_production_queue());

        // Switch from Mod B -> Vanilla: Mod B's override reverts cleanly and
        // player's original vanilla settings (HealthBars=AllUnits, Deuteranopia) return.
        assert_eq!(
            reconcile_startup_profile(&dir, None, &mut options).unwrap(),
            None
        );
        assert_eq!(options.active_profile_id(), DEFAULT_PROFILE_ID);
        assert!(!options.building_production_queue());
        assert_eq!(options.health_bars(), HealthBarMode::Always);
        assert_eq!(options.color_vision(), ColorVisionMode::Deuteranopia);

        // Return to Mod A and edit an owned Options key (AutoRepair -> false):
        // forks mod-default into "Mental Omega (Custom)" and remembers it for Mod A.
        reconcile_startup_profile(&dir, Some(&ctx_a_v2), &mut options).unwrap();
        assert_eq!(options.active_profile_id(), MOD_PROFILE_ID);
        options.tick_box(C::AutoRepair, false);
        assert!(sync_options_edits_into_active_profile_mut(
            &dir,
            Some(&ctx_a_v2),
            &mut options
        ));
        let forked_id = options.active_profile_id().to_owned();
        assert_ne!(forked_id, MOD_PROFILE_ID);
        options.commit_settings(&dir).unwrap();

        // Leave to Vanilla, then come back to Mod A: player's forked custom profile
        // is restored (not overwritten back to mod-default).
        reconcile_startup_profile(&dir, None, &mut options).unwrap();
        assert_eq!(options.active_profile_id(), DEFAULT_PROFILE_ID);
        assert_eq!(options.health_bars(), HealthBarMode::Always);

        reconcile_startup_profile(&dir, Some(&ctx_a_v2), &mut options).unwrap();
        assert_eq!(options.active_profile_id(), forked_id);
        assert!(!options.auto_repair());
        assert_eq!(options.health_bars(), HealthBarMode::AlwaysExceptFull);

        // Delete the custom profile while active -> falls back to Default and restores baseline.
        let forked_profile = load_exact_profile(&dir, &forked_id).unwrap();
        let mut live_skirmish = SessionOptions::default();
        let (deleted, switched) = delete_profile_and_switch_if_active(
            &dir,
            Some(&ctx_a_v2),
            &forked_profile,
            &mut options,
            &mut live_skirmish,
        )
        .unwrap();
        assert!(deleted && switched);
        assert_eq!(options.active_profile_id(), DEFAULT_PROFILE_ID);
        assert_eq!(options.health_bars(), HealthBarMode::Always);

        // If a mod's veraprofile.json is later removed while mod-default was active,
        // startup gracefully reverts its overrides and falls back to vanilla profile.
        switch_active_profile(
            &dir,
            Some(&ctx_a_v2),
            ctx_a_v2.shipped_profile.as_ref().unwrap(),
            &mut options,
            &mut live_skirmish,
        )
        .unwrap();
        assert_eq!(options.active_profile_id(), MOD_PROFILE_ID);
        assert!(options.auto_repair());
        let ctx_a_removed = ActiveModProfile::new("MentalOmega", None);
        reconcile_startup_profile(&dir, Some(&ctx_a_removed), &mut options).unwrap();
        assert_eq!(options.active_profile_id(), DEFAULT_PROFILE_ID);
        assert!(!options.auto_repair());
        assert_eq!(options.health_bars(), HealthBarMode::Always);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn upgrading_an_unchanged_mod_preserves_manual_edits_but_accepts_later_updates() {
        let dir = temp_dir("mod-global-controls-upgrade");
        let mut options = RetailOptionsProfile::default();
        options.set_active_profile_id(MOD_PROFILE_ID);
        options.choose_health_bars(HealthBarMode::Always);
        options.tick_box(C::RightClickOrders, true);
        options.commit_settings(&dir).unwrap();
        let original = std::fs::read(profile_file::path(&dir)).unwrap();

        // Construct the fingerprint written when these were portable booleans.
        let mut old = PlayProfile::from_mod_json_bytes(
            br#"{"version":1,"settings":{"HealthBars":"Original"}}"#,
            "Mod",
        )
        .unwrap();
        for (key, enabled) in [
            ("RightClickOrders", false),
            ("MouseWheelZoom", true),
            ("ScrollWheelQueue", false),
            ("ShiftQueue", true),
            ("WideMainMenu", false),
        ] {
            old.settings.insert(key.into(), SettingValue::Bool(enabled));
        }
        let old_hash = old.overlay_fingerprint();
        let baseline = ProfileBaseline {
            last_mod: Some("example".into()),
            mod_profiles: [("example".into(), MOD_PROFILE_ID.into())]
                .into_iter()
                .collect(),
            applied_keys: old.settings.keys().cloned().collect(),
            applied_mod_fingerprint: Some(old_hash.clone()),
            ..Default::default()
        };
        save_baseline(&dir, &baseline).unwrap();
        let shipped = PlayProfile::from_mod_json_bytes(
            br#"{"version":1,"settings":{"HealthBars":"Original",
                "rightclickorders":"OFF","MouseWheelZoom":true,"ScrollWheelQueue":false,
                "ShiftQueue":"yes","WideMainMenu":"0"}}"#,
            "Mod",
        )
        .unwrap();
        assert_eq!(
            shipped.legacy_mod_fingerprints,
            std::slice::from_ref(&old_hash)
        );
        assert_eq!(shipped.settings.len(), 1);
        assert!(
            shipped
                .duplicate_as("Mine", "mine".into())
                .legacy_mod_fingerprints
                .is_empty()
        );
        let current_hash = shipped.overlay_fingerprint();
        assert_ne!(current_hash, old_hash);
        let ctx = ActiveModProfile::new("Example", Some(shipped));
        for _ in 0..2 {
            assert_eq!(
                reconcile_startup_profile(&dir, Some(&ctx), &mut options).unwrap(),
                None
            );
            assert_eq!(options.health_bars(), HealthBarMode::Always);
            assert!(options.right_click_orders());
            assert_eq!(std::fs::read(profile_file::path(&dir)).unwrap(), original);
            assert_eq!(
                load_baseline(&dir).applied_mod_fingerprint.as_ref(),
                Some(&current_hash)
            );
        }

        let changed = PlayProfile::from_mod_json_bytes(
            br#"{"version":1,"settings":{"HealthBars":"AllUnitsNotFull","RightClickOrders":false}}"#,
            "Mod",
        )
        .unwrap();
        let updated = ActiveModProfile::new("Example", Some(changed));
        reconcile_startup_profile(&dir, Some(&updated), &mut options).unwrap();
        assert_eq!(options.health_bars(), HealthBarMode::AlwaysExceptFull);
        assert!(options.right_click_orders());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn retired_sidebar_key_keeps_earlier_mod_profiles_recognizable() {
        let input = br#"{"version":1,"settings":{"smoothsidebar":"no","HdRadar":true,
                "OriginalAI":true,"RightClickOrders":false}}"#;
        let profile = PlayProfile::from_mod_json_bytes(input, "Mod").unwrap();
        assert!(setting_spec("SmoothSidebar").is_none());
        assert_eq!(profile.settings.len(), 1);
        assert_eq!(profile.settings["HdRadar"], SettingValue::Bool(true));
        let mut old = profile.clone();
        for (key, enabled) in [
            ("SmoothSidebar", false),
            ("OriginalAI", true),
            ("RightClickOrders", false),
        ] {
            old.settings
                .insert(key.to_owned(), SettingValue::Bool(enabled));
            assert!(
                profile
                    .legacy_mod_fingerprints
                    .contains(&old.overlay_fingerprint())
            );
        }
        let personal = PlayProfile::from_json_bytes(input).unwrap();
        assert_eq!(personal.settings, profile.settings);
        assert!(personal.legacy_mod_fingerprints.is_empty());
    }

    #[test]
    fn retiring_original_ai_preserves_manual_edits_across_both_mod_profile_upgrades() {
        let dir = temp_dir("mod-ai-upgrade");
        let shipped = PlayProfile::from_mod_json_bytes(
            br#"{"version":1,"settings":{"HealthBars":"Original",
                "originalai":"yes","RightClickOrders":false}}"#,
            "Mod",
        )
        .unwrap();
        assert_eq!(shipped.settings.len(), 1);
        let current = shipped.overlay_fingerprint();
        let ctx = ActiveModProfile::new("Example", Some(shipped.clone()));
        let mut old = shipped;
        old.settings
            .insert("OriginalAI".into(), SettingValue::Bool(true));
        for with_global_controls in [false, true] {
            if with_global_controls {
                old.settings
                    .insert("RightClickOrders".into(), SettingValue::Bool(false));
            }
            let mut options = RetailOptionsProfile::default();
            options.set_active_profile_id(MOD_PROFILE_ID);
            options.choose_health_bars(HealthBarMode::Always);
            options.commit_settings(&dir).unwrap();
            let original = std::fs::read(profile_file::path(&dir)).unwrap();
            let baseline = ProfileBaseline {
                last_mod: Some("example".into()),
                mod_profiles: [("example".into(), MOD_PROFILE_ID.into())]
                    .into_iter()
                    .collect(),
                applied_keys: old.settings.keys().cloned().collect(),
                applied_mod_fingerprint: Some(old.overlay_fingerprint()),
                ..Default::default()
            };
            save_baseline(&dir, &baseline).unwrap();
            assert_eq!(
                reconcile_startup_profile(&dir, Some(&ctx), &mut options).unwrap(),
                None
            );
            assert_eq!(options.health_bars(), HealthBarMode::Always);
            assert_eq!(std::fs::read(profile_file::path(&dir)).unwrap(), original);
            assert_eq!(
                load_baseline(&dir).applied_mod_fingerprint.as_ref(),
                Some(&current)
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mod_profile_update_preserves_non_default_personal_baseline_and_external_edits() {
        let dir = temp_dir("mod-update-baseline-and-fingerprint");
        let mut options = RetailOptionsProfile::default();
        // Non-default personal settings NOT in Mod A v1:
        options.tick_box(C::MinimapBeacons, true);
        options.set_superweapon_limits([("NukeSpecial".to_owned(), 0u8)].into_iter().collect());
        options.commit_settings(&dir).unwrap();

        // Launch Mod A v1 (overrides only HealthBars): personal MinimapBeacons & NukeSpecial stay untouched.
        let mod_a_v1 = PlayProfile::from_mod_json_bytes(
            br#"{"version":1,"name":"Mod A","settings":{"HealthBars":"Original"}}"#,
            "Mod A",
        )
        .unwrap();
        let ctx_v1 = ActiveModProfile::new("ModA", Some(mod_a_v1));
        reconcile_startup_profile(&dir, Some(&ctx_v1), &mut options).unwrap();
        assert_eq!(options.active_profile_id(), MOD_PROFILE_ID);
        assert!(options.box_ticked(C::MinimapBeacons));
        assert_eq!(options.superweapon_limits().get("NukeSpecial"), Some(&0));

        // External VERA.INI edit while veraprofile.json is UNCHANGED is NOT clobbered on relaunch.
        options.choose_health_bars(HealthBarMode::Always);
        options.commit_settings(&dir).unwrap();
        assert_eq!(
            reconcile_startup_profile(&dir, Some(&ctx_v1), &mut options).unwrap(),
            None
        );
        assert_eq!(options.health_bars(), HealthBarMode::Always);

        // Mod A updates to v2, newly overriding MinimapBeacons=false and superweapon_limits={}:
        // player's pre-override MinimapBeacons=true and NukeSpecial=0 MUST be captured into baseline!
        let mod_a_v2 = PlayProfile::from_mod_json_bytes(
            br#"{
                "version": 1,
                "name": "Mod A",
                "settings": {
                    "HealthBars": "Original",
                    "MinimapBeacons": false
                },
                "superweapon_limits": {}
            }"#,
            "Mod A",
        )
        .unwrap();
        let ctx_v2 = ActiveModProfile::new("ModA", Some(mod_a_v2));
        reconcile_startup_profile(&dir, Some(&ctx_v2), &mut options).unwrap();
        assert_eq!(options.active_profile_id(), MOD_PROFILE_ID);
        assert!(!options.box_ticked(C::MinimapBeacons));
        assert!(options.superweapon_limits().is_empty());

        // Returning to Vanilla MUST restore BOTH MinimapBeacons=true AND NukeSpecial=0!
        reconcile_startup_profile(&dir, None, &mut options).unwrap();
        assert_eq!(options.active_profile_id(), DEFAULT_PROFILE_ID);
        assert!(options.box_ticked(C::MinimapBeacons));
        assert_eq!(options.superweapon_limits().get("NukeSpecial"), Some(&0));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mod_profile_skirmish_patch_preserves_untouched_keys_and_handles_no_profile_mods() {
        let dir = temp_dir("mod-skirmish-patch-and-no-profile");
        let mut options = RetailOptionsProfile::default();
        options.commit_settings(&dir).unwrap();

        // Fresh VERA.INI (no [Skirmish] section): Mod A sets ONLY FogOfWar=true.
        // Untouched Skirmish keys (TechLevel, Bases, ...) MUST stay absent in VERA.INI
        // and unchanged when applying the patch over a mod's [MultiplayerDialogSettings]!
        let mod_a = PlayProfile::from_mod_json_bytes(
            br#"{"version":1,"name":"Mod A","settings":{"FogOfWar":true}}"#,
            "Mod A",
        )
        .unwrap();
        let ctx_a = ActiveModProfile::new("ModA", Some(mod_a));
        let patch = reconcile_startup_profile(&dir, Some(&ctx_a), &mut options)
            .unwrap()
            .expect("FogOfWar patch expected");
        assert_eq!(patch.fog_of_war, Some(true));
        assert_eq!(patch.tech_level, None);
        assert_eq!(patch.bases, None);

        let ini_text = std::fs::read_to_string(profile_file::path(&dir)).unwrap();
        assert!(ini_text.contains("FogOfWar=yes"));
        assert!(!ini_text.contains("TechLevel="));
        assert!(!ini_text.contains("Bases="));

        // Applying patch over mod's [MultiplayerDialogSettings] (TechLevel=5, Bases=false)
        // preserves TechLevel=5 and Bases=false while applying FogOfWar=true!
        let mut mod_dialog_session = SessionOptions {
            tech_level: 5,
            bases: false,
            fog_of_war: false,
            ..SessionOptions::default()
        };
        patch.apply_to(&mut mod_dialog_session);
        assert_eq!(mod_dialog_session.tech_level, 5);
        assert!(!mod_dialog_session.bases);
        assert!(mod_dialog_session.fog_of_war);

        // Simulate crash fallback where SkirmishSetups.ini still had FogOfWar=no while
        // VERA.INI [Skirmish] had FogOfWar=yes: returning to Vanilla MUST still write
        // FogOfWar=no into VERA.INI [Skirmish] so the two files stay in sync!
        std::fs::write(
            dir.join(SKIRMISH_SETUPS_FILE_NAME),
            b"[Last Setup]\nMap=test.yrm\nPlayer=0,0,-2,-2\nFogOfWar=no\n",
        )
        .unwrap();
        let revert_patch = reconcile_startup_profile(&dir, None, &mut options)
            .unwrap()
            .expect("FogOfWar revert patch expected");
        assert_eq!(revert_patch.fog_of_war, Some(false));
        let ini_after_vanilla = std::fs::read_to_string(profile_file::path(&dir)).unwrap();
        assert!(ini_after_vanilla.contains("FogOfWar=no"));

        // Vanilla (Classic YR) -> Mod C (no veraprofile.json) -> Vanilla keeps Classic YR;
        // then when Mod C later ships veraprofile.json, it auto-activates mod-default!
        let mut live_skirmish = SessionOptions::default();
        let classic = PlayProfile::classic_yr_preset();
        switch_active_profile(&dir, None, &classic, &mut options, &mut live_skirmish).unwrap();
        let ctx_c_none = ActiveModProfile::new("ModC", None);
        assert_eq!(
            reconcile_startup_profile(&dir, Some(&ctx_c_none), &mut options).unwrap(),
            None
        );
        assert_eq!(options.active_profile_id(), CLASSIC_YR_PROFILE_ID);

        let mod_c_shipped = PlayProfile::from_mod_json_bytes(
            br#"{"version":1,"name":"Mod C","settings":{"AutoRepair":true}}"#,
            "Mod C",
        )
        .unwrap();
        let ctx_c_with_profile = ActiveModProfile::new("ModC", Some(mod_c_shipped));
        reconcile_startup_profile(&dir, Some(&ctx_c_with_profile), &mut options).unwrap();
        assert_eq!(options.active_profile_id(), MOD_PROFILE_ID);
        assert!(options.auto_repair());

        // Customize VisibilityOnly on active mod-default forks into a custom copy and
        // remembers it for Mod C; deleting that custom copy while in Vanilla cleans up
        // the dangling mod_profiles entry so Mod C re-activates mod-default on next launch.
        let mut editing = ctx_c_with_profile.shipped_profile.clone().unwrap();
        let outcome = save_edited_profile(
            &dir,
            Some(&ctx_c_with_profile),
            &mut editing,
            true,
            EditChange::VisibilityOnly,
            &mut options,
            &mut live_skirmish,
        )
        .unwrap();
        assert!(outcome.cloned);
        assert_eq!(options.active_profile_id(), editing.id);

        reconcile_startup_profile(&dir, None, &mut options).unwrap();
        assert_eq!(options.active_profile_id(), CLASSIC_YR_PROFILE_ID);
        let (deleted, switched) = delete_profile_and_switch_if_active(
            &dir,
            None,
            &editing,
            &mut options,
            &mut live_skirmish,
        )
        .unwrap();
        assert!(deleted && !switched);
        assert!(!load_baseline(&dir).mod_profiles.contains_key("modc"));

        reconcile_startup_profile(&dir, Some(&ctx_c_with_profile), &mut options).unwrap();
        assert_eq!(options.active_profile_id(), MOD_PROFILE_ID);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn external_options_sync_guards_mismatched_mods_and_unrelated_edits() {
        let dir = temp_dir("external-options-sync-guards");
        let mut options = RetailOptionsProfile::default();
        options.commit_settings(&dir).unwrap();

        // Launch Mod A (sets AutoRepair=true, HealthBars=Original).
        let mod_a = PlayProfile::from_mod_json_bytes(
            br#"{
                "version": 1,
                "name": "Mod A",
                "settings": { "AutoRepair": true, "HealthBars": "Original" }
            }"#,
            "Mod A",
        )
        .unwrap();
        let ctx_a = ActiveModProfile::new("ModA", Some(mod_a));
        reconcile_startup_profile(&dir, Some(&ctx_a), &mut options).unwrap();
        assert_eq!(options.active_profile_id(), MOD_PROFILE_ID);

        // Case 1: Unlaunched Mod B selected in Desktop Launcher while VERA.INI still
        // belongs to Mod A -> MUST NOT fork Mod B or overwrite Mod A's applied_keys!
        let mod_b = PlayProfile::from_mod_json_bytes(
            br#"{
                "version": 1,
                "name": "Mod B",
                "settings": { "HealthBars": "AllUnits" }
            }"#,
            "Mod B",
        )
        .unwrap();
        let ctx_b = ActiveModProfile::new("ModB", Some(mod_b));
        let before = options.clone();
        let mut after_b = options.clone();
        after_b.choose_health_bars(HealthBarMode::AlwaysExceptFull);
        assert!(!sync_external_options_edits_into_active_profile_mut(
            &dir,
            Some(&ctx_b),
            &before,
            &mut after_b
        ));
        assert_eq!(after_b.active_profile_id(), MOD_PROFILE_ID);
        let bl = load_baseline(&dir);
        assert_eq!(bl.last_mod.as_deref(), Some("moda"));
        assert!(bl.applied_keys.contains("AutoRepair"));
        assert!(!bl.mod_profiles.contains_key("modb"));

        // Case 2: Unrelated edit (VSync / non-portable key) on matching Mod A while
        // VERA.INI already differs manually -> MUST NOT spuriously fork mod-default!
        let mut manual = options.clone();
        manual.choose_health_bars(HealthBarMode::Always);
        let mut after_unrelated = manual.clone();
        after_unrelated.tick_box(C::VSync, false);
        assert!(!sync_external_options_edits_into_active_profile_mut(
            &dir,
            Some(&ctx_a),
            &manual,
            &mut after_unrelated
        ));
        assert_eq!(after_unrelated.active_profile_id(), MOD_PROFILE_ID);

        // Case 3: Genuine edit to an owned portable key (HealthBars) on matching Mod A
        // cleanly forks mod-default into a custom copy and remembers it for Mod A.
        let mut after_same = options.clone();
        after_same.choose_health_bars(HealthBarMode::Always);
        assert!(sync_external_options_edits_into_active_profile_mut(
            &dir,
            Some(&ctx_a),
            &options,
            &mut after_same
        ));
        let forked_id = after_same.active_profile_id().to_owned();
        assert_ne!(forked_id, MOD_PROFILE_ID);
        assert_eq!(
            load_baseline(&dir).mod_profiles.get("moda").map(String::as_str),
            Some(forked_id.as_str())
        );
        let forked = load_exact_profile(&dir, &forked_id).unwrap();
        assert_eq!(
            forked.settings.get("HealthBars"),
            Some(&SettingValue::Choice("AllUnits".to_owned()))
        );

        // Case 4: Vanilla active (`Classic YR`), unlaunched Mod B selected in Launcher ->
        // MUST NOT fork or pollute `mod_profiles["modb"]`.
        let mut live_skirmish = SessionOptions::default();
        reconcile_startup_profile(&dir, None, &mut options).unwrap();
        let classic = PlayProfile::classic_yr_preset();
        switch_active_profile(&dir, None, &classic, &mut options, &mut live_skirmish).unwrap();
        let mut after_vanilla_with_b = options.clone();
        after_vanilla_with_b.choose_health_bars(HealthBarMode::Always);
        assert!(!sync_external_options_edits_into_active_profile_mut(
            &dir,
            Some(&ctx_b),
            &options,
            &mut after_vanilla_with_b
        ));
        assert_eq!(after_vanilla_with_b.active_profile_id(), CLASSIC_YR_PROFILE_ID);
        assert!(!load_baseline(&dir).mod_profiles.contains_key("modb"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn refresh_skirmish_profile_choices_populates_localized_and_custom_descriptions() {
        let dir = temp_dir("profile-choice-descriptions");
        let options = options_with_profiles();
        let mut skirmish_shell = SkirmishShellState::default();

        let mut custom =
            PlayProfile::default_profile().duplicate_as("My Custom", "custom-desc".to_owned());
        custom.description = "Custom hover note.".to_owned();
        save_profile(&dir, &custom).unwrap();

        let mod_no_desc = PlayProfile::from_mod_json_bytes(
            br#"{"version":1,"name":"Mod No Desc","settings":{"AutoRepair":true}}"#,
            "Mod No Desc",
        )
        .unwrap();
        let ctx = ActiveModProfile::new("ModNoDesc", Some(mod_no_desc));

        refresh_skirmish_profile_choices(Some(&dir), Some(&ctx), &mut skirmish_shell, &options);
        let choices = skirmish_shell.profile_choices();
        let by_id = |id: &str| choices.iter().find(|c| c.id == id).unwrap();

        assert_eq!(
            by_id(MOD_PROFILE_ID).description,
            crate::i18n::tr("VERA:ProfileDescMod")
        );
        assert_eq!(
            by_id(DEFAULT_PROFILE_ID).description,
            crate::i18n::tr("VERA:ProfileDescDefault")
        );
        assert_eq!(
            by_id(ADVANCED_PROFILE_ID).description,
            crate::i18n::tr("VERA:ProfileDescAdvanced")
        );
        assert_eq!(choices.len(), 4);
        assert!(by_id(DEFAULT_PROFILE_ID).active);
        assert_eq!(by_id("custom-desc").description, "Custom hover note.");
        assert_eq!(by_id("custom-desc").description_key, None);
        assert_eq!(by_id(MOD_PROFILE_ID).description_key, Some("VERA:ProfileDescMod"));

        // Relocalize refreshes built-in & mod-fallback strings while leaving custom text intact.
        let mut stale = skirmish_shell.profile_choices().to_vec();
        for choice in &mut stale {
            if choice.id == DEFAULT_PROFILE_ID || choice.id == MOD_PROFILE_ID {
                choice.label = "stale-label".to_owned();
                choice.description = "stale-desc".to_owned();
            }
        }
        skirmish_shell.set_profile_choices(stale);
        relocalize_skirmish_profile_choices(&mut skirmish_shell);
        let refreshed = skirmish_shell.profile_choices();
        let find = |id: &str| refreshed.iter().find(|c| c.id == id).unwrap();
        assert_eq!(
            find(DEFAULT_PROFILE_ID).label,
            crate::i18n::tr("VERA:ProfileNameDefault")
        );
        assert_eq!(
            find(DEFAULT_PROFILE_ID).description,
            crate::i18n::tr("VERA:ProfileDescDefault")
        );
        assert_eq!(find(MOD_PROFILE_ID).label, "stale-label");
        assert_eq!(
            find(MOD_PROFILE_ID).description,
            crate::i18n::tr("VERA:ProfileDescMod")
        );
        assert_eq!(find("custom-desc").description, "Custom hover note.");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn global_preferences_survive_legacy_overrides_copies_and_profile_switches() {
        use crate::ui::main_menu_dialogs::options::Zoom;
        use crate::util::play_profiles::{baseline_file_path, profiles_dir};
        let dir = temp_dir("global-controls");
        let mut options = options_with_profiles();
        let mut session = SessionOptions::default();
        let toggles = [
            ("RightClickOrders", C::RightClickOrders),
            ("MouseWheelZoom", C::MouseWheelZoom),
            ("ScrollWheelQueue", C::ScrollWheelQueue),
            ("ShiftQueue", C::ShiftQueue),
            ("WideMainMenu", C::WideMainMenu),
        ];
        // An older version may have remembered previous values for all five.
        std::fs::create_dir_all(profiles_dir(&dir)).unwrap();
        std::fs::write(baseline_file_path(&dir), br#"{
            "settings":{"RightClickOrders":false,"MouseWheelZoom":false,"ScrollWheelQueue":false,
                        "ShiftQueue":false,"WideMainMenu":false,"Zoom":100},
            "applied_keys":["RightClickOrders","MouseWheelZoom","ScrollWheelQueue","ShiftQueue","WideMainMenu","Zoom"]
        }"#).unwrap();
        assert!(load_baseline(&dir).is_empty());

        for on in [true, false] {
            let before = options.clone();
            for (_, id) in toggles {
                options.tick_box(id, on);
            }
            let zoom = if on { Zoom::Percent(150) } else { Zoom::Auto };
            options.choose_zoom(zoom);
            assert!(!sync_external_options_edits_into_active_profile_mut(
                &dir,
                None,
                &before,
                &mut options
            ));
            assert!(!sync_options_edits_into_active_profile_mut(
                &dir,
                None,
                &mut options
            ));
            let mut copy = PlayProfile::advanced_profile().duplicate_as("My menus", "mine".into());
            snapshot_live_overrides_into_copy(&mut copy, &options, &session);
            for (key, _) in toggles {
                assert!(!copy.settings.contains_key(key));
                assert!(read_live_setting(key, &options, &session).is_none());
                copy.settings.insert(key.into(), SettingValue::Bool(!on));
            }
            assert!(!copy.settings.contains_key("Zoom"));
            copy.settings.insert("Zoom".into(), SettingValue::Int(200));
            apply_portable_settings(&copy, &mut options, &mut session);
            for target in [
                PlayProfile::advanced_profile(),
                PlayProfile::default_profile(),
            ] {
                switch_active_profile(&dir, None, &target, &mut options, &mut session).unwrap();
                let saved =
                    RetailOptionsLoad::from_settings(&dir, &RetailStartupOptions::default())
                        .retained_profile;
                for (key, id) in toggles {
                    assert_eq!(options.box_ticked(id), on, "{key}");
                    assert_eq!(saved.box_ticked(id), on, "{key}");
                }
                assert_eq!(saved.zoom(), zoom);
                assert_eq!(saved.active_profile_id(), target.id);
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn basic_and_advanced_switch_without_forking_or_changing_live_settings() {
        let dir = temp_dir("basic-advanced");
        let mut options = options_with_profiles();
        options.tick_box(C::RightClickOrders, true);
        options.choose_language("de".into());
        let mut session = SessionOptions::default();
        for storage in [None, Some(dir.as_path())] {
            let choices = profile_choices(storage, None, &options);
            assert_eq!(choices.len(), 2);
            assert!(choices[0].active);
            assert_eq!(choices[1].id, ADVANCED_PROFILE_ID);
        }
        let advanced = PlayProfile::advanced_profile();
        switch_active_profile(&dir, None, &advanced, &mut options, &mut session).unwrap();
        let before = session;
        session.tech_level = 6;
        let old_options = options.clone();
        options.tick_box(C::AllowCheats, true);
        assert_eq!(
            sync_skirmish_game_options_into_active_profile(
                &dir,
                None,
                &old_options,
                &before,
                &mut options,
                &session,
            ),
            None
        );
        assert_eq!(options.active_profile_id(), ADVANCED_PROFILE_ID);
        for target in [PlayProfile::default_profile(), advanced] {
            switch_active_profile(&dir, None, &target, &mut options, &mut session).unwrap();
            assert!(options.right_click_orders());
            assert!(options.box_ticked(C::AllowCheats));
            assert_eq!(session.tech_level, 6);
            assert_eq!(options.language(), Some("de"));
            let mut saved = RetailOptionsLoad::from_settings(&dir, &RetailStartupOptions::default())
                .retained_profile;
            assert_eq!(saved.active_profile_id(), target.id);
            assert!(!saved.play_profiles_enabled());
            saved.enable_play_profiles();
            let plan = skirmish_menu_plan(Some(&dir), None, &saved, &session);
            assert_eq!(plan.is_full(), target.id == ADVANCED_PROFILE_ID);
            assert!(plan.shows(UiElement::Rule(SkirmishControlKey::TechLevel)));
            assert_eq!(available_profiles(Some(&dir), None, &options).len(), 2);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn customizing_advanced_remembers_exceptions_in_a_copy_and_keeps_the_original_complete() {
        let dir = temp_dir("advanced-menu-copy");
        let mut options = options_with_profiles();
        let mut session = SessionOptions::default();
        let advanced = PlayProfile::advanced_profile();
        switch_active_profile(&dir, None, &advanced, &mut options, &mut session).unwrap();

        let mut draft = advanced.clone();
        let key = OptionsControlKey::ShiftQueue;
        draft
            .visible
            .set_element_visible(UiElement::Options(key), false);
        let outcome = save_edited_profile(
            &dir,
            None,
            &mut draft,
            true,
            EditChange::VisibilityOnly,
            &mut options,
            &mut session,
        )
        .unwrap();
        assert!(outcome.cloned);
        assert_eq!(options.active_profile_id(), draft.id);
        let plan = menu_plan(Some(&dir), None, &options);
        assert!(!plan.shows_option(key));
        assert!(plan.shows_option(OptionsControlKey::BuildingProductionQueue));
        assert!(plan.shows_option(OptionsControlKey::ExperimentalPage));
        assert_eq!(plan, profile_menu_plan(&draft));
        assert_eq!(load_profile(&dir, ADVANCED_PROFILE_ID), advanced);
        assert_eq!(
            load_profile(&dir, DEFAULT_PROFILE_ID),
            PlayProfile::default_profile()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn changing_menu_before_skirmish_preserves_saved_setup_and_failed_save_keeps_selection() {
        let dir = temp_dir("menus-before-skirmish");
        let mut options = RetailOptionsProfile::default();
        let mut session = SessionOptions::default();
        let path = profile_file::path(&dir);
        std::fs::write(&path, b"[Skirmish]\nTechLevel=4\nFogOfWar=yes\n").unwrap();
        let advanced = PlayProfile::advanced_profile();
        switch_active_profile(&dir, None, &advanced, &mut options, &mut session).unwrap();
        let saved = read_saved_skirmish_session(&dir);
        assert_eq!(saved.tech_level, 4);
        assert!(saved.fog_of_war);

        let invalid = dir.join("bad-dir");
        std::fs::create_dir_all(profile_file::path(&invalid)).unwrap();
        let before = options.clone();
        let original = session;
        assert!(
            switch_active_profile(
                &invalid,
                None,
                &PlayProfile::default_profile(),
                &mut options,
                &mut session
            )
            .is_err()
        );
        assert_eq!(options, before);
        assert_eq!(session, original);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_active_preset_edit_keeps_the_selection_rules_and_original_baseline() {
        let dir = temp_dir("failed-active-edit");
        // The profile folder is writable, but the final settings file is not.
        std::fs::create_dir_all(profile_file::path(&dir)).unwrap();
        let mut session = SessionOptions::default();
        for preset in [
            PlayProfile::default_profile(),
            PlayProfile::advanced_profile(),
        ] {
            let mut options = RetailOptionsProfile::default();
            options.set_active_profile_id(&preset.id);
            let original = ProfileBaseline {
                vanilla_profile: Some(preset.id.clone()),
                ..Default::default()
            };
            save_baseline(&dir, &original).unwrap();
            let before = options.clone();
            let before_session = session;
            for change in [
                EditChange::VisibilityOnly,
                EditChange::SetSetting {
                    key: "AutoRepair",
                    value: SettingValue::Bool(true),
                },
                EditChange::SetSetting {
                    key: "FogOfWar",
                    value: SettingValue::Bool(true),
                },
            ] {
                let mut draft = preset.clone();
                if change == EditChange::VisibilityOnly {
                    let element = UiElement::Options(OptionsControlKey::ShiftQueue);
                    draft
                        .visible
                        .set_element_visible(element, !profile_menu_plan(&preset).shows(element));
                }
                let requested = draft.clone();
                assert!(
                    save_edited_profile(
                        &dir,
                        None,
                        &mut draft,
                        true,
                        change,
                        &mut options,
                        &mut session
                    )
                    .is_err()
                );
                assert_eq!(draft, requested);
                assert_eq!(options, before);
                assert_eq!(session, before_session);
                assert_eq!(load_baseline(&dir), original);
                assert_eq!(available_profiles(Some(&dir), None, &options).len(), 2);
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_value_edit_restores_existing_copy_and_inherited_values() {
        let dir = temp_dir("failed-custom-edit");
        let mut copy = PlayProfile::advanced_profile().duplicate_as("Mine", "mine".into());
        copy.set_setting("FogOfWar", SettingValue::Bool(true));
        let path = save_profile(&dir, &copy).unwrap();
        let saved = std::fs::read(&path).unwrap();
        let mut options = RetailOptionsProfile::default();
        let mut session = SessionOptions::default();
        switch_active_profile(&dir, None, &copy, &mut options, &mut session).unwrap();
        options.tick_box(C::MinimapBeacons, true);
        let before = options.clone();
        let original = load_baseline(&dir);
        let initial_session = session;
        let settings_path = profile_file::path(&dir);
        std::fs::remove_file(&settings_path).unwrap();
        std::fs::create_dir(&settings_path).unwrap();
        for change in [
            EditChange::SetSetting {
                key: "AutoRepair",
                value: SettingValue::Bool(true),
            },
            EditChange::UnsetSetting { key: "FogOfWar" },
            EditChange::UnsetSetting {
                key: "MinimapBeacons",
            },
        ] {
            let mut draft = copy.clone();
            assert!(
                save_edited_profile(
                    &dir,
                    None,
                    &mut draft,
                    true,
                    change,
                    &mut options,
                    &mut session
                )
                .is_err()
            );
            assert_eq!(draft, copy);
            assert_eq!(options, before);
            assert_eq!(session, initial_session);
            assert_eq!(std::fs::read(&path).unwrap(), saved);
            assert_eq!(load_baseline(&dir), original);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn personal_profile_value_edits_leave_unopened_skirmish_rules_intact() {
        let dir = temp_dir("personal-before-skirmish");
        let mut options = RetailOptionsProfile::default();
        let mut session = SessionOptions::default();
        let mut draft = PlayProfile::default_profile();
        std::fs::write(
            profile_file::path(&dir),
            b"[Skirmish]\nTechLevel=4\nFogOfWar=yes\n",
        )
        .unwrap();
        let outcome = save_edited_profile(
            &dir,
            None,
            &mut draft,
            true,
            EditChange::SetSetting {
                key: "MinimapBeacons",
                value: SettingValue::Bool(true),
            },
            &mut options,
            &mut session,
        )
        .unwrap();
        assert!(outcome.cloned && outcome.applied_live);
        assert!(options.box_ticked(C::MinimapBeacons));
        assert_eq!(options.active_profile_id(), draft.id);
        let saved = read_saved_skirmish_session(&dir);
        assert_eq!(saved.tech_level, 4);
        assert!(saved.fog_of_war);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn existing_named_selections_and_mod_memory_survive_the_two_menu_presets() {
        let dir = temp_dir("menu-profile-upgrade");
        let mut options = options_with_profiles();
        let mut session = SessionOptions::default();
        let advanced_name = crate::i18n::tr("VERA:ProfileNameAdvanced");
        let saved = PlayProfile::default_profile().duplicate_as(&advanced_name, "advanced".into());
        assert_ne!(localized_profile_name(&saved), advanced_name);
        save_profile(&dir, &saved).unwrap();
        for id in [
            "advanced",
            CLASSIC_YR_PROFILE_ID,
            SKIRMISH_SANDBOX_PROFILE_ID,
        ] {
            options.set_active_profile_id(id);
            let choices = profile_choices(Some(&dir), None, &options);
            assert_eq!(choices.iter().filter(|c| c.active).count(), 1);
            assert!(choices.iter().any(|c| c.active && c.id == id));
            assert_eq!(active_profile(Some(&dir), None, &options).id, id);
        }
        options.set_active_profile_id(DEFAULT_PROFILE_ID);
        switch_active_profile(
            &dir,
            None,
            &PlayProfile::advanced_profile(),
            &mut options,
            &mut session,
        )
        .unwrap();
        let shipped =
            PlayProfile::from_mod_json_bytes(br#"{"version":1,"name":"Mod"}"#, "Mod").unwrap();
        let ctx = ActiveModProfile::new("mod", Some(shipped));
        reconcile_startup_profile(&dir, Some(&ctx), &mut options).unwrap();
        assert_eq!(options.active_profile_id(), MOD_PROFILE_ID);
        assert!(!menu_plan(Some(&dir), Some(&ctx), &options).is_full());
        reconcile_startup_profile(&dir, None, &mut options).unwrap();
        assert_eq!(options.active_profile_id(), ADVANCED_PROFILE_ID);
        assert_eq!(menu_plan(Some(&dir), None, &options), MenuPlan::full());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn menu_plan_keeps_basic_clean_and_profiles_independent() {
        use crate::util::play_profiles::FeatureGroup;

        let dir = temp_dir("menu-plan-basic-advanced");
        let mut options = options_with_profiles();
        let mut skirmish = SessionOptions::default();

        // Basic keeps touch controls available on Android.
        let expected_clean = if cfg!(target_os = "android") {
            MenuPlan::simple().with_element(UiElement::Options(OptionsControlKey::ExtensionsPage))
        } else {
            MenuPlan::simple()
        };
        assert_eq!(menu_plan(Some(&dir), None, &options), expected_clean);

        // Toggling local preferences (portable or non-portable) NEVER auto-surfaces
        // extra Options pages or controls in Basic.
        options.tick_box(C::RightClickOrders, true);
        options.tick_box(C::ExperimentalMaster, true);
        options.tick_box(C::ShiftQueue, true);
        options.tick_box(C::ShowStringKeys, true);
        options.tick_box(C::SkipIntro, true);
        options.tick_box(C::VeraIcon, !RetailOptionsProfile::default().vera_icon());
        options.tick_box(C::MixEditionPlaylists, true);
        options.tick_box(C::HighRefreshRateInBattle, true);
        options.choose_font(crate::ui::main_menu_dialogs::options::ClientFont::Noto);
        options.show_hd_art(false);
        options.choose_ares(crate::util::ares_launch::AresSetting::On);
        options.choose_kratos(crate::util::kratos_launch::KratosSetting::On);
        options.choose_npatch(crate::util::npatch_launch::NpatchSetting::On);
        options.choose_phobos(crate::util::phobos_launch::PhobosSetting::On);
        assert_eq!(menu_plan(Some(&dir), None, &options), expected_clean);

        options.set_active_profile_id(ADVANCED_PROFILE_ID);
        assert_eq!(menu_plan(Some(&dir), None, &options), MenuPlan::full());
        assert_eq!(menu_plan(None, None, &options), MenuPlan::full());
        options.set_active_profile_id(DEFAULT_PROFILE_ID);
        assert_eq!(menu_plan(Some(&dir), None, &options), expected_clean);

        // The legacy Classic preset keeps its own rules as the reference.
        let mut classic_options = options_with_profiles();
        let classic = PlayProfile::classic_yr_preset();
        switch_active_profile(&dir, None, &classic, &mut classic_options, &mut skirmish).unwrap();
        assert_eq!(menu_plan(Some(&dir), None, &classic_options), expected_clean);
        assert!(
            visible_skirmish_controls(Some(&dir), None, &classic_options, &skirmish).is_empty(),
            "Classic YR should keep the compact menu"
        );
        // Manually toggling a rule away from Classic YR's reference surfaces that rule!
        skirmish.fog_of_war = true;
        assert_eq!(
            visible_skirmish_controls(Some(&dir), None, &classic_options, &skirmish),
            vec![SkirmishControlKey::FogOfWar]
        );
        skirmish.fog_of_war = false;

        // Editing menu visibility on a read-only active preset auto-forks it cleanly.
        let mut editing_classic = PlayProfile::classic_yr_preset();
        editing_classic.visible.set_element_visible(
            UiElement::Options(OptionsControlKey::EnhancementsPage),
            true,
        );
        let fork_outcome = save_edited_profile(
            &dir,
            None,
            &mut editing_classic,
            true,
            EditChange::VisibilityOnly,
            &mut classic_options,
            &mut skirmish,
        )
        .unwrap();
        assert!(fork_outcome.cloned);
        assert_eq!(classic_options.active_profile_id(), editing_classic.id);
        assert!(
            menu_plan(Some(&dir), None, &classic_options)
                .shows_option(OptionsControlKey::EnhancementsPage)
        );

        // Switching to Skirmish Sandbox exposes all Skirmish rules
        // while keeping Main Menu Options uncluttered.
        let sandbox = PlayProfile::skirmish_sandbox_preset();
        switch_active_profile(&dir, None, &sandbox, &mut classic_options, &mut skirmish).unwrap();
        let sandbox_plan = menu_plan(Some(&dir), None, &classic_options);
        assert_eq!(sandbox_plan.skirmish_rules(), SkirmishControlKey::ALL.to_vec());
        assert!(!sandbox_plan.shows_option(OptionsControlKey::EnhancementsPage));
        assert!(!sandbox_plan.shows_general_page());

        // Customizing Basic should never affect other profiles.
        let mut default_opts = options_with_profiles();
        let mut default_profile = load_profile(&dir, DEFAULT_PROFILE_ID);
        default_profile
            .visible
            .set_group_visible(FeatureGroup::Experimental, true);
        let outcome = save_edited_profile(
            &dir,
            None,
            &mut default_profile,
            true,
            EditChange::VisibilityOnly,
            &mut default_opts,
            &mut skirmish,
        )
        .unwrap();
        assert!(
            menu_plan(Some(&dir), None, &default_opts)
                .shows_option(OptionsControlKey::ExperimentalPage)
        );
        assert_eq!(menu_plan(Some(&dir), None, &classic_options), sandbox_plan);
        let mut selected = options_with_profiles();
        selected.set_active_profile_id(&editing_classic.id);
        assert_eq!(
            profile_menu_plan(&editing_classic),
            menu_plan(Some(&dir), None, &selected)
        );
        assert!(outcome.cloned);
        assert_eq!(default_profile.id, default_opts.active_profile_id());
        let basic = load_profile(&dir, DEFAULT_PROFILE_ID);
        assert!(basic.built_in_preset);
        switch_active_profile(&dir, None, &basic, &mut default_opts, &mut skirmish).unwrap();
        assert_eq!(menu_plan(Some(&dir), None, &default_opts), expected_clean);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_baseline_refuses_mutations_without_wiping_personal_settings_or_clobbering_file() {
        use crate::util::play_profiles::{baseline_file_path, profiles_dir};

        let dir = temp_dir("corrupt-baseline-guard");
        std::fs::create_dir_all(profiles_dir(&dir)).unwrap();
        let corrupt = b"{corrupt baseline json";
        std::fs::write(baseline_file_path(&dir), corrupt).unwrap();

        // Save a writable Default profile with AutoRepair=true so reset_default_profile
        // can be verified to keep it intact when _baseline.json is corrupt.
        let mut writable_default = PlayProfile {
            built_in_preset: false,
            ..PlayProfile::default_profile()
        };
        writable_default.set_setting("AutoRepair", SettingValue::Bool(true));
        save_profile(&dir, &writable_default).unwrap();

        let mut options = options_with_profiles();
        options.choose_color_vision(ColorVisionMode::Deuteranopia);
        options.choose_health_bars(HealthBarMode::Always);
        options.commit_settings(&dir).unwrap();
        let mut skirmish = SessionOptions::default();

        // Mod startup reconciliation refuses to capture mod overrides over a corrupt baseline.
        let mod_profile = PlayProfile::from_mod_json_bytes(
            br#"{"version":1,"name":"Mod A","settings":{"HealthBars":"Original"}}"#,
            "Mod A",
        )
        .unwrap();
        let ctx = ActiveModProfile::new("ModA", Some(mod_profile));
        let before_options = options.clone();
        assert_eq!(
            reconcile_startup_profile(&dir, Some(&ctx), &mut options)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(options, before_options);
        assert_eq!(std::fs::read(baseline_file_path(&dir)).unwrap(), corrupt);

        // Switching profiles fails without wiping personal ColorVisionMode or _baseline.json.
        let classic = PlayProfile::classic_yr_preset();
        assert_eq!(
            switch_active_profile(&dir, None, &classic, &mut options, &mut skirmish)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(options.color_vision(), ColorVisionMode::Deuteranopia);
        assert_eq!(options.health_bars(), HealthBarMode::Always);
        assert_eq!(std::fs::read(baseline_file_path(&dir)).unwrap(), corrupt);

        // Editing active profile fails before writing any cloned file or overwriting baseline.
        let mut draft = PlayProfile::default_profile();
        assert_eq!(
            save_edited_profile(
                &dir,
                None,
                &mut draft,
                true,
                EditChange::SetSetting {
                    key: "MinimapBeacons",
                    value: SettingValue::Bool(true),
                },
                &mut options,
                &mut skirmish,
            )
            .unwrap_err()
            .kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(available_profiles(Some(&dir), None, &options).len(), 2);
        assert_eq!(std::fs::read(baseline_file_path(&dir)).unwrap(), corrupt);

        // Background sync helpers also refuse to overwrite a corrupt baseline.
        let mut classic_opts = options.clone();
        classic_opts.set_active_profile_id(CLASSIC_YR_PROFILE_ID);
        let before_classic_opts = classic_opts.clone();
        let before_sk = skirmish;
        let mut edited_sk = skirmish;
        edited_sk.fog_of_war = true;
        assert_eq!(
            sync_skirmish_game_options_into_active_profile(
                &dir,
                None,
                &before_classic_opts,
                &before_sk,
                &mut classic_opts,
                &edited_sk,
            ),
            None
        );
        assert_eq!(classic_opts.active_profile_id(), CLASSIC_YR_PROFILE_ID);
        assert!(!sync_options_edits_into_active_profile_mut(
            &dir,
            None,
            &mut classic_opts,
        ));
        let mut external_after = classic_opts.clone();
        external_after.choose_health_bars(HealthBarMode::AlwaysExceptFull);
        assert!(!sync_external_options_edits_into_active_profile_mut(
            &dir,
            None,
            &classic_opts,
            &mut external_after,
        ));
        assert_eq!(std::fs::read(baseline_file_path(&dir)).unwrap(), corrupt);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reset_default_recovers_corrupt_baseline_and_rejects_symlinks() {
        use crate::util::play_profiles::{
            MAX_PROFILE_BYTES, baseline_corrupt_backup_path, profiles_dir,
        };

        // Case 1: Corrupt regular `_baseline.json` in vanilla -> backs up to
        // `_baseline.json.corrupt`, removes corrupt `_baseline.json`, resets
        // Default cleanly, and unbricks subsequent profile switches.
        let dir = temp_dir("reset-default-corrupt-recovery");
        std::fs::create_dir_all(profiles_dir(&dir)).unwrap();
        let corrupt = b"{corrupt baseline json";
        std::fs::write(baseline_file_path(&dir), corrupt).unwrap();

        let mut writable_default = PlayProfile {
            built_in_preset: false,
            ..PlayProfile::default_profile()
        };
        writable_default.set_setting("AutoRepair", SettingValue::Bool(true));
        save_profile(&dir, &writable_default).unwrap();

        let mut options = RetailOptionsProfile::default();
        options.choose_color_vision(ColorVisionMode::Deuteranopia);
        options.tick_box(C::AutoRepair, true);
        options.commit_settings(&dir).unwrap();
        let mut skirmish = SessionOptions {
            fog_of_war: true,
            ..SessionOptions::default()
        };

        assert!(reset_default_profile(&dir, None, &mut options, &mut skirmish).unwrap());
        assert_eq!(
            std::fs::read(baseline_corrupt_backup_path(&dir)).unwrap(),
            corrupt
        );
        assert!(!baseline_file_path(&dir).exists());
        assert_eq!(try_load_baseline(&dir).unwrap(), ProfileBaseline::default());
        assert!(!options.auto_repair());
        assert!(!skirmish.fog_of_war);
        assert_eq!(options.color_vision(), ColorVisionMode::Deuteranopia);
        assert_eq!(
            load_profile(&dir, DEFAULT_PROFILE_ID),
            PlayProfile::default_profile()
        );
        // Play Profiles is unbricked: switching to Classic YR now succeeds.
        let classic = PlayProfile::classic_yr_preset();
        switch_active_profile(&dir, None, &classic, &mut options, &mut skirmish).unwrap();
        assert_eq!(options.active_profile_id(), CLASSIC_YR_PROFILE_ID);

        // Case 1b: While a non-Default profile (`classic-yr`) is active:
        // - With a valid `_baseline.json`, `reset_default_profile` returns Ok(false)
        //   and leaves the active profile's valid baseline untouched.
        // - With a corrupt regular `_baseline.json`, `reset_default_profile` quarantines
        //   and clears it so a subsequent `switch_active_profile` to Default succeeds.
        let valid_classic_baseline = try_load_baseline(&dir).unwrap();
        assert!(!valid_classic_baseline.is_empty());
        save_profile(&dir, &writable_default).unwrap();
        assert!(!reset_default_profile(&dir, None, &mut options, &mut skirmish).unwrap());
        assert_eq!(try_load_baseline(&dir).unwrap(), valid_classic_baseline);
        assert_eq!(options.active_profile_id(), CLASSIC_YR_PROFILE_ID);

        let corrupt_non_default = b"{corrupt while classic-yr active";
        std::fs::write(baseline_file_path(&dir), corrupt_non_default).unwrap();
        save_profile(&dir, &writable_default).unwrap();
        assert_eq!(
            switch_active_profile(
                &dir,
                None,
                &PlayProfile::default_profile(),
                &mut options,
                &mut skirmish,
            )
            .unwrap_err()
            .kind(),
            io::ErrorKind::InvalidData
        );
        assert!(!reset_default_profile(&dir, None, &mut options, &mut skirmish).unwrap());
        assert_eq!(
            std::fs::read(baseline_corrupt_backup_path(&dir)).unwrap(),
            corrupt_non_default
        );
        assert!(!baseline_file_path(&dir).exists());
        assert_eq!(
            load_profile(&dir, DEFAULT_PROFILE_ID),
            PlayProfile::default_profile()
        );
        assert_eq!(options.active_profile_id(), CLASSIC_YR_PROFILE_ID);
        switch_active_profile(
            &dir,
            None,
            &PlayProfile::default_profile(),
            &mut options,
            &mut skirmish,
        )
        .unwrap();
        assert_eq!(options.active_profile_id(), DEFAULT_PROFILE_ID);

        // Case 2: Oversized regular `_baseline.json` also recovers cleanly in a mod context.
        let mod_dir = temp_dir("reset-default-oversized-mod-recovery");
        std::fs::create_dir_all(profiles_dir(&mod_dir)).unwrap();
        let oversized = vec![b'x'; MAX_PROFILE_BYTES + 128];
        std::fs::write(baseline_file_path(&mod_dir), &oversized).unwrap();
        let mut mod_opts = RetailOptionsProfile::default();
        let mut mod_sk = SessionOptions::default();
        let mod_ctx = ActiveModProfile::new("RecoveryMod", None);
        assert!(reset_default_profile(&mod_dir, Some(&mod_ctx), &mut mod_opts, &mut mod_sk).unwrap());
        assert_eq!(
            std::fs::read(baseline_corrupt_backup_path(&mod_dir)).unwrap(),
            oversized
        );
        let recovered = try_load_baseline(&mod_dir).unwrap();
        assert_eq!(recovered.last_mod.as_deref(), Some("recoverymod"));
        assert_eq!(
            recovered.mod_profiles.get("recoverymod").map(String::as_str),
            Some(DEFAULT_PROFILE_ID)
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;

            // Case 3: Corrupt regular `_baseline.json` with a symlinked `_baseline.json.corrupt`
            // recovers `_baseline.json` WITHOUT touching or overwriting the backup symlink target.
            let backup_link_dir = temp_dir("reset-default-corrupt-backup-symlink");
            std::fs::create_dir_all(profiles_dir(&backup_link_dir)).unwrap();
            std::fs::write(baseline_file_path(&backup_link_dir), corrupt).unwrap();
            let outside_backup = backup_link_dir.join("outside-backup.txt");
            std::fs::write(&outside_backup, b"DO_NOT_OVERWRITE").unwrap();
            symlink(&outside_backup, baseline_corrupt_backup_path(&backup_link_dir)).unwrap();

            let mut bl_opts = RetailOptionsProfile::default();
            let mut bl_sk = SessionOptions::default();
            assert!(
                reset_default_profile(&backup_link_dir, None, &mut bl_opts, &mut bl_sk).unwrap()
            );
            assert!(!baseline_file_path(&backup_link_dir).exists());
            assert_eq!(std::fs::read(&outside_backup).unwrap(), b"DO_NOT_OVERWRITE");
            let _ = std::fs::remove_dir_all(&backup_link_dir);

            // Case 4: Symlinked `_baseline.json` (pointing to corrupt external JSON) MUST still
            // be rejected with InvalidData without touching the symlink target or Default profile.
            let link_dir = temp_dir("reset-default-symlink-baseline-reject");
            std::fs::create_dir_all(profiles_dir(&link_dir)).unwrap();
            save_profile(&link_dir, &writable_default).unwrap();
            let outside_corrupt = link_dir.join("outside-corrupt.json");
            std::fs::write(&outside_corrupt, corrupt).unwrap();
            symlink(&outside_corrupt, baseline_file_path(&link_dir)).unwrap();

            let mut link_opts = RetailOptionsProfile::default();
            link_opts.tick_box(C::AutoRepair, true);
            let mut link_sk = SessionOptions::default();
            let before_link_opts = link_opts.clone();
            assert_eq!(
                reset_default_profile(&link_dir, None, &mut link_opts, &mut link_sk)
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::InvalidData
            );
            assert_eq!(link_opts, before_link_opts);
            assert_eq!(std::fs::read(&outside_corrupt).unwrap(), corrupt);
            assert!(!baseline_corrupt_backup_path(&link_dir).exists());
            assert_eq!(
                load_exact_profile(&link_dir, DEFAULT_PROFILE_ID)
                    .unwrap()
                    .settings
                    .get("AutoRepair"),
                Some(&SettingValue::Bool(true))
            );
            // Same symlink rejection holds when a non-Default profile is active.
            link_opts.set_active_profile_id(CLASSIC_YR_PROFILE_ID);
            assert_eq!(
                reset_default_profile(&link_dir, None, &mut link_opts, &mut link_sk)
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::InvalidData
            );
            assert_eq!(std::fs::read(&outside_corrupt).unwrap(), corrupt);
            assert!(!baseline_corrupt_backup_path(&link_dir).exists());
            assert_eq!(
                load_exact_profile(&link_dir, DEFAULT_PROFILE_ID)
                    .unwrap()
                    .settings
                    .get("AutoRepair"),
                Some(&SettingValue::Bool(true))
            );
            let _ = std::fs::remove_dir_all(&link_dir);

            // Case 5: Symlinked `PlayProfiles/` directory holding a regular corrupt `_baseline.json`
            // MUST still be rejected with InvalidData without touching outside files.
            let dir_link_root = temp_dir("reset-default-symlink-dir-reject");
            let outside_profiles = dir_link_root.join("outside-profiles");
            std::fs::create_dir_all(&outside_profiles).unwrap();
            std::fs::write(outside_profiles.join("_baseline.json"), corrupt).unwrap();
            symlink(&outside_profiles, profiles_dir(&dir_link_root)).unwrap();

            let mut dir_link_opts = RetailOptionsProfile::default();
            let mut dir_link_sk = SessionOptions::default();
            assert_eq!(
                reset_default_profile(&dir_link_root, None, &mut dir_link_opts, &mut dir_link_sk)
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::InvalidData
            );
            assert_eq!(
                std::fs::read(outside_profiles.join("_baseline.json")).unwrap(),
                corrupt
            );
            assert!(!outside_profiles.join("_baseline.json.corrupt").exists());
            let _ = std::fs::remove_dir_all(&dir_link_root);
        }

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&mod_dir);
    }

    #[test]
    fn reset_default_and_skirmish_sync_preserve_state_on_commit_failure() {
        use crate::util::play_profiles::{FILE_EXTENSION, profile_file_path, profiles_dir};

        let dir = temp_dir("reset-and-sync-rollback");
        let mut options = RetailOptionsProfile::default();
        let mut skirmish = SessionOptions::default();

        // Populate writable Default with AutoRepair=true and a non-empty baseline.
        let mut writable_default = PlayProfile {
            built_in_preset: false,
            ..PlayProfile::default_profile()
        };
        writable_default.set_setting("AutoRepair", SettingValue::Bool(true));
        save_profile(&dir, &writable_default).unwrap();
        let original_baseline = ProfileBaseline {
            vanilla_profile: Some(DEFAULT_PROFILE_ID.into()),
            ..Default::default()
        };
        save_baseline(&dir, &original_baseline).unwrap();
        options.tick_box(C::AutoRepair, true);
        skirmish.fog_of_war = true;

        // Make VERA.INI unwritable (a directory): reset_default_profile must fail
        // WITHOUT wiping default.veraprofile.json, baseline, or live in-memory state!
        std::fs::create_dir_all(profile_file::path(&dir)).unwrap();
        let before_options = options.clone();
        let before_skirmish = skirmish;
        assert!(reset_default_profile(&dir, None, &mut options, &mut skirmish).is_err());
        assert_eq!(options, before_options);
        assert_eq!(skirmish, before_skirmish);
        assert_eq!(load_baseline(&dir), original_baseline);
        assert_eq!(
            load_exact_profile(&dir, DEFAULT_PROFILE_ID)
                .unwrap()
                .settings
                .get("AutoRepair"),
            Some(&SettingValue::Bool(true))
        );

        // sync_skirmish_game_options_into_active_profile must persist the profile
        // BEFORE recording applied_keys in _baseline.json.
        let sync_dir = temp_dir("sync-skirmish-save-order");
        std::fs::create_dir_all(profiles_dir(&sync_dir)).unwrap();
        let mut custom =
            PlayProfile::default_profile().duplicate_as("My Custom", "my-custom".into());
        custom.set_setting("AutoRepair", SettingValue::Bool(true));
        // Store at a non-canonical name and block the canonical path with a directory
        // so loading succeeds while save_profile fails deterministically.
        std::fs::write(
            profiles_dir(&sync_dir).join(format!("My Custom{FILE_EXTENSION}")),
            custom.to_json_pretty().unwrap().as_bytes(),
        )
        .unwrap();
        std::fs::create_dir(profile_file_path(&sync_dir, "my-custom")).unwrap();
        let init_baseline = ProfileBaseline {
            applied_keys: ["AutoRepair".to_owned()].into_iter().collect(),
            ..Default::default()
        };
        save_baseline(&sync_dir, &init_baseline).unwrap();

        let mut custom_opts = options_with_profiles();
        custom_opts.set_active_profile_id("my-custom");
        let before_opts = custom_opts.clone();
        let before_sk = SessionOptions::default();
        let mut after_sk = before_sk;
        after_sk.fog_of_war = true;
        assert_eq!(
            sync_skirmish_game_options_into_active_profile(
                &sync_dir,
                None,
                &before_opts,
                &before_sk,
                &mut custom_opts,
                &after_sk,
            ),
            None
        );
        // Because save_profile failed, _baseline.json must NOT record unpersisted FogOfWar!
        assert_eq!(load_baseline(&sync_dir), init_baseline);

        // When default.veraprofile.json itself cannot be written (e.g. symlink),
        // reset_default_profile rolls back VERA.INI and _baseline.json and preserves
        // the original save_profile error.
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link_dir = temp_dir("reset-default-symlink-rollback");
            std::fs::create_dir_all(profiles_dir(&link_dir)).unwrap();
            let mut link_opts = RetailOptionsProfile::default();
            link_opts.tick_box(C::AutoRepair, true);
            let mut link_sk = SessionOptions {
                fog_of_war: true,
                ..SessionOptions::default()
            };
            commit_options_and_skirmish(&link_dir, &link_opts, &link_sk).unwrap();
            let pre_ini = std::fs::read(profile_file::path(&link_dir)).unwrap();
            let pre_baseline = ProfileBaseline {
                vanilla_profile: Some(DEFAULT_PROFILE_ID.into()),
                ..Default::default()
            };
            save_baseline(&link_dir, &pre_baseline).unwrap();
            let outside = link_dir.join("outside.json");
            std::fs::write(&outside, b"KEEP").unwrap();
            symlink(&outside, profile_file_path(&link_dir, DEFAULT_PROFILE_ID)).unwrap();

            let before_opts = link_opts.clone();
            let before_sk = link_sk;
            assert_eq!(
                reset_default_profile(&link_dir, None, &mut link_opts, &mut link_sk)
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::InvalidData
            );
            assert_eq!(link_opts, before_opts);
            assert_eq!(link_sk, before_sk);
            assert_eq!(load_baseline(&link_dir), pre_baseline);
            assert_eq!(std::fs::read(&outside).unwrap(), b"KEEP");
            assert_eq!(std::fs::read(profile_file::path(&link_dir)).unwrap(), pre_ini);
            let _ = std::fs::remove_dir_all(&link_dir);
        }

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&sync_dir);
    }

    #[test]
    fn short_game_survives_round_trip_across_no_bases_profile_switches_and_mod_reconcile() {
        let dir = temp_dir("short-game-round-trip");
        let mut options = RetailOptionsProfile::default();
        let mut skirmish = SessionOptions::default();

        // Case 1: ShortGame=yes -> No Bases A (Bases=false) -> No Bases B (Bases=false) -> Default.
        std::fs::write(
            profile_file::path(&dir),
            b"[Skirmish]\nShortGame=yes\nBases=yes\n",
        )
        .unwrap();
        let mut no_bases_a =
            PlayProfile::default_profile().duplicate_as("No Bases A", "no-bases-a".into());
        no_bases_a.set_setting("Bases", SettingValue::Bool(false));
        save_profile(&dir, &no_bases_a).unwrap();

        let mut no_bases_b =
            PlayProfile::default_profile().duplicate_as("No Bases B", "no-bases-b".into());
        no_bases_b.set_setting("Bases", SettingValue::Bool(false));
        no_bases_b.set_setting("FogOfWar", SettingValue::Bool(true));
        save_profile(&dir, &no_bases_b).unwrap();

        switch_active_profile(&dir, None, &no_bases_a, &mut options, &mut skirmish).unwrap();
        assert!(!skirmish.bases);
        assert_eq!(read_ini_short_game(&dir), Some(false));
        assert_eq!(load_baseline(&dir).saved_short_game, Some(true));

        // Chaining to another Bases=false profile keeps the original saved_short_game=Some(true).
        switch_active_profile(&dir, None, &no_bases_b, &mut options, &mut skirmish).unwrap();
        assert!(!skirmish.bases);
        assert_eq!(read_ini_short_game(&dir), Some(false));
        assert_eq!(load_baseline(&dir).saved_short_game, Some(true));

        // Returning to Default (Bases=true) restores ShortGame=yes and clears saved_short_game.
        let default = load_profile(&dir, DEFAULT_PROFILE_ID);
        switch_active_profile(&dir, None, &default, &mut options, &mut skirmish).unwrap();
        assert!(skirmish.bases);
        assert_eq!(read_ini_short_game(&dir), Some(true));
        assert_eq!(load_baseline(&dir).saved_short_game, None);

        // Case 2: Prior ShortGame=no stays ShortGame=no across a Bases=false round-trip.
        std::fs::write(
            profile_file::path(&dir),
            b"[Skirmish]\nShortGame=no\nBases=yes\n",
        )
        .unwrap();
        switch_active_profile(&dir, None, &no_bases_a, &mut options, &mut skirmish).unwrap();
        assert_eq!(read_ini_short_game(&dir), Some(false));
        assert_eq!(load_baseline(&dir).saved_short_game, Some(false));
        switch_active_profile(&dir, None, &default, &mut options, &mut skirmish).unwrap();
        assert!(skirmish.bases);
        assert_eq!(read_ini_short_game(&dir), Some(false));
        assert_eq!(load_baseline(&dir).saved_short_game, None);

        // Case 3: Startup mod reconciliation with Bases=false snapshots and restores ShortGame=yes.
        std::fs::write(
            profile_file::path(&dir),
            b"[Skirmish]\nShortGame=yes\nBases=yes\n",
        )
        .unwrap();
        let mod_no_bases = PlayProfile::from_mod_json_bytes(
            br#"{"version":1,"name":"No Base Mod","settings":{"Bases":false}}"#,
            "No Base Mod",
        )
        .unwrap();
        let ctx = ActiveModProfile::new("NoBaseMod", Some(mod_no_bases));
        let enter_patch = reconcile_startup_profile(&dir, Some(&ctx), &mut options)
            .unwrap()
            .expect("Bases=false patch expected");
        assert_eq!(enter_patch.bases, Some(false));
        assert_eq!(enter_patch.short_game_override(), Some(false));
        assert_eq!(read_ini_short_game(&dir), Some(false));
        assert_eq!(load_baseline(&dir).saved_short_game, Some(true));

        let leave_patch = reconcile_startup_profile(&dir, None, &mut options)
            .unwrap()
            .expect("Bases=true restore patch expected");
        assert_eq!(leave_patch.bases, Some(true));
        assert_eq!(leave_patch.short_game_override(), Some(true));
        assert_eq!(read_ini_short_game(&dir), Some(true));
        assert_eq!(load_baseline(&dir).saved_short_game, None);

        // Case 4: Stale `saved_short_game=Some(true)` left in `_baseline.json` must be
        // replaced with the player's current disk value (`ShortGame=no`) on a fresh
        // `Bases=true -> false` transition rather than reverting to the stale `true`.
        std::fs::write(
            profile_file::path(&dir),
            b"[Skirmish]\nShortGame=no\nBases=yes\n",
        )
        .unwrap();
        let stale_baseline = ProfileBaseline {
            saved_short_game: Some(true),
            ..Default::default()
        };
        save_baseline(&dir, &stale_baseline).unwrap();
        skirmish.bases = true;
        switch_active_profile(&dir, None, &no_bases_a, &mut options, &mut skirmish).unwrap();
        assert!(!skirmish.bases);
        assert_eq!(load_baseline(&dir).saved_short_game, Some(false));
        switch_active_profile(&dir, None, &default, &mut options, &mut skirmish).unwrap();
        assert!(skirmish.bases);
        assert_eq!(read_ini_short_game(&dir), Some(false));
        assert_eq!(load_baseline(&dir).saved_short_game, None);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn delete_active_profile_prevalidates_before_switching_to_default() {
        use crate::util::play_profiles::{FILE_EXTENSION, profile_file_path, profiles_dir};

        // Case 1: Ambiguous colliding non-canonical files (`foo bar` and `foo_bar`)
        // with no canonical file must return Ok((false, false)) without switching
        // live state, VERA.INI, or `_baseline.json` to Default.
        let dir = temp_dir("delete-prevalidate-ambiguous");
        std::fs::create_dir_all(profiles_dir(&dir)).unwrap();
        let mut colliding =
            PlayProfile::default_profile().duplicate_as("Foo Bar", "foo-bar".into());
        colliding.set_setting("AutoRepair", SettingValue::Bool(true));
        let json = colliding.to_json_pretty().unwrap();
        let p_space = profiles_dir(&dir).join(format!("foo bar{FILE_EXTENSION}"));
        let p_under = profiles_dir(&dir).join(format!("foo_bar{FILE_EXTENSION}"));
        std::fs::write(&p_space, json.as_bytes()).unwrap();
        std::fs::write(&p_under, json.as_bytes()).unwrap();

        let mut options = RetailOptionsProfile::default();
        let mut skirmish = SessionOptions::default();
        switch_active_profile(&dir, None, &colliding, &mut options, &mut skirmish).unwrap();
        assert_eq!(options.active_profile_id(), "foo-bar");
        assert!(options.auto_repair());
        let ini_before = std::fs::read(profile_file::path(&dir)).unwrap();
        let baseline_before = load_baseline(&dir);
        let options_before = options.clone();
        let skirmish_before = skirmish;

        assert_eq!(
            delete_profile_and_switch_if_active(&dir, None, &colliding, &mut options, &mut skirmish)
                .unwrap(),
            (false, false)
        );
        assert_eq!(options, options_before);
        assert_eq!(skirmish, skirmish_before);
        assert_eq!(load_baseline(&dir), baseline_before);
        assert_eq!(std::fs::read(profile_file::path(&dir)).unwrap(), ini_before);
        assert!(p_space.exists() && p_under.exists());

        // Case 2 (Unix): Symlinked active profile file returns Err(InvalidData)
        // without switching to Default or modifying VERA.INI / _baseline.json.
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link_dir = temp_dir("delete-prevalidate-symlink");
            std::fs::create_dir_all(profiles_dir(&link_dir)).unwrap();
            let mut linked =
                PlayProfile::default_profile().duplicate_as("Linked", "linked".into());
            linked.set_setting("AutoRepair", SettingValue::Bool(true));
            save_profile(&link_dir, &linked).unwrap();
            let mut link_opts = RetailOptionsProfile::default();
            let mut link_sk = SessionOptions::default();
            switch_active_profile(&link_dir, None, &linked, &mut link_opts, &mut link_sk).unwrap();
            let outside = link_dir.join("outside.json");
            std::fs::write(&outside, linked.to_json_pretty().unwrap().as_bytes()).unwrap();
            let canonical = profile_file_path(&link_dir, "linked");
            std::fs::remove_file(&canonical).unwrap();
            symlink(&outside, &canonical).unwrap();

            let ini_before = std::fs::read(profile_file::path(&link_dir)).unwrap();
            let baseline_before = load_baseline(&link_dir);
            let opts_before = link_opts.clone();
            let sk_before = link_sk;

            assert_eq!(
                delete_profile_and_switch_if_active(
                    &link_dir,
                    None,
                    &linked,
                    &mut link_opts,
                    &mut link_sk,
                )
                .unwrap_err()
                .kind(),
                io::ErrorKind::InvalidData
            );
            assert_eq!(link_opts, opts_before);
            assert_eq!(link_sk, sk_before);
            assert_eq!(load_baseline(&link_dir), baseline_before);
            assert_eq!(
                std::fs::read(profile_file::path(&link_dir)).unwrap(),
                ini_before
            );
            assert!(canonical.symlink_metadata().is_ok());
            assert!(outside.exists());
            let _ = std::fs::remove_dir_all(&link_dir);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn background_sync_rolls_back_profile_when_save_baseline_fails() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let dir = temp_dir("background-sync-baseline-rollback");
        let baseline_calls = AtomicUsize::new(0);
        let fail_baseline = |_: &Path, _: &ProfileBaseline| -> io::Result<()> {
            baseline_calls.fetch_add(1, Ordering::SeqCst);
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "injected baseline error",
            ))
        };

        // 1. Skirmish sync preset fork rolls back newly created file and keeps preset active.
        let mut options = RetailOptionsProfile::default();
        let mut skirmish = SessionOptions::default();
        let classic = PlayProfile::classic_yr_preset();
        switch_active_profile(&dir, None, &classic, &mut options, &mut skirmish).unwrap();
        let before_opts = options.clone();
        let before_sk = skirmish;
        skirmish.fog_of_war = true;
        assert_eq!(
            sync_skirmish_game_options_into_active_profile_with(
                &dir,
                None,
                &before_opts,
                &before_sk,
                &mut options,
                &skirmish,
                &fail_baseline,
            ),
            None
        );
        assert_eq!(baseline_calls.load(Ordering::SeqCst), 1);
        assert_eq!(options.active_profile_id(), CLASSIC_YR_PROFILE_ID);
        assert_eq!(available_profiles(Some(&dir), None, &options).len(), 3);

        // 2. Options sync preset fork rolls back newly created file and returns false
        //    when updating `_baseline.json` (e.g. mod context / fingerprint) fails.
        let shipped = PlayProfile::from_mod_json_bytes(
            br#"{"version":1,"settings":{"HealthBars":"Original"}}"#,
            "TestMod",
        )
        .unwrap();
        let mod_ctx = ActiveModProfile::new("TestMod", Some(shipped.clone()));
        switch_active_profile(&dir, Some(&mod_ctx), &shipped, &mut options, &mut skirmish)
            .unwrap();
        options.choose_health_bars(HealthBarMode::Always);
        assert!(!sync_options_edits_into_active_profile_mut_with(
            &dir,
            Some(&mod_ctx),
            &mut options,
            &fail_baseline,
        ));
        assert_eq!(baseline_calls.load(Ordering::SeqCst), 2);
        assert_eq!(options.active_profile_id(), MOD_PROFILE_ID);
        assert_eq!(available_profiles(Some(&dir), Some(&mod_ctx), &options).len(), 3);

        // 3. Skirmish sync on writable custom profile rolls back profile edits on baseline error.
        let mut custom = PlayProfile::default_profile().duplicate_as("Custom", "custom".into());
        custom.set_setting("AutoRepair", SettingValue::Bool(true));
        save_profile(&dir, &custom).unwrap();
        switch_active_profile(&dir, None, &custom, &mut options, &mut skirmish).unwrap();
        let before_custom_opts = options.clone();
        let before_custom_sk = skirmish;
        let mut edited_custom_sk = skirmish;
        edited_custom_sk.fog_of_war = !skirmish.fog_of_war;
        assert_eq!(
            sync_skirmish_game_options_into_active_profile_with(
                &dir,
                None,
                &before_custom_opts,
                &before_custom_sk,
                &mut options,
                &edited_custom_sk,
                &fail_baseline,
            ),
            None
        );
        assert_eq!(baseline_calls.load(Ordering::SeqCst), 3);
        let reloaded = load_exact_profile(&dir, "custom").unwrap();
        assert_eq!(reloaded.settings, custom.settings);
        assert!(!reloaded.settings.contains_key("FogOfWar"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn per_factory_queues_surfaces_experimental_page_in_basic_only_when_active() {
        let dir = temp_dir("per-factory-queues-visibility");
        let mut options = options_with_profiles();
        let skirmish = SessionOptions::default();

        // Off by default -> ExperimentalPage hidden in Basic.
        assert!(
            !menu_plan(Some(&dir), None, &options)
                .shows_option(OptionsControlKey::ExperimentalPage)
        );
        assert!(
            !skirmish_menu_plan(Some(&dir), None, &options, &skirmish)
                .shows_option(OptionsControlKey::ExperimentalPage)
        );

        // ExperimentalMaster alone does NOT activate PerFactoryQueues.
        options.tick_box(C::ExperimentalMaster, true);
        assert!(
            !menu_plan(Some(&dir), None, &options)
                .shows_option(OptionsControlKey::ExperimentalPage)
        );

        // PerFactoryQueues alone (without ExperimentalMaster) is inactive too.
        options.tick_box(C::ExperimentalMaster, false);
        options.tick_box(C::PerFactoryQueues, true);
        assert!(
            !menu_plan(Some(&dir), None, &options)
                .shows_option(OptionsControlKey::ExperimentalPage)
        );

        // Both ExperimentalMaster=true and PerFactoryQueues=true: active gameplay rule
        // must surface ExperimentalPage in Basic so it is never silently hidden.
        options.tick_box(C::ExperimentalMaster, true);
        assert!(options.effective_per_factory_queues());
        assert!(
            menu_plan(Some(&dir), None, &options)
                .shows_option(OptionsControlKey::ExperimentalPage)
        );
        let sk_plan = skirmish_menu_plan(Some(&dir), None, &options, &skirmish);
        assert!(sk_plan.shows_option(OptionsControlKey::ExperimentalPage));
        assert!(sk_plan.skirmish_rules().is_empty());

        // A profile explicitly enabling ExperimentalMaster + PerFactoryQueues treats
        // that active state as its reference without forcing ExperimentalPage open.
        let mut explicit =
            PlayProfile::default_profile().duplicate_as("Per Factory", "per-factory".into());
        explicit.set_setting("ExperimentalMaster", SettingValue::Bool(true));
        explicit.set_setting("PerFactoryQueues", SettingValue::Bool(true));
        save_profile(&dir, &explicit).unwrap();
        options.set_active_profile_id("per-factory");
        assert!(
            !menu_plan(Some(&dir), None, &options)
                .shows_option(OptionsControlKey::ExperimentalPage)
        );

        // Diverging live PerFactoryQueues away from the profile's reference surfaces it.
        options.tick_box(C::PerFactoryQueues, false);
        assert!(
            menu_plan(Some(&dir), None, &options)
                .shows_option(OptionsControlKey::ExperimentalPage)
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn eva_notification_compensation_profile_reads_and_writes_clamped_int() {
        let mut options = RetailOptionsProfile::default();
        let mut skirmish = SessionOptions::default();

        assert_eq!(
            read_live_setting("EvaNotificationCompensation", &options, &skirmish),
            Some(SettingValue::Int(0))
        );

        write_live_setting(
            "EvaNotificationCompensation",
            &SettingValue::Int(3),
            &mut options,
            &mut skirmish,
        );
        assert_eq!(options.eva_notification_compensation(), 3);
        assert_eq!(
            read_live_setting("EvaNotificationCompensation", &options, &skirmish),
            Some(SettingValue::Int(3))
        );

        write_live_setting(
            "EvaNotificationCompensation",
            &SettingValue::Int(99),
            &mut options,
            &mut skirmish,
        );
        assert_eq!(options.eva_notification_compensation(), 3);
    }

    #[test]
    fn crate_and_tiberium_settings_are_portable_play_profile_steps() {
        let mut options = RetailOptionsProfile::default();
        let mut skirmish = SessionOptions::default();

        for (key, default) in [
            ("CrateMaximum", 0),
            ("CrateMinimum", 0),
            ("CrateRegen", 0),
            ("TiberiumValuePercent", 100),
            ("TiberiumGrowthPercent", 100),
        ] {
            assert_eq!(
                read_live_setting(key, &options, &skirmish),
                Some(SettingValue::Int(default)),
                "{key}"
            );
        }

        for (key, value, expected) in [
            ("CrateMaximum", 40, 32),
            ("CrateMinimum", 5, 4),
            ("CrateRegen", 7, 5),
            ("TiberiumValuePercent", 180, 200),
            ("TiberiumGrowthPercent", 0, 0),
        ] {
            write_live_setting(key, &SettingValue::Int(value), &mut options, &mut skirmish);
            assert_eq!(
                read_live_setting(key, &options, &skirmish),
                Some(SettingValue::Int(expected)),
                "{key}"
            );
        }
        assert_eq!(options.crate_maximum(), 32);
        assert_eq!(options.crate_minimum(), 4);
        assert_eq!(options.crate_regen_minutes(), 5);
        assert_eq!(options.tiberium_value_percent(), 200);
        assert_eq!(options.tiberium_growth_percent(), 0);

        write_live_setting(
            "CrateMaximum",
            &SettingValue::Int(999),
            &mut options,
            &mut skirmish,
        );
        assert_eq!(options.crate_maximum(), 255);
    }
}
