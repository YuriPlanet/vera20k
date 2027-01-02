//! Deterministic state hashing for the Simulation.
//!
//! Produces a reproducible u64 hash over the entire simulation state:
//! tick counter, RNG state, production queues, fog-of-war, entity components.
//! Used for replay verification and desync detection in multiplayer.
//!
//! The hash is a tree of digests. Each part of the state has a digest of its
//! own, and the hash folds those in a fixed order
//! ([`Simulation::state_hash_owners`] lists them). Each House, each viewer's
//! fog grids and each live entity has a digest that its part folds in turn,
//! while navigation folds its retained rows and graph. Where the tree splits
//! depends on the state alone, never on the thread count, and so does the
//! hash.
//!
//! Dependency rules: same as sim/ (depends on rules/, map/; never render/ui/audio/net).

use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};

use super::Simulation;
use crate::sim::game_entity::GameEntity;
use crate::sim::overlay_grid::OverlayCell;
use crate::sim::parallel;
use crate::util::state_hasher::{self, FrameHasher};

/// How many parts [`Simulation::state_hash`] folds. Its owners list one
/// more, the interner, which the hash leaves out.
const PART_COUNT: usize = 41;

/// [`Simulation::state_hash_owners`]: each part's name and digest.
pub type StateHashOwners = [(&'static str, u64); PART_COUNT + 1];

/// How many real cells one scan for a bridge anchored on the shared dummy
/// cell reads: one job of the worker pool.
const ANCHOR_SCAN_CELLS: usize = 1 << 14;

mod entity;

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::anim_class::AnimStore;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::bridge_state::BridgeRuntimeState;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::crates::CrateAuthority;
use crate::sim::entity_store::{EntityStore, LiveSlot};
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::house_state::HouseState;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::particles::ParticleSystemStore;
use crate::sim::power_system::PowerStates;
use crate::sim::production::ProductionState;
use crate::sim::projectile::ProjectileStore;
use crate::sim::radiation::RadiationState;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::score::TerminalScore;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::superweapon::AresChronoWarps;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::superweapon::lightning_storm::LightningStorm;
use crate::sim::superweapon::psychic_dominator::PsychicDominatorState;
use crate::sim::superweapon::unit_delivery::UnitDeliveryState;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::OwnerVisibility;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::{ActiveWaveLinks, WaveStore};
#[cfg(feature = "unit-ai-split")]
use crate::sim::world::hash_profile;
use crate::sim::world::ice::hash_ice_cracks;
use crate::sim::world::ion_blast::hash_ion_blasts;
use crate::sim::world::sim_state_access::effective_shared_cell_dummy;
use crate::sim::world::terrain_deformation::hash_terrain_dent;
use crate::sim::world::type_tech_levels::hash_type_tech_levels;
use entity::hash_entity;

fn hash_projectile_target(
    target: crate::sim::projectile::ProjectileTarget,
    hasher: &mut impl Hasher,
) {
    match target {
        crate::sim::projectile::ProjectileTarget::Entity(id) => {
            0u8.hash(hasher);
            id.hash(hasher);
        }
        crate::sim::projectile::ProjectileTarget::Cell { rx, ry } => {
            1u8.hash(hasher);
            rx.hash(hasher);
            ry.hash(hasher);
        }
        crate::sim::projectile::ProjectileTarget::None => {
            2u8.hash(hasher);
        }
        crate::sim::projectile::ProjectileTarget::DummyCell => {
            3u8.hash(hasher);
        }
        crate::sim::projectile::ProjectileTarget::Terrain(id) => {
            // Bullet+10C retains a distinct Object pointer kind. Keep all
            // established tags stable and never alias Entity(id) to a tree.
            4u8.hash(hasher);
            id.hash(hasher);
        }
    }
}

/// Fold the direct House CRC fields around CurrentIQ in native order.
///
/// gamemd-derived: raw House CRC `0x00502D60..0x0050303F` folds Production at
/// `0x00502E58`, AutocreateAllowed at `0x00502E66`, AITriggersActive at
/// `0x00502E74`, and CurrentIQ at `0x00502E90`; exhaustive census finds no
/// direct AutoBaseBuilding (`House+0x1F3`) feed.
fn hash_house_ai_activation_fields(
    house: &crate::sim::house_state::HouseState,
    hasher: &mut impl Hasher,
) {
    house.ai_activation().production.hash(hasher);
    house.ai_activation().autocreate_allowed.hash(hasher);
    house.ai_activation().ai_triggers_active.hash(hasher);
    house.current_iq().hash(hasher);
}

impl Simulation {
    /// Read-only Rust diagnostic projections through the existing hash owners.
    /// These are attribution receipts, never gameplay/native golden inputs.
    /// Everything [`Self::state_hash`] folds falls under one of these, so two
    /// clients' lists, as a match that never started reports them, name what
    /// differs. `interner` is outside the hash: it tells apart two clients
    /// whose Houses and objects differ only in how names were numbered.
    pub fn state_hash_owners(&self) -> StateHashOwners {
        let parts = self.state_hash_parts();
        let interner = digest(|h| self.interner.fold_names(h));
        let mut owners = [("interner", interner); PART_COUNT + 1];
        owners[..PART_COUNT].copy_from_slice(&parts);
        owners
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn hash_owner_diagnostics_for_test(&self) -> [(&'static str, u64); 17] {
        // The snapshot tests' owner selection, houses through projectiles:
        // the clocks before them and the Scenario RNG after them stay out.
        self.state_hash_owners()[1..18]
            .try_into()
            .expect("17 retained owner groups")
    }

    /// Deterministic state hash over canonicalized simulation state: the
    /// digests of the parts [`Self::state_hash_owners`] lists but the
    /// interner, folded in that order.
    pub fn state_hash(&self) -> u64 {
        fold_parts(&self.state_hash_parts())
    }

    /// The state a replay without the controllers can check: everything but
    /// the bots' memory and the computer players' private history. Never used
    /// for network checksums, saves or recordings that run the controllers.
    pub fn action_world_hash(&self) -> u64 {
        let bots = self.ext_modules.recorded_bots();
        fold_parts(&self.hash_parts_for(bots.playing() || bots.capturing(), true))
    }

    /// Every part of the state hash with its digest, in fold order.
    ///
    /// The parts folded whole, each House, each viewer's fog grids, the
    /// fog's sight and memory, the scans for a real cell anchoring its bridge
    /// on the shared dummy cell and every live entity are the leaves of one
    /// call on the worker pool. This thread then folds the Houses, the
    /// entities, the fog and the shared dummy cell from them.
    fn state_hash_parts(&self) -> [(&'static str, u64); PART_COUNT] {
        self.hash_parts_for(
            self.ext_modules.recorded_bots().playing(),
            self.computer_inputs.playing(),
        )
    }

    fn hash_parts_for(&self, recorded: bool, computers: bool) -> [(&'static str, u64); PART_COUNT] {
        let terrain = self.map.resolved_terrain.as_ref();
        let frame = self.session.binary_frame();
        let parts: [(&'static str, Source<'_>); PART_COUNT] = [
            (
                "clocks",
                job(|h| {
                    self.session.tick().hash(h);
                    frame.hash(h);
                }),
            ),
            ("houses", Source::Houses),
            ("entities", Source::Entities),
            (
                "raw_occupation",
                job(|h| self.substrate.fold_raw_cell_occupation(h)),
            ),
            (
                "cell_memberships",
                job(|h| self.substrate.occupancy.hash_memberships(h)),
            ),
            (
                "hidden_occupation",
                job(|h| self.substrate.fold_hidden_occupation(h)),
            ),
            ("air_slots", job(|h| self.substrate.fold_air_slots(h))),
            (
                "base_reservations",
                job(|h| self.substrate.fold_base_reservations(h)),
            ),
            // Local graph updates keep route-selection history even when the
            // terrain and the Houses' threat values are the same. A load
            // rebuilds the hierarchy, so its hash may differ from the live
            // one before the save.
            ("navigation_history", Source::Navigation),
            // The trigger runtime in its four parts, so a start that failed
            // on it says whether locals, globals or the map's definitions
            // (action operands among them) differed. Its latches are save
            // and lockstep state; their camera and message outcomes stay
            // with the app and are not hashed.
            (
                "trigger_globals",
                job(|h| self.trigger_runtime.hash_globals(h)),
            ),
            (
                "trigger_locals",
                job(|h| self.trigger_runtime.hash_locals(h)),
            ),
            (
                "trigger_definitions",
                Source::Job(Box::new(|| self.trigger_runtime.definition_digest())),
            ),
            (
                "trigger_live",
                job(|h| {
                    if recorded {
                        self.trigger_runtime.hash_live_world(h);
                    } else {
                        self.trigger_runtime.hash_live(h);
                    }
                }),
            ),
            (
                "team_script_vm",
                job(|h| self.team_script_vm.hash_state(frame as i32, h)),
            ),
            ("fog_alliances", Source::Fog),
            ("power", job(|h| hash_power_states(&self.power_states, h))),
            ("planning", job(|h| self.planning.hash_state(h))),
            (
                "projectiles",
                job(|h| hash_projectiles(&self.interner, &self.projectiles, h)),
            ),
            // The Scenario's RNG; the Main stream is a process global.
            ("scenario_rng", job(|h| self.scenario_rng.hash_state(h))),
            (
                "mapgen_rng",
                job(|h| hash_network_mapgen(&self.session, &self.mapgen_rng, h)),
            ),
            // The next native unique ids decide the identities of future
            // objects, and so guided projectile steering; the saved prefix
            // and phase also decide a fresh map read's continuation. They
            // are independent of Rust's stable handles.
            ("native_unique_ids", job(|h| self.native_unique_ids.hash(h))),
            (
                "tech_levels",
                job(|h| hash_type_tech_levels(&self.type_tech_levels, h)),
            ),
            (
                "playfield",
                job(|h| {
                    hash_playfield_authority(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        self.playfield_revision,
                        h,
                    )
                }),
            ),
            // The active objects' logic order, which decides the order they
            // reconcile in, then the display order.
            (
                "object_order",
                job(|h| {
                    self.substrate.logic.as_slice().hash(h);
                    self.substrate.display.fold_hash(h);
                }),
            ),
            ("game_options", job(|h| self.session.fold_game_options(h))),
            (
                "bridges",
                job(|h| {
                    hash_bridge_state(&self.map.bridge_state, h);
                    if let Some(spans) = self
                        .map
                        .resolved_terrain
                        .as_ref()
                        .and_then(|t| t.bridge_spans())
                    {
                        b"elevated-spans-v1".hash(h);
                        spans.state().hash(h);
                    }
                    self.map.pending_bridge_collapses.hash_state(h);
                    // The resolved terrain is derived and stays out; the
                    // real cells' saved bridge flags are folded once, from
                    // their saved owner.
                    b"real-cell-bridge-flags-v2".hash(h);
                    self.map.real_cell_bridge_flags_0x1180.hash(h);
                }),
            ),
            (
                "terrain_cells",
                job(|h| {
                    b"dynamic-terrain-cells-v2".hash(h);
                    self.map.dynamic_terrain_cells.hash_simulation(h);
                    hash_ice_cracks(&self.map.ice_cracks, h);
                    if !self.map.ice_charges.is_empty() {
                        b"ice-charges-v1".hash(h);
                        self.map.ice_charges.hash(h);
                    }
                    hash_terrain_dent(&self.map.terrain_dent, h);
                }),
            ),
            (
                "burrowing",
                job(|h| {
                    if let Some(terrain) = terrain {
                        terrain.hash_burrowing_permissions(h);
                    }
                }),
            ),
            (
                "map_objects",
                job(|h| {
                    hash_overlay_grid(&self.map.overlay_grid, h);
                    hash_crate_authority(&self.map.crate_authority, h);
                    hash_smudge_grid(&self.map.smudge_grid, h);
                    hash_radiation(&self.radiation, h);
                }),
            ),
            (
                "effects",
                job(|h| {
                    hash_ion_blasts(&self.ion_blasts, h);
                    // The per-warhead creation-interval counters decide
                    // later detonations in every build; an untouched
                    // runtime contributes no bytes.
                    self.warhead_anim_runtime.hash_state(h);
                    self.kamikaze.fold_hash(h);
                    hash_waves(&self.waves, &self.active_wave_links, h);
                    self.disk_lasers.hash_state(h);
                    self.substrate.spotlights.hash_state(h);
                }),
            ),
            (
                "super_weapons",
                job(|h| {
                    hash_super_weapons(
                        &self.super_weapons,
                        &self.lightning_storm,
                        &self.psychic_dominator,
                        &self.unit_deliveries,
                        &self.ares_chrono_warps,
                        &self.ares_firestorm,
                        &self.ares_tunnels,
                        h,
                    )
                }),
            ),
            ("shared_cell_dummy", Source::SharedCellDummy),
            (
                "scenario_identity",
                job(|h| {
                    self.session.fold_identity(self.houses.order(), h);
                    self.session.pixel_conversion_bounds().hash(h);
                }),
            ),
            (
                "anims",
                job(|h| {
                    hash_anims(&self.substrate.anims, &self.substrate.logic, h);
                    hash_voxel_anims(&self.substrate.voxel_anims, h);
                }),
            ),
            (
                "particles",
                job(|h| hash_particle_systems(&self.substrate.particle_systems, h)),
            ),
            (
                "type_identities",
                job(|h| {
                    if let Some(made_up) = self.ares_made_up_rules.as_ref() {
                        b"ares-made-up-rules-v1".hash(h);
                        made_up.hash(h);
                    }
                    let mut voxel_damage = self.voxel_type_damage_identity_entries().peekable();
                    if voxel_damage.peek().is_some() {
                        b"voxel-type-damage-v1".hash(h);
                        for (id, name, damage) in voxel_damage {
                            id.0.hash(h);
                            name.hash(h);
                            damage.hash(h);
                        }
                    }
                    if !self.building_upgrade_art_names().is_empty() {
                        b"building-upgrade-type-art-v458".hash(h);
                        self.building_upgrade_art_names().hash(h);
                    }
                }),
            ),
            (
                "object_lifecycle",
                job(|h| {
                    self.substrate.next_stable_object_id.hash(h);
                    self.substrate.next_air_tracker_order.hash(h);
                    // Each object's custom sound, which a trigger action
                    // sets and the object's save keeps.
                    if !self.object_custom_sounds.is_empty() {
                        b"object-custom-sounds-v1".hash(h);
                        self.object_custom_sounds.hash(h);
                    }
                    if !self.auto_death_objects.is_empty() {
                        b"phobos-auto-death-objects-v1".hash(h);
                        self.auto_death_objects.ids().hash(h);
                    }
                    if !self.transport_reloaders.is_empty() {
                        b"phobos-transport-reloaders-v1".hash(h);
                        self.transport_reloaders.ids().hash(h);
                    }
                    // The objects waiting for deletion, in order and with
                    // duplicates kept, after their count.
                    self.substrate.pending_delete.hash_state(h);
                    if !self.substrate.ares_temporal_factory_refresh().is_empty() {
                        b"ares-temporal-factory-refresh-v1".hash(h);
                        self.substrate.ares_temporal_factory_refresh().hash(h);
                    }
                    self.load_objects.hash_state(h);
                }),
            ),
            (
                "ext_modules",
                job(|h| {
                    // Wasm extension modules; absent from stock play.
                    if recorded {
                        self.ext_modules.hash_recorded_bots(h);
                    } else if !self.ext_modules.is_empty() {
                        self.ext_modules.hash_state(h);
                    }
                }),
            ),
            (
                "batching",
                job(|h| {
                    // Path searches waiting for the next frame's batch.
                    if let Some(batch) = &self.path_batch {
                        b"path-batch-v2".hash(h);
                        batch.hash(h);
                    }
                    // Whether target scans are batched, which also spreads
                    // the patrol scans and updates teams on their own turns;
                    // the scans' answers live within a pass.
                    if self.scan_batch.is_some() {
                        b"scan-batch-v1".hash(h);
                    }
                    // Whether turns draw from their own streams
                    // (`turn_streams`).
                    if self.turn_streams {
                        b"turn-streams-v1".hash(h);
                    }
                }),
            ),
            (
                "production",
                job(|h| {
                    hash_production(
                        &self.production,
                        &self.terrain_objects,
                        &self.ore_growth_config,
                        &self.ore_growth_state,
                        h,
                    )
                }),
            ),
            (
                "terminal_score",
                job(|h| hash_terminal_score_snapshot(&self.terminal_score_snapshot, h)),
            ),
        ];

        // The leaves, roughly the costliest first, so that none starts last
        // and runs on alone.
        let entities = &self.substrate.entities;
        let cells = terrain.map_or(0, |terrain| terrain.cells().len());
        let mut leaves = vec![Leaf::FogSight];
        leaves.extend(self.houses.iter().map(Leaf::House));
        leaves.extend(
            parts
                .iter()
                .enumerate()
                .filter_map(|(index, (_, source))| match source {
                    Source::Job(fold) => Some(Leaf::Part(index, &**fold)),
                    _ => None,
                }),
        );
        leaves.push(Leaf::FogMemory);
        leaves.extend(self.fog.by_owner().values().map(Leaf::FogPlane));
        leaves.extend(
            (0..cells)
                .step_by(ANCHOR_SCAN_CELLS)
                .map(|start| Leaf::DummyAnchors(start..cells.min(start + ANCHOR_SCAN_CELLS))),
        );

        // Whether a real cell's bridge anchor or an entity's target retains
        // the shared dummy cell. Each scan only ever raises it, and one
        // raised spares the scans after it, so the answer after the join is
        // the same whichever thread found it first.
        let retained = AtomicBool::new(false);
        let run = |_: usize, leaf: &Leaf<'_>| {
            #[cfg(feature = "unit-ai-split")]
            let _job = hash_profile::Guard::new(match leaf {
                Leaf::FogPlane(_) => hash_profile::FOG_PLANES,
                _ => hash_profile::JOBS,
            });
            match leaf {
                Leaf::Part(_, fold) => fold(),
                Leaf::House(house) => {
                    digest(|h| hash_houses(&self.session, [*house], computers, h))
                }
                Leaf::FogPlane(plane) => plane.cells_digest(),
                Leaf::FogSight => digest(|h| self.fog.hash_sight(h)),
                Leaf::FogMemory => digest(|h| self.fog.hash_memory(h)),
                Leaf::DummyAnchors(range) => {
                    if let Some(terrain) = terrain
                        && !retained.load(Ordering::Relaxed)
                        && range.clone().any(|index| anchors_dummy(terrain, index))
                    {
                        retained.store(true, Ordering::Relaxed);
                    }
                    0
                }
            }
        };
        let network = self.session.execution_topology().is_lockstep();
        let pick = |index| {
            let slot = entities.live_slot(index)?;
            let entity = slot.entity()?;
            if let Some(terrain) = terrain
                && !retained.load(Ordering::Relaxed)
                && entity_targets_dummy(terrain, entity, slot.attack_target().target())
            {
                retained.store(true, Ordering::Relaxed);
            }
            let foot_air = slot.foot_air();
            Some(entity_digest(
                entity,
                entities.cloak(entity.stable_id()),
                slot,
                entities.damage_fires(slot.id()),
                slot.rocking(),
                slot.berserk(),
                slot.low_bridge_tube_state(),
                entities.gattling(slot.id()),
                slot.kratos_aircraft_attitude(),
                slot.rare_links(),
                slot.invulnerability(),
                foot_air,
                slot.parasite(),
                slot.production_start_price(),
                slot.nominal_survivor(),
                &self.substrate.slave_managers,
                &self.substrate.spawn_managers,
                &self.substrate.miners,
                &self.bombs,
                frame,
                network,
            ))
        };
        let (navigation, (leaf_digests, entity_digests)) = {
            #[cfg(feature = "unit-ai-split")]
            let _tree = hash_profile::Guard::new(hash_profile::TREE);
            // After a terrain repair the graph alone can take as long
            // as all the actors. Both read the same frozen world.
            parallel::alongside(
                || {
                    digest(|h| {
                        if let Some(zones) = &self.map.zone_grid {
                            b"retained-navigation-history-v1".hash(h);
                            zones.fold_navigation_history(h);
                        }
                    })
                },
                || {
                    parallel::map_in_order_then_filter_map_indices(
                        &leaves,
                        run,
                        entities.slot_count(),
                        pick,
                    )
                },
            )
        };

        #[cfg(feature = "unit-ai-split")]
        let _compose = hash_profile::Guard::new(hash_profile::COMPOSE);
        let mut digests = [0; PART_COUNT];
        let mut house_digests = Vec::with_capacity(self.houses.len());
        let mut plane_digests = Vec::with_capacity(self.fog.by_owner().len());
        let (mut sight, mut memory) = (0, 0);
        for (leaf, digest) in leaves.iter().zip(leaf_digests) {
            match leaf {
                Leaf::Part(index, _) => digests[*index] = digest,
                Leaf::House(..) => house_digests.push(digest),
                Leaf::FogPlane(_) => plane_digests.push(digest),
                Leaf::FogSight => sight = digest,
                Leaf::FogMemory => memory = digest,
                Leaf::DummyAnchors(_) => {}
            }
        }
        let retained = retained.into_inner();
        for (index, (_, source)) in parts.iter().enumerate() {
            digests[index] = match source {
                Source::Job(_) => continue,
                Source::Navigation => navigation,
                Source::Houses => digest(|h| house_digests.hash(h)),
                Source::Entities => digest(|h| entity_digests.hash(h)),
                Source::Fog => digest(|h| {
                    self.fog.hash_planes(&plane_digests, h);
                    sight.hash(h);
                    memory.hash(h);
                    hash_alliances(&self.house_alliances, h);
                }),
                // The shared dummy cell may be detached into this thread's
                // own copy, so its digest is taken here.
                Source::SharedCellDummy => digest(|h| {
                    hash_shared_cell_dummy(
                        &self.projectiles,
                        &*self.team_script_vm,
                        terrain,
                        &self.map.shared_cell_dummy,
                        retained,
                        h,
                    )
                }),
            };
        }
        std::array::from_fn(|index| (parts[index].0, digests[index]))
    }
}

/// Where a part of the state hash takes its digest from.
enum Source<'a> {
    /// One job of the worker pool folds the part whole.
    Job(Box<dyn Fn() -> u64 + Sync + 'a>),
    /// Navigation can split its own map work while the other parts run.
    Navigation,
    /// Each House's digest, in House order.
    Houses,
    /// Each live entity's digest ([`entity_digest`]), in slot order.
    Entities,
    /// The map size, each viewer with its fog grids' digest, the fog's sight
    /// and memory digests, then the alliances.
    Fog,
    /// The shared dummy cell ([`hash_shared_cell_dummy`]).
    SharedCellDummy,
}

/// A part folded whole by one job of the worker pool.
fn job<'a>(fold: impl Fn(&mut FrameHasher) + Sync + 'a) -> Source<'a> {
    Source::Job(Box::new(move || digest(&fold)))
}

/// A leaf of the state hash's tree: one job of the worker pool.
enum Leaf<'a> {
    /// The part at this place in the state hash, folded whole.
    Part(usize, &'a (dyn Fn() -> u64 + Sync)),
    /// One House, after its owner id.
    House((&'a InternedId, &'a HouseState)),
    /// One viewer's fog grids.
    FogPlane(&'a OwnerVisibility),
    /// The fog's sight sources and admissions.
    FogSight,
    /// The fog's remembered objects and its counters.
    FogMemory,
    /// The real cells in the range, scanned for a bridge anchored on the
    /// shared dummy cell.
    DummyAnchors(Range<usize>),
}

/// The digest of what `fold` feeds a fresh hasher.
fn digest(fold: impl FnOnce(&mut FrameHasher)) -> u64 {
    let mut hasher = FrameHasher::new();
    fold(&mut hasher);
    hasher.finish()
}

/// The state hash: each part's digest, in fold order.
fn fold_parts(parts: &[(&'static str, u64); PART_COUNT]) -> u64 {
    digest(|h| {
        for &(_, part) in parts {
            h.write_u64(part);
        }
    })
}

/// Offline, ScenarioClass owns the sole synchronized RNG; Main and MapGen
/// are process globals. Network MapGen is agreed at fresh start
/// ([`Simulation::install_session_mode`]) because bridge repair consumes
/// it to select hashed overlay IDs. This reaches the state hash the start
/// agreement compares, not the per-frame sync checksum.
fn hash_network_mapgen(session: &ScenarioSession, mapgen_rng: &SimRng, hasher: &mut impl Hasher) {
    if session.execution_topology().is_lockstep() {
        b"network-mapgen-v1".hash(hasher);
        mapgen_rng.hash_state(hasher);
    }
}

/// Whether something retains the shared dummy cell, so that its live
/// coordinate is state ([`Self::hash_shared_cell_dummy`] folds it then).
/// Otherwise nothing reads the coordinate: the next lookup that hands
/// the dummy out stamps it first.
pub(super) fn shared_cell_dummy_retained(
    entity_store: &EntityStore,
    projectiles: &ProjectileStore,
    teams: &dyn TeamRoster,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &crate::map::resolved_terrain::SharedCellDummy,
) -> bool {
    cells_anchor_dummy(terrain)
        || entities_target_dummy(terrain, entity_store)
        || dummy_retained_beyond_cells_and_entities(
            projectiles,
            teams,
            terrain,
            &effective_shared_cell_dummy(terrain, shared_cell_dummy),
        )
}

/// Whether the dummy's own bridge anchor, a Team script or a projectile
/// retains it.
fn dummy_retained_beyond_cells_and_entities(
    projectiles: &ProjectileStore,
    teams: &dyn TeamRoster,
    resolved_terrain_grid: Option<&ResolvedTerrainGrid>,
    dummy: &crate::map::resolved_terrain::SharedCellDummy,
) -> bool {
    dummy.native_anchor() == Some(crate::map::cell_index::NativeCellIdentity::Dummy)
        || resolved_terrain_grid.is_some_and(|terrain| teams.retains_dummy_cell(terrain))
        || projectiles.iter().any(|(_, projectile)| {
            projectile.target() == crate::sim::projectile::ProjectileTarget::DummyCell
        })
}

/// The shared dummy cell's state, and its live coordinate while its own
/// bridge anchor, a real cell's bridge anchor or an entity's target
/// (`cells_or_entities_retain_dummy`), or a projectile retains it.
fn hash_shared_cell_dummy(
    projectiles: &ProjectileStore,
    teams: &dyn TeamRoster,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &crate::map::resolved_terrain::SharedCellDummy,
    cells_or_entities_retain_dummy: bool,
    hasher: &mut impl Hasher,
) {
    let shared_dummy_handle = effective_shared_cell_dummy(terrain, shared_cell_dummy);
    let shared_dummy = shared_dummy_handle.snapshot();
    let gap_flags = shared_dummy_handle.retained_bridge_flags() & 0xC00;
    {
        let extra_flags = shared_dummy_handle.raw_flags()
            & !crate::map::bridge_facts::RETAINED_CELLCLASS_BRIDGE_FLAG_MASK;
        let anchor = shared_dummy_handle.native_anchor();
        if extra_flags != 0 || anchor.is_some() {
            b"shared-cell-dummy-bridge-publication-v1".hash(hasher);
            extra_flags.hash(hasher);
            anchor.hash(hasher);
        }
    }
    if gap_flags != 0 {
        b"shared-cell-dummy-gap-v1".hash(hasher);
        gap_flags.hash(hasher);
    }
    let shared_dummy_overlay = shared_dummy_handle.overlay_identity_state();
    b"shared-cell-dummy-land-v1".hash(hasher);
    shared_dummy_handle.land_type().hash(hasher);
    if shared_dummy_handle.neighbor_count() != 0 {
        b"shared-cell-dummy-neighbor-count-v1".hash(hasher);
        shared_dummy_handle.neighbor_count().hash(hasher);
    }
    let shared_dummy_tube = shared_dummy_handle.raw_tube_index();
    if shared_dummy_tube != -1 {
        b"shared-cell-dummy-tube-v1".hash(hasher);
        shared_dummy_tube.hash(hasher);
    }
    // Unlike the requested coordinate, native `+0x140 & 0x1180`
    // survives ordinary lookups and changes later bridge/FNPC/target
    // behavior even when no Bullet currently retains the dummy.
    b"shared-cell-dummy-spark-v4".hash(hasher);
    shared_dummy.bridge_flags_0x1180.hash(hasher);
    shared_dummy.level.hash(hasher);
    shared_dummy.slope_type.hash(hasher);
    // CellClass+0x44/+0x11E can be mutated through true-dummy wall
    // cleanup and later changes lookup-dependent wall behavior. Native
    // Resize reconstructs the process object, so this is synchronized
    // live-state authority rather than Scenario payload authority.
    b"shared-cell-dummy-overlay-v1".hash(hasher);
    shared_dummy_overlay.hash(hasher);
    if cells_or_entities_retain_dummy
        || dummy_retained_beyond_cells_and_entities(
            projectiles,
            teams,
            terrain,
            &shared_dummy_handle,
        )
    {
        // Retained Cell pointers make the live coordinate affect future
        // range, Team orders, approach and projectile behavior.
        b"shared-cell-dummy-target-v3".hash(hasher);
        shared_dummy.coord.hash(hasher);
    }
}

/// Whether an allocated real cell's bridge anchor is the shared dummy
/// cell.
fn cells_anchor_dummy(resolved_terrain: Option<&ResolvedTerrainGrid>) -> bool {
    resolved_terrain.is_some_and(|terrain| {
        parallel::any_index(terrain.cells().len(), |index| anchors_dummy(terrain, index))
    })
}

/// Whether the real cell at `index` is allocated and anchors its bridge on
/// the shared dummy cell.
fn anchors_dummy(terrain: &ResolvedTerrainGrid, index: usize) -> bool {
    terrain.is_allocated(index)
        && terrain.cells()[index].bridge_facts.native_anchor
            == Some(crate::map::cell_index::NativeCellIdentity::Dummy)
}

/// Whether an entity's attack, suspended, archive or navigation target is
/// a cell the shared dummy stands for.
fn entities_target_dummy(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    entity_store: &EntityStore,
) -> bool {
    resolved_terrain.is_some_and(|terrain| {
        parallel::any_index(entity_store.slot_count(), |index| {
            let Some(slot) = entity_store.live_slot(index) else {
                return false;
            };
            slot.entity().is_some_and(|entity| {
                entity_targets_dummy(terrain, entity, slot.attack_target().target())
            })
        })
    })
}

fn entity_targets_dummy(
    terrain: &ResolvedTerrainGrid,
    entity: &GameEntity,
    attack: Option<crate::sim::combat::TargetKind>,
) -> bool {
    use crate::map::cell_index::NativeCellIdentity;
    use crate::sim::combat::TargetKind;
    use crate::sim::components::NavTargetRef;
    let keeps_dummy =
        |target: TargetKind| target.cell_identity(terrain) == Some(NativeCellIdentity::Dummy);
    if entity.seldom.patrol_post.cell() == Some(NativeCellIdentity::Dummy) {
        return true;
    }
    [
        attack,
        entity.seldom.suspended_attack_target.target(),
        entity.archive_target(),
    ]
    .into_iter()
    .flatten()
    .any(keeps_dummy)
        || [
            entity.navigation.nav_com(),
            entity.navigation.nav_com_aux(),
            entity.navigation.suspended_nav_com(),
        ]
        .into_iter()
        .flatten()
        .chain(entity.navigation.nav_queue().iter().copied())
        .chain(entity.navigation.nav_list().iter().copied())
        .any(|target| match target {
            NavTargetRef::Cell { rx, ry } | NavTargetRef::Deck { rx, ry, .. } => {
                keeps_dummy(TargetKind::Cell(rx, ry))
            }
            _ => false,
        })
}

/// Fold mutable MapClass LocalSize authority and its immutable Size-height
/// normalization input. Trigger action 0x28 changes these bounds inside the
/// synchronized master frame (`TriggerAction__Execute @ 0x006DD8B0`), so a
/// lockstep hash that omitted them could accept divergent later placement,
/// path-zone, and trigger behavior.
fn hash_playfield_authority(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    playfield_revision: u64,
    hasher: &mut impl Hasher,
) {
    if playfield_bounds.is_none() && playfield_size_height.is_none() && playfield_revision == 0 {
        // Preserve the historical headless-fixture stream while still
        // distinguishing every configured authority from absence.
        return;
    }
    b"playfield-authority-v2".hash(hasher);
    match playfield_bounds {
        None => 0u8.hash(hasher),
        Some(bounds) => {
            1u8.hash(hasher);
            bounds.base.hash(hasher);
            bounds.off_fc.hash(hasher);
            bounds.off_100.hash(hasher);
            bounds.off_104.hash(hasher);
            bounds.off_108.hash(hasher);
        }
    }
    playfield_size_height.hash(hasher);
    playfield_revision.hash(hasher);
}

fn hash_terminal_score_snapshot(terminal_score_snapshot: &TerminalScore, hasher: &mut impl Hasher) {
    let Some(snapshot) = terminal_score_snapshot.snapshot() else {
        return;
    };
    b"terminal-score-v1".hash(hasher);
    snapshot.rows.len().hash(hasher);
    for row in &snapshot.rows {
        row.owner.hash(hasher);
        row.country.hash(hasher);
        row.survived.hash(hasher);
        row.kills.hash(hasher);
        row.losses.hash(hasher);
        row.built.hash(hasher);
        row.raw_score.hash(hasher);
        row.score.hash(hasher);
    }
}

fn hash_projectiles(
    interner: &StringInterner,
    projectiles: &ProjectileStore,
    hasher: &mut impl Hasher,
) {
    projectiles.hash_scalable_runtime(hasher);
    projectiles.len().hash(hasher);
    for (&id, projectile) in projectiles.iter() {
        id.hash(hasher);
        projectile.id().hash(hasher);
        projectile.native_unique_id().hash(hasher);
        projectile.source_id().hash(hasher);
        projectile.position().x.hash(hasher);
        projectile.position().y.hash(hasher);
        projectile.position().z.hash(hasher);
        projectile.launch_origin().hash(hasher);
        projectile.launch_target().hash(hasher);
        projectile.previous_cell().hash(hasher);
        hash_projectile_target(projectile.target(), hasher);
        projectile.last_target_position().x.hash(hasher);
        projectile.last_target_position().y.hash(hasher);
        projectile.last_target_position().z.hash(hasher);
        projectile.payload().base_damage.hash(hasher);
        projectile.payload().warhead.index().hash(hasher);
        projectile
            .payload()
            .projectile_type()
            .map(|id| id.index())
            .hash(hasher);
        projectile.payload().bright().hash(hasher);
        if let Some(cell) = projectile.payload().ice_charge_cell() {
            b"ice-charge-target-v1".hash(hasher);
            cell.hash(hasher);
        }
        projectile
            .payload()
            .installed_weapon()
            .map(|id| id.index())
            .hash(hasher);
        if projectile.payload().damage_multiplier()
            != crate::sim::projectile::ProjectilePayload::UNSCALED
        {
            b"prism-damage-multiplier-v1".hash(hasher);
            projectile.payload().damage_multiplier().hash(hasher);
        }

        projectile.speed_leptons_per_frame().hash(hasher);
        projectile.velocity().hash(hasher);
        projectile.trajectory().hash(hasher);
        projectile.guidance().hash(hasher);
        projectile.visual().hash(hasher);
        projectile.arm_timer().hash(hasher);
        projectile.fuse_frames_remaining().hash(hasher);
        projectile.ranged_fuse().hash(hasher);
        projectile.proximity_reference().hash(hasher);
        projectile.last_distance_half().hash(hasher);
        projectile.tracks_target().hash(hasher);
        projectile.target_expiry().hash(hasher);
        projectile.collision().level.hash(hasher);
        projectile.collision().subject_to_walls.hash(hasher);
        projectile.collision().native_cell_collision.hash(hasher);
        projectile.collision().dropping.hash(hasher);
        projectile.collision().subject_to_cliffs.hash(hasher);
        projectile.collision().flak_scatter.hash(hasher);
        projectile.collision().anti_air.hash(hasher);
        projectile.collision().airburst.hash(hasher);
        // Phobos `Splits=` can arm the airburst tail without `Airburst=`;
        // stock bullets never differ, so their hash is unchanged.
        if projectile.collision().explodes_airburst() != projectile.collision().airburst {
            b"bullet-explodes-airburst-v1".hash(hasher);
        }
        projectile.collision().inaccurate.hash(hasher);
        projectile.collision().floater.hash(hasher);
        projectile.collision().elasticity_bits.hash(hasher);
        projectile.on_bridge().hash(hasher);
        projectile.collision().arcing.hash(hasher);
        if projectile.collision().subject_to_solid {
            b"ares-bullet-subject-to-solid-v1".hash(hasher);
        }
        if let Some(house) = projectile.firer_house() {
            b"bullet-firer-scheme-v1".hash(hasher);
            house.index().hash(hasher);
        }
        if let Some(house) = projectile.phobos_firer_house() {
            b"phobos-bullet-firer-house-v1".hash(hasher);
            house.index().hash(hasher);
        }
        // A simulated detonation's retained source house still decides a
        // radiation site's `RadHasOwner` attribution after the source entity
        // is gone, so it is future-relevant state even when no live projectile
        // carries it.
        if let Some(house) = projectile.payload().source_house() {
            b"phobos-bullet-source-house-v1".hash(hasher);
            house.index().hash(hasher);
        }
        if let Some(sw_type) = projectile.ares_nuke_sw() {
            b"ares-bullet-nuke-sw-v1".hash(hasher);
            interner.resolve(sw_type).hash(hasher);
        }
        if projectile.payload().firepower_multiplier()
            != crate::util::native_x87::NativeF64Bits::ONE
        {
            b"phobos-bullet-firepower-mult-v1".hash(hasher);
            projectile
                .payload()
                .firepower_multiplier()
                .bits()
                .hash(hasher);
        }
        if projectile.awaiting_anim() {
            b"bullet-awaited-anim-v1".hash(hasher);
            projectile.awaited_anim().hash(hasher);
        }
    }
}

fn hash_waves(waves: &WaveStore, active_wave_links: &ActiveWaveLinks, hasher: &mut impl Hasher) {
    active_wave_links.len().hash(hasher);
    for (owner_id, wave_id) in active_wave_links.iter() {
        owner_id.hash(hasher);
        wave_id.hash(hasher);
    }
    waves.len().hash(hasher);
    for (&id, wave) in waves.iter() {
        id.hash(hasher);
        wave.hash(hasher);
    }
}

/// Hash all particle systems in stable-id order (BTreeMap iteration).
/// Each system contributes its type, position, lifetime, and ordered particle list.
fn hash_particle_systems(particle_systems: &ParticleSystemStore, hasher: &mut impl Hasher) {
    particle_systems.len().hash(hasher);
    if let Some(id) = particle_systems.gas_cloud_system() {
        b"global-gas-cloud-system-v405".hash(hasher);
        id.hash(hasher);
    }
    for (id, sys) in particle_systems.iter() {
        id.hash(hasher);
        sys.native_unique_id().hash(hasher);
        sys.type_id().0.hash(hasher);
        sys.coords().x.hash(hasher);
        sys.coords().y.hash(hasher);
        sys.coords().z.hash(hasher);
        sys.lifetime().hash(hasher);
        sys.facing().hash(hasher);
        sys.done_spawning().hash(hasher);
        if sys.owner_fire_link() {
            0x304_u16.hash(hasher);
        }
        sys.alive().hash(hasher);
        sys.in_limbo().hash(hasher);
        // The rest of the saved system state. `in_logic_vector` is not
        // saved (load rebuilds it from the logic vector), so it stays out.
        sys.offset().to_array().hash(hasher);
        sys.spawn_timer().bits().hash(hasher);
        sys.spark_spawn_frames().hash(hasher);
        sys.target_ref().hash(hasher);
        sys.owner_entity().hash(hasher);
        sys.target_coords().to_array().hash(hasher);
        sys.owner_house().hash(hasher);
        sys.particles().len().hash(hasher);
        for particle in sys.particles() {
            hash_particle(particle, hasher);
        }
        if let Some(ext) = sys.ares() {
            ext.hash_state(hasher);
        }
    }
    let retiring = particle_systems.detached_particles();
    if retiring.len() != 0 {
        b"detached-particles-v397".hash(hasher);
        retiring.len().hash(hasher);
        for (id, particle, alive, in_limbo) in retiring {
            id.hash(hasher);
            alive.hash(hasher);
            in_limbo.hash(hasher);
            hash_particle(particle, hasher);
        }
    }
}

/// The owner's stored buildings and other objects whose destruction is
/// not yet recorded (test observation of the retired per-house counts).
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn owned_object_counts(
    entities: &EntityStore,
    owner: crate::sim::intern::InternedId,
) -> (u32, u32) {
    entities
        .values()
        .filter(|entity| entity.owner() == owner && !entity.seldom.kill_record.is_recorded())
        .fold((0, 0), |(buildings, others), entity| {
            if entity.category().is_structure() {
                (buildings + 1, others)
            } else {
                (buildings, others + 1)
            }
        })
}

/// Hash per-player House state, each House after its owner id, in the order
/// given. The state hash gives each House a digest of its own.
fn hash_houses<'a>(
    session: &ScenarioSession,
    houses: impl IntoIterator<Item = (&'a InternedId, &'a HouseState)>,
    computers: bool,
    hasher: &mut impl Hasher,
) {
    for (owner, house) in houses {
        owner.hash(hasher);
        if !house.permanent_factory_plans().is_empty() {
            b"ares-permanent-factory-plans-v1".hash(hasher);
            house.permanent_factory_plans().hash(hasher);
        }
        //House50D610/50D320 history survives object death and affects
        //future restoration. The House owns its ordered private records.
        house.hash_initial_records(hasher);
        // Retained509400/481870 values affect future path/AI decisions.
        // The all-zero constructor state preserves historical hashes.
        let threat = house.spatial_threat_values();
        if threat.iter().any(|&value| value != 0) {
            b"house-spatial-threat-v1".hash(hasher);
            threat.hash(hasher);
        }
        house.economy().credits().hash(hasher);
        // The sole cash balance retains its original position in the hash stream.
        house.economy().spent_credits().hash(hasher);
        // The score feeds the terminal Scenario draw.
        house.economy().score().hash(hasher);
        // Ares' tiberium stores, once any holds tiberium.
        house.economy().ares_storage().hash_retained(hasher);
        // House504080/503040 preserves the kill, loss and built totals
        // through native load. The retained-ship chain needs both its
        // initial and terminal loss. Preserve zero streams.
        if *house.stats() != crate::sim::house_state::MatchStatistics::default() {
            b"house-match-statistics-v1".hash(hasher);
            house.stats().hash(hasher);
        }
        house.side_index().hash(hasher);
        house.is_human().hash(hasher);
        if session.execution_topology().is_lockstep() {
            // Lifecycle discovery projects every represented human before
            // shared Event5 reads this notification; it is no longer a
            // process-local cache in a network world.
            house.discovered_by_current_house().hash(hasher);
        }
        // CreateHouses688109..68810F sets PlayerControl(+1ED) only on
        // this process's source. LAN/WOL peers intentionally differ in
        // that local input/EVA selector; IsHuman remains shared authority.
        // Campaign admission/initial credits still read PlayerControl.
        // Source: original gamemd.exe instructions.
        if !session.execution_topology().is_lockstep() {
            house.player_control().hash(hasher);
        }
        (house.difficulty() as i32).hash(hasher);
        // VERA's stand-in for a player, folded only while there is one.
        if let Some(stand_in) = house.stand_in() {
            b"house-stand-in-v1".hash(hasher);
            (stand_in.difficulty() as i32).hash(hasher);
            stand_in.player_left().hash(hasher);
        }
        // VERA AI (docs/en/vera-ai.md): tagged only off Original AI, so a world
        // without it hashes as before.
        match house.ai_profile() {
            crate::rules::vera_ai::AiProfile::Original => {}
            crate::rules::vera_ai::AiProfile::Vera => b"house-vera-ai-v1".hash(hasher),
            crate::rules::vera_ai::AiProfile::Adaptive => b"house-vera-adaptive-v1".hash(hasher),
        }
        // Distinguish harvest rules before the first deposit. Older
        // recordings keep their original startup hash.
        let policy = session.rule_policy();
        if house.commander_uses_player_rules(policy) && policy.vera_player_harvest() {
            b"vera-player-harvest-v1".hash(hasher);
        }
        if computers && house.plays_commander() {
            b"house-recorded-commander-v1".hash(hasher);
            house
                .commander_uses_player_rules(session.rule_policy())
                .hash(hasher);
            house.commander_last_stand().hash(hasher);
            // Match a replay's public holds without hashing private tasks.
            let mut held = house.vera_commander().into_iter()
                .flat_map(|brain| brain.held_vehicles())
                .chain(house.recorded_holds().iter().copied())
                .peekable();
            if held.peek().is_some() {
                b"vehicle-holds-v1".hash(hasher);
                for id in held {
                    id.hash(hasher);
                }
            }
        } else if let Some(commander) = house.vera_commander() {
            b"house-vera-commander-v1".hash(hasher);
            if house.commander_uses_player_rules(session.rule_policy()) {
                b"vera-commander-player-rules-v2".hash(hasher);
            }
            commander.hash(hasher);
        }
        // A bot seat on the player's economy (RFC 0001 6j): a launch from a
        // build without it differs at the start check.
        if house.bot_uses_player_economy(session.rule_policy()) {
            b"house-bot-player-economy-v1".hash(hasher);
        }
        // A sim-bench handicap (docs/en/vera-ai.md): no game a player starts
        // sets one.
        if house.bench_handicap() != crate::sim::house_state::BenchHandicap::default() {
            b"house-bench-handicap-v1".hash(hasher);
            house.bench_handicap().hash(hasher);
        }
        house.rof_bias().bits().hash(hasher);
        house.is_defeated().hash(hasher);
        if house.is_to_die() {
            b"house-flag-to-die-v1".hash(hasher);
        }
        if house.civilians_evacuated() {
            b"house-civilians-evacuated-v1".hash(hasher);
        }
        house.has_won().hash(hasher);
        house.has_lost().hash(hasher);
        // Compatibility fold of the pending view derived from these
        // flags; no separate result authority or session exit latch.
        house.outcome().hash(hasher);
        house.map_is_clear().hash(hasher);
        house.spy_sat_active().hash(hasher);
        // The initial sight latch drives future per-House fog callbacks.
        // Network sight updates every represented human viewpoint, so this
        // retained invalidation state is shared and must remain checked.
        if house.initial_sight_refresh_pending() {
            b"house-initial-sight-refresh-v1".hash(hasher);
        }
        house.tracking().hash_defeat_counters(hasher);
        if house.tech_recheck_pending() {
            b"house-tech-recheck-v1".hash(hasher);
        }
        // House+0x164/+0x168 (Tech Hospital / Machine Shop). Tagged so a
        // house that never owned one keeps the historical stream, as the
        // spatial-threat and match-statistics folds above do.
        if house.self_heal_infantry() != 0 || house.self_heal_units() != 0 {
            b"house-self-heal-v1".hash(hasher);
            house.self_heal_infantry().hash(hasher);
            house.self_heal_units().hash(hasher);
        }
        house.tech_level().hash(hasher);
        hash_house_ai_activation_fields(house, hasher);
        house.strategy_emergency().hash(hasher);
        house.grudge_scores().len().hash(hasher);
        for (other, score) in house.grudge_scores() {
            other.hash(hasher);
            score.hash(hasher);
        }
        house.enemy_house().hash(hasher);
        if let Some(mode) = house.force_only_target_house_enemy_mode() {
            b"house-phobos-force-only-target-enemy-v1".hash(hasher);
            mode.hash(hasher);
            house.force_only_target_house_enemy().hash(hasher);
        }
        house.hash_scouted_houses(hasher);

        if let Some((rx, ry)) = house.base_center() {
            1u8.hash(hasher);
            rx.hash(hasher);
            ry.hash(hasher);
        } else {
            0u8.hash(hasher);
        }
        if house.base_radius() != 0 {
            b"house-base-radius-v1".hash(hasher);
            house.base_radius().hash(hasher);
        }
        house.alternate_base_center().hash(hasher);
        if !house.build_const_order().is_empty() {
            b"naval-build-const-house-v1".hash(hasher);
            house.build_const_order().len().hash(hasher);
            for stable_id in house.build_const_order() {
                stable_id.hash(hasher);
            }
        }
        if !house.base_projection().buildings().is_empty() {
            b"house-buildings-v1".hash(hasher);
            house.base_projection().buildings().hash(hasher);
        }
        if !house.base_projection().factory_plants().is_empty() {
            b"house-factory-plants-v1".hash(hasher);
            house.base_projection().factory_plants().hash(hasher);
        }
        house.base_plan().percent_built().hash(hasher);
        house.base_plan().nodes().len().hash(hasher);
        for node in house.base_plan().nodes() {
            node.type_or_control.hash(hasher);
            node.packed_cell.hash(hasher);
            node.filled.hash(hasher);
            node.retry_count.hash(hasher);
        }
        house.base_plan_center().hash(hasher);
        house.base_reservation().hash(hasher);
        house.waypoint_edge().hash(hasher);
        // `HouseClass+0x242`, the sticky harvester no-ore latch — a
        // raw House byte in the native save block and lockstep CRC.
        house.harvester_no_ore().hash(hasher);
        // `HouseClass+0x57D4` funds-nag TimerStruct and the
        // `[0xA8F040]` low-power guard (`HouseClass::Update
        // 0x004F8B3C..0x004F8DAB`): both live in the native save.
        // Folded with a 64-bit start, as before the timer was a
        // `CdTimer`.
        i64::from(house.eva_funds_timer().start_frame()).hash(hasher);
        house.eva_funds_timer().duration().hash(hasher);
        house.eva_low_power_guard().hash(hasher);
        house.hash_event_notifications(hasher);
        house.hash_production_history(hasher);
        house.hash_lost_building(hasher);
        house.hash_spy_gains(hasher);
        house.hash_powered_unit_centers(hasher);
        house.hash_ares_last_super(hasher);
        house.hash_native_construction(hasher);
        house.hash_difficulty_biases(hasher);
        house.hash_scenario_parameters(hasher);
        house.hash_allow_win_tags(hasher);
        house.hash_super_weapon_targets(hasher);
        house.repair_delay().to_bits().hash(hasher);
        house.repair_start_latch().hash(hasher);
        i64::from(house.repair_latch_timer().start_frame()).hash(hasher);
        house.repair_latch_timer().duration().hash(hasher);
        // Tagged and folded only off their constructor values, so a house
        // without computer production hashes as earlier schemas did.
        let gatherers = house.tracking().resource_gatherers();
        if *house.ai_production() != Default::default() || gatherers != 0 {
            b"ai-base-building-v1".hash(hasher);
            house.ai_production().hash(hasher);
            gatherers.hash(hasher);
        }
        let forces = house.tracking().force_values();
        if forces != Default::default() {
            b"house-force-values-v1".hash(hasher);
            forces.hash(hasher);
        }
        let docks = house.tracking().airport_docks();
        if docks != 0 {
            b"house-airport-docks-v1".hash(hasher);
            docks.hash(hasher);
        }
        let factories = house.tracking().factories();
        if factories != [0; 5] {
            b"house-factory-counters-v1".hash(hasher);
            factories.hash(hasher);
        }
        let war_factories = house.tracking().war_factories();
        if war_factories != 0 {
            b"house-war-factories-v1".hash(hasher);
            war_factories.hash(hasher);
        }
        if *house.strategy_timer() != crate::sim::house_state::strategy_timer_at_construction() {
            b"house-strategy-timer-v1".hash(hasher);
            house.strategy_timer().hash(hasher);
        }
        if *house.phobos_ai_super_weapon_timer()
            != crate::sim::house_state::strategy_timer_at_construction()
        {
            b"house-phobos-ai-super-weapon-timer-v1".hash(hasher);
            house.phobos_ai_super_weapon_timer().hash(hasher);
        }
        if !house.phobos_limbo_buildings().is_empty() {
            b"house-phobos-limbo-buildings-v1".hash(hasher);
            house.phobos_limbo_buildings().hash(hasher);
        }
        if !house.phobos_shot_count_entries().is_empty() {
            b"house-phobos-sw-shot-counts-v1".hash(hasher);
            house.phobos_shot_count_entries().hash(hasher);
        }
        if !house.phobos_suspended_empulse_entries().is_empty() {
            b"house-phobos-suspended-empulse-v1".hash(hasher);
            house.phobos_suspended_empulse_entries().hash(hasher);
        }
        if *house.enemy_search_timer()
            != crate::sim::house_state::enemy_search_timer_at_construction()
        {
            b"house-enemy-search-timer-v1".hash(hasher);
            house.enemy_search_timer().hash(hasher);
        }
        house.team_creation().hash_state(hasher);
        if *house.ai_unit_choices() != Default::default() {
            b"house-ai-unit-choices-v1".hash(hasher);
            house.ai_unit_choices().hash(hasher);
        }
        house.tracking().hash_ai_team_counters(hasher);
    }
}

/// Hash production (primary flags, the enqueue stamp, the factory
/// registry), then ore growth and the terrain objects; the fold order is
/// part of the hash contract.
fn hash_production(
    production: &ProductionState,
    terrain_objects: &TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &OreGrowthState,
    hasher: &mut impl Hasher,
) {
    let retired_tiberium_fold = false;
    // The queue-of-record lives in the factory registry (active build = `Factory`
    // head fields; tail = `Factory.queue` of `QueueEntry`), and so does a completed
    // building waiting for placement; both fold in `hash_factory_registry`.
    // `remaining_base_frames` no longer exists (it was a `BuildQueueItem` field);
    // the sidebar ETA derives it from `progress` at view time and it is
    // intentionally NOT hashed (the 18->19 shape change).
    // Authoritative production state: primary flags, enqueue stamp, factories
    // in construction order, live production rules, and per-factory demands.
    production.hash_state(hasher);

    // Live ore/gem identity and quantity are folded by `hash_overlay_grid`.
    ore_growth_config.hash_enabled(hasher);
    ore_growth_state.hash_state(hasher, retired_tiberium_fold);
    // Retained terrain animations (TIBTRE ore generators among them),
    // the objects and their cell and spawner indexes.
    terrain_objects.hash_state(hasher);
    if retired_tiberium_fold {
        // The fallback ore overlay id: `None` unless terrain spawners were
        // seeded from a registry, which the pinned fixtures never did.
        None::<u8>.hash(hasher);
    }
}

/// Hash per-player power states for deterministic replay.
fn hash_power_states(power_states: &PowerStates, hasher: &mut impl Hasher) {
    // BTreeMap<InternedId, _> iterates in deterministic sorted order.
    for (owner_id, state) in power_states.iter() {
        owner_id.hash(hasher);
        state.total_output().hash(hasher);
        state.total_drain().hash(hasher);
        state.hash_assessment_state(hasher);
        if state.has_drained_power_source() {
            b"House.DrainedPowerSource".hash(hasher);
        }
    }
}

/// Hash the alliances: each House's id, then its allies'.
fn hash_alliances(alliances: &HouseAlliances, hasher: &mut impl Hasher) {
    for (owner, allies) in alliances.as_map() {
        owner.hash(hasher);
        for ally in allies {
            ally.hash(hasher);
        }
    }
}

fn hash_bridge_state(bridge_state_slot: &Option<BridgeRuntimeState>, hasher: &mut impl Hasher) {
    let Some(bridge_state) = bridge_state_slot else {
        0u8.hash(hasher);
        return;
    };
    1u8.hash(hasher);
    bridge_state.endpoint_records().len().hash(hasher);
    if let Some(size) = bridge_state.native_zone_source_size() {
        // Geometry affects signed/clamped bridge endpoint projection.
        // The absent synthetic/legacy receipt retains its previous hash.
        0x56c510u32.hash(hasher);
        size.hash(hasher);
    }
    for record in bridge_state.endpoint_records() {
        record.endpoint_a.hash(hasher);
        record.endpoint_b.hash(hasher);
        record.active.hash(hasher);
        record.bridge_kind.hash(hasher);
    }
}

fn hash_overlay_grid(overlay_grid_owner: &Option<OverlayGrid>, hasher: &mut impl Hasher) {
    let Some(overlay_grid) = overlay_grid_owner else {
        0u8.hash(hasher);
        return;
    };
    1u8.hash(hasher);
    overlay_grid.width().hash(hasher);
    overlay_grid.height().hash(hasher);
    // Row-major order carries the coordinates.
    state_hasher::hash_record_iter(
        overlay_grid.cells().len(),
        overlay_grid.cells().iter(),
        hasher,
        OverlayCell::hash_record,
    );
    b"retained-wall-neighbor-counts-v1".hash(hasher);
    // The presence tag the retired plane-less fixture mode folded as 0
    // keeps its place.
    1u8.hash(hasher);
    overlay_grid.retained_neighbor_counts().hash(hasher);
}

/// Fold every raw MapClass crate-slot word in fixed ascending order.
/// Visible overlays are deliberately not the authority: accepted ghosts
/// retain future timer behavior without mutating `OverlayGrid`.
fn hash_crate_authority(crate_authority: &CrateAuthority, hasher: &mut impl Hasher) {
    b"crate-authority-v1".hash(hasher);
    for slot in crate_authority.slots() {
        slot.start_frame.hash(hasher);
        slot.aux.hash(hasher);
        slot.duration.hash(hasher);
        slot.cell_x.hash(hasher);
        slot.cell_y.hash(hasher);
    }
}

/// Hash persistent cell marks and transient Smudge identities. Constructor
/// IDs and pending order affect later object identity and expiry consumers.
fn hash_smudge_grid(smudge_grid_slot: &Option<SmudgeGrid>, hasher: &mut impl Hasher) {
    let Some(grid) = smudge_grid_slot else {
        0u8.hash(hasher);
        return;
    };
    1u8.hash(hasher);
    let mut entries: Vec<_> = grid
        .iter_occupied()
        .map(|(rx, ry, c)| (rx, ry, c.type_id, c.frame_offset))
        .collect();
    entries.sort();
    entries.len().hash(hasher);
    for e in &entries {
        e.hash(hasher);
    }
    grid.fold_objects(hasher);
}

/// Hash the radiation field (cell levels as raw f64 bits — the levels are
/// products of deterministic numeric operations) and the site registry.
/// Site order controls future rounded subtractions and belongs in the hash.
fn hash_radiation(radiation: &RadiationState, hasher: &mut impl Hasher) {
    for ((rx, ry), level) in radiation.iter_cells() {
        rx.hash(hasher);
        ry.hash(hasher);
        level.to_bits().hash(hasher);
    }
    // `iter_cells` is the rendered/damage total; the site attribution and the
    // allocator's retired-ID position are separate future state.
    radiation.hash_site_cells(hasher);
    radiation.next_site_id().hash(hasher);
    for site in radiation.sites_in_update_order() {
        site.hash_into(hasher);
    }
}

/// Hash per-house superweapon state and active lightning storm.
fn hash_super_weapons(
    super_weapons: &SuperWeapons,
    lightning_storm: &LightningStorm,
    psychic_dominator: &PsychicDominatorState,
    unit_deliveries: &UnitDeliveryState,
    ares_chrono_warps: &AresChronoWarps,
    ares_firestorm: &FirestormHouses,
    ares_tunnels: &AresTunnels,
    hasher: &mut impl Hasher,
) {
    unit_deliveries.hash_state(hasher);
    ares_chrono_warps.hash_state(hasher);
    ares_firestorm.hash_state(hasher);
    ares_tunnels.hash_state(hasher);
    for (owner, weapons) in super_weapons.iter() {
        owner.hash(hasher);
        for (type_id, inst) in weapons {
            type_id.hash(hasher);
            inst.is_active().hash(hasher);
            inst.is_ready().hash(hasher);
            inst.is_suspended().hash(hasher);
            inst.charge_start_tick().hash(hasher);
            inst.charge_duration().hash(hasher);
            inst.charge_drain_state().hash(hasher);
            inst.ready_tick().hash(hasher);
            inst.hash_recharge_time(hasher);
            inst.hash_grant_flags(hasher);
            inst.hash_building_charges(hasher);
            inst.hash_paid_selection(hasher);
            inst.hash_ares_launch_history(hasher);
            if let Some(id) = inst.native_unique_id() {
                b"super-native-identity-v1".hash(hasher);
                id.hash(hasher);
            }
            // The Chronosphere's source cell and held anim (`+0x62`,
            // `+0x68`); the tag keeps every Super that never took a
            // Chronosphere click on its established stream.
            if inst.chrono_cell() != (0, 0) || inst.placement_anim().is_some() {
                b"chrono-super-v1".hash(hasher);
                inst.chrono_cell().hash(hasher);
                inst.placement_anim().hash(hasher);
            }
            // The Force Shield's countdown and where its sound plays
            // (`+0x50`, `+0x54`); the tag keeps every Super never armed on
            // its established stream.
            let (countdown, coords) = inst.fade();
            if countdown != -1 || coords != [0; 3] {
                b"force-shield-fade-v1".hash(hasher);
                countdown.hash(hasher);
                coords.hash(hasher);
            }
        }
    }
    // The Lightning Storm's globals; a match that never launched one hashes
    // the established `false`.
    let storm_touched = *lightning_storm != Default::default();
    storm_touched.hash(hasher);
    if storm_touched {
        lightning_storm.hash(hasher);
    }
    // The Psychic Dominator's globals; the tag keeps a match that never
    // launched one on its established stream.
    if *psychic_dominator != Default::default() {
        b"psychic-dominator-v1".hash(hasher);
        psychic_dominator.hash(hasher);
    }
}

/// One live entity's digest: its row read in place, then, in network play,
/// what its discovery tells the other players. The entities part folds
/// these in stable ID order; a hole in the store contributes none.
fn entity_digest(
    entity: &GameEntity,
    cloak: Option<&crate::sim::cloak_disguise::CloakRuntime>,
    slot: LiveSlot<'_>,
    damage_fires: &vera20k_sim_world::sim::anim_class::damage_fire_state::DamageFires,
    rocking: Option<&crate::sim::rocking::RockingState>,
    berserk: vera20k_sim_world::sim::combat::BerserkState,
    low_bridge_tube_state: Option<vera20k_sim_world::sim::movement::state::LowBridgeTubeMovementState>,
    gattling: &vera20k_sim_world::sim::combat::gattling_state::GattlingState,
    kratos_aircraft_attitude: Option<
        vera20k_sim_world::sim::aircraft::kratos_attitude_state::KratosAircraftAttitude
    >,
    rare_links: &vera20k_sim_world::sim::game_entity_state::RareEntityLinks,
    invulnerability: Option<vera20k_sim_world::sim::superweapon::invulnerability_state::InvulnerabilityState>,
    foot_air: vera20k_sim_world::sim::game_entity::foot_air_state::FootAirState,
    parasite: &vera20k_sim_world::sim::combat::parasite_state::FootParasite,
    production_start_price: i32,
    nominal_survivor: bool,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    miners: &crate::sim::miner::MinerStore,
    bombs: &crate::sim::bomb::BombList,
    frame: u32,
    network: bool,
) -> u64 {
    let mut hasher = FrameHasher::new();
    hash_entity(
        entity,
        slot.hot(),
        cloak,
        damage_fires,
        rocking,
        berserk,
        low_bridge_tube_state,
        gattling,
        kratos_aircraft_attitude,
        rare_links,
        invulnerability,
        &foot_air,
        parasite,
        production_start_price,
        nominal_survivor,
        slave_managers,
        spawn_managers,
        miners,
        bombs,
        frame,
        &mut hasher,
    );
    if network {
        entity.seldom.discovery.hash_network(&mut hasher);
    }
    hasher.finish()
}

/// Scheduler-owned ordinary animations in stable-ID order. Render caches and
/// transient sound events are deliberately excluded.
fn hash_anims(anims: &AnimStore, logic: &super::LogicVector, hasher: &mut impl Hasher) {
    anims.len().hash(hasher);
    for (id, anim) in anims.iter() {
        id.hash(hasher);

        anim.hash_state(logic.contains(*id), hasher);
        anim.bounce().is_some().hash(hasher);
        if let Some(body) = &anim.bounce() {
            body.hash_bits(hasher);
        }
    }
}

/// `VoxelAnimClass` debris in stable-ID order.
///
/// The physics body is authoritative simulation state, not a render cache:
/// `VoxelAnimClass::AI @ 0x00749F30` refreshes the object coordinate from it
/// every tick and reads its `Bounced`/`Stopped` verdict to decide when the
/// piece dies. The spin axis and angle fold too — they are drawn from the
/// shared stream by `BounceClass::Init`, so a divergence there is a
/// divergence in the stream itself, even though nothing in the physics
/// reads them back.
fn hash_voxel_anims(voxel_anims: &VoxelAnimStore, hasher: &mut impl Hasher) {
    // Keep the established sparse-store domain: no live debris contributes
    // no bytes. A live piece includes both independent Rust and native
    // identities; the latter also advances the shared Scenario cursor.
    if voxel_anims.is_empty() {
        return;
    }
    b"voxel-anim-debris-v1".hash(hasher);
    voxel_anims.len().hash(hasher);
    for (id, debris) in voxel_anims.iter() {
        id.hash(hasher);
        debris.native_unique_id().hash(hasher);
        debris.type_id().0.hash(hasher);
        debris.world_coord().to_array().hash(hasher);
        debris.lifecycle().object_alive().hash(hasher);
        debris.lifecycle().in_limbo().hash(hasher);
        debris.lifecycle().cell_marked().hash(hasher);
        debris.duration().hash(hasher);
        debris.marked_for_deletion().hash(hasher);
        debris.owner_house().hash(hasher);
        debris.bounce().hash_bits(hasher);
        // CRC74AA63 folds +0x108 only when set; no retail type sets it.
        if let Some(system) = debris.attached_system() {
            system.hash(hasher);
        }
    }
}

/// The same authoritative Particle body survives System removal until725C70.
/// Keep one hash fold for both live children and retiring bodies.
fn hash_particle(p: &crate::sim::particles::Particle, hasher: &mut impl Hasher) {
    p.stable_id().hash(hasher);
    p.native_unique_id().hash(hasher);
    p.type_id().0.hash(hasher);
    p.coords().x.hash(hasher);
    p.coords().y.hash(hasher);
    p.coords().z.hash(hasher);
    p.lifetime_remaining().hash(hasher);
    p.animation_state().hash(hasher);
    p.translucency().hash(hasher);
    p.marked_for_deletion().hash(hasher);
    p.origin().to_array().hash(hasher);
    p.direction().map(|v| v.bits()).hash(hasher);
    p.motion().map(|v| v.bits()).hash(hasher);
    p.velocity().bits().hash(hasher);
    p.damage_counter().hash(hasher);
    p.state_ai_advance().hash(hasher);
    (p.drift_x(), p.drift_y(), p.drift_z()).hash(hasher);
    p.prev_delta().hash(hasher);
    p.target().to_array().hash(hasher);
    p.float_position().map(|value| value.bits()).hash(hasher);
    p.start_rgb().hash(hasher);
    p.color_index().hash(hasher);
    p.color_accumulator().bits().hash(hasher);
}

#[cfg(all(test, tests_sim_world_t_z))]
mod tests;

#[cfg(all(test, tests_sim_world_t_z))]
#[path = "navigation_history_hash_tests.rs"]
mod navigation_history_hash_tests;
