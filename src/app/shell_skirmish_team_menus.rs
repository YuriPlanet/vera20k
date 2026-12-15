//! VERA's Quick Team Setup and Bulk Seat Actions on the Skirmish page: the
//! item the player picked from one of the two lists
//! (`SkirmishShellState::menu_pick`), carried out on the rows
//! (the shell state's `team_menus`). Team
//! Starts reads the selected map's starts and Team Colors the rules'
//! colours, which only the app holds.

use crate::app::PlatformState;
use crate::app::frontend::frontend_owners::SkirmishAuxOwner;
use crate::app::maps::Maps;
use crate::app::process_assets::ProcessAssets;
use crate::ui::skirmish_shell::{MenuPick, SkirmishShellState};
use crate::ui::team_tools::{SeatAction, TeamTool};
use crate::util::config::GameConfig;

/// Carries out the item last picked from the page's two lists, if any.
pub fn run_skirmish_menu_pick(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    skirmish_shell: &mut SkirmishShellState,
    skirmish_aux: &SkirmishAuxOwner,
    maps: &Maps,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &mut ProcessAssets,
) {
    let Some(pick) = skirmish_shell.take_menu_pick() else {
        return;
    };
    match pick {
        MenuPick::Team(TeamTool::Starts) => {
            skirmish_team_starts(
                config.game_config(),
                skirmish_shell,
                skirmish_aux,
                maps,
                process_assets,
            );
        }
        MenuPick::Team(TeamTool::AiStartsInOrder) => {
            let map = skirmish_shell.selected_map_idx();
            let starts = super::shell_skirmish::map_start_cells(skirmish_aux, maps, map);
            crate::ui::skirmish_shell::fill_computer_starts(
                skirmish_shell,
                maps.catalog().shell_maps(),
                starts.len(),
            );
        }
        MenuPick::Team(TeamTool::Colors) => {
            let listed = rules
                .map(crate::ui::team_tools::listed_hues)
                .unwrap_or_default();
            crate::ui::skirmish_shell::apply_team_colors(
                skirmish_shell,
                maps.catalog().shell_maps(),
                &listed,
            );
        }
        MenuPick::Team(TeamTool::Balance) => {
            crate::ui::skirmish_shell::balance_teams_by_strength(
                skirmish_shell,
                maps.catalog().shell_maps(),
            );
        }
        MenuPick::Team(TeamTool::Preset(preset)) => {
            crate::ui::skirmish_shell::apply_team_preset(
                skirmish_shell,
                maps.catalog().shell_maps(),
                preset,
            );
        }
        MenuPick::Seats(action) => skirmish_seat_action(skirmish_shell, maps, action),
        MenuPick::Profile(_)
        | MenuPick::CustomizeProfiles
        | MenuPick::CopilotOff
        | MenuPick::Copilot(_) => {}
    }
    platform.window.request_redraw();
}

/// Team Starts on the selected map: each playing row's start by team
/// ([`crate::ui::skirmish_shell::starts_by_team`]), from the map's start
/// cells and how far a ground unit drives between them. A map with fewer
/// than two starts gives none.
fn skirmish_team_starts(
    game_config: Option<&GameConfig>,
    skirmish_shell: &mut SkirmishShellState,
    skirmish_aux: &SkirmishAuxOwner,
    maps: &Maps,
    process_assets: &mut ProcessAssets,
) {
    let map = skirmish_shell.selected_map_idx();
    let starts = super::shell_skirmish::map_start_cells(skirmish_aux, maps, map);
    if starts.len() < 2 {
        return;
    }
    let seats =
        crate::ui::skirmish_shell::team_start_seats(skirmish_shell, maps.catalog().shell_maps());
    let drive = super::shell_skirmish::map_drive_distances(
        game_config,
        maps.catalog(),
        process_assets,
        map,
        &starts,
    );
    let teams: Vec<i32> = seats.iter().map(|&(_, team)| team).collect();
    let given = crate::ui::skirmish_shell::starts_by_team(&starts, drive.as_deref(), &teams, &[]);
    let rows: Vec<usize> = seats.iter().map(|&(row, _)| row).collect();
    crate::ui::skirmish_shell::apply_team_starts(skirmish_shell, &rows, &given);
}

/// A Bulk Seat Actions item; Fill with AI's random difficulty is drawn
/// for each row from the OS, as nothing the match replays depends on it.
fn skirmish_seat_action(skirmish_shell: &mut SkirmishShellState, maps: &Maps, action: SeatAction) {
    crate::ui::skirmish_shell::apply_seat_action(
        skirmish_shell,
        maps.catalog().shell_maps(),
        action,
        random_difficulty,
    );
}

/// A difficulty drawn from the OS for Fill with AI's random choice; Normal
/// where the OS gives no randomness.
pub fn random_difficulty() -> crate::skirmish_launch::AiDifficulty {
    let mut bits = [0u8; 1];
    match getrandom::fill(&mut bits) {
        Ok(()) => crate::ui::team_tools::drawn_difficulty(bits[0]),
        Err(_) => crate::skirmish_launch::AiDifficulty::Normal,
    }
}
