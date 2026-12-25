//! Native comparisons for the base defense choice
//! (`tools/ai_base_defense_oracle.py`, `--check` regenerates the vectors).

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::ai_buildable::country_bit;
use crate::sim::base_plan::BasePlanNode;
use crate::sim::house_state::{HouseDifficulty, HouseState};
use serde_json::Value;

fn oracle() -> &'static Value {
    crate::test_fixture::json("tools/ai_base_defense_oracle.json")
}

fn rows<'a>(oracle: &'a Value, section: &str) -> &'a [Value] {
    oracle[section].as_array().unwrap()
}

fn int(value: &Value) -> i64 {
    value.as_i64().unwrap()
}

fn ints(value: &Value) -> Vec<i32> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|value| int(value) as i32)
        .collect()
}

fn cell(value: &Value) -> (i16, i16) {
    (int(&value[0]) as i16, int(&value[1]) as i16)
}

fn rect(value: &Value) -> (i32, i32, i32, i32) {
    let parts = ints(value);
    (parts[0], parts[1], parts[2], parts[3])
}

fn grid_with(bounds: (i32, i32, i32, i32), cells: &[i32]) -> CoverageGrid {
    let mut grid = CoverageGrid::new(bounds);
    grid.cells_mut().copy_from_slice(cells);
    grid
}

#[test]
fn the_coverage_spread_matches_native() {
    let oracle = oracle();
    for row in rows(&oracle, "influence") {
        let mut grid = grid_with(rect(&row["rect"]), &ints(&row["before"]));
        grid.spread(cell(&row["cell"]), int(&row["value"]) as i32);
        assert_eq!(grid.cells(), ints(&row["after"]).as_slice(), "{row}");
    }
}

#[test]
fn the_defense_key_matches_native() {
    let oracle = oracle();
    for row in rows(&oracle, "key") {
        let grid = grid_with(rect(&row["rect"]), &ints(&row["grid"]));
        let key = grid.key(
            int(&row["index"]) as i32,
            cell(&row["cell"]),
            cell(&row["center"]),
            int(&row["argument"]) as i32,
        );
        assert_eq!(i64::from(key), int(&row["key"]), "{row}");
    }
}

/// Answers `RandomRanged` from a native transcript of `[low, high, answer]`,
/// checking each range.
struct Draws<'a> {
    label: &'a str,
    draws: Vec<Vec<i32>>,
    next: usize,
}

impl<'a> Draws<'a> {
    fn new(label: &'a str, draws: Vec<Vec<i32>>) -> Self {
        Self {
            label,
            draws,
            next: 0,
        }
    }

    fn draw(&mut self, low: i32, high: i32) -> i32 {
        let Some(draw) = self.draws.get(self.next) else {
            panic!("{}: native made no draw {}", self.label, self.next);
        };
        assert_eq!([low, high], draw[..2], "{}: draw {}", self.label, self.next);
        self.next += 1;
        draw[2]
    }

    fn finish(&self) {
        assert_eq!(
            self.next,
            self.draws.len(),
            "{}: native drew more",
            self.label
        );
    }
}

fn force_values(values: &Value) -> ForceValues {
    let [infantry, vehicles, air] = ints(values)[..] else {
        panic!("three values");
    };
    ForceValues {
        infantry,
        vehicles,
        air,
    }
}

#[test]
fn the_threat_ratios_and_their_draws_match_native() {
    let oracle = oracle();
    for row in rows(&oracle, "threat") {
        let label = row.to_string();
        let mut draws = Draws::new(
            &label,
            row["draws"].as_array().unwrap().iter().map(ints).collect(),
        );
        let enemy = (int(&row["enemy"]) != -1).then(|| force_values(&row["values"]));
        let fudge = ints(&row["fudge"])[int(&row["difficulty"]) as usize];
        let ratios = threat_ratios(enemy, fudge, |low, high| draws.draw(low, high));
        draws.finish();
        assert_eq!(
            [ratios.vehicles, ratios.air, ratios.infantry].map(NativeF32Bits::bits),
            [
                int(&row["vehicles"]) as u32,
                int(&row["air"]) as u32,
                int(&row["infantry"]) as u32
            ],
            "{row}"
        );
    }
}

type DefenseTypeRow = (
    &'static str,
    [i32; 3],
    bool,
    &'static str,
    i32,
    &'static str,
);

/// The oracle's BuildingTypes in its array order: values (air, armor,
/// infantry), `IsBaseDefense=`, owner, `TechLevel=`, prerequisites. Owners
/// are countries: the house is the fourth, `C3`.
const DEFENSE_TYPES: [DefenseTypeRow; 14] = [
    ("YARD", [0, 0, 0], false, "C3", 1, ""),
    ("POWR", [0, 0, 0], false, "C3", 1, ""),
    ("TECH", [0, 0, 0], false, "C3", 1, ""),
    ("WALLT", [0, 0, 0], false, "C3", 1, ""),
    ("PILL", [0, 10, 25], true, "C3", 1, "POWR"),
    ("SAM", [25, 0, 0], true, "C3", 1, "POWR"),
    ("TESL", [0, 25, 25], true, "C3", 3, "TECH"),
    ("GGUN", [25, 10, 25], true, "C3", 1, ""),
    ("FORN", [25, 25, 25], true, "C1", 1, ""),
    ("HITK", [0, 25, 0], true, "C3", 11, ""),
    ("BUNK", [0, 25, 10], true, "C3", 1, "POWER"),
    ("NEGA", [-5, 30, 0], true, "C3", 1, ""),
    ("WALLD", [40, 40, 40], false, "C3", 1, ""),
    ("TECHD", [0, 0, 0], true, "C3", 1, ""),
];

/// The oracle's `[AI]` lists and countries.
const DEFENSE_AI: &str = "AlliedBaseDefenses=PILL,SAM,TESL,GGUN,FORN,HITK,BUNK,NEGA\n\
    SovietBaseDefenses=BUNK,PILL,SAM,PILL\nThirdBaseDefenses=GGUN\n\
    BuildPower=POWR\nBuildRefinery=YARD\nBuildBarracks=YARD\nBuildWeapons=YARD\n\
    BuildRadar=TECH\nBuildTech=TECH\n";
// The native choice fixture supplies the current country as its parent. A
// registered Country with no reached INI section instead retains ctor-empty
// ParentCountry, so initialize the same names through the production reader.
const DEFENSE_COUNTRIES: &str = "[Countries]\n0=C0\n1=C1\n2=C2\n3=C3\n\
    [C0]\nParentCountry=C0\n[C1]\nParentCountry=C1\n\
    [C2]\nParentCountry=C2\n[C3]\nParentCountry=C3\n";

/// The `[BuildingTypes]` list and sections of [`DEFENSE_TYPES`].
fn defense_building_types() -> String {
    let mut text = String::from("[BuildingTypes]\n");
    for (index, (name, ..)) in DEFENSE_TYPES.iter().enumerate() {
        text += &format!("{index}={name}\n");
    }
    for (name, [air, armor, infantry], defense, owner, tech, prerequisite) in DEFENSE_TYPES {
        text += &format!(
            "[{name}]\nStrength=500\nAntiAirValue={air}\nAntiArmorValue={armor}\n\
             AntiInfantryValue={infantry}\nIsBaseDefense={defense}\nOwner={owner}\nTechLevel={tech}\n"
        );
        if !prerequisite.is_empty() {
            text += &format!("Prerequisite={prerequisite}\n");
        }
    }
    text
}

fn defense_rules(wall_tower: Option<&str>) -> RuleSet {
    let mut text = String::from("[General]\n");
    if let Some(wall_tower) = wall_tower {
        text += &format!("WallTower={wall_tower}\n");
    }
    // Installed Ares 10024520 (hook 0x505360) checks generic groups through
    // ListContainsAll10008370, whose POWER members come from [General]
    // PrerequisitePower rather than the stock [AI] BuildPower family; name the
    // same member so BUNK's POWER meets the native run's answer. Ares coverage:
    // `base_plan_generation::ares_tests::generic_stock_groups_replace_ai_families_and_ignore_alternates`.
    if crate::rules::ares_switch::ares_way() {
        text += "PrerequisitePower=POWR\n";
    }
    text += &format!(
        "[AI]\n{DEFENSE_AI}{DEFENSE_COUNTRIES}[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n{}",
        defense_building_types()
    );
    RuleSet::from_ini(&IniFile::from_str(&text)).unwrap()
}

fn node(value: &Value) -> BasePlanNode {
    BasePlanNode {
        type_or_control: int(&value[0]) as i32,
        packed_cell: pack_base_plan_cell(int(&value[1]) as i32, int(&value[2]) as i32),
        filled: false,
        retry_count: 0,
    }
}

/// Checks one native choice (`row`) against `choice`: the draws and the site
/// search call (type, key, argument and the grid the key reads) in native
/// order, then, given the native site, the result and the node writes.
/// Whether it placed a defense.
fn check_choice(row: &Value, choice: &DefenseChoice, nodes: Vec<BasePlanNode>) -> bool {
    let mut plan = crate::sim::base_plan::BasePlanState::default();
    plan.set_nodes_for_test(nodes);
    let label = row["label"].as_str().unwrap();
    let events = row["events"].as_array().unwrap();
    let draw_events = events
        .iter()
        .filter(|event| event[0] == "draw")
        .map(|event| {
            event.as_array().unwrap()[1..]
                .iter()
                .map(|v| int(v) as i32)
                .collect()
        })
        .collect();
    let mut draws = Draws::new(label, draw_events);
    let pick = choice.pick(|low, high| draws.draw(low, high));
    draws.finish();
    let site_calls: Vec<&Value> = events.iter().filter(|event| event[0] == "site").collect();
    let index = int(&row["index"]) as usize;
    let placed = match pick {
        None => {
            assert!(site_calls.is_empty(), "{label}: native searched a site");
            false
        }
        Some(pick) => {
            let [call] = site_calls[..] else {
                panic!("{label}: native made {} site calls", site_calls.len());
            };
            assert_eq!(
                (
                    i64::from(pick.place.base_plan_type_index),
                    int(&call[2]),
                    i64::from(pick.argument)
                ),
                (int(&call[1]), 0x0050_5FD0, int(&call[3])),
                "{label}: site search"
            );
            assert_eq!(
                pick.grid.cells(),
                ints(&call[4]).as_slice(),
                "{label}: grid"
            );
            let site = cell(&row["site"]);
            if site == (0, 0) {
                false
            } else {
                plan.place_defense(
                    index,
                    pick.defense.base_plan_type_index,
                    pack_base_plan_cell(i32::from(site.0), i32::from(site.1)),
                );
                true
            }
        }
    };
    assert_eq!(i64::from(placed), int(&row["result"]), "{label}");
    let after: Vec<BasePlanNode> = row["nodes_after"]
        .as_array()
        .unwrap()
        .iter()
        .map(node)
        .collect();
    assert_eq!(plan.nodes(), after.as_slice(), "{label}");
    assert_eq!(int(&row["grid_after"]), 0, "{label}");
    placed
}

fn row_nodes(row: &Value) -> Vec<BasePlanNode> {
    row["nodes"].as_array().unwrap().iter().map(node).collect()
}

/// Whole choices from the oracle's inputs.
#[test]
fn whole_choices_match_native() {
    let oracle = oracle();
    let choices = rows(&oracle, "choose");
    let mut placed = 0;
    for row in choices {
        let rules = defense_rules(row["wall_tower"].as_str());
        let country = rules.trigger_house_type_index("C3").unwrap();
        let buildings = row["buildings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|building| {
                let ty = rules.object(building[0].as_str().unwrap()).unwrap();
                CoverBuilding::plain(cell(&building[1]), ty)
            })
            .collect();
        let nodes = row_nodes(row);
        let choice = DefenseChoice {
            rules: &rules,
            center: cell(&row["center"]),
            bounds: rect(&row["rect"]),
            buildings,
            country_bit: country_bit(country),
            tech_level: int(&row["tech"]) as i32,
            candidates: DefenseChoice::candidate_pool(&rules, int(&row["side"]) as i32, |object| {
                object.tech_level
            }),
            cost_factors: None,
            enemy: (int(&row["enemy"]) != -1).then(|| force_values(&row["values"])),
            fudge: ints(&row["fudge"])[int(&row["difficulty"]) as usize],
            node_type: nodes[int(&row["index"]) as usize].type_or_control,
        };
        placed += usize::from(check_choice(row, &choice, nodes));
    }
    assert!(
        choices.len() >= 50 && placed >= 30,
        "{} choices, {placed} placed",
        choices.len()
    );
}

/// The inputs as production state holds them, for native row `random 16`:
/// the house's buildings placed through Unlimbo (House+0x68 order, their
/// cells), the enemy's force values from its objects' Added_To_Game, the
/// fudge at the house's difficulty, and its centre, reserved bounds, side,
/// tech level, country and node. The arena is smaller than the row's map, so
/// every cell moves 10 back along both axes; the choice reads cells only
/// relative to the centre and the bounds, and writes the site it is given.
#[test]
fn production_state_feeds_the_choice_as_native() {
    const SHIFT: i16 = 10;
    let oracle = oracle();
    let row = rows(&oracle, "choose")
        .iter()
        .find(|row| row["label"] == "random 16")
        .unwrap();
    let [infantry, vehicles, air] = ints(&row["values"])[..] else {
        panic!("three values");
    };
    let fudge = ints(&row["fudge"]);
    const DRIVE: &str = "{4A582741-9839-11d1-B709-00A024DDAFD1}";
    let text = format!(
        "[General]\nWallTower={}\n[AI]\n{DEFENSE_AI}AIForcePredictionFudge={},{},{}\n\
         {DEFENSE_COUNTRIES}[InfantryTypes]\n0=INF\n[VehicleTypes]\n0=VEH\n1=FLYER\n\
         [AircraftTypes]\n[INF]\nStrength=100\nCost={infantry}\n\
         [VEH]\nStrength=100\nCost={vehicles}\nSpeed=5\nLocomotor={DRIVE}\n\
         [FLYER]\nStrength=100\nCost={air}\nConsideredAircraft=yes\nSpeed=5\n\
         Locomotor={DRIVE}\n{}",
        row["wall_tower"].as_str().unwrap(),
        fudge[0],
        fudge[1],
        fudge[2],
        defense_building_types()
    );
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&text)).unwrap();
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let owner = sim.interner.intern("Computer");
    let country = sim.interner.intern("C3");
    let enemy = sim.interner.intern("C0");
    let (x, y) = cell(&row["center"]);
    let (left, top, width, height) = rect(&row["rect"]);
    let mut house = HouseState::new(
        owner,
        int(&row["side"]) as i32,
        Some(country),
        false,
        0,
        int(&row["tech"]) as i32,
    );
    house.set_difficulty_for_test(
        HouseDifficulty::from_native(int(&row["difficulty"]) as i32).unwrap(),
    );
    house.set_base_plan_center_for_test(((x - SHIFT) as u16, (y - SHIFT) as u16));
    house.base_plan_mut().set_nodes_for_test(row_nodes(row));
    house.set_enemy_house_for_test(Some(enemy));
    house.project_country_mults(&rules, &sim.interner);
    sim.houses.register(house);
    let mut enemy_house = HouseState::new(enemy, 1, None, false, 0, 10);
    enemy_house.project_country_mults(&rules, &sim.interner);
    sim.houses.register(enemy_house);
    for building in row["buildings"].as_array().unwrap() {
        let (x, y) = cell(&building[1]);
        let name = building[0].as_str().unwrap();
        sim.spawn_object(
            name,
            "Computer",
            (x - SHIFT) as u16,
            (y - SHIFT) as u16,
            0,
            &rules,
        )
        .unwrap_or_else(|| panic!("{name} spawns"));
    }
    for (index, kind) in ["INF", "VEH", "FLYER"].into_iter().enumerate() {
        sim.spawn_object(kind, "C0", 14 + 2 * index as u16, 14, 0, &rules)
            .unwrap_or_else(|| panic!("{kind} spawns"));
    }
    // The row's bounds are the reservation the native call read; the spawns
    // above marked the arena's own.
    let reservation = sim.houses.get_mut(&owner).unwrap().base_reservation_mut();
    *reservation = Default::default();
    reservation.update_bounds(
        left - i32::from(SHIFT),
        top - i32::from(SHIFT),
        width,
        height,
    );

    let choice = DefenseChoice::of_house(
        &sim.substrate.entities,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.houses,
        &rules,
        owner,
        int(&row["index"]) as usize,
    )
    .expect("the house's choice");
    assert_eq!(choice.buildings.len(), 9, "every building is the house's");
    assert!(check_choice(row, &choice, row_nodes(row)));
}

/// RA2 (`AI_ChooseNextProduction @ 0x004F1190`): no `[AI] *BaseDefenses=`
/// list, values from the weapons (`0x0045EAA0`), a third each with no threat
/// draws (`0x004F1541`), and each weight its value plus `10000 / Cost_Of`
/// the house (`0x004F197E..0x004F19BD`), here at half price. Without
/// defenses the gaps tie, so infantry is preferred; its candidates are every
/// BuildingType first to last (`0x004F2190`): PILL (60 + 40) then TESL
/// (60 + 13).
#[test]
fn ra2_choice_walks_every_building_type_and_weighs_cost() {
    let text = "[AI]\nMaximumBaseDefenseValue=60\n\
        [Countries]\n0=C0\n[C0]\nParentCountry=C0\nCostBuildingsMult=0.5\nCostDefensesMult=0.5\n\
        [InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n\
        [BuildingTypes]\n0=POWR\n1=FLAK\n2=PILL\n3=TESL\n\
        [POWR]\nStrength=100\nOwner=C0\nTechLevel=1\n\
        [FLAK]\nStrength=100\nIsBaseDefense=yes\nOwner=C0\nTechLevel=1\nCost=1000\nPrimary=Flak\n\
        [PILL]\nStrength=100\nIsBaseDefense=yes\nOwner=C0\nTechLevel=1\nCost=500\nPrimary=Gun\n\
        [TESL]\nStrength=100\nIsBaseDefense=yes\nOwner=C0\nTechLevel=1\nCost=1500\nPrimary=Zap\n\
        [Flak]\nDamage=40\nROF=20\nProjectile=Up\nWarhead=HE\n\
        [Gun]\nDamage=30\nROF=20\nProjectile=Flat\nWarhead=HE\n\
        [Zap]\nDamage=100\nROF=20\nProjectile=Flat\nWarhead=HE\n\
        [Up]\nAA=yes\nAG=no\n[Flat]\nAA=no\nAG=yes\n\
        [HE]\nVerses=100%,100%,100%,90%,50%,100%,100%,100%,100%,100%,100%\n";
    crate::util::ra2_launch::set_override(true);
    let rules = RuleSet::from_ini(&IniFile::from_str(text));
    crate::util::ra2_launch::clear_override();
    let rules = rules.unwrap();
    let values = |id: &str| {
        let ty = rules.object(id).unwrap();
        [
            ty.anti_air_value,
            ty.anti_armor_value,
            ty.anti_infantry_value,
        ]
    };
    // base = ftol(Damage / (ROF * 0.025)): 80, 60 and 200 (capped at 60).
    assert_eq!(values("FLAK"), [60, 0, 0]);
    assert_eq!(values("PILL"), [0, 30, 60]);
    assert_eq!(values("TESL"), [0, 60, 60]);
    let choice = ra2_house_choice(&rules, "C0", 10, (5, 5), (0, 0, 10, 10), &[]);
    let mut asked = Vec::new();
    let pick = choice
        .pick(|low, high| {
            asked.push((low, high));
            101
        })
        .expect("a defense");
    assert_eq!(asked, [(1, 173)], "no threat draws, one weighted draw");
    assert_eq!(pick.defense.id, "TESL");
}

/// House `Computer` of `country` (side 0, `tech` level) as production state
/// holds it, and its choice for plan node 0 ([`DefenseChoice::of_house`]):
/// each of `buildings` (type, cell, upgrade slots) placed through Unlimbo on
/// the arena, the plan `center`, the reserved `bounds` and the country's
/// `Cost*Mult=`; no enemy.
fn ra2_house_choice<'r>(
    rules: &'r RuleSet,
    country: &str,
    tech: i32,
    center: (u16, u16),
    bounds: (i32, i32, i32, i32),
    buildings: &[(&str, (u16, u16), [Option<&str>; 3])],
) -> DefenseChoice<'r> {
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_ground(&mut sim, rules);
    let owner = sim.interner.intern("Computer");
    let country = sim.interner.intern(country);
    let mut house = HouseState::new(owner, 0, Some(country), false, 0, tech);
    house.set_base_plan_center_for_test(center);
    house.base_plan_mut().set_nodes_for_test(vec![BasePlanNode {
        type_or_control: -1,
        packed_cell: pack_base_plan_cell(i32::from(center.0), i32::from(center.1) + 3),
        filled: false,
        retry_count: 0,
    }]);
    house.project_country_mults(rules, &sim.interner);
    sim.houses.register(house);
    for &(name, (x, y), upgrades) in buildings {
        let id = sim
            .spawn_object(name, "Computer", x, y, 0, rules)
            .unwrap_or_else(|| panic!("{name} spawns"));
        let upgrades = upgrades.map(|upgrade| upgrade.map(|name| sim.interner.intern(name)));
        let count = upgrades.iter().flatten().count() as i8;
        if count > 0 {
            sim.substrate
                .entities
                .get_mut(id)
                .unwrap()
                .set_building_upgrades_for_test(count, upgrades);
        }
    }
    let reservation = sim.houses.get_mut(&owner).unwrap().base_reservation_mut();
    *reservation = Default::default();
    reservation.update_bounds(bounds.0, bounds.1, bounds.2, bounds.3);
    let choice = DefenseChoice::of_house(
        &sim.substrate.entities,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.houses,
        rules,
        owner,
        0,
    )
    .expect("the house's choice");
    assert_eq!(
        choice.buildings.len(),
        buildings.len(),
        "every building is the house's"
    );
    choice
}

/// game.exe's `AI_ChooseNextProduction @ 0x004F1190` executed on retail RA2
/// `rules.ini` (`tools/ra2_ai_oracle/base_defense_choice.json`: house node 0, no threat
/// cells, the Scenario RNG seeded and drawn `prerolls` times), replayed on
/// the house's production state: the quadrant sums, through the building
/// getters with their upgrade slots and the values some cases write, the
/// gaps, the candidate lists, the draws, the pick with twice the weakest
/// quadrant, and the RNG cursor after.
#[test]
fn ra2_choices_match_native_execution() {
    let Some(bytes) = crate::rules::retail_ini_fixture::retail_archive_bytes("rules.ini") else {
        return;
    };
    let ini = IniFile::from_bytes(&bytes).expect("RA2 rules.ini parses");
    crate::util::ra2_launch::set_override(true);
    let retail = RuleSet::from_ini(&ini);
    crate::util::ra2_launch::clear_override();
    let retail = retail.expect("the rules read");
    let oracle = crate::test_fixture::json("tools/ra2_ai_oracle/base_defense_choice.json");
    let cases = oracle["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 20);
    const SHIFT: i64 = 34;
    for row in cases {
        let label = format!("{} seed {}", row["name"].as_str().unwrap(), row["seed"]);
        let written;
        let rules = match row["values"].as_object() {
            Some(values) => {
                let mut rules = retail.clone();
                for (id, values) in values {
                    rules.set_base_defense_values_for_test(id, ints(values).try_into().unwrap());
                }
                written = rules;
                &written
            }
            None => &retail,
        };
        // The arena is smaller than the cases' map: every cell moves 34
        // back along both axes, as the choice reads cells only relative to
        // the centre and the bounds.
        let shift = |value: &Value| (int(value) - SHIFT) as u16;
        let buildings: Vec<_> = row["buildings"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            .map(|(index, building)| {
                let slots = &row["upgrades"][index.to_string()];
                (
                    building[0].as_str().unwrap(),
                    (shift(&building[1]), shift(&building[2])),
                    std::array::from_fn(|slot| slots[slot].as_str()),
                )
            })
            .collect();
        let center = (shift(&row["center"][0]), shift(&row["center"][1]));
        let choice = ra2_house_choice(
            rules,
            row["country"].as_str().unwrap(),
            int(&row["tech"]) as i32,
            center,
            (i32::from(center.0) - 15, i32::from(center.1) - 15, 30, 30),
            &buildings,
        );

        let (_, sums) = choice.coverage();
        let native_sums: Vec<Vec<i32>> = row["sums"].as_array().unwrap().iter().map(ints).collect();
        for (quadrant, native) in native_sums.iter().enumerate() {
            let sums: Vec<i32> = (0..3).map(|category| sums[category][quadrant]).collect();
            assert_eq!(&sums, native, "{label}: quadrant {quadrant} sums");
        }
        let (weakest, gaps) = choice.weakest_and_gaps(&sums, &mut |_, _| panic!("no threat draw"));
        let native_gaps: Vec<u32> = row["gaps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|bits| {
                u32::from_str_radix(bits.as_str().unwrap().trim_start_matches("0x"), 16).unwrap()
            })
            .collect();
        assert_eq!(
            gaps.map(|gap| gap.bits()).to_vec(),
            native_gaps,
            "{label}: gaps"
        );
        let owned = choice.owned_types();
        if let Some(native) = row["candidates"].as_array() {
            for (category, native) in Category::ALL.into_iter().zip(native) {
                let ids: Vec<&str> = choice
                    .candidates(category, &owned)
                    .iter()
                    .map(|ty| ty.id.as_str())
                    .collect();
                let native: Vec<&str> = native
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|id| id.as_str().unwrap())
                    .collect();
                assert_eq!(ids, native, "{label}: {category:?} candidates");
            }
        }

        let mut rng = SimRng::new(int(&row["seed"]) as u64);
        for _ in 0..int(&row["prerolls"]) {
            rng.next_range_i32_inclusive(0, 99);
        }
        let mut asked = Vec::new();
        let pick = choice.pick(|low, high| {
            let answer = rng.next_range_i32_inclusive(low, high);
            asked.push(vec![low, high, answer]);
            answer
        });
        let native_asked: Vec<Vec<i32>> =
            row["draws"].as_array().unwrap().iter().map(ints).collect();
        assert_eq!(asked, native_asked, "{label}: draws");
        assert_eq!(
            pick.map(|pick| (pick.defense.id.as_str(), pick.argument)),
            row["chosen"]
                .as_str()
                .map(|id| (id, 2 * int(&row["quadrant"]) as i32)),
            "{label}: pick"
        );
        if row["chosen"].is_string() {
            assert_eq!(
                weakest,
                Some(int(&row["quadrant"]) as usize),
                "{label}: weakest"
            );
        }
        let state = rng.logical_state();
        assert_eq!(
            vec![state.index_a, state.index_b],
            ints(&row["rng_after"]),
            "{label}: RNG cursor"
        );
    }
}

/// A Yuri's Revenge house `Computer` of country `C0` playing `profile`, with
/// a power plant at its plan center and one open defense node: every side's
/// `[AI] *BaseDefenses=` list names a tank bunker (`Bunker=yes`) and a
/// pillbox, both good against armor; no enemy.
fn tank_bunker_house(
    rules: &RuleSet,
    profile: crate::rules::vera_ai::AiProfile,
) -> (Simulation, InternedId) {
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_ground(&mut sim, rules);
    let owner = sim.interner.intern("Computer");
    let country = sim.interner.intern("C0");
    let mut house = HouseState::new(owner, 0, Some(country), false, 0, 10);
    house.set_difficulty_for_test(HouseDifficulty::Hard);
    house.play_ai_profile(profile, rules, 0, 0);
    house.set_base_plan_center_for_test((10, 10));
    house.base_plan_mut().set_nodes_for_test(vec![BasePlanNode {
        type_or_control: -1,
        packed_cell: pack_base_plan_cell(10, 13),
        filled: false,
        retry_count: 0,
    }]);
    house.project_country_mults(rules, &sim.interner);
    sim.houses.register(house);
    sim.spawn_object("POWR", "Computer", 10, 10, 0, rules)
        .expect("POWR spawns");
    let reservation = sim.houses.get_mut(&owner).unwrap().base_reservation_mut();
    *reservation = Default::default();
    reservation.update_bounds(0, 0, 20, 20);
    // The ring of cells around the power plant's reservation that the site
    // search walks.
    for x in 8..=12 {
        for y in 8..=12 {
            if x == 8 || x == 12 || y == 8 || y == 12 {
                reservation.append_perimeter_cell_if_absent(pack_base_plan_cell(x, y));
            }
        }
    }
    (sim, owner)
}

/// [`tank_bunker_house`]'s choice for its plan node 0.
fn tank_bunker_choice<'r>(
    rules: &'r RuleSet,
    profile: crate::rules::vera_ai::AiProfile,
) -> DefenseChoice<'r> {
    let (sim, owner) = tank_bunker_house(rules, profile);
    DefenseChoice::of_house(
        &sim.substrate.entities,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.houses,
        rules,
        owner,
        0,
    )
    .expect("the house's choice")
}

fn tank_bunker_rules() -> RuleSet {
    let lists = "TBNK,PILL";
    let text = format!(
        "[AI]\nAlliedBaseDefenses={lists}\nSovietBaseDefenses={lists}\nThirdBaseDefenses={lists}\n\
         BuildPower=POWR\n\
         [Countries]\n0=C0\n[C0]\nParentCountry=C0\n\
         [InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n\
         [BuildingTypes]\n0=POWR\n1=TBNK\n2=PILL\n\
         [POWR]\nStrength=500\nOwner=C0\nTechLevel=1\n\
         [TBNK]\nStrength=1000\nBunker=yes\nIsBaseDefense=yes\nOwner=C0\nTechLevel=1\n\
         AntiAirValue=0\nAntiArmorValue=25\nAntiInfantryValue=10\n\
         [PILL]\nStrength=500\nIsBaseDefense=yes\nOwner=C0\nTechLevel=1\n\
         AntiAirValue=0\nAntiArmorValue=20\nAntiInfantryValue=25\n"
    );
    RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&text)).unwrap()
}

/// VERA improvement (`SkipTankBunkers=`): the VERA AI commander's seat
/// (`vera_ai_adaptive.ini` turns the key on) leaves the tank bunker out of
/// the types its base-defense choice walks; the historical commander
/// (`vera_ai.ini` keeps it off) and the Original AI keep it.
#[test]
fn a_vera_ai_commander_leaves_tank_bunkers_out_of_its_defense_candidates() {
    use crate::rules::vera_ai::AiProfile;
    let rules = tank_bunker_rules();
    for (profile, bunkers) in [
        (AiProfile::Adaptive, false),
        (AiProfile::Vera, true),
        (AiProfile::Original, true),
    ] {
        let choice = tank_bunker_choice(&rules, profile);
        let names: Vec<&str> = choice
            .candidates
            .iter()
            .map(|(object, _)| object.id.as_str())
            .collect();
        assert!(names.contains(&"PILL"), "{profile:?}: {names:?}");
        assert_eq!(names.contains(&"TBNK"), bunkers, "{profile:?}: {names:?}");
    }
}

/// The choice through to its pick: whatever the draws, VERA AI's commander
/// builds the pillbox where the historical commander, preferring armor
/// with nothing built yet, sometimes builds the tank bunker it never fills.
#[test]
fn a_vera_ai_commander_never_picks_a_tank_bunker() {
    use crate::rules::vera_ai::AiProfile;
    let rules = tank_bunker_rules();
    for (profile, bunker_picked) in [(AiProfile::Adaptive, false), (AiProfile::Vera, true)] {
        let choice = tank_bunker_choice(&rules, profile);
        let picks: Vec<String> = [0, 1, 7, 50, 99, 1000]
            .into_iter()
            .filter_map(|offset| {
                choice
                    .pick(|low, high| (low + offset).min(high))
                    .map(|pick| pick.defense.id.clone())
            })
            .collect();
        assert!(!picks.is_empty(), "{profile:?}");
        assert_eq!(
            picks.iter().any(|id| id == "TBNK"),
            bunker_picked,
            "{profile:?}: {picks:?}"
        );
    }
}

/// A Yuri's Revenge house `Computer` of country `C0` playing `profile`, with
/// a power plant (Power=500) at its plan center, `standing` buildings of its
/// own and `nodes`; every side's `[AI] *BaseDefenses=` list is `lists`; no
/// enemy (`TowerCaps=`).
fn tower_house(
    rules: &RuleSet,
    profile: crate::rules::vera_ai::AiProfile,
    standing: &[(&str, (u16, u16))],
    nodes: Vec<BasePlanNode>,
) -> (Simulation, InternedId) {
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_ground(&mut sim, rules);
    let owner = sim.interner.intern("Computer");
    let country = sim.interner.intern("C0");
    let mut house = HouseState::new(owner, 0, Some(country), false, 0, 10);
    house.set_difficulty_for_test(HouseDifficulty::Hard);
    house.play_ai_profile(profile, rules, 0, 0);
    house.set_base_plan_center_for_test((10, 10));
    house.base_plan_mut().set_nodes_for_test(nodes);
    house.project_country_mults(rules, &sim.interner);
    sim.houses.register(house);
    sim.spawn_object("POWR", "Computer", 10, 10, 0, rules)
        .expect("POWR spawns");
    for &(name, (x, y)) in standing {
        sim.spawn_object(name, "Computer", x, y, 0, rules)
            .expect("a standing building spawns");
    }
    let reservation = sim.houses.get_mut(&owner).unwrap().base_reservation_mut();
    *reservation = Default::default();
    reservation.update_bounds(0, 0, 20, 20);
    for x in 8..=12 {
        for y in 8..=12 {
            if x == 8 || x == 12 || y == 8 || y == 12 {
                reservation.append_perimeter_cell_if_absent(pack_base_plan_cell(x, y));
            }
        }
    }
    (sim, owner)
}

/// One open generic defense node.
fn open_defense_node() -> Vec<BasePlanNode> {
    vec![BasePlanNode {
        type_or_control: -1,
        packed_cell: pack_base_plan_cell(10, 13),
        filled: false,
        retry_count: 0,
    }]
}

/// A power plant, a flak cannon (hits aircraft only, draws 50), a prism
/// tower (1500, draws 75) and a pillbox, listed as `lists`.
fn tower_rules(lists: &str) -> RuleSet {
    let text = format!(
        "[AI]\nAlliedBaseDefenses={lists}\nSovietBaseDefenses={lists}\nThirdBaseDefenses={lists}\n\
         BuildPower=POWR\n\
         [Countries]\n0=C0\n[C0]\nParentCountry=C0\n\
         [InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n\
         [BuildingTypes]\n0=POWR\n1=FLAK\n2=PRISM\n3=PILL\n4=PSYT\n5=SILO\n\
         [Warheads]\n0=AP\n\
         [POWR]\nStrength=500\nOwner=C0\nTechLevel=1\nPower=500\n\
         [FLAK]\nStrength=900\nCost=1000\nPower=-50\nIsBaseDefense=yes\nOwner=C0\nTechLevel=1\n\
         Primary=FlakGun\nAntiAirValue=25\nAntiArmorValue=0\nAntiInfantryValue=0\n\
         [PRISM]\nStrength=600\nCost=1500\nPower=-75\nIsBaseDefense=yes\nOwner=C0\nTechLevel=1\n\
         Primary=Gun\nAntiAirValue=0\nAntiArmorValue=25\nAntiInfantryValue=25\n\
         [PSYT]\nBuildCat=Combat\nStrength=600\nCost=1500\nPower=-100\nOwner=C0\nTechLevel=1\n\
         Primary=Gun\nAntiAirValue=0\nAntiArmorValue=25\nAntiInfantryValue=25\n\
         [SILO]\nBuildCat=Combat\nStrength=600\nCost=2000\nPower=-100\nOwner=C0\nTechLevel=1\n\
         [PILL]\nStrength=500\nCost=500\nIsBaseDefense=yes\nOwner=C0\nTechLevel=1\n\
         Primary=Gun\nAntiAirValue=0\nAntiArmorValue=10\nAntiInfantryValue=25\n\
         [FlakGun]\nDamage=50\nROF=20\nRange=8\nProjectile=FlakProj\nWarhead=AP\n\
         [Gun]\nDamage=90\nROF=65\nRange=6\nProjectile=Cannon\nWarhead=AP\n\
         [Cannon]\nAG=yes\n[FlakProj]\nAA=yes\nAG=no\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
    );
    RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&text)).unwrap()
}

/// The house's production step for its node 0 over `seeds` seeds: what it
/// planned there each time ("" when the choice failed).
fn tower_plans(
    rules: &RuleSet,
    profile: crate::rules::vera_ai::AiProfile,
    standing: &[(&str, (u16, u16))],
    seeds: u64,
) -> Vec<String> {
    (0..seeds)
        .map(|seed| {
            let (mut sim, owner) = tower_house(rules, profile, standing, open_defense_node());
            sim.scenario_rng = SimRng::new(seed);
            let planned = choose_next_production(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.base_reservations,
                &sim.substrate.entities,
                &sim.interner,
                &sim.type_tech_levels,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &mut sim.scenario_rng,
                &mut sim.houses,
                sim.map.zone_grid.as_ref(),
                sim.map.path_grid.as_deref(),
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                rules,
                owner,
                0,
            );
            if !planned {
                return String::new();
            }
            let node = sim.houses[&owner].base_plan().nodes()[0];
            rules
                .building_type_at(node.type_or_control)
                .map(|ty| ty.id.clone())
                .unwrap_or_default()
        })
        .collect()
}

#[test]
fn a_vera_ai_commander_caps_armed_combat_towers_without_the_defense_flag() {
    use crate::rules::vera_ai::AiProfile;
    let rules = tower_rules("PSYT");
    assert!(!rules.object("PSYT").unwrap().is_base_defense);
    let plans = |profile, building| tower_plans(&rules, profile, &[(building, (2, 2))], 4);
    assert!(
        plans(AiProfile::Adaptive, "PSYT")
            .iter()
            .all(String::is_empty)
    );
    assert!(
        plans(AiProfile::Adaptive, "SILO")
            .iter()
            .all(|id| id == "PSYT")
    );
    assert!(plans(AiProfile::Vera, "PSYT").iter().all(|id| id == "PSYT"));
}

/// VERA improvement (`TowerCaps=`), through the production step: with no
/// enemy aircraft seen, VERA AI's commander plans one flak cannon and no
/// second; the historical commander (`vera_ai.ini` keeps the key off)
/// plans a second.
#[test]
fn a_vera_ai_commander_plans_no_flak_past_the_air_threat() {
    use crate::rules::vera_ai::AiProfile;
    let rules = tower_rules("FLAK");
    let flak = [("FLAK", (2, 2))];
    assert!(
        tower_plans(&rules, AiProfile::Adaptive, &[], 4)
            .iter()
            .all(|id| id == "FLAK")
    );
    assert!(
        tower_plans(&rules, AiProfile::Adaptive, &flak, 4)
            .iter()
            .all(String::is_empty)
    );
    assert!(
        tower_plans(&rules, AiProfile::Vera, &flak, 4)
            .iter()
            .all(|id| id == "FLAK")
    );
}

/// VERA improvement (`TowerCaps=`), through the production step: with a
/// prism tower standing and no raid lately, VERA AI's commander plans no
/// second (the pillbox instead); with none, or for the historical
/// commander, it sometimes plans one.
#[test]
fn a_vera_ai_commander_plans_no_second_prism_tower_without_a_raid() {
    use crate::rules::vera_ai::AiProfile;
    let rules = tower_rules("PRISM,PILL");
    let one = [("PRISM", (2, 2))];
    let prisms = |profile, standing: &[(&str, (u16, u16))]| {
        let plans = tower_plans(&rules, profile, standing, 40);
        assert!(
            plans.iter().all(|id| id == "PRISM" || id == "PILL"),
            "{profile:?}: {plans:?}"
        );
        plans.iter().any(|id| id == "PRISM")
    };
    assert!(!prisms(AiProfile::Adaptive, &one));
    assert!(prisms(AiProfile::Adaptive, &[]));
    assert!(prisms(AiProfile::Vera, &one));
}

/// VERA improvement (`TowerCaps=`), through the production step: with two
/// pillboxes standing and no raid lately, VERA AI's commander plans no
/// third; with one, or for the historical commander, it does.
#[test]
fn a_vera_ai_commander_plans_no_third_pillbox_without_a_raid() {
    use crate::rules::vera_ai::AiProfile;
    let rules = tower_rules("PILL");
    let two = [("PILL", (2, 2)), ("PILL", (2, 17))];
    let plans =
        |profile, standing: &[(&str, (u16, u16))]| tower_plans(&rules, profile, standing, 4);
    assert!(
        plans(AiProfile::Adaptive, &two)
            .iter()
            .all(String::is_empty)
    );
    assert!(
        plans(AiProfile::Adaptive, &two[..1])
            .iter()
            .all(|id| id == "PILL")
    );
    assert!(plans(AiProfile::Vera, &two).iter().all(|id| id == "PILL"));
}

/// VERA improvement (`TowerCaps=`), through `AI_Choose_Building`: with two
/// pillboxes standing, no raid lately and only pillboxes to choose, VERA AI's
/// commander leaves its open defense node waiting in the plan (neither
/// filled with another defense nor dropped) and builds its next planned
/// building; with one pillbox, or for the historical commander, the node
/// takes a pillbox.
#[test]
fn a_vera_ai_commander_keeps_a_defense_node_waiting_past_the_caps() {
    use crate::rules::vera_ai::AiProfile;
    let rules = tower_rules("PILL");
    let powr = rules.building_type_index("POWR").unwrap();
    let pill = rules.building_type_index("PILL").unwrap();
    let choose = |profile, standing: &[(&str, (u16, u16))]| {
        let mut nodes = open_defense_node();
        nodes.push(BasePlanNode {
            type_or_control: powr,
            packed_cell: 0,
            filled: false,
            retry_count: 0,
        });
        let (mut sim, owner) = tower_house(&rules, profile, standing, nodes);
        let yard = sim
            .spawn_object("POWR", "Computer", 4, 4, 0, &rules)
            .unwrap();
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .set_build_const_order_for_test(vec![yard]);
        sim.scenario_rng = SimRng::new(3);
        crate::sim::ai_base_building::choose_building(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &sim.substrate,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.production,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &mut sim.scenario_rng,
            &mut sim.houses,
            sim.map.zone_grid.as_ref(),
            sim.map.path_grid.as_deref(),
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &sim.power_states,
            &sim.trigger_runtime,
            &sim.ext_modules,
            &rules,
            owner,
            None,
        );
        let house = &sim.houses[&owner];
        (
            house
                .base_plan()
                .nodes()
                .iter()
                .map(|node| node.type_or_control)
                .collect::<Vec<_>>(),
            house.ai_production().building_choice(),
        )
    };
    let two = [("PILL", (2, 2)), ("PILL", (2, 17))];
    assert_eq!(choose(AiProfile::Adaptive, &two), (vec![-1, powr], powr));
    assert_eq!(
        choose(AiProfile::Adaptive, &two[..1]),
        (vec![pill, powr], pill)
    );
    assert_eq!(choose(AiProfile::Vera, &two), (vec![pill, powr], pill));
}

/// VERA improvement (`TowerCaps=`), through `Find_Node`: a planned flak
/// cannon past the cap (one the commander asked for, or one that fell)
/// waits and the next open node goes first; under the cap, or for the
/// historical commander, it is the next.
#[test]
fn a_vera_ai_commander_waits_with_a_flak_node_past_the_cap() {
    use crate::rules::vera_ai::AiProfile;
    let rules = tower_rules("FLAK");
    let nodes = || {
        vec![
            BasePlanNode {
                type_or_control: rules.building_type_index("FLAK").unwrap(),
                packed_cell: 0,
                filled: false,
                retry_count: 0,
            },
            BasePlanNode {
                type_or_control: rules.building_type_index("PILL").unwrap(),
                packed_cell: 0,
                filled: false,
                retry_count: 0,
            },
        ]
    };
    let next = |profile, standing: &[(&str, (u16, u16))]| {
        let (mut sim, owner) = tower_house(&rules, profile, standing, nodes());
        crate::sim::ai_base_building::find_node(
            &sim.substrate,
            &sim.interner,
            &sim.session,
            &mut sim.houses,
            None,
            &rules,
            owner,
            -1,
            None,
        )
    };
    let flak = [("FLAK", (2, 2))];
    assert_eq!(next(AiProfile::Adaptive, &[]), Some(0));
    assert_eq!(next(AiProfile::Adaptive, &flak), Some(1));
    assert_eq!(next(AiProfile::Vera, &flak), Some(0));
}

/// The house's production step through its plan (`AI_ChooseNextProduction`,
/// its Scenario RNG, the site search and the node it fills): over many
/// seeds, VERA AI's commander plans only the pillbox where the historical
/// commander also plans the tank bunker.
#[test]
fn a_vera_ai_commander_plans_no_tank_bunker() {
    use crate::rules::vera_ai::AiProfile;
    let rules = tank_bunker_rules();
    for (profile, bunker_planned) in [(AiProfile::Adaptive, false), (AiProfile::Vera, true)] {
        let mut planned = Vec::new();
        for seed in 0..40 {
            let (mut sim, owner) = tank_bunker_house(&rules, profile);
            sim.scenario_rng = SimRng::new(seed);
            assert!(
                choose_next_production(
                    sim.playfield_bounds(),
                    sim.playfield_size_height(),
                    sim.object_placement_scope_depth(),
                    &sim.substrate.occupancy,
                    &sim.substrate.raw_cell_occupation,
                    &sim.substrate.base_reservations,
                    &sim.substrate.entities,
                    &sim.interner,
                    &sim.type_tech_levels,
                    &sim.terrain_objects,
                    &sim.session,
                    &sim.debug_tools,
                    &mut sim.scenario_rng,
                    &mut sim.houses,
                    sim.map.zone_grid.as_ref(),
                    sim.map.path_grid.as_deref(),
                    sim.map.resolved_terrain.as_ref(),
                    sim.map.overlay_grid.as_ref(),
                    &rules,
                    owner,
                    0,
                ),
                "{profile:?} seed {seed}: a defense is planned"
            );
            let node = sim.houses[&owner].base_plan().nodes()[0];
            planned.push(
                rules
                    .building_type_at(node.type_or_control)
                    .map(|ty| ty.id.clone())
                    .unwrap_or_default(),
            );
        }
        assert!(
            planned.iter().all(|id| id == "TBNK" || id == "PILL"),
            "{profile:?}: {planned:?}"
        );
        assert_eq!(
            planned.iter().any(|id| id == "TBNK"),
            bunker_planned,
            "{profile:?}: {planned:?}"
        );
    }
}
