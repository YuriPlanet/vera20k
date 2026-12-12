//! Factory registry (`ProductionState.factories`) tests from the `world` level,
//! where `Simulation::new`, `advance_tick`, `state_hash`, `set_logic_order_for_test`
//! and the snapshot API are reachable: sweep order, the state-hash fold, snapshot
//! round trips, the per-step charge against the house wallet, cancel refunds and
//! the delivery-gated queue advance.

use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::production::ProductionCategory;
use crate::sim::timer::CdTimer;
use crate::sim::world::Simulation;

/// Rules with a costed buildable vehicle (`GRIZZLY`, Cost 700) so the per-step charge
/// machine actually moves credits. `BEAG` (Cost 600) gives a second category for the
/// same-tick two-Begin ordering test.
fn vehicle_rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(
        // TechLevel=1 (not the unspecified 255 default) so the strip keeps the type;
        // GAWEAP (Factory=UnitType) is the factory FindFactory finds for it, matching
        // its Owner=.
        "[Countries]\n0=Americans\n\
         [VehicleTypes]\n0=GRIZZLY\n[AircraftTypes]\n0=BEAG\n\
         [BuildingTypes]\n0=GAWEAP\n\
         [GRIZZLY]\nCost=700\nStrength=300\nTechLevel=1\nOwner=Americans\n\
         [BEAG]\nCost=600\nStrength=200\nTechLevel=1\nOwner=Americans\n\
         [GAWEAP]\nStrength=1000\nFactory=UnitType\nOwner=Americans\n",
    ))
    .expect("vehicle rules parse")
}

/// Arm a build directly on the FactoryRegistry (the P5d queue-of-record). Replaces the
/// retired `insert_queue(queued_item(..))` pattern: `enqueue` creates-or-re-arms the
/// active build for `(owner, cat)`, or appends a `QueueEntry` to the FIFO tail when an
/// active object is already held (a second `arm` call with a higher `order`). The cost is
/// resolved from `rules` (0 for a type the rules lack).
fn arm(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    cat: ProductionCategory,
    ty: InternedId,
    order: u64,
) {
    let cost = sim.object_type(ty, rules).map_or(0, |o| o.cost.max(0));
    sim.test_parts_mut()
        .production
        .factories_mut()
        .test_enqueue_kernel(owner, cat, ty, order, cost);
}

// ===== P2 — Factory / FactoryRegistry shadow =====

/// The authority-flip inversion of `factory_registry_shadow_no_hash_change`: the
/// registry + economy statistics are now AUTHORITATIVE and hashed. Mutating each
/// newly-hashed field must move `state_hash()`.
#[test]
fn production_authoritative_hash_includes_factory_fields() {
    fn mid_build() -> Simulation {
        let mut sim = Simulation::new();
        let rules = vehicle_rules();
        let owner = {
            let parts = sim.test_parts_mut();
            let owner = parts.interner.intern("Americans");
            parts
                .houses
                .register(HouseState::new(owner, 0, None, true, 1_000_000, 10));
            owner
        };
        let ty = sim.test_parts_mut().interner.intern("GRIZZLY");
        arm(&mut sim, &rules, owner, ProductionCategory::Vehicle, ty, 1);
        sim
    }
    let base = mid_build().state_hash();

    type FMut = fn(&mut crate::sim::production::Factory);
    let factory_muts: [FMut; 7] = [
        |f| f.set_progress_for_test(f.progress() + 1),
        |f| f.set_balance_for_test(f.balance() + 1),
        |f| f.set_step_timer_for_test(CdTimer::started(123, f.step_timer().duration())),
        |f| f.set_step_timer_for_test(CdTimer::from_raw(f.step_timer().start_frame(), 5)),
        |f| f.set_on_hold_for_test(!f.on_hold()),
        |f| f.set_suspended_for_test(!f.suspended()),
        |f| f.set_step_rate_frames_for_test(f.step_rate_frames() + 1),
    ];
    for m in factory_muts {
        let mut sim = mid_build();
        m(sim
            .test_parts_mut()
            .production
            .factories_mut()
            .test_first_mut()
            .unwrap());
        assert_ne!(
            base,
            sim.state_hash(),
            "a newly-hashed Factory field must move the hash"
        );
    }

    type EMut = fn(&mut crate::sim::economy::Economy);
    let econ_muts: [EMut; 2] = [
        |e| e.set_spent_for_test(e.spent_credits() + 1),
        |e| e.set_score_for_test(e.score() + 1),
    ];
    for m in econ_muts {
        let mut sim = mid_build();
        let parts = sim.test_parts_mut();
        let owner = parts.interner.intern("Americans");
        m(parts.houses.get_mut(&owner).unwrap().economy_mut());
        assert_ne!(
            base,
            sim.state_hash(),
            "a hashed economy statistic must move the hash"
        );
    }
}

/// The authority-flip inversion of `snapshot_roundtrip_ignores_shadow`: the registry
/// is now serialized + hashed, so a mid-build factory survives save->load
/// bit-identically.
#[test]
fn snapshot_roundtrip_factory_registry() {
    let mut sim = Simulation::new();
    let rules = vehicle_rules();
    let (owner, ty, next) = {
        let parts = sim.test_parts_mut();
        let owner = parts.interner.intern("Americans");
        parts
            .houses
            .register(HouseState::new(owner, 0, None, true, 1_000_000, 10));
        let ty = parts.interner.intern("GRIZZLY");
        let next = parts.interner.intern("FV");
        (owner, ty, next)
    };
    arm(&mut sim, &rules, owner, ProductionCategory::Vehicle, ty, 1); // SEED arm: balance = full cost
    arm(
        &mut sim,
        &rules,
        owner,
        ProductionCategory::Vehicle,
        next,
        2,
    ); // a tail entry to round-trip
    // Give the build non-trivial authoritative progress/balance/stats to round-trip.
    {
        let parts = sim.test_parts_mut();
        let f = parts.production.factories_mut().test_first_mut().unwrap();
        f.set_progress_for_test(20);
        f.set_balance_for_test(300);
        f.set_step_timer_for_test(CdTimer::started(90, 12));
        parts
            .houses
            .get_mut(&owner)
            .unwrap()
            .economy_mut()
            .set_score_for_test(12_345);
        // Native in-scenario load resets Scenario RNG; isolate factory persistence
        // by comparing against that same post-load baseline.
        *parts.scenario_rng = crate::sim::rng::SimRng::new(0);
    }
    let before = sim.state_hash();

    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "test_map", 0);
    let loaded = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .expect("load")
        .sim;
    assert_eq!(
        loaded.state_hash(),
        before,
        "registry + economy stats round-trip bit-identically"
    );
}

// ===== P4 — FIFO queue =====

// ===== P5a — flip-prep (pure producers + temporal mint + inversion-readiness, hash-neutral) =====

// ===== P5b — the authority flip: real-wallet charge guards (end-to-end via advance_tick) =====

/// Lockstep determinism across the bump: two sims run the SAME scripted command stream
/// (two owners, two categories with distinct enqueue_orders, a same-tick two-Begin, and a
/// mid-stream cancel) and MUST produce an identical per-tick `state_hash` sequence. The
/// flip's near-term lockstep guard (the global replay/parity gate is the later P5c slice).
#[test]
fn factory_flip_determinism_over_scripted_commands() {
    fn run() -> Vec<u64> {
        let mut sim = Simulation::new();
        let rules = vehicle_rules();
        let (a, b, griz, beag) = {
            let parts = sim.test_parts_mut();
            let a = parts.interner.intern("Americans");
            let b = parts.interner.intern("Russians");
            parts
                .houses
                .register(HouseState::new(a, 0, None, true, 1_000_000, 10));
            parts
                .houses
                .register(HouseState::new(b, 1, None, true, 1_000_000, 10));
            let griz = parts.interner.intern("GRIZZLY");
            let beag = parts.interner.intern("BEAG");
            (a, b, griz, beag)
        };
        // Owner A: a Vehicle build (order 1) + an Aircraft build (order 2).
        arm(&mut sim, &rules, a, ProductionCategory::Vehicle, griz, 1);
        arm(&mut sim, &rules, a, ProductionCategory::Aircraft, beag, 2);
        // Owner B: a Vehicle build (order 3).
        arm(&mut sim, &rules, b, ProductionCategory::Vehicle, griz, 3);
        sim.test_parts_mut()
            .production
            .set_next_enqueue_order_for_test(4);

        (0..160)
            .map(|i| {
                if i == 10 {
                    // Cancel one of A's builds (the Aircraft) partway through.
                    let _ = crate::sim::production::cancel_production_for_owner(
                        &mut sim,
                        &rules,
                        "Americans",
                        crate::sim::production::ProductionCancellation::Type {
                            type_id: "BEAG".into(),
                            naval: false,
                        },
                        false,
                        &mut crate::sim::world::FrameEffects::default(),
                    );
                }
                sim.advance_tick(&[], Some(&rules), None, None, 67);
                sim.state_hash()
            })
            .collect()
    }
    assert_eq!(
        run(),
        run(),
        "the authority flip preserves lockstep determinism across the bump"
    );
}

/// Full-world save/reload continuation test with two factories competing for
/// the house's last credits:
/// - Both a Vehicle factory and an Infantry factory build equal-cost units
///   (530 credits = 10 credits per paid step over 53 paid steps, 0 on step 54).
/// - Both advance to progress 52 (10 credits remaining each), then the house
///   wallet is narrowed to exactly 10 credits right before the next due step.
/// - We save via `GameSnapshot::save`, reload via `GameSnapshot::load` +
///   `restore_player_world`, and resume both the reloaded and unsaved worlds
///   through real frames so lifecycle places the winning unit onto the map.
/// - Both enqueue orderings (Vehicle-first and Infantry-first) are verified so
///   winner selection proves persisted construction order rather than enum order.
#[test]
fn two_competing_factories_save_reload_continuation_for_last_credits() {
    use crate::sim::production::{PRODUCTION_STEPS, enqueue_by_type};
    use crate::sim::snapshot::{GameSnapshot, PlayerSaveCells};
    use crate::sim::world::{FrameEffects, SnapshotProcessState, TickLane, intern_rule_type_ids};

    crate::test_fixture::on_game_stack(|| {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\n\
             BuildSpeed=0.5\n\
             MultipleFactory=0.8\n\
             MaximumQueuedObjects=10\n\
             [Countries]\n0=Americans\n\
             [Americans]\nName=Americans\nSide=GDI\n\
             [Sides]\nGDI=Americans\n\
             [BuildingTypes]\n0=GAPOWR\n1=GAWEAP\n2=GAPILE\n\
             [VehicleTypes]\n0=MTNK\n\
             [InfantryTypes]\n0=E1\n\
             [GAPOWR]\nName=PowerPlant\nOwner=Americans\nCost=800\nStrength=750\nTechLevel=1\nPower=500\n\
             [GAWEAP]\nName=WarFactory\nOwner=Americans\nFactory=UnitType\nWeaponsFactory=yes\nCost=2000\nStrength=1000\nTechLevel=1\n\
             [GAPILE]\nName=Barracks\nOwner=Americans\nFactory=InfantryType\nCost=500\nStrength=500\nTechLevel=1\n\
             [MTNK]\nName=Grizzly\nOwner=Americans\nCost=530\nStrength=300\nTechLevel=1\nPrerequisite=GAWEAP\nSpeed=6\n\
             [E1]\nName=GI\nOwner=Americans\nCost=530\nStrength=125\nTechLevel=1\nPrerequisite=GAPILE\nSpeed=4\n\
             [Clear]\nBuildable=yes\nFloat=0%\n",
        ))
        .expect("competing factory rules parse");

        let step_one_frame = |sim: &mut Simulation, rules: &RuleSet, owner: InternedId| {
            let visits = sim.production().factories().strip_visits_for_test(owner);
            sim.advance_app_frame(
                &[],
                rules,
                67,
                TickLane::Ordinary,
                &mut FrameEffects::default().with_production_strip(&visits),
            )
            .expect("advance_app_frame");
        };

        for (first_type, first_cat, second_type, second_cat) in [
            (
                "MTNK",
                ProductionCategory::Vehicle,
                "E1",
                ProductionCategory::Infantry,
            ),
            (
                "E1",
                ProductionCategory::Infantry,
                "MTNK",
                ProductionCategory::Vehicle,
            ),
        ] {
            let mut sim = Simulation::with_seed(0x5052_4F44);
            intern_rule_type_ids(sim.test_parts_mut().interner, &rules);
            sim.resolve_type_handles(&rules);
            let owner = {
                let parts = sim.test_parts_mut();
                let owner = parts.interner.intern("Americans");
                parts
                    .houses
                    .register(HouseState::new(owner, 0, Some(owner), true, 10_000, 10));
                parts.session.set_current_house_for_test(Some(owner));
                owner
            };
            crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
            *sim.test_parts_mut().map.overlay_grid =
                Some(crate::sim::overlay_grid::OverlayGrid::new(32, 32));

            // Place power plant and both producer buildings on clear ground with
            // generous room for unit exit cells.
            sim.spawn_object("GAPOWR", "Americans", 5, 5, 0, &rules)
                .expect("spawn GAPOWR");
            sim.spawn_object("GAWEAP", "Americans", 10, 10, 0, &rules)
                .expect("spawn GAWEAP");
            sim.spawn_object("GAPILE", "Americans", 20, 10, 0, &rules)
                .expect("spawn GAPILE");

            // Advance one tick so power totals and factory tracking settle cleanly.
            step_one_frame(&mut sim, &rules, owner);

            enqueue_by_type(
                &mut sim,
                &rules,
                "Americans",
                first_type,
                &mut FrameEffects::default(),
                false,
            )
            .expect("enqueue first factory build");
            enqueue_by_type(
                &mut sim,
                &rules,
                "Americans",
                second_type,
                &mut FrameEffects::default(),
                false,
            )
            .expect("enqueue second factory build");

            let (first_entity, first_seq) = {
                let f = sim
                    .production()
                    .factories()
                    .view(owner, first_cat)
                    .expect("first factory exists");
                assert!(f.is_running(), "{first_type} factory must be running");
                (
                    f.object.expect("first held object").entity_id.expect("id"),
                    f.construction_order(),
                )
            };
            let (second_entity, second_seq) = {
                let f = sim
                    .production()
                    .factories()
                    .view(owner, second_cat)
                    .expect("second factory exists");
                assert!(f.is_running(), "{second_type} factory must be running");
                (
                    f.object.expect("second held object").entity_id.expect("id"),
                    f.construction_order(),
                )
            };
            assert!(
                first_seq < second_seq,
                "first enqueued factory ({first_type}) must precede second ({second_type}) in sweep order"
            );

            // Advance real frames until both factories reach progress 52 (one
            // 10-credit paid step left before stage 53, then free completion at 54).
            for _ in 0..500 {
                let p1 = sim
                    .production()
                    .factories()
                    .view(owner, first_cat)
                    .unwrap()
                    .progress;
                let p2 = sim
                    .production()
                    .factories()
                    .view(owner, second_cat)
                    .unwrap()
                    .progress;
                if p1 == 52 && p2 == 52 {
                    break;
                }
                step_one_frame(&mut sim, &rules, owner);
            }
            assert_eq!(
                sim.production()
                    .factories()
                    .view(owner, first_cat)
                    .unwrap()
                    .progress,
                52,
                "{first_type} must reach progress 52 before save"
            );
            assert_eq!(
                sim.production()
                    .factories()
                    .view(owner, second_cat)
                    .unwrap()
                    .progress,
                52,
                "{second_type} must reach progress 52 before save"
            );
            assert!(sim.entities().get(first_entity).unwrap().lifecycle.in_limbo());
            assert!(sim.entities().get(second_entity).unwrap().lifecycle.in_limbo());

            // Narrow the house wallet to the exact remaining cost of ONE final
            // paid step (10 credits), right before both factories advance.
            let last_step_cost = sim
                .production()
                .factories()
                .factory(crate::sim::production::FactoryHolder::House(
                    owner, first_cat,
                ))
                .unwrap()
                .balance();
            assert_eq!(last_step_cost, 10);
            assert_eq!(
                sim.production()
                    .factories()
                    .factory(crate::sim::production::FactoryHolder::House(
                        owner, second_cat,
                    ))
                    .unwrap()
                    .balance(),
                10
            );
            let spent_before = {
                let econ = sim
                    .houses_mut_for_test()
                    .get_mut(&owner)
                    .unwrap()
                    .economy_mut_for_test();
                econ.set_credits_for_test(last_step_cost);
                econ.spent_credits()
            };

            // Save right before the two factories compete for the last 10 credits.
            let terrain = sim.test_parts().map.resolved_terrain.as_ref().unwrap().clone();
            let saved_bytes = GameSnapshot::save(
                &sim,
                0,
                rules.simulation_config_hash(),
                "last_credits_competition",
                0,
            );

            // Reload into a fresh Simulation via the real player save restore path.
            let (mut reloaded, _) = GameSnapshot::load(&saved_bytes)
                .expect("load snapshot")
                .restore_player_world(
                    SnapshotProcessState::Live(&sim),
                    &rules,
                    terrain,
                    Default::default(),
                    PlayerSaveCells::FixtureBaseline,
                )
                .expect("restore player world");
            // Keep an unsaved reference world from the exact same pre-step state.
            let mut live_continue = sim;

            // Advance enough real frames for the winning factory to pay its
            // final 10 credits, reach stage 54, publish mobile PLACE, and have
            // lifecycle exit/place the winning unit onto the map.
            for _ in 0..80 {
                step_one_frame(&mut live_continue, &rules, owner);
                step_one_frame(&mut reloaded, &rules, owner);
                if !reloaded
                    .entities()
                    .get(first_entity)
                    .unwrap()
                    .lifecycle
                    .in_limbo()
                {
                    break;
                }
            }

            // 1. Verify which unit appeared on the map and which stayed in limbo.
            let winner_reloaded = reloaded.entities().get(first_entity).unwrap();
            let loser_reloaded = reloaded.entities().get(second_entity).unwrap();
            assert!(
                !winner_reloaded.lifecycle.in_limbo() && winner_reloaded.lifecycle.object_alive(),
                "order ({first_type} before {second_type}): winning unit {first_type} must appear on map after reload"
            );
            assert!(
                loser_reloaded.lifecycle.in_limbo(),
                "order ({first_type} before {second_type}): competing unit {second_type} must stay in limbo"
            );

            // 2. Verify what the house spent (exactly the last 10 credits).
            let reloaded_econ = reloaded.houses()[&owner].economy();
            assert_eq!(
                reloaded_econ.credits(),
                0,
                "order ({first_type} before {second_type}): house must spend its last credits"
            );
            assert_eq!(
                reloaded_econ.spent_credits(),
                spent_before + last_step_cost,
                "order ({first_type} before {second_type}): house must spend exactly one step"
            );

            // 3. Verify which factory progressed vs stalled on hold.
            assert!(
                reloaded
                    .production()
                    .factories()
                    .view(owner, first_cat)
                    .is_none_or(|f| f.object.is_none() || f.progress == PRODUCTION_STEPS),
                "order ({first_type} before {second_type}): winning factory must have completed and delivered"
            );
            let loser_factory = reloaded
                .production()
                .factories()
                .view(owner, second_cat)
                .expect("competing factory remains active and stalled");
            assert_eq!(
                loser_factory.progress, 52,
                "order ({first_type} before {second_type}): competing factory must not advance past 52"
            );
            assert!(
                loser_factory.on_hold,
                "order ({first_type} before {second_type}): competing factory must be on hold for funds"
            );
            assert_eq!(
                reloaded
                    .production()
                    .factories()
                    .factory(crate::sim::production::FactoryHolder::House(
                        owner, second_cat,
                    ))
                    .unwrap()
                    .balance(),
                last_step_cost
            );

            // 4. Verify reloaded continuation matches the unsaved live run.
            let live_econ = live_continue.houses()[&owner].economy();
            assert_eq!(reloaded_econ.credits(), live_econ.credits());
            assert_eq!(reloaded_econ.spent_credits(), live_econ.spent_credits());
            let winner_live = live_continue.entities().get(first_entity).unwrap();
            assert_eq!(
                winner_reloaded.lifecycle.in_limbo(),
                winner_live.lifecycle.in_limbo()
            );
            assert_eq!(
                (winner_reloaded.position.rx(), winner_reloaded.position.ry()),
                (winner_live.position.rx(), winner_live.position.ry())
            );
            assert_eq!(
                reloaded.production().factories(),
                live_continue.production().factories(),
                "order ({first_type} before {second_type}): reloaded factory state must match unsaved continuation"
            );
        }
    });
}
