//! VERA house control on the in-game Diplomacy page (`docs/en/house-control.md`).
//! Under each House's name a line says who plays it (a player, the AI at its
//! level, nobody); a click steps it to the next one through a house-control
//! record (`sim::house_control`). Below the last House two lines add an AI
//! House to the running match, as an enemy of all or as the player's ally.

use crate::app::match_runtime::sim_host::{SimHost, SimWrite};
use crate::app::strings::Strings;
use crate::sim::house_control::HouseControl;
use crate::sim::house_state::HouseDifficulty;
use crate::sim::world::Simulation;
use crate::ui::shell::diplomacy::{
    DIPLOMACY_ROWS, DiplomacyControl, DiplomacyLayout, DiplomacyView, house_for_row,
};
use crate::ui::shell::geom::RectPx;

/// What a line does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cell {
    /// The House at this House-array index and who controls it now.
    Control { house: usize, control: HouseControl },
    /// A new AI House: an ally of the player's, or an enemy of all.
    Add { ally: bool },
}

/// The last change asked for of a House: its index, its control when
/// asked, the control asked for. The menu pauses a match, which runs the
/// change only on resume; until then the line shows the request, and clicks
/// step on from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Request {
    house: usize,
    before: Option<HouseControl>,
    wanted: HouseControl,
}

/// The [`Request`]s of the open match, one per House at most.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct HouseControlRequests {
    requests: Vec<Request>,
}

impl HouseControlRequests {
    /// The control House `house` shows: a change asked for and not run yet
    /// counts as done.
    fn shown(&self, sim: &Simulation, house: usize) -> Option<HouseControl> {
        let id = *sim.houses().order().get(house)?;
        let control = sim.house_control(id);
        self.requests
            .iter()
            .find(|request| request.house == house && request.before == control)
            .map_or(control, |request| Some(request.wanted))
    }

    fn record(&mut self, request: Request) {
        self.requests.retain(|old| old.house != request.house);
        self.requests.push(request);
    }

    /// A new match asks for nothing yet.
    pub(crate) fn clear(&mut self) {
        self.requests.clear();
    }
}

/// The controls in the order a click steps through them.
const CYCLE: [HouseControl; 5] = [
    HouseControl::Players,
    HouseControl::StockAi(HouseDifficulty::Easy),
    HouseControl::StockAi(HouseDifficulty::Normal),
    HouseControl::StockAi(HouseDifficulty::Hard),
    HouseControl::Nobody,
];

/// The lines on the page shown, with their rects (shell pixels): one under
/// each playing House's name, then the two add lines on the first free row.
pub(crate) fn cells(
    sim: &Simulation,
    requests: &HouseControlRequests,
    layout: &DiplomacyLayout,
    view: &DiplomacyView,
) -> Vec<(Cell, RectPx)> {
    // A match whose launch admitted control grants owns its roster.
    if sim.session().has_custom_control_grants() {
        return Vec::new();
    }
    let Some(player_index) = sim
        .session()
        .current_house()
        .and_then(|id| sim.houses().index_of(id))
    else {
        return Vec::new();
    };
    let below = |rect: RectPx| RectPx::new(rect.x, rect.y + rect.h, rect.w + rect.w / 2, rect.h);
    let mut out = Vec::new();
    for slot in 0..DIPLOMACY_ROWS {
        if view.rows[slot].is_none() {
            continue;
        }
        let house = house_for_row(view.first_row + slot, player_index);
        let Some(&id) = sim.houses().order().get(house) else {
            continue;
        };
        if sim.session().is_observer_house(id)
            || sim
                .houses()
                .get(&id)
                .is_none_or(|h| h.multiplay_passive() || h.is_defeated())
        {
            continue;
        }
        let Some(control) = requests.shown(sim, house) else {
            continue;
        };
        let name = layout.control_rect(DiplomacyControl::Name(slot));
        out.push((Cell::Control { house, control }, below(name)));
    }
    if let Some(slot) = view
        .rows
        .iter()
        .rposition(Option::is_some)
        .map(|last| last + 1)
        .filter(|&slot| slot < DIPLOMACY_ROWS)
    {
        let name = layout.control_rect(DiplomacyControl::Name(slot));
        out.push((Cell::Add { ally: false }, name));
        out.push((Cell::Add { ally: true }, below(name)));
    }
    out
}

/// The text a line shows.
pub(crate) fn text(strings: &Strings, cell: &Cell) -> String {
    match cell {
        Cell::Control { control, .. } => {
            let who = match control {
                HouseControl::Players => strings.label("VERA:HouseControlPlayer", "Player"),
                HouseControl::Nobody => strings.label("VERA:HouseControlNobody", "Nobody"),
                HouseControl::StockAi(HouseDifficulty::Easy) => {
                    strings.label("GUI:AIEasy", "Easy AI")
                }
                HouseControl::StockAi(HouseDifficulty::Normal) => {
                    strings.label("GUI:AINormal", "Medium AI")
                }
                HouseControl::StockAi(HouseDifficulty::Hard) => {
                    strings.label("GUI:AIHard", "Brutal AI")
                }
            };
            format!("  {who}")
        }
        Cell::Add { ally: false } => {
            strings.label("VERA:AddAiHouseEnemy", "+ Add AI House (enemy)")
        }
        Cell::Add { ally: true } => strings.label("VERA:AddAiHouseAlly", "+ Add AI House (ally)"),
    }
}

/// A left press at (`x`, `y`) (shell pixels) on the page; `true` when it
/// was on one of the lines, whose record then goes out as the player's.
pub(crate) fn press(
    sim_runtime: &mut SimHost,
    requests: &mut HouseControlRequests,
    layout: &DiplomacyLayout,
    view: &DiplomacyView,
    (x, y): (i32, i32),
) -> bool {
    let Some(sim) = sim_runtime.runtime().map(|runtime| &runtime.simulation) else {
        return false;
    };
    let Some((cell, _)) = cells(sim, requests, layout, view)
        .into_iter()
        .find(|(_, rect)| rect.contains(x, y))
    else {
        return false;
    };
    let Some(owner) = sim.session().current_house() else {
        return true;
    };
    let record = match cell {
        Cell::Control { house, control } => {
            let Ok(index) = u8::try_from(house) else {
                return true;
            };
            let at = CYCLE.iter().position(|c| *c == control).unwrap_or(0);
            let next = CYCLE[(at + 1) % CYCLE.len()];
            let before = sim
                .houses()
                .order()
                .get(house)
                .and_then(|&id| sim.house_control(id));
            requests.record(Request {
                house,
                before,
                wanted: next,
            });
            // Players: this player takes the House.
            let sender = if next == HouseControl::Players {
                sim.local_house_control_sender()
            } else {
                -1
            };
            sim.encode_house_control_record(owner, index, next, sender)
        }
        Cell::Add { ally } => {
            let ally = if ally {
                sim.houses()
                    .index_of(owner)
                    .and_then(|i| i8::try_from(i).ok())
                    .unwrap_or(-1)
            } else {
                -1
            };
            // A playable stock country of the active edition, picked here;
            // the record carries it to every peer.
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.subsec_nanos());
            let mut pick = crate::sim::rng::SimRng::new(u64::from(nanos));
            sim.encode_add_house_record(
                owner,
                crate::skirmish_launch::LaunchCountry::draw_stock(&mut pick).raw_index(),
                ally,
                HouseControl::StockAi(HouseDifficulty::Normal),
                -1,
            )
        }
    };
    let Some(record) = record else {
        return true;
    };
    log::info!("House control: {cell:?}");
    if let Some(runtime) = sim_runtime.write_sim(SimWrite::Command) {
        let tick = runtime.simulation.session().tick();
        let _ = runtime.simulation.issue_local_command(
            crate::sim::command::CommandEnvelope::synchronized(record, tick),
        );
    }
    true
}
