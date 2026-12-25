//! Read-only mission briefing and source authority for authored campaigns.

use crate::app::input::menus_state::MatchMenusState;
use crate::app::match_runtime::session::MatchSession;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::process_assets::ProcessAssets;
use crate::app::strings::Strings;
use crate::map::source::LoadedMapSource;
use crate::sim::control_authority::ControlScope;
use crate::sim::intern::InternedId;
use crate::sim::world::Simulation;

#[derive(Debug, Eq, PartialEq)]
struct RoleRow {
    source: Option<usize>,
    house: InternedId,
    allied: bool,
    control: ControlScope,
}

fn role_rows(sim: &Simulation) -> Vec<RoleRow> {
    let projection = sim.control_projection();
    let local = if sim.session().watcher() {
        None
    } else {
        projection.local_command_house()
    };
    let role_houses: Vec<_> = sim
        .session()
        .network_sources(sim.houses().len())
        .filter_map(|(source, index)| {
            Some((
                Some(usize::try_from(source).ok()?),
                *sim.houses().order().get(index)?,
            ))
        })
        .collect();
    let other_houses = sim
        .houses()
        .order()
        .iter()
        .copied()
        .filter(|house| {
            !role_houses
                .iter()
                .any(|&(_, role_house)| role_house == *house)
                && sim
                    .houses()
                    .get(house)
                    .is_some_and(|house| !house.multiplay_passive())
        })
        .map(|house| (None, house));
    role_houses
        .iter()
        .copied()
        .chain(other_houses)
        .map(|(source, house)| {
            let control = match local {
                Some(local) if projection.can_manage_primary_house(house, local) => {
                    ControlScope::OwnFull
                }
                Some(local) if projection.can_manage_from(house, local) => {
                    ControlScope::FullControl
                }
                Some(local) if projection.can_order_from(house, local) => ControlScope::UnitsOnly,
                Some(_) | None => ControlScope::None,
            };
            RoleRow {
                source,
                house,
                allied: local.is_some_and(|local| {
                    sim.house_alliances()
                        .is_allied(sim.interner(), local, house)
                }),
                control,
            }
        })
        .collect()
}

/// Populate the authored network-campaign briefing text on `menus`.
///
/// Two players can share a House and still see different authority over other
/// Houses, so this uses the same command projection as ordinary in-game
/// controls. Returns `true` when the mission briefing dialog should open.
pub fn prepare(
    session: &MatchSession,
    sim_runtime: &SimHost,
    loaded_map_source: Option<&LoadedMapSource>,
    process_assets: &ProcessAssets,
    strings: &Strings,
    menus: &mut MatchMenusState,
) -> bool {
    let Some(start) = session.network_authored_start() else {
        return false;
    };
    let Some(runtime) = sim_runtime.runtime() else {
        return false;
    };
    let sim = &runtime.simulation;
    let text = |key| strings.text(key);
    let briefing = match loaded_map_source {
        Some(LoadedMapSource::Loose { path, .. }) => {
            crate::util::content_crypt::read_bounded(path, crate::map::map_file::MAX_MAP_FILE_BYTES)
                .ok()
                .and_then(|bytes| {
                    crate::map::basic::briefing_text_with_csf(&bytes, strings.table())
                })
        }
        _ => None,
    }
    .or_else(|| {
        let assets = process_assets.manager()?;
        let mission =
            crate::rules::retail_sources::select_ini(assets, assets.ini_roots().mission()).ok()?;
        let name = sim.session().map_name();
        let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
        let key = crate::rules::campaign_loading::restate_briefing_key(&mission.ini, name);
        (key != "Brief:Error").then(|| strings.text(&key))
    })
    .unwrap_or_default();
    let mut lines = Vec::new();
    if !briefing.is_empty() {
        lines.push(briefing);
        lines.push(String::new());
    }
    lines.push(text("VERA:CampaignRoles"));
    for row in role_rows(sim) {
        let house = sim.house_display_name(row.house);
        let access = text(match row.control {
            ControlScope::OwnFull => "VERA:CampaignOwnHouse",
            ControlScope::FullControl => "VERA:CampaignFullControl",
            ControlScope::UnitsOnly => "VERA:CampaignUnitsOnly",
            ControlScope::None if row.allied => "VERA:CampaignAlliedHouse",
            ControlScope::None => "VERA:CampaignViewOnly",
        });
        let role = row
            .source
            .and_then(|source| start.authored.roles().get(source));
        let player = row
            .source
            .filter(|_| start.authored.player_count() > 1)
            .and_then(|source| session.campaign_room()?.playing_sources().get(source));
        lines.push(match (player, role) {
            (Some(seat), Some(role)) => {
                format!("{} · {} · {house} · {access}", seat.player, role.name)
            }
            (Some(seat), None) => format!("{} · {house} · {access}", seat.player),
            (None, Some(role)) => format!("{} · {house} · {access}", role.name),
            (None, None) => format!("{house} · {access}"),
        });
    }
    menus.set_restate_text(lines.join("\n"));
    true
}

#[cfg(all(test, tests_app_menus))]
mod tests {
    use super::*;
    use crate::rules::rule_policy::RulePolicy;
    use crate::sim::control_authority::{ControlGrant, ControlGrantLevel};
    use crate::sim::house_state::HouseState;
    use crate::sim::scenario_session::ScenarioGameMode;

    #[test]
    fn watcher_has_no_role_row_or_delegated_permission() {
        let mut sim = Simulation::new();
        sim.install_session_admission(
            ScenarioGameMode::Lan,
            None,
            RulePolicy::stock_campaign().with_counts_player_control_as_human(false),
        );
        let owner = sim.interner_mut_for_test().intern("Americans");
        let third = sim.interner_mut_for_test().intern("Russians");
        sim.houses_mut_for_test()
            .register(HouseState::new(owner, 0, None, true, 0, 10));
        sim.houses_mut_for_test()
            .register(HouseState::new(third, 0, None, false, 0, 10));
        let session = sim.session_mut_for_test();
        session.set_current_house_for_test(Some(owner));
        session.install_shared_house_sources_for_test(vec![0, 0], Some(1));
        sim.install_control_grants(vec![ControlGrant {
            source: 1,
            house: 1,
            level: ControlGrantLevel::UnitsOnly,
        }])
        .unwrap();
        let player_rows = role_rows(&sim);
        assert_eq!(player_rows.len(), 3);
        assert!(
            player_rows[..2]
                .iter()
                .all(|row| row.control == ControlScope::OwnFull)
        );
        assert_eq!(player_rows[2].control, ControlScope::UnitsOnly);

        sim.install_watcher();
        let watcher_rows = role_rows(&sim);
        assert_eq!(watcher_rows.len(), 3);
        assert!(watcher_rows[..2].iter().all(|row| row.house == owner));
        assert!(
            watcher_rows
                .iter()
                .all(|row| row.control == ControlScope::None)
        );
    }
}
