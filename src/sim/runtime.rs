//! Construction and frame API around Simulation and its bound match resources.
//!
//! App, headless and replay execution use SimRuntime. SimResources binds the
//! rules (including ART and overlay types) and the base terrain template;
//! advance_frame reads these without caller-substituted per-frame resources.
//! Simulation owns live mutable terrain and gameplay state, including the
//! trigger runtime's definitions, which it reads from the map once at
//! scenario init.
//! SimView provides immutable access for presentation and diagnostics.
//!
//! Dependency rules: part of sim/; never depends on render/, ui/,
//! audio/ or net/.

use crate::map::resolved_terrain::{ResolvedTerrainGrid, TerrainTileAnimation};
use crate::rules::rule_policy::RulePolicy;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::scalar_delete_load_terrain_anims;
use crate::sim::anim_class::{AnimDrawRuntime, AnimWorldCoord};
use crate::sim::campaign_carry_over::restore_stage_carry_over;
use crate::sim::components::AnimClassSpawnDescriptor;
use crate::sim::native_identity::next_native_load_id;
use crate::sim::native_identity::take_native_map_tubes_receipt;
pub use crate::sim::scenario_post_map::ScenarioPurpose;
use crate::sim::trigger_runtime::classify_map_triggers;
use crate::sim::trigger_runtime::initialize_trigger_definitions;
use crate::sim::trigger_runtime::install_authored_cell_trigger_tags;
use crate::sim::trigger_runtime::trigger_definitions_prepared;
use crate::sim::world::Simulation;
use crate::sim::world::control_projection;
use crate::sim::world::install_bridge_runtime;
use crate::sim::world::install_control_grants;
use crate::sim::world::install_smudge_grid;

/// Per-match resource inputs bound at construction and read during frame advancement.
pub struct SimResources {
    /// The immutable base resolved-terrain template: source-derived, used for
    /// static rendering and snapshot restore. Never the live runtime grid -
    /// the simulation owns and rebuilds its own live resolved terrain (F08
    /// naming, bound as an F07 cone).
    pub terrain_template: Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    /// The complete immutable match rules, including their ART and overlay types.
    pub rules: crate::rules::ruleset::RuleSet,
}

impl SimResources {
    /// Bind the Rules projection that owns the match's overlay types.
    pub fn new(rules: RuleSet) -> Self {
        Self {
            rules,
            terrain_template: None,
        }
    }

    /// Empty pre-bind resources for fixture and fallback construction.
    pub fn empty() -> Self {
        Self::new(
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "",
            ))
            .expect("empty rules parse"),
        )
    }
}

/// The runtime owner: one deterministic simulation plus its bound resources.
/// Not `Clone`: drawing reads a copy without the objects
/// ([`SimRuntime::presentation_copy`]), never a whole one.
pub struct SimRuntime {
    pub simulation: Simulation,
    /// Immutable once a match is loaded: the presentation copy of the world
    /// holds them too (docs/en/sim-thread.md); writes go through
    /// [`Self::resources_mut`].
    pub resources: std::sync::Arc<SimResources>,
}

// docs/en/sim-thread.md moves the runtime onto its own thread; it must stay Send.
const _: () = {
    const fn assert_send<T: Send>() {}
    assert_send::<SimRuntime>();
};

impl SimRuntime {
    /// Rules writes require exclusive ownership. Release presentation
    /// copies, bound checkpoints and other runs sharing these inputs first.
    pub fn resources_mut(&mut self) -> &mut SimResources {
        std::sync::Arc::get_mut(&mut self.resources)
            .expect("a Rules write requires exclusive ownership of the match resources")
    }

    /// Test adapter for an existing simulation with empty resource inputs.
    #[cfg(any(test, feature = "test-support"))]
    pub fn from_simulation(simulation: Simulation) -> Self {
        Self {
            simulation,
            resources: std::sync::Arc::new(SimResources::empty()),
        }
    }

    /// The world without its objects, for drawing while this runtime ticks
    /// elsewhere ([`Simulation::presentation_copy`], `reuse` the last one).
    /// It holds the same immutable resources: the rules and the terrain
    /// template, which nothing writes once a match is loaded.
    pub fn presentation_copy(
        &mut self,
        viewer: Option<crate::sim::intern::InternedId>,
        reuse: Option<Simulation>,
    ) -> SimRuntime {
        SimRuntime {
            simulation: self.simulation.presentation_copy(viewer, reuse),
            resources: self.resources.clone(),
        }
    }

    /// Static drawing normally reads the base grid. A map picture has just
    /// one, never advanced, so it can use that grid for slopes, lighting
    /// and ore effects without allocating a restore template.
    pub fn presentation_terrain(&self) -> Option<&ResolvedTerrainGrid> {
        self.resources
            .terrain_template
            .as_ref()
            .or_else(|| self.simulation.resolved_terrain())
    }

    /// Immutable read facade for presentation and diagnostics.
    pub fn view(&self) -> SimView<'_> {
        SimView {
            simulation: &self.simulation,
        }
    }
}

/// Immutable borrow facade over simulation state for presentation and diagnostics.
pub struct SimView<'a> {
    simulation: &'a Simulation,
}

impl<'a> SimView<'a> {
    /// Full immutable state access for consumers without a narrower view method.
    pub fn simulation(&self) -> &'a Simulation {
        self.simulation
    }

    pub fn interner(&self) -> &'a crate::sim::intern::StringInterner {
        &self.simulation.interner
    }

    pub fn entities(&self) -> &'a crate::sim::entity_store::EntityStore {
        self.simulation.entities()
    }

    pub fn control_projection(&self) -> crate::sim::world::ControlProjection<'a> {
        control_projection(&self.simulation.session, &self.simulation.houses)
    }

    pub fn session(&self) -> &'a crate::sim::scenario_session::ScenarioSession {
        &self.simulation.session
    }

    pub fn fog(&self) -> &'a crate::sim::vision::FogState {
        &self.simulation.fog
    }

    /// The houses' ally graph, which fog and visibility questions ask.
    pub fn house_alliances(&self) -> &'a crate::sim::house_diplomacy::HouseAlliances {
        &self.simulation.house_alliances
    }

    pub fn houses(&self) -> &'a crate::sim::houses::Houses {
        &self.simulation.houses
    }

    /// Whether `FogOfWar` concealment applies to `viewer` (false for defeated
    /// houses and seated observers).
    pub fn effective_fog_of_war(&self, viewer: Option<crate::sim::intern::InternedId>) -> bool {
        self.simulation.effective_fog_of_war(viewer)
    }

    pub fn resolved_terrain(
        &self,
    ) -> Option<&'a crate::map::resolved_terrain::ResolvedTerrainGrid> {
        self.simulation.map.resolved_terrain.as_ref()
    }

    pub fn overlay_grid(&self) -> Option<&'a crate::sim::overlay_grid::OverlayGrid> {
        self.simulation.map.overlay_grid.as_ref()
    }

    pub fn display_layers(&self) -> &'a super::world::display_layers::DisplayLayers {
        self.simulation.display_layers()
    }

    /// Current normalized MapClass LocalSize authority plus the generation of
    /// successful trigger-action-40 writers that rebuilt radar/scroll state.
    pub fn playfield_authority(&self) -> (Option<crate::map::playfield::PlayfieldBounds>, u64) {
        (
            self.simulation.playfield_bounds(),
            self.simulation.playfield_revision(),
        )
    }
}

impl SimRuntime {
    /// Whether [`Self::take_radar_terrain_dirty`] would hand any cell over.
    pub fn has_radar_terrain_dirty(&self) -> bool {
        !self.simulation.dirty_cells.radar().is_empty()
    }

    /// Take the pending radar-terrain batch for the client's minimap backlog
    /// ([`DirtyCells::take_radar`](crate::sim::dirty_cells::DirtyCells::take_radar)).
    /// The marks are presentation handoff state, not saved or hashed, so
    /// draining them cannot change lockstep state.
    pub fn take_radar_terrain_dirty(&mut self) -> Vec<(u16, u16)> {
        self.simulation.dirty_cells.take_radar()
    }

    pub fn has_radar_visibility_marks(&self) -> bool {
        self.simulation.dirty_cells.has_radar_visibility()
            || self.simulation.fog().has_radar_refreshes()
    }

    pub fn take_radar_visibility_marks(&mut self) -> crate::sim::dirty_cells::RadarVisibilityMarks {
        let mut marks = self.simulation.dirty_cells.take_radar_visibility();
        if self.simulation.fog.has_radar_refreshes() {
            marks.add_refreshes(self.simulation.fog.take_radar_refreshes());
        }
        marks
    }

    /// One Ordinary-lane frame for side binaries (parity-digest, sim-bench):
    /// the same bound-resource transaction as `advance_frame`, with the
    /// crate-private frame output discarded so no internal type goes public.
    /// Returns the multiplayer sync checksum a multiplayer-route frame stored
    /// (a frame whose checksum fails fails the frame), `None` on other routes.
    pub fn advance_frame_for_tooling(
        &mut self,
        commands: &[crate::sim::command::CommandEnvelope],
        tick_ms: u32,
    ) -> Result<Option<u32>, crate::sim::world::FrameAdvanceError> {
        self.advance_frame(
            commands,
            tick_ms,
            crate::sim::world::TickLane::Ordinary,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .map(|output| {
            output
                .multiplayer_checksum
                .and_then(|sync| sync.checksum.ok())
                .map(|frame| frame.value)
        })
    }

    fn attach_canonical_for_frame(&self) -> crate::map::resolved_terrain::CanonicalAttachRun {
        let dummy = self.simulation.effective_shared_cell_dummy();
        debug_assert!(
            !dummy.detached_on_this_thread(),
            "a simulation frame ran inside a detached run of its Dummy"
        );
        dummy.attach_canonical()
    }

    /// The production frame transaction: advance one lane-tagged frame using
    /// the bound immutable resources. Callers cannot substitute rules, maps,
    /// registries, definitions, or navigation (the simulation pins its own
    /// canonical path snapshot internally).
    pub fn advance_frame(
        &mut self,
        commands: &[crate::sim::command::CommandEnvelope],
        tick_ms: u32,
        lane: crate::sim::world::TickLane,
        effects: &mut crate::sim::world::FrameEffects<'_>,
    ) -> Result<crate::sim::world::SimFrameOutput, crate::sim::world::FrameAdvanceError> {
        let _canonical = self.attach_canonical_for_frame();
        self.simulation
            .advance_app_frame(commands, &self.resources.rules, tick_ms, lane, effects)
    }
    pub fn resume_outcome_wait(
        &mut self,
        effects: &mut crate::sim::world::FrameEffects<'_>,
    ) -> Result<crate::sim::world::SimFrameOutput, crate::sim::world::FrameAdvanceError> {
        let _canonical = self.attach_canonical_for_frame();
        self.simulation
            .resume_outcome_wait(&self.resources.rules, effects)
    }

    pub fn resume_after_trigger_movie(
        &mut self,
        effects: &mut crate::sim::world::FrameEffects<'_>,
    ) -> Result<crate::sim::world::SimFrameOutput, crate::sim::world::FrameAdvanceError> {
        let _canonical = self.attach_canonical_for_frame();
        self.simulation
            .resume_after_trigger_movie(&self.resources.rules, effects)
    }

    /// With the display lost, finish this frame before taking the recovery
    /// save. Further movies in its action list return immediately.
    pub fn finish_trigger_movie_for_recovery(
        &mut self,
    ) -> Result<(), crate::sim::world::FrameAdvanceError> {
        if self.simulation.trigger_movie_waiting() {
            self.resume_after_trigger_movie(&mut crate::sim::world::FrameEffects::empty())?;
        }
        Ok(())
    }

    /// Complete a frame suspended by a checksum modal, using the same bound
    /// resources and without re-entering Logic or synchronized dispatch.
    pub fn resume_after_network_failure(
        &mut self,
        effects: &mut crate::sim::world::FrameEffects<'_>,
    ) -> Result<crate::sim::world::SimFrameOutput, crate::sim::world::FrameAdvanceError> {
        let _canonical = self.attach_canonical_for_frame();
        self.simulation
            .resume_after_network_failure(&self.resources.rules, effects)
    }

    pub fn resume_network_wait(
        &mut self,
        effects: &mut crate::sim::world::FrameEffects<'_>,
    ) -> Result<crate::sim::world::SimFrameOutput, crate::sim::world::FrameAdvanceError> {
        let _canonical = self.attach_canonical_for_frame();
        self.simulation
            .resume_network_wait(&self.resources.rules, effects)
    }

    pub fn leave_network_wait(
        &mut self,
        effects: &mut crate::sim::world::FrameEffects<'_>,
    ) -> Result<crate::sim::world::SimFrameOutput, crate::sim::world::FrameAdvanceError> {
        let _canonical = self.attach_canonical_for_frame();
        self.simulation
            .leave_network_wait(&self.resources.rules, effects)
    }
}

#[cfg(any(test, feature = "test-support"))]
impl SimRuntime {
    /// Call the existing command receiver with this runtime's bound resources.
    /// Component fixtures can exercise an AI receiver without originating a
    /// player event; this deliberately bypasses EventClass queue admission.
    pub fn apply_command_for_test(
        &mut self,
        owner: &str,
        command: &crate::sim::command::Command,
    ) -> bool {
        self.simulation
            .apply_command_with_overlays(
                crate::sim::command::CommandSender::Player(None),
                owner,
                command,
                &self.resources.rules,
                Some(self.resources.rules.overlay_registry()),
                &mut crate::sim::world::FrameEffects::default(),
            )
            .is_ok()
    }

    /// Replace a same-content restored simulation in place. Resource ownership
    /// never changes and callers must already have a running match.
    pub fn replace_simulation(&mut self, simulation: Simulation) {
        self.simulation = simulation;
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;

    #[test]
    fn staged_trigger_state_reaches_bound_frames_and_survives_restore() {
        use crate::sim::snapshot::GameSnapshot;
        use crate::sim::trigger_runtime::TriggerEffect;
        use crate::sim::world::TickLane;

        let map = crate::map::map_file::MapFile::from_bytes(
            b"[Map]\nTheater=TEMPERATE\nSize=0,0,40,40\nLocalSize=2,2,36,32\n\
              [IsoMapPack5]\n1=CAAEABUAAAAAEQAA\n\
              [VariableNames]\n9=Ready,1\n\
              [Triggers]\nREADY=Neutral,<none>,Ready,0,1,1,1,0\nDISABLED=Neutral,<none>,Disabled,1,1,1,1,0\n\
              [Tags]\nTREADY=0,Ready,READY\nTDISABLED=0,Disabled,DISABLED\n\
              [Events]\nREADY=1,36,0,9\nDISABLED=1,47,0,0\n\
              [Actions]\nREADY=1,46,0,0,0,0,0,0,A\nDISABLED=1,46,0,0,0,0,0,0,B\n",
        ).expect("authored trigger map");
        let mut sim = Simulation::new();
        let terrain =
            crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(0, 0, Vec::new());
        populate_staged_fixture(
            &mut sim,
            &map,
            &terrain,
            "TEMPERATE",
            crate::rules::ruleset::RuleSet::empty_for_test(),
            None,
            None,
            crate::map::basic::BridgeDestroyabilityMode::CampaignOrEditor,
            &crate::sim::scenario_session::ScenarioDescriptor::default(),
            None,
            |_| {},
        )
        .expect("shared fresh-map construction");
        let mut runtime = SimRuntime::from_simulation(sim);
        let before_first_frame = GameSnapshot::save(&runtime.simulation, 0, 0, "trigger_owner", 0);
        let run = |runtime: &mut SimRuntime| {
            runtime
                .advance_frame(
                    &[],
                    67,
                    TickLane::Ordinary,
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .expect("bound production frame")
                .trigger_effects
        };
        let expected = vec![
            TriggerEffect::CancelPlacementModes,
            TriggerEffect::InputLockChanged {
                locked: true,
                was_locked: false,
            },
        ];
        assert_eq!(run(&mut runtime), expected);
        let after_first_frame = GameSnapshot::save(&runtime.simulation, 0, 0, "trigger_owner", 0);

        // The replacement owns saved state; retained resources must not seed
        // defaults or replay already executed one-shot actions during handoff.
        let mut restored = GameSnapshot::load(&after_first_frame).unwrap().sim;
        restored.restore_after_snapshot_load().unwrap();
        runtime.replace_simulation(restored);
        assert!(run(&mut runtime).is_empty());
        let mut restored = GameSnapshot::load(&before_first_frame).unwrap().sim;
        restored.restore_after_snapshot_load().unwrap();
        runtime.replace_simulation(restored);
        assert_eq!(run(&mut runtime), expected);
    }

    #[test]
    fn staged_campaign_selects_current_house_after_roster_construction() {
        let map = crate::map::map_file::MapFile::from_bytes(
            b"[Map]\nTheater=TEMPERATE\nSize=0,0,40,40\nLocalSize=2,2,36,32\n[Basic]\nPlayer=Alpha\n[Houses]\n7=Zulu\n2=Alpha\n[Zulu]\n[Alpha]\n[IsoMapPack5]\n1=CAAEABUAAAAAEQAA\n",
        ).expect("minimal authored map");
        let roster = crate::map::houses::parse_house_roster(&map.ini, &[], None);
        let descriptor = crate::sim::scenario_session::ScenarioDescriptor::default();
        let mut sim = Simulation::new();
        sim.interner.intern("alpha");
        let terrain =
            crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(0, 0, Vec::new());
        populate_staged_fixture(
            &mut sim,
            &map,
            &terrain,
            "TEMPERATE",
            crate::rules::ruleset::RuleSet::empty_for_test(),
            None,
            None,
            crate::map::basic::BridgeDestroyabilityMode::CampaignOrEditor,
            &descriptor,
            None,
            |sim| {
                crate::sim::scenario_bootstrap::initialize_map_roster_houses(
                    sim,
                    &roster,
                    crate::rules::ruleset::RuleSet::empty_for_test(),
                    None,
                );
                crate::sim::scenario_bootstrap::initialize_campaign_current_house(
                    &mut sim.session,
                    &mut sim.houses,
                    &map.ini,
                );
            },
        )
        .expect("staged map-roster construction");
        let selected = sim.interner.get("Alpha").unwrap();
        assert_eq!(sim.session.current_house(), Some(selected));
        assert!(sim.houses[&selected].is_human() && sim.houses[&selected].player_control());
        let first = sim.interner.get("Zulu").unwrap();
        assert_eq!(sim.houses.order(), [first, selected]);
        assert!(!sim.houses[&first].is_human() && !sim.houses[&first].player_control());
    }

    /// F07 matrix: the runtime always uses bound navigation and resources —
    /// both production install paths keep the match resources. The map-load
    /// install binds them from the load result; the in-scenario restore path
    /// (quickload / save-load panel) must CARRY the surviving resources, not
    /// rebind empty ones.
    #[test]
    fn runtime_always_uses_bound_navigation_and_resources() {
        let mut saved = Simulation::new();
        let mut waypoints = std::collections::HashMap::new();
        waypoints.insert(
            0,
            crate::map::waypoints::Waypoint {
                index: 0,
                rx: 93,
                ry: 106,
            },
        );
        waypoints.insert(
            701,
            crate::map::waypoints::Waypoint {
                index: 701,
                rx: 122,
                ry: 135,
            },
        );
        saved.session.install_waypoints(&waypoints);
        let mut original = SimRuntime {
            simulation: Simulation::new(),
            resources: std::sync::Arc::new(SimResources::empty()),
        };

        original.replace_simulation(saved);
        let rebound = original;
        assert_eq!(
            rebound.simulation.session.waypoint_cell(0),
            Some((93, 106)),
            "restore must retain the saved Scenario waypoint authority"
        );
        assert_eq!(
            rebound.simulation.session.waypoint_cell(701),
            Some((122, 135))
        );
    }

    /// The crate regeneration rung is guarded in the master frame by
    /// `if let Some(overlay_registry)`, a Rust availability gate with no native
    /// counterpart. Prove the SOLE production frame entry point always binds
    /// one, so that gate can never silently disable
    /// `MapClass__UpdateCrateRegenTimers @ 0x0056BBE0` in a real match.
    #[test]
    fn crate_regen_rung_runs_in_every_production_frame() {
        use crate::sim::crates::CrateSlot;
        use crate::sim::crates::tests::{crate_ruleset, sim_with_grid};

        let mut simulation = sim_with_grid(0x62);
        simulation.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        simulation.session.game_options_mut_for_test().crates = true;
        let due = CrateSlot {
            start_frame: -1,
            aux: 0,
            duration: 0,
            cell_x: 15,
            cell_y: 15,
        };
        *simulation
            .crate_authority_mut_for_test()
            .slot_mut_for_test(0) = due;

        let mut runtime = SimRuntime {
            simulation,
            resources: std::sync::Arc::new(SimResources::new(crate_ruleset(""))),
        };

        let _ = runtime
            .advance_frame(
                &[],
                33,
                crate::sim::world::TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("fixture frame must complete");

        assert_ne!(
            runtime.simulation.crate_authority().slots()[0],
            due,
            "SimRuntime::advance_frame must reach the crate regeneration rung"
        );
    }

    #[test]
    fn gsi_04_12_generated_funnel_projects_preconsumed_words_without_scenario_draw() {
        use crate::map::entities::{EntityCategory, MapEntity};
        use crate::rules::ini_parser::IniFile;
        use crate::sim::game_entity::GeneratedTechnoInit;
        use crate::sim::world::GeneratedTechnoInitTable;

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=MTNK\n\n[MTNK]\nStrength=300\nSpeed=6\n",
        ))
        .expect("generated projection rules");
        let entity = MapEntity {
            owner: "Americans".to_string(),
            type_id: "MTNK".to_string(),
            health: 256,
            cell_x: 7,
            cell_y: 9,
            facing: 0,
            category: EntityCategory::Unit,
            sub_cell: 0,
            veterancy: Some(0),
            high: false,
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
        let inits = GeneratedTechnoInitTable::try_new([GeneratedTechnoInit {
            entity_index: 0,
            techno_type: "MTNK".to_string(),
            cell: (7, 9),
            techno_ctor_random_word: 0xA55A,
            native_unique_id: 0,
        }])
        .expect("one exact generated binding");
        let mut sim = Simulation::with_seed(0xC701_0412);
        let owner = sim.interner.intern("Americans");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, true, 0, 10,
            ));
        let before = sim.scenario_rng.logical_state();

        assert_eq!(
            project_map_entities(&mut sim, &[entity], &rules, None, None, Some(&inits),)
                .expect("generated funnel projection"),
            1
        );
        assert_eq!(sim.scenario_rng.logical_state(), before);
        assert_eq!(
            sim.entities()
                .values()
                .next()
                .expect("projected MTNK")
                .techno_ctor_random_word(),
            0xA55A
        );
    }

    fn retail_generated_terrain_fixture() -> Option<(Simulation, RuleSet, u32)> {
        use crate::map::construction_trace::{RmgConstructionPhase, RmgConstructionTrace};
        use crate::map::map_file::MapFile;
        use crate::sim::native_identity::build_noncampaign_fresh_id_prefix;
        use crate::sim::overlay_grid::OverlayGrid;
        use crate::sim::scenario_session::ScenarioDescriptor;

        let battle = crate::rules::retail_ini_fixture::retail_battle_rules()?;
        let rules = battle.rules;
        let overlays = rules.overlay_registry();
        let map = MapFile::from_bytes(
            b"[Map]\nTheater=TEMPERATE\nSize=0,0,40,40\nLocalSize=2,2,36,32\n\
              [Basic]\nNewINIFormat=4\n\
              [Terrain]\n40040=TIBTRE01\n40042=TREE01\n\
              [Structures]\n0=Neutral,CABHUT,256,30,30,0,None\n\
              [IsoMapPack5]\n1=CAAEABUAAAAAEQAA\n",
        )
        .expect("generated-map-shaped input");
        let descriptor = ScenarioDescriptor {
            map_width: 80,
            map_height: 80,
            ..Default::default()
        };
        let mut sim = Simulation::from_descriptor(&descriptor);
        // Isolate the actual map-read reservation/constructor continuation;
        // the normal app launch capture covers selected Rules/House prefixes.
        sim.native_unique_ids =
            Some(build_noncampaign_fresh_id_prefix(0, 0, 0, 0, 0, 0, 40, 40).into_cursor());
        crate::sim::native_identity::construct_native_map_tubes(
            &mut sim.native_unique_ids,
            &mut sim.native_map_tubes,
            &map.ini,
        )
        .unwrap();
        let mut trace = RmgConstructionTrace::default();
        trace.push_emitted(
            RmgConstructionPhase::BridgeRepairHut,
            "CABHUT".into(),
            0,
            (30, 30),
        );
        let inits = crate::sim::scenario_bootstrap::replay_staged_generated_construction_trace(
            &mut sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &trace,
        )
        .unwrap();
        let after_building =
            crate::sim::native_identity::native_identity_cursor(sim.native_unique_ids.as_ref())
                .unwrap();
        let before_population =
            crate::sim::world::rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
        let terrain = crate::map::resolved_terrain::test_flat_ground_grid(80);
        assert!(terrain.tile_animations().is_empty());
        let mut grid = OverlayGrid::new(80, 80);
        let ore = overlays.id_for_name("TIB01").expect("retail ore");
        grid.place_overlay(40, 40, ore, 7);
        // Inspect the constructor phase before the generator tail germinates the ore.
        populate_staged_fixture(
            &mut sim,
            &map,
            &terrain,
            "TEMPERATE",
            &rules,
            Some(overlays),
            Some(grid),
            crate::map::basic::BridgeDestroyabilityMode::CampaignOrEditor,
            &descriptor,
            Some(&inits),
            |sim| {
                let owner = sim.interner.intern("Neutral");
                sim.houses
                    .register(crate::sim::house_state::HouseState::new(
                        owner, 0, None, false, 0, 10,
                    ));
            },
        )
        .expect("production generated population");
        assert_eq!(
            crate::sim::world::rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng)
                .scenario,
            before_population.scenario
        );
        assert_eq!(
            crate::sim::world::rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng).main,
            before_population.main
        );
        assert_eq!(
            sim.map
                .overlay_grid
                .as_ref()
                .unwrap()
                .cell(40, 40)
                .overlay_id,
            Some(ore)
        );
        assert_eq!(
            sim.map
                .overlay_grid
                .as_ref()
                .unwrap()
                .cell(40, 40)
                .overlay_data,
            7
        );
        assert_eq!(
            sim.entities().values().next().unwrap().native_unique_id(),
            after_building as i32,
            "the projected Building keeps its already-consumed identity"
        );
        Some((sim, rules, after_building))
    }

    #[test]
    fn retail_generated_terrain_consumes_identities_after_building_replay() {
        let Some((mut sim, rules, after_building)) = retail_generated_terrain_fixture() else {
            return;
        };
        // RMG5A2C05/5A48AA call TerrainCtor71BB90, whose71BC19
        // Create_ID410230 precedes placement without spending Scenario RNG.
        let ids = sim
            .terrain_objects
            .objects()
            .values()
            .map(|object| object.native_unique_id())
            .collect::<Vec<_>>();
        assert_eq!(
            ids,
            [
                Some(after_building.wrapping_add(1) as i32),
                Some(after_building.wrapping_add(2) as i32),
            ]
        );
        let unit = sim
            .spawn_object_with_map_overlays("MTNK", "Neutral", 44, 40, 0, &rules)
            .expect("later ordinary Unit constructor");
        assert_eq!(
            sim.entities().get(unit).unwrap().native_unique_id(),
            after_building.wrapping_add(3) as i32
        );
    }

    #[test]
    fn retail_generated_terrain_identities_survive_restore_and_retirement() {
        use crate::sim::snapshot::GameSnapshot;
        use crate::sim::world::UninitContext;
        use std::hash::{Hash, Hasher};

        let Some((sim, rules, _)) = retail_generated_terrain_fixture() else {
            return;
        };
        let ids = sim
            .terrain_objects
            .objects()
            .values()
            .map(|object| (object.stable_id(), object.native_unique_id()))
            .collect::<Vec<_>>();
        assert!(ids.iter().all(|(_, native)| native.is_some()));
        let cursor =
            crate::sim::native_identity::native_identity_cursor(sim.native_unique_ids.as_ref());
        let template = sim.map.resolved_terrain.as_ref().unwrap().clone();
        let bytes = GameSnapshot::save(&sim, 0, rules.simulation_config_hash(), "Terrain IDs", 0);
        let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
        restored.restore_after_snapshot_load().unwrap();
        restored.rebuild_caches_after_load(template, Default::default(), &rules);
        restored
            .restore_map_authority_after_snapshot_load(&rules, rules.overlay_registry(), None)
            .unwrap();
        assert_eq!(
            crate::sim::native_identity::native_identity_cursor(
                restored.native_unique_ids.as_ref()
            ),
            cursor
        );
        for &(id, native) in &ids {
            assert_eq!(
                restored.terrain_objects.get(id).unwrap().native_unique_id(),
                native
            );
        }
        // Native71CEB6 reuses the loaded ID. It also affects ObjectUnlimbo's
        // Logic admission, so hashing only the separate global cursor is insufficient.
        let hash = |object: &crate::sim::terrain_object::TerrainObjectState| {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            object.hash(&mut hasher);
            hasher.finish()
        };
        let doomed = ids[0].0;
        let original = restored.terrain_objects.get(doomed).unwrap();
        let mut changed_id = original.clone();
        changed_id.set_native_unique_id_for_test(None);
        assert_ne!(hash(original), hash(&changed_id));
        restored.uninit_with_context(doomed, UninitContext::new(&rules));
        assert_eq!(
            restored
                .terrain_objects
                .get(doomed)
                .unwrap()
                .native_unique_id(),
            ids[0].1
        );
        restored.process_pending_delete_with(&rules, &mut Default::default(), 1, true);
        assert!(restored.terrain_objects.get(doomed).is_none());
        assert_eq!(
            crate::sim::native_identity::native_identity_cursor(
                restored.native_unique_ids.as_ref()
            ),
            cursor,
            "destruction cannot refund an ID"
        );
        let unit = restored
            .spawn_object_with_map_overlays("MTNK", "Neutral", 44, 40, 0, &rules)
            .expect("post-restore ordinary constructor");
        assert_eq!(
            restored.entities().get(unit).unwrap().native_unique_id(),
            cursor.unwrap().wrapping_add(1) as i32
        );
    }
}

fn project_map_entities(
    sim: &mut Simulation,
    entities: &[crate::map::entities::MapEntity],
    rules: &crate::rules::ruleset::RuleSet,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    generated_inits: Option<&crate::sim::world::GeneratedTechnoInitTable>,
) -> Result<u32, crate::sim::world::GeneratedTechnoInitError> {
    if let Some(generated_inits) = generated_inits {
        sim.spawn_generated_from_map_with_resolved(
            entities,
            rules,
            resolved_terrain,
            generated_inits,
        )
    } else {
        Ok(sim.spawn_from_map_with_resolved_and_overlay_registry(
            entities,
            rules,
            resolved_terrain,
            overlay_registry,
        ))
    }
}

/// Construct the post-map-section terrain-attached AnimClass set.
///
/// gamemd-derived: the final `MapClass::InitCellAttributes @ 0x00568BB0`
/// anti-diagonal pass calls `CellClass::RecalcAttributes @ 0x0047D2B0`; the
/// constructor row at 0x0047DA3B..0x0047DA5F supplies delay 0, signed loop -1,
/// flags 0x1600 and constructor ZAdjust 0. The delay-zero constructor calls
/// `Middle`, then the producer writes the tile ZAdjust; the descriptor carries
/// the producer's explicit +0x196/+0x197 state into the Rust object.
pub fn spawn_terrain_tile_animations(
    sim: &mut Simulation,
    rules: &RuleSet,
    tile_animations: &[TerrainTileAnimation],
) -> Vec<u64> {
    const TILE_ANIM_DRAW_FLAGS: u32 = 0x1600;
    let mut spawned = Vec::with_capacity(tile_animations.len());
    for tile in tile_animations {
        let type_name = sim.interner.intern(&tile.anim_name);
        let descriptor = AnimClassSpawnDescriptor {
            type_name,
            rx: tile.rx,
            ry: tile.ry,
            sub_x: crate::util::fixed_math::SimFixed::from_num(
                tile.world_x
                    .wrapping_sub(i32::from(tile.rx).wrapping_mul(256)),
            ),
            sub_y: crate::util::fixed_math::SimFixed::from_num(
                tile.world_y
                    .wrapping_sub(i32::from(tile.ry).wrapping_mul(256)),
            ),
            z: u8::try_from(
                tile.world_z
                    .div_euclid(crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS),
            )
            .unwrap_or(0),
            delay: 0,
            loop_count: -1,
            draw_flags: TILE_ANIM_DRAW_FLAGS,
            z_adjust: 0,
            reverse: false,
            use_cell_drawer: true,
            terrain_attached: true,
            draw_runtime: AnimDrawRuntime::default(),
            owner: None,
        };
        let world = AnimWorldCoord {
            x: tile.world_x,
            y: tile.world_y,
            z: tile.world_z,
        };
        // The loader binds every `Tile%02dAnim` name as a scheduler root, so
        // the type resolves; construction can still refuse a mod's own ART
        // for it, such as a `Bouncer=` launch outside the modelled x87
        // domain. VERA then loads the map without this tile's producer write
        // (VERA's choice: gamemd's constructor 0x00421EA0 has no refusal
        // path); the refused launch removes the anim. The map plays on
        // without a notice: only that tile's decoration is missing, and the
        // log names the anim and cell for the modder.
        let id = match sim.spawn_anim_at_world(rules, descriptor, world) {
            Ok(id) => id,
            Err(error) => {
                log::warn!(
                    "tile animation [{}] at ({}, {}) not spawned: {error}",
                    tile.anim_name,
                    tile.rx,
                    tile.ry
                );
                continue;
            }
        };
        // What the constructor left for the world lands before the
        // producer's write, where gamemd's constructor ran it.
        sim.apply_world_follow_ups(rules, &mut crate::sim::world::FrameEffects::default());
        assert!(
            sim.substrate
                .set_terrain_anim_z_adjust_after_construction(id, tile.z_adjust),
            "terrain animation {id} disappeared before its producer ZAdjust write"
        );
        spawned.push(id);
    }
    spawned
}

/// Populate the one Simulation that already owns the post-prefix load cursors.
///
/// Fresh-load orchestration stages this owner before terrain Fill.  Keeping the
/// object-section funnel separate from construction prevents a later shadow
/// Simulation from replacing the registries and identities that OverlayPack
/// finalization has already touched.
#[derive(Debug, thiserror::Error)]
pub enum ScenarioPopulationError {
    #[error(transparent)]
    Tiberium(#[from] crate::rules::overlay_types::TiberiumImageError),
    #[error(transparent)]
    GeneratedTechno(#[from] crate::sim::world::GeneratedTechnoInitError),
    #[error(transparent)]
    Terrain(#[from] crate::sim::terrain_spawn::TerrainConstructionError),
}

/// Populate the accepted generator journal and its overlay cells on the staged
/// world. The final Generate598960 ore pass follows all generator constructors.
pub fn populate_staged_generated_scenario<F>(
    sim: &mut Simulation,
    map_data: &crate::map::map_file::MapFile,
    resolved_terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid,
    theater_name: &str,
    rules: &crate::rules::ruleset::RuleSet,
    overlay_grid: crate::sim::overlay_grid::OverlayGrid,
    bridge_destroyability_mode: crate::map::basic::BridgeDestroyabilityMode,
    descriptor: &crate::sim::scenario_session::ScenarioDescriptor,
    generated_inits: &crate::sim::world::GeneratedTechnoInitTable,
    initialize_houses_before_objects: F,
) -> Result<(), ScenarioPopulationError>
where
    F: FnOnce(&mut Simulation),
{
    let overlay_registry = rules.overlay_registry();
    populate_staged_scenario_inner(
        ScenarioPurpose::Play,
        sim,
        map_data,
        std::borrow::Cow::Borrowed(resolved_terrain),
        theater_name,
        crate::sim::terrain_spawn::TerrainConstructionRules::Projected(rules),
        Some(overlay_registry),
        Some(overlay_grid),
        None,
        bridge_destroyability_mode,
        descriptor,
        Some(generated_inits),
        |sim, _| initialize_houses_before_objects(sim),
    )?;
    crate::sim::tiberium_germinate::finish_generated_ore(
        &sim.substrate.occupancy,
        &sim.terrain_objects,
        &mut sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.map.overlay_grid,
        rules,
        overlay_registry,
        &map_data.basic,
        (map_data.header.width as u16, map_data.header.height as u16),
    )?;
    Ok(())
}

/// Compatibility fixtures exercise object construction separately from the generator tail.
#[cfg(any(test, feature = "test-support"))]
pub fn populate_staged_fixture<F>(
    sim: &mut Simulation,
    map_data: &crate::map::map_file::MapFile,
    resolved_terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid,
    theater_name: &str,
    rules: &crate::rules::ruleset::RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    overlay_grid: Option<crate::sim::overlay_grid::OverlayGrid>,
    bridge_destroyability_mode: crate::map::basic::BridgeDestroyabilityMode,
    descriptor: &crate::sim::scenario_session::ScenarioDescriptor,
    generated_inits: Option<&crate::sim::world::GeneratedTechnoInitTable>,
    initialize_houses_before_objects: F,
) -> Result<(), ScenarioPopulationError>
where
    F: FnOnce(&mut Simulation),
{
    populate_staged_scenario_inner(
        ScenarioPurpose::Play,
        sim,
        map_data,
        std::borrow::Cow::Borrowed(resolved_terrain),
        theater_name,
        crate::sim::terrain_spawn::TerrainConstructionRules::Projected(rules),
        overlay_registry,
        overlay_grid,
        None,
        bridge_destroyability_mode,
        descriptor,
        generated_inits,
        |sim, _| initialize_houses_before_objects(sim),
    )
}

fn populate_staged_scenario_inner<F>(
    purpose: ScenarioPurpose,
    sim: &mut Simulation,
    map_data: &crate::map::map_file::MapFile,
    terrain_input: std::borrow::Cow<'_, ResolvedTerrainGrid>,
    theater_name: &str,
    mut construction_rules: crate::sim::terrain_spawn::TerrainConstructionRules<'_>,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    overlay_grid: Option<crate::sim::overlay_grid::OverlayGrid>,
    authored_overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    bridge_destroyability_mode: crate::map::basic::BridgeDestroyabilityMode,
    descriptor: &crate::sim::scenario_session::ScenarioDescriptor,
    generated_inits: Option<&crate::sim::world::GeneratedTechnoInitTable>,
    initialize_houses_before_objects: F,
) -> Result<(), ScenarioPopulationError>
where
    F: FnOnce(&mut Simulation, &RuleSet),
{
    let rules = construction_rules.rules();
    if !trigger_definitions_prepared(&sim.trigger_runtime) {
        // Generated/compatibility callers have no process asset ingress.
        // Prepare their actual map definitions before the first attachment;
        // ordinary/headless loading already bound fixed AIMD and EVA here.
        let teams = crate::rules::team_ai_ini::TeamAiIniRegistry::from_sources(
            &crate::rules::ini_parser::IniFile::empty(),
            &map_data.ini,
            descriptor.rule_policy,
        );
        initialize_trigger_definitions(
            &sim.session,
            &mut sim.trigger_runtime,
            map_data,
            &teams,
            None,
            None,
            None,
        );
    }
    // Active YR `ScenarioClass__Full_Init @ 0x00686B20` calls
    // `ScenarioClass__Create_Houses @ 0x00687F10` before
    // `TerrainClass__Read_Map_Section @ 0x0071CA70` and every Techno section.
    // Keep the app-specific roster construction outside sim while making that
    // order an explicit prerequisite of the shared object-construction funnel.
    // Keep scenario state on the staged owner throughout construction and
    // handoff. Later live Tag construction can safely publish into this owner.
    sim.session.install_waypoints(&map_data.waypoints);
    initialize_houses_before_objects(sim, rules);
    // Frame tripwire: every MP start waypoint must sit inside the session
    // bounds (= the fog window, cell-array frame). A start outside means the
    // descriptor was fed wrong-frame bounds (e.g. raw [Map] Size=) and the
    // player's own base would be permanently shrouded.
    for (idx, (rx, ry)) in &descriptor.mp_start_waypoints {
        if *rx >= descriptor.map_width || *ry >= descriptor.map_height {
            log::error!(
                "MP start waypoint {idx} at ({rx},{ry}) lies outside session bounds {}x{} — wrong coordinate frame?",
                descriptor.map_width,
                descriptor.map_height
            );
            debug_assert!(
                false,
                "start waypoint outside session bounds (coordinate-frame mismatch)"
            );
        }
    }
    // Authored Fill can hand its cells straight to the world. Only a
    // borrowed generated/fixture grid has a separate caller-owned source.
    let (mut terrain, source) = match terrain_input {
        std::borrow::Cow::Owned(grid) => (grid, None),
        std::borrow::Cow::Borrowed(grid) => (grid.clone(), Some(grid)),
    };
    // VERA terrain deformation follows the scenario's rules before any zone
    // is built from this grid.
    terrain.set_terrain_deformation(rules.combat_damage.terrain_deformation);
    sim.install_resolved_terrain_for_new_map(terrain);
    // Active `CellClass` overlay identity exists before the Techno map
    // sections are read. Install the already-resolved grid now so every
    // UnitClass virtual Unlimbo sees ore, walls, and structural bridges.
    // Keep this same grid and its Cell+122 history through post-map
    // finalization. Compatibility fixtures may have no overlays.
    if let Some(grid) = overlay_grid {
        sim.map.overlay_grid = Some(grid);
    }
    // Wire the cliff/slope coefficients from [General] into the live World config;
    // it otherwise holds compiled vanilla defaults and never sees a modded INI.
    sim.install_terrain_speed_rules(&rules.general);
    // Normal loading first clips/normalizes LocalSize through
    // `MapClass::Set_Clipped_LocalSize @ 0x00567230`; every playfield consumer
    // then shares those stored fields and the same isometric-diamond test.
    sim.install_playfield_from_map_header(&map_data.header);
    install_authored_cell_trigger_tags(
        &sim.session,
        &mut sim.scenario_rng,
        &sim.map.resolved_terrain,
        &mut sim.trigger_runtime,
        map_data,
    );
    let bridge_destroyable = map_data
        .special_flags
        .effective_destroyable_bridges(bridge_destroyability_mode);
    let bridge_strength = rules.bridge_rules.strength;
    let bridge_terrain = source
        .or_else(|| sim.resolved_terrain())
        .expect("installed terrain");
    sim.install_bridge_runtime(
        crate::sim::bridge_state::BridgeRuntimeState::from_resolved_terrain_with_map_size(
            bridge_terrain,
            bridge_destroyable,
            bridge_strength,
            (map_data.header.width as i32, map_data.header.height as i32),
        ),
    );
    sim.resolve_rule_animation_lists(rules);
    // gamemd `TerrainClass::Read_Map_Section` runs while the map sections are
    // walked, ahead of `[Units]`/`[Aircraft]`/`[Infantry]`/`[Structures]`: every
    // tree owns its cell before the first map object is placed on it. The
    // ore-spawner animation index is attached later, once the terrain SHP frame
    // counts are known.
    use crate::sim::terrain_spawn::TerrainConstructionMode;
    let terrain_mode = if let Some(overlay_registry) = authored_overlay_registry {
        TerrainConstructionMode::Authored(overlay_registry)
    } else if generated_inits.is_some() {
        // RMG Terrain constructors5A2C05/5A48AA follow the earlier Building
        // replay and precede the tile Anim/starting-force constructors below.
        // The accepted transport has emitted Terrain rows only; omitted failed
        // attempts and other Tile##Anim interleavings remain separate bounds.
        TerrainConstructionMode::Generated
    } else {
        TerrainConstructionMode::Compatibility
    };
    let constructed = crate::sim::terrain_spawn::construct_terrain_objects_with_rules(
        sim,
        &map_data.terrain_objects,
        &mut construction_rules,
        crate::rules::object_image::ImageTheater::from_name(theater_name)
            == crate::rules::object_image::ImageTheater::Snow,
        terrain_mode,
    )?;
    let rules = construction_rules.rules();
    if constructed > 0 {
        log::info!("Constructed {constructed} map terrain objects before map entities");
    }
    if purpose == ScenarioPurpose::MapPicture {
        // A still frame never grows or spreads ore. Keep the rule gates,
        // and let the ordered final sweep validate and value each overlay.
        sim.ore_growth_config
            .reload_for_scenario(&map_data.basic, &sim.session);
    } else if let Some(overlay_registry) = authored_overlay_registry {
        // Authored queues see the live grid after Terrain and before Technos.
        let stats = initialize_native_tiberium_queues(
            &sim.substrate.occupancy,
            &sim.terrain_objects,
            &mut sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &map_data.basic,
            rules,
            overlay_registry,
            (map_data.header.width as u16, map_data.header.height as u16),
        );
        if let Some(stats) = stats? {
            log::info!(
                "Initialized authored native tiberium queues before Technos: {} growth, {} spread",
                stats.growth_entries,
                stats.spread_entries,
            );
        }
    }
    if !map_data.entities.is_empty() || generated_inits.is_some() {
        // Placements read the pre-placement heights while mutating the
        // live grid. Release that snapshot before the final terrain sweep.
        let snapshot = authored_overlay_registry.and_then(|_| {
            let terrain = sim.map.resolved_terrain.as_mut()?;
            Some(match purpose {
                ScenarioPurpose::MapPicture => terrain.picture_placement_snapshot(),
                ScenarioPurpose::Play => terrain.clone(),
            })
        });
        let entity_terrain = snapshot.as_ref().or(source);
        let _count: u32 = project_map_entities(
            sim,
            &map_data.entities,
            rules,
            entity_terrain,
            overlay_registry,
            generated_inits,
        )?;
        let miner_count = sim.substrate.miners.records().len();
        log::info!("Miner components attached: {}", miner_count);
    }
    // A map without objects skips their pass, and with it the Phobos limbo
    // hooks' settling: without Phobos they stay off here too.
    crate::sim::house_tracking::settle_phobos_limbo_control(
        &mut sim.substrate.phobos_limbo_control,
        rules.phobos(),
    );
    if let Some(resolved_terrain) = source
        && !resolved_terrain.tile_animations().is_empty()
    {
        let spawned = spawn_terrain_tile_animations(sim, rules, resolved_terrain.tile_animations());
        log::info!(
            "Spawned {} terrain-attached animations after map objects",
            spawned.len()
        );
    }
    if authored_overlay_registry.is_none() {
        // Authored materialization runs the same line-marker owner below at
        // its final InitCellAttributes sweep. The eager/generated route has
        // already installed its final live grid here.
        let shape = crate::map::authored_overlay::NativeOverlayMapShape::new(
            map_data.header.width as i32,
            map_data.header.height as i32,
        );
        let bounds = crate::sim::scenario_bootstrap::native_start_bounds_from_session(
            sim.session(),
            sim.map
                .resolved_terrain
                .as_ref()
                .expect("populated map cells"),
        );
        let terrain = sim
            .map
            .resolved_terrain
            .as_mut()
            .expect("populated map cells");
        sim.trigger_runtime.initialize_cell_trigger_lines(
            bounds,
            terrain,
            shape
                .recalc_cells()
                .into_iter()
                .map(|(x, y)| (i32::from(x), i32::from(y))),
        );
    }
    // A recorded match waits for `finalize_scenario_post_map_for`.
    if !rules.map_timers_draw_after_the_starting_units() {
        classify_map_triggers(
            &sim.interner,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.houses,
            &mut sim.trigger_runtime,
            rules,
        );
    }
    Ok(())
}

/// Native growth-then-spread queue initialization from a read-only view of
/// the then-current cells. Authored `Full_Init` runs it between the Terrain
/// and Techno sections; a generated launch runs it in the
/// `RandomMapGenerator::Generate @ 0x00598960` tail after the generator
/// constructors and before `InitCellAttributes(1)` germinates the densities.
///
/// gamemd-derived: `TiberiumClass::InitGrowthQueues_All @ 0x00722D00` then
/// `TiberiumClass::InitSpreadQueues_All @ 0x00722240`, each freeing and
/// rebuilding every TiberiumClass's queue from the current cell state.
/// Returns `None` when no overlay grid exists (queues reset empty).
pub use crate::sim::ore_growth::initialize_native_tiberium_queues;

#[derive(Debug, thiserror::Error)]
pub enum AuthoredScenarioLoadError {
    #[error(transparent)]
    RuntimeOverlay(#[from] crate::sim::crates::RuntimeOverlayError),
    #[error(transparent)]
    Tiberium(#[from] crate::rules::overlay_types::TiberiumImageError),
    #[error(transparent)]
    NativeIdentity(#[from] crate::sim::native_identity::NativeMapTubeConstructionError),
    #[error(transparent)]
    TubeRegistry(#[from] crate::map::resolved_terrain::NativeTubeRegistryBindError),
    #[error(transparent)]
    OverlayPacks(#[from] crate::map::map_file::OverlayPacksAlreadyConsumed),
    #[error(transparent)]
    OverlayFinalize(
        #[from]
        crate::map::authored_overlay::AuthoredOverlayFinalizeError<
            crate::sim::world::authored_load_host::SimulationAuthoredLoadError,
        >,
    ),
    #[error(transparent)]
    Population(#[from] ScenarioPopulationError),
}

/// Consume the fresh authored map-load corridor on the one staged Simulation.
/// One `LoadCellRecalcState` and one native-ID cursor span raw Tubes,
/// OverlayPack + first Recalc, Terrain/queues/Technos/Smudges, scalar deletion,
/// and the final anti-diagonal Recalc sweep.
/// The final terrain belongs to the world. Callers that support snapshot
/// restore can take a template here, before starting forces are installed.
pub fn finalize_and_populate_staged_authored_scenario<'s, F>(
    purpose: ScenarioPurpose,
    sim: &'s mut Simulation,
    map_data: &mut crate::map::map_file::MapFile,
    terrain_fill: crate::map::resolved_terrain::AuthoredTerrainFill,
    theater_data: &crate::map::theater::TheaterData,
    assets: &crate::assets::asset_manager::AssetManager,
    rules: &mut RuleSet,
    rules_owner: &mut crate::rules::process_owner::NativeRulesProcessOwner,
    overlay_shp_ids: &std::collections::BTreeSet<crate::rules::overlay_types::OverlayId>,
    signed_new_ini_format: i32,
    lat_enabled: bool,
    cliff_back_impassability: u8,
    theater_ext: &str,
    theater_name: &str,
    bridge_destroyability_mode: crate::map::basic::BridgeDestroyabilityMode,
    descriptor: &crate::sim::scenario_session::ScenarioDescriptor,
    smudge_placement: crate::sim::smudge_grid::MapSmudgePlacement,
    initialize_houses_before_objects: F,
) -> Result<&'s ResolvedTerrainGrid, AuthoredScenarioLoadError>
where
    F: FnOnce(&mut Simulation, &RuleSet),
{
    // ReadMap4AD0C5 materializes Home only after the earlier start-slot pass.
    // The updated map feeds the single Scenario waypoint table, camera and
    // later trigger/Team consumers below. Generated and saved worlds bypass it.
    map_data.initialize_authored_home_waypoint();
    // Recalc holds the terrain, Tiberium and overlay inputs through both sweeps.
    // Keep the overlay table by reference while constructors bind ART and
    // register new TerrainTypes on the same Rules owner.
    let overlay_types = rules.retain_overlay_registry();
    let overlay_registry = overlay_types.as_ref();
    let terrain_rules = rules.terrain_rules.clone();
    let tiberium_types = rules.tiberium_types.clone();
    let mut terrain = terrain_fill.into_pending_grid();
    let native_tubes = take_native_map_tubes_receipt(&mut sim.native_map_tubes)?;
    terrain.bind_native_map_tubes(native_tubes)?;
    let mut recalc = crate::map::resolved_terrain::LoadCellRecalcState::for_authored_load(
        map_data,
        theater_data,
        assets,
        &terrain_rules,
        overlay_registry,
        lat_enabled,
        cliff_back_impassability,
        terrain.slot_count(),
        sim.session.pixel_conversion_bounds(),
    );
    let shape = crate::map::authored_overlay::NativeOverlayMapShape::new(
        i32::try_from(map_data.header.width).unwrap_or(i32::MAX),
        i32::try_from(map_data.header.height).unwrap_or(i32::MAX),
    );
    let packs = map_data.take_authored_overlay_packs()?;
    let payload = {
        let mut host = crate::sim::world::authored_load_host::SimulationAuthoredLoadHost::new(
            sim,
            rules,
            assets,
            theater_ext,
            theater_name,
        );
        crate::map::authored_overlay::AuthoredOverlayFinalizer::with_recalc(
            &mut terrain,
            &mut recalc,
            shape,
            overlay_registry,
            &tiberium_types,
            overlay_shp_ids,
            signed_new_ini_format,
            descriptor.rule_policy.crates(),
            &mut host,
        )
        .run(packs)?
    };
    let overlay_grid = crate::sim::overlay_grid::OverlayGrid::from_finalized_map_payload(payload);

    populate_staged_scenario_inner(
        purpose,
        sim,
        map_data,
        std::borrow::Cow::Owned(terrain),
        theater_name,
        crate::sim::terrain_spawn::TerrainConstructionRules::Authored {
            rules,
            owner: rules_owner,
        },
        Some(overlay_registry),
        Some(overlay_grid),
        Some(overlay_registry),
        bridge_destroyability_mode,
        descriptor,
        None,
        initialize_houses_before_objects,
    )?;

    let mut terrain = sim
        .take_resolved_terrain_for_load()
        .expect("authored object population keeps the live terrain installed");
    let mut overlay_grid = sim
        .map
        .overlay_grid
        .take()
        .expect("authored object population keeps the live overlay installed");

    // SmudgeClass constructors consume identity before Unlimbo/placement can
    // reject a row. Install the resulting first-sweep grid now; the shared
    // post-map finalizer preserves it instead of rebuilding against later
    // final-sweep cells.
    for entry in &map_data.smudges {
        if rules.smudge_types.find_by_name(&entry.type_name).is_some() {
            let _native_unique_id = next_native_load_id(&mut sim.native_unique_ids)?;
        }
    }
    sim.install_smudge_grid(
        crate::sim::smudge_grid::SmudgeGrid::from_map_entries_with_mode(
            &map_data.smudges,
            &rules.smudge_types,
            &terrain,
            &overlay_grid,
            terrain.width(),
            terrain.height(),
            smudge_placement,
        ),
    );

    let removed = scalar_delete_load_terrain_anims(
        &mut sim.substrate,
        &mut sim.terrain_objects,
        &mut sim.fog,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.expiry_listeners,
        &mut sim.alpha_shapes,
    );
    if removed > 0 {
        log::info!("Scalar-deleted {removed} first-sweep terrain animations");
    }
    // `MapClass::InitCellAttributes @ 0x00568BB0` with argument 0 calls
    // `CellClass::Get_Tiberium_Value @ 0x00485020` for every real cell before
    // that cell's Recalc and sums the returns with wrapping machine arithmetic;
    // `ScenarioClass::Full_Init @ 0x00686B20` stores the return at
    // `MapClass+0x134` (`0x0087F91C`).
    let mut tiberium_value_total: i32 = 0;
    //568CDB..568DCA reads each retained CellTag before its Recalc. This
    //read-only definition decision spends no RNG/native IDs and only ORs
    //line bits that neither tiberium valuation nor Recalc changes.
    let bounds =
        crate::sim::scenario_bootstrap::native_start_bounds_from_session(sim.session(), &terrain);
    sim.trigger_runtime.initialize_cell_trigger_lines(
        bounds,
        &mut terrain,
        shape
            .recalc_walk()
            .map(|(x, y)| (i32::from(x), i32::from(y))),
    );
    {
        let mut host = crate::sim::world::authored_load_host::SimulationAuthoredLoadHost::new(
            sim,
            rules,
            assets,
            theater_ext,
            theater_name,
        );
        for (x, y) in shape.recalc_walk() {
            let Some(index) = terrain.native_fixed_cell_index(x, y) else {
                debug_assert!(false, "final authored iterator reached an unallocated cell");
                continue;
            };
            recalc.clear_terrain_anim_latch(index);
            let (rx, ry) = (x as u16, y as u16);
            let current = overlay_grid
                .finalized_map_cell(rx, ry)
                .expect("final authored iterator coordinate remains in the live overlay grid");
            tiberium_value_total =
                tiberium_value_total.wrapping_add(crate::map::tiberium_cell::tiberium_value(
                    current.overlay_id(),
                    current.state(),
                    overlay_registry,
                    &tiberium_types,
                )?);
            let finalized = crate::map::authored_overlay::recalc_final_authored_overlay_cell(
                &mut terrain,
                &mut recalc,
                index,
                current,
                &mut host,
            )?;
            let written = overlay_grid.write_finalized_map_cell(rx, ry, finalized);
            debug_assert!(written);
        }
    }
    sim.record_authored_tiberium_value_total(tiberium_value_total);
    let bridge_destroyable = map_data
        .special_flags
        .effective_destroyable_bridges(bridge_destroyability_mode);
    let bridge_state =
        crate::sim::bridge_state::BridgeRuntimeState::from_resolved_terrain_with_map_size(
            &terrain,
            bridge_destroyable,
            rules.bridge_rules.strength,
            (map_data.header.width as i32, map_data.header.height as i32),
        );

    sim.install_resolved_terrain_for_new_map(terrain);
    sim.map.overlay_grid = Some(overlay_grid);
    install_bridge_runtime(&mut sim.map.bridge_state, bridge_state);
    Ok(sim.resolved_terrain().expect("installed final terrain"))
}

/// A building as the map-wall owner search measures it: its GetCoords
/// (vt+0x48, [`object_get_coords`]). The target is a Cell, so5F6360 applies
/// no Building-foundation discount; dimensions belong to GetCoords alone.
/// Serves the wall-owner search `0x0047D210`, which `InitCellAttributes @ 0x00568BB0`
/// runs per cell; it also tests IsAlive (`+0x90`) and Marked (`+0x74`).
///
/// [`object_get_coords`]: crate::sim::movement::ground_pose::object_get_coords
pub fn map_wall_owner_candidate_from_building(
    entity: &crate::sim::game_entity::GameEntity,
    status: crate::sim::entity_store::HotStatus,
    resolved_terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid,
    house_wall_owner: bool,
) -> crate::sim::overlay_grid::MapWallOwnerCandidate {
    let coords = crate::sim::movement::ground_pose::object_get_coords(
        entity,
        status.on_bridge(),
        Some(resolved_terrain),
    );
    crate::sim::overlay_grid::MapWallOwnerCandidate {
        owner: entity.owner(),
        world_x: coords.x,
        world_y: coords.y,
        world_z: coords.z,
        object_alive: status.is_object_alive(),
        cell_marked: status.cell_marked(),
        house_wall_owner,
    }
}

/// Failure to finalize the initial world after its Houses have been built.
#[derive(Debug, thiserror::Error)]
pub enum ScenarioFinalizeError {
    #[error(transparent)]
    ControlGrants(#[from] crate::sim::control_authority::ControlGrantError),
    #[error(transparent)]
    Overlay(#[from] crate::sim::crates::RuntimeOverlayError),
    #[error(transparent)]
    StageCarryOver(#[from] crate::sim::campaign_carry_over::StageCarryOverError),
}

/// Post-funnel scenario finalization shared by the app loader and the
/// headless loader (F09). The ordering is part of the construction contract:
/// ore-spawner terrain seeding, map-wall owner reconstruction from the
/// spawned structures, smudge-grid seeding, then
/// the authoritative post-map tail (`ScenarioClass::Post_Map_Init` cone).
pub fn finalize_constructed_scenario(
    sim: &mut Simulation,
    map_data: &crate::map::map_file::MapFile,
    rules: &RuleSet,
    house_roster: &crate::map::houses::HouseRoster,
    construction_rules: RulePolicy,
    skirmish_session: Option<&crate::sim::scenario_bootstrap::MatchLaunchDescriptor>,
    stage_carry_over: Option<&crate::sim::campaign_carry_over::StageCarryOver>,
) -> Result<crate::sim::scenario_post_map::ScenarioPostMapOutput, ScenarioFinalizeError> {
    finalize_constructed_scenario_for(
        ScenarioPurpose::Play,
        sim,
        map_data,
        rules,
        house_roster,
        construction_rules,
        skirmish_session,
        stage_carry_over,
    )
}

/// A map picture keeps every visible starting effect, including the
/// random stream used by crate placement and ore twinkles.
pub fn finalize_constructed_scenario_for(
    purpose: ScenarioPurpose,
    sim: &mut Simulation,
    map_data: &crate::map::map_file::MapFile,
    rules: &RuleSet,
    house_roster: &crate::map::houses::HouseRoster,
    construction_rules: RulePolicy,
    skirmish_session: Option<&crate::sim::scenario_bootstrap::MatchLaunchDescriptor>,
    stage_carry_over: Option<&crate::sim::campaign_carry_over::StageCarryOver>,
) -> Result<crate::sim::scenario_post_map::ScenarioPostMapOutput, ScenarioFinalizeError> {
    if let Some(launch) = skirmish_session {
        install_control_grants(
            &mut sim.session,
            &sim.houses,
            launch.control_grants().to_vec(),
        )?;
    }
    // Read_INI_Basic @ 0x00689E90 reads TiberiumDeathToVisceroid over the
    // fresh Set_Defaults true (0x00683610); only Ares' visceroid reads it,
    // so a game without Ares keeps the default.
    let overlay_registry = rules.overlay_registry();
    if rules.ares() {
        sim.session
            .read_map_tiberium_death_to_visceroid(map_data.basic.tiberium_death_to_visceroid);
    }
    // Read_INI_Basic's dropship keys (0x0068A2AD..0x0068A6C8), resolved
    // against the match's rules for the loadout screen and delivery.
    sim.read_map_dropship_loadouts(&map_data.basic, rules);
    // Attach the TIBTRE ore-spawner animation index to the terrain objects
    // constructed ahead of the map entities. Its authoritative raw SHP count
    // is rules-owned; presentation atlases retain only body-frame ranges.
    let seeded_terrain = crate::sim::terrain_spawn::seed_terrain_spawner_animation(
        &sim.interner,
        &mut sim.terrain_objects,
        &sim.session,
        rules,
    );
    if seeded_terrain > 0 {
        log::info!(
            "Seeded {} ore-spawning terrain objects (TIBTRE)",
            seeded_terrain,
        );
    }
    // Reconstruct map walls on the populated grid. Starting-unit Unlimbo
    // may already have changed its Cell+122 neighbor counts.
    if let Some(rt) = sim.map.resolved_terrain.as_ref() {
        let overlay_grid = sim
            .map
            .overlay_grid
            .as_mut()
            .ok_or(crate::sim::crates::RuntimeOverlayError::MissingPopulatedGrid)?;
        let (grid_width, grid_height) = (overlay_grid.width(), overlay_grid.height());
        let buildings: Vec<crate::sim::overlay_grid::MapWallOwnerCandidate> = sim
            .substrate
            .entities
            .values_with_status()
            .filter(|(entity, _)| {
                entity.category().is_structure()
            })
            .map(|(entity, status)| {
                let country = sim
                    .houses
                    .get(&entity.owner())
                    .and_then(|house| house.country())
                    .map(|country| sim.interner.resolve(country));
                map_wall_owner_candidate_from_building(
                    entity,
                    status,
                    rt,
                    crate::sim::house_state::resolve_wall_owner(rules, country),
                )
            })
            .collect();
        overlay_grid.reconstruct_map_wall_owners(rt, overlay_registry, &buildings);
        log::info!(
            "Overlay grid initialized: {}x{}, {} entries",
            grid_width,
            grid_height,
            map_data.overlays.len(),
        );
    }
    // Preserve an authored grid installed during the first sweep, including
    // the placement behavior selected for older recordings.
    if sim.map.smudge_grid.is_none()
        && let (Some(rt), Some(overlay)) = (
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
        )
    {
        let grid_width = rt.width();
        let grid_height = rt.height();
        let smudges = crate::sim::smudge_grid::SmudgeGrid::from_map_entries(
            &map_data.smudges,
            &rules.smudge_types,
            rt,
            overlay,
            grid_width,
            grid_height,
        );
        install_smudge_grid(&mut sim.map.smudge_grid, &mut sim.dirty_cells, smudges);
        log::info!(
            "Smudge grid initialized: {}x{}, {} entries",
            grid_width,
            grid_height,
            map_data.smudges.len(),
        );
    }
    // The caller submits one immutable initialization command; Simulation owns
    // every match-affecting write and Scenario RNG draw in the post-map tail.
    let campaign_map = sim.session.campaign_mission_counter().map(|_| map_data);
    let output = sim.finalize_scenario_post_map_for(
        purpose,
        crate::sim::scenario_post_map::ScenarioPostMapInput {
            map_width: map_data.header.width as u16,
            map_height: map_data.header.height as u16,
            fill_silos: map_data.basic.fill_silos.unwrap_or(false),
            rules,
            overlay_registry,
            house_roster,
            construction_rules,
            skirmish_session,
            campaign_map,
            stage_home_global: stage_carry_over
                .and_then(|record| record.globals())
                .map(|globals| globals[0]),
        },
    )?;
    sim.initialize_fog_of_war(crate::sim::world::UninitContext::new(rules));
    if let Some(record) = stage_carry_over {
        restore_stage_carry_over(
            &sim.interner,
            &mut sim.session,
            &mut sim.scenario_rng,
            &mut sim.houses,
            &mut sim.trigger_runtime,
            record,
            rules,
        )?;
    }
    // Fresh source changes and Anim intensity reads transfer together to the
    // lighting owner. Discarding this prefix loses pre-building CellAnim light.
    Ok(output)
}
#[cfg(tests_sim_p_s)]
#[test]
fn finalization_keeps_populated_neighbor_counts() {
    use crate::map::resolved_terrain::{ResolvedTerrainGrid, test_flat_cell};
    use crate::sim::overlay_grid::OverlayGrid;
    let map = crate::map::map_file::MapFile::from_bytes(
            b"[Map]\nTheater=TEMPERATE\nSize=0,0,4,4\nLocalSize=0,0,4,4\n[IsoMapPack5]\n1=CAAEABUAAAAAEQAA\n"
        ).unwrap();
    let rules = SimResources::empty().rules;
    let roster = crate::map::houses::parse_house_roster(&map.ini, &[], Some(&rules));
    let mut sim = Simulation::new();
    sim.map.resolved_terrain = Some(ResolvedTerrainGrid::from_cells(
        8,
        8,
        (0..8)
            .flat_map(|y| (0..8).map(move |x| test_flat_cell(x, y)))
            .collect(),
    ));
    sim.map.overlay_grid = Some(OverlayGrid::new(8, 8));
    sim.map
        .overlay_grid
        .as_mut()
        .unwrap()
        .adjust_foot_neighbor_source(sim.map.resolved_terrain.as_ref(), (3, 3), true);
    let expected = sim
        .map
        .overlay_grid
        .as_ref()
        .unwrap()
        .retained_neighbor_counts()
        .to_vec();
    finalize_constructed_scenario(
        &mut sim,
        &map,
        &rules,
        &roster,
        RulePolicy::stock_campaign(),
        None,
        None,
    )
    .unwrap();
    assert_eq!(
        sim.map
            .overlay_grid
            .as_ref()
            .unwrap()
            .retained_neighbor_counts(),
        expected
    );
}
