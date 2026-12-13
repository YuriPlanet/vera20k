//! `AircraftClass::Mission_Retreat @ 0x00415A50`, the Retreat handler
//! (vt+0x230, jump table `0x005B34E8` entry 4). A missile takes it when it
//! loses its target (`aircraft::idle_entry`) and keeps it: Queue_Mission
//! refuses another mission over Retreat (`0x0041BA90`).
//!
//! - Without a NavCom (`+0x5A4`): a cell on the house's edge, its `Edge=`
//!   (`HouseClass+0x1E0`) when 0..3, else its waypoint edge (`0x0050DA80`),
//!   from `MapClass::PickCellOnEdge @ 0x004AA440` (the empty cell
//!   `0x00889E68` as both references, criterion 4) and, unless that is the
//!   empty cell itself (both words zero), the destination
//!   (`MapClass::operator[] @ 0x005657A0`, vt+0x480(cell, 1)).
//! - With the NavCom the cell the aircraft is over (GetCell, vt+0x1BC,
//!   `0x005F6960`): no destination (vt+0x480(NULL, 1)).
//!
//! Every visit returns 3 frames.
//!
//! Evidence: tools/spatial_oracle/aircraft_idle_retreat.py runs the original
//! over each `Edge=` and waypoint edge, picked cells equal to and differing
//! from the empty cell, and each NavCom kind; `retreat_mission_tests`
//! replays every row through [`retreat_visit`]. PickCellOnEdge's search and
//! draws are aircraft_states.py's (Mission_Attack's state 10 calls it the
//! same way).
//!

use crate::rules::object_type::AircraftEdgeMode;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::CellRef;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::NavTargetRef;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::rng::SimRng;
use crate::sim::world::CallFollowUp;
use crate::sim::world::CallFollowUps;
use crate::sim::world::WorldMap;
use crate::sim::world::aircraft_house_waypoint_edge;
use crate::sim::world::edge_cell::{Edge, find_aircraft_edge_cell};
use crate::util::lepton::lepton_to_cell_packed;

#[cfg(all(test, tests_sim_a_b))]
#[path = "retreat_mission_tests.rs"]
mod tests;

/// Every visit's return (`0x00415AD5`, `0x00415AFF`).
const RETREAT_FRAMES: i32 = 3;

/// The NavCom against the cell the aircraft is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RetreatNavCom {
    None,
    OwnCell,
    Elsewhere,
}

/// What a visit does beyond its own reads.
trait RetreatHost {
    /// PickCellOnEdge's cell on `edge`, with Phobos' mode and reference.
    fn edge_cell(
        &mut self,
        edge: Edge,
        mode: AircraftEdgeMode,
        reference: Option<(i16, i16)>,
    ) -> Option<(u16, u16)>;
    /// vt+0x480 `Assign_Destination(cell, 1)`, NULL for `None`.
    fn assign_destination(&mut self, cell: Option<(u16, u16)>);
}

/// One visit, given the NavCom, the house's `Edge=` (`+0x1E0`), its
/// waypoint edge (`+0x577C`), and Phobos' effective retreat mode and
/// reference.
fn retreat_visit(
    nav_com: RetreatNavCom,
    house_edge: i32,
    waypoint_edge: u8,
    edge_mode: AircraftEdgeMode,
    reference: Option<(i16, i16)>,
    host: &mut impl RetreatHost,
) -> i32 {
    match nav_com {
        RetreatNavCom::None => {
            let edge = Edge::authored_or_waypoint(house_edge, waypoint_edge);
            if let Some(cell) = host
                .edge_cell(edge, edge_mode, reference)
                .filter(|&cell| cell != (0, 0))
            {
                host.assign_destination(Some(cell));
            }
        }
        RetreatNavCom::OwnCell => host.assign_destination(None),
        RetreatNavCom::Elsewhere => {}
    }
    RETREAT_FRAMES
}

/// One visit of aircraft `id`: `AircraftClass::Mission_Retreat`
/// (`0x00415A50`), which reads the NavCom (`+0x5A4`) first. Its
/// Assign_Destination is its last act
/// ([`CallFollowUp::AircraftDestination`]), which the caller applies right
/// after the visit.
pub(super) fn retreat(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    rng: &mut SimRng,
    houses: &Houses,
    rules: &RuleSet,
    interner: &StringInterner,
    map: &WorldMap,
    id: u64,
) -> i32 {
    let entity = entities.get(id).expect("aircraft dispatch");
    // `GetCell` and `PickEdgeCellForPlane` both read this coordinate.
    let here = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
    let nav_com = match entity.navigation.nav_com() {
        None => RetreatNavCom::None,
        Some(nav_com) => {
            // GetCell: Map[coord] of the Location, whose miss is the dummy
            // cell no NavCom is.
            let own = crate::sim::cell_rect::get_cellclass_fallback_leptons(
                map.resolved_terrain.as_ref(),
                here.x,
                here.y,
            );
            match (nav_com, own) {
                (NavTargetRef::Cell { rx, ry }, CellRef::Real(cell))
                    if (cell.rx, cell.ry) == (rx, ry) =>
                {
                    RetreatNavCom::OwnCell
                }
                _ => RetreatNavCom::Elsewhere,
            }
        }
    };
    let waypoint_edge = aircraft_house_waypoint_edge(entities, houses, id);
    let house_edge = houses
        .get(&entity.owner())
        .map_or(-1, |house| house.authored_edge());
    let edge_mode = rules.aircraft_edge_mode(interner.resolve(entity.type_ref()), true);
    // `PickEdgeCellForPlane` receives the aircraft's current map cell.
    let reference = Some((
        lepton_to_cell_packed(here.x) as i16,
        lepton_to_cell_packed(here.y) as i16,
    ));
    retreat_visit(
        nav_com,
        house_edge,
        waypoint_edge,
        edge_mode,
        reference,
        &mut WorldRetreat {
            playfield_bounds,
            call_follow_ups,
            rng,
            map,
            id,
        },
    )
}

struct WorldRetreat<'a> {
    playfield_bounds: Option<PlayfieldBounds>,
    call_follow_ups: &'a mut CallFollowUps,
    rng: &'a mut SimRng,
    map: &'a WorldMap,
    id: u64,
}

impl RetreatHost for WorldRetreat<'_> {
    fn edge_cell(
        &mut self,
        edge: Edge,
        mode: AircraftEdgeMode,
        reference: Option<(i16, i16)>,
    ) -> Option<(u16, u16)> {
        find_aircraft_edge_cell(
            self.playfield_bounds,
            self.map.resolved_terrain.as_ref(),
            edge,
            mode,
            reference,
            self.rng,
        )
    }

    fn assign_destination(&mut self, cell: Option<(u16, u16)>) {
        self.call_follow_ups
            .push(CallFollowUp::AircraftDestination {
                id: self.id,
                target: cell.map(|(rx, ry)| NavTargetRef::cell(rx, ry)),
            });
    }
}
