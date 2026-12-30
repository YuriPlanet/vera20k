//! Phobos `JumpjetLocomotionClass_Movement_AI_SpeedModifiers`: how fast a
//! veteran flying infantryman cruises, with the Phobos switch off and on.

use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::arena_fixture::rival_arena;
use crate::sim::combat::veterancy::RANK_VETERAN_U16;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::world::command_schedule::take_due_commands;
use vera20k_sim_world::sim::ext_state::modifiers_state::{ModifierTerms, Stat, Terms};

/// The longest step, in leptons per frame, of a flight west along a row of
/// cells.
fn cruise_speed(phobos: bool, veteran: bool) -> i32 {
    cruise_speed_with(phobos, veteran, "", None)
}

/// `module` is a Wasm module's `SpeedMultiplier` on the unit.
fn cruise_speed_with(phobos: bool, veteran: bool, extra: &str, module: Option<f64>) -> i32 {
    let phobos = if phobos { "yes" } else { "no" };
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\nPhobos={phobos}\nVeteranSpeed=1.2\n\
         [Countries]\n0=Americans\n1=Russians\n[Americans]\n[Russians]\n\
         [InfantryTypes]\n0=ROCK\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
         [ROCK]\nStrength=125\nArmor=none\nSpeed=9\nJumpJet=yes\nJumpjetSpeed=30\n\
         JumpjetClimb=20\nJumpjetHeight=500\nJumpjetNoWobbles=yes\nBalloonHover=yes\n\
         SpeedType=Hover\nMovementZone=Fly\nVeteranAbilities=FASTER\n\
         TechLevel=1\nOwner=Americans,Russians\n\
         Locomotor={{92612C46-F71F-11d1-AC9F-006008055BB5}}\n{extra}"
    )))
    .unwrap();
    let mut sim = rival_arena(&rules, 1);
    let owner = sim.interner.get("Americans").unwrap();
    let id = sim
        .spawn_object("ROCK", "Americans", 24, 18, 0xC0, &rules)
        .unwrap();
    if veteran {
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .veterancy
            .set_rank_for_test(RANK_VETERAN_U16);
    }
    if let Some(factor) = module {
        let mut stats = std::array::from_fn(|_| Terms::NONE);
        stats[Stat::Speed as usize].multiply(factor);
        let terms = ModifierTerms::new(stats, Default::default());
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .install_module_terms(Some(Box::new(terms)));
    }
    sim.queue_command(CommandEnvelope::new(
        owner,
        sim.session.tick(),
        Command::Move {
            entity_id: id,
            target_rx: 4,
            target_ry: 18,
        },
    ));
    let mut longest = 0;
    for _ in 0..400 {
        let x = |sim: &crate::sim::world::Simulation| {
            crate::sim::movement::ground_pose::position_world_coord(
                &sim.substrate.entities.get(id).unwrap().position,
            )
            .x
        };
        let before = x(&sim);
        let due = take_due_commands(&sim.session, &mut sim.pending_commands);
        let result = sim.advance_tick(&due, Some(&rules), None, None, 67);
        assert!(result.frame_committed, "{result:?}");
        // Past the acceleration and before the approach.
        if (10..15).contains(&(before / 256)) {
            longest = longest.max((before - x(&sim)).abs());
        }
    }
    assert_eq!(
        sim.substrate.entities.get(id).unwrap().position.rx(),
        4,
        "it arrived"
    );
    longest
}

#[test]
fn a_veteran_jumpjet_cruises_faster_only_with_phobos_on() {
    assert_eq!(cruise_speed(false, false), 30);
    assert_eq!(
        cruise_speed(false, true),
        30,
        "the original ignores the rank"
    );
    assert_eq!(cruise_speed(true, false), 30);
    assert_eq!(cruise_speed(true, true), 36, "VeteranSpeed=1.2");
    let slowed = "AttachEffect.AttachTypes=SLOW\n[AttachEffectTypes]\n0=SLOW\n\
                  [SLOW]\nDuration=-1\nSpeedMultiplier=0.5\n";
    assert_eq!(
        cruise_speed_with(true, false, slowed, None),
        15,
        "AttachEffect"
    );
}

/// A Wasm module's `SpeedMultiplier` comes once on top of the Phobos bonuses.
#[test]
fn a_module_speed_multiplier_scales_a_jumpjet_once() {
    assert_eq!(cruise_speed_with(false, true, "", Some(0.5)), 15);
    assert_eq!(cruise_speed_with(true, false, "", Some(0.5)), 15);
    assert_eq!(cruise_speed_with(true, true, "", Some(0.5)), 18);
}

/// The longest step, in leptons per frame, of a tank that a Magnetron pulls
/// west through the air.
fn pulled_speed(phobos: bool, veteran: bool) -> i32 {
    let phobos = if phobos { "yes" } else { "no" };
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\nPhobos={phobos}\nVeteranSpeed=1.2\n\
         [Countries]\n0=Americans\n1=Russians\n[Americans]\n[Russians]\n\
         [InfantryTypes]\n[VehicleTypes]\n0=LIFTER\n1=TANK\n[AircraftTypes]\n[BuildingTypes]\n\
         [TANK]\nStrength=2000\nArmor=heavy\nSpeed=5\nROT=5\nSize=3\nVeteranAbilities=FASTER\n\
         JumpjetSpeed=30\nJumpjetClimb=20\nJumpjetHeight=500\nJumpjetNoWobbles=yes\n\
         TechLevel=1\nOwner=Americans,Russians\n\
         Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\nMovementZone=Destroyer\n\
         [LIFTER]\nStrength=150\nArmor=light\nSpeed=5\nROT=5\nSight=10\n\
         Primary=Beam\nCanPassiveAquire=no\nTechLevel=1\nOwner=Americans,Russians\n\
         Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\nMovementZone=Destroyer\n\
         [Projectiles]\n0=Ray\n[Ray]\nInviso=yes\nImage=none\n\
         [Beam]\nDamage=5000\nROF=20\nRange=14\nMinimumRange=3\nSpeed=100\nProjectile=Ray\n\
         Warhead=Lift\n[Warheads]\n0=Lift\n[Lift]\nIsLocomotor=yes\n\
         Locomotor={{92612C46-F71F-11d1-AC9F-006008055BB5}}\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
    )))
    .unwrap();
    let mut sim = rival_arena(&rules, 1);
    let owner = sim.interner.get("Americans").unwrap();
    let lifter = sim
        .spawn_object("LIFTER", "Americans", 8, 18, 0, &rules)
        .unwrap();
    let tank = sim
        .spawn_object("TANK", "Russians", 20, 18, 0, &rules)
        .unwrap();
    if veteran {
        sim.substrate
            .entities
            .get_mut(tank)
            .unwrap()
            .veterancy
            .set_rank_for_test(RANK_VETERAN_U16);
    }
    sim.queue_command(CommandEnvelope::new(
        owner,
        sim.session.tick(),
        Command::Attack {
            attacker_id: lifter,
            target_id: tank,
        },
    ));
    let mut longest = 0;
    for _ in 0..400 {
        let x = |sim: &crate::sim::world::Simulation| {
            crate::sim::movement::ground_pose::position_world_coord(
                &sim.substrate.entities.get(tank).unwrap().position,
            )
            .x
        };
        let before = x(&sim);
        let due = take_due_commands(&sim.session, &mut sim.pending_commands);
        let result = sim.advance_tick(&due, Some(&rules), None, None, 67);
        assert!(result.frame_committed, "{result:?}");
        let held = sim
            .substrate
            .entities
            .get(tank)
            .unwrap()
            .lift()
            .swap_active();
        if held && (12..17).contains(&(before / 256)) {
            longest = longest.max((before - x(&sim)).abs());
        }
    }
    longest
}

/// A lifted tank borrows a Jumpjet locomotor, so its own bonuses count there.
#[test]
fn a_veteran_tank_in_a_magnetron_beam_moves_faster_only_with_phobos_on() {
    let original = pulled_speed(false, false);
    assert!(original > 0, "the beam pulls it");
    assert_eq!(pulled_speed(false, true), original, "the original");
    assert_eq!(pulled_speed(true, false), original, "a rookie");
    assert_eq!(
        pulled_speed(true, true),
        original * 6 / 5,
        "VeteranSpeed=1.2"
    );
}
