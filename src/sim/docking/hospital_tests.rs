//! Hospital44B939..44B9CD plays HealCrateSound before removing its cargo head.
use std::cell::Cell;

use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::combat::{EntityDamageEvent, ReceiverCallFlags};
use crate::sim::passenger::{BoardingArm, board_passenger};
use crate::sim::radio::{self, RadioMessage, RadioPayload, RadioResponse};
use crate::sim::world::house_is_human_player;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::{ClientWorld, FrameEffects, SimSoundEvent, Simulation, SoundBoundary};

#[derive(Default)]
struct Heard {
    hospital: u64,
    patient: u64,
    delivered: Cell<usize>,
    heals: Cell<usize>,
}

impl SoundBoundary for Heard {
    fn consume(&mut self, sim: ClientWorld<'_>, rules: &RuleSet, events: &[SimSoundEvent]) {
        for event in &events[self.delivered.get()..] {
            if let SimSoundEvent::UnitRepaired { owner_admitted, .. } = event {
                assert!(*owner_admitted, "hospital already passed House50B6F0");
            }
            if let SimSoundEvent::VocAt {
                sound_id,
                rx,
                ry,
                sub_x,
                sub_y,
                world_z_leptons,
                ..
            } = event
                && sound_id.name_in(rules).eq_ignore_ascii_case("HealCrate")
            {
                let hospital = sim.entities().get(self.hospital).unwrap();
                assert_eq!(
                    sim.entities()
                        .passenger_role(self.hospital)
                        .cargo()
                        .unwrap()
                        .passengers(),
                    [self.patient],
                    "native7509E0 precedes hospital Cargo.RemoveFirst473430"
                );
                assert!(sim.entities().in_limbo(self.patient));
                assert_eq!(
                    sound_id.name_in(rules),
                    "HealCrate",
                    "fixed SOUNDMD identity"
                );
                assert_eq!((*rx, *ry), (hospital.position.rx(), hospital.position.ry()));
                assert_eq!(
                    (*sub_x, *sub_y),
                    (hospital.position.sub_x(), hospital.position.sub_y())
                );
                assert_eq!(*world_z_leptons, 0);
                self.heals.set(self.heals.get() + 1);
            }
        }
        self.delivered.set(events.len());
    }

    fn delivered(&self) -> usize {
        self.delivered.get()
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_hospital_heal_sound_is_delivered_before_the_patient_leaves_cargo() {
    // Retail Tech Hospitals only grant passive self-heal. Author the active
    // Hospital arm and InitialAmmo through the actual scenario/type readers.
    let patch = IniFile::from_str(
        "[General]\nIRepairRate=0\nIRepairStep=1\n\
         [CATHOSP]\nHospital=yes\nAmmo=2\nInitialAmmo=2\n",
    );
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(&patch)
    else {
        return;
    };
    let rules = retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x44b939);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner.intern("Americans");
    sim.session.set_current_house_for_test(Some(owner));
    let hospital = sim
        .spawn_object("CATHOSP", "Americans", 8, 8, 0, &rules)
        .unwrap();
    let patient = sim
        .spawn_object("E1", "Americans", 14, 10, 0, &rules)
        .unwrap();
    sim.spawn_object("NAPOWR", "Russians", 25, 25, 0, &rules)
        .unwrap();
    for _ in 0..3 {
        sim.advance_tick(&[], Some(&rules), None, None, 67);
    }
    let strength = rules.object("E1").unwrap().strength;
    let ap = sim.interner.intern("AP");
    sim.commit_direct_damage_receiver(
        &rules,
        None,
        EntityDamageEvent::direct_receiver(
            patient,
            2,
            0,
            0,
            None,
            ap,
            ReceiverCallFlags {
                ignore_defenses: true,
                arg6: false,
            },
        ),
        &mut FrameEffects::empty(),
    );
    assert_eq!(
        sim.entities().health(patient).unwrap().current(),
        strength - 2
    );
    // House50B6F0 admits a campaign PlayerControl house even when it is
    // not the local PlayerPtr. The same hospital prefix must still be sent.
    let listener = sim.interner.intern("Russians");
    sim.session.set_current_house_for_test(Some(listener));
    let house = sim.houses.get_mut(&owner).unwrap();
    house.set_is_human_for_test(false);
    house.set_player_control_for_test(true);
    assert!(house_is_human_player(&sim.session, &sim.houses, owner));
    let building = sim.entities().get(hospital).unwrap();
    assert_eq!(building.ammo().unwrap().current(), 2);
    // The real admission/contact/arrival owners prepare the hospital patient;
    // movement to the building is outside this sound-order regression.
    for message in [
        RadioMessage::CanEnter,
        RadioMessage::Hello,
        RadioMessage::DockNow,
    ] {
        assert_eq!(
            radio::transmit(
                &mut sim,
                patient,
                hospital,
                message,
                RadioPayload::default(),
                &rules,
                &mut FrameEffects::empty()
            ),
            RadioResponse::Roger
        );
    }
    assert!(board_passenger(
        &mut sim,
        &rules,
        patient,
        hospital,
        BoardingArm::InfantryBuilding,
        None,
        &mut FrameEffects::empty()
    ));
    let now = sim.session.binary_frame();
    assert!(sim.substrate.mission_commence_exact(hospital, now).unwrap());
    let _ = sim.take_sound_events_for_test();
    let mut heard = Heard {
        hospital,
        patient,
        ..Default::default()
    };
    let repair = |sim: &mut Simulation, heard: &mut Heard| {
        let _ = super::building_dock::mission_repair(
            sim,
            &rules,
            hospital,
            None,
            &mut FrameEffects::for_sound(heard),
        );
    };
    repair(&mut sim, &mut heard);
    // First tick repairs one point without completing; the next completes.
    for (health, cues, cargo) in [(strength - 1, 0, 1), (strength, 1, 0)] {
        repair(&mut sim, &mut heard);
        FrameEffects::for_sound(&mut heard).flush_sound(|| sim.client_world(), &rules);
        assert_eq!(sim.entities().health(patient).unwrap().current(), health);
        assert_eq!(heard.heals.get(), cues);
        assert_eq!(
            sim.entities().passenger_role(hospital).passenger_count(),
            cargo
        );
    }
}

/// `Units.RepairRate` replaces the Hospital's stock `IRepairRate` threshold:
/// a 0.1-minute rate releases the patient near 90 frames instead of the
/// authored `IRepairRate=0` doing so immediately.
#[test]
fn hospital_units_repair_rate_controls_the_release_threshold() {
    let ini = "[General]\nIRepairRate=0\nIRepairStep=1\n\
               [InfantryTypes]\n0=E1\n[BuildingTypes]\n0=HOSP\n\
               [E1]\nStrength=100\nSpeed=4\n\
               [HOSP]\nStrength=800\nHospital=yes\nAmmo=2\nInitialAmmo=2\n\
               Units.RepairRate=0.1\n[General]\nPhobos=yes\n";
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(ini)).unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x44b939);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let hospital = sim
        .spawn_object("HOSP", "Americans", 20, 10, 0, &rules)
        .unwrap();
    let patient = sim
        .spawn_object("E1", "Americans", 12, 10, 0, &rules)
        .unwrap();
    let strength = rules.object("E1").unwrap().strength;
    sim.substrate
        .entities
        .health_mut(patient)
        .unwrap()
        .set(strength - 1);
    assert_eq!(
        sim.entities().health(patient).unwrap().current(),
        strength - 1
    );

    for message in [
        RadioMessage::CanEnter,
        RadioMessage::Hello,
        RadioMessage::DockNow,
    ] {
        assert_eq!(
            radio::transmit(
                &mut sim,
                patient,
                hospital,
                message,
                RadioPayload::default(),
                &rules,
                &mut FrameEffects::empty()
            ),
            RadioResponse::Roger
        );
    }
    assert!(board_passenger(
        &mut sim,
        &rules,
        patient,
        hospital,
        BoardingArm::InfantryBuilding,
        None,
        &mut FrameEffects::empty()
    ));
    assert!(sim.substrate.mission_commence_exact(hospital, 0).unwrap());
    let mut released = None;
    for frame in 1..=120 {
        sim.session.set_binary_frame_for_test(frame);
        let _ = super::hospital::mission_repair(
            &mut sim,
            &rules,
            hospital,
            None,
            &mut FrameEffects::empty(),
        );
        if sim
            .substrate
            .entities
            .passenger_role(hospital)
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

/// normal infantryman an Enter action. In RA2 Mode an Ammo=0 hospital
/// answers CAN_LOAD with ROGER; on YR the finite Ammo gate refuses.
#[test]
fn ra2_ammo_zero_hospital_accepts_wounded_infantry() {
    let mut rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[InfantryTypes]\n0=E1\n[BuildingTypes]\n0=HOSP\n\
         [E1]\nStrength=100\n\
         [HOSP]\nStrength=800\nHospital=yes\nAmmo=0\n",
    ))
    .unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 60);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let hospital = sim
        .spawn_object("HOSP", "Americans", 20, 10, 0, &rules)
        .unwrap();
    let gi = sim
        .spawn_object("E1", "Americans", 12, 10, 0, &rules)
        .unwrap();

    rules.set_ra2_for_test(true);
    assert_eq!(
        radio::receive::can_load_query(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.house_alliances,
            &sim.ares_tunnels,
            hospital,
            gi,
            &rules
        ),
        RadioResponse::Roger,
        "RA2 Ammo=0 hospital accepts the infantry"
    );
    rules.set_ra2_for_test(false);
    assert_ne!(
        radio::receive::can_load_query(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.house_alliances,
            &sim.ares_tunnels,
            hospital,
            gi,
            &rules
        ),
        RadioResponse::Roger,
        "YR Ammo=0 hospital refuses"
    );
}

#[test]
fn yr_hospital_entry_cursor_enforces_damage_ctrl_and_deployer_rules() {
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[InfantryTypes]\n0=E1\n[BuildingTypes]\n0=HOSP\n\
         [E1]\nStrength=100\nDeployer=yes\n\
         [HOSP]\nStrength=800\nHospital=yes\nAmmo=4\nPassengers=0\n",
    ))
    .unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 60);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let hospital = sim
        .spawn_object("HOSP", "Americans", 20, 10, 0, &rules)
        .unwrap();
    let gi = sim
        .spawn_object("E1", "Americans", 12, 10, 0, &rules)
        .unwrap();

    // Full-health infantry gets NoEnter on a YR Hospital=yes structure, even when deployed under Alt.
    assert_eq!(
        sim.entry_click_action_with(
            &sim.control_projection(),
            gi,
            hospital,
            crate::sim::world::EntryBaseAction::Select,
            &rules
        ),
        Some(crate::sim::world::EntryClickAction::NoEnter),
        "full-health infantry receives NoEnter over a YR Hospital=yes building"
    );
    sim.substrate
        .entities
        .get_mut(gi)
        .unwrap()
        .mission_leaf = crate::sim::mission::leaf::MissionLeafState::infantry_raw_for_test(0, 28);
    assert_eq!(
        sim.entry_click_action_with_modifiers(
            &sim.control_projection(),
            gi,
            hospital,
            crate::sim::world::EntryBaseAction::Other,
            false,
            true,
            &rules
        ),
        Some(crate::sim::world::EntryClickAction::NoEnter),
        "deployed full-health infantry still receives NoEnter over Hospital under Alt"
    );
    sim.substrate
        .entities
        .get_mut(gi)
        .unwrap()
        .mission_leaf = crate::sim::mission::leaf::MissionLeafState::infantry_raw_for_test(0, 0);

    // Wounded infantry gets Enter under Select, but None when Ctrl force-fire is held.
    sim.substrate
        .entities
        .health_mut_for_test(gi)
        .unwrap()
        .set_for_test(50);
    assert_eq!(
        sim.entry_click_action_with(
            &sim.control_projection(),
            gi,
            hospital,
            crate::sim::world::EntryBaseAction::Select,
            &rules
        ),
        Some(crate::sim::world::EntryClickAction::Enter),
        "wounded infantry enters a YR Hospital=yes building with remaining ammo"
    );
    assert_eq!(
        sim.entry_click_action_with_modifiers(
            &sim.control_projection(),
            gi,
            hospital,
            crate::sim::world::EntryBaseAction::Select,
            true,
            false,
            &rules
        ),
        None,
        "holding Ctrl suppresses Hospital entry even for unarmed Select base action"
    );
    assert_eq!(
        sim.entry_click_action_with(
            &sim.control_projection(),
            gi,
            hospital,
            crate::sim::world::EntryBaseAction::Attack,
            &rules
        ),
        None,
        "holding Ctrl suppresses Hospital entry so force-fire stands"
    );

    // Deployed Deployer infantry keeps base action while wounded (falling through to NoMove under Alt).
    sim.substrate
        .entities
        .get_mut(gi)
        .unwrap()
        .mission_leaf = crate::sim::mission::leaf::MissionLeafState::infantry_raw_for_test(0, 28);
    assert_eq!(
        sim.entry_click_action_with_modifiers(
            &sim.control_projection(),
            gi,
            hospital,
            crate::sim::world::EntryBaseAction::Other,
            false,
            true,
            &rules
        ),
        None,
        "deployed wounded Deployer infantry keeps base action over Hospital"
    );
}
