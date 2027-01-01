use winit::keyboard::{KeyCode, PhysicalKey};

use crate::app::PlatformState;
use crate::app::frontend::frontend_owners::{MainMenuOwner, SkirmishAuxOwner};
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_chrome::ShellChromeOwner;
use crate::app::frontend::shell_layout::{choose_map_layout, shell_box_parts_at, skirmish_layout};
use crate::app::frontend::skirmish_session::MultiplayerShellRuntime;
use crate::app::input::state::MatchInputState;
use crate::app::maps::Maps;
use crate::app::match_runtime::session::{MatchSession, SessionMode};
use crate::app::persistence::SaveRepository;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::scenario_catalog::ScenarioCatalog;
use crate::app::shell_route::ShellRoute;
use crate::app::strings::Strings;
use crate::app::ui_sound::{UiSound, UiSounds};
use crate::map::rmg::saved_seeds::SavedSeedFile;
use crate::render::bit_font::BitFont;
use crate::skirmish_launch::SkirmishLaunchSession;
use crate::skirmish_modes::MpModeClass;
use crate::ui::game_screen::GameScreen;
use crate::ui::shell::controller::DialogController;
use crate::ui::skirmish_shell::page::Pointer;
use crate::ui::skirmish_shell::{
    ChooseMapModalButton, ChooseMapModalState, ChooseMapPromptKind, ChooseMapSelection,
    SkirmishShellAction, SkirmishShellState,
};
use crate::util::config::GameConfig;
use crate::util::time::Instant;

/// Skirmish's validation box (`0xCE`).
const VALIDATION_BOX: crate::ui::shell::descriptor::DialogResourceId =
    crate::ui::shell::descriptor::DialogResourceId(0x00CE);

/// Slide-out or host effect requested by Choose Map.
pub enum ChooseMapLeave {
    /// Slide Choose Map out, open Random Map, and load/generate the saved seed.
    UseSavedSeed(SavedSeedFile),
    /// Apply the exact campaign and mission together after the picker closes.
    UseMission(crate::ui::skirmish_shell::map_browser::MissionPick),
    /// Slide Choose Map out and commit the selection stored in `modal.use_selection`.
    UseSelection,
    /// Finish an already closed editor after its room confirms or declines.
    FinishGeneration { accept: bool },
    /// Slide Choose Map out and close it without changing selection.
    Cancel,
    /// Slide Choose Map out and open the Random Map setup modal.
    CreateRandomMap,
}

/// Slide-out or host effect requested by the Skirmish page.
pub enum SkirmishLeave {
    /// Slide Skirmish out and start the packed skirmish session.
    Start(SkirmishLaunchSession),
    /// Slide Skirmish out and return to Single Player.
    Back,
    /// Slide Skirmish out and open Choose Map.
    ChooseMap,
    /// Immediately toggle the wide Skirmish preview layout.
    SwitchLayout,
    /// Switch the active Play Profile live from the Skirmish Profile dropdown.
    SwitchProfile(String),
    /// Open the Play Profiles page directly (returning to Skirmish on Back).
    OpenPlayProfiles,
    /// Select or turn off the local co-pilot from the Skirmish Co-pilot dropdown
    /// (empty string turns it off).
    SelectCopilot(CopilotPick),
}

pub enum CopilotPick {
    File(String),
    /// The file and the permission to give orders, the player having agreed
    /// to both.
    Use(String),
    ToggleAutomation,
}

impl CopilotPick {
    /// Reinstalling a manually removed file can revive a saved selection.
    /// Declining that file must leave it off, without changing another pick.
    pub fn after_download(file: String, agreed: bool, selected: &str) -> Option<Self> {
        if agreed {
            Some(Self::Use(file))
        } else if file.eq_ignore_ascii_case(selected) {
            Some(Self::File(String::new()))
        } else {
            None
        }
    }
}

/// Sync the Skirmish setup Co-pilot dropdown with installed modules and the active selection.
pub fn refresh_skirmish_copilots(
    config: &crate::app::config::Config,
    skirmish_shell: &mut SkirmishShellState,
    settings: &RetailOptionsProfile,
) {
    let copilots = config
        .game_config()
        .map(|cfg| crate::bot_files::list_wasm_files_in_dirs(&cfg.paths.copilots_dirs()))
        .unwrap_or_default();
    skirmish_shell.set_copilots(
        copilots,
        settings.copilot().to_owned(),
        settings.automation_allowed(),
    );
}

/// Apply a Co-pilot pick from the Skirmish setup dropdown, persisting `VERA.INI`,
/// keeping module selection separate from permission to issue orders.
pub fn select_copilot_from_skirmish(
    window: &crate::app::state::PlatformWindow,
    config: &crate::app::config::Config,
    skirmish_shell: &mut SkirmishShellState,
    process_assets: &mut ProcessAssets,
    settings: &mut RetailOptionsProfile,
    pick: CopilotPick,
) {
    let settings_dir = config
        .game_config()
        .map(|cfg| cfg.paths.settings_dir());
    let installed_copilots = config
        .game_config()
        .map(|cfg| crate::bot_files::list_wasm_files_in_dirs(&cfg.paths.copilots_dirs()))
        .unwrap_or_default();
    let forked_name = apply_skirmish_copilot_selection(
        settings_dir,
        config.active_mod_profile(),
        &installed_copilots,
        skirmish_shell,
        process_assets,
        settings,
        pick,
    );
    if settings_dir.is_none() {
        crate::app::persistence::options::persist_options_profile(config, settings);
    }
    if let Some(name) = forked_name {
        let notice = crate::i18n::tr_fill("VERA:ProfileNoticeCloned", &[("name", &name)]);
        skirmish_shell.statics_mut().hover(&notice, Instant::now());
    }
    window.request_redraw();
}

fn apply_skirmish_copilot_selection(
    settings_dir: Option<&std::path::Path>,
    mod_ctx: Option<&crate::util::play_profiles::ActiveModProfile>,
    installed_copilots: &[String],
    skirmish_shell: &mut SkirmishShellState,
    process_assets: &mut ProcessAssets,
    settings: &mut RetailOptionsProfile,
    pick: CopilotPick,
) -> Option<String> {
    let before_settings = settings.clone();
    let session = *skirmish_shell.session();
    match pick {
        CopilotPick::File(file) => settings.choose_copilot(file),
        CopilotPick::Use(file) => {
            // The file may have disappeared while the install question was open.
            if !installed_copilots.iter().any(|name| name.eq_ignore_ascii_case(&file)) {
                return None;
            }
            settings.choose_copilot(file);
            settings.set_automation_allowed(true);
            process_assets.set_automation_allowed(true);
        }
        CopilotPick::ToggleAutomation => {
            let allowed = !settings.automation_allowed();
            settings.set_automation_allowed(allowed);
            process_assets.set_automation_allowed(allowed);
        }
    }
    let automation_changed = settings.automation_allowed() != before_settings.automation_allowed();
    let forked_name = if automation_changed {
        settings_dir.and_then(|dir| {
            crate::app::persistence::play_profiles::sync_skirmish_game_options_into_active_profile(
                dir,
                mod_ctx,
                &before_settings,
                &session,
                settings,
                &session,
            )
        })
    } else {
        None
    };
    if let Some(dir) = settings_dir
        && let Err(error) = crate::app::persistence::play_profiles::commit_options_and_skirmish(
            dir,
            settings,
            &session,
        )
    {
        log::warn!("Failed to persist Skirmish Co-pilot selection to VERA.INI: {error}");
    }
    crate::app::persistence::play_profiles::refresh_skirmish_profile_choices(
        settings_dir,
        mod_ctx,
        skirmish_shell,
        settings,
    );
    skirmish_shell.set_copilots(
        installed_copilots.to_vec(),
        settings.copilot().to_owned(),
        settings.automation_allowed(),
    );
    forked_name
}

/// Ensure the Skirmish shell chrome texture atlas matches the active profile.
pub fn ensure_skirmish_shell_chrome(
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    process_assets: &ProcessAssets,
    options_profile: &RetailOptionsProfile,
) -> bool {
    let yr_original_style = options_profile.plays_yr_original_style();
    // VERA: the wide pages' art comes and goes with `[VERA] WideMainMenu=`.
    let wide = options_profile.wide_main_menu();
    // Ares' country flags join the atlas when Ares.dll is loaded.
    let extra_flags = process_assets
        .native_rules()
        .filter(|_| process_assets.reads_ares_way())
        .map(|rules| rules.country_flag_files())
        .unwrap_or_default();
    if shell_art.skirmish_chrome().is_some_and(|atlas| {
        atlas.yr_original_style == yr_original_style
            && atlas.wide == wide
            && crate::render::skirmish_shell_chrome::same_country_flag_files(
                &atlas.country_flag_files,
                &extra_flags,
            )
    }) {
        return true;
    }

    // Drop a stale derived atlas before trying to build the requested
    // style. A failed rebuild must not keep painting the old profile.
    shell_art.drop_skirmish_chrome();
    let Some(assets) = process_assets.manager() else {
        log::warn!(
            "Could not prepare Skirmish shell chrome: process asset manager is unavailable"
        );
        return false;
    };

    // The player's pictures sit beside VERA.INI.
    let config = wide
        .then(|| crate::util::config::GameConfig::load().ok())
        .flatten();
    let started = Instant::now();
    let ready = shell_art.build_skirmish_chrome(
        renderer,
        assets,
        yr_original_style,
        &extra_flags,
        wide,
        config.as_ref().map(|config| config.paths.settings_dir()),
    );
    if ready {
        log::info!(
            "Skirmish shell chrome built in {:.0} ms",
            started.elapsed().as_secs_f64() * 1e3
        );
    } else {
        log::warn!(
            "Could not prepare Skirmish shell chrome from the registered retail archives"
        );
    }
    ready
}

fn chooser(skirmish_shell: &mut SkirmishShellState) -> Option<&mut ChooseMapModalState> {
    skirmish_shell.choose_map_modal_mut()
}

/// Build Choose Map's cooperative campaign rows when `mode_id` is Cooperative
/// and a network setup dialog is open.
pub fn cooperative_chooser_rows(
    runtime: &mut MultiplayerShellRuntime,
    maps: &Maps,
    session: &MatchSession,
    strings: &Strings,
    setup_open: bool,
    mode_id: i32,
    records: &[usize],
    clicked: bool,
) -> Option<Vec<(usize, String)>> {
    let is_coop = crate::skirmish_modes::mode_by_id(maps.modes(), mode_id)
        .is_some_and(|mode| mode.class == MpModeClass::Cooperative);
    if !is_coop || !setup_open {
        return None;
    }
    let mut nodes: Vec<String> = Vec::new();
    if let Some(launch) = session.network_setup() {
        nodes.push(launch.local_player().name.clone());
        nodes.extend(
            launch
                .humans
                .iter()
                .enumerate()
                .filter(|(index, _)| *index != launch.local_player_index)
                .map(|(_, human)| human.name.clone()),
        );
    }
    let node_refs: Vec<&str> = nodes.iter().map(String::as_str).collect();
    let files: Vec<(usize, String)> = records
        .iter()
        .filter_map(|&index| {
            let record = maps.catalog().records().get(index)?;
            Some((index, record.file_name.clone()))
        })
        .collect();
    let file_refs: Vec<(usize, &str)> = files
        .iter()
        .map(|(index, file)| (*index, file.as_str()))
        .collect();
    let save = runtime.cooperative_save();
    let rows = {
        let parts = runtime.cooperative_parts();
        if clicked {
            parts.progress.rebuild_reserves(parts.registry, parts.rng);
        }
        parts
            .progress
            .chooser_rows(parts.registry, parts.rng, &node_refs, &file_refs, save.as_ref())
    };
    Some(
        rows.into_iter()
            .map(|row| {
                let Some(campaign) = row.campaign else {
                    return (
                        row.record,
                        strings.label("TXT_COOP_USE_SAVE", "TXT_COOP_USE_SAVE"),
                    );
                };
                let key = runtime
                    .cooperative_campaign_name(campaign)
                    .unwrap_or_default()
                    .to_owned();
                let name = strings.label(&key, &key);
                (row.record, format!("{}. {}", campaign + 1, name))
            })
            .collect(),
    )
}

/// Start cells of shell map `map` by start index.
pub fn map_start_cells(
    skirmish_aux: &SkirmishAuxOwner,
    maps: &Maps,
    map: usize,
) -> Vec<(i32, i32)> {
    let Some(entry) = maps.catalog().shell_maps().get(map) else {
        return Vec::new();
    };
    if crate::app::frontend::skirmish_shell_render::is_random_map_sentinel_entry(entry) {
        let header = skirmish_aux.random_map_retention().generated_header();
        let count = usize::try_from(header.count).unwrap_or(0);
        return header
            .cells
            .iter()
            .take(count)
            .map(|&(x, y)| (i32::from(x), i32::from(y)))
            .collect();
    }
    // The Start column names a start by waypoint index, so only the leading
    // unbroken run 0, 1, 2... can be given out by position.
    entry
        .multiplayer_start_waypoints
        .iter()
        .enumerate()
        .take_while(|(position, waypoint)| waypoint.index as usize == *position)
        .map(|(_, waypoint)| (i32::from(waypoint.rx), i32::from(waypoint.ry)))
        .collect()
}

/// Ground drive distances between shell map `map`'s `starts`, by start index.
pub fn map_drive_distances(
    game_config: Option<&GameConfig>,
    scenario_catalog: &ScenarioCatalog,
    process_assets: &mut ProcessAssets,
    map: usize,
    starts: &[(i32, i32)],
) -> Option<Vec<Vec<Option<u32>>>> {
    let entry = scenario_catalog.shell_maps().get(map)?;
    if crate::app::frontend::skirmish_shell_render::is_random_map_sentinel_entry(entry) {
        return None;
    }
    let file_name = entry.file_name.clone();
    let cells = starts
        .iter()
        .map(|&(x, y)| Some((u16::try_from(x).ok()?, u16::try_from(y).ok()?)))
        .collect::<Option<Vec<_>>>()?;
    let ra2_dir = game_config?.paths.ra2_dir.clone();
    let (assets, rules, _) = process_assets.manager_and_rules_with_tile_cache();
    let (assets, rules) = (assets?, rules?);
    let map = match crate::map::source::load_map_by_name_or_path_with_assets(
        &ra2_dir, &file_name, assets,
    ) {
        Ok(loaded) => loaded.map,
        Err(error) => {
            log::warn!("Team Starts measures straight lines: map {file_name}: {error}");
            return None;
        }
    };
    let Ok(Some(theater)) =
        crate::map::theater::load_scenario_theater(assets, &map.header.theater, &map.ini, false)
    else {
        log::warn!(
            "Team Starts measures straight lines: theater {} unavailable",
            map.header.theater
        );
        return None;
    };
    Some(
        crate::sim::pathfinding::drive_distance::map_drive_distances(
            &map,
            &theater,
            assets,
            rules.selected_rules_root(),
            rules.fixed_art(),
            &cells,
        ),
    )
}

/// The Choose Map search line takes keys only while its page is active.
/// Its visible rectangle also anchors the platform's IME candidate UI.
pub fn choose_map_search_ime_rect(
    platform: &PlatformState,
    renderer: &RendererState,
    chrome: &ShellChromeOwner,
    skirmish_shell: &SkirmishShellState,
    on_choose_map_screen: bool,
) -> Option<crate::ui::shell::geom::RectPx> {
    if !on_choose_map_screen {
        return None;
    }
    let modal = skirmish_shell
        .choose_map_modal()
        .filter(|modal| modal.message_box.is_none() && !modal.is_hidden())?;
    let layout = choose_map_layout(renderer, chrome.screen(), chrome.shell_route(), skirmish_shell);
    Some(
        crate::app::frontend::skirmish_shell_render::choose_map_search_ime_area(
            &platform.ime,
            &renderer.bit_font,
            &layout,
            &modal.search,
        ),
    )
}

/// Apply committed input-method text to Choose Map's search line; control
/// characters are dropped.
pub fn choose_map_search_text(
    platform: &PlatformState,
    renderer: &RendererState,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    dialogs: &mut DialogController,
    maps: &Maps,
    on_choose_map_screen: bool,
    text: &str,
) -> bool {
    let text = text.chars().filter(|ch| !ch.is_control()).collect();
    choose_map_search_input(
        platform,
        renderer,
        chrome,
        skirmish_shell,
        dialogs,
        maps,
        on_choose_map_screen,
        vera20k_gui::InputEvent::Text(text),
    )
}

/// Typed text or edit keys for the search line of a Choose Map that takes keys;
/// false when none does.
pub fn choose_map_search_input(
    platform: &PlatformState,
    renderer: &RendererState,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    dialogs: &mut DialogController,
    maps: &Maps,
    on_choose_map_screen: bool,
    event: vera20k_gui::InputEvent,
) -> bool {
    if choose_map_search_ime_rect(
        platform,
        renderer,
        chrome,
        skirmish_shell,
        on_choose_map_screen,
    )
    .is_none()
    {
        return false;
    }
    let layout = choose_map_layout(renderer, chrome.screen(), chrome.shell_route(), skirmish_shell);
    let Some(modal) = skirmish_shell.choose_map_modal_mut() else {
        return false;
    };
    crate::ui::skirmish_shell::choose_map_page::search_input(
        dialogs,
        modal,
        &layout,
        (maps.modes(), maps.catalog().records()),
        event,
        &|text| renderer.bit_font.text_width(text),
    );
    platform.window.request_redraw();
    true
}

/// Focus Choose Map's search box and select all of its text.
pub fn choose_map_search_select_all(
    platform: &PlatformState,
    renderer: &RendererState,
    chrome: &ShellChromeOwner,
    skirmish_shell: &SkirmishShellState,
    dialogs: &mut DialogController,
    on_choose_map_screen: bool,
) -> bool {
    if choose_map_search_ime_rect(
        platform,
        renderer,
        chrome,
        skirmish_shell,
        on_choose_map_screen,
    )
    .is_none()
    {
        return false;
    }
    let layout = choose_map_layout(renderer, chrome.screen(), chrome.shell_route(), skirmish_shell);
    let Some(modal) = skirmish_shell.choose_map_modal() else {
        return false;
    };
    crate::ui::skirmish_shell::choose_map_page::select_all_search(
        dialogs,
        modal,
        &layout,
        &|text| renderer.bit_font.text_width(text),
    );
    platform.window.request_redraw();
    true
}

/// The page selected another map: the random-map retention follows it
/// and the preview is drawn again.
pub fn note_selected_shell_map(
    shell_art: &mut ShellArt,
    skirmish_aux: &mut SkirmishAuxOwner,
    file_name: &str,
) {
    skirmish_aux.random_map_retention_mut().select_map(file_name);
    shell_art.clear_map_preview();
}

/// Pack and close the Skirmish shell transaction before sliding Back out.
pub fn prepare_skirmish_back(
    skirmish_shell: &SkirmishShellState,
    runtime: &mut MultiplayerShellRuntime,
    maps: &Maps,
) {
    note_skirmish_scenario(skirmish_shell, runtime, maps);
    match crate::ui::skirmish_shell::pack_launch_session_without_start_validation(
        skirmish_shell,
        maps.catalog().shell_maps(),
        maps.modes(),
    ) {
        Ok(raw_session) => {
            if let Err(err) = runtime.close_shell_transaction(
                skirmish_shell,
                maps.catalog().shell_maps(),
                maps.modes(),
                &raw_session,
            ) {
                log::error!("Could not complete Cooperative Back randomization: {err}");
            }
        }
        Err(err) => {
            log::warn!("Could not pack raw Skirmish Back session: {err:?}");
        }
    }
}

/// Skirmish Back after the teardown slide: persist session fields, tear down
/// Skirmish, and reopen Single Player.
pub fn commit_skirmish_back(
    shell_art: &mut ShellArt,
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    skirmish_shell: &mut SkirmishShellState,
    runtime: &mut MultiplayerShellRuntime,
    dialogs: &mut DialogController,
    repository: &SaveRepository,
) {
    runtime.persist_snapshot();
    teardown_skirmish_shell(shell_art, chrome, skirmish_shell, dialogs);
    super::shell_main_menu::open_single_player_shell(chrome, main_menu, dialogs, repository);
}

/// Close the Skirmish page and its sub-modals, clearing map preview and player
/// name edit focus.
pub fn teardown_skirmish_shell(
    shell_art: &mut ShellArt,
    chrome: &mut ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    dialogs: &mut DialogController,
) {
    chrome.set_shell_route(ShellRoute::MainMenu);
    chrome.set_first_paint_slide(None);
    skirmish_shell.set_choose_map_modal(None);
    skirmish_shell.set_validation_modal(None);
    skirmish_shell.set_game_options(None);
    skirmish_shell.set_random_map_setup_modal(None);
    skirmish_shell.set_setups_browser(None);
    blur_player_name(dialogs);
    shell_art.clear_map_preview();
}

/// Handle a Skirmish page button action; returns any slide-out or host effect.
#[must_use]
pub fn handle_skirmish_shell_action(
    window: &crate::app::state::PlatformWindow,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    runtime: &mut MultiplayerShellRuntime,
    dialogs: &mut DialogController,
    maps: &Maps,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
    action: SkirmishShellAction,
) -> Option<SkirmishLeave> {
    match action {
        SkirmishShellAction::StartGame => start_game_from_shell(
            window,
            skirmish_shell,
            runtime,
            dialogs,
            maps,
            shell_rules,
            strings,
            options_profile,
        )
        .map(SkirmishLeave::Start),
        SkirmishShellAction::BackOrExit => {
            prepare_skirmish_back(skirmish_shell, runtime, maps);
            Some(SkirmishLeave::Back)
        }
        SkirmishShellAction::ChooseMap => Some(SkirmishLeave::ChooseMap),
        SkirmishShellAction::GameOptions => {
            open_skirmish_game_options(
                window,
                config,
                skirmish_shell,
                process_assets,
                options_profile,
            );
            None
        }
        SkirmishShellAction::Setups => {
            super::shell_skirmish_setups::open_skirmish_setups(
                renderer,
                chrome,
                skirmish_shell,
                runtime,
                dialogs,
                maps,
                strings,
            );
            None
        }
        SkirmishShellAction::SwitchLayout => Some(SkirmishLeave::SwitchLayout),
        SkirmishShellAction::None => None,
    }
}

/// Toggle the wide Skirmish map preview layout and persist it to VERA.INI.
pub fn switch_skirmish_layout(
    window: &crate::app::state::PlatformWindow,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    maps: &Maps,
    settings: &mut RetailOptionsProfile,
) {
    settings.switch_skirmish_layout();
    crate::app::persistence::options::persist_options_profile(config, settings);
    crate::app::frontend::shell_layout::sync_skirmish_wide(
        renderer,
        chrome.screen(),
        chrome.shell_route(),
        skirmish_shell,
        maps,
        settings,
    );
    window.request_redraw();
}

/// Open VERA's Game Options box over Skirmish.
fn open_skirmish_game_options(
    window: &crate::app::state::PlatformWindow,
    config: &crate::app::config::Config,
    skirmish_shell: &mut SkirmishShellState,
    process_assets: &ProcessAssets,
    options_profile: &RetailOptionsProfile,
) {
    use crate::ui::skirmish_shell::game_options::{GameOptionsBox, MatchRules};
    use crate::ui::skirmish_shell::superweapons::SuperweaponPage;
    let rules = MatchRules {
        superweapon_limit: options_profile.superweapon_limit(),
        production_queue_limit: options_profile.production_queue_limit(),
        terrain_deformation: options_profile.terrain_deformation(),
        fix_original_bugs: options_profile.fix_original_bugs(),
        unit_rebalance: options_profile.unit_rebalance(),
        dropship_loadout: options_profile.dropship_loadout(),
        retail_pathfinding: options_profile.retail_pathfinding(),
        skirmish_cheats: options_profile.skirmish_cheats(),
        viewer_gifts: options_profile.viewer_gifts_option(),
        building_production_queue: options_profile.building_production_queue(),
        auto_repair: options_profile.auto_repair(),
        crate_maximum: options_profile.crate_maximum(),
        crate_minimum: options_profile.crate_minimum(),
        crate_regen_minutes: options_profile.crate_regen_minutes(),
        tiberium_value_percent: options_profile.tiberium_value_percent(),
        tiberium_growth_percent: options_profile.tiberium_growth_percent(),
        session: *skirmish_shell.session(),
        short_game: skirmish_shell.short_game(),
    };
    let settings_dir = config
        .game_config()
        .map(|cfg| cfg.paths.settings_dir());
    let visible = crate::app::persistence::play_profiles::visible_skirmish_controls(
        settings_dir,
        config.active_mod_profile(),
        options_profile,
        skirmish_shell.session(),
    );
    let entries = process_assets.superweapon_entries();
    let superweapons = (!entries.is_empty()).then(|| {
        SuperweaponPage::new(
            &entries,
            options_profile.superweapon_limits(),
            rules.superweapon_limit,
        )
    });
    skirmish_shell.set_game_options(Some(GameOptionsBox::with_visible_and_superweapons(
        rules,
        visible,
        superweapons,
    )));
    window.request_redraw();
}

/// Close the Game Options box and persist its rules to the profile and VERA.INI.
pub fn close_skirmish_game_options(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    skirmish_shell: &mut SkirmishShellState,
    dialogs: &mut DialogController,
    process_assets: &mut ProcessAssets,
    settings: &mut RetailOptionsProfile,
) {
    let Some(open) = skirmish_shell.game_options_slot_mut().take() else {
        return;
    };
    if dialogs.top_id() == Some(crate::ui::skirmish_shell::game_options::DIALOG) {
        dialogs.pop();
    }
    let before_settings = settings.clone();
    let before_session = *skirmish_shell.session();
    let rules = open.rules;
    skirmish_shell.set_session(rules.session);
    skirmish_shell.set_short_game(rules.short_game);
    let shared_rules_changed = (
        settings.superweapon_limit(),
        settings.production_queue_limit(),
        settings.terrain_deformation(),
        settings.fix_original_bugs(),
        settings.unit_rebalance(),
        settings.dropship_loadout(),
        settings.retail_pathfinding(),
        settings.building_production_queue(),
    ) != (
        rules.superweapon_limit,
        rules.production_queue_limit,
        rules.terrain_deformation,
        rules.fix_original_bugs,
        rules.unit_rebalance,
        rules.dropship_loadout,
        rules.retail_pathfinding,
        rules.building_production_queue,
    ) || (
        settings.crate_maximum(),
        settings.crate_minimum(),
        settings.crate_regen_minutes(),
        settings.tiberium_value_percent(),
        settings.tiberium_growth_percent(),
    ) != (
        rules.crate_maximum,
        rules.crate_minimum,
        rules.crate_regen_minutes,
        rules.tiberium_value_percent,
        rules.tiberium_growth_percent,
    );
    let mut changed = shared_rules_changed
        || settings.skirmish_cheats() != rules.skirmish_cheats
        || settings.auto_repair() != rules.auto_repair;
    settings.keep_skirmish_rules(
        rules.superweapon_limit,
        rules.terrain_deformation,
        rules.fix_original_bugs,
        rules.retail_pathfinding,
        rules.skirmish_cheats,
    );
    if let Some(enabled) = rules.viewer_gifts {
        changed |= settings.viewer_gifts() != enabled;
        settings.set_viewer_gifts(enabled);
    }
    settings.set_unit_rebalance(rules.unit_rebalance);
    settings.set_dropship_loadout(rules.dropship_loadout);
    settings.set_production_queue_limit(rules.production_queue_limit);
    settings.set_crate_and_tiberium_settings(
        rules.crate_maximum,
        rules.crate_minimum,
        rules.crate_regen_minutes,
        rules.tiberium_value_percent,
        rules.tiberium_growth_percent,
    );
    settings.set_skirmish_rule_switches(rules.building_production_queue, rules.auto_repair);
    if shared_rules_changed {
        process_assets.set_superweapon_limit(i32::from(rules.superweapon_limit));
        process_assets.set_terrain_deformation(rules.terrain_deformation);
        process_assets.set_fix_original_bugs(rules.fix_original_bugs);
        process_assets.set_unit_rebalance(rules.unit_rebalance);
        process_assets.set_dropship_loadout(rules.dropship_loadout);
        process_assets.set_production_queue_limit(rules.production_queue_limit);
        process_assets.set_crate_and_tiberium_settings(
            rules.crate_maximum,
            rules.crate_minimum,
            rules.crate_regen_minutes,
            rules.tiberium_value_percent,
            rules.tiberium_growth_percent,
        );
        process_assets.set_retail_pathfinding(rules.retail_pathfinding);
        process_assets.set_building_production_queue(rules.building_production_queue);
    }
    if let Some(superweapons) = open.superweapons()
        && superweapons.is_dirty()
    {
        let mut merged = settings.superweapon_limits().clone();
        superweapons.apply_to(&mut merged);
        if *settings.superweapon_limits() != merged {
            settings.set_superweapon_limits(merged.clone());
            process_assets.set_superweapon_limits(&merged);
            changed = true;
        }
    }
    let forked_name = config
        .game_config()
        .map(|cfg| cfg.paths.settings_dir())
        .and_then(|settings_dir| {
            crate::app::persistence::play_profiles::sync_skirmish_game_options_into_active_profile(
                settings_dir,
                config.active_mod_profile(),
                &before_settings,
                &before_session,
                settings,
                &rules.session,
            )
        });
    let session_changed = rules.session != before_session;
    if (changed || session_changed || forked_name.is_some())
        && let Some(cfg) = config.game_config()
        && let Err(error) = crate::app::persistence::play_profiles::commit_options_and_skirmish(
            cfg.paths.settings_dir(),
            settings,
            &rules.session,
        )
    {
        log::warn!("Failed to persist Skirmish Game Options to VERA.INI: {error}");
    }
    crate::app::persistence::play_profiles::refresh_skirmish_profile_choices(
        config.game_config().map(|cfg| cfg.paths.settings_dir()),
        config.active_mod_profile(),
        skirmish_shell,
        settings,
    );
    if let Some(name) = forked_name {
        let notice = crate::i18n::tr_fill("VERA:ProfileNoticeCloned", &[("name", &name)]);
        skirmish_shell.statics_mut().hover(&notice, Instant::now());
    } else {
        skirmish_shell.statics_mut().hover("", Instant::now());
    }
    platform.window.request_redraw();
}

/// Handle a fresh Enter, Escape, or page-turn key over the Game Options box.
pub fn skirmish_game_options_key(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    dialogs: &mut DialogController,
    maps: &Maps,
    process_assets: &mut ProcessAssets,
    settings: &mut RetailOptionsProfile,
    key: vera20k_gui::Key,
) {
    use crate::ui::skirmish_shell::game_options;
    let page = skirmish_layout(renderer, chrome.screen(), skirmish_shell, maps);
    let close = game_options::key(
        dialogs,
        skirmish_shell,
        &game_options::GameOptionsLayout::over(&page),
        key,
    );
    if close {
        close_skirmish_game_options(
            platform,
            config,
            skirmish_shell,
            dialogs,
            process_assets,
            settings,
        );
    } else {
        platform.window.request_redraw();
    }
}

pub fn route_game_options_mouse(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &ShellArt,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    dialogs: &mut DialogController,
    maps: &Maps,
    input: &MatchInputState,
    process_assets: &mut ProcessAssets,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &mut RetailOptionsProfile,
    at: Pointer,
) -> bool {
    use crate::ui::skirmish_shell::game_options;
    if skirmish_shell.game_options().is_none() {
        return false;
    }
    let page = skirmish_layout(renderer, chrome.screen(), skirmish_shell, maps);
    let (x, y) = input.cursor_px();
    let (cues, close) = game_options::pointer(
        dialogs,
        skirmish_shell,
        &game_options::GameOptionsLayout::over(&page),
        at,
        x,
        y,
    );
    sounds.extend(cues.into_iter().map(UiSound::from));
    if close {
        close_skirmish_game_options(
            platform,
            config,
            skirmish_shell,
            dialogs,
            process_assets,
            settings,
        );
        // The close already requested a redraw. Keep its saved-profile notice
        // until the next pointer event on the Skirmish page.
        return true;
    }
    platform.window.request_redraw();
    if at != Pointer::Down {
        update_skirmish_shell_status_help(
            &platform.window,
            shell_art,
            skirmish_shell,
            dialogs,
            maps,
            strings,
            x,
            y,
        );
    }
    true
}

/// Validate and pack the Skirmish launch session; returns the session when
/// valid so the caller can slide out Skirmish and launch the match.
#[must_use]
pub fn start_game_from_shell(
    window: &crate::app::state::PlatformWindow,
    skirmish_shell: &mut SkirmishShellState,
    runtime: &mut MultiplayerShellRuntime,
    dialogs: &mut DialogController,
    maps: &Maps,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
) -> Option<SkirmishLaunchSession> {
    note_skirmish_scenario(skirmish_shell, runtime, maps);
    match crate::ui::skirmish_shell::launch_session(
        skirmish_shell,
        maps.catalog().shell_maps(),
        maps.modes(),
        crate::ui::skirmish_shell::start_skips_side_gates(
            options_profile.solo_skirmish(),
            shell_rules.rules(),
        ),
    ) {
        Ok(raw_session) => {
            match runtime.close_shell_transaction(
                skirmish_shell,
                maps.catalog().shell_maps(),
                maps.modes(),
                &raw_session,
            ) {
                Ok(session) => Some(session),
                Err(err) => {
                    log::error!("Could not resolve Cooperative shell assignments: {err}");
                    window.request_redraw();
                    None
                }
            }
        }
        Err(err) => {
            show_skirmish_validation_box(window, skirmish_shell, dialogs, strings, &err);
            None
        }
    }
}

fn show_skirmish_validation_box(
    window: &crate::app::state::PlatformWindow,
    skirmish_shell: &mut SkirmishShellState,
    dialogs: &mut DialogController,
    strings: &Strings,
    err: &crate::skirmish_launch::LaunchValidationError,
) {
    use crate::skirmish_launch::LaunchValidationError as Error;
    let message = match err {
        Error::MapCapacityExceeded { capacity, .. } => strings
            .label(
                "TXT_SCENARIO_TOO_SMALL",
                "This map has a %d player max. The max includes human and computer players.",
            )
            .replace("%d", &capacity.to_string()),
        Error::NoEnabledOpponent => strings.label(
            "TXT_NEED_AT_LEAST_TWO_PLAYERS",
            "You need at least two players to start the game!",
        ),
        Error::SameExplicitTeam { .. } => strings.label(
            "TXT_CANNOT_ALLY",
            "Must have more than one team to start a game!",
        ),
        Error::NoSelectedMap => crate::i18n::tr("VERA:NoMapsFound"),
        _ => return log::warn!("Could not start skirmish shell session: {err:?}"),
    };
    let ok = strings.label("TXT_OK", "OK");
    skirmish_shell.set_validation_modal(Some(crate::ui::shell::modal::ShellBox::notice(message, ok)));
    blur_player_name(dialogs);
    dialogs.ensure_active(VALIDATION_BOX);
    window.request_redraw();
}

/// Open Choose Map from Skirmish on its current mode and map.
pub fn open_choose_map_from_skirmish(
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    runtime: &mut MultiplayerShellRuntime,
    dialogs: &mut DialogController,
    maps: &mut Maps,
    session: &MatchSession,
    session_mode: SessionMode,
    setup_open: bool,
    process_assets: &mut ProcessAssets,
    strings: &Strings,
) {
    let mode_id = skirmish_shell.selected_mode().id;
    let record_index = current_choose_map_record_index(skirmish_shell, maps);
    open_choose_map_modal(
        config,
        renderer,
        Some(shell_art),
        chrome,
        skirmish_shell,
        runtime,
        dialogs,
        maps,
        session,
        session_mode,
        setup_open,
        process_assets,
        strings,
        mode_id,
        record_index,
        None,
    );
}

fn map_view_path(
    config: &crate::app::config::Config,
    route: ShellRoute,
) -> Option<std::path::PathBuf> {
    let name = if route == ShellRoute::NetworkSetup {
        "RoomMapView.txt"
    } else {
        "SkirmishMapView.txt"
    };
    Some(config.game_config()?.paths.settings_dir().join(name))
}

/// Opens the shared chooser on the caller's current mode and map.
pub fn open_choose_map_modal(
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: Option<&mut ShellArt>,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    runtime: &mut MultiplayerShellRuntime,
    dialogs: &mut DialogController,
    maps: &mut Maps,
    session: &MatchSession,
    session_mode: SessionMode,
    setup_open: bool,
    process_assets: &mut ProcessAssets,
    strings: &Strings,
    selected_mode_id: i32,
    current_record_index: Option<usize>,
    campaigns: Option<crate::ui::skirmish_shell::map_browser::Campaigns>,
) {
    skirmish_shell.statics_mut().hover("", Instant::now());
    crate::ui::skirmish_shell::choose_map_page::close(dialogs);
    let current_record_index = if chrome.shell_route() == ShellRoute::NetworkSetup {
        current_record_index
    } else {
        reload_skirmish_catalog(
            config,
            shell_art,
            skirmish_shell,
            runtime,
            maps,
            process_assets,
            strings,
            current_record_index,
        )
    };
    let layout = choose_map_layout(renderer, chrome.screen(), chrome.shell_route(), skirmish_shell);
    let context = if chrome.shell_route() == ShellRoute::NetworkSetup {
        let room = session.network_room();
        crate::ui::skirmish_shell::ChooseMapContext::Network {
            observer: session
                .network_setup()
                .is_some_and(|launch| launch.local_player().is_observer()),
            tournament_room: room.tournament_or_clan(),
            clan_room: room.clan,
        }
    } else {
        crate::ui::skirmish_shell::ChooseMapContext::Skirmish
    };
    *skirmish_shell.choose_map_modal_slot_mut() = Some(ChooseMapModalState::open(
        context,
        selected_mode_id,
        current_record_index,
        maps.modes(),
        maps.catalog().records(),
        &layout,
    ));
    let favorites = maps.read_favorites(config);
    let online = crate::app::shell_maps::listed_in_choose_map(chrome.shell_route(), session_mode);
    if let Some(modal) = skirmish_shell.choose_map_modal_mut() {
        if crate::app::worker::THREADS {
            modal.add_random_maps_row(maps.modes());
        }
        modal.add_favorites_row(favorites);
        if let Some(campaigns) = campaigns {
            modal.add_campaigns(campaigns);
        }
        if online {
            modal.add_online_maps_row();
            modal.set_online_categories(maps.library().folders());
        }
        let previous = map_view_path(config, chrome.shell_route())
            .and_then(|path| crate::util::file_system::read(path).ok())
            .and_then(|bytes| std::str::from_utf8(&bytes).ok()?.trim().parse().ok());
        modal.open_collections(previous, maps.modes(), maps.catalog().records(), &layout);
    }
    refresh_saved_random_maps(config.game_config(), renderer, chrome, skirmish_shell);
    list_cooperative_campaigns(
        renderer,
        chrome,
        skirmish_shell,
        runtime,
        maps,
        session,
        strings,
        setup_open,
        false,
    );
}

/// Refresh saved random-map rows when the Random Maps folder is selected.
pub fn refresh_saved_random_maps(
    game_config: Option<&GameConfig>,
    renderer: &RendererState,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
) {
    let dir = super::shell_random_map::random_map_dir(game_config);
    let layout = choose_map_layout(renderer, chrome.screen(), chrome.shell_route(), skirmish_shell);
    if let Some(modal) = skirmish_shell
        .choose_map_modal_mut()
        .filter(|modal| modal.random_maps_selected())
    {
        let seeds = dir
            .map(|dir| crate::map::rmg::saved_seeds::list_saved_seeds(&dir))
            .unwrap_or_default();
        modal.set_saved_seeds(seeds, &layout);
    }
}

fn should_rescan_skirmish_catalog(assets: &crate::assets::asset_manager::AssetManager) -> bool {
    // A ClientInstall mod's map list is static for the run and cannot pick up
    // new loose disk entries; rescanning it would drop kept Online map rows
    // and re-parse every client map INI on the UI thread.
    !(assets.client_install().is_some() && assets.mod_dir().is_some())
}

fn reload_skirmish_catalog(
    config: &crate::app::config::Config,
    shell_art: Option<&mut ShellArt>,
    skirmish_shell: &mut SkirmishShellState,
    runtime: &mut MultiplayerShellRuntime,
    maps: &mut Maps,
    process_assets: &mut ProcessAssets,
    strings: &Strings,
    current_record_index: Option<usize>,
) -> Option<usize> {
    let Some(game_config) = config.game_config() else {
        return current_record_index;
    };
    let ra2_dir = game_config.paths.ra2_dir.clone();
    let selected_file = current_record_index
        .and_then(|index| maps.catalog().records().get(index))
        .map(|record| record.file_name.clone());
    let skirmish_file = maps
        .catalog()
        .shell_maps()
        .get(skirmish_shell.selected_map_idx())
        .map(|entry| entry.file_name.clone());
    let runtime_file = maps
        .catalog()
        .records()
        .get(runtime.scenario_index())
        .map(|record| record.file_name.clone());
    let Some(assets) = process_assets.scenario_rescan_manager() else {
        return current_record_index;
    };
    if !should_rescan_skirmish_catalog(assets) {
        return current_record_index;
    }
    let Some(records) = scan_skirmish_records(&ra2_dir, assets, strings.table()) else {
        return current_record_index;
    };
    maps.replace_catalog(records);
    crate::app::shell_maps::append_online_records(config, skirmish_shell, maps, process_assets);
    remap_reloaded_catalog_selections(
        shell_art,
        skirmish_shell,
        runtime,
        maps.catalog(),
        skirmish_file.as_deref(),
        runtime_file.as_deref(),
        selected_file.as_deref(),
        current_record_index,
    )
}

fn remap_reloaded_catalog_selections(
    shell_art: Option<&mut ShellArt>,
    skirmish_shell: &mut SkirmishShellState,
    runtime: &mut MultiplayerShellRuntime,
    catalog: &ScenarioCatalog,
    skirmish_file: Option<&str>,
    runtime_file: Option<&str>,
    selected_file: Option<&str>,
    current_record_index: Option<usize>,
) -> Option<usize> {
    if let Some(shell_art) = shell_art {
        // Catalog slots may have shifted or map files changed in place; clear
        // the index-keyed preview/briefing cache so Skirmish and Choose Map
        // redraw fresh metadata.
        shell_art.clear_map_preview();
    }
    let records = catalog.records();
    if let Some(new_idx) = remap_record_index(
        skirmish_file,
        Some(skirmish_shell.selected_map_idx()),
        records,
    ) {
        skirmish_shell.set_selected_map_idx(new_idx);
        crate::ui::skirmish_shell::fit_rows_to_selected_map(skirmish_shell, catalog.shell_maps());
    }
    if let Some(new_idx) = remap_record_index(runtime_file, Some(runtime.scenario_index()), records)
    {
        runtime.set_scenario_index(new_idx);
    }
    remap_record_index(selected_file, current_record_index, records)
}

fn scan_skirmish_records(
    ra2_dir: &std::path::Path,
    assets: &mut crate::assets::asset_manager::AssetManager,
    csf: Option<&crate::assets::csf_file::CsfFile>,
) -> Option<Vec<crate::map::skirmish_scenarios::SkirmishScenarioRecord>> {
    match crate::map::scenario_sources::list_skirmish_scenario_records_with_assets(
        ra2_dir, assets, csf,
    ) {
        Ok(records) if !records.is_empty() => Some(records),
        Ok(_) => {
            log::warn!("Skirmish map reload found no Skirmish scenarios; keeping the launch list");
            None
        }
        Err(error) => {
            log::warn!("Skirmish map reload could not scan the game directory: {error:#}");
            None
        }
    }
}

fn remap_record_index(
    selected_file: Option<&str>,
    previous: Option<usize>,
    records: &[crate::map::skirmish_scenarios::SkirmishScenarioRecord],
) -> Option<usize> {
    selected_file
        .and_then(|name| {
            records.iter().position(|record| {
                !record.is_online() && record.file_name.eq_ignore_ascii_case(name)
            })
        })
        .or_else(|| {
            let previous = previous?;
            records
                .iter()
                .enumerate()
                .filter(|(_, record)| !record.is_online())
                .map(|(index, _)| index)
                .rev()
                .find(|&index| index <= previous)
                .or_else(|| records.iter().position(|record| !record.is_online()))
        })
}

fn list_cooperative_campaigns(
    renderer: &RendererState,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    runtime: &mut MultiplayerShellRuntime,
    maps: &Maps,
    session: &MatchSession,
    strings: &Strings,
    setup_open: bool,
    clicked: bool,
) {
    let Some(modal) = chooser(skirmish_shell) else {
        return;
    };
    let (mode_id, records) = (
        modal.selected_mode.id,
        modal.filtered_record_indices.clone(),
    );
    let Some(rows) = cooperative_chooser_rows(
        runtime, maps, session, strings, setup_open, mode_id, &records, clicked,
    ) else {
        return;
    };
    let layout = choose_map_layout(renderer, chrome.screen(), chrome.shell_route(), skirmish_shell);
    if let Some(modal) = skirmish_shell.choose_map_modal_mut() {
        modal.replace_rows(rows, maps.catalog().records(), &layout, clicked);
    }
}

fn note_skirmish_scenario(
    skirmish_shell: &SkirmishShellState,
    runtime: &mut MultiplayerShellRuntime,
    maps: &Maps,
) {
    let index = current_choose_map_record_index(skirmish_shell, maps).unwrap_or(0);
    runtime.set_scenario_index(index);
}

pub fn current_choose_map_record_index(
    skirmish_shell: &SkirmishShellState,
    maps: &Maps,
) -> Option<usize> {
    let catalog = maps.catalog();
    let map = catalog.shell_maps().get(skirmish_shell.selected_map_idx())?;
    catalog
        .records()
        .iter()
        .position(|record| record.file_name.eq_ignore_ascii_case(&map.file_name))
}

pub fn close_choose_map_modal(
    skirmish_shell: &mut SkirmishShellState,
    dialogs: &mut DialogController,
) {
    crate::ui::skirmish_shell::choose_map_page::close(dialogs);
    skirmish_shell.set_choose_map_modal(None);
}

/// Resolve a Choose Map selection to `(shell_map_index, file_name)`.
pub fn resolve_choose_map_record(
    maps: &Maps,
    selection: ChooseMapSelection,
) -> Option<(usize, String)> {
    let catalog = maps.catalog();
    let record = selection
        .record_index
        .and_then(|i| catalog.records().get(i))?;
    let Some(map_idx) = catalog
        .shell_maps()
        .iter()
        .position(|map| map.file_name.eq_ignore_ascii_case(&record.file_name))
    else {
        let file = &record.file_name;
        log::warn!("Choose Map selected {file}, but no loadable map entry exists yet");
        return None;
    };
    let file_name = catalog.shell_maps()[map_idx].file_name.clone();
    Some((map_idx, file_name))
}

/// Commit a Choose Map selection on the offline Skirmish route.
pub fn commit_choose_map_skirmish_selection(
    shell_art: &mut ShellArt,
    skirmish_shell: &mut SkirmishShellState,
    skirmish_aux: &mut SkirmishAuxOwner,
    maps: &Maps,
    selection: ChooseMapSelection,
) -> bool {
    let Some((map_idx, file_name)) = resolve_choose_map_record(maps, selection) else {
        return false;
    };
    skirmish_shell.set_selected_mode(selection.mode);
    crate::ui::skirmish_shell::repair_teams_for_selected_mode(skirmish_shell, maps.modes());
    let entries = maps.catalog().shell_maps();
    crate::ui::skirmish_shell::accept_selected_map(skirmish_shell, entries, map_idx);
    note_selected_shell_map(shell_art, skirmish_aux, &file_name);
    true
}

/// A press on Choose Map: returns `(chooser_was_open, requested_leave)`.
#[must_use]
pub fn handle_choose_map_modal_mouse_down(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &ShellArt,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    skirmish_aux: &mut SkirmishAuxOwner,
    runtime: &mut MultiplayerShellRuntime,
    dialogs: &mut DialogController,
    maps: &mut Maps,
    input: &MatchInputState,
    session: &MatchSession,
    setup_open: bool,
    strings: &Strings,
    sounds: &mut UiSounds,
) -> (bool, Option<ChooseMapLeave>) {
    if chooser(skirmish_shell).is_none() {
        return (false, None);
    }
    use crate::app::frontend::preview_zoom;
    let over = preview_zoom::over_box(
        dialogs,
        input,
        crate::ui::skirmish_shell::choose_map_page::DIALOG,
    );
    if preview_zoom::press_on_box(shell_art, skirmish_aux, dialogs, input, over) {
        return (true, None);
    }
    let leave = choose_map_pointer(
        platform,
        config,
        renderer,
        chrome,
        skirmish_shell,
        skirmish_aux,
        runtime,
        dialogs,
        maps,
        input,
        session,
        setup_open,
        strings,
        sounds,
        Pointer::Down,
    );
    (true, leave)
}

/// Route a pointer message on Choose Map's widgets; returns any requested leave.
#[must_use]
pub fn choose_map_pointer(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    skirmish_aux: &mut SkirmishAuxOwner,
    runtime: &mut MultiplayerShellRuntime,
    dialogs: &mut DialogController,
    maps: &mut Maps,
    input: &MatchInputState,
    session: &MatchSession,
    setup_open: bool,
    strings: &Strings,
    sounds: &mut UiSounds,
    at: Pointer,
) -> Option<ChooseMapLeave> {
    let layout = choose_map_layout(renderer, chrome.screen(), chrome.shell_route(), skirmish_shell);
    let (x, y) = input.cursor_px();
    let modal = skirmish_shell.choose_map_modal_mut()?;
    let mut last_mode_row = skirmish_aux.choose_map_last_mode_row();
    let pointer_out = crate::ui::skirmish_shell::choose_map_page::pointer(
        dialogs,
        modal,
        &layout,
        (maps.modes(), maps.catalog().records()),
        &mut last_mode_row,
        at,
        x,
        y,
        &|text| renderer.bit_font.text_width(text),
    );
    skirmish_aux.set_choose_map_last_mode_row(last_mode_row);
    sounds.extend(pointer_out.cues.into_iter().map(UiSound::from));
    if pointer_out.rebuilt {
        if !modal.campaigns_selected()
            && let Some(path) = map_view_path(config, chrome.shell_route())
            && let Err(error) =
                crate::util::file_system::write(path, modal.selected_mode.id.to_string().as_bytes())
        {
            log::warn!("Could not remember the map view: {error}");
        }
        refresh_saved_random_maps(config.game_config(), renderer, chrome, skirmish_shell);
        list_cooperative_campaigns(
            renderer,
            chrome,
            skirmish_shell,
            runtime,
            maps,
            session,
            strings,
            setup_open,
            true,
        );
    }
    platform.window.request_redraw();
    let button = pointer_out.activated?;
    choose_map_button(
        platform,
        config,
        renderer,
        chrome,
        skirmish_shell,
        maps,
        session,
        button,
    )
}

/// The wheel on an open saved random maps' or Setups' list, which sits
/// over every other page: whether it moved; none while neither is open.
fn saved_browser_wheel(skirmish_shell: &mut SkirmishShellState, lines: f32) -> Option<bool> {
    use crate::ui::shell::saved_file_input::wheel;
    if let Some(browser) = skirmish_shell.saved_seed_browser_mut() {
        return Some(wheel(browser, lines));
    }
    skirmish_shell
        .setups_browser_mut()
        .map(|browser| wheel(browser, lines))
}

/// The wheel on Choose Map's lists, or a saved random maps' list over
/// them; whether a list moved.
pub fn handle_choose_map_wheel(
    renderer: &RendererState,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    dialogs: &mut DialogController,
    cursor: (i32, i32),
    lines: f32,
) -> bool {
    if let Some(moved) = saved_browser_wheel(skirmish_shell, lines) {
        return moved;
    }
    let layout = choose_map_layout(renderer, chrome.screen(), chrome.shell_route(), skirmish_shell);
    let Some(modal) = skirmish_shell.choose_map_modal_mut() else {
        return false;
    };
    crate::ui::skirmish_shell::choose_map_page::wheel(dialogs, modal, &layout, lines, cursor)
}

/// Scrollbar arrow auto-repeat on Choose Map's lists; returns the next wake deadline.
pub fn poll_choose_map_scroll(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    dialogs: &mut DialogController,
) -> Option<Instant> {
    let layout = choose_map_layout(renderer, chrome.screen(), chrome.shell_route(), skirmish_shell);
    let modal = skirmish_shell.choose_map_modal_mut()?;
    let (moved, next) = crate::ui::skirmish_shell::choose_map_page::poll(dialogs, modal, &layout);
    if moved {
        window.request_redraw();
    }
    next
}

/// Arrow repeat on VERA's scrollbar beside the Skirmish computer rows;
/// returns the next wake deadline.
pub fn poll_skirmish_opponent_scroll(
    window: &crate::app::state::PlatformWindow,
    skirmish_shell: &mut SkirmishShellState,
    dialogs: &mut DialogController,
    on_skirmish_screen: bool,
) -> Option<Instant> {
    if !on_skirmish_screen {
        return None;
    }
    let (changed, next) = crate::ui::skirmish_shell::page::poll(dialogs, skirmish_shell);
    if changed {
        window.request_redraw();
    }
    next
}

/// A release on Choose Map: returns any requested leave.
#[must_use]
pub fn handle_choose_map_modal_mouse_up(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    skirmish_aux: &mut SkirmishAuxOwner,
    runtime: &mut MultiplayerShellRuntime,
    dialogs: &mut DialogController,
    maps: &mut Maps,
    input: &MatchInputState,
    session: &MatchSession,
    setup_open: bool,
    strings: &Strings,
    sounds: &mut UiSounds,
) -> Option<ChooseMapLeave> {
    chooser(skirmish_shell)?;
    choose_map_pointer(
        platform,
        config,
        renderer,
        chrome,
        skirmish_shell,
        skirmish_aux,
        runtime,
        dialogs,
        maps,
        input,
        session,
        setup_open,
        strings,
        sounds,
        Pointer::Up,
    )
}

#[must_use]
fn choose_map_button(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    maps: &mut Maps,
    session: &MatchSession,
    fired_button: ChooseMapModalButton,
) -> Option<ChooseMapLeave> {
    let layout = choose_map_layout(renderer, chrome.screen(), chrome.shell_route(), skirmish_shell);
    let modal = skirmish_shell.choose_map_modal_mut()?;
    match fired_button {
        ChooseMapModalButton::UseMap0x6c5 if modal.campaigns_selected() => Some(
            ChooseMapLeave::UseMission(modal.selected_mission()?.clone()),
        ),
        ChooseMapModalButton::CreateRandomMap0x583 if modal.campaigns_selected() => {
            modal.back_to_maps(maps.modes(), maps.catalog().records(), &layout);
            None
        }
        ChooseMapModalButton::UseMap0x6c5 if modal.random_maps_selected() => {
            let seed = modal.selected_saved_seed()?;
            Some(ChooseMapLeave::UseSavedSeed(seed.file_name.clone()))
        }
        ChooseMapModalButton::UseMap0x6c5 => {
            let selection = modal.accept_selection()?;
            if crate::app::shell_maps::prompt_download(platform, skirmish_shell, maps, selection) {
                return None;
            }
            if prompt_choose_map_eject(
                &platform.window,
                chrome,
                skirmish_shell,
                maps,
                session,
                selection,
            ) {
                return None;
            }
            Some(leave_choose_map_for_use(skirmish_shell, selection))
        }
        ChooseMapModalButton::Cancel0x5c0 => Some(ChooseMapLeave::Cancel),
        ChooseMapModalButton::CreateRandomMap0x583 => Some(ChooseMapLeave::CreateRandomMap),
        ChooseMapModalButton::Favorite => {
            if let Some((key, starred)) =
                modal.toggle_favorite(maps.modes(), maps.catalog().records(), &layout)
            {
                crate::app::shell_maps::set_favorite(config, skirmish_shell, maps, key, starred);
            }
            platform.window.request_redraw();
            None
        }
    }
}

/// Ask before Use Map takes a seat away, including after downloading
/// or generating a map.
pub fn prompt_choose_map_eject(
    window: &crate::app::state::PlatformWindow,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    maps: &Maps,
    session: &MatchSession,
    selection: ChooseMapSelection,
) -> bool {
    let prompted = ask_about_map_seats(chrome, skirmish_shell, maps, session, selection);
    if prompted {
        window.request_redraw();
    }
    prompted
}

/// Preview a choice before starting the transition away from Choose Map.
/// Return true when the chooser must stay open for confirmation.
pub fn ask_about_map_seats(
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    maps: &Maps,
    session: &MatchSession,
    selection: ChooseMapSelection,
) -> bool {
    if chrome.shell_route() == ShellRoute::NetworkSetup {
        let Some((index, file)) = resolve_choose_map_record(maps, selection) else {
            return false;
        };
        let Some(mode) = selection.mode.resolve(maps.modes()) else {
            return false;
        };
        let capacity = maps.catalog().shell_maps()[index].player_capacity;
        let mode = crate::skirmish_launch::SkirmishLaunchMode::from_game_mode(mode);
        let (Some(before), Ok(after)) = (
            session.network_setup(),
            session.preview_network_map(mode, file, capacity),
        ) else {
            return false;
        };
        return chooser(skirmish_shell)
            .is_some_and(|modal| modal.prompt_seat_changes(selection, before, &after));
    }
    let Some(limit) = selection
        .record_index
        .and_then(|record| maps.catalog().records().get(record))
        .map(|record| record.player_capacity)
    else {
        return false;
    };
    if !crate::ui::skirmish_shell::ai_rows_beyond_limit_occupied(
        skirmish_shell.opponents(),
        limit.saturating_add(i32::from(skirmish_shell.player_observer())),
    ) {
        return false;
    }
    if let Some(modal) = chooser(skirmish_shell) {
        modal.message_box = Some(crate::ui::skirmish_shell::ChooseMapPrompt {
            selection,
            kind: ChooseMapPromptKind::EjectAi,
        });
    }
    true
}

fn sync_choose_map_prompt(
    renderer: &RendererState,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    dialogs: &mut DialogController,
) -> Option<(
    crate::ui::skirmish_shell::ChooseMapPrompt,
    crate::ui::shell::modal::ShellBox,
    crate::ui::shell::modal::BoxParts,
)> {
    use crate::ui::shell::modal::control::CANCEL;
    use vera20k_gui::{Prop, Value};
    let prompt = chooser(skirmish_shell)?.message_box?;
    let shell_box = prompt.shell_box(String::new(), String::new(), String::new());
    let parts = shell_box_parts_at(renderer.window_chrome_size(chrome.screen()), &shell_box);
    raise_choose_map_prompt(dialogs, shell_box.dialog);
    crate::ui::shell::menu_page::sync_nodes(
        dialogs,
        shell_box.dialog,
        || shell_box.nodes(),
        |id| parts.rect_of(id),
        &shell_box.enabled(),
    );
    for b in &shell_box.buttons {
        let default = Value::Bool(b.id == prompt.default_button());
        dialogs.set_prop(shell_box.dialog, b.id, Prop::Default, default);
        let cancel = Value::Bool(b.id == CANCEL);
        dialogs.set_prop(shell_box.dialog, b.id, Prop::Cancel, cancel);
    }
    Some((prompt, shell_box, parts))
}

/// Push Use Map's box `dialog` to the top of the controller stack.
pub fn raise_choose_map_prompt(
    controller: &mut DialogController,
    dialog: crate::ui::shell::descriptor::DialogResourceId,
) {
    if controller.top_id() != Some(dialog) {
        controller.close(dialog);
        controller.push_modal(dialog);
    }
}

pub fn drop_choose_map_prompt(
    skirmish_shell: &mut SkirmishShellState,
    dialogs: &mut DialogController,
    dialog: crate::ui::shell::descriptor::DialogResourceId,
) {
    if chooser(skirmish_shell).is_none_or(|modal| modal.message_box.is_none()) {
        dialogs.close(dialog);
    }
}

/// Process a pointer event on Choose Map's prompt box before flushing UI
/// sounds and applying any button answer in the caller.
pub fn choose_map_prompt_pointer_hit(
    renderer: &RendererState,
    chrome: &ShellChromeOwner,
    main_menu: &MainMenuOwner,
    skirmish_shell: &mut SkirmishShellState,
    dialogs: &mut DialogController,
    input: &MatchInputState,
    sounds: &mut UiSounds,
    down: Option<bool>,
) -> Option<(
    crate::ui::skirmish_shell::ChooseMapPrompt,
    crate::ui::shell::descriptor::DialogResourceId,
    Option<u16>,
)> {
    let (prompt, shell_box, parts) =
        sync_choose_map_prompt(renderer, chrome, skirmish_shell, dialogs)?;
    let pressed = super::shell_main_menu::shell_box_pointer(
        main_menu, dialogs, input, sounds, &shell_box, &parts, down,
    );
    Some((prompt, shell_box.dialog, pressed))
}

#[must_use]
pub fn answer_choose_map_prompt(
    platform: &PlatformState,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    maps: &mut Maps,
    session: &MatchSession,
    prompt: crate::ui::skirmish_shell::ChooseMapPrompt,
    ok: bool,
) -> Option<ChooseMapLeave> {
    use crate::ui::skirmish_shell::ChooseMapPromptAnswer as Answer;
    if skirmish_shell.answer_deferred_generator(ok) {
        return Some(ChooseMapLeave::FinishGeneration { accept: ok });
    }
    match prompt.answer(ok) {
        Answer::UseMap => {
            if let Some(modal) = chooser(skirmish_shell) {
                modal.accept_map_prompt();
            }
            if prompt.kind == ChooseMapPromptKind::Downloaded
                && prompt_choose_map_eject(
                    &platform.window,
                    chrome,
                    skirmish_shell,
                    maps,
                    session,
                    prompt.selection,
                )
            {
                return None;
            }
            Some(leave_choose_map_for_use(skirmish_shell, prompt.selection))
        }
        Answer::Download => {
            crate::app::shell_maps::start_download(platform, skirmish_shell, maps, prompt.selection);
            None
        }
        Answer::Close => {
            if let Some(modal) = chooser(skirmish_shell) {
                modal.close_prompt();
            }
            maps.cancel_download();
            None
        }
        Answer::Wait => None,
    }
}

/// Up and Down browse the current Choose Map results. Typing, shortcuts
/// and edit keys still go to the search line.
pub fn choose_map_search_key(
    platform: &mut PlatformState,
    renderer: &RendererState,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    dialogs: &mut DialogController,
    maps: &Maps,
    on_choose_map_screen: bool,
    event: &winit::event::KeyEvent,
) -> bool {
    if !event.state.is_pressed() {
        return false;
    }
    if choose_map_search_ime_rect(
        platform,
        renderer,
        chrome,
        skirmish_shell,
        on_choose_map_screen,
    )
    .is_none()
    {
        return false;
    }
    let modifiers = platform.modifiers.live();
    let shortcut = modifiers.control_key() || modifiers.super_key();
    let alt = modifiers.alt_key();
    if shortcut && !alt {
        let shortcut_action = match &event.logical_key {
            winit::keyboard::Key::Character(ch) if ch.eq_ignore_ascii_case("a") => Some('a'),
            winit::keyboard::Key::Character(ch) if ch.eq_ignore_ascii_case("v") => Some('v'),
            winit::keyboard::Key::Character(ch) if ch.is_ascii() => None,
            _ => match event.physical_key {
                PhysicalKey::Code(KeyCode::KeyA) => Some('a'),
                PhysicalKey::Code(KeyCode::KeyV) => Some('v'),
                _ => None,
            },
        };
        return match shortcut_action {
            Some('a') => choose_map_search_select_all(
                platform,
                renderer,
                chrome,
                skirmish_shell,
                dialogs,
                on_choose_map_screen,
            ),
            Some('v') => {
                if let Some(clip) = platform.clipboard.text() {
                    let pasted: String = clip.chars().filter(|ch| !ch.is_control()).collect();
                    if !pasted.is_empty() {
                        return choose_map_search_text(
                            platform,
                            renderer,
                            chrome,
                            skirmish_shell,
                            dialogs,
                            maps,
                            on_choose_map_screen,
                            &pasted,
                        );
                    }
                }
                true
            }
            _ => false,
        };
    }
    let step = match event.physical_key {
        PhysicalKey::Code(KeyCode::ArrowUp) => -1,
        PhysicalKey::Code(KeyCode::ArrowDown) => 1,
        _ => 0,
    };
    if step != 0 && modifiers.is_empty() {
        use crate::ui::skirmish_shell::choose_map_page;

        let layout =
            choose_map_layout(renderer, chrome.screen(), chrome.shell_route(), skirmish_shell);
        let Some(modal) = skirmish_shell.choose_map_modal_mut() else {
            return false;
        };
        if !choose_map_page::move_highlight(dialogs, modal, &layout, step) {
            return false;
        }
        platform.window.request_redraw();
        return true;
    }
    let search_engaged = crate::ui::skirmish_shell::choose_map_page::search_focused(dialogs)
        || skirmish_shell
            .choose_map_modal()
            .is_some_and(|modal| !modal.search.is_empty());
    let edit_key = match event.physical_key {
        PhysicalKey::Code(KeyCode::Backspace) => Some(vera20k_gui::Key::Backspace),
        PhysicalKey::Code(KeyCode::Delete) => Some(vera20k_gui::Key::Delete),
        PhysicalKey::Code(KeyCode::ArrowLeft) => Some(vera20k_gui::Key::Left),
        PhysicalKey::Code(KeyCode::ArrowRight) => Some(vera20k_gui::Key::Right),
        PhysicalKey::Code(KeyCode::Home) => Some(vera20k_gui::Key::Home),
        PhysicalKey::Code(KeyCode::End) => Some(vera20k_gui::Key::End),
        _ => None,
    };
    if let Some(key) = edit_key {
        if !search_engaged {
            return false;
        }
        return choose_map_search_input(
            platform,
            renderer,
            chrome,
            skirmish_shell,
            dialogs,
            maps,
            on_choose_map_screen,
            vera20k_gui::InputEvent::Key(key),
        );
    }
    let typed = event.text.as_deref().unwrap_or_default();
    typed.chars().any(|ch| !ch.is_control())
        && choose_map_search_text(
            platform,
            renderer,
            chrome,
            skirmish_shell,
            dialogs,
            maps,
            on_choose_map_screen,
            typed,
        )
}

/// Whether the Skirmish page leaves Escape free for VERA's shell menu.
pub fn skirmish_leaves_escape(skirmish_shell: &SkirmishShellState) -> bool {
    skirmish_shell.saved_seed_browser().is_none()
        && skirmish_shell.setups_browser().is_none()
        && skirmish_shell.validation_modal().is_none()
        && skirmish_shell.game_options().is_none()
        && skirmish_shell
            .choose_map_modal()
            .as_ref()
            .is_none_or(|modal| modal.message_box.is_none())
        && skirmish_shell
            .random_map_setup_modal()
            .as_ref()
            .is_none_or(|modal| !modal.generating)
}

/// Enter or Escape on Use Map's box; returns the open prompt, dialog ID, and
/// any activated button ID so the caller can apply the leave before dropping
/// the prompt and requesting a redraw.
pub fn choose_map_prompt_key_hit(
    renderer: &RendererState,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    dialogs: &mut DialogController,
    enter: bool,
) -> Option<(
    crate::ui::skirmish_shell::ChooseMapPrompt,
    crate::ui::shell::descriptor::DialogResourceId,
    Option<u16>,
)> {
    use vera20k_gui::{InputEvent, Key};
    let (prompt, shell_box, _) = sync_choose_map_prompt(renderer, chrome, skirmish_shell, dialogs)?;
    let key = if enter { Key::Enter } else { Key::Escape };
    dialogs.on_input(InputEvent::Key(key));
    let raw = dialogs.drain_events();
    let events = crate::ui::shell::page::page_events(dialogs.gui(), raw);
    let answer = events.into_iter().find_map(|event| match event {
        crate::ui::shell::page::PageEvent::Activated(id) => Some(id),
        _ => None,
    });
    Some((prompt, shell_box.dialog, answer))
}

fn leave_choose_map_for_use(
    skirmish_shell: &mut SkirmishShellState,
    selection: ChooseMapSelection,
) -> ChooseMapLeave {
    if let Some(modal) = chooser(skirmish_shell) {
        modal.use_selection = Some(selection);
    }
    ChooseMapLeave::UseSelection
}

/// Hide Choose Map and open the Random Map setup dialog after Choose Map slid out.
pub fn commit_choose_map_random_map(
    game_config: Option<&GameConfig>,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    runtime: &mut MultiplayerShellRuntime,
    process_assets: &ProcessAssets,
) {
    let Some(modal) = chooser(skirmish_shell) else {
        return;
    };
    modal.hide();
    let previous = modal.cancel_selection();
    let ares = process_assets.reads_ares_way();
    if ares {
        let settings = process_assets
            .manager()
            .map(crate::map::rmg::RmgSettings::load)
            .unwrap_or_default();
        runtime.read_generate_urban_areas_once(&settings);
    }
    let options = runtime.random_map_options_for_setup();
    let available = super::shell_random_map::random_map_dir(game_config)
        .is_some_and(|dir| crate::map::rmg::saved_seeds::saved_seeds_available(&dir));
    let mut modal =
        crate::ui::skirmish_shell::RandomMapSetupModalState::open(options, Some(previous), available);
    if chrome.shell_route() == ShellRoute::NetworkSetup {
        modal.use_network_player_limit();
    }
    modal.ares = ares;
    if let Some(dir) = super::shell_random_map::random_map_dir(game_config) {
        modal.custom_presets = crate::app::shell_random_map::load_custom_presets(&dir, ares);
    }
    skirmish_shell.set_random_map_setup_modal(Some(modal));
}

/// Remove keyboard focus from the Skirmish player name edit control.
pub fn blur_player_name(controller: &mut DialogController) {
    let page = crate::ui::skirmish_shell::page::DIALOG;
    controller.focus_control(page, None);
}

fn profile_choice_hover_help(
    target: Option<crate::ui::skirmish_shell::SkirmishHoverTarget>,
    skirmish_shell: &SkirmishShellState,
) -> Option<String> {
    use crate::ui::skirmish_shell::{SkirmishComboId, SkirmishComboItem, SkirmishHoverTarget};
    match target {
        Some(SkirmishHoverTarget::ComboItem {
            id: SkirmishComboId::ProfileMenu,
            item: SkirmishComboItem::ProfileChoice(index),
        }) => skirmish_shell
            .profile_choices()
            .get(index)
            .map(|choice| choice.description.trim())
            .filter(|desc| !desc.is_empty())
            .map(str::to_owned),
        _ => None,
    }
}

pub fn update_skirmish_shell_status_help(
    window: &crate::app::state::PlatformWindow,
    shell_art: &ShellArt,
    skirmish_shell: &mut SkirmishShellState,
    dialogs: &DialogController,
    maps: &Maps,
    strings: &Strings,
    x: i32,
    y: i32,
) {
    use crate::ui::skirmish_shell::{SkirmishHoverTarget, page};
    let gui = dialogs.gui();
    if page::pointer_held(gui) {
        return;
    }
    let entries = maps.catalog().shell_maps();
    let root = dialogs.root_in(page::DIALOG);
    let target = page::hover_target(gui, root, skirmish_shell, entries, x, y);
    let text = profile_choice_hover_help(target, skirmish_shell).unwrap_or_else(|| {
        let key = target.and_then(|target| {
            crate::ui::skirmish_shell::status_help_key_for_hover_with_catalog(
                target,
                Some(&skirmish_shell.country_catalog()),
            )
        });
        let preview = target == Some(SkirmishHoverTarget::MapPreview0x468);
        status_help(shell_art, strings, key, preview)
    });
    if skirmish_shell.statics_mut().hover(&text, Instant::now()) {
        window.request_redraw();
    }
}

fn status_help(shell_art: &ShellArt, strings: &Strings, key: Option<&str>, preview: bool) -> String {
    let text = key.map(|key| strings.label(key, "")).unwrap_or_default();
    match preview {
        true => crate::app::frontend::preview_zoom::box_help(shell_art, text),
        false => text,
    }
}

pub fn update_choose_map_modal_status_help(
    window: &crate::app::state::PlatformWindow,
    shell_art: &ShellArt,
    skirmish_shell: &mut SkirmishShellState,
    dialogs: &DialogController,
    maps: &Maps,
    input: &MatchInputState,
    strings: &Strings,
) {
    use crate::ui::skirmish_shell::ChooseMapHoverTarget as Target;
    let (x, y) = input.cursor_px();
    let gui = dialogs.gui();
    let modal = skirmish_shell.choose_map_modal();
    let Some(target) = modal.and_then(|modal| {
        crate::ui::skirmish_shell::choose_map_page::hover_target(gui, modal, x, y)
    }) else {
        return;
    };
    let mode_help = match target {
        Target::ModeListRow0x6eb { mode }
            if mode.id == crate::ui::skirmish_shell::map_browser::CAMPAIGNS =>
        {
            Some(crate::i18n::tr("GUI:SelectMission"))
        }
        Target::Button(ChooseMapModalButton::CreateRandomMap0x583)
            if modal.is_some_and(|m| m.campaigns_selected()) =>
        {
            Some(crate::i18n::tr("VERA:BackToMaps"))
        }
        Target::Button(ChooseMapModalButton::UseMap0x6c5)
            if modal.is_some_and(|m| m.campaigns_selected()) =>
        {
            Some(crate::i18n::tr("VERA:UseMission"))
        }
        Target::ModeListRow0x6eb { mode } => mode
            .resolve(maps.modes())
            .filter(|mode| !mode.tooltip_key.is_empty())
            .map(|mode| strings.label(&mode.tooltip_key, ""))
            .filter(|text| !text.is_empty()),
        _ => None,
    };
    let text = mode_help.unwrap_or_else(|| {
        let key = crate::ui::skirmish_shell::status_help_key_for_choose_map_hover(target);
        status_help(shell_art, strings, key, target == Target::Preview0x468)
    });
    if let Some(modal) = chooser(skirmish_shell)
        && modal.statics.hover(&text, Instant::now())
    {
        window.request_redraw();
    }
}

pub fn handle_skirmish_shell_key_input(
    platform: &PlatformState,
    bit_font: &BitFont,
    skirmish_shell: &mut SkirmishShellState,
    dialogs: &mut DialogController,
    code: KeyCode,
    text: Option<&str>,
) -> bool {
    let shift = platform.modifiers.live().shift_key();
    let event = crate::ui::shell::controller::gui_input(Some(code), shift, text);
    let focused =
        crate::ui::skirmish_shell::page::key(dialogs, skirmish_shell, event, |text| {
            bit_font.text_width(text)
        });
    if focused {
        platform.window.request_redraw();
    }
    focused
}

pub fn close_validation_modal_from_controller(
    skirmish_shell: &mut SkirmishShellState,
    dialogs: &mut DialogController,
) {
    skirmish_shell.set_validation_modal(None);
    if dialogs.top_id() == Some(VALIDATION_BOX) {
        dialogs.pop();
    }
}

pub fn route_validation_modal_key(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    chrome: &ShellChromeOwner,
    main_menu: &MainMenuOwner,
    skirmish_shell: &mut SkirmishShellState,
    dialogs: &mut DialogController,
    sounds: &mut UiSounds,
    code: KeyCode,
) -> bool {
    let Some(shell_box) = skirmish_shell.validation_modal().clone() else {
        return false;
    };
    let Some(key) = crate::ui::shell::controller::gui_key(code, false) else {
        return false;
    };
    let parts = shell_box_parts_at(renderer.window_chrome_size(chrome.screen()), &shell_box);
    dialogs.ensure_active(VALIDATION_BOX);
    let event = vera20k_gui::InputEvent::Key(key);
    if super::shell_main_menu::shell_box_input(main_menu, dialogs, sounds, &shell_box, &parts, event)
        .is_none()
    {
        return false;
    }
    close_validation_modal_from_controller(skirmish_shell, dialogs);
    window.request_redraw();
    true
}

pub fn route_validation_modal_mouse(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    chrome: &ShellChromeOwner,
    main_menu: &MainMenuOwner,
    skirmish_shell: &mut SkirmishShellState,
    dialogs: &mut DialogController,
    input: &MatchInputState,
    sounds: &mut UiSounds,
    down: bool,
) -> bool {
    use crate::ui::shell::modal::control::OK;
    let Some(shell_box) = skirmish_shell.validation_modal().clone() else {
        return false;
    };
    let parts = shell_box_parts_at(renderer.window_chrome_size(chrome.screen()), &shell_box);
    dialogs.ensure_active(shell_box.dialog);
    if super::shell_main_menu::shell_box_pointer(
        main_menu,
        dialogs,
        input,
        sounds,
        &shell_box,
        &parts,
        Some(down),
    ) == Some(OK)
    {
        close_validation_modal_from_controller(skirmish_shell, dialogs);
    }
    window.request_redraw();
    true
}

/// Synchronize the Skirmish page's widgets under the shell controller.
pub fn sync_skirmish_page(
    renderer: &RendererState,
    screen: &GameScreen,
    skirmish_shell_state: &SkirmishShellState,
    dialogs: &mut DialogController,
    maps: &Maps,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
) -> Option<vera20k_gui::NodeId> {
    let layout = skirmish_layout(renderer, screen, skirmish_shell_state, maps);
    let labels = crate::app::frontend::skirmish_shell_render::skirmish_labels(
        skirmish_shell_state,
        maps,
        rules,
        strings,
    );
    crate::ui::skirmish_shell::page::sync_page(
        dialogs,
        skirmish_shell_state,
        &layout,
        maps.catalog().shell_maps(),
        &labels,
    )
}

/// Route a pointer message to the Skirmish page's widgets; returns any requested leave.
#[must_use]
pub fn skirmish_page_pointer(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    skirmish_aux: &SkirmishAuxOwner,
    runtime: &mut MultiplayerShellRuntime,
    dialogs: &mut DialogController,
    maps: &Maps,
    input: &MatchInputState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &mut ProcessAssets,
    strings: &Strings,
    sounds: &mut UiSounds,
    options_profile: &RetailOptionsProfile,
    at: Pointer,
) -> Option<SkirmishLeave> {
    let layout = skirmish_layout(renderer, chrome.screen(), skirmish_shell, maps);
    let labels = crate::app::frontend::skirmish_shell_render::skirmish_labels(
        skirmish_shell,
        maps,
        rules,
        strings,
    );
    let (x, y) = input.cursor_px();
    let before_bases = skirmish_shell.session().bases;
    let (cues, action) = crate::ui::skirmish_shell::page::pointer(
        dialogs,
        skirmish_shell,
        &layout,
        maps.catalog().shell_maps(),
        &labels,
        at,
        x,
        y,
    );
    if skirmish_shell.session().bases != before_bases {
        crate::app::persistence::play_profiles::refresh_skirmish_profile_choices(
            config.game_config().map(|cfg| cfg.paths.settings_dir()),
            config.active_mod_profile(),
            skirmish_shell,
            options_profile,
        );
    }
    sounds.extend(cues.into_iter().map(UiSound::from));
    match skirmish_shell.menu_pick() {
        Some(crate::ui::skirmish_shell::MenuPick::Profile(index)) => {
            let _ = skirmish_shell.take_menu_pick();
            platform.window.request_redraw();
            if let Some(id) = skirmish_shell
                .profile_choices()
                .get(index)
                .map(|choice| choice.id.clone())
            {
                return Some(SkirmishLeave::SwitchProfile(id));
            }
            return None;
        }
        Some(crate::ui::skirmish_shell::MenuPick::CustomizeProfiles) => {
            let _ = skirmish_shell.take_menu_pick();
            platform.window.request_redraw();
            return Some(SkirmishLeave::OpenPlayProfiles);
        }
        Some(crate::ui::skirmish_shell::MenuPick::ToggleAutomation) => {
            let _ = skirmish_shell.take_menu_pick();
            platform.window.request_redraw();
            return Some(SkirmishLeave::SelectCopilot(CopilotPick::ToggleAutomation));
        }
        Some(crate::ui::skirmish_shell::MenuPick::CopilotOff) => {
            let _ = skirmish_shell.take_menu_pick();
            platform.window.request_redraw();
            return Some(SkirmishLeave::SelectCopilot(CopilotPick::File(
                String::new(),
            )));
        }
        Some(crate::ui::skirmish_shell::MenuPick::Copilot(index)) => {
            let _ = skirmish_shell.take_menu_pick();
            platform.window.request_redraw();
            if let Some(file) = skirmish_shell
                .copilot_files()
                .get(index)
                .map(|&name| name.to_owned())
            {
                return Some(SkirmishLeave::SelectCopilot(CopilotPick::File(file)));
            }
            return None;
        }
        _ => {}
    }
    super::shell_skirmish_team_menus::run_skirmish_menu_pick(
        platform,
        config,
        skirmish_shell,
        skirmish_aux,
        maps,
        rules,
        process_assets,
    );
    platform.window.request_redraw();
    let action = action?;
    handle_skirmish_shell_action(
        &platform.window,
        config,
        renderer,
        chrome,
        skirmish_shell,
        runtime,
        dialogs,
        maps,
        shell_rules,
        process_assets,
        strings,
        options_profile,
        action,
    )
}

/// Whether the Skirmish page's widgets have an open dropdown list.
pub fn skirmish_list_open(controller: &DialogController) -> bool {
    controller.top_id() == Some(crate::ui::skirmish_shell::page::DIALOG)
        && controller.gui().popup().is_some()
}

/// Closes the page's open list, without a cue.
pub fn close_skirmish_list(controller: &mut DialogController) -> bool {
    skirmish_list_open(controller) && controller.gui_mut().close_popup()
}

pub fn handle_skirmish_shell_mouse_wheel(
    renderer: &RendererState,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    dialogs: &mut DialogController,
    maps: &Maps,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    cursor: (i32, i32),
    lines: f32,
) -> bool {
    if let Some(moved) = saved_browser_wheel(skirmish_shell, lines) {
        return moved;
    }
    if skirmish_shell.choose_map_modal().is_some() {
        return handle_choose_map_wheel(renderer, chrome, skirmish_shell, dialogs, cursor, lines);
    }
    if let Some(open) = skirmish_shell.game_options_mut() {
        if open.page_count() > 1 {
            if lines < 0.0 {
                open.next_page();
            } else if lines > 0.0 {
                open.prev_page();
            }
        }
        return true;
    }
    if skirmish_shell.validation_modal().is_some() {
        return true;
    }
    let layout = skirmish_layout(renderer, chrome.screen(), skirmish_shell, maps);
    let labels = crate::app::frontend::skirmish_shell_render::skirmish_labels(
        skirmish_shell,
        maps,
        rules,
        strings,
    );
    crate::ui::skirmish_shell::page::wheel(
        dialogs,
        skirmish_shell,
        &layout,
        maps.catalog().shell_maps(),
        &labels,
        lines,
    )
}

#[cfg(all(test, tests_app_frontend_pages))]
mod tests {
    use super::*;

    fn write_loose_map(dir: &std::path::Path, file_name: &str, display_name: &str) {
        std::fs::write(
            dir.join(file_name),
            format!("[Basic]\nName={display_name}\nGameMode=standard\n"),
        )
        .expect("write loose map");
    }

    fn synthetic_record(file_name: &str) -> crate::map::skirmish_scenarios::SkirmishScenarioRecord {
        let ini =
            crate::rules::ini_parser::IniFile::from_str(&format!("[Basic]\nName={file_name}\n"));
        crate::map::skirmish_scenarios::SkirmishScenarioRecord::concrete_from_ini(
            0,
            crate::map::skirmish_scenarios::SkirmishScenarioSource::LooseMap(file_name.to_string()),
            file_name,
            &ini,
        )
    }

    #[test]
    fn rescan_lists_a_map_copied_after_launch_without_duplicating_rows() {
        use crate::assets::asset_manager::test_support::audio_test_install;
        use crate::assets::asset_manager::{AssetManager, MediaArchiveMode};

        let install = audio_test_install("skirmish-map-reload");
        write_loose_map(install.path(), "ALPHA.YRM", "Alpha");
        let mut assets = AssetManager::new(install.path(), MediaArchiveMode::STOCK_DIGITAL)
            .expect("synthetic install");

        let launch =
            scan_skirmish_records(install.path(), &mut assets, None).expect("launch scan");
        assert_eq!(
            launch
                .iter()
                .filter(|record| record.file_name.eq_ignore_ascii_case("ALPHA.YRM"))
                .count(),
            1
        );

        write_loose_map(install.path(), "BRAVO.YRM", "Bravo");
        let reloaded = scan_skirmish_records(install.path(), &mut assets, None)
            .expect("rescan through the same manager");
        assert_eq!(
            reloaded
                .iter()
                .filter(|record| record.file_name.eq_ignore_ascii_case("ALPHA.YRM"))
                .count(),
            1,
            "rescanning must not duplicate the launch rows"
        );
        assert_eq!(
            reloaded
                .iter()
                .filter(|record| record.file_name.eq_ignore_ascii_case("BRAVO.YRM"))
                .count(),
            1,
            "the copied map is listed without restarting"
        );
    }

    #[test]
    fn selection_follows_the_file_not_the_stale_index() {
        let records = [
            synthetic_record("ALPHA.YRM"),
            synthetic_record("BRAVO.YRM"),
            synthetic_record("CHARLIE.YRM"),
        ];
        assert_eq!(
            remap_record_index(Some("CHARLIE.YRM"), Some(0), &records),
            Some(2)
        );
        assert_eq!(remap_record_index(None, Some(2), &records), Some(2));

        let shorter = [synthetic_record("ALPHA.YRM"), synthetic_record("BRAVO.YRM")];
        assert_eq!(
            remap_record_index(Some("CHARLIE.YRM"), Some(2), &shorter),
            Some(1),
            "a removed map falls back to a surviving index"
        );
        assert_eq!(
            remap_record_index(Some("BRAVO.YRM"), Some(0), &[]),
            None
        );
    }

    #[test]
    fn replace_catalog_preserves_active_random_map_sentinel() {
        use crate::map::skirmish_scenarios::{SkirmishScenarioKind, SkirmishScenarioRecord};

        let initial = vec![
            synthetic_record("ALPHA.YRM"),
            SkirmishScenarioRecord::random_map_sentinel(1, "Random Map", 4),
        ];
        let mut maps = Maps::new(ScenarioCatalog::from_records(initial), Vec::new());

        maps.replace_catalog(vec![
            synthetic_record("ALPHA.YRM"),
            synthetic_record("BRAVO.YRM"),
        ]);

        let records = maps.catalog().records();
        assert_eq!(records.len(), 3);
        assert_eq!(records[2].kind, SkirmishScenarioKind::RandomMapSentinel);
        assert_eq!(records[2].source_ordinal, 2);
        assert!(records[2].file_name.eq_ignore_ascii_case("RandMap.Sed"));
        assert_eq!(
            remap_record_index(Some("RandMap.Sed"), Some(1), records),
            Some(2)
        );
    }

    #[test]
    fn reload_remaps_skirmish_and_runtime_indices_for_cancel() {
        let mut shell_art = ShellArt::default();
        let preview = crate::app::frontend::shell_art::EmptyMapPreview {
            map: 1,
            hd_setting: false,
            preview_box: (200, 150),
            menus_draw: false,
        };
        shell_art.show_empty_map_preview(preview);
        assert!(shell_art.shows_empty_map_preview(preview));

        let mut shell = SkirmishShellState::default();
        shell.set_selected_map_idx(1);
        let mut runtime = MultiplayerShellRuntime::initialize(
            0x0412_0003,
            &mut ProcessAssets::new(
                crate::assets::asset_manager::MediaArchiveMode::STOCK_DIGITAL,
                false,
            ),
            None,
            None,
            None,
            crate::app::frontend::skirmish_session::skirmish_global_defaults(&shell),
        );
        runtime.set_scenario_index(1);

        let catalog = ScenarioCatalog::from_records(vec![
            synthetic_record("AARDVARK.YRM"),
            synthetic_record("ALPHA.YRM"),
            synthetic_record("BRAVO.YRM"),
        ]);
        let chooser_index = remap_reloaded_catalog_selections(
            Some(&mut shell_art),
            &mut shell,
            &mut runtime,
            &catalog,
            Some("BRAVO.YRM"),
            Some("BRAVO.YRM"),
            Some("BRAVO.YRM"),
            Some(1),
        );

        assert_eq!(chooser_index, Some(2));
        assert_eq!(shell.selected_map_idx(), 2);
        assert_eq!(runtime.scenario_index(), 2);
        assert!(
            !shell_art.shows_empty_map_preview(preview),
            "reloading the catalog must clear the index-keyed preview cache"
        );
    }

    #[test]
    fn remap_never_lands_on_online_rows_on_tail_clamp_or_filename_collision() {
        let mut online_tail = synthetic_record("ONLINE_EXTRA.MAP");
        online_tail.source =
            crate::map::skirmish_scenarios::SkirmishScenarioSource::Online("aaaa".to_string());
        let mut online_same_name = synthetic_record("DELETED_LOCAL.YRM");
        online_same_name.source =
            crate::map::skirmish_scenarios::SkirmishScenarioSource::Online("bbbb".to_string());

        let records = [
            synthetic_record("ALPHA.YRM"),
            synthetic_record("BRAVO.YRM"),
            online_tail,
            online_same_name,
        ];

        // Tail clamp: deleted local map previously at index 2 must clamp back
        // to local index 1, never onto the appended Online row at index 2.
        assert_eq!(
            remap_record_index(Some("GONE.YRM"), Some(2), &records),
            Some(1)
        );
        // Filename collision: deleted local copy whose library entry re-joined
        // as Online must not match the un-downloaded Online row at index 3.
        assert_eq!(
            remap_record_index(Some("DELETED_LOCAL.YRM"), Some(2), &records),
            Some(1)
        );
        // Only Online rows present: returns None rather than selecting Online.
        assert_eq!(
            remap_record_index(Some("DELETED_LOCAL.YRM"), Some(0), &records[2..]),
            None
        );
    }

    #[test]
    fn reload_fits_ai_rows_when_fallback_map_has_lower_capacity() {
        let mut four_player = synthetic_record("BIG.YRM");
        four_player.player_capacity = 4;
        let mut two_player = synthetic_record("SMALL.YRM");
        two_player.player_capacity = 2;

        let initial_catalog = ScenarioCatalog::from_records(vec![two_player.clone(), four_player]);
        let mut shell = SkirmishShellState::default();
        shell.set_selected_map_idx(1);
        crate::ui::skirmish_shell::initialize_rows_for_selected_map(
            &mut shell,
            initial_catalog.shell_maps(),
        );
        // Occupy 3 AI opponents (4 total players) on BIG.YRM.
        for slot in 0..3 {
            shell.opponents_mut()[slot].enabled = true;
            shell.opponents_mut()[slot].row_type =
                crate::ui::skirmish_shell::SkirmishAiRowType::Easy;
        }
        shell.set_player_start_position(crate::skirmish_launch::LaunchStartPosition::Position(3));
        shell.opponents_mut()[0].start_position =
            crate::skirmish_launch::LaunchStartPosition::Position(2);
        assert!(crate::ui::skirmish_shell::ai_rows_beyond_limit_occupied(
            shell.opponents(),
            2
        ));

        let mut runtime = MultiplayerShellRuntime::initialize(
            0x0412_0003,
            &mut ProcessAssets::new(
                crate::assets::asset_manager::MediaArchiveMode::STOCK_DIGITAL,
                false,
            ),
            None,
            None,
            None,
            crate::app::frontend::skirmish_session::skirmish_global_defaults(&shell),
        );
        runtime.set_scenario_index(1);

        // BIG.YRM is deleted; reload falls back to 2-player SMALL.YRM at index 0.
        let reloaded_catalog = ScenarioCatalog::from_records(vec![two_player]);
        remap_reloaded_catalog_selections(
            None,
            &mut shell,
            &mut runtime,
            &reloaded_catalog,
            Some("BIG.YRM"),
            Some("BIG.YRM"),
            Some("BIG.YRM"),
            Some(1),
        );

        assert_eq!(shell.selected_map_idx(), 0);
        assert!(
            !crate::ui::skirmish_shell::ai_rows_beyond_limit_occupied(shell.opponents(), 2),
            "hidden AI rows beyond the fallback map's capacity must be cleared"
        );
        assert_eq!(
            shell.player_start_position(),
            crate::skirmish_launch::LaunchStartPosition::Auto,
            "the player's start past the fallback map's capacity must reset"
        );
        assert_eq!(
            shell.opponents()[0].start_position,
            crate::skirmish_launch::LaunchStartPosition::Auto,
            "an AI start past the fallback map's capacity must reset"
        );
    }

    #[test]
    fn client_install_catalog_skips_rescan_to_keep_downloaded_maps() {
        use crate::assets::asset_manager::test_support::audio_test_install;
        use crate::assets::asset_manager::{AssetManager, MediaArchiveMode};
        use crate::map::source::test_support::TestDirectory;

        let install = audio_test_install("skirmish-rescan-policy");
        let regular = AssetManager::new(install.path(), MediaArchiveMode::STOCK_DIGITAL)
            .expect("regular install");
        assert!(should_rescan_skirmish_catalog(&regular));

        let mod_dir = TestDirectory::new("skirmish-rescan-client-mod");
        for dir in ["Resources", "INI", "Maps/Standard"] {
            std::fs::create_dir_all(mod_dir.path().join(dir)).expect("create client mod dir");
        }
        mod_dir.write(
            "Resources/ClientDefinitions.ini",
            b"[Settings]\nMPMapsPath=INI\\MPMaps.ini\n",
        );
        mod_dir.write(
            "INI/MPMaps.ini",
            b"[GameModes]\n0=Standard\n[MultiMaps]\n0=Maps\\Standard\\alpha\n\
              [Maps\\Standard\\alpha]\nDescription=Alpha\nMaxPlayers=2\nGameModes=Standard\n",
        );
        mod_dir.write(
            "Maps/Standard/alpha.map",
            b"[Waypoints]\n0=10005\n1=20015\n",
        );
        mod_dir.write(
            "MPModesMD.ini",
            b"[Battle]\n1=GUI:Battle,STT:ModeBattle,MPBattleMD.ini,standard,true\n",
        );
        let folder = crate::util::mod_package::ModFolder::open(mod_dir.path(), None)
            .expect("open mod folder");
        let definition =
            crate::assets::mod_definition::ModDefinition::read(&folder).expect("read mod");
        let resources = crate::assets::asset_manager::mod_resources(
            &folder,
            &definition,
            &crate::util::ini_roots::IniRootConfig::default(),
        )
        .expect("mod resources");
        let client_assets = AssetManager::with_mod(
            install.path(),
            Some(mod_dir.path()),
            MediaArchiveMode::STOCK_DIGITAL,
        )
        .expect("open mod assets")
        .with_mod_sources(&resources);
        assert!(client_assets.client_install().is_some());
        assert!(
            !should_rescan_skirmish_catalog(&client_assets),
            "ClientInstall catalogs stay static so downloaded Online maps survive Choose Map reopen"
        );
    }

    #[test]
    fn profile_choice_hover_help_uses_description_and_falls_back_when_empty() {
        use crate::ui::skirmish_shell::{
            SkirmishComboId, SkirmishComboItem, SkirmishHoverTarget, SkirmishProfileChoice,
        };
        let mut state = SkirmishShellState::default();
        state.set_profile_choices(vec![
            SkirmishProfileChoice {
                id: "default".into(),
                label: "Default".into(),
                description: "  Standard settings.  ".into(),
                description_key: Some("VERA:ProfileDescDefault"),
                active: true,
            },
            SkirmishProfileChoice {
                id: "custom-blank".into(),
                label: "Custom".into(),
                description: "   ".into(),
                description_key: None,
                active: false,
            },
        ]);
        assert_eq!(
            profile_choice_hover_help(
                Some(SkirmishHoverTarget::ComboItem {
                    id: SkirmishComboId::ProfileMenu,
                    item: SkirmishComboItem::ProfileChoice(0),
                }),
                &state,
            ),
            Some("Standard settings.".into())
        );
        assert_eq!(
            profile_choice_hover_help(
                Some(SkirmishHoverTarget::ComboItem {
                    id: SkirmishComboId::ProfileMenu,
                    item: SkirmishComboItem::ProfileChoice(1),
                }),
                &state,
            ),
            None
        );
        assert_eq!(
            profile_choice_hover_help(
                Some(SkirmishHoverTarget::ComboItem {
                    id: SkirmishComboId::ProfileMenu,
                    item: SkirmishComboItem::CustomizeProfiles,
                }),
                &state,
            ),
            None
        );
    }

    #[test]
    fn copilot_download_decline_cannot_reactivate_a_manually_removed_pick() {
        let answer = |yes, selected: &str| {
            CopilotPick::after_download("Helper.wasm".into(), yes, selected)
        };
        assert!(matches!(
            answer(false, "HELPER.wasm"),
            Some(CopilotPick::File(file)) if file.is_empty()
        ));
        assert!(answer(false, "Other.wasm").is_none());
        assert!(answer(false, "").is_none());
        assert!(matches!(
            answer(true, "Other.wasm"),
            Some(CopilotPick::Use(file)) if file == "Helper.wasm"
        ));
    }

    #[test]
    fn selecting_a_copilot_and_granting_automation_are_separate() {
        let dir = crate::assets::asset_manager::test_support::TestDirectory::new(
            "skirmish-copilot-selection",
        );
        let installed = vec!["autoplay_copilot.wasm".to_owned()];
        let mut process_assets = ProcessAssets::new(
            crate::assets::asset_manager::MediaArchiveMode::STOCK_DIGITAL,
            false,
        );
        let mut settings = RetailOptionsProfile::default();
        let mut skirmish_shell = SkirmishShellState::default();
        crate::app::persistence::play_profiles::refresh_skirmish_profile_choices(
            Some(dir.path()),
            None,
            &mut skirmish_shell,
            &settings,
        );
        assert!(settings.copilot().is_empty());
        assert!(!settings.automation_allowed());
        assert!(!skirmish_shell.shows_copilot_menu());
        assert!(skirmish_shell.shows_game_options_button());
        assert!(skirmish_shell.profile_choices().is_empty());

        let forked = apply_skirmish_copilot_selection(
            Some(dir.path()),
            None,
            &installed,
            &mut skirmish_shell,
            &mut process_assets,
            &mut settings,
            CopilotPick::File("autoplay_copilot.wasm".into()),
        );
        assert_eq!(settings.copilot(), "autoplay_copilot.wasm");
        assert!(
            !settings.automation_allowed(),
            "Picking a module must not grant automated orders"
        );
        assert_eq!(skirmish_shell.selected_copilot(), "autoplay_copilot.wasm");
        assert!(!skirmish_shell.shows_copilot_menu());
        assert!(skirmish_shell.shows_game_options_button());
        assert!(skirmish_shell.profile_choices().is_empty());
        assert!(forked.is_none());

        // Only the explicit permission row can turn on automated orders.
        apply_skirmish_copilot_selection(
            Some(dir.path()),
            None,
            &installed,
            &mut skirmish_shell,
            &mut process_assets,
            &mut settings,
            CopilotPick::ToggleAutomation,
        );
        assert!(settings.automation_allowed() && skirmish_shell.automation_allowed());
        assert!(skirmish_shell.shows_copilot_menu());
        // Removing the co-pilot leaves a separately granted permission alone.
        apply_skirmish_copilot_selection(
            Some(dir.path()),
            None,
            &installed,
            &mut skirmish_shell,
            &mut process_assets,
            &mut settings,
            CopilotPick::File(String::new()),
        );
        assert!(settings.copilot().is_empty());
        assert!(settings.automation_allowed());

        // The permission left behind is revoked in Options, not here.
        assert!(!skirmish_shell.shows_copilot_menu());
        apply_skirmish_copilot_selection(
            Some(dir.path()),
            None,
            &[],
            &mut skirmish_shell,
            &mut process_assets,
            &mut settings,
            CopilotPick::ToggleAutomation,
        );
        assert!(!settings.automation_allowed());
        assert!(!skirmish_shell.shows_copilot_menu());

        // Get Mods' Yes grants both, also where the permission is on already.
        for _ in 0..2 {
            apply_skirmish_copilot_selection(
                Some(dir.path()),
                None,
                &installed,
                &mut skirmish_shell,
                &mut process_assets,
                &mut settings,
                CopilotPick::Use("autoplay_copilot.wasm".into()),
            );
            assert_eq!(settings.copilot(), "autoplay_copilot.wasm");
            assert!(settings.automation_allowed());
            assert!(process_assets.personal_rules().automation_allowed());
            assert!(skirmish_shell.shows_copilot_menu());
        }

        // Missing or invalid filenames must not flip automation on.
        let mut fresh = RetailOptionsProfile::default();
        let mut fresh_shell = SkirmishShellState::default();
        apply_skirmish_copilot_selection(
            Some(dir.path()),
            None,
            &[],
            &mut fresh_shell,
            &mut process_assets,
            &mut fresh,
            CopilotPick::Use("Removed.wasm".into()),
        );
        assert!(fresh.copilot().is_empty());
        assert!(!fresh.automation_allowed());
        apply_skirmish_copilot_selection(
            Some(dir.path()),
            None,
            &installed,
            &mut fresh_shell,
            &mut process_assets,
            &mut fresh,
            CopilotPick::File("missing_copilot.wasm".into()),
        );
        assert_eq!(fresh.copilot(), "missing_copilot.wasm");
        assert_eq!(fresh_shell.copilot_files(), ["autoplay_copilot.wasm"]);
        assert!(!fresh_shell.shows_copilot_menu());
        assert!(!fresh.automation_allowed());

        apply_skirmish_copilot_selection(
            Some(dir.path()),
            None,
            &installed,
            &mut fresh_shell,
            &mut process_assets,
            &mut fresh,
            CopilotPick::File("../bad.wasm".into()),
        );
        assert!(fresh.copilot().is_empty());
        assert!(!fresh.automation_allowed());
    }
}
