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
            actors, cells,
            trace_results: self.trace_results(),
        })
    }
}
