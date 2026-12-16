//! Frame pipeline tests: game-speed and building on/off-line ingress, state-hash
//! interval selection, animation and particle frame boundaries, dying-infantry
//! completion, app frame output delivery and the runtime frame call order.

use super::*;
use crate::sim::world::lifecycle::reveal_particle_system;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::master_frame::take_frame_step_trace;
use crate::sim::world::sim_frame_upkeep::hash_state_every;
use crate::sim::world::sim_frame_upkeep::next_frame_hashes_state;
use crate::sim::world::sim_navigation_rebuild::rebuild_dynamic_navigation;
use crate::sim::world::world_commands::try_select_object;

fn game_speed_command_sim() -> (Simulation, crate::sim::intern::InternedId) {
    let mut sim = Simulation::with_seed(0x5EED_0001);
    hash_state_every(&mut sim.state_hash_interval, std::num::NonZeroU64::MIN);
    let owner = sim.interner.intern("Local");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 0, 10,
        ));
    (sim, owner)
}

#[test]
fn combatant_selection_ingress_precedes_destroy_and_is_not_replayed_at_tail() {
    // Original MainTick55D8AB/55D8B4 -> P5367F0/732280 commits Select
    // before Logic55DC9E. ObjectReceiveDamage5F57AF -> Foot4D9720 ->
    // ObjectDetach5F5280 then Deselect5F44A0 wins in that same frame.
    // Execute those owners at their phase boundaries; this supplies the
    // exact-zero input without claiming a full native fatal-hit execution.
    let (mut sim, owner) = game_speed_command_sim();
    let mut infantry = GameEntity::test_default(1, "E1", "Local", 30, 40);
    infantry.set_owner_for_test(owner);
    infantry.set_type_ref_for_test(sim.interner.intern("E1"));
    infantry.set_category_for_test(EntityCategory::Infantry);
    infantry.seldom.selection.set_selected_for_test(false);
    sim.substrate.entities.insert(infantry);
    let status = sim.substrate.entities.status_mut_for_test(1).unwrap();
    status.lifecycle_mut_for_test().set_object_alive_for_test(true);
    status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
    let commands = [CommandEnvelope::new(
        owner,
        1,
        Command::Select {
            entity_ids: vec![1],
            additive: false,
        },
    )];

    let ingress_count = sim.apply_due_frame_ingress_commands(
        &commands,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        1,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let selected_before_logic = sim
        .entities()
        .get(1)
        .unwrap()
        .seldom
        .selection
        .is_selected();
    sim.substrate
        .entities
        .health_mut_for_test(1)
        .unwrap()
        .set_for_test(0);
    sim.detach_all(1, true, UninitContext::default());
    assert!(
        !sim.entities()
            .get(1)
            .unwrap()
            .seldom
            .selection
            .is_selected()
    );
    let (tail_count, spawned) = sim.apply_due_commands(
        &commands,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        1,
        &mut crate::sim::world::FrameEffects::default(),
    );

    assert!(
        !sim.entities()
            .get(1)
            .unwrap()
            .seldom
            .selection
            .is_selected(),
        "an earlier selection must not undo same-frame Destroy/Deselect"
    );
    assert!(selected_before_logic, "local Select commits before Logic");
    assert_eq!((ingress_count, tail_count, spawned), (1, 0, false));
    assert!(sim.entities().is_object_alive(1));
    assert!(!sim.entities().in_limbo(1));
    // A distinct later real P remains admitted, as the executed native
    // infantry_health_zero_alive_true control pins. Do not add a health gate.
    assert!(try_select_object(
        &mut sim.substrate.entities,
        &sim.substrate.spawn_managers,
        &mut sim.substrate.call_follow_ups,
        &sim.interner,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &mut sim.lifecycle_outputs,
        &sim.houses,
        1,
        UninitContext::new(crate::rules::ruleset::RuleSet::empty_for_test())
    ));
    sim.apply_call_follow_ups_for_test(crate::rules::ruleset::RuleSet::empty_for_test());
    assert!(
        sim.entities()
            .get(1)
            .unwrap()
            .seldom
            .selection
            .is_selected()
    );
}

#[test]
fn game_speed_transition_applies_at_ingress_before_triggers_and_hash() {
    let (mut sim, owner) = game_speed_command_sim();
    let (mut control, _) = game_speed_command_sim();
    let command = CommandEnvelope::new(owner, 1, Command::SetGameSpeed { speed: 4 });

    let result = sim
        .advance_master_frame(
            &[command],
            crate::rules::ruleset::RuleSet::empty_for_test(),
            None,
            67,
            TickLane::Ordinary,
            false,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("fixture frame must complete")
        .into_tick();
    let control_result = control
        .advance_master_frame(
            &[],
            crate::rules::ruleset::RuleSet::empty_for_test(),
            None,
            67,
            TickLane::Ordinary,
            false,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("fixture frame must complete")
        .into_tick();

    assert!(result.frame_committed);
    assert_eq!(result.executed_commands, 1);
    assert_eq!(result.tick, control_result.tick);
    assert_eq!(sim.session.binary_frame(), control.session.binary_frame());
    assert_eq!(sim.session.game_options().game_speed, 4);
    assert_eq!(control.session.game_options().game_speed, 1);
    assert_ne!(result.state_hash, control_result.state_hash);
    assert_eq!(result.state_hash, Some(sim.state_hash()));
    let order = [
        FrameStep::SessionCommands,
        FrameStep::Triggers,
        FrameStep::TeamScript,
        FrameStep::DiskLasers,
        FrameStep::LightningStorm,
        FrameStep::LogicVector,
    ];
    let trace = take_frame_step_trace(&mut sim.frame_step_trace);
    let visited: Vec<_> = trace
        .into_iter()
        .filter(|step| order.contains(step))
        .collect();
    assert!(visited.starts_with(&order));
}

/// A launch hashes every frame and a test world none until the caller asks.
/// Then only a frame whose tick is a multiple of the interval hashes, and its
/// hash is the state's.
#[test]
fn a_state_hash_interval_selects_frames_by_tick() {
    let mut launched =
        Simulation::from_descriptor(&crate::sim::scenario_session::ScenarioDescriptor::default());
    let mut test_world = Simulation::with_seed(0x5EED_0001);
    for sim in [&mut launched, &mut test_world] {
        let owner = sim.interner.intern("Local");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, true, 0, 10,
            ));
    }
    let launched_first = launched.advance_tick(&[], None, None, None, 67);
    assert!(launched_first.frame_committed);
    assert_eq!(launched_first.state_hash, Some(launched.state_hash()));
    let mut sim = test_world;
    let first = sim.advance_tick(&[], None, None, None, 67);
    assert!(first.frame_committed);
    assert_eq!(first.state_hash, None);
    hash_state_every(
        &mut sim.state_hash_interval,
        std::num::NonZeroU64::new(3).unwrap(),
    );
    for step in 1..=6 {
        let foretold = next_frame_hashes_state(&sim.state_hash_interval, sim.session.tick());
        let result = sim.advance_tick(&[], None, None, None, 67);
        assert_eq!(
            result.tick,
            first.tick + step,
            "each frame advances the tick"
        );
        assert_eq!(
            foretold,
            result.state_hash.is_some(),
            "tick {} was foretold",
            result.tick
        );
        assert_eq!(
            result.state_hash,
            result.tick.is_multiple_of(3).then(|| sim.state_hash()),
            "tick {}",
            result.tick
        );
    }
}

/// A frame that ends the match hashes between intervals, so the replay log's
/// last frame carries the final state: here the frame an EXIT executes on.
#[test]
fn a_match_ending_frame_hashes_between_intervals() {
    let (mut sim, owner) = game_speed_command_sim();
    let interval = vera20k_sim_world::sim::replay::PLAY_HASH_INTERVAL;
    hash_state_every(&mut sim.state_hash_interval, interval);
    let committed = sim.advance_tick(&[], None, None, None, 67);
    assert!(committed.frame_committed);
    assert_eq!(committed.state_hash, None, "tick {}", committed.tick);

    let exit = CommandEnvelope::new(owner, committed.tick + 1, Command::ExitMatch);
    let ended = sim.advance_tick(&[exit], None, None, None, 67);
    assert_eq!(ended.executed_commands, 1);
    assert!(!ended.frame_committed);
    // It keeps the last committed tick, which is off the interval.
    assert_eq!(ended.tick, committed.tick);
    assert_eq!(ended.state_hash, Some(sim.state_hash()));
}

fn particle_frame_boundary_fixture(frame_count: u16) -> (Simulation, RuleSet) {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nWindDirection=1\n[Particles]\n0=SmokeP\n\
         [SmokeP]\nBehavesLike=Smoke\nImage=SMOKEIMG\nStateAIAdvance=1\n\
         EndStateAI=2\nDeleteOnStateLimit=yes\nMaxEC=100\n\
         [ParticleSystems]\n0=SmokeSys\n\
         [SmokeSys]\nBehavesLike=Smoke\nHoldsWhat=SmokeP\nSpawns=no\n\
         Lifetime=100\nParticleCap=10\n",
    ))
    .expect("particle boundary rules");
    rules.set_effect_frame_count_for_test("SMOKEIMG", frame_count, frame_count);

    let mut sim = Simulation::with_seed(0xEFFE_C705);
    hash_state_every(&mut sim.state_hash_interval, std::num::NonZeroU64::MIN);
    let stable_id = sim.substrate.allocate_stable_id();
    let particle = Particle::new(
        ParticleTypeId(0),
        IVec3::ZERO,
        IVec3::ZERO,
        &rules,
        &mut sim.substrate,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.alpha_shapes,
    );
    sim.substrate.particle_systems.insert({
        let mut system =
            ParticleSystem::test_fixture(stable_id, ParticleSystemTypeId(0), IVec3::ZERO);
        system.set_particles_for_test(vec![particle]);
        system.set_lifetime_for_test(100);
        system.set_facing_for_test(0);
        system.set_done_spawning_for_test(true);
        system
    });
    assert!(reveal_particle_system(
        &mut sim.substrate,
        &mut sim.terrain_objects,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        &mut sim.waves,
        sim.map.smudge_grid.as_ref(),
        stable_id
    ));
    (sim, rules)
}

#[test]
fn app_and_headless_frames_hash_identically_for_particle_frame_timing() {
    let (mut app_sim, rules) = particle_frame_boundary_fixture(5);
    let (mut headless_sim, _) = particle_frame_boundary_fixture(5);

    for frame in 1..=4 {
        let app = app_sim
            .advance_app_frame(
                &[],
                &rules,
                67,
                TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("fixture frame must complete");
        let headless = headless_sim.advance_tick(&[], Some(&rules), None, None, 67);

        assert!(app.tick.frame_committed && headless.frame_committed);
        assert_eq!(app.tick.state_hash, headless.state_hash, "frame {frame}");
        assert_eq!(
            app_sim.state_hash(),
            headless_sim.state_hash(),
            "frame {frame}"
        );
        let app_particles = app_sim
            .particle_systems()
            .iter()
            .next()
            .map(|(_, system)| system.particles().len())
            .unwrap_or(0);
        let headless_particles = headless_sim
            .particle_systems()
            .iter()
            .next()
            .map(|(_, system)| system.particles().len())
            .unwrap_or(0);
        assert_eq!(app_particles, headless_particles, "frame {frame}");
        if frame == 4 {
            assert_eq!(app_particles, 0, "native UID cadence retires by frame4");
        }
    }
}

#[test]
fn app_frame_output_transfers_pre_tick_sound_exactly_once_without_hash_change() {
    let mut sim = Simulation::new();
    hash_state_every(&mut sim.state_hash_interval, std::num::NonZeroU64::MIN);
    sim.sound_events.emit(SimSoundEvent::AnimationStarted {
        anim_id: 9,
        sound_id: crate::rules::ruleset::SoundName::Unlisted("WaterfallLoop".into()),
        world: crate::sim::anim_class::AnimWorldCoord {
            x: 128,
            y: 128,
            z: 0,
        },
    });

    let first = sim
        .advance_app_frame(
            &[],
            crate::rules::ruleset::RuleSet::empty_for_test(),
            67,
            TickLane::Ordinary,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("fixture frame must complete");
    assert!(matches!(
        first.sound_events.as_slice(),
        [SimSoundEvent::AnimationStarted { anim_id: 9, .. }]
    ));
    assert_eq!(first.tick.state_hash, Some(sim.state_hash()));

    let second = sim
        .advance_app_frame(
            &[],
            crate::rules::ruleset::RuleSet::empty_for_test(),
            67,
            TickLane::Ordinary,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("fixture frame must complete");
    assert!(second.sound_events.is_empty());
    assert_eq!(second.tick.state_hash, Some(sim.state_hash()));
}

#[test]
fn terminal_app_frame_finalizes_overlay_updates_before_hash() {
    let ini = IniFile::from_str(
        "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
         [OverlayTypes]\n0=ORE\n1=WALL\n\
         [ORE]\nTiberium=yes\n[WALL]\nWall=yes\nStrength=100\n",
    );
    let rules = RuleSet::from_ini(&ini).expect("terminal overlay rules");
    let mut terrain = gsi_04_10_clear_terrain(2, 1);
    terrain
        .cell_mut_for_test(0, 0)
        .expect("terrain cell")
        .slope_type = 5;

    let mut sim = Simulation::new();
    sim.map.resolved_terrain = Some(terrain);
    sim.map.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(2, 1));
    assert!(rebuild_dynamic_navigation(
        sim.playfield_bounds(),
        &sim.substrate.entities,
        &sim.interner,
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        &mut sim.map.structure_navigation_cells,
        sim.map.resolved_terrain.as_ref(),
        sim.map.bridge_state.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &rules
    ));
    {
        let grid = sim.map.overlay_grid.as_mut().expect("overlay grid");
        grid.place_overlay(0, 0, 0, 3);
        grid.place_overlay(1, 0, 1, 7);
    }
    let owner = insert_house_with_counts(&mut sim, "Americans", 1, 1);
    let exit = CommandEnvelope::new(owner, 1, Command::ExitMatch);

    let output = sim
        .advance_app_frame(
            &[exit],
            &rules,
            67,
            TickLane::Ordinary,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("fixture frame must complete");
    assert!(!output.tick.frame_committed);
    assert_eq!(output.overlay_updates.len(), 1);
    assert_eq!(
        (
            output.overlay_updates[0].rx,
            output.overlay_updates[0].ry,
            output.overlay_updates[0].overlay_id,
            output.overlay_updates[0].frame,
        ),
        (1, 0, 1, 7)
    );
    assert_eq!(
        sim.map
            .overlay_grid
            .as_ref()
            .expect("overlay grid")
            .cell(0, 0)
            .overlay_id,
        None
    );
    assert!(
        !sim.path_grid()
            .expect("terminal navigation")
            .is_walkable(1, 0)
    );
    assert_eq!(output.tick.state_hash, Some(sim.state_hash()));

    let next = sim
        .advance_app_frame(
            &[],
            &rules,
            67,
            TickLane::Ordinary,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("fixture frame must complete");
    assert!(!next.tick.frame_committed);
    assert!(next.overlay_updates.is_empty());
}

#[test]
fn mission_host_counter_changes_state_hash() {
    // `mission` is folded into world_hash, so the host's per-object AI-counter
    // tick DOES move the lockstep hash — the mission state is live hashed
    // state, not a shadow.
    let mut sim = Simulation::new();
    sim.substrate
        .entities
        .insert(GameEntity::test_default(1, "E1", "Americans", 3, 3));
    sim.interner = crate::sim::intern::test_interner();
    set_logic_order_for_test(
        &mut sim.substrate,
        &mut sim.terrain_objects,
        &mut sim.projectiles,
        &mut sim.waves,
        sim.map.smudge_grid.as_ref(),
        vec![1],
    );
    let before = sim.state_hash();
    sim.object_ai_stage(None);
    let after = sim.state_hash();
    assert_ne!(
        before, after,
        "the host counter tick must perturb the state hash (mission is folded)"
    );
    assert_eq!(
        sim.substrate.entities.mission_ai_counter(1).unwrap(),
        1,
        "object_ai_stage actually ran (AI counter advanced)"
    );
}
