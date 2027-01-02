//! Orders for a single commander turn. Record each accepted order with its
//! recipient and publish one group per destination, preserving input order.

use super::{
    ATTACK, ATTACK_MOVE, ArmyState, CAPTURE, DEPLOY, DEPLOY_MCV, ENTER, FIRE_CELL, GUARD_AREA,
    INTERCEPT, WITHDRAW, LastOrder, MOVE, Own, PLANT_C4, Reach, STRIKE_ATTACK, STRIKE_MOVE, Seen, StructureAvoidance,
    TEAM_RELIEF, WATCH_MOVE, cell_key, decode_cell_key, distance_sq,
};
use crate::rules::mission_data::MissionType;
use crate::sim::combat::TargetKind;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::intern::InternedId;
use std::collections::{BTreeMap, BTreeSet};

use super::lifecycle;
use crate::sim::commander_state::{CRUSH_MOVE, Duty};
type Cell = (u16, u16);

// LastOrder distinguishes a dodge from a march even though both use Move.
pub(super) const DODGE: u8 = 45;

fn idle(unit: &Own, commander_control: bool) -> bool {
    !unit.deployed
        && (matches!(
            unit.mission,
            None | Some(
                MissionType::Guard
                    | MissionType::AreaGuard
                    | MissionType::Sleep
                    | MissionType::Stop
                    | MissionType::None
            )
        ) || (commander_control
            && matches!(unit.mission, Some(MissionType::Rescue | MissionType::Hunt))))
}

/// Infantry and vehicles that drive or walk now, whatever their type.
pub(super) fn on_land(unit: &Own) -> bool {
    matches!(unit.kind, super::Kind::Infantry | super::Kind::Vehicle)
        && !unit.airborne
        && !unit.deployed
        && !unit.deploy_transitioning
}

fn attack_move(entity_id: u64, cell: Cell) -> Command {
    Command::AttackMove {
        entity_id,
        target: None,
        destination: Some(TargetKind::Cell(cell.0, cell.1)),
    }
}

pub(crate) struct Orders<'a> {
    schedule: Option<lifecycle::Schedule>,
    owner: InternedId,
    tick: u64,
    frame: u32,
    commander_control: bool,
    avoid: Option<StructureAvoidance<'a>>,
    pub(super) jobs: super::jobs::Jobs,
    groups: Vec<Vec<CommandEnvelope>>,
    /// Units that hold where they stand this think: deployed infantry with
    /// an enemy in reach. Other orders pass them by.
    hold: BTreeSet<u64>,
    firing: BTreeSet<u64>,
    /// Projected damage from this decision only. Siege, individual fire and
    /// the final group order all need to know which targets are covered.
    assigned_damage: BTreeMap<u64, i64>,
    /// Long-range anti-infantry guns can join a column without
    /// inheriting its explicit attacks on hard targets.
    pub(super) marksmen: BTreeSet<u64>,
    pub(super) soft_targets: BTreeSet<u64>,
    /// Live requests from staged spies. Rebuilt every think, never an order
    /// to walk past a detector on the assumption a missile will hit.
    pub(super) spy_cover: BTreeMap<u64, u64>,
    /// Current posts stay reserved even during a one-cell detour.
    pub(crate) watch: Option<&'a super::spy_watch::Watch>,
}

impl<'a> Orders<'a> {
    pub(crate) fn new(owner: InternedId, tick: u64, frame: u32) -> Self {
        Self {
            schedule: None,
            owner,
            tick,
            frame,
            commander_control: true,
            avoid: None,
            jobs: super::jobs::Jobs::default(),
            groups: Vec::new(),
            hold: BTreeSet::new(),
            firing: BTreeSet::new(),
            assigned_damage: BTreeMap::new(),
            marksmen: BTreeSet::new(),
            soft_targets: BTreeSet::new(),
            spy_cover: BTreeMap::new(),
            watch: None,
        }
    }

    pub(crate) fn start_tasks(&mut self, state:&mut ArmyState, view:&super::View, log:bool) {
        self.schedule = Some(lifecycle::Schedule::with_jobs(
            state, view, log, std::mem::take(&mut self.jobs),
        ));
    }

    pub(crate) fn keep_beams(&mut self, sim: &crate::sim::world::Simulation, view: &super::View) {
        if let Some(s) = &mut self.schedule {
            for u in &view.own {
                if sim.entities().get(u.id).and_then(|e| e.temporal().warp_target())
                    .is_some_and(|id| sim.entities().get(id).is_some_and(|e| e.temporal().is_warped())
                        && sim.entities().health(id).is_some_and(|h| h.current() > 0))
                {
                    s.beams.insert(u.id);
                }
            }
        }
    }

    pub(in super::super) fn reconcile_jobs(&self, state: &mut ArmyState) {
        lifecycle::reconcile(&self.jobs, state);
    }

    pub(super) fn collecting(&self, id: u64) -> bool {
        self.schedule.as_ref().map_or_else(
            || self.jobs.owner(id) == Some(super::jobs::Job::Collection),
            |schedule| schedule.collecting(id),
        )
    }

    pub(super) fn available_for(&self, id: u64, duty: Duty) -> bool {
        self.schedule.as_ref().is_none_or(|s| s.available_for(id, duty))
    }

    pub(crate) fn finish_tasks(&mut self, state:&mut ArmyState, log:&mut Vec<String>) {
        if let Some(schedule)=self.schedule.take(){schedule.finish(state,log);}
    }

    pub(super) fn during<R>(&mut self, duty:Duty, f:impl FnOnce(&mut Self)->R)->R {
        let previous=self.schedule.as_mut().and_then(|s|s.context(Some(duty)));
        let result=f(self);
        if let Some(s)=&mut self.schedule { s.context(previous); }
        result
    }

    pub(super) fn finish_assembly(&mut self) {
        if let Some(s) = &mut self.schedule {
            s.finish_assembly();
        }
    }

    pub(super) fn duty_of(&self, state: &ArmyState, id: u64) -> Option<Duty> {
        self.schedule.as_ref().map_or_else(
            || state.tasks.get(&id).map(|t| t.duty),
            |s| s.duty_of(id),
        )
    }

    pub(super) fn protect_patient(&mut self, id: u64) {
        if let Some(s) = &mut self.schedule {
            s.protect_patient(id);
        }
    }

    pub(super) fn reserve(&mut self, id: u64, duty: Duty) -> bool {
        self.schedule.as_mut().is_none_or(|s| s.renew(id, duty))
    }

    pub(super) fn returning(&self,state:&ArmyState,id:u64)->bool {
        self.schedule.as_ref().is_some_and(|s|s.returning(state,id))
    }

    fn admit(&mut self, id:u64, duty:Duty, command:&Command)->bool {
        if self.marksmen.contains(&id) {
            match command {
                Command::Attack { target_id, .. } if !self.soft_targets.contains(target_id) => return false,
                Command::ForceAttackCell { .. } => return false,
                _ => {}
            }
        }
        self.schedule.as_mut().is_none_or(|s|s.admit(id,duty,command))
    }

    pub(crate) fn harvest(&mut self, groups: Vec<Vec<CommandEnvelope>>) {
        for mut group in groups {
            group.retain(|e|lifecycle::actor(&e.payload).is_none_or(|id|self.admit(id,Duty::Harvest,&e.payload)));
            self.publish(group);
        }
    }

    pub(crate) fn with_commander_control(mut self, enabled: bool) -> Self {
        self.commander_control = enabled;
        self
    }

    pub(crate) fn with_structure_avoidance(mut self, avoid: StructureAvoidance<'a>) -> Self {
        self.avoid = Some(avoid);
        self
    }

    pub(crate) fn groups(&self) -> &[Vec<CommandEnvelope>] {
        &self.groups
    }

    pub(crate) fn into_groups(self) -> Vec<Vec<CommandEnvelope>> {
        self.groups
    }

    pub(crate) fn blocks_ground_cell(&self, cell: Cell, infantry: bool) -> bool {
        self.avoid
            .as_ref()
            .is_some_and(|avoid| avoid.cell_blocks_ground_move(cell, infantry))
    }

    pub(crate) fn snap_rally_cell(&self, cell: Cell, home_reach: Option<Reach>) -> Cell {
        self.avoid
            .as_ref()
            .map_or(cell, |avoid| avoid.snap_rally_cell(cell, home_reach))
    }

    /// The units of `units` that need the order (`kind`, `target`): it is
    /// new to them, or they stand idle away from it.
    /// Reissue the same order if its recipient became idle away from the
    /// destination, or a passive building has distracted it long enough.
    fn repeat(&self, unit: &Own, last: &LastOrder, destination: Option<Cell>) -> bool {
        // A previous attack can still be running when the withdrawal or
        // docking click arrives. A last order is not proof of a live trip.
        if matches!(last.kind, WITHDRAW | ENTER)
            && self.schedule.as_ref().is_some_and(|s| s.patient(unit.id))
            && (unit.mission == Some(MissionType::Attack)
                || last.kind == ENTER && self.frame.saturating_sub(last.frame) >= super::recovery::REVIEW_FRAMES
                    && !matches!(unit.mission, Some(MissionType::Move | MissionType::Enter)))
        {
            return true;
        }
        const PASSIVE_BREAKOUT_COOLDOWN: u32 = 30;
        if idle(unit, self.commander_control)
            && destination.is_none_or(|cell| distance_sq(cell, unit.cell) > 9)
        {
            return true;
        }
        matches!(last.kind, MOVE | ATTACK_MOVE | INTERCEPT)
            && !unit.deployed
            && self.frame.saturating_sub(last.frame) >= PASSIVE_BREAKOUT_COOLDOWN
            && self
                .avoid
                .as_ref()
                .is_some_and(|avoid| avoid.unit_attacking_passive_structure(unit.id))
    }

    pub(super) fn sustain(&mut self, id: u64) {
        if !self.avoid.as_ref().is_some_and(|a| a.unit_attacking_passive_structure(id)) {
            self.firing.insert(id);
        }
    }

    pub(super) fn firing(&self, id: u64) -> bool {
        self.firing.contains(&id)
    }

    pub(super) fn issue(
        &mut self,
        state: &mut ArmyState,
        units: &[&Own],
        kind: u8,
        target: u64,
        destination: Option<Cell>,
        command: impl Fn(u64) -> Command,
    ) -> bool {
        let order = LastOrder {
            kind,
            target,
            frame: self.frame,
        };
        let mut group = Vec::new();
        for &unit in units {
            if unit.docked || self.held(unit.id) {
                continue;
            }
            if matches!(kind, ATTACK | STRIKE_ATTACK) && self.marksmen.contains(&unit.id)
                && !self.soft_targets.contains(&target)
            {
                continue;
            }
            // Deployed infantry near its post remembers the order in place.
            let in_place =
                unit.deployed && destination.is_some_and(|cell| distance_sq(cell, unit.cell) <= 25);
            if !in_place {
                if let Some(last) = state.orders.get(&unit.id)
                    && last.kind == kind
                    && last.target == target
                    && !self.repeat(unit, last, destination)
                {
                    if let Some(s) = &mut self.schedule { s.renew(unit.id, lifecycle::duty(state,unit.id,kind)); }
                    continue;
                }
                let payload=command(unit.id);
                if !self.admit(unit.id, lifecycle::duty(state,unit.id,kind), &payload) { continue; }
                group.push(CommandEnvelope::new(self.owner,self.tick,payload));
            }
            state.orders.insert(unit.id, order);
        }
        self.publish(group)
    }

    fn publish(&mut self, group: Vec<CommandEnvelope>) -> bool {
        if group.is_empty() {
            return false;
        }
        self.groups.push(group);
        true
    }

    pub(super) fn push(&mut self, commands: impl IntoIterator<Item = Command>) {
        let (owner,tick)=(self.owner,self.tick);
        let group = commands
            .into_iter()
            .filter(|c|lifecycle::actor(c).is_none_or(|id|self.admit(id, lifecycle::raw(c), c)))
            .map(|command| CommandEnvelope::new(owner,tick, command))
            .collect();
        self.publish(group);
    }

    fn group_by_snapped_cell<'u>(
        &self,
        units: &[&'u Own],
        cell: Cell,
    ) -> BTreeMap<Cell, Vec<&'u Own>> {
        let mut by_dest: BTreeMap<Cell, Vec<&'u Own>> = BTreeMap::new();
        let Some(avoid) = self.avoid.as_ref() else {
            if !units.is_empty() {
                by_dest.insert(cell, units.to_vec());
            }
            return by_dest;
        };
        for &unit in units {
            if let Some(dest) = avoid.snap_cell_for_unit(unit, cell) {
                by_dest.entry(dest).or_default().push(unit);
            }
        }
        by_dest
    }

    // A moving enemy can cease qualifying as an approach for a single
    // observation. Keep its responders on station through that gap.
    fn covering(&self, state: &ArmyState, unit: &Own) -> bool {
        state.orders.get(&unit.id).is_some_and(|last| {
            last.kind == INTERCEPT && self.frame.saturating_sub(last.frame) < 210
                && !self.repeat(unit, last, Some(decode_cell_key(last.target)))
        })
    }

    pub(super) fn available_for_approach(&self, state: &ArmyState, unit: &Own, cell: Cell) -> bool {
        !self.covering(state, unit) || state.orders.get(&unit.id)
            .is_some_and(|o| distance_sq(decode_cell_key(o.target), cell) <= 64)
    }

    pub(super) fn intercept(&mut self, state: &mut ArmyState, units: &[&Own], cell: Cell) {
        let mut free = Vec::new();
        for &unit in units {
            if unit.docked || self.held(unit.id) {
                continue;
            }
            if let Some(last) = state.orders.get_mut(&unit.id)
                && last.kind == INTERCEPT
                && distance_sq(decode_cell_key(last.target), cell) <= 64
                // A prediction is an area, not a moving waypoint. A guard
                // already covering it need not chase the new center.
                && ((matches!(unit.mission, Some(MissionType::Guard | MissionType::AreaGuard))
                    && distance_sq(unit.cell, cell) <= 5 * 5)
                    || !self.repeat(unit, last, Some(decode_cell_key(last.target))))
            {
                // Renew the assignment, not the engine order. Otherwise
                // a single missed observation after expiry sends the
                // responder back to rally even with the same alarm active.
                last.frame = self.frame;
                if let Some(s) = &mut self.schedule { s.renew(unit.id, Duty::Intercept); }
            } else if !self.covering(state, unit) {
                free.push(unit);
            }
        }
        self.during(Duty::Intercept, |o|o.move_with_kind(state, &free, INTERCEPT, cell));
    }

    /// A confirmed raid needs immediate fire. Keep the same post while
    /// its attackers shuffle between adjacent cells.
    pub(super) fn defend(&mut self, state: &mut ArmyState, units: &[&Own], cell: Cell) {
        let mut free = Vec::new();
        for &u in units {
            if self.held(u.id) || u.docked { continue; }
            if let Some(last) = state.orders.get_mut(&u.id)
                && last.kind == INTERCEPT
                && (distance_sq(decode_cell_key(last.target), cell) <= 36
                    || (distance_sq(u.cell, cell) > 16 * 16
                        && distance_sq(decode_cell_key(last.target), cell) <= 100
                        && distance_sq(u.cell, decode_cell_key(last.target)) > 64))
                && self.frame.saturating_sub(last.frame) < 210
                && !self.repeat(u, last, Some(cell))
            {
                last.frame = self.frame;
                if let Some(s) = &mut self.schedule { s.renew(u.id, Duty::Defend); }
            } else {
                free.push(u);
            }
        }
        self.during(Duty::Defend, |o|o.move_with_kind(state, &free, INTERCEPT, cell));
    }

    pub(super) fn withdraw(&mut self, state: &mut ArmyState, unit: &Own, cell: Cell) {
        self.move_with_kind(state, &[unit], WITHDRAW, cell);
    }

    /// Let a combat unit finish a short leg across changes of routine job.
    /// A forward extension, arrival, idle retry or obstacle escape can proceed.
    pub(super) fn reversing_march(&self, state: &ArmyState, unit: &Own, next: Cell) -> bool {
        state.orders.get(&unit.id).is_some_and(|last| {
            if !matches!(last.kind, MOVE | ATTACK_MOVE | TEAM_RELIEF)
                || self.frame.saturating_sub(last.frame) >= 180
                || unit.mission != Some(MissionType::Move)
            {
                return false;
            }
            let prior = decode_cell_key(last.target);
            let remaining = distance_sq(unit.cell, prior);
            remaining > 9 && distance_sq(prior, next) > remaining + distance_sq(unit.cell, next)
        })
    }

    pub(super) fn in_transit(&self, state: &ArmyState, unit: &Own, next: Cell) -> bool {
        if self.covering(state, unit) {
            return true;
        }
        if matches!(unit.kind, super::Kind::Vehicle | super::Kind::Infantry)
            && state.orders.get(&unit.id).is_some_and(|o| {
                let age = self.frame.saturating_sub(o.frame);
                (o.kind == ATTACK && unit.mission == Some(MissionType::Attack) && age < 180)
                    || (o.kind == INTERCEPT && age < 360
                        && distance_sq(unit.cell, decode_cell_key(o.target)) <= 64)
            })
        {
            return true;
        }
        if !unit.kind.fights() || unit.deployed || unit.deploy_transitioning
            || !matches!(unit.mission, Some(MissionType::Move | MissionType::Attack))
        {
            return false;
        }
        let Some(last) = state.orders.get(&unit.id) else { return false };
        if !matches!(last.kind, MOVE | ATTACK_MOVE | TEAM_RELIEF)
            || self.frame.saturating_sub(last.frame) >= 120
            || self.repeat(unit, last, Some(next))
        {
            return false;
        }
        let prior = decode_cell_key(last.target);
        let remaining = distance_sq(unit.cell, prior);
        if remaining <= 9 {
            return false;
        }
        let shift = distance_sq(prior, next);
        let onward = distance_sq(unit.cell, next);
        // Reject a reversal or a sharp diversion to a different post, even
        // if both goals are on the same side of the current position.
        let dot2 = i64::from(remaining) + i64::from(onward) - i64::from(shift);
        shift <= 9 || dot2 < 0 || (shift >= 100 && dot2 < i64::from(remaining))
    }

    /// The destination of the unit's unfinished leg of this `kind`, if `next`
    /// asks for the same trip. A moving column's center or a snapped cell
    /// shifts a little between thinks. For land units that still confirms the
    /// leg, but only within the arrival radius of its original destination,
    /// so a drifting goal cannot be ignored for long.
    pub(super) fn current_leg(
        &self,
        state: &ArmyState,
        unit: &Own,
        kind: u8,
        next: Cell,
    ) -> Option<Cell> {
        let last = state.orders.get(&unit.id).filter(|last| last.kind == kind)?;
        let prior = decode_cell_key(last.target);
        let land = on_land(unit);
        // Fire met on the way does not end the trip. A passive building
        // does distract from it, and must stay subject to the breakout.
        let under_way = unit.mission == Some(MissionType::Move)
            || (land
                && unit.mission == Some(MissionType::Attack)
                && !self
                    .avoid
                    .as_ref()
                    .is_some_and(|avoid| avoid.unit_attacking_passive_structure(unit.id)));
        let same = prior == next
            || (land
                && distance_sq(prior, next) <= 9
                && self.frame.saturating_sub(last.frame) < 120);
        (under_way
            && same
            && distance_sq(unit.cell, prior) > 9
            && !self.repeat(unit, last, Some(prior)))
        .then_some(prior)
    }

    /// Renew the unit's leg if `next` confirms it: the assignment, not the
    /// engine order.
    fn renew_leg(&mut self, state: &mut ArmyState, unit: &Own, kind: u8, next: Cell) -> bool {
        if self.current_leg(state, unit, kind, next).is_none() {
            return false;
        }
        if let Some(s) = &mut self.schedule
            && !s.renew(unit.id, lifecycle::duty(state, unit.id, kind))
        {
            return true;
        }
        if let Some(last) = state.orders.get_mut(&unit.id) {
            last.frame = self.frame;
        }
        true
    }

    /// A land unit rolling up to its goal need not turn around for a new one
    /// just behind it: it is within the arrival radius of both.
    fn overshoots(&self, state: &ArmyState, unit: &Own, next: Cell) -> bool {
        on_land(unit)
            && unit.mission == Some(MissionType::Move)
            && state.orders.get(&unit.id).is_some_and(|last| {
                let prior = decode_cell_key(last.target);
                let remaining = distance_sq(unit.cell, prior);
                let onward = distance_sq(unit.cell, next);
                last.kind == ATTACK_MOVE
                    && remaining <= 9
                    && onward <= 9
                    && distance_sq(prior, next) > remaining + onward
            })
    }

    /// Whether the unit was recently told to move to where it now stands.
    pub(super) fn settled(&self, state: &ArmyState, unit: &Own) -> bool {
        state.orders.get(&unit.id).is_some_and(|last| {
            last.kind == MOVE
                && self.frame.saturating_sub(last.frame) < 180
                && distance_sq(unit.cell, decode_cell_key(last.target)) <= 4
        })
    }

    pub(super) fn march(&mut self, state: &mut ArmyState, units: &[&Own], next: Cell, steady: bool) {
        if !steady || state.mode == super::Mode::Retreat {
            return self.attack_move(state, units, next);
        }
        let mut moving = Vec::new();
        for &u in units {
            // A long march can outlast the turn guard. Renew only a
            // confirmed leg, never the conflicting destination.
            if !self.firing(u.id) && !self.renew_leg(state, u, ATTACK_MOVE, next)
                && !self.in_transit(state, u, next)
                && !self.overshoots(state, u, next)
            {
                moving.push(u);
            }
        }
        self.attack_move(state, &moving, next);
    }

    /// Noncombat repositioning only. Urgent retreat, repairs and avoidance
    /// use move_to directly, including when they reverse a recent march.
    pub(super) fn reposition(&mut self, state: &mut ArmyState, unit: &Own, next: Cell) {
        if state.mode == super::Mode::Retreat
            || (!self.firing(unit.id) && !self.renew_leg(state, unit, MOVE, next) && !self.in_transit(state, unit, next))
        {
            self.move_to(state, &[unit], next);
        }
    }

    pub(crate) fn attack_move(&mut self, state: &mut ArmyState, units: &[&Own], cell: Cell) {
        self.move_with_kind(state, units, ATTACK_MOVE, cell);
    }

    pub(crate) fn move_to(&mut self, state: &mut ArmyState, units: &[&Own], cell: Cell) {
        self.move_with_kind(state, units, MOVE, cell);
    }

    /// Give the guard mission an explicit local post. A plain stop
    /// leaves the AI free to return to a distant default guard position.
    pub(super) fn park(&mut self, state: &mut ArmyState, unit: &Own, post: Cell) {
        self.issue(state, &[unit], GUARD_AREA, cell_key(post), Some(post), |entity_id| {
            Command::Guard { entity_id, target: Some(TargetKind::Cell(post.0, post.1)) }
        });
    }

    /// Deployment requires the chosen cell, even if an obstruction stopped
    /// the vehicle within the usual three-cell arrival tolerance.
    pub(super) fn move_to_exact(&mut self, state: &mut ArmyState, unit: &Own, cell: Cell) {
        self.move_exact(state, unit, cell, MOVE);
    }

    pub(super) fn crush_move(&mut self, state: &mut ArmyState, unit: &Own, cell: Cell) {
        self.during(Duty::Engage, |o| o.move_exact(state, unit, cell, CRUSH_MOVE));
    }

    pub(super) fn dodge(&mut self, state: &mut ArmyState, unit: &Own, cell: Cell) {
        self.move_exact(state, unit, cell, DODGE);
    }

    fn move_exact(&mut self, state: &mut ArmyState, unit: &Own, cell: Cell, kind: u8) {
        if unit.cell != cell {
            self.issue(state, &[unit], kind, cell_key(cell), None, |entity_id| Command::Move {
                entity_id,
                target_rx: cell.0,
                target_ry: cell.1,
            });
        }
    }

    // Separate from fleet movement so a naval attack does not take a
    // patient back as soon as it crosses the withdrawal threshold.
    pub(super) fn shore_move(&mut self, state: &mut ArmyState, ship: &Own, cell: Cell) {
        self.issue(state, &[ship], super::shore::APPROACH, cell_key(cell), None, |entity_id| {
            Command::Move { entity_id, target_rx: cell.0, target_ry: cell.1 }
        });
    }

    pub(super) fn watch_move(&mut self, state: &mut ArmyState, unit: &Own, cell: Cell) {
        self.move_with_kind(state, &[unit], WATCH_MOVE, cell);
    }

    pub(super) fn strike_move(&mut self, state: &mut ArmyState, units: &[&Own], cell: Cell) {
        self.move_with_kind(state, units, STRIKE_MOVE, cell);
    }

    /// Attack-move `units` toward `waypoint` while tagging them with
    /// `TEAM_RELIEF` keyed by `final_dest` so intermediate route waypoints do
    /// not break relief-squad continuity across thinks.
    pub(super) fn team_relief_move(
        &mut self,
        state: &mut ArmyState,
        units: &[&Own],
        waypoint: Cell,
        final_dest: Cell,
    ) {
        let dest_key = cell_key(final_dest);
        for (step, units) in self.group_by_snapped_cell(units, waypoint) {
            let mut group = Vec::new();
            for unit in units {
                if self.held(unit.id) {
                    continue;
                }
                let already = state.orders.get(&unit.id).is_some_and(|last| {
                    last.kind == TEAM_RELIEF
                        && distance_sq(decode_cell_key(last.target), final_dest) <= 24 * 24
                        && !idle(unit, false)
                        // Relief is planned from the column centroid. A unit
                        // already heading there must not turn back to the
                        // centroid's next bend when reinforcements join.
                        && self.frame.saturating_sub(last.frame) < if self.schedule.is_some()
                            && unit.mission == Some(MissionType::Move) { 360 } else { 90 }
                });
                if already {
                    self.reserve(unit.id, Duty::Reinforce);
                    continue;
                }
                if !self.admit(unit.id,Duty::Reinforce,&attack_move(unit.id,step)) {
                    continue;
                }
                state.orders.insert(
                    unit.id,
                    LastOrder {
                        kind: TEAM_RELIEF,
                        target: dest_key,
                        frame: self.frame,
                    },
                );
                group.push(CommandEnvelope::new(
                    self.owner,
                    self.tick,
                    attack_move(unit.id, step),
                ));
            }
            self.publish(group);
        }
    }

    fn move_with_kind(&mut self, state: &mut ArmyState, units: &[&Own], kind: u8, cell: Cell) {
        if units.is_empty() {
            return;
        }
        let blocked = self
            .avoid
            .as_ref()
            .is_some_and(|avoid| avoid.cell_has_ground_structure(cell));
        let groups = blocked.then(|| self.group_by_snapped_cell(units, cell));
        let mut send = |dest: Cell, group: &[&Own]| {
            self.issue(
                state,
                group,
                kind,
                cell_key(dest),
                Some(dest),
                |entity_id| {
                    if matches!(kind, ATTACK_MOVE | INTERCEPT) {
                        attack_move(entity_id, dest)
                    } else {
                        Command::Move {
                            entity_id,
                            target_rx: dest.0,
                            target_ry: dest.1,
                        }
                    }
                },
            );
        };
        if let Some(groups) = groups {
            for (dest, group) in groups {
                send(dest, &group);
            }
        } else {
            send(cell, units);
        }
    }

    pub(super) fn remaining_hp(&self, enemy: &Seen) -> i64 {
        i64::from(enemy.hp) - self.assigned_damage.get(&enemy.id).copied().unwrap_or(0)
    }

    pub(super) fn needs_fire(&self, enemy: &Seen) -> bool {
        !enemy.invulnerable && self.remaining_hp(enemy) > 0
    }

    pub(super) fn assign_damage(&mut self, enemy: &Seen, damage: i64) {
        if damage > 0 {
            *self.assigned_damage.entry(enemy.id).or_default() += damage;
        }
    }

    pub(crate) fn attack(&mut self, state: &mut ArmyState, units: &[&Own], enemy: &Seen) {
        self.issue_attack(state, units, enemy.id);
    }

    pub(super) fn strike(&mut self, state: &mut ArmyState, units: &[&Own], enemy: &Seen) {
        self.issue_attack_kind(state, units, STRIKE_ATTACK, enemy.id);
    }

    pub(super) fn issue_strike(&mut self, state: &mut ArmyState, units: &[&Own], target: u64) {
        self.issue_attack_kind(state, units, STRIKE_ATTACK, target);
    }

    pub(super) fn issue_attack(&mut self, state: &mut ArmyState, units: &[&Own], target: u64) {
        self.issue_attack_kind(state, units, ATTACK, target);
    }

    fn issue_attack_kind(&mut self, state: &mut ArmyState, units: &[&Own], kind: u8, target: u64) {
        self.issue(state, units, kind, target, None, |attacker_id| {
            Command::Attack {
                attacker_id,
                target_id: target,
            }
        });
    }

    /// `unit` holds where it stands this think.

    pub(super) fn hold(&mut self, unit: u64) {
        self.hold.insert(unit);
    }

    /// Whether `unit` holds where it stands this think.
    pub(in crate::sim::vera_commander) fn held(&self, unit: u64) -> bool {
        self.hold.contains(&unit)
    }

    /// Infantry `unit` deploys to fire its deployed weapon.
    pub(super) fn deploy(&mut self, state: &mut ArmyState, unit: &Own) {
        state.orders.insert(
            unit.id,
            LastOrder {
                kind: DEPLOY,
                target: 0,
                frame: self.frame,
            },
        );
        self.push([Command::ToggleInfantryDeploy { entity_id: unit.id }]);
    }

    /// MCV `unit` deploys into a Construction Yard (throttled per cell so an
    /// active deploy animation is not spammed every think).
    fn deployment(&mut self, state: &mut ArmyState, entity_id: u64, target: u64) -> bool {
        if state.orders.get(&entity_id).is_some_and(|last| {
            last.kind == DEPLOY_MCV
                && last.target == target
                && self.frame.saturating_sub(last.frame) < 90
        }) {
            return false;
        }
        state.orders.insert(
            entity_id,
            LastOrder {
                kind: DEPLOY_MCV,
                target,
                frame: self.frame,
            },
        );
        self.push([Command::DeployMcv { entity_id }]);
        true
    }

    /// Reissue area guard to a watcher who returned to a plain guard mission.
    pub(super) fn guard_area(&mut self, state: &mut ArmyState, unit: &Own, cell: Cell) {
        const STALE_GUARD: u32 = 150;
        if state.orders.get(&unit.id).is_some_and(|last| {
            last.kind == GUARD_AREA && self.frame.saturating_sub(last.frame) > STALE_GUARD
        }) {
            state.orders.remove(&unit.id);
        }
        self.issue(
            state,
            &[unit],
            GUARD_AREA,
            cell_key(cell),
            Some(cell),
            |entity_id| Command::Guard {
                entity_id,
                target: None,
            },
        );
    }

    pub(crate) fn deploy_mcv(&mut self, state: &mut ArmyState, unit: &Own) {
        self.deployment(state, unit.id, cell_key(unit.cell));
    }

    pub(crate) fn capture(&mut self, state: &mut ArmyState, unit: &Own, target: u64) {
        self.issue(state, &[unit], CAPTURE, target, None, |engineer_id| {
            Command::CaptureBuilding {
                engineer_id,
                target_building_id: target,
            }
        });
    }

    pub(crate) fn plant_c4(&mut self, state: &mut ArmyState, unit: &Own, target: u64) -> bool {
        let sent = self.issue(state, &[unit], PLANT_C4, target, None, |attacker_id| {
            Command::PlantC4 {
                attacker_id,
                target_building_id: target,
            }
        });
        self.hold(unit.id);
        sent
    }

    pub(crate) fn toggle_simple_deploy(&mut self, state: &mut ArmyState, unit: &Own) -> bool {
        self.hold(unit.id);
        self.deployment(state, unit.id, unit.id)
    }

    pub(crate) fn launch_super_weapon(&mut self, sw_type_id: InternedId, cell: Cell) {
        self.push([Command::LaunchSuperWeapon {
            sw_type_id,
            target_rx: cell.0,
            target_ry: cell.1,
        }]);
    }

    /// `units` fire on `cell`, as a player's force-fire there, and hold to
    /// it for the rest of this think.
    pub(crate) fn fire_at_cell(&mut self, state: &mut ArmyState, units: &[&Own], cell: Cell) {
        self.issue(
            state,
            units,
            FIRE_CELL,
            cell_key(cell),
            None,
            |attacker_id| Command::ForceAttackCell {
                attacker_id,
                target_rx: cell.0,
                target_ry: cell.1,
            },
        );
        for unit in units {
            self.hold(unit.id);
        }
    }

    /// `units` board `transport`, as a player's click on it.
    pub(crate) fn enter(&mut self, state: &mut ArmyState, units: &[&Own], transport: u64) {
        self.issue(state, units, ENTER, transport, None, |entity_id| {
            Command::clicked_mission(entity_id, MissionType::Enter, TargetKind::Entity(transport))
        });
    }

    pub(super) fn recycle(&mut self, state: &mut ArmyState, unit: &Own, plant: u64) {
        self.issue(state, &[unit], ENTER, plant, None, |id| {
            Command::clicked_mission(id, MissionType::Eaten, TargetKind::Entity(plant))
        });
    }

    pub(crate) fn unload(&mut self, transport: u64) {
        self.push([Command::UnloadPassengers {
            transport_id: transport,
        }]);
    }

    pub(crate) fn rally(&mut self, producers: Vec<u64>, cell: Cell) {
        if producers.is_empty() {
            return;
        }
        let cell = self.avoid.as_ref().map_or(cell, |avoid| {
            if avoid.all_land_producers(&producers) {
                avoid.snap_rally_cell(cell, None)
            } else {
                cell
            }
        });
        self.push([Command::SetRally {
            rx: cell.0,
            ry: cell.1,
            producer_ids: producers,
        }]);
    }
}

#[cfg(all(test, tests_sim_commander))]
mod tests {
    use super::super::tests::engineer_at;
    use super::*;

    #[test]
    fn one_envelope_per_recipient_preserves_selection_order_and_keeps_deployed_units_in_place() {
        let owner = InternedId::default();
        let mut orders = Orders::new(owner, 42, 20);
        let mut state = ArmyState::default();
        let first = engineer_at(9, (5, 5));
        let near = Own {
            deployed: true,
            ..engineer_at(4, (17, 16))
        };
        let docked = Own {
            docked: true,
            ..engineer_at(2, (6, 6))
        };
        let held = engineer_at(7, (7, 7));
        let last = engineer_at(1, (8, 8));
        orders.hold(held.id);
        orders.attack_move(
            &mut state,
            &[&first, &near, &docked, &held, &last],
            (20, 20),
        );
        assert_eq!(state.orders.len(), 3);
        assert_eq!(
            state.orders[&4],
            LastOrder {
                kind: ATTACK_MOVE,
                target: cell_key((20, 20)),
                frame: 20
            }
        );
        let groups = orders.into_groups();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].len(), 2);
        for (envelope, id) in groups[0].iter().zip([9, 1]) {
            assert_eq!(envelope.owner, owner);
            assert_eq!(envelope.execute_tick, 42);
            assert!(
                matches!(envelope.payload, Command::AttackMove {entity_id,target:None,destination:Some(TargetKind::Cell(20,20))} if entity_id == id)
            );
        }
    }

    #[test]
    fn a_repeated_move_reclaims_only_idle_units_outside_the_arrival_radius() {
        for age in [1, 150, 151] {
            for (mission, x, send) in [
                (MissionType::Move, 5, false),
                (MissionType::Guard, 17, false),
                (MissionType::Guard, 16, true),
            ] {
                let mut orders = Orders::new(InternedId::default(), 300, 300);
                let mut state = ArmyState::default();
                let unit = Own {
                    mission: Some(mission),
                    ..engineer_at(1, (x, 20))
                };
                state.orders.insert(
                    1,
                    LastOrder {
                        kind: MOVE,
                        target: cell_key((20, 20)),
                        frame: 300 - age,
                    },
                );
                orders.move_to(&mut state, &[&unit], (20, 20));
                assert_eq!(orders.groups().len(), usize::from(send));
                assert_eq!(state.orders[&1].frame, if send { 300 } else { 300 - age });
            }
        }
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn moving_tanks_ignore_jitter_and_reversal_but_can_retreat() {
    let tank = Own {kind: super::Kind::Vehicle, mission: Some(MissionType::Move),
        ..super::tests::engineer_at(9, (90,70))};
    for (frame, enabled, expected) in [(30,true,0),(120,true,1),(30,false,1)] {
        for dest in [(77,66),(101,72)] {
            let mut state = ArmyState::default();
            state.orders.insert(9,LastOrder{kind: ATTACK_MOVE,target:cell_key((100,72)),frame:0});
            let mut orders = Orders::new(InternedId::default(),0,frame);
            orders.march(&mut state,&[&tank],dest,enabled);
            assert_eq!(orders.groups().len(),expected);
            orders.attack_move(&mut state,&[&tank],(72,60));
            assert_eq!(state.orders[&9].target,cell_key((72,60)));
            orders.move_to(&mut state,&[&tank],(112,75));
            assert_eq!(state.orders[&9].kind,MOVE);
        }
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn routine_role_changes_do_not_reverse_mixed_forces() {
    use super::Kind;
    for kind in [Kind::Infantry, Kind::Vehicle, Kind::Air, Kind::Naval] {
        let mut unit = Own {
            kind, mission: Some(MissionType::Move),
            ..super::tests::engineer_at(9, (40, 92))
        };
        let mut state = ArmyState::default();
        let turn = |frame| Orders::new(InternedId::default(), 0, frame);
        turn(0).march(&mut state, &[&unit], (45, 93), true);
        for frame in [30, 60, 90] {
            let mut orders = turn(frame);
            orders.march(&mut state, &[&unit], (33, 92), true);
            orders.reposition(&mut state, &unit, (36, 81));
            assert!(orders.groups().is_empty());
            assert_eq!(state.orders[&9].frame, 0);
        }
        turn(120).march(&mut state, &[&unit], (33, 92), true);
        assert_eq!(state.orders[&9].target, cell_key((33, 92)));
        unit.mission = Some(MissionType::Guard);
        turn(150).march(&mut state, &[&unit], (45, 93), true);
        assert_eq!(state.orders[&9].frame, 150);
        unit.mission = Some(MissionType::Move);
        turn(180).march(&mut state, &[&unit], (55, 94), true);
        assert_eq!(state.orders[&9].frame, 180);
        turn(210).move_to(&mut state, &[&unit], (25, 92));
        assert_eq!(state.orders[&9].kind, MOVE);
        turn(240).march(&mut state, &[&unit], (55, 94), true);
        assert_eq!(state.orders[&9].kind, MOVE);
        turn(240).attack_move(&mut state, &[&unit], (55, 94));
        assert_eq!(state.orders[&9].frame, 240);
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn an_approach_survives_a_rally_and_a_competing_prediction_but_not_a_raid() {
    for kind in [super::Kind::Vehicle, super::Kind::Infantry, super::Kind::Naval] {
        let mut unit = Own { kind, mission: Some(MissionType::Move),
            ..super::tests::engineer_at(9, (30, 40)) };
        let mut state = ArmyState::default();
        let turn = |frame| Orders::new(InternedId::default(), 0, frame);
        turn(0).intercept(&mut state, &[&unit], (40, 40));
        unit.cell = (39, 40);
        unit.mission = Some(MissionType::AreaGuard);
        let spare = Own { id: 10, ..unit.clone() };
        let responders: Vec<_> = [&unit, &spare].into_iter()
            .filter(|u| turn(60).available_for_approach(&state, u, (20,40))).collect();
        assert_eq!(responders.len(), 1);
        assert_eq!(responders[0].id, spare.id);
        assert!(turn(60).available_for_approach(&state, &unit, (41,40)));
        unit.cell = (35, 40);
        let mut nearby = turn(60);
        nearby.intercept(&mut state, &[&unit], (36, 40));
        assert!(nearby.groups().is_empty());
        assert_eq!(state.orders[&9].target, cell_key((40, 40)));
        unit.cell = (39, 40);
        turn(60).march(&mut state, &[&unit], (20, 40), true);
        turn(120).intercept(&mut state, &[&unit], (20, 40));
        assert_eq!(state.orders[&9].target, cell_key((40,40)));
        turn(270).intercept(&mut state, &[&unit], (20, 40));
        assert_eq!(state.orders[&9].frame, 270);
        unit.mission = Some(MissionType::Move);
        let mut renewed = turn(420);
        renewed.intercept(&mut state, &[&unit], (27, 40));
        assert!(renewed.groups().is_empty());
        turn(450).march(&mut state, &[&unit], (50, 40), true);
        assert_eq!(state.orders[&9].frame, 420);
        turn(480).attack_move(&mut state, &[&unit], (50, 40));
        assert_eq!(state.orders[&9].kind, ATTACK_MOVE);
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn defenders_finish_a_fight_before_returning_to_rally() {
    for kind in [super::Kind::Vehicle, super::Kind::Infantry] {
        let mut unit = Own { kind, mission: Some(MissionType::Move),
            ..super::tests::engineer_at(9, (30, 40)) };
        let mut state = ArmyState::default();
        let turn = |frame| Orders::new(InternedId::default(), 0, frame);
        turn(0).defend(&mut state, &[&unit], (40, 40));
        unit.cell = (39, 40);
        let mut next = turn(30);
        next.defend(&mut state, &[&unit], (44, 40));
        assert!(next.groups().is_empty());
        unit.mission = Some(MissionType::AreaGuard);
        next.defend(&mut state, &[&unit], (44, 40));
        assert!(!next.groups().is_empty());
        turn(60).issue_attack(&mut state, &[&unit], 501);
        unit.mission = Some(MissionType::Attack);
        let mut rally = turn(90);
        rally.march(&mut state, &[&unit], (10, 40), true);
        assert!(rally.groups().is_empty());
        unit.mission = Some(MissionType::AreaGuard);
        turn(120).march(&mut state, &[&unit], (10, 40), true);
        assert_eq!(state.orders[&unit.id].kind, ATTACK_MOVE);
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_reconfirmed_march_ignores_one_reverse_order_but_can_change_course() {
    let u = Own { kind: super::Kind::Vehicle, mission: Some(MissionType::Move),
        ..super::tests::engineer_at(9, (30, 40)) };
    let mut state = ArmyState::default();
    let turn = |frame| Orders::new(InternedId::default(), 0, frame);
    for t in (0..=300).step_by(30) {
        turn(t).march(&mut state, &[&u], (50, 40), true);
    }
    assert!(turn(330).reversing_march(&state, &u, (10, 40)));
    assert!(!turn(330).reversing_march(&state, &u, (55, 42)));
    assert!(!turn(500).reversing_march(&state, &u, (10, 40)));
    turn(330).march(&mut state, &[&u], (10, 40), true);
    assert_eq!(state.orders[&9].target, cell_key((50,40)));
    turn(420).march(&mut state, &[&u], (10, 40), true);
    assert_eq!(state.orders[&9].target, cell_key((10,40)));
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_shifting_goal_keeps_land_units_on_course_against_a_competing_order() {
    use super::Kind;
    for (kind, mission) in [
        (Kind::Infantry, MissionType::Move),
        (Kind::Vehicle, MissionType::Move),
        (Kind::Vehicle, MissionType::Attack),
    ] {
        let u = Own { kind, mission: Some(mission),
            ..super::tests::engineer_at(9, (30, 40)) };
        let mut state = ArmyState::default();
        let turn = |frame| Orders::new(InternedId::default(), 0, frame);
        turn(0).march(&mut state, &[&u], (50, 40), true);
        for t in (30..=600).step_by(30) {
            let mut orders = turn(t);
            // The column's center wavers while another job calls it back.
            let y = if t % 60 == 0 { 39 } else { 42 };
            orders.march(&mut state, &[&u], (50, y), true);
            orders.march(&mut state, &[&u], (10, 40), true);
            orders.reposition(&mut state, &u, (12, 40));
            assert!(orders.groups().is_empty(), "turned at {t}");
            assert_eq!(state.orders[&9].target, cell_key((50, 40)));
        }
        // A real change of goal goes through, and urgent orders always do.
        turn(630).march(&mut state, &[&u], (58, 42), true);
        assert_eq!(state.orders[&9].target, cell_key((58, 42)));
        turn(660).defend(&mut state, &[&u], (10, 40));
        assert_eq!(state.orders[&9].kind, INTERCEPT);
        turn(690).withdraw(&mut state, &u, (10, 40));
        assert_eq!(state.orders[&9].kind, WITHDRAW);
        state.mode = super::Mode::Retreat;
        turn(720).march(&mut state, &[&u], (12, 40), true);
        assert_eq!(state.orders[&9].target, cell_key((12, 40)));
        turn(750).reposition(&mut state, &u, (50, 40));
        assert_eq!(state.orders[&9].kind, MOVE);
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn an_unconfirmed_leg_still_expires() {
    let u = Own { kind: super::Kind::Vehicle, mission: Some(MissionType::Move),
        ..super::tests::engineer_at(9, (30, 40)) };
    let mut state = ArmyState::default();
    let turn = |frame| Orders::new(InternedId::default(), 0, frame);
    turn(0).march(&mut state, &[&u], (50, 40), true);
    turn(90).march(&mut state, &[&u], (10, 40), true);
    assert_eq!(state.orders[&9].target, cell_key((50, 40)));
    turn(120).march(&mut state, &[&u], (10, 40), true);
    assert_eq!(state.orders[&9].target, cell_key((10, 40)));
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_repeated_reposition_is_not_reversed_by_a_routine_march() {
    let u = Own { kind: super::Kind::Vehicle, mission: Some(MissionType::Move),
        ..super::tests::engineer_at(9, (30, 40)) };
    let mut state = ArmyState::default();
    let turn = |frame| Orders::new(InternedId::default(), 0, frame);
    for t in (0..=300).step_by(30) {
        turn(t).reposition(&mut state, &u, (50, 40));
        turn(t).march(&mut state, &[&u], (10, 40), true);
        assert_eq!(state.orders[&9].kind, MOVE);
        assert_eq!(state.orders[&9].target, cell_key((50, 40)));
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn an_arriving_tank_does_not_turn_around_for_a_goal_just_behind_it() {
    let mut u = Own { kind: super::Kind::Vehicle, mission: Some(MissionType::Move),
        ..super::tests::engineer_at(9, (30, 40)) };
    let mut state = ArmyState::default();
    let turn = |frame| Orders::new(InternedId::default(), 0, frame);
    turn(0).march(&mut state, &[&u], (50, 40), true);
    u.cell = (48, 40);
    turn(150).march(&mut state, &[&u], (46, 40), true);
    assert_eq!(state.orders[&9].target, cell_key((50, 40)));
    turn(150).march(&mut state, &[&u], (56, 40), true);
    assert_eq!(state.orders[&9].target, cell_key((56, 40)));
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn active_fire_blocks_regrouping_but_allows_retreat() {
    let u = Own {kind: super::Kind::Infantry, ..super::tests::engineer_at(4, (15, 15))};
    let mut state = ArmyState::default();
    let mut orders = Orders::new(InternedId::default(), 60, 60);
    orders.sustain(u.id);
    orders.reposition(&mut state, &u, (40, 40));
    orders.march(&mut state, &[&u], (35, 35), true);
    assert!(orders.groups().is_empty());
    orders.intercept(&mut state, &[&u], (35, 35));
    assert_eq!(state.orders[&u.id].kind, INTERCEPT);
    state.mode = super::Mode::Retreat;
    orders.reposition(&mut state, &u, (40, 40));
    assert_eq!(state.orders[&u.id].kind, MOVE);
}
