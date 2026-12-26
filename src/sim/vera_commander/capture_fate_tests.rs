//! Captured units left to their fate (`KeepCaptureFate=`).

use super::bound_for_fate;
use crate::rules::mission_data::MissionType;
use crate::rules::ruleset::RuleSet;
use crate::rules::vera_ai::AiProfile;
use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
use crate::sim::command::Command;
use crate::sim::house_state::HouseDifficulty;
use crate::sim::intern::InternedId;
use crate::sim::vera_commander::model::Profiles;
use crate::sim::vera_commander::view::View;
use crate::sim::world::Simulation;

/// Power plants, a Grinder, a Bio Reactor that takes infantry, tanks and
/// infantry.
fn rules() -> RuleSet {
    RuleSet::from_ini_with_fixed_art_for_test(
        &clear_ground_ini(
            "[Countries]\n0=Americans\n1=Russians\n\
             [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
             [Warheads]\n0=AP\n\
             [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [Gun]\nDamage=40\nROF=20\nRange=5\nWarhead=AP\nProjectile=SHELL\n\
             [Pistol]\nDamage=5\nROF=30\nRange=2\nWarhead=AP\nProjectile=SHELL\n\
             [SHELL]\nAG=yes\n\
             [Eaten]\nRate=.016\n\
             [InfantryTypes]\n0=E1\n\
             [E1]\nStrength=100\nCost=100\nSpeed=4\nSight=5\nPrimary=Pistol\n\
             Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n\
             [VehicleTypes]\n0=YTNK\n\
             [YTNK]\nStrength=375\nCost=600\nSpeed=6\nSight=6\nTurret=yes\nPrimary=Gun\n\
             Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
             [BuildingTypes]\n0=NAPOWR\n1=YAGRND\n2=YAPOWR\n\
             [NAPOWR]\nStrength=600\nCost=800\nPower=200\nSight=14\n\
             [YAGRND]\nStrength=1000\nCost=800\nGrinding=yes\nPower=-50\n\
             [YAPOWR]\nStrength=750\nCost=600\nPower=150\nInfantryAbsorb=yes\nPassengers=5\n\
             SizeLimit=15\nExtraPower=100\n",
        ),
        &crate::rules::ini_parser::IniFile::from_str(
            "[NAPOWR]\nFoundation=2x2\n[YAGRND]\nFoundation=2x2\n[YAPOWR]\nFoundation=2x2\n",
        ),
    )
    .unwrap()
}

/// The arena with Russians, a Hard computer playing `profile`, at home round
/// (12, 12): its power plant, Grinder (16, 8), Bio Reactor (8, 16), two tanks
/// and an infantryman; and an American power plant its own plant sees, so it
/// knows the enemy. Answers the sim, the Russians, the Grinder, the Bio
/// Reactor, the tanks and the infantryman.
struct Arena {
    sim: Simulation,
    owner: InternedId,
    enemy_plant: u64,
    grinder: u64,
    reactor: u64,
    tanks: [u64; 2],
    infantry: u64,
}

fn arena(rules: &RuleSet, profile: AiProfile) -> Arena {
    let mut sim = rival_arena_with_size(rules, 23, 48);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    sim.set_input_delay_ticks(0);
    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .short_game = false;
    let americans = sim.interner().get("Americans");
    sim.session_mut_for_test()
        .set_current_house_for_test(americans);
    let owner = sim.interner().get("Russians").unwrap();
    {
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(profile, rules, 0, 0);
        crate::sim::commander_bridge::fixtures::set_base_center(house, (12, 12));
    }
    sim.spawn_object("NAPOWR", "Russians", 12, 12, 0, rules)
        .unwrap();
    let enemy_plant = sim
        .spawn_object("NAPOWR", "Americans", 24, 12, 0, rules)
        .unwrap();
    let grinder = sim
        .spawn_object("YAGRND", "Russians", 16, 8, 0, rules)
        .unwrap();
    let reactor = sim
        .spawn_object("YAPOWR", "Russians", 8, 16, 0, rules)
        .unwrap();
    let tanks = [(10, 26), (14, 26)].map(|(x, y)| {
        sim.spawn_object("YTNK", "Russians", x, y, 0, rules)
            .unwrap()
    });
    let infantry = sim
        .spawn_object("E1", "Russians", 20, 26, 0, rules)
        .unwrap();
    Arena {
        sim,
        owner,
        enemy_plant,
        grinder,
        reactor,
        tanks,
        infantry,
    }
}

/// Seek a Grinder and queue Eaten for the next frame.
fn send_to_grinder(sim: &mut Simulation, rules: &RuleSet, unit: u64) {
    assert!(sim.foot_enter_grinder(unit, rules), "a Grinder takes it");
    sim.apply_call_follow_ups_for_test(rules);
}

/// The capture fate "Put in Bio Reactor" for `unit`.
fn send_to_reactor(sim: &mut Simulation, rules: &RuleSet, unit: u64) {
    assert!(
        sim.foot_enter_bio_reactor(unit, rules),
        "a Bio Reactor takes it"
    );
    sim.apply_call_follow_ups_for_test(rules);
}

/// The unit's mission: the queued one when it has one.
fn mission(sim: &Simulation, id: u64) -> Option<MissionType> {
    sim.entities().mission(id).and_then(|mission| {
        if mission.queued() == crate::sim::mission::MissionId::NONE {
            mission.current().known()
        } else {
            mission.queued().known()
        }
    })
}

/// The commander think, attached as `vera20k_core::sim_drivers()` would.
fn attach(sim: &mut Simulation) {
    sim.attach_drivers(crate::sim::drivers::SimDrivers {
        commander: Some(crate::sim::vera_commander::driver()),
        ext: None,
        teams: None,
    });
}

/// The units a command of `commands` orders.
fn ordered(commands: &[Command]) -> Vec<u64> {
    commands
        .iter()
        .filter_map(|command| match command {
            Command::Move { entity_id, .. }
            | Command::MoveToObject { entity_id, .. }
            | Command::AttackMove { entity_id, .. }
            | Command::MegaMission { entity_id, .. }
            | Command::Guard { entity_id, .. }
            | Command::Stop { entity_id }
            | Command::Scatter { entity_id }
            | Command::DeployMcv { entity_id }
            | Command::ToggleInfantryDeploy { entity_id } => Some(*entity_id),
            Command::Attack { attacker_id, .. } | Command::ForceAttackCell { attacker_id, .. } => {
                Some(*attacker_id)
            }
            Command::CaptureBuilding { engineer_id, .. } => Some(*engineer_id),
            _ => None,
        })
        .collect()
}

/// One commander think; its orders.
fn think_once(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    profile: AiProfile,
    state: &mut crate::sim::vera_commander::CommanderState,
) -> Vec<Command> {
    let tuning = rules.ai_rules(profile).vera_brain_tuning().unwrap().clone();
    let profiles = Profiles::new(sim.interner(), rules);
    crate::sim::vera_commander::think(
        sim,
        rules,
        &profiles,
        &tuning,
        owner,
        state,
        crate::sim::vera_commander::Dice::new(1),
        true,
    )
    .into_iter()
    .flatten()
    .map(|envelope| envelope.payload)
    .collect()
}

#[test]
fn a_retained_raid_cannot_redirect_a_tank_bound_for_the_grinder() {
    let rules = rules();
    let profile = AiProfile::Adaptive;
    let mut arena = arena(&rules, profile);
    let tank = arena.tanks[0];
    let mut state = crate::sim::vera_commander::CommanderState::default();
    state.army.raiders.insert(tank, arena.enemy_plant);
    send_to_grinder(&mut arena.sim, &rules, tank);
    let commands = think_once(&arena.sim, &rules, arena.owner, profile, &mut state);
    assert!(!ordered(&commands).contains(&tank), "{commands:?}");
    assert!(!state.army.raiders.contains_key(&tank));
}

/// In a match: a tank the game sends into its owner's Grinder (the capture
/// fate) keeps walking there under the VERA AI seat (`KeepCaptureFate=yes`
/// in `vera_ai_adaptive.ini`) and is ground, while the other tank is ordered
/// as before. The historical commander (its `vera_ai.ini` keeps the key off)
/// orders the tank into its army, and it never reaches the Grinder.
#[test]
fn a_tank_sent_to_the_grinder_is_ground_under_vera_ai() {
    let rules = rules();
    for (profile, keeps) in [(AiProfile::Adaptive, true), (AiProfile::Vera, false)] {
        let mut arena = arena(&rules, profile);
        let tank = arena.tanks[0];
        send_to_grinder(&mut arena.sim, &rules, tank);
        assert_eq!(mission(&arena.sim, tank), Some(MissionType::Eaten));
        // The first think's orders: the tank's only without the key; the
        // other tank's either way.
        let commands = think_once(
            &arena.sim,
            &rules,
            arena.owner,
            profile,
            &mut Default::default(),
        );
        let ordered = ordered(&commands);
        assert_eq!(!ordered.contains(&tank), keeps, "{profile:?}: {commands:?}");
        assert!(
            ordered.contains(&arena.tanks[1]),
            "{profile:?}: {commands:?}"
        );
        attach(&mut arena.sim);
        let mut left_for_army = false;
        for _ in 0..900 {
            arena.sim.advance_tick(&[], Some(&rules), None, None, 33);
            if !arena.sim.entities().is_alive(tank) {
                break;
            }
            left_for_army |= mission(&arena.sim, tank) != Some(MissionType::Eaten);
        }
        let ground = !arena.sim.entities().is_alive(tank);
        assert_eq!(ground, keeps, "{profile:?}: ground");
        assert_eq!(left_for_army, !keeps, "{profile:?}: left for the army");
        assert!(arena.sim.entities().is_alive(arena.grinder));
    }
}

/// The exact test the commander leaves a unit by: on its way, by its own
/// mission and destination, into its owner's Grinder (Eaten) or Bio Reactor
/// (Enter, as infantry). A tank ordered elsewhere is the commander's again,
/// and so is an idle one; the view leaves only the bound one out of the army,
/// and only with the key.
#[test]
fn only_a_unit_on_its_way_into_its_own_grinder_or_reactor_is_bound() {
    let rules = rules();
    let mut arena = arena(&rules, AiProfile::Adaptive);
    let (owner, [tank, other], infantry) = (arena.owner, arena.tanks, arena.infantry);
    let bound = |sim: &Simulation, id| bound_for_fate(sim, &rules, owner, id);
    assert!(!bound(&arena.sim, tank), "idle");
    assert!(!bound(&arena.sim, infantry), "idle");
    send_to_grinder(&mut arena.sim, &rules, tank);
    send_to_reactor(&mut arena.sim, &rules, infantry);
    assert_eq!(mission(&arena.sim, infantry), Some(MissionType::Enter));
    assert!(bound(&arena.sim, tank), "Eaten, for its Grinder");
    assert!(bound(&arena.sim, infantry), "Enter, for its Bio Reactor");
    assert!(!bound(&arena.sim, other), "idle");
    assert!(!bound(&arena.sim, arena.grinder), "a building");
    // For another house: not that house's Grinder.
    let americans = arena.sim.interner().get("Americans").unwrap();
    assert!(!bound_for_fate(&arena.sim, &rules, americans, tank));
    // The view leaves the two out of the army, with the key only.
    let profiles = Profiles::new(arena.sim.interner(), &rules);
    let mut view = View::read(&arena.sim, &rules, &profiles, owner, false, false).unwrap();
    let army = |view: &View| view.army().map(|unit| unit.id).collect::<Vec<_>>();
    assert!(army(&view).contains(&tank) && army(&view).contains(&infantry));
    super::leave_to_fate(&mut view, &arena.sim, &rules, &mut Default::default());
    assert_eq!(army(&view), vec![other]);
    // A player's move order on the tank: on its way elsewhere now.
    assert!(arena.sim.apply_command(
        "Russians",
        &Command::Move {
            entity_id: tank,
            target_rx: 30,
            target_ry: 30,
        },
        Some(&rules),
    ));
    assert_ne!(mission(&arena.sim, tank), Some(MissionType::Eaten));
    assert!(!bound(&arena.sim, tank), "ordered elsewhere");
    assert!(bound(&arena.sim, infantry));
    // The other tank on its way to the Grinder, which another house takes
    // over: not its own Grinder any more.
    send_to_grinder(&mut arena.sim, &rules, other);
    assert!(bound(&arena.sim, other));
    arena.sim.change_owner(arena.grinder, americans);
    assert_eq!(mission(&arena.sim, other), Some(MissionType::Eaten));
    assert!(!bound(&arena.sim, other), "another house's Grinder");
    let _ = arena.reactor;
}
