//! The loading screen's owner: the loading attempt between the loader's
//! steps, and a progress count nothing reads.
//!
//! The loader in `pump.rs` takes the attempt out for each synchronous step
//! and parks it here again; the network services, the frame and the first
//! frame's preparation reach it only through the operations below. The
//! attempt's stages carry the loader's own types (the request, the prepared
//! scenario, the map construction and its result), so this owner sits with
//! them in the loading entry layer.

use super::{
    LoadingFailurePolicy, LoadingProgressState, LoadingSession, NextLoadingFrame,
    accept_network_loading_progress_row, lease_loading_assets_and_play_loading_theme,
    loading_asset_manager,
};
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::cheat_panel::streamer::Rematch;
use crate::app::loading::campaign_presentation::CampaignLoadingPresentation;
use crate::app::loading::composition::LoadingCompositionSnapshot;
use crate::app::match_bootstrap::LoadingStartup;
use crate::app::match_runtime::session::MatchSession;
use crate::app::match_runtime::startup::MatchStartup;
use crate::app::process_assets::ProcessAssets;
use crate::assets::asset_manager::AssetManager;
use crate::render::loading_screen_chrome::LoadingScreenAtlas;
use crate::rules::campaign_loading::CampaignScenarioNames;

pub(crate) use crate::app::loading::campaign_presentation::CampaignButton;

pub(crate) struct LoadingScreen {
    // A press used on the loading page can be released after installation.
    consumed_buttons: Vec<CampaignButton>,
    /// The loading attempt, parked here between the loader's steps.
    attempt: Option<LoadingSession>,
    /// Only an audience victory or defeat can attach a feed to this load.
    audience_rematch: Option<Rematch>,
    /// Advanced when a frame is presented with no attempt parked, and reset
    /// with the loading presentation. Nothing reads it.
    progress: LoadingProgressState,
}

impl Default for LoadingScreen {
    fn default() -> Self {
        Self {
            consumed_buttons: Vec::new(),
            attempt: None,
            audience_rematch: None,
            progress: LoadingProgressState::standard_skirmish(),
        }
    }
}

impl LoadingScreen {
    /// Drop pending keyboard and mouse releases on focus loss; touch
    /// contacts stay tracked until they end or are cancelled.
    pub(crate) fn clear_campaign_focus_buttons(&mut self) {
        self.consumed_buttons
            .retain(|button| matches!(button, CampaignButton::Touch(..)));
    }

    /// A contact belongs to the screen that received its start. Leave an
    /// older gesture with its mapper, even if it ends on the waiting page.
    pub(crate) fn campaign_touch(&mut self, touch: &winit::event::Touch) -> bool {
        use winit::event::TouchPhase;
        let button = CampaignButton::Touch(touch.device_id, touch.id);
        match touch.phase {
            TouchPhase::Started => self.campaign_input(button, true, false, false, None),
            TouchPhase::Moved => self.consumed_buttons.contains(&button),
            TouchPhase::Ended | TouchPhase::Cancelled => {
                self.consumed_buttons.contains(&button)
                    && self.campaign_input(button, false, false, false, None)
            }
        }
    }

    /// Swallow the entire gesture, including repeats after the screen changes.
    pub(crate) fn campaign_input(
        &mut self,
        button: CampaignButton,
        pressed: bool,
        synthetic: bool,
        repeat: bool,
        logical: Option<&winit::keyboard::Key>,
    ) -> bool {
        if let Some(index) = self.consumed_buttons.iter().position(|b| *b == button) {
            if !pressed && !synthetic {
                self.consumed_buttons.swap_remove(index);
                log::debug!("Consumed campaign continue release");
            }
            return true;
        }
        let Some(super::LoadingStage::AwaitingCampaignInput { gate, .. }) =
            self.attempt.as_mut().map(|s| &mut s.stage)
        else {
            return false;
        };
        if !button.starts_gesture(pressed, logical) {
            return false;
        }
        if !synthetic && !repeat {
            self.consumed_buttons.push(button);
            if gate.presented && !gate.released {
                gate.released = true;
                let source = match button {
                    CampaignButton::Key(_) => "keyboard",
                    CampaignButton::Mouse(_) => "mouse",
                    CampaignButton::Touch(..) => "touch",
                };
                log::debug!("Campaign continue accepted from {source}");
            }
        }
        true
    }

    pub(crate) fn continue_audience(&mut self, series: Rematch) {
        self.audience_rematch = Some(series);
    }

    pub(crate) fn take_audience_rematch(&mut self) -> Option<Rematch> {
        self.audience_rematch.take()
    }

    /// Whether a loading attempt is parked here.
    pub(crate) fn is_loading(&self) -> bool {
        self.attempt.is_some()
    }

    /// The parked attempt.
    pub(super) fn attempt(&self) -> Option<&LoadingSession> {
        self.attempt.as_ref()
    }

    /// The asset manager leased to the parked attempt's job.
    pub(crate) fn leased_assets(&self) -> Option<&AssetManager> {
        self.attempt.as_ref().and_then(loading_asset_manager)
    }

    /// Take the attempt for one synchronous loader step. The loader parks it
    /// again ([`Self::park`]) unless the step consumes or retires it.
    pub(super) fn take_attempt(&mut self) -> Option<LoadingSession> {
        self.attempt.take()
    }

    /// Park the attempt until the loader's next step.
    pub(super) fn park(&mut self, attempt: LoadingSession) {
        self.attempt = Some(attempt);
    }

    /// Establish replacement admission before retiring the previous attempt's
    /// resources. Successful resource retirement must leave this correlation
    /// live for the installer's L0 acknowledgement.
    pub(super) fn begin(
        &mut self,
        startup: &mut MatchStartup,
        assets: &mut ProcessAssets,
        audio: &mut AppAudioRuntime,
        next: LoadingSession,
        now_ms: u64,
    ) {
        // An interrupted rematch can never attach to an unrelated launch.
        self.audience_rematch = None;
        let correlation = next.stage.startup().accepted().map(|s| s.correlation);
        startup.begin(correlation);
        self.retire(assets);
        self.attempt = Some(lease_loading_assets_and_play_loading_theme(
            assets, audio, next, now_ms,
        ));
        log::debug!(target: "vera20k::loading_attempt", "selected correlation={correlation:?}");
    }

    /// Retire the attempt and return its asset lease.
    pub(super) fn retire(&mut self, assets: &mut ProcessAssets) {
        if let Some(attempt) = self.attempt.take() {
            attempt.retire(assets);
        }
    }

    /// Retire a failed attempt. Every policy but the generic fallback, which
    /// still installs a scenario, also clears the accepted startup.
    pub(super) fn retire_failed(
        &mut self,
        startup: &mut MatchStartup,
        assets: &mut ProcessAssets,
        policy: LoadingFailurePolicy,
    ) -> LoadingFailurePolicy {
        self.retire(assets);
        self.audience_rematch = None;
        if policy != LoadingFailurePolicy::InstallGenericFallback {
            startup.clear();
        }
        policy
    }

    /// The next loading screen's progress bar starts empty.
    pub(super) fn reset_progress(&mut self) {
        self.progress = LoadingProgressState::standard_skirmish();
    }

    /// Take a held result only while its ONE immutable MatchSession admission
    /// is still current. Reducers may already have retired/replaced it while
    /// servicing this boundary. The existing failure owner returns its lease
    /// exactly once.
    pub(super) fn take_after_network_service(
        &mut self,
        session: &MatchSession,
    ) -> anyhow::Result<Option<LoadingSession>> {
        anyhow::ensure!(
            self.attempt.as_ref().is_none_or(|loading| {
                match loading.stage.startup() {
                    LoadingStartup::Network(admitted) => session.admits_network_start(admitted),
                    _ => true,
                }
            }),
            "loading admission was retired before result handoff"
        );
        Ok(self.attempt.take())
    }

    /// Admit a peer's loading milestone into the active immutable source
    /// roster. Transport is outside this owner; controlled service input uses
    /// this same seam.
    pub(crate) fn accept_progress(
        &mut self,
        session: &MatchSession,
        source_index: usize,
        percent: i32,
    ) -> bool {
        self.attempt
            .as_mut()
            .and_then(|loading| loading.native.as_mut())
            .is_some_and(|native| {
                accept_network_loading_progress_row(
                    session,
                    &mut native.progress_row,
                    source_index,
                    percent,
                )
            })
    }

    /// Mount LOADMD.MIX and LOAD.MIX in the job's asset manager; `false` when
    /// neither is there.
    pub(super) fn register_loading_archives(&mut self) -> anyhow::Result<bool> {
        Ok(self
            .attempt
            .as_mut()
            .and_then(|session| session.job.asset_manager.as_mut())
            .ok_or_else(|| {
                anyhow::anyhow!("native loading job has no asset manager after initialization")
            })?
            .register_loading_archives()?)
    }

    /// The campaign's loading art: its presentation, the Ares text color when
    /// one was found, the scenario names and the atlas.
    pub(super) fn show_campaign_art(
        &mut self,
        presentation: CampaignLoadingPresentation,
        text_rgb: Option<[f32; 3]>,
        names: CampaignScenarioNames,
        atlas: Option<LoadingScreenAtlas>,
    ) {
        let native = self
            .attempt
            .as_mut()
            .and_then(|session| session.native.as_mut())
            .expect("campaign native session");
        native.campaign_presentation = Some(presentation);
        if let Some(text_rgb) = text_rgb {
            native.text_rgb = text_rgb;
        }
        native.campaign_names = Some(names);
        native.atlas = atlas;
    }

    /// Keep the composition the native screen draws, with the late Country
    /// art's labels bound into it.
    pub(super) fn compose(
        &mut self,
        snapshot: LoadingCompositionSnapshot,
        strings: &crate::app::strings::Strings,
    ) {
        if let Some(native) = self
            .attempt
            .as_mut()
            .and_then(|session| session.native.as_mut())
        {
            let snapshot = {
                let mut snapshot = snapshot;
                if let Some(country) = native.late_country_loading.as_ref() {
                    snapshot.bind_country_loading(country, strings.table());
                }
                snapshot
            };
            native.composition = Some(snapshot);
        }
    }

    /// The native screen's atlas, or none when it could not be built.
    pub(super) fn show_atlas(&mut self, atlas: Option<LoadingScreenAtlas>) {
        if let Some(native) = self
            .attempt
            .as_mut()
            .and_then(|session| session.native.as_mut())
        {
            native.atlas = atlas;
        }
    }

    /// Retail composes the LS country surface first, then ProgressClass
    /// supplies the first displayed value: selected maps show raw 3, while
    /// random-map seed loads halve it to 1.
    pub(super) fn show_first_progress(&mut self) {
        if let Some(session) = self.attempt.as_mut()
            && session.next_frame == NextLoadingFrame::First
            && let Some(native) = session.native.as_mut()
        {
            native
                .progress
                .advance_progress(native.progress_cadence.effective_percent(3));
        }
    }

    /// A loading frame was presented. True when it was the black frame: the
    /// scenario is read under it on the next frame.
    pub(super) fn frame_presented(&mut self) -> bool {
        if let Some(session) = self.attempt.as_mut()
            && session.next_frame == NextLoadingFrame::Blank
        {
            session.next_frame = NextLoadingFrame::First;
            return true;
        }
        let Some(session) = self.attempt.as_mut() else {
            self.progress.advance_progress(3);
            return false;
        };
        session.next_frame = NextLoadingFrame::Later;
        log::debug!(target: "vera20k::loading_attempt", "frame_presented native_progress={:?}", session.native.as_ref().map(|n| n.progress.current_value()));
        false
    }
}
