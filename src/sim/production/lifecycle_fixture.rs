//! Shared production lifecycle test fixtures used by `vera20k-sim` and
//! `vera20k-net` tests.

use super::{ProductionCategory, STARTING_CREDITS, enqueue_by_type};
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::combat::Health;
use crate::sim::game_entity::EntityStoreFixtures;
use crate::sim::intern::InternedId;
use crate::sim::world::{
    Simulation, append_house_base_building_for_test, house_added_to_game, intern_rule_type_ids,
    rng_state, set_next_stable_object_id_for_test,
};

pub(super) fn manager_rules() -> RuleSet {
    RuleSet::from_ini(&manager_ini()).expect("factory manager fixture")
}

pub(super) fn manager_ini() -> IniFile {
    IniFile::from_str(
        "[Countries]\n0=Americans\n1=Russians\n[InfantryTypes]\n0=E1\n1=SLAV\n\
         [VehicleTypes]\n0=MTNK\n1=SMIN\n\
         [AircraftTypes]\n0=HORN\n1=ORCA\n\
         [BuildingTypes]\n0=GAPILE\n1=GAWEAP\n2=GACNST\n3=YAREFN\n4=GATECH\n5=GAAIRC\n6=GAPOWR\n\
         [E1]\nName=GI\nCost=200\nStrength=100\nArmor=flak\nSpeed=4\nSight=5\nTechLevel=1\nOwner=Americans\nLocomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
         [SLAV]\nStrength=125\nSpeed=4\nStorage=4\nLocomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
         [MTNK]\nName=Tank\nCost=700\nStrength=300\nArmor=heavy\nSpeed=6\nSight=6\nTechLevel=1\nOwner=Americans\nSpawns=HORN\nSpawnsNumber=3\nSpawnRegenRate=600\nSpawnReloadRate=25\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         [SMIN]\nCost=900\nStrength=2000\nSpeed=3\nTechLevel=1\nOwner=Americans\nPrerequisite=GATECH\nEnslaves=SLAV\nSlavesNumber=2\nSlaveRegenRate=500\nSlaveReloadRate=25\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         [HORN]\nStrength=75\nSpeed=14\nAmmo=1\n\
         [ORCA]\nCost=1000\nStrength=200\nSpeed=8\nTechLevel=1\nOwner=Americans\n\
         [GAPILE]\nOwner=Americans\nFactory=InfantryType\n\
         [GAWEAP]\nOwner=Americans\nFactory=UnitType\n\
         [GACNST]\nOwner=Americans\nFactory=BuildingType\nConstructionYard=yes\n\
         [YAREFN]\nCost=1000\nStrength=2000\nFoundation=1x1\nTechLevel=1\nOwner=Americans\nEnslaves=SLAV\nSlavesNumber=2\nSlaveRegenRate=500\nSlaveReloadRate=25\n\
         [GAPOWR]\nCost=800\nStrength=500\nFoundation=1x1\nTechLevel=1\nOwner=Americans\n\
         [GATECH]\nStrength=500\n\
         [GAAIRC]\nOwner=Americans\nFactory=AircraftType\nHelipad=yes\n",
    )
}

pub(super) fn world(seed: u64) -> (Simulation, RuleSet, InternedId) {
    world_with(manager_rules(), seed)
}

pub(super) fn world_with(rules: RuleSet, seed: u64) -> (Simulation, RuleSet, InternedId) {
    let mut sim = Simulation::with_seed(seed);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 50_000, 10,
        ));
    spawn_structure(&mut sim, &rules, 1, "Americans", "GAWEAP", 10, 10);
    spawn_structure(&mut sim, &rules, 2, "Americans", "GAPILE", 14, 10);
    spawn_structure(&mut sim, &rules, 3, "Americans", "GACNST", 18, 10);
    spawn_structure(&mut sim, &rules, 4, "Americans", "GATECH", 22, 10);
    (sim, rules, owner)
}

pub(super) fn spawn_structure(
    sim: &mut Simulation,
    rules: &RuleSet,
    sid: u64,
    owner: &str,
    type_id: &str,
    rx: u16,
    ry: u16,
) {
    let owner_id = sim.interner.intern(owner);
    let type_id_interned = sim.interner.intern(type_id);
    sim.houses.get_or_register_for_test(owner_id, || {
        crate::sim::house_state::HouseState::new(owner_id, 0, None, true, STARTING_CREDITS, 10)
    });
    // LogicClass visits Houses through its constructor-ordered vector. Raw
    // placed-building fixtures must admit their House as well as its storage.
    let (mut ge, ge_hot) = crate::sim::game_entity::GameEntity::new_at_frame_zero_for_test(
        sid,
        rx,
        ry,
        0,
        0,
        owner_id,
        Health::new(1000),
        type_id_interned,
        crate::map::entities::EntityCategory::Structure,
        0,
        5,
        false,
    );
    ge.building_art.set_actually_placed_for_test(true);
    if let Some(object) = rules.object(type_id) {
        *ge.tracking_facts_mut_for_test() = crate::sim::house_tracking::TrackingFacts::of(
            crate::map::entities::EntityCategory::Structure,
            object,
            rules,
        );
    }
    sim.substrate.entities.insert_pair((ge, ge_hot));
    let status = sim.substrate.entities.status_mut_for_test(sid).unwrap();
    status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
    status.set_in_playfield_for_test(true);
    sim.substrate
        .entities
        .finish_building_construction_for_test(sid);
    stamp_type_foundation(sim, rules, sid);
    // Use the lifecycle boundary so the fixture is a placed (not factory-held)
    // structure and raw-store consumers see the same Mark state as gameplay.
    let _ = sim.mark_entity_put(sid, crate::sim::world::UninitContext::new(rules));
    append_house_base_building_for_test(&sim.substrate, &mut sim.houses, sid);
    // Its house counts it as tracked and on the map, as CanBuild's
    // prerequisites read them.
    crate::sim::house_tracking::HouseTracking::register_object(
        &mut sim.substrate,
        &mut sim.houses,
        sid,
    );
    house_added_to_game(
        &mut sim.substrate.entities,
        &sim.interner,
        &mut sim.houses,
        &mut sim.power_states,
        sid,
        rules,
    );
    crate::sim::house_tracking::HouseTracking::register_factory(
        &mut sim.substrate,
        &mut sim.houses,
        sid,
    );
    if sim.next_stable_object_id() <= sid {
        set_next_stable_object_id_for_test(&mut sim.substrate.next_stable_object_id, sid + 1);
    }
}

/// Give a [`spawn_structure`] fixture the foundation construction copies from
/// its type's `Foundation=` (`stamp_building_cell_profile`), which its
/// GetCoords and first Mark read. Changing an already-marked fixture's footprint
/// also requires the normal Remove/Put boundary to refresh its occupied cells.
pub(super) fn stamp_type_foundation(sim: &mut Simulation, rules: &RuleSet, sid: u64) {
    let entity = sim
        .substrate
        .entities
        .get(sid)
        .expect("a spawned structure");
    let foundation = sim
        .interner
        .object_type(entity.type_ref(), rules)
        .expect("the structure's type")
        .foundation
        .clone();
    sim.substrate
        .entities
        .get_mut(sid)
        .expect("a spawned structure")
        .seldom
        .type_facts
        .set_foundation_for_test(foundation.into());
}

pub(super) fn held_id(sim: &Simulation, owner: InternedId, category: ProductionCategory) -> u64 {
    sim.production
        .factories()
        .view(owner, category)
        .unwrap()
        .object
        .unwrap()
        .entity_id
        .unwrap()
}

/// House4F9265 permits only PlayerPtr's Sidebar6A7D20 publication. The same
/// raw ABANDON10/ABANDON_ALL2E stream then executes on every network receiver.
pub fn prerequisite_loss_cancellation_fixture(
    transfer: impl FnOnce(&mut Simulation, &mut Simulation, &[crate::sim::command::CommandRecord]),
) {
    use crate::sim::command::{ProductionEvent, ProductionRecord};
    use crate::sim::command_queue::FrameChecksumState;
    use crate::sim::house_state::HouseState;
    use crate::sim::scenario_session::ScenarioGameMode;
    use crate::sim::world::FrameEffects;

    let (mut sender, rules, owner) = world(0x6aa6_0021);
    let (mut receiver, _, _) = world(0x6aa6_0021);
    for sim in [&mut sender, &mut receiver] {
        let other = sim.interner.intern("Russians");
        sim.houses
            .register(HouseState::new(other, 1, None, true, 50_000, 10));
        sim.session.set_current_house_for_test(Some(owner));
        sim.session.set_game_mode(ScenarioGameMode::Lan);
        // An admitted build and its valid successor precede the prerequisite
        // loss. All publication/receiver decisions below use ordinary owners.
        for name in ["SMIN", "MTNK"] {
            assert!(
                enqueue_by_type(
                    sim,
                    &rules,
                    "Americans",
                    name,
                    &mut FrameEffects::default(),
                    false
                )
                .is_ok()
            );
        }
        sim.uninit_with_rules(4, &rules);
        assert!(sim.houses[&owner].tech_recheck_pending());
    }
    let other = receiver.interner.get("Russians").unwrap();
    receiver.session.set_current_house_for_test(Some(other));
    let held = held_id(&sender, owner, ProductionCategory::Vehicle);
    let rng = rng_state(&sender.scenario_rng, &sender.main_rng, &sender.mapgen_rng);
    let events = sender.recheck_house_tech_tree(owner, &rules, &mut Default::default());
    assert!(
        receiver
            .recheck_house_tech_tree(owner, &rules, &mut Default::default())
            .is_empty(),
        "a remote human clears its recheck without publishing another strip"
    );
    assert!(!sender.houses[&owner].tech_recheck_pending());
    assert!(!receiver.houses[&owner].tech_recheck_pending());
    assert_eq!(
        rng_state(&sender.scenario_rng, &sender.main_rng, &sender.mapgen_rng),
        rng
    );
    assert_eq!(
        held_id(&sender, owner, ProductionCategory::Vehicle),
        held,
        "publication cannot cancel the product before the shared record executes"
    );
    assert!(sender.issue_local_commands(events));
    let records = sender
        .network_command_queues()
        .local_records()
        .expect("generated cancellation must be publishable by the native codec")
        .into_iter()
        .cloned()
        .collect::<Vec<_>>();
    let typed = records
        .iter()
        .map(|record| ProductionRecord::decode(record).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        typed.iter().map(|event| event.event).collect::<Vec<_>>(),
        [ProductionEvent::Abandon, ProductionEvent::AbandonAll]
    );
    for event in typed {
        // SMIN is VehicleTypes index1 in the existing fixture. The record's
        // actual House/frame/type selector, rather than outer metadata, travels.
        assert_eq!(
            (event.house_id, event.frame, event.type_index, event.naval),
            (0, 0, 1, 0)
        );
    }
    assert!(
        receiver
            .network_command_queues()
            .local_records()
            .unwrap()
            .is_empty()
    );
    transfer(&mut sender, &mut receiver, &records);
    for sim in [&mut sender, &mut receiver] {
        let tick = sim.session.tick() + 1;
        // The received packet's FRAMEINFO uses the ordinary borrowed checksum
        // owner too; it is not removed to isolate the two gameplay records.
        let mut checksums = FrameChecksumState::new();
        assert_eq!(
            sim.apply_due_commands(
                &[],
                &rules,
                tick,
                &mut FrameEffects::default().with_network_commands(&mut checksums),
            )
            .0,
            2
        );
        assert_eq!(sim.synchronized_network_command_count(), 0);
        assert!(
            sim.entities().get(held).is_none(),
            "the rejected held product is disposed"
        );
        let active = held_id(sim, owner, ProductionCategory::Vehicle);
        assert_eq!(
            sim.interner
                .resolve(sim.entities().get(active).unwrap().type_ref()),
            "MTNK",
            "ABANDON_ALL must not remove the valid promoted successor"
        );
    }
    assert_eq!(
        rng_state(&sender.scenario_rng, &sender.main_rng, &sender.mapgen_rng),
        rng_state(
            &receiver.scenario_rng,
            &receiver.main_rng,
            &receiver.mapgen_rng
        )
    );
    assert_eq!(sender.state_hash(), receiver.state_hash());
}

pub(super) fn children(sim: &Simulation, parent: u64) -> Vec<u64> {
    let ids: Vec<_> = if let Some(manager) = sim.substrate.spawn_manager(parent) {
        manager
            .slots()
            .iter()
            .map(|slot| slot.spawn().unwrap())
            .collect()
    } else {
        sim.substrate
            .slave_managers
            .get(parent)
            .map(|manager| manager.slaves().collect())
            .unwrap_or_default()
    };
    for &id in &ids {
        let (child, status) = sim
            .substrate
            .entities
            .get_with_status(id)
            .expect("held manager child remains represented");
        assert!(status.in_limbo() && !status.cell_marked());
        assert!(
            child.seldom.spawn_owner_id.owner() == Some(parent)
                || child.seldom.slave.owner() == Some(parent)
        );
    }
    ids
}

pub(super) fn assert_constructor_words(
    sim: &Simulation,
    parent: u64,
    expected: &mut crate::sim::rng::SimRng,
) {
    for id in std::iter::once(parent).chain(children(sim, parent)) {
        let word = (expected.next_u32() & 0xffff) as u16;
        assert_eq!(
            sim.substrate
                .entities
                .get(id)
                .unwrap()
                .techno_ctor_random_word(),
            word
        );
    }
    assert_eq!(sim.scenario_rng.logical_state(), expected.logical_state());
}
