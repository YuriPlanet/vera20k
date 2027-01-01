//! In-battle Diplomacy dialog: entry resolution, live house row projection,
//! alliance command scheduling, and pointer input (`Layer::Menus`).

use super::dialog_page::InGameDialog;
use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::input::menus_state::MatchMenusState;
use crate::app::input::messages::MatchMessagesState;
use crate::app::input::state::MatchInputState;
use crate::app::maps::Maps;
use crate::app::match_runtime::scenario_pause::held_session_mode;
use crate::app::match_runtime::session::{MatchSession, SessionMode, map_display_name};
use crate::app::match_runtime::sim_host::{SimHost, SimWrite};
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::house_ui::HouseUiSources;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::shell_rules::{RulesSource, ShellRules, active_rules};
use crate::app::strings::Strings;
use crate::app::ui_sound::{UiSound, UiSounds, play_ui_sounds};
use crate::map::source::LoadedMapSource;
use crate::rules::rule_policy::RulePolicy;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::{Command, HouseController};
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::scenario_session::ExecutionTopology;
use crate::sim::stand_in::AiDifficulty;
use crate::sim::world::Simulation;
use crate::ui::game_screen::GameScreen;
use crate::ui::pause_menu::InGameMenuState;
use crate::ui::shell::diplomacy::{
    self, DIPLOMACY_ROWS, DiplomacyAlliesBox, DiplomacyChatBox, DiplomacyControl, DiplomacyLayout,
    DiplomacyPlayedBy, DiplomacyRow, DiplomacyView, diplomacy_layout,
};
use crate::ui::shell::page::PageEvent;

/// Which control requested the Diplomacy / Mission Briefing dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiplomacyRequest {
    /// Sidebar Diplomacy button.
    SidebarButton,
    /// Tab hotkey fallback.
    Hotkey,
}

/// Which modal state a Diplomacy request maps to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestedState {
    Nothing,
    Diplomacy,
    MissionBriefing,
}

/// Decide whether a Diplomacy request opens Diplomacy, Mission Briefing, or
/// nothing for the active topology and rule policy.
pub fn requested_state(
    request: DiplomacyRequest,
    topology: ExecutionTopology,
    rule_policy: RulePolicy,
) -> RequestedState {
    match request {
        DiplomacyRequest::Hotkey if rule_policy.uses_campaign_diplomacy() => {
            RequestedState::Nothing
        }
        DiplomacyRequest::Hotkey => RequestedState::Diplomacy,
        DiplomacyRequest::SidebarButton
            if rule_policy.uses_campaign_diplomacy()
                || (topology.is_lockstep()
                    && rule_policy.restates_mission_for_network_diplomacy()) =>
        {
            RequestedState::MissionBriefing
        }
        DiplomacyRequest::SidebarButton => RequestedState::Diplomacy,
    }
}

/// Prepare any briefing text and return the menu state to enter for `request`.
pub fn open_plan(
    session: &MatchSession,
    sim_runtime: &SimHost,
    loaded_map_source: Option<&LoadedMapSource>,
    process_assets: &ProcessAssets,
    strings: &Strings,
    menus: &mut MatchMenusState,
    request: DiplomacyRequest,
) -> Option<InGameMenuState> {
    let mode = held_session_mode(session, sim_runtime.runtime().map(|rt| rt.simulation.session()));
    let (topology, rule_policy) = sim_runtime.runtime().map_or_else(
        || (mode.execution_topology(), mode.stock_rule_policy(None)),
        |runtime| {
            let session = runtime.simulation.session();
            (session.execution_topology(), session.rule_policy())
        },
    );
    if request == DiplomacyRequest::SidebarButton
        && topology.is_lockstep()
        && rule_policy.restates_mission_for_network_diplomacy()
        && crate::app::input::briefing_diplomacy::prepare(
            session,
            sim_runtime,
            loaded_map_source,
            process_assets,
            strings,
            menus,
        )
    {
        return Some(InGameMenuState::MissionBriefing);
    }
    match requested_state(request, topology, rule_policy) {
        RequestedState::Nothing => None,
        RequestedState::Diplomacy => Some(InGameMenuState::Diplomacy),
        RequestedState::MissionBriefing => {
            crate::app::input::restate::prepare(sim_runtime, process_assets, strings, menus)
                .then_some(InGameMenuState::MissionBriefing)
        }
    }
}

/// Per-match switches read alongside the simulation houses when building rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiplomacyRules<'a> {
    /// Rules `AlliesAllowed`, layered through the active mode INI.
    pub allies_allowed: bool,
    /// Online quick cooperative match.
    pub quick_coop: bool,
    /// Local player is defeated or observing.
    pub local_inactive: bool,
    /// Chat receive mask indexed by house order.
    pub listeners: &'a [bool],
}

/// Resolved diplomacy rows and column-header visibility flags.
pub struct ResolvedRows {
    pub rows: Vec<Option<DiplomacyRow>>,
    pub allies_header: bool,
    pub chat_header: bool,
}

fn house_for_row(row: usize, player_index: usize) -> usize {
    match row {
        0 => player_index,
        row if row == player_index => 0,
        row => row,
    }
}

/// Build the full list of diplomacy rows from the simulation state.
pub fn resolve_rows(
    sim: &Simulation,
    rules: &RuleSet,
    switches: DiplomacyRules,
    sources: &HouseUiSources<'_>,
    country_name: impl Fn(InternedId) -> Option<String>,
) -> ResolvedRows {
    let empty = ResolvedRows {
        rows: Vec::new(),
        allies_header: false,
        chat_header: false,
    };
    let order = sim.houses().order();
    let rule_policy = sim.session().rule_policy();
    let Some(local) = sim.session().current_house() else {
        return empty;
    };
    let Some(player_index) = sim.houses().index_of(local) else {
        return empty;
    };
    let allied = |asker, other| {
        crate::sim::combat::combat_weapon::is_ally_by_object(
            Some(sim.house_alliances()),
            sim.interner(),
            asker,
            other,
        )
    };
    let multiplay = |house: InternedId| {
        sim.houses()
            .get(&house)
            .and_then(|state| state.country())
            .is_some_and(|country| rules.country_multiplay(sim.interner().resolve(country)))
    };
    let house_for_row = |row| house_for_row(row, player_index);
    let allies_shown =
        switches.allies_allowed && !sim.session().is_observer_house(local) && !switches.quick_coop;
    let mut allies_header = false;
    let mut chat_header = false;
    let mut rows: Vec<_> = (0..order.len().max(DIPLOMACY_ROWS))
        .map(|row| {
            let house = *order.get(house_for_row(row))?;
            let state = sim.houses().get(&house)?;
            if !multiplay(house) {
                return None;
            }
            let human = state.is_controlled_by_human(rule_policy);
            let allies = (row > 0 && allies_shown).then(|| {
                allies_header = true;
                DiplomacyAlliesBox {
                    checked: allied(local, house),
                    partner: allied(house, local),
                    enabled: !switches.local_inactive && human,
                }
            });
            if row > 0 && human {
                chat_header = true;
            }
            let chat = (row > 0 && human && !state.left_game()).then(|| DiplomacyChatBox {
                checked: switches.local_inactive
                    || switches
                        .listeners
                        .get(house_for_row(row))
                        .copied()
                        .unwrap_or(false),
                enabled: !switches.local_inactive,
            });
            if house != local && state.multiplay_passive() {
                return Some(DiplomacyRow {
                    insignia: None,
                    name: String::new(),
                    rgb: [0; 3],
                    kills: None,
                    allies,
                    chat,
                });
            }
            let is_observer = sim.session().is_observer_house(house);
            let named = |name| sources.named_scheme_rgb(name).unwrap_or([0xFF; 3]);
            let rgb = if is_observer {
                named("LightGrey")
            } else if state.is_defeated() {
                named("Grey")
            } else {
                sources.text_rgb(sim, house)
            };
            let insignia = if is_observer {
                crate::app::frontend::shell_layout::flag_pcx_for_side_item_data(-3)
                    .map(str::to_owned)
            } else {
                state
                    .country()
                    .and_then(|country| {
                        rules.country_flag_surface(sim.interner().resolve(country))
                    })
                    .or_else(|| {
                        state
                            .country()
                            .and_then(|country| {
                                rules.country_index(sim.interner().resolve(country))
                            })
                            .and_then(|index| {
                                crate::app::frontend::shell_layout::flag_pcx_for_side_item_data(
                                    i32::from(index.0),
                                )
                            })
                            .map(str::to_owned)
                    })
            };
            Some(DiplomacyRow {
                insignia,
                name: sources.ui_name(sim, house, state.country(), &country_name),
                rgb,
                kills: Some(state.stats().kills() as i32),
                allies: allies.filter(|_| !state.is_defeated()),
                chat,
            })
        })
        .collect();
    // Neutral/Special houses after the playable houses must not add a blank page.
    while rows.len() > DIPLOMACY_ROWS && rows.last().is_some_and(Option::is_none) {
        rows.pop();
    }
    ResolvedRows {
        rows,
        allies_header,
        chat_header,
    }
}

/// Build the visible Diplomacy page view from the running match.
pub fn view(
    session: &MatchSession,
    sim_runtime: &SimHost,
    messages: &MatchMessagesState,
    presentation: &MatchPresentationState,
    menus: &MatchMenusState,
    maps: &Maps,
    rules: Option<&RuleSet>,
    strings: &Strings,
    taunts_on: Option<bool>,
    skirmish_selected_map_name: Option<&str>,
) -> DiplomacyView {
    let mut view = DiplomacyView::default();
    let mode = held_session_mode(session, sim_runtime.runtime().map(|rt| rt.simulation.session()));
    let (Some(sim), Some(rules)) = (sim_runtime.runtime().map(|runtime| &runtime.simulation), rules)
    else {
        return view;
    };
    let computer = strings.text("TXT_COMPUTER");
    let listeners: Vec<_> = (0..sim.houses().order().len())
        .map(|index| messages.chat().listens(index))
        .collect();
    let switches = DiplomacyRules {
        allies_allowed: rules.general.allies_allowed,
        quick_coop: mode == SessionMode::Wol
            && session
                .network_wol_start()
                .is_some_and(|terms| terms.quick_coop),
        local_inactive: sim.local_player_defeated(),
        listeners: &listeners,
    };
    let mut resolved = resolve_rows(
        sim,
        rules,
        switches,
        &HouseUiSources::new(
            presentation.house_color_map(),
            Some(rules),
            strings.table(),
            &computer,
        ),
        |country| {
            crate::app::presentation::house_ui::country_display_name(
                Some(rules),
                strings.table(),
                sim,
                country,
            )
        },
    );
    if messages.chat_box_on() {
        view.chat_mutes = true;
        let player = sim
            .session()
            .current_house()
            .and_then(|local| sim.houses().index_of(local));
        for (index, row) in resolved.rows.iter_mut().enumerate() {
            if let (Some(player), Some(chat)) =
                (player, row.as_mut().and_then(|row| row.chat.as_mut()))
            {
                let house = house_for_row(index, player);
                chat.checked &= !super::chat::house_muted(messages, session, sim_runtime, house);
            }
        }
    }
    let paging = menus.diplomacy_page();
    let range = paging.range(resolved.rows.len(), DIPLOMACY_ROWS);
    view.first_row = range.start;
    view.page_index = paging.index(resolved.rows.len(), DIPLOMACY_ROWS);
    view.page_count = crate::ui::shell::paging::RowPage::count(resolved.rows.len(), DIPLOMACY_ROWS);
    view.rows =
        std::array::from_fn(|slot| resolved.rows.get(range.start + slot).cloned().flatten());
    view.allies_header = resolved.allies_header;
    view.chat_header = resolved.chat_header;
    if mode.execution_topology().is_lockstep() {
        view.mode_name = session
            .network_setup()
            .and_then(|launch| crate::skirmish_modes::mode_by_id(maps.modes(), launch.mode.id))
            .map(|mode| strings.text(&mode.ui_name_key));
    }
    view.taunts = taunts_on;
    view.map_name = if mode.execution_topology().is_lockstep() {
        map_display_name(maps.catalog(), session)
    } else {
        skirmish_selected_map_name
    }
    .unwrap_or_default()
    .to_string();
    view.played_by = played_by(sim, menus.base_pick());
    view
}

/// VERA: the computers a player can hand their own base to, in the list's
/// order after the player themself.
const LEVELS: [AiDifficulty; 4] = [
    AiDifficulty::Easy,
    AiDifficulty::Normal,
    AiDifficulty::Hard,
    AiDifficulty::Vera,
];

/// VERA: the list's row for who plays `house` now.
fn played_by_row(house: &HouseState) -> usize {
    house
        .stand_in_level()
        .and_then(|level| LEVELS.iter().position(|row| *row == level))
        .map_or(0, |level| level + 1)
}

/// VERA: who plays the player's own base, for the page's list: the player or
/// a computer at one of [`LEVELS`], and `pick` once they chose another.
/// `None` outside an offline skirmish, for an observer and once the base has
/// fallen, where nothing can change hands.
fn played_by(sim: &Simulation, pick: Option<usize>) -> Option<DiplomacyPlayedBy> {
    let session = sim.session();
    let house = sim.houses().get(&session.current_house()?)?;
    if !session.is_offline_skirmish()
        || session.is_observer_view()
        || house.is_defeated()
        || !house.is_player_seat()
    {
        return None;
    }
    // The lobby's names call these computers enemies.
    let levels = LEVELS.map(|level| match level {
        AiDifficulty::Easy => "VERA:BasePlayedByEasy",
        AiDifficulty::Normal => "VERA:BasePlayedByMedium",
        AiDifficulty::Hard => "VERA:BasePlayedByBrutal",
        AiDifficulty::Vera => "VERA:DifficultyVera",
    });
    Some(DiplomacyPlayedBy {
        names: std::iter::once("VERA:BasePlayedByYou")
            .chain(levels)
            .map(crate::i18n::tr)
            .collect(),
        selected: pick.unwrap_or_else(|| played_by_row(house)),
    })
}

/// VERA: the page closed with `row` of the list picked: the order that hands
/// the player's own base to the computer at that level, or back to them.
pub fn hand_base_over(sim_runtime: &mut SimHost, row: usize) {
    let controller = match row.checked_sub(1) {
        None => HouseController::Player,
        Some(level) => match LEVELS.get(level) {
            Some(level) => HouseController::Computer {
                level: level.seat_code() as u8,
            },
            None => return,
        },
    };
    let Some(local) = crate::app::input::commands::preferred_command_owner(sim_runtime) else {
        return;
    };
    let Some(runtime) = sim_runtime.write_sim(SimWrite::Command) else {
        return;
    };
    let sim = &mut runtime.simulation;
    let Some((index, house)) = sim.session().current_house().and_then(|owner| {
        let houses = sim.houses();
        Some((houses.index_of(owner)?, houses.get(&owner)?))
    }) else {
        return;
    };
    if played_by_row(house) == row {
        return;
    }
    crate::app::input::commands::schedule_command_in_sim(
        sim,
        &local,
        Command::HandOver {
            house_index: index as i32,
            controller,
        },
    );
}

/// Diplomacy dialog descriptor: title and Return as the lower right button.
pub const DIALOG: InGameDialog = InGameDialog {
    id: diplomacy::DIALOG,
    title: Some(diplomacy::TITLE_LABEL),
    lower: (0x423, diplomacy::RETURN_LABEL),
    label: "Active Diplomacy Shell 73",
    controller: super::dialog_page::InGameDialogController::Shared,
    own_checkbox_sound: true,
    help_under_held: false,
    help_fallback: |_| "",
};

pub fn layout(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    sim_runtime: &SimHost,
    presentation: &MatchPresentationState,
    menus: &MatchMenusState,
    rules: Option<&RuleSet>,
    settings: &RetailOptionsProfile,
) -> Option<DiplomacyLayout> {
    super::dialog_page::layout(
        platform,
        renderer,
        screen,
        sim_runtime,
        presentation,
        menus,
        rules,
        settings,
        diplomacy_layout,
    )
}

/// Synchronize the Diplomacy dialog's nodes before painting.
pub fn sync(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    session: &MatchSession,
    sim_runtime: &SimHost,
    messages: &MatchMessagesState,
    presentation: &mut MatchPresentationState,
    menus: &mut MatchMenusState,
    maps: &Maps,
    rules: Option<&RuleSet>,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    taunts_on: Option<bool>,
    skirmish_selected_map_name: Option<&str>,
) -> Option<(DiplomacyLayout, DiplomacyView)> {
    let layout = layout(
        platform,
        renderer,
        screen,
        sim_runtime,
        presentation,
        menus,
        rules,
        settings,
    )?;
    let view = view(
        session,
        sim_runtime,
        messages,
        presentation,
        menus,
        maps,
        rules,
        strings,
        taunts_on,
        skirmish_selected_map_name,
    );
    let rect = |id| view.rect(&layout, id);
    let sync = |gui: &mut vera20k_gui::Gui, root| view.sync(&layout, gui, root);
    DIALOG.sync(presentation, menus, diplomacy::spec, rect, sync);
    Some((layout, view))
}

/// Host effects emitted by one Diplomacy pointer event.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct DiplomacyPointerEffect {
    /// Return button activated; close the in-game menu.
    pub close_menu: bool,
    /// Updated TauntsOn toggle state when toggled by the user.
    pub set_taunts: Option<bool>,
}

/// Route one pointer message (`down`: `None` for move) on the Diplomacy dialog.
pub fn pointer(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    session: &MatchSession,
    sim_runtime: &mut SimHost,
    input: &MatchInputState,
    messages: &mut MatchMessagesState,
    presentation: &mut MatchPresentationState,
    menus: &mut MatchMenusState,
    maps: &Maps,
    rules_source: RulesSource,
    shell_rules: &ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    audio: &mut AppAudioRuntime,
    settings: &RetailOptionsProfile,
    taunts_on: Option<bool>,
    skirmish_selected_map_name: Option<&str>,
    down: Option<bool>,
) -> DiplomacyPointerEffect {
    let mut effect = DiplomacyPointerEffect::default();
    let (view, events) = {
        let rules = active_rules(rules_source, shell_rules, sim_runtime.rules());
        let Some(layout) = layout(
            platform,
            renderer,
            screen,
            sim_runtime,
            presentation,
            menus,
            rules,
            settings,
        ) else {
            return effect;
        };
        let view = view(
            session,
            sim_runtime,
            messages,
            presentation,
            menus,
            maps,
            rules,
            strings,
            taunts_on,
            skirmish_selected_map_name,
        );
        let rect = |id| view.rect(&layout, id);
        let sync = |gui: &mut vera20k_gui::Gui, root| view.sync(&layout, gui, root);
        let mut sounds = UiSounds::default();
        let events = DIALOG.route(
            platform,
            renderer,
            screen,
            input,
            presentation,
            menus,
            &mut sounds,
            settings,
            down,
            diplomacy::spec,
            rect,
            sync,
        );
        play_ui_sounds(
            rules,
            process_assets.audio_catalog(),
            &mut audio.sfx_player,
            sounds,
        );
        (view, events)
    };
    let mut current_taunts = taunts_on;
    for event in events {
        if let PageEvent::Picked(id, row) = event {
            if id == DiplomacyControl::PlayedBy.id()
                && let Ok(row) = usize::try_from(row)
            {
                menus.set_base_pick(row);
            }
            continue;
        }
        let (PageEvent::Activated(id) | PageEvent::Toggled(id, _)) = event else {
            continue;
        };
        match DiplomacyControl::from_id(id) {
            Some(DiplomacyControl::Return) => effect.close_menu = true,
            Some(control @ (DiplomacyControl::PreviousPage | DiplomacyControl::NextPage)) => {
                menus.diplomacy_page_mut().change(
                    control == DiplomacyControl::NextPage,
                    view.page_count * DIPLOMACY_ROWS,
                    DIPLOMACY_ROWS,
                );
                platform.window.request_redraw();
            }
            Some(DiplomacyControl::Chat(row)) => {
                let mut sounds = UiSounds::default();
                toggle_chat_box(session, sim_runtime, messages, &mut sounds, &view, row);
                let rules = active_rules(rules_source, shell_rules, sim_runtime.rules());
                play_ui_sounds(
                    rules,
                    process_assets.audio_catalog(),
                    &mut audio.sfx_player,
                    sounds,
                );
            }
            Some(DiplomacyControl::Allies(row)) => {
                let mut sounds = UiSounds::default();
                press_allies_box(sim_runtime, &mut sounds, &view, row);
                let rules = active_rules(rules_source, shell_rules, sim_runtime.rules());
                play_ui_sounds(
                    rules,
                    process_assets.audio_catalog(),
                    &mut audio.sfx_player,
                    sounds,
                );
            }
            Some(DiplomacyControl::Taunts) => {
                if let Some(on) = current_taunts {
                    let next = !on;
                    current_taunts = Some(next);
                    effect.set_taunts = Some(next);
                    let mut sounds = UiSounds::default();
                    sounds.push(UiSound::GuiCheckbox);
                    let rules = active_rules(rules_source, shell_rules, sim_runtime.rules());
                    play_ui_sounds(
                        rules,
                        process_assets.audio_catalog(),
                        &mut audio.sfx_player,
                        sounds,
                    );
                }
            }
            _ => {}
        }
    }
    effect
}

fn press_allies_box(
    sim_runtime: &mut SimHost,
    sounds: &mut UiSounds,
    view: &DiplomacyView,
    row: usize,
) {
    let logical_row = view.first_row + row;
    let Some(house) = sim_runtime.runtime().and_then(|runtime| {
        let sim = &runtime.simulation;
        let player = sim.houses().index_of(sim.session().current_house()?)?;
        sim.houses()
            .order()
            .get(house_for_row(logical_row, player))
            .copied()
    }) else {
        return;
    };
    sounds.push(UiSound::GuiCheckbox);
    ally(sim_runtime, house);
}

/// Queue an alliance toggle command toward `house` for the local player when
/// permitted by the active session and rules.
pub fn ally(sim_runtime: &mut SimHost, house: InternedId) {
    let Some(local) = crate::app::input::commands::preferred_command_owner(sim_runtime) else {
        return;
    };
    let Some(runtime) = sim_runtime.write_sim(SimWrite::Command) else {
        return;
    };
    let rules = &runtime.resources.rules;
    let sim = &mut runtime.simulation;
    if !alliance_change_allowed(sim.session(), rules) {
        return;
    }
    let Some(index) = sim.houses().index_of(house) else {
        return;
    };
    crate::app::input::commands::schedule_command_in_sim(
        sim,
        &local,
        crate::sim::command::Command::Ally {
            house_index: index as i32,
        },
    );
}

fn alliance_change_allowed(
    session: &crate::sim::scenario_session::ScenarioSession,
    rules: &RuleSet,
) -> bool {
    session.rule_policy().allows_manual_alliances()
        && !session.fixed_alliance()
        && rules.general.allies_allowed
        && rules.general.ally_change_allowed
        && session.game_options().ally_change_allowed
}

/// Toggle alliance with the owner of the first selected object when the local
/// player is active and that owner is another human house.
pub fn toggle_alliance_hotkey(
    sim_runtime: &mut SimHost,
    input: &MatchInputState,
    rules_source: RulesSource,
    shell_rules: &ShellRules,
) {
    let first = {
        let rules = active_rules(rules_source, shell_rules, sim_runtime.rules());
        crate::app::input::dispatch::selected_stable_ids_in_order(
            sim_runtime.runtime().map(|runtime| &runtime.simulation),
            rules,
            input.selection_order(),
            input.selection_order_pending(),
        )
        .first()
        .copied()
    };
    let Some(owner) = sim_runtime.runtime().and_then(|runtime| {
        let sim = &runtime.simulation;
        let local = sim.session().current_house()?;
        if sim.houses().get(&local)?.is_defeated() {
            return None;
        }
        let owner = sim.entities().get(first?)?.owner();
        (owner != local && sim.houses().get(&owner)?.is_human()).then_some(owner)
    }) else {
        return;
    };
    ally(sim_runtime, owner);
}

fn toggle_chat_box(
    session: &MatchSession,
    sim_runtime: &SimHost,
    messages: &mut MatchMessagesState,
    sounds: &mut UiSounds,
    view: &DiplomacyView,
    row: usize,
) {
    let logical_row = view.first_row + row;
    let Some(chat) = view.rows.get(row).and_then(|row| row.as_ref()?.chat) else {
        return;
    };
    let Some(index) = sim_runtime.runtime().and_then(|runtime| {
        let sim = &runtime.simulation;
        let player = sim.houses().index_of(sim.session().current_house()?)?;
        Some(house_for_row(logical_row, player))
    }) else {
        return;
    };
    super::chat::set_house_chat(messages, session, sim_runtime, index, !chat.checked);
    sounds.push(UiSound::GuiCheckbox);
}

#[cfg(all(test, tests_app_menus))]
#[path = "diplomacy_tests.rs"]
mod tests;
