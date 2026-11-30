//! Ares urban combat and raidable garrisons: the occupier admission
//! (`10017060`, hook `0x457D58`), the raid (`10017240`, `100136C0`) and the
//! pass-through hit (`BulletExt::DamageOccupants @ 10019AC0`).

use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::house_state::HouseState;
use crate::sim::world::{FrameEffects, Simulation, UninitContext};

const RULES: &str = "\
[InfantryTypes]
0=GI
1=E2
[VehicleTypes]
0=TANK
[AircraftTypes]
[BuildingTypes]
0=BNK
[Warheads]
0=AP
[GI]
Strength=100
Speed=4
Sight=4
Occupier=yes
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
[E2]
Strength=100
Speed=4
Sight=4
Occupier=yes
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
[TANK]
Strength=400
Speed=4
ROT=5
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}
Primary=Gun
[Gun]
Damage=30
ROF=50
Range=5
Projectile=Invisible
Warhead=AP
[Invisible]
Inviso=yes
SubjectToTrenches=no
[AP]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
[BNK]
Strength=1000
TechLevel=1
CanBeOccupied=yes
MaxNumberOccupants=5
Bunker.Raidable=yes
CanBeOccupiedBy=GI
UC.PassThrough=100%
UC.DamageMultiplier=50%
";

fn rules() -> RuleSet {
    RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(RULES),
        &IniFile::from_str("[BNK]\nFoundation=2x2\n"),
    )
    .expect("garrison rules")
}

/// Americans (human) and Russians (computer), in that house order.
fn arena(rules: &RuleSet) -> (Simulation, crate::sim::pathfinding::PathGrid) {
    let mut sim = Simulation::with_seed(0x457D58);
    for (name, side, human) in [("Americans", 0, true), ("Russians", 1, false)] {
        let id = sim.interner.intern(name);
        sim.houses
            .register(HouseState::new(id, side, None, human, 0, 10));
    }
    let grid = crate::sim::arena_fixture::flat_arena(&mut sim, rules);
    (sim, grid)
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, owner: &str, rx: u16, ry: u16) -> u64 {
    sim.spawn_object_at_height(kind, owner, rx, ry, 0, 0, rules)
        .unwrap_or_else(|| panic!("{kind} spawns"))
}

fn owner(sim: &Simulation, id: u64) -> &str {
    sim.interner
        .resolve(sim.substrate.entities.get(id).unwrap().owner())
}

/// `CanBeOccupiedBy=GI` keeps E2 out; `Bunker.Raidable=yes` lets the
/// Americans' GI into the Russians' empty building, which then is theirs
/// until it is empty again.
#[test]
fn an_occupier_raids_an_empty_raidable_building_until_it_empties() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules();
    let (mut sim, _grid) = arena(&rules);
    let bunker = spawn(&mut sim, &rules, "BNK", "Russians", 10, 10);
    let gi = spawn(&mut sim, &rules, "GI", "Americans", 12, 10);
    let e2 = spawn(&mut sim, &rules, "E2", "Americans", 12, 12);
    let admits = |sim: &Simulation, id| {
        crate::sim::passenger::building_can_be_occupied_by(sim, &rules, bunker, id)
    };
    assert!(!admits(&sim, e2), "CanBeOccupiedBy");
    assert!(admits(&sim, gi), "an empty raidable building");

    assert!(
        crate::sim::passenger::add_garrison_occupant(
            &mut sim,
            &rules,
            gi,
            bunker,
            None,
            &mut FrameEffects::default(),
        )
        .unwrap()
    );
    assert_eq!(owner(&sim, bunker), "Americans", "raided");

    crate::sim::passenger::garrison_eject::kill_building_occupants(
        &mut sim,
        bunker,
        None,
        UninitContext::new(&rules),
    );
    assert_eq!(owner(&sim, bunker), "Russians", "returned when empty");
}

#[test]
fn ares_p1_campaign_player_houses_share_garrisons_without_raiding() {
    use crate::sim::passenger::{add_garrison_occupant, building_can_be_occupied_by};
    use crate::sim::scenario_session::ScenarioGameMode;

    for ares in [false, true] {
        let _ares = crate::rules::ares_switch::read_ares_way(ares);
        let rules = rules();
        let (mut sim, _grid) = arena(&rules);
        let russians = sim.interner.get("Russians").unwrap();
        sim.houses
            .get_mut(&russians)
            .unwrap()
            .set_player_control_for_test(true);
        let bunker = spawn(&mut sim, &rules, "BNK", "Russians", 10, 10);
        let occupant = spawn(&mut sim, &rules, "GI", "Russians", 12, 10);
        let visitor = spawn(&mut sim, &rules, "GI", "Americans", 12, 11);
        let mut effects = FrameEffects::default();
        assert!(
            add_garrison_occupant(&mut sim, &rules, occupant, bunker, None, &mut effects).unwrap()
        );

        sim.session.set_game_mode(ScenarioGameMode::Skirmish);
        assert!(!building_can_be_occupied_by(&sim, &rules, bunker, visitor));
        sim.session.set_game_mode(ScenarioGameMode::Campaign);
        assert!(building_can_be_occupied_by(&sim, &rules, bunker, visitor));
        assert!(
            add_garrison_occupant(&mut sim, &rules, visitor, bunker, None, &mut effects).unwrap()
        );
        assert_eq!(owner(&sim, bunker), "Russians");
        let building = sim.substrate.entities.get(bunker).unwrap();
        assert_eq!(building.passenger_role().occupants().count(), 2);
        assert!(!building.seldom.ares.ares_raid.raided());
    }
}

/// With `UC.PassThrough=100%` and a projectile that is not
/// `SubjectToTrenches`, the shot passes through to the occupant with
/// `UC.DamageMultiplier=50%` of its damage, and the building takes none.
#[test]
fn a_shot_passes_through_to_an_occupant() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules();
    let (mut sim, grid) = arena(&rules);
    let bunker = spawn(&mut sim, &rules, "BNK", "Russians", 10, 10);
    let gi = spawn(&mut sim, &rules, "GI", "Russians", 12, 12);
    assert!(
        crate::sim::passenger::add_garrison_occupant(
            &mut sim,
            &rules,
            gi,
            bunker,
            None,
            &mut FrameEffects::default(),
        )
        .unwrap()
    );
    let tank = spawn(&mut sim, &rules, "TANK", "Americans", 13, 10);
    let sender = sim.interner.get("Americans").unwrap();
    let tick = sim.session.tick() + 1;
    sim.queue_command(CommandEnvelope::new(
        sender,
        tick,
        Command::Attack {
            attacker_id: tank,
            target_id: bunker,
        },
    ));
    let health = |sim: &Simulation, id| sim.substrate.entities.get(id).unwrap().health.current();
    for _ in 0..200 {
        let commands = sim.take_due_commands();
        sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 33);
        if health(&sim, gi) < 100 {
            break;
        }
    }
    assert_eq!(health(&sim, gi), 85);
    assert_eq!(health(&sim, bunker), 1000);
}

fn trench_rules() -> RuleSet {
    let text = RULES.replace("0=BNK\n", "0=BNK\n1=TRN\n2=TRX\n")
        + "[TRN]\nStrength=500\nTechLevel=1\nCanBeOccupied=yes\nMaxNumberOccupants=2\n\
           IsTrench=Sand\nBunker.Raidable=yes\n\
           [TRX]\nStrength=500\nTechLevel=1\nCanBeOccupied=yes\nMaxNumberOccupants=2\n\
           IsTrench=Wood\n";
    RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(&text),
        &IniFile::from_str("[TRN]\nFoundation=1x1\n[TRX]\nFoundation=1x1\n"),
    )
    .expect("trench rules")
}

#[test]
fn builtin_trench_redirect_uses_authored_kind_and_receiver_admission() {
    use crate::rules::native_processing::RulesLayerStack;

    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[BuildingTypes]\n0=TRN\n[InfantryTypes]\n0=GI\n         [TRN]\nStrength=100\nFoundation=1x1\nCanBeOccupied=yes\nMaxNumberOccupants=2\nIsTrench=Sand\n         [GI]\nStrength=100\nOccupier=yes\n",
    );
    let rules = RuleSet::from_rules_layers(&RulesLayerStack::new(ini).with_ares_keys_off(true))
        .unwrap();
    assert!(!rules.ares());
    let (mut sim, _) = arena(&rules);
    let source = spawn(&mut sim, &rules, "TRN", "Americans", 10, 10);
    let receiver = spawn(&mut sim, &rules, "TRN", "Americans", 11, 10);
    let soldier = spawn(&mut sim, &rules, "GI", "Americans", 9, 10);
    assert!(crate::sim::passenger::add_garrison_occupant(
        &mut sim, &rules, soldier, source, None, &mut FrameEffects::default(),
    ).unwrap());
    let record = sim.encode_ares_trench_redirect_record(source, receiver).unwrap();
    let envelope = sim.decode_native_command_record(&record, 0).unwrap();
    assert!(sim.apply_command("Americans", &envelope.payload, Some(&rules)));
    assert_eq!(
        sim.entities().get(receiver).unwrap().passenger_role().occupants().ids(),
        [soldier],
    );
}

/// Trench traversal (#666): `canTraverseTo` (`10011690`) admits only a
/// trench of the same kind whose Location lies within 256 leptons, with
/// room; the TrenchRedirectClick event (0x60, `1006A170`) round-trips its
/// Cell and source, and its handler (`1006A540`) runs `doTraverseTo`
/// (`100130E0`): the source's heads move while the target has room, and an
/// emptied raided trench goes back to its house (evalRaidStatus).
#[test]
fn trench_redirect_moves_heads_into_a_neighbour_and_returns_a_raided_trench() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = trench_rules();
    let (mut sim, _grid) = arena(&rules);
    let raided = spawn(&mut sim, &rules, "TRN", "Russians", 10, 10);
    let east = spawn(&mut sim, &rules, "TRN", "Americans", 11, 10);
    let south = spawn(&mut sim, &rules, "TRN", "Americans", 10, 11);
    let diagonal = spawn(&mut sim, &rules, "TRN", "Americans", 11, 11);
    let other_kind = spawn(&mut sim, &rules, "TRX", "Americans", 9, 10);
    let gis = [(14, 10), (14, 12), (14, 14)]
        .map(|(rx, ry)| spawn(&mut sim, &rules, "GI", "Americans", rx, ry));
    for (gi, building) in [(gis[0], raided), (gis[1], raided), (gis[2], east)] {
        assert!(
            crate::sim::passenger::add_garrison_occupant(
                &mut sim,
                &rules,
                gi,
                building,
                None,
                &mut FrameEffects::default(),
            )
            .unwrap()
        );
    }
    assert_eq!(owner(&sim, raided), "Americans", "raided");
    assert!(
        !sim.ares_can_traverse_to(raided, diagonal, &rules),
        "362 leptons"
    );
    assert!(
        !sim.ares_can_traverse_to(raided, other_kind, &rules),
        "another kind"
    );
    assert!(
        !sim.ares_can_traverse_to(south, raided, &rules),
        "nobody to move"
    );

    let redirect = |sim: &mut Simulation, target| {
        let record = sim
            .encode_ares_trench_redirect_record(raided, target)
            .unwrap();
        let envelope = sim.decode_native_command_record(&record, 0).unwrap();
        let sender = sim.interner.resolve(envelope.owner).to_owned();
        sim.apply_command(&sender, &envelope.payload, Some(&rules))
    };
    // One free slot east: only the head moves.
    assert!(redirect(&mut sim, east));
    let occupants = |sim: &Simulation, id| {
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .passenger_role()
            .occupants()
            .ids()
            .to_vec()
    };
    assert_eq!(occupants(&sim, east), [gis[2], gis[0]]);
    assert_eq!(occupants(&sim, raided), [gis[1]]);
    assert_eq!(
        sim.substrate
            .entities
            .get(gis[0])
            .unwrap()
            .passenger_role()
            .inside_transport_id(),
        Some(east)
    );
    assert!(!redirect(&mut sim, east), "full");
    assert_eq!(owner(&sim, raided), "Americans");
    // The last occupant leaves south; the empty trench is returned.
    assert!(redirect(&mut sim, south));
    assert_eq!(occupants(&sim, south), [gis[1]]);
    assert!(occupants(&sim, raided).is_empty());
    assert_eq!(owner(&sim, raided), "Russians", "returned when empty");
}

#[test]
fn delegated_trench_redirect_only_checks_occupants_that_would_move() {
    use crate::sim::control_authority::{ControlGrant, ControlGrantLevel};
    use crate::sim::scenario_session::ScenarioGameMode;

    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = trench_rules();
    let (mut sim, _grid) = arena(&rules);
    let alpha = sim.interner.get("Americans").unwrap();
    let gamma = sim.interner.intern("Gamma");
    sim.houses
        .register(HouseState::new(gamma, 2, None, false, 0, 10));
    sim.session.set_game_mode(ScenarioGameMode::Lan);
    sim.session.set_current_house_for_test(Some(alpha));
    sim.session
        .install_shared_house_sources_for_test(vec![0, 0], Some(0));
    sim.install_control_grants(vec![ControlGrant {
        source: 0,
        house: 1,
        level: ControlGrantLevel::UnitsOnly,
    }])
    .unwrap();

    let source = spawn(&mut sim, &rules, "TRN", "Russians", 10, 10);
    let one_slot = spawn(&mut sim, &rules, "TRN", "Gamma", 11, 10);
    let two_slots = spawn(&mut sim, &rules, "TRN", "Gamma", 10, 11);
    let authorized = spawn(&mut sim, &rules, "GI", "Russians", 14, 10);
    let unauthorized = spawn(&mut sim, &rules, "GI", "Gamma", 14, 12);
    let resident = spawn(&mut sim, &rules, "GI", "Gamma", 14, 14);
    for (rider, building) in [
        (authorized, source),
        (unauthorized, source),
        (resident, one_slot),
    ] {
        sim.techno_limbo_with_context(rider, UninitContext::new(&rules));
        assert!(
            sim.substrate
                .attach_garrison_occupant(building, rider)
                .is_some()
        );
    }
    let occupants = |sim: &Simulation, id| {
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .passenger_role()
            .occupants()
            .ids()
            .to_vec()
    };
    let redirect = |sim: &mut Simulation, target| {
        let record = sim
            .encode_ares_trench_redirect_record(source, target)
            .unwrap();
        assert_eq!(record.house_id(), 0);
        let envelope = sim.decode_native_command_record(&record, 0).unwrap();
        assert_eq!(envelope.owner, alpha);
        sim.apply_command_with_overlays(
            Some(record.house_id()),
            "Americans",
            &envelope.payload,
            &rules,
            Some(rules.overlay_registry()),
            &mut FrameEffects::default(),
        )
    };

    assert!(!redirect(&mut sim, two_slots));
    assert_eq!(occupants(&sim, source), [authorized, unauthorized]);
    assert!(occupants(&sim, two_slots).is_empty());
    assert!(redirect(&mut sim, one_slot));
    assert_eq!(occupants(&sim, source), [unauthorized]);
    assert_eq!(occupants(&sim, one_slot), [resident, authorized]);
}
