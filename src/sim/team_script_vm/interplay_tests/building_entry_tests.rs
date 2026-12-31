//! Team-script tests moved from `sim/building_entry_tests.rs`.

use crate::sim::team_script_vm::passes::TeamRosterVm;

use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::rules::team_ai_ini::TeamAiDefinitionSource;
use crate::sim::components::NavTargetRef;
use crate::sim::docking::bunker_link::BunkerLink;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::mission::MissionId;
use crate::sim::mission::MissionType;
use crate::sim::passenger::PassengerRole;
use crate::sim::pathfinding::PathGrid;
use crate::sim::team_script_vm::TeamScriptAction;
use crate::sim::team_script_vm::TeamScriptDefinition;
use crate::sim::team_script_vm::team_can_add;
use crate::sim::world::FrameEffects;
use crate::sim::world::Simulation;

const RULES: &str = "\
[InfantryTypes]
0=INIT
1=OVERSIZE
2=E1
[VehicleTypes]
0=LTNK
1=TRNS
2=YTNK
3=CAOS
[BuildingTypes]
0=YAPOWR
1=GAPOWR
2=UABSORB
3=NABNKR
4=CAGAS01
5=NATBNK
[Guard]
Rate=.030
[Capture]
Rate=.016
[E1]
Strength=125
Speed=4
Occupier=yes
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
[NABNKR]
Strength=500
TechLevel=1
CanBeOccupied=yes
CanOccupyFire=yes
MaxNumberOccupants=5
[CAGAS01]
Strength=400
TechLevel=-1
CanBeOccupied=yes
MaxNumberOccupants=5
[INIT]
Strength=100
Speed=4
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
[OVERSIZE]
Strength=100
Speed=4
Size=16
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
[LTNK]
Strength=300
Speed=6
Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}
[TRNS]
Strength=300
Speed=6
Passengers=2
Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}
[YTNK]
Strength=375
Speed=6
Turret=yes
Primary=AGGattling
Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}
[CAOS]
Strength=200
Speed=6
; Turret= unlike retail's, so that only Bunkerable= refuses it.
Turret=yes
Primary=ChaosAttack
Bunkerable=no
Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}
[NATBNK]
Strength=1000
Bunker=yes
NumberImpassableRows=0
[YAPOWR]
Strength=700
InfantryAbsorb=yes
Passengers=5
SizeLimit=15
Power=50
ExtraPower=100
[GAPOWR]
Strength=750
[UABSORB]
Strength=700
UnitAbsorb=yes
Passengers=5
SizeLimit=15
";

const ART: &str = "[YAPOWR]\nFoundation=2x2\n[GAPOWR]\nFoundation=2x2\n[UABSORB]\nFoundation=2x2\n\
                   [NABNKR]\nFoundation=2x2\n[CAGAS01]\nFoundation=2x2\n[NATBNK]\nFoundation=2x2\n";

fn rules() -> RuleSet {
    RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(RULES),
        &IniFile::from_str(ART),
    )
    .expect("building entry rules")
}

/// The flat arena with the computer YuriCountry and the human Americans.
fn arena(rules: &RuleSet) -> (Simulation, PathGrid) {
    let mut sim = Simulation::with_seed(0x4DFB70);
    for (name, side, human) in [("YuriCountry", 2, false), ("Americans", 0, true)] {
        let id = sim.interner_mut_for_test().intern(name);
        sim.houses_mut_for_test()
            .register(HouseState::new(id, side, None, human, 0, 10));
    }
    let grid = crate::sim::arena_fixture::flat_arena(&mut sim, rules);
    (sim, grid)
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, owner: &str, rx: u16, ry: u16) -> u64 {
    sim.spawn_object_at_height(kind, owner, rx, ry, 0, 0, rules)
        .unwrap_or_else(|| panic!("{kind} spawns"))
}

/// Fills `count` of `building`'s passenger slots.
fn absorb(sim: &mut Simulation, rules: &RuleSet, building: u64, count: usize) {
    for _ in 0..count {
        let id = sim
            .construct_object_limbo_at_height(
                "INIT",
                "YuriCountry",
                1,
                1,
                0,
                0,
                rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("absorbed infantry");
        sim.entities_mut_for_test()
            .get_mut(id)
            .unwrap()
            .set_passenger_role_for_test(PassengerRole::inside_for_test(building, false));
        let building = sim.entities_mut_for_test().get_mut(building).unwrap();
        building
            .passenger_role_mut_for_test()
            .cargo_mut()
            .unwrap()
            .board_forced_chain(&[(id, 1.0)]);
    }
}

fn entity(sim: &Simulation, id: u64) -> &GameEntity {
    sim.entities().get(id).unwrap()
}

/// Runs the production frame until `done` holds, for at most `frames`
/// frames; answers whether it held.
fn run_until(
    sim: &mut Simulation,
    rules: &RuleSet,
    grid: &PathGrid,
    frames: usize,
    done: impl Fn(&Simulation) -> bool,
) -> bool {
    for _ in 0..frames {
        if done(sim) {
            return true;
        }
        let commands = sim.take_due_commands();
        sim.advance_tick(&commands, Some(rules), Some(grid), None, 33);
    }
    done(sim)
}

/// A team running script action `action_id` (a seek), then 49, of
/// `members`.
fn seek_team(sim: &mut Simulation, action_id: i32, members: Vec<u64>) -> u64 {
    let script = sim
        .interner_mut_for_test()
        .intern(&format!("SEEK {action_id}"));
    sim.team_script_vm_mut()
        .vm_mut()
        .register_script(TeamScriptDefinition {
            id: script,
            source: TeamAiDefinitionSource::FixedAimd,
            actions: vec![
                TeamScriptAction {
                    action_id,
                    argument: 0,
                },
                TeamScriptAction {
                    action_id: 49,
                    argument: 0,
                },
            ],
        });
    let owner = sim.interner_mut_for_test().intern("YuriCountry");
    sim.team_script_vm_mut()
        .vm_mut()
        .create_team(owner, script, members, 0)
}

#[test]
fn phobos_ammo_wait_checks_the_entire_team_before_the_next_line() {
    use crate::sim::team_script_vm::passes::SimTeamActions;
    let ini = crate::sim::arena_fixture::clear_ground_ini(&format!(
        "{}\n[AircraftTypes]\n0=PLANE\n[PLANE]\nStrength=100\nSpeed=8\nAmmo=2\nAirportBound=yes\nLocomotor={{4A582746-9839-11D1-B709-00A024DDAFD1}}\n",
        RULES
            .replace("[LTNK]", "[LTNK]\nAmmo=5\nReload=8")
            .replace("[TRNS]", "[TRNS]\nAmmo=3\nReload=0")
    ));
    for (action, enabled, sinks) in [
        (73, true, false),
        (10101, true, false),
        (10101, true, true),
        (73, false, false),
        (10101, false, false),
    ] {
        let mut rules = RuleSet::from_ini(&ini).unwrap();
        rules.set_phobos_for_test(enabled);
        assert_eq!(rules.object("LTNK").unwrap().ammo, 5);
        assert!(rules.object("PLANE").unwrap().airport_bound);
        let (mut sim, _) = arena(&rules);
        crate::sim::team_script_vm::attach(&mut sim);
        let tank = spawn(&mut sim, &rules, "LTNK", "YuriCountry", 10, 10);
        let transport = spawn(&mut sim, &rules, "TRNS", "YuriCountry", 11, 10);
        let plane = sim
            .spawn_object_at_height("PLANE", "YuriCountry", 14, 10, 0, 6, &rules)
            .unwrap();
        sim.entities_mut_for_test()
            .get_mut(plane)
            .unwrap()
            .position
            .set_exact_z_leptons_for_test(Some(1500));
        let team = seek_team(&mut sim, action, vec![transport, tank, plane]);
        let ammo = |sim: &mut Simulation, id, amount| {
            sim.entities_mut_for_test()
                .get_mut(id)
                .unwrap()
                .install_ammo_for_test(Some(crate::sim::ammo::TechnoAmmo::new(amount)))
        };
        let step = |sim: &mut Simulation| {
            sim.team_step_script(team, &rules, None, &mut FrameEffects::default());
            sim.team_script_vm()
                .vm()
                .team(team)
                .unwrap()
                .advance_pending()
        };
        ammo(&mut sim, transport, 0);
        ammo(&mut sim, plane, 1);
        let returning = |sim: &Simulation| {
            let mission = sim.entities().get_with_hot(plane).unwrap().1.mission();
            let enter = MissionId::from_known(MissionType::Enter);
            mission.current() == enter || mission.queued() == enter
        };
        ammo(&mut sim, tank, 4);
        assert!(!step(&mut sim));
        assert!(!returning(&sim), "{action}: the tank still needs to reload");
        ammo(&mut sim, tank, 5);
        assert!(!step(&mut sim));
        assert_eq!(returning(&sim), enabled, "{action}");
        // The newer wait ignores a sinking member even with positive HP.
        if sinks {
            sim.entities_mut_for_test()
                .get_mut(plane)
                .unwrap()
                .sinking_mut()
                .start();
        } else {
            ammo(&mut sim, plane, 2);
        }
        assert_eq!(step(&mut sim), enabled);
        step(&mut sim);
        assert_eq!(
            sim.team_script_vm().vm().team(team).unwrap().cursor(),
            i32::from(enabled)
        );
    }
}

fn occupants(sim: &Simulation, building: u64) -> Vec<u64> {
    entity(sim, building)
        .passenger_role()
        .occupants()
        .ids()
        .to_vec()
}

/// Script action 62 (`0x006E9E83`) through the team pass: the member a
/// reactor takes leaves the team, the one none takes stays, and the action
/// is finished.
#[test]
fn script_action_62_sends_the_members_a_reactor_takes() {
    let rules = rules();
    let (mut sim, _) = arena(&rules);
    crate::sim::team_script_vm::attach(&mut sim);
    let _reactor = spawn(&mut sim, &rules, "YAPOWR", "YuriCountry", 18, 10);
    let infantry = spawn(&mut sim, &rules, "INIT", "YuriCountry", 10, 10);
    let tank = spawn(&mut sim, &rules, "LTNK", "YuriCountry", 10, 12);
    let team = seek_team(&mut sim, 62, vec![infantry, tank]);

    sim.run_team_ai_pass(&rules, None, &mut FrameEffects::default());

    let state = sim.team_script_vm().vm().team(team).unwrap();
    assert_eq!(state.members().collect::<Vec<_>>(), [tank]);
    assert!(state.advance_pending());
    assert_eq!(sim.team_script_vm().team_for_member(infantry), None);
    let (entity, entity_hot) = sim.entities().get_with_hot(infantry).unwrap();
    assert!(entity.seeking_building_entry());
    assert_eq!(
        entity_hot.mission().queued(),
        MissionId::from_known(MissionType::Enter)
    );
    assert!(!sim.entities().get(tank).unwrap().seeking_building_entry());
}

/// `TeamClass::Can_Add` refuses a Foot seeking a building's entry
/// (`Is_Seeking_Building_Entry`, `0x006EA79B`).
#[test]
fn a_seeking_foot_is_not_recruited() {
    let rules = rules();
    let (mut sim, _) = arena(&rules);
    crate::sim::team_script_vm::attach(&mut sim);
    let infantry = spawn(&mut sim, &rules, "INIT", "YuriCountry", 10, 10);
    let team = seek_team(&mut sim, 62, Vec::new());
    assert_eq!(
        team_can_add(
            sim.object_placement_scope_depth(),
            sim.entities(),
            sim.interner(),
            sim.team_script_vm().vm(),
            team,
            infantry,
            true,
            &rules
        ),
        Some(0)
    );

    sim.entities_mut_for_test()
        .get_mut(infantry)
        .unwrap()
        .set_should_enter_absorber_for_test(true);

    assert_eq!(
        team_can_add(
            sim.object_placement_scope_depth(),
            sim.entities(),
            sim.interner(),
            sim.team_script_vm().vm(),
            team,
            infantry,
            true,
            &rules
        ),
        None
    );
}

/// Original RA2's Can_Add (game.exe `0x006B8DC0`) has no
/// Is_Seeking_Building_Entry test: the seeking Foot is recruited.
#[test]
fn ra2_recruits_a_seeking_foot() {
    let mut rules = rules();
    rules.set_ra2_for_test(true);
    let (mut sim, _) = arena(&rules);
    crate::sim::team_script_vm::attach(&mut sim);
    let infantry = spawn(&mut sim, &rules, "INIT", "YuriCountry", 10, 10);
    let team = seek_team(&mut sim, 62, Vec::new());
    sim.entities_mut_for_test()
        .get_mut(infantry)
        .unwrap()
        .set_should_enter_absorber_for_test(true);
    assert!(
        sim.entities()
            .get(infantry)
            .unwrap()
            .seeking_building_entry()
    );

    assert_eq!(
        team_can_add(
            sim.object_placement_scope_depth(),
            sim.entities(),
            sim.interner(),
            sim.team_script_vm().vm(),
            team,
            infantry,
            true,
            &rules
        ),
        Some(0)
    );
}

/// A reactor destroyed while the Foot walks to it: its contact goes with
/// the reactor, Mission_Enter's no-target arm idles it (`0x004D9425..
/// 0x004D9466`), and its Guard head seeks again, finds no taker and clears
/// the latch, so a team may recruit it again.
#[test]
fn a_seeker_whose_reactor_dies_gives_up_and_can_be_recruited() {
    let rules = rules();
    let (mut sim, grid) = arena(&rules);
    crate::sim::team_script_vm::attach(&mut sim);
    let reactor = spawn(&mut sim, &rules, "YAPOWR", "YuriCountry", 24, 10);
    let infantry = spawn(&mut sim, &rules, "INIT", "YuriCountry", 10, 10);
    let _team = seek_team(&mut sim, 62, vec![infantry]);
    assert!(run_until(&mut sim, &rules, &grid, 30, |sim| {
        entity(sim, infantry).seldom.radio_contacts.slot(0) == Some(reactor)
    }));

    sim.despawn_entity_for_test(reactor);

    assert!(run_until(&mut sim, &rules, &grid, 300, |sim| {
        !entity(sim, infantry).seeking_building_entry()
    }));
    let foot = entity(&sim, infantry);
    assert!(foot.passenger_role().is_none());
    assert_ne!(
        sim.entities().mission(infantry).unwrap().current(),
        MissionId::from_known(MissionType::Enter)
    );
    let team = seek_team(&mut sim, 62, Vec::new());
    assert!(
        team_can_add(
            sim.object_placement_scope_depth(),
            sim.entities(),
            sim.interner(),
            sim.team_script_vm().vm(),
            team,
            infantry,
            true,
            &rules
        )
        .is_some()
    );
}

/// Two seekers for a reactor's last slot: the first HELLOs it and holds its
/// one radio slot (`max(NumberOfDocks, 1)`), so the Infantry setter parks
/// the other as its pending entry (`0x0051AC6D..0x0051ACC5`). Once the
/// first is in, the full reactor answers the other's CAN_LOAD NEGATORY
/// (`TryEnterTransport @ 0x0070D825`), which drops the entry, and its Guard
/// head finds no taker and clears the latch.
#[test]
fn a_seeker_beaten_to_the_last_slot_gives_up() {
    let rules = rules();
    let (mut sim, grid) = arena(&rules);
    crate::sim::team_script_vm::attach(&mut sim);
    let reactor = spawn(&mut sim, &rules, "YAPOWR", "YuriCountry", 16, 10);
    absorb(&mut sim, &rules, reactor, 4);
    let near = spawn(&mut sim, &rules, "INIT", "YuriCountry", 12, 10);
    let far = spawn(&mut sim, &rules, "INIT", "YuriCountry", 8, 10);
    let _team = seek_team(&mut sim, 62, vec![near, far]);
    assert!(run_until(&mut sim, &rules, &grid, 30, |sim| {
        [near, far]
            .iter()
            .all(|&id| entity(sim, id).seeking_building_entry())
    }));

    assert!(run_until(&mut sim, &rules, &grid, 900, |sim| {
        entity(sim, near).passenger_role().inside_transport_id() == Some(reactor)
            && !entity(sim, far).seeking_building_entry()
    }));
    assert_eq!(
        entity(&sim, reactor)
            .passenger_role()
            .cargo()
            .unwrap()
            .count(),
        5
    );
    let foot = entity(&sim, far);
    assert!(foot.passenger_role().is_none());
    assert_ne!(
        sim.entities().mission(far).unwrap().current(),
        MissionId::from_known(MissionType::Enter)
    );
}

/// Script action 63 (`0x006E9EC8`) through the team pass: the occupier a
/// bunker admits leaves the team, the vehicle stays, and the action is
/// finished.
#[test]
fn script_action_63_sends_the_members_a_bunker_admits() {
    let rules = rules();
    let (mut sim, _) = arena(&rules);
    crate::sim::team_script_vm::attach(&mut sim);
    let _bunker = spawn(&mut sim, &rules, "NABNKR", "YuriCountry", 18, 10);
    let infantry = spawn(&mut sim, &rules, "E1", "YuriCountry", 10, 10);
    let tank = spawn(&mut sim, &rules, "LTNK", "YuriCountry", 10, 12);
    let team = seek_team(&mut sim, 63, vec![infantry, tank]);

    sim.run_team_ai_pass(&rules, None, &mut FrameEffects::default());

    let state = sim.team_script_vm().vm().team(team).unwrap();
    assert_eq!(state.members().collect::<Vec<_>>(), [tank]);
    assert!(state.advance_pending());
    assert_eq!(sim.team_script_vm().team_for_member(infantry), None);
    assert!(entity(&sim, infantry).should_enter_occupiable_for_test());
    assert!(!entity(&sim, tank).seeking_building_entry());
}

/// Two occupiers of one team garrison in arrival order (`Occupants.AddItem`,
/// `0x00522970..0x0052297C`), so the bunker fires first through the first
/// one in (`+0x688[+0x69C]`, `0x00452742..0x00452759`), then the second.
#[test]
fn two_occupiers_garrison_in_arrival_order_and_fire_in_that_order() {
    let rules = rules();
    let (mut sim, grid) = arena(&rules);
    crate::sim::team_script_vm::attach(&mut sim);
    let bunker = spawn(&mut sim, &rules, "NABNKR", "YuriCountry", 16, 10);
    let near = spawn(&mut sim, &rules, "E1", "YuriCountry", 13, 10);
    let far = spawn(&mut sim, &rules, "E1", "YuriCountry", 8, 12);
    let _team = seek_team(&mut sim, 63, vec![far, near]);

    assert!(run_until(&mut sim, &rules, &grid, 900, |sim| {
        occupants(sim, bunker).len() == 2
    }));

    assert_eq!(occupants(&sim, bunker), [near, far]);
    let object = rules.object("NABNKR").unwrap();
    for (index, expected) in [(0, near), (1, far)] {
        let building = sim.entities_mut_for_test().get_mut(bunker).unwrap();
        building
            .passenger_role_mut_for_test()
            .occupants_mut_for_test()
            .set_fire_index_for_test(index);
        assert_eq!(
            crate::sim::test_hooks::firing_occupant_id_for_test(entity(&sim, bunker), object),
            Some(expected)
        );
    }
}

/// A bunker filled while the occupier walks to it: the occupier arm asks
/// CanBeOccupiedBy again on arrival, drops the destination and scatters
/// (`0x005196DD..0x00519700`); Mission_Capture then idles it, and its Guard
/// head finds no bunker with room and clears the latch.
#[test]
fn an_occupier_turned_away_at_a_full_bunker_gives_up() {
    let rules = rules();
    let (mut sim, grid) = arena(&rules);
    crate::sim::team_script_vm::attach(&mut sim);
    let bunker = spawn(&mut sim, &rules, "NABNKR", "YuriCountry", 16, 10);
    let infantry = spawn(&mut sim, &rules, "E1", "YuriCountry", 10, 10);
    let _team = seek_team(&mut sim, 63, vec![infantry]);
    assert!(run_until(&mut sim, &rules, &grid, 30, |sim| {
        entity(sim, infantry).should_enter_occupiable_for_test()
    }));
    for id in 1000..1005 {
        sim.entities_mut_for_test()
            .get_mut(bunker)
            .unwrap()
            .passenger_role_mut_for_test()
            .occupants_mut_for_test()
            .add_for_test(id);
    }

    assert!(run_until(&mut sim, &rules, &grid, 900, |sim| {
        !entity(sim, infantry).seeking_building_entry()
    }));
    let foot = entity(&sim, infantry);
    assert!(!sim.entities().in_limbo(infantry));
    assert!(foot.passenger_role().is_none());
    assert_ne!(
        sim.entities().mission(infantry).unwrap().current(),
        MissionId::from_known(MissionType::Capture)
    );
}

/// Script action 61 (`0x006E9E3E`) through the team pass: of two Gattling
/// Tanks and a Chaos Drone with one free bunker, the first tank in the
/// list takes it and leaves the team; the second, though nearer, finds it
/// held and the drone is refused, so both stay. The action is finished.
#[test]
fn script_action_61_sends_the_members_a_tank_bunker_takes() {
    let rules = rules();
    let (mut sim, _) = arena(&rules);
    crate::sim::team_script_vm::attach(&mut sim);
    let bunker = spawn(&mut sim, &rules, "NATBNK", "YuriCountry", 18, 10);
    let first = spawn(&mut sim, &rules, "YTNK", "YuriCountry", 10, 10);
    let drone = spawn(&mut sim, &rules, "CAOS", "YuriCountry", 10, 12);
    let second = spawn(&mut sim, &rules, "YTNK", "YuriCountry", 14, 12);
    let team = seek_team(&mut sim, 61, vec![first, drone, second]);

    sim.run_team_ai_pass(&rules, None, &mut FrameEffects::default());

    let state = sim.team_script_vm().vm().team(team).unwrap();
    assert_eq!(state.members().collect::<Vec<_>>(), [drone, second]);
    assert!(state.advance_pending());
    assert_eq!(sim.team_script_vm().team_for_member(first), None);
    let foot = entity(&sim, first);
    assert_eq!(foot.seldom.radio_contacts.slot(0), Some(bunker));
    assert_eq!(
        foot.navigation.nav_com(),
        Some(NavTargetRef::object(bunker))
    );
    assert_eq!(
        sim.entities().mission(first).unwrap().current(),
        MissionId::from_known(MissionType::Enter)
    );
    assert_eq!(sim.entities().bunker(second).link(), BunkerLink::None);
    assert!(entity(&sim, second).seldom.radio_contacts.is_empty());
}

#[test]
fn script_action_67_seeks_an_enemy_vehicle_only_in_ares() {
    use crate::sim::team_script_vm::passes::SimTeamActions;
    for (enabled, form) in [(false, false), (true, false), (false, true), (true, true)] {
        let admitted = enabled && form;
        let _ares = crate::rules::ares_switch::read_ares_way(form);
        let ini = crate::sim::arena_fixture::clear_ground_ini(
            &RULES.replace("[INIT]", "[INIT]\nVehicleThief=yes"),
        );
        let mut rules = RuleSet::from_ini(&crate::rules::tiberium_type::with_tiberium_image_slots(
            &ini,
        ))
        .unwrap();
        rules.set_ares_for_test(enabled);
        assert_eq!(rules.ares_form(), form);
        assert!(rules.object("INIT").unwrap().vehicle_thief);
        let (mut sim, grid) = arena(&rules);
        crate::sim::team_script_vm::attach(&mut sim);
        let thief = spawn(&mut sim, &rules, "INIT", "YuriCountry", 10, 10);
        let ally = spawn(&mut sim, &rules, "LTNK", "YuriCountry", 10, 12);
        let enemy = spawn(&mut sim, &rules, "LTNK", "Americans", 15, 10);
        let tank = spawn(&mut sim, &rules, "LTNK", "YuriCountry", 10, 14);
        let team = seek_team(&mut sim, 67, vec![thief, tank]);
        sim.team_step_script(team, &rules, None, &mut FrameEffects::default());
        let state = sim.team_script_vm().vm().team(team).unwrap();
        assert_eq!(state.advance_pending(), admitted);
        assert_eq!(state.members().any(|m| m == thief), !admitted);
        assert!(state.members().any(|m| m == tank));
        assert_eq!(
            entity(&sim, thief).navigation.nav_com(),
            admitted.then_some(NavTargetRef::object(enemy))
        );

        if admitted {
            let owner = entity(&sim, thief).owner();
            assert!(run_until(&mut sim, &rules, &grid, 900, |sim| {
                entity(sim, enemy).owner() == owner
            }));
            assert_eq!(entity(&sim, ally).owner(), owner);
        }
    }
}
