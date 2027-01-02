//! Exact offline continuation. Player saves deliberately reset process state.

use super::*;
use crate::sim::commander_bridge::ReplayTrips;
use crate::sim::ext_state::PendingOrder;
use crate::sim::timer::CdTimer;
use crate::sim::{rng::SimRng, runtime::SimRuntime};
use crate::util::gzip::CompressedBuffer;
use crate::util::save_codec;
use anyhow::{Result, ensure};

#[derive(Deserialize)]
struct Checkpoint {
    sim: Simulation,
    main: SimRng,
    managers: ManagerStores,
    continuation: SnapshotContinuation<[ZoneLevelGraph; ZONE_PRECHECK_LEVELS]>,
}

/// An in-memory cursor in a replay that is already open.
pub struct ReplayPoint {
    data: CompressedBuffer,
    extras: CompressedBuffer,
    tick: u64,
    hash: u64,
}

/// One committed frame as a recording stores it.
pub struct ReplayBoundary {
    pub world: Vec<u8>,
    pub extras: Vec<u8>,
    pub tick: u64,
    pub hash: u64,
}

/// The ordinary save codec deliberately resets these on a player load.
/// Cache them separately to preserve the player save layout.
#[derive(Serialize, Deserialize)]
struct ViewerExtras {
    reports: Vec<u64>,
    trailers: Vec<(u64, CdTimer)>,
    cells: Option<crate::map::resolved_terrain::ReplayCells>,
    orders: Vec<PendingOrder>,
    bot_seats: Vec<u8>,
    stopped_bots: Vec<u8>,
    trips: ReplayTrips,
    /// Each house's recorded last stand, in house order; `None` for a house
    /// no recorded commander plays.
    computers: Vec<Option<bool>>,
}

impl ReplayPoint {
    pub fn storage(&self) -> usize {
        self.data.storage().saturating_add(self.extras.storage())
    }

    pub fn tick(&self) -> u64 {
        self.tick
    }
}

impl Simulation {
    pub const MAX_CHECKPOINT_BYTES: usize = 64 << 20;

    fn check_offline_checkpoint(&self) -> Result<()> {
        ensure!(
            self.session.is_offline_skirmish()
                && self.session.started()
                && !self.has_suspended_frame()
                && self.ext_modules.valid_saved_projectile_paths()
                && self.session.network_command_timing().is_none(),
            "expected an active offline skirmish"
        );
        ensure!(
            self.scenario_rng.valid_checkpoint()
                && self.main_rng.valid_checkpoint()
                && self.mapgen_rng.valid_checkpoint(),
            "invalid checkpoint random cursor"
        );
        Ok(())
    }

    /// Capture only simulation data, without player save metadata or resources.
    pub fn skirmish_checkpoint(&mut self) -> Result<Vec<u8>> {
        self.check_offline_checkpoint()?;
        ensure!(
            !self.ext_modules.recorded_bots().playing() && !self.playing_computer_inputs(),
            "cannot save a viewer as a player checkpoint"
        );
        self.encode_checkpoint()
    }

    fn encode_checkpoint(&mut self) -> Result<Vec<u8>> {
        self.ext_modules.begin_checkpoint_encoding();
        let encoded = save_codec::serialize(&(
            &*self,
            &self.main_rng,
            ManagerStoresRef::capture(self),
            self.checkpoint_continuation(),
        ));
        self.ext_modules.end_checkpoint_encoding();
        let bytes = encoded?;
        ensure!(
            bytes.len() <= Simulation::MAX_CHECKPOINT_BYTES,
            "checkpoint too large"
        );
        Ok(bytes)
    }

    pub fn replay_point(&mut self) -> Result<ReplayPoint> {
        let (world, extras) = self.replay_payload()?;
        Ok(ReplayPoint {
            data: CompressedBuffer::new(&world)?,
            extras: CompressedBuffer::new(&extras)?,
            tick: self.session.tick(),
            hash: self.state_hash(),
        })
    }

    /// The boundary of a match that is being recorded, as its playback will
    /// reach it, with the hash that playback has there.
    pub fn recording_boundary(&mut self) -> Result<ReplayBoundary> {
        let hash = self.action_world_hash();
        // A second hash of the whole world, between two frames of the match.
        // Release builds leave it out: every restore checks the hash again,
        // so a difference costs a slower jump and never shows a wrong world.
        let (payload, restored) = self.as_playback(|world| {
            (
                world.replay_payload(),
                cfg!(debug_assertions).then(|| world.state_hash()),
            )
        })?;
        ensure!(
            restored.is_none_or(|restored| restored == hash),
            "the recorded world differs from the match"
        );
        let (world, extras) = payload?;
        Ok(ReplayBoundary {
            world,
            extras,
            tick: self.session.tick(),
            hash,
        })
    }

    /// The same boundary is used by a local rewind and by the indexed
    /// recording writer. This does not change the player save codec.
    pub fn replay_payload(&mut self) -> Result<(Vec<u8>, Vec<u8>)> {
        ensure!(
            self.session.is_battle() && !self.has_suspended_frame(),
            "no replay frame boundary"
        );
        self.ext_modules.recorded_bots().check()?;
        self.check_computer_inputs()?;
        let mut reports = Vec::new();
        let mut trailers = Vec::new();
        for (id, actor, _) in self.entities().iter_with_hot() {
            if self.entities().gattling(id).report_latched() {
                reports.push(id);
            }
            if let Some(rocket) = actor.locomotor.as_ref().and_then(|l| l.rocket_runtime()) {
                trailers.push((id, rocket.replay_trailer_timer()));
            }
        }
        let extra = ViewerExtras {
            reports,
            trailers,
            cells: self
                .map
                .resolved_terrain
                .as_ref()
                .map(|grid| grid.replay_cells()),
            orders: self.ext_modules.recorded_bots().waiting_orders().to_vec(),
            bot_seats: self.ext_modules.recorded_bots().seats().to_vec(),
            stopped_bots: self.ext_modules.recorded_bots().stopped().to_vec(),
            trips: self.commander_profiles_mut().copy_for_replay(),
            computers: self
                .houses
                .order()
                .iter()
                .map(|id| self.houses[id].recorded_commander())
                .collect(),
        };
        let mut extras = save_codec::serialize(&extra)?;
        if let Some(counts) = self.raw_cell_occupation().replay_infantry_counts() {
            extras.extend_from_slice(b"IC01");
            for count in counts {
                extras.extend_from_slice(&count.to_le_bytes());
            }
        }
        ensure!(
            extras.len() <= Self::MAX_CHECKPOINT_BYTES,
            "replay extras too large"
        );
        Ok((self.encode_checkpoint()?, extras))
    }
}

impl SimRuntime {
    /// Rebuild against a freshly authored runtime, keeping its trusted drivers.
    pub fn restore_skirmish_checkpoint(&self, bytes: &[u8], tick: u64, hash: u64) -> Result<Self> {
        let fresh = &self.simulation;
        fresh.check_offline_checkpoint()?;
        ensure!(
            fresh.session.tick() == 0
                && !fresh.ext_modules.recorded_bots().playing()
                && !fresh.playing_computer_inputs()
                && bytes.len() <= Simulation::MAX_CHECKPOINT_BYTES,
            "invalid checkpoint start"
        );
        self.restore_checkpoint(bytes, tick, hash, None)
    }

    /// Only accepts an opaque point captured by this process. The caller
    /// owns the replay cursor, network checksum ring and presentation reset.
    pub fn restore_replay_point(&self, point: &ReplayPoint) -> Result<Self> {
        self.restore_replay_payload(
            &point.data.decode()?,
            &point.extras.decode()?,
            point.tick,
            point.hash,
        )
    }

    /// An older minute may lack information needed for a later clear even
    /// though the hash at the jump itself matches. Let seek retry from an
    /// exact point. An authored start has no earlier journal to replay.
    pub fn restore_indexed_minute(
        &self,
        world: &[u8],
        extra: &[u8],
        tick: u64,
        hash: u64,
    ) -> Result<Self> {
        self.restore_boundary(world, extra, tick, hash, true)
    }

    /// A minute is admitted against a prepared viewer. Only the original
    /// runtime supplies module code, drivers, rules and terrain.
    pub fn restore_replay_payload(
        &self,
        world: &[u8],
        extra: &[u8],
        tick: u64,
        hash: u64,
    ) -> Result<Self> {
        self.restore_boundary(world, extra, tick, hash, false)
    }

    fn restore_boundary(
        &self,
        world: &[u8],
        extra: &[u8],
        tick: u64,
        hash: u64,
        indexed: bool,
    ) -> Result<Self> {
        ensure!(
            world.len() <= Simulation::MAX_CHECKPOINT_BYTES
                && extra.len() <= Simulation::MAX_CHECKPOINT_BYTES,
            "replay boundary too large"
        );
        let (state, rest): (ViewerExtras, _) = save_codec::deserialize_with_remainder(extra)?;
        let counts = rest.strip_prefix(b"IC01");
        let required = self.resources.rules.counts_cell_infantry_for_owner_reset();
        ensure!(
            rest.is_empty() || (required && counts.is_some()),
            "trailing replay cache data"
        );
        ensure!(
            !indexed || !required || counts.is_some(),
            "legacy minute lacks infantry counts"
        );
        ensure!(
            state.bot_seats == self.simulation.ext_modules.recorded_bots().seats(),
            "replay cache bot seats differ"
        );
        let mut runtime = self.restore_checkpoint(world, tick, hash, Some(state))?;
        if let Some(bytes) = counts {
            let grid = &mut runtime.simulation.substrate.raw_cell_occupation;
            ensure!(
                bytes.len() == (grid.entry_count() + 1) * 4,
                "invalid replay infantry counts"
            );
            let counts: Vec<_> = bytes
                .chunks_exact(4)
                .map(|chunk| i32::from_le_bytes(chunk.try_into().unwrap()))
                .collect();
            ensure!(
                grid.resume_infantry_counts(&counts),
                "infantry grid differs"
            );
        }
        Ok(runtime)
    }

    fn restore_checkpoint(
        &self,
        bytes: &[u8],
        tick: u64,
        hash: u64,
        mut viewer: Option<ViewerExtras>,
    ) -> Result<Self> {
        let fresh = &self.simulation;
        let (
            Checkpoint {
                mut sim,
                main,
                mut managers,
                continuation,
            },
            tail,
        ) = save_codec::deserialize_with_remainder(bytes)?;
        ensure!(tail.is_empty(), "trailing checkpoint data");
        sim.main_rng = main;
        sim.session.publish_started();
        if let Some(extra) = &viewer {
            // Whom the viewer shows is not part of the recording: a jump
            // changes the time, not the view.
            sim.session = sim.session.with_replay_view(Some(&fresh.session));
            ensure!(
                sim.session.is_battle()
                    && sim.session.execution_topology() == fresh.session.execution_topology()
                    && !sim.has_suspended_frame()
                    && sim.ext_modules.valid_saved_projectile_paths()
                    && sim.scenario_rng.valid_checkpoint()
                    && sim.main_rng.valid_checkpoint()
                    && sim.mapgen_rng.valid_checkpoint()
                    && extra
                        .trips
                        .keys()
                        .all(|house| sim.houses().order().contains(house)),
                "invalid replay checkpoint"
            );
        } else {
            sim.check_offline_checkpoint()?;
        }
        ensure!(
            sim.session.tick() == tick
                && sim.session.seed() == fresh.session.seed()
                && sim.session.map_name() == fresh.session.map_name()
                && sim.session.rule_policy() == fresh.session.rule_policy()
                && sim.session.control_grants() == fresh.session.control_grants()
                && sim.session.pixel_conversion_bounds() == fresh.session.pixel_conversion_bounds()
                && sim.session.admitted_control_source_count()
                    == fresh.session.admitted_control_source_count()
                && sim
                    .session
                    .network_sources(sim.houses().len())
                    .eq(fresh.session.network_sources(fresh.houses().len()))
                && sim.houses().order() == fresh.houses().order(),
            "checkpoint session differs"
        );
        sim.session.validate_restored_control_grants(sim.houses())?;
        sim.ext_modules
            .bind_checkpoint_modules(&fresh.ext_modules)?;
        sim.ext_driver = fresh.ext_driver;
        saved_ids::check_saved_interned_ids(&managers, sim.interner().len())?;
        sim.bind_checkpoint_drivers(fresh)?;
        if let Some(extra) = &mut viewer {
            if fresh.playing_computer_inputs() {
                sim.resume_computers(fresh, &extra.computers)?;
            }
            sim.ext_modules.recorded_bots_mut().resume(
                fresh.ext_modules.recorded_bots(),
                std::mem::take(&mut extra.stopped_bots),
                std::mem::take(&mut extra.orders),
            );
            for &(id, timer) in &extra.trailers {
                let rocket = sim
                    .substrate
                    .entities
                    .get_mut(id)
                    .and_then(|e| e.locomotor.as_mut())
                    .and_then(|l| l.rocket_runtime_mut())
                    .ok_or_else(|| anyhow::anyhow!("missing replay rocket {id}"))?;
                rocket.resume_replay_trailer(timer);
            }
            for &id in &extra.reports {
                if !sim.substrate.entities.contains(id) {
                    return Err(anyhow::anyhow!("missing replay actor {id}"));
                }
                // Re-arms the latch even from an unwritten row (the latch
                // makes the stored value non-default); absent ids were
                // rejected above, matching the old get_mut gate.
                sim.substrate.entities.resume_gattling_report_loop(id);
            }
        }
        managers.install_decoded(&mut sim);
        let terrain = self
            .presentation_terrain()
            .ok_or_else(|| anyhow::anyhow!("missing checkpoint terrain"))?
            .clone();
        let (mut restored, _) = sim.restore_world(
            managers,
            Some(continuation),
            None,
            &self.resources.rules,
            terrain,
            *fresh.terrain_speed_config(),
        )?;
        restored.prepare_authored_replay_world();
        if let Some(extra) = viewer {
            restored
                .commander_profiles_mut()
                .restore_replay_trips(extra.trips);
            if let Some(cells) = &extra.cells {
                let map = &mut restored.map;
                ensure!(
                    map.resolved_terrain.as_mut().is_some_and(|grid| {
                        grid.resume_replay_cells_with_blocks(cells, |x, y| {
                            if let Some(path) = &mut map.path_grid {
                                std::sync::Arc::make_mut(path).block_structure_cell(x, y);
                            }
                        })
                    }),
                    "replay terrain differs"
                );
            }
        }
        ensure!(
            restored.state_hash() == hash,
            "checkpoint hash differs: expected {hash:#018x}, restored {:#018x}",
            restored.state_hash()
        );
        Ok(Self {
            simulation: restored,
            resources: self.resources.clone(),
        })
    }
}

#[cfg(test)] // shared by test groups
mod tests {
    use super::*;
    use crate::sim::house_state::HouseState;

    #[test]
    fn recorded_computer_checkpoint_preserves_the_seat_and_never_becomes_a_player_save() {
        let mut sim = Simulation::with_seed(197);
        let owner = sim.intern("Commander");
        sim.houses
            .register(HouseState::new(owner, 0, Some(owner), false, 1000, 10));
        sim.session
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
        sim.session.publish_started();
        let player = sim.skirmish_checkpoint().unwrap();
        let player_hash = sim.state_hash();
        sim.play_computer_inputs().unwrap();
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .use_recorded_commander(true);
        assert!(!sim.ext_modules.recorded_bots().playing());
        assert!(
            sim.skirmish_checkpoint()
                .unwrap_err()
                .to_string()
                .contains("viewer")
        );
        let tick = sim.session.tick();
        let hash = sim.state_hash();
        let (world, extras) = sim.replay_payload().unwrap();
        let viewer = SimRuntime::from_simulation(sim);
        assert!(
            viewer
                .restore_skirmish_checkpoint(&player, tick, player_hash)
                .is_err()
        );

        let (mut data, tail): (ViewerExtras, _) =
            save_codec::deserialize_with_remainder(&extras).unwrap();
        assert!(tail.is_empty());
        assert_eq!(data.computers, [Some(true)]);
        assert!(data.trips.is_empty());
        assert!(data.bot_seats.is_empty());
        for (changed, reason) in [
            (Vec::<Option<bool>>::new(), "computer seat count differs"),
            (vec![None], "computer identity differs"),
        ] {
            data.computers = changed;
            let bad = save_codec::serialize(&data).unwrap();
            let err = viewer
                .restore_replay_payload(&world, &bad, tick, hash)
                .err()
                .unwrap();
            assert!(err.to_string().contains(reason), "{err}");
        }

        // The ordinary game hash still covers a recorded stance. Mutating
        // that bit must invalidate the boundary even with no bot modules.
        let mut altered = viewer.simulation.clone();
        altered
            .houses
            .get_mut(&owner)
            .unwrap()
            .use_recorded_commander(false);
        assert_ne!(altered.state_hash(), hash);
        assert_eq!(viewer.simulation.state_hash(), hash);
    }

    #[test]
    fn a_jump_keeps_water_blocked_after_the_overlay_itself_has_gone() {
        use crate::map::resolved_terrain::{test_flat_cell, test_grid, zone_class};
        use crate::rules::terrain_rules::LandType;
        let mut sim = Simulation::with_seed(197);
        let owner = sim.intern("Commander");
        sim.houses
            .register(HouseState::new(owner, 0, Some(owner), false, 1000, 10));
        sim.session
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
        sim.session.publish_started();
        sim.play_computer_inputs().unwrap();
        let terrain = test_grid(20, 20, |x, y| {
            let mut cell = test_flat_cell(x, y);
            if y == 9 {
                cell.land_type = LandType::Water.as_index();
                cell.base_land_type = cell.land_type;
                cell.zone_type = zone_class::WATER;
                cell.ground_walk_blocked = true;
                cell.base_ground_walk_blocked = true;
            }
            cell
        });
        sim.install_resolved_terrain_for_new_map(terrain);
        *sim.overlay_grid_mut_for_test() = Some(crate::sim::overlay_grid::OverlayGrid::new(20, 20));
        sim.rebuild_zone_grid(&crate::sim::pathfinding::PathGrid::new(20, 20));
        sim.prepare_authored_replay_world();
        let before = sim.replay_point().unwrap();
        let viewer = SimRuntime::from_simulation(sim.clone());
        let cell = sim
            .map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(9, 9)
            .unwrap();
        cell.overlay_blocks = true;
        cell.overlay_zone_type = Some(zone_class::IMPASSABLE);
        cell.zone_type = zone_class::IMPASSABLE;
        let point = sim.replay_point().unwrap();
        let restored = viewer.restore_replay_point(&point).unwrap();
        assert_eq!(restored.simulation.state_hash(), point.hash);
        let grid = restored.simulation.path_grid().unwrap();
        assert!(!grid.cell(9, 9).unwrap().ground_walkable);
        assert!(grid.cell(10, 9).unwrap().ground_walkable);
        let rewound = restored.restore_replay_point(&before).unwrap();
        assert!(rewound.simulation.path_grid().unwrap().cell(9, 9).unwrap().ground_walkable);
        let forward = rewound.restore_replay_point(&point).unwrap();
        assert!(!forward.simulation.path_grid().unwrap().cell(9, 9).unwrap().ground_walkable);
    }

    #[test]
    fn a_jump_keeps_the_view_the_viewer_chose() {
        use crate::map::resolved_terrain::{test_flat_cell, test_grid};

        let mut sim = Simulation::with_seed(197);
        let owner = sim.intern("Commander");
        sim.houses
            .register(HouseState::new(owner, 0, Some(owner), false, 1000, 10));
        sim.session
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
        sim.session.publish_started();
        sim.play_computer_inputs().unwrap();
        sim.install_resolved_terrain_for_new_map(test_grid(20, 20, test_flat_cell));
        *sim.overlay_grid_mut_for_test() = Some(crate::sim::overlay_grid::OverlayGrid::new(20, 20));
        sim.rebuild_zone_grid(&crate::sim::pathfinding::PathGrid::new(20, 20));
        sim.prepare_authored_replay_world();
        // The recording was made by a player, before any viewer opened it.
        let point = sim.replay_point().unwrap();
        for observer in [true, false] {
            let mut viewer = SimRuntime::from_simulation(sim.clone());
            viewer.simulation.set_replay_observer(observer);
            let restored = viewer.restore_replay_point(&point).unwrap();
            assert_eq!(restored.simulation.session().replay_observer(), observer);
        }
    }

    #[test]
    fn a_later_clear_after_seeking_uses_the_recorded_balance() {
        use crate::map::resolved_terrain::{test_flat_cell, test_grid};
        use crate::sim::movement::locomotor::MovementLayer;
        use crate::sim::occupancy::RawCellKey;
        use crate::sim::runtime::SimResources;

        let rules = crate::rules::ruleset::RuleSet::from_ini(
            &crate::rules::ini_parser::IniFile::from_str("[General]\nFixOriginalBugs=yes\n"),
        )
        .unwrap();
        let mut sim = Simulation::with_seed(197);
        let owner = sim.intern("Commander");
        sim.houses
            .register(HouseState::new(owner, 0, Some(owner), false, 1000, 10));
        sim.session
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
        sim.session.publish_started();
        sim.play_computer_inputs().unwrap();
        sim.install_resolved_terrain_for_new_map(test_grid(20, 20, test_flat_cell));
        *sim.overlay_grid_mut_for_test() = Some(crate::sim::overlay_grid::OverlayGrid::new(20, 20));
        sim.rebuild_zone_grid(&crate::sim::pathfinding::PathGrid::new(20, 20));
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        sim.prepare_authored_replay_world();
        let grid = &mut sim.substrate.raw_cell_occupation;
        grid.mark_ground(10, 10, 0x10);
        grid.mark_ground_infantry_for_test(10, 10, 4, owner);
        grid.mark_ground_infantry_for_test(10, 10, 8, owner);
        let (world, extras) = sim.replay_payload().unwrap();
        let tick = sim.session().tick();
        let hash = sim.state_hash();
        let mut viewer = SimRuntime::from_simulation(sim);
        viewer.resources = std::sync::Arc::new(SimResources::new(rules));
        let (_, tail) = save_codec::deserialize_with_remainder::<ViewerExtras>(&extras).unwrap();
        let legacy = &extras[..extras.len() - tail.len()];
        assert!(
            viewer
                .restore_indexed_minute(&world, legacy, tick, hash)
                .is_err()
        );
        assert!(
            viewer
                .restore_indexed_minute(&world, &extras[..extras.len() - 1], tick, hash)
                .is_err()
        );
        let mut loaded = viewer
            .restore_indexed_minute(&world, &extras, tick, hash)
            .unwrap();
        for (mask, expected) in [(4, Some(owner)), (8, None)] {
            for rt in [&mut viewer, &mut loaded] {
                let grid = &mut rt.simulation.substrate.raw_cell_occupation;
                grid.write_occupant(
                    RawCellKey::Real(10, 10),
                    MovementLayer::Ground,
                    mask,
                    Some(owner),
                    false,
                );
                assert_eq!(grid.ground_infantry_owner(10, 10), expected);
            }
            assert_eq!(
                viewer.simulation.state_hash(),
                loaded.simulation.state_hash()
            );
        }
    }
}
