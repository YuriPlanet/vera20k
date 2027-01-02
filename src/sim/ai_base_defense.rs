//! The computer's base defense choice: `HouseClass::AI_ChooseNextProduction
//! @ 0x00506EF0`, which `AI_Choose_Building` (`sim::ai_base_building`) calls
//! for a `-1` node, or a `WallTower=` node without a cell, when its wall draw
//! builds no walls (`0x004FE633`).
//!
//! Without a perimeter vector, as every VERA plan is (module residual):
//! - Coverage (`0x005070D5..0x0050722F`): each building of the house
//!   (`HouseClass+0x6C`, in order) off the plan centre (`+0x5750`) whose
//!   `AntiAirValue=`, `AntiArmorValue=` and `AntiInfantryValue=` (BuildingClass
//!   `vt+0x2D4`, `+0x2D8`, `+0x2DC`) sum above zero adds them to its quadrant
//!   ([`quadrant`]) and spreads each into its own grid over the house's
//!   reserved bounds (`+0x5754`, [`CoverageGrid::spread`]).
//! - The weakest quadrant (`0x00507236..0x0050727B`): the first whose three
//!   sums total least, below 999999.
//! - The threat (`AI_UpdateEnemyThreatRatios @ 0x00508150`,
//!   [`threat_ratios`]): the designated enemy's (`+0x5600`) force values
//!   (`house_tracking`), each moved by a draw within
//!   `AIForcePredictionFudge=` percent, as shares of their total.
//! - The category (`0x0050738C..0x00507494`): each threat share less the
//!   weakest quadrant's share of that value (x87, 53-bit chop, stored as
//!   floats); air when its gap is the largest, else armor when its gap exceeds
//!   infantry's, else infantry.
//! - The candidates ([`DefenseChoice::candidates`], `0x00507B80`,
//!   `0x00507D70`, `0x00507F60`): the side's `[AI] *BaseDefenses=` list, last
//!   to first. An empty category falls back to armor, infantry, then air; with
//!   none the choice fails (`0x00507499..0x00507519`).
//! - The pick: a single candidate, else a `RandomRanged(1, total)` draw over
//!   the category values (`0x00507759`), cumulative (unsigned).
//! - The site: `FindBaseBuildingSite` with the defense key and twice the
//!   weakest quadrant (`0x00507A0B..0x00507A20`, `sim::ai_base_site`), for the
//!   node's own type when it has one (the WallTower), else the pick. No site
//!   fails the choice.
//! - The writes ([`crate::sim::base_plan::BasePlanState::place_defense`],
//!   `0x00507A4C..0x00507B7B`).
//!
//! Original RA2 (`-ra2`, [`RuleSet::ra2`]) plays game.exe's
//! `AI_ChooseNextProduction @ 0x004F1190` instead, the same body but for:
//! - the values: those game.exe derives from each base defense's Primary
//!   weapon (`0x0045EAA0`, after every Rules pass, `native_processing::ra2_base_defense`);
//! - the coverage values: each building's getter (`0x00451710`,
//!   `0x00451760`, `0x004517B0`, [`Category::building_value`]) reads its
//!   type's value when positive, else the first of its three upgrades'
//!   positive values, else 0;
//! - the threat: a third each, stored at `0x004F1541..0x004F154D` with no
//!   force values and no draws;
//! - the candidates (`0x004F1E50`, `0x004F1FF0`, `0x004F2190`): every
//!   BuildingType, first to last, under the same four tests;
//! - the pick's weights: each category value plus `10000 / Cost_Of(house)`
//!   (signed `IDIV`, `0x004F197E..0x004F19BD`).
//!
//! The grids, the threat shares (`+0x1609C..+0x160A4`, which only this call
//! writes before reading) and the grid pointer (`+0x16060`, cleared on every
//! return at `0x0050754F`) live only for the call.
//!
//! Evidence: instruction reading, and native execution
//! (`tools/ai_base_defense_oracle.py`, compared in `ai_base_defense_tests.rs`)
//! of the spread, the key, the threat shares with their draws, and 57 whole
//! choices with the draws and the site search call.
//!
//! RESIDUALS:
//! - The separate defense-cell vector (`HouseClass+0x5738`, passed when
//!   `+0x5748` is positive, `0x004FE61D..0x004FE62F`) is not ported. It is
//!   distinct from the primary reservation perimeter+5720. ScanBasePerimeter
//!   5082C0 appends wall/gate plan nodes, not cells to either vector.
//!   Trigger: loading positive defense cells (BaseLoad42EFFC..42F038);
//!   a fresh gameplay producer remains unestablished. Effect: VERA searches
//!   a site instead of consuming a supplied cell from the weakest quadrant.
//! - Native reads VERA defines, none reachable with retail rules: a quadrant
//!   total of 999999 or more in all four quadrants leaves the weakest at -1,
//!   whose sums are read from the stack (VERA reads 0); the fudge vector is
//!   indexed unchecked by the difficulty (VERA reads 0 past its end); a key
//!   cell outside the grid buffer reads the heap around it (VERA reads 0;
//!   the perimeter lies in the reserved bounds unless a reservation started
//!   at row or column 0, which the bounds writer mistakes for unset); the
//!   WallTower's successor is read past the node count (VERA writes nothing
//!   there, nor is anything past the count ever read). A negative grid size
//!   fails the allocation natively (VERA: an empty grid).
//! - RA2: a candidate whose `Cost_Of` is 0 divides by zero natively
//!   (`0x004F198C`, a crash); VERA adds no cost weight for it. game.exe's
//!   `Cost_Of` (`0x00458A70` over `0x006DAD30`) scales by the country factor
//!   alone (`0x004F5960`), while VERA's shared `RuleSet::cost_of` also takes
//!   the FactoryPlant factor; retail RA2 rules have no FactoryPlant, so the
//!   two agree there.

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::ruleset::{HouseCostFactors, RuleSet};
use crate::sim::ai_buildable::owner_allows;
use crate::sim::base_plan::pack_base_plan_cell;
use crate::sim::base_plan_generation::prerequisites_satisfied;
use crate::sim::cell_rect::CellReservationGrid;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_tracking::ForceValues;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone::ZoneGrid;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
#[cfg(all(test, tests_sim_a_b))]
use crate::sim::world::Simulation;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::gated::DebugTools;
use crate::util::direction_tables::{facing16_from_delta, round_facing16_to_8};
use crate::util::native_x87::{
    MaskedX87Chop53 as X87, MaskedX87Ordering, MaskedX87Value, NativeF32Bits, NativeF64Bits,
    X87Chop53, sqrt_approx_f32,
};

/// The float the threat shares take without an enemy or forces
/// (`0x0050826C`, 0.33).
const THIRD: NativeF32Bits = NativeF32Bits::from_bits(0x3EA8_F5C3);
/// `[0x007EAAE0]`, the float 0.01 that scales the fudge percent.
const PERCENT: NativeF32Bits = NativeF32Bits::from_bits(0x3C23_D70A);
/// What `0x00508150` adds to each enemy force value (`0x0050818E`).
const FORCE_FLOOR: i32 = 3000;

/// The three defense values, in the order the grids and lists take them.
/// In RA2 they are the values game.exe derives (`+0x11D8..+0x11E0`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Category {
    /// `AntiAirValue=` (`+0x1524`, `vt+0x2D4`, list `0x00507B80`).
    Air,
    /// `AntiArmorValue=` (`+0x1528`, `vt+0x2D8`, list `0x00507D70`).
    Armor,
    /// `AntiInfantryValue=` (`+0x152C`, `vt+0x2DC`, list `0x00507F60`).
    Infantry,
}

impl Category {
    const ALL: [Self; 3] = [Self::Air, Self::Armor, Self::Infantry];

    fn value(self, ty: &ObjectType) -> i32 {
        match self {
            Self::Air => ty.anti_air_value,
            Self::Armor => ty.anti_armor_value,
            Self::Infantry => ty.anti_infantry_value,
        }
    }

    /// The value the coverage pass reads for `building`: in YR its type's
    /// (`0x00459870`, `0x00459880`, `0x00459890`); in RA2 game.exe's getters
    /// (`0x00451710`, `0x00451760`, `0x004517B0`) keep the type's only when
    /// above 0, else take the first upgrade slot (`BuildingClass+0x4C0`, all
    /// three, holes skipped) whose value is above 0, else 0.
    fn building_value(self, building: &CoverBuilding, ra2: bool) -> i32 {
        let value = self.value(building.ty);
        if !ra2 || value > 0 {
            return value;
        }
        building
            .upgrades
            .iter()
            .flatten()
            .map(|upgrade| self.value(upgrade))
            .find(|&value| value > 0)
            .unwrap_or(0)
    }
}

/// One building of the house as the coverage pass reads it.
#[derive(Clone, Copy)]
pub(crate) struct CoverBuilding<'r> {
    /// Its cell (`vt+0x1B8`).
    pub cell: (i16, i16),
    pub ty: &'r ObjectType,
    /// Its upgrade types (`BuildingClass+0x5EC`, game.exe `+0x4C0`), holes
    /// and retained types as
    /// [`crate::sim::building_upgrades::BuildingUpgrades::types`] keeps them.
    pub upgrades: [Option<&'r ObjectType>; 3],
}

impl<'r> CoverBuilding<'r> {
    /// A building without upgrades.
    #[cfg(all(test, tests_sim_a_b))]
    pub(crate) fn plain(cell: (i16, i16), ty: &'r ObjectType) -> Self {
        Self {
            cell,
            ty,
            upgrades: [None; 3],
        }
    }
}

/// One coverage grid over the house's reserved bounds (`HouseClass+0x5754`
/// left, top, width, height), zeroed for each choice
/// (`0x00506F65..0x00506FDD`).
pub(crate) struct CoverageGrid {
    left: i32,
    top: i32,
    width: i32,
    height: i32,
    cells: Vec<i32>,
}

impl CoverageGrid {
    pub(crate) fn new((left, top, width, height): (i32, i32, i32, i32)) -> Self {
        let count = usize::try_from(width.wrapping_mul(height)).unwrap_or(0);
        Self {
            left,
            top,
            width,
            height,
            cells: vec![0; count],
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn cells(&self) -> &[i32] {
        &self.cells
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn cells_mut(&mut self) -> &mut [i32] {
        &mut self.cells
    }

    /// `HouseClass @ 0x00506D50`: spread `value` (1 when not positive) from
    /// the building at `cell` over the grid cells within its 13x13 window
    /// whose `Sqrt_Approx` distance is below 6, each taking
    /// `ftol(value / ((max(distance, 1) - 1) * 0.1 + 1) + cell)`.
    pub(crate) fn spread(&mut self, cell: (i16, i16), value: i32) {
        let value = if value > 0 { value } else { 1 };
        let one = X87::load_f64(NativeF64Bits::ONE);
        let six = X87::load_f64(NativeF64Bits::from_bits(0x4018_0000_0000_0000));
        let tenth = X87::load_f64(NativeF64Bits::from_bits(0x3FB9_9999_9999_999A));
        let (x, y) = (i32::from(cell.0), i32::from(cell.1));
        let x_start = (x - 6).max(self.left);
        let x_end = self.left.wrapping_add(self.width).min(x + 6);
        let y_start = (y - 6).max(self.top);
        let y_end = self.top.wrapping_add(self.height).min(y + 6);
        for row in y_start..y_end {
            let dy = row - y;
            for column in x_start..x_end {
                let dx = column - x;
                let squared = dx.wrapping_mul(dx).wrapping_add(dy.wrapping_mul(dy));
                let root = sqrt_approx_f32(X87Chop53::load_i32(squared))
                    .expect("a squared window distance is a small finite value");
                let distance = X87::load_f32(root);
                if X87::compare(distance, six) != MaskedX87Ordering::Less {
                    continue;
                }
                let distance = if X87::compare(distance, one) == MaskedX87Ordering::Less {
                    one
                } else {
                    distance
                };
                let falloff = X87::add(X87::mul(X87::sub(distance, one), tenth), one);
                let index = self
                    .width
                    .wrapping_mul(row - self.top)
                    .wrapping_add(column - self.left) as usize;
                let sum = X87::add(
                    X87::div(X87::load_i32(value), falloff),
                    X87::load_i32(self.cells[index]),
                );
                self.cells[index] = X87::ftol_i32_low_masked(sum);
            }
        }
    }

    /// The defense key `0x00505FD0` for the perimeter cell at `index`:
    /// `index + 1000 * ((coverage << 7) + turn)`, where `turn` is 0 for
    /// argument -1, else the distance (of 256 steps around, folded to at
    /// most 128) between the cell's direction from `center` and the
    /// argument's (`argument * 32`).
    pub(crate) fn key(
        &self,
        index: i32,
        cell: (i16, i16),
        center: (i16, i16),
        argument: i32,
    ) -> i32 {
        let coverage = self.value_at(cell);
        let turn = if argument == -1 {
            0
        } else {
            let dx = i32::from(cell.0) - i32::from(center.0);
            let dy = i32::from(cell.1) - i32::from(center.1);
            let direction = i32::from(round_facing16_to_8(facing16_from_delta(dx, dy)));
            let turn = argument
                .wrapping_shl(5)
                .wrapping_sub(direction)
                .wrapping_abs();
            if turn >= 0x80 { 0xFF - turn } else { turn }
        };
        index.wrapping_add(
            coverage
                .wrapping_shl(7)
                .wrapping_add(turn)
                .wrapping_mul(1000),
        )
    }

    /// The key's unchecked read `(y - top) * width - left + x`
    /// (`0x00505FDA..0x00506002`); outside the buffer, 0 (module residual).
    pub(super) fn value_at(&self, cell: (i16, i16)) -> i32 {
        let index = (i32::from(cell.1) - self.top)
            .wrapping_mul(self.width)
            .wrapping_sub(self.left)
            .wrapping_add(i32::from(cell.0));
        usize::try_from(index)
            .ok()
            .and_then(|index| self.cells.get(index))
            .copied()
            .unwrap_or(0)
    }
}

/// The quadrant of a building `delta` cells from the plan centre: its native
/// facing (`atan2` of `-dy, dx` through `0x004CAE30`, as `DirStruct`), in
/// four steps (`0x00507168..0x0050717B`).
pub(crate) fn quadrant(delta: (i16, i16)) -> usize {
    let facing = u32::from(facing16_from_delta(i32::from(delta.0), i32::from(delta.1)));
    ((((facing >> 13) + 1) >> 1) & 3) as usize
}

/// The threat shares `AI_UpdateEnemyThreatRatios` stores (`+0x1609C`
/// vehicles, `+0x160A0` air, `+0x160A4` infantry).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ThreatRatios {
    pub vehicles: NativeF32Bits,
    pub air: NativeF32Bits,
    pub infantry: NativeF32Bits,
}

/// `HouseClass::AI_UpdateEnemyThreatRatios @ 0x00508150`: without an enemy a
/// third each; otherwise each of the enemy's air, vehicle and infantry values
/// plus 3000, in that order, moved by `RandomRanged(-r, r)` with
/// `r = ftol(fudge * 0.01f * value)`, as its share of their sum (a third each
/// when the sum is not positive).
pub(crate) fn threat_ratios(
    enemy: Option<ForceValues>,
    fudge: i32,
    mut draw: impl FnMut(i32, i32) -> i32,
) -> ThreatRatios {
    let thirds = ThreatRatios {
        vehicles: THIRD,
        air: THIRD,
        infantry: THIRD,
    };
    let Some(enemy) = enemy else {
        return thirds;
    };
    let mut air = enemy.air.wrapping_add(FORCE_FLOOR);
    let mut vehicles = enemy.vehicles.wrapping_add(FORCE_FLOOR);
    let mut infantry = enemy.infantry.wrapping_add(FORCE_FLOOR);
    for value in [&mut air, &mut vehicles, &mut infantry] {
        let range = X87::ftol_i32_low_masked(X87::mul(
            X87::mul(X87::load_i32(fudge), X87::load_f32(PERCENT)),
            X87::load_i32(*value),
        ));
        *value = value.wrapping_add(draw(range.wrapping_neg(), range));
    }
    let total = air.wrapping_add(vehicles).wrapping_add(infantry);
    if total <= 0 {
        return thirds;
    }
    let share = |value: i32| {
        X87::store_f32_masked_chop(X87::div(X87::load_i32(value), X87::load_i32(total)))
    };
    ThreatRatios {
        vehicles: share(vehicles),
        air: share(air),
        infantry: share(infantry),
    }
}

/// A House's inputs to one choice.
pub(crate) struct DefenseChoice<'r> {
    pub rules: &'r RuleSet,
    /// `HouseClass+0x5750`, the plan centre.
    pub center: (i16, i16),
    /// `HouseClass+0x5754..+0x5760`.
    pub bounds: (i32, i32, i32, i32),
    /// `HouseClass+0x6C`: each building's cell, type and upgrades.
    pub buildings: Vec<CoverBuilding<'r>>,
    /// `1 << FindIndexOfName(HouseTypeClass+0x98)` (`0x00507B92`); retail
    /// leaves every country's `ParentCountry=` at its own name.
    pub country_bit: u32,
    /// `HouseClass+0x1D4`.
    pub tech_level: i32,
    /// The types the candidate lists walk, in their order, each with its
    /// TechLevel ([`Self::candidate_pool`]). Gathered from the sole live type
    /// owner before this call's RNG draws; rebuilt for every choice, so no
    /// trigger needs to invalidate a cache.
    candidates: Vec<(&'r ObjectType, i32)>,
    /// The house's cost factors, for RA2's `Cost_Of` weights.
    pub cost_factors: Option<HouseCostFactors>,
    /// The enemy's force values; `None` for `+0x5600 == -1`.
    pub enemy: Option<ForceValues>,
    /// `AIForcePredictionFudge=` at the house's difficulty (`+0x184`).
    pub fudge: i32,
    /// The node's type: -1, or the `WallTower=` index.
    pub node_type: i32,
}

/// What the choice settled before its site search.
pub(crate) struct DefensePick<'r> {
    /// The chosen base defense.
    pub defense: &'r ObjectType,
    /// The BuildingType the site is sought for: the node's own for a
    /// WallTower node, else the defense (`0x005077DA..0x005077F7`).
    pub place: &'r ObjectType,
    /// The chosen category's grid, which the defense key reads.
    pub grid: CoverageGrid,
    /// The key's argument: twice the weakest quadrant.
    pub argument: i32,
}

impl<'r> DefenseChoice<'r> {
    /// The inputs of house `owner` for its node at `index`.
    /// `AI_ChooseNextProduction @ 0x00506EF0` reads each building's cell through
    /// `vt+0x1B8` in its coverage pass (`0x005070D5..0x0050722F`).
    fn of_house(
        entities: &EntityStore,
        interner: &StringInterner,
        type_tech_levels: &TypeTechLevels,
        houses: &Houses,
        rules: &'r RuleSet,
        owner: InternedId,
        index: usize,
    ) -> Option<Self> {
        let node_type = houses
            .get(&owner)?
            .base_plan()
            .nodes()
            .get(index)?
            .type_or_control;
        Self::of_house_node(
            entities,
            interner,
            type_tech_levels,
            houses,
            rules,
            owner,
            node_type,
        )
    }

    /// [`Self::of_house`] for a node of type `node_type`.
    fn of_house_node(
        entities: &EntityStore,
        interner: &StringInterner,
        type_tech_levels: &TypeTechLevels,
        houses: &Houses,
        rules: &'r RuleSet,
        owner: InternedId,
        node_type: i32,
    ) -> Option<Self> {
        let house = houses.get(&owner)?;
        let buildings = house
            .base_projection()
            .buildings()
            .iter()
            .filter_map(|&id| {
                let building = entities.get(id)?;
                let ty = interner.object_type(building.type_ref(), rules)?;
                let upgrades = building.building_upgrades().types().map(|upgrade| {
                    upgrade.and_then(|upgrade| {
                        interner.object_type_in_category(upgrade, ObjectCategory::Building, rules)
                    })
                });
                Some(CoverBuilding {
                    cell: (building.position.rx() as i16, building.position.ry() as i16),
                    ty,
                    upgrades,
                })
            })
            .collect();
        let country_bit = rules.country_owner_mask(interner.resolve(house.house_type_id()));
        let enemy = house
            .enemy_house()
            .and_then(|enemy| houses.get(&enemy))
            .map(|enemy| enemy.tracking().force_values());
        let fudge = house.difficulty_value(&rules.general.ai_force_prediction_fudge);
        let (x, y) = house.base_plan_center();
        let mut candidates = Self::candidate_pool(rules, house.side_index(), |object| {
            type_tech_levels.get(object)
        });
        // VERA AI's commander leaves out the tank bunkers it would not fill
        // (`SkipTankBunkers=`).
        if house.commander_skips_tank_bunkers(rules) {
            candidates.retain(|&(object, _)| !object.bunker);
        }
        Some(Self {
            rules,
            center: (x as i16, y as i16),
            bounds: house.base_reservation().bounds(),
            buildings,
            country_bit,
            tech_level: house.tech_level(),
            candidates,
            cost_factors: Some(house.cost_factors()),
            enemy,
            fudge,
            node_type,
        })
    }

    /// VERA improvement (`TowerCaps=`): leaves out the candidates past the
    /// caps of house `owner` at `frame` ([`crate::sim::ai_tower_caps`]).
    fn cap_towers(
        &mut self,
        entities: &EntityStore,
        interner: &StringInterner,
        houses: &Houses,
        owner: InternedId,
        frame: u32,
    ) {
        let rules = self.rules;
        let towers = crate::sim::ai_tower_caps::Towers::of_house(
            entities, interner, houses, rules, owner, frame,
        );
        self.candidates
            .retain(|&(object, _)| towers.allows(rules, object));
    }

    /// Whether any list holds a candidate.
    fn any_candidate(&self) -> bool {
        let owned = self.owned_types();
        Category::ALL
            .iter()
            .any(|&category| !self.candidates(category, &owned).is_empty())
    }

    /// The types the candidate lists walk, with `tech_level`'s answer for
    /// each: the side's `[AI] *BaseDefenses=` list, last to first
    /// (`0x00507B80`); in RA2, every BuildingType, first to last
    /// (`0x004F1E50`). A name without a BuildingType is skipped.
    pub(crate) fn candidate_pool(
        rules: &'r RuleSet,
        side_index: i32,
        tech_level: impl Fn(&ObjectType) -> i32,
    ) -> Vec<(&'r ObjectType, i32)> {
        let with_tech = |id: &String| {
            let object = rules.object_in_category(ObjectCategory::Building, id)?;
            Some((object, tech_level(object)))
        };
        if rules.ra2() {
            rules
                .type_array_ids(ObjectCategory::Building)
                .iter()
                .filter_map(with_tech)
                .collect()
        } else {
            rules
                .base_defense_types(side_index)
                .iter()
                .rev()
                .filter_map(with_tech)
                .collect()
        }
    }

    /// The body up to the site search: coverage, the weakest quadrant, the
    /// threat (its three draws), the category and the pick (its draw).
    /// `draw` answers `RandomRanged` on the Scenario RNG. `None` when no list
    /// holds a candidate.
    pub(crate) fn pick(&self, mut draw: impl FnMut(i32, i32) -> i32) -> Option<DefensePick<'r>> {
        let (grids, sums) = self.coverage();
        let (weakest, gaps) = self.weakest_and_gaps(&sums, &mut draw);
        let [air, armor, infantry] = gaps.map(X87::load_f32);
        let greater = |lhs, rhs| X87::compare(lhs, rhs) == MaskedX87Ordering::Greater;
        let preferred = if greater(air, armor) && greater(air, infantry) {
            Category::Air
        } else if greater(armor, infantry) {
            Category::Armor
        } else {
            Category::Infantry
        };

        let owned = self.owned_types();
        let lists = Category::ALL.map(|category| self.candidates(category, &owned));
        let category = std::iter::once(preferred)
            .chain([Category::Armor, Category::Infantry, Category::Air])
            .find(|&category| !lists[category as usize].is_empty())?;
        let list = &lists[category as usize];
        let defense = match list.as_slice() {
            [only] => *only,
            _ => weighted_pick(list, category, |ty| self.cost_weight(ty), &mut draw)?,
        };
        let place = if self.node_type >= 0 {
            self.rules.building_type_at(self.node_type)?
        } else {
            defense
        };
        let [air_grid, armor_grid, infantry_grid] = grids;
        let grid = match category {
            Category::Air => air_grid,
            Category::Armor => armor_grid,
            Category::Infantry => infantry_grid,
        };
        Some(DefensePick {
            defense,
            place,
            grid,
            argument: weakest.map_or(-2, |quadrant| 2 * quadrant as i32),
        })
    }

    /// The weakest quadrant (`0x00507236..0x0050727B`), the threat and the
    /// gaps ([`category_gaps`]) from the coverage `sums`.
    fn weakest_and_gaps(
        &self,
        sums: &[[i32; 4]; 3],
        draw: &mut impl FnMut(i32, i32) -> i32,
    ) -> (Option<usize>, [NativeF32Bits; 3]) {
        let mut least = 999_999;
        let mut weakest = None;
        #[expect(
            clippy::needless_range_loop,
            reason = "sums three per-category quadrant tables in native order"
        )]
        for quadrant in 0..4 {
            let total = sums[2][quadrant]
                .wrapping_add(sums[1][quadrant])
                .wrapping_add(sums[0][quadrant]);
            if total < least {
                least = total;
                weakest = Some(quadrant);
            }
        }
        let weakest_sums = Category::ALL
            .map(|category| weakest.map_or(0, |quadrant| sums[category as usize][quadrant]));

        // RA2 stores a third each without force values or draws
        // (`0x004F1527..0x004F154D`), as `threat_ratios` does without an enemy.
        let enemy = if self.rules.ra2() { None } else { self.enemy };
        let threat = threat_ratios(enemy, self.fudge, draw);

        (weakest, category_gaps(&threat, least, weakest_sums))
    }

    /// Coverage (`0x005070D5..0x0050722F`, RA2 `0x004F1370..0x004F14C2`):
    /// each building off the plan centre whose three values sum above 0
    /// adds them to its quadrant's sums and spreads them into the grids, both
    /// in category order (air, armor, infantry).
    fn coverage(&self) -> ([CoverageGrid; 3], [[i32; 4]; 3]) {
        let ra2 = self.rules.ra2();
        let mut grids = Category::ALL.map(|_| CoverageGrid::new(self.bounds));
        let mut sums = [[0_i32; 4]; 3];
        for building in &self.buildings {
            let cell = building.cell;
            let delta = (
                cell.0.wrapping_sub(self.center.0),
                cell.1.wrapping_sub(self.center.1),
            );
            if delta == (0, 0) {
                continue;
            }
            let quadrant = quadrant(delta);
            let values = Category::ALL.map(|category| category.building_value(building, ra2));
            if values[2].wrapping_add(values[1]).wrapping_add(values[0]) <= 0 {
                continue;
            }
            for (slot, value) in values.into_iter().enumerate() {
                sums[slot][quadrant] = sums[slot][quadrant].wrapping_add(value);
                grids[slot].spread(cell, value);
            }
        }
        (grids, sums)
    }

    /// The prerequisite vector (`0x005072B3..0x0050735F`): the types of the
    /// house's buildings that are neither `IsBaseDefense=` nor the
    /// `WallTower=`, repeats kept.
    fn owned_types(&self) -> Vec<&'r ObjectType> {
        let wall_tower = self.rules.general.building_types.wall_tower.as_deref();
        self.buildings
            .iter()
            .map(|building| building.ty)
            .filter(|ty| {
                !ty.is_base_defense
                    && !wall_tower.is_some_and(|name| name.eq_ignore_ascii_case(&ty.id))
            })
            .collect()
    }

    /// `0x00507B80` and its two siblings (RA2 `0x004F1E50`, `0x004F1FF0`,
    /// `0x004F2190`): of the pool, each type the country may own, within the
    /// tech level, with a positive value of `category` and whose
    /// prerequisites `owned` meets.
    fn candidates(&self, category: Category, owned: &[&ObjectType]) -> Vec<&'r ObjectType> {
        self.candidates
            .iter()
            .filter(|&&(ty, tech_level)| {
                owner_allows(ty, self.country_bit, self.rules)
                    && tech_level <= self.tech_level
                    && category.value(ty) > 0
                    && prerequisites_satisfied(ty, owned, self.rules)
            })
            .map(|&(ty, _)| ty)
            .collect()
    }

    /// What RA2 adds to a candidate's weight: `10000 / Cost_Of(house)`
    /// (`0x004F197E..0x004F198C`, signed); 0 for a zero cost (module
    /// residual). YR adds nothing.
    fn cost_weight(&self, ty: &ObjectType) -> i32 {
        if !self.rules.ra2() {
            return 0;
        }
        // game.exe Cost_Of (`0x00458A70`) scales by country factor alone, not
        // by FactoryPlant; the shared YR pricing applies the full factors.
        let factors = self.cost_factors.map(|mut factors| {
            factors.factory_plant = [NativeF32Bits::ONE; 5];
            factors.restricted_factory_plant = NativeF32Bits::ONE;
            factors
        });
        let cost = self.rules.cost_of(ty, factors.as_ref());
        10_000_i32.checked_div(cost).unwrap_or(0)
    }
}

/// `0x00507361..0x005073FA`: each threat share less the weakest quadrant's
/// share of that category (`least` is the quadrant's total; a zero total
/// leaves each share 0), stored as floats, in category order.
fn category_gaps(threat: &ThreatRatios, least: i32, weakest_sums: [i32; 3]) -> [NativeF32Bits; 3] {
    let shares: [MaskedX87Value; 3] = if least != 0 {
        let total = X87::load_f32(X87::store_f32_masked_chop(X87::load_i32(least)));
        weakest_sums.map(|sum| X87::div(X87::load_i32(sum), total))
    } else {
        [X87::load_f32(NativeF32Bits::POSITIVE_ZERO); 3]
    };
    let gap = |threat: NativeF32Bits, share: MaskedX87Value| {
        X87::store_f32_masked_chop(X87::sub(X87::load_f32(threat), share))
    };
    [
        gap(threat.air, shares[0]),
        gap(threat.vehicles, shares[1]),
        gap(threat.infantry, shares[2]),
    ]
}

/// `0x0050767B..0x00507787` (RA2 `0x004F196F..0x004F1A57`): a
/// `RandomRanged(1, total)` draw over the candidates' weights, each its
/// `category` value plus `bonus` ([`DefenseChoice::cost_weight`]), the first
/// whose running (unsigned) sum reaches it; no draw and no pick for a zero
/// total.
fn weighted_pick<'r>(
    list: &[&'r ObjectType],
    category: Category,
    bonus: impl Fn(&ObjectType) -> i32,
    draw: &mut impl FnMut(i32, i32) -> i32,
) -> Option<&'r ObjectType> {
    let weights: Vec<i32> = list
        .iter()
        .map(|ty| category.value(ty).wrapping_add(bonus(ty)))
        .collect();
    let total = weights
        .iter()
        .fold(0_i32, |total, &weight| total.wrapping_add(weight));
    if total == 0 {
        return None;
    }
    let roll = draw(1, total) as u32;
    let mut running = 0_u32;
    list.iter()
        .zip(weights)
        .find(|&(_, weight)| {
            running = running.wrapping_add(weight as u32);
            running >= roll
        })
        .map(|(&ty, _)| ty)
}

/// VERA improvement (`TowerCaps=`): whether house `owner`'s generic
/// defense nodes wait at `frame`: it caps its towers, and of the base
/// defenses it could choose for one, none fits those caps and its power.
/// With none to choose at all, a node goes on as without the key.
pub(crate) fn capped_defenses_wait(
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
    frame: u32,
) -> bool {
    if !houses
        .get(&owner)
        .is_some_and(|house| house.commander_caps_towers(rules))
    {
        return false;
    }
    let Some(mut choice) = DefenseChoice::of_house_node(
        entities,
        interner,
        type_tech_levels,
        houses,
        rules,
        owner,
        -1,
    ) else {
        return false;
    };
    if !choice.any_candidate() {
        return false;
    }
    choice.cap_towers(entities, interner, houses, owner, frame);
    !choice.any_candidate()
}

/// `HouseClass::AI_ChooseNextProduction @ 0x00506EF0` for house `owner`'s
/// node at `index`, without a perimeter vector: whether the node now holds
/// a defense (or the WallTower its cell).
pub(crate) fn choose_next_production(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    base_reservations: &CellReservationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    houses: &mut Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    owner: InternedId,
    index: usize,
) -> bool {
    let Some(mut choice) = DefenseChoice::of_house(
        entities,
        interner,
        type_tech_levels,
        &*houses,
        rules,
        owner,
        index,
    ) else {
        return false;
    };
    // VERA AI's commander leaves out the defenses past the caps the threat
    // it has seen sets, or without power for them (`TowerCaps=`).
    if houses
        .get(&owner)
        .is_some_and(|house| house.commander_caps_towers(rules))
    {
        choice.cap_towers(entities, interner, &*houses, owner, session.binary_frame());
    }
    let Some(pick) = choice.pick(|low, high| rng.next_range_i32_inclusive(low, high)) else {
        return false;
    };
    let site = crate::sim::ai_base_site::find_base_building_site(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        occupancy,
        raw_occupation,
        base_reservations,
        entities,
        interner,
        terrain_objects,
        session,
        debug_tools,
        &*houses,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        rules,
        owner,
        pick.place,
        crate::sim::ai_base_site::SiteKey::Defense {
            grid: &pick.grid,
            argument: pick.argument,
        },
    );
    if site == (0, 0) {
        return false;
    }
    if let Some(house) = houses.get_mut(&owner) {
        house.base_plan_mut().place_defense(
            index,
            pick.defense.base_plan_type_index,
            pack_base_plan_cell(i32::from(site.0), i32::from(site.1)),
        );
    }
    true
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "ai_base_defense_tests.rs"]
mod tests;
