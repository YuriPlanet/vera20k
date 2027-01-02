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
    rules: &'a RuleSet,
    forecast: RadiationForecast<'a>,
    walkers: BTreeMap<u64, (Cell, i32)>,
}

impl<'a> Field<'a> {
    pub(super) fn new(sim: &'a Simulation, rules: &'a RuleSet) -> Option<Self> {
        (!sim.radiation().is_empty()).then(|| Self {
            sim,
            rules,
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
            NavTargetRef::Cell { rx, ry } | NavTargetRef::Deck { rx, ry, .. } => Some((rx, ry)),
            NavTargetRef::Object { id } => self.object(id),
        }
    }

    pub(super) fn watch(&mut self, u: &Own, profile: &Profile) {
        self.walkers.insert(u.id, (u.cell, profile.ground_range));
    }

    // A walker's per-cell stop only applies when chasing a mobile victim.
    // The longest weapon in its profile may be unusable against that victim.
    fn stop_range(&self, id: u64, target: TargetKind) -> Option<i32> {
        use crate::sim::combat::combat_weapon::{
            attacker_facts_with_gattling_stage, select_weapon_against,
        };
        let TargetKind::Entity(victim) = target else {
            return None;
        };
        let sim = self.sim;
        let actors = sim.entities();
        let (unit, hot) = actors.get_with_hot(id)?;
        if actors.get(victim)?.category().is_structure() || !unit.navigation.nav_queue().is_empty()
        {
            return None;
        }
        let kind = sim.interner().object_type(unit.type_ref(), self.rules)?;
        let facts = attacker_facts_with_gattling_stage(
            unit,
            hot.mission(),
            kind,
            actors.gattling(id).stage(),
        );
        let (_, selected) = select_weapon_against(
            self.rules,
            unit,
            kind,
            &facts,
            Some(&target),
            actors,
            sim.terrain_objects(),
            sim.overlay_grid(),
            sim.session().binary_frame(),
            sim.interner(),
            sim.resolved_terrain(),
            Some(sim.house_alliances()),
        )?;
        let weapon = selected?.weapon;
        // The spy can take a disguise without approaching at all.
        if i64::from(weapon.range_leptons)
            == vera20k_util::util::lepton::WEAPON_RANGE_ALWAYS_IN_RANGE_LEPTONS
        {
            return Some(i32::MAX);
        }
        let (_, max_range) = self.walkers.get(&id)?;
        Some((weapon.range_leptons / 256).max(0).min(*max_range))
    }

    /// A ranged shot from clean ground need not move the firer.
    pub(super) fn blocks(&self, id: u64, order: &Command) -> bool {
        let Some(&(from, range)) = self.walkers.get(&id) else {
            return false;
        };
        let shot = |target| {
            self.target(target).is_some_and(|to| {
                let reach = match self.stop_range(id, target) {
                    Some(reach) => reach,
                    None if distance_sq(from, to) <= range.saturating_mul(range) => return false,
                    None => 0,
                };
                self.crosses_before_range(id, from, to, reach)
            })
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
            } => return shot(TargetKind::Cell(target_rx, target_ry)),
            Command::AttackMove {
                target: Some(target),
                ..
            } => return shot(target),
            Command::Attack { target_id, .. } => return shot(TargetKind::Entity(target_id)),
            _ => None,
        };
        dst.is_some_and(|to| self.crosses_before_range(id, from, to, 0))
    }

    pub(super) fn crosses(&self, id: u64, from: Cell, to: Cell) -> bool {
        // A live attack can still name the victim as its navigation target.
        // A different waypoint, including a detour, must be safe all the way.
        let actors = self.sim.entities();
        let range = match actors.attack_target_of(id) {
            Some(target @ TargetKind::Entity(victim))
                if actors.current_mission(id) == Some(MissionType::Attack)
                    && self.object(victim) == Some(to)
                    && matches!(actors.get(id).and_then(|e| e.navigation.nav_com()),
                        Some(NavTargetRef::Object { id }) if id == victim) =>
            {
                self.stop_range(id, target).unwrap_or(0)
            }
            _ => 0,
        };
        self.crosses_before_range(id, from, to, range)
    }

    fn crosses_before_range(&self, id: u64, from: Cell, to: Cell, range: i32) -> bool {
        let steps = isqrt(distance_sq(from, to)).min(LOOK_AHEAD);
        let reach = range.saturating_mul(range);
        let mut at = from;
        for n in 1..=steps {
            if distance_sq(at, to) <= reach {
                break;
            }
            at = toward(from, to, n);
            if self.hot(id, at) {
                return true;
            }
        }
        false
    }
}
