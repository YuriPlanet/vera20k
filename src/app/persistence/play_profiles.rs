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
use crate::ui::skirmish_shell::{SkirmishProfileChoice, SkirmishShellState};
use crate::util::ini_writer::set_ini_values;
use crate::util::play_profiles::{
    CLASSIC_YR_PROFILE_ID, DEFAULT_PROFILE_ID, PlayProfile, SETTING_SPECS,
    SKIRMISH_SANDBOX_PROFILE_ID, SettingSpec, SettingValue, SkirmishControlKey, delete_profile,
    is_built_in_preset_id, is_modified_from_default, list_profiles, load_baseline,
    load_exact_profile, load_profile, profile_exists_on_disk, save_baseline, save_profile,
    setting_spec, unique_copy_name, unique_custom_id,
};

const SKIRMISH_SECTION: &str = "Skirmish";

/// Specific mutation performed in the Customize view so saving only updates
/// the affected live key and local baseline without re-applying unrelated keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditChange {
    /// Skirmish Menu visibility changed; live settings do not need re-applying.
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

/// Localized display name for a Play Profile (translating the three built-in
/// entries while preserving custom user names as written).
pub fn localized_profile_name(profile: &PlayProfile) -> String {
    if profile.id.eq_ignore_ascii_case(DEFAULT_PROFILE_ID) {
        crate::i18n::tr("VERA:ProfileNameDefault")
    } else if profile.id.eq_ignore_ascii_case(CLASSIC_YR_PROFILE_ID) {
        crate::i18n::tr("VERA:ProfileNameClassicYr")
    } else if profile.id.eq_ignore_ascii_case(SKIRMISH_SANDBOX_PROFILE_ID) {
        crate::i18n::tr("VERA:ProfileNameSandbox")
    } else {
        profile.name.clone()
    }
}

/// Populate `skirmish_shell`'s quick Profile switcher dropdown from disk + active id.
pub fn refresh_skirmish_profile_choices(
    settings_dir: Option<&Path>,
    skirmish_shell: &mut SkirmishShellState,
    options: &RetailOptionsProfile,
) {
    let profiles = list_profiles_with_live(settings_dir, options, skirmish_shell.session());
    let active_id = resolved_active_profile_id(settings_dir, options);
    let choices = profiles
        .iter()
        .map(|profile| SkirmishProfileChoice {
            id: profile.id.clone(),
            label: localized_profile_name(profile),
            active: profile.id.eq_ignore_ascii_case(&active_id),
        })
        .collect();
    skirmish_shell.set_profile_choices(choices);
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

/// Snapshot current live non-default portable settings (and any per-superweapon
/// limits) into `copy`. Used when copying the active `Default` profile so "Copy
/// Profile" on Default captures the player's current setup rather than an empty
/// overlay.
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
        let mut baseline = load_baseline(settings_dir);
        let mut baseline_dirty = false;

        // 1. Capture pre-override live values into `_baseline.json` for any key
        //    `target` is about to override that `previous` does not already own.
        for key in target.settings.keys() {
            let prev_owned = previous
                .as_ref()
                .is_some_and(|prev| prev.settings.contains_key(key));
            if !prev_owned
                && let Some(live) = read_live_setting(key, options, skirmish)
            {
                baseline.settings.insert(key.clone(), live);
                baseline_dirty = true;
            }
        }
        let prev_owned_limits = previous
            .as_ref()
            .is_some_and(|prev| prev.superweapon_limits.is_some());
        if target.superweapon_limits.is_some() && !prev_owned_limits {
            baseline.superweapon_limits = Some(options.superweapon_limits().clone());
            baseline_dirty = true;
        }

        // 2. Revert keys that `previous` explicitly overrode but `target` omits,
        //    restoring the player's exact pre-override baseline value.
        if let Some(prev) = previous.as_ref() {
            for key in prev.settings.keys() {
                if target.settings.contains_key(key) {
                    continue;
                }
                if let Some(spec) = setting_spec(key) {
                    let restored = match baseline.settings.remove(spec.key) {
                        Some(saved) => {
                            baseline_dirty = true;
                            saved
                        }
                        None => spec.default.to_value(),
                    };
                    write_live_setting(spec.key, &restored, options, skirmish);
                }
            }
            if prev.superweapon_limits.is_some() && target.superweapon_limits.is_none() {
                let restored = match baseline.superweapon_limits.take() {
                    Some(saved) => {
                        baseline_dirty = true;
                        saved
                    }
                    None => BTreeMap::new(),
                };
                options.set_superweapon_limits(restored);
            }
        }

        if baseline_dirty {
            save_baseline(settings_dir, &baseline)?;
        }
    }

    // 3. Apply `target`'s explicit keys sparsely.
    apply_portable_settings(target, options, skirmish);
    options.set_active_profile_id(&target.id);
    commit_options_and_skirmish(settings_dir, options, skirmish)
}

/// Apply and save a single edit made in the Customize view for `profile`.
///
/// - If `profile` is a read-only built-in preset, it is cloned into a uniquely
///   named custom copy (`"<Name> (Custom)"`, `"<Name> (Custom 2)"`, …).
/// - Live settings and `ActiveProfile` are ONLY updated when the profile being
///   edited was ALREADY active (`was_active == true`), and ONLY the specific
///   edited key is applied or reverted (never re-applying unrelated preset keys).
pub fn save_edited_profile(
    settings_dir: &Path,
    profile: &mut PlayProfile,
    was_active: bool,
    change: EditChange,
    options: &mut RetailOptionsProfile,
    skirmish: &mut SessionOptions,
) -> io::Result<EditSaveOutcome> {
    match change {
        EditChange::VisibilityOnly => {
            let mut candidate = profile.clone();
            let cloned = clone_preset_if_needed(settings_dir, &mut candidate);
            save_profile(settings_dir, &candidate)?;
            *profile = candidate;
            if was_active && cloned {
                options.set_active_profile_id(&profile.id);
                commit_options_and_skirmish(settings_dir, options, skirmish)?;
            }
            Ok(EditSaveOutcome {
                cloned,
                applied_live: false,
            })
        }
        EditChange::SetSetting { key, value } => {
            let had_key = profile.settings.contains_key(key);
            let mut candidate = profile.clone();
            candidate.set_setting(key, value.clone());
            let cloned = clone_preset_if_needed(settings_dir, &mut candidate);
            save_profile(settings_dir, &candidate)?;
            *profile = candidate;
            if was_active {
                if !had_key
                    && let Some(live) = read_live_setting(key, options, skirmish)
                {
                    let mut baseline = load_baseline(settings_dir);
                    baseline.settings.insert(key.to_owned(), live);
                    save_baseline(settings_dir, &baseline)?;
                }
                write_live_setting(key, &value, options, skirmish);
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
        EditChange::UnsetSetting { key } => {
            let mut candidate = profile.clone();
            let removed = candidate.settings.remove(key).is_some();
            if !removed {
                if was_active
                    && let Some(spec) = setting_spec(key)
                    && let Some(live) = read_live_setting(spec.key, options, skirmish)
                    && is_modified_from_default(spec, &live)
                {
                    write_live_setting(spec.key, &spec.default.to_value(), options, skirmish);
                    commit_options_and_skirmish(settings_dir, options, skirmish)?;
                    return Ok(EditSaveOutcome {
                        cloned: false,
                        applied_live: true,
                    });
                }
                return Ok(EditSaveOutcome {
                    cloned: false,
                    applied_live: false,
                });
            }
            let cloned = clone_preset_if_needed(settings_dir, &mut candidate);
            save_profile(settings_dir, &candidate)?;
            *profile = candidate;
            if was_active {
                let mut baseline = load_baseline(settings_dir);
                let restored = match baseline.settings.remove(key) {
                    Some(saved) => {
                        save_baseline(settings_dir, &baseline)?;
                        Some(saved)
                    }
                    None => setting_spec(key).map(|spec| spec.default.to_value()),
                };
                if let Some(val) = restored {
                    write_live_setting(key, &val, options, skirmish);
                }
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
    }
}

fn clone_preset_if_needed(settings_dir: &Path, profile: &mut PlayProfile) -> bool {
    if !profile.built_in_preset {
        return false;
    }
    let existing = list_profiles(settings_dir);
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
        let mut baseline = load_baseline(settings_dir);
        let mut baseline_dirty = false;
        // Revert every key `Default` explicitly carried (plus all Skirmish rules
        // and per-superweapon overrides) back to stock defaults while preserving
        // unrelated personal/global settings.
        for key in previous.settings.keys() {
            if let Some(spec) = setting_spec(key) {
                write_live_setting(spec.key, &spec.default.to_value(), options, skirmish);
                if baseline.settings.remove(spec.key).is_some() {
                    baseline_dirty = true;
                }
            }
        }
        for spec in SETTING_SPECS {
            if spec.skirmish_control.is_some() {
                write_live_setting(spec.key, &spec.default.to_value(), options, skirmish);
                if baseline.settings.remove(spec.key).is_some() {
                    baseline_dirty = true;
                }
            }
        }
        options.set_superweapon_limits(BTreeMap::new());
        if baseline.superweapon_limits.take().is_some() {
            baseline_dirty = true;
        }
        if baseline_dirty {
            save_baseline(settings_dir, &baseline)?;
        }
        options.set_active_profile_id(DEFAULT_PROFILE_ID);
        commit_options_and_skirmish(settings_dir, options, skirmish)?;
    }
    Ok(was_active)
}

/// Delete a custom profile and, if it was active, switch cleanly back to
/// `Default` through [`switch_active_profile`] so the player's local baseline
/// values are restored before removing the file.
/// Returns `Ok((deleted, switched_live))`.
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
        switch_active_profile(settings_dir, &fallback, options, skirmish)?;
    }
    let deleted = delete_profile(settings_dir, &picked.id)?;
    Ok((deleted, deleted && was_active))
}

/// Sync ONLY Skirmish Game Options keys that actually changed while the popup
/// was open (`before_*` vs current) into the active profile cleanly in one pass.
///
/// - When nothing changed in the popup, returns `None` immediately without
///   forking presets or touching disk.
/// - If a read-only built-in preset (`Classic YR` / `Skirmish Sandbox`) is
///   active and the player changed a Skirmish rule or superweapon limit, forks
///   the preset into a uniquely-named writable custom copy, records pre-edit
///   baselines for any newly-added keys, updates `ActiveProfile`, and returns
///   `Some(forked_name)`.
/// - If `Default` is active, only updates keys `Default` already explicitly
///   tracks (ordinary live edits stay in `VERA.INI` as the base layer).
pub fn sync_skirmish_game_options_into_active_profile(
    settings_dir: &Path,
    before_options: &RetailOptionsProfile,
    before_skirmish: &SessionOptions,
    options: &mut RetailOptionsProfile,
    skirmish: &SessionOptions,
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
    let mut current = load_exact_profile(settings_dir, &id)?;

    // `Default` is the base layer in `VERA.INI`: only keep keys it already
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

    let mut baseline = load_baseline(settings_dir);
    let mut baseline_dirty = false;

    if current.built_in_preset {
        let existing = list_profiles(settings_dir);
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
                baseline_dirty = true;
            }
            forked.settings.insert(key.to_owned(), after);
        }
        if limits_changed {
            if forked.superweapon_limits.is_none() {
                baseline.superweapon_limits = Some(before_options.superweapon_limits().clone());
                baseline_dirty = true;
            }
            forked.superweapon_limits = Some(options.superweapon_limits().clone());
        }
        if baseline_dirty && let Err(error) = save_baseline(settings_dir, &baseline) {
            log::warn!("Could not save Play Profile baseline: {error}");
        }
        return match save_profile(settings_dir, &forked) {
            Ok(_) => {
                options.set_active_profile_id(&forked.id);
                Some(forked.name)
            }
            Err(error) => {
                log::warn!("Could not fork Play Profile {}: {error}", current.id);
                None
            }
        };
    }

    // Writable custom profile: record only keys actually edited in this popup.
    for (key, before, after) in changed_keys {
        if !current.settings.contains_key(key)
            && let Some(prev_val) = before
        {
            baseline.settings.insert(key.to_owned(), prev_val);
            baseline_dirty = true;
        }
        current.settings.insert(key.to_owned(), after);
    }
    if limits_changed {
        if current.superweapon_limits.is_none() {
            baseline.superweapon_limits = Some(before_options.superweapon_limits().clone());
            baseline_dirty = true;
        }
        current.superweapon_limits = Some(options.superweapon_limits().clone());
    }
    if baseline_dirty && let Err(error) = save_baseline(settings_dir, &baseline) {
        log::warn!("Could not save Play Profile baseline: {error}");
    }
    if let Err(error) = save_profile(settings_dir, &current) {
        log::warn!("Could not sync Play Profile {}: {error}", current.id);
    }
    None
}

/// Sync Options / hotkey edits into the active profile when one of the keys
/// explicitly owned by that profile changed.
///
/// - If a read-only built-in preset is active and the player changed one of its
///   owned Options keys (e.g. `HealthBars` or `AutoRepair`), forks the preset
///   into a uniquely-named writable custom profile and updates `ActiveProfile`
///   so the edit persists cleanly across profile switches (returns `true`).
/// - Changing keys the active profile does NOT own leaves the preset intact.
pub fn sync_options_edits_into_active_profile_mut(
    settings_dir: &Path,
    options: &mut RetailOptionsProfile,
) -> bool {
    let id = options.active_profile_id().to_owned();
    let Some(mut current) = load_exact_profile(settings_dir, &id) else {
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
        let existing = list_profiles(settings_dir);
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

    for (key, value) in diffs {
        current.settings.insert(key.to_owned(), value);
    }
    if let Err(error) = save_profile(settings_dir, &current) {
        log::warn!("Could not sync Options edits into Play Profile {}: {error}", current.id);
    }
    false
}

/// Read-only variant for immutable callers (e.g. quit persistence): keeps keys
/// already tracked by a saved writable profile in sync.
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
/// When `Bases` is disabled, also clears `ShortGame=no` so launching without
/// bases cannot trigger immediate Short Game defeat.
pub fn apply_skirmish_session_to_ini(content: &[u8], skirmish: &SessionOptions) -> Vec<u8> {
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
        let outcome = save_edited_profile(
            &dir,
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
        assert!(!options.original_ai());

        // Repeat clone of Classic YR gets a unique display name ("Classic YR (Custom 2)").
        let mut classic2 = PlayProfile::classic_yr_preset();
        let outcome2 = save_edited_profile(
            &dir,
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
        switch_active_profile(&dir, &preset, &mut options, &mut skirmish).unwrap();
        assert_eq!(options.active_profile_id(), CLASSIC_YR_PROFILE_ID);
        assert!(skirmish.multi_engineer);
        let before_opt = options.clone();
        let before_sk = skirmish;
        assert_eq!(
            sync_skirmish_game_options_into_active_profile(
                &dir,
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
        switch_active_profile(&dir, &preset, &mut options, &mut skirmish).unwrap();
        assert_eq!(options.active_profile_id(), CLASSIC_YR_PROFILE_ID);
        options.choose_color_vision(ColorVisionMode::Deuteranopia);
        assert!(!sync_options_edits_into_active_profile_mut(&dir, &mut options));
        assert_eq!(options.active_profile_id(), CLASSIC_YR_PROFILE_ID);
        options.choose_health_bars(HealthBarMode::Always);
        assert!(sync_options_edits_into_active_profile_mut(&dir, &mut options));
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
        switch_active_profile(&dir, &classic, &mut options, &mut skirmish).unwrap();
        assert_eq!(options.color_vision(), ColorVisionMode::Deuteranopia);
        switch_active_profile(&dir, &prof_b, &mut options, &mut skirmish).unwrap();
        assert_eq!(options.color_vision(), ColorVisionMode::Protanopia);
        switch_active_profile(&dir, &classic, &mut options, &mut skirmish).unwrap();
        assert_eq!(options.color_vision(), ColorVisionMode::Deuteranopia);

        // Repro B: Default -> A -> B -> Default:
        // A MUST NOT absorb ColorVisionMode, Default MUST NOT be polluted, and Deuteranopia survives!
        let default = load_profile(&dir, DEFAULT_PROFILE_ID);
        switch_active_profile(&dir, &default, &mut options, &mut skirmish).unwrap();
        switch_active_profile(&dir, &prof_a, &mut options, &mut skirmish).unwrap();
        switch_active_profile(&dir, &prof_b, &mut options, &mut skirmish).unwrap();
        assert_eq!(options.color_vision(), ColorVisionMode::Protanopia);
        switch_active_profile(&dir, &default, &mut options, &mut skirmish).unwrap();
        assert_eq!(options.color_vision(), ColorVisionMode::Deuteranopia);

        let a_on_disk = load_exact_profile(&dir, "prof-a").unwrap();
        assert_eq!(a_on_disk.settings.len(), 1);
        assert!(a_on_disk.settings.contains_key("AutoRepair"));
        assert!(!a_on_disk.settings.contains_key("ColorVisionMode"));

        // Unsetting ColorVisionMode on active B via Customize removes the key AND restores Deuteranopia!
        switch_active_profile(&dir, &prof_b, &mut options, &mut skirmish).unwrap();
        assert_eq!(options.color_vision(), ColorVisionMode::Protanopia);
        let mut editing_b = load_exact_profile(&dir, "prof-b").unwrap();
        let outcome = save_edited_profile(
            &dir,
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
        switch_active_profile(&dir, &no_bases, &mut options, &mut skirmish).unwrap();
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
