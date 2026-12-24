//! `RaidLandFirst=`: where the war factory and the naval yard share one
//! choice, land units come first while enemy land units raid the base.

use super::*;
use crate::rules::object_type::ObjectCategory;
use crate::rules::vera_ai::AiProfile;
use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
use crate::sim::commander_state::CommanderState;
use crate::sim::house_state::HouseDifficulty;
use crate::sim::vera_commander::{Dice, model, think, view};

/// A war factory and a naval yard sharing one choice (no NPatch); a weak,
/// dear tank and a boat that shells from far for both sides, an American
/// flier, riflemen;
/// Russians with `credits` and an oil derrick for income.
fn arena(credits: i32) -> (RuleSet, Simulation, InternedId) {
    let ini = clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [SHELL]\nAG=yes\n\
         [Gun]\nDamage=60\nROF=40\nRange=5\nWarhead=AP\nProjectile=SHELL\n\
         [PeaGun]\nDamage=10\nROF=40\nRange=5\nWarhead=AP\nProjectile=SHELL\n\
         [Cannon]\nDamage=400\nROF=40\nRange=14\nWarhead=AP\nProjectile=SHELL\n\
         [VehicleTypes]\n0=TANK\n1=SHIP\n2=FLYER\n\
         [TANK]\nStrength=400\nCost=4000\nSpeed=6\nSize=3\nTechLevel=1\nOwner=Americans,Russians\nPrerequisite=GAWEAP\nPrimary=PeaGun\n\
         [SHIP]\nStrength=1000\nCost=1000\nSpeed=6\nNaval=yes\nMovementZone=Water\nTechLevel=1\nOwner=Americans,Russians\nPrerequisite=GAYARD\nPrimary=Cannon\n\
         [FLYER]\nStrength=300\nCost=1500\nSpeed=8\nJumpJet=yes\nTechLevel=-1\nOwner=Americans\nPrimary=Gun\n\
         [InfantryTypes]\n0=E1\n\
         [E1]\nStrength=125\nCost=200\nSpeed=4\nTechLevel=1\nOwner=Americans,Russians\nPrimary=Gun\n\
         [BuildingTypes]\n0=GAWEAP\n1=GAYARD\n2=OIL\n\
         [GAWEAP]\nStrength=1000\nCost=2000\nFactory=UnitType\nTechLevel=1\nOwner=Americans,Russians\n\
         [GAYARD]\nStrength=1000\nCost=1000\nNaval=yes\nFactory=UnitType\nTechLevel=1\nOwner=Americans,Russians\n\
         [OIL]\nStrength=1000\nCost=500\nProduceCashAmount=10\nProduceCashDelay=200\nOwner=Americans,Russians\n",
    );
    let rules = RuleSet::from_ini(&ini).unwrap();
    assert!(!rules.npatch());
    let mut sim = rival_arena(&rules, 31);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    {
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Vera, &rules, 0, 0);
        house.economy_mut().add_credits(credits);
    }
    sim.spawn_object("GAWEAP", "Russians", 6, 6, 0, &rules)
        .unwrap();
    sim.spawn_object("GAYARD", "Russians", 10, 6, 0, &rules)
        .unwrap();
    sim.spawn_object("OIL", "Russians", 2, 12, 0, &rules)
        .unwrap();
    (rules, sim, owner)
}

fn land_raid_now(sim: &Simulation, rules: &RuleSet, owner: InternedId) -> bool {
    let profiles = model::Profiles::new(sim.interner(), rules);
    let view = view::View::read(sim, rules, &profiles, owner, false, false).unwrap();
    land_raid(&view, &profiles)
}

/// Only an enemy land unit that fights, within 16 cells of the base's
/// middle, is a land raid: not a ship, not a flier, not one farther off.
#[test]
fn a_land_raid_is_an_enemy_land_unit_in_the_base() {
    let (rules, sim, owner) = arena(5000);
    assert!(!land_raid_now(&sim, &rules, owner), "no enemy");
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let center = view::View::read(&sim, &rules, &profiles, owner, false, false)
        .unwrap()
        .base_center;
    for (name, cells, raid) in [
        ("SHIP", 4, false),
        ("FLYER", 4, false),
        ("E1", LAND_RAID_CELLS + 2, false),
        ("TANK", LAND_RAID_CELLS + 2, false),
        ("E1", LAND_RAID_CELLS - 1, true),
        ("TANK", 4, true),
    ] {
        let (rules, mut sim, owner) = arena(5000);
        sim.spawn_object(
            name,
            "Americans",
            center.0 + cells as u16,
            center.1,
            0,
            &rules,
        )
        .unwrap();
        assert_eq!(
            land_raid_now(&sim, &rules, owner),
            raid,
            "{name} {cells} cells off"
        );
    }
}

#[test]
fn a_raider_counts_when_its_formation_lead_is_outside_the_base() {
    let (rules, mut sim, owner) = arena(5000);
    let lead = sim
        .spawn_object("TANK", "Americans", 23, 23, 0, &rules)
        .unwrap();
    sim.spawn_object("TANK", "Americans", 12, 10, 0, &rules)
        .unwrap();
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let mut world = view::FrameWorldIndex::default();
    world.rebuild(&sim, &rules, &profiles, true);
    let view =
        view::View::read_with_index(&sim, &rules, &profiles, owner, false, false, &world).unwrap();
    assert_eq!(view.seen.len(), 1);
    assert_eq!(view.seen[0].id, lead);
    assert!(distance_sq(view.base_center, view.seen[0].cell) > LAND_RAID_CELLS.pow(2));
    assert!(land_raid(&view, &profiles));
}

/// `SaveForBest=`: the land list, worth less than half the ships', is left
/// out and the ships go first; while enemy land units raid the base it
/// stays and goes first, also where the land army does not reach the enemy
/// and the ships would go first for their share of the army.
#[test]
fn a_land_raid_keeps_the_land_list_before_the_ships() {
    let (rules, mut sim, owner) = arena(5000);
    sim.spawn_object("E1", "Americans", 12, 10, 0, &rules)
        .unwrap();
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let view = view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    let factories = Factories::of(&view, &profiles, &rules, &sim);
    let ships = {
        let type_id = sim.interner().get("SHIP").unwrap();
        let profile = profiles.get(type_id).unwrap();
        let mut force = Force::default();
        for _ in 0..6 {
            force.add(type_id, profile, profile.hp);
        }
        force
    };
    let mut tuning = BrainTuning {
        save_for_best: 50,
        ..BrainTuning::default()
    };
    let tank = rules
        .type_array_index(ObjectCategory::Vehicle, "TANK")
        .unwrap();
    for (raid, land_reach) in [(false, true), (true, true), (false, false), (true, false)] {
        tuning.raid_land_first = raid;
        let situation = Situation {
            land_reach,
            naval_reach: true,
            enemy: ships.clone(),
            enemy_units: ships.clone(),
            ..Situation::default()
        };
        let (planned, notes) = plan(
            &sim, &rules, &view, &profiles, &factories, &situation, &tuning,
        );
        assert!(!planned.naval.is_empty(), "{notes:?}");
        if raid {
            assert_eq!(planned.unit.first(), Some(&tank), "{notes:?}");
            assert!(!planned.naval_first, "{notes:?}");
        } else {
            assert!(planned.unit.is_empty(), "{notes:?}");
            assert!(planned.naval_first, "{notes:?}");
        }
    }
}

#[test]
fn last_stand_also_defends_against_a_land_raid() {
    let (rules, mut sim, owner) = arena(5000);
    sim.spawn_object("TANK", "Americans", 12, 10, 0, &rules)
        .unwrap();
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let view = view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    let factories = Factories::of(&view, &profiles, &rules, &sim);
    let situation = Situation {
        approach: Approach::LastStand,
        naval_reach: true,
        land_reach: false,
        ..Situation::default()
    };
    for enabled in [false, true] {
        let tuning = BrainTuning {
            raid_land_first: enabled,
            ..BrainTuning::default()
        };
        let (choice, _) = plan(
            &sim, &rules, &view, &profiles, &factories, &situation, &tuning,
        );
        assert!(!choice.unit.is_empty() && !choice.naval.is_empty());
        assert_eq!(choice.naval_first, !enabled);
    }
}

/// Two whole thinks of a house whose land and ships both reach the enemy
/// base, with income and `SaveForBest=50`: against the enemy's boats the
/// tank is worth less than half a boat, so the land list is left out and a
/// boat goes first. With
/// riflemen in its base and the key on, the tank goes first; with the key
/// off, still the boat.
#[test]
fn raiders_in_the_base_put_a_tank_before_a_ship() {
    let run = |raiders: bool, on: bool| {
        let (rules, mut sim, owner) = arena(5000);
        sim.spawn_object("GAWEAP", "Americans", 28, 28, 0, &rules)
            .unwrap();
        // The enemy's boats, far from its base.
        for x in [26, 28, 30] {
            sim.spawn_object("SHIP", "Americans", x, 2, 0, &rules)
                .unwrap();
        }
        if raiders {
            for i in 0..3 {
                sim.spawn_object("E1", "Americans", 12 + i, 10, 0, &rules)
                    .unwrap();
            }
        }
        let profiles = model::Profiles::new(sim.interner(), &rules);
        let tuning = BrainTuning {
            save_for_best: 50,
            raid_land_first: on,
            ..BrainTuning::default()
        };
        let mut state = CommanderState::default();
        // Settle where the enemy base is, then say both ways reach it.
        think(
            &sim,
            &rules,
            &profiles,
            &tuning,
            owner,
            &mut state,
            Dice::new(1),
            true,
        );
        state.army.land_reach = Some(true);
        state.army.naval_reach = Some(true);
        think(
            &sim,
            &rules,
            &profiles,
            &tuning,
            owner,
            &mut state,
            Dice::new(1),
            true,
        );
        let tank = rules
            .type_array_index(ObjectCategory::Vehicle, "TANK")
            .unwrap();
        assert!(!state.plan.naval.is_empty());
        (
            state.plan.naval_first,
            state.plan.unit.first() == Some(&tank),
        )
    };
    assert_eq!(run(false, false), (true, false));
    assert_eq!(run(false, true), (true, false));
    assert_eq!(run(true, false), (true, false));
    assert_eq!(run(true, true), (false, true));
}
