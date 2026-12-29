//! Complete-frame regressions for the GADEPT/MTNK waiter route (#937).
//!
//! Retail Battle/AnyTown rules and fixed ART use their production readers.
//! Immediate construction uses the same constructor/Reveal/Mark owners as
//! production delivery; Queue/Place and naturally damaged health are covered
//! separately by the saved release map observation. The flat arena and direct
//! damage call below are prepared inputs, not a whole native match comparison.
//!
//! Native ordering: Building43F180 -> PlaceDown5683C0 -> AddContent47E8A0 ->
//! Building453D60 marks ground0x80; Foot4DAEDC retries70D7E0 after its own
//! Process. Original admission controls: refinery_dock.{json,md}. Repair
//! cadence/payment/release controls: building_repair.depot_service.{json,md}.

use crate::rules::ruleset::RuleSet;
use crate::sim::combat::{EntityDamageEvent, ReceiverCallFlags};
use crate::sim::command::Command;
use crate::sim::components::NavTargetRef;
use crate::sim::house_state::HouseState;
use crate::sim::mission::MissionType;
use crate::sim::occupancy::BUILDING_OCCUPATION_BIT;
use crate::sim::world::Simulation;
use crate::sim::world::intern_rule_type_ids;

fn linked(sim: &Simulation, depot: u64, tank: u64) -> bool {
    sim.substrate
        .entities
        .get(depot)
        .unwrap()
        .seldom
        .radio_contacts
        .contains(tank)
        && sim
            .substrate
            .entities
            .get(tank)
            .unwrap()
            .seldom
            .radio_contacts
            .contains(depot)
}

fn advance(sim: &mut Simulation, rules: &RuleSet) {
    sim.advance_tick(&[], Some(rules), None, None, 1000 / 15);
}

#[test]
fn retail_shipyard_repairs_and_releases_a_damaged_destroyer() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("Hills.mmx")
    else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 31);
    crate::sim::arena_fixture::flood(
        &mut sim,
        rules,
        32,
        (0..19).flat_map(|y| (0..19).map(move |x| (x, y))),
    );
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let owner = sim.interner.intern("Americans");
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .economy_mut_for_test()
        .add_credits(20_000);
    sim.spawn_object("GAPOWR", "Americans", 22, 22, 0, rules)
        .unwrap();
    // Keep both houses alive while the ordinary frame clock runs service.
    sim.spawn_object("NAPOWR", "Russians", 27, 27, 0, rules)
        .unwrap();
    let yard = sim
        .spawn_object("GAYARD", "Americans", 10, 10, 0, rules)
        .unwrap();
    let ship = sim
        .spawn_object("DEST", "Americans", 16, 12, 0, rules)
        .unwrap();
    for _ in 0..3 {
        advance(&mut sim, rules);
    }
    let ap = sim.interner.intern("AP");
    sim.commit_direct_damage_receiver(
        rules,
        None,
        EntityDamageEvent::direct_receiver(
            ship,
            200,
            0,
            0,
            None,
            ap,
            ReceiverCallFlags {
                ignore_defenses: true,
                arg6: false,
            },
        ),
        &mut crate::sim::world::FrameEffects::default(),
    );
    let strength = rules.object("DEST").unwrap().strength;
    assert_eq!(
        sim.substrate.entities.health(ship).unwrap().current(),
        strength - 200
    );
    assert!(sim.apply_command(
        "Americans",
        &Command::clicked_mission(
            ship,
            MissionType::Enter,
            crate::sim::combat::TargetKind::Entity(yard)
        ),
        Some(rules),
    ));
    assert_eq!(
        sim.substrate
            .entities
            .get(ship)
            .unwrap()
            .navigation
            .nav_com(),
        Some(NavTargetRef::object(yard)),
        "the successful docking handshake must install the repair destination"
    );
    for _ in 0..2000 {
        advance(&mut sim, rules);
        let (unit, unit_core) = sim.substrate.entities.get_with_core(ship).unwrap();
        if unit_core.health().current() == strength && !linked(&sim, yard, ship) {
            assert!(unit.locomotor.as_ref().unwrap().is_powered());
            assert!(sim.houses.get(&owner).unwrap().economy().credits() < 20_000);
            return;
        }
    }
    let (unit, unit_hot) = sim.substrate.entities.get_with_hot(ship).unwrap();
    let (building, building_hot) = sim.substrate.entities.get_with_hot(yard).unwrap();
    panic!(
        "frame={} ship HP={} cell={:?} nav={:?} mission={:?}; yard mission={:?} state={} online={} linked={}",
        sim.session.binary_frame(),
        unit_hot.health().current(),
        (unit.position.rx(), unit.position.ry()),
        unit.navigation.nav_com(),
        unit_hot.mission().current(),
        building_hot.mission().current(),
        building_hot.mission().handler_state(),
        building.building_online(),
        linked(&sim, yard, ship)
    );
}

fn damaged_tanks_at_depot<const N: usize>(
    rules: &RuleSet,
    xs: [u16; N],
) -> (Simulation, u64, [u64; N]) {
    let mut sim = Simulation::with_seed(31);
    crate::sim::arena_fixture::flat_arena(&mut sim, rules);
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, Some(owner), true, 20_000, 10));
    let tanks = xs.map(|x| {
        sim.spawn_object("MTNK", "Americans", x, 11, 0, rules)
            .expect("constructed tank Reveal")
    });
    let ap = sim.interner.intern("AP");
    for tank in tanks {
        // A prepared nonfatal direct ReceiveDamage input. Do not write
        // health/estimated-health or bypass their shared receiver owner.
        sim.commit_direct_damage_receiver(
            rules,
            None,
            EntityDamageEvent::direct_receiver(
                tank,
                200,
                0,
                0,
                None,
                ap,
                ReceiverCallFlags {
                    ignore_defenses: true,
                    arg6: false,
                },
            ),
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(sim.substrate.entities.health(tank).unwrap().current(), 100);
    }
    sim.spawn_object("GAPOWR", "Americans", 20, 20, 0, rules)
        .expect("constructed power plant Reveal");
    let depot = sim
        .spawn_object("GADEPT", "Americans", 10, 10, 0, rules)
        .expect("constructed depot Reveal");
    (sim, depot, tanks)
}

#[test]
#[ignore = "slow; run when changing what it covers"]
fn constructed_depot_waiters_take_the_freed_slot_in_live_logic_order() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let rules = &retail.rules;
    for reverse_waiter_visits in [false, true] {
        let (mut sim, depot, tanks) = damaged_tanks_at_depot(rules, [14, 15, 16]);
        for y in 10..13 {
            for x in 10..13 {
                assert_ne!(
                    sim.substrate.raw_cell_occupation.ground_bits(x, y) & BUILDING_OCCUPATION_BIT,
                    0,
                    "Building Mark owns every foundation cell"
                );
            }
        }
        let (building, building_status) = sim.substrate.entities.get_with_status(depot).unwrap();
        assert!(building_status.cell_marked() && sim.in_logic_vector(building.stable_id()));
        // Constructors register the starting tanks before the later depot.
        // The second case explicitly changes only the prepared Logic order,
        // proving that stable IDs/storage order do not decide admission.
        if reverse_waiter_visits {
            let mut order = sim.live_object_order_snapshot();
            let second = order.iter().position(|id| *id == tanks[1]).unwrap();
            let third = order.iter().position(|id| *id == tanks[2]).unwrap();
            order.swap(second, third);
            sim.set_logic_order_for_test(order);
        }
        let waiter_order = if reverse_waiter_visits {
            [tanks[2], tanks[1]]
        } else {
            [tanks[1], tanks[2]]
        };
        for _ in 0..30 {
            advance(&mut sim, rules);
        }
        for tank in [tanks[0], tanks[2], tanks[1]] {
            assert!(sim.apply_command(
                "Americans",
                &Command::clicked_mission(
                    tank,
                    MissionType::Enter,
                    crate::sim::combat::TargetKind::Entity(depot)
                ),
                Some(rules)
            ));
        }
        assert!(linked(&sim, depot, tanks[0]));
        for tank in &tanks[1..] {
            assert_eq!(
                sim.substrate.entities.get(*tank).unwrap().pending_entry(),
                Some(depot)
            );
        }
        let mut released = false;
        for _ in 0..3000 {
            advance(&mut sim, rules);
            if !linked(&sim, depot, tanks[0]) {
                released = true;
                break;
            }
        }
        assert!(
            released,
            "first tank completes service and releases its contacts"
        );
        assert_eq!(
            sim.substrate.entities.health(tanks[0]).unwrap().current(),
            rules.object("MTNK").unwrap().strength
        );
        // Both pending Foot turns preceded this Building release. Their next
        // complete turns, rather than an end-of-frame retry sweep, claim it.
        for tank in waiter_order {
            assert!(!linked(&sim, depot, tank));
        }
        advance(&mut sim, rules);
        assert!(
            linked(&sim, depot, waiter_order[0]),
            "first pending Foot turn claims slot"
        );
        assert!(!linked(&sim, depot, waiter_order[1]));
        let admitted = sim.substrate.entities.get(waiter_order[0]).unwrap();
        assert_eq!(admitted.pending_entry(), None);
        assert_eq!(
            sim.substrate
                .entities
                .mission(waiter_order[0])
                .unwrap()
                .current()
                .known(),
            Some(MissionType::Enter)
        );
        assert_eq!(
            admitted.navigation.nav_com(),
            Some(NavTargetRef::Object { id: depot })
        );
        assert_eq!(
            sim.substrate
                .entities
                .get(waiter_order[1])
                .unwrap()
                .pending_entry(),
            Some(depot)
        );
        let mut complete = false;
        for _ in 0..6000 {
            advance(&mut sim, rules);
            if tanks.iter().all(|tank| {
                let (unit, unit_core) = sim.substrate.entities.get_with_core(*tank).unwrap();
                unit_core.health().current() == rules.object("MTNK").unwrap().strength
                    && unit.pending_entry().is_none()
                    && !linked(&sim, depot, *tank)
                    && !((10..13).contains(&unit.position.rx())
                        && (10..13).contains(&unit.position.ry()))
                    && unit
                        .locomotor
                        .as_ref()
                        .is_some_and(|loco| loco.is_powered())
            }) {
                complete = true;
                break;
            }
        }
        assert!(
            complete,
            "all three tanks repair, detach and drive off the marked foundation"
        );
    }
}

#[test]
fn p29_only_repairs_a_trapped_waiter_under_retail_rules() {
    let Some(mut retail) =
        crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    for fix in [false, true] {
        retail.rules.general.fix_original_bugs = fix;
        let rules = &retail.rules;
        let (mut sim, depot, [helper, trapped]) = damaged_tanks_at_depot(rules, [14, 24]);
        let owner = sim.interner.intern("Americans");
        for x in 23..=25 {
            for y in 10..=12 {
                if (x, y) != (24, 11) {
                    sim.spawn_object("GAPILL", "Americans", x, y, 0, rules)
                        .unwrap();
                }
            }
        }
        let enter = |tank| {
            Command::clicked_mission(
                tank,
                MissionType::Enter,
                crate::sim::combat::TargetKind::Entity(depot),
            )
        };
        for _ in 0..30 {
            advance(&mut sim, rules);
        }
        assert!(sim.apply_command("Americans", &enter(helper), Some(rules)));
        let hp = |sim: &Simulation, id| sim.substrate.entities.health(id).unwrap().current();
        for _ in 0..500 {
            advance(&mut sim, rules);
            if hp(&sim, helper) > 100 {
                break;
            }
        }
        assert!(hp(&sim, helper) > 100 && linked(&sim, depot, helper));
        let credits = sim.houses[&owner].economy().credits();
        assert!(sim.apply_command("Americans", &enter(trapped), Some(rules)));
        assert!(sim.apply_command(
            "Americans",
            &Command::Move {
                entity_id: helper,
                target_rx: 5,
                target_ry: 15
            },
            Some(rules)
        ));
        let mut admitted = false;
        for _ in 0..500 {
            advance(&mut sim, rules);
            admitted |= linked(&sim, depot, trapped);
            let pos = &sim.substrate.entities.get(trapped).unwrap().position;
            assert_eq!((pos.rx(), pos.ry()), (24, 11));
        }
        assert!(admitted);
        assert_eq!(hp(&sim, trapped), if fix { 100 } else { 300 });
        assert_eq!(sim.houses[&owner].economy().credits() == credits, fix);
    }
}

#[test]
fn a_computer_tank_waits_for_service_before_returning_to_its_post() {
    let Some(mut retail) =
        crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP26S6.MAP")
    else {
        return;
    };
    retail.rules.general.fix_original_bugs = true;
    let rules = &retail.rules;
    let (mut sim, depot, [tank]) = damaged_tanks_at_depot(rules, [19]);
    let owner = sim.interner.intern("Americans");
    let house = sim.houses.get_mut(&owner).unwrap();
    house.set_is_human_for_test(false);
    house.set_current_iq_for_test(rules.general.max_iq_levels);
    sim.substrate
        .entities
        .get_mut(tank)
        .unwrap()
        .set_archive_target(Some(crate::sim::combat::TargetKind::Cell(19, 11)));
    assert!(sim.apply_command(
        "Americans",
        &Command::clicked_mission(
            tank,
            MissionType::Enter,
            crate::sim::combat::TargetKind::Entity(depot),
        ),
        Some(rules)
    ));
    let mut admitted = false;
    for _ in 0..1500 {
        advance(&mut sim, rules);
        let hp = sim.substrate.entities.health(tank).unwrap().current();
        admitted |= linked(&sim, depot, tank);
        if admitted && !linked(&sim, depot, tank) {
            assert_eq!(hp, 300);
            return;
        }
    }
    panic!("tank did not finish service");
}

fn robot_tank_rules() -> RuleSet {
    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[General]\nRepairPercent=15%\nRepairStep=8\nURepairRate=.016\n\
         HoverHeight=120\nHoverDampen=40%\nHoverBob=.04\nHoverBoost=150%\n\
         HoverAcceleration=.02\nHoverBrake=.03\n\
         [AudioVisual]\nGravity=6\n[Enter]\nRate=.016\n[Repair]\nRate=.016\n[Guard]\nRate=.03\n\
         [VehicleTypes]\n0=ROBO\n[BuildingTypes]\n0=GADEPT\n1=GAPOWR\n[Warheads]\n0=AP\n\
         [ROBO]\nCost=600\nStrength=300\nArmor=none\nSpeed=10\nROT=10\nSight=6\n\
         Owner=Americans\nSpeedType=Hover\nMovementZone=AmphibiousDestroyer\n\
         Locomotor={4A582742-9839-11d1-B709-00A024DDAFD1}\n\
         [GADEPT]\nUnitRepair=yes\nNumberImpassableRows=1\nStrength=1000\nPower=-25\n\
         Powered=yes\nOwner=Americans\n\
         [GAPOWR]\nStrength=750\nPower=200\nOwner=Americans\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    );
    RuleSet::from_ini_with_fixed_art_for_test(
        &ini,
        &crate::rules::ini_parser::IniFile::from_str(
            "[GADEPT]\nFoundation=3x3\n[GAPOWR]\nFoundation=2x2\n",
        ),
    )
    .unwrap()
}

/// A Robot Tank with 100 of 300 health, ordered onto the depot and already
/// switched off over the pad, still at cruise height.
fn robot_tank_over_the_pad(rules: &RuleSet, odd_id: bool) -> (Simulation, u64, u64) {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 31);
    sim.set_input_delay_ticks(0);
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let owner = sim.interner.intern("Americans");
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .economy_mut_for_test()
        .add_credits(20_000);
    sim.spawn_object("GAPOWR", "Russians", 27, 27, 0, rules)
        .unwrap();
    sim.spawn_object("GAPOWR", "Americans", 20, 20, 0, rules)
        .unwrap();
    let depot = sim
        .spawn_object("GADEPT", "Americans", 10, 10, 0, rules)
        .unwrap();
    let place = |sim: &mut Simulation, x| sim.spawn_object("ROBO", "Americans", x, 11, 0, rules);
    let mut tank = place(&mut sim, 15).unwrap();
    if (native_id(&sim, tank) & 1 == 1) != odd_id {
        tank = place(&mut sim, 18).unwrap();
    }
    assert_eq!(native_id(&sim, tank) & 1 == 1, odd_id);
    for _ in 0..60 {
        advance(&mut sim, rules);
    }
    assert!(
        height(&sim, tank) > 60,
        "the Robot Tank rides on its cushion"
    );
    let ap = sim.interner.intern("AP");
    sim.commit_direct_damage_receiver(
        rules,
        None,
        EntityDamageEvent::direct_receiver(
            tank,
            200,
            0,
            0,
            None,
            ap,
            ReceiverCallFlags {
                ignore_defenses: true,
                arg6: false,
            },
        ),
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(health(&sim, tank), 100);
    assert!(sim.apply_command(
        "Americans",
        &Command::clicked_mission(
            tank,
            MissionType::Enter,
            crate::sim::combat::TargetKind::Entity(depot),
        ),
        Some(rules)
    ));
    for _ in 0..600 {
        advance(&mut sim, rules);
        if !powered(&sim, tank) {
            assert!(linked(&sim, depot, tank));
            assert!(height(&sim, tank) > 60, "power goes off at cruise height");
            return (sim, depot, tank);
        }
    }
    panic!("the depot never switched the Robot Tank off");
}

fn height(sim: &Simulation, id: u64) -> i32 {
    let (entity, status) = sim.substrate.entities.get_with_status(id).unwrap();
    let cells = sim
        .map
        .resolved_terrain
        .as_ref()
        .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
    crate::sim::movement::air_movement::queried_flight_height(
        entity,
        status.on_bridge(),
        cells.as_ref(),
    )
}

fn native_id(sim: &Simulation, id: u64) -> i32 {
    sim.substrate.entities.get(id).unwrap().native_unique_id()
}

fn health(sim: &Simulation, id: u64) -> i32 {
    sim.substrate.entities.health(id).unwrap().current()
}

fn powered(sim: &Simulation, id: u64) -> bool {
    let entity = sim.substrate.entities.get(id).unwrap();
    entity.locomotor.as_ref().unwrap().is_powered()
}

/// A Robot Tank sinks onto the pad before the first paid repair step, is
/// repaired to full strength on the ground, then rises and drives off.
/// An object ID's parity selects one of two bob periods, so both are flown.
#[test]
fn a_robot_tank_is_repaired_only_after_it_lands() {
    let rules = robot_tank_rules();
    for odd_id in [false, true] {
        let (mut sim, depot, tank) = robot_tank_over_the_pad(&rules, odd_id);
        let owner = sim.interner.intern("Americans");
        let credits = sim.houses[&owner].economy().credits();
        let mut descent = 0;
        while height(&sim, tank) > 0 {
            assert_eq!(health(&sim, tank), 100, "no repair above the ground");
            assert_eq!(sim.houses[&owner].economy().credits(), credits);
            assert!(!powered(&sim, tank) && linked(&sim, depot, tank));
            advance(&mut sim, &rules);
            descent += 1;
            assert!(descent < 60, "the Robot Tank never lands");
        }
        assert!(descent > 1);
        let mut wait = 0;
        while health(&sim, tank) == 100 {
            advance(&mut sim, &rules);
            wait += 1;
            assert!(wait <= 5, "service starts once the tank is down");
        }
        assert!(sim.houses[&owner].economy().credits() < credits);
        let mut frames = 0;
        while linked(&sim, depot, tank) {
            assert!(!powered(&sim, tank) && height(&sim, tank) == 0);
            advance(&mut sim, &rules);
            frames += 1;
            assert!(frames < 2000, "service never ends");
        }
        assert_eq!(health(&sim, tank), 300);
        for _ in 0..300 {
            advance(&mut sim, &rules);
        }
        let position = &sim.substrate.entities.get(tank).unwrap().position;
        assert!(!((10..13).contains(&position.rx()) && (10..13).contains(&position.ry())));
        assert!(powered(&sim, tank) && height(&sim, tank) > 60);
    }
}

/// A Move order given while the Robot Tank is still sinking ends the visit
/// without trapping it: it gets away, and a later visit repairs it. When its
/// power returns is left open: `0x00742F65` asks ILocomotion+60 there too, and
/// `unit_destination_power_on` still reads the powered byte.
#[test]
fn a_robot_tank_ordered_away_while_landing_can_return_for_repair() {
    let rules = robot_tank_rules();
    let (mut sim, depot, tank) = robot_tank_over_the_pad(&rules, false);
    for _ in 0..3 {
        advance(&mut sim, &rules);
    }
    assert!(height(&sim, tank) > 0);
    assert!(sim.apply_command(
        "Americans",
        &Command::Move {
            entity_id: tank,
            target_rx: 5,
            target_ry: 15
        },
        Some(&rules)
    ));
    for _ in 0..300 {
        advance(&mut sim, &rules);
    }
    let position = &sim.substrate.entities.get(tank).unwrap().position;
    assert_eq!((position.rx(), position.ry()), (5, 15));
    assert!(!linked(&sim, depot, tank));
    assert!(health(&sim, tank) < 300, "still damaged for the next visit");
    assert!(sim.apply_command(
        "Americans",
        &Command::clicked_mission(
            tank,
            MissionType::Enter,
            crate::sim::combat::TargetKind::Entity(depot),
        ),
        Some(&rules)
    ));
    for _ in 0..3000 {
        advance(&mut sim, &rules);
        if health(&sim, tank) == 300 && !linked(&sim, depot, tank) {
            return;
        }
    }
    panic!("the depot never served the returning Robot Tank");
}

/// In a recorded match a Robot Tank ordered away while it sinks gets no power
/// back: `0x00742F65` asks Hover's `0x00516C70`, which answers yes above the
/// ground. On the ground both answer no, and the order powers it.
#[test]
fn a_recorded_robot_tank_ordered_away_while_landing_stays_unpowered() {
    for (recorded, landed) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut rules = robot_tank_rules();
        if recorded {
            rules.set_recording_for_test(Some(crate::rules::recording_rules::RecordingRules::new(
                crate::rules::cncnet_client::CncnetClient::V9_5_3,
            )));
        }
        let (mut sim, _, tank) = robot_tank_over_the_pad(&rules, false);
        for _ in 0..3 {
            advance(&mut sim, &rules);
        }
        while landed && height(&sim, tank) > 0 {
            advance(&mut sim, &rules);
        }
        assert!(!powered(&sim, tank));
        assert_eq!(height(&sim, tank) > 0, !landed);
        assert!(sim.apply_command(
            "Americans",
            &Command::Move {
                entity_id: tank,
                target_rx: 5,
                target_ry: 15
            },
            Some(&rules)
        ));
        assert_eq!(
            powered(&sim, tank),
            landed || !recorded,
            "recorded {recorded}, landed {landed}"
        );
    }
}
