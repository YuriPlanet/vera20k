//! A `CloakGenerator=` building's field through the whole frame: it grows
//! one ring per visit, cloaks its owner's units inside it and leaves the
//! others alone, and shrinks again when the generator goes offline.
use crate::rules::ruleset::RuleSet;
use crate::sim::world::Simulation;
use crate::sim::world::intern_rule_type_ids;

const GENERATOR: (u16, u16) = (10, 10);

fn scene() -> (Simulation, RuleSet) {
    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[General]\nCloakDelay=0\n\
         [BuildingTypes]\n0=CLOAKGEN\n1=HALL\n\
         [VehicleTypes]\n0=TANK\n1=SCANNER\n\
         [CLOAKGEN]\nStrength=500\nCloakGenerator=yes\nCloakRadiusInCells=3\n\
         [HALL]\nStrength=500\n\
         [SCANNER]\nStrength=300\nSpeed=4\nSensors=yes\n\
         [TANK]\nStrength=300\nSpeed=4\n",
    );
    let art = crate::rules::ini_parser::IniFile::from_str("[HALL]\nFoundation=3x3\n");
    let rules = RuleSet::from_ini_with_fixed_art_and_sounds_for_test(&ini, &art, &[]).unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0xC10A_6E4);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    (sim, rules)
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, owner: &str, cell: (u16, u16)) -> u64 {
    sim.spawn_object(kind, owner, cell.0, cell.1, 0, rules)
        .unwrap_or_else(|| panic!("{kind} spawns"))
}

fn run(sim: &mut Simulation, rules: &RuleSet, frames: usize) {
    for _ in 0..frames {
        sim.advance_tick(&[], Some(rules), None, None, 33);
    }
}

fn cloak_state(sim: &Simulation, id: u64) -> i32 {
    sim.substrate
        .entities
        .get(id)
        .and_then(|entity| entity.cloak())
        .map_or(0, |cloak| cloak.state())
}

fn field(sim: &Simulation, id: u64) -> (i8, i8) {
    let field = sim
        .substrate
        .entities
        .get(id)
        .unwrap()
        .building
        .gap_generator
        .cloak_field();
    (field.direction, field.radius)
}

fn in_field(sim: &Simulation, house: &str, cell: (u16, u16)) -> bool {
    let index = sim
        .houses
        .index_of(sim.interner.get(house).unwrap())
        .unwrap();
    sim.fog.is_cloaked_by_house(index as u8, cell.0, cell.1)
}

/// Every cell the field of a generator at [`GENERATOR`] covers at
/// `radius`.
fn covered(sim: &Simulation, house: &str) -> usize {
    (0..32)
        .flat_map(|y| (0..32).map(move |x| (x, y)))
        .filter(|&cell| in_field(sim, house, cell))
        .count()
}

#[test]
fn the_mask_is_a_filled_midpoint_circle_clipped_to_its_square() {
    let mut mask = vec![0; 9 * 9];
    super::fill_circle(&mut mask, 9, 1, 1);
    let cells: Vec<_> = (0..81).filter(|&at| mask[at] == 1).collect();
    // A plus around the centre (4, 4).
    assert_eq!(
        cells,
        vec![3 * 9 + 4, 4 * 9 + 3, 4 * 9 + 4, 4 * 9 + 5, 5 * 9 + 4]
    );

    let mut mask = vec![0; 9 * 9];
    super::fill_circle(&mut mask, 9, 0, 1);
    assert_eq!(mask.iter().filter(|&&value| value == 1).count(), 1);

    let mut mask = vec![0; 37 * 37];
    super::fill_circle(&mut mask, 37, 3, 1);
    assert_eq!(mask.iter().filter(|&&value| value == 1).count(), 37);

    // Wider than the mask: the circle is cut to the square.
    let mut mask = vec![0; 5 * 5];
    super::fill_circle(&mut mask, 5, 9, 1);
    assert!(mask.iter().all(|&value| value == 1));
}

#[test]
fn a_cloak_generator_cloaks_its_owners_units_in_its_field_and_lets_them_go_when_it_stops() {
    let (mut sim, rules) = scene();
    let generator = spawn(&mut sim, &rules, "CLOAKGEN", "Americans", GENERATOR);
    let near = spawn(&mut sim, &rules, "TANK", "Americans", (12, 10));
    let far = spawn(&mut sim, &rules, "TANK", "Americans", (16, 10));
    let rival = spawn(&mut sim, &rules, "TANK", "Russians", (10, 12));

    run(&mut sim, &rules, 30);
    assert_eq!(
        field(&sim, generator),
        (0, 3),
        "the field grew whole and rests"
    );
    assert_eq!(covered(&sim, "Americans"), 37, "a radius-3 midpoint circle");
    assert_eq!(covered(&sim, "Russians"), 0);
    assert!(in_field(&sim, "Americans", (13, 10)));
    assert!(!in_field(&sim, "Americans", (14, 10)));

    run(&mut sim, &rules, 120);
    assert_eq!(
        cloak_state(&sim, near),
        2,
        "a tank inside its own house's field cloaks"
    );
    assert_eq!(
        cloak_state(&sim, far),
        0,
        "outside the field nothing cloaks"
    );
    assert_eq!(
        cloak_state(&sim, rival),
        0,
        "another house's tank stays visible"
    );
    assert_eq!(
        cloak_state(&sim, generator),
        2,
        "the generator stands in its own field"
    );

    // Offline: the field shrinks one ring a visit and the tank reappears.
    sim.substrate
        .entities
        .get_mut(generator)
        .unwrap()
        .set_building_online_for_test(false);
    run(&mut sim, &rules, 30);
    assert_eq!(field(&sim, generator), (0, 0));
    assert_eq!(covered(&sim, "Americans"), 0);
    run(&mut sim, &rules, 120);
    assert_eq!(
        cloak_state(&sim, near),
        0,
        "out of the field the tank uncloaks"
    );
    assert_eq!(cloak_state(&sim, generator), 0);
}

#[test]
fn a_destroyed_cloak_generator_drops_its_field_at_once() {
    let (mut sim, rules) = scene();
    let generator = spawn(&mut sim, &rules, "CLOAKGEN", "Americans", GENERATOR);
    run(&mut sim, &rules, 30);
    assert_eq!(covered(&sim, "Americans"), 37);

    sim.uninit_with_context(generator, crate::sim::world::UninitContext::new(&rules));
    assert_eq!(covered(&sim, "Americans"), 0);
}

#[test]
fn a_captured_cloak_generator_drops_its_field_and_raises_it_for_the_new_owner() {
    let (mut sim, rules) = scene();
    let generator = spawn(&mut sim, &rules, "CLOAKGEN", "Americans", GENERATOR);
    run(&mut sim, &rules, 30);
    assert_eq!(covered(&sim, "Americans"), 37);

    let russians = sim.interner.get("Russians").unwrap();
    sim.change_owner_with_rules(
        generator,
        russians,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(
        covered(&sim, "Americans"),
        0,
        "the old owner's field drops at once"
    );
    run(&mut sim, &rules, 30);
    assert_eq!(
        covered(&sim, "Russians"),
        37,
        "and grows again for the new one"
    );
}

#[test]
fn a_shrinking_field_wakes_an_overlapping_generator_to_fill_the_shared_cells() {
    let (mut sim, rules) = scene();
    let west = spawn(&mut sim, &rules, "CLOAKGEN", "Americans", GENERATOR);
    let east = spawn(&mut sim, &rules, "CLOAKGEN", "Americans", (14, 10));
    run(&mut sim, &rules, 30);
    assert_eq!((field(&sim, west), field(&sim, east)), ((0, 3), (0, 3)));

    sim.substrate
        .entities
        .get_mut(west)
        .unwrap()
        .set_building_online_for_test(false);
    run(&mut sim, &rules, 30);
    assert_eq!(field(&sim, west), (0, 0));
    assert_eq!(field(&sim, east), (0, 3), "the east field grew whole again");
    assert!(
        in_field(&sim, "Americans", (12, 10)),
        "a shared cell is covered again"
    );
    assert!(
        !in_field(&sim, "Americans", (8, 10)),
        "the west field's own cells stay clear"
    );
}

#[test]
fn a_generator_already_online_when_an_older_save_loads_starts_its_missing_field() {
    let (mut sim, rules) = scene();
    let generator = spawn(&mut sim, &rules, "CLOAKGEN", "Americans", GENERATOR);
    sim.substrate
        .entities
        .get_mut(generator)
        .unwrap()
        .building
        .building_last_operational
        .set_for_test(true);
    assert_eq!(field(&sim, generator), (0, 0));
    run(&mut sim, &rules, 30);
    assert_eq!(field(&sim, generator), (0, 3));
    assert_eq!(covered(&sim, "Americans"), 37);
}

#[test]
fn building_uses_its_centre_at_the_edge_of_a_field() {
    let (mut sim, rules) = scene();
    spawn(&mut sim, &rules, "CLOAKGEN", "Americans", GENERATOR);
    let hall = spawn(&mut sim, &rules, "HALL", "Americans", (6, 9));
    run(&mut sim, &rules, 100);
    assert!(!in_field(&sim, "Americans", (6, 9)));
    assert!(in_field(&sim, "Americans", (7, 10)));
    assert_eq!(cloak_state(&sim, hall), 2, "the hall's centre is covered");
}

#[test]
fn building_stays_visible_beside_a_foreign_scanner_until_it_leaves() {
    let (mut sim, rules) = scene();
    let generator = spawn(&mut sim, &rules, "CLOAKGEN", "Americans", GENERATOR);
    let scanner = spawn(&mut sim, &rules, "SCANNER", "Russians", (11, 10));
    for _ in 0..100 {
        run(&mut sim, &rules, 1);
        assert_eq!(
            cloak_state(&sim, generator),
            0,
            "the scanner prevents even the start of a fade"
        );
    }
    assert!(in_field(&sim, "Americans", GENERATOR));
    sim.uninit_with_context(scanner, crate::sim::world::UninitContext::new(&rules));
    run(&mut sim, &rules, 100);
    assert_eq!(cloak_state(&sim, generator), 2);
}
