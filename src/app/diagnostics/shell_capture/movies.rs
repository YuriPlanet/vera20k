//! Production-only main-menu family capture routes (Movies & Credits, the
//! Exit confirmation and campaign selection). Route actions go through the
//! ordinary main-menu, `0x100`, `0x101`, `0x129` and `0x94` handlers after a
//! presented frame; no shell state or renderer is cloned.

use super::*;
use crate::app::frontend::movies_page::MoviesPage;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::shell_route::ShellRoute;
use crate::app::strings::Strings;
use crate::app::ui_sound::{UiSounds, play_ui_sounds};
use crate::ui::campaign_shell::CampaignSide;
use serde_json::{Value, json};

pub(super) mod abort_return;
mod campaign_restart;
pub(super) use campaign_restart::RestartTarget;
mod get_mods;
pub(crate) use get_mods::{GET_MODS_CHECKPOINTS, GetModsTarget};
mod lan;
pub(crate) use lan::{LAN_CHECKPOINTS, LanTarget};
mod wol;
pub(crate) use wol::{WOL_CHECKPOINTS, WolTarget};
mod opening;
pub(super) use opening::OpeningTarget;
#[cfg(test)]
pub(super) use opening::group_orders_receipt;

/// Native control corpus read from this checkout's `tools/` at capture time.
/// Diagnostics run from a development checkout, so the release binary does
/// not embed the corpus (`architecture_guards` keeps fixtures out of builds).
pub(super) fn native_corpus(path: &str) -> Result<Value> {
    let full = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .expect("vera20k-app-shell-capture sits under src/app/shell_capture_layer/")
        .join(path);
    let text = std::fs::read_to_string(&full)
        .with_context(|| format!("cannot read native corpus {}", full.display()))?;
    Ok(serde_json::from_str(&text)?)
}

/// Row-0 press point for the selected-list checkpoint (inside `0x744`).
const LIST_ROW0_POINT: (f32, f32) = (150.0, 137.0);
/// Down-arrow press point of the 17-row list's scrollbar.
const LIST_DOWN_ARROW_POINT: (f32, f32) = (509.0, 420.0);
/// Frames to present after the route settles, so reveals and pending state
/// changes show before the readback.
const SETTLE_FRAMES: u32 = 4;

/// The 14 retail Yuri's Revenge campaign missions a trigger trace may run.
pub(super) const RETAIL_CAMPAIGN_MAPS: [&str; 14] = [
    "ALL01UMD.MAP",
    "ALL02UMD.MAP",
    "ALL03UMD.MAP",
    "ALL04DMD.MAP",
    "ALL05UMD.MAP",
    "ALL06UMD.MAP",
    "ALL07SMD.MAP",
    "SOV01UMD.MAP",
    "SOV02SMD.MAP",
    "SOV03UMD.MAP",
    "SOV04DMD.MAP",
    "SOV05UMD.MAP",
    "SOV06LMD.MAP",
    "SOV07TMD.MAP",
];

/// What a Mods capture presses once the page has settled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ModsPress {
    Nothing,
    /// A row the run does not play, then Play.
    Use,
    /// Mix Mods, then Add to Mix for two mods there.
    Mix,
    /// Then Create Mix.
    MixName,
    /// Then OK, which saves the mix.
    MixMade,
    /// That row, then Delete.
    Delete,
    /// A mod the run plays, then Delete.
    DeleteInUse,
    /// As [`Self::Delete`], then the button that agrees, which deletes the mod.
    DeleteAgreed,
    /// No mod's row, which asks nothing first, then Add Mod.
    Add,
    /// The same, then Make Your Own, which makes a folder in the run's
    /// `Mods`: run it from a settings folder of its own.
    MakeOwn,
}

impl ModsPress {
    /// Whether a box is over the page once it is pressed.
    fn opens_box(self) -> bool {
        !matches!(self, Self::Nothing) && !self.mixes()
    }

    /// Whether it goes to Mix Mods.
    fn mixes(self) -> bool {
        matches!(self, Self::Mix | Self::MixName | Self::MixMade)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MoviesTarget {
    Page0x101,
    List0x129,
    List0x129Selected,
    /// Every campaign movie unlocked (diagnostic profile override), after
    /// `down_presses` down-arrow presses.
    FullList {
        down_presses: u8,
    },
    Credits {
        frame: u64,
    },
    SneakPeek {
        frame: usize,
    },
    /// Exit Game through the production teardown slide, then state 6.
    ExitConfirm,
    /// Main Menu -> Options -> Keyboard, then its category `list` open.
    Keyboard0xA3 {
        list: bool,
    },
    /// Options -> Profiles, optionally with its editor picker open.
    PlayProfiles {
        picker: bool,
    },
    /// Main Menu -> Options -> Mods: VERA's page settled, then `press`.
    Mods {
        press: ModsPress,
    },
    /// Main Menu -> Options -> Mods -> Get Mods.
    GetMods(GetModsTarget),
    /// A teardown slide held at `tick`: Exit Game on `0xE2` or Back on
    /// `0x129`.
    SlideOut {
        kind: ShellSlideKind,
        tick: u32,
    },
    /// Back on `0x129`, read back on the first frame after its teardown: the
    /// recreated `0x101` must already show its entry slide at tick 0.
    ListBackFirstFrame,
    /// Single Player -> New Campaign: dialog `0x94` settled, optionally after a
    /// press on the difficulty slider at `press` (still held, with the pointer
    /// moved to `hold_over`, when that is set), or held at `entry_tick` of its
    /// entry slide.
    Campaign0x94 {
        press: Option<(i32, i32)>,
        hold_over: Option<(i32, i32)>,
        entry_tick: Option<u32>,
    },
    /// An imported catalog row selected on the normal campaign page.
    CatalogFirstLive(usize),
    /// Normal campaign emblem admission, through the movie/loading continuation.
    CampaignStart {
        side: CampaignSide,
        target: CampaignStartTarget,
    },
    /// Back on the settled campaign page, then the recreated Single Player page.
    CampaignBack,
    /// Single Player -> Load Saved Game: dialog `0xB7` settled, or held at
    /// `entry_tick` of its entry slide.
    LoadSavedGame0xB7 {
        entry_tick: Option<u32>,
        check_sidebar: bool,
        /// Put a two-button question over the page; it answers nothing.
        browser_box: bool,
    },
    /// Main Menu -> Options: dialog `0xD5` settled, or held at `entry_tick`
    /// of its entry slide.
    Options0xD5 {
        entry_tick: Option<u32>,
        /// Rest the pointer here instead of at the neutral point.
        hover: Option<(i32, i32)>,
        /// The page captured. Another page is reached by pressing its
        /// column button on the settled dialog.
        category: crate::ui::main_menu_dialogs::options::Category,
    },
    /// Network on `0xE2`: its teardown slide, then a new `0xE2` with its
    /// own entry slide, captured once settled.
    NetworkBounce,
    Lan(LanTarget),
    Wol(WolTarget),
    /// Main Menu -> Internet: `0x10E` settled (pointer at `hover` or
    /// neutral), held at `entry_tick`, or after one of its buttons.
    WolWelcome {
        provider: crate::app::shell_wol::WolProvider,
        entry_tick: Option<u32>,
        hover: Option<(i32, i32)>,
        press: WolPress,
    },
}

impl MoviesTarget {
    fn captures_client_catalog(self, process_assets: &ProcessAssets) -> bool {
        matches!(
            self,
            Self::CatalogFirstLive(_)
                | Self::Campaign0x94 {
                    press: None,
                    hold_over: None,
                    entry_tick: None,
                }
        ) && process_assets.client_campaigns().is_some()
    }

    fn campaign_start(self) -> Option<CampaignStartTarget> {
        match self {
            Self::CatalogFirstLive(_) => Some(CampaignStartTarget::FirstLive),
            Self::CampaignStart { target, .. } => Some(target),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CampaignStartTarget {
    LoadingFirst,
    FirstLive,
    InitialSaved,
    /// Explicit-map external spawn admission, without playing preceding missions.
    ExplicitFirstLive(&'static str),
    AbortReturn,
    Opening(OpeningTarget),
    Restart(RestartTarget),
}

impl CampaignStartTarget {
    fn explicit_scenario(self) -> Option<&'static str> {
        match self {
            Self::ExplicitFirstLive(scenario) => Some(scenario),
            Self::Opening(
                OpeningTarget::RadarAlert
                | OpeningTarget::RadarRestored
                | OpeningTarget::SovietFortresses(_),
            ) => Some("SOV02SMD.MAP"),
            Self::Opening(OpeningTarget::SovietGroups(_)) => Some("SOV07TMD.MAP"),
            Self::Opening(OpeningTarget::TriggerTrace { scenario, .. }) => Some(scenario),
            Self::Restart(RestartTarget::ObjectiveExpiry) => Some("SOV02SMD.MAP"),
            Self::Restart(RestartTarget::AlternateHomeVictory) => Some("SOV06LMD.MAP"),
            Self::Restart(RestartTarget::InheritedTimerVictory) => Some("SOV01UMD.MAP"),
            _ => None,
        }
    }
}

/// A `0x10E` button the capture presses once the page has settled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WolPress {
    None,
    /// My Information: `0x10E` slides out and the `TXT_APIMISSING` box shows.
    MyInformation,
    /// Main Menu: `0x10E` slides out and a new `0xE2` settles.
    MainMenu,
}

/// Client points of the pressed buttons at 800x600.
const WOL_MY_INFORMATION_POINT: (i32, i32) = (720, 388);
const WOL_MAIN_MENU_POINT: (i32, i32) = (720, 556);

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Phase {
    #[default]
    MainMenu,
    Page,
    List,
    /// Press the requested subpage button once Options has settled.
    OptionsSubpage,
    PlayProfiles,
    Mods,
    GetMods,
    MixMods,
    /// Until the Mods page is back with the new mix.
    MixMade,
    /// Until the Get Mods page shows what the capture is of.
    GetModsShown,
    Keyboard,
    Credits,
    Movie,
    Exit,
    SlideOut,
    SinglePlayerPage,
    Campaign,
    /// The emblem press has been presented; the next frame releases it.
    CampaignPressed,
    CampaignStarting,
    CampaignInitialSaved,
    CampaignReturning,
    CampaignAbortMenu,
    CampaignLeaving,
    /// The restart driver owns the route from the first live frame.
    CampaignRestart,
    LoadSavedGame,
    SavedGameLoading,
    SavedGameButtonsChecked,
    Options,
    /// Network pressed: waiting for the teardown to commit.
    NetworkLeaving,
    /// A new `0xE2` exists: waiting for its entry slide to be seen.
    NetworkReturning,
    /// The new `0xE2`'s entry slide was seen: waiting for steady paint.
    NetworkReturned,
    Wol,
    /// A `0x10E` button was pressed: waiting for its teardown and result.
    WolLeaving,
    Settling(u32),
}

pub(super) struct MoviesCapture {
    target: MoviesTarget,
    phase: Phase,
    route: Vec<Value>,
    /// A read-only receipt of the ordinary LoadingRequest, observed before it
    /// retires. This does not supply inputs to the loader or simulation.
    observed_campaign_startup: Option<Value>,
    /// Abort-return observes the installed owners once before opening B5.
    observed_campaign_runtime: Option<Value>,
    observed_exit_cascade: bool,
    abort_input: Option<abort_return::AbortReturnInput>,
    restart: Option<campaign_restart::RestartCapture>,
    restart_save_directory: PathBuf,
    saves_isolated: bool,
    opening: Option<opening::OpeningCapture>,
    lan: Option<lan::LanCapture>,
    wol: Option<wol::WolCapture>,
}

impl MoviesCapture {
    pub(super) fn new(
        target: MoviesTarget,
        output: &Path,
        live_lan: Option<super::LiveLanConfig>,
        live_online: Option<super::LiveOnlineConfig>,
    ) -> Self {
        Self {
            target,
            lan: if let MoviesTarget::Lan(target) = target {
                let mut capture = lan::LanCapture::new(target);
                capture.configure_live(live_lan, live_online);
                Some(capture)
            } else {
                None
            },
            wol: if let MoviesTarget::Wol(target) = target {
                Some(wol::WolCapture::new(target))
            } else {
                None
            },
            phase: Phase::MainMenu,
            route: Vec::new(),
            observed_campaign_startup: None,
            observed_campaign_runtime: None,
            observed_exit_cascade: false,
            abort_input: None,
            restart: None,
            restart_save_directory: output.with_extension(
                if matches!(
                    target,
                    MoviesTarget::CampaignStart {
                        target: CampaignStartTarget::Opening(_),
                        ..
                    }
                ) {
                    "opening-saves"
                } else {
                    "restart-saves"
                },
            ),
            saves_isolated: false,
            opening: match target {
                MoviesTarget::CampaignStart {
                    target: CampaignStartTarget::Opening(target),
                    ..
                } => Some(opening::OpeningCapture::new(
                    target,
                    output.with_extension("opening-saves"),
                )),
                _ => None,
            },
        }
    }

    pub(super) fn timeout(&self) -> Duration {
        if let Some(lan) = &self.lan {
            return lan.timeout();
        }
        if let Some(wol) = &self.wol {
            return wol.timeout();
        }
        if let MoviesTarget::CampaignStart {
            target: CampaignStartTarget::Restart(target),
            ..
        } = self.target
        {
            return target.timeout();
        }
        self.opening
            .as_ref()
            .map_or(Duration::from_secs(60), opening::OpeningCapture::timeout)
    }

    fn slide_settled(frontend: &ShellFrontendView<'_>, kind: ShellSlideKind) -> bool {
        frontend.chrome.first_paint_slide().is_none()
            && frontend.chrome.slide_active_shell() == Some(kind)
    }

    /// The Mods page's row and button for `press`, through the ordinary
    /// pointer handlers: `press`'s button for the first mod in view that the
    /// run does not play and can, or Add Mod, for a new mod
    /// where it asks, and then Make Your Own in its box.
    fn press_mod_row_and(host: &mut dyn ShellCaptureHost, press: ModsPress) -> Result<()> {
        use crate::ui::mods_shell;
        let adds = matches!(press, ModsPress::Add | ModsPress::MakeOwn);
        let presses = {
            let owners = host.owners();
            let layout = crate::app::frontend::shell_layout::mods_layout(
                &owners.renderer.gpu,
                owners.shell_layout.wide(),
            );
            let button = |id| {
                layout
                    .page
                    .button_rect(id)
                    .context("the Mods page lacks the button to press")
            };
            if adds {
                vec![button(mods_shell::ADD)?]
            } else {
                let mods = owners.frontend.mods;
                let page = mods.page().context("the Mods page has no list")?;
                let (geometry, view) =
                    crate::app::frontend::movies_credits_render::family_list_view(
                        owners.dialogs,
                        mods_shell::DIALOG,
                    )
                    .context("the Mods page has no list")?;
                let row = page
                    .iter()
                    .skip(view.top)
                    .take(geometry.visible_rows)
                    .position(|row| {
                        let in_use = press == ModsPress::DeleteInUse;
                        let playable = row.needs.is_none() && row.missing.is_none();
                        !row.is_original() && playable && mods.in_use(row) == in_use
                    })
                    .map(|visible| geometry.row(visible))
                    .context("the Mods list shows no row to pick")?;
                let id = match press {
                    ModsPress::Delete | ModsPress::DeleteInUse | ModsPress::DeleteAgreed => {
                        mods_shell::DELETE
                    }
                    _ => mods_shell::USE,
                };
                vec![row, button(id)?]
            }
        };
        for rect in presses {
            get_mods::press(host, rect);
        }
        ensure!(
            host.owners().frontend.main_menu.shell_message_box().is_some() == press.opens_box(),
            "the Mods page's button did not do what the capture is of"
        );
        if press == ModsPress::DeleteAgreed {
            Self::press_box_button(host, crate::ui::shell::modal::control::OK)?;
        }
        // With a mod selected, Add Mod first asks whether to add to it.
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        if adds
            && matches!(
                host.owners().frontend.main_menu.shell_message_box(),
                Some(crate::app::frontend::frontend_owners::ShellMessageBox {
                    purpose: crate::app::frontend::frontend_owners::ShellMessageBoxPurpose::ModAddChoice(_),
                    ..
                })
            )
        {
            Self::press_box_button(host, crate::ui::shell::modal::control::OK)?;
        }
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        if press == ModsPress::MakeOwn {
            Self::press_box_button(host, crate::app::shell_mod_import::MAKE_OWN)?;
        }
        Ok(())
    }

    /// Button `id` of the open message box, through its pointer handler.
    pub(super) fn press_box_button(host: &mut dyn ShellCaptureHost, id: u16) -> Result<()> {
        let rect = {
            let owners = host.owners();
            let open = (owners.frontend.main_menu.shell_message_box())
                .context("no box is open")?;
            crate::app::frontend::shell_layout::shell_box_parts(
                &owners.renderer.gpu,
                &open.shell_box,
            )
            .rect_of(id)
            .context("the open box lacks the button to press")?
        };
        host.owners_mut()
            .match_state
            .input
            .set_cursor_position((rect.x + rect.w / 2) as f32, (rect.y + rect.h / 2) as f32);
        entry::handle_shell_message_box_mouse(host, true);
        entry::handle_shell_message_box_mouse(host, false);
        Ok(())
    }

    fn campaign_mouse_move(host: &mut dyn ShellCaptureHost) {
        let owners = host.owners_mut();
        let rules = crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                owners.frontend.chrome.shell_route(),
                owners.frontend.chrome.screen(),
            ),
            owners.shell_rules,
            owners.match_state.sim_runtime.rules(),
        );
        crate::app::shell_campaign::handle_campaign_mouse_move(
            &owners.renderer.gpu,
            owners.frontend.chrome,
            owners.frontend.campaign_shell,
            owners.dialogs,
            owners.shell_layout,
            owners.match_state.input,
            rules,
            owners.process_assets,
            &mut owners.audio.sfx_player,
        );
    }

    fn campaign_mouse_down(host: &mut dyn ShellCaptureHost) {
        let owners = host.owners_mut();
        let rules = crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                owners.frontend.chrome.shell_route(),
                owners.frontend.chrome.screen(),
            ),
            owners.shell_rules,
            owners.match_state.sim_runtime.rules(),
        );
        crate::app::shell_campaign::handle_campaign_mouse_down(
            &owners.renderer.gpu,
            owners.frontend.chrome,
            owners.frontend.campaign_shell,
            owners.dialogs,
            owners.shell_layout,
            owners.match_state.input,
            rules,
            owners.process_assets,
            &mut owners.audio.sfx_player,
        );
    }

    fn press_catalog_row(host: &mut dyn ShellCaptureHost, index: usize) -> Result<()> {
        use crate::app::frontend::movies_credits_render::family_list_view;
        use crate::ui::campaign_shell::{CAMPAIGN_DIALOG, catalog};
        use crate::ui::movies_credits_shell::family_list_selected;
        let view = |host: &dyn ShellCaptureHost| {
            family_list_view(host.owners().dialogs, CAMPAIGN_DIALOG)
                .context("campaign list missing")
        };
        let (geometry, list) = view(host)?;
        if !(list.top..list.top + geometry.visible_rows).contains(&index) {
            // Three rows per notch. Land on, or just before, the requested row.
            let notches = if index > list.top {
                -(((index - list.top) / 3) as f32)
            } else {
                (list.top - index).div_ceil(3) as f32
            };
            crate::app::shell_campaign::campaign_catalog_wheel(host.owners_mut().dialogs, notches);
        }
        let (geometry, list) = view(host)?;
        let visible = index
            .checked_sub(list.top)
            .filter(|row| *row < geometry.visible_rows)
            .context("mission is outside the scrolled list")?;
        let start = {
            let owners = host.owners();
            crate::app::frontend::shell_layout::campaign_catalog_layout(
                &owners.renderer.gpu,
                owners.shell_layout.wide(),
            )
            .page
            .button_rect(catalog::START)
            .context("campaign Start missing")?
        };
        for rect in [geometry.row(visible), start] {
            host.owners_mut().match_state.input.set_cursor_position(
                (rect.x + rect.w / 2) as f32,
                (rect.y + rect.h / 2) as f32,
            );
            Self::campaign_mouse_move(host);
            Self::campaign_mouse_down(host);
            entry::handle_campaign_mouse_up(host);
            ensure!(
                family_list_selected(host.owners().dialogs, CAMPAIGN_DIALOG) == Some(index),
                "mission row press selected a different mission"
            );
        }
        ensure!(
            host.owners().frontend.shell_exit.is_some(),
            "Start did not leave the campaign list"
        );
        Ok(())
    }

    pub(super) fn restore_neutral_pointer(gpu: &GpuContext, input: &mut MatchInputState) {
        let config = gpu.config();
        // A scaled window (VERA's room's capture) rests it at its centre.
        let (x, y) = match (config.width, config.height) {
            (EXPECTED_WIDTH, EXPECTED_HEIGHT) | (640, 480) => {
                (EXPECTED_CURSOR_X, EXPECTED_CURSOR_Y)
            }
            (width, height) => (width / 2, height / 2),
        };
        input.set_cursor_position(x as f32, y as f32);
    }

    pub(super) fn after_present(
        &mut self,
        host: &mut dyn ShellCaptureHost,
        rendered: PresentedShell,
        frame: u32,
    ) -> Result<()> {
        if self.phase == Phase::SavedGameLoading {
            if *host.owners().frontend.chrome.screen() == GameScreen::InGame {
                check_loaded_sidebar_buttons(host)?;
                {
                    let owners = host.owners_mut();
                    Self::restore_neutral_pointer(&owners.renderer.gpu, owners.match_state.input);
                }
                self.route.push(json!({
                    "frame": frame, "action": "loaded sidebar buttons opened Diplomacy and Options"
                }));
                self.phase = Phase::SavedGameButtonsChecked;
            }
            return Ok(());
        }
        if self.phase == Phase::SavedGameButtonsChecked {
            return Ok(());
        }
        if self.target.campaign_start().is_some() && !self.saves_isolated {
            host.owners_mut()
                .persistence
                .isolate_capture_saves(&self.restart_save_directory)?;
            self.saves_isolated = true;
        }
        if let Some(lan) = self.lan.as_mut() {
            return lan.after_present(host, rendered, frame);
        }
        if let Some(wol) = self.wol.as_mut() {
            return wol.after_present(host, rendered, frame);
        }
        if let Some(restart) = self.restart.as_mut() {
            return restart.after_present(host, rendered, &mut self.route, frame);
        }
        if matches!(
            self.target,
            MoviesTarget::CampaignStart {
                target: CampaignStartTarget::InitialSaved,
                ..
            }
        ) && self.phase == Phase::CampaignStarting
            && *host.owners().frontend.chrome.screen() == GameScreen::InGame
        {
            {
                let mut owners = host.owners_mut();
                self.observed_campaign_runtime = Some(campaign_runtime_receipt(
                    owners.platform,
                    owners.renderer,
                    owners.frontend.chrome.screen(),
                    &owners.match_state.as_view(),
                    owners.settings,
                )?);
                let owner = crate::app::input::commands::preferred_local_owner_name(
                    owners.match_state.sim_runtime,
                )
                .context("initial save control has no local player")?;
                // The ordinary Options producer queues this before the admitted
                // frame. The automatic file must contain its consumed value.
                let mut sounds = UiSounds::default();
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    owners.frontend.chrome.shell_route(),
                    owners.frontend.chrome.screen(),
                );
                owners.match_state.schedule_command(
                    owners.platform,
                    owners.renderer,
                    owners.diag,
                    &owners.frontend,
                    rules_source,
                    owners.shell_rules,
                    &mut sounds,
                    owners.settings,
                    &owner,
                    crate::sim::command::Command::SetGameSpeed { speed: 2 },
                );
                play_ui_sounds(
                    crate::app::shell_rules::active_rules(
                        rules_source,
                        owners.shell_rules,
                        owners.match_state.sim_runtime.rules(),
                    ),
                    owners.process_assets.audio_catalog(),
                    &mut owners.audio.sfx_player,
                    sounds,
                );
            }
            entry::advance_in_game_runtime_exact_step(host)?;
            self.route.push(
                json!({"frame": frame, "action": "initial campaign Logic step",
                "input": "ordinary Options SetGameSpeed producer", "speed": 2}),
            );
            let (path, bytes, modified) = {
                let owners = host.owners();
                let entries = owners.persistence.repository.browser_entries();
                ensure!(entries.len() == 1, "initial save did not create one slot");
                let path = entries[0].0.path.clone();
                let bytes = owners.persistence.repository.read(&path)?;
                let modified = std::fs::metadata(&path)?.modified()?;
                (path, bytes, modified)
            };
            entry::try_load_save_file(host, &path)
                .context("load the initial automatic save through the ordinary loader")?;
            entry::advance_in_game_runtime_exact_step(host)?;
            ensure!(
                host.owners().persistence.repository.read(&path)? == bytes
                    && std::fs::metadata(&path)?.modified()? == modified,
                "loading the initial save rewrote it on the next Logic step"
            );
            self.route.push(
                json!({"frame": frame, "action": "initial save loaded and resumed",
                "save_file_unchanged": true}),
            );
            self.phase = Phase::CampaignInitialSaved;
            return Ok(());
        }
        if self.phase == Phase::CampaignInitialSaved {
            return Ok(());
        }
        let starting_campaign =
            self.target.campaign_start().is_some() && self.phase == Phase::CampaignStarting;
        let aborting_campaign = matches!(
            self.target,
            MoviesTarget::CampaignStart {
                target: CampaignStartTarget::AbortReturn,
                ..
            }
        ) && matches!(
            self.phase,
            Phase::CampaignAbortMenu | Phase::CampaignLeaving
        );
        {
            let owners = host.owners();
            ensure!(
                *owners.frontend.chrome.screen() == GameScreen::MainMenu
                    || ((starting_campaign || aborting_campaign)
                        && matches!(
                            owners.frontend.chrome.screen(),
                            GameScreen::Loading | GameScreen::InGame
                        )),
                "movies capture left its admitted shell/loading route"
            );
            ensure!(
                owners.frontend.main_menu.shell_error().is_none(),
                "movies capture encountered the shell fallback"
            );
        }
        if starting_campaign {
            {
                let owners = host.owners();
                if let MoviesTarget::CatalogFirstLive(row) = self.target
                    && let Some(notice) = owners.frontend.main_menu.shell_message_box()
                {
                    let mission = owners
                        .process_assets
                        .client_campaigns()
                        .and_then(|rows| rows.get(row))
                        .context("selected catalog mission is missing")?;
                    bail!(
                        "Campaign row {row} ({} / {}) returned to the shell: {}",
                        mission.id,
                        mission.scenario,
                        notice.shell_box.body
                    );
                }
                if let Some(startup) = owners.loading.campaign_startup() {
                    let observed = campaign_startup_receipt(startup);
                    if let Some(prior) = self.observed_campaign_startup.as_ref() {
                        ensure!(
                            prior == &observed,
                            "selected campaign changed during loading"
                        );
                    } else {
                        self.route
                            .push(json!({"frame": frame, "action": "campaign loading admitted"}));
                        self.observed_campaign_startup = Some(observed);
                    }
                }
            }
            if rendered == PresentedShell::FullscreenMovie {
                let displayed_frame = {
                    let owners = host.owners();
                    let displayed_frame = owners
                        .movie_player
                        .displayed_frame()
                        .context("campaign movie ended before its presented frame")?;
                    // Play_Movie5BED40 accepts only the ordinary bare Escape release.
                    // Present one actual frame before taking that handler.
                    ensure!(
                        owners.platform.modifiers.live().is_empty(),
                        "movie skip requires bare Escape"
                    );
                    displayed_frame
                };
                entry::fullscreen_movie_key(host, winit::keyboard::KeyCode::Escape, true);
                entry::fullscreen_movie_key(host, winit::keyboard::KeyCode::Escape, false);
                self.route
                    .push(json!({"frame": frame, "action": "movie Escape release",
                    "movie_frame": displayed_frame}));
            }
            if matches!(
                self.target,
                MoviesTarget::CampaignStart {
                    target: CampaignStartTarget::AbortReturn,
                    ..
                }
            ) && *host.owners().frontend.chrome.screen() == GameScreen::InGame
            {
                {
                    let owners = host.owners();
                    ensure!(
                        self.observed_campaign_startup.is_some(),
                        "installed campaign was not observed loading"
                    );
                    self.observed_campaign_runtime = Some(campaign_runtime_receipt(
                        owners.platform,
                        owners.renderer,
                        owners.frontend.chrome.screen(),
                        &owners.match_state,
                        owners.settings,
                    )?);
                }
                self.route
                    .push(json!({"frame": frame, "action": "first live observed", "tick": 0}));
                self.abort_input = Some(abort_return::AbortReturnInput::begin(
                    host,
                    &mut self.route,
                    frame,
                    abort_return::AbortGoal::Choose(Some(
                        crate::ui::shell::abort::AbortButton::Leave,
                    )),
                    true,
                )?);
                self.phase = Phase::CampaignAbortMenu;
            }
            if let MoviesTarget::CampaignStart {
                target: CampaignStartTarget::Restart(target),
                ..
            } = self.target
                && *host.owners().frontend.chrome.screen() == GameScreen::InGame
            {
                {
                    let owners = host.owners();
                    ensure!(
                        self.observed_campaign_startup.is_some(),
                        "installed campaign was not observed loading"
                    );
                    self.observed_campaign_runtime = Some(campaign_runtime_receipt(
                        owners.platform,
                        owners.renderer,
                        owners.frontend.chrome.screen(),
                        &owners.match_state,
                        owners.settings,
                    )?);
                }
                self.restart = Some(campaign_restart::RestartCapture::begin(
                    target,
                    host,
                    &mut self.route,
                    frame,
                    &self.restart_save_directory,
                )?);
                self.phase = Phase::CampaignRestart;
            }
            if *host.owners().frontend.chrome.screen() == GameScreen::InGame
                && let Some(opening) = self.opening.as_mut()
            {
                ensure!(
                    self.observed_campaign_startup.is_some(),
                    "opening was not preceded by ordinary campaign loading"
                );
                opening.after_present(host)?;
            }
            return Ok(());
        }
        if aborting_campaign {
            return self.campaign_abort_after_present(host, frame);
        }
        match (self.phase, rendered) {
            (Phase::MainMenu, PresentedShell::MainMenu) => {
                // Only VERA's room's capture runs in a scaled window
                // (`parse_launch_args`).
                let ready = {
                    let owners = host.owners();
                    let rules = crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            owners.frontend.chrome.shell_route(),
                            owners.frontend.chrome.screen(),
                        ),
                        owners.shell_rules,
                        owners.match_state.sim_runtime.rules(),
                    );
                    let snapshot = MainMenuCaptureSnapshot::from_state(
                        owners.platform,
                        owners.renderer,
                        owners.shell_art,
                        &owners.frontend,
                        &owners.match_state,
                        rules,
                        owners.settings,
                    )
                    .scaled_as_reference();
                    let window_cursor = self.target.captures_client_catalog(owners.process_assets)
                        && owners.platform.pointer.os_cursor_visible() == Some(true);
                    main_menu_capture_ready(snapshot, false, window_cursor)?
                };
                if ready {
                    let exit_phase = match self.target {
                        MoviesTarget::ExitConfirm => Some(Phase::Exit),
                        MoviesTarget::SlideOut {
                            kind: ShellSlideKind::MainMenu,
                            ..
                        } => Some(Phase::SlideOut),
                        _ => None,
                    };
                    if matches!(self.target, MoviesTarget::WolWelcome { .. }) {
                        self.route
                            .push(json!({"dialog": 0xe2, "frame": frame, "action": "Internet"}));
                        entry::leave_shell_dialog(
                            host,
                            crate::app::frontend::shell_transition::ShellSlideKind::MainMenu,
                            LeaveShellThen::MainMenuAction(
                                crate::ui::main_menu_shell::MainMenuShellAction::WwOnline,
                            ),
                        );
                        self.phase = Phase::Wol;
                        return Ok(());
                    }
                    if self.target == MoviesTarget::NetworkBounce {
                        self.route
                            .push(json!({"dialog": 0xe2, "frame": frame, "action": "Network"}));
                        entry::leave_shell_dialog(
                            host,
                            crate::app::frontend::shell_transition::ShellSlideKind::MainMenu,
                            LeaveShellThen::MainMenuAction(
                                crate::ui::main_menu_shell::MainMenuShellAction::Network,
                            ),
                        );
                        ensure!(
                            host.owners().frontend.shell_exit.is_some(),
                            "Network did not start the 0xE2 teardown slide"
                        );
                        self.phase = Phase::NetworkLeaving;
                        return Ok(());
                    }
                    if matches!(
                        self.target,
                        MoviesTarget::Mods { .. }
                            | MoviesTarget::GetMods(_)
                            | MoviesTarget::PlayProfiles { .. }
                            | MoviesTarget::Keyboard0xA3 { .. }
                    ) {
                        self.route
                            .push(json!({"dialog": 0xe2, "frame": frame, "action": "Options"}));
                        entry::handle_main_menu_shell_action(
                            host,
                            crate::ui::main_menu_shell::MainMenuShellAction::Options,
                        );
                        self.phase = Phase::OptionsSubpage;
                        return Ok(());
                    }
                    if let MoviesTarget::Options0xD5 { category, .. } = self.target {
                        self.route
                            .push(json!({"dialog": 0xe2, "frame": frame, "action": "Options"}));
                        entry::handle_main_menu_shell_action(
                            host,
                            crate::ui::main_menu_shell::MainMenuShellAction::Options,
                        );
                        // Older explicitly named settings and hover captures still
                        // exercise the legacy layout used by the in-game pages.
                        if Category::ALL.contains(&category)
                            && let Some(dialog) =
                                host.owners_mut().frontend.main_menu.options_dialog_mut()
                        {
                            dialog.select_category(category);
                        }
                        self.phase = Phase::Options;
                        return Ok(());
                    }
                    if matches!(
                        self.target,
                        MoviesTarget::Campaign0x94 { .. }
                            | MoviesTarget::CampaignStart { .. }
                            | MoviesTarget::CatalogFirstLive(_)
                            | MoviesTarget::CampaignBack
                            | MoviesTarget::LoadSavedGame0xB7 { .. }
                    ) {
                        self.route.push(
                            json!({"dialog": 0xe2, "frame": frame, "action": "SinglePlayer"}),
                        );
                        entry::handle_main_menu_shell_action(
                            host,
                            crate::ui::main_menu_shell::MainMenuShellAction::SinglePlayer,
                        );
                        self.phase = Phase::SinglePlayerPage;
                        return Ok(());
                    }
                    if let Some(next) = exit_phase {
                        self.route
                            .push(json!({"dialog": 0xe2, "frame": frame, "action": "ExitGame"}));
                        entry::leave_shell_dialog(
                            host,
                            crate::app::frontend::shell_transition::ShellSlideKind::MainMenu,
                            LeaveShellThen::MainMenuAction(
                                crate::ui::main_menu_shell::MainMenuShellAction::ExitGame,
                            ),
                        );
                        self.phase = next;
                        return Ok(());
                    }
                    self.route.push(
                        json!({"dialog": 0xe2, "frame": frame, "action": "MoviesAndCredits"}),
                    );
                    entry::handle_main_menu_shell_action(
                        host,
                        crate::ui::main_menu_shell::MainMenuShellAction::MoviesAndCredits,
                    );
                    self.phase = Phase::Page;
                }
            }
            (Phase::Page, PresentedShell::MoviesAndCredits) => {
                if Self::slide_settled(&host.owners().frontend, ShellSlideKind::MoviesAndCredits) {
                    let action = match self.target {
                        MoviesTarget::Page0x101 => {
                            self.phase = Phase::Settling(SETTLE_FRAMES);
                            return Ok(());
                        }
                        MoviesTarget::List0x129
                        | MoviesTarget::List0x129Selected
                        | MoviesTarget::ListBackFirstFrame
                        | MoviesTarget::SlideOut {
                            kind: ShellSlideKind::MovieList,
                            ..
                        } => {
                            self.phase = Phase::List;
                            crate::ui::movies_credits_shell::MoviesCreditsAction::PlayMovies
                        }
                        MoviesTarget::FullList { .. } => {
                            use crate::ui::movies_credits_shell::MovieCatalog;
                            let catalog = MovieCatalog::for_launch();
                            let progress = catalog.full_progress();
                            host.owners_mut().settings.unlock_every_movie(catalog);
                            self.route.push(json!({"frame": frame,
                                "action": "diagnostic movie progress override", "progress": [progress.soviet, progress.allied]}));
                            self.phase = Phase::List;
                            crate::ui::movies_credits_shell::MoviesCreditsAction::PlayMovies
                        }
                        MoviesTarget::Credits { .. } => {
                            self.phase = Phase::Credits;
                            crate::ui::movies_credits_shell::MoviesCreditsAction::ViewCredits
                        }
                        MoviesTarget::SneakPeek { .. } => {
                            self.phase = Phase::Movie;
                            crate::ui::movies_credits_shell::MoviesCreditsAction::SneakPeeks
                        }
                        MoviesTarget::ExitConfirm
                        | MoviesTarget::Mods { .. }
                        | MoviesTarget::GetMods(_)
                        | MoviesTarget::PlayProfiles { .. }
                        | MoviesTarget::Keyboard0xA3 { .. }
                        | MoviesTarget::SlideOut { .. }
                        | MoviesTarget::Campaign0x94 { .. }
                        | MoviesTarget::CampaignStart { .. }
                        | MoviesTarget::CatalogFirstLive(_)
                        | MoviesTarget::CampaignBack
                        | MoviesTarget::LoadSavedGame0xB7 { .. }
                        | MoviesTarget::Options0xD5 { .. }
                        | MoviesTarget::Lan(_)
                        | MoviesTarget::Wol(_)
                        | MoviesTarget::NetworkBounce
                        | MoviesTarget::WolWelcome { .. } => {
                            bail!("{:?} capture reached the 0x101 page", self.target)
                        }
                    };
                    self.route.push(
                        json!({"dialog": 0x101, "frame": frame, "action": format!("{action:?}")}),
                    );
                    let effect = {
                        let owners = host.owners_mut();
                        crate::app::shell_movies_credits::handle_movies_credits_action(
                            &owners.renderer.gpu,
                            owners.frontend.chrome,
                            owners.frontend.main_menu,
                            owners.movies,
                            owners.dialogs,
                            owners.settings,
                            action,
                        )
                    };
                    if let Some(effect) = effect {
                        match effect {
                            crate::app::shell_movies_credits::MoviesCreditsEffect::SneakPeeks => {
                                entry::start_fullscreen_movie(
                                    host,
                                    crate::app::shell_movies_credits::SNEAK_PEEK_MOVIE,
                                )
                            }
                            crate::app::shell_movies_credits::MoviesCreditsEffect::ViewCredits => {
                                entry::start_credits_roll(
                                    host,
                                    crate::app::frontend::credits_roll::CreditsReturn::MoviesAndCredits,
                                )
                            }
                        }
                    }
                }
            }
            (Phase::SinglePlayerPage, PresentedShell::SinglePlayer) => {
                if Self::slide_settled(&host.owners().frontend, ShellSlideKind::SinglePlayer) {
                    use crate::ui::single_player_shell::SinglePlayerShellAction;
                    let (action, phase) = match self.target {
                        MoviesTarget::LoadSavedGame0xB7 { .. } => {
                            ensure!(
                                host.owners()
                                    .frontend
                                    .main_menu
                                    .single_player_shell_state()
                                    .load_saved_game_enabled,
                                "Load Saved Game is disabled: no readable save in the saves directory"
                            );
                            (SinglePlayerShellAction::LoadSavedGame, Phase::LoadSavedGame)
                        }
                        _ => (SinglePlayerShellAction::NewCampaign, Phase::Campaign),
                    };
                    self.route.push(
                        json!({"dialog": 0x100, "frame": frame, "action": format!("{action:?}")}),
                    );
                    // The page button through the production teardown.
                    entry::leave_shell_dialog(
                        host,
                        crate::app::frontend::shell_transition::ShellSlideKind::SinglePlayer,
                        LeaveShellThen::SinglePlayerAction(action),
                    );
                    self.phase = phase;
                }
            }
            // Entry-slide frames present through the generic slide renderer.
            (Phase::Campaign, PresentedShell::Other | PresentedShell::Campaign)
                if matches!(
                    self.target,
                    MoviesTarget::Campaign0x94 {
                        entry_tick: Some(_),
                        ..
                    }
                ) =>
            {
                let MoviesTarget::Campaign0x94 {
                    entry_tick: Some(target),
                    ..
                } = self.target
                else {
                    unreachable!("matched above");
                };
                let owners = host.owners_mut();
                let tick = owners
                    .frontend
                    .chrome
                    .first_paint_slide()
                    .filter(|_| {
                        owners.frontend.chrome.slide_active_shell() == Some(ShellSlideKind::Campaign)
                    })
                    .map(|wave| wave.tick());
                if let Some(tick) = tick {
                    ensure!(tick <= target, "entry slide passed tick {target}");
                    if tick == target {
                        if let Some(wave) = owners.frontend.chrome.first_paint_slide_mut() {
                            wave.hold_for_capture();
                        }
                        self.route.push(json!({"dialog": 0x94, "frame": frame,
                            "action": "hold entry slide", "tick": tick}));
                        self.phase = Phase::Settling(SETTLE_FRAMES);
                    }
                }
            }
            (Phase::LoadSavedGame, PresentedShell::Other | PresentedShell::LoadSavedGame) => {
                let MoviesTarget::LoadSavedGame0xB7 {
                    entry_tick,
                    check_sidebar,
                    browser_box,
                } = self.target
                else {
                    bail!("load phase without a load target");
                };
                if let Some(target) = entry_tick {
                    let owners = host.owners_mut();
                    let tick = owners
                        .frontend
                        .chrome
                        .first_paint_slide()
                        .filter(|_| {
                            owners.frontend.chrome.slide_active_shell()
                                == Some(ShellSlideKind::LoadSavedGame)
                        })
                        .map(|wave| wave.tick());
                    if let Some(tick) = tick {
                        ensure!(tick <= target, "entry slide passed tick {target}");
                        if tick == target {
                            if let Some(wave) = owners.frontend.chrome.first_paint_slide_mut() {
                                wave.hold_for_capture();
                            }
                            self.route.push(json!({"dialog": 0xb7, "frame": frame,
                                "action": "hold entry slide", "tick": tick}));
                            self.phase = Phase::Settling(SETTLE_FRAMES);
                        }
                    }
                } else if rendered == PresentedShell::LoadSavedGame
                    && Self::slide_settled(&host.owners().frontend, ShellSlideKind::LoadSavedGame)
                {
                    if check_sidebar {
                        // Start with the process state a confirmed Abort leaves behind.
                        host.owners_mut().match_state.menus.set_modal_latch(false);
                        click_load_page_button(host, crate::ui::shell::saved_games::LOAD_BUTTON)?;
                        ensure!(
                            host.owners().persistence.pending_load.is_some(),
                            "Load did not queue the selected save"
                        );
                        self.phase = Phase::SavedGameLoading;
                        return Ok(());
                    }
                    let results = {
                        let owners = host.owners_mut();
                        Self::restore_neutral_pointer(
                            &owners.renderer.gpu,
                            owners.match_state.input,
                        );
                        if browser_box {
                            use crate::ui::skirmish_shell as skirmish;
                            owners.saved_games.show_prompt(skirmish::SavedSeedPrompt {
                                purpose: skirmish::SavedSeedPromptPurpose::Error,
                                body: "This box loads nothing.".into(),
                                affirmative: "Yes".into(),
                                negative: Some("No".into()),
                            });
                        }
                        crate::app::shell_load_saved_game::handle_load_saved_game_mouse_move(
                            &owners.renderer.gpu,
                            owners.frontend.chrome,
                            owners.shell_layout,
                            owners.match_state.input,
                            owners.saved_games,
                        )
                    };
                    entry::apply_saved_game_input(host, results);
                    self.route.push(
                        json!({"dialog": 0xb7, "frame": frame, "action": "pointer at neutral"}),
                    );
                    self.phase = Phase::Settling(SETTLE_FRAMES);
                }
            }
            (Phase::Options, PresentedShell::Other | PresentedShell::Options) => {
                use crate::ui::main_menu_dialogs::options::LauncherButton;
                let MoviesTarget::Options0xD5 {
                    entry_tick,
                    hover,
                    category,
                } = self.target
                else {
                    bail!("options phase without an options target");
                };
                if let Some(target) = entry_tick {
                    let owners = host.owners_mut();
                    let tick = owners
                        .frontend
                        .chrome
                        .first_paint_slide()
                        .filter(|_| {
                            owners.frontend.chrome.slide_active_shell() == Some(ShellSlideKind::Options)
                        })
                        .map(|wave| wave.tick());
                    if let Some(tick) = tick {
                        ensure!(tick <= target, "entry slide passed tick {target}");
                        if tick == target {
                            if let Some(wave) = owners.frontend.chrome.first_paint_slide_mut() {
                                wave.hold_for_capture();
                            }
                            self.route.push(json!({"dialog": 0xd5, "frame": frame,
                                "action": "hold entry slide", "tick": tick}));
                            self.phase = Phase::Settling(SETTLE_FRAMES);
                        }
                    }
                } else {
                    let (showing, settled) = {
                        let owners = host.owners();
                        (
                            owners
                                .frontend
                                .main_menu
                                .options_dialog()
                                .map(|dialog| dialog.category()),
                            rendered == PresentedShell::Options
                                && owners.frontend.shell_exit.is_none()
                                && Self::slide_settled(&owners.frontend, ShellSlideKind::Options),
                        )
                    };
                    if settled && let Some(showing) = showing.filter(|&showing| showing != category)
                    {
                        // A launcher page button slides the column out and back
                        // in on its page (`handle_launcher_options_mouse`).
                        {
                            let owners = host.owners_mut();
                            let (plan, has_mods) = if let Some(dialog) =
                                owners.frontend.main_menu.options_dialog_mut()
                            {
                                if !crate::ui::main_menu_dialogs::options::shell::launcher_category_visible(
                                    category,
                                    dialog.menu_plan(),
                                ) {
                                    dialog.set_menu_plan(
                                        crate::util::play_profiles::MenuPlan::full(),
                                    );
                                }
                                (dialog.menu_plan(), dialog.has_installed_mods())
                            } else {
                                (crate::util::play_profiles::MenuPlan::full(), true)
                            };
                            let layout =
                                crate::app::frontend::shell_layout::launcher_options_layout(
                                    owners.platform,
                                    owners.renderer,
                                    owners.frontend.chrome.screen(),
                                    owners.settings,
                                    showing,
                                    plan,
                                    has_mods,
                                );
                            let rect = layout
                                .button_rect(LauncherButton::Category(category))
                                .context("D5 page button")?;
                            owners.match_state.input.set_cursor_position(
                                (rect.x + rect.w / 2) as f32,
                                (rect.y + rect.h / 2) as f32,
                            );
                        }
                        entry::handle_launcher_options_mouse(host, None);
                        entry::handle_launcher_options_mouse(host, Some(true));
                        entry::handle_launcher_options_mouse(host, Some(false));
                        ensure!(
                            host.owners().frontend.shell_exit.is_some(),
                            "the settings page button did not start its slide"
                        );
                        self.route.push(json!({"dialog": 0xd5, "frame": frame,
                            "action": "page button through ordinary pointer handler",
                            "page": format!("{category:?}")}));
                    } else if settled && showing == Some(category) {
                        {
                            let owners = host.owners_mut();
                            Self::restore_neutral_pointer(
                                &owners.renderer.gpu,
                                owners.match_state.input,
                            );
                            if let Some((x, y)) = hover {
                                owners
                                    .match_state
                                    .input
                                    .set_cursor_position(x as f32, y as f32);
                            }
                        }
                        entry::handle_launcher_options_mouse(host, None);
                        {
                            let owners = host.owners();
                            self.route.push(json!({"dialog": 0xd5, "frame": frame,
                                "action": "pointer rests", "point": [
                                    owners.match_state.input.cursor_x(),
                                    owners.match_state.input.cursor_y()]}));
                        }
                        self.phase = Phase::Settling(SETTLE_FRAMES);
                    }
                }
            }
            (Phase::Campaign, PresentedShell::Campaign) => {
                if Self::slide_settled(&host.owners().frontend, ShellSlideKind::Campaign) {
                    if let MoviesTarget::CampaignStart { side, target } = self.target
                        && let Some(scenario) = target.explicit_scenario()
                    {
                        let side = match side {
                            crate::ui::campaign_shell::CampaignSide::Allied => 0,
                            crate::ui::campaign_shell::CampaignSide::Soviet
                            | crate::ui::campaign_shell::CampaignSide::BootCamp => 1,
                        };
                        let request = crate::app::frontend::spawn_ini::SpawnRequest::parse(
                            &format!(
                                "[Settings]\nIsSinglePlayer=Yes\nScenario={scenario}\nSide={side}\nDifficultyModeHuman=1\nDifficultyModeComputer=1\nGameSpeed=2\nSeed=1\n"
                            ),
                        )?;
                        entry::start_spawn_session(host, request)?;
                        self.route.push(json!({"frame": frame,
                            "action": "explicit campaign spawn", "scenario": scenario,
                            "difficulty": 1, "seed": 1}));
                        self.phase = Phase::CampaignStarting;
                        return Ok(());
                    }
                    if let MoviesTarget::CatalogFirstLive(index) = self.target {
                        {
                            let owners = host.owners();
                            let row = owners
                                .process_assets
                                .client_campaigns()
                                .and_then(|rows| rows.get(index))
                                .context("campaign catalog has no such row")?;
                            ensure!(row.enabled, "campaign catalog row {index} is disabled");
                            log::info!(
                                "Campaign capture selecting row {index}: {} ({})",
                                row.id,
                                row.scenario
                            );
                            self.route.push(json!({"dialog": 0x94, "frame": frame, "action": "select mission row and press Start",
                                "row": index, "id": row.id, "title": row.description, "scenario": row.scenario}));
                        }
                        Self::press_catalog_row(host, index)?;
                        {
                            let owners = host.owners_mut();
                            Self::restore_neutral_pointer(
                                &owners.renderer.gpu,
                                owners.match_state.input,
                            );
                        }
                        self.phase = Phase::CampaignStarting;
                        return Ok(());
                    }
                    let layout = {
                        let owners = host.owners();
                        crate::app::frontend::shell_layout::campaign_layout(
                            &owners.renderer.gpu,
                            owners.shell_layout.wide(),
                        )
                    };
                    if let MoviesTarget::CampaignStart { side, .. } = self.target {
                        let rect = layout.emblem(side);
                        let point = (rect.x + rect.w / 2, rect.y + rect.h / 2);
                        host.owners_mut()
                            .match_state
                            .input
                            .set_cursor_position(point.0 as f32, point.1 as f32);
                        Self::campaign_mouse_move(host);
                        Self::campaign_mouse_down(host);
                        {
                            let owners = host.owners();
                            let campaign = owners
                                .frontend
                                .campaign_shell
                                .state()
                                .context("campaign page missing after press")?;
                            let pressed = crate::ui::shell::menu_page::pressed_id(
                                owners.dialogs,
                                crate::ui::campaign_shell::CAMPAIGN_DIALOG,
                            );
                            ensure!(
                                pressed == Some(side.emblem()),
                                "emblem press was not admitted"
                            );
                            self.route.push(json!({"dialog": 0x94, "frame": frame,
                                "action": "emblem press", "emblem": side.emblem(),
                                "campaign": side.campaign_name(), "point": [point.0, point.1],
                                "difficulty": campaign.difficulty()}));
                        }
                        self.phase = Phase::CampaignPressed;
                        return Ok(());
                    }
                    if self.target == MoviesTarget::CampaignBack {
                        let rect = layout
                            .page
                            .button_rect(crate::ui::campaign_shell::BACK_BUTTON)
                            .context("campaign Back geometry missing")?;
                        let point = (rect.x + rect.w / 2, rect.y + rect.h / 2);
                        host.owners_mut()
                            .match_state
                            .input
                            .set_cursor_position(point.0 as f32, point.1 as f32);
                        Self::campaign_mouse_move(host);
                        Self::campaign_mouse_down(host);
                        entry::handle_campaign_mouse_up(host);
                        ensure!(
                            host.owners().frontend.shell_exit.is_some(),
                            "campaign Back did not start teardown"
                        );
                        self.route
                            .push(json!({"dialog": 0x94, "frame": frame, "action": "Back",
                            "point": [point.0, point.1]}));
                        {
                            let owners = host.owners_mut();
                            Self::restore_neutral_pointer(
                                &owners.renderer.gpu,
                                owners.match_state.input,
                            );
                        }
                        self.phase = Phase::CampaignReturning;
                        return Ok(());
                    }
                    if let MoviesTarget::Campaign0x94 {
                        press: Some(point),
                        hold_over,
                        ..
                    } = self.target
                    {
                        // The press on the 800x600 slider, on this window's.
                        let point = {
                            let at = crate::ui::campaign_shell::compute_layout(800, 600).slider;
                            let (slider, grow) = (layout.slider, layout.scale.factor());
                            let on = |from: i32, at: i32, to: i32| {
                                to + ((from - at) as f32 * grow).round() as i32
                            };
                            (
                                on(point.0, at.x, slider.x),
                                on(point.1, at.y, slider.y),
                            )
                        };
                        host.owners_mut()
                            .match_state
                            .input
                            .set_cursor_position(point.0 as f32, point.1 as f32);
                        if let Some(over) = hold_over {
                            // The pointer reaches the slider, presses, and keeps
                            // the button down on its way to `over`.
                            Self::campaign_mouse_move(host);
                            Self::campaign_mouse_down(host);
                            host.owners_mut()
                                .match_state
                                .input
                                .set_cursor_position(over.0 as f32, over.1 as f32);
                            Self::campaign_mouse_move(host);
                            self.route.push(json!({"dialog": 0x94, "frame": frame,
                                "action": "hold slider", "point": [point.0, point.1],
                                "over": [over.0, over.1]}));
                            self.phase = Phase::Settling(SETTLE_FRAMES);
                            return Ok(());
                        }
                        // The native helper clicks, then recenters the pointer.
                        Self::campaign_mouse_down(host);
                        entry::handle_campaign_mouse_up(host);
                        self.route.push(json!({"dialog": 0x94, "frame": frame,
                            "action": "press slider", "point": [point.0, point.1]}));
                    }
                    {
                        let owners = host.owners_mut();
                        Self::restore_neutral_pointer(
                            &owners.renderer.gpu,
                            owners.match_state.input,
                        );
                    }
                    Self::campaign_mouse_move(host);
                    self.route.push(
                        json!({"dialog": 0x94, "frame": frame, "action": "pointer at neutral"}),
                    );
                    self.phase = Phase::Settling(SETTLE_FRAMES);
                }
            }
            (Phase::CampaignPressed, PresentedShell::Campaign) => {
                let MoviesTarget::CampaignStart { side, .. } = self.target else {
                    bail!("emblem press without a campaign start target");
                };
                let pressed = crate::ui::shell::menu_page::pressed_id(
                    host.owners().dialogs,
                    crate::ui::campaign_shell::CAMPAIGN_DIALOG,
                );
                ensure!(
                    pressed == Some(side.emblem()),
                    "campaign emblem press changed before release"
                );
                entry::handle_campaign_mouse_up(host);
                {
                    let owners = host.owners_mut();
                    ensure!(
                        owners.frontend.shell_exit.is_some(),
                        "emblem release did not start teardown"
                    );
                    self.route.push(
                        json!({"dialog": 0x94, "frame": frame, "action": "emblem release",
                        "emblem": side.emblem(), "campaign": side.campaign_name(),
                        "difficulty": owners.settings.difficulty()}),
                    );
                    Self::restore_neutral_pointer(&owners.renderer.gpu, owners.match_state.input);
                }
                self.phase = Phase::CampaignStarting;
            }
            (Phase::CampaignReturning, PresentedShell::SinglePlayer) => {
                if Self::slide_settled(&host.owners().frontend, ShellSlideKind::SinglePlayer) {
                    self.route
                        .push(json!({"dialog": 0x100, "frame": frame, "action": "Back returned"}));
                    self.phase = Phase::Settling(SETTLE_FRAMES);
                }
            }
            (Phase::OptionsSubpage, PresentedShell::Options) => {
                use crate::ui::main_menu_dialogs::options::{LauncherButton, LauncherParentResult};
                let showing = {
                    let owners = host.owners();
                    owners
                        .frontend
                        .main_menu
                        .options_dialog()
                        .map(|dialog| dialog.category())
                        .filter(|_| {
                            owners.frontend.shell_exit.is_none()
                                && Self::slide_settled(&owners.frontend, ShellSlideKind::Options)
                        })
                };
                if let Some(showing) = showing {
                    let (result, action, next) =
                        if matches!(self.target, MoviesTarget::PlayProfiles { .. }) {
                            (
                                LauncherParentResult::Profiles,
                                "Profiles through ordinary pointer handler",
                                Phase::PlayProfiles,
                            )
                        } else if matches!(self.target, MoviesTarget::Keyboard0xA3 { .. }) {
                            (
                                LauncherParentResult::Keyboard,
                                "Keyboard through ordinary pointer handler",
                                Phase::Keyboard,
                            )
                        } else {
                            (
                                LauncherParentResult::Mods,
                                "Mods through ordinary pointer handler",
                                Phase::Mods,
                            )
                        };
                    {
                        let owners = host.owners_mut();
                        let (plan, has_mods) = if let Some(dialog) =
                            owners.frontend.main_menu.options_dialog_mut()
                        {
                            if result == LauncherParentResult::Mods && !dialog.has_installed_mods()
                            {
                                dialog.set_has_installed_mods(true);
                            }
                            (dialog.menu_plan(), dialog.has_installed_mods())
                        } else {
                            (crate::util::play_profiles::MenuPlan::full(), true)
                        };
                        let layout = crate::app::frontend::shell_layout::launcher_options_layout(
                            owners.platform,
                            owners.renderer,
                            owners.frontend.chrome.screen(),
                            owners.settings,
                            showing,
                            plan,
                            has_mods,
                        );
                        let rect = layout
                            .button_rect(LauncherButton::Exit(result))
                            .context("D5 page button")?;
                        owners.match_state.input.set_cursor_position(
                            (rect.x + rect.w / 2) as f32,
                            (rect.y + rect.h / 2) as f32,
                        );
                    }
                    entry::handle_launcher_options_mouse(host, None);
                    entry::handle_launcher_options_mouse(host, Some(true));
                    entry::handle_launcher_options_mouse(host, Some(false));
                    ensure!(
                        host.owners().frontend.shell_exit.is_some(),
                        "the page's button did not start the 0xD5 teardown slide"
                    );
                    self.route.push(json!({"dialog": 0xd5, "frame": frame,
                        "action": action}));
                    self.phase = next;
                }
            }
            (Phase::Keyboard, _) => {
                use crate::ui::shell::keyboard::KeyboardControl;
                let settled = {
                    let owners = host.owners();
                    owners.frontend.main_menu.keyboard_dialog().is_some()
                        && Self::slide_settled(&owners.frontend, ShellSlideKind::Keyboard)
                };
                if settled {
                    if self.target == (MoviesTarget::Keyboard0xA3 { list: true }) {
                        {
                            let owners = host.owners_mut();
                            let rules = crate::app::shell_rules::active_rules(
                                crate::app::shell_rules::RulesSource::of(
                                    owners.frontend.chrome.shell_route(),
                                    owners.frontend.chrome.screen(),
                                ),
                                owners.shell_rules,
                                owners.match_state.sim_runtime.rules(),
                            );
                            let rect = crate::app::input::keyboard::layout(
                                owners.platform,
                                owners.renderer,
                                owners.frontend.chrome.screen(),
                                owners.shell_layout,
                                owners.frontend.main_menu.keyboard_dialog(),
                                owners.match_state.sim_runtime,
                                owners.match_state.input,
                                owners.match_state.match_presentation,
                                owners.match_state.menus,
                                rules,
                                owners.settings,
                            )
                            .and_then(|layout| layout.rect(KeyboardControl::Category.id()))
                            .context("A3 category")?;
                            owners.match_state.input.set_cursor_position(
                                (rect.x + rect.w / 2) as f32,
                                (rect.y + rect.h / 2) as f32,
                            );
                        }
                        let left = winit::event::MouseButton::Left;
                        entry::keyboard_mouse(host, left, true);
                        entry::keyboard_mouse(host, left, false);
                        ensure!(
                            host.owners()
                                .frontend
                                .main_menu
                                .keyboard_dialog()
                                .is_some_and(|dialog| dialog.category_open()),
                            "the category list did not open"
                        );
                    }
                    {
                        let owners = host.owners_mut();
                        Self::restore_neutral_pointer(
                            &owners.renderer.gpu,
                            owners.match_state.input,
                        );
                    }
                    entry::keyboard_cursor_moved(host);
                    self.phase = Phase::Settling(SETTLE_FRAMES);
                }
            }
            (Phase::PlayProfiles, PresentedShell::Other)
                if host.owners().frontend.chrome.shell_route() == ShellRoute::PlayProfiles
                    && Self::slide_settled(
                        &host.owners().frontend,
                        ShellSlideKind::PlayProfiles,
                    ) =>
            {
                use crate::ui::play_profiles_shell::{DIALOG, PICKER};
                let layout = {
                    let owners = host.owners();
                    crate::app::frontend::shell_layout::play_profiles_layout(
                        &owners.renderer.gpu,
                        owners.shell_layout.wide(),
                    )
                };
                let x = layout.picker.x + layout.picker.w / 2;
                let y = layout.picker.y + layout.picker.h / 2;
                host.owners_mut()
                    .match_state
                    .input
                    .set_cursor_position(x as f32, y as f32);
                if let MoviesTarget::PlayProfiles { picker: true } = self.target {
                    let dialogs = host.owners_mut().dialogs;
                    dialogs.on_pointer_down(x, y);
                    dialogs.on_pointer_up(x, y);
                    dialogs.drain_events();
                    ensure!(
                        dialogs.gui().popup().and_then(|id| dialogs.gui().id_of(id))
                            == Some(PICKER.into()),
                        "profile selector did not open"
                    );
                }
                self.route
                    .push(json!({"dialog": DIALOG.0, "frame": frame, "action": "profile editor"}));
                self.phase = Phase::Settling(SETTLE_FRAMES);
            }
            (Phase::Mods, PresentedShell::Mods)
                if matches!(self.target, MoviesTarget::GetMods(_)) =>
            {
                if Self::slide_settled(&host.owners().frontend, ShellSlideKind::Mods) {
                    get_mods::open(host, crate::ui::mods_shell::GET)?;
                    self.route
                        .push(json!({"dialog": crate::ui::mods_shell::DIALOG.0,
                        "frame": frame, "action": "Get Mods through ordinary pointer handler"}));
                    self.phase = Phase::GetMods;
                }
            }
            (Phase::Mods, PresentedShell::Mods)
                if matches!(self.target, MoviesTarget::Mods { press } if press.mixes()) =>
            {
                if Self::slide_settled(&host.owners().frontend, ShellSlideKind::Mods) {
                    get_mods::open(host, crate::ui::mods_shell::MIX)?;
                    self.route
                        .push(json!({"dialog": crate::ui::mods_shell::DIALOG.0,
                        "frame": frame, "action": "Mix Mods through ordinary pointer handler"}));
                    self.phase = Phase::MixMods;
                }
            }
            (Phase::MixMods, _) => {
                if Self::slide_settled(&host.owners().frontend, ShellSlideKind::MixMods) {
                    get_mods::mix_two(host)?;
                    self.route
                        .push(json!({"dialog": crate::ui::mix_mods_shell::DIALOG.0,
                        "frame": frame, "action": "Add to Mix for two mods"}));
                    let press = match self.target {
                        MoviesTarget::Mods { press } => press,
                        _ => ModsPress::Mix,
                    };
                    if press != ModsPress::Mix {
                        get_mods::name_mix(host, press == ModsPress::MixMade)?;
                        self.route
                            .push(json!({"dialog": crate::ui::mix_mods_shell::DIALOG.0,
                            "frame": frame, "action": "Create Mix"}));
                    }
                    if press == ModsPress::MixMade {
                        self.phase = Phase::MixMade;
                        return Ok(());
                    }
                    let owners = host.owners_mut();
                    Self::restore_neutral_pointer(&owners.renderer.gpu, owners.match_state.input);
                    self.phase = Phase::Settling(SETTLE_FRAMES);
                }
            }
            (Phase::MixMade, _) => {
                if Self::slide_settled(&host.owners().frontend, ShellSlideKind::Mods) {
                    let owners = host.owners_mut();
                    Self::restore_neutral_pointer(&owners.renderer.gpu, owners.match_state.input);
                    self.phase = Phase::Settling(SETTLE_FRAMES);
                }
            }
            (Phase::GetMods, _) => {
                if let MoviesTarget::GetMods(target) = self.target
                    && Self::slide_settled(&host.owners().frontend, ShellSlideKind::GetMods)
                {
                    target.list(host)?;
                    self.route
                        .push(json!({"dialog": crate::ui::get_mods_shell::DIALOG.0,
                        "frame": frame, "action": "list the library"}));
                    {
                        let owners = host.owners_mut();
                        Self::restore_neutral_pointer(
                            &owners.renderer.gpu,
                            owners.match_state.input,
                        );
                    }
                    if target == GetModsTarget::List {
                        entry::handle_mods_mouse(host, None);
                    }
                    self.phase = Phase::GetModsShown;
                }
            }
            (Phase::GetModsShown, _) => {
                if let MoviesTarget::GetMods(target) = self.target
                    && target.reached(&host.owners().frontend)
                {
                    self.phase = Phase::Settling(SETTLE_FRAMES);
                }
            }
            (Phase::Mods, PresentedShell::Mods) => {
                if Self::slide_settled(&host.owners().frontend, ShellSlideKind::Mods) {
                    if let MoviesTarget::Mods {
                        press,
                    } = self.target
                        && press != ModsPress::Nothing
                    {
                        Self::press_mod_row_and(host, press)?;
                        self.route
                            .push(json!({"dialog": crate::ui::mods_shell::DIALOG.0,
                            "frame": frame, "action": "press a row, then the page's button"}));
                        let owners = host.owners_mut();
                        Self::restore_neutral_pointer(
                            &owners.renderer.gpu,
                            owners.match_state.input,
                        );
                    } else {
                        // Hover over the list writes its status help.
                        {
                            let owners = host.owners_mut();
                            Self::restore_neutral_pointer(
                                &owners.renderer.gpu,
                                owners.match_state.input,
                            );
                        }
                        entry::handle_mods_mouse(host, None);
                    }
                    self.phase = Phase::Settling(SETTLE_FRAMES);
                }
            }
            (Phase::List, PresentedShell::MovieList) => {
                if Self::slide_settled(&host.owners().frontend, ShellSlideKind::MovieList) {
                    // The list's pointer handler, its step applied at the call
                    // as the routing applies it.
                    let list_mouse: fn(&mut dyn ShellCaptureHost, Option<bool>) =
                        entry::handle_movie_list_mouse;
                    // The points are the 800x600 list's; a larger window's
                    // list grows them with it.
                    let list = {
                        let owners = host.owners();
                        crate::app::frontend::shell_layout::movie_list_layout(
                            &owners.renderer.gpu,
                            owners.settings.wide_main_menu(),
                        )
                        .list
                    };
                    let base =
                        crate::ui::movies_credits_shell::compute_movie_list_layout(800, 600).list;
                    let on_list = |(x, y): (f32, f32)| {
                        let grow = list.w as f32 / base.w as f32;
                        (
                            list.x as f32 + (x - base.x as f32) * grow,
                            list.y as f32 + (y - base.y as f32) * grow,
                        )
                    };
                    if let MoviesTarget::FullList { down_presses } = self.target {
                        let point = on_list(LIST_DOWN_ARROW_POINT);
                        host.owners_mut()
                            .match_state
                            .input
                            .set_cursor_position(point.0, point.1);
                        for _ in 0..down_presses {
                            list_mouse(host, Some(true));
                            list_mouse(host, Some(false));
                        }
                        self.route.push(json!({"dialog": 0x129, "frame": frame,
                            "action": "press down arrow", "count": down_presses,
                            "point": [point.0, point.1]}));
                    }
                    if self.target == MoviesTarget::List0x129Selected {
                        let point = on_list(LIST_ROW0_POINT);
                        host.owners_mut()
                            .match_state
                            .input
                            .set_cursor_position(point.0, point.1);
                        list_mouse(host, Some(true));
                        list_mouse(host, Some(false));
                        self.route.push(json!({"dialog": 0x129, "frame": frame,
                            "action": "press row", "point": [point.0, point.1]}));
                    }
                    // The native helper recenters the pointer after each click;
                    // hover over the list writes its status help.
                    {
                        let owners = host.owners_mut();
                        Self::restore_neutral_pointer(
                            &owners.renderer.gpu,
                            owners.match_state.input,
                        );
                    }
                    list_mouse(host, None);
                    self.route.push(
                        json!({"dialog": 0x129, "frame": frame, "action": "pointer at neutral"}),
                    );
                    if matches!(
                        self.target,
                        MoviesTarget::SlideOut { .. } | MoviesTarget::ListBackFirstFrame
                    ) {
                        // Back (0x686) through the production teardown.
                        entry::leave_shell_dialog(
                            host,
                            crate::app::frontend::shell_transition::ShellSlideKind::MovieList,
                            LeaveShellThen::OpenMoviesCreditsPage,
                        );
                        ensure!(
                            host.owners().frontend.shell_exit.is_some(),
                            "movie list Back did not start its teardown slide"
                        );
                        self.route
                            .push(json!({"dialog": 0x129, "frame": frame, "action": "Back"}));
                        self.phase = Phase::SlideOut;
                        return Ok(());
                    }
                    self.phase = Phase::Settling(SETTLE_FRAMES);
                }
            }
            (Phase::SlideOut, PresentedShell::MainMenu | PresentedShell::MovieList) => {
                if self.target == MoviesTarget::ListBackFirstFrame {
                    // Every slide-out frame presents; `ready` takes the first
                    // frame after the teardown commits.
                    return Ok(());
                }
                let MoviesTarget::SlideOut { kind, tick: target } = self.target else {
                    bail!("slide-out phase without a slide-out target");
                };
                let tick = host
                    .owners()
                    .frontend
                    .shell_exit
                    .wave(kind)
                    .context("teardown slide ended before capture")?
                    .tick();
                ensure!(tick <= target, "teardown slide passed tick {target}");
                if tick == target {
                    entry::hold_shell_exit_for_capture(host);
                    self.route
                        .push(json!({"dialog": kind.dialog_id().0, "frame": frame,
                        "action": "hold teardown slide", "tick": tick}));
                    self.phase = Phase::Settling(SETTLE_FRAMES);
                }
            }
            (Phase::Wol, PresentedShell::Other | PresentedShell::WolWelcome) => {
                let MoviesTarget::WolWelcome {
                    entry_tick,
                    hover,
                    press,
                    ..
                } = self.target
                else {
                    bail!("WOL phase without a WOL target");
                };
                if let Some(target) = entry_tick {
                    let owners = host.owners_mut();
                    let tick = owners
                        .frontend
                        .chrome
                        .first_paint_slide()
                        .filter(|_| {
                            owners.frontend.chrome.slide_active_shell()
                                == Some(ShellSlideKind::WolWelcome)
                        })
                        .map(|wave| wave.tick());
                    if let Some(tick) = tick {
                        ensure!(tick <= target, "entry slide passed tick {target}");
                        if tick == target {
                            if let Some(wave) = owners.frontend.chrome.first_paint_slide_mut() {
                                wave.hold_for_capture();
                            }
                            self.route.push(json!({"dialog": 0x10e, "frame": frame,
                                "action": "hold entry slide", "tick": tick}));
                            self.phase = Phase::Settling(SETTLE_FRAMES);
                        }
                    }
                } else if rendered == PresentedShell::WolWelcome
                    && Self::slide_settled(&host.owners().frontend, ShellSlideKind::WolWelcome)
                {
                    let point = match press {
                        WolPress::None => None,
                        WolPress::MyInformation => Some(WOL_MY_INFORMATION_POINT),
                        WolPress::MainMenu => Some(WOL_MAIN_MENU_POINT),
                    };
                    if let Some((x, y)) = point {
                        host.owners_mut()
                            .match_state
                            .input
                            .set_cursor_position(x as f32, y as f32);
                        entry::handle_wol_mouse_down(host);
                        entry::handle_wol_mouse_up(host);
                        // The native helper clicks, then recenters the pointer.
                        {
                            let owners = host.owners_mut();
                            Self::restore_neutral_pointer(
                                &owners.renderer.gpu,
                                owners.match_state.input,
                            );
                        }
                        ensure!(
                            host.owners().frontend.shell_exit.is_some(),
                            "the 0x10E button did not start its teardown slide"
                        );
                        self.route.push(json!({"dialog": 0x10e, "frame": frame,
                            "action": format!("press {press:?}"), "point": [x, y]}));
                        self.phase = Phase::WolLeaving;
                        return Ok(());
                    }
                    {
                        let owners = host.owners_mut();
                        Self::restore_neutral_pointer(
                            &owners.renderer.gpu,
                            owners.match_state.input,
                        );
                        if let Some((x, y)) = hover {
                            owners
                                .match_state
                                .input
                                .set_cursor_position(x as f32, y as f32);
                        }
                    }
                    entry::handle_wol_mouse_move(host);
                    {
                        let owners = host.owners();
                        self.route.push(json!({"dialog": 0x10e, "frame": frame,
                            "action": "pointer rests", "point": [
                                owners.match_state.input.cursor_x(),
                                owners.match_state.input.cursor_y()]}));
                    }
                    self.phase = Phase::Settling(SETTLE_FRAMES);
                }
            }
            (
                Phase::WolLeaving,
                PresentedShell::Other | PresentedShell::WolWelcome | PresentedShell::MainMenu,
            ) => {
                let MoviesTarget::WolWelcome { press, .. } = self.target else {
                    bail!("WOL phase without a WOL target");
                };
                if host.owners().frontend.shell_exit.is_some() {
                    return Ok(());
                }
                match press {
                    WolPress::MyInformation => {
                        {
                            let owners = host.owners_mut();
                            ensure!(
                                wol_api_missing_shown(owners.frontend.wol.as_ref(), owners.strings),
                                "the WOL action did not show TXT_APIMISSING"
                            );
                            Self::restore_neutral_pointer(
                                &owners.renderer.gpu,
                                owners.match_state.input,
                            );
                        }
                        entry::handle_wol_mouse_move(host);
                        self.route.push(
                            json!({"dialog": 0xd0, "frame": frame, "action": "TXT_APIMISSING"}),
                        );
                        self.phase = Phase::Settling(SETTLE_FRAMES);
                    }
                    WolPress::MainMenu => {
                        self.route.push(
                            json!({"dialog": 0x10e, "frame": frame, "action": "teardown ended"}),
                        );
                        self.phase = Phase::NetworkReturning;
                    }
                    WolPress::None => bail!("WOL leave phase without a press"),
                }
            }
            (Phase::NetworkLeaving, PresentedShell::MainMenu | PresentedShell::Other) => {
                if host.owners().frontend.shell_exit.is_none() {
                    self.route
                        .push(json!({"dialog": 0xe2, "frame": frame, "action": "teardown ended"}));
                    self.phase = Phase::NetworkReturning;
                }
            }
            (Phase::NetworkReturning, PresentedShell::MainMenu | PresentedShell::Other) => {
                let owners = host.owners();
                if owners.frontend.chrome.slide_active_shell() == Some(ShellSlideKind::MainMenu)
                    && owners.frontend.chrome.first_paint_slide().is_some()
                {
                    self.route.push(
                        json!({"dialog": 0xe2, "frame": frame, "action": "new 0xE2 entry slide"}),
                    );
                    self.phase = Phase::NetworkReturned;
                }
            }
            (Phase::NetworkReturned, PresentedShell::MainMenu) => {
                let owners = host.owners();
                let rules = crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        owners.frontend.chrome.shell_route(),
                        owners.frontend.chrome.screen(),
                    ),
                    owners.shell_rules,
                    owners.match_state.sim_runtime.rules(),
                );
                if steady_main_menu_capture_ready(MainMenuCaptureSnapshot::from_state(
                    owners.platform,
                    owners.renderer,
                    owners.shell_art,
                    &owners.frontend,
                    &owners.match_state,
                    rules,
                    owners.settings,
                ))? {
                    self.route
                        .push(json!({"dialog": 0xe2, "frame": frame, "action": "settled"}));
                    self.phase = Phase::Settling(SETTLE_FRAMES);
                }
            }
            (Phase::Credits, PresentedShell::CreditsRoll) => {
                let MoviesTarget::Credits { frame: target } = self.target else {
                    bail!("credits phase without a credits target");
                };
                // The held frame is drawn even if the capture window is inactive.
                let held = host
                    .owners_mut()
                    .movies
                    .hold_credits_for_capture(target)
                    .context("credits roll ended before capture")?;
                ensure!(
                    held == target,
                    "credits roll could not reach frame {target}"
                );
                self.route.push(
                    json!({"presentation": "Show_Credits", "frame": frame, "roll_frame": target}),
                );
                self.phase = Phase::Settling(SETTLE_FRAMES);
            }
            (Phase::Movie, PresentedShell::FullscreenMovie) => {
                let MoviesTarget::SneakPeek { frame: target } = self.target else {
                    bail!("movie phase without a movie target");
                };
                ensure!(
                    host.owners().movie_player.is_playing(),
                    "Play_Movie ended before capture"
                );
                entry::hold_fullscreen_movie_at_frame(host, target)?;
                ensure!(
                    host.owners().movie_player.displayed_frame() == Some(target),
                    "Play_Movie could not reach frame {target}"
                );
                self.route.push(
                    json!({"presentation": "Play_Movie", "frame": frame, "movie_frame": target}),
                );
                self.phase = Phase::Settling(SETTLE_FRAMES);
            }
            (Phase::Exit, PresentedShell::MainMenu) => {
                let owners = host.owners();
                if owners.frontend.main_menu.shell_message_box().is_some()
                    && owners.frontend.shell_exit.is_none()
                {
                    self.route
                        .push(json!({"state": 6, "frame": frame, "action": "confirmation shown"}));
                    self.phase = Phase::Settling(SETTLE_FRAMES);
                }
            }
            (Phase::Settling(remaining), _) if remaining > 0 => {
                self.phase = Phase::Settling(remaining - 1);
            }
            _ => {}
        }
        Ok(())
    }

    fn campaign_abort_after_present(
        &mut self,
        host: &mut dyn ShellCaptureHost,
        frame: u32,
    ) -> Result<()> {
        if self.phase == Phase::CampaignAbortMenu {
            if self
                .abort_input
                .as_mut()
                .context("abort input owner")?
                .after_present(host, &mut self.route, frame)?
            {
                self.phase = Phase::CampaignLeaving;
            }
            return Ok(());
        }
        match self.phase {
            Phase::CampaignLeaving => {
                {
                    let owners = host.owners();
                    if owners.match_state.scenario_exit.is_some() && !self.observed_exit_cascade {
                        ensure!(
                            owners.match_state.scenario_outcome.is_none(),
                            "EXIT entered a House outcome route"
                        );
                        let sim = &owners
                            .match_state
                            .sim_runtime
                            .runtime()
                            .context("EXIT lost its installed runtime")?
                            .simulation;
                        ensure!(
                            sim.quit_requested()
                                && !sim
                                    .pending_command_snapshot()
                                    .iter()
                                    .any(|command| matches!(
                                        command.payload,
                                        crate::sim::command::Command::ExitMatch
                                    )),
                            "exit cascade began before the queued EXIT was consumed"
                        );
                        self.route.push(
                            json!({"frame": frame, "action": "EXIT consumed", "tick": sim.session().tick(),
                            "scenario_exit_present": true, "scenario_outcome_present": false,
                            "quit_requested": sim.quit_requested()}),
                        );
                        self.observed_exit_cascade = true;
                    }
                }
                if *host.owners().frontend.chrome.screen() == GameScreen::MainMenu {
                    ensure!(
                        self.observed_exit_cascade,
                        "campaign returned without observing the queued EXIT cascade"
                    );
                    {
                        let owners = host.owners_mut();
                        Self::restore_neutral_pointer(
                            &owners.renderer.gpu,
                            owners.match_state.input,
                        );
                    }
                    let owners = host.owners();
                    if steady_main_menu_capture_ready(MainMenuCaptureSnapshot::from_state(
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
                    ))? {
                        let cleanup = campaign_abort_cleanup_receipt(
                            &owners.frontend,
                            &owners.loading,
                            owners.movie_player,
                            &owners.match_state,
                            owners.process_assets,
                        )?;
                        self.route.push(json!({"frame": frame, "action": "abort returned", "dialog": 0xe2,
                            "tick": cleanup["retained_tick"], "campaign_mission_counter": cleanup["campaign_mission_counter"]}));
                        self.phase = Phase::Settling(SETTLE_FRAMES);
                    }
                }
            }
            _ => bail!("campaign abort route entered an unrelated capture phase"),
        }
        Ok(())
    }

    pub(super) fn ready(
        &self,
        platform: &PlatformState,
        renderer: &RendererState,
        shell_art: &ShellArt,
        frontend: &ShellFrontendView<'_>,
        loading: &ShellLoadingView<'_>,
        movie_player: ShellMoviePlayerView,
        movies: &MoviesPage,
        shell_layout: &crate::app::frontend::shell_layout::ShellLayout,
        match_state: &ShellMatchView<'_>,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        process_assets: &ProcessAssets,
        strings: &Strings,
        persistence: &PersistenceState,
        settings: &RetailOptionsProfile,
        saved_games: &SavedGamesPage,
    ) -> Result<bool> {
        if matches!(
            self.target,
            MoviesTarget::LoadSavedGame0xB7 {
                check_sidebar: true,
                ..
            }
        ) {
            return Ok(self.phase == Phase::SavedGameButtonsChecked);
        }
        if let Some(lan) = self.lan.as_ref() {
            return lan.ready(frontend, loading, match_state);
        }
        if let Some(wol) = self.wol.as_ref() {
            return wol.ready(frontend, loading, match_state);
        }
        if matches!(
            self.target,
            MoviesTarget::CampaignStart {
                target: CampaignStartTarget::AbortReturn,
                ..
            }
        ) {
            if self.phase != Phase::Settling(0) {
                return Ok(false);
            }
            ensure!(
                self.observed_campaign_runtime.is_some() && self.observed_exit_cascade,
                "campaign abort return omitted its installed-game/EXIT observations"
            );
            campaign_abort_cleanup_receipt(
                frontend,
                loading,
                movie_player,
                match_state,
                process_assets,
            )?;
            return steady_main_menu_capture_ready(MainMenuCaptureSnapshot::from_state(
                platform,
                renderer,
                shell_art,
                frontend,
                match_state,
                rules,
                settings,
            ));
        }
        if let Some(restart) = self.restart.as_ref() {
            return restart.ready(platform, renderer, frontend, match_state, rules, settings);
        }
        if let Some(target) = self.target.campaign_start() {
            if target == CampaignStartTarget::InitialSaved
                && self.phase == Phase::CampaignInitialSaved
            {
                initial_save_receipt(
                    match_state,
                    strings,
                    &persistence.repository,
                    &self.restart_save_directory,
                )?;
                return Ok(true);
            }
            if self.phase != Phase::CampaignStarting {
                return Ok(false);
            }
            if let MoviesTarget::CatalogFirstLive(row) = self.target
                && let Some(startup) = loading.campaign_startup()
            {
                let expected = process_assets
                    .client_campaigns()
                    .and_then(|rows| rows.get(row))
                    .context("campaign catalog unavailable during loading")?;
                ensure!(
                    startup.campaign_index() == row
                        && startup.scenario().eq_ignore_ascii_case(&expected.scenario),
                    "loading admitted a different mission than the selected catalog row"
                );
            }
            if let MoviesTarget::CampaignStart { side, .. } = self.target
                && target.explicit_scenario().is_none()
                && let Some(startup) = loading.campaign_startup()
            {
                ensure!(
                    startup
                        .campaign()
                        .id()
                        .eq_ignore_ascii_case(side.campaign_name()),
                    "loading admitted a different campaign than the released emblem"
                );
            }
            return match target {
                CampaignStartTarget::LoadingFirst => {
                    let ready = *frontend.chrome.screen() == GameScreen::Loading
                        && loading.next_native_frame() == Some(CaptureLoadingFrame::First);
                    if ready {
                        ensure!(
                            loading.campaign_startup().is_some(),
                            "first loading frame has no campaign request"
                        );
                    }
                    Ok(ready)
                }
                CampaignStartTarget::FirstLive | CampaignStartTarget::ExplicitFirstLive(_) => {
                    if *frontend.chrome.screen() != GameScreen::InGame {
                        return Ok(false);
                    }
                    ensure!(
                        self.observed_campaign_startup.is_some(),
                        "first live frame was not preceded by ordinary campaign loading"
                    );
                    campaign_runtime_receipt(
                        platform,
                        renderer,
                        frontend.chrome.screen(),
                        match_state,
                        settings,
                    )?;
                    Ok(true)
                }
                CampaignStartTarget::InitialSaved => Ok(false),
                CampaignStartTarget::Opening(_) => {
                    if *frontend.chrome.screen() != GameScreen::InGame {
                        return Ok(false);
                    }
                    self.opening
                        .as_ref()
                        .context("opening capture missing")?
                        .ready(platform, renderer, frontend.chrome.screen(), match_state, settings)
                }
                CampaignStartTarget::AbortReturn => unreachable!("handled above"),
                // The restart driver takes over at the first live frame.
                CampaignStartTarget::Restart(_) => Ok(false),
            };
        }
        if self.target == MoviesTarget::ListBackFirstFrame {
            // Checked after acquisition: once the teardown has committed, this
            // very frame must be the recreated page's entry tick 0.
            if self.phase != Phase::SlideOut || frontend.shell_exit.is_some() {
                return Ok(false);
            }
            let entry_tick = frontend
                .chrome.first_paint_slide()
                .map(|wave| wave.tick());
            ensure!(
                frontend.chrome.shell_route() == ShellRoute::MoviesAndCredits && entry_tick == Some(0),
                "the frame after the 0x129 teardown is not the 0x101 entry tick 0 \
                 (route M&C {}, entry tick {entry_tick:?})",
                frontend.chrome.shell_route() == ShellRoute::MoviesAndCredits
            );
            return Ok(true);
        }
        if self.phase != Phase::Settling(0) {
            return Ok(false);
        }
        // Steady page frames wait for the heading's and the status line's
        // kind-1 reveals to finish.
        let heading_settled = match self.target {
            // The box covers the page's statics.
            MoviesTarget::Mods { press } if press.opens_box() => true,
            MoviesTarget::GetMods(target) if target != GetModsTarget::List => true,
            MoviesTarget::Page0x101
            | MoviesTarget::Mods { .. }
            | MoviesTarget::GetMods(_)
            | MoviesTarget::Keyboard0xA3 { .. }
            | MoviesTarget::PlayProfiles { .. }
            | MoviesTarget::List0x129
            | MoviesTarget::List0x129Selected
            | MoviesTarget::FullList { .. }
            | MoviesTarget::CampaignBack
            | MoviesTarget::Campaign0x94 {
                entry_tick: None, ..
            } => {
                frontend.chrome.page_title().is_terminal() && frontend.chrome.status_line().is_terminal()
            }
            MoviesTarget::Campaign0x94 {
                entry_tick: Some(_),
                ..
            }
            | MoviesTarget::LoadSavedGame0xB7 {
                entry_tick: Some(_),
                ..
            }
            | MoviesTarget::Options0xD5 {
                entry_tick: Some(_),
                ..
            } => true,
            MoviesTarget::LoadSavedGame0xB7 {
                entry_tick: None, ..
            }
            | MoviesTarget::Options0xD5 {
                entry_tick: None, ..
            } => {
                frontend.chrome.page_title().is_terminal() && frontend.chrome.status_line().is_terminal()
            }
            MoviesTarget::Credits { .. }
            | MoviesTarget::CampaignStart { .. }
            | MoviesTarget::CatalogFirstLive(_)
            | MoviesTarget::SneakPeek { .. }
            | MoviesTarget::ExitConfirm
            | MoviesTarget::SlideOut { .. }
            | MoviesTarget::ListBackFirstFrame
            | MoviesTarget::NetworkBounce
            | MoviesTarget::WolWelcome {
                entry_tick: Some(_),
                ..
            }
            | MoviesTarget::WolWelcome {
                press: WolPress::MyInformation | WolPress::MainMenu,
                ..
            } => true,
            MoviesTarget::Lan(_) => unreachable!("LAN driver handled above"),
            MoviesTarget::Wol(_) => unreachable!("WOL driver handled above"),
            MoviesTarget::WolWelcome { .. } => {
                frontend.chrome.page_title().is_terminal() && frontend.chrome.status_line().is_terminal()
            }
        };
        if !heading_settled {
            return Ok(false);
        }
        let expected = match self.target {
            MoviesTarget::Page0x101 => frontend.chrome.shell_route() == ShellRoute::MoviesAndCredits,
            MoviesTarget::Keyboard0xA3 { list } => (frontend.main_menu.keyboard_dialog())
                .is_some_and(|dialog| dialog.category_open() == list),
            MoviesTarget::PlayProfiles { .. } => {
                frontend.chrome.shell_route() == ShellRoute::PlayProfiles
            }
            MoviesTarget::Mods { press } => {
                let route = match press {
                    ModsPress::Mix | ModsPress::MixName => ShellRoute::MixMods,
                    _ => ShellRoute::Mods,
                };
                frontend.chrome.shell_route() == route
                    && frontend.mods.page().is_some()
                    && frontend.main_menu.shell_message_box().is_some() == press.opens_box()
            }
            MoviesTarget::GetMods(target) => {
                frontend.chrome.shell_route() == ShellRoute::GetMods && target.reached(frontend)
            }
            MoviesTarget::List0x129
            | MoviesTarget::List0x129Selected
            | MoviesTarget::FullList { .. } => {
                frontend.chrome.shell_route() == ShellRoute::MovieList && movies.list().is_some()
            }
            MoviesTarget::Credits { .. } => movies.credits_rolling(),
            MoviesTarget::SneakPeek { .. } => movie_player.is_playing(),
            MoviesTarget::ExitConfirm => frontend.main_menu.shell_message_box().is_some(),
            MoviesTarget::NetworkBounce
            | MoviesTarget::WolWelcome {
                press: WolPress::MainMenu,
                ..
            } => {
                frontend.shell_exit.is_none()
                    && crate::app::frontend::shell_transition::current_shell_slide_target(
                        shell_art,
                        &frontend.slide_context(),
                        movie_player.is_playing(),
                        movies,
                        shell_layout,
                        match_state.session,
                        match_state.session_mode(),
                    ) == Some(ShellSlideKind::MainMenu)
            }
            MoviesTarget::WolWelcome {
                press: WolPress::MyInformation,
                ..
            } => wol_api_missing_shown(frontend.wol, strings),
            MoviesTarget::WolWelcome { entry_tick, .. } => {
                frontend.chrome.shell_route() == ShellRoute::Wol
                    && entry_tick.is_none_or(|target| {
                        frontend
                            .chrome
                            .first_paint_slide()
                            .map(|wave| wave.tick())
                            == Some(target)
                    })
            }
            MoviesTarget::SlideOut { kind, tick } => {
                frontend
                    .shell_exit
                    .wave(kind)
                    .map(|wave| wave.tick())
                    == Some(tick)
            }
            MoviesTarget::Campaign0x94 { entry_tick, .. } => {
                frontend.chrome.shell_route() == ShellRoute::Campaign
                    && frontend.campaign_shell.state().is_some()
                    && entry_tick.is_none_or(|target| {
                        frontend
                            .chrome.first_paint_slide()
                            .map(|wave| wave.tick())
                            == Some(target)
                    })
            }
            MoviesTarget::LoadSavedGame0xB7 { entry_tick, .. } => {
                frontend.chrome.shell_route() == ShellRoute::LoadSavedGame
                    && saved_games.browser().is_some()
                    && entry_tick.is_none_or(|target| {
                        frontend
                            .chrome.first_paint_slide()
                            .map(|wave| wave.tick())
                            == Some(target)
                    })
            }
            MoviesTarget::Lan(_) => unreachable!("LAN driver handled above"),
            MoviesTarget::Wol(_) => unreachable!("WOL driver handled above"),
            MoviesTarget::Options0xD5 {
                entry_tick,
                category,
                ..
            } => {
                frontend
                    .main_menu.options_dialog()
                    .is_some_and(|dialog| dialog.category() == category)
                    && entry_tick.is_none_or(|target| {
                        frontend
                            .chrome.first_paint_slide()
                            .map(|wave| wave.tick())
                            == Some(target)
                    })
            }
            MoviesTarget::ListBackFirstFrame => unreachable!("handled above"),
            MoviesTarget::CampaignStart { .. } | MoviesTarget::CatalogFirstLive(_) => {
                unreachable!("handled above")
            }
            MoviesTarget::CampaignBack => {
                *frontend.chrome.screen() == GameScreen::MainMenu
                    && frontend.chrome.shell_route() == ShellRoute::SinglePlayer
                    && frontend.campaign_shell.state().is_none()
                    && !loading.is_loading()
                    && frontend.shell_exit.is_none()
                    && Self::slide_settled(frontend, ShellSlideKind::SinglePlayer)
            }
        };
        ensure!(expected, "movies capture route changed before readback");
        Ok(true)
    }

    pub(super) fn manifest(
        &self,
        request: &ShellCaptureRequest,
        format: wgpu::TextureFormat,
        pixels: &[u8],
        frame: u32,
        platform: &PlatformState,
        config: &crate::app::config::Config,
        renderer: &mut RendererState,
        shell_art: &ShellArt,
        frontend: &ShellFrontendView<'_>,
        loading: &ShellLoadingView<'_>,
        movie_player: ShellMoviePlayerView,
        dialogs: &crate::ui::shell::controller::DialogController,
        match_state: &ShellMatchView<'_>,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        process_assets: &ProcessAssets,
        strings: &Strings,
        sfx_player: &Option<SfxPlayer>,
        persistence: &PersistenceState,
        settings: &RetailOptionsProfile,
    ) -> Result<Value> {
        let mut manifest = json!({
            "schema_version": "vera20k.movies-shell-capture.v1",
            "checkpoint": request.checkpoint.as_str(),
            "parity_certification": "NONE", "presenter_domain": "final-swapchain-after-rgb565",
            "surface": {"width": request.width, "height": request.height, "format": format!("{format:?}"),
                "pixel_layout": "BGRA8", "row_order": "top-left", "row_stride": request.width * 4},
            "cursor": {"x": request.cursor_x, "y": request.cursor_y, "policy": "software-composited"},
            "route": self.route, "capture_frame": frame,
            "frame": {"path": FRAME_FILE_NAME, "byte_length": pixels.len(),
                "sha256": crate::util::sha256::sha256_hex(pixels)}
        });
        if self.target.captures_client_catalog(process_assets) {
            // A window-system arrow is outside the texture readback. The game
            // can also hide its pointer in a mission's opening sequence.
            let policy = if platform.pointer.os_cursor_visible() == Some(true) {
                "system-cursor-outside-readback"
            } else if match_state.software_cursor_active(
                platform,
                renderer,
                shell_art,
                frontend,
                rules,
                settings,
            ) && match_state.input.cursor_visibility().is_visible()
            {
                "software-composited"
            } else {
                "hidden"
            };
            let (x, y) = match_state.input.cursor_px();
            manifest["cursor"] = json!({"x": x, "y": y, "policy": policy});
        }
        if let MoviesTarget::WolWelcome {
            provider,
            press: WolPress::None,
            ..
        } = self.target
        {
            let visit = frontend.wol.context("captured WOL visit")?;
            ensure!(
                !visit.modern_ui(),
                "captured WOL welcome lost its native page"
            );
            let button_ids: Vec<_> = crate::ui::wol_shell::WOL_WELCOME_PAGE
                .buttons()
                .map(|button| button.id)
                .collect();
            manifest["wol_welcome"] = json!({
                "provider": format!("{provider:?}"),
                "button_ids": button_ids
            });
        }
        if let Some(target) = self.target.campaign_start() {
            let startup = loading
                .campaign_startup()
                .map(campaign_startup_receipt)
                .or_else(|| self.observed_campaign_startup.clone())
                .context("campaign startup receipt missing at readback")?;
            let map_source = match target {
                CampaignStartTarget::LoadingFirst => loading.map_source(),
                CampaignStartTarget::FirstLive
                | CampaignStartTarget::InitialSaved
                | CampaignStartTarget::ExplicitFirstLive(_)
                | CampaignStartTarget::AbortReturn
                | CampaignStartTarget::Opening(_)
                | CampaignStartTarget::Restart(_) => match_state.map_meta.source(),
            }
            .context("campaign selected map source missing at readback")?;
            // Readiness is queried before the first loading render prepares
            // the map. At readback the ordinary renderer has completed that
            // preparation, so every startup receipt requires its retail bytes.
            ensure!(
                matches!(
                    map_source,
                    crate::map::source::LoadedMapSource::Loose { .. }
                        | crate::map::source::LoadedMapSource::Mix { .. }
                ),
                "campaign capture must retain the selected retail map bytes"
            );
            manifest["schema_version"] = json!("vera20k.campaign-start-capture.v1");
            manifest["startup"] = startup;
            manifest["map_admission"] = json!("prepared");
            manifest["selected_map_source"] = serde_json::to_value(map_source)?;
            manifest["process_source_ini_hashes"] = process_source_ini_hashes(process_assets)?;
            manifest["checkpoint_phase"] = json!(match target {
                CampaignStartTarget::LoadingFirst => "loading-first-frame",
                CampaignStartTarget::FirstLive => "first-live-frame",
                CampaignStartTarget::InitialSaved => "initial-save",
                CampaignStartTarget::ExplicitFirstLive(_) => "explicit-first-live-frame",
                CampaignStartTarget::AbortReturn => "abort-return",
                CampaignStartTarget::Opening(target) => target.phase(),
                CampaignStartTarget::Restart(RestartTarget::AbortShown) => "abort-restart-shown",
                CampaignStartTarget::Restart(RestartTarget::AbortRestarted) => "abort-restarted",
                CampaignStartTarget::Restart(RestartTarget::DefeatPrompt) => "defeat-replay-prompt",
                CampaignStartTarget::Restart(RestartTarget::DefeatReplayed) => "defeat-replayed",
                CampaignStartTarget::Restart(RestartTarget::DefeatReturned) => "defeat-returned",
                CampaignStartTarget::Restart(RestartTarget::DefeatReturnedEnter) =>
                    "defeat-returned-enter",
                CampaignStartTarget::Restart(RestartTarget::DefeatReturnedNumpadEnter) =>
                    "defeat-returned-numpad-enter",
                CampaignStartTarget::Restart(RestartTarget::DefeatReturnedEscape) =>
                    "defeat-returned-escape",
                CampaignStartTarget::Restart(RestartTarget::DefeatReturnedRepeatedEnter) =>
                    "defeat-returned-repeated-enter",
                CampaignStartTarget::Restart(RestartTarget::GameControls) => "game-controls",
                CampaignStartTarget::Restart(RestartTarget::Restate) => "restate",
                CampaignStartTarget::Restart(RestartTarget::ObjectiveExpiry) =>
                    "objective-expired-after-menu",
                CampaignStartTarget::Restart(RestartTarget::SavedVictory) =>
                    "saved-victory-next-mission",
                CampaignStartTarget::Restart(RestartTarget::AlternateHomeVictory) =>
                    "alternate-home-victory-next-mission",
                CampaignStartTarget::Restart(RestartTarget::InheritedTimerVictory) =>
                    "inherited-timer-victory-next-mission",
                CampaignStartTarget::Restart(RestartTarget::MapSelectFailurePrompt) =>
                    "mapsel-failure-prompt",
                CampaignStartTarget::Restart(RestartTarget::MapSelectFailureReplayed) =>
                    "mapsel-failure-replayed",
                CampaignStartTarget::Restart(RestartTarget::MapSelectFailureEscape) =>
                    "mapsel-failure-escape",
                CampaignStartTarget::Restart(RestartTarget::SavedAbortRestarted) =>
                    "saved-abort-restarted",
                CampaignStartTarget::Restart(RestartTarget::MenuDefeatReplayed) =>
                    "menu-defeat-replayed",
            });
            manifest["runtime"] = match target {
                CampaignStartTarget::LoadingFirst => Value::Null,
                CampaignStartTarget::FirstLive | CampaignStartTarget::ExplicitFirstLive(_) => {
                    campaign_runtime_receipt(
                        platform,
                        renderer,
                        frontend.chrome.screen(),
                        match_state,
                        settings,
                    )?
                }
                CampaignStartTarget::InitialSaved => installed_campaign_runtime_receipt(
                    platform,
                    renderer,
                    frontend.chrome.screen(),
                    match_state,
                    settings,
                )?,
                CampaignStartTarget::AbortReturn | CampaignStartTarget::Restart(_) => self
                    .observed_campaign_runtime
                    .clone()
                    .context("campaign route has no first-live runtime observation")?,
                CampaignStartTarget::Opening(_) => installed_campaign_runtime_receipt(
                    platform,
                    renderer,
                    frontend.chrome.screen(),
                    match_state,
                    settings,
                )?,
            };
            if matches!(target, CampaignStartTarget::Restart(target) if target.next_scenario().is_some())
            {
                // This readback presents the next mission. The restart receipt
                // separately retains the initial and loaded mission identities.
                manifest["startup"] = campaign_startup_receipt(
                    match_state
                        .startup
                        .installed_campaign()
                        .context("continued mission has no campaign admission")?,
                );
                manifest["runtime"] = campaign_runtime_receipt(
                    platform,
                    renderer,
                    frontend.chrome.screen(),
                    match_state,
                    settings,
                )?;
            }
            if target == CampaignStartTarget::AbortReturn {
                manifest["runtime_observation"] = json!("first-live-frame-before-Escape-press");
                manifest["cleanup"] = campaign_abort_cleanup_receipt(
                    frontend,
                    loading,
                    movie_player,
                    match_state,
                    process_assets,
                )?;
            }
            if target == CampaignStartTarget::InitialSaved {
                manifest["initial_save"] = initial_save_receipt(
                    match_state,
                    strings,
                    &persistence.repository,
                    &self.restart_save_directory,
                )?;
            }
            manifest["coverage"] = json!({
                "loading_readback": "first presented loading screen only; later synchronous milestones are not captured",
                "first_live": "first InGame draw before any simulation tick",
                "mission_opening_1308": "unresolved; this receipt does not certify scripted mission opening",
            });
            if let Some(opening) = &self.opening {
                manifest["opening"] = opening.receipt(
                    platform,
                    renderer,
                    frontend,
                    match_state,
                    rules,
                    process_assets,
                    sfx_player,
                    settings,
                    config.high_terrain_building_lift(),
                )?;
                manifest["coverage"]["first_live"] =
                    json!("tick-zero installation observed before exact production steps");
                manifest["coverage"]["mission_opening_1308"] = json!(
                    "selected SOV01 checkpoint after ordinary loading; app/render integration only, not a native whole-scene parity certificate"
                );
                manifest["coverage"]["audio"] = json!(
                    "ordinary audio owners serviced; hardware audio timing and waveform are not captured"
                );
            }
            if target == CampaignStartTarget::AbortReturn {
                manifest["coverage"]["abort_audio"] =
                    json!("ordinary exit cascade observed; device audio output is not captured");
                manifest["coverage"]["campaign_b6_restart"] =
                    json!("selected Leave path only; Restart has its own targets");
            }
            if let Some(restart) = &self.restart {
                manifest["restart"] = restart.receipt();
            }
        } else if self.target == MoviesTarget::CampaignBack {
            manifest["schema_version"] = json!("vera20k.campaign-start-capture.v1");
            manifest["checkpoint_phase"] = json!("campaign-back-return");
            manifest["shell_return"] = json!({"screen": format!("{:?}", frontend.chrome.screen()),
                "route": format!("{:?}", frontend.chrome.shell_route()),
                "campaign_page_present": frontend.campaign_shell.state().is_some(),
                "loading_session_present": loading.is_loading()});
        }
        if let Some(lan) = self.lan.as_ref() {
            manifest["lan"] = lan.receipt(frontend, loading, match_state, rules)?;
        }
        if let Some(wol) = self.wol.as_ref() {
            manifest["wol"] = wol.receipt(config.game_config(), frontend, dialogs);
        }
        Ok(manifest)
    }

    pub(super) fn measurement_failure(&self) -> Option<String> {
        self.lan.as_ref()?.measurement_failure()
    }

    pub(super) fn observes_every_frame(&self) -> bool {
        self.lan
            .as_ref()
            .is_some_and(|lan| lan.observes_every_frame())
    }

    pub(super) fn owns_simulation_steps(&self, screen: &GameScreen, sim_runtime: &SimHost) -> bool {
        if let Some(lan) = self.lan.as_ref() {
            return lan.owns_simulation_steps(screen, sim_runtime);
        }
        if let Some(wol) = self.wol.as_ref() {
            return wol.owns_simulation_steps(screen);
        }
        if let Some(restart) = self.restart.as_ref() {
            return restart.owns_simulation_steps(screen);
        }
        if matches!(
            self.target,
            MoviesTarget::CampaignStart {
                target: CampaignStartTarget::Opening(opening::OpeningTarget::RealtimeUnlocked),
                ..
            }
        ) {
            return false;
        }

        matches!(
            self.target,
            MoviesTarget::CatalogFirstLive(_)
                | MoviesTarget::CampaignStart {
                    target: CampaignStartTarget::FirstLive
                        | CampaignStartTarget::InitialSaved
                        | CampaignStartTarget::ExplicitFirstLive(_)
                        | CampaignStartTarget::AbortReturn
                        | CampaignStartTarget::Opening(_)
                        | CampaignStartTarget::Restart(_),
                    ..
                }
        ) && matches!(
            self.phase,
            Phase::CampaignStarting | Phase::CampaignInitialSaved
        ) && *screen == GameScreen::InGame
    }
}

/// The visit shows `0xD0` with `TXT_APIMISSING` over the backdrop.
fn wol_api_missing_shown(wol: Option<&WolVisit>, strings: &Strings) -> bool {
    let expected = strings.label("TXT_APIMISSING", "TXT_APIMISSING");
    wol.and_then(|visit| visit.message())
        .is_some_and(|message| message.body == expected)
}

/// A controlled peer's EventClass record from participant `source_index`,
/// queued at the current frame as if received.
fn queue_peer_command(
    match_state: &mut ShellMatchMut<'_>,
    source_index: usize,
    command: crate::sim::command::Command,
) -> Result<()> {
    let owner = match_state
        .session
        .network_source_owner(source_index)
        .with_context(|| format!("no participant {source_index}"))?;
    let sim = &mut match_state
        .sim_runtime
        .write_sim(crate::app::match_runtime::sim_host::SimWrite::Debug)
        .context("no running match")?
        .simulation;
    let owner = sim
        .interner()
        .get(&owner)
        .context("the participant has no House")?;
    sim.queue_command(crate::sim::command::CommandEnvelope::new(
        owner,
        sim.session().tick(),
        command,
    ));
    Ok(())
}

fn click_load_page_button(host: &mut dyn ShellCaptureHost, id: u16) -> Result<()> {
    {
        let owners = host.owners_mut();
        let layout = crate::app::frontend::shell_layout::load_saved_game_layout(
            &owners.renderer.gpu,
            owners.saved_games,
            owners.shell_layout,
        );
        set_window_pointer_to_rect_center(
            owners.renderer,
            owners.frontend.chrome.screen(),
            owners.match_state.input,
            layout
                .page
                .button_rect(id)
                .context("Load Saved Game button")?,
        );
    }
    for pressed in [true, false] {
        let results = {
            let owners = host.owners_mut();
            crate::app::shell_load_saved_game::handle_load_saved_game_mouse(
                &owners.renderer.gpu,
                owners.shell_layout,
                owners.match_state.input,
                owners.saved_games,
                pressed,
            )
        };
        entry::apply_saved_game_input(host, results);
    }
    Ok(())
}

fn check_loaded_sidebar_buttons(host: &mut dyn ShellCaptureHost) -> Result<()> {
    use crate::ui::pause_menu::InGameMenuState;
    use winit::event::{ElementState, MouseButton};

    let mut opened = [InGameMenuState::Closed; 2];
    for (index, dialog) in opened.iter_mut().enumerate() {
        {
            let owners = host.owners_mut();
            let view = crate::app::presentation::sidebar_render::current_sidebar_view(
                owners.match_state.match_presentation,
            )
            .context("loaded match has no sidebar view")?;
            let rect = crate::app::presentation::sidebar_surface::sidebar_frame(
                owners.platform,
                owners.settings,
                owners.renderer,
                owners.frontend.chrome.screen(),
                owners.match_state.match_presentation.sidebar_layout_spec(),
            )
            .rect_to_frame(view.top_buttons[index].rect);
            owners
                .match_state
                .input
                .set_cursor_position(rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
        }
        for edge in [ElementState::Pressed, ElementState::Released] {
            entry::handle_mouse_input(host, MouseButton::Left, edge);
        }
        // Options opens when the simulation consumes the queued request.
        if index == 1 && !host.owners().match_state.paused() {
            entry::advance_in_game_runtime_exact_step(host)?;
        }
        *dialog = host.owners().match_state.menus.in_game_menu();
        entry::enter_in_game_menu_state(host, InGameMenuState::Closed);
    }
    ensure!(
        opened == [InGameMenuState::Diplomacy, InGameMenuState::Menu],
        "loaded skirmish sidebar clicks opened {opened:?}; expected [Diplomacy, Menu]"
    );
    Ok(())
}

/// Same physical-window to retained-render coordinates as CursorMoved in the
/// window handler. The existing hit owner maps them back to its loaded pixels.
fn set_window_pointer_to_rect_center(
    renderer: &RendererState,
    screen: &GameScreen,
    input: &mut MatchInputState,
    rect: crate::ui::shell::geom::RectPx,
) -> [i32; 2] {
    let point = [rect.x + rect.w / 2, rect.y + rect.h / 2];
    input.set_cursor_position(
        point[0] as f32 * renderer.render_width(screen) as f32 / renderer.gpu.config().width as f32,
        point[1] as f32 * renderer.render_height(screen) as f32
            / renderer.gpu.config().height as f32,
    );
    point
}

/// Move the pointer to `rect`'s centre through the in-game window handler's
/// CursorMoved path, then press the left button. The caller releases it, on
/// this frame or a later presented one. Returns the window point.
pub(super) fn press_in_game(
    host: &mut dyn ShellCaptureHost,
    rect: crate::ui::shell::geom::RectPx,
) -> [i32; 2] {
    let point = {
        let owners = host.owners_mut();
        set_window_pointer_to_rect_center(
            owners.renderer,
            owners.frontend.chrome.screen(),
            owners.match_state.input,
            rect,
        )
    };
    entry::handle_cursor_moved_in_game(host);
    entry::handle_mouse_input(
        host,
        winit::event::MouseButton::Left,
        winit::event::ElementState::Pressed,
    );
    point
}

/// A press and release at `rect`'s centre through the multiplayer setup
/// page's (and the WOL pages') own pointer handlers.
fn setup_click(host: &mut dyn ShellCaptureHost, rect: crate::ui::shell::geom::RectPx) {
    {
        let owners = host.owners_mut();
        set_window_pointer_to_rect_center(
            owners.renderer,
            owners.frontend.chrome.screen(),
            owners.match_state.input,
            rect,
        );
    }
    entry::setup_cursor_moved(host);
    entry::setup_mouse(host, winit::event::MouseButton::Left, true);
    entry::setup_mouse(host, winit::event::MouseButton::Left, false);
}

/// [`press_in_game`] and its release on the same frame.
pub(super) fn click_in_game(
    host: &mut dyn ShellCaptureHost,
    rect: crate::ui::shell::geom::RectPx,
) -> [i32; 2] {
    let point = press_in_game(host, rect);
    entry::handle_mouse_input(
        host,
        winit::event::MouseButton::Left,
        winit::event::ElementState::Released,
    );
    point
}

fn campaign_startup_receipt(
    startup: &crate::app::match_bootstrap::PreparedCampaignStartup,
) -> Value {
    let campaign = startup.campaign();
    json!({
        "campaign": {"id": campaign.id(), "index": startup.campaign_index(), "cd": campaign.cd(),
            "scenario": campaign.scenario(), "final_movie": campaign.final_movie()},
        "scenario": startup.scenario(),
        "difficulty": startup.difficulty(),
        "seed": {"value": startup.seed.value, "source": format!("{:?}", startup.seed.source),
            "seed_authority_certifying": startup.seed.seed_authority_certifying},
    })
}

fn process_source_ini_hashes(process_assets: &ProcessAssets) -> Result<Value> {
    let owner = process_assets
        .native_rules()
        .context("campaign has no process Rules owner")?;
    Ok(
        json!({"domain": "IniFile.content_hash parsed cache; not retail byte SHA256",
        "sources": owner.selected_source_ini_hashes().map(|(name, hash)| json!({
            "name": name, "parsed_cache_hash": hash.map(|value| format!("{value:016x}")),
        }))}),
    )
}

fn campaign_abort_cleanup_receipt(
    frontend: &ShellFrontendView<'_>,
    loading: &ShellLoadingView<'_>,
    movie_player: ShellMoviePlayerView,
    match_state: &ShellMatchView<'_>,
    process_assets: &ProcessAssets,
) -> Result<Value> {
    ensure!(
        *frontend.chrome.screen() == GameScreen::MainMenu
            && frontend.chrome.shell_route() == ShellRoute::MainMenu,
        "campaign abort did not return to the ordinary main menu"
    );
    ensure!(
        !loading.is_loading()
            && loading.campaign_startup().is_none()
            && match_state.startup.startup().is_none()
            && match_state.startup.receipt().is_none()
            && !match_state.startup.campaign_installed()
            && !process_assets.is_leased()
            && process_assets.is_available(),
        "campaign abort retained an active startup or loading asset lease"
    );
    ensure!(
        frontend.campaign_shell.state().is_none()
            && !movie_player.is_playing()
            && match_state.scenario_exit.is_none()
            && match_state.scenario_outcome.is_none()
            && match_state.menus.in_game_menu() == crate::ui::pause_menu::InGameMenuState::Closed,
        "campaign abort retained a modal/movie/outcome transition"
    );
    let sim = &match_state
        .sim_runtime
        .runtime()
        .context("ordinary return unexpectedly discarded the retained campaign runtime")?
        .simulation;
    let mission_counter = sim
        .session()
        .campaign_mission_counter()
        .context("retained runtime lost campaign state")?;
    let pending_exit_commands = sim
        .pending_command_snapshot()
        .iter()
        .filter(|command| matches!(command.payload, crate::sim::command::Command::ExitMatch))
        .count();
    ensure!(
        mission_counter == 1
            && sim.quit_requested()
            && pending_exit_commands == 0
            && !sim.session().started(),
        "campaign return did not consume EXIT/reset the retained Session counter/retire started"
    );
    Ok(json!({
        "screen": format!("{:?}", frontend.chrome.screen()), "route": format!("{:?}", frontend.chrome.shell_route()),
        "loading_session_present": loading.is_loading(),
        "loading_campaign_startup_present": loading.campaign_startup().is_some(),
        "accepted_match_startup_present": match_state.startup.startup().is_some(),
        "match_startup_receipt_present": match_state.startup.receipt().is_some(),
        "campaign_installation_present": match_state.startup.campaign_installed(),
        "asset_manager_leased": process_assets.is_leased(), "asset_manager_available": process_assets.is_available(),
        "campaign_page_present": frontend.campaign_shell.state().is_some(), "fullscreen_movie_present": movie_player.is_playing(),
        "scenario_exit_present": match_state.scenario_exit.is_some(), "scenario_outcome_present": match_state.scenario_outcome.is_some(),
        "in_game_menu": format!("{:?}", match_state.menus.in_game_menu()),
        "retained_runtime_present": match_state.sim_runtime.is_installed(), "retained_tick": sim.session().tick(),
        "retained_quit_requested": sim.quit_requested(),
        "retained_scenario_started": sim.session().started(),
        "campaign_mission_counter": mission_counter, "pending_exit_commands": pending_exit_commands,
    }))
}

/// Observe the already-installed owners before frame.rs admits sim_tick. No
/// bootstrap choices, country defaults, RNG draws or camera writes occur here.
fn campaign_runtime_receipt(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &ShellMatchView<'_>,
    settings: &RetailOptionsProfile,
) -> Result<Value> {
    ensure!(
        match_state
            .sim_runtime
            .runtime()
            .is_some_and(|runtime| runtime.simulation.session().tick() == 0),
        "first live capture passed simulation tick zero"
    );
    installed_campaign_runtime_receipt(platform, renderer, screen, match_state, settings)
}

fn initial_save_receipt(
    match_state: &ShellMatchView<'_>,
    strings: &Strings,
    repository: &SaveRepository,
    directory: &Path,
) -> Result<Value> {
    let runtime = match_state
        .sim_runtime
        .runtime()
        .context("initial save has no world")?;
    ensure!(
        runtime.simulation.session().tick() == 1,
        "initial save capture passed its first Logic step"
    );
    let entries = repository.browser_entries();
    ensure!(
        entries.len() == 1,
        "initial save capture expected one automatic file, got {}",
        entries.len()
    );
    let entry = &entries[0].0;
    ensure!(
        entry.path.parent() == Some(directory),
        "initial save escaped capture directory"
    );
    ensure!(
        entry.header.tick == 0,
        "automatic save was written after Logic"
    );
    let saved =
        crate::sim::snapshot::GameSnapshot::load_with_resources(&repository.read(&entry.path)?)?;
    ensure!(
        saved.session().game_options().game_speed == 2,
        "automatic save preceded the Options input"
    );
    let pending_speed = saved.has_pending_game_speed_input();
    ensure!(
        !pending_speed,
        "automatic save retained already-consumed Options input"
    );
    let browser = crate::app::shell_load_saved_game::open_saved_game_rows(
        match_state.session_mode(),
        match_state.campaign_names,
        strings,
        repository,
        crate::ui::skirmish_shell::SavedSeedMode::Save,
        8,
        None,
    );
    ensure!(
        browser
            .selected_entry()
            .is_some_and(|row| row.file_name.is_none()),
        "Save did not select its new slot"
    );
    Ok(json!({
        "filename": entry.path.file_name().unwrap().to_string_lossy(),
        "description": entry.header.description, "tick": entry.header.tick,
        "map_name": entry.header.map_name,
        "game_speed": saved.session().game_options().game_speed,
        "pending_speed_input": pending_speed,
        "new_save_description": browser.edit().display_text(),
        "observation": "ordinary save browser model; dialog not opened",
    }))
}

pub(super) fn campaign_house_roster_receipt(
    sim: &crate::sim::world::Simulation,
) -> Result<Vec<Value>> {
    sim.houses()
        .order()
        .iter()
        .map(|id| {
            let house = sim
                .houses()
                .get(id)
                .context("registered House missing from live roster")?;
            let native_id = house
                .native_unique_id()
                .context("registered House has no native identity")?;
            let team_timer = house.team_creation().timer();
            let attack_timer = house.native_attack_timer().map(|(timer, value)| {
                json!({
                    "start_frame": timer.start_frame(),
                    "duration": timer.duration(),
                    "value": value
                })
            });
            Ok(json!({
                "name": sim.house_display_name(*id),
                "native_unique_id": native_id,
                "house_type": sim.interner().resolve(house.house_type_id()),
                "country": house.country().map(|country| sim.interner().resolve(country)),
                "side_index": house.side_index(),
                "is_human": house.is_human(),
                "player_control": house.player_control(),
                "difficulty": house.difficulty() as i32,
                "credits": house.economy().credits(),
                "scenario_credits": house.economy().scenario_credits(),
                "tech_level": house.tech_level(),
                "authored_iq": house.authored_iq(),
                "current_iq": house.current_iq(),
                "authored_edge": house.authored_edge(),
                "scenario_team_ratios": house.scenario_team_ratios(),
                "scalar_difficulty_bits": house
                    .scalar_difficulty_biases()
                    .map(|value| format!("{:016x}", value.bits())),
                "attack_timer": attack_timer,
                "team_creation": {
                    "ratio": house.team_creation().ratio(),
                    "start_frame": team_timer.start_frame(),
                    "duration": team_timer.duration()
                },
            }))
        })
        .collect()
}

pub(super) fn campaign_fog_snapshots_receipt(
    sim: &crate::sim::world::Simulation,
) -> Vec<Value> {
    sim.fog()
        .fogged_objects()
        .values()
        .filter_map(|record| {
            let drawing = record.drawing.as_ref()?;
            Some(json!({
                "id": record.id,
                "viewer": sim.house_display_name(record.viewer),
                "source": record.source_entity_id,
                "owner": sim.house_display_name(drawing.owner),
                "location": drawing.location,
                "records": drawing.records.iter().map(|row| {
                    json!({"type": sim.interner().resolve(row.type_ref), "frame": row.frame})
                }).collect::<Vec<_>>(),
            }))
        })
        .collect()
}

fn installed_campaign_runtime_receipt(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &ShellMatchView<'_>,
    settings: &RetailOptionsProfile,
) -> Result<Value> {
    let runtime = match_state
        .sim_runtime
        .runtime()
        .context("first live frame has no runtime")?;
    let sim = &runtime.simulation;
    ensure!(
        !sim.session().game_mode_nonzero(),
        "campaign capture admitted a multiplayer session"
    );
    let mission_counter = sim
        .session()
        .campaign_mission_counter()
        .context("runtime has no campaign mission counter")?;
    let (player_difficulty, computer_difficulty) = sim
        .session()
        .campaign_house_difficulties()
        .context("runtime has no campaign difficulty rows")?;
    let current = sim
        .session()
        .current_house()
        .context("campaign has no current House")?;
    let current_house = sim
        .houses()
        .get(&current)
        .context("current House is not in the live roster")?;
    let current_native_id = current_house
        .native_unique_id()
        .context("current House has no native identity")?;
    let roster = campaign_house_roster_receipt(sim)?;
    let flags = sim.retained_campaign_special_flags();
    let rng = sim.rng_state();
    let rng_receipt = |stream: &crate::sim::rng::SimRngLogicalState| {
        json!({
            "disabled": stream.disabled, "index_a": stream.index_a, "index_b": stream.index_b,
            "words": &stream.words[..],
        })
    };
    let rules = &runtime.resources.rules;
    let player_buildings: Vec<_> = sim.entities().iter_with_hot().filter_map(|(id, entity, hot)| {
        (entity.owner() == current && entity.category().is_structure())
            .then(|| json!({
                "id": id, "type": sim.interner().resolve(entity.type_ref()),
                "cell": [entity.position.rx(), entity.position.ry()],
                "in_playfield": hot.status().in_playfield(),
                "discovered": entity.seldom.discovery.discovered_by_current_house(),
                "opened": entity.building_art.actually_placed(),
                "ready": entity.building_ready_latch(),
                "mission": hot.mission().current().raw(), "queued": hot.mission().queued().raw(),
            }))
    }).collect();
    Ok(json!({
        "tick": sim.session().tick(), "binary_frame": sim.session().binary_frame(),
        "scenario_started": sim.session().started(),
        "startup_admission": {"accepted_rust_l0": match_state.startup.accepted().is_some(),
            "campaign_installation": match_state.startup.campaign_installed(),
            "saved_world_restored": match_state.startup.restored()},
        "seed": sim.session().seed(), "map_name": sim.session().map_name(), "theater": sim.session().theater(),
        "game_mode_nonzero": sim.session().game_mode_nonzero(), "campaign_mission_counter": mission_counter,
        "destinations": {"next": match_state.map_meta.basic().next_scenario,
            "alternate": match_state.map_meta.basic().alt_next_scenario},
        "campaign_difficulty_rows": {"player": player_difficulty as i32, "computer": computer_difficulty as i32},
        "current_house": {"name": sim.house_display_name(current), "native_unique_id": current_native_id},
        "fog": {"enabled": sim.session().game_options().fog_of_war,
            "shroud_growth": {"enabled": rules.general.shroud_grow,
                "interval": rules.general.shroud_growth_interval_frames(),
                "start": sim.session().shroud_growth_timer().start_frame(),
                "duration": sim.session().shroud_growth_timer().duration()},
            "regrow_timer": {"start": sim.session().fog_regrow_timer().start_frame(),
                "duration": sim.session().fog_regrow_timer().duration()},
            "snapshots": campaign_fog_snapshots_receipt(sim)},
        "flags": {"inert": flags.inert, "tiberium_grows": flags.tiberium_grows,
            "tiberium_spreads": flags.tiberium_spreads, "destroyable_bridges": flags.destroyable_bridges,
            "free_radar": sim.session().free_radar(), "ignore_global_ai_triggers": sim.session().ignore_global_ai_triggers()},
        "active_rules": {"source_ini_hash": format!("{:016x}", rules.source_ini_hash()),
            "simulation_config_hash": format!("{:016x}", rules.simulation_config_hash()),
            "domain": "parsed Rules projection and semantic config; not retail byte SHA256"},
        "house_roster": roster,
        "campaign_names": {"name_utf16": match_state.campaign_names.name_units(),
            "ui_name": match_state.campaign_names.ui_name(),
            "save_title_utf16": match_state.campaign_names.save_title_units(),
            "save_title": match_state.campaign_names.save_title()},
        "player_buildings": player_buildings,
        "scalar_difficulty_order": ["Firepower", "Groundspeed", "Airspeed", "Armor", "ROF", "Cost", "BuildTime", "RepairDelay", "BuildDelay"],
        "native_identity_cursor": sim.native_identity_cursor(),
        "rng": {"main": rng_receipt(&rng.main), "scenario": rng_receipt(&rng.scenario), "mapgen": rng_receipt(&rng.mapgen)},
        "camera": {"world_pixel_origin": [match_state.input.camera_x(), match_state.input.camera_y()],
            "zoom": match_state.input.zoom_level(),
            "tactical_centre_cell": crate::app::input::camera::tactical_centre_cell(platform, renderer, screen, match_state.input, match_state.camera_world(), settings),
            "view_bookmarks": (0..crate::app::input::camera::VIEW_BOOKMARK_SLOTS)
                .map(|slot| match_state.input.view_bookmarks().get(slot)).collect::<Vec<_>>()},
    }))
}
