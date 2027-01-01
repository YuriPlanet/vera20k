//! The airfield loop through the live frame: a spent AirportBound aircraft
//! on Mission_Guard (`0x0041A5C0`, a human house's) or Mission_AreaGuard
//! (`0x0041A940`, a computer house's) hunts its dock and commences
//! Mission_Enter (`0x00419C80`), which lands it on the pad its radio contact
//! names; the airfield's Mission_Repair (`0x0044C836`) reloads it and
//! releases it to Guard on the pad, still in radio contact. A Target sends
//! it off its pad again (Mission_Guard's Target arm, `0x0041A822`), unless
//! the airfield's Guard comes first and its Repair puts it to sleep there.
//! The airfield clears `HasStupidGuardMode=` as retail GAAIRC does, so its
//! Guard runs the UnitReload re-queue (`0x00449970..0x004499B5`).

use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::air_movement;
use crate::sim::world::Simulation;

const RULES: &str = "[General]\nFlightLevel=1500\nReloadRate=.3\n\
[InfantryTypes]\n0=E1\n[VehicleTypes]\n0=VICTIM\n[AircraftTypes]\n0=ORCA\n\
[BuildingTypes]\n0=GAAIRC\n\
[ORCA]\nStrength=150\nSpeed=14\nAmmo=1\nLandable=yes\nAirportBound=yes\nFighter=yes\n\
Primary=TestGun\nDock=GAAIRC\nLocomotor={4A582746-9839-11D1-B709-00A024DDAFD1}\n\
[GAAIRC]\nStrength=1000\nFoundation=2x2\nHelipad=yes\nUnitReload=yes\nNumberOfDocks=4\n\
HasStupidGuardMode=no\n\
[TestGun]\nDamage=10\nRange=6\nROF=60\nProjectile=TestShot\nWarhead=TestWH\n\
[TestShot]\nROT=0\n[TestWH]\nVerses=100%\n\
[VICTIM]\nStrength=1000\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
[E1]\nStrength=100\n";

fn mission(sim: &Simulation, id: u64) -> Option<MissionType> {
    sim.test_parts().substrate.entities.mission(id)?.current().known()
}

/// Frames until `id`'s next mission dispatch; 0 or less is the next frame's.
fn frames_to_dispatch(sim: &Simulation, id: u64) -> i32 {
    let timer = sim
        .test_parts()
        .substrate
        .entities
        .mission(id)
        .unwrap()
        .dispatch_timer();
    timer
        .start_frame()
        .wrapping_add(timer.delay())
        .wrapping_sub(sim.test_parts().session.binary_frame() as i32)
}

/// Runs frames until the next one dispatches `first` and `second`'s next
/// dispatch is `lead` or more frames after it.
fn advance_until_dispatch_leads(
    sim: &mut Simulation,
    rules: &RuleSet,
    first: u64,
    second: u64,
    lead: i32,
) {
    for _ in 0..1000 {
        if frames_to_dispatch(sim, first) <= 0 && frames_to_dispatch(sim, second) >= lead {
            return;
        }
        let _ = sim.advance_tick(&[], Some(rules), None, None, 33);
    }
    panic!("{first} never dispatches {lead} frames before {second}");
}

fn set_target(sim: &mut Simulation, id: u64, target: u64) {
    sim.test_parts_mut()
        .substrate
        .entities
        .attack_target_mut_for_test(id)
        .unwrap()
        .set_for_test(Some(crate::sim::combat::TargetKind::Entity(target)));
}

/// What a frame shows of the loop.
#[derive(Debug, Default)]
struct Milestones {
    entered: bool,
    linked: bool,
    landed_linked: bool,
    reloaded: bool,
    guarding_frames: u32,
}

fn run_cycle(sim: &mut Simulation, rules: &RuleSet, orca: u64, airfield: u64) -> Milestones {
    let mut seen = Milestones::default();
    for _ in 0..4000 {
        let _ = sim.advance_tick(&[], Some(rules), None, None, 33);
        let entity = sim.test_parts().substrate.entities.get(orca).expect("aircraft survives");
        let linked = entity.seldom.radio_contacts.contains(airfield)
            && sim
                .test_parts().substrate
                .entities
                .get(airfield)
                .is_some_and(|af| af.seldom.radio_contacts.contains(orca));
        let height = air_movement::current_fly_height(
            entity,
            sim.test_parts().substrate.entities.on_bridge(orca),
            sim.test_parts().map.resolved_terrain.as_ref(),
        );
        seen.entered |= mission(sim, orca) == Some(MissionType::Enter);
        seen.linked |= linked;
        seen.landed_linked |= linked && height == 0;
        let full = entity
            .ammo()
            .is_some_and(|ammo| ammo.current() == ammo.max());
        seen.reloaded |= seen.landed_linked && full;
        if seen.reloaded
            && mission(sim, orca) == Some(MissionType::Guard)
            && height == 0
            && linked
            && !air_movement::fly_moving(entity)
        {
            seen.guarding_frames += 1;
            if seen.guarding_frames == 300 {
                break;
            }
        }
    }
    seen
}

/// An Orca of a human or a computer house, landed and out of Ammo.
fn spent_orca(rules: &RuleSet, human: bool) -> (Simulation, u64, u64) {
    let mut sim = Simulation::new();
    let owner = sim.test_parts_mut().interner.intern("Americans");
    sim.test_parts_mut().houses
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, human, 0, 10,
        ));
    let airfield = sim
        .spawn_object_at_height("GAAIRC", "Americans", 10, 10, 0, 0, rules)
        .expect("airfield");
    let orca = sim
        .spawn_object_at_height("ORCA", "Americans", 24, 12, 0, 0, rules)
        .expect("aircraft");
    // Unlimbo's idle mode commenced its pick on the ground: Area Guard for
    // a computer house's armed aircraft, else Guard (`0x00417787`).
    let pick = if human {
        MissionType::Guard
    } else {
        MissionType::AreaGuard
    };
    assert_eq!(mission(&sim, orca), Some(pick));
    let entity = sim.test_parts_mut().substrate.entities.get_mut(orca).unwrap();
    entity.ammo_mut().unwrap().set_current_for_test(0);
    (sim, orca, airfield)
}

#[test]
#[ignore = "slow; run when changing what it covers"]
fn a_spent_aircraft_enters_its_dock_reloads_and_guards_on_the_pad() {
    let rules = RuleSet::from_ini(&IniFile::from_str(RULES)).expect("rules");
    for human in [true, false] {
        let (mut sim, orca, airfield) = spent_orca(&rules, human);
        let seen = run_cycle(&mut sim, &rules, orca, airfield);
        assert!(seen.entered, "it Enters its dock (human {human}): {seen:?}");
        assert!(seen.landed_linked, "it lands in radio contact: {seen:?}");
        assert!(seen.reloaded, "the airfield reloads it: {seen:?}");
        assert_eq!(
            seen.guarding_frames, 300,
            "reloaded, it guards on its pad in contact (human {human}): {seen:?}"
        );
    }
}

/// A Target reaches the guarding aircraft just before its own Guard visit,
/// while the airfield's next Guard visit is four or more frames away. The
/// visit queues Attack (`0x0041A822`); Mission_Attack's state 1
/// (`0x00418031`) assigns it a destination, and Assign_Destination's pad
/// tail sends the airfield OVER_OUT (`0x0041AD86..0x0041ADA6`). Several
/// hundred frames on it still attacks, airborne, and the airfield's later
/// Guard and Repair visits no longer reach it.
#[test]
fn a_guarding_aircraft_with_a_target_leaves_its_pad_to_attack() {
    let rules = RuleSet::from_ini(&IniFile::from_str(RULES)).expect("rules");
    let (mut sim, orca, airfield) = spent_orca(&rules, true);
    let victim = sim
        .spawn_object("VICTIM", "Russians", 40, 30, 0, &rules)
        .expect("target");
    let seen = run_cycle(&mut sim, &rules, orca, airfield);
    assert_eq!(seen.guarding_frames, 300, "the aircraft reloads and guards");

    advance_until_dispatch_leads(&mut sim, &rules, orca, airfield, 4);
    set_target(&mut sim, orca, victim);
    let mut relaunched = false;
    for _ in 0..600 {
        let _ = sim.advance_tick(&[], Some(&rules), None, None, 33);
        let (entity, hot) = sim
            .test_parts()
            .substrate
            .entities
            .get_with_hot(orca)
            .expect("aircraft survives");
        if hot.mission().current() == MissionId::from_known(MissionType::Attack)
            && air_movement::fly_moving(entity)
        {
            relaunched = true;
            break;
        }
    }
    assert!(relaunched, "a guarding aircraft holding a Target attacks");
    for _ in 0..300 {
        let _ = sim.advance_tick(&[], Some(&rules), None, None, 33);
        assert_eq!(
            mission(&sim, orca),
            Some(MissionType::Attack),
            "it keeps attacking"
        );
        assert!(
            !sim.test_parts().substrate
                .entities
                .get(airfield)
                .unwrap()
                .seldom
                .radio_contacts
                .contains(orca),
            "off its pad it is no contact of the airfield"
        );
    }
    let entity = sim.test_parts().substrate.entities.get(orca).unwrap();
    assert!(
        air_movement::current_fly_height(
            entity,
            sim.test_parts().substrate.entities.on_bridge(orca),
            sim.test_parts().map.resolved_terrain.as_ref()
        ) > 0
    );
}

/// The other order: the airfield's Guard visit comes first and the
/// aircraft's two or more frames later. The UnitReload re-queue
/// (`0x00449970..0x004499B5`) asks the aircraft QUERY_RELOADED, which its
/// Target refuses (`0x00419153`); stopped on its pad it answers NEED_TO_MOVE
/// with ROGER (`0x00419274`), and the airfield queues Repair, which its
/// after-AI ready check commences that frame. The next frame Repair finds the
/// aircraft, not on Enter, answering NEED_TO_MOVE with ROGER and queues Sleep
/// on it (`0x0044C8C9`), and with no Guard visit of its own that frame to
/// queue Attack over it, its Fly Process commences it
/// (`0x004CCB84..0x004CCBAD`). Asleep with its Target and at least half its
/// Ammo it answers each later RELOAD with ROGER (`0x00419109`), so the
/// airfield never releases it and it sleeps on its pad, still holding the
/// Target. Native behavior established by instruction reading of each step.
#[test]
#[ignore = "slow; CI runs it"]
fn an_airfield_guard_first_puts_a_guarding_aircraft_with_a_target_to_sleep() {
    let rules = RuleSet::from_ini(&IniFile::from_str(RULES)).expect("rules");
    let (mut sim, orca, airfield) = spent_orca(&rules, true);
    let victim = sim
        .spawn_object("VICTIM", "Russians", 40, 30, 0, &rules)
        .expect("target");
    let seen = run_cycle(&mut sim, &rules, orca, airfield);
    assert_eq!(seen.guarding_frames, 300, "the aircraft reloads and guards");

    advance_until_dispatch_leads(&mut sim, &rules, airfield, orca, 2);
    assert_eq!(mission(&sim, airfield), Some(MissionType::Guard));
    set_target(&mut sim, orca, victim);
    let _ = sim.advance_tick(&[], Some(&rules), None, None, 33);
    assert_eq!(mission(&sim, airfield), Some(MissionType::Repair));
    let _ = sim.advance_tick(&[], Some(&rules), None, None, 33);
    // Past two more Repair visits, `ReloadRate=` 270 frames apart.
    for _ in 0..600 {
        let entity = sim.test_parts().substrate.entities.get(orca).expect("aircraft survives");
        assert_eq!(mission(&sim, orca), Some(MissionType::Sleep));
        assert!(
            sim.test_parts()
                .substrate
                .entities
                .attack_target_of(orca)
                .is_some(),
            "it holds its Target"
        );
        assert_eq!(
            air_movement::current_fly_height(
                entity,
                sim.test_parts().substrate.entities.on_bridge(orca),
                sim.test_parts().map.resolved_terrain.as_ref()
            ),
            0
        );
        assert!(
            sim.test_parts().substrate
                .entities
                .get(airfield)
                .unwrap()
                .seldom
                .radio_contacts
                .contains(orca)
        );
        assert_eq!(mission(&sim, airfield), Some(MissionType::Repair));
        let _ = sim.advance_tick(&[], Some(&rules), None, None, 33);
    }
}

/// [`RULES`] with the Phobos switch set either way.
fn phobos_rules(phobos: bool) -> RuleSet {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        &RULES.replace("[General]\n", &format!("[General]\nPhobos={phobos}\n")),
    ))
    .expect("rules");
    assert_eq!(rules.phobos(), phobos);
    rules
}

/// Gives the airfield's house money: a repair step costs at least one credit.
fn fund(sim: &mut Simulation) {
    let parts = sim.test_parts_mut();
    let owner = parts.interner.intern("Americans");
    let house = parts.houses.get_mut(&owner).unwrap();
    house.economy_mut_for_test().set_credits_for_test(100_000);
}

fn set_health(sim: &mut Simulation, id: u64, health: i32) {
    sim.test_parts_mut()
        .substrate
        .entities
        .health_mut_for_test(id)
        .unwrap()
        .set_for_test(health);
}

/// An airfield repairs a parked aircraft that lost Health on its pad with
/// full Ammo (`0x44985B`). Without Phobos its Guard asks only the first
/// contact, and only about Ammo and Target (`0x00449970..0x004499B5`).
#[test]
fn an_airfield_repairs_a_damaged_aircraft_on_its_pad_with_phobos() {
    for phobos in [false, true] {
        let rules = phobos_rules(phobos);
        let (mut sim, orca, airfield) = spent_orca(&rules, true);
        fund(&mut sim);
        let seen = run_cycle(&mut sim, &rules, orca, airfield);
        assert!(seen.reloaded, "Phobos={phobos}: {seen:?}");
        set_health(&mut sim, orca, 100);
        let repaired = (0..3000).any(|_| {
            let _ = sim.advance_tick(&[], Some(&rules), None, None, 33);
            let health = sim.test_parts().substrate.entities.health(orca).unwrap();
            health.current() == 150
        });
        assert_eq!(repaired, phobos, "Phobos={phobos}");
    }
}

fn height(sim: &Simulation, id: u64) -> i32 {
    air_movement::current_fly_height(
        sim.test_parts().substrate.entities.get(id).unwrap(),
        false,
        sim.test_parts().map.resolved_terrain.as_ref(),
    )
}

/// Two reloaded Orcas on their pads, a far enemy, and the airfield: its first
/// contact, its second, the enemy, the airfield.
fn two_parked_orcas(rules: &RuleSet, human: bool) -> (Simulation, [u64; 2], u64, u64) {
    let (mut sim, orca, airfield) = spent_orca(rules, human);
    fund(&mut sim);
    let mate = sim
        .spawn_object_at_height("ORCA", "Americans", 24, 16, 0, 0, rules)
        .expect("second aircraft");
    let entity = sim.test_parts_mut().substrate.entities.get_mut(mate);
    entity.unwrap().ammo_mut().unwrap().set_current_for_test(0);
    for id in [orca, mate] {
        assert!(run_cycle(&mut sim, rules, id, airfield).reloaded);
    }
    let field = sim.test_parts().substrate.entities.get(airfield).unwrap();
    let contacts = &field.seldom.radio_contacts;
    let parked = [contacts.slot(0).unwrap(), contacts.slot(1).unwrap()];
    assert!(parked.contains(&orca) && parked.contains(&mate));
    let victim = sim
        .spawn_object("VICTIM", "Russians", 40, 30, 0, rules)
        .expect("target");
    (sim, parked, victim, airfield)
}

/// An aircraft ordered to attack leaves its pad while the airfield repairs
/// another one, on whichever frame of the airfield's visits the order comes.
#[test]
fn an_attack_order_reaches_a_parked_aircraft_with_phobos() {
    use crate::sim::command::Command;
    for (phobos, ares, human) in [
        (false, false, true),
        (true, false, true),
        (true, false, false),
        (true, true, true),
        (true, true, false),
    ] {
        let mut rules = phobos_rules(phobos);
        rules.set_ares_form_for_test(ares);
        for (flyer, lead) in (0..2).flat_map(|flyer| (0..5).map(move |lead| (flyer, lead))) {
            let (mut sim, parked, victim, airfield) = two_parked_orcas(&rules, human);
            set_health(&mut sim, parked[1 - flyer], 1);
            let due = |sim: &Simulation| {
                (!phobos || mission(sim, airfield) == Some(MissionType::Repair))
                    && frames_to_dispatch(sim, airfield) <= lead
            };
            let waited = (0..1000).any(|_| {
                let _ = sim.advance_tick(&[], Some(&rules), None, None, 33);
                due(&sim)
            });
            let case = format!(
                "Phobos={phobos} Ares={ares} human={human} contact {flyer}, {lead} frames ahead"
            );
            assert!(waited, "{case}: the airfield never visits");
            let order = Command::Attack {
                attacker_id: parked[flyer],
                target_id: victim,
            };
            assert!(sim.apply_command("Americans", &order, Some(&rules)));
            let left = (0..60).any(|_| {
                let _ = sim.advance_tick(&[], Some(&rules), None, None, 33);
                height(&sim, parked[flyer]) > 0
            });
            assert!(left, "{case}: {:?}", mission(&sim, parked[flyer]));
        }
    }
}

/// Undamaged, reloaded aircraft stay on their pads and in contact through the
/// airfield's repeated Repair visits. `ExtendedAircraftMissions.UnlandDamage=`
/// changes nothing: it replaces only the crash of an aircraft without a dock.
#[test]
fn parked_aircraft_stay_on_their_pads_with_phobos() {
    for extended in ["", "ExtendedAircraftMissions.UnlandDamage=1\n"] {
        for (phobos, ares) in [(false, false), (true, false), (true, true)] {
            for human in [true, false] {
                let rules = |extended: &str| {
                    let text = RULES.replace(
                        "[General]\n",
                        &format!("[General]\nPhobos={phobos}\n{extended}"),
                    );
                    let mut rules = RuleSet::from_ini(&IniFile::from_str(&text)).expect("rules");
                    rules.set_phobos_for_test(phobos);
                    rules.set_ares_form_for_test(ares);
                    rules
                };
                // Parked under the plain rules, so only the Repair visits
                // that follow can meet `extended`.
                let (mut sim, parked, _, airfield) = two_parked_orcas(&rules(""), human);
                let rules = rules(extended);
                for frame in 0..1500 {
                    let _ = sim.advance_tick(&[], Some(&rules), None, None, 33);
                    for id in parked {
                        let entity = sim.test_parts().substrate.entities.get(id).unwrap();
                        assert!(
                            height(&sim, id) == 0
                                && !air_movement::fly_moving(entity)
                                && entity.seldom.radio_contacts.contains(airfield),
                            "Phobos={phobos} Ares={ares} human={human} {extended:?} frame {frame}: \
                             {:?}",
                            mission(&sim, id)
                        );
                    }
                }
            }
        }
    }
}

/// `ExtendedAircraftMissions.UnlandDamage=` 0 or more: an airborne aircraft
/// whose airfield is gone circles instead of crashing (`0x4179F7`, `0x417B82`).
/// With Phobos off the key has no effect.
#[test]
fn an_aircraft_without_a_dock_circles_only_with_unland_damage() {
    for (phobos, extended, crashes) in [
        (true, "", true),
        (true, "ExtendedAircraftMissions.UnlandDamage=0\n", false),
        (false, "ExtendedAircraftMissions.UnlandDamage=0\n", true),
    ] {
        let text = RULES.replace("[General]\n", &format!("[General]\n{extended}"));
        let mut rules = RuleSet::from_ini(&IniFile::from_str(&text)).expect("rules");
        rules.set_phobos_for_test(phobos);
        let mut sim = Simulation::new();
        let owner = sim.test_parts_mut().interner.intern("Americans");
        sim.test_parts_mut()
            .houses
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, true, 0, 10,
            ));
        let orca = sim
            .spawn_object_at_height("ORCA", "Americans", 24, 12, 0, 0, &rules)
            .expect("aircraft");
        let entity = sim.test_parts_mut().substrate.entities.get_mut(orca);
        let entity = entity.unwrap();
        entity.ammo_mut().unwrap().set_current_for_test(0);
        entity.position.set_exact_z_leptons_for_test(Some(1500));
        let gone = (0..600).any(|_| {
            let _ = sim.advance_tick(&[], Some(&rules), None, None, 33);
            sim.test_parts()
                .substrate
                .entities
                .get(orca)
                .is_none_or(|_| {
                    sim.test_parts()
                        .substrate
                        .entities
                        .health(orca)
                        .unwrap()
                        .current()
                        <= 0
                })
        });
        assert_eq!(gone, crashes, "Phobos={phobos} {extended:?}");
        if !crashes {
            assert!(height(&sim, orca) > 0);
            assert_eq!(mission(&sim, orca), Some(MissionType::AreaGuard));
        }
    }
}

/// An aircraft that holds a Target without an order, outside a team: when the
/// airfield's visit comes before its own Guard visit, it stays asleep on its
/// pad. The original does so to its first contact only
/// ([`an_airfield_guard_first_puts_a_guarding_aircraft_with_a_target_to_sleep`]).
#[test]
fn an_unordered_target_can_leave_any_parked_aircraft_asleep_with_phobos() {
    for (phobos, contact, sleeps) in [(false, 0, true), (false, 1, false), (true, 1, true)] {
        let rules = phobos_rules(phobos);
        let (mut sim, parked, victim, airfield) = two_parked_orcas(&rules, true);
        let id = parked[contact];
        for _ in 0..3000 {
            if mission(&sim, airfield) == Some(MissionType::Guard)
                && frames_to_dispatch(&sim, airfield) <= 0
                && frames_to_dispatch(&sim, id) >= 3
            {
                break;
            }
            let _ = sim.advance_tick(&[], Some(&rules), None, None, 33);
        }
        set_target(&mut sim, id, victim);
        let left = (0..900).any(|_| {
            let _ = sim.advance_tick(&[], Some(&rules), None, None, 33);
            height(&sim, id) > 0
        });
        assert_eq!(!left, sleeps, "Phobos={phobos} contact {contact}");
        if sleeps {
            assert_eq!(mission(&sim, id), Some(MissionType::Sleep));
            let order = crate::sim::command::Command::Attack {
                attacker_id: id,
                target_id: victim,
            };
            assert!(sim.apply_command("Americans", &order, Some(&rules)));
            let left = (0..60).any(|_| {
                let _ = sim.advance_tick(&[], Some(&rules), None, None, 33);
                height(&sim, id) > 0
            });
            assert!(left, "Phobos={phobos} contact {contact}: an order wakes it");
        }
    }
}

/// Building4422F9 saves all four contacts before Destroy/Stun clears the
/// live radio links. Its NowDead4425B6 continuation must still enter every
/// aircraft's receiver, including the normal death effects and UnInit.
#[test]
fn an_airfield_killing_hit_destroys_all_four_docked_aircraft() {
    use crate::sim::combat::{EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags};
    use crate::sim::world::FrameEffects;

    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "{RULES}\n[CombatDamage]\nC4Warhead=Super\n[Warheads]\n0=Super\n\
         [Super]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    )))
    .unwrap();
    let (mut sim, first, airfield) = spent_orca(&rules, true);
    let mut aircraft = vec![first];
    for x in 25..28 {
        let id = sim
            .spawn_object("ORCA", "Americans", x, 12, 0, &rules)
            .unwrap();
        sim.test_parts_mut().substrate
            .entities
            .get_mut(id)
            .unwrap()
            .ammo_mut()
            .unwrap()
            .set_current_for_test(0);
        aircraft.push(id);
    }
    let docked = |sim: &Simulation, id| {
        let e = sim.test_parts().substrate.entities.get(id).unwrap();
        e.seldom.radio_contacts.contains(airfield)
            && sim
                .test_parts().substrate
                .entities
                .get(airfield)
                .unwrap()
                .seldom
                .radio_contacts
                .contains(id)
            && air_movement::current_fly_height(
                e,
                sim.test_parts().substrate.entities.on_bridge(id),
                sim.test_parts().map.resolved_terrain.as_ref()
            ) == 0
            && mission(sim, id) == Some(MissionType::Guard)
            && e.ammo().unwrap().current() == e.ammo().unwrap().max()
            && !air_movement::fly_moving(e)
    };
    for _ in 0..4000 {
        sim.advance_tick(&[], Some(&rules), None, None, 33);
        if aircraft.iter().all(|&id| docked(&sim, id)) {
            break;
        }
    }
    assert!(
        aircraft.iter().all(|&id| docked(&sim, id)),
        "all four pads are occupied"
    );
    // A plane flying nearby without a radio link is not a hosted contact.
    let airborne = sim
        .spawn_object_at_height("ORCA", "Americans", 18, 18, 0, 0, &rules)
        .unwrap();
    sim.test_parts_mut().substrate
        .entities
        .get_mut(airborne)
        .unwrap()
        .position
        .put_z(800);
    assert!(
        !sim.test_parts().substrate
            .entities
            .get(airfield)
            .unwrap()
            .seldom
            .radio_contacts
            .contains(airborne)
    );
    let c4 = sim.test_parts_mut().interner.intern("Super");
    sim.commit_direct_damage_receiver(
        &rules,
        None,
        EntityDamageEvent::direct_receiver(
            airfield,
            1000,
            0,
            RAD_NO_ATTACKER,
            None,
            c4,
            ReceiverCallFlags {
                ignore_defenses: true,
                arg6: true,
            },
        ),
        &mut FrameEffects::default(),
    );
    for id in aircraft {
        assert!(
            !sim.test_parts().substrate.entities.is_alive(id),
            "docked aircraft {id} must die in the building's killing hit",
        );
    }
    assert!(sim.test_parts().substrate.entities.is_alive(airborne));
}

/// The native Helipad gate does not test aircraft height. An already-linked
/// incoming plane takes its ordinary receiver and Crash, whose deferred death
/// outputs must reach the outer transaction as well.
#[test]
fn a_linked_airborne_aircraft_crashes_in_the_airfields_damage_transaction() {
    use crate::sim::combat::{
        EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags, world_receiver,
    };
    use crate::sim::radio::{self, RadioMessage, RadioPayload, RadioResponse};
    use crate::sim::world::FrameEffects;

    // A custom C4 reference also guards against hard-coding retail Super.
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "{RULES}\n[CombatDamage]\nC4Warhead=DockC4\n[Warheads]\n0=DockC4\n\
         [DockC4]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    )))
    .unwrap();
    let (mut sim, plane, airfield) = spent_orca(&rules, true);
    sim.test_parts_mut().substrate
        .entities
        .get_mut(plane)
        .unwrap()
        .position
        .put_z(800);
    assert_eq!(
        radio::transmit(
            &mut sim,
            plane,
            airfield,
            RadioMessage::Hello,
            RadioPayload::default(),
            &rules,
            &mut FrameEffects::default(),
        ),
        RadioResponse::Roger
    );
    assert!(
        sim.test_parts().substrate
            .entities
            .get(airfield)
            .unwrap()
            .seldom
            .radio_contacts
            .contains(plane)
    );
    let c4 = sim.test_parts_mut().interner.intern("DockC4");
    let effects = world_receiver::commit_entities(
        &mut sim,
        &mut world_receiver::ReceiverRun::default(),
        &[EntityDamageEvent::direct_receiver(
            airfield,
            1000,
            0,
            RAD_NO_ATTACKER,
            None,
            c4,
            ReceiverCallFlags {
                ignore_defenses: true,
                arg6: true,
            },
        )],
        Some(false),
        &rules,
        None,
        &mut Vec::new(),
    );
    let (plane, plane_hot) = sim
        .test_parts()
        .substrate
        .entities
        .get_with_hot(plane)
        .expect("crashing plane remains represented");
    assert_eq!(plane_hot.health().current(), 0);
    assert!(plane.crash.is_crashing());
    assert!(effects.despawned_ids.contains(&plane.stable_id()));
    assert_eq!(
        effects.unit_lost_events.len(),
        1,
        "outer receiver retains the aircraft's announcement"
    );
}

#[test]
fn a_non_helipad_kills_near_contacts_and_releases_distant_contacts() {
    use crate::sim::combat::{EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags};
    use crate::sim::components::DriveCoord;
    use crate::sim::movement::ground_pose;
    use crate::sim::radio::{self, RadioMessage, RadioPayload, RadioResponse};
    use crate::sim::world::FrameEffects;

    let mut ini = IniFile::from_str(RULES);
    ini.merge(&IniFile::from_str(
        "[GAAIRC]\nHelipad=no\n[CombatDamage]\nC4Warhead=Super\n[Warheads]\n0=Super\n\
         [Super]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ));
    let rules = RuleSet::from_ini(&ini).unwrap();
    for (delta, killed) in [
        ([255, 0, 0], true),
        ([256, 0, 0], false),
        ([0, 0, 256], false),
    ] {
        let mut sim = Simulation::new();
        let building = sim
            .spawn_object("GAAIRC", "Americans", 10, 10, 0, &rules)
            .unwrap();
        let unit = sim
            .spawn_object("VICTIM", "Americans", 18, 10, 0, &rules)
            .unwrap();
        let centre = ground_pose::object_get_coords(
            sim.test_parts().substrate.entities.get(building).unwrap(),
            sim.test_parts().substrate.entities.on_bridge(building),
            None,
        );
        sim.test_parts_mut().substrate
            .entities
            .get_mut(unit)
            .unwrap()
            .position
            .put_location(DriveCoord {
                x: centre.x + delta[0],
                y: centre.y + delta[1],
                z: centre.z + delta[2],
            });
        assert_eq!(
            radio::transmit(
                &mut sim,
                unit,
                building,
                RadioMessage::Hello,
                RadioPayload::default(),
                &rules,
                &mut FrameEffects::default(),
            ),
            RadioResponse::Roger
        );
        let c4 = sim.test_parts_mut().interner.intern("Super");
        sim.commit_direct_damage_receiver(
            &rules,
            None,
            EntityDamageEvent::direct_receiver(
                building,
                1000,
                0,
                RAD_NO_ATTACKER,
                None,
                c4,
                ReceiverCallFlags {
                    ignore_defenses: true,
                    arg6: true,
                },
            ),
            &mut FrameEffects::default(),
        );
        assert_eq!(
            !sim.test_parts().substrate.entities.is_alive(unit),
            killed,
            "delta {delta:?}"
        );
    }
}

/// TechnoClass::AI_Update's passive block (`0x006FA65A..0x006FA6EE`) runs
/// for an aircraft too (AircraftClass::AI reaches it through FootClass::AI,
/// `0x00414DA3`). Guarding on its pad, an Orca whose type may acquire
/// passively scans on the targeting timer, with its Scenario draw, but takes
/// nothing: an aircraft has no `+0x3C4` override, so the mask-1 scan's flags
/// word is 0 and the class gate (`0x006F821A`) refuses every candidate.
/// `CanPassiveAquire=no`, which the retail Harrier and Black Eagle carry,
/// refuses the scan at CanAcquireTarget (`0x007091D0`).
#[test]
#[ignore = "slow; run when changing what it covers"]
fn a_guarding_aircraft_scans_passively_unless_its_type_may_not_and_takes_nothing() {
    for passive in [true, false] {
        let text = if passive {
            RULES.to_owned()
        } else {
            RULES.replace("Fighter=yes\n", "Fighter=yes\nCanPassiveAquire=no\n")
        };
        let rules = RuleSet::from_ini(&IniFile::from_str(&text)).expect("rules");
        let (mut sim, orca, airfield) = spent_orca(&rules, true);
        let enemy = sim.test_parts_mut().interner.intern("Russians");
        sim.test_parts_mut().houses
            .register(crate::sim::house_state::HouseState::new(
                enemy, 1, None, true, 0, 10,
            ));
        let seen = run_cycle(&mut sim, &rules, orca, airfield);
        assert_eq!(seen.guarding_frames, 300, "the aircraft reloads and guards");
        sim.spawn_object("VICTIM", "Russians", 13, 12, 0, &rules)
            .expect("enemy in range");
        let mut scans = std::collections::BTreeSet::new();
        for _ in 0..300 {
            let _ = sim.advance_tick(&[], Some(&rules), None, None, 33);
            assert!(
                sim.test_parts().substrate.entities.get(orca).is_some(),
                "aircraft survives"
            );
            assert_eq!(mission(&sim, orca), Some(MissionType::Guard));
            assert!(
                sim.test_parts()
                    .substrate
                    .entities
                    .attack_target_of(orca)
                    .is_none(),
                "the scan takes nothing"
            );
            scans.insert(
                sim.test_parts().substrate
                    .entities
                    .passive_scan(orca)
                    .unwrap()
                    .last_scan_frame(),
            );
        }
        // Each scan re-arms the timer for the Guard delay plus RandomRanged(0, 2).
        assert_eq!(
            scans.len() > 5,
            passive,
            "CanPassiveAquire={passive}: {scans:?}"
        );
    }
}

/// The loop on stock XMP03T4 through the production loader and the player's
/// order path: two Harriers of a human house, beside its Airforce Command
/// (`GAAIRC`, four docks), strike an enemy Rhino, fly home, land on the pads
/// their radio contacts name, reload and guard there, then die when the
/// airfield takes a killing hit.
#[test]
#[ignore = "physical retail map, rules and art (RA2_DIR)"]
fn retail_harriers_strike_return_reload_and_guard_at_their_airfield() {
    use crate::sim::command::{Command, CommandEnvelope};
    let retail = std::path::PathBuf::from(std::env::var_os("RA2_DIR").expect("RA2_DIR"));
    let crate::headless_scenario::RetailHarrierDockScene {
        mut runtime,
        player,
        airfield,
        harriers,
        target: rhino,
    } = crate::headless_scenario::retail_harrier_dock_scene_on_map(&retail, "XMP03T4.MAP")
        .expect("retail scene");
    let tick = runtime.simulation.test_parts().session.tick() + 1;
    let orders: Vec<CommandEnvelope> = harriers
        .iter()
        .map(|&attacker_id| {
            CommandEnvelope::new(
                player,
                tick,
                Command::Attack {
                    attacker_id,
                    target_id: rhino,
                },
            )
        })
        .collect();
    let mut seen = [(); 2].map(|_| Milestones::default());
    let mut fired = [false; 2];
    for frame in 0..9000 {
        let batch = if frame == 0 { &orders[..] } else { &[][..] };
        runtime
            .advance_frame_for_tooling(batch, crate::headless_scenario::SIM_TICK_MS)
            .expect("frame");
        let sim = &runtime.simulation;
        for (n, &harrier) in harriers.iter().enumerate() {
            let entity = sim
                .test_parts().substrate
                .entities
                .get(harrier)
                .expect("Harrier survives");
            let ammo = entity.ammo().expect("Harrier ammo");
            fired[n] |= ammo.current() < ammo.max();
            let linked = entity.seldom.radio_contacts.contains(airfield)
                && sim
                    .test_parts().substrate
                    .entities
                    .get(airfield)
                    .is_some_and(|af| af.seldom.radio_contacts.contains(harrier));
            let height = air_movement::current_fly_height(
                entity,
                sim.test_parts().substrate.entities.on_bridge(harrier),
                sim.test_parts().map.resolved_terrain.as_ref(),
            );
            let seen = &mut seen[n];
            seen.entered |= fired[n] && mission(sim, harrier) == Some(MissionType::Enter);
            seen.linked |= linked;
            seen.landed_linked |= fired[n] && linked && height == 0;
            seen.reloaded |= seen.landed_linked && ammo.current() == ammo.max();
            if seen.reloaded
                && mission(sim, harrier) == Some(MissionType::Guard)
                && height == 0
                && linked
                && !air_movement::fly_moving(entity)
            {
                seen.guarding_frames += 1;
            }
        }
        if seen.iter().all(|seen| seen.guarding_frames >= 300) {
            break;
        }
    }
    for (n, seen) in seen.iter().enumerate() {
        assert!(fired[n], "Harrier {n} fires: {seen:?}");
        assert!(seen.entered, "Harrier {n} Enters its dock: {seen:?}");
        assert!(seen.landed_linked, "Harrier {n} lands linked: {seen:?}");
        assert!(seen.reloaded, "Harrier {n} reloads: {seen:?}");
        assert!(seen.guarding_frames >= 300, "Harrier {n} guards: {seen:?}");
    }
    let rules = &runtime.resources.rules;
    for name in ["GAAIRC", "AMRADR"] {
        let object = rules.object(name).expect("retail airfield");
        assert!(object.helipad, "{name}: the native kill branch is active");
        eprintln!(
            "retail {name}: Helipad={}, NumberOfDocks={}",
            object.helipad, object.number_of_docks
        );
    }
    assert_eq!(rules.object("ORCA").unwrap().strength, 150);
    assert_eq!(rules.object("BEAG").unwrap().strength, 200);
    assert_eq!(rules.bridge_warheads.c4_name, "Super");
    let sim = &mut runtime.simulation;
    let health = sim
        .test_parts()
        .substrate
        .entities
        .health(airfield)
        .unwrap()
        .current();
    let c4 = sim.test_parts_mut().interner.intern(&rules.bridge_warheads.c4_name);
    sim.commit_direct_damage_receiver(
        rules,
        Some(runtime.resources.rules.overlay_registry()),
        crate::sim::combat::EntityDamageEvent::direct_receiver(
            airfield,
            health,
            0,
            crate::sim::combat::RAD_NO_ATTACKER,
            None,
            c4,
            crate::sim::combat::ReceiverCallFlags {
                ignore_defenses: true,
                arg6: true,
            },
        ),
        &mut crate::sim::world::FrameEffects::default(),
    );
    for harrier in harriers {
        assert!(
            !sim.test_parts().substrate.entities.is_alive(harrier),
            "retail docked Harrier dies with its airfield"
        );
    }
}

/// Stop (Event IDLE) sends BREAK to every contact (`0x004C75E0`), so a
/// reloaded Harrier guarding on the airfield's only pad loses the pad while
/// it stands there, and a spent one waiting for a pad lands on top of it.
/// Fix Original Gameplay Bugs leaves an aircraft on its pad its link
/// (Phobos `0x4C75DA`), and the waiting one keeps waiting.
#[test]
fn stop_frees_a_landed_aircrafts_pad_for_another_to_land_on_natively() {
    stop_on_a_landed_aircraft_with(false);
}

#[test]
fn fix_original_bugs_stop_leaves_a_landed_aircraft_its_pad() {
    stop_on_a_landed_aircraft_with(true);
}

fn stop_on_a_landed_aircraft_with(fix: bool) {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        &RULES.replace("NumberOfDocks=4", "NumberOfDocks=1"),
    ))
    .expect("rules");
    rules.general.fix_original_bugs = fix;
    assert_eq!(rules.stop_keeps_aircraft_pad(), fix);
    let (mut sim, first, airfield) = spent_orca(&rules, true);
    let seen = run_cycle(&mut sim, &rules, first, airfield);
    assert_eq!(
        seen.guarding_frames, 300,
        "the first aircraft reloads and guards"
    );
    let second = sim
        .spawn_object_at_height("ORCA", "Americans", 24, 16, 0, 0, &rules)
        .expect("second aircraft");
    sim.test_parts_mut()
        .substrate
        .entities
        .get_mut(second)
        .unwrap()
        .ammo_mut()
        .unwrap()
        .set_current_for_test(0);
    for _ in 0..600 {
        let _ = sim.advance_tick(&[], Some(&rules), None, None, 33);
    }
    let linked = |sim: &Simulation, id: u64| {
        sim.test_parts()
            .substrate
            .entities
            .get(airfield)
            .is_some_and(|af| af.seldom.radio_contacts.contains(id))
    };
    assert!(
        linked(&sim, first) && !linked(&sim, second),
        "one pad, one aircraft"
    );
    assert!(sim.apply_command(
        "Americans",
        &crate::sim::command::Command::Stop { entity_id: first },
        Some(&rules)
    ));
    assert_eq!(
        linked(&sim, first),
        fix,
        "Stop breaks the pad link natively"
    );
    let mut overlap_frames = 0;
    for _ in 0..1200 {
        let _ = sim.advance_tick(&[], Some(&rules), None, None, 33);
        let parts = sim.test_parts();
        let (a, a_hot) = parts.substrate.entities.get_with_hot(first).unwrap();
        let (b, b_hot) = parts.substrate.entities.get_with_hot(second).unwrap();
        let landed = |e: &crate::sim::game_entity::GameEntity,
                      hot: crate::sim::entity_store::HotRow| {
            air_movement::current_fly_height(
                e,
                hot.status().on_bridge(),
                parts.map.resolved_terrain.as_ref(),
            ) == 0
        };
        if landed(a, a_hot)
            && landed(b, b_hot)
            && (a.position.rx(), a.position.ry()) == (b.position.rx(), b.position.ry())
        {
            overlap_frames += 1;
        }
    }
    if fix {
        assert_eq!(overlap_frames, 0);
        assert!(linked(&sim, first) && !linked(&sim, second));
    } else {
        assert!(overlap_frames > 0, "the second aircraft lands on the first");
        assert!(!linked(&sim, first) && linked(&sim, second));
    }
}

/// Stop on an aircraft still coming down onto its pad on Enter, linked to it:
/// the Fly locomotor's Stop (`0x004CCFD0`) sends the moving aircraft to a
/// cell near it through its class setter, whose pad tail
/// (`0x0041ACC0..0x0041ADA6`) sends the pad OVER_OUT, so the link goes even
/// where Stop's own BREAK is skipped. Mission_Enter asks for the pad again and
/// the aircraft lands as before. Fix Original Gameplay Bugs leaves this as
/// natively: every frame after the Stop is the same in both modes.
#[test]
fn fix_original_bugs_leaves_stop_on_a_landing_aircraft_as_natively() {
    let native = stop_on_a_landing_aircraft_with(false);
    assert_eq!(native, stop_on_a_landing_aircraft_with(true));
}

/// Each frame after the Stop: height, cell, mission and the two-way link.
fn stop_on_a_landing_aircraft_with(fix: bool) -> Vec<(i32, (u16, u16), Option<MissionType>, bool)> {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        &RULES.replace("NumberOfDocks=4", "NumberOfDocks=1"),
    ))
    .expect("rules");
    rules.general.fix_original_bugs = fix;
    let (mut sim, orca, airfield) = spent_orca(&rules, true);
    let state = |sim: &Simulation| {
        let parts = sim.test_parts();
        let (entity, hot) = parts.substrate.entities.get_with_hot(orca).unwrap();
        let linked = entity.seldom.radio_contacts.slot(0) == Some(airfield)
            && parts
                .substrate
                .entities
                .get(airfield)
                .is_some_and(|af| af.seldom.radio_contacts.contains(orca));
        (
            air_movement::current_fly_height(
                entity,
                hot.status().on_bridge(),
                parts.map.resolved_terrain.as_ref(),
            ),
            (entity.position.rx(), entity.position.ry()),
            mission(sim, orca),
            linked,
        )
    };
    let mut peak = 0;
    let descending = (0..3000).any(|_| {
        let _ = sim.advance_tick(&[], Some(&rules), None, None, 33);
        let (height, _, mission, linked) = state(&sim);
        peak = peak.max(height);
        mission == Some(MissionType::Enter) && linked && height > 0 && height < peak.min(400)
    });
    assert!(descending, "the aircraft comes down onto its pad");
    assert!(sim.apply_command(
        "Americans",
        &crate::sim::command::Command::Stop { entity_id: orca },
        Some(&rules)
    ));
    let (_, _, mission_after, linked_after) = state(&sim);
    assert_eq!(mission_after, Some(MissionType::Enter));
    assert!(!linked_after, "the Fly Stop's move gives the pad up");
    let trace: Vec<_> = (0..600)
        .map(|_| {
            let _ = sim.advance_tick(&[], Some(&rules), None, None, 33);
            state(&sim)
        })
        .collect();
    let (height, cell, _, linked) = *trace.last().unwrap();
    assert!(
        height == 0 && cell == (10, 10) && linked,
        "it asks for the pad again and lands on it (fix {fix}): {:?}",
        trace.last()
    );
    trace
}

/// Stop on a spent aircraft on its way home. Natively it breaks the contact
/// with the pad and takes the destination, and the aircraft has to ask again
/// before it flies on. With Phobos (hook `0x4C75DA`) it flies on as if no
/// order had come.
#[test]
fn phobos_stop_lets_a_returning_aircraft_fly_on() {
    use crate::sim::command::Command;
    let fly = |phobos: bool, stop: bool| {
        let mut rules = RuleSet::from_ini(&IniFile::from_str(RULES)).expect("rules");
        rules.set_phobos_for_test(phobos);
        let (mut sim, orca, airfield) = spent_orca(&rules, true);
        let linked = |sim: &Simulation| {
            let entity = sim.test_parts().substrate.entities.get(orca).unwrap();
            entity.seldom.radio_contacts.slot(0) == Some(airfield)
        };
        for _ in 0..50 {
            let _ = sim.advance_tick(&[], Some(&rules), None, None, 33);
        }
        assert!(linked(&sim) && mission(&sim, orca) == Some(MissionType::Enter));
        if stop {
            let stop = Command::Stop { entity_id: orca };
            assert!(sim.apply_command("Americans", &stop, Some(&rules)));
            assert_eq!(linked(&sim), phobos);
        }
        (0..200)
            .map(|_| {
                let _ = sim.advance_tick(&[], Some(&rules), None, None, 33);
                let entity = sim.test_parts().substrate.entities.get(orca).unwrap();
                (
                    format!("{:?}", entity.position),
                    entity.navigation.nav_com(),
                    linked(&sim),
                    mission(&sim, orca),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(fly(true, true), fly(true, false));
    assert_ne!(fly(false, true), fly(false, false));
}

/// Stop on an airfield's aircraft with ammo on its way to a target. With
/// Phobos it is on its way home in the same frame; natively it hangs without
/// a destination until its next mission dispatch.
#[test]
fn phobos_stop_sends_an_attacking_aircraft_home_at_once() {
    use crate::sim::command::Command;
    for phobos in [false, true] {
        let mut rules = RuleSet::from_ini(&IniFile::from_str(RULES)).expect("rules");
        rules.set_phobos_for_test(phobos);
        let (mut sim, orca, airfield) = spent_orca(&rules, true);
        let _ = run_cycle(&mut sim, &rules, orca, airfield);
        let victim = sim
            .spawn_object("VICTIM", "Russians", 60, 40, 0, &rules)
            .expect("target");
        advance_until_dispatch_leads(&mut sim, &rules, orca, airfield, 4);
        set_target(&mut sim, orca, victim);
        assert!((0..200).any(|_| {
            let _ = sim.advance_tick(&[], Some(&rules), None, None, 33);
            sim.test_parts()
                .substrate
                .entities
                .get(orca)
                .unwrap()
                .position
                .rx()
                > 18
        }));
        assert_eq!(mission(&sim, orca), Some(MissionType::Attack));
        let stop = Command::Stop { entity_id: orca };
        assert!(sim.apply_command("Americans", &stop, Some(&rules)));
        let entity = sim.test_parts().substrate.entities.get(orca).unwrap();
        assert!(
            sim.test_parts()
                .substrate
                .entities
                .attack_target_of(orca)
                .is_none()
        );
        if phobos {
            assert_eq!(mission(&sim, orca), Some(MissionType::Enter));
            assert_eq!(entity.seldom.radio_contacts.slot(0), Some(airfield));
        } else {
            assert_eq!(mission(&sim, orca), Some(MissionType::Attack));
            assert_eq!(entity.navigation.nav_com(), None);
        }
        for _ in 0..200 {
            let _ = sim.advance_tick(&[], Some(&rules), None, None, 33);
        }
        let entity = sim.test_parts().substrate.entities.get(orca).unwrap();
        assert_eq!((entity.position.rx(), entity.position.ry()), (10, 10));
    }
}

#[test]
#[ignore = "physical retail map, rules and art (RA2_DIR)"]
fn attack_loop_on_an_airfield_cannot_hurry_reload_or_free_a_pad_with_the_fix() {
    use crate::sim::command::{Command, CommandEnvelope};
    // The original's loop frees the first pad every 30 to 40 frames, and an
    // aircraft still in the air then loses the pad again. Leaving 10 frames
    // earlier or later, the fifth still lands before that. The whole scene
    // shares one random stream, so an unrelated draw can move these frames.
    const FIFTH_LEAVES: i32 = 445;
    for fix in [false, true] {
        let crate::headless_scenario::RetailHarrierDockScene {
            mut runtime,
            player: owner,
            airfield,
            harriers,
            target: strike_target,
        } = crate::headless_scenario::retail_harrier_dock_scene_on_map(
            &std::path::PathBuf::from(std::env::var_os("RA2_DIR").unwrap()),
            "XMP08T2.MAP",
        )
        .unwrap();
        runtime.resources_mut().rules.general.fix_original_bugs = fix;
        let rules = &runtime.resources.rules;
        let sim = &mut runtime.simulation;
        let pos = sim
            .test_parts()
            .substrate
            .entities
            .get(airfield)
            .unwrap()
            .position;
        let (x, y) = (pos.rx(), pos.ry());
        let mut planes = harriers.to_vec();
        for i in 0..3 {
            planes.push(
                sim.spawn_object("ORCA", "Player", x + 6, y + i * 2, 0, rules)
                    .unwrap(),
            );
        }
        let tank = (0..14)
            .find_map(|i| sim.spawn_object("MTNK", "Player", x + 4, y + 6 + i, 0, rules))
            .unwrap();
        let first = (0..14)
            .find_map(|i| sim.spawn_object("HTNK", "Enemy", x + 14, y + 5 + i, 0, rules))
            .unwrap();
        let second = (0..14)
            .find_map(|i| sim.spawn_object("HTNK", "Enemy", x + 15, y + 8 + i, 0, rules))
            .unwrap();
        sim.resolve_type_handles(rules);
        let node = sim
            .test_parts()
            .substrate
            .entities
            .get(first)
            .unwrap()
            .position;
        let mut landed = [None; 4];
        let mut reload = [None; 4];
        let mut stacked = false;
        let mut lost_pad = false;
        // Strike with four Harriers, then send a fifth back to the full airfield.

        for frame in 0..1100 {
            let sim = &runtime.simulation;
            let tick = sim.test_parts().session.tick() + 1;
            let mut cmds = Vec::new();
            if frame == 5 || frame == FIFTH_LEAVES {
                for &id in if frame == 5 {
                    &planes[..4]
                } else {
                    &planes[4..]
                } {
                    let target_id = if frame == 5 { strike_target } else { second };
                    cmds.push(CommandEnvelope::new(
                        owner,
                        tick,
                        Command::Attack {
                            attacker_id: id,
                            target_id,
                        },
                    ));
                }
            }
            // Close the tank’s attack loop, connect the airfield and commit.
            if [160, 165, 170, 175, 180].contains(&frame) {
                let record = match frame {
                    160 | 165 => sim.encode_planning_order_record(
                        owner,
                        &Command::Attack {
                            attacker_id: tank,
                            target_id: if frame == 160 { first } else { second },
                        },
                        None,
                    ),
                    170 | 175 => sim.encode_plan_connect_record(
                        owner,
                        if frame == 170 { tank } else { airfield },
                        (node.rx(), node.ry()),
                    ),
                    _ => sim.encode_plan_commit_record(owner),
                }
                .unwrap();
                cmds.push(sim.decode_native_command_record(&record, tick).unwrap());
            }
            runtime
                .advance_frame_for_tooling(&cmds, crate::headless_scenario::SIM_TICK_MS)
                .unwrap();
            let sim = runtime.simulation.test_parts();
            let field = sim.substrate.entities.get(airfield).unwrap();
            let mut positions = Vec::new();
            for (index, &id) in planes.iter().enumerate() {
                let Some(plane) = sim.substrate.entities.get(id) else {
                    // A fifth aircraft without a free pad can crash.
                    assert_eq!(index, 4);
                    continue;
                };
                let slot = field.seldom.radio_contacts.find_slot(id);
                let height = air_movement::current_fly_height(
                    plane,
                    sim.substrate.entities.on_bridge(id),
                    sim.map.resolved_terrain.as_ref(),
                );
                if height != 0 {
                    continue;
                }
                let xy = crate::sim::movement::ground_pose::position_world_xy(&plane.position);
                stacked |= positions.contains(&xy);
                positions.push(xy);
                if index == 4 {
                    continue;
                }
                let linked = slot.is_some() && plane.seldom.radio_contacts.contains(airfield);
                if linked && plane.ammo().unwrap().current() == 0 {
                    landed[index].get_or_insert(frame);
                }
                if let Some(start) = landed[index] {
                    lost_pad |= !linked;
                    if plane.ammo().unwrap().current() == 1 {
                        reload[index].get_or_insert(frame - start);
                    }
                }
            }
        }
        eprintln!(
            "fix={fix} landed={landed:?} reload={reload:?} stacked={stacked} lost_pad={lost_pad}"
        );
        assert!(landed.iter().all(Option::is_some));
        if fix {
            assert!(
                reload
                    .iter()
                    .all(|delay| delay.is_some_and(|frames| frames >= 270)),
                "premature or missing reload: {reload:?}"
            );
        } else {
            assert!(
                reload[1..]
                    .iter()
                    .all(|delay| delay.is_some_and(|frames| frames < 270))
            );
        }
        assert_eq!(lost_pad, !fix);
        assert_eq!(stacked, !fix);
    }
}

/// With Phobos on, a veteran of a `FASTER` type flies its sortie at the bonus
/// speed and still stops on its pad, in contact and reloaded, where a rookie
/// does.
#[test]
fn a_faster_veteran_flies_its_sortie_and_lands_on_its_pad_with_phobos() {
    use crate::sim::command::Command;
    let text = RULES
        .replace("[General]\n", "[General]\nPhobos=yes\nVeteranSpeed=1.2\n")
        .replace("[ORCA]\n", "[ORCA]\nVeteranAbilities=FASTER\n");
    let rules = RuleSet::from_ini(&IniFile::from_str(&text)).expect("rules");
    assert!(rules.phobos());
    let mut sorties = Vec::new();
    for rank in [0, 100] {
        let (mut sim, orca, airfield) = spent_orca(&rules, true);
        let victim = sim
            .spawn_object("VICTIM", "Russians", 40, 30, 0, &rules)
            .expect("target");
        assert!(run_cycle(&mut sim, &rules, orca, airfield).reloaded);
        let plane = sim
            .test_parts_mut()
            .substrate
            .entities
            .get_mut(orca)
            .unwrap();
        plane.veterancy.set_rank_for_test(rank);
        let order = Command::Attack {
            attacker_id: orca,
            target_id: victim,
        };
        assert!(sim.apply_command("Americans", &order, Some(&rules)));
        let mut spent = false;
        let frames = (0..4000).find(|_| {
            let _ = sim.advance_tick(&[], Some(&rules), None, None, 33);
            let plane = sim.test_parts().substrate.entities.get(orca).unwrap();
            let height = air_movement::current_fly_height(
                plane,
                false,
                sim.test_parts().map.resolved_terrain.as_ref(),
            );
            let rounds = plane.ammo().unwrap().current();
            spent |= rounds == 0;
            spent && rounds == 1 && height == 0 && !air_movement::fly_moving(plane)
        });
        let plane = sim.test_parts().substrate.entities.get(orca).unwrap();
        assert!(plane.seldom.radio_contacts.contains(airfield));
        let pad = (
            plane.position.rx(),
            plane.position.ry(),
            plane.position.exact_z_leptons(),
        );
        sorties.push((frames.expect("it reloads on its pad"), pad));
    }
    assert!(
        sorties[1].0 < sorties[0].0,
        "the veteran is back sooner: {sorties:?}"
    );
    assert_eq!(sorties[1].1, sorties[0].1, "on the same pad");
}
