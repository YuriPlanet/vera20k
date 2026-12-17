//! Retained native House spatial threat, distinct from damage AngerStruct scores.
//!
//! House509400 clears/rebuilds only at diplomacy boundaries; Cell481870 updates
//! incrementally at Techno lifecycle/Foot coarse-cell boundaries. Native reads
//! 56BCD0 and585F40 share this one persisted grid. No per-search census.
//! Evidence: original gamemd.exe bodies481870,4FA2E0,509400,56BC50,56BCD0,
//! 6F6AC0/6F6CA0,7014A0,70F670/70F6A0/70F6E0 and4D85D0.
//! Executed signed indices and wrapped nine-slot arithmetic:
//! tools/spatial_oracle/astar_threat_inputs.json, spatial controls.

use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use crate::sim::world::cell_grid;

/// Techno `+0x508`, the threat this object last published to its enemies'
/// spatial maps. The constructor leaves the dword unwritten
/// (`0x006F310C..0x006F311E`); `None` keeps that domain until the first
/// publication. Publishing stores the value ([`Self::publish`]: Unlimbo
/// `0x006F6ED2`, `AddCellThreat` `0x0070F689`, ChangeOwner `0x00701774`,
/// `UpdateThreatInCell` `0x0070F71B`) and withdrawing stores 0
/// ([`Self::withdraw`]: Limbo `0x006F6C2F`, `RemoveCellThreat` `0x0070F6C2`,
/// ChangeOwner `0x00701719`, `UpdateThreatInCell` `0x0070F706`). It is
/// independent of the current type and garrison threat and survives saves.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct SpatialThreat(Option<i32>);

impl SpatialThreat {
    /// The last published threat, or `None` before the first publication.
    pub(crate) const fn get(self) -> Option<i32> {
        self.0
    }

    /// Store the threat just added to the maps.
    pub(crate) fn publish(&mut self, value: i32) {
        self.0 = Some(value);
    }

    /// Store 0 after the threat is removed from the maps.
    pub(crate) fn withdraw(&mut self) {
        self.0 = Some(0);
    }
}

// One coarse cell covers four map cells; retain the native one-cell border.
// Large maps use the same kernel with a larger map-selected plane.
pub(crate) const THREAT_GRID_SIDE: i32 = 130;
const SIDE: i32 = THREAT_GRID_SIDE;
const LENGTH: usize = (SIDE * SIDE) as usize;
const SHIFTS: [u32; 9] = [2, 1, 2, 1, 0, 1, 2, 1, 2];

#[derive(Debug, Clone, serde::Serialize)]
#[serde(transparent)]
pub(crate) struct HouseSpatialThreat(Box<[i32]>);

impl Default for HouseSpatialThreat {
    fn default() -> Self {
        Self(vec![0; LENGTH].into_boxed_slice())
    }
}

impl<'de> serde::Deserialize<'de> for HouseSpatialThreat {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let values = <Vec<i32> as serde::Deserialize>::deserialize(deserializer)?;
        if crate::util::save_codec::layout::describing() {
            return Ok(Self::default());
        }
        if values.len() != LENGTH && values.len() != 258 * 258 {
            return Err(serde::de::Error::custom(format!(
                "House threat grid must contain {LENGTH} or 66564 dwords"
            )));
        }
        Ok(Self(values.into_boxed_slice()))
    }
}

/// Grid-independent parts of one `Adjust_Threat` publication, shared by every
/// receiver House for the same source cell.
#[derive(Clone, Copy)]
pub(crate) struct ThreatAdjustKernel {
    cell: (i16, i16),
    ares: bool,
    side: i32,
    base: i32,
    negative: bool,
    parts: [i32; 9],
}

impl ThreatAdjustKernel {
    fn new(
        grid: crate::map::cell_index::CellGrid,
        cell: (i16, i16),
        delta: i32,
        ares: bool,
    ) -> Self {
        let side = i32::from(grid.side()) / 4 + 2;
        let base = HouseSpatialThreat::caller_index(grid, cell, ares);
        // 4FA2E7 tests sign BEFORE NEG. MIN remains negative after wrapped NEG;
        // each SAR and ADD/SUB is signed32, followed by its own zero clamp.
        let magnitude = delta.wrapping_abs();
        let parts = SHIFTS.map(|shift| magnitude >> shift);
        Self {
            cell,
            ares,
            side,
            base,
            negative: delta < 0,
            parts,
        }
    }
}

#[inline(always)]
fn adjust_threat_slot(slot: &mut i32, part: i32, negative: bool) {
    let next = if negative {
        slot.wrapping_sub(part)
    } else {
        slot.wrapping_add(part)
    };
    *slot = next.max(0);
}

impl HouseSpatialThreat {
    fn grid(&self) -> crate::map::cell_index::CellGrid {
        if self.0.len() == LENGTH {
            crate::map::cell_index::CellGrid::Retail
        } else {
            crate::map::cell_index::CellGrid::Extended
        }
    }

    /// No grid at all: what a house holds in the presentation copy of the
    /// world, which never runs a tick or answers a threat query
    /// (`Simulation::presentation_copy`).
    pub(crate) fn none() -> Self {
        Self(Box::new([]))
    }

    pub(crate) fn configure(&mut self, grid: crate::map::cell_index::CellGrid) {
        let old_side = usize::from(self.grid().side()) / 4 + 2;
        let side = usize::from(grid.side()) / 4 + 2;
        if old_side == side {
            return;
        }
        let mut resized = vec![0; side * side];
        for y in 0..old_side.min(side) {
            for x in 0..old_side.min(side) {
                resized[y * side + x] = self.0[y * old_side + x];
            }
        }
        self.0 = resized.into_boxed_slice();
    }

    #[inline]
    pub(crate) fn index_for_grid(grid: crate::map::cell_index::CellGrid, cell: (i16, i16)) -> i32 {
        crate::sim::sim_geo::spatial_threat_index_for_grid(grid, cell)
    }

    /// The padded index `0x0056BC50` answers its callers: Cell UpdateThreat
    /// (`0x00481884`), Foot PerCellProcess (`0x004D8657`, `0x004D8664`) and
    /// House AI_BuildThreatMap (`0x005094BE`, `0x0050957C`). The readers
    /// `0x0056BCD0` and `0x00585F40` and the hierarchy seeds (`0x00581F90`,
    /// `0x00584550`) inline the stock arithmetic, [`Self::index_for_grid`].
    ///
    /// Ares 3.0 ThreatPosedEstimates_GetIndex `1005D4A0` (hook `0x0056BC54`)
    /// replaces the body for these callers only: -1 when either axis is
    /// outside `[0, 512)`, else `(130 * Y) / 4 + X / 4 + 131`, the row scaled
    /// before its division. Off every fourth row the writes then land away
    /// from the slot the inline readers read for that cell. VERA-only: the
    /// large-map grid takes its own side and stride for Ares's 512 and 130.
    ///
    /// `ares` is the caller's `rules.ares_form()`; the grid holds no rules.
    fn caller_index(grid: crate::map::cell_index::CellGrid, cell: (i16, i16), ares: bool) -> i32 {
        if ares {
            let side = i32::from(grid.side());
            let stride = side / 4 + 2;
            let (x, y) = (i32::from(cell.0), i32::from(cell.1));
            if !(0..side).contains(&x) || !(0..side).contains(&y) {
                return -1;
            }
            stride * y / 4 + x / 4 + stride + 1
        } else {
            Self::index_for_grid(grid, cell)
        }
    }

    pub(super) fn values(&self) -> &[i32] {
        &self.0
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn index(cell: (i16, i16)) -> i32 {
        // 56BC50 writer includes the 131-dword padding. 56BCD0's +59F0 base
        // is exactly +57E4 +131*4. Hierarchy581F90/584550/585F40 uses the
        // same signed packed-cell mapping; all consumers share this owner.
        // Rust signed division truncates toward zero.
        Self::index_for_grid(crate::map::cell_index::CellGrid::Retail, cell)
    }

    pub(super) fn at(&self, cell: (i16, i16)) -> Result<i32, String> {
        let index = Self::index_for_grid(self.grid(), cell);
        self.at_padded_index(index)
    }

    pub(super) fn at_padded_index(&self, index: i32) -> Result<i32, String> {
        usize::try_from(index)
            .ok()
            .and_then(|index| self.0.get(index))
            .copied()
            .ok_or_else(|| {
                format!("native House threat lookup outside retained grid at padded index {index}")
            })
    }

    pub(super) fn clear(&mut self) {
        self.0.fill(0);
    }

    /// The nine-slot kernel both `0x0056BC50` callers that write apply: Cell
    /// UpdateThreat through `HouseClass::Adjust_Threat @ 0x004FA2E0`, and
    /// AI_BuildThreatMap inline (`0x0050954B`, `0x0050959A`).
    ///
    /// A kernel with any slot outside the grid is skipped whole, in every
    /// game. Natively `0x004FA31B` and the inline kernel write
    /// `House+0x57E4 + 4 * slot` unchecked, past the grid into other House
    /// fields. Ares 3.0 HouseClass_SetThreat_Bounds `1005CC10` (hook
    /// `0x004FA2E0`) skips Adjust_Threat for the -1 index its GetIndex gives
    /// an off-map cell. VERA-only: the stock index, the rebuild's inline
    /// kernel and Ares's rows past 508, whose scaled index runs off the
    /// grid, are skipped too. A crash guard, not a rule change: a normal
    /// game never reaches it.
    pub(super) fn adjust(&mut self, cell: (i16, i16), delta: i32, ares: bool) {
        let kernel = ThreatAdjustKernel::new(self.grid(), cell, delta, ares);
        self.apply_kernel(&kernel);
    }

    /// Apply a precomputed publication to this House's grid. A grid whose
    /// retained size differs from the Houses grid recomputes its own side.
    pub(crate) fn apply_kernel(&mut self, kernel: &ThreatAdjustKernel) {
        let expected_side = kernel.side as usize;
        let (base, side) = if self.0.len() == expected_side * expected_side {
            (kernel.base, kernel.side)
        } else {
            let grid = self.grid();
            (
                HouseSpatialThreat::caller_index(grid, kernel.cell, kernel.ares),
                i32::from(grid.side()) / 4 + 2,
            )
        };
        // Validate every slot before the first write, so a skipped kernel
        // leaves the grid as it was.
        let first = base - (side + 1);
        let last = base + (side + 1);
        if first < 0 || last >= self.0.len() as i32 {
            return;
        }
        let base = base as usize;
        let side = side as usize;
        let negative = kernel.negative;
        let parts = kernel.parts;
        adjust_threat_slot(&mut self.0[base - side - 1], parts[0], negative);
        adjust_threat_slot(&mut self.0[base - side], parts[1], negative);
        adjust_threat_slot(&mut self.0[base - side + 1], parts[2], negative);
        adjust_threat_slot(&mut self.0[base - 1], parts[3], negative);
        adjust_threat_slot(&mut self.0[base], parts[4], negative);
        adjust_threat_slot(&mut self.0[base + 1], parts[5], negative);
        adjust_threat_slot(&mut self.0[base + side - 1], parts[6], negative);
        adjust_threat_slot(&mut self.0[base + side], parts[7], negative);
        adjust_threat_slot(&mut self.0[base + side + 1], parts[8], negative);
    }
}

/// 56BCD0: resolve the Cell through the canonical fixed-stride/dummy owner
/// before reading that Cell's retained signed coordinate and the House map.
pub fn house_threat_at_cell(
    houses: &Houses,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    owner: InternedId,
    coord: (i16, i16),
) -> Result<i32, String> {
    let terrain = resolved_terrain.ok_or("House threat lookup requires map cells")?;
    let coord = terrain.native_cell_coord(terrain.native_cell_identity(coord));
    houses
        .get(&owner)
        .ok_or("House threat lookup requires a live House")?
        .spatial_threat_at(coord)
}

fn spatial_threat_current_cell(
    entities: &EntityStore,
    resolved_terrain_grid: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> Option<(i16, i16)> {
    let actor = entities.get(id)?;
    let terrain = terrain.or(resolved_terrain_grid)?;
    let coord = (actor.position.rx() as i16, actor.position.ry() as i16);
    Some(terrain.native_cell_coord(terrain.native_cell_identity(coord)))
}

fn live_spatial_threat(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) -> Option<i32> {
    let actor = entities.get(id)?;
    let object =
        interner.object_type_in_category(actor.type_ref(), actor.category().into(), rules)?;
    Some(crate::sim::combat::live_threat_posed(
        actor,
        Some(object),
        entities,
        rules,
        interner,
    ))
}

impl Simulation {
    /// Cell481870: each receiver excludes the source House and its directional
    /// allies. Unlike509400's rebuild, this applies to every concrete class.
    /// Every other House takes the write, clamp included. The walk goes in
    /// id order, not the House array's (0x00A8022C); each House writes only
    /// its own grid, so the results are the same.
    fn cell_update_spatial_threat(
        interner: &StringInterner,
        house_alliances: &HouseAlliances,
        houses: &mut Houses,
        source: InternedId,
        cell: (i16, i16),
        delta: i32,
        ares: bool,
    ) {
        // Each receiver asks its own IsAlliedWith(source): the index overload
        // 0x004F9A10, called at 0x004818B7.
        let kernel = ThreatAdjustKernel::new(houses.cell_grid(), cell, delta, ares);
        let friendly = house_alliances.allied_to(interner, source);
        for (&owner, house) in &mut *houses {
            if friendly(owner) {
                continue;
            }
            house.adjust_spatial_threat_with_kernel(&kernel);
        }
    }
}

fn add_spatial_threat_at(
    entities: &mut EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    id: u64,
    cell: (i16, i16),
    rules: &RuleSet,
) {
    let Some(value) = live_spatial_threat(&*entities, interner, id, rules) else {
        return;
    };
    let owner = entities.get(id).unwrap().owner();
    entities
        .cached_spatial_threat_mut(id)
        .unwrap()
        .publish(value);
    Simulation::cell_update_spatial_threat(
        interner,
        alliances,
        &mut *houses,
        owner,
        cell,
        value,
        rules.ares_form(),
    );
}

impl Simulation {
    fn remove_spatial_threat_at(
        interner: &StringInterner,
        house_alliances: &HouseAlliances,
        substrate: &mut ObjectSubstrate,
        houses: &mut Houses,
        id: u64,
        cell: (i16, i16),
        ares: bool,
    ) {
        let owner = substrate.entities.get(id).unwrap().owner();
        let value = substrate
            .entities
            .cached_spatial_threat(id)
            .expect("required native Techno+508 read before an admitted threat publication");
        Self::cell_update_spatial_threat(
            interner,
            house_alliances,
            houses,
            owner,
            cell,
            value.wrapping_neg(),
            ares,
        );
        substrate
            .entities
            .cached_spatial_threat_mut(id)
            .unwrap()
            .withdraw();
    }
}

/// TechnoUnlimbo6F6EB7..6F6EDE, after successful Reveal and the alive gate,
/// before Foot Unlimbo discovery/neighbors. The caller carries the single
/// pre-sight-callback6F6D04 admission; this writer does not recheck alive.
/// Initially dead successful Reveal retains the constructor-uninitialized
/// cache. Missing objects and map-less fixtures have no current Cell.
pub(crate) fn spatial_threat_after_unlimbo(
    entities: &mut EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    resolved_terrain_grid: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) {
    if let Some(cell) = spatial_threat_current_cell(&*entities, resolved_terrain_grid, id, terrain)
    {
        add_spatial_threat_at(entities, interner, alliances, houses, id, cell, rules);
    }
}

/// TechnoLimbo6F6BDA..6F6C2F: guard on current positive live threat,
/// remove the retained value at Foot+55C (else current Cell), clear before
/// ObjectConceal. A failed Conceal must not roll these writes back.
pub(crate) fn spatial_threat_before_limbo(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    resolved_terrain_grid: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) {
    let Some((actor, status)) = substrate.entities.get_with_status(id) else {
        return;
    };
    if status.in_limbo()
        || live_spatial_threat(&substrate.entities, interner, id, rules)
            .is_none_or(|value| value <= 0)
    {
        return;
    }
    let cell = if actor.category() == EntityCategory::Structure {
        spatial_threat_current_cell(&substrate.entities, resolved_terrain_grid, id, terrain)
    } else {
        terrain.or(resolved_terrain_grid).map(|terrain| {
            terrain.native_cell_coord(
                terrain.native_cell_identity(actor.navigation.neighbor_state().cell()),
            )
        })
    };
    if let Some(cell) = cell {
        Simulation::remove_spatial_threat_at(
            interner,
            alliances,
            &mut *substrate,
            &mut *houses,
            id,
            cell,
            rules.ares_form(),
        );
    }
}

/// Techno701701..701719, after detach and before writing the new owner.
/// Return the retained Cell so the post-owner half cannot resample it.
pub(crate) fn spatial_threat_before_owner_change(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> Option<(i16, i16)> {
    let (actor, status) = substrate.entities.get_with_status(id)?;
    if status.in_limbo() {
        return None;
    }
    let cell = if actor.category() == EntityCategory::Structure {
        spatial_threat_current_cell(&substrate.entities, resolved_terrain, id, None)
    } else {
        resolved_terrain.map(|terrain| {
            terrain.native_cell_coord(
                terrain.native_cell_identity(actor.navigation.neighbor_state().cell()),
            )
        })
    }?;
    Simulation::remove_spatial_threat_at(
        interner,
        alliances,
        &mut *substrate,
        &mut *houses,
        id,
        cell,
        rules.ares_form(),
    );
    Some(cell)
}

/// Techno701769..701780 uses the saved Cell and newly committed owner.
pub(crate) fn spatial_threat_after_owner_change(
    entities: &mut EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    id: u64,
    cell: Option<(i16, i16)>,
    rules: &RuleSet,
) {
    if let Some(cell) = cell {
        add_spatial_threat_at(entities, interner, alliances, houses, id, cell, rules);
    }
}

/// Foot4D8657..4D868D, BEFORE the existing +55C neighbor-history writer.
/// Same bucket keeps both cache and map untouched, even if live threat
/// changed. Zero history skips this whole prefix, like neighbor migration.
pub(crate) fn spatial_threat_at_per_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    step: crate::sim::cell_neighbors::CellStep,
    rules: &RuleSet,
) {
    let ares = rules.ares_form();
    let grid = cell_grid(playfield_bounds, playfield_size_height, resolved_terrain);
    if HouseSpatialThreat::caller_index(grid, step.from, ares)
        == HouseSpatialThreat::caller_index(grid, step.to, ares)
    {
        return;
    }
    let Some(terrain) = resolved_terrain else {
        return;
    };
    let old = terrain.native_cell_coord(terrain.native_cell_identity(step.from));
    Simulation::remove_spatial_threat_at(
        interner,
        alliances,
        &mut *substrate,
        &mut *houses,
        id,
        old,
        ares,
    );
    let current = terrain.native_cell_coord(terrain.native_cell_identity(step.to));
    add_spatial_threat_at(
        &mut substrate.entities,
        interner,
        alliances,
        houses,
        id,
        current,
        rules,
    );
}

///70F6E0 refresh: garrison append52298D and ejection4581D6/458732 own
/// their exact invocation boundaries. Health changes alone do not call it.
pub(crate) fn refresh_spatial_threat(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    resolved_terrain_grid: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) {
    if let Some(cell) =
        spatial_threat_current_cell(&substrate.entities, resolved_terrain_grid, id, terrain)
    {
        Simulation::remove_spatial_threat_at(
            interner,
            alliances,
            &mut *substrate,
            &mut *houses,
            id,
            cell,
            rules.ares_form(),
        );
        add_spatial_threat_at(
            &mut substrate.entities,
            interner,
            alliances,
            houses,
            id,
            cell,
            rules,
        );
    }
}

///509400 is an explicit rebuild at diplomacy, never a navigation cache.
pub(crate) fn rebuild_house_spatial_threat(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    owner: InternedId,
    rules: &RuleSet,
) {
    let Some(house) = houses.get(&owner) else {
        return;
    };
    let controlled = house.is_controlled_by_human(session.rule_policy());
    let contributions = spatial_threat_contributions(
        entities, interner, alliances, terrain, owner, controlled, rules,
    );
    let house = houses.get_mut(&owner).unwrap();
    house.clear_spatial_threat();
    for (cell, value) in contributions {
        house.adjust_spatial_threat(cell, value, rules.ares_form());
    }
}

/// What each object adds to `owner`'s rebuilt spatial threat, in the
/// rebuild's order: descending stable id, which as monotonic construction
/// ids keeps Techno array order independently of active Logic membership
/// (including limbo). VERA-only: the objects are read side by side, each
/// detached from the shared Dummy; when one would stamp it (a building
/// whose cell is off the map), the walk runs again one by one on the
/// shared Dummy, as native leaves it.
fn spatial_threat_contributions(
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    owner: InternedId,
    controlled: bool,
    rules: &RuleSet,
) -> Vec<((i16, i16), i32)> {
    let contribution = |id: u64, actor: &crate::sim::game_entity::GameEntity| {
        let status = entities.status(id)?;
        if status.in_limbo() || !status.is_object_alive() {
            return None;
        }
        let value =
            live_spatial_threat(entities, interner, id, rules).filter(|value| *value > 0)?;
        let cell = if actor.category() == EntityCategory::Structure {
            // Native non-Foot arm intentionally has no house/ally filter.
            spatial_threat_current_cell(entities, resolved_terrain, id, None)?
        } else {
            let cell = actor.navigation.neighbor_state().cell();
            if cell == (0, 0)
                || actor.owner() == owner
                || (controlled && alliances.is_allied(interner, owner, actor.owner()))
            {
                return None;
            }
            cell //56BC50 directly reads Foot+55C; no GetCell here.
        };
        Some((cell, value))
    };
    let one_by_one = || {
        entities
            .iter_sorted()
            .rev()
            .filter_map(|(id, actor)| contribution(id, actor))
            .collect::<Vec<_>>()
    };
    let Some(terrain) = resolved_terrain else {
        return one_by_one();
    };
    let dummy = terrain.shared_cell_dummy();
    let read = entities.par_filter_map(|id, actor| {
        let (found, stamped) = dummy.detached_stamps(|| contribution(id, actor));
        (found.is_some() || stamped).then_some((found, stamped))
    });
    if read.iter().any(|&(_, stamped)| stamped) {
        return one_by_one();
    }
    let contributions: Vec<_> = read
        .into_iter()
        .rev()
        .filter_map(|(found, _)| found)
        .collect();
    debug_assert!(
        !crate::sim::touch_log::live_read_check_enabled() || contributions == one_by_one(),
        "the side-by-side threat census differs from the walk one by one"
    );
    contributions
}

#[cfg(all(test, tests_sim_h_o))]
#[path = "house_threat_tests.rs"]
mod tests;
