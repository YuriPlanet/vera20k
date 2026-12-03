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
                (cell(&building[1]), ty)
            })
            .collect();
        let nodes = row_nodes(row);
        let choice = DefenseChoice {
            rules: &rules,
            center: cell(&row["center"]),
            bounds: rect(&row["rect"]),
            buildings,
            side_index: int(&row["side"]) as i32,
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
/// each of `buildings` (type and cell) placed through Unlimbo on the arena,
/// the plan `center`, the reserved `bounds` and the country's `Cost*Mult=`;
/// no enemy.
fn ra2_house_choice<'r>(
    rules: &'r RuleSet,
    country: &str,
    tech: i32,
    center: (u16, u16),
    bounds: (i32, i32, i32, i32),
    buildings: &[(&str, (u16, u16))],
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
    for &(name, (x, y)) in buildings {
        sim.spawn_object(name, "Computer", x, y, 0, rules)
            .unwrap_or_else(|| panic!("{name} spawns"));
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
/// `rules.ini` (house node 0, no threat cells, Scenario RNG seed 0): the draws
/// it asked with the answers it got, its pick and twice the weakest quadrant.
#[test]
fn ra2_choices_match_native_execution() {
    let Some(bytes) = crate::rules::retail_ini_fixture::retail_archive_bytes("rules.ini") else {
        return;
    };
    let ini = IniFile::from_bytes(&bytes).expect("RA2 rules.ini parses");
    crate::util::ra2_launch::set_override(true);
    let rules = RuleSet::from_ini(&ini);
    crate::util::ra2_launch::clear_override();
    let rules = rules.expect("the rules read");
    const SOVIET: [(&str, (i16, i16)); 5] = [
        ("NACNST", (50, 50)),
        ("NAPOWR", (46, 50)),
        ("NAHAND", (54, 50)),
        ("NARADR", (50, 46)),
        ("NAREFN", (50, 55)),
    ];
    const ALLIED: [(&str, (i16, i16)); 5] = [
        ("GACNST", (50, 50)),
        ("GAPOWR", (46, 50)),
        ("GAPILE", (54, 50)),
        ("GAAIRC", (50, 46)),
        ("GAREFN", (50, 55)),
    ];
    type Case = (
        &'static str,
        i32,
        Vec<(&'static str, (i16, i16))>,
        Vec<(i32, i32, i32)>,
        Option<(&'static str, i32)>,
    );
    let with = |base: &[(&'static str, (i16, i16))], more: &[(&'static str, (i16, i16))]| {
        base.iter().chain(more).copied().collect::<Vec<_>>()
    };
    let cases: [Case; 7] = [
        (
            "Russians",
            10,
            with(
                &SOVIET,
                &[
                    ("TESLA", (60, 50)),
                    ("TESLA", (40, 50)),
                    ("TESLA", (50, 40)),
                    ("TESLA", (50, 60)),
                    ("NALASR", (58, 52)),
                ],
            ),
            vec![],
            Some(("NAFLAK", 0)),
        ),
        (
            "Russians",
            10,
            with(
                &SOVIET,
                &[
                    ("NALASR", (50, 40)),
                    ("NALASR", (60, 50)),
                    ("NALASR", (50, 60)),
                    ("NALASR", (40, 50)),
                    ("NAFLAK", (51, 40)),
                    ("NAFLAK", (61, 50)),
                    ("NAFLAK", (51, 60)),
                    ("NAFLAK", (41, 50)),
                ],
            ),
            vec![(1, 105, 87)],
            Some(("TESLA", 0)),
        ),
        (
            "Russians",
            10,
            with(&SOVIET, &[("GACNST", (44, 44)), ("GAPILE", (44, 56))]),
            vec![(1, 292, 244)],
            Some(("GAPILL", 0)),
        ),
        (
            "Russians",
            10,
            with(&SOVIET, &[("NALASR", (55, 45))]),
            vec![(1, 146, 87)],
            Some(("TESLA", 0)),
        ),
        (
            "Americans",
            10,
            with(
                &ALLIED,
                &[
                    ("NASAM", (50, 60)),
                    ("NASAM", (52, 60)),
                    ("GAPILL", (50, 40)),
                ],
            ),
            vec![(1, 146, 87)],
            Some(("GAPILL", 2)),
        ),
        ("Russians", 1, SOVIET.to_vec(), vec![], Some(("NALASR", 0))),
        ("Russians", 10, vec![("NAPOWR", (46, 50))], vec![], None),
    ];
    for (number, (country, tech_level, buildings, draws, native)) in cases.into_iter().enumerate() {
        let choice = DefenseChoice {
            rules: &rules,
            center: (50, 50),
            bounds: (0, 0, 100, 100),
            buildings: buildings
                .iter()
                .map(|&(id, cell)| (cell, rules.object(id).expect("a retail building")))
                .collect(),
            side_index: 0,
            country_bit: country_bit(rules.trigger_house_type_index(country).unwrap()),
            tech_level,
            candidates: DefenseChoice::candidate_pool(&rules, 0, |object| object.tech_level),
            cost_factors: None,
            enemy: None,
            fudge: 0,
            node_type: -1,
        };
        let mut answers = draws.iter();
        let mut asked = Vec::new();
        let pick = choice.pick(|low, high| {
            asked.push((low, high));
            answers.next().map_or(low, |&(_, _, answer)| answer)
        });
        let native_asked: Vec<_> = draws.iter().map(|&(low, high, _)| (low, high)).collect();
        assert_eq!(asked, native_asked, "case {number}: draws");
        assert_eq!(
            pick.map(|pick| (pick.defense.id.as_str(), pick.argument)),
            native,
            "case {number}"
        );
    }
}
