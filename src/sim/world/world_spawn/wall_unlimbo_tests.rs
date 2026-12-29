//! `BuildingClass::Unlimbo @ 0x00440580`'s arms that remove what the new
//! building stands on (`0x004405BC..0x00440770`, `0x00440A6D..0x00440B01`),
//! on the flat two-house arena. The rules text is this fixture's own.

use crate::rules::art_data::ArtRegistry;
use crate::rules::cncnet_client::CncnetClient;
use crate::rules::ini_parser::IniFile;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::recording_rules::RecordingRules;
use crate::rules::ruleset::RuleSet;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::CellObjectMember;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::world::Simulation;
use crate::sim::world::cell_content::cell_objects;

const RULES: &str = "[InfantryTypes]\n[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\n[AircraftTypes]\n\
     [BuildingTypes]\n0=TOWER\n1=GAWALL\n2=GATE\n3=POST\n4=FENCE\n5=MODWALL\n\
     [OverlayTypes]\n0=GASAND\n1=CYCL\n2=GAWALL\n3=MODWALL\n\
     [General]\nWallTower=TOWER\nGDIGateOne=GATE\n\
     [TOWER]\nStrength=500\n\
     [GATE]\nStrength=500\nGate=yes\n\
     [POST]\nStrength=500\nLaserFencePost=yes\n\
     [FENCE]\nStrength=300\nLaserFence=yes\n\
     [GASAND]\nWall=yes\n[CYCL]\n[GAWALL]\nStrength=300\nWall=yes\n\
     [MODWALL]\nStrength=300\nWall=yes\n\
     [Clear]\nBuildable=yes\nFloat=0%\n";

const ART: &str = "[TOWER]\nFoundation=1x1\n[GATE]\nFoundation=1x1\n[POST]\nFoundation=1x1\n\
     [FENCE]\nFoundation=1x1\n[GAWALL]\nFoundation=1x1\nToOverlay=GAWALL\n\
     [MODWALL]\nFoundation=1x1\nToOverlay=MODWALL\n";

const GAWALL: crate::rules::overlay_types::OverlayId = 2;
const MODWALL: crate::rules::overlay_types::OverlayId = 3;

fn arena() -> (Simulation, RuleSet, OverlayTypeRegistry) {
    arena_from(RULES)
}

fn arena_from(rules: &str) -> (Simulation, RuleSet, OverlayTypeRegistry) {
    arena_with_art(rules, ART)
}

fn arena_with_art(rules: &str, art: &str) -> (Simulation, RuleSet, OverlayTypeRegistry) {
    let ini = IniFile::from_str(rules);
    let art = IniFile::from_str(art);
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).expect("fixture rules");
    rules.install_art_data(ArtRegistry::from_ini(&art));
    let registry = OverlayTypeRegistry::from_ini(&ini, None);
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
    sim.map.overlay_grid = Some(OverlayGrid::new(32, 32));
    (sim, rules, registry)
}

/// Overlay identities are their physical list positions. Supply all slots up
/// to the Soviet wall (26) and let an ordinary building occupy one rules role.
fn connection_arena(role: &str, foundation: &str) -> (Simulation, RuleSet, OverlayTypeRegistry) {
    use std::fmt::Write;
    let mut overlays = String::from("3=MODWALL\n");
    for index in 4..26 {
        writeln!(overlays, "{index}=FILL{index}").unwrap();
    }
    overlays.push_str("26=NAWALL\n");
    let rules = RULES
        .replace("3=MODWALL\n", &overlays)
        .replace("WallTower=TOWER\nGDIGateOne=GATE", &format!("{role}=GATE"))
        + "[NAWALL]\nWall=yes\nStrength=100\nDamageLevels=3\n\
           [Warheads]\n0=DEMOLITION\n[DEMOLITION]\nWallAbsoluteDestroyer=yes\nCellSpread=0\n";
    let art = ART.replace(
        "[GATE]\nFoundation=1x1",
        &format!("[GATE]\nFoundation={foundation}"),
    );
    arena_with_art(&rules, &art)
}

#[test]
fn placed_gates_and_towers_connect_existing_walls_on_the_retail_sides() {
    // Executing gamemd 480510 for N/E/S/W gives masks A/5 for gate one/two,
    // F for the GDI tower, and zero for the other wall family.
    for (role, foundation, width, height, allied, soviet) in [
        ("GDIGateOne", "3x1", 3, 1, 0xA, 0),
        ("GDIGateTwo", "1x3", 1, 3, 0x5, 0),
        ("NodGateOne", "3x1", 3, 1, 0, 0xA),
        ("NodGateTwo", "1x3", 1, 3, 0, 0x5),
        ("WallTower", "1x1", 1, 1, 0xF, 0),
        ("GDIPowerPlant", "1x1", 1, 1, 0, 0),
    ] {
        for (wall, mask) in [(0, allied), (GAWALL, allied), (26, soviet)] {
            let (mut sim, rules, registry) = connection_arena(role, foundation);
            let sides = [
                ((10, 9), 4),
                ((10 + width, 10), 8),
                ((10, 10 + height), 1),
                ((9, 10), 2),
            ];
            let grid = sim.map.overlay_grid.as_mut().unwrap();
            for ((x, y), _) in sides {
                grid.place_overlay(x, y, wall, 0);
            }
            sim.spawn_object_with_overlay_registry(
                "GATE",
                "Americans",
                10,
                10,
                0,
                &rules,
                &registry,
            )
            .expect("gate or tower placed");
            let grid = sim.map.overlay_grid.as_ref().unwrap();
            for ((x, y), bit) in sides {
                let cell = grid.cell(x, y);
                assert_eq!(
                    (cell.overlay_id, cell.overlay_data),
                    (Some(wall), mask & bit),
                    "{role}, wall {wall}, cell ({x},{y})"
                );
            }
        }
    }
}

#[test]
fn damaged_wall_keeps_its_gate_connection_until_the_gate_is_destroyed() {
    use crate::map::overlay_mark::OverlayMarkOutcome;
    use crate::sim::combat::{RAD_NO_ATTACKER, world_receiver::apply_area_damage};
    use crate::sim::projectile::ProjectileCoord;

    let (mut sim, rules, registry) = connection_arena("GDIGateOne", "3x1");
    let gate = sim
        .spawn_object_with_overlay_registry("GATE", "Americans", 10, 10, 0, &rules, &registry)
        .unwrap();
    for cell in [(9, 10), (8, 10), (9, 9)] {
        assert_eq!(
            sim.mark_overlay_for_test(&rules, &registry, cell, GAWALL),
            OverlayMarkOutcome::Marked
        );
    }
    let grid = sim.map.overlay_grid.as_mut().unwrap();
    assert_eq!(grid.cell(9, 10).overlay_data, 0xB);
    grid.set_overlay_data(9, 10, 0x2B);
    let owner = sim.interner.get("Americans").unwrap();
    grid.set_wall_owner(9, 9, owner);
    assert!(sim.sell_wall_at_cell(
        owner.into(),
        None,
        9,
        9,
        false,
        &rules,
        &registry,
        &mut crate::sim::world::FrameEffects::empty()
    ));
    assert_eq!(
        sim.map
            .overlay_grid
            .as_ref()
            .unwrap()
            .cell(9, 10)
            .overlay_data,
        0x2A
    );
    let demolition = sim.interner.intern("DEMOLITION");
    apply_area_damage(
        &mut sim,
        &rules,
        Some(&registry),
        ProjectileCoord::new(8 * 256 + 128, 10 * 256 + 128, 0),
        200,
        rules.warhead("DEMOLITION").unwrap(),
        false,
        (RAD_NO_ATTACKER, None, demolition),
        &mut crate::sim::world::FrameEffects::empty(),
    );
    assert_eq!(
        sim.map
            .overlay_grid
            .as_ref()
            .unwrap()
            .cell(8, 10)
            .overlay_id,
        None
    );
    let end = sim.map.overlay_grid.as_ref().unwrap().cell(9, 10);
    assert_eq!((end.overlay_id, end.overlay_data), (Some(GAWALL), 0x22));

    sim.substrate
        .entities
        .health_mut_for_test(gate)
        .unwrap()
        .set_for_test(0);
    sim.techno_limbo_with_rules(gate, &rules);
    assert_eq!(
        sim.map
            .overlay_grid
            .as_ref()
            .unwrap()
            .cell(9, 10)
            .overlay_id,
        None
    );
}

/// `[AI] EWGates=`/`NSGates=` with Phobos on: `0x00480552` joins every wall
/// type to a listed gate's ends, and `0x00441053`/`0x004410E1` refresh those
/// ends when it is placed. gamemd joins no wall to a gate only listed there.
#[test]
fn phobos_joins_every_wall_to_a_listed_gate() {
    for (list, foundation, width, height, mask) in
        [("EWGates", "3x1", 3, 1, 0xA), ("NSGates", "1x3", 1, 3, 0x5)]
    {
        for wall in [0, GAWALL, MODWALL, 26] {
            for phobos in [false, true] {
                let (mut sim, mut rules, registry) = connection_arena("GDIPowerPlant", foundation);
                let gates = vec!["gate".to_string()];
                if list == "EWGates" {
                    rules.ew_gate_types = gates;
                } else {
                    rules.ns_gate_types = gates;
                }
                rules.set_phobos_for_test(phobos);
                let sides = [
                    ((10, 9), 4),
                    ((10 + width, 10), 8),
                    ((10, 10 + height), 1),
                    ((9, 10), 2),
                ];
                let grid = sim.map.overlay_grid.as_mut().unwrap();
                for ((x, y), _) in sides {
                    grid.place_overlay(x, y, wall, 0);
                }
                let gate = sim
                    .spawn_object_with_overlay_registry(
                        "GATE",
                        "Americans",
                        10,
                        10,
                        0,
                        &rules,
                        &registry,
                    )
                    .expect("gate placed");
                // Phobos hooks no removal: the walls keep their frames then.
                for removed in [false, true] {
                    if removed {
                        sim.substrate
                            .entities
                            .health_mut_for_test(gate)
                            .unwrap()
                            .set_for_test(0);
                        sim.techno_limbo_with_rules(gate, &rules);
                    }
                    let grid = sim.map.overlay_grid.as_ref().unwrap();
                    for ((x, y), bit) in sides {
                        let cell = grid.cell(x, y);
                        let joined = if phobos { mask & bit } else { 0 };
                        assert_eq!(
                            (cell.overlay_id, cell.overlay_data),
                            (Some(wall), joined),
                            "{list}, Phobos {phobos}, wall {wall}, ({x},{y}), removed {removed}"
                        );
                    }
                }
            }
        }
    }
}

/// A damaged Soviet wall between a listed gate and one other wall loses that
/// wall to an explosion. The gate alone keeps it standing with Phobos on.
#[test]
fn a_listed_gate_keeps_a_damaged_wall_standing_with_phobos_on() {
    use crate::map::overlay_mark::OverlayMarkOutcome;
    use crate::sim::combat::{RAD_NO_ATTACKER, world_receiver::apply_area_damage};
    use crate::sim::projectile::ProjectileCoord;

    for phobos in [false, true] {
        let (mut sim, mut rules, registry) = connection_arena("GDIPowerPlant", "3x1");
        rules.ew_gate_types = vec!["GATE".into()];
        rules.set_phobos_for_test(phobos);
        sim.spawn_object_with_overlay_registry("GATE", "Americans", 10, 10, 0, &rules, &registry)
            .unwrap();
        for cell in [(9, 10), (8, 10)] {
            assert_eq!(
                sim.mark_overlay_for_test(&rules, &registry, cell, 26),
                OverlayMarkOutcome::Marked
            );
        }
        let grid = sim.map.overlay_grid.as_mut().unwrap();
        let joined = if phobos { 0xA } else { 0x8 };
        assert_eq!(grid.cell(9, 10).overlay_data, joined);
        grid.set_overlay_data(9, 10, 0x20 | joined);
        let demolition = sim.interner.intern("DEMOLITION");
        apply_area_damage(
            &mut sim,
            &rules,
            Some(&registry),
            ProjectileCoord::new(8 * 256 + 128, 10 * 256 + 128, 0),
            200,
            rules.warhead("DEMOLITION").unwrap(),
            false,
            (RAD_NO_ATTACKER, None, demolition),
            &mut crate::sim::world::FrameEffects::empty(),
        );
        let grid = sim.map.overlay_grid.as_ref().unwrap();
        assert_eq!(grid.cell(8, 10).overlay_id, None);
        let end = grid.cell(9, 10);
        assert_eq!(end.overlay_id, phobos.then_some(26), "Phobos {phobos}");
        if phobos {
            assert_eq!(end.overlay_data, 0x22);
        }
    }
}

#[test]
fn wall_connections_walk_past_dead_buildings_and_skip_the_bridge_deck() {
    use crate::sim::cell_kernel::WallFamily;
    use crate::sim::occupancy::CellListInsertion::AppendBuilding;

    let (mut sim, rules, registry) = connection_arena("GDIGateOne", "1x1");
    let mut spawn = |x| {
        sim.spawn_object_with_overlay_registry("GATE", "Russians", x, 12, 0, &rules, &registry)
            .unwrap()
    };
    let (dead, deck, live) = (spawn(10), spawn(12), spawn(14));
    sim.substrate
        .entities
        .health_mut_for_test(dead)
        .unwrap()
        .set_for_test(0);
    let at = (17, 12);
    let connects = |sim: &Simulation| {
        sim.substrate
            .wall_buildings(&sim.interner, &rules)
            .connects(at, Some(WallFamily::Gdi), true)
    };
    sim.substrate.occupancy.add(
        at.0,
        at.1,
        dead,
        MovementLayer::Ground,
        None,
        AppendBuilding,
    );
    sim.substrate.occupancy.add(
        at.0,
        at.1,
        deck,
        MovementLayer::Bridge,
        None,
        AppendBuilding,
    );
    assert!(!connects(&sim));
    sim.substrate.occupancy.add(
        at.0,
        at.1,
        live,
        MovementLayer::Ground,
        None,
        AppendBuilding,
    );
    assert!(connects(&sim));
}

#[test]
fn destroying_the_only_supporting_tower_disconnects_a_damaged_wall() {
    let (mut sim, rules, registry) = connection_arena("WallTower", "1x1");
    let tower = sim
        .spawn_object_with_overlay_registry("GATE", "Russians", 10, 10, 0, &rules, &registry)
        .unwrap();
    let owner = sim.interner.get("Americans").unwrap();
    let grid = sim.map.overlay_grid.as_mut().unwrap();
    grid.place_owned_wall(9, 10, GAWALL, 0x22, owner);
    sim.substrate
        .entities
        .health_mut_for_test(tower)
        .unwrap()
        .set_for_test(0);
    sim.techno_limbo_with_rules(tower, &rules);
    assert_eq!(
        sim.map
            .overlay_grid
            .as_ref()
            .unwrap()
            .cell(9, 10)
            .overlay_id,
        None
    );
}

/// Places `ty` for the human house on its own GAWALL at (10, 10), beside a
/// second own wall at (11, 10), and returns the two cells' overlays.
fn overlays_after_placing_on_own_wall(
    ty: &str,
) -> [Option<crate::rules::overlay_types::OverlayId>; 2] {
    let (mut sim, rules, registry) = arena();
    let owner = sim.interner.get("Americans").unwrap();
    let grid = sim.map.overlay_grid.as_mut().unwrap();
    grid.place_owned_wall(10, 10, GAWALL, 0, owner);
    grid.place_owned_wall(11, 10, GAWALL, 0, owner);
    sim.spawn_object_with_overlay_registry(ty, "Americans", 10, 10, 0, &rules, &registry)
        .expect("the building stands on its owner's wall");
    let grid = sim.map.overlay_grid.as_ref().unwrap();
    [grid.cell(10, 10).overlay_id, grid.cell(11, 10).overlay_id]
}

#[test]
fn the_wall_tower_sells_its_owners_wall_under_it() {
    assert_eq!(
        overlays_after_placing_on_own_wall("TOWER"),
        [None, Some(GAWALL)]
    );
}

#[test]
fn a_gate_sells_its_owners_walls_under_its_foundation() {
    assert_eq!(
        overlays_after_placing_on_own_wall("GATE"),
        [None, Some(GAWALL)]
    );
}

/// Ares hook 0x00440709 (100156F0): the gate its placement hook lets stand on
/// its owner's wall of any `Wall=yes` overlay sells that wall, not only
/// GASAND, GAWALL and NAWALL.
#[test]
fn an_ares_gate_sells_its_owners_mod_wall_under_it() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    // A key only Ares reads switches Ares on.
    let rules = RULES.replace("[General]\n", "[General]\nDegrade.Enabled=no\n");
    let (mut sim, rules, registry) = arena_from(&rules);
    assert!(rules.ares_form());
    let owner = sim.interner.get("Americans").unwrap();
    let grid = sim.map.overlay_grid.as_mut().unwrap();
    grid.place_owned_wall(10, 10, MODWALL, 0, owner);
    sim.spawn_object_with_overlay_registry("GATE", "Americans", 10, 10, 0, &rules, &registry)
        .expect("an Ares gate stands on its owner's wall");
    assert_eq!(
        sim.map
            .overlay_grid
            .as_ref()
            .unwrap()
            .cell(10, 10)
            .overlay_id,
        None
    );
}

#[test]
fn a_laser_fence_post_removes_its_owners_fence_building_in_its_cell() {
    let (mut sim, rules, registry) = arena();
    let spawn = |sim: &mut Simulation, ty: &str| {
        sim.spawn_object_with_overlay_registry(ty, "Americans", 10, 10, 0, &rules, &registry)
    };
    spawn(&mut sim, "FENCE").expect("fence stands");
    let post = spawn(&mut sim, "POST").expect("the post shares its owner's fence cell");
    let buildings: Vec<_> = cell_objects(
        &sim.substrate.occupancy,
        &sim.terrain_objects,
        (10, 10),
        MovementLayer::Ground,
    )
    .filter(|member| match *member {
        CellObjectMember::Entity(id) => sim
            .substrate
            .entities
            .get(id)
            .is_some_and(|entity| entity.category().is_structure()),
        CellObjectMember::Terrain(_) => false,
    })
    .collect();
    assert_eq!(buildings, [CellObjectMember::Entity(post)]);
}

/// How a damaged wall loses its last connection without being hit.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Fall {
    /// Its neighbour is sold.
    Sale,
    /// A tower is built on its neighbour, which is sold for it.
    SaleUnderTower,
    /// The tower it leaned on is destroyed.
    TowerGone,
    /// A lone damaged wall of the map meets a new wall of another kind.
    WallPlaced,
    /// The same beside a wall end that a new tower refreshes.
    TowerPlaced,
}

/// Whether a tank aiming at the wall that falls still does.
fn aim_survives(fall: Fall, phobos: bool, client: Option<CncnetClient>) -> bool {
    use crate::sim::combat::TargetKind;
    let (mut sim, mut rules, registry) = connection_arena("WallTower", "1x1");
    rules.set_phobos_for_test(phobos);
    rules.set_recording_for_test(client.map(RecordingRules::new));
    let rules = &rules;
    let owner = sim.interner.get("Americans").unwrap();
    let place = |sim: &mut Simulation, ty: &str| {
        sim.spawn_object_with_overlay_registry(ty, "Americans", 10, 10, 0, rules, &registry)
    };
    let tower = (fall == Fall::TowerGone).then(|| place(&mut sim, "GATE").unwrap());
    let grid = sim.map.overlay_grid.as_mut().unwrap();
    // The bits of the low nibble: 2 leans on the wall to the east, 8 on the
    // one to the west.
    let wall = match fall {
        Fall::Sale | Fall::SaleUnderTower => {
            grid.place_owned_wall(10, 10, GAWALL, 0x02, owner);
            grid.place_owned_wall(11, 10, GAWALL, 0x28, owner);
            (11, 10)
        }
        Fall::TowerGone => {
            grid.place_owned_wall(9, 10, GAWALL, 0x22, owner);
            (9, 10)
        }
        Fall::WallPlaced => {
            grid.place_overlay(9, 10, 0, 0x10);
            (9, 10)
        }
        Fall::TowerPlaced => {
            grid.place_overlay(12, 10, 0, 0x10);
            (12, 10)
        }
    };
    // An undamaged wall to the north stays, though it is refreshed too.
    let kept = (10, 9);
    grid.place_owned_wall(kept.0, kept.1, GAWALL, 0, owner);
    for (id, cell) in [(901, wall), (902, kept)] {
        let mut tank =
            crate::sim::game_entity::GameEntity::test_default(id, "MTNK", "Americans", 4, 4);
        tank.set_type_ref_for_test(sim.interner.intern("MTNK"));
        sim.substrate.entities.insert(tank);
        sim.substrate
            .entities
            .status_mut_for_test(id)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(false);
        sim.substrate
            .entities
            .attack_target_mut_for_test(id)
            .unwrap()
            .set_for_test(Some(TargetKind::Cell(cell.0, cell.1)));
    }
    match fall {
        Fall::Sale => {
            sim.apply_command_with_overlays(
                crate::sim::command::CommandSender::Player(None),
                "Americans",
                &crate::sim::command::Command::SellWallAtCell { x: 10, y: 10 },
                rules,
                Some(&registry),
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("the wall is sold");
        }
        Fall::SaleUnderTower | Fall::TowerPlaced => {
            place(&mut sim, "GATE").expect("the tower stands");
        }
        Fall::TowerGone => {
            let tower = tower.unwrap();
            sim.substrate
                .entities
                .health_mut_for_test(tower)
                .unwrap()
                .set_for_test(0);
            sim.techno_limbo_with_rules(tower, rules);
        }
        Fall::WallPlaced => {
            place(&mut sim, "GAWALL");
        }
    }
    let grid = sim.map.overlay_grid.as_ref().unwrap();
    assert_eq!(grid.cell(wall.0, wall.1).overlay_id, None, "{fall:?}");
    if fall == Fall::WallPlaced {
        assert_eq!(grid.cell(10, 10).overlay_id, Some(GAWALL));
    }
    let aim = |id| sim.substrate.entities.attack_target_of(id);
    assert_eq!(aim(902), Some(TargetKind::Cell(kept.0, kept.1)), "{fall:?}");
    aim(901).is_some()
}

/// `0x00480630` removes such a wall in the original without a word to whoever
/// aims at it. Of all matches only a recording of the 9.5.4 client differs
/// (`0x004808A9`..`0x00480952`).
#[test]
fn a_wall_that_falls_unhit_keeps_its_attackers_but_with_the_newer_client() {
    for fall in [
        Fall::Sale,
        Fall::SaleUnderTower,
        Fall::TowerGone,
        Fall::WallPlaced,
        Fall::TowerPlaced,
    ] {
        assert!(aim_survives(fall, false, None), "{fall:?}");
        assert!(aim_survives(fall, true, None), "{fall:?} with Phobos");
        let recorded = |client| aim_survives(fall, true, Some(client));
        assert!(recorded(CncnetClient::V9_5_3), "{fall:?} in 9.5.3");
        assert!(!recorded(CncnetClient::V9_5_4), "{fall:?} in 9.5.4");
    }
}
