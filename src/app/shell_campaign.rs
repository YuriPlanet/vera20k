//! Campaign selection route: dialog `0x94`, opened from Single Player's New
//! Campaign; Back tears it down and returns to Single Player.

use crate::util::time::Instant;

use crate::app::frontend::frontend_owners::{CampaignShellOwner, MainMenuOwner};
use crate::app::frontend::shell_chrome::ShellChromeOwner;
use crate::app::frontend::shell_layout::{self, ShellLayout};
use crate::app::input::state::MatchInputState;
use crate::app::match_bootstrap::{CampaignLaunchOptions, PreparedCampaignStartup};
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

/// Owner id of the campaign voice handle: a new voice stops the one before it.
const CAMPAIGN_VOICE_OWNER: u64 = 0xFFFF_FFFF_0000_0094;

#[derive(Clone, Copy)]
pub(crate) enum CampaignSelection {
    /// The emblem in this slot.
    Emblem(usize),
    /// A client catalog's row.
    Listed(usize),
    /// The registry index of the campaign Ares's list has selected.
    AresListed(usize),
}

/// High-level action produced by pointer input on the Campaign selection page.
#[derive(Clone, Copy)]
pub(crate) enum CampaignAction {
    Back,
    Select(CampaignSelection),
}

/// Create the Campaign page after destroying the outgoing shell dialog, once an
/// empty campaign array has been read again. Starts the difficulty slider at
/// the saved profile difficulty.
pub(crate) fn open_campaign_page(
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    campaign_shell: &mut CampaignShellOwner,
    dialogs: &mut DialogController,
    shell_rules: &crate::app::shell_rules::ShellRules,
    options_profile: &RetailOptionsProfile,
    process_assets: &mut ProcessAssets,
) {
    super::shell_movies_credits::destroy_current_shell_dialog(chrome, main_menu, dialogs);
    process_assets.refresh_empty_campaigns_if_available();
    let menu = campaign_menu(shell_rules.rules(), process_assets);
    campaign_shell.set_state(Some(CampaignShellState::open(
        options_profile.difficulty(),
        menu,
    )));
    super::shell_movies_credits::show_shell_page(
        chrome,
        dialogs,
        ShellRoute::Campaign,
        CAMPAIGN_DIALOG,
    );
}

/// What the dialog offers: when Ares plays in the front end, what `uimd.ini`'s
/// `[UISettings]` asks for (its campaign list or campaign buttons); otherwise
/// the stock emblems, and under `-ra2` original RA2's emblems.
fn campaign_menu(
    frontend_rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
) -> CampaignMenu {
    use crate::rules::ares_ui_settings::CampaignMenuSettings;
    use crate::ui::campaign_shell::ares_list::AresCampaignList;
    let ares = frontend_rules.is_some_and(crate::rules::ruleset::RuleSet::ares)
        && !crate::util::ra2_launch::enabled()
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

/// Back's teardown has run: free campaign art and reopen Single Player.
pub(crate) fn commit_campaign_back(
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    campaign_shell: &mut CampaignShellOwner,
    dialogs: &mut DialogController,
    repository: &SaveRepository,
) {
    campaign_shell.set_state(None);
    campaign_shell.set_art(None);
    super::shell_main_menu::open_single_player_shell(chrome, main_menu, dialogs, repository);
}

/// Load the dialog's art for the current screen width.
pub(crate) fn ensure_campaign_art(
    renderer: &RendererState,
    campaign_shell: &mut CampaignShellOwner,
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
    campaign_shell.set_art(
        crate::render::main_menu_shell_chrome::build_campaign_shell_art(
            &renderer.gpu,
            &renderer.batch_renderer,
            assets,
            small,
            (base.w as u32, base.h as u32),
            ares,
            shell_layout.wide(),
        ),
    );
    let ready = campaign_shell.art().is_some();
    if !ready {
        log::warn!("Could not prepare campaign art from the registered retail archives");
    }
    ready
}

/// One pointer message (`down`: `None` moves) on the Campaign dialog's nodes:
/// Back, the emblems or Ares's list and Load, and the difficulty slider.
/// Returns their events after playing UI cues.
fn campaign_pointer(
    gpu: &GpuContext,
    chrome: &mut ShellChromeOwner,
    campaign_shell: &mut CampaignShellOwner,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    input: &MatchInputState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    down: Option<bool>,
) -> Vec<PageEvent> {
    let difficulty = campaign_shell.state().map(|c| c.difficulty());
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
        let campaign = campaign_shell.state();
        let menu = campaign.map_or(&stock, CampaignShellState::menu);
        let enabled = campaign.and_then(CampaignShellState::enabled);
        crate::ui::shell::menu_page::sync_nodes(
            controller,
            CAMPAIGN_DIALOG,
            || crate::ui::campaign_shell::nodes(menu),
            |id| layout.control_rect(menu, id),
            enabled.as_slice(),
        );
        if let (Some(root), Some(difficulty)) = (controller.root_in(CAMPAIGN_DIALOG), difficulty) {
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
    let (x, y) = input.cursor_px();
    controller.on_input(crate::app::input::dialog_page::event_at(x, y, down));
    if down.is_none() {
        chrome.status_line_mut().repaint();
    }
    let mut rest = Vec::new();
    let mut sounds = UiSounds::default();
    let events = super::shell_main_menu::shell_page_events(dialogs, &mut sounds, true);
    play_ui_sounds(rules, process_assets.audio_catalog(), sfx_player, sounds);
    for event in events {
        match event {
            PageEvent::Slid { value, .. } => {
                let moved = campaign_shell
                    .state_mut()
                    .is_some_and(|campaign| campaign.set_difficulty(value));
                if moved {
                    play_ui_sounds(
                        rules,
                        process_assets.audio_catalog(),
                        sfx_player,
                        UiSound::GenericClick.into(),
                    );
                }
            }
            PageEvent::Selected(CAMPAIGN_LIST, row) => {
                let selected = campaign_shell
                    .state_mut()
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

/// A move: the slider holding the mouse follows it, and no control sees it
/// then; with no press held, the dialog's hit test animates the emblem under it.
pub(crate) fn handle_campaign_mouse_move(
    gpu: &GpuContext,
    chrome: &mut ShellChromeOwner,
    campaign_shell: &mut CampaignShellOwner,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    input: &MatchInputState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
) {
    campaign_pointer(
        gpu,
        chrome,
        campaign_shell,
        dialogs,
        shell_layout,
        input,
        rules,
        process_assets,
        sfx_player,
        None,
    );
    if campaign_captured(dialogs).is_none() {
        let under = campaign_emblem_hovered(dialogs);
        if let Some(campaign) = campaign_shell.state_mut() {
            campaign.pointer_moved(under, Instant::now());
        }
    }
}

/// A press: an emblem captures it, the slider holds the mouse, Back takes its own.
pub(crate) fn handle_campaign_mouse_down(
    gpu: &GpuContext,
    chrome: &mut ShellChromeOwner,
    campaign_shell: &mut CampaignShellOwner,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    input: &MatchInputState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
) {
    campaign_pointer(
        gpu,
        chrome,
        campaign_shell,
        dialogs,
        shell_layout,
        input,
        rules,
        process_assets,
        sfx_player,
        Some(true),
    );
}

/// Pointer release on the Campaign page; returns a leave action if Back or a
/// campaign was chosen.
#[must_use]
pub(crate) fn handle_campaign_mouse_up(
    gpu: &GpuContext,
    chrome: &mut ShellChromeOwner,
    campaign_shell: &mut CampaignShellOwner,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    input: &MatchInputState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
) -> Option<CampaignAction> {
    let captured = campaign_captured(dialogs);
    let hovered = menu_page::hovered_id(dialogs, CAMPAIGN_DIALOG);
    let events = campaign_pointer(
        gpu,
        chrome,
        campaign_shell,
        dialogs,
        shell_layout,
        input,
        rules,
        process_assets,
        sfx_player,
        Some(false),
    );
    if captured == Some(DIFFICULTY_SLIDER) {
        handle_campaign_mouse_move(
            gpu,
            chrome,
            campaign_shell,
            dialogs,
            shell_layout,
            input,
            rules,
            process_assets,
            sfx_player,
        );
        return None;
    }
    for event in events {
        match event {
            PageEvent::Activated(BACK_BUTTON) => return Some(CampaignAction::Back),
            PageEvent::Activated(LOAD_BUTTON) => {
                return selected_mission(dialogs, campaign_shell, process_assets)
                    .map(CampaignAction::Select);
            }
            PageEvent::Activated(id) => {
                if let Some(slot) = emblem_slot(id) {
                    if let Some(campaign) = campaign_shell.state_mut() {
                        campaign.select();
                    }
                    return Some(CampaignAction::Select(CampaignSelection::Emblem(slot)));
                }
            }
            _ => {}
        }
    }
    let emblem_capture = captured.and_then(emblem_slot).is_some();
    let over_child = matches!(hovered, Some(BACK_BUTTON | DIFFICULTY_SLIDER));
    if emblem_capture || (captured != Some(BACK_BUTTON) && !over_child) {
        let under = hovered.and_then(emblem_slot);
        if let Some(campaign) = campaign_shell.state_mut() {
            campaign.pointer_up(under, Instant::now());
        }
    }
    None
}

/// The selected row's campaign: a catalog's enabled row, or what Ares's list
/// holds for it.
pub(crate) fn selected_mission(
    dialogs: &DialogController,
    campaign_shell: &CampaignShellOwner,
    process_assets: &ProcessAssets,
) -> Option<CampaignSelection> {
    let row = family_list_selected(dialogs, CAMPAIGN_DIALOG)?;
    if let Some(rows) = process_assets.client_campaigns() {
        return rows
            .get(row)
            .is_some_and(|row| row.enabled)
            .then_some(CampaignSelection::Listed(row));
    }
    campaign_shell
        .state()
        .and_then(|campaign| campaign.menu().list()?.campaign(row))
        .map(CampaignSelection::AresListed)
}

#[must_use]
pub(crate) fn campaign_catalog_key(
    gpu: &GpuContext,
    shell_layout: &ShellLayout,
    campaign_shell: &mut CampaignShellOwner,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    key: Key,
) -> Option<CampaignSelection> {
    let rows = process_assets.client_campaigns()?;
    let campaign = campaign_shell.state_mut()?;
    catalog::sync(
        dialogs,
        &shell_layout::campaign_catalog_layout(gpu, shell_layout.wide()),
        rows,
        campaign.difficulty(),
    );
    match key {
        Key::Enter => selected_mission(dialogs, campaign_shell, process_assets),
        Key::Left | Key::Right => {
            if family_list_selected(dialogs, CAMPAIGN_DIALOG)
                .and_then(|i| rows.get(i))
                .is_some_and(|row| !row.no_difficulty)
            {
                let step = if key == Key::Left { -1 } else { 1 };
                campaign.set_difficulty(campaign.difficulty() + step);
            }
            None
        }
        _ => {
            catalog::navigate(dialogs, key);
            None
        }
    }
}

pub(crate) fn campaign_catalog_wheel(dialogs: &mut DialogController, lines: f32) {
    if let Some(node) = find_family_list(dialogs, CAMPAIGN_DIALOG) {
        let now = dialogs.now();
        dialogs
            .gui_mut()
            .wheel_list(node, (lines * 3.0) as i32, now);
        dialogs.gui_mut().drain_events();
    }
}

/// A press is no longer held (the window lost focus): release the slider.
pub(crate) fn release_campaign_slider(controller: &mut DialogController) {
    if campaign_captured(controller) == Some(DIFFICULTY_SLIDER) {
        controller.gui_mut().cancel_pointer();
    }
}

/// Record the selected difficulty, rearm initial campaign save (except Ares's
/// Load), and play the queued emblem voice if any. Returns `true` when the
/// selection is active and should proceed into its leave slide.
pub(crate) fn prepare_campaign_selection(
    campaign_shell: &mut CampaignShellOwner,
    persistence: &mut crate::app::persistence::PersistenceState,
    settings: &mut RetailOptionsProfile,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    selection: CampaignSelection,
) -> bool {
    let Some(campaign) = campaign_shell.state_mut() else {
        return false;
    };
    let difficulty = campaign.difficulty();
    let loaded = matches!(selection, CampaignSelection::AresListed(_));
    let voice = campaign.take_selection_voice().filter(|_| !loaded);
    if !loaded {
        persistence.arm_initial_campaign_save();
    }
    settings.choose_difficulty(difficulty);
    if let Some(slot) = voice {
        play_campaign_voice(process_assets, sfx_player, campaign.menu(), slot);
    }
    true
}

/// Prepare startup metadata for the chosen campaign selection.
pub(crate) fn prepare_campaign_startup(
    campaign_shell: &CampaignShellOwner,
    process_assets: &ProcessAssets,
    settings: &RetailOptionsProfile,
    selection: CampaignSelection,
) -> Option<PreparedCampaignStartup> {
    let mut clock = crate::app::match_bootstrap::OrdinaryMatchSeedClock;
    process_assets.campaigns().and_then(|campaigns| {
        let (index, difficulty, options) = match selection {
            CampaignSelection::Emblem(slot) => (
                campaigns.find_index(campaign_shell.state()?.menu().campaign(slot)?.battle)?,
                settings.difficulty(),
                None,
            ),
            CampaignSelection::AresListed(index) => (index, settings.difficulty(), None),
            CampaignSelection::Listed(index) => {
                let row = process_assets.client_campaigns()?.get(index)?;
                (
                    index,
                    if row.no_difficulty {
                        1
                    } else {
                        settings.difficulty()
                    },
                    Some(CampaignLaunchOptions {
                        game_speed: i32::from(crate::sim::game_options::clamp_game_speed(
                            settings.game_speed(),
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
    })
}

/// The hover voice of the emblem in `slot`.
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

/// Whether the campaign voice still plays.
pub(crate) fn campaign_voice_playing(sfx_player: &mut Option<SfxPlayer>) -> bool {
    sfx_player
        .as_mut()
        .is_some_and(|sfx| sfx.owner_sound_live(CAMPAIGN_VOICE_OWNER))
}

/// Advance the dialog loop's hover voice and emblem timers while the page
/// shows. Returns the next wake deadline.
pub(crate) fn poll_campaign(
    campaign_shell: &mut CampaignShellOwner,
    slide_running: bool,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
) -> Option<Instant> {
    if slide_running {
        return None;
    }
    let now = Instant::now();
    let frame_counts =
        crate::app::frontend::campaign_shell_render::emblem_frame_counts(campaign_shell.art());
    let campaign = campaign_shell.state_mut()?;
    let voice = campaign.take_due_voice(now);
    campaign.advance_emblems(now, frame_counts);
    let deadline = campaign.next_deadline();
    if let Some(slot) = voice {
        play_campaign_voice(process_assets, sfx_player, campaign.menu(), slot);
    }
    deadline
}
