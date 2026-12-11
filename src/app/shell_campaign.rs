//! Campaign selection route: dialog `0x94`, `Main__PrepareSession` state 8
//! (`0x0052DF05`). Single Player's New Campaign (`0x688`) tears `0x100` down
//! and creates `0x94`; Back (`0x686`, result -1) tears `0x94` down and state 1
//! recreates Single Player.

use crate::util::time::Instant;

use super::{App, AppState};
use crate::app::frontend::shell_layout;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::shell_transition::ShellSlideKind;
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::SaveRepository;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::shell_route::ShellRoute;
use crate::app::ui_sound::{UiSound, UiSounds, play_ui_sounds};
use crate::audio::sfx::SfxPlayer;
use crate::render::gpu::GpuContext;
use crate::ui::campaign_shell::catalog;
use crate::ui::campaign_shell::{
    BACK_BUTTON, CAMPAIGN_DIALOG, CAMPAIGN_LIST, CampaignMenu, CampaignShellState,
    DIFFICULTY_SLIDER, LOAD_BUTTON, emblem_slot,
};
use crate::ui::movies_credits_shell::{family_list_selected, find_family_list};
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::menu_page;
use crate::ui::shell::page::PageEvent;
use vera20k_gui::Key;

/// Owner id of the campaign voice handle `0x00A8F300`: a new voice stops the
/// one before it (`0x00405D40` then `0x00750920`).
const CAMPAIGN_VOICE_OWNER: u64 = 0xFFFF_FFFF_0000_0094;

#[derive(Clone, Copy)]
enum Selection {
    /// The emblem in this slot.
    Emblem(usize),
    /// A client catalog's row.
    Listed(usize),
    /// The registry index of the campaign Ares's list has selected.
    AresListed(usize),
}

impl App {
    /// State 8: create `0x94` after `0x100` is destroyed, once an empty
    /// campaign array has been read again (`0x0052DF25`). Its proc starts the
    /// slider at OptionsClass `Difficulty` (`0x0052F114`). Residual: when the
    /// array is still empty gamemd creates no `0x94` and goes back into its
    /// menu loop (`0x0052DF34` -> `0x0052E092`); VERA opens the page anyway.
    /// Only a game whose battle file lists no campaign reaches it.
    pub(super) fn open_campaign_page(
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        shell_rules: &crate::app::shell_rules::ShellRules,
        options_profile: &RetailOptionsProfile,
        process_assets: &mut ProcessAssets,
    ) {
        Self::destroy_current_shell_dialog(frontend, dialogs);
        process_assets.refresh_empty_campaigns_if_available();
        let menu = Self::campaign_menu(shell_rules.rules(), process_assets);
        frontend.campaign_shell.set_state(Some(CampaignShellState::open(options_profile.difficulty(), menu)));
        Self::show_shell_page(frontend, dialogs, ShellRoute::Campaign, CAMPAIGN_DIALOG);
    }

    /// What the dialog offers: when Ares plays in the front end, what
    /// uimd.ini's `[UISettings]` asks for, which Ares reads at startup and
    /// VERA as the page opens: its campaign list, or its campaign buttons;
    /// the stock emblems otherwise, and under `-ra2`, whose campaign dialog
    /// is original RA2's.
    fn campaign_menu(
        frontend_rules: Option<&crate::rules::ruleset::RuleSet>,
        process_assets: &ProcessAssets,
    ) -> CampaignMenu {
        use crate::rules::ares_ui_settings::CampaignMenuSettings;
        use crate::ui::campaign_shell::ares_list::AresCampaignList;
        let ares = frontend_rules.is_some_and(crate::rules::ruleset::RuleSet::ares)
            && !crate::util::ra2_launch::enabled()
            // A client's mission catalog takes the whole page (`catalog`).
            && process_assets.client_campaigns().is_none();
        match process_assets.manager() {
            Some(assets) if ares => {
                let uimd = crate::rules::retail_sources::select_uimd(assets);
                let settings =
                    CampaignMenuSettings::from_uimd(uimd.as_ref(), |image| assets.contains(image));
                if settings.list.list() {
                    let campaigns = process_assets.campaigns();
                    CampaignMenu::AresList(AresCampaignList::new(settings.list, campaigns))
                } else {
                    CampaignMenu::ares(settings.buttons)
                }
            }
            _ => CampaignMenu::Stock,
        }
    }

    /// Back's teardown has run: the art is freed (`0x0072DAA0`) and state 1
    /// recreates Single Player.
    pub(super) fn commit_campaign_back(
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        repository: &SaveRepository,
    ) {
        frontend.campaign_shell.set_state(None);
        frontend.campaign_shell.set_art(None);
        Self::open_single_player_shell(frontend, dialogs, repository);
    }

    /// Load the dialog's art (`0x0072D9A0`) for the current screen width.
    pub(crate) fn ensure_campaign_art(
        renderer: &RendererState,
        campaign_shell: &mut crate::app::frontend::frontend_owners::CampaignShellOwner,
        shell_layout: &ShellLayout,
        process_assets: &ProcessAssets,
    ) -> bool {
        if campaign_shell.art().is_some() {
            return true;
        }
        let Some(assets) = process_assets.manager() else {
            log::warn!("Could not prepare campaign art: process asset manager is unavailable");
            return false;
        };
        // The 640 art set belongs to the unscaled 640 dialog; a fitted layout
        // always authors `0x94` at 800x600, so it takes the large set and the
        // trackbar frame of that control size.
        let small = shell_layout::art_key_screen_width(&renderer.gpu) == 640;
        let layout = shell_layout::campaign_layout(&renderer.gpu, shell_layout.wide());
        let menu = campaign_shell.state().map(CampaignShellState::menu);
        let slider = menu.map_or(layout.slider, |menu| layout.slider_rect(menu));
        let base = layout.scale.base_rect(slider);
        let ares = menu
            .filter(|menu| matches!(menu, CampaignMenu::Ares { .. }))
            .map(|menu| {
                std::array::from_fn(|slot| {
                    menu.ares_button(slot).map(|button| {
                        crate::render::main_menu_shell_chrome::AresEmblemArt {
                            image: button.image(),
                            palette: button.palette(),
                        }
                    })
                })
            });
        // Freed by Back and the mission's start, so it never outlives a
        // change of `[VERA] WideMainMenu=`.
        campaign_shell.set_art(crate::render::main_menu_shell_chrome::build_campaign_shell_art(
            &renderer.gpu,
            &renderer.batch_renderer,
            assets,
            small,
            (base.w as u32, base.h as u32),
            ares,
            shell_layout.wide(),
        ));
        let ready = campaign_shell.art().is_some();
        if !ready {
            log::warn!("Could not prepare campaign art from the registered retail archives");
        }
        ready
    }

    /// One pointer message (`down`: `None` moves) on `0x94`'s nodes: Back,
    /// the emblems or Ares's list and Load, and the difficulty slider, on the
    /// page's scale with the slider at the dialog's position. Returns their
    /// events after the cues.
    fn campaign_pointer(
        gpu: &GpuContext,
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        shell_layout: &ShellLayout,
        match_state: &MatchState,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        process_assets: &ProcessAssets,
        sfx_player: &mut Option<SfxPlayer>,
        down: Option<bool>,
    ) -> Vec<PageEvent> {
        let difficulty = frontend.campaign_shell.state().map(|c| c.difficulty());
        let wide = shell_layout.wide();
        let controller = &mut *dialogs;
        if let Some(rows) = process_assets.client_campaigns() {
            let layout = shell_layout::campaign_catalog_layout(gpu, wide);
            catalog::sync(controller, &layout, rows, difficulty.unwrap_or(1));
        } else {
            let layout = shell_layout::campaign_layout(gpu, wide);
            controller.ensure_active(CAMPAIGN_DIALOG);
            controller.set_scale(layout.scale);
            let stock = CampaignMenu::Stock;
            let campaign = frontend.campaign_shell.state();
            let menu = campaign.map_or(&stock, CampaignShellState::menu);
            let enabled = campaign.and_then(CampaignShellState::enabled);
            crate::ui::shell::menu_page::sync_nodes(
                controller,
                CAMPAIGN_DIALOG,
                || crate::ui::campaign_shell::nodes(menu),
                |id| layout.control_rect(menu, id),
                enabled.as_slice(),
            );
            if let (Some(root), Some(difficulty)) =
                (controller.root_in(CAMPAIGN_DIALOG), difficulty)
            {
                let pos = vera20k_gui::Value::Int(difficulty);
                let gui = controller.gui_mut();
                crate::ui::shell::page::set(
                    gui,
                    root,
                    DIFFICULTY_SLIDER,
                    vera20k_gui::Prop::Pos,
                    pos,
                );
            }
        }
        let (x, y) = match_state.input.cursor_px();
        controller.on_input(crate::app::input::dialog_page::event_at(x, y, down));
        if down.is_none() {
            // Every hover message repaints the status line (0x00615EF7).
            frontend.chrome.status_line_mut().repaint();
        }
        let mut rest = Vec::new();
        let mut sounds = UiSounds::default();
        let events = Self::shell_page_events(dialogs, &mut sounds, true);
        play_ui_sounds(rules, process_assets.audio_catalog(), sfx_player, sounds);
        for event in events {
            match event {
                PageEvent::Slid { value, .. } => {
                    let moved = (frontend.campaign_shell.state_mut())
                        .is_some_and(|campaign| campaign.set_difficulty(value));
                    if moved {
                        // 0x0061E6DD: mouse-driven position changes click.
                        play_ui_sounds(
                            rules,
                            process_assets.audio_catalog(),
                            sfx_player,
                            UiSound::GenericClick.into(),
                        );
                    }
                }
                // Ares's list: a newly selected campaign's HoverSound, a
                // registered sound only (VocClass::FindIndex), plays like
                // PlayGlobal(sound, 0x2000, 1.0) (hook 0x52EC18).
                PageEvent::Selected(CAMPAIGN_LIST, row) => {
                    let selected = (frontend.campaign_shell.state_mut())
                        .and_then(|campaign| campaign.list_selected(row as usize));
                    let sound = selected
                        .and_then(|index| process_assets.campaigns()?.get(index))
                        .map(crate::rules::campaigns::CampaignDefinition::hover_sound);
                    if let (Some(sound), Some(sfx), Some(catalog)) =
                        (sound, sfx_player.as_mut(), process_assets.audio_catalog())
                    {
                        sfx.play_registered_sound_spatial(
                            sound,
                            crate::audio::sfx::SpatialGain::CENTRED_FULL,
                            catalog.sounds(),
                        );
                    }
                }
                event => rest.push(event),
            }
        }
        rest
    }

    /// The control holding the mouse since a press on it.
    fn campaign_captured(controller: &DialogController) -> Option<u16> {
        menu_page::pressed_id(controller, CAMPAIGN_DIALOG)
    }

    /// The slot of the emblem under the pointer.
    fn campaign_emblem_hovered(controller: &DialogController) -> Option<usize> {
        menu_page::hovered_id(controller, CAMPAIGN_DIALOG).and_then(emblem_slot)
    }

    /// A move: the slider holding the mouse follows it, and no control sees
    /// it then; with no press held, the dialog's own hit test (`0x0052ED60`)
    /// animates the emblem under it.
    pub(super) fn handle_campaign_mouse_move(
        gpu: &GpuContext,
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        shell_layout: &ShellLayout,
        match_state: &MatchState,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        process_assets: &ProcessAssets,
        sfx_player: &mut Option<SfxPlayer>,
    ) {
        Self::campaign_pointer(
            gpu,
            frontend,
            dialogs,
            shell_layout,
            match_state,
            rules,
            process_assets,
            sfx_player,
            None,
        );
        if Self::campaign_captured(dialogs).is_none() {
            let under = Self::campaign_emblem_hovered(dialogs);
            if let Some(campaign) = frontend.campaign_shell.state_mut() {
                campaign.pointer_moved(under, Instant::now());
            }
        }
    }

    /// A press: an emblem captures it with GUIMainButtonSound (`0x0052EF52`),
    /// the slider holds the mouse, Back takes its own.
    pub(super) fn handle_campaign_mouse_down(
        gpu: &GpuContext,
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        shell_layout: &ShellLayout,
        match_state: &MatchState,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        process_assets: &ProcessAssets,
        sfx_player: &mut Option<SfxPlayer>,
    ) {
        Self::campaign_pointer(
            gpu,
            frontend,
            dialogs,
            shell_layout,
            match_state,
            rules,
            process_assets,
            sfx_player,
            Some(true),
        );
    }

    pub(super) fn handle_campaign_mouse_up(state: &mut AppState) {
        let captured = Self::campaign_captured(&state.dialogs);
        let hovered = menu_page::hovered_id(&state.dialogs, CAMPAIGN_DIALOG);
        let rules = crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            ),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        let events = Self::campaign_pointer(
            &state.renderer.gpu,
            &mut state.frontend,
            &mut state.dialogs,
            &state.shell_layout,
            &state.match_state,
            rules,
            &state.process_assets,
            &mut state.audio.sfx_player,
            Some(false),
        );
        if captured == Some(DIFFICULTY_SLIDER) {
            // The release frees the mouse; the pointer's next hit test finds
            // what lies under it.
            let rules = crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            );
            Self::handle_campaign_mouse_move(
                &state.renderer.gpu,
                &mut state.frontend,
                &mut state.dialogs,
                &state.shell_layout,
                &state.match_state,
                rules,
                &state.process_assets,
                &mut state.audio.sfx_player,
            );
            return;
        }
        for event in events {
            match event {
                PageEvent::Activated(BACK_BUTTON) => {
                    Self::leave_shell_dialog(state, ShellSlideKind::Campaign, |state| {
                        App::commit_campaign_back(
                            &mut state.frontend,
                            &mut state.dialogs,
                            &state.persistence.repository,
                        )
                    });
                    return;
                }
                // The catalog's Start, or Ares's Load.
                PageEvent::Activated(LOAD_BUTTON) => {
                    Self::start_selected_mission(state);
                    return;
                }
                PageEvent::Activated(id) => {
                    if let Some(slot) = emblem_slot(id) {
                        if let Some(campaign) = state.frontend.campaign_shell.state_mut() {
                            campaign.select();
                        }
                        Self::select_campaign(state, Selection::Emblem(slot));
                        return;
                    }
                }
                _ => {}
            }
        }
        // The release reaches the dialog proc (`0x0052F1CF`) when an emblem
        // press holds its capture, or over the background and the emblems.
        // Back and the slider are windows of their own and receive it
        // themselves.
        let emblem_capture = captured.and_then(emblem_slot).is_some();
        let over_child = matches!(hovered, Some(BACK_BUTTON | DIFFICULTY_SLIDER));
        if emblem_capture || (captured != Some(BACK_BUTTON) && !over_child) {
            let under = hovered.and_then(emblem_slot);
            if let Some(campaign) = state.frontend.campaign_shell.state_mut() {
                campaign.pointer_up(under, Instant::now());
            }
        }
    }

    /// The selected row's campaign: a catalog's enabled row, or what Ares's
    /// list holds for it (its item data, hook 0x52ED21).
    fn start_selected_mission(state: &mut AppState) {
        let selected = family_list_selected(&state.dialogs, CAMPAIGN_DIALOG);
        let Some(row) = selected else {
            return;
        };
        if let Some(rows) = state.process_assets.client_campaigns() {
            if rows.get(row).is_some_and(|row| row.enabled) {
                Self::select_campaign(state, Selection::Listed(row));
            }
            return;
        }
        let listed = (state.frontend.campaign_shell.state())
            .and_then(|campaign| campaign.menu().list()?.campaign(row));
        if let Some(index) = listed {
            Self::select_campaign(state, Selection::AresListed(index));
        }
    }

    pub(super) fn campaign_catalog_key(state: &mut AppState, key: Key) {
        let Some(rows) = state.process_assets.client_campaigns() else {
            return;
        };
        let Some(campaign) = state.frontend.campaign_shell.state_mut() else {
            return;
        };
        let controller = &mut state.dialogs;
        catalog::sync(
            controller,
            &shell_layout::campaign_catalog_layout(&state.renderer.gpu, state.shell_layout.wide()),
            rows,
            campaign.difficulty(),
        );
        match key {
            Key::Enter => Self::start_selected_mission(state),
            Key::Left | Key::Right => {
                if family_list_selected(controller, CAMPAIGN_DIALOG)
                    .and_then(|i| rows.get(i))
                    .is_some_and(|row| !row.no_difficulty)
                {
                    let step = if key == Key::Left { -1 } else { 1 };
                    campaign.set_difficulty(campaign.difficulty() + step);
                }
            }
            _ => catalog::navigate(controller, key),
        }
    }

    pub(super) fn campaign_catalog_wheel(dialogs: &mut DialogController, lines: f32) {
        let controller = dialogs;
        if let Some(node) = find_family_list(controller, CAMPAIGN_DIALOG) {
            let now = controller.now();
            controller
                .gui_mut()
                .wheel_list(node, (lines * 3.0) as i32, now);
            controller.gui_mut().drain_events();
        }
    }

    /// A press is no longer held (the window lost the focus): the slider
    /// lets go of the mouse (`0x0061E3AF`).
    pub(crate) fn release_campaign_slider(controller: &mut DialogController) {
        if Self::campaign_captured(controller) == Some(DIFFICULTY_SLIDER) {
            controller.gui_mut().cancel_pointer();
        }
    }

    /// Released on the pressed emblem: the proc stores the slider in
    /// OptionsClass `Difficulty` and plays the queued voice at once
    /// (`0x0052F2A5..0x0052F347`). PrepareSession state8 tears the dialog
    /// down and waits for that voice before starting the selected campaign.
    /// Load on Ares's list (`0x0052ECF1`) stores the slider too, but plays
    /// no voice and leaves the initial save alone.
    fn select_campaign(state: &mut AppState, selection: Selection) {
        let Some(campaign) = state.frontend.campaign_shell.state_mut() else {
            return;
        };
        let difficulty = campaign.difficulty();
        let loaded = matches!(selection, Selection::AresListed(_));
        let voice = campaign.take_selection_voice().filter(|_| !loaded);
        if !loaded {
            // CampaignDialog52F28B rearms the process's initial-save attempt.
            state.persistence.arm_initial_campaign_save();
        }
        state.settings.choose_difficulty(difficulty);
        if let Some(slot) = voice {
            Self::play_campaign_voice(
                &state.process_assets,
                &mut state.audio.sfx_player,
                campaign.menu(),
                slot,
            );
        }
        Self::leave_shell_dialog(state, ShellSlideKind::Campaign, move |state| {
            App::commit_campaign_start(state, selection)
        });
    }

    fn commit_campaign_start(state: &mut AppState, selection: Selection) {
        let mut clock = crate::app::match_bootstrap::OrdinaryMatchSeedClock;
        let startup = state.process_assets.campaigns().and_then(|campaigns| {
            use crate::app::match_bootstrap::CampaignLaunchOptions;
            let profile = &state.settings;
            // A retail campaign starts at gamemd's speed 2 with no options;
            // Restart and the next mission keep the speed played at
            // (`PreparedCampaignStartup::restart`).
            let (index, difficulty, options) = match selection {
                // Ares hook 0x52F232 looks the slot's Battle up instead.
                Selection::Emblem(slot) => (
                    campaigns.find_index(
                        state
                            .frontend
                            .campaign_shell.state()?
                            .menu()
                            .campaign(slot)?
                            .battle,
                    )?,
                    profile.difficulty(),
                    None,
                ),
                Selection::AresListed(index) => (index, profile.difficulty(), None),
                Selection::Listed(index) => {
                    let row = state.process_assets.client_campaigns()?.get(index)?;
                    (
                        index,
                        if row.no_difficulty {
                            1
                        } else {
                            profile.difficulty()
                        },
                        // A hand-edited `[Options] GameSpeed=` is held to a
                        // speed the in-game menu offers: SpeedNormalize
                        // (`GameOptions::speed_normalize`) has no column for
                        // another.
                        Some(CampaignLaunchOptions {
                            game_speed: i32::from(crate::sim::game_options::clamp_game_speed(
                                profile.game_speed(),
                            ))
                            .max(1),
                            build_off_ally: row.build_off_ally,
                            scenario_directory: None,
                        }),
                    )
                }
            };
            crate::app::match_bootstrap::prepare_campaign_startup_at_index(
                campaigns, index, difficulty, None, options, &mut clock,
            )
        });
        let Some(startup) = startup else {
            // FindIndex46CC90's -1 follows the same result as Back.
            log::warn!("The selected campaign is unavailable");
            Self::commit_campaign_back(
                &mut state.frontend,
                &mut state.dialogs,
                &state.persistence.repository,
            );
            return;
        };
        state.frontend.campaign_shell.set_state(None);
        state.frontend.campaign_shell.set_art(None);
        Self::destroy_current_shell_dialog(&mut state.frontend, &mut state.dialogs);
        state.frontend.chrome.set_shell_route(ShellRoute::MainMenu);
        state.frontend.chrome.set_first_paint_slide(None);
        let request = crate::app::loading::pump::LoadingRequest::campaign(startup);
        Self::start_campaign_scenario(state, request);
    }

    /// Start_Scenario683AB0 reads the authored map's Intro/Brief before
    /// LOADING and ReadScenario. Brief is considered only when the Intro
    /// registry index is -1; a valid Intro with missing bytes does not fall back.
    /// Campaign.CD reaches4790B0/4790E0 at683BC9/683BEE; both stock rows require
    /// media2. The portable installed-archive owner supplies their map bytes.
    /// Native Windows drive prompt/remount limits are recorded beside the
    /// original comparison in tools/input_oracle/campaign_start.md.
    pub(super) fn start_campaign_scenario(
        state: &mut AppState,
        request: crate::app::loading::pump::LoadingRequest,
    ) {
        let movie = (|| -> anyhow::Result<Option<String>> {
            let (Some(assets), Some(rules), Some(config)) = (
                state.process_assets.manager(),
                state.process_assets.native_rules(),
                state.config.game_config(),
            ) else {
                return Ok(None);
            };
            let loaded = crate::map::source::load_map_by_name_or_path_with_assets(
                &config.paths.ra2_dir,
                request.selected_map_file(),
                assets,
            )?;
            let Some(basic) = loaded.map.ini.section("Basic") else {
                return Ok(None);
            };
            let movies = rules.movies();
            let intro = basic.read_movie("Intro", -1, movies);
            let selected = if intro == -1 {
                basic.read_movie("Brief", -1, movies)
            } else {
                intro
            };
            Ok(movies.name(selected).map(str::to_owned))
        })()
        .unwrap_or_else(|error| {
            // ReadScenario retains the authoritative load failure. The
            // optional playback lookup must not install a fallback scenario.
            log::warn!("Campaign Intro/Brief lookup failed: {error:#}");
            None
        });
        state.match_state.input.set_zoom_immediate(1.0);
        if let Some(movie) = movie {
            // StartScenario683AB0 stops the shell theme before Intro/Brief;
            // PlayMovie's pause/resume therefore cannot revive INTRO here.
            state.audio.stop_theme();
            Self::start_fullscreen_movie(
                state,
                &movie,
                crate::app::shell_movies_credits::MovieReturn::CampaignStart(Box::new(request)),
            );
        } else {
            crate::app::loading::pump::begin_loading(state, request);
        }
    }

    /// The hover voice of the emblem in `slot` ([`CampaignMenu::voice`]).
    fn play_campaign_voice(
        process_assets: &ProcessAssets,
        sfx_player: &mut Option<SfxPlayer>,
        menu: &CampaignMenu,
        slot: usize,
    ) {
        let (Some(sfx), Some(catalog)) = (sfx_player, process_assets.audio_catalog()) else {
            return;
        };
        let Some(voice) = menu.voice(slot, process_assets.campaigns()) else {
            return;
        };
        sfx.play_animation_sound_spatial(
            CAMPAIGN_VOICE_OWNER,
            voice,
            crate::audio::sfx::SpatialGain::CENTRED_FULL,
            catalog.sounds(),
        );
    }

    /// Whether the campaign voice still plays (`0x00406130` on `0x00A8F300`).
    pub(crate) fn campaign_voice_playing(sfx_player: &mut Option<SfxPlayer>) -> bool {
        sfx_player
            .as_mut()
            .is_some_and(|sfx| sfx.owner_sound_live(CAMPAIGN_VOICE_OWNER))
    }

    /// The dialog loop's hover voice and the emblem timers while the page
    /// shows. Returns the next wake deadline.
    pub(super) fn poll_campaign(
        frontend: &mut FrontendState,
        process_assets: &ProcessAssets,
        sfx_player: &mut Option<SfxPlayer>,
    ) -> Option<Instant> {
        if crate::app::frontend::shell_transition::shell_slide_running(frontend) {
            return None;
        }
        let now = Instant::now();
        let frame_counts = crate::app::frontend::campaign_shell_render::emblem_frame_counts(
            frontend.campaign_shell.art(),
        );
        let campaign = frontend.campaign_shell.state_mut()?;
        let voice = campaign.take_due_voice(now);
        campaign.advance_emblems(now, frame_counts);
        let deadline = campaign.next_deadline();
        if let Some(slot) = voice {
            Self::play_campaign_voice(process_assets, sfx_player, campaign.menu(), slot);
        }
        deadline
    }
}
