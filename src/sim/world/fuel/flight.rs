//! Airport service for mod aircraft. The module owns the next load and
//! recall request. The current primary is the same saved weapon modifier
//! read by targeting, the cursor and the actual shot.
mod handling;
pub(crate) use handling::{FlightStep, flight_controls, has_flight_controls};

use super::{CELL, FULL, FuelFlow, INTERVAL, distance2, scaled_range};
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::ScanMission;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_state::{Modifier, ModifierOp, ModuleSource, Stat, VarStore, vars::Holder};
use crate::sim::game_entity::GameEntity;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionType;
use crate::sim::movement::{air_movement, ground_pose::position_world_xy};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::world::sim_combat_commit::DirectFireTarget;
use crate::sim::world::sim_house_ownership::owner_is_human;
use crate::sim::world::{FrameEffects, Simulation};
use vera20k_wasm_ext_abi::VarScope;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum FlightLoad {
    Ground = 0,
    Air = 1,
    Bomb = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlightPanel {
    pub loaded: FlightLoad,
    pub next: FlightLoad,
}

#[derive(Clone, Copy)]
struct FlightKeys {
    used: i32,
    flow: i32,
    next: i32,
    recall: i32,
}

fn flight_var(vars: &VarStore, name: &str) -> Option<i32> {
    let id = vars.lookup(ModuleSource::Mod, name)?;
    let (scope, _, initial) = vars.declared(id)?;
    (scope == VarScope::Object && initial == 0).then_some(id)
}

impl FlightKeys {
    fn bind(vars: &VarStore) -> Option<Self> {
        let key = |name| flight_var(vars, name);
        Some(Self {
            used: key("FuelUsed")?,
            flow: key("FuelPumping")?,
            next: key("FlightNext")?,
            recall: key("FlightRecall")?,
        })
    }
}

const FLIGHT_GROUP: i32 = 701;

// The map-size policy and units are shared with ground supply. A jet pays
// for time at cruise speed, including turns and stationary flight.
fn burn_interval(range: i64, speed: i32) -> i64 {
    let speed = i64::from(crate::util::fixed_math::ra2_speed_to_leptons_per_frame(speed).max(1));
    (FULL * speed * i64::from(INTERVAL) + range - 1) / range
}

fn needs_return(spent: i64, range: i64, distance: Option<i64>) -> bool {
    // Keep at least 15%, or enough to reach the pad plus time for
    // manoeuvring. Very short ranges must still permit a takeoff.
    let margin = (40 * CELL).min(range / 4);
    let reserve = (range * 15 / 100).max(distance.unwrap_or(0) + margin);
    (FULL - spent) * range <= reserve * FULL
}

fn panel(
    vars: &VarStore,
    keys: FlightKeys,
    plane: &GameEntity,
    ty: &ObjectType,
    rules: &RuleSet,
) -> Option<FlightPanel> {
    let [aa, bomb] = ty.flight_weapons.as_deref()?;
    let air = rules.weapon_index(aa)?;
    let bomb = rules.weapon_index(bomb)?;
    let loaded = match plane.module_weapon(0) {
        Some(i) if i == air => FlightLoad::Air,
        Some(i) if i == bomb => FlightLoad::Bomb,
        _ => FlightLoad::Ground,
    };
    let next = match vars
        .read(keys.next, Some(Holder::Object(plane.stable_id())))
        .0
    {
        1 => FlightLoad::Air,
        2 => FlightLoad::Bomb,
        _ => FlightLoad::Ground,
    };
    Some(FlightPanel { loaded, next })
}

/// Eligibility is shared by service, flight control and the panel.
fn flight_keys(
    plane: &GameEntity,
    mission_only: bool,
    ty: &ObjectType,
    vars: &VarStore,
    session: &ScenarioSession,
    houses: &Houses,
    teams: &dyn TeamRoster,
) -> Option<FlightKeys> {
    if ty.flight_weapons.is_none()
        || !ty.airport_bound
        || ty.fuel_range == 0
        || mission_only
        || plane.airstrike_link().is_some()
        || plane.crash.is_crashing()
        || !owner_is_human(session, houses, plane.owner())
        || teams.team_of(plane.stable_id()).is_some()
    {
        return None;
    }
    FlightKeys::bind(vars)
}

fn flight_panel(
    entities: &EntityStore,
    interner: &StringInterner,
    vars: &VarStore,
    session: &ScenarioSession,
    houses: &Houses,
    teams: &dyn TeamRoster,
    id: u64,
    rules: &RuleSet,
) -> Option<FlightPanel> {
    let plane = entities.get(id)?;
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
    panel(vars, keys, plane, ty, rules)
}

/// An order for a pad alone is never proof of landing. Require ground
/// height and an actual contact with a compatible airfield.
fn flight_pad(
    plane: &GameEntity,
    ty: &ObjectType,
    entities: &EntityStore,
    interner: &StringInterner,
) -> bool {
    plane
        .seldom
        .radio_contacts
        .slot(0)
        .and_then(|id| entities.get_with_core(id))
        .is_some_and(|(base, core)| {
            core.is_alive()
                && base.owner() == plane.owner()
                && ty
                    .dock
                    .iter()
                    .any(|kind| kind.eq_ignore_ascii_case(interner.resolve(base.type_ref())))
        })
}

impl Simulation {
    /// The `Command::ModuleMessage` source of the module that reads jet
    /// orders: the mod layer whose variables the panel shows.
    pub fn flight_message_source(&self) -> u8 {
        let vars = self.ext_modules.vars();
        match flight_var(vars, "FlightRecall").and_then(|id| vars.declared_by(id)) {
            Some(ModuleSource::ModLayer(layer)) => {
                crate::sim::command::MODULE_MESSAGE_MOD_LAYER_BASE + layer
            }
            _ => 0,
        }
    }

    pub fn flight_panel(&self, id: u64, rules: &RuleSet) -> Option<FlightPanel> {
        flight_panel(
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

    fn fit_flight_load(
        &mut self,
        id: u64,
        ty: &ObjectType,
        next: FlightLoad,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(weapons) = ty.flight_weapons.as_deref() else {
            return;
        };
        let slot = match next {
            FlightLoad::Ground => {
                self.remove_module_modifier_group(
                    rules,
                    effects,
                    id,
                    ModuleSource::Mod,
                    FLIGHT_GROUP,
                    Some(Stat::PrimaryWeapon),
                );
                return;
            }
            FlightLoad::Air => 0,
            FlightLoad::Bomb => 1,
        };
        let Some(weapon) = rules.weapon_index(&weapons[slot]) else {
            return;
        };
        self.add_module_modifier(
            rules,
            effects,
            Modifier {
                target: id,
                stat: Stat::PrimaryWeapon,
                op: ModifierOp::Override,
                value: i64::from(weapon),
                expires: None,
                source: 0,
                group: FLIGHT_GROUP,
                origin: ModuleSource::Mod,
            },
        );
    }

    pub(crate) fn service_flight(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some((plane, core, mission)) = self.substrate.entities.get_with_core_and_mission(id)
        else {
            return false;
        };
        let Some(ty) = self.interner.object_type(plane.type_ref(), rules) else {
            return false;
        };
        let Some(keys) = flight_keys(
            plane,
            self.substrate.entities.mission_only(id).get(),
            ty,
            self.ext_modules.vars(),
            &self.session,
            &self.houses,
            &*self.team_script_vm,
        ) else {
            return false;
        };
        if !core.is_alive() || core.status().is_dying() || core.status().in_limbo() {
            return false;
        }
        let tick = self.session.binary_frame().is_multiple_of(INTERVAL);
        let airborne = air_movement::current_fly_height(
            plane,
            core.status().on_bridge(),
            self.map.resolved_terrain.as_ref(),
        ) > 0;
        let holder = Holder::Object(id);
        let locked = plane.module_ignores_orders();
        let empty = plane.ammo().is_some_and(|ammo| ammo.is_empty());
        let vars = self.ext_modules.vars();
        let read = |key| vars.read(key, Some(holder)).0;
        let flow = FuelFlow::from_var(read(keys.flow));
        let diverting = matches!(flow, FuelFlow::Returning | FuelFlow::Holding);
        // A newly empty jet diverts on its next update. Fuel consumption
        // and retries for a busy airfield stay on the normal interval.
        if airborne && !tick && (!empty || diverting) {
            if locked && read(keys.recall) != 0 {
                self.set_module_var(keys.recall, holder, 0);
            }
            return true;
        }
        let used = read(keys.used).clamp(0, FULL);
        let recall = read(keys.recall) != 0;
        let (new_used, new_flow) = if !airborne {
            if !flight_pad(plane, ty, &self.substrate.entities, &self.interner) {
                return true;
            }
            let load = panel(vars, keys, plane, ty, rules);
            if let Some(load) = load
                && load.loaded != load.next
                && !locked
            {
                self.fit_flight_load(id, ty, load.next, rules, effects);
            }
            let left = if tick {
                (used - FULL / 20).max(0)
            } else {
                used
            };
            (
                left,
                if left == 0 {
                    FuelFlow::Docked
                } else {
                    FuelFlow::Filling
                },
            )
        } else {
            let range =
                i64::from(scaled_range(ty.fuel_range, self.map_size_diamond())).max(1) * CELL;
            let spent = if tick {
                (used + burn_interval(range, ty.speed)).min(FULL)
            } else {
                used
            };
            let entering = mission.current().known() == Some(MissionType::Enter)
                || mission.queued().known() == Some(MissionType::Enter);
            let here = position_world_xy(&plane.position);
            let to_pad = |base: u64| {
                let (base, hot, orders) =
                    self.substrate.entities.get_with_core_and_mission(base)?;
                (hot.is_alive()
                    && !hot.status().in_limbo()
                    && base.owner() == plane.owner()
                    && !orders.is_constructing_or_selling()
                    && base.seldom.radio_contacts.has_free_or(id)
                    && ty.dock.iter().any(|kind| {
                        kind.eq_ignore_ascii_case(self.interner.resolve(base.type_ref()))
                    }))
                .then(|| distance2(here, position_world_xy(&base.position)).isqrt())
            };
            let distance = plane
                .ammo()
                .and_then(|a| a.dock())
                .and_then(to_pad)
                .or_else(|| {
                    self.houses
                        .get(&plane.owner())?
                        .base_projection()
                        .buildings()
                        .iter()
                        .copied()
                        .filter_map(to_pad)
                        .min()
                });
            // Once a jet has a pad, a new flight order can replace the
            // approach. A jet still waiting for a pad may instead be flying
            // its old mission, so keep retrying that diversion.
            let redirected = flow == FuelFlow::Returning
                && !entering
                && !locked
                && matches!(
                    mission.current().known(),
                    Some(MissionType::Move | MissionType::Attack)
                );
            let returning = empty
                || (diverting && !redirected)
                || (recall && !locked)
                || needs_return(spent, range, distance);
            // All diversions supersede the remaining route, including a
            // patrol loop. No stale leg should launch after service.
            if returning {
                self.planning_detach_actor(id);
            } else if !locked
                && mission.queued().known().is_none()
                && mission.suspended().known().is_none()
                && matches!(
                    mission.current().known(),
                    Some(MissionType::Move | MissionType::Guard | MissionType::AreaGuard)
                )
                && plane.ammo().is_some_and(|ammo| ammo.current() > 0)
                && self.substrate.entities.attack_target_of(id).is_none()
                && panel(vars, keys, plane, ty, rules).is_some_and(|p| p.loaded == FlightLoad::Air)
                && air_movement::is_high_flying(
                    plane,
                    core.status(),
                    self.map.resolved_terrain.as_ref(),
                    Some((rules, &self.interner)),
                )
            {
                // Check once per flight service interval. A shot of opportunity
                // never replaces the current destination or starts a chase.
                let registry = Some(rules.overlay_registry());
                if let Some(target) =
                    self.direct_greatest_threat(rules, registry, id, ScanMission::AirGuard)
                    && self.fire_weapon_now(
                        id,
                        DirectFireTarget::Acquired(target),
                        0,
                        rules,
                        registry,
                        effects,
                    )
                    && let Some(ammo) = self
                        .substrate
                        .entities
                        .get_mut_if_object_alive(id)
                        .and_then(GameEntity::ammo_mut)
                {
                    // Aircraft settle their ammunition after mission promotion.
                    ammo.begin_release();
                }
            }
            let signal = if entering {
                FuelFlow::Returning
            } else if !returning {
                FuelFlow::Idle
            } else if crate::sim::aircraft::return_to_airfield(self, id, rules, effects) {
                FuelFlow::Returning
            } else {
                if spent == FULL {
                    self.foot_crash(id, None, rules, effects);
                }
                FuelFlow::Holding
            };
            (spent, signal)
        };
        // Once accepted, the landing mission owns this recall. Leaving the
        // request set would issue it again over a later player order.
        if recall && (!airborne || locked || new_flow == FuelFlow::Returning) {
            self.set_module_var(keys.recall, holder, 0);
        }
        if new_used != used {
            self.set_module_var(keys.used, holder, new_used);
        }
        if new_flow != flow {
            self.set_module_var(keys.flow, holder, new_flow as i64);
        }
        true
    }
}

#[cfg(all(test, tests_sim_world_c_o))]
mod tests {
    use super::*;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::command::{Command, CommandRecord};
    use crate::sim::world::PlanningPressRefusal;
    use vera20k_wasm_ext_abi::{VarDecl, Visibility};

    #[test]
    fn cruising_and_holding_have_the_same_endurance_and_allow_a_longer_trip_home() {
        let range = 540 * CELL;
        let large = i64::from(scaled_range(540, Some((500, 500)))) * CELL;
        assert!(burn_interval(range, 14) > burn_interval(large, 14));
        assert!(burn_interval(large, 14) > 0);
        assert!(!needs_return(849_999, range, Some(8 * CELL)));
        assert!(needs_return(850_000, range, Some(8 * CELL)));
        assert!(needs_return(600_000, range, Some(180 * CELL)));
        assert!(!needs_return(600_000, large, Some(180 * CELL)));
        assert!(!needs_return(0, 32 * CELL, Some(CELL)));
        assert!(needs_return(FULL, range, None));
    }

    fn flight_fixture() -> (Simulation, RuleSet, u64, u64) {
        flight_fixture_with(1500, true)
    }

    fn flight_fixture_with(level: i32, controls: bool) -> (Simulation, RuleSet, u64, u64) {
        let mut ini = clear_ground_ini(concat!(
            "[General]\nReloadRate=.06\n[AudioVisual]\nGravity=6\n",
            "[AircraftTypes]\n0=ORCA\n[BuildingTypes]\n0=GAAIRC\n",
            "[GAAIRC]\nStrength=600\nHelipad=yes\nUnitReload=yes\nNumberOfDocks=4\n",
            "HasStupidGuardMode=no\n",
            "[ORCA]\nStrength=150\nSpeed=14\nAmmo=1\nAirportBound=yes\n",
            "SpeedType=Winged\nROT=3\nGuardRange=30\n",
            "Landable=yes\nFighter=yes\nDock=GAAIRC\nPrimary=Ground\n",
            "Locomotor={4A582746-9839-11D1-B709-00A024DDAFD1}\n",
            "[Ground]\nDamage=20\nProjectile=GroundShot\nWarhead=BlimpHE\n",
            "Range=6\nROF=12\nSpeed=110\n[GroundShot]\nROT=60\n",
            "[AAHeatSeeker]\nAA=yes\nAG=no\nROT=80\n",
            "[VehicleTypes]\n0=ZEP\n[ZEP]\nStrength=1000\nConsideredAircraft=yes\n",
            "SpeedType=Hover\nMovementZone=Fly\nJumpJet=yes\nBalloonHover=yes\n",
            "JumpjetHeight=900\nJumpjetClimb=20\nJumpjetNoWobbles=yes\n",
            "Locomotor={92612C46-F71F-11d1-AC9F-006008055BB5}\n",
            "[Clear]\nTrack=100%\n[Warheads]\n0=C4\n1=BlimpHE\n2=SAMWH\n",
            "[SAMWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
            "[BlimpHE]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
            "[C4]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        ));
        // As with the mod's include list, apply aircraft additions as an
        // overlay. Duplicate sections in a single INI keep the first entry.
        ini.merge(&crate::rules::ini_parser::IniFile::from_str(include_str!(
            "../../../../data/Mods/BullionVault/flight.ini"
        )));
        ini.merge(&crate::rules::ini_parser::IniFile::from_str(&format!(
            "[ORCA]\nFlightLevel={level}\n"
        )));
        let rules = RuleSet::from_ini(&ini).unwrap();
        let ty = rules.object("ORCA").unwrap();
        assert!(ty.flight_weapons.is_some() && ty.fuel_range > 0 && ty.airport_bound);
        let mut sim = rival_arena_with_size(&rules, 99, 64);
        let pad = sim
            .spawn_object("GAAIRC", "Americans", 10, 10, 0, &rules)
            .unwrap();
        let jet = sim
            .spawn_object("ORCA", "Americans", 14, 12, 0, &rules)
            .unwrap();
        let ai = sim
            .spawn_object("ORCA", "Russians", 21, 14, 0, &rules)
            .unwrap();
        assert!(sim.flight_panel(jet, &rules).is_none());
        assert_eq!(
            sim.planning_selection_refusal(&[jet], Some(&rules)),
            Some(PlanningPressRefusal::NoAircraft)
        );
        let vars = [
            "FuelUsed",
            "FuelPumping",
            "FlightNext",
            "FlightRecall",
            "FlightBank",
            "FlightAxis",
            "FlightTurn",
            "FlightOrbit",
            "FlightClimb",
            "FlightDive",
        ]
        .map(|name| VarDecl {
            name: name.into(),
            scope: VarScope::Object,
            visibility: Visibility::Private,
            default: 0,
        });
        let vars = if controls {
            vars.as_slice()
        } else {
            &vars[..4]
        };
        sim.ext_modules_mut()
            .declare_vars(std::iter::once((ModuleSource::Mod, vars)));
        assert!(sim.flight_panel(ai, &rules).is_none());
        assert_eq!(
            sim.planning_selection_refusal(&[jet, ai], Some(&rules)),
            Some(PlanningPressRefusal::NoAircraft)
        );
        (sim, rules, pad, jet)
    }

    fn apply_plan(sim: &mut Simulation, rules: &RuleSet, record: CommandRecord) {
        assert!(sim.apply_command(
            "Americans",
            &Command::PlanningRecord { record },
            Some(rules)
        ));
    }

    fn plot(sim: &mut Simulation, rules: &RuleSet, jet: u64, orders: &[Command]) {
        let owner = sim.interner.intern("Americans");
        sim.session.set_current_house_for_test(Some(owner));
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        sim.session.game_options_mut_for_test().short_game = false;
        // The runtime crate runs without a Wasm guest. An idle recorded seat
        // keeps the module phase active so these frames fly and burn fuel.
        sim.ext_modules_mut()
            .recorded_bots_mut()
            .reserve_for_test(&[(0, "Russians".into())]);
        assert_eq!(sim.planning_selection_refusal(&[jet], Some(rules)), None);
        assert_eq!(
            sim.planning_press_refusal(&[jet], [16, 16], Some(rules)),
            None
        );
        for order in orders {
            let record = sim
                .encode_planning_order_record(owner, order, None)
                .unwrap();
            apply_plan(sim, rules, record);
        }
        assert_eq!(sim.planning_paths(owner)[0].cells.len(), orders.len());
    }

    fn leg(jet: u64, x: u16, y: u16) -> Command {
        Command::Move {
            entity_id: jet,
            target_rx: x,
            target_ry: y,
        }
    }

    fn start_route(sim: &mut Simulation, rules: &RuleSet) {
        let owner = sim.interner.intern("Americans");
        let commit = sim.encode_plan_commit_record(owner).unwrap();
        apply_plan(sim, rules, commit);
        sim.publish_planning_commands_for_test();
    }

    fn fly_frame(sim: &mut Simulation, rules: &RuleSet) {
        let grid = sim.map.path_grid.clone();
        let due = sim.take_due_commands();
        sim.advance_tick(
            &due,
            Some(rules),
            grid.as_deref(),
            Some(rules.overlay_registry()),
            67,
        );
    }

    fn arm_jet(sim: &mut Simulation, rules: &RuleSet, jet: u64, load: FlightLoad) {
        let keys = FlightKeys::bind(sim.ext_modules.vars()).unwrap();
        sim.set_module_var(keys.next, Holder::Object(jet), load as i64);
        sim.fit_flight_load(
            jet,
            rules.object("ORCA").unwrap(),
            load,
            rules,
            &mut FrameEffects::default(),
        );
    }

    fn air_contact(sim: &mut Simulation, rules: &RuleSet, house: &str, x: u16, y: u16) -> u64 {
        let id = sim
            .spawn_object_at_height("ZEP", house, x, y, 0, 6, rules)
            .unwrap();
        assert!(sim.substrate.entities.air_spatial_bucket(id).is_some());
        crate::sim::arena_fixture::discover(sim, id);
        let owner = sim.interner.intern("Americans");
        sim.fog.mark_visible_for_owner(owner, x, y);
        id
    }

    fn assert_returning(sim: &Simulation, jet: u64, pad: u64) {
        use crate::sim::components::NavTargetRef;
        let (plane, _, mission) = sim
            .substrate
            .entities
            .get_with_core_and_mission(jet)
            .unwrap();
        assert_eq!(mission.effective().known(), Some(MissionType::Enter));
        assert_eq!(plane.navigation.nav_com(), Some(NavTargetRef::object(pad)));
        assert!(plane.archive_target().is_none());
        assert!(sim.planning_paths(plane.owner()).is_empty());
        assert_eq!(plane.ammo().unwrap().current(), 0);
    }

    fn assert_rearmed(sim: &mut Simulation, rules: &RuleSet, jet: u64, pad: u64) {
        for _ in 0..1500 {
            fly_frame(sim, rules);
            let (plane, status) = sim.substrate.entities.get_with_status(jet).unwrap();
            if plane.ammo().unwrap().current() > 0 {
                assert!(plane.seldom.radio_contacts.contains(pad));
                assert_eq!(
                    air_movement::current_fly_height(
                        plane,
                        status.on_bridge(),
                        sim.map.resolved_terrain.as_ref()
                    ),
                    0
                );
                return;
            }
        }
        let plane = sim.substrate.entities.get(jet).unwrap();
        panic!(
            "did not rearm at {pad}, location={:?}, nav={:?}, mission={:?}",
            plane.position,
            plane.navigation.nav_com(),
            sim.substrate.entities.mission(jet).unwrap().effective()
        );
    }

    #[test]
    fn a_banked_holding_pattern_keeps_the_aircrafts_cruise_speed() {
        use crate::sim::combat::TargetKind;
        use crate::util::fixed_math::ra2_speed_to_leptons_per_frame;
        let (mut sim, rules, _, jet) = flight_fixture();
        let cruise = ra2_speed_to_leptons_per_frame(rules.object("ORCA").unwrap().speed);
        let bank = flight_var(sim.ext_modules.vars(), "FlightBank").unwrap();
        let holder = Holder::Object(jet);
        plot(&mut sim, &rules, jet, &[leg(jet, 38, 25)]);
        start_route(&mut sim, &rules);
        assert!((0..600).any(|_| {
            fly_frame(&mut sim, &rules);
            sim.substrate.entities.get(jet).unwrap().archive_target()
                == Some(TargetKind::Cell(38, 25))
        }));

        let mut banked = false;
        for _ in 0..360 {
            fly_frame(&mut sim, &rules);
            let plane = sim.substrate.entities.get(jet).unwrap();
            let fly = plane.locomotor.as_ref().unwrap().fly_runtime().unwrap();
            banked |= sim.ext_modules.vars().read(bank, Some(holder)).0.abs() > 400;
            assert_eq!(
                air_movement::current_fly_speed(cruise, fly.current_speed()),
                cruise
            );
        }
        assert!(banked);
    }

    #[test]
    fn aa_patrol_uses_the_loaded_missile_range_before_ranking_targets() {
        use crate::sim::combat::TargetKind;
        use crate::sim::projectile::ProjectileTarget;
        let (mut sim, rules, _, jet) = flight_fixture();
        assert_eq!(
            rules.weapon("VIntercept").unwrap().range_leptons,
            13 * 256 + 128
        );
        arm_jet(&mut sim, &rules, jet, FlightLoad::Air);
        sim.substrate
            .entities
            .get_mut(jet)
            .unwrap()
            .position
            .set_exact_z_leptons_for_test(Some(1500));
        let owner = sim.interner.intern("Americans");
        sim.session.set_current_house_for_test(Some(owner));
        let registry = Some(rules.overlay_registry());
        // The jet starts at (14,12). The first contact is inside its
        // 30-cell guard range but outside the missile's reach.
        air_contact(&mut sim, &rules, "Russians", 30, 12);
        assert_eq!(
            sim.direct_greatest_threat(&rules, registry, jet, ScanMission::AirGuard),
            None
        );
        let foe = air_contact(&mut sim, &rules, "Russians", 26, 12);
        assert_eq!(
            sim.direct_greatest_threat(&rules, registry, jet, ScanMission::AirGuard),
            Some(TargetKind::Entity(foe))
        );
        sim.session.set_binary_frame_for_test(INTERVAL);
        sim.service_flight(jet, &rules, &mut FrameEffects::default());
        assert!(sim.projectiles.iter().any(|(_, missile)| {
            missile.source_id() == jet && missile.target() == ProjectileTarget::Entity(foe)
        }));
    }

    #[test]
    fn aa_patrol_fires_at_a_cloaked_aircraft_only_under_sensor_coverage() {
        use crate::sim::cloak_disguise::CloakRuntime;
        use crate::sim::combat::TargetKind;
        use crate::sim::projectile::ProjectileTarget;
        let (mut sim, rules, _, jet) = flight_fixture();
        arm_jet(&mut sim, &rules, jet, FlightLoad::Air);
        sim.substrate
            .entities
            .get_mut(jet)
            .unwrap()
            .position
            .set_exact_z_leptons_for_test(Some(1500));
        let owner = sim.interner.intern("Americans");
        sim.session.set_current_house_for_test(Some(owner));
        sim.fog = crate::sim::vision::FogState::new(64, 64);
        let foe = air_contact(&mut sim, &rules, "Russians", 20, 12);
        let mut cloak = CloakRuntime::new(0);
        cloak.set_state_for_test(2);
        sim.substrate
            .entities
            .get_mut(foe)
            .unwrap()
            .set_cloak_for_test(Some(Box::new(cloak)));
        sim.session.set_binary_frame_for_test(INTERVAL);
        sim.service_flight(jet, &rules, &mut FrameEffects::default());
        assert!(sim.projectiles.iter().next().is_none());
        sim.fog.increment_sensor_at(owner, 20, 12);
        sim.session.set_binary_frame_for_test(INTERVAL * 2);
        assert_eq!(
            sim.direct_greatest_threat(
                &rules,
                Some(rules.overlay_registry()),
                jet,
                ScanMission::AirGuard
            ),
            Some(TargetKind::Entity(foe))
        );
        // A module's direct command still has no sensor context.
        assert!(!sim.fire_weapon_now(
            jet,
            TargetKind::Entity(foe),
            0,
            &rules,
            Some(rules.overlay_registry()),
            &mut FrameEffects::default()
        ));
        sim.service_flight(jet, &rules, &mut FrameEffects::default());
        assert!(sim.projectiles.iter().any(|(_, missile)| {
            missile.source_id() == jet && missile.target() == ProjectileTarget::Entity(foe)
        }));
    }

    #[test]
    fn last_aa_missile_diverts_a_route_or_holding_pattern_to_rearm() {
        use crate::sim::combat::TargetKind;
        use crate::sim::projectile::ProjectileTarget;
        for holding in [false, true] {
            let (mut sim, rules, pad, jet) = flight_fixture();
            arm_jet(&mut sim, &rules, jet, FlightLoad::Air);
            let station = TargetKind::Cell(49, 37);
            plot(&mut sim, &rules, jet, &[leg(jet, 30, 16), leg(jet, 49, 37)]);
            start_route(&mut sim, &rules);
            let ready = (0..800).any(|_| {
                fly_frame(&mut sim, &rules);
                let plane = sim.substrate.entities.get(jet).unwrap();
                if holding {
                    plane.archive_target() == Some(station)
                } else {
                    plane.position.rx() >= 24
                }
            });
            assert!(ready);
            let plane = sim.substrate.entities.get(jet).unwrap();
            assert_eq!(plane.ammo().unwrap().current(), 1);
            let (x, y) = (plane.position.rx(), plane.position.ry());
            let friendly = air_contact(&mut sim, &rules, "Americans", x + 1, y + 1);
            air_contact(&mut sim, &rules, "Russians", x - 16, y);
            for _ in 0..=INTERVAL {
                fly_frame(&mut sim, &rules);
            }
            let plane = sim.substrate.entities.get(jet).unwrap();
            assert_eq!(plane.ammo().unwrap().current(), 1);
            let foe = air_contact(&mut sim, &rules, "Russians", x + 5, y);
            let launched = (0..=INTERVAL * 2).any(|_| {
                fly_frame(&mut sim, &rules);
                sim.projectiles.iter().any(|(_, missile)| {
                    missile.source_id() == jet && missile.target() == ProjectileTarget::Entity(foe)
                })
            });
            assert!(launched, "holding={holding}, contact={foe}");
            let plane = sim.substrate.entities.get(jet).unwrap();
            assert_eq!(plane.ammo().unwrap().current(), 0);
            assert_eq!(sim.substrate.entities.attack_target_of(jet), None);
            let used = FlightKeys::bind(sim.ext_modules.vars()).unwrap().used;
            let spent = sim
                .ext_modules
                .vars()
                .read(used, Some(Holder::Object(jet)))
                .0;
            fly_frame(&mut sim, &rules);
            assert_returning(&sim, jet, pad);
            assert_eq!(
                sim.ext_modules
                    .vars()
                    .read(used, Some(Holder::Object(jet)))
                    .0,
                spent
            );
            let health = |sim: &Simulation, id| {
                sim.substrate
                    .entities
                    .get_with_core(id)
                    .unwrap()
                    .1
                    .health()
                    .current()
            };
            assert!(
                (0..90).any(|_| {
                    fly_frame(&mut sim, &rules);
                    health(&sim, foe) < 1000
                }),
                "the homing missile must reach the enemy, holding={holding}"
            );
            assert_eq!(health(&sim, friendly), 1000);
            assert_rearmed(&mut sim, &rules, jet, pad);
        }
    }

    #[test]
    fn aa_missile_stays_on_the_pad_and_respects_recall_and_current_load() {
        for (load, recall, low) in [
            (FlightLoad::Air, true, false),
            (FlightLoad::Air, false, true),
            (FlightLoad::Ground, false, false),
            (FlightLoad::Bomb, false, false),
        ] {
            let (mut sim, rules, _, jet) = flight_fixture();
            arm_jet(&mut sim, &rules, jet, load);
            let keys = FlightKeys::bind(sim.ext_modules.vars()).unwrap();
            let holder = Holder::Object(jet);
            sim.set_module_var(keys.next, holder, FlightLoad::Air as i64);
            air_contact(&mut sim, &rules, "Russians", 18, 12);
            sim.service_flight(jet, &rules, &mut FrameEffects::default());
            assert!(sim.projectiles.iter().next().is_none());
            sim.substrate
                .entities
                .get_mut(jet)
                .unwrap()
                .position
                .set_exact_z_leptons_for_test(Some(1500));
            if low {
                sim.set_module_var(keys.used, holder, 900_000);
            }
            if recall {
                sim.set_module_var(keys.recall, holder, 1);
            }
            sim.session.set_binary_frame_for_test(INTERVAL);
            sim.service_flight(jet, &rules, &mut FrameEffects::default());
            assert!(sim.projectiles.iter().next().is_none());
            let ammo = sim.substrate.entities.get(jet).unwrap().ammo().unwrap();
            assert_eq!(ammo.current(), 1);
            assert!(!ammo.release_pending());
        }
    }

    #[test]
    fn bomb_runs_support_loadout_only_modules_and_low_flight_levels() {
        for (level, controls) in [(1500, false), (320, true), (500, true)] {
            let (mut sim, rules, _, jet) = flight_fixture_with(level, controls);
            arm_jet(&mut sim, &rules, jet, FlightLoad::Bomb);
            let strike = Command::ForceAttackCell {
                attacker_id: jet,
                target_rx: 39,
                target_ry: 21,
            };
            plot(&mut sim, &rules, jet, &[leg(jet, 26, 16), strike]);
            start_route(&mut sim, &rules);
            let (pos, velocity) = (0..1000)
                .find_map(|_| {
                    fly_frame(&mut sim, &rules);
                    sim.projectiles
                        .iter()
                        .find(|(_, p)| p.source_id() == jet && p.collision().dropping)
                        .map(|(_, p)| (p.position(), p.velocity().integer_projection()))
                })
                .unwrap_or_else(|| panic!("no drop at level {level}, controls={controls}"));
            let distance = crate::sim::cell_kernel::native_xy_distance(
                pos.x - (39 * 256 + 128),
                pos.y - (21 * 256 + 128),
            );
            if controls {
                assert!(
                    velocity.x > 0 && distance > 256,
                    "{level}: {pos:?} {velocity:?}"
                );
            } else {
                assert_eq!((velocity.x, velocity.y), (0, 0));
                assert!(velocity.z < 0 && distance < 256, "{pos:?} {velocity:?}");
            }
        }
    }

    #[test]
    fn last_bomb_cancels_the_exit_waypoint_and_finishes_the_pull_up_on_return() {
        let (mut sim, rules, pad, jet) = flight_fixture();
        let climb = flight_var(sim.ext_modules.vars(), "FlightClimb").unwrap();
        let keys = FlightKeys::bind(sim.ext_modules.vars()).unwrap();
        let holder = Holder::Object(jet);
        arm_jet(&mut sim, &rules, jet, FlightLoad::Bomb);
        let strike = Command::ForceAttackCell {
            attacker_id: jet,
            target_rx: 39,
            target_ry: 21,
        };
        plot(
            &mut sim,
            &rules,
            jet,
            &[leg(jet, 26, 16), strike, leg(jet, 49, 37)],
        );
        start_route(&mut sim, &rules);
        let mut inbound = false;
        let mut arc = Vec::new();
        for _ in 0..1000 {
            fly_frame(&mut sim, &rules);
            let plane = sim.substrate.entities.get(jet).unwrap();
            inbound |=
                plane.position.rx().abs_diff(26) <= 3 && plane.position.ry().abs_diff(16) <= 3;
            if let Some((_, bomb)) = sim
                .projectiles
                .iter()
                .find(|(_, p)| p.source_id() == jet && p.collision().dropping)
            {
                assert!(inbound);
                arc.push((bomb.position(), bomb.velocity().integer_projection()));
            } else if !arc.is_empty() {
                assert!(inbound && plane.ammo().unwrap().current() == 0);
                assert!(arc.len() >= 4, "the bomb must travel visibly before impact");
                let (first, velocity) = arc[0];
                let last = arc.last().unwrap().0;
                let distance = |p: crate::sim::projectile::ProjectileCoord| {
                    crate::sim::cell_kernel::native_xy_distance(
                        p.x - (39 * 256 + 128),
                        p.y - (21 * 256 + 128),
                    )
                };
                assert!(
                    distance(first) > 256 && distance(last) < 256,
                    "drop from {first:?} to {last:?}"
                );
                assert!(velocity.z < 0 && velocity.x > 0);
                for pair in arc.windows(2) {
                    let [(prev, v0), (now, v1)] = [pair[0], pair[1]];
                    assert_eq!((now.x - prev.x, now.y - prev.y), (velocity.x, velocity.y));
                    assert!(now.z < prev.z && v1.z < v0.z);
                }
                assert_returning(&sim, jet, pad);
                assert!(sim.ext_modules.vars().read(keys.used, Some(holder)).0 > 0);
                assert!(sim.ext_modules.vars().read(climb, Some(holder)).0 > 0);
                assert_rearmed(&mut sim, &rules, jet, pad);
                return;
            }
        }
        let plane = sim.substrate.entities.get(jet).unwrap();
        panic!(
            "inbound={inbound} arc={arc:?} pos={:?} nav={:?} mission={:?} path={:?}",
            plane.position,
            plane.navigation.nav_com(),
            sim.substrate.entities.mission(jet).unwrap().effective(),
            sim.planning_paths(plane.owner())
        );
    }

    #[test]
    fn last_ground_missile_sends_the_jet_home_with_fuel_remaining() {
        let (mut sim, rules, pad, jet) = flight_fixture();
        let target = sim
            .spawn_object("GAAIRC", "Russians", 39, 21, 0, &rules)
            .unwrap();
        crate::sim::arena_fixture::discover(&mut sim, target);
        let owner = sim.interner.intern("Americans");
        sim.fog.mark_visible_for_owner(owner, 39, 21);
        let strike = Command::Attack {
            attacker_id: jet,
            target_id: target,
        };
        plot(
            &mut sim,
            &rules,
            jet,
            &[leg(jet, 26, 16), strike, leg(jet, 49, 37)],
        );
        start_route(&mut sim, &rules);
        assert!((0..800).any(|_| {
            fly_frame(&mut sim, &rules);
            sim.substrate
                .entities
                .get(jet)
                .unwrap()
                .ammo()
                .unwrap()
                .is_empty()
        }));
        fly_frame(&mut sim, &rules);
        assert_returning(&sim, jet, pad);
        assert_rearmed(&mut sim, &rules, jet, pad);
    }

    fn returning_flight(panel_recall: bool) -> (Simulation, RuleSet, u64, u64) {
        use crate::sim::combat::TargetKind;
        let (mut sim, rules, pad, jet) = flight_fixture();
        let keys = FlightKeys::bind(sim.ext_modules.vars()).unwrap();
        let holder = Holder::Object(jet);
        plot(&mut sim, &rules, jet, &[leg(jet, 49, 37)]);
        start_route(&mut sim, &rules);
        assert!((0..400).any(|_| {
            fly_frame(&mut sim, &rules);
            sim.substrate.entities.get(jet).unwrap().position.rx() >= 25
        }));
        if panel_recall {
            sim.set_module_var(keys.recall, holder, 1);
        } else {
            let dock = Command::clicked_mission(jet, MissionType::Enter, TargetKind::Entity(pad));
            assert!(sim.apply_command("Americans", &dock, Some(&rules)));
        }
        for _ in 0..=2 * INTERVAL {
            fly_frame(&mut sim, &rules);
        }
        assert_eq!(
            FuelFlow::from_var(sim.ext_modules.vars().read(keys.flow, Some(holder)).0),
            FuelFlow::Returning
        );
        (sim, rules, pad, jet)
    }

    #[test]
    fn a_new_strike_can_interrupt_a_manual_return_and_still_rearm() {
        use crate::sim::projectile::ProjectileTarget;
        for panel_recall in [false, true] {
            let (mut sim, rules, pad, jet) = returning_flight(panel_recall);
            let target = sim
                .spawn_object("GAAIRC", "Russians", 39, 21, 0, &rules)
                .unwrap();
            crate::sim::arena_fixture::discover(&mut sim, target);
            let owner = sim.interner.intern("Americans");
            sim.fog.mark_visible_for_owner(owner, 39, 21);
            let strike = Command::Attack {
                attacker_id: jet,
                target_id: target,
            };
            assert!(sim.apply_command("Americans", &strike, Some(&rules)));
            // Missile launch precedes the attack mission's ammunition charge.
            let mut fired = false;
            assert!(
                (0..500).any(|_| {
                    fly_frame(&mut sim, &rules);
                    fired |= sim.projectiles.iter().any(|(_, missile)| {
                        missile.source_id() == jet
                            && missile.target() == ProjectileTarget::Entity(target)
                    });
                    sim.substrate
                        .entities
                        .get(jet)
                        .unwrap()
                        .ammo()
                        .unwrap()
                        .is_empty()
                }),
                "panel_recall={panel_recall}"
            );
            assert!(fired, "panel_recall={panel_recall}");
            fly_frame(&mut sim, &rules);
            assert_returning(&sim, jet, pad);
            assert_rearmed(&mut sim, &rules, jet, pad);
        }
    }

    #[test]
    fn redirecting_a_returning_jet_requires_ammunition_and_fuel() {
        for (empty, low) in [(false, false), (true, false), (false, true)] {
            let (mut sim, rules, _, jet) = returning_flight(false);
            if empty {
                sim.substrate
                    .entities
                    .get_mut(jet)
                    .unwrap()
                    .ammo_mut()
                    .unwrap()
                    .decrease_by(1);
            }
            if low {
                let keys = FlightKeys::bind(sim.ext_modules.vars()).unwrap();
                sim.set_module_var(keys.used, Holder::Object(jet), 900_000);
            }
            assert!(sim.apply_command("Americans", &leg(jet, 42, 26), Some(&rules)));
            for _ in 0..=2 * INTERVAL {
                fly_frame(&mut sim, &rules);
            }
            let mission = sim
                .substrate
                .entities
                .mission(jet)
                .unwrap()
                .effective()
                .known();
            let expected = if empty || low {
                MissionType::Enter
            } else {
                MissionType::Move
            };
            assert_eq!(mission, Some(expected), "empty={empty}, low={low}");
        }
    }

    #[test]
    fn recall_supersedes_a_jet_waypoint_already_in_the_command_queue() {
        use crate::sim::components::NavTargetRef;
        let (mut sim, rules, pad, jet) = flight_fixture();
        sim.substrate
            .entities
            .get_mut(jet)
            .unwrap()
            .position
            .set_exact_z_leptons_for_test(Some(1500));
        sim.substrate.set_aircraft_dock(jet, Some(pad));
        // A leg published at frame 29 becomes due at 30. The fuel check
        // runs before that frame's command dispatch.
        sim.session.set_binary_frame_for_test(29);
        plot(&mut sim, &rules, jet, &[leg(jet, 30, 14)]);
        start_route(&mut sim, &rules);
        assert!(sim.take_frame_commands_for_test().is_empty());
        let keys = FlightKeys::bind(sim.ext_modules.vars()).unwrap();
        sim.set_module_var(keys.recall, Holder::Object(jet), 1);
        sim.session.set_binary_frame_for_test(30);
        sim.service_flight(jet, &rules, &mut FrameEffects::default());
        let commands = sim.take_frame_commands_for_test();
        assert_eq!(commands.len(), 1);
        assert!(!sim.apply_command("Americans", &commands[0].payload, Some(&rules)));
        let (plane, _, mission) = sim
            .substrate
            .entities
            .get_with_core_and_mission(jet)
            .unwrap();
        assert_eq!(mission.effective().known(), Some(MissionType::Enter));
        assert_eq!(plane.navigation.nav_com(), Some(NavTargetRef::object(pad)));
    }

    #[test]
    fn jet_waypoint_loop_yields_to_recall_and_low_fuel() {
        for manual in [false, true] {
            let (mut sim, rules, _, jet) = flight_fixture();
            let owner = sim.interner.intern("Americans");
            let cells = [(30, 14), (35, 32), (13, 30)];
            plot(&mut sim, &rules, jet, &cells.map(|(x, y)| leg(jet, x, y)));
            let connect = sim
                .encode_plan_connect_record(owner, jet, cells[0])
                .unwrap();
            apply_plan(&mut sim, &rules, connect);
            start_route(&mut sim, &rules);
            assert_eq!(sim.planning_paths(owner)[0].loop_start, Some(0));
            for (x, y) in cells.into_iter().chain([cells[0]]) {
                let reached = (0..450).any(|_| {
                    fly_frame(&mut sim, &rules);
                    let pos = &sim.substrate.entities.get(jet).unwrap().position;
                    pos.rx().abs_diff(x) <= 3 && pos.ry().abs_diff(y) <= 3
                });
                assert!(
                    reached,
                    "missed ({x}, {y}) path={:?} pos={:?}",
                    sim.planning_paths(owner),
                    sim.substrate.entities.get(jet).unwrap().position
                );
            }
            let keys = FlightKeys::bind(sim.ext_modules.vars()).unwrap();
            let holder = Holder::Object(jet);
            assert!((1..850_000).contains(&sim.ext_modules.vars().read(keys.used, Some(holder)).0));
            let (key, value) = if manual {
                (keys.recall, 1)
            } else {
                (keys.used, 900_000)
            };
            sim.set_module_var(key, holder, value);
            for _ in 0..=INTERVAL {
                fly_frame(&mut sim, &rules);
            }
            assert!(sim.planning_paths(owner).is_empty());
            assert!(matches!(
                FuelFlow::from_var(sim.ext_modules.vars().read(keys.flow, Some(holder)).0),
                FuelFlow::Returning | FuelFlow::Holding
            ));
        }
    }

    #[test]
    fn airfield_destruction_releases_inbound_flights_but_still_destroys_parked_jets() {
        use crate::sim::combat::{
            EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags, world_receiver,
        };
        let (mut sim, rules, pad, jet) = flight_fixture();
        let parked = sim
            .spawn_object("ORCA", "Americans", 11, 10, 0, &rules)
            .unwrap();
        sim.substrate
            .entities
            .get_mut(jet)
            .unwrap()
            .position
            .set_exact_z_leptons_for_test(Some(1500));
        for id in [jet, parked] {
            sim.substrate
                .entities
                .get_mut(id)
                .unwrap()
                .seldom
                .radio_contacts
                .insert(pad)
                .unwrap();
            sim.substrate
                .entities
                .get_mut(pad)
                .unwrap()
                .seldom
                .radio_contacts
                .insert(id)
                .unwrap();
        }
        let event = EntityDamageEvent::direct_receiver(
            pad,
            2000,
            0,
            RAD_NO_ATTACKER,
            None,
            sim.interner.intern("C4"),
            ReceiverCallFlags {
                ignore_defenses: true,
                arg6: true,
            },
        );
        world_receiver::commit_entities(
            &mut sim,
            &mut world_receiver::ReceiverRun::default(),
            &[event],
            None,
            &rules,
            Some(crate::sim::tiberium::test_support::overlay_registry()),
            &mut Vec::new(),
        );
        assert!(!sim.substrate.entities.is_alive(pad));
        assert!(!sim.substrate.entities.is_alive(parked));
        assert!(sim.substrate.entities.is_alive(jet));
        let flying = sim.substrate.entities.get(jet).unwrap();
        assert!(!flying.crash.is_crashing());
        assert!(!flying.seldom.radio_contacts.contains(pad));
        sim.substrate
            .entities
            .get_mut(jet)
            .unwrap()
            .ammo_mut()
            .unwrap()
            .decrease_by(1);
        sim.session.set_binary_frame_for_test(1);
        sim.service_flight(jet, &rules, &mut FrameEffects::default());
        let keys = FlightKeys::bind(sim.ext_modules.vars()).unwrap();
        let flow = sim
            .ext_modules
            .vars()
            .read(keys.flow, Some(Holder::Object(jet)))
            .0;
        assert_eq!(FuelFlow::from_var(flow), FuelFlow::Holding);
        let replacement = sim
            .spawn_object("GAAIRC", "Americans", 16, 15, 0, &rules)
            .unwrap();
        sim.session.set_binary_frame_for_test(INTERVAL);
        sim.service_flight(jet, &rules, &mut FrameEffects::default());
        assert_returning(&sim, jet, replacement);
    }

    #[test]
    fn locked_jet_discards_manual_recall_but_respects_the_fuel_reserve() {
        let (mut sim, rules, _, jet) = flight_fixture();
        sim.substrate
            .entities
            .get_mut(jet)
            .unwrap()
            .position
            .set_exact_z_leptons_for_test(Some(1500));
        let keys = FlightKeys::bind(sim.ext_modules.vars()).unwrap();
        let holder = Holder::Object(jet);
        let mut effects = FrameEffects::default();
        sim.add_module_modifier(
            &rules,
            &mut effects,
            Modifier {
                target: jet,
                stat: Stat::IgnoreOrders,
                op: ModifierOp::Override,
                value: 1,
                expires: None,
                source: 0,
                group: 99,
                origin: ModuleSource::Mod,
            },
        )
        .unwrap();
        sim.set_module_var(keys.recall, holder, 1);
        sim.session.set_binary_frame_for_test(INTERVAL);
        sim.service_flight(jet, &rules, &mut effects);
        let read = |sim: &Simulation, key| sim.ext_modules.vars().read(key, Some(holder)).0;
        assert_eq!(read(&sim, keys.recall), 0);
        assert_eq!(read(&sim, keys.flow), FuelFlow::Idle as i64);
        sim.set_module_var(keys.used, holder, 900_000);
        sim.session.set_binary_frame_for_test(2 * INTERVAL);
        sim.service_flight(jet, &rules, &mut effects);
        assert!(matches!(
            FuelFlow::from_var(read(&sim, keys.flow)),
            FuelFlow::Returning | FuelFlow::Holding
        ));
    }

    #[test]
    fn only_the_docked_human_jet_swaps_weapons_and_refuels() {
        let (mut sim, rules, pad, jet) = flight_fixture();
        let keys = FlightKeys::bind(sim.ext_modules.vars()).unwrap();
        let holder = Holder::Object(jet);
        let mut effects = FrameEffects::default();
        sim.set_module_var(keys.next, holder, FlightLoad::Air as i64);
        sim.session.set_binary_frame_for_test(INTERVAL);
        sim.service_flight(jet, &rules, &mut effects);
        assert_eq!(
            sim.flight_panel(jet, &rules).unwrap().loaded,
            FlightLoad::Ground
        );
        sim.substrate
            .entities
            .get_mut(jet)
            .unwrap()
            .seldom
            .radio_contacts
            .insert(pad)
            .unwrap();
        sim.substrate
            .entities
            .get_mut(pad)
            .unwrap()
            .seldom
            .radio_contacts
            .insert(jet)
            .unwrap();
        sim.service_flight(jet, &rules, &mut effects);
        let equipped = |s: &Simulation| s.substrate.entities.get(jet).unwrap().module_weapon(0);
        assert_eq!(
            equipped(&sim),
            Some(rules.weapon_index("VIntercept").unwrap())
        );
        // The radio connection can already exist on final approach.
        sim.substrate
            .entities
            .get_mut(jet)
            .unwrap()
            .position
            .set_exact_z_leptons_for_test(Some(1500));
        sim.set_module_var(keys.next, holder, FlightLoad::Bomb as i64);
        sim.service_flight(jet, &rules, &mut effects);
        let panel = sim.flight_panel(jet, &rules).unwrap();
        assert_eq!(
            (panel.loaded, panel.next),
            (FlightLoad::Air, FlightLoad::Bomb)
        );
        assert!(sim.ext_modules.vars().read(keys.used, Some(holder)).0 > 0);
        sim.substrate
            .entities
            .get_mut(jet)
            .unwrap()
            .position
            .set_exact_z_leptons_for_test(Some(0));
        sim.service_flight(jet, &rules, &mut effects);
        assert_eq!(
            equipped(&sim),
            Some(rules.weapon_index("VStrikeBomb").unwrap())
        );
        assert_eq!(sim.ext_modules.vars().read(keys.used, Some(holder)).0, 0);
        sim.set_module_var(keys.next, holder, FlightLoad::Ground as i64);
        sim.service_flight(jet, &rules, &mut effects);
        assert_eq!(equipped(&sim), None);
    }
}
