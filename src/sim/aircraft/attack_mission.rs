//! `AircraftClass::Mission_Attack @ 0x00417FE0` states 4..10: the release,
//! the follow-up shot, the strafe run and the exit. States 0, 1 and 3 (the
//! fire-location search and the approach) live in `world::aircraft_attack`.
//!
//! Each state is pure over plain facts, so the order of queries, shots,
//! destinations and Scenario draws is native wherever it runs:
//! - states 4..9 name what their visit does: whether it turns to its target
//!   ([`strike_aims`]), the questions it asks (GetFireError, then IsClose if
//!   [`strike_asks_close`]), its effects in order ([`strike_acts`]) and its
//!   writes ([`strike_visit`]). The receiver runs them, where VERA's FireAt
//!   lives (`combat::aircraft_release`);
//! - state 10, [`exit_visit`], asks a host that performs each effect where
//!   the original does, in the world's dispatch.
//!
//! Both run inside the aircraft's own dispatch.
//!
//! A visit returns Mission+0xBC, the mission delay and the `+0x6D2` release
//! latch write. The entry prefixes (`0x00418006`/`0x00418031`/`0x004180A1`/
//! `0x00418BEC`: the latch clear and the pending-ammo consume) run first, in
//! [`enter_attack_state`].
//!
//! Evidence: `tools/spatial_oracle/aircraft_states.py` runs the original
//! 0x00417FE0 for every state, code, class, Ammo, Target, CurleyShuffle and
//! IsClose combination, plus the state-9 delay and state 10 in full;
//! `tests::original_attack_state_rows` replays every combination it covers.
//!
//! The Cell `Scatter_Objects` (`0x00481670`, source = the aircraft's
//! Location, `1, 0, 0`) runs once after state 4's whole burst (`0x004184BD`)
//! and after each shot of states 5..9.

use crate::sim::combat::fire_error::FireError;

#[cfg(all(test, tests_sim_a_b))]
#[path = "approach_range_tests.rs"]
mod approach_range_tests;

#[cfg(all(test, tests_sim_a_b))]
#[path = "attack_mission_tests.rs"]
mod tests;

/// Native Mission_Attack entry prefixes418006/418031/4180A1/418BEC.
/// The readiness latch+6D2 already belongs to MissionLeafState; Ammo+2FC and
/// pending+6C8 have one owner independent of the current mission variant.
pub(crate) fn enter_attack_state(entity: &mut crate::sim::game_entity::GameEntity, state: u8) {
    if matches!(state, 0 | 1 | 3 | 10) && entity.mission_leaf.as_aircraft().is_some() {
        entity.mission_leaf.set_aircraft_action_latch(false);
    }
    if matches!(state, 1 | 3 | 10)
        && let Some(ammo) = entity.ammo_mut()
    {
        ammo.consume_release(state == 10);
    }
}

/// One visit's writes: Mission+0xBC, the returned mission delay and, where
/// the visit writes it, the `+0x6D2` release latch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Visit {
    pub state: u8,
    pub delay: i32,
    pub latch: Option<bool>,
}

impl Visit {
    pub(crate) fn to(state: u8, delay: i32) -> Self {
        Self {
            state,
            delay,
            latch: None,
        }
    }
}

/// The facts a strike visit (states 4..9) reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StrikeFacts {
    /// Mission+0xBC.
    pub state: u8,
    /// Target `+0x2B4` is non-NULL.
    pub target: bool,
    /// Ammo `+0x2FC` as the visit opens; -1 is unlimited. The reads after a
    /// shot are [`StrikeSeen::ammo`].
    pub ammo: i32,
    /// IFlyControl `+0x18` (`0x0041B7F0`): weapon 0 fires a projectile with
    /// `ROT<=1` and no `Inviso=` (`combat_weapon::aircraft_strafes`).
    pub strafe: bool,
    /// IFlyControl `+0x1C` (`0x0041B840`): `Fighter=` (AircraftType `+0xE0E`).
    pub fighter: bool,
    /// `AircraftTypeExt::CurleyShuffle.Get(RulesClass::Instance->CurleyShuffle)`
    /// (the global is Rules `+0x17E1`; Phobos hooks `0x4183C3`, `0x418671`,
    /// `0x418733`, `0x418782` read the type's nullable value first).
    pub curley_shuffle: bool,
    /// Weapon 0's `ROF=` (`+0xB0`) and `Range=` (`+0xB4`, leptons), read
    /// through GetWeapon(0) whatever slot fired.
    pub weapon0_rof: i32,
    pub weapon0_range: i32,
    /// TechnoType `+0x678`, the lepton-per-frame speed from `Speed=`.
    pub speed: i32,
    /// VERA: Fix Original Gameplay Bugs
    /// (`RuleSet::charges_follow_up_aircraft_shot`): state 5's shot charges
    /// its round as state 4's release does. Natively it is free.
    pub charge_follow_up: bool,
}

/// What a strike visit does after its questions, each where the original
/// does it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StrikeAct {
    /// `vt+0x45C Uncloak(0)`.
    Uncloak,
    /// State 4's release (`0x00418403..0x004184BD`): `+0x6C8` pending, then
    /// the burst loop re-reading SelectWeapon's Burst.
    Release,
    /// VERA (Fix Original Gameplay Bugs): state 5's charge, the `+0x6C8`
    /// pending round state 4 sets (`0x0041840E`). It sees whether one was
    /// already pending ([`StrikeSeen::pending`]), which the release before it
    /// charged.
    MarkRelease,
    /// `vt+0x3CC FireAt(Target, SelectWeapon(Target))`, once.
    FireAt,
    /// `CellClass::Scatter_Objects(&Location, 1, 0, 0)` on the target's cell.
    Scatter,
    /// `vt+0x480 Assign_Destination(Target, 1)`.
    AssignTarget,
    /// `0x00418D1D`: `ftol(MissionControl[Mission].Rate * 900)` plus Scenario
    /// `RandomRanged(0, 2)`, the delay [`StrikeSeen::epilogue`].
    Epilogue,
}

/// What a strike visit's questions and acts answered; each field holds its
/// default where the visit did not ask.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct StrikeSeen {
    /// `vt+0x3AC` (`0x006F7780`), asked by [`strike_asks_close`].
    pub close: bool,
    /// [`StrikeAct::MarkRelease`] found a round already pending.
    pub pending: bool,
    /// [`StrikeAct::Epilogue`]'s delay.
    pub epilogue: i32,
    /// Ammo `+0x2FC` as it stands after the acts, which states 4 and 5 read
    /// again (`0x00418506`, `0x00418720`): Fire_At's passenger arm
    /// (Drop_Payload) spends one.
    pub ammo: i32,
}

/// `0x00418BC5`: a refused strafe shot polls next frame; at Ammo 0 the run
/// ends and the latch clears.
fn strafe_poll(facts: &StrikeFacts) -> Visit {
    if facts.ammo == 0 {
        Visit {
            state: 10,
            delay: 1,
            latch: Some(false),
        }
    } else {
        Visit::to(facts.state, 1)
    }
}

/// The Target test each strike state (4..9) opens with: no Target leaves for
/// state 10, and state 4 (`0x004182A3`) also leaves on Ammo 0.
pub(crate) fn strike_leaves(state: u8, target: bool, ammo: i32) -> bool {
    !target || (state == 4 && ammo == 0)
}

/// Whether the visit first turns to its target, PrimaryFacing `+0x388` and
/// SecondaryFacing `+0x3A0` Set(DirTo(Target)): state 5 always, state 4
/// unless it strafes (`0x004182D3..0x0041830C`: a strafer does not turn to
/// aim).
pub(crate) fn strike_aims(facts: &StrikeFacts) -> bool {
    facts.state == 5 || (facts.state == 4 && !facts.strafe)
}

/// Whether the visit asks `vt+0x3AC` (`0x006F7780`, InRange with
/// SelectWeapon's slot) after GetFireError answered `code`: with rounds left,
/// states 4 and 5 on Facing and state 5 on its default arm.
pub(crate) fn strike_asks_close(facts: &StrikeFacts, code: FireError) -> bool {
    use FireError::{Cloaked, Facing, Ok, Rearm};
    facts.ammo != 0
        && match facts.state {
            4 => code == Facing,
            5 => !matches!(code, Ok | Rearm | Cloaked),
            _ => false,
        }
}

/// What the visit does once its questions are answered, in order. The
/// GetFireError switches of states 4..9 are
/// `0x00418D98`/`0x00418DB8`/`0x00418DD0`/`0x00418DE8`/`0x00418E00`/
/// `0x00418E14`: states 4 and 5 act on codes 0, 2, 3 and 9 and take their
/// default arm on 1, 4, 5, 6, 7, 8, 10 and 11; states 6..8 fire on 0, 2 and 9
/// (8 first assigns the Target), state 9 on 0, 2, 8 and 9, and both poll on
/// the rest.
pub(crate) fn strike_acts(facts: &StrikeFacts, code: FireError) -> &'static [StrikeAct] {
    use FireError::{Cloaked, Facing, Ok, Range};
    use StrikeAct::{AssignTarget, Epilogue, FireAt, MarkRelease, Release, Scatter, Uncloak};
    match (facts.state, code) {
        (4, Ok) => &[Release, Scatter],
        // `0x0041834C`.
        (4, Cloaked) => &[Uncloak],
        // `0x004186B6`: no pending ammo, so the shot is free. After
        // state 4 refused (`0x00418544`), an aircraft whose target
        // came into range in the frame between fires here and again
        // on its next pass, two shots on `Ammo=1`. Fixed, a shot
        // with rounds left charges one unless state 4's release
        // already did, and state 1's entry spends it, as after a
        // Fighter's own state-4 shot (`0x004184C2`). An unlimited or
        // empty count (0 or less) has none to charge and plays as
        // the original. A passenger aircraft's Fire_At drops its
        // cargo instead (Drop_Payload spends Ammo itself); its round
        // is charged too, as state 4's release charges it.
        (5, Ok) if charges_follow_up(facts) => &[MarkRelease, FireAt, Scatter, Epilogue],
        (5, Ok) => &[FireAt, Scatter, Epilogue],
        // `0x00418634`: a strafer waits 45 frames, with no epilogue.
        (5, Facing) if facts.strafe && facts.ammo != 0 => &[],
        // `0x00418623`.
        (5, Cloaked) => &[Uncloak, Epilogue],
        (5, _) => &[Epilogue],
        // The strafe run: one bomb each, flying on through the target.
        (6..=8, Range) => &[AssignTarget, FireAt, Scatter, AssignTarget],
        (6..=8, Ok | Facing | Cloaked) => &[FireAt, Scatter, AssignTarget],
        // `0x00418B1F`: the last bomb.
        (9, Ok | Facing | Range | Cloaked) => &[FireAt, Scatter],
        _ => &[],
    }
}

/// VERA (Fix Original Gameplay Bugs): state 5's shot has a round to charge.
fn charges_follow_up(facts: &StrikeFacts) -> bool {
    facts.charge_follow_up && facts.ammo > 0
}

/// The writes of states 4..9 (`0x004182A3`, `0x0041858C`, `0x0041879D`,
/// `0x004188AC`, `0x004189BB`, `0x00418ACA`) with a Target: where the visit
/// goes after GetFireError's `code` and what its questions and
/// [`strike_acts`] answered.
pub(crate) fn strike_visit(facts: &StrikeFacts, code: FireError, seen: &StrikeSeen) -> Visit {
    use FireError::{Cloaked, Facing, Ok, Range, Rearm};
    let shuffle = if facts.curley_shuffle { 1 } else { 4 };
    match (facts.state, code) {
        // `0x004184C2`: the suffix after the burst.
        (4, Ok) if facts.strafe => Visit {
            state: 6,
            delay: facts.weapon0_rof,
            latch: Some(true),
        },
        (4, Ok) if facts.fighter => Visit {
            state: if seen.ammo > 0 { 1 } else { 10 },
            delay: facts.weapon0_rof,
            latch: Some(true),
        },
        (4, Ok) => Visit::to(5, 1),
        (4, Rearm | Cloaked) => Visit::to(4, 1),
        // `0x00418368` (Facing) and `0x00418544`.
        (4, _) if facts.ammo == 0 => Visit::to(10, 1),
        (4, Facing) => {
            let state = if !seen.close || facts.strafe {
                1
            } else if facts.fighter || !facts.curley_shuffle {
                4
            } else {
                1
            };
            Visit::to(state, if facts.strafe { 45 } else { 1 })
        }
        (4, _) => Visit::to(if facts.strafe { 4 } else { 5 }, 1),
        // The follow-up shot of an aircraft that does not strafe.
        (5, Ok) => {
            let state = if seen.ammo == 0 {
                10
            } else if charges_follow_up(facts) && !seen.pending {
                1
            } else {
                shuffle
            };
            Visit::to(state, seen.epilogue)
        }
        (5, Rearm | Cloaked) => Visit::to(5, seen.epilogue),
        // `0x00418634` (Facing) and `0x0041874E`.
        (5, _) if facts.ammo == 0 => Visit::to(10, seen.epilogue),
        (5, Facing) if facts.strafe => Visit::to(1, 45),
        (5, _) => Visit::to(if seen.close { shuffle } else { 1 }, seen.epilogue),
        (6..=8, Ok | Facing | Range | Cloaked) => Visit::to(facts.state + 1, facts.weapon0_rof),
        // State 3 consumes the pass's ammo.
        (9, Ok | Facing | Range | Cloaked) => {
            Visit::to(3, state9_delay(facts.weapon0_range, facts.speed))
        }
        (6..=9, _) => strafe_poll(facts),
        _ => unreachable!("strike_visit runs states 4..9"),
    }
}

/// `0x00418B8A`: `(Range + 0x400) / Type+0x678`, CDQ and signed IDIV, the
/// sum wrapping. RESIDUAL: a zero speed, or `INT_MIN / -1`, faults the
/// original (`0x00418BB4`); no retail aircraft reaches it, and VERA returns
/// the one-frame delay instead.
pub(crate) fn state9_delay(range: i32, speed: i32) -> i32 {
    range.wrapping_add(0x400).checked_div(speed).unwrap_or(1)
}

/// The facts state 10 reads, after the entry prefix consumed pending ammo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ExitFacts {
    pub ammo: i32,
    pub target: bool,
    /// Techno `+0x3D4` (`GameEntity::is_mission_only`): Aircraft Unlimbo
    /// sets it (`0x004143EB`) for a type that is not Selectable, not Landable
    /// or whose weapon 0 is a Camera, and so do the reinforcement and paradrop
    /// spawners.
    pub leaves_map: bool,
    /// `HouseClass::IsControlledByHuman @ 0x0050B730`.
    pub human: bool,
    /// `+0x294`, a borrowed AirstrikeClass link (Boris' MiGs).
    pub airstrike: bool,
    /// Phobos `AircraftTypeExt::ExtendedAircraftMissions`.
    pub extended: bool,
    /// Team `+0x5D4`: only the archive branch of `0x418CD1` skips team
    /// aircraft; the attack-move branch does not. VERA's stock exit otherwise
    /// also applies after both branches decline.
    pub team: bool,
    /// `+0x3D4` `IsALoaner`: spawned or borrowed aircraft keep the stock exit.
    pub loaner: bool,
    /// Phobos `MegaMissionIsAttackMove() && MegaDestination`.
    pub attack_move_destination: bool,
    /// Phobos `AircraftClass_Mission_Attack_ReturnToSpawnOwner`
    /// (`0x418CF3`): Phobos is active and this aircraft has a `SpawnOwner`.
    pub spawn_owner: bool,
}

/// What state 10 does beyond its own writes.
pub(crate) trait ExitHost {
    /// `vt+0x3C8 Assign_Target(NULL)` (`0x006FCDB0`).
    fn clear_target(&mut self);
    /// `MapClass::PickCellOnEdge` (`0x004AA440`) on the house's own edge
    /// (`0x0050DA80`), then `Assign_Destination(cell, 1)`.
    fn assign_edge_destination(&mut self);
    /// `vt+0x1E8 Queue_Mission(Retreat, 0)`.
    fn retreat(&mut self);
    /// `vt+0x484 Enter_Idle_Mode(0, 1)` (`0x004176F0`).
    fn enter_idle_mode(&mut self);
    /// `AircraftClass +0x6D5` (`IsReturningFromAttackRun`): state 10 clears
    /// it at `0x00418C9B`, and every path after that restores it at
    /// `0x00418CBA` (airstrike retreat) or `0x00418D00` (all idle exits,
    /// including both Phobos `SkipGameCode` hooks that jump there).
    fn set_returning_from_attack_run(&mut self, value: bool);
    /// Phobos `TechnoClass::TryNextPlanningTokenNode` (`0x006385C0`) before
    /// state 10's idle call. True when a node was started.
    fn try_next_planning_node(&mut self) -> bool {
        false
    }
    /// Phobos `AircraftClass_Mission_Attack_ReturnToSpawnOwner`
    /// (`0x418CF3`): sets the SpawnOwner destination and queues Move instead
    /// of the idle/planning exit. True when a SpawnOwner was handled.
    fn return_to_spawn_owner(&mut self) -> bool {
        false
    }
    /// Phobos `0x418CD1` attack-move branch: clear the archive, then
    /// `Queue_Mission(Move, 0)` and aim at `MegaDestination`.
    fn resume_attack_move(&mut self) -> bool {
        false
    }
    /// Phobos `0x418CD1` archive branch: aim at `ArchiveTarget` and
    /// `Queue_Mission(Area_Guard, 0)`.
    fn return_to_archive_guard(&mut self) -> bool {
        false
    }
}

/// State 10 (`0x00418BEC`), after the prefix.
pub(crate) fn exit_visit(facts: &ExitFacts, host: &mut impl ExitHost) -> Visit {
    // `0x418CD1`: only after the Ammo decrement leaves a round and the
    // target is still held does state 10 write Mission+0xBC = 1 and return.
    // With no round left the original takes the 0x418C15 path instead, even
    // with a stale target.
    if facts.ammo != 0 && facts.target {
        return Visit::to(1, 1);
    }
    // Phobos `AircraftClass_Mission_Attack_Exit` (`0x418CD1`): a remaining
    // round resumes the attack-move destination, or a non-team archive turns
    // into Area Guard. The attack-move branch is not gated on `!Team`; only
    // the archive branch is.
    if facts.ammo != 0 && facts.extended && !facts.airstrike && !facts.loaner {
        if facts.attack_move_destination {
            if host.resume_attack_move() {
                return Visit::to(10, 1);
            }
        } else if !facts.team && host.return_to_archive_guard() {
            return Visit::to(10, 1);
        }
    }
    // `0x00418C21`: only an empty aircraft of a human house (or one that
    // leaves the map) lets go of its target.
    if facts.ammo == 0 && (facts.leaves_map || facts.human) {
        host.clear_target();
    }
    // `0x00418C43`.
    host.assign_edge_destination();
    // `0x00418C9B`: state 10 clears Aircraft +0x6D5 before the retreat,
    // Phobos SkipGameCode and idle exits; each restores it at `0x00418CBA`
    // or `0x00418D00`.
    host.set_returning_from_attack_run(false);
    if facts.airstrike && facts.ammo > 0 {
        host.retreat();
        host.set_returning_from_attack_run(true);
        return Visit {
            state: 10,
            delay: 1,
            latch: Some(false),
        };
    }
    // Phobos `0x418CF3` ReturnToSpawnOwner / PlanningFix: a spawned
    // aircraft returns to its SpawnOwner; otherwise with rounds left a
    // planning node replaces Enter_Idle_Mode. Both hooks return
    // `SkipGameCode = 0x418D00`, which still restores Aircraft +0x6D5.
    if facts.spawn_owner && host.return_to_spawn_owner() {
        host.set_returning_from_attack_run(true);
        return Visit::to(10, 1);
    }
    if facts.ammo > 0 && host.try_next_planning_node() {
        host.set_returning_from_attack_run(true);
        return Visit::to(10, 1);
    }
    host.enter_idle_mode();
    host.set_returning_from_attack_run(true);
    Visit {
        state: 10,
        delay: 1,
        latch: Some(false),
    }
}
