//! VERA improvement (docs/en/vera-ai.md, "Harvesters from its war factory"):
//! a computer house that takes the no-ore fixes ([`takes_no_ore_fixes`]: VERA
//! AI, and under Fix Original Gameplay Bugs, Original AI too) whose no-ore
//! latch (`House+0x242`, RA2 `+0x189`, [`HouseState::harvester_no_ore`]) is
//! set looks for ore again every [`RESCAN_FRAMES`] frames and clears the
//! latch once ore lies in reach.
//!
//! The original game has no clearing writer: once one harvester misses, the
//! house chooses no harvester again (`AI_Choose_Unit`'s harvester branch) and
//! `Mission_Guard`'s AI arm no longer sends its idle harvesters back to
//! Harvest, even after ore grows back, a wall falls or a new refinery stands
//! by fresh ore. The rescan runs in the house's own update, before its
//! production choices, on a frame that only the simulation's frame number and
//! the house's array position pick, so it needs no saved state and every
//! machine of a match runs it alike.
//!
//! What counts as in reach follows `FootClass::Scan_For_Tiberium @ 0x004DD0A0`
//! and `FootClass::Is_Cell_Harvestable @ 0x004DCE80`
//! ([`ore_scan`](super::ore_scan)): a Tiberium-land cell
//! within the harvester's long scan (`Harvester.LongScan`, else
//! `TiberiumLongScan=`, in RA2 Mode `TiberiumFarScan=`), inside the
//! playfield, that `MapClass::Can_Reach_Zone @ 0x0056D100` joins for the
//! harvester's MovementZone. The scan centres on each of the house's
//! refineries, for the harvester the house would build, so a house left
//! without harvesters recovers too, and on each of its harvesters. Of the
//! class's Can_Enter_Cell test it keeps only what lasts: a cell under a
//! building or a terrain object does not count, while units standing on one
//! do. A Wasm module deciding `HarvestCell` is not asked. It only reads the
//! world: its cell queries stamp a Dummy of their own
//! ([`NativeCellQuery::isolated`]), never the shared one.
//!
//! When a parked harvester resumes and its own scan still misses, it
//! can use a field near a compatible refinery. Its own zone must reach
//! the field too. An existing destination or a module decision wins.
//!
//! [`HouseState::harvester_no_ore`]: crate::sim::house_state::HouseState::harvester_no_ore

use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::object_type::ObjectType;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::rule_policy::RulePolicy;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_state::HouseState;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::zone_map::{ZoneGrid, ZoneQueryCell};
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::{Simulation, WorldMap};

use super::ore_scan::{
    HarvesterKey, cell_is_structural_bridge, cell_is_tiberium_land, harvester_value, scan_cells,
};

/// Frames between two rescans of one house: ore that comes in reach is
/// found within 450 frames, a short wait next to a match, while a house whose
/// harvesters keep missing (each miss parks one for 105 frames,
/// `Mission_Harvest`'s no-ore return) has its latch cleared at most once per
/// four or so of those misses. One rescan reads each cell within the long
/// scan of each refinery and harvester once, and stops at the first ore in
/// reach.
pub(crate) const RESCAN_FRAMES: u32 = 450;

/// Whether `house` is a computer that takes VERA's no-ore fixes: one on VERA
/// AI, or on Original AI where Fix Original Gameplay Bugs is on
/// ([`RuleSet::fixes_original_ai_no_ore_latch`], docs/en/original-bug-fixes.md).
/// Human houses keep the original game's latch, and so, without the switch,
/// do Original AI, campaign and map-defined houses; with it, those take the
/// fixes too.
pub(crate) fn takes_no_ore_fixes(house: &HouseState, rules: &RuleSet, policy: RulePolicy) -> bool {
    if house.ai_profile() == crate::rules::vera_ai::AiProfile::Original {
        // Campaign maps can give a house to the player through PlayerControl.
        rules.fixes_original_ai_no_ore_latch() && !house.is_controlled_by_human(policy)
    } else {
        // Preserve the existing VERA AI eligibility with either switch setting.
        !house.is_human()
    }
}

/// Whether the house at position `index` of the house array rescans in
/// `frame`: a living computer that takes the no-ore fixes
/// ([`takes_no_ore_fixes`]) whose latch is set, once every [`RESCAN_FRAMES`]
/// frames. The array position staggers the houses, so two houses never
/// rescan in the same frame while there are fewer than [`RESCAN_FRAMES`] of
/// them.
pub(crate) fn rescan_due(
    house: &HouseState,
    index: usize,
    frame: u32,
    rules: &RuleSet,
    policy: RulePolicy,
) -> bool {
    house.harvester_no_ore()
        && !house.is_defeated()
        && takes_no_ore_fixes(house, rules, policy)
        && frame.wrapping_add(index as u32) % RESCAN_FRAMES == 0
}

/// One place the scan centres on: a cell, the layer the harvester stands on
/// there, and the harvester type whose MovementZone and long scan apply.
struct Centre<'r> {
    cell: (u16, u16),
    on_bridge: bool,
    harvester: &'r ObjectType,
}

/// The world the scan reads.
pub(super) struct OreReach<'a> {
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    entities: &'a EntityStore,
    interner: &'a StringInterner,
    zone_grid: Option<&'a ZoneGrid>,
    terrain: Option<&'a ResolvedTerrainGrid>,
    overlays: Option<&'a OverlayGrid>,
    overlay_registry: Option<&'a OverlayTypeRegistry>,
    occupancy: &'a OccupancyGrid,
    terrain_objects: &'a TerrainObjectStore,
    rules: &'a RuleSet,
}

impl OreReach<'_> {
    /// The house looks around its refineries and harvesters. An idle miner
    /// retrying a miss looks only around refineries where it can unload.
    fn find_ore(
        &self,
        owner: InternedId,
        house: &HouseState,
        retry: Option<Centre<'_>>,
    ) -> Option<(u16, u16)> {
        let (Some(terrain), Some(zones), Some(bounds), Some(size_height)) = (
            self.terrain,
            self.zone_grid,
            self.playfield_bounds,
            self.playfield_size_height,
        ) else {
            return None;
        };
        let cells = NativeCellQuery::isolated(terrain);
        let house_harvester = retry.as_ref().map(|c| c.harvester).or_else(|| {
            crate::sim::ai_buildable::first_owner_compatible_harvester(
                self.rules,
                self.rules
                    .country_owner_mask(self.interner.resolve(house.house_type_id())),
            )
        });
        let live = |core: crate::sim::entity_store::HotCore| {
            let status = core.status();
            !status.in_limbo() && !status.is_dying() && core.is_alive()
        };
        let retrying = retry.is_some();
        let mut refineries = house_harvester.into_iter().flat_map(|harvester| {
            house
                .base_projection()
                .buildings()
                .iter()
                .filter_map(|&id| self.entities.get_with_core(id))
                .filter(move |&(building, core)| {
                    live(core)
                        && self
                            .interner
                            .object_type(building.type_ref(), self.rules)
                            .is_some_and(|kind| {
                                kind.refinery
                                    && (!retrying
                                        || kind.dock_unload
                                            && harvester
                                                .dock
                                                .iter()
                                                .any(|dock| dock.eq_ignore_ascii_case(&kind.id)))
                            })
                })
                .map(move |(building, _)| {
                    // The cell of `BuildingClass::GetCoords @ 0x00447AC0`, the
                    // foundation centre the dock scanner's zone gate reaches for.
                    let [x, y] = crate::sim::movement::ground_pose::object_center_xy(building);
                    Centre {
                        cell: (
                            crate::util::lepton::lepton_to_cell_packed(x) as u16,
                            crate::util::lepton::lepton_to_cell_packed(y) as u16,
                        ),
                        on_bridge: false,
                        harvester,
                    }
                })
        });
        let ore = refineries.find_map(|centre| {
            self.ore_near(&cells, zones, bounds, size_height, &centre, retry.as_ref())
        });
        if ore.is_some() || retrying {
            return ore;
        }
        let mut harvesters = self
            .entities
            .iter_with_core()
            .filter_map(|(_, unit, core)| {
                if unit.owner() != owner || !unit.category().is_unit() || !live(core) {
                    return None;
                }
                let kind = self
                    .interner
                    .object_type(unit.type_ref(), self.rules)
                    .filter(|kind| kind.harvester)?;
                Some(Centre {
                    cell: (unit.position.rx(), unit.position.ry()),
                    on_bridge: core.status().on_bridge(),
                    harvester: kind,
                })
            });
        harvesters
            .find_map(|centre| self.ore_near(&cells, zones, bounds, size_height, &centre, None))
    }

    /// Whether a building or a terrain object (a tree, say) stands on `cell`:
    /// a harvester never enters it, so its ore does not count. The part of
    /// the class's Can_Enter_Cell test that lasts; units passing by do not.
    fn blocked(&self, cell: (u16, u16)) -> bool {
        self.terrain_objects.id_at(cell).is_some()
            || self
                .occupancy
                .first_building_on_layer(cell.0, cell.1, MovementLayer::Ground)
                .is_some()
    }

    /// The first playable ore cell in the long scan reachable by the
    /// harvester from this centre and, on retry, from its parked position.
    fn ore_near(
        &self,
        cells: &NativeCellQuery<'_>,
        zones: &ZoneGrid,
        bounds: PlayfieldBounds,
        size_height: i32,
        centre: &Centre<'_>,
        retry: Option<&Centre<'_>>,
    ) -> Option<(u16, u16)> {
        let terrain = cells.terrain();
        let range = scan_cells(harvester_value(
            Some(centre.harvester),
            HarvesterKey::LongScan,
            self.rules.tiberium_long_scan(),
        ));
        // Rings `1..range` and the centre: every cell within `range - 1`.
        let reach = range.saturating_sub(1).max(0);
        let (cx, cy) = (i32::from(centre.cell.0), i32::from(centre.cell.1));
        let (width, height) = (i32::from(terrain.width()), i32::from(terrain.height()));
        let source = ZoneQueryCell::Copied((cx as i16, cy as i16));
        for y in (cy - reach).max(0)..=(cy + reach).min(height - 1) {
            for x in (cx - reach).max(0)..=(cx + reach).min(width - 1) {
                let cell = (x as u16, y as u16);
                if cell_is_structural_bridge(Some(terrain), cell)
                    || !cell_is_tiberium_land(
                        Some(terrain),
                        self.overlays,
                        self.overlay_registry,
                        cell,
                    )
                    || self.blocked(cell)
                    || !crate::sim::cell_rect::cell_is_in_playfield_height_aware_in_query(
                        (x, y),
                        Some(bounds),
                        Some(terrain),
                        Some(cells),
                    )
                {
                    continue;
                }
                let reached = zones.can_reach_native(
                    cells,
                    source,
                    ZoneQueryCell::Copied((x as i16, y as i16)),
                    centre.harvester.movement_zone,
                    centre.on_bridge,
                    false,
                    false,
                    bounds,
                    (bounds.base, size_height),
                );
                if reached != Some(true) {
                    continue;
                }
                if let Some(miner) = retry {
                    // Never overrule the ordinary scan inside its own rings.
                    let (mx, my) = miner.cell;
                    if (x - i32::from(mx)).abs().max((y - i32::from(my)).abs()) <= reach
                        || zones.can_reach_native(
                            cells,
                            ZoneQueryCell::Copied((mx as i16, my as i16)),
                            ZoneQueryCell::Copied((x as i16, y as i16)),
                            miner.harvester.movement_zone,
                            miner.on_bridge,
                            false,
                            false,
                            bounds,
                            (bounds.base, size_height),
                        ) != Some(true)
                    {
                        continue;
                    }
                }
                return Some(cell);
            }
        }
        None
    }
}

impl<'a> OreReach<'a> {
    pub(super) fn new(
        playfield_bounds: Option<PlayfieldBounds>,
        playfield_size_height: Option<i32>,
        entities: &'a EntityStore,
        interner: &'a StringInterner,
        occupancy: &'a OccupancyGrid,
        terrain_objects: &'a TerrainObjectStore,
        map: &'a WorldMap,
        rules: &'a RuleSet,
        overlay_registry: Option<&'a OverlayTypeRegistry>,
    ) -> Self {
        Self {
            playfield_bounds,
            playfield_size_height,
            entities,
            interner,
            zone_grid: map.zone_grid.as_ref(),
            terrain: map.resolved_terrain.as_ref(),
            overlays: map.overlay_grid.as_ref(),
            overlay_registry,
            occupancy,
            terrain_objects,
            rules,
        }
    }

    /// A local search just missed without a destination. Only a miner
    /// parked by an earlier miss can use the house's wider search.
    /// Guard already admitted this retry. Another miner's miss can set
    /// the house latch again while this miner is looking.
    pub(super) fn refinery_ore_after_miss(
        &self,
        houses: &crate::sim::houses::Houses,
        policy: RulePolicy,
        teams: &dyn crate::sim::teams::TeamRoster,
        modules: &crate::sim::ext_modules::ExtModules,
        id: u64,
    ) -> Option<(u16, u16)> {
        let (unit, status) = self.entities.get_with_status(id)?;
        let owner = unit.owner();
        let house = houses.get(&owner)?;
        if !self.entities.useless(id)
            || unit.archive_target().is_some()
            || !unit.seldom.radio_contacts.is_empty()
            || teams.team_of(id).is_some()
            || house.is_defeated()
            || house.is_controlled_by_human(policy)
            || !takes_no_ore_fixes(house, self.rules, policy)
            || crate::sim::ext_modules::module_claims(
                houses,
                modules,
                owner,
                vera20k_wasm_ext_abi::DOMAIN_PRODUCTION,
            )
        {
            return None;
        }
        let harvester = self.interner.object_type(unit.type_ref(), self.rules)?;
        if !harvester.harvester || harvester.weeder {
            return None;
        }
        let miner = Centre {
            cell: (unit.position.rx(), unit.position.ry()),
            on_bridge: status.on_bridge(),
            harvester,
        };
        self.find_ore(owner, house, Some(miner))
    }
}

/// Let every parked miner run Guard on the same pass. Otherwise the first
/// miner to wake can miss across water and set the house flag again before
/// the others even check it. Guard still owns the decision to queue Harvest.
fn wake_parked_miners(
    entities: &mut EntityStore,
    miners: &super::MinerStore,
    teams: &dyn crate::sim::teams::TeamRoster,
    triggers: &crate::sim::trigger_runtime::ModuleTriggers,
    interner: &StringInterner,
    rules: &RuleSet,
    house: &HouseState,
    frame: u32,
) {
    use vera20k_wasm_ext_abi::decide::EVENT_MISSION_STEP;
    for (id, miner) in miners.records() {
        let Some((unit, core, mission)) = entities.get_with_core_and_mission(id) else {
            continue;
        };
        // Capture the column read before the `mission_mut` hand-out below.
        let useless = entities.useless(id);
        if unit.owner() != house.name()
            || !useless
            || !unit.is_harvester(Some(miner))
            || !core.is_alive()
            || !core.status().is_active()
            || core.status().in_limbo()
            || unit.ai_frozen(core.status())
            || mission.current().known() != Some(MissionType::Guard)
            || mission.queued() != MissionId::NONE
            || mission.suspended() != MissionId::NONE
            || unit.navigation.nav_com().is_some()
            || unit.archive_target().is_some()
            || !unit.seldom.radio_contacts.is_empty()
            || entities.attack_target_of(id).is_some()
            || teams.team_of(id).is_some()
        {
            continue;
        }
        let Some(ty) = interner.object_type(unit.type_ref(), rules) else {
            continue;
        };
        if !ty.harvester
            || ty.weeder
            || !house
                .tracking()
                .owns_any_building(ty.dock.iter().filter_map(|name| interner.get(name)))
        {
            continue;
        }
        // A MissionStep binding can set a custom Guard delay even without
        // claiming the house's economy. Keep that miner on its own timer.
        if triggers.decides(EVENT_MISSION_STEP) {
            let kind = interner
                .type_handle(unit.type_ref(), rules)
                .map(|handle| handle.0);
            if !triggers
                .deciders(EVENT_MISSION_STEP, id, kind, &[])
                .is_empty()
            {
                continue;
            }
        }
        if let Some(mission) = entities.mission_mut(id) {
            mission.write_dispatch_epilogue(frame as i32, 0);
        }
    }
}

impl Simulation {
    /// The rescan of house `owner`, at position `index` of the house array,
    /// in its update before its production choices (see the module doc).
    pub(crate) fn rescan_no_ore(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        owner: InternedId,
        index: usize,
    ) {
        let frame = self.session.binary_frame();
        let Some(house) = self.houses.get(&owner) else {
            return;
        };
        if !rescan_due(house, index, frame, rules, self.session.rule_policy()) {
            return;
        }
        let found = OreReach::new(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.substrate.entities,
            &self.interner,
            &self.substrate.occupancy,
            &self.terrain_objects,
            &self.map,
            rules,
            overlay_registry,
        )
        .find_ore(owner, house, None)
        .is_some();
        if found {
            if !house.is_controlled_by_human(self.session.rule_policy())
                && !crate::sim::ext_modules::module_claims(
                    &self.houses,
                    &self.ext_modules,
                    owner,
                    vera20k_wasm_ext_abi::DOMAIN_PRODUCTION,
                )
            {
                wake_parked_miners(
                    &mut self.substrate.entities,
                    &self.substrate.miners,
                    &*self.team_script_vm,
                    self.trigger_runtime.module_triggers(),
                    &self.interner,
                    rules,
                    house,
                    frame,
                );
            }
            if let Some(house) = self.houses.get_mut(&owner) {
                house.clear_harvester_no_ore();
            }
            log::info!(
                target: "vera_ai",
                "{} f={frame}: ore in reach again, harvesters wanted",
                self.house_display_name(owner)
            );
        }
    }
}
