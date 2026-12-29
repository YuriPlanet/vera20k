//! Phobos `AnimClass::Middle` fire spawning (`src/Ext/Anim/Body.cpp`,
//! `SpawnFireAnims`, hooked at `0x00425060`).
//!
//! `Scorch=true` and `Flamer=true` anims may spawn `SmallFire`/`LargeFire`
//! child animations when their middle frame lands below 30 leptons. The
//! authored `[Animation]` keys are parsed in `rules::art_data`; this module
//! consumes them when Phobos is on.

use crate::map::resolved_terrain::{ResolvedTerrainGrid, SharedCellDummy};
use crate::rules::art_data::AnimTypeRuntimeConfig;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::AnimWorldCoord;
use crate::sim::anim_class::spawn::{resolved_anim_names, spawn_owned_anim_ext};
use crate::sim::components::DriveCoord;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::houses::Houses;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::movement::bump_crush;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::{OreGrowthConfig, OreGrowthState};
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::{AlphaShapes, FrameChannel, ObjectSubstrate, SimSoundEvent};
use crate::util::native_x87::NativeF64Bits;

/// Parent animation state copied before spawning children (spawn may reallocate
/// `substrate.anims`).
#[derive(Clone, Copy)]
pub(super) struct FireAnimParent {
    /// `pThis->GetCoords()` (the absolute coordinate where children spawn).
    pub coord: AnimWorldCoord,
    /// `pThis->GetCell()->LandType` (`0..=11`).
    pub land_type: u8,
    /// `pThis->Owner` (`AnimClass+0x180`), not the `OwnerObject` fallback.
    pub owner_house: Option<InternedId>,
    /// `pThis->OwnerObject` (`Anim+0xCC`), used only by
    /// `AttachFireAnimsToParent`.
    pub owner_object: Option<u64>,
    /// Phobos `AnimExt::Invoker`, copied to every child.
    pub invoker: Option<u64>,
    /// Phobos `AnimExt::InvokerHouse`, copied to every child.
    pub invoker_house: Option<InternedId>,
}

/// The world handles [`spawn_owned_anim_ext`] needs; bundled once so the fire
/// loop signature stays readable.
pub(super) struct FireAnimWorld<'a> {
    pub object_placement_scope_depth: u32,
    pub substrate: &'a mut ObjectSubstrate,
    pub interner: &'a mut StringInterner,
    pub terrain_objects: &'a mut TerrainObjectStore,
    pub ore_growth_config: &'a OreGrowthConfig,
    pub ore_growth_state: &'a mut OreGrowthState,
    pub session: &'a ScenarioSession,
    pub rng: &'a mut SimRng,
    pub native_unique_ids_slot: &'a mut Option<NativeUniqueIdCursor>,
    pub lifecycle_test_events: &'a mut LifecycleTestEvents,
    pub sounds: &'a mut FrameChannel<SimSoundEvent>,
    pub projectiles: &'a mut ProjectileStore,
    pub resolved_terrain: &'a mut Option<ResolvedTerrainGrid>,
    pub shared_cell_dummy: &'a SharedCellDummy,
    pub overlay_grid: &'a mut Option<OverlayGrid>,
    pub smudge_grid_slot: &'a mut Option<SmudgeGrid>,
    pub dirty_cells: &'a mut DirtyCells,
    pub alpha_shapes: &'a mut AlphaShapes,
    pub houses: Option<&'a Houses>,
    pub rules: &'a RuleSet,
}

/// `SpawnFireAnims` (`Ext/Anim/Body.cpp`): called from `AnimClass::Middle`
/// (`0x425060`) after the `GetHeight() < 30` gate, before the scorch/crater
/// marks, for every `Scorch=`/`Flamer=` anim when Phobos is on.
pub(super) fn spawn_phobos_fire_anims(
    world: &mut FireAnimWorld<'_>,
    parent: FireAnimParent,
    config: &AnimTypeRuntimeConfig,
) {
    let rules = world.rules;
    if !rules.phobos() || !(config.scorch || config.flamer) {
        return;
    }
    let disallowed = config.phobos_fire_disallowed_land_types();
    if parent.land_type < 16 && disallowed & (1 << parent.land_type) != 0 {
        return;
    }
    // `AnimExt::SpawnFireAnims` copies `ScenarioClass::Random` by value at
    // entry; chance rolls, list picks and `LoopAnims` draw from that local
    // copy while `GetRandomCoordsNear`, `GameCreate` and
    // `SetAnimOwnerHouseKind` keep using the scenario stream. Flamer runs
    // Small then Large against the same local copy. Phobos 0.4.0.2 makes no
    // copy.
    let mut random = (!rules.fire_anims_draw_from_the_match()).then(|| (*world.rng).clone());
    if config.flamer {
        spawn_group(world, &mut random, parent, config, true);
        spawn_group(world, &mut random, parent, config, false);
    } else if config.scorch {
        spawn_group(world, &mut random, parent, config, true);
    }
}

/// `copy` holds the draws of a group that do not come from the match's stream.
fn spawn_group(
    world: &mut FireAnimWorld<'_>,
    copy: &mut Option<SimRng>,
    parent: FireAnimParent,
    config: &AnimTypeRuntimeConfig,
    small: bool,
) {
    let flamer = config.flamer;
    let (count, authored_anims, authored_chances, authored_distances) = if small {
        (
            config.phobos_small_fire_count(),
            &config.phobos_small_fire_anims,
            &config.phobos_small_fire_chances,
            &config.phobos_small_fire_distances,
        )
    } else {
        (
            config.phobos_large_fire_count(),
            &config.phobos_large_fire_anims,
            &config.phobos_large_fire_chances,
            &config.phobos_large_fire_distances,
        )
    };
    if count == 0 {
        return;
    }
    let resolved_custom: Vec<InternedId> = resolved_anim_names(world.rules, authored_anims)
        .into_iter()
        .map(|name| world.interner.intern(name))
        .collect();
    let default_name = if small {
        world.rules.general.small_fire.name.clone()
    } else {
        world.rules.general.large_fire.name.clone()
    };
    let default_type = if !default_name.is_empty() {
        Some(world.interner.intern(&default_name))
    } else {
        None
    };
    // Source defaults: SmallFire Flamer Chances=(0.5,1.0) and Distances=(64,160)
    // (the docs list 1.0,0.5; the code passes defaultChance0=0.5,
    // defaultChanceRest=1.0); Scorch uses (1.0,1.0) and (0,0); LargeFire uses
    // (0.5,0.5) and (112,112) leptons.
    let default_chance0 = if small && flamer {
        0.5
    } else if small {
        1.0
    } else {
        0.5
    };
    let default_chance_rest = if small && flamer {
        1.0
    } else if small {
        1.0
    } else {
        0.5
    };
    let default_distance0 = if small && flamer {
        64
    } else if small {
        0
    } else {
        112
    };
    let default_distance_rest = if small && flamer {
        160
    } else if small {
        0
    } else {
        112
    };

    for index in 0..count {
        // `LoopAnims`: every iteration consumes one RandomDouble, whether the
        // chance came from the authored list or the source defaults.
        let chance = if authored_chances.is_empty() {
            if index == 0 {
                default_chance0
            } else {
                default_chance_rest
            }
        } else {
            let bits = authored_chances
                .get(index)
                .copied()
                .unwrap_or_else(|| *authored_chances.last().unwrap_or(&NativeF64Bits::ONE))
                .bits();
            f64::from_bits(bits)
        };
        if chance < copy.as_mut().unwrap_or(world.rng).random_double() {
            continue;
        }
        let type_name = if resolved_custom.len() > 1 {
            let random = copy.as_mut().unwrap_or(world.rng);
            let pick =
                random.next_range_i32_inclusive(0, (resolved_custom.len() - 1) as i32) as usize;
            Some(resolved_custom[pick])
        } else if let Some(&only) = resolved_custom.first() {
            Some(only)
        } else {
            default_type
        };
        let Some(type_name) = type_name else {
            continue;
        };
        let distance = if authored_distances.is_empty() {
            if index == 0 {
                f64::from(default_distance0)
            } else {
                f64::from(default_distance_rest)
            }
        } else {
            // Phobos source has an off-by-one (`distances.size() < i`); follow
            // the documented clamp-to-last semantics instead.
            let bits = authored_distances
                .get(index)
                .copied()
                .unwrap_or_else(|| {
                    *authored_distances
                        .last()
                        .unwrap_or(&NativeF64Bits::POSITIVE_ZERO)
                })
                .bits();
            f64::from_bits(bits) * 256.0
        }
        .clamp(i32::MIN as f64, i32::MAX as f64) as i32;
        let mut coords = parent.coord;
        if distance > 0
            && let Some(terrain) = world.resolved_terrain.as_ref()
        {
            let (x, y) = crate::sim::combat::inviso_scatter::random_direction_coord(
                terrain.cell_grid(),
                world.rng,
                coords.x,
                coords.y,
                distance,
                crate::sim::combat::inviso_scatter::RandomDirectionSnap::Preserve,
            );
            coords.x = x;
            coords.y = y;
            if config.phobos_constrain_fire_anims_to_cell_spots {
                let picked = bump_crush::pick_infantry_sublocation_priority(
                    Some(terrain),
                    DriveCoord {
                        x: coords.x,
                        y: coords.y,
                        z: coords.z,
                    },
                );
                coords = AnimWorldCoord {
                    x: picked.x,
                    y: picked.y,
                    z: picked.z,
                };
            }
        }
        let random = copy.as_mut().unwrap_or(world.rng);
        let loop_count = random.next_range_i32_inclusive(1, 2);
        let attach_owner_object = config.phobos_attach_fire_anims_to_parent();
        spawn_owned_anim_ext(
            world.object_placement_scope_depth,
            world.substrate,
            world.interner,
            world.terrain_objects,
            world.ore_growth_config,
            world.ore_growth_state,
            world.session,
            world.rng,
            world.native_unique_ids_slot,
            world.lifecycle_test_events,
            world.sounds,
            world.projectiles,
            world.resolved_terrain,
            world.shared_cell_dummy,
            world.overlay_grid,
            world.smudge_grid_slot,
            world.dirty_cells,
            world.alpha_shapes,
            world.rules,
            world.houses,
            type_name,
            coords,
            loop_count,
            0,
            0x600,
            parent.owner_house,
            if attach_owner_object {
                parent.owner_object
            } else {
                None
            },
            parent.invoker,
            parent.invoker_house,
        );
    }
}
