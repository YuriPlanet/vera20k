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
    disposal_rules("Grinding=yes")
}

fn disposal_rules(service:&str) -> RuleSet {
    priced_rules(service,600)
}

fn priced_rules(service:&str, price:i32) -> RuleSet {
    RuleSet::from_ini_with_fixed_art_for_test(
        &clear_ground_ini(
            &"[Countries]\n0=Americans\n1=Russians\n\
             [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
             [Warheads]\n0=AP\n1=Latch\n[Latch]\nParasite=yes\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [Gun]\nDamage=40\nROF=20\nRange=5\nWarhead=AP\nProjectile=SHELL\n\
             [Pistol]\nDamage=5\nROF=30\nRange=2\nWarhead=AP\nProjectile=SHELL\n\
             [SHELL]\nAG=yes\n\
             [Eaten]\nRate=.016\n\
             [InfantryTypes]\n0=E1\n1=Guard\n[Guard]\nStrength=120\nCost=400\nSpeed=4\nPrimary=Long\n[Long]\nDamage=40\nROF=30\nRange=9\nWarhead=AP\nProjectile=SHELL\n\
             [E1]\nStrength=100\nCost=100\nSpeed=4\nSight=5\nPrimary=Pistol\n\
             Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n\
             [VehicleTypes]\n0=YTNK\n1=Biter\n2=Mechanic\n3=Carrier\n4=MobileFort\n5=Shuttle\n[MobileFort]\nOpenTopped=yes\nPassengers=5\nStrength=900\nCost=2000\nSpeed=5\nPrimary=Gun\n[Shuttle]\nPassengers=5\nStrength=300\nCost=600\nSpeed=8\nPrimary=Gun\n[Carrier]\nPassengers=4\nStrength=300\nCost=500\nSpeed=6\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
             [Biter]\nStrength=80\nSpeed=8\nPrimary=Bite\n[Bite]\nDamage=10\nROF=20\nRange=1\nWarhead=Latch\nProjectile=SHELL\n\
             [Mechanic]\nStrength=200\nSpeed=6\nPrimary=Mend\n[Mend]\nDamage=-20\nROF=10\nRange=3\nWarhead=AP\nProjectile=SHELL\n\
             [YTNK]\nStrength=375\nCost=600\nSpeed=6\nSight=6\nTurret=yes\nPrimary=Gun\n\
             Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
             [BuildingTypes]\n0=NAPOWR\n1=YAGRND\n2=YAPOWR\n\
             [NAPOWR]\nStrength=600\nCost=800\nPower=200\nSight=14\n\
             [YAGRND]\nStrength=1000\nCost=800\nGrinding=yes\nPower=-50\n\
             [YAPOWR]\nStrength=750\nCost=600\nPower=150\nInfantryAbsorb=yes\nPassengers=5\n\
             SizeLimit=15\nExtraPower=100\n".replace("Grinding=yes",service).replace("Cost=600\nSpeed=6", &format!("Cost={price}\nSpeed=6")),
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

#[test]
fn salvage_orders_only_quiet_units_below_half_health() {
    let rules = rules();
    let mut a = arena(&rules, AiProfile::Adaptive);
    let [low, high] = a.tanks;
    for (id, hp) in [(low, 187), (high, 188), (a.infantry, 50)] {
        a.sim
            .entities_mut_for_test()
            .health_mut(id)
            .unwrap()
            .set_for_test(hp);
    }
    let mut state = Default::default();
    let run = |a: &Arena| {
        think_once(
            &a.sim,
            &rules,
            a.owner,
            AiProfile::Adaptive,
            &mut Default::default(),
        )
    };
    let cmds = think_once(&a.sim, &rules, a.owner, AiProfile::Adaptive, &mut state);
    let recycled = |c: &Command| {
        matches!(
            c,
            Command::MegaMission {
                mission: MissionType::Eaten,
                ..
            }
        )
    };
    assert_eq!(cmds.iter().filter(|c| recycled(c)).count(), 1, "{cmds:?}");
    assert!(cmds.iter().any(|c|matches!(c,Command::MegaMission{entity_id,mission:MissionType::Eaten,..} if *entity_id==low)));
    a.sim
        .spawn_object("YTNK", "Americans", 11, 26, 0, &rules)
        .unwrap();
    assert!(!run(&a).iter().any(recycled));
}

#[test]
fn salvage_spares_an_exceptional_tank_and_moves_its_controller_home() {
    use crate::sim::capture_manager::{CaptureManagerState, ControlNode};
    let rules = priced_rules("Grinding=yes",1800);
    let mut a = arena(&rules, AiProfile::Adaptive);
    let controller = a.tanks[1];
    send_to_grinder(&mut a.sim, &rules, a.tanks[0]);
    let mut manager = CaptureManagerState::constructed(2, false);
    for victim in [a.tanks[0], a.infantry] {
        manager.enlist(ControlNode::new(
            victim,
            a.sim.interner().get("Americans").unwrap(),
            Default::default(),
        ));
    }
    a.sim
        .entities_mut_for_test()
        .get_mut(controller)
        .unwrap()
        .install_capture_manager(Box::new(manager));
    let cmds = think_once(
        &a.sim,
        &rules,
        a.owner,
        AiProfile::Adaptive,
        &mut Default::default(),
    );
    assert!(
        cmds.iter()
            .any(|c| matches!(c, Command::Stop{entity_id} if *entity_id==a.tanks[0]))
    );
    assert!(cmds.iter().any(|c|matches!(c,Command::Move{entity_id,target_ry,..} if *entity_id==controller && *target_ry<20)),"{cmds:?}");
    assert!(cmds.iter().any(|c|matches!(c,Command::MegaMission{entity_id,mission:MissionType::Eaten,..} if *entity_id==a.infantry)),"{cmds:?}");
}

#[test]
fn salvage_prefers_nearby_neutral_refunds_and_skips_immune_units() {
    let Some(data) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("amazon.mmx")
    else {
        return;
    };
    let rules = &data.rules;
    let mut sim = rival_arena_with_size(rules, 42, 48);
    let neutral = sim.intern("Neutral");
    let mut civilians =
        crate::sim::house_state::HouseState::new(neutral, 2, Some(neutral), false, 0, 10);
    crate::sim::commander_bridge::fixtures::resolve_multiplay_passive(
        &mut civilians,
        rules,
        Some("Neutral"),
    );
    sim.register_house(civilians);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let owner = sim.interner().get("Russians").unwrap();
    let h = sim.houses_mut_for_test().get_mut(&owner).unwrap();
    h.set_difficulty_for_test(HouseDifficulty::Hard);
    h.play_ai_profile(AiProfile::Adaptive, rules, 0, 0);
    crate::sim::commander_bridge::fixtures::set_base_center(h, (12, 12));
    sim.spawn_object("YAPOWR", "Russians", 9, 9, 0, rules)
        .unwrap();
    let plant = sim
        .spawn_object("YAGRND", "Russians", 15, 9, 0, rules)
        .unwrap();
    let controller = sim
        .spawn_object("YURI", "Russians", 13, 15, 0, rules)
        .unwrap();
    sim.spawn_object("GAPOWR", "Americans", 37, 37, 0, rules)
        .unwrap();
    sim.spawn_object("CAR", "Neutral", 12, 15, 0, rules)
        .unwrap();
    let cow = sim
        .spawn_object("COW", "Neutral", 16, 15, 0, rules)
        .unwrap();
    let immune = sim
        .spawn_object("MIND", "Neutral", 11, 15, 0, rules)
        .unwrap();
    assert_eq!(
        crate::sim::commander_bridge::neutral_salvage(&sim, rules, controller, immune, plant),
        None
    );
    assert!(
        crate::sim::commander_bridge::neutral_salvage(&sim, rules, controller, cow, plant)
            .is_some()
    );
    let cmds = think_once(
        &sim,
        rules,
        owner,
        AiProfile::Adaptive,
        &mut Default::default(),
    );
    assert!(cmds.iter().any(|c|matches!(c,Command::Attack{attacker_id,target_id} if *attacker_id==controller && *target_id==cow)),"{cmds:?}");

    sim.set_input_delay_ticks(0);
    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .short_game = false;
    attach(&mut sim);
    let mut taken = false;
    let mut entered = false;
    let mut refunded = false;
    for _ in 0..900 {
        let before = crate::sim::credit_income::available_money(sim.houses(), owner);
        sim.advance_tick(&[], Some(rules), None, None, 33);
        let after = crate::sim::credit_income::available_money(sim.houses(), owner);
        refunded |= after - before >= 200;
        taken |= sim.entities().get(cow).is_some_and(|e| e.owner() == owner);
        entered |= mission(&sim, cow) == Some(MissionType::Eaten);
        if !sim.entities().is_alive(cow) {
            break;
        }
    }
    assert!(
        taken && entered && !sim.entities().is_alive(cow),
        "taken {taken}, entered {entered}, controller {:?}, cow {:?}",
        mission(&sim, controller),
        mission(&sim, cow)
    );
    assert!(refunded);
    assert!(
        !sim.entities()
            .get(controller)
            .unwrap()
            .capture_manager()
            .unwrap()
            .victims()
            .any(|v| v == cow)
    );
}

#[test]
fn salvage_ra2_cloning_accepts_only_infantry() {
    let mut rules = disposal_rules("Cloning=yes");
    rules.set_ra2_for_test(true);
    let mut a = arena(&rules, AiProfile::Adaptive);
    for id in [a.tanks[0], a.infantry] {
        a.sim
            .entities_mut_for_test()
            .health_mut(id)
            .unwrap()
            .set_for_test(20);
    }
    let cmds = think_once(
        &a.sim,
        &rules,
        a.owner,
        AiProfile::Adaptive,
        &mut Default::default(),
    );
    let ids: Vec<_> = cmds
        .into_iter()
        .filter_map(|c| match c {
            Command::MegaMission {
                entity_id,
                mission: MissionType::Eaten,
                ..
            } => Some(entity_id),
            _ => None,
        })
        .collect();
    assert_eq!(ids, vec![a.infantry]);
}

#[test]
fn nearby_tank_helps_clear_overload_without_becoming_a_target() {
    check_overload(false);
}

#[test]
fn other_controllers_can_clear_an_unarmed_overload_without_becoming_targets() {
    check_overload(true);
}

#[test]
fn local_help_frees_a_full_link_only_away_from_a_refund() {
    for (plant, expected) in [(None, true), (Some(20), false), (Some(32), true)] {
    let Some(data) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("amazon.mmx")
    else {
        return;
    };
    let rules = &data.rules;
    let mut sim = rival_arena_with_size(rules, 42, 48);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    sim.set_input_delay_ticks(0);
    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .short_game = false;
    let owner = sim.interner().get("Russians").unwrap();
    let h = sim.houses_mut_for_test().get_mut(&owner).unwrap();
    h.set_difficulty_for_test(HouseDifficulty::Hard);
    h.play_ai_profile(AiProfile::Adaptive, rules, 0, 0);
    crate::sim::commander_bridge::fixtures::set_base_center(h, (12, 12));
    sim.spawn_object("YAPOWR", "Russians", 9, 9, 0, rules)
        .unwrap();
    sim.spawn_object("GAPOWR", "Americans", 38, 38, 0, rules)
        .unwrap();
    let ctrl = sim
        .spawn_object("YURIPR", "Russians", 13, 15, 0, rules)
        .unwrap();
    let friend = sim
        .spawn_object("MTNK", "Russians", 14, 15, 0, rules)
        .unwrap();
    if let Some(x) = plant {
        sim.spawn_object("YAGRND", "Russians", x, 17, 0, rules).unwrap();
    }
    let victim = sim.spawn_object("HTK", "Americans", 17, 15, 0, rules).unwrap();
    assert!(sim.capture_unit_for_test(ctrl, victim, rules, None, &mut Default::default()));
    let cmds = think_once(&sim, rules, owner, AiProfile::Adaptive, &mut Default::default());
    assert_eq!(cmds.iter().any(|c| matches!(c, Command::ForceAttackCell {
        attacker_id, target_rx: 17, target_ry: 15
    } if *attacker_id == friend)), expected, "{plant:?} {cmds:?}");
    }
}

fn check_overload(need_help: bool) {
    let Some(data) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("amazon.mmx")
    else {
        return;
    };
    let rules = &data.rules;
    let mut sim = rival_arena_with_size(rules, 42, 48);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    sim.set_input_delay_ticks(0);
    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .short_game = false;
    let owner = sim.interner().get("Russians").unwrap();
    let h = sim.houses_mut_for_test().get_mut(&owner).unwrap();
    h.set_difficulty_for_test(HouseDifficulty::Hard);
    h.play_ai_profile(AiProfile::Adaptive, rules, 0, 0);
    crate::sim::commander_bridge::fixtures::set_base_center(h, (12, 12));
    sim.spawn_object("YAPOWR", "Russians", 9, 9, 0, rules)
        .unwrap();
    sim.spawn_object("GAPOWR", "Americans", 38, 38, 0, rules)
        .unwrap();
    let ctrl = sim
        .spawn_object("MIND", "Russians", 13, 15, 0, rules)
        .unwrap();
    let friend = sim
        .spawn_object("MTNK", "Russians", 14, 15, 0, rules)
        .unwrap();
    let mut helpers = Vec::new();
    let mut support_controllers = Vec::new();
    if need_help {
        for (ty, y) in [("MIND", 16), ("YURI", 17)] {
            let other = sim.spawn_object(ty, "Russians", 12, y, 0, rules).unwrap();
            let id = sim
                .spawn_object("MTNK", "Americans", 14, y, 0, rules)
                .unwrap();
            assert!(sim.capture_unit_for_test(other, id, rules, None, &mut Default::default()));
            helpers.push(id);
            support_controllers.push(other);
        }
    }
    let group_type = if need_help { "CAR" } else { "MTNK" };
    let mut victims = Vec::new();
    let mut state = Default::default();
    for (x, y) in [(15, 15), (16, 15), (15, 18), (16, 18)] {
        let id = sim
            .spawn_object(group_type, "Americans", x, y, 0, rules)
            .unwrap();
        assert!(sim.capture_unit_for_test(ctrl, id, rules, None, &mut Default::default()));
        victims.push(id);
        let cmds = think_once(&sim, rules, owner, AiProfile::Adaptive, &mut state);
        if victims.len() == 4 {
            for id in &support_controllers {
                assert!(cmds.iter().any(|cmd| matches!(cmd, Command::Move { entity_id, target_ry, .. } if entity_id == id && *target_ry < 16)), "{id} {cmds:?}");
            }
        }
        let mut attackers = Vec::new();
        for cmd in cmds {
            if let Command::ForceAttackCell {
                attacker_id,
                target_rx,
                target_ry,
            } = cmd
            {
                let shooters = if need_help { &helpers } else { &victims };
                assert!(attacker_id == friend || shooters.contains(&attacker_id));
                assert!(!attackers.contains(&attacker_id));
                assert!(victims.iter().any(|&id| {
                    let pos = &sim.entities().get(id).unwrap().position;
                    id != attacker_id && (pos.rx(), pos.ry()) == (target_rx, target_ry)
                }));
                attackers.push(attacker_id);
            }
        }
        assert_eq!(
            attackers.len(),
            if victims.len() < 4 {
                0
            } else if need_help {
                3
            } else {
                5
            }
        );
    }
    let allowed = 0;
    attach(&mut sim);
    for _ in 0..900 {
        sim.advance_tick(&[], Some(rules), None, None, 33);
        if victims
            .iter()
            .filter(|&&id| sim.entities().is_alive(id))
            .count()
            <= allowed
        {
            break;
        }
    }
    let left = victims
        .iter()
        .filter(|&&id| sim.entities().is_alive(id))
        .count();
    assert!(sim.entities().is_alive(ctrl));
    assert!(sim.entities().is_alive(friend));
    assert!(helpers.iter().all(|&id| sim.entities().is_alive(id)));
    assert!(left <= allowed, "{left} survivors");
    for _ in 0..90 {
        sim.advance_tick(&[], Some(rules), None, None, 33);
    }
    for &id in victims.iter().chain(&helpers).chain([&friend]) {
        assert!(!matches!(
            sim.entities().attack_target_of(id),
            Some(crate::sim::combat::TargetKind::Cell(..))
        ));
    }
}

#[test]
fn only_an_imminent_refund_takes_precedence_over_overload() {
    for row in [11, 24] {
        for en_route in [false, true] { check_refund(row, row == 11, en_route); }
    }
}

fn check_refund(row: u16, immediate: bool, en_route: bool) {
    use crate::sim::capture_manager::{CaptureManagerState, ControlNode};
    use crate::sim::vera_commander::army::{Orders, salvage};
    let mut rules = rules();
    rules.mind_control.overload_count = vec![1, 2];
    rules.mind_control.overload_damage = vec![0, 5];
    rules.mind_control.overload_frames = vec![30, 60];
    let mut a = arena(&rules, AiProfile::Adaptive);
    let mut manager = CaptureManagerState::constructed(1, true);
    let mut victims = Vec::new();
    for x in [14, 18] {
        let id = a.sim.spawn_object("Guard", "Russians", x, row, 0, &rules).unwrap();
        crate::sim::commander_bridge::fixtures::put_world_xy(
            a.sim.entities_mut_for_test().get_mut(id).unwrap(),
            [i32::from(x) * 256 + 64, i32::from(row) * 256 + 128],
        );
        victims.push(id);
        manager.enlist(ControlNode::new(
            id, a.sim.interner().get("Americans").unwrap(), Default::default(),
        ));
    }
    a.sim.entities_mut_for_test().get_mut(a.infantry).unwrap()
        .install_capture_manager(Box::new(manager));
    rules.warhead_mut("AP").unwrap().cell_spread_f64 = 0.5;
    if en_route { for &id in &victims { send_to_grinder(&mut a.sim, &rules, id); } }
    let profiles = Profiles::new(a.sim.interner(), &rules);
    let mut v = View::read(&a.sim, &rules, &profiles, a.owner, false, false).unwrap();
    let mut orders = Orders::new(a.owner, 0, 30);
    salvage::plan(&a.sim, &rules, &mut v, &profiles, &mut Default::default(), &mut orders);
    let firing: std::collections::BTreeSet<_> = orders.into_groups().into_iter().flatten()
        .filter_map(|e| match e.payload {
            Command::ForceAttackCell { attacker_id, .. } => Some(attacker_id),
            _ => None,
        }).collect();
    if immediate {
        assert!(firing.is_empty());
    } else {
        assert!(victims.iter().all(|id| firing.contains(id)));
    }
}

#[test]
fn overload_skips_unreachable_subcells_and_releases_captives_for_recycling() {
    use crate::sim::capture_manager::{CaptureManagerState, ControlNode};
    use crate::sim::vera_commander::army::{Orders, salvage};
    let mut rules = rules();
    rules.mind_control.overload_count = vec![1, 2];
    rules.mind_control.overload_damage = vec![0, 5];
    let mut a = arena(&rules, AiProfile::Adaptive);
    let mut manager = CaptureManagerState::constructed(1, true);
    let mut victims = Vec::new();
    for x in [11, 13] {
        let id = a.sim.spawn_object("Guard", "Russians", x, 24, 0, &rules).unwrap();
        crate::sim::commander_bridge::fixtures::put_world_xy(
            a.sim.entities_mut_for_test().get_mut(id).unwrap(),
            [i32::from(x) * 256 + 64, 24 * 256 + 128],
        );
        victims.push(id);
        manager.enlist(ControlNode::new(
            id, a.sim.interner().get("Americans").unwrap(), Default::default(),
        ));
    }
    a.sim.entities_mut_for_test().get_mut(a.infantry).unwrap()
        .install_capture_manager(Box::new(manager));
    let mut state = Default::default();
    for (frame, spread) in [(0, 0.0), (30, 0.5), (60, 0.0), (120, 0.0)] {
        rules.warhead_mut("AP").unwrap().cell_spread_f64 = spread;
        let profiles = Profiles::new(a.sim.interner(), &rules);
        let mut v = View::read(&a.sim, &rules, &profiles, a.owner, false, false).unwrap();
        v.frame = frame;
        let mut orders = Orders::new(a.owner, 0, frame);
        salvage::plan(&a.sim, &rules, &mut v, &profiles, &mut state, &mut orders);
        let commands = orders.into_groups();
        let attacks = commands.iter().flatten().filter(|e|
            matches!(e.payload, Command::ForceAttackCell { .. })).count();
        if spread > 0.0 {
            assert!(attacks >= 2);
        } else {
            assert_eq!(attacks, 0);
            if frame == 60 {
                assert!(commands.iter().flatten().all(|e|
                    !matches!(e.payload, Command::MegaMission { mission: MissionType::Eaten, .. })));
                continue;
            }
            for id in &victims {
                assert!(commands.iter().flatten().any(|e|
                    matches!(e.payload, Command::MegaMission { entity_id, mission: MissionType::Eaten, .. } if entity_id == *id)),
                    "missing recycling order for {id}: {commands:?}");
            }
        }
    }
}

#[test]
fn overload_remembers_a_pair_through_a_shield_below_the_threshold() {
    use crate::sim::capture_manager::{CaptureManagerState, ControlNode};
    use crate::sim::vera_commander::army::{Orders, salvage};
    let mut rules = rules();
    rules.warhead_mut("AP").unwrap().cell_spread_f64 = 1.0;
    rules.mind_control.overload_count = vec![1, 2];
    rules.mind_control.overload_damage = vec![0, 5];
    let mut a = arena(&rules, AiProfile::Adaptive);
    let mut manager = CaptureManagerState::constructed(1, true);
    for victim in a.tanks {
        manager.enlist(ControlNode::new(
            victim,
            a.sim.interner().get("Americans").unwrap(),
            Default::default(),
        ));
    }
    a.sim
        .entities_mut_for_test()
        .get_mut(a.infantry)
        .unwrap()
        .install_capture_manager(Box::new(manager));
    let profiles = Profiles::new(a.sim.interner(), &rules);
    let mut state = Default::default();
    for (limit, shield, blocked, refund, shots) in [
        (2, false, false, false, 0),
        (1, false, false, false, 2),
        (2, true, false, false, 0),
        (2, false, true, false, 0),
        (2, false, false, false, 2),
        (2, false, false, true, 0),
    ] {
        rules.mind_control.overload_count[0] = limit;
        let mut v = View::read(&a.sim, &rules, &profiles, a.owner, false, false).unwrap();
        for u in &mut v.own {
            if !refund && u.id == a.grinder { u.mission = Some(MissionType::Selling); }
            if a.tanks.contains(&u.id) {
                u.invulnerable = shield;
            } else if blocked && u.id == a.grinder {
                u.cell = (10, 25);
            } else if blocked && u.id == a.reactor {
                u.cell = (14, 25);
            }
        }
        let mut orders = Orders::new(a.owner, 0, 0);
        salvage::plan(&a.sim, &rules, &mut v, &profiles, &mut state, &mut orders);
        assert_eq!(
            orders
                .into_groups()
                .into_iter()
                .flatten()
                .filter(|cmd| matches!(cmd.payload, Command::ForceAttackCell { .. }))
                .count(),
            shots
        );
    }
}

#[test]
fn infestation_preempts_routine_orders_even_above_half_health() {
    for (service, expected) in [
        ("Grinding=yes", MissionType::Eaten),
        ("UnitRepair=yes", MissionType::Enter),
    ] {
        let rules = disposal_rules(service);
        let mut a = arena(&rules, AiProfile::Adaptive);
        a.sim
            .houses_mut_for_test()
            .get_mut(&a.owner)
            .unwrap()
            .economy_mut_for_test()
            .set_credits_for_test(1000);
        let host = a.tanks[0];
        let eater = a
            .sim
            .spawn_object("Biter", "Americans", 32, 32, 0, &rules)
            .unwrap();
        a.sim
            .entities_mut_for_test()
            .health_mut(host)
            .unwrap()
            .set_for_test(350);
        a.sim
            .entities_mut_for_test()
            .parasite_mut(host)
            .unwrap()
            .set_eater_for_test(Some(eater));
        let cmds = think_once(
            &a.sim,
            &rules,
            a.owner,
            AiProfile::Adaptive,
            &mut Default::default(),
        );
        assert!(cmds.iter().any(|c|matches!(c,Command::MegaMission{entity_id,mission,..} if *entity_id==host && *mission==expected)), "{expected:?} {cmds:?}");
        assert_eq!(ordered(&cmds).iter().filter(|&&id| id == host).count(), 1);

        if expected == MissionType::Enter {
            a.sim
                .houses_mut_for_test()
                .get_mut(&a.owner)
                .unwrap()
                .economy_mut_for_test()
                .set_credits_for_test(0);
            let broke = think_once(
                &a.sim,
                &rules,
                a.owner,
                AiProfile::Adaptive,
                &mut Default::default(),
            );
            assert!(!broke.iter().any(|c|matches!(c,Command::MegaMission{entity_id,mission:MissionType::Enter,..} if *entity_id==host)), "{broke:?}");
        }
        let helper = a
            .sim
            .spawn_object("Mechanic", "Russians", 11, 26, 0, &rules)
            .unwrap();
        let cmds = think_once(
            &a.sim,
            &rules,
            a.owner,
            AiProfile::Adaptive,
            &mut Default::default(),
        );
        assert!(cmds.iter().any(|c|matches!(c,Command::Attack{attacker_id,target_id} if *attacker_id==helper && *target_id==host)), "{cmds:?}");
        assert!(!cmds.iter().any(|c|matches!(c,Command::MegaMission{entity_id,mission:MissionType::Eaten|MissionType::Enter,..} if *entity_id==host)));
    }
}

#[test]
fn dying_infested_vehicle_gets_a_suppressing_shot_when_it_cannot_reach_the_enemy() {
    let rules = rules();
    let mut a = arena(&rules, AiProfile::Adaptive);
    let host = a.tanks[0];
    let eater = a
        .sim
        .spawn_object("Biter", "Americans", 32, 32, 0, &rules)
        .unwrap();
    a.sim
        .spawn_object("YTNK", "Americans", 10, 30, 0, &rules)
        .unwrap();
    a.sim
        .entities_mut_for_test()
        .health_mut(host)
        .unwrap()
        .set_for_test(5);
    a.sim
        .entities_mut_for_test()
        .parasite_mut(host)
        .unwrap()
        .set_eater_for_test(Some(eater));
    let cmds = think_once(
        &a.sim,
        &rules,
        a.owner,
        AiProfile::Adaptive,
        &mut Default::default(),
    );
    assert!(cmds.iter().any(|c|matches!(c,Command::ForceAttackCell{attacker_id,target_rx:10,target_ry:26} if *attacker_id==a.tanks[1])), "{cmds:?}");
    assert!(!cmds.iter().any(|c|matches!(c,Command::MegaMission{entity_id,mission:MissionType::Eaten|MissionType::Enter,..} if *entity_id==host)));
    // More time to reach the enemy, still too little to reach the Grinder.
    a.sim
        .entities_mut_for_test()
        .health_mut(host)
        .unwrap()
        .set_for_test(45);
    let cmds = think_once(
        &a.sim,
        &rules,
        a.owner,
        AiProfile::Adaptive,
        &mut Default::default(),
    );
    assert!(cmds.iter().any(|c|matches!(c,Command::Move{entity_id,target_ry,..} if *entity_id==host && *target_ry>26)), "{cmds:?}");
    assert!(
        !cmds
            .iter()
            .any(|c| matches!(c, Command::ForceAttackCell { .. }))
    );
}

#[test]
fn retail_friendly_fire_kills_the_attached_drone_with_its_host() {
    drone_scenario("MTNK");
}

#[test]
fn retail_chrono_miner_returns_and_friends_target_the_ejected_drone() {
    drone_scenario("CMIN");
}

#[test]
fn retail_war_miner_requests_a_depot_while_it_can_survive_construction() {
    drone_scenario("HARV");
}

#[test]
fn a_repair_gunner_switches_to_a_spare_carrier_to_remove_a_drone() {
    drone_scenario("FV");
}

fn drone_scenario(unit: &str) {
    use crate::sim::command::CommandEnvelope;
    let Some(data) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("amazon.mmx")
    else {
        return;
    };
    let rules = &data.rules;
    let mut sim = rival_arena_with_size(rules, 42, 48);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    sim.set_input_delay_ticks(0);
    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .short_game = false;
    let owner = sim.interner().get("Russians").unwrap();
    let opponent = sim.interner().get("Americans").unwrap();
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(opponent));
    for (house, x) in [("Americans", 4), ("Russians", 38)] {
        sim.spawn_object("NAPOWR", house, x, x, 0, rules).unwrap();
    }
    let drone = sim
        .spawn_object("DRON", "Americans", 24, 24, 0, rules)
        .unwrap();
    let host = sim
        .spawn_object(unit, "Russians", 25, 24, 0, rules)
        .unwrap();
    let crew = if unit == "FV" {
        let crew = sim
            .spawn_object("ENGINEER", "Russians", 25, 25, 0, rules)
            .unwrap();
        assert!(crate::sim::passenger::board_passenger(
            &mut sim,
            rules,
            crew,
            host,
            crate::sim::passenger::BoardingArm::InfantryTransport,
            None,
            &mut Default::default()
        ));
        Some(crew)
    } else {
        None
    };
    let cmd = CommandEnvelope::new(
        opponent,
        1,
        Command::Attack {
            attacker_id: drone,
            target_id: host,
        },
    );
    sim.advance_tick(&[cmd], Some(rules), None, None, 33);
    for _ in 0..150 {
        if sim.entities().parasite(host).eater() == Some(drone)
            && sim.entities().health(host).unwrap().current() < rules.object(unit).unwrap().strength
        {
            break;
        }
        sim.advance_tick(&[], Some(rules), None, None, 33);
    }
    assert_eq!(
        sim.entities().parasite(host).eater(),
        Some(drone)
    );
    if unit == "CMIN" {
        sim.spawn_object("GAREFN", "Russians", 14, 14, 0, rules)
            .unwrap();
    } else if unit == "HARV" {
        for (b, x, y) in [
            ("NACNST", 10, 12),
            ("NAWEAP", 12, 18),
            ("NAHAND", 17, 18),
            ("NAREFN", 18, 12),
        ] {
            sim.spawn_object(b, "Russians", x, y, 0, rules).unwrap();
        }
    } else if unit != "FV" {
        sim.entities_mut_for_test()
            .health_mut(host)
            .unwrap()
            .set_for_test(10);
    }
    let spare = crew.map(|_| {
        sim.spawn_object("FV", "Russians", 26, 25, 0, rules)
            .unwrap()
    });
    let shooter = sim
        .spawn_object("MTNK", "Russians", 28, 24, 0, rules)
        .unwrap();
    let h = sim.houses_mut_for_test().get_mut(&owner).unwrap();
    h.set_country_for_test(Some(owner));
    h.economy_mut_for_test().set_credits_for_test(20000);
    h.set_difficulty_for_test(HouseDifficulty::Hard);
    h.play_ai_profile(AiProfile::Adaptive, rules, 0, 0);
    crate::sim::commander_bridge::fixtures::set_base_center(h, (26, 24));
    let mut state = Default::default();
    let cmds = think_once(&sim, rules, owner, AiProfile::Adaptive, &mut state);
    if let (Some(crew), Some(spare)) = (crew, spare) {
        assert!(
            cmds.iter().any(
                |c| matches!(c,Command::UnloadPassengers{transport_id} if *transport_id==host)
            ),
            "{cmds:?}"
        );
        attach(&mut sim);
        for _ in 0..250 {
            sim.advance_tick(&[], Some(rules), None, None, 33);
            if !sim.entities().is_alive(host)
                || !sim.entities().parasite(host).is_infested()
            {
                break;
            }
        }
        let car = sim.entities().get(spare).unwrap();
        assert!(
            car.passenger_role()
                .cargo()
                .unwrap()
                .passengers()
                .contains(&crew),
            "host alive={} aboard={:?} crew={:?} spare={:?}",
            sim.entities().is_alive(host),
            sim.entities()
                .get(host)
                .map(|h| h.passenger_role().passenger_count()),
            mission(&sim, crew),
            mission(&sim, spare)
        );
        assert!(sim.entities().is_alive(host));
        assert!(!sim.entities().parasite(host).is_infested());
        return;
    }
    if unit == "HARV" {
        let index = state.wanted_building.expect("request a repair bay");
        sim.entities_mut_for_test()
            .health_mut(host)
            .unwrap()
            .set_for_test(rules.object(unit).unwrap().strength);
        let mut early = Default::default();
        think_once(&sim, rules, owner, AiProfile::Adaptive, &mut early);
        assert_eq!(early.wanted_building, Some(index));
        assert!(
            rules.building_type_at(index).is_some_and(|t| t.unit_repair),
            "{index} {cmds:?} {:?}",
            crate::sim::commander_bridge::bite_budget(&sim, rules, host, 950, 4)
        );
        assert!(
            !cmds
                .iter()
                .any(|c| matches!(c, Command::ForceAttackCell { .. }))
        );
        return;
    }
    if unit == "CMIN" {
        let enter = cmds.iter()
            .find(|c| matches!(c, Command::MegaMission {entity_id, mission: MissionType::Enter,..} if *entity_id==host))
            .unwrap_or_else(|| panic!("{cmds:?}")).clone();
        attach(&mut sim);
        let cmd = CommandEnvelope::new(owner, sim.session().tick() + 1, enter);
        sim.advance_tick(&[cmd], Some(rules), None, None, 33);
        for _ in 0..160 {
            if !sim.entities().parasite(host).is_infested() {
                break;
            }
            sim.advance_tick(&[], Some(rules), None, None, 33);
        }
        assert!(!sim.entities().parasite(host).is_infested());
        let pos = &sim.entities().get(host).unwrap().position;
        assert!(pos.rx() < 20 && pos.ry() < 20, "{} {}", pos.rx(), pos.ry());
        let pos = &sim.entities().get(drone).unwrap().position;
        assert!(pos.rx() > 20 && pos.ry() > 20);
        let help = think_once(&sim, rules, owner, AiProfile::Adaptive, &mut state);
        assert!(help.iter().any(|c|matches!(c,Command::Attack{attacker_id,target_id} if *attacker_id==shooter && *target_id==drone)), "{help:?}");
        return;
    }
    let shot = cmds
        .iter()
        .find(|c| matches!(c,Command::ForceAttackCell{attacker_id,..} if *attacker_id==shooter))
        .unwrap_or_else(|| panic!("{cmds:?}"))
        .clone();
    attach(&mut sim);
    let cmd = CommandEnvelope::new(owner, sim.session().tick() + 1, shot);
    sim.advance_tick(&[cmd], Some(rules), None, None, 33);
    for _ in 0..90 {
        sim.advance_tick(&[], Some(rules), None, None, 33);
    }
    assert!(!sim.entities().is_alive(host));
    assert!(!sim.entities().is_alive(drone));
    assert!(sim.entities().is_alive(shooter));
}

#[test]
fn unload_before_firing_on_an_infested_transport() {
    let rules = rules();
    let mut a = arena(&rules, AiProfile::Adaptive);
    let host = a
        .sim
        .spawn_object("Carrier", "Russians", 11, 26, 0, &rules)
        .unwrap();
    let eater = a
        .sim
        .spawn_object("Biter", "Americans", 32, 32, 0, &rules)
        .unwrap();
    a.sim
        .entities_mut_for_test()
        .health_mut(host)
        .unwrap()
        .set_for_test(5);
    a.sim
        .entities_mut_for_test()
        .parasite_mut(host)
        .unwrap()
        .set_eater_for_test(Some(eater));
    let mut state = Default::default();
    for loaded in [true, true, false] {
        a.sim
            .entities_mut_for_test()
            .get_mut(host)
            .unwrap()
            .passenger_role_mut_for_test()
            .cargo_mut()
            .unwrap()
            .set_passengers_for_test(if loaded { vec![a.infantry] } else { vec![] });
        let cmds = think_once(&a.sim, &rules, a.owner, AiProfile::Adaptive, &mut state);
        assert_eq!(
            cmds.iter().any(
                |c| matches!(c,Command::UnloadPassengers{transport_id} if *transport_id==host)
            ),
            loaded,
            "{cmds:?}"
        );
        assert_eq!(
            cmds.iter().any(|c| matches!(
                c,
                Command::ForceAttackCell {
                    target_rx: 11,
                    target_ry: 26,
                    ..
                }
            )),
            !loaded,
            "{cmds:?}"
        );
    }
}


#[test]
fn healthy_controlled_carriers_and_line_infantry_free_their_slots() {
    for infested in [false,true] {
    use crate::sim::capture_manager::{CaptureManagerState, ControlNode};
    let rules = rules();
    let mut a = arena(&rules, AiProfile::Adaptive);
    let mut manager = CaptureManagerState::constructed(4, false);
    let mut victims = Vec::new();
    for (x, name) in [(15, "MobileFort"), (16, "Shuttle"), (17, "Guard")] {
        let id = a.sim.spawn_object(name, "Russians", x, 26, 0, &rules).unwrap();
        manager.enlist(ControlNode::new(
            id, a.sim.interner().get("Americans").unwrap(), Default::default(),
        ));
        victims.push(id);
    }
    a.sim.entities_mut_for_test().get_mut(victims[0]).unwrap()
        .passenger_role_mut_for_test().cargo_mut().unwrap()
        .set_passengers_for_test(vec![a.infantry]);
    if infested {
    let drone = a.sim.spawn_object("Biter", "Americans", 32, 32, 0, &rules).unwrap();
    a.sim.entities_mut_for_test().parasite_mut(a.tanks[0]).unwrap()
        .set_eater_for_test(Some(drone));
    }
    manager.enlist(ControlNode::new(
        a.tanks[0], a.sim.interner().get("Americans").unwrap(), Default::default(),
    ));
    a.sim.entities_mut_for_test().get_mut(a.tanks[1]).unwrap()
        .install_capture_manager(Box::new(manager));
    let commands = think_once(&a.sim, &rules, a.owner, AiProfile::Adaptive, &mut Default::default());
    let sold = |id| commands.iter().any(|c| matches!(c,
        Command::MegaMission { entity_id, mission: MissionType::Eaten, .. } if *entity_id == id));
    for id in victims {
        assert!(sold(id), "{id}: {commands:?}");
    }
    assert!(sold(a.tanks[0]), "{commands:?}");
}
}

#[test]
fn self_healing_rescinds_only_damage_based_disposal() {
    use crate::sim::commander_state::{ArmyState, LastOrder};
    use crate::sim::vera_commander::army::{Orders, salvage};
    let mut rules = rules();
    let mut a = arena(&rules, AiProfile::Adaptive);
    let tank = a.tanks[0];
    a.sim.entities_mut_for_test().health_mut(tank).unwrap().set_for_test(80);
    let profiles = Profiles::new(a.sim.interner(), &rules);
    let mut v = View::read(&a.sim, &rules, &profiles, a.owner, false, false).unwrap();
    let mut state = ArmyState::default();
    let mut orders = Orders::new(a.owner, 0, 0);
    salvage::plan(&a.sim, &rules, &mut v, &profiles, &mut state, &mut orders);
    assert_eq!(state.orders[&tank].target, a.grinder);

    // A promotion changes the tank's prospects. The healthy infantryman
    // has always healed and is entering for income, not because of injury.
    rules.object_mut_for_test("YTNK").unwrap().self_healing = true;
    rules.object_mut_for_test("E1").unwrap().self_healing = true;
    let mut v = View::read(&a.sim, &rules, &profiles, a.owner, false, false).unwrap();
    for unit in &mut v.own {
        if [tank, a.infantry].contains(&unit.id) {
            unit.in_team = true;
            unit.mission = Some(MissionType::Eaten);
        }
    }
    state.orders.insert(a.infantry, LastOrder { kind: crate::sim::vera_commander::army::ENTER, target: a.grinder, frame: 0 });
    let mut orders = Orders::new(a.owner, 30, 30);
    salvage::plan(&a.sim, &rules, &mut v, &profiles, &mut state, &mut orders);
    let stopped: Vec<_> = orders.groups().iter().flatten().filter_map(|c| match c.payload {
        Command::Stop { entity_id } => Some(entity_id),
        _ => None,
    }).collect();
    assert_eq!(stopped, vec![tank]);
    assert_eq!(state.orders[&a.infantry].target, a.grinder);
}

#[test]
fn a_lift_beam_cannot_be_budgeted_as_friendly_fire() {
    let mut rules = rules();
    let a = arena(&rules, AiProfile::Adaptive);
    let [source, target] = a.tanks;
    let profiles = Profiles::new(a.sim.interner(), &rules);
    let v = View::read(&a.sim, &rules, &profiles, a.owner, false, false).unwrap();
    let victim = v.unit(target).unwrap();
    let armor = profiles.get(victim.type_id).unwrap().armor;
    for lift in [false, true, false] {
        rules.warhead_mut("AP").unwrap().is_locomotor = lift;
        let shot = crate::sim::commander_bridge::friendly_shot(
            &a.sim, &rules, source, victim.cell, armor,
        );
        assert_eq!(shot.is_some(), !lift);
    }
}
