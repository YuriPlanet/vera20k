//! Persistence bridge between portable [`PlayProfile`] files and VERA20k's
//! live settings (`RetailOptionsProfile`, Skirmish `[Skirmish]` session options,
//! and `ProcessAssets` personal rules).
//!
//! Profiles are **sparse overlays**: activating a profile only changes the
//! keys explicitly present in that profile (plus its `superweapon_limits` when
//! specified), reverting keys that an outgoing profile had explicitly
//! overridden. Unrelated personal preferences (accessibility, controls, HUD,
//! visuals) and machine-local settings (`VERA.INI` paths, hardware picks,
//! credentials, language, mods, hotkeys) stay untouched.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::persistence::profile_file;
use crate::app::process_assets::ProcessAssets;
use crate::rules::house_colors::clamped_strength;
use crate::rules::personal_rules::admitted_superweapon_limit;
use crate::sim::game_options::admitted_upgrade_crate_limit;
use crate::skirmish_launch::SessionOptions;
use crate::ui::main_menu_dialogs::options::{
    ColorVisionMode, HealthBarMode, LauncherCheckboxId as C, LeftSupportPowerLayout,
    LeftSupportPowerScale, SidebarColumns, SidebarSize,
};
use crate::util::ini_writer::set_ini_values;
use crate::util::play_profiles::{
    CLASSIC_YR_PROFILE_ID, DEFAULT_PROFILE_ID, PlayProfile, SETTING_SPECS,
    SKIRMISH_SANDBOX_PROFILE_ID, SettingSpec, SettingValue, SkirmishControlKey, delete_profile,
    is_built_in_preset_id, is_modified_from_default, list_profiles, load_exact_profile,
    load_profile, profile_exists_on_disk, save_profile, setting_spec, unique_copy_name,
    unique_custom_id,
};

const SKIRMISH_SECTION: &str = "Skirmish";

/// Result of saving edits from the Customize view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditSaveOutcome {
    /// True when editing a read-only built-in preset cloned it into a new custom copy.
    pub cloned: bool,
    /// True when the saved changes were also applied to the active live configuration.
    pub applied_live: bool,
}

/// Load the currently active [`PlayProfile`] (falling back to `Default`).
pub fn active_profile(
    settings_dir: Option<&Path>,
    options: &RetailOptionsProfile,
) -> PlayProfile {
    match settings_dir {
        Some(dir) => load_profile(dir, options.active_profile_id()),
        None => built_in_or_default(options.active_profile_id()),
    }
}

fn built_in_or_default(id: &str) -> PlayProfile {
    if id.eq_ignore_ascii_case(CLASSIC_YR_PROFILE_ID) {
        PlayProfile::classic_yr_preset()
    } else if id.eq_ignore_ascii_case(SKIRMISH_SANDBOX_PROFILE_ID) {
        PlayProfile::skirmish_sandbox_preset()
    } else {
        PlayProfile::default_profile()
    }
}

/// Effective active profile id after resolving missing/deleted custom ids to `"default"`.
pub fn resolved_active_profile_id(
    settings_dir: Option<&Path>,
    options: &RetailOptionsProfile,
) -> String {
    active_profile(settings_dir, options).id
}

/// List all available profiles cleanly from disk (or built-ins if no settings dir).
pub fn list_profiles_with_live(
    settings_dir: Option<&Path>,
    _options: &RetailOptionsProfile,
    _skirmish: &SessionOptions,
) -> Vec<PlayProfile> {
    match settings_dir {
        Some(dir) => list_profiles(dir),
        None => vec![
            PlayProfile::default_profile(),
            PlayProfile::classic_yr_preset(),
            PlayProfile::skirmish_sandbox_preset(),
        ],
    }
}

/// Ordered Skirmish Game Options controls visible under the active Play Profile.
///
/// Safety safeguard ("hidden never means silently active"): any Skirmish Game
/// Options rule whose current live value differs from its stock default (or any
/// active per-superweapon limit override) is automatically surfaced so a player
/// never plays under a hidden rule with no control to inspect or turn it off.
pub fn visible_skirmish_controls(
    settings_dir: Option<&Path>,
    options: &RetailOptionsProfile,
    skirmish: &SessionOptions,
) -> Vec<SkirmishControlKey> {
    let mut visible = active_profile(settings_dir, options)
        .visible
        .effective_skirmish_game_options();
    for spec in SETTING_SPECS {
        let Some(control) = spec.skirmish_control else {
            continue;
        };
        if visible.contains(&control) {
            continue;
        }
        let non_default = read_live_setting(spec.key, options, skirmish)
            .is_some_and(|live| is_modified_from_default(spec, &live));
        let has_sw_overrides = control == SkirmishControlKey::SuperweaponLimit
            && !options.superweapon_limits().is_empty();
        if non_default || has_sw_overrides {
            visible.push(control);
        }
    }
    visible
}

/// Read the value shown for `spec` on `profile` in the Customize → Settings view:
/// explicit profile setting if present, otherwise the live value when editing the
/// currently active profile, otherwise the stock default.
pub fn displayed_setting_value(
    profile: &PlayProfile,
    is_active: bool,
    spec: &SettingSpec,
    options: &RetailOptionsProfile,
    skirmish: &SessionOptions,
) -> SettingValue {
    if let Some(explicit) = profile.settings.get(spec.key) {
        return explicit.clone();
    }
    if is_active
        && let Some(live) = read_live_setting(spec.key, options, skirmish)
    {
        return live;
    }
    spec.default.to_value()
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
    process_assets.set_retail_pathfinding(options.retail_pathfinding());
    process_assets.set_building_production_queue(options.building_production_queue());
    process_assets.set_original_ai(options.original_ai());
    process_assets.set_per_factory_queues(options.effective_per_factory_queues());
}

/// Persist both `RetailOptionsProfile` and `[Skirmish]`'s 8 session option keys
/// in one atomic `VERA.INI` update.
pub fn commit_options_and_skirmish(
    settings_dir: &Path,
    options: &RetailOptionsProfile,
    skirmish: &SessionOptions,
) -> io::Result<()> {
    profile_file::update(settings_dir, |input| {
        let output = options.transform_settings(input);
        apply_skirmish_session_to_ini(&output, skirmish)
    })
}

/// Switch the active Play Profile to `target` using sparse overlay semantics:
///
/// 1. Looks up the outgoing profile strictly by exact id (never clobbering
///    `Default` if a deleted custom profile id was left in `VERA.INI`).
/// 2. If the outgoing profile is writable, updates its tracked keys from live
///    values and snapshots the pre-switch live values of any keys `target` is
///    about to change (so switching back restores them without dragging in 40+
///    unrelated personal settings).
/// 3. Reverts keys that the outgoing profile explicitly set but `target` does
///    not set back to `Default`'s baseline (or stock defaults).
/// 4. Applies ONLY `target`'s explicit keys (and `superweapon_limits` when set)
///    and commits `VERA.INI`.
pub fn switch_active_profile(
    settings_dir: &Path,
    target: &PlayProfile,
    options: &mut RetailOptionsProfile,
    skirmish: &mut SessionOptions,
) -> io::Result<()> {
    let previous = load_exact_profile(settings_dir, options.active_profile_id());
    let switching_ids = previous
        .as_ref()
        .is_none_or(|prev| !prev.id.eq_ignore_ascii_case(&target.id));

    if switching_ids {
        // 1. Preserve outgoing writable profile (strictly sparse: its own keys +
        //    pre-switch values of keys `target` is about to overwrite).
        if let Some(prev) = previous.as_ref()
            && !prev.built_in_preset
        {
            let mut preserved = prev.clone();
            let keys_to_capture: Vec<String> = preserved
                .settings
                .keys()
                .cloned()
                .chain(target.settings.keys().cloned())
                .collect();
            for key in keys_to_capture {
                if let Some(live) = read_live_setting(&key, options, skirmish) {
                    preserved.settings.insert(key, live);
                }
            }
            if preserved.superweapon_limits.is_some()
                || target.superweapon_limits.is_some()
                || !options.superweapon_limits().is_empty()
            {
                preserved.superweapon_limits = Some(options.superweapon_limits().clone());
            }
            save_profile(settings_dir, &preserved)?;
        }

        // 2. Revert keys that `previous` explicitly overrode but `target` does not set.
        if let Some(prev) = previous.as_ref() {
            let default_baseline = load_exact_profile(settings_dir, DEFAULT_PROFILE_ID)
                .unwrap_or_else(PlayProfile::default_profile);
            for key in prev.settings.keys() {
                if target.settings.contains_key(key) {
                    continue;
                }
                if let Some(spec) = setting_spec(key) {
                    let restored = default_baseline
                        .settings
                        .get(spec.key)
                        .cloned()
                        .unwrap_or_else(|| spec.default.to_value());
                    write_live_setting(spec.key, &restored, options, skirmish);
                }
            }
            if prev.superweapon_limits.is_some() && target.superweapon_limits.is_none() {
                let restored = default_baseline
                    .superweapon_limits
                    .unwrap_or_default();
                options.set_superweapon_limits(restored);
            }
        }
    }

    // 3. Apply `target`'s explicit keys sparsely.
    apply_portable_settings(target, options, skirmish);
    options.set_active_profile_id(&target.id);
    commit_options_and_skirmish(settings_dir, options, skirmish)
}

/// Save edits made in the Customize view for `profile`.
///
/// - If `profile` is a read-only built-in preset, it is cloned into a uniquely
///   named custom copy (`"<Name> (Custom)"`, `"<Name> (Custom 2)"`, …).
/// - Live settings and `ActiveProfile` are ONLY updated when the profile being
///   edited was ALREADY active (`was_active == true`). Customizing an inactive
///   profile or preset saves a copy without hijacking your active setup.
pub fn save_edited_profile(
    settings_dir: &Path,
    profile: &mut PlayProfile,
    was_active: bool,
    options: &mut RetailOptionsProfile,
    skirmish: &mut SessionOptions,
) -> io::Result<EditSaveOutcome> {
    let mut cloned = false;
    if profile.built_in_preset {
        let existing = list_profiles(settings_dir);
        let desired_name = unique_copy_name(
            existing.iter().map(|p| p.name.as_str()),
            &profile.name,
            "Custom",
        );
        let id = unique_custom_id(settings_dir, &desired_name);
        *profile = profile.duplicate_as(&desired_name, id);
        cloned = true;
    }
    save_profile(settings_dir, profile)?;

    if was_active {
        apply_portable_settings(profile, options, skirmish);
        options.set_active_profile_id(&profile.id);
        commit_options_and_skirmish(settings_dir, options, skirmish)?;
        Ok(EditSaveOutcome {
            cloned,
            applied_live: true,
        })
    } else {
        Ok(EditSaveOutcome {
            cloned,
            applied_live: false,
        })
    }
}

/// Reset the built-in writable `Default` profile back to stock defaults.
/// Never touches `<settings_dir>/veraui.ini`.
/// Returns `Ok(true)` if `Default` was active and live state was reset.
pub fn reset_default_profile(
    settings_dir: &Path,
    options: &mut RetailOptionsProfile,
    skirmish: &mut SessionOptions,
) -> io::Result<bool> {
    let previous = load_exact_profile(settings_dir, DEFAULT_PROFILE_ID)
        .unwrap_or_else(PlayProfile::default_profile);
    let fresh = PlayProfile::default_profile();
    save_profile(settings_dir, &fresh)?;
    let was_active = resolved_active_profile_id(Some(settings_dir), options)
        .eq_ignore_ascii_case(DEFAULT_PROFILE_ID);
    if was_active {
        // Revert every key `Default` previously tracked (plus all Skirmish rules
        // and per-superweapon overrides) back to stock defaults while preserving
        // unrelated global/machine-local settings.
        for key in previous.settings.keys() {
            if let Some(spec) = setting_spec(key) {
                write_live_setting(spec.key, &spec.default.to_value(), options, skirmish);
            }
        }
        for spec in SETTING_SPECS {
            if spec.skirmish_control.is_some() {
                write_live_setting(spec.key, &spec.default.to_value(), options, skirmish);
            }
        }
        options.set_superweapon_limits(BTreeMap::new());
        options.set_active_profile_id(DEFAULT_PROFILE_ID);
        commit_options_and_skirmish(settings_dir, options, skirmish)?;
    }
    Ok(was_active)
}

/// Delete a custom profile and, if it was active, switch cleanly back to
/// `Default` (reverting only the deleted profile's overrides and never touching
/// `veraui.ini`). Returns `Ok((deleted, switched_live))`.
pub fn delete_profile_and_switch_if_active(
    settings_dir: &Path,
    picked: &PlayProfile,
    options: &mut RetailOptionsProfile,
    skirmish: &mut SessionOptions,
) -> io::Result<(bool, bool)> {
    let was_active =
        resolved_active_profile_id(Some(settings_dir), options).eq_ignore_ascii_case(&picked.id);
    if was_active {
        let fallback = load_exact_profile(settings_dir, DEFAULT_PROFILE_ID)
            .unwrap_or_else(PlayProfile::default_profile);
        // Revert keys `picked` explicitly overrode back to Default/stock before deleting.
        for key in picked.settings.keys() {
            if fallback.settings.contains_key(key) {
                continue;
            }
            if let Some(spec) = setting_spec(key) {
                write_live_setting(spec.key, &spec.default.to_value(), options, skirmish);
            }
        }
        if picked.superweapon_limits.is_some() && fallback.superweapon_limits.is_none() {
            options.set_superweapon_limits(BTreeMap::new());
        }
        apply_portable_settings(&fallback, options, skirmish);
        options.set_active_profile_id(&fallback.id);
        commit_options_and_skirmish(settings_dir, options, skirmish)?;
    }
    let deleted = delete_profile(settings_dir, &picked.id)?;
    Ok((deleted, deleted && was_active))
}

/// Sync Skirmish Game Options edits (including per-superweapon limits) into the
/// active profile cleanly in ONE pass.
///
/// - If a read-only built-in preset (`Classic YR` / `Skirmish Sandbox`) is
///   active and the player changed a Skirmish rule or superweapon override,
///   forks the preset into a uniquely-named writable custom profile and updates
///   `options.active_profile_id()` so the edit is never silently lost on the
///   next profile switch.
/// - If `ActiveProfile` names a deleted/missing custom profile, leaves `Default`
///   untouched rather than clobbering it.
/// - Returns `true` when `ActiveProfile` changed (caller should persist `VERA.INI`).
pub fn sync_skirmish_game_options_into_active_profile(
    settings_dir: &Path,
    options: &mut RetailOptionsProfile,
    skirmish: &SessionOptions,
) -> bool {
    let id = options.active_profile_id().to_owned();
    let Some(mut current) = load_exact_profile(settings_dir, &id) else {
        return false;
    };

    if current.built_in_preset {
        let mut differs = false;
        for spec in SETTING_SPECS {
            if spec.skirmish_control.is_none() {
                continue;
            }
            if let Some(live) = read_live_setting(spec.key, options, skirmish)
                && current.effective_value(spec) != live
            {
                differs = true;
                break;
            }
        }
        let preset_limits = current.superweapon_limits.clone().unwrap_or_default();
        if *options.superweapon_limits() != preset_limits {
            differs = true;
        }
        if !differs {
            return false;
        }

        let existing = list_profiles(settings_dir);
        let desired_name = unique_copy_name(
            existing.iter().map(|p| p.name.as_str()),
            &current.name,
            "Custom",
        );
        let new_id = unique_custom_id(settings_dir, &desired_name);
        let mut forked = current.duplicate_as(&desired_name, new_id);
        for spec in SETTING_SPECS {
            if spec.skirmish_control.is_none() {
                continue;
            }
            if let Some(live) = read_live_setting(spec.key, options, skirmish)
                && (forked.settings.contains_key(spec.key) || is_modified_from_default(spec, &live))
            {
                forked.settings.insert(spec.key.to_owned(), live);
            }
        }
        forked.superweapon_limits = Some(options.superweapon_limits().clone());
        match save_profile(settings_dir, &forked) {
            Ok(_) => {
                options.set_active_profile_id(&forked.id);
                return true;
            }
            Err(error) => {
                log::warn!("Could not fork Play Profile {}: {error}", current.id);
                return false;
            }
        }
    }

    // Writable profile (`Default` or custom): update ONLY Skirmish keys that are
    // already tracked by the profile or differ from stock defaults.
    let mut changed = false;
    for spec in SETTING_SPECS {
        if spec.skirmish_control.is_none() {
            continue;
        }
        let Some(live) = read_live_setting(spec.key, options, skirmish) else {
            continue;
        };
        if current.settings.contains_key(spec.key) || is_modified_from_default(spec, &live) {
            if current.settings.get(spec.key) != Some(&live) {
                current.settings.insert(spec.key.to_owned(), live);
                changed = true;
            }
        }
    }
    let live_limits = options.superweapon_limits();
    if (!live_limits.is_empty() || current.superweapon_limits.is_some())
        && current.superweapon_limits.as_ref() != Some(live_limits)
    {
        current.superweapon_limits = Some(live_limits.clone());
        changed = true;
    }

    let should_save = changed
        && (!current.id.eq_ignore_ascii_case(DEFAULT_PROFILE_ID)
            || profile_exists_on_disk(settings_dir, DEFAULT_PROFILE_ID)
            || !current.settings.is_empty()
            || current
                .superweapon_limits
                .as_ref()
                .is_some_and(|m| !m.is_empty()));
    if should_save && let Err(error) = save_profile(settings_dir, &current) {
        log::warn!("Could not sync Play Profile {}: {error}", current.id);
    }
    false
}

/// When the player persists Options (`VERA.INI`) while a saved writable profile
/// is active, keep keys that profile already explicitly tracks synchronized
/// without adding unrelated global preferences or scanning the whole directory.
pub fn sync_options_edits_into_active_profile(
    settings_dir: &Path,
    options: &RetailOptionsProfile,
) {
    let id = options.active_profile_id();
    if is_built_in_preset_id(id) || !profile_exists_on_disk(settings_dir, id) {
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
pub fn apply_skirmish_session_to_ini(content: &[u8], skirmish: &SessionOptions) -> Vec<u8> {
    let yes_no = |v: bool| if v { "yes" } else { "no" };
    let tech_level = skirmish.tech_level.to_string();
    let crate_limit = skirmish.upgrade_crate_limit.to_string();
    set_ini_values(
        content,
        SKIRMISH_SECTION,
        &[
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
        ],
    )
}

/// Read one allowlisted setting from `options` / `skirmish`.
pub fn read_live_setting(
    key: &str,
    options: &RetailOptionsProfile,
    skirmish: &SessionOptions,
) -> Option<SettingValue> {
    Some(match key {
        "SuperweaponLimit" => SettingValue::Int(i32::from(options.superweapon_limit())),
        "TechLevel" => SettingValue::Int(skirmish.tech_level.clamp(1, 10)),
        "UpgradeCrateLimit" => SettingValue::Int(i32::from(skirmish.upgrade_crate_limit)),
        "ExtraUpgradeCrates" => SettingValue::Bool(skirmish.extra_upgrade_crates),
        "TerrainDeformation" => SettingValue::Bool(options.terrain_deformation()),
        "FixOriginalBugs" => SettingValue::Bool(options.fix_original_bugs()),
        "VeraPathfinding" => SettingValue::Bool(!options.retail_pathfinding()),
        "Bases" => SettingValue::Bool(skirmish.bases),
        "FogOfWar" => SettingValue::Bool(skirmish.fog_of_war),
        "MultiEngineer" => SettingValue::Bool(skirmish.multi_engineer),
        "HarvesterTruce" => SettingValue::Bool(skirmish.harvester_truce),
        "NoHarvesterAutoAttack" => SettingValue::Bool(skirmish.no_harvester_auto_attack),
        "SkirmishCheats" => SettingValue::Bool(options.box_ticked(C::AllowCheats)),
        "OriginalAI" => SettingValue::Bool(options.original_ai()),
        "BuildingProductionQueue" => SettingValue::Bool(options.building_production_queue()),
        "AutoRepair" => SettingValue::Bool(options.auto_repair()),
        "Sidebar" => SettingValue::Choice(sidebar_to_choice(options.sidebar()).to_owned()),
        "SidebarColumns" => SettingValue::Int(options.sidebar_columns().ini_value()),
        "HealthBars" => {
            SettingValue::Choice(health_bars_to_choice(options.health_bars()).to_owned())
        }
        "UpgradeSymbols" => SettingValue::Bool(options.upgrade_symbols()),
        "HdRadar" => SettingValue::Bool(options.box_ticked(C::HdRadar)),
        "SmoothSidebar" => SettingValue::Bool(options.box_ticked(C::SmoothSidebar)),
        "CompactSuperTimers" => SettingValue::Bool(options.compact_super_timers()),
        "GroupedSuperTimers" => SettingValue::Bool(options.grouped_super_timers()),
        "SuperweaponBuildingTimers" => SettingValue::Bool(options.superweapon_building_timers()),
        "DetailedEvaText" => SettingValue::Bool(options.detailed_eva_text()),
        "ConvenienceHelp" => SettingValue::Bool(options.convenience_help()),
        "BuildPerimeter" => SettingValue::Bool(options.build_perimeter()),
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
        "WideMainMenu" => SettingValue::Bool(options.wide_main_menu()),
        "OriginalShape" => SettingValue::Bool(options.original_shape()),
        "RenderInterpolation" => SettingValue::Bool(options.render_interpolation()),
        "SmoothOnlineMenus" => SettingValue::Bool(options.box_ticked(C::SmoothOnlineMenus)),
        "HdMapPreviews" => SettingValue::Bool(options.box_ticked(C::HdMapPreviews)),
        "CommanderFeedback" => SettingValue::Bool(options.commander_feedback()),
        "CustomEndGameBanner" => SettingValue::Bool(options.custom_end_game_banner()),
        "CustomEndGameScore" => SettingValue::Bool(options.custom_end_game_score()),
        "CustomEndGameMovie" => SettingValue::Bool(options.custom_end_game_movie()),
        "ShiftQueue" => SettingValue::Bool(options.shift_queue()),
        "RightClickOrders" => SettingValue::Bool(options.right_click_orders()),
        "MinimapBeacons" => SettingValue::Bool(options.minimap_beacons()),
        "MouseWheelZoom" => SettingValue::Bool(options.mouse_wheel_zoom()),
        "ScrollWheelQueue" => SettingValue::Bool(options.scroll_wheel_queue()),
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
        "OriginalAI" => {
            if let Some(on) = value.as_bool() {
                options.tick_box(C::OriginalAi, on);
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
        "SmoothSidebar" => tick(options, C::SmoothSidebar, value),
        "CompactSuperTimers" => tick(options, C::CompactSuperTimers, value),
        "GroupedSuperTimers" => tick(options, C::GroupedSuperTimers, value),
        "SuperweaponBuildingTimers" => {
            if let Some(on) = value.as_bool() {
                options.show_superweapon_building_timers(on);
            }
        }
        "DetailedEvaText" => tick(options, C::DetailedEvaText, value),
        "ConvenienceHelp" => tick(options, C::ConvenienceHelp, value),
        "BuildPerimeter" => tick(options, C::BuildPerimeter, value),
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
        "WideMainMenu" => tick(options, C::WideMainMenu, value),
        "OriginalShape" => tick(options, C::OriginalShape, value),
        "RenderInterpolation" => tick(options, C::RenderInterpolation, value),
        "SmoothOnlineMenus" => tick(options, C::SmoothOnlineMenus, value),
        "HdMapPreviews" => tick(options, C::HdMapPreviews, value),
        "CommanderFeedback" => tick(options, C::CommanderFeedback, value),
        "CustomEndGameBanner" => tick(options, C::CustomEndGameBanner, value),
        "CustomEndGameScore" => tick(options, C::CustomEndGameScore, value),
        "CustomEndGameMovie" => tick(options, C::CustomEndGameMovie, value),
        "ShiftQueue" => tick(options, C::ShiftQueue, value),
        "RightClickOrders" => tick(options, C::RightClickOrders, value),
        "MinimapBeacons" => tick(options, C::MinimapBeacons, value),
        "MouseWheelZoom" => tick(options, C::MouseWheelZoom, value),
        "ScrollWheelQueue" => tick(options, C::ScrollWheelQueue, value),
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
    use std::path::PathBuf;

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
        switch_active_profile(&dir, &sandbox, &mut options, &mut skirmish).unwrap();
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
        switch_active_profile(&dir, &classic, &mut options, &mut skirmish).unwrap();
        assert_eq!(options.active_profile_id(), "classic-yr");
        assert!(options.original_ai());
        assert_eq!(options.superweapon_limit(), 0);
        assert!(!skirmish.extra_upgrade_crates);
        assert_eq!(options.color_vision(), ColorVisionMode::Deuteranopia);
        assert!(options.right_click_orders());
        assert!(options.mouse_wheel_zoom());
        assert_eq!(options.sidebar(), SidebarSize::Large);

        // Switch Classic YR -> Default: Classic YR's OriginalAI reverts to false,
        // and personal preferences remain untouched!
        let default = load_profile(&dir, DEFAULT_PROFILE_ID);
        switch_active_profile(&dir, &default, &mut options, &mut skirmish).unwrap();
        assert_eq!(options.active_profile_id(), DEFAULT_PROFILE_ID);
        assert!(!options.original_ai());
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
    fn superweapon_limits_travel_with_profiles_and_non_default_hidden_rules_surface() {
        let dir = temp_dir("superweapon-limits-and-hidden");
        let mut options = RetailOptionsProfile::default();
        let mut skirmish = SessionOptions::default();

        // Player already has TechLevel=5 and NukeSpecial=0 on Default:
        // visible_skirmish_controls must surface both TechLevel and SuperweaponLimit!
        skirmish.tech_level = 5;
        options.set_superweapon_limits([("NukeSpecial".to_owned(), 0u8)].into_iter().collect());
        let visible = visible_skirmish_controls(Some(&dir), &options, &skirmish);
        assert!(visible.contains(&SkirmishControlKey::TechLevel));
        assert!(visible.contains(&SkirmishControlKey::SuperweaponLimit));

        // Switching to Classic YR clears NukeSpecial=0 (so banned nukes never leak
        // into Classic YR behind a hidden Superweapons page), and preserves Default's copy.
        let classic = PlayProfile::classic_yr_preset();
        switch_active_profile(&dir, &classic, &mut options, &mut skirmish).unwrap();
        assert!(options.superweapon_limits().is_empty());

        // Switching back to Default restores NukeSpecial=0!
        let default = load_profile(&dir, DEFAULT_PROFILE_ID);
        switch_active_profile(&dir, &default, &mut options, &mut skirmish).unwrap();
        assert_eq!(options.superweapon_limits().get("NukeSpecial"), Some(&0));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn editing_inactive_preset_clones_without_hijacking_and_game_options_edit_forks_active_preset() {
        let dir = temp_dir("preset-clone-and-fork");
        let mut options = RetailOptionsProfile::default();
        let mut skirmish = SessionOptions::default();

        // Editing an INACTIVE preset creates a custom copy without hijacking Default!
        let mut classic = PlayProfile::classic_yr_preset();
        classic.set_setting("AutoRepair", SettingValue::Bool(true));
        let outcome =
            save_edited_profile(&dir, &mut classic, false, &mut options, &mut skirmish).unwrap();
        assert!(outcome.cloned);
        assert!(!outcome.applied_live);
        assert_eq!(classic.name, "Classic YR (Custom)");
        assert_eq!(options.active_profile_id(), DEFAULT_PROFILE_ID);
        assert!(!options.auto_repair());
        assert!(!options.original_ai());

        // Repeat clone of Classic YR gets a unique display name ("Classic YR (Custom 2)").
        let mut classic2 = PlayProfile::classic_yr_preset();
        let outcome2 =
            save_edited_profile(&dir, &mut classic2, false, &mut options, &mut skirmish).unwrap();
        assert!(outcome2.cloned);
        assert_eq!(classic2.name, "Classic YR (Custom 2)");

        // Activate Classic YR, then change a Skirmish Game Option: must fork into a
        // writable custom copy so the edit is preserved across profile switches!
        let preset = PlayProfile::classic_yr_preset();
        switch_active_profile(&dir, &preset, &mut options, &mut skirmish).unwrap();
        assert_eq!(options.active_profile_id(), CLASSIC_YR_PROFILE_ID);
        skirmish.fog_of_war = true;
        assert!(sync_skirmish_game_options_into_active_profile(
            &dir,
            &mut options,
            &skirmish
        ));
        assert_ne!(options.active_profile_id(), CLASSIC_YR_PROFILE_ID);
        let forked = load_exact_profile(&dir, options.active_profile_id()).unwrap();
        assert_eq!(forked.settings.get("FogOfWar"), Some(&SettingValue::Bool(true)));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dangling_active_profile_never_clobbers_default_and_reset_keeps_veraui_intact() {
        let dir = temp_dir("dangling-and-reset");
        let mut options = RetailOptionsProfile::default();
        let mut skirmish = SessionOptions::default();

        // Save Default with an explicit setting.
        let mut def = PlayProfile::default_profile();
        def.set_setting("AutoRepair", SettingValue::Bool(true));
        save_profile(&dir, &def).unwrap();

        // Simulate a deleted custom ActiveProfile id while live AutoRepair is false:
        // switching to Classic YR MUST NOT overwrite Default with live AutoRepair=false!
        options.set_active_profile_id("deleted-custom-profile");
        let classic = PlayProfile::classic_yr_preset();
        switch_active_profile(&dir, &classic, &mut options, &mut skirmish).unwrap();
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
        switch_active_profile(&dir, &default, &mut options, &mut skirmish).unwrap();
        assert!(reset_default_profile(&dir, &mut options, &mut skirmish).unwrap());
        assert_eq!(std::fs::read_to_string(&veraui).unwrap(), "[Layout]\nCustom=1\n");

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
}
