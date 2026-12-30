//! The commander's watch against enemy spies (`SpyWatch=`).

use super::{Watch, cover_cells, drop_cells, enemy_fields_spies, mark, plan, reaches};
use crate::rules::ruleset::RuleSet;
use crate::rules::vera_ai::{AiProfile, BrainTuning};
use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
use crate::sim::command::Command;
use crate::sim::game_entity::GameEntityRuntime;
use crate::sim::house_state::HouseDifficulty;
use crate::sim::intern::InternedId;
use crate::sim::vera_commander::army::ArmyState;
use crate::sim::vera_commander::model::{Kind, Profiles};
use crate::sim::vera_commander::view::{Memory, Remembered, View};
use crate::sim::vera_commander::{CommanderState, Dice, think};
use crate::sim::world::Simulation;

/// A Soviet base the Americans' spy may enter: barracks, war factory and a
/// `Spyable=` 4x4 battle lab far from the barracks (a key building), and a
/// `Spyable=` power plant that is not key; attack dogs that see through
/// disguises; conscripts whose uniform the spy wears. `spy_owner` is the
/// spy's `Owner=`.
fn rules(spy_owner: &str) -> RuleSet {
    rules_with(spy_owner, 200)
}

/// The rules with the attack dog at `dog_cost`.
fn rules_with(spy_owner: &str, dog_cost: i32) -> RuleSet {
    rules_full(spy_owner, dog_cost, "")
}

/// The rules with the attack dog at `dog_cost` and `weap` added to the war
/// factory's section.
fn rules_full(spy_owner: &str, dog_cost: i32, weap: &str) -> RuleSet {
    RuleSet::from_ini_with_fixed_art_for_test(
        &clear_ground_ini(&format!(
            "[Countries]\n0=Americans\n1=Russians\n\
             [AI]\nBuildTech=NATECH\n\
             [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
             [General]\nAlliedDisguise=E2\nSovietDisguise=E2\n\
             [Warheads]\n0=AP\n1=Snap\n\
             [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [Snap]\nVerses=0%,0%,0%,0%,0%,0%,0%,0%,0%,0%,0%\nMakesDisguise=yes\n\
             [Teeth]\nDamage=100\nROF=20\nRange=1.5\nWarhead=AP\nProjectile=SHELL\n\
             [Scanner]\nDamage=1\nRange=5\nNeverUse=yes\nWarhead=AP\nProjectile=SHELL\n\
             [Gun]\nDamage=10\nROF=20\nRange=4\nWarhead=AP\nProjectile=SHELL\n\
             [MakeupKit]\nDamage=1\nROF=100\nRange=-2\nWarhead=Snap\nProjectile=SHELL\n\
             [SHELL]\nAG=yes\n\
             [InfantryTypes]\n0=E2\n1=DOG\n2=SPY\n\
             [E2]\nStrength=100\nCost=100\nSpeed=4\nSight=5\nOwner=Russians\nPrerequisite=NAHAND\nTechLevel=1\nPrimary=Gun\n\
             [DOG]\nStrength=100\nCost={dog_cost}\nSpeed=8\nSight=9\nOwner=Russians\nPrerequisite=NAHAND\nTechLevel=1\n\
             DetectDisguise=yes\nPrimary=Teeth\nSecondary=Scanner\nDefaultToGuardArea=yes\n\
             [SPY]\nStrength=100\nCost=1000\nSpeed=4\nSight=9\nOwner={spy_owner}\nTechLevel=1\nAgent=yes\n\
             Infiltrate=yes\nCanDisguise=yes\nPermaDisguise=yes\nPrimary=MakeupKit\n\
             [BuildingTypes]\n0=NAHAND\n1=NAWEAP\n2=NATECH\n3=NAPOWR\n\
             [NAHAND]\nStrength=500\nCost=500\nFactory=InfantryType\nOwner=Russians\nTechLevel=1\n\
             [NAWEAP]\nStrength=1000\nCost=2000\nFactory=UnitType\nOwner=Russians\nTechLevel=1\n{weap}\
             [NATECH]\nStrength=600\nCost=2000\nSpyable=yes\nOwner=Russians\nTechLevel=1\n\
             [NAPOWR]\nStrength=600\nCost=800\nPower=200\nSpyable=yes\nOwner=Russians\nTechLevel=1\n",
        )),
        &crate::rules::ini_parser::IniFile::from_str("[NATECH]\nFoundation=4x4\n"),
    )
    .unwrap()
}

fn arena(rules: &RuleSet) -> (Simulation, InternedId) {
    arena_with(rules, true)
}

fn arena_with(rules: &RuleSet, war_factory: bool) -> (Simulation, InternedId) {
    let mut sim = rival_arena_with_size(rules, 41, 48);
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
        house.play_ai_profile(AiProfile::Adaptive, rules, 0, 0);
        house.economy_mut().add_credits(5000);
    }
    sim.spawn_object("NAHAND", "Russians", 8, 8, 0, rules)
        .unwrap();
    if war_factory {
        sim.spawn_object("NAWEAP", "Russians", 12, 8, 0, rules)
            .unwrap();
    }
    sim.spawn_object("NATECH", "Russians", 26, 26, 0, rules)
        .unwrap();
    (sim, owner)
}

/// `SpyWatch=`, due from the first frame, no army share limit, and no
/// watch against dropped spies (`SpyWatchCredits=` above the arena's 5000
/// credits).
fn tuning(spy_watch: i32) -> BrainTuning {
    BrainTuning {
        spy_watch,
        spy_watch_frames: 0,
        spy_watch_percent: 100,
        spy_watch_credits: 6000,
        ..BrainTuning::default()
    }
}
fn watch(sim: &Simulation, rules: &RuleSet, owner: InternedId, spy_watch: i32) -> (Watch, View) {
    watch_with(sim, rules, owner, &tuning(spy_watch), &ArmyState::default())
}
fn watch_with(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    tuning: &BrainTuning,
    state: &ArmyState,
) -> (Watch, View) {
    watch_seen(sim, rules, owner, tuning, state, &Memory::default())
}

fn watch_seen(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    tuning: &BrainTuning,
    state: &ArmyState,
    memory: &Memory,
) -> (Watch, View) {
    let profiles = Profiles::new(sim.interner(), rules);
    let mut view = View::read(sim, rules, &profiles, owner, false, false).unwrap();
    let watch = plan(sim, rules, &view, memory, &profiles, tuning, state);
    mark(&mut view, &watch);
    (watch, view)
}
fn think_once(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    spy_watch: i32,
) -> (Vec<Command>, CommanderState) {
    think_with(sim, rules, owner, &tuning(spy_watch))
}

fn think_with(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    tuning: &BrainTuning,
) -> (Vec<Command>, CommanderState) {
    let mut state = CommanderState::default();
    let commands = think_into(sim, rules, owner, tuning, &mut state);
    (commands, state)
}

fn think_into(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    tuning: &BrainTuning,
    state: &mut CommanderState,
) -> Vec<Command> {
    let profiles = Profiles::new(sim.interner(), rules);
    let groups = think(
        sim,
        rules,
        &profiles,
        tuning,
        owner,
        state,
        Dice::new(1),
        true,
    );
    groups
        .into_iter()
        .flatten()
        .map(|envelope| envelope.payload)
        .collect()
}

fn guard_post(commands: &[Command], unit: u64) -> Option<(u16, u16)> {
    commands.iter().find_map(|command| match command {
        Command::Move {
            entity_id,
            target_rx,
            target_ry,
        } if *entity_id == unit => Some((*target_rx, *target_ry)),
        _ => None,
    })
}

/// The cells a spy enters the 4x4 battle lab at `(26, 26)` by: its
/// corners and the middle of each side, just outside the foundation.
fn lab_entries() -> Vec<(u16, u16)> {
    let mut cells = Vec::new();
    for x in [25, 28, 30] {
        for y in [25, 28, 30] {
            if (x, y) != (28, 28) {
                cells.push((x, y));
            }
        }
    }
    cells
}

/// How far a dog stands from a cell a spy enters by and still stops it.
fn dog_cover(rules: &RuleSet) -> i32 {
    let dog = rules.object("DOG").unwrap();
    let spy = rules.object("SPY").unwrap();
    cover_cells(rules, dog, 1, spy.speed)
}

/// Whether every one of `entries` is within the dog's cover of a post.
fn covered(rules: &RuleSet, posts: &[(u16, u16)], entries: &[(u16, u16)]) -> bool {
    let reach = dog_cover(rules);
    entries.iter().all(|&entry| {
        posts.iter().any(|&post| {
            crate::sim::vera_commander::model::distance_sq(post, entry) <= reach * reach
        })
    })
}
/// An enemy whose country may build a spy: the commander builds an attack
/// dog first, posts dogs by the battle lab a spy would enter, so close that
/// every cell a spy enters it by is within a dog's reach, and leaves them
/// out of its army; a dog more than the posts stays in the army.
#[test]
fn a_spy_threat_keeps_a_dog_by_the_buildings_a_spy_enters() {
    let rules = rules("Americans");
    let (mut sim, owner) = arena(&rules);
    assert_eq!(dog_cover(&rules), 6, "an attack dog against a spy: 6 cells");
    let dog_index = dog_index(&rules);

    let (_, state) = think_once(&sim, &rules, owner, 3);
    assert_eq!(
        state.plan().infantry.first(),
        Some(&dog_index),
        "a dog comes first while the watch is short"
    );

    let dogs: Vec<u64> = [(12, 14), (14, 14), (6, 14)]
        .into_iter()
        .map(|(x, y)| {
            sim.spawn_object("DOG", "Russians", x, y, 0, &rules)
                .unwrap()
        })
        .collect();
    let (watch, view) = watch(&sim, &rules, owner, 3);
    assert_eq!(
        watch.posts.len(),
        2,
        "two posts cover the lone 4x4 battle lab"
    );
    assert!(covered(&rules, &watch.posts, &lab_entries()));
    let mut watchers = watch.watchers.clone();
    watchers.sort_unstable();
    assert_eq!(watchers, vec![dogs[0], dogs[1]], "the nearest dogs");
    assert!(
        view.army().all(|unit| !watch.watchers.contains(&unit.id)),
        "the watchers left the army"
    );
    assert!(view.army().any(|unit| unit.id == dogs[2]));
    assert_eq!(
        view.own
            .iter()
            .find(|unit| unit.id == dogs[0])
            .unwrap()
            .kind,
        Kind::Other
    );

    let (commands, state) = think_once(&sim, &rules, owner, 3);
    for &dog in &watch.watchers {
        let post = guard_post(&commands, dog).expect("the watcher guards its post");
        assert!(
            crate::sim::vera_commander::model::distance_sq(post, (28, 28)) <= 6 * 6,
            "by the battle lab: {post:?}"
        );
    }
    assert_eq!(guard_post(&commands, dogs[2]), None);
    assert_ne!(
        state.plan().infantry.first(),
        Some(&dog_index),
        "a full watch builds no more dogs first"
    );
}
/// A dog the army already sent raiding, or keeps as a picket at another
/// entrance, is not taken for the watch (`SpyWatch=1`): the nearest free
/// one is.
#[test]
fn a_raider_or_picket_stays_on_its_duty() {
    let rules = rules("Americans");
    let (mut sim, owner) = arena(&rules);
    let raider = sim
        .spawn_object("DOG", "Russians", 24, 24, 0, &rules)
        .unwrap();
    let picket = sim
        .spawn_object("DOG", "Russians", 22, 22, 0, &rules)
        .unwrap();
    let free = sim
        .spawn_object("DOG", "Russians", 10, 14, 0, &rules)
        .unwrap();
    let mut state = ArmyState::default();
    assert_eq!(
        watch_with(&sim, &rules, owner, &tuning(1), &state)
            .0
            .watchers,
        vec![raider]
    );
    state.raiders.insert(raider, 0);
    state.pickets.push((picket, (22, 22)));
    assert_eq!(
        watch_with(&sim, &rules, owner, &tuning(1), &state)
            .0
            .watchers,
        vec![free]
    );
}

/// No enemy country may build a spy, or `SpyWatch=0`: no watch, the dogs
/// stay in the army and the factories build no dog for it.
#[test]
fn no_spy_threat_or_no_watch_keeps_dogs_in_the_army() {
    for (spy_owner, spy_watch) in [("Russians", 3), ("Americans", 0)] {
        let rules = rules(spy_owner);
        let (mut sim, owner) = arena(&rules);
        let dog = sim
            .spawn_object("DOG", "Russians", 10, 14, 0, &rules)
            .unwrap();
        let (watch, view) = watch(&sim, &rules, owner, spy_watch);
        assert_eq!(watch, Watch::default(), "{spy_owner} {spy_watch}");
        assert!(view.army().any(|unit| unit.id == dog));
        let (commands, state) = think_once(&sim, &rules, owner, spy_watch);
        assert_eq!(guard_post(&commands, dog), None);
        assert!(state.plan().infantry.is_empty() || state.plan().lead[2] == 0);
    }
    let rules = rules("Americans");
    let (sim, owner) = arena(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    let view = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    assert!(enemy_fields_spies(
        sim.interner(),
        sim.houses(),
        sim.type_tech_levels(),
        &rules,
        &view
    ));
}

/// An observer's House holds nothing: the defeat check takes it on the
/// first frame past zero, and the only enemy whose country builds spies
/// then fields none, with no read of the session's observer list.
#[test]
fn an_observer_fields_no_spies_once_the_defeat_check_takes_it() {
    let rules = rules("Americans");
    let (mut sim, owner) = arena(&rules);
    let observer = sim.interner().get("Americans").unwrap();
    sim.session_mut_for_test()
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    sim.session_mut_for_test()
        .install_multiplayer_house_identity(
            vera20k_map::skirmish_modes::MpModeClass::Battle,
            vec![observer],
        );
    attach(&mut sim);
    // The defeat gate also wants a binary frame past zero.
    sim.session_mut_for_test().set_binary_frame_for_test(100);
    // The first tick's House update skips the defeat check (tick zero), so
    // its think still counts the observer.
    sim.advance_tick(&[], Some(&rules), None, None, 33);
    assert!(!sim.houses()[&observer].is_defeated());
    {
        let profiles = Profiles::new(sim.interner(), &rules);
        let view = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
        assert!(enemy_fields_spies(
            sim.interner(),
            sim.houses(),
            sim.type_tech_levels(),
            &rules,
            &view
        ));
    }
    sim.advance_tick(&[], Some(&rules), None, None, 33);
    assert!(sim.houses()[&observer].is_defeated());
    assert!(!sim.houses()[&owner].is_defeated());
    let profiles = Profiles::new(sim.interner(), &rules);
    let view = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    assert!(!enemy_fields_spies(
        sim.interner(),
        sim.houses(),
        sim.type_tech_levels(),
        &rules,
        &view
    ));
    assert_eq!(watch(&sim, &rules, owner, 3).0, Watch::default());
}

/// A building of its own that sees through disguises (a Psychic Sensor's
/// `DetectDisguiseRange=`) covering the battle lab leaves nothing to post;
/// covering part of it, the posts cover the rest.
#[test]
fn a_detecting_building_covers_the_buildings_around_it() {
    let rules = rules("Americans");
    let (mut sim, owner) = arena(&rules);
    for x in [10, 12] {
        sim.spawn_object("DOG", "Russians", x, 14, 0, &rules)
            .unwrap();
    }
    assert_eq!(watch(&sim, &rules, owner, 3).0.posts.len(), 2);
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(48, 48);
    sim.fog_mut_for_test()
        .disguise_detect_add_at(owner, (26, 26), 6);
    assert_eq!(watch(&sim, &rules, owner, 3).0, Watch::default());
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(48, 48);
    sim.fog_mut_for_test()
        .disguise_detect_add_at(owner, (22, 28), 4);
    let (watch, _) = watch(&sim, &rules, owner, 3);
    // What the sensor leaves: the far side, and the middles of the sides
    // next to it a dropped spy enters by.
    assert_eq!(watch.posts.len(), 2, "{:?}", watch.posts);
    assert!(covered(
        &rules,
        &watch.posts,
        &[(30, 25), (30, 28), (30, 30)]
    ));
}
/// The watch waits until the enemy could have a spy (a spy needs a battle
/// lab): before `SpyWatchFrames=` it starts only once the house saw an
/// enemy battle lab or spy.
#[test]
fn the_watch_waits_until_the_enemy_could_have_a_spy() {
    let rules = rules("Americans");
    let (mut sim, owner) = arena(&rules);
    sim.spawn_object("DOG", "Russians", 10, 14, 0, &rules)
        .unwrap();
    let late = BrainTuning {
        spy_watch_frames: 8000,
        ..tuning(3)
    };
    let (watch, _) = watch_with(&sim, &rules, owner, &late, &ArmyState::default());
    assert_eq!(
        watch,
        Watch::default(),
        "no watch before the enemy has a lab"
    );
    let (_, state) = think_with(&sim, &rules, owner, &late);
    assert_ne!(state.plan().infantry.first(), Some(&dog_index(&rules)));
    let americans = sim.interner().get("Americans").unwrap();
    for seen in ["NATECH", "SPY"] {
        let mut memory = Memory::default();
        memory.objects.insert(
            7,
            Remembered {
                owner: americans,
                type_id: sim.interner().get(seen).unwrap(),
                cell: (40, 40),
                hp: 100,
                seen: 0,
                building: seen == "NATECH",
                lost: false,
                cargo: Vec::new(),
            },
        );
        let (watch, _) = watch_seen(&sim, &rules, owner, &late, &ArmyState::default(), &memory);
        assert!(!watch.posts.is_empty(), "an enemy {seen} seen");
    }
}
/// Two battle labs side by side share posts: fewer than twice one lab's.
/// The watch is a share of the army (`SpyWatchPercent=`), at least two
/// watchers, and at most `SpyWatch=`.
#[test]
fn neighbours_share_posts_and_the_watch_is_a_share_of_the_army() {
    let rules = rules("Americans");
    let (mut sim, owner) = arena(&rules);
    sim.spawn_object("NATECH", "Russians", 30, 26, 0, &rules)
        .unwrap();
    for x in 0..8 {
        sim.spawn_object("DOG", "Russians", 6 + 2 * x, 14, 0, &rules)
            .unwrap();
    }
    let (watch, _) = watch(&sim, &rules, owner, 8);
    let both: Vec<(u16, u16)> = lab_entries()
        .into_iter()
        .chain(lab_entries().into_iter().map(|(x, y)| (x + 4, y)))
        .collect();
    assert!(covered(&rules, &watch.posts, &both));
    assert!(
        watch.posts.len() >= 2 && watch.posts.len() < 4,
        "{:?}",
        watch.posts
    );
    let all = watch.posts.len();
    // A 10% share of eight dogs (1600) is one dog: two at least.
    let share = BrainTuning {
        spy_watch_percent: 10,
        ..tuning(8)
    };
    let (watch, _) = watch_with(&sim, &rules, owner, &share, &ArmyState::default());
    assert_eq!(watch.watchers.len(), 2.min(all));
    // A bigger army allows more.
    for x in 0..60 {
        sim.spawn_object("E2", "Russians", 4 + x % 10, 16 + x / 10, 0, &rules)
            .unwrap();
    }
    let (watch, _) = watch_with(&sim, &rules, owner, &share, &ArmyState::default());
    assert!(watch.watchers.len() > 2.min(all), "{:?}", watch.posts);
    let (watch, _) = watch_with(&sim, &rules, owner, &tuning(1), &ArmyState::default());
    assert_eq!(watch.watchers.len(), 1, "SpyWatch=1");
}
/// Attack dogs also watch a way into the base the enemy comes by that no
/// post sees; a picket there already watches it.
#[test]
fn a_way_in_no_post_sees_gets_a_dog() {
    let rules = rules("Americans");
    let (mut sim, owner) = arena(&rules);
    for x in 0..4 {
        sim.spawn_object("DOG", "Russians", 6 + 2 * x, 14, 0, &rules)
            .unwrap();
    }
    let mut state = ArmyState {
        gates: vec![(8, 30)],
        ..ArmyState::default()
    };
    let (watch, _) = watch_with(&sim, &rules, owner, &tuning(8), &state);
    assert_eq!(watch.posts.len(), 3);
    assert!(
        crate::sim::vera_commander::model::distance_sq(watch.posts[2], (8, 30)) <= 3 * 3,
        "{:?}",
        watch.posts
    );
    state.pickets.push((999, (8, 30)));
    let (watch, _) = watch_with(&sim, &rules, owner, &tuning(8), &state);
    assert_eq!(watch.posts.len(), 2);
}
/// The commander think, attached as `vera20k_core::sim_drivers()` would.
fn attach(sim: &mut Simulation) {
    sim.attach_drivers(crate::sim::drivers::SimDrivers {
        commander: Some(crate::sim::vera_commander::driver()),
        ext: None,
        teams: None,
    });
}

/// Runs `frames` frames, or until `done`.
fn run(sim: &mut Simulation, rules: &RuleSet, frames: u32, done: impl Fn(&Simulation) -> bool) {
    for _ in 0..frames {
        sim.advance_tick(&[], Some(rules), None, None, 33);
        if done(sim) {
            break;
        }
    }
}

/// `spy` wears the uniform of `model` (infantry of `owner`), as its
/// MakeupKit gives it.
fn disguise(sim: &mut Simulation, spy: u64, model: u64, owner: InternedId) {
    let uniform = sim.entities().get(model).unwrap().type_ref();
    sim.entity_mut_for_test(spy)
        .unwrap()
        .disguise_mut_for_test()
        .acquire(0, Some(uniform), Some(owner));
}

/// The whole chain in a match against the VERA AI seat: the commander
/// posts its dog by the battle lab; an American spy in a Soviet uniform,
/// which the commander does not see, comes near the lab; the dog's guard
/// scan sees through the disguise and the dog kills the spy. Where no enemy
/// may build a spy, or the house plays the earlier VERA commander (its
/// `vera_ai.ini` sets `SpyWatch=0`), the dog stays with the army, away
/// from the lab, and the spy lives.
#[test]
fn a_posted_dog_catches_the_disguised_spy() {
    for (spy_owner, profile, caught) in [
        ("Americans", AiProfile::Adaptive, true),
        ("Russians", AiProfile::Adaptive, false),
        ("Americans", AiProfile::Vera, false),
    ] {
        let rules = rules(spy_owner);
        let (mut sim, owner) = arena(&rules);
        sim.houses_mut_for_test()
            .get_mut(&owner)
            .unwrap()
            .play_ai_profile(profile, &rules, 0, 0);
        attach(&mut sim);
        // Past `SpyWatchFrames=`: the enemy could have a spy.
        sim.session_mut_for_test().set_tick_for_test(9000);
        let dog = sim
            .spawn_object("DOG", "Russians", 10, 14, 0, &rules)
            .unwrap();
        let model = sim
            .spawn_object("E2", "Russians", 6, 14, 0, &rules)
            .unwrap();
        // The Americans' base, which keeps them in the match.
        sim.spawn_object("NAHAND", "Americans", 40, 6, 0, &rules)
            .unwrap();
        // Time for the commander to post the dog.
        run(&mut sim, &rules, 300, |_| false);
        let at_post = |sim: &Simulation| {
            sim.entities().get(dog).is_some_and(|dog| {
                crate::sim::vera_commander::model::distance_sq(
                    (dog.position.rx(), dog.position.ry()),
                    (26, 26),
                ) <= 6 * 6
            })
        };
        assert_eq!(at_post(&sim), caught, "spy owner {spy_owner}, {profile:?}");
        // Past the dog's bite (`Range=1.5`), inside its Area Guard scan
        // (`Threat_Range` mode 1: twice the scanner's `Range=5`).
        let spy = sim
            .spawn_object("SPY", "Americans", 31, 24, 0, &rules)
            .unwrap();
        disguise(&mut sim, spy, model, owner);
        let commander_sees = |sim: &Simulation| {
            let profiles = Profiles::new(sim.interner(), &rules);
            View::read(sim, &rules, &profiles, owner, false, false)
                .unwrap()
                .seen
                .iter()
                .any(|enemy| enemy.id == spy)
        };
        assert!(sim.entities().get(spy).unwrap().is_disguised_to(
            owner,
            Some(sim.fog()),
            Some(sim.house_alliances()),
            sim.interner(),
        ));
        assert!(!commander_sees(&sim), "the commander does not see the spy");
        if caught {
            let dog = sim.entities().get(dog).unwrap();
            assert!(
                crate::sim::vera_commander::model::distance_sq(
                    (dog.position.rx(), dog.position.ry()),
                    (31, 24),
                ) > 3 * 3,
                "the spy stands beyond the dog's bite"
            );
        }
        run(&mut sim, &rules, 300, |sim| {
            !sim.entities().is_object_alive(spy)
        });
        let bitten = !sim.entities().is_object_alive(spy);
        assert_eq!(bitten, caught, "spy owner {spy_owner}, {profile:?}");
    }
}

/// The type array index of `DOG`.
fn dog_index(rules: &RuleSet) -> i32 {
    rules
        .type_array_ids(crate::rules::object_type::ObjectCategory::Infantry)
        .iter()
        .position(|id| id == "DOG")
        .unwrap() as i32
}

/// The watch does not wait for the war factory: a base with barracks and
/// battle lab but no war factory already posts its dog by the lab and
/// builds one first while it has none.
#[test]
fn the_watch_starts_before_the_war_factory() {
    let rules = rules("Americans");
    let (mut sim, owner) = arena_with(&rules, false);
    let (_, state) = think_once(&sim, &rules, owner, 3);
    assert_eq!(
        state.plan().infantry.first(),
        Some(&dog_index(&rules)),
        "a dog comes first"
    );
    let dog = sim
        .spawn_object("DOG", "Russians", 12, 14, 0, &rules)
        .unwrap();
    let (watch, _) = watch(&sim, &rules, owner, 3);
    assert_eq!(watch.watchers, vec![dog]);
    assert!(crate::sim::vera_commander::model::distance_sq(watch.posts[0], (28, 28)) <= 6 * 6);
}
/// A detector that controls all the units it may (a Yuri Clone that took a
/// spy over: `0x007091D6`'s capture gate) looks for no target, so it is no
/// watcher: the other one is taken, though farther from the post.
#[test]
fn a_mind_controller_holding_all_it_may_is_no_watcher() {
    let rules = rules("Americans");
    let (mut sim, owner) = arena(&rules);
    let full = sim
        .spawn_object("DOG", "Russians", 24, 22, 0, &rules)
        .unwrap();
    let other = sim
        .spawn_object("DOG", "Russians", 10, 14, 0, &rules)
        .unwrap();
    assert_eq!(watch(&sim, &rules, owner, 1).0.watchers, vec![full]);
    let victim = sim
        .spawn_object("E2", "Americans", 40, 40, 0, &rules)
        .unwrap();
    sim.entity_mut_for_test(full)
        .unwrap()
        .set_capture_manager_for_test(Box::new(
            crate::sim::capture_manager::CaptureManagerState::with_victims_for_test(
                1,
                false,
                &[victim],
            ),
        ));
    let (watch, view) = watch(&sim, &rules, owner, 1);
    assert_eq!(watch.watchers, vec![other]);
    assert!(view.army().any(|unit| unit.id == full));
}

#[test]
fn an_emerging_detector_covers_one_vacancy_without_receiving_orders() {
    let rules = rules("Americans");
    let (mut sim, owner) = arena(&rules);
    let (_, before) = watch(&sim, &rules, owner, 1);
    let barracks = before
        .own
        .iter()
        .find(|u| sim.interner().resolve(u.type_id) == "NAHAND")
        .unwrap()
        .id;
    let dog = sim
        .spawn_object("DOG", "Russians", 10, 11, 0, &rules)
        .unwrap();
    sim.entity_mut_for_test(dog)
        .unwrap()
        .set_tether_for_test(Some(barracks));
    let (one, _) = watch(&sim, &rules, owner, 1);
    assert!(one.watchers.is_empty());
    assert!(!one.short());
    // Extra entrances are only staffed above SpyWatchCredits.
    sim.houses_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .economy_mut()
        .add_credits(2000);
    assert!(watch(&sim, &rules, owner, 2).0.short());
    sim.entity_mut_for_test(dog)
        .unwrap()
        .set_tether_for_test(None);
    assert_eq!(watch(&sim, &rules, owner, 1).0.watchers, vec![dog]);
}

/// While the watch is short of watchers the barracks' plan puts the
/// cheapest detector first, among the choices the house needs; once the
/// watch is full it does not.
#[test]
fn a_short_watch_puts_its_detector_first() {
    let rules = rules("Americans");
    let (mut sim, owner) = arena(&rules);
    let (_, state) = think_once(&sim, &rules, owner, 1);
    assert_eq!(state.plan().infantry.first(), Some(&dog_index(&rules)));
    assert_eq!(state.plan().lead[2], 1, "the dog leads the barracks' plan");
    sim.spawn_object("DOG", "Russians", 12, 14, 0, &rules)
        .unwrap();
    let (_, state) = think_once(&sim, &rules, owner, 1);
    assert_eq!(state.plan().lead[2], 0, "a full watch wants no dog first");
}

/// A barracks that waits for credits while the war factory builds still
/// builds the dog a short watch wants.
#[test]
fn a_waiting_barracks_still_builds_the_detector() {
    let rules = rules("Americans");
    let (sim, owner) = arena(&rules);
    let waits = BrainTuning {
        infantry_credits: 1_000_000,
        ..tuning(1)
    };
    let (_, state) = think_with(&sim, &rules, owner, &waits);
    assert_eq!(state.plan().infantry.first(), Some(&dog_index(&rules)));
}

/// A watcher back in plain Guard at its post (a Yuri Clone after its mind
/// control) gets Area Guard again once its last one is 150 frames old, not
/// sooner.
#[test]
fn a_watcher_that_stopped_guarding_its_post_guards_it_again() {
    let rules = rules("Americans");
    let (mut sim, owner) = arena(&rules);
    let dog = sim
        .spawn_object("DOG", "Russians", 10, 14, 0, &rules)
        .unwrap();
    let profiles = Profiles::new(sim.interner(), &rules);
    let guards = |frame: u32| {
        let mut view = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
        let watch = plan(
            &sim,
            &rules,
            &view,
            &Memory::default(),
            &profiles,
            &tuning(3),
            &ArmyState::default(),
        );
        assert_eq!(watch.watchers, vec![dog]);
        let post = watch.posts[0];
        mark(&mut view, &watch);
        let unit = view.own.iter_mut().find(|unit| unit.id == dog).unwrap();
        unit.cell = post;
        unit.mission = Some(crate::rules::mission_data::MissionType::Guard);
        let mut state = ArmyState::default();
        state.orders.insert(
            dog,
            crate::sim::vera_commander::army::LastOrder {
                kind: super::GUARD_AREA,
                target: crate::sim::vera_commander::army::cell_key(post),
                frame: 0,
            },
        );
        let mut orders = crate::sim::vera_commander::army::Orders::new(owner, 0, frame);
        super::post(
            &sim,
            &view,
            &profiles,
            &mut state,
            &mut orders,
            &watch,
            &mut Vec::new(),
        );
        orders.into_groups().into_iter().flatten().any(|envelope| {
            matches!(
                envelope.payload,
                Command::Guard { entity_id, .. } if entity_id == dog
            )
        })
    };
    assert!(!guards(100), "its Area Guard is fresh");
    assert!(guards(200), "its Area Guard is stale");
}

/// A watcher out after a spy (Area Guard with the spy its target) is left
/// to its chase within 18 cells of its post, whether it held the post or
/// was on its way; one that stands off its post with no target (a chase
/// that ended), and one past 18 cells, is sent back.
#[test]
fn a_watcher_chasing_a_spy_is_not_called_back() {
    let rules = rules("Americans");
    let (mut sim, owner) = arena(&rules);
    let dog = sim
        .spawn_object("DOG", "Russians", 10, 14, 0, &rules)
        .unwrap();
    let spy = sim
        .spawn_object("SPY", "Americans", 40, 6, 0, &rules)
        .unwrap();
    let profiles = Profiles::new(sim.interner(), &rules);
    let commands = |sim: &Simulation, held: bool, cell: (u16, u16)| {
        let mut view = View::read(sim, &rules, &profiles, owner, false, false).unwrap();
        let watch = plan(
            sim,
            &rules,
            &view,
            &Memory::default(),
            &profiles,
            &tuning(3),
            &ArmyState::default(),
        );
        assert_eq!(watch.watchers, vec![dog]);
        let post = watch.posts[0];
        mark(&mut view, &watch);
        let unit = view.own.iter_mut().find(|unit| unit.id == dog).unwrap();
        unit.cell = cell;
        unit.mission = Some(crate::rules::mission_data::MissionType::AreaGuard);
        let mut state = ArmyState::default();
        if held {
            state.orders.insert(
                dog,
                crate::sim::vera_commander::army::LastOrder {
                    kind: super::GUARD_AREA,
                    target: crate::sim::vera_commander::army::cell_key(post),
                    frame: 0,
                },
            );
        }
        let mut orders = crate::sim::vera_commander::army::Orders::new(owner, 0, 0);
        super::post(
            sim,
            &view,
            &profiles,
            &mut state,
            &mut orders,
            &watch,
            &mut Vec::new(),
        );
        let sent: Vec<Command> = orders
            .into_groups()
            .into_iter()
            .flatten()
            .map(|envelope| envelope.payload)
            .collect();
        (post, guard_post(&sent, dog))
    };
    let post = commands(&sim, true, (10, 14)).0;
    // 8 and 14 cells out from its post, guarding it, no target: sent back.
    let near = (post.0, post.1.saturating_sub(8));
    let out = (post.0, post.1.saturating_sub(14));
    assert!(commands(&sim, true, near).1.is_some(), "a chase that ended");
    assert!(commands(&sim, true, out).1.is_some());
    // With the spy its target: left to the chase, held post or not.
    sim.entities_mut_for_test()
        .attack_target_mut_for_test(dog)
        .unwrap()
        .set_for_test(Some(crate::sim::combat::TargetKind::Entity(spy)));
    assert_eq!(commands(&sim, true, out).1, None, "a chase within 18 cells");
    assert_eq!(commands(&sim, false, out).1, None, "a dog with a target");
    // Past 18 cells it comes back.
    let gone = (post.0, post.1.saturating_sub(20));
    assert!(commands(&sim, true, gone).1.is_some());
}

/// A spy dropped from the air 3 cells off the battle lab's side towards
/// the base's middle (the side a dog stands farthest from): the dog
/// covering that side kills it before it gets in.
#[test]
fn a_spy_dropped_beside_a_key_building_is_caught() {
    let rules = rules("Americans");
    let (mut sim, owner) = arena(&rules);
    attach(&mut sim);
    // Past `SpyWatchFrames=`: the enemy could have a spy.
    sim.session_mut_for_test().set_tick_for_test(9000);
    for (x, y) in [(10, 14), (12, 14), (14, 14)] {
        sim.spawn_object("DOG", "Russians", x, y, 0, &rules)
            .unwrap();
    }
    let model = sim
        .spawn_object("E2", "Russians", 6, 14, 0, &rules)
        .unwrap();
    sim.spawn_object("NAHAND", "Americans", 40, 6, 0, &rules)
        .unwrap();
    run(&mut sim, &rules, 450, |_| false);
    let (watch, _) = watch(&sim, &rules, owner, 3);
    let center = View::read(
        &sim,
        &rules,
        &Profiles::new(sim.interner(), &rules),
        owner,
        false,
        false,
    )
    .unwrap()
    .base_center;
    // The lab's side nearest the base's middle, and 3 cells past it.
    let sides = [(25, 28), (30, 28), (28, 25), (28, 30)];
    let inner = *sides
        .iter()
        .min_by_key(|&&side| crate::sim::vera_commander::model::distance_sq(side, center))
        .unwrap();
    let step = |from: u16, middle: u16| match from.cmp(&middle) {
        std::cmp::Ordering::Less => from - 3,
        std::cmp::Ordering::Greater => from + 3,
        std::cmp::Ordering::Equal => from,
    };
    let drop = (step(inner.0, 28), step(inner.1, 28));
    assert!(covered(&rules, &watch.posts, &[inner]));
    let spy = sim
        .spawn_object("SPY", "Americans", drop.0, drop.1, 0, &rules)
        .unwrap();
    disguise(&mut sim, spy, model, owner);
    let gone = |sim: &Simulation| !sim.entities().is_object_alive(spy);
    run(&mut sim, &rules, 300, gone);
    assert!(gone(&sim), "a dog by the lab kills the dropped spy");
}
/// A watcher that costs more than an attack dog (a Yuri Clone at 800)
/// watches only the refineries and war factories, at most two posts a
/// base, and no way in: the battle lab and the gate want none.
#[test]
fn a_dear_detector_keeps_to_refineries_and_war_factories() {
    let rules = rules_spyable_factory(800);
    let (mut sim, owner) = arena(&rules);
    for x in 0..6 {
        sim.spawn_object("DOG", "Russians", 6 + 2 * x, 14, 0, &rules)
            .unwrap();
    }
    let state = ArmyState {
        gates: vec![(8, 30)],
        ..ArmyState::default()
    };
    let (watch, _) = watch_with(&sim, &rules, owner, &tuning(8), &state);
    assert!(
        !watch.posts.is_empty() && watch.posts.len() <= 2,
        "{:?}",
        watch.posts
    );
    assert!(
        watch
            .posts
            .iter()
            .all(|&post| crate::sim::vera_commander::model::distance_sq(post, (14, 9)) <= 12 * 12),
        "by the war factory, not the lab or the gate: {:?}",
        watch.posts
    );
    // A dog at 200 watches the lab and the gate too.
    let rules = rules_spyable_factory(200);
    let (mut sim, owner) = arena(&rules);
    for x in 0..6 {
        sim.spawn_object("DOG", "Russians", 6 + 2 * x, 14, 0, &rules)
            .unwrap();
    }
    let (watch, _) = watch_with(&sim, &rules, owner, &tuning(8), &state);
    assert!(
        watch
            .posts
            .iter()
            .any(|&post| crate::sim::vera_commander::model::distance_sq(post, (28, 28)) <= 6 * 6)
    );
    assert!(
        watch
            .posts
            .iter()
            .any(|&post| crate::sim::vera_commander::model::distance_sq(post, (8, 30)) <= 3 * 3)
    );
}

/// The rules with a war factory a spy enters, and the dog at `dog_cost`.
fn rules_spyable_factory(dog_cost: i32) -> RuleSet {
    rules_full("Americans", dog_cost, "Spyable=yes\n")
}

/// A watcher on one side of a 4x4 battle lab does not reach a spy at the
/// far corner across it in a straight line: it runs round the lab.
#[test]
fn a_watcher_runs_round_a_building_to_a_spy() {
    let lab = [((26, 26), (4, 4))];
    assert!(reaches((30, 27), (25, 25), 6, &[]));
    assert!(
        !reaches((30, 27), (25, 25), 6, &lab),
        "round the lab: 7 cells"
    );
    assert!(reaches((30, 27), (30, 30), 6, &lab), "along its side");
    assert!(reaches((30, 27), (28, 25), 6, &lab), "round one corner");
}

/// Dogs also stand close enough to every cell a spy enters the lab by to
/// stop one a transport drops 3 cells out, whatever the money: the posts do
/// not move as the money crosses `SpyWatchCredits=`.
#[test]
fn dogs_stand_against_dropped_spies_whatever_the_money() {
    let rules = rules("Americans");
    let (mut sim, owner) = arena(&rules);
    for x in 0..8 {
        sim.spawn_object("DOG", "Russians", 6 + 2 * x, 14, 0, &rules)
            .unwrap();
    }
    let dog = rules.object("DOG").unwrap();
    let close = drop_cells(&rules, dog, 1, rules.object("SPY").unwrap().speed, 6);
    assert_eq!(close, 4);
    let poor = watch(&sim, &rules, owner, 10).0;
    let rich = BrainTuning {
        spy_watch_credits: 1000,
        ..tuning(10)
    };
    let (rich, _) = watch_with(&sim, &rules, owner, &rich, &ArmyState::default());
    assert_eq!(rich.posts, poor.posts);
    let lab = [((26, 26), (4, 4))];
    for entry in lab_entries() {
        assert!(
            rich.posts
                .iter()
                .any(|&post| reaches(post, entry, close, &lab)),
            "{entry:?} {:?}",
            rich.posts
        );
    }
}

/// A watcher walks round the building between it and the entry it covers,
/// but not through another one: with buildings on both of its ways round,
/// the entry is not its.
#[test]
fn a_way_round_a_building_through_another_one_is_no_way() {
    let (post, entry) = ((10, 16), (10, 10));
    let between = ((8, 12), (5, 1));
    assert!(super::reaches(post, entry, 12, &[between]));
    let left = ((7, 11), (1, 3));
    let right = ((13, 11), (1, 3));
    assert!(!super::reaches(post, entry, 12, &[between, left, right]));
    // A building flush along each side strictly between two free corners blocks
    // the two-corner detour even when both endpoints and corners are clear.
    let mid = ((9, 11), (3, 3));
    assert!(super::reaches((9, 10), (11, 14), 12, &[mid]));
    assert!(!super::reaches(
        (9, 10),
        (11, 14),
        12,
        &[mid, ((8, 12), (1, 1)), ((12, 12), (1, 1))],
    ));
}

/// Regression tests for critic fixes:
/// - An unreachable stranded dog does not prevent home posts from staying short.
/// - A newly assigned dog 4-6 cells off its post still moves onto the post.
/// - Active attack wave and hunt units are not pulled onto spy watch.
#[test]
fn unreachable_detector_active_wave_and_initial_positioning_work() {
    let rules = rules("Americans");
    let (mut sim, owner) = arena(&rules);
    // Isolate a far corner behind water and place a dog there.
    crate::sim::arena_fixture::flood(
        &mut sim,
        &rules,
        48,
        (36..48)
            .map(|x| (x, 36))
            .chain((36..48).map(|y| (36, y))),
    );
    let stranded = sim
        .spawn_object("DOG", "Russians", 42, 42, 0, &rules)
        .unwrap();
    let (w, _) = watch(&sim, &rules, owner, 3);
    assert!(w.watchers.is_empty(), "stranded dog cannot reach home lab");
    assert!(
        w.short(),
        "uncovered home posts still request training despite stranded detector {stranded}"
    );

    // An active attack-wave or hunt dog is not pulled onto spy watch.
    let (mut sim, owner) = arena(&rules);
    let wave_dog = sim
        .spawn_object("DOG", "Russians", 24, 24, 0, &rules)
        .unwrap();
    let hunt_dog = sim
        .spawn_object("DOG", "Russians", 24, 25, 0, &rules)
        .unwrap();
    let free_dog = sim
        .spawn_object("DOG", "Russians", 10, 14, 0, &rules)
        .unwrap();
    let mut state = ArmyState::default();
    state.mode = crate::sim::commander_state::Mode::Advance;
    state.wave.push(wave_dog);
    state.hunt = Some(crate::sim::commander_state::Hunt {
        target: 99,
        cell: (40, 40),
        units: vec![hunt_dog],
        frame: 0,
    });
    let (w, _) = watch_with(&sim, &rules, owner, &tuning(1), &state);
    assert_eq!(w.watchers, vec![free_dog]);

    // A freshly assigned dog 5 cells from its post (inside POST_CELLS=6) still
    // receives a Move order onto its post when it does not hold the post yet.
    let profiles = Profiles::new(sim.interner(), &rules);
    let mut view = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    let w = plan(
        &sim,
        &rules,
        &view,
        &Memory::default(),
        &profiles,
        &tuning(1),
        &state,
    );
    let post = w.posts[0];
    mark(&mut view, &w);
    let unit = view.own.iter_mut().find(|u| u.id == free_dog).unwrap();
    unit.cell = (post.0.saturating_sub(5), post.1);
    unit.mission = Some(crate::rules::mission_data::MissionType::AreaGuard);
    let mut orders = crate::sim::vera_commander::army::Orders::new(owner, 0, 100);
    super::post(
        &sim,
        &view,
        &profiles,
        &mut state,
        &mut orders,
        &w,
        &mut Vec::new(),
    );
    let sent: Vec<Command> = orders
        .into_groups()
        .into_iter()
        .flatten()
        .map(|envelope| envelope.payload)
        .collect();
    assert!(
        guard_post(&sent, free_dog).is_some(),
        "unposted watcher 5 cells away moves onto its post: {sent:?}"
    );
}

/// While it sees a raid among its buildings the watch asks for no new
/// watcher: what the house builds then defends the base. The watchers it
/// has keep their posts, and a few enemies worth less are no raid.
#[test]
fn a_raid_on_the_base_holds_back_new_watchers() {
    let rules = rules("Americans");
    let (mut sim, owner) = arena(&rules);
    let planned = |sim: &Simulation| watch(sim, &rules, owner, 3).0;
    assert!(planned(&sim).short(), "no dog yet: the posts want one");
    // A rifleman of its own has the ground by the battle lab in sight.
    sim.spawn_object("E2", "Russians", 22, 30, 0, &rules)
        .unwrap();
    // Enemy riflemen there, 100 each: nine are no raid, ten are.
    for index in 0..9 {
        sim.spawn_object("E2", "Americans", 21 + index % 3, 31 + index / 3, 0, &rules)
            .unwrap();
    }
    assert!(planned(&sim).short(), "enemies worth 900 are no raid");
    sim.spawn_object("E2", "Americans", 24, 31, 0, &rules)
        .unwrap();
    assert_eq!(
        planned(&sim),
        Watch::default(),
        "no watcher wanted in a raid"
    );
    let (_, state) = think_once(&sim, &rules, owner, 3);
    assert_eq!(state.plan().lead[2], 0, "no dog leads the barracks' plan");
    // A dog it has is posted all the same.
    let dog = sim
        .spawn_object("DOG", "Russians", 10, 14, 0, &rules)
        .unwrap();
    let raided = planned(&sim);
    assert_eq!(raided.watchers, vec![dog]);
    assert!(!raided.short());
}

/// A watcher's cover follows the scan its Area Guard really makes: twice
/// its `GuardRange=` where it has one, and never past 16 cells.
#[test]
fn the_cover_follows_guard_range_and_the_scan_cap() {
    let rules = rules("Americans");
    let spy = rules.object("SPY").unwrap().speed;
    let dog = rules.object("DOG").unwrap();
    let plain = cover_cells(&rules, dog, 1, spy);
    let with = |cells: i32| {
        let mut dog = dog.clone();
        dog.guard_range = Some(vera20k_util::util::fixed_math::SimFixed::from_num(cells));
        cover_cells(&rules, &dog, 1, spy)
    };
    assert_eq!(with(5), plain, "the scanner's own 5 cells");
    assert!(with(2) < plain, "a short GuardRange= narrows the scan");
    assert!(with(7) > plain, "a long one widens it");
    assert_eq!(with(8), with(20), "the scan stops at 16 cells");
}
