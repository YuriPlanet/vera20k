//! VERA's `/hc` room command: the host gives the room's players their own
//! starting credits, for a handicap or a bid for a side or a start
//! ([`crate::skirmish_launch::SeatCredits`]). Typed into the room's chat, it
//! is never sent as chat.
//!
//! - `/hc 9050/10950` gives each player, in seat order, the amount in its
//!   place; spectators are passed over.
//! - `/hc -950` and `/hc +950` move 950 from the first player to the second
//!   or back, from the room's credits, in a room of two players.
//! - `/hc off` gives every player the room's credits again; `/hc` alone
//!   says how to use it.

use crate::app::match_runtime::session::MatchSession;
use crate::skirmish_launch::{MAX_SEAT_CREDITS, SeatCredits, SkirmishLaunchSession};

const COMMAND: &str = "/hc";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Command {
    /// `/hc` alone.
    Usage,
    /// `/hc off`.
    Clear,
    /// `/hc -950` (negative) or `/hc +950`: what the first player gets on
    /// top of the room's credits, and the second gives up.
    Transfer(i32),
    /// `/hc 9050/10950`: each player's amount, in seat order.
    Assign(Vec<i32>),
}

/// Why the room did not take a command: a `VERA:` line for the chat log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Refusal {
    Usage,
    HostOnly,
    NotHere,
    Count(usize),
    TwoPlayers,
    Range,
}

/// The command `text` holds, or `None` when it is chat.
pub(super) fn parse(text: &str) -> Option<Result<Command, Refusal>> {
    let text = text.trim();
    let head = text.get(..COMMAND.len())?;
    let rest = &text[COMMAND.len()..];
    if !head.eq_ignore_ascii_case(COMMAND)
        || rest.chars().next().is_some_and(|c| !c.is_whitespace())
    {
        return None;
    }
    let rest = rest.trim();
    Some(if rest.is_empty() {
        Ok(Command::Usage)
    } else if rest.eq_ignore_ascii_case("off") {
        Ok(Command::Clear)
    } else if let Some(signed) = rest.strip_prefix(['+', '-']) {
        amount(signed).map(|amount| {
            Command::Transfer(if rest.starts_with('-') {
                -amount
            } else {
                amount
            })
        })
    } else {
        rest.split('/')
            .map(amount)
            .collect::<Result<_, _>>()
            .map(Command::Assign)
    })
}

/// One amount: digits, which `,`, `.`, `'`, `_` or spaces may group.
fn amount(text: &str) -> Result<i32, Refusal> {
    let digits: String = text
        .chars()
        .filter(|c| !matches!(c, ',' | '.' | '\'' | '_') && !c.is_whitespace())
        .collect();
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Refusal::Usage);
    }
    digits
        .parse::<i32>()
        .ok()
        .filter(|amount| *amount <= MAX_SEAT_CREDITS)
        .ok_or(Refusal::Range)
}

/// The rows of the room's players, in seat order: its seated people and its
/// AI, not its spectators.
pub(super) fn player_rows(launch: &SkirmishLaunchSession) -> Vec<u8> {
    let mut rows: Vec<u8> = launch
        .humans
        .iter()
        .filter(|human| !human.is_observer())
        .filter_map(|human| human.raw_slot_index)
        .chain(launch.opponents.iter().map(|ai| ai.raw_slot_index))
        .collect();
    rows.sort_unstable();
    rows.dedup();
    rows
}

/// The seats' credits after `command`, from the room's `base` credits.
pub(super) fn seats_after(
    command: &Command,
    base: i32,
    rows: &[u8],
) -> Result<Vec<SeatCredits>, Refusal> {
    let amounts = match command {
        Command::Usage => return Err(Refusal::Usage),
        Command::Clear => return Ok(Vec::new()),
        Command::Transfer(_) if rows.len() != 2 => return Err(Refusal::TwoPlayers),
        Command::Transfer(amount) => vec![
            base.checked_add(*amount).ok_or(Refusal::Range)?,
            base.checked_sub(*amount).ok_or(Refusal::Range)?,
        ],
        Command::Assign(amounts) if amounts.len() != rows.len() => {
            return Err(Refusal::Count(rows.len()));
        }
        Command::Assign(amounts) => amounts.clone(),
    };
    if amounts
        .iter()
        .any(|amount| !(0..=MAX_SEAT_CREDITS).contains(amount))
    {
        return Err(Refusal::Range);
    }
    // A seat given the room's own credits needs no entry of its own.
    Ok(rows
        .iter()
        .zip(amounts)
        .filter(|&(_, credits)| credits != base)
        .map(|(&row, credits)| SeatCredits { row, credits })
        .collect())
}

/// Runs a command the host typed into its room's chat: `Ok(true)` when the
/// seats' credits changed. `elsewhere` is a room whose money is not the
/// host's to give: Quick Match or a cooperative mission.
pub(super) fn run(
    session: &mut MatchSession,
    elsewhere: bool,
    starting: bool,
    command: Result<Command, Refusal>,
) -> anyhow::Result<Result<bool, Refusal>> {
    let Some(launch) = session.network_setup() else {
        return Ok(Err(Refusal::NotHere));
    };
    if !session.host() {
        return Ok(Err(Refusal::HostOnly));
    }
    if elsewhere || starting || session.campaign_room().is_some() {
        return Ok(Err(Refusal::NotHere));
    }
    let seats = match command.and_then(|command| {
        seats_after(
            &command,
            launch.options.starting_credits,
            &player_rows(launch),
        )
    }) {
        Ok(seats) => seats,
        Err(refusal) => return Ok(Err(refusal)),
    };
    let mut options = launch.options.clone();
    if options.seat_credits == seats {
        return Ok(Ok(false));
    }
    options
        .set_seat_credits(seats)
        .map_err(|error| anyhow::anyhow!(error))?;
    session.set_network_options(options)?;
    Ok(Ok(true))
}

/// The line that answers a refused command.
pub(super) fn refusal_line(refusal: Refusal) -> String {
    match refusal {
        Refusal::Usage => crate::i18n::tr("VERA:SeatCreditsUsage"),
        Refusal::HostOnly => crate::i18n::tr("VERA:SeatCreditsHostOnly"),
        Refusal::NotHere => crate::i18n::tr("VERA:SeatCreditsNotHere"),
        Refusal::Count(players) => crate::i18n::tr_count("VERA:SeatCreditsCount", players, &[]),
        Refusal::TwoPlayers => crate::i18n::tr("VERA:SeatCreditsTwoPlayers"),
        Refusal::Range => {
            crate::i18n::tr_fill("VERA:SeatCreditsRange", &[("max", &MAX_SEAT_CREDITS)])
        }
    }
}

/// What every player of the room starts with, in seat order: `name` gives
/// a row's player its name.
pub(super) fn summary_line(launch: &SkirmishLaunchSession, name: impl Fn(u8) -> String) -> String {
    if launch.options.seat_credits.is_empty() {
        return crate::i18n::tr("VERA:SeatCreditsCleared");
    }
    let players = player_rows(launch)
        .into_iter()
        .map(|row| {
            format!(
                "{} {}",
                name(row),
                launch.options.seat_starting_credits(Some(row))
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    crate::i18n::tr_fill("VERA:SeatCreditsSet", &[("players", &players)])
}

/// The credits a row's player starts with when the host gave it its own,
/// for its roster row.
pub(super) fn row_credits(launch: &SkirmishLaunchSession, row: u8) -> Option<i32> {
    launch
        .options
        .seat_credits
        .iter()
        .find(|seat| seat.row == row)
        .map(|seat| seat.credits)
}

#[cfg(all(test, tests_app_online))]
mod tests {
    use super::*;

    fn seat(row: u8, credits: i32) -> SeatCredits {
        SeatCredits { row, credits }
    }

    /// Two people and an AI in row 28 (`tests/fixtures/lobby/options.json`).
    fn room(host: bool) -> MatchSession {
        use crate::app::match_runtime::session::NetworkReturnContext;
        let rooms = crate::test_fixture::json("tests/fixtures/lobby/options.json");
        let launch: SkirmishLaunchSession =
            serde_json::from_value(rooms["rooms"]["generated_map_for_thirty"]["launch"].clone())
                .unwrap();
        let mut room = MatchSession::default();
        room.enter_network(NetworkReturnContext::Wol);
        room.accept_network_setup(launch, host, None, true).unwrap();
        room
    }

    #[test]
    fn the_host_gives_the_room_players_their_credits() {
        let mut host = room(true);
        let launch = host.network_setup().unwrap();
        assert_eq!(player_rows(launch), [0, 1, 28]);
        let typed = |line: &str| parse(line).unwrap();
        assert_eq!(
            run(&mut host, false, false, typed("/hc -950")).unwrap(),
            Err(Refusal::TwoPlayers)
        );
        assert_eq!(
            run(&mut host, false, false, typed("/hc 9050/10950/10000")).unwrap(),
            Ok(true)
        );
        let launch = host.network_setup().unwrap();
        assert_eq!(launch.options.seat_credits, [seat(0, 9050), seat(1, 10950)]);
        assert_eq!(row_credits(launch, 1), Some(10950));
        assert_eq!(row_credits(launch, 28), None);
        assert_eq!(
            summary_line(launch, |row| format!("P{row}")),
            "Starting credits: P0 9050, P1 10950, P28 10000"
        );
        // The same split again changes nothing to publish.
        assert_eq!(
            run(&mut host, false, false, typed("/hc 9050/10950/10000")).unwrap(),
            Ok(false)
        );
        assert_eq!(
            run(&mut host, false, true, typed("/hc off")).unwrap(),
            Err(Refusal::NotHere)
        );
        assert_eq!(
            run(&mut host, false, false, typed("/hc off")).unwrap(),
            Ok(true)
        );
        assert!(
            host.network_setup()
                .unwrap()
                .options
                .seat_credits
                .is_empty()
        );
        let mut guest = room(false);
        assert_eq!(
            run(&mut guest, false, false, typed("/hc 1/2/3")).unwrap(),
            Err(Refusal::HostOnly)
        );
    }

    #[test]
    fn only_the_command_word_is_a_command() {
        assert_eq!(parse("hello"), None);
        assert_eq!(parse("/hcx 5"), None);
        assert_eq!(parse("/h"), None);
        assert_eq!(parse("/hc"), Some(Ok(Command::Usage)));
        assert_eq!(parse("  /HC OFF "), Some(Ok(Command::Clear)));
        assert_eq!(parse("/hc -950"), Some(Ok(Command::Transfer(-950))));
        assert_eq!(parse("/hc +950"), Some(Ok(Command::Transfer(950))));
        assert_eq!(
            parse("/hc 9050/10,950"),
            Some(Ok(Command::Assign(vec![9050, 10950])))
        );
        assert_eq!(
            parse("/hc 9.050 / 10950 / 0"),
            Some(Ok(Command::Assign(vec![9050, 10950, 0])))
        );
        assert_eq!(parse("/hc lots"), Some(Err(Refusal::Usage)));
        assert_eq!(parse("/hc 9050//10950"), Some(Err(Refusal::Usage)));
        assert_eq!(parse("/hc --5"), Some(Err(Refusal::Usage)));
        assert_eq!(parse("/hc 99999999999"), Some(Err(Refusal::Range)));
    }

    #[test]
    fn a_transfer_moves_credits_between_the_two_players() {
        let rows = [0, 3];
        assert_eq!(
            seats_after(&Command::Transfer(-950), 10000, &rows),
            Ok(vec![seat(0, 9050), seat(3, 10950)])
        );
        assert_eq!(
            seats_after(&Command::Transfer(950), 10000, &rows),
            Ok(vec![seat(0, 10950), seat(3, 9050)])
        );
        assert_eq!(seats_after(&Command::Transfer(0), 10000, &rows), Ok(vec![]));
        assert_eq!(
            seats_after(&Command::Transfer(-10001), 10000, &rows),
            Err(Refusal::Range)
        );
        assert_eq!(
            seats_after(&Command::Transfer(-950), 10000, &[0, 1, 2]),
            Err(Refusal::TwoPlayers)
        );
    }

    #[test]
    fn amounts_go_to_the_players_in_seat_order() {
        // A 1v3: the lone player starts with 30,000, the AI keep the room's.
        assert_eq!(
            seats_after(
                &Command::Assign(vec![30000, 10000, 10000, 5000]),
                10000,
                &[0, 1, 2, 4]
            ),
            Ok(vec![seat(0, 30000), seat(4, 5000)])
        );
        assert_eq!(
            seats_after(&Command::Assign(vec![9050]), 10000, &[0, 1]),
            Err(Refusal::Count(2))
        );
        assert_eq!(seats_after(&Command::Clear, 10000, &[0, 1]), Ok(vec![]));
        assert_eq!(
            seats_after(&Command::Usage, 10000, &[0, 1]),
            Err(Refusal::Usage)
        );
    }
}
