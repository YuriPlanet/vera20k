//! Phobos client settings, read from the imported player profile.
//!
//! Phobos reads `RA2MD.INI [Phobos]` directly each launch. VERA imports that
//! file once into `VERA.INI` and keeps it the writable profile, so the same
//! section arrives here from `profile_file`. Only settings that gate a
//! compiled extension live here; retail options keep `options_profile`.

use std::path::Path;

use crate::rules::ini_parser::IniFile;

/// The `[Phobos]` client switches this build reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhobosClientSettings {
    /// `[Phobos] ShowPlacementPreview=`, source default `yes` (b36 key; the
    /// old `ShowBuildingPlacementPreview` is not read).
    pub show_placement_preview: bool,
    /// `[Phobos] DigitalDisplay.Enable=`, default `no`.
    pub digital_display_enabled: bool,
    /// `[Phobos] SuperWeaponSidebar.RequiredSignificance=`, default `0`.
    pub superweapon_sidebar_required_significance: i32,
    /// `[Phobos] ShowFlashOnSelecting=`, default `no`: the client switch for
    /// `[AudioVisual] SelectionFlashDuration`.
    pub show_flash_on_selecting: bool,
    /// `[Phobos] ShowPowerPlantEnhancerRange=`, default `no`: the client switch
    /// for the placement-time enhancer rings; the rules switch must also be on.
    pub show_power_plant_enhancer_range: bool,
    /// `[Phobos] ShowWeedsCounter=`, default `yes` (`Phobos.INI.cpp:110` reads
    /// with `true`; the static initializer at `:71` is overwritten): the
    /// client half of the sidebar weed total.
    pub show_weeds_counter: bool,
    /// `[Phobos] TypeSelectUseIFVMode=`, default `yes`: the client half of the
    /// per-mode IFV type selection. `[General] TypeSelectUseIFVMode` must also
    /// be on for an unlabelled mode to become its own group.
    pub type_select_use_ifv_mode: bool,
    /// `[Phobos] HideLaserTrailEffects=`, default `no`: the client switch that
    /// hides LaserTrail types with `IsHideable=yes`. Phobos reads it at launch
    /// in `OptionsClass_LoadSettings` (`Phobos.INI.cpp:124`, section `Phobos`,
    /// exact-case key, default false; the static `true` at `:71` is overwritten
    /// before use). `LaserTrailClass::Update` returns early for hidden trails.
    pub hide_laser_trail_effects: bool,
    /// `[Phobos] PriorityDeployFiltering=`, default `yes`
    /// (`Phobos.INI.cpp:46`, read `:94`): enables the deploy filter's
    /// `HighDeployPriority` / `LowDeployPriority` rank rules. The per-type
    /// `DeployForbidTypes` list is applied independently of this switch.
    pub priority_deploy_filtering: bool,
}

impl Default for PhobosClientSettings {
    /// The source defaults, also used when there is no readable profile and by
    /// sealed captures.
    fn default() -> Self {
        Self {
            show_placement_preview: true,
            digital_display_enabled: false,
            superweapon_sidebar_required_significance: 0,
            show_flash_on_selecting: false,
            show_power_plant_enhancer_range: false,
            show_weeds_counter: true,
            type_select_use_ifv_mode: true,
            hide_laser_trail_effects: false,
            priority_deploy_filtering: true,
        }
    }
}

/// Read the switches from the profile in `settings_dir`.
pub fn read(settings_dir: &Path) -> PhobosClientSettings {
    let defaults = PhobosClientSettings::default();
    let path = super::profile_file::path(settings_dir);
    let Ok(bytes) = std::fs::read(&path) else {
        return defaults;
    };
    let Ok(ini) = IniFile::from_bytes(&bytes) else {
        log::warn!("Could not parse {} for Phobos settings", path.display());
        return defaults;
    };
    let Some(section) = ini.section("Phobos") else {
        return defaults;
    };
    PhobosClientSettings {
        show_placement_preview: section
            .read_bool("ShowPlacementPreview", defaults.show_placement_preview),
        digital_display_enabled: section
            .read_bool("DigitalDisplay.Enable", defaults.digital_display_enabled),
        superweapon_sidebar_required_significance: section.read_int(
            "SuperWeaponSidebar.RequiredSignificance",
            defaults.superweapon_sidebar_required_significance,
        ),
        show_flash_on_selecting: section
            .read_bool("ShowFlashOnSelecting", defaults.show_flash_on_selecting),
        show_power_plant_enhancer_range: section.read_bool(
            "ShowPowerPlantEnhancerRange",
            defaults.show_power_plant_enhancer_range,
        ),
        show_weeds_counter: section.read_bool("ShowWeedsCounter", defaults.show_weeds_counter),
        type_select_use_ifv_mode: section
            .read_bool("TypeSelectUseIFVMode", defaults.type_select_use_ifv_mode),
        hide_laser_trail_effects: section
            .read_bool("HideLaserTrailEffects", defaults.hide_laser_trail_effects),
        priority_deploy_filtering: section.read_bool(
            "PriorityDeployFiltering",
            defaults.priority_deploy_filtering,
        ),
    }
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;

    static NEXT_PROFILE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    fn profile_with(section: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "vera-phobos-settings-{}-{}",
            std::process::id(),
            NEXT_PROFILE.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("VERA.INI"), section).unwrap();
        dir
    }

    #[test]
    fn missing_profile_or_section_keeps_the_source_defaults() {
        let missing = std::env::temp_dir().join("vera-phobos-settings-missing");
        assert_eq!(read(&missing), PhobosClientSettings::default());
        let dir = profile_with("[Options]\nGameSpeed=1\n");
        assert_eq!(read(&dir), PhobosClientSettings::default());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn hide_laser_trail_effects_defaults_no_and_reads_phobos_bool_values() {
        let dir = profile_with("[Phobos]\nHideLaserTrailEffects=yes\n");
        assert!(read(&dir).hide_laser_trail_effects);
        std::fs::remove_dir_all(dir).unwrap();

        let dir = profile_with("[Phobos]\nHideLaserTrailEffects=NO\n");
        assert!(!read(&dir).hide_laser_trail_effects);
        std::fs::remove_dir_all(dir).unwrap();

        // Phobos `ReadBool` is first-letter based; an unset key or an
        // unparseable value keeps the source default (false).
        let dir = profile_with("[Phobos]\nHideLaserTrailEffects=maybe\n");
        assert!(!read(&dir).hide_laser_trail_effects);
        std::fs::remove_dir_all(dir).unwrap();

        // Section and key names are exact-case in the native reader.
        let dir = profile_with("[Phobos]\nhidelasertraileffects=yes\n");
        assert!(!read(&dir).hide_laser_trail_effects);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn type_select_use_ifv_mode_defaults_yes_and_reads_both_values() {
        let dir = profile_with("[Phobos]\nTypeSelectUseIFVMode=no\n");
        assert!(!read(&dir).type_select_use_ifv_mode);
        std::fs::remove_dir_all(dir).unwrap();

        let dir = profile_with("[Phobos]\nTypeSelectUseIFVMode=yes\n");
        assert!(read(&dir).type_select_use_ifv_mode);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
