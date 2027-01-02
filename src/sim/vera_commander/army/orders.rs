//! Orders for a single commander turn. Record each accepted order with its
//! recipient and publish one group per destination, preserving input order.

use super::{
    ATTACK, ATTACK_MOVE, ArmyState, CAPTURE, DEPLOY, DEPLOY_MCV, ENTER, FIRE_CELL, GUARD_AREA,
    LastOrder, MOVE, Own, PLANT_C4, Reach, STRIKE_ATTACK, STRIKE_MOVE, Seen, StructureAvoidance,
    TEAM_RELIEF, WATCH_MOVE, cell_key, decode_cell_key, distance_sq,
};
use crate::rules::mission_data::MissionType;
use crate::sim::combat::TargetKind;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::intern::InternedId;
use std::collections::{BTreeMap, BTreeSet};

type Cell = (u16, u16);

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

fn attack_move(entity_id: u64, cell: Cell) -> Command {
    Command::AttackMove {
        entity_id,
        target: None,
        destination: Some(TargetKind::Cell(cell.0, cell.1)),
    }
}

pub(crate) struct Orders<'a> {
    exchange: Option<super::exchange::Exchange<'a>>,
    pub(super) budget: super::exchange::Budget,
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
    /// Projected damage from this decision only. Siege, individual fire and
    /// the final group order all need to know which targets are covered.
    assigned_damage: BTreeMap<u64, i64>,
    /// Live requests from staged spies. Rebuilt every think, never an order
    /// to walk past a detector on the assumption a missile will hit.
    pub(super) spy_cover: BTreeMap<u64, u64>,
}

impl<'a> Orders<'a> {
    pub(crate) fn new(owner: InternedId, tick: u64, frame: u32) -> Self {
        Self {
            owner,
            tick,
            frame,
            commander_control: true,
            avoid: None,
            exchange: None,
            budget: Default::default(),
            jobs: super::jobs::Jobs::default(),
            groups: Vec::new(),
            hold: BTreeSet::new(),
            assigned_damage: BTreeMap::new(),
            spy_cover: BTreeMap::new(),
        }
    }

    pub(crate) fn with_commander_control(mut self, enabled: bool) -> Self {
        self.commander_control = enabled;
        self
    }

    pub(crate) fn coordinate_fire(
        &mut self,
        sim: &'a super::Simulation,
        rules: &'a super::RuleSet,
        view: &'a super::View,
        profiles: &'a super::Profiles,
    ) {
        self.exchange = Some(super::exchange::Exchange {
            sim,
            rules,
            view,
            profiles,
        });
        self.budget.launched(sim, rules, view, profiles);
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
        const PASSIVE_BREAKOUT_COOLDOWN: u32 = 30;
        if idle(unit, self.commander_control)
            && destination.is_none_or(|cell| distance_sq(cell, unit.cell) > 9)
        {
            return true;
        }
        matches!(last.kind, MOVE | ATTACK_MOVE)
            && !unit.deployed
            && self.frame.saturating_sub(last.frame) >= PASSIVE_BREAKOUT_COOLDOWN
            && self
                .avoid
                .as_ref()
                .is_some_and(|avoid| avoid.unit_attacking_passive_structure(unit.id))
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
            // Deployed infantry near its post remembers the order in place.
            let in_place =
                unit.deployed && destination.is_some_and(|cell| distance_sq(cell, unit.cell) <= 25);
            if !in_place {
                if let Some(last) = state.orders.get(&unit.id)
                    && last.kind == kind
                    && last.target == target
                    && !self.repeat(unit, last, destination)
                {
                    continue;
                }
                group.push(CommandEnvelope::new(
                    self.owner,
                    self.tick,
                    command(unit.id),
                ));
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
        let group = commands
            .into_iter()
            .map(|command| CommandEnvelope::new(self.owner, self.tick, command))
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

    pub(crate) fn attack_move(&mut self, state: &mut ArmyState, units: &[&Own], cell: Cell) {
        self.move_with_kind(state, units, ATTACK_MOVE, cell);
    }

    pub(crate) fn move_to(&mut self, state: &mut ArmyState, units: &[&Own], cell: Cell) {
        self.move_with_kind(state, units, MOVE, cell);
    }

    /// Deployment requires the chosen cell, even if an obstruction stopped
    /// the vehicle within the usual three-cell arrival tolerance.
    pub(super) fn move_to_exact(&mut self, state: &mut ArmyState, unit: &Own, cell: Cell) {
        if unit.cell != cell {
            self.issue(state, &[unit], MOVE, cell_key(cell), None, |entity_id| Command::Move {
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
                        && self.frame.saturating_sub(last.frame) < 90
                });
                if already {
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
                    if kind == ATTACK_MOVE {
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
        use super::exchange::Choice;
        let Some(exchange) = self.exchange.filter(|_| enemy.kind.fights()) else {
            return self.issue_attack(state, units, enemy.id);
        };
        let mut ordinary = Vec::new();
        for &unit in units {
            if self.held(unit.id) {
                continue;
            }
            match exchange.select(&self.budget, unit, enemy, state.orders.get(&unit.id)) {
                None => ordinary.push(unit),
                Some(Choice::Fire(id, damage)) => {
                    self.issue_attack(state, &[unit], id);
                    if state
                        .orders
                        .get(&unit.id)
                        .is_some_and(|o| o.kind == ATTACK && o.target == id)
                    {
                        self.budget.reserve(unit.id, id, damage);
                    }
                }
                Some(Choice::Hold) => self.hold(unit.id),
                Some(Choice::Disengage) => {
                    if exchange.locked(unit, enemy) && unit.mission == Some(MissionType::Attack) {
                        self.push([Command::Stop { entity_id: unit.id }]);
                    }
                    state.orders.insert(
                        unit.id,
                        LastOrder {
                            kind: super::exchange::BREAK_CONTACT,
                            target: enemy.id,
                            frame: self.frame,
                        },
                    );
                    self.hold(unit.id);
                }
            }
        }
        if !ordinary.is_empty() {
            self.issue_attack(state, &ordinary, enemy.id);
        }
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
