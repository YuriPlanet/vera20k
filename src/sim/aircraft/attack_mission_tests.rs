//! Replays `tools/spatial_oracle/aircraft_states.json`: the original
//! Mission_Attack (`0x00417FE0`) visit per state against the pure states.

use super::*;
use crate::map::playfield::PlayfieldBounds;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::ammo::TechnoAmmo;
use crate::sim::mission::MissionType;
use crate::sim::rng::SimRng;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::append_house_base_building_for_test;
use crate::sim::world::edge_cell;
use serde_json::Value;

fn oracle() -> &'static Value {
    crate::test_fixture::json("tools/spatial_oracle/aircraft_states.json")
}

/// Every combination a stored row stands for: the union of its `covers`
/// products, each merged over the row's own input.
fn combinations(row: &Value) -> Vec<serde_json::Map<String, Value>> {
    let mut all = Vec::new();
    for cover in row["covers"].as_array().unwrap() {
        let mut partial = vec![row["input"].as_object().unwrap().clone()];
        for (axis, values) in cover.as_object().unwrap() {
            partial = partial
                .into_iter()
                .flat_map(|base| {
                    values.as_array().unwrap().iter().map(move |value| {
                        let mut next = base.clone();
                        next.insert(axis.clone(), value.clone());
                        next
                    })
                })
                .collect();
        }
        all.extend(partial);
    }
    all
}

/// A field of the combination, else the payload default.
fn field<'a>(
    input: &'a serde_json::Map<String, Value>,
    defaults: &'a Value,
    key: &str,
) -> &'a Value {
    input.get(key).unwrap_or(&defaults[key])
}

fn code(raw: i64) -> Option<FireError> {
    use FireError::*;
    Some(match raw {
        0 => Ok,
        1 => Ammo,
        2 => Facing,
        3 => Rearm,
        4 => Rotating,
        5 => Illegal,
        6 => Cant,
        7 => Moving,
        8 => Range,
        9 => Cloaked,
        10 => Busy,
        11 => MustDeploy,
        // Outside the table: the default arm, which 4, 7, 10 and 11 reach too.
        _ => return None,
    })
}

fn rules(mission: MissionType, rate: f64) -> RuleSet {
    let section = match mission {
        MissionType::Attack => "Attack",
        MissionType::Guard => "Guard",
        other => panic!("no oracle row uses {other:?}"),
    };
    RuleSet::from_ini(&IniFile::from_str(&format!("[{section}]\nRate={rate}\n")))
        .expect("mission control rules")
}

/// What a strike visit asks and does, as a test answers it.
trait StrikeHost {
    fn fire_error(&mut self) -> FireError;
    fn is_close(&mut self) -> bool;
    fn face_target(&mut self);
    /// The pending round and the burst; the Scatter is its own act.
    fn release(&mut self);
    fn mark_release(&mut self) -> bool;
    fn fire_at(&mut self);
    fn scatter(&mut self);
    fn assign_target_destination(&mut self);
    fn uncloak(&mut self);
    fn epilogue(&mut self) -> i32;
    fn ammo(&mut self) -> i32;
}

/// One strike visit as the receiver runs it
/// (`combat::aircraft_release::visit`), over `host`'s answers.
fn strike(facts: &StrikeFacts, host: &mut impl StrikeHost) -> Visit {
    if strike_leaves(facts.state, facts.target, facts.ammo) {
        return Visit::to(10, 1);
    }
    if strike_aims(facts) {
        host.face_target();
    }
    let code = host.fire_error();
    let mut seen = StrikeSeen {
        close: strike_asks_close(facts, code) && host.is_close(),
        ..StrikeSeen::default()
    };
    for act in strike_acts(facts, code) {
        match act {
            StrikeAct::Uncloak => host.uncloak(),
            StrikeAct::Release => host.release(),
            StrikeAct::MarkRelease => seen.pending = host.mark_release(),
            StrikeAct::FireAt => host.fire_at(),
            StrikeAct::Scatter => host.scatter(),
            StrikeAct::AssignTarget => host.assign_target_destination(),
            StrikeAct::Epilogue => seen.epilogue = host.epilogue(),
        }
    }
    seen.ammo = host.ammo();
    strike_visit(facts, code, &seen)
}

/// The strike host the oracle stubs: supplied codes and IsClose, a recorded
/// effect log and the production epilogue on the Scenario stream.
struct Replay<'a> {
    code: FireError,
    is_close: bool,
    burst: i64,
    rules: &'a RuleSet,
    mission: MissionType,
    rng: SimRng,
    events: Vec<&'static str>,
    released: bool,
    /// The row's `+0x6C8` pending byte, which state 5's charge reads.
    pending: bool,
    /// The row's Ammo: the oracle's FireAt stub spends none.
    ammo: i32,
}

impl StrikeHost for Replay<'_> {
    fn fire_error(&mut self) -> FireError {
        self.events.push("fire_error");
        self.code
    }
    fn is_close(&mut self) -> bool {
        self.events.push("is_close");
        self.is_close
    }
    fn face_target(&mut self) {
        self.events.extend(["facing_set", "facing_set"]);
    }
    fn release(&mut self) {
        self.released = true;
        for _ in 0..self.burst.max(0) {
            self.events.push("fire_at");
        }
    }
    fn mark_release(&mut self) -> bool {
        std::mem::replace(&mut self.pending, true)
    }
    fn fire_at(&mut self) {
        self.events.push("fire_at");
    }
    fn scatter(&mut self) {
        self.events.push("scatter");
    }
    fn assign_target_destination(&mut self) {
        self.events.push("assign_dest");
    }
    fn uncloak(&mut self) {
        self.events.push("uncloak");
    }
    fn epilogue(&mut self) -> i32 {
        self.events.push("draw");
        crate::sim::mission::authority::rate_epilogue(self.rules, self.mission, &mut self.rng)
    }
    fn ammo(&mut self) -> i32 {
        self.ammo
    }
}

/// The oracle's calls, less the reads the facts already hold.
fn expected_events(row: &Value) -> Vec<&'static str> {
    row["calls"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|call| {
            let name = call["call"].as_str().or(call["native"].as_str())?;
            Some(match name {
                "fire_error" => "fire_error",
                "is_close" => "is_close",
                "facing_set" => "facing_set",
                "fire_at" => "fire_at",
                "scatter" => "scatter",
                "assign_dest" => "assign_dest",
                "uncloak" => "uncloak",
                "random_ranged" => "draw",
                "select_weapon" | "get_weapon" | "strafe" | "fighter" => return None,
                other => panic!("unexpected strike call {other}"),
            })
        })
        .collect()
}

fn strike_rows(payload: &Value) -> impl Iterator<Item = &Value> {
    ["states", "extras", "epilogue", "state9_delay"]
        .into_iter()
        .flat_map(|family| payload[family].as_array().unwrap())
        .filter(|row| row["input"]["state"].as_u64().unwrap() != 10)
}

/// Replays every stored row and each combination it covers that `admit`
/// takes, with state 5's charge (Fix Original Gameplay Bugs) on or off:
/// Mission+0xBC, the delay, the latch and pending bytes, Ammo, the ordered
/// effects (queries, facings, shots, Scatters, destinations, Uncloak, draws)
/// and the next Scenario draw. Off, each visit is the original's. On, only a
/// state-5 shot (code 0 with a Target) differs: it leaves its round pending,
/// and a visit the original sends to CurleyShuffle's state goes to state 1
/// unless a round was already pending; an Ammo of 0 or less charges nothing.
/// Returns (replayed, skipped, charged).
fn replay_strike_rows(
    charge_follow_up: bool,
    admit: impl Fn(&serde_json::Map<String, Value>, &Value) -> bool,
) -> (usize, usize, usize) {
    let payload = oracle();
    let defaults = &payload["defaults"];
    let (mut replayed, mut skipped, mut charges) = (0, 0, 0);
    for row in strike_rows(&payload) {
        let combos = if row.get("covers").is_some() {
            combinations(row)
        } else {
            vec![row["input"].as_object().unwrap().clone()]
        };
        for input in combos {
            if !admit(&input, defaults) {
                continue;
            }
            let get = |key| field(&input, defaults, key);
            let Some(code) = code(get("code").as_i64().unwrap()) else {
                skipped += 1;
                continue;
            };
            let class = get("class").as_str().unwrap();
            let select = get("select").as_u64().unwrap() as usize;
            let mission = match get("mission").as_i64().unwrap() {
                1 => MissionType::Attack,
                5 => MissionType::Guard,
                other => panic!("mission {other}"),
            };
            let rules = rules(mission, get("rate").as_f64().unwrap());
            let ammo = get("ammo").as_i64().unwrap() as i32;
            let pending_before = get("pending").as_i64().unwrap() != 0;
            let facts = StrikeFacts {
                state: get("state").as_u64().unwrap() as u8,
                target: get("target").as_bool().unwrap(),
                ammo,
                strafe: matches!(class, "strafe" | "strafe_fighter"),
                fighter: matches!(class, "fighter" | "strafe_fighter"),
                curley_shuffle: get("curley").as_i64().unwrap() != 0,
                weapon0_rof: get("rof")[0].as_i64().unwrap() as i32,
                weapon0_range: get("range")[0].as_i64().unwrap() as i32,
                speed: get("speed").as_i64().unwrap() as i32,
                charge_follow_up,
            };
            let mut host = Replay {
                code,
                is_close: get("is_close").as_i64().unwrap() != 0,
                burst: get("burst")[select].as_i64().unwrap(),
                rules: &rules,
                mission,
                rng: SimRng::new(get("seed").as_u64().unwrap()),
                events: Vec::new(),
                released: false,
                pending: pending_before,
                ammo,
            };
            let visit = strike(&facts, &mut host);
            let name = &input["name"];
            let charged = charge_follow_up
                && facts.state == 5
                && facts.target
                && code == FireError::Ok
                && ammo > 0;
            let mut state = row["state"].as_u64().unwrap();
            let mut pending = row["pending"].as_i64().unwrap() != 0;
            if charged {
                charges += 1;
                // The original's own exits: Ammo 0, else CurleyShuffle's.
                assert_eq!(pending, pending_before, "{name}");
                if state != 10 && !pending_before {
                    state = 1;
                }
                pending = true;
            }
            assert_eq!(u64::from(visit.state), state, "{name} {input:?}");
            assert_eq!(
                i64::from(visit.delay),
                row["delay"].as_i64().unwrap(),
                "{name}"
            );
            let latch = visit.latch.unwrap_or(get("latch").as_i64().unwrap() != 0);
            assert_eq!(latch, row["latch"].as_i64().unwrap() != 0, "{name}");
            assert_eq!(host.released || host.pending, pending, "{name}");
            // No strike state writes Ammo.
            assert_eq!(
                row["ammo"].as_i64().unwrap(),
                row["input"]
                    .get("ammo")
                    .unwrap_or(&defaults["ammo"])
                    .as_i64()
                    .unwrap(),
                "{name}"
            );
            assert_eq!(host.events, expected_events(row), "{name} {input:?}");
            assert_eq!(
                u64::from(host.rng.next_u32()),
                row["next_random"].as_u64().unwrap(),
                "{name}"
            );
            replayed += 1;
        }
    }
    (replayed, skipped, charges)
}

/// Every stored row and each combination it covers, as the original plays
/// them: Fix Original Gameplay Bugs off.
#[test]
#[ignore = "slow; CI runs it"]
fn original_attack_state_rows() {
    // Every executed state 4..9 combination (5472), the extras (21), the
    // epilogue (19) and state-9 (40) rows; code -1 alone is not representable.
    assert_eq!(replay_strike_rows(false, |_, _| true), (5552, 456, 0));
}

/// Fix Original Gameplay Bugs over the original's state-5 rows (every class,
/// code, Ammo 1, 0 and -1, Target and CurleyShuffle; the corpus has no
/// pending round there, which
/// [`a_follow_up_shot_charges_its_round_only_when_fixed_and_uncharged`]
/// covers): the native queries, shots, Scatters, delays, latch and Scenario
/// draws stay; only the charge and the next state differ, as
/// [`replay_strike_rows`] says.
#[test]
fn fix_original_bugs_charges_only_the_follow_up_shot() {
    let state5 = |input: &serde_json::Map<String, Value>, defaults: &Value| {
        field(input, defaults, "state").as_u64() == Some(5)
    };
    // 885 state-5 combinations (and 72 with code -1); 14 fire with a
    // positive Ammo and a Target, and charge.
    assert_eq!(replay_strike_rows(true, state5), (885, 72, 14));
}

/// A strike host over one aircraft's real Ammo and pending byte: each visit
/// takes the next scripted GetFireError code, every shot is counted, and the
/// epilogue is a fixed delay.
struct Sortie {
    codes: std::collections::VecDeque<FireError>,
    is_close: bool,
    burst: i32,
    entity: crate::sim::game_entity::GameEntity,
    shots: u32,
}

impl Sortie {
    fn new(ammo: i32, pending: bool, codes: &[FireError]) -> Self {
        let mut entity =
            crate::sim::game_entity::GameEntity::test_default(1, "ORCA", "Americans", 0, 0);
        entity.mission_leaf =
            crate::sim::mission::leaf::MissionLeafState::aircraft_raw_for_test(0, 1);
        let mut rounds = TechnoAmmo::new(1);
        rounds.set_current_for_test(ammo);
        if pending {
            rounds.begin_release();
        }
        entity.install_ammo_for_test(Some(rounds));
        Self {
            codes: codes.iter().copied().collect(),
            is_close: true,
            burst: 1,
            entity,
            shots: 0,
        }
    }
    fn rounds(&mut self) -> &mut TechnoAmmo {
        self.entity.ammo_mut().unwrap()
    }
    fn pending(&mut self) -> bool {
        self.rounds().release_pending()
    }
}

impl StrikeHost for Sortie {
    fn fire_error(&mut self) -> FireError {
        self.codes.pop_front().expect("a scripted code")
    }
    fn is_close(&mut self) -> bool {
        self.is_close
    }
    fn face_target(&mut self) {}
    fn release(&mut self) {
        self.rounds().begin_release();
        self.shots += self.burst as u32;
    }
    fn mark_release(&mut self) -> bool {
        self.rounds().mark_release()
    }
    fn fire_at(&mut self) {
        self.shots += 1;
    }
    fn scatter(&mut self) {}
    fn assign_target_destination(&mut self) {}
    fn uncloak(&mut self) {}
    fn epilogue(&mut self) -> i32 {
        30
    }
    fn ammo(&mut self) -> i32 {
        self.rounds().current()
    }
}

/// A Fighter's facts, as the retail Harrier and Black Eagle read them.
fn fighter_facts(state: u8, ammo: i32, charge_follow_up: bool) -> StrikeFacts {
    StrikeFacts {
        state,
        target: true,
        ammo,
        strafe: false,
        fighter: true,
        curley_shuffle: true,
        weapon0_rof: 10,
        weapon0_range: 6 * 256,
        speed: 14,
        charge_follow_up,
    }
}

/// State 5's shot (`0x004186B6`), fix off and on, a round pending or not,
/// CurleyShuffle on and off, Ammo left, none or unlimited. Off, nothing is
/// charged and CurleyShuffle picks the next state. On, a shot after a release
/// that already charged its round (the `Fighter=no` follow-up) plays as off,
/// and so does an Ammo of 0 or less; any other shot charges its round and
/// goes to state 1, whose entry spends it.
#[test]
fn a_follow_up_shot_charges_its_round_only_when_fixed_and_uncharged() {
    for fix in [false, true] {
        for pending in [false, true] {
            for curley in [false, true] {
                for ammo in [-1, 0, 1, 2] {
                    let mut host = Sortie::new(ammo, pending, &[FireError::Ok]);
                    let mut facts = fighter_facts(5, ammo, fix);
                    facts.fighter = false;
                    facts.curley_shuffle = curley;
                    let visit = strike(&facts, &mut host);
                    let case = format!("fix={fix} pending={pending} curley={curley} ammo={ammo}");
                    assert_eq!(host.shots, 1, "{case}");
                    assert_eq!(visit.delay, 30, "{case}");
                    assert_eq!(visit.latch, None, "{case}");
                    let shuffle = if curley { 1 } else { 4 };
                    let state = if ammo == 0 {
                        10
                    } else if fix && !pending && ammo > 0 {
                        1
                    } else {
                        shuffle
                    };
                    assert_eq!(visit.state, state, "{case}");
                    assert_eq!(host.pending(), pending || (fix && ammo > 0), "{case}");
                    assert_eq!(
                        host.rounds().current(),
                        ammo,
                        "{case}: the visit spends none"
                    );
                }
            }
        }
    }
}

/// The video's log (BV1SKeC6oESm, frames 305499..305542), on a retail
/// Harrier (`Fighter=yes`, `Ammo=1`, CurleyShuffle): state 4 sees its target
/// out of range (RANGE, `0x00418544`) and goes to state 5; one frame later,
/// in range, state 5 fires (`0x004186B6`) and goes to state 1. Natively that
/// shot charged nothing, so the pass after it releases again (state 4,
/// `0x0041840E`) and only that round is spent: two shots on one round. Fixed,
/// state 1's entry spends the first shot's round and the Harrier leaves
/// (state 10). The state-1 and state-3 approach between the passes is
/// `world::aircraft_attack`'s; here the Harrier re-engages while it has Ammo
/// and leaves without (`aircraft_reengage`'s `ammo == 0` test).
#[test]
fn the_double_shot_of_the_video_log_and_its_fix() {
    for fix in [false, true] {
        use FireError::{Ok, Range};
        let mut host = Sortie::new(1, false, &[Range, Ok, Ok]);
        let mut state = 4;
        let mut trail = vec![state];
        while state != 10 {
            state = match state {
                1 => {
                    enter_attack_state(&mut host.entity, 1);
                    if host.rounds().current() == 0 { 10 } else { 4 }
                }
                _ => {
                    let ammo = host.rounds().current();
                    strike(&fighter_facts(state, ammo, fix), &mut host).state
                }
            };
            trail.push(state);
        }
        enter_attack_state(&mut host.entity, 10);
        assert_eq!(host.rounds().current(), 0, "fix={fix}");
        assert!(!host.pending(), "fix={fix}");
        if fix {
            assert_eq!(trail, [4, 5, 1, 10]);
            assert_eq!(host.shots, 1, "one shot, one round");
        } else {
            assert_eq!(trail, [4, 5, 1, 4, 1, 10]);
            assert_eq!(host.shots, 2, "the double shot");
        }
    }
}

/// The state-10 host: the production edge picker over the oracle's map, the
/// rest recorded.
struct ExitReplay {
    edge: i64,
    rng: SimRng,
    bounds: PlayfieldBounds,
    events: Vec<String>,
    resume: bool,
    return_archive: bool,
}

impl ExitHost for ExitReplay {
    fn clear_target(&mut self) {
        self.events.push("set_target(null)".into());
    }
    fn assign_edge_destination(&mut self) {
        let edge = edge_cell::Edge::own_edge(self.edge as u8);
        let (rx, ry) =
            edge_cell::find_paradrop_edge_cell(Some(self.bounds), None, edge, &mut self.rng)
                .expect("an edge cell");
        self.events.push(format!("assign_dest({rx},{ry})"));
    }
    fn retreat(&mut self) {
        self.events.push("queue_mission(4,0)".into());
    }
    fn enter_idle_mode(&mut self) {
        self.events.push("enter_idle(0,1)".into());
    }
    fn set_returning_from_attack_run(&mut self, _value: bool) {}
    fn resume_attack_move(&mut self) -> bool {
        if self.resume {
            self.events.push("continue_mega".into());
        }
        self.resume
    }
    fn return_to_archive_guard(&mut self) -> bool {
        if self.return_archive {
            self.events.push("area_guard".into());
        }
        self.return_archive
    }
}

fn expected_exit_events(row: &Value) -> Vec<String> {
    let mut events = Vec::new();
    let mut cell = None;
    for call in row["calls"].as_array().unwrap() {
        match (call["call"].as_str(), call["native"].as_str()) {
            (_, Some("set_target")) => events.push("set_target(null)".into()),
            (_, Some("pick_edge")) => {
                let ret = &call["ret"];
                cell = Some((ret[0].as_i64().unwrap(), ret[1].as_i64().unwrap()));
            }
            (Some("assign_dest"), _) => {
                let (rx, ry) = cell.take().expect("the edge cell precedes its assignment");
                events.push(format!("assign_dest({rx},{ry})"));
            }
            (Some("queue_mission"), _) => events.push("queue_mission(4,0)".into()),
            (Some("enter_idle"), _) => events.push("enter_idle(0,1)".into()),
            _ => {}
        }
    }
    events
}

/// Phobos `0x418CD1`: a surviving Attack aircraft whose target died resumes
/// its attack-move destination, or turns an ArchiveTarget into Area Guard.
/// Only the archive arm is gated on Team; the attack-move arm is not.
#[test]
fn extended_exit_resumes_attack_move_or_returns_to_the_archive() {
    let base = ExitFacts {
        ammo: 1,
        target: false,
        leaves_map: false,
        human: false,
        airstrike: false,
        extended: true,
        team: false,
        loaner: false,
        attack_move_destination: true,
        spawn_owner: false,
    };
    let bounds = PlayfieldBounds {
        base: 64,
        off_fc: 0,
        off_100: 0,
        off_104: 64,
        off_108: 64,
    };
    let mut move_host = ExitReplay {
        edge: 0,
        rng: SimRng::new(1),
        bounds,
        events: Vec::new(),
        resume: true,
        return_archive: false,
    };
    assert_eq!(exit_visit(&base, &mut move_host).state, 10);
    assert_eq!(move_host.events, ["continue_mega"]);

    let mut archive_host = ExitReplay {
        edge: 0,
        rng: SimRng::new(1),
        bounds,
        events: Vec::new(),
        resume: false,
        return_archive: true,
    };
    let facts = ExitFacts {
        attack_move_destination: false,
        ..base
    };
    assert_eq!(exit_visit(&facts, &mut archive_host).state, 10);
    assert_eq!(archive_host.events, ["area_guard"]);

    // The attack-move arm is not gated on Team: a team aircraft with a
    // destination resumes it.
    let mut team_host = ExitReplay {
        edge: 0,
        rng: SimRng::new(1),
        bounds,
        events: Vec::new(),
        resume: true,
        return_archive: false,
    };
    let facts = ExitFacts { team: true, ..base };
    assert_eq!(exit_visit(&facts, &mut team_host).state, 10);
    assert_eq!(team_host.events, ["continue_mega"]);

    // Only the archive arm is gated on Team, so a team aircraft with no
    // attack-move destination takes the stock exit instead of Area Guard.
    let mut team_archive_host = ExitReplay {
        edge: 0,
        rng: SimRng::new(1),
        bounds,
        events: Vec::new(),
        resume: false,
        return_archive: true,
    };
    let facts = ExitFacts {
        team: true,
        attack_move_destination: false,
        ..base
    };
    assert_eq!(exit_visit(&facts, &mut team_archive_host).state, 10);
    assert!(
        !team_archive_host
            .events
            .iter()
            .any(|event| event == "area_guard")
    );
    assert!(
        team_archive_host
            .events
            .iter()
            .any(|event| event == "enter_idle(0,1)")
    );
}

/// Phobos `0x418CF3` PlanningFix: a remaining round with a planning node
/// starts that node instead of Enter_Idle_Mode. Without a node, the stock idle
/// call still runs.
#[test]
fn a_planning_node_replaces_state_tens_idle() {
    struct PlanningReplay {
        entered_idle: bool,
        started_node: bool,
    }
    impl ExitHost for PlanningReplay {
        fn clear_target(&mut self) {}
        fn assign_edge_destination(&mut self) {}
        fn retreat(&mut self) {}
        fn enter_idle_mode(&mut self) {
            self.entered_idle = true;
        }
        fn set_returning_from_attack_run(&mut self, _value: bool) {}
        fn try_next_planning_node(&mut self) -> bool {
            self.started_node
        }
    }
    let base = ExitFacts {
        ammo: 1,
        target: false,
        leaves_map: false,
        human: false,
        airstrike: false,
        extended: false,
        team: false,
        loaner: false,
        attack_move_destination: false,
        spawn_owner: false,
    };
    let mut node_host = PlanningReplay {
        entered_idle: false,
        started_node: true,
    };
    let visit = exit_visit(&base, &mut node_host);
    assert_eq!(visit.state, 10);
    assert!(node_host.started_node);
    assert!(
        !node_host.entered_idle,
        "PlanningFix replaces the idle call"
    );

    let mut idle_host = PlanningReplay {
        entered_idle: false,
        started_node: false,
    };
    assert_eq!(exit_visit(&base, &mut idle_host).state, 10);
    assert!(idle_host.entered_idle);
}

#[test]
fn spawn_owner_return_replaces_planning_and_idle() {
    struct SpawnReplay {
        returned: bool,
        planning: bool,
        entered_idle: bool,
    }
    impl ExitHost for SpawnReplay {
        fn clear_target(&mut self) {}
        fn assign_edge_destination(&mut self) {}
        fn retreat(&mut self) {}
        fn enter_idle_mode(&mut self) {
            self.entered_idle = true;
        }
        fn set_returning_from_attack_run(&mut self, _value: bool) {}
        fn try_next_planning_node(&mut self) -> bool {
            self.planning = true;
            false
        }
        fn return_to_spawn_owner(&mut self) -> bool {
            self.returned = true;
            true
        }
    }
    let facts = ExitFacts {
        ammo: 1,
        target: false,
        leaves_map: false,
        human: false,
        airstrike: false,
        extended: false,
        team: false,
        loaner: false,
        attack_move_destination: false,
        spawn_owner: true,
    };
    let mut host = SpawnReplay {
        returned: false,
        planning: false,
        entered_idle: false,
    };
    let visit = exit_visit(&facts, &mut host);
    assert_eq!(visit.state, 10);
    assert!(host.returned);
    assert!(!host.planning, "ReturnToSpawnOwner skips PlanningFix");
    assert!(
        !host.entered_idle,
        "ReturnToSpawnOwner skips Enter_Idle_Mode"
    );
}

/// `0x00418C9B` clears Aircraft +0x6D5 before the exit branches and
/// `0x00418CBA` / `0x00418D00` restore it on every path, including Phobos
/// `SkipGameCode = 0x418D00` ReturnToSpawnOwner and PlanningFix exits.
#[test]
fn state_ten_exit_clears_then_restores_returning_from_attack_run() {
    #[derive(Clone, Copy)]
    enum ExitKind {
        Retreat,
        SpawnOwner,
        PlanningNode,
        Idle,
    }
    struct FlagReplay {
        kind: ExitKind,
        flag: bool,
        branch_saw_cleared: bool,
    }
    impl FlagReplay {
        fn branch(&mut self) {
            self.branch_saw_cleared |= !self.flag;
        }
    }
    impl ExitHost for FlagReplay {
        fn clear_target(&mut self) {}
        fn assign_edge_destination(&mut self) {}
        fn retreat(&mut self) {
            self.branch();
        }
        fn enter_idle_mode(&mut self) {
            self.branch();
        }
        fn set_returning_from_attack_run(&mut self, value: bool) {
            self.flag = value;
        }
        fn try_next_planning_node(&mut self) -> bool {
            self.branch();
            matches!(self.kind, ExitKind::PlanningNode)
        }
        fn return_to_spawn_owner(&mut self) -> bool {
            self.branch();
            matches!(self.kind, ExitKind::SpawnOwner)
        }
    }
    let base = ExitFacts {
        ammo: 1,
        target: false,
        leaves_map: false,
        human: false,
        airstrike: false,
        extended: false,
        team: false,
        loaner: false,
        attack_move_destination: false,
        spawn_owner: false,
    };
    for (kind, airstrike, spawn_owner, ammo) in [
        (ExitKind::Retreat, true, false, 1),
        (ExitKind::SpawnOwner, false, true, 0),
        (ExitKind::PlanningNode, false, false, 1),
        (ExitKind::Idle, false, false, 0),
    ] {
        let facts = ExitFacts {
            ammo,
            airstrike,
            spawn_owner,
            ..base
        };
        let mut host = FlagReplay {
            kind,
            // AttackImmediately's 0x6B7600 clears the launch's +0x6D5 first.
            flag: false,
            branch_saw_cleared: false,
        };
        let visit = exit_visit(&facts, &mut host);
        assert_eq!(visit.state, 10);
        assert!(
            host.branch_saw_cleared,
            "state 10 clears +0x6D5 before the exit branch"
        );
        assert!(
            host.flag,
            "every exit branch restores +0x6D5 to true after 0x418C9B"
        );
    }
}

/// State 10 (`0x00418BEC`) with its prefix, over every covered combination
/// and the seeded edge scans: Mission+0xBC, delay, latch, pending, Ammo, the
/// target clear by house kind, the own-edge cell and its Scenario draws, and
/// the exit call.
#[test]
fn original_state10_rows() {
    let payload = oracle();
    let defaults = &payload["defaults"];
    let map = &payload["map"];
    let local = map["local_size"].as_array().unwrap();
    let bounds = PlayfieldBounds {
        base: map["width"].as_i64().unwrap() as i32,
        off_fc: local[0].as_i64().unwrap() as i32,
        off_100: local[1].as_i64().unwrap() as i32,
        off_104: local[2].as_i64().unwrap() as i32,
        off_108: local[3].as_i64().unwrap() as i32,
    };
    let mut replayed = 0;
    for row in ["state10", "state10_seeds"]
        .into_iter()
        .flat_map(|family| payload[family].as_array().unwrap())
    {
        let combos = if row.get("covers").is_some() {
            combinations(row)
        } else {
            vec![row["input"].as_object().unwrap().clone()]
        };
        for input in combos {
            let get = |key| field(&input, defaults, key);
            let name = &input["name"];
            // The prefix: the latch clears, pending ammo is consumed.
            let mut ammo = TechnoAmmo::new(10);
            ammo.set_current_for_test(get("ammo").as_i64().unwrap() as i32);
            if get("pending").as_i64().unwrap() != 0 {
                ammo.begin_release();
            }
            ammo.consume_release(true);
            let mut house = crate::sim::house_state::HouseState::new(
                crate::sim::intern::InternedId::default(),
                0,
                None,
                false,
                0,
                1,
            );
            house.set_is_human_for_test(get("house_1ec").as_i64().unwrap() != 0);
            house.set_player_control_for_test(get("house_1ed").as_i64().unwrap() != 0);
            let facts = ExitFacts {
                ammo: ammo.current(),
                target: get("target").as_bool().unwrap(),
                leaves_map: get("flag_3d4").as_i64().unwrap() != 0,
                human: house.is_controlled_by_human(
                    crate::sim::scenario_session::ScenarioGameMode::from_game_mode(
                        get("game_mode").as_i64().unwrap() as i32,
                    )
                    .stock_rule_policy(None),
                ),
                airstrike: get("airstrike").as_bool().unwrap(),
                extended: false,
                team: false,
                loaner: false,
                attack_move_destination: false,
                spawn_owner: false,
            };
            let mut host = ExitReplay {
                edge: get("edge").as_i64().unwrap(),
                rng: SimRng::new(get("seed").as_u64().unwrap()),
                bounds,
                events: Vec::new(),
                resume: false,
                return_archive: false,
            };
            let visit = exit_visit(&facts, &mut host);
            assert_eq!(
                u64::from(visit.state),
                row["state"].as_u64().unwrap(),
                "{name}"
            );
            assert_eq!(
                i64::from(visit.delay),
                row["delay"].as_i64().unwrap(),
                "{name}"
            );
            // The prefix cleared the latch; the exit writes it again.
            assert_eq!(
                visit.latch.unwrap_or(false),
                row["latch"].as_i64().unwrap() != 0,
                "{name}"
            );
            assert!(!ammo.release_pending());
            assert_eq!(row["pending"].as_i64().unwrap(), 0, "{name}");
            // Ammo is compared as after minus before over a covered group.
            let input_ammo = get("ammo").as_i64().unwrap();
            let row_input_ammo = row["input"]["ammo"].as_i64().unwrap();
            assert_eq!(
                i64::from(ammo.current()) - input_ammo,
                row["ammo"].as_i64().unwrap() - row_input_ammo,
                "{name}"
            );
            assert_eq!(host.events, expected_exit_events(row), "{name} {input:?}");
            assert_eq!(
                u64::from(host.rng.next_u32()),
                row["next_random"].as_u64().unwrap(),
                "{name}"
            );
            replayed += 1;
        }
    }
    assert_eq!(replayed, 3092);
}

/// `0x00418B8A..0x00418BB4`, over the corpus's non-faulting inputs.
#[test]
fn state9_delay_matches_the_original_division() {
    let payload = oracle();
    for row in payload["state9_delay"].as_array().unwrap() {
        let input = &row["input"];
        assert_eq!(
            i64::from(state9_delay(
                input["range"][0].as_i64().unwrap() as i32,
                input["speed"].as_i64().unwrap() as i32,
            )),
            row["delay"].as_i64().unwrap(),
            "{}",
            input["name"]
        );
    }
}

/// State 10 through the production dispatch, airborne: an empty Fighter of
/// a human house lets go of its target (`0x00418C21`), takes a cell on its
/// house's own edge as its destination (`PickCellOnEdge 0x004AA440`, one
/// Scenario draw for North) and enters idle mode in the same visit
/// (`vt+0x484`). With no `Dock=` list, Enter_Idle_Mode leaves that
/// destination (`0x0041796A..0x00417978` skips the dock arm) and commences
/// Guard, or Area Guard for a computer house, which keeps its target. A
/// Harrier-like type with an airfield goes home at once instead:
/// Enter_Idle_Mode replaces the edge cell with its dock
/// (`Assign_Destination(NULL, 1)` at `0x004179B4`, then the dock at
/// `0x004179D7`) once the dock answers HELLO, and commences Enter.
#[test]
fn an_empty_fighter_lets_go_heads_for_its_edge_and_idles() {
    use crate::map::entities::EntityCategory;
    use crate::sim::combat::TargetKind;
    use crate::sim::components::NavTargetRef;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::mission::leaf::MissionLeafState;
    use crate::sim::movement::locomotor::LocomotorState;
    use crate::sim::world::Simulation;

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[AircraftTypes]\n0=ORCA\n1=HARR\n[BuildingTypes]\n0=AIRF\n\
         [ORCA]\nStrength=150\nSpeed=8\nAmmo=1\nFighter=yes\nLandable=yes\nPrimary=Gun\n\
         Locomotor={4A582746-9839-11d1-B709-00A024DDAFD1}\n\
         [HARR]\nStrength=150\nSpeed=8\nAmmo=1\nFighter=yes\nLandable=yes\nPrimary=Gun\n\
         AirportBound=yes\nDock=AIRF\nLocomotor={4A582746-9839-11d1-B709-00A024DDAFD1}\n\
         [AIRF]\nStrength=500\nFoundation=2x2\nHelipad=yes\nUnitReload=yes\n\
         [Gun]\nDamage=10\nROF=20\nRange=6\nProjectile=Shell\nWarhead=WH\n\
         [Shell]\nROT=100\nAG=yes\n\
         [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap();
    let bounds = PlayfieldBounds {
        base: 64,
        off_fc: 1,
        off_100: 4,
        off_104: 62,
        off_108: 50,
    };
    let exit = |plane_type: &str, human: bool, airfield: bool| {
        let mut sim = Simulation::with_seed(0x418C);
        let mut plane = GameEntity::test_default(1, plane_type, "Americans", 40, 40);
        if airfield {
            let mut pad = GameEntity::test_default_of_category(
                2,
                "AIRF",
                "Americans",
                20,
                40,
                EntityCategory::Structure,
            );
            // Construction stamps the type's `Foundation=2x2`.
            pad.seldom
                .type_facts
                .set_foundation_for_test("2x2".to_string().into());
            sim.substrate.entities.insert(pad);
            sim.substrate
                .entities
                .status_mut_for_test(2)
                .unwrap()
                .lifecycle_mut_for_test()
                .set_in_limbo_for_test(false);
        }
        // After `test_default` interned the names.
        sim.interner = crate::sim::intern::test_interner();
        let owner = sim.interner.intern("Americans");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, human, 0, 1,
            ));
        sim.set_playfield_bounds_for_test(Some(bounds));
        if airfield {
            // Find_Docking_Bay walks the house's buildings and its tracked
            // counts, which construction fills.
            append_house_base_building_for_test(&sim.substrate, &mut sim.houses, 2);
            crate::sim::house_tracking::HouseTracking::register_object(
                &mut sim.substrate,
                &mut sim.houses,
                2,
            );
        }
        plane.set_category_for_test(EntityCategory::Aircraft);
        // The RadioClass constructor's one contact slot (`0x0065A764`).
        plane.seldom.radio_contacts.set_capacity(1);
        plane.mission_leaf = MissionLeafState::aircraft_raw_for_test(1, 1);
        plane.install_ammo_for_test(Some(TechnoAmmo::new(1)));
        plane.ammo_mut().unwrap().set_current_for_test(0);
        plane.locomotor = Some(LocomotorState::from_object_type(
            rules.object(plane_type).unwrap(),
            0,
        ));
        // In flight, on the map: a grounded plane takes Enter_Idle_Mode's
        // landed arm, and an unmarked one is not in the air (vt+0x54).
        plane.position.set_exact_z_leptons_for_test(Some(1500));
        let plane_id = plane.stable_id();
        sim.substrate.entities.insert(plane);
        sim.substrate
            .entities
            .mission_mut_for_test(plane_id)
            .unwrap()
            .apply_test_fixture(crate::sim::mission::state::MissionTestFixture {
                current: crate::sim::mission::MissionId::from_raw(1),
                suspended: crate::sim::mission::MissionId::NONE,
                queued: crate::sim::mission::MissionId::NONE,
                movement_bypass_latch: 0,
                handler_state: 10,
                mission_start_frame: 0,
                ai_counter: 0,
                dispatch_timer: crate::sim::mission::MissionDispatchTimer::at_frame(0),
            });
        sim.substrate
            .entities
            .status_mut_for_test(plane_id)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_cell_marked_for_test(true);
        sim.substrate
            .entities
            .attack_target_mut_for_test(plane_id)
            .unwrap()
            .set_for_test(Some(TargetKind::Cell(45, 40)));
        sim.set_logic_order_for_test(vec![1]);
        let mut expected_rng = sim.scenario_rng.clone();
        let edge = edge_cell::find_paradrop_edge_cell(
            Some(bounds),
            None,
            edge_cell::Edge::North,
            &mut expected_rng,
        )
        .unwrap();
        crate::sim::aircraft::dispatch_mission(
            &mut sim,
            plane_id,
            &rules,
            &mut crate::sim::world::ObjectAiCtx::default(),
        );
        assert_eq!(
            sim.scenario_rng.logical_state(),
            expected_rng.logical_state()
        );
        (sim, edge)
    };

    let (sim, edge) = exit("ORCA", true, false);
    let plane = sim.substrate.entities.get(1).unwrap();
    assert!(
        sim.substrate.entities.attack_target_of(1).is_none(),
        "a human house lets go"
    );
    assert_eq!(
        plane.navigation.nav_com(),
        Some(NavTargetRef::cell(edge.0, edge.1))
    );
    assert_eq!(
        sim.substrate.entities.mission(1).unwrap().current().known(),
        Some(MissionType::Guard),
        "no airfield: the idle mode holds station"
    );
    assert_eq!(plane.mission_leaf.as_aircraft().unwrap().action_latch(), 0);

    let (sim, _) = exit("ORCA", false, false);
    assert!(
        sim.substrate.entities.attack_target_of(1).is_some(),
        "a computer house keeps its target"
    );
    assert_eq!(
        sim.substrate.entities.mission(1).unwrap().current().known(),
        Some(MissionType::AreaGuard)
    );

    let (sim, edge) = exit("HARR", true, true);
    let plane = sim.substrate.entities.get(1).unwrap();
    assert_eq!(
        sim.substrate.entities.mission(1).unwrap().current().known(),
        Some(MissionType::Enter)
    );
    assert!(
        plane.seldom.radio_contacts.contains(2),
        "HELLO linked the dock"
    );
    assert_eq!(
        plane.navigation.nav_com(),
        Some(NavTargetRef::Object { id: 2 }),
        "home to the dock, not to the edge {edge:?}"
    );
    let fly = plane.locomotor.as_ref().unwrap().fly_runtime().unwrap();
    let destination = fly.destination();
    assert!(fly.moving());
    assert_eq!(
        (destination.x / 256, destination.y / 256),
        (21, 41),
        "Fly heads for the pad"
    );
}

/// The retail inputs the loop reads, through the production reader:
/// `CurleyShuffle=yes`; the Hornet and the Osprey strafe (weapon 0's
/// projectile has ROT 1 and no Inviso) and wait 76 and 59 frames after their
/// last bomb; the Harrier and the Black Eagle are Fighters that do not. The
/// division is the original's (`state9_delay_matches_the_original_division`);
/// the `Speed=` to `Type+0x678` conversion under 76 and 59 is VERA's reading
/// of `TechnoTypeClass::ReadINI` (`0x0071465F`), not executed.
#[test]
fn retail_attack_loop_inputs() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_rulesmd_rules() else {
        return;
    };
    assert!(rules.general.curley_shuffle);
    for (name, strafe, fighter, delay) in [
        ("HORNET", true, false, Some(76)),
        ("ASW", true, false, Some(59)),
        ("ORCA", false, true, None),
        ("BEAG", false, true, None),
    ] {
        let object = rules.object(name).unwrap_or_else(|| panic!("{name}"));
        assert_eq!(
            crate::sim::combat::combat_weapon::aircraft_strafes(
                &rules,
                object,
                &crate::sim::game_entity::GameEntity::test_default_of_category(
                    1,
                    name,
                    "Americans",
                    20,
                    20,
                    crate::map::entities::EntityCategory::Aircraft,
                ),
            ),
            strafe,
            "{name}"
        );
        assert_eq!(object.fighter, fighter, "{name}");
        if let Some(delay) = delay {
            let weapon = crate::sim::combat::combat_weapon::primary_for_tier(object, 0)
                .and_then(|weapon| rules.weapon(weapon))
                .unwrap();
            assert_eq!(
                state9_delay(
                    weapon.range_leptons,
                    crate::util::fixed_math::ra2_speed_to_leptons_per_frame(object.speed)
                ),
                delay,
                "{name}"
            );
        }
    }
}
