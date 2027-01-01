//! Campaign victory continuation: the GameMode 0 tail of `GameExit::Victory`
//! `0x00685670` after StandaloneScore dialog `0x103` returns, or after
//! `[Basic] SkipScore=yes` bypasses that dialog. Generic score dialog `0x108`
//! is a non-campaign path.
//!
//! Native order (`0x0068594B..0x00685D7F`): the PostScore movie
//! (`Scenario+0x1448`), then PreMapSelect (`+0x144C`), each through
//! Play_Movie `0x005BF260` when set. OneTimeOnly (`+0x34AF`) then returns to
//! the shell. EndOfGame (`+0x34AC`) plays the campaign's FinalMovie
//! (`Campaign+0x29C`) and Show_Credits `0x004C3E30`, then returns. Otherwise
//! MapSelect writes the next map into Scenario+0x125C, the carry-over record
//! `0x004C6180` saves the 50 globals, the mission counter Scenario+0x1254
//! increments (`0x00685AAF`) and Start_Scenario `0x00683AB0` runs with the
//! retained campaign index (`0x00685C47`). The record (globals, the
//! player House's money, difficulty row and remaining countdown) is written back by `0x004C6210` once
//! Start_Scenario has read the next map; see `sim::campaign_carry_over`.
//!
//! Residuals, all inert on the retail campaign maps:
//! - `[Basic] SkipScore` (`+0x34AE`) is read by
//!   the outcome router: yes skips only `0x103`, then follows this continuation;
//!   retail campaign maps use `SkipScore=no`.
//! - the calls after the restore (`0x00685D7F..0x00685DAE`: `0x007241A0`,
//!   `0x004F4480`, `0x004A3C30`) are not ported.
//! - Session+0x3C0 bit 2 (`0x00685934`) skips the score, movies and
//!   MapSelect and restarts Scenario+0x125C; VERA has no writer of that bit.
//! - Show_Credits returns to the main menu with INTRO queued, as the shell's
//!   credits do; the theme native plays when Main_Game returns is not traced.
//! - the carry-over record is written after installation and is not part of
//!   the startup the diagnostic replay records.
//! SkipMapSelect5ADE20 matches the selected NextScenario against the saved
//! stage's choices; both paths publish Scenario+35A0 before EvadeSave4C6180.
//! Saved campaigns retain their Scenario index and incoming carry-over;
//! their wins enter this same continuation after saved-world admission.

use crate::app::match_runtime::sim_host::SimWrite;
use std::collections::VecDeque;

use super::{App, AppState};
pub(crate) use crate::app::campaign_victory_plan::{
    CampaignVictory, MapSelectPick, map_select, map_select_stage_of, win_movie,
};
use crate::app::campaign_victory_plan::{
    VictoryBranch, VictoryEnd, skip_map_select_destination, victory_plan,
};

impl App {
    /// Read everything the victory tail needs while the won Simulation is
    /// still resident. Only a won mission of an installed campaign qualifies.
    pub(super) fn take_campaign_victory(
        match_state: &mut crate::app::match_runtime::state::MatchState,
        process_assets: &crate::app::process_assets::ProcessAssets,
        profile: &crate::app::persistence::options_profile::RetailOptionsProfile,
    ) -> Option<CampaignVictory> {
        let campaign = match_state.startup.installed_campaign()?;
        let runtime = match_state.sim_runtime.write_sim(SimWrite::Lifecycle)?;
        let sim = &mut runtime.simulation;
        let owner = sim.session().current_house()?;
        let won = sim.ready_outcome_for_owner(owner).is_some_and(|outcome| {
            outcome.kind == crate::sim::house_state::HouseOutcomeKind::Victory
        });
        if !won {
            return None;
        }
        let movies = process_assets.native_rules().map(|rules| rules.movies());
        let (queue, branch) = victory_plan(
            match_state.map_meta.basic(),
            |name| {
                let movies = movies?;
                movies.name(movies.find_index(name)).map(str::to_owned)
            },
            movies.and_then(|movies| {
                movies
                    .name(campaign.campaign().final_movie())
                    .map(str::to_owned)
            }),
        );
        let then = match branch {
            VictoryBranch::Shell => VictoryEnd::Shell,
            VictoryBranch::Credits => VictoryEnd::Credits,
            VictoryBranch::MapSelect => {
                let mapsel = process_assets.manager().and_then(|assets| {
                    crate::rules::retail_sources::select_ini(assets, assets.ini_roots().mapsel())
                        .map_err(|error| log::warn!("MapSelect: {error}"))
                        .ok()
                });
                let side = crate::sim::house_state::house_state_for_owner_id(sim.houses(), owner)
                    .and_then(|house| {
                        runtime
                            .resources
                            .rules
                            .side_name(crate::rules::ruleset::SideIdx(
                                u8::try_from(house.side_index()).ok()?,
                            ))
                    });
                let current = sim.session().map_name();
                let skip = match_state.map_meta.basic().skip_map_select.unwrap_or(false);
                let next =
                    skip_map_select_destination(match_state.map_meta.basic(), &sim.global_variables());
                let pick = map_select(
                    mapsel.as_ref().map(|selected| &selected.ini),
                    side,
                    current,
                    skip.then_some((sim.session().campaign_map_stage(), next)),
                );
                let init_failed = matches!(
                    pick,
                    MapSelectPick::InitFailed | MapSelectPick::DestinationMissing
                );
                let scenario = match pick {
                    MapSelectPick::Next { scenario, stage } => {
                        sim.set_campaign_map_stage(stage);
                        Some(scenario)
                    }
                    MapSelectPick::DestinationMissing => Some(String::new()),
                    MapSelectPick::KeepCurrent | MapSelectPick::InitFailed => {
                        log::warn!("MapSelect chose no new map; {current} is replayed");
                        Some(current.to_owned())
                    }
                    MapSelectPick::Fault(reason) => {
                        log::error!("MapSelect cannot continue after {current}: {reason}");
                        None
                    }
                };
                // A name that is no map name starts nothing, as a MapSelect fault.
                let startup = match (scenario, sim.session().campaign_mission_counter()) {
                    (Some(scenario), Some(counter)) => campaign.next_mission(
                        scenario,
                        counter + 1,
                        profile.difficulty(),
                        sim.session().game_options().game_speed,
                        sim.save_campaign_carry_over(),
                        &mut crate::app::match_bootstrap::OrdinaryMatchSeedClock,
                    ),
                    _ => None,
                };
                match startup.map(Box::new) {
                    Some(startup) if init_failed => VictoryEnd::MapSelectFailed(startup),
                    Some(startup) => VictoryEnd::NextMission {
                        startup,
                        rearm_initial_save: !skip,
                    },
                    None => VictoryEnd::Shell,
                }
            }
        };
        Some(CampaignVictory {
            movies: queue,
            then,
        })
    }

    /// Run the next step of the victory tail; each movie returns here.
    pub(super) fn advance_campaign_victory(state: &mut AppState, mut victory: CampaignVictory) {
        if let Some(movie) = victory.movies.pop_front() {
            Self::fullscreen_movie(
                state,
                crate::app::shell_driver::MovieStep::Start(
                    &movie,
                    crate::app::shell_driver::MovieReturn::CampaignVictory(Box::new(victory)),
                ),
            );
            return;
        }
        match victory.then {
            VictoryEnd::Shell => {
                super::shell_movies_credits::destroy_current_shell_dialog(
                    &mut state.frontend.chrome,
                    &mut state.frontend.main_menu,
                    &mut state.dialogs,
                );
                state.frontend.chrome.set_shell_route(crate::app::shell_route::ShellRoute::MainMenu);
                Self::resume_shell_after_match(state);
            }
            VictoryEnd::Credits => Self::credits_roll(
                state,
                crate::app::shell_driver::CreditsStep::Start(
                    crate::app::frontend::credits_roll::CreditsReturn::MainMenu,
                ),
            ),
            VictoryEnd::MapSelectFailed(startup) => {
                // gamemd FUN_005ADD10 @0x005ADD10,5ADD8B..5ADDCF calls
                // ShellMessageBox5D3490 with MSG:UnableMapSelect/TXT_OK.
                // Victory685A56 ignores its result and proceeds after any
                // dismissal. Failed Init never reaches5AE126's ABCE08 write.
                let shell_box =
                    crate::ui::main_menu_dialogs::map_select_failure(&|key, fallback| {
                        state.strings.label(key, fallback)
                    });
                super::shell_movies_credits::destroy_current_shell_dialog(
                    &mut state.frontend.chrome,
                    &mut state.frontend.main_menu,
                    &mut state.dialogs,
                );
                state.frontend.chrome.set_shell_route(crate::app::shell_route::ShellRoute::MainMenu);
                super::shell_main_menu::open_shell_message_box(
                    &state.platform.window,
                    &state.renderer,
                    &mut state.shell_art,
                    &mut state.frontend.main_menu,
                    &mut state.dialogs,
                    &state.process_assets,
                    &state.settings,
                    shell_box,
                    crate::app::frontend::state::ShellMessageBoxPurpose::CampaignVictory(Box::new(
                        CampaignVictory {
                            movies: VecDeque::new(),
                            then: VictoryEnd::NextMission {
                                startup,
                                rearm_initial_save: false,
                            },
                        },
                    )),
                );
            }
            VictoryEnd::NextMission {
                startup,
                rearm_initial_save,
            } => {
                // Only successful MapSelect Init rearms ABCE08 at5AE126.
                // The failed-Init acknowledgement preserves that owner latch.
                if rearm_initial_save {
                    state.persistence.arm_initial_campaign_save();
                }
                Self::start_campaign_scenario(
                    state,
                    crate::app::loading::pump::LoadingRequest::campaign(*startup),
                );
            }
        }
    }
}
