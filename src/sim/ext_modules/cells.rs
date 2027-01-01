//! Cell properties (appendix 7.6), the global rules reference (7.8) and
//! `find` over cells (scope 2), read through their owners.
//!
//! | Property | Owner |
//! | --- | --- |
//! | `Passable.<SpeedType>` | the land row's cost for that SpeedType (`ResolvedTerrainGrid::land_speed_costs`, the 89EA40 table CheckCellPassability reads): passable when not zero. Terrain only; objects and overlays standing there are not asked |
//! | `Revealed` | the viewpoint house's revealed map (`FogState::is_cell_revealed`) |
//! | `Waypoint` | the lowest waypoint the map sets on the cell (`ScenarioSession::waypoint_at`, an index of the Scenario waypoint table), -1 for none |
//! | `Cell` | the cell's own reference; read through a waypoint reference, the waypoint's cell |
//! | `Placeable` | `production::is_within_build_area` (Display4A8EB0's proximity) and `build_site::can_place_building_at` (BuildingTypeClass::CanPlaceAt `0x00464AC0`) for the viewpoint house and the query's TechnoType at this cell as the foundation's top left; 0 for a type that is not a building. Only in `find` with a type, else `Unsupported`. A StandardPlayer bot gets `KnownPlaceable`'s answer instead |
//! | `KnownPlaceable` | the same question for a StandardPlayer bot, over ground its house has in sight (`placeable_gate`): a footprint that is not wholly in sight is HIDDEN; missing terrain, path-grid, overlay or playfield data is `Unsupported`; the ground must be walkable and in the playfield, near its own or a visible allied building, and clear. Anything standing there blocks, seen or not |
//! | `Difficulty` | the trigger difficulty (`Simulation::trigger_difficulty`), the index the `TriggerDef.difficulty` mask uses |
//! | `MissionTimer`, `MissionTimerRunning` | the scenario countdown (TAction 23..27): frames left, also while stopped, and whether it runs |
//! | `AmbientLight` | the scenario lighting's current ambient level |
//! | `IonStormActive` | `lightning_storm::raging` (LightningStorm::IsActive `0x0053A100`) |
//! | `Zone.<MovementZone>` | `ZoneGrid::get_zone_id_native` (MapClass::GetZoneID `0x0056D230`, bridge check off): the connected area the pathfinder's zone precheck compares; `Unsupported` before the zones are built |
//! | `Obstructed` | a building in the cell's ground list (`OccupancyGrid::first_building_on_layer`, Look_up_building_in_cell `0x0047C520`), or an overlay RecalcZoneType (`0x00483C80`) makes Wall or Impassable (`overlay_reduced_zone_type`: walls, rocks, wheel speed 0) |
//! | `BridgeDeck` | 1 for a high bridge's standing deck: the structural bit `0x100` of the cell's bridge flags (`CellClass+0x140`, `BridgeCellFacts::has_structural_bridge`), which the bridge stamp sets and a collapse clears; 2 for a standing low bridge: an ordinary bridge overlay short of its collapsed caps (`bridge_state::ordinary::standing`, the band ApplyDamageToCell `0x005871C8` and the radar `0x0047C060` read); 0 otherwise |
//! | `AutomationAllowed` | the room switch "Allow automation" (`ExtModules::automation_allowed`, from `PersonalRules::automation_allowed`), 0 by default |
//!
//! Residuals:
//! - `CellTag` reads 0 for a cell without a tag; a tagged cell answers
//!   `Unsupported` until tags have references.
//! - Global `GameMode` (a string) answers `Unsupported`: string IDs are not
//!   kept yet.
//! - A cell `find` with an owner answers `Unsupported`; its type serves only
//!   `Placeable` / `KnownPlaceable`.
//! - `Zone.<MovementZone>` reads the cell's own (ground) zone: a bridge deck
//!   cell answers the zone below it, not the deck's.
//! - `Obstructed` leaves out trees and other terrain objects, units and
//!   impassable land (`Passable.<SpeedType>` reads the land).

use vera20k_wasm_ext::{
    Area, ClauseSubject, FindPage, Invalid, NAME_OVERLAY, NAME_SUPER_WEAPON, NAME_TECHNO_TYPE, Query,
    Status, property_name,
};

use super::client_reads::HIDDEN;
use super::{Reader, Ref, View, cell_ref, decode_ref, techno_type, type_ref};
use crate::map::resolved_terrain::{ResolvedTerrainCell, overlay_reduced_zone_type, zone_class};
use crate::rules::locomotor_type::{MovementZone, SpeedType};
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::overlay_types::OverlayId;
use crate::sim::bridge_state::ordinary;
use crate::sim::game_entity::GameEntityRuntime;
use crate::sim::intern::InternedId;
use crate::sim::bridge_state::ramp_repair::Family;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::trigger_runtime::trigger_difficulty;

/// The MovementZone a `Zone.<MovementZone>` property names.
fn zone_movement_zone(name: &str) -> Option<MovementZone> {
    Some(match name.strip_prefix("Zone.")? {
        "Normal" => MovementZone::Normal,
        "Crusher" => MovementZone::Crusher,
        "Destroyer" => MovementZone::Destroyer,
        "AmphibiousDestroyer" => MovementZone::AmphibiousDestroyer,
        "AmphibiousCrusher" => MovementZone::AmphibiousCrusher,
        "Amphibious" => MovementZone::Amphibious,
        "Subterrannean" => MovementZone::Subterranean,
        "Infantry" => MovementZone::Infantry,
        "InfantryDestroyer" => MovementZone::InfantryDestroyer,
        "Fly" => MovementZone::Fly,
        "Water" => MovementZone::Water,
        "WaterBeach" => MovementZone::WaterBeach,
        "CrusherAll" => MovementZone::CrusherAll,
        _ => return None,
    })
}

/// `BridgeDeck` of a cell with `overlay`: 1 for a high bridge's standing
/// deck, 2 for a standing low bridge, 0 for none (module docs). A high
/// bridge's deck takes precedence.
pub(super) fn bridge_deck(cell: &ResolvedTerrainCell, overlay: Option<OverlayId>) -> i64 {
    if cell.bridge_facts.has_structural_bridge() {
        return 1;
    }
    let standing = overlay.is_some_and(|id| {
        [Family::Low, Family::High]
            .into_iter()
            .any(|family| ordinary::standing(i32::from(id), family))
    });
    if standing { 2 } else { 0 }
}

/// The SpeedType a `Passable.<SpeedType>` property names.
fn passable_speed_type(name: &str) -> Option<SpeedType> {
    Some(match name.strip_prefix("Passable.")? {
        "Foot" => SpeedType::Foot,
        "Track" => SpeedType::Track,
        "Wheel" => SpeedType::Wheel,
        "Hover" => SpeedType::Hover,
        "Winged" => SpeedType::Winged,
        "Float" => SpeedType::Float,
        "Amphibious" => SpeedType::Amphibious,
        "FloatBeach" => SpeedType::FloatBeach,
        _ => return None,
    })
}

impl Reader<'_> {
    /// A cell's property (appendix 7.6), viewpoint properties for `view`.
    /// A cell outside the map is `NotFound`.
    pub(super) fn cell_property(&self, x: u16, y: u16, name: &str, view: View) -> (i64, Status) {
        let Some(terrain) = self.resolved_terrain else {
            return (0, Status::Unsupported);
        };
        let Some(cell) = terrain.cell(x, y) else {
            return (0, Status::NotFound);
        };
        let overlay = || self.overlay_grid.map(|grid| grid.cell(x, y));
        let value = match name {
            "LandType" => i64::from(cell.land_type),
            "Height" => i64::from(cell.level),
            "Overlay" => match overlay().and_then(|o| o.overlay_id) {
                Some(id) => type_ref(NAME_OVERLAY, u32::from(id)),
                None => 0,
            },
            // CellClass::Get_Tiberium_Value @ 0x00485020.
            "Ore" => {
                let Some(cell) = overlay() else {
                    return (0, Status::Unsupported);
                };
                crate::map::tiberium_cell::tiberium_value(
                    cell.overlay_id,
                    cell.overlay_data,
                    self.rules.overlay_registry(),
                    &self.rules.tiberium_types,
                )
                .map_or(0, i64::from)
            }
            // One lookup in the session's index of the waypoint table.
            "Waypoint" => self
                .session
                .waypoint_at((x as i16, y as i16))
                .map_or(-1, i64::from),
            // The cell's own reference: for a waypoint reference, its cell.
            "Cell" => cell_ref(x, y),
            "CellTag" => {
                let identity = terrain.native_cell_identity((x as i16, y as i16));
                if self.triggers.cell_tag(identity).is_some() {
                    return (0, Status::Unsupported);
                }
                0
            }
            "Revealed" => match self.viewpoint(view) {
                Ok(house) => {
                    i64::from(self.fog.shows_objects_to(house, x, y, false, Some(terrain)))
                }
                Err(status) => return (0, status),
            },
            "Placeable" => return self.placeable(x, y, view),
            "KnownPlaceable" => return self.placeable_gate(x, y, view, true),
            "BridgeDeck" => bridge_deck(cell, overlay().and_then(|o| o.overlay_id)),
            "Obstructed" => {
                let building = self
                    .occupancy
                    .first_building_on_layer(x, y, MovementLayer::Ground)
                    .is_some();
                let blocking_overlay = overlay()
                    .and_then(|cell| cell.overlay_id)
                    .and_then(|id| self.rules.overlay_registry().flags(id))
                    .and_then(|flags| overlay_reduced_zone_type(Some(flags)))
                    .is_some_and(|zone| matches!(zone, zone_class::WALL | zone_class::IMPASSABLE));
                i64::from(building || blocking_overlay)
            }
            _ if name.starts_with("Zone.") => {
                let (Some(movement_zone), Some(zones)) = (zone_movement_zone(name), self.zone_grid)
                else {
                    return (0, Status::Unsupported);
                };
                match zones.get_zone_id_native(terrain, (x, y), movement_zone, false) {
                    Some(zone) => i64::from(zone),
                    None => return (0, Status::Unsupported),
                }
            }
            _ => match passable_speed_type(name) {
                Some(speed) => i64::from(
                    terrain
                        .land_speed_costs(i32::from(cell.land_type))
                        .cost_for_speed_type(speed)
                        .is_some_and(|cost| !cost.is_zero()),
                ),
                None => return (0, Status::Unsupported),
            },
        };
        (value, Status::Ok)
    }

    /// `Placeable`: whether the viewpoint house may place the query's type
    /// with its foundation's top left at (`x`, `y`) (module docs).
    fn placeable(&self, x: u16, y: u16, view: View) -> (i64, Status) {
        let Some(id) = view.placing else {
            return (0, Status::Unsupported);
        };
        let house = match self.viewpoint(view) {
            Ok(house) => house,
            Err(status) => return (0, status),
        };
        let Some(object) = i32::try_from(id)
            .ok()
            .and_then(|id| techno_type(self.rules, id))
        else {
            return (0, Status::NotFound);
        };
        if object.category != ObjectCategory::Building {
            return (0, Status::Ok);
        }
        let Some(owner) = self.interner.try_resolve(house) else {
            return (0, Status::Gone);
        };
        let placeable = crate::sim::production::is_within_build_area(
            self.occupancy,
            self.entities,
            self.interner,
            self.session,
            self.debug_tools,
            self.alliances,
            self.houses,
            self.rules,
            owner,
            object,
            x,
            y,
        ) && crate::sim::build_site::can_place_building_at(
            self.playfield_bounds,
            self.object_placement_scope_depth,
            self.occupancy,
            self.raw_occupation,
            self.entities,
            self.interner,
            self.terrain_objects,
            self.session,
            self.debug_tools,
            self.houses,
            self.resolved_terrain,
            self.overlay_grid,
            self.rules,
            self.overlay_registry,
            object,
            (x as i16, y as i16),
            Some(house),
            None,
            None,
        );
        (i64::from(placeable), Status::Ok)
    }

    /// Whether `house` knows the building at a build-area cell: its own, or
    /// one it sees undisguised. An unknown ally lends no build area.
    fn placement_occupant_known(
        &self,
        entity: &crate::sim::game_entity::GameEntity,
        status: crate::sim::entity_store::HotStatus,
        house: InternedId,
    ) -> bool {
        if entity.owner() == house {
            return true;
        }
        if !crate::sim::world::object_seen_by(
            self.interner,
            self.session,
            self.houses,
            self.fog.simulation_sight(house),
            self.alliances,
            self.resolved_terrain,
            self.rules,
            entity,
            self.entities.cloak(entity.stable_id()),
            status,
        ) {
            return false;
        }
        // A disguise hides whose object this is.
        !entity.is_disguised_to(
            house,
            Some(self.fog),
            Some(self.alliances),
            self.interner,
        )
    }

    /// Safe build-area proximity: only own providers or currently visible
    /// non-disguised allied providers are consulted (the provider predicate
    /// still applies its own BuildOffAlly/BaseNormal rules). Hidden providers
    /// are skipped, which can only deny conservatively, never claim placement.
    fn placement_build_area_admits(
        &self,
        x: u16,
        y: u16,
        ty: &ObjectType,
        house: InternedId,
        owner: InternedId,
    ) -> bool {
        use crate::sim::movement::locomotor::MovementLayer;
        if crate::sim::cheats::placement_build_anywhere(
            self.session, self.debug_tools, self.houses, owner,
        ) {
            return true;
        }
        let adjacent = ty.adjacent;
        if adjacent < 0 {
            return false;
        }
        let (width, height) = ty.foundation.dimensions();
        let placed = (x, y, width, height);
        let has_mobile = self.rules.has_mobile_base_normal();
        for slot in self.entities.live_slots() {
            let category = slot.category();
            if !category.is_structure() && !has_mobile {
                continue;
            }
            let status = slot.status();
            if status.is_dying() || status.in_limbo() {
                continue;
            }
            let Some(entity) = slot.entity() else {
                continue;
            };
            if entity.owner() != owner && !self.placement_occupant_known(entity, status, house) {
                continue;
            }
            let Some(existing) = crate::sim::world::entity_object_type(
                self.interner,
                entity,
                self.rules,
            ) else {
                continue;
            };
            if !crate::sim::production::entity_provides_build_area_for_owner(
                entity,
                status,
                existing,
                self.interner,
                self.session,
                self.alliances,
                self.rules,
                owner,
            ) {
                continue;
            }
            if !category.is_structure() {
                let cell = (entity.position.rx(), entity.position.ry());
                if crate::sim::production::cell_in_build_area_ring(placed, cell, adjacent) {
                    return true;
                }
                continue;
            }
            for cell in crate::sim::occupancy::entity_occupancy_cells(entity) {
                if crate::sim::production::cell_in_build_area_ring(placed, cell, adjacent)
                    && self.occupancy.first_building_on_layer(
                        cell.0,
                        cell.1,
                        MovementLayer::Ground,
                    ) == Some(entity.stable_id())
                {
                    return true;
                }
            }
        }
        false
    }

    /// `KnownPlaceable`, and `Placeable` for a StandardPlayer bot: whether
    /// the viewpoint house may place the query type with its foundation
    /// top-left at (`x`, `y`), over ground it has in sight. A footprint that
    /// is not wholly in sight is HIDDEN before anything on it is read;
    /// missing terrain, path-grid, overlay or playfield data is Unsupported.
    ///
    /// On ground in sight anything standing there blocks, as for a player
    /// placing the building. A unit the house cannot see or that wears a
    /// disguise must answer like any other: a different answer would tell the
    /// bot that such a unit is there.
    pub(super) fn placeable_gate(
        &self,
        x: u16,
        y: u16,
        view: View,
        require_build_area: bool,
    ) -> (i64, Status) {
        let Some(id) = view.placing else {
            return (0, Status::Unsupported);
        };
        let house = match self.viewpoint(view) {
            Ok(house) => house,
            Err(status) => return (0, status),
        };
        let Some(object) = i32::try_from(id)
            .ok()
            .and_then(|id| techno_type(self.rules, id))
        else {
            return (0, Status::NotFound);
        };
        if object.category != ObjectCategory::Building {
            return (0, Status::Ok);
        }
        let Some(terrain) = self.resolved_terrain else {
            return (0, Status::Unsupported);
        };
        let mut cells = Vec::new();
        for (dx, dy) in object.foundation.cell_offsets() {
            let cx = i32::from(x) + i32::from(dx);
            let cy = i32::from(y) + i32::from(dy);
            let (Ok(cx), Ok(cy)) = (u16::try_from(cx), u16::try_from(cy)) else {
                return (0, Status::NotFound);
            };
            if terrain.cell(cx, cy).is_none() {
                return (0, Status::NotFound);
            }
            let fog = self.fog;
            if fog.width() == 0 || fog.height() == 0 {
                return (0, Status::Unsupported);
            }
            if cx >= fog.width() || cy >= fog.height() {
                // The map cell exists (checked above) but this viewer has no
                // current fog-buffer entry for it: treat as unseen, never as an
                // off-map safe cell.
                return HIDDEN;
            }
            // Never `is_cell_visible` here: it adds the longer sight this
            // machine draws for its own player, so the answer would differ
            // between the machines of a network game.
            let current_only =
                crate::sim::world::effective_fog_of_war(self.session, self.houses, Some(house));
            if !fog
                .simulation_sight(house)
                .shows_objects_at(cx, cy, current_only, Some(terrain))
            {
                return HIDDEN;
            }
            cells.push((cx, cy));
        }
        let Some(path_grid) = self.path_grid else {
            return (0, Status::Unsupported);
        };
        if self.overlay_grid.is_none() {
            return (0, Status::Unsupported);
        }
        let Some(bounds) = self.playfield_bounds else {
            return (0, Status::Unsupported);
        };
        for &(cx, cy) in &cells {
            let inside = crate::sim::cell_rect::cell_is_in_playfield_height_aware(
                (i32::from(cx), i32::from(cy)),
                Some(bounds),
                Some(terrain),
            );
            if !inside || !path_grid.is_walkable(cx, cy) {
                return (0, Status::Ok);
            }
        }
        if require_build_area && !self.placement_build_area_admits(x, y, object, house, house) {
            return (0, Status::Ok);
        }
        if object.place_anywhere {
            return (1, Status::Ok);
        }
        if (x, y) == (0, 0) {
            return (0, Status::Ok);
        }
        let clear = crate::sim::build_site::preview_known_building_footprint(
            self.playfield_bounds, self.object_placement_scope_depth,
            self.occupancy, self.raw_occupation, self.entities, self.interner,
            self.terrain_objects, self.session, self.debug_tools, self.houses,
            terrain, self.overlay_grid, self.rules, self.overlay_registry,
            object, house, &cells,
        );
        (i64::from(clear), Status::Ok)
    }

    /// Safe `ClearForDeploy`: native deploy origin from the queried unit cell and
    /// building foundation (foundation wider/taller than 2 shifts NW one cell),
    /// then the same clear-to-build gate over ground in sight, without
    /// build-area. Cells out of sight HIDDEN, missing authority Unsupported,
    /// off-map deploy origin 0. Conservative preview only; full native MCV
    /// deploy admission remains HOOK.
    pub(super) fn clear_for_deploy_gate(&self, x: u16, y: u16, view: View) -> (i64, Status) {
        let Some(id) = view.placing else {
            return (0, Status::Unsupported);
        };
        let Some(object) = i32::try_from(id)
            .ok()
            .and_then(|id| techno_type(self.rules, id))
        else {
            return (0, Status::NotFound);
        };
        if object.category != ObjectCategory::Building {
            return (0, Status::Ok);
        }
        let (width, height) = object.foundation.dimensions();
        let (ox, oy) = if width > 2 || height > 2 {
            (x.wrapping_sub(1), y.wrapping_sub(1))
        } else {
            (x, y)
        };
        match self.placeable_gate(ox, oy, view, false) {
            (_, Status::NotFound) => (0, Status::Ok),
            other => other,
        }
    }

    /// A global rules reference property (appendix 7.8).
    pub(super) fn global_property(&self, name: &str) -> (i64, Status) {
        let session = self.session;
        let value = match name {
            "Frame" => i64::from(session.binary_frame()),
            "PlayerCount" => i64::from(crate::sim::crates::human_player_count(self.houses)),
            "GameSpeed" => i64::from(session.game_options().game_speed),
            "Difficulty" => i64::from(trigger_difficulty(self.session, self.triggers)),
            "MissionTimer" => i64::from(session.campaign_countdown_frames()),
            "MissionTimerRunning" => i64::from(session.scenario_timer_view().is_some()),
            "AmbientLight" => i64::from(session.lighting().current_ambient()),
            "IonStormActive" => i64::from(crate::sim::superweapon::lightning_storm::raging(
                self.lightning_storm,
            )),
            // The room switch "Allow automation" (RFC 0001 6i, 10).
            "AutomationAllowed" => i64::from(self.ext_modules.automation_allowed()),
            _ => return (0, Status::Unsupported),
        };
        (value, Status::Ok)
    }

    /// `find` over cells, in cell index order (y, then x). A query with an
    /// owner answers `Unsupported`; its type, a TechnoType, is the one
    /// `Placeable` places.
    pub(super) fn find_cells(
        &self,
        query: &Query,
        cap: usize,
    ) -> Result<(FindPage, Status), Invalid> {
        if query.owner != 0 {
            return Ok((FindPage::default(), Status::Unsupported));
        }
        let mut super_weapon_query = false;
        match decode_ref(query.type_ref)? {
            None => {}
            Some(Ref::Type {
                kind: NAME_TECHNO_TYPE,
                id,
            }) if i32::try_from(id).is_ok_and(|id| techno_type(self.rules, id).is_some()) => {}
            Some(Ref::Type {
                kind: NAME_SUPER_WEAPON,
                ..
            }) => super_weapon_query = true,
            Some(_) => {
                return Err(Invalid(format!(
                    "{:#x} is not a TechnoType or SuperWeapon type for a Cells query",
                    query.type_ref
                )));
            }
        }
        if super_weapon_query {
            // A SuperWeapon TypeRef on a Cells query is a typed parameter for the
            // append-only SuperTargetAdmits property only; it never reinterprets
            // existing cell property semantics.
            for clause in &query.clauses {
                if !matches!(
                    clause.subject,
                    ClauseSubject::Property(prop)
                        if property_name(prop) == Some("SuperTargetAdmits")
                ) {
                    return Err(Invalid(
                        "SuperWeapon Cells query only supports SuperTargetAdmits property clauses"
                            .to_owned(),
                    ));
                }
            }
        }
        let Some(terrain) = self.resolved_terrain else {
            return Ok((FindPage::default(), Status::Unsupported));
        };
        let (width, height) = (i64::from(terrain.width()), i64::from(terrain.height()));
        // The cells to scan: the map, or the area's bounding box.
        let (centre, x0, y0, x1, y1) = match query.area {
            Area::Map => (None, 0, 0, width, height),
            Area::Circle { cell, radius } => {
                let Some((cx, cy)) = self.area_cell(cell)? else {
                    return Ok((FindPage::default(), Status::NotFound));
                };
                let cells = i64::from(radius) / 256 + 1;
                (
                    Some((cx, cy)),
                    cx - cells,
                    cy - cells,
                    cx + cells + 1,
                    cy + cells + 1,
                )
            }
            Area::Rect {
                cell,
                width: w,
                height: h,
            } => {
                let Some((cx, cy)) = self.area_cell(cell)? else {
                    return Ok((FindPage::default(), Status::NotFound));
                };
                (None, cx, cy, cx + i64::from(w), cy + i64::from(h))
            }
        };
        let (x0, y0, x1, y1) = (x0.max(0), y0.max(0), x1.min(width), y1.min(height));
        let mut page = FindPage::default();
        // A later page starts at its key instead of walking up to it.
        let (after_y, after_x) = (query.after >> 16, query.after & 0xFFFF);
        'rows: for y in y0.max(after_y)..y1 {
            let x0 = if y == after_y { x0.max(after_x) } else { x0 };
            for x in x0..x1 {
                let key = (y << 16) | x;
                if page.found.len() == cap {
                    break 'rows;
                }
                let (Ok(rx), Ok(ry)) = (u16::try_from(x), u16::try_from(y)) else {
                    continue;
                };
                // Off the map, or (for a client) a cell it cannot see.
                if terrain.cell(rx, ry).is_none()
                    || self.gate.is_some_and(|gate| !gate.lists(cell_ref(rx, ry)))
                {
                    if !page.skip(key) {
                        break 'rows;
                    }
                    continue;
                }
                if !page.examine(key, query) {
                    break 'rows;
                }
                if let (Some((cx, cy)), Area::Circle { radius, .. }) = (centre, query.area) {
                    let (dx, dy) = ((x - cx) * 256, (y - cy) * 256);
                    if dx * dx + dy * dy > i64::from(radius) * i64::from(radius) {
                        continue;
                    }
                }
                let reference = cell_ref(rx, ry);
                match self.passes(reference, query)? {
                    Some(true) => page.found.push((key, reference)),
                    Some(false) => {}
                    None => return Ok((FindPage::default(), Status::Unsupported)),
                }
            }
        }
        Ok((page, Status::Ok))
    }
}

impl Reader<'_> {
    /// A `find` area's cell (appendix "References"): a cell reference, or
    /// a waypoint reference's cell, `None` for a waypoint the map does not
    /// set (the search answers `NotFound`). Anything else is invalid.
    pub(super) fn area_cell(&self, cell: i64) -> Result<Option<(i64, i64)>, Invalid> {
        Ok(match decode_ref(cell)? {
            Some(Ref::Cell { x, y }) => Some((i64::from(x), i64::from(y))),
            Some(Ref::Waypoint(number)) => self
                .waypoint_cell(number)
                .map(|(x, y)| (i64::from(x), i64::from(y))),
            _ => return Err(Invalid(format!("{cell:#x} is not a cell reference"))),
        })
    }
}
