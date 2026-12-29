//! Factories in a match played from a CnCNet recording, next to those of any
//! other match.

use super::lifecycle_fixture::{held_id, manager_ini, world_with};
use super::{ProductionCategory, ProductionPlacement, enqueue_by_type};
use crate::map::entities::EntityCategory;
use crate::rules::cncnet_client::CncnetClient::{self, V9_5_3, V9_5_4};
use crate::rules::ini_parser::IniFile;
use crate::rules::recording_rules::RecordingRules;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::CommandRefusal;
use crate::sim::intern::InternedId;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::world::{CallFollowUp, FrameEffects, Simulation, TickLane, UninitContext};

const MATCHES: [Option<CncnetClient>; 3] = [None, Some(V9_5_3), Some(V9_5_4)];

fn rules_for(client: Option<CncnetClient>, more: &str) -> RuleSet {
    let mut ini = manager_ini();
    ini.merge(&IniFile::from_str(more));
    let mut rules = RuleSet::from_ini(&ini).unwrap();
    rules.set_recording_for_test(client.map(RecordingRules::new));
    rules
}

fn produce(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    name: &str,
) -> Result<(), CommandRefusal> {
    enqueue_by_type(sim, rules, owner, name, &mut FrameEffects::default(), false)
}

fn finish(sim: &mut Simulation, owner: InternedId, category: ProductionCategory) {
    let factories = sim.production.factories_mut_for_test();
    assert!(factories.test_arm_ready(owner, category));
}

fn queue(sim: &Simulation, owner: InternedId, category: ProductionCategory) -> Vec<InternedId> {
    sim.production.queued_types(owner, category).to_vec()
}

/// The unit that `owner`'s factory of `category` holds.
fn held(sim: &Simulation, owner: InternedId, category: ProductionCategory) -> Option<InternedId> {
    let factory = sim.production.factories().view(owner, category)?;
    factory.object.map(|object| object.type_id)
}

/// Two Americans' tanks from one war factory, with nobody to place them.
fn tank_match(client: Option<CncnetClient>, human: bool) -> (Simulation, RuleSet, InternedId) {
    let rules = rules_for(client, "[GAWEAP]\nWeaponsFactory=yes\n");
    let mut sim = Simulation::with_seed(0xFAC7);
    crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, human, 50_000, 10,
        ));
    super::tests::spawn_structure(&mut sim, &rules, 1, "Americans", "GAWEAP", 10, 10);
    for _ in 0..2 {
        produce(&mut sim, &rules, owner, "MTNK").unwrap();
    }
    finish(&mut sim, owner, ProductionCategory::Vehicle);
    (sim, rules, owner)
}

fn frame(sim: &mut Simulation, rules: &RuleSet) {
    let effects = &mut FrameEffects::default();
    sim.advance_app_frame(&[], rules, 67, TickLane::Ordinary, effects)
        .unwrap();
}

/// A player's finished tank drives out in the next frame and the queue goes
/// on. In any other match it waits for the player's order.
#[test]
fn a_recorded_players_finished_tank_leaves_by_itself() {
    for client in MATCHES {
        let (mut sim, rules, owner) = tank_match(client, true);
        let tank = held_id(&sim, owner, ProductionCategory::Vehicle);
        frame(&mut sim, &rules);
        let left = !sim.substrate.entities.in_limbo(tank);
        assert_eq!(left, client.is_some());
        let next = held_id(&sim, owner, ProductionCategory::Vehicle);
        assert_eq!(next != tank, left, "the second tank");
    }
}

/// So does every kind of unit, from the game's own factories.
#[test]
fn a_recorded_players_finished_unit_of_any_kind_leaves_by_itself() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let mut wrong = Vec::new();
    for client in MATCHES {
        let mut rules = retail.rules.clone();
        rules.set_recording_for_test(client.map(RecordingRules::new));
        for (producer, name, category) in [
            ("GAPILE", "E1", ProductionCategory::Infantry),
            ("GAWEAP", "MTNK", ProductionCategory::Vehicle),
            ("GAYARD", "DEST", ProductionCategory::Ship),
            ("GAAIRC", "ORCA", ProductionCategory::Aircraft),
        ] {
            let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 7, 48);
            crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
            sim.resolve_type_handles(&rules);
            if category == ProductionCategory::Ship {
                let water = (10..36).flat_map(|y| (10..36).map(move |x| (x, y)));
                crate::sim::arena_fixture::flood(&mut sim, &rules, 48, water);
            }
            for (building, x) in [("GAPOWR", 2), ("GAREFN", 5)] {
                sim.spawn_object(building, "Americans", x, 2, 0, &rules)
                    .unwrap();
            }
            sim.spawn_object(producer, "Americans", 20, 20, 0, &rules)
                .unwrap();
            let owner = sim.interner.get("Americans").unwrap();
            let house = sim.houses.get_mut(&owner).unwrap();
            house.economy_mut().set_credits_for_test(10_000);
            produce(&mut sim, &rules, owner, name).unwrap();
            let unit = held_id(&sim, owner, category);
            finish(&mut sim, owner, category);
            frame(&mut sim, &rules);
            if sim.substrate.entities.in_limbo(unit) == client.is_some() {
                wrong.push((client, name));
            }
        }
    }
    assert_eq!(wrong, []);
}

/// Only a player's units do; a computer's keep their own way out.
#[test]
fn a_recorded_computers_finished_tank_is_not_asked_to_leave() {
    for human in [true, false] {
        let (mut sim, rules, owner) = tank_match(Some(V9_5_4), human);
        let tank = held_id(&sim, owner, ProductionCategory::Vehicle);
        super::let_finished_units_leave(&mut sim, &rules, None, &mut FrameEffects::default());
        assert_eq!(!sim.substrate.entities.in_limbo(tank), human);
    }
}

/// Another unit still in the war factory's door: a recorded tank stays, paid
/// for, and leaves once the door is free. The original refunds it.
#[test]
fn a_recorded_tank_that_cannot_leave_stays() {
    for client in MATCHES {
        let (mut sim, rules, owner) = tank_match(client, true);
        let tank = held_id(&sim, owner, ProductionCategory::Vehicle);
        let door = |sim: &mut Simulation, mission| {
            let factory = sim.substrate.entities.mission_mut_for_test(1).unwrap();
            factory.set_current_for_test(MissionId::from_known(mission), 0);
        };
        let place = |sim: &mut Simulation| {
            super::place_production_with_overlays(
                sim,
                &rules,
                owner,
                ProductionPlacement::Mobile {
                    category: ProductionCategory::Vehicle,
                },
                None,
                &mut FrameEffects::default(),
            )
        };
        door(&mut sim, MissionType::Unload);
        let credits = sim.houses[&owner].economy().credits();
        let _ = place(&mut sim);
        let refund = sim.houses[&owner].economy().credits() - credits;
        if client.is_none() {
            assert!(refund > 0);
            assert_ne!(held_id(&sim, owner, ProductionCategory::Vehicle), tank);
            continue;
        }
        assert_eq!(refund, 0);
        assert_eq!(held_id(&sim, owner, ProductionCategory::Vehicle), tank);
        door(&mut sim, MissionType::Guard);
        place(&mut sim).unwrap();
        assert!(!sim.substrate.entities.in_limbo(tank));
    }
}

/// An order for one more of the tank that waits in the factory joins the
/// queue. A held one is resumed instead, and a building never queues.
#[test]
fn an_order_joins_the_queue_behind_a_recorded_finished_unit() {
    let vehicle = ("MTNK", ProductionCategory::Vehicle);
    let building = ("GAPOWR", ProductionCategory::Building);
    for client in MATCHES {
        for ((name, category), finished) in [(vehicle, true), (vehicle, false), (building, true)] {
            let (mut sim, rules, owner) = world_with(rules_for(client, ""), 17);
            produce(&mut sim, &rules, owner, name).unwrap();
            if finished {
                finish(&mut sim, owner, category);
            } else {
                let mut factories = sim.production.edit_factories();
                assert!(factories.suspend(owner, category, 0, true));
            }
            produce(&mut sim, &rules, owner, name).unwrap();
            let queued = client.is_some() && finished && name == "MTNK";
            assert_eq!(queue(&sim, owner, category).len(), usize::from(queued));
            let factory = sim.production.factories().view(owner, category).unwrap();
            assert_eq!(factory.is_running(), !finished);
        }
    }
}

/// GI, GI and a plain soldier queued behind one, the GIs' tech lost: only a
/// recorded match refuses the next GI, and only the 9.5.4 client then goes on
/// to the soldier.
#[test]
fn a_recorded_queue_checks_prerequisites_as_its_client_did() {
    const RULES: &str = "[E1]\nPrerequisite=GATECH\n[InfantryTypes]\n2=ALT\n\
         [ALT]\nOwner=Americans\nCost=100\nTechLevel=1\n";
    let category = ProductionCategory::Infantry;
    for client in MATCHES {
        let (mut sim, rules, owner) = world_with(rules_for(client, RULES), 17);
        let [gi, alt, tech] = ["E1", "ALT", "GATECH"].map(|name| sim.interner.intern(name));
        for name in ["E1", "E1", "E1", "ALT"] {
            produce(&mut sim, &rules, owner, name).unwrap();
        }
        let house = sim.houses.get_mut(&owner).unwrap();
        house
            .tracking_mut_for_test()
            .set_active_for_test(EntityCategory::Structure, tech, 0);
        finish(&mut sim, owner, category);
        super::factory_lifecycle::release_delivered_mobile(
            &mut sim,
            &rules,
            owner,
            category,
            super::ProductionCancellation::Category(category),
            &mut FrameEffects::default(),
        );
        let (holds, waiting) = match client {
            None => (Some(gi), vec![gi, alt]),
            Some(V9_5_3) => (None, vec![gi, alt]),
            Some(V9_5_4) => (Some(alt), vec![]),
        };
        assert_eq!(held(&sim, owner, category), holds, "{client:?}");
        assert_eq!(queue(&sim, owner, category), waiting, "{client:?}");

        let direct = produce(&mut sim, &rules, owner, "E1");
        assert_eq!(direct.is_err(), client.is_some(), "a fresh order");
    }
}

/// A queue of refused entries only: the 9.5.4 client drops them all and the
/// factory goes. The others lose the first and keep the rest.
#[test]
fn a_recorded_queue_runs_out_of_refused_entries() {
    const RULES: &str = "[InfantryTypes]\n2=CAP\n[CAP]\nOwner=Americans\nCost=100\nBuildLimit=0\n";
    let category = ProductionCategory::Infantry;
    for client in MATCHES {
        let (mut sim, rules, owner) = world_with(rules_for(client, RULES), 17);
        let [gi, cap] = ["E1", "CAP"].map(|name| sim.interner.intern(name));
        for name in [gi, cap, cap] {
            let factories = &mut sim.production;
            factories.enqueue(owner, category, name, 200, 10, false, false);
        }
        let factories = sim.production.factories_mut_for_test();
        let factory = factories.test_factory_mut(owner, category).unwrap();
        factory.set_object_for_test(None);
        factory.set_suspended_for_test(true);
        let first = sim
            .production
            .edit_factories()
            .start_next_queued(owner, category)
            .unwrap();
        let object = sim
            .interner
            .object_type_in_category(first, category.object_category(), &rules)
            .unwrap();
        let selection = super::ProductionSelection::for_type(&rules, object).unwrap();
        for note in [
            CallFollowUp::BeginProduction { owner, selection },
            CallFollowUp::DeleteEmptyFactory { owner, category },
        ] {
            sim.substrate.call_follow_ups.push(note);
        }
        sim.apply_call_follow_ups_for_test(&rules);
        let left = sim
            .production
            .factories()
            .view(owner, category)
            .map(|factory| factory.queue.len());
        let kept = (client != Some(V9_5_4)).then_some(1);
        assert_eq!(left, kept, "{client:?}");
    }
}

/// The last barracks is lost with a soldier in training and one waiting. The
/// next order after a new barracks finds the old line in a recorded match, and
/// so takes one object ID, the soldier's own. A cancelled build ends the line
/// in every match.
#[test]
fn a_recorded_production_line_outlives_its_last_factory() {
    let category = ProductionCategory::Infantry;
    for client in MATCHES {
        for ares in [false, true] {
            let mut rules = rules_for(client, "");
            rules.set_ares_for_test(ares);
            let (mut sim, rules, owner) = world_with(rules, 17);
            let kept = ares && client.is_some();
            sim.native_unique_ids = Some(NativeUniqueIdCursor::from_saved_prefix(500));
            let ids = |sim: &Simulation| sim.native_unique_ids.as_ref().unwrap().value();
            let line =
                |sim: &Simulation| sim.production.factories().view(owner, category).is_some();
            for _ in 0..2 {
                produce(&mut sim, &rules, owner, "E1").unwrap();
            }
            sim.techno_limbo_with_context(2, UninitContext::new(&rules));
            assert_eq!(held(&sim, owner, category), None);
            assert_eq!(line(&sim), kept, "{client:?} {ares}");

            // Each building that comes or goes looks through the lines again.
            super::tests::spawn_structure(&mut sim, &rules, 9, "Americans", "GAPILE", 30, 10);
            let effects = &mut FrameEffects::default();
            super::update_factory_queue(&mut sim, &rules, owner, category, effects);
            assert_eq!(line(&sim), kept, "{client:?} {ares}");

            let before = ids(&sim);
            produce(&mut sim, &rules, owner, "E1").unwrap();
            let taken = 1 + u32::from(client.is_some() && !kept);
            assert_eq!(ids(&sim) - before, taken, "{client:?} {ares}");

            let cancel = super::ProductionCancellation::Category(category);
            let effects = &mut FrameEffects::default();
            super::cancel_production_for_owner(
                &mut sim,
                &rules,
                "Americans",
                cancel,
                false,
                effects,
            );
            assert!(!line(&sim), "{client:?} {ares}");
        }
    }
}

/// A check that finds the line empty and the end of an abandoned build go by
/// the same rule.
#[test]
fn every_check_leaves_a_recorded_empty_line() {
    let category = ProductionCategory::Infantry;
    for client in MATCHES {
        for note in [false, true] {
            let mut rules = rules_for(client, "");
            rules.set_ares_for_test(true);
            let (mut sim, rules, owner) = world_with(rules, 17);
            produce(&mut sim, &rules, owner, "E1").unwrap();
            let factories = sim.production.factories_mut_for_test();
            let factory = factories.test_factory_mut(owner, category).unwrap();
            factory.set_object_for_test(None);
            if note {
                let note = CallFollowUp::DeleteEmptyFactory { owner, category };
                sim.substrate.call_follow_ups.push(note);
                sim.apply_call_follow_ups_for_test(&rules);
            } else {
                let effects = &mut FrameEffects::default();
                super::update_factory_queue(&mut sim, &rules, owner, category, effects);
            }
            let line = sim.production.factories().view(owner, category);
            assert_eq!(line.is_some(), client.is_some(), "{client:?} {note}");
        }
    }
}
