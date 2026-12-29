//! The radio receivers' native exchanges ([`super`]).

use crate::map::entities::EntityCategory;
use crate::sim::combat::Health;
use crate::sim::game_entity::GameEntity;
use crate::sim::radio::{
    RadioMessage, RadioPayload, RadioResponse, RadioTestEvent, broadcast, clear_test_trace,
    take_test_trace, transmit,
};
use crate::sim::world::Simulation;

fn spawn_refinery(
    entities: &mut crate::sim::entity_store::EntityStore,
    interner: &mut crate::sim::intern::StringInterner,
    sid: u64,
    owner: &str,
    capacity: usize,
) {
    let owner_id = interner.intern(owner);
    let type_id = interner.intern("GAREFN");
    let (mut ge, ge_hot) = GameEntity::new_at_frame_zero_for_test(
        sid,
        10,
        10,
        0,
        0,
        owner_id,
        Health::new(900),
        type_id,
        EntityCategory::Structure,
        0,
        5,
        false,
    );
    ge.seldom.radio_contacts.set_capacity(capacity);
    entities.insert_with_hot_for_test(ge, ge_hot);
}

fn spawn_miner(
    entities: &mut crate::sim::entity_store::EntityStore,
    interner: &mut crate::sim::intern::StringInterner,
    sid: u64,
    owner: &str,
) {
    let owner_id = interner.intern(owner);
    let type_id = interner.intern("HARV");
    let ge = GameEntity::new_at_frame_zero_for_test(
        sid,
        12,
        12,
        0,
        0,
        owner_id,
        Health::new(200),
        type_id,
        EntityCategory::Unit,
        0,
        5,
        true,
    );
    entities.insert_pair(ge);
}

fn hello(sim: &mut Simulation, sender: u64, target: u64) -> RadioResponse {
    transmit(
        sim,
        sender,
        target,
        RadioMessage::Hello,
        RadioPayload::default(),
        crate::rules::ruleset::RuleSet::empty_for_test(),
        &mut crate::sim::world::FrameEffects::default(),
    )
}

fn infantry_output_link(weapons_factory: bool) -> (Simulation, crate::rules::ruleset::RuleSet) {
    use crate::rules::ini_parser::IniFile;
    let rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(&format!(
        "[InfantryTypes]\n0=E1\n[E1]\nStrength=125\n\
         [BuildingTypes]\n0=GAPILE\n[GAPILE]\nStrength=500\n\
         WeaponsFactory={weapons_factory}\nHospital=no\n"
    )))
    .unwrap();
    let mut sim = Simulation::with_seed(31);
    spawn_refinery(
        &mut sim.substrate.entities,
        &mut sim.interner,
        2,
        "Americans",
        3,
    );
    let type_ref = sim.intern("GAPILE");
    let (building, building_status) = sim
        .substrate
        .entities
        .get_mut_with_status_for_test(2)
        .unwrap();
    building.set_type_ref_for_test(type_ref);
    building_status
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
    building_status
        .lifecycle_mut_for_test()
        .set_cell_marked_for_test(true);
    let owner = sim.intern("Americans");
    let type_ref = sim.intern("E1");
    let (mut infantry, mut infantry_hot) = GameEntity::new_at_frame_for_test(
        1,
        15,
        16,
        0,
        128,
        owner,
        Health::new(125),
        type_ref,
        EntityCategory::Infantry,
        0,
        5,
        false,
        0,
    );
    infantry_hot
        .status_mut_for_test()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
    infantry_hot
        .status_mut_for_test()
        .lifecycle_mut_for_test()
        .set_cell_marked_for_test(true);
    infantry.seldom.radio_contacts.set_capacity(3);
    sim.substrate
        .entities
        .insert_with_hot_for_test(infantry, infantry_hot);
    assert_eq!(hello(&mut sim, 1, 2), RadioResponse::Roger);
    assert_eq!(
        transmit(
            &mut sim,
            1,
            2,
            RadioMessage::Tether,
            RadioPayload::default(),
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        ),
        RadioResponse::Roger
    );
    crate::sim::radio::take_transmit_log();
    clear_test_trace();
    (sim, rules)
}

/// Original P2 output frames268/485: ExitObject444DC3/444DD9 sends
/// HELLO2 then9; Foot4D90D9 reaches Techno6F4C6F, then three nested24
/// sends end with the innermost Radio/Object default0. The jump table
/// at6F4E88 maps9 to the same arm as7/0x16. This compares the radio
/// sequence, contacts/tether and unchanged RNG, not the other Exit work.
/// Native packet: basic-factory-output-prerequisites-research,
/// rally-consumer-handoff-primary-2.json, SHA00632f4d2610f63a4afe53513bd7441d834d51d8c46ee67480c7fbb17ad893e6.
#[test]
fn barracks_output_hello_then_nine_replays_native_reciprocal_tether() {
    let (mut sim, rules) = infantry_output_link(false);
    // Use the same canonical bus to return the reusable linked fixture to
    // the supplied pre-output state: no contacts and no tether.
    assert_eq!(
        transmit(
            &mut sim,
            2,
            1,
            RadioMessage::Break,
            RadioPayload::default(),
            &rules,
            &mut crate::sim::world::FrameEffects::default()
        ),
        RadioResponse::Roger
    );
    for id in [1, 2] {
        let entity = sim.substrate.entities.get(id).unwrap();
        assert!(entity.seldom.radio_contacts.is_empty());
        assert_eq!(entity.seldom.tether.partner(), None);
    }
    crate::sim::radio::take_transmit_log();
    clear_test_trace();
    let rng = crate::sim::world::rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
    assert_eq!(
        transmit(
            &mut sim,
            2,
            1,
            RadioMessage::Hello,
            RadioPayload::default(),
            &rules,
            &mut crate::sim::world::FrameEffects::default()
        ),
        RadioResponse::Roger
    );
    assert_eq!(
        transmit(
            &mut sim,
            2,
            1,
            RadioMessage::TetherBack,
            RadioPayload::default(),
            &rules,
            &mut crate::sim::world::FrameEffects::default()
        ),
        RadioResponse::Roger
    );
    let actual = crate::sim::radio::take_transmit_log()
        .into_iter()
        .map(|row| (row.sender_sid, row.msg, row.target_sid, row.reply))
        .collect::<Vec<_>>();
    assert_eq!(
        actual,
        vec![
            (2, 2, 1, Some(1)),
            (2, 9, 1, Some(1)),
            (1, 24, 2, Some(1)),
            (2, 24, 1, Some(1)),
            (1, 24, 2, Some(0)),
        ]
    );
    for (id, peer) in [(1, 2), (2, 1)] {
        let entity = sim.substrate.entities.get(id).unwrap();
        assert_eq!(entity.seldom.radio_contacts.len(), 1);
        assert!(entity.has_live_contact_with(peer));
        assert_eq!(entity.seldom.tether.partner(), Some(peer));
    }
    assert_eq!(
        crate::sim::world::rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
        rng
    );
}

/// Original P2 human GAPILE output:51A80C→43CDDD→6F4C29; all three
/// native RNG objects remain unchanged by the five nested transactions.
/// Saved executable witness: basic-factory-output-prerequisites-research,
/// manifest3b42b8512826dc477250a2b894585724db4cb35264770618729c8fd47a083bf5.
/// Extra sparse contacts check the existing bus's bounded teardown, not a
/// forced factory clear. The class/type priors and radio replies are native.
#[test]
fn infantry_output_clearance_replays_native_nested_release_and_preserves_other_links() {
    let (mut sim, rules) = infantry_output_link(false);
    for id in [1, 2] {
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .seldom
            .radio_contacts
            .set_slot(2, 99);
    }
    let rng_before =
        crate::sim::world::rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);

    assert_eq!(
        transmit(
            &mut sim,
            1,
            2,
            RadioMessage::RequestClearance,
            RadioPayload::default(),
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        ),
        RadioResponse::Roger
    );

    let actual = crate::sim::radio::take_transmit_log()
        .into_iter()
        .map(|event| (event.sender_sid, event.msg, event.target_sid, event.reply))
        .collect::<Vec<_>>();
    // Original entry order; nested replies are filled on return.
    assert_eq!(
        actual,
        vec![
            (1, 8, 2, Some(1)),
            (2, 25, 1, Some(1)),
            (1, 25, 2, Some(1)),
            (2, 25, 1, Some(0)),
            (2, 3, 1, Some(1)),
        ]
    );
    for id in [1, 2] {
        let entity = sim.substrate.entities.get(id).unwrap();
        assert_eq!(entity.seldom.tether.partner(), None);
        assert_eq!(entity.seldom.radio_contacts.slot(0), None);
        assert_eq!(entity.seldom.radio_contacts.slot(1), None);
        assert_eq!(entity.seldom.radio_contacts.slot(2), Some(99));
    }
    assert_eq!(
        crate::sim::world::rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
        rng_before
    );
}

#[test]
fn lifecycle_authority_limbo_break_uses_sparse_slot_order() {
    let mut sim = Simulation::new();
    spawn_miner(
        &mut sim.substrate.entities,
        &mut sim.interner,
        1,
        "Americans",
    );
    spawn_refinery(
        &mut sim.substrate.entities,
        &mut sim.interner,
        2,
        "Americans",
        1,
    );
    spawn_refinery(
        &mut sim.substrate.entities,
        &mut sim.interner,
        3,
        "Americans",
        1,
    );
    spawn_refinery(
        &mut sim.substrate.entities,
        &mut sim.interner,
        4,
        "Americans",
        1,
    );

    let sender = sim.substrate.entities.get_mut(1).unwrap();
    sender.seldom.radio_contacts.set_capacity(4);
    assert_eq!(sender.seldom.radio_contacts.insert(2), Some(0));
    assert_eq!(sender.seldom.radio_contacts.insert(3), Some(1));
    assert_eq!(sender.seldom.radio_contacts.insert(4), Some(2));
    assert_eq!(sender.seldom.radio_contacts.remove(3), Some(1));
    sim.substrate
        .entities
        .get_mut(2)
        .unwrap()
        .seldom
        .radio_contacts
        .insert(1);
    sim.substrate
        .entities
        .get_mut(4)
        .unwrap()
        .seldom
        .radio_contacts
        .insert(1);

    clear_test_trace();
    broadcast(
        &mut sim,
        1,
        RadioMessage::Break,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        &mut crate::sim::world::FrameEffects::default(),
    );
    let trace = take_test_trace();

    let reads = trace
        .iter()
        .filter_map(|event| match event {
            RadioTestEvent::BroadcastSlotRead {
                slot, target_sid, ..
            } => Some((*slot, *target_sid)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        reads,
        vec![(0, Some(2)), (1, None), (2, Some(4)), (3, None)]
    );

    let targets = trace
        .iter()
        .filter_map(|event| match event {
            RadioTestEvent::SenderBreakCleared { target_sid, .. } => Some(*target_sid),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(targets, vec![2, 4]);
    assert!(
        sim.substrate
            .entities
            .get(1)
            .unwrap()
            .seldom
            .radio_contacts
            .is_empty()
    );
}

#[test]
fn lifecycle_authority_break_sender_is_clear_before_receiver_effect() {
    let mut sim = Simulation::new();
    spawn_refinery(
        &mut sim.substrate.entities,
        &mut sim.interner,
        2,
        "Americans",
        1,
    );
    spawn_miner(
        &mut sim.substrate.entities,
        &mut sim.interner,
        1,
        "Americans",
    );
    assert_eq!(hello(&mut sim, 1, 2), RadioResponse::Roger);
    transmit(
        &mut sim,
        1,
        2,
        RadioMessage::Tether,
        RadioPayload::default(),
        crate::rules::ruleset::RuleSet::empty_for_test(),
        &mut crate::sim::world::FrameEffects::default(),
    );

    clear_test_trace();
    transmit(
        &mut sim,
        1,
        2,
        RadioMessage::Break,
        RadioPayload::default(),
        crate::rules::ruleset::RuleSet::empty_for_test(),
        &mut crate::sim::world::FrameEffects::default(),
    );

    assert_eq!(
        take_test_trace(),
        vec![
            RadioTestEvent::SenderBreakCleared {
                sender_sid: 1,
                target_sid: 2,
            },
            RadioTestEvent::ReceiverClassEffect {
                receiver_sid: 2,
                sender_sid: 1,
            },
            RadioTestEvent::ReceiverCommonCleared {
                receiver_sid: 2,
                sender_sid: 1,
            },
        ]
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(1)
            .unwrap()
            .seldom
            .tether
            .partner(),
        None
    );
    assert!(
        !sim.substrate
            .entities
            .get(2)
            .unwrap()
            .seldom
            .radio_contacts
            .contains(1)
    );
}

#[test]
fn lifecycle_authority_stale_break_contact_is_idempotent() {
    let mut sim = Simulation::new();
    spawn_miner(
        &mut sim.substrate.entities,
        &mut sim.interner,
        1,
        "Americans",
    );
    spawn_miner(
        &mut sim.substrate.entities,
        &mut sim.interner,
        2,
        "Americans",
    );
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .seldom
        .radio_contacts
        .insert(2);

    transmit(
        &mut sim,
        1,
        2,
        RadioMessage::Break,
        RadioPayload::default(),
        crate::rules::ruleset::RuleSet::empty_for_test(),
        &mut crate::sim::world::FrameEffects::default(),
    );
    transmit(
        &mut sim,
        1,
        2,
        RadioMessage::Break,
        RadioPayload::default(),
        crate::rules::ruleset::RuleSet::empty_for_test(),
        &mut crate::sim::world::FrameEffects::default(),
    );

    assert!(
        sim.substrate
            .entities
            .get(1)
            .unwrap()
            .seldom
            .radio_contacts
            .is_empty()
    );
    assert!(
        sim.substrate
            .entities
            .get(2)
            .unwrap()
            .seldom
            .radio_contacts
            .is_empty()
    );
}

/// Replays original Unit737430 message0F with supplied signed cargo,
/// binary64 Size/SizeLimit, alliance and refusal controls.
#[test]
fn unit_transport_can_enter_matches_original_radio_controls() {
    use crate::rules::ini_parser::IniFile;
    use crate::sim::capture_manager::{CaptureManagerState, MindControlLink};
    use crate::sim::passenger::{PassengerCargo, PassengerRole};
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/unit_transport_can_enter.json",
    ))
    .unwrap();
    for row in corpus["rows"].as_array().unwrap() {
        let input = &row["input"];
        let capacity = input["capacity"].as_i64().unwrap();
        let limit = input["size_limit"].as_f64().unwrap();
        let size = input["passenger_size"].as_f64().unwrap();
        let rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(&format!(
            "[VehicleTypes]\n0=TRAN\n[TRAN]\nStrength=100\nPassengers={capacity}\nSizeLimit={limit}\n\
             [InfantryTypes]\n0=E1\n[E1]\nStrength=100\nSize={size}\n"
        )))
        .unwrap();
        let mut sim = Simulation::with_seed(31);
        let own = sim.intern("Americans");
        let other = sim.intern("Russians");
        if input["allied"].as_bool().unwrap_or(false) {
            sim.house_alliances_mut_for_test()
                .insert("AMERICANS".into(), ["RUSSIANS".into()].into());
        }
        if input["reverse_allied"].as_bool().unwrap_or(false) {
            sim.house_alliances_mut_for_test()
                .insert("RUSSIANS".into(), ["AMERICANS".into()].into());
        }
        let carrier_type = sim.intern("TRAN");
        let (mut carrier, mut carrier_hot) = GameEntity::new_at_frame_for_test(
            1,
            10,
            10,
            128,
            128,
            own,
            Health::new(100),
            carrier_type,
            EntityCategory::Unit,
            0,
            5,
            false,
            0,
        );
        let mut cargo = PassengerCargo::new(capacity.max(0) as u32, limit);
        for (index, entry) in input["cargo_sizes"].as_array().unwrap().iter().enumerate() {
            cargo.board_forced_chain(&[(10 + index as u64, entry.as_f64().unwrap())]);
        }
        carrier.set_passenger_role_for_test(PassengerRole::transport(cargo));
        if input["warped"].as_bool().unwrap_or(false) {
            carrier.set_temporal_for_test(
                carrier_hot.status_mut_for_test(),
                crate::sim::temporal::TemporalState::warped_by_for_test(99),
            );
        }
        sim.substrate
            .entities
            .insert_with_hot_for_test(carrier, carrier_hot);
        let passenger_type = sim.intern("E1");
        let (mut passenger, passenger_hot) = GameEntity::new_at_frame_for_test(
            2,
            10,
            10,
            128,
            128,
            if input["other_house"].as_bool().unwrap_or(false) {
                other
            } else {
                own
            },
            Health::new(100),
            passenger_type,
            EntityCategory::Infantry,
            0,
            5,
            false,
            0,
        );
        if input["controlled"].as_bool().unwrap_or(false) {
            *passenger.seldom.mind_control = MindControlLink::controlled_by_for_test(99);
        }
        if input["parasite"].as_bool().unwrap_or(false) {
            passenger.parasite_mut().set_eater_for_test(Some(99));
        }
        if input["controlling"].as_bool().unwrap_or(false)
            || input["empty_controller"].as_bool().unwrap_or(false)
        {
            passenger.set_capture_manager_for_test(Box::new(
                CaptureManagerState::with_victims_for_test(
                    1,
                    false,
                    if input["controlling"].as_bool().unwrap_or(false) {
                        &[99]
                    } else {
                        &[]
                    },
                ),
            ));
        }
        sim.substrate
            .entities
            .insert_with_hot_for_test(passenger, passenger_hot);
        if input["building"].as_bool().unwrap_or(false) {
            sim.substrate.occupancy.add(
                10,
                10,
                99,
                crate::sim::movement::locomotor::MovementLayer::Ground,
                None,
                crate::sim::occupancy::CellListInsertion::AppendBuilding,
            );
        }
        let before =
            crate::sim::world::rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
        let sender = (!input["no_sender"].as_bool().unwrap_or(false)).then_some(2);
        let response = super::receive_radio(
            &mut sim,
            1,
            sender,
            RadioMessage::CanEnter,
            RadioPayload::default(),
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(
            u64::from(response.code()),
            row["reply"].as_u64().unwrap(),
            "{}",
            input["name"]
        );
        assert_eq!(
            crate::sim::world::rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
            before,
            "{}",
            input["name"]
        );
    }
}

/// The aircraft receiver's transport arms need `Carryall=` (`+0xDFC`) or
/// `Passengers=` (`+0x5E0`); no retail aircraft type sets either, so 8
/// and 0xE take the Foot path and CAN_LOAD answers 0.
#[test]
fn retail_fly_aircraft_take_no_radio_passengers() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_rulesmd_rules() else {
        return;
    };
    assert!(!rules.aircraft_ids.is_empty());
    for name in &rules.aircraft_ids {
        let object = rules.object(name).unwrap();
        assert!(!object.carryall, "{name}");
        assert_eq!(object.passengers, 0, "{name}");
    }
}

/// Ares 3.0 10048D10 (hook 0x41949F): below `Passengers=`, a sender of a
/// type the aircraft's `Passengers.Disallowed` lists is NEGATORY.
#[test]
fn ares_aircraft_transport_refuses_a_disallowed_passenger() {
    use crate::rules::ini_parser::IniFile;
    use crate::sim::passenger::{PassengerCargo, PassengerRole};
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(
        "[AircraftTypes]\n0=SHAD\n[SHAD]\nStrength=200\nPassengers=2\n\
         Passengers.Disallowed=E2\n\
         [InfantryTypes]\n0=E1\n1=E2\n[E1]\nStrength=100\n[E2]\nStrength=100\n",
    ))
    .unwrap();
    let mut sim = Simulation::with_seed(31);
    let own = sim.intern("Americans");
    let plane_type = sim.intern("SHAD");
    let (mut plane, plane_hot) = GameEntity::new_at_frame_for_test(
        1,
        10,
        10,
        128,
        128,
        own,
        Health::new(200),
        plane_type,
        EntityCategory::Aircraft,
        0,
        5,
        false,
        0,
    );
    plane.set_passenger_role_for_test(PassengerRole::transport(PassengerCargo::new(2, 0.0)));
    sim.substrate
        .entities
        .insert_with_hot_for_test(plane, plane_hot);
    for (id, name) in [(2, "E1"), (3, "E2")] {
        let gi_type = sim.intern(name);
        let (gi, gi_hot) = GameEntity::new_at_frame_for_test(
            id,
            11,
            10,
            128,
            128,
            own,
            Health::new(100),
            gi_type,
            EntityCategory::Infantry,
            0,
            5,
            false,
            0,
        );
        sim.substrate.entities.insert_with_hot_for_test(gi, gi_hot);
    }
    assert_eq!(
        super::can_load_query(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.house_alliances,
            &sim.ares_tunnels,
            1,
            2,
            &rules
        ),
        RadioResponse::Roger
    );
    assert_eq!(
        super::can_load_query(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.house_alliances,
            &sim.ares_tunnels,
            1,
            3,
            &rules
        ),
        RadioResponse::Negatory
    );
}

/// Phobos `TechnoClass_ReceiveCommand_Repair`: a `UnitReload` building with
/// `Units.RepairRate` skips an ordinary REPAIR_TICK and pays/heals only the
/// periodic arm's SeparateRepair tick, with the building's step and percent.
#[test]
fn custom_unit_repair_terms_suppress_the_stock_tick_and_price_the_periodic_one() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::intern::StringInterner;

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=yes\nRepairStep=10\nRepairPercent=1\n\
         [BuildingTypes]\n0=GAPILE\n1=GAFAST\n2=GADEF\n\
         [GAPILE]\nUnitReload=yes\nUnits.RepairRate=0.02\n\
         Units.RepairStep=40\nUnits.RepairPercent=2\nUnits.UseRepairCost=yes\n\
         [GAFAST]\nUnitReload=yes\nUnits.RepairRate=0.02\n\
         Units.RepairStep=40\nUnits.RepairPercent=2\nUnits.UseRepairCost=no\n\
         [GADEF]\nUnitReload=yes\nUnits.RepairRate=0.02\n\
         Units.RepairStep=40\nUnits.RepairPercent=2\n\
         [VehicleTypes]\n0=HARV\n[HARV]\nStrength=1000\nCost=1000\n\
         [InfantryTypes]\n0=E1\n[E1]\nStrength=125\nCost=100\n",
    ))
    .expect("custom unit repair rules");
    assert!(rules.phobos());
    let mut interner = StringInterner::new();
    let building_id = interner.intern("GAPILE");
    let free_id = interner.intern("GAFAST");
    let default_id = interner.intern("GADEF");
    let vehicle_id = interner.intern("HARV");
    let infantry_id = interner.intern("E1");
    let building = interner.object_type(building_id, &rules).expect("GAPILE");
    let free = interner.object_type(free_id, &rules).expect("GAFAST");
    let default = interner.object_type(default_id, &rules).expect("GADEF");
    let vehicle = interner.object_type(vehicle_id, &rules).expect("HARV");
    let infantry = interner.object_type(infantry_id, &rules).expect("E1");
    assert_eq!(building.phobos_units_repair_rate, Some(f64::from(0.02_f32)));
    assert_eq!(building.phobos_units_repair_step, Some(40));
    assert_eq!(building.phobos_units_repair_percent, Some(2.0));
    assert_eq!(building.phobos_units_use_repair_cost, Some(true));
    assert_eq!(free.phobos_units_use_repair_cost, Some(false));

    let stock = super::unit_repair_terms(&rules, Some(building), false, vehicle, false);
    assert!(stock.suppressed);
    assert_eq!((stock.heal, stock.cost), (1, 0));

    let separate = super::unit_repair_terms(&rules, Some(building), false, vehicle, true);
    assert!(!separate.suppressed);
    assert_eq!(separate.heal, 40);
    // Cost 1000 / (Strength 1000 / step 40) * 2 = 80.
    assert_eq!(separate.cost, 80);

    let free_special = super::unit_repair_terms(&rules, Some(free), false, vehicle, true);
    assert_eq!((free_special.heal, free_special.cost), (40, 0));
    // GAFAST leaves UseRepairCost=false: both categories are free.
    let free_infantry = super::unit_repair_terms(&rules, Some(free), true, infantry, true);
    assert_eq!((free_infantry.heal, free_infantry.cost), (40, 0));
    // GADEF leaves UseRepairCost unset: infantry pays nothing by default,
    // while a vehicle pays the custom percentage.
    let default_infantry = super::unit_repair_terms(&rules, Some(default), true, infantry, true);
    assert_eq!((default_infantry.heal, default_infantry.cost), (40, 0));
    let default_vehicle = super::unit_repair_terms(&rules, Some(default), false, vehicle, true);
    assert_eq!((default_vehicle.heal, default_vehicle.cost), (40, 80));

    // A `[General] Phobos=no` master switch keeps the authored keys inert.
    let mut off = rules.clone();
    off.set_phobos_for_test(false);
    assert!(!off.phobos());
    let stock_off = super::unit_repair_terms(&off, Some(default), false, vehicle, true);
    assert!(!stock_off.suppressed);
    assert_eq!(stock_off.heal, 10);

    // Negative Units.RepairRate disables repairs and must mark `disabled` so
    // techno_repair_tick replies Negatory instead of Roger (preventing pad lock).
    let neg_rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=yes\n\
         [BuildingTypes]\n0=GANEG\n\
         [GANEG]\nUnitReload=yes\nUnits.RepairRate=-1.0\n\
         [VehicleTypes]\n0=HARV\n[HARV]\nStrength=1000\nCost=1000\n",
    ))
    .expect("negative repair rate rules");
    let neg_id = interner.intern("GANEG");
    let neg_building = interner.object_type(neg_id, &neg_rules).expect("GANEG");
    let neg_terms = super::unit_repair_terms(&neg_rules, Some(neg_building), false, vehicle, false);
    assert!(neg_terms.disabled);
    assert!(neg_terms.suppressed);
}

/// A share of 40 credits at 15% costs 6 a step, and 5 in the clients' games.
#[test]
fn a_recorded_match_pays_the_clients_price_for_each_repair_step() {
    use crate::rules::cncnet_client::CncnetClient;
    use crate::rules::recording_rules::RecordingRules;
    let mut rules =
        crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            "[General]\nPhobos=yes\nRepairStep=8\nRepairPercent=15%\n\
             [BuildingTypes]\n0=DEPOT\n[DEPOT]\nStrength=80\nCost=200\n\
             [VehicleTypes]\n0=DRON\n[DRON]\nStrength=100\nCost=500\n",
        ))
        .unwrap();
    let costs = |rules: &crate::rules::ruleset::RuleSet| {
        let depot = rules.object("DEPOT").unwrap();
        let unit = rules.object("DRON").unwrap();
        (
            super::unit_repair_terms(rules, Some(depot), false, unit, false).cost,
            crate::sim::production::repair_step_cost(rules, depot),
        )
    };
    assert_eq!(costs(&rules), (6, 3));
    for client in CncnetClient::ALL {
        rules.set_recording_for_test(Some(RecordingRules::new(client)));
        assert_eq!(costs(&rules), (5, 2), "{client:?}");
    }
}
