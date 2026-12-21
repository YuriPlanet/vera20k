//! Loading screen progress state, cadence, color resolution, and native screen
//! presentation data (`Layer::Pages`).

use crate::app::loading::campaign_presentation::CampaignLoadingPresentation;
use crate::app::loading::composition::LoadingCompositionSnapshot;
use crate::app::loading::progress_row::LoadingProgressRowSnapshot;
use crate::assets::pal_file::Color;
use crate::render::loading_screen_chrome::{LoadingArtVariant, LoadingScreenAtlas};
use crate::rules::color_scheme::{
    ColorSchemeEntry, hsv_to_rgb, scheme_entry_by_name, scheme_hsv_by_entry,
};
use crate::rules::house_colors::{HouseColorIndex, HouseColorRamps};
use crate::skirmish_launch::LaunchCountry;

pub const STANDARD_SKIRMISH_PROGRESS_MAX: f64 = 100.0;
pub const PROGRESS_PERCENT_SCALE: f64 = 0.01;
pub const PERCENT_DISPLAY_SCALE: f64 = 100.0;
pub const FTOL_EPSILON: f64 = 0.000_001;

/// Static loading colors used only when rules `[Colors]` are unavailable
/// (missing assets / headless); replaced by `resolve_player_colors` once rules
/// load.
pub const FALLBACK_BACKING_RGB: [f32; 3] = [0.22, 0.22, 0.22];
pub const FALLBACK_PROGRESS_RAMP: [Color; 16] = [Color::rgb(180, 180, 180); 16];

#[derive(Debug, Clone, PartialEq)]
pub struct LoadingProgressState {
    max_value: f64,
    current_value: f64,
}

impl LoadingProgressState {
    pub fn standard_skirmish() -> Self {
        Self {
            max_value: STANDARD_SKIRMISH_PROGRESS_MAX,
            current_value: 0.0,
        }
    }

    pub fn current_value(&self) -> f64 {
        self.current_value
    }

    pub fn current_percent(&self) -> f64 {
        self.current_value / self.max_value * PERCENT_DISPLAY_SCALE
    }

    /// Apply monotonic loading milestone gate and clamp above max.
    pub fn advance_progress(&mut self, percent: u32) -> bool {
        let requested = f64::from(percent);
        if self.current_percent() >= requested {
            return false;
        }

        self.set_percent(requested)
    }

    pub fn set_percent(&mut self, percent: f64) -> bool {
        let mut new_value = self.max_value * PROGRESS_PERCENT_SCALE * percent;
        if new_value > self.max_value {
            new_value = self.max_value;
        }
        if self.current_value == new_value {
            return false;
        }
        self.current_value = new_value;
        true
    }

    pub fn fill_width_gamemd_ftol_positive_domain(&self, frame0_width: u32) -> u32 {
        if self.current_value <= 0.0 {
            return 0;
        }
        gamemd_ftol_positive_domain(f64::from(frame0_width) * self.current_value / self.max_value)
            .max(0) as u32
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeLoadingProgressCadence {
    SelectedMap,
    RandomMapHalved,
}

impl NativeLoadingProgressCadence {
    pub fn for_selected_map_file(selected_map_file: &str) -> Self {
        if crate::map::rmg::is_seed_selection(selected_map_file) {
            Self::RandomMapHalved
        } else {
            Self::SelectedMap
        }
    }

    pub fn effective_percent(self, raw_percent: u32) -> u32 {
        match self {
            Self::SelectedMap => raw_percent,
            Self::RandomMapHalved => raw_percent / 2,
        }
    }

    pub fn terminal_raw_percent(self) -> u32 {
        match self {
            Self::SelectedMap => 100,
            Self::RandomMapHalved => 200,
        }
    }

    pub fn prepares_scenario_before_first_frame(self) -> bool {
        match self {
            Self::SelectedMap | Self::RandomMapHalved => true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeLoadingArt {
    StockOffline(Option<LoadingArtVariant>),
    Campaign,
}

/// Early country loading palette and text color observation captured before
/// full scenario initialization.
pub struct EarlyCountryLoading {
    pub country: crate::rules::ruleset::CountryIdx,
    pub palette_name: String,
    pub palette: Option<crate::assets::pal_file::Palette>,
    pub text_rgb: Option<[f32; 3]>,
}

pub struct NativeLoadingScreenState {
    pub variant: NativeLoadingArt,
    pub local_side_index: i32,
    pub early_country_loading: Option<EarlyCountryLoading>,
    pub late_country_loading: Option<crate::rules::country_loading::AresCountryLoading>,
    pub color_index: HouseColorIndex,
    pub backing_rgb: [f32; 3],
    pub text_rgb: [f32; 3],
    pub progress_ramp: [Color; 16],
    pub progress: LoadingProgressState,
    pub progress_row: LoadingProgressRowSnapshot,
    pub atlas: Option<LoadingScreenAtlas>,
    pub composition: Option<LoadingCompositionSnapshot>,
    pub campaign_presentation: Option<CampaignLoadingPresentation>,
    pub campaign_names: Option<crate::rules::campaign_loading::CampaignScenarioNames>,
    pub runtime_color_scheme_count: usize,
    pub progress_cadence: NativeLoadingProgressCadence,
}

/// Whether campaign loading draws a blank frame: the mission names no picture,
/// as in the original, or the atlas could not be built (the shared bar or
/// palettes are missing, or the art exceeds the GPU's texture limit). A named
/// picture that is merely absent keeps its atlas. Loading proceeds either way.
fn campaign_chrome_suppressed(background_name: Option<&str>, atlas_present: bool) -> bool {
    background_name.is_some_and(|name| name.is_empty() || !atlas_present)
}

impl NativeLoadingScreenState {
    pub fn standard_skirmish(
        variant: Option<LoadingArtVariant>,
        local_side_index: i32,
        color_index: HouseColorIndex,
        progress_row: LoadingProgressRowSnapshot,
        progress_cadence: NativeLoadingProgressCadence,
    ) -> Self {
        Self {
            variant: NativeLoadingArt::StockOffline(variant),
            local_side_index,
            early_country_loading: None,
            late_country_loading: None,
            color_index,
            backing_rgb: FALLBACK_BACKING_RGB,
            text_rgb: [1.0, 1.0, 1.0],
            progress_ramp: FALLBACK_PROGRESS_RAMP,
            progress: LoadingProgressState::standard_skirmish(),
            progress_row,
            atlas: None,
            composition: None,
            campaign_presentation: None,
            campaign_names: None,
            runtime_color_scheme_count: 0,
            progress_cadence,
        }
    }

    pub fn campaign(cd: i32) -> Self {
        Self {
            variant: NativeLoadingArt::Campaign,
            local_side_index: cd,
            early_country_loading: None,
            late_country_loading: None,
            color_index: HouseColorIndex(0),
            backing_rgb: FALLBACK_BACKING_RGB,
            text_rgb: [1.0; 3],
            progress_ramp: FALLBACK_PROGRESS_RAMP,
            progress: LoadingProgressState::standard_skirmish(),
            progress_row: LoadingProgressRowSnapshot::default(),
            atlas: None,
            composition: None,
            campaign_presentation: None,
            campaign_names: None,
            runtime_color_scheme_count: 0,
            progress_cadence: NativeLoadingProgressCadence::SelectedMap,
        }
    }

    pub fn suppresses_chrome(&self) -> bool {
        campaign_chrome_suppressed(
            self.campaign_presentation
                .as_ref()
                .map(|presentation| presentation.background_name.as_str()),
            self.atlas.is_some(),
        )
    }

    /// Resolve backing fill, text color, and progress ramp from rules `[Colors]`.
    pub fn resolve_player_colors(
        &mut self,
        schemes: &[ColorSchemeEntry],
        ramps: &HouseColorRamps,
    ) {
        self.runtime_color_scheme_count = schemes.len() * 2;
        let entry = self.color_index.0 as usize;
        if let Some(hsv) = scheme_hsv_by_entry(schemes, entry) {
            self.backing_rgb = normalize_rgb(hsv_to_rgb(hsv));
        }
        let text_scheme =
            if self.variant == NativeLoadingArt::StockOffline(Some(LoadingArtVariant::Observer)) {
                "LightGrey"
            } else if self.local_side_index == 0 {
                "AlliedLoad"
            } else {
                "SovietLoad"
            };
        if let Some(entry) = scheme_entry_by_name(schemes, text_scheme)
            && let Some(hsv) = scheme_hsv_by_entry(schemes, entry)
        {
            self.text_rgb = normalize_rgb(hsv_to_rgb(hsv));
        } else {
            log::warn!("Missing loading text color scheme {text_scheme}; using white");
        }
        if let Some(text_rgb) = self
            .early_country_loading
            .as_ref()
            .and_then(|early| early.text_rgb)
        {
            self.text_rgb = text_rgb;
        }
        self.progress_ramp = *ramps.ramp(self.color_index);
        for row in &mut self.progress_row.participants {
            if let Some(hsv) = scheme_hsv_by_entry(schemes, usize::from(row.color_index.0)) {
                row.backing_rgb = normalize_rgb(hsv_to_rgb(hsv));
            }
            row.ramp = *ramps.ramp(row.color_index);
        }
    }
}

#[cfg(all(test, tests_app_frontend_pages))]
mod tests {
    use super::campaign_chrome_suppressed;

    #[test]
    fn unusable_campaign_art_suppresses_chrome_without_stopping_loading() {
        assert!(campaign_chrome_suppressed(Some("LS800A01.SHP"), false));
        assert!(campaign_chrome_suppressed(Some(""), true));
        assert!(!campaign_chrome_suppressed(Some("LS800A01.SHP"), true));
        assert!(!campaign_chrome_suppressed(None, false));
    }
}

pub fn loading_art_variant_from_launch_country(
    country: LaunchCountry,
) -> Option<LoadingArtVariant> {
    Some(match country.raw_index() {
        0 => LoadingArtVariant::Americans,
        1 => LoadingArtVariant::Alliance,
        2 => LoadingArtVariant::French,
        3 => LoadingArtVariant::Germans,
        4 => LoadingArtVariant::British,
        5 => LoadingArtVariant::Africans,
        6 => LoadingArtVariant::Arabs,
        7 => LoadingArtVariant::Confederation,
        8 => LoadingArtVariant::Russians,
        9 => LoadingArtVariant::Yuri,
        _ => return None,
    })
}

/// Normalize an 8-bit RGB triple to 0..1.
pub fn normalize_rgb(rgb: [u8; 3]) -> [f32; 3] {
    [
        rgb[0] as f32 / 255.0,
        rgb[1] as f32 / 255.0,
        rgb[2] as f32 / 255.0,
    ]
}

pub fn gamemd_ftol_positive_domain(value: f64) -> i32 {
    debug_assert!(value >= 0.0);
    let nearest = value.round();
    if (value - nearest).abs() <= FTOL_EPSILON {
        return nearest as i32;
    }

    value as i32
}
