//! VERA's room Teams: the host's Teams count, and the Quick Team Setup and
//! Bulk Seat Actions lists in its team bar ([`super::team_menus`]). With
//! Teams set the session keeps every seated player on one of the room's
//! teams (`MatchSession::set_network_teams`); with it Off the room is one
//! free-for-all box. Team Starts seats each team's players next to each
//! other, as it does in skirmish
//! ([`crate::ui::skirmish_shell::starts_by_team`]), and Team Colors gives
//! each team its own range of hues
//! ([`crate::ui::team_tools::colors_by_team`]). The lobby weighs the players
//! and answers a balance with each one's team (`wol::balance_teams`).

use super::*;
use crate::app::frontend::frontend_owners::SkirmishAuxOwner;
use crate::app::frontend::skirmish_session::MultiplayerShellRuntime;
use crate::app::maps::Maps;
use crate::app::match_runtime::session::{MatchSession, SeatPick};
use crate::app::process_assets::ProcessAssets;
use crate::app::shell_network_setup::NetworkSetupProtocol;
use crate::app::shell_wol::WolVisit;
use crate::skirmish_launch::{
    LaunchStartPosition, LaunchTeam, NETWORK_PLAYER_SLOT_COUNT, SkirmishLaunchSession,
};
use crate::util::config::GameConfig;

/// The host sets the room's Teams, Off or a count, and the options carry it.
pub(super) fn set_teams(
    protocol: &mut Option<NetworkSetupProtocol>,
    session: &mut MatchSession,
    teams: Option<u8>,
) -> anyhow::Result<()> {
    session.set_network_teams(teams)?;
    actions::queue(protocol, NetworkSetupRequest::PublishOptions);
    Ok(())
}

/// Only a lobby known to predate watching may need a room rule omitted.
pub fn lobby_refused_option(
    wol: Option<&WolVisit>,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    protocol: &mut Option<NetworkSetupProtocol>,
    session: &mut MatchSession,
) -> Option<&'static str> {
    let lobby_watches = wol.and_then(|visit| visit.lobby_watches());
    if lobby_watches == Some(false)
        && super::maps::generated_selection(session)
        && multiplayer_shell_runtime.start_staging().count
            > crate::map::preview::NATIVE_START_STAGING_SLOTS as i32
    {
        return Some("VERA:BigRandomMapNotTaken");
    }
    let line = refused_room_rule(session, lobby_watches)?;
    actions::queue(protocol, NetworkSetupRequest::PublishOptions);
    Some(line)
}

/// Older lobbies may refuse the latest host rules even when they list
/// matches. A lobby can support Retail before Fix Original Gameplay Bugs,
/// so try keeping the room's pathfinder and ranked eligibility intact first.
/// `None` when the refused options carried none, so the refusal stands.
pub fn lobby_refused_newest_option(
    protocol: &mut Option<NetworkSetupProtocol>,
    session: &mut MatchSession,
) -> Option<&'static str> {
    let line = refused_newest_option(session)?;
    actions::queue(protocol, NetworkSetupRequest::PublishOptions);
    Some(line)
}

fn refused_newest_option(session: &mut MatchSession) -> Option<&'static str> {
    if !session.host() {
        return None;
    }
    let mut options = session.network_setup()?.options.clone();
    let line = if options.host_rules.has_economy_overrides() {
        options.host_rules.clear_economy_overrides();
        "VERA:EconomyNotTaken"
    } else if options.host_rules.dropship_loadout {
        options.host_rules.dropship_loadout = false;
        "VERA:DropshipLoadoutNotTaken"
    } else if !options.seat_credits.is_empty() {
        options.seat_credits.clear();
        "VERA:SeatCreditsNotTaken"
    } else if options.host_rules.automation_allowed {
        options.host_rules.automation_allowed = false;
        "VERA:AllowAutomationNotTaken"
    } else if options.host_rules.unit_rebalance {
        options.host_rules.unit_rebalance = false;
        "VERA:UnitRebalanceNotTaken"
    } else if options.host_rules.fix_original_bugs {
        options.host_rules.fix_original_bugs = false;
        "VERA:FixOriginalBugsNotTaken"
    } else if options.host_rules.retail_pathfinding {
        options.host_rules.retail_pathfinding = false;
        "VERA:RetailPathfindingNotTaken"
    } else if options.no_harvester_auto_attack {
        options.no_harvester_auto_attack = false;
        "VERA:NoHarvesterAutoAttackNotTaken"
    } else if options.host_rules.building_production_queue {
        options.host_rules.building_production_queue = false;
        "VERA:BuildingQueueNotTaken"
    } else {
        return None;
    };
    session.set_network_options(options).ok()?;
    Some(line)
}

fn refused_room_rule(
    session: &mut MatchSession,
    lobby_watches: Option<bool>,
) -> Option<&'static str> {
    // All these keys predate watching. An unknown capability is rechecked
    // before retry; an ordinary refusal from a current lobby keeps the room.
    if lobby_watches != Some(false) || !session.host() {
        return None;
    }
    let mut options = session.network_setup()?.options.clone();
    if options.host_rules.superweapon_limit != 0 {
        options.host_rules.superweapon_limit = 0;
        session.set_network_options(options).ok()?;
        Some("VERA:SuperweaponLimitNotTaken")
    } else if !options.host_rules.is_empty() {
        options.host_rules = Default::default();
        session.set_network_options(options).ok()?;
        Some("VERA:HostRulesNotTaken")
    } else if !session.network_queue().is_empty() {
        session.stop_network_queue().ok()?;
        Some("VERA:QueueNotTaken")
    } else if options.teams.is_some() {
        session.set_network_teams(None).ok()?;
        Some("VERA:TeamsNotTaken")
    } else {
        None
    }
}

/// The host's Balance Teams in Quick Team Setup, online: `/balance` in the
/// room's chat, as if typed.
pub(super) fn balance(protocol: &mut Option<NetworkSetupProtocol>) {
    actions::queue(protocol, NetworkSetupRequest::Balance);
}

/// Team Starts in a room with Teams set: each player's start by team, on
/// the room's map. With `keep_picks`, as the host's Start Game does, a
/// player keeps the start they picked and only those on Random get one, in
/// place of gamemd's farthest free start (`0x005D6890`); the Team Starts
/// item gives everyone one. People who picked one start keep it whatever
/// their teams and play there for its House's team ([`HouseSeat`]); a
/// computer player keeps a start it shares only with its own team
/// ([`computer_player_off_its_teams_base`]). Where the room seats more
/// players than the map has starts, a team's people share its bases
/// ([`shared_bases`]); where the picks would leave a team none, a team that
/// picked several starts gives some up, everyone on each moving together
/// ([`fit_picks`]). Returns whether it gave any out.
pub(super) fn team_starts(
    game_config: Option<&GameConfig>,
    protocol: Option<&NetworkSetupProtocol>,
    skirmish_aux: &SkirmishAuxOwner,
    maps: &Maps,
    session: &mut MatchSession,
    process_assets: &mut ProcessAssets,
    keep_picks: bool,
) -> anyhow::Result<bool> {
    if session.network_teams().is_none() {
        return Ok(false);
    }
    let Some(map) = view::local_map_index(protocol, maps, session) else {
        return Ok(false);
    };
    let starts = crate::app::shell_skirmish::map_start_cells(skirmish_aux, maps, map);
    if starts.len() < 2 {
        return Ok(false);
    }
    let launch = session
        .network_setup()
        .ok_or_else(|| anyhow::anyhow!("no setup"))?;
    // A pick Team Starts cannot place stays out of its seating.
    let seats: Vec<HouseSeat> = house_seats(launch)
        .into_iter()
        .filter(|seat| {
            !keep_picks
                || !matches!(seat.start, LaunchStartPosition::Position(start)
                    if usize::from(start) >= starts.len())
        })
        .collect();
    let kept: Vec<Option<usize>> = seats
        .iter()
        .map(|seat| match seat.start {
            LaunchStartPosition::Position(start)
                if keep_picks && !computer_player_off_its_teams_base(&seats, seat) =>
            {
                Some(usize::from(start))
            }
            _ => None,
        })
        .collect();
    if kept.iter().all(Option::is_some) {
        return Ok(false);
    }
    // -2 is the Team list's no team, which plays alone. A seat that keeps
    // its start plays there for its House's team.
    let teams: Vec<i32> = seats
        .iter()
        .zip(&kept)
        .map(|(seat, kept)| match kept {
            Some(_) => seat.house_team.shell_value(),
            None => seat.team.shell_value(),
        })
        .collect();
    let bases = starts
        .len()
        .min(session.network_setup_capacity().unwrap_or(0).max(0) as usize);
    // Where even each team's picks on one start do not fit, as on a map
    // whose start waypoints skip a number, the picks stay and the rest are
    // dealt the starts left, any left over staying on Random.
    let shared = (session.network_shares_bases() && seats.len() > bases)
        .then(|| {
            let people: Vec<bool> = seats.iter().map(|seat| !seat.computer).collect();
            fit_picks(&teams, &people, &kept, bases)
        })
        .flatten();
    let drive = crate::app::shell_skirmish::map_drive_distances(
        game_config,
        maps.catalog(),
        process_assets,
        map,
        &starts,
    );
    let given = if let Some((base_of, bases)) = shared {
        let (base_teams, fixed): (Vec<i32>, Vec<Option<usize>>) = bases.into_iter().unzip();
        let given = crate::ui::skirmish_shell::starts_by_team(
            &starts,
            drive.as_deref(),
            &base_teams,
            &fixed,
        );
        base_of.into_iter().map(|base| given[base]).collect()
    } else {
        crate::ui::skirmish_shell::starts_by_team(&starts, drive.as_deref(), &teams, &kept)
    };
    let picks: Vec<(u8, SeatPick)> = seats
        .iter()
        .zip(given)
        .map(|(seat, start)| {
            let start = start.and_then(|start| u8::try_from(start).ok());
            let start = start.map_or(LaunchStartPosition::Auto, LaunchStartPosition::Position);
            (seat.row, SeatPick::Start(start))
        })
        .collect();
    session.set_network_seat_picks(&picks)?;
    Ok(true)
}

/// A row Team Starts seats: a seated person or a computer player.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct HouseSeat {
    row: u8,
    /// The team its row shows.
    team: LaunchTeam,
    /// The team it plays for on its start. VERA shared control: people on
    /// one start share its House and play its leader's team, whatever team
    /// their own rows show (`SkirmishLaunchSession::all_allied`). A computer
    /// player keeps its own House.
    house_team: LaunchTeam,
    start: LaunchStartPosition,
    computer: bool,
}

/// The rows Team Starts seats, in [`seats`]' order.
fn house_seats(launch: &SkirmishLaunchSession) -> Vec<HouseSeat> {
    // Each seated person's row and the team their House plays for.
    let people: Vec<(u8, LaunchTeam)> = launch
        .humans_with_house_leaders()
        .filter(|(_, human, _)| !human.is_observer())
        .filter_map(|(_, human, leader)| {
            Some((human.raw_slot_index?, launch.humans[leader].slot.team))
        })
        .collect();
    seats(launch)
        .into_iter()
        .map(|(row, team, start)| {
            let person = people.iter().find(|(held, _)| *held == row);
            HouseSeat {
                row,
                team,
                house_team: person.map_or(team, |&(_, house)| house),
                start,
                computer: person.is_none(),
            }
        })
        .collect()
}

/// Whether `seat` is a computer player on a start that a seat of another
/// team, or of none, also holds, as a later team change can leave one.
/// People keep a start they share whatever their teams; a computer player
/// keeps one it shares only with its own team, as Team Starts gives it.
fn computer_player_off_its_teams_base(seats: &[HouseSeat], seat: &HouseSeat) -> bool {
    seat.computer
        && matches!(seat.start, LaunchStartPosition::Position(_))
        && seats.iter().any(|other| {
            other.row != seat.row
                && other.start == seat.start
                && (other.house_team != seat.house_team || seat.house_team == LaunchTeam::None)
        })
}

/// A room sharing bases (`MatchSession::network_shares_bases`) that seats
/// more players than its map's `starts`. A seat keeps the start `kept`
/// gives it, as at the host's Start Game, and the seats on one kept start
/// are one base, of the team they play for. Every other seat needs a base:
/// a player on no team (-2) one of its own, a team without a base at least
/// one, and every start left over goes to the team with the most players
/// for each base, the first on a tie, while it has players without a start
/// to put there. A team's players without a start are dealt over its bases
/// in row order, each to the one seating the fewest, the first on a tie.
/// The people on one start share its House
/// ([`crate::skirmish_launch::SkirmishLaunchSession::humans_with_house_leaders`]), and
/// an AI there starts beside them in its own. Takes each seat's team and
/// kept start; returns each seat's base and each base's team and kept
/// start, or `None` when the map has too few starts even for that.
fn shared_bases(
    seats: &[i32],
    kept: &[Option<usize>],
    starts: usize,
) -> Option<(Vec<usize>, Vec<(i32, Option<usize>)>)> {
    // Each base's team, kept start and how many players it seats.
    let mut bases: Vec<(i32, Option<usize>, usize)> = Vec::new();
    let mut base_of = vec![0; seats.len()];
    for (seat, (&team, &start)) in seats.iter().zip(kept).enumerate() {
        let Some(start) = start else {
            continue;
        };
        let base = match bases.iter().position(|&(_, held, _)| held == Some(start)) {
            Some(base) => base,
            None => {
                bases.push((team, Some(start), 0));
                bases.len() - 1
            }
        };
        bases[base].2 += 1;
        base_of[seat] = base;
    }
    // Each team with players without a start and how many, in the order
    // they first sit.
    let mut teams: Vec<(i32, usize)> = Vec::new();
    let mut alone = 0;
    for (&team, start) in seats.iter().zip(kept) {
        match teams.iter_mut().find(|(on, _)| *on == team) {
            _ if start.is_some() => {}
            _ if team < 0 => alone += 1,
            Some((_, players)) => *players += 1,
            None => teams.push((team, 1)),
        }
    }
    // The players and bases a team has in all, with `new` bases.
    let in_all = |team: i32, waiting: usize, new: usize| {
        bases
            .iter()
            .filter(|&&(on, ..)| on == team)
            .fold((waiting, new), |(players, count), &(_, _, seated)| {
                (players + seated, count + 1)
            })
    };
    let mut new: Vec<usize> = teams
        .iter()
        .map(|&(team, _)| usize::from(in_all(team, 0, 0).1 == 0))
        .collect();
    let mut spare = starts.checked_sub(bases.len() + alone + new.iter().sum::<usize>())?;
    while spare > 0 {
        // a/b players for each base is more than c/d when a*d > c*b.
        let crowded = (0..teams.len())
            .filter(|&team| new[team] < teams[team].1)
            .max_by(|&a, &b| {
                let (a_players, a_bases) = in_all(teams[a].0, teams[a].1, new[a]);
                let (b_players, b_bases) = in_all(teams[b].0, teams[b].1, new[b]);
                (a_players * b_bases)
                    .cmp(&(b_players * a_bases))
                    .then(b.cmp(&a))
            });
        let Some(team) = crowded else {
            break;
        };
        new[team] += 1;
        spare -= 1;
    }
    for (&(team, _), &count) in teams.iter().zip(&new) {
        bases.extend(std::iter::repeat_n((team, None, 0), count));
    }
    for (seat, (&team, start)) in seats.iter().zip(kept).enumerate() {
        if start.is_some() {
            continue;
        }
        let base = if team < 0 {
            bases.push((team, None, 0));
            bases.len() - 1
        } else {
            (0..bases.len())
                .filter(|&base| bases[base].0 == team)
                .min_by_key(|&base| bases[base].2)?
        };
        bases[base].2 += 1;
        base_of[seat] = base;
    }
    let bases = bases
        .into_iter()
        .map(|(team, start, _)| (team, start))
        .collect();
    Some((base_of, bases))
}

/// [`shared_bases`] for picks that may leave a team no start, given which
/// seats are people. Until they fit, a team that picked several starts
/// gives up the one the fewest people picked, so a computer player's goes
/// first, the last in row order on a tie, and everyone on it moves to that
/// team's other start seating the fewest players, the first on a tie. Each
/// move frees a start and leaves no one without one. People who share a
/// start still share one, and its House still plays their team: whoever
/// leads it, one of the two starts' leaders or a teammate dealt there, is
/// on that team. A start played for no team (-2) is never given up or
/// joined, as its House plays alone. `None` when the map has too few starts
/// even with each team on one.
fn fit_picks(
    seats: &[i32],
    people: &[bool],
    kept: &[Option<usize>],
    starts: usize,
) -> Option<(Vec<usize>, Vec<(i32, Option<usize>)>)> {
    let mut kept = kept.to_vec();
    loop {
        if let Some(shared) = shared_bases(seats, &kept, starts) {
            return Some(shared);
        }
        // Each kept start, its team and how many people and players it
        // seats, in the order they are first sat on.
        let mut held: Vec<(usize, i32, usize, usize)> = Vec::new();
        for ((&team, &person), start) in seats.iter().zip(people).zip(&kept) {
            let Some(start) = *start else {
                continue;
            };
            let at = match held.iter().position(|&(on, ..)| on == start) {
                Some(at) => at,
                None => {
                    held.push((start, team, 0, 0));
                    held.len() - 1
                }
            };
            held[at].2 += usize::from(person);
            held[at].3 += 1;
        }
        let held_by = |team: i32| held.iter().filter(|&&(_, on, ..)| on == team).count();
        let (from, team, ..) = held
            .iter()
            .enumerate()
            .filter(|&(_, &(_, team, ..))| team >= 0 && held_by(team) > 1)
            .min_by_key(|&(index, &(_, _, picked, _))| (picked, std::cmp::Reverse(index)))
            .map(|(_, &start)| start)?;
        let to = held
            .iter()
            .filter(|&&(start, on, ..)| on == team && start != from)
            .min_by_key(|&&(.., players)| players)
            .map(|&(start, ..)| start)?;
        for start in &mut kept {
            if *start == Some(from) {
                *start = Some(to);
            }
        }
    }
}

pub use crate::app::match_protocol::network_setup::starts_needed;

/// The rows that play, in row order, with their teams and starts: the
/// seated people and the AI.
pub(super) fn seats(launch: &SkirmishLaunchSession) -> Vec<(u8, LaunchTeam, LaunchStartPosition)> {
    (0..NETWORK_PLAYER_SLOT_COUNT as u8)
        .filter_map(|row| {
            let human = launch
                .humans
                .iter()
                .find(|human| human.raw_slot_index == Some(row) && !human.is_observer())
                .map(|human| (row, human.slot.team, human.slot.start_position));
            human.or_else(|| {
                let ai = launch
                    .opponents
                    .iter()
                    .find(|ai| ai.raw_slot_index == row)?;
                Some((row, ai.team, ai.start_position))
            })
        })
        .collect()
}

/// Team Colors in a room with Teams set: every seated player's colour by
/// team ([`crate::ui::team_tools::colors_by_team`]), from the room's colour
/// list and the loaded rules' `[Colors]`. Players can still change theirs.
/// Returns whether it gave any out.
pub(super) fn team_colors(
    session: &mut MatchSession,
    rules: Option<&crate::rules::ruleset::RuleSet>,
) -> anyhow::Result<bool> {
    let Some(count) = session.network_teams() else {
        return Ok(false);
    };
    let Some(rules) = rules else {
        return Ok(false);
    };
    let listed = crate::ui::team_tools::listed_hues(rules);
    let launch = session
        .network_setup()
        .ok_or_else(|| anyhow::anyhow!("no setup"))?;
    // Every seated player is on one of the room's teams.
    let seats: Vec<(u8, u8)> = seats(launch)
        .into_iter()
        .filter_map(|(row, team, _)| match team {
            LaunchTeam::Team(team) => Some((row, team)),
            LaunchTeam::None => None,
        })
        .collect();
    let teams: Vec<u8> = seats.iter().map(|&(_, team)| team).collect();
    let picks: Vec<(u8, SeatPick)> = seats
        .iter()
        .zip(crate::ui::team_tools::colors_by_team(
            &listed, &teams, count,
        ))
        .filter_map(|(&(row, _), color)| Some((row, SeatPick::Color(color?))))
        .collect();
    if picks.is_empty() {
        return Ok(false);
    }
    session.set_network_seat_picks(&picks)?;
    Ok(true)
}

#[cfg(all(test, tests_app_online))]
mod tests {
    use super::*;

    #[test]
    fn refused_options_keep_retail_pathfinding_when_the_lobby_lacks_gameplay_fixes() {
        use crate::app::match_runtime::session::NetworkReturnContext;
        let rooms = crate::test_fixture::json("tests/fixtures/lobby/options.json");
        let mut launch: SkirmishLaunchSession =
            serde_json::from_value(rooms["rooms"]["generated_map_for_thirty"]["launch"].clone())
                .unwrap();
        launch.options.no_harvester_auto_attack = true;
        launch.options.host_rules.building_production_queue = true;
        launch.options.host_rules.superweapon_limit = 7;
        launch.options.host_rules.fix_original_bugs = true;
        launch.options.host_rules.unit_rebalance = true;
        launch.options.host_rules.dropship_loadout = true;
        launch.options.host_rules.retail_pathfinding = true;
        launch.options.host_rules.automation_allowed = true;
        launch.options.seat_credits = vec![crate::skirmish_launch::SeatCredits {
            row: 0,
            player: None,
            credits: 9050,
        }];
        let previous = launch.options.clone();
        launch.options.host_rules.crate_maximum = Some(32);
        launch.options.host_rules.crate_minimum = Some(4);
        launch.options.host_rules.crate_regen_minutes = Some(5);
        launch.options.host_rules.tiberium_value_percent = Some(200);
        launch.options.host_rules.tiberium_growth_percent = Some(0);
        let mut room = MatchSession::default();
        room.enter_network(NetworkReturnContext::Wol);
        room.accept_network_setup(launch, true, None, true).unwrap();
        assert_eq!(refused_newest_option(&mut room), Some("VERA:EconomyNotTaken"));
        assert_eq!(room.network_setup().unwrap().options, previous);
        // Only further refusals drop Dropships, then the seats' own credits.
        assert_eq!(
            refused_newest_option(&mut room),
            Some("VERA:DropshipLoadoutNotTaken")
        );
        let options = &room.network_setup().unwrap().options;
        assert!(!options.host_rules.dropship_loadout);
        assert!(!options.seat_credits.is_empty());
        assert_eq!(
            refused_newest_option(&mut room),
            Some("VERA:SeatCreditsNotTaken")
        );
        let options = &room.network_setup().unwrap().options;
        assert!(options.seat_credits.is_empty());
        assert!(options.host_rules.automation_allowed);
        assert_eq!(
            refused_newest_option(&mut room),
            Some("VERA:AllowAutomationNotTaken")
        );
        let options = &room.network_setup().unwrap().options;
        assert!(!options.host_rules.automation_allowed);
        assert!(options.host_rules.unit_rebalance);
        assert_eq!(
            refused_newest_option(&mut room),
            Some("VERA:UnitRebalanceNotTaken")
        );
        let options = &room.network_setup().unwrap().options;
        assert!(!options.host_rules.unit_rebalance);
        assert!(options.host_rules.fix_original_bugs);
        assert_eq!(
            refused_newest_option(&mut room),
            Some("VERA:FixOriginalBugsNotTaken")
        );
        let options = &room.network_setup().unwrap().options;
        assert!(!options.host_rules.fix_original_bugs);
        assert!(options.host_rules.retail_pathfinding);
        // Only a second refusal warrants trying the default pathfinder.
        assert_eq!(
            refused_newest_option(&mut room),
            Some("VERA:RetailPathfindingNotTaken")
        );
        let options = &room.network_setup().unwrap().options;
        assert!(!options.host_rules.retail_pathfinding);
        assert!(options.no_harvester_auto_attack);
        assert_eq!(
            refused_newest_option(&mut room),
            Some("VERA:NoHarvesterAutoAttackNotTaken")
        );
        let options = &room.network_setup().unwrap().options;
        assert!(!options.no_harvester_auto_attack);
        assert!(options.host_rules.building_production_queue);
        assert_eq!(
            refused_newest_option(&mut room),
            Some("VERA:BuildingQueueNotTaken")
        );
        let rules = &room.network_setup().unwrap().options.host_rules;
        assert!(!rules.building_production_queue);
        assert_eq!(rules.superweapon_limit, 7);
        assert_eq!(refused_newest_option(&mut room), None);
    }

    #[test]
    fn only_a_confirmed_legacy_lobby_can_drop_a_host_rule() {
        use crate::app::match_runtime::session::NetworkReturnContext;
        let rooms = crate::test_fixture::json("tests/fixtures/lobby/options.json");
        let mut launch: SkirmishLaunchSession =
            serde_json::from_value(rooms["rooms"]["generated_map_for_thirty"]["launch"].clone())
                .unwrap();
        launch.options.host_rules.superweapon_limit = 7;
        let mut room = MatchSession::default();
        room.enter_network(NetworkReturnContext::Wol);
        room.accept_network_setup(launch, true, None, true).unwrap();
        assert_eq!(refused_room_rule(&mut room, None), None);
        assert_eq!(refused_room_rule(&mut room, Some(true)), None);
        assert_eq!(
            room.network_setup()
                .unwrap()
                .options
                .host_rules
                .superweapon_limit,
            7
        );
        assert_eq!(
            refused_room_rule(&mut room, Some(false)),
            Some("VERA:SuperweaponLimitNotTaken")
        );
        assert_eq!(
            room.network_setup()
                .unwrap()
                .options
                .host_rules
                .superweapon_limit,
            0
        );
    }

    /// Four players on Team A, three on B and one on no team on a
    /// four-start map: the lone player keeps a base of its own, each team
    /// gets one, and the spare start goes to A, with more players for each
    /// base. Three teams on two starts get none.
    #[test]
    fn shared_bases_give_the_spare_start_to_the_crowded_team() {
        // Rows: A, B, A, B, none, A, B, A.
        let seats = [0, 1, 0, 1, -2, 0, 1, 0];
        let (base_of, bases) = shared_bases(&seats, &[None; 8], 4).unwrap();
        assert_eq!(bases, [(0, None), (0, None), (1, None), (-2, None)]);
        assert_eq!(base_of, [0, 2, 1, 2, 3, 0, 2, 1]);
        assert_eq!(shared_bases(&[0, 1, 2], &[None; 3], 2), None);
    }

    /// At Start Game the people who picked a start keep it, and the rest
    /// are seated around them: A's two on start 0 count as one base, so the
    /// spare start goes to A's third and B's two share the last. With no
    /// start to spare, a team joins its own base.
    #[test]
    fn shared_bases_keep_the_starts_people_picked() {
        // Rows: A on 0, A on 0, A, B, B.
        let kept = [Some(0), Some(0), None, None, None];
        let (base_of, bases) = shared_bases(&[0, 0, 0, 1, 1], &kept, 3).unwrap();
        assert_eq!(bases, [(0, Some(0)), (0, None), (1, None)]);
        assert_eq!(base_of, [0, 0, 1, 2, 2]);
        // Rows: A on 1, B, A.
        let (base_of, bases) = shared_bases(&[0, 1, 0], &[Some(1), None, None], 2).unwrap();
        assert_eq!(bases, [(0, Some(1)), (1, None)]);
        assert_eq!(base_of, [0, 1, 0]);
    }

    /// Picks that would leave a team no start: a team that picked several
    /// gives up the one the fewest people picked, the later on a tie, and
    /// everyone on it moves together to the team's start seating the
    /// fewest. A seat's team here is the one it plays for, so a B player
    /// sharing a start that A leads counts as A. A start played for no team
    /// stays, and three teams on two starts get none.
    #[test]
    fn fit_picks_move_a_teams_smallest_start_whole() {
        // Every seat a person.
        let fit = |seats: &[i32], kept: &[Option<usize>], starts| {
            fit_picks(seats, &vec![true; seats.len()], kept, starts)
        };
        // Rows: A on 0, A on 1, B.
        let kept = [Some(0), Some(1), None];
        assert_eq!(shared_bases(&[0, 0, 1], &kept, 2), None);
        let (base_of, bases) = fit(&[0, 0, 1], &kept, 2).unwrap();
        assert_eq!(bases, [(0, Some(0)), (1, None)]);
        assert_eq!(base_of, [0, 0, 1]);
        // Rows: A on 0, A on 1, A on 1, B: the lone pick moves, not the pair.
        let kept = [Some(0), Some(1), Some(1), None];
        let (base_of, bases) = fit(&[0, 0, 0, 1], &kept, 2).unwrap();
        assert_eq!(bases, [(0, Some(1)), (1, None)]);
        assert_eq!(base_of, [0, 0, 0, 1]);
        // Rows: A on 0, A on 0, A on 1, B on 1, B: the pair on 1 moves.
        let kept = [Some(0), Some(0), Some(1), Some(1), None];
        let (base_of, bases) = fit(&[0, 0, 0, 0, 1], &kept, 2).unwrap();
        assert_eq!(bases, [(0, Some(0)), (1, None)]);
        assert_eq!(base_of, [0, 0, 0, 0, 1]);
        // Rows: A on 0, B on 0, A on 1, A on 2, A on 3, B: 3 joins 1.
        let kept = [Some(0), Some(0), Some(1), Some(2), Some(3), None];
        let (base_of, bases) = fit(&[0, 0, 0, 0, 0, 1], &kept, 4).unwrap();
        assert_eq!(bases, [(0, Some(0)), (0, Some(1)), (0, Some(2)), (1, None)]);
        assert_eq!(base_of, [0, 0, 1, 2, 1, 3]);
        // Rows: B on 0, B on 1, A on 2, A on 2, A on 3, A on 3, C: B's
        // later lone pick moves, not a pair of A's.
        let kept = [Some(0), Some(1), Some(2), Some(2), Some(3), Some(3), None];
        let (base_of, bases) = fit(&[1, 1, 0, 0, 0, 0, 2], &kept, 4).unwrap();
        assert_eq!(bases, [(1, Some(0)), (0, Some(2)), (0, Some(3)), (2, None)]);
        assert_eq!(base_of, [0, 0, 1, 1, 2, 2, 3]);
        // Rows: A on 0, A on 1, A on 2, B, C: A gives up two.
        let kept = [Some(0), Some(1), Some(2), None, None];
        let (base_of, bases) = fit(&[0, 0, 0, 1, 2], &kept, 3).unwrap();
        assert_eq!(bases, [(0, Some(0)), (1, None), (2, None)]);
        assert_eq!(base_of, [0, 0, 0, 1, 2]);
        // Rows: B, two of A's computer players on 0, a person of A on 1:
        // the computer players move, though they seat more.
        let kept = [None, Some(0), Some(0), Some(1)];
        let people = [true, false, false, true];
        let (base_of, bases) = fit_picks(&[1, 0, 0, 0], &people, &kept, 2).unwrap();
        assert_eq!(bases, [(0, Some(1)), (1, None)]);
        assert_eq!(base_of, [1, 0, 0, 0]);
        // Rows: no team on 0, A on 1, A on 2, B.
        let kept = [Some(0), Some(1), Some(2), None];
        let (base_of, bases) = fit(&[-2, 0, 0, 1], &kept, 3).unwrap();
        assert_eq!(bases, [(-2, Some(0)), (0, Some(1)), (1, None)]);
        assert_eq!(base_of, [0, 1, 1, 2]);
        assert_eq!(fit(&[0, 1, 2], &[Some(0), Some(1), None], 2), None);
        assert_eq!(fit(&[-2, -2, 1], &[Some(0), Some(1), None], 2), None);
    }

    /// A room on the thirty-player map with Teams set: rows 0 and 1, on
    /// Teams A and B, both pick start 3, and the AI in row 2, on B, is
    /// there too.
    fn shared_start_room() -> SkirmishLaunchSession {
        let rooms = crate::test_fixture::json("tests/fixtures/lobby/options.json");
        let mut launch: SkirmishLaunchSession =
            serde_json::from_value(rooms["rooms"]["generated_map_for_thirty"]["launch"].clone())
                .unwrap();
        launch.options.teams = Some(2);
        let start = LaunchStartPosition::Position(3);
        for (human, team) in launch.humans.iter_mut().zip(0..) {
            human.slot.team = LaunchTeam::Team(team);
            human.slot.start_position = start;
        }
        let ai = &mut launch.opponents[0];
        (ai.raw_slot_index, ai.team, ai.start_position) = (2, LaunchTeam::Team(1), start);
        launch
    }

    /// People who pick one start share its House and play there for its
    /// leader's team, whatever their own, so Start Game keeps it for both.
    /// An AI keeps a start it shares only with its own team.
    #[test]
    fn people_keep_a_start_they_share_whatever_their_teams() {
        let mut launch = shared_start_room();
        let seats = house_seats(&launch);
        let (a, b) = (LaunchTeam::Team(0), LaunchTeam::Team(1));
        let played: Vec<_> = seats
            .iter()
            .map(|seat| (seat.row, seat.team, seat.house_team, seat.computer))
            .collect();
        assert_eq!(
            played,
            [(0, a, a, false), (1, b, a, false), (2, b, b, true)]
        );
        let off = |seats: &[HouseSeat]| {
            seats
                .iter()
                .map(|seat| computer_player_off_its_teams_base(seats, seat))
                .collect::<Vec<_>>()
        };
        assert_eq!(off(&seats), [false, false, true]);
        launch.opponents[0].team = a;
        assert_eq!(off(&house_seats(&launch)), [false; 3]);
    }

    /// On a four-start map with Teams set, rows 0 and 1, the AI in row 2
    /// and a person seated past the map's seats in row 4 all hold start 3.
    /// Turning Teams Off keeps all three controllers and sends the AI
    /// back to Random. A guest who then picks Watch releases the start.
    #[test]
    fn teams_off_keeps_a_start_people_share_and_a_watcher_holds_none() {
        use crate::app::match_runtime::session::NetworkReturnContext;
        let mut launch = shared_start_room();
        let mut past = launch.humans[0].clone();
        past.name = "Past".into();
        past.raw_slot_index = Some(4);
        launch.humans.push(past);
        let mode = launch.mode.clone();
        let mut room = MatchSession::default();
        room.enter_network(NetworkReturnContext::Wol);
        room.accept_network_setup(launch, true, Some(7), true)
            .unwrap();
        room.select_network_map(mode, "FOUR.MAP".into(), 4).unwrap();
        room.set_network_spectators(true).unwrap();
        let start = LaunchStartPosition::Position(3);
        let picks = [0, 1, 2, 4].map(|row| (row, SeatPick::Start(start)));
        room.set_network_seat_picks(&picks).unwrap();
        // Each person's watching and start, then the AI's.
        let starts = |room: &MatchSession| {
            let launch = room.network_setup().unwrap();
            let people = launch
                .humans
                .iter()
                .map(|human| (human.is_observer(), human.slot.start_position));
            let ai = launch.opponents.iter().map(|ai| (false, ai.start_position));
            people.chain(ai).collect::<Vec<_>>()
        };
        room.set_network_teams(None).unwrap();
        let random = LaunchStartPosition::Auto;
        assert_eq!(
            starts(&room),
            [
                (false, start),
                (false, start),
                (false, start),
                (false, random)
            ]
        );
        let guest = room.network_setup().unwrap().humans[1].slot.clone();
        room.accept_network_peer_choices(1, guest, true, None)
            .unwrap();
        assert_eq!(
            starts(&room),
            [
                (false, start),
                (true, random),
                (false, start),
                (false, random)
            ]
        );
    }
}
