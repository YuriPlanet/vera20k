use super::*;
use crate::map::bridge_facts::{BridgeFlagStamp, BridgeStampFamily};
use crate::map::resolved_terrain::DynamicTerrainCellState;
use crate::rules::ini_parser::IniFile;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::world::cell_content::cell_object_list_location;
use crate::sim::world::cell_content::cell_overlay;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;

#[path = "bridge_rim_publication_tests.rs"]
mod rim;

const RULES: &str = "\
[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\n\
[CombatDamage]\nC4Warhead=Super\n[Warheads]\n0=Super\n\
[Super]\nInfDeath=2\nPenetratesBunker=yes\n\
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n";

fn rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(RULES)).unwrap()
}

fn world(rules: &RuleSet, anchor_state: u8) -> Simulation {
    family_world(rules, anchor_state, 25, BridgeStampFamily::Nesw, 0)
}

fn family_world(
    rules: &RuleSet,
    anchor_state: u8,
    anchor_overlay: crate::rules::overlay_types::OverlayId,
    stamp: BridgeStampFamily,
    level: u8,
) -> Simulation {
    let cells = (0..9)
        .flat_map(|y| {
            (0..9).map(move |x| {
                crate::sim::world::lifecycle_tests::common_raw_terrain_cell(x, y, level, false)
            })
        })
        .collect();
    let mut terrain = ResolvedTerrainGrid::from_cells(9, 9, cells);
    terrain.apply_runtime_bridge_mark_stamp(BridgeFlagStamp::new((4, 4), 6, true), stamp);
    // The constructing setter's anchor, Forward1, Forward2 and Opposite visits
    // store state 9 (direction 6); the anchor then carries `anchor_state`.
    let mut grid = OverlayGrid::new(9, 9);
    for (x, y) in [(3, 4), (2, 4), (5, 4)] {
        grid.write_literal_bridge_state(x, y, 9);
    }
    grid.place_overlay(4, 4, anchor_overlay, anchor_state);
    grid.place_overlay(3, 4, 42, 9);
    let state = BridgeRuntimeState::from_resolved_terrain(&terrain, true, 1);
    let mut sim = Simulation::with_seed(31);
    intern_rule_type_ids(&mut sim.interner, rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, rules);
    install_resolved_terrain_for_new_map(
        &mut sim.terrain_objects,
        &mut sim.houses,
        &mut sim.movement_pass_cache,
        &mut sim.map.resolved_terrain,
        &mut sim.map.shared_cell_dummy,
        &mut sim.map.real_cell_bridge_flags_0x1180,
        &mut sim.map.dynamic_terrain_cells,
        &mut sim.map.ice_cracks,
        terrain,
    );
    sim.map.bridge_state = Some(state);
    sim.map.overlay_grid = Some(grid);
    sim
}

fn event(sim: &mut Simulation, cell: (u16, u16)) -> BridgeDamageEvent {
    BridgeDamageEvent {
        rx: cell.0,
        ry: cell.1,
        damage: 2,
        warhead_ref: sim.interner.intern("Super"),
        is_ion_cannon: false,
        impact_z_leptons: 416,
    }
}

#[cfg(tests_sim_world_a_b)]
#[test]
fn bridge_damage_exact_height_runs_body_and_detaches_only_after_collapse() {
    let rules = rules();
    let mut sim = world(&rules, 9);
    let attacker = sim
        .construct_object_limbo_at_height(
            "MTNK",
            "Americans",
            7,
            7,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    // The admitted scene supplies this pose after the held constructor.
    sim.substrate
        .entities
        .get_mut(attacker)
        .unwrap()
        .position
        .put_location(crate::sim::components::DriveCoord {
            x: 7 * 256 + 128,
            y: 7 * 256 + 128,
            z: 0,
        });
    sim.reveal(attacker);
    sim.substrate
        .entities
        .attack_target_mut_for_test(attacker)
        .unwrap()
        .set_for_test(Some(crate::sim::combat::TargetKind::Cell(4, 4)));
    let mut hit = event(&mut sim, (4, 4));
    let before = sim.scenario_rng.logical_state();
    // Native strict lower bound: level0 +208 refuses, +209 enters.
    hit.impact_z_leptons = 208;
    assert!(!apply_bridge_damage_events(&mut sim, &rules, &[hit]));
    assert_eq!(
        sim.map
            .overlay_grid
            .as_ref()
            .unwrap()
            .cell(4, 4)
            .overlay_data,
        9
    );
    assert_eq!(sim.scenario_rng.logical_state(), before);

    hit.impact_z_leptons = 209;
    assert!(!apply_bridge_damage_events(&mut sim, &rules, &[hit]));
    assert_eq!(
        sim.map
            .overlay_grid
            .as_ref()
            .unwrap()
            .cell(4, 4)
            .overlay_data,
        15
    );
    assert!(
        sim.substrate
            .entities
            .attack_target(attacker)
            .unwrap()
            .target()
            .is_some()
    );

    assert!(apply_bridge_damage_events(&mut sim, &rules, &[hit]));
    assert!(
        sim.substrate
            .entities
            .attack_target(attacker)
            .unwrap()
            .target()
            .is_none()
    );
    assert_eq!(
        sim.map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .cell(4, 4)
            .unwrap()
            .bridge_facts
            .raw_flags
            & 0x100,
        0
    );
    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "bridge-damage", 0);
    let restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    assert_eq!(
        restored
            .map
            .bridge_state
            .as_ref()
            .unwrap()
            .bridge_strength(),
        1
    );
    assert!(
        restored
            .substrate
            .entities
            .attack_target(attacker)
            .unwrap()
            .target()
            .is_none()
    );
}

/// ProcessBridgeDamageStateMachine_Low 0x00571490 runs the same anchor
/// switch as its concrete twin: damage writes +11E=15, the next hit
/// collapses through 47E470 and clears bit100, and a body cell resolves its
/// +2C anchor.
#[cfg(tests_sim_world_a_b)]
#[test]
fn wooden_body_damage_collapses_through_the_live_publication_host() {
    let rules = rules();
    let mut sim = family_world(&rules, 9, 0xed, BridgeStampFamily::Nwse, 0);
    let cell = sim
        .map
        .resolved_terrain
        .as_ref()
        .unwrap()
        .native_cell_identity((4, 4));
    let body = sim
        .map
        .resolved_terrain
        .as_ref()
        .unwrap()
        .native_cell_identity((3, 4));
    let flags = |sim: &Simulation, cell| {
        sim.map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .native_cell_flags(cell)
    };
    assert_ne!(flags(&sim, body) & 0x100, 0);
    let hit = event(&mut sim, (3, 4));

    assert!(!apply_bridge_damage_events(&mut sim, &rules, &[hit]));
    assert_eq!(
        cell_overlay(
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            cell
        )
        .overlay_data,
        15
    );
    assert_ne!(flags(&sim, cell) & 0x100, 0);

    assert!(apply_bridge_damage_events(&mut sim, &rules, &[hit]));
    assert_eq!(
        cell_overlay(
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            cell
        )
        .overlay_data,
        0
    );
    assert_eq!(flags(&sim, cell) & 0x100, 0);
    assert_eq!(flags(&sim, body) & 0x100, 0);
}

/// [`rules`] with the overlay types bridges use, which Recalc looks up.
fn recalc_rules() -> RuleSet {
    let types: String = (0..=255).map(|id| format!("{id}=OVER{id}\n")).collect();
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "{RULES}[Clear]\nFoot=100%\nTrack=100%\nWheel=100%\n[OverlayTypes]\n{types}"
    )))
    .unwrap()
}

/// A bridge cell whose passability is out of date when it is damaged, and when
/// it falls. The original leaves its attributes and its zone as they are; both
/// recorded clients bring both up to date on the spot, over either family.
#[cfg(tests_sim_world_a_b)]
#[test]
fn a_recording_updates_the_zone_of_a_damaged_bridge_cell() {
    use crate::map::resolved_terrain::zone_class;
    use crate::rules::cncnet_client::CncnetClient;
    use crate::rules::locomotor_type::MovementZone;
    use crate::rules::recording_rules::RecordingRules;
    let mut rules = recalc_rules();
    for overlay in [25, 0xed] {
        for state in [9, 15] {
            for client in [None, Some(CncnetClient::V9_5_3), Some(CncnetClient::V9_5_4)] {
                rules.set_recording_for_test(client.map(RecordingRules::new));
                let stamp = if overlay == 25 {
                    BridgeStampFamily::Nesw
                } else {
                    BridgeStampFamily::Nwse
                };
                let mut sim = family_world(&rules, state, overlay, stamp, 0);
                let fresh = {
                    let terrain = sim.map.resolved_terrain.as_mut().unwrap();
                    crate::map::resolved_terrain::install_clear_test_catalog(terrain, 0);
                    let cell = terrain.cell_mut_for_test(4, 4).unwrap();
                    let fresh = (cell.land_type, cell.zone_type);
                    cell.land_type = crate::rules::terrain_rules::LandType::Rock.as_index();
                    cell.zone_type = zone_class::IMPASSABLE;
                    cell.ground_walk_blocked = true;
                    fresh
                };
                assert!(sim.rebuild_dynamic_navigation(&rules));
                let look = |sim: &Simulation| {
                    let terrain = sim.map.resolved_terrain.as_ref().unwrap();
                    let cell = terrain.cell(4, 4).unwrap();
                    let zone = |at| {
                        sim.map.zone_grid.as_ref().unwrap().get_zone_id_native(
                            terrain,
                            at,
                            MovementZone::Normal,
                            false,
                        )
                    };
                    (
                        (cell.land_type, cell.zone_type),
                        zone((4, 4)) == zone((4, 7)),
                    )
                };
                let stale = look(&sim);
                assert!(stale.0 != fresh && !stale.1);
                let hit = event(&mut sim, (4, 4));
                let fell = apply_bridge_damage_events(&mut sim, &rules, &[hit]);
                assert_eq!(fell, state == 15);
                assert_eq!(
                    look(&sim),
                    if client.is_some() {
                        (fresh, true)
                    } else {
                        stale
                    },
                    "overlay {overlay}, state {state}, {client:?}"
                );
            }
        }
    }
}

/// Which writes the recorded clients follow with the update: no damage to a
/// north-south bridge, and of the edge cleanup only the concrete one.
#[cfg(tests_sim_world_a_b)]
#[test]
fn a_recording_updates_only_the_bridge_cells_its_client_does() {
    use crate::rules::cncnet_client::CncnetClient;
    use crate::rules::recording_rules::RecordingRules;
    const STALE: u8 = 5;
    #[derive(Clone, Copy, Debug)]
    enum Write {
        Body,
        Side(Axis, Phase),
        Rim,
    }
    use {Axis::*, Phase::*, Write::*};
    let mut rules = recalc_rules();
    for (write, state, concrete, wooden) in [
        (Body, 0, false, false),
        (Body, 6, true, true),
        (Body, 9, true, true),
        (Body, 15, true, true),
        (Side(NS, DamageA), 0, false, false),
        (Side(NS, DamageB), 4, false, false),
        (Side(EW, DamageA), 9, true, true),
        (Side(EW, DamageB), 14, true, true),
        (Side(NS, CollapseA), 8, true, true),
        (Side(EW, CollapseB), 17, true, true),
        (Side(EW, CollapseA), 9, false, false),
        (Rim, 9, true, false),
    ] {
        for (family, overlay, updated) in
            [(Family::High, 25, concrete), (Family::Low, 0xed, wooden)]
        {
            for client in [None, Some(CncnetClient::V9_5_3), Some(CncnetClient::V9_5_4)] {
                rules.set_recording_for_test(client.map(RecordingRules::new));
                let mut sim = family_world(&rules, state, overlay, BridgeStampFamily::Nesw, 0);
                crate::map::resolved_terrain::install_clear_test_catalog(
                    sim.map.resolved_terrain.as_mut().unwrap(),
                    0,
                );
                assert!(sim.rebuild_dynamic_navigation(&rules));
                let terrain = sim.map.resolved_terrain.as_mut().unwrap();
                terrain.cell_mut_for_test(4, 4).unwrap().land_type = STALE;
                let mut host = host(&mut sim, &rules);
                let cell = host.lookup((4, 4));
                match write {
                    Body => {
                        publication::advance_body_at_anchor(&mut host, (4, 4), cell, family);
                    }
                    // South of the cell it is asked for.
                    Side(axis, phase) => host.perpendicular((4, 3), axis, phase, 4, family),
                    Rim => host.clear_rim_cell(cell, family),
                }
                assert_ne!(host.state(cell), state, "{write:?} {state}");
                let terrain = sim.map.resolved_terrain.as_ref().unwrap();
                assert_eq!(
                    terrain.cell(4, 4).unwrap().land_type != STALE,
                    updated && client.is_some(),
                    "{write:?}, state {state}, {family:?}, {client:?}"
                );
            }
        }
    }
}

/// The update's zone half on a water map, where its two forms differ: a damaged
/// cell takes the zone of the water beside it (`0x0056D5A0`); a removed one finds
/// no ground there (`0x0056D460`), and all zones are counted again.
#[cfg(tests_sim_world_a_b)]
#[test]
fn a_recording_counts_the_zones_again_when_a_deck_over_water_goes() {
    use crate::rules::cncnet_client::CncnetClient;
    use crate::rules::recording_rules::RecordingRules;
    const WRONG: u32 = 77;
    let mut rules = recalc_rules();
    for client in [None, Some(CncnetClient::V9_5_3), Some(CncnetClient::V9_5_4)] {
        rules.set_recording_for_test(client.map(RecordingRules::new));
        for removed in [false, true] {
            let mut sim = family_world(&rules, 9, 25, BridgeStampFamily::Nesw, 0);
            let terrain = sim.map.resolved_terrain.as_mut().unwrap();
            crate::map::resolved_terrain::install_water_repair_test_catalog(terrain);
            let water = crate::rules::terrain_rules::LandType::Water.as_index();
            for cell in terrain.cells_mut_for_test() {
                cell.final_tile_index = 1;
                cell.land_type = water;
                cell.base_land_type = water;
                cell.zone_type = crate::map::resolved_terrain::zone_class::WATER;
            }
            assert!(sim.rebuild_dynamic_navigation(&rules));
            let zones = sim.map.zone_grid.as_mut().unwrap();
            let far = 8 * usize::from(zones.width()) + 8;
            let ids = zones.base_topology_mut_for_test().zone_ids_mut_for_test();
            let right = std::mem::replace(&mut ids[far], WRONG);
            let mut host = host(&mut sim, &rules);
            let cell = host.lookup((4, 4));
            // Without the deck's overlay the cell is water in both forms.
            host.clear_overlay(cell);
            host.bridge_damage_written(cell, removed);
            let zones = sim.map.zone_grid.as_mut().unwrap();
            let ids = zones.base_topology_mut_for_test().zone_ids_mut_for_test();
            let counted = removed && client.is_some();
            assert_eq!(
                ids[far] != WRONG,
                counted,
                "{client:?}, removed {removed}, zone {right}"
            );
        }
    }
}

#[cfg(tests_sim_world_a_b)]
#[test]
fn collapse_hits_incoming_tank_on_depressed_side_lane() {
    use crate::sim::components::DriveCoord;
    use crate::sim::movement::{DriveLocomotionRuntime, at_coord::AtCoordQuery};
    use crate::sim::occupancy::{CellObjectMember, VEHICLE_OCCUPATION_BIT};
    use crate::util::lepton::{BRIDGE_DECK_HEIGHT_LEPTONS, GROUND_LEVEL_HEIGHT_LEPTONS};

    let rules = rules();
    let mut sim = family_world(&rules, 15, 25, BridgeStampFamily::Nesw, 4);
    sim.playfield_bounds = Some(crate::map::playfield::PlayfieldBounds {
        base: 0,
        off_fc: -9,
        off_100: -9,
        off_104: 18,
        off_108: 18,
    });
    let terrain = sim.map.resolved_terrain.as_mut().unwrap();
    let lane = terrain.native_cell_identity((3, 4));
    terrain.write_native_cell_level(lane, 0);
    assert_eq!(terrain.corrected_high_bridge_deck_at(lane), Some(8));
    let head = DriveCoord::cell(3, 4, 8 * GROUND_LEVEL_HEIGHT_LEPTONS);
    let stock_probe = DriveCoord {
        z: BRIDGE_DECK_HEIGHT_LEPTONS,
        ..head
    };

    // Supply the transition boundary: the tank is linked in the adjacent
    // cell and has committed its incoming bridge reservation and Drive head.
    let tank = sim
        .spawn_object("MTNK", "Americans", 3, 3, 0, &rules)
        .unwrap();
    let actor = sim.substrate.entities.get_mut(tank).unwrap();
    actor.locomotor = Some(
        crate::sim::movement::locomotor::LocomotorState::for_test_kind(
            crate::rules::locomotor_type::LocomotorKind::Drive,
        ),
    );
    assert!(
        actor
            .locomotor
            .as_mut()
            .unwrap()
            .install_drive_state_for_test(Some(
                DriveLocomotionRuntime::default().with_head_to_for_test(Some(head)),
            ))
    );
    let at = AtCoordQuery::from_entity(actor).unwrap();
    assert!(at.matches(head));
    assert!(!at.matches(stock_probe));
    assert_eq!(
        cell_object_list_location(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            CellObjectMember::Entity(tank)
        )
        .unwrap()
        .0,
        (3, 3)
    );
    sim.substrate
        .raw_cell_occupation
        .mark_deck(3, 4, VEHICLE_OCCUPATION_BIT);

    let mut drivers = BridgeDamageDrivers {
        sim: &mut sim,
        rules: &rules,
        collapsed: false,
        frame_effects: FrameEffects::default(),
    };
    assert!(drivers.apply_damage_to_cell((3, 4)));
    assert_eq!(
        sim.map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .corrected_high_bridge_deck_at(lane),
        None
    );
    assert!(!sim.entities().is_object_alive(tank));
}

#[cfg(tests_sim_world_a_b)]
#[test]
fn signed_bridge_strength_survives_reader_runtime_dispatch_and_snapshot() {
    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/bridge_damage_admission.json",
    ))
    .unwrap();
    for strength in [-1, 0, 65536] {
        let parsed = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[CombatDamage]\nBridgeStrength={strength}\n"
        )))
        .unwrap();
        assert_eq!(parsed.bridge_rules.strength, strength);
        let rules = rules();
        let mut sim = world(&rules, 9);
        sim.map.bridge_state = Some(BridgeRuntimeState::from_resolved_terrain(
            sim.map.resolved_terrain.as_ref().unwrap(),
            true,
            parsed.bridge_rules.strength,
        ));
        let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "signed-strength", 0);
        let restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
            .unwrap()
            .sim;
        assert_eq!(
            restored
                .map
                .bridge_state
                .as_ref()
                .unwrap()
                .bridge_strength(),
            strength
        );
        // Snapshots restore map resources separately; exercise the restored
        // authoritative bridge state against the same retained terrain.
        sim.map.bridge_state = restored.map.bridge_state;
        let mut hit = event(&mut sim, (4, 4));
        hit.damage = i32::MAX;
        assert!(!apply_bridge_damage_events(&mut sim, &rules, &[hit]));
        assert_eq!(
            sim.map.bridge_state.as_ref().unwrap().bridge_strength(),
            strength
        );
        let name = format!("strength_{strength}");
        let row = native["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["input"]["name"] == name)
            .unwrap();
        let state = sim.scenario_rng.logical_view();
        assert_eq!(
            serde_json::json!([state.index_a, state.index_b]),
            row["rng_indices"],
            "{name}"
        );
        let next: Vec<_> = (0..4).map(|_| sim.scenario_rng.next_u32()).collect();
        assert_eq!(serde_json::json!(next), row["next_rng"], "{name}");
    }
}

fn host<'a>(sim: &'a mut Simulation, rules: &'a RuleSet) -> LivePublication<'a> {
    LivePublication {
        frame_effects: crate::sim::world::FrameEffects::default(),
        sim,
        rules,
        collapsed: false,
    }
}

#[cfg(tests_sim_world_a_b)]
#[test]
fn bridge_publication_production_nonanchor_collapse_keeps_other_overlay_and_runs_c4() {
    let rules = rules();
    let mut sim = world(&rules, 15);
    // The previous cache updater only set transition=true, so F2 can retain
    // that value with native bit0x200 clear. Collapse must publish current bits
    // to navigation even when that particular flag did not change this write.
    let forward2 = sim
        .map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(2, 4)
        .unwrap();
    assert_eq!(forward2.bridge_facts.raw_flags & 0x200, 0);
    forward2.bridge_transition = true;
    // F3/extra may be ordinary ramp projections: their marker-only writes
    // must not erase walkability while the four structural slots collapse.
    for coord in [(1, 4), (6, 4)] {
        let terrain = sim.map.resolved_terrain.as_mut().unwrap();
        let Cell::Real(index) = terrain.native_cell_identity(coord) else {
            panic!()
        };
        terrain.cells_mut_for_test()[index].bridge_walkable = true;
        terrain.cells_mut_for_test()[index].bridge_transition = true;
    }
    assert!(sim.rebuild_dynamic_navigation(&rules));
    let before = sim.path_grid_snapshot().unwrap();
    for coord in [(4, 4), (3, 4), (2, 4), (5, 4)] {
        assert!(before.cell(coord.0, coord.1).unwrap().bridge_walkable);
    }
    let tank = sim
        .construct_object_limbo_at_height(
            "MTNK",
            "Americans",
            3,
            4,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    // Ground fallout selects the scene's supplied Cell member, not ctor zero.
    sim.substrate
        .entities
        .get_mut(tank)
        .unwrap()
        .position
        .put_location(crate::sim::components::DriveCoord {
            x: 3 * 256 + 128,
            y: 4 * 256 + 128,
            z: 0,
        });
    sim.reveal(tank);
    let hit = event(&mut sim, (3, 4));
    assert!(apply_bridge_damage_events(&mut sim, &rules, &[hit]));
    assert!(
        sim.substrate
            .entities
            .health(tank)
            .is_none_or(|health| health.current() == 0)
    );
    assert!(
        before.cell(4, 4).unwrap().bridge_walkable,
        "the previous path snapshot keeps its deck"
    );
    let grid = sim.map.overlay_grid.as_ref().unwrap();
    assert_eq!(
        grid.cell(4, 4).overlay_id,
        None,
        "only the canonical body +44 is cleared"
    );
    assert_eq!(grid.cell(3, 4).overlay_id, Some(42));
    for coord in [(4, 4), (3, 4), (2, 4), (5, 4)] {
        let cell = sim
            .map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .cell(coord.0, coord.1)
            .unwrap();
        assert_eq!(cell.bridge_facts.raw_flags, 0x400);
        assert_eq!(
            sim.map
                .overlay_grid
                .as_ref()
                .unwrap()
                .cell(coord.0, coord.1)
                .overlay_data,
            0
        );
        assert!(!cell.has_bridge_deck);
        assert!(!cell.bridge_walkable);
        let path = sim.path_grid().unwrap().cell(coord.0, coord.1).unwrap();
        assert!(
            !path.bridge_walkable,
            "collapsed {coord:?} remains navigable as a deck"
        );
        assert!(!path.transition);
        assert_eq!(grid.cell(coord.0, coord.1).overlay_data, 0);
        assert_eq!(
            *sim.map.dynamic_terrain_cells.get(&coord).unwrap(),
            DynamicTerrainCellState::capture(cell)
        );
    }
    for coord in [(1, 4), (6, 4)] {
        let path = sim.path_grid().unwrap().cell(coord.0, coord.1).unwrap();
        assert!(path.bridge_walkable, "marker-only {coord:?} lost its ramp");
        assert!(path.transition);
    }
}

struct ReenteringHost<'a> {
    live: LivePublication<'a>,
    anchor: Cell,
    forward: Cell,
    hits: Vec<(u16, u16)>,
}

impl BridgePublicationHost for ReenteringHost<'_> {
    type Cell = Cell;
    fn lookup(&mut self, p: CellCoord) -> Cell {
        self.live.lookup(p)
    }
    fn coord(&self, c: Cell) -> CellCoord {
        self.live.coord(c)
    }
    fn flags(&self, c: Cell) -> u32 {
        self.live.flags(c)
    }
    fn state(&self, c: Cell) -> u8 {
        self.live.state(c)
    }
    fn write_flags(&mut self, c: Cell, f: u32) {
        self.live.write_flags(c, f);
    }
    fn write_state(&mut self, c: Cell, s: u8) {
        self.live.write_state(c, s);
    }
    fn write_anchor(&mut self, c: Cell, a: Option<Cell>) {
        self.live.write_anchor(c, a);
    }
    fn clear_overlay(&mut self, c: Cell) {
        self.live.clear_overlay(c);
    }
    fn radar(&mut self, c: Cell) {
        self.live.radar(c);
    }
    fn perpendicular(&mut self, p: CellCoord, a: Axis, f: Phase, d: u8, family: Family) {
        self.live.perpendicular(p, a, f, d, family);
    }
    fn rim(&mut self, p: CellCoord, family: Family) {
        self.live.rim(p, family);
    }
    fn zones(&mut self, q: CellCoord) {
        self.live.zones(q);
    }
    fn tile(&self, c: Cell) -> i32 {
        BridgePublicationHost::tile(&self.live, c)
    }
    fn subtile(&self, c: Cell) -> u8 {
        BridgePublicationHost::subtile(&self.live, c)
    }
    fn level(&self, c: Cell) -> i8 {
        BridgePublicationHost::level(&self.live, c)
    }
    fn flood(&mut self, p: CellCoord, tile: i32, level: i32) {
        self.live.flood(p, tile, level);
    }
    fn recalc_zones(&mut self, cells: &[CellCoord]) {
        self.live.recalc_zones(cells);
    }
    fn middles(&self, family: Family) -> Option<(i32, [i32; 2])> {
        self.live.middles(family)
    }
    fn corrected_deck_at(&self, coord: CellCoord) -> Option<i16> {
        self.live.corrected_deck_at(coord)
    }
    fn fallout(&mut self, c: Cell, corrected_deck_level: Option<i16>) {
        self.live.fallout(c, corrected_deck_level);
        let hit = if c == self.anchor {
            Some((2, 4))
        } else if c == self.forward {
            Some((3, 4))
        } else {
            None
        };
        if let Some(coord) = hit {
            self.hits.push(coord);
            let event = event(self.live.sim, coord);
            let changed = apply_bridge_damage_events(&mut self.live.sim, self.live.rules, &[event]);
            assert!(!changed);
            assert_eq!(
                self.state(self.anchor),
                6,
                "cleared F1 must not fall through to its old topology anchor"
            );
        }
    }
}

#[cfg(tests_sim_world_a_b)]
#[test]
fn bridge_publication_reentrant_cleared_slot_cannot_reenter_through_old_topology() {
    let rules = rules();
    let mut sim = world(&rules, 15);
    let mut live = host(&mut sim, &rules);
    let anchor = live.lookup((4, 4));
    let forward = live.lookup((3, 4));
    let mut host = ReenteringHost {
        live,
        anchor,
        forward,
        hits: Vec::new(),
    };
    // Native587180 +576BA0: the still-structural F2 can address a retained
    // anchor whose flag was already cleared; after that write F1 must reject.
    publication::set_bridge_direction(&mut host, anchor, 6, false);
    assert_eq!(host.hits, vec![(2, 4), (3, 4)]);
    assert_eq!(host.state(anchor), 6);
    assert_eq!(
        host.live
            .sim
            .map
            .overlay_grid
            .as_ref()
            .unwrap()
            .cell(4, 4)
            .overlay_id,
        Some(25)
    );
}
