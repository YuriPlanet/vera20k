//! Scenario session substrate — the launch descriptor the app layer feeds the
//! sim exactly once at construction.
//!
//! Mirrors the original engine fixing one per-match RNG seed before any
//! setup-phase draw, then seeding the scenario and main streams identically.
//! Initialization flows app→sim. Scene retirement returns live ambient Rules
//! writes to the process owner before its next scenario read.

use std::collections::BTreeMap;
use std::hash::Hash;

use crate::rules::rule_policy::{BootstrapRuleProfile, RulePolicy};
use crate::sim::control_authority::{
    ControlAuthority, ControlGrant, ControlGrantError, ControlScope,
};
use crate::sim::game_options::GameOptions;
use crate::sim::house_state::HouseDifficulty;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::timer::CdTimer;
use crate::util::native_x87::{MaskedX87Chop53, NativeF32Bits, NativeF64Bits};

#[path = "scenario_countdown.rs"]
mod countdown;
pub(crate) use countdown::ScenarioTimerAction;

/// NukeLevel (`ScenarioClass+0x3574`): Set_Defaults stores 100 (`0x00683920`,
/// the binary's only store to it) and no INI key reads it.
pub const NUKE_LEVEL_UNITS: i32 = 100;

/// ScenarioClass Set_Defaults68375F..68378E anchors both map-regrowth
/// timers at the current frame, zero on a fresh start, with zero duration.
const fn initial_map_regrowth_timer() -> CdTimer {
    CdTimer::started(0, 0)
}

/// `ScenarioClass::Set_Defaults @ 0x00683610` stores true.
const fn tiberium_death_to_visceroid_default() -> bool {
    true
}

/// One map-authored global lighting profile in the native integer scales.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ScenarioLightProfileUnits {
    /// Ambient/R/G/B are percentages scaled by 100 at parse time.
    pub ambient_percent: i32,
    pub red_percent: i32,
    pub green_percent: i32,
    pub blue_percent: i32,
    /// Ground/Level use ScenarioClass's 1000-based INI conversion scale.
    /// Native reset values remain 50/8 (006838F7/00683901), not .20/.032.
    pub ground_units: i32,
    pub level_units: i32,
}

impl ScenarioLightProfileUnits {
    pub const fn normal_default() -> Self {
        Self {
            ambient_percent: 100,
            red_percent: 100,
            green_percent: 100,
            blue_percent: 100,
            ground_units: 50,
            level_units: 8,
        }
    }

    pub const fn ion_default() -> Self {
        Self {
            ambient_percent: 87,
            red_percent: 30,
            green_percent: 40,
            blue_percent: 75,
            ground_units: 0,
            level_units: 0,
        }
    }

    /// `ScenarioClass::Set_Defaults @ 0x00683610` (`0x00683991..
    /// 0x006839B7`).
    pub const fn dominator_default() -> Self {
        Self {
            ambient_percent: 150,
            red_percent: 85,
            green_percent: 20,
            blue_percent: 30,
            ground_units: 0,
            level_units: 0,
        }
    }

    /// The nuke flash's profile (`ScenarioClass+0x3560..+0x3574`): only
    /// `Set_Defaults` writes it (Ambient 200, RGB 175/150/125 at
    /// `0x0068396D..0x00683987`, Ground and Level 100 at `0x0068391A`/
    /// `0x00683920`), and no INI key reads it.
    pub const fn nuke() -> Self {
        Self {
            ambient_percent: 200,
            red_percent: 175,
            green_percent: 150,
            blue_percent: 125,
            ground_units: 100,
            level_units: NUKE_LEVEL_UNITS,
        }
    }

    /// The RGB `ScenarioClass::UpdateLighting @ 0x0053C280` hands
    /// RecalcLighting for an alternate profile: each percentage times 10.
    pub fn alternate_rgb(&self) -> [i32; 3] {
        [self.red_percent, self.green_percent, self.blue_percent].map(|v| v.wrapping_mul(10))
    }
}

impl From<crate::map::lighting::LightingProfileUnits> for ScenarioLightProfileUnits {
    fn from(units: crate::map::lighting::LightingProfileUnits) -> Self {
        Self {
            ambient_percent: units.ambient_percent,
            red_percent: units.red_percent,
            green_percent: units.green_percent,
            blue_percent: units.blue_percent,
            ground_units: units.ground_units,
            level_units: units.level_units,
        }
    }
}

impl From<ScenarioLightProfileUnits> for crate::map::lighting::LightingProfileUnits {
    fn from(units: ScenarioLightProfileUnits) -> Self {
        Self {
            ambient_percent: units.ambient_percent,
            red_percent: units.red_percent,
            green_percent: units.green_percent,
            blue_percent: units.blue_percent,
            ground_units: units.ground_units,
            level_units: units.level_units,
        }
    }
}

impl Default for ScenarioLightProfileUnits {
    fn default() -> Self {
        Self::normal_default()
    }
}

/// Which RGB/Ground/Level tuple supplies the current global view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ScenarioLightingProfile {
    Normal,
    Ion,
    Dominator,
    /// [`ScenarioLightProfileUnits::nuke`], while the nuke flash fades in.
    Nuke,
}

/// The nuke's screen flash: its status (`0x00A9FABC`) and timer (start
/// `0x00827FC8`, duration `0x00827FCC`). `SuperWeaponEffects::ResetAll @
/// 0x00539760` leaves it off with a stopped (-1) timer. Native keeps it among
/// the superweapon effects' globals; VERA keeps it with the lighting, its only
/// consumer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
struct NukeFlash {
    status: NukeFlashStatus,
    start: i32,
    duration: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
enum NukeFlashStatus {
    Off,
    /// 1: `NukeFlash::IsFadingIn @ 0x0053A110`.
    FadingIn,
    /// 2: `NukeFlash::IsFadingOut @ 0x0053A120`.
    FadingOut,
}

impl NukeFlash {
    const OFF: Self = Self {
        status: NukeFlashStatus::Off,
        start: -1,
        duration: -1,
    };

    /// The timer test of `LightningStorm::Process`'s head (`0x0053A6D1..
    /// 0x0053A6EA`): a running timer whose start plus duration (wrapping) is
    /// less than the frame (signed). Installed Ares's rewrite of that head
    /// (`10037330`, hook `0x53A6CF`) runs only a nonnegative duration, so a
    /// `NukeFlash.Duration` below -1 never ends the flash there.
    fn ran_out(&self, frame: i32) -> bool {
        // Ares' test runs in every game: without Ares the duration is only
        // -1, 15 or 30, where it is stock's `!= -1`; another one comes only
        // from Ares' impact hook (`start_nuke_flash_for`).
        let running = self.duration >= 0;
        running && self.start.wrapping_add(self.duration) < frame
    }
}

/// Persistent ScenarioClass-style authority for global lighting transitions.
///
/// The per-cell grid remains an app-derived cache. Only the profile inputs,
/// mutable scalar/target, live ambient inputs, selection and signed frame timer
/// belong to lockstep.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ScenarioLightingState {
    normal: ScenarioLightProfileUnits,
    ion: ScenarioLightProfileUnits,
    /// `Dominator*=` (`ScenarioClass+0x357C..+0x3590`).
    dominator: ScenarioLightProfileUnits,
    /// `DominatorAmbientChangeRate=` (`+0x3594`): the fade interval while
    /// the Psychic Dominator is active.
    dominator_change_rate: i32,
    current_ambient: i32,
    target_ambient: i32,
    /// The profile the last `UpdateLighting` selected: its ambient is the
    /// target and its RGB the alternate tint.
    selected_profile: ScenarioLightingProfile,
    transition_timer: CdTimer,
    /// `NukeAmbientChangeRate=` (`+0x3578`): the fade interval while the
    /// nuke flash runs.
    nuke_change_rate: i32,
    nuke_flash: NukeFlash,
    /// Live Rules+1668/+1670 writes from Execute72/71. The immutable RuleSet
    /// supplies untouched inputs; retirement returns writes to the process
    /// Rules owner before its next prefix/read/reset sequence.
    ambient_change_overrides: [Option<NativeF64Bits>; 2],
    /// Ares UpdateLightingColor's `Light.Ambient`/`.Red`/`.Green`/`.Blue`
    /// over the selected profile (SWTypeExt of the active superweapon), set
    /// by [`Self::select_ares`]; `None` after a stock [`Self::select`].
    #[serde(default)]
    ares_light: Option<[Option<i32>; 4]>,
}

impl ScenarioLightingState {
    pub const fn normal(&self) -> ScenarioLightProfileUnits {
        self.normal
    }

    pub const fn ion(&self) -> ScenarioLightProfileUnits {
        self.ion
    }

    pub const fn dominator(&self) -> ScenarioLightProfileUnits {
        self.dominator
    }

    pub const fn dominator_change_rate(&self) -> i32 {
        self.dominator_change_rate
    }

    pub const fn current_ambient(&self) -> i32 {
        self.current_ambient
    }

    pub const fn target_ambient(&self) -> i32 {
        self.target_ambient
    }

    pub const fn selected_profile(&self) -> ScenarioLightingProfile {
        self.selected_profile
    }

    pub const fn transition_timer(&self) -> &CdTimer {
        &self.transition_timer
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_current_ambient_for_test(&mut self, value: i32) {
        self.current_ambient = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_target_ambient_for_test(&mut self, value: i32) {
        self.target_ambient = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_selected_profile_for_test(&mut self, value: ScenarioLightingProfile) {
        self.selected_profile = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_transition_timer_for_test(&mut self, value: CdTimer) {
        self.transition_timer = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_normal_for_test(&mut self, value: ScenarioLightProfileUnits) {
        self.normal = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn normal_mut_for_test(&mut self) -> &mut ScenarioLightProfileUnits {
        &mut self.normal
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn ion_mut_for_test(&mut self) -> &mut ScenarioLightProfileUnits {
        &mut self.ion
    }

    /// Construct a tick-zero scenario from its map-authored profiles.
    pub const fn new(
        normal: ScenarioLightProfileUnits,
        ion: ScenarioLightProfileUnits,
        dominator: ScenarioLightProfileUnits,
        dominator_change_rate: i32,
        nuke_change_rate: i32,
    ) -> Self {
        Self {
            current_ambient: normal.ambient_percent,
            target_ambient: normal.ambient_percent,
            normal,
            ion,
            dominator,
            dominator_change_rate,
            selected_profile: ScenarioLightingProfile::Normal,
            // Scenario construction starts this zero-duration timer at frame 0;
            // it is immediately due without using CdTimer's paused sentinel.
            transition_timer: CdTimer::started(0, 0),
            nuke_change_rate,
            nuke_flash: NukeFlash::OFF,
            ambient_change_overrides: [None; 2],
            ares_light: None,
        }
    }

    /// The scenario's lighting as the map's `[Lighting]` section sets it.
    pub fn from_map(profiles: &crate::map::lighting::ParsedLightingProfiles) -> Self {
        Self::new(
            profiles.normal.into(),
            profiles.ion.into(),
            profiles.dominator.into(),
            profiles.dominator_change_rate,
            profiles.nuke_change_rate,
        )
    }

    /// InitMap's direct writes (0059A54E/565/592/5BF/5EC), after synthetic
    /// Full_Init and before generated constructors. Keep current/target ambient,
    /// Ground, alternate profiles and transition state from that earlier phase.
    pub(crate) fn install_generated_lighting(
        &mut self,
        value: crate::map::construction_trace::GeneratedLightingOverride,
    ) {
        self.normal.ambient_percent = value.ambient_percent;
        [
            self.normal.red_percent,
            self.normal.green_percent,
            self.normal.blue_percent,
        ] = value.rgb_percent;
        self.normal.level_units = value.level_units;
    }

    pub fn profile(&self, profile: ScenarioLightingProfile) -> ScenarioLightProfileUnits {
        match profile {
            ScenarioLightingProfile::Normal => self.normal,
            ScenarioLightingProfile::Ion => self.ion,
            ScenarioLightingProfile::Dominator => self.dominator,
            ScenarioLightingProfile::Nuke => ScenarioLightProfileUnits::nuke(),
        }
    }

    pub fn nuke_change_rate(&self) -> i32 {
        self.nuke_change_rate
    }

    /// `ScreenNukeFlash @ 0x0053AB70`, from a `NUKE` warhead's impact: the
    /// flash fades in for 30 frames (`0x0053AB81..0x0053AB95`), the ambient
    /// fade timer restarts with duration 1 (`0x0053AB9A..0x0053ABAD`), and the
    /// target and tint become the nuke's (`+0x3530 = +0x3560`, RecalcLighting
    /// with its RGB times 10 and 1): [`Self::select`] of
    /// [`ScenarioLightingProfile::Nuke`]. The caller publishes the relight.
    pub(crate) fn start_nuke_flash(&mut self, frame: i32) {
        self.start_nuke_flash_for(frame, 30);
    }

    /// [`Self::start_nuke_flash`] fading in for `duration` frames: Ares's
    /// impact hook (467E59, 10036960) writes the status, start and duration
    /// itself.
    pub(crate) fn start_nuke_flash_for(&mut self, frame: i32, duration: i32) {
        self.nuke_flash = NukeFlash {
            status: NukeFlashStatus::FadingIn,
            start: frame,
            duration,
        };
        self.transition_timer.start(frame, 1);
        self.select(ScenarioLightingProfile::Nuke);
    }

    /// The flash's step at the head of `LightningStorm::Process @
    /// 0x0053A6C0` (`..0x0053A742`): once its timer runs out a fading-in
    /// flash fades out for 15 frames, and the caller runs UpdateLighting
    /// (`0x0053A705`, true here); a fading-out one goes off without a relight
    /// (`0x0053A738`).
    pub(crate) fn step_nuke_flash(&mut self, frame: i32) -> bool {
        if !self.nuke_flash.ran_out(frame) {
            return false;
        }
        match self.nuke_flash.status {
            NukeFlashStatus::FadingIn => {
                self.nuke_flash = NukeFlash {
                    status: NukeFlashStatus::FadingOut,
                    start: frame,
                    duration: 15,
                };
                true
            }
            NukeFlashStatus::FadingOut => {
                self.nuke_flash.status = NukeFlashStatus::Off;
                false
            }
            NukeFlashStatus::Off => false,
        }
    }

    /// `NukeFlash::IsFadingIn @ 0x0053A110`: UpdateLighting's and a cell
    /// relight's nuke arm.
    pub fn nuke_flash_fading_in(&self) -> bool {
        self.nuke_flash.status == NukeFlashStatus::FadingIn
    }

    /// Fading in or out (`0x0053A110`, `0x0053A120`): the ambient fade's
    /// `NukeAmbientChangeRate=` arm.
    pub fn nuke_flash_running(&self) -> bool {
        self.nuke_flash.status != NukeFlashStatus::Off
    }

    /// The flash as a test row sets it: status 0, 1 or 2 with its timer.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_nuke_flash_for_test(&mut self, status: i32, start: i32, duration: i32) {
        let status = match status {
            0 => NukeFlashStatus::Off,
            1 => NukeFlashStatus::FadingIn,
            2 => NukeFlashStatus::FadingOut,
            other => panic!("nuke flash status {other}"),
        };
        self.nuke_flash = NukeFlash {
            status,
            start,
            duration,
        };
    }

    /// The flash's status (0, 1 or 2) and timer, as native stores them.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn nuke_flash_for_test(&self) -> (i32, i32, i32) {
        let status = match self.nuke_flash.status {
            NukeFlashStatus::Off => 0,
            NukeFlashStatus::FadingIn => 1,
            NukeFlashStatus::FadingOut => 2,
        };
        (status, self.nuke_flash.start, self.nuke_flash.duration)
    }

    /// The Level a full cell relight's top scalar multiplies by the cell's
    /// height under `profile` (`CellClass::ProcessColourComponents @
    /// 0x00484180`): the profile's own, but [`NUKE_LEVEL_UNITS`] in the
    /// Dominator arm (`0x004844DB`), whose bottom reads `DominatorLevel=`.
    pub fn relight_top_level(&self, profile: ScenarioLightingProfile) -> i32 {
        match profile {
            ScenarioLightingProfile::Dominator => NUKE_LEVEL_UNITS,
            other => self.profile(other).level_units,
        }
    }

    /// `ScenarioClass::UpdateLighting @ 0x0053C280`'s writes for `profile`:
    /// the ambient target (`+0x3530`) becomes its ambient. RecalcLighting's
    /// RGB is [`Self::alternate_rgb`].
    #[inline]
    pub fn select(&mut self, profile: ScenarioLightingProfile) {
        self.selected_profile = profile;
        self.target_ambient = self.profile(profile).ambient_percent;
        self.ares_light = None;
    }

    /// Ares SWTypeExt::GetLightingColor (hook 53C280, 10037B50) for a special
    /// `profile` whose superweapon type has `light`: `Light.Enabled=no`
    /// leaves no value, so the default lighting returns (the target is the
    /// normal ambient, RecalcLighting restores); otherwise the type's set,
    /// nonnegative overrides replace the profile's ambient (x1) and RGB
    /// (x10 in RecalcLighting).
    pub(crate) fn select_ares(
        &mut self,
        profile: ScenarioLightingProfile,
        light: Option<crate::rules::superweapon_type::AresSuperWeaponLighting>,
    ) {
        match light {
            Some(light) if !light.enabled() => self.select(ScenarioLightingProfile::Normal),
            Some(light) => {
                self.select(profile);
                let overrides = light.overrides();
                if let Some(ambient) = overrides[0] {
                    self.target_ambient = ambient;
                }
                self.ares_light = Some(overrides);
            }
            None => self.select(profile),
        }
    }

    /// Execute1426E2E60 /1436E2EB0 /1446E2F00 retains the raw signed
    /// percentage at3534/3538/353C. RecalcLighting takes all three normal
    /// percentages times10 with32-bit wrapping, independently of the selected
    /// alternate profile. Original Steam gamemd;30 executed
    /// controls cover the reader, call arguments and post-call field stores.
    pub(crate) fn retint_normal_component(&mut self, component: usize, value: i32) -> [i32; 3] {
        match component {
            0 => self.normal.red_percent = value,
            1 => self.normal.green_percent = value,
            2 => self.normal.blue_percent = value,
            _ => unreachable!("RGB component comes from action142..=144"),
        }
        self.normal.alternate_rgb()
    }

    /// Execute73 inline6DF292..6DF2D1 writes the ordinary ambient even
    /// during a storm, but changes the current target only outside a raging
    /// storm. This does not select a profile or restart/advance the fade.
    /// Original: trigger_map_lighting.json ambient_controls (+meta).
    pub(crate) fn set_ambient_light(&mut self, value: i32, storm_active: bool) {
        self.normal.ambient_percent = value;
        if !storm_active {
            self.target_ambient = value;
        }
    }

    /// Execute71@6DF250 and72@6DF271 load +90 as binary32, not as an
    /// integer value, and store binary64 to Rules+1670/+1668. The existing
    /// integer action reader remains authoritative. No timer/RNG/detach or
    /// immediate relight occurs. Steam gamemd, original
    /// constructor/read/Execute and Logic controls in the nearby tests.
    pub(crate) fn set_ambient_change_input(&mut self, rate: bool, bits: i32) {
        self.ambient_change_overrides[usize::from(!rate)] =
            Some(MaskedX87Chop53::store_f64_masked_chop(
                MaskedX87Chop53::load_f32(NativeF32Bits::from_bits(bits as u32)),
            ));
    }

    /// Alternate intervals still use the normal rate's zero gate and this
    /// shared step, as Logic55B351/55B447 require.
    pub(crate) fn ambient_change_terms(
        &self,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> (bool, i32, i32) {
        let [rate, step] = self.ambient_change_overrides;
        if rate.is_none() && step.is_none() {
            return (
                rules.general.ambient_change_rate_nonzero,
                rules.general.ambient_change_interval_frames,
                rules.general.ambient_change_step,
            );
        }
        let (nonzero, interval, delta) = crate::rules::ruleset::ambient_change_terms(
            f64::from_bits(rate.unwrap_or(NativeF64Bits::POSITIVE_ZERO).bits()),
            f64::from_bits(step.unwrap_or(NativeF64Bits::POSITIVE_ZERO).bits()),
        );
        (
            rate.map_or(rules.general.ambient_change_rate_nonzero, |_| nonzero),
            rate.map_or(rules.general.ambient_change_interval_frames, |_| interval),
            step.map_or(rules.general.ambient_change_step, |_| delta),
        )
    }

    /// Return live Rules scalar writes only once the outgoing scene has
    /// stopped. Unlike TechnoTypes these survive the native Type reset.
    pub fn retire_ambient_change_inputs(&mut self) -> [Option<NativeF64Bits>; 2] {
        std::mem::take(&mut self.ambient_change_overrides)
    }

    /// RecalcLighting's RGB for the selected profile (`0x0053AD00`): the
    /// alternate profile's percentages times 10, none for the ordinary one
    /// (`-1, -1, -1`).
    pub fn alternate_rgb(&self) -> Option<[i32; 3]> {
        (self.selected_profile != ScenarioLightingProfile::Normal).then(|| {
            let mut rgb = self.profile(self.selected_profile).alternate_rgb();
            if let Some([_, red, green, blue]) = self.ares_light {
                for (slot, value) in rgb.iter_mut().zip([red, green, blue]) {
                    if let Some(value) = value {
                        *slot = value.wrapping_mul(10);
                    }
                }
            }
            rgb
        })
    }

    /// Restart the ambient fade timer (`ScenarioClass+0x1248`), as
    /// `PsyDom::Start` does (`0x0053AEFB..0x0053AF24`).
    pub fn restart_transition_timer(&mut self, frame: i32, duration: i32) {
        self.transition_timer.start(frame, duration);
    }

    /// Run the one native pre-ore transition rung for `binary_frame`.
    ///
    /// Returns true when the due rung restarted its timer. Target selection is
    /// deliberately separate, so a Lightning Storm activated later in the same
    /// master frame cannot move the scalar until the following eligible frame.
    pub fn advance_transition_if_due(
        &mut self,
        binary_frame: u32,
        rate_nonzero: bool,
        interval_frames: i32,
        ambient_step: i32,
    ) -> bool {
        if self.current_ambient == self.target_ambient || !rate_nonzero {
            return false;
        }

        let frame = binary_frame as i32;
        if !self.transition_timer.expired(frame) {
            return false;
        }
        self.transition_timer.start(frame, interval_frames);

        // `0x0055B42E..0x0055B43C`: the target is clamped at zero and stored.
        let target = self.target_ambient.max(0);
        self.target_ambient = target;
        if self.current_ambient < target {
            let advanced = self.current_ambient.wrapping_add(ambient_step);
            self.current_ambient = advanced.min(target);
        } else if self.current_ambient > target {
            let advanced = self.current_ambient.wrapping_sub(ambient_step);
            self.current_ambient = advanced.max(target);
        }
        true
    }
}

impl Default for ScenarioLightingState {
    fn default() -> Self {
        Self::new(
            ScenarioLightProfileUnits::normal_default(),
            ScenarioLightProfileUnits::ion_default(),
            ScenarioLightProfileUnits::dominator_default(),
            1,
            crate::map::lighting::NUKE_CHANGE_RATE_DEFAULT,
        )
    }
}

/// The scenario's execution semantics. Replaying a LAN/WOL game preserves
/// its lockstep semantics without requiring live transport.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ExecutionTopology {
    LocalOffline,
    LockstepNetwork,
}

impl ExecutionTopology {
    pub const fn is_lockstep(self) -> bool {
        matches!(self, Self::LockstepNetwork)
    }

    /// Queue_AI at 0x00647260 uses the multiplayer body for lockstep.
    pub const fn command_queue_route(self) -> crate::sim::world::CommandQueueRoute {
        match self {
            Self::LockstepNetwork => crate::sim::world::CommandQueueRoute::Multiplayer,
            Self::LocalOffline => crate::sim::world::CommandQueueRoute::SinglePlayer,
        }
    }
}

/// SessionClass GameMode A8B238. The exact active mode survives startup and
/// save/restore; zero/nonzero tests are projections of this single value.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum ScenarioGameMode {
    #[default]
    Campaign,
    Lan,
    Wol,
    Skirmish,
    Other,
}

impl ScenarioGameMode {
    pub const fn from_game_mode(raw: i32) -> Self {
        match raw {
            0 => Self::Campaign,
            3 => Self::Lan,
            4 => Self::Wol,
            5 => Self::Skirmish,
            _ => Self::Other,
        }
    }
    /// Compatibility input for callers that only described offline sessions.
    pub const fn from_legacy_nonzero(nonzero: bool) -> Self {
        if nonzero {
            Self::Skirmish
        } else {
            Self::Campaign
        }
    }
    /// `g_GameMode` 0 or 5: campaign or skirmish.
    pub const fn is_single_player(self) -> bool {
        matches!(self, Self::Campaign | Self::Skirmish)
    }
    pub const fn is_network(self) -> bool {
        self.execution_topology().is_lockstep()
    }
    pub const fn execution_topology(self) -> ExecutionTopology {
        match self {
            Self::Lan | Self::Wol => ExecutionTopology::LockstepNetwork,
            Self::Campaign | Self::Skirmish | Self::Other => ExecutionTopology::LocalOffline,
        }
    }
    pub const fn stock_rule_policy(
        self,
        class: Option<crate::skirmish_modes::MpModeClass>,
    ) -> RulePolicy {
        self.stock_rule_policy_for_bootstrap(self.bootstrap_rule_profile(), class)
    }
    pub const fn stock_rule_policy_for_bootstrap(
        self,
        profile: BootstrapRuleProfile,
        class: Option<crate::skirmish_modes::MpModeClass>,
    ) -> RulePolicy {
        let lockstep = self.execution_topology().is_lockstep();
        let rules = match profile {
            BootstrapRuleProfile::Campaign => RulePolicy::stock_campaign(),
            BootstrapRuleProfile::Multiplayer => RulePolicy::stock_multiplayer(),
        }
        .with_allows_ownerless_terrain_logic(self.is_single_player());
        // A recorded multiplayer execution mode can rebuild a campaign map.
        // Campaign construction never uses the multiplayer mode object's rules.
        if matches!(profile, BootstrapRuleProfile::Campaign) {
            return rules.with_counts_player_control_as_human(!lockstep);
        }
        match class {
            Some(class) => {
                let policy = class.policy();
                rules
                    .with_mod_map_additions(
                        rules.mod_map_additions() && policy.allows_mod_map_additions,
                    )
                    .with_shared_allied_victory(policy.shared_allied_victory)
                    .with_skips_network_score_dialog(policy.skips_network_score_dialog)
                    .with_paranoid_ignores_allies_allowed(policy.permits_all_allied)
                    .with_network_diplomacy_briefing(policy.restates_mission_for_diplomacy)
                    .with_starting_house_role_alliances(policy.allies_starting_houses_by_role)
                    .with_ares_psychic_reveal_exclusions(
                        rules.ares_psychic_reveal_exclusions() && !policy.permits_all_allied,
                    )
            }
            // A legacy network startup can lack an MPGameMode object.
            None if lockstep => rules.with_ares_psychic_reveal_exclusions(false),
            None => rules,
        }
    }
    pub const fn is_nonzero(self) -> bool {
        !matches!(self, Self::Campaign)
    }
    pub const fn bootstrap_rule_profile(self) -> BootstrapRuleProfile {
        match self {
            Self::Campaign => BootstrapRuleProfile::Campaign,
            Self::Lan | Self::Wol | Self::Skirmish | Self::Other => {
                BootstrapRuleProfile::Multiplayer
            }
        }
    }
    /// The stable wire spelling shared by every consumer that names a session's
    /// `GameMode` as text (dashboard telemetry).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Campaign => "campaign",
            Self::Lan => "lan",
            Self::Wol => "wol",
            Self::Skirmish => "skirmish",
            Self::Other => "other",
        }
    }
}

/// Everything the app layer decides about a session before the sim exists.
/// Built from the lobby/launch flow and the selected map file — never
/// hardcoded inside sim/.
#[derive(Debug, Clone, Default)]
pub struct ScenarioDescriptor {
    /// The negotiated per-match seed. 32 bits wide because the original's
    /// negotiated seed is 32 bits and the RNG seeder consumes exactly 32; SP
    /// entropy, future MP handshake, and replay headers all funnel through
    /// this one field.
    pub seed: u32,
    /// Scenario identity: the selected map file name (lobby record / loading
    /// request), with the map's `[Basic]` Name as a human-facing fallback.
    pub map_name: String,
    /// Theater name from the map header (e.g. "TEMPERATE").
    pub theater: String,
    /// Rules for fresh construction, also used by the new session until a
    /// launch installs its admitted live policy.
    pub rule_policy: RulePolicy,
    /// Native `ScenarioClass` flags bit `0x20`. The shared direct and area
    /// damage entries return before any receiver or terrain mutation while set.
    pub no_damage: bool,
    /// Map `[Basic] FreeRadar`, native Scenario+34A4. Fresh reset at 0068383C
    /// is false; House 00508DF0 bypasses ordinary power/providers when set.
    pub free_radar: bool,
    /// Map `[Basic] IgnoreGlobalAITriggers`, native Scenario+34B4.
    pub ignore_global_ai_triggers: bool,
    /// Map Basic.TimerInherit, reset false at683875.
    pub timer_inherit: bool,
    /// Basic68A175/68A1B2, consumed by EvadeClass::Do4C6210 after startup.
    /// None resolves to fresh SetDefaults68381E/68382A's zero values.
    pub carry_over_money: Option<crate::util::native_x87::NativeF64Bits>,
    pub carry_over_cap: Option<i32>,
    /// Map Basic.TrainCrate / TruckCrate, reset false by683842/68388D.
    pub train_crate: bool,
    pub truck_crate: bool,
    /// Map Basic.IceGrowthEnabled; None uses SetDefaults683856's true.
    pub ice_growth_enabled: Option<bool>,
    /// Basic.VeinGrowthEnabled, constructor68384F true.
    pub vein_growth_enabled: Option<bool>,
    /// Native TiberiumGrows bit 0x40. GrowthDriver 0x00722CA4 reloads
    /// Growth * 0.3 when set and Growth when clear. Ordinary offline mode 5
    /// takes the staged word at 0x00687C29 without passing through the
    /// network PregameSetup 0x005E74CD. Campaign reads its map's flag.
    pub tiberium_grows_flag: bool,
    /// TiberiumSpreads bit 0x80, set in both cold and network staging.
    /// CellClass::CanSpreadTiberium 0x00483690 tests it.
    pub tiberium_spreads_flag: bool,
    /// Native `ScenarioClass` flags bit `0x800`. Campaign reads the map's
    /// `[SpecialFlags] HarvesterImmune=` (`0x006B8EBF..0x006B8ED7`); a
    /// nonzero game mode replaces the map's flags with the session's staging
    /// word (`0x00687C16..0x00687C29`), whose `PregameSetup` arm stores the
    /// session's Harvester Truce byte `0x00A8B31D` in this bit
    /// (`0x005E7495..0x005E74D4`). The skirmish dialog clears the truce byte
    /// (`0x006AD89D`), so every skirmish leaves it off; LAN/WOL lobbies can
    /// set it. While set, a Unit whose type is in Rules' `HarvesterUnit=`
    /// list ([`Self::truce_harvester_types`]) is refused by
    /// `Evaluate_Candidate` (`0x006F8009..0x006F8047`) and gets no
    /// `Apply_area_damage` record (`0x00489710..0x00489759`); the
    /// hunter-seeker skips `Harvester=` units (`0x004CFFB9`).
    pub harvester_immune: bool,
    /// Map-authored global-light profiles plus their tick-zero mutable state.
    pub lighting: ScenarioLightingState,
    /// Shared gameplay conversion profile; independent of every client's window.
    pub pixel_conversion_bounds: crate::util::pixel_conversion::PixelConversionBounds,
    /// Authoritative map bounds in the CANONICAL CELL-ARRAY frame (max cell
    /// rx/ry + 1 — the frame entities, waypoints, and vision index), NOT the
    /// raw `[Map] Size=` values: sim cell coordinates span the iso diamond,
    /// whose array extent is ~(SizeW+SizeH). The raw Size= width lives on
    /// `Simulation.playfield_bounds` for the diamond test.
    pub map_width: u16,
    pub map_height: u16,
    /// MP start waypoints (index -> cell) from the map `[Waypoints]` list.
    /// BTreeMap for deterministic iteration; sized by content, never by a
    /// player-count assumption.
    pub mp_start_waypoints: BTreeMap<u32, (u16, u16)>,
}

/// The two ore bits in the Scenario word copied by Full_Init 0x00687C29.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TiberiumFlags {
    pub accelerated_growth: bool,
    pub spreads: bool,
}

impl TiberiumFlags {
    /// Parse_Command_Line 0x0052F634 initializes staging to 0x8088.
    pub const COLD: Self = Self {
        accelerated_growth: false,
        spreads: true,
    };
    /// PregameSetup 0x005E74CD sets both bits on a network start or co-op continuation.
    pub const NETWORK_PREGAME: Self = Self {
        accelerated_growth: true,
        spreads: true,
    };
}

impl ScenarioDescriptor {
    /// Resolve the scenario bits copied from the room staging word at
    /// Full_Init 0x00687C16 or read from the map at 0x006B8CA0.
    pub fn with_authored_special_flags(
        mut self,
        flags: &crate::map::basic::SpecialFlagsSection,
        harvester_truce: bool,
        mode: ScenarioGameMode,
        supplied_tiberium: Option<TiberiumFlags>,
    ) -> Self {
        let tiberium = if self.rule_policy.uses_room_options() {
            self.no_damage = false;
            self.harvester_immune = harvester_truce;
            if mode.is_single_player() {
                TiberiumFlags::COLD
            } else {
                // The modem setup also sets both bits (0x005B7326/0x005BB209).
                TiberiumFlags::NETWORK_PREGAME
            }
        } else {
            self.no_damage = flags.inert.unwrap_or(false);
            self.harvester_immune = flags.harvester_immune.unwrap_or(false);
            TiberiumFlags {
                accelerated_growth: flags.tiberium_grows.unwrap_or(false),
                spreads: flags.tiberium_spreads.unwrap_or(true),
            }
        };
        let tiberium = supplied_tiberium.unwrap_or(tiberium);
        self.tiberium_grows_flag = tiberium.accelerated_growth;
        self.tiberium_spreads_flag = tiberium.spreads;
        self
    }

    /// Seed normal scenario initialization from a native recording header.
    ///
    /// Map bounds, theater, objects, and active registration order are rebuilt
    /// by the ordinary map loader; a recording is never a snapshot restore.
    #[cfg(any(test, feature = "test-support"))]
    pub fn from_native_replay_header(header: &crate::sim::replay::NativeReplayHeader) -> Self {
        Self {
            seed: header.seed,
            map_name: header.scenario_name(),
            no_damage: header.special_flags & 0x20 != 0,
            tiberium_grows_flag: header.special_flags & 0x40 != 0,
            tiberium_spreads_flag: header.special_flags & 0x80 != 0,
            harvester_immune: header.special_flags & 0x800 != 0,
            ..Self::default()
        }
    }
}

/// Campaign-only Scenario inputs written by Full_Init686B20. The menu's
/// difficulty is the literal player row; the computer row is `2 - row`.
/// Scenario+1254 starts at one, survives Clear_Scene and defaults map House
/// TechLevel. Keeping these on Session avoids a second launch-settings owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
struct CampaignScenarioState {
    /// Start_Scenario683B0A writes Scenario+34CC. ScenarioSave689310 /
    /// ScenarioLoad689470 retain it, including on a cold load of a later map.
    campaign_index: i32,
    /// ContentSave67D31B / ContentLoad67E804 retain the separate 8A38E0
    /// record (4C6340 / 4C6320). Restart restores this incoming record,
    /// not globals/difficulty changed while playing the saved mission.
    restart_carry_over: crate::sim::campaign_carry_over::CampaignCarryOver,
    mission_counter: i32,
    player_difficulty: HouseDifficulty,
    computer_difficulty: HouseDifficulty,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CampaignScenarioStartupError {
    #[error("campaign startup requires native GameMode zero")]
    NonCampaignMode,
    #[error("campaign Scenario startup inputs were already installed")]
    AlreadyInstalled,
    #[error("campaign difficulty {0} is outside the native menu rows 0..=2")]
    InvalidDifficulty(i32),
}

/// The sim-resident session aggregate. Owns identity, seed, map bounds, the
/// MP start table, family-specific startup inputs, options and the frame
/// clock. Constructed once from the descriptor; serialized and hashed.
///
/// `Simulation.playfield_bounds` still owns the FNPC diamond lens over
/// LocalSize; migrating those consumers is a separate ownership change.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ScenarioSession {
    /// Construction seed — the negotiated per-match value; the replay header
    /// records it. Stored widened (the negotiated value is 32-bit).
    seed: u64,
    /// Scenario identity: map file name (with `[Basic]` Name fallback).
    map_name: String,
    /// Theater name from the map header.
    theater: String,
    /// Exact native GameMode; the former boolean is now a derived query.
    game_mode: ScenarioGameMode,
    /// Accepted MPMode factory class. The admitted rule policy captures its virtual
    /// policy directly; no independent cooperative-win flag is retained.
    multiplayer_mode_class: Option<crate::skirmish_modes::MpModeClass>,
    /// Admitted once at startup and read by simulation rules.
    rule_policy: RulePolicy,
    /// Native `[0xAC1198]`, assigned by each observer's CreateHouses688116:
    /// one pointer, so the last observer in House creation order owns the
    /// observer's presentation. VERA's own game rooms admit several observers,
    /// so this holds every observer House in creation order and each gets it.
    observers: Vec<InternedId>,
    /// Native Session+318/A8B550, admitted from the start/timing service.
    /// It is independent of local command scheduling preferences.
    network_max_ahead_frames: Option<i32>,
    /// Values changed only by admitted TIMING / PROCESS_TIME events. Startup
    /// installs their roster once; a new scenario discards the old measurements.
    network_command_timing: Option<crate::sim::command_queue::NetworkCommandTiming>,
    /// VERA shared control: the House index each command sender (network
    /// source) controls, when players share Houses. Empty otherwise: every
    /// sender is then its House index, as in gamemd. Launch installs it once.
    shared_house_sources: Vec<u8>,
    /// Source-specific command authority admitted by the scenario launch.
    control_authority: ControlAuthority,
    /// This process's House and command source, outside the shared hash.
    view: LocalViewIdentity,
    /// Scenario+11E4 is included in Save689372's complete Scenario block and
    /// retained by Load6894A8/NoInit683560. Fresh Clear_Scene starts at4.
    start_header: crate::map::preview::ScenarioStartHeader,
    campaign: Option<CampaignScenarioState>,
    /// Scenario+35A0: SetDefaults6839C7 clears the raw stage word. MapSelect
    /// 5AE1FA/5AE0B8 writes the selected index; Scenario save/load retains it.
    campaign_map_stage: u16,
    /// Scenario+35A2. Trigger actions46/47 own this retained input lock;
    /// presentation reads it and applies the ordered mouse/keyboard effects.
    input_locked: bool,
    /// Native ChronoScreenEffect globals; GPU surface/handle remain app-local.
    chrono_screen: crate::sim::superweapon::chrono_screen::ChronoScreenState,
    scenario_pause: pause::ScenarioPause,
    /// Scenario+11E8 countdown and authored+11F4/+11F8 caption. Mutations
    /// belong to the countdown owner; UI consumes only its retained view.
    scenario_countdown: countdown::ScenarioCountdown,
    /// Destination Scenario+1C78/+1C80; immutable after its Basic read.
    carry_over_money: Option<crate::util::native_x87::NativeF64Bits>,
    carry_over_cap: i32,
    /// Process scenario-active byte A8ED5C. StartScenario683E75 publishes1;
    /// MainGame48CEBF clears it on exit, and LoadGame67E6C4 republishes1.
    /// It is reconstructed by the committed load/start route, not inferred
    /// from a saved focus timer or the render screen.
    #[serde(skip)]
    started: bool,
    /// Persisted native `ScenarioClass` flags bit `0x20`.
    no_damage: bool,
    /// Persistent native Scenario+34A4, included by original CRC at 0068BC16.
    free_radar: bool,
    /// Persistent native Scenario+34B4 (`[Basic] IgnoreGlobalAITriggers`).
    ignore_global_ai_triggers: bool,
    /// Scenario+34A5/34B1. Unit73838A reads these after passenger/crew escape.
    train_crate: bool,
    truck_crate: bool,
    /// Scenario+0x34B3, map `[Basic] TiberiumDeathToVisceroid`
    /// (`BasicSection`): `Set_Defaults @ 0x00683610` stores true and a map
    /// key replaces it. Ares' tiberium death visceroid (`TechnoExt::
    /// SpawnVisceroid @ 100468B0`) is its only reader.
    tiberium_death_to_visceroid: bool,
    /// Scenario+34A8. Execute87 stores the literal low byte at6DDBE1;
    /// Basic's bool reader normalizes only when it actually reads a value.
    /// gamemd has no reader; the Firestorm ice chain's Grow and Solidify
    /// read it (Firestorm 2.0 Scenario+0x1D84, docs/ts-ice.md).
    ice_growth: u8,
    /// Scenario34A7. Native Veinhole74D80A reads this byte; that separate
    /// TS mechanism is not ported. Do not fabricate growth from this switch.
    vein_growth: u8,
    /// Persisted native `ScenarioClass` flags bit `0x40` (`TiberiumGrows`);
    /// see the descriptor field of the same name.
    tiberium_grows_flag: bool,
    /// Persisted native `ScenarioClass` flags bit `0x80` (`TiberiumSpreads`).
    tiberium_spreads_flag: bool,
    /// Persisted native `ScenarioClass` flags bit `0x800` (HarvesterImmune /
    /// Harvester Truce); see the descriptor field of the same name.
    harvester_immune: bool,
    /// Scenario+11E0: a computer slot has a team. Cleared at `0x00683A3A`;
    /// `Create_Houses` sets it for a computer slot whose team (`+0x60`) is
    /// not -1 (`0x006881F5..0x00688209`). Computer_Paranoid is its only
    /// reader (`0x0050166D`).
    computer_slot_has_team: bool,
    /// `[0xB779C4]`: OnGameStart's copy of the WOL channel's tournament
    /// value `+0x14`, or 2 in a clan room (`0x007A7D0E..0x007A7D49`). Its
    /// in-match readers all gate on GameMode 4 ([`Self::wol_tournament_game`]).
    wol_tournament: i32,
    /// `[0xB77A04]`/`[0xB76568]`: Start Game Now's two clan name lists
    /// (`0x00795250..0x0079546E`), read by [`Simulation::apply_squad_alliances`].
    wol_squad_lists: [Vec<String>; 2],
    /// Scenario flags bit `0x400` (FixedAlliance): set by Apply_Squad_Alliances
    /// (`0x0069B4DB..0x0069B4E5`); it refuses the Ally requests `0x00731840`
    /// and `0x007318F0`.
    fixed_alliance: bool,
    /// Persistent fixed-integer global-light configuration and transition state.
    lighting: ScenarioLightingState,
    /// Saved match authority for Building and Tile animation coordinates.
    pixel_conversion_bounds: crate::util::pixel_conversion::PixelConversionBounds,
    /// Authoritative map bounds in the canonical cell-array frame (max cell
    /// rx/ry + 1); see the descriptor field of the same name. Seeds the fog
    /// grid dimensions at construction.
    map_width: u16,
    map_height: u16,
    /// MP start waypoints (index -> cell) from the map `[Waypoints]` list.
    mp_start_waypoints: BTreeMap<u32, (u16, u16)>,
    /// Scenario68BDC0's complete waypoint authority. The map parser is the
    /// source transaction; Team movement and trigger callbacks read this one
    /// private, saved table rather than maintaining subsystem copies. Omitted
    /// slots retain the native zero coordinate.
    waypoints: BTreeMap<u32, (i16, i16)>,
    /// Start waypoint index -> owning house, filled during launch application
    /// (after the random-assignment draws), before tick 0.
    start_slot_houses: BTreeMap<u32, InternedId>,
    /// Process result requests A83D49/A8ECD0. HouseClass::AI @0x004F8440
    /// clears Won at4F8657 before raising victory; later House flag/timer
    /// writes cannot revoke it. Main_Game__Route_Scenario_Termination
    /// @0x0055CFD0 selects victory first at55D059.
    victory_requested: bool,
    defeat_requested: bool,
    /// Scenario+34B8: saved signed Side, independent of current House and
    /// process Vox selection. SetDefaults68389F initializes0; Full_Init
    /// 687819/68782D/68792A/687938 installs the fresh value. Load67E75B
    /// reads this datum before the separate current-House globals restore.
    scenario_side: i32,
    /// Per-match game settings (the lobby options card). Set once at game
    /// start, read-only during gameplay.
    game_options: GameOptions,
    /// Scenario+1218/+1220, reloaded before GrowShroud by Logic55B26E..278.
    /// Save689378/Load6894B7 retain both dwords; NoInit683560 leaves them.
    shroud_growth_timer: CdTimer,
    /// Scenario+1224/+122C, restarted before RegrowFog by
    /// LogicClass::AI55B2DF..55B326. Save/load retains its frame anchor.
    fog_regrow_timer: CdTimer,
    /// The Firestorm ice growth timer (docs/ts-ice.md), Firestorm 2.0
    /// Scenario+0x7D4/+0x7DC, restarted by LogicClass::AI 0x506f06..0x506f20
    /// before Grow. None until a map that runs ice first polls it: the
    /// Firestorm constructor (0x5daaf0..0x5daafb) leaves it started at its
    /// frame with no delay, so that first poll expires.
    ice_growth_timer: Option<CdTimer>,
    /// Monotonic Rust-side simulation ordinal. This is kept separately from
    /// the wrapping native frame so long-running diagnostics and command
    /// bookkeeping do not lose their ordering at the 32-bit wrap.
    tick: u64,
    /// Simulated time. One admitted frame is one native logic frame, so this
    /// reads `frames * 1000 / 15`, not the milliseconds the host paced the
    /// frame at. Gameplay must not derive timer state, cadence, or the native
    /// frame from this value.
    total_sim_ms: u64,
    /// Wrapping native gameplay-frame counter. One admitted `advance_tick`
    /// executes entirely under frame N, then commits N+1 at the late tail.
    ///
    /// The field keeps its historical name until all persistence and app
    /// surfaces can be renamed together; it is not a synthetic 15 Hz clock.
    binary_frame: u32,
}

/// The native HouseClass::IsHumanPlayer (0x0050B6F0) identity source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NativePlayerIdentity {
    HouseFlags,
    PlayerPointer,
}

/// Process-local House identity, shared-House sender and observer presentation.
/// The session owns these fields and excludes them from the shared hash.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct LocalViewIdentity {
    /// Native A83D4C: this process's current HouseClass identity. Campaign
    /// Basic.Player and multiplayer participant index0 choose it at creation;
    /// 67F802/67F9F3 save/load the pointer and 67FA0E swizzles it. It is not
    /// the presentation viewer and cannot be rebound from selection each frame.
    /// Evidence: docs/research/PHASE3_CURRENT_HOUSE_IDENTITY_GHIDRA_REPORT.md.
    pub(crate) current_house: Option<InternedId>,
    /// This process's own sender while players share Houses; `None`
    /// otherwise, when its sender is its current House's index. Local
    /// identity, like `current_house`.
    pub(crate) shared_house_source: Option<i8>,
    /// VERA watching (docs/Networking.md "Watching"): this process watches
    /// the match and sends no command records, so no record's sender is its
    /// own, not even the followed player's. Local identity, like
    /// `current_house`, outside the shared hash.
    pub(crate) watching: bool,
    /// VERA watching: the watcher shows the observer's sidebar, Tab's stop
    /// after the last player ([`crate::sim::world::Simulation::observe`]),
    /// while its world keeps the House it last followed. Local identity, like
    /// the current House, outside the shared hash.
    pub(crate) observer_sidebar: bool,
}

impl ScenarioSession {
    // ---- Reads -----------------------------------------------------------

    /// Construction seed — the negotiated per-match value.
    pub const fn seed(&self) -> u64 {
        self.seed
    }

    pub fn map_name(&self) -> &str {
        &self.map_name
    }

    pub fn theater(&self) -> &str {
        &self.theater
    }

    pub const fn no_damage(&self) -> bool {
        self.no_damage
    }

    pub const fn free_radar(&self) -> bool {
        self.free_radar
    }

    pub const fn tiberium_grows_flag(&self) -> bool {
        self.tiberium_grows_flag
    }

    pub const fn tiberium_spreads_flag(&self) -> bool {
        self.tiberium_spreads_flag
    }

    pub const fn harvester_immune(&self) -> bool {
        self.harvester_immune
    }

    /// The Rules `[General] HarvesterUnit=` types (`+0xB3C`, filled at
    /// `0x0066F973`, VehicleTypes only) that bit `0x800` protects, as
    /// interned ids for native's type-pointer compares; empty while the bit
    /// is clear, which allocates nothing.
    ///
    /// Resolved per scan and per splash, not once when the bit is set: a
    /// `HarvesterUnit=` name gets its id only when the first such unit is
    /// made, and `get` adds no ids, so a list resolved earlier would miss a
    /// type interned since. With the bit set it is one short list per call.
    pub fn truce_harvester_types(
        &self,
        rules: &crate::rules::ruleset::RuleSet,
        interner: &crate::sim::intern::StringInterner,
    ) -> Vec<InternedId> {
        Self::harvester_unit_ids(self.harvester_immune, rules, interner)
    }

    /// VERA's No Harvester Auto-Attack ([`GameOptions::no_harvester_auto_attack`]),
    /// which a match plays only where it plays its room's options, as the
    /// session's Harvester Truce reaches bit `0x800` only there
    /// ([`ScenarioDescriptor::with_authored_special_flags`]); a campaign
    /// never plays it.
    pub const fn no_harvester_auto_attack(&self) -> bool {
        self.rule_policy.uses_room_options() && self.game_options.no_harvester_auto_attack
    }

    /// Whether automatic target picks leave harvesters out: bit `0x800`'s
    /// pick gates, which VERA's No Harvester Auto-Attack also turns on,
    /// without the bit's damage skip.
    pub const fn spares_harvesters_from_auto_targeting(&self) -> bool {
        self.harvester_immune || self.no_harvester_auto_attack()
    }

    /// The `HarvesterUnit=` types no automatic target pick takes while
    /// [`Self::spares_harvesters_from_auto_targeting`]; empty otherwise.
    pub fn untargeted_harvester_types(
        &self,
        rules: &crate::rules::ruleset::RuleSet,
        interner: &crate::sim::intern::StringInterner,
    ) -> Vec<InternedId> {
        Self::harvester_unit_ids(
            self.spares_harvesters_from_auto_targeting(),
            rules,
            interner,
        )
    }

    fn harvester_unit_ids(
        on: bool,
        rules: &crate::rules::ruleset::RuleSet,
        interner: &crate::sim::intern::StringInterner,
    ) -> Vec<InternedId> {
        if !on {
            return Vec::new();
        }
        rules
            .harvester_unit_types
            .iter()
            .filter_map(|type_id| interner.get(type_id))
            .collect()
    }

    pub const fn lighting(&self) -> &ScenarioLightingState {
        &self.lighting
    }

    /// The lighting owner; its operations carry the transition rules.
    pub fn lighting_mut(&mut self) -> &mut ScenarioLightingState {
        &mut self.lighting
    }

    pub const fn pixel_conversion_bounds(
        &self,
    ) -> crate::util::pixel_conversion::PixelConversionBounds {
        self.pixel_conversion_bounds
    }

    pub const fn map_width(&self) -> u16 {
        self.map_width
    }

    pub const fn map_height(&self) -> u16 {
        self.map_height
    }

    /// `[Map] Size` width plus height past the original engine's 512 limit, so
    /// only VERA's map extension reads it ([docs/map-format.md]). The session
    /// stores that sum as the canonical cell-array extent, not the raw axis.
    ///
    /// [docs/map-format.md]: ../../docs/map-format.md
    pub const fn map_exceeds_original_size(&self) -> bool {
        self.map_width > 512
    }

    pub const fn mp_start_waypoints(&self) -> &BTreeMap<u32, (u16, u16)> {
        &self.mp_start_waypoints
    }

    pub const fn start_slot_houses(&self) -> &BTreeMap<u32, InternedId> {
        &self.start_slot_houses
    }

    pub const fn game_options(&self) -> &GameOptions {
        &self.game_options
    }

    pub const fn fog_regrow_timer(&self) -> CdTimer {
        self.fog_regrow_timer
    }

    pub const fn shroud_growth_timer(&self) -> CdTimer {
        self.shroud_growth_timer
    }

    pub const fn tick(&self) -> u64 {
        self.tick
    }

    pub const fn total_sim_ms(&self) -> u64 {
        self.total_sim_ms
    }

    pub const fn binary_frame(&self) -> u32 {
        self.binary_frame
    }

    // ---- Operations ------------------------------------------------------

    /// The late frame commit (Main_Tick's tail): the wrapping native frame
    /// advances after every phase observed frame N.
    ///
    /// The simulated clock follows that native frame. `host_tick_ms` is the
    /// step the caller paced the frame at — 22 ms in the client, 66 ms in
    /// headless tools, a relay's `1000 / FPS` online — and it does not set the
    /// clock, so a client trace, a headless digest and a capture report the
    /// same simulated time for the same frame count.
    pub(crate) fn commit_native_frame(&mut self, _host_tick_ms: u32) {
        self.binary_frame = self.binary_frame.wrapping_add(1);
        self.total_sim_ms = u64::from(self.binary_frame).saturating_mul(1000)
            / u64::from(crate::util::fixed_math::RA2_LOGIC_FRAMES_PER_SECOND);
    }

    /// The Rust tick ordinal reaches the executed tick after the drain.
    pub(crate) fn complete_tick(&mut self, execute_tick: u64) {
        self.tick = execute_tick;
    }

    /// Init_Random_Number_System and load retention record the seed the
    /// Scenario stream was seeded from.
    pub(crate) fn record_random_seed(&mut self, seed: u64) {
        self.seed = seed;
    }

    /// Per-match options from the accepted launch, before House creation.
    pub(crate) fn install_game_options(&mut self, options: GameOptions) {
        self.game_options = options;
    }

    /// LogicClass::AI55B2DF..55B323: test against the native frame and
    /// restart before the caller runs RegrowFog. Flag/rate admission belongs
    /// to that caller, so a disabled flag/rate leaves this timer untouched.
    pub(crate) fn poll_fog_regrowth(&mut self, interval_frames: i32) -> bool {
        let frame = self.binary_frame as i32;
        if !self.fog_regrow_timer.expired(frame) {
            return false;
        }
        self.fog_regrow_timer.start(frame, interval_frames);
        true
    }

    /// Firestorm 2.0 LogicClass::AI 0x506edb..0x506f20: test the ice growth
    /// timer against the native frame and, once it has expired, restart it
    /// with `interval_frames` before the caller runs Grow.
    pub(crate) fn poll_ice_growth(&mut self, interval_frames: i32) -> bool {
        let frame = self.binary_frame as i32;
        if !self.ice_growth_timer.unwrap_or_default().expired(frame) {
            return false;
        }
        self.ice_growth_timer = Some(CdTimer::started(frame, interval_frames));
        true
    }

    /// LogicClass::AI55B228..55B278: restart before the shared GrowShroud
    /// body can raise discovery callbacks. Admission leaves disabled timers alone.
    pub(crate) fn poll_shroud_growth(&mut self, interval_frames: i32) -> bool {
        let frame = self.binary_frame as i32;
        if !self.shroud_growth_timer.expired(frame) {
            return false;
        }
        self.shroud_growth_timer.start(frame, interval_frames);
        true
    }

    /// In-game Options speed transition (accepted only within range).
    pub(crate) fn apply_in_game_speed(&mut self, speed: u8) -> bool {
        self.game_options.apply_in_game_speed(speed)
    }

    /// A83D4C at House creation: the launch participant index0 or the
    /// campaign's Basic.Player. Never rebound from selection.
    pub(crate) fn install_current_house(&mut self, owner: Option<InternedId>) {
        self.view.current_house = owner;
    }

    /// Fresh Scenario identity; ownership/viewer changes do not rebind it.
    pub(crate) fn install_scenario_side(&mut self, side: i32) {
        self.scenario_side = side;
    }

    /// The start-slot -> House table filled after the random assignment.
    pub(crate) fn install_start_slot_houses(
        &mut self,
        table: impl IntoIterator<Item = (u32, InternedId)>,
    ) {
        self.start_slot_houses = table.into_iter().collect();
    }

    // ---- Fixture operations ----------------------------------------------

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_seed_for_test(&mut self, value: u64) {
        self.seed = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_no_damage_for_test(&mut self, value: bool) {
        self.no_damage = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_free_radar_for_test(&mut self, value: bool) {
        self.free_radar = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_tiberium_grows_flag_for_test(&mut self, value: bool) {
        self.tiberium_grows_flag = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_tiberium_spreads_flag_for_test(&mut self, value: bool) {
        self.tiberium_spreads_flag = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_harvester_immune_for_test(&mut self, value: bool) {
        self.harvester_immune = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_pixel_conversion_bounds_for_test(
        &mut self,
        value: crate::util::pixel_conversion::PixelConversionBounds,
    ) {
        self.pixel_conversion_bounds = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_map_width_for_test(&mut self, value: u16) {
        self.map_width = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_map_height_for_test(&mut self, value: u16) {
        self.map_height = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_current_house_for_test(&mut self, value: Option<InternedId>) {
        self.install_current_house(value);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn install_shared_house_sources_for_test(
        &mut self,
        source_houses: Vec<u8>,
        local_source: Option<i8>,
    ) {
        self.install_shared_house_sources(source_houses, local_source);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn install_observer_houses_for_test(&mut self, observers: Vec<InternedId>) {
        self.observers = observers;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_scenario_side_for_test(&mut self, side: i32) {
        self.install_scenario_side(side);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_tick_for_test(&mut self, value: u64) {
        self.tick = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_total_sim_ms_for_test(&mut self, value: u64) {
        self.total_sim_ms = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_binary_frame_for_test(&mut self, value: u32) {
        self.binary_frame = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_lighting_for_test(&mut self, value: ScenarioLightingState) {
        self.lighting = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_map_name_for_test(&mut self, value: String) {
        self.map_name = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_theater_for_test(&mut self, value: String) {
        self.theater = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_game_options_for_test(&mut self, value: GameOptions) {
        self.game_options = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn game_options_mut_for_test(&mut self) -> &mut GameOptions {
        &mut self.game_options
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn start_slot_houses_mut_for_test(&mut self) -> &mut BTreeMap<u32, InternedId> {
        &mut self.start_slot_houses
    }

    pub const fn game_mode(&self) -> ScenarioGameMode {
        self.game_mode
    }
    pub const fn execution_topology(&self) -> ExecutionTopology {
        self.game_mode.execution_topology()
    }

    /// The original campaign uses PlayerPtr discovery for local physics.
    /// Offline Skirmish has its own vision path even though it runs locally.
    pub(crate) const fn uses_local_player_shroud(&self) -> bool {
        self.rule_policy.uses_campaign_discovery() && !self.execution_topology().is_lockstep()
    }

    /// TeamClass::AI Script 22 (0x006E9583) can read Map580BC0's
    /// process-local view in the supported single-player modes.
    pub(crate) const fn local_team_scout_view(&self) -> Option<&LocalViewIdentity> {
        match self.game_mode {
            ScenarioGameMode::Campaign | ScenarioGameMode::Skirmish => Some(&self.view),
            _ => None,
        }
    }

    pub(crate) const fn native_player_identity(&self) -> NativePlayerIdentity {
        if self.game_mode_nonzero() {
            NativePlayerIdentity::PlayerPointer
        } else {
            NativePlayerIdentity::HouseFlags
        }
    }

    pub const fn rule_policy(&self) -> RulePolicy {
        self.rule_policy
    }

    /// Map House construction and campaign presentation survive a lockstep
    /// admission. A stock slot launch can independently use campaign rules.
    pub const fn uses_campaign_world(&self) -> bool {
        self.campaign.is_some()
            || (self.multiplayer_mode_class.is_none()
                && !self.rule_policy.bootstrap().uses_multiplayer_rules())
    }
    pub(crate) const fn local_view_identity(&self) -> &LocalViewIdentity {
        &self.view
    }

    /// A campaign recording clears the process view. Playback keeps the view
    /// supplied by the fresh loader while replacing the shared admission.
    pub(super) fn with_replay_view(mut self, reconstructed: Option<&Self>) -> Self {
        self.view = reconstructed.map_or_else(LocalViewIdentity::default, |session| session.view);
        self
    }
    pub const fn game_mode_nonzero(&self) -> bool {
        self.game_mode.is_nonzero()
    }
    /// Select a stock preset when switching the mode of a fixture.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_game_mode(&mut self, mode: ScenarioGameMode) {
        let class = self.multiplayer_mode_class;
        self.install_admission(mode, class, mode.stock_rule_policy(class));
    }

    pub(crate) fn install_admission(
        &mut self,
        mode: ScenarioGameMode,
        class: Option<crate::skirmish_modes::MpModeClass>,
        rule_policy: RulePolicy,
    ) {
        self.game_mode = mode;
        self.multiplayer_mode_class = class;
        let lockstep = mode.execution_topology().is_lockstep();
        // The authored PlayerControl byte can be local to the launcher in a
        // network match and is excluded from its shared hash.
        self.rule_policy = if lockstep {
            rule_policy.with_counts_player_control_as_human(false)
        } else {
            rule_policy
        };
        if !lockstep {
            self.network_max_ahead_frames = None;
            self.network_command_timing = None;
            self.control_authority = ControlAuthority::default();
        }
    }

    pub(crate) fn has_stock_rule_policy(&self) -> bool {
        self.rule_policy
            == self
                .game_mode
                .stock_rule_policy(self.multiplayer_mode_class)
    }

    pub fn install_network_timing(&mut self, max_ahead_frames: i32) {
        assert!(
            self.game_mode.is_network(),
            "network timing needs an admitted network mode"
        );
        self.network_max_ahead_frames = Some(max_ahead_frames);
    }

    pub fn install_network_command_timing(
        &mut self,
        host_house: i8,
        frame_send_rate: std::num::NonZeroU8,
        houses: impl IntoIterator<Item = i8>,
    ) {
        let ahead = self
            .network_max_ahead_frames
            .expect("admitted network timing");
        self.network_command_timing = Some(crate::sim::command_queue::NetworkCommandTiming::new(
            host_house,
            frame_send_rate,
            ahead as u16,
            houses,
        ));
    }

    pub fn network_command_timing(
        &self,
    ) -> Option<&crate::sim::command_queue::NetworkCommandTiming> {
        self.network_command_timing.as_ref()
    }

    /// EventClass::Add @0x00652230 (gamemd.exe instructions65223A..652258):
    /// generated DoList events use the next send boundary, without MaxAhead.
    /// Currently admitted sessions use native protocol2 (Session6973FF).
    /// Offline keeps the constructor's FrameSendRate5 (6975DF); network
    /// admission and TIMING already own its overrides, including relay rate1.
    pub(crate) fn generated_event_frame(&self) -> u32 {
        let rate = self
            .network_command_timing()
            .map_or(5, |timing| u32::from(timing.frame_send_rate().get()));
        self.binary_frame
            .wrapping_add(rate)
            .wrapping_div(rate)
            .wrapping_mul(rate)
    }

    pub(crate) fn configure_sequenced_clock(&mut self, frames_per_second: u16) {
        let ahead = self.network_max_ahead_frames.expect("installed timing") as u16;
        let timing = self
            .network_command_timing
            .as_mut()
            .expect("installed timing");
        timing.apply(
            crate::sim::command::TimingRecord {
                house_id: timing.host_house(),
                frame: 0,
                max_ahead: ahead,
                frames_per_second,
                frame_send_rate: std::num::NonZeroU8::new(1).unwrap(),
            },
            ahead,
        );
    }

    pub(crate) fn install_shared_house_sources(
        &mut self,
        source_houses: Vec<u8>,
        local_source: Option<i8>,
    ) {
        // Grants bind to admitted source rows. Local perspective may change
        // without modifying the shared roster that gives those rows meaning.
        if self.has_custom_control_grants() && self.shared_house_sources != source_houses {
            log::warn!("Cannot replace the source roster after control grants are admitted");
            return;
        }
        self.shared_house_sources = source_houses;
        self.view.shared_house_source = local_source;
    }

    pub(crate) fn install_control_grants(
        &mut self,
        houses: &Houses,
        grants: Vec<ControlGrant>,
    ) -> Result<(), ControlGrantError> {
        if grants.is_empty() {
            return Ok(());
        }
        if self.started() || self.tick() != 0 || self.binary_frame() != 0 {
            return Err(ControlGrantError::ScenarioAlreadyStarted);
        }
        if !self.execution_topology().is_lockstep() {
            return Err(ControlGrantError::NotLockstep);
        }
        if self.has_custom_control_grants() {
            return Err(ControlGrantError::GrantsAlreadyAdmitted);
        }

        self.control_authority = ControlAuthority::admit(
            grants,
            houses.len(),
            self.control_grant_source_count(houses),
            |source| self.control_grant_source_house(houses, source),
        )?;
        Ok(())
    }

    /// A save retains the admitted grants, but it cannot bypass the source
    /// roster and stable House-slot checks used by a fresh launch.
    pub(crate) fn validate_restored_control_grants(
        &self,
        houses: &Houses,
    ) -> Result<(), ControlGrantError> {
        if self.has_custom_control_grants() && !self.execution_topology().is_lockstep() {
            return Err(ControlGrantError::NotLockstep);
        }
        self.control_authority.validate_restored(
            houses.len(),
            self.control_grant_source_count(houses),
            self.shares_houses(),
            |source| self.control_grant_source_house(houses, source),
        )?;
        if let (Some(width), Some(timing)) = (
            self.admitted_control_source_count(),
            self.network_command_timing(),
        ) && let Some(source) = timing
            .admitted_sources()
            .find(|&source| usize::try_from(source).map_or(true, |source| source >= width))
        {
            return Err(ControlGrantError::InvalidSource(source));
        }
        Ok(())
    }

    fn control_grant_source_count(&self, houses: &Houses) -> usize {
        if self.shares_houses() {
            self.shared_house_sources.len()
        } else {
            houses.len()
        }
    }

    fn control_grant_source_house(&self, houses: &Houses, source: i8) -> Option<usize> {
        let index = self.network_source_house(source)?;
        let house = houses.order().get(index)?;
        (houses.get(house)?.is_human() && !self.observers.contains(house)).then_some(index)
    }

    pub(crate) fn control_scope_for_source(
        &self,
        houses: &Houses,
        source: i8,
        subject: InternedId,
    ) -> ControlScope {
        let Some(&primary) = self
            .network_source_house(source)
            .and_then(|index| houses.order().get(index))
        else {
            return ControlScope::None;
        };
        self.control_authority
            .scope(source, primary, subject, houses)
    }

    /// The grant admitted `source` holds on `subject`'s House, its primary
    /// House's own authority aside.
    pub(crate) fn delegated_control_scope(
        &self,
        houses: &Houses,
        source: i8,
        subject: InternedId,
    ) -> ControlScope {
        usize::try_from(source).map_or(ControlScope::None, |source| {
            self.control_authority
                .delegated_scope(source, subject, houses)
        })
    }

    pub(crate) fn admitted_control_source_count(&self) -> Option<usize> {
        self.control_authority.admitted_source_count()
    }

    pub(crate) fn control_grants(&self) -> &[ControlGrant] {
        self.control_authority.grants()
    }

    /// The scenario admitted source-specific control grants.
    pub const fn has_custom_control_grants(&self) -> bool {
        self.control_authority.has_any_grants()
    }

    /// VERA shared control: whether any players share a House, so that
    /// senders differ from House indices.
    pub fn shares_houses(&self) -> bool {
        !self.shared_house_sources.is_empty()
    }

    /// The House index a command record's sender controls. VERA shared
    /// control: a sender is a network source, which is its House index
    /// unless players share Houses.
    pub fn network_source_house(&self, source: i8) -> Option<usize> {
        let source = usize::try_from(source).ok()?;
        if self.shared_house_sources.is_empty() {
            return Some(source);
        }
        self.shared_house_sources
            .get(source)
            .map(|&house| usize::from(house))
    }

    /// Every command sender with the House index it controls, in source
    /// order: each of the `house_count` Houses unless players share Houses.
    pub fn network_sources(&self, house_count: usize) -> impl Iterator<Item = (i8, usize)> + '_ {
        let count = if self.shared_house_sources.is_empty() {
            house_count
        } else {
            self.shared_house_sources.len()
        };
        (0..count).filter_map(|source| {
            let source = i8::try_from(source).ok()?;
            Some((source, self.network_source_house(source)?))
        })
    }

    /// This process's sender while players share Houses.
    pub(crate) fn local_shared_house_source(&self) -> Option<i8> {
        self.view.shared_house_source
    }

    /// VERA watching: this process watches the match and sends nothing.
    pub fn watcher(&self) -> bool {
        self.view.watching
    }

    pub(crate) fn install_watcher(&mut self) {
        self.view.watching = true;
    }

    /// VERA watching: the watcher shows the observer's sidebar.
    pub fn watcher_observes(&self) -> bool {
        self.view.observer_sidebar
    }

    /// The watcher's Tab moves between a player's sidebar and the observer's.
    pub(crate) fn show_observer_sidebar(&mut self, shown: bool) {
        self.view.observer_sidebar = shown;
    }

    /// Retire the existing admitted timing row at a shared EXIT/REMOVEPLAYER
    /// tail. Local transport loss alone must not change shared timing state.
    pub(crate) fn retire_network_command_source(&mut self, house: i8) {
        if let Some(timing) = self.network_command_timing.as_mut() {
            timing.retire_source(house);
        }
    }

    /// EventClass::Execute4C800C / 4C80B1. Transport validates source headers;
    /// Simulation supplies the same live publisher decision used by the local
    /// producer. No wall clock enters this owner. Execute_DoList supplies its
    /// persistent retiming window. Returns the actual receiver admission for
    /// borrowed post-dispatch diagnostics; this adds no timing policy.
    pub(crate) fn apply_network_timing_record(
        &mut self,
        record: &crate::sim::command::CommandRecord,
        window: &mut crate::sim::command_queue::DoListRetimeWindow,
        publisher: Option<i8>,
    ) -> bool {
        let Some(timing) = self.network_command_timing.as_mut() else {
            return false;
        };
        if let Some(event) = crate::sim::command::TimingRecord::decode(record) {
            if publisher != Some(event.house_id) {
                return false;
            }
            let ahead = window.apply_timing_update(
                event.frame,
                self.network_max_ahead_frames.expect("admitted timing") as u16,
                timing.frame_send_rate(),
                event.max_ahead,
                event.frame_send_rate,
                // Full_Init687C16 copies the session flags into Scenario for
                // network games; its bit1000 is the existing FogOfWar option.
                self.game_options.fog_of_war,
            );
            self.network_max_ahead_frames = Some(i32::from(ahead));
            timing.apply(event, ahead);
            true
        } else if let Some(event) = crate::sim::command::ProcessTimeRecord::decode(record) {
            timing.record_processing_millis(event.house_id, event.milliseconds)
        } else {
            false
        }
    }
    pub const fn start_header(&self) -> crate::map::preview::ScenarioStartHeader {
        self.start_header
    }

    pub(crate) fn install_start_header(
        &mut self,
        header: crate::map::preview::ScenarioStartHeader,
    ) {
        self.start_header = header;
    }

    pub const fn network_max_ahead_frames(&self) -> Option<i32> {
        self.network_max_ahead_frames
    }
    pub const fn multiplayer_mode_class(&self) -> Option<crate::skirmish_modes::MpModeClass> {
        self.multiplayer_mode_class
    }
    /// Whether `house` is an observer's (`[0xAC1198]`).
    pub fn is_observer_house(&self, house: InternedId) -> bool {
        self.observers.contains(&house)
    }
    pub fn observer_houses(&self) -> &[InternedId] {
        &self.observers
    }
    pub(crate) fn install_multiplayer_house_identity(
        &mut self,
        class: crate::skirmish_modes::MpModeClass,
        observers: Vec<InternedId>,
    ) {
        // Direct stock bootstrap callers can install their class with the roster.
        // The normal launch has already admitted this class with its policy.
        if self.multiplayer_mode_class != Some(class) {
            let use_stock = self.has_stock_rule_policy();
            self.multiplayer_mode_class = Some(class);
            if use_stock {
                self.rule_policy = self.game_mode.stock_rule_policy(Some(class));
            }
        }
        self.observers = observers;
    }

    pub fn install_waypoints(
        &mut self,
        waypoints: &std::collections::HashMap<u32, crate::map::waypoints::Waypoint>,
    ) {
        self.waypoints.clear();
        self.waypoints
            .extend(waypoints.iter().filter_map(|(&index, waypoint)| {
                (index < crate::map::waypoints::WAYPOINT_SLOT_COUNT)
                    .then_some((index, (waypoint.rx as i16, waypoint.ry as i16)))
            }));
    }

    /// Scenario::GetWaypointCoords68BCC0 copies the packed signed words. An
    /// unset slot inside VERA's waypoint allocation is `(0, 0)`.
    pub fn waypoint_cell(&self, index: i32) -> Option<(i16, i16)> {
        let index = crate::map::waypoints::waypoint_slot(index)?;
        Some(self.waypoints.get(&index).copied().unwrap_or((0, 0)))
    }

    /// Scenario IsWaypointValid68BD80: a bounded slot whose packed pair is
    /// different from the initialized empty cell B05458=(0,0).
    pub(crate) fn waypoint_is_valid(&self, index: i32) -> bool {
        crate::map::waypoints::waypoint_is_defined(index, |index| {
            self.waypoints.get(&index).copied()
        })
    }

    /// Defined waypoint cells in ascending slot order, excluding the empty cell.
    pub(crate) fn defined_waypoint_cells(&self) -> impl Iterator<Item = (i16, i16)> + '_ {
        self.waypoints
            .range(..crate::map::waypoints::WAYPOINT_SLOT_COUNT)
            .map(|(_, &cell)| cell)
            .filter(|&cell| cell != (0, 0))
    }

    pub fn first_multiplayer_start(&self) -> Option<crate::map::waypoints::Waypoint> {
        self.waypoints
            .range(crate::map::waypoints::MULTIPLAYER_START_WAYPOINTS)
            .next()
            .map(|(&index, &(rx, ry))| crate::map::waypoints::Waypoint {
                index,
                rx: rx as u16,
                ry: ry as u16,
            })
    }

    pub(crate) const fn computer_slot_has_team(&self) -> bool {
        self.computer_slot_has_team
    }

    pub(crate) fn set_computer_slot_has_team(&mut self) {
        self.computer_slot_has_team = true;
    }

    /// The WOL start's tournament value and clan name lists, installed with
    /// the accepted network start.
    pub fn install_wol_start(&mut self, tournament: i32, squad_lists: [Vec<String>; 2]) {
        self.wol_tournament = tournament;
        self.wol_squad_lists = squad_lists;
    }

    /// GameMode 4 and `[0xB779C4]` nonzero: the gate every in-match reader
    /// of the tournament value tests (`0x004F16C0`, `0x0064AB6A`,
    /// `0x005DA8F7`, `0x004C7BBF`).
    pub fn wol_tournament_game(&self) -> bool {
        self.game_mode == ScenarioGameMode::Wol && self.wol_tournament != 0
    }

    pub(crate) const fn wol_tournament(&self) -> i32 {
        self.wol_tournament
    }

    pub(crate) fn wol_squad_lists(&self) -> &[Vec<String>; 2] {
        &self.wol_squad_lists
    }

    /// Scenario flag `0x400`.
    pub const fn fixed_alliance(&self) -> bool {
        self.fixed_alliance
    }

    pub(crate) fn set_fixed_alliance(&mut self, fixed: bool) {
        self.fixed_alliance = fixed;
    }

    pub const fn input_locked(&self) -> bool {
        self.input_locked
    }

    /// Trigger action46 and the campaign Flag announcement lock Scenario+35A2.
    /// Returns the previous lock for the ordered presentation effect.
    pub(crate) fn lock_input(&mut self) -> bool {
        std::mem::replace(&mut self.input_locked, true)
    }

    /// Trigger action47 unlocks Scenario+35A2. Returns the previous lock.
    pub(crate) fn unlock_input(&mut self) -> bool {
        std::mem::replace(&mut self.input_locked, false)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_input_locked_for_test(&mut self, locked: bool) {
        self.input_locked = locked;
    }

    pub(crate) fn chrono_screen(
        &self,
    ) -> &crate::sim::superweapon::chrono_screen::ChronoScreenState {
        &self.chrono_screen
    }

    pub fn chrono_screen_active(&self) -> bool {
        self.chrono_screen.active()
    }

    pub(crate) fn start_chrono_screen_state(&mut self, duration: i32) -> bool {
        let admitted = self.chrono_screen.start(duration, self.input_locked);
        if admitted {
            self.input_locked = true;
        }
        admitted
    }

    pub(crate) fn step_chrono_screen_state(
        &mut self,
    ) -> Vec<crate::sim::superweapon::chrono_screen::ChronoScreenCommand> {
        let commands = self.chrono_screen.step();
        if commands.contains(&crate::sim::superweapon::chrono_screen::ChronoScreenCommand::Finish)
            && !self.chrono_screen.prior_input_locked()
        {
            self.input_locked = false;
        }
        commands
    }

    pub const fn started(&self) -> bool {
        self.started
    }

    /// StartScenario683E75 and a committed LoadGame67E6C4 publish A8ED5C=1.
    pub fn publish_started(&mut self) {
        self.started = true;
    }

    /// MainGame48CEBF clears A8ED5C when the match returns; a restart clears
    /// it at686424.
    pub fn retire_started(&mut self) {
        self.started = false;
    }

    pub(super) fn initialize_campaign_startup(
        &mut self,
        difficulty: i32,
        mission_counter: i32,
        game_options: Option<&GameOptions>,
        campaign_index: i32,
        restart_carry_over: crate::sim::campaign_carry_over::CampaignCarryOver,
        authored_fog_of_war: Option<bool>,
    ) -> Result<(), CampaignScenarioStartupError> {
        if self.rule_policy.bootstrap().uses_multiplayer_rules() {
            return Err(CampaignScenarioStartupError::NonCampaignMode);
        }
        if self.campaign.is_some() {
            return Err(CampaignScenarioStartupError::AlreadyInstalled);
        }
        let player_difficulty = HouseDifficulty::from_native(difficulty)
            .ok_or(CampaignScenarioStartupError::InvalidDifficulty(difficulty))?;
        let computer_difficulty = HouseDifficulty::from_native(2 - difficulty)
            .expect("the admitted menu row has a complementary computer row");
        // External launch input enters before House/terrain constructors. The
        // existing session remains the sole live owner of per-match options.
        // RESIDUAL: gamemd's BuildOffAlly (0x00A8B264) is a process global that only
        // option setup writes (e.g. `0x0052D20D`, the skirmish dialog's `0x006AD803`),
        // so a campaign inherits the last game's value; VERA keeps this session's.
        self.game_options
            .install_campaign_startup(game_options, authored_fog_of_war);
        self.campaign = Some(CampaignScenarioState {
            campaign_index,
            restart_carry_over,
            mission_counter,
            player_difficulty,
            computer_difficulty,
        });
        Ok(())
    }

    /// Scenario+1254: a campaign mission's retained TechLevel default and
    /// progression input. Offline sessions do not synthesize this value.
    pub fn campaign_mission_counter(&self) -> Option<i32> {
        self.campaign.map(|campaign| campaign.mission_counter)
    }

    pub fn campaign_index(&self) -> Option<i32> {
        self.campaign.map(|campaign| campaign.campaign_index)
    }

    pub fn campaign_map_stage(&self) -> u16 {
        self.campaign_map_stage
    }

    pub(super) fn set_campaign_map_stage(&mut self, stage: u16) {
        self.campaign_map_stage = stage;
    }

    pub fn campaign_restart_carry_over(
        &self,
    ) -> Option<crate::sim::campaign_carry_over::CampaignCarryOver> {
        self.campaign.map(|campaign| campaign.restart_carry_over)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn initialize_campaign_for_test(
        &mut self,
        index: i32,
        counter: i32,
        record: crate::sim::campaign_carry_over::CampaignCarryOver,
    ) {
        self.initialize_campaign_startup(1, counter, None, index, record, None)
            .expect("synthetic campaign admission");
    }

    /// Main_Game55D283 calls BattleControlTerminated686570 on shell exit;
    /// its interior6865B0 resets Scenario+1254 to one. Difficulty and the
    /// current House keep their existing owners and are not rebound here.
    pub fn reset_campaign_mission_counter_on_shell_exit(&mut self) {
        if let Some(campaign) = &mut self.campaign {
            campaign.mission_counter = 1;
        }
    }

    pub fn campaign_house_difficulties(&self) -> Option<(HouseDifficulty, HouseDifficulty)> {
        self.campaign
            .map(|campaign| (campaign.player_difficulty, campaign.computer_difficulty))
    }

    pub fn current_house(&self) -> Option<InternedId> {
        self.view.current_house
    }

    pub(crate) const fn outcome_request(
        &self,
    ) -> Option<crate::sim::house_state::HouseOutcomeKind> {
        use crate::sim::house_state::HouseOutcomeKind;
        if self.victory_requested {
            Some(HouseOutcomeKind::Victory)
        } else if self.defeat_requested {
            Some(HouseOutcomeKind::Defeat)
        } else {
            None
        }
    }

    /// HouseClass::AI @0x004F8440 (4F8692/4F87B2) raises the request after
    /// its Vox wait. Other House callbacks cannot revoke an admitted result.
    pub(crate) fn admit_outcome(&mut self, kind: crate::sim::house_state::HouseOutcomeKind) {
        match kind {
            crate::sim::house_state::HouseOutcomeKind::Victory => self.victory_requested = true,
            crate::sim::house_state::HouseOutcomeKind::Defeat => self.defeat_requested = true,
        }
    }

    pub const fn scenario_side(&self) -> i32 {
        self.scenario_side
    }

    /// Session identity/bounds/waypoints — appended AFTER the legacy folds so
    /// the pre-session hash prefix order is preserved (SC-2). The clock and
    /// game options keep their original fold positions above; this fold adds
    /// only the fields new to the session aggregate. Order is part of the
    /// hash contract and must never change.
    /// `house_order` is the House array's registration order, which keeps
    /// its place in this stream although [`crate::sim::houses::Houses`]
    /// owns it.
    pub(crate) fn fold_identity(
        &self,
        house_order: &[InternedId],
        hasher: &mut impl std::hash::Hasher,
    ) {
        let s = self;
        s.seed.hash(hasher);
        s.map_name.hash(hasher);
        s.theater.hash(hasher);
        s.game_mode.hash(hasher);
        s.multiplayer_mode_class.hash(hasher);
        if !s.has_stock_rule_policy() {
            b"scenario-rule-policy-v1".hash(hasher);
            s.rule_policy.hash(hasher);
        }
        if let Some(source_count) = s.admitted_control_source_count() {
            b"scenario-control-grants-v2".hash(hasher);
            source_count.hash(hasher);
            s.shared_house_sources.hash(hasher);
            s.control_authority.grants().hash(hasher);
        }
        s.network_max_ahead_frames.hash(hasher);
        if let Some(timing) = &s.network_command_timing {
            b"network-command-timing-v1".hash(hasher);
            timing.hash(hasher);
        }
        s.start_header.hash(hasher);
        // observer_houses, like current_house, selects process-local presentation
        // and accepted outcome, and skips the observer's terminal score draw
        // (every peer holds the same node data, and the RNG state is hashed).
        // VERA's network_ai_alone also asks it of every House for the shared
        // MPlayer_Defeated and Computer_Paranoid decisions; every peer holds
        // the same list, built from the room's roster.
        // It is saved and reference-validated, not shared CRC input.
        if let Some(campaign) = s.campaign {
            b"scenario-campaign-startup-v1".hash(hasher);
            campaign.hash(hasher);
        }
        if s.campaign_map_stage != 0 {
            b"scenario-map-stage-v1".hash(hasher);
            s.campaign_map_stage.hash(hasher);
        }
        if s.scenario_paused() || s.scenario_pause_timed() {
            b"scenario-pause-v1".hash(hasher);
            s.scenario_pause.hash(hasher);
        }
        if s.input_locked {
            b"scenario-input-lock-v1".hash(hasher);
        }
        if s.chrono_screen.active() {
            b"scenario-chrono-screen-v1".hash(hasher);
            s.chrono_screen.hash(hasher);
        }
        if !s.scenario_countdown.is_default() {
            b"scenario-countdown-v1".hash(hasher);
            s.scenario_countdown.hash(hasher);
        }
        if s.shroud_growth_timer != initial_map_regrowth_timer() {
            b"scenario-shroud-growth-timer-v1".hash(hasher);
            s.shroud_growth_timer.hash(hasher);
        }
        if s.fog_regrow_timer != initial_map_regrowth_timer() {
            b"scenario-fog-regrow-timer-v1".hash(hasher);
            s.fog_regrow_timer.hash(hasher);
        }
        if let Some(timer) = s.ice_growth_timer {
            b"scenario-ice-growth-timer-v1".hash(hasher);
            timer.hash(hasher);
        }
        let (money, cap) = s.campaign_money_policy();
        if money != crate::util::native_x87::NativeF64Bits::POSITIVE_ZERO || cap != 0 {
            b"scenario-campaign-money-policy-v1".hash(hasher);
            money.hash(hasher);
            cap.hash(hasher);
        }
        if !s.waypoints.is_empty() {
            b"scenario-waypoints-v1".hash(hasher);
            s.waypoints.hash(hasher);
        }
        // current_house, scenario_side and result requests A83D49/A8ECD0 are
        // persisted process inputs, absent from the shared peer hash:
        // native64DAB0 does not fold these globals, and different
        // participants legitimately select different current houses. Gameplay
        // mutations made by current-house callbacks retain their own hash owners.
        // This is not a claim that Rust's stronger hash equals native's CRC.
        // Preserve the legacy default-false hash stream while still making
        // the native ScenarioFlags 0x20 state lockstep-visible.
        if s.no_damage {
            b"scenario-no-damage-v1".hash(hasher);
        }
        // Keep the historical absent/false stream while distinguishing the
        // map-owned radar availability flag in lockstep state.
        if s.free_radar {
            b"scenario-free-radar-v1".hash(hasher);
        }
        if s.ignore_global_ai_triggers {
            b"scenario-ignore-global-ai-triggers-v1".hash(hasher);
        }
        if s.train_crate {
            b"scenario-train-crate-v1".hash(hasher);
        }
        if s.truck_crate {
            b"scenario-truck-crate-v1".hash(hasher);
        }
        if !s.tiberium_death_to_visceroid {
            b"scenario-no-tiberium-death-to-visceroid-v1".hash(hasher);
        }
        if s.vein_growth != 1 {
            b"scenario-vein-growth".hash(hasher);
            s.vein_growth.hash(hasher);
        }
        if s.ice_growth != 1 {
            b"scenario-ice-growth-v1".hash(hasher);
            s.ice_growth.hash(hasher);
        }
        // Same legacy-preserving shape for the `0x40`/`0x80` tiberium bits.
        if s.tiberium_grows_flag {
            b"scenario-tiberium-grows-v1".hash(hasher);
        }
        if s.tiberium_spreads_flag {
            b"scenario-tiberium-spreads-v1".hash(hasher);
        }
        // The gate the HarvesterImmune bit drives is gameplay-active, so a
        // session that differs in it must diverge the desync detector.
        if s.harvester_immune {
            b"scenario-harvester-immune-v1".hash(hasher);
        }
        if s.computer_slot_has_team {
            b"scenario-computer-slot-team-v1".hash(hasher);
        }
        if s.wol_tournament != 0 {
            b"scenario-wol-tournament-v1".hash(hasher);
            s.wol_tournament.hash(hasher);
        }
        if s.fixed_alliance {
            b"scenario-fixed-alliance-v1".hash(hasher);
        }
        (s.map_width, s.map_height).hash(hasher);
        s.mp_start_waypoints.len().hash(hasher);
        for (idx, cell) in &s.mp_start_waypoints {
            idx.hash(hasher);
            cell.hash(hasher);
        }
        s.start_slot_houses.len().hash(hasher);
        for (idx, owner) in &s.start_slot_houses {
            idx.hash(hasher);
            owner.hash(hasher);
        }
        house_order.hash(hasher);

        let lighting = &s.lighting;
        lighting.normal.ambient_percent.hash(hasher);
        lighting.normal.red_percent.hash(hasher);
        lighting.normal.green_percent.hash(hasher);
        lighting.normal.blue_percent.hash(hasher);
        lighting.normal.ground_units.hash(hasher);
        lighting.normal.level_units.hash(hasher);
        lighting.ion.ambient_percent.hash(hasher);
        lighting.ion.red_percent.hash(hasher);
        lighting.ion.green_percent.hash(hasher);
        lighting.ion.blue_percent.hash(hasher);
        lighting.ion.ground_units.hash(hasher);
        lighting.ion.level_units.hash(hasher);
        lighting.current_ambient.hash(hasher);
        lighting.target_ambient.hash(hasher);
        let profile_tag = |profile| match profile {
            ScenarioLightingProfile::Normal => 0u8,
            ScenarioLightingProfile::Ion => 1u8,
            ScenarioLightingProfile::Dominator => 2u8,
            ScenarioLightingProfile::Nuke => 3u8,
        };
        profile_tag(lighting.selected_profile).hash(hasher);
        lighting.transition_timer.start_frame().hash(hasher);
        lighting.transition_timer.duration().hash(hasher);
        // Appended after the original fields, and only for values other
        // than the Set_Defaults ones, so a map without `Dominator*=` keys
        // keeps its earlier hash stream.
        if lighting.dominator != ScenarioLightProfileUnits::dominator_default()
            || lighting.dominator_change_rate != 1
        {
            0x357cu16.hash(hasher);
            lighting.dominator.hash(hasher);
            lighting.dominator_change_rate.hash(hasher);
        }
        // Likewise for `NukeAmbientChangeRate=` and a flash that has run.
        if lighting.nuke_change_rate != crate::map::lighting::NUKE_CHANGE_RATE_DEFAULT
            || lighting.nuke_flash != NukeFlash::OFF
        {
            0x3578u16.hash(hasher);
            lighting.nuke_change_rate.hash(hasher);
            lighting.nuke_flash.hash(hasher);
        }
        if lighting.ambient_change_overrides != [None; 2] {
            0x1668u16.hash(hasher);
            lighting.ambient_change_overrides.hash(hasher);
        }
        if let Some(light) = lighting.ares_light {
            b"ares-sw-light-v1".hash(hasher);
            light.hash(hasher);
        }
    }

    /// Hash per-match game options for lockstep verification.
    pub(crate) fn fold_game_options(&self, hasher: &mut impl std::hash::Hasher) {
        let opts = &self.game_options;
        opts.short_game.hash(hasher);
        opts.bases.hash(hasher);
        opts.bridges_destroyable.hash(hasher);
        opts.super_weapons.hash(hasher);
        opts.build_off_ally.hash(hasher);
        opts.crates.hash(hasher);
        opts.mcv_redeploy.hash(hasher);
        opts.fog_of_war.hash(hasher);
        opts.shroud.hash(hasher);
        opts.tiberium_grows.hash(hasher);
        opts.multi_engineer.hash(hasher);
        opts.harvester_truce.hash(hasher);
        opts.ally_change_allowed.hash(hasher);
        opts.bans.hash(hasher);
        opts.starting_credits.hash(hasher);
        opts.unit_count.hash(hasher);
        opts.tech_level.hash(hasher);
        opts.game_speed.hash(hasher);
        opts.ai_difficulty.hash(hasher);
        opts.ai_players.hash(hasher);
        // VERA's own option, folded only while on, so a match without it
        // hashes as it did before the option.
        if opts.no_harvester_auto_attack {
            b"no-harvester-auto-attack-v1".hash(hasher);
        }
    }

    /// Scenario+34B4 (`[Basic] IgnoreGlobalAITriggers=`): the computer's
    /// team creation skips the global (`AIMD.INI`) AI triggers.
    pub const fn ignore_global_ai_triggers(&self) -> bool {
        self.ignore_global_ai_triggers
    }

    pub const fn train_crate(&self) -> bool {
        self.train_crate
    }

    pub const fn truck_crate(&self) -> bool {
        self.truck_crate
    }

    /// Scenario+0x34B3 (`TiberiumDeathToVisceroid`).
    pub(crate) const fn tiberium_death_to_visceroid(&self) -> bool {
        self.tiberium_death_to_visceroid
    }

    /// `ScenarioClass::Read_INI_Basic @ 0x00689E90`: the map's
    /// `TiberiumDeathToVisceroid`, else the fresh `Set_Defaults` true.
    pub(crate) fn read_map_tiberium_death_to_visceroid(&mut self, map_value: Option<bool>) {
        self.tiberium_death_to_visceroid =
            map_value.unwrap_or(tiberium_death_to_visceroid_default());
    }

    /// Scenario+34A8, which the Firestorm ice chain's Grow and Solidify read.
    pub const fn ice_growth_enabled(&self) -> bool {
        self.ice_growth != 0
    }

    /// Execute97@6DD8EE and its shared6E3B20 entry: ignore all operands.
    pub(crate) fn toggle_train_crate(&mut self) {
        self.train_crate = !self.train_crate;
    }

    /// Retained Scenario34A7; not a claim of a ported Veinhole consumer.
    pub const fn vein_growth_enabled(&self) -> bool {
        self.vein_growth != 0
    }

    /// Execute85@6DDB94/6E0250: raw low byte, no clamp.
    pub(crate) fn set_vein_growth(&mut self, value: i32) {
        self.vein_growth = value as u8;
    }

    /// Execute87@6DDBD5 and6E0290: no clamp or truth normalization.
    pub(crate) fn set_ice_growth(&mut self, value: i32) {
        self.ice_growth = value as u8;
    }

    /// Destination Basic policy, retained with the scenario across save/load.
    pub(crate) fn campaign_money_policy(&self) -> (crate::util::native_x87::NativeF64Bits, i32) {
        (
            self.carry_over_money
                .unwrap_or(crate::util::native_x87::NativeF64Bits::POSITIVE_ZERO),
            self.carry_over_cap,
        )
    }

    pub fn from_descriptor(desc: &ScenarioDescriptor) -> Self {
        Self {
            seed: u64::from(desc.seed),
            map_name: crate::map::source::portable_map_name(&desc.map_name).to_owned(),
            theater: desc.theater.clone(),
            game_mode: match desc.rule_policy.bootstrap() {
                BootstrapRuleProfile::Campaign => ScenarioGameMode::Campaign,
                BootstrapRuleProfile::Multiplayer => ScenarioGameMode::Skirmish,
            },
            multiplayer_mode_class: None,
            rule_policy: desc.rule_policy,
            observers: Vec::new(),
            network_max_ahead_frames: None,
            network_command_timing: None,
            shared_house_sources: Vec::new(),
            control_authority: ControlAuthority::default(),
            view: LocalViewIdentity::default(),
            start_header: crate::map::preview::ScenarioStartHeader::default(),
            campaign: None,
            campaign_map_stage: 0,
            input_locked: false,
            chrono_screen: crate::sim::superweapon::chrono_screen::ChronoScreenState::default(),
            scenario_pause: pause::ScenarioPause::default(),
            scenario_countdown: countdown::ScenarioCountdown::new(desc.timer_inherit),
            carry_over_money: desc.carry_over_money,
            carry_over_cap: desc.carry_over_cap.unwrap_or(0),
            started: false,
            no_damage: desc.no_damage,
            free_radar: desc.free_radar,
            ignore_global_ai_triggers: desc.ignore_global_ai_triggers,
            train_crate: desc.train_crate,
            truck_crate: desc.truck_crate,
            tiberium_death_to_visceroid: tiberium_death_to_visceroid_default(),
            ice_growth: u8::from(desc.ice_growth_enabled.unwrap_or(true)),
            vein_growth: u8::from(desc.vein_growth_enabled.unwrap_or(true)),
            tiberium_grows_flag: desc.tiberium_grows_flag,
            tiberium_spreads_flag: desc.tiberium_spreads_flag,
            harvester_immune: desc.harvester_immune,
            computer_slot_has_team: false,
            wol_tournament: 0,
            wol_squad_lists: Default::default(),
            fixed_alliance: false,
            lighting: desc.lighting,
            pixel_conversion_bounds: desc.pixel_conversion_bounds,
            map_width: desc.map_width,
            map_height: desc.map_height,
            mp_start_waypoints: desc.mp_start_waypoints.clone(),
            waypoints: BTreeMap::new(),
            start_slot_houses: BTreeMap::new(),
            victory_requested: false,
            defeat_requested: false,
            scenario_side: 0,
            game_options: GameOptions::default(),
            shroud_growth_timer: initial_map_regrowth_timer(),
            fog_regrow_timer: initial_map_regrowth_timer(),
            ice_growth_timer: None,
            tick: 0,
            total_sim_ms: 0,
            binary_frame: 0,
        }
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;
    use crate::sim::world::Simulation;

    fn shared_source_grant_fixture() -> (Simulation, InternedId) {
        use crate::sim::control_authority::ControlGrantLevel;
        use crate::sim::house_state::HouseState;

        let mut sim = Simulation::new();
        for (index, name, human) in [
            (0, "Primary", true),
            (1, "Alternate", true),
            (2, "AI", false),
        ] {
            let owner = sim.intern(name);
            sim.houses
                .register(HouseState::new(owner, index, None, human, 0, 1));
        }
        crate::sim::world::install_session_mode(
            &mut sim.session,
            &mut sim.mapgen_rng,
            ScenarioGameMode::Lan,
        );
        sim.session
            .install_shared_house_sources(vec![0, 0], Some(0));
        crate::sim::world::install_control_grants(
            &mut sim.session,
            &sim.houses,
            vec![ControlGrant {
                source: 1,
                house: 2,
                level: ControlGrantLevel::FullControl,
            }],
        )
        .unwrap();
        let target = sim.interner.get("AI").unwrap();
        (sim, target)
    }

    #[test]
    fn switching_off_lockstep_clears_the_admitted_grants() {
        let (mut sim, target) = shared_source_grant_fixture();
        assert_eq!(
            crate::sim::world::control_scope_for_source(&sim.session, &sim.houses, 1, target),
            ControlScope::FullControl
        );

        crate::sim::world::install_session_mode(
            &mut sim.session,
            &mut sim.mapgen_rng,
            ScenarioGameMode::Skirmish,
        );

        assert!(!sim.session.has_custom_control_grants());
        assert_eq!(
            crate::sim::world::control_scope_for_source(&sim.session, &sim.houses, 1, target),
            ControlScope::None
        );
        sim.session
            .validate_restored_control_grants(&sim.houses)
            .unwrap();
    }

    #[test]
    fn admitted_grants_keep_the_source_roster_but_allow_local_view_changes() {
        let (mut sim, target) = shared_source_grant_fixture();
        let hash = sim.state_hash();

        sim.session
            .install_shared_house_sources(vec![0, 1], Some(1));
        assert_eq!(sim.session.network_source_house(1), Some(0));
        assert_eq!(sim.session.local_shared_house_source(), Some(0));
        assert_eq!(
            crate::sim::world::control_scope_for_source(&sim.session, &sim.houses, 1, target),
            ControlScope::FullControl
        );

        sim.session
            .install_shared_house_sources(vec![0, 0], Some(1));
        assert_eq!(sim.session.local_shared_house_source(), Some(1));
        assert_eq!(sim.state_hash(), hash);
    }

    #[test]
    fn custom_authority_hash_distinguishes_the_admitted_source_roster_width() {
        use crate::sim::control_authority::ControlGrantLevel;
        use crate::sim::house_state::HouseState;

        let mut narrow = Simulation::new();
        for (index, (name, human)) in [("Player", true), ("Third", false)].into_iter().enumerate() {
            let id = narrow.intern(name);
            crate::sim::world::register_house(
                &mut narrow.houses,
                HouseState::new(id, index as u8, None, human, 0, 1),
            );
        }
        crate::sim::world::install_session_mode(
            &mut narrow.session,
            &mut narrow.mapgen_rng,
            ScenarioGameMode::Lan,
        );
        let added = narrow.intern("Additional");
        let mut wide = narrow.clone();
        let late_house = HouseState::new(added, 2, None, true, 0, 1);
        let grant = ControlGrant {
            source: 0,
            house: 1,
            level: ControlGrantLevel::FullControl,
        };
        narrow.install_control_grants(vec![grant]).unwrap();
        crate::sim::world::register_house(&mut narrow.houses, late_house.clone());
        crate::sim::world::register_house(&mut wide.houses, late_house);
        wide.install_control_grants(vec![grant]).unwrap();

        assert_eq!(
            narrow.control_scope_for_source(2, added),
            ControlScope::None
        );
        assert_eq!(
            wide.control_scope_for_source(2, added),
            ControlScope::OwnFull
        );
        assert_ne!(narrow.state_hash(), wide.state_hash());
        narrow
            .session
            .validate_restored_control_grants(&narrow.houses)
            .unwrap();
    }

    #[test]
    fn custom_restore_rejects_a_timing_source_outside_the_authority_roster() {
        use crate::sim::control_authority::ControlGrantLevel;
        use crate::sim::house_state::HouseState;

        let mut sim = Simulation::new();
        for (index, (name, human)) in [("Player", true), ("Ally", true), ("Third", false)]
            .into_iter()
            .enumerate()
        {
            let id = sim.intern(name);
            crate::sim::world::register_house(
                &mut sim.houses,
                HouseState::new(id, index as u8, None, human, 0, 1),
            );
        }
        crate::sim::world::install_session_mode(
            &mut sim.session,
            &mut sim.mapgen_rng,
            ScenarioGameMode::Lan,
        );
        crate::sim::world::install_network_timing(&mut sim.session, 10);
        sim.network_command_queues()
            .install_timing(0, std::num::NonZeroU8::MIN, [0, 1]);
        crate::sim::world::install_control_grants(
            &mut sim.session,
            &sim.houses,
            vec![ControlGrant {
                source: 0,
                house: 2,
                level: ControlGrantLevel::FullControl,
            }],
        )
        .unwrap();
        let mut serialized = serde_json::to_value(&sim.session).unwrap();
        serialized["control_authority"]["delegated"]["source_count"] = 1.into();
        let corrupted: ScenarioSession = serde_json::from_value(serialized).unwrap();

        assert_eq!(
            corrupted.validate_restored_control_grants(&sim.houses),
            Err(ControlGrantError::InvalidSource(1)),
        );
    }

    #[test]
    fn campaign_startup_retains_literal_rows_counter_and_identity() {
        for difficulty in 0..=2 {
            let mut sim = Simulation::from_descriptor(&ScenarioDescriptor::default());
            let hash_before = sim.state_hash();
            sim.session
                .initialize_campaign_startup(
                    difficulty,
                    7,
                    None,
                    0,
                    crate::sim::campaign_carry_over::CampaignCarryOver::CLEARED,
                    None,
                )
                .unwrap();
            assert_eq!(
                sim.projected_in_game_options_speed(),
                Some(2),
                "ordinary campaigns use Main_Tick's two-bucket speed"
            );
            assert_eq!(sim.session.campaign_mission_counter(), Some(7));
            assert_eq!(
                sim.session.campaign_house_difficulties(),
                Some((
                    HouseDifficulty::from_native(difficulty).unwrap(),
                    HouseDifficulty::from_native(2 - difficulty).unwrap(),
                ))
            );
            assert_ne!(sim.state_hash(), hash_before);
            let current = sim.interner.intern("campaign current House");
            sim.session.install_current_house(Some(current));
            let hash = sim.state_hash();
            let bytes = serde_json::to_vec(&sim.session).unwrap();
            *sim.session = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(sim.session.campaign_mission_counter(), Some(7));
            assert_eq!(sim.session.current_house(), Some(current));
            assert_eq!(sim.state_hash(), hash);
            assert_eq!(
                sim.session.initialize_campaign_startup(
                    difficulty,
                    1,
                    None,
                    0,
                    crate::sim::campaign_carry_over::CampaignCarryOver::CLEARED,
                    None,
                ),
                Err(CampaignScenarioStartupError::AlreadyInstalled)
            );
            sim.session.reset_campaign_mission_counter_on_shell_exit();
            assert_eq!(sim.session.campaign_mission_counter(), Some(1));
            assert_eq!(
                sim.session.campaign_house_difficulties(),
                Some((
                    HouseDifficulty::from_native(difficulty).unwrap(),
                    HouseDifficulty::from_native(2 - difficulty).unwrap(),
                ))
            );
            assert_eq!(sim.session.current_house(), Some(current));
        }
    }

    #[test]
    fn campaign_startup_rejects_wrong_family_and_outside_ui_rows_without_mutation() {
        let mut offline = Simulation::from_descriptor(&ScenarioDescriptor {
            rule_policy: RulePolicy::stock_multiplayer(),
            ..Default::default()
        });
        let hash = offline.state_hash();
        assert_eq!(
            offline.session.initialize_campaign_startup(
                1,
                1,
                None,
                0,
                crate::sim::campaign_carry_over::CampaignCarryOver::CLEARED,
                None,
            ),
            Err(CampaignScenarioStartupError::NonCampaignMode)
        );
        assert_eq!(offline.state_hash(), hash);
        assert_eq!(offline.session.campaign_mission_counter(), None);
        offline
            .session
            .reset_campaign_mission_counter_on_shell_exit();
        assert_eq!(offline.state_hash(), hash);

        for difficulty in [-1, 3, i32::MAX] {
            let mut sim = Simulation::from_descriptor(&ScenarioDescriptor::default());
            let hash = sim.state_hash();
            assert_eq!(
                sim.session.initialize_campaign_startup(
                    difficulty,
                    1,
                    None,
                    0,
                    crate::sim::campaign_carry_over::CampaignCarryOver::CLEARED,
                    None,
                ),
                Err(CampaignScenarioStartupError::InvalidDifficulty(difficulty))
            );
            assert_eq!(sim.state_hash(), hash);
            assert_eq!(sim.session.campaign_mission_counter(), None);
        }
    }

    #[test]
    fn cncnet_campaign_options_enter_the_session_owner_and_survive_persistence() {
        let mut sim = Simulation::from_descriptor(&ScenarioDescriptor::default());
        let options = GameOptions {
            game_speed: 5,
            build_off_ally: false,
            ..Default::default()
        };
        sim.session
            .initialize_campaign_startup(
                1,
                1,
                Some(&options),
                0,
                crate::sim::campaign_carry_over::CampaignCarryOver::CLEARED,
                None,
            )
            .unwrap();
        assert_eq!(sim.projected_in_game_options_speed(), Some(5));
        assert!(!sim.session.game_options.build_off_ally);
        let hash = sim.state_hash();
        let encoded = serde_json::to_vec(&sim.session).unwrap();
        *sim.session = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(sim.state_hash(), hash);
        assert_eq!(sim.projected_in_game_options_speed(), Some(5));
        let other = GameOptions {
            game_speed: 2,
            ..Default::default()
        };
        assert!(
            sim.session
                .initialize_campaign_startup(
                    1,
                    1,
                    Some(&other),
                    0,
                    crate::sim::campaign_carry_over::CampaignCarryOver::CLEARED,
                    None,
                )
                .is_err()
        );
        assert_eq!(
            sim.state_hash(),
            hash,
            "failed admission must not overwrite live options"
        );
    }

    #[test]
    fn campaign_startup_resets_fog_and_reads_the_authored_special_flag() {
        let options = GameOptions {
            game_speed: 5,
            fog_of_war: true,
            ..Default::default()
        };
        for (body, expected) in [("", false), ("FogOfWar=yes", true)] {
            let mut sim = Simulation::from_descriptor(&ScenarioDescriptor::default());
            let map =
                crate::rules::ini_parser::IniFile::from_str(&format!("[SpecialFlags]\n{body}"));
            let flags = crate::map::basic::parse_special_flags_section(&map);
            sim.session
                .initialize_campaign_startup(
                    1,
                    1,
                    Some(&options),
                    0,
                    crate::sim::campaign_carry_over::CampaignCarryOver::CLEARED,
                    flags.fog_of_war,
                )
                .unwrap();
            assert_eq!(sim.session.game_options().fog_of_war, expected);
            assert_eq!(sim.session.game_options().game_speed, 5);
        }
    }

    #[test]
    fn house_classification_cannot_read_local_player_control_in_lockstep() {
        let mut session = ScenarioSession::from_descriptor(&ScenarioDescriptor::default());
        let mode = ScenarioGameMode::Skirmish;
        let policy = mode
            .stock_rule_policy(None)
            .with_counts_player_control_as_human(true);
        session.install_admission(mode, None, policy);
        assert!(session.rule_policy().counts_player_control_as_human());

        session.install_admission(ScenarioGameMode::Lan, None, policy);
        assert!(!session.rule_policy().counts_player_control_as_human());
    }

    #[test]
    fn campaign_bootstrap_ignores_multiplayer_class_and_projects_lockstep_player_control() {
        let cooperative = Some(crate::skirmish_modes::MpModeClass::Cooperative);
        let profile = BootstrapRuleProfile::Campaign;
        assert_eq!(
            ScenarioGameMode::Campaign.stock_rule_policy_for_bootstrap(profile, cooperative),
            RulePolicy::stock_campaign()
        );
        for mode in [ScenarioGameMode::Lan, ScenarioGameMode::Wol] {
            let rules = mode.stock_rule_policy_for_bootstrap(profile, cooperative);
            assert_eq!(
                rules,
                RulePolicy::stock_campaign()
                    .with_allows_ownerless_terrain_logic(false)
                    .with_counts_player_control_as_human(false)
            );
        }
    }

    #[test]
    fn from_descriptor_equals_with_seed_widened() {
        let mut a = Simulation::from_descriptor(&ScenarioDescriptor {
            seed: 0xDEAD_BEEF,
            ..Default::default()
        });
        let b = Simulation::with_seed(0xDEAD_BEEF);
        assert_eq!(a.session.seed, 0xDEAD_BEEF_u64);
        assert_eq!(a.scenario_rng.state(), b.scenario_rng.state());
        assert_eq!(a.main_rng.state(), b.main_rng.state());
        assert_eq!(a.mapgen_rng.state(), b.mapgen_rng.state());
        // A production descriptor awaits its native Full_Init prefix; the
        // test/dev constructor explicitly supplies a synthetic cursor. That
        // authoritative difference must remain hashed. Compare the remaining
        // constructor state only after declaring the same fixture boundary.
        assert!(a.native_unique_ids.is_none());
        assert_eq!(b.native_unique_ids.as_ref().unwrap().current_raw(), 0);
        assert_ne!(a.state_hash(), b.state_hash());
        *a.native_unique_ids =
            Some(crate::sim::native_identity::NativeUniqueIdCursor::for_synthetic_simulation());
        assert_eq!(a.state_hash(), b.state_hash());
    }

    #[test]
    fn gsi_04_20_lighting_defaults_and_due_rungs_clamp_both_directions() {
        let mut lighting = ScenarioLightingState::default();
        assert_eq!(lighting.normal, ScenarioLightProfileUnits::normal_default());
        assert_eq!(lighting.ion, ScenarioLightProfileUnits::ion_default());
        assert_eq!(lighting.transition_timer, CdTimer::started(0, 0));

        lighting.select(ScenarioLightingProfile::Ion);
        assert!(lighting.advance_transition_if_due(0, true, 180, 20));
        assert_eq!(lighting.current_ambient, 87);
        assert_eq!(lighting.transition_timer, CdTimer::started(0, 180));

        lighting.select(ScenarioLightingProfile::Normal);
        assert!(!lighting.advance_transition_if_due(179, true, 180, 20));
        assert_eq!(lighting.current_ambient, 87);
        assert!(lighting.advance_transition_if_due(180, true, 180, 20));
        assert_eq!(lighting.current_ambient, 100);

        lighting.select(ScenarioLightingProfile::Ion);
        assert!(!lighting.advance_transition_if_due(360, false, 180, 20));
        assert_eq!(lighting.current_ambient, 100);
        assert_eq!(lighting.transition_timer, CdTimer::started(180, 180));
    }

    #[test]
    fn gsi_04_20_lighting_config_runtime_selection_and_timer_are_hashed() {
        let baseline = Simulation::new().state_hash();
        let assert_differs = |mutate: fn(&mut ScenarioLightingState)| {
            let mut sim = Simulation::new();
            mutate(&mut sim.session.lighting);
            assert_ne!(sim.state_hash(), baseline);
        };

        assert_differs(|lighting| lighting.normal.red_percent += 1);
        assert_differs(|lighting| lighting.ion.blue_percent += 1);
        assert_differs(|lighting| lighting.current_ambient -= 1);
        assert_differs(|lighting| lighting.target_ambient -= 1);
        assert_differs(|lighting| lighting.selected_profile = ScenarioLightingProfile::Ion);
        assert_differs(|lighting| lighting.transition_timer = CdTimer::from_raw(1, 0));
        assert_differs(|lighting| lighting.transition_timer = CdTimer::from_raw(0, 1));
    }

    /// AT-1: two sims constructed from the same descriptor seed stay in
    /// per-stream lockstep across 300 ticks of identical commands; a
    /// different seed diverges. The descriptor seed reaches Scenario/Main;
    /// fresh MapGen remains the same verified Seed(0) object.
    #[test]
    fn mp_sibling_rng_state_matches_after_seed_sync() {
        use crate::map::entities::{EntityCategory, MapEntity};
        use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
        use crate::sim::command::{Command, CommandEnvelope};

        fn build(seed: u32, rules: &RuleSet) -> Simulation {
            let mut sim = Simulation::from_descriptor(&ScenarioDescriptor {
                seed,
                ..Default::default()
            });
            // This synthetic fixture omits the production native Rules prefix.
            *sim.native_unique_ids =
                Some(crate::sim::native_identity::NativeUniqueIdCursor::for_synthetic_simulation());
            crate::sim::arena_fixture::flat_ground(&mut sim, rules);
            let entity = MapEntity {
                owner: "Americans".to_string(),
                type_id: "MTNK".to_string(),
                health: 256,
                cell_x: 2,
                cell_y: 2,
                facing: 64,
                category: EntityCategory::Unit,
                sub_cell: 0,
                veterancy: Some(0),
                high: false,
                mission: None,
                recruitable_a: true,
                recruitable_b: true,
                group: -1,
                follows: None,
                structure_columns: Default::default(),
                structure_ai_sellable: false,
                structure_ai_repairable: false,
                structure_online: true,
                trigger_tag: None,
            };
            sim.spawn_from_map(&[entity], Some(rules));
            sim
        }
        fn run_300(sim: &mut Simulation, rules: &RuleSet) -> Vec<Option<u64>> {
            let owner = sim.interner.get("Americans").expect("owner interned");
            (0..300u64)
                .map(|t| {
                    let cmds = if t == 5 {
                        vec![CommandEnvelope::new(
                            owner,
                            6,
                            Command::Move {
                                entity_id: 1,
                                target_rx: 20,
                                target_ry: 2,
                            },
                        )]
                    } else {
                        Vec::new()
                    };
                    sim.advance_tick(&cmds, Some(rules), None, None, 67)
                        .state_hash
                })
                .collect()
        }

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=400\nSpeed=6\nSpeedType=Track\n\
             MovementZone=Normal\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
        ))
        .expect("seed-sync fixture rules");
        let (mut a, mut b) = (build(0xA5EED, &rules), build(0xA5EED, &rules));
        assert_eq!(
            run_300(&mut a, &rules),
            run_300(&mut b, &rules),
            "same descriptor seed must produce an identical hash timeline"
        );
        assert_eq!(a.scenario_rng.state(), b.scenario_rng.state());
        assert_eq!(a.main_rng.state(), b.main_rng.state());
        assert_eq!(a.mapgen_rng.state(), b.mapgen_rng.state());

        let mut c = build(0xA5EED + 1, &rules);
        run_300(&mut c, &rules);
        assert_ne!(
            a.state_hash(),
            c.state_hash(),
            "different descriptor seeds must diverge"
        );
        assert_ne!(a.scenario_rng.state(), c.scenario_rng.state());
        assert_ne!(a.main_rng.state(), c.main_rng.state());
        assert_eq!(
            a.mapgen_rng.state(),
            c.mapgen_rng.state(),
            "descriptor seed must not alter fresh MapGen Seed(0) state"
        );
    }

    /// AT-4: scenario identity (map name, theater) is sim-resident and
    /// survives a snapshot round-trip.
    /// A -SPAWN map's rooted path differs per launch; the hash must not.
    #[test]
    fn rooted_map_paths_share_the_scenario_name_and_hash() {
        let hash = |map_name: &str| {
            let sim = Simulation::from_descriptor(&ScenarioDescriptor {
                map_name: map_name.into(),
                ..Default::default()
            });
            assert_eq!(sim.session().map_name(), "spawnmap.ini");
            sim.state_hash()
        };
        let rooted = if cfg!(windows) {
            "C:\\a\\spawnmap.ini"
        } else {
            "/a/spawnmap.ini"
        };
        assert_eq!(hash(rooted), hash("spawnmap.ini"));
    }

    #[test]
    fn scenario_identity_is_sim_resident() {
        let desc = ScenarioDescriptor {
            seed: 9,
            map_name: "tournamentb.map".into(),
            pixel_conversion_bounds: crate::util::pixel_conversion::PixelConversionBounds {
                width: 640,
                height: 480,
            },
            theater: "SNOW".into(),
            map_width: 100,
            map_height: 100,
            mp_start_waypoints: [(0u32, (10u16, 12u16)), (1, (88, 90))]
                .into_iter()
                .collect(),
            ..Default::default()
        };
        let mut sim = Simulation::from_descriptor(&desc);
        // Native in-scenario load restarts Scenario RNG from Seed0; isolate
        // descriptor persistence on that same post-load cursor.
        *sim.scenario_rng = crate::sim::rng::SimRng::new(0);
        let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 1, 2, "tournamentb.map", 0);
        let restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
            .expect("snapshot load")
            .sim;
        assert_eq!(restored.session.map_name, "tournamentb.map");
        assert_eq!(restored.session.theater, "SNOW");
        assert_eq!(
            restored.session.pixel_conversion_bounds,
            desc.pixel_conversion_bounds
        );
        assert_eq!(
            restored.session.mp_start_waypoints,
            sim.session.mp_start_waypoints
        );
        assert_eq!(restored.state_hash(), sim.state_hash());
    }

    /// AT-6: the MP start-waypoint table is hashed lockstep state — a one-cell
    /// difference diverges the desync detector — and round-trips save/load.
    #[test]
    fn mp_waypoints_round_trip_and_hash() {
        let mut desc = ScenarioDescriptor {
            seed: 11,
            map_width: 64,
            map_height: 64,
            mp_start_waypoints: [(0u32, (5u16, 5u16)), (1, (50, 50))].into_iter().collect(),
            ..Default::default()
        };
        let mut a = Simulation::from_descriptor(&desc);
        desc.mp_start_waypoints.insert(1, (50, 51)); // one waypoint, one cell off
        let b = Simulation::from_descriptor(&desc);
        assert_ne!(
            a.state_hash(),
            b.state_hash(),
            "a one-cell waypoint difference must be visible to the desync detector"
        );

        // Native in-scenario load restarts Scenario RNG from Seed0; isolate
        // waypoint persistence after the independent hash-sensitivity check.
        *a.scenario_rng = crate::sim::rng::SimRng::new(0);
        let bytes = crate::sim::snapshot::GameSnapshot::save(&a, 1, 2, "wp", 0);
        let restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
            .expect("snapshot load")
            .sim;
        assert_eq!(restored.state_hash(), a.state_hash());
    }

    #[test]
    fn free_radar_is_persistent_hashed_scenario_authority() {
        let desc = ScenarioDescriptor {
            seed: 0,
            free_radar: true,
            ..Default::default()
        };
        let sim = Simulation::from_descriptor(&desc);
        let ordinary = Simulation::from_descriptor(&ScenarioDescriptor {
            free_radar: false,
            ..desc
        });
        assert!(sim.session.free_radar);
        assert_ne!(sim.state_hash(), ordinary.state_hash());
        let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 1, 2, "radar.map", 0);
        let restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
            .expect("FreeRadar snapshot")
            .sim;
        assert!(restored.session.free_radar);
        assert_eq!(restored.state_hash(), sim.state_hash());

        let mut json = serde_json::to_value(&sim.session).unwrap();
        json.as_object_mut().unwrap().remove("free_radar");
        assert!(serde_json::from_value::<ScenarioSession>(json).is_err());
        let header = crate::sim::replay::NativeReplayHeader::new(0, "radar.map");
        assert!(
            !ScenarioDescriptor::from_native_replay_header(&header).free_radar,
            "recording header does not contain this map field"
        );
    }

    #[test]
    fn gsi_04_10_replay_scenario_no_damage_roundtrips_and_changes_hash() {
        let mut header = crate::sim::replay::NativeReplayHeader::new(0x1234_5678, "inert.map");
        header.special_flags = 0x20;
        let descriptor = ScenarioDescriptor::from_native_replay_header(&header);
        assert!(descriptor.no_damage);

        let mut inert = Simulation::from_descriptor(&descriptor);
        assert!(inert.session.no_damage);
        let mut ordinary = Simulation::from_descriptor(&ScenarioDescriptor {
            no_damage: false,
            ..descriptor.clone()
        });
        assert_ne!(inert.state_hash(), ordinary.state_hash());

        ordinary.session.no_damage = true;
        assert_eq!(inert.state_hash(), ordinary.state_hash());
        // Native in-scenario load restarts Scenario RNG from Seed0; isolate
        // no-damage persistence after the independent hash-sensitivity check.
        *inert.scenario_rng = crate::sim::rng::SimRng::new(0);
        let bytes = crate::sim::snapshot::GameSnapshot::save(&inert, 1, 2, "inert.map", 0);
        let restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
            .expect("v61 inert snapshot")
            .sim;
        assert!(restored.session.no_damage);
        assert_eq!(restored.state_hash(), inert.state_hash());
    }

    /// The `0x40`/`0x80` `TiberiumGrows`/`TiberiumSpreads` bits reach the
    /// session from the descriptor and the native replay header, are
    /// lockstep-visible, and survive a snapshot.
    #[test]
    fn gsi_09_04_tiberium_flag_bits_roundtrip_and_change_hash() {
        let mut header = crate::sim::replay::NativeReplayHeader::new(0x1234_5678, "skirmish.map");
        header.special_flags = 0xC0;
        let descriptor = ScenarioDescriptor::from_native_replay_header(&header);
        assert!(descriptor.tiberium_grows_flag);
        assert!(descriptor.tiberium_spreads_flag);
        assert!(!descriptor.no_damage);

        let mut forced = Simulation::from_descriptor(&descriptor);
        assert!(forced.session.tiberium_grows_flag && forced.session.tiberium_spreads_flag);
        let clear = Simulation::from_descriptor(&ScenarioDescriptor {
            tiberium_grows_flag: false,
            tiberium_spreads_flag: false,
            ..descriptor.clone()
        });
        assert_ne!(forced.state_hash(), clear.state_hash());
        let grows_only = Simulation::from_descriptor(&ScenarioDescriptor {
            tiberium_spreads_flag: false,
            ..descriptor.clone()
        });
        assert_ne!(forced.state_hash(), grows_only.state_hash());
        assert_ne!(clear.state_hash(), grows_only.state_hash());

        *forced.scenario_rng = crate::sim::rng::SimRng::new(0);
        let bytes = crate::sim::snapshot::GameSnapshot::save(&forced, 1, 2, "skirmish.map", 0);
        let restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
            .expect("snapshot load")
            .sim;
        assert!(restored.session.tiberium_grows_flag && restored.session.tiberium_spreads_flag);
        assert_eq!(restored.state_hash(), forced.state_hash());
    }

    /// Scenario bit `0x800` (HarvesterImmune / Harvester Truce) reaches the
    /// session from the descriptor and the native replay header, is
    /// lockstep-visible — its gate refuses candidates, so a differing
    /// session must diverge the desync detector — and survives a snapshot,
    /// with the field defaulting clear like an older snapshot's absent word.
    #[test]
    fn scenario_harvester_immune_bit_roundtrips_and_changes_hash() {
        let mut header = crate::sim::replay::NativeReplayHeader::new(0x1234_5678, "truce.map");
        header.special_flags = 0x800;
        let descriptor = ScenarioDescriptor::from_native_replay_header(&header);
        assert!(descriptor.harvester_immune);

        let mut immune = Simulation::from_descriptor(&descriptor);
        assert!(immune.session.harvester_immune);
        let clear = Simulation::from_descriptor(&ScenarioDescriptor {
            harvester_immune: false,
            ..descriptor.clone()
        });
        assert_ne!(immune.state_hash(), clear.state_hash());

        // Native in-scenario load restarts Scenario RNG from Seed0; isolate
        // the bit's persistence after the independent hash check.
        *immune.scenario_rng = crate::sim::rng::SimRng::new(0);
        let bytes = crate::sim::snapshot::GameSnapshot::save(&immune, 1, 2, "truce.map", 0);
        let restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
            .expect("snapshot load")
            .sim;
        assert!(restored.session.harvester_immune);
        assert_eq!(restored.state_hash(), immune.state_hash());

        let mut json = serde_json::to_value(&immune.session).unwrap();
        json.as_object_mut().unwrap().remove("harvester_immune");
        assert!(serde_json::from_value::<ScenarioSession>(json).is_err());
    }

    /// `[Map] Size` width plus height exactly 512 is still readable by the
    /// original; the session stores that sum as the canonical extent, so only
    /// one past it turns the map VERA-only.
    #[test]
    fn map_exceeds_original_size_holds_the_512_sum_boundary() {
        let mut sim = Simulation::new();
        sim.session.set_map_width_for_test(512);
        sim.session.set_map_height_for_test(512);
        assert!(!sim.session.map_exceeds_original_size());
        sim.session.set_map_width_for_test(513);
        sim.session.set_map_height_for_test(513);
        assert!(sim.session.map_exceeds_original_size());
    }
}

mod pause;
pub use pause::ScenarioPauseChange;
