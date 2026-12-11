//! VERA's room bans on the countries players may play
//! ([`crate::sim::game_options::RoomBans`]). The host enforces them: a banned
//! choice becomes Random, and the host's Random draw passes banned countries
//! over. The ban on building types is the simulation's (`can_build`).

use crate::app::match_runtime::session::MatchSession;
use crate::rules::ruleset::CountryIdx;
use crate::sim::game_options::RoomBans;
use crate::skirmish_launch::{LaunchCountry, SkirmishLocalSlot};

/// Every `[Countries]` entry `bans` takes from the players. None in
/// Cooperative, whose campaign decides the countries.
pub(crate) fn banned_countries(
    session: &MatchSession,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    bans: RoomBans,
) -> Vec<LaunchCountry> {
    let Some(rules) = rules.filter(|_| !bans.is_empty() && !super::cooperative::current(session))
    else {
        return Vec::new();
    };
    (0..=u16::MAX)
        .map(CountryIdx)
        .take_while(|&index| rules.country_name(index).is_some())
        .filter(|&index| bans.bans_country(rules, index))
        .map(|index| LaunchCountry::from_country_index(u32::from(index.0)))
        .collect()
}

/// The room's current bans.
fn room_bans(session: &MatchSession) -> RoomBans {
    session
        .network_setup()
        .map_or_else(RoomBans::default, |launch| launch.options.bans)
}

/// A joining or choosing player asking for a banned country gets Random.
pub(super) fn admit_slot(
    session: &MatchSession,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    slot: &mut SkirmishLocalSlot,
) {
    if !slot.country_random
        && banned_countries(session, rules, room_bans(session)).contains(&slot.country)
    {
        slot.country_random = true;
    }
}

/// After the host bans a country, every row playing it goes to Random.
pub(super) fn clear_banned_rows(
    session: &mut MatchSession,
    rules: Option<&crate::rules::ruleset::RuleSet>,
) -> anyhow::Result<()> {
    let banned = banned_countries(session, rules, room_bans(session));
    session.random_for_network_countries(|country| banned.contains(&country))
}
