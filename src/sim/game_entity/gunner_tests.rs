//! Original selector, charge arithmetic and FireAt rearm-copy comparisons.
//! Passenger/cargo caller integration belongs to the passenger-owner tests.
use super::*;
use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::world_fire::fireat_rearm_frames;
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
    let before_timer = entity.seldom.rearm_timer.timer();
    let before_delay = entity.seldom.turret_selection.charge_turret_delay;
    for event in events.as_array().unwrap() {
        assert_eq!(event["event"], "set_gunner", "unexpected native event");
        entity.set_gunner_weapon(int(event, "mode"), object, false);
    }
    assert_eq!(entity.seldom.rearm_timer.timer(), before_timer);
    assert_eq!(
        entity.seldom.turret_selection.charge_turret_delay,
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
            entity.seldom.turret_selection.charge_turret_delay,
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
        entity.seldom.turret_selection.current_weapon_number = int(input, "initial_weapon");
        entity.seldom.turret_selection.current_turret_index = int(input, "initial_turret");
        entity.seldom.turret_selection.charge_turret_delay = int(input, "charge_delay");
        entity.seldom.rearm_timer.set_for_test(CdTimer::from_raw(
            int(input, "start"),
            int(input, "duration"),
        ));
        let before_timer = entity.seldom.rearm_timer.timer();
        let before_delay = entity.seldom.turret_selection.charge_turret_delay;
        let encoded = save_codec::serialize(&entity).unwrap();
        let mut restored: GameEntity = save_codec::deserialize(&encoded).unwrap();
        for entity in [&mut entity, &mut restored] {
            entity.update_charge_turret(int(input, "frame"), &object);
            assert_selection(entity, &row["after"], context);
            assert_eq!(
                entity.seldom.rearm_timer.timer(),
                before_timer,
                "timer: {context}"
            );
            assert_eq!(
                entity.seldom.turret_selection.charge_turret_delay, before_delay,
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
            .berserk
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
            fireat_rearm_frames(supplied_get_rof, entity.berserk.is_active())
        };
        entity.rearm_after_fire(int(row, "frame"), duration);
        assert_eq!(
            entity.seldom.turret_selection.charge_turret_delay,
            int(row, "charge_delay"),
            "{row}"
        );
        assert_eq!(
            entity.seldom.rearm_timer.start_frame(),
            int(row, "timer_start"),
            "{row}"
        );
        assert_eq!(
            entity.seldom.rearm_timer.duration(),
            int(row, "timer_duration"),
            "{row}"
        );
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
        entity.seldom.turret_selection.charge_turret_delay = delay;
        entity.seldom.turret_selection.current_turret_index = index;
        entity
            .seldom
            .rearm_timer
            .set_for_test(CdTimer::from_raw(start, length));
        assert_eq!(entity.charge_turret_rests(100, &object), rests, "{case}");
        if !rests {
            continue;
        }
        for frame in (100..=400).step_by(7) {
            entity.update_charge_turret(frame, &object);
            assert_eq!(
                entity.current_turret_index(),
                index,
                "{case}: the index moved at frame {frame}"
            );
            assert!(
                entity.charge_turret_rests(frame, &object),
                "{case} at {frame}"
            );
        }
    }
}
