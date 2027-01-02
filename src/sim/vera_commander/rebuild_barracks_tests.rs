//! `RebuildBarracks=`: a barracks it lost comes back ahead of the buildings
//! the commander brings forward.

use super::{CommanderState, Dice, model, rebuilds_barracks, think};
use crate::rules::ruleset::RuleSet;
use crate::rules::vera_ai::{AiProfile, BrainTuning};
use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
use crate::sim::house_state::HouseDifficulty;
use crate::sim::intern::InternedId;
use crate::sim::world::Simulation;

const RULES: &str = "[AI]\nBuildConst=NACNST\nBuildPower=NAPOWR\nBuildRefinery=NAREFN\n\
     BuildBarracks=NAHAND\nBuildWeapons=NAWEAP\nBuildRadar=NARADR\n\
     [Countries]\n0=Americans\n1=Russians\n\
     [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
     [BuildingTypes]\n0=NACNST\n1=NAPOWR\n2=NAREFN\n3=NAHAND\n4=NAWEAP\n5=NARADR\n\
     [NACNST]\nStrength=1000\nCost=2500\nOwner=Americans,Russians\nConstructionYard=yes\n\
     Factory=BuildingType\nTechLevel=1\n\
     [NAPOWR]\nStrength=750\nCost=600\nPower=150\nOwner=Americans,Russians\n\
     Prerequisite=NACNST\nAIBuildThis=yes\nTechLevel=1\n\
     [NAREFN]\nStrength=900\nCost=2000\nPower=-50\nOwner=Americans,Russians\n\
     Prerequisite=NACNST\nRefinery=yes\nAIBuildThis=yes\nTechLevel=1\n\
     [NAHAND]\nStrength=500\nCost=500\nPower=-10\nOwner=Americans,Russians\n\
     Prerequisite=NACNST\nFactory=InfantryType\nAIBuildThis=yes\nTechLevel=1\n\
     [NAWEAP]\nStrength=1000\nCost=2000\nPower=-25\nOwner=Americans,Russians\n\
     Prerequisite=NACNST\nFactory=UnitType\nAIBuildThis=yes\nTechLevel=1\n\
     [NARADR]\nStrength=1000\nCost=1000\nPower=-50\nOwner=Americans,Russians\n\
     Prerequisite=NACNST\nAIBuildThis=yes\nTechLevel=1\n";

/// The Russians, a Hard VERA AI house with 12,000 credits at frame 20,000:
/// a yard, two power plants, two refineries and a war factory, and
/// `barracks` barracks.
fn arena(rules: &RuleSet, barracks: u16) -> (Simulation, InternedId) {
    let mut sim = rival_arena(rules, 23);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    sim.session_mut_for_test().set_binary_frame_for_test(20_000);
    let owner = sim.interner().get("Russians").unwrap();
    {
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Vera, rules, 0, 0);
        house.economy_mut().add_credits(12_000);
    }
    for (name, x, y) in [
        ("NACNST", 6, 6),
        ("NAPOWR", 2, 2),
        ("NAPOWR", 2, 5),
        ("NAREFN", 10, 6),
        ("NAREFN", 10, 10),
        ("NAWEAP", 6, 11),
    ] {
        sim.spawn_object(name, "Russians", x, y, 0, rules).unwrap();
    }
    for i in 0..barracks {
        sim.spawn_object("NAHAND", "Russians", 14, 2 + 3 * i, 0, rules)
            .unwrap();
    }
    (sim, owner)
}

/// The building one think wants, with `RebuildBarracks=` as given.
fn wanted(sim: &Simulation, rules: &RuleSet, owner: InternedId, on: bool) -> Option<i32> {
    let profiles = model::Profiles::new(sim.interner(), rules);
    let tuning = BrainTuning {
        rebuild_barracks: on,
        ..BrainTuning::default()
    };
    let mut state = CommanderState::default();
    think(
        sim,
        rules,
        &profiles,
        &tuning,
        owner,
        &mut state,
        Dice::new(1),
        true,
    );
    state.wanted_building
}

fn index(rules: &RuleSet, name: &str) -> i32 {
    rules.object(name).unwrap().base_plan_type_index
}

/// The rule itself: only with the key, no barracks standing and its first
/// refineries.
#[test]
fn a_barracks_is_wanted_back_only_when_none_stands_after_the_first_refineries() {
    let on = BrainTuning {
        rebuild_barracks: true,
        ..BrainTuning::default()
    };
    let off = BrainTuning::default();
    assert!(rebuilds_barracks(&on, 0, 2, 2));
    assert!(
        rebuilds_barracks(&on, 0, 1, 1),
        "Yuri's first Slave Miner refinery"
    );
    assert!(rebuilds_barracks(&on, 0, 4, 2));
    assert!(!rebuilds_barracks(&off, 0, 2, 2), "the key is off");
    assert!(!rebuilds_barracks(&on, 1, 2, 2), "a barracks stands");
    assert!(
        !rebuilds_barracks(&on, 0, 1, 2),
        "before its first refineries"
    );
}

/// A base with money for its tech and no barracks: without the key the
/// commander brings its radar forward and the barracks waits behind it; with
/// it the barracks comes first. With a barracks standing the key changes
/// nothing.
#[test]
fn a_lost_barracks_goes_ahead_of_the_radar() {
    let rules = RuleSet::from_ini(&clear_ground_ini(RULES)).unwrap();
    let (radar, barracks) = (index(&rules, "NARADR"), index(&rules, "NAHAND"));
    let (sim, owner) = arena(&rules, 0);
    assert_eq!(wanted(&sim, &rules, owner, false), Some(radar));
    assert_eq!(wanted(&sim, &rules, owner, true), Some(barracks));
    let (sim, owner) = arena(&rules, 1);
    assert_eq!(wanted(&sim, &rules, owner, true), Some(radar));
    assert_eq!(wanted(&sim, &rules, owner, false), Some(radar));
}

#[test]
fn rebuilding_reuses_the_destroyed_barracks_node_even_in_a_complete_plan() {
    use crate::sim::base_plan::{BasePlanNode, pack_base_plan_cell};
    use crate::sim::commander_bridge::fixtures::insert_base_plan_node;
    let rules = RuleSet::from_ini(&clear_ground_ini(RULES)).unwrap();
    let barracks = index(&rules, "NAHAND");
    let radar = index(&rules, "NARADR");
    let tuning = BrainTuning {
        rebuild_barracks: true,
        ..BrainTuning::default()
    };
    for with_radar in [true, false] {
        let (mut sim, owner) = arena(&rules, 0);
        let id = sim
            .spawn_object("NAHAND", "Russians", 14, 2, 0, &rules)
            .unwrap();
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        let original = BasePlanNode {
            type_or_control: barracks,
            packed_cell: pack_base_plan_cell(14, 2),
            filled: true,
            retry_count: 0,
        };
        insert_base_plan_node(house, 0, original);
        if with_radar {
            insert_base_plan_node(
                house,
                1,
                BasePlanNode {
                    type_or_control: radar,
                    packed_cell: 0,
                    filled: false,
                    retry_count: 0,
                },
            );
        }
        sim.despawn_entity_for_test(id);
        assert!(sim.houses()[&owner].base_plan().nodes()[0].filled);
        assert_eq!(wanted(&sim, &rules, owner, true), Some(barracks));
        for _ in 0..2 {
            super::move_building_ahead(&mut sim, &rules, owner, barracks, &tuning);
        }
        let nodes = sim.houses()[&owner].base_plan().nodes();
        assert_eq!(nodes.len(), 1 + usize::from(with_radar));
        assert_eq!(nodes[0].type_or_control, barracks);
        assert!(!nodes[0].filled);
        assert_eq!(nodes[0].packed_cell, 0);
        if with_radar {
            assert_eq!(nodes[1].type_or_control, radar);
        }
    }
}

#[test]
fn a_blocked_barracks_yields_to_tech_until_the_next_retry() {
    let rules = RuleSet::from_ini(&clear_ground_ini(RULES)).unwrap();
    let (mut sim, owner) = arena(&rules, 0);
    let barracks = index(&rules, "NAHAND");
    let radar = index(&rules, "NARADR");
    crate::sim::commander_bridge::fixtures::insert_base_plan_node(
        sim.houses_mut_for_test().get_mut(&owner).unwrap(),
        0,
        crate::sim::base_plan::BasePlanNode {
            type_or_control: barracks,
            packed_cell: 0,
            filled: false,
            retry_count: super::FAILED_SITES,
        },
    );
    let profiles = model::Profiles::new(sim.interner(), &rules);
    assert_eq!(wanted(&sim, &rules, owner, true), Some(radar));
    for enabled in [false, true] {
        let tuning = BrainTuning {
            rebuild_barracks: enabled,
            ..BrainTuning::default()
        };
        super::forgive_failed_sites_with_profiles(&mut sim, &rules, &profiles, owner, &tuning);
        let next = if enabled { barracks } else { radar };
        assert_eq!(wanted(&sim, &rules, owner, true), Some(next));
    }
}

#[test]
fn adaptive_opening_builds_power_barracks_refinery_then_factory() {
    let rules = RuleSet::from_ini(&clear_ground_ini(RULES)).unwrap();
    let mut sim = rival_arena(&rules, 23);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
    house.set_difficulty_for_test(HouseDifficulty::Hard);
    house.play_ai_profile(AiProfile::Adaptive, &rules, 0, 0);
    house.economy_mut().add_credits(12000);
    sim.spawn_object("NACNST", "Russians", 6, 6, 0, &rules).unwrap();
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let tuning = BrainTuning { next_gen: true, smart_macro: true, ..Default::default() };
    let mut state = CommanderState::default();
    for (name, x, y) in [("NAPOWR", 2, 2), ("NAHAND", 2, 5), ("NAREFN", 10, 6), ("NAWEAP", 6, 11)] {
        think(&sim, &rules, &profiles, &tuning, owner, &mut state, Dice::new(1), true);
        assert_eq!(state.wanted_building, Some(index(&rules, name)), "{name}");
        sim.spawn_object(name, "Russians", x, y, 0, &rules).unwrap();
    }
}

#[test]
fn a_lost_sensor_uses_one_replacement_slot_before_other_open_work() {
    use crate::sim::base_plan::{BasePlanNode, pack_base_plan_cell};
    use crate::sim::commander_bridge::fixtures::insert_base_plan_node;

    let ini = RULES.replace("NARADR", "WATCH")
        .replace("[WATCH]", "[WATCH]\nRadar=yes\nSensorArray=yes\nSensorsSight=15");
    let rules = RuleSet::from_ini(&clear_ground_ini(&ini)).unwrap();
    let radar = index(&rules, "WATCH");
    let other = index(&rules, "NAHAND");
    let tuning = BrainTuning { next_gen: true, ..BrainTuning::default() };
    let (mut sim, owner) = arena(&rules, 0);
    let id = sim.spawn_object("WATCH", "Russians", 14, 2, 0, &rules).unwrap();
    let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
    insert_base_plan_node(house, 0, BasePlanNode {
        type_or_control: radar,
        packed_cell: pack_base_plan_cell(14, 2),
        filled: true,
        retry_count: 0,
    });
    insert_base_plan_node(house, 1, BasePlanNode {
        type_or_control: other,
        ..Default::default()
    });
    sim.despawn_entity_for_test(id);
    for _ in 0..2 {
        super::move_building_ahead(&mut sim, &rules, owner, radar, &tuning);
    }
    let nodes = sim.houses()[&owner].base_plan().nodes();
    assert_eq!(nodes.len(), 2);
    assert_eq!(nodes[0].type_or_control, radar);
    assert!(!nodes[0].filled);
    assert_eq!(nodes[0].packed_cell, 0);
    assert_eq!(nodes[1].type_or_control, other);
}
