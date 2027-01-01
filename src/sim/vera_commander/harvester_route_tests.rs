//! `HarvesterRoute=`: each time one of VERA AI's harvesters sets out, has
//! stood idle or works a spent field, it goes to the field that brings the
//! most for the trip, not to the nearest ore; it keeps off the enemy's
//! doorstep and fields where its harvesters were just lost, and reaches a
//! field beyond water only on a way the commander has committed to open.

use super::{
    Choice, Danger, FIELD_FRAMES, FIELD_GAP, Field, Hauler, IDLE_FRAMES, KEEP_PERCENT,
    LOSS_AVOID_FRAMES, LOSS_FRAMES, OreCell, Routes, Threats, Why, frames_per_cell, keeps,
    read_fields, weigh,
};
use crate::rules::ruleset::RuleSet;
use crate::rules::vera_ai::{AiProfile, BrainTuning};
use crate::sim::combat::TargetKind;
use crate::sim::command::Command;
use crate::sim::commander_state::{CommanderState, Remembered};
use crate::sim::house_state::HouseDifficulty;
use crate::sim::intern::InternedId;
use crate::sim::miner::{CargoBale, MinerState, ResourceType};
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::tiberium::test_support::{place_tiberium_on_map, tiberium_rules_text};
use crate::sim::vera_commander::{Dice, model, think_and_route, view};
use crate::sim::world::Simulation;

const SIZE: u16 = 64;
/// The refinery's top-left cell (3x3, its middle one cell in).
const REFINERY: (u16, u16) = (14, 30);
/// Where its harvester stands as it leaves the refinery.
const PAD: (u16, u16) = (16, 33);
/// A rich ore field next to the refinery and a gem field 12 cells on.
const ORE: (u16, u16) = (20, 31);
const GEMS: (u16, u16) = (30, 31);
/// The gem field's far edge, more than `LOSS_CELLS` from the ore field.
const FAR_GEMS: (u16, u16) = (GEMS.0 + 2, GEMS.1 + 1);

fn rules() -> RuleSet { miner_rules(5) }

fn miner_rules(range:i32) -> RuleSet {
    miner_site_rules(range, "")
}

fn miner_site_rules(range: i32, defense: &str) -> RuleSet {
    mineral_fixture(range, defense, "")
}

fn mineral_fixture(range: i32, defense: &str, extra: &str) -> RuleSet {
    use crate::sim::arena_fixture::clear_ground_ini;
    let text = format!(
        "[AI]\nBuildConst=GACNST\nBuildRefinery=GAREFN\nBuildWeapons=GAWEAP\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [BuildingTypes]\n0=GACNST\n1=GAREFN\n2=GAWEAP\n3=GAPILL\n4=PATCH\n\
         {extra}\n\
         [AircraftTypes]\n0=SORTIE\n[SORTIE]\nAirportBound=yes\nAmmo=1\nSpeed=14\nStrength=180\nCost=1000\nPrimary=Cannon\nOwner=Americans\n\
         [VehicleTypes]\n0=HARV\n1=CMIN\n2=HTNK\n3=FIELD\n4=RIG\n5=PATROL\n6=ROAD\n7=SHUTTLE\n[SHUTTLE]\nStrength=1000\nCost=1400\nSpeed=6\nHarvester=yes\nDock=GAREFN\nTeleporter=yes\nOwner=Americans,Russians\nTechLevel=1\n\
         [PATROL]\nConsideredAircraft=yes\nAirportBound=yes\nAmmo=1\nSpeed=10\nStrength=200\nPrimary=Cannon\n\
         [ROAD]\nAirportBound=yes\nAmmo=1\nSpeed=8\nStrength=200\nPrimary=Cannon\n\
         [FIELD]\nStrength=2000\nArmor=heavy\nCost=1500\nSpeed=4\nEnslaves=WORKER\nDeploysInto=GAREFN\nOwner=Russians\n\
         [InfantryTypes]\n0=HAND\n[HAND]\nSlaved=yes\n[PATCH]\n{defense}Strength=1000\nRefinery=yes\nUndeploysInto=RIG\nFoundation=2x2\n[RIG]\n{defense}Strength=1000\nResourceGatherer=yes\nSpeed=5\nEnslaves=HAND\nDeploysInto=PATCH\n\
         [Warheads]\n0=AP\n\
         [GACNST]\nStrength=1000\nCost=3000\nSight=40\nOwner=Americans,Russians\nConstructionYard=yes\nFactory=BuildingType\nTechLevel=1\nFoundation=3x3\n\
         [GAREFN]\nStrength=1000\nCost=2000\nOwner=Americans,Russians\nPrerequisite=GACNST\nRefinery=yes\nTechLevel=1\nFoundation=3x3\n\
         [GAWEAP]\nStrength=1000\nCost=2000\nOwner=Americans,Russians\nPrerequisite=GACNST\nFactory=UnitType\nTechLevel=1\nFoundation=3x3\n\
         [GAPILL]\nStrength=400\nCost=500\nOwner=Americans,Russians\nIsBaseDefense=yes\nPrimary=Cannon\nTechLevel=1\n\
         [HARV]\nStrength=1000\nCost=1400\nSpeed=4\nSight=4\nHarvester=yes\nDock=GAREFN\nOwner=Americans,Russians\nTechLevel=1\n\
         [CMIN]\nStrength=1000\nCost=1400\nSpeed=6\nSight=4\nHarvester=yes\nTeleporter=yes\nOwner=Americans,Russians\nTechLevel=1\n\
         [HTNK]\nStrength=400\nCost=900\nSpeed=6\nSight=6\nOwner=Americans,Russians\nPrimary=Cannon\nTechLevel=1\n\
         [Mortar]\nDamage=60\nROF=10\nRange=7\nMinimumRange=4\nWarhead=AP\nProjectile=SHELL\n\
         [LongGun]\nDamage=1\nROF=60\nRange=9\nWarhead=AP\nProjectile=SHELL\n\
         [SiteGun]\nDamage=60\nROF=10\nRange=5\nWarhead=AP\nProjectile=SHELL\n\
         [Cannon]\nDamage=90\nROF=60\nRange={range}\nWarhead=AP\nProjectile=SHELL\n\
         [SHELL]\nAG=yes\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n{}",
        tiberium_rules_text()
    );
    RuleSet::from_ini(&clear_ground_ini(&text)).unwrap()
}

/// A 64-cell arena where the Russians play the selectable VERA AI (Brutal)
/// with a yard at (8, 30) and a refinery at `REFINERY`; ore fields of 25
/// full cells centred on each of `ore` and gem fields on each of `gems`;
/// the cells `water` flooded first.
fn arena(
    rules: &RuleSet,
    ore: &[(u16, u16)],
    gems: &[(u16, u16)],
    water: &[(u16, u16)],
) -> (Simulation, InternedId) {
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 5, SIZE);
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(SIZE, SIZE);
    if !water.is_empty() {
        crate::sim::arena_fixture::flood(&mut sim, rules, SIZE, water.iter().copied());
    }
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let owner = sim.interner().get("Russians").unwrap();
    {
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_country_for_test(Some(owner));
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Adaptive, rules, 0, 0);
        house.set_base_center_for_test(Some((9, 31)));
    }
    sim.spawn_object("GACNST", "Russians", 8, 30, 0, rules)
        .unwrap();
    sim.spawn_object("GAREFN", "Russians", REFINERY.0, REFINERY.1, 0, rules)
        .unwrap();
    // The human keeps a building far off, so the match goes on.
    sim.spawn_object("GACNST", "Americans", 58, 58, 0, rules)
        .unwrap();
    for (centres, resource) in [(ore, ResourceType::Ore), (gems, ResourceType::Gem)] {
        for &(fx, fy) in centres {
            for y in fy - 2..=fy + 2 {
                for x in fx - 2..=fx + 2 {
                    place_tiberium_on_map(&mut sim, (x, y), resource, 11);
                }
            }
        }
    }
    (sim, owner)
}

/// A War Miner of the Russians at `cell` on `mission`, in harvest state
/// `state`, holding `bales` bales of ore.
fn harvester(
    sim: &mut Simulation,
    rules: &RuleSet,
    cell: (u16, u16),
    mission: MissionType,
    state: MinerState,
    bales: usize,
) -> u64 {
    let id = sim
        .spawn_object("HARV", "Russians", cell.0, cell.1, 0, rules)
        .unwrap();
    sim.entities_mut_for_test()
        .mission_mut_for_test(id)
        .unwrap()
        .set_current_for_test(MissionId::from_known(mission), state.cursor());
    let ore = rules.tiberium_types.id_by_name("Riparius").unwrap();
    let bale = CargoBale::of_type(ore, ResourceType::Ore, rules).unwrap();
    sim.miner_record_mut_for_test(id)
        .unwrap()
        .set_cargo_for_test(vec![bale; bales]);
    id
}

/// Sets what harvester `id` holds to `bales` bales of ore.
fn hold(sim: &mut Simulation, rules: &RuleSet, id: u64, bales: usize) {
    let ore = rules.tiberium_types.id_by_name("Riparius").unwrap();
    let bale = CargoBale::of_type(ore, ResourceType::Ore, rules).unwrap();
    sim.miner_record_mut_for_test(id)
        .unwrap()
        .set_cargo_for_test(vec![bale; bales]);
}

fn tuning(on: bool) -> BrainTuning {
    BrainTuning {
        harvester_route: on,
        ..BrainTuning::default()
    }
}

/// One think of the Russians' commander with `routes` kept from earlier
/// thinks: the cells each harvester is sent to harvest.
fn sent(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    tuning: &BrainTuning,
    state: &mut CommanderState,
    routes: &mut Routes,
) -> Vec<(u64, (u16, u16))> {
    let profiles = model::Profiles::new(sim.interner(), rules);
    think_and_route(
        sim,
        rules,
        &profiles,
        tuning,
        owner,
        state,
        Dice::new(1),
        true,
        routes,
    )
    .into_iter()
    .flatten()
    .filter_map(|envelope| match envelope.payload {
        Command::MegaMission {
            entity_id,
            mission: MissionType::Harvest,
            destination: Some(TargetKind::Cell(x, y)),
            ..
        } => Some((entity_id, (x, y))),
        _ => None,
    })
    .collect()
}

fn near(cell: (u16, u16), centre: (u16, u16)) -> bool {
    cell.0.abs_diff(centre.0) <= 2 && cell.1.abs_diff(centre.1) <= 2
}

fn set_frame(sim: &mut Simulation, frame: u32) {
    sim.session_mut_for_test().set_binary_frame_for_test(frame);
}

/// A commander state whose scouted memory covers the test arena (the test
/// fixture's `GACNST` has stock `Sight` capped at 11 cells, so scenarios
/// testing routing over already-scouted fields start from explored memory).
fn explored_state() -> CommanderState {
    let mut state = CommanderState::default();
    state.memory.explored_width = SIZE / crate::sim::commander_state::BLOCK + 1;
    let step = crate::sim::commander_state::BLOCK;
    for y in (0..SIZE).step_by(usize::from(step)) {
        for x in (0..SIZE).step_by(usize::from(step)) {
            state.memory.mark_explored((x, y), 1);
        }
    }
    state
}

// -- Scenario: whole thinks -----------------------------------------------

/// A harvester setting out from the refinery goes to the gems 12 cells off,
/// not the ore next door: a load of gems is worth twice one of ore, which
/// pays the longer drive. Off, it is left to its own search.
#[test]
fn a_harvester_setting_out_goes_to_the_gems_worth_the_drive() {
    let rules = rules();
    let (mut sim, owner) = arena(&rules, &[ORE], &[GEMS], &[]);
    let harv = harvester(
        &mut sim,
        &rules,
        PAD,
        MissionType::Harvest,
        MinerState::SearchOre,
        0,
    );

    let mut routes = Routes::default();
    let on = sent(
        &sim,
        &rules,
        owner,
        &tuning(true),
        &mut explored_state(),
        &mut routes,
    );
    assert_eq!(on.len(), 1, "{on:?}");
    assert_eq!(on[0].0, harv);
    assert!(near(on[0].1, GEMS), "to the gems: {on:?}");
    assert!(routes.trips_for_test().contains_key(&harv));

    // The next think the trip is weighed: no second order.
    let again = sent(
        &sim,
        &rules,
        owner,
        &tuning(true),
        &mut explored_state(),
        &mut routes,
    );
    assert!(again.is_empty(), "{again:?}");

    // Loaded and back empty, it sets out again: its next trip is weighed anew.
    hold(&mut sim, &rules, harv, 20);
    let loading = sent(
        &sim,
        &rules,
        owner,
        &tuning(true),
        &mut explored_state(),
        &mut routes,
    );
    assert!(loading.is_empty(), "{loading:?}");
    assert!(!routes.trips_for_test().contains_key(&harv));
    hold(&mut sim, &rules, harv, 0);
    let next_trip = sent(
        &sim,
        &rules,
        owner,
        &tuning(true),
        &mut explored_state(),
        &mut routes,
    );
    assert_eq!(next_trip.len(), 1, "{next_trip:?}");
    assert!(near(next_trip[0].1, GEMS), "{next_trip:?}");

    let off = sent(
        &sim,
        &rules,
        owner,
        &tuning(false),
        &mut explored_state(),
        &mut Routes::default(),
    );
    assert!(
        off.is_empty(),
        "HarvesterRoute=no sends no harvester: {off:?}"
    );
}

/// Two harvesters setting out in one think split the fields: the gems that
/// fill one hold go to the first, and the second, seeing them taken, goes to
/// the ore.
#[test]
fn harvesters_setting_out_together_split_a_small_gem_field() {
    let rules = rules();
    let (mut sim, owner) = arena(&rules, &[ORE], &[], &[]);
    // Eight cells of 6 bales: 48, room enough for two harvesters to work
    // it, but one hold of 40 leaves too little for the second.
    for x in GEMS.0..GEMS.0 + 8 {
        place_tiberium_on_map(&mut sim, (x, GEMS.1), ResourceType::Gem, 6);
    }
    let first = harvester(
        &mut sim,
        &rules,
        PAD,
        MissionType::Harvest,
        MinerState::SearchOre,
        0,
    );
    let second = harvester(
        &mut sim,
        &rules,
        (PAD.0, PAD.1 + 1),
        MissionType::Harvest,
        MinerState::SearchOre,
        0,
    );
    let orders = sent(
        &sim,
        &rules,
        owner,
        &tuning(true),
        &mut explored_state(),
        &mut Routes::default(),
    );
    assert_eq!(orders.len(), 2, "{orders:?}");
    let gems = |to: (u16, u16)| to.1 == GEMS.1 && (GEMS.0..GEMS.0 + 8).contains(&to.0);
    let to_gems: Vec<u64> = orders
        .iter()
        .filter(|&&(_, to)| gems(to))
        .map(|&(id, _)| id)
        .collect();
    assert_eq!(to_gems.len(), 1, "one to the gems: {orders:?}");
    assert!([first, second].contains(&to_gems[0]));
    assert!(
        orders.iter().any(|&(_, to)| near(to, ORE)),
        "the other to the ore: {orders:?}"
    );
}

/// A fresh trip weighs the fields from the turn on which the miner sets out.
#[test]
fn a_new_trip_sees_new_gems_before_the_next_expansion_survey() {
    let rules = rules();
    let (mut sim, owner) = arena(&rules, &[ORE], &[], &[]);
    harvester(
        &mut sim,
        &rules,
        PAD,
        MissionType::Harvest,
        MinerState::SearchOre,
        0,
    );
    set_frame(&mut sim, 3_000);
    let mut routes = Routes::default();
    let tuning = tuning(true);
    let first = sent(
        &sim,
        &rules,
        owner,
        &tuning,
        &mut explored_state(),
        &mut routes,
    );
    assert!(near(first[0].1, ORE), "{first:?}");
    // Gems now lie 12 cells off.
    for y in GEMS.1 - 2..=GEMS.1 + 2 {
        for x in GEMS.0 - 2..=GEMS.0 + 2 {
            place_tiberium_on_map(&mut sim, (x, y), ResourceType::Gem, 11);
        }
    }
    let next = harvester(
        &mut sim,
        &rules,
        (PAD.0, PAD.1 + 1),
        MissionType::Harvest,
        MinerState::SearchOre,
        0,
    );
    set_frame(&mut sim, 3_000 + FIELD_FRAMES - 30);
    let cached = sent(
        &sim,
        &rules,
        owner,
        &tuning,
        &mut explored_state(),
        &mut routes,
    );
    assert_eq!(cached.len(), 1, "{cached:?}");
    assert_eq!(cached[0].0, next);
    assert!(near(cached[0].1, GEMS), "the new field: {cached:?}");
    let last = harvester(
        &mut sim,
        &rules,
        (PAD.0 + 1, PAD.1 + 1),
        MissionType::Harvest,
        MinerState::SearchOre,
        0,
    );
    set_frame(&mut sim, 3_000 + FIELD_FRAMES);
    let fresh = sent(
        &sim,
        &rules,
        owner,
        &tuning,
        &mut explored_state(),
        &mut routes,
    );
    assert_eq!(fresh.len(), 1, "{fresh:?}");
    assert_eq!(fresh[0].0, last);
    assert_ne!(fresh[0].0, next);
    assert!(near(fresh[0].1, GEMS), "read again: {fresh:?}");
}

/// Where two of its harvesters were just lost, it sends none: the one
/// setting out goes to the ore instead of the gems. Once the losses are
/// old, the gems are its again.
#[test]
fn a_harvester_keeps_off_the_field_where_harvesters_were_just_lost() {
    let rules = rules();
    let (mut sim, owner) = arena(&rules, &[ORE], &[GEMS], &[]);
    harvester(
        &mut sim,
        &rules,
        PAD,
        MissionType::Harvest,
        MinerState::SearchOre,
        0,
    );
    set_frame(&mut sim, 20_000);
    let mut routes = Routes::default();
    routes.lose_for_test(FAR_GEMS, 19_000);
    routes.lose_for_test((FAR_GEMS.0 + 1, FAR_GEMS.1), 19_500);
    let lost = sent(
        &sim,
        &rules,
        owner,
        &tuning(true),
        &mut explored_state(),
        &mut routes,
    );
    assert_eq!(lost.len(), 1, "{lost:?}");
    assert!(near(lost[0].1, ORE), "to the ore: {lost:?}");

    set_frame(&mut sim, 19_500 + LOSS_AVOID_FRAMES);
    let mut later = Routes::default();
    later.lose_for_test(FAR_GEMS, 19_000);
    later.lose_for_test((FAR_GEMS.0 + 1, FAR_GEMS.1), 19_500);
    let gems = sent(
        &sim,
        &rules,
        owner,
        &tuning(true),
        &mut explored_state(),
        &mut later,
    );
    assert!(near(gems[0].1, GEMS), "the losses are old: {gems:?}");
}

/// A harvester losing its life is noted where it was: two lost by the gems
/// keep the next one setting out off them, and turn back the one on its way
/// there.
#[test]
fn harvesters_destroyed_by_a_field_are_noted_as_lost_there() {
    let rules = rules();
    let (mut sim, owner) = arena(&rules, &[ORE], &[GEMS], &[]);
    let on_way = harvester(
        &mut sim,
        &rules,
        (PAD.0, PAD.1 + 1),
        MissionType::Harvest,
        MinerState::SearchOre,
        0,
    );
    let first = harvester(
        &mut sim,
        &rules,
        FAR_GEMS,
        MissionType::Harvest,
        MinerState::Harvest,
        5,
    );
    let second = harvester(
        &mut sim,
        &rules,
        (FAR_GEMS.0 + 1, FAR_GEMS.1),
        MissionType::Harvest,
        MinerState::Harvest,
        5,
    );
    set_frame(&mut sim, 9_000);
    let mut routes = Routes::default();
    let before = sent(
        &sim,
        &rules,
        owner,
        &tuning(true),
        &mut explored_state(),
        &mut routes,
    );
    assert_eq!(before.len(), 1, "{before:?}");
    assert_eq!(before[0].0, on_way);
    assert!(near(before[0].1, GEMS), "{before:?}");
    sim.despawn_entity_for_test(first);
    sim.despawn_entity_for_test(second);
    set_frame(&mut sim, 9_030);
    let setting_out = harvester(
        &mut sim,
        &rules,
        PAD,
        MissionType::Harvest,
        MinerState::SearchOre,
        0,
    );
    let frame = sim.session().binary_frame();
    let orders = sent(
        &sim,
        &rules,
        owner,
        &tuning(true),
        &mut explored_state(),
        &mut routes,
    );
    assert_eq!(
        routes
            .losses_for_test()
            .iter()
            .map(|&(cell, _)| cell)
            .collect::<Vec<_>>(),
        [FAR_GEMS, (FAR_GEMS.0 + 1, FAR_GEMS.1)]
    );
    assert!(routes.losses_for_test().iter().all(|&(_, at)| at == frame));
    assert_eq!(
        orders.iter().map(|&(id, _)| id).collect::<Vec<_>>(),
        [on_way, setting_out],
        "{orders:?}"
    );
    assert!(
        orders.iter().all(|&(_, to)| near(to, ORE)),
        "to the ore: {orders:?}"
    );
}

/// The enemy's doorstep: gems by an enemy building it knows are left be.
#[test]
fn a_harvester_keeps_off_ore_by_the_enemys_base() {
    let rules = rules();
    let (mut sim, owner) = arena(&rules, &[ORE], &[GEMS], &[]);
    harvester(
        &mut sim,
        &rules,
        PAD,
        MissionType::Harvest,
        MinerState::SearchOre,
        0,
    );
    let factory = sim
        .spawn_object("GAWEAP", "Americans", GEMS.0 + 14, GEMS.1, 0, &rules)
        .unwrap();
    // Its scouts saw the factory there.
    let mut state = explored_state();
    state.memory.objects.insert(
        factory,
        Remembered {
            owner: sim.interner().get("Americans").unwrap(),
            type_id: sim.interner().get("GAWEAP").unwrap(),
            cell: (GEMS.0 + 14, GEMS.1),
            hp: 1000,
            seen: 1,
            building: true,
            lost: false,
            cargo: Vec::new(),
        },
    );
    let orders = sent(
        &sim,
        &rules,
        owner,
        &tuning(true),
        &mut state,
        &mut Routes::default(),
    );
    assert_eq!(orders.len(), 1, "{orders:?}");
    assert!(near(orders[0].1, ORE), "to the ore: {orders:?}");
}

/// A harvester that has stood idle `IDLE_FRAMES` (parked off its harvest,
/// as after a search that found nothing) is sent to a field; before that
/// it is left be.
#[test]
fn a_harvester_idle_for_a_while_is_sent_to_a_field() {
    let rules = rules();
    let (mut sim, owner) = arena(&rules, &[ORE], &[], &[]);
    let parked = harvester(
        &mut sim,
        &rules,
        (16, 40),
        MissionType::Guard,
        MinerState::SearchOre,
        0,
    );
    // Parked by its own search that found nothing, still on its harvest.
    let waiting = harvester(
        &mut sim,
        &rules,
        (16, 44),
        MissionType::Harvest,
        MinerState::WaitNoOre,
        0,
    );
    set_frame(&mut sim, 6_000);
    let mut routes = Routes::default();
    let tuning = tuning(true);
    assert!(
        sent(
            &sim,
            &rules,
            owner,
            &tuning,
            &mut explored_state(),
            &mut routes
        )
        .is_empty()
    );
    set_frame(&mut sim, 6_000 + IDLE_FRAMES - 30);
    assert!(
        sent(
            &sim,
            &rules,
            owner,
            &tuning,
            &mut explored_state(),
            &mut routes
        )
        .is_empty()
    );
    set_frame(&mut sim, 6_000 + IDLE_FRAMES);
    let orders = sent(
        &sim,
        &rules,
        owner,
        &tuning,
        &mut explored_state(),
        &mut routes,
    );
    // `waiting` stays in `WaitNoOre` until the miner FSM finishes its short
    // delay and enters `Guard` (ordering Harvest while `WaitNoOre` would hit
    // `verb::queue_base`'s same-mission no-op and revert to Guard).
    assert_eq!(
        orders.iter().map(|&(id, _)| id).collect::<Vec<_>>(),
        [parked],
        "only parked Guard harvester is ordered while WaitNoOre finishes: {orders:?}"
    );
    assert!(near(orders[0].1, ORE), "{orders:?}");

    // Once `waiting` transitions from `WaitNoOre` to `Guard`, its accumulated
    // `idle_since` is preserved so it is immediately sent and enters Harvest.
    sim.entities_mut_for_test()
        .mission_mut_for_test(waiting)
        .unwrap()
        .set_current_for_test(
            MissionId::from_known(MissionType::Guard),
            MinerState::SearchOre.cursor(),
        );
    set_frame(&mut sim, 6_000 + IDLE_FRAMES + 30);
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let groups = think_and_route(
        &sim,
        &rules,
        &profiles,
        &tuning,
        owner,
        &mut explored_state(),
        Dice::new(1),
        true,
        &mut routes,
    );
    let resumed: Vec<(u64, (u16, u16))> = groups
        .iter()
        .flatten()
        .filter_map(|envelope| match envelope.payload {
            Command::MegaMission {
                entity_id,
                mission: MissionType::Harvest,
                destination: Some(TargetKind::Cell(x, y)),
                ..
            } => Some((entity_id, (x, y))),
            _ => None,
        })
        .collect();
    assert_eq!(
        resumed.iter().map(|&(id, _)| id).collect::<Vec<_>>(),
        [waiting],
        "after WaitNoOre -> Guard transition, idle_since carries over: {resumed:?}"
    );
    assert!(near(resumed[0].1, ORE), "{resumed:?}");
    let mut effects = crate::sim::world::FrameEffects::default();
    sim.apply_house_order_groups(groups, &rules, &mut effects);
    let mission = sim.entities().mission(waiting).unwrap();
    let harvest = MissionId::from_known(MissionType::Harvest);
    assert!(
        mission.current() == harvest || mission.queued() == harvest,
        "applied idle rescue must schedule Harvest cleanly on Guard miner"
    );
}

/// A harvester searching on a field left with less than it has room for
/// goes to a full one, its load on board.
#[test]
fn a_harvester_on_a_spent_field_moves_on() {
    let rules = rules();
    let (mut sim, owner) = arena(&rules, &[ORE], &[], &[]);
    // Two cells of a bale each left at the spent field.
    let spent = (40, 12);
    place_tiberium_on_map(&mut sim, spent, ResourceType::Ore, 1);
    place_tiberium_on_map(&mut sim, (41, 12), ResourceType::Ore, 1);
    let harv = harvester(
        &mut sim,
        &rules,
        (40, 13),
        MissionType::Harvest,
        MinerState::SearchOre,
        10,
    );
    set_frame(&mut sim, 3_000);
    let mut routes = Routes::default();
    let orders = sent(
        &sim,
        &rules,
        owner,
        &tuning(true),
        &mut explored_state(),
        &mut routes,
    );
    assert_eq!(orders.len(), 1, "{orders:?}");
    assert_eq!(orders[0].0, harv);
    assert!(near(orders[0].1, ORE), "{orders:?}");
    // Sent off, it is not sent again before `REORDER_FRAMES`, though it has
    // not left yet.
    set_frame(&mut sim, 3_030);
    let again = sent(
        &sim,
        &rules,
        owner,
        &tuning(true),
        &mut explored_state(),
        &mut routes,
    );
    assert!(again.is_empty(), "{again:?}");

    // A field left with less than it has room for that is still the best
    // there is: it keeps searching there, no order.
    let (mut sim, owner) = arena(&rules, &[], &[], &[]);
    for x in 40..43 {
        place_tiberium_on_map(&mut sim, (x, 12), ResourceType::Ore, 9);
    }
    harvester(
        &mut sim,
        &rules,
        (40, 13),
        MissionType::Harvest,
        MinerState::SearchOre,
        10,
    );
    let orders = sent(
        &sim,
        &rules,
        owner,
        &tuning(true),
        &mut explored_state(),
        &mut Routes::default(),
    );
    assert!(orders.is_empty(), "27 bales, the best field: {orders:?}");

    // On a full field it keeps searching where it is, gems or not.
    let (mut sim, owner) = arena(&rules, &[ORE], &[GEMS], &[]);
    harvester(
        &mut sim,
        &rules,
        (ORE.0, ORE.1 + 3),
        MissionType::Harvest,
        MinerState::SearchOre,
        10,
    );
    let orders = sent(
        &sim,
        &rules,
        owner,
        &tuning(true),
        &mut explored_state(),
        &mut Routes::default(),
    );
    assert!(orders.is_empty(), "{orders:?}");
}

// -- The exact branches -----------------------------------------------------

fn field(cells: &[((u16, u16), i64, i64)]) -> Field {
    Field::new(
        cells
            .iter()
            .map(|&(cell, bales, bale_value)| OreCell {
                cell,
                bales,
                bale_value,
                gem: bale_value == 50,
            })
            .collect(),
    )
}

fn square(centre: (u16, u16), bales: i64, bale_value: i64) -> Field {
    let mut cells = Vec::new();
    for y in centre.1 - 2..=centre.1 + 2 {
        for x in centre.0 - 2..=centre.0 + 2 {
            cells.push(((x, y), bales, bale_value));
        }
    }
    field(&cells)
}

fn war_miner(cell: (u16, u16)) -> Hauler {
    Hauler {
        cell,
        room: 40,
        jumps_back: false,
        jump_range: 50,
        frames_per_cell: frames_per_cell(4),
        reach: None,
    }
}

/// The trip's worth: a load of gems over a 12-cell drive beats one of ore
/// next door, ore 60 cells off does not beat ore next door, and a Chrono
/// Miner, which jumps back, weighs only the drive there.
#[test]
fn a_trip_is_weighed_by_its_load_over_its_frames() {
    let sim = Simulation::with_seed(1);
    let refinery = [(15, 31)];
    let ore = square(ORE, 11, 25);
    let gems = square(GEMS, 11, 50);
    let far_ore = square((ORE.0 + 60, ORE.1), 11, 25);
    let never = |_, _| false;
    let rate = |hauler: &Hauler, field: &Field| {
        weigh(&sim, hauler, 0, field, &refinery, 0, 0, &never)
            .unwrap()
            .rate
    };
    let harv = war_miner(PAD);
    assert!(rate(&harv, &gems) > rate(&harv, &ore));
    assert!(rate(&harv, &far_ore) < rate(&harv, &ore));
    let chrono = Hauler {
        jumps_back: true,
        ..harv
    };
    assert!(rate(&chrono, &far_ore) > rate(&harv, &far_ore));
}

/// What the harvesters already there take comes first: a field their loads
/// empty is nothing to this one, and more harvesters than the field has
/// room for bring less each.
#[test]
fn a_field_counts_what_its_other_harvesters_take_first() {
    let sim = Simulation::with_seed(1);
    let refinery = [(15, 31)];
    let never = |_, _| false;
    let small = field(&[((20, 31), 11, 25), ((21, 31), 11, 25), ((22, 31), 11, 25)]);
    let harv = war_miner(PAD);
    assert!(weigh(&sim, &harv, 0, &small, &refinery, 0, 0, &never).is_some());
    assert_eq!(
        weigh(&sim, &harv, 0, &small, &refinery, 1, 40, &never),
        None,
        "33 bales, 40 claimed"
    );
    // What is left must fill half its hold.
    assert!(
        weigh(&sim, &harv, 0, &small, &refinery, 1, 13, &never).is_some(),
        "20 of 40"
    );
    assert_eq!(
        weigh(&sim, &harv, 0, &small, &refinery, 1, 14, &never),
        None,
        "19 of 40"
    );
    let ore = square(ORE, 11, 25);
    let alone = weigh(&sim, &harv, 0, &ore, &refinery, 0, 0, &never).unwrap();
    let crowded = weigh(&sim, &harv, 0, &ore, &refinery, 9, 0, &never).unwrap();
    assert_eq!(
        crowded.rate,
        alone.rate * 25 / 40,
        "25 cells for 10 harvesters"
    );
}

/// A harvester setting out, or whose way saw a loss, keeps its field unless
/// another brings `KEEP_PERCENT` more; one that stood idle or works a spent
/// field takes the best.
#[test]
fn a_harvester_keeps_its_field_unless_another_is_clearly_better() {
    let choice = |field, rate| Choice {
        field,
        cell: (0, 0),
        rate,
        others: 0,
    };
    let current = choice(0, 100);
    assert!(keeps(Why::SetsOut, current, choice(1, 100 + KEEP_PERCENT)));
    assert!(!keeps(Why::SetsOut, current, choice(1, 101 + KEEP_PERCENT)));
    assert!(keeps(Why::Lost, current, choice(1, 100 + KEEP_PERCENT)));
    assert!(
        keeps(Why::SetsOut, current, choice(0, 500)),
        "its own field"
    );
    assert!(!keeps(Why::Idle, current, choice(1, 101)));
    assert!(!keeps(Why::Spent, current, choice(1, 101)));
}

/// Ore across water is out of reach, unless the commander has committed
/// to open a way there.
#[test]
fn ore_out_of_reach_counts_only_on_a_way_committed_to_open() {
    let rules = rules();
    let river: Vec<(u16, u16)> = (0..SIZE).map(|y| (25, y)).collect();
    let (sim, _) = arena(&rules, &[ORE], &[GEMS], &river);
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let harv_type = sim.interner().get("HARV").unwrap();
    let reach = super::super::army::reach_at(&sim, profiles.get(harv_type).unwrap().zone, PAD);
    assert!(reach.is_some());
    let harv = Hauler {
        reach,
        ..war_miner(PAD)
    };
    let refinery = [(15, 31)];
    let gems = square(GEMS, 11, 50);
    assert_eq!(
        weigh(&sim, &harv, 0, &gems, &refinery, 0, 0, &|_, _| false),
        None
    );
    let opened = weigh(&sim, &harv, 0, &gems, &refinery, 0, 0, &|_, cell| {
        near(cell, GEMS)
    });
    assert!(opened.is_some_and(|choice| near(choice.cell, GEMS)));
    let ore = square(ORE, 11, 25);
    assert!(weigh(&sim, &harv, 0, &ore, &refinery, 0, 0, &|_, _| false).is_some());
}

/// Ore cells no more than `FIELD_GAP` apart are one field; a wider gap
/// makes two.
#[test]
fn ore_cells_close_together_make_one_field() {
    let rules = rules();
    let (mut sim, _) = arena(&rules, &[], &[], &[]);
    let gap = FIELD_GAP as u16;
    for cell in [(10, 10), (10 + gap, 10), (10 + 2 * gap + 1, 10)] {
        place_tiberium_on_map(&mut sim, cell, ResourceType::Ore, 4);
    }
    place_tiberium_on_map(&mut sim, (10 + 2 * gap + 1, 11), ResourceType::Gem, 3);
    let fields = read_fields(&sim, &rules);
    assert_eq!(fields.len(), 2, "{fields:?}");
    assert_eq!(fields[0].cells.len(), 2);
    assert_eq!((fields[0].bales, fields[0].value), (8, 200));
    assert_eq!(
        (fields[1].bales, fields[1].value, fields[1].gem_bales),
        (7, 250, 3)
    );
}

/// The dangers, each by its own rule: losses count from two within
/// `LOSS_FRAMES` while the last is under `LOSS_AVOID_FRAMES` old; an enemy
/// building within the doorstep, a defense within its reach, enemy
/// fighters seen lately worth enough, away from its base.
#[test]
fn a_field_is_unsafe_for_each_danger_by_its_own_rule() {
    let rules = rules();
    let (mut sim, owner) = arena(&rules, &[], &[], &[]);
    set_frame(&mut sim, 30_000);
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let view = view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    let gems = square(GEMS, 11, 50);
    let memory = view::Memory::default();
    let threats = |losses: &[((u16, u16), u32)], memory: &view::Memory| {
        Threats::read(&view, memory, &profiles, losses).danger(&gems)
    };
    assert_eq!(threats(&[], &memory), None);
    assert_eq!(threats(&[(GEMS, 29_000)], &memory), None, "one loss");
    assert_eq!(
        threats(&[(GEMS, 29_000), ((GEMS.0 + 9, GEMS.1), 29_500)], &memory),
        Some(Danger::Losses)
    );
    assert_eq!(
        threats(&[(GEMS, 29_000), ((GEMS.0 + 13, GEMS.1), 29_500)], &memory),
        None,
        "the second 11 cells from the field"
    );
    assert_eq!(
        threats(&[(GEMS, 30_000 - LOSS_FRAMES - 1), (GEMS, 29_500)], &memory),
        None,
        "the first past LOSS_FRAMES"
    );
    assert_eq!(
        threats(
            &[
                (GEMS, 30_000 - LOSS_AVOID_FRAMES - 10),
                (GEMS, 30_000 - LOSS_AVOID_FRAMES)
            ],
            &memory
        ),
        None,
        "the last LOSS_AVOID_FRAMES old"
    );

    let enemy = sim.interner().get("Americans").unwrap();
    let remember = |name: &str, cell: (u16, u16), seen: u32, building: bool| {
        let mut memory = view::Memory::default();
        memory.objects.insert(
            1,
            Remembered {
                owner: enemy,
                type_id: sim.interner().get(name).unwrap(),
                cell,
                hp: 100,
                seen,
                building,
                lost: false,
                cargo: Vec::new(),
            },
        );
        memory
    };
    let edge = GEMS.0 + 2;
    assert_eq!(
        threats(&[], &remember("GAWEAP", (edge + 16, GEMS.1), 1, true)),
        Some(Danger::Doorstep)
    );
    assert_eq!(
        threats(&[], &remember("GAWEAP", (edge + 17, GEMS.1), 1, true)),
        None
    );
    // Cannon Range=5: within 5 + 3 cells.
    assert_eq!(
        threats(&[], &remember("GAPILL", (edge + 8, GEMS.1), 1, true)),
        Some(Danger::Defense)
    );
    assert_eq!(
        threats(
            &[],
            &remember("HTNK", (edge + 10, GEMS.1), 30_000 - 1800, false)
        ),
        None,
        "one tank, 900, is not enough"
    );
    let mut army = remember("HTNK", (edge + 10, GEMS.1), 30_000 - 1800, false);
    let second = army.objects[&1].clone();
    army.objects.insert(2, second);
    assert_eq!(threats(&[], &army), Some(Danger::Army));
    // By its base, its army and defenses answer them: the ore next to its
    // refinery is not left for them.
    let ore = square(ORE, 11, 25);
    let mut by_base = army.clone();
    for object in by_base.objects.values_mut() {
        object.cell = (ORE.0 + 4, ORE.1);
    }
    assert_eq!(
        Threats::read(&view, &by_base, &profiles, &[]).danger(&ore),
        None
    );
    let mut old = army.clone();
    old.objects.get_mut(&2).unwrap().seen = 30_000 - 1801;
    assert_eq!(threats(&[], &old), None, "seen too long ago");
}

/// The map marks start places even when there is no base there.
#[test]
fn an_empty_start_place_is_not_an_enemy_base() {
    let rules = rules();
    let (sim, owner) = arena(&rules, &[], &[], &[]);
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let mut view = view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    view.starts = vec![(9, 31), (GEMS.0 + 14, GEMS.1)];
    let gems = square(GEMS, 11, 50);
    let mut memory = view::Memory::default();
    assert_eq!(
        Threats::read(&view, &memory, &profiles, &[]).danger(&gems),
        None
    );
    assert_eq!(
        Threats::read(&view, &memory, &profiles, &[]).danger(&square(ORE, 11, 25)),
        None,
        "its own start place, first, is no doorstep"
    );
    view.remember(&mut memory);
    assert_eq!(
        Threats::read(&view, &memory, &profiles, &[]).danger(&gems),
        None
    );

    let enemy = sim.interner().get("Americans").unwrap();
    assert_eq!(view.enemies, [enemy]);
    memory.objects.insert(
        1,
        Remembered {
            owner: enemy,
            type_id: sim.interner().get("GACNST").unwrap(),
            cell: (GEMS.0 + 14, GEMS.1),
            hp: 1000,
            seen: 1,
            building: true,
            lost: false,
            cargo: Vec::new(),
        },
    );
    assert_eq!(
        Threats::read(&view, &memory, &profiles, &[]).danger(&gems),
        Some(Danger::Doorstep),
        "an actual enemy building threatens the field"
    );
}

// -- After a load ------------------------------------------------------------

/// What it keeps for the trips is not saved: a loaded game starts it empty
/// and rebuilds it from the match. The harvester sent to a small gem field
/// before the save keeps its way after the load (no second order), and the
/// next one setting out sees the gems already taken by it and goes to the
/// ore, as in the same game played on; the losses before the save are
/// forgotten.
#[test]
fn a_loaded_game_rebuilds_the_trips_from_the_match() {
    use crate::sim::snapshot::GameSnapshot;
    use crate::sim::world::FrameEffects;

    crate::test_fixture::on_game_stack(|| {
        let rules = rules();
        let (mut sim, owner) = arena(&rules, &[ORE], &[], &[]);
        // Four cells of gems: one load.
        for x in GEMS.0..GEMS.0 + 4 {
            place_tiberium_on_map(&mut sim, (x, GEMS.1), ResourceType::Gem, 11);
        }
        let first = harvester(
            &mut sim,
            &rules,
            PAD,
            MissionType::Harvest,
            MinerState::SearchOre,
            0,
        );
        let profiles = model::Profiles::new(sim.interner(), &rules);
        let mut state = explored_state();
        let mut routes = Routes::default();
        routes.lose_for_test(ORE, 1);
        let groups = think_and_route(
            &sim,
            &rules,
            &profiles,
            &tuning(true),
            owner,
            &mut state,
            Dice::new(1),
            true,
            &mut routes,
        );
        let to = *routes.trips_for_test().get(&first).unwrap();
        assert!(to.0 >= GEMS.0 && to.1 == GEMS.1, "{to:?}");
        let mut effects = FrameEffects::default();
        sim.apply_house_order_groups(groups, &rules, &mut effects);
        // The next one comes out of the refinery as the game is saved.
        let next = harvester(
            &mut sim,
            &rules,
            (PAD.0, PAD.1 + 1),
            MissionType::Harvest,
            MinerState::SearchOre,
            0,
        );

        let terrain = sim.resolved_terrain().unwrap().clone();
        let speed = sim.terrain_speed_config().clone();
        let bytes = GameSnapshot::save_validated(&sim, 1, 2, "harvester-route", 0);
        let loaded = GameSnapshot::load(&bytes)
            .unwrap()
            .restore_checkpoint_map_for_test(&rules, rules.overlay_registry(), terrain, speed)
            .unwrap();
        // The game played on, with what it kept, gives the same orders.
        let played_on = sent(
            &sim,
            &rules,
            owner,
            &tuning(true),
            &mut state.clone(),
            &mut routes,
        );
        let mut rebuilt = Routes::default();
        let orders = sent(
            &loaded,
            &rules,
            owner,
            &tuning(true),
            &mut state,
            &mut rebuilt,
        );
        assert_eq!(orders.len(), 1, "only the next one: {orders:?}");
        assert_eq!(orders[0].0, next);
        assert!(near(orders[0].1, ORE), "the gems are taken: {orders:?}");
        assert_eq!(orders, played_on, "loaded and played on alike");
        assert_eq!(rebuilt.trips_for_test(), routes.trips_for_test());
        assert!(rebuilt.losses_for_test().is_empty());
    });
}

#[test]
fn others_at_ignores_returning_harvesters_and_counts_remaining_room() {
    let rules = rules();
    let (mut sim, owner) = arena(&rules, &[ORE], &[], &[]);
    // 8 cells of 5 bales = 40 bales of gems: enough room for two harvesters
    // without crowding, and enough bales for one outbound harvester only when
    // no active miner claims more than 20 bales.
    for x in GEMS.0..GEMS.0 + 8 {
        place_tiberium_on_map(&mut sim, (x, GEMS.1), ResourceType::Gem, 5);
    }
    // A returning harvester standing on GEMS must not block an outbound miner.
    let returning = harvester(
        &mut sim,
        &rules,
        GEMS,
        MissionType::Harvest,
        MinerState::ReturnToRefinery,
        40,
    );
    let outbound = harvester(
        &mut sim,
        &rules,
        PAD,
        MissionType::Harvest,
        MinerState::SearchOre,
        0,
    );
    let orders = sent(
        &sim,
        &rules,
        owner,
        &tuning(true),
        &mut explored_state(),
        &mut Routes::default(),
    );
    assert_eq!(orders.len(), 1, "{orders:?}");
    assert_eq!(orders[0].0, outbound);
    assert!(
        orders[0].1.1 == GEMS.1 && (GEMS.0..GEMS.0 + 8).contains(&orders[0].1.0),
        "returning harvester must not claim bales: {orders:?}"
    );

    // An actively mining harvester holding 35/40 bales only claims 5 remaining
    // bales (leaving 35 >= 20), so the outbound miner still picks GEMS.
    sim.entities_mut_for_test()
        .mission_mut_for_test(returning)
        .unwrap()
        .set_current_for_test(
            MissionId::from_known(MissionType::Harvest),
            MinerState::Harvest.cursor(),
        );
    hold(&mut sim, &rules, returning, 35);
    let orders = sent(
        &sim,
        &rules,
        owner,
        &tuning(true),
        &mut explored_state(),
        &mut Routes::default(),
    );
    assert_eq!(orders.len(), 1, "{orders:?}");
    assert_eq!(orders[0].0, outbound);
    assert!(
        orders[0].1.1 == GEMS.1 && (GEMS.0..GEMS.0 + 8).contains(&orders[0].1.0),
        "nearly-full active miner only claims remaining room: {orders:?}"
    );
}

#[test]
fn why_spent_fires_in_live_harvest_state_and_skips_nearly_full_harvesters() {
    let rules = rules();
    let (mut sim, owner) = arena(&rules, &[ORE], &[], &[]);
    let spent = (40, 12);
    place_tiberium_on_map(&mut sim, spent, ResourceType::Ore, 1);
    place_tiberium_on_map(&mut sim, (41, 12), ResourceType::Ore, 1);
    let half_empty = harvester(
        &mut sim,
        &rules,
        (40, 13),
        MissionType::Harvest,
        MinerState::Harvest,
        10,
    );
    let nearly_full = harvester(
        &mut sim,
        &rules,
        (41, 13),
        MissionType::Harvest,
        MinerState::Harvest,
        25,
    );
    set_frame(&mut sim, 3_000);
    let orders = sent(
        &sim,
        &rules,
        owner,
        &tuning(true),
        &mut explored_state(),
        &mut Routes::default(),
    );
    assert_eq!(
        orders.iter().map(|&(id, _)| id).collect::<Vec<_>>(),
        [half_empty],
        "MinerState::Harvest triggers Why::Spent only when less than half full (skipping {nearly_full}): {orders:?}"
    );
    assert!(near(orders[0].1, ORE), "{orders:?}");
}

#[test]
fn read_fields_skips_outside_playfield_and_structural_bridge_cells() {
    let rules = rules();
    let (mut sim, _) = arena(&rules, &[], &[], &[]);
    for cell in [(10, 10), (16, 10), (22, 10)] {
        place_tiberium_on_map(&mut sim, cell, ResourceType::Ore, 5);
    }
    sim.resolved_terrain_mut_for_test()
        .as_mut()
        .unwrap()
        .cell_mut_for_test(16, 10)
        .unwrap()
        .outside_playfield = true;
    sim.resolved_terrain_mut_for_test()
        .as_mut()
        .unwrap()
        .cell_mut_for_test(22, 10)
        .unwrap()
        .bridge_facts
        .raw_flags |= crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
    let fields = read_fields(&sim, &rules);
    assert_eq!(fields.len(), 1, "{fields:?}");
    assert_eq!(fields[0].cells.len(), 1);
    assert_eq!(fields[0].cells[0].cell, (10, 10));
}

#[test]
fn shrouded_gems_are_known_before_exploration() {
    let rules = rules();
    // GEMS at (30, 31) sits 22 cells from GACNST (8, 30), outside stock 11-cell
    // sight. Mark only ORE explored first so GEMS remain shrouded.
    let (mut sim, owner) = arena(&rules, &[ORE], &[GEMS], &[]);
    let first = harvester(
        &mut sim,
        &rules,
        PAD,
        MissionType::Harvest,
        MinerState::SearchOre,
        0,
    );
    set_frame(&mut sim, 3_000);
    let mut state = CommanderState::default();
    state.memory.explored_width = SIZE / crate::sim::commander_state::BLOCK + 1;
    for y in ORE.1 - 2..=ORE.1 + 2 {
        for x in ORE.0 - 2..=ORE.0 + 2 {
            state.memory.mark_explored((x, y), 1);
        }
    }
    let mut routes = Routes::default();
    let orders = sent(&sim, &rules, owner, &tuning(true), &mut state, &mut routes);
    assert_eq!(orders.len(), 1, "{orders:?}");
    assert_eq!(orders[0].0, first);
    assert!(
        near(orders[0].1, GEMS),
        "use the richer field even under shroud: {orders:?}"
    );

    // Once scouted/explored, the next harvester routes to GEMS after the
    // field cache expires.
    for y in GEMS.1 - 2..=GEMS.1 + 2 {
        for x in GEMS.0 - 2..=GEMS.0 + 2 {
            state.memory.mark_explored((x, y), 3_000);
        }
    }
    let second = harvester(
        &mut sim,
        &rules,
        (PAD.0, PAD.1 + 1),
        MissionType::Harvest,
        MinerState::SearchOre,
        0,
    );
    set_frame(&mut sim, 3_000 + FIELD_FRAMES);
    let orders = sent(&sim, &rules, owner, &tuning(true), &mut state, &mut routes);
    assert_eq!(orders.len(), 1, "{orders:?}");
    assert_eq!(orders[0].0, second);
    assert!(
        near(orders[0].1, GEMS),
        "explored gems are now routed: {orders:?}"
    );
}

#[test]
fn idle_skips_full_harvesters_and_houses_without_refineries() {
    let rules = rules();
    let (mut sim, owner) = arena(&rules, &[ORE], &[], &[]);
    let full = harvester(
        &mut sim,
        &rules,
        (16, 40),
        MissionType::Guard,
        MinerState::SearchOre,
        40,
    );
    set_frame(&mut sim, 6_000);
    let mut routes = Routes::default();
    let mut state = explored_state();
    assert!(sent(&sim, &rules, owner, &tuning(true), &mut state, &mut routes).is_empty());
    set_frame(&mut sim, 6_000 + IDLE_FRAMES);
    let orders = sent(&sim, &rules, owner, &tuning(true), &mut state, &mut routes);
    assert!(
        orders.iter().all(|&(id, _)| id != full),
        "full harvester must not be ordered to mine: {orders:?}"
    );

    // Without any refinery, an idle empty harvester is not looped on Harvest.
    let ref_id = sim
        .entities()
        .iter_sorted()
        .find(|(_, e)| sim.interner().resolve(e.type_ref()) == "GAREFN")
        .map(|(id, _)| id)
        .unwrap();
    sim.despawn_entity_for_test(ref_id);
    let empty_idle = harvester(
        &mut sim,
        &rules,
        (16, 44),
        MissionType::Guard,
        MinerState::SearchOre,
        0,
    );
    set_frame(&mut sim, 8_000);
    assert!(sent(&sim, &rules, owner, &tuning(true), &mut state, &mut routes).is_empty());
    set_frame(&mut sim, 8_000 + IDLE_FRAMES);
    let orders = sent(&sim, &rules, owner, &tuning(true), &mut state, &mut routes);
    assert!(
        orders.iter().all(|&(id, _)| id != empty_idle),
        "0-refinery house must not spam idle Harvest orders: {orders:?}"
    );
}

#[test]
fn threats_uses_garrison_rider_range_and_skips_aa_and_anti_ship_only() {
    use crate::sim::arena_fixture::clear_ground_ini;
    let text = format!(
        "[AI]\nBuildConst=GACNST\nBuildRefinery=GAREFN\nBuildWeapons=GAWEAP\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [BuildingTypes]\n0=GACNST\n1=GAREFN\n2=NASAM\n3=CABUNK\n4=TORPTUR\n5=CAOILD\n\
         [InfantryTypes]\n0=E1\n\
         [VehicleTypes]\n0=SUB\n\
         [Warheads]\n0=AP\n\
         [GACNST]\nStrength=1000\nCost=3000\nSight=40\nOwner=Americans,Russians\nConstructionYard=yes\nFactory=BuildingType\nTechLevel=1\nFoundation=3x3\n\
         [GAREFN]\nStrength=1000\nCost=2000\nOwner=Americans,Russians\nRefinery=yes\nTechLevel=1\nFoundation=3x3\n\
         [NASAM]\nStrength=400\nCost=1000\nOwner=Americans,Russians\nIsBaseDefense=yes\nPrimary=SAMGun\nTechLevel=1\n\
         [TORPTUR]\nStrength=400\nCost=1000\nOwner=Americans,Russians\nIsBaseDefense=yes\nNaval=yes\nNavalTargeting=2\nPrimary=LongTorp\nTechLevel=1\n\
         [CABUNK]\nStrength=600\nCost=0\nCanBeOccupied=yes\nCanOccupyFire=yes\nMaxNumberOccupants=4\nFoundation=2x2\n\
         [CAOILD]\nStrength=1000\nCost=0\nCapturable=true\nNeedsEngineer=yes\nTechLevel=-1\n\
         [E1]\nStrength=125\nCost=200\nSpeed=4\nOccupier=yes\nPrimary=Rifle\nOccupyWeapon=Rifle\nOwner=Americans,Russians\nTechLevel=1\n\
         [SUB]\nStrength=600\nCost=1000\nSpeed=4\nNaval=yes\nNavalTargeting=2\nPrimary=Torp\nOwner=Americans,Russians\nTechLevel=1\n\
         [SAMGun]\nDamage=50\nROF=30\nRange=20\nWarhead=AP\nProjectile=AAONLY\n\
         [AAONLY]\nAA=yes\nAG=no\n\
         [Rifle]\nDamage=20\nROF=20\nRange=6\nWarhead=AP\nProjectile=BULLET\n\
         [Torp]\nDamage=100\nROF=60\nRange=6\nWarhead=AP\nProjectile=TORP\n\
         [LongTorp]\nDamage=100\nROF=60\nRange=20\nWarhead=AP\nProjectile=TORP\n\
         [BULLET]\nAG=yes\n\
         [TORP]\nAG=yes\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n{}",
        tiberium_rules_text()
    );
    let custom_rules = RuleSet::from_ini(&clear_ground_ini(&text)).unwrap();
    let (mut sim, owner) = arena(&custom_rules, &[], &[], &[]);
    set_frame(&mut sim, 30_000);
    let profiles = model::Profiles::new(sim.interner(), &custom_rules);
    let view = view::View::read(&sim, &custom_rules, &profiles, owner, false, false).unwrap();
    let enemy = sim.interner().get("Americans").unwrap();
    let gems = square(GEMS, 11, 50);
    let edge = GEMS.0 + 2;

    // Long-range (Range=20, reach+margin=23 > 17) AA-only SAM site and
    // anti-ship-only torpedo turret outside doorstep (17 cells away) must not
    // count as ground defenses.
    let mut mem = view::Memory::default();
    mem.objects.insert(
        1,
        Remembered {
            owner: enemy,
            type_id: sim.interner().get("NASAM").unwrap(),
            cell: (edge + 17, GEMS.1),
            hp: 400,
            seen: 1,
            building: true,
            lost: false,
            cargo: Vec::new(),
        },
    );
    assert_eq!(
        Threats::read(&view, &mem, &profiles, &[]).danger(&gems),
        None
    );
    mem.objects.get_mut(&1).unwrap().type_id = sim.interner().get("TORPTUR").unwrap();
    assert_eq!(
        Threats::read(&view, &mem, &profiles, &[]).danger(&gems),
        None
    );

    // Anti-ship-only submarine near field does not scare land harvesters.
    let mut mem_sub = view::Memory::default();
    for id in 1..=2 {
        mem_sub.objects.insert(
            id,
            Remembered {
                owner: enemy,
                type_id: sim.interner().get("SUB").unwrap(),
                cell: (edge + 4, GEMS.1),
                hp: 600,
                seen: 29_900,
                building: false,
                lost: false,
                cargo: Vec::new(),
            },
        );
    }
    assert_eq!(
        Threats::read(&view, &mem_sub, &profiles, &[]).danger(&gems),
        None
    );

    // Garrisoned building uses its rider's occupied reach (default 1x1
    // foundation + stock OccupyWeaponRange 5 = 5, plus margin 3 = 8 cells),
    // not the unarmed building's own 0/1 range.
    let mut mem_occ = view::Memory::default();
    mem_occ.objects.insert(
        1,
        Remembered {
            owner: enemy,
            type_id: sim.interner().get("CABUNK").unwrap(),
            cell: (edge + 8, GEMS.1),
            hp: 600,
            seen: 1,
            building: true,
            lost: false,
            cargo: vec![sim.interner().get("E1").unwrap()],
        },
    );
    assert_eq!(
        Threats::read(&view, &mem_occ, &profiles, &[]).danger(&gems),
        Some(Danger::Defense)
    );
    mem_occ.objects.get_mut(&1).unwrap().cell = (edge + 9, GEMS.1);
    assert_eq!(
        Threats::read(&view, &mem_occ, &profiles, &[]).danger(&gems),
        None,
        "neutral civilian garrison uses defense reach without a 16-cell base doorstep"
    );

    // A captured mid-map neutral tech building (oil derrick) does not create a
    // 16-cell base doorstep either.
    let mut mem_tech = view::Memory::default();
    mem_tech.objects.insert(
        1,
        Remembered {
            owner: enemy,
            type_id: sim.interner().get("CAOILD").unwrap(),
            cell: (edge + 4, GEMS.1),
            hp: 1000,
            seen: 1,
            building: true,
            lost: false,
            cargo: Vec::new(),
        },
    );
    assert_eq!(
        Threats::read(&view, &mem_tech, &profiles, &[]).danger(&gems),
        None
    );
}

#[test]
fn chrono_miner_weighs_excess_drive_beyond_chrono_harv_too_far_distance() {
    let sim = Simulation::with_seed(1);
    let refinery = [(15, 31)];
    let far_ore = square((ORE.0 + 60, ORE.1), 11, 25);
    let never = |_, _| false;
    let short_jump = Hauler {
        jumps_back: true,
        jump_range: 50,
        ..war_miner(PAD)
    };
    let long_jump = Hauler {
        jumps_back: true,
        jump_range: 100,
        ..war_miner(PAD)
    };
    let r_short = weigh(&sim, &short_jump, 0, &far_ore, &refinery, 0, 0, &never)
        .unwrap()
        .rate;
    let r_long = weigh(&sim, &long_jump, 0, &far_ore, &refinery, 0, 0, &never)
        .unwrap()
        .rate;
    assert!(
        r_long > r_short,
        "field past ChronoHarvTooFarDistance must weigh the excess drive before jumping: {r_long} vs {r_short}"
    );
}

#[test]
fn routes_trips_clears_when_empty_harvester_leaves_search_ore() {
    let rules = rules();
    let (mut sim, owner) = arena(&rules, &[ORE], &[GEMS], &[]);
    let harv = harvester(
        &mut sim,
        &rules,
        PAD,
        MissionType::Harvest,
        MinerState::SearchOre,
        0,
    );
    let mut routes = Routes::default();
    let mut state = explored_state();
    let first = sent(&sim, &rules, owner, &tuning(true), &mut state, &mut routes);
    assert_eq!(first.len(), 1);
    assert!(routes.trips_for_test().contains_key(&harv));

    // Diverted off Harvest while still empty (e.g. Guard/Move/Repair): clears
    // the stale trip so returning to SearchOre gets a fresh Why::SetsOut route.
    sim.entities_mut_for_test()
        .mission_mut_for_test(harv)
        .unwrap()
        .set_current_for_test(
            MissionId::from_known(MissionType::Move),
            MinerState::SearchOre.cursor(),
        );
    assert!(sent(&sim, &rules, owner, &tuning(true), &mut state, &mut routes).is_empty());
    assert!(!routes.trips_for_test().contains_key(&harv));

    sim.entities_mut_for_test()
        .mission_mut_for_test(harv)
        .unwrap()
        .set_current_for_test(
            MissionId::from_known(MissionType::Harvest),
            MinerState::SearchOre.cursor(),
        );
    let again = sent(&sim, &rules, owner, &tuning(true), &mut state, &mut routes);
    assert_eq!(again.len(), 1, "{again:?}");
    assert!(near(again[0].1, GEMS), "{again:?}");
}

#[test]
fn fog_of_war_and_hostile_gaps_do_not_hide_ore() {
    use crate::sim::arena_fixture::clear_ground_ini;
    let text = format!(
        "[AI]\nBuildConst=GACNST\nBuildRefinery=GAREFN\nBuildWeapons=GAWEAP\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [BuildingTypes]\n0=GACNST\n1=GAREFN\n2=GAGAP\n\
         [VehicleTypes]\n0=HARV\n\
         [Warheads]\n0=AP\n\
         [GACNST]\nStrength=1000\nCost=3000\nSight=40\nOwner=Americans,Russians\nConstructionYard=yes\nFactory=BuildingType\nTechLevel=1\nFoundation=3x3\n\
         [GAREFN]\nStrength=1000\nCost=2000\nOwner=Americans,Russians\nRefinery=yes\nTechLevel=1\nFoundation=3x3\n\
         [GAGAP]\nStrength=600\nCost=1000\nSight=5\nPowered=no\nOwner=Americans\nGapGenerator=yes\nGapRadiusInCells=24\n\
         [HARV]\nStrength=1000\nCost=1400\nSpeed=4\nSight=4\nHarvester=yes\nOwner=Americans,Russians\nTechLevel=1\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n{}",
        tiberium_rules_text()
    );
    let custom_rules = RuleSet::from_ini(&clear_ground_ini(&text)).unwrap();
    let (mut sim, owner) = arena(&custom_rules, &[ORE], &[GEMS], &[]);
    harvester(
        &mut sim,
        &custom_rules,
        PAD,
        MissionType::Harvest,
        MinerState::SearchOre,
        0,
    );

    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .fog_of_war = true;
    let fow_orders = sent(
        &sim,
        &custom_rules,
        owner,
        &tuning(true),
        &mut explored_state(),
        &mut Routes::default(),
    );
    assert_eq!(fow_orders.len(), 1, "{fow_orders:?}");
    assert!(
        near(fow_orders[0].1, GEMS),
        "the commander knows distant gems under fog: {fow_orders:?}"
    );

    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .fog_of_war = false;
    sim.spawn_object("GAGAP", "Americans", GEMS.0 + 20, GEMS.1, 0, &custom_rules)
        .unwrap();
    let gap_orders = sent(
        &sim,
        &custom_rules,
        owner,
        &tuning(true),
        &mut explored_state(),
        &mut Routes::default(),
    );
    assert_eq!(gap_orders.len(), 1, "{gap_orders:?}");
    assert!(
        near(gap_orders[0].1, GEMS),
        "the distant gap does not hide gems: {gap_orders:?}"
    );

    sim.spawn_object("GAGAP", "Americans", GEMS.0 + 4, GEMS.1, 0, &custom_rules)
        .unwrap();
    let unsafe_orders = sent(
        &sim,
        &custom_rules,
        owner,
        &tuning(true),
        &mut explored_state(),
        &mut Routes::default(),
    );
    assert!(
        unsafe_orders.is_empty(),
        "both fields are near the enemy base"
    );
}

#[test]
fn weeder_is_ignored_and_best_none_sets_reorder_backoff() {
    use crate::sim::arena_fixture::clear_ground_ini;
    let text = format!(
        "[AI]\nBuildConst=GACNST\nBuildRefinery=GAREFN\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [BuildingTypes]\n0=GACNST\n1=GAREFN\n\
         [VehicleTypes]\n0=WEED\n1=HARV\n\
         [Warheads]\n0=AP\n\
         [GACNST]\nStrength=1000\nCost=3000\nSight=40\nOwner=Americans,Russians\nConstructionYard=yes\nFactory=BuildingType\nTechLevel=1\nFoundation=3x3\n\
         [GAREFN]\nStrength=1000\nCost=2000\nOwner=Americans,Russians\nRefinery=yes\nTechLevel=1\nFoundation=3x3\n\
         [WEED]\nStrength=600\nCost=1000\nSpeed=4\nSight=4\nHarvester=yes\nWeeder=yes\nOwner=Americans,Russians\nTechLevel=1\n\
         [HARV]\nStrength=1000\nCost=1400\nSpeed=4\nSight=4\nHarvester=yes\nOwner=Americans,Russians\nTechLevel=1\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n{}",
        tiberium_rules_text()
    );
    let custom_rules = RuleSet::from_ini(&clear_ground_ini(&text)).unwrap();
    let (mut sim, owner) = arena(&custom_rules, &[ORE], &[], &[]);
    let weeder = sim
        .spawn_object("WEED", "Russians", PAD.0, PAD.1, 0, &custom_rules)
        .unwrap();
    sim.entities_mut_for_test()
        .mission_mut_for_test(weeder)
        .unwrap()
        .set_current_for_test(
            MissionId::from_known(MissionType::Harvest),
            MinerState::SearchOre.cursor(),
        );
    let orders = sent(
        &sim,
        &custom_rules,
        owner,
        &tuning(true),
        &mut explored_state(),
        &mut Routes::default(),
    );
    assert!(
        orders.is_empty(),
        "Weeder=yes must not be routed to ore fields: {orders:?}"
    );

    // When no field qualifies (best == None) for an idle harvester, backoff
    // (`REORDER_FRAMES`) prevents re-evaluating on every think once ore appears.
    let (mut sim, owner) = arena(&custom_rules, &[], &[], &[]);
    // Tiny 2-bale patch (< half hold of 40) so fields is non-empty but best == None.
    place_tiberium_on_map(&mut sim, (40, 12), ResourceType::Ore, 2);
    harvester(
        &mut sim,
        &custom_rules,
        (16, 40),
        MissionType::Guard,
        MinerState::SearchOre,
        0,
    );
    let mut routes = Routes::default();
    let mut state = explored_state();
    set_frame(&mut sim, 6_000);
    assert!(
        sent(
            &sim,
            &custom_rules,
            owner,
            &tuning(true),
            &mut state,
            &mut routes
        )
        .is_empty()
    );
    set_frame(&mut sim, 6_000 + IDLE_FRAMES);
    assert!(
        sent(
            &sim,
            &custom_rules,
            owner,
            &tuning(true),
            &mut state,
            &mut routes
        )
        .is_empty()
    );
    // Now add a full ORE field and advance past FIELD_FRAMES (still < REORDER_FRAMES).
    for y in ORE.1 - 2..=ORE.1 + 2 {
        for x in ORE.0 - 2..=ORE.0 + 2 {
            place_tiberium_on_map(&mut sim, (x, y), ResourceType::Ore, 11);
        }
    }
    set_frame(&mut sim, 6_000 + IDLE_FRAMES + FIELD_FRAMES);
    let backed_off = sent(
        &sim,
        &custom_rules,
        owner,
        &tuning(true),
        &mut state,
        &mut routes,
    );
    assert!(
        backed_off.is_empty(),
        "best == None must apply REORDER_FRAMES backoff: {backed_off:?}"
    );
    set_frame(&mut sim, 6_000 + IDLE_FRAMES + super::REORDER_FRAMES);
    let after_backoff = sent(
        &sim,
        &custom_rules,
        owner,
        &tuning(true),
        &mut state,
        &mut routes,
    );
    assert_eq!(after_backoff.len(), 1, "{after_backoff:?}");
    assert!(near(after_backoff[0].1, ORE), "{after_backoff:?}");
}

#[test]
fn the_shared_survey_drops_an_exhausted_expansion_field() {
    let rules = rules();
    let (mut sim, owner) = arena(&rules, &[], &[GEMS], &[]);
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let scan = super::OreScan::default();
    let mut army = CommanderState::default().army;
    let mut view = view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    view.frame = 1_000;
    scan.survey(&sim, &rules, &view, &mut army);
    assert_eq!(army.ore, [GEMS]);

    let grid = sim.overlay_grid_mut_for_test().as_mut().unwrap();
    for y in GEMS.1 - 2..=GEMS.1 + 2 {
        for x in GEMS.0 - 2..=GEMS.0 + 2 {
            grid.set_overlay_data(x, y, 0);
        }
    }
    view.frame += FIELD_FRAMES - 1;
    let next = super::OreScan::default();
    next.survey(&sim, &rules, &view, &mut army);
    assert_eq!(army.ore, [GEMS]);
    assert_eq!(army.ore_frame, 1_000);
    assert!(next.0.get().is_none());
    view.frame += 1;
    next.survey(&sim, &rules, &view, &mut army);
    assert!(army.ore.is_empty());
    assert_eq!(army.ore_frame, view.frame);
}

#[test]
fn houses_share_clustered_ore_for_one_think() {
    let rules = rules();
    let (mut sim, owner) = arena(&rules, &[ORE], &[], &[]);
    harvester(
        &mut sim,
        &rules,
        PAD,
        MissionType::Harvest,
        MinerState::SearchOre,
        0,
    );
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let raw_ore = super::OreScan::default();
    let fields = raw_ore.read(&sim, &rules).fields.as_ptr();
    let mut routes = Routes::default();
    let mut groups = Vec::new();
    let mut log = Vec::new();
    set_frame(&mut sim, 1_000);
    let state = explored_state();
    let view = view::View::read(
        &sim,
        &rules,
        &profiles,
        owner,
        false,
        false)
    .unwrap();
    super::route(
        true,
        &sim,
        &rules,
        &view,
        &state.memory,
        &profiles,
        &mut routes,
        &raw_ore,
        &|_, _| false,
        &|_| false,
        &mut groups,
        &mut log,
    );
    assert_eq!(raw_ore.read(&sim, &rules).fields.as_ptr(), fields);
}

#[test]
fn why_spent_does_not_interrupt_drive_across_stray_ore_patch() {
    let rules = rules();
    let (mut sim, owner) = arena(&rules, &[ORE], &[GEMS], &[]);
    let stray = (24, 31);
    place_tiberium_on_map(&mut sim, stray, ResourceType::Ore, 1);
    let harv = harvester(
        &mut sim,
        &rules,
        (24, 32),
        MissionType::Harvest,
        MinerState::Harvest,
        10,
    );
    // Give the harvester an active nav_com to GEMS so it is mid-drive across
    // the stray 1-bale ore cell rather than working it.
    let mut effects = crate::sim::world::FrameEffects::default();
    sim.apply_house_order_groups(
        vec![vec![crate::sim::command::CommandEnvelope::new(
            owner,
            sim.session().tick(),
            Command::clicked_mission(harv, MissionType::Harvest, TargetKind::Cell(GEMS.0, GEMS.1)),
        )]],
        &rules,
        &mut effects,
    );
    set_frame(&mut sim, 3_000);
    let orders = sent(
        &sim,
        &rules,
        owner,
        &tuning(true),
        &mut explored_state(),
        &mut Routes::default(),
    );
    assert!(
        orders.is_empty(),
        "Why::Spent must not interrupt a miner already headed to GEMS: {orders:?}"
    );
}

#[test]
fn why_lost_matches_target_field_within_loss_cells() {
    let rules = rules();
    let (mut sim, owner) = arena(&rules, &[ORE], &[], &[]);
    // Long gem strip spanning x = 30..=44 at y = 31 (15 cells long): a miner
    // setting out from PAD targets the near end (30, 31), while losses at
    // (44, 31) are 14 cells away from (30, 31) (> LOSS_CELLS = 10) yet inside
    // the same field.
    for x in 30..=44 {
        place_tiberium_on_map(&mut sim, (x, 31), ResourceType::Gem, 11);
    }
    let on_way = harvester(
        &mut sim,
        &rules,
        PAD,
        MissionType::Harvest,
        MinerState::SearchOre,
        0,
    );
    let doomed_a = harvester(
        &mut sim,
        &rules,
        (44, 31),
        MissionType::Harvest,
        MinerState::Harvest,
        5,
    );
    let doomed_b = harvester(
        &mut sim,
        &rules,
        (44, 32),
        MissionType::Harvest,
        MinerState::Harvest,
        5,
    );
    set_frame(&mut sim, 9_000);
    let mut routes = Routes::default();
    let first = sent(
        &sim,
        &rules,
        owner,
        &tuning(true),
        &mut explored_state(),
        &mut routes,
    );
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].0, on_way);
    assert_eq!(first[0].1, (30, 31), "{first:?}");

    sim.despawn_entity_for_test(doomed_a);
    sim.despawn_entity_for_test(doomed_b);
    set_frame(&mut sim, 9_030);
    let rerouted = sent(
        &sim,
        &rules,
        owner,
        &tuning(true),
        &mut explored_state(),
        &mut routes,
    );
    assert_eq!(
        rerouted.iter().map(|&(id, _)| id).collect::<Vec<_>>(),
        [on_way],
        "Why::Lost must fire when losses hit the far end of the same target field: {rerouted:?}"
    );
    assert!(near(rerouted[0].1, ORE), "{rerouted:?}");
}

#[test]
fn a_pair_of_tanks_still_makes_a_field_unsafe_when_grouped() {
    let rules = rules();
    let (mut sim, owner) = arena(&rules, &[], &[GEMS], &[]);
    for x in [46, 31, 32] {
        sim.spawn_object("HTNK", "Americans", x, 32, 0, &rules)
            .unwrap();
    }
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let mut world = view::FrameWorldIndex::default();
    for grouped in [false, true] {
        world.rebuild(&sim, &rules, &profiles, grouped);
        let view =
            view::View::read_with_index(&sim, &rules, &profiles, owner, false, false, &world)
                .unwrap();
        let mut memory = view::Memory::default();
        view.remember(&mut memory);
        let threats = Threats::read(&view, &memory, &profiles, &[]);
        assert_eq!(threats.army.len(), 3);
        assert_eq!(threats.danger(&square(GEMS, 11, 50)), Some(Danger::Army));
    }
}

#[test]
fn a_mid_survey_load_keeps_the_same_commander_as_uninterrupted_play() {
    use crate::sim::snapshot::GameSnapshot;
    use crate::sim::vera_commander::run_vera_commanders;
    use crate::sim::world::FrameEffects;

    crate::test_fixture::on_game_stack(|| {
        let rules = rules();
        let (mut sim, owner) = arena(&rules, &[], &[GEMS], &[]);
        let think = |sim: &mut Simulation, frame| {
            set_frame(sim, frame);
            run_vera_commanders(sim, &rules, &mut FrameEffects::default());
            sim.houses()[&owner].vera_commander().unwrap().clone()
        };
        let first = think(&mut sim, 1);
        assert_eq!(first.army.ore_frame, 1);
        assert_eq!(first.army.ore, [GEMS]);
        set_frame(&mut sim, 10);
        let terrain = sim.resolved_terrain().unwrap().clone();
        let speed = sim.terrain_speed_config().clone();
        let bytes = GameSnapshot::save_validated(&sim, 1, 2, "survey", 0);
        let mut loaded = GameSnapshot::load(&bytes)
            .unwrap()
            .restore_checkpoint_map_for_test(&rules, rules.overlay_registry(), terrain, speed)
            .unwrap();
        for world in [&mut sim, &mut loaded] {
            let grid = world.overlay_grid_mut_for_test().as_mut().unwrap();
            for y in GEMS.1 - 2..=GEMS.1 + 2 {
                for x in GEMS.0 - 2..=GEMS.0 + 2 {
                    grid.set_overlay_data(x, y, 0);
                }
            }
        }
        for tick in [31, 61, 91] {
            let continuous = think(&mut sim, tick);
            let restored = think(&mut loaded, tick);
            assert_eq!(continuous.army.ore_frame, if tick == 91 { 91 } else { 1 });
            assert_eq!(continuous.army.ore.is_empty(), tick == 91);
            assert_eq!(restored, continuous, "at frame {tick}");
        }
    });
}

#[test]
fn loaded_miner_escapes_tanks_before_their_first_shot(){
    let rules=rules();
    let (mut sim,owner)=arena(&rules,&[ORE],&[GEMS],&[]);
    let id=harvester(&mut sim,&rules,GEMS,MissionType::Harvest,MinerState::Harvest,3);
    sim.spawn_object("HTNK","Americans",38,31,0,&rules).unwrap();
    let profiles=model::Profiles::new(sim.interner(),&rules);
    let mut options=tuning(true);
    options.next_gen=true;
    let commands=think_and_route(&sim,&rules,&profiles,&options,owner,&mut explored_state(),Dice::new(1),true,&mut Routes::default());
    assert!(commands.iter().flatten().any(|e|matches!(e.payload,Command::Move{entity_id,target_rx,..} if entity_id==id && target_rx<GEMS.0)),"{commands:?}");
}

#[test]
fn miner_can_take_a_partial_escape_step_inside_a_long_range_gun(){
    let rules=miner_rules(12);
    let (mut sim,owner)=arena(&rules,&[],&[GEMS],&[]);
    let id=harvester(&mut sim,&rules,GEMS,MissionType::Harvest,MinerState::Harvest,3);
    sim.spawn_object("HTNK","Americans",31,31,0,&rules).unwrap();
    let profiles=model::Profiles::new(sim.interner(),&rules);
    let mut world=view::FrameWorldIndex::default();
    world.rebuild(&sim,&rules,&profiles,false);
    let v=view::View::read_with_index(&sim,&rules,&profiles,owner,false,false,&world).unwrap();
    let u=v.unit(id).unwrap();
    let to=super::shelter(&sim, &rules, &v, &profiles, u, false, None).unwrap();
    assert!(to.0<u.cell.0);
}

#[test]
fn a_mobile_refinery_escapes_without_a_harvest_trip() {
    let rules = rules();
    let (mut sim, owner) = arena(&rules, &[ORE], &[GEMS], &[]);
    let id = sim
        .spawn_object("FIELD", "Russians", GEMS.0, GEMS.1, 0, &rules)
        .unwrap();
    sim.spawn_object("HTNK", "Americans", 38, 31, 0, &rules)
        .unwrap();
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let mut options = tuning(true);
    options.next_gen = true;
    let commands = think_and_route(
        &sim,
        &rules,
        &profiles,
        &options,
        owner,
        &mut explored_state(),
        Dice::new(1),
        true,
        &mut Routes::default(),
    );
    assert!(commands.iter().flatten().any(|e|matches!(e.payload,Command::Move{entity_id,target_rx,..} if entity_id==id && target_rx<GEMS.0)),"{commands:?}");
}

#[test]
fn packed_mines_ignore_sorties_but_still_dodge_sustained_air_or_ground_fire() {
    for (enemy, escape) in [("SORTIE", false), ("PATROL", true), ("ROAD", true)] {
        let r = rules();
        let (mut sim, owner) = arena(&r, &[ORE], &[GEMS], &[]);
        let id = sim
            .spawn_object("RIG", "Russians", GEMS.0, GEMS.1, 0, &r)
            .unwrap();
        sim.spawn_object(enemy, "Americans", 36, 31, 0, &r).unwrap();
        let profiles = model::Profiles::new(sim.interner(), &r);
        let mut options = tuning(true);
        options.next_gen = true;
        let orders = think_and_route(
            &sim,
            &r,
            &profiles,
            &options,
            owner,
            &mut explored_state(),
            Dice::new(1),
            true,
            &mut Routes::default(),
        );
        assert_eq!(
            orders.iter().flatten().any(|e| matches!(e.payload,
            Command::Move { entity_id, target_rx, .. } if entity_id == id && target_rx < GEMS.0)),
            escape,
            "{enemy} {orders:?}"
        );
    }
}

#[test]
fn a_bombing_pass_does_not_interrupt_mining_even_when_aimed_at_the_refinery() {
    let mut r = rules();
    r.set_buildup_control_for_test("PATCH", [0, 17, 3]);
    let (mut sim, owner) = arena(&r, &[], &[], &[]);
    let mine = sim
        .spawn_object("PATCH", "Russians", 29, 31, 0, &r)
        .unwrap();
    let other = sim.spawn_object("HARV", "Russians", 42, 31, 0, &r).unwrap();
    let plane = sim
        .spawn_object("SORTIE", "Americans", 35, 31, 0, &r)
        .unwrap();
    let profiles = model::Profiles::new(sim.interner(), &r);
    let mut options = tuning(true);
    options.next_gen = true;
    let packs = |sim: &Simulation| {
        think_and_route(
            sim,
            &r,
            &profiles,
            &options,
            owner,
            &mut explored_state(),
            Dice::new(1),
            true,
            &mut Routes::default(),
        )
        .iter()
        .flatten()
        .any(|e| {
            matches!(e.payload,
                Command::UndeployBuilding { entity_id } if entity_id == mine)
        })
    };
    assert!(!packs(&sim));
    for target_id in [other, mine] {
        assert!(sim.apply_command(
            "Americans",
            &Command::Attack {
                attacker_id: plane,
                target_id,
            },
            Some(&r)
        ));
        assert!(!packs(&sim));
    }
}

#[test]
fn a_deployed_miner_packs_to_escape_but_a_static_refinery_stays() {
    let mut r = rules();
    r.set_buildup_control_for_test("PATCH", [0, 17, 3]);
    let (mut sim, owner) = arena(&r, &[], &[], &[]);
    let id = sim
        .spawn_object("PATCH", "Russians", 29, 31, 0, &r)
        .unwrap();
    sim.spawn_object("HTNK", "Americans", 35, 31, 0, &r)
        .unwrap();
    let profiles = model::Profiles::new(sim.interner(), &r);
    let mut options = tuning(true);
    options.next_gen = true;
    let groups = think_and_route(
        &sim,
        &r,
        &profiles,
        &options,
        owner,
        &mut explored_state(),
        Dice::new(1),
        true,
        &mut Routes::default(),
    );
    let orders: Vec<_> = groups
        .into_iter()
        .filter(|g| {
            g.iter()
                .any(|e| matches!(e.payload, Command::UndeployBuilding { .. }))
        })
        .collect();
    assert_eq!(orders.len(), 1);
    assert!(matches!(orders[0][0].payload, Command::SetRally { rx, .. } if rx < 29));
    assert!(
        matches!(orders[0][1].payload, Command::UndeployBuilding { entity_id } if entity_id == id)
    );
    sim.apply_house_order_groups(orders, &r, &mut crate::sim::world::FrameEffects::default());
    assert_eq!(
        sim.entities().mission(id).unwrap().effective().known(),
        Some(MissionType::Selling)
    );
    let again = think_and_route(
        &sim,
        &r,
        &profiles,
        &options,
        owner,
        &mut explored_state(),
        Dice::new(1),
        true,
        &mut Routes::default(),
    );
    assert!(
        !again.iter().flatten().any(|order| match &order.payload {
            Command::SetRally { producer_ids, .. } => producer_ids.contains(&id),
            Command::UndeployBuilding { entity_id } => *entity_id == id,
            _ => false,
        }),
        "packing must preserve the first destination"
    );
    // Let the engine complete the trip without further commander orders.
    sim.houses_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .play_ai_profile(AiProfile::Original, &r, 0, 0);
    for _ in 0..180 {
        sim.advance_tick(&[], Some(&r), None, None, 33);
        if sim
            .entities()
            .values()
            .any(|u| sim.interner().resolve(u.type_ref()) == "RIG" && u.position.rx() < 28)
        {
            return;
        }
    }
    panic!("the packed miner did not escape");
}

#[test]
fn a_deployed_miner_checks_danger_at_the_building_before_choosing_an_exit() {
    let mut rules = rules();
    rules.set_buildup_control_for_test("PATCH", [0, 17, 3]);
    // The homeward edge is one cell west of the building. The eastern tank
    // threatens the building itself, the western one only reaches that edge.
    for (x, should_pack) in [(38, true), (19, false)] {
        let (mut sim, owner) = arena(&rules, &[], &[], &[]);
        let id = sim
            .spawn_object("PATCH", "Russians", 29, 31, 0, &rules)
            .unwrap();
        sim.spawn_object("HTNK", "Americans", x, 31, 0, &rules)
            .unwrap();
        let profiles = model::Profiles::new(sim.interner(), &rules);
        let mut options = tuning(true);
        options.next_gen = true;
        let groups = think_and_route(
            &sim,
            &rules,
            &profiles,
            &options,
            owner,
            &mut explored_state(),
            Dice::new(1),
            true,
            &mut Routes::default(),
        );
        let packing = groups.iter().flatten().any(|order| {
            matches!(order.payload, Command::UndeployBuilding { entity_id } if entity_id == id)
        });
        assert_eq!(packing, should_pack, "tank at {x}");
    }
}

#[test]
fn a_refinery_only_stands_its_ground_when_its_gun_can_win_safely() {
    let armed = "Primary=SiteGun\n";
    // Even outside firing range, a lone approaching vehicle should not
    // interrupt work. Losing the weapon, range or health changes the trade.
    for (site, defense, range, health, count, should_escape) in [
        ("RIG", armed, 5, 1000, 1, false),
        ("RIG", armed, 5, 200, 1, true),
        ("PATCH", armed, 5, 1000, 1, false),
        ("PATCH", armed, 5, 1000, 2, true),
        ("PATCH", armed, 5, 200, 1, true),
        ("PATCH", armed, 7, 1000, 1, true),
        ("PATCH", "Primary=SiteGun\nSecondary=LongGun\n", 7, 1000, 1, true),
        ("PATCH", "", 5, 1000, 1, true),
        ("PATCH", "Primary=Mortar\n", 5, 1000, 1, true),
        ("PATCH", "Primary=SiteGun\nCanPassiveAquire=no\n", 5, 1000, 1, true),
        ("PATCH", armed, 5, 80, 1, true),
        ("PATCH", "Primary=SiteGun\nAmmo=1\n", 5, 1000, 1, true),
        ("PATCH", "Primary=SiteGun\nAmmo=0\n", 5, 1000, 1, true),
        ("PATCH", "Primary=SiteGun\nInitialAmmo=0\n", 5, 1000, 1, true),
    ] {
        let mut rules = miner_site_rules(range, defense);
        rules.set_buildup_control_for_test("PATCH", [0, 17, 3]);
        let (mut sim, owner) = arena(&rules, &[], &[], &[]);
        let id = sim.spawn_object(site, "Russians", 29, 31, 0, &rules).unwrap();
        sim.entities_mut_for_test().health_mut_for_test(id).unwrap().set_for_test(health);
        for y in 31..31 + count {
            let x = if defense.contains("Mortar") { 32 } else { 36 };
            let enemy = sim.spawn_object("HTNK", "Americans", x, y, 0, &rules).unwrap();
            if health == 80 {
                sim.entities_mut_for_test().health_mut_for_test(enemy).unwrap().set_for_test(30);
            }
        }
        let profiles = model::Profiles::new(sim.interner(), &rules);
        let mut options = tuning(true);
        options.next_gen = true;
        let groups = think_and_route(
            &sim, &rules, &profiles, &options, owner, &mut explored_state(),
            Dice::new(1), true, &mut Routes::default(),
        );
        let escaping = groups.iter().flatten().any(|order| {
            matches!(order.payload, Command::UndeployBuilding { entity_id }
                | Command::Move { entity_id, .. } if entity_id == id)
        });
        assert_eq!(escaping, should_escape, "{site}, range {range}, hp {health}, count {count}, {defense}");
    }
}

#[test]
fn a_moving_miner_needs_opportunity_fire_to_defend_itself() {
    use crate::sim::components::NavTargetRef;
    for enabled in [true, false] {
        let defense = format!("Primary=SiteGun\nOpportunityFire={enabled}\n");
        let rules = miner_site_rules(5, &defense);
        let (mut sim, owner) = arena(&rules, &[], &[], &[]);
        let id = sim.spawn_object("RIG", "Russians", 30, 36, 0, &rules).unwrap();
        sim.spawn_object("HTNK", "Americans", 37, 36, 0, &rules).unwrap();
        sim.entities_mut_for_test().mission_mut_for_test(id).unwrap()
            .set_current_for_test(MissionId::from_known(MissionType::Move), 0);
        sim.entity_mut_for_test(id).unwrap().navigation
            .set_nav_com_for_test(Some(NavTargetRef::cell(8, 36)));
        let profiles = model::Profiles::new(sim.interner(), &rules);
        let v = view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
        let escape = super::refinery_escape(&sim, &rules, &v, &profiles, v.unit(id).unwrap());
        assert_eq!(escape.is_none(), enabled);
    }
}

#[test]
fn a_deployed_miner_keeps_working_when_water_blocks_every_exit() {
    let mut rules = rules();
    rules.set_buildup_control_for_test("PATCH", [0, 17, 3]);
    let (width, height) = rules.object("PATCH").unwrap().foundation.dimensions();
    let mut water = Vec::new();
    for x in 28..=29 + width {
        for y in 30..=31 + height {
            if x == 28 || x == 29 + width || y == 30 || y == 31 + height {
                water.push((x, y));
            }
        }
    }
    let (mut sim, owner) = arena(&rules, &[], &[], &water);
    let id = sim
        .spawn_object("PATCH", "Russians", 29, 31, 0, &rules)
        .unwrap();
    sim.spawn_object("HTNK", "Americans", 35, 31, 0, &rules)
        .unwrap();
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let mut options = tuning(true);
    options.next_gen = true;
    let groups = think_and_route(
        &sim,
        &rules,
        &profiles,
        &options,
        owner,
        &mut explored_state(),
        Dice::new(1),
        true,
        &mut Routes::default(),
    );
    assert!(!groups.iter().flatten().any(|order| match &order.payload {
        Command::SetRally { producer_ids, .. } => producer_ids.contains(&id),
        Command::UndeployBuilding { entity_id } => *entity_id == id,
        _ => false,
    }));
}

#[test]
fn a_mobile_refinery_keeps_a_local_escape_but_replaces_a_long_ore_trip() {
    use crate::sim::components::NavTargetRef;

    let rules = rules();
    let (mut sim, owner) = arena(&rules, &[(8, 36)], &[], &[]);
    let id = sim
        .spawn_object("FIELD", "Russians", 30, 36, 0, &rules)
        .unwrap();
    for x in [38, 7] {
        sim.spawn_object("HTNK", "Americans", x, 36, 0, &rules)
            .unwrap();
    }
    sim.entities_mut_for_test()
        .mission_mut_for_test(id)
        .unwrap()
        .set_current_for_test(MissionId::from_known(MissionType::Move), 0);
    let profiles = model::Profiles::new(sim.interner(), &rules);
    for (x, replace) in [(20, false), (8, true)] {
        sim.entity_mut_for_test(id)
            .unwrap()
            .navigation
            .set_nav_com_for_test(Some(NavTargetRef::cell(x, 36)));
        let v = view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
        let command = super::refinery_escape(&sim, &rules, &v, &profiles, v.unit(id).unwrap());
        assert_eq!(command.is_some(), replace, "destination {x}");
        if let Some(group) = command {
            assert!(
                matches!(group[0].payload, Command::Move { entity_id, target_rx, .. }
                if entity_id == id && (20..30).contains(&target_rx))
            );
        }
    }
}

#[test]
fn a_deployed_miner_respects_the_production_modules_rally_orders() {
    let mut r = rules();
    r.set_buildup_control_for_test("PATCH", [0, 17, 3]);
    let (mut sim, owner) = arena(&r, &[], &[], &[]);
    let id = sim
        .spawn_object("PATCH", "Russians", 29, 31, 0, &r)
        .unwrap();
    sim.spawn_object("HTNK", "Americans", 35, 31, 0, &r)
        .unwrap();
    let profiles = model::Profiles::new(sim.interner(), &r);
    let escapes = |sim: &Simulation| {
        let v = view::View::read(sim, &r, &profiles, owner, false, false).unwrap();
        super::refinery_escape(sim, &r, &v, &profiles, v.unit(id).unwrap()).is_some()
    };
    assert!(escapes(&sim));
    assert_eq!(
        sim.claim_for_test(
            "Russians",
            vera20k_wasm_ext_abi::DOMAIN_PRODUCTION as u8,
            &r
        ),
        vera20k_wasm_ext_abi::Status::Ok,
    );
    assert!(!escapes(&sim));
}

#[test]
fn imminent_enemy_sphere_splits_working_miners_with_one_real_ore_click() {
    use crate::sim::superweapon::SuperWeaponInstance;
    let rules = mineral_fixture(5, "",
        "[SuperWeaponTypes]\n0=ShiftGrid\n[ShiftGrid]\nType=ChronoSphere\nRechargeTime=1\nPreClick=yes");
    for (returning, converging) in [(false, false), (true, false), (false, true)] {
        let (mut sim, owner) = arena(&rules, if converging { &[ORE, (25,31)] } else { &[ORE] }, &[], &[]);
        let left = harvester(&mut sim, &rules, (19, 31), MissionType::Harvest,
            if returning { MinerState::ReturnToRefinery } else { MinerState::Harvest }, 2);
        let right = harvester(&mut sim, &rules, (21, 31), MissionType::Harvest, MinerState::Harvest, 2);
        if converging {
            for id in [left, right] {
                sim.entity_mut_for_test(id).unwrap().navigation.set_nav_com_for_test(Some(
                    crate::sim::components::NavTargetRef::cell(20, 31)));
            }
        }
        let options = BrainTuning { next_gen: true, turtle: false, ..tuning(true) };
        set_frame(&mut sim, 3000);
        assert!(sent(&sim, &rules, owner, &options, &mut explored_state(), &mut Routes::default()).is_empty());
        let other = sim.interner().get("Americans").unwrap();
        let id = sim.interner().get("ShiftGrid").unwrap();
        let mut sphere = SuperWeaponInstance::new(id, other, 0);
        sphere.set_is_active_for_test(true);
        sphere.set_is_ready_for_test(true);
        crate::sim::commander_bridge::fixtures::insert_super_weapon(&mut sim, other, id, sphere);
        let profiles = model::Profiles::new(sim.interner(), &rules);
        let groups = think_and_route(&sim, &rules, &profiles, &options, owner,
            &mut explored_state(), Dice::new(1), true, &mut Routes::default());
        let clicks: Vec<_> = groups.iter().flatten().filter_map(|e| match e.payload {
            Command::MegaMission { entity_id, mission: MissionType::Harvest,
                destination: Some(TargetKind::Cell(x, y)), .. } => Some((entity_id, (x, y))),
            _ => None,
        }).collect();
        assert_eq!(clicks.len(), 1, "expected one ore click, got {clicks:?}");
        let (mover, at) = clicks[0];
        assert_eq!(mover, if returning { right } else { left });
        assert!(super::live_ore(&sim, &rules, at));
        let other_x = if mover == left { 21 } else { 19 };
        assert!(at.0.abs_diff(other_x) > 2 || at.1.abs_diff(31) > 2);
        sim.apply_house_order_groups(groups, &rules, &mut crate::sim::world::FrameEffects::default());
        assert!(super::heading(&sim, mover, ORE).contains(&Some(at)));
        // The first truck has not moved yet. Its accepted destination
        // already resolves the cluster, so leave the second one alone.
        set_frame(&mut sim, 3030);
        assert!(sent(&sim, &rules, owner, &options, &mut explored_state(), &mut Routes::default()).is_empty());
    }
}

#[test]
fn a_shared_seam_keeps_its_safe_home_ore_in_the_trip_comparison() {
    let rules = rules();
    let far = (16, 51);
    let (mut sim, owner) = arena(&rules, &[ORE, (25, 31), (30, 31), far], &[], &[]);
    sim.spawn_object("GACNST", "Americans", 39, 31, 0, &rules)
        .unwrap();
    let id = harvester(
        &mut sim,
        &rules,
        PAD,
        MissionType::Harvest,
        MinerState::SearchOre,
        0,
    );
    let native = (20, 32);
    sim.entity_mut_for_test(id)
        .unwrap()
        .navigation
        .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::cell(
            native.0, native.1,
        )));
    let mut options = tuning(true);
    for adaptive in [false, true] {
        options.next_gen = adaptive;
        let mut routes = Routes::default();
        let orders = sent(
            &sim,
            &rules,
            owner,
            &options,
            &mut explored_state(),
            &mut routes,
        );
        let &at = routes.trips_for_test().get(&id).unwrap();
        assert!(
            near(at, if adaptive { ORE } else { far }),
            "{adaptive} {at:?} {orders:?}"
        );
        if adaptive {
            assert_eq!(at, native);
            assert!(orders.is_empty(), "keep the engine's safe destination");
        }
        assert!(super::distance_sq(at, (39, 31)) > super::DOORSTEP_CELLS.pow(2));
    }
}

#[test]
fn home_ore_does_not_borrow_richness_or_safety_from_the_far_side() {
    let rules = rules();
    let (sim, owner) = arena(&rules, &[], &[], &[]);
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let v = view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    let mut t = Threats::read(&v, &view::Memory::default(), &profiles, &[]);
    let local = field(&[((18, 31), 4, 25), ((20, 31), 4, 25), ((22, 31), 12, 50)]);
    t.bases.push((38, 31));
    assert_eq!(t.danger(&local), Some(Danger::Doorstep));
    let docks = &[(16, 31)];
    let safe = t.home_end(&local, docks).unwrap();
    assert_eq!((safe.bales, safe.value, safe.gem_bales), (8, 200, 0));
    assert!(t.home_end(&local, &[]).is_none());
    t.defenses.push(((20, 32), 5));
    assert!(t.home_end(&local, docks).is_none());
    t.defenses.clear();
    t.bases.push((33, 31));
    assert!(t.home_end(&local, docks).is_none());
}

#[test]
fn safe_home_end_competes_with_profitable_gems_and_does_not_keep_an_unsafe_heading() {
    let r = rules();
    for rich in [false, true] {
        let gems = [(16, 42)];
        let (mut sim, owner) = arena(
            &r,
            &[ORE, (25, 31), (30, 31)],
            if rich { &gems } else { &[] },
            &[],
        );
        sim.spawn_object("GACNST", "Americans", 39, 31, 0, &r)
            .unwrap();
        let id = harvester(
            &mut sim,
            &r,
            PAD,
            MissionType::Harvest,
            MinerState::SearchOre,
            0,
        );
        sim.entity_mut_for_test(id)
            .unwrap()
            .navigation
            .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::cell(28, 31)));
        let mut options = tuning(true);
        options.next_gen = true;
        let mut routes = Routes::default();
        let orders = sent(
            &sim,
            &r,
            owner,
            &options,
            &mut explored_state(),
            &mut routes,
        );
        let at = routes.trips_for_test()[&id];
        assert!(near(at, if rich { gems[0] } else { ORE }), "{rich} {at:?}");
        assert_eq!(orders, [(id, at)]);
    }
}

#[test]
fn a_lost_island_dock_reassigns_only_idle_capable_workers_once() {
    let rules = rules();
    let channel: Vec<_> = (0..SIZE).flat_map(|y| [(32, y), (33, y)]).collect();
    let (mut sim, owner) = arena(&rules, &[ORE], &[], &channel);
    let mut ids = Vec::new();
    for (i, name) in ["SHUTTLE", "HARV", "CMIN", "SHUTTLE", "SHUTTLE"].iter().enumerate() {
        let id = sim.spawn_object(name, "Russians", 42, 25 + i as u16, 0, &rules).unwrap();
        sim.entities_mut_for_test().mission_mut_for_test(id).unwrap()
            .set_current_for_test(MissionId::from_known(MissionType::Harvest), MinerState::ReturnToRefinery.cursor());
        hold(&mut sim, &rules, id, 20);
        ids.push(id);
    }
    // An active return keeps its destination. Two stranded workers must
    // not claim the same free dock in one pass.
    sim.entity_mut_for_test(ids[3]).unwrap().navigation.set_nav_com_for_test(
        Some(crate::sim::components::NavTargetRef::cell(45, 31)),
    );
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let mut options = tuning(true);
    options.next_gen = true;
    let mut state = explored_state();
    let mut routes = Routes::default();
    let mut step = |sim: &mut Simulation, frame| {
        set_frame(sim, frame);
        think_and_route(sim, &rules, &profiles, &options, owner, &mut state, Dice::new(1), true, &mut routes)
            .into_iter().flatten().filter_map(|e| match e.payload {
                Command::MegaMission { entity_id, mission: MissionType::Enter,
                    destination: Some(TargetKind::Entity(_)), .. } => Some(entity_id),
                _ => None,
            }).collect::<Vec<_>>()
    };
    assert!(step(&mut sim, 30).is_empty());
    assert_eq!(step(&mut sim, 150), [ids[0]]);
    assert_eq!(step(&mut sim, 180), [ids[4]]);
    assert!(step(&mut sim, 210).is_empty());
}

#[test]
fn an_empty_teleporter_can_start_a_new_trip_from_a_remote_dock() {
    let rules = rules();
    let channel: Vec<_> = (0..SIZE).flat_map(|y| [(32, y), (33, y)]).collect();
    let (mut sim, owner) = arena(&rules, &[ORE], &[], &channel);
    let id = sim.spawn_object("SHUTTLE", "Russians", 42, 25, 0, &rules).unwrap();
    sim.entities_mut_for_test().mission_mut_for_test(id).unwrap()
        .set_current_for_test(MissionId::from_known(MissionType::Harvest), MinerState::SearchOre.cursor());
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let mut options = tuning(true);
    options.next_gen = true;
    let groups = think_and_route(&sim, &rules, &profiles, &options, owner, &mut explored_state(),
        Dice::new(1), true, &mut Routes::default());
    assert!(groups.iter().flatten().any(|e| matches!(e.payload, Command::MegaMission {
        entity_id, mission: MissionType::Enter, destination: Some(TargetKind::Entity(_)), ..
    } if entity_id == id)), "{groups:?}");
}

#[test]
fn active_ground_workers_reprice_a_trip_without_repeating_orders() {
    let rules = rules();
    let (mut sim, owner) = arena(&rules, &[ORE], &[], &[]);
    let id = harvester(&mut sim, &rules, PAD, MissionType::Harvest, MinerState::SearchOre, 0);
    let mut options = tuning(true);
    options.next_gen = true;
    let mut routes = Routes::default();
    let mut state = explored_state();
    set_frame(&mut sim, 3000);
    let first = sent(&sim, &rules, owner, &options, &mut state, &mut routes);
    assert!(near(first[0].1, ORE));
    for y in GEMS.1 - 2..=GEMS.1 + 2 {
        for x in GEMS.0 - 2..=GEMS.0 + 2 {
            place_tiberium_on_map(&mut sim, (x, y), ResourceType::Gem, 11);
        }
    }
    sim.entity_mut_for_test(id).unwrap().navigation.set_nav_com_for_test(
        Some(crate::sim::components::NavTargetRef::cell(ORE.0, ORE.1)),
    );
    set_frame(&mut sim, 3030);
    assert!(sent(&sim, &rules, owner, &options, &mut state, &mut routes).is_empty());
    set_frame(&mut sim, 3450);
    let change = sent(&sim, &rules, owner, &options, &mut state, &mut routes);
    assert_eq!(change.len(), 1);
    assert!(near(change[0].1, GEMS));
    set_frame(&mut sim, 3480);
    assert!(sent(&sim, &rules, owner, &options, &mut state, &mut routes).is_empty());
}

#[test]
fn a_richer_remote_dock_does_not_interrupt_a_productive_partial_load() {
    let rules = rules();
    let channel: Vec<_> = (0..SIZE).flat_map(|y| [(32, y), (33, y)]).collect();
    for load in [0, 12, 19] {
        let (mut sim, owner) = arena(&rules, &[(42, 25), (43, 25)], &[ORE, (21, 31)], &channel);
        let id = sim.spawn_object("SHUTTLE", "Russians", 42, 25, 0, &rules).unwrap();
        sim.entities_mut_for_test().mission_mut_for_test(id).unwrap()
            .set_current_for_test(MissionId::from_known(MissionType::Harvest), MinerState::Harvest.cursor());
        hold(&mut sim, &rules, id, load);
        let profiles = model::Profiles::new(sim.interner(), &rules);
        let mut options = tuning(true);
        options.next_gen = true;
        set_frame(&mut sim, 3000);
        let groups = think_and_route(&sim, &rules, &profiles, &options, owner, &mut explored_state(),
            Dice::new(1), true, &mut Routes::default());
        let docks = groups.iter().flatten().any(|e| matches!(e.payload, Command::MegaMission {
            entity_id, mission: MissionType::Enter, ..
        } if entity_id == id));
        assert_eq!(docks, load == 0, "{load} {groups:?}");
    }
}
