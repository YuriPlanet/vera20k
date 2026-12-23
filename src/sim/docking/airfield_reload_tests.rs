//! Replays `tools/spatial_oracle/airfield_reload.json`: the original
//! `BuildingClass::Mission_Repair @ 0x0044B780` on a `UnitReload=` airfield,
//! one call per row, through [`reload_visit`].

use super::*;
use serde_json::{Value, json};

fn rows() -> Vec<Value> {
    let oracle: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/airfield_reload.json",
    ))
    .expect("airfield_reload.json");
    oracle["mission_repair"].as_array().unwrap().clone()
}

/// The oracle's contacts; a contact's id is its position plus one.
const CONTACTS: [&str; 4] = ["a", "b", "c", "d"];

fn name(contact: u64) -> &'static str {
    CONTACTS[contact as usize - 1]
}

/// Answers each call from the row and logs it as the oracle logs the native
/// call or read it stands for: `capacity` is a read of `+0xE8`, `release`
/// the three calls it makes.
struct Recorder<'a> {
    input: &'a Value,
    count: usize,
    mission_reads: [usize; 4],
    calls: Vec<String>,
}

impl<'a> Recorder<'a> {
    fn contact_input(&self, contact: u64) -> &'a Value {
        &self.input["contacts"][name(contact)]
    }
}

impl ReloadHost for Recorder<'_> {
    fn capacity(&mut self) -> usize {
        self.calls.push("count".into());
        self.count
    }
    fn contact(&mut self, slot: usize) -> Option<u64> {
        self.calls.push(format!("contact {slot}"));
        let held = self.input["slots"][slot].as_str()?;
        let index = CONTACTS.iter().position(|contact| *contact == held);
        Some(index.unwrap() as u64 + 1)
    }

    fn roger(&mut self, contact: u64, message: RadioMessage) -> bool {
        let code = format!("0x{:02X}", message.code());
        let contact_name = name(contact);
        self.calls.push(format!("transmit {code} {contact_name}"));
        self.contact_input(contact)["answers"][&code].as_i64()
            == Some(i64::from(RadioResponse::Roger.code()))
    }

    fn full_strength(&mut self, contact: u64) -> bool {
        self.calls.push(format!("full_strength {}", name(contact)));
        self.contact_input(contact)["health"].as_i64() == self.input["strength"].as_i64()
    }

    fn mission(&mut self, contact: u64) -> MissionId {
        self.calls.push(format!("mission {}", name(contact)));
        let missions = self.contact_input(contact)["missions"].as_array().unwrap();
        let read = &mut self.mission_reads[contact as usize - 1];
        let answer = missions[(*read).min(missions.len() - 1)].as_i64().unwrap();
        *read += 1;
        MissionId::from_raw(answer as i32)
    }

    fn queue_sleep(&mut self, contact: u64) {
        let sleep = MissionId::from_known(MissionType::Sleep).raw();
        self.calls
            .push(format!("queue_mission {} {sleep} 0", name(contact)));
    }

    fn release(&mut self, contact: u64) {
        let guard = MissionId::from_known(MissionType::Guard).raw();
        let contact = name(contact);
        self.calls.push(format!("enter_idle_mode {contact} 0 1"));
        self.calls.push(format!("assign_mission {contact} {guard}"));
        self.calls.push(format!("vt334 {contact}"));
        let recount = &self.input["recount"];
        if recount["contact"] == contact {
            self.count = recount["count"].as_u64().unwrap() as usize;
        }
    }

    fn queue_guard(&mut self) {
        let guard = MissionId::from_known(MissionType::Guard).raw();
        self.calls.push(format!("queue_mission airfield {guard} 0"));
    }
}

/// Every row: the call log and the returned frames.
#[test]
fn reload_visit_matches_the_original() {
    let rows = rows();
    assert_eq!(rows.len(), 307);
    let mut disagreements = Vec::new();
    for row in &rows {
        let input = &row["input"];
        let bits = input["reload_rate"].as_str().unwrap();
        let reload_rate = f64::from_bits(u64::from_str_radix(&bits[2..], 16).unwrap());
        let mut host = Recorder {
            input,
            count: input["count"].as_u64().unwrap() as usize,
            mission_reads: [0; 4],
            calls: Vec::new(),
        };
        let frames = reload_visit(reload_rate, &mut host);
        let rust = json!({ "ret": frames, "calls": host.calls });
        let native = json!({ "ret": row["ret"], "calls": row["calls"] });
        if rust != native {
            disagreements.push(format!(
                "{}:\n  native {native}\n  rust   {rust}",
                input["name"]
            ));
        }
    }
    assert!(
        disagreements.is_empty(),
        "{} of {} rows disagree:\n{}",
        disagreements.len(),
        rows.len(),
        disagreements.join("\n")
    );
}

/// Retail `[General] ReloadRate=.3`, read through the production reader,
/// is 0.3 scanned as a float and widened (ReadDouble `0x005283D0`), not
/// 0.3's own double: a visit that hands a sleeping contact a round returns
/// 270 frames, as the original's `retail` row does (0.3's double gives 269).
#[test]
fn retail_reload_rate_services_every_270_frames() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_rulesmd_rules() else {
        return;
    };
    assert_eq!(
        rules.general.reload_rate.to_bits(),
        f64::from(0.3_f32).to_bits()
    );

    /// One sleeping contact short of a round.
    struct Reloading;
    impl ReloadHost for Reloading {
        fn capacity(&mut self) -> usize {
            1
        }
        fn contact(&mut self, _slot: usize) -> Option<u64> {
            Some(1)
        }
        fn roger(&mut self, _contact: u64, message: RadioMessage) -> bool {
            matches!(message, RadioMessage::NeedToMove | RadioMessage::Reload)
        }
        fn full_strength(&mut self, _contact: u64) -> bool {
            true
        }
        fn mission(&mut self, _contact: u64) -> MissionId {
            MissionId::from_known(MissionType::Sleep)
        }
        fn queue_sleep(&mut self, _contact: u64) {}
        fn release(&mut self, _contact: u64) {
            panic!("a contact taking a round stays");
        }
        fn queue_guard(&mut self) {
            panic!("a servicing visit queues no Guard");
        }
    }
    assert_eq!(reload_visit(rules.general.reload_rate, &mut Reloading), 270);
}

/// A scripted host for Ares' per-docker visit: each contact keeps its own
/// mission and answers, and the visit's calls are logged.
struct AresDock {
    frame: i32,
    contacts: Vec<Option<u64>>,
    missions: Vec<MissionType>,
    reloads: Vec<bool>,
    timers: DockReloadTimers,
    calls: Vec<String>,
    repair_sends: Vec<(u64, bool)>,
}

impl ReloadHost for AresDock {
    fn capacity(&mut self) -> usize {
        self.contacts.len()
    }

    fn contact(&mut self, slot: usize) -> Option<u64> {
        self.contacts[slot]
    }

    fn roger(&mut self, contact: u64, message: RadioMessage) -> bool {
        self.calls.push(format!("{message:?} {contact}"));
        match message {
            RadioMessage::NeedToMove => true,
            RadioMessage::Reload => self.reloads[contact as usize],
            _ => false,
        }
    }

    fn full_strength(&mut self, _: u64) -> bool {
        true
    }

    fn request_repair(&mut self, contact: u64, separate: bool) -> bool {
        self.repair_sends.push((contact, separate));
        self.roger(contact, RadioMessage::RepairTick)
    }

    fn mission(&mut self, contact: u64) -> MissionId {
        MissionId::from_known(self.missions[contact as usize])
    }

    fn queue_sleep(&mut self, contact: u64) {
        self.calls.push(format!("sleep {contact}"));
        self.missions[contact as usize] = MissionType::Sleep;
    }

    fn release(&mut self, contact: u64) {
        self.calls.push(format!("release {contact}"));
    }

    fn queue_guard(&mut self) {
        self.calls.push("guard".into());
    }
}

impl AresReloadHost for AresDock {
    fn frame(&mut self) -> i32 {
        self.frame
    }

    fn reload_rate(&mut self, contact: u64) -> f64 {
        // 0.1 minutes for contact 0, 0.2 for contact 1: 90 and 180 frames.
        0.1 * (contact + 1) as f64
    }

    fn timers(&mut self) -> &mut DockReloadTimers {
        &mut self.timers
    }
}

/// Ares 10014190 (hook 0x44C844): each docker sleeps on arrival, then
/// reloads on its own type's timer, and the airfield revisits every frame.
#[test]
fn ares_dockers_reload_on_their_own_timers() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let mut dock = AresDock {
        frame: 100,
        contacts: vec![Some(0), Some(1)],
        missions: vec![MissionType::Guard, MissionType::Guard],
        reloads: vec![true, true],
        timers: DockReloadTimers::default(),
        calls: Vec::new(),
        repair_sends: Vec::new(),
    };
    assert_eq!(ares_reload_visit(&mut dock), 1);
    assert_eq!(
        dock.calls,
        [
            "QueryReloaded 0",
            "NeedToMove 0",
            "sleep 0",
            "QueryReloaded 1",
            "NeedToMove 1",
            "sleep 1",
        ]
    );
    // Asleep with a cleared timer, which is not this frame: each timer moves
    // on by its own rate and nothing reloads yet.
    dock.frame = 101;
    dock.calls.clear();
    assert_eq!(ares_reload_visit(&mut dock), 1);
    assert_eq!(dock.timers.get(0), 101 + 90);
    assert_eq!(dock.timers.get(1), 101 + 180);
    // At frame 191 only the first docker is due; a refused RELOAD and
    // REPAIR release it.
    dock.frame = 191;
    dock.reloads[0] = false;
    dock.calls.clear();
    assert_eq!(ares_reload_visit(&mut dock), 1);
    assert_eq!(
        dock.calls,
        [
            "QueryReloaded 0",
            "NeedToMove 0",
            "Reload 0",
            "RepairTick 0",
            "release 0",
            "QueryReloaded 1",
            "NeedToMove 1",
        ]
    );
    assert_eq!(dock.timers.get(0), -1);
}

/// Under Ares + Phobos, `DockReloadTimers` keeps each docked aircraft's own
/// ammo `ReloadRate` while sending `separate = false` on `RepairTick` so the
/// receiver suppresses per-reload repair when `Units.RepairRate` is authored.
#[test]
fn ares_reload_timers_keep_each_dockers_own_rate_and_mark_repair_non_separate() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let mut dock = AresDock {
        frame: 100,
        contacts: vec![Some(0), Some(1)],
        missions: vec![MissionType::Guard, MissionType::Guard],
        reloads: vec![true, true],
        timers: DockReloadTimers::default(),
        calls: Vec::new(),
        repair_sends: Vec::new(),
    };
    assert_eq!(ares_reload_visit(&mut dock), 1);
    dock.frame = 101;
    assert_eq!(ares_reload_visit(&mut dock), 1);
    assert_eq!(dock.timers.get(0), 101 + 90);
    assert_eq!(dock.timers.get(1), 101 + 180);
    dock.frame = 191;
    dock.reloads[0] = false;
    assert_eq!(ares_reload_visit(&mut dock), 1);
    assert_eq!(dock.repair_sends, [(0, false)]);
}

/// The periodic arm of Phobos' `BuildingClass_Mission_Repair_UnitReload`
/// (`0x44C836`): every `max(rate*900, 1)` frames it repairs the grounded,
/// damaged links, sends SeparateRepair REPAIR_TICKs, and a negative rate
/// disables the arm.
struct PeriodicDock {
    rate: Option<f64>,
    frame: i32,
    repaired: Vec<(u64, bool)>,
}

impl ReloadHost for PeriodicDock {
    fn capacity(&mut self) -> usize {
        2
    }

    fn contact(&mut self, slot: usize) -> Option<u64> {
        [Some(2), Some(3)][slot]
    }

    fn roger(&mut self, _contact: u64, message: RadioMessage) -> bool {
        message == RadioMessage::NeedToMove
    }

    fn full_strength(&mut self, _contact: u64) -> bool {
        false
    }

    fn mission(&mut self, _contact: u64) -> MissionId {
        MissionId::from_raw(0)
    }

    fn queue_sleep(&mut self, _contact: u64) {}

    fn release(&mut self, _contact: u64) {
        unreachable!("periodic repairs release nobody");
    }

    fn queue_guard(&mut self) {
        unreachable!("periodic repairs queue no Guard");
    }

    fn custom_repair_rate(&mut self) -> Option<f64> {
        self.rate
    }

    fn current_frame(&mut self) -> i32 {
        self.frame
    }

    fn in_air(&mut self, contact: u64) -> bool {
        contact == 3
    }

    fn request_repair(&mut self, contact: u64, separate: bool) -> bool {
        self.repaired.push((contact, separate));
        true
    }
}

#[test]
fn periodic_unit_repairs_follow_the_custom_rate_and_skip_airborne_links() {
    let mut dock = PeriodicDock {
        rate: Some(0.1),
        frame: 0,
        repaired: Vec::new(),
    };
    periodic_unit_repairs(&mut dock);
    assert_eq!(dock.repaired, [(2, true)]);

    dock.repaired.clear();
    dock.frame = 1;
    assert!(!periodic_unit_repairs(&mut dock));
    assert!(dock.repaired.is_empty());

    dock.frame = 90;
    assert!(periodic_unit_repairs(&mut dock));
    assert_eq!(dock.repaired, [(2, true)]);

    dock.repaired.clear();
    dock.rate = Some(-1.0);
    assert!(!periodic_unit_repairs(&mut dock));
    assert!(dock.repaired.is_empty());

    // The stock visit keeps its native ReloadRate cadence; the periodic arm
    // is scheduled separately from the Repair AI and does not change it.
    dock.rate = Some(0.1);
    dock.frame = 0;
    assert_eq!(reload_visit(0.3, &mut dock), 269);
    dock.frame = 7;
    assert_eq!(reload_visit(0.3, &mut dock), 269);
}

#[test]
fn negative_units_repair_rate_releases_damaged_reloaded_aircraft() {
    struct NegativeRateDock {
        released: Vec<u64>,
        rate: f64,
    }
    impl ReloadHost for NegativeRateDock {
        fn capacity(&mut self) -> usize {
            1
        }
        fn contact(&mut self, slot: usize) -> Option<u64> {
            (slot == 0).then_some(7)
        }
        fn roger(&mut self, _contact: u64, message: RadioMessage) -> bool {
            // Aircraft has full ammo (QueryReloaded = Roger, Reload = Negatory)
            // and is landed on the pad (NeedToMove = Roger).
            matches!(message, RadioMessage::QueryReloaded | RadioMessage::NeedToMove)
        }
        fn full_strength(&mut self, _contact: u64) -> bool {
            false
        }
        fn custom_repair_rate(&mut self) -> Option<f64> {
            Some(self.rate)
        }
        fn request_repair(&mut self, _contact: u64, _separate: bool) -> bool {
            false
        }
        fn mission(&mut self, _contact: u64) -> MissionId {
            MissionId::from_known(MissionType::Sleep)
        }
        fn queue_sleep(&mut self, _contact: u64) {}
        fn release(&mut self, contact: u64) {
            self.released.push(contact);
        }
        fn queue_guard(&mut self) {}
    }

    let mut dock = NegativeRateDock {
        released: Vec::new(),
        rate: -1.0,
    };
    let _ = reload_visit(0.3, &mut dock);
    assert_eq!(
        dock.released,
        [7],
        "damaged reloaded aircraft must release when Units.RepairRate < 0"
    );
}
