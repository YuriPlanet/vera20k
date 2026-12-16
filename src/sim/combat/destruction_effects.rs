//! Shared debris constructors, death anims and building destruction effects.
//!
//! - `UnitClass::Death_Explosion @ 0x00738680`, reached from the Unit death
//!   arm at `0x00737F6F` once its NowDead gates pass
//!   ([`Simulation::unit_sinks_on_death`]);
//! - the Aircraft death arm of `AircraftClass::ReceiveDamage`
//!   (`0x0041661F..0x0041668A`);
//! - `BuildingClass::DestructionEffects @ 0x004415F0` (slot `+0x4EC`, called
//!   once at `0x00442665` while the building is still on the map), up to its
//!   SpawnSurvivors call, which `crew_survival` owns.
//!
//! Each producer constructs its Anim at the original call, before the next
//! pick, nested death weapon or escaped crew. The shared421EA0 constructor and
//! Logic/Start owners handle admission; explicit callback-disabled test packets
//! retain their collector seam. DBRIS constructors actively read RandomRate,
//! which normalizes to[1,1] on stock and consumes no raw word; independent
//! Bouncer launch draws remain ordered per piece.
//!
//! DestructionEffects steps ported here: 1 (`0x004415F9`, the eight damage
//! fire anims are UnInit), 5 (`0x00441702`, a computer house's
//! `RevealToAll=` building releases the sight it showed the current house), 6
//! (`0x00441779`, the copied-coordinate BuildingDieSound request), 7
//! (`0x0044177E`, the centre scorch/crater mark), 8 (`0x004418EC`, one
//! `Explosion=` anim per foundation cell), 9 (`0x00441A31`, delayed FIRE3
//! beside explosive overlays), 12 (`0x00441C43`, the death fuse
//! that decides whether the building outlives its killing blow), 13
//! (`0x00441CAC`, one `DestroyAnim=` anim at the origin cell's corner) and the
//! NoSurvivor write before SpawnSurvivors (`0x00441F0B`).
//!
//! Original constructor/Logic-before-crew execution:
//! `tools/spatial_oracle/building_death_anims.py` (joined fatal lifecycle),
//! gamemd.
//!
//! A dropped bomb over water at height <= 10 takes the water splash
//! (`0x00737E78..0x00737F6B`) instead of `Death_Explosion`; this owner
//! constructs Wake and the last SplashList entry inline.
//!
//! RESIDUALS:
//! - Unit NowDead gates ahead of `Death_Explosion` (`0x00737DA7..0x00737F6F`):
//!   - The ship sink (`0x00737DE2..0x00737E5E`) skips these explosion draws.
//!     `world::sinking` retains Health 1/Alive/+3CD through its second Stun,
//!     then the receiver unmarks the cell. Unit AI lowers the retained hull
//!     and finally calls RecordKill/UnInit; cell removal is immediate in both.
//!   - Art `DeathFrames=` (`+0xE20` > 0) skips them all (`0x00737DDD`): the
//!     receiver UnInits the unit, or a `Crashable=` one crashes and
//!     `UnitClass::AI` calls `Death_Explosion` when its death count ends
//!     (`0x00736381`, `world::death_frames`). No stock type sets it.
//! - A `Crashable=` (`+0xD95`) unit's crash impact calls `Death_Explosion`
//!   once more (`0x007461D1`, the Jumpjet's 0x117C notice), outside any
//!   receiver transaction: [`Simulation::unit_death_explosion`] builds
//!   each anim right after its pick (`sim::world::crash`).
//! - The crush of a Unit victim (`0x007418E5` -> `vt+0x170` = `0x00746D60`)
//!   calls it too, from `Simulation::per_cell_process`: the Battle Fortress,
//!   stock's only `OmniCrusher=`, crushing a vehicle.
//! - DestroyAnim's palette (TechnoType `+0xDF0`/`+0xDD0` -> anim
//!   `+0xD4`/`+0xDC`, `0x00441D2F..0x00441D61`) is carried as the anim's
//!   extra-building-scheme remap (`AnimRemap::ExtraBuildingScheme`).
//! - Steps with no stock trigger or no VERA state: 2 (radar-spy bits `+0x210`),
//!   3 and 4 (CloakGenerator, LaserFencePost), 10
//!   (stored-ore spill; YR never fills building storage), 11 (ShakeScreen, a
//!   bare `RET`). Step 14 (`DestroyParticleSystems=` smoke) has no stock user.
//! - Ordinary ground weapon-fire ammo debits remain separate. The shared Ammo
//!   owner retains constructor and chrono reinforcement writes, which the
//!   `Death_Explosion` last-entry override reads. No stock `Explodes=` vehicle
//!   has finite `Ammo=`.

use crate::map::entities::EntityCategory;
use crate::rules::object_type::Ability;
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::LandType;
use crate::sim::anim_class::AnimWorldCoord;
use crate::sim::components::AnimClassSpawnDescriptor;
use crate::sim::intern::InternedId;
use crate::sim::movement::ground_pose::position_world_coord;
use crate::sim::rng::SimRng;
use crate::sim::world::{FrameEffects, SimSoundEvent, Simulation};

use super::{ExplosionEffect, SmudgeSpawnRequest};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::anim_class::EffectAnims;
use crate::sim::anim_class::clear_building_damage_fire_slots;
use crate::sim::anim_class::spawn_anim_at_world_with_constructor;
use crate::sim::ares_tiberium::ares_tiberium_explosive_anim;
use crate::sim::ares_tiberium::ares_unit_tiberium_explosive;
use crate::sim::ares_tiberium_storage::ares_destroy_refinery_storage;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::native_identity::next_native_runtime_id;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::particles::spawn::construct_destroy_smoke;
use crate::sim::projectile::ProjectileStore;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::sensor_lifecycle::ares_sensor_array_dispatch;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::cell_grid;
use crate::sim::world::cell_overlay;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::gated::ReceiverFixture;
use crate::sim::world::house_is_human_player;
use crate::sim::world::house_kind;
use crate::sim::world::rereveal_sight_to_current_house;

/// `AnimClass` constructor `drawFlags` shared by death and SHP debris producers
/// (`0x0073871E`, `0x00738854`, `0x00416660`, `0x00441A04`, `0x00441D01`,
/// `0x00469E94`).
const DEATH_ANIM_DRAW_FLAGS: u32 = 0x600;
/// DestructionEffects' per-cell jitter radius (`PUSH 0x40`, `0x0044198E`).
const CELL_EXPLOSION_SCATTER_LEPTONS: i32 = 0x40;

/// A death producer's `AnimClass` constructor call: the exact coordinate and
/// delay; loop 1, flags 0x600, zAdjust 0 and reverse 0 are fixed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeathAnimSpawn {
    pub coord: AnimWorldCoord,
    pub delay: u16,
    /// The constructor's draws when the producer already took them at their
    /// native point (a death debris piece); otherwise the spawn draws.
    pub draws: Option<crate::sim::anim_class::AnimConstructorDraws>,
    /// What the producer writes on the anim right after its constructor.
    pub follow_up: Option<DeathAnimFollowUp>,
    /// Phobos `ProcessDestroyAnims` (`Ext/AnimType/Body.cpp:52-70`): the
    /// destroyed Techno whose owner/facing the anim stores. `Some` only for the
    /// Unit `DestroyAnim=` producer.
    pub invoker: Option<(u64, InternedId)>,
    /// The victim House the anim's `CreateUnit.Owner` selector reads.
    pub victim_house: Option<InternedId>,
    /// The destroyed unit's body `DirType` (`Raw >> 8`).
    pub death_facing: Option<u8>,
    /// Whether the destroyed unit had a turret, and its secondary facing.
    pub death_has_turret: bool,
    pub death_turret_facing: Option<u16>,
    /// Kratos `SetAnimOwner(pAnim, pBullet)`: the bullet's surviving source
    /// house (`Ext/Helper/Status.cpp`), applied after `follow_up` so an
    /// explicit Kratos source house wins over Phobos' owner-house kind.
    pub kratos_owner_house: Option<InternedId>,
    /// Kratos `SetAnimCreater(pAnim, pBullet)`: the living firing Techno for
    /// a bullet warhead debris animation (`0x469EB4`).
    pub kratos_creator: Option<u64>,
}

impl DeathAnimSpawn {
    /// A spawn that takes its own constructor draws and has no follow-up.
    pub const fn at(coord: AnimWorldCoord, delay: u16) -> Self {
        Self {
            coord,
            delay,
            draws: None,
            follow_up: None,
            invoker: None,
            victim_house: None,
            death_facing: None,
            death_has_turret: false,
            death_turret_facing: None,
            kratos_owner_house: None,
            kratos_creator: None,
        }
    }
}

/// Death producers' writes on their anim after the constructor. Infantry
/// ReceiveDamage517FA0 takes the killing source's owner, else the receiver's
/// house argument; Building DestructionEffects441D37 uses its own remap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeathAnimFollowUp {
    /// InfDeath 8 (`0x0051887B..0x005188A9`): SetOwnerHouse
    /// (`0x00424CA0`).
    Owner(InternedId),
    /// InfDeath 9 (`0x00518A96..0x00518B26`): with a house, SetOwnerHouse
    /// and the house's colour scheme as the anim's remap (`+0xD4`, the
    /// scheme's `+0x30C` from the array `0x00B054D4`); then, house or not,
    /// the anim's MarkCellOccupancy (vt+0xF0 = `0x00426270`).
    Mutate(Option<InternedId>),
    /// AnimTypeExt::SetMakeInfOwner (installed 1000A5F0) with these houses
    /// ([`Simulation::ares_set_make_inf_owner`]), then `tail`. The Ares
    /// InfantryClass::ReceiveDamage hooks pass the killing source's owner
    /// (else the house argument) as killer and the infantryman's owner as
    /// victim: InfDeath (10025DE0, hook 0x5185C8) and the InfantryVirus and
    /// InfantryMutate arms (10025F50, 10025EB0) also as invoker, the other
    /// anim arms (10025D20) none.
    AresMakeInfOwner {
        invoker: Option<InternedId>,
        victim: InternedId,
        killer: Option<InternedId>,
        tail: AresMakeInfTail,
    },
    /// Phobos `AnimExt::SetAnimOwnerHouseKind(pAnim, invoker, nullptr, false,
    /// true)`: resolve the anim type's `CreateUnit.Owner` (when it has
    /// `CreateUnit=`) or `MakeInfantryOwner` (when `MakeInfantry=`), otherwise
    /// `Default`, over the invoker house as both the default and the invoker;
    /// assign the owner and, for `CreateUnit=`/`MakeInfantry=`, the owner's
    /// colour scheme as remap unless the owner is defeated. Used by the
    /// warhead debris hook's SHP animation arm.
    SetAnimOwnerHouseKind(Option<InternedId>),
    /// BuildingClass::DestructionEffects' frozen GetRemapColour result
    /// (`0x00441D37..0x00441D41`). Original441D2F requires a custom group;
    /// Ares441D25 ->441D37 assigns the result for ordinary types as well.
    ///
    /// RESIDUAL: AnimClass::Save (`0x004253B0`) finds no global index for
    /// this scheme, so Load (`0x00425280`) regenerates the palette by name and
    /// takes its scheme 0; a restored VERA anim keeps the owner's. Retail's
    /// only such anim, CANY04DM, has no 16..31 pixels and draws at full light.
    Remap(crate::sim::anim_class::AnimRemap),
}

/// What an Ares death-anim producer does after SetMakeInfOwner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AresMakeInfTail {
    None,
    /// InfantryClass_ReceiveDamage_InfantryVirus2 (10025F50, hook
    /// 0x51887B): an `invoker` MakeInfantryOwner clears the anim's
    /// LightConvert (`+0xD4 = 0`).
    ClearInvokerRemap,
    /// InfantryClass_ReceiveDamage_InfantryMutate (10025EB0, hook 0x518A96)
    /// resumes at 0x518AFF: the anim's MarkCellOccupancy (vt+0xF0).
    MarkCellOccupancy,
}

/// One SHP debris constructor boundary, after its list pick:
/// Techno702566 and Bullet469EAE. Spend the common identity before
/// constructor RNG, then admit synchronously before another piece picks.
/// Callback-disabled numeric fixtures retain the preconsumed packet seam.
pub(crate) fn emit_debris_anim(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    receiver_fixture: &ReceiverFixture,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &mut Houses,
    effect_anims: &EffectAnims,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    name: Option<&str>,
    coord: AnimWorldCoord,
    follow_up: Option<DeathAnimFollowUp>,
    anims: &mut Vec<ExplosionEffect>,
    kratos_owner_house: Option<InternedId>,
    kratos_creator: Option<u64>,
) -> Result<(), crate::util::native_x87::NativeX87Error> {
    let native_unique_id = next_native_runtime_id(&mut *native_unique_ids_slot);
    // The lookup matches the name in ASCII uppercase, on the stack.
    let config = name.and_then(|name| rules.art().anim_runtime_config(name));
    let mut draws = if let Some(config) = config {
        crate::sim::anim_class::anim_constructor_draws(config, coord, &mut *rng)?
    } else {
        crate::sim::anim_class::AnimConstructorDraws {
            native_unique_id: None,
            random_rate: None,
            bounce: None,
        }
    };
    draws.native_unique_id = Some(native_unique_id);
    if let Some(name) = name {
        emit_death_anim(
            object_placement_scope_depth,
            substrate,
            interner,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            rng,
            native_unique_ids_slot,
            lifecycle_test_events,
            receiver_fixture,
            sounds,
            projectiles,
            waves,
            houses,
            effect_anims,
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            alpha_shapes,
            rules,
            anims,
            name,
            DeathAnimSpawn {
                draws: Some(draws),
                follow_up,
                kratos_owner_house,
                kratos_creator,
                ..DeathAnimSpawn::at(coord, 0)
            },
        );
    }
    Ok(())
}

/// Native constructor call, or an explicit callback-disabled fixture's
/// packet. Production never carries these births to the consequence tail.
pub(crate) fn emit_death_anim(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    receiver_fixture: &ReceiverFixture,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &mut Houses,
    effect_anims: &EffectAnims,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    anims: &mut Vec<ExplosionEffect>,
    type_name: &str,
    spawn: DeathAnimSpawn,
) {
    let shp_name = interner.intern(type_name);
    let (rx, ry, sub_x, sub_y, z) = spawn.coord.to_cell_sub_z();
    let effect = ExplosionEffect {
        shp_name,
        rx,
        ry,
        sub_x,
        sub_y,
        z,
        world_z: spawn.coord.z,
        z_adjust: crate::sim::anim_class::COMBAT_EXPLOSION_Z_ADJUST,
        owner_house: None,
        kratos_creator: spawn.kratos_creator,
        death: Some(spawn),
    };
    if super::world_receiver::callbacks_enabled(receiver_fixture) {
        crate::sim::world::damage_consequences::admit_explosion_effect(
            object_placement_scope_depth,
            substrate,
            interner,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            rng,
            native_unique_ids_slot,
            lifecycle_test_events,
            sounds,
            projectiles,
            waves,
            houses,
            effect_anims,
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            alpha_shapes,
            rules,
            effect,
        );
    } else {
        anims.push(effect);
    }
}

/// One full Anim421EA0 constructor, reused by every death producer.
pub(crate) fn admit_death_anim(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &mut Houses,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    type_id: InternedId,
    spawn: DeathAnimSpawn,
) -> Option<crate::sim::anim_class::AnimId> {
    let (rx, ry, sub_x, sub_y, z) = spawn.coord.to_cell_sub_z();
    let descriptor = AnimClassSpawnDescriptor {
        delay: spawn.delay,
        loop_count: 1,
        draw_flags: DEATH_ANIM_DRAW_FLAGS,
        z_adjust: 0,
        reverse: false,
        ..AnimClassSpawnDescriptor::new(type_id, rx, ry, sub_x, sub_y, z)
    };
    let anim = match spawn_anim_at_world_with_constructor(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        descriptor,
        spawn.coord,
        spawn.draws.map_or(
            crate::sim::anim_class::AnimConstructorInput::Runtime,
            crate::sim::anim_class::AnimConstructorInput::Preconsumed,
        ),
    ) {
        Ok(anim) => anim,
        Err(error) => {
            log::debug!(
                "death anim [{}] did not construct: {error}",
                interner.resolve(type_id)
            );
            return None;
        }
    };
    if let Some(creator) = spawn.kratos_creator {
        substrate.set_anim_kratos_creator(anim, Some(creator));
    }
    match spawn.follow_up {
        None => {}
        Some(DeathAnimFollowUp::Owner(house)) => {
            substrate.set_anim_owner_house(anim, house);
        }
        Some(DeathAnimFollowUp::Mutate(house)) => {
            if let Some(house) = house {
                substrate.set_anim_owner_house(anim, house);
                substrate.anims.set_anim_house_remap(anim, house);
            }
            Simulation::anim_mark_cell_occupancy(&mut *substrate, &*resolved_terrain, anim);
        }
        Some(DeathAnimFollowUp::Remap(remap)) => {
            substrate.anims.set_anim_remap(anim, remap);
        }
        Some(DeathAnimFollowUp::SetAnimOwnerHouseKind(invoker)) => {
            assign_set_anim_owner_house_kind(
                &mut *substrate,
                &*interner,
                &mut *rng,
                &*houses,
                anim,
                type_id,
                rules,
                invoker,
                invoker,
                invoker,
                None,
                None,
            );
        }
        Some(DeathAnimFollowUp::AresMakeInfOwner {
            invoker,
            victim,
            killer,
            tail,
        }) => {
            let kind = ares_set_make_inf_owner(
                &mut *substrate,
                &*interner,
                &mut *rng,
                &mut *houses,
                anim,
                type_id,
                invoker,
                Some(victim),
                killer,
                rules,
            );
            match tail {
                AresMakeInfTail::None => {}
                AresMakeInfTail::ClearInvokerRemap => {
                    if kind == crate::rules::ares_warhead::HouseSelector::Invoker {
                        substrate.anims.clear_anim_remap(anim);
                    }
                }
                AresMakeInfTail::MarkCellOccupancy => {
                    Simulation::anim_mark_cell_occupancy(&mut *substrate, &*resolved_terrain, anim);
                }
            }
        }
    }
    if let Some(house) = spawn.kratos_owner_house {
        substrate.set_anim_owner_house(anim, house);
    }
    // Phobos `AnimTypeExt::ProcessDestroyAnims` (`Ext/AnimType/Body.cpp:52-70`)
    // gives the Unit `DestroyAnim` its owner, invoker and death-unit facts.
    // `SetAnimOwnerHouseKind(pAnim, pInvoker, pThis->Owner, true)` defaults
    // to the victim House; a `CreateUnit=` type overrides the owner kind, and
    // a `MakeInfantry=` type without it uses `MakeInfantryOwner`.
    if let Some((invoker, invoker_house)) = spawn.invoker {
        let victim = spawn.victim_house.or(Some(invoker_house));
        let config = interner.anim_type_config(type_id, rules);
        let inherit_death_facings =
            config.is_some_and(|config| config.phobos_create_unit_inherit_facings);
        let inherit_turret_facings =
            config.is_some_and(|config| config.phobos_create_unit_inherit_turret_facings);
        let _ = assign_set_anim_owner_house_kind(
            &mut *substrate,
            &*interner,
            &mut *rng,
            &*houses,
            anim,
            type_id,
            rules,
            victim,
            None,
            None,
            victim,
            victim,
        );
        substrate.set_anim_invoker(anim, Some(invoker), Some(invoker_house));
        substrate.set_anim_death_facts(
            anim,
            true,
            inherit_death_facings
                .then_some(spawn.death_facing)
                .flatten(),
            inherit_turret_facings && spawn.death_has_turret,
            inherit_turret_facings
                .then_some(spawn.death_turret_facing)
                .flatten(),
        );
    }
    Some(anim)
}

/// Phobos `AnimExt::SetAnimOwnerHouseKind`'s owner selector and remap choice.
fn phobos_anim_owner_kind(
    interner: &StringInterner,
    type_id: InternedId,
    rules: &RuleSet,
) -> (crate::rules::ares_warhead::HouseSelector, bool) {
    let config = interner.anim_type_config(type_id, rules);
    if let Some((selector, remap)) = config.and_then(|config| config.phobos_create_unit) {
        return (selector, remap);
    }
    if let Some(config) = config.filter(|config| config.make_infantry > -1) {
        return (config.phobos_make_infantry_owner, true);
    }
    (crate::rules::ares_warhead::HouseSelector::Default, false)
}

/// Apply one Phobos `SetAnimOwnerHouseKind` result to a just-admitted anim:
/// resolve the type's selector with `HouseExt::GetHouseKind` (drawing a house
/// for `Random` on the scenario RNG), assign it, and apply the owner's house
/// remap when the type asks and the owner is not defeated. `fallback_owner`
/// is the old `or(victim)` retention for the DestroyAnim path; the debris hook
/// leaves it `None`.
#[allow(clippy::too_many_arguments)]
fn assign_set_anim_owner_house_kind(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    rng: &mut SimRng,
    houses: &Houses,
    anim: crate::sim::anim_class::AnimId,
    type_id: InternedId,
    rules: &RuleSet,
    fallback: Option<InternedId>,
    invoker: Option<InternedId>,
    killer: Option<InternedId>,
    victim: Option<InternedId>,
    fallback_owner: Option<InternedId>,
) -> Option<InternedId> {
    let (selector, remap) = phobos_anim_owner_kind(interner, type_id, rules);
    let order = houses.order();
    let random_house = (selector == crate::rules::ares_warhead::HouseSelector::Random
        && !order.is_empty())
    .then(|| {
        let last = order.len() as i32 - 1;
        let index = rng.next_range_i32_inclusive(0, last);
        order.get(index as usize).copied()
    });
    let owner = house_kind(
        interner,
        houses,
        selector,
        fallback,
        invoker,
        killer,
        victim,
        rules,
        random_house.flatten(),
    )
    .or(fallback_owner);
    if let Some(owner) = owner {
        substrate.set_anim_owner_house(anim, owner);
        let defeated = houses.get(&owner).is_some_and(|state| state.is_defeated());
        if remap && !defeated {
            substrate.anims.set_anim_house_remap(anim, owner);
        }
    }
    owner
}

/// Ares AnimTypeExt::SetMakeInfOwner (installed 1000A5F0), after the
/// anim's constructor: HouseExt::GetHouseKind (10021310) of the type's
/// `MakeInfantryOwner` with random allowed (one Scenario
/// `RandomRanged(0, houses - 1)` for `random`) and no default. A House it
/// finds becomes the anim's owner (`+0x180`), and for a `MakeInfantry=`
/// type its colour scheme's Convert the anim's remap (`+0xD4`). Answers
/// the type's `MakeInfantryOwner`.
pub(crate) fn ares_set_make_inf_owner(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    rng: &mut SimRng,
    houses: &mut Houses,
    anim: crate::sim::anim_class::AnimId,
    type_id: InternedId,
    invoker: Option<InternedId>,
    victim: Option<InternedId>,
    killer: Option<InternedId>,
    rules: &RuleSet,
) -> crate::rules::ares_warhead::HouseSelector {
    use crate::rules::ares_warhead::HouseSelector;
    let (selector, make_infantry) = interner
        .anim_type_config(type_id, rules)
        .map_or((HouseSelector::Invoker, -1), |config| {
            (config.ares_make_infantry_owner, config.make_infantry)
        });
    let order = houses.order();
    let random_house = (selector == HouseSelector::Random && !order.is_empty()).then(|| {
        let last = order.len() as i32 - 1;
        let index = rng.next_range_i32_inclusive(0, last);
        order.get(index as usize).copied()
    });
    let Some(house) = house_kind(
        interner,
        &*houses,
        selector,
        None,
        invoker,
        killer,
        victim,
        rules,
        random_house.flatten(),
    ) else {
        return selector;
    };
    substrate.set_anim_owner_house(anim, house);
    if make_infantry > -1 {
        substrate.anims.set_anim_house_remap(anim, house);
    }
    selector
}

/// The shared low dropped-bomb water gate in Techno ReceiveDamage
/// (`0x00702232..0x0070227B`), Unit (`0x00737E78..0x00737EBA`) and
/// Infantry (`0x005181B5..0x00518200`). The bomb byte persists after
/// landing. GetHeight is relative to the live ground; the cell lookup
/// and the subsequent anims use raw Location, not GetCoords or floor Z.
/// Original instructions: `python -m tools.native_inspect disasm
/// 0x70222E --bytes 96` (also 0x737E78/260, 0x5181B5/255), supported
/// retail gamemd.
pub(crate) fn dropped_bomb_water_death_location(
    entities: &EntityStore,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    id: u64,
) -> Option<AnimWorldCoord> {
    let (entity, status) = entities.get_with_status(id)?;
    if crate::sim::movement::air_movement::current_fly_height(entity, status.on_bridge(), terrain)
        > 10
        || !entity.was_dropped_as_bomb()
    {
        return None;
    }
    let location = position_world_coord(&entity.position);
    (super::detonation_anim::land_at(
        terrain,
        shared_cell_dummy,
        super::ProjectileCoord::new(location.x, location.y, location.z),
    ) == i32::from(LandType::Water.as_index()))
    .then_some(AnimWorldCoord {
        x: location.x,
        y: location.y,
        z: location.z,
    })
}

/// Unit737EBA..737F6B, after the ship-sinking gate: Wake at Location,
/// then the last SplashList entry five leptons higher. Neither selection
/// draws RNG; each Anim421EA0 constructor runs before the next one.
pub(crate) fn unit_dropped_bomb_water_splash(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    receiver_fixture: &ReceiverFixture,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &mut Houses,
    effect_anims: &EffectAnims,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    id: u64,
    anims: &mut Vec<ExplosionEffect>,
) -> bool {
    let Some(coord) = dropped_bomb_water_death_location(
        &substrate.entities,
        resolved_terrain.as_ref(),
        shared_cell_dummy,
        id,
    ) else {
        return false;
    };
    emit_death_anim(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        receiver_fixture,
        sounds,
        projectiles,
        waves,
        houses,
        effect_anims,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        anims,
        &rules.general.wake.name,
        DeathAnimSpawn::at(coord, 0),
    );
    if let Some(splash) = rules.combat_damage.splash_list.last() {
        emit_death_anim(
            object_placement_scope_depth,
            substrate,
            interner,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            rng,
            native_unique_ids_slot,
            lifecycle_test_events,
            receiver_fixture,
            sounds,
            projectiles,
            waves,
            houses,
            effect_anims,
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            alpha_shapes,
            rules,
            anims,
            splash,
            DeathAnimSpawn::at(
                AnimWorldCoord {
                    z: coord.z.wrapping_add(5),
                    ..coord
                },
                0,
            ),
        );
    }
    true
}

/// The ship-sinking gate of the Unit NowDead block
/// (`UnitClass::ReceiveDamage @ 0x00737C90`, `0x00737DE2..0x00737E32`):
/// `Naval=` (`+0xCCE`), not `Underwater=` (`+0xD69`) or `Organic=`
/// (`+0xD97`), `Weight=` (`+0x370`) at least `ShipSinkingWeight=` (the
/// `FCOMP` skips on less or unordered), the unit's cell (`vt+0x1BC`) of
/// LandType water (`+0xEC == 2`), and not being warped (`+0x271`, set by
/// the Chronosphere at `0x0065F1F4` and the Teleport locomotor at
/// `0x00719579`/`0x007198DA`). Such a unit sinks and never reaches
/// `Death_Explosion`; `world::sinking` owns its retained lifetime. The shared
/// warp-in accessor reads both the Teleport and ChronoWarp state owners.
///
/// Phobos `0x737DE2` replaces only the stock type gate with
/// `UnitTypeExt::Sinkable` (per type, then `[General] Sinkable=`). Its
/// `GoOtherChecks` still requires the Water cell and a non-warping unit, so
/// those two remain here after the override. `Sinkable=no` suppresses a stock
/// deep-draught ship; `Sinkable=yes` lets a non-Naval or under-weight vehicle
/// sink.
pub(crate) fn unit_sinks_on_death(
    entities: &EntityStore,
    interner: &StringInterner,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    unit_id: u64,
) -> bool {
    let Some(entity) = entities.get(unit_id) else {
        return false;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return false;
    };
    let type_gate = object.naval && !object.underwater && !object.organic;
    let stock_sinks = type_gate && object.weight >= rules.general.ship_sinking_weight;
    // Phobos `UnitClass_ReceiveDamage_Sinkable` (0x737DE2) computes its
    // default with a strict `Weight >` comparison; the retail FCOMP gate
    // keeps `>=`. Choose the default per switch so a Phobos game matches the
    // extension without changing stock play.
    let phobos_default_sinks = type_gate && object.weight > rules.general.ship_sinking_weight;
    let sinks = if rules.phobos() {
        object
            .sinkable()
            .or(rules.general.sinkable)
            .unwrap_or(phobos_default_sinks)
    } else {
        stock_sinks
    };
    sinks
        && resolved_terrain.is_some_and(|terrain| {
            terrain
                .cell(entity.position.rx(), entity.position.ry())
                .is_some_and(|cell| cell.land_type == LandType::Water.as_index())
        })
        && !entity.is_warping_in()
}

impl Simulation {
    /// `UnitClass::Death_Explosion @ 0x00738680`: one `Explosion=` anim and
    /// then one `DestroyAnim=` at the Location. Each Next pick (7386A7,
    /// 73881D) is followed by its actual Anim constructor, also when a crash
    /// impact7461D1 calls this shared owner outside ReceiveDamage.
    pub(crate) fn unit_death_explosion(
        &mut self,
        rules: &RuleSet,
        unit_id: u64,
        anims: &mut Vec<ExplosionEffect>,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(entity) = self.substrate.entities.get(unit_id) else {
            return;
        };
        let Some(object) = self.object_type(entity.type_ref(), rules) else {
            return;
        };
        let owner_house = entity.owner();
        let death_facing = rules
            .phobos()
            .then(|| {
                self.substrate
                    .entities
                    .body_facing_byte(unit_id, self.session.binary_frame())
            })
            .flatten();
        let death_turret_facing = (rules.phobos() && object.has_turret)
            .then(|| {
                entity
                    .barrel_facing
                    .as_ref()
                    .map(|facing| facing.current(self.session.binary_frame()))
            })
            .flatten();
        let location = position_world_coord(&entity.position);
        let coord = AnimWorldCoord {
            x: location.x,
            y: location.y,
            z: location.z,
        };
        // `0x007386C3..0x007386FF`: an `Explodes=` unit, or one with the
        // EXPLODES veteran ability (`HasWeaponAbility(10)`, `0x0070D0D0`),
        // that has ammo (`Ammo=` -1 or Unit `+0x2FC` > 0) plays the last
        // `Explosion=` entry; the pick has been drawn already.
        let explodes = object.explodes
            || super::veterancy::has_weapon_ability(
                entity.veterancy.rank_kind(),
                object,
                Ability::Explodes,
            );
        let armed =
            object.ammo == -1 || entity.ammo().map_or(object.ammo, |ammo| ammo.current()) > 0;
        if !object.explosion_anims.is_empty() {
            let picked = pick_death_anim(&mut self.scenario_rng, &object.explosion_anims);
            let anim = if explodes && armed {
                object.explosion_anims.last().map_or(picked, String::as_str)
            } else {
                picked
            };
            emit_death_anim(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &self.receiver_fixture,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.houses,
                &self.effect_anims,
                &mut self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                &mut self.map.overlay_grid,
                &mut self.map.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                rules,
                anims,
                anim,
                DeathAnimSpawn::at(coord, 0),
            );
            // `0x00738749..0x007387FC` sums the stored ore's value into a
            // local nothing reads and calls the ShakeScreen stub
            // (`0x0048DED0`, a bare `RET`): no effect. Ares 3.0 1004BD90 (hook
            // 0x738749) puts the TiberiumExplosive blast there
            // (`sim::ares_tiberium`). It sits inside this block: with no
            // `Explosion=` entry, JLE `0x00738695` goes straight to
            // `0x00738801` and the hook never runs.
            if rules.ares()
                && let Some(blast) = ares_unit_tiberium_explosive(
                    &self.substrate.entities,
                    &self.substrate.miners,
                    &mut self.interner,
                    &self.session,
                    &self.map,
                    unit_id,
                    rules,
                )
            {
                if let Some((warhead, warhead_ref)) = blast.warhead {
                    // 1004BE4D..1004BE59: DamageArea(coord, sum, unit, warhead, 0, NULL).
                    let coord = blast.coord;
                    super::world_receiver::apply_area_damage(
                        self,
                        rules,
                        registry,
                        crate::sim::projectile::ProjectileCoord::new(coord.x, coord.y, coord.z),
                        blast.damage,
                        warhead,
                        false,
                        (unit_id, None, warhead_ref),
                        effects,
                    );
                }
                ares_tiberium_explosive_anim(
                    &mut self.substrate,
                    &mut self.interner,
                    &mut self.terrain_objects,
                    &self.ore_growth_config,
                    &mut self.ore_growth_state,
                    &self.session,
                    &self.object_placement_scope,
                    &mut self.scenario_rng,
                    &mut self.native_unique_ids,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &mut self.projectiles,
                    &mut self.waves,
                    &mut self.map,
                    &mut self.dirty_cells,
                    &mut self.alpha_shapes,
                    blast.coord,
                    rules,
                );
            }
        }
        if !object.destroy_anims.is_empty() {
            // Phobos `UnitClass_Destroy_DestroyAnim` (`0x738807`,
            // `Ext/Anim/Hooks.AnimCreateUnit.cpp:22-29`) replaces the stock
            // `Next() % count` pick with `AnimTypeExt::ProcessDestroyAnims`
            // (`Ext/AnimType/Body.cpp:15-43`).
            let anim = if rules.phobos() {
                let list = object.destroy_anims.as_slice();
                let random = object
                    .phobos_destroy_anim_random
                    .unwrap_or(rules.phobos_globals.destroy_anim_random);
                let index = if random {
                    if list.len() == 1 {
                        0
                    } else {
                        self.scenario_rng
                            .next_range_i32_inclusive(0, list.len() as i32 - 1)
                            as usize
                    }
                } else if list.len() >= 8 {
                    let last = list.len() - 1;
                    if list.len() % 2 == 0 {
                        (f64::from(death_facing.unwrap_or(0)) / 256.0 * last as f64) as usize
                    } else {
                        last
                    }
                } else {
                    0
                };
                &list[index]
            } else {
                pick_death_anim(&mut self.scenario_rng, &object.destroy_anims)
            };
            let spawn = if rules.phobos() {
                DeathAnimSpawn {
                    invoker: Some((unit_id, owner_house)),
                    victim_house: Some(owner_house),
                    death_facing,
                    death_has_turret: object.has_turret,
                    death_turret_facing,
                    ..DeathAnimSpawn::at(coord, 0)
                }
            } else {
                DeathAnimSpawn::at(coord, 0)
            };
            emit_death_anim(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &self.receiver_fixture,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.houses,
                &self.effect_anims,
                &mut self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                &mut self.map.overlay_grid,
                &mut self.map.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                rules,
                anims,
                anim,
                spawn,
            );
        }
    }
}

/// The Aircraft death arm (`0x0041661F..0x0041668A`): after the
/// allocation, one Scenario `Next()` (`0x00416649`) picks an `Explosion=`
/// anim at the aircraft's coordinate (vt+0xA4 `0x0041BDD0` returns
/// GetCoords), then its constructor runs inline. Aircraft play no `DestroyAnim=`.
pub fn aircraft_death_explosion(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    receiver_fixture: &ReceiverFixture,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &mut Houses,
    effect_anims: &EffectAnims,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    aircraft_id: u64,
    anims: &mut Vec<ExplosionEffect>,
) {
    let Some(entity) = substrate.entities.get(aircraft_id) else {
        return;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    if object.explosion_anims.is_empty() {
        return;
    }
    let location = position_world_coord(&entity.position);
    let anim = pick_death_anim(&mut *rng, &object.explosion_anims);
    emit_death_anim(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        receiver_fixture,
        sounds,
        projectiles,
        waves,
        houses,
        effect_anims,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        anims,
        anim,
        DeathAnimSpawn::at(
            AnimWorldCoord {
                x: location.x,
                y: location.y,
                z: location.z,
            },
            0,
        ),
    );
}

impl Simulation {
    /// `BuildingClass::DestructionEffects @ 0x004415F0` from its entry to its
    /// SpawnSurvivors call: the damage fires go out, the centre mark is
    /// committed through `commit_smudge`, each foundation cell (in the
    /// `vt+0x108(0)` list order) gets an `Explosion=` anim, the death fuse is
    /// armed, the origin corner gets a `DestroyAnim=` anim and the killing
    /// call's `ignore_defenses` becomes NoSurvivor.
    pub(crate) fn building_destruction_effects(
        &mut self,
        rules: &RuleSet,
        building_id: u64,
        ignore_defenses: bool,
        anims: &mut Vec<ExplosionEffect>,
        mut commit_smudge: impl FnMut(&mut Simulation, SmudgeSpawnRequest),
        effects: &mut FrameEffects<'_>,
    ) {
        // 1. `0x004415F9..0x00441617`.
        clear_building_damage_fire_slots(
            self.object_placement_scope_depth(),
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
            building_id,
            rules,
        );
        // Ares 3.0 10015A90 (hook 0x0044161C): the destroyed building shows
        // its production to nobody (`sim::spy_infiltration`).
        if rules.ares()
            && let Some(building) = self.substrate.entities.get_mut(building_id)
        {
            building.seldom.ares.display_production_to.clear();
        }
        // Ares Destroy_SensorArray10016CA0 (hook4416A2) removes an active
        // sensor array ahead of the gap and RevealToAll steps.
        if rules.ares() {
            ares_sensor_array_dispatch(
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.interner,
                &self.session,
                &mut self.fog,
                &mut self.lifecycle_outputs,
                &self.houses,
                &self.power_states,
                building_id,
                false,
                rules,
                Some(rules.overlay_registry()),
            );
            self.apply_call_follow_ups(rules, effects);
        }
        let Some((entity, hot)) = self.substrate.entities.get_with_hot(building_id) else {
            return;
        };
        if entity.category() != EntityCategory::Structure {
            return;
        }
        let Some(object) = self.object_type(entity.type_ref(), rules) else {
            return;
        };
        let (rx, ry, z) = (
            entity.position.rx(),
            entity.position.ry(),
            entity.position.z(),
        );
        let location = position_world_coord(&entity.position);
        let owner = entity.owner();
        let selling =
            hot.mission().effective().known() == Some(crate::sim::mission::MissionType::Selling);

        // 5. `0x00441702..0x0044172F`: a computer house's `RevealToAll=`
        // building releases its sight for the current house
        // (`ReReveal(0, 0, 1, PlayerPtr)`).
        if object.reveal_to_all
            && (self.session.execution_topology().is_lockstep()
                || !house_is_human_player(&self.session, &self.houses, owner))
        {
            //441718 excludes only this represented player's own building.
            rereveal_sight_to_current_house(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &mut self.substrate.discovery_follow_ups,
                &self.interner,
                &self.session,
                &mut self.fog,
                &self.house_alliances,
                &mut self.houses,
                &self.reveal_viewers,
                &self.map.path_grid,
                self.map.resolved_terrain.as_ref(),
                &mut self.dirty_cells,
                &mut self.power_states,
                &self.trigger_runtime,
                building_id,
                rules,
                true,
            );
        }

        // BuildingClass::DestructionEffects44173F..441779: after nested
        // Techno/contact deaths, before the centre mark. An empty per-type
        // DieSound selects the global, through750E20's copied-coordinate
        // pool (flags0), at Location+9C rather than the foundation centre.
        if super::world_receiver::callbacks_enabled(&self.receiver_fixture)
            && super::world_receiver::sound_enabled_in(&self.receiver_fixture)
            && object.die_sounds.is_empty()
            && let Some(sound_id) = rules
                .general
                .building_die_sound
                .as_deref()
                .filter(|name| !name.is_empty())
        {
            self.sound_events.emit(SimSoundEvent::VocAtCoord {
                sound_id: rules.sound_name(sound_id),
                coordinate: location,
                flags: 0,
            });
            effects.flush_sound(|| self.client_world(), rules);
        }

        // 7. `0x0044177E..0x004418E7`.
        commit_smudge(
            self,
            building_center_smudge_request(rx, ry, i32::from(z), &object.foundation),
        );

        // 8. `0x004418EC..0x00441A26`, per foundation cell: the cell centre
        // jittered by `0x0049F420` (one Scenario `Next`, radius 0x40) at the
        // building's Z, then `RandomRanged(0, 3)` for the delay and `Next`
        // for the type.
        if !object.explosion_anims.is_empty() {
            for (cell_rx, cell_ry) in
                crate::sim::crew_survival::foundation_cells(rx, ry, &object.foundation)
            {
                let (x, y) = super::inviso_scatter::random_direction_coord(
                    cell_grid(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        self.map.resolved_terrain.as_ref(),
                    ),
                    &mut self.scenario_rng,
                    i32::from(cell_rx) * 256 + 0x80,
                    i32::from(cell_ry) * 256 + 0x80,
                    CELL_EXPLOSION_SCATTER_LEPTONS,
                    super::inviso_scatter::RandomDirectionSnap::Preserve,
                );
                let delay = self.scenario_rng.next_range_u32_inclusive(0, 3) as u16;
                let anim = pick_death_anim(&mut self.scenario_rng, &object.explosion_anims);
                emit_death_anim(
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &mut self.interner,
                    &mut self.terrain_objects,
                    &self.ore_growth_config,
                    &mut self.ore_growth_state,
                    &self.session,
                    &mut self.scenario_rng,
                    &mut self.native_unique_ids,
                    &mut self.lifecycle_test_events,
                    &self.receiver_fixture,
                    &mut self.sound_events,
                    &mut self.projectiles,
                    &mut self.waves,
                    &mut self.houses,
                    &self.effect_anims,
                    &mut self.map.resolved_terrain,
                    &self.map.shared_cell_dummy,
                    &mut self.map.overlay_grid,
                    &mut self.map.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.alpha_shapes,
                    rules,
                    anims,
                    anim,
                    DeathAnimSpawn::at(
                        AnimWorldCoord {
                            x,
                            y,
                            z: location.z,
                        },
                        delay,
                    ),
                );
            }
        }

        // 9. BuildingDestructionEffects441A31..441B24, original gamemd.exe.
        // The literal direction table818CB8 visits N,E,S,W. Coord49F550
        // adds initialized49F3A0 lepton deltas to the building's Location and
        // keeps its height above ground: Z - ground(Location) + ground(step),
        // the Location's Map578080 first (49F587, 49F59C). GetCell and the
        // Anim both take that coordinate.
        if object.explodes {
            for direction in [0, 2, 4, 6] {
                let (dx, dy) = crate::util::direction_tables::LEPTON_DELTAS[direction];
                let (x, y) = (location.x.wrapping_add(dx), location.y.wrapping_add(dy));
                // Without terrain or for a slope past the table, the Z stays.
                let z = self
                    .map
                    .resolved_terrain
                    .as_ref()
                    .and_then(|terrain| {
                        let cells =
                            crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
                        let ground = |x, y| {
                            crate::sim::movement::ground_pose::query_ground_height(
                                &cells,
                                crate::sim::components::DriveCoord {
                                    x,
                                    y,
                                    z: location.z,
                                },
                            )
                            .ok()
                        };
                        let source = ground(location.x, location.y)?;
                        Some(ground(x, y)?.wrapping_add(location.z.wrapping_sub(source)))
                    })
                    .unwrap_or(location.z);
                let coord = AnimWorldCoord { x, y, z };
                let explosive = self.map.resolved_terrain.as_ref().is_some_and(|terrain| {
                    let cell = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain)
                        .lookup_world(coord.x, coord.y);
                    cell_overlay(
                        self.map.resolved_terrain.as_ref(),
                        self.map.overlay_grid.as_ref(),
                        cell,
                    )
                    .overlay_id
                    .and_then(|id| rules.overlay_registry().flags(id))
                    .is_some_and(|flags| flags.explodes)
                });
                if !explosive {
                    continue;
                }
                let delay = self.scenario_rng.next_range_u32_inclusive(1, 3) as u16 + 3;
                //427CB0 is find-only: orphan ART does not create a Type.
                //RESIDUAL: an unregistered literal produces index-1 at441AF3
                //and unchecked array[-1] at441B07/13. Safe Rust skips that
                //undefined access; it cannot invent a NULL-type constructor.
                if rules.anim_type_names.contains("FIRE3") {
                    emit_death_anim(
                        self.object_placement_scope_depth(),
                        &mut self.substrate,
                        &mut self.interner,
                        &mut self.terrain_objects,
                        &self.ore_growth_config,
                        &mut self.ore_growth_state,
                        &self.session,
                        &mut self.scenario_rng,
                        &mut self.native_unique_ids,
                        &mut self.lifecycle_test_events,
                        &self.receiver_fixture,
                        &mut self.sound_events,
                        &mut self.projectiles,
                        &mut self.waves,
                        &mut self.houses,
                        &self.effect_anims,
                        &mut self.map.resolved_terrain,
                        &self.map.shared_cell_dummy,
                        &mut self.map.overlay_grid,
                        &mut self.map.smudge_grid,
                        &mut self.dirty_cells,
                        &mut self.alpha_shapes,
                        rules,
                        anims,
                        "FIRE3",
                        DeathAnimSpawn::at(coord, delay),
                    );
                }
            }
        }

        // 10. Ares 3.0 BuildingClass_Destroy_Refinery (10023DA0, hook
        // 0x441B30) replaces the stock spill to 0x441C0C: the store leaves
        // the building and House, spilling with TiberiumSpill
        // (`sim::ares_tiberium_storage`), when the money takes its Ares form
        // (`RuleSet::ares_form`), as everything that fills the store. The
        // stock spill has no store to read without it.
        if rules.ares_form() {
            ares_destroy_refinery_storage(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &self.debug_tools,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.load_objects,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.lighting_sources,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.houses,
                &mut self.map,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                building_id,
                rules,
            );
        }

        // 12. `0x00441C3D..0x00441CA9`: the fuse (`+0x528`) restarts at the
        // frame, 0 long for an `Explodes=` type (TechnoType `+0xD15`) or a
        // building whose Get_Mission (vt+0x184, current else queued) is
        // Selling (0x13), else 8. ReceiveDamage then UnInits only a building
        // whose fuse has time left (`0x0044266B..0x00442690`); the others stay
        // alive at Health 0 until their Update retires them
        // (`0x00440072..0x004400F1`), their StageClass clock stopped: Rate 0
        // and a zero timer from the frame, Value kept (`0x00441C8F..0x00441CA9`).
        let outlives = object.explodes || selling;
        let frame = self.session.binary_frame() as i32;
        if let Some((building, stage)) = self.substrate.entities.get_mut_with_stage(building_id) {
            building
                .building
                .pending_c4_detonation
                .arm_destruction(frame, if outlives { 0 } else { 8 });
            if outlives {
                let value = stage.value();
                stage.restart(value, frame, 0);
            }
        }

        // 13. `0x00441CAC..0x00441D64`: the pick is drawn even when the entry
        // is empty; the coordinate is vt+0xAC (`0x00459EF0`, Location minus
        // 0x80 on X and Y). A custom-palette type's anim takes its scheme.
        if !object.destroy_anims.is_empty() {
            let anim = pick_death_anim(&mut self.scenario_rng, &object.destroy_anims);
            let (base, _) = crate::sim::movement::ground_pose::building_render_order_parts(
                crate::sim::components::DriveCoord {
                    x: location.x,
                    y: location.y,
                    z: location.z,
                },
                false,
                false,
            );
            let spawn = DeathAnimSpawn::at(
                AnimWorldCoord {
                    x: base.x,
                    y: base.y,
                    z: base.z,
                },
                0,
            );
            // Ares441D25 ->441D37 removes the DF0 gate, not the assignment.
            // GetRemapColour705D70 selects the actual loaded group, else the
            // house's ordinary scheme. TerrainPalette belongs to body DrawSHP
            // and does not alter this result. Freeze the resource identity now.
            let remap = if let Some(name) = rules.loaded_custom_palette_name(object) {
                Some(crate::sim::anim_class::AnimRemap::ExtraBuildingScheme {
                    house: owner,
                    palette: self.interner.intern(name),
                })
            } else if rules.ares() {
                Some(crate::sim::anim_class::AnimRemap::House(owner))
            } else {
                None
            };
            let follow_up = remap.map(DeathAnimFollowUp::Remap);
            emit_death_anim(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &self.receiver_fixture,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.houses,
                &self.effect_anims,
                &mut self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                &mut self.map.overlay_grid,
                &mut self.map.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                rules,
                anims,
                anim,
                DeathAnimSpawn { follow_up, ..spawn },
            );
        }
        // 14. `0x00441D69..0x00441EF6`: one `DestroyParticleSystems=` Smoke
        // system, owned by the building.
        construct_destroy_smoke(
            &mut self.substrate,
            &self.interner,
            &mut self.terrain_objects,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.lifecycle_test_events,
            &mut self.projectiles,
            &mut self.waves,
            &self.map.resolved_terrain,
            self.map.smudge_grid.as_ref(),
            &mut self.alpha_shapes,
            building_id,
            rules,
        );
        // `0x00441EFC..0x00441F0B`: after the Health 0 write (`0x00441F00`),
        // the killing call's IgnoreDefenses becomes NoSurvivor.
        if ignore_defenses && let Some(building) = self.substrate.entities.get_mut(building_id) {
            building.building.no_survivor.mark();
        }
    }
}

/// Phobos `TerrainTypeExt::PlayDestroyEffects` (`Ext/TerrainType/Body.cpp`),
/// reached by `TerrainClass_TakeDamage_NowDead_Add @ 0x0071BB2C`. It plays
/// `DestroySound=` positionally first, then constructs one `DestroyAnim=`
/// entry chosen by `ScenarioClass::Random.RandomRanged(0, len - 1)`. Only
/// the per-game Phobos switch consumes either field.
pub(crate) fn play_terrain_destroy_effects(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    receiver_fixture: &ReceiverFixture,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &mut Houses,
    effect_anims: &EffectAnims,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    type_name: &str,
    coord: AnimWorldCoord,
) {
    if !rules.phobos() {
        return;
    }
    let Some(terrain_type) = rules.terrain_object_type_case_insensitive(type_name) else {
        return;
    };
    let ext = &terrain_type.phobos_terrain_ext;
    if let Some(sound_id) = ext.destroy_sound.as_deref()
        && super::world_receiver::callbacks_enabled(receiver_fixture)
        && super::world_receiver::sound_enabled_in(receiver_fixture)
    {
        sounds.emit(SimSoundEvent::VocAtCoord {
            sound_id: rules.sound_name(sound_id),
            coordinate: crate::sim::components::DriveCoord {
                x: coord.x,
                y: coord.y,
                z: coord.z,
            },
            flags: 0,
        });
    }
    if ext.destroy_anim.is_empty() {
        return;
    }
    let Some(anim) = ext
        .destroy_anim
        .get(rng.next_range_i32_inclusive(0, ext.destroy_anim.len() as i32 - 1) as usize)
    else {
        return;
    };
    let anim = anim.clone();
    let mut anims = Vec::new();
    emit_death_anim(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        receiver_fixture,
        sounds,
        projectiles,
        waves,
        houses,
        effect_anims,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        &mut anims,
        &anim,
        DeathAnimSpawn::at(coord, 0),
    );
}

/// One Scenario `Next() % count` pick from a non-empty anim list.
pub(crate) fn pick_death_anim<'r>(rng: &mut SimRng, list: &'r [String]) -> &'r str {
    let index = (rng.next_u32() % list.len() as u32) as usize;
    &list[index]
}

/// `BuildingClass::DestructionEffects`' centre mark for a destroyed building.
pub(super) fn building_center_smudge_request(
    rx: u16,
    ry: u16,
    building_z: i32,
    foundation: &crate::rules::foundation::Foundation,
) -> SmudgeSpawnRequest {
    let (foundation_w, foundation_h) = foundation.dimensions();
    SmudgeSpawnRequest::BuildingCenter {
        rx,
        ry,
        building_z,
        foundation_w,
        foundation_h,
    }
}
