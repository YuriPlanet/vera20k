//! The blast warning ends at impact. Use the live field for survivors,
//! reinforcements and weapons that contaminate the ground without a missile.
use super::*;
use crate::sim::combat::TargetKind;
use crate::sim::commander_bridge::RadiationForecast;
use crate::sim::components::NavTargetRef;

/// Check the next stretch of a march, not the entire map. The engine may
/// route around obstacles, so recheck the live destination each think.
const LOOK_AHEAD: i32 = 8;

pub(super) struct Field<'a> {
    sim: &'a Simulation,
    forecast: RadiationForecast<'a>,
    walkers: BTreeMap<u64, (Cell, i32)>,
}

impl<'a> Field<'a> {
    pub(super) fn new(sim: &'a Simulation, rules: &'a RuleSet) -> Option<Self> {
        (!sim.radiation().is_empty()).then(|| Self {
            sim,
            forecast: RadiationForecast::new(sim, rules),
            walkers: BTreeMap::new(),
        })
    }

    pub(super) fn hot(&self, id: u64, cell: Cell) -> bool {
        self.forecast.hurts(id, cell)
    }

    fn object(&self, id: u64) -> Option<Cell> {
        let e = self.sim.entities().get(id)?;
        Some((e.position.rx(), e.position.ry()))
    }

    fn target(&self, target: TargetKind) -> Option<Cell> {
        match target {
            TargetKind::Cell(x, y) => Some((x, y)),
            TargetKind::Entity(id) => self.object(id),
        }
    }

    pub(super) fn navigation(&self, id: u64) -> Option<Cell> {
        match self.sim.entities().get(id)?.navigation.nav_com()? {
            NavTargetRef::Cell { rx, ry } => Some((rx, ry)),
            NavTargetRef::Object { id } => self.object(id),
        }
    }

    pub(super) fn watch(&mut self, u: &Own, profile: &Profile) {
        self.walkers.insert(u.id, (u.cell, profile.ground_range));
    }

    /// A ranged shot from clean ground need not move the firer.
    pub(super) fn blocks(&self, id: u64, order: &Command) -> bool {
        let Some(&(from, range)) = self.walkers.get(&id) else {
            return false;
        };
        let dst = match *order {
            Command::Move {
                target_rx,
                target_ry,
                ..
            } => Some((target_rx, target_ry)),
            Command::MoveToObject { target_id, .. } => self.object(target_id),
            Command::CaptureBuilding {
                target_building_id, ..
            }
            | Command::PlantC4 {
                target_building_id, ..
            } => self.object(target_building_id),
            Command::AttackMove {
                destination: Some(target),
                ..
            }
            | Command::MegaMission {
                destination: Some(target),
                ..
            }
            | Command::Guard {
                target: Some(target),
                ..
            } => self.target(target),
            Command::ForceAttackCell {
                target_rx,
                target_ry,
                ..
            } => Some((target_rx, target_ry))
                .filter(|&at| distance_sq(from, at) > range.saturating_mul(range)),
            Command::AttackMove {
                target: Some(target),
                ..
            } => self
                .target(target)
                .filter(|&at| distance_sq(from, at) > range.saturating_mul(range)),
            Command::Attack { target_id, .. } => self
                .object(target_id)
                .filter(|&at| distance_sq(from, at) > range.saturating_mul(range)),
            _ => None,
        };
        dst.is_some_and(|to| self.crosses(id, from, to))
    }

    pub(super) fn crosses(&self, id: u64, from: Cell, to: Cell) -> bool {
        let steps = isqrt(distance_sq(from, to)).min(LOOK_AHEAD);
        (1..=steps).any(|n| self.hot(id, toward(from, to, n)))
    }
}
