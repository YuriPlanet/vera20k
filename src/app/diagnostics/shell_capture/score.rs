//! Score dialog `0x108` capture routes. Once the main menu has settled, the
//! route opens the page through the production entry the scenario exit
//! cascade uses (`App::open_score_page`) with the retail comparison game's
//! values: Game 1, 00:01:19, the Allied side, "Computer" (DarkRed, 0/0/3/0)
//! above "[New Player]" (DarkBlue, 0/15/0/0). Input goes through the page's
//! production handlers.

use super::*;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::strings::Strings;
use crate::ui::campaign_score_shell::{
    CONTINUE_BUTTON, CampaignScoreLayout, CampaignScoreScreenModel, SCORE_ART_REGION_STATIC,
};
use crate::ui::score_shell::{ScoreRow, ScoreScreenModel};
use crate::ui::shell::geom::RectPx;
use crate::util::time::Instant;
use image::ImageEncoder;
use serde_json::{Value, json};

/// Frames to present once the target state is reached.
const SETTLE_FRAMES: u32 = 4;

/// The SCRA frame the steady `0x103` capture shows. The emblem animates on a
/// 100 ms wall-clock timer that keeps running once the statics settle (frame 4
/// at about 1020 ms after the page opens, frame 5 at about 1055 ms), so a
/// still taken a fixed number of frames after the settle shows frame 4 or 5
/// by timing alone. The capture waits for this frame, the one the baseline
/// stills show.
const STEADY_SCRA_FRAME: usize = 5;

/// Whether the rendered SCRA `frame` is the steady still's
/// ([`STEADY_SCRA_FRAME`]); a page without SCRA art has no frame to wait for.
/// A frame past it cannot come back (the wrap selects frame 29), so the
/// capture fails rather than show another frame.
fn steady_scra_frame_ready(frame: Option<usize>, steady: usize) -> Result<bool> {
    match frame {
        None => Ok(true),
        Some(frame) if frame <= steady => Ok(frame == steady),
        Some(frame) => {
            bail!("campaign score capture settled after SCRA frame {steady} (now {frame})")
        }
    }
}

/// What the score captures show: the local side, the number of result rows
/// (the fixture's own without one), and the entry slide's tick the campaign
/// pages' stills hold.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct ScoreFixture {
    pub side: i32,
    pub rows: Option<usize>,
    pub hold_tick: Option<u32>,
    /// The emblem frame `0x103`'s still shows instead of [`STEADY_SCRA_FRAME`].
    pub emblem_frame: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ScoreTarget {
    /// Settled with every reveal finished, the pointer at the neutral point.
    Steady,
    /// The entry slide held at one tick.
    Entry(u32),
    /// Settled with the pointer resting on Continue: its help shows.
    HoverContinue,
    /// The pointer rests on Continue, then moves onto the bare art: the
    /// dialog's hit test clears the help.
    LeaveContinue,
    /// Continue pressed on the settled page: its teardown slide held at one
    /// tick.
    SlideOut(u32),
}

/// Bare art, on no child, at 800x600.
const ART_POINT: (i32, i32) = (40, 300);

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Phase {
    #[default]
    MainMenu,
    /// `0x108` is open: its entry slide runs and its texts reveal.
    Score,
    /// The pointer rests on Continue: its help reveals.
    Hover,
    /// The pointer left Continue for the art: the status line empties.
    Left,
    /// Continue released: the teardown slide runs toward the held tick.
    Leaving,
    Settling(u32),
}

pub(super) struct ScoreCapture {
    target: ScoreTarget,
    fixture: ScoreFixture,
    phase: Phase,
    route: Vec<Value>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum CampaignScorePhase {
    #[default]
    MainMenu,
    CampaignScore,
    Settling(u32),
}

const CAMPAIGN_ANIMATION_SAMPLE_COUNT: usize = 3;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum CampaignAnimationPhase {
    #[default]
    MainMenu,
    WaitingForFirstFrame,
    WaitingForFirstSample,
    WaitingForNextFrame,
    Continue,
    WaitingForMainMenu,
    WaitingForReopenedFrame,
    Done,
}

#[derive(Debug, Clone, Copy)]
struct PendingCampaignAnimationSample {
    label: &'static str,
    frame: u32,
    elapsed_ms: u128,
    emblem_frame: usize,
    roi: RectPx,
}

struct CampaignAnimationSample {
    label: &'static str,
    frame: u32,
    elapsed_ms: u128,
    emblem_frame: usize,
    roi: RectPx,
    frame_sha256: String,
    roi_sha256: String,
    roi_changed_pixels_from_previous: Option<usize>,
    pixels: Vec<u8>,
}

#[derive(Default)]
struct CampaignAnimationSequence {
    phase: CampaignAnimationPhase,
    page_opened_at: Option<Instant>,
    reopened_at: Option<Instant>,
    pending: Option<PendingCampaignAnimationSample>,
    samples: Vec<CampaignAnimationSample>,
}

/// A synthetic, asset-independent fixture for visually reviewing the real
/// campaign victory page through the production app renderer. These values
/// are display examples only and establish no native parity.
fn synthetic_campaign_score_model() -> CampaignScoreScreenModel {
    CampaignScoreScreenModel {
        side: 0,
        par_time: "00:10:00".into(),
        your_time: "00:08:31".into(),
        enemies_destroyed: "17".into(),
        rank: "Captain".into(),
        commendation: "Mission completed ahead of schedule.".into(),
        ..Default::default()
    }
}

/// [`synthetic_campaign_score_model`]'s counterpart for `0xBC7`.
fn synthetic_campaign_end_model(side: i32) -> crate::ui::campaign_score_shell::CampaignEndModel {
    let row = |name: &str, rgb, score| ScoreRow {
        name: name.into(),
        rgb,
        kills: 17,
        losses: 4,
        built: 31,
        score,
    };
    crate::ui::campaign_score_shell::CampaignEndModel {
        side,
        campaign_name: "Synthetic campaign".into(),
        campaign_number: "Campaign 1".into(),
        difficulty: "Difficulty: Medium".into(),
        time: "Time: 01:08:31".into(),
        rows: vec![
            row("Player One", [255, 255, 0], 1200),
            row("Player Two", [0, 160, 255], 900),
        ],
    }
}

pub(super) struct CampaignScoreCapture {
    /// `0xBC7` instead of `0x103`.
    campaign_end: bool,
    fixture: ScoreFixture,
    phase: CampaignScorePhase,
    route: Vec<Value>,
    animation: Option<CampaignAnimationSequence>,
}

impl CampaignScoreCapture {
    pub(super) fn new(campaign_end: bool, fixture: ScoreFixture) -> Self {
        Self {
            campaign_end,
            fixture,
            phase: CampaignScorePhase::MainMenu,
            route: Vec::new(),
            animation: None,
        }
    }

    pub(super) fn animation_sequence() -> Self {
        Self {
            campaign_end: false,
            fixture: ScoreFixture::default(),
            phase: CampaignScorePhase::MainMenu,
            route: Vec::new(),
            animation: Some(CampaignAnimationSequence::default()),
        }
    }

    pub(super) fn is_animation_sequence(&self) -> bool {
        self.animation.is_some()
    }

    pub(super) fn after_present(
        &mut self,
        host: &mut dyn ShellCaptureHost,
        rendered: PresentedShell,
        frame: u32,
    ) -> Result<()> {
        if self.animation.is_some() {
            return self.after_present_animation(host, rendered, frame);
        }

        if self.phase == CampaignScorePhase::MainMenu {
            let ready = rendered == PresentedShell::MainMenu && {
                let owners = host.owners();
                steady_main_menu_capture_ready(
                    MainMenuCaptureSnapshot::from_state(
                        owners.platform,
                        owners.renderer,
                        owners.shell_art,
                        &owners.frontend,
                        &owners.match_state,
                        crate::app::shell_rules::active_rules(
                            crate::app::shell_rules::RulesSource::of(
                                owners.frontend.chrome.shell_route(),
                                owners.frontend.chrome.screen(),
                            ),
                            owners.shell_rules,
                            owners.match_state.sim_runtime.rules(),
                        ),
                        owners.settings,
                    )
                    .scaled_as_reference(),
                )?
            };
            if ready {
                let owners = host.owners_mut();
                if self.campaign_end {
                    crate::app::shell_main_menu::open_campaign_end_page(
                        owners.renderer,
                        owners.frontend.chrome,
                        owners.frontend.scores,
                        owners.dialogs,
                        owners.shell_layout,
                        owners.process_assets,
                        owners.strings,
                        synthetic_campaign_end_model(self.fixture.side),
                    );
                } else {
                    crate::app::shell_main_menu::open_campaign_score_page(
                        owners.renderer,
                        owners.frontend.chrome,
                        owners.frontend.scores,
                        owners.dialogs,
                        owners.shell_layout,
                        owners.process_assets,
                        owners.strings,
                        owners.audio,
                        CampaignScoreScreenModel {
                            side: self.fixture.side,
                            ..synthetic_campaign_score_model()
                        },
                        "Synthetic campaign score capture".into(),
                        "Synthetic UI fixture; not native-parity evidence.".into(),
                    );
                }
                self.route.push(json!({
                    "dialog": self.dialog_id(),
                    "frame": frame,
                    "action": "open through the production entry",
                    "fixture": "synthetic UI example",
                }));
                self.phase = CampaignScorePhase::CampaignScore;
            }
            return Ok(());
        }

        ensure!(
            rendered == PresentedShell::Score,
            "campaign capture did not render the production score page"
        );
        let mut owners = host.owners_mut();
        ensure!(
            crate::app::shell_main_menu::campaign_score_shell_active(
                owners.shell_art,
                owners.frontend.chrome,
                owners.frontend.scores,
            ),
            "campaign score capture left its page"
        );
        let held = self.phase == CampaignScorePhase::CampaignScore
            && self.hold_entry(&mut owners.frontend)?;
        if held {
            self.phase = CampaignScorePhase::Settling(SETTLE_FRAMES);
        } else if self.phase == CampaignScorePhase::CampaignScore
            && self.fixture.hold_tick.is_none()
            && owners
                .frontend
                .scores
                .campaign_score_page()
                .is_some_and(|page| page.statics.is_terminal())
        {
            self.phase = CampaignScorePhase::Settling(SETTLE_FRAMES);
        } else if let CampaignScorePhase::Settling(remaining) = self.phase {
            self.phase = CampaignScorePhase::Settling(remaining.saturating_sub(1));
        }
        Ok(())
    }

    fn dialog_id(&self) -> u16 {
        match self.campaign_end {
            true => crate::ui::campaign_score_shell::CAMPAIGN_END_DIALOG.0,
            false => crate::ui::campaign_score_shell::CAMPAIGN_SCORE_DIALOG.0,
        }
    }

    /// Holds the entry slide once it reaches the fixture's tick.
    fn hold_entry(&self, frontend: &mut ShellFrontendMut<'_>) -> Result<bool> {
        let (Some(target), Some(wave)) = (
            self.fixture.hold_tick,
            frontend.chrome.first_paint_slide_mut(),
        ) else {
            return Ok(false);
        };
        ensure!(wave.tick() <= target, "entry slide passed tick {target}");
        let held = wave.tick() == target;
        if held {
            wave.hold_for_capture();
        }
        Ok(held)
    }

    fn after_present_animation(
        &mut self,
        host: &mut dyn ShellCaptureHost,
        rendered: PresentedShell,
        frame: u32,
    ) -> Result<()> {
        let animation = self
            .animation
            .as_mut()
            .expect("animation sequence dispatch checks its state");
        match animation.phase {
            CampaignAnimationPhase::MainMenu => {
                let ready = rendered == PresentedShell::MainMenu && {
                    let owners = host.owners();
                    let rules = crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            owners.frontend.chrome.shell_route(),
                            owners.frontend.chrome.screen(),
                        ),
                        owners.shell_rules,
                        owners.match_state.sim_runtime.rules(),
                    );
                    steady_main_menu_capture_ready(MainMenuCaptureSnapshot::from_state(
                        owners.platform,
                        owners.renderer,
                        owners.shell_art,
                        &owners.frontend,
                        &owners.match_state,
                        rules,
                        owners.settings,
                    ))?
                };
                if ready {
                    let owners = host.owners_mut();
                    crate::app::shell_main_menu::open_campaign_score_page(
                        owners.renderer,
                        owners.frontend.chrome,
                        owners.frontend.scores,
                        owners.dialogs,
                        owners.shell_layout,
                        owners.process_assets,
                        owners.strings,
                        owners.audio,
                        synthetic_campaign_score_model(),
                        "Synthetic campaign score animation capture".into(),
                        "Synthetic UI fixture; not native-parity evidence.".into(),
                    );
                    ensure!(
                        owners
                            .frontend
                            .scores
                            .campaign_score_art()
                            .and_then(|art| art.scra.as_ref())
                            .is_some_and(|strip| !strip.frames.is_empty()),
                        "campaign animation capture requires loaded SCRA frames"
                    );
                    let opened_at = Instant::now();
                    animation.page_opened_at = Some(opened_at);
                    animation.phase = CampaignAnimationPhase::WaitingForFirstFrame;
                    self.route.push(json!({
                        "dialog": 0x103,
                        "frame": frame,
                        "action": "open through App::open_campaign_score_page",
                        "fixture": "synthetic UI example",
                        "animation_art_loaded": true,
                    }));
                }
            }
            CampaignAnimationPhase::WaitingForFirstFrame
            | CampaignAnimationPhase::WaitingForFirstSample
            | CampaignAnimationPhase::WaitingForNextFrame => {
                let owners = host.owners();
                ensure!(
                    rendered == PresentedShell::Score
                        && crate::app::shell_main_menu::campaign_score_shell_active(
                            owners.shell_art,
                            owners.frontend.chrome,
                            owners.frontend.scores,
                        ),
                    "campaign animation sequence left the production 0x103 page"
                );
                if animation.phase == CampaignAnimationPhase::WaitingForFirstFrame
                    && owners
                        .frontend
                        .scores
                        .campaign_score_page()
                        .is_some_and(|page| page.statics.is_terminal())
                {
                    self.route.push(json!({
                        "dialog": 0x103,
                        "frame": frame,
                        "action": "wait for page text to finish revealing before first sample",
                    }));
                    animation.phase = CampaignAnimationPhase::WaitingForFirstSample;
                }
            }
            CampaignAnimationPhase::Continue => {
                {
                    let owners = host.owners();
                    ensure!(
                        rendered == PresentedShell::Score
                            && crate::app::shell_main_menu::campaign_score_shell_active(
                                owners.shell_art,
                                owners.frontend.chrome,
                                owners.frontend.scores,
                            ),
                        "campaign Continue probe did not start on dialog 0x103"
                    );
                }
                click_campaign_continue(host)?;
                ensure!(
                    host.owners()
                        .frontend
                        .shell_exit
                        .wave(crate::app::frontend::shell_transition::ShellSlideKind::CampaignScore)
                        .is_some(),
                    "Continue did not start the 0x103 teardown slide"
                );
                animation.phase = CampaignAnimationPhase::WaitingForMainMenu;
                self.route.push(json!({
                    "dialog": 0x103,
                    "frame": frame,
                    "action": "Continue started the 0x103 teardown slide",
                    "teardown_slide": true,
                }));
            }
            CampaignAnimationPhase::WaitingForMainMenu => {
                if rendered == PresentedShell::MainMenu {
                    let owners = host.owners_mut();
                    ensure!(
                        owners.frontend.scores.campaign_score_page().is_none()
                            && owners.frontend.scores.campaign_score_art().is_none(),
                        "campaign score page or art survived the Continue close"
                    );
                    crate::app::shell_main_menu::open_campaign_score_page(
                        owners.renderer,
                        owners.frontend.chrome,
                        owners.frontend.scores,
                        owners.dialogs,
                        owners.shell_layout,
                        owners.process_assets,
                        owners.strings,
                        owners.audio,
                        synthetic_campaign_score_model(),
                        "Synthetic campaign score animation reopen".into(),
                        "Synthetic UI fixture; not native-parity evidence.".into(),
                    );
                    ensure!(
                        owners
                            .frontend
                            .scores
                            .campaign_score_art()
                            .and_then(|art| art.scra.as_ref())
                            .is_some_and(|strip| !strip.frames.is_empty()),
                        "campaign animation reopen did not load SCRA frames"
                    );
                    animation.reopened_at = Some(Instant::now());
                    animation.phase = CampaignAnimationPhase::WaitingForReopenedFrame;
                    self.route.push(json!({
                        "dialog": 0x103,
                        "frame": frame,
                        "action": "reopen through App::open_campaign_score_page",
                        "animation_art_loaded": true,
                    }));
                }
            }
            CampaignAnimationPhase::WaitingForReopenedFrame => {
                let owners = host.owners();
                ensure!(
                    rendered == PresentedShell::Score
                        && crate::app::shell_main_menu::campaign_score_shell_active(
                            owners.shell_art,
                            owners.frontend.chrome,
                            owners.frontend.scores,
                        ),
                    "campaign animation reopen did not render dialog 0x103"
                );
            }
            CampaignAnimationPhase::Done => {}
        }
        Ok(())
    }

    pub(super) fn should_capture_animation_frame(
        &mut self,
        gpu: &GpuContext,
        shell_art: &ShellArt,
        frontend: &ShellFrontendView<'_>,
        shell_layout: &crate::app::frontend::shell_layout::ShellLayout,
        rendered: PresentedShell,
        frame: u32,
    ) -> Result<bool> {
        let Some(animation) = self.animation.as_mut() else {
            return Ok(false);
        };
        ensure!(
            animation.pending.is_none(),
            "campaign animation sequence already has an outstanding sample"
        );
        let (label, epoch) = match animation.phase {
            CampaignAnimationPhase::WaitingForFirstSample => {
                if !frontend
                    .scores
                    .campaign_score_page()
                    .is_some_and(|page| page.statics.is_terminal())
                {
                    return Ok(false);
                }
                ("animation-before", animation.page_opened_at)
            }
            CampaignAnimationPhase::WaitingForNextFrame => {
                ("animation-after", animation.page_opened_at)
            }
            CampaignAnimationPhase::WaitingForReopenedFrame => {
                ("reopened-frame-zero", animation.reopened_at)
            }
            _ => return Ok(false),
        };
        ensure!(
            rendered == PresentedShell::Score
                && crate::app::shell_main_menu::campaign_score_shell_active(
                    shell_art,
                    frontend.chrome,
                    frontend.scores,
                ),
            "campaign animation sample was requested outside rendered dialog 0x103"
        );
        let Some(emblem_frame) = frontend
            .scores
            .campaign_score_page()
            .and_then(|page| page.emblem_animation_frame())
        else {
            // 0x103 starts the kind-4 timer on its SHOW completion (0x4EC),
            // after the entry slide; a reopened frame is sampled afterward.
            return Ok(false);
        };
        if animation.phase == CampaignAnimationPhase::WaitingForNextFrame {
            let first = animation
                .samples
                .first()
                .context("second campaign animation sample has no first sample")?;
            if emblem_frame == first.emblem_frame {
                return Ok(false);
            }
        }
        if animation.phase == CampaignAnimationPhase::WaitingForReopenedFrame {
            ensure!(
                emblem_frame == 0,
                "reopened campaign page did not render SCRA frame zero"
            );
        }
        let epoch = epoch.context("campaign animation sample has no page epoch")?;
        let elapsed_ms = Instant::now().saturating_duration_since(epoch).as_millis();
        let layout = campaign_score_layout(gpu, frontend, shell_layout);
        let roi = layout
            .control_rect(SCORE_ART_REGION_STATIC)
            .context("campaign score layout has no SCRA control ROI")?;
        animation.pending = Some(PendingCampaignAnimationSample {
            label,
            frame,
            elapsed_ms,
            emblem_frame,
            roi,
        });
        Ok(true)
    }

    pub(super) fn record_animation_sample(
        &mut self,
        shell_art: &ShellArt,
        frontend: &ShellFrontendView<'_>,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Result<()> {
        let animation = self
            .animation
            .as_mut()
            .context("animation sample was recorded for a steady capture")?;
        let pending = animation
            .pending
            .take()
            .context("campaign animation readback has no post-render snapshot")?;
        ensure!(
            crate::app::shell_main_menu::campaign_score_shell_active(
                shell_art,
                frontend.chrome,
                frontend.scores,
            ),
            "campaign score page closed before its sample readback completed"
        );
        let roi_pixels = crop_bgra_roi(pixels, width, height, pending.roi)?;
        let roi_changed_pixels_from_previous = animation
            .samples
            .last()
            .map(|previous| {
                let previous_roi = crop_bgra_roi(&previous.pixels, width, height, pending.roi)?;
                Ok::<_, anyhow::Error>(changed_bgra_pixel_count(&previous_roi, &roi_pixels)?)
            })
            .transpose()?;
        let sample = CampaignAnimationSample {
            label: pending.label,
            frame: pending.frame,
            elapsed_ms: pending.elapsed_ms,
            emblem_frame: pending.emblem_frame,
            roi: pending.roi,
            frame_sha256: crate::util::sha256::sha256_hex(pixels),
            roi_sha256: crate::util::sha256::sha256_hex(&roi_pixels),
            roi_changed_pixels_from_previous,
            pixels: pixels.to_vec(),
        };
        animation.samples.push(sample);
        match animation.samples.len() {
            1 => animation.phase = CampaignAnimationPhase::WaitingForNextFrame,
            2 => {
                let first = &animation.samples[0];
                let second = &animation.samples[1];
                ensure!(
                    first.emblem_frame != second.emblem_frame,
                    "campaign SCRA animation frame did not advance between rendered samples"
                );
                ensure!(
                    second
                        .roi_changed_pixels_from_previous
                        .is_some_and(|count| count > 0),
                    "campaign SCRA ROI pixels did not change between rendered samples"
                );
                animation.phase = CampaignAnimationPhase::Continue;
            }
            3 => {
                ensure!(
                    animation.samples[2].emblem_frame == 0,
                    "reopened campaign score page did not restart at SCRA frame zero"
                );
                animation.phase = CampaignAnimationPhase::Done;
            }
            count => bail!("campaign animation captured unexpected sample {count}"),
        }
        Ok(())
    }

    pub(super) fn animation_sequence_complete(&self) -> bool {
        self.animation.as_ref().is_some_and(|animation| {
            animation.phase == CampaignAnimationPhase::Done
                && animation.samples.len() == CAMPAIGN_ANIMATION_SAMPLE_COUNT
        })
    }

    pub(super) fn animation_payload(&self) -> Vec<u8> {
        self.animation
            .as_ref()
            .into_iter()
            .flat_map(|animation| animation.samples.iter())
            .flat_map(|sample| sample.pixels.iter().copied())
            .collect()
    }

    pub(super) fn animation_manifest(
        &self,
        request: &ShellCaptureRequest,
        format: wgpu::TextureFormat,
        sample_byte_length: u64,
    ) -> Value {
        let animation = self.animation.as_ref().expect("animation capture exists");
        let samples = animation.samples.iter().enumerate().map(|(index, sample)| {
            json!({
                "sample": index,
                "label": sample.label,
                "preview_png": format!("sample-{index:02}.png"),
                "capture_frame": sample.frame,
                "elapsed_ms_since_page_open": sample.elapsed_ms,
                "scra_frame_index": sample.emblem_frame,
                "roi": {"x": sample.roi.x, "y": sample.roi.y,
                    "width": sample.roi.w, "height": sample.roi.h},
                "frame_sha256": sample.frame_sha256,
                "roi_sha256": sample.roi_sha256,
                "roi_changed_pixels_from_previous": sample.roi_changed_pixels_from_previous,
                "byte_offset": index as u64 * sample_byte_length,
                "byte_length": sample_byte_length,
            })
        });
        json!({
            "schema_version": "vera20k.campaign-score-animation-capture.v1",
            "checkpoint": request.checkpoint.as_str(),
            "dialog_resource_id": 0x103,
            "fixture_kind": "synthetic UI review; no campaign execution",
            "parity_certification": "NONE",
            "presenter_domain": "final-swapchain-after-rgb565",
            "surface": {"width": request.width, "height": request.height,
                "format": format!("{format:?}"), "pixel_layout": "BGRA8",
                "row_order": "top-left", "row_stride": request.width * 4},
            "route": self.route,
            "samples": samples.collect::<Vec<_>>(),
            "frame_data": {"path": "frames.bgra",
                "byte_length": sample_byte_length * CAMPAIGN_ANIMATION_SAMPLE_COUNT as u64},
        })
    }

    pub(super) fn animation_sample_byte_length(&self, width: u32, height: u32) -> u64 {
        u64::from(width) * u64::from(height) * 4
    }

    pub(super) fn animation_png_frames(
        &self,
        width: u32,
        height: u32,
    ) -> Result<Vec<(String, Vec<u8>)>> {
        let animation = self.animation.as_ref().expect("animation capture exists");
        animation
            .samples
            .iter()
            .enumerate()
            .map(|(index, sample)| {
                let mut rgba = Vec::with_capacity(sample.pixels.len());
                for bgra in sample.pixels.chunks_exact(4) {
                    rgba.extend_from_slice(&[bgra[2], bgra[1], bgra[0], bgra[3]]);
                }
                let mut png = Vec::new();
                image::codecs::png::PngEncoder::new(&mut png).write_image(
                    &rgba,
                    width,
                    height,
                    image::ExtendedColorType::Rgba8,
                )?;
                Ok((format!("sample-{index:02}.png"), png))
            })
            .collect()
    }

    /// The steady still is selected after the production renderer has polled
    /// and drawn its SCRA frame, so the frame read back is the one checked:
    /// settled, on [`STEADY_SCRA_FRAME`].
    pub(super) fn should_capture_steady_frame(
        &self,
        shell_art: &ShellArt,
        frontend: &ShellFrontendView<'_>,
        dialogs: &crate::ui::shell::controller::DialogController,
    ) -> Result<bool> {
        if !self.ready(shell_art, frontend, dialogs)? {
            return Ok(false);
        }
        let steady = self.fixture.emblem_frame;
        if self.campaign_end && steady.is_none() || self.fixture.hold_tick.is_some() {
            return Ok(true);
        }
        let page = frontend.scores.campaign_score_page();
        steady_scra_frame_ready(
            page.and_then(|page| page.emblem_animation_frame()),
            steady.unwrap_or(STEADY_SCRA_FRAME),
        )
    }

    pub(super) fn ready(
        &self,
        shell_art: &ShellArt,
        frontend: &ShellFrontendView<'_>,
        dialogs: &crate::ui::shell::controller::DialogController,
    ) -> Result<bool> {
        if self.phase != CampaignScorePhase::Settling(0) {
            return Ok(false);
        }
        ensure!(
            crate::app::shell_main_menu::campaign_score_shell_active(
                shell_art,
                frontend.chrome,
                frontend.scores,
            ),
            "campaign score capture left its page"
        );
        ensure!(
            (dialogs.top_id()).is_some_and(|id| id.0 == self.dialog_id()),
            "campaign score capture lost its dialog"
        );
        if self.fixture.hold_tick.is_some() {
            return Ok(true);
        }
        Ok(frontend
            .scores.campaign_score_page()
            .is_some_and(|page| page.statics.is_terminal()))
    }

    pub(super) fn manifest(
        &self,
        request: &ShellCaptureRequest,
        format: wgpu::TextureFormat,
        pixels: &[u8],
        frame: u32,
    ) -> Value {
        let fixture = synthetic_campaign_score_model();
        json!({
            "schema_version": "vera20k.campaign-score-shell-capture.v1",
            "checkpoint": request.checkpoint.as_str(),
            "dialog_resource_id": self.dialog_id(),
            "fixture_kind": "synthetic UI review; no campaign execution",
            "fixture_values": {
                "par_time": fixture.par_time,
                "your_time": fixture.your_time,
                "enemies_destroyed": fixture.enemies_destroyed,
                "rank": fixture.rank,
                "commendation": fixture.commendation,
            },
            "parity_certification": "NONE",
            "presenter_domain": "final-swapchain-after-rgb565",
            "surface": {"width": request.width, "height": request.height,
                "format": format!("{format:?}"), "pixel_layout": "BGRA8",
                "row_order": "top-left", "row_stride": request.width * 4},
            "cursor": {"x": request.cursor_x, "y": request.cursor_y,
                "policy": "software-composited"},
            "route": self.route,
            "capture_frame": frame,
            "frame": {"path": FRAME_FILE_NAME, "byte_length": pixels.len(),
                "sha256": crate::util::sha256::sha256_hex(pixels)}
        })
    }
}

fn campaign_score_layout(
    gpu: &GpuContext,
    frontend: &ShellFrontendView<'_>,
    shell_layout: &crate::app::frontend::shell_layout::ShellLayout,
) -> CampaignScoreLayout {
    let (width, height) = crate::app::frontend::shell_layout::shell_screen_size(gpu);
    let fills_window = crate::app::frontend::shell_layout::fills_window(gpu);
    frontend.scores.campaign_score_page().map_or_else(
        || CampaignScoreLayout::compute(Default::default(), width, height, 0),
        |page| page.layout(width, height, fills_window, shell_layout.wide()),
    )
}

pub(super) fn click_campaign_continue(host: &mut dyn ShellCaptureHost) -> Result<()> {
    {
        let owners = host.owners_mut();
        let frontend = owners.frontend.as_view();
        let layout = campaign_score_layout(&owners.renderer.gpu, &frontend, owners.shell_layout);
        let button = layout
            .page
            .buttons
            .first()
            .map(|button| button.rect)
            .unwrap_or_default();
        owners.match_state.input.set_cursor_position(
            (button.x + button.w / 2) as f32,
            (button.y + button.h / 2) as f32,
        );
    }
    entry::handle_campaign_score_mouse(host, None);
    entry::handle_campaign_score_mouse(host, Some(true));
    ensure!(
        crate::ui::shell::menu_page::pressed_id(
            host.owners().dialogs,
            crate::ui::campaign_score_shell::CAMPAIGN_SCORE_DIALOG
        ) == Some(CONTINUE_BUTTON),
        "campaign Continue probe did not press control 0x423"
    );
    entry::handle_campaign_score_mouse(host, Some(false));
    ensure!(
        host.owners()
            .frontend
            .shell_exit
            .wave(crate::app::frontend::shell_transition::ShellSlideKind::CampaignScore)
            .is_some(),
        "campaign Continue probe did not start dialog 0x103's teardown slide"
    );
    Ok(())
}

fn crop_bgra_roi(pixels: &[u8], width: u32, height: u32, roi: RectPx) -> Result<Vec<u8>> {
    ensure!(
        roi.x >= 0 && roi.y >= 0 && roi.w > 0 && roi.h > 0,
        "invalid campaign ROI"
    );
    ensure!(
        i64::from(roi.x) + i64::from(roi.w) <= i64::from(width)
            && i64::from(roi.y) + i64::from(roi.h) <= i64::from(height),
        "campaign ROI falls outside the captured surface"
    );
    let expected_len = usize::try_from(u64::from(width) * u64::from(height) * 4)
        .context("campaign frame byte length does not fit usize")?;
    ensure!(
        pixels.len() == expected_len,
        "campaign ROI source is not a complete BGRA8 frame"
    );
    let row_stride = usize::try_from(width).context("campaign frame width does not fit usize")? * 4;
    let roi_x = usize::try_from(roi.x).context("campaign ROI x is negative")? * 4;
    let roi_width = usize::try_from(roi.w).context("campaign ROI width is negative")? * 4;
    let roi_y = usize::try_from(roi.y).context("campaign ROI y is negative")?;
    let roi_height = usize::try_from(roi.h).context("campaign ROI height is negative")?;
    let mut cropped = Vec::with_capacity(roi_width * roi_height);
    for y in roi_y..roi_y + roi_height {
        let start = y * row_stride + roi_x;
        cropped.extend_from_slice(&pixels[start..start + roi_width]);
    }
    Ok(cropped)
}

fn changed_bgra_pixel_count(before: &[u8], after: &[u8]) -> Result<usize> {
    ensure!(
        before.len() == after.len() && before.len() % 4 == 0,
        "campaign ROI comparison has mismatched BGRA8 data"
    );
    Ok(before
        .chunks_exact(4)
        .zip(after.chunks_exact(4))
        .filter(|(before, after)| before != after)
        .count())
}

/// The retail comparison game's page: a loss on DC Uprising, 800x600.
fn comparison_model(
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
) -> Result<ScoreScreenModel> {
    let rules = rules.context("score capture needs the rules")?;
    let color = |name: &str| -> Result<[u8; 3]> {
        let entry = crate::rules::color_scheme::scheme_entry_by_name(&rules.color_schemes, name)
            .with_context(|| format!("[Colors] has no {name}"))?;
        Ok(crate::rules::house_colors::house_text_rgb(
            &rules.color_schemes,
            crate::rules::house_colors::HouseColorIndex(entry as u8),
        ))
    };
    let computer = strings.text("TXT_COMPUTER");
    Ok(ScoreScreenModel {
        title_key: "GUI:SkirmishScore",
        game_number: 1,
        elapsed_seconds: 79,
        side: 0,
        theme: None,
        background: None,
        rows: vec![
            ScoreRow {
                name: computer,
                rgb: color("DarkRed")?,
                kills: 0,
                losses: 0,
                built: 3,
                score: 0,
            },
            ScoreRow {
                name: "[New Player]".into(),
                rgb: color("DarkBlue")?,
                kills: 0,
                losses: 15,
                built: 0,
                score: 0,
            },
        ],
    })
}

/// Every kind-1 static of the page has run its reveal to the end.
pub(super) fn reveals_settled(frontend: &ShellFrontendView<'_>) -> bool {
    frontend.chrome.page_title().is_terminal()
        && frontend.chrome.status_line().is_terminal()
        && frontend
            .scores
            .score_page()
            .is_some_and(|page| page.statics.is_terminal())
}

impl ScoreCapture {
    pub(super) fn new(target: ScoreTarget, fixture: ScoreFixture) -> Self {
        Self {
            target,
            fixture,
            phase: Phase::MainMenu,
            route: Vec::new(),
        }
    }

    /// Continue's centre on the page as the window shows it.
    fn continue_point(host: &dyn ShellCaptureHost) -> Result<(i32, i32)> {
        let owners = host.owners();
        let rect = crate::app::frontend::shell_layout::score_layout(
            &owners.renderer.gpu,
            owners.shell_layout.wide(),
        )
        .control_rect(crate::ui::score_shell::CONTINUE_BUTTON, false)
        .context("0x108 has no Continue")?;
        Ok((rect.x + rect.w / 2, rect.y + rect.h / 2))
    }

    fn set_pointer(input: &mut MatchInputState, point: (i32, i32)) {
        input.set_cursor_position(point.0 as f32, point.1 as f32);
    }

    pub(super) fn after_present(
        &mut self,
        host: &mut dyn ShellCaptureHost,
        rendered: PresentedShell,
        frame: u32,
    ) -> Result<()> {
        if self.phase == Phase::MainMenu {
            let ready = rendered == PresentedShell::MainMenu && {
                let owners = host.owners();
                steady_main_menu_capture_ready(
                    MainMenuCaptureSnapshot::from_state(
                        owners.platform,
                        owners.renderer,
                        owners.shell_art,
                        &owners.frontend,
                        &owners.match_state,
                        crate::app::shell_rules::active_rules(
                            crate::app::shell_rules::RulesSource::of(
                                owners.frontend.chrome.shell_route(),
                                owners.frontend.chrome.screen(),
                            ),
                            owners.shell_rules,
                            owners.match_state.sim_runtime.rules(),
                        ),
                        owners.settings,
                    )
                    .scaled_as_reference(),
                )?
            };
            if ready {
                let owners = host.owners_mut();
                let rules = crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        owners.frontend.chrome.shell_route(),
                        owners.frontend.chrome.screen(),
                    ),
                    owners.shell_rules,
                    owners.match_state.sim_runtime.rules(),
                );
                let mut model = comparison_model(rules, owners.strings)?;
                model.side = self.fixture.side;
                if let Some(count) = self.fixture.rows {
                    let rows = model.rows.clone();
                    model.rows = rows.into_iter().cycle().take(count).collect();
                }
                crate::app::shell_main_menu::open_score_page(
                    owners.renderer,
                    owners.shell_art,
                    owners.frontend.chrome,
                    owners.frontend.main_menu,
                    owners.frontend.scores,
                    owners.frontend.replays,
                    owners.dialogs,
                    owners.shell_layout,
                    owners.process_assets,
                    owners.strings,
                    model,
                    String::new(),
                    String::new(),
                );
                self.route
                    .push(json!({"dialog": 0x108, "frame": frame, "action": "open"}));
                self.phase = Phase::Score;
            }
            return Ok(());
        }
        let (entry_tick, settled, status_terminal) = {
            let owners = host.owners();
            ensure!(
                crate::app::shell_main_menu::score_shell_active(
                    owners.shell_art,
                    owners.frontend.chrome,
                    owners.frontend.scores,
                ),
                "score capture left the score page"
            );
            let entry_tick = owners
                .frontend
                .chrome
                .first_paint_slide()
                .filter(|_| {
                    owners.frontend.chrome.slide_active_shell() == Some(ShellSlideKind::Score)
                })
                .map(|wave| wave.tick());
            (
                entry_tick,
                reveals_settled(&owners.frontend),
                owners.frontend.chrome.status_line().is_terminal(),
            )
        };
        match self.phase {
            Phase::Score => match self.target {
                ScoreTarget::Entry(target) => {
                    if let Some(tick) = entry_tick {
                        ensure!(tick <= target, "entry slide passed tick {target}");
                        if tick == target {
                            if let Some(wave) =
                                host.owners_mut().frontend.chrome.first_paint_slide_mut()
                            {
                                wave.hold_for_capture();
                            }
                            self.route.push(json!({"dialog": 0x108, "frame": frame,
                                "action": "hold entry slide", "tick": tick}));
                            self.phase = Phase::Settling(SETTLE_FRAMES);
                        }
                    }
                }
                _ if entry_tick.is_some() || !settled => {}
                ScoreTarget::Steady => self.phase = Phase::Settling(SETTLE_FRAMES),
                ScoreTarget::HoverContinue | ScoreTarget::LeaveContinue => {
                    let point = Self::continue_point(host)?;
                    Self::set_pointer(host.owners_mut().match_state.input, point);
                    entry::handle_score_shell_mouse(host, None);
                    self.route.push(json!({"dialog": 0x108, "frame": frame,
                        "action": "hover Continue"}));
                    self.phase = Phase::Hover;
                }
                ScoreTarget::SlideOut(_) => {
                    let point = Self::continue_point(host)?;
                    Self::set_pointer(host.owners_mut().match_state.input, point);
                    entry::handle_score_shell_mouse(host, None);
                    entry::handle_score_shell_mouse(host, Some(true));
                    entry::handle_score_shell_mouse(host, Some(false));
                    Self::set_pointer(
                        host.owners_mut().match_state.input,
                        (EXPECTED_CURSOR_X as i32, EXPECTED_CURSOR_Y as i32),
                    );
                    ensure!(
                        host.owners()
                            .frontend
                            .shell_exit
                            .wave(ShellSlideKind::Score)
                            .is_some(),
                        "Continue did not start the 0x108 teardown slide"
                    );
                    self.route.push(json!({"dialog": 0x108, "frame": frame,
                        "action": "Continue"}));
                    self.phase = Phase::Leaving;
                }
            },
            Phase::Hover if status_terminal => {
                if self.target == ScoreTarget::LeaveContinue {
                    Self::set_pointer(host.owners_mut().match_state.input, ART_POINT);
                    entry::handle_score_shell_mouse(host, None);
                    self.route.push(json!({"dialog": 0x108, "frame": frame,
                        "action": "move onto the art", "point": [ART_POINT.0, ART_POINT.1]}));
                    self.phase = Phase::Left;
                } else {
                    self.phase = Phase::Settling(SETTLE_FRAMES);
                }
            }
            Phase::Left if status_terminal => {
                self.phase = Phase::Settling(SETTLE_FRAMES);
            }
            Phase::Leaving => {
                let ScoreTarget::SlideOut(target) = self.target else {
                    bail!("only the slide-out target leaves the page");
                };
                let tick = host
                    .owners()
                    .frontend
                    .shell_exit
                    .wave(ShellSlideKind::Score)
                    .map(|wave| wave.tick())
                    .context("the 0x108 teardown slide ended before its held tick")?;
                ensure!(tick <= target, "teardown slide passed tick {target}");
                if tick == target {
                    entry::hold_shell_exit_for_capture(host);
                    self.route.push(json!({"dialog": 0x108, "frame": frame,
                        "action": "hold teardown slide", "tick": tick}));
                    self.phase = Phase::Settling(SETTLE_FRAMES);
                }
            }
            Phase::Settling(remaining) if remaining > 0 => {
                self.phase = Phase::Settling(remaining - 1);
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn ready(
        &self,
        shell_art: &ShellArt,
        frontend: &ShellFrontendView<'_>,
    ) -> Result<bool> {
        if self.phase != Phase::Settling(0) {
            return Ok(false);
        }
        ensure!(
            crate::app::shell_main_menu::score_shell_active(
                shell_art,
                frontend.chrome,
                frontend.scores,
            ),
            "score capture left the score page"
        );
        Ok(match self.target {
            ScoreTarget::Entry(_) | ScoreTarget::SlideOut(_) => true,
            ScoreTarget::Steady | ScoreTarget::HoverContinue | ScoreTarget::LeaveContinue => {
                frontend.chrome.first_paint_slide().is_none()
                    && frontend.shell_exit.is_none()
                    && reveals_settled(frontend)
            }
        })
    }

    pub(super) fn manifest(
        &self,
        request: &ShellCaptureRequest,
        format: wgpu::TextureFormat,
        pixels: &[u8],
        frame: u32,
    ) -> Value {
        json!({
            "schema_version": "vera20k.score-shell-capture.v1",
            "checkpoint": request.checkpoint.as_str(),
            "target": format!("{:?}", self.target),
            "parity_certification": "NONE", "presenter_domain": "final-swapchain-after-rgb565",
            "surface": {"width": request.width, "height": request.height, "format": format!("{format:?}"),
                "pixel_layout": "BGRA8", "row_order": "top-left", "row_stride": request.width * 4},
            "cursor": {"x": request.cursor_x, "y": request.cursor_y, "policy": "software-composited"},
            "route": self.route, "capture_frame": frame,
            "frame": {"path": FRAME_FILE_NAME, "byte_length": pixels.len(),
                "sha256": crate::util::sha256::sha256_hex(pixels)}
        })
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    #[test]
    fn steady_campaign_still_waits_for_its_scra_frame() {
        // Settled on frame 4 the still waits; on frame 5 it is taken.
        let ready = |frame| steady_scra_frame_ready(frame, STEADY_SCRA_FRAME);
        assert!(!ready(Some(4)).expect("before"));
        assert!(ready(Some(STEADY_SCRA_FRAME)).expect("on"));
        // Past it (or wrapped to 29) no later frame matches the baseline.
        assert!(ready(Some(6)).is_err());
        assert!(ready(Some(29)).is_err());
        // Without SCRA art nothing animates.
        assert!(ready(None).expect("no art"));
    }
}
