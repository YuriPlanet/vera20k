//! Extended player jets. The pilot supplies a turn rate and vertical speed.
//! The Fly locomotor still owns movement, terrain, takeoff and landing.
use super::{EntityStore, Houses, ScenarioSession, StringInterner, TeamRoster, flight_keys};
use super::{FlightLoad, Holder, ObjectType, RuleSet, Simulation, VarStore, flight_var, panel};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::cell_kernel::native_xy_distance;
use crate::sim::combat::TargetKind;
use crate::sim::components::DriveCoord;
use crate::sim::ext_state::{ExtModules, vars::set_module_var};
use crate::sim::mission::MissionType;
use crate::sim::movement::{
    air_movement,
    ground_pose::{self, position_world_xy},
};
use crate::sim::projectile::{ProjectileCoord, ProjectileVelocity, projectile_gravity};
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::fly_process::paid_fly_speed;
use crate::util::direction_tables::facing16_between;
use crate::util::native_trig::facing_step_world_xy;

const CELL: i32 = 256;
const RADIAN: i32 = 10430; // 65536 heading units per revolution.
const RADIUS: i32 = 13 * CELL / 2;
// At Speed=14 the tightest sustained turn has a radius of about four
// cells. Limit the heading change, leaving the aircraft's speed alone.
const MAX_TURN: i32 = 352;
const LEAD: i32 = 10;
const MAX_BANK: i32 = 860; // 1000 * tan(roll), about 41 degrees at full bank.
const ROLL_RATE: i32 = 52;
const LIFT: i32 = 3 * RADIAN / 2; // 1.5 leptons/frame² at a 45 degree bank.
const MAX_SINK: i32 = 22;
const MAX_CLIMB: i32 = 20;
const PULL_RATE: i32 = 3;

#[derive(Clone, Copy, Default)]
pub(crate) struct FlightStep {
    /// Ground track and nose direction, in the engine's full heading units.
    pub course: Option<(u16, u16)>,
    pub climb: Option<i32>,
}

struct Controls {
    bank: i32,
    axis: i32,
    turn: i32,
    orbit: i32,
    climb: i32,
    dive: i32,
}

impl Controls {
    fn bind(vars: &VarStore) -> Option<Self> {
        Some(Self {
            bank: flight_var(vars, "FlightBank")?,
            axis: flight_var(vars, "FlightAxis")?,
            turn: flight_var(vars, "FlightTurn")?,
            orbit: flight_var(vars, "FlightOrbit")?,
            climb: flight_var(vars, "FlightClimb")?,
            dive: flight_var(vars, "FlightDive")?,
        })
    }

    fn read(&self, vars: &VarStore, holder: Holder) -> Motion {
        let get = |key| vars.read(key, Some(holder)).0;
        Motion {
            bank: get(self.bank).clamp(-i64::from(MAX_BANK), i64::from(MAX_BANK)) as i32,
            axis: get(self.axis) as u16,
            turn: get(self.turn).clamp(-i64::from(MAX_TURN), i64::from(MAX_TURN)) as i32,
            side: get(self.orbit).signum() as i32,
            climb: get(self.climb).clamp(-i64::from(MAX_SINK), i64::from(MAX_CLIMB)) as i32,
            diving: get(self.dive) != 0,
        }
    }

    fn commit(
        &self,
        modules: &mut ExtModules,
        triggers: &mut TriggerRuntime,
        session: &ScenarioSession,
        holder: Holder,
        old: Motion,
        new: Motion,
    ) {
        for (key, before, after) in [
            (self.bank, old.bank, new.bank),
            (self.axis, i32::from(old.axis), i32::from(new.axis)),
            (self.turn, old.turn, new.turn),
            (self.orbit, old.side, new.side),
            (self.climb, old.climb, new.climb),
            (self.dive, i32::from(old.diving), i32::from(new.diving)),
        ] {
            if before != after {
                set_module_var(modules, triggers, session, key, holder, i64::from(after));
            }
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Motion {
    bank: i32,
    axis: u16,
    turn: i32,
    side: i32,
    climb: i32,
    diving: bool,
}

fn angle(from: u16, to: u16) -> i32 {
    i32::from(to.wrapping_sub(from) as i16)
}

fn slew(current: i32, target: i32, rate: i32) -> i32 {
    current + (target - current).clamp(-rate, rate)
}

impl Motion {
    /// The bank builds before the ground track bends. Lateral acceleration
    /// is proportional to tan(roll), so a faster jet needs a wider turn.
    fn steer(&mut self, want: i32, heading: u16, speed: i32, limit: i32) -> (u16, u16) {
        let speed = speed.clamp(12, 255);
        let bank = want.clamp(-limit, limit) * speed * 1000 / LIFT;
        self.bank = slew(self.bank, bank.clamp(-MAX_BANK, MAX_BANK), ROLL_RATE);
        let angular_speed = (self.bank * LIFT / (1000 * speed)).clamp(-limit, limit);
        let lag = (angular_speed - self.turn) * 3 / 4;
        self.turn = angular_speed - lag;
        let track = heading.wrapping_add(self.turn as u16);
        let nose = track.wrapping_add(angular_speed as u16);
        (track, nose)
    }

    /// Project the track through the roll so the pilot can start
    /// straightening the wings before crossing the desired heading.
    fn look_ahead(&self, here: [i32; 2], heading: u16, travel: i32) -> ([i32; 2], u16) {
        let bend = LEAD * self.turn;
        let midpoint = heading.wrapping_add((bend / 2) as u16);
        (
            facing_step_world_xy(here, midpoint, travel),
            heading.wrapping_add(bend as u16),
        )
    }

    /// Join a circle about the order. Keep the same direction once in
    /// the turn and aim slightly inward or outward to correct the radius.
    fn orbit(&mut self, here: [i32; 2], centre: [i32; 2], heading: u16, speed: i32) -> i32 {
        if self.side == 0 {
            let bearing = angle(heading, facing16_between(here, centre));
            self.side = if bearing.abs() < 2048 && self.turn != 0 {
                self.turn.signum()
            } else if bearing < 0 {
                -1
            } else {
                1
            };
            self.axis = heading;
        }
        let distance = native_xy_distance(centre[0] - here[0], centre[1] - here[1]);
        if distance < CELL || (self.diving && distance < 3 * CELL) {
            // Cross the centre on the inbound heading before banking.
            return angle(heading, self.axis) / LEAD;
        }
        let (point, ahead) = self.look_ahead(here, heading, speed * LEAD);
        let offset = native_xy_distance(centre[0] - point[0], centre[1] - point[1]) - RADIUS;
        let correction = i32::from(facing16_between([0, 0], [2 * offset, -RADIUS]) as i16);
        let tangent =
            facing16_between(point, centre).wrapping_add((self.side * (correction - 16384)) as u16);
        // Blend in the steady turn rate on approach to the circle.
        let orbit_rate = speed * RADIAN / RADIUS;
        let join = (RADIUS - offset).clamp(0, RADIUS);
        self.side * orbit_rate * join / RADIUS + angle(ahead, tangent) / 14
    }

    /// If a close target is behind the wings, extend the run until there
    /// is space for a banked reversal. Avoid chasing a point inside a turn.
    fn approach(&self, here: [i32; 2], aim: [i32; 2], heading: u16, speed: i32) -> i32 {
        let delta = angle(heading, facing16_between(here, aim));
        let distance = native_xy_distance(aim[0] - here[0], aim[1] - here[1]);
        if distance < 7 * CELL && delta.abs() > 11000 {
            return 0;
        }
        let (point, ahead) = self.look_ahead(here, heading, (speed * LEAD).min(distance / 2));
        let aim_error = angle(ahead, facing16_between(point, aim));
        if aim_error.abs() > 28000 && self.turn.abs() > 60 {
            return self.turn.signum() * MAX_TURN;
        }
        aim_error / 12
    }

    /// Pitch over only on the final inbound leg. Losing the target or
    /// spending the bomb unloads the dive and recovers the same velocity.
    fn vertical(&mut self, inbound: bool, height: i32, level: i32) {
        if !self.diving {
            if !inbound || height < level * 3 / 5 {
                return;
            }
            self.diving = true;
            self.climb = (level - height).clamp(0, MAX_CLIMB);
        }
        let floor = (level * 3 / 10).max(320);
        let desired = if inbound {
            -((height - floor) / 7).clamp(0, MAX_SINK)
        } else {
            // Include this tick's climb in the stopping distance. With
            // acceleration a, the remaining steps cost ceil(v*(v+a)/(2*a)).
            let remaining = (level - height).max(0);
            let root = (PULL_RATE * PULL_RATE + 8 * PULL_RATE * remaining).isqrt();
            ((root - PULL_RATE) / 2).min(MAX_CLIMB)
        };
        self.climb = slew(self.climb, desired, PULL_RATE)
            .max((floor - height).min(0))
            .min((level - height).max(0));
        if !inbound && height >= level && self.climb == 0 {
            self.diving = false;
        }
    }
}

pub(crate) fn has_flight_controls(vars: &VarStore) -> bool {
    Controls::bind(vars).is_some()
}

/// Compare the distance along the ground track with the forward travel
/// until impact. Reject passes missing the target by more than half a cell.
fn in_drop_window(
    here: DriveCoord,
    target: DriveCoord,
    velocity: ProjectileCoord,
    gravity: f64,
) -> bool {
    let dx = i64::from(target.x) - i64::from(here.x);
    let dy = i64::from(target.y) - i64::from(here.y);
    let vx = i64::from(velocity.x);
    let vy = i64::from(velocity.y);
    let speed2 = vx * vx + vy * vy;
    let tolerance = speed2.isqrt() * i64::from(CELL / 2);
    let ahead = dx * vx + dy * vy;
    let cross = (dx * vy - dy * vx).abs();
    // Fly through and make another pass if the target is behind us or
    // too far off the wing. Never turn a falling bomb toward its target.
    if velocity.z > 0 || ahead <= 0 || cross > tolerance {
        return false;
    }
    // The strike fires one movement frame after the approach authorizes it.
    let mut z = here.z.saturating_add(velocity.z);
    let mut vz = f64::from(velocity.z);
    // The ordinary projectile applies gravity before moving and truncates
    // its world height each frame. Bound the lookahead for custom rules.
    for fall in 1..=96_i64 {
        vz -= gravity;
        z = (f64::from(z) + vz) as i32;
        if z <= target.z {
            let travel = speed2 * (fall + 1);
            return ahead <= travel + speed2 / 2 && ahead + tolerance >= travel;
        }
    }
    false
}

pub(crate) enum BombRun {
    Overhead,
    Approach {
        velocity: ProjectileVelocity,
        diving: bool,
    },
}

/// Use the ground track and dive speed on separation. The nose can
/// point ahead of the track while the jet is banking.
fn flight_bomb_run(
    entities: &EntityStore,
    interner: &StringInterner,
    vars: &VarStore,
    session: &ScenarioSession,
    houses: &Houses,
    teams: &dyn TeamRoster,
    id: u64,
    rules: &RuleSet,
) -> Option<BombRun> {
    let (plane, core) = entities.get_with_core(id)?;
    let ty = interner.object_type(plane.type_ref(), rules)?;
    let keys = flight_keys(
        plane,
        entities.mission_only(id).get(),
        ty,
        vars,
        session,
        houses,
        teams,
    )?;
    if panel(vars, keys, plane, ty, rules)?.loaded != FlightLoad::Bomb {
        return None;
    }
    let (Some(controls), Some(_)) = (
        Controls::bind(vars),
        plane.locomotor.as_ref().and_then(|l| l.fly_runtime()),
    ) else {
        return Some(BombRun::Overhead);
    };
    let speed = plane
        .module_scaled_speed(paid_fly_speed(houses, plane, Some(ty), rules))
        .clamp(0, 255);
    let heading = core.body_facing().current(session.binary_frame());
    let here = position_world_xy(&plane.position);
    let [x, y] = facing_step_world_xy(here, heading, speed);
    let motion = controls.read(vars, Holder::Object(id));
    Some(BombRun::Approach {
        velocity: ProjectileVelocity::new(x - here[0], y - here[1], motion.climb),
        diving: motion.diving,
    })
}

impl BombRun {
    pub(crate) fn release_velocity(self) -> ProjectileVelocity {
        match self {
            Self::Overhead => ProjectileVelocity::new(0, 0, -1),
            Self::Approach { velocity, .. } => velocity,
        }
    }

    /// Project an unguided drop onto the target's surface, including bridges.
    /// Overhead drops use the normal proximity check in the attack mission.
    pub(crate) fn ready_to_drop(
        self,
        entities: &EntityStore,
        interner: &StringInterner,
        voxel_anims: &VoxelAnimStore,
        terrain_objects: &TerrainObjectStore,
        terrain: Option<&ResolvedTerrainGrid>,
        id: u64,
        rules: &RuleSet,
    ) -> Option<bool> {
        let Self::Approach { velocity, diving } = self else {
            return None;
        };
        // A low pass can reach the dive floor and level out before release.
        // Only allow it once the pilot has actually begun the bombing run.
        if !diving {
            return Some(false);
        }
        let (plane, status) = entities.get_with_status(id)?;
        let here = ground_pose::object_get_coords(plane, status.on_bridge(), terrain);
        let target = ground_pose::target_get_target_coords(
            entities.attack_target_of(id)?,
            entities,
            voxel_anims,
            terrain_objects,
            terrain,
        )?;
        let ty = interner.object_type(plane.type_ref(), rules)?;
        let weapon = crate::sim::combat::combat_weapon::own_primary(plane, ty, rules)?;
        let shot = rules.weapon_projectile(weapon)?;
        let gravity = projectile_gravity(
            rules.general.gravity,
            shot.gravity(rules.phobos()).filter(|_| !shot.floater),
            shot.floater,
        );
        Some(in_drop_window(
            here,
            target,
            velocity.integer_projection(),
            f64::from_bits(gravity.bits()),
        ))
    }
}

impl Simulation {
    pub(crate) fn flight_bomb_run(&self, id: u64, rules: &RuleSet) -> Option<BombRun> {
        flight_bomb_run(
            &self.substrate.entities,
            &self.interner,
            self.ext_modules.vars(),
            &self.session,
            &self.houses,
            &*self.team_script_vm,
            id,
            rules,
        )
    }

    /// Draw-only angles in model space, sampled from the live controls.
    pub fn flight_tilt(&self, id: u64, ty: &ObjectType, rules: &RuleSet) -> Option<[f32; 2]> {
        let vars = self.ext_modules.vars();
        let plane = self.substrate.entities.get(id)?;
        flight_keys(
            plane,
            self.substrate.entities.mission_only(id).get(),
            ty,
            vars,
            &self.session,
            &self.houses,
            &*self.team_script_vm,
        )?;
        let motion = Controls::bind(vars)?.read(vars, Holder::Object(id));
        plane.locomotor.as_ref()?.fly_runtime()?;
        if motion.side == 0 && !motion.diving && motion.bank == 0 && motion.turn == 0 {
            return None;
        }
        let speed = plane
            .module_scaled_speed(paid_fly_speed(&self.houses, plane, Some(ty), rules))
            .max(1) as f32;
        let pitch = libm::atanf(-(motion.climb as f32) / speed);
        let roll = libm::atanf(motion.bank as f32 / 1000.0);
        Some([pitch, roll])
    }
}

/// The locomotor supplies only the active aircraft's motion and rule owners.
pub(crate) fn flight_controls(
    entities: &mut EntityStore,
    interner: &StringInterner,
    modules: &mut ExtModules,
    triggers: &mut TriggerRuntime,
    session: &ScenarioSession,
    houses: &Houses,
    teams: &dyn TeamRoster,
    terrain: Option<&ResolvedTerrainGrid>,
    terrain_objects: &TerrainObjectStore,
    id: u64,
    rules: &RuleSet,
    level: i32,
) -> Option<FlightStep> {
    let (plane, core, mission) = entities.get_with_core_and_mission(id)?;
    let ty = interner.object_type(plane.type_ref(), rules)?;
    let vars = modules.vars();
    let keys = flight_keys(
        plane,
        entities.mission_only(id).get(),
        ty,
        vars,
        session,
        houses,
        teams,
    )?;
    let controls = Controls::bind(vars)?;
    let holder = Holder::Object(id);
    let old = controls.read(vars, holder);
    let mut next = old;

    let height = air_movement::current_fly_height(plane, core.status().on_bridge(), terrain);
    let current = mission.effective().known();
    let Some(fly) = plane
        .locomotor
        .as_ref()
        .filter(|l| l.is_powered())
        .and_then(|l| l.fly_runtime())
        .filter(|f| {
            core.is_alive()
                && height > 0
                && !f.has_phase_callback()
                && current != Some(MissionType::Retreat)
                && (old.diving || mission.queued().known() != Some(MissionType::Enter))
        })
    else {
        controls.commit(modules, triggers, session, holder, old, Motion::default());
        return None;
    };
    let speed = plane
        .module_scaled_speed(paid_fly_speed(houses, plane, Some(ty), rules))
        .clamp(0, 255);
    let here = position_world_xy(&plane.position);
    let body = core.body_facing();
    let heading = body.current(session.binary_frame());
    let bomb_aim = if current == Some(MissionType::Attack)
        && plane.ammo().is_some_and(|a| a.current() > 0)
        && panel(vars, keys, plane, ty, rules).is_some_and(|p| p.loaded == FlightLoad::Bomb)
    {
        entities.attack_target_of(id).and_then(|target| {
            crate::sim::world::aircraft_attack::bomb_aim(target, entities, terrain_objects, terrain)
        })
    } else {
        None
    };
    let inbound = bomb_aim.is_some_and(|aim| {
        let distance = native_xy_distance(aim[0] - here[0], aim[1] - here[1]);
        distance < 7 * CELL && angle(heading, facing16_between(here, aim)).abs() < 3641
    });
    next.vertical(inbound, height, level.clamp(1, 65535));
    let limit = i32::from(body.rot_per_frame()).min(MAX_TURN);
    let mut step = FlightStep {
        course: None,
        climb: next.diving.then_some(next.climb),
    };
    if matches!(current, Some(MissionType::Guard | MissionType::AreaGuard))
        && mission.queued().known().is_none()
        && let Some(TargetKind::Cell(x, y)) = plane.archive_target()
    {
        let centre = [
            i32::from(x) * CELL + CELL / 2,
            i32::from(y) * CELL + CELL / 2,
        ];
        let desired = next.orbit(here, centre, heading, speed);
        let (steer, nose) = next.steer(desired, heading, speed, limit);
        step.course = Some((steer, nose));
        // Keep the archived order at the centre of the orbit, including
        // while an empty jet waits for an available pad.
        let [x, y] = facing_step_world_xy(here, steer, 8 * CELL);
        if let Some(state) = entities
            .get_mut(id)
            .and_then(|e| e.locomotor.as_mut())
            .and_then(|l| l.fly_runtime_mut())
        {
            state.retain_destination(DriveCoord { x, y, z: level }, None, || 0);
            state.select_destination_mode(0, false, true, false);
        }
    } else {
        next.side = 0;
        next.axis = 0;
        let dest = fly.destination();
        let aim = bomb_aim.or_else(|| {
            if dest.x == 0 && dest.y == 0 {
                return None;
            }
            // Keep sweeping turns on the way home and on missile runs.
            // Hand the last approach back to docking and weapon alignment.
            let steer = match current {
                Some(MissionType::Move) => true,
                Some(MissionType::Enter | MissionType::Attack) => {
                    native_xy_distance(dest.x - here[0], dest.y - here[1]) > 7 * CELL
                }
                _ => false,
            };
            steer.then_some([dest.x, dest.y])
        });
        if let Some(aim) = aim
            && mission.queued().known().is_none()
            && height > CELL
            && speed > 0
        {
            let desired = next.approach(here, aim, heading, speed);
            step.course = Some(next.steer(desired, heading, speed, limit));
        } else {
            next.steer(0, heading, speed, limit);
        }
    }
    controls.commit(modules, triggers, session, holder, old, next);
    Some(step)
}

#[cfg(all(test, tests_sim_world_c_o))]
mod tests {
    use super::*;
    use crate::sim::movement::fly_height::{FlyRuntime, HeightInput};
    use crate::util::fixed_math::ra2_speed_to_leptons_per_frame;

    #[test]
    fn bomb_release_accounts_for_elevation_gravity_and_direction() {
        let jet = DriveCoord { x: 0, y: 0, z: 900 };
        let ready = |x, y, z, vz, gravity| {
            in_drop_window(
                jet,
                DriveCoord { x, y, z },
                ProjectileCoord::new(35, 0, vz),
                gravity,
            )
        };
        // One frame to release, then 19 steps to ground level. A raised
        // target or stronger gravity shortens the fall to 14 steps.
        assert!(ready(700, 0, 0, -20, 3.0));
        assert!(!ready(700, 0, 300, -20, 3.0));
        assert!(ready(525, 0, 300, -20, 3.0));
        assert!(ready(525, 0, 0, -20, 6.0));
        assert!(!ready(700, 150, 0, -20, 3.0));
        assert!(!ready(-700, 0, 0, -20, 3.0));
        assert!(!ready(700, 0, 0, 10, 3.0));
    }

    #[test]
    fn the_wings_lead_the_turn_and_speed_widens_the_arc() {
        let mut jet = Motion::default();
        let (track, nose) = jet.steer(MAX_TURN, 0, 35, MAX_TURN);
        assert!(track > 0 && track < nose && nose < MAX_TURN as u16);
        assert_eq!(jet.bank, ROLL_RATE);
        for _ in 0..32 {
            jet.steer(MAX_TURN, 0, 35, MAX_TURN);
        }
        assert!((MAX_TURN - 1..=MAX_TURN).contains(&jet.turn));
        let mut fast = jet;
        fast.steer(MAX_TURN, 0, 50, MAX_TURN);
        assert!(fast.turn < jet.turn);
        for _ in 0..45 {
            jet.steer(0, 0, 35, MAX_TURN);
        }
        assert_eq!((jet.bank, jet.turn), (0, 0));
    }

    #[test]
    fn holding_from_either_side_stays_near_the_order_at_cruise() {
        let centre = [92 * CELL, 80 * CELL];
        for side in [-1, 1] {
            let mut here = [centre[0] - side * RADIUS, centre[1]];
            let mut heading = 0u16;
            let mut jet = Motion::default();
            let mut revolution = 0;
            for frame in 0..950 {
                let speed = ra2_speed_to_leptons_per_frame(14);
                let demand = jet.orbit(here, centre, heading, speed);
                let (track, _) = jet.steer(demand, heading, speed, MAX_TURN);
                here = facing_step_world_xy(here, heading, speed);
                heading = track;
                if frame >= 150 {
                    let distance = native_xy_distance(here[0] - centre[0], here[1] - centre[1]);
                    assert!(
                        (RADIUS - CELL..RADIUS + CELL).contains(&distance),
                        "{frame} {distance}"
                    );
                    assert_eq!(jet.side, side);
                    assert!(jet.turn * side >= -24);
                    revolution += jet.turn * side;
                }
            }
            assert!((2 * 65536..3 * 65536).contains(&revolution));
        }
    }

    #[test]
    fn close_turnarounds_line_up_for_a_drop_instead_of_orbiting_the_target() {
        let target = [55 * CELL, 54 * CELL];
        for entry in 0..16 {
            for range in [2, 5, 10] {
                let mut here = [target[0], target[1] + range * CELL];
                let mut heading = entry * 4096;
                let mut jet = Motion::default();
                let mut crossed = false;
                for _ in 0..480 {
                    if native_xy_distance(here[0] - target[0], here[1] - target[1]) < 160 {
                        crossed = true;
                        break;
                    }
                    let speed = ra2_speed_to_leptons_per_frame(14);
                    let want = jet.approach(here, target, heading, speed);
                    let (track, _) = jet.steer(want, heading, speed, MAX_TURN);
                    here = facing_step_world_xy(here, heading, speed);
                    heading = track;
                }
                assert!(crossed, "entry {entry}, range {range}");
            }
        }
    }

    #[test]
    fn the_jet_pulls_out_after_release_or_a_cancelled_pass() {
        for run in 1..=90 {
            let mut height = 1500;
            let mut jet = Motion::default();
            for _ in 0..run {
                jet.vertical(true, height, 1500);
                height += jet.climb;
                assert!(height >= 450);
            }
            assert!(height < 1500 && jet.climb <= 0);
            let mut pitched_up = false;
            for _ in 0..100 {
                let old = jet.climb;
                jet.vertical(false, height, 1500);
                assert!((jet.climb - old).abs() <= PULL_RATE);
                pitched_up |= jet.climb > 0;
                height += jet.climb;
                assert!((450..=1500).contains(&height));
            }
            assert!(pitched_up && !jet.diving);
            assert_eq!((height, jet.climb), (1500, 0));
        }
    }

    #[test]
    fn controlled_descent_clears_a_bridge_without_starting_to_land() {
        let mut fly = FlyRuntime::default();
        fly.set_flight_level(1500);
        let step = fly.step_height_with_climb(
            Some(-22),
            HeightInput {
                world_z: 970,
                ground_z: 200,
                bridge_deck_z: Some(710),
                health: 150,
                has_passenger: false,
                on_bridge: false,
                is_dropship: false,
                flight_level: 1500,
                hunter_seeker: None,
            },
        );
        assert_eq!(step.world_z, 710 + CELL);
        assert!(!step.on_bridge && !step.descended());
    }
}
