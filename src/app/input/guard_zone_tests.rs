//! Guard zone tests: ground area defense, en-route attack-move and ranged
//! standoff, continuous air patrol, air rearm and automatic return to patrol,
//! threat priority (AA first for aircraft), overkill prevention / fire
//! distribution, production building guard auto-enrollment, temporary
//! uncontrollability resilience, visibility/hostility filtering, and world reset.

use super::{
    AIR_WAYPOINT_ADVANCE_CELLS, AirFacts, AirGuard, AirPhase, CHECK_INTERVAL,
    GROUND_HOLD_RADIUS_CELLS, GUARD_RADIUS_CELLS, GroundFacts, GroundGuard, GroundPhase,
    GuardAction, GuardZoneState, ORDER_GRACE_TICKS, assignment_for, cancel_for_commands,
    factory_guard_for, support_guards_for, within,
};
use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::command::Command;
use crate::sim::house_state::HouseState;
use crate::sim::mission::MissionType;
use crate::sim::movement::air_movement;
use crate::sim::world::Simulation;

const CENTER: (u16, u16) = (30, 30);

const SIM_RULES: &str = "\
[General]
FlightLevel=1500
ReloadRate=.15

[Clear]
Buildable=yes
Foot=100%
Track=100%
Wheel=100%
Hover=100%
Winged=100%
Float=0%
Amphibious=100%

[InfantryTypes]
0=E1

[VehicleTypes]
0=MTNK
1=VICTIM
2=SIEGE

[AircraftTypes]
0=ORCA

[BuildingTypes]
0=GAAIRC
1=GAWEAP
2=PATRIOT
3=NAMISL
4=CAAIRP
5=NAMISL_MULTI

[SuperWeaponTypes]
0=NukeSpecial
1=ParaDropSpecial

[NukeSpecial]
Type=MultiMissile
RechargeTime=0.05
IsPowered=no

[ParaDropSpecial]
Type=ParaDrop
RechargeTime=0.05
IsPowered=no

[MTNK]
Strength=400
Cost=700
Speed=7
Primary=TankGun
Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}
Sight=8
GuardRange=6
CanAttackMove=yes
LegalTarget=yes

[SIEGE]
Strength=200
Cost=1200
Speed=5
Primary=SiegeGun
Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}
Sight=10
GuardRange=10
CanAttackMove=yes
LegalTarget=yes

[VICTIM]
Strength=1000
Cost=500
Speed=4
Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}
Sight=5
LegalTarget=yes

[E1]
Strength=60
Cost=200
Speed=4
Primary=TankGun
LegalTarget=yes

[ORCA]
Strength=150
Cost=1200
Speed=14
Ammo=1
Landable=yes
AirportBound=yes
Fighter=yes
Primary=AirMissile
Dock=GAAIRC
Sight=8
LegalTarget=yes
Locomotor={4A582746-9839-11D1-B709-00A024DDAFD1}

[GAAIRC]
Strength=1000
Foundation=2x2
Factory=AircraftType
Helipad=yes
UnitReload=yes
NumberOfDocks=4
HasStupidGuardMode=no
Sight=6
LegalTarget=yes

[GAWEAP]
Strength=1000
Foundation=2x2
Factory=UnitType
Sight=6
LegalTarget=yes

[PATRIOT]
Strength=120
Cost=1000
Foundation=1x1
Primary=AAMissile
Sight=8
LegalTarget=yes

[NAMISL]
Strength=1000
Foundation=2x2
SuperWeapon=NukeSpecial
Sight=6
LegalTarget=yes

[NAMISL_MULTI]
Strength=1000
Foundation=2x2
SuperWeapon=NukeSpecial
SuperWeaponPerBuilding=yes
BuildLimit=4
Sight=6
LegalTarget=yes

[CAAIRP]
Strength=1000
Foundation=2x2
SuperWeapon=ParaDropSpecial
Sight=6
LegalTarget=yes

[TankGun]
Damage=40
Range=5
ROF=30
Speed=40
Projectile=Shell
Warhead=StdWH

[SiegeGun]
Damage=100
Range=10
ROF=45
Speed=40
Projectile=Shell
Warhead=StdWH

[AirMissile]
Damage=120
Range=6
ROF=30
Speed=40
Projectile=AirShot
Warhead=StdWH

[AAMissile]
Damage=60
Range=9
ROF=25
Speed=50
Projectile=AAShot
Warhead=StdWH

[Shell]
Inviso=yes
AG=yes

[AirShot]
Inviso=yes
AG=yes

[AAShot]
Inviso=yes
AA=yes
AG=no

[StdWH]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
";

fn ground_facts(cell: (u16, u16), mission: Option<MissionType>) -> GroundFacts {
    GroundFacts {
        cell,
        mission,
        has_nav_com: false,
        current_target: None,
        is_moving: false,
        can_attack_move: true,
        hold_radius: GROUND_HOLD_RADIUS_CELLS,
        far_from_zone: false,
        target_in_leash: None,
        nearest_enemy: None,
    }
}

fn air_facts(cell: (u16, u16), mission: Option<MissionType>, ammo_current: i32) -> AirFacts {
    AirFacts {
        cell,
        mission,
        height: 1500,
        is_moving: true,
        finite_ammo: true,
        ammo_current,
        ammo_max: 2,
        in_radio_contact: false,
        target_in_leash: None,
        nearest_enemy: None,
        preferred_dock: Some(99),
    }
}

fn sample_orbit(center: (u16, u16)) -> [(u16, u16); 6] {
    [
        (center.0 + 5, center.1),
        (center.0 + 3, center.1 + 4),
        (center.0 - 3, center.1 + 4),
        (center.0 - 5, center.1),
        (center.0 - 3, center.1 - 4),
        (center.0 + 3, center.1 - 4),
    ]
}

#[test]
fn ground_guard_moves_to_zone_engages_intruders_and_returns_when_cleared() {
    let mut guard = GroundGuard::new(10, CENTER, CENTER, 0);

    // Far from the guard zone: attack-move to the guard post (even if a far
    // enemy exists, AttackMove fights enemies encountered along the road).
    let mut far = ground_facts((10, 10), Some(MissionType::Guard));
    far.far_from_zone = true;
    far.nearest_enemy = Some(99);
    assert_eq!(guard.step(&far, 4), GuardAction::AttackMove(CENTER));
    assert_eq!(guard.phase, GroundPhase::MovingToZone);

    // Arrives near the guard post: switches to native AreaGuard.
    assert_eq!(
        guard.step(&ground_facts((29, 30), Some(MissionType::Guard)), 28),
        GuardAction::AreaGuard(CENTER)
    );
    assert_eq!(guard.phase, GroundPhase::Guarding);

    // Enemy enters the guard zone: immediately engages it.
    let mut intruder = ground_facts((29, 30), Some(MissionType::AreaGuard));
    intruder.nearest_enemy = Some(42);
    assert_eq!(guard.step(&intruder, 32), GuardAction::Attack(42));
    assert_eq!(guard.phase, GroundPhase::Engaging { target: 42 });

    // While actively attacking the intruder within leash, do not spam Attack.
    let mut fighting = ground_facts((36, 30), Some(MissionType::Attack));
    fighting.current_target = Some(42);
    fighting.target_in_leash = Some(42);
    assert_eq!(guard.step(&fighting, 36), GuardAction::None);

    // Once the intruder dies or flees beyond leash and the unit strayed outside
    // the hold radius, return to the guard post.
    let cleared = ground_facts((38, 30), Some(MissionType::Guard));
    assert_eq!(guard.step(&cleared, 40), GuardAction::AttackMove(CENTER));
    assert_eq!(guard.phase, GroundPhase::MovingToZone);
}

#[test]
fn ranged_ground_guard_holds_standoff_distance_at_zone_perimeter() {
    let mut guard = GroundGuard::new(11, CENTER, CENTER, 0);
    // Ranged siege unit (hold_radius = GUARD_RADIUS_CELLS = 8) standing 7 cells
    // from CENTER should hold AreaGuard rather than diving into the zone center.
    let mut standoff = ground_facts((CENTER.0 - 7, CENTER.1), Some(MissionType::Guard));
    standoff.hold_radius = GUARD_RADIUS_CELLS;
    assert_eq!(guard.step(&standoff, 4), GuardAction::AreaGuard(CENTER));
    assert_eq!(guard.phase, GroundPhase::Guarding);
}

#[test]
fn air_guard_orbits_attacks_rearms_to_full_and_resumes_patrol() {
    let orbit = sample_orbit(CENTER);
    let mut guard = AirGuard::new(6, CENTER, orbit, AirPhase::Patrolling, 0);
    // entity_id 6 % 6 == 0 -> starts at waypoint 0.
    assert_eq!(guard.waypoint_idx, 0);

    // Initial order sends the aircraft toward waypoint 0.
    assert_eq!(
        guard.step(&air_facts((10, 10), Some(MissionType::Guard), 2), 4),
        GuardAction::Move(orbit[0])
    );

    // Approaching within AIR_WAYPOINT_ADVANCE_CELLS of waypoint 0 advances
    // smoothly to waypoint 1 without landing.
    let near_wp0 = (orbit[0].0 - AIR_WAYPOINT_ADVANCE_CELLS as u16, orbit[0].1);
    assert_eq!(
        guard.step(&air_facts(near_wp0, Some(MissionType::Move), 2), 24),
        GuardAction::Move(orbit[1])
    );
    assert_eq!(guard.waypoint_idx, 1);

    // Enemy enters the guard zone: switch to Attack.
    let mut enemy_spotted = air_facts(near_wp0, Some(MissionType::Move), 2);
    enemy_spotted.nearest_enemy = Some(77);
    assert_eq!(guard.step(&enemy_spotted, 28), GuardAction::Attack(77));
    assert_eq!(guard.phase, AirPhase::Engaging { target: 77 });

    // If the aircraft still has 1/2 ammo after destroying the enemy and native
    // idle tried to send it to Enter the airfield, interrupt Enter and resume
    // patrolling immediately.
    let after_kill = air_facts(CENTER, Some(MissionType::Enter), 1);
    assert_eq!(
        guard.step(&after_kill, 28 + ORDER_GRACE_TICKS),
        GuardAction::Move(orbit[1])
    );
    assert_eq!(guard.phase, AirPhase::Patrolling);

    // Runs out of ammo mid-air: enters Rearming and heads to the dock.
    let empty_airborne = air_facts(CENTER, Some(MissionType::Guard), 0);
    assert_eq!(guard.step(&empty_airborne, 80), GuardAction::EnterDock(99));
    assert_eq!(guard.phase, AirPhase::Rearming);

    // Landed on the airfield pad with partial ammo (1/2): keep waiting until full.
    let mut reloading = air_facts((10, 10), Some(MissionType::Guard), 1);
    reloading.height = 0;
    reloading.is_moving = false;
    reloading.in_radio_contact = true;
    assert_eq!(guard.step(&reloading, 120), GuardAction::None);
    assert_eq!(guard.phase, AirPhase::Rearming);

    // Fully reloaded (2/2): immediately take off and resume patrolling!
    let mut full = reloading;
    full.ammo_current = 2;
    assert_eq!(guard.step(&full, 140), GuardAction::Move(orbit[1]));
    assert_eq!(guard.phase, AirPhase::Patrolling);
}

#[test]
fn unlimited_ammo_aircraft_never_enters_rearming() {
    let orbit = sample_orbit(CENTER);
    let mut guard = AirGuard::new(0, CENTER, orbit, AirPhase::Patrolling, 0);
    let unlimited = AirFacts {
        cell: (10, 10),
        mission: Some(MissionType::Guard),
        height: 1500,
        is_moving: false,
        finite_ammo: false,
        ammo_current: -1,
        ammo_max: -1,
        in_radio_contact: false,
        target_in_leash: None,
        nearest_enemy: None,
        preferred_dock: None,
    };
    assert_eq!(guard.step(&unlimited, 4), GuardAction::Move(orbit[0]));
    assert_eq!(guard.phase, AirPhase::Patrolling);
}

fn setup_two_house_sim() -> (Simulation, RuleSet, crate::sim::intern::InternedId) {
    let rules = RuleSet::from_ini(&IniFile::from_str(SIM_RULES)).expect("parse SIM_RULES");
    let mut sim = Simulation::new();
    let americans = sim.intern("Americans");
    let soviets = sim.intern("Soviets");
    let neutral = sim.intern("Neutral");
    sim.register_house(HouseState::new(americans, 0, None, true, 0, 10));
    sim.register_house(HouseState::new(soviets, 1, None, false, 0, 10));
    let mut passive = HouseState::new(neutral, 2, None, false, 0, 10);
    passive.make_multiplay_passive();
    sim.register_house(passive);
    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .short_game = false;
    sim.session_mut_for_test().set_map_width_for_test(64);
    sim.session_mut_for_test().set_map_height_for_test(64);
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(64, 64);
    sim.fog_mut_for_test().reveal_all_for_owner(americans);
    *sim.playfield_bounds_mut_for_test() =
        Some(crate::map::playfield::PlayfieldBounds::from_normalized_local_size(32, 2, 2, 28, 28));
    sim.set_playfield_size_height_for_test(Some(32));
    let clear_costs = rules
        .terrain_rules
        .semantics_for_land_type(crate::rules::terrain_rules::LandType::Clear.as_index())
        .expect("Clear terrain semantics")
        .speed_costs;
    let cells = (0..64)
        .flat_map(|y| {
            (0..64).map(move |x| {
                let mut cell = ResolvedTerrainCell::clear_for_test(x, y);
                let winged = cell.speed_costs.winged;
                cell.speed_costs = clear_costs;
                cell.speed_costs.winged = winged;
                cell.base_speed_costs = cell.speed_costs;
                cell
            })
        })
        .collect();
    sim.install_resolved_terrain_for_new_map(ResolvedTerrainGrid::from_cells(64, 64, cells));
    assert!(sim.rebuild_dynamic_navigation(&rules));
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(americans));
    (sim, rules, americans)
}

#[test]
fn sim_ground_guard_engages_entering_enemy_and_ignores_passive_or_allied() {
    let (mut sim, rules, owner) = setup_two_house_sim();
    let tank = sim
        .spawn_object("MTNK", "Americans", 28, 30, 0, &rules)
        .expect("friendly tank");
    // Passive neutral vehicle inside the zone must NOT be attacked.
    let _civilian = sim
        .spawn_object("VICTIM", "Neutral", 30, 32, 0, &rules)
        .expect("neutral victim");
    sim.resolve_type_handles(&rules);

    let mut state = GuardZoneState::default();
    let assignment = assignment_for(
        &sim,
        &sim.control_projection(),
        &rules,
        owner,
        tank,
        CENTER,
        0,
    )
    .expect("tank accepts ground guard");
    state.add(assignment);

    // No hostile enemy yet: must not emit Attack against the passive unit.
    let initial_orders = state.check(&sim, &rules, owner, 0);
    assert!(
        !initial_orders
            .iter()
            .any(|cmd| matches!(cmd, Command::Attack { .. })),
        "ground guard must not attack passive neutral units: {initial_orders:?}"
    );
    for cmd in initial_orders {
        let _ = sim.apply_command("Americans", &cmd, Some(&rules));
    }

    // Spawn a hostile enemy entering the guard zone.
    let enemy = sim
        .spawn_object("VICTIM", "Soviets", 35, 30, 0, &rules)
        .expect("enemy tank");
    sim.resolve_type_handles(&rules);

    let mut saw_attack_order = false;
    for _ in 1..=150 {
        let _ = sim.advance_tick(&[], Some(&rules), None, None, 33);
        let now = sim.session().tick();
        if now % CHECK_INTERVAL == 0 {
            let orders = state.check(&sim, &rules, owner, now);
            for cmd in orders {
                if matches!(
                    cmd,
                    Command::Attack {
                        attacker_id,
                        target_id
                    } if attacker_id == tank && target_id == enemy
                ) {
                    saw_attack_order = true;
                }
                let _ = sim.apply_command("Americans", &cmd, Some(&rules));
            }
        }
    }

    assert!(
        saw_attack_order,
        "ground guard must issue Attack when an enemy enters the guarded area"
    );
    let enemy_hp = sim.entities().get(enemy).map_or(0, |e| e.health.current());
    assert!(
        enemy_hp < 1000,
        "ground guard unit should have damaged the intruding enemy (hp={enemy_hp})"
    );
}

#[test]
fn sim_air_guard_prioritizes_anti_air_over_closer_infantry() {
    let (mut sim, rules, owner) = setup_two_house_sim();
    let orca = sim
        .spawn_object("ORCA", "Americans", 28, 30, 0, &rules)
        .expect("orca");
    // Closer infantry inside the guard zone.
    let _infantry = sim
        .spawn_object("E1", "Soviets", 29, 30, 0, &rules)
        .expect("enemy infantry");
    // Slightly farther Anti-Air Patriot turret inside the guard zone.
    let patriot = sim
        .spawn_object("PATRIOT", "Soviets", 34, 30, 0, &rules)
        .expect("enemy patriot");
    sim.resolve_type_handles(&rules);

    let mut state = GuardZoneState::default();
    let assignment = assignment_for(
        &sim,
        &sim.control_projection(),
        &rules,
        owner,
        orca,
        CENTER,
        0,
    )
    .expect("orca accepts air guard");
    state.add(assignment);

    let orders = state.check(&sim, &rules, owner, 4);
    assert!(
        orders.iter().any(|cmd| matches!(
            cmd,
            Command::Attack {
                attacker_id,
                target_id
            } if *attacker_id == orca && *target_id == patriot
        )),
        "aircraft should prioritize Anti-Air PATRIOT over closer infantry: {orders:?}"
    );
}

#[test]
fn sim_air_guard_distributes_fire_and_prevents_overkill() {
    let (mut sim, rules, owner) = setup_two_house_sim();
    let orca1 = sim
        .spawn_object("ORCA", "Americans", 26, 28, 0, &rules)
        .expect("orca1");
    let orca2 = sim
        .spawn_object("ORCA", "Americans", 26, 30, 0, &rules)
        .expect("orca2");
    let orca3 = sim
        .spawn_object("ORCA", "Americans", 26, 32, 0, &rules)
        .expect("orca3");
    // Two 60-HP enemies; each ORCA deals 120 dmg (200% of 60 HP >= 150% hard cap).
    // Expect orca1 -> enemy1, orca2 -> enemy2, and orca3 holds fire (Move/orbit)!
    let enemy1 = sim
        .spawn_object("E1", "Soviets", 31, 29, 0, &rules)
        .expect("enemy1");
    let enemy2 = sim
        .spawn_object("E1", "Soviets", 31, 31, 0, &rules)
        .expect("enemy2");
    sim.resolve_type_handles(&rules);

    let mut state = GuardZoneState::default();
    for orca in [orca1, orca2, orca3] {
        let assignment = assignment_for(
            &sim,
            &sim.control_projection(),
            &rules,
            owner,
            orca,
            CENTER,
            0,
        )
        .expect("orca accepts air guard");
        state.add(assignment);
    }

    let orders = state.check(&sim, &rules, owner, 4);
    let mut attacked_targets: Vec<u64> = orders
        .iter()
        .filter_map(|cmd| match cmd {
            Command::Attack { target_id, .. } => Some(*target_id),
            _ => None,
        })
        .collect();
    attacked_targets.sort_unstable();

    assert_eq!(
        attacked_targets,
        vec![enemy1.min(enemy2), enemy1.max(enemy2)],
        "two aircraft should split across the two targets without duplicating fire: {orders:?}"
    );
    assert!(
        orders
            .iter()
            .any(|cmd| matches!(cmd, Command::Move { entity_id, .. } if *entity_id == orca3)),
        "third finite-ammo aircraft should stay patrolling instead of overkilling: {orders:?}"
    );
}

#[test]
fn sim_ranged_siege_prefers_in_range_target_over_deeper_enemy() {
    let (mut sim, rules, owner) = setup_two_house_sim();
    // Siege unit (Range=10) positioned outside the western edge of CENTER=(30,30).
    let siege = sim
        .spawn_object("SIEGE", "Americans", 22, 30, 0, &rules)
        .expect("siege");
    // Enemy #1 inside weapon range (distance 8 <= 10) at western edge of guard zone.
    let in_range_enemy = sim
        .spawn_object("MTNK", "Soviets", 30, 30, 0, &rules)
        .expect("in-range enemy");
    // Enemy #2 deeper inside the guard zone (distance 14 > 10), even higher value.
    let _deep_enemy = sim
        .spawn_object("SIEGE", "Soviets", 36, 30, 0, &rules)
        .expect("deep enemy");
    sim.resolve_type_handles(&rules);

    let mut state = GuardZoneState::default();
    let assignment = assignment_for(
        &sim,
        &sim.control_projection(),
        &rules,
        owner,
        siege,
        CENTER,
        0,
    )
    .expect("siege accepts guard");
    state.add(assignment);

    let orders = state.check(&sim, &rules, owner, 4);
    assert!(
        orders.iter().any(|cmd| matches!(
            cmd,
            Command::Attack {
                attacker_id,
                target_id
            } if *attacker_id == siege && *target_id == in_range_enemy
        )),
        "ranged siege unit should engage the in-range enemy instead of marching deeper: {orders:?}"
    );
}

#[test]
fn sim_temporary_uncontrollability_does_not_cancel_guard_zone() {
    let (mut sim, rules, owner) = setup_two_house_sim();
    let siege = sim
        .spawn_object("SIEGE", "Americans", 28, 30, 0, &rules)
        .expect("siege");
    sim.resolve_type_handles(&rules);

    let mut state = GuardZoneState::default();
    let assignment = assignment_for(
        &sim,
        &sim.control_projection(),
        &rules,
        owner,
        siege,
        CENTER,
        0,
    )
    .expect("siege accepts guard");
    state.add(assignment);
    assert_eq!(state.assignment_count(), 1);

    // Simulate temporary uncontrollability / offline (same class as mid-launch
    // missile spawner or EMP immobilization): assignment must be retained.
    sim.entities_mut_for_test()
        .get_mut_for_test(siege)
        .unwrap()
        .deactivated
        .set_for_test(true);
    let orders_while_blocked = state.check(&sim, &rules, owner, 4);
    assert!(orders_while_blocked.is_empty());
    assert_eq!(
        state.assignment_count(),
        1,
        "temporarily uncontrollable unit must NOT lose its guard assignment"
    );

    // Once controllable again, it resumes guarding normally.
    sim.entities_mut_for_test()
        .get_mut_for_test(siege)
        .unwrap()
        .deactivated
        .set_for_test(false);
    let enemy = sim
        .spawn_object("VICTIM", "Soviets", 31, 30, 0, &rules)
        .expect("enemy");
    sim.resolve_type_handles(&rules);
    let orders_after = state.check(&sim, &rules, owner, 8);
    assert!(
        orders_after.iter().any(|cmd| matches!(
            cmd,
            Command::Attack {
                attacker_id,
                target_id
            } if *attacker_id == siege && *target_id == enemy
        )),
        "unit should resume guarding after temporary uncontrollability clears: {orders_after:?}"
    );
}

#[test]
fn sim_factory_guard_auto_enrolls_newly_built_units_and_clears_on_set_rally() {
    let (mut sim, rules, owner) = setup_two_house_sim();
    let airfield = sim
        .spawn_object("GAAIRC", "Americans", 22, 22, 0, &rules)
        .expect("airfield");
    let war_factory = sim
        .spawn_object("GAWEAP", "Americans", 22, 34, 0, &rules)
        .expect("war factory");
    // Pre-existing tank near war factory must NOT be hijacked when FactoryGuard starts.
    let pre_existing = sim
        .spawn_object("MTNK", "Americans", 24, 34, 0, &rules)
        .expect("pre-existing tank");
    sim.resolve_type_handles(&rules);

    let patrol_center = (38, 28);
    let ground_center = (40, 34);
    let mut state = GuardZoneState::default();
    let air_fg = factory_guard_for(
        &sim,
        &sim.control_projection(),
        &rules,
        owner,
        airfield,
        patrol_center,
    )
    .expect("airfield accepts factory guard");
    let weap_fg = factory_guard_for(
        &sim,
        &sim.control_projection(),
        &rules,
        owner,
        war_factory,
        ground_center,
    )
    .expect("war factory accepts factory guard");
    state.add_factory(air_fg, &sim, &sim.control_projection(), &rules, owner);
    state.add_factory(weap_fg, &sim, &sim.control_projection(), &rules, owner);
    assert_eq!(state.factory_count(), 2);

    // Check before any new production: pre-existing tank is NOT enrolled.
    let _ = state.check(&sim, &rules, owner, 4);
    assert_eq!(state.assignment_count(), 0);
    let _ = pre_existing;

    // Newly produced aircraft at airfield and newly produced tank at war factory.
    let new_orca = sim
        .spawn_object("ORCA", "Americans", 23, 22, 0, &rules)
        .expect("new orca");
    let new_tank = sim
        .spawn_object("MTNK", "Americans", 25, 34, 0, &rules)
        .expect("new tank");
    sim.resolve_type_handles(&rules);

    let orders = state.check(&sim, &rules, owner, 8);
    assert_eq!(
        state.assignment_count(),
        2,
        "both newly produced units should be auto-enrolled into their factory guard zones"
    );
    assert!(
        orders
            .iter()
            .any(|cmd| matches!(cmd, Command::Move { entity_id, .. } if *entity_id == new_orca)),
        "newly built aircraft should immediately take off toward patrol zone: {orders:?}"
    );
    assert!(
        orders.iter().any(|cmd| matches!(
            cmd,
            Command::AttackMove { entity_id, .. } if *entity_id == new_tank
        )),
        "newly built tank should immediately attack-move toward guard zone: {orders:?}"
    );

    // Manual SetRally on the war factory clears only its FactoryGuard binding
    // and disarms any pending guard-zone click.
    let mut input = crate::app::input::state::MatchInputState::new(Default::default());
    input.guard_zone = state;
    input.guard_zone.armed = Some(super::ArmedMode::Guard);
    cancel_for_commands(
        &mut input,
        &[crate::sim::command::CommandEnvelope {
            execute_tick: 8,
            owner,
            payload: Command::SetRally {
                rx: 30,
                ry: 30,
                producer_ids: vec![war_factory],
            },
        }],
    );
    assert!(!input.guard_zone.armed());
    assert_eq!(input.guard_zone.factory_count(), 1);
}

#[test]
fn sim_engaging_units_do_not_spam_duplicate_attack_orders_on_same_target() {
    let (mut sim, rules, owner) = setup_two_house_sim();
    let t1 = sim
        .spawn_object("MTNK", "Americans", 26, 29, 0, &rules)
        .expect("t1");
    let t2 = sim
        .spawn_object("MTNK", "Americans", 26, 30, 0, &rules)
        .expect("t2");
    let t3 = sim
        .spawn_object("MTNK", "Americans", 26, 31, 0, &rules)
        .expect("t3");
    let enemy = sim
        .spawn_object("E1", "Soviets", 30, 30, 0, &rules)
        .expect("enemy");
    sim.resolve_type_handles(&rules);

    let mut state = GuardZoneState::default();
    for unit in [t1, t2, t3] {
        let assignment = assignment_for(
            &sim,
            &sim.control_projection(),
            &rules,
            owner,
            unit,
            CENTER,
            0,
        )
        .expect("tank accepts guard");
        state.add(assignment);
    }

    // First check assigns Attack to enemy.
    let first_orders = state.check(&sim, &rules, owner, 4);
    assert!(
        first_orders
            .iter()
            .any(|cmd| matches!(cmd, Command::Attack { target_id, .. } if *target_id == enemy)),
        "initial check should attack the enemy: {first_orders:?}"
    );
    for cmd in first_orders {
        let _ = sim.apply_command("Americans", &cmd, Some(&rules));
    }

    // Subsequent checks while all 3 units are already attacking the same target
    // must NOT re-spam duplicate Attack orders (prevents turn/orientation oscillation).
    for tick in [8_u64, 12, 16, 20, 24] {
        let repeat_orders = state.check(&sim, &rules, owner, tick);
        assert!(
            !repeat_orders
                .iter()
                .any(|cmd| matches!(cmd, Command::Attack { .. })),
            "must not re-issue duplicate Attack orders at tick {tick}: {repeat_orders:?}"
        );
    }
}

#[test]
fn sim_support_guard_nuke_holds_when_empty_or_friendly_near_and_fires_when_safe() {
    let (mut sim, rules, owner) = setup_two_house_sim();
    let silo = sim
        .spawn_object("NAMISL", "Americans", 20, 20, 0, &rules)
        .expect("nuke silo");
    let nuke_id = sim.intern("NukeSpecial");
    let mut sw = crate::sim::superweapon::SuperWeaponInstance::new(nuke_id, owner, 0);
    sw.set_is_active_for_test(true);
    sw.set_is_ready_for_test(true);
    sim.super_weapons_mut_for_test()
        .entry(owner)
        .or_default()
        .insert(nuke_id, sw);
    sim.resolve_type_handles(&rules);

    let mut state = GuardZoneState::default();
    let sgs = support_guards_for(&sim, &sim.control_projection(), &rules, owner, silo, CENTER);
    assert_eq!(sgs.len(), 1, "nuke silo accepts support guard");
    for sg in sgs {
        state.add_support(sg, &sim, &sim.control_projection(), &rules, owner);
    }
    assert_eq!(state.support_count(), 1);

    // 1. Empty zone: must NOT waste the nuke.
    let empty_orders = state.check(&sim, &rules, owner, 4);
    assert!(
        !empty_orders
            .iter()
            .any(|cmd| matches!(cmd, Command::LaunchSuperWeapon { .. })),
        "nuke support guard must not fire on an empty guard zone: {empty_orders:?}"
    );

    // 2. Enemy present, but a friendly tank is standing 2 cells away (within
    //    friendly-fire safety radius): must hold fire.
    let _enemy_unsafe = sim
        .spawn_object("VICTIM", "Soviets", 30, 30, 0, &rules)
        .expect("unsafe enemy");
    let _friendly_near = sim
        .spawn_object("MTNK", "Americans", 28, 30, 0, &rules)
        .expect("friendly near blast");
    sim.resolve_type_handles(&rules);
    let held_orders = state.check(&sim, &rules, owner, 8);
    assert!(
        !held_orders
            .iter()
            .any(|cmd| matches!(cmd, Command::LaunchSuperWeapon { .. })),
        "nuke support guard must hold fire when friendly troops are near blast center: {held_orders:?}"
    );

    // 3. Another enemy enters the eastern edge of the zone (distance 8 from
    //    friendly tank > 4 cell safety radius): fires cleanly at that enemy!
    let _enemy_safe = sim
        .spawn_object("VICTIM", "Soviets", 36, 30, 0, &rules)
        .expect("safe enemy");
    sim.resolve_type_handles(&rules);
    let fired_orders = state.check(&sim, &rules, owner, 12);
    assert!(
        fired_orders.iter().any(|cmd| matches!(
            cmd,
            Command::LaunchSuperWeapon {
                sw_type_id,
                target_rx: 36,
                target_ry: 30,
            } if *sw_type_id == nuke_id
        )),
        "nuke support guard should fire at the safe enemy cluster: {fired_orders:?}"
    );
}

#[test]
fn sim_support_guard_paradrop_launches_and_auto_enrolls_landed_paratroopers() {
    let (mut sim, rules, owner) = setup_two_house_sim();
    let airport = sim
        .spawn_object("CAAIRP", "Americans", 20, 20, 0, &rules)
        .expect("tech airport");
    let para_id = sim.intern("ParaDropSpecial");
    let mut sw = crate::sim::superweapon::SuperWeaponInstance::new(para_id, owner, 0);
    sw.set_is_active_for_test(true);
    sw.set_is_ready_for_test(true);
    sim.super_weapons_mut_for_test()
        .entry(owner)
        .or_default()
        .insert(para_id, sw);
    sim.resolve_type_handles(&rules);

    let mut state = GuardZoneState::default();
    let sgs = support_guards_for(
        &sim,
        &sim.control_projection(),
        &rules,
        owner,
        airport,
        CENTER,
    );
    assert_eq!(sgs.len(), 1, "tech airport accepts support guard");
    for sg in sgs {
        state.add_support(sg, &sim, &sim.control_projection(), &rules, owner);
    }

    // Launches ParaDrop onto CENTER when ready.
    let launch_orders = state.check(&sim, &rules, owner, 4);
    assert!(
        launch_orders.iter().any(|cmd| matches!(
            cmd,
            Command::LaunchSuperWeapon {
                sw_type_id,
                target_rx,
                target_ry,
            } if *sw_type_id == para_id && (*target_rx, *target_ry) == CENTER
        )),
        "paradrop support guard should launch onto guard center when ready: {launch_orders:?}"
    );

    // Simulate paratrooper landing near CENTER during the drop enrollment window.
    let trooper = sim
        .spawn_object("E1", "Americans", CENTER.0 + 1, CENTER.1, 0, &rules)
        .expect("landed paratrooper");
    sim.resolve_type_handles(&rules);

    let enroll_orders = state.check(&sim, &rules, owner, 40);
    assert_eq!(
        state.assignment_count(),
        1,
        "landed paratrooper should be auto-enrolled into GroundGuard"
    );
    assert!(
        enroll_orders
            .iter()
            .any(|cmd| matches!(cmd, Command::Guard { entity_id, .. } if *entity_id == trooper)),
        "enrolled paratrooper should enter AreaGuard at guard center: {enroll_orders:?}"
    );
}

#[test]
fn sim_shared_support_building_replaces_globally_last_set_wins() {
    let (mut sim, rules, owner) = setup_two_house_sim();
    let airport1 = sim
        .spawn_object("CAAIRP", "Americans", 20, 20, 0, &rules)
        .expect("airport1");
    let airport2 = sim
        .spawn_object("CAAIRP", "Americans", 20, 24, 0, &rules)
        .expect("airport2");
    let para_id = sim.intern("ParaDropSpecial");
    let mut sw = crate::sim::superweapon::SuperWeaponInstance::new(para_id, owner, 0);
    sw.set_is_active_for_test(true);
    sw.set_is_ready_for_test(true);
    sim.super_weapons_mut_for_test()
        .entry(owner)
        .or_default()
        .insert(para_id, sw);
    sim.resolve_type_handles(&rules);

    let zone1 = (30, 30);
    let zone2 = (42, 30);
    let mut state = GuardZoneState::default();

    for sg in support_guards_for(
        &sim,
        &sim.control_projection(),
        &rules,
        owner,
        airport1,
        zone1,
    ) {
        state.add_support(sg, &sim, &sim.control_projection(), &rules, owner);
    }
    assert_eq!(state.support_centers(), vec![(airport1, zone1)]);

    // Assigning airport2 (sharing the same non-per-building ParaDropSpecial)
    // replaces airport1's binding globally: last-set wins.
    for sg in support_guards_for(
        &sim,
        &sim.control_projection(),
        &rules,
        owner,
        airport2,
        zone2,
    ) {
        state.add_support(sg, &sim, &sim.control_projection(), &rules, owner);
    }
    assert_eq!(state.support_count(), 1);
    assert_eq!(state.support_centers(), vec![(airport2, zone2)]);

    let orders = state.check(&sim, &rules, owner, 4);
    assert!(
        orders.iter().any(|cmd| matches!(
            cmd,
            Command::LaunchSuperWeapon {
                sw_type_id,
                target_rx,
                target_ry,
            } if *sw_type_id == para_id && (*target_rx, *target_ry) == zone2
        )),
        "shared support superweapon should launch at the last-set zone2: {orders:?}"
    );
}

#[test]
fn sim_per_building_superweapon_keeps_independent_zones_and_fires_each_owner() {
    let (mut sim, rules, owner) = setup_two_house_sim();
    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .super_weapons = true;
    let nuke_id = sim.intern("NukeSpecial");
    sim.super_weapons_mut_for_test()
        .entry(owner)
        .or_default()
        .insert(
            nuke_id,
            crate::sim::superweapon::SuperWeaponInstance::new(nuke_id, owner, 0),
        );
    let silo1 = sim
        .spawn_object("NAMISL_MULTI", "Americans", 18, 20, 0, &rules)
        .expect("silo1");
    let silo2 = sim
        .spawn_object("NAMISL_MULTI", "Americans", 18, 24, 0, &rules)
        .expect("silo2");
    let zone1 = (30, 30);
    let zone2 = (44, 30);
    let _enemy1 = sim
        .spawn_object("VICTIM", "Soviets", zone1.0, zone1.1, 0, &rules)
        .expect("enemy1");
    let _enemy2 = sim
        .spawn_object("VICTIM", "Soviets", zone2.0, zone2.1, 0, &rules)
        .expect("enemy2");
    sim.resolve_type_handles(&rules);

    // Advance enough ticks for SuperWeaponPerBuilding=yes to register both
    // silos and finish charging both independent shots (RechargeTime=0.05 -> 45 frames).
    for _ in 0..80 {
        let _ = sim.advance_tick(&[], Some(&rules), None, None, 33);
    }
    let sw = sim
        .super_weapons()
        .get(&owner)
        .and_then(|map| map.get(&nuke_id))
        .expect("NukeSpecial registered");
    assert!(sw.is_ready(), "first silo shot should be ready");
    assert_eq!(
        sw.charge_owner(),
        Some(silo1),
        "silo1 owns the first ready shot"
    );

    let mut state = GuardZoneState::default();
    for sg in support_guards_for(&sim, &sim.control_projection(), &rules, owner, silo1, zone1) {
        state.add_support(sg, &sim, &sim.control_projection(), &rules, owner);
    }
    for sg in support_guards_for(&sim, &sim.control_projection(), &rules, owner, silo2, zone2) {
        state.add_support(sg, &sim, &sim.control_projection(), &rules, owner);
    }
    assert_eq!(
        state.support_count(),
        2,
        "SuperWeaponPerBuilding silos must keep independent support zones"
    );

    // First launch fires silo1's shot at zone1.
    let now1 = sim.session().tick();
    let orders1 = state.check(&sim, &rules, owner, now1);
    assert!(
        orders1.iter().any(|cmd| matches!(
            cmd,
            Command::LaunchSuperWeapon {
                sw_type_id,
                target_rx,
                target_ry,
            } if *sw_type_id == nuke_id && (*target_rx, *target_ry) == zone1
        )),
        "silo1 should fire at zone1: {orders1:?}"
    );
    for cmd in orders1 {
        let _ = sim.apply_command("Americans", &cmd, Some(&rules));
    }
    let _ = sim.advance_tick(&[], Some(&rules), None, None, 33);

    // After silo1 fires, silo2 becomes charge_owner and fires at zone2!
    let sw_after = sim
        .super_weapons()
        .get(&owner)
        .and_then(|map| map.get(&nuke_id))
        .expect("NukeSpecial still registered");
    assert_eq!(
        sw_after.charge_owner(),
        Some(silo2),
        "silo2 should now own the next ready shot"
    );
    assert!(sw_after.is_ready(), "silo2's shot should be ready");

    let now2 = sim.session().tick();
    let orders2 = state.check(&sim, &rules, owner, now2);
    assert!(
        orders2.iter().any(|cmd| matches!(
            cmd,
            Command::LaunchSuperWeapon {
                sw_type_id,
                target_rx,
                target_ry,
            } if *sw_type_id == nuke_id && (*target_rx, *target_ry) == zone2
        )),
        "silo2 should fire at zone2: {orders2:?}"
    );
}

#[test]
fn sim_air_guard_patrols_attacks_rearms_at_airfield_and_returns_to_patrol() {
    let (mut sim, rules, owner) = setup_two_house_sim();
    let airfield = sim
        .spawn_object("GAAIRC", "Americans", 22, 22, 0, &rules)
        .expect("airfield");
    let orca = sim
        .spawn_object("ORCA", "Americans", 25, 22, 0, &rules)
        .expect("orca");
    sim.resolve_type_handles(&rules);

    let patrol_center = (38, 28);
    let mut state = GuardZoneState::default();
    let assignment = assignment_for(
        &sim,
        &sim.control_projection(),
        &rules,
        owner,
        orca,
        patrol_center,
        0,
    )
    .expect("orca accepts air guard");
    state.add(assignment);

    // Phase 1: Takeoff and continuous patrol over the target area.
    let mut reached_patrol_airborne = false;
    let mut orbit_moves_near_zone = 0u32;
    for _ in 0..800 {
        let _ = sim.advance_tick(&[], Some(&rules), None, None, 33);
        let now = sim.session().tick();
        if now % CHECK_INTERVAL == 0 {
            let orders = state.check(&sim, &rules, owner, now);
            for cmd in orders {
                if matches!(cmd, Command::Move { entity_id, .. } if entity_id == orca)
                    && reached_patrol_airborne
                {
                    orbit_moves_near_zone += 1;
                }
                let _ = sim.apply_command("Americans", &cmd, Some(&rules));
            }
        }
        let entity = sim.entities().get(orca).expect("orca alive");
        let cell = (entity.position.rx(), entity.position.ry());
        let height = air_movement::current_fly_height(entity, sim.resolved_terrain());
        if height > 0 && within(cell, patrol_center, 7) {
            reached_patrol_airborne = true;
            if orbit_moves_near_zone >= 2 {
                break;
            }
        }
    }
    assert!(
        reached_patrol_airborne && orbit_moves_near_zone >= 2,
        "orca should take off and continuously orbit over patrol_center (reached={reached_patrol_airborne}, moves={orbit_moves_near_zone})"
    );
    let entity = sim.entities().get(orca).unwrap();
    assert!(
        air_movement::current_fly_height(entity, sim.resolved_terrain()) > 0,
        "patrolling aircraft must stay airborne while it has ammo"
    );

    // Phase 2: Enemy enters patrol zone -> aircraft attacks, spends ammo,
    // returns to airfield, lands, and reloads to full ammo.
    let enemy = sim
        .spawn_object(
            "VICTIM",
            "Soviets",
            patrol_center.0,
            patrol_center.1,
            0,
            &rules,
        )
        .expect("enemy victim");
    sim.resolve_type_handles(&rules);

    let mut saw_empty = false;
    let mut saw_landed_at_airfield = false;
    let mut saw_reloaded = false;
    let mut saw_returned_to_patrol = false;

    for _ in 0..2500 {
        let _ = sim.advance_tick(&[], Some(&rules), None, None, 33);
        let now = sim.session().tick();
        if now % CHECK_INTERVAL == 0 {
            let orders = state.check(&sim, &rules, owner, now);
            for cmd in orders {
                let _ = sim.apply_command("Americans", &cmd, Some(&rules));
            }
        }
        let entity = sim.entities().get(orca).expect("orca survives");
        let ammo = entity.ammo().map_or(-1, |a| a.current());
        let height = air_movement::current_fly_height(entity, sim.resolved_terrain());
        let cell = (entity.position.rx(), entity.position.ry());
        let linked = entity.seldom.radio_contacts.contains(airfield);

        if ammo == 0 {
            saw_empty = true;
        }
        if saw_empty && height == 0 && linked {
            saw_landed_at_airfield = true;
        }
        if saw_landed_at_airfield && ammo == 1 {
            saw_reloaded = true;
        }
        if saw_reloaded && height > 0 && !linked && within(cell, patrol_center, 8) {
            saw_returned_to_patrol = true;
            break;
        }
    }

    assert!(saw_empty, "orca should have fired and depleted its ammo");
    assert!(
        saw_landed_at_airfield,
        "depleted orca should return to airfield and land to reload"
    );
    assert!(
        saw_reloaded,
        "landed orca should reload to full ammo at the airfield"
    );
    assert!(
        saw_returned_to_patrol,
        "reloaded orca should automatically fly back to patrol_center"
    );
    let enemy_hp = sim.entities().get(enemy).map_or(0, |e| e.health.current());
    assert!(
        enemy_hp < 1000,
        "patrolling orca should have damaged the enemy in the guard zone (hp={enemy_hp})"
    );
}

#[test]
fn world_reset_and_stop_clear_guard_zone_assignments() {
    let (mut sim, rules, owner) = setup_two_house_sim();
    let tank = sim
        .spawn_object("MTNK", "Americans", 28, 30, 0, &rules)
        .expect("tank");
    sim.resolve_type_handles(&rules);

    let mut input = crate::app::input::state::MatchInputState::new(Default::default());
    let assignment = assignment_for(
        &sim,
        &sim.control_projection(),
        &rules,
        owner,
        tank,
        CENTER,
        0,
    )
    .expect("assignment");
    input.guard_zone.add(assignment.clone());
    assert_eq!(input.guard_zone.assignment_count(), 1);

    // Stop cancels the selected unit's guard assignment.
    super::stop_selected(&mut input, &[tank]);
    assert_eq!(input.guard_zone.assignment_count(), 0);

    // Re-add, then reset for a new world: must clear so reused IDs are unaffected.
    input.guard_zone.add(assignment);
    assert_eq!(input.guard_zone.assignment_count(), 1);
    input.reset_targeting_for_new_world();
    assert_eq!(input.guard_zone.assignment_count(), 0);
    assert!(input.guard_zone.check(&sim, &rules, owner, 0).is_empty());
}

#[test]
fn guard_zone_hotkey_is_registered_with_ctrl_g_default() {
    use crate::app::input::hotkeys::{HotkeyBindings, HotkeyCommand, catalog};

    assert!(catalog::registered_commands().iter().any(|row| {
        row.command == HotkeyCommand::GuardZone
            && row.ini_name == "GuardZone"
            && row.name_key == "VERA:GuardZone"
            && row.description_key == "VERA:GuardZoneDesc"
    }));
    let bindings = HotkeyBindings::from_ini_bytes(None);
    assert_eq!(
        bindings.first_key(HotkeyCommand::GuardZone),
        Some(0x200 | 0x47),
        "GuardZone should default to Ctrl+G"
    );
}
