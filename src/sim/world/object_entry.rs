//! Shared live cell-entry authority for search, movement and repair +1AC receivers.
//! Infantry and Unit retain numeric accumulators; consumers project only the
//! answers they need. Both classes use Foot4D9C60's height/list prelude.
//! Ordered terminal answers remain significant. A Foot receiver's fact read
//! here needs its place in a batched path answer's key too
//! (`path_batch::FootSearchKey`, which lists these reads).
//! Numeric Unit evidence: tools/spatial_oracle/unit_entry.{py,json,meta.json}.
use super::Simulation;
use crate::map::{
    cell_index::NativeCellIdentity as Cell, entities::EntityCategory,
    resolved_terrain::ResolvedTerrainGrid,
};
use crate::rules::ruleset::RuleSet;
use crate::rules::{
    locomotor_type::{LocomotorKind, SpeedType},
    mission_data::MissionType,
    object_type::ObjectType,
};
use crate::sim::combat::combat_weapon;
use crate::sim::movement::bump_crush::{self, CrushCapability};
use crate::sim::movement::infantry_entry::PreludeCells;
use crate::sim::{components::NavTargetRef, game_entity::GameEntity, intern::InternedId};
use crate::sim::{movement::locomotor::MovementLayer, occupancy::CellObjectMember};

#[path = "entry_facts.rs"]
mod entry_facts;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::entity_store::{EntitySlot, EntityStore};
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::house_threat::house_threat_at_cell;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::foot_allows_outside_playfield;
use crate::sim::movement::tunnel_cell_allows_burrowing;
use crate::sim::occupancy::CellObjectMemberSlot;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::world::cell_content::cell_overlay;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::lifecycle::object_placement_scope_active;
use crate::sim::world::sim_house_ownership::owner_is_human;
pub(crate) use entry_facts::EntryFacts;
use entry_facts::{Blocker, BlockerFacts, CellFacts, CellFactsRef, CellOccupantsHint, PlainCell};

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "unit_entry_tests.rs"]
mod unit_entry_tests;

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "infantry_entry_priority_tests.rs"]
mod infantry_entry_priority_tests;

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "plain_entry_tests.rs"]
mod plain_entry_tests;

/// The +1AC decision reads live simulation state without borrowing the bridge
/// publisher. Native Map lookups still stamp the canonical shared Dummy through
/// its existing interior-mutable owner, in the same order as movement/repair.
pub(crate) struct EntryReadContext<'a> {
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &'a OccupancyGrid,
    raw_occupation: &'a RawCellOccupationGrid,
    entities: &'a EntityStore,
    slave_managers: &'a crate::sim::slave_manager::SlaveManagerStore,
    interner: &'a StringInterner,
    terrain_objects: &'a TerrainObjectStore,
    session: &'a ScenarioSession,
    debug_tools: &'a DebugTools,
    fog: &'a FogState,
    alliances: &'a HouseAlliances,
    teams: &'a dyn TeamRoster,
    houses: &'a Houses,
    terrain: Option<&'a crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&'a OverlayGrid>,
    ares_firestorm: &'a FirestormHouses,
    rules: &'a RuleSet,
    /// A path search's kept cell and blocker facts ([`EntryFacts`]); `None`
    /// reads the world at each ask.
    facts: Option<&'a EntryFacts>,
}

impl<'a> EntryReadContext<'a> {
    #[inline]
    fn terrain(&self) -> &'a ResolvedTerrainGrid {
        self.terrain.expect("live cell-entry terrain")
    }

    #[inline]
    fn entry_cell(&self, cell: Cell) -> EntryCell<'a> {
        match (cell, self.facts) {
            (Cell::Real(index), Some(facts)) => EntryCell::Kept(facts.cell_ref(index, || {
                CellFacts::of(
                    self.playfield_bounds,
                    self.occupancy,
                    self.raw_occupation,
                    self.terrain_objects,
                    self.terrain,
                    self.overlays,
                    index,
                )
            })),
            _ => EntryCell::Live(cell),
        }
    }

    /// Real cell `index`'s [`CellFacts`], read through kept `facts`.
    #[inline]
    fn cell_facts<'b>(&self, facts: &'b EntryFacts, index: usize) -> CellFactsRef<'b> {
        facts.cell_ref(index, || {
            CellFacts::of(
                self.playfield_bounds,
                self.occupancy,
                self.raw_occupation,
                self.terrain_objects,
                self.terrain,
                self.overlays,
                index,
            )
        })
    }

    /// Real cell `index`'s [`PlainCell`], read through the kept `facts`
    /// without populating `EntryFacts::cells`.
    #[inline]
    fn plain_cell(&self, facts: &EntryFacts, index: usize, has_tubes: bool) -> PlainCell {
        facts.plain(index, || {
            PlainCell::of(
                self.playfield_bounds,
                self.occupancy,
                self.raw_occupation,
                self.terrain_objects,
                self.terrain(),
                self.overlays,
                has_tubes,
                index,
                self.rules,
            )
        })
    }

    fn prelude_reads(&self) -> PreludeReads<'a> {
        PreludeReads {
            playfield_bounds: self.playfield_bounds,
            occupancy: self.occupancy,
            raw_occupation: self.raw_occupation,
            terrain_objects: self.terrain_objects,
            terrain: self.terrain,
            overlays: self.overlays,
            facts: self.facts,
            query: crate::map::resolved_terrain::NativeCellQuery::canonical(self.terrain()),
        }
    }

    /// Blocker `id`'s facts, kept by a search or read where they are asked
    /// ([`Blocker`]). On a cached `EntryFacts` hit with a slot hint this
    /// hashes no id, reads no slot generation and touches no cold
    /// `GameEntity` record.
    #[inline]
    fn blocker(&self, id: u64, slot_hint: Option<EntitySlot>) -> Option<(EntitySlot, Blocker<'a>)> {
        let frame = self.session.binary_frame();
        if let (Some(facts), Some(slot)) = (self.facts, slot_hint) {
            // A cell list's hint names the slot that holds `id` while facts
            // are kept: the sync before a batch refreshes every hint whenever
            // slots move, and an emptied slot is not reused until they do.
            // A hint whose slot no longer holds its object finds no kept
            // facts there and reads none.
            let kept = facts.blocker_ref(slot.index(), || self.blocker_facts(slot, frame))?;
            debug_assert_eq!(
                self.entities.resolve_slot(slot_hint, id),
                Some(slot),
                "a kept cell list's slot hint names another object than {id}"
            );
            return Some((slot, Blocker::Kept(kept)));
        }
        let slot = self.entities.resolve_slot(slot_hint, id)?;
        let blocker = match self.facts {
            Some(facts) => Blocker::Kept(
                facts.blocker_ref(slot.index(), || self.blocker_facts(slot, frame))?,
            ),
            None => {
                let entity = self.entities.get_slot(slot)?;
                let (core, mission) = self.entities.entry_columns_at(slot);
                Blocker::Live(entity, core, mission, frame)
            }
        };
        Some((slot, blocker))
    }

    /// The [`BlockerFacts`] of the object in `slot` at `frame`; `None` when
    /// the slot no longer holds it. Kept out of line so the cache-hit path in
    /// [`Self::blocker`] stays tiny and inlines cleanly into callers.
    #[cold]
    #[inline(never)]
    fn blocker_facts(&self, slot: EntitySlot, frame: u32) -> Option<BlockerFacts> {
        let entity = self.entities.get_slot(slot)?;
        let core = self.entities.core_at(slot);
        Some(BlockerFacts::of(
            entity,
            core.mover_facts(),
            core.body_facing(),
            core.status(),
            self.entities.mission_at(slot),
            core.foot_occupation_enabled().get(),
            frame,
        ))
    }

    #[inline]
    fn coord(&self, cell: Cell) -> (i16, i16) {
        self.terrain().native_cell_coord(cell)
    }

    #[inline]
    fn flags(&self, cell: Cell) -> u32 {
        self.terrain().native_cell_flags(cell)
    }

    #[inline]
    fn level(&self, cell: Cell) -> i8 {
        self.terrain().native_cell_ground_fields(cell).0 as i8
    }
}

/// The cell one +1AC ask is about: a search's kept facts of a real cell, or a
/// cell read from the world at each use. The shared Dummy is always read at
/// each use, because lookups off the map stamp it.
#[derive(Clone, Copy)]
enum EntryCell<'a> {
    Kept(CellFactsRef<'a>),
    Live(Cell),
}

impl EntryCell<'_> {
    #[inline]
    fn coord(&self, live: &EntryReadContext<'_>) -> (i16, i16) {
        match self {
            Self::Kept(facts) => facts.get().coord,
            Self::Live(cell) => live.coord(*cell),
        }
    }

    #[inline]
    fn flags(&self, live: &EntryReadContext<'_>) -> u32 {
        match self {
            Self::Kept(facts) => facts.get().flags,
            Self::Live(cell) => live.flags(*cell),
        }
    }

    #[inline]
    fn level(&self, live: &EntryReadContext<'_>) -> i8 {
        match self {
            Self::Kept(facts) => facts.get().level,
            Self::Live(cell) => live.level(*cell),
        }
    }

    #[inline]
    fn ground_raw(&self, live: &EntryReadContext<'_>) -> (u8, Option<InternedId>) {
        match self {
            Self::Kept(facts) => facts.get().ground(),
            Self::Live(cell) => raw(live, *cell, MovementLayer::Ground),
        }
    }

    #[inline]
    fn deck_raw(&self, live: &EntryReadContext<'_>) -> (u8, Option<InternedId>) {
        match self {
            Self::Kept(facts) => facts.get().deck(),
            Self::Live(cell) => raw(live, *cell, MovementLayer::Bridge),
        }
    }

    #[inline]
    fn in_playfield(&self, live: &EntryReadContext<'_>) -> bool {
        match self {
            Self::Kept(facts) => facts.get().in_playfield(),
            Self::Live(cell) => crate::sim::cell_rect::retained_cell_is_in_playfield(
                *cell,
                live.playfield_bounds,
                &crate::map::resolved_terrain::NativeCellQuery::canonical(live.terrain()),
            ),
        }
    }

    #[inline]
    fn overlay(&self, live: &EntryReadContext<'_>) -> crate::sim::overlay_grid::OverlayCell {
        match self {
            Self::Kept(facts) => facts.get().overlay(),
            Self::Live(cell) => cell_overlay(live.terrain, live.overlays, *cell),
        }
    }

    /// Whether the cell's land row for `speed` is nonzero; the Dummy has none.
    #[inline]
    fn row_nonzero(&self, live: &EntryReadContext<'_>, speed: SpeedType) -> Result<bool, String> {
        let nonzero = match self {
            Self::Kept(facts) => facts.get().row_nonzero(speed),
            Self::Live(Cell::Real(index)) => live.terrain().cells()[*index]
                .speed_costs
                .cost_for_speed_type(speed)
                .map(|bits| !bits.is_zero()),
            Self::Live(Cell::Dummy) => return Ok(false),
        };
        nonzero.ok_or_else(|| "repair admission has no resolved speed row".into())
    }

    /// `layer`'s object list at `p`, the coordinate already read for this
    /// cell. Concrete slice-backed iterator avoiding nested combinators on the
    /// 99.9% no-terrain-object hot path; kept facts also skip empty lists,
    /// terrain-object lookups on cells with none, and `OccupancyGrid` lookups
    /// on single-occupant cells via the inline occupant cached in `CellFacts`.
    #[inline]
    fn objects<'a>(
        &self,
        live: &EntryReadContext<'a>,
        p: (i16, i16),
        layer: MovementLayer,
    ) -> CellEntryObjects<'a> {
        let (listed, terrain_object, canonical, hint) = match self {
            Self::Kept(facts) => {
                let facts = facts.get();
                (
                    facts.listed(layer),
                    facts.terrain_object(),
                    true,
                    facts.occupants_hint(layer),
                )
            }
            Self::Live(_) => (true, true, false, CellOccupantsHint::Multi),
        };
        if !listed {
            return CellEntryObjects {
                inline: None,
                occupants: &[],
                index: 0,
                layer,
                terrain_next: None,
                terrain_objects: live.terrain_objects,
            };
        }
        let at = (p.0 as u16, p.1 as u16);
        let (inline, occupants) = match hint {
            CellOccupantsHint::Empty => (None, &[][..]),
            CellOccupantsHint::One {
                id,
                slot,
                is_building,
            } => (Some((id, slot, is_building)), &[][..]),
            CellOccupantsHint::Multi => (
                None,
                live.occupancy
                    .get(at.0, at.1)
                    .map_or(&[][..], |cell| cell.as_slice()),
            ),
        };
        let terrain_next = if layer == MovementLayer::Ground && terrain_object {
            if canonical {
                live.terrain_objects.id_at_canonical(at.0, at.1)
            } else {
                live.terrain_objects.id_at(at)
            }
        } else {
            None
        };
        CellEntryObjects {
            inline,
            occupants,
            index: 0,
            layer,
            terrain_next,
            terrain_objects: live.terrain_objects,
        }
    }
}

/// Lean concrete iterator yielding the same order as
/// [`OccupancyGrid::cell_objects_with_slots`] (non-building entities, then
/// ground terrain objects, then building entities) without nested iterator
/// combinators or `Peekable` state machines.
struct CellEntryObjects<'a> {
    inline: Option<(u64, Option<EntitySlot>, bool)>,
    occupants: &'a [crate::sim::occupancy::CellOccupant],
    index: usize,
    layer: MovementLayer,
    terrain_next: Option<u64>,
    terrain_objects: &'a TerrainObjectStore,
}

impl Iterator for CellEntryObjects<'_> {
    type Item = CellObjectMemberSlot;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if let Some((id, slot, is_building)) = self.inline {
            if let Some(tid) = self.terrain_next
                && is_building
            {
                self.terrain_next = self.terrain_objects.next_in_cell(tid);
                return Some(CellObjectMemberSlot::Terrain(tid));
            }
            self.inline = None;
            return Some(CellObjectMemberSlot::Entity { id, slot });
        }
        while self.index < self.occupants.len() {
            let member = &self.occupants[self.index];
            if member.layer != self.layer {
                self.index += 1;
                continue;
            }
            if let Some(tid) = self.terrain_next
                && member.is_building
            {
                self.terrain_next = self.terrain_objects.next_in_cell(tid);
                return Some(CellObjectMemberSlot::Terrain(tid));
            }
            self.index += 1;
            return Some(CellObjectMemberSlot::Entity {
                id: member.entity_id,
                slot: member.slot,
            });
        }
        if let Some(tid) = self.terrain_next {
            self.terrain_next = self.terrain_objects.next_in_cell(tid);
            return Some(CellObjectMemberSlot::Terrain(tid));
        }
        None
    }
}

/// The Foot4D9C60 prelude's reads: a real cell's kept facts in a search,
/// otherwise the world, whose lookups off the map stamp the Dummy.
struct PreludeReads<'a> {
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    occupancy: &'a OccupancyGrid,
    raw_occupation: &'a RawCellOccupationGrid,
    terrain_objects: &'a TerrainObjectStore,
    terrain: Option<&'a crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&'a OverlayGrid>,
    facts: Option<&'a EntryFacts>,
    query: crate::map::resolved_terrain::NativeCellQuery<'a>,
}

impl PreludeReads<'_> {
    /// `see` of a real cell's kept facts, in a batch.
    fn kept<R>(&self, cell: Cell, see: impl FnOnce(&CellFacts) -> R) -> Option<R> {
        let (Cell::Real(index), Some(facts)) = (cell, self.facts) else {
            return None;
        };
        Some(facts.cell(
            index,
            || {
                CellFacts::of(
                    self.playfield_bounds,
                    self.occupancy,
                    self.raw_occupation,
                    self.terrain_objects,
                    self.terrain,
                    self.overlays,
                    index,
                )
            },
            see,
        ))
    }
}

impl PreludeCells for PreludeReads<'_> {
    fn coord(&self, cell: Cell) -> (i16, i16) {
        // A real cell's coordinate is its index's; only the Dummy's is read.
        self.query.coord(cell)
    }

    fn lookup(&self, coord: (i16, i16)) -> Cell {
        self.query.lookup(coord)
    }

    fn level_slope(&self, cell: Cell) -> (i32, u8) {
        self.kept(cell, |facts| (i32::from(facts.level), facts.slope))
            .unwrap_or_else(|| self.query.level_slope(cell))
    }

    fn flags(&self, cell: Cell) -> u32 {
        self.kept(cell, |facts| facts.flags)
            .unwrap_or_else(|| self.query.flags(cell))
    }

    #[inline]
    fn level_slope_flags(&self, cell: Cell) -> (i32, u8, u32) {
        self.kept(cell, |facts| {
            (i32::from(facts.level), facts.slope, facts.flags)
        })
        .unwrap_or_else(|| self.query.level_slope_flags(cell))
    }

    fn corrected_deck(&self, cell: Cell) -> Option<i32> {
        self.query.corrected_deck(cell)
    }
}

/// `HouseClass::Is_Ally_ByObject @ 0x004F9A90` / `Is_Ally`: `asker`'s own
/// mask. Can_Enter_Cell asks from the mover's house (`+0x21C`, e.g.
/// `0x0051C579`, `0x0073FB53`), except at a closed gate
/// ([`EntryMover::is_ally_of`]).
#[inline]
fn allied(live: &EntryReadContext<'_>, asker: InternedId, other: InternedId) -> bool {
    crate::sim::combat::combat_weapon::is_ally_by_object(
        Some(live.alliances),
        live.interner,
        asker,
        other,
    )
}
/// Infantry5227F0 checks raw disguise first, then resolves the actual center
/// Cell before testing owner alliance, detection and the disguised-as House.
fn infantry_disguised_to(
    live: &EntryReadContext<'_>,
    entity: &GameEntity,
    observer: InternedId,
) -> Result<bool, String> {
    let Some(disguise) = entity
        .seldom
        .disguise
        .as_ref()
        .filter(|state| state.is_disguised())
    else {
        return Ok(false);
    };
    let [x, y] = crate::sim::movement::ground_pose::object_center_xy(entity);
    let cell = live
        .terrain()
        .native_cell_identity(((x / 256) as i16, (y / 256) as i16));
    if allied(live, entity.owner(), observer) {
        return Ok(false);
    }
    let coord = live.coord(cell);
    let detected = live
        .fog
        .detects_disguise_for_house(observer, coord.0 as u16, coord.1 as u16);
    Ok(crate::sim::cloak_disguise::is_disguised_to(
        true,
        false,
        detected,
        disguise
            .house()
            .is_some_and(|fake| allied(live, observer, fake)),
        disguise.house().is_some(),
    ))
}
fn raw(live: &EntryReadContext<'_>, cell: Cell, layer: MovementLayer) -> (u8, Option<InternedId>) {
    let key = crate::sim::occupancy::RawCellKey::from_native(live.terrain(), cell);
    live.raw_occupation.occupant_at(key, layer)
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InfantryTargetAdmission {
    Ordinary,
    DirectTarget,
    SkipCurrent,
}

/// 51C2E1..51C37D: the missions whose list walk compares each object with
/// NavCom and Target. InfantryType EC2=C4 (52453D/825978), EC3=Engineer
/// (524571/82596C). `ares` is [`RuleSet::ares`].
pub(crate) fn infantry_mission_tests_targets(
    mover: &GameEntity,
    mission: crate::sim::mission::MissionCom,
    obj: &ObjectType,
    ares: bool,
) -> bool {
    // Get_Mission (vt+0x184, 0x005B3040): current, else the queued mission.
    match mission.effective().known() {
        Some(MissionType::Enter | MissionType::Capture | MissionType::Eaten) => true,
        // Ares 3.0 InfantryClass_IsCellOccupied_C4Ability 10025580 (hook
        // 0x0051C325) also admits a rank holding the C4 ability.
        Some(MissionType::Sabotage) if ares => {
            crate::sim::combat::veterancy::holds_c4(mover.veterancy.rank_kind(), obj)
        }
        Some(MissionType::Sabotage) => obj.c4,
        Some(MissionType::AreaGuard | MissionType::Patrol | MissionType::Guard) => obj.engineer,
        _ => false,
    }
}

fn infantry_target_admission(
    live: &EntryReadContext<'_>,
    mover: &EntryMover<'_>,
    blocker_id: u64,
    blocker: &Blocker<'_>,
    selected_cell: Cell,
) -> Result<InfantryTargetAdmission, String> {
    //51C2D3: +1D4 is the warp latch.
    if blocker.warped_out() || !mover.infantry_tests_targets {
        return Ok(InfantryTargetAdmission::Ordinary);
    }
    if mover.object_target_is(blocker_id) {
        return Ok(InfantryTargetAdmission::DirectTarget);
    }
    let current = blocker.position();
    let blocker_cell = live
        .terrain()
        .native_cell_identity(((current.x / 256) as i16, (current.y / 256) as i16));
    if mover.nav_com_is_cell(blocker_cell) || mover.attack_target_entity == Some(blocker_id) {
        return Ok(InfantryTargetAdmission::DirectTarget);
    }

    //51C3CE queries the original selected Cell's GROUND first Building only
    //after all direct-target checks fail. These matches jump to51C70F and
    //continue the list, unlike the direct target's terminal51C71B path.
    let Cell::Real(index) = selected_cell else {
        return Ok(InfantryTargetAdmission::Ordinary);
    };
    let selected = &live.terrain().cells()[index];
    let Some(first_id) =
        live.occupancy
            .first_building_on_layer(selected.rx, selected.ry, MovementLayer::Ground)
    else {
        return Ok(InfantryTargetAdmission::Ordinary);
    };
    if first_id == blocker_id {
        return Ok(InfantryTargetAdmission::Ordinary);
    }
    let first = live
        .entities
        .get(first_id)
        .ok_or("repair first-Building target has retired entity")?;
    if mover.object_target_is(first_id) {
        return Ok(InfantryTargetAdmission::SkipCurrent);
    }
    //51C3F6 uses Building+48 (foundation center), not the approach+4C.
    //565730 runs even for NULL/nonmatching object NavCom, before +2B4.
    let [x, y] = crate::sim::movement::ground_pose::object_center_xy(first);
    let first_cell = live
        .terrain()
        .native_cell_identity(((x / 256) as i16, (y / 256) as i16));
    if mover.nav_com_is_cell(first_cell) || mover.attack_target_entity == Some(first_id) {
        return Ok(InfantryTargetAdmission::SkipCurrent);
    }
    Ok(InfantryTargetAdmission::Ordinary)
}

#[inline]
fn head_on(mover: &EntryMover<'_>, blocker: &Blocker<'_>) -> bool {
    use crate::util::direction_tables::{dir_from_facing16, facing16_from_delta};
    let direction = mover.mover_dir;
    if direction != dir_from_facing16(blocker.facing().wrapping_add(0x7fff)) {
        return false;
    }
    let a = mover.mover_coord;
    let b = blocker.position();
    //73F976 uses the same native atan polynomial/constants as FacingFromDelta.
    direction
        == dir_from_facing16(facing16_from_delta(
            b.x.wrapping_sub(a.x),
            b.y.wrapping_sub(a.y),
        ))
        && crate::util::native_x87::distance_3d_leptons([a.x, a.y, a.z], [b.x, b.y, b.z]) <= 511
}

/// Actual Infantry+1AC. The returned quotient preserves the distinct
/// consumers in Foot4D3920, Infantry51DAF0 and the repair receiver487A10.
pub fn infantry_can_enter(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    id: u64,
    cell: Cell,
    args: crate::sim::movement::infantry_entry::InfantryEntryArgs,
    rules: &RuleSet,
) -> Result<crate::sim::movement::infantry_entry::InfantryEntryClass, String> {
    if entities
        .get(id)
        .is_none_or(|e| e.category() != EntityCategory::Infantry)
    {
        return Err("Infantry entry requires a live Infantry receiver".into());
    }
    foot_can_enter(
        playfield_bounds,
        object_placement_scope_depth,
        occupancy,
        raw_occupation,
        entities, slave_managers,
        interner,
        terrain_objects,
        session,
        debug_tools,
        fog,
        alliances,
        teams,
        houses,
        terrain,
        overlays,
        ares_firestorm,
        id,
        cell,
        args,
        rules,
    )
    .map(crate::sim::movement::infantry_entry::InfantryEntryClass::from_raw)
}

/// The class's own `Can_Enter_Cell` (+0x1AC) for a live Foot receiver:
/// Infantry 0x0051BF90 or Unit 0x0073F0A0, as the raw native code 0..7.
/// Foot4D3920's target query and the Drive/Ship Process continuations
/// (0x4B2B17, 0x4B2FF9 and the Ship twins) consume the code directly.
/// Native comparisons: tools/spatial_oracle/unit_entry* corpora.
/// Search and movement share this fallible read context. Canonical Map
/// queries can still stamp the shared off-map Dummy; they are not cloned.
pub fn foot_can_enter(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    id: u64,
    cell: Cell,
    args: crate::sim::movement::infantry_entry::InfantryEntryArgs,
    rules: &RuleSet,
) -> Result<u8, String> {
    let (slot, actor) = entities
        .get_in_hot_slot(id)
        .ok_or("Foot entry requires a live Infantry or Unit receiver")?;
    let live = EntryReadContext {
        playfield_bounds,
        object_placement_scope_depth,
        occupancy,
        raw_occupation,
        entities, slave_managers,
        interner,
        terrain_objects,
        session,
        debug_tools,
        fog,
        alliances,
        teams,
        houses,
        terrain: resolved_terrain,
        overlays,
        ares_firestorm,
        rules,
        facts: None,
    };
    live.admit_step(slot, actor, cell, args)
}

impl<'a> EntryReadContext<'a> {
    /// Bind the movement map once for all workers. The reader owns no
    /// movable state and accepts only slot and actor pairs from this pass.
    pub(crate) fn for_movement(
        view: &crate::sim::movement::parallel_pass::ParallelMoveView<'a>,
    ) -> Self {
        Self {
            playfield_bounds: view.playfield_bounds,
            object_placement_scope_depth: view.object_placement_scope_depth,
            occupancy: view.occupancy,
            raw_occupation: view.raw_cell_occupation,
            entities: view.entities,
            slave_managers: view.slave_managers,
            interner: view.interner,
            terrain_objects: view.terrain_objects,
            session: view.session,
            debug_tools: view.debug_tools,
            fog: view.fog,
            alliances: view.alliances,
            teams: view.teams,
            houses: view.houses,
            terrain: view.resolved_terrain,
            overlays: view.overlay_grid,
            ares_firestorm: view.ares_firestorm,
            rules: view.rules,
            facts: view.entry_facts,
        }
    }

    #[inline]
    pub(crate) fn admit_step(
        &self,
        slot: EntitySlot,
        actor: &GameEntity,
        cell: Cell,
        args: crate::sim::movement::infantry_entry::InfantryEntryArgs,
    ) -> Result<u8, String> {
        debug_assert!(
            self.entities
                .get_slot(slot)
                .is_some_and(|stored| std::ptr::eq(stored, actor))
        );
        if !matches!(
            actor.category(),
            EntityCategory::Infantry | EntityCategory::Unit
        ) {
            return Err("Foot entry requires a live Infantry or Unit receiver".into());
        }
        // An installed oracle seam answers before the receiver's type is
        // resolved, as it did before the search shared this receiver.
        #[cfg(test)]
        if let Some(terrain) = self.terrain
            && let Some(code) = crate::sim::movement::fresh_oracle_seam::supplied_can_enter(
                terrain.native_cell_coord(cell),
                args.direction,
                args.height,
            )
        {
            return Ok(code);
        }
        let Some(terrain) = self.terrain else {
            return Err("Foot entry requires map cells".into());
        };
        let obj = self
            .interner
            .object_type_in_category(actor.type_ref(), actor.category().into(), self.rules)
            .ok_or("repair admission missing ObjectType")?;
        // A step onto an empty cell reads of the mover only whether it is a
        // tethered Infantry and its land row ([`plain_empty_entry`]), and an
        // ordinary occupied cell answered by shared [`GroundTraffic`] avoids
        // constructing [`EntryMover`] or touching cold `GameEntity::seldom`
        // fields.
        let infantry = actor.category() == EntityCategory::Infantry;
        let has_tubes = terrain.has_tubes();
        let step = match self.facts {
            Some(facts) if infantry || obj.movement_restricted_to.is_none() => {
                plain_step(self, facts, cell, args, has_tubes, false)
            }
            _ => None,
        };
        if let (Some(facts), Some(step)) = (self.facts, step) {
            if step.to.empty() {
                if let Some(code) = plain_empty_entry(
                    self,
                    facts,
                    step,
                    args.direction,
                    has_tubes,
                    || infantry && actor.seldom.tether.partner().is_some(),
                    PlainCell::speed_row(obj.speed_type),
                ) {
                    debug_assert!(
                        !crate::sim::touch_log::live_read_check_enabled()
                            || full_foot_entry(
                                self,
                                &EntryMover::new(self, slot, actor, obj),
                                cell,
                                args,
                                false,
                            ) == Ok(code),
                        "an empty step to {cell:?} answers {code} before its mover is read, unlike the full check"
                    );
                    return Ok(code);
                }
                let known_flat_ground = step.backstep_verified
                    && step.to.flat()
                    && self.plain_cell(facts, step.source, has_tubes).flat();
                return self.admit_step_full(slot, actor, obj, cell, args, known_flat_ground);
            }
            match self.admit_plain_occupied_fast(facts, slot, actor, obj, infantry, has_tubes, step)
            {
                FastOccupied::Answered(code) => {
                    debug_assert!(
                        !crate::sim::touch_log::live_read_check_enabled()
                            || full_foot_entry(
                                self,
                                &EntryMover::new(self, slot, actor, obj),
                                cell,
                                args,
                                false,
                            ) == Ok(code),
                        "a fast occupied step to {cell:?} answers {code} before its mover is read, unlike the full check"
                    );
                    return Ok(code);
                }
                FastOccupied::DeferFullFlat => {
                    return self.admit_step_full(slot, actor, obj, cell, args, true);
                }
                FastOccupied::NeedsMover => {}
            }
        }
        self.admit_step_slow(slot, actor, obj, cell, args, step)
    }

    #[allow(clippy::too_many_arguments)]
    #[inline]
    fn admit_plain_occupied_fast(
        &self,
        facts: &EntryFacts,
        slot: EntitySlot,
        actor: &GameEntity,
        obj: &ObjectType,
        infantry: bool,
        has_tubes: bool,
        step: PlainStep,
    ) -> FastOccupied {
        if !step.backstep_verified
            || !step.to.flat()
            || object_placement_scope_active(self.object_placement_scope_depth)
            || obj.small_visceroid
            || actor.parasite().class().is_some()
            || !self.plain_cell(facts, step.source, has_tubes).flat()
        {
            return FastOccupied::NeedsMover;
        }
        let (mover_core, mover_mission) = self.entities.entry_columns_at(slot);
        let mission = mover_mission.effective().known();
        if infantry {
            if infantry_mission_tests_targets(actor, *mover_mission, obj, self.rules.ares())
                || actor.seldom.slave.owner().is_some()
            {
                return FastOccupied::NeedsMover;
            }
        } else if mission == Some(MissionType::Enter)
            && matches!(actor.navigation.nav_com(), Some(NavTargetRef::Object { .. }))
        {
            return FastOccupied::NeedsMover;
        }
        if mission == Some(MissionType::AreaGuard)
            && matches!(
                actor.archive_target(),
                Some(crate::sim::combat::TargetKind::Entity(_))
            )
        {
            return FastOccupied::NeedsMover;
        }
        let Some(traffic) = facts.ground_traffic(step.target, || {
            read_ground_traffic(self, self.cell_facts(facts, step.target))
        }) else {
            return FastOccupied::NeedsMover;
        };
        if traffic.is_defer_full() {
            return FastOccupied::DeferFullFlat;
        }
        let owner = actor.owner();
        let frame = self.session.binary_frame();
        if let Some(code) = traffic.price_raw(
            infantry,
            actor.stable_id(),
            PlainCell::speed_row(obj.speed_type),
            || actor.seldom.tether.partner().is_some(),
            |house| house != owner && !self.alliances.is_allied(self.interner, owner, house),
            || {
                crate::util::direction_tables::dir_from_facing16(
                    mover_core.body_facing().current(frame),
                )
            },
            || {
                (
                    crate::sim::combat::veterancy::is_crusher(actor.veterancy.rank_kind(), obj),
                    obj.omni_crusher,
                )
            },
            || {
                if infantry {
                    combat_weapon::weapon_damage_value(
                        actor,
                        obj,
                        self.entities,
                        self.rules,
                        self.interner,
                    ) > 0
                } else {
                    obj.is_train
                        || combat_weapon::weapon_for_index(obj, actor.veterancy.rank(), 0)
                            .and_then(|record| record.weapon(self.rules))
                            .is_some()
                }
            },
        ) {
            return FastOccupied::Answered(code);
        }
        FastOccupied::NeedsMover
    }

    #[inline(never)]
    fn admit_step_full(
        &self,
        slot: EntitySlot,
        actor: &GameEntity,
        obj: &ObjectType,
        cell: Cell,
        args: crate::sim::movement::infantry_entry::InfantryEntryArgs,
        known_flat_ground: bool,
    ) -> Result<u8, String> {
        let mover = EntryMover::new(self, slot, actor, obj);
        full_foot_entry_inner(self, &mover, cell, args, false, known_flat_ground)
    }

    #[inline(never)]
    fn admit_step_slow(
        &self,
        slot: EntitySlot,
        actor: &GameEntity,
        obj: &ObjectType,
        cell: Cell,
        args: crate::sim::movement::infantry_entry::InfantryEntryArgs,
        step: Option<PlainStep>,
    ) -> Result<u8, String> {
        let mover = EntryMover::new(self, slot, actor, obj);
        classify_plain_step(self, &mover, cell, args, false, step)
    }
}

enum FastOccupied {
    Answered(u8),
    DeferFullFlat,
    NeedsMover,
}

/// `AircraftClass::Can_Enter_Cell` (`0x004196B0`) for a live aircraft,
/// as its native code: 0 admits, 7 refuses. Fly landing (`0x004CE840`)
/// consumes it, and so does [`Self::mover_can_enter`]'s Aircraft arm.
/// The body reads only its cell argument (`0x004196B5`; it returns with
/// `RET 0x14`).
/// - The occupant arm tests Winged passability (SpeedType 4 at
///   `0x0041974D`), which always succeeds, so it never refuses.
/// - In game mode 0, an aircraft owned by the current house that is not
///   mission-only (`+0x41A`, `+0x3D4`) refuses a cell whose ground is
///   shrouded: `MapClass::IsShrouded` (`0x00586360`, the one port
///   `vision::coordinate_is_shrouded`) at the cell's centre
///   (`0x00419764..0x004197A7`). A Cell is open when the owner has mapped
///   its ground (not current sight); the shared dummy never is.
///
/// Native executions: tools/spatial_oracle/fly_can_enter.{py,json,meta.json}.
/// The Team arm (`0x004196BC..0x004196DE`) uses the single Team6EC300
/// port before the shroud test; its executable controls are in
/// tools/spatial_oracle/team_creation.
pub(crate) fn aircraft_can_enter(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    entities: &EntityStore,
    session: &ScenarioSession,
    fog: &FogState,
    teams: &dyn TeamRoster,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    cell: (i16, i16),
) -> u8 {
    let Some(terrain) = resolved_terrain else {
        return 0;
    };
    let cell = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain).lookup(cell);
    aircraft_can_enter_cell(
        playfield_bounds,
        entities,
        session,
        fog,
        teams,
        resolved_terrain,
        id,
        cell,
    )
}

/// [`Self::aircraft_can_enter`] on a cell its caller has already looked
/// up (the native argument is the `CellClass`).
pub(crate) fn aircraft_can_enter_cell(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    entities: &EntityStore,
    session: &ScenarioSession,
    fog: &FogState,
    teams: &dyn TeamRoster,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    cell: Cell,
) -> u8 {
    let e = entities.get(id).unwrap();
    let Some(terrain) = resolved_terrain else {
        return 0;
    };
    // AircraftClass::Can_Enter_Cell @ 0x004196B0 calls
    // IsMovingToWaypointOutsidePlayfield @ 0x006EC300; when true, it
    // checks the candidate retained Cell with
    // MapClass::Is_Cell_In_Playfield_CellClass @ 0x00578540 (mode 1).
    // Only an outside cell returns before the owner checks.
    if teams.member_team_is_moving_outside_playfield(
        playfield_bounds,
        session,
        resolved_terrain,
        id,
    ) {
        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
        if !crate::sim::cell_rect::retained_cell_is_in_playfield(cell, playfield_bounds, &cells) {
            return 0;
        }
    }
    if !session.uses_local_player_shroud()
        || !e.seldom.discovery.owned_by_current_house()
        || e.is_mission_only()
    {
        return 0;
    }
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let coord = terrain.native_cell_coord(cell);
    let shrouded = crate::sim::vision::cell_is_shrouded(
        fog,
        &cells,
        e.owner(),
        (coord.0 as u16, coord.1 as u16),
    );
    if shrouded { 7 } else { 0 }
}

/// The live Building `id`'s own `Can_Enter_Cell` (vtable `+0x1AC`,
/// `BuildingClass::Can_Enter_Cell @ 0x00449440`) at `cell`, for input: 0
/// or 7. It reads no argument but the cell, as Techno What_Action
/// on a Cell asks it (`0x00700B5F..0x00700B7E`).
pub(crate) fn building_can_enter(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    id: u64,
    cell: (i16, i16),
    rules: &RuleSet,
) -> Result<u8, String> {
    let e = entities
        .get(id)
        .ok_or("Can_Enter_Cell of a retired building")?;
    let obj = interner
        .object_type_in_category(e.type_ref(), e.category().into(), rules)
        .ok_or("Can_Enter_Cell of a building without its type")?;
    let terrain = resolved_terrain.ok_or("Building entry requires map cells")?;
    // An input query: its own fallback Cell, never the simulation's.
    let cells = crate::map::resolved_terrain::NativeCellQuery::isolated(terrain);
    let cell = cells.lookup(cell);
    let live = EntryReadContext {
        playfield_bounds,
        object_placement_scope_depth,
        occupancy,
        raw_occupation,
        entities,
        slave_managers,
        interner,
        terrain_objects,
        session,
        debug_tools,
        fog,
        alliances,
        teams,
        houses,
        terrain: resolved_terrain,
        overlays,
        ares_firestorm,
        rules,
        facts: None,
    };
    building_impassable(&live, e, obj, cell, Some(&cells)).map(|hard| if hard { 7 } else { 0 })
}

impl Simulation {
    /// A mover's own `Can_Enter_Cell` (vtable `+0x1AC`) at a cell, as its
    /// native code: [`Self::aircraft_can_enter`] for an Aircraft, which reads
    /// no argument but the cell, otherwise [`Self::foot_can_enter`] with
    /// `args` on the cell's canonical lookup.
    ///
    /// `mode` retains the fifth argument: GetDock44EFB0 uses1 for its
    /// preferred/scan cells and0 for offered/table cells; Object5F4F3C's
    /// ordinary Unlimbo gate uses0. Foot4D9C10 forwards1 to the installed
    /// locomotor's +1C, whose eight active retail receivers are all the
    /// side-effect-free constant-zero55ABF0 leaf. Tunnel's (`0x0072A090`)
    /// answers 7 for a cell that refuses burrowing
    /// (CellClass `0x00486FF0`), and the Unit receiver returns
    /// that 7 at once (`0x0073F3B3..0x0073F3CD`); Infantry's does not ask.
    /// Every arm the Unit receiver leaves by before that call answers 7 too,
    /// except direction 8's (`0x0073F218`), which never reaches it, so the
    /// seed may be asked first for any other direction.
    /// Native48-call proof: tools/spatial_oracle/foot_locomotor_entry.*;
    /// bounded factory/depot modes: basic-factory-exit-geometry-research.
    ///
    /// Callers: the group spread (`0x0064D52F`), the team centre
    /// (`0x006EAEE0`), Jumpjet State 4 (`0x0054C66D`) and Teleport's Unit arm
    /// (`0x0071911D`). Each decides what an answer VERA cannot read (`Err`)
    /// means for it; native has no such state. Teleport refuses the request.
    pub fn mover_can_enter(
        &self,
        id: u64,
        cell: (i16, i16),
        args: crate::sim::movement::infantry_entry::InfantryEntryArgs,
        mode: crate::sim::movement::infantry_entry::EntryQueryMode,
        rules: &RuleSet,
    ) -> Result<u8, String> {
        mover_can_enter(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &self.substrate.slave_managers,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.fog,
            &self.house_alliances,
            &*self.team_script_vm,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            &self.ares_firestorm,
            id,
            cell,
            args,
            mode,
            rules,
        )
    }
}

/// A mover's own `Can_Enter_Cell` (vtable `+0x1AC`) at a cell, as its
/// native code: [`Self::aircraft_can_enter`] for an Aircraft, which reads
/// no argument but the cell, otherwise [`Self::foot_can_enter`] with
/// `args` on the cell's canonical lookup.
///
/// `mode` retains the fifth argument: GetDock44EFB0 uses1 for its
/// preferred/scan cells and0 for offered/table cells; Object5F4F3C's
/// ordinary Unlimbo gate uses0. Foot4D9C10 forwards1 to the installed
/// locomotor's +1C, whose eight active retail receivers are all the
/// side-effect-free constant-zero55ABF0 leaf. Tunnel's (`0x0072A090`)
/// answers 7 for a cell that refuses burrowing
/// (CellClass `0x00486FF0`), and the Unit receiver returns
/// that 7 at once (`0x0073F3B3..0x0073F3CD`); Infantry's does not ask.
/// Every arm the Unit receiver leaves by before that call answers 7 too,
/// except direction 8's (`0x0073F218`), which never reaches it, so the
/// seed may be asked first for any other direction.
/// Native48-call proof: tools/spatial_oracle/foot_locomotor_entry.*;
/// bounded factory/depot modes: basic-factory-exit-geometry-research.
///
/// Callers: the group spread (`0x0064D52F`), the team centre
/// (`0x006EAEE0`), Jumpjet State 4 (`0x0054C66D`) and Teleport's Unit arm
/// (`0x0071911D`). Each decides what an answer VERA cannot read (`Err`)
/// means for it; native has no such state. Teleport refuses the request.
pub fn mover_can_enter(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    id: u64,
    cell: (i16, i16),
    args: crate::sim::movement::infantry_entry::InfantryEntryArgs,
    mode: crate::sim::movement::infantry_entry::EntryQueryMode,
    rules: &RuleSet,
) -> Result<u8, String> {
    let mover = entities
        .get(id)
        .ok_or("Can_Enter_Cell of a retired mover")?;
    if mover.category() == EntityCategory::Aircraft {
        return Ok(aircraft_can_enter(
            playfield_bounds,
            entities,
            session,
            fog,
            teams,
            resolved_terrain,
            id,
            cell,
        ));
    }
    if mode == crate::sim::movement::infantry_entry::EntryQueryMode::CheckLocomotor
        && args.direction != 8
        && mover.category() == EntityCategory::Unit
        && mover
            .locomotor
            .as_ref()
            .is_some_and(|locomotor| locomotor.tunnel_runtime().is_some())
        && !tunnel_cell_allows_burrowing(
            playfield_bounds,
            occupancy,
            terrain_objects,
            resolved_terrain,
            cell,
        )
    {
        return Ok(7);
    }
    let terrain = resolved_terrain.ok_or("Foot entry requires map cells")?;
    let cell = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain).lookup(cell);
    foot_can_enter(
        playfield_bounds,
        object_placement_scope_depth,
        occupancy,
        raw_occupation,
        entities, slave_managers,
        interner,
        terrain_objects,
        session,
        debug_tools,
        fog,
        alliances,
        teams,
        houses,
        resolved_terrain,
        overlays,
        ares_firestorm,
        id,
        cell,
        args,
        rules,
    )
}

/// Repair's object-list controller uses the same numeric decision owner as
/// Foot search/movement, including non-Foot residents' class-specific receivers.
pub(super) fn classify_object(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    rules: &RuleSet,
    object: CellObjectMember,
    cell: Cell,
    args: crate::sim::movement::infantry_entry::InfantryEntryArgs,
) -> Result<u8, String> {
    classify_entry(
        &EntryReadContext {
            playfield_bounds,
            object_placement_scope_depth,
            occupancy,
            raw_occupation,
            entities,
            slave_managers,
            interner,
            terrain_objects,
            session,
            debug_tools,
            fog,
            alliances,
            teams,
            houses,
            terrain,
            overlays,
            ares_firestorm,
            rules,
            facts: None,
        },
        object,
        cell,
        args,
    )
}

fn classify_entry(
    live: &EntryReadContext<'_>,
    object: CellObjectMember,
    cell: Cell,
    args: crate::sim::movement::infantry_entry::InfantryEntryArgs,
) -> Result<u8, String> {
    let CellObjectMember::Entity(id) = object else {
        return terrain_impassable(live, object, cell).map(|hard| if hard { 7 } else { 0 });
    };
    let (slot, e) = live
        .entities
        .get_in_hot_slot(id)
        .ok_or("repair admission retired entity")?;
    let obj = live
        .interner
        .object_type_in_category(e.type_ref(), e.category().into(), live.rules)
        .ok_or("repair admission missing ObjectType")?;
    if e.category() == EntityCategory::Structure {
        return building_impassable(live, e, obj, cell, None).map(|hard| if hard { 7 } else { 0 });
    }
    if e.category() == EntityCategory::Aircraft {
        return aircraft_entry(live, e, cell);
    }
    classify_foot_entry(live, &EntryMover::new(live, slot, e, obj), cell, args)
}

/// The receiver's own facts one Foot +1AC call reads: its type, weapon slot 0,
/// crusher state, and per-search invariant fields hoisted out of cold
/// `GameEntity` / `Box<Seldom>` pointers. Nothing in them changes while a
/// Find_Path search runs (Mark0 has already lifted the mover and the search
/// writes no object), so the search resolves them once instead of per neighbour.
struct EntryMover<'a> {
    id: u64,
    e: &'a GameEntity,
    obj: &'a ObjectType,
    rules: &'a RuleSet,
    weapon0: std::cell::OnceCell<Option<&'a crate::rules::weapon_type::WeaponType>>,
    crusher: bool,
    infantry: bool,
    unrestricted_plain: bool,
    plain_occupied_ok: bool,
    has_tubes: bool,
    in_playfield: bool,
    tethered: bool,
    infantry_tests_targets: bool,
    mover_dir: u8,
    owner: InternedId,
    asker_allies: crate::sim::house_diplomacy::AskerAllies<'a>,
    mission: Option<MissionType>,
    mission_com: &'a crate::sim::mission::MissionCom,
    nav_com: Option<NavTargetRef>,
    nav_com_cell: Option<Cell>,
    slave_owner: Option<u64>,
    archive_target_entity: Option<u64>,
    attack_target_entity: Option<u64>,
    victim_cell: Option<(i16, i16)>,
    mover_coord: crate::sim::components::DriveCoord,
    /// The mover's SpeedType's land row in a [`PlainCell`]
    /// ([`PlainCell::speed_row`]).
    speed_row: Option<u32>,
    /// The receiver's `weapon_damage_value`, which the Infantry branches
    /// compare with zero for each enemy blocker. The receiver is borrowed
    /// unchanged for the mover's lifetime, so one computation serves them all.
    damage: std::cell::OnceCell<i32>,
}

impl<'a> EntryMover<'a> {
    /// `UnitClass::Can_Enter_Cell @ 0x0073F0A0`'s rank reads: GetWeapon(0) (vt+0x3F8,
    /// `0x0073F49B`), and `Crusher=` (`+0xD28`) or `HasWeaponAbility(0x11)` (`0x0073FC6C`).
    fn new(
        live: &EntryReadContext<'a>,
        slot: EntitySlot,
        e: &'a GameEntity,
        obj: &'a ObjectType,
    ) -> Self {
        // A fact only one class's branches test, or only some missions', is
        // read for that class or those missions alone; the others never look.
        let id = e.stable_id();
        let infantry = e.category() == EntityCategory::Infantry;
        // Only a Unit crushes, meets a vehicle head-on or reads where it
        // stands; only an Infantry reads its tether.
        let crusher =
            !infantry && crate::sim::combat::veterancy::is_crusher(e.veterancy.rank_kind(), obj);
        let (mover_core, mover_mission) = live.entities.entry_columns_at(slot);
        let infantry_tests_targets =
            infantry && infantry_mission_tests_targets(e, *mover_mission, obj, live.rules.ares());
        let mission = mover_mission.effective().known();
        // NavCom is compared with a listed object only while the walk tests
        // targets or under Enter or Eaten, and ArchiveTarget only by an
        // AreaGuard escort; Target only while the walk tests targets.
        let nav_com = if infantry_tests_targets
            || matches!(mission, Some(MissionType::Enter | MissionType::Eaten))
        {
            e.navigation.nav_com()
        } else {
            None
        };
        let nav_com_cell = if infantry_tests_targets {
            match (nav_com, live.terrain) {
                (Some(NavTargetRef::Cell { rx, ry }), Some(terrain)) => Some(
                    terrain
                        .native_fixed_cell_index(rx as i16, ry as i16)
                        .map(Cell::Real)
                        .unwrap_or(Cell::Dummy),
                ),
                _ => None,
            }
        } else {
            None
        };
        let victim_cell = e
            .parasite()
            .class()
            .and_then(|state| state.victim())
            .and_then(|victim| live.entities.get(victim))
            .map(|victim| {
                crate::sim::movement::coord_cell(
                    crate::sim::movement::ground_pose::position_world_coord(&victim.position),
                )
            });
        let archive_target_entity = match mission {
            Some(MissionType::AreaGuard) => match e.archive_target() {
                Some(crate::sim::combat::TargetKind::Entity(target)) => Some(target),
                _ => None,
            },
            _ => None,
        };
        let attack_target_entity = if infantry_tests_targets {
            match mover_core.attack_target().target() {
                Some(crate::sim::combat::TargetKind::Entity(target)) => Some(target),
                _ => None,
            }
        } else {
            None
        };
        let unrestricted_plain = infantry || obj.movement_restricted_to.is_none();
        let has_tubes = live.terrain.is_some_and(ResolvedTerrainGrid::has_tubes);
        let slave_owner = if infantry {
            e.seldom.slave.owner()
        } else {
            None
        };
        let plain_occupied_ok = unrestricted_plain
            && victim_cell.is_none()
            && slave_owner.is_none()
            && !obj.small_visceroid
            && !infantry_tests_targets
            && archive_target_entity.is_none()
            && !(mission == Some(MissionType::Enter)
                && matches!(nav_com, Some(NavTargetRef::Object { .. })));
        let (mover_dir, mover_coord) = if infantry {
            (0, crate::sim::components::DriveCoord { x: 0, y: 0, z: 0 })
        } else {
            (
                crate::util::direction_tables::dir_from_facing16(
                    mover_core.body_facing().current(live.session.binary_frame()),
                ),
                crate::sim::movement::ground_pose::position_world_coord(&e.position),
            )
        };
        Self {
            id,
            e,
            obj,
            rules: live.rules,
            weapon0: std::cell::OnceCell::new(),
            crusher,
            infantry,
            unrestricted_plain,
            plain_occupied_ok,
            has_tubes,
            in_playfield: mover_core.status().in_playfield(),
            tethered: infantry && e.seldom.tether.partner().is_some(),
            infantry_tests_targets,
            mover_dir,
            owner: e.owner(),
            asker_allies: live.alliances.asker_allies(live.interner, e.owner()),
            mission,
            mission_com: mover_mission,
            nav_com,
            nav_com_cell,
            slave_owner,
            archive_target_entity,
            attack_target_entity,
            victim_cell,
            mover_coord,
            speed_row: PlainCell::speed_row(obj.speed_type),
            damage: std::cell::OnceCell::new(),
        }
    }

    #[inline]
    fn object_target_is(&self, blocker: u64) -> bool {
        self.nav_com == Some(NavTargetRef::object(blocker))
    }

    #[inline]
    fn nav_com_is_cell(&self, cell: Cell) -> bool {
        self.nav_com_cell == Some(cell)
    }

    /// Friendly queues and empty cells need no armament lookup.
    #[inline]
    fn primary(&self) -> Option<&'a crate::rules::weapon_type::WeaponType> {
        *self.weapon0.get_or_init(|| {
            combat_weapon::weapon_for_index(self.obj, self.e.veterancy.rank(), 0)
                .and_then(|record| record.weapon(self.rules))
        })
    }

    fn weapon_damage(&self, live: &EntryReadContext<'_>) -> i32 {
        *self.damage.get_or_init(|| {
            crate::sim::combat::combat_weapon::weapon_damage_value(
                self.e,
                self.obj,
                live.entities,
                live.rules,
                live.interner,
            )
        })
    }

    /// The mover's House asked about `house` ([`allied`]).
    #[inline]
    fn allied_with(&self, _live: &EntryReadContext<'_>, house: InternedId) -> bool {
        self.asker_allies.is_allied(house)
    }

    /// `house`'s own mask asked about the mover, as a closed gate's House
    /// asks (`IsAlliedWith @ 0x004F9A50`: Unit `0x0073F6F5..0x0073F702`,
    /// Infantry `0x0051C504..0x0051C511`).
    #[inline]
    fn is_ally_of(&self, live: &EntryReadContext<'_>, house: InternedId) -> bool {
        house == self.owner || allied(live, house, self.owner)
    }
}

/// One live Foot receiver's +1AC with its own facts resolved once. Find_Path's
/// search (`0x00429F54`) asks it for every neighbour; a single query goes
/// through `Simulation::foot_can_enter`, which builds one per call.
pub struct FootEntryReceiver<'a> {
    live: EntryReadContext<'a>,
    mover: EntryMover<'a>,
}

impl FootEntryReceiver<'_> {
    /// Shared56BCD0 read for this Foot's House. The map lookup and retained
    /// grid remain with their owners; path consumers carry no second census.
    pub(crate) fn house_threat(&self, coord: (i16, i16)) -> Result<i32, String> {
        house_threat_at_cell(
            self.live.houses,
            self.live.terrain,
            self.mover.e.owner(),
            coord,
        )
    }
    pub(crate) fn hierarchy_house_threat(&self, index: i32) -> Result<i32, String> {
        self.live
            .houses
            .get(&self.mover.e.owner())
            .ok_or("hierarchy threat requires a live House")?
            .spatial_threat_at_padded_index(index)
    }

    pub fn can_enter(
        &self,
        cell: Cell,
        args: crate::sim::movement::infantry_entry::InfantryEntryArgs,
    ) -> Result<u8, String> {
        self.can_enter_step(cell, args, false)
    }

    #[inline]
    pub(crate) fn can_enter_step(
        &self,
        cell: Cell,
        args: crate::sim::movement::infantry_entry::InfantryEntryArgs,
        backstep_verified: bool,
    ) -> Result<u8, String> {
        #[cfg(test)]
        if let Some(code) = crate::sim::movement::fresh_oracle_seam::supplied_can_enter(
            self.live.coord(cell),
            args.direction,
            args.height,
        ) {
            return Ok(code);
        }
        classify_foot_entry_step(&self.live, &self.mover, cell, args, backstep_verified)
    }
}

/// The live Infantry or Unit receiver `id`, for repeated +1AC queries
/// against one unchanged world (a Find_Path search), reading kept
/// `facts` ([`EntryFacts`]) when it has them.
#[inline]
pub fn foot_entry_receiver<'a>(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &'a OccupancyGrid,
    raw_occupation: &'a RawCellOccupationGrid,
    entities: &'a EntityStore,
    slave_managers: &'a crate::sim::slave_manager::SlaveManagerStore,
    interner: &'a StringInterner,
    terrain_objects: &'a TerrainObjectStore,
    session: &'a ScenarioSession,
    debug_tools: &'a DebugTools,
    fog: &'a FogState,
    alliances: &'a HouseAlliances,
    teams: &'a dyn TeamRoster,
    houses: &'a Houses,
    terrain: Option<&'a crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&'a OverlayGrid>,
    ares_firestorm: &'a FirestormHouses,
    id: u64,
    rules: &'a RuleSet,
    facts: Option<&'a EntryFacts>,
) -> Result<FootEntryReceiver<'a>, String> {
    if terrain.is_none() {
        return Err("Foot entry requires map cells".into());
    }
    let live = EntryReadContext {
        playfield_bounds,
        object_placement_scope_depth,
        occupancy,
        raw_occupation,
        entities,
        slave_managers,
        interner,
        terrain_objects,
        session,
        debug_tools,
        fog,
        alliances,
        teams,
        houses,
        terrain,
        overlays,
        ares_firestorm,
        rules,
        facts,
    };
    let (slot, e) = entities
        .get_in_hot_slot(id)
        .filter(|(_, e)| {
            matches!(
                e.category(),
                EntityCategory::Infantry | EntityCategory::Unit
            )
        })
        .ok_or("Foot entry requires a live Infantry or Unit receiver")?;
    let obj = interner
        .object_type_in_category(e.type_ref(), e.category().into(), rules)
        .ok_or("repair admission missing ObjectType")?;
    let mover = EntryMover::new(&live, slot, e, obj);
    Ok(FootEntryReceiver { live, mover })
}

/// Infantry 0x0051BF90 / Unit 0x0073F0A0 for a resolved Foot receiver.
fn classify_foot_entry<'a>(
    live: &EntryReadContext<'a>,
    mover: &EntryMover<'a>,
    cell: Cell,
    args: crate::sim::movement::infantry_entry::InfantryEntryArgs,
) -> Result<u8, String> {
    classify_foot_entry_step(live, mover, cell, args, false)
}

#[inline]
fn classify_foot_entry_step<'a>(
    live: &EntryReadContext<'a>,
    mover: &EntryMover<'a>,
    cell: Cell,
    args: crate::sim::movement::infantry_entry::InfantryEntryArgs,
    backstep_verified: bool,
) -> Result<u8, String> {
    let step = mover_plain_step(live, mover, cell, args, backstep_verified);
    classify_plain_step(live, mover, cell, args, backstep_verified, step)
}

/// [`classify_foot_entry_step`] with the step's [`PlainStep`] already read
/// ([`mover_plain_step`]).
#[inline]
fn classify_plain_step<'a>(
    live: &EntryReadContext<'a>,
    mover: &EntryMover<'a>,
    cell: Cell,
    args: crate::sim::movement::infantry_entry::InfantryEntryArgs,
    backstep_verified: bool,
    step: Option<PlainStep>,
) -> Result<u8, String> {
    if let Some(step) = step {
        if let Some(code) = plain_step_entry(live, mover, step, args.direction) {
            debug_assert!(
                !crate::sim::touch_log::live_read_check_enabled()
                    || full_foot_entry(live, mover, cell, args, false) == Ok(code),
                "a plain step to {cell:?} answers {code}, unlike the full check"
            );
            return Ok(code);
        }
        let known_flat_ground = step.backstep_verified
            && step.to.flat()
            && live
                .facts
                .is_some_and(|facts| live.plain_cell(facts, step.source, mover.has_tubes).flat());
        return full_foot_entry_inner(live, mover, cell, args, backstep_verified, known_flat_ground);
    }
    full_foot_entry_inner(live, mover, cell, args, backstep_verified, false)
}

/// VERA-only: [`full_foot_entry`]'s answer to a compass step at a known
/// height between two real cells of a search that keeps facts when neither
/// cell has a structural bridge (`0x100`) or tube, the target holds no raw
/// occupation, listed object, wall or crate, lies in the playfield and is at
/// the path's height, and the mover is Infantry or an unrestricted Unit.
/// Every test of the full body then passes the step through to the land row:
/// the tube tests find no tube on the target or on the backstep (the source),
/// the Foot4D9C60 prelude admits a level step from a flat cell and selects
/// the ground list and ground raw byte, the object walk finds nothing, and
/// both tails answer 0 for a clear raw byte. So the answer is 0, or 7 for a
/// zero row (a tethered Infantry skips the row and answers 0), read from both
/// cells' [`PlainCell`]s instead of their facts: a search's flood asks this
/// of most cells it reaches. `None` for any other ask, which the full body
/// answers. The receivers take it in two halves ([`mover_plain_step`] and
/// [`classify_plain_step`]), so [`EntryReadContext::admit`] can answer an
/// empty step before it reads the mover; the tests ask it whole.
#[inline]
#[cfg_attr(not(all(test, tests_sim_world_c_o)), allow(dead_code))]
fn plain_entry(
    live: &EntryReadContext<'_>,
    mover: &EntryMover<'_>,
    cell: Cell,
    args: crate::sim::movement::infantry_entry::InfantryEntryArgs,
    backstep_verified: bool,
) -> Option<u8> {
    let step = mover_plain_step(live, mover, cell, args, backstep_verified)?;
    plain_step_entry(live, mover, step, args.direction)
}

/// The two real cells of a compass step at a known height that
/// [`plain_entry`] may answer, read before anything of the mover but its
/// class and restriction: the target, the cell the step comes from, and the
/// target's [`PlainCell`] at the step's height.
#[derive(Clone, Copy)]
struct PlainStep {
    target: usize,
    /// The previous cell, or for a fresh step the target's opposite
    /// neighbour.
    source: usize,
    to: PlainCell,
    /// Whether `source` is known to be the target's backstep.
    backstep_verified: bool,
}

/// [`PlainStep`] of a step to `cell` that a mover asks through its kept
/// facts, when it may take [`plain_entry`]: an Infantry or an unrestricted
/// Unit.
#[inline]
fn mover_plain_step(
    live: &EntryReadContext<'_>,
    mover: &EntryMover<'_>,
    cell: Cell,
    args: crate::sim::movement::infantry_entry::InfantryEntryArgs,
    backstep_verified: bool,
) -> Option<PlainStep> {
    let facts = live.facts?;
    if !mover.unrestricted_plain {
        return None;
    }
    plain_step(live, facts, cell, args, mover.has_tubes, backstep_verified)
}

/// [`PlainStep`] of a step to `cell` read through kept `facts` (the map
/// has tubes when `has_tubes`); `None` for a step [`plain_entry`] answers
/// for no mover.
#[inline]
fn plain_step(
    live: &EntryReadContext<'_>,
    facts: &EntryFacts,
    cell: Cell,
    args: crate::sim::movement::infantry_entry::InfantryEntryArgs,
    has_tubes: bool,
    backstep_verified: bool,
) -> Option<PlainStep> {
    let Cell::Real(target) = cell else {
        return None;
    };
    if !(0..8).contains(&args.direction) || args.height == -1 {
        return None;
    }
    // A fresh movement step omits the previous cell. The full check then
    // uses the opposite neighbour. Only an interior target guarantees that
    // this lookup is real and cannot change the off-map cell.
    let (source, backstep_verified) = match args.previous_cell {
        Some(Cell::Real(source)) => (source, backstep_verified),
        Some(Cell::Dummy) => return None,
        None => {
            let back =
                crate::util::direction::DIRECTION_DELTAS[((args.direction + 4) & 7) as usize];
            let source = live
                .terrain()
                .interior_cells()?
                .neighbour_index(target, back)?;
            (source, true)
        }
    };
    let to = live.plain_cell(facts, target, has_tubes);
    if args.height != i32::from(to.level()) {
        return None;
    }
    Some(PlainStep {
        target,
        source,
        to,
        backstep_verified,
    })
}

/// [`plain_entry`] past its [`PlainStep`].
#[inline]
fn plain_step_entry(
    live: &EntryReadContext<'_>,
    mover: &EntryMover<'_>,
    step: PlainStep,
    direction: i32,
) -> Option<u8> {
    let facts = live.facts?;
    if !step.to.empty() {
        return plain_occupied_entry(live, mover, facts, step);
    }
    plain_empty_entry(
        live,
        facts,
        step,
        direction,
        mover.has_tubes,
        || mover.infantry && mover.tethered,
        mover.speed_row,
    )
}

/// [`plain_entry`]'s answer to a `direction` step onto an empty target
/// ([`PlainCell::empty`]): 0, or 7 for a zero land row in `speed_row`
/// ([`PlainCell::speed_row`]), which a tethered Infantry
/// (`tethered_infantry`) does not read. Nothing else of the mover is read,
/// so [`EntryReadContext::admit`] asks this before it resolves its mover.
/// `None` for a step the full body must answer: a source that is not flat,
/// another backstep, a wall or crate, or no land row.
#[inline]
fn plain_empty_entry(
    live: &EntryReadContext<'_>,
    facts: &EntryFacts,
    step: PlainStep,
    direction: i32,
    has_tubes: bool,
    tethered_infantry: impl FnOnce() -> bool,
    speed_row: Option<u32>,
) -> Option<u8> {
    debug_assert!(step.to.empty());
    if !live.plain_cell(facts, step.source, has_tubes).flat() {
        return None;
    }
    if step.backstep_verified {
        debug_assert!(
            backstep_is(live, step.target, direction, step.source),
            "verified interior step backstep mismatch"
        );
    } else if !backstep_is(live, step.target, direction, step.source) {
        return None;
    }
    if step.to.wall_or_crate() {
        return None;
    }
    if tethered_infantry() {
        return Some(0);
    }
    let nonzero = step.to.row_nonzero(speed_row?)?;
    Some(if nonzero { 0 } else { 7 })
}

/// Walk the ground entities of an ordinary cell (`!cf.terrain_object()`)
/// directly from its inline single-occupant hint or slice without building
/// [`CellEntryObjects`].
#[inline]
fn for_each_ordinary_ground_entity<R>(
    live: &EntryReadContext<'_>,
    cf: &CellFacts,
    mut visit: impl FnMut(u64, Option<EntitySlot>) -> std::ops::ControlFlow<R>,
) -> std::ops::ControlFlow<R> {
    debug_assert!(!cf.terrain_object());
    match cf.occupants_hint(MovementLayer::Ground) {
        CellOccupantsHint::Empty => std::ops::ControlFlow::Continue(()),
        CellOccupantsHint::One { id, slot, .. } => visit(id, slot),
        CellOccupantsHint::Multi => {
            if let Some(cell) = live.occupancy.get(cf.coord.0 as u16, cf.coord.1 as u16) {
                for occ in cell.as_slice() {
                    if occ.layer == MovementLayer::Ground {
                        visit(occ.entity_id, occ.slot)?;
                    }
                }
            }
            std::ops::ControlFlow::Continue(())
        }
    }
}

/// Collapse ordinary mobile occupants of a single house to their two
/// friendly entry codes. Only vehicles test for a head-on encounter. Keep
/// their possible opposing directions so position-dependent cases still
/// walk the occupants. Stationary infantry matter only at exactly three.
/// For a mover not allied with the house, keep what its walk reads of each
/// occupant ([`entry_facts::GroundList::note_enemy`]).
#[inline(never)]
fn read_ground_traffic(
    live: &EntryReadContext<'_>,
    cell: CellFactsRef<'_>,
) -> Option<entry_facts::GroundTraffic> {
    let cf = cell.get();
    if !ordinary_terrain(live, cf) {
        return Some(entry_facts::GroundTraffic::defer_full());
    }
    let mut traffic = entry_facts::GroundList::default();
    if !cf.listed(MovementLayer::Ground) {
        return entry_facts::GroundTraffic::prices(traffic, cf);
    }
    if let std::ops::ControlFlow::Break(early) =
        for_each_ordinary_ground_entity(live, cf, |id, slot| {
            let Some((_, blocker)) = live.blocker(id, slot) else {
                return std::ops::ControlFlow::Break(Some(entry_facts::GroundTraffic::defer_full()));
            };
            let vehicle = match blocker.category() {
                EntityCategory::Unit => true,
                EntityCategory::Infantry => false,
                _ => {
                    return std::ops::ControlFlow::Break(Some(
                        entry_facts::GroundTraffic::defer_full(),
                    ));
                }
            };
            if traffic.members != 0 && traffic.owner != blocker.owner() {
                return std::ops::ControlFlow::Break(None);
            }
            traffic.owner = blocker.owner();
            traffic.members |= 1u32 << (id & 31);
            traffic.note_enemy(
                vehicle,
                blocker.fully_cloaked(),
                blocker.disguised(),
                blocker.crush(),
            );
            let moving = blocker.moving() == Some(true);
            let navigating = moving || blocker.nav_com();
            if navigating || blocker.rotating() {
                let opposing = crate::util::direction_tables::dir_from_facing16(
                    blocker.facing().wrapping_add(0x7fff),
                );
                traffic.opposing |= 1 << opposing;
                if (vehicle && blocker.foot_occupation()) || blocker.occupant_slot_a4() {
                    traffic.vehicle = traffic.vehicle.max(2);
                }
            } else {
                traffic.vehicle = 6;
            }
            if vehicle {
                if !navigating {
                    traffic.infantry = 6;
                } else if blocker.foot_occupation() || blocker.occupant_slot_a4() {
                    traffic.infantry = traffic.infantry.max(2);
                }
            } else if !moving {
                traffic.stationary = traffic.stationary.saturating_add(1);
            }
            std::ops::ControlFlow::Continue(())
        })
    {
        return early;
    }
    entry_facts::GroundTraffic::prices(traffic, cf)
}

#[inline]
fn ordinary_terrain(live: &EntryReadContext<'_>, cf: &CellFacts) -> bool {
    cf.in_playfield()
        && !cf.terrain_object()
        && cf.overlay().overlay_id.is_none_or(|overlay| {
            live.rules
                .overlay_registry()
                .flags(overlay)
                .is_some_and(|f| !f.wall && !f.crate_type)
        })
}

/// The mover's weapons let it face an enemy here: an Infantry's damage is
/// positive, a Unit has a weapon in slot 0 or is IsTrain=. An unarmed mover
/// refuses (7) at the first enemy it neither passes cloaked nor crushes.
#[inline]
fn armed_against_enemy(live: &EntryReadContext<'_>, mover: &EntryMover<'_>) -> bool {
    if mover.infantry {
        mover.weapon_damage(live) > 0
    } else {
        mover.primary().is_some() || mover.obj.is_train
    }
}

/// Ordinary traffic on flat ground, walked as the full body walks the ground
/// list of an ordinary cell for an ordinary mover. Retain the full walk for
/// special movers and cells, buildings and aircraft in the list, and an
/// enemy disguise an Infantry would have to see through.
#[inline]
fn plain_occupied_entry(
    live: &EntryReadContext<'_>,
    mover: &EntryMover<'_>,
    facts: &EntryFacts,
    step: PlainStep,
) -> Option<u8> {
    let PlainStep {
        target,
        source,
        to,
        backstep_verified,
    } = step;
    if !backstep_verified
        || !mover.plain_occupied_ok
        || !to.flat()
        || object_placement_scope_active(live.object_placement_scope_depth)
        || !live.plain_cell(facts, source, mover.has_tubes).flat()
    {
        return None;
    }
    if let Some(traffic) = facts.ground_traffic(target, || {
        read_ground_traffic(live, live.cell_facts(facts, target))
    }) {
        if traffic.is_defer_full() {
            return None;
        }
        if let Some(price) = traffic.price(mover, || armed_against_enemy(live, mover)) {
            return Some(price);
        }
    }
    let cell_ref = live.cell_facts(facts, target);
    let cf = cell_ref.get();
    if !ordinary_terrain(live, cf) {
        return None;
    }
    let (mut bits, owner) = cf.ground();
    let mut vehicle_occupied = bits & 0x20 != 0;
    let mut entry_result = 0u8;
    // Only a count of exactly three matters, so saturating stands for the
    // full body's wrapping count.
    let mut stationary_infantry = 0u8;
    let mut crush_latch = false;
    // An ordinary cell lists no terrain object: walk its ground entities
    // directly in the full body's order.
    if cf.listed(MovementLayer::Ground)
        && let std::ops::ControlFlow::Break(early) =
            for_each_ordinary_ground_entity(live, cf, |blocker_id, blocker_slot| {
                if blocker_id == mover.id {
                    if !mover.infantry {
                        bits &= !0x20;
                        vehicle_occupied = false;
                    }
                    return std::ops::ControlFlow::Continue(());
                }
                let Some((_, b)) = live.blocker(blocker_id, blocker_slot) else {
                    return std::ops::ControlFlow::Break(None);
                };
                let b_cat = b.category();
                if matches!(b_cat, EntityCategory::Structure | EntityCategory::Aircraft) {
                    return std::ops::ControlFlow::Break(None);
                }
                if !mover.allied_with(live, b.owner()) {
                    if b.fully_cloaked() {
                        entry_result = entry_result.max(1);
                        return std::ops::ControlFlow::Continue(());
                    }
                    if !mover.infantry
                        && mover.crusher
                        && bump_crush::can_crush(
                            CrushCapability::new(true, mover.obj.omni_crusher),
                            b.crush(),
                            |o| mover.allied_with(live, o),
                        )
                    {
                        crush_latch = true;
                        return std::ops::ControlFlow::Continue(());
                    }
                    if !armed_against_enemy(live, mover) {
                        return std::ops::ControlFlow::Break(Some(7));
                    }
                    if mover.infantry && b_cat == EntityCategory::Infantry {
                        // Whether the mover sees through a disguise is a live look.
                        if b.disguised() {
                            return std::ops::ControlFlow::Break(None);
                        }
                    } else {
                        entry_result = entry_result.max(5);
                    }
                } else if !mover.infantry {
                    if b.nav_com() || b.rotating() || b.moving() == Some(true) {
                        if head_on(mover, &b) {
                            return std::ops::ControlFlow::Break(Some(7));
                        }
                        if (b.foot_occupation() && b_cat != EntityCategory::Infantry)
                            || b.occupant_slot_a4()
                        {
                            entry_result = entry_result.max(2);
                        }
                    } else {
                        entry_result = entry_result.max(6);
                    }
                } else if b_cat == EntityCategory::Unit {
                    if b.moving() != Some(true) && !b.nav_com() {
                        entry_result = entry_result.max(6);
                    } else if b.foot_occupation() || b.occupant_slot_a4() {
                        entry_result = entry_result.max(2);
                    }
                } else if b.moving() != Some(true) {
                    stationary_infantry = stationary_infantry.saturating_add(1);
                }
                std::ops::ControlFlow::Continue(())
            })
    {
        return early;
    }
    if (!mover.infantry || !mover.tethered) && !cf.row_nonzero(mover.obj.speed_type)? {
        return Some(7);
    }
    if mover.infantry {
        if entry_result == 0 && vehicle_occupied {
            return Some(2);
        }
        if let Some(owner) = owner {
            if mover.allied_with(live, owner) {
                if bits & 0x1c == 0x1c && entry_result < 2 {
                    entry_result = if stationary_infantry == 3 { 6 } else { 2 };
                }
            } else {
                if mover.weapon_damage(live) <= 0 {
                    return Some(7);
                }
                entry_result = entry_result.max(5);
            }
        }
        Some(if entry_result == 0 && bits & 0x1c == 0x1c {
            7
        } else {
            entry_result
        })
    } else if entry_result != 0 {
        Some(entry_result)
    } else {
        Some(unit_post_walk_tail(
            live,
            mover,
            cf.coord,
            UnitWalk {
                running_code: 0,
                crush_latch,
                bits,
                vehicle_occupied,
                owner,
            },
        ))
    }
}

/// Whether the backstep of a `direction` step to real cell `target`
/// ([`crate::sim::movement::infantry_entry::backstep_cell`]) is real cell
/// `source`. Around an interior target the backstep's lookup finds the cell
/// its coordinate gives without a side effect, so its index is compared
/// without the lookup; any other target is looked up.
#[inline]
fn backstep_is(live: &EntryReadContext<'_>, target: usize, direction: i32, source: usize) -> bool {
    let back = crate::util::direction::DIRECTION_DELTAS[((direction - 4) & 7) as usize];
    let Some(backstep) = live
        .terrain()
        .interior_cells()
        .and_then(|interior| interior.neighbour_index(target, back))
    else {
        return crate::sim::movement::infantry_entry::backstep_cell(
            &live.prelude_reads(),
            Cell::Real(target),
            direction,
        ) == Cell::Real(source);
    };
    debug_assert_eq!(
        Cell::Real(backstep),
        crate::sim::movement::infantry_entry::backstep_cell(
            &live.prelude_reads(),
            Cell::Real(target),
            direction
        ),
        "an interior cell's neighbour is the one its coordinate gives"
    );
    backstep == source
}

/// Infantry 0x0051BF90 / Unit 0x0073F0A0, every branch. [`plain_entry`]
/// answers the steps that pass every test here before the land row; a test
/// added before the land row needs its condition there too.
fn full_foot_entry<'a>(
    live: &EntryReadContext<'a>,
    mover: &EntryMover<'a>,
    cell: Cell,
    args: crate::sim::movement::infantry_entry::InfantryEntryArgs,
    backstep_verified: bool,
) -> Result<u8, String> {
    full_foot_entry_inner(live, mover, cell, args, backstep_verified, false)
}

fn full_foot_entry_inner<'a>(
    live: &EntryReadContext<'a>,
    mover: &EntryMover<'a>,
    cell: Cell,
    args: crate::sim::movement::infantry_entry::InfantryEntryArgs,
    backstep_verified: bool,
    known_flat_ground: bool,
) -> Result<u8, String> {
    let &EntryMover {
        id,
        e,
        obj,
        crusher,
        infantry,
        has_tubes,
        in_playfield,
        tethered,
        infantry_tests_targets,
        owner: mover_owner,
        mission,
        slave_owner,
        archive_target_entity,
        victim_cell,
        ..
    } = mover;
    let target = live.entry_cell(cell);
    let (mut bits, mut owner) = target.ground_raw(live);
    let initial_level = target.level(live);
    let mut vehicle_occupied = bits & 0x20 != 0;
    if !infantry && let Some(required) = obj.movement_restricted_to {
        let Cell::Real(index) = cell else {
            return Ok(7);
        };
        let c = &live.terrain().cells()[index];
        if c.land_type == crate::rules::terrain_rules::LandType::Tunnel.as_index() {
            //73F12E..73F1D9: passing the Tube shape gate bypasses only
            //required-land equality; later list/speed/raw predicates still run.
            let required_subtile =
                match live.terrain().current_tile_dimensions(c.final_tile_index)? {
                    (5 | 4, 3) => Some(2),
                    (3, 4 | 5) => Some(6),
                    _ => None,
                };
            if required_subtile.is_some_and(|sub| c.final_sub_tile != sub) {
                return Ok(7);
            }
        } else if c.land_type != required.as_index()
            && !(matches!(
                cell_overlay(live.terrain, live.overlays, cell).overlay_id,
                Some(237 | 238)
            ) && args.height != i32::from(initial_level))
        {
            return Ok(7);
        }
    }
    let layer = {
        use crate::sim::movement::infantry_entry::{adjust_height_and_list, backstep_cell};
        let mut height = args.height;
        let target_flags = target.flags(live);
        let has_bridge_flag = target_flags & 0x100 != 0;
        let fast_flat = known_flat_ground
            || (!has_bridge_flag
                && !has_tubes
                && backstep_verified
                && (0..8).contains(&args.direction)
                && height == i32::from(initial_level)
                && matches!(
                    (args.previous_cell, live.facts),
                    (Some(Cell::Real(src_idx)), Some(facts))
                        if live.plain_cell(facts, src_idx, false).flat()
                ));
        if fast_flat {
            MovementLayer::Ground
        } else {
            let mut list_bridge = has_bridge_flag
                && (height == -1
                    || height.wrapping_sub(i32::from(initial_level)).wrapping_abs() > 1);
            let terrain = live.terrain();
            let cells = live.prelude_reads();
            if args.direction == 8 {
                //51BFFD tests distinct endpoints; Unit73F218 tests a nonzero
                //exit, including an automatic Tube whose endpoints are equal.
                //Both return before neighbor/height/list work. Original calls:
                //tools/spatial_oracle/unit_entry_traversal.{py,json,meta.json}.
                let tube = terrain.tube_for_native_cell(cell);
                return Ok(
                    if tube.is_some_and(|tube| {
                        if infantry {
                            tube.entry != tube.exit
                        } else {
                            tube.exit != (0, 0)
                        }
                    }) {
                        0
                    } else {
                        7
                    },
                );
            }
            if has_tubes {
                let tube = terrain.tube_for_native_cell(cell);
                let cross_tube = |tube: Option<&crate::map::tube_facts::TubeFact>, direction: i32| {
                    tube.is_some_and(|tube| {
                        let distance = direction.wrapping_sub(tube.direction).wrapping_abs();
                        distance > 2 && distance < 6 && args.direction != -1
                    })
                };
                if cross_tube(tube, args.direction) {
                    return Ok(7);
                }
                let backstep = backstep_cell(&cells, cell, args.direction);
                if cross_tube(
                    terrain.tube_for_native_cell(backstep),
                    (args.direction - 4) & 7,
                ) {
                    return Ok(7);
                }
            } else if !backstep_verified {
                // On tubeless maps, backstep_cell has no tube to inspect; only run
                // it for non-interior cells where off-map Dummy stamping could be
                // observed.
                let interior = matches!(
                    cell,
                    Cell::Real(index)
                        if terrain
                            .interior_cells()
                            .is_some_and(|interior| interior.contains_index(index))
                );
                if !interior {
                    let _ = backstep_cell(&cells, cell, args.direction);
                }
            }
            //51C0AE reloads the target level after the first neighbor lookup.
            let corrected_deck = if has_bridge_flag {
                cells.corrected_deck(cell)
            } else {
                None
            };
            if infantry
                && corrected_deck.is_none()
                && height.wrapping_sub(i32::from(target.level(live))) > 4
            {
                return Ok(0);
            }
            let flat_level_step = !has_bridge_flag
                && args.direction != -1
                && height == i32::from(initial_level)
                && matches!(
                    (args.previous_cell, live.facts),
                    (Some(Cell::Real(src_idx)), Some(facts))
                        if live.plain_cell(facts, src_idx, has_tubes).flat()
                );
            if !flat_level_step
                && !adjust_height_and_list(
                    &cells,
                    cell,
                    args.direction,
                    args.previous_cell,
                    &mut height,
                    &mut list_bridge,
                )
            {
                return Ok(7);
            }
            //51C0FB..136 /73F303..348: raw occupation selection is independent
            //of the object list plane modified by4D9C60. Keep both authorities.
            if height != -1
                && has_bridge_flag
                && height == corrected_deck.unwrap_or_else(|| i32::from(target.level(live)) + 4)
            {
                (bits, owner) = target.deck_raw(live);
                vehicle_occupied = bits & 0x20 != 0;
            }
            if list_bridge {
                MovementLayer::Bridge
            } else {
                MovementLayer::Ground
            }
        }
    };
    //Unit73F34C / Infantry51C13A read A8E7AC, independent of GameMode.
    //Unit still performs the read/+320 when3D5 is false; Infantry skips it.
    //578540 consumes the pointer directly, without578460's extra lookup.
    let boundary_refused = !object_placement_scope_active(live.object_placement_scope_depth)
        && (!infantry || in_playfield)
        && !target.in_playfield(live)
        && !foot_allows_outside_playfield(
            live.playfield_bounds,
            live.entities,
            live.session,
            live.teams,
            live.terrain,
            id,
            obj.is_train,
        )?;
    if boundary_refused && in_playfield {
        return Ok(7);
    }
    let p = target.coord(live);
    let capability = CrushCapability::new(crusher, obj.omni_crusher);
    let mut entry_result: u8 = 0;
    let mut stationary_infantry = 0u32;
    let mut crush_latch = false;
    let live_overlay = target.overlay(live);
    if let Some(overlay) = live_overlay.overlay_id {
        let flags = live
            .rules
            .overlay_registry()
            .flags(overlay)
            .ok_or("repair overlay receiver lacks registered type")?;
        // Infantry51C193..51C1AF always checks computer ownership.
        // Unit73F3EC..73F41D also gates crate avoidance at 0x0073F405.
        if flags.crate_type
            && (infantry || !live.session.rule_policy().uses_match_crates())
            && !owner_is_human(live.session, live.houses, mover_owner)
        {
            return Ok(7);
        }
        if flags.wall {
            //4F9A10 asks the mover's House: its own index, or its Allies bit
            //for Cell+0x50 (-1 is no ally). A one-way ally of the mover is not.
            let allied = live_overlay
                .wall_owner
                .is_some_and(|o| mover.allied_with(live, o));
            let warhead = mover.primary().and_then(|w| live.rules.weapon_warhead(w));
            if infantry {
                //51C1BB..51C223: a wall at damage stage DamageLevels (+0x2A0)
                //is no wall to Infantry. Otherwise the primary warhead needs
                //Wall= (772AC0); Infantry has no crusher or Wood= route.
                if i32::from(live_overlay.overlay_data >> 4) != flags.damage_levels {
                    if !combat_weapon::is_armed(e, obj, live.entities, live.rules, live.interner)
                        || !warhead.is_some_and(|w| w.wall)
                    {
                        return Ok(7);
                    }
                    entry_result = entry_result.max(if allied { 4 } else { 5 });
                }
            } else if (flags.crushable && crusher)
                || obj.movement_zone == crate::rules::locomotor_type::MovementZone::CrusherAll
            {
                if allied {
                    entry_result = entry_result.max(4);
                }
            } else {
                if !combat_weapon::is_armed(e, obj, live.entities, live.rules, live.interner)
                    || !warhead.is_some_and(|w| w.wall || (w.wood && flags.armor_is_wood))
                {
                    return Ok(7);
                }
                entry_result = entry_result.max(if allied { 4 } else { 5 });
            }
        }
    }
    //47C520 is asked only inside the Building arms; defer the list walk.
    let first_building = || {
        live.occupancy
            .first_building_on_layer(p.0 as u16, p.1 as u16, MovementLayer::Ground)
    };
    for member in target.objects(live, p, layer) {
        let CellObjectMemberSlot::Entity {
            id: blocker_id,
            slot: blocker_slot,
        } = member
        else {
            if let CellObjectMemberSlot::Terrain(tid) = member
                && live
                    .terrain_objects
                    .get(tid)
                    .is_some_and(|terrain| terrain.is_passable())
            {
                continue;
            }
            // A terrain object's map cell is the cell that lists it.
            if victim_cell == Some(p) {
                return Ok(0);
            }
            //51C37D..51C3B6 tests every listed object: NavCom on a tree's
            //cell ends the walk at 51C71B (Terrain's +160 is false, 0x426490).
            //Residual: the tree itself as NavCom or Target (51C3B6, 51C3C2)
            //has no retail producer under these missions and no NavTargetRef.
            if infantry_tests_targets && mover.nav_com_is_cell(cell) {
                return Ok(
                    if layer == MovementLayer::Ground
                        && !tethered
                        && !target.row_nonzero(live, obj.speed_type)?
                    {
                        7
                    } else {
                        0
                    },
                );
            }
            if !infantry {
                // Unit73FBAC calls the target-sensitive +2E4 selector. Terrain
                // has no Techno bit and is not a Cell (746CD0 ->6F3330).
                let selected = combat_weapon::what_weapon_should_i_use(
                    live.rules,
                    obj,
                    &combat_weapon::attacker_facts(e, *mover.mission_com, obj),
                    Some(&combat_weapon::TargetFacts::Terrain),
                    |index| {
                        combat_weapon::get_weapon(
                            e,
                            obj,
                            index,
                            live.entities,
                            live.rules,
                            live.interner,
                        )
                    },
                );
                let weapon = combat_weapon::weapon_for_index(obj, e.veterancy.rank(), selected)
                    .and_then(|record| record.weapon(live.rules));
                if !weapon
                    .and_then(|w| live.rules.weapon_warhead(w))
                    .is_some_and(|w| w.wood)
                {
                    return Ok(7);
                }
                entry_result = entry_result.max(5);
            }
            continue;
        };
        if blocker_id == id {
            if !infantry {
                bits &= !0x20;
                vehicle_occupied = false;
            }
            continue;
        }
        let (blocker_slot, b) = live
            .blocker(blocker_id, blocker_slot)
            .ok_or_else(|| format!("repair list has retired blocker {blocker_id} at cell {p:?}"))?;
        if victim_cell.is_some_and(|cell| cell == crate::sim::movement::coord_cell(b.position())) {
            return Ok(0);
        }
        if slave_owner == Some(blocker_id) {
            let query = crate::sim::slave_deposit::SlaveDepositQuery {
                entities: live.entities,
                slave_managers: live.slave_managers,
                occupancy: live.occupancy,
                terrain: live.terrain(),
                rules: live.rules,
                interner: live.interner,
            };
            if query.admits(id, blocker_id, cell) {
                //51C2CA clears the local vehicle latch and CONTINUES; earlier
                //soft results and later blockers retain their significance.
                vehicle_occupied = false;
                continue;
            }
        }
        let allied = mover.allied_with(live, b.owner());
        if infantry {
            match infantry_target_admission(live, mover, blocker_id, &b, cell)? {
                InfantryTargetAdmission::Ordinary => {}
                InfantryTargetAdmission::SkipCurrent => continue,
                InfantryTargetAdmission::DirectTarget => {
                    if b.invulnerable() {
                        return Ok(7);
                    }
                    return Ok(
                        if layer == MovementLayer::Ground
                            && !tethered
                            && !target.row_nonzero(live, obj.speed_type)?
                        {
                            7
                        } else {
                            0
                        },
                    );
                }
            }
            //51C41C..51C43E: an AreaGuard escort refuses the cell of the
            //Unit its ArchiveTarget (+0x218) names, before any alliance arm.
            if mission == Some(MissionType::AreaGuard)
                && b.category() == EntityCategory::Unit
                && archive_target_entity == Some(blocker_id)
            {
                return Ok(7);
            }
        }
        // Resolve the blocker's ObjectType lazily from BlockerFacts (no cold
        // GameEntity load): only structures and visceroid merges read it.
        let blocker_type = || {
            live.interner
                .object_type_in_category(b.type_ref(), b.category().into(), live.rules)
                .ok_or_else(|| "repair list missing blocker type".to_string())
        };
        //73F5B5..73F5DB: a small visceroid enters the cell of a small
        //visceroid Unit (0), past the contacted-Building skip and before the
        //Building branches. The two then share a cell; Ares merges them
        //(`crate::sim::visceroid::ares_visceroid_merge`).
        if !infantry
            && obj.small_visceroid
            && b.category() == EntityCategory::Unit
            && blocker_type()?.small_visceroid
        {
            return Ok(0);
        }
        let mut structure_bt: Option<&ObjectType> = None;
        if b.category() == EntityCategory::Structure {
            let bt = blocker_type()?;
            structure_bt = Some(bt);
            if !infantry {
                //73F57C..5A2: a contacted Building whose458A00 result is
                //false is skipped before the ordinary Building branches.
                if decide_live_vehicle_building_entry(LiveVehicleBuildingEntry {
                    branch: VehicleBuildingEntryBranch::RadioContact {
                        mover_has_contact: e.has_live_contact_with(blocker_id),
                    },
                    checked_building_id: blocker_id,
                    candidate_building_id: first_building(),
                    candidate_x: p.0 as u16,
                    building_origin_x: b.rx(),
                    number_impassable_rows: bt.number_impassable_rows,
                    is_unit_repair: bt.unit_repair,
                    is_bunker: bt.bunker,
                    bunker_occupied: b.bunker_occupied(),
                }) == BuildingOccupantEntryDecision::SkipBlocker
                {
                    continue;
                }
                //73F5EF/73F628 have distinct type/mission pairs. +1D4 is
                //the live warp latch. Ares 3.0 100177F0 (hook 0x73F606)
                //sends a `Tunnel=` building down the UnitAbsorb path.
                let absorber = if live.rules.ares() {
                    bt.unit_absorb || bt.building_type_ext().tunnel.is_some()
                } else {
                    bt.unit_absorb
                };
                // A `Grinding=` building (YR recycling) eats vehicles here.
                // Original RA2 has no Grinding= field; refund-on-entry lives
                // on Cloning vats but is infantry-only there, so a Cloning
                // building is never a vehicle eater (no RA2 tank grinding).
                let refund_eater = bt.grinding;
                if mover.object_target_is(blocker_id)
                    && ((mission == Some(MissionType::Enter) && absorber)
                        || (mission == Some(MissionType::Eaten) && refund_eater))
                    && !b.warped_out()
                {
                    return Ok(0);
                }
                //73F661..6CF: Grinding additionally walks CURRENT ground E4,
                //without mission/NavCom/radio/warp gates. Do the actual lookup
                //at this list position, preserving shared-Dummy stamping.
                if refund_eater {
                    let current = mover.mover_coord;
                    let current_cell = live
                        .terrain()
                        .native_cell_identity(((current.x / 256) as i16, (current.y / 256) as i16));
                    if let Cell::Real(index) = current_cell {
                        let c = &live.terrain().cells()[index];
                        if live.occupancy.get(c.rx, c.ry).is_some_and(|list| {
                            list.iter_layer(MovementLayer::Ground)
                                .any(|entry| entry.entity_id == blocker_id)
                        }) {
                            return Ok(0);
                        }
                    }
                }
            }
            if infantry && bt.invisible_in_game {
                continue;
            }
            // Ares 3.0 10014D70 (hook 0x51C4C8): an `IsPassable` building
            // is ignored; a `Firestorm.Wall` one takes the stock
            // FirestormWall branch (0x51C4D2): its owner's firestorm refuses
            // the cell, else the building is ignored.
            if live.rules.ares() && infantry && bt.building_type_ext().is_passable {
                continue;
            }
            if live.rules.ares() && infantry && bt.building_type_ext().firestorm_wall {
                if live.ares_firestorm.is_active(b.owner()) {
                    return Ok(7);
                }
                continue;
            }
            if bt.gate {
                if b.open_gate() {
                    continue;
                }
                let allied = mover.is_ally_of(live, b.owner());
                if !allied
                    && !combat_weapon::is_armed(e, obj, live.entities, live.rules, live.interner)
                {
                    return Ok(7);
                }
                entry_result = entry_result.max(if allied { 3 } else { 5 });
                continue;
            }
            if !infantry {
                if (bt.unit_repair || bt.bunker)
                    && first_building() == Some(blocker_id)
                    && decide_live_vehicle_building_entry(LiveVehicleBuildingEntry {
                        branch: VehicleBuildingEntryBranch::UnitRepairOrBunker,
                        checked_building_id: blocker_id,
                        candidate_building_id: first_building(),
                        candidate_x: p.0 as u16,
                        building_origin_x: b.rx(),
                        number_impassable_rows: bt.number_impassable_rows,
                        is_unit_repair: bt.unit_repair,
                        is_bunker: bt.bunker,
                        bunker_occupied: b.bunker_occupied(),
                    }) == BuildingOccupantEntryDecision::SkipBlocker
                {
                    continue;
                }
                if bt.invisible_in_game {
                    continue;
                }
                // Tiberian Sun: a vehicle drives into a limpet mine's cell.
                // Firestorm 2.0 `UnitClass::Can_Enter_Cell` skips an
                // `IsLimpetMine=` building right after this test
                // (`0x0065570A..0x00655717`, `sim::limpet`).
                if bt.is_limpet_mine {
                    continue;
                }
                // Ares 3.0 10015100 (hook 0x73F7B0): an `IsPassable`
                // building is ignored; a `Firestorm.Wall` one takes the stock
                // FirestormWall branch (0x73F7BA) as for infantry.
                if live.rules.ares() && bt.building_type_ext().is_passable {
                    continue;
                }
                if live.rules.ares() && bt.building_type_ext().firestorm_wall {
                    if live.ares_firestorm.is_active(b.owner()) {
                        return Ok(7);
                    }
                    continue;
                }
                // Ares 3.0 UnitClass_IsCellOccupied_Bib (1005D550, hook
                // 0x73F7DD): only a building whose owner is allied with the
                // unit's house has its bib passed over.
                if bt.bib
                    && (!live.rules.ares() || mover.is_ally_of(live, b.owner()))
                    && live.occupancy.first_building_on_layer(
                        (p.0 as u16).wrapping_add(1),
                        p.1 as u16,
                        MovementLayer::Ground,
                    ) != Some(blocker_id)
                {
                    continue;
                }
            }
        }
        //51C553..51C573: an Enter mover tethered to its NavCom enters past
        //the alliance arms. Only a warped-out NavCom gets here (51C2D9 skips
        //51C37D, which ends the walk for any other).
        if infantry
            && mission == Some(MissionType::Enter)
            && mover.object_target_is(blocker_id)
            && tethered
        {
            return Ok(0);
        }
        if b.category() == EntityCategory::Structure && allied {
            return Ok(7);
        }
        //73F823..844: this exact Unit target is admitted immediately. Other
        //transport capacity/radio requirements belong to the order/PerCell
        //producers; there is no extra gate in this admission arm.
        if !infantry
            && mission == Some(MissionType::Enter)
            && b.category() == EntityCategory::Unit
            && mover.object_target_is(blocker_id)
        {
            return Ok(0);
        }
        //73F84A..73F85F: a Unit escort refuses the cell of whatever its
        //ArchiveTarget names, with no class test (Infantry's arm is above).
        if !infantry
            && mission == Some(MissionType::AreaGuard)
            && archive_target_entity == Some(blocker_id)
        {
            return Ok(7);
        }
        //Infantry51C579..58D's occupant-list alliance override is local to
        //this gate. Earlier Building/wall checks and the later raw-owner
        //query use actual House alliances, including during crew escape.
        let allied = allied
            || (infantry && object_placement_scope_active(live.object_placement_scope_depth));
        if !allied {
            if b.fully_cloaked() {
                entry_result = entry_result.max(1);
                continue;
            }
            if !infantry
                && crusher
                && bump_crush::can_crush(capability, b.crush(), |owner| {
                    mover.allied_with(live, owner)
                })
            {
                crush_latch = true;
                continue;
            }
            //73FB71..73FB90: an unarmed Unit refuses here unless it is
            //IsTrain= (+0xC94); a train goes on to the object's kind.
            if if infantry {
                mover.weapon_damage(live) <= 0
            } else {
                mover.primary().is_none() && !obj.is_train
            } {
                return Ok(7);
            }
            if structure_bt.is_some_and(|bt| bt.bridge_repair_hut) {
                return Ok(7);
            }
            if infantry {
                if b.category() == EntityCategory::Infantry {
                    if b.disguised()
                        && let Some(blocker) = live.entities.get_slot(blocker_slot)
                        && infantry_disguised_to(live, blocker, mover_owner)?
                    {
                        //51C61F is an assignment, not a boolean soft latch.
                        entry_result = 6;
                    }
                } else {
                    entry_result = entry_result.max(5);
                }
            } else {
                entry_result = entry_result.max(5);
            }
        } else if !infantry {
            //73F865..8C0: Foot NavCom, body turn, then active IsMoving.
            if b.nav_com() || b.rotating() || b.moving() == Some(true) {
                if head_on(mover, &b) {
                    return Ok(7);
                }
                if (b.foot_occupation() && b.category() != EntityCategory::Infantry)
                    || b.occupant_slot_a4()
                {
                    entry_result = entry_result.max(2);
                }
            } else {
                entry_result = entry_result.max(6);
            }
        } else {
            match b.category() {
                EntityCategory::Aircraft | EntityCategory::Structure => return Ok(7),
                EntityCategory::Unit => {
                    if b.moving() != Some(true) && !b.nav_com() {
                        entry_result = entry_result.max(6);
                    } else if b.foot_occupation() || b.occupant_slot_a4() {
                        entry_result = entry_result.max(2);
                    }
                }
                EntityCategory::Infantry => {
                    if b.moving() != Some(true) {
                        stationary_infantry = stationary_infantry.wrapping_add(1);
                    }
                }
            }
        }
    }
    if layer == MovementLayer::Ground
        && (!infantry || !tethered)
        && !target.row_nonzero(live, obj.speed_type)?
    {
        return Ok(7);
    }
    if infantry {
        if entry_result == 0 && vehicle_occupied {
            //51C7DF..7F7 returns2 before owner/full-subcell tests.
            return Ok(2);
        }
        if let Some(owner) = owner {
            if mover.allied_with(live, owner) {
                if bits & 0x1c == 0x1c && entry_result < 2 {
                    entry_result = if stationary_infantry == 3 { 6 } else { 2 };
                }
            } else {
                if mover.weapon_damage(live) <= 0 {
                    return Ok(7);
                }
                entry_result = entry_result.max(5);
            }
        }
        Ok(if entry_result == 0 && bits & 0x1c == 0x1c {
            7
        } else {
            entry_result
        })
    } else {
        Ok(unit_post_walk_tail(
            live,
            mover,
            p,
            UnitWalk {
                running_code: entry_result,
                crush_latch,
                bits,
                vehicle_occupied,
                owner,
            },
        ))
    }
}

/// Unit-only building entry branch that may reach the row helper. Infantry's
/// Can_Enter_Cell has neither the radio/contact nor the UnitRepair/Bunker
/// NumberImpassableRows branch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VehicleBuildingEntryBranch {
    /// Contact-vector branch. The caller must supply whether this mover has
    /// RadioClass contact with the checked building.
    RadioContact { mover_has_contact: bool },
    /// UnitRepair/Bunker branch. This branch is gated by the checked building's
    /// type flags, not by RadioClass contact.
    UnitRepairOrBunker,
}

/// Decision for a checked building occupant in UnitClass-style cell entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BuildingOccupantEntryDecision {
    /// Keep the checked building in the ordinary blocker classification path.
    KeepBlocker,
    /// Skip this building occupant and continue scanning later occupants in the
    /// cell's object list.
    SkipBlocker,
}

/// Explicit live facts needed by the UnitClass building row-helper decision.
///
/// Caller responsibilities:
/// - `candidate_building_id` must be the result of a live
///   Look_up_building_in_cell-style lookup for the candidate cell.
/// - `checked_building_id` and type/runtime flags must describe the building
///   occupant currently being inspected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LiveVehicleBuildingEntry {
    branch: VehicleBuildingEntryBranch,
    checked_building_id: u64,
    candidate_building_id: Option<u64>,
    candidate_x: u16,
    building_origin_x: u16,
    number_impassable_rows: i32,
    is_unit_repair: bool,
    is_bunker: bool,
    bunker_occupied: bool,
}

/// Decide whether a Unit's Can_Enter_Cell skips a building occupant.
///
/// This models `FUN_00458A00` at its two UnitClass::Can_Enter_Cell callsites:
/// radio/contact and UnitRepair/Bunker. A `KeepBlocker` result means the caller
/// should continue with the existing Can_Enter_Cell return-code classification;
/// `SkipBlocker` means only this building occupant is ignored.
fn decide_live_vehicle_building_entry(
    input: LiveVehicleBuildingEntry,
) -> BuildingOccupantEntryDecision {
    let branch_active = match input.branch {
        VehicleBuildingEntryBranch::RadioContact { mover_has_contact } => mover_has_contact,
        VehicleBuildingEntryBranch::UnitRepairOrBunker => input.is_unit_repair || input.is_bunker,
    };
    if !branch_active {
        return BuildingOccupantEntryDecision::KeepBlocker;
    }

    if input.candidate_building_id != Some(input.checked_building_id) {
        //458A00 returns false on identity mismatch. The radio caller73F5A2
        //skips then; UnitRepair/Bunker73F761 has a separate equality gate.
        return match input.branch {
            VehicleBuildingEntryBranch::RadioContact { .. } => {
                BuildingOccupantEntryDecision::SkipBlocker
            }
            VehicleBuildingEntryBranch::UnitRepairOrBunker => {
                BuildingOccupantEntryDecision::KeepBlocker
            }
        };
    }
    if input.number_impassable_rows == -1 {
        return BuildingOccupantEntryDecision::KeepBlocker;
    }
    if input.is_bunker && input.bunker_occupied {
        return BuildingOccupantEntryDecision::KeepBlocker;
    }

    let first_clear_x = i32::from(input.building_origin_x) + input.number_impassable_rows;
    if i32::from(input.candidate_x) >= first_clear_x {
        BuildingOccupantEntryDecision::SkipBlocker
    } else {
        BuildingOccupantEntryDecision::KeepBlocker
    }
}

/// What `UnitClass::Can_Enter_Cell`'s object walk leaves for its
/// continuation at `0x0073FC24`.
struct UnitWalk {
    /// The running code (EBP).
    running_code: u8,
    /// A crushable enemy met in the walk (`[ESP+0x17]`).
    crush_latch: bool,
    /// The selected plane's raw occupation byte (`[ESP+0x14]`), its vehicle
    /// latch (`[ESP+0x15]`) and raw owner (`[ESP+0x1C]`, -1 as `None`).
    bits: u8,
    vehicle_occupied: bool,
    owner: Option<InternedId>,
}

/// `UnitClass::Can_Enter_Cell` after the object walk and land row
/// (`0x0073FC24..0x0073FD43`), at the cell `p`:
/// - A nonzero running code wins.
/// - After a crush latch (`0x0073FCF6`), a clear vehicle latch admits.
///   Otherwise the first GROUND Unit decides, even when the walk read the
///   deck (`GetUnit(false) @ 0x0047EBA0`), through `IsCrushableBy`
///   (`0x005F6CD0`, called at `0x0073FD17`): 0 when it is crushable, 2 when
///   it is not or there is none.
/// - Without one, a raw byte with nothing in `0x3F` admits. The vehicle latch
///   or an allied raw owner (`0x004F9A10`) answers 2, a crusher 0, and
///   `IsTrain=` 5 (`0x0073FC91`). Otherwise weapon slot 0 decides: 5 for an
///   `AG=` projectile, else 7, also with no weapon.
///
/// Native controls: `tools/spatial_oracle/cell_entry_crush_tail` enters at
/// `0x0073FC24` with a crush latch.
fn unit_post_walk_tail(
    live: &EntryReadContext<'_>,
    mover: &EntryMover<'_>,
    p: (i16, i16),
    walk: UnitWalk,
) -> u8 {
    if walk.running_code != 0 {
        return walk.running_code;
    }
    if walk.crush_latch {
        let first_unit_is_crushable = || {
            live.occupancy
                .first_category_on_layer(
                    p.0 as u16,
                    p.1 as u16,
                    MovementLayer::Ground,
                    EntityCategory::Unit,
                    live.entities,
                )
                .and_then(|id| live.blocker(id, None))
                .is_some_and(|(_, unit)| {
                    // The caller's latch stands for the Crusher test.
                    bump_crush::object_is_crushable_by(
                        mover.obj.omni_crusher,
                        unit.crush(),
                        |owner| mover.allied_with(live, owner),
                    )
                })
        };
        return if !walk.vehicle_occupied || first_unit_is_crushable() {
            0
        } else {
            2
        };
    }
    if walk.bits & 0x3f == 0 {
        return 0;
    }
    if walk.vehicle_occupied
        || walk
            .owner
            .is_some_and(|owner| mover.allied_with(live, owner))
    {
        return 2;
    }
    //73FC6C..73FC8B: Crusher= (+0xD28) or the veteran Crusher ability.
    if mover.crusher {
        return 0;
    }
    if mover.obj.is_train {
        return 5;
    }
    if mover
        .primary()
        .and_then(|w| live.rules.weapon_projectile(w))
        .is_some_and(|p| p.ag)
    {
        5
    } else {
        7
    }
}

/// `AircraftClass::Can_Enter_Cell` (`0x004196B0`) as an object's own +1AC
/// inside the repair/damage occupant pass. The answer is the one owner's,
/// [`Simulation::aircraft_can_enter_cell`]; the pass itself ignores it (an
/// Aircraft's kind 2 always takes the first pass's damage at `0x00487A3B`,
/// and the neighbour pass admits only Foot objects), so only the read's
/// effects matter here. Canonical lookups reproduce the shared-dummy stamps.
/// The remaining unproved locomotor precondition refuses with an error:
/// - Fly, Jumpjet, Rocket and Teleport have the constant-false `+A0`
///   (`0x004B6630`) the neighbour pass relies on; other families are
///   unproved. See LIVE_REPAIR_AIRCRAFT_RECEIVER.md and
///   locomotor_at_coord.json.
///
/// The Team arm (`0x004196BC..0x004196DE`) uses the shared Team6EC300
/// waypoint owner before the other Aircraft admission gates.
fn aircraft_entry(
    live: &EntryReadContext<'_>,
    entity: &GameEntity,
    cell: Cell,
) -> Result<u8, String> {
    if entity.locomotor.as_ref().is_none_or(|l| {
        !matches!(
            l.active_kind(),
            LocomotorKind::Fly
                | LocomotorKind::Jumpjet
                | LocomotorKind::Rocket
                | LocomotorKind::Teleport
        )
    }) {
        return Err("repair Aircraft requires a proved constant-false AtCoord family".into());
    }
    Ok(aircraft_can_enter_cell(
        live.playfield_bounds,
        live.entities,
        live.session,
        live.fog,
        live.teams,
        live.terrain,
        entity.stable_id(),
        cell,
    ))
}

fn terrain_impassable(
    live: &EntryReadContext<'_>,
    object: CellObjectMember,
    cell: Cell,
) -> Result<bool, String> {
    let CellObjectMember::Terrain(id) = object else {
        unreachable!()
    };
    let terrain = live
        .terrain_objects
        .objects()
        .get(&id)
        .ok_or("repair retired Terrain")?;
    let ty = live
        .rules
        .terrain_object_type_case_insensitive(live.interner.resolve(terrain.type_ref()))
        .ok_or("repair missing TerrainType")?;
    // TerrainClass::Can_Enter_Cell @ 0x0071C4D0: the first foundation cell
    // that is not clear for a typeless, houseless build refuses (7).
    let p = live.coord(cell);
    let speed = if ty.water_bound {
        SpeedType::Float
    } else {
        SpeedType::Track
    };
    for offset in ty
        .occupied_cell_offsets()
        .map_err(|error| error.to_string())?
    {
        let selected = live
            .terrain()
            .native_cell_identity((p.0.wrapping_add(offset.0), p.1.wrapping_add(offset.1)));
        if !crate::sim::build_site::is_clear_to_build(
            live.playfield_bounds,
            live.object_placement_scope_depth,
            live.occupancy,
            live.raw_occupation,
            live.entities,
            live.interner,
            live.terrain_objects,
            live.session,
            live.debug_tools,
            live.houses,
            live.terrain,
            live.overlays,
            live.rules,
            Some(live.rules.overlay_registry()),
            selected,
            Some(speed),
            None,
            None,
            None,
            None,
        ) {
            return Ok(true);
        }
    }
    Ok(false)
}
/// BuildingClass::Can_Enter_Cell @ 0x00449440: a marked building that can
/// undeploy tests the one cell, otherwise its type's CanPlaceAt from the
/// cell; either for the building's own house. `cells` is the query that
/// resolved `cell`; `None` is the simulation's own.
fn building_impassable(
    live: &EntryReadContext<'_>,
    e: &GameEntity,
    obj: &ObjectType,
    cell: Cell,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> Result<bool, String> {
    let admitted = if obj.undeploys_into.is_some()
        && live
            .entities
            .status(e.stable_id())
            .is_some_and(|status| status.cell_marked())
    {
        crate::sim::build_site::is_clear_to_build(
            live.playfield_bounds,
            live.object_placement_scope_depth,
            live.occupancy,
            live.raw_occupation,
            live.entities,
            live.interner,
            live.terrain_objects,
            live.session,
            live.debug_tools,
            live.houses,
            live.terrain,
            live.overlays,
            live.rules,
            Some(live.rules.overlay_registry()),
            cell,
            crate::sim::build_site::building_speed_type(obj),
            Some(obj),
            Some(e.owner()),
            cells,
            None,
        )
    } else {
        let origin = cells.map_or_else(|| live.coord(cell), |cells| cells.coord(cell));
        crate::sim::build_site::can_place_building_at(
            live.playfield_bounds,
            live.object_placement_scope_depth,
            live.occupancy,
            live.raw_occupation,
            live.entities,
            live.interner,
            live.terrain_objects,
            live.session,
            live.debug_tools,
            live.houses,
            live.terrain,
            live.overlays,
            live.rules,
            Some(live.rules.overlay_registry()),
            obj,
            origin,
            Some(e.owner()),
            cells,
            None,
        )
    };
    Ok(!admitted)
}

#[cfg(all(test, tests_sim_world_c_o))]
mod tests {
    use super::*;

    fn impassable(
        live: &EntryReadContext<'_>,
        object: CellObjectMember,
        cell: Cell,
    ) -> Result<bool, String> {
        classify_entry(
            live,
            object,
            cell,
            crate::sim::movement::infantry_entry::InfantryEntryArgs::REPAIR,
        )
        .map(|code| code == 7)
    }

    #[test]
    fn live_crate_entry_combines_vehicle_policy_with_infantry_and_house_checks() {
        use crate::rules::rule_policy::AuthoredCratePolicy;
        use crate::sim::{house_state::HouseState, scenario_session::ScenarioGameMode};

        let (mut sim, rules, _) = crate::sim::world::entry_test_fixture::fixture_with_rules(
            "[VehicleTypes]\n0=TRUCK\n[TRUCK]\nStrength=100\nSpeedType=Wheel\n\
             Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n[O37]\nCrate=yes\n",
        );
        let owner = sim.intern("Americans");
        sim.houses
            .register(HouseState::new(owner, 0, Some(owner), false, 0, 10));
        let truck = sim
            .spawn_object("TRUCK", "Americans", 15, 15, 0, &rules)
            .unwrap();
        let infantry = sim
            .spawn_object("ENGINEER", "Americans", 15, 16, 0, &rules)
            .unwrap();
        sim.map
            .overlay_grid
            .as_mut()
            .unwrap()
            .place_overlay(16, 15, 37, u8::MAX);
        let cell = sim
            .map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .native_cell_identity((16, 15));
        let probe = |sim: &Simulation, id| {
            foot_can_enter(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities, &sim.substrate.slave_managers,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &sim.fog,
                &sim.house_alliances,
                &*sim.team_script_vm,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                &sim.ares_firestorm,
                id,
                cell,
                crate::sim::movement::infantry_entry::InfantryEntryArgs::REPAIR,
                &rules,
            )
        };

        sim.session
            .set_game_mode(ScenarioGameMode::from_game_mode(0));
        assert_eq!(probe(&sim, truck), Ok(7));
        let skirmish = ScenarioGameMode::from_game_mode(5);
        sim.session.set_game_mode(skirmish);
        assert_eq!(probe(&sim, truck), Ok(0));
        assert_eq!(probe(&sim, infantry), Ok(7));

        let policy = sim.session.rule_policy().with_uses_match_crates(false);
        assert_eq!(policy.crates(), AuthoredCratePolicy::Skip);
        crate::sim::world::sim_state_access::install_session_admission(
            &mut sim.session,
            &mut sim.mapgen_rng,
            skirmish,
            None,
            policy,
        );
        assert_eq!(probe(&sim, truck), Ok(7));
    }

    #[test]
    fn usable_area_admission_ignores_game_mode_and_nested_escape_restores_it() {
        let (mut sim, rules, _) = crate::sim::world::entry_test_fixture::fixture();
        let mut mover = GameEntity::test_default(90, "ENGINEER", "Americans", 15, 15);
        mover.set_owner_for_test(sim.intern("Americans"));
        mover.set_type_ref_for_test(sim.intern("ENGINEER"));
        mover.set_category_for_test(EntityCategory::Infantry);
        sim.substrate.entities.insert(mover);
        sim.substrate
            .entities
            .status_mut_for_test(90)
            .unwrap()
            .set_in_playfield_for_test(true);
        sim.playfield_bounds = Some(
            crate::map::playfield::PlayfieldBounds::from_normalized_local_size(16, 0, 0, 1, 1),
        );
        let cell = sim
            .map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .native_cell_identity((16, 15));
        let probe = |sim: &Simulation| {
            foot_entry_receiver(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities, &sim.substrate.slave_managers,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &sim.fog,
                &sim.house_alliances,
                &*sim.team_script_vm,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                &sim.ares_firestorm,
                90,
                &rules,
                None,
            )
            .unwrap()
            .can_enter(
                cell,
                crate::sim::movement::infantry_entry::InfantryEntryArgs::REPAIR,
            )
        };
        let rng_before = [
            sim.scenario_rng.logical_state(),
            sim.main_rng.logical_state(),
            sim.mapgen_rng.logical_state(),
        ];
        // Original51BF90 has no A8B238 read. Executed counter0/mode0/1
        // controls both return7 for this otherwise-clear unusable rim.
        let mode = sim.session.game_mode();
        for nonzero in [false, true] {
            sim.session.set_game_mode(
                crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(nonzero),
            );
            assert_eq!(
                probe(&sim),
                Ok(7),
                "mode {nonzero} cannot bypass Infantry51C13A..51C161"
            );
        }
        sim.session.set_game_mode(mode);
        sim.with_object_placement_scope(|sim| {
            assert_eq!(probe(sim), Ok(0));
            sim.with_object_placement_scope(|sim| assert_eq!(probe(sim), Ok(0)));
            assert_eq!(probe(sim), Ok(0), "nested return retains the outer bracket");
        });
        assert_eq!(
            probe(&sim),
            Ok(7),
            "outer return restores ordinary admission"
        );
        assert_eq!(
            [
                sim.scenario_rng.logical_state(),
                sim.main_rng.logical_state(),
                sim.mapgen_rng.logical_state(),
            ],
            rng_before,
        );
    }

    #[test]
    fn infantry_target_lookup_obeys_gates_and_retains_cell_identity() {
        let (mut sim, rules, _registry) = crate::sim::world::entry_test_fixture::fixture();
        let hut = sim
            .spawn_object("CABHUT", "Americans", 16, 15, 0, &rules)
            .unwrap();
        let infantry = sim
            .spawn_object("ENGINEER", "Americans", 15, 15, 0, &rules)
            .unwrap();
        // Supplied query coordinates isolate the effectful51C3B1 boundary.
        sim.substrate
            .entities
            .get_mut(hut)
            .unwrap()
            .position
            .set_rx_for_test(60);
        sim.substrate
            .entities
            .get_mut(hut)
            .unwrap()
            .position
            .set_ry_for_test(60);
        let probe = |sim: &mut Simulation| {
            let live = EntryReadContext {
                playfield_bounds: sim.playfield_bounds(),
                object_placement_scope_depth: sim.object_placement_scope_depth(),
                occupancy: &sim.substrate.occupancy,
                raw_occupation: &sim.substrate.raw_cell_occupation,
                entities: &sim.substrate.entities,
                slave_managers: &sim.substrate.slave_managers,
                interner: &sim.interner,
                terrain_objects: &sim.terrain_objects,
                session: &sim.session,
                debug_tools: &sim.debug_tools,
                fog: &sim.fog,
                alliances: &sim.house_alliances,
                teams: &*sim.team_script_vm,
                houses: &sim.houses,
                terrain: sim.map.resolved_terrain.as_ref(),
                overlays: sim.map.overlay_grid.as_ref(),
                ares_firestorm: &sim.ares_firestorm,
                rules: &rules,
                facts: None,
            };
            let mover = EntryMover::new(
                &live,
                sim.substrate.entities.slot_of(infantry).unwrap(),
                sim.substrate.entities.get(infantry).unwrap(),
                rules.object("ENGINEER").unwrap(),
            );
            infantry_target_admission(
                &live,
                &mover,
                hut,
                &live.blocker(hut, None).unwrap().1,
                live.terrain().native_cell_identity((16, 15)),
            )
            .unwrap()
                == InfantryTargetAdmission::DirectTarget
        };
        sim.map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .stamp_dummy_cell_requested_coord(7, 8);
        sim.substrate
            .mission_assign_exact(
                infantry,
                crate::sim::mission::MissionId::from_known(MissionType::Move),
                sim.session.binary_frame(),
            )
            .unwrap();
        assert!(!probe(&mut sim));
        assert_eq!(
            sim.map
                .resolved_terrain
                .as_ref()
                .unwrap()
                .dummy_cell_requested_coord(),
            (7, 8)
        );
        sim.substrate
            .mission_assign_exact(
                infantry,
                crate::sim::mission::MissionId::from_known(MissionType::Capture),
                sim.session.binary_frame(),
            )
            .unwrap();
        sim.substrate
            .entities
            .get_mut(infantry)
            .unwrap()
            .navigation
            .set_nav_com_for_test(Some(NavTargetRef::Object { id: hut }));
        assert!(probe(&mut sim));
        assert_eq!(
            sim.map
                .resolved_terrain
                .as_ref()
                .unwrap()
                .dummy_cell_requested_coord(),
            (7, 8),
            "exact object match precedes map lookup"
        );
        sim.substrate
            .entities
            .get_mut(infantry)
            .unwrap()
            .navigation
            .set_nav_com_for_test(Some(NavTargetRef::Cell { rx: 61, ry: 61 }));
        assert!(
            probe(&mut sim),
            "two absent coordinates denote the same retained native Dummy Cell"
        );
        assert_eq!(
            sim.map
                .resolved_terrain
                .as_ref()
                .unwrap()
                .dummy_cell_requested_coord(),
            (60, 60)
        );
        sim.substrate
            .entities
            .get_mut(infantry)
            .unwrap()
            .navigation
            .set_nav_com_for_test(None);
        sim.substrate
            .entities
            .attack_target_mut_for_test(infantry)
            .unwrap()
            .set_for_test(Some(crate::sim::combat::TargetKind::Entity(hut)));
        sim.map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .stamp_dummy_cell_requested_coord(7, 8);
        assert!(probe(&mut sim));
        assert_eq!(
            sim.map
                .resolved_terrain
                .as_ref()
                .unwrap()
                .dummy_cell_requested_coord(),
            (60, 60),
            "attack target is checked after the map lookup"
        );
    }

    #[test]
    fn slave_deposit_skip_keeps_later_building_refusal_and_raw_history() {
        let (mut sim, rules, _registry) = crate::sim::world::entry_test_fixture::fixture();
        let hut = sim
            .spawn_object("CABHUT", "Americans", 16, 15, 0, &rules)
            .unwrap();
        let slave = sim
            .spawn_object("ENGINEER", "Americans", 15, 15, 0, &rules)
            .unwrap();
        sim.substrate
            .entities
            .get_mut(slave)
            .unwrap()
            .set_slave_for_test(crate::sim::slave_manager::SlaveLink::for_test(
                Some(hut),
                Vec::new(),
            ));
        let slav = sim.intern("SLAV");
        let manager = |slaves: &[u64]| {
            Box::new(crate::sim::slave_manager::SlaveManager::new(
                slav,
                slaves.iter().copied().map(Some),
                0,
                0,
                0,
            ))
        };
        sim.substrate
            .install_slave_manager_record(hut, *manager(&[slave]));
        sim.substrate.raw_cell_occupation.mark_ground(16, 15, 0x20);
        let cell = sim
            .map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .native_cell_identity((16, 15));
        let probe = |sim: &mut Simulation| {
            let live = EntryReadContext {
                playfield_bounds: sim.playfield_bounds(),
                object_placement_scope_depth: sim.object_placement_scope_depth(),
                occupancy: &sim.substrate.occupancy,
                raw_occupation: &sim.substrate.raw_cell_occupation,
                entities: &sim.substrate.entities,
                slave_managers: &sim.substrate.slave_managers,
                interner: &sim.interner,
                terrain_objects: &sim.terrain_objects,
                session: &sim.session,
                debug_tools: &sim.debug_tools,
                fog: &sim.fog,
                alliances: &sim.house_alliances,
                teams: &*sim.team_script_vm,
                houses: &sim.houses,
                terrain: sim.map.resolved_terrain.as_ref(),
                overlays: sim.map.overlay_grid.as_ref(),
                ares_firestorm: &sim.ares_firestorm,
                rules: &rules,
                facts: None,
            };
            impassable(&live, CellObjectMember::Entity(slave), cell).unwrap()
        };
        assert!(
            !probe(&mut sim),
            "master membership admits this deposit cell"
        );
        assert_ne!(
            sim.substrate.raw_cell_occupation.ground_bits(16, 15) & 0x20,
            0,
            "receiver clears only a local latch"
        );
        sim.substrate
            .install_slave_manager_record(hut, *manager(&[]));
        assert!(probe(&mut sim), "empty manager cannot skip the blocker");
        sim.substrate
            .install_slave_manager_record(hut, *manager(&[slave]));
        // Supplied overlapping Building list tests native continuation, not
        // ordinary construction legality or a retail repair footprint scene.
        let mut later = GameEntity::test_default_of_category(
            100,
            "CABHUT",
            "Americans",
            16,
            15,
            EntityCategory::Structure,
        );
        later.set_owner_for_test(sim.intern("Americans"));
        later.set_type_ref_for_test(sim.intern("CABHUT"));
        sim.substrate.entities.insert(later);
        sim.substrate.occupancy.add(
            16,
            15,
            100,
            MovementLayer::Ground,
            None,
            crate::sim::occupancy::CellListInsertion::AppendBuilding,
        );
        assert!(
            probe(&mut sim),
            "true6B0880 continues into the later hard blocker"
        );
    }

    /// The escort arms of Can_Enter_Cell: Infantry `0x0051C41C..0x0051C43E`
    /// refuses (7) the cell of the Unit its AreaGuard ArchiveTarget names,
    /// where the allied-Unit arm waits (6); Unit `0x0073F84A..0x0073F85F`
    /// refuses an ArchiveTarget of any class. Get_Mission (vt+0x184,
    /// `0x005B3040`) answers the queued mission while none is current.
    #[test]
    fn an_escort_refuses_the_cell_of_what_it_guards() {
        use crate::sim::combat::TargetKind;
        use crate::sim::mission::MissionId;
        use crate::sim::mission::state::MissionTestFixture;
        const RULES: &str = "[InfantryTypes]\n2=ESCORT\n\
             [ESCORT]\nSpeedType=Foot\nStrength=100\n\
             Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
             [VehicleTypes]\n0=TRUCK\n\
             [TRUCK]\nSpeedType=Wheel\nStrength=100\n\
             Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n";
        let (mut sim, rules, _registry) =
            crate::sim::world::entry_test_fixture::fixture_with_rules(RULES);
        let spawn = |sim: &mut Simulation, name: &str, at: (u16, u16)| {
            sim.spawn_object(name, "Americans", at.0, at.1, 0, &rules)
                .unwrap()
        };
        let truck = spawn(&mut sim, "TRUCK", (16, 15));
        let walker = spawn(&mut sim, "ENGINEER", (17, 15));
        let escort = spawn(&mut sim, "ESCORT", (15, 15));
        let engineer = spawn(&mut sim, "ENGINEER", (17, 14));
        let convoy = spawn(&mut sim, "TRUCK", (17, 16));
        let frame = sim.session.binary_frame();
        let probe = |sim: &Simulation, mover: u64, at: (i16, i16)| {
            let cell = sim
                .map
                .resolved_terrain
                .as_ref()
                .unwrap()
                .native_cell_identity(at);
            foot_can_enter(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities, &sim.substrate.slave_managers,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &sim.fog,
                &sim.house_alliances,
                &*sim.team_script_vm,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                &sim.ares_firestorm,
                mover,
                cell,
                crate::sim::movement::infantry_entry::InfantryEntryArgs::REPAIR,
                &rules,
            )
            .unwrap()
        };
        // As the guard order leaves it: mission, ArchiveTarget and NavCom.
        let order = |sim: &mut Simulation,
                     mover: u64,
                     current: MissionType,
                     queued: Option<MissionType>,
                     target: Option<u64>| {
            let (entity, mission) = sim.substrate.entities.get_mut_with_mission(mover).unwrap();
            mission.apply_test_fixture(MissionTestFixture {
                current: queued.map_or(MissionId::from_known(current), |_| MissionId::NONE),
                suspended: MissionId::NONE,
                queued: queued.map_or(MissionId::NONE, MissionId::from_known),
                movement_bypass_latch: 0,
                handler_state: 0,
                mission_start_frame: frame,
                ai_counter: 0,
                dispatch_timer: crate::sim::mission::MissionDispatchTimer::at_frame(frame),
            });
            entity.set_archive_target(target.map(TargetKind::Entity));
            entity
                .navigation
                .set_nav_com_for_test(target.map(|id| NavTargetRef::Object { id }));
        };

        // Infantry: the allied stationary Unit waits; the escort refuses it.
        order(&mut sim, escort, MissionType::Guard, None, Some(truck));
        assert_eq!(probe(&sim, escort, (16, 15)), 6, "Guard does not escort");
        order(&mut sim, escort, MissionType::AreaGuard, None, None);
        assert_eq!(probe(&sim, escort, (16, 15)), 6, "no ArchiveTarget");
        order(&mut sim, escort, MissionType::AreaGuard, None, Some(truck));
        assert_eq!(probe(&sim, escort, (16, 15)), 7);
        order(
            &mut sim,
            escort,
            MissionType::Guard,
            Some(MissionType::AreaGuard),
            Some(truck),
        );
        assert_eq!(probe(&sim, escort, (16, 15)), 7, "the queued AreaGuard");
        // Only a Unit: guarding an infantryman leaves his cell's answer.
        order(&mut sim, escort, MissionType::AreaGuard, None, None);
        let beside = probe(&sim, escort, (17, 15));
        order(&mut sim, escort, MissionType::AreaGuard, None, Some(walker));
        assert_eq!(probe(&sim, escort, (17, 15)), beside);

        // An Engineer's NavCom target is admitted earlier (0x0051C37D), and
        // target admission reads the queue too (0x0051C2E6).
        order(
            &mut sim,
            engineer,
            MissionType::AreaGuard,
            None,
            Some(truck),
        );
        assert_eq!(probe(&sim, engineer, (16, 15)), 0);
        order(
            &mut sim,
            engineer,
            MissionType::Guard,
            Some(MissionType::Enter),
            Some(truck),
        );
        assert_eq!(probe(&sim, engineer, (16, 15)), 0, "the queued Enter");

        // Unit: any class.
        order(&mut sim, convoy, MissionType::Guard, None, Some(truck));
        assert_eq!(probe(&sim, convoy, (16, 15)), 6, "Guard does not escort");
        order(&mut sim, convoy, MissionType::AreaGuard, None, Some(truck));
        assert_eq!(probe(&sim, convoy, (16, 15)), 7);
        order(&mut sim, convoy, MissionType::Guard, None, Some(walker));
        assert_ne!(probe(&sim, convoy, (17, 15)), 7);
        order(&mut sim, convoy, MissionType::AreaGuard, None, Some(walker));
        assert_eq!(probe(&sim, convoy, (17, 15)), 7);
    }
}

/// Entry answers read from a whole world, for tests above this crate.
#[cfg(any(test, feature = "test-support"))]
impl Simulation {
    fn entry_read_context_for_test<'a>(
        &'a self,
        rules: &'a RuleSet,
        facts: Option<&'a EntryFacts>,
    ) -> EntryReadContext<'a> {
        EntryReadContext {
            playfield_bounds: self.playfield_bounds(),
            object_placement_scope_depth: self.object_placement_scope_depth(),
            occupancy: self.occupancy(),
            raw_occupation: self.raw_cell_occupation(),
            entities: self.entities(),
            slave_managers: self.slave_managers(),
            interner: self.interner(),
            terrain_objects: self.terrain_objects(),
            session: self.session(),
            debug_tools: self.debug_tools(),
            fog: self.fog(),
            alliances: self.house_alliances(),
            teams: self.team_script_vm(),
            houses: self.houses(),
            terrain: self.resolved_terrain(),
            overlays: self.overlay_grid(),
            ares_firestorm: self.ares_firestorm(),
            rules,
            facts,
        }
    }

    /// [`aircraft_entry`] for `entity`, which need not be in the world.
    pub fn aircraft_entry_for_test(
        &self,
        entity: &GameEntity,
        cell: Cell,
        rules: &RuleSet,
    ) -> Result<u8, String> {
        aircraft_entry(&self.entry_read_context_for_test(rules, None), entity, cell)
    }

    /// [`aircraft_can_enter_cell`] for object `id`.
    pub fn aircraft_can_enter_cell_for_test(&self, id: u64, cell: Cell) -> u8 {
        aircraft_can_enter_cell(
            self.playfield_bounds(),
            self.entities(),
            self.session(),
            self.fog(),
            self.team_script_vm(),
            self.resolved_terrain(),
            id,
            cell,
        )
    }

    /// [`classify_entry`] asked of the world, or with `kept_facts` through a
    /// path search's kept facts ([`EntryFacts::fitted`]) read from it.
    pub fn classify_entry_for_test(
        &self,
        object: CellObjectMember,
        cell: Cell,
        args: crate::sim::movement::infantry_entry::InfantryEntryArgs,
        rules: &RuleSet,
        kept_facts: bool,
    ) -> Result<u8, String> {
        let kept = kept_facts.then(|| EntryFacts::fitted(self.entities(), self.resolved_terrain()));
        classify_entry(
            &self.entry_read_context_for_test(rules, kept.as_ref()),
            object,
            cell,
            args,
        )
    }
}

