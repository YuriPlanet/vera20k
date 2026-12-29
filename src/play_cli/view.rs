//! Bounded native presentation query for the optional spatial server.
//! This is a read-only projection, not a saved world or an authority transfer.
use serde::{Deserialize, Serialize};

use crate::map::entities::EntityCategory;
use crate::sim::movement::ground_pose::position_world_coord;
use super::observe::{BuildOption, Factory, House, NativeDeployTraceResult};
use super::session::Session;

pub const VIEW_SCHEMA: &str = "vera20k.spatial.view.v1";
const MAX_CELLS: u32 = 4096;
const MAX_ACTORS: usize = 4096;
const MAX_ROSTER: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ViewRect {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

impl ViewRect {
    pub fn valid(self, width: u16, height: u16) -> bool {
        self.rejection(width, height).is_none()
    }

    /// Distinguish an oversized rectangle from one that lies outside the map.
    /// The old shared message sent a 64x64 request on the wrong map hunting for
    /// a cell-budget bug even though 64*64 is exactly the allowed maximum.
    pub(super) fn rejection(self, width: u16, height: u16) -> Option<String> {
        if self.width == 0 || self.height == 0 {
            return Some("invalid view rectangle (zero width or height)".into());
        }
        let cells = u32::from(self.width) * u32::from(self.height);
        if cells > MAX_CELLS {
            return Some(format!(
                "invalid view rectangle ({cells} cells exceeds maximum {MAX_CELLS} cells)"
            ));
        }
        if self.x.checked_add(self.width).is_none_or(|end| end > width)
            || self.y.checked_add(self.height).is_none_or(|end| end > height)
        {
            return Some(format!(
                "invalid view rectangle (x={}, y={}, {}x{} outside native map {width}x{height})",
                self.x, self.y, self.width, self.height
            ));
        }
        None
    }

    fn contains(self, x: u16, y: u16) -> bool {
        x.checked_sub(self.x).is_some_and(|dx| dx < self.width)
            && y.checked_sub(self.y).is_some_and(|dy| dy < self.height)
    }
}

#[derive(Debug, Serialize)]
pub struct ViewActor {
    // Decimal text is lossless across Rust, JS, and the future GUI transport.
    pub id: String,
    pub owner_key: String,
    pub owner: String,
    pub owned: bool,
    pub type_name: String,
    pub category: EntityCategory,
    pub x: u16,
    pub y: u16,
    pub world: [i32; 3],
    pub level: u8,
    pub facing: u16,
    pub health: i32,
}

#[derive(Debug, Serialize)]
pub struct ViewCell {
    pub x: u16,
    pub y: u16,
    pub revealed: bool,
    pub visible: bool,
    pub level: Option<u8>,
    pub land_type: Option<u8>,
    // None when not visible; distinguish unknown from a visible empty cell.
    pub overlay: Option<ViewOverlay>,
}

#[derive(Debug, Serialize)]
pub struct ViewOverlay {
    pub kind: Option<u16>,
    pub data: u8,
}

/// Native House registration order and controller facts for a match roster.
/// This is public match metadata, never a viewer's hidden unit state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ViewRosterEntry {
    pub seat_index: u32,
    pub house_key: String,
    pub house_name: String,
    pub controller: &'static str,
    pub observer: bool,
}

/// Capability of the single native viewer this session projects for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ViewSeat {
    pub house_key: String,
    pub house_name: String,
    pub observer: bool,
    pub can_issue_orders: bool,
}

#[derive(Debug, Serialize)]
pub struct FrameView {
    pub schema: &'static str,
    pub tick: u64,
    pub binary_frame: u32,
    pub map_source_sha256: Option<String>,
    pub rules_hash: String,
    pub map_width: u16,
    pub map_height: u16,
    pub rect: ViewRect,
    pub house: House,
    pub factories: Vec<Factory>,
    pub build_options: Vec<BuildOption>,
    pub roster: Vec<ViewRosterEntry>,
    pub seat: ViewSeat,
    pub actors: Vec<ViewActor>,
    pub cells: Vec<ViewCell>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub trace_results: Vec<NativeDeployTraceResult>,
}

impl Session {
    pub(super) fn frame_view(&self, rect: ViewRect) -> Result<FrameView, String> {
        let sim = self.sim();
        let terrain = sim.resolved_terrain().ok_or("view requires resolved terrain")?;
        let (map_width, map_height) = (terrain.width(), terrain.height());
        if let Some(reason) = rect.rejection(map_width, map_height) {
            return Err(reason);
        }
        let viewer = self.viewer_house();
        let names = sim.interner();
        let binary_frame = sim.session().binary_frame();
        let session = sim.session();
        let viewer_observer = session.is_observer_house(viewer);
        let roster = sim.houses().order().iter().enumerate().take(MAX_ROSTER)
            .filter_map(|(index, &house)| {
                let state = sim.houses().get(&house)?;
                let observer = session.is_observer_house(house);
                let controller = if observer {
                    "observer"
                } else if state.is_human() {
                    "human"
                } else if state.bot_seat() {
                    "bot"
                } else {
                    "ai"
                };
                Some(ViewRosterEntry {
                    seat_index: u32::try_from(index).ok()?,
                    house_key: names.resolve(house).to_owned(),
                    house_name: sim.house_display_name(house).to_owned(),
                    controller,
                    observer,
                })
            })
            .collect::<Vec<_>>();
        if sim.houses().len() > MAX_ROSTER {
            return Err("view roster exceeds bounded projection".into());
        }
        let seat = ViewSeat {
            house_key: names.resolve(viewer).to_owned(),
            house_name: sim.house_display_name(viewer).to_owned(),
            observer: viewer_observer,
            can_issue_orders: !session.input_locked()
                && !viewer_observer
                && sim.houses().contains_key(&viewer),
        };
        let mut actors = Vec::new();
        // First version scans native actors once per requested view. Replace
        // with spatial candidates after the regional store is available.
        for (id, entity, hot) in sim.entities().iter_with_hot() {
            let (x, y) = (entity.position.rx(), entity.position.ry());
            let owned = entity.owner() == viewer;
            if !rect.contains(x, y) || !hot.is_alive() || hot.status().in_limbo()
                || (!owned && !sim.fog().is_cell_visible(viewer, x, y))
            {
                continue;
            }
            if actors.len() == MAX_ACTORS {
                return Err("view actor budget exceeded; use a smaller rectangle".into());
            }
            let pos = position_world_coord(&entity.position);
            actors.push(ViewActor {
                id: id.to_string(),
                owner_key: names.resolve(entity.owner()).to_owned(),
                owner: sim.house_display_name(entity.owner()).to_owned(),
                owned,
                type_name: names.resolve(entity.type_ref()).to_owned(),
                category: entity.category(),
                x, y,
                world: [pos.x, pos.y, pos.z],
                level: entity.position.z(),
                facing: sim.entities().body_facing_current(id, binary_frame).unwrap_or_default(),
                health: hot.health().current(),
            });
        }
        let mut cells = Vec::with_capacity(usize::from(rect.width) * usize::from(rect.height));
        for y in rect.y..rect.y + rect.height {
            for x in rect.x..rect.x + rect.width {
                let Some(cell) = terrain.cell(x, y) else { continue; };
                let revealed = sim.fog().is_cell_revealed(viewer, x, y);
                let visible = sim.fog().is_cell_visible(viewer, x, y);
                let overlay = sim.overlay_grid().filter(|grid| visible && x < grid.width() && y < grid.height()).map(|grid| {
                    let row = grid.cell(x, y);
                    ViewOverlay { kind: row.overlay_id, data: row.overlay_data }
                });
                cells.push(ViewCell {
                    x, y, revealed, visible,
                    level: revealed.then_some(cell.level),
                    land_type: revealed.then_some(cell.land_type),
                    overlay,
                });
            }
        }
        Ok(FrameView {
            schema: VIEW_SCHEMA,
            tick: sim.session().tick(),
            binary_frame,
            map_source_sha256: self.map_source_sha256().map(str::to_owned),
            rules_hash: self.view_rules_hash(),
            map_width, map_height, rect,
            house: self.observe_house(),
            factories: self.observe_factories(),
            build_options: self.observe_build_options(),
            roster,
            seat,
            actors, cells,
            trace_results: self.trace_results(),
        })
    }
}

#[cfg(all(test, tests_play_cli))]
mod tests {
    use super::*;
    use crate::map::entities::EntityCategory;
    use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
    use crate::sim::combat::Health;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::house_state::HouseState;
    use crate::sim::runtime::SimRuntime;
    use crate::sim::vision::FogState;
    use crate::sim::vision_fixtures::FogStateFixtures;
    use crate::sim::world::Simulation;
    use super::super::command::Request;
    use super::super::observe::Event;

    fn fog_simulation(
        alpha_revealed: &[(u16, u16)],
    ) -> (Simulation, crate::sim::intern::InternedId, crate::sim::intern::InternedId,
         crate::sim::intern::InternedId) {
        let mut sim = Simulation::new();
        let alpha = sim.intern("Alpha");
        let bravo = sim.intern("Bravo");
        let observer = sim.intern("Observer");
        sim.register_house(HouseState::new(alpha, 0, None, true, 0, 10));
        sim.register_house(HouseState::new(bravo, 0, None, false, 0, 10));
        sim.register_house(HouseState::new(observer, 0, None, false, 0, 10));
        let cells = (0..4u16)
            .flat_map(|y| (0..4u16).map(move |x| ResolvedTerrainCell::clear_for_test(x, y)))
            .collect();
        sim.install_resolved_terrain_for_new_map(ResolvedTerrainGrid::from_cells(4, 4, cells));
        *sim.fog_mut_for_test() = FogState::new(4, 4);
        sim.fog_mut_for_test().reveal_cells_for_owner(alpha, alpha_revealed.iter().copied());
        let enemy_type = sim.intern("ENEMY");
        let (enemy, hot) = GameEntity::new_at_frame_zero_for_test(
            9_007_199_254_740_993, 1, 1, 0, 0, bravo, Health::new(100), enemy_type,
            EntityCategory::Unit, 0, 1, false,
        );
        let enemy_id = sim.entities_mut_for_test().insert_pair((enemy, hot));
        {
            let entities = sim.entities_mut_for_test();
            let status = entities.status_mut_for_test(enemy_id).unwrap();
            status.lifecycle_mut_for_test().set_object_alive_for_test(true);
            status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
        }
        sim.session_mut_for_test().install_observer_houses_for_test(vec![observer]);
        (sim, alpha, bravo, observer)
    }

    fn fog_session(alpha_revealed: &[(u16, u16)], viewer: bool) -> Session {
        let (mut sim, alpha, bravo, _observer) = fog_simulation(alpha_revealed);
        sim.session_mut_for_test().set_current_house_for_test(Some(if viewer { alpha } else { bravo }));
        Session::from_runtime(SimRuntime::from_simulation(sim), if viewer { alpha } else { bravo }, None)
    }

    #[test]
    fn native_view_roster_and_seat_are_exact_and_viewer_scoped() {
        let mut alpha_session = fog_session(&[(1, 1), (2, 1)], true);
        let Event::View { view } = alpha_session.handle(Request::View {
            rect: ViewRect { x: 0, y: 0, width: 4, height: 4 },
        }) else { panic!("native view failed"); };
        assert_eq!(view.roster.len(), 3);
        assert_eq!(view.roster[0].seat_index, 0);
        assert_eq!(view.roster[0].house_key, "Alpha");
        assert_eq!(view.roster[0].controller, "human");
        assert_eq!(view.roster[1].controller, "ai");
        assert_eq!(view.roster[2].controller, "observer");
        assert!(view.roster[2].observer);
        assert_eq!(view.seat.house_key, "Alpha");
        assert_eq!(view.seat.house_name, "Alpha");
        assert!(!view.seat.observer);
        assert!(view.seat.can_issue_orders);
        assert_eq!(view.cells.len(), 16);
        let cell = |x, y| view.cells.iter().find(|c| c.x == x && c.y == y).unwrap();
        assert!(cell(1, 1).revealed && cell(1, 1).level.is_some());
        assert!(!cell(0, 0).revealed && cell(0, 0).level.is_none());
    }

    #[test]
    fn native_view_fog_is_per_viewer_and_does_not_leak_revealed_cells() {
        let mut alpha = fog_session(&[(1, 1), (2, 1)], true);
        let mut bravo = fog_session(&[(1, 1), (2, 1)], false);
        let rect = ViewRect { x: 0, y: 0, width: 4, height: 4 };
        let Event::View { view: alpha_view } = alpha.handle(Request::View { rect }) else { panic!("alpha view failed"); };
        let Event::View { view: bravo_view } = bravo.handle(Request::View { rect }) else { panic!("bravo view failed"); };
        let alpha_cell = |x, y| alpha_view.cells.iter().find(|c| c.x == x && c.y == y).unwrap();
        let bravo_cell = |x, y| bravo_view.cells.iter().find(|c| c.x == x && c.y == y).unwrap();
        assert!(alpha_cell(1, 1).revealed && bravo_cell(1, 1).revealed == false);
        assert!(bravo_cell(1, 1).level.is_none() && bravo_cell(1, 1).land_type.is_none());
        assert!(bravo_view.cells.iter().all(|c| !c.revealed && c.level.is_none() && c.overlay.is_none()));
        assert_eq!(bravo_view.seat.house_key, "Bravo");
        assert!(bravo_view.seat.can_issue_orders);
        assert_eq!(alpha_view.house.name, "Alpha");
        assert_eq!(bravo_view.house.name, "Bravo");
        assert!(alpha_view.actors.is_empty(), "hidden enemy actor must not leak to Alpha");
        assert_eq!(bravo_view.actors.len(), 1, "owner always sees its own actor");
        assert_eq!(bravo_view.actors[0].id, "9007199254740993");
        assert!(bravo_view.actors[0].owned);
        assert_eq!(bravo_view.actors[0].owner_key, "Bravo");
    }

    #[test]
    fn native_view_observer_seat_cannot_issue_orders() {
        let (mut sim, _alpha, _bravo, observer) = fog_simulation(&[(1, 1)]);
        sim.session_mut_for_test().set_current_house_for_test(Some(observer));
        let mut session = Session::from_runtime(SimRuntime::from_simulation(sim), observer, None);
        let Event::View { view } = session.handle(Request::View {
            rect: ViewRect { x: 0, y: 0, width: 4, height: 4 },
        }) else { panic!("observer view failed"); };
        assert_eq!(view.seat.house_key, "Observer");
        assert!(view.seat.observer);
        assert!(!view.seat.can_issue_orders);
    }
}
