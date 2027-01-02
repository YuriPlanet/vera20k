//! Single admission policy for the commander's unit orders. Planners still
//! choose legal targets. A diversion retains the launch, never an old click.
use super::*;
use crate::sim::commander_state::{Duty, UnitTask};
use Duty::*;
use super::jobs::{Job, Jobs};

#[derive(Default)]
pub(super) struct Schedule {
    active: BTreeMap<u64, UnitTask>,
    pub(super) beams: BTreeSet<u64>,
    jobs: Jobs,
    wave: BTreeSet<u64>,
    launch: Option<u32>,
    frame: u32,
    context: Option<Duty>,
    log: Option<Vec<String>>,
}

fn temporary(d: Duty) -> bool {
    matches!(
        d,
        Service
            | Evade
            | Defend
            | Intercept
            | Support
            | Reinforce
            | PowerAssembly
            | AirIntercept
            | BerthAvoidance
    )
}

// Only compare competing movement plans. Firing and emergency orders
// have separate admission rules and must not be delayed by a patrol.
fn station(duty: Duty) -> Option<u8> {
    Some(match duty {
        FleetPatrol => 0,
        FleetAdvance => 1,
        AirGuard => 2,
        Escort => 3,
        AirIntercept => 4,
        _ => return None,
    })
}

fn can_interrupt(previous: UnitTask, next: Duty, wave: bool) -> bool {
    if (previous.duty == Crew && matches!(next, Defend | Objective | Engage)) || (previous.duty == Guard && next == Rally) {
        return false;
    }
    // Let the dodge finish before sending the same unit back into the blast.
    if previous.duty == Evade && matches!(next, Defend | Objective) {
        return false;
    }
    // A prediction is not a reason to abandon a passenger, a prepared
    // square or an ally. Actual combat and emergency orders still win.
    if matches!(previous.duty, Crew | PowerAssembly | Reinforce | Recall | Infiltrate)
        && matches!(next, Rally | Guard | Intercept | Assemble | Support)
    {
        return false;
    }
    if matches!(previous.duty, Crew | PowerAssembly | Reinforce)
        && matches!(next, Advance | Escort | AirGuard)
    {
        return false;
    }
    if matches!(previous.duty, Evade | Service | Withdraw | Transport | Defend)
        && matches!(next, Crew | PowerAssembly | Reinforce | Recall)
    {
        return false;
    }
    if previous.duty == next || matches!(next, Withdraw | Evade | Service | Defend) {
        return true;
    }
    if matches!(next, BerthAvoidance | ReturnToPort) {
        return true;
    }
    if let Some(priority) = station(next) {
        if let Some(old) = station(previous.duty) {
            return priority > old;
        }
        return !matches!(
            previous.duty,
            Service
                | Evade
                | Withdraw
                | Transport
                | BerthAvoidance
                | ReturnToPort
                | Engage
                | Defend
                | Support
        );
    }
    // A mechanic, a passenger and an escaping unit must finish their trip
    // before routine planners may redirect them. A fresh attack may supersede
    // a guard post, but a prediction cannot cancel a launch.
    match previous.duty {
        BerthAvoidance => matches!(next, Engage | Transport),
        ReturnToPort => next == Transport,
        Escort => !matches!(next, Rally | Guard | Assemble | Intercept | Advance),
        AirGuard | AirIntercept | FleetAdvance => !matches!(next, Rally | Guard | Assemble),
        Service | Evade | Transport | Withdraw => {
            !matches!(next, Rally | Guard | Intercept | Assemble | Advance | Harvest | Support)
        }
        Support => !matches!(next, Rally | Guard | Intercept),
        Engage => !matches!(next, Rally | Assemble | Guard | Intercept),
        Advance | Assemble if wave || next == Intercept => {
            !matches!(next, Rally | Guard | Intercept)
        }
        Defend => !matches!(next, Rally | Guard | Support | Intercept),
        Intercept => !matches!(next, Rally | Guard),
        _ => true,
    }
}

// Mission ownership survives temporary actions. Only a raid can engage
// locally while reserved. An emergency dodge does not give up the job.
fn compatible(jobs: &Jobs, id: u64, duty: Duty) -> bool {
    match duty {
        Evade => true,
        Service => jobs.accepts(id, Job::Service),
        Engage => jobs.accepts(id, Job::Raid),
        Objective => jobs.accepts(id, Job::Collection),
        _ => jobs.owner(id).is_none(),
    }
}

// Release stale resources before the queue review counts bays and before
// an old service order can renew a ticket. Preserve early planner orders.
pub(super) fn reconcile(jobs: &Jobs, state: &mut ArmyState) {
    state.repair_queue.retain(|&id, (provider, _, _)| {
        compatible(jobs, id, Service) && compatible(jobs, *provider, Service)
    });
    state.tasks.retain(|&id, t| {
        if !compatible(jobs, id, Advance) {
            t.resume_wave = None;
        }
        if compatible(jobs, id, t.duty) {
            return true;
        }
        if t.duty == Service || jobs.owner(id) == Some(Job::Raid) {
            state.orders.remove(&id);
        }
        false
    });
    state.wave.retain(|&id| compatible(jobs, id, Advance));
    state.relief.retain(|&id| compatible(jobs, id, Reinforce));
}

impl Orders<'_> {
    pub(in super::super) fn reserve_patients(&mut self, state: &ArmyState, view: &View) {
        // A patient at the head of the line already has an approach order
        // instead of a queue ticket. Do not let an early alarm steal it.
        for &id in state.repair_queue.keys() {
            self.jobs.claim(id, Job::Service);
        }
        for (&id, t) in &state.tasks {
            if t.duty == Service && view.frame.saturating_sub(t.confirmed) <= 180
                && view.unit(id).is_some_and(|u| u.hp > 0 && !u.in_team
                    && (u.docked || matches!(u.mission, Some(MissionType::Move | MissionType::Enter))))
                && state.orders.get(&id).is_some_and(|o| {
                    matches!(o.kind, ENTER | WITHDRAW)
                        || jet_repair::reserved_bay(o, view.frame).is_some()
                })
            {
                self.jobs.claim(id, Job::Service);
            }
        }
    }
}

impl Schedule {
    #[cfg(all(test, tests_sim_commander))]
    fn start(state: &mut ArmyState, view: &View, log: bool) -> Self {
        let mut orders = Orders::new(view.owner, 0, view.frame);
        orders.reserve_patients(state, view);
        Self::with_jobs(state, view, log, orders.jobs)
    }

    pub(super) fn with_jobs(state: &mut ArmyState, view: &View, log: bool, jobs: Jobs) -> Self {
        state.courses.retain(|&id, plan| {
            view.unit(id).is_some_and(|u| u.hp > 0 && !u.in_team)
                && view.frame.saturating_sub(plan.progress) < 240
        });
        let mut active = std::mem::take(&mut state.tasks);
        let launch = (state.mode == Mode::Advance).then_some(state.mode_frame);
        active.retain(|&id, t| {
            let Some(u) = view.unit(id) else { return false };
            if u.in_team || u.hp <= 0 {
                return false;
            }
            if t.resume_wave != launch {
                t.resume_wave = None;
            }
            let moving = u.mission == Some(MissionType::Move);
            // An unconfirmed assignment expires even if pathfinding never
            // reports arrival. A stale attack mission alone cannot renew it.
            view.frame.saturating_sub(t.confirmed) <= 180
                && match t.duty {
                    Crew => {
                        !u.docked
                            && (u.passengers == 0
                                || state.crew_wait.get(&id).is_some_and(|&since| {
                                    view.frame.saturating_sub(since) < CREW_WAIT_FRAMES
                                })
                                || state.boarding.values().any(|&(to, _)| to == id))
                    }
                    Reinforce | Recall => moving || u.mission == Some(MissionType::AttackMove),
                    PowerAssembly => !u.invulnerable && !u.docked && state.mode != Mode::Retreat,
                    Engage => match state.orders.get(&id) {
                        Some(last) if last.kind == CRUSH_MOVE => intercept::active_crush(u, last, view.frame),
                        _ => u.mission == Some(MissionType::Attack),
                    },
                    Evade => {
                        moving
                            || (view.frame.saturating_sub(t.confirmed) <= 90
                                && u.kind != Kind::Naval
                                && view.contacts().any(|e| {
                                    e.kind == Kind::Air && distance_sq(e.cell, u.cell) <= 144
                                }))
                    }
                    Withdraw | ReturnToPort => moving,
                    // Stop is part of screening a protected berth. Keep the
                    // screen through the idle transition, up to normal expiry.
                    BerthAvoidance => !u.docked && u.mission != Some(MissionType::Enter),
                    FleetPatrol | FleetAdvance | AirGuard | Escort | AirIntercept => {
                        moving || u.mission == Some(MissionType::AttackMove)
                    }
                    Service | Transport => {
                        moving || u.docked || u.mission == Some(MissionType::Enter)
                    }
                    Advance | Assemble => out_with_attack(state, id),
                    Support | Defend | Intercept => {
                        moving || u.mission == Some(MissionType::Attack)
                    }
                    _ => true,
                }
        });
        Self {
            active,
            beams: BTreeSet::new(),
            jobs,
            wave: state.wave.iter().chain(&state.relief).copied().collect(),
            launch,
            frame: view.frame,
            context: None,
            log: log.then(Vec::new),
        }
    }

    pub(super) fn duty_of(&self, id: u64) -> Option<Duty> {
        self.active.get(&id).map(|t| t.duty)
    }

    pub(super) fn context(&mut self, duty: Option<Duty>) -> Option<Duty> {
        std::mem::replace(&mut self.context, duty)
    }

    // Counter-battery fire owns attacks. Only its break-off moves and
    // stop orders protect the stand-off distance from a defended berth.
    fn classify(&self, proposed: Duty) -> Duty {
        match (self.context, proposed) {
            (Some(BerthAvoidance), Engage) => Engage,
            (Some(context), _) => context,
            _ => proposed,
        }
    }

    pub(super) fn patient(&self, id: u64) -> bool {
        self.jobs.owner(id) == Some(Job::Service)
    }

    pub(super) fn protect_patient(&mut self, id: u64) {
        self.jobs.claim(id, Job::Service);
    }

    pub(super) fn collecting(&self, id: u64) -> bool {
        self.jobs.owner(id) == Some(Job::Collection)
    }

    pub(super) fn available_for(&self, id: u64, duty: Duty) -> bool {
        compatible(&self.jobs, id, duty)
    }

    pub(super) fn admit(&mut self, id: u64, proposed: Duty, command: &Command) -> bool {
        self.assign(id, proposed, Some(command))
    }

    fn assign(&mut self, id: u64, proposed: Duty, command: Option<&Command>) -> bool {
        // Holding fire in place is a local combat decision. An arbitrary
        // move to a different objective must still be rejected.
        let next = match (self.classify(proposed), command) {
            (Objective, Some(Command::Stop { .. })) if self.jobs.owner(id) == Some(Job::Raid) => Engage,
            (duty, _) => duty,
        };
        let old = self.active.get(&id).copied();
        let wave = self.launch.is_some() && self.wave.contains(&id);
        // Changing targets releases a temporal victim and loses all progress.
        // Only an explicit escape can break a live beam.
        let accepted = (!self.beams.contains(&id) || matches!(next, Evade | Withdraw | Service))
            && self.available_for(id, next)
            && old.is_none_or(|t| can_interrupt(t, next, wave));
        let resume_wave = if temporary(next) {
            old.and_then(|t| t.resume_wave).or(self.launch.filter(|_| wave))
        } else {
            None
        };
        if let Some(log) = &mut self.log {
            log.push(format!("unit {id} task {:?} -> {next:?} accepted={accepted} resume={resume_wave:?} {command:?}",old.map(|t|t.duty)));
        }
        if accepted {
            let since = old.filter(|t| t.duty == next).map_or(self.frame, |t| t.since);
            self.active
                .insert(id, UnitTask { duty: next, since, confirmed: self.frame, resume_wave });
        }
        accepted
    }

    // A new duty can take ownership of the same engine order. Use the
    // same priority rules even when there is no new click to publish.
    pub(super) fn renew(&mut self, id: u64, duty: Duty) -> bool {
        self.assign(id, duty, None)
    }

    // Once power planning finishes, only slots confirmed on this think
    // belong to an assembly. A cancelled launch must release the wave.
    pub(super) fn finish_assembly(&mut self) {
        self.active.retain(|_, task| task.duty != PowerAssembly || task.confirmed == self.frame);
    }

    pub(super) fn finish(mut self, state: &mut ArmyState, log: &mut Vec<String>) {
        // Once recovery releases a vehicle an old move no longer holds fire.
        self.active.retain(|_, t| t.duty != Service || t.confirmed == self.frame);
        state.tasks = self.active;
        if let Some(events) = self.log {
            log.extend(events);
        }
    }
}

/// Raw orders include Stop, deploy, unload and special mission chains.
/// Production, building controls and superweapon clicks have no mobile actor.
pub(super) fn actor(c: &Command) -> Option<u64> {
    use Command::*;
    Some(match *c {
        Move { entity_id, .. }
        | MoveToObject { entity_id, .. }
        | Stop { entity_id }
        | AttackMove { entity_id, .. }
        | Guard { entity_id, .. }
        | DeployMcv { entity_id }
        | ToggleInfantryDeploy { entity_id }
        | MegaMission { entity_id, .. }
        | Scatter { entity_id }
        | UndeployBuilding { entity_id } => entity_id,
        Attack { attacker_id, .. }
        | PlantC4 { attacker_id, .. }
        | ForceAttackCell { attacker_id, .. } => attacker_id,
        UnloadPassengers { transport_id } => transport_id,
        CaptureBuilding { engineer_id, .. } => engineer_id,
        _ => return None,
    })
}

pub(super) fn duty(state: &ArmyState, id: u64, kind: u8) -> Duty {
    match kind {
        orders::DODGE => Evade,
        WITHDRAW => Withdraw,
        INTERCEPT => Intercept,
        GUARD_AREA | WATCH_MOVE => Guard,
        ATTACK | FIRE_CELL | STRIKE_ATTACK | CRUSH_MOVE => Engage,
        ENTER => Transport,
        CAPTURE | PLANT_C4 | DEPLOY_MCV => Objective,
        TEAM_RELIEF => Reinforce,
        STRIKE_MOVE => Advance,
        MOVE | ATTACK_MOVE if state.mode == Mode::Retreat => Withdraw,
        MOVE | ATTACK_MOVE if out_with_attack(state, id) => Advance,

        _ => Objective,
    }
}

impl Schedule {
    pub(super) fn returning(&self, state: &ArmyState, id: u64) -> bool {
        state.mode == Mode::Advance
            && self.active.get(&id).is_some_and(|t| t.resume_wave == Some(state.mode_frame))
    }
}

pub(super) fn raw(c: &Command) -> Duty {
    match c {
        Command::UnloadPassengers { .. } => Transport,
        Command::Attack { .. } | Command::ForceAttackCell { .. } => Engage,
        Command::Guard { .. } => Guard,
        Command::Scatter { .. } => Evade,
        _ => Objective,
    }
}

// Store remaining navigation turns, not a history of issued clicks. A fresh
// plan is still required each think for legality and changing threat checks.
pub(super) fn follow(
    state: &mut ArmyState,
    unit: &Own,
    duty: Duty,
    goal: (u16, u16),
    frame: u32,
    started: u32,
    mut proposed: Vec<(u16, u16)>,
    safe: impl Fn((u16, u16)) -> bool,
) -> (u16, u16) {
    use crate::sim::commander_state::Course;
    let from = unit.cell;
    proposed.reverse();
    let mut plan = state.courses.remove(&unit.id).filter(|p| {
        p.duty == duty
            && p.goal == goal
            && p.started >= started
            && frame.saturating_sub(p.progress) < 180
    });
    let advance = |legs: &mut Vec<(u16, u16)>| {
        while legs.len() > 1 && legs.last().is_some_and(|&c| distance_sq(from, c) <= 16) {
            legs.pop();
        }
        legs.last().copied().unwrap_or(goal)
    };
    let next = advance(&mut proposed);
    if let Some(p) = &mut plan {
        let len = p.turns.len();
        let old = advance(&mut p.turns);
        let remaining = distance_sq(from, old);
        if len != p.turns.len() || remaining < p.remaining {
            p.progress = frame;
            p.remaining = remaining;
        }
        if safe(old)
            && (old == next
                || !safe(next)
                || (remaining > 16 && !change_course(from, old, next, goal)))
        {
            state.courses.insert(unit.id, plan.unwrap());
            return old;
        }
    }
    state.courses.insert(
        unit.id,
        Course {
            goal,
            duty,
            started: frame,
            turns: proposed,
            progress: frame,
            remaining: distance_sq(from, next),
        },
    );
    next
}

#[cfg(all(test, tests_sim_commander))]
mod tests {
    use super::super::tests::{engineer_at, huts_view};
    use super::*;

    #[test]
    fn a_live_temporal_link_keeps_its_victim_until_escape_or_release() {
        let mut s = Schedule::default();
        s.beams.insert(7);
        let switch = Command::Attack { attacker_id: 7, target_id: 12 };
        assert!(!s.admit(7, Engage, &switch));
        assert!(!s.renew(7, Guard));
        assert!(s.renew(7, Evade));
        assert!(Schedule::default().admit(7, Engage, &switch));
    }

    #[test]
    fn completed_turns_stay_behind_until_danger_or_a_new_trip() {
        let mut state = ArmyState::default();
        let mut u = engineer_at(4, (10, 10));
        let goal = (35, 10);
        let a = (16, 10);
        let b = (24, 10);
        assert_eq!(follow(&mut state, &u, Transport, goal, 10, 0, vec![a, b, goal], |_| true), a);
        u.cell = (14, 10);
        assert_eq!(
            follow(&mut state, &u, Transport, goal, 40, 0, vec![(9, 10), goal], |_| true),
            b
        );
        u.cell = (11, 10);
        assert_eq!(follow(&mut state, &u, Transport, goal, 70, 0, vec![a, goal], |_| true), b);
        assert_eq!(follow(&mut state, &u, Transport, goal, 100, 0, vec![a, goal], |c| c != b), a);
        assert_eq!(
            follow(&mut state, &u, ReturnToPort, goal, 130, 120, vec![b, goal], |_| true),
            b
        );
        // The water route ends short of the ramp. Start the land leg immediately.
        assert_eq!(follow(&mut state, &u, ReturnToPort, goal, 190, 160, vec![b], |_| true), b);
        u.cell = b;
        assert_eq!(
            follow(&mut state, &u, ReturnToPort, goal, 220, 160, vec![goal], |_| true),
            goal
        );
    }

    #[test]
    fn cancelled_assembly_releases_only_unconfirmed_slots() {
        let mut s = Schedule::default();
        assert!(s.renew(1, PowerAssembly));
        assert!(s.renew(2, PowerAssembly));
        s.frame += 30;
        assert!(s.renew(1, PowerAssembly));
        s.finish_assembly();
        assert!(!s.renew(1, Rally));
        assert!(s.renew(2, Rally));
    }

    #[test]
    fn a_new_intercept_can_take_over_the_same_patrol_waypoint() {
        let mut schedule = Schedule::default();
        assert!(schedule.renew(9, FleetPatrol));
        schedule.context(Some(AirIntercept));
        assert!(schedule.renew(9, Objective));
        schedule.context(None);
        assert!(!schedule.renew(9, AirGuard));
        assert_eq!(schedule.active[&9].duty, AirIntercept);
    }

    #[test]
    fn stopping_clear_of_a_berth_protects_the_screen_but_not_a_new_victim() {
        let ship = Own {
            kind: Kind::Naval,
            hp: 200,
            mission: Some(MissionType::Guard),
            ..engineer_at(9, (20, 20))
        };
        let mut view = huts_view(130, vec![ship], vec![]);
        let mut state = ArmyState::default();
        state.tasks.insert(
            9,
            UnitTask { duty: BerthAvoidance, since: 100, confirmed: 100, resume_wave: None },
        );
        let mut schedule = Schedule::start(&mut state, &view, false);
        assert!(!schedule.renew(9, FleetAdvance));
        schedule.finish(&mut state, &mut Vec::new());
        let mut expired = state.clone();
        assert!(Schedule::start(&mut state, &view, false).renew(9, Engage));
        view.frame = 281;
        assert!(Schedule::start(&mut expired, &view, false).renew(9, FleetAdvance));
    }

    #[test]
    fn routine_fleet_moves_cannot_cancel_intercepts_or_safety() {
        let permits = |duty, next| {
            can_interrupt(UnitTask { duty, since: 0, confirmed: 0, resume_wave: None }, next, false)
        };
        for duty in [Crew, Reinforce, PowerAssembly, Recall] {
            assert!(!permits(duty, Rally));
            assert!(!permits(duty, Intercept));
            assert_eq!(permits(duty, Defend), duty != Crew);
            assert!(permits(duty, Evade));
            assert!(!permits(Service, duty));
        }
        assert!(!permits(Evade, Defend));
        assert!(!permits(Advance, Intercept));
        assert!(!permits(Escort, Advance));
        assert!(!permits(Defend, Support));
        for (low, high) in [
            (FleetPatrol, AirGuard),
            (FleetAdvance, Escort),
            (AirGuard, AirIntercept),
            (FleetAdvance, BerthAvoidance),
            (FleetPatrol, ReturnToPort),
            (AirIntercept, Engage),
        ] {
            assert!(permits(low, high));
            assert!(!permits(high, low));
            assert!(permits(high, Evade));
        }
    }

    #[test]
    fn diversion_holds_the_launch_until_release_but_never_a_new_wave() {
        for kind in [Kind::Vehicle, Kind::Infantry, Kind::Naval] {
            let u =
                Own { kind, hp: 200, mission: Some(MissionType::Move), ..engineer_at(1, (10, 10)) };
            let view = huts_view(100, vec![u.clone()], vec![]);
            let mut state = ArmyState {
                mode: Mode::Advance,
                mode_frame: 70,
                wave: vec![u.id],
                ..Default::default()
            };
            let mut o = Orders::new(view.owner, 0, 100);
            o.start_tasks(&mut state, &view, true);
            o.attack_move(&mut state, &[&u], (45, 42));
            o.during(Intercept, |o| o.move_to(&mut state, &[&u], (1, 1)));
            assert_eq!(o.groups().len(), 1);
            assert_eq!(state.orders[&1].target, cell_key((45, 42)));
            o.during(Service, |o| o.move_to(&mut state, &[&u], (5, 5)));
            assert!(o.returning(&state, 1));
            o.during(Assemble, |o| o.move_to(&mut state, &[&u], (40, 40)));
            assert_eq!(o.groups().len(), 2);
            let mut log = Vec::new();
            o.finish_tasks(&mut state, &mut log);
            assert_eq!(state.tasks[&1].resume_wave, Some(70));
            assert!(log.iter().any(|s| s.contains("accepted=false")));
            state.mode_frame = 101;
            let mut v = view;
            v.frame = 130;
            let mut s = Schedule::start(&mut state, &v, false);
            assert!(!s.returning(&state, 1));
            assert!(s.admit(1, Defend, &Command::Stop { entity_id: 1 }));
            v.own.clear();
            s.finish(&mut state, &mut log);
            assert!(Schedule::start(&mut state, &v, false).active.is_empty());
        }
    }

    #[test]
    fn raw_orders_and_mining_cannot_overwrite_emergency_movement() {
        let u = engineer_at(4, (25, 25));
        let v = huts_view(42, vec![u], vec![]);
        let mut state = ArmyState::default();
        let mut o = Orders::new(v.owner, 0, 42);
        o.start_tasks(&mut state, &v, false);
        o.during(Evade, |o| o.push([Command::Stop { entity_id: 4 }]));
        o.harvest(vec![vec![crate::sim::command::CommandEnvelope::new(
            v.owner,
            0,
            Command::Move { entity_id: 4, target_rx: 9, target_ry: 8 },
        )]]);
        assert_eq!(o.groups().len(), 1);
        o.finish_tasks(&mut state, &mut Vec::new());
        assert_eq!(state.tasks[&4].duty, Evade);
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_relief_column_finishes_its_leg_before_a_new_rally_or_a_shifted_detour() {
    use super::tests::{engineer_at, huts_view};
    let mut u = Own {
        kind: Kind::Vehicle,
        hp: 250,
        mission: Some(MissionType::Move),
        ..engineer_at(4, (90, 99))
    };
    let mut s = ArmyState::default();
    for (frame, waypoint) in [(10, (120, 100)), (112, (70, 99))] {
        let v = huts_view(frame, vec![u.clone()], vec![]);
        let mut o = Orders::new(v.owner, 0, frame);
        o.start_tasks(&mut s, &v, false);
        o.team_relief_move(&mut s, &[&u], waypoint, (142, 100));
        if frame == 112 {
            o.during(Rally, |o| o.attack_move(&mut s, &[&u], (20, 20)));
            assert!(o.groups().is_empty());
            o.defend(&mut s, &[&u], (105, 102));
            assert_eq!(o.groups().len(), 1);
        }
        o.finish_tasks(&mut s, &mut vec![]);
        u.cell = (104, 99);
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_confirmed_defense_remains_assigned_without_extra_clicks() {
    use super::tests::{engineer_at, huts_view};
    let u = Own {
        kind: Kind::Vehicle,
        hp: 250,
        mission: Some(MissionType::Move),
        ..engineer_at(4, (90, 99))
    };
    let mut s = ArmyState::default();
    for frame in [10, 100, 190, 280] {
        let v = huts_view(frame, vec![u.clone()], vec![]);
        let mut o = Orders::new(v.owner, 0, frame);
        o.start_tasks(&mut s, &v, false);
        o.defend(&mut s, &[&u], (120, 100));
        o.finish_tasks(&mut s, &mut vec![]);
        assert_eq!(s.tasks[&4].confirmed, frame);
        assert_eq!(s.tasks[&4].since, 10);
        assert_eq!(o.groups().is_empty(), frame != 10);
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn assigned_collector_keeps_the_same_job_when_scheduling_starts() {
    use super::tests::{engineer_at, huts_view};
    let u = engineer_at(4, (90, 99));
    let view = huts_view(10, vec![u.clone()], vec![]);
    let mut orders = Orders::new(view.owner, 0, 10);
    let mut state = ArmyState::default();
    assert!(orders.jobs.claim(u.id, Job::Collection));
    assert!(orders.collecting(u.id));
    orders.start_tasks(&mut state, &view, false);
    assert!(orders.collecting(u.id));
    assert!(orders.available_for(u.id, Objective));
    assert!(!orders.available_for(u.id, Engage));
    assert!(!orders.collecting(5));
}
