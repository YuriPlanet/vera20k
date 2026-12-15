//! Fair-vision ground-structure avoidance for VERA AI movement orders.
//!
//! Moving a ground unit onto a non-allied structure (including a
//! `MultiplayPassive` civilian building or neutral bunker) hits
//! `Can_Enter_Cell == 5` (`MOVE_DESTROYABLE`) and triggers
//! `Override_Mission(Attack)` until the structure is destroyed. Moving onto an
//! impassable own/allied building cell hits `Can_Enter_Cell == 7` and stalls.
//!
//! This module keeps ground `Move`, cell `AttackMove`, and land `SetRally`
//! destinations off known blocking structures while strictly obeying VERA AI's
//! fair-vision contract (`View::knows_static_cell`): passive structures under
//! shroud, Fog of War, or a hostile Gap Generator are never inspected, and
//! enemy-owned structures are never probed.

use super::Reach;
use super::super::model::{Profiles, distance_sq};
use super::super::view::{Memory, Own, View};
use crate::map::entities::EntityCategory;
use crate::rules::locomotor_type::MovementZone;
use crate::rules::object_type::FactoryType;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::TargetKind;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::pathfinding::zone_map::{ZONE_INVALID, ZoneGrid};
use crate::sim::world::Simulation;

/// Maximum Chebyshev ring radius searched when snapping a blocked move cell
/// onto the nearest clear reachable cell.
const SNAP_RADIUS: i32 = 8;

/// Maximum ray-back steps toward the unit's current cell if the ring search
/// finds no clear reachable cell (for example across a large neutral block or
/// an unreachable island cell).
const RAY_BACK_STEPS: i32 = 16;

/// Why a cell is blocked for a ground move by `owner`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GroundCellBlock {
    Clear,
    /// Known `MultiplayPassive` structure (civilian building, neutral bunker,
    /// tech building, bridge hut) that would trigger `Override(Attack)`.
    PassiveStructure,
    /// Impassable own or allied structure cell (`Can_Enter_Cell == 7`).
    FriendlyStructure,
}

impl GroundCellBlock {
    pub(crate) fn is_blocked(self) -> bool {
        self != Self::Clear
    }
}

/// Narrow, read-only obstacle view for one VERA AI think.
#[derive(Clone, Copy)]
pub(crate) struct StructureAvoidance<'a> {
    occupancy: &'a OccupancyGrid,
    entities: &'a EntityStore,
    interner: &'a StringInterner,
    houses: &'a Houses,
    alliances: &'a HouseAlliances,
    zone_grid: Option<&'a ZoneGrid>,
    playfield_bounds: Option<PlayfieldBounds>,
    map_size: (u16, u16),
    fog_of_war: bool,
    rules: &'a RuleSet,
    view: &'a View,
    memory: &'a Memory,
    profiles: &'a Profiles,
}

impl<'a> StructureAvoidance<'a> {
    pub(crate) fn new(
        sim: &'a Simulation,
        rules: &'a RuleSet,
        view: &'a View,
        memory: &'a Memory,
        profiles: &'a Profiles,
    ) -> Self {
        Self {
            occupancy: sim.occupancy(),
            entities: sim.entities(),
            interner: sim.interner(),
            houses: sim.houses(),
            alliances: sim.house_alliances(),
            zone_grid: sim.zone_grid(),
            playfield_bounds: sim.playfield_bounds(),
            map_size: (sim.session().map_width(), sim.session().map_height()),
            fog_of_war: sim.session().game_options().fog_of_war,
            rules,
            view,
            memory,
            profiles,
        }
    }

    /// Whether `unit_id` currently has an active weapon target (`TarCom`) on a
    /// live `MultiplayPassive` structure — either `TargetKind::Entity` (e.g.
    /// after an evacuated garrison reverted to Neutral) or `TargetKind::Cell`
    /// (from `Drive`/`Walk`/`Hover` `Override_Mission(Attack, cell)` on a
    /// `MOVE_DESTROYABLE` blocker). Reading a unit's own active target never
    /// leaks fog of war.
    pub(crate) fn unit_attacking_passive_structure(&self, unit_id: u64) -> bool {
        match self.entities.attack_target_of(unit_id) {
            Some(TargetKind::Entity(target_id)) => self.is_live_passive_structure(target_id),
            Some(TargetKind::Cell(rx, ry)) => self.occupancy.get(rx, ry).is_some_and(|cell_occ| {
                cell_occ
                    .iter_layer(MovementLayer::Ground)
                    .any(|occ| self.is_live_passive_structure(occ.entity_id))
            }),
            None => false,
        }
    }

    fn is_live_passive_structure(&self, entity_id: u64) -> bool {
        let Some((target, core)) = self.entities.get_with_core(entity_id) else {
            return false;
        };
        target.category() == EntityCategory::Structure
            && core.is_alive()
            && !self
                .interner
                .object_type(target.type_ref(), self.rules)
                .is_some_and(|bt| bt.invisible_in_game)
            && self
                .houses
                .get(&target.owner())
                .is_some_and(|house| house.multiplay_passive())
    }

    /// Classify whether `(x, y)` holds a known blocking ground structure for
    /// `self.view.owner`. Walks every occupant on the cell's `Ground` layer so
    /// an `InvisibleInGame=yes` lamp cannot shadow a real building behind it.
    pub(crate) fn classify_cell(&self, x: u16, y: u16, infantry: bool) -> GroundCellBlock {
        let Some(cell_occ) = self.occupancy.get(x, y) else {
            return GroundCellBlock::Clear;
        };
        let owner = self.view.owner;
        let mut friendly_block = false;
        for occ in cell_occ.iter_layer(MovementLayer::Ground) {
            let Some((building, core)) = self.entities.get_with_core(occ.entity_id) else {
                continue;
            };
            if building.category() != EntityCategory::Structure || !core.is_alive() {
                continue;
            }
            let obj = self.interner.object_type(building.type_ref(), self.rules);
            if obj.is_some_and(|bt| {
                bt.invisible_in_game
                    || (self.rules.ares() && bt.building_type_ext().is_passable)
                    || (self.rules.ares() && bt.building_type_ext().firestorm_wall)
                    || (!infantry && bt.is_limpet_mine)
            }) {
                continue;
            }
            let passive = self
                .houses
                .get(&building.owner())
                .is_some_and(|house| house.multiplay_passive());
            let allied = !passive
                && (building.owner() == owner
                    || self
                        .alliances
                        .is_allied(self.interner, owner, building.owner()));
            if !passive && !allied {
                // Enemy structures are never probed here so fog of war holds.
                continue;
            }
            if let Some(bt) = obj
                && !infantry
                && bt.bib
                && (!self.rules.ares() || allied)
                && !self
                    .occupancy
                    .get(x.wrapping_add(1), y)
                    .is_some_and(|next| {
                        next.iter_layer(MovementLayer::Ground)
                            .any(|e| e.entity_id == occ.entity_id)
                    })
            {
                // Stock `Bib=yes` exit row (allied-only under Ares,
                // `object_entry.rs:2301-2310`).
                continue;
            }
            if passive {
                if self
                    .view
                    .knows_static_cell((x, y), self.memory, self.fog_of_war)
                {
                    return GroundCellBlock::PassiveStructure;
                }
                continue;
            }
            if let Some(bt) = obj {
                if bt.gate {
                    continue;
                }
                if !infantry {
                    // Own/allied Service Depot & Tank Bunker pad rows
                    // (`object_entry.rs:2260-2275`). `number_impassable_rows`
                    // defaults to `-1` (all rows impassable), so require `>= 0`.
                    if (bt.unit_repair || bt.bunker)
                        && bt.number_impassable_rows >= 0
                        && (!bt.bunker || building.bunker.occupant().is_none())
                        && i32::from(x)
                            >= i32::from(building.position.rx())
                                .saturating_add(bt.number_impassable_rows)
                    {
                        continue;
                    }
                }
            }
            friendly_block = true;
        }
        if friendly_block {
            GroundCellBlock::FriendlyStructure
        } else {
            GroundCellBlock::Clear
        }
    }

    pub(crate) fn cell_blocks_ground_move(&self, cell: (u16, u16), infantry: bool) -> bool {
        self.classify_cell(cell.0, cell.1, infantry).is_blocked()
    }

    /// Quick check whether `cell` currently holds any live ground structure at
    /// all. When false (the vast majority of move destinations), no unit in a
    /// group needs per-unit obstacle snapping.
    #[inline]
    pub(crate) fn cell_has_ground_structure(&self, cell: (u16, u16)) -> bool {
        self.occupancy.get(cell.0, cell.1).is_some_and(|cell_occ| {
            cell_occ.iter_layer(MovementLayer::Ground).any(|occ| {
                self.entities
                    .get_with_core(occ.entity_id)
                    .is_some_and(|(e, core)| {
                        e.category() == EntityCategory::Structure && core.is_alive()
                    })
            })
        })
    }

    /// Whether every producer in `producer_ids` is a non-naval ground factory.
    pub(crate) fn all_land_producers(&self, producer_ids: &[u64]) -> bool {
        !producer_ids.is_empty()
            && producer_ids.iter().all(|&id| {
                self.entities.get(id).is_some_and(|entity| {
                    self.profiles.get(entity.type_ref()).is_some_and(|p| {
                        matches!(
                            p.factory,
                            Some(FactoryType::InfantryType | FactoryType::UnitType)
                        ) && !p.naval_factory
                    })
                })
            })
    }

    /// Snap a ground move/attack-move destination for `unit` off any known
    /// blocking passive or own/allied building cell.
    ///
    /// Returns `None` only when `cell` holds a known `MultiplayPassive`
    /// structure and no clear reachable cell could be found anywhere nearby or
    /// along the ray back to `unit.cell`, preventing an intentional march onto
    /// a neutral building or bunker.
    pub(crate) fn snap_cell_for_unit(&self, unit: &Own, cell: (u16, u16)) -> Option<(u16, u16)> {
        // Halting in place (`unit.cell == cell`, e.g. `fill_carriers` on a
        // factory bib or Service Depot) never walks into a building.
        if unit.cell == cell || unit.category == EntityCategory::Aircraft {
            return Some(cell);
        }
        let zone = self
            .profiles
            .get(unit.type_id)
            .map_or(MovementZone::Normal, |profile| profile.zone);
        if zone == MovementZone::Fly {
            return Some(cell);
        }
        let infantry = unit.category == EntityCategory::Infantry;
        let block = self.classify_cell(cell.0, cell.1, infantry);
        if !block.is_blocked() {
            return Some(cell);
        }
        let unit_reach = self.unit_reach(zone, unit.cell, unit.on_bridge);
        // Preserve land landings for amphibious transports: if the requested
        // cell sits on land (`MovementZone::Normal`), snapping must stay on
        // land rather than sliding back into deep water.
        let keep_on_land = matches!(
            zone,
            MovementZone::Amphibious
                | MovementZone::AmphibiousCrusher
                | MovementZone::AmphibiousDestroyer
        ) && self
            .zone_grid
            .and_then(|grid| grid.map_for(MovementZone::Normal))
            .is_some_and(|map| {
                map.zone_at(cell.0, cell.1, MovementLayer::Ground) != ZONE_INVALID
            });
        if let Some(snapped) = self.find_nearest_clear(
            zone,
            unit_reach,
            cell,
            Some(unit.cell),
            infantry,
            keep_on_land,
            SNAP_RADIUS,
        ) {
            return Some(snapped);
        }
        if let Some(snapped) =
            self.ray_back_clear(zone, unit_reach, cell, unit.cell, infantry, keep_on_land)
        {
            return Some(snapped);
        }
        if block == GroundCellBlock::PassiveStructure {
            None
        } else {
            Some(cell)
        }
    }

    /// Snap a land rally point off any known blocking building cell.
    /// Uses infantry passability (`infantry = true`) so shared land rallies
    /// avoid vehicle-only `Bib=yes` / `UnitRepair` / `Bunker` rows too.
    pub(crate) fn snap_rally_cell(
        &self,
        cell: (u16, u16),
        home_reach: Option<Reach>,
    ) -> (u16, u16) {
        if !self.cell_blocks_ground_move(cell, true) {
            return cell;
        }
        let zone = home_reach.map_or(MovementZone::Normal, Reach::zone);
        self.find_nearest_clear(zone, home_reach, cell, None, true, false, SNAP_RADIUS)
            .unwrap_or(cell)
    }

    fn unit_reach(&self, zone: MovementZone, cell: (u16, u16), on_bridge: bool) -> Option<Reach> {
        let map = self.zone_grid?.map_for(zone)?;
        let layers = if on_bridge {
            [MovementLayer::Bridge, MovementLayer::Ground]
        } else {
            [MovementLayer::Ground, MovementLayer::Ground]
        };
        layers.into_iter().find_map(|layer| {
            let component = map.zone_at(cell.0, cell.1, layer);
            (component != ZONE_INVALID).then_some(Reach::new(zone, component))
        })
    }

    fn candidate_passable(
        &self,
        zone: MovementZone,
        reach: Option<Reach>,
        x: i32,
        y: i32,
        infantry: bool,
        keep_on_land: bool,
    ) -> Option<(u16, u16)> {
        if x < 0 || y < 0 || x > i32::from(u16::MAX) || y > i32::from(u16::MAX) {
            return None;
        }
        let (width, height) = (i32::from(self.map_size.0), i32::from(self.map_size.1));
        if width > 0 && height > 0 && (x >= width || y >= height) {
            return None;
        }
        if self
            .playfield_bounds
            .is_some_and(|b| !b.contains_geometry_packed(x, y))
        {
            return None;
        }
        let cell = (x as u16, y as u16);
        if let Some(grid) = self.zone_grid {
            if let Some(map) = grid.map_for(zone) {
                let on_ground = map.zone_at(cell.0, cell.1, MovementLayer::Ground);
                let on_bridge = map.zone_at(cell.0, cell.1, MovementLayer::Bridge);
                let ok = match reach {
                    Some(reach) => on_ground == reach.component() || on_bridge == reach.component(),
                    None => on_ground != ZONE_INVALID || on_bridge != ZONE_INVALID,
                };
                if !ok {
                    return None;
                }
            }
            if keep_on_land
                && grid
                    .map_for(MovementZone::Normal)
                    .is_some_and(|normal| {
                        normal.zone_at(cell.0, cell.1, MovementLayer::Ground) == ZONE_INVALID
                    })
            {
                return None;
            }
        }
        (!self.cell_blocks_ground_move(cell, infantry)).then_some(cell)
    }

    /// Find the minimum-Euclidean-distance clear reachable cell within
    /// `radius` Chebyshev rings of `around` (cardinal neighbors always beat
    /// diagonal corners).
    #[allow(clippy::too_many_arguments)]
    fn find_nearest_clear(
        &self,
        zone: MovementZone,
        reach: Option<Reach>,
        around: (u16, u16),
        prefer_toward: Option<(u16, u16)>,
        infantry: bool,
        keep_on_land: bool,
        radius: i32,
    ) -> Option<(u16, u16)> {
        let mut best: Option<((i32, i32, u16, u16), (u16, u16))> = None;
        for r in 1..=radius {
            if best.is_some_and(|((best_d2, ..), _)| r * r > best_d2) {
                break;
            }
            for dy in -r..=r {
                for dx in -r..=r {
                    if dx.abs() != r && dy.abs() != r {
                        continue;
                    }
                    let Some(cell) = self.candidate_passable(
                        zone,
                        reach,
                        i32::from(around.0) + dx,
                        i32::from(around.1) + dy,
                        infantry,
                        keep_on_land,
                    ) else {
                        continue;
                    };
                    let d2 = dx * dx + dy * dy;
                    let tie_d2 = prefer_toward.map_or(0, |from| distance_sq(cell, from));
                    let key = (d2, tie_d2, cell.1, cell.0);
                    if best.is_none_or(|(best_key, _)| key < best_key) {
                        best = Some((key, cell));
                    }
                }
            }
        }
        best.map(|(_, cell)| cell)
    }

    /// Step back along the line from `around` toward `from` to find a clear
    /// reachable staging cell when the ring search around `around` is exhausted.
    fn ray_back_clear(
        &self,
        zone: MovementZone,
        reach: Option<Reach>,
        around: (u16, u16),
        from: (u16, u16),
        infantry: bool,
        keep_on_land: bool,
    ) -> Option<(u16, u16)> {
        let dx = i32::from(from.0) - i32::from(around.0);
        let dy = i32::from(from.1) - i32::from(around.1);
        let steps = dx.abs().max(dy.abs());
        if steps <= 0 {
            return None;
        }
        let max_step = steps.min(RAY_BACK_STEPS);
        for s in 1..=max_step {
            let x = i32::from(around.0) + dx * s / steps;
            let y = i32::from(around.1) + dy * s / steps;
            if let Some(cell) =
                self.candidate_passable(zone, reach, x, y, infantry, keep_on_land)
            {
                return Some(cell);
            }
        }
        None
    }
}
