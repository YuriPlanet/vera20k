//! `FootClass::Mark` (vt+0x124 @ `0x004D3780`), the one Rust port for the
//! Infantry, Unit and Aircraft vtables (`0x007EB058`, `0x007F5C70`,
//! `0x007E22A4`). Buildings have their own Mark (`0x0043F180`).
//!
//! Mark(UP) and Mark(DOWN) run `TechnoClass::Mark` (`0x006F4A70`), whose
//! `ObjectClass::Mark` (`0x005F5850`) refuses a Limbo object (+0x81) and an
//! object already in the requested state, then writes Cell.Marked (+0x74)
//! before anything else. Only an object whose layer (vt+0x78, the locomotor's
//! `In_Which_Layer`) is Ground reaches `MapClass::Pick_Up` (`0x005687F0`) or
//! `Place_Down` (`0x005683C0`). For the Foot occupy list `{(0,0)}` they
//! address the Cell of the stored Location (vt+0x1B8 = `0x0041BEA0`) when it
//! is a real Cell, unlink it from or prepend it to the OnBridge list
//! (`CellClass::RemoveContent` `0x0047EA90` / `AddContent` `0x0047E8A0`), and
//! run `CellClass::Recalc(-1)` (`0x0047D2B0`) on that Cell. Remove/AddContent
//! skip Infantry's raw receiver; the others write theirs only while the Foot
//! occupation enable (+0x6B6, vt+0xC0 = `0x0041C070`) holds.
//!
//! The accepted Object Mark is followed by Techno's tethered first-contact
//! radio 0xD (`0x006F4A81..0x006F4A91`) before the Foot layer query. Its
//! Object receiver invokes Mark(2), which a Foot accepts immediately without
//! running Techno Mark or changing cell membership (`0x004D3789..0x004D3795`).
//!
//! RESIDUALS:
//! - Building Mark(2)'s clean presentation refresh is not represented. The
//!   executed human GAPILE output witness reaches a dirty building (+0x80=1),
//!   so Object Mark refuses it with no presence, occupation or RNG effects.
//!   The clean arm's palette, z-adjust and slot translucency refresh
//!   (`0x0043F9A6..0x0043FB0B`) remains a presentation residual; it must not
//!   be replaced by PUT/REMOVE or a second cell-list transaction.
//! - AddContent's shared discovery (`0x0047E953..0x0047E9DC`, `DiscoveredBy(Player)`
//!   `0x006F4960`) runs after linking and before the raw receiver: its history
//!   and House power/radar effects at once. A Foot's Place_Down leaves a due
//!   Tag event 4 for the world, with the House1F4 and Ares recheck gamemd reads
//!   after the Tag's callbacks
//!   ([`crate::sim::world::lifecycle::leave_player_discovery`],
//!   sim-scale deviation).
//! - AddContent skips the insert when the list's second object is already this
//!   one (`0x0047E903..0x0047E906`). Mark's +0x74 gate keeps an unmarked
//!   object out of its lists, and the one direct Place_Down follows its own
//!   Pick_Up, so VERA's lists never reach that state.
//! - Recalc runs only when the caller passes an overlay registry. Production
//!   callers pass the rules' table (Reveal and Limbo through
//!   `UninitContext::registry`); only fixtures pass none.
//!
//! Mark's list choice is `occupancy::cell_list_layer_for_entity`. Readers of
//! list membership follow the lists themselves, as list walks
//! (`Simulation::cell_object_list_location`) do. The blocker plane
//! (`bump_crush::blocker_plane_source`) derives it from the object through the
//! same choice and `cell_marked`: for buildings, and for mobiles only in a
//! world without an overlay grid. With one, mobiles reach the plane through
//! the retained Foot+55C counters (`cell_neighbors`), which follow
//! Unlimbo/PerCell/Limbo rather than the lists.
//!
//! RESIDUAL: a Jumpjet's hold and cruise leave its lists alone
//! (`0x0054D0FF..0x0054D134`), so one below two levels there counts as listed
//! by that derivation before its next Mark lists it;
//! `Simulation::debug_assert_lifecycle_consistent` passes over those two
//! states. Trigger: a Jumpjet below two levels while it holds or cruises:
//! ground three levels higher beneath a cruise at 500, a take-off over its
//! own destination cell (`0x0054BD10`), or a `LandNearby=` re-aim low in its
//! descent, each until it climbs.
//! Effect: in a world without an overlay grid, its cell counts toward the
//! blocker plane before native lists it. Frequency: unmeasured. Risk: a
//! different hierarchy-gate verdict there, no other state.

use super::{ground_pose, locomotor::MovementLayer};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::DriveCoord;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::occupancy::{CellListInsertion, OBJECT_OCCUPATION_BIT};
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::LifecycleTestEvent;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use crate::sim::world::StructureNavigationCells;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::leave_player_discovery;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::lifecycle::reveal::trace_lifecycle_for_test;
use crate::sim::world::recalculate_track_cell;
use std::sync::Arc;

/// The spot an infantryman holds in its cell (0–4), which Mark puts into the
/// cell's lists and the occupancy index projects. gamemd keeps no such field:
/// `CellClass::PlaceInfantryInCell` (`0x00481180`) picks the spot as it
/// places the coordinate, and the coordinate's in-cell offset carries it from
/// then on. VERA caches the spot at each placement: Unlimbo, the walk
/// boundary, and the crew, passenger, paradrop, parasite, tube and unload
/// placements. `None` on every non-infantry object, and on an infantryman
/// built in limbo until its Unlimbo places it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct InfantrySpot(Option<u8>);

impl InfantrySpot {
    /// The spot an object starts with, before any placement.
    pub(crate) const fn new(spot: Option<u8>) -> Self {
        Self(spot)
    }

    /// The held spot.
    pub(crate) const fn get(self) -> Option<u8> {
        self.0
    }

    /// Hold `spot`, the one a placement chose: PlaceInfantryInCell's search or
    /// preference (`0x00481180`), or a map entry's authored spot.
    pub(crate) fn hold(&mut self, spot: u8) {
        self.0 = Some(spot);
    }

    /// Hold the spot of the in-cell offset `(sub_x, sub_y)` that an
    /// infantryman was put at without a search: the offset's quadrant, as
    /// PlaceInfantryInCell's priority placement returns it
    /// ([`crate::sim::cell_kernel::infantry_preferred_spot`]).
    pub(crate) fn hold_offset(
        &mut self,
        sub_x: crate::util::fixed_math::SimFixed,
        sub_y: crate::util::fixed_math::SimFixed,
    ) {
        self.0 = Some(crate::sim::cell_kernel::infantry_preferred_spot(
            crate::sim::cell_kernel::CellQueryPoint {
                x: sub_x.to_num::<i32>(),
                y: sub_y.to_num::<i32>(),
            },
        ));
    }

    /// Hold no spot: a non-infantry object, or an infantryman built in limbo
    /// whose Unlimbo has not placed it yet.
    pub(crate) fn release(&mut self) {
        self.0 = None;
    }
}

/// The Foot occupation enable (`Foot+0x6B6`, read through vt+0xC0
/// `0x0041C070`): while it holds, Mark's Remove/AddContent write the object's
/// raw occupation. The Foot constructor sets it (`0x004D344A`). A mover
/// suspends it while it carries the object off its cell and resumes it on
/// arrival; a Chrono warp, a superweapon's launch and a new locomotor resume
/// it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct OccupationEnable(bool);

impl Default for OccupationEnable {
    fn default() -> Self {
        Self::constructed()
    }
}

impl OccupationEnable {
    /// The Foot constructor's enable (`0x004D344A`).
    pub(crate) const fn constructed() -> Self {
        Self(true)
    }

    /// Whether Mark writes the object's raw occupation.
    pub(crate) const fn get(self) -> bool {
        self.0
    }

    /// Stop Mark writing the raw occupation while a mover carries the object
    /// off its cell: a Drive track's first paid point (`0x004B161A`, Ship
    /// `0x006A0CDA`) and Hover's first translating frame (`0x005147D5`).
    pub(crate) fn suspend(&mut self) {
        self.0 = false;
    }

    /// Let Mark write the raw occupation again: a Drive track's terminal point
    /// (`0x004B1FEF`, Ship `0x006A1632`), Hover's arrival (`0x0051451E`),
    /// `FootClass::ChronoWarpTo` (`0x004DF93F`) and Infantry's (`0x0052307C`),
    /// `SuperClass::Launch` (`0x006CCAB4`) and
    /// `TechnoClass::ImbueLocomotor` (`0x007101CF`).
    pub(crate) fn resume(&mut self) {
        self.0 = true;
    }
}

/// The raw occupation plane an object receiver writes at the stored
/// Location `coord` (Unit `0x007441B0`/`0x00744210`, Infantry
/// `0x005217C0`/`0x00521850`, Object `0x005F60A0`/`0x005F6120`): its Cell,
/// and whether the deck plane is selected. The deck needs Z at or above the
/// Cell's ground (`0x00578080`) plus the 416-lepton deck and, when
/// `needs_structural`, the Cell's structural bridge bit (`+0x140 & 0x100`).
/// Every PUT and the Object clear test that bit; the Unit and Infantry
/// clears test height alone.
pub(super) fn raw_occupation_plane(
    coord: DriveCoord,
    needs_structural: bool,
    terrain: Option<&ResolvedTerrainGrid>,
    path_grid: Option<&PathGrid>,
) -> ((u16, u16), MovementLayer) {
    let at = ((coord.x / 256) as u16, (coord.y / 256) as u16);
    let deck_surface =
        ground_pose::ground_surface_z_at([coord.x, coord.y], true, terrain, path_grid)
            .unwrap_or_else(|| {
                coord
                    .z
                    .wrapping_add(crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS)
            });
    let deck = coord.z >= deck_surface
        && (!needs_structural
            || terrain
                .and_then(|terrain| terrain.cell(at.0, at.1))
                .is_some_and(|cell| cell.bridge_facts.has_structural_bridge()));
    (
        at,
        if deck {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        },
    )
}

impl Simulation {
    /// The object's Mark(2) virtual dispatch reached by Object radio 0xD
    /// (`0x005F5374`). Foot4D3789 returns true before any lifecycle gate or
    /// Techno Mark, so it cannot recursively transmit 0xD.
    ///
    /// Bounded Building coverage: the original human GAPILE output witness's
    /// twelve dirty Mark(2) calls refuse at Object5F586B..73 with no effects.
    /// Clean Building Mark(2)'s presentation tail is the residual above;
    /// VERA does not retain Object+0x80 or invent a dirty-byte predicate.
    /// Evidence: human-infantry-output-downstream-research/mark-radio.native.json,
    /// SHA256 270a1321e3a5509df0eb58500883737f69af2172726da216f7ca107962391127;
    /// active-retail gamemd.
    pub(crate) fn mark_entity_refresh(substrate: &ObjectSubstrate, id: u64) -> bool {
        substrate
            .entities
            .get(id)
            .is_some_and(|entity| entity.category() != EntityCategory::Structure)
    }
}

/// Techno Mark6F4A81..97 after an accepted Object Mark: read the live
/// tether and first contact, transmit literal13 synchronously and drop
/// the answer, then return to the class-specific Mark tail. AnimStop
/// changes nothing in its receiver
/// ([`crate::sim::radio::transmit_anim_stop_to_contact`]).
pub(crate) fn techno_mark_after_object(
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) {
    if substrate
        .entities
        .get(id)
        .is_some_and(|entity| entity.seldom.tether.partner().is_some())
    {
        let _ = crate::sim::radio::transmit_anim_stop_to_contact(substrate, interner, id, rules);
    }
}

/// Mark(UP). +0x74 is cleared (`0x005F5913`) before the layer query, so
/// a Jumpjet answers as an unmarked object. The list unlink and the raw
/// clear use the Cell and OnBridge the object holds now.
pub(crate) fn foot_mark_remove(
    playfield_bounds: Option<PlayfieldBounds>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    lifecycle_test_events: &mut LifecycleTestEvents,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> bool {
    foot_mark_remove_with(
        playfield_bounds,
        substrate,
        interner,
        lifecycle_test_events,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        resolved_terrain,
        overlay_grid,
        id,
        rules,
        registry,
        true,
    )
}

/// [`foot_mark_remove`], with the Pick_Up's Recalc only when
/// `recalc` asks for it ([`foot_mark_query_lift`]).
fn foot_mark_remove_with(
    playfield_bounds: Option<PlayfieldBounds>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    lifecycle_test_events: &mut LifecycleTestEvents,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    recalc: bool,
) -> bool {
    let Some(entity) = substrate.entities.get_mut(id) else {
        return false;
    };
    if !entity.lifecycle.admit_mark_up() {
        return false;
    }
    techno_mark_after_object(&*substrate, interner, id, rules);
    foot_pick_up(
        playfield_bounds,
        &mut *substrate,
        &mut *lifecycle_test_events,
        &mut *zone_grid_slot,
        &mut *path_grid_slot,
        structure_navigation_cells,
        &mut *resolved_terrain,
        &mut *overlay_grid,
        id,
        rules,
        registry,
        recalc,
    );
    true
}

/// Mark0 of a Mark0, query, Mark1 pair: the fresh arm's `4B345B..4B34D1`
/// asks the entry question with its own mark dropped so the Cell answers
/// without it. Returns whether a mark was dropped, for
/// [`foot_mark_query_restore`] to put back after the query. The
/// query asks about a Cell other than the one the mark holds, so nothing
/// reads the unmarked state: the pair's two Recalcs (`47D2B0` after Mark0
/// and Mark1) would recompute the held Cell from the same occupancy (minus
/// list order, which the structure question ignores) and end where they
/// started. Skip just those two, and keep the Recalc a mark that really
/// moves a Foot still runs.
///
/// Sim-scale deviation: native runs both Recalcs, so a replay that marks
/// and unmarks in this scope pays two Recalcs fewer than gamemd does. The
/// Cell they address is the one the mark held, and the Recalc reads no
/// Foot in it, so the pair leaves its attributes as they were. Bridge
/// Cells are where Recalc does the most work: a 200-tick match on
/// `Arctic_Circle_16_Ice_Passages.map` kept its final hash with the skip.
pub(crate) fn foot_mark_query_lift(
    playfield_bounds: Option<PlayfieldBounds>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    lifecycle_test_events: &mut LifecycleTestEvents,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> bool {
    foot_mark_remove_with(
        playfield_bounds,
        &mut *substrate,
        interner,
        &mut *lifecycle_test_events,
        &mut *zone_grid_slot,
        &mut *path_grid_slot,
        structure_navigation_cells,
        &mut *resolved_terrain,
        &mut *overlay_grid,
        id,
        rules,
        registry,
        false,
    )
}

/// Mark1 of the pair: puts back the mark [`foot_mark_query_lift`]
/// dropped (`marked`), without its Recalc.
pub(crate) fn foot_mark_query_restore(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    marked: bool,
) {
    if marked {
        foot_mark_put_with(
            playfield_bounds,
            object_placement_scope_depth,
            substrate,
            interner,
            session,
            fog,
            lifecycle_test_events,
            houses,
            zone_grid_slot,
            path_grid_slot,
            structure_navigation_cells,
            resolved_terrain,
            overlay_grid,
            power_states,
            triggers,
            id,
            rules,
            registry,
            false,
        );
    }
}

/// `MapClass::Pick_Up` (`0x005687F0`) of a Foot: at the Cell and on the
/// OnBridge list [`Self::foot_mark_cell`] picks, RemoveContent
/// (`0x0047EA90`) unlinks it and runs its raw receiver tail, then Recalc.
/// Mark(UP) runs it after clearing +0x74; the Aircraft Unload ejection
/// calls it directly (`0x0041552E`).
pub(crate) fn foot_pick_up(
    playfield_bounds: Option<PlayfieldBounds>,
    substrate: &mut ObjectSubstrate,
    lifecycle_test_events: &mut LifecycleTestEvents,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    recalc: bool,
) {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = lifecycle_test_events;
    let Some((cell, layer)) = foot_mark_cell(&substrate.entities, resolved_terrain.as_ref(), id)
    else {
        return;
    };
    substrate
        .occupancy
        .remove_on_layer(cell.0, cell.1, id, layer);
    #[cfg(any(test, feature = "test-support"))]
    trace_lifecycle_for_test(
        &mut *lifecycle_test_events,
        LifecycleTestEvent::RawOccupationListUnlinked,
    );
    if Simulation::foot_mark_raw(
        &mut *substrate,
        &*path_grid_slot,
        &*resolved_terrain,
        id,
        false,
        rules.ares_form(),
    ) {
        #[cfg(any(test, feature = "test-support"))]
        trace_lifecycle_for_test(
            &mut *lifecycle_test_events,
            LifecycleTestEvent::RawOccupationCleared,
        );
    }
    if recalc {
        recalculate_track_cell(
            playfield_bounds,
            &mut *zone_grid_slot,
            &mut *path_grid_slot,
            structure_navigation_cells,
            &mut *resolved_terrain,
            &mut *overlay_grid,
            cell,
            registry,
        );
    }
}

/// Mark(DOWN). `ObjectClass::Mark` (`0x005F5850`) refuses a Limbo
/// (`+0x81`) or marked (`+0x74`) object, then stores `+0x74` (`0x005F58F7`).
pub(crate) fn foot_mark_put(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> bool {
    foot_mark_put_with(
        playfield_bounds,
        object_placement_scope_depth,
        substrate,
        interner,
        session,
        fog,
        lifecycle_test_events,
        houses,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        resolved_terrain,
        overlay_grid,
        power_states,
        triggers,
        id,
        rules,
        registry,
        true,
    )
}

/// [`foot_mark_put`], with the Place_Down's Recalc only when
/// `recalc` asks for it ([`foot_mark_query_restore`]).
fn foot_mark_put_with(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    recalc: bool,
) -> bool {
    let Some(entity) = substrate.entities.get_mut(id) else {
        return false;
    };
    if !entity.lifecycle.admit_mark_down() {
        return false;
    }
    techno_mark_after_object(&*substrate, interner, id, rules);
    foot_place_down(
        playfield_bounds,
        object_placement_scope_depth,
        substrate,
        interner,
        session,
        fog,
        lifecycle_test_events,
        houses,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        resolved_terrain,
        overlay_grid,
        power_states,
        triggers,
        id,
        rules,
        registry,
        recalc,
    );
    #[cfg(any(test, feature = "test-support"))]
    crate::sim::world::lifecycle::reveal::trace_lifecycle_for_test(
        &mut *lifecycle_test_events,
        LifecycleTestEvent::CellMarked,
    );
    true
}

/// `MapClass::Place_Down` (`0x005683C0`) of a Foot: AddContent
/// (`0x0047E8A0`) prepends it to the list [`Self::foot_mark_cell`] picks,
/// its discovery records itself and leaves its Tag event for the world
/// ([`crate::sim::world::lifecycle::leave_player_discovery`]), then the
/// raw receiver tail and Recalc. The raw tail reads the Foot enable and
/// the Location again after the discovery; Recalc still addresses the
/// Cell it linked. Mark(DOWN) runs it after setting +0x74; the Aircraft
/// Unload ejection calls it directly (`0x00415565`).
pub(crate) fn foot_place_down(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    recalc: bool,
) {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = lifecycle_test_events;
    let Some((cell, layer)) = foot_mark_cell(&substrate.entities, resolved_terrain.as_ref(), id)
    else {
        return;
    };
    let (slot, sub_cell, insertion) = {
        let (slot, entity) = substrate
            .entities
            .get_in_hot_slot(id)
            .expect("placed Foot");
        (
            Some(slot),
            entity.sub_cell(),
            CellListInsertion::from_category(entity.category()),
        )
    };
    substrate
        .occupancy
        .add_with_slot(cell.0, cell.1, id, slot, layer, sub_cell, insertion);
    leave_player_discovery(
        object_placement_scope_depth,
        &mut substrate.entities,
        &mut substrate.discovery_follow_ups,
        interner,
        session,
        fog,
        &mut *houses,
        resolved_terrain.as_ref(),
        &mut *power_states,
        triggers,
        id,
        cell,
        rules,
    );
    #[cfg(any(test, feature = "test-support"))]
    crate::sim::world::lifecycle::reveal::trace_lifecycle_for_test(
        &mut *lifecycle_test_events,
        LifecycleTestEvent::RawOccupationListLinked,
    );
    if Simulation::foot_mark_raw(
        &mut *substrate,
        &*path_grid_slot,
        &*resolved_terrain,
        id,
        true,
        rules.ares_form(),
    ) {
        #[cfg(any(test, feature = "test-support"))]
        crate::sim::world::lifecycle::reveal::trace_lifecycle_for_test(
            &mut *lifecycle_test_events,
            LifecycleTestEvent::RawOccupationMarked,
        );
    }
    if recalc {
        recalculate_track_cell(
            playfield_bounds,
            &mut *zone_grid_slot,
            &mut *path_grid_slot,
            structure_navigation_cells,
            &mut *resolved_terrain,
            &mut *overlay_grid,
            cell,
            registry,
        );
    }
}

/// The Cell Pick_Up/Place_Down address and the OnBridge list, or `None`
/// when the layer query (`0x004D37A6`) is not Ground or the Location's
/// Cell is not a real one (`0x00568471..0x0056848E`).
pub(crate) fn foot_mark_cell(
    entities: &EntityStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
) -> Option<((u16, u16), MovementLayer)> {
    let entity = entities.get(id)?;
    let layer = crate::sim::occupancy::cell_list_layer_for_entity(entity, resolved_terrain)?;
    let cell = (entity.position.rx(), entity.position.ry());
    if resolved_terrain.is_some_and(|terrain| {
        terrain
            .native_fixed_cell_index(cell.0 as i16, cell.1 as i16)
            .is_none()
    }) {
        return None;
    }
    Some((cell, layer))
}

/// The raw (Cell, plane) pairs whose vehicle bit Mark(UP) clears for the
/// Unit `id` ([`foot_mark_remove`]), read without clearing them:
/// once Mark(UP) admits it and [`Self::foot_pick_up`] finds its Cell,
/// [`Self::foot_mark_raw`] clears the plane its Location picks, and the
/// plane its last mark chose where Ares recorded one
/// ([`Self::track_raw_mark_at`]).
pub(crate) fn unit_mark_up_raw_cleared(
    entities: &EntityStore,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
) -> Vec<((u16, u16), MovementLayer)> {
    let Some((slot, entity)) = entities.get_in_hot_slot(id) else {
        return Vec::new();
    };
    if entity.category() != EntityCategory::Unit
        || entity.lifecycle.in_limbo()
        || !entity.lifecycle.cell_marked()
        || !entities.foot_occupation_enabled_at(slot)
        || foot_mark_cell(entities, terrain, id).is_none()
    {
        return Vec::new();
    }
    let (at, layer) = raw_occupation_plane(
        ground_pose::position_world_coord(&entity.position),
        false,
        terrain,
        path_grid,
    );
    let mut cleared = vec![(at, layer)];
    // Only Ares' raw mark records a plane; `None` leaves the stock list.
    if let Some(deck) = entity.ares_alt_occupation() {
        let last = if deck {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        };
        if last != layer {
            cleared.push((at, last));
        }
    }
    cleared
}

impl Simulation {
    /// Remove/AddContent's receiver tail: Infantry returns first
    /// (`0x0047EAFE` / `0x0047E9EA`), then the Foot enable gates the object's
    /// vt+0xF4/+0xF0 on its stored Location. Whether a receiver ran.
    fn foot_mark_raw(
        substrate: &mut ObjectSubstrate,
        path_grid: &Option<Arc<PathGrid>>,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        put: bool,
        ares: bool,
    ) -> bool {
        let Some((slot, entity)) = substrate.entities.get_in_hot_slot(id) else {
            return false;
        };
        if !substrate.entities.foot_occupation_enabled_at(slot)
            || entity.category() == EntityCategory::Infantry
        {
            return false;
        }
        let coord = ground_pose::position_world_coord(&entity.position);
        Self::object_raw_receiver_at(substrate, path_grid, resolved_terrain, id, coord, put, ares)
    }

    /// The object's own raw occupation receiver on `coord`, vt+0xF0 (PUT) or
    /// vt+0xF4 (REMOVE): Unit `0x007441B0`/`0x00744210` (0x20), Infantry
    /// `0x005217C0`/`0x00521850` (its sub-cell) and, for Aircraft, ObjectClass
    /// `0x005F60A0`/`0x005F6120` (0x40). Mark reaches it through
    /// [`Self::foot_mark_raw`]; a direct call (the Jumpjet grounded reset,
    /// `0x0054D42F`) has no Foot enable gate. Whether a receiver ran.
    /// `ares` is the game's `RuleSet::ares_form`, for the Unit receiver
    /// ([`Self::track_raw_mark_at`]).
    pub(crate) fn object_raw_receiver_at(
        substrate: &mut ObjectSubstrate,
        path_grid: &Option<Arc<PathGrid>>,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        coord: DriveCoord,
        put: bool,
        ares: bool,
    ) -> bool {
        let Some(entity) = substrate.entities.get(id) else {
            return false;
        };
        match entity.category() {
            EntityCategory::Unit => {
                Self::track_raw_mark_at(
                    substrate,
                    path_grid,
                    resolved_terrain,
                    id,
                    coord,
                    put,
                    ares,
                );
            }
            EntityCategory::Infantry => {
                let owner = entity.owner();
                super::walk_head::raw_at(
                    &mut substrate.raw_cell_occupation,
                    owner,
                    coord,
                    put,
                    resolved_terrain.as_ref(),
                    path_grid.as_deref(),
                );
            }
            EntityCategory::Aircraft => {
                Self::object_raw_mark_at(substrate, path_grid, resolved_terrain, coord, put)
            }
            _ => return false,
        }
        true
    }

    /// Aircraft vt+0xF0/+0xF4, the ObjectClass receivers `0x005F60A0` /
    /// `0x005F6120`: bit 0x40 on the plane [`raw_occupation_plane`] selects,
    /// testing the structural bridge bit on PUT and REMOVE alike.
    fn object_raw_mark_at(
        substrate: &mut ObjectSubstrate,
        path_grid: &Option<Arc<PathGrid>>,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        coord: DriveCoord,
        put: bool,
    ) {
        let (at, layer) =
            raw_occupation_plane(coord, true, resolved_terrain.as_ref(), path_grid.as_deref());
        let raw = &mut substrate.raw_cell_occupation;
        match (put, layer) {
            (true, MovementLayer::Bridge) => raw.mark_deck(at.0, at.1, OBJECT_OCCUPATION_BIT),
            (true, _) => raw.mark_ground(at.0, at.1, OBJECT_OCCUPATION_BIT),
            (false, MovementLayer::Bridge) => raw.clear_deck(at.0, at.1, OBJECT_OCCUPATION_BIT),
            (false, _) => raw.clear_ground(at.0, at.1, OBJECT_OCCUPATION_BIT),
        }
    }
}

impl crate::sim::world::ObjectSubstrate {
    /// Save/clear/restore Object+74 without changing cell lists. Locomotors
    /// use this around setters (Jumpjet54D0FF/54D6B4 and54C189/54C1A3, and
    /// the Drive/Ship track's SetLocation and SetHeight(0) in
    /// `track_host`).
    /// This is distinct from Mark4D3780, whose pickup/place callbacks run
    /// only when the native caller actually invokes Mark.
    pub(crate) fn replace_foot_marked_byte(&mut self, id: u64, marked: bool) -> bool {
        let entity = self.entities.get_mut(id).expect("marked Foot exists");
        entity.lifecycle.replace_cell_marked(marked)
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Simulation {
    /// [`foot_mark_remove`] for a test holding the whole world.
    pub(crate) fn foot_mark_remove_for_test(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
    ) -> bool {
        foot_mark_remove(
            self.playfield_bounds(),
            &mut self.substrate,
            &self.interner,
            &mut self.lifecycle_test_events,
            &mut self.map.zone_grid,
            &mut self.map.path_grid,
            &self.map.structure_navigation_cells,
            &mut self.map.resolved_terrain,
            &mut self.map.overlay_grid,
            id,
            rules,
            registry,
        )
    }
}

#[cfg(all(test, tests_sim_movement))]
#[path = "foot_mark_tests.rs"]
mod tests;
