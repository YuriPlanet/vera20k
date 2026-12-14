//! Persistence bridge between portable [`PlayProfile`] files and VERA20k's
//! live settings (`RetailOptionsProfile`, Skirmish `[Skirmish]` session options,
//! `ProcessAssets` personal rules, and `<settings_dir>/veraui.ini`).
//!
//! Only the allowlisted portable keys in [`SETTING_SPECS`] are read or written
//! when switching profiles; machine-local paths, online credentials, hardware
//! display/audio selections, interface language, mod choice, and keyboard
//! bindings stay global in `VERA.INI` / `Account.json`.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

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
use crate::ui::match_layout::FILE_NAME as HUD_LAYOUT_FILE_NAME;
use crate::util::ini_writer::set_ini_values;
use crate::util::play_profiles::{
    DEFAULT_PROFILE_ID, MAX_HUD_LAYOUT_BYTES, PlayProfile, SETTING_SPECS, SettingValue,
    SkirmishControlKey, delete_profile, is_built_in_preset_id, list_profiles, load_profile,
    profile_exists_on_disk, read_bounded_bytes, save_profile, unique_custom_id,
};

const SKIRMISH_SECTION: &str = "Skirmish";

/// Resolve the player's `veraui.ini` path inside `settings_dir`.
pub fn hud_layout_path(settings_dir: &Path) -> PathBuf {
    crate::util::case_insensitive_path::find(settings_dir, HUD_LAYOUT_FILE_NAME)
        .unwrap_or_else(|| settings_dir.join(HUD_LAYOUT_FILE_NAME.to_ascii_lowercase()))
}

/// Read the player's current `veraui.ini` text from `settings_dir`, if present and non-empty.
pub fn read_player_hud_layout(settings_dir: &Path) -> Option<String> {
    let path = hud_layout_path(settings_dir);
    let bytes = match read_bounded_bytes(&path, MAX_HUD_LAYOUT_BYTES) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => {
            log::warn!(
                "Skipping oversized {} (exceeds {} bytes) for Play Profile HUD layout capture",
                path.display(),
                MAX_HUD_LAYOUT_BYTES
            );
            return None;
        }
        Err(_) => return None,
    };
    let text = String::from_utf8_lossy(&bytes)
        .chars()
        .filter(|c| *c != '\0')
        .collect::<String>();
    (!text.trim().is_empty()).then_some(text)
}

/// Write or remove `<settings_dir>/veraui.ini`.
pub fn write_player_hud_layout(settings_dir: &Path, layout: Option<&str>) -> io::Result<()> {
    let path = hud_layout_path(settings_dir);
    match layout.map(str::trim).filter(|text| !text.is_empty()) {
        Some(text) => {
            crate::util::file_system::create_dir_all(settings_dir)?;
            let mut body = text.to_owned();
            if !body.ends_with('\n') {
                body.push('\n');
            }
            crate::util::file_system::write(&path, body.as_bytes())
        }
        None => match crate::util::file_system::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        },
    }
}

/// Load the currently active [`PlayProfile`] (falling back to `Default`).
pub fn active_profile(
    settings_dir: Option<&Path>,
    options: &RetailOptionsProfile,
) -> PlayProfile {
    match settings_dir {
        Some(dir) => load_profile(dir, options.active_profile_id()),
        None => {
            let id = options.active_profile_id();
            if id.eq_ignore_ascii_case(crate::util::play_profiles::CLASSIC_YR_PROFILE_ID) {
                PlayProfile::classic_yr_preset()
            } else if id
                .eq_ignore_ascii_case(crate::util::play_profiles::SKIRMISH_SANDBOX_PROFILE_ID)
            {
                PlayProfile::skirmish_sandbox_preset()
            } else {
                PlayProfile::default_profile()
            }
        }
    }
}

/// Effective active profile id after resolving missing/deleted custom ids to `"default"`.
pub fn resolved_active_profile_id(
    settings_dir: Option<&Path>,
    options: &RetailOptionsProfile,
) -> String {
    active_profile(settings_dir, options).id
}

/// List all available profiles, seeding an unsaved `Default` profile from live
/// `options` + `skirmish` when `Default` is currently active so customizing,
/// pinning, duplicating, or exporting `Default` never reverts an existing
/// player's customized settings back to stock defaults.
pub fn list_profiles_with_live(
    settings_dir: Option<&Path>,
    options: &RetailOptionsProfile,
    skirmish: &SessionOptions,
) -> Vec<PlayProfile> {
    let mut profiles = match settings_dir {
        Some(dir) => list_profiles(dir),
        None => vec![
            PlayProfile::default_profile(),
            PlayProfile::classic_yr_preset(),
            PlayProfile::skirmish_sandbox_preset(),
        ],
    };
    let active_id = resolved_active_profile_id(settings_dir, options);
    let default_saved =
        settings_dir.is_some_and(|dir| profile_exists_on_disk(dir, DEFAULT_PROFILE_ID));
    if !default_saved
        && active_id.eq_ignore_ascii_case(DEFAULT_PROFILE_ID)
        && let Some(default_profile) = profiles
            .iter_mut()
            .find(|p| p.id.eq_ignore_ascii_case(DEFAULT_PROFILE_ID))
    {
        default_profile.settings = capture_portable_settings(options, skirmish);
    }
    profiles
}

/// Ordered Skirmish Game Options controls visible under the active Play Profile.
pub fn visible_skirmish_controls(
    settings_dir: Option<&Path>,
    options: &RetailOptionsProfile,
) -> Vec<SkirmishControlKey> {
    active_profile(settings_dir, options)
        .visible
        .effective_skirmish_game_options()
}

/// Read all allowlisted portable settings from live `options` and `skirmish` state.
pub fn capture_portable_settings(
    options: &RetailOptionsProfile,
    skirmish: &SessionOptions,
) -> BTreeMap<String, SettingValue> {
    let mut out = BTreeMap::new();
    for spec in SETTING_SPECS {
        if let Some(value) = read_live_setting(spec.key, options, skirmish) {
            out.insert(spec.key.to_owned(), value);
        }
    }
    out
}

/// Apply all allowlisted portable settings from `profile` to live `options` and
/// `skirmish` state. Every global machine-local setting stays untouched.
pub fn apply_portable_settings(
    profile: &PlayProfile,
    options: &mut RetailOptionsProfile,
    skirmish: &mut SessionOptions,
) {
    for spec in SETTING_SPECS {
        let value = profile.effective_value(spec);
        write_live_setting(spec.key, &value, options, skirmish);
    }
}

/// Push `options`' personal gameplay rule switches into `process_assets`.
pub fn sync_process_assets_from_options(
    options: &RetailOptionsProfile,
    process_assets: &mut ProcessAssets,
) {
    process_assets.set_superweapon_limit(i32::from(options.superweapon_limit()));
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

/// Switch the active Play Profile to `target`, preserving the outgoing writable
/// profile's live settings (and `veraui.ini` when `target` supplies a HUD
/// layout) before applying `target` and persisting `VERA.INI`.
pub fn switch_active_profile(
    settings_dir: &Path,
    target: &PlayProfile,
    options: &mut RetailOptionsProfile,
    skirmish: &mut SessionOptions,
) -> io::Result<()> {
    let previous = load_profile(settings_dir, options.active_profile_id());
    let switching_ids = !previous.id.eq_ignore_ascii_case(&target.id);
    let mut previous_had_hud_layout = previous.hud_layout.is_some();

    if switching_ids && !previous.built_in_preset {
        let mut preserved = previous;
        preserved.settings = capture_portable_settings(options, skirmish);
        if target.hud_layout.is_some() && preserved.hud_layout.is_none() {
            preserved.hud_layout = read_player_hud_layout(settings_dir);
            previous_had_hud_layout = preserved.hud_layout.is_some();
        }
        save_profile(settings_dir, &preserved)?;
    } else if switching_ids && previous.built_in_preset && target.hud_layout.is_some() {
        // Switching from a built-in preset (which carries no HUD layout) into a
        // profile that overwrites `veraui.ini`: preserve any loose player
        // `veraui.ini` on `Default` (if `Default` doesn't already own a layout)
        // so returning to `Default` restores it instead of losing it.
        if let Some(loose_hud) = read_player_hud_layout(settings_dir) {
            let mut default_profile = load_profile(settings_dir, DEFAULT_PROFILE_ID);
            if default_profile.hud_layout.is_none() {
                default_profile.hud_layout = Some(loose_hud);
                save_profile(settings_dir, &default_profile)?;
            }
        }
    }

    apply_portable_settings(target, options, skirmish);
    options.set_active_profile_id(&target.id);

    if let Some(layout) = target.hud_layout.as_deref() {
        write_player_hud_layout(settings_dir, Some(layout))?;
    } else if previous_had_hud_layout {
        write_player_hud_layout(settings_dir, None)?;
    }

    commit_options_and_skirmish(settings_dir, options, skirmish)
}

/// Save edits made in the Customize view for `profile`.
///
/// If `profile` is a read-only built-in starter preset, it is automatically
/// cloned into an editable custom profile (`"<Name> (Custom)"`) and activated
/// through [`switch_active_profile`] so the outgoing writable profile's settings
/// and HUD layout are preserved cleanly.
pub fn save_edited_profile(
    settings_dir: &Path,
    profile: &mut PlayProfile,
    apply_live: bool,
    options: &mut RetailOptionsProfile,
    skirmish: &mut SessionOptions,
) -> io::Result<bool> {
    let mut cloned = false;
    if profile.built_in_preset {
        let desired_name = format!("{} (Custom)", profile.name);
        let id = unique_custom_id(settings_dir, &desired_name);
        *profile = profile.duplicate_as(&desired_name, id);
        cloned = true;
    }
    save_profile(settings_dir, profile)?;
    let active_id = resolved_active_profile_id(Some(settings_dir), options);
    let already_active = active_id.eq_ignore_ascii_case(&profile.id);
    if cloned || (apply_live && !already_active) {
        switch_active_profile(settings_dir, profile, options, skirmish)?;
    } else if already_active {
        apply_portable_settings(profile, options, skirmish);
        options.set_active_profile_id(&profile.id);
        commit_options_and_skirmish(settings_dir, options, skirmish)?;
    }
    Ok(cloned)
}

/// Reset the built-in writable `Default` profile back to stock defaults.
/// Clears `<settings_dir>/veraui.ini` when `Default` is active and owned a HUD
/// layout. Returns `Ok(true)` if `Default` was active and live state changed.
pub fn reset_default_profile(
    settings_dir: &Path,
    options: &mut RetailOptionsProfile,
    skirmish: &mut SessionOptions,
) -> io::Result<bool> {
    let previous = load_profile(settings_dir, DEFAULT_PROFILE_ID);
    let previous_had_hud = previous.hud_layout.is_some();
    let fresh = PlayProfile::default_profile();
    save_profile(settings_dir, &fresh)?;
    let was_active = resolved_active_profile_id(Some(settings_dir), options)
        .eq_ignore_ascii_case(DEFAULT_PROFILE_ID);
    if was_active {
        apply_portable_settings(&fresh, options, skirmish);
        options.set_active_profile_id(DEFAULT_PROFILE_ID);
        if previous_had_hud {
            write_player_hud_layout(settings_dir, None)?;
        }
        commit_options_and_skirmish(settings_dir, options, skirmish)?;
    }
    Ok(was_active)
}

/// Delete a custom profile and, if it was active, switch cleanly back to
/// `Default` (updating `VERA.INI` and clearing/restoring `veraui.ini` based on
/// the deleted profile's `hud_layout`). Returns `Ok((deleted, switched_live))`.
pub fn delete_profile_and_switch_if_active(
    settings_dir: &Path,
    picked: &PlayProfile,
    options: &mut RetailOptionsProfile,
    skirmish: &mut SessionOptions,
) -> io::Result<(bool, bool)> {
    let was_active =
        resolved_active_profile_id(Some(settings_dir), options).eq_ignore_ascii_case(&picked.id);
    let deleted = delete_profile(settings_dir, &picked.id)?;
    if !deleted {
        return Ok((false, false));
    }
    if was_active {
        let fallback = load_profile(settings_dir, DEFAULT_PROFILE_ID);
        apply_portable_settings(&fallback, options, skirmish);
        options.set_active_profile_id(&fallback.id);
        if let Some(layout) = fallback.hud_layout.as_deref() {
            write_player_hud_layout(settings_dir, Some(layout))?;
        } else if picked.hud_layout.is_some() {
            write_player_hud_layout(settings_dir, None)?;
        }
        commit_options_and_skirmish(settings_dir, options, skirmish)?;
        return Ok((true, true));
    }
    Ok((true, false))
}

/// When the player changes settings through Skirmish Game Options while a
/// writable custom profile (or saved `Default` profile) is active, keep its
/// saved `.veraprofile.json` synchronized with the live values.
pub fn sync_live_edits_into_active_profile(
    settings_dir: &Path,
    options: &RetailOptionsProfile,
    skirmish: &SessionOptions,
) {
    let id = options.active_profile_id();
    if is_built_in_preset_id(id) || !profile_exists_on_disk(settings_dir, id) {
        return;
    }
    let mut current = load_profile(settings_dir, id);
    if current.built_in_preset || !current.id.eq_ignore_ascii_case(id) {
        return;
    }
    let live = capture_portable_settings(options, skirmish);
    if current.settings == live {
        return;
    }
    current.settings = live;
    if let Err(error) = save_profile(settings_dir, &current) {
        log::warn!("Could not sync Play Profile {}: {error}", current.id);
    }
}

/// When the player persists Options (`VERA.INI`) while a writable custom
/// profile (or saved `Default` profile) is active, sync all
/// `RetailOptionsProfile`-backed portable keys into that profile without
/// disturbing its `[Skirmish]` session option keys.
pub fn sync_options_edits_into_active_profile(
    settings_dir: &Path,
    options: &RetailOptionsProfile,
) {
    let id = options.active_profile_id();
    if is_built_in_preset_id(id) || !profile_exists_on_disk(settings_dir, id) {
        return;
    }
    let mut current = load_profile(settings_dir, id);
    if current.built_in_preset || !current.id.eq_ignore_ascii_case(id) {
        return;
    }
    let dummy_skirmish = SessionOptions::default();
    let mut changed = false;
    for spec in SETTING_SPECS {
        if is_skirmish_session_key(spec.key) {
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
    use crate::util::play_profiles::load_profile;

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
    fn switching_profiles_updates_portable_keys_and_preserves_global_settings() {
        let dir = temp_dir("global-isolation");
        let mut options = RetailOptionsProfile::default();
        options.choose_language("de".to_owned());
        options.choose_audio_output("Studio Speakers".to_owned());
        options.choose_display(DisplayTarget::from_ini_value("DISPLAY2"));
        options.remember_online_name("CommanderHalvor");
        options.choose_online_locale(7);
        options.tick_box(C::VSync, false);
        options.tick_box(C::RightClickOrders, true);
        options.set_upgrade_symbols(true);
        let mut skirmish = SessionOptions::default();
        skirmish.tech_level = 8;

        // Seed VERA.INI with machine-local Paths and Hotkeys to prove they stay untouched.
        std::fs::write(
            profile_file::path(&dir),
            b"[Paths]\nGameDir=/games/yr\n[Hotkey]\nStopObject=83\n",
        )
        .unwrap();

        let sandbox = PlayProfile::skirmish_sandbox_preset();
        switch_active_profile(&dir, &sandbox, &mut options, &mut skirmish).unwrap();

        // Portable settings updated to Sandbox preset.
        assert_eq!(options.active_profile_id(), "skirmish-sandbox");
        assert!(skirmish.extra_upgrade_crates);
        assert_eq!(skirmish.upgrade_crate_limit, 64);
        assert_eq!(options.superweapon_limit(), 10);
        assert!(options.terrain_deformation());
        assert!(options.auto_repair());
        assert_eq!(options.health_bars(), HealthBarMode::AlwaysExceptFull);

        // Global machine-local settings completely untouched.
        assert_eq!(options.language(), Some("de"));
        assert_eq!(options.audio_output(), "Studio Speakers");
        assert_eq!(
            *options.display(),
            DisplayTarget::from_ini_value("DISPLAY2")
        );
        assert_eq!(options.online_name(), "CommanderHalvor");
        assert_eq!(options.online_locale(), 7);
        assert!(!options.vsync());

        // VERA.INI preserved [Paths] and [Hotkey] and saved ActiveProfile + [Skirmish].
        let ini_text = std::fs::read_to_string(profile_file::path(&dir)).unwrap();
        assert!(ini_text.contains("GameDir=/games/yr"));
        assert!(ini_text.contains("StopObject=83"));
        assert!(ini_text.contains("ActiveProfile=skirmish-sandbox"));
        assert!(ini_text.contains("UpgradeCrateLimit=64"));
        assert!(ini_text.contains("ExtraUpgradeCrates=yes"));

        // Switching back to Default restores the player's prior Default settings.
        let default = load_profile(&dir, DEFAULT_PROFILE_ID);
        switch_active_profile(&dir, &default, &mut options, &mut skirmish).unwrap();
        assert_eq!(options.active_profile_id(), DEFAULT_PROFILE_ID);
        assert!(options.right_click_orders());
        assert_eq!(skirmish.tech_level, 8);
        assert!(!skirmish.extra_upgrade_crates);
        assert_eq!(options.superweapon_limit(), 0);

        // Re-reading from VERA.INI confirms persistence.
        let reloaded =
            RetailOptionsLoad::from_settings(&dir, &RetailStartupOptions::default())
                .retained_profile;
        assert_eq!(reloaded.active_profile_id(), DEFAULT_PROFILE_ID);
        assert!(reloaded.right_click_orders());
        assert_eq!(reloaded.language(), Some("de"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hud_layout_is_untouched_without_overlay_and_restored_across_layout_profiles() {
        let dir = temp_dir("hud-layout");
        let mut options = RetailOptionsProfile::default();
        let mut skirmish = SessionOptions::default();

        // Player has a hand-edited veraui.ini on Default.
        write_player_hud_layout(&dir, Some("[Custom]\nMyBar=1\n")).unwrap();

        // Switching to Classic YR (which carries no hud_layout) leaves veraui.ini untouched.
        let classic = PlayProfile::classic_yr_preset();
        switch_active_profile(&dir, &classic, &mut options, &mut skirmish).unwrap();
        assert_eq!(
            read_player_hud_layout(&dir).as_deref(),
            Some("[Custom]\nMyBar=1\n")
        );

        // Switch back to Default, then to a custom profile carrying its own HUD layout.
        let default = load_profile(&dir, DEFAULT_PROFILE_ID);
        switch_active_profile(&dir, &default, &mut options, &mut skirmish).unwrap();

        let mut streamer = PlayProfile::default_profile().duplicate_as("Streamer", "streamer".into());
        streamer.hud_layout = Some("[Layout]\nRadar=TopLeft\n".to_owned());
        save_profile(&dir, &streamer).unwrap();

        switch_active_profile(&dir, &streamer, &mut options, &mut skirmish).unwrap();
        assert_eq!(
            read_player_hud_layout(&dir).as_deref(),
            Some("[Layout]\nRadar=TopLeft\n")
        );

        // Switching back to Default restores the snapshotted hand-edited veraui.ini!
        let default_after = load_profile(&dir, DEFAULT_PROFILE_ID);
        switch_active_profile(&dir, &default_after, &mut options, &mut skirmish).unwrap();
        assert_eq!(
            read_player_hud_layout(&dir).as_deref(),
            Some("[Custom]\nMyBar=1\n")
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn editing_built_in_preset_clones_to_editable_custom_profile() {
        let dir = temp_dir("preset-clone");
        let mut options = RetailOptionsProfile::default();
        let mut skirmish = SessionOptions::default();

        let mut classic = PlayProfile::classic_yr_preset();
        classic.set_setting("AutoRepair", SettingValue::Bool(true));
        let cloned =
            save_edited_profile(&dir, &mut classic, true, &mut options, &mut skirmish).unwrap();
        assert!(cloned);
        assert!(!classic.built_in_preset);
        assert_eq!(classic.name, "Classic YR (Custom)");
        assert_eq!(options.active_profile_id(), classic.id);
        assert!(options.auto_repair());
        assert!(options.original_ai());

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
    fn unsaved_default_seeds_live_settings_and_options_edits_sync_active_profile() {
        let dir = temp_dir("default-seed-and-options-sync");
        let mut options = RetailOptionsProfile::default();
        options.tick_box(C::RightClickOrders, true);
        options.set_skirmish_rule_switches(true, true, true);
        let mut skirmish = SessionOptions {
            tech_level: 7,
            extra_upgrade_crates: true,
            upgrade_crate_limit: 16,
            ..SessionOptions::default()
        };

        // Before `default.veraprofile.json` exists, Default reflects live values.
        let listed = list_profiles_with_live(Some(&dir), &options, &skirmish);
        let mut default_profile = listed[0].clone();
        assert_eq!(default_profile.id, DEFAULT_PROFILE_ID);
        assert_eq!(
            default_profile.settings.get("RightClickOrders"),
            Some(&SettingValue::Bool(true))
        );
        assert_eq!(
            default_profile.settings.get("TechLevel"),
            Some(&SettingValue::Int(7))
        );

        // Pinning one control in Customize saves Default without reverting any live setting.
        default_profile
            .visible
            .set_skirmish_control_visible(SkirmishControlKey::AutoRepair, true);
        save_edited_profile(&dir, &mut default_profile, true, &mut options, &mut skirmish).unwrap();
        assert!(options.box_ticked(C::RightClickOrders));
        assert!(options.auto_repair());
        assert_eq!(skirmish.tech_level, 7);
        assert!(skirmish.extra_upgrade_crates);

        // Editing an Option writes through into the saved active profile without clobbering Skirmish keys.
        options.tick_box(C::HdRadar, true);
        sync_options_edits_into_active_profile(&dir, &options);
        let reloaded = load_profile(&dir, DEFAULT_PROFILE_ID);
        assert_eq!(
            reloaded.settings.get("HdRadar"),
            Some(&SettingValue::Bool(true))
        );
        assert_eq!(
            reloaded.settings.get("TechLevel"),
            Some(&SettingValue::Int(7))
        );

        // Deleted ActiveProfile resolves cleanly to Default and never writes a bogus file.
        options.set_active_profile_id("deleted-custom-id");
        assert_eq!(
            resolved_active_profile_id(Some(&dir), &options),
            DEFAULT_PROFILE_ID
        );
        options.tick_box(C::HdRadar, false);
        sync_options_edits_into_active_profile(&dir, &options);
        assert_eq!(
            load_profile(&dir, DEFAULT_PROFILE_ID).settings.get("HdRadar"),
            Some(&SettingValue::Bool(true))
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hud_layout_survives_built_in_preset_and_clears_on_reset_or_delete() {
        let dir = temp_dir("hud-lifecycle");
        let mut options = RetailOptionsProfile::default();
        let mut skirmish = SessionOptions::default();

        // Player has a hand-edited veraui.ini on Default, switches Default -> Classic YR -> Streamer -> Default.
        write_player_hud_layout(&dir, Some("[Custom]\nMyBar=1\n")).unwrap();
        let classic = PlayProfile::classic_yr_preset();
        switch_active_profile(&dir, &classic, &mut options, &mut skirmish).unwrap();
        assert_eq!(
            read_player_hud_layout(&dir).as_deref(),
            Some("[Custom]\nMyBar=1\n")
        );

        let mut streamer = PlayProfile::default_profile().duplicate_as("Streamer", "streamer".into());
        streamer.hud_layout = Some("[Layout]\nRadar=TopLeft\n".to_owned());
        save_profile(&dir, &streamer).unwrap();
        switch_active_profile(&dir, &streamer, &mut options, &mut skirmish).unwrap();
        assert_eq!(
            read_player_hud_layout(&dir).as_deref(),
            Some("[Layout]\nRadar=TopLeft\n")
        );

        // Returning to Default restores the preserved hand-edited veraui.ini.
        let default_after = load_profile(&dir, DEFAULT_PROFILE_ID);
        switch_active_profile(&dir, &default_after, &mut options, &mut skirmish).unwrap();
        assert_eq!(
            read_player_hud_layout(&dir).as_deref(),
            Some("[Custom]\nMyBar=1\n")
        );

        // Reset Default clears veraui.ini when Default owned that HUD layout.
        assert!(reset_default_profile(&dir, &mut options, &mut skirmish).unwrap());
        assert_eq!(read_player_hud_layout(&dir), None);

        // Deleting an active custom profile that owned a HUD layout clears veraui.ini.
        switch_active_profile(&dir, &streamer, &mut options, &mut skirmish).unwrap();
        assert_eq!(
            read_player_hud_layout(&dir).as_deref(),
            Some("[Layout]\nRadar=TopLeft\n")
        );
        let (deleted, switched) =
            delete_profile_and_switch_if_active(&dir, &streamer, &mut options, &mut skirmish)
                .unwrap();
        assert!(deleted && switched);
        assert_eq!(options.active_profile_id(), DEFAULT_PROFILE_ID);
        assert_eq!(read_player_hud_layout(&dir), None);

        // Auto-cloning an inactive built-in preset preserves outgoing writable Default settings.
        options.tick_box(C::RightClickOrders, true);
        let mut preset = PlayProfile::classic_yr_preset();
        preset.set_setting("AutoRepair", SettingValue::Bool(true));
        let cloned =
            save_edited_profile(&dir, &mut preset, false, &mut options, &mut skirmish).unwrap();
        assert!(cloned);
        let preserved_default = load_profile(&dir, DEFAULT_PROFILE_ID);
        assert_eq!(
            preserved_default.settings.get("RightClickOrders"),
            Some(&SettingValue::Bool(true))
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
