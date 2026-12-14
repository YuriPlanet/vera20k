//! Packing up the Construction Yard for the shore (`ShorePackCheck=`).

use super::{SHORE_PACK_RETRY_FRAMES, coastal_mcv_site, land_way_can_open, reach_at};
use crate::map::resolved_terrain::zone_class;
use crate::rules::locomotor_type::MovementZone;
use crate::rules::ruleset::RuleSet;
use crate::rules::vera_ai::{AiProfile, BrainTuning};
use crate::sim::arena_fixture::{clear_ground_ini, flood, rival_arena_with_size};
use crate::sim::bridge_state::{BridgeEndpointRecord, BridgeRuntimeState};
use crate::sim::command::Command;
use crate::sim::commander_state::{BLOCK, Remembered};
use crate::sim::house_state::HouseDifficulty;
use crate::sim::intern::InternedId;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::vera_commander::model::Profiles;
use crate::sim::vera_commander::view::{Memory, View};
use crate::sim::vera_commander::{CommanderState, Dice, think};
use crate::sim::world::Simulation;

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
    RuleSet::from_ini(&clear_ground_ini(
        "[General]\nShipyard=NAYARD\nBaseUnit=SMCV\nAINavalYardAdjacency=10\n\
         [AI]\nBuildConst=NACNST\nBuildRefinery=NAREFN\nBuildWeapons=NAWEAP\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [Water]\nFloat=100%\n\
         [BuildingTypes]\n0=NACNST\n1=NAYARD\n2=NAREFN\n3=NAWEAP\n\
         [VehicleTypes]\n0=SMCV\n1=HARV\n\
         [NACNST]\nStrength=1000\nCost=2500\nSight=8\nOwner=Americans,Russians\nConstructionYard=yes\nFactory=BuildingType\nUndeploysInto=SMCV\nTechLevel=1\n\
         [NAYARD]\nStrength=1500\nCost=1000\nOwner=Americans,Russians\nPrerequisite=NACNST\nNaval=yes\nWaterBound=yes\nFactory=UnitType\nAIBuildThis=yes\nTechLevel=1\n\
         [NAREFN]\nStrength=1000\nCost=2000\nOwner=Americans,Russians\nPrerequisite=NACNST\nRefinery=yes\nAIBuildThis=yes\nTechLevel=1\n\
         [NAWEAP]\nStrength=1000\nCost=2000\nOwner=Americans,Russians\nPrerequisite=NACNST\nFactory=UnitType\nAIBuildThis=yes\nTechLevel=1\n\
         [SMCV]\nStrength=1000\nCost=3000\nSpeed=4\nOwner=Americans,Russians\nDeploysInto=NACNST\nTechLevel=1\n\
         [HARV]\nStrength=1000\nCost=1400\nSpeed=4\nOwner=Americans,Russians\nHarvester=yes\nTechLevel=1\n",
    ))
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
        shore_pack_check: check,
        ..BrainTuning::default()
    }
}

/// Whether a think of `owner`'s commander at `frame` orders `yard` to pack up.
fn packs(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    yard: u64,
    check: bool,
    state: &mut CommanderState,
    frame: u32,
) -> bool {
    sim.session_mut_for_test().set_binary_frame_for_test(frame);
    state.army.reach_frame = frame;
    let profiles = Profiles::new(sim.interner(), rules);
    let groups = think(
        sim,
        rules,
        &profiles,
        &tuning(check),
        owner,
        state,
        Dice::new(1),
        true,
    );
    groups.iter().flatten().any(|envelope| {
        matches!(envelope.payload, Command::UndeployBuilding { entity_id } if entity_id == yard)
    })
}

/// Only walls part the land: the army can break through, so the yard stays;
/// without the check it packs up.
#[test]
fn a_yard_cut_off_only_by_a_wall_does_not_pack_up_for_the_shore() {
    let rules = rules();
    let (mut sim, owner, yard, enemy) = arena(&rules, Split::Wall);
    let state = cut_off_state(&sim, enemy);
    assert!(
        packs(
            &mut sim,
            &rules,
            owner,
            yard,
            false,
            &mut state.clone(),
            6_000
        ),
        "ShorePackCheck=no: the yard packs up for the shore"
    );
    assert!(
        !packs(
            &mut sim,
            &rules,
            owner,
            yard,
            true,
            &mut state.clone(),
            6_000
        ),
        "a wall can be broken: the yard stays"
    );
}

/// Cut off by water, the yard packs up for the sea that reaches the enemy;
/// an order it did not take waits `SHORE_PACK_RETRY_FRAMES`, also across a
/// save and load, where the order is remembered with the army's others.
#[test]
fn a_yard_cut_off_by_water_packs_up_once_then_waits_also_after_a_load() {
    let rules = rules();
    let (mut sim, owner, yard, enemy) = arena(&rules, Split::Channel);
    let mut state = cut_off_state(&sim, enemy);
    assert!(
        packs(&mut sim, &rules, owner, yard, true, &mut state, 6_000),
        "no way by land can be opened: the yard packs up"
    );
    // The yard still stands: the order did not take effect.
    let mut plain = state.clone();
    assert!(
        packs(&mut sim, &rules, owner, yard, false, &mut plain, 6_120),
        "ShorePackCheck=no: the order goes again as soon as 90 frames have passed"
    );
    // Saved and loaded: the order's frame comes back with the army's state.
    let json = serde_json::to_string(&state).unwrap();
    let mut loaded: CommanderState = serde_json::from_str(&json).unwrap();
    assert_eq!(loaded, state);
    assert!(
        !packs(&mut sim, &rules, owner, yard, true, &mut loaded, 6_120),
        "a fresh order is not given again, also after a load"
    );
    assert!(
        !packs(
            &mut sim,
            &rules,
            owner,
            yard,
            true,
            &mut loaded,
            6_000 + SHORE_PACK_RETRY_FRAMES - 30
        ),
        "nor until the wait is over"
    );
    assert!(
        packs(
            &mut sim,
            &rules,
            owner,
            yard,
            true,
            &mut loaded,
            6_000 + SHORE_PACK_RETRY_FRAMES
        ),
        "then it is ordered again"
    );
}

/// The only water on its side reaches nowhere near the enemy: no shore site
/// is worth the yard's move.
#[test]
fn a_yard_does_not_pack_up_for_water_that_does_not_reach_the_enemy() {
    let rules = rules();
    let (mut sim, owner, yard, enemy) = arena(&rules, Split::Lake);
    let state = cut_off_state(&sim, enemy);
    assert!(
        packs(
            &mut sim,
            &rules,
            owner,
            yard,
            false,
            &mut state.clone(),
            6_000
        ),
        "ShorePackCheck=no: any water does"
    );
    assert!(
        !packs(
            &mut sim,
            &rules,
            owner,
            yard,
            true,
            &mut state.clone(),
            6_000
        ),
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
            35,
            Some(ENEMY),
            only,
        )
    };
    assert!(site(false).is_some(), "a shore site by any water");
    assert_eq!(site(true), None, "none by water that reaches the enemy");
}

/// The way by land: open through a wall, shut by water, and open again
/// across a broken bridge whose end on its side it has not looked at or by
/// whose end on its side it saw a repair hut; not across one it has looked
/// at and found no hut by on its side, as its engineers walk.
#[test]
fn a_way_by_land_can_open_through_walls_and_across_bridges_a_hut_can_mend() {
    let rules = rules();
    let view_of = |sim: &Simulation, owner| {
        let profiles = Profiles::new(sim.interner(), &rules);
        View::read(sim, &rules, &profiles, owner, false, false).unwrap()
    };
    let (sim, owner, _, _) = arena(&rules, Split::Wall);
    let memory = Memory::default();
    assert!(
        land_way_can_open(&sim, &view_of(&sim, owner), &memory, YARD, ENEMY),
        "through the wall"
    );
    let (mut sim, owner, _, _) = arena(&rules, Split::Channel);
    let view = view_of(&sim, owner);
    assert!(
        !land_way_can_open(&sim, &view, &memory, YARD, ENEMY),
        "water parts the land"
    );
    // A broken bridge across the channel.
    let (west, east) = ((28, 20), (35, 20));
    *sim.bridge_state_mut_for_test() = Some(broken_bridges(&sim, &[(west, east)]));
    assert!(
        land_way_can_open(&sim, &view, &memory, YARD, ENEMY),
        "a broken bridge whose end on its side it has not seen may have its hut"
    );
    let mut near_side = Memory {
        explored_width: SIZE / BLOCK,
        ..Memory::default()
    };
    near_side.mark_explored(west, 10);
    assert!(
        !land_way_can_open(&sim, &view, &near_side, YARD, ENEMY),
        "its end seen, with no hut by it: a hut beyond is out of its engineers' reach"
    );
    let mut explored = Memory {
        explored_width: SIZE / BLOCK,
        ..Memory::default()
    };
    explored.mark_explored(west, 10);
    explored.mark_explored(east, 10);
    assert!(
        !land_way_can_open(&sim, &view, &explored, YARD, ENEMY),
        "seen, with no hut by it: not mended"
    );
    let mut with_hut = view_of(&sim, owner);
    with_hut.huts.push((999, (26, 23)));
    assert!(
        land_way_can_open(&sim, &with_hut, &explored, YARD, ENEMY),
        "a hut it saw by its end on its side mends it"
    );
    let mut far_bank = view_of(&sim, owner);
    far_bank.huts.push((999, (37, 23)));
    assert!(
        !land_way_can_open(&sim, &far_bank, &explored, YARD, ENEMY),
        "a hut only on the far bank: its engineers cannot walk there"
    );
    let mut far_hut = view_of(&sim, owner);
    far_hut.huts.push((999, (20, 50)));
    assert!(
        !land_way_can_open(&sim, &far_hut, &explored, YARD, ENEMY),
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
    let mut explored = Memory {
        explored_width: SIZE / BLOCK,
        ..Memory::default()
    };
    for end in [(28, 20), (35, 20), (38, 20), (45, 20)] {
        explored.mark_explored(end, 10);
    }
    let mut island_hut = view();
    island_hut.huts.push((998, (38, 24)));
    assert!(
        !land_way_can_open(&sim, &island_hut, &explored, YARD, ENEMY),
        "the island's hut alone: its engineers cannot get there"
    );
    let mut home_hut = view();
    home_hut.huts.push((999, (20, 24)));
    assert!(
        !land_way_can_open(&sim, &home_hut, &explored, YARD, ENEMY),
        "its own side's hut mends the first only"
    );
    let mut both = view();
    both.huts.push((998, (38, 24)));
    both.huts.push((999, (20, 24)));
    assert!(
        land_way_can_open(&sim, &both, &explored, YARD, ENEMY),
        "its own side's hut mends the first, then the island's the second"
    );
}

/// Cut off by water across a broken bridge: it looked at the bridge's end
/// on its side and saw no hut there, so a hut on the far bank, which its
/// engineers could not walk to, is no reason to wait. The yard packs up.
#[test]
fn a_yard_packs_up_when_only_the_far_bank_of_a_broken_bridge_is_unseen() {
    let rules = rules();
    let (mut sim, owner, yard, enemy) = arena(&rules, Split::Channel);
    let (west, east) = ((28, 20), (35, 20));
    *sim.bridge_state_mut_for_test() = Some(broken_bridges(&sim, &[(west, east)]));
    // A fog the size of the map, so that it remembers what it explored.
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(SIZE, SIZE);
    let mut state = cut_off_state(&sim, enemy);
    assert!(
        !packs(&mut sim, &rules, owner, yard, true, &mut state, 6_000),
        "its own end not looked at yet: a hut may stand there"
    );
    state.memory.mark_explored(west, 10);
    assert!(!state.memory.is_explored(east));
    assert!(
        packs(&mut sim, &rules, owner, yard, true, &mut state, 6_000),
        "its own end seen with no hut: the far end does not keep the yard"
    );
}

/// `ShorePackCheck=`: an isolated pond that happens to be the nearest water to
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
