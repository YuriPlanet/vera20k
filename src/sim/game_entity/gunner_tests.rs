//! Original selector, charge arithmetic and FireAt rearm-copy comparisons.
//! Passenger/cargo caller integration belongs to the passenger-owner tests.
use super::*;
use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::world_fire_state::fireat_rearm_frames;
use crate::sim::timer::CdTimer;
use crate::util::save_codec;
use serde_json::Value;

fn corpus() -> &'static Value {
    crate::test_fixture::json("tools/spatial_oracle/ifv_turret_switching.json")
}

fn int(row: &Value, key: &str) -> i32 {
    row[key].as_i64().unwrap() as i32
}

fn object(native: &Value, charge: bool, count: i32, gunner: bool, gattling: bool) -> ObjectType {
    let root = native["physical"]["layers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|layer| layer["file"] == "rulesmd.ini")
        .unwrap();
    let mut section = IniSection::new("FV".into());
    // Read the physical authored values; native output table entries remain
    // expectations, never fixture inputs to another implementation.
    for (key, value) in root["sections"]["FV"].as_object().unwrap() {
        section.set(key, value.as_str().unwrap());
    }
    section.set("IsChargeTurret", if charge { "yes" } else { "no" });
    section.set("TurretCount", &count.to_string());
    section.set("Gunner", if gunner { "yes" } else { "no" });
    section.set("IsGattling", if gattling { "yes" } else { "no" });
    let mut registry = IniSection::new("VehicleTypes".into());
    registry.set("0", "FV");
    // The ordered Process owner reads TurretCount and the FV table in its one
    // admitted pass; RuleSet publishes both.
    let rules =
        RuleSet::from_ini(&IniFile::from_sections_for_test([registry, section])).expect("FV rules");
    rules.object("FV").expect("FV type").clone()
}

fn assert_selection(entity: &GameEntity, expected: &Value, context: &str) {
    assert_eq!(
        (
            entity.current_weapon_number(),
            entity.current_turret_index()
        ),
        (int(expected, "weapon"), int(expected, "turret")),
        "{context}"
    );
}

fn replay_selector_events(entity: &mut GameEntity, object: &ObjectType, events: &Value) {
    let before_delay = entity.seldom.turret_selection.charge_turret_delay();
    for event in events.as_array().unwrap() {
        assert_eq!(event["event"], "set_gunner", "unexpected native event");
        entity.set_gunner_weapon(int(event, "mode"), object, false);
    }
    assert_eq!(
        entity.seldom.turret_selection.charge_turret_delay(),
        before_delay
    );
}

// The installed Ares SwitchGunner hook uses WeaponCount instead of eighteen.
#[test]
fn gunner_constructor_and_selector_match_original_components() {
    let native = corpus();
    for row in native["lifecycle"]["rows"].as_array().unwrap() {
        let object = object(&native, row["charge"].as_bool().unwrap(), 4, true, false);
        let mut entity = GameEntity::test_default(1, "FV", "Americans", 5, 5);
        assert_selection(
            &entity,
            &row["initialization"]["base_constructor"],
            "Techno constructor",
        );
        assert_eq!(
            entity.seldom.turret_selection.charge_turret_delay(),
            native["charge"]["constructor_delay"].as_i64().unwrap() as i32,
        );
        replay_selector_events(&mut entity, &object, &row["initialization"]["events"]);
        assert_selection(&entity, &row["initialization"]["after"], "Unit gunner init");
        for phase in ["receive", "remove", "retry"] {
            let context = format!("mode={} charge={} {phase}", row["mode"], row["charge"]);
            assert_selection(&entity, &row[phase]["before"], &context);
            replay_selector_events(&mut entity, &object, &row[phase]["events"]);
            assert_selection(&entity, &row[phase]["after"], &context);
        }
    }
}

// The installed Ares SwitchGunner hook uses WeaponCount instead of eighteen.
#[test]
fn native_selector_ignores_turret_count_and_gattling_gates() {
    let native = corpus();
    for row in native["lifecycle"]["initialization_controls"]
        .as_array()
        .unwrap()
    {
        let object = object(
            &native,
            false,
            int(row, "count"),
            row["gunner"].as_bool().unwrap(),
            false,
        );
        let mut entity = GameEntity::test_default(1, "FV", "Americans", 5, 5);
        replay_selector_events(&mut entity, &object, &row["initialization"]["events"]);
        assert_selection(&entity, &row["initialization"]["after"], "constructor gate");
        replay_selector_events(&mut entity, &object, &row["events"]);
        assert_selection(&entity, &row["init_from_type"], "InitFromType gate");
        replay_selector_events(&mut entity, &object, &row["remove_null"]["events"]);
        assert_selection(&entity, &row["remove_null"]["after"], "null gunner removal");
    }
    let row = &native["lifecycle"]["gattling_selector"];
    let object = object(&native, false, 4, true, true);
    let mut entity = GameEntity::test_default(1, "FV", "Americans", 5, 5);
    replay_selector_events(&mut entity, &object, &row["initialization"]["events"]);
    replay_selector_events(&mut entity, &object, &row["select"]["events"]);
    assert_selection(&entity, &row["select"]["after"], "gattling selector");
}

#[test]
fn charge_turret_ai_and_restored_owner_match_original_arithmetic() {
    let native = corpus();
    for row in native["charge"]["ai_rows"].as_array().unwrap() {
        let input = &row["inputs"];
        let context = input["name"].as_str().unwrap();
        let object = object(
            &native,
            input["charge"].as_bool().unwrap(),
            int(input, "count"),
            true,
            input["gattling"].as_bool().unwrap(),
        );
        let mut entity = GameEntity::test_default(1, "FV", "Americans", 5, 5);
        entity.set_gunner_selection_for_test(
            int(input, "initial_weapon"),
            int(input, "initial_turret"),
        );
        entity
            .seldom
            .turret_selection
            .set_charge_delay_for_test(int(input, "charge_delay"));
        let mut rearm_timer = crate::sim::combat::rof::RearmTimer::default();
        rearm_timer.set_for_test(CdTimer::from_raw(
            int(input, "start"),
            int(input, "duration"),
        ));
        let before_delay = entity.seldom.turret_selection.charge_turret_delay();
        let encoded = save_codec::serialize(&entity).unwrap();
        let mut restored: GameEntity = save_codec::deserialize(&encoded).unwrap();
        for entity in [&mut entity, &mut restored] {
            entity.update_charge_turret(int(input, "frame"), &object, rearm_timer);
            assert_selection(entity, &row["after"], context);
            assert_eq!(
                entity.seldom.turret_selection.charge_turret_delay(),
                before_delay,
                "delay: {context}"
            );
        }
    }
}

#[test]
fn fireat_rearm_copy_matches_original_normal_and_disk_writers() {
    let native = corpus();
    for row in native["charge"]["fire_writers"].as_array().unwrap() {
        let mut entity = GameEntity::test_default(1, "FV", "Americans", 5, 5);
        entity
            .berserk_mut()
            .set_active_for_test(row["berserk"].as_bool().unwrap());
        let selection = (
            entity.current_weapon_number(),
            entity.current_turret_index(),
        );
        // GetROF itself is the oracle's explicit supplied boundary. The Disk
        // writer receives it directly; ordinary FireAt applies its shared
        // berserk adjustment before both writers enter the retained owner.
        let supplied_get_rof = int(row, "supplied_get_rof");
        let duration = if row["disk_laser"].as_bool().unwrap() {
            supplied_get_rof
        } else {
            fireat_rearm_frames(supplied_get_rof, entity.berserk().is_active())
        };
        let mut rearm_timer = crate::sim::combat::rof::RearmTimer::default();
        entity.rearm_after_fire(&mut rearm_timer, int(row, "frame"), duration, &[], 0);
        assert_eq!(
            entity.seldom.turret_selection.charge_turret_delay(),
            int(row, "charge_delay"),
            "{row}"
        );
        assert_eq!(rearm_timer.start_frame(), int(row, "timer_start"), "{row}");
        assert_eq!(rearm_timer.duration(), int(row, "timer_duration"), "{row}");
        assert_eq!(
            (
                entity.current_weapon_number(),
                entity.current_turret_index()
            ),
            selection,
            "FireAt does not update the draw index: {row}"
        );
    }
}

/// Ares `PassengerTurret` (TechnoClass_Update 1004B320, hook 0x6F9E50):
/// the current turret is the passenger count, capped by `TurretCount - 1`.
#[test]
fn ares_passenger_turret_follows_the_passenger_count() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=IFV\n[IFV]\nPassengers=5\nTurretCount=3\nPassengerTurret=yes\n",
    ))
    .unwrap();
    let object = rules.object("IFV").unwrap();
    let turret = |passengers: usize| {
        let mut entity = GameEntity::test_default(1, "IFV", "A", 1, 1);
        entity
            .passenger_role_mut_for_test()
            .ensure_hold()
            .set_passengers_for_test((10..10 + passengers as u64).collect());
        entity.update_passenger_turret(object);
        entity.current_turret_index()
    };
    assert_eq!((turret(0), turret(1), turret(4)), (0, 1, 2));
}

/// `charge_turret_rests` answers true only where the charge step writes
/// nothing at that frame and at every later one: the stored index is the
/// one a stopped (paused or run out) countdown computes. A running
/// countdown, one anchored ahead of the frame and the constructor's -1
/// index answer false, as do a running countdown's zero or negative delay
/// and single turret, whose index would not move either.
#[test]
fn a_resting_charge_turret_index_holds_at_every_later_frame() {
    use crate::sim::timer::PAUSED_START_FRAME;
    let native = corpus();
    // (case, IsChargeTurret, TurretCount, delay, countdown start and
    // length, stored index, rests at frame 100)
    #[rustfmt::skip]
    let cases = [
        ("not a charge turret", false, 4, 30, 90, 30, 2, true),
        ("countdown out, index settled", true, 4, 30, 10, 30, 0, true),
        ("countdown out, constructor index", true, 4, 30, 10, 30, -1, false),
        ("countdown running", true, 4, 30, 90, 30, 2, false),
        ("countdown anchored ahead", true, 4, 30, 150, 30, 3, false),
        ("countdown paused, index settled", true, 4, 30, PAUSED_START_FRAME, 15, 2, true),
        ("countdown paused, index stale", true, 4, 30, PAUSED_START_FRAME, 15, 3, false),
        ("countdown paused below zero", true, 4, 30, PAUSED_START_FRAME, -15, 0, true),
        ("no delay, countdown out", true, 4, 0, 10, 30, 0, true),
        ("negative delay, countdown running", true, 4, -5, 90, 30, 0, false),
        ("one turret, countdown running", true, 1, 30, 90, 30, 0, false),
        ("one turret, countdown out", true, 1, 30, 10, 30, 0, true),
    ];
    for (case, charge, count, delay, start, length, index, rests) in cases {
        let object = object(&native, charge, count, false, false);
        let mut entity = GameEntity::test_default(1, "FV", "Americans", 5, 5);
        entity
            .seldom
            .turret_selection
            .set_charge_delay_for_test(delay);
        entity.seldom.turret_selection.select_turret(index);
        let mut rearm_timer = crate::sim::combat::rof::RearmTimer::default();
        rearm_timer.set_for_test(CdTimer::from_raw(start, length));
        assert_eq!(
            entity.charge_turret_rests(100, &object, rearm_timer),
            rests,
            "{case}"
        );
        if !rests {
            continue;
        }
        for frame in (100..=400).step_by(7) {
            entity.update_charge_turret(frame, &object, rearm_timer);
            assert_eq!(
                entity.current_turret_index(),
                index,
                "{case}: the index moved at frame {frame}"
            );
            assert!(
                entity.charge_turret_rests(frame, &object, rearm_timer),
                "{case} at {frame}"
            );
        }
    }
}

#[test]
fn charge_turret_delays_follow_the_burst_slot_and_timer() {
    let native = corpus();
    let object = object(&native, true, 4, false, false);
    let mut entity = GameEntity::test_default(1, "FV", "Americans", 5, 5);
    let mut rearm = crate::sim::combat::rof::RearmTimer::default();

    entity.rearm_after_fire(&mut rearm, 100, 60, &[], 0);
    assert_eq!(entity.seldom.turret_selection.charge_turret_delay(), 60);
    assert_eq!(
        entity.seldom.turret_selection.charge_turret_timer(),
        CdTimer::default(),
        "a weapon without ChargeTurret.Delays leaves the timer unstarted"
    );

    entity.rearm_after_fire(&mut rearm, 100, 60, &[10, 20], 0);
    assert_eq!(entity.seldom.turret_selection.charge_turret_delay(), 10);
    assert_eq!(
        entity.seldom.turret_selection.charge_turret_timer(),
        CdTimer::started(100, 10)
    );
    assert_eq!(rearm.duration(), 60);

    entity.update_charge_turret(100, &object, rearm);
    assert_eq!(entity.current_turret_index(), 3);
    entity.update_charge_turret(105, &object, rearm);
    assert_eq!(entity.current_turret_index(), 2);
    assert!(!entity.charge_turret_rests(105, &object, rearm));
    entity.update_charge_turret(110, &object, rearm);
    assert_eq!(entity.current_turret_index(), 0);
    assert_eq!(
        entity.seldom.turret_selection.charge_turret_timer(),
        CdTimer::started(100, 10),
        "a finished ChargeTurretTimer stays ticking, as Phobos' HasStarted reads it"
    );
    assert!(entity.charge_turret_rests(111, &object, rearm));

    entity.rearm_after_fire(&mut rearm, 120, 60, &[10, 20], 1);
    assert_eq!(entity.seldom.turret_selection.charge_turret_delay(), 20);
    assert_eq!(
        entity.seldom.turret_selection.charge_turret_timer(),
        CdTimer::started(120, 20)
    );
    entity.rearm_after_fire(&mut rearm, 130, 60, &[10, 20], 7);
    assert_eq!(entity.seldom.turret_selection.charge_turret_delay(), 20);
    assert_eq!(
        entity.seldom.turret_selection.charge_turret_timer(),
        CdTimer::started(130, 20),
        "slots past the list repeat its last entry"
    );
    entity.rearm_after_fire(&mut rearm, 140, 60, &[10, 20], -1);
    assert_eq!(entity.seldom.turret_selection.charge_turret_delay(), 20);
    assert_eq!(
        entity.seldom.turret_selection.charge_turret_timer(),
        CdTimer::started(140, 20),
        "a negative/wrapped slot picks the last entry"
    );

    entity.rearm_after_fire(&mut rearm, 150, 60, &[0], 0);
    assert_eq!(entity.seldom.turret_selection.charge_turret_delay(), 60);
    assert_eq!(
        entity.seldom.turret_selection.charge_turret_timer(),
        CdTimer::started(140, 20),
        "a zero entry leaves the prior ChargeTurretTimer untouched"
    );
    entity.rearm_after_fire(&mut rearm, 160, 60, &[-5], 0);
    assert_eq!(entity.seldom.turret_selection.charge_turret_delay(), 60);
    assert_eq!(
        entity.seldom.turret_selection.charge_turret_timer(),
        CdTimer::started(140, 20),
        "a negative entry leaves the prior ChargeTurretTimer untouched"
    );
}

#[test]
fn charge_turret_timer_falls_back_to_rearm_and_survives_save() {
    let native = corpus();
    let object = object(&native, true, 4, false, false);
    let mut entity = GameEntity::test_default(1, "FV", "Americans", 5, 5);
    let mut rearm = crate::sim::combat::rof::RearmTimer::default();
    rearm.set_for_test(CdTimer::started(90, 30));
    entity.seldom.turret_selection.set_charge_delay_for_test(30);

    entity.update_charge_turret(100, &object, rearm);
    assert_eq!(entity.current_turret_index(), 2);
    assert!(!entity.charge_turret_rests(100, &object, rearm));
    entity.update_charge_turret(120, &object, rearm);
    assert_eq!(entity.current_turret_index(), 0);
    assert!(entity.charge_turret_rests(120, &object, rearm));

    entity.rearm_after_fire(&mut rearm, 200, 60, &[15], 0);
    let encoded = save_codec::serialize(&entity).unwrap();
    let restored: GameEntity = save_codec::deserialize(&encoded).unwrap();
    assert_eq!(
        restored.seldom.turret_selection.charge_turret_timer(),
        CdTimer::started(200, 15)
    );
    assert_eq!(restored.seldom.turret_selection.charge_turret_delay(), 15);

    let legacy: TurretSelection = serde_json::from_str(
        "{\"current_weapon_number\":0,\"current_turret_index\":-1,\"charge_turret_delay\":0}",
    )
    .unwrap();
    assert_eq!(legacy.charge_turret_timer(), CdTimer::default());
}
