//! Idle infantry into its Bio Reactors (`FillBioReactors=`).

use super::{FILL_FRAMES, fill_bio_reactors, on_the_way, reactors};
use crate::rules::ruleset::RuleSet;
use crate::rules::vera_ai::AiProfile;
use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
use crate::sim::combat::TargetKind;
use crate::sim::command::Command;
use crate::sim::house_state::HouseDifficulty;
use crate::sim::intern::InternedId;
use crate::sim::mission::MissionType;
use crate::sim::vera_commander::army::{ArmyState, Orders};
use crate::sim::vera_commander::model::Profiles;
use crate::sim::vera_commander::power_margin::Need;
use crate::sim::vera_commander::view::View;
use crate::sim::world::Simulation;

/// A Bio Reactor ($600 for 150, 100 more for each of 5 infantry), a radar
/// that drains 300, a power plant, and infantry at $100, $200 and $500, and
/// a $100 spy.
fn rules() -> RuleSet {
    reactor_rules("")
}

fn reactor_rules(extra: &str) -> RuleSet {
    RuleSet::from_ini_with_fixed_art_for_test(
        &clear_ground_ini(&[
            "[Countries]\n0=Americans\n1=Russians\n\
             [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
             [Warheads]\n0=AP\n\
             [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [Gun]\nDamage=40\nROF=20\nRange=5\nWarhead=AP\nProjectile=SHELL\n\
             [Pistol]\nDamage=5\nROF=30\nRange=2\nWarhead=AP\nProjectile=SHELL\n\
             [SHELL]\nAG=yes\n\
             [InfantryTypes]\n0=E1\n1=INIT\n2=BRUTE\n3=SPY\n\
             [E1]\nStrength=100\nCost=100\nSpeed=4\nSight=5\nPrimary=Pistol\n\
             Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n\
             [INIT]\nStrength=100\nCost=200\nSpeed=4\nSight=5\nPrimary=Pistol\n\
             Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n\
             [BRUTE]\nStrength=300\nCost=500\nSpeed=4\nSight=5\nPrimary=Pistol\n\
             Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n\
             [SPY]\nStrength=100\nCost=100\nSpeed=4\nSight=5\nAgent=yes\nInfiltrate=yes\n\
             Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n\
             [VehicleTypes]\n0=YTNK\n\
             [YTNK]\nStrength=375\nCost=600\nSpeed=6\nSight=6\nTurret=yes\nPrimary=Gun\n\
             Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
             [BuildingTypes]\n0=NAPOWR\n1=NARADR\n2=YAPOWR\n\
             [NAPOWR]\nStrength=600\nCost=800\nPower=200\nSight=14\n\
             [NARADR]\nStrength=1000\nCost=1000\nPower=-300\nSight=10\n\
             [YAPOWR]\nStrength=750\nCost=600\nPower=150\nInfantryAbsorb=yes\nPassengers=5\n\
             SizeLimit=15\nExtraPower=100\nSight=6\n",
            extra,
        ].concat()),
        &crate::rules::ini_parser::IniFile::from_str(
            "[NAPOWR]\nFoundation=2x2\n[NARADR]\nFoundation=2x2\n[YAPOWR]\nFoundation=2x2\n",
        ),
    )
    .unwrap()
}

/// The arena with Russians, a Hard computer playing `profile`, at home round
/// (12, 12): its radar there, its Bio Reactor at (8, 16) (150 against a
/// drain of 300: low power), and at (16, 20) two $100 riflemen, an Initiate,
/// a Brute and a spy; and an American power plant its radar sees, so it
/// knows the enemy.
struct Arena {
    sim: Simulation,
    owner: InternedId,
    reactor: u64,
    /// The riflemen, the Initiate, the Brute and the spy.
    infantry: [u64; 5],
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
    sim.spawn_object("NARADR", "Russians", 12, 12, 0, rules)
        .unwrap();
    sim.spawn_object("NAPOWR", "Americans", 24, 12, 0, rules)
        .unwrap();
    let reactor = sim
        .spawn_object("YAPOWR", "Russians", 8, 16, 0, rules)
        .unwrap();
    let infantry = [
        ("E1", 16),
        ("E1", 17),
        ("INIT", 18),
        ("BRUTE", 19),
        ("SPY", 20),
    ]
    .map(|(kind, x)| sim.spawn_object(kind, "Russians", x, 20, 0, rules).unwrap());
    Arena {
        sim,
        owner,
        reactor,
        infantry,
    }
}

/// The units `orders` sends into `building`, in order.
fn sent_into(orders: Orders<'_>, building: u64) -> Vec<u64> {
    orders
        .into_groups()
        .into_iter()
        .flatten()
        .filter_map(|envelope| match envelope.payload {
            Command::MegaMission {
                entity_id,
                mission: MissionType::Enter,
                destination: Some(TargetKind::Entity(target)),
                ..
            } if target == building => Some(entity_id),
            _ => None,
        })
        .collect()
}

/// The power its plants give and its buildings drain.
fn totals(sim: &Simulation, owner: InternedId) -> (i32, i32) {
    sim.power_states()
        .get(&owner)
        .map_or((0, 0), |state| state.effective_totals())
}

/// In a match on low power (150 against 300): under the VERA AI seat
/// (`FillBioReactors=yes` in `vera_ai_adaptive.ini`) the two cheapest of its
/// idle infantry walk into its Bio Reactor, which then gives 350, and no
/// more go in; the Brute, the Initiate and the spy stay out. The historical
/// commander (its `vera_ai.ini` keeps the key off) sends none, and stays on
/// low power.
#[test]
fn idle_infantry_powers_its_bio_reactor_under_vera_ai() {
    let rules = rules();
    for (profile, fills) in [(AiProfile::Adaptive, true), (AiProfile::Vera, false)] {
        let mut arena = arena(&rules, profile);
        arena.sim.attach_drivers(crate::sim::drivers::SimDrivers {
            commander: Some(crate::sim::vera_commander::driver()),
            ext: None,
            teams: None,
        });
        for _ in 0..900 {
            arena.sim.advance_tick(&[], Some(&rules), None, None, 33);
        }
        let inside: Vec<u64> = arena
            .sim
            .entities()
            .get(arena.reactor)
            .and_then(|reactor| reactor.passenger_role().cargo())
            .map_or_else(Vec::new, |cargo| cargo.passengers().to_vec());
        let [rifle, rifle2, ..] = arena.infantry;
        let mut inside_sorted = inside.clone();
        inside_sorted.sort_unstable();
        let expected = if fills { vec![rifle, rifle2] } else { vec![] };
        assert_eq!(inside_sorted, expected, "{profile:?}");
        let (output, drain) = totals(&arena.sim, arena.owner);
        assert_eq!(drain, 300, "{profile:?}");
        assert_eq!(output, if fills { 350 } else { 150 }, "{profile:?}");
    }
}

/// One think's fill `later` frames on, for `need`; what it leaves of the
/// need and whom it sends.
fn fill_at(
    arena: &Arena,
    rules: &RuleSet,
    state: &mut ArmyState,
    need: Need,
    later: u32,
) -> (Option<Need>, Vec<u64>) {
    let profiles = Profiles::new(arena.sim.interner(), rules);
    let mut view = View::read(&arena.sim, rules, &profiles, arena.owner, false, false).unwrap();
    view.frame += later;
    let tuning = rules
        .ai_rules(AiProfile::Adaptive)
        .vera_brain_tuning()
        .unwrap()
        .clone();
    let mut orders = Orders::new(arena.owner, 1, view.frame);
    let mut log = Vec::new();
    let left = fill_bio_reactors(
        &arena.sim,
        rules,
        &view,
        &profiles,
        &tuning,
        state,
        &mut orders,
        Some(need),
        &mut log,
    );
    (left, sent_into(orders, arena.reactor))
}

fn fill(
    arena: &Arena,
    rules: &RuleSet,
    state: &mut ArmyState,
    need: Need,
) -> (Option<Need>, Vec<u64>) {
    fill_at(arena, rules, state, need, 0)
}

fn need(output: i32, drain: i32, reserve: i32) -> Need {
    Need {
        low: output < drain,
        output,
        drain,
        reserve,
    }
}

/// The exact branch: it covers the need with the cheapest idle infantry,
/// one seat of 100 power each, and wants no plant then; those on their way
/// count the next think, so none more go and the army leaves them alone
/// until `FILL_FRAMES` have passed. Infantry worth more than the power it
/// adds ($400 here) and spies never go, and a need they cannot cover still
/// wants its plant. Without a need, or with a full reactor, nobody goes.
#[test]
fn the_cheapest_idle_infantry_covers_the_need_first() {
    let rules = rules();
    let arena = arena(&rules, AiProfile::Adaptive);
    let [rifle, rifle2, initiate, _brute, _spy] = arena.infantry;
    let home = |state: &mut ArmyState| state.rally = (12, 12);

    // Short of 150: two riflemen cover it.
    let mut state = ArmyState::default();
    home(&mut state);
    let (left, sent) = fill(&arena, &rules, &mut state, need(150, 300, 0));
    assert_eq!(left, None);
    assert_eq!(sent, vec![rifle, rifle2]);
    // The next think they are on their way: they count, nobody else goes,
    // and the army leaves them alone.
    let (left, sent) = fill(&arena, &rules, &mut state, need(150, 300, 0));
    assert_eq!((left, sent), (None, vec![]));
    let profiles = Profiles::new(arena.sim.interner(), &rules);
    let mut view = View::read(&arena.sim, &rules, &profiles, arena.owner, false, false).unwrap();
    assert_eq!(
        on_the_way(&arena.sim, &rules, &view, &state),
        vec![rifle, rifle2]
    );
    // Still outside FILL_FRAMES later: the army takes them back, they no
    // longer count, and they do not go again; the Initiate goes instead and
    // the need wants its plant.
    view.frame += FILL_FRAMES;
    assert_eq!(
        on_the_way(&arena.sim, &rules, &view, &state),
        Vec::<u64>::new()
    );
    let wanted = need(150, 300, 0);
    let (left, sent) = fill_at(&arena, &rules, &mut state, wanted, FILL_FRAMES);
    assert_eq!((left, sent), (Some(wanted), vec![initiate]));

    // Short of 450 with a reserve: the riflemen and the Initiate go, the
    // Brute ($500) and the spy do not, and the plant is still wanted.
    let mut state = ArmyState::default();
    home(&mut state);
    let wanted = need(150, 300, 300);
    let (left, sent) = fill(&arena, &rules, &mut state, wanted);
    assert_eq!(left, Some(wanted));
    assert_eq!(sent, vec![rifle, rifle2, initiate]);

    // Short of 50: one rifleman.
    let mut state = ArmyState::default();
    home(&mut state);
    let (left, sent) = fill(&arena, &rules, &mut state, need(400, 300, 150));
    assert_eq!((left, sent), (None, vec![rifle]));

    // Infantry the army sent off is not idle: only the Initiate goes.
    let mut state = ArmyState::default();
    home(&mut state);
    for unit in [rifle, rifle2] {
        state.orders.insert(
            unit,
            crate::sim::commander_state::LastOrder {
                kind: super::super::ATTACK_MOVE,
                target: super::super::cell_key((40, 40)),
                frame: 0,
            },
        );
    }
    let wanted = need(150, 300, 0);
    let (left, sent) = fill(&arena, &rules, &mut state, wanted);
    assert_eq!((left, sent), (Some(wanted), vec![initiate]));

    // No need, nobody goes.
    let mut state = ArmyState::default();
    home(&mut state);
    let profiles = Profiles::new(arena.sim.interner(), &rules);
    let view = View::read(&arena.sim, &rules, &profiles, arena.owner, false, false).unwrap();
    let tuning = rules
        .ai_rules(AiProfile::Adaptive)
        .vera_brain_tuning()
        .unwrap()
        .clone();
    let mut orders = Orders::new(arena.owner, 1, view.frame);
    let left = fill_bio_reactors(
        &arena.sim,
        &rules,
        &view,
        &profiles,
        &tuning,
        &mut state,
        &mut orders,
        None,
        &mut Vec::new(),
    );
    assert_eq!((left, sent_into(orders, arena.reactor)), (None, vec![]));
}

/// An enemy that fights near its infantry: none of it is idle, and the
/// need wants its plant.
#[test]
fn infantry_near_an_enemy_stays_out() {
    let rules = rules();
    let mut arena = arena(&rules, AiProfile::Adaptive);
    arena
        .sim
        .spawn_object("YTNK", "Americans", 18, 24, 0, &rules)
        .unwrap();
    let mut state = ArmyState::default();
    state.rally = (12, 12);
    let wanted = need(150, 300, 0);
    let (left, sent) = fill(&arena, &rules, &mut state, wanted);
    assert_eq!((left, sent), (Some(wanted), vec![]));
}

/// Its reactors: its own, online `InfantryAbsorb=` buildings with
/// `ExtraPower=`, their free seats, the power a seat adds at their health,
/// and what an occupant may cost.
#[test]
fn a_reactor_offers_its_free_seats_at_its_health() {
    let rules = rules();
    let mut arena = arena(&rules, AiProfile::Adaptive);
    let profiles = Profiles::new(arena.sim.interner(), &rules);
    let read = |sim: &Simulation| {
        let view = View::read(sim, &rules, &profiles, arena.owner, false, false).unwrap();
        reactors(sim, &rules, &view)
    };
    let [reactor] = read(&arena.sim)[..] else {
        panic!("one reactor");
    };
    assert_eq!(reactor.id, arena.reactor);
    assert_eq!(
        (reactor.free, reactor.per_seat, reactor.worth),
        (5, 100, 400)
    );
    // At half health a seat adds 50.
    let half = 750 / 2;
    arena
        .sim
        .entities_mut_for_test()
        .health_mut(arena.reactor)
        .unwrap()
        .set_for_test(half);
    let [reactor] = read(&arena.sim)[..] else {
        panic!("one reactor");
    };
    assert_eq!((reactor.per_seat, reactor.worth), (50, 200));
    arena.sim.entities_mut_for_test().health_mut(arena.reactor).unwrap().set_for_test(1);
    assert!(read(&arena.sim).is_empty());
    arena.sim.entities_mut_for_test().health_mut(arena.reactor).unwrap().set_for_test(750);
    // Another house's reactor is not its own.
    let americans = arena.sim.interner().get("Americans").unwrap();
    arena.sim.change_owner(arena.reactor, americans);
    assert!(read(&arena.sim).is_empty());
}

#[test]
fn reactor_recruits_and_idle_infantry_must_fit_the_same_seat() {
    for (extra, size) in [("Passengers.Disallowed=E1", 1.0), ("", 15.25)] {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let mut rules = reactor_rules(extra);
        rules.object_mut_for_test("E1").unwrap().size = size;
        let a = arena(&rules, AiProfile::Adaptive);
        let profiles = Profiles::new(a.sim.interner(), &rules);
        let view = View::read(&a.sim, &rules, &profiles, a.owner, false, false).unwrap();
        let mut state = ArmyState::default();
        state.rally = (12, 12);
        let demand = need(150, 250, 0);
        let rifle = rules.object("E1").unwrap();
        let initiate = rules.object("INIT").unwrap();
        let chosen = super::train_for_power(
            &a.sim, &rules, &view, &state, demand, [(0, rifle), (1, initiate)].into_iter(), false,
        );
        assert_eq!(chosen.map(|(index, _, enough)| (index, enough)), Some((1, true)));
        assert!(super::train_for_power(
            &a.sim, &rules, &view, &state, demand, std::iter::once((0, rifle)), false,
        ).is_none());
        assert_eq!(fill(&a, &rules, &mut state, demand), (None, vec![a.infantry[2]]));
    }
}

#[test]
fn a_held_recruit_provides_no_power_and_a_real_trip_keeps_its_owner() {
    use super::super::jobs::Job;
    let rules = rules();
    let a = arena(&rules, AiProfile::Adaptive);
    let profiles = Profiles::new(a.sim.interner(), &rules);
    let mut view = View::read(&a.sim, &rules, &profiles, a.owner, false, false).unwrap();
    let tuning = rules
        .ai_rules(AiProfile::Adaptive)
        .vera_brain_tuning()
        .unwrap()
        .clone();
    let [held, assigned, free, ..] = a.infantry;
    let mut state = ArmyState::default();
    state.rally = (12, 12);
    let mut orders = Orders::new(a.owner, 1, view.frame);
    orders.hold(held);
    assert!(orders.jobs.claim(assigned, Job::Conversion));
    let wanted = need(150, 300, 0);
    let left = fill_bio_reactors(
        &a.sim,
        &rules,
        &view,
        &profiles,
        &tuning,
        &mut state,
        &mut orders,
        Some(wanted),
        &mut Vec::new(),
    );
    assert_eq!(left, Some(wanted));
    assert_eq!(sent_into(orders, a.reactor), vec![free]);
    let mut next = Orders::new(a.owner, 2, view.frame + 1);
    let seats = reactors(&a.sim, &rules, &view);
    super::reserve_crew(&a.sim, &mut view, &state, &mut next, &seats);
    assert!(next.held(free));
    assert!(!next.jobs.claim(free, Job::Conversion));
    assert!(!view.army().any(|u| u.id == free));
    assert!(!next.held(held));
    // No commands were applied to the arena. This request must expire.
    view.frame += 31;
    assert!(on_the_way(&a.sim, &rules, &view, &state).is_empty());
}

#[test]
fn clone_preparation_stops_at_the_rules_based_reserve() {
    assert_eq!(super::advance_margin(650, 150, 150, 100), None);
    assert_eq!(
        super::advance_margin(649, 150, 150, 100),
        Some(need(649, 150, 500))
    );
    assert_eq!(super::advance_margin(600, 150, 100, 50), None);
}

#[test]
fn queued_waiter_stays_reserved_while_parked_past_dispatch_window() {
    let rules = rules();
    let mut a = arena(&rules, AiProfile::Adaptive);
    let profiles = Profiles::new(a.sim.interner(), &rules);
    let mut view = View::read(&a.sim, &rules, &profiles, a.owner, false, false).unwrap();
    let tuning = rules
        .ai_rules(AiProfile::Adaptive)
        .vera_brain_tuning()
        .unwrap()
        .clone();
    let [first, waiter, ..] = a.infantry;
    let mut state = ArmyState::default();
    state.rally = (12, 12);
    let mut orders = Orders::new(a.owner, 1, view.frame);
    let left = fill_bio_reactors(
        &a.sim,
        &rules,
        &view,
        &profiles,
        &tuning,
        &mut state,
        &mut orders,
        Some(need(150, 300, 0)),
        &mut Vec::new(),
    );
    assert_eq!(left, None);
    assert_eq!(sent_into(orders, a.reactor), vec![first, waiter]);

    // First entrant has a live Enter destination; second is parked waiting
    // in `pending_entry` with `nav_com = None` (e.g. ring-2+ waiting cell).
    let first_ent = a.sim.entity_mut_for_test(first).unwrap();
    first_ent
        .navigation
        .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::object(
            a.reactor,
        )));
    a.sim
        .entities_mut_for_test()
        .mission_mut(first)
        .unwrap()
        .set_current_for_test(crate::sim::mission::MissionId::from_known(MissionType::Enter), 0);
    let waiter_ent = a.sim.entity_mut_for_test(waiter).unwrap();
    let note = waiter_ent.note_names();
    waiter_ent.install_pending_entry(a.reactor, note);

    view.frame += 31;
    assert_eq!(on_the_way(&a.sim, &rules, &view, &state), vec![first, waiter]);

    // Once the engine clears `pending_entry`, the parked waiter is released.
    a.sim
        .entity_mut_for_test(waiter)
        .unwrap()
        .clear_pending_entry();
    assert_eq!(on_the_way(&a.sim, &rules, &view, &state), vec![first]);
}

#[test]
fn phobos_no_queue_up_to_enter_reactor_still_accepts_idle_infantry() {
    let rules = reactor_rules("NoQueueUpToEnter=yes\n[General]\nPhobos=yes\nNoQueueUpToEnter=yes\n");
    let mut a = arena(&rules, AiProfile::Adaptive);
    let [first, second, ..] = a.infantry;
    assert_eq!(
        a.sim.module_seat_entry_action(
            a.owner,
            first,
            a.reactor,
            crate::sim::world::EntryBaseAction::Select,
            &rules,
        ),
        Some(crate::sim::world::EntryClickAction::Grind)
    );
    let profiles = Profiles::new(a.sim.interner(), &rules);
    let mut view = View::read(&a.sim, &rules, &profiles, a.owner, false, false).unwrap();
    let tuning = rules
        .ai_rules(AiProfile::Adaptive)
        .vera_brain_tuning()
        .unwrap()
        .clone();
    let mut state = ArmyState::default();
    state.rally = (12, 12);
    let mut orders = Orders::new(a.owner, 1, view.frame);
    let left = fill_bio_reactors(
        &a.sim,
        &rules,
        &view,
        &profiles,
        &tuning,
        &mut state,
        &mut orders,
        Some(need(150, 300, 0)),
        &mut Vec::new(),
    );
    assert_eq!(left, None);
    let eaten: Vec<u64> = orders
        .into_groups()
        .into_iter()
        .flatten()
        .filter_map(|envelope| match envelope.payload {
            Command::MegaMission {
                entity_id,
                mission: MissionType::Eaten,
                destination: Some(TargetKind::Entity(target)),
                ..
            } if target == a.reactor => Some(entity_id),
            _ => None,
        })
        .collect();
    assert_eq!(eaten, vec![first, second]);

    for id in [first, second] {
        a.sim
            .entity_mut_for_test(id)
            .unwrap()
            .navigation
            .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::object(
                a.reactor,
            )));
        a.sim
            .entities_mut_for_test()
            .mission_mut(id)
            .unwrap()
            .set_current_for_test(crate::sim::mission::MissionId::from_known(MissionType::Eaten), 0);
    }
    view.frame += 31;
    assert_eq!(on_the_way(&a.sim, &rules, &view, &state), vec![first, second]);
}
