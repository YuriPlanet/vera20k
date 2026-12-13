//! Replays `tools/spatial_oracle/aircraft_guard.json`: the original
//! `0x0041A5C0` and `0x0041A940`, one call per row, through [`guard_visit`]
//! and [`area_guard_visit`].

use super::*;
use serde_json::{Value, json};

fn rows(key: &str) -> Vec<Value> {
    let oracle: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/aircraft_guard.json",
    ))
    .expect("aircraft_guard.json");
    oracle[key].as_array().unwrap().clone()
}

/// The dock the oracle's dock search (`vt+0x528`) answers.
const DOCK: u64 = 1;

fn facts(input: &Value) -> GuardFacts {
    let int = |key: &str| input[key].as_i64().unwrap() as i32;
    let flag = |key: &str| input[key].as_bool().unwrap();
    GuardFacts {
        height: int("height"),
        flight_level: int("flight_level"),
        team: flag("team"),
        nav_com: flag("nav_com"),
        weapon: flag("weapon"),
        armed: flag("armed"),
        ammo: int("ammo"),
        type_ammo: int("type_ammo"),
        human: flag("human"),
        extended: false,
        airstrike: false,
        loaner: input
            .get("loaner")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    }
}

/// Answers each call from the row and logs it as the oracle logs the native
/// call it stands for, with the arguments that call passes; keeps `+0x6D4`.
struct Recorder {
    input: Value,
    calls: Vec<Value>,
    ready: i64,
}

impl Recorder {
    fn flag(&self, key: &str) -> bool {
        self.input[key].as_bool().unwrap()
    }

    fn int(&self, key: &str) -> i32 {
        self.input[key].as_i64().unwrap() as i32
    }

    fn log(&mut self, call: Value) {
        self.calls.push(call);
    }
}

impl GuardHost for Recorder {
    fn set_transition_ready(&mut self) {
        self.log(json!(["set_transition_ready", 1]));
        self.ready = 1;
    }

    fn queue(&mut self, mission: MissionType) {
        self.log(json!(["queue", mission.id(), 0]));
    }

    fn rate(&mut self) -> i32 {
        self.log(json!(["rate"]));
        self.int("rate")
    }

    fn assign_own_cell(&mut self) {
        self.log(json!(["assign_own_cell", 1]));
    }

    fn enter_idle_mode(&mut self) {
        self.log(json!(["enter_idle_mode", 0, 1]));
    }

    fn in_radio_contact(&mut self) -> bool {
        self.log(json!(["in_radio_contact"]));
        !self.input["contact"].is_null()
    }

    fn find_dock(&mut self) -> Option<u64> {
        self.log(json!(["find_dock", "type_dock", 0, 0]));
        self.flag("dock").then_some(DOCK)
    }

    fn assign_dock(&mut self, dock: u64) {
        assert_eq!(dock, DOCK);
        self.log(json!(["assign_dock", "dock", 1]));
    }

    fn clear_target(&mut self) {
        self.log(json!(["clear_target"]));
    }

    fn contact_reloads(&mut self) -> bool {
        self.log(json!(["contact_reloads"]));
        self.input["contact"] == "reload"
    }

    fn target(&mut self) -> bool {
        self.log(json!(["target"]));
        self.flag("target")
    }

    fn attack_bridge_unit(&mut self) {
        self.log(json!(["attack_bridge_unit"]));
        if self.flag("bridge_unit") {
            self.log(json!(["assign_target", "bridge_unit"]));
            self.log(json!(["queue", MissionType::Attack.id(), 0]));
        }
    }

    fn in_air(&mut self) -> bool {
        self.log(json!(["in_air"]));
        self.flag("in_air")
    }

    fn jitter(&mut self) -> i32 {
        self.log(json!(["jitter", 0, 2]));
        self.int("jitter")
    }

    fn foot_guard(&mut self) -> i32 {
        self.log(json!(["foot_guard"]));
        self.int("foot")
    }

    fn foot_area_guard(&mut self) -> i32 {
        self.log(json!(["foot_area_guard"]));
        self.int("foot")
    }
}

/// Every row: the call log, the returned frames, Mission+0xBC (preset 3,
/// which neither function writes) and `+0x6D4` (preset 2).
fn replay(key: &str, count: usize, visit: impl Fn(&GuardFacts, &mut Recorder) -> i32) {
    let rows = rows(key);
    assert_eq!(rows.len(), count, "{key} rows");
    let mut disagreements = Vec::new();
    for row in &rows {
        let input = &row["input"];
        let mut host = Recorder {
            input: input.clone(),
            calls: Vec::new(),
            ready: input["ready"].as_i64().unwrap(),
        };
        let frames = visit(&facts(input), &mut host);
        let rust = json!({
            "ret": frames,
            "calls": host.calls,
            "state": input["state"],
            "ready": host.ready,
        });
        let native = json!({
            "ret": row["ret"],
            "calls": row["calls"],
            "state": row["state"],
            "ready": row["ready"],
        });
        if rust != native {
            disagreements.push(format!(
                "{}:\n  native {native}\n  rust   {rust}",
                input["name"]
            ));
        }
    }
    assert!(
        disagreements.is_empty(),
        "{} of {count} {key} rows disagree:\n{}",
        disagreements.len(),
        disagreements.join("\n")
    );
}

#[test]
fn mission_guard_matches_the_original() {
    replay("mission_guard", 433, guard_visit);
}

#[test]
fn mission_area_guard_matches_the_original() {
    replay("mission_area_guard", 53, |facts, host| {
        area_guard_visit(facts, host)
    });
}

/// A host for the Phobos-only arms, which the stock oracle rows never take.
#[derive(Default)]
struct ExtendedHost {
    archive: Option<crate::sim::combat::TargetKind>,
    enter_idle_dock: bool,
    alive: bool,
    health: i32,
    status: bool,
    area_hit: bool,
    dock: Option<u64>,
    calls: Vec<&'static str>,
}

impl GuardHost for ExtendedHost {
    fn set_transition_ready(&mut self) {
        self.calls.push("set_transition_ready");
    }

    fn queue(&mut self, mission: MissionType) {
        self.calls.push(if mission == MissionType::AreaGuard {
            "queue_area_guard"
        } else if mission == MissionType::Attack {
            "queue_attack"
        } else {
            "queue_other"
        });
    }

    fn rate(&mut self) -> i32 {
        0
    }

    fn assign_own_cell(&mut self) {
        self.calls.push("assign_own_cell");
    }

    fn enter_idle_mode(&mut self) {
        self.calls.push("enter_idle_mode");
    }

    fn enter_idle_mode_result(&mut self) -> bool {
        self.calls.push("enter_idle_mode");
        self.enter_idle_dock
    }

    fn alive(&mut self) -> bool {
        self.alive
    }

    fn health(&mut self) -> i32 {
        self.health
    }

    fn in_radio_contact(&mut self) -> bool {
        false
    }

    fn find_dock(&mut self) -> Option<u64> {
        self.calls.push("find_dock");
        self.dock
    }

    fn assign_dock(&mut self, _dock: u64) {}

    fn clear_target(&mut self) {}

    fn contact_reloads(&mut self) -> bool {
        false
    }

    fn target(&mut self) -> bool {
        false
    }

    fn attack_bridge_unit(&mut self) {}

    fn in_air(&mut self) -> bool {
        false
    }

    fn jitter(&mut self) -> i32 {
        0
    }

    fn foot_guard(&mut self) -> i32 {
        0
    }

    fn foot_area_guard(&mut self) -> i32 {
        0
    }

    fn archive_target(&mut self) -> Option<crate::sim::combat::TargetKind> {
        self.archive
    }

    fn assign_archive(&mut self, _archive: crate::sim::combat::TargetKind) {
        self.calls.push("assign_archive");
    }

    fn hover_archive(&mut self, _archive: crate::sim::combat::TargetKind) {
        self.calls.push("hover_archive");
    }

    fn area_target_around(&mut self, _archive: crate::sim::combat::TargetKind) -> bool {
        self.calls.push("area_target_around");
        self.area_hit
    }

    fn mission_status(&mut self) -> bool {
        self.status
    }

    fn mark_hovering(&mut self) {
        self.calls.push("mark_hovering");
    }

    fn clear_archive(&mut self) {
        self.calls.push("clear_archive");
    }
}

fn extended_facts(ammo: i32) -> GuardFacts {
    GuardFacts {
        height: 0,
        flight_level: 10,
        team: false,
        nav_com: false,
        weapon: true,
        armed: true,
        ammo,
        type_ammo: 6,
        human: true,
        extended: true,
        airstrike: false,
        loaner: false,
    }
}

const ARCHIVE: crate::sim::combat::TargetKind = crate::sim::combat::TargetKind::Cell(9, 9);

#[test]
fn extended_guard_returns_to_its_archive_and_turns_area_guard() {
    let facts = extended_facts(3);
    let mut host = ExtendedHost {
        archive: Some(ARCHIVE),
        ..Default::default()
    };
    assert_eq!(guard_visit(&facts, &mut host), 1);
    assert_eq!(host.calls, ["assign_archive", "queue_area_guard"]);
}

#[test]
fn a_loaner_aircraft_does_not_take_the_extended_guard_arm() {
    let mut facts = extended_facts(3);
    facts.loaner = true;
    let mut host = ExtendedHost {
        archive: Some(ARCHIVE),
        ..Default::default()
    };
    guard_visit(&facts, &mut host);
    assert!(!host.calls.contains(&"assign_archive"));
}

#[test]
fn empty_extended_area_guard_hovers_until_idle_finds_no_dock() {
    let facts = extended_facts(0);
    let mut host = ExtendedHost {
        archive: Some(ARCHIVE),
        alive: true,
        health: 10,
        ..Default::default()
    };
    assert_eq!(area_guard_visit(&facts, &mut host), 1);
    assert_eq!(
        host.calls,
        ["enter_idle_mode", "mark_hovering", "hover_archive"]
    );
}

#[test]
fn empty_extended_area_guard_stops_hovering_once_idle_heads_for_a_dock() {
    let facts = extended_facts(0);
    let mut host = ExtendedHost {
        archive: Some(ARCHIVE),
        alive: true,
        health: 10,
        enter_idle_dock: true,
        ..Default::default()
    };
    assert_eq!(area_guard_visit(&facts, &mut host), 1);
    assert_eq!(host.calls, ["enter_idle_mode"]);
}

#[test]
fn a_started_area_guard_hover_does_not_repeat_the_idle_check() {
    let facts = extended_facts(0);
    let mut host = ExtendedHost {
        archive: Some(ARCHIVE),
        alive: true,
        health: 10,
        status: true,
        ..Default::default()
    };
    assert_eq!(area_guard_visit(&facts, &mut host), 1);
    assert_eq!(host.calls, ["hover_archive"]);
}

#[test]
fn extended_area_guard_acquires_around_the_archive_and_attacks() {
    let facts = extended_facts(2);
    let mut host = ExtendedHost {
        archive: Some(ARCHIVE),
        area_hit: true,
        status: true,
        ..Default::default()
    };
    assert_eq!(area_guard_visit(&facts, &mut host), 1);
    assert_eq!(
        host.calls,
        ["area_target_around", "clear_archive", "queue_attack"]
    );
}

#[test]
fn armed_area_guard_refreshes_the_dock_before_hovering() {
    let facts = extended_facts(2);
    let mut host = ExtendedHost {
        archive: Some(ARCHIVE),
        ..Default::default()
    };
    assert_eq!(area_guard_visit(&facts, &mut host), 1);
    assert_eq!(
        host.calls,
        [
            "area_target_around",
            "find_dock",
            "mark_hovering",
            "hover_archive"
        ]
    );
}

#[test]
fn armed_area_guard_keeps_hovering_status_when_a_dock_answers() {
    let facts = extended_facts(2);
    let mut host = ExtendedHost {
        archive: Some(ARCHIVE),
        dock: Some(7),
        ..Default::default()
    };
    assert_eq!(area_guard_visit(&facts, &mut host), 1);
    assert_eq!(
        host.calls,
        ["area_target_around", "find_dock", "hover_archive"]
    );
}
