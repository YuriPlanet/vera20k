//! Guard zone tests: ground area defense, en-route attack-move and ranged
//! standoff, continuous air patrol, air rearm and automatic return to patrol,
//! threat priority (AA first for aircraft), overkill prevention / fire
//! distribution, production building guard auto-enrollment, temporary
//! uncontrollability resilience, visibility/hostility filtering, and world reset.

use super::{
    AIR_WAYPOINT_ADVANCE_CELLS, AirFacts, AirGuard, AirPhase, GROUND_HOLD_RADIUS_CELLS,
    GUARD_RADIUS_CELLS, GroundFacts, GroundGuard, GroundPhase, GuardAction, GuardZoneState,
    ORDER_GRACE_TICKS, assignment_for, support_guards_for,
};
use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::command::Command;
use crate::sim::house_state::HouseState;
use crate::sim::mission::MissionType;
use crate::sim::vision_fixtures::FogStateFixtures;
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
