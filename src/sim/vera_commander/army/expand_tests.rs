//! Going for the shore (`ExpandBases=`, `ShoreCheck=`): a second MCV, never
//! the Construction Yard packed up.

use super::{coastal_mcv_site, land_way_can_open, reach_at, wants_expansion_mcv};
use crate::map::resolved_terrain::zone_class;
use crate::rules::locomotor_type::MovementZone;
use crate::rules::ruleset::RuleSet;
use crate::rules::vera_ai::{AiProfile, BrainTuning};
use crate::sim::arena_fixture::{clear_ground_ini, flood, rival_arena_with_size};
use crate::sim::bridge_state::{BridgeEndpointRecord, BridgeRuntimeState};
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::commander_state::Remembered;
use crate::sim::house_state::HouseDifficulty;
use crate::sim::intern::InternedId;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::vera_commander::model::{Kind, Profiles};
use crate::sim::vera_commander::view::View;
use crate::sim::vera_commander::{CommanderState, Dice, think};
use crate::sim::world::{FrameEffects, Simulation, TickLane};

const SIZE: u16 = 64;
/// Its yard, and the enemy's base.
const YARD: (u16, u16) = (12, 30);
const ENEMY: (u16, u16) = (52, 40);

/// What parts the arena's land.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Split {
    /// A wall across the land north of a sea both sides share.
    Wall,
    /// A channel of that sea across the land.
    Channel,
    /// A channel across the whole map, a lake on its side and the enemy's
    /// own sea on the other.
    Lake,
    /// Two channels of that sea across the land, an island between them.
    Island,
}

fn rules() -> RuleSet {
    expansion_rules("", "")
}

fn expansion_rules(factory: &str, vehicle: &str) -> RuleSet {
    arena_rules(factory, vehicle, "")
}

fn arena_rules(factory: &str, vehicle: &str, resources: &str) -> RuleSet {
    RuleSet::from_ini(&clear_ground_ini(&format!(
        "[General]\nShipyard=NAYARD\nBaseUnit=SMCV\nAINavalYardAdjacency=10\n\
         [AI]\nBuildConst=NACNST\nBuildRefinery=NAREFN\nBuildWeapons=NAWEAP\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [Water]\nFloat=100%\n\
         [BuildingTypes]\n0=NACNST\n1=NAYARD\n2=NAREFN\n3=NAWEAP\n\
         [VehicleTypes]\n0=SMCV\n1=HARV\n2=FERRY\n[FERRY]\nStrength=300\nCost=900\nSpeed=7\nOwner=Russians\nNaval=yes\nPassengers=12\nSizeLimit=6\nMovementZone=Amphibious\nSpeedType=Hover\n\
         [NACNST]\nStrength=1000\nCost=2500\nSight=8\nOwner=Americans,Russians\nConstructionYard=yes\nFactory=BuildingType\nUndeploysInto=SMCV\nTechLevel=1\n\
         [NAYARD]\nStrength=1500\nCost=1000\nOwner=Americans,Russians\nPrerequisite=NACNST\nNaval=yes\nWaterBound=yes\nFactory=UnitType\nAIBuildThis=yes\nTechLevel=1\n\
         [NAREFN]\nStrength=1000\nCost=2000\nOwner=Americans,Russians\nPrerequisite=NACNST\nRefinery=yes\nAIBuildThis=yes\nTechLevel=1\n\
         [NAWEAP]\n{factory}Strength=1000\nCost=2000\nOwner=Americans,Russians\nPrerequisite=NACNST\nFactory=UnitType\nAIBuildThis=yes\nTechLevel=1\n\
         [SMCV]\n{vehicle}Strength=1000\nCost=3000\nSpeed=4\nOwner=Americans,Russians\nDeploysInto=NACNST\nTechLevel=1\n\
         [HARV]\nStrength=1000\nCost=1400\nSpeed=4\nOwner=Americans,Russians\nHarvester=yes\nTechLevel=1\n{resources}",
    )))
    .unwrap()
}

/// A 64-cell arena split as `split` says, the Russians' VERA AI base (a
/// yard, a refinery, a war factory and a harvester, little money) west of
/// the split and the enemy's yard east of it; its yard's and the enemy
/// yard's ids.
fn arena(rules: &RuleSet, split: Split) -> (Simulation, InternedId, u64, u64) {
    let mut sim = rival_arena_with_size(rules, 7, SIZE);
    let channel = |x: u16| (30..34).contains(&x);
    let water: Vec<(u16, u16)> = (0..SIZE)
        .flat_map(|y| (0..SIZE).map(move |x| (x, y)))
        .filter(|&(x, y)| match split {
            Split::Wall => y >= 52,
            Split::Channel => y >= 52 || channel(x),
            Split::Island => y >= 52 || channel(x) || (40..44).contains(&x),
            Split::Lake => {
                channel(x)
                    || ((4..10).contains(&x) && (44..54).contains(&y))
                    || (x >= 44 && y >= 52)
            }
        })
        .collect();
    flood(&mut sim, rules, SIZE, water);
    if split == Split::Wall {
        let mut terrain = sim.resolved_terrain().unwrap().clone();
        for y in 0..52 {
            for x in 30..34 {
                terrain.cell_mut_for_test(x, y).unwrap().zone_type = zone_class::WALL;
            }
        }
        sim.install_resolved_terrain_for_new_map(terrain);
        assert!(sim.rebuild_dynamic_navigation(rules));
        let zone = |movement, x| {
            sim.zone_grid().unwrap().map_for(movement).unwrap().zone_at(
                x,
                30,
                MovementLayer::Ground,
            )
        };
        assert_ne!(
            zone(MovementZone::Normal, 20),
            zone(MovementZone::Normal, 40),
            "the wall parts the land"
        );
        assert_eq!(
            zone(MovementZone::Destroyer, 20),
            zone(MovementZone::Destroyer, 40),
            "for those that do not break walls"
        );
    }
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    sim.session_mut_for_test().set_binary_frame_for_test(6_000);
    let owner = sim.interner().get("Russians").unwrap();
    {
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_country_for_test(Some(owner));
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Vera, rules, 0, 0);
        house.set_base_center_for_test(Some(YARD));
    }
    let yard = sim
        .spawn_object("NACNST", "Russians", YARD.0, YARD.1, 0, rules)
        .unwrap();
    sim.spawn_object("NAREFN", "Russians", 8, 24, 0, rules)
        .unwrap();
    sim.spawn_object("NAWEAP", "Russians", 16, 24, 0, rules)
        .unwrap();
    sim.spawn_object("HARV", "Russians", 10, 36, 0, rules)
        .unwrap();
    let enemy = sim
        .spawn_object("NACNST", "Americans", ENEMY.0, ENEMY.1, 0, rules)
        .unwrap();
    (sim, owner, yard, enemy)
}

/// A think's state: the enemy's yard remembered, its land army cut off
/// from it (as the 900-frame reach check found).
fn cut_off_state(sim: &Simulation, enemy: u64) -> CommanderState {
    let americans = sim.interner().get("Americans").unwrap();
    let mut state = CommanderState::default();
    state.memory.objects.insert(
        enemy,
        Remembered {
            owner: americans,
            type_id: sim.entities().get(enemy).unwrap().type_ref(),
            cell: ENEMY,
            hp: 1000,
            seen: 1,
            building: true,
            lost: false,
            cargo: Vec::new(),
        },
    );
    state.army.land_reach = Some(false);
    state.army.naval_reach = Some(false);
    state.army.reach_frame = sim.session().binary_frame();
    state.army.reach_cell = ENEMY;
    state
}

/// The bridge state with the bridges between each pair of `ends` broken.
fn broken_bridges(sim: &Simulation, ends: &[((u16, u16), (u16, u16))]) -> BridgeRuntimeState {
    let mut bridges =
        BridgeRuntimeState::from_resolved_terrain(sim.resolved_terrain().unwrap(), true, 1000);
    bridges.test_set_endpoint_records(
        ends.iter()
            .map(|&(endpoint_a, endpoint_b)| BridgeEndpointRecord {
                endpoint_a,
                endpoint_b,
                active: false,
                bridge_kind: Default::default(),
            })
            .collect(),
    );
    bridges
}

fn tuning(check: bool) -> BrainTuning {
    BrainTuning {
        expand_bases: true,
        shore_check: check,
        ..BrainTuning::default()
    }
}

/// The orders a think of `owner`'s commander at `frame` gives.
fn orders(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    check: bool,
    state: &mut CommanderState,
    frame: u32,
) -> Vec<Command> {
    sim.session_mut_for_test().set_binary_frame_for_test(frame);
    state.army.reach_frame = frame;
    let profiles = Profiles::new(sim.interner(), rules);
    think(
        sim,
        rules,
        &profiles,
        &tuning(check),
        owner,
        state,
        Dice::new(1),
        true,
    )
    .into_iter()
    .flatten()
    .map(|envelope| envelope.payload)
    .collect()
}

/// Whether `owner`'s commander, cut off from the enemy as `state` says, wants
/// a second MCV for the shore (its one yard, war factory and refinery stand,
/// no naval yard, no MCV).
fn wants_shore_mcv(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    check: bool,
    state: &CommanderState,
) -> bool {
    let profiles = Profiles::new(sim.interner(), rules);
    let view = View::read(sim, rules, &profiles, owner, false, false).unwrap();
    assert!(!view.own.iter().any(|object| object.kind == Kind::Mcv));
    wants_expansion_mcv(
        sim,
        &view,
        &state.memory,
        rules,
        &state.army,
        state.army.land_reach.unwrap_or(true),
        0,
        1,
        1,
        false,
        false,
        0,
        0,
        &tuning(check),
    )
}

/// The commander requests another MCV when cut off by water. The same
/// pack-up order fails for the computer house and works under human control.
#[test]
fn a_computer_houses_yard_never_packs_up_for_the_shore() {
    use crate::sim::scenario_session::ScenarioGameMode;
    let mut rules = rules();
    // The yard needs a buildup animation to pack up.
    rules.set_buildup_control_for_test("NACNST", [0, 17, 3]);
    let (mut sim, owner, yard, enemy) = arena(&rules, Split::Channel);
    let mode = ScenarioGameMode::Skirmish;
    sim.install_session_admission(mode, None, mode.stock_rule_policy(None));
    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .mcv_redeploy = true;
    sim.run_commanders_idle_for_test();
    assert!(
        !sim.owner_is_human(owner),
        "a VERA AI seat is a computer house"
    );
    for check in [false, true] {
        let mut state = cut_off_state(&sim, enemy);
        for frame in [6_000, 6_030, 9_000] {
            assert!(
                !orders(&mut sim, &rules, owner, check, &mut state, frame)
                    .iter()
                    .any(|command| matches!(command, Command::UndeployBuilding { .. })),
                "ShoreCheck={check}: no pack-up order at {frame}"
            );
        }
        assert!(
            wants_shore_mcv(&sim, &rules, owner, check, &state),
            "ShoreCheck={check}: an MCV goes for the shore instead"
        );
    }
    let run = |sim: &mut Simulation, frames: u32| {
        for _ in 0..frames {
            sim.advance_app_frame(
                &[],
                &rules,
                67,
                TickLane::Ordinary,
                &mut FrameEffects::default(),
            )
            .unwrap();
        }
    };
    // Its yard built up, then the order as its commander gives orders.
    run(&mut sim, 60);
    let pack = |sim: &mut Simulation| {
        let tick = sim.session().tick();
        sim.apply_house_order_groups(
            vec![vec![CommandEnvelope::new(
                owner,
                tick,
                Command::UndeployBuilding { entity_id: yard },
            )]],
            &rules,
            &mut FrameEffects::default(),
        );
    };
    let mut human = sim.clone();
    pack(&mut sim);
    run(&mut sim, 300);
    assert!(
        sim.entities().get(yard).is_some(),
        "the computer's yard did not take the order"
    );
    // The same house played by a human: the same order packs the yard up.
    human
        .houses_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .set_is_human_for_test(true);
    assert!(human.owner_is_human(owner));
    pack(&mut human);
    run(&mut human, 300);
    assert!(
        human.entities().get(yard).is_none(),
        "a human's yard packs up on the same order"
    );
}

/// Older saves may still record the last rejected pack-up attempt.
#[test]
fn a_saved_yard_order_does_not_prevent_coastal_expansion() {
    let rules = rules();
    let (mut sim, owner, yard, enemy) = arena(&rules, Split::Channel);
    let mut state = cut_off_state(&sim, enemy);
    state.army.orders.insert(
        yard,
        crate::sim::commander_state::LastOrder {
            kind: 9,
            target: yard,
            frame: 5999,
        },
    );
    let json = serde_json::to_string(&state).unwrap();
    let mut loaded: CommanderState = serde_json::from_str(&json).unwrap();
    assert_eq!(loaded, state);
    let issued = orders(&mut sim, &rules, owner, true, &mut loaded, 6000);
    assert!(
        !issued
            .iter()
            .any(|cmd| matches!(cmd, Command::UndeployBuilding { .. }))
    );
    assert!(wants_shore_mcv(&sim, &rules, owner, true, &loaded));
}

/// Only walls part the land: the army can break through, so no MCV goes for
/// the shore; without the check one does.
#[test]
fn a_house_cut_off_only_by_a_wall_sends_no_mcv_to_the_shore() {
    let rules = rules();
    let (sim, owner, _, enemy) = arena(&rules, Split::Wall);
    let state = cut_off_state(&sim, enemy);
    assert!(
        wants_shore_mcv(&sim, &rules, owner, false, &state),
        "ShoreCheck=no: an MCV goes for the shore"
    );
    assert!(
        !wants_shore_mcv(&sim, &rules, owner, true, &state),
        "a wall can be broken: no MCV for the shore"
    );
}

/// The only water on its side reaches nowhere near the enemy: no shore site
/// is worth an MCV.
#[test]
fn no_mcv_goes_to_water_that_does_not_reach_the_enemy() {
    let rules = rules();
    let (sim, owner, _, enemy) = arena(&rules, Split::Lake);
    let state = cut_off_state(&sim, enemy);
    assert!(
        wants_shore_mcv(&sim, &rules, owner, false, &state),
        "ShoreCheck=no: any water does"
    );
    assert!(
        !wants_shore_mcv(&sim, &rules, owner, true, &state),
        "the lake and the channel lead nowhere near the enemy"
    );
    let profiles = Profiles::new(sim.interner(), &rules);
    let owner_view = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    let yard_ty = rules.object("NACNST").unwrap();
    let site = |only| {
        coastal_mcv_site(
            &sim,
            &owner_view,
            &rules,
            reach_at(&sim, MovementZone::Normal, YARD),
            None,
            yard_ty,
            YARD,
            45,
            Some(ENEMY),
            only,
        )
    };
    assert!(site(false).is_some(), "a shore site by any water");
    assert_eq!(site(true), None, "none by water that reaches the enemy");
}

/// Engineers can open a broken bridge only from a reachable hut.
#[test]
fn a_way_by_land_can_open_through_walls_and_across_bridges_a_hut_can_mend() {
    let rules = rules();
    let view_of = |sim: &Simulation, owner| {
        let profiles = Profiles::new(sim.interner(), &rules);
        View::read(sim, &rules, &profiles, owner, false, false).unwrap()
    };
    let (sim, owner, _, _) = arena(&rules, Split::Wall);
    assert!(
        land_way_can_open(&sim, &view_of(&sim, owner), YARD, ENEMY),
        "through the wall"
    );
    let (mut sim, owner, _, _) = arena(&rules, Split::Channel);
    let view = view_of(&sim, owner);
    assert!(
        !land_way_can_open(&sim, &view, YARD, ENEMY),
        "water parts the land"
    );
    // A broken bridge across the channel.
    let (west, east) = ((28, 20), (35, 20));
    *sim.bridge_state_mut_for_test() = Some(broken_bridges(&sim, &[(west, east)]));
    assert!(!land_way_can_open(&sim, &view, YARD, ENEMY));
    let mut with_hut = view_of(&sim, owner);
    with_hut.huts.push((999, (26, 23)));
    assert!(
        land_way_can_open(&sim, &with_hut, YARD, ENEMY),
        "a hut it saw by its end on its side mends it"
    );
    let mut far_bank = view_of(&sim, owner);
    far_bank.huts.push((999, (37, 23)));
    assert!(
        !land_way_can_open(&sim, &far_bank, YARD, ENEMY),
        "a hut only on the far bank: its engineers cannot walk there"
    );
    let mut far_hut = view_of(&sim, owner);
    far_hut.huts.push((999, (20, 50)));
    assert!(
        !land_way_can_open(&sim, &far_hut, YARD, ENEMY),
        "a hut far from both ends is another bridge's"
    );
}

/// Two broken bridges in a row, from its land to an island and on to the
/// enemy's: the second one's hut stands on the island, where its engineers
/// walk once the first one is mended by the hut on its own side; without
/// that hut the island's hut is out of reach and the way stays shut.
#[test]
fn a_way_by_land_opens_across_bridges_mended_one_after_another() {
    let rules = rules();
    let (mut sim, owner, _, _) = arena(&rules, Split::Island);
    *sim.bridge_state_mut_for_test() = Some(broken_bridges(
        &sim,
        &[((28, 20), (35, 20)), ((38, 20), (45, 20))],
    ));
    let profiles = Profiles::new(sim.interner(), &rules);
    let view = || View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    let mut island_hut = view();
    island_hut.huts.push((998, (38, 24)));
    assert!(
        !land_way_can_open(&sim, &island_hut, YARD, ENEMY),
        "the island's hut alone: its engineers cannot get there"
    );
    let mut home_hut = view();
    home_hut.huts.push((999, (20, 24)));
    assert!(
        !land_way_can_open(&sim, &home_hut, YARD, ENEMY),
        "its own side's hut mends the first only"
    );
    let mut both = view();
    both.huts.push((998, (38, 24)));
    both.huts.push((999, (20, 24)));
    assert!(
        land_way_can_open(&sim, &both, YARD, ENEMY),
        "its own side's hut mends the first, then the island's the second"
    );
}

/// The commander knows there is no repair hut even with both banks in
/// shroud: an MCV goes for the shore.
#[test]
fn an_mcv_goes_for_the_shore_by_a_broken_bridge_without_a_hut() {
    let rules = rules();
    let (mut sim, owner, _, enemy) = arena(&rules, Split::Channel);
    let (west, east) = ((28, 20), (35, 20));
    *sim.bridge_state_mut_for_test() = Some(broken_bridges(&sim, &[(west, east)]));
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(SIZE, SIZE);
    let state = cut_off_state(&sim, enemy);
    assert!(wants_shore_mcv(&sim, &rules, owner, true, &state));
}

#[test]
fn an_idle_ore_mcv_retries_the_last_cells_but_a_moving_one_keeps_its_order() {
    use super::{ArmyState, Orders};
    use crate::rules::mission_data::MissionType;
    let owner = crate::sim::intern::StringInterner::new().intern("Russians");
    let mut mcv = super::super::tests::engineer_at(1, (20, 20));
    mcv.kind = Kind::Mcv;
    let goal = (26, 20);
    let mut state = ArmyState::default();
    Orders::new(owner, 1, 1).move_to_exact(&mut state, &mcv, goal);
    for (frame, x, mission, count) in [
        (2, 23, MissionType::Move, 0),
        (3, 23, MissionType::Guard, 1),
        (4, 25, MissionType::Guard, 1),
        (5, 26, MissionType::Guard, 0),
    ] {
        mcv.cell = (x, 20);
        mcv.mission = Some(mission);
        let mut turn = Orders::new(owner, frame.into(), frame);
        turn.move_to_exact(&mut state, &mcv, goal);
        assert_eq!(turn.groups().len(), count);
        if count > 0 {
            assert!(matches!(
                turn.groups()[0][0].payload,
                Command::Move { entity_id: 1, target_rx: 26, target_ry: 20 }
            ));
        }
    }
}

#[test]
fn ore_yard_needs_room_for_a_second_foundation() {
    let rules = RuleSet::from_ini_with_fixed_art_for_test(&clear_ground_ini(&format!(
        "[BuildingTypes]\n0=NACNST\n1=NAREFN\n[Water]\nFloat=100%\n\
         [NACNST]\nBaseNormal=yes\nStrength=1000\nConstructionYard=yes\nFactory=BuildingType\n\
         [NAREFN]\nAdjacent=2\nStrength=1000\nRefinery=yes\n{}",
        crate::sim::tiberium::test_support::tiberium_rules_text()
    )), &crate::rules::ini_parser::IniFile::from_str("[NACNST]\nFoundation=3x3\n[NAREFN]\nFoundation=3x3\n")).unwrap();
    let yard = rules.object("NACNST").unwrap();
    let refinery = rules.object("NAREFN").unwrap();
    let (w,h) = yard.foundation.dimensions();
    let (rw,rh) = refinery.foundation.dimensions();
    assert_eq!((w,h,rw,rh), (3,3,3,3));
    for gap in [0, 1] {
        let mut sim = rival_arena_with_size(&rules, 17, SIZE);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.interner().get("Russians").unwrap();
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Adaptive, &rules, 0, 0);
        flood(&mut sim, &rules, SIZE, (20..40).flat_map(|x| (20..40).map(move |y| (x,y)))
            .filter(|&(x,y)| x < 29 || y < 29 || x >= 29+w as u16+rw as u16+gap || y >= 29+h.max(rh) as u16));
        let site = |other| super::yard_site(&sim, &rules, None, None, yard, (30,30), 0..=0, other, |_|true);
        assert!(site(None).is_some());
        assert_eq!(site(Some(refinery)).is_some(), gap == 1);
        assert_eq!(super::yard_site(&sim,&rules,None,None,yard,(30,29),1..=1,None,
            |at| at==(30,30)),Some((30,30)));
        if gap == 1 {
            sim.spawn_object("NACNST","Russians",29,29,0,&rules).unwrap();
            crate::sim::commander_bridge::fixtures::place_ore(&mut sim, [(29+w as u16,29)]);
            assert!(crate::sim::commander_bridge::refinery_field_best_value(
                &sim, &rules, owner, refinery, 0).is_some());
        }
    }
}

/// `ShoreCheck=`: an isolated pond that happens to be the nearest water to
/// the enemy (15..32 cells away, outside `ENEMY_WATER_CELLS`) must still be
/// rejected by `coastal_mcv_site(..., enemy_water_only = true)`.
#[test]
fn coastal_mcv_site_rejects_a_distant_pond_nearest_the_enemy() {
    let rules = rules();
    let mut sim = rival_arena_with_size(&rules, 19, SIZE);
    // A single pond centered around (30, 40): ~22 cells from ENEMY (52, 40),
    // inside `nearby_floating_cell`'s 32-cell cap but outside `ENEMY_WATER_CELLS` (14).
    flood(
        &mut sim,
        &rules,
        SIZE,
        (36..44).flat_map(|y| (24..34).map(move |x| (x, y))),
    );
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    {
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_country_for_test(Some(owner));
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Adaptive, &rules, 0, 0);
        house.set_base_center_for_test(Some(YARD));
    }
    sim.spawn_object("NACNST", "Russians", YARD.0, YARD.1, 0, &rules)
        .unwrap();
    let profiles = Profiles::new(sim.interner(), &rules);
    let view = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    let yard_ty = rules.object("NACNST").unwrap();
    let reach = reach_at(&sim, MovementZone::Normal, YARD);
    assert!(
        coastal_mcv_site(
            &sim,
            &view,
            &rules,
            reach,
            None,
            yard_ty,
            YARD,
            35,
            Some(ENEMY),
            false,
        )
        .is_some(),
        "without enemy_water_only the distant pond is accepted"
    );
    assert_eq!(
        coastal_mcv_site(
            &sim,
            &view,
            &rules,
            reach,
            None,
            yard_ty,
            YARD,
            35,
            Some(ENEMY),
            true,
        ),
        None,
        "with enemy_water_only a pond 18+ cells from enemy must be rejected"
    );
}

/// `ExpandEarly=`'s gate: past frame 7200 with its first refineries, a war
/// factory and an army worth 3000, no raid on its base in the last 1200
/// frames, not defending.
#[test]
fn early_expansion_waits_for_its_economy_core_an_army_and_quiet() {
    use super::{EARLY_EXPAND_ARMY, EARLY_EXPAND_FRAME, EARLY_EXPAND_RAID_FRAMES, early_expansion};
    let ready = |frame, refineries, factories, army, raid, defending| {
        early_expansion(frame, refineries, 2, factories, army, raid, defending)
    };
    let (f, a) = (EARLY_EXPAND_FRAME, EARLY_EXPAND_ARMY);
    assert!(ready(f, 2, 1, a, None, false));
    assert!(!ready(f - 1, 2, 1, a, None, false), "too early");
    assert!(!ready(f, 1, 1, a, None, false), "one refinery");
    assert!(!ready(f, 2, 0, a, None, false), "no war factory");
    assert!(!ready(f, 2, 1, a - 1, None, false), "army too small");
    assert!(!ready(f, 2, 1, a, None, true), "defending");
    let raid = f + 100;
    let after = raid + EARLY_EXPAND_RAID_FRAMES;
    assert!(!ready(after - 1, 2, 1, a, Some(raid), false), "raid lately");
    assert!(ready(after, 2, 1, a, Some(raid), false), "raid long ago");
}

#[test]
fn ferry_loading_checks_exact_size_and_passenger_filters() {
    use crate::sim::vera_commander::army::island_ore;
    for (extra, expected) in [
        ("SizeLimit=2.25\nPassengers=6", false),
        ("SizeLimit=3\nPassengers=1\nPassengers.BySize=no", true),
        ("SizeLimit=3\nPassengers=6\nPassengers.Disallowed=SMCV", false),
    ] {
        let ini = clear_ground_ini(&format!(
            "[VehicleTypes]\n0=SMCV\n1=FERRY\n[SMCV]\nStrength=1000\nSize=2.4\n\
             [FERRY]\nStrength=300\nSpeed=7\nNaval=yes\nMovementZone=Amphibious\nSpeedType=Hover\n{extra}\n"
        ));
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = RuleSet::from_ini_with_fixed_art_for_test(
            &ini, &crate::rules::ini_parser::IniFile::empty(),
        ).unwrap();
        assert!(rules.ares_form());
        let mut interner = crate::sim::intern::StringInterner::new();
        let id = interner.intern("FERRY");
        interner.intern("SMCV");
        let profiles = Profiles::new(&interner, &rules);
        let ship = rules.object("FERRY").unwrap();
        let mcv = rules.object("SMCV").unwrap();
        assert_eq!(island_ore::carries(&rules, profiles.get(id).unwrap(), ship, mcv), expected, "{extra}");
    }
}

#[test]
fn island_ore_needs_a_landing_craft_only_across_a_channel() {
    use crate::rules::terrain_rules::LandType;
    use crate::sim::vera_commander::army::island_ore;
    for split in [Split::Channel, Split::Wall] {
        let rules = rules();
        let (mut sim, owner, _, _) = arena(&rules, split);
        let mut terrain = sim.resolved_terrain().unwrap().clone();
        for y in 6..14 {
            for x in 40..48 {
                let cell = terrain.cell_mut_for_test(x, y).unwrap();
                cell.land_type = LandType::Tiberium.as_index();
                cell.base_land_type = cell.land_type;
            }
        }
        // A nearer field on the starting bank wins a land search. It
        // must not hide the island from a transport looking for a route.
        for y in 1..7 {
            for x in 23..29 {
                let cell = terrain.cell_mut_for_test(x, y).unwrap();
                cell.land_type = LandType::Tiberium.as_index();
                cell.base_land_type = cell.land_type;
            }
        }
        sim.install_resolved_terrain_for_new_map(terrain);
        assert!(sim.rebuild_dynamic_navigation(&rules));
        let profiles = Profiles::new(sim.interner(), &rules);
        let view = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
        let mut state = CommanderState::default();
        state.army.ore.extend([(26, 4), (44, 10)]);
        assert!(super::wants_early_expansion_mcv(
            &sim, &view, &state.memory, &rules, &state.army, true, 1, false, false,
        ));
        let site = island_ore::site(&sim, &rules, &view, &state.memory, &state.army);
        assert_eq!(site.is_some(), split == Split::Channel, "{split:?} {site:?}");
        let Some(goal) = site else { continue };
        let landed = super::reach_at(&sim, MovementZone::Normal, goal);
        let route = super::ground_route(&sim, &view, &profiles, landed);
        assert!(matches!(route, super::OreRoute::Landed(_)));
        assert_eq!(super::expansion_ore_site(
            &sim, &view, &state.memory, &rules, &state.army, route, None,
            super::house_yard_type(&sim, &rules, &view).unwrap(), Some((44, 10)),
        ), Some(goal), "unloading must preserve a site with refinery room");
        let mcv = sim.spawn_object("SMCV", "Russians", 18, 28, 0, &rules).unwrap();
        let ship = sim.spawn_object("FERRY", "Russians", 20, 28, 0, &rules).unwrap();
        let mut view = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
        // If another trip took the craft before production began, wait
        // instead of deploying the MCV at the factory.
        let mut busy = view.unit(ship).unwrap().clone();
        busy.passengers = 1;
        let mut waiting = super::Orders::new(owner, 7170, 7170);
        assert_eq!(island_ore::reserve(&sim, &rules, &view, &state.memory, &profiles,
            &mut state.army, &mut waiting, &[&busy]), None);
        assert!(waiting.held(mcv));
        // An engineer walking up the ramp still has an empty carrier.
        // Wait for that ferry instead of deploying at the factory.
        let mut reserved = state.army.clone();
        reserved.tech_ride = Some(crate::sim::commander_state::TechRide {
            carrier: ship,
            engineer: 900,
            target: 901,
            since: 7160,
            loaded: false,
            returning: false,
        });
        let mut waiting = super::Orders::new(owner, 7180, 7180);
        assert_eq!(island_ore::reserve(&sim, &rules, &view, &state.memory, &profiles,
            &mut reserved, &mut waiting, &[view.unit(ship).unwrap()]), None);
        assert!(waiting.held(mcv));
        assert!(waiting.groups().is_empty());
        let mut orders = super::Orders::new(owner, 7200, 7200);
        assert_eq!(island_ore::reserve(&sim, &rules, &view, &state.memory, &profiles,
            &mut state.army, &mut orders, &[view.unit(ship).unwrap()]), Some(ship));
        assert!(orders.held(mcv));
        assert_eq!(state.army.orders[&mcv].target, ship);
        // The craft stopped in the channel two cells from the pickup.
        // A second idle think must retry even with the same destination.
        view.own.iter_mut().find(|o| o.id == mcv).unwrap().cell = (29, 28);
        let craft = view.own.iter_mut().find(|o| o.id == ship).unwrap();
        craft.cell = (31, 28);
        craft.mission = Some(crate::rules::mission_data::MissionType::Guard);
        for frame in [7205, 7220] {
            let mut pickup = super::Orders::new(owner, u64::from(frame), frame);
            assert_eq!(island_ore::reserve(&sim, &rules, &view, &state.memory, &profiles,
                &mut state.army, &mut pickup, &[view.unit(ship).unwrap()]), Some(ship));
            assert!(matches!(pickup.groups()[0][0].payload, Command::Move { entity_id, .. } if entity_id == ship));
        }
        sim.entities_mut_for_test().get_mut(ship).unwrap().passenger_role_mut_for_test()
            .cargo_mut().unwrap().set_passengers_for_test(vec![mcv]);
        // Now test the crossing and landing with the MCV aboard.
        let shore = (32, 28);
        let craft = view.own.iter_mut().find(|o| o.id == ship).unwrap();
        craft.cell = shore;
        craft.mission = Some(crate::rules::mission_data::MissionType::Guard);
        for landed in [false, true] {
            if landed {
                view.own.iter_mut().find(|o| o.id == ship).unwrap().cell = goal;
            }
            let mut orders = super::Orders::new(owner, 7230, 7230);
            assert_eq!(island_ore::reserve(&sim, &rules, &view, &state.memory, &profiles,
                &mut state.army, &mut orders, &[view.unit(ship).unwrap()]), Some(ship));
            let command = &orders.groups()[0][0].payload;
            if landed {
                assert!(matches!(command, Command::UnloadPassengers { .. }));
            } else {
                assert!(matches!(command, Command::Move { .. }));
                // A long crossing can take more than 600 frames on one order.
                // Reserve only while the craft is still heading to this outpost.
                view.frame = 7230;
                let craft = view.own.iter_mut().find(|u| u.id == ship).unwrap();
                craft.cell = (goal.0 - 8, goal.1);
                craft.mission = Some(crate::rules::mission_data::MissionType::Move);
                let arriving = |sim: &Simulation, view: &View| {
                    super::arriving(sim, &rules, view, &state.memory, &profiles, &state.army)
                };
                assert_eq!(arriving(&sim, &view), Some((goal, Kind::Transport)));
                view.frame += 30;
                assert_eq!(arriving(&sim, &view), None);
                let steer = |sim: &mut Simulation, (x, y)| {
                    sim.entity_mut_for_test(ship).unwrap().navigation.set_nav_com_for_test(Some(
                        crate::sim::components::NavTargetRef::cell(x, y),
                    ));
                };
                steer(&mut sim, (20, 28));
                assert_eq!(arriving(&sim, &view), None);
                steer(&mut sim, goal);
                view.frame = 8000;
                assert_eq!(arriving(&sim, &view), Some((goal, Kind::Transport)));
                // The construction queue can work during the last stretch.
                let craft = view.own.iter_mut().find(|u| u.id == ship).unwrap();
                craft.cell = (goal.0 - 18, goal.1);
                assert_eq!(arriving(&sim, &view), Some((goal, Kind::Transport)));
                view.own.iter_mut().find(|u| u.id == ship).unwrap().cell = (goal.0 - 28, goal.1);
                assert_eq!(arriving(&sim, &view), None);
            }
        }
    }
}

#[test]
fn inland_extensions_keep_a_legal_destination_and_deploy_on_arrival() {
    let yard = (118, 151);
    let east = (133, 155);
    let west = (102, 146);
    let stop = |at, prior, blocked| super::inland_stop(yard, at, Some(prior), |p| p != blocked);
    assert_eq!(stop((113, 156), east, west), Some(east));
    assert_eq!(stop((113, 156), east, east), None);
    assert_eq!(stop(west, east, east), Some(west));
    assert_eq!(stop(yard, (86, 130), west), None);
}

#[test]
fn inland_mcv_ignores_a_drifting_center_after_a_short_route_turn() {
    let rules = expansion_rules("Grinding=yes\n", "Prerequisite=NAWEAP\n");
    let (mut sim, owner, _, _) = arena(&rules, Split::Channel);
    let id = sim
        .spawn_object("SMCV", "Russians", 14, 31, 0, &rules)
        .unwrap();
    let profiles = Profiles::new(sim.interner(), &rules);
    let mut view = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    let mut state = super::ArmyState::default();
    let mut tuning = tuning(false);
    tuning.next_gen = true;
    let run = |view: &View, state: &mut super::ArmyState| {
        let mut orders = super::Orders::new(owner, 1, view.frame);
        super::manage_mcv(
            &sim,
            view,
            &Default::default(),
            &profiles,
            &rules,
            &tuning,
            None,
            state,
            &mut orders,
            None,
            true,
            &mut vec![],
        );
    };
    run(&view, &mut state);
    let goal = super::super::decode_cell_key(state.orders[&id].target);
    assert!(
        super::distance_sq(YARD, goal) >= 144,
        "goal {goal:?} yard {:?} grinders {}",
        super::inland_anchor(&sim, &rules, &view),
        super::mcv_grinders(&rules, rules.object("SMCV").unwrap(), true).count()
    );
    view.base_center = (25, 40);
    view.frame += 30;
    state.orders.get_mut(&id).unwrap().target = super::super::cell_key((14, 32));
    run(&view, &mut state);
    assert_eq!(
        super::super::decode_cell_key(state.orders[&id].target),
        goal
    );
    view.own.iter_mut().find(|u| u.id == id).unwrap().cell = goal;
    view.frame += 30;
    run(&view, &mut state);
    assert_eq!(state.orders[&id].kind, super::super::DEPLOY_MCV);
}

#[test]
fn first_yard_gets_the_footprint_before_starting_units_rally() {
    for (x, speed) in [(21, 8), (24, 8), (21, 0)] {
        let ini = clear_ground_ini(&format!(
        "[General]\nBaseUnit=RIG\n[AI]\nBuildConst=HOME\n[Countries]\n0=Americans\n1=Russians\n\
         [BuildingTypes]\n0=HOME\n[VehicleTypes]\n0=RIG\n1=SCOUT\n\
         [RIG]\nStrength=300\nSpeed=6\nDeploysInto=HOME\n[SCOUT]\nStrength=300\nSpeed={speed}\n\
         [HOME]\nConstructionYard=yes\nStrength=1000\nFoundation=3x3\nFactory=BuildingType\n"));
        let rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &ini).unwrap();
        let mut sim = rival_arena_with_size(&rules, 9, SIZE);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.interner().get("Russians").unwrap();
        let truck = sim.spawn_object("RIG", "Russians", 20, 20, 0, &rules).unwrap();
        let scout = sim.spawn_object("SCOUT", "Russians", x, 20, 0, &rules).unwrap();
        let profiles = Profiles::new(sim.interner(), &rules);
        let mut view = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
        let mut state = CommanderState::default();
        let mut out = super::Orders::new(owner, 1, 1);
        let clear = super::open_yard(&sim, &rules, &view, &profiles, &mut state.army, &mut out);
        assert_eq!(clear, speed > 0);
        assert_eq!(out.held(scout), speed > 0);
        assert_eq!(out.held(truck), speed > 0 && x == 21);
        if speed == 0 { continue; }
        let orders = out.into_groups().into_iter().flatten().map(|e| e.payload).collect::<Vec<_>>();
        if x == 21 {
            assert!(matches!(orders.as_slice(), [Command::Move { entity_id, target_rx, target_ry }]
                if *entity_id == scout && (target_rx.abs_diff(20) > 1 || target_ry.abs_diff(20) > 1)));
        } else {
            assert!(orders.is_empty());
            let tuning = BrainTuning { expand_bases: true, next_gen: true, ..Default::default() };
            let groups = think(&sim, &rules, &profiles, &tuning, owner, &mut state, Dice::new(1), true);
            assert!(groups.iter().flatten().any(|e| matches!(e.payload,
                Command::DeployMcv { entity_id } if entity_id == truck
            )), "{groups:?}");
            assert!(!groups.iter().flatten().any(|e| matches!(e.payload,
                Command::Move { entity_id, .. } | Command::AttackMove { entity_id, .. } if entity_id == scout
            )));
        }
        view.frame = 300;
        assert!(!super::open_yard(&sim, &rules, &view, &profiles, &mut state.army,
            &mut super::Orders::new(owner, 300, 300)));
    }
}

#[test]
fn a_spare_mobile_yard_waits_for_a_survey_then_drives_to_a_small_rich_field() {
    let rules = arena_rules(
        "",
        "",
        &crate::sim::tiberium::test_support::tiberium_rules_text(),
    );
    let (mut sim, owner, _, _) = arena(&rules, Split::Channel);
    let truck = sim
        .spawn_object("SMCV", "Russians", 18, 28, 0, &rules)
        .unwrap();
    let profiles = Profiles::new(sim.interner(), &rules);
    let mut state = CommanderState::default();
    let tuning = BrainTuning {
        expand_bases: true,
        next_gen: true,
        ..Default::default()
    };
    let decide = |sim: &Simulation, state: &mut CommanderState, frame: u32| {
        let mut view = View::read(sim, &rules, &profiles, owner, false, false).unwrap();
        view.frame = frame;
        let mut orders = super::Orders::new(owner, u64::from(frame), frame);
        super::manage_mcv(
            sim,
            &view,
            &state.memory,
            &profiles,
            &rules,
            &tuning,
            None,
            &mut state.army,
            &mut orders,
            None,
            true,
            &mut Vec::new(),
        );
        orders
            .into_groups()
            .into_iter()
            .flatten()
            .map(|e| e.payload)
            .collect::<Vec<_>>()
    };
    // Rebuilding after loss of the last yard cannot wait for ore.
    let mut view = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    view.own
        .retain(|o| !profiles.get(o.type_id).is_some_and(|p| p.construction_yard));
    let mut orders = super::Orders::new(owner, 3570, 3570);
    super::manage_mcv(
        &sim,
        &view,
        &state.memory,
        &profiles,
        &rules,
        &tuning,
        None,
        &mut state.army.clone(),
        &mut orders,
        None,
        true,
        &mut Vec::new(),
    );
    assert!(orders.groups().iter().flatten().any(|o| matches!(o.payload,
        Command::DeployMcv{entity_id} if entity_id==truck)));
    // The truck was acquired with one existing yard and no production order.
    assert!(decide(&sim, &mut state, 3600).is_empty());
    state.army.ore.push((23, 6));
    crate::sim::commander_bridge::fixtures::place_ore(
        &mut sim,
        (5..=7).flat_map(|y| (21..=25).map(move |x| (x, y))),
    );
    assert!(sim.rebuild_dynamic_navigation(&rules));
    let orders = decide(&sim, &mut state, 3630);
    assert!(
        matches!(orders.as_slice(),[Command::Move{entity_id,target_rx,target_ry}]
        if *entity_id==truck && target_rx.abs_diff(23)<=10 && target_ry.abs_diff(6)<=10),
        "{orders:?}"
    );
    let view = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    let yard = super::house_yard_type(&sim, &rules, &view).unwrap();
    let reach = super::reach_at(&sim, MovementZone::Normal, (18, 28)).unwrap();
    assert!(
        super::expansion_ore_site(
            &sim,
            &view,
            &state.memory,
            &rules,
            &state.army,
            super::OreRoute::Land(Some(reach)),
            None,
            yard,
            None
        )
        .is_none()
    );
}
