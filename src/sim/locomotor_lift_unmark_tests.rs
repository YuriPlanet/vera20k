//! Phobos: a vehicle leaves its cell and its bridge, and stops unloading, as
//! a lift starts.

use crate::map::entities::{EntityCategory, MapEntity};
use crate::rules::ini_parser::IniFile;
use crate::rules::jumpjet_params::JumpjetOverride;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::ruleset::RuleSet;
use crate::sim::miner::{Miner, MinerConfig, MinerKind};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::pathfinding::PathGrid;
use crate::sim::world::{FrameEffects, Simulation, intern_rule_type_ids, path_grid_snapshot};

fn lift_rules(phobos: bool, miner_options: &str) -> RuleSet {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[VehicleTypes]\n0=LIFTER\n1=MINER\n[InfantryTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
         [LIFTER]\nStrength=150\nArmor=light\nSpeed=5\nROT=5\nSize=6\nSight=10\n\
         Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\nMovementZone=Destroyer\n\
         [MINER]\n{miner_options}Strength=300\nArmor=heavy\nSpeed=7\nROT=5\nSize=3\nSight=8\nHarvester=yes\n\
         Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\nMovementZone=Normal\n\
         [Clear]\nBuildable=yes\n",
    )))
    .unwrap();
    rules.set_phobos_for_test(phobos);
    rules
}

struct Scene {
    sim: Simulation,
    grid: PathGrid,
    rules: RuleSet,
    lifter: u64,
    miner: u64,
}

impl Scene {
    /// A miner that unloads, on open ground or on the deck of a high bridge,
    /// at the moment a lift takes it.
    fn new(rules: RuleSet, deck: bool) -> Self {
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 1);
        if deck {
            let terrain = sim.map.resolved_terrain.as_mut().unwrap();
            for (x, y) in (12..21).flat_map(|x| (15..=18).map(move |y| (x, y))) {
                let cell = terrain.cell_mut_for_test(x, y).unwrap();
                cell.bridge_facts.raw_flags = if y == 18 { 0x100 } else { 0x300 };
                cell.has_bridge_deck = true;
                cell.bridge_walkable = true;
                cell.bridge_transition = y != 18;
                cell.bridge_deck_level = 4;
            }
            assert!(sim.rebuild_dynamic_navigation(&rules));
        }
        intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        let grid = (*path_grid_snapshot(&sim.map.path_grid).unwrap()).clone();
        let lifter = sim
            .spawn_object("LIFTER", "Americans", 10, 16, 0, &rules)
            .unwrap();
        let miner = MapEntity {
            owner: "Russians".to_string(),
            type_id: "MINER".to_string(),
            health: 256,
            cell_x: 16,
            cell_y: 16,
            facing: 64,
            category: EntityCategory::Unit,
            sub_cell: 0,
            veterancy: Some(0),
            high: deck,
            mission: None,
            recruitable_a: true,
            recruitable_b: true,
            group: -1,
            follows: None,
            structure_columns: Default::default(),
            structure_ai_sellable: false,
            structure_ai_repairable: false,
            structure_online: true,
            trigger_tag: None,
        };
        let terrain = sim.map.resolved_terrain.clone();
        let count = sim.spawn_from_map_with_resolved(&[miner], Some(&rules), terrain.as_ref());
        assert_eq!(count, 1);
        let ids = sim.substrate.entities.values().map(|e| e.stable_id());
        let miner = ids.max().unwrap();
        let mut unloading = Miner::new(MinerKind::War, &MinerConfig::default(), 40);
        unloading.start_unload();
        sim.substrate.install_miner_record(miner, unloading);
        let mut scene = Self {
            sim,
            grid,
            rules,
            lifter,
            miner,
        };
        assert_eq!(scene.state(), (false, true, true, deck));
        assert_eq!(scene.listed(), Some(place(deck)));
        scene.sim.imbue_locomotor(
            lifter,
            miner,
            LocomotorKind::Jumpjet,
            &JumpjetOverride::default(),
            &scene.rules,
            None,
            &mut FrameEffects::default(),
        );
        scene
    }

    fn frame(&mut self) {
        self.sim
            .advance_tick(&[], Some(&self.rules), Some(&self.grid), None, 33);
    }

    /// Whether the miner is lifted, unloads, is marked and on a bridge.
    fn state(&self) -> (bool, bool, bool, bool) {
        let (entity, status) = self
            .sim
            .substrate
            .entities
            .get_with_status(self.miner)
            .unwrap();
        (
            entity.lift().swap_active(),
            self.sim
                .substrate
                .miners
                .get(self.miner)
                .unwrap()
                .unload_active(),
            status.cell_marked(),
            status.on_bridge(),
        )
    }

    /// Whether it takes up its cell, and there the ground or the deck.
    fn listed(&self) -> Option<MovementLayer> {
        let cell = self.sim.substrate.occupancy.get(16, 16)?;
        [MovementLayer::Ground, MovementLayer::Bridge]
            .into_iter()
            .find(|&layer| cell.iter_layer(layer).any(|o| o.entity_id == self.miner))
    }
}

fn place(deck: bool) -> MovementLayer {
    if deck {
        MovementLayer::Bridge
    } else {
        MovementLayer::Ground
    }
}

/// Phobos hook `0x710352`'s vanilla fixes play under
/// `Fix Original Gameplay Bugs` without Phobos: the lift clears the unload
/// latch, the cell mark and `OnBridge`.
#[test]
fn fix_original_bugs_clears_lifted_target_state_like_phobos() {
    for fixes in [false, true] {
        for deck in [false, true] {
            let mut rules = lift_rules(false, "");
            rules.general.fix_original_bugs = fixes;
            let scene = Scene::new(rules, deck);
            let (lifted, unloads, marked, on_bridge) = scene.state();
            assert!(lifted, "fixes {fixes} deck {deck}: lifted");
            assert_eq!(unloads, !fixes, "fixes {fixes} deck {deck}: unloading");
            assert_eq!(marked, !fixes, "fixes {fixes} deck {deck}: cell mark");
            assert_eq!(
                on_bridge,
                deck && !fixes,
                "fixes {fixes} deck {deck}: bridge flag"
            );
            assert_eq!(
                scene.listed(),
                (!fixes).then_some(place(deck)),
                "fixes {fixes} deck {deck}: listed layer"
            );
        }
    }
}

/// The lift takes the vehicle off its cell, and the first frame of its flight
/// marks it there again. It leaves the cell as without Phobos: over open
/// ground when it is two levels up, off a bridge as soon as it rises. A
/// vehicle off a bridge spends the frame between in the cell below the deck.
#[test]
fn phobos_takes_a_lifted_vehicle_off_its_cell_until_its_flight_starts() {
    for (phobos, deck) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut scene = Scene::new(lift_rules(phobos, ""), deck);
        let label = format!("phobos {phobos}, deck {deck}");
        let stays = !phobos;
        let bridge = deck && stays;
        assert_eq!(scene.state(), (true, stays, stays, bridge), "{label}");
        assert_eq!(scene.listed(), stays.then_some(place(deck)), "{label}");

        scene.frame();
        assert_eq!(scene.state(), (true, stays, true, bridge), "{label}");
        assert_eq!(scene.listed(), Some(place(bridge)), "{label}: back");

        let climb = (2..100).find(|_| {
            scene.frame();
            scene.listed().is_none()
        });
        assert_eq!(climb, Some(if deck { 2 } else { 43 }), "{label}: it is up");
    }
}

/// A frozen wreck never takes a flight step that could put it back.
#[test]
fn a_lift_does_not_lose_a_frozen_wreck_from_its_cell() {
    for phobos in [false, true] {
        for deck in [false, true] {
            for release_at_once in [true, false] {
                let rules = lift_rules(phobos, "Wreck=yes\n");
                assert!(rules.kratos());
                let mut scene = Scene::new(rules, deck);
                let label = format!("Phobos {phobos}, deck {deck}, immediate release {release_at_once}");
                assert_eq!(scene.state(), (true, !phobos, true, deck), "{label}");
                assert_eq!(scene.listed(), Some(place(deck)), "{label}");
                if !release_at_once {
                    for _ in 0..3 {
                        scene.frame();
                    }
                }
                scene.sim.release_locomotor(
                    scene.lifter,
                    true,
                    &scene.rules,
                    None,
                    &mut FrameEffects::default(),
                );
                for _ in 0..8 {
                    scene.frame();
                }
                assert_eq!(scene.listed(), Some(place(deck)), "{label}");
                let (_, _, marked, on_bridge) = scene.state();
                assert!(marked, "{label}");
                assert_eq!(on_bridge, deck, "{label}");
            }
        }
    }
}

/// The bridge flag still changes how high an immediate release counts.
#[test]
fn releasing_a_lift_before_the_first_step_uses_the_current_bridge_height() {
    for phobos in [false, true] {
        for deck in [false, true] {
            let mut scene = Scene::new(lift_rules(phobos, ""), deck);
            let label = format!("Phobos {phobos}, deck {deck}");
            scene.sim.release_locomotor(
                scene.lifter,
                true,
                &scene.rules,
                None,
                &mut FrameEffects::default(),
            );
            let entities = &scene.sim.substrate.entities;
            assert_eq!(entities.get(scene.lifter).unwrap().lift().target(), None);
            let miner = entities.get(scene.miner).unwrap();
            assert_eq!(miner.lift().source(), None);
            let dropped = deck && phobos;
            assert_eq!(miner.crash.is_crashing(), dropped, "{label}");
            assert_eq!(miner.seldom.drop_credit.being_manipulated(), dropped, "{label}");
            if dropped {
                scene.frame();
                // The crash has already applied the fall for this step
                // when the unit learns it is landing on a bridge.
                assert!(scene.state().3);
                assert_eq!(scene.listed(), None);
                scene.frame();
                assert_eq!(scene.listed(), Some(MovementLayer::Bridge));
            }
            assert!((0..360).any(|_| {
                scene.frame();
                !scene.state().0
            }), "{label}");
            let (miner, status) = scene.sim.substrate.entities.get_with_status(scene.miner).unwrap();
            assert!(!miner.crash.is_crashing(), "{label}");
            assert!(status.cell_marked(), "{label}");
            // A release without a fall can land on nearby open ground.
            if dropped {
                assert!(status.on_bridge());
            }
            assert_eq!(
                scene.sim.substrate.occupancy.listed_layer(
                    miner.position.rx(),
                    miner.position.ry(),
                    scene.miner,
                ),
                Some(place(status.on_bridge())),
                "{label}",
            );
        }
    }
}

#[test]
fn a_drop_can_cross_the_deck_during_descent() {
    use crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_DESCEND;

    let mut scene = Scene::new(lift_rules(true, ""), true);
    scene.sim.release_locomotor(
        scene.lifter,
        true,
        &scene.rules,
        None,
        &mut FrameEffects::default(),
    );
    // Set the incoming phase only. The live update must handle the fall,
    // return to descent and put the miner on the deck on its next step.
    let miner = scene.sim.substrate.entities.get_mut(scene.miner).unwrap();
    assert!(miner.crash.is_crashing());
    let jet = miner.locomotor.as_mut().unwrap().jumpjet_runtime_mut().unwrap();
    *jet = jet.clone().with_phase_for_test(STATE_DESCEND);
    scene.frame();
    let miner = scene.sim.substrate.entities.get(scene.miner).unwrap();
    assert_eq!(
        miner.locomotor.as_ref().unwrap().jumpjet_runtime().unwrap().phase(),
        STATE_DESCEND
    );
    assert!(scene.state().3);
    assert_eq!(scene.listed(), None);
    scene.frame();
    assert_eq!(scene.listed(), Some(MovementLayer::Bridge));
}
