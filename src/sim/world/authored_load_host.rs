//! Simulation-owned effects for the fresh authored OverlayPack/Recalc corridor.

use crate::assets::asset_manager::AssetManager;
use crate::map::authored_overlay::{
    AuthoredOverlayCellRef, AuthoredOverlayLoadHost, MapLoadDirtyKind, NativeOverlayCellTarget,
};
use crate::map::overlay_mark::OverlayCellAnim;
use crate::map::resolved_terrain::{
    AutomaticTubeAllocation, AutomaticTubeRequest, ResolvedTerrainGrid, TerrainTileAnimation,
};
use crate::sim::anim_class::{
    AnimConstructorInput, AnimDrawRuntime, AnimSpawnError, AnimWorldCoord,
};
use crate::sim::components::AnimClassSpawnDescriptor;
use crate::sim::overlay_mark_host::OverlayCellAnimGround;
use crate::sim::world::Simulation;

use super::load_object_lifecycle::{LoadOverlayHandle, LoadOverlayLifecycleError};
use crate::sim::anim_class::spawn_anim_at_world_with_constructor;
use crate::sim::overlay_mark_host::construct_overlay_cell_anim;
use crate::sim::overlay_mark_host::tint_overlay_cell_anim;

const TILE_ANIM_DRAW_FLAGS: u32 = 0x1600;

#[derive(Debug, thiserror::Error)]
pub enum SimulationAuthoredLoadError {
    #[error("fresh authored load has no native-ID cursor")]
    MissingNativeIdentity,
    #[error(transparent)]
    OverlayLifecycle(#[from] LoadOverlayLifecycleError),
    #[error(transparent)]
    Anim(#[from] AnimSpawnError),
}

/// Narrow host over the one staged Simulation. Geometry, overlay identity, and
/// Recalc projection remain map-owned by `AuthoredOverlayFinalizer`.
pub(crate) struct SimulationAuthoredLoadHost<'a> {
    sim: &'a mut Simulation,
    rules: &'a mut crate::rules::ruleset::RuleSet,
    assets: &'a AssetManager,
    theater_ext: &'a str,
    theater_name: &'a str,
}

impl<'a> SimulationAuthoredLoadHost<'a> {
    pub(crate) fn new(
        sim: &'a mut Simulation,
        rules: &'a mut crate::rules::ruleset::RuleSet,
        assets: &'a AssetManager,
        theater_ext: &'a str,
        theater_name: &'a str,
    ) -> Self {
        Self {
            sim,
            rules,
            assets,
            theater_ext,
            theater_name,
        }
    }

    fn next_native_id(&mut self) -> Result<i32, SimulationAuthoredLoadError> {
        self.sim
            .native_unique_ids
            .as_mut()
            .map(|cursor| cursor.next_id())
            .ok_or(SimulationAuthoredLoadError::MissingNativeIdentity)
    }

    fn real_coord(cell: AuthoredOverlayCellRef) -> Option<(u16, u16)> {
        matches!(cell.target, NativeOverlayCellTarget::Real(_))
            .then_some((cell.coord.0 as u16, cell.coord.1 as u16))
    }

    fn spawn_load_anim(
        &mut self,
        anim_name: &str,
        world: AnimWorldCoord,
        mut descriptor: AnimClassSpawnDescriptor,
    ) -> Result<u64, SimulationAuthoredLoadError> {
        self.rules.bind_authored_load_anim(
            anim_name,
            self.assets,
            self.theater_ext,
            self.theater_name,
        );
        descriptor.type_name = self.sim.interner.intern(anim_name);
        let native_unique_id = self.next_native_id()?;
        let id = spawn_anim_at_world_with_constructor(
            self.sim.object_placement_scope_depth(),
            &mut self.sim.substrate,
            &mut self.sim.interner,
            &mut self.sim.terrain_objects,
            &self.sim.ore_growth_config,
            &mut self.sim.ore_growth_state,
            &self.sim.session,
            &mut self.sim.scenario_rng,
            &mut self.sim.native_unique_ids,
            &mut self.sim.lifecycle_test_events,
            &mut self.sim.sound_events,
            &mut self.sim.projectiles,
            &mut self.sim.map.resolved_terrain,
            &self.sim.map.shared_cell_dummy,
            &mut self.sim.map.overlay_grid,
            &mut self.sim.map.smudge_grid,
            &mut self.sim.dirty_cells,
            &mut self.sim.alpha_shapes,
            self.rules,
            descriptor,
            world,
            AnimConstructorInput::AssignedIdentity(native_unique_id),
            Some(&self.sim.houses),
        )?;
        // What the constructor left for the world lands with it, at load.
        self.sim
            .apply_world_follow_ups(self.rules, &mut crate::sim::world::FrameEffects::default());
        Ok(id)
    }
}

impl AuthoredOverlayLoadHost for SimulationAuthoredLoadHost<'_> {
    type Handle = LoadOverlayHandle;
    type Error = SimulationAuthoredLoadError;
    type CellAnim = crate::sim::overlay_mark_host::OverlayCellAnimHandle;

    fn try_construct_overlay(
        &mut self,
        _overlay_id: crate::rules::overlay_types::OverlayId,
        cell: (u16, u16),
    ) -> Result<Option<Self::Handle>, Self::Error> {
        if self.sim.native_unique_ids.is_none() {
            return Err(SimulationAuthoredLoadError::MissingNativeIdentity);
        }
        let stable_id = self.sim.substrate.allocate_stable_id();
        let (objects, cursor) = (
            &mut self.sim.load_objects,
            self.sim
                .native_unique_ids
                .as_mut()
                .expect("native cursor checked above"),
        );
        objects
            .construct_overlay(stable_id, cell, || cursor.next_id())
            .map(Some)
            .map_err(Into::into)
    }

    fn begin_mark(
        &mut self,
        handle: Self::Handle,
        _anchor: AuthoredOverlayCellRef,
    ) -> Result<(), Self::Error> {
        self.sim.load_objects.begin_mark(handle, None)?;
        Ok(())
    }

    fn next_scenario_raw(&mut self) -> u32 {
        self.sim.scenario_rng.next_u32()
    }

    fn allocate_automatic_tube(
        &mut self,
        _request: AutomaticTubeRequest,
    ) -> Result<AutomaticTubeAllocation, Self::Error> {
        Ok(AutomaticTubeAllocation::Allocated {
            native_unique_id: self.next_native_id()?,
            registry_append_allowed: true,
        })
    }

    fn publish_dirty(
        &mut self,
        kind: MapLoadDirtyKind,
        cell: AuthoredOverlayCellRef,
    ) -> Result<(), Self::Error> {
        let Some(coord) = Self::real_coord(cell) else {
            return Ok(());
        };
        match kind {
            MapLoadDirtyKind::BaseMarkTactical | MapLoadDirtyKind::WallTactical => {
                self.sim.dirty_cells.mark_tactical(coord);
            }
            MapLoadDirtyKind::WallRadar => self.sim.dirty_cells.mark_radar([coord]),
        }
        Ok(())
    }

    fn construct_terrain_attached_anim(
        &mut self,
        request: &TerrainTileAnimation,
    ) -> Result<(), Self::Error> {
        let descriptor = AnimClassSpawnDescriptor {
            type_name: Default::default(),
            rx: request.rx,
            ry: request.ry,
            sub_x: crate::util::fixed_math::SimFixed::from_num(
                request
                    .world_x
                    .wrapping_sub(i32::from(request.rx).wrapping_mul(256)),
            ),
            sub_y: crate::util::fixed_math::SimFixed::from_num(
                request
                    .world_y
                    .wrapping_sub(i32::from(request.ry).wrapping_mul(256)),
            ),
            z: u8::try_from(
                request
                    .world_z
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
        let id = self.spawn_load_anim(
            &request.anim_name,
            AnimWorldCoord {
                x: request.world_x,
                y: request.world_y,
                z: request.world_z,
            },
            descriptor,
        )?;
        let applied = self
            .sim
            .substrate
            .set_terrain_anim_z_adjust_after_construction(id, request.z_adjust);
        debug_assert!(applied);
        Ok(())
    }

    fn merge_wall_zone(&mut self, _cell: AuthoredOverlayCellRef) -> Result<(), Self::Error> {
        // The map owner already applies the synchronous cell-zone merge. The
        // global zone/connectivity rebuild is deliberately deferred until the
        // final post-object sweep.
        Ok(())
    }

    fn observe_blocker_count_increment(
        &mut self,
        _cell: AuthoredOverlayCellRef,
    ) -> Result<(), Self::Error> {
        Ok(())
    }

    fn spawn_cell_anim(
        &mut self,
        _handle: Self::Handle,
        request: OverlayCellAnim<'_>,
        terrain: &ResolvedTerrainGrid,
    ) -> Result<Self::CellAnim, Self::Error> {
        self.rules.bind_authored_load_anim(
            request.anim,
            self.assets,
            self.theater_ext,
            self.theater_name,
        );
        let ground = OverlayCellAnimGround::read(terrain, &request);
        let native_unique_id = self.next_native_id()?;
        // The common constructor publishes the original cell's light read
        // into the same ordered initialization timeline as later buildings.
        Ok(construct_overlay_cell_anim(
            self.sim.object_placement_scope_depth(),
            &mut self.sim.substrate,
            &mut self.sim.interner,
            &mut self.sim.terrain_objects,
            &self.sim.ore_growth_config,
            &mut self.sim.ore_growth_state,
            &self.sim.session,
            &mut self.sim.scenario_rng,
            &mut self.sim.native_unique_ids,
            &mut self.sim.lifecycle_test_events,
            &mut self.sim.sound_events,
            &mut self.sim.projectiles,
            &mut self.sim.map.resolved_terrain,
            &self.sim.map.shared_cell_dummy,
            &mut self.sim.map.overlay_grid,
            &mut self.sim.map.smudge_grid,
            &mut self.sim.dirty_cells,
            &mut self.sim.alpha_shapes,
            self.rules,
            request,
            ground,
            AnimConstructorInput::AssignedIdentity(native_unique_id),
            Some(&self.sim.houses),
        )?)
    }

    fn tint_cell_anim(
        &mut self,
        anim: Self::CellAnim,
        tiberium: crate::rules::tiberium_type::TiberiumTypeId,
    ) {
        tint_overlay_cell_anim(
            &mut self.sim.substrate.anims,
            &mut self.sim.lighting_sources,
            self.rules,
            anim,
            tiberium,
        );
    }

    fn finish_common(&mut self, handle: Self::Handle) -> Result<(), Self::Error> {
        self.sim
            .load_objects
            .finish_common(handle, &mut self.sim.substrate.pending_delete)?;
        Ok(())
    }

    fn finish_slope_survivor(&mut self, handle: Self::Handle) -> Result<(), Self::Error> {
        self.sim.load_objects.finish_slope_survivor(handle)?;
        Ok(())
    }

    fn drain_deferred(&mut self) -> Result<(), Self::Error> {
        self.sim.process_pending_delete_with(
            self.rules,
            &mut crate::sim::world::FrameEffects::default(),
            0,
            false,
        );
        Ok(())
    }
}

#[cfg(all(test, tests_sim_world_a_b))]
mod tests {
    use super::*;
    use crate::map::source::test_support::TestDirectory;
    use crate::rules::{
        art_data::ArtRegistry, ini_parser::IniFile, native_processing::RulesLayerStack,
        ruleset::RuleSet,
    };
    use crate::sim::world::display_layers::DisplayLayer;
    use crate::sim::{native_identity::NativeUniqueIdCursor, snapshot::GameSnapshot};

    fn load_rules() -> RuleSet {
        let art_ini =
            IniFile::from_str("[LATE]\nLayer=ground\nShadow=no\nRate=900\nStartSound=TileStart\n");
        let processed = RulesLayerStack::new(IniFile::from_str("[Animations]\n0=LATE\n"))
            .process_with_fixed_art_and_sounds(
                &art_ini,
                &crate::rules::sound_ini::SoundRegistry::from_ini(&IniFile::from_str(
                    "[SoundList]\n0=TileStart\n",
                )),
            )
            .expect("process canonical ART read admission");
        let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
        rules.install_art_data(ArtRegistry::from_ini(&art_ini));
        rules
    }

    #[test]
    fn lazy_authored_binding_reaches_constructor_display_sound_and_snapshot_owner() {
        let root = TestDirectory::new("authored-art-owner");
        // The bounds binder consumes this SHP header; no pixel decode is
        // involved in this synthetic constructor/ownership regression.
        root.write("LATE.SHP", &[0, 0, 1, 0, 1, 0, 2, 0]);
        let assets = AssetManager::from_loose_root_for_test(root.path());
        let request = TerrainTileAnimation {
            rx: 1,
            ry: 2,
            anim_name: "LATE".into(),
            world_x: 384,
            world_y: 640,
            world_z: 208,
            z_adjust: -7,
        };
        let mut rules = load_rules();
        assert!(rules.art().scheduler_anim_types().is_empty());
        assert_eq!(
            rules
                .art()
                .anim_runtime_config("LATE")
                .unwrap()
                .raw_shp_frame_count,
            None
        );
        let before_rules_hash = rules.simulation_config_hash();
        // Native snapshot load resets Scenario RNG to Seed(0). This fixture
        // consumes no Scenario draws, so use that seed to compare the full
        // world across the ordinary in-scenario restore handoff.
        let mut sim = Simulation::with_seed(0);
        sim.session
            .set_map_name_for_test("authored ART owner".into());
        sim.native_unique_ids = Some(NativeUniqueIdCursor::test_at_current_value(700));
        let before_rng = crate::sim::world::sim_state_access::rng_state(
            &sim.scenario_rng,
            &sim.main_rng,
            &sim.mapgen_rng,
        );
        SimulationAuthoredLoadHost::new(&mut sim, &mut rules, &assets, "TEM", "TEMPERATE")
            .construct_terrain_attached_anim(&request)
            .expect("bind the map-discovered root before construction");

        let (&id, anim) = sim.anims().next().expect("one constructed terrain Anim");
        assert_eq!(sim.anims().count(), 1);
        assert_eq!(anim.native_unique_id(), 701);
        assert_eq!(anim.effective_end(), 2);
        assert_eq!(anim.z_adjust(), -7);
        assert!(anim.terrain_attached() && anim.use_cell_drawer() && anim.start_sound_active());
        assert_eq!(
            crate::sim::anim_class::anim_display_layer(
                &sim.substrate.anims,
                &sim.substrate.entities,
                &sim.interner,
                sim.map.resolved_terrain.as_ref(),
                id,
                &rules
            ),
            Some(DisplayLayer::GROUND)
        );
        assert_eq!(sim.substrate.display.members(DisplayLayer::GROUND), &[id]);
        assert_eq!(sim.live_object_order_snapshot(), vec![id]);
        assert_eq!(
            crate::sim::world::sim_state_access::rng_state(
                &sim.scenario_rng,
                &sim.main_rng,
                &sim.mapgen_rng
            ),
            before_rng,
            "no RandomRate means no constructor draw"
        );
        assert!(sim.sound_events.iter().any(|event| matches!(event,
            crate::sim::world::SimSoundEvent::AnimationStarted { anim_id, .. } if *anim_id == id)));
        assert_eq!(
            rules
                .art()
                .anim_runtime_config("LATE")
                .unwrap()
                .raw_shp_frame_count,
            Some(2)
        );
        assert!(rules.art().scheduler_anim_types().contains("LATE"));
        let bound_rules_hash = rules.simulation_config_hash();
        assert_ne!(
            bound_rules_hash, before_rules_hash,
            "bound assets enter the authoritative rules fingerprint"
        );

        let bytes =
            GameSnapshot::save_validated(&sim, 1234, bound_rules_hash, "authored ART owner", 0);
        assert!(
            GameSnapshot::load_validated(&bytes, 1234, before_rules_hash, "authored ART owner")
                .is_err()
        );
        let mut restored =
            GameSnapshot::load_validated(&bytes, 1234, bound_rules_hash, "authored ART owner")
                .expect("snapshot accepts the final bound owner")
                .sim;
        restored.restore_after_snapshot_load().unwrap();
        crate::sim::world::sim_state_access::retain_process_state_for_load(
            &mut restored.substrate.raw_cell_occupation,
            &mut restored.session,
            &mut restored.main_rng,
            &mut restored.mapgen_rng,
            &mut restored.map.resolved_terrain,
            &mut restored.map.shared_cell_dummy,
            crate::sim::world::SnapshotProcessState::Live(&sim),
        );
        assert_eq!(
            crate::sim::world::sim_state_access::rng_state(
                &restored.scenario_rng,
                &restored.main_rng,
                &restored.mapgen_rng
            ),
            crate::sim::world::sim_state_access::rng_state(
                &sim.scenario_rng,
                &sim.main_rng,
                &sim.mapgen_rng
            )
        );
        assert_eq!(restored.state_hash(), sim.state_hash());
        assert_eq!(
            crate::sim::anim_class::anim_display_layer(
                &restored.substrate.anims,
                &restored.substrate.entities,
                &restored.interner,
                restored.map.resolved_terrain.as_ref(),
                id,
                &rules
            ),
            Some(DisplayLayer::GROUND)
        );

        // A fresh staged load does not inherit the previous match's bound set.
        let mut reload_rules = load_rules();
        let mut reload = Simulation::with_seed(0);
        reload
            .session
            .set_map_name_for_test("authored ART owner".into());
        reload.native_unique_ids = Some(NativeUniqueIdCursor::test_at_current_value(700));
        SimulationAuthoredLoadHost::new(
            &mut reload,
            &mut reload_rules,
            &assets,
            "TEM",
            "TEMPERATE",
        )
        .construct_terrain_attached_anim(&request)
        .unwrap();
        assert_eq!(reload_rules.simulation_config_hash(), bound_rules_hash);
        assert_eq!(reload.state_hash(), sim.state_hash());
    }

    /// A rock the map places on a cliff's steep ramp stays there and units
    /// walk around it.
    #[test]
    fn a_map_rock_on_a_steep_cell_blocks_the_path() {
        use crate::map::authored_overlay::{AuthoredOverlayFinalizer, NativeOverlayMapShape};
        use crate::map::cell_index::CellGrid;
        use crate::map::map_file::AuthoredOverlayPackReceipt;
        use crate::map::overlay::{OverlayDataPack, OverlayIdentityPack};
        use crate::sim::pathfinding::{PathGrid, find_path};

        const ROCK: (u16, u16) = (6, 6);
        let root = TestDirectory::new("authored-steep-rock");
        let assets = AssetManager::from_loose_root_for_test(root.path());
        let mut rules = load_rules();
        let overlays = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(
            &IniFile::from_str(
                "[OverlayTypes]\n0=ROCK\n\
                 [ROCK]\nIsARock=yes\nLand=Rock\nNoUseTileLandType=yes\n",
            ),
            None,
        );
        let load = |identity: Vec<u8>, sim: &mut Simulation, rules: &mut RuleSet| {
            let mut terrain = crate::map::resolved_terrain::test_grid(
                13,
                13,
                crate::map::resolved_terrain::test_loader_clear_cell,
            );
            terrain
                .cell_mut_for_test(ROCK.0, ROCK.1)
                .expect("steep cell")
                .slope_type = 8;
            let mut host = SimulationAuthoredLoadHost::new(sim, rules, &assets, "TEM", "TEMPERATE");
            let payload = AuthoredOverlayFinalizer::new(
                &mut terrain,
                NativeOverlayMapShape::new(6, 6),
                &overlays,
                &Default::default(),
                &std::collections::BTreeSet::from([0]),
                4,
                crate::rules::rule_policy::AuthoredCratePolicy::Keep,
                &mut host,
            )
            .run(AuthoredOverlayPackReceipt::from_parts_for_test(
                OverlayIdentityPack::from_decoded(identity, CellGrid::Retail),
                OverlayDataPack::from_decoded(Vec::new(), CellGrid::Retail),
            ))
            .expect("load the overlay packs");
            let overlay =
                crate::sim::overlay_grid::OverlayGrid::from_finalized_map_payload(payload)
                    .cell(ROCK.0, ROCK.1)
                    .overlay_id;
            let path = find_path(&PathGrid::from_resolved_terrain(&terrain), (6, 4), (6, 8))
                .expect("open ground around the steep cell");
            (overlay, path.contains(&ROCK))
        };
        let mut sim = Simulation::with_seed(0);
        sim.native_unique_ids = Some(NativeUniqueIdCursor::test_at_current_value(700));

        let empty = vec![u8::MAX; 512 * 7];
        assert_eq!(load(empty.clone(), &mut sim, &mut rules), (None, true));
        let mut rock = empty;
        rock[usize::from(ROCK.1) * 512 + usize::from(ROCK.0)] = 0;
        assert_eq!(load(rock, &mut sim, &mut rules), (Some(0), false));
    }
}
