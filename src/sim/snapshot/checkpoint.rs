//! Exact offline continuation. Player saves deliberately reset process state.

use super::*;
use crate::sim::{rng::SimRng, runtime::SimRuntime, scenario_session::ScenarioGameMode};
use crate::util::save_codec;
use anyhow::{Result, ensure};

const MAX_BYTES: usize = 64 << 20;

#[derive(Deserialize)]
struct Checkpoint {
    sim: Simulation,
    main: SimRng,
    managers: ManagerStores,
    continuation: SnapshotContinuation<[ZoneLevelGraph; ZONE_PRECHECK_LEVELS]>,
}

impl Simulation {
    fn check_offline_checkpoint(&self) -> Result<()> {
        ensure!(
            self.session.game_mode() == ScenarioGameMode::Skirmish
                && self.session.started()
                && self.session.network_command_timing().is_none(),
            "expected an active offline skirmish"
        );
        ensure!(
            self.ext_modules.is_empty(),
            "checkpoint contains extension modules"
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
    pub fn skirmish_checkpoint(&self) -> Result<Vec<u8>> {
        self.check_offline_checkpoint()?;
        let bytes = save_codec::serialize(&(
            self,
            &self.main_rng,
            ManagerStoresRef::capture(self),
            self.checkpoint_continuation(),
        ))?;
        ensure!(bytes.len() <= MAX_BYTES, "checkpoint too large");
        Ok(bytes)
    }
}

impl SimRuntime {
    /// Rebuild against a freshly authored runtime, keeping its trusted drivers.
    pub fn restore_skirmish_checkpoint(
        &mut self,
        bytes: &[u8],
        tick: u64,
        hash: u64,
    ) -> Result<()> {
        let fresh = &self.simulation;
        fresh.check_offline_checkpoint()?;
        ensure!(
            fresh.session.tick() == 0 && bytes.len() <= MAX_BYTES,
            "invalid checkpoint start"
        );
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
        sim.check_offline_checkpoint()?;
        ensure!(
            sim.session.tick() == tick
                && sim.session.seed() == fresh.session.seed()
                && sim.session.map_name() == fresh.session.map_name()
                && sim.session.rule_policy() == fresh.session.rule_policy()
                && sim.session.control_grants() == fresh.session.control_grants()
                && sim.session.pixel_conversion_bounds() == fresh.session.pixel_conversion_bounds()
                && sim.houses().len() == fresh.houses().len(),
            "checkpoint session differs"
        );
        sim.session.validate_restored_control_grants(sim.houses())?;
        sim.bind_checkpoint_drivers(fresh)?;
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
        ensure!(
            restored.state_hash() == hash,
            "checkpoint hash differs: expected {hash:#018x}, restored {:#018x}",
            restored.state_hash()
        );
        self.simulation = restored;
        Ok(())
    }
}
