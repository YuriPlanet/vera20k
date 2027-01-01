//! Process-resident ownership for native Rules Type registries.
//!
//! Active YR selects RULESMD/LANGRULE/ARTMD once during `Load_Game_Rules @
//! 0x0052CD70`. Cold startup constructs a partial Type registry, and later
//! preview/Full_Init rebuilds mutate or replace that same process authority.
//! VERA starts each independent network match from the cold registry so peers'
//! earlier maps cannot supply defaults to the incoming match.
//! The compatibility `RuleSet` is a projection from those sources; it is never
//! allowed to become a second registry owner.

#[cfg(all(test, tests_rules_o_z))]
#[path = "network_isolation_tests.rs"]
mod network_isolation_tests;

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;

use crate::rules::error::RulesError;
use crate::rules::ini_parser::DigestVerification;
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::{
    NativeRulesRegistryState, NativeTypeConstructionEvent, NativeTypeConstructionTrace,
    ProcessedRulesLayers, RulesLayerKind, RulesLayerStack, RulesProcessContext,
    phobos_art_image_swap_from_layers, process_native_campaign_rules_prepass,
    process_native_noncampaign_rules_prepass, process_native_rules_cold_start,
    read_native_multiplayer_country, refresh_native_multiplayer_country_bodies,
};
use crate::rules::object_type::ObjectCategory;
use crate::rules::personal_rules::PersonalRules;
use crate::rules::ruleset::RuleSet;
use crate::rules::sound_ini::{EvaRegistry, SoundRegistry};

/// Source snapshot for the optional LANGRULE input. `Selected` retains the
/// physical parse and payload length so startup and every Full_Init reset can
/// repeat ReadCCFile's Digest gate; `Prevalidated` keeps synthetic owner
/// callers' existing contract.
#[derive(Debug)]
pub(crate) enum NativeLangRuleSource {
    Prevalidated(IniFile),
    Selected(crate::rules::retail_sources::SelectedIni),
    SelectionFailed(String),
}

#[derive(Debug)]
enum NativeLangRuleRead {
    Absent,
    Accepted(IniFile),
    DigestRejected,
    /// Native short/malformed Digest comparison reads uninitialized stack
    /// tail bytes. VERA fails closed; this input remains a fidelity residual.
    DigestIndeterminate,
    /// Keep the existing optional-source parse-failure behavior distinct from
    /// physical absence. VERA skips this optional source and runs the ordinary
    /// root/mode tail; equivalence to native malformed-file handling is open.
    SelectionFailed,
}

/// Consumer-facing reduction of one [`NativeLangRuleRead`]. Only an accepted
/// read adds a LangRule layer; a rejected or indeterminate digest fails cold
/// start and suppresses the root `[ColorAdd]`/mode tail of scenario resets.
struct NativeLangRuleInputs {
    ini: Option<IniFile>,
    digest_rejected: bool,
}

impl NativeLangRuleRead {
    fn into_inputs(self) -> NativeLangRuleInputs {
        match self {
            Self::Accepted(ini) => NativeLangRuleInputs {
                ini: Some(ini),
                digest_rejected: false,
            },
            Self::DigestRejected | Self::DigestIndeterminate => NativeLangRuleInputs {
                ini: None,
                digest_rejected: true,
            },
            Self::Absent | Self::SelectionFailed => NativeLangRuleInputs {
                ini: None,
                digest_rejected: false,
            },
        }
    }
}

impl NativeLangRuleSource {
    fn read_for_process(&self) -> NativeLangRuleRead {
        match self {
            Self::Prevalidated(ini) => NativeLangRuleRead::Accepted(ini.clone()),
            Self::Selected(selected) => {
                match selected
                    .physical_ini
                    .verify_digest(selected.source.payload_len)
                {
                    DigestVerification::Empty => NativeLangRuleRead::Accepted(selected.ini.clone()),
                    DigestVerification::Valid => {
                        let mut ini = selected.ini.clone();
                        ini.remove_digest_for_checked_load();
                        NativeLangRuleRead::Accepted(ini)
                    }
                    DigestVerification::Missing | DigestVerification::Invalid => {
                        NativeLangRuleRead::DigestRejected
                    }
                    DigestVerification::Indeterminate => NativeLangRuleRead::DigestIndeterminate,
                }
            }
            Self::SelectionFailed(_) => NativeLangRuleRead::SelectionFailed,
        }
    }

    fn source_ini(&self) -> Option<&IniFile> {
        match self {
            Self::Prevalidated(ini) => Some(ini),
            Self::Selected(selected) => Some(&selected.ini),
            Self::SelectionFailed(_) => None,
        }
    }
}

/// The startup-selected INI objects reused by every later native Process call.
///
/// This is intentionally move-only. Re-reading loose files during a scenario
/// would introduce a mutation window that native's already-selected INI
/// objects do not have.
#[derive(Debug)]
pub struct NativeRulesSourceSnapshot {
    /// Logical names frozen with the selected snapshots, including MOD roots.
    rules_art_names: [String; 2],
    pub selected_rules_root: IniFile,
    langrule: Option<NativeLangRuleSource>,
    pub fixed_art: IniFile,
    /// UI slot names stay fixed, but each projection resolves its own scheme indices.
    player_colors: Option<crate::rules::ini_parser::IniSection>,
    /// ARTMD `[Movies]`, selected once by Load_Game_Rules52D121. Movie
    /// references in campaigns and Basic share these indices across reloads.
    movies: crate::rules::movies::MovieRegistry,
    /// Immutable Voc catalog selected once by Init_Game52C763..52C796.
    /// It is not a Rules layer and survives scenario Rules reconstruction.
    pub fixed_sounds: Arc<SoundRegistry>,
    /// The same immutable EVAMD catalog used by process playback.
    pub fixed_eva: Arc<EvaRegistry>,
    /// VERA's Options switches, composed over the root each scenario reads
    /// (`scenario_root`), never over the selected INIs the cold start and the
    /// shell's Country reads use. A network room swaps in its host's between
    /// games
    /// ([`NativeRulesProcessOwner::use_personal_rules`]).
    personal_rules: PersonalRules,
    /// The selected mod supplies the rules root. Preserve its historical
    /// AI default for recordings in `rules::vera_ai::mod_scenario_root`.
    mod_rules: bool,
    /// The game is an Ares game (`AssetManager::ships_ares`: it mounted
    /// `ares.mix`, or the player's Ares setting is On): Ares plays in every
    /// game this process loads (`rules::ares_switch`).
    ships_ares: bool,
    /// VERA: the player's Ares setting is Off, so no Ares key turns Ares on
    /// in a game this process loads.
    ares_keys_off: bool,
    /// VERA: the player's Kratos setting (`AssetManager::kratos_setting`),
    /// which decides `RuleSet::kratos` in every game this process loads.
    kratos_setting: crate::util::kratos_launch::KratosSetting,
    /// VERA: the player's NPatch setting (`AssetManager::npatch_setting`),
    /// which decides `RuleSet::npatch` and `RuleSet::npatch_fixes` in every
    /// game this process loads.
    npatch_setting: crate::util::npatch_launch::NpatchSetting,
    /// VERA: the player's Phobos setting (AssetManager::phobos_setting),
    /// which decides RuleSet::phobos in every game this process loads.
    phobos_setting: crate::util::phobos_launch::PhobosSetting,
}

impl NativeRulesSourceSnapshot {
    /// Rebuild the cold registry from the same immutable source selection.
    /// Load_Game_Rules52CD70 runs this before any scenario-specific reads.
    fn cold_registry(&self) -> Result<NativeTypeConstructionTrace, RulesError> {
        let NativeLangRuleInputs {
            ini: langrule,
            digest_rejected,
        } = self.langrule.as_ref().map_or_else(
            || NativeLangRuleRead::Absent.into_inputs(),
            |source| source.read_for_process().into_inputs(),
        );
        if digest_rejected {
            return Err(RulesError::LangRuleDigestRejected);
        }
        process_native_rules_cold_start(
            NativeRulesRegistryState::new(self.ships_ares),
            &self.selected_rules_root,
            &self.fixed_art,
            langrule.as_ref(),
            &self.fixed_eva,
            &self.fixed_sounds,
        )
    }
}

#[derive(Debug)]
pub enum NativeRulesRegistryOwner {
    /// Cold startup and shell constructors predate the next numeric-ID reset.
    /// Retain their chronology until that reset, while identities feed E_multi.
    BeforeReset(NativeTypeConstructionTrace),
    /// Later P/P_preview events have transferred to their numeric-ID consumer;
    /// only the continuing registry identity remains process-resident.
    Live(NativeRulesRegistryState),
    /// RMG's last real reset and Process result. Cancel retires the dialog,
    /// not these Types or process globals; a cache hit projects this envelope.
    Preview(Box<ProcessedRulesLayers>),
    /// Completed scenario Rules inputs and their same live registry. Constructor
    /// events have transferred to Scenario; save reads this owner by reference.
    Scenario(Box<ProcessedRulesLayers>),
    /// Full_Init's E_multi has run, but its first Draw still reads this live
    /// registry before Type reset. The owner retains the constructor chronology
    /// until the matching loading attempt finishes or explicitly retires it.
    PreparedNonCampaign {
        trace: NativeTypeConstructionTrace,
        identity: Arc<()>,
    },
}

impl NativeRulesRegistryOwner {
    fn registry_state(&self) -> &NativeRulesRegistryState {
        match self {
            Self::BeforeReset(trace) => trace.registry_state(),
            Self::Live(state) => state,
            Self::Preview(processed) | Self::Scenario(processed) => {
                processed.native_registry_state()
            }
            Self::PreparedNonCampaign { trace, .. } => trace.registry_state(),
        }
    }

    fn into_shell_state(self) -> (Vec<NativeTypeConstructionEvent>, NativeRulesRegistryState) {
        match self {
            Self::BeforeReset(trace) => {
                let (events, _, state) = trace.into_parts();
                (events, state)
            }
            Self::Preview(processed) => {
                let (_, trace) = (*processed).into_ini_and_native_type_construction_trace();
                let (events, _, state) = trace.into_parts();
                (events, state)
            }
            owner => (Vec::new(), owner.into_registry_state()),
        }
    }

    /// Retire the old scenario envelope while keeping its sole live Type
    /// authority for a pre-reset Rules prefix. Constructor events predate the
    /// next Scenario cursor and are deliberately discarded at this boundary.
    pub fn into_registry_state(self) -> NativeRulesRegistryState {
        match self {
            Self::BeforeReset(trace) => trace.into_registry_state_discarding_events(),
            Self::Live(state) => state,
            Self::Preview(processed) | Self::Scenario(processed) => (*processed)
                .into_ini_and_native_type_construction_trace()
                .1
                .into_registry_state_discarding_events(),
            Self::PreparedNonCampaign { .. } => {
                panic!("prepared Rules prefix requires its loading attempt's ticket")
            }
        }
    }
}

/// The one move-only native Rules authority for a process.
#[derive(Debug)]
pub struct NativeRulesProcessOwner {
    pub sources: NativeRulesSourceSnapshot,
    legacy_weather_control: bool,
    /// `None` exists only while an in-place transition is executing. Every
    /// ordinary return, including a failed Process/RuleSet parse, restores it.
    pub registry: Option<NativeRulesRegistryOwner>,
}

/// Move-only permission to consume or retire one prepared noncampaign prefix.
///
/// This ticket contains no Rules state or constructor events. Pointer identity
/// binds it to the exact preparation, including across different process owners;
/// allocating this presentation capability consumes no simulation RNG or IDs.
#[derive(Debug)]
#[must_use = "a prepared Rules prefix must be consumed or explicitly cancelled"]
pub struct NativeNonCampaignPrefixPreparation {
    identity: Arc<()>,
}

/// One constructor phase transferred to the independent native-ID cursor.
#[derive(Debug)]
pub struct NativeRulesPhaseReceipt {
    events: Vec<NativeTypeConstructionEvent>,
    allocated_super_weapon_type_count: usize,
}

impl NativeRulesPhaseReceipt {
    #[cfg(any(test, feature = "test-support"))]
    pub fn event_count(&self) -> usize {
        self.events.len()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn allocated_super_weapon_type_count(&self) -> usize {
        self.allocated_super_weapon_type_count
    }

    pub fn into_parts(self) -> (Vec<NativeTypeConstructionEvent>, usize) {
        (self.events, self.allocated_super_weapon_type_count)
    }
}

/// The exact constructor receipts on the two sides of Full_Init's destructive
/// Rules reset.
#[derive(Debug)]
pub struct NativeScenarioRulesReceipt {
    pre_reset: NativeRulesPhaseReceipt,
    post_reset: NativeRulesPhaseReceipt,
    campaign_countries: BTreeMap<usize, crate::rules::ruleset::CountryIdx>,
}

impl NativeScenarioRulesReceipt {
    /// These constructors interleave with campaign houses and their supers,
    /// after the two rules phases. Each belongs to the house that triggered it.
    pub fn take_campaign_countries(
        &mut self,
    ) -> BTreeMap<usize, crate::rules::ruleset::CountryIdx> {
        std::mem::take(&mut self.campaign_countries)
    }

    /// Constructor count for the pre-reset native pass, exposed to app tests
    /// that exercise the production Fresh_Init startup/descriptor route.
    #[cfg(any(test, feature = "test-support"))]
    pub fn pre_reset_event_count(&self) -> usize {
        self.pre_reset.event_count()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn pre_reset(&self) -> &NativeRulesPhaseReceipt {
        &self.pre_reset
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn post_reset(&self) -> &NativeRulesPhaseReceipt {
        &self.post_reset
    }

    pub fn into_parts(self) -> (NativeRulesPhaseReceipt, NativeRulesPhaseReceipt) {
        (self.pre_reset, self.post_reset)
    }
}

/// Native Process output plus the compatibility products used by current Rust
/// readers. Registry ownership has already returned to the process owner.
pub struct NativeScenarioRulesLoad {
    pub rules: RuleSet,
    processed_ini: IniFile,
    fixed_art_ini: IniFile,
    receipt: NativeScenarioRulesReceipt,
}

/// The mutually exclusive native pre-reset family and its optional source.
/// Campaigns use a basename INI and never a multiplayer mode override.
pub enum NativeScenarioRulesPrefix<'a> {
    NonCampaign(Option<&'a IniFile>),
    Campaign(Option<&'a IniFile>),
    /// Admitted generated .SED route: Full_Init's saved DL skips ClearClasses.
    RandomMap(Option<&'a IniFile>),
    /// Ordinary E_multi already ran before the first loading frame. Consume
    /// its exact chronology without clearing classes or reading root again.
    PreparedNonCampaign {
        preparation: NativeNonCampaignPrefixPreparation,
        mode_rules_override: Option<&'a IniFile>,
    },
}

impl<'a> NativeScenarioRulesPrefix<'a> {
    /// The mode's or campaign's own INI, below the map.
    pub fn named_rules(&self) -> Option<&'a IniFile> {
        match self {
            Self::NonCampaign(named) | Self::Campaign(named) | Self::RandomMap(named) => *named,
            Self::PreparedNonCampaign {
                mode_rules_override,
                ..
            } => *mode_rules_override,
        }
    }
}

impl NativeScenarioRulesLoad {
    /// Immutable Process result for dependencies reached before map generation.
    /// The constructor receipt stays in this move-only load until admission.
    pub fn rules(&self) -> &RuleSet {
        &self.rules
    }

    pub fn into_parts(self) -> (RuleSet, IniFile, IniFile, NativeScenarioRulesReceipt) {
        (
            self.rules,
            self.processed_ini,
            self.fixed_art_ini,
            self.receipt,
        )
    }
}

impl NativeRulesProcessOwner {
    /// Reproduce the animation registry of recordings made before the
    /// damaged Weather Control effects were loaded.
    pub fn use_legacy_weather_control(&mut self, legacy: bool) {
        self.legacy_weather_control = legacy;
    }

    /// Enter native cold startup from the already-selected INI snapshots, for
    /// the game this thread reads (`ares_switch::ares_way`: it ships
    /// `ares.mix` exactly when the thread reads the Ares way) with the Ares
    /// setting Auto; the game's startup takes both from its asset manager
    /// (`RetailRulesSources::into_owner`).
    ///
    /// gamemd provenance: `Load_Game_Rules @ 0x0052CD70` followed by
    /// `Init_Game @ 0x0052BA60`.
    pub fn from_cold_start_sources(
        selected_rules_root: IniFile,
        langrule: Option<IniFile>,
        fixed_art: IniFile,
        fixed_sounds: Arc<SoundRegistry>,
        fixed_eva: Arc<EvaRegistry>,
    ) -> Result<Self, RulesError> {
        Self::from_named_cold_start_sources(
            selected_rules_root,
            langrule.map(NativeLangRuleSource::Prevalidated),
            fixed_art,
            None,
            fixed_sounds,
            fixed_eva,
            ["RULESMD.INI".into(), "ARTMD.INI".into()],
            PersonalRules::default(),
            crate::rules::ares_switch::ares_way(),
            false,
            crate::util::kratos_launch::KratosSetting::Auto,
            crate::util::npatch_launch::NpatchSetting::Auto,
            crate::util::phobos_launch::PhobosSetting::Auto,
            false,
        )
    }

    /// Preserve the selector's actual logical names beside the frozen inputs.
    /// These diagnostic labels do not alter Rules processing or saved state.
    /// `ships_ares`: the game is an Ares game (`AssetManager::ships_ares`),
    /// so Ares plays and the registry reads every Rules pass the Ares way
    /// (`rules::ares_switch`); `ares_keys_off`: the player's Ares setting is
    /// Off, so no Ares key turns Ares on; `mod_rules`: the selected mod
    /// supplies the rules root (`AssetManager::mod_supplies`).
    pub(crate) fn from_named_cold_start_sources(
        selected_rules_root: IniFile,
        langrule: Option<NativeLangRuleSource>,
        fixed_art: IniFile,
        player_colors: Option<crate::rules::ini_parser::IniSection>,
        fixed_sounds: Arc<SoundRegistry>,
        fixed_eva: Arc<EvaRegistry>,
        rules_art_names: [String; 2],
        personal_rules: PersonalRules,
        ships_ares: bool,
        ares_keys_off: bool,
        kratos_setting: crate::util::kratos_launch::KratosSetting,
        npatch_setting: crate::util::npatch_launch::NpatchSetting,
        phobos_setting: crate::util::phobos_launch::PhobosSetting,
        mod_rules: bool,
    ) -> Result<Self, RulesError> {
        let movies = crate::rules::movies::MovieRegistry::from_art(&fixed_art);
        if let Some(NativeLangRuleSource::SelectionFailed(error)) = langrule.as_ref() {
            log::warn!("Optional LANGRULE.INI selection failed: {error}");
        }
        let sources = NativeRulesSourceSnapshot {
            rules_art_names,
            selected_rules_root,
            langrule,
            fixed_art,
            player_colors,
            movies,
            fixed_sounds,
            fixed_eva,
            personal_rules,
            ships_ares,
            ares_keys_off,
            kratos_setting,
            npatch_setting,
            phobos_setting,
            mod_rules,
        };
        let cold_trace = sources.cold_registry()?;
        Ok(Self {
            sources,
            legacy_weather_control: false,
            registry: Some(NativeRulesRegistryOwner::BeforeReset(cold_trace)),
        })
    }

    /// A new network game starts from the same Rules state as a fresh process.
    /// Native Reset6686C0 deliberately keeps Rules scalars and Tiberium objects;
    /// carrying them across independent peers makes earlier maps affect play.
    /// This VERA network boundary replaces only the live registry, preserving
    /// selected sources, fixed audio and the incoming room's personal rules.
    /// Offline loads continue through their native retaining reset.
    pub fn reset_for_network_match(&mut self) -> Result<(), RulesError> {
        self.assert_no_prepared_prefix();
        let cold = self.sources.cold_registry()?;
        self.registry = Some(NativeRulesRegistryOwner::BeforeReset(cold));
        Ok(())
    }

    /// The same cold start for a game that ships `ares.mix` (or not): it
    /// plays Ares and reads its Rules the Ares way. Call it on a fresh owner,
    /// before any later Process call, which the cold start it redoes drops.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_ares_mix(self, ships_ares: bool) -> Self {
        if ships_ares == self.sources.ships_ares {
            return self;
        }
        let sources = self.sources;
        Self::from_named_cold_start_sources(
            sources.selected_rules_root,
            sources.langrule,
            sources.fixed_art,
            sources.player_colors,
            sources.fixed_sounds,
            sources.fixed_eva,
            sources.rules_art_names,
            sources.personal_rules,
            ships_ares,
            sources.ares_keys_off,
            sources.kratos_setting,
            sources.npatch_setting,
            sources.phobos_setting,
            sources.mod_rules,
        )
        .expect("the same sources cold-started once already")
    }

    /// VERA: the owner of a launch whose Ares setting is Off: no Ares key
    /// turns Ares on in the games it loads.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_ares_keys_off(mut self, off: bool) -> Self {
        self.sources.ares_keys_off = off;
        self
    }

    /// Session6980C0/475540 against the retained process INI. This mutates the
    /// one live registry before PrepareSession's separate Country body pass.
    /// VERA: the selected root without the Options switches, so every player's
    /// shell registry is the same whichever rules a room plays; Full_Init's
    /// Country prepass reads them.
    pub fn read_multiplayer_country(&mut self, settings: &IniFile, current: i32) -> i32 {
        self.assert_no_prepared_prefix();
        let (events, state) = self
            .registry
            .take()
            .expect("Rules transition reentered")
            .into_shell_state();
        let (index, mut trace) = read_native_multiplayer_country(
            state,
            &self.sources.selected_rules_root,
            settings,
            current,
        );
        trace.prepend_events(events);
        self.registry = Some(NativeRulesRegistryOwner::BeforeReset(trace));
        index
    }

    /// PrepareSession52E123; intentionally separate from D7's6980C0 call.
    pub fn refresh_multiplayer_country_bodies(&mut self) {
        self.assert_no_prepared_prefix();
        let (events, state) = self
            .registry
            .take()
            .expect("Rules transition reentered")
            .into_shell_state();
        let mut trace =
            refresh_native_multiplayer_country_bodies(state, &self.sources.selected_rules_root);
        trace.prepend_events(events);
        self.registry = Some(NativeRulesRegistryOwner::BeforeReset(trace));
    }

    pub fn multiplayer_countries(&self) -> impl Iterator<Item = (&str, Option<&str>)> {
        self.registry
            .as_ref()
            .expect("Rules transition reentered")
            .registry_state()
            .country_projection()
            .map(|(id, body, ..)| (id, body.read_name("Name", 0x31)))
    }

    /// Every retained country's Ares `File.Flag=` (stock/unknown defaults
    /// included), deduplicated case-insensitively for shell atlas loading.
    pub fn country_flag_files(&self) -> Vec<String> {
        let state = self
            .registry
            .as_ref()
            .expect("Rules transition reentered")
            .registry_state();
        let mut files = Vec::new();
        for (_, _, _, _, _, country) in state.country_projection() {
            let Some(flag) = country.presentation().flag.as_deref() else {
                continue;
            };
            if !files
                .iter()
                .any(|existing: &String| existing.eq_ignore_ascii_case(flag))
            {
                files.push(flag.to_owned());
            }
        }
        files
    }

    /// Rows consumed by the Ares weighted country picker: native Country
    /// sequence index, registry ID, Name, Multiplay gate and both weights.
    /// Values come from the same retained Country extension as the shell
    /// flag/status projection.
    pub fn country_random_rows(&self) -> Vec<(u32, &str, Option<&str>, bool, i32, i32)> {
        let state = self
            .registry
            .as_ref()
            .expect("Rules transition reentered")
            .registry_state();
        state
            .country_projection()
            .enumerate()
            .map(|(index, (id, body, _, _, _, country))| {
                let presentation = country.presentation();
                (
                    u32::try_from(index).unwrap_or(u32::MAX),
                    id,
                    body.read_name("Name", 0x31),
                    body.read_bool("Multiplay", false),
                    presentation.random_weight,
                    presentation.ai_weight(),
                )
            })
            .collect()
    }

    /// The live registry's SideExt for a side index: `None` for a negative or
    /// unallocated side, where the native hooks skip (`Scenario+0x34B8` < 0).
    /// The score shells read it before any match Rules projection exists.
    /// A stock three-side game has none; sides 3 and later get the initialized
    /// extra-side defaults without Ares.
    fn side_extension(
        &self,
        side: i32,
    ) -> Option<&crate::rules::ares_side_extension::AresSideExtension> {
        let extension = self
            .registry
            .as_ref()
            .expect("Rules transition reentered")
            .registry_state()
            .side_projection()
            .nth(usize::try_from(side).ok()?)?
            .1;
        extension.or_else(|| {
            (side >= 3).then(
                crate::rules::ares_side_extension::AresSideExtension::extra_side_defaults_shared,
            )
        })
    }

    /// The side's score theme, or `None` where gamemd pushes its literal
    /// `SCORE` name (`0x0082FEBC`): a side with no SideExt, which is only a
    /// stock three-side game's sides 0-2.
    pub fn side_score_theme(
        &self,
        side: i32,
        theme: crate::rules::ruleset::ScoreTheme,
    ) -> Option<&str> {
        self.side_extension(side)?.score_theme(theme)
    }

    /// The side's `DialogBackground.Image/.Palette` names for the shell dialog
    /// chrome ([`AresSideExtension::dialog_background`]), or `None` to keep
    /// the stock per-side backgrounds: a side with no SideExt, or one that
    /// leaves either name unset (including the extra-side defaults).
    ///
    /// [`AresSideExtension::dialog_background`]: crate::rules::ares_side_extension::AresSideExtension::dialog_background
    pub fn side_dialog_background(&self, side: i32) -> Option<(&str, &str)> {
        self.side_extension(side)?.dialog_background()
    }

    /// The side's seven score-screen file names (SideExt `+0x98..+0x158`).
    /// Rules read the stock way and a negative or unallocated side leave every
    /// field `None`, so the callers keep their fixed tables. Extra Sides read
    /// the same Ares names whether Ares or NPatch is the active extension.
    pub fn side_score_art(&self, side: i32) -> crate::rules::ruleset::SideScoreArt<'_> {
        self.side_extension(side)
            .map(crate::rules::ares_side_extension::AresSideExtension::score_art)
            .unwrap_or_default()
    }

    /// `Game_GetFlagSurface @ 0x1001DCE0` for a shell HouseType country index:
    /// that country's `File.Flag`, or the `rani.pcx` null-surface branch when
    /// the file is cleared. `None` when no Country holds that index.
    pub fn country_flag_surface(&self, index: u16) -> Option<&str> {
        let id = self.country_name(i32::from(index))?;
        let state = self
            .registry
            .as_ref()
            .expect("Rules transition reentered")
            .registry_state();
        state
            .country_projection()
            .find(|(candidate, ..)| candidate.eq_ignore_ascii_case(id))
            .map(|(_, _, _, _, _, country)| {
                country
                    .presentation()
                    .flag
                    .as_deref()
                    .unwrap_or(crate::rules::ruleset::STOCK_UNKNOWN_INSIGNIA)
            })
    }

    pub fn country_name(&self, index: i32) -> Option<&str> {
        self.multiplayer_countries()
            .nth(usize::try_from(index).ok()?)
            .map(|(id, _)| id)
    }

    /// Whether this process reads its Rules the Ares way: its game ships
    /// `ares.mix` (`AssetManager::ships_ares`). Every registry it makes or
    /// restores reads that way, so the loading screen and theme take their
    /// Ares form by it before a RuleSet exists.
    pub fn reads_ares_way(&self) -> bool {
        self.sources.ships_ares
    }

    /// Ares loading hooks read the actual retained Country before Full_Init
    /// destroys the registry. Consumers clone this view once per loading attempt.
    pub fn country_loading(
        &self,
        index: crate::rules::ruleset::CountryIdx,
    ) -> Option<(&crate::rules::country_loading::AresCountryLoading, i32)> {
        self.registry
            .as_ref()
            .expect("Rules transition reentered")
            .registry_state()
            .country_projection()
            .nth(usize::from(index.0))
            .map(|(_, _, _, side, _, country)| (country.loading(), side))
    }

    /// Ares1002FB80 reads the retained Country's Side then Country directly
    /// from CCINI_Rules887048 before Read_Scenario684620. These names use
    /// ReadTheme4758F0's ReadString128; ThemeRuntime owns name/default binding.
    /// Mode/map Process projections and ParentCountry are not read here.
    pub fn loading_theme_names(
        &self,
        country: crate::rules::ruleset::CountryIdx,
    ) -> [Option<String>; 2] {
        let state = self
            .registry
            .as_ref()
            .expect("Rules transition reentered")
            .registry_state();
        let Some((country, _, _, side, ..)) =
            state.country_projection().nth(usize::from(country.0))
        else {
            return [None, None];
        };
        let root = self.scenario_root();
        let read = |id: &str| {
            root.section(id)
                .and_then(|section| section.read_name("LoadingTheme", 128))
                .map(str::to_owned)
        };
        let side = usize::try_from(side)
            .ok()
            .and_then(|index| state.side_projection().nth(index))
            .and_then(|(name, _)| read(name));
        [side, read(country)]
    }

    /// Early Ares6847B7 loading color, resolved against this same retained
    /// registry before E_multi or the later mode/map Rules reset can change it.
    /// `None` when the Country sets no color, leaving the stock side color.
    pub fn country_loading_text_hsv(
        &self,
        index: crate::rules::ruleset::CountryIdx,
    ) -> Option<[u8; 3]> {
        let (loading, _) = self.country_loading(index)?;
        self.registry
            .as_ref()
            .expect("Rules transition reentered")
            .registry_state()
            .loading_text_hsv(loading.color_index())
    }

    /// Refresh derived frontend country/side fields without replaying Process
    /// or allocating through the compatibility RuleSet. The projection follows
    /// the way the registry's Rules were read (`ares_switch::ares_way`).
    pub fn project_multiplayer_countries(&self, rules: &mut RuleSet) {
        let registry = self
            .registry
            .as_ref()
            .expect("Rules transition reentered")
            .registry_state();
        let _ares_way = crate::rules::ares_switch::read_ares_way(registry.reads_ares_way());
        rules.refresh_country_side_projection(
            registry.country_projection(),
            registry.side_projection(),
        );
    }

    /// The same immutable catalog used by process playback; never replaced by
    /// Rules reconstruction or asset-manager recovery.
    #[cfg(any(test, feature = "test-support"))]
    pub fn fixed_sounds(&self) -> &Arc<SoundRegistry> {
        &self.sources.fixed_sounds
    }

    /// Bind the same player colour slots for the shell, a fresh game and a load.
    pub(crate) fn project_rules(
        &self,
        processed: &ProcessedRulesLayers,
    ) -> Result<Box<RuleSet>, RulesError> {
        let mut rules = RuleSet::boxed_from_processed_rules(processed)?;
        if let Some(colors) = &self.sources.player_colors {
            rules.apply_player_colors(colors);
        }
        Ok(rules)
    }

    /// Finish the projection's sound and EVA bindings, read the way the
    /// processed Rules were read (`ares_switch::ares_way`).
    pub fn bind_type_audio_references(
        &self,
        rules: &mut RuleSet,
        processed: &ProcessedRulesLayers,
    ) {
        let _ares_way = crate::rules::ares_switch::read_ares_way(
            processed.native_registry_state().reads_ares_way(),
        );
        rules.bind_type_sound_references(processed, &self.sources.fixed_sounds);
        rules.bind_terrain_type_sound_references(processed, &self.sources.fixed_sounds);
        rules.bind_type_eva_references(processed.ini(), &self.sources.fixed_eva);
    }

    /// Immutable startup-selected root for consumers with a root-only native read.
    pub fn selected_rules_root(&self) -> &IniFile {
        &self.sources.selected_rules_root
    }

    /// VERA's Options switches as played, for the network rules digest
    /// (`ProcessAssets::multiplayer_rules_digest`).
    pub fn personal_rules_compatibility_crc(&self) -> Option<u32> {
        self.sources.personal_rules.compatibility_crc()
    }

    /// VERA: play the switches `rules` from the next scenario on, as a network
    /// match plays its room's. Scenario roots compose them, so the one registry
    /// and everything the shell read into it stay as they are.
    pub fn use_personal_rules(&mut self, rules: PersonalRules) {
        self.sources.personal_rules = rules;
    }

    /// Effective simulation switches at the admitted scenario root.
    pub fn personal_rules(&self) -> &PersonalRules {
        &self.sources.personal_rules
    }

    /// VERA: play the Phobos setting `setting` from the next scenario on, as
    /// a replay plays the setting it was recorded with.
    pub fn use_phobos_setting(&mut self, setting: crate::util::phobos_launch::PhobosSetting) {
        self.sources.phobos_setting = setting;
    }

    /// Effective Phobos setting at the admitted scenario root.
    pub fn phobos_setting(&self) -> crate::util::phobos_launch::PhobosSetting {
        self.sources.phobos_setting
    }

    /// The skirmish Game Options' Terrain Deformation box, read by the next scenario.
    pub fn set_terrain_deformation(&mut self, on: bool) {
        self.sources.personal_rules.set_terrain_deformation(on);
    }

    /// The skirmish Game Options' Superweapon Limit, read by the next scenario.
    pub fn set_superweapon_limit(&mut self, limit: i32) {
        self.sources.personal_rules.set_superweapon_limit(limit);
    }

    /// The Game Options' Superweapons page, read by the next scenario.
    pub fn set_superweapon_limits(
        &mut self,
        limits: &std::collections::BTreeMap<String, u8>,
    ) {
        self.sources.personal_rules.clear_superweapon_limits();
        for (name, limit) in limits {
            self.sources
                .personal_rules
                .set_superweapon_limit_for(name, i32::from(*limit));
        }
    }

    /// The skirmish Game Options' crate count/regen and Tiberium value/growth
    /// overrides, read by the next offline scenario.
    pub fn set_crate_and_tiberium_settings(
        &mut self,
        crate_maximum: i32,
        crate_minimum: i32,
        crate_regen_minutes: i32,
        tiberium_value_percent: u16,
        tiberium_growth_percent: u16,
    ) {
        let rules = &mut self.sources.personal_rules;
        rules.set_crate_maximum(crate_maximum);
        rules.set_crate_minimum(crate_minimum);
        rules.set_crate_regen_minutes(crate_regen_minutes);
        rules.set_tiberium_value_percent(tiberium_value_percent);
        rules.set_tiberium_growth_percent(tiberium_growth_percent);
    }

    /// The Options page's Building Production Queue, read by the next scenario.
    pub fn set_building_production_queue(&mut self, on: bool) {
        self.sources
            .personal_rules
            .set_building_production_queue(on);
    }

    /// The skirmish Game Options' Fix Original Gameplay Bugs box, read by the
    /// next scenario.
    pub fn set_fix_original_bugs(&mut self, on: bool) {
        self.sources.personal_rules.set_fix_original_bugs(on);
    }

    /// The skirmish/multiplayer Game Options' Unit Rebalance box, read by the
    /// next scenario.
    pub fn set_unit_rebalance(&mut self, on: bool) {
        self.sources.personal_rules.set_unit_rebalance(on);
    }

    /// The skirmish Game Options' Dropships box, read by the next scenario.
    pub fn set_dropship_loadout(&mut self, on: bool) {
        self.sources.personal_rules.set_dropship_loadout(on);
    }

    pub fn set_production_queue_limit(&mut self, total: i32) {
        self.sources
            .personal_rules
            .set_production_queue_limit(total);
    }

    pub fn set_retail_pathfinding(&mut self, on: bool) {
        self.sources.personal_rules.set_retail_pathfinding(on);
    }

    /// Experimental per-factory independent queues, read by the next scenario.
    pub fn set_per_factory_queues(&mut self, on: bool) {
        self.sources.personal_rules.set_per_factory_queues(on);
    }

    /// The Allow Automation switch (`AutomationAllowed`, RFC 0001 6i), read by
    /// the next scenario.
    pub fn set_automation_allowed(&mut self, on: bool) {
        self.sources.personal_rules.set_automation_allowed(on);
    }

    /// The root every scenario's Rules start from: the selected root with the
    /// Options switches applied, and for a root the selected mod supplies
    /// VERA AI's default (`rules::vera_ai::mod_scenario_root`).
    pub fn scenario_root(&self) -> Cow<'_, IniFile> {
        let root = self
            .sources
            .personal_rules
            .scenario_root(&self.sources.selected_rules_root);
        if self.sources.mod_rules {
            crate::rules::vera_ai::mod_scenario_root(root)
        } else {
            root
        }
    }

    /// Fixed ART snapshot, unaffected by mode/map Rules passes.
    pub fn fixed_art(&self) -> &IniFile {
        &self.sources.fixed_art
    }

    pub fn movies(&self) -> &crate::rules::movies::MovieRegistry {
        &self.sources.movies
    }

    /// Parsed-cache hashes of the actual frozen process sources. These are
    /// not byte SHA256 values and do not reopen files after source selection.
    pub fn selected_source_ini_hashes(&self) -> [(&str, Option<u64>); 3] {
        [
            (
                &self.sources.rules_art_names[0],
                Some(self.sources.selected_rules_root.content_hash()),
            ),
            (
                "LANGRULE.INI",
                self.sources
                    .langrule
                    .as_ref()
                    .and_then(|source| source.source_ini().map(IniFile::content_hash)),
            ),
            (
                &self.sources.rules_art_names[1],
                Some(self.sources.fixed_art.content_hash()),
            ),
        ]
    }

    /// Multiplayer agreement follows the frozen process sources, including
    /// LANGRULE. Reopening those files would hash different state from the
    /// sources Full_Init686B20 actually consumes. The root is digested as
    /// scenarios read it, with the Options switches applied.
    pub fn multiplayer_source_digests(&self) -> [Option<String>; 3] {
        [
            Some(self.scenario_root().multiplayer_digest()),
            self.sources
                .langrule
                .as_ref()
                .and_then(|source| source.source_ini().map(IniFile::multiplayer_digest)),
            // VERA's drawing keys do not count (`art_data::VERA_ART_KEYS`).
            Some(crate::rules::art_data::art_multiplayer_digest(
                &self.sources.fixed_art,
            )),
        ]
    }

    /// RulesLoad675210/type hierarchy581F50 restore the reached native fields.
    /// The VERA envelope stores the existing processed state, including fields
    /// that cannot be recovered by parsing a merged INI or replaying Full_Init.
    pub fn saved_scenario_rules(&self) -> Option<&ProcessedRulesLayers> {
        match self.registry.as_ref()? {
            NativeRulesRegistryOwner::Scenario(processed) => Some(processed.as_ref()),
            NativeRulesRegistryOwner::BeforeReset(_)
            | NativeRulesRegistryOwner::Live(_)
            | NativeRulesRegistryOwner::Preview(_) => None,
            NativeRulesRegistryOwner::PreparedNonCampaign { .. } => None,
        }
    }

    /// TerrainReadMap71CAD2 -> FindOrAllocate71E2A0 mutates the continuing
    /// family registry, then TerrainCtor71CB6E spends its own identity. The
    /// caller consumes the move-only new-Type receipt before that instance.
    pub fn find_or_allocate_map_terrain_type(
        &mut self,
        incoming: &str,
        rules: &mut RuleSet,
    ) -> Result<Option<(String, Option<NativeTypeConstructionEvent>)>, RulesError> {
        let Some(NativeRulesRegistryOwner::Scenario(processed)) = self.registry.as_mut() else {
            return Err(RulesError::MissingScenarioRegistry);
        };
        let Some((terrain, constructor)) = processed.find_or_allocate_map_terrain_type(incoming)
        else {
            return Ok(None);
        };
        let name = terrain.name.clone();
        if constructor.is_some() {
            rules.install_map_terrain_type(terrain);
        }
        Ok(Some((name, constructor)))
    }

    /// Prepare the compatibility projection without mutating process authority.
    /// The shared app loader subsequently binds current ART/theater assets.
    pub fn project_saved_scenario_rules(
        &self,
        processed: &ProcessedRulesLayers,
    ) -> Result<RuleSet, RulesError> {
        // A game reads its Rules one way, the way it says by shipping
        // `ares.mix` or not (`AssetManager::ships_ares`): Rules read the other
        // way are another game's.
        if processed.native_registry_state().reads_ares_way() != self.sources.ships_ares {
            return Err(RulesError::InvalidSavedState(if self.sources.ships_ares {
                "saved Rules are from a game without Ares, and the game now open ships ares.mix"
            } else {
                "saved Rules are from a game with Ares (ares.mix), which the game now open is not"
            }));
        }
        processed.validate_saved_state()?;
        let mut rules = self.project_rules(processed)?;
        rules.match_cheat=processed.saved_match_cheat()?;
        if rules.match_cheat().is_some_and(|p|p.any_mobile_clones()) && (rules.ares_form() || rules.npatch()) {
            return Err(RulesError::InvalidSavedState("stock mobile clones do not support Ares or NPatch"));
        }
        if rules.match_cheat().is_some_and(|p|p.income()!=1) && rules.ares_form() {
            return Err(RulesError::InvalidSavedState("match income profile does not support Ares storage"));
        }
        self.bind_type_audio_references(&mut rules, processed);
        Ok(*rules)
    }

    /// Commit the validated saved registry, replacing the outgoing authority.
    /// Deserialization excludes constructor receipts, so load cannot replay IDs.
    pub fn install_saved_scenario_rules(&mut self, mut processed: ProcessedRulesLayers) {
        self.assert_no_prepared_prefix();
        processed.restore_building_drop(&self.sources.fixed_sounds);
        self.registry = Some(NativeRulesRegistryOwner::Scenario(Box::new(processed)));
    }

    /// Consume the outgoing Simulation's runtime Rules writes once that
    /// scenario has retired. While a match is live Simulation owns changes;
    /// this process owner receives them only for the next pre-reset Process.
    /// Each update identifies one exact-category, exact-case native stored ID.
    /// All identities/slots are validated before any current field is changed.
    /// Ambient inputs survive Type reset; reached AudioVisual reads replace them.
    ///
    /// Native714570 reads the current field before Full_Init6876AC enters
    /// Reset6686C0. That reset deletes old TechnoTypes; new711082 constructors
    /// start at255, so these values are never transplanted by name across it.
    /// The retired envelope is no longer available to `saved_scenario_rules`.
    pub fn consume_outgoing_scenario_rules(
        &mut self,
        updates: impl IntoIterator<Item = (ObjectCategory, String, i32)>,
        ambient_change: [Option<crate::util::native_x87::NativeF64Bits>; 2],
        upgrade_art_names: impl IntoIterator<Item = (String, u8, String)>,
        voxel_damage: impl IntoIterator<Item = (String, i32)>,
    ) -> Result<(), RulesError> {
        self.assert_no_prepared_prefix();
        let mut registry = self
            .registry
            .take()
            .expect("native Rules registry transition may not be re-entered")
            .into_registry_state();
        let result =
            registry.consume_outgoing_type_runtime_fields(updates, upgrade_art_names, voxel_damage);
        if result.is_ok() {
            registry.consume_outgoing_ambient_change_inputs(ambient_change);
        }
        self.registry = Some(NativeRulesRegistryOwner::Live(registry));
        result
    }

    /// Build the shell-facing compatibility projection without changing the
    /// one native registry owner.
    pub fn startup_compatibility_projection(&self) -> Result<ProcessedRulesLayers, RulesError> {
        let NativeLangRuleInputs { ini: langrule, .. } =
            self.read_langrule_for_process().into_inputs();
        self.startup_layers(langrule.as_ref())
            .process_with_fixed_art_and_registry_state_recovering(
                &self.sources.fixed_art,
                NativeRulesRegistryState::new(self.sources.ships_ares),
                RulesProcessContext::Ordinary,
                &self.sources.fixed_eva,
                &self.sources.fixed_sounds,
            )
            .map_err(|failure| failure.into_parts().0)
    }

    /// Read-only prospective inputs for an offline generation. Actual Generate
    /// uses `prepare_random_map_preview` and retains its full result.
    /// Carry the process-global Powerups, land and sound inputs into this
    /// temporary source projection; no live table or registry is replaced.
    pub fn random_map_preview_projection(
        &self,
        mode_rules_override: Option<&IniFile>,
        theater_name: &str,
    ) -> Result<ProcessedRulesLayers, RulesError> {
        let state = self
            .registry
            .as_ref()
            .expect("Rules transition reentered")
            .registry_state()
            .retained_random_map_projection_seed();
        self.random_map_projection_from_state(state, mode_rules_override, theater_name)
    }

    /// Network seed agreement must describe a fresh game's generation, not
    /// globals written by the previous map. This has no live registry writes.
    pub fn network_random_map_preview_projection(
        &self,
        mode_rules_override: Option<&IniFile>,
        theater_name: &str,
    ) -> Result<ProcessedRulesLayers, RulesError> {
        let state = self
            .sources
            .cold_registry()?
            .into_registry_state_discarding_events();
        self.random_map_projection_from_state(state, mode_rules_override, theater_name)
    }

    fn random_map_projection_from_state(
        &self,
        state: NativeRulesRegistryState,
        mode_rules_override: Option<&IniFile>,
        theater_name: &str,
    ) -> Result<ProcessedRulesLayers, RulesError> {
        let (layers, skip_root_color_add_and_mode) =
            self.random_map_preview_layers(mode_rules_override);
        layers
            .process_with_fixed_art_and_registry_state_recovering(
                &self.sources.fixed_art,
                state,
                RulesProcessContext::ScenarioReset {
                    theater: crate::rules::object_image::ImageTheater::from_name(theater_name),
                    skip_root_color_add_and_mode,
                },
                &self.sources.fixed_eva,
                &self.sources.fixed_sounds,
            )
            .map_err(|failure| failure.into_parts().0)
    }

    /// A network preview is recreated from the same cold Rules inputs as its
    /// accepted .SED load. Offline previews retain the native cache behavior.
    pub fn prepare_network_random_map_preview(
        &mut self,
        mode_rules_override: Option<&IniFile>,
        theater_name: &str,
    ) -> Result<(), RulesError> {
        self.reset_for_network_match()?;
        self.prepare_random_map_preview(mode_rules_override, theater_name, true)
    }

    /// RMG599650 resets the actual Type registries at59A0F0 only on a cache
    /// miss. Powerups keeps raw animation indices across that reset, so its
    /// table and the rebuilt registry must remain under this same owner.
    /// Root, accepted LANG and committed Session mode follow6686C0; the
    /// synthetic map and Full_Init's E_multi do not run on this preview arm.
    pub fn prepare_random_map_preview(
        &mut self,
        mode_rules_override: Option<&IniFile>,
        theater_name: &str,
        reinitialize: bool,
    ) -> Result<(), RulesError> {
        self.assert_no_prepared_prefix();
        if !reinitialize {
            let Some(NativeRulesRegistryOwner::Preview(processed)) = self.registry.as_mut() else {
                panic!("RMG cache hit requires its retained Rules result")
            };
            // Every Generate calls683610 at599B23, which resets Scenario+214
            // at683633 before the cache gate. Old preview Type IDs expire;
            // the59A0E2 hit constructs no new Types and spends no Scenario RNG.
            let _ = processed.take_constructor_events();
            return Ok(());
        }

        let (layers, skip_root_color_add_and_mode) =
            self.random_map_preview_layers(mode_rules_override);
        let state = self.take_pre_reset_state(false);
        match layers.process_with_fixed_art_and_registry_state_recovering(
            &self.sources.fixed_art,
            state,
            RulesProcessContext::ScenarioReset {
                theater: crate::rules::object_image::ImageTheater::from_name(theater_name),
                skip_root_color_add_and_mode,
            },
            &self.sources.fixed_eva,
            &self.sources.fixed_sounds,
        ) {
            Ok(processed) => {
                self.registry = Some(NativeRulesRegistryOwner::Preview(Box::new(processed)));
                Ok(())
            }
            Err(failure) => {
                let (error, partial_trace) = failure.into_parts();
                // Keep reached writes and this preview's chronology even when
                // a later reader fails. The next numeric reset retires events.
                self.registry = Some(NativeRulesRegistryOwner::BeforeReset(partial_trace));
                Err(error)
            }
        }
    }

    /// Immutable view of the last real RMG Process. Dialog cancellation leaves
    /// this owner in place; the next reset or scenario load replaces its view.
    pub fn prepared_random_map_rules(&self) -> Option<&ProcessedRulesLayers> {
        match self.registry.as_ref()? {
            NativeRulesRegistryOwner::Preview(processed) => Some(processed),
            _ => None,
        }
    }

    fn random_map_preview_layers(
        &self,
        mode_rules_override: Option<&IniFile>,
    ) -> (RulesLayerStack, bool) {
        let NativeLangRuleInputs {
            ini: langrule,
            digest_rejected: skip_root_color_add_and_mode,
        } = self.read_langrule_for_process().into_inputs();
        let mut layers = self.startup_layers(langrule.as_ref());
        if !skip_root_color_add_and_mode && let Some(mode) = mode_rules_override {
            layers.push(RulesLayerKind::GameMode, mode.clone());
        }
        (layers, skip_root_color_add_and_mode)
    }

    /// Run ordinary Full_Init's pre-reset E_multi exactly once, before Draw.
    ///
    /// Original68741D/68742E/687451 read root Countries, General and Country
    /// bodies; Draw687588 then observes those fields before TypeReset6876AC.
    /// Ares6847B7/1002F8F0 color and552D58/1001E0E0 PAL consumers run earlier.
    /// The app must transfer any retired scene's runtime Rules writes first.
    /// Generated RMG saved-DL admission deliberately keeps its existing path.
    pub fn prepare_noncampaign_scenario_prefix(&mut self) -> NativeNonCampaignPrefixPreparation {
        let state = self.take_pre_reset_state(true);
        let trace = process_native_noncampaign_rules_prepass(state, &self.scenario_root());
        let identity = Arc::new(());
        self.registry = Some(NativeRulesRegistryOwner::PreparedNonCampaign {
            trace,
            identity: Arc::clone(&identity),
        });
        NativeNonCampaignPrefixPreparation { identity }
    }

    /// Retire an attempt which will not reach the destructive Type reset.
    ///
    /// Keep the actual post-prefix registry, including consumed Country parent
    /// flags. Its unconsumed constructor chronology belongs to this cancelled
    /// attempt and must not be replayed by the next Scenario's numeric cursor.
    pub fn cancel_prepared_noncampaign_scenario_prefix(
        &mut self,
        preparation: NativeNonCampaignPrefixPreparation,
    ) {
        let trace = self.take_prepared_noncampaign_trace(preparation);
        self.registry = Some(NativeRulesRegistryOwner::Live(
            trace.into_registry_state_discarding_events(),
        ));
    }

    fn assert_no_prepared_prefix(&self) {
        assert!(
            !matches!(
                self.registry.as_ref(),
                Some(NativeRulesRegistryOwner::PreparedNonCampaign { .. })
            ),
            "prepared Rules prefix must be consumed or cancelled before another Rules mutation"
        );
    }

    /// The same pre-reset ownership transfer serves both atomic loading and
    /// first-frame preparation. Check before take so a rejected transition
    /// cannot drop the pending trace or leave the owner empty during unwinding.
    fn take_pre_reset_state(&mut self, clear_classes: bool) -> NativeRulesRegistryState {
        self.assert_no_prepared_prefix();
        let mut state = self
            .registry
            .take()
            .expect("native Rules registry transition may not be re-entered")
            .into_registry_state();
        // Full_Init686B5D/686B65 clears classes before the early map/rules
        // pass on ordinary loads. Generated RMG retains RulesExt, and the
        // later TypeReset6686C0 is a separate, retaining transaction. Only
        // Rules read the Ares way have a RulesExt.
        if clear_classes && state.reads_ares_way() {
            state.clear_scenario_global_controls();
        }
        state
    }

    fn take_prepared_noncampaign_trace(
        &mut self,
        preparation: NativeNonCampaignPrefixPreparation,
    ) -> NativeTypeConstructionTrace {
        match self.registry.as_ref() {
            Some(NativeRulesRegistryOwner::PreparedNonCampaign { identity, .. }) => assert!(
                Arc::ptr_eq(identity, &preparation.identity),
                "Rules prefix ticket does not belong to the current loading attempt"
            ),
            _ => panic!("Rules prefix ticket has no pending loading attempt"),
        }
        let Some(NativeRulesRegistryOwner::PreparedNonCampaign { trace, .. }) =
            self.registry.take()
        else {
            unreachable!("prepared Rules prefix validated before take")
        };
        trace
    }

    /// Execute the active Full_Init Rules chronology in place.
    ///
    /// Noncampaign runs `E_multi` against the process-retained registry;
    /// campaign runs optional scenario-basename INI P against that registry.
    /// Ordinary Full_Init first clears RulesExt global controls; the admitted
    /// RandomMap arm preserves them under its saved-DL ClearClasses bypass.
    /// The common reset deletes Types, processes root, clears ColorAdd,
    /// processes LANG, then rereads only root ColorAdd before (noncampaign
    /// mode)/map P. The four AudioVisual selectors retain LANG's last read.
    /// Every error restores the actual partial post-reset registry; no path
    /// rolls back to cold/pre-reset state.
    pub fn load_scenario(
        &mut self,
        prefix: NativeScenarioRulesPrefix<'_>,
        map_rules_overrides: &IniFile,
    ) -> Result<NativeScenarioRulesLoad, RulesError> {
        self.load_scenario_inner(prefix, map_rules_overrides, None, None::<fn(RuleSet)>, None)
            .map(|(load, _)| load)
    }

    /// [`Self::load_scenario`], or with `tmcj4f` [`Self::load_scenario_with_post_map`],
    /// running the Wasm extension modules' `on_rules` at their layers (RFC
    /// 0001 section 2): the mod's before the map pass, the map's after it.
    pub fn load_scenario_with_ext_rules<F, T>(
        &mut self,
        prefix: NativeScenarioRulesPrefix<'_>,
        map_rules_overrides: &IniFile,
        tmcj4f: Option<(&IniFile, F)>,
        ext_rules: &mut dyn crate::rules::native_processing::ExtRulesHook,
    ) -> Result<(NativeScenarioRulesLoad, Option<T>), RulesError>
    where
        F: FnOnce(RuleSet) -> T,
    {
        let (tmcj4f_rules, after_map) = tmcj4f.unzip();
        self.load_scenario_inner(
            prefix,
            map_rules_overrides,
            tmcj4f_rules,
            after_map,
            Some(ext_rules),
        )
    }

    /// Run the post-map AI registry read before Full_Init's optional TMCJ4F
    /// Process. The callback takes ownership of the map-stage RuleSet
    /// projection so later consumers can retain native read-time identities;
    /// the same native Rules processor then continues into TMCJ4F at
    /// 0x00687B76.
    ///
    /// RESIDUAL: Full_Init also runs about 20 map readers between the AI
    /// readers and the TMCJ4F gate (0x006879E8..0x00687B13). VERA's map
    /// loading reads the final Rules instead, so a TMCJ4F value one of those
    /// readers consumes takes effect earlier. Stock YR mounts no TMCJ4F.INI.
    pub fn load_scenario_with_post_map<F, T>(
        &mut self,
        prefix: NativeScenarioRulesPrefix<'_>,
        map_rules_overrides: &IniFile,
        tmcj4f_rules: &IniFile,
        after_map: F,
    ) -> Result<(NativeScenarioRulesLoad, T), RulesError>
    where
        F: FnOnce(RuleSet) -> T,
    {
        let (load, after_map_result) = self.load_scenario_inner(
            prefix,
            map_rules_overrides,
            Some(tmcj4f_rules),
            Some(after_map),
            None,
        )?;
        Ok((
            load,
            after_map_result.expect("TMCJ4F Rules stack includes the map boundary"),
        ))
    }

    fn load_scenario_inner<F, T>(
        &mut self,
        prefix: NativeScenarioRulesPrefix<'_>,
        map_rules_overrides: &IniFile,
        tmcj4f_rules: Option<&IniFile>,
        after_map: Option<F>,
        ext_rules: Option<&mut dyn crate::rules::native_processing::ExtRulesHook>,
    ) -> Result<(NativeScenarioRulesLoad, Option<T>), RulesError>
    where
        F: FnOnce(RuleSet) -> T,
    {
        let campaign = matches!(&prefix, NativeScenarioRulesPrefix::Campaign(_));
        if campaign && self.sources.personal_rules.match_cheat().is_some() {
            return Err(RulesError::ExtModule("match cheat profile requires offline Skirmish".into()));
        }
        let clear_classes = !matches!(&prefix, NativeScenarioRulesPrefix::RandomMap(_));
        let (pre_reset_trace, mode_rules_override) = match prefix {
            NativeScenarioRulesPrefix::NonCampaign(mode)
            | NativeScenarioRulesPrefix::RandomMap(mode) => {
                let state = self.take_pre_reset_state(clear_classes);
                (
                    process_native_noncampaign_rules_prepass(state, &self.scenario_root()),
                    mode,
                )
            }
            NativeScenarioRulesPrefix::PreparedNonCampaign {
                preparation,
                mode_rules_override,
            } => (
                self.take_prepared_noncampaign_trace(preparation),
                mode_rules_override,
            ),
            NativeScenarioRulesPrefix::Campaign(named) => {
                let state = self.take_pre_reset_state(true);
                let mut campaign_sources =
                    vec![&self.sources.selected_rules_root, map_rules_overrides];
                if let Some(named) = named {
                    campaign_sources.push(named);
                }
                let npatch_fixes = crate::rules::npatch_switch::NPatchInputs::fixes_from_layers(
                    self.sources.npatch_setting,
                    campaign_sources.iter().copied(),
                );
                let phobos_art_image_swap = phobos_art_image_swap_from_layers(
                    self.sources.phobos_setting,
                    campaign_sources.iter().rev().copied(),
                );
                let trace = match process_native_campaign_rules_prepass(
                    state,
                    named,
                    &self.sources.fixed_art,
                    &self.sources.fixed_eva,
                    &self.sources.fixed_sounds,
                    npatch_fixes,
                    phobos_art_image_swap,
                ) {
                    Ok(trace) => trace,
                    Err(failure) => {
                        let (error, partial_trace) = failure.into_parts();
                        let (_, _, partial_state) = partial_trace.into_parts();
                        self.registry = Some(NativeRulesRegistryOwner::Live(partial_state));
                        return Err(error);
                    }
                };
                (trace, None)
            }
        };
        let (pre_reset_events, pre_reset_super_count, pre_reset_state) =
            pre_reset_trace.into_parts();
        let NativeLangRuleInputs {
            ini: langrule,
            digest_rejected: skip_root_color_add_and_mode,
        } = self.read_langrule_for_process().into_inputs();
        let layers = self.scenario_layers(
            mode_rules_override,
            map_rules_overrides,
            langrule.as_ref(),
            tmcj4f_rules,
            skip_root_color_add_and_mode,
        );
        assert_eq!(
            tmcj4f_rules.is_some(),
            after_map.is_some(),
            "TMCJ4F Rules and its post-map callback are admitted together"
        );
        let process_result = layers.process_scenario_with_ext_rules(
            &self.sources.fixed_art,
            pre_reset_state,
            RulesProcessContext::ScenarioReset {
                theater: crate::rules::object_image::ImageTheater::from_map(map_rules_overrides),
                skip_root_color_add_and_mode,
            },
            &self.sources.fixed_eva,
            after_map,
            &self.sources.fixed_sounds,
            ext_rules,
        );
        let (mut processed, after_map_result) = match process_result {
            Ok((processed, after_map_result)) => (processed, after_map_result),
            Err(failure) => {
                let (error, partial_trace) = failure.into_parts();
                let (_, _, partial_state) = partial_trace.into_parts();
                self.registry = Some(NativeRulesRegistryOwner::Live(partial_state));
                return Err(error);
            }
        };

        if let Some(retail) = self.sources.personal_rules.pathfinder_override() {
            processed.apply_match_pathfinder(retail);
        }
        let campaign_countries = if campaign {
            processed.register_campaign_countries(map_rules_overrides)
        } else {
            BTreeMap::new()
        };
        // The marker is written only AFTER map/mod/extension processing.
        // A fresh source attempting to supply it is refused even while OFF.
        let approved=self.sources.personal_rules.match_cheat().cloned();
        let projected=processed.install_match_cheat(approved.as_ref()).and_then(|()|{
            let mut rules=self.project_rules(&processed)?;
            if approved.as_ref().is_some_and(|p|p.income()!=1) && rules.ares_form(){
                return Err(RulesError::ExtModule("match income profile does not support Ares storage".into()));
            }
            if approved.as_ref().is_some_and(|p|p.any_mobile_clones()) && (rules.ares_form() || rules.npatch()) {
                return Err(RulesError::ExtModule("stock mobile clones do not support Ares or NPatch".into()));
            }
            rules.match_cheat=approved;
            Ok(rules)
        });
        let mut rules = match projected {
            Ok(rules) => rules,
            Err(error) => {
                let (_, post_reset_trace) = processed.into_ini_and_native_type_construction_trace();
                let (_, _, post_reset_state) = post_reset_trace.into_parts();
                self.registry = Some(NativeRulesRegistryOwner::Live(post_reset_state));
                return Err(error);
            }
        };
        self.bind_type_audio_references(&mut rules, &processed);
        debug_assert_eq!(rules.source_ini_hash(), processed.content_hash());
        // An owned copy, once per scenario load: the registry keeps
        // `processed` for the save and for map TerrainType allocation, and the
        // loader keeps this INI as the scenario's rules for its own readers.
        let processed_ini = processed.ini().clone();
        let (post_reset_events, post_reset_super_count) = processed.take_constructor_events();
        self.registry = Some(NativeRulesRegistryOwner::Scenario(Box::new(processed)));

        let receipt = NativeScenarioRulesReceipt {
            campaign_countries,
            pre_reset: NativeRulesPhaseReceipt {
                events: pre_reset_events,
                allocated_super_weapon_type_count: pre_reset_super_count,
            },
            post_reset: NativeRulesPhaseReceipt {
                events: post_reset_events,
                allocated_super_weapon_type_count: post_reset_super_count,
            },
        };
        Ok(self.finished_load(rules, processed_ini, receipt, after_map_result))
    }

    /// The finished load, put together outside the frame that lies below the
    /// deepest calls of the rules projection.
    fn finished_load<T>(
        &self,
        rules: Box<RuleSet>,
        processed_ini: IniFile,
        receipt: NativeScenarioRulesReceipt,
        after_map_result: Option<T>,
    ) -> (NativeScenarioRulesLoad, Option<T>) {
        (
            NativeScenarioRulesLoad {
                rules: *rules,
                processed_ini,
                fixed_art_ini: self.sources.fixed_art.clone(),
                receipt,
            },
            after_map_result,
        )
    }

    fn read_langrule_for_process(&self) -> NativeLangRuleRead {
        self.sources.langrule.as_ref().map_or(
            NativeLangRuleRead::Absent,
            NativeLangRuleSource::read_for_process,
        )
    }

    fn startup_layers(&self, langrule: Option<&IniFile>) -> RulesLayerStack {
        let mut layers = RulesLayerStack::new(self.scenario_root().into_owned())
            .with_ares_mix(self.sources.ships_ares)
            .with_ares_keys_off(self.sources.ares_keys_off)
            .with_kratos_setting(self.sources.kratos_setting)
            .with_npatch_setting(self.sources.npatch_setting)
            .with_phobos_setting(self.sources.phobos_setting);
        if let Some(langrule) = langrule {
            layers.push(RulesLayerKind::LangRule, langrule.clone());
        }
        layers
    }

    fn scenario_layers(
        &self,
        mode_rules_override: Option<&IniFile>,
        map_rules_overrides: &IniFile,
        langrule: Option<&IniFile>,
        tmcj4f_rules: Option<&IniFile>,
        skip_mode: bool,
    ) -> RulesLayerStack {
        let mut layers = self.startup_layers(langrule);
        layers.complete_weather_control = !self.sources.mod_rules && !self.legacy_weather_control;
        if !skip_mode && let Some(mode) = mode_rules_override {
            layers.push(RulesLayerKind::GameMode, mode.clone());
        }
        layers.push(RulesLayerKind::Scenario, map_rules_overrides.clone());
        if let Some(tmcj4f) = tmcj4f_rules {
            layers.push(RulesLayerKind::Tmcj4f, tmcj4f.clone());
        }
        layers
    }
}

#[cfg(all(test, tests_rules_o_z))]
#[path = "session_country_tests.rs"]
mod session_country_tests;

#[cfg(all(test, tests_rules_o_z))]
#[path = "ares_eva_process_tests.rs"]
mod ares_eva_tests;

#[cfg(all(test, tests_rules_o_z))]
#[path = "process_owner_global_controls_tests.rs"]
mod global_controls_tests;

#[cfg(all(test, tests_rules_o_z))]
#[path = "country_loading_prefix_tests.rs"]
mod country_loading_prefix_tests;
