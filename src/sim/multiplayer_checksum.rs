//! Multiplayer checksum in class, house, display and turn order. Only
//! network frames consume the two scenario draws. A state hash never does.

use crate::sim::world::object_lookup::{ObjectStores, StoredObject};
use crate::util::lookup_hash::LookupMap;

use crate::map::entities::EntityCategory;
use crate::sim::game_entity::GameEntity;
use crate::sim::houses::Houses;
use crate::sim::world::OriginalOrder;
// The retail fold and the object record it folds, kept in
// `vera20k-sim-command` so the network transport folds its packets without
// depending on this crate.
use vera20k_sim_command::sim::multiplayer_checksum::RTTI_ANIM;
pub(crate) use vera20k_sim_command::sim::multiplayer_checksum::SYNC_EXEMPT_ANIM_ID;
pub use vera20k_sim_command::sim::multiplayer_checksum::{
    ChecksumObject, RetailChecksumAccumulator,
};

const RTTI_UNIT: i32 = 1;
const RTTI_AIRCRAFT: i32 = 2;
const RTTI_BUILDING: i32 = 6;
const RTTI_BULLET: i32 = 8;
const RTTI_INFANTRY: i32 = 0x0f;
/// `ParticleClass` WhatAmI: vtable `0x007EF954` +0x2c is `0x0062D980`
/// (`MOV EAX, 0x16; RET`).
const RTTI_PARTICLE: i32 = 0x16;
const RTTI_PARTICLE_SYSTEM: i32 = 0x18;
const RTTI_TERRAIN: i32 = 0x24;
/// `VoxelAnimClass` WhatAmI: vtable `0x007F6318` +0x2c is `0x0074AB20`
/// (`MOV EAX, 0x29; RET`).
const RTTI_VOXEL_ANIM: i32 = 0x29;
const RTTI_WAVE: i32 = 0x240;
/// The `AbstractType` the original folds for a wave.
const ORIGINAL_RTTI_WAVE: i32 = 0x2b;

/// The value stored for one multiplayer frame plus the second, diagnostic-only
/// Scenario RNG sample consumed at the same native point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MultiplayerChecksumFrame {
    pub value: u32,
    pub diagnostic_rng_sample: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum MultiplayerChecksumError {
    #[error("house registration order contains duplicate house {0:?}")]
    DuplicateHouse(crate::sim::intern::InternedId),
    #[error("house registration order references missing house {0:?}")]
    MissingHouse(crate::sim::intern::InternedId),
    #[error(
        "house registration order covers {registered} entries but the house store has {stored}"
    )]
    HouseOrderCoverage { registered: usize, stored: usize },
    #[error("checksum display/LogicClass entry {0} is absent from every object registry")]
    MissingObject(u64),
    #[error("LogicClass Wave {id} has invalid native wave type {wave_type}")]
    InvalidWaveType { id: u64, wave_type: u8 },
}

#[inline]
fn wave_world_xy(wave: &crate::sim::wave::Wave) -> Option<(i32, i32)> {
    // gamemd-derived: `WaveClass__Constructor @ 0x0075E950` Reveals at the
    // coordinate produced by `0x00761640/0x00762070`, SourceCoords (+0xB4),
    // which `sim::wave` holds as `source` with the laser types' 1.05 endpoint
    // push already applied.
    (wave.wave_type() <= 3).then_some((wave.source().x, wave.source().y))
}

#[inline]
fn secondary_facing(entity: &GameEntity, original: Option<&OriginalOrder>, frame: u32) -> u16 {
    match (&entity.barrel_facing, original) {
        (Some(facing), _) => facing.current(frame),
        (None, Some(order)) => order.hidden_turret(entity.stable_id(), frame),
        (None, None) => 0,
    }
}

#[inline]
fn entity_rtti(category: EntityCategory) -> i32 {
    match category {
        EntityCategory::Unit => RTTI_UNIT,
        EntityCategory::Infantry => RTTI_INFANTRY,
        EntityCategory::Structure => RTTI_BUILDING,
        EntityCategory::Aircraft => RTTI_AIRCRAFT,
    }
}

impl crate::sim::world::Simulation {
    /// Only the multiplayer queue reaches this fold. Even a failed fold
    /// consumes the scenario sample and the following diagnostic sample.
    pub(crate) fn retail_multiplayer_checksum(
        &mut self,
    ) -> Result<MultiplayerChecksumFrame, MultiplayerChecksumError> {
        let objects = self.substrate.object_stores(
            &self.terrain_objects,
            &self.projectiles,
            &self.waves,
            self.map.smudge_grid.as_ref(),
        );
        let display = &self.substrate.display;
        let original = self.substrate.original_order.as_deref();
        let frame = self.session.binary_frame();
        let objects = match original {
            Some(order) => fold_checksum_objects(
                &objects,
                order.display_ids(display).into_iter(),
                original_turn_order(&objects).into_iter(),
                original,
                &self.houses,
                frame,
            ),
            None => fold_checksum_objects(
                &objects,
                display.ordered_ids().copied(),
                objects.turn_ids(),
                None,
                &self.houses,
                frame,
            ),
        };
        let checksum_rng_sample = self.scenario_rng.next_u32();
        let diagnostic_rng_sample = self.scenario_rng.next_u32();
        let mut checksum = objects?;
        checksum.fold_value(checksum_rng_sample);
        Ok(MultiplayerChecksumFrame {
            value: checksum.value(),
            diagnostic_rng_sample,
        })
    }

    /// The frame exchanged by peers extends the retail fold with balances
    /// in house order, health in stable ID order, triggers and extensions.
    /// `original` leaves it as the original has it, for a recorded one.
    pub(crate) fn multiplayer_frame_checksum(
        &mut self,
        original: bool,
    ) -> Result<MultiplayerChecksumFrame, MultiplayerChecksumError> {
        let frame = self.retail_multiplayer_checksum()?;
        if original {
            return Ok(frame);
        }
        let mut checksum = RetailChecksumAccumulator::from_value(frame.value);
        for house in self.houses.in_order() {
            checksum.fold_value(house.economy().credits() as u32);
        }
        for health in self.substrate.entities.checksum_columns().healths_sorted() {
            checksum.fold_value(health.current() as u32);
        }
        self.trigger_runtime
            .fold_match_checksum(self.session.binary_frame() as i32, &mut checksum);
        for digest in self.ext_modules.checksum_digests() {
            checksum.fold_value(digest);
        }
        Ok(MultiplayerChecksumFrame {
            value: checksum.value(),
            ..frame
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn multiplayer_frame_checksum_for_test(
        &mut self,
    ) -> Result<MultiplayerChecksumFrame, MultiplayerChecksumError> {
        self.multiplayer_frame_checksum(false)
    }
}

/// Each object keeps all its occurrences, including entries in both
/// display and turn order.
fn fold_checksum_objects(
    objects: &ObjectStores<'_>,
    display_ids: impl Iterator<Item = u64>,
    turn_ids: impl Iterator<Item = u64>,
    original: Option<&OriginalOrder>,
    houses: &Houses,
    frame: u32,
) -> Result<RetailChecksumAccumulator, MultiplayerChecksumError> {
    let mut checksum = RetailChecksumAccumulator::new();

    // Native class-array order is constructor/registration order. Stable
    // object IDs are monotonic construction IDs, so walking the dense
    // checksum columns in slot order preserves each class array's order and
    // reads body facing by slot without per-entity ID lookups.
    let cols = objects.checksum_columns();
    for (body_facing, _, entity) in cols.iter_category(EntityCategory::Infantry) {
        let [x, y] = crate::sim::movement::ground_pose::position_world_xy(&entity.position);
        checksum.fold_infantry(x, y, body_facing.current(frame));
    }
    for (body_facing, _, entity) in cols.iter_category(EntityCategory::Unit) {
        let [x, y] = crate::sim::movement::ground_pose::position_world_xy(&entity.position);
        checksum.fold_unit(
            x,
            y,
            body_facing.current(frame),
            secondary_facing(entity, original, frame),
        );
    }
    for (body_facing, _, entity) in cols.iter_category(EntityCategory::Structure) {
        let [x, y] = crate::sim::movement::ground_pose::position_world_xy(&entity.position);
        checksum.fold_building(x, y, body_facing.current(frame));
    }

    if houses.order().len() != houses.len() {
        return Err(MultiplayerChecksumError::HouseOrderCoverage {
            registered: houses.order().len(),
            stored: houses.len(),
        });
    }
    for (index, owner) in houses.order().iter().copied().enumerate() {
        if houses.order()[..index].contains(&owner) {
            return Err(MultiplayerChecksumError::DuplicateHouse(owner));
        }
        let house = houses
            .get(&owner)
            .ok_or(MultiplayerChecksumError::MissingHouse(owner))?;
        checksum.fold_house(u8::from(house.map_is_clear()));
    }

    // A particle lookup walks all systems. Index them once for the frame.
    // The map is only probed, never walked to choose checksum order.
    let particles: LookupMap<_, _> = objects
        .particles()
        .map(|particle| (particle.stable_id(), particle))
        .collect();
    for stable_id in display_ids.chain(turn_ids) {
        let object = particles
            .get(&stable_id)
            .copied()
            .map(StoredObject::Particle)
            .or_else(|| objects.get(stable_id))
            .ok_or(MultiplayerChecksumError::MissingObject(stable_id))?;
        checksum.fold_object(checksum_object(stable_id, object, original.is_some())?);
    }
    Ok(checksum)
}

/// Turn order as the original starts it: a building before the animations it
/// was built with, where VERA puts those first. An animation that joined later
/// keeps its place.
fn original_turn_order(objects: &ObjectStores<'_>) -> Vec<u64> {
    let mut ids: Vec<_> = objects.turn_ids().collect();
    buildings_before_their_art(&mut ids, |id| match objects.get(id) {
        Some(StoredObject::Anim(anim)) => anim.building_slot().map(|(building, _)| building),
        _ => None,
    });
    ids
}

fn buildings_before_their_art(ids: &mut [u64], building_of: impl Fn(u64) -> Option<u64>) {
    for at in (1..ids.len()).rev() {
        if building_of(ids[at - 1]) == Some(ids[at]) {
            ids.swap(at - 1, at);
        }
    }
}

fn checksum_object(
    stable_id: u64,
    object: StoredObject<'_>,
    original: bool,
) -> Result<ChecksumObject, MultiplayerChecksumError> {
    let object = match object {
        StoredObject::Entity(entity) => {
            let [world_x, world_y] =
                crate::sim::movement::ground_pose::position_world_xy(&entity.position);
            ChecksumObject::new(world_x, world_y, entity_rtti(entity.category()), 0)
        }
        StoredObject::Anim(anim) => ChecksumObject::new(
            anim.world_coord().x,
            anim.world_coord().y,
            RTTI_ANIM,
            anim.native_unique_id(),
        ),
        StoredObject::Spotlight(light) => {
            let [x, y, _] = light.coord();
            //64DAB0 folds raw XY and RTTI19 (original4370B0).
            ChecksumObject::new(x, y, 19, 0)
        }
        StoredObject::VoxelAnim(piece) => {
            let coord = piece.world_coord();
            ChecksumObject::new(coord.x, coord.y, RTTI_VOXEL_ANIM, 0)
        }
        StoredObject::ParticleSystem(system) => ChecksumObject::new(
            system.coords().x,
            system.coords().y,
            RTTI_PARTICLE_SYSTEM,
            0,
        ),
        StoredObject::Particle(particle) => {
            ChecksumObject::new(particle.coords().x, particle.coords().y, RTTI_PARTICLE, 0)
        }
        StoredObject::Terrain(terrain) => {
            // Use the retained position even if the occupied cell differs.
            let coord = terrain.world_coord();
            ChecksumObject::new(coord.x, coord.y, RTTI_TERRAIN, 0)
        }
        StoredObject::Projectile(projectile) => ChecksumObject::new(
            projectile.position().x,
            projectile.position().y,
            RTTI_BULLET,
            0,
        ),
        StoredObject::Wave(wave) => {
            let (world_x, world_y) =
                wave_world_xy(wave).ok_or(MultiplayerChecksumError::InvalidWaveType {
                    id: stable_id,
                    wave_type: wave.wave_type(),
                })?;
            let rtti = if original {
                ORIGINAL_RTTI_WAVE
            } else {
                RTTI_WAVE
            };
            ChecksumObject::new(world_x, world_y, rtti, 0)
        }
        // Smudges cannot join either order.
        StoredObject::Smudge(_) => return Err(MultiplayerChecksumError::MissingObject(stable_id)),
    };
    Ok(object)
}

#[cfg(all(test, tests_sim_h_o))]
mod tests {
    use super::{ChecksumObject, RetailChecksumAccumulator};
    use crate::map::entities::EntityCategory;
    use crate::rules::particle_system_type::ParticleSystemTypeId;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::particles::ParticleSystem;
    use crate::sim::world::Simulation;
    use glam::IVec3;

    #[test]
    fn one_lookup_per_display_and_turn_occurrence_keeps_both_folds() {
        let mut sim = Simulation::new();
        let id = 43;
        sim.substrate
            .entities
            .insert(GameEntity::test_default(id, "MTNK", "Americans", 5, 6));
        assert!(sim.register_live_object(id));
        let ground = crate::sim::world::display_layers::DisplayLayer::GROUND;
        assert!(sim.substrate.display.submit(id, Some(ground)));
        let before = sim.substrate.entities.lookups_for_test().0;
        sim.retail_multiplayer_checksum().unwrap();
        assert_eq!(sim.substrate.entities.lookups_for_test().0 - before, 2);
    }

    #[test]
    fn missing_display_object_still_consumes_both_scenario_draws() {
        let mut sim = Simulation::with_seed(13);
        let mut expected = sim.scenario_rng.clone();
        let _ = expected.next_u32();
        let _ = expected.next_u32();
        let ground = crate::sim::world::display_layers::DisplayLayer::GROUND;
        assert!(sim.substrate.display.submit(91, Some(ground)));
        assert_eq!(
            sim.multiplayer_frame_checksum(false),
            Err(super::MultiplayerChecksumError::MissingObject(91))
        );
        assert_eq!(
            sim.scenario_rng.native_state_hex(),
            expected.native_state_hex()
        );
    }

    #[test]
    fn only_the_multiplayer_queue_route_checksums_a_frame() {
        use crate::sim::world::{FrameEffects, TickLane};
        let mut single = Simulation::with_seed(0x6476);
        let mut multi = Simulation::with_seed(0x6476);
        multi
            .session
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Lan);
        multi.session.install_network_timing(10);
        let frame = multi.session.binary_frame();
        let mut expected_rng = single.scenario_rng.clone();

        let advance = |sim: &mut Simulation| {
            sim.advance_app_frame(
                &[],
                crate::rules::ruleset::RuleSet::empty_for_test(),
                67,
                TickLane::Ordinary,
                &mut FrameEffects::default(),
            )
            .expect("empty frame completes")
        };
        let single_output = advance(&mut single);
        let multi_output = advance(&mut multi);

        assert_eq!(single_output.multiplayer_checksum, None);
        let sync = multi_output
            .multiplayer_checksum
            .expect("Queue_AI_Multiplayer stores one checksum per frame");
        assert_eq!(sync.frame, frame, "stamped with the pre-commit frame");
        let checksum_sample = expected_rng.next_u32();
        let diagnostic_sample = expected_rng.next_u32();
        assert_eq!(
            sync.checksum,
            Ok(super::MultiplayerChecksumFrame {
                value: checksum_sample,
                diagnostic_rng_sample: diagnostic_sample,
            })
        );
        // The empty frame draws nothing else, so the single-player stream is
        // exactly the multiplayer stream minus the two checksum draws.
        assert_eq!(
            crate::sim::world::rng_state(
                &single.scenario_rng,
                &single.main_rng,
                &single.mapgen_rng
            )
            .scenario,
            Simulation::with_seed(0x6476).rng_state().scenario
        );
        assert_eq!(
            crate::sim::world::rng_state(&multi.scenario_rng, &multi.main_rng, &multi.mapgen_rng)
                .scenario,
            expected_rng.logical_state()
        );
    }

    /// A match played from a recording stores the original's own checksum:
    /// no money, the original's layer order, the turret facing of a vehicle
    /// without a turret, and a wave by its abstract type. Any other match
    /// keeps VERA's.
    #[test]
    fn a_recorded_match_stores_the_originals_checksum() {
        use crate::rules::cncnet_client::CncnetClient;
        use crate::rules::recording_rules::RecordingRules;
        use crate::rules::ruleset::RuleSet;
        use crate::sim::house_state::HouseState;
        use crate::sim::projectile::ProjectileCoord;
        use crate::sim::world::display_layers::DisplayLayer;
        use crate::sim::world::{FrameEffects, TickLane};
        for recorded in [false, true] {
            let ini = crate::rules::ini_parser::IniFile::from_str("");
            let mut rules = RuleSet::from_ini(&ini).unwrap();
            rules.set_recording_for_test(
                recorded.then_some(RecordingRules::new(CncnetClient::V9_5_3)),
            );
            let mut sim = Simulation::with_seed(0x30c);
            let owner = sim.intern("Americans");
            sim.houses
                .register(HouseState::new(owner, 0, None, true, 1000, 10));
            sim.session
                .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Lan);
            sim.session.install_network_timing(10);
            let unit = GameEntity::test_default(40, "AMCV", "Americans", 5, 6);
            let [x, y] = crate::sim::movement::ground_pose::position_world_xy(&unit.position);
            sim.substrate.entities.insert(unit);
            if recorded {
                let order = sim.substrate.original_order.get_or_insert_default();
                order.place_unit(40, 0x4000, 0);
            }
            for id in [1, 9, 3] {
                let at = ProjectileCoord::new(id as i32 * 100, 0, 0);
                sim.waves.spawn(id, crate::sim::wave::Wave::new(3, at, at));
                assert!(sim.substrate.display.submit(id, Some(DisplayLayer::TOP)));
            }
            assert!(sim.substrate.display.remove(1));

            let mut expected = RetailChecksumAccumulator::new();
            let (turret, wave, order) = if recorded {
                (0x4000, 43, [9, 3])
            } else {
                (0, 0x240, [3, 9])
            };
            expected.fold_unit(x, y, 0, turret);
            expected.fold_house(0);
            for id in order {
                expected.fold_object(ChecksumObject::new(id * 100, 0, wave, 0));
            }
            expected.fold_value(sim.scenario_rng.clone().next_u32());
            if !recorded {
                expected.fold_value(1000);
                for health in sim.substrate.entities.checksum_columns().healths_sorted() {
                    expected.fold_value(health.current() as u32);
                }
                sim.trigger_runtime.fold_match_checksum(0, &mut expected);
            }
            let checksum = sim
                .multiplayer_frame_checksum(rules.folds_original_checksum())
                .unwrap();
            assert_eq!(checksum.value, expected.value());
            // The frame itself keeps the original's order only when asked to.
            let mut empty = Simulation::with_seed(1);
            empty
                .session
                .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Lan);
            empty.session.install_network_timing(10);
            empty
                .advance_app_frame(
                    &[],
                    &rules,
                    67,
                    TickLane::Ordinary,
                    &mut FrameEffects::default(),
                )
                .expect("the frame completes");
            assert_eq!(empty.substrate.original_order.is_some(), recorded);
        }
    }

    #[test]
    fn a_building_takes_its_turn_before_the_animations_it_started_with() {
        let mut ids = [1, 2, 3, 4, 5, 6, 7, 8];
        super::buildings_before_their_art(&mut ids, |id| match id {
            1 | 2 | 4 => Some(3),
            5 | 7 => Some(8),
            _ => None,
        });
        // 4 and 5 joined later: something else stands between.
        assert_eq!(ids, [3, 1, 2, 4, 5, 6, 8, 7]);
    }

    /// The retail fold misses a client whose wallet, unit health or trigger
    /// variables diverge; the checksum a LAN frame stores catches each.
    #[test]
    fn lan_frame_checksum_covers_money_health_and_trigger_state() {
        use crate::sim::house_state::HouseState;
        use crate::sim::world::{FrameEffects, TickLane};
        fn world(diverge: fn(&mut Simulation)) -> Simulation {
            let mut sim = Simulation::with_seed(0x30c);
            let owner = sim.intern("Americans");
            sim.houses
                .register(HouseState::new(owner, 0, None, true, 1000, 10));
            sim.session
                .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Lan);
            sim.session.install_network_timing(10);
            let id = sim.substrate.allocate_stable_id();
            let tank = GameEntity::new_at_frame_zero_for_test(
                id,
                3,
                4,
                0,
                0,
                owner,
                crate::sim::combat::Health::new(300),
                sim.intern("MTNK"),
                EntityCategory::Unit,
                0,
                5,
                true,
            );
            sim.substrate.entities.insert_pair(tank);
            diverge(&mut sim);
            sim
        }
        let stored = |sim: &mut Simulation| {
            let output = sim
                .advance_app_frame(
                    &[],
                    crate::rules::ruleset::RuleSet::empty_for_test(),
                    67,
                    TickLane::Ordinary,
                    &mut FrameEffects::default(),
                )
                .expect("the frame completes");
            output.multiplayer_checksum.unwrap().checksum.unwrap().value
        };
        let retail = |sim: &mut Simulation| sim.retail_multiplayer_checksum().unwrap();
        let divergences: [fn(&mut Simulation); 3] = [
            |sim| {
                let owner = sim.intern("Americans");
                let house = sim.houses.get_mut(&owner).unwrap();
                house.economy_mut_for_test().add_credits(1);
            },
            |sim| {
                let tank = sim.substrate.entities.values_sorted().next().unwrap();
                let id = tank.stable_id();
                sim.substrate
                    .entities
                    .health_mut_for_test(id)
                    .unwrap()
                    .set_for_test(299);
            },
            |sim| {
                Simulation::set_trigger_variable(
                    &sim.session,
                    &mut sim.scenario_rng,
                    &mut sim.trigger_runtime,
                    true,
                    3,
                    true,
                );
                assert!(crate::sim::trigger_runtime::global_variables(&sim.trigger_runtime)[3]);
            },
        ];
        let baseline = stored(&mut world(|_| {}));
        for diverge in divergences {
            assert_eq!(retail(&mut world(diverge)), retail(&mut world(|_| {})));
            assert_ne!(stored(&mut world(diverge)), baseline);
        }
    }

    #[test]
    fn voxel_anim_debris_folds_in_the_air_layer_and_logic_with_whatami_0x29() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::voxel_anim_type::{VoxelAnimType, VoxelAnimTypeId};
        let mut sim = Simulation::with_seed(0x74ab);
        let id = sim.substrate.allocate_stable_id();
        let tire = VoxelAnimType::from_ini_section(
            "TIRE",
            IniFile::from_str("[TIRE]\nDuration=150\n")
                .section("TIRE")
                .unwrap(),
        );
        let piece = crate::sim::voxel_anim::spawn_debris_piece(
            id,
            0,
            VoxelAnimTypeId(0),
            &tire,
            None,
            IVec3::new(1280, 2560, 96),
            &mut crate::sim::rng::SimRng::new(1),
        )
        .unwrap();
        let coord = piece.world_coord();
        sim.substrate.voxel_anims.insert(piece);
        assert!(sim.reveal_voxel_anim(id));
        let mut reference = sim.scenario_rng.clone();

        let frame = sim.retail_multiplayer_checksum().unwrap();

        let object = ChecksumObject::new(coord.x, coord.y, 0x29, 0);
        let mut expected = RetailChecksumAccumulator::new();
        expected.fold_object(object);
        expected.fold_object(object);
        expected.fold_value(reference.next_u32());
        assert_eq!(frame.value, expected.value());
    }

    /// Each particle's Air entry folds its Location with ParticleClass's
    /// WhatAmI (0x16), whether it is still in its system or detached, and a
    /// restored copy resolves the same entries.
    #[test]
    fn particles_fold_in_the_air_layer_with_whatami_0x16() {
        use crate::rules::particle_type::ParticleTypeId;
        use crate::sim::particles::Particle;
        use crate::sim::snapshot::GameSnapshot;
        let mut sim = Simulation::with_seed(0x62d9);
        let mut particle = |coords: IVec3| {
            let mut particle = Particle::test_fixture(ParticleTypeId(0), coords);
            particle.set_stable_id_for_test(sim.substrate.allocate_stable_id());
            particle
        };
        let child = particle(IVec3::new(300, 500, 7));
        let detached = particle(IVec3::new(-40, 900, 0));
        let (child_id, detached_id) = (child.stable_id(), detached.stable_id());
        let system_id = sim.substrate.allocate_stable_id();
        let mut system =
            ParticleSystem::test_fixture(system_id, ParticleSystemTypeId(0), IVec3::new(64, 32, 0));
        system.set_particles_for_test(vec![child]);
        sim.substrate.particle_systems.insert(system);
        assert!(sim.reveal_particle_system(system_id));
        sim.substrate
            .particle_systems
            .retain_detached_particle(detached);
        for id in [child_id, detached_id] {
            Simulation::reveal_particle(&mut sim.substrate, id);
        }
        let bytes = GameSnapshot::save(&sim, 0, 0, "particles", 0);
        let rng = sim.scenario_rng.clone();
        let mut reference = rng.clone();

        let frame = sim.retail_multiplayer_checksum().unwrap();

        // Ground, then Air, then Logic.
        let system = ChecksumObject::new(64, 32, 0x18, 0);
        let mut expected = RetailChecksumAccumulator::new();
        expected.fold_object(system);
        expected.fold_object(ChecksumObject::new(300, 500, 0x16, 0));
        expected.fold_object(ChecksumObject::new(-40, 900, 0x16, 0));
        expected.fold_object(system);
        expected.fold_value(reference.next_u32());
        assert_eq!(frame.value, expected.value());

        let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
        restored.restore_after_snapshot_load().unwrap();
        // The loader reseeds Scenario; continue the saved stream.
        restored.scenario_rng = rng;
        assert_eq!(restored.retail_multiplayer_checksum(), Ok(frame));
    }

    /// The app's Network menu starts a LAN match (`install_startup_session_mode`),
    /// and every LAN frame computes this checksum (`Queue_AI_Multiplayer`). A
    /// particle on the map no longer fails the frame.
    #[test]
    fn a_lan_frame_with_a_particle_on_the_map_checksums() {
        use crate::rules::particle_type::ParticleTypeId;
        use crate::sim::particles::Particle;
        use crate::sim::world::{FrameEffects, TickLane};
        let mut sim = Simulation::with_seed(0x6476);
        sim.session
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Lan);
        sim.session.install_network_timing(10);
        let mut particle = Particle::test_fixture(ParticleTypeId(0), IVec3::new(300, 500, 7));
        particle.set_stable_id_for_test(sim.substrate.allocate_stable_id());
        let id = particle.stable_id();
        sim.substrate
            .particle_systems
            .retain_detached_particle(particle);
        Simulation::reveal_particle(&mut sim.substrate, id);

        let output = sim
            .advance_app_frame(
                &[],
                crate::rules::ruleset::RuleSet::empty_for_test(),
                67,
                TickLane::Ordinary,
                &mut FrameEffects::default(),
            )
            .expect("the frame completes");

        let sync = output
            .multiplayer_checksum
            .expect("a LAN frame stores its checksum");
        assert!(sync.checksum.is_ok(), "{:?}", sync.checksum);
        assert!(
            sim.display_layers()
                .ordered_ids()
                .any(|&member| member == id)
        );
    }
}
