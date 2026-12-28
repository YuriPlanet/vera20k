//! Integration tests for the engineer-bridge-repair flow + the C4-on-CABHUT
//! collapse path. Engineer entry repairs the bridge and consumes the
//! engineer; C4 on the hut leaves the hut at full HP and collapses the
//! bridge segment through the hut arm of
//! `Simulation::tick_pending_building_detonation`.

use super::*;
use crate::map::bridge_facts::{
    BRIDGE_FLAG_ANCHOR_SELF, BRIDGE_FLAG_DIRECTION_ZERO, BRIDGE_FLAG_STRUCTURAL,
    BridgeAnchorRelation, BridgeStampFamily, BridgeStampSlot,
};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
use crate::rng_continuation::MapGenRngContinuation;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::bridge_state::BridgeRuntimeState;
use crate::sim::combat::Health;
use crate::sim::command::Command;
use crate::sim::components::NavTargetRef;
use crate::sim::game_entity::GameEntity;
use crate::sim::world::command_schedule::take_due_commands;
use crate::sim::world::sim_construction::resolve_type_handles;

/// Minimal 20x20 synthetic terrain for command admission and C4 fallback
/// controls. Live ordinary repair uses the shared resident entry fixture.
fn dummy_resolved_terrain() -> ResolvedTerrainGrid {
    crate::map::resolved_terrain::test_grid(20, 20, |rx, ry| ResolvedTerrainCell {
        ..crate::map::resolved_terrain::test_flat_cell(rx, ry)
    })
}

const BRIDGE_REPAIR_TEST_INI: &str = "[InfantryTypes]\n0=ENGI\n1=GHOST\n\n\
         [VehicleTypes]\n\n\
         [AircraftTypes]\n\n\
         [BuildingTypes]\n0=CABHUT\n\n\
         [ENGI]\nStrength=75\nArmor=none\nSpeed=4\nPrimary=none\nEngineer=yes\nLocomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\n\
         [GHOST]\nStrength=125\nArmor=flak\nSpeed=4\nPrimary=none\nC4=yes\n\n\
         [CABHUT]\nStrength=200\nArmor=concrete\nFoundation=1x1\nBridgeRepairHut=yes\n\n\
         [AudioVisual]\nRepairBridgeSound=BridgeRepaired\n\n\
         [CombatDamage]\nC4Warhead=SA\nIvanWarhead=SA\nIvanDamage=1\nIvanTimedDelay=2\n\n\
         [SA]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n";

fn bridge_repair_test_rules() -> RuleSet {
    let ini = IniFile::from_str(BRIDGE_REPAIR_TEST_INI);
    RuleSet::from_ini(&ini).expect("bridge-repair test rules should parse")
}

fn build_sim() -> (Simulation, RuleSet) {
    let mut sim = Simulation::new();
    let rules = bridge_repair_test_rules();
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    let terrain = dummy_resolved_terrain();
    sim.map.overlay_grid = Some(OverlayGrid::new(terrain.width(), terrain.height()));
    sim.map.resolved_terrain = Some(terrain);
    (sim, rules)
}

#[test]
fn elevated_bridge_hut_repairs_only_its_bound_span_and_consumes_engineer() {
    use super::bridge_orchestrator::{
        bridge_hut_can_repair, dispatch_bridge_collapse_from_hut, ready_engineer,
        ready_repair_fixture, repair_frame,
    };
    use crate::map::bridge_spans::{BridgeSpans, SpanId};
    let (mut sim, rules, registry, hut) = ready_repair_fixture(None);
    let ini = IniFile::from_str(
        "[Map]\nSize=0,0,16,16\n[VERABridgeSpans]\n1=Concrete,X,18,16,23,16,4\n2=Wood,Y,20,12,20,21,8\n[VERABridgeHuts]\n0=16,15,1,Start\n1=16,14,2,Start\n[VERABridgeSections]\n1.2=Missing\n2.4=Missing",
    );
    let spans = BridgeSpans::parse(&ini, &crate::map::map_file::parse_header(&ini).unwrap())
        .unwrap()
        .unwrap();
    let t = sim.map.resolved_terrain.as_mut().unwrap();
    t.install_bridge_spans(spans);
    sim.map.bridge_state = Some(BridgeRuntimeState::from_resolved_terrain_with_map_size(
        t,
        true,
        300,
        (16, 16),
    ));
    assert!(sim.rebuild_dynamic_navigation(&rules));
    assert!(!bridge_hut_can_repair(&sim, (17, 15)));
    let before = sim
        .map
        .resolved_terrain
        .as_ref()
        .unwrap()
        .bridge_spans()
        .unwrap()
        .state()
        .clone();
    dispatch_bridge_collapse_from_hut(&mut sim, &rules, (17, 15));
    assert_eq!(
        sim.map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .bridge_spans()
            .unwrap()
            .state(),
        &before
    );
    assert!(bridge_hut_can_repair(&sim, (16, 15)));
    let engineer = ready_engineer(&mut sim, &rules, &registry, hut);
    assert!(repair_frame(&mut sim, &rules, &registry).bridge_state_changed);
    assert!(sim.substrate.entities.get(engineer).is_none());
    assert!(!bridge_hut_can_repair(&sim, (16, 15)));
    assert!(bridge_hut_can_repair(&sim, (16, 14)));
    let t = sim.map.resolved_terrain.as_ref().unwrap();
    assert_eq!(t.deck_at_level((20, 16), 4), Some(4));
    assert_eq!(t.deck_at_level((20, 16), 8), None);
    assert!(dispatch_bridge_collapse_from_hut(
        &mut sim,
        &rules,
        (16, 15)
    ));
    let spans = sim
        .map
        .resolved_terrain
        .as_ref()
        .unwrap()
        .bridge_spans()
        .unwrap();
    assert!(spans.broken(SpanId(1)));
    assert!(spans.broken(SpanId(2)));
    assert_eq!(spans.changes().len(), 5);
}

#[test]
fn elevated_bridge_impact_and_raw_reservations_are_separate_by_level() {
    use crate::map::bridge_spans::BridgeSpans;
    use crate::sim::bridge_state::BridgeDamageEvent;
    use crate::sim::movement::locomotor::MovementLayer::Bridge;
    use crate::sim::occupancy::RawCellKey;
    let (mut sim, rules, _, _) = super::bridge_orchestrator::ready_repair_fixture(None);
    let ini = IniFile::from_str(
        "[Map]\nSize=0,0,16,16\n[VERABridgeSpans]\n1=Concrete,X,18,16,23,16,4\n2=Wood,Y,20,12,20,21,8",
    );
    let mut pristine = sim.map.resolved_terrain.clone().unwrap();
    pristine.install_bridge_spans(
        BridgeSpans::parse(&ini, &crate::map::map_file::parse_header(&ini).unwrap())
            .unwrap()
            .unwrap(),
    );
    sim.map.bridge_state = Some(BridgeRuntimeState::from_resolved_terrain_with_map_size(
        &pristine,
        true,
        300,
        (16, 16),
    ));
    sim.map.resolved_terrain = Some(pristine.clone());
    let raw = &mut sim.substrate.raw_cell_occupation;
    let key = |level| RawCellKey::Deck(20, 16, level);
    raw.write_occupant(key(4), Bridge, 0x20, None, true);
    raw.write_occupant(key(8), Bridge, 0x20, None, true);
    raw.write_occupant(key(4), Bridge, 0x20, None, false);
    assert_eq!(raw.bits_at(key(4), Bridge), 0);
    assert_eq!(raw.bits_at(key(8), Bridge), 0x20);
    let mut event = BridgeDamageEvent {
        rx: 20,
        ry: 16,
        damage: 301,
        warhead_ref: sim.interner.intern("SA"),
        is_ion_cannon: true,
        impact_z_leptons: 0,
    };
    use super::bridge_orchestrator::apply_bridge_damage_events;
    assert!(!apply_bridge_damage_events(&mut sim, &rules, &[event]));
    event.impact_z_leptons = 416;
    assert!(apply_bridge_damage_events(&mut sim, &rules, &[event]));
    let saved = crate::util::save_codec::serialize(sim.map.bridge_state.as_ref().unwrap()).unwrap();
    let restored: BridgeRuntimeState = crate::util::save_codec::deserialize(&saved).unwrap();
    assert!(restored.restore_spans(&mut pristine));
    assert_eq!(pristine.deck_at_level((20, 16), 4), None);
    assert_eq!(pristine.deck_at_level((20, 16), 8), Some(8));
    assert!(restored.endpoint_records().last().unwrap().active);
}

#[test]
fn elevated_bridge_engineer_crosses_under_a_higher_span_without_switching_decks() {
    use super::bridge_orchestrator::repair_frame;
    use crate::map::bridge_spans::BridgeSpans;
    let (mut sim, rules, registry, _) = super::bridge_orchestrator::ready_repair_fixture(None);
    let ini = IniFile::from_str(
        "[Map]\nSize=0,0,16,16\n[VERABridgeSpans]\n1=Concrete,X,13,18,19,18,4\n2=Wood,Y,16,16,16,20,8",
    );
    let t = sim.map.resolved_terrain.as_mut().unwrap();
    for (x, y, z) in [(12, 18, 4), (20, 18, 4), (16, 15, 8), (16, 21, 8)] {
        t.cell_mut_for_test(x, y).unwrap().level = z;
    }
    t.install_bridge_spans(
        BridgeSpans::parse(&ini, &crate::map::map_file::parse_header(&ini).unwrap())
            .unwrap()
            .unwrap(),
    );
    sim.map.bridge_state = Some(BridgeRuntimeState::from_resolved_terrain_with_map_size(
        t,
        true,
        300,
        (16, 16),
    ));
    assert!(sim.rebuild_dynamic_navigation(&rules));
    let id = sim
        .spawn_object("ENGINEER", "Americans", 12, 18, 0, &rules)
        .unwrap();
    assert!(sim.apply_command(
        "Americans",
        &Command::Move {
            entity_id: id,
            target_rx: 20,
            target_ry: 18
        },
        Some(&rules)
    ));
    let mut crossed = false;
    for _ in 0..400 {
        repair_frame(&mut sim, &rules, &registry);
        let (entity, status) = sim.substrate.entities.get_with_status(id).unwrap();
        let p = entity.position;
        if (13..=19).contains(&p.rx()) {
            assert!(status.on_bridge(), "{p:?}");
            assert_eq!(p.z(), 4, "{p:?}");
            assert_eq!(p.exact_z_leptons(), Some(416), "{p:?}");
            crossed |= p.rx() == 16;
        }
        if (p.rx(), p.ry()) == (20, 18) {
            assert!(!status.on_bridge());
            assert!(crossed);
            return;
        }
    }
    panic!(
        "engineer did not finish crossing: {:?}",
        sim.substrate.entities.get(id).unwrap().position
    );
}

use super::entry_test_fixture::crossing_fixture;

#[test]
fn elevated_bridge_orders_roundtrip_and_stop_on_the_selected_deck() {
    use super::bridge_orchestrator::repair_frame;
    use crate::sim::command::{MEGAMISSION_SECONDARY_VALUE_OFFSET, MegaMissionRecord};
    let (mut sim, rules, registry) = crossing_fixture();
    let owner = sim.interner.intern("Americans");
    for (x, y, level) in [(16, 13, 8), (12, 18, 4)] {
        let id = sim
            .spawn_object("MTNK", "Americans", x, y, 0, &rules)
            .unwrap();
        let order = Command::MoveToDeck {
            entity_id: id,
            target_rx: 16,
            target_ry: 18,
            level,
        };
        let record = sim.encode_megamission_record(owner, &order).unwrap();
        assert_eq!(
            sim.decode_native_command_record(&record, 0)
                .unwrap()
                .payload,
            order
        );
        let mut bad = record.clone();
        bad.payload_mut()[MEGAMISSION_SECONDARY_VALUE_OFFSET] = 128;
        assert!(MegaMissionRecord::decode(&bad).is_none());
        assert!(sim.apply_command(
            "Americans",
            &Command::SynchronizedRecord { record },
            Some(&rules)
        ));
        assert_eq!(
            sim.substrate.entities.get(id).unwrap().navigation.nav_com(),
            Some(NavTargetRef::Deck {
                rx: 16,
                ry: 18,
                level
            })
        );
        for _ in 0..250 {
            repair_frame(&mut sim, &rules, &registry);
        }
        let actor = sim.substrate.entities.get(id).unwrap();
        let p = actor.position;
        assert_eq!((p.rx(), p.ry(), i16::from(p.z())), (16, 18, level));
        assert!(actor.navigation.nav_com().is_none());
    }
}

#[test]
fn elevated_bridge_engineer_retains_a_lower_deck_destination() {
    use super::bridge_orchestrator::repair_frame;
    let (mut sim, rules, registry) = crossing_fixture();
    let id = sim
        .spawn_object("ENGINEER", "Americans", 12, 18, 0, &rules)
        .unwrap();
    assert!(sim.apply_command(
        "Americans",
        &Command::MoveToDeck {
            entity_id: id,
            target_rx: 16,
            target_ry: 18,
            level: 4,
        },
        Some(&rules)
    ));
    let actor = sim.substrate.entities.get(id).unwrap();
    let saved = crate::util::save_codec::serialize(&actor.navigation).unwrap();
    let restored: crate::sim::movement::navcom::NavigationState =
        crate::util::save_codec::deserialize(&saved).unwrap();
    assert_eq!(
        restored.nav_com(),
        Some(NavTargetRef::Deck {
            rx: 16,
            ry: 18,
            level: 4
        })
    );
    for _ in 0..320 {
        repair_frame(&mut sim, &rules, &registry);
    }
    let actor = sim.substrate.entities.get(id).unwrap();
    let p = actor.position;
    assert_eq!((p.rx(), p.ry(), p.z()), (16, 18, 4));
    assert!(sim.substrate.entities.on_bridge(id));
    assert!(actor.navigation.nav_com().is_none());
}

#[test]
fn elevated_bridge_stale_order_does_not_redirect_to_other_deck() {
    use super::bridge_orchestrator::apply_bridge_damage_events;
    use crate::sim::bridge_state::BridgeDamageEvent;
    let (mut sim, rules, _) = crossing_fixture();
    let id = sim
        .spawn_object("MTNK", "Americans", 12, 18, 0, &rules)
        .unwrap();
    let go = |level| Command::MoveToDeck {
        entity_id: id,
        target_rx: 16,
        target_ry: 18,
        level,
    };
    assert!(!sim.apply_command("Americans", &go(6), Some(&rules)));
    assert!(!sim.apply_command(
        "Americans",
        &Command::MoveToDeck {
            entity_id: id,
            target_rx: 16,
            target_ry: 16,
            level: 4,
        },
        Some(&rules)
    ));
    assert!(sim.apply_command("Americans", &go(4), Some(&rules)));
    let hit = BridgeDamageEvent {
        rx: 16,
        ry: 18,
        damage: 301,
        warhead_ref: sim.interner.intern("SA"),
        is_ion_cannon: true,
        impact_z_leptons: 832,
    };
    assert!(apply_bridge_damage_events(&mut sim, &rules, &[hit]));
    assert!(!sim.apply_command("Americans", &go(8), Some(&rules)));
    assert_eq!(
        sim.substrate.entities.get(id).unwrap().navigation.nav_com(),
        Some(NavTargetRef::Deck {
            rx: 16,
            ry: 18,
            level: 4
        })
    );
}

fn tank_aiming_at(
    sim: &mut Simulation,
    rules: &RuleSet,
    (x, y): (u16, u16),
    (rx, ry): (u16, u16),
) -> u64 {
    let tank = sim
        .spawn_object("MTNK", "Americans", x, y, 0, rules)
        .unwrap();
    sim.substrate
        .entities
        .attack_target_mut_for_test(tank)
        .unwrap()
        .set_for_test(Some(crate::sim::combat::TargetKind::Cell(rx, ry)));
    tank
}

#[test]
fn elevated_bridge_force_fire_detaches_only_when_the_targeted_deck_breaks() {
    use super::bridge_orchestrator::apply_bridge_damage_events;
    use crate::sim::bridge_state::BridgeDamageEvent;
    use crate::sim::combat::TargetKind;
    let (mut sim, rules, _) = crossing_fixture();
    let tank = tank_aiming_at(&mut sim, &rules, (16, 13), (16, 18));
    let nearby = tank_aiming_at(&mut sim, &rules, (12, 18), (15, 18));
    let mut hit = BridgeDamageEvent {
        rx: 16,
        ry: 18,
        damage: 301,
        warhead_ref: sim.interner.intern("SA"),
        is_ion_cannon: false,
        impact_z_leptons: 0,
    };
    for height in [0, 832] {
        hit.impact_z_leptons = height;
        assert!(!apply_bridge_damage_events(&mut sim, &rules, &[hit]));
        assert_eq!(
            sim.substrate.entities.attack_target(tank).unwrap().target(),
            Some(TargetKind::Cell(16, 18))
        );
    }
    assert!(apply_bridge_damage_events(&mut sim, &rules, &[hit]));
    assert_eq!(sim.substrate.entities.attack_target_of(tank), None);
    assert_eq!(sim.substrate.entities.attack_target_of(nearby), None);
    let terrain = sim.map.resolved_terrain.as_ref().unwrap();
    assert_eq!(terrain.deck_at_level((16, 18), 8), None);
    assert_eq!(terrain.deck_at_level((16, 18), 4), Some(4));
}

#[test]
fn elevated_bridge_lower_collapse_keeps_force_fire_on_the_standing_upper_deck() {
    use super::bridge_orchestrator::{
        apply_bridge_damage_events, dispatch_bridge_collapse_from_hut,
    };
    use crate::sim::bridge_state::BridgeDamageEvent;
    use crate::sim::combat::TargetKind;
    for sabotage in [false, true] {
        let (mut sim, rules, _) = crossing_fixture();
        let upper = tank_aiming_at(&mut sim, &rules, (16, 13), (16, 18));
        let lower = tank_aiming_at(&mut sim, &rules, (12, 18), (13, 18));
        if sabotage {
            assert!(dispatch_bridge_collapse_from_hut(
                &mut sim,
                &rules,
                (12, 15)
            ));
        } else {
            let hit = BridgeDamageEvent {
                rx: 16,
                ry: 18,
                damage: 301,
                warhead_ref: sim.interner.intern("SA"),
                is_ion_cannon: true,
                impact_z_leptons: 416,
            };
            assert!(apply_bridge_damage_events(&mut sim, &rules, &[hit]));
        }
        let terrain = sim.map.resolved_terrain.as_ref().unwrap();
        assert_eq!(terrain.deck_at_level((16, 18), 4), None);
        assert_eq!(
            crate::sim::projectile::cell_target_coord(Some(terrain), 16, 18).z,
            832
        );
        assert_eq!(
            sim.substrate.entities.attack_target_of(upper),
            Some(TargetKind::Cell(16, 18))
        );
        assert_eq!(
            sim.substrate.entities.attack_target_of(lower),
            (!sabotage).then_some(TargetKind::Cell(13, 18))
        );
    }
}

fn start_lower_crossing(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: &crate::rules::overlay_types::OverlayTypeRegistry,
) -> (u64, u64) {
    use super::bridge_orchestrator::repair_frame;
    // Park a tank on the upper row first. The lower mover must be able
    // to enter that very same cell, including its reservation.
    let upper = sim
        .spawn_object("MTNK", "Americans", 16, 13, 0, rules)
        .unwrap();
    assert!(sim.apply_command(
        "Americans",
        &Command::Move {
            entity_id: upper,
            target_rx: 16,
            target_ry: 18
        },
        Some(rules)
    ));
    for _ in 0..250 {
        repair_frame(sim, rules, registry);
    }
    let parked = sim.substrate.entities.get(upper).unwrap().position;
    assert_eq!((parked.rx(), parked.ry(), parked.z()), (16, 18, 8));
    assert!(sim.substrate.entities.on_bridge(upper));
    let id = sim
        .spawn_object("MTNK", "Americans", 12, 18, 0, rules)
        .unwrap();
    assert!(sim.apply_command(
        "Americans",
        &Command::Move {
            entity_id: id,
            target_rx: 20,
            target_ry: 18
        },
        Some(rules)
    ));
    (upper, id)
}

#[test]
fn elevated_bridge_collapse_catches_incoming_tank_on_the_reserved_deck() {
    use super::bridge_orchestrator::{apply_bridge_damage_events, repair_frame};
    use crate::sim::bridge_state::BridgeDamageEvent;
    use crate::sim::components::DriveCoord;
    use crate::sim::movement::{at_coord::AtCoordQuery, locomotor::MovementLayer};
    use crate::sim::occupancy::RawCellKey;
    let (mut sim, rules, registry) = crossing_fixture();
    let (upper, lower) = start_lower_crossing(&mut sim, &rules, &registry);
    let reserved = |sim: &Simulation, level| {
        sim.substrate
            .raw_cell_occupation
            .bits_at(RawCellKey::Deck(16, 18, level), MovementLayer::Bridge)
    };
    for _ in 0..500 {
        repair_frame(&mut sim, &rules, &registry);
        let actor = sim.substrate.entities.get(lower).unwrap();
        if actor.position.rx() >= 16
            || reserved(&sim, 4) == 0
            || !AtCoordQuery::from_entity(actor)
                .is_some_and(|q| q.matches(DriveCoord::cell(16, 18, 416)))
        {
            continue;
        }
        let upper_bits = reserved(&sim, 8);
        assert_ne!(upper_bits, 0, "the parked tank still owns the upper cell");
        let hit = BridgeDamageEvent {
            rx: 16,
            ry: 18,
            damage: 301,
            warhead_ref: sim.interner.intern("SA"),
            is_ion_cannon: true,
            impact_z_leptons: 416,
        };
        assert!(apply_bridge_damage_events(&mut sim, &rules, &[hit]));
        assert!(
            sim.substrate
                .entities
                .get_with_hot(lower)
                .is_none_or(|(_, h)| !h.status().is_object_alive() || h.health().current() <= 0),
            "incoming tank survived the loss of its reserved deck"
        );
        assert_eq!(reserved(&sim, 4), 0);
        assert_eq!(reserved(&sim, 8), upper_bits);
        let parked = sim.substrate.entities.get(upper).unwrap();
        assert!(sim.substrate.entities.on_bridge(upper));
        assert!(!parked.is_falling_down());
        assert_eq!(parked.position.z(), 8);
        return;
    }
    panic!("lower tank never reserved the crossing from the previous cell");
}

#[test]
fn elevated_bridge_falling_tank_releases_its_next_deck_cell() {
    use super::bridge_orchestrator::{apply_bridge_damage_events, repair_frame};
    use crate::sim::bridge_state::BridgeDamageEvent;
    use crate::sim::movement::locomotor::MovementLayer;
    use crate::sim::occupancy::RawCellKey;
    let (mut sim, rules, registry) = crossing_fixture();
    let (upper, lower) = start_lower_crossing(&mut sim, &rules, &registry);
    let reserved = |sim: &Simulation, x, z| {
        sim.substrate
            .raw_cell_occupation
            .bits_at(RawCellKey::Deck(x, 18, z), MovementLayer::Bridge)
    };
    for _ in 0..500 {
        repair_frame(&mut sim, &rules, &registry);
        let p = sim.substrate.entities.get(lower).unwrap().position;
        if (p.rx(), p.ry()) != (16, 18) || reserved(&sim, 17, 4) == 0 {
            continue;
        }
        let hit = BridgeDamageEvent {
            rx: 16,
            ry: 18,
            damage: 301,
            warhead_ref: sim.interner.intern("SA"),
            is_ion_cannon: true,
            impact_z_leptons: 416,
        };
        assert!(apply_bridge_damage_events(&mut sim, &rules, &[hit]));
        assert!(sim.substrate.entities.get(lower).unwrap().is_falling_down());
        assert!(sim.substrate.entities.on_bridge(upper));
        assert_ne!(reserved(&sim, 16, 8), 0);
        assert_eq!(reserved(&sim, 16, 4), 0);
        assert_eq!(reserved(&sim, 17, 4), 0);
        return;
    }
    panic!("lower tank never reserved the row beyond the crossing");
}

#[test]
fn elevated_bridge_driving_and_collapse_preserve_the_other_level() {
    use super::bridge_orchestrator::{apply_bridge_damage_events, repair_frame};
    use crate::sim::bridge_state::BridgeDamageEvent;
    let (mut sim, rules, registry) = crossing_fixture();
    let (upper, id) = start_lower_crossing(&mut sim, &rules, &registry);
    let parked = sim.substrate.entities.get(upper).unwrap().position;
    let mut crossed = false;
    for _ in 0..500 {
        repair_frame(&mut sim, &rules, &registry);
        let (entity, status) = sim.substrate.entities.get_with_status(id).unwrap();
        let p = entity.position;
        if (13..=19).contains(&p.rx()) {
            assert!(status.on_bridge(), "{p:?}");
            assert_eq!(p.z(), 4, "{p:?}");
        }
        if p.rx() == 16 && !crossed {
            assert_eq!(p.ry(), parked.ry());
            let hit = BridgeDamageEvent {
                rx: 16,
                ry: p.ry(),
                damage: 301,
                warhead_ref: sim.interner.intern("SA"),
                is_ion_cannon: true,
                impact_z_leptons: 832,
            };
            assert!(apply_bridge_damage_events(&mut sim, &rules, &[hit]));
            assert!(sim.substrate.entities.get(upper).unwrap().is_falling_down());
            assert!(!sim.substrate.entities.on_bridge(upper));
            assert!(!sim.substrate.entities.get(id).unwrap().is_falling_down());
            assert!(sim.substrate.entities.on_bridge(id));
            crossed = true;
        }
        if (p.rx(), p.ry()) == (20, 18) {
            assert!(!sim.substrate.entities.on_bridge(id));
            assert!(crossed);
            return;
        }
    }
    panic!(
        "tank did not finish crossing: {:?}",
        sim.substrate.entities.get(id).unwrap().position
    );
}

fn build_ordinary_c4_sim(
    overlay: crate::rules::overlay_types::OverlayId,
) -> (
    Simulation,
    RuleSet,
    crate::rules::overlay_types::OverlayTypeRegistry,
) {
    use crate::sim::house_state::HouseState;

    // The SEAL walks: a second [GHOST] section would not be read, since a
    // lookup finds the first section of a name.
    let ini = BRIDGE_REPAIR_TEST_INI.replace(
        "[GHOST]\n",
        "[GHOST]\nLocomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n",
    );
    let (mut sim, rules, registry) = super::entry_test_fixture::fixture_with_rules(&ini);
    // A raw ordinary three-cell width, with resident TMP/navigation owners.
    // Overlay families do not imply structural/deck geometry.
    for y in [14, 15, 16] {
        sim.map
            .overlay_grid
            .as_mut()
            .unwrap()
            .place_overlay(17, y, overlay, 0);
    }
    sim.map.bridge_state = Some(BridgeRuntimeState::from_resolved_terrain_with_map_size(
        sim.map.resolved_terrain.as_ref().unwrap(),
        true,
        300,
        (16, 16),
    ));
    for (side, name) in ["Americans", "Soviets"].into_iter().enumerate() {
        let house = sim.interner.intern(name);
        sim.houses
            .register(HouseState::new(house, side as u8, None, false, 1000, 10));
    }
    (sim, rules, registry)
}

fn spawn_engineer(sim: &mut Simulation, rules: &RuleSet, rx: u16, ry: u16) -> u64 {
    // The command reaches Infantry51AA40; its receiver must have the actual
    // constructor/Unlimbo Walk and mission leaf, not only an Infantry tag.
    sim.spawn_object_at_height("ENGI", "Americans", rx, ry, 0, 0, rules)
        .expect("constructed Engineer is admitted on the resident clear terrain")
}

fn spawn_seal(sim: &mut Simulation, rx: u16, ry: u16) -> u64 {
    let owner = sim.interner.intern("Americans");
    let ty = sim.interner.intern("GHOST");
    let id = sim.next_stable_object_id();
    sim.set_next_stable_object_id_for_test(sim.next_stable_object_id() + 1);
    let e = GameEntity::new_at_frame_zero_for_test(
        id,
        rx,
        ry,
        0,
        0,
        owner,
        Health::new(125),
        ty,
        EntityCategory::Infantry,
        0,
        5,
        false,
    );
    sim.substrate.entities.insert_pair(e);
    assert!(matches!(sim.reveal(id), RevealOutcome::Revealed { .. }));
    id
}

fn spawn_cabhut(sim: &mut Simulation, rx: u16, ry: u16) -> u64 {
    let owner = sim.interner.intern("Soviets");
    let ty = sim.interner.intern("CABHUT");
    let id = sim.next_stable_object_id();
    sim.set_next_stable_object_id_for_test(sim.next_stable_object_id() + 1);
    let e = GameEntity::new_at_frame_zero_for_test(
        id,
        rx,
        ry,
        0,
        0,
        owner,
        Health::new(200),
        ty,
        EntityCategory::Structure,
        0,
        5,
        false,
    );
    sim.substrate.entities.insert_pair(e);
    assert!(matches!(sim.reveal(id), RevealOutcome::Revealed { .. }));
    id
}

/// Make `cell` the fallback's ramp: a concrete BridgeMiddle1 tile at sub-tile
/// 4, which `MapClass::IsBridgeRampTile` (`0x005746C0`) accepts and
/// ApplyDamageToCell (`0x00587180`) reads to select the High state machine.
fn stamp_concrete_middle_tile(sim: &mut Simulation, cell: (u16, u16)) {
    let terrain = sim.map.resolved_terrain.as_mut().unwrap();
    terrain.test_set_high_bridge_set_starts(Some(100), Some(200));
    terrain.test_set_high_bridge_rim_tiles(
        crate::map::bridge_rim_tiles::HighBridgeRimTiles::from_ini(
            100,
            b"[General]\nBridgeMiddle1=7\nBridgeMiddle2=40\n",
        ),
    );
    let ramp = terrain.cell_mut_for_test(cell.0, cell.1).unwrap();
    ramp.final_tile_index = 100 + 7 - 1;
    ramp.final_sub_tile = 4;
}

/// The damaged EW anchor state (+11E = 15) the fallback must leave alone.
const FALLBACK_ANCHOR_STATE: u8 = 15;

fn fallback_anchor_state(sim: &Simulation) -> u8 {
    sim.map
        .overlay_grid
        .as_ref()
        .unwrap()
        .cell(13, 10)
        .overlay_data
}

fn seed_hut_fallback_bridgehead_layout(sim: &mut Simulation) {
    sim.map.bridge_state = Some(BridgeRuntimeState::default());
    let terrain = sim
        .map
        .resolved_terrain
        .as_mut()
        .expect("bridge fallback tests require resolved terrain");
    let anchor_cell = terrain.native_cell_identity((13, 10));
    let starter = terrain.cell_mut_for_test(12, 10).unwrap();
    starter.bridge_facts.raw_flags = BRIDGE_FLAG_STRUCTURAL;
    starter.bridge_facts.native_anchor = Some(anchor_cell);
    starter.bridge_facts.anchor = Some(BridgeAnchorRelation {
        anchor: (13, 10),
        slot: BridgeStampSlot::Forward1,
        family: BridgeStampFamily::Nesw,
        direction: 6,
    });
    terrain
        .cell_mut_for_test(13, 10)
        .unwrap()
        .bridge_facts
        .raw_flags = 0;
    sim.map
        .overlay_grid
        .as_mut()
        .unwrap()
        .cell_mut_for_test(13, 10)
        .overlay_data = FALLBACK_ANCHOR_STATE;
    stamp_concrete_middle_tile(sim, (13, 10));
}

fn seed_terminal_overlay_with_fallback_trap(sim: &mut Simulation, overlay_byte: u8) {
    seed_hut_fallback_bridgehead_layout(sim);
    overlay_cell_mut_for_test(
        sim.map.resolved_terrain.as_ref(),
        &mut sim.map.overlay_grid,
        10,
        10,
    )
    .overlay_id = Some(crate::rules::overlay_types::OverlayId::from(overlay_byte));
}

fn seed_hut_fallback_without_starter(sim: &mut Simulation) {
    seed_hut_fallback_bridgehead_layout(sim);
    let terrain = sim
        .map
        .resolved_terrain
        .as_mut()
        .expect("bridge fallback tests require resolved terrain");
    let starter = terrain.cell_mut_for_test(12, 10).unwrap();
    starter.bridge_facts.raw_flags = 0;
    starter.bridge_facts.anchor = None;
}

fn step(sim: &mut Simulation, rules: &RuleSet) -> TickResult {
    let due = take_due_commands(&sim.session, &mut sim.pending_commands);
    sim.advance_tick(&due, Some(rules), None, None, 67)
}

fn step_with_overlay_registry(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: &crate::rules::overlay_types::OverlayTypeRegistry,
) -> TickResult {
    let due = take_due_commands(&sim.session, &mut sim.pending_commands);
    sim.advance_tick(&due, Some(rules), None, Some(registry), 67)
}

fn advance_pending_c4_to_detonation(sim: &mut Simulation, rules: &RuleSet) -> bool {
    let mut bridge_state_changed_seen = false;
    for _ in 0..(rules.c4_delay_frames() as u64 + 1) {
        let result = step(sim, rules);
        bridge_state_changed_seen |= result.bridge_state_changed;
    }
    bridge_state_changed_seen
}

/// Native51E49E..51E637 returns repair action29 for ordinary friendly damaged
/// buildings; Infantry51F190 delivers it through Capture mission8. This
/// remains admitted with BridgeRepairHut=false, independently of hut repair.
/// Native execution: engineer_repair_joined own_damaged/allied_damaged.
#[test]
fn ordinary_friendly_repair_uses_capture_event_without_hut_exception() {
    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/engineer_repair_joined.json",
    ))
    .unwrap();
    let strength = native["native_building_inputs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|building| building["name"] == "GAPOWR")
        .unwrap()["strength"]
        .as_i64()
        .unwrap();
    let ini = BRIDGE_REPAIR_TEST_INI
        .replace("Strength=200", &format!("Strength={strength}"))
        .replace("BridgeRepairHut=yes", "BridgeRepairHut=no\nCapturable=yes");
    for target_owner in ["Americans", "Soviets"] {
        let (mut sim, rules, registry) = super::entry_test_fixture::fixture_with_rules(&ini);
        for (side, name) in ["Americans", "Soviets"].into_iter().enumerate() {
            let owner = sim.interner.intern(name);
            sim.houses
                .register(crate::sim::house_state::HouseState::new(
                    owner,
                    side as i32,
                    None,
                    side == 0,
                    0,
                    10,
                ));
        }
        let target = sim
            .spawn_object_at_height("CABHUT", target_owner, 9, 10, 0, 0, &rules)
            .unwrap();
        let engineer = spawn_engineer(&mut sim, &rules, 8, 10);
        sim.house_alliances_mut_for_test()
            .entry("AMERICANS".into())
            .or_default()
            .insert("SOVIETS".into());
        let row = native["routes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|route| {
                route["name"]
                    == if target_owner == "Americans" {
                        "own_damaged"
                    } else {
                        "allied_damaged"
                    }
            })
            .unwrap();
        // Supply the already-damaged prior from the native witness. Only its
        // ordinary building flags/HP and action/event admission are compared.
        sim.substrate
            .entities
            .health_mut_for_test(target)
            .unwrap()
            .set_for_test(
                row["arrivals"][0]["before"]["building"]["actual_hp"]
                    .as_i64()
                    .unwrap() as i32,
            );
        assert!(!rules.object("CABHUT").unwrap().bridge_repair_hut);
        let rng = (
            sim.scenario_rng.logical_state(),
            sim.main_rng.logical_state(),
            sim.mapgen_rng.logical_state(),
        );
        let before = sim.state_hash();
        assert_eq!(row["commands"][0]["action"], 29);
        assert_eq!(
            sim.engineer_building_action(engineer, target, &rules),
            Some(EngineerBuildingAction::Repair(true)),
            "target_owner={target_owner}"
        );
        assert_eq!(sim.state_hash(), before, "object-action query is read-only");
        assert!(
            (sim.apply_command_with_overlays(
                crate::sim::command::CommandSender::Player(None),
                "Americans",
                &Command::CaptureBuilding {
                    engineer_id: engineer,
                    target_building_id: target,
                },
                &rules,
                Some(&registry),
                &mut crate::sim::world::FrameEffects::default(),
            ))
            .is_ok(),
            "target_owner={target_owner}"
        );
        let (actor, actor_hot) = sim.substrate.entities.get_with_hot(engineer).unwrap();
        assert_eq!(
            actor.navigation.nav_com(),
            Some(NavTargetRef::object(target)),
            "target_owner={target_owner}"
        );
        assert_eq!(
            i64::from(actor_hot.mission().queued().raw()),
            row["commands"][0]["delivered_mission"].as_i64().unwrap(),
            "native event requests Capture"
        );
        assert_eq!(
            (
                sim.scenario_rng.logical_state(),
                sim.main_rng.logical_state(),
                sim.mapgen_rng.logical_state()
            ),
            rng
        );
    }
}

/// `seal`'s C4 charge on `target`, planted this frame.
fn plant_c4(sim: &mut Simulation, rules: &RuleSet, target: u64, seal: u64) {
    let frame = sim.session.binary_frame() as i32;
    let entity = sim.substrate.entities.get_mut(target).unwrap();
    let note = entity.note_names();
    entity
        .building
        .pending_c4_detonation
        .plant(frame, rules.c4_delay_frames(), seal, note);
}

/// C4 on a CABHUT with nothing for its bridge sweep to drop clears the charge
/// and leaves the hut, the bridge and the fallback anchor alone: no bridge
/// evidence at all, a would-be fallback starter carrying only the 0x80/0x800
/// flags, no fallback starter, or a terminal overlay (0x65) whose
/// overlay-first scan hit must not fall through to the fallback trap.
#[test]
fn c4_on_cabhut_without_a_collapsible_bridge_changes_nothing() {
    let cases: [(&str, &dyn Fn(&mut Simulation)); 4] = [
        ("no bridge", &|sim: &mut Simulation| {
            sim.map.bridge_state = Some(BridgeRuntimeState::default());
        }),
        (
            "anchor or direction flags alone",
            &|sim: &mut Simulation| {
                seed_hut_fallback_bridgehead_layout(sim);
                let starter = sim
                    .map
                    .resolved_terrain
                    .as_mut()
                    .unwrap()
                    .cell_mut_for_test(12, 10)
                    .unwrap();
                starter.bridge_facts.raw_flags =
                    BRIDGE_FLAG_ANCHOR_SELF | BRIDGE_FLAG_DIRECTION_ZERO;
                starter.bridge_facts.anchor = None;
            },
        ),
        ("no fallback starter", &seed_hut_fallback_without_starter),
        ("terminal overlay 0x65", &|sim: &mut Simulation| {
            seed_terminal_overlay_with_fallback_trap(sim, 0x65);
        }),
    ];
    for (case, seed) in cases {
        let (mut sim, rules) = build_sim();
        let cabhut = spawn_cabhut(&mut sim, 9, 10);
        let seal = spawn_seal(&mut sim, 10, 10);
        let cabhut_max_hp = sim.substrate.entities.health(cabhut).unwrap().current();
        seed(&mut sim);
        let anchor_state = fallback_anchor_state(&sim);
        plant_c4(&mut sim, &rules, cabhut, seal);

        let bridge_state_changed_seen = advance_pending_c4_to_detonation(&mut sim, &rules);

        assert!(!bridge_state_changed_seen, "{case}: no bridge-state change");
        assert_eq!(fallback_anchor_state(&sim), anchor_state, "{case}");
        let (hut, hut_core) = sim.substrate.entities.get_with_core(cabhut).unwrap();
        assert_eq!(hut_core.health().current(), cabhut_max_hp, "{case}");
        assert!(!hut_core.status().is_dying(), "{case}");
        assert!(
            hut.building.pending_c4_detonation.pending().is_none(),
            "{case}"
        );
    }
}

/// C4 on a CABHUT beside a concrete (0xD4) or wooden (0x4A) strip collapses
/// the strip and leaves the hut untouched, also under an Iron Curtain. The
/// wooden case (Original574C20 ->574780 ->575220) reaches the same live
/// ordinary owner as the physical hut corpus, which writes the CellClass
/// overlays and not only a runtime cache.
#[test]
fn c4_on_cabhut_collapses_concrete_and_wooden_strips_even_when_invulnerable() {
    use crate::sim::superweapon::invulnerability::{InvulnKind, InvulnerabilityState};

    for (overlay, collapsed, invulnerable) in [(0xD4, 0xE7, true), (0x4A, 100, false)] {
        let (mut sim, rules, registry) = build_ordinary_c4_sim(overlay);
        let cabhut = sim
            .spawn_object_at_height("CABHUT", "Soviets", 15, 15, 0, 0, &rules)
            .expect("hut must be constructed and placed beside the strip");
        let seal = sim
            .spawn_object_at_height("GHOST", "Americans", 16, 15, 0, 0, &rules)
            .expect("SEAL must be constructed with a Walk locomotor in the adjacent cell");
        let hut_hp = sim.substrate.entities.health(cabhut).unwrap().current();
        plant_c4(&mut sim, &rules, cabhut, seal);
        if invulnerable {
            sim.substrate
                .entities
                .get_mut(cabhut)
                .unwrap()
                .set_invulnerability(Some(InvulnerabilityState::new(
                    crate::sim::timer::CdTimer::started(
                        sim.session.tick() as i32,
                        rules.c4_delay_frames() + 20,
                    ),
                    InvulnKind::IronCurtain,
                )));
        }

        let mut changed = false;
        for _ in 0..=rules.c4_delay_frames() {
            changed |= step_with_overlay_registry(&mut sim, &rules, &registry).bridge_state_changed;
        }
        let (hut, hut_core) = sim.substrate.entities.get_with_core(cabhut).unwrap();
        assert_eq!(hut_core.health().current(), hut_hp, "overlay {overlay:#x}");
        assert!(!hut_core.status().is_dying(), "overlay {overlay:#x}");
        assert!(
            hut.building.pending_c4_detonation.pending().is_none(),
            "overlay {overlay:#x}"
        );
        assert!(changed, "overlay {overlay:#x}");
        for y in [14, 15, 16] {
            let cell = sim
                .map
                .resolved_terrain
                .as_ref()
                .unwrap()
                .cell(17, y)
                .unwrap();
            assert_eq!(
                sim.map
                    .overlay_grid
                    .as_ref()
                    .unwrap()
                    .cell(17, y)
                    .overlay_id,
                Some(collapsed),
                "overlay {overlay:#x}"
            );
            if overlay == 0x4A {
                assert!(!cell.bridge_facts.has_structural_bridge());
                assert_eq!(
                    sim.map
                        .overlay_grid
                        .as_ref()
                        .unwrap()
                        .cell(17, y)
                        .overlay_id,
                    Some(100)
                );
            }
        }
    }
}

// ---- G4 damaged-variant lifecycle integration tests ------------------------

#[test]
fn ordinary_engineer_overlay_repair_does_not_clear_neighbor_pavement() {
    use super::bridge_orchestrator::{ready_engineer, ready_repair_fixture, repair_frame};
    let (mut sim, rules, registry, hut) = ready_repair_fixture(Some(231));
    let engineer = ready_engineer(&mut sim, &rules, &registry, hut);

    // Admit damaged-data tiles so an accidental pavement clear would affect
    // this fixture; native ordinary overlay repair must preserve it.
    // The neighbor shares the span's tile identity and damaged-data gate.
    // It lies outside the repaired strip, adjacent to (17, 16), so it is NOT
    // visited by the ordinary overlay repair walk. An erroneous connected
    // pavement clear would reach it from the adjacent span cell.
    for &(rx, ry) in LIVE_REPAIR_STRIP.iter().chain(&[(17, 17)]) {
        let cell = sim
            .map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(rx, ry)
            .unwrap();
        cell.has_damaged_data = true;
        cell.bridge_facts.raw_flags |= crate::map::bridge_pavement::DAMAGED_PAVEMENT;
    }

    assert!(repair_frame(&mut sim, &rules, &registry).bridge_state_changed);
    assert!(sim.substrate.entities.get(engineer).is_none());

    let terrain = sim.map.resolved_terrain.as_ref().unwrap();
    for &(rx, ry) in LIVE_REPAIR_STRIP {
        assert_eq!(
            sim.map
                .overlay_grid
                .as_ref()
                .unwrap()
                .cell(rx, ry)
                .overlay_id,
            Some(0xce)
        );
        assert!(
            terrain.pavement_damaged_at(rx, ry),
            "cell ({rx},{ry}) pavement damage must survive native ordinary overlay repair"
        );
    }
    assert!(
        terrain.pavement_damaged_at(17, 17),
        "ordinary overlay repair must not flood-clear off-span pavement"
    );
}

// Live519C07 ->573540 ->57F440 ->5800D0 publication owns stream routing.
// Transition/callback arithmetic is checked by bridge_ordinary_repair.json;
// SimRng's mapgen_range.json regression checks the retained-state range helper.
// These integration tests enter the already-admitted production receiver with
// resident TMP/overlay inputs and all navigation owners installed.
const LIVE_REPAIR_STRIP: &[(u16, u16)] = &[(17, 14), (17, 15), (17, 16)];

fn live_repair_fixture() -> (
    Simulation,
    RuleSet,
    crate::rules::overlay_types::OverlayTypeRegistry,
    u64,
) {
    let (mut sim, rules, registry) = crate::sim::world::entry_test_fixture::fixture();
    let engineer = sim
        .spawn_object("ENGINEER", "Americans", 16, 15, 0, &rules)
        .unwrap();
    let owner = sim.substrate.entities.get(engineer).unwrap().owner();
    for (index, &(x, y)) in LIVE_REPAIR_STRIP.iter().enumerate() {
        let overlays = sim.map.overlay_grid.as_mut().unwrap();
        overlays.place_overlay(x, y, 231, 0xA0 + index as u8);
        overlays.cell_mut_for_test(x, y).wall_owner = Some(owner);
    }
    (sim, rules, registry, engineer)
}

fn assert_live_repair_strip(
    sim: &Simulation,
    engineer: u64,
    expected_overlay: crate::rules::overlay_types::OverlayId,
) {
    let owner = sim.substrate.entities.get(engineer).unwrap().owner();
    for (index, &(x, y)) in LIVE_REPAIR_STRIP.iter().enumerate() {
        let overlay = sim.map.overlay_grid.as_ref().unwrap().cell(x, y);
        assert_eq!(overlay.overlay_id, Some(expected_overlay));
        assert_eq!(overlay.overlay_data, 0xA0 + index as u8);
        assert_eq!(overlay.wall_owner, Some(owner));
    }
}

#[test]
fn ordinary_engineer_repair_consumes_mapgen_only_and_preserves_overlay_metadata() {
    let (mut sim, rules, _registry, engineer) = live_repair_fixture();
    let scenario_before = sim.scenario_rng.logical_state();
    let main_before = sim.main_rng.logical_state();
    let mut expected_mapgen = crate::sim::rng::SimRng::new(0);
    assert_eq!(expected_mapgen.next_high_two_bits(), 1);

    assert!(
        crate::sim::world::bridge_orchestrator::repair_from_engineer(
            &mut sim,
            &rules,
            engineer,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("live repair must complete its Recalc and navigation callbacks")
    );

    assert_eq!(sim.scenario_rng.logical_state(), scenario_before);
    assert_eq!(sim.main_rng.logical_state(), main_before);
    assert_eq!(
        sim.mapgen_rng.logical_state(),
        expected_mapgen.logical_state()
    );
    assert_live_repair_strip(&sim, engineer, 0xCE);
}

/// An installed post-generation cursor feeds the live owner's next repair draw.
#[test]
fn generated_map_bridge_repair_continues_post_rmg_mapgen_stream() {
    let mut generated = crate::sim::rng::SimRng::new(0xBEEF);
    for _ in 0..353 {
        let _ = generated.next_u32();
    }
    let generated = generated.logical_state();
    let continuation = || {
        MapGenRngContinuation::from_native_parts(
            generated.disabled,
            generated.words,
            usize::try_from(generated.index_a).expect("test MapGen cursor A is non-negative"),
            usize::try_from(generated.index_b).expect("test MapGen cursor B is non-negative"),
        )
    };
    let mut expected = crate::sim::rng::SimRng::from_mapgen_continuation(continuation());
    let expected_variant = expected.next_high_two_bits();
    let (mut sim, rules, _registry, engineer) = live_repair_fixture();
    sim.mapgen_rng = crate::sim::rng::SimRng::from_mapgen_continuation(continuation());
    let scenario_before = sim.scenario_rng.logical_state();
    let main_before = sim.main_rng.logical_state();

    assert!(
        crate::sim::world::bridge_orchestrator::repair_from_engineer(
            &mut sim,
            &rules,
            engineer,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("live repair must retain the installed MapGen continuation")
    );

    assert_eq!(sim.scenario_rng.logical_state(), scenario_before);
    assert_eq!(sim.main_rng.logical_state(), main_before);
    assert_eq!(sim.mapgen_rng.logical_state(), expected.logical_state());
    assert_live_repair_strip(&sim, engineer, 0xCD + u16::from(expected_variant));
}

#[test]
fn two_identical_sims_repair_with_identical_hash_and_streams() {
    let (mut sim_a, rules_a, registry_a, engineer_a) = live_repair_fixture();
    let (mut sim_b, rules_b, registry_b, engineer_b) = live_repair_fixture();
    for (sim, rules, _registry, engineer) in [
        (&mut sim_a, &rules_a, &registry_a, engineer_a),
        (&mut sim_b, &rules_b, &registry_b, engineer_b),
    ] {
        assert!(
            crate::sim::world::bridge_orchestrator::repair_from_engineer(
                sim,
                rules,
                engineer,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("live repair must complete")
        );
        assert_live_repair_strip(sim, engineer, 0xCE);
    }
    assert_eq!(sim_a.state_hash(), sim_b.state_hash());
    assert_eq!(
        sim_a.scenario_rng.logical_state(),
        sim_b.scenario_rng.logical_state()
    );
    assert_eq!(
        sim_a.main_rng.logical_state(),
        sim_b.main_rng.logical_state()
    );
    assert_eq!(
        sim_a.mapgen_rng.logical_state(),
        sim_b.mapgen_rng.logical_state()
    );
}
