//! The network Cooperative continuation: Cooperative `+0xA0` at a
//! mission's end, the result dialog BC6 and, on LAN, the next mission over
//! the same session. A WOL match's relay ends with its mission, so there
//! BC6's Continue returns to VERA's kept room on the next stage instead.
//!
//! The progress record belongs to `MultiplayerShellRuntime`'s
//! `CooperativeProgressState`; the participants, the agreed seed and BC6's
//! readiness to `MatchSession`'s `CooperativeRound` phase. This module
//! orders their calls the way `Main_Game__Route_Scenario_Termination`
//! (`0x0055CFD0`), `GameExit__Victory`/`Defeat` (`0x00685670`/`0x00685DC0`),
//! `+0xA8` (`0x005C42D0`), BC6's loop (`0x0046FC00`) and `+0xAC`
//! (`0x005C46E0`) do.
//!
//! RESIDUAL: BC6's country, colour and start combos do not edit; their
//! guest record `0x33` (`0x0046E377`, `0x0046E4F3`, `0x0046E632`,
//! `0x0046ECD8`) and the master's `0x0046D8B0` reply are not ported.
//! RESIDUAL: the dialog's 20 s keepalive `0x0D` (`0x0046EADD`) is not sent;
//! a peer's unhandled records still reach the loop's tail.
//! RESIDUAL: on WOL BC6 sends and receives no records: the partner's row
//! stays unready and chat stays local. The next mission starts from the
//! room as a first start does, without `+0xAC`'s carry-over record
//! (`0x004C6210`); no retail co-op map reads one (none sets a global or
//! `TimerInherit`).
//! RESIDUAL: a WOL match with no kept room (an original-style room, Play
//! Buddy, Quick Co-op) has nothing to continue in: Continue returns to the
//! lobby as Quit does, and the pair goes on through Use Saved Campaign.

use crate::app::frontend::frontend_owners::ScorePagesOwner;
use crate::app::frontend::shell_chrome::ShellChromeOwner;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::skirmish_session::MultiplayerShellRuntime;
use crate::app::frontend::skirmish_session::cooperative::CooperativeMissionRow;
use crate::app::maps::Maps;
use crate::app::match_bootstrap::LoadingStartup;
use crate::app::match_runtime::network_match::participant_name;
use crate::app::match_runtime::session::{CooperativeRoundStep, MatchSession, SessionMode};
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
use crate::ui::campaign_score_shell::CampaignEndModel;
use crate::ui::coop_score_shell::{CoopScoreAction, CoopScoreModel, CoopScorePage};
use crate::ui::game_screen::GameScreen;
use crate::ui::lan_shell::LanChatLine;
use crate::ui::shell::controller::DialogController;

/// A network Cooperative match: the router runs cooperative progress before
/// exiting the scenario.
pub fn applies(
    session: &MatchSession,
    session_mode: SessionMode,
    sim_runtime: &SimHost,
) -> bool {
    runs_cooperative_progress(
        session,
        session_mode,
        sim_runtime
            .runtime()
            .and_then(|runtime| runtime.simulation.session().multiplayer_mode_class()),
    )
}

fn runs_cooperative_progress(
    session: &MatchSession,
    mode: SessionMode,
    class: Option<crate::skirmish_modes::MpModeClass>,
) -> bool {
    !session.local_connection_watches()
        && mode.is_network()
        && class == Some(crate::skirmish_modes::MpModeClass::Cooperative)
}

/// Cooperative mission-end recording at the terminal edge. Returns
/// `Some(saved)` when a win recorded cooperative progress so the caller can
/// post the save message to the battlefield message list.
pub fn mission_ended(
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    maps: &Maps,
    session: &MatchSession,
    sim_runtime: &SimHost,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    elapsed_ticks: i32,
) -> Option<bool> {
    let sim = &sim_runtime.runtime()?.simulation;
    let won = sim.cooperative_humans_won();
    let rows: Vec<CooperativeMissionRow> = sim
        .cooperative_score_rows()
        .into_iter()
        .map(|row| CooperativeMissionRow {
            name: crate::app::match_protocol::house_ui::house_ui_name(
                sim_runtime,
                rules,
                strings,
                row.owner,
            )
            .map(|name| crate::util::native_string::narrow_utf16_c_string(name.encode_utf16()))
            .unwrap_or_default(),
            kills: row.kills as i32,
            built: row.built as i32,
            lost: row.losses as i32,
            score: row.score,
        })
        .collect();
    let saved_result = if won {
        let house = save_houses(session);
        let missing = CooperativeMissionRow::default();
        let shared = shared_house_partner(session).is_some();
        let rows = [
            rows.first().unwrap_or(&missing),
            rows.get(1)
                .or_else(|| rows.first().filter(|_| shared))
                .unwrap_or(&missing),
        ];
        multiplayer_shell_runtime.record_cooperative_win(rows, elapsed_ticks, house)
    } else {
        None
    };
    let next = multiplayer_shell_runtime
        .cooperative_next_scenario_token()
        .map(|token| format!("{token}.MAP"));
    let index = next.and_then(|file| {
        maps.catalog()
            .records()
            .iter()
            .position(|record| record.file_name == file)
    });
    if let Some(index) = index {
        multiplayer_shell_runtime.set_scenario_index(index);
    }
    saved_result
}

/// `0x0049C5A0`'s House1/Color1 (node 0, the local player) and
/// House2/Color2 (the partner): `0x00696F10`/`0x00696F20`, -2 for a Random
/// choice.
/// RESIDUAL: VERA's resolved launch keeps no chosen-Random flag
/// (`node+0x4F`), so a player who chose Random saves the drawn country
/// instead of `<random>`. Nothing reads it back: the saved-campaign
/// reader's houses have only uncalled getters (`0x0049D0C0`).
fn save_houses(session: &crate::app::match_runtime::session::MatchSession) -> [(i32, i32); 2] {
    let Some(launch) = session.network_setup() else {
        return [(-1, -1); 2];
    };
    let value = crate::app::frontend::skirmish_session::seat_items;
    let partner = launch
        .humans
        .iter()
        .enumerate()
        .find(|(index, human)| *index != launch.local_player_index && !human.is_observer())
        .map_or((-1, -1), |(_, human)| value(&human.slot));
    [value(launch.local_slot()), partner]
}

/// VERA shared control: when the mission's two playing partners shared one
/// House, the partner it does not name (its UI name is its leader's),
/// bounded as a House name is.
fn shared_house_partner(
    session: &crate::app::match_runtime::session::MatchSession,
) -> Option<String> {
    let launch = session.network_setup()?;
    let players: Vec<_> = launch
        .humans_with_house_leaders()
        .filter(|(_, human, _)| !human.is_observer())
        .collect();
    let [(first, first_human, leader), (_, second_human, other)] = players.as_slice() else {
        return None;
    };
    (leader == other).then(|| {
        let partner = if first == leader {
            second_human
        } else {
            first_human
        };
        crate::sim::house_state::HouseUiName::bounded(&partner.name)
    })
}

/// Data captured while the finished simulation world is still resident, before
/// retiring the scenario and entering the cooperative result screen.
pub struct PreparedCoopResult {
    pub model: CoopScoreModel,
    pub saved_carry_over: Option<crate::sim::campaign_carry_over::CampaignCarryOver>,
    locals: crate::sim::trigger_runtime::RetainedLocalVariables,
    pub next_scenario: usize,
    pub next_map: Option<String>,
    pub can_continue: bool,
    pub campaign_end: Option<CampaignEndModel>,
}

/// Capture the cooperative result dialog's model and carry-over record while
/// the finished scenario is still loaded; returns `None` when no cooperative
/// progress record is active or no world is resident.
pub fn prepare_result(
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    maps: &Maps,
    session: &MatchSession,
    sim_runtime: &SimHost,
    house_color_map: &std::collections::HashMap<String, crate::rules::house_colors::HouseColorIndex>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    victory: bool,
    elapsed: i32,
) -> Option<PreparedCoopResult> {
    let can_continue = multiplayer_shell_runtime.cooperative_can_continue()?;
    let model = build_model(
        multiplayer_shell_runtime,
        maps,
        session,
        sim_runtime,
        house_color_map,
        rules,
        strings,
        can_continue,
        elapsed,
    )?;
    let simulation = &sim_runtime.runtime()?.simulation;
    let saved_carry_over = victory.then(|| simulation.save_campaign_carry_over());
    // A retry inherits the just-finished mission's locals even when the
    // campaign record still belongs to an earlier victory.
    let locals = simulation.retain_local_variables_for_fresh_load();
    let next_scenario = multiplayer_shell_runtime.scenario_index();
    let next_map = maps
        .catalog()
        .records()
        .get(next_scenario)
        .map(|record| record.file_name.clone());
    let campaign_end = victory
        .then(|| {
            build_campaign_end(
                multiplayer_shell_runtime,
                session,
                sim_runtime,
                house_color_map,
                rules,
                strings,
                model.side,
            )
        })
        .flatten();
    Some(PreparedCoopResult {
        model,
        saved_carry_over,
        locals,
        next_scenario,
        next_map,
        can_continue,
        campaign_end,
    })
}

/// Complete entering the cooperative result screen after the finished scenario
/// has been retired.
pub fn finish_open_result(
    renderer: &RendererState,
    chrome: &mut ShellChromeOwner,
    scores: &mut ScorePagesOwner,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &mut MatchSession,
    process_assets: &ProcessAssets,
    prepared: PreparedCoopResult,
    victory: bool,
) -> anyhow::Result<()> {
    session.enter_cooperative_round(
        prepared.next_map,
        prepared.can_continue,
        prepared.next_scenario,
        prepared.saved_carry_over,
        prepared.locals,
    )?;
    if let Err(error) = session
        .admit_cooperative_round_countries(|slot| multiplayer_shell_runtime.cooperative_admit_country(slot))
    {
        log::warn!("co-op round countries: {error:#}");
    }
    crate::app::shell_main_menu::prepare_campaign_score_art(
        renderer,
        scores,
        shell_layout,
        process_assets,
        prepared.model.side,
    );
    scores.set_score_page(None);
    scores.set_score_art(None);
    scores.set_campaign_score_page(None);
    scores.set_coop_score_page(Some(CoopScorePage {
        model: prepared.model,
        ui: Default::default(),
        victory,
        campaign_end: prepared.campaign_end,
    }));
    chrome.set_screen(GameScreen::MissionResult {
        title: String::new(),
        detail: String::new(),
    });
    dialogs.reset_to(crate::ui::coop_score_shell::COOP_SCORE_DIALOG);
    Ok(())
}

fn build_model(
    runtime: &MultiplayerShellRuntime,
    maps: &Maps,
    session: &MatchSession,
    sim_runtime: &SimHost,
    house_color_map: &std::collections::HashMap<String, crate::rules::house_colors::HouseColorIndex>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    can_continue: bool,
    elapsed: i32,
) -> Option<CoopScoreModel> {
    let sim = &sim_runtime.runtime()?.simulation;
    let computer = strings.text("TXT_COMPUTER");
    let sources = crate::app::match_protocol::house_ui::HouseUiSources::new(
        house_color_map,
        rules,
        strings.table(),
        &computer,
    );
    let mut rows: Vec<_> = sim
        .cooperative_score_rows()
        .into_iter()
        .map(|row| crate::ui::score_shell::ScoreRow {
            name: crate::app::match_protocol::house_ui::house_ui_name(
                sim_runtime,
                rules,
                strings,
                row.owner,
            )
            .unwrap_or_default(),
            rgb: sources.text_rgb(sim, row.owner),
            kills: row.kills,
            losses: row.losses,
            built: row.built,
            score: row.score,
        })
        .collect();
    crate::ui::score_shell::sort_rows(&mut rows);
    let time_model = crate::ui::score_shell::ScoreScreenModel {
        elapsed_seconds: (elapsed / 60) as u32,
        ..Default::default()
    };
    let time =
        crate::ui::score_shell::format_elapsed(&time_model, &strings.text("TXT_TIME_FORMAT_HOURS"));
    let side = crate::app::input::commands::preferred_local_owner_name(sim_runtime)
        .as_deref()
        .and_then(|owner| sim.interner().get(owner))
        .and_then(|owner| sim.houses().get(&owner))
        .map_or(0, |house| house.side_index());
    let catalog = maps.catalog();
    let map_index = catalog
        .records()
        .get(runtime.scenario_index())
        .and_then(|record| {
            catalog
                .shell_maps()
                .iter()
                .position(|map| map.file_name.eq_ignore_ascii_case(&record.file_name))
        });
    let map_name = map_index
        .and_then(|index| catalog.shell_maps().get(index))
        .map(|map| map.display_name.clone())
        .unwrap_or_default();
    let mode_key = session
        .network_setup()
        .and_then(|launch| crate::skirmish_modes::mode_by_id(maps.modes(), launch.mode.id))
        .map_or_else(|| "GUI:None".to_owned(), |mode| mode.ui_name_key.clone());
    let description = runtime
        .cooperative_setup_view()
        .description
        .map(|(campaign, stage)| {
            strings.text(&format!("NAME:COOPDESC{}{}", campaign + 1, stage + 1))
        })
        .unwrap_or_default();
    Some(CoopScoreModel {
        rows,
        time,
        next_mission: map_name.clone(),
        mode_label: strings.text(&mode_key),
        map_label: map_name,
        description,
        side,
        map_index,
        can_continue,
    })
}

fn build_campaign_end(
    runtime: &MultiplayerShellRuntime,
    session: &MatchSession,
    sim_runtime: &SimHost,
    house_color_map: &std::collections::HashMap<String, crate::rules::house_colors::HouseColorIndex>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    side: i32,
) -> Option<CampaignEndModel> {
    use crate::assets::csf_file::{CsfArg, format_csf};
    let sim = &sim_runtime.runtime()?.simulation;
    let computer = strings.text("TXT_COMPUTER");
    let sources = crate::app::match_protocol::house_ui::HouseUiSources::new(
        house_color_map,
        rules,
        strings.table(),
        &computer,
    );
    let mut houses: Vec<_> = sim
        .cooperative_score_rows()
        .into_iter()
        .take(2)
        .map(|row| {
            (
                crate::app::match_protocol::house_ui::house_ui_name(
                    sim_runtime,
                    rules,
                    strings,
                    row.owner,
                )
                .unwrap_or_default(),
                sources.text_rgb(sim, row.owner),
            )
        })
        .collect();
    if let ([(_, rgb)], Some(partner)) = (houses.as_slice(), shared_house_partner(session)) {
        let rgb = *rgb;
        houses.push((partner, rgb));
    }
    let first_name = houses
        .first()
        .map(|(name, _)| crate::util::native_string::narrow_utf16_c_string(name.encode_utf16()))
        .unwrap_or_default();
    let (campaign, tallies) = runtime.cooperative_campaign_end(&first_name)?;
    let (mut rows, time) = match tallies {
        Some((tallies, time)) => {
            let rows = tallies
                .iter()
                .enumerate()
                .map(|(index, &[kills, built, lost, score])| {
                    let (name, rgb) = houses
                        .get(index)
                        .cloned()
                        .unwrap_or_else(|| (String::new(), [255, 255, 0]));
                    crate::ui::score_shell::ScoreRow {
                        name,
                        rgb,
                        kills: kills as u32,
                        losses: lost as u32,
                        built: built as u32,
                        score,
                    }
                })
                .collect();
            (rows, time)
        }
        None => (Vec::new(), 0),
    };
    crate::ui::score_shell::sort_rows(&mut rows);
    // s = T/60, then the 99:59:59 clamp (0x00470E3C..0x00470EB6).
    let time = crate::ui::score_shell::format_elapsed(
        &crate::ui::score_shell::ScoreScreenModel {
            elapsed_seconds: (time / 60) as u32,
            ..Default::default()
        },
        &strings.text("TXT_TIME_FORMAT_HOURS"),
    );
    let difficulty = match runtime.cooperative_difficulty() {
        level @ 0..=2 => {
            let level = strings.text(
                [
                    "TXT_DIFFICULTY_EASY",
                    "TXT_DIFFICULTY_MEDIUM",
                    "TXT_DIFFICULTY_BRUTAL",
                ][level as usize],
            );
            format_csf(
                &strings.text("GUI:DifficultyString"),
                &[CsfArg::Str(&level)],
            )
        }
        _ => strings.text("GUI:Blank"),
    };
    let campaign_name = usize::try_from(campaign)
        .ok()
        .and_then(|campaign| runtime.cooperative_campaign_name(campaign))
        .map(|key| strings.label(key, key))
        .unwrap_or_default();
    Some(crate::ui::campaign_score_shell::CampaignEndModel {
        side,
        campaign_name,
        campaign_number: format_csf(
            &strings.text("GUI:CampaignLabel"),
            &[CsfArg::Int(i64::from(campaign) + 1)],
        ),
        difficulty,
        time,
        rows,
    })
}

/// One human row of BC6 (`0x0046F600`, `0x0046F6D0`, `0x0046F8F0`,
/// `0x0046FAC0`, `0x0046FA20`).
pub struct CoopSlotView {
    pub name: String,
    pub country: crate::ui::multiplayer_setup::SetupChoice,
    pub flag: Option<String>,
    pub color: crate::ui::multiplayer_setup::SetupChoice,
    pub start: crate::ui::multiplayer_setup::SetupChoice,
    /// `0x89E000[slot]`.
    pub ready: bool,
    /// `0x0046DCC0`/`0x0046DD70`: only the local row, and only while it is
    /// not ready.
    pub enabled: bool,
}

/// The round as BC6 shows it this frame.
pub struct CoopScoreView {
    pub host: bool,
    pub slots: [Option<CoopSlotView>; 2],
    pub continue_enabled: bool,
    pub quit_enabled: bool,
    pub difficulty: i32,
}

pub fn view(
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    session: &MatchSession,
    sim_runtime: &SimHost,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
) -> Option<CoopScoreView> {
    use crate::app::frontend::skirmish_shell_render::{
        flag_pcx_for_side_item_data, side_item_data_for_country,
    };
    use crate::app::shell_network_setup::view::choice;
    use crate::rules::ruleset::CountryIdx;
    use crate::ui::skirmish_shell::{SkirmishComboItem, SkirmishCountryChoice};
    let round = session.cooperative_round()?;
    let launch = session.network_setup()?;
    let mut slots: [Option<CoopSlotView>; 2] = [None, None];
    for (index, human) in launch.humans.iter().enumerate() {
        let Some(row) = human.raw_slot_index.filter(|row| *row < 2) else {
            continue;
        };
        let slot = &human.slot;
        let (country, country_value) = if slot.country_random {
            (
                crate::ui::multiplayer_setup::SetupChoice {
                    value: -2,
                    text: strings.text("GUI:Random"),
                    swatch: None,
                    greyed: false,
                },
                -2,
            )
        } else {
            (
                choice(
                    rules,
                    strings,
                    SkirmishComboItem::Country(SkirmishCountryChoice::Country(slot.country)),
                ),
                side_item_data_for_country(slot.country),
            )
        };
        let color_item = if slot.color_random {
            SkirmishComboItem::ColorSentinel(-2)
        } else {
            SkirmishComboItem::Color(usize::from(slot.color_index))
        };
        let runtime_rules = sim_runtime.runtime().map(|rt| &rt.resources.rules);
        let flag = runtime_rules
            .and_then(|rules| {
                let index = u16::try_from(country_value).ok()?;
                let id = rules.country_name(CountryIdx(index))?;
                rules.country_flag_surface(id)
            })
            .or_else(|| flag_pcx_for_side_item_data(country_value).map(str::to_owned));
        slots[usize::from(row)] = Some(CoopSlotView {
            name: human.name.clone(),
            country,
            flag,
            color: choice(rules, strings, color_item),
            start: choice(
                rules,
                strings,
                SkirmishComboItem::Start(slot.start_position),
            ),
            ready: session.cooperative_round_slot_ready(index),
            enabled: index == launch.local_player_index && !round.local_ready(),
        });
    }
    Some(CoopScoreView {
        host: session.host(),
        slots,
        continue_enabled: session.cooperative_round_continue_enabled(),
        quit_enabled: round.quit_enabled(),
        difficulty: multiplayer_shell_runtime.cooperative_difficulty(),
    })
}

/// What the shell does about one step of the round.
#[must_use]
#[derive(Debug, PartialEq, Eq)]
pub enum CoopRoundOutcome {
    None,
    /// Post a line in the result dialog's chat list.
    Post { text: String, color: u32 },
    BeginNextMission,
    Finish { timeout_notice: bool },
}

/// Take one control of the result dialog. A refused one leaves the round as
/// it is.
pub fn command(session: &mut MatchSession, action: CoopScoreAction) -> CooperativeRoundStep {
    let step = match action {
        CoopScoreAction::Continue => session.continue_cooperative_round(),
        CoopScoreAction::Quit => session
            .quit_cooperative_round()
            .map(|()| CooperativeRoundStep::Exit(false)),
        CoopScoreAction::Chat(text) => Ok(send_chat(session, &text)),
    };
    step.unwrap_or_else(|error| {
        log::warn!("co-op result command refused: {error:#}");
        CooperativeRoundStep::None
    })
}

/// Run one step of the round, whoever took it: the dialog ([`command`]), a
/// peer's packet or the start deadline.
pub fn advance(
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    maps: &Maps,
    session: &mut MatchSession,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    step: CooperativeRoundStep,
) -> CoopRoundOutcome {
    match step {
        CooperativeRoundStep::None => CoopRoundOutcome::None,
        CooperativeRoundStep::Assign => {
            match assign(multiplayer_shell_runtime, maps, session, rules) {
                Ok(next) => advance(
                    multiplayer_shell_runtime,
                    maps,
                    session,
                    rules,
                    strings,
                    next,
                ),
                Err(error) => {
                    log::error!("co-op round assignment failed: {error:#}");
                    if let Err(error) = session.quit_cooperative_round() {
                        log::warn!("co-op round quit refused: {error:#}");
                    }
                    CoopRoundOutcome::Finish {
                        timeout_notice: false,
                    }
                }
            }
        }
        CooperativeRoundStep::OptionsApplied { difficulty, .. } => {
            multiplayer_shell_runtime.set_cooperative_difficulty(difficulty);
            CoopRoundOutcome::None
        }
        CooperativeRoundStep::PeerLeft { source } => {
            let name = participant_name(session, source);
            CoopRoundOutcome::Post {
                text: crate::assets::csf_file::format_csf(
                    &strings.text("GUI:PlayerLeftCoop"),
                    &[crate::assets::csf_file::CsfArg::Str(&name)],
                ),
                color: u32::MAX,
            }
        }
        CooperativeRoundStep::Chat {
            source,
            text,
            color,
        } => CoopRoundOutcome::Post {
            text: format!("{}: {text}", participant_name(session, source)),
            color,
        },
        CooperativeRoundStep::Exit(true) => CoopRoundOutcome::BeginNextMission,
        CooperativeRoundStep::Exit(false) | CooperativeRoundStep::ContinueInRoom => {
            CoopRoundOutcome::Finish {
                timeout_notice: false,
            }
        }
        CooperativeRoundStep::TimedOut => CoopRoundOutcome::Finish {
            timeout_notice: true,
        },
    }
}

fn assign(
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    maps: &Maps,
    session: &mut MatchSession,
    rules: Option<&crate::rules::ruleset::RuleSet>,
) -> anyhow::Result<CooperativeRoundStep> {
    let launch = session
        .network_setup()
        .ok_or_else(|| anyhow::anyhow!("no round roster"))?
        .clone();
    let map = maps
        .catalog()
        .shell_maps()
        .iter()
        .find(|map| {
            launch
                .selected_map_file
                .as_deref()
                .is_some_and(|file| file.eq_ignore_ascii_case(&map.file_name))
        })
        .ok_or_else(|| anyhow::anyhow!("the next mission is unavailable"))?;
    let preparation = multiplayer_shell_runtime.prepare_network_mode_start(&launch, map)?;
    session.apply_network_ai_preparation(preparation.declared_count, preparation.opponents)?;
    let launch = session
        .network_setup()
        .expect("the round keeps its roster")
        .clone();
    let banned = crate::app::shell_network_setup::bans::banned_countries(
        session,
        rules,
        launch.options.bans,
    );
    let resolved = multiplayer_shell_runtime.resolve_network_assignments(&launch, &banned)?;
    session.accept_network_assignments(resolved)?;
    let difficulty = multiplayer_shell_runtime.cooperative_difficulty();
    session.cooperative_round_assigned(
        difficulty,
        crate::app::match_runtime::frame_pacer::wall_clock_bucket(),
    )
}

/// Freeze the cooperative continuation round for loading the next mission.
pub fn prepare_next_mission(
    scores: &mut ScorePagesOwner,
    session: &mut MatchSession,
) -> anyhow::Result<LoadingStartup> {
    scores.set_coop_score_page(None);
    let game_speed = session
        .network_setup()
        .map_or(0, |launch| launch.options.game_speed);
    let (max_ahead, latency_fudge) =
        crate::net::lockstep::cooperative_continuation_timing(game_speed, &[]);
    scores.set_campaign_score_art(None);
    session.freeze_cooperative_round(max_ahead, latency_fudge)
}

/// Say `text` to the partner, and show it here as any other line.
fn send_chat(session: &mut MatchSession, text: &[u16]) -> CooperativeRoundStep {
    let text = String::from_utf16_lossy(text);
    let text = text.trim_end_matches(['\r', '\n']);
    if text.encode_utf16().count() <= 2 {
        return CooperativeRoundStep::None;
    }
    let local = session
        .network_setup()
        .map_or(0, |launch| launch.local_player_index);
    let recipients: Vec<usize> = session
        .network_connected_source_indices()
        .iter()
        .copied()
        .filter(|index| *index != local)
        .collect();
    session.request_chat(
        recipients,
        text.to_owned(),
        crate::net::lan_messages::ingame::ChatScope::All,
    );
    CooperativeRoundStep::Chat {
        source: local,
        text: text.to_owned(),
        color: crate::ui::wol_chat::SAY_COLOR,
    }
}

/// Add a line to the result dialog's chat list, wrapped to it.
pub fn append_line(
    renderer: &RendererState,
    scores: &mut ScorePagesOwner,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    text: String,
    color: u32,
) {
    let layout = crate::app::input::coop_score::layout(&renderer.gpu, shell_layout.wide());
    let rect = layout
        .control_rect(crate::ui::coop_score_shell::CHAT_LOG)
        .expect("BC6 lays out its chat list");
    let scale = layout.page.scale;
    let font = &renderer.bit_font;
    let Some(page) = scores.coop_score_page_mut() else {
        return;
    };
    let dialog = crate::ui::coop_score_shell::COOP_SCORE_DIALOG;
    let list = dialogs.control(dialog, crate::ui::coop_score_shell::CHAT_LOG);
    page.ui.chat.append_message(
        LanChatLine {
            text: text.encode_utf16().collect(),
            color,
        },
        scale.base_rect(rect).w,
        |units| font.text_width(&String::from_utf16_lossy(units)) as i32,
        crate::ui::lan_shell::log_to(dialogs.gui_mut(), list),
    );
}

#[cfg(all(test, tests_app_online))]
mod tests {
    use super::*;
    use crate::app::match_runtime::session::NetworkReturnContext;
    use crate::skirmish_modes::MpModeClass;
    use std::net::{Ipv4Addr, SocketAddrV4};

    #[test]
    fn cooperative_result_progress_only_runs_for_a_playing_connection() {
        let mut session = MatchSession::default();
        session.enter_network(NetworkReturnContext::Wol);
        session
            .accept_network_setup(
                crate::skirmish_launch::battle_session("test.map", &[]),
                false,
                None,
                false,
            )
            .unwrap();
        let class = Some(MpModeClass::Cooperative);
        assert!(runs_cooperative_progress(&session, SessionMode::Wol, class));
        session
            .admit_local_network_watcher(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 30_010))
            .unwrap();
        assert!(!runs_cooperative_progress(
            &session,
            SessionMode::Wol,
            class
        ));
    }

    /// VERA shared control: partners on one start name the partner their
    /// House's leader is not, whichever row leads; partners on starts of
    /// their own name none.
    #[test]
    fn a_shared_house_names_its_other_partner() {
        use crate::skirmish_launch::LaunchStartPosition::Position;
        let partner = |launch: &crate::skirmish_launch::SkirmishLaunchSession| {
            let mut session = MatchSession::default();
            session.enter_network(NetworkReturnContext::Wol);
            session
                .accept_network_setup(launch.clone(), true, None, false)
                .unwrap();
            shared_house_partner(&session)
        };
        let mut launch = crate::skirmish_launch::battle_session("test.map", &[]);
        launch.humans[0].slot.start_position = Position(0);
        let mut second = launch.humans[0].clone();
        second.name = "Partner".into();
        second.raw_slot_index = Some(1);
        second.slot.color_index = 1;
        launch.humans.push(second);
        assert_eq!(partner(&launch).as_deref(), Some("Partner"));
        launch.humans[0].raw_slot_index = Some(2);
        assert_eq!(partner(&launch).as_deref(), Some("Player"));
        launch.humans[1].slot.start_position = Position(1);
        assert_eq!(partner(&launch), None);
    }

    fn room_session() -> MatchSession {
        let mut session = MatchSession::default();
        session.enter_network(NetworkReturnContext::Wol);
        session
            .accept_network_setup(
                crate::skirmish_launch::battle_session("test.map", &[]),
                false,
                None,
                false,
            )
            .unwrap();
        session
    }

    /// A control the round refuses changes nothing, a chat line of two
    /// characters or fewer is not sent, and a longer one comes back as the
    /// local player's own line without its line break.
    #[test]
    fn dialog_commands_become_round_steps() {
        let mut session = room_session();
        for refused in [CoopScoreAction::Continue, CoopScoreAction::Quit] {
            assert_eq!(command(&mut session, refused), CooperativeRoundStep::None);
        }
        let chat = |text: &str| CoopScoreAction::Chat(text.encode_utf16().collect());
        assert_eq!(
            command(&mut session, chat("ok\r\n")),
            CooperativeRoundStep::None
        );
        let local = session.network_setup().unwrap().local_player_index;
        assert_eq!(
            command(&mut session, chat("hello\r\n")),
            CooperativeRoundStep::Chat {
                source: local,
                text: "hello".into(),
                color: crate::ui::wol_chat::SAY_COLOR,
            }
        );
    }

    /// Each step of the round names what the shell does about it, whoever
    /// took the step.
    #[test]
    fn round_steps_tell_the_shell_what_to_do() {
        use CooperativeRoundStep as Step;
        let mut runtime = MultiplayerShellRuntime::new_for_test_with_lan_ini(b"");
        let maps = Maps::new(
            crate::app::scenario_catalog::ScenarioCatalog::from_records(Vec::new()),
            Vec::new(),
        );
        let strings = Strings::new(None);
        let mut session = room_session();
        let mut run =
            |step| advance(&mut runtime, &maps, &mut session, None, &strings, step);
        assert_eq!(run(Step::None), CoopRoundOutcome::None);
        assert_eq!(run(Step::Exit(true)), CoopRoundOutcome::BeginNextMission);
        for step in [Step::Exit(false), Step::ContinueInRoom] {
            assert_eq!(
                run(step),
                CoopRoundOutcome::Finish {
                    timeout_notice: false
                }
            );
        }
        assert_eq!(
            run(Step::TimedOut),
            CoopRoundOutcome::Finish {
                timeout_notice: true
            }
        );
        assert_eq!(
            run(Step::Chat {
                source: 0,
                text: "hello".into(),
                color: 7,
            }),
            CoopRoundOutcome::Post {
                text: "Player: hello".into(),
                color: 7,
            }
        );
        let options = Step::OptionsApplied {
            difficulty: 2,
            changed: true,
        };
        assert_eq!(run(options), CoopRoundOutcome::None);
        assert_eq!(runtime.cooperative_difficulty(), 2);
    }
}
