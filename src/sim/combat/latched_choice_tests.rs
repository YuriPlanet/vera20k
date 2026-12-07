//! A latched infantryman's weapon choice, skipped on the frames neither slot
//! fires when it changes nothing ([`admit_attacker_fire`]).
use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;

/// A GI whose M60 fires on stage 2 of its FireUp sequence, as the fire-facing
/// production scenario has it.
fn latched_rules() -> RuleSet {
    let rules_ini = IniFile::from_str(
        "[InfantryTypes]\n0=E1\n1=E2\n[BuildingTypes]\n0=TARGET\n\
         [E1]\nStrength=125\nArmor=flak\nSpeed=4\nSight=5\nImage=GI\nPrimary=M60\n\
         Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Infantry\n\
         [E2]\nStrength=125\nArmor=flak\nSpeed=4\nSight=5\n\
         [TARGET]\nStrength=125\nArmor=flak\nFoundation=2x3\n\
         [M60]\nDamage=25\nROF=20\nRange=5\nWarhead=SA\n\
         [SA]\nVerses=100%,100%,100%,90%,70%,0%,100%,25%,25%,0%,0%\n",
    );
    let art_ini = IniFile::from_str(
        "[GI]\nFireUp=2\nPrimaryFireFLH=80,20,40\nSequence=GISequence\n\
         [GISequence]\nReady=0,1,1\nGuard=0,1,1\nFireUp=8,6,6\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini).unwrap();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art_ini));
    rules
}

/// The GI at (5, 5) attacking an unarmed infantryman at (8, 5) on flat
/// ground, each with a live house.
fn latched_pair(rules: &RuleSet) -> (Simulation, u64, u64) {
    let mut sim = Simulation::new();
    sim.install_resolved_terrain_for_new_map(crate::map::resolved_terrain::test_grid(
        16,
        16,
        |rx, ry| crate::map::resolved_terrain::ResolvedTerrainCell {
            filled_clear: true,
            speed_costs: crate::map::resolved_terrain::TEST_OPEN_SPEED_COSTS,
            base_speed_costs: crate::map::resolved_terrain::TEST_OPEN_SPEED_COSTS,
            ..crate::map::resolved_terrain::test_clear_cell(rx, ry)
        },
    ));
    for name in ["Americans", "Russians"] {
        let owner = sim.interner.intern(name);
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, true, 0, 10,
            ));
    }
    let firer = sim.spawn_object("E1", "Americans", 5, 5, 0, rules).unwrap();
    let target = sim.spawn_object("E2", "Russians", 8, 5, 0, rules).unwrap();
    assert!(crate::sim::combat::install_entity_attack_target_for_test(
        &mut sim.substrate.entities,
        firer,
        target
    ));
    (sim, firer, target)
}

/// What a run shows: each tick's state hash and shared Dummy coordinate,
/// the GI's shots, and the choices it met latched on frames neither slot
/// fires.
type LatchedRun = (Vec<(u64, (i32, i32))>, usize, LatchedChoices);

/// Thirty ticks after the GI latches its first fire sequence, skipping its
/// quiet choices only if `skip`. With `dummy_target` the target's cell is
/// unallocated before the first tick, whose sight already sees it so, and
/// the target's exact point makes its flight height read the shared Dummy.
fn latched_run(rules: &RuleSet, dummy_target: bool, skip: bool) -> LatchedRun {
    let (mut sim, firer, target) = latched_pair(rules);
    if dummy_target {
        let allocated: Vec<(u16, u16)> = (0..16)
            .flat_map(|y| (0..16).map(move |x| (x, y)))
            .filter(|&cell| cell != (8, 5))
            .collect();
        sim.map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .test_set_native_allocated_cells(&allocated);
        sim.substrate
            .entities
            .get_mut(target)
            .unwrap()
            .position
            .set_exact_z_leptons_for_test(Some(0));
    }
    sim.advance_tick(&[], Some(rules), None, None, 67);
    let latch = |sim: &Simulation| {
        sim.substrate
            .entities
            .get(firer)
            .unwrap()
            .mission_leaf
            .foot_firing_sequence_latch()
    };
    assert!(latch(&sim) != 0, "the GI latches on its first tick");
    let mut shots = 0;
    let (ticks, choices) = count_latched_skips(skip, || {
        (0..30)
            .map(|_| {
                sim.advance_tick(&[], Some(rules), None, None, 67);
                shots += sim
                    .fire_events
                    .iter()
                    .filter(|event| event.attacker_id == firer)
                    .count();
                let dummy = sim
                    .map
                    .resolved_terrain
                    .as_ref()
                    .unwrap()
                    .shared_cell_dummy();
                (sim.state_hash(), dummy.snapshot().coord)
            })
            .collect::<Vec<_>>()
    });
    (ticks, shots, choices)
}

/// On the frames a latched GI cannot fire, a choice that would find its
/// weapon and stamp nothing is skipped, and each tick's state and shared
/// Dummy match a run that makes every choice; its fire frames make the
/// choice and shoot. Against a target whose flight height reads the Dummy,
/// no choice is skipped.
#[test]
fn a_latched_infantryman_skips_only_a_choice_that_changes_nothing() {
    let rules = latched_rules();
    let skipped = latched_run(&rules, false, true);
    let (_, shots, choices) = skipped;
    assert!(
        choices.met > 0 && choices.quiet == choices.met,
        "{choices:?}"
    );
    assert!(shots > 0, "no fire frame");
    assert_eq!(skipped, latched_run(&rules, false, false));

    let kept = latched_run(&rules, true, true);
    let (_, _, choices) = kept;
    assert!(choices.met > 0 && choices.quiet == 0, "{choices:?}");
    assert_eq!(kept, latched_run(&rules, true, false));
}
