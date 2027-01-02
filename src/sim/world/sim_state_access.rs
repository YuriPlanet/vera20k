//! `Simulation` state access: RNG views and load-process retention, read
//! accessors, session and map installs, and the test-support mutators.

use std::collections::BTreeMap;

#[cfg(any(test, feature = "test-support"))]
use crate::map::houses::HouseAllianceMap;
use crate::map::resolved_terrain::RealCellBridgeFlags0x1180;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
#[cfg(any(test, feature = "test-support"))]
use crate::rules::ruleset::RuleSet;
use crate::sim::bridge_state::BridgeRuntimeState;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::native_identity::NativeUniqueIdCursor;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::overlay_grid::OverlayGrid;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::overlay_grid::recalc_overlay_passability;
use crate::sim::pathfinding::TerrainSpeedConfig;
use crate::sim::pathfinding::zone::ZoneGrid;
use crate::sim::production::ProductionState;
use crate::sim::rng::MainRng;
use crate::sim::rng::SimRng;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::scenario_session::ScenarioPauseChange;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::teams::TeamRoster;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;

#[cfg(any(test, feature = "test-support"))]
use super::DeferredDeleteQueue;
#[cfg(any(test, feature = "test-support"))]
use super::ObjectSubstrate;
use super::SimFireEvent;
use super::SimSoundEvent;
use super::Simulation;
use super::SimulationRngState;
use super::SimulationRngViews;
use super::SnapshotProcessState;
#[cfg(any(test, feature = "test-support"))]
use super::display_layers;
use crate::rules::sound_ini::SoundReference;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::movement::movement_tick::MovementPassCache;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::snapshot_restore::retains_snapshot_continuation;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::ice::CrackedIce;

impl Simulation {
    /// Observe all three logical RNG objects without exposing mutation.
    pub fn rng_views(&self) -> SimulationRngViews<'_> {
        rng_views(&self.scenario_rng, &self.main_rng, &self.mapgen_rng)
    }
}

/// Observe all three logical RNG objects without exposing mutation.
pub fn rng_views<'w>(
    rng: &'w SimRng,
    main_rng: &'w SimRng,
    mapgen_rng: &'w SimRng,
) -> SimulationRngViews<'w> {
    SimulationRngViews {
        scenario: rng.logical_view(),
        main: main_rng.logical_state(),
        mapgen: mapgen_rng.logical_view(),
    }
}

impl Simulation {
    /// Summarise this tick for cross-engine parity comparison.
    ///
    /// Read-only and side-effect free: the caller decides whether to record it, so
    /// enabling capture cannot perturb the run being measured. The RNG cursor comes from
    /// the main stream, which is the one the original engine exposes globally.
    pub fn parity_digest(&self) -> crate::sim::parity_digest::ParityDigest {
        parity_digest(
            &self.substrate.entities,
            &self.scenario_rng,
            &self.main_rng,
            &self.mapgen_rng,
            &self.houses,
            self.session.tick(),
        )
    }
}

/// Summarise this tick for cross-engine parity comparison.
///
/// Read-only and side-effect free: the caller decides whether to record it, so
/// enabling capture cannot perturb the run being measured. The RNG cursor comes from
/// the main stream, which is the one the original engine exposes globally.
pub fn parity_digest(
    entities: &EntityStore,
    rng: &SimRng,
    main_rng: &SimRng,
    mapgen_rng: &SimRng,
    houses: &crate::sim::houses::Houses,
    tick: u64,
) -> crate::sim::parity_digest::ParityDigest {
    let views = rng_views(rng, main_rng, mapgen_rng);
    crate::sim::parity_digest::ParityDigest::capture(
        tick,
        &*entities,
        houses,
        views.main.index_a,
        views.main.index_b,
        views.scenario.index_a,
        views.scenario.index_b,
    )
}

impl Simulation {
    /// Capture all three complete logical RNG objects as immutable evidence.
    pub fn rng_state(&self) -> SimulationRngState {
        rng_state(&self.scenario_rng, &self.main_rng, &self.mapgen_rng)
    }
}

/// Capture all three complete logical RNG objects as immutable evidence.
pub fn rng_state(rng: &SimRng, main_rng: &SimRng, mapgen_rng: &SimRng) -> SimulationRngState {
    SimulationRngState {
        scenario: rng.logical_state(),
        main: main_rng.logical_state(),
        mapgen: mapgen_rng.logical_state(),
    }
}

/// LoadContent67E730 does not restore process Main/MapGen. ScenarioLoad
/// For stock saves, 689470 -> post-read683560 has already reset Scenario to Seed(0).
/// The candidate stages the one process Main cursor: draws made while the
/// load is prepared advance it, and the commit moves it into that cell
/// (`install_fresh_process_main`). Stock loading keeps the live seed and
/// MapGen or initializes them to zero in a cold shell. Custom sessions
/// resume the saved seed and MapGen.
pub fn retain_process_state_for_load(
    raw_occupation: &mut RawCellOccupationGrid,
    session: &mut ScenarioSession,
    main_rng: &mut SimRng,
    mapgen_rng: &mut SimRng,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &mut SharedCellDummy,
    process: SnapshotProcessState<'_>,
) {
    let retain_continuation = retains_snapshot_continuation(&*session);
    match process {
        SnapshotProcessState::Live(live) => {
            if !retain_continuation {
                session.record_random_seed(live.session.seed());
                *mapgen_rng = live.mapgen_rng.clone();
                raw_occupation.retain_process_dummy_from(&live.substrate.raw_cell_occupation);
            }
            *main_rng = live.main_rng.clone();
            bind_shared_cell_dummy(
                resolved_terrain,
                shared_cell_dummy,
                live.effective_shared_cell_dummy(),
            );
        }
        SnapshotProcessState::Cold(main) => {
            if !retain_continuation {
                session.record_random_seed(0);
                *mapgen_rng = SimRng::new(0);
            }
            *main_rng = main.checkpoint();
        }
    }
}

/// Replay reconstructs a fresh launch, then restores its captured startup
/// clocks/cursors. This is deliberately separate from native player Load,
/// whose Scenario RNG reset and retained process cursors remain unchanged.
pub fn restore_replay_startup(
    session_owner: &mut ScenarioSession,
    rng: &mut SimRng,
    main_rng: &mut SimRng,
    mapgen_rng: &mut SimRng,
    houses: &crate::sim::houses::Houses,
    session: crate::sim::scenario_session::ScenarioSession,
    scenario: SimRng,
    main: SimRng,
    mapgen: SimRng,
) -> Result<(), String> {
    if session_owner.tick() != 0
        || session_owner.binary_frame() != 0
        || session.tick() != 0
        || session.binary_frame() != 0
    {
        return Err("replay startup must precede the first ordinary frame".into());
    }
    if !session_owner.started() {
        return Err("replay startup requires the completed loader's started publication".into());
    }
    if session.seed() != session_owner.seed() || session.map_name() != session_owner.map_name() {
        return Err("replay startup seed/map differs from its constructed world".into());
    }
    if !scenario.valid_checkpoint() || !main.valid_checkpoint() || !mapgen.valid_checkpoint() {
        return Err("invalid replay RNG checkpoint".into());
    }
    if session
        .current_house()
        .is_some_and(|owner| !houses.contains_key(&owner))
    {
        return Err("replay startup House is absent from the constructed world".into());
    }
    *session_owner = session;
    // ScenarioSession.started is process state, deliberately serde-skipped.
    // Retain the fresh loader's StartScenario683E75 publication: Tag6E4F60
    // consumes it when adjusting the active trigger traversal cursors.
    session_owner.publish_started();
    *rng = scenario;
    *main_rng = main;
    *mapgen_rng = mapgen;
    Ok(())
}

impl Simulation {
    /// Take the seed a loaded match went on with, before its saved world
    /// replaces this one, which was rebuilt from the match's first seed.
    pub fn resume_loaded_seed(&mut self, seed: u64) {
        self.session.record_random_seed(seed);
    }

    /// Init_Random_Number_System52FC20. The caller supplies the resolved
    /// clock/override seed. Both Scenario and this simulation's Main are
    /// reseeded; MapGen is untouched.
    /// Executed full-state controls:
    /// tools/rmg_oracle/vectors/rng.json::menu_rng_cases.
    pub fn initialize_random_number_system(&mut self, seed: u32) {
        initialize_random_number_system(
            &mut self.session,
            &mut self.scenario_rng,
            &mut self.main_rng,
            seed,
        )
    }
}

/// Init_Random_Number_System52FC20. The caller supplies the resolved
/// clock/override seed. Both Scenario and this simulation's Main are
/// reseeded; MapGen is untouched.
/// Executed full-state controls:
/// tools/rmg_oracle/vectors/rng.json::menu_rng_cases.
pub fn initialize_random_number_system(
    session: &mut ScenarioSession,
    rng: &mut SimRng,
    main_rng: &mut SimRng,
    seed: u32,
) {
    session.record_random_seed(u64::from(seed));
    *rng = SimRng::new(u64::from(seed));
    *main_rng = SimRng::new(u64::from(seed));
}

/// Apply the successful load's native MapClass Resize reconstruction to
/// every modeled field of the fixed fallback CellClass.
///
/// `MouseClass::Load` dispatch at `0x005BE150` routes restored dimensions through
/// `MapClass::Resize @ 0x00565C10`, whose unconditional call to
/// `CellClass::Constructor @ 0x0047BBF0` reconstructs the fixed dummy in
/// place. Player loads reset a detached candidate before fallible restoration,
/// so a rejected transactional load cannot mutate the running world.
pub fn reconstruct_cellclass_dummy_for_map_resize(
    raw_occupation: &mut RawCellOccupationGrid,
    base_reservations: &mut crate::sim::cell_rect::CellReservationGrid,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    triggers: &mut TriggerRuntime,
) {
    effective_shared_cell_dummy(terrain, shared_cell_dummy).reconstruct_for_map_resize();
    triggers.reconstruct_dummy_for_map_resize();
    base_reservations.reconstruct_dummy_for_map_resize();
    raw_occupation.reconstruct_dummy_for_map_resize();
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn retain_player_load_process_for_test(&mut self, process: SnapshotProcessState<'_>) {
        retain_player_load_process_for_test(
            &mut self.substrate.raw_cell_occupation,
            &mut self.session,
            &mut self.main_rng,
            &mut self.mapgen_rng,
            &mut self.map.resolved_terrain,
            &mut self.map.shared_cell_dummy,
            process,
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn retain_player_load_process_for_test(
    raw_occupation: &mut RawCellOccupationGrid,
    session: &mut ScenarioSession,
    main_rng: &mut SimRng,
    mapgen_rng: &mut SimRng,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &mut SharedCellDummy,
    process: SnapshotProcessState<'_>,
) {
    retain_process_state_for_load(
        raw_occupation,
        session,
        main_rng,
        mapgen_rng,
        resolved_terrain,
        shared_cell_dummy,
        process,
    );
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn reconstruct_map_dummy_for_test(&mut self) {
        reconstruct_map_dummy_for_test(
            &mut self.substrate.raw_cell_occupation,
            &mut self.substrate.base_reservations,
            self.map.resolved_terrain.as_ref(),
            &self.map.shared_cell_dummy,
            &mut self.trigger_runtime,
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn reconstruct_map_dummy_for_test(
    raw_occupation: &mut RawCellOccupationGrid,
    base_reservations: &mut crate::sim::cell_rect::CellReservationGrid,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    triggers: &mut TriggerRuntime,
) {
    reconstruct_cellclass_dummy_for_map_resize(
        raw_occupation,
        base_reservations,
        terrain,
        shared_cell_dummy,
        triggers,
    );
}

impl Simulation {
    /// Adopt the process-global CellClass identity already bound to a load's
    /// resolved grid, before that grid is cloned into Simulation.
    pub fn bind_shared_cell_dummy(&mut self, shared_cell_dummy: SharedCellDummy) {
        bind_shared_cell_dummy(
            &mut self.map.resolved_terrain,
            &mut self.map.shared_cell_dummy,
            shared_cell_dummy,
        )
    }
}

/// Adopt the process-global CellClass identity already bound to a load's
/// resolved grid, before that grid is cloned into Simulation.
pub fn bind_shared_cell_dummy(
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy_owner: &mut SharedCellDummy,
    shared_cell_dummy: SharedCellDummy,
) {
    *shared_cell_dummy_owner = shared_cell_dummy.clone();
    if let Some(terrain) = resolved_terrain.as_mut() {
        terrain.bind_shared_cell_dummy(shared_cell_dummy);
    }
}

impl Simulation {
    /// Rebind a successfully prepared map to the retained process selector.
    /// The map owner keeps its catalogs on the same lazy table identity.
    pub fn bind_tile_variant_selector(
        &mut self,
        selector: crate::map::tile_variant_selector::TileVariantSelector,
    ) {
        bind_tile_variant_selector(&mut self.map.resolved_terrain, selector)
    }
}

/// Rebind a successfully prepared map to the retained process selector.
/// The map owner keeps its catalogs on the same lazy table identity.
pub fn bind_tile_variant_selector(
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    selector: crate::map::tile_variant_selector::TileVariantSelector,
) {
    if let Some(terrain) = resolved_terrain.as_mut() {
        terrain.bind_tile_variant_selector(selector);
    }
}

impl Simulation {
    // Read access for the client crate. In-crate code changes these slots only
    // through each sub-owner's operations.
    pub fn interner(&self) -> &crate::sim::intern::StringInterner {
        &self.interner
    }

    pub fn production(&self) -> &ProductionState {
        &self.production
    }

    pub fn session(&self) -> &ScenarioSession {
        &self.session
    }

    pub fn scenario_rng(&self) -> &SimRng {
        &self.scenario_rng
    }

    pub fn main_rng(&self) -> &SimRng {
        &self.main_rng
    }

    pub fn mapgen_rng(&self) -> &SimRng {
        &self.mapgen_rng
    }

    pub fn native_unique_ids(&self) -> Option<&crate::sim::native_identity::NativeUniqueIdCursor> {
        self.native_unique_ids.as_ref()
    }

    pub fn fog(&self) -> &FogState {
        &self.fog
    }

    pub fn house_alliances(&self) -> &HouseAlliances {
        &self.house_alliances
    }

    pub fn sound_events(&self) -> &[SimSoundEvent] {
        self.sound_events.as_slice()
    }

    pub fn lighting_sources(&self) -> &crate::sim::light_sources::LightingSources {
        &self.lighting_sources
    }

    pub fn fire_events(&self) -> &[SimFireEvent] {
        self.fire_events.as_slice()
    }

    pub fn projectiles(&self) -> &crate::sim::projectile::ProjectileStore {
        &self.projectiles
    }

    /// Object `id`'s experience, for a module's `Rank` and `AddExperience`.
    pub fn veterancy_mut(
        &mut self,
        id: u64,
    ) -> Option<&mut crate::sim::combat::veterancy::Veterancy> {
        let entity = self.substrate.entities.get_mut(id)?;
        Some(&mut entity.veterancy)
    }

    pub fn waves(&self) -> &crate::sim::wave::WaveStore {
        &self.waves
    }

    /// The Ares tunnels' shared passenger lists.
    pub fn ares_tunnels(&self) -> &crate::sim::ares_tunnel::AresTunnels {
        &self.ares_tunnels
    }

    pub fn team_script_vm(&self) -> &dyn TeamRoster {
        &*self.team_script_vm
    }

    pub fn houses(&self) -> &crate::sim::houses::Houses {
        &self.houses
    }

    /// Trigger-runtime read access for external observers. Every mutation
    /// stays with the trigger owners; see [`TriggerRuntime`]'s view
    /// accessors.
    pub fn trigger_runtime(&self) -> &TriggerRuntime {
        &self.trigger_runtime
    }

    pub fn zone_grid(&self) -> Option<&ZoneGrid> {
        self.map.zone_grid.as_ref()
    }

    /// The live TechnoType tech levels (TechnoType+634 writes).
    pub fn type_tech_levels(&self) -> &super::TypeTechLevels {
        &self.type_tech_levels
    }

    /// The opt-in trainer state (nothing in a normal build).
    pub fn debug_tools(&self) -> &super::DebugTools {
        &self.debug_tools
    }

    /// The live wave links, by firer.
    pub fn active_wave_links(&self) -> &crate::sim::wave::ActiveWaveLinks {
        &self.active_wave_links
    }

    pub fn resolved_terrain(&self) -> Option<&ResolvedTerrainGrid> {
        self.map.resolved_terrain.as_ref()
    }

    pub fn real_cell_bridge_flags_0x1180(&self) -> &RealCellBridgeFlags0x1180 {
        &self.map.real_cell_bridge_flags_0x1180
    }

    pub fn bridge_state(&self) -> Option<&BridgeRuntimeState> {
        self.map.bridge_state.as_ref()
    }

    pub fn overlay_grid(&self) -> Option<&crate::sim::overlay_grid::OverlayGrid> {
        self.map.overlay_grid.as_ref()
    }

    pub fn crate_authority(&self) -> &crate::sim::crates::CrateAuthority {
        &self.map.crate_authority
    }
}

pub(crate) fn crate_slot_updates<'w>(
    rng: &'w mut SimRng,
    crate_authority: &'w mut crate::sim::crates::CrateAuthority,
) -> crate::sim::crates::CrateSlotUpdates<'w> {
    crate::sim::crates::CrateSlotUpdates::new(&mut *crate_authority, &mut *rng)
}

impl Simulation {
    pub fn smudge_grid(&self) -> Option<&crate::sim::smudge_grid::SmudgeGrid> {
        self.map.smudge_grid.as_ref()
    }

    pub fn radiation(&self) -> &crate::sim::radiation::RadiationState {
        &self.radiation
    }

    pub fn playfield_bounds(&self) -> Option<crate::sim::cell_rect::PlayfieldBounds> {
        self.playfield_bounds
    }

    pub fn playfield_size_height(&self) -> Option<i32> {
        self.playfield_size_height
    }

    /// Advances on every frame step and every debug-trainer write. Between
    /// frames the world changes otherwise only through command queues,
    /// interning and per-input selection effects, none of which reach house,
    /// production, power or superweapon state; a presentation cache of values
    /// derived from those holds while this and the rules serial are unchanged.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Mark a write that a presentation cache keyed on [`Self::revision`]
    /// must see.
    pub(crate) fn note_revision(&mut self) {
        note_revision(&mut self.revision)
    }
}

/// Mark a write that a presentation cache keyed on [`Self::revision`]
/// must see.
pub(crate) fn note_revision(revision: &mut u64) {
    *revision = revision.wrapping_add(1);
}

impl Simulation {
    pub fn playfield_revision(&self) -> u64 {
        self.playfield_revision
    }

    pub fn bridge_explosions(&self) -> &[InternedId] {
        &self.bridge_explosions
    }

    pub fn metallic_debris(&self) -> &[InternedId] {
        &self.metallic_debris
    }

    pub fn radar_terrain_dirty_cells(&self) -> &[(u16, u16)] {
        self.dirty_cells.radar()
    }

    pub fn radar_terrain_dirty_generation(&self) -> u64 {
        self.dirty_cells.radar_generation()
    }

    pub fn power_states(&self) -> &crate::sim::power_system::PowerStates {
        &self.power_states
    }

    pub fn super_weapons(
        &self,
    ) -> &BTreeMap<InternedId, BTreeMap<InternedId, crate::sim::superweapon::SuperWeaponInstance>>
    {
        self.super_weapons.as_map()
    }

    pub fn chrono_warps(&self) -> &crate::sim::superweapon::chronosphere::AresChronoWarps {
        &self.ares_chrono_warps
    }

    pub fn lightning_storm(&self) -> &crate::sim::superweapon::lightning_storm::LightningStorm {
        &self.lightning_storm
    }

    pub fn psychic_dominator(
        &self,
    ) -> &crate::sim::superweapon::psychic_dominator::PsychicDominatorState {
        &self.psychic_dominator
    }

    /// `PsyDom::Active @ 0x0053B400`: any status but idle, the fade back
    /// included. Presentation reads this for the Phobos aircraft level light.
    pub fn psychic_dominator_active(&self) -> bool {
        crate::sim::superweapon::psychic_dominator::active(&self.psychic_dominator)
    }

    pub fn terrain_speed_config(&self) -> &TerrainSpeedConfig {
        &self.terrain_speed_config
    }

    /// Wire the cliff/slope coefficients from `[General]` into the live
    /// config; it otherwise holds the compiled vanilla defaults.
    pub(crate) fn install_terrain_speed_rules(
        &mut self,
        general: &crate::rules::ruleset::GeneralRules,
    ) {
        install_terrain_speed_rules(&mut self.terrain_speed_config, general)
    }
}

/// Wire the cliff/slope coefficients from `[General]` into the live
/// config; it otherwise holds the compiled vanilla defaults.
pub(crate) fn install_terrain_speed_rules(
    terrain_speed_config: &mut crate::sim::pathfinding::TerrainSpeedConfig,
    general: &crate::rules::ruleset::GeneralRules,
) {
    *terrain_speed_config = TerrainSpeedConfig::from_general(
        general.tracked_uphill,
        general.tracked_downhill,
        general.wheeled_uphill,
        general.wheeled_downhill,
    );
}

impl Simulation {
    /// The authored `Full_Init`'s `InitCellAttributes(0)` value-only total,
    /// recorded once by the authored map install.
    pub(crate) fn record_authored_tiberium_value_total(&mut self, total: i32) {
        record_authored_tiberium_value_total(&mut self.authored_tiberium_value_total, total)
    }
}

/// The authored `Full_Init`'s `InitCellAttributes(0)` value-only total,
/// recorded once by the authored map install.
pub(crate) fn record_authored_tiberium_value_total(
    authored_tiberium_value_total_slot: &mut Option<i32>,
    total: i32,
) {
    *authored_tiberium_value_total_slot = Some(total);
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn authored_tiberium_value_total(&self) -> Option<i32> {
        self.authored_tiberium_value_total
    }

    /// A mission or production step placed new objects this frame; the frame
    /// tail folds it into the tick's `spawned_entities`.
    pub(crate) fn note_mission_spawned_entities(&mut self) {
        note_mission_spawned_entities(&mut self.mission_spawned_entities)
    }
}

/// A mission or production step placed new objects this frame; the frame
/// tail folds it into the tick's `spawned_entities`.
pub(crate) fn note_mission_spawned_entities(mission_spawned_entities: &mut bool) {
    *mission_spawned_entities = true;
}

impl Simulation {
    /// Objects holding a custom sound loop.
    pub(crate) fn custom_sound_objects(&self) -> impl Iterator<Item = u64> + '_ {
        custom_sound_objects(&self.object_custom_sounds)
    }
}

/// Objects holding a custom sound loop.
pub(crate) fn custom_sound_objects(
    object_custom_sounds: &std::collections::BTreeMap<u64, SoundReference>,
) -> impl Iterator<Item = u64> + '_ {
    object_custom_sounds.keys().copied()
}

impl Simulation {
    pub fn input_delay_ticks(&self) -> u64 {
        self.input_delay_ticks
    }

    pub fn quit_requested(&self) -> bool {
        self.quit_requested
    }

    pub fn base_reservations(&self) -> &crate::sim::cell_rect::CellReservationGrid {
        &self.substrate.base_reservations
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn pending_delete(&self) -> &DeferredDeleteQueue {
        &self.substrate.pending_delete
    }

    pub fn air_slots(&self) -> &crate::sim::occupancy::AirSlotGrid {
        &self.substrate.air_slots
    }

    pub fn next_stable_object_id(&self) -> u64 {
        self.substrate.next_stable_object_id.peek()
    }

    // App and harness entry points into sub-owners. Each runs the sub-owner's
    // own operation; the client never holds a mutable sub-owner.

    /// Stock mode install for synthetic and diagnostic scenarios.
    pub fn install_session_mode(&mut self, mode: crate::sim::scenario_session::ScenarioGameMode) {
        install_session_mode(&mut self.session, &mut self.mapgen_rng, mode)
    }
}

/// Stock mode install for synthetic and diagnostic scenarios.
pub fn install_session_mode(
    session: &mut ScenarioSession,
    mapgen_rng: &mut SimRng,
    mode: crate::sim::scenario_session::ScenarioGameMode,
) {
    let class = session.multiplayer_mode_class();
    install_session_admission(
        session,
        mapgen_rng,
        mode,
        class,
        mode.stock_rule_policy(class),
    );
}

impl Simulation {
    /// Install the live choices from startup admission before map and House
    /// initialization. This keeps construction rules separate for native replays.
    pub fn install_session_admission(
        &mut self,
        mode: crate::sim::scenario_session::ScenarioGameMode,
        class: Option<crate::skirmish_modes::MpModeClass>,
        rule_policy: crate::rules::rule_policy::RulePolicy,
    ) {
        install_session_admission(
            &mut self.session,
            &mut self.mapgen_rng,
            mode,
            class,
            rule_policy,
        )
    }
}

/// Install the live choices from startup admission before map and House
/// initialization. This keeps construction rules separate for native replays.
pub fn install_session_admission(
    session: &mut ScenarioSession,
    mapgen_rng: &mut SimRng,
    mode: crate::sim::scenario_session::ScenarioGameMode,
    class: Option<crate::skirmish_modes::MpModeClass>,
    rule_policy: crate::rules::rule_policy::RulePolicy,
) {
    if mode.is_network() && !session.execution_topology().is_lockstep() {
        // VERA network adaptation: Init_Random_Number_System52FC20 seeds
        // Scenario/Main, leaving process MapGen alone. MapGen598030 also
        // supplies bridge repair's overlay variants, so a shared match
        // must not inherit each client's unrelated RMG/repair history.
        // Rejoin/watch use this same fresh start before replaying history.
        // On a generated map this also replaces the post-RMG cursor the
        // bootstrap installed (Generate598960 leaves MapGen advanced, and
        // gamemd's repairs continue from it), so a generated network map's
        // repair variants differ from gamemd's for the same map seed. The
        // match seed is the one value every peer, rejoiner and watcher
        // already holds. Truncated to 32 bits as for Scenario/Main, it gives
        // MapGen their seeded state, from which it advances on its own.
        *mapgen_rng = SimRng::new(session.seed());
    }
    session.install_admission(mode, class, rule_policy);
}

impl Simulation {
    /// The accepted network setup's MaxAhead ([`ScenarioSession::install_network_timing`]).
    pub fn install_network_timing(&mut self, max_ahead_frames: i32) {
        install_network_timing(&mut self.session, max_ahead_frames)
    }
}

/// The accepted network setup's MaxAhead ([`ScenarioSession::install_network_timing`]).
pub fn install_network_timing(session: &mut ScenarioSession, max_ahead_frames: i32) {
    session.install_network_timing(max_ahead_frames);
}

impl Simulation {
    /// Admit explicit grants after House construction and before publication.
    pub fn install_control_grants(
        &mut self,
        grants: Vec<crate::sim::control_authority::ControlGrant>,
    ) -> Result<(), crate::sim::control_authority::ControlGrantError> {
        install_control_grants(&mut self.session, &self.houses, grants)
    }
}

/// Admit explicit grants after House construction and before publication.
pub fn install_control_grants(
    session: &mut ScenarioSession,
    houses: &crate::sim::houses::Houses,
    grants: Vec<crate::sim::control_authority::ControlGrant>,
) -> Result<(), crate::sim::control_authority::ControlGrantError> {
    session.install_control_grants(houses, grants)
}

impl Simulation {
    /// Lookup for a source in the launch roster and a registered House.
    /// Execution and input validate live sender eligibility before querying.
    pub fn control_scope_for_source(
        &self,
        source: i8,
        house: InternedId,
    ) -> crate::sim::control_authority::ControlScope {
        control_scope_for_source(&self.session, &self.houses, source, house)
    }
}

/// Lookup for a source in the launch roster and a registered House.
/// Execution and input validate live sender eligibility before querying.
pub fn control_scope_for_source(
    session: &ScenarioSession,
    houses: &crate::sim::houses::Houses,
    source: i8,
    house: InternedId,
) -> crate::sim::control_authority::ControlScope {
    session.control_scope_for_source(houses, source, house)
}

impl Simulation {
    /// The WOL start's tournament value and clan lists
    /// ([`ScenarioSession::install_wol_start`]).
    pub fn install_wol_start(&mut self, tournament: i32, squad_lists: [Vec<String>; 2]) {
        install_wol_start(&mut self.session, tournament, squad_lists)
    }
}

/// The WOL start's tournament value and clan lists
/// ([`ScenarioSession::install_wol_start`]).
pub fn install_wol_start(
    session: &mut ScenarioSession,
    tournament: i32,
    squad_lists: [Vec<String>; 2],
) {
    session.install_wol_start(tournament, squad_lists);
}

impl Simulation {
    /// The map's waypoints ([`ScenarioSession::install_waypoints`]).
    pub fn install_waypoints(
        &mut self,
        waypoints: &std::collections::HashMap<u32, crate::map::waypoints::Waypoint>,
    ) {
        install_waypoints(&mut self.session, waypoints)
    }
}

/// The map's waypoints ([`ScenarioSession::install_waypoints`]).
pub fn install_waypoints(
    session: &mut ScenarioSession,
    waypoints: &std::collections::HashMap<u32, crate::map::waypoints::Waypoint>,
) {
    session.install_waypoints(waypoints);
}

impl Simulation {
    /// StartScenario683E75 and a committed LoadGame67E6C4 publish A8ED5C=1
    /// ([`ScenarioSession::publish_started`]).
    pub fn publish_scenario_started(&mut self) {
        publish_scenario_started(&mut self.session)
    }
}

/// StartScenario683E75 and a committed LoadGame67E6C4 publish A8ED5C=1
/// ([`ScenarioSession::publish_started`]).
pub fn publish_scenario_started(session: &mut ScenarioSession) {
    session.publish_started();
}

impl Simulation {
    /// MainGame48CEBF and the restart clear A8ED5C ([`ScenarioSession::retire_started`]).
    pub fn retire_scenario_started(&mut self) {
        retire_scenario_started(&mut self.session)
    }
}

/// MainGame48CEBF and the restart clear A8ED5C ([`ScenarioSession::retire_started`]).
pub fn retire_scenario_started(session: &mut ScenarioSession) {
    session.retire_started();
}

impl Simulation {
    /// BattleControlTerminated686570 on shell return
    /// ([`ScenarioSession::reset_campaign_mission_counter_on_shell_exit`]).
    pub fn reset_campaign_mission_counter_on_shell_exit(&mut self) {
        reset_campaign_mission_counter_on_shell_exit(&mut self.session)
    }
}

/// BattleControlTerminated686570 on shell return
/// ([`ScenarioSession::reset_campaign_mission_counter_on_shell_exit`]).
pub fn reset_campaign_mission_counter_on_shell_exit(session: &mut ScenarioSession) {
    session.reset_campaign_mission_counter_on_shell_exit();
}

impl Simulation {
    /// MapSelect5AE1FA/5AE0B8 publishes the selected stage before EvadeSave4C6180.
    pub fn set_campaign_map_stage(&mut self, stage: u16) {
        set_campaign_map_stage(&mut self.session, stage)
    }
}

/// MapSelect5AE1FA/5AE0B8 publishes the selected stage before EvadeSave4C6180.
pub fn set_campaign_map_stage(session: &mut ScenarioSession, stage: u16) {
    session.set_campaign_map_stage(stage);
}

impl Simulation {
    /// The outgoing scene's live ambient Rules writes, returned once it stops
    /// ([`ScenarioLightingState::retire_ambient_change_inputs`]).
    pub fn retire_ambient_change_inputs(
        &mut self,
    ) -> [Option<crate::util::native_x87::NativeF64Bits>; 2] {
        retire_ambient_change_inputs(&mut self.session)
    }
}

/// The outgoing scene's live ambient Rules writes, returned once it stops
/// ([`ScenarioLightingState::retire_ambient_change_inputs`]).
pub fn retire_ambient_change_inputs(
    session: &mut ScenarioSession,
) -> [Option<crate::util::native_x87::NativeF64Bits>; 2] {
    session.lighting_mut().retire_ambient_change_inputs()
}

impl Simulation {
    /// Harness registration of a house in array order ([`Houses::register`]).
    pub fn register_house(&mut self, house: HouseState) {
        register_house(&mut self.houses, house)
    }
}

/// Harness registration of a house in array order ([`Houses::register`]).
pub fn register_house(houses: &mut crate::sim::houses::Houses, house: HouseState) {
    houses.register(house);
}

impl Simulation {
    /// Harness exemption of `house` from the defeat scan
    /// ([`HouseState::make_multiplay_passive`]); false when it is unknown.
    pub fn make_house_multiplay_passive(&mut self, house: InternedId) -> bool {
        let changed = make_house_multiplay_passive(&mut self.houses, house);
        if changed {
            self.interner.bind_house_passivity(house, true);
        }
        changed
    }
}

impl Simulation {
    /// Test only: puts sim-bench's `handicap` on `house` for VERA AI's
    /// head-to-head runs ([`crate::sim::house_state::BenchHandicap`]);
    /// false when it is unknown.
    pub fn handicap_house_for_bench(
        &mut self,
        house: InternedId,
        handicap: crate::sim::house_state::BenchHandicap,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> bool {
        let Some(array_index) = self.houses.index_of(house) else {
            return false;
        };
        let frame = self.session.binary_frame() as i32;
        let Some(state) = self.houses.get_mut(&house) else {
            return false;
        };
        state.set_bench_handicap(handicap, rules, array_index as i32, frame);
        true
    }
}

/// Harness exemption of `house` from the defeat scan
/// ([`HouseState::make_multiplay_passive`]); false when it is unknown.
pub fn make_house_multiplay_passive(
    houses: &mut crate::sim::houses::Houses,
    house: InternedId,
) -> bool {
    let Some(state) = houses.get_mut(&house) else {
        return false;
    };
    state.make_multiplay_passive();
    true
}

impl Simulation {
    /// Whether `viewer` is a defeated house (including seated lobby observers
    /// after frame 1), whose entire map is revealed without FogOfWar hiding
    /// live objects or buildings.
    pub fn viewer_is_defeated(&self, viewer: Option<InternedId>) -> bool {
        viewer_is_defeated(&self.houses, viewer)
    }

    /// Whether seeing a mobile object needs current sight on its cell.
    /// Frozen buildings follow their own Fog of War rules.
    pub fn requires_local_sight(&self, viewer: InternedId) -> bool {
        self.houses
            .requires_local_sight(viewer, self.effective_fog_of_war(Some(viewer)))
    }

    /// Whether `FogOfWar` concealment applies to `viewer`
    /// (`gamemd 0x00480249..0x00480290`): defeated houses and seated observers
    /// drop FogOfWar and keep only ground shroud.
    pub fn effective_fog_of_war(&self, viewer: Option<InternedId>) -> bool {
        effective_fog_of_war(&self.session, &self.houses, viewer)
    }
}

/// Whether `viewer` is a defeated house (including seated lobby observers
/// after frame 1).
pub fn viewer_is_defeated(houses: &crate::sim::houses::Houses, viewer: Option<InternedId>) -> bool {
    viewer
        .and_then(|owner| houses.get(&owner))
        .is_some_and(|house| house.is_defeated())
}

/// Whether `FogOfWar` concealment applies to `viewer`: false once `viewer`
/// is defeated (or a seated lobby observer after frame 1).
pub fn effective_fog_of_war(
    session: &crate::sim::scenario_session::ScenarioSession,
    houses: &crate::sim::houses::Houses,
    viewer: Option<InternedId>,
) -> bool {
    session.game_options().fog_of_war && !viewer_is_defeated(houses, viewer)
}

impl Simulation {
    /// The authored loader runs the final InitCellAttributes sweep on the live
    /// map grid outside the simulation, then installs it again through
    /// [`Self::install_resolved_terrain_for_new_map`].
    pub(crate) fn take_resolved_terrain_for_load(&mut self) -> Option<ResolvedTerrainGrid> {
        self.map.resolved_terrain.take()
    }

    /// Install the bridge record vector a load builds from the map grid's
    /// CellClass state, or its rebuild after a crate `OverlayClass::Mark` batch.
    pub fn install_bridge_runtime(&mut self, bridges: BridgeRuntimeState) {
        install_bridge_runtime(&mut self.map.bridge_state, bridges)
    }
}

/// Install the bridge record vector a load builds from the map grid's
/// CellClass state, or its rebuild after a crate `OverlayClass::Mark` batch.
pub(crate) fn install_bridge_runtime(
    bridge_state_slot: &mut Option<BridgeRuntimeState>,
    bridges: BridgeRuntimeState,
) {
    *bridge_state_slot = Some(bridges);
}

impl Simulation {
    /// Install the map's `[Smudge]` grid and mark the cells it seeded dirty.
    pub(crate) fn install_smudge_grid(&mut self, smudges: SmudgeGrid) {
        install_smudge_grid(&mut self.map.smudge_grid, &mut self.dirty_cells, smudges)
    }
}

/// Install the map's `[Smudge]` grid and mark the cells it seeded dirty.
pub(crate) fn install_smudge_grid(
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    smudges: SmudgeGrid,
) {
    *smudge_grid_slot = Some(smudges);
    crate::sim::world::Simulation::flush_smudge_dirty(&mut *smudge_grid_slot, &mut *dirty_cells);
}

impl Simulation {
    /// Install the native unique-id cursor a scenario prefix plan staged,
    /// before terrain Fill constructs the first map object.
    #[cfg(test)]
    pub(crate) fn install_native_unique_id_cursor(&mut self, cursor: NativeUniqueIdCursor) {
        install_native_unique_id_cursor(&mut self.native_unique_ids, cursor)
    }
}

/// Install the native unique-id cursor a scenario prefix plan staged,
/// before terrain Fill constructs the first map object.
pub(crate) fn install_native_unique_id_cursor(
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    cursor: NativeUniqueIdCursor,
) {
    *native_unique_ids_slot = Some(cursor);
}

impl Simulation {
    // Client-crate fixtures for operations that take their owners.

    #[cfg(any(test, feature = "test-support"))]
    pub fn bomb_defuse_for_test(&mut self, carrier: u64) {
        bomb_defuse_for_test(&mut self.sound_events, &mut self.bombs, carrier)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn bomb_defuse_for_test(
    sounds: &mut crate::sim::world::FrameChannel<crate::sim::world::SimSoundEvent>,
    bombs: &mut crate::sim::bomb::BombList,
    carrier: u64,
) {
    bombs.defuse(sounds, carrier);
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn bomb_list_update_for_test(&mut self, rules: &RuleSet) {
        bomb_list_update_for_test(
            &mut self.substrate,
            &self.interner,
            &mut self.sound_events,
            &self.houses,
            &self.map.resolved_terrain,
            &mut self.bombs,
            rules,
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn bomb_list_update_for_test(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    sounds: &mut crate::sim::world::FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &crate::sim::houses::Houses,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    bombs: &mut crate::sim::bomb::BombList,
    rules: &RuleSet,
) {
    crate::sim::world::Simulation::bomb_list_update(
        interner,
        &mut *substrate,
        houses,
        resolved_terrain,
        &mut *bombs,
        &mut *sounds,
        rules,
    );
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn light_building_for_test(&mut self, id: u64, rules: &RuleSet) {
        light_building_for_test(
            &self.substrate.entities,
            &self.interner,
            &mut self.lighting_sources,
            id,
            rules,
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn light_building_for_test(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    lighting_sources: &mut crate::sim::light_sources::LightingSources,
    id: u64,
    rules: &RuleSet,
) {
    crate::sim::light_sources::light_building(entities, interner, lighting_sources, id, rules);
}

impl Simulation {
    /// One object's Ares attachment update
    /// ([`crate::sim::game_entity::update_ares_attach_effects`]) outside its
    /// AI visit.
    #[cfg(any(test, feature = "test-support"))]
    pub fn update_ares_attach_effects_for_test(&mut self, id: u64, rules: &RuleSet) {
        crate::sim::game_entity::update_ares_attach_effects(
            self.object_placement_scope.depth(),
            &mut self.substrate,
            &mut self.interner,
            &self.building_upgrade_art_names,
            &mut self.terrain_objects,
            &self.ore_growth_config,
            &mut self.ore_growth_state,
            &self.session,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.fog,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &mut self.projectiles,
            &mut self.waves,
            &mut self.expiry_listeners,
            &mut self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            &mut self.map.overlay_grid,
            &mut self.map.smudge_grid,
            &mut self.dirty_cells,
            &self.power_states,
            &mut self.alpha_shapes,
            id,
            rules,
        )
    }

    /// The ore growth rules and per-cell state a fixture's field starts from.
    #[cfg(any(test, feature = "test-support"))]
    pub fn install_ore_growth_for_test(
        &mut self,
        config: crate::sim::ore_growth::OreGrowthConfig,
        state: crate::sim::ore_growth::OreGrowthState,
    ) {
        self.ore_growth_config = config;
        self.ore_growth_state = state;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn initialize_campaign_current_house_for_test(
        &mut self,
        ini: &crate::rules::ini_parser::IniFile,
    ) {
        initialize_campaign_current_house_for_test(&mut self.session, &mut self.houses, ini)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn initialize_campaign_current_house_for_test(
    session: &mut ScenarioSession,
    houses: &mut crate::sim::houses::Houses,
    ini: &crate::rules::ini_parser::IniFile,
) {
    crate::sim::scenario_bootstrap::initialize_campaign_current_house(
        &mut *session,
        &mut *houses,
        ini,
    );
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn bomb_attach_for_test(&mut self, planter: u64, target: Option<u64>, rules: &RuleSet) {
        bomb_attach_for_test(
            &mut self.substrate,
            &self.interner,
            &self.houses,
            &self.house_alliances,
            &mut self.sound_events,
            self.map.resolved_terrain.as_ref(),
            &mut self.bombs,
            self.session.binary_frame(),
            planter,
            target,
            rules,
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn bomb_attach_for_test(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    houses: &crate::sim::houses::Houses,
    alliances: &HouseAlliances,
    sounds: &mut crate::sim::world::FrameChannel<crate::sim::world::SimSoundEvent>,
    terrain: Option<&ResolvedTerrainGrid>,
    bombs: &mut crate::sim::bomb::BombList,
    binary_frame: u32,
    planter: u64,
    target: Option<u64>,
    rules: &RuleSet,
) {
    crate::sim::bomb::bomb_attach(
        substrate,
        interner,
        houses,
        alliances,
        sounds,
        terrain,
        bombs,
        binary_frame,
        planter,
        target,
        None,
        rules,
    );
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn suspend_production_for_test(
        &mut self,
        owner: &str,
        category: crate::sim::production::ProductionCategory,
    ) -> bool {
        suspend_production_for_test(
            &self.interner,
            &mut self.production,
            &self.session,
            owner,
            category,
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn suspend_production_for_test(
    interner: &crate::sim::intern::StringInterner,
    production_state: &mut ProductionState,
    session: &ScenarioSession,
    owner: &str,
    category: crate::sim::production::ProductionCategory,
) -> bool {
    crate::sim::production::suspend_production(
        interner,
        &mut *production_state,
        session,
        owner,
        category,
    )
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_trigger_variable_for_test(&mut self, global: bool, index: i32, set: bool) -> bool {
        set_trigger_variable_for_test(
            &self.session,
            &mut self.scenario_rng,
            &mut self.trigger_runtime,
            global,
            index,
            set,
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn set_trigger_variable_for_test(
    session: &ScenarioSession,
    rng: &mut SimRng,
    triggers: &mut TriggerRuntime,
    global: bool,
    index: i32,
    set: bool,
) -> bool {
    crate::sim::world::Simulation::set_trigger_variable(
        session,
        &mut *rng,
        &mut *triggers,
        global,
        index,
        set,
    )
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn submit_object_display_for_test(&mut self, id: u64, layer: display_layers::DisplayLayer) {
        submit_object_display_for_test(&mut self.substrate, id, layer)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn submit_object_display_for_test(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    id: u64,
    layer: display_layers::DisplayLayer,
) {
    crate::sim::world::Simulation::submit_object_display(&mut *substrate, id, layer);
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn apply_runtime_bridge_mark_stamp_for_test(
        &mut self,
        stamp: crate::map::bridge_facts::BridgeFlagStamp,
        family: crate::map::bridge_facts::BridgeStampFamily,
    ) {
        apply_runtime_bridge_mark_stamp_for_test(
            &mut self.map.resolved_terrain,
            &mut self.map.real_cell_bridge_flags_0x1180,
            stamp,
            family,
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn apply_runtime_bridge_mark_stamp_for_test(
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    real_cell_bridge_flags_0x1180: &mut RealCellBridgeFlags0x1180,
    stamp: crate::map::bridge_facts::BridgeFlagStamp,
    family: crate::map::bridge_facts::BridgeStampFamily,
) {
    crate::sim::world::Simulation::apply_runtime_bridge_mark_stamp(
        &mut *resolved_terrain,
        &mut *real_cell_bridge_flags_0x1180,
        stamp,
        family,
    );
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn pause_scenario_for_test(&mut self, duration: i32) -> ScenarioPauseChange {
        self.session.pause_scenario(duration)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn expire_scenario_pause_for_test(&mut self) -> ScenarioPauseChange {
        self.session.expire_scenario_pause()
    }

    // Client-crate fixtures; in-crate tests use the fields.

    #[cfg(any(test, feature = "test-support"))]
    pub fn session_mut_for_test(&mut self) -> &mut ScenarioSession {
        &mut self.session
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn fog_mut_for_test(&mut self) -> &mut FogState {
        &mut self.fog
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn substrate_mut_for_test(&mut self) -> &mut ObjectSubstrate {
        substrate_mut_for_test(&mut self.substrate)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn particle_systems_mut_for_test(
        &mut self,
    ) -> &mut crate::sim::particles::ParticleSystemStore {
        &mut self.substrate.particle_systems
    }

    /// The world-owned harvester record of `id`.
    pub fn miner(&self, id: u64) -> Option<&crate::sim::miner::Miner> {
        self.substrate.miners.get(id)
    }

    /// The harvester record of `entity`, for a caller holding the entity.
    pub fn miner_of(
        &self,
        entity: &crate::sim::game_entity::GameEntity,
    ) -> Option<&crate::sim::miner::Miner> {
        self.miner(entity.stable_id())
    }

    /// Whether any entity carries a harvester record.
    pub fn has_any_miner(&self) -> bool {
        !self.substrate.miners.is_empty()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn install_miner_record_for_test(&mut self, id: u64, miner: crate::sim::miner::Miner) {
        self.substrate.install_miner_record(id, miner);
    }

    /// The world-owned harvester record of `id`, for an inconsistency fixture.
    #[cfg(any(test, feature = "test-support"))]
    pub fn miner_record_mut_for_test(&mut self, id: u64) -> Option<&mut crate::sim::miner::Miner> {
        self.substrate.miners.get_mut(id)
    }

    /// The world-owned slave manager of `master`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn slave_manager_record_for_test(
        &self,
        master: u64,
    ) -> Option<&crate::sim::slave_manager::SlaveManager> {
        self.substrate.slave_managers.get(master)
    }

    /// The world-owned slave manager of `master`, for an inconsistency fixture.
    #[cfg(any(test, feature = "test-support"))]
    pub fn slave_manager_record_mut_for_test(
        &mut self,
        master: u64,
    ) -> Option<&mut crate::sim::slave_manager::SlaveManager> {
        self.substrate.slave_managers.get_mut(master)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn substrate_mut_for_test(
    substrate: &mut crate::sim::world::ObjectSubstrate,
) -> &mut ObjectSubstrate {
    &mut *substrate
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn overlay_grid_mut_for_test(
        &mut self,
    ) -> &mut Option<crate::sim::overlay_grid::OverlayGrid> {
        &mut self.map.overlay_grid
    }

    /// One live overlay cell for a fixture, over an empty grid sized to the
    /// terrain when none is installed yet.
    #[cfg(any(test, feature = "test-support"))]
    pub fn overlay_cell_mut_for_test(
        &mut self,
        rx: u16,
        ry: u16,
    ) -> &mut crate::sim::overlay_grid::OverlayCell {
        overlay_cell_mut_for_test(
            self.map.resolved_terrain.as_ref(),
            &mut self.map.overlay_grid,
            rx,
            ry,
        )
    }
}

/// One live overlay cell for a fixture, over an empty grid sized to the
/// terrain when none is installed yet.
#[cfg(any(test, feature = "test-support"))]
pub fn overlay_cell_mut_for_test<'w>(
    resolved_terrain: Option<&'w ResolvedTerrainGrid>,
    overlay_grid: &'w mut Option<crate::sim::overlay_grid::OverlayGrid>,
    rx: u16,
    ry: u16,
) -> &'w mut crate::sim::overlay_grid::OverlayCell {
    let terrain = resolved_terrain.expect("an overlay fixture needs terrain");
    let (width, height) = (terrain.width(), terrain.height());
    overlay_grid
        .get_or_insert_with(|| OverlayGrid::new(width, height))
        .cell_mut_for_test(rx, ry)
}

impl Simulation {
    /// One overlay placed for a fixture with the Land, blocking and Zone it
    /// projects onto the Cell ([`recalc_overlay_passability`]), over an empty
    /// grid sized to the terrain when none is installed yet.
    #[cfg(any(test, feature = "test-support"))]
    pub fn place_overlay_for_test(
        &mut self,
        cell: (u16, u16),
        overlay_id: crate::rules::overlay_types::OverlayId,
        data: u8,
        registry: &crate::rules::overlay_types::OverlayTypeRegistry,
    ) {
        place_overlay_for_test(
            &mut self.map.resolved_terrain,
            &mut self.map.overlay_grid,
            cell,
            overlay_id,
            data,
            registry,
        )
    }
}

/// One overlay placed for a fixture with the Land, blocking and Zone it
/// projects onto the Cell ([`recalc_overlay_passability`]), over an empty
/// grid sized to the terrain when none is installed yet.
#[cfg(any(test, feature = "test-support"))]
pub fn place_overlay_for_test(
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<crate::sim::overlay_grid::OverlayGrid>,
    cell: (u16, u16),
    overlay_id: crate::rules::overlay_types::OverlayId,
    data: u8,
    registry: &crate::rules::overlay_types::OverlayTypeRegistry,
) {
    let terrain = resolved_terrain
        .as_mut()
        .expect("an overlay fixture needs terrain");
    let grid =
        overlay_grid.get_or_insert_with(|| OverlayGrid::new(terrain.width(), terrain.height()));
    grid.place_overlay(cell.0, cell.1, overlay_id, data);
    recalc_overlay_passability(grid, terrain, registry, cell.0, cell.1);
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn houses_mut_for_test(&mut self) -> &mut crate::sim::houses::Houses {
        &mut self.houses
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn resolved_terrain_mut_for_test(&mut self) -> &mut Option<ResolvedTerrainGrid> {
        &mut self.map.resolved_terrain
    }

    /// Install/remove a canonical path-grid fixture, including intentional
    /// absence for Unknown-vs-Unreachable contract tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn path_grid_mut_for_test(
        &mut self,
    ) -> &mut Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>> {
        &mut self.map.path_grid
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn zone_grid_mut_for_test(&mut self) -> &mut Option<ZoneGrid> {
        &mut self.map.zone_grid
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn house_alliances_mut_for_test(&mut self) -> &mut HouseAllianceMap {
        self.house_alliances.as_map_mut_for_test()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn scenario_rng_mut_for_test(&mut self) -> &mut SimRng {
        &mut self.scenario_rng
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn super_weapons_mut_for_test(
        &mut self,
    ) -> &mut BTreeMap<InternedId, BTreeMap<InternedId, crate::sim::superweapon::SuperWeaponInstance>>
    {
        self.super_weapons.map_mut_for_test()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn take_sound_events_for_test(&mut self) -> Vec<SimSoundEvent> {
        self.sound_events.take_for_test()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn crate_authority_mut_for_test(&mut self) -> &mut crate::sim::crates::CrateAuthority {
        &mut self.map.crate_authority
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn radiation_mut_for_test(&mut self) -> RadiationTestHandle<'_> {
        RadiationTestHandle {
            radiation: &mut self.radiation,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn power_states_mut_for_test(
        &mut self,
    ) -> &mut BTreeMap<InternedId, crate::sim::power_system::PowerState> {
        self.power_states.map_mut_for_test()
    }

    /// The power fixture's assessment of every House from the live buildings.
    #[cfg(any(test, feature = "test-support"))]
    pub fn assess_power_for_test(&mut self, rules: &RuleSet) {
        assess_power_for_test(
            &mut self.substrate.entities,
            &self.interner,
            &mut self.power_states,
            self.session.binary_frame(),
            rules,
        )
    }
}

/// The power fixture's assessment of every House from the live buildings.
#[cfg(any(test, feature = "test-support"))]
pub fn assess_power_for_test(
    entities: &mut EntityStore,
    interner: &crate::sim::intern::StringInterner,
    power_states: &mut crate::sim::power_system::PowerStates,
    binary_frame: u32,
    rules: &RuleSet,
) {
    crate::sim::power_system::tick_power_states(
        &mut *power_states,
        &mut *entities,
        rules,
        interner,
        binary_frame,
    );
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn lighting_sources_mut_for_test(
        &mut self,
    ) -> &mut crate::sim::light_sources::LightingSources {
        &mut self.lighting_sources
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn bridge_state_mut_for_test(&mut self) -> &mut Option<BridgeRuntimeState> {
        &mut self.map.bridge_state
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn playfield_bounds_mut_for_test(
        &mut self,
    ) -> &mut Option<crate::sim::cell_rect::PlayfieldBounds> {
        playfield_bounds_mut_for_test(&mut self.playfield_bounds)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn playfield_bounds_mut_for_test(
    playfield_bounds: &mut Option<crate::sim::cell_rect::PlayfieldBounds>,
) -> &mut Option<crate::sim::cell_rect::PlayfieldBounds> {
    &mut *playfield_bounds
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_playfield_bounds_for_test(
        &mut self,
        bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    ) {
        set_playfield_bounds_for_test(&mut self.playfield_bounds, bounds)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn set_playfield_bounds_for_test(
    playfield_bounds: &mut Option<crate::sim::cell_rect::PlayfieldBounds>,
    bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
) {
    *playfield_bounds = bounds;
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_playfield_size_height_for_test(&mut self, height: Option<i32>) {
        set_playfield_size_height_for_test(&mut self.playfield_size_height, height)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn set_playfield_size_height_for_test(
    playfield_size_height: &mut Option<i32>,
    height: Option<i32>,
) {
    *playfield_size_height = height;
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn playfield_size_height_mut_for_test(&mut self) -> &mut Option<i32> {
        playfield_size_height_mut_for_test(&mut self.playfield_size_height)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn playfield_size_height_mut_for_test(
    playfield_size_height: &mut Option<i32>,
) -> &mut Option<i32> {
    &mut *playfield_size_height
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_rule_handles_for_test(
        &mut self,
        handles: Option<crate::sim::type_handle_table::ResolvedRuleHandles>,
    ) {
        set_rule_handles_for_test(&mut self.rule_handles, handles)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn buildup_bypass_for_test(&self) -> bool {
        self.buildup_bypass
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn navigation_requests_land_for_test(&self) -> bool {
        self.navigation_requests.land
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn take_navigation_requests_land_for_test(&mut self) -> bool {
        self.navigation_requests.take().land
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn navigation_requests_bridges_for_test(&self) -> bool {
        self.navigation_requests.bridges
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn navigation_requests_structures_for_test(&self) -> bool {
        self.navigation_requests.structures
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn mark_navigation_requests_for_test(&mut self) {
        self.navigation_requests.land_changed();
        self.navigation_requests.bridge_changed();
        self.navigation_requests.structure_left();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn solidify_ice_for_test(&mut self, rules: &RuleSet) {
        super::ice::solidify_ice(
            self.playfield_bounds,
            &self.substrate,
            &self.interner,
            &self.session,
            &mut self.scenario_rng,
            &mut self.navigation_requests,
            &mut self.map.zone_grid,
            &mut self.map.path_grid,
            &mut self.map.structure_navigation_cells,
            &mut self.map.resolved_terrain,
            &mut self.map.dynamic_terrain_cells,
            &mut self.map.ice_cracks,
            self.map.bridge_state.as_ref(),
            &mut self.map.overlay_grid,
            &mut self.dirty_cells,
            rules,
            None,
        );
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn tick_ice_growth_for_test(&mut self, rules: &RuleSet) {
        super::ice::tick_ice_growth(
            self.playfield_bounds,
            self.playfield_size_height,
            &self.substrate.entities,
            &self.interner,
            &mut self.session,
            &mut self.scenario_rng,
            &mut self.navigation_requests,
            &mut self.map.zone_grid,
            &mut self.map.path_grid,
            &mut self.map.structure_navigation_cells,
            &mut self.map.resolved_terrain,
            &mut self.map.dynamic_terrain_cells,
            self.map.bridge_state.as_ref(),
            &mut self.map.overlay_grid,
            &mut self.dirty_cells,
            rules,
            None,
        );
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn attack_prelude_for_test(
        &mut self,
        id: u64,
        rules: &RuleSet,
    ) -> Option<(crate::sim::combat::TargetKind, i32)> {
        super::techno_ai::building_missions::attack_prelude(
            &mut self.substrate,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            &self.bombs,
            &self.map,
            &mut self.planning,
            id,
            rules,
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn set_rule_handles_for_test(
    rule_handles_slot: &mut Option<crate::sim::type_handle_table::ResolvedRuleHandles>,
    handles: Option<crate::sim::type_handle_table::ResolvedRuleHandles>,
) {
    *rule_handles_slot = handles;
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_quit_requested_for_test(&mut self, requested: bool) {
        set_quit_requested_for_test(&mut self.quit_requested, requested)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn set_quit_requested_for_test(quit_requested: &mut bool, requested: bool) {
    *quit_requested = requested;
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_connection_lost_for_test(&mut self, lost: bool) {
        set_connection_lost_for_test(&mut self.connection_lost, lost)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn set_connection_lost_for_test(connection_lost: &mut bool, lost: bool) {
    *connection_lost = lost;
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_terrain_speed_config_for_test(&mut self, config: TerrainSpeedConfig) {
        set_terrain_speed_config_for_test(&mut self.terrain_speed_config, config)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn set_terrain_speed_config_for_test(
    terrain_speed_config: &mut crate::sim::pathfinding::TerrainSpeedConfig,
    config: TerrainSpeedConfig,
) {
    *terrain_speed_config = config;
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn waves_mut_for_test(&mut self) -> &mut crate::sim::wave::WaveStore {
        &mut self.waves
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn lightning_storm_mut_for_test(
        &mut self,
    ) -> &mut crate::sim::superweapon::lightning_storm::LightningStorm {
        &mut self.lightning_storm
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn projectiles_mut_for_test(&mut self) -> &mut crate::sim::projectile::ProjectileStore {
        &mut self.projectiles
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn main_rng_mut_for_test(&mut self) -> &mut SimRng {
        &mut self.main_rng
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn warhead_anim_runtime_for_test(&self) -> &crate::sim::warhead_anim::WarheadAnimRuntime {
        &self.warhead_anim_runtime
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn warhead_anim_runtime_mut_for_test(
        &mut self,
    ) -> &mut crate::sim::warhead_anim::WarheadAnimRuntime {
        &mut self.warhead_anim_runtime
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn interner_mut_for_test(&mut self) -> &mut crate::sim::intern::StringInterner {
        &mut self.interner
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn psychic_dominator_mut_for_test(
        &mut self,
    ) -> &mut crate::sim::superweapon::psychic_dominator::PsychicDominatorState {
        &mut self.psychic_dominator
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn production_mut_for_test(&mut self) -> &mut ProductionState {
        &mut self.production
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn native_unique_ids_mut_for_test(
        &mut self,
    ) -> &mut Option<crate::sim::native_identity::NativeUniqueIdCursor> {
        &mut self.native_unique_ids
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn mapgen_rng_mut_for_test(&mut self) -> &mut SimRng {
        &mut self.mapgen_rng
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn real_cell_bridge_flags_0x1180_mut_for_test(&mut self) -> &mut RealCellBridgeFlags0x1180 {
        &mut self.map.real_cell_bridge_flags_0x1180
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn metallic_debris_mut_for_test(&mut self) -> &mut Vec<InternedId> {
        &mut self.metallic_debris
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn clear_fire_events_for_test(&mut self) {
        clear_fire_events_for_test(&mut self.fire_events)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn clear_fire_events_for_test(
    fire_events: &mut crate::sim::world::FrameChannel<crate::sim::world::SimFireEvent>,
) {
    fire_events.clear_for_test();
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn bridge_explosions_mut_for_test(&mut self) -> &mut Vec<InternedId> {
        &mut self.bridge_explosions
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn base_reservations_mut_for_test(
        &mut self,
    ) -> &mut crate::sim::cell_rect::CellReservationGrid {
        &mut self.substrate.base_reservations
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_next_stable_object_id_for_test(&mut self, next: u64) {
        set_next_stable_object_id_for_test(&mut self.substrate.next_stable_object_id, next)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn set_next_stable_object_id_for_test(
    next_stable_object_id: &mut crate::sim::world::StableIdCursor,
    next: u64,
) {
    next_stable_object_id.set_for_test(next);
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn anims_mut_for_test(&mut self) -> &mut crate::sim::anim_class::AnimStore {
        &mut self.substrate.anims
    }

    /// Saved isometric-tile replacements, reapplied on restore.
    pub fn dynamic_terrain_cells(&self) -> &crate::map::resolved_terrain::DynamicTerrainCells {
        &self.map.dynamic_terrain_cells
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn dynamic_terrain_cells_mut_for_test(
        &mut self,
    ) -> &mut crate::map::resolved_terrain::DynamicTerrainCells {
        &mut self.map.dynamic_terrain_cells
    }

    /// Install a newly constructed map grid and capture the real CellClass
    /// `0x1180` value authority after row-major OverlayPack marking.
    pub fn install_resolved_terrain_for_new_map(&mut self, resolved_terrain: ResolvedTerrainGrid) {
        self.approach_threat_memos.clear();
        self.map.ice_charges.clear();
        install_resolved_terrain_for_new_map(
            &mut self.terrain_objects,
            &mut self.houses,
            &mut self.movement_pass_cache,
            &mut self.map.resolved_terrain,
            &mut self.map.shared_cell_dummy,
            &mut self.map.real_cell_bridge_flags_0x1180,
            &mut self.map.dynamic_terrain_cells,
            &mut self.map.ice_cracks,
            resolved_terrain,
        )
    }
}

/// Install a newly constructed map grid and capture the real CellClass
/// `0x1180` value authority after row-major OverlayPack marking.
pub fn install_resolved_terrain_for_new_map(
    terrain_objects: &mut TerrainObjectStore,
    houses: &mut crate::sim::houses::Houses,
    movement_pass_cache: &mut MovementPassCache,
    resolved_terrain_grid: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &mut SharedCellDummy,
    real_cell_bridge_flags_0x1180: &mut RealCellBridgeFlags0x1180,
    dynamic_terrain_cells: &mut crate::map::resolved_terrain::DynamicTerrainCells,
    ice_cracks: &mut Vec<CrackedIce>,
    resolved_terrain: ResolvedTerrainGrid,
) {
    let grid = resolved_terrain.cell_grid();
    houses.configure_cell_grid(grid);
    terrain_objects.configure_cell_grid(grid);
    bind_shared_cell_dummy(
        resolved_terrain_grid,
        shared_cell_dummy,
        resolved_terrain.shared_cell_dummy(),
    );
    *real_cell_bridge_flags_0x1180 = resolved_terrain.capture_real_cell_bridge_flags_0x1180();
    dynamic_terrain_cells.clear();
    ice_cracks.clear();
    *resolved_terrain_grid = Some(resolved_terrain);
    // A fresh grid restarts its mutation epoch; drop any plane keyed on the old one.
    *movement_pass_cache = Default::default();
}

impl Simulation {
    /// Apply one live runtime setter and update only the allocated real-cell
    /// serialized values it changed. Missing slots remain owned solely by the
    /// process dummy and are intentionally absent from Scenario payload.
    #[cfg(any(test, feature = "test-support"))]
    pub fn apply_runtime_bridge_flag_stamp(
        &mut self,
        stamp: crate::map::bridge_facts::BridgeFlagStamp,
    ) {
        apply_runtime_bridge_flag_stamp(
            &mut self.map.resolved_terrain,
            &mut self.map.real_cell_bridge_flags_0x1180,
            stamp,
        )
    }
}

/// Apply one live runtime setter and update only the allocated real-cell
/// serialized values it changed. Missing slots remain owned solely by the
/// process dummy and are intentionally absent from Scenario payload.
#[cfg(any(test, feature = "test-support"))]
pub fn apply_runtime_bridge_flag_stamp(
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    real_cell_bridge_flags_0x1180: &mut RealCellBridgeFlags0x1180,
    stamp: crate::map::bridge_facts::BridgeFlagStamp,
) {
    let Some(terrain) = resolved_terrain.as_ref() else {
        return;
    };
    if !terrain.bridge_flag_authority_matches_shape(&*real_cell_bridge_flags_0x1180) {
        *real_cell_bridge_flags_0x1180 = terrain.capture_real_cell_bridge_flags_0x1180();
    }
    let updates = resolved_terrain
        .as_mut()
        .expect("terrain presence checked before runtime bridge setter")
        .apply_runtime_bridge_flag_stamp(stamp);
    for (index, flags) in updates {
        real_cell_bridge_flags_0x1180.set_allocated_cell(index, flags);
    }
}

impl Simulation {
    /// High-bridge anchor construction uses the same literal setter as bridge
    /// damage/repair, but it additionally creates the family/anchor relations
    /// from which Rust derives live bridge topology.
    pub(crate) fn apply_runtime_bridge_mark_stamp(
        resolved_terrain: &mut Option<ResolvedTerrainGrid>,
        real_cell_bridge_flags_0x1180: &mut RealCellBridgeFlags0x1180,
        stamp: crate::map::bridge_facts::BridgeFlagStamp,
        family: crate::map::bridge_facts::BridgeStampFamily,
    ) {
        let Some(terrain) = resolved_terrain.as_ref() else {
            return;
        };
        if !terrain.bridge_flag_authority_matches_shape(real_cell_bridge_flags_0x1180) {
            *real_cell_bridge_flags_0x1180 = terrain.capture_real_cell_bridge_flags_0x1180();
        }
        let updates = resolved_terrain
            .as_mut()
            .expect("terrain presence checked before runtime bridge Mark setter")
            .apply_runtime_bridge_mark_stamp(stamp, family);
        for (index, flags) in updates {
            real_cell_bridge_flags_0x1180.set_allocated_cell(index, flags);
        }
    }

    /// Synthetic fixtures may assign a detached grid directly. Production
    /// construction binds both owners, but gameplay must still read the live
    /// handle attached to the actual CellClass table it queried.
    pub fn effective_shared_cell_dummy(&self) -> SharedCellDummy {
        effective_shared_cell_dummy(
            self.map.resolved_terrain.as_ref(),
            &self.map.shared_cell_dummy,
        )
    }
}

/// Synthetic fixtures may assign a detached grid directly. Production
/// construction binds both owners, but gameplay must still read the live
/// handle attached to the actual CellClass table it queried.
pub fn effective_shared_cell_dummy(
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
) -> SharedCellDummy {
    terrain
        .map(ResolvedTerrainGrid::shared_cell_dummy)
        .unwrap_or_else(|| (*shared_cell_dummy).clone())
}

/// Install the Scenario cursor advanced by the pre-IsoMapPack Fill pass.
/// Called only by sim's opaque bootstrap owner; Main remains independently
/// owned by the terrain variant selector.
pub(in crate::sim) fn install_terrain_load_advanced_scenario_rng(
    rng: &mut SimRng,
    scenario_rng: SimRng,
) {
    *rng = scenario_rng;
}

/// Install the Main cursor advanced by one-time terrain variant-table
/// generation. Called only by sim's opaque bootstrap owner; Scenario
/// remains independently owned by the Fill pass.
pub(in crate::sim) fn install_variant_advanced_main_rng(sim_rng: &mut SimRng, main_rng: SimRng) {
    *sim_rng = main_rng;
}

impl Simulation {
    /// Bind a successful fresh or saved scenario to the retained process Main
    /// cell: the process cell takes this simulation's staged cursor, and the
    /// simulation continues from that same cursor in its own generator.
    /// App orchestration must first cancel the outgoing playback callbacks.
    ///
    /// Residual (sim-scale deviation, docs/en/sim-thread.md): gamemd's one Main
    /// RNG serves the logic's sounds and the interface alike; here the
    /// simulation thread and the app each draw their own copy from the
    /// install on. Main is outside saves and the state hash, so only which
    /// random voice or variation plays can differ from gamemd.
    pub fn install_fresh_process_main(&mut self, process: &MainRng) {
        install_fresh_process_main(&self.main_rng, process)
    }
}

/// Bind a successful fresh or saved scenario to the retained process Main
/// cell: the process cell takes this simulation's staged cursor, and the
/// simulation continues from that same cursor in its own generator.
/// App orchestration must first cancel the outgoing playback callbacks.
///
/// Residual (sim-scale deviation, docs/en/sim-thread.md): gamemd's one Main
/// RNG serves the logic's sounds and the interface alike; here the
/// simulation thread and the app each draw their own copy from the
/// install on. Main is outside saves and the state hash, so only which
/// random voice or variation plays can differ from gamemd.
pub fn install_fresh_process_main(main_rng: &SimRng, process: &MainRng) {
    // Two streams from one cursor is the intent: from here the app and
    // the simulation each draw their own.
    process.install((*main_rng).clone());
}

/// Install the process MapGen cursor prepared by the bootstrap owner.
pub(in crate::sim) fn install_generated_mapgen_rng(sim_rng: &mut SimRng, mapgen_rng: SimRng) {
    *sim_rng = mapgen_rng;
}

impl Simulation {
    /// Publish a completed RMG run into the resident process cursor. Original
    /// Generate598960 advances MapGen in place and returns without restoring
    /// it; preview OK/Cancel leave it unchanged (59664C,59951F..599527).
    pub fn install_mapgen_continuation(
        &mut self,
        continuation: crate::rng_continuation::MapGenRngContinuation,
    ) {
        install_mapgen_continuation(&mut self.mapgen_rng, continuation)
    }
}

/// Publish a completed RMG run into the resident process cursor. Original
/// Generate598960 advances MapGen in place and returns without restoring
/// it; preview OK/Cancel leave it unchanged (59664C,59951F..599527).
pub fn install_mapgen_continuation(
    mapgen_rng: &mut SimRng,
    continuation: crate::rng_continuation::MapGenRngContinuation,
) {
    install_generated_mapgen_rng(mapgen_rng, SimRng::from_mapgen_continuation(continuation));
}

impl Simulation {
    /// Carry the resident process cursor through a fresh Scenario replacement.
    /// Original52FC20 reseeds Scenario/Main only. The outgoing world remains
    /// inactive throughout loading, so this opaque snapshot has no competing
    /// draw authority and the fresh bootstrap consumes it exactly once.
    pub fn mapgen_continuation_for_fresh_load(
        &self,
    ) -> crate::rng_continuation::MapGenRngContinuation {
        self.mapgen_rng.mapgen_continuation()
    }

    /// Campaign ClearScene/SetDefaults retain these Scenario flag bits. The
    /// inactive loader can carry their existing owners' draw-free projection
    /// through map reads without creating a second mutable flags word.
    /// Original683610/686B20; cold Scenario ctor6833F3 word0x8088.
    pub fn retained_campaign_special_flags(&self) -> crate::map::basic::SpecialFlagsSection {
        retained_campaign_special_flags(&self.session, self.map.bridge_state.as_ref())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn dirty_cells_for_test(&self) -> &DirtyCells {
        &self.dirty_cells
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn dirty_cells_mut_for_test(&mut self) -> &mut DirtyCells {
        &mut self.dirty_cells
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn ore_growth_state_for_test(&self) -> &crate::sim::ore_growth::OreGrowthState {
        &self.ore_growth_state
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn validate_side_registry_for_load_for_test(
        &self,
        rules: &RuleSet,
    ) -> Result<(), crate::sim::snapshot_restore::SnapshotRestoreError> {
        self.validate_side_registry_for_load(rules)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn effective_shared_cell_dummy_for_test(
        &self,
    ) -> crate::map::resolved_terrain::SharedCellDummy {
        super::effective_shared_cell_dummy(
            self.map.resolved_terrain.as_ref(),
            &self.map.shared_cell_dummy,
        )
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn raw_cell_occupation_for_test(&self) -> &RawCellOccupationGrid {
        &self.substrate.raw_cell_occupation
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn reserve_base_cell_for_test(&mut self, rx: i32, ry: i32, reservation_arg: i32) {
        self.substrate.base_reservations.reserve(
            self.map.resolved_terrain.as_ref(),
            rx,
            ry,
            reservation_arg,
        );
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn base_reservations_dummy_mask_for_test(&self) -> u128 {
        self.substrate.base_reservations.dummy_mask()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn repair_zone_hierarchy_around_cell_for_test(
        &mut self,
        cell: (i16, i16),
        bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    ) {
        let terrain = self.map.resolved_terrain.as_ref().unwrap();
        let zones = self.map.zone_grid.as_mut().unwrap();
        crate::sim::pathfinding::zone::repair_zone_hierarchy_around_cell(
            zones,
            cell,
            bounds,
            terrain,
            &[],
        );
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn apply_radiation_detonation_for_test(
        &mut self,
        detonation: crate::sim::radiation::RadDetonation,
        theater: &str,
        rules: &RuleSet,
    ) {
        let mut light_deltas = Vec::new();
        self.radiation.apply_detonation(
            detonation,
            self.session.binary_frame(),
            theater,
            rules,
            self.map.resolved_terrain.as_ref(),
            &mut light_deltas,
        );
        self.lighting_sources.apply_radiation_deltas(light_deltas);
    }
}

/// Test-only bridge for callers outside `vera20k-sim` that pass a
/// [`crate::sim::light_sources::LightingSources`] alongside a radiation
/// detonation.
#[cfg(any(test, feature = "test-support"))]
pub struct RadiationTestHandle<'a> {
    radiation: &'a mut crate::sim::radiation::RadiationState,
}

#[cfg(any(test, feature = "test-support"))]
impl RadiationTestHandle<'_> {
    pub fn apply_detonation(
        &mut self,
        det: crate::sim::radiation::RadDetonation,
        frame: u32,
        theater: &str,
        rules: &RuleSet,
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
        lights: &mut crate::sim::light_sources::LightingSources,
    ) {
        let mut light_deltas = Vec::new();
        self.radiation
            .apply_detonation(det, frame, theater, rules, terrain, &mut light_deltas);
        lights.apply_radiation_deltas(light_deltas);
    }
}

/// Campaign ClearScene/SetDefaults retain these Scenario flag bits. The
/// inactive loader can carry their existing owners' draw-free projection
/// through map reads without creating a second mutable flags word.
/// Original683610/686B20; cold Scenario ctor6833F3 word0x8088.
pub fn retained_campaign_special_flags(
    session: &ScenarioSession,
    bridge_state: Option<&BridgeRuntimeState>,
) -> crate::map::basic::SpecialFlagsSection {
    crate::map::basic::SpecialFlagsSection {
        inert: Some(session.no_damage()),
        tiberium_grows: Some(session.tiberium_grows_flag()),
        tiberium_spreads: Some(session.tiberium_spreads_flag()),
        destroyable_bridges: Some(bridge_state.is_none_or(|state| state.is_destroyable())),
        harvester_immune: Some(session.harvester_immune()),
        ..Default::default()
    }
}
