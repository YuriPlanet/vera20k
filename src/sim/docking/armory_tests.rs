use crate::rules::ruleset::RuleSet;
use crate::sim::arena_fixture;
use crate::sim::combat::veterancy::RANK_ELITE_U16;
use crate::sim::passenger::{BoardingArm, board_passenger};
use crate::sim::radio::{self, RadioMessage, RadioPayload, RadioResponse};
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::{FrameEffects, Simulation};

fn armory_rules(extra: &str) -> RuleSet {
    let ini = format!(
        "[General]\nIRepairRate=0\nIRepairStep=1\n\
         [InfantryTypes]\n0=E1\n[BuildingTypes]\n0=ARMR\n\
         [E1]\nStrength=100\nSpeed=4\n\
         [ARMR]\nStrength=800\nArmory=yes\nPassengers=1\n{extra}"
    );
    RuleSet::from_ini(&arena_fixture::clear_ground_ini(&ini)).unwrap()
}

fn armory_arena(rules: &RuleSet) -> (Simulation, u64) {
    let mut sim = arena_fixture::rival_arena(rules, 60);
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let armory = sim
        .spawn_object("ARMR", "Americans", 20, 10, 0, rules)
        .unwrap();
    (sim, armory)
}

fn board_trainee(sim: &mut Simulation, rules: &RuleSet, armory: u64, trainee: u64) {
    for message in [
        RadioMessage::CanEnter,
        RadioMessage::Hello,
        RadioMessage::DockNow,
    ] {
        assert_eq!(
            radio::transmit(
                sim,
                trainee,
                armory,
                message,
                RadioPayload::default(),
                rules,
                &mut FrameEffects::empty()
            ),
            RadioResponse::Roger,
            "{message:?} must admit the trainee"
        );
    }
    assert!(board_passenger(
        sim,
        rules,
        trainee,
        armory,
        BoardingArm::InfantryBuilding,
        None,
        &mut FrameEffects::empty()
    ));
}

fn run_trainee(sim: &mut Simulation, rules: &RuleSet, armory: u64) {
    let now = sim.session.binary_frame();
    assert!(sim.substrate.mission_commence_exact(armory, now).unwrap());
    for _ in 0..32 {
        let _ = crate::sim::docking::building_dock::mission_repair(
            sim,
            rules,
            armory,
            None,
            &mut FrameEffects::empty(),
        );
        if sim
            .substrate
            .entities
            .get(armory)
            .unwrap()
            .passenger_role()
            .passenger_count()
            == 0
        {
            return;
        }
    }
    panic!("armory never released its trainee");
}

/// `Armory=yes` with `Ammo=6`: entering infantry leaves as Elite and exactly
/// one round of the building's Ammo is spent.
#[test]
fn armory_promotes_trainee_to_elite_and_spends_one_ammo() {
    let rules = armory_rules("Ammo=6\n");
    let (mut sim, armory) = armory_arena(&rules);
    let trainee = sim
        .spawn_object("E1", "Americans", 12, 10, 0, &rules)
        .unwrap();

    assert_eq!(
        sim.entities()
            .get(armory)
            .unwrap()
            .ammo()
            .unwrap()
            .current(),
        6
    );
    assert_eq!(
        radio::receive::can_load_query(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.house_alliances,
            &sim.ares_tunnels,
            armory,
            trainee,
            &rules
        ),
        RadioResponse::Roger
    );
    board_trainee(&mut sim, &rules, armory, trainee);
    run_trainee(&mut sim, &rules, armory);

    assert_eq!(
        sim.entities().get(trainee).unwrap().veterancy.rank(),
        RANK_ELITE_U16,
        "Armory trainee must leave at Elite (three stars)"
    );
    assert_eq!(
        sim.entities()
            .get(armory)
            .unwrap()
            .ammo()
            .unwrap()
            .current(),
        5,
        "one promotion spends one Ammo"
    );
}

/// Without `Ammo=`, native takes the absolute value of the constructor's -1,
/// so the Armory promotes exactly one soldier and then stops.
#[test]
fn armory_without_ammo_key_promotes_exactly_one_trainee() {
    let rules = armory_rules("");
    let (mut sim, armory) = armory_arena(&rules);
    let first = sim
        .spawn_object("E1", "Americans", 12, 10, 0, &rules)
        .unwrap();
    assert_eq!(
        sim.entities()
            .get(armory)
            .unwrap()
            .ammo()
            .unwrap()
            .current(),
        -1
    );
    assert_eq!(
        radio::receive::can_load_query(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.house_alliances,
            &sim.ares_tunnels,
            armory,
            first,
            &rules
        ),
        RadioResponse::Roger
    );
    board_trainee(&mut sim, &rules, armory, first);
    run_trainee(&mut sim, &rules, armory);
    assert_eq!(
        sim.entities().get(first).unwrap().veterancy.rank(),
        RANK_ELITE_U16
    );
    assert_eq!(
        sim.entities()
            .get(armory)
            .unwrap()
            .ammo()
            .unwrap()
            .current(),
        0
    );

    let second = sim
        .spawn_object("E1", "Americans", 14, 10, 0, &rules)
        .unwrap();
    assert_eq!(
        radio::receive::can_load_query(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.house_alliances,
            &sim.ares_tunnels,
            armory,
            second,
            &rules
        ),
        RadioResponse::Negatory,
        "the implicit single promotion is spent"
    );
}

/// `Units.RepairRate` replaces the Armory's stock `IRepairRate` threshold:
/// with 0.1 game minutes the trainee stays well past the first frames and
/// leaves only when the custom 90-frame threshold is reached.
#[test]
fn armory_units_repair_rate_controls_the_release_threshold() {
    let rules = armory_rules("Ammo=6\nUnits.RepairRate=0.1\n[General]\nPhobos=yes\n");
    let (mut sim, armory) = armory_arena(&rules);
    let trainee = sim
        .spawn_object("E1", "Americans", 12, 10, 0, &rules)
        .unwrap();

    board_trainee(&mut sim, &rules, armory, trainee);
    assert!(sim.substrate.mission_commence_exact(armory, 0).unwrap());
    let mut released = None;
    for frame in 1..=120 {
        sim.session.set_binary_frame_for_test(frame);
        let _ = crate::sim::docking::building_dock::mission_repair(
            &mut sim,
            &rules,
            armory,
            None,
            &mut FrameEffects::empty(),
        );
        if sim
            .substrate
            .entities
            .get(armory)
            .unwrap()
            .passenger_role()
            .passenger_count()
            == 0
        {
            released = Some(frame);
            break;
        }
    }
    assert!(
        released.is_some_and(|frame| (80..=100).contains(&frame)),
        "custom Units.RepairRate should release near the 90-frame threshold, got {released:?}"
    );
}

/// `Ammo=0` is an Armory with no promotions left.
#[test]
fn armory_with_zero_ammo_refuses_trainees() {
    let rules = armory_rules("Ammo=0\n");
    let (mut sim, armory) = armory_arena(&rules);
    let trainee = sim
        .spawn_object("E1", "Americans", 12, 10, 0, &rules)
        .unwrap();
    assert_eq!(
        radio::receive::can_load_query(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.house_alliances,
            &sim.ares_tunnels,
            armory,
            trainee,
            &rules
        ),
        RadioResponse::Negatory
    );
}

#[test]
fn armory_docking_radio_and_entry_cursor_enforce_elite_deployer_and_ctrl() {
    let rules = RuleSet::from_ini(&arena_fixture::clear_ground_ini(
        "[General]\nIRepairRate=0\nIRepairStep=1\n\
         [InfantryTypes]\n0=E1\n\
         [BuildingTypes]\n0=ARMR\n\
         [E1]\nStrength=100\nSpeed=4\nDeployer=yes\n\
         Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
         [ARMR]\nStrength=800\nArmory=yes\nAmmo=4\nPassengers=0\n",
    ))
    .unwrap();
    let (mut sim, armory) = armory_arena(&rules);
    let trainee = sim
        .spawn_object("E1", "Americans", 12, 10, 0, &rules)
        .unwrap();

    // Non-elite infantry gets Enter on a Passengers=0 Armory for both Select and Attack (Ctrl).
    assert_eq!(
        sim.entry_click_action_with(
            &sim.control_projection(),
            trainee,
            armory,
            crate::sim::world::EntryBaseAction::Select,
            &rules
        ),
        Some(crate::sim::world::EntryClickAction::Enter),
        "non-elite infantry enters Passengers=0 Armory"
    );
    assert_eq!(
        sim.entry_click_action_with(
            &sim.control_projection(),
            trainee,
            armory,
            crate::sim::world::EntryBaseAction::Attack,
            &rules
        ),
        Some(crate::sim::world::EntryClickAction::Enter),
        "Armory entry still applies under Ctrl force-fire"
    );

    // Deployed Deployer leaves base action intact while non-elite, even under Alt move.
    sim.substrate
        .entities
        .get_mut(trainee)
        .unwrap()
        .mission_leaf = crate::sim::mission::leaf::MissionLeafState::infantry_raw_for_test(0, 28);
    assert_eq!(
        sim.entry_click_action_with_modifiers(
            &sim.control_projection(),
            trainee,
            armory,
            crate::sim::world::EntryBaseAction::Other,
            false,
            true,
            &rules
        ),
        None,
        "deployed non-elite Deployer infantry keeps base action over Armory"
    );

    // Already-elite infantry receives NoEnter even when deployed or holding Ctrl/Alt.
    sim.substrate
        .entities
        .get_mut(trainee)
        .unwrap()
        .veterancy
        .set_rank_for_test(RANK_ELITE_U16);
    assert_eq!(
        sim.entry_click_action_with_modifiers(
            &sim.control_projection(),
            trainee,
            armory,
            crate::sim::world::EntryBaseAction::Other,
            false,
            true,
            &rules
        ),
        Some(crate::sim::world::EntryClickAction::NoEnter),
        "deployed elite infantry still receives NoEnter over Armory under Alt"
    );
    sim.substrate
        .entities
        .get_mut(trainee)
        .unwrap()
        .mission_leaf = crate::sim::mission::leaf::MissionLeafState::infantry_raw_for_test(0, 0);
    assert_eq!(
        sim.entry_click_action_with(
            &sim.control_projection(),
            trainee,
            armory,
            crate::sim::world::EntryBaseAction::Select,
            &rules
        ),
        Some(crate::sim::world::EntryClickAction::NoEnter),
        "elite infantry receives NoEnter over Armory"
    );
    assert_eq!(
        sim.entry_click_action_with(
            &sim.control_projection(),
            trainee,
            armory,
            crate::sim::world::EntryBaseAction::Attack,
            &rules
        ),
        Some(crate::sim::world::EntryClickAction::NoEnter),
        "elite infantry receives NoEnter over Armory under Attack/force-fire"
    );

    // Put trainee on Guard (live battlefield idle) before docking radio so
    // Armory CanDock (docking handshake) routes through the Hospital/Armory
    // dock arm, returning Roger and dispatching MoveToCell (queuing Move).
    let _ = sim.substrate.mission_assign_exact(
        trainee,
        crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Guard),
        0,
    );
    assert_eq!(
        radio::transmit(
            &mut sim,
            trainee,
            armory,
            RadioMessage::Hello,
            RadioPayload::default(),
            &rules,
            &mut FrameEffects::empty(),
        ),
        RadioResponse::Roger
    );
    let dock_reply = radio::transmit(
        &mut sim,
        trainee,
        armory,
        RadioMessage::CanDock,
        RadioPayload::default(),
        &rules,
        &mut FrameEffects::empty(),
    );
    assert_eq!(
        dock_reply,
        RadioResponse::Roger,
        "Armory CanDock radio must use the Hospital/Armory dock arm"
    );
    assert_eq!(
        sim.substrate.entities.mission(trainee).unwrap().queued(),
        crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Move),
        "Armory CanDock must dispatch MoveToCell onto the docking trainee"
    );

    // When all contact slots are already filled (trainee occupies slot 0), a new
    // CanDock probes the occupant (IsRepairing -> Negatory on full health) and
    // evicts it via RunAway (which queues Guard on an Enter occupant) while
    // answering Negatory to the newcomer.
    let _ = sim.substrate.mission_assign_exact(
        trainee,
        crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Enter),
        0,
    );
    let newcomer = sim
        .spawn_object("E1", "Americans", 14, 10, 0, &rules)
        .unwrap();
    let busy_reply = radio::transmit(
        &mut sim,
        newcomer,
        armory,
        RadioMessage::CanDock,
        RadioPayload::default(),
        &rules,
        &mut FrameEffects::empty(),
    );
    assert_eq!(
        busy_reply,
        RadioResponse::Negatory,
        "Armory CanDock with full contact slots must return Negatory"
    );
    assert_eq!(
        sim.substrate.entities.mission(trainee).unwrap().queued(),
        crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Guard),
        "Armory CanDock on full contacts must send RunAway, queuing Guard on the occupant"
    );
}
