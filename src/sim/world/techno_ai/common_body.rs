//! The `TechnoClass::AI_Update` common body the per-category shell runs for
//! each live Techno: veterancy promotion, house and self heal, the target
//! drops and reach checks, the pre/post-mission bracket around the `+0xC4`
//! mission counter, and the passive-target clear on a mission change.

use super::FrameEffects;
use super::ObjectAiCtx;
use super::ObjectAiOutcome;
use super::ObjectSubstrate;
use super::Simulation;
use super::dispatch_foot_mission;
use super::passive_acquire_step;
use super::target_scan;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::anim_owner_coords;
use crate::sim::anim_class::destroy_anim;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::bounty::flush_bounty_display;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::capture_manager::capture_overload_aftermath;
use crate::sim::capture_manager::capture_overload_hit;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::veterancy;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::{EntitySlot, EntityStore};
use crate::sim::ext_modules::ModuleEvent;
use crate::sim::game_entity::GameEntity;
use crate::sim::game_entity::ares_surface_conversion;
use crate::sim::game_entity::update_ares_attach_effects;
use crate::sim::game_entity::update_ares_emp_operability;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionType;
use crate::sim::mission::authority::leave_target_represented;
use crate::sim::movement::foot_is_in_same_zone_as;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::HiddenOccupationGrid;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::particles::spawn::update_damage_spark_after_ai;
use crate::sim::power_system::PowerStates;
use crate::sim::powered_unit::stop_ares_deactivated_unit_driving;
use crate::sim::powered_unit::update_ares_operator_operability;
use crate::sim::projectile::ProjectileStore;
use crate::sim::radar_jammer::update_ares_radar_jammer;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::self_heal::{SelfHealArm, contributor_count, gain_arm};
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vehicle_theft::update_ares_driver_killed_mission;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::ActiveWaveLinks;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::CallFollowUps;
use crate::sim::world::ExpiryListeners;
use crate::sim::world::FrameChannel;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::WorldMap;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::shared_owned_by_current_house;
use crate::sim::world::lifecycle::update_techno_discovery_from_shroud;
use crate::sim::world::object_sound::object_ai_sounds;
use crate::sim::world::sim_frame_upkeep::record_unit_voice_visit;
use crate::sim::world::sim_house_ownership::owner_is_human;
use crate::sim::world::turret_rotate_sound::visit_turret_rotate_sound;
use crate::sim::world::world_orders::house_is_human_player;

/// The promotion detector of `TechnoClass::AI_Update @ 0x006FA054..0x006FA145`,
/// run once per live-object visit for every category (the common body is
/// reached from each leaf `AI`).
///
/// gamemd-derived: the rank cache (`+0x13C`) is compared with
/// `GetVeterancyLevel`; a crossing to elite seeds the flash timer (`+0xF0`,
/// `EliteFlashTimer`) for any owner and — for the local human's object — plays
/// `UpgradeEliteSound` positionally plus `EVA_UnitPromoted`; a crossing to
/// veteran plays `UpgradeVeteranSound` plus the EVA. The local-player gate is
/// the app layer's (`HouseClass::IsHumanPlayer @ 0x0050B6F0` is
/// `owner == g_PlayerPtr` in a skirmish). The flash's existing signed dword
/// counter is stepped later by4CC770 at6FAC4D, through flash_step; a
/// newly promoted object's timer therefore loses one on this same visit.
/// Ares replaces this whole block (`Simulation::update_ares_veterancy`).
/// The interner and the sound channel are written only by a promotion
/// (`util::forked`).
pub(super) struct VeterancyPromotionStep {
    pub(super) promotion: Option<crate::sim::combat::veterancy::Promotion>,
    /// Owner and new rank when the sampled rank changed and Phobos must play
    /// its promotion animation before the stock sound event and module event.
    pub(super) promote_anim: Option<(crate::sim::intern::InternedId, i8)>,
    pub(super) sound_event: Option<super::SimSoundEvent>,
}

fn veterancy_promotion_step(
    entities: &mut crate::sim::entity_store::EntityStore,
    interner: &mut crate::sim::intern::StringInterner,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> VeterancyPromotionStep {
    let empty = VeterancyPromotionStep {
        promotion: None,
        promote_anim: None,
        sound_event: None,
    };
    if !entities
        .get(id)
        .is_some_and(|entity| entity.veterancy.rank_changed())
    {
        return empty;
    }
    let Some(previous) = entities.get(id).map(|entity| entity.veterancy.rank_cache()) else {
        return empty;
    };
    let on_bridge = entities.on_bridge(id);
    let Some((promotion, level, owner, type_id, world)) = (|| {
        let (entity, flashing) = entities.get_mut_with_flashing(id)?;
        let promotion = entity
            .veterancy
            .sample_promotion(flashing, rules.general.elite_flash_timer);
        let level = entity.veterancy.rank_cache();
        let owner = entity.owner();
        // The promoted object's type is already interned on the entity; carry
        // it out so the accessibility line can name the game's own object
        // without a second lookup or a guessed translation. Transient fact
        // only.
        let type_id = entity.type_ref();
        let world =
            crate::sim::movement::ground_pose::object_location(entity, on_bridge, terrain).into();
        Some((promotion, level, owner, type_id, world))
    })() else {
        return empty;
    };
    // Phobos `TechnoClass_AI_PromoteAnim @ 0x6FA07A`: replaces the promotion
    // block's `GetRemainingLevel` call, so it runs on every sampled rank
    // change — demotions included — before the stock sound and flash arms.
    let promote_anim = (rules.phobos()
        && previous != crate::sim::combat::veterancy::LEVEL_UNSAMPLED
        && level != previous)
        .then_some((owner, level));
    let Some(promotion) = promotion else {
        return VeterancyPromotionStep {
            promotion: None,
            promote_anim,
            sound_event: None,
        };
    };
    let sound = match promotion {
        crate::sim::combat::veterancy::Promotion::Elite => {
            rules.general.upgrade_elite_sound.as_deref()
        }
        crate::sim::combat::veterancy::Promotion::Veteran => {
            rules.general.upgrade_veteran_sound.as_deref()
        }
    };
    let sound_id = sound.map(|name| interner.intern(name));
    VeterancyPromotionStep {
        promotion: Some(promotion),
        promote_anim,
        sound_event: Some(super::SimSoundEvent::UnitPromoted {
            owner,
            sound_id,
            type_id,
            world,
            eva: None,
        }),
    }
}

impl Simulation {
    /// [`show_promote_anim`] on this simulation's owners.
    pub(crate) fn show_promote_anim(
        &mut self,
        rules: &RuleSet,
        id: u64,
        owner: crate::sim::intern::InternedId,
        level: i8,
    ) {
        show_promote_anim(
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
            &mut self.sound_events,
            &mut self.projectiles,
            &mut self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            &mut self.map.overlay_grid,
            &mut self.map.smudge_grid,
            &mut self.dirty_cells,
            &mut self.alpha_shapes,
            rules,
            &self.houses,
            id,
            owner,
            level,
        );
    }
}

/// Phobos `TechnoExt::ShowPromoteAnim` (`Ext/Techno/Body.Visuals.cpp:863-874`)
/// from the `TechnoClass_AI_PromoteAnim @ 0x6FA07A` hook. A non-empty type
/// list replaces the `[AudioVisual]` fallback of its tier; the veteran list
/// plays only at `Rank::Veteran`, the elite list is the `else` arm for every
/// other tier (including demotions and an empty veteran list).
#[allow(clippy::too_many_arguments)]
pub(crate) fn show_promote_anim(
    object_placement_scope_depth: u32,
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &mut crate::sim::terrain_object::TerrainObjectStore,
    ore_growth_config: &crate::sim::ore_growth::OreGrowthConfig,
    ore_growth_state: &mut crate::sim::ore_growth::OreGrowthState,
    session: &crate::sim::scenario_session::ScenarioSession,
    scenario_rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<crate::sim::native_identity::NativeUniqueIdCursor>,
    lifecycle_test_events: &mut crate::sim::world::gated::LifecycleTestEvents,
    sound_events: &mut crate::sim::world::FrameChannel<super::SimSoundEvent>,
    projectiles: &mut crate::sim::projectile::ProjectileStore,
    resolved_terrain: &mut Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &crate::map::resolved_terrain::SharedCellDummy,
    overlay_grid: &mut Option<crate::sim::overlay_grid::OverlayGrid>,
    smudge_grid_slot: &mut Option<crate::sim::smudge_grid::SmudgeGrid>,
    dirty_cells: &mut crate::sim::dirty_cells::DirtyCells,
    alpha_shapes: &mut crate::sim::world::AlphaShapes,
    rules: &RuleSet,
    houses: &crate::sim::houses::Houses,
    id: u64,
    owner: crate::sim::intern::InternedId,
    level: i8,
) {
    use crate::sim::combat::veterancy::LEVEL_VETERAN;

    let on_bridge = substrate.entities.on_bridge(id);
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    let globals = &rules.phobos_promote_globals;
    let veteran = if object.phobos_promote_veteran_animation.is_empty() {
        &globals.veteran_animation
    } else {
        &object.phobos_promote_veteran_animation
    };
    let elite = if object.phobos_promote_elite_animation.is_empty() {
        &globals.elite_animation
    } else {
        &object.phobos_promote_elite_animation
    };
    let chosen = if level == LEVEL_VETERAN && !veteran.is_empty() {
        veteran
    } else if !elite.is_empty() {
        elite
    } else {
        return;
    };
    let world = crate::sim::movement::ground_pose::object_get_coords(
        entity,
        on_bridge,
        resolved_terrain.as_ref(),
    );
    let Some(type_name) =
        crate::sim::anim_class::pick_random_anim_type(interner, scenario_rng, rules, chosen)
    else {
        return;
    };
    let _ = crate::sim::anim_class::spawn::spawn_owned_anim(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        scenario_rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sound_events,
        projectiles,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        houses,
        type_name,
        crate::sim::anim_class::AnimWorldCoord {
            x: world.x,
            y: world.y,
            z: world.z,
        },
        0,
        0x600,
        Some(owner),
        Some(id),
        Some(id),
    );
}

/// The house self-heal pulse of `TechnoClass::AI_Update`, read from the
/// disassembly. It is a second, independent heal beside [`self_heal_step`]'s
/// per-object `+1`, and it has **two arms** in one `AI_Update` body:
///
/// ```text
/// // units: 0x6FA7D2..0x6FA857
/// if (Type->Organic(+0xD97) != 0) goto infantry arm;
/// if (bl != 0) return;
/// if (Frame % Rules->SelfHealUnitFrames(+0x38)) return;
/// if (!House->HasUnitSelfHeal()) return;          // 0x0050D9D0: +0x168 > 0
/// step = House->GetUnitSelfHealStep();            // 0x0050D9F0: (+0x3C) * +0x168
/// Health += min(step, Strength - Health);         // then the smoke tail
///
/// // infantry: 0x6FA8C8..0x6FA93E
/// if (Type->Organic(+0xD97) == 0) return;
/// if (bl != 0) return;
/// if (Frame % Rules->SelfHealInfantryFrames(+0x30)) return;
/// if (!House->HasInfantrySelfHeal()) return;      // 0x0050D9C0: +0x164 > 0
/// step = House->GetInfSelfHealStep();             // 0x0050D9E0: (+0x34) * +0x164
/// Health += min(step, Strength - Health);
/// ```
///
/// `+0xD97` is `Organic=`, which the InfantryType constructor stores
/// (`0x00523911`) and the other classes leave clear, so the first arm serves
/// non-organic Units off the house unit count `UnitsGainSelfHeal` feeds,
/// and the second serves Infantry and organic Units off the infantry count
/// `InfantryGainSelfHeal` feeds. Both run after the per-object pulse and before
/// the cloak tick (`vt+0x410` at `0x006FA946`), so a same-frame heal is visible
/// to the cloak's health branch.
///
/// The unit arm's tail after the add (`0x6FA85A..0x6FA89D`) retires the damage
/// smoke when the object holds one; [`Simulation::retire_damage_smoke_after_self_heal`]
/// is that owner, shared with [`house_heal_arm`] and [`self_heal_step`].
pub fn house_self_heal_step(
    interner: &StringInterner,
    session: &ScenarioSession,
    substrate: &mut ObjectSubstrate,
    houses: &Houses,
    alliances: &HouseAlliances,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    // Phobos TechnoClass_AI_SelfHealGain (hook 0x6FA793) replaces both stock
    // arms with one ApplyGainedSelfHeal call; stock play keeps the exact two
    // arms below.
    if rules.phobos() {
        return phobos_house_self_heal_step(
            interner,
            session,
            substrate,
            houses,
            alliances,
            resolved_terrain,
            id,
            rules,
        );
    }

    house_heal_arm(
        interner,
        session,
        substrate,
        houses,
        resolved_terrain,
        id,
        rules,
        false,
    );
    house_heal_arm(
        interner,
        session,
        substrate,
        houses,
        resolved_terrain,
        id,
        rules,
        true,
    );
    false
}

/// `TechnoExt::ApplyGainedSelfHeal` (`Body.Update.cpp`), the one pulse Phobos
/// installs at hook `0x6FA793` in place of both stock arms. Unlike the stock
/// gate it applies to any Techno whose `SelfHealGainType` selects an arm,
/// counts every contributing building (not 0/1), and clamps through the
/// optional `[General] …GainSelfHealCap` values.
fn phobos_house_self_heal_step(
    interner: &StringInterner,
    session: &ScenarioSession,
    substrate: &mut ObjectSubstrate,
    houses: &Houses,
    alliances: &HouseAlliances,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some((entity, core)) = substrate.entities.get_with_core(id) else {
        return false;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return false;
    };
    let Some(arm) = gain_arm(object) else {
        return false;
    };
    let entity_health = core.health();
    let health = entity_health.current();
    if health <= 0 {
        return false;
    }
    let deficit = object.strength.wrapping_sub(health);
    if deficit <= 0 {
        return false;
    }
    // `CurrentFrame % …Frames`: a zero or MIN/-1 period traps in native; VERA
    // treats such authored data as never due, as the stock path does.
    if (session.binary_frame() as i32).checked_rem(arm.frames(rules)) != Some(0) {
        return false;
    }
    let cap = match arm {
        SelfHealArm::Infantry => rules.general.infantry_gain_self_heal_cap,
        SelfHealArm::Units => rules.general.units_gain_self_heal_cap,
    }
    .map(|value| value.max(1));
    let count = contributor_count(
        interner,
        session,
        houses,
        alliances,
        entity.owner(),
        arm,
        rules,
        cap,
    );
    let mut amount = arm.amount(rules).wrapping_mul(count);
    if amount == 0 {
        return false;
    }
    if amount >= deficit {
        amount = deficit;
    }
    let is_building = entity.category().is_structure();
    let was_damaged = entity_health.compare_ratio(object.strength, rules.general.condition_yellow)
        != crate::util::native_x87::MaskedX87Ordering::Greater;
    if let Some(health) = substrate.entities.health_mut(id) {
        health.heal(amount);
    }
    let tail = was_damaged
        && Simulation::retire_damage_smoke_after_self_heal(
            interner,
            substrate,
            resolved_terrain,
            id,
            rules,
        );
    // Phobos `TechnoExt::ApplyGainedSelfHeal` (`Body.Update.cpp`): a building
    // that crosses ConditionYellow (or sits below -10 leptons) calls
    // `ToggleDamagedAnims(false)` after `Mark(Change)`. VERA's renderer reads
    // building_art every frame, so the art refresh carries the native mark.
    tail && is_building
}

/// One arm of [`house_self_heal_step`]. `infantry` selects the hospital arm:
/// its own class admission, frame key, house counter, amount key and predicate.
///
/// Admission, straight from `TechnoClass::AI_Update` (`0x006F9E50`):
///
/// ```text
/// 6FA7B9  cmp eax,1 ; jne 6FA8A2     ; the units arm is Unit-only
/// 6FA7D2  test cl,cl ; jne 6FA8A2    ; and skips an organic type (+0xD97)
/// 6FA7DA  test bl,bl ; jne 6FA8A2    ; and an at/over-strength or zero-Health object
/// 6FA8A9  cmp eax,0Fh ; je 6FA8D2    ; Infantry takes the hospital arm directly ...
/// 6FA8B5  cmp eax,1 ; jne 6FA941     ; ... which otherwise needs a Unit ...
/// 6FA8CE  test cl,cl ; je 6FA941     ; ... whose type is organic
/// 6FA8D2  test bl,bl ; jne 6FA941    ; the same guard as the units arm
/// ```
///
/// Only Infantry and Unit reach either arm — a Structure or an Aircraft
/// house-heals nothing, whatever its type's `Organic` says — and an
/// `Organic=no` Infantry still takes the hospital arm, because the Infantry
/// test at `0x6FA8A9` precedes the `Organic` read at `0x6FA8CE`.
///
/// `bl` is built at `0x006FA79A..0x006FA7B0` (`ebp` is zeroed at `0x006F9E58`):
/// it is set when `Health >= Type+0xA0` (`0x006FA7A2`, `jl` past the set) or when
/// `Health == 0` (`0x006FA7AC`), and either arm leaves before its heal block.
fn house_heal_arm(
    interner: &StringInterner,
    session: &ScenarioSession,
    substrate: &mut ObjectSubstrate,
    houses: &Houses,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
    infantry: bool,
) {
    // The frame test reads only the frame and Rules, so it goes first
    // (VERA-only order; [`house_heal_count`] repeats it).
    if !house_heal_arm_frame(session.binary_frame(), rules, infantry) {
        return;
    }
    let Some((entity, core)) = substrate.entities.get_with_core(id) else {
        return;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    let strength = object.strength;
    let Some(count) = house_heal_count(
        houses,
        entity,
        core.health(),
        object,
        session.binary_frame(),
        rules,
        infantry,
    ) else {
        return;
    };
    let amount = if infantry {
        rules.general.self_heal_infantry_amount
    } else {
        rules.general.self_heal_unit_amount
    };
    let step = amount.wrapping_mul(count);
    let Some(health) = substrate.entities.health_mut(id) else {
        return;
    };
    let missing = strength.wrapping_sub(health.current());
    let heal = if step < missing { step } else { missing };
    health.heal(heal);
    // Only the unit arm carries the damage-smoke tail before the cloak tick;
    // the infantry arm rejoins the common flow at 0x006FA941.
    if !infantry {
        Simulation::retire_damage_smoke_after_self_heal(
            interner,
            substrate,
            resolved_terrain,
            id,
            rules,
        );
    }
}

/// The house count [`house_heal_arm`]'s `infantry` arm heals `entity` (of
/// type `object`) by at `frame`, or `None` when the arm passes it by. It only
/// reads, so a steady object's visit asks it too (`world::steady_ai`).
fn house_heal_count(
    houses: &Houses,
    entity: &GameEntity,
    health: crate::sim::combat::Health,
    object: &crate::rules::object_type::ObjectType,
    frame: u32,
    rules: &RuleSet,
    infantry: bool,
) -> Option<i32> {
    let unit = entity.category().is_unit();
    let admitted = if infantry {
        entity.category().is_infantry() || (unit && object.organic)
    } else {
        unit && !object.organic
    };
    let health = health.current();
    if !admitted || health >= object.strength || health == 0 {
        return None;
    }
    if !house_heal_arm_frame(frame, rules, infantry) {
        return None;
    }
    let count = houses.get(&entity.owner()).map_or(0, |house| {
        if infantry {
            house.self_heal_infantry()
        } else {
            house.self_heal_units()
        }
    });
    (count > 0).then_some(count)
}

/// Whether `frame` is a heal frame of [`house_heal_arm`]'s `infantry` arm
/// (`Frame % Rules->SelfHeal…Frames`).
fn house_heal_arm_frame(frame: u32, rules: &RuleSet, infantry: bool) -> bool {
    let interval = if infantry {
        rules.general.self_heal_infantry_frames
    } else {
        rules.general.self_heal_unit_frames
    };
    // Original6FA7EE/6FA8E2 divides before testing the House count. Missing
    // keys retain constructor1000. gamemd traps there on an authored period0
    // (and signed MIN/-1); VERA carries on: such a period is never due.
    (frame as i32).checked_rem(interval) == Some(0)
}

/// Whether `frame` is a heal frame of either arm of
/// [`house_self_heal_step`], which reads nothing else.
pub(in crate::sim::world) fn house_heal_frame(frame: u32, rules: &RuleSet) -> bool {
    house_heal_arm_frame(frame, rules, false) || house_heal_arm_frame(frame, rules, true)
}

/// A pulse can make an otherwise steady unit need its full visit.
/// Ares has per-type and combat timers and keeps those visits live.
#[derive(Clone, Copy)]
pub(in crate::sim::world) struct Healing {
    pub(in crate::sim::world) house: bool,
    pub(in crate::sim::world) personal: bool,
}

impl Healing {
    pub(in crate::sim::world) fn at(frame: u32, rules: &RuleSet) -> Self {
        Self {
            house: house_heal_frame(frame, rules),
            personal: !rules.ares() && repair_pulse(frame, rules),
        }
    }

    pub(in crate::sim::world) fn due(self) -> bool {
        self.house || self.personal
    }
}

fn repair_pulse(frame: u32, rules: &RuleSet) -> bool {
    veterancy::self_heal_frame(
        frame,
        veterancy::self_heal_interval_frames(rules.general.repair_rate_minutes),
    )
}

/// Whether either arm of [`house_self_heal_step`] heals `entity` (of type
/// `object`) at `frame`. It only reads, so a steady object's visit asks it
/// too (`world::steady_ai`).
pub(in crate::sim::world) fn house_heals(
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    alliances: &HouseAlliances,
    entity: &GameEntity,
    health: crate::sim::combat::Health,
    object: &crate::rules::object_type::ObjectType,
    frame: u32,
    rules: &RuleSet,
) -> bool {
    if rules.phobos() {
        let Some(arm) = gain_arm(object) else {
            return false;
        };
        if (frame as i32).checked_rem(arm.frames(rules)) != Some(0) {
            return false;
        }
        let health = health.current();
        if health == 0 || health >= object.strength {
            return false;
        }
        return contributor_count(
            interner,
            session,
            houses,
            alliances,
            entity.owner(),
            arm,
            rules,
            None,
        ) > 0;
    }
    [false, true].into_iter().any(|infantry| {
        house_heal_count(houses, entity, health, object, frame, rules, infantry).is_some()
    })
}

/// VERA's Extra Upgrade Crates: the Healing crates of the occupants and
/// passengers `host` holds, healed through it ([`self_heal_step`]).
fn heal_upgraded_riders(
    interner: &StringInterner,
    substrate: &mut ObjectSubstrate,
    host: u64,
    rules: &RuleSet,
) {
    let Some(entity) = substrate.entities.get(host) else {
        return;
    };
    let mut riders: Vec<u64> = entity.passenger_role().occupants().ids().to_vec();
    if let Some(cargo) = entity.passenger_role().cargo() {
        riders.extend_from_slice(cargo.passengers());
    }
    for rider in riders {
        let Some((rider, health)) = substrate.entities.get_mut_with_health(rider) else {
            continue;
        };
        let Some(strength) = interner
            .object_type(rider.type_ref(), rules)
            .map(|object| object.strength)
        else {
            continue;
        };
        let current = health.current();
        let amount = rider.seldom.crate_multipliers.heal_amount(strength);
        if amount > 0 && current > 0 && current < strength {
            health.heal(amount.min(strength - current));
        }
    }
}

/// The self-heal pulse of `TechnoClass::AI_Update @ 0x006FA743..0x006FA757`:
/// when the eligibility virtual (`vtable+0x294` → `FUN_0070BE80`) holds,
/// `Health += 1` — a raw `INC` on `+0x6C`, no amount key. Ares adds its
/// `SelfHealing.*` amount instead.
///
/// The reached tail marks attached smoke done above ConditionYellow, retaining
/// the pointer until expiry. The stock body leaves Building+6E6 and animation
/// slots unchanged; when Phobos is on, the `0x6FA781` bugfix hook calls
/// `ToggleDamagedAnims(false)` after this tail. Returns whether that hook
/// applies (Phobos on, building, tail); the caller runs it.
/// Original corpus: building_art_transition.json. After non-Greater health,
/// virtual1C8 is Object GetHeight5F5F40, which also retires smoke below -10
/// leptons relative to the live ground surface and explicit OnBridge offset.
pub(super) fn self_heal_step(
    interner: &StringInterner,
    session: &ScenarioSession,
    substrate: &mut ObjectSubstrate,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    // VERA's Extra Upgrade Crates heal their Healing crates' share every
    // `HEAL_PERIOD` frames. Riders in limbo (garrison occupants,
    // passengers) get no update of their own: their host heals them.
    let crate_heal_frame = session.extra_upgrade_crates()
        && session.binary_frame() % crate::sim::crates::HEAL_PERIOD == 0;
    if crate_heal_frame {
        heal_upgraded_riders(interner, substrate, id, rules);
    }
    let Some((entity, core)) = substrate.entities.get_with_core(id) else {
        return false;
    };
    let entity_health = core.health();
    // As `rules.object(name)` answers; an id the interner never made names
    // nothing.
    let Some(object) = interner
        .try_resolve(entity.type_ref())
        .and_then(|_| interner.object_type(entity.type_ref(), rules))
    else {
        return false;
    };
    // Ares 3.0 1004B820 (hook 0x6FA743) adds GetSelfHealAmount (10044E80)
    // in place of the eligibility virtual and its `+1`.
    let amount = if rules.ares() {
        crate::sim::combat::veterancy::ares_self_heal_amount(
            entity,
            entity_health,
            object,
            session.binary_frame() as i32,
            rules.general.repair_rate_minutes,
        )
    } else {
        i32::from(
            veterancy::needs_self_heal(entity, entity_health, object)
                && repair_pulse(session.binary_frame(), rules),
        )
    };
    let crate_heal = if crate_heal_frame {
        entity.seldom.crate_multipliers.heal_amount(object.strength)
    } else {
        0
    };
    let amount = crate::sim::crates::with_crate_heal(
        amount,
        crate_heal,
        entity_health.current(),
        object.strength,
    );
    if amount == 0 {
        return false;
    }
    let is_building = entity.category().is_structure();
    if let Some(health) = substrate.entities.health_mut(id) {
        health.heal(amount);
    }
    let tail = Simulation::retire_damage_smoke_after_self_heal(
        interner,
        substrate,
        resolved_terrain,
        id,
        rules,
    );
    rules.phobos() && is_building && tail
}

/// `AircraftClass::AI @ 0x00414D2C..0x00414D4B`: a Target whose vt+0x54
/// answers true (IsHighFlying: Object `0x005F6B90`, Aircraft `0x0041B920`,
/// [`is_high_flying`](crate::sim::movement::air_movement::is_high_flying))
/// is dropped every frame through `Assign_Target(NULL)` (vt+0x3C8), and the
/// cloaked-target test below is skipped (`JMP 0x00414DA1`). Returns whether
/// it dropped one. A Cell's slot (`0x00410530`) answers false, and so does a
/// Terrain object on the ground.
pub(super) fn drop_airborne_target_step(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(crate::sim::combat::TargetKind::Entity(target_id)) = entities.attack_target_of(id)
    else {
        return false;
    };
    if !entities
        .get_with_status(target_id)
        .is_some_and(|(target, target_status)| {
            crate::sim::movement::air_movement::is_high_flying(
                target,
                target_status,
                terrain,
                Some((rules, interner)),
            )
        })
    {
        return false;
    }
    let _ = leave_target_represented(
        entities,
        call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        id,
        None,
        rules,
        false,
    );
    true
}

/// `AircraftClass::AI @ 0x00414D4D..0x00414DA1`, read from the disassembly:
///
/// ```text
/// T = Target(+0x2B4);
/// if (T && (T->flags & 1) && !IsAlliedWith(myOwner, T)
///       && T->CloakState(+0x220) == 2
///       && !T->vt+0x32C(myOwner))                 // IsSensedByHouse
///     Assign_Target(NULL);
/// ```
///
/// The alliance is the aircraft's house asking (`0x00414D63`,
/// `HouseClass::IsAlliedWith(ObjectClass*) @ 0x004F9AF0`).
///
/// Aircraft alone re-test this every tick, so a Harrier loses its lock the
/// moment its house's sensor coverage of a submerged target lapses — the ground
/// units around it keep theirs until their own scan cadence comes round.
/// (`vt+0x32C` at `0x0070D460` has no function boundary in the database; the
/// body reads the sensor count for the passed house at the object's own cell,
/// and returns false for a null house.)
pub(super) fn drop_unsensed_cloaked_target_step(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    rules: &RuleSet,
) {
    let Some(entity) = entities.get(id) else {
        return;
    };
    let Some(crate::sim::combat::TargetKind::Entity(target_id)) = entities.attack_target_of(id)
    else {
        return;
    };
    let owner = entity.owner();
    let Some(target) = entities.get(target_id) else {
        return;
    };
    if !entities
        .cloak(target_id)
        .is_some_and(|cloak| cloak.is_fully_cloaked())
    {
        return;
    }
    let target_cell = (target.position.rx(), target.position.ry());
    if alliances.is_allied(interner, owner, target.owner()) {
        return;
    }
    if fog.has_sensor_for_house(owner, target_cell.0, target_cell.1) {
        return;
    }
    let _ = leave_target_represented(
        entities,
        call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        id,
        None,
        rules,
        false,
    );
}

/// Tick the common `+0xC4` per-mission AI counter once per object visit
/// (`0x006FA646..0x006FA64F`), then enter `MissionClass::AI @ 0x005B3060`
/// (`0x006FA655`), whose first call is `ObjectClass::AI`'s sound block.
///
/// Returns false only when the fall failed. An object the fall kills (a unit
/// on a destroyed bridge) runs on: `MissionClass::AI` skips its handler on
/// IsAlive and Health (`0x005B306C`, `0x005B30A7`), but `AI_Update` still
/// runs the passive scan (`0x006FA65A..0x006FA6EE`), the bomb tick
/// (`0x006FA6F5..0x006FA712`) and the Slave and Capture managers
/// (`0x006FA717..0x006FA730`) before its IsAlive test at `0x006FA735`.
pub(super) fn mission_counter_step(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
    outcome: &mut ObjectAiOutcome,
) -> bool {
    sim.substrate.entities.count_mission_ai_visit(id);
    // Ares' `ObjectClass_Update_AlphaLight` hooks ObjectClass::AI's entry;
    // Phobos `NoAlphaImageOnBuildup=yes` also relies on `update_alpha_shape`
    // to create a building's glow after Construction ends even when Ares is off.
    if rules.ares() || rules.phobos() {
        sim.update_alpha_shape(id, crate::sim::world::substrate::ObjectKind::Entity, rules);
    }
    // The sound block (`0x005F3E78..0x005F3F0C`) runs before the fall block
    // (`0x005F3F11`), so a faller its landing kills still plays its sounds.
    object_ai_sounds(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &mut sim.sound_events,
        &sim.object_custom_sounds,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &sim.super_weapons,
        id,
        rules,
        &mut ctx.effects,
    );
    // A quiet unit is not falling (`world::quiet_units`).
    if sim.quiet(id) {
        return true;
    }
    match sim.object_ai_fall(id, rules, ctx.overlay_registry, &mut ctx.effects) {
        Ok(landed) => {
            outcome.landed |= landed;
        }
        Err(error) => {
            outcome.frame_error = Some(error);
            return false;
        }
    }
    true
}

// ===== TechnoClass common-body bracket =====
//
// Per live Unit, gamemd's `TechnoClass::AI_Update` body is one contiguous
// bracket: pre-mission block -> +0xC4/Mission work -> post-mission block, with
// two IsAlive early-returns (after the pre-block, after dispatch). The mission
// work at the dispatch point increments the counter and runs absorbed mission
// handlers. The Unit/Infantry entry Ready/Commence precedes this bracket;
// post-movement promotion stays with the corresponding leaf owner.

/// `ObjectClass+0x90` IsAlive ([`GameEntity::is_object_alive`]), which
/// `TechnoClass::AI_Update` tests after the rocking update when `vt+0x298`
/// answers true (`0x006FA23C`) and again after the bomb and the managers
/// (`0x006FA735`), and `UnitClass::AI` before its fire update (`0x007365BB`).
/// A crashing wreck, an infantry corpse on its death sequence and an authored
/// zero-HP building keep it at Health 0: none may skip its terminal AI by
/// deriving this flag from Health.
/// `MissionClass::AI`'s gate ([`GameEntity::mission_handler_due`]) still
/// requires positive Health.
///
/// [`GameEntity::is_object_alive`]: crate::sim::game_entity::GameEntity::is_object_alive
/// [`GameEntity::mission_handler_due`]: crate::sim::game_entity::GameEntity::mission_handler_due
pub(crate) fn ai_alive(substrate: &ObjectSubstrate, id: u64) -> bool {
    substrate.entities.is_object_alive(id)
}

/// `TechnoClass::AI_Update`'s leading common steps, in native order: the
/// Gattling loop position (`0x006F9EA8`), Iron Curtain tint stage
/// (`0x006F9EAF`, [`iron_tint_step`]), the berserk
/// countdown (`0x006F9F0D`, [`berserk_step`]), the
/// promotion sample (`0x006FA054`) and drain blocks (`0x006FA14B..0x006FA224`),
/// followed by rocking, target validity, charge turret and the Door clock.
/// Returns false when rocking destroyed the object. Managers, self-healing
/// and cloak belong to [`techno_after_acquisition`], after mission dispatch
/// and passive targeting, rather than this pre-mission block.
pub(super) fn techno_common_steps(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
    turret_rotate_sample: Option<bool>,
) -> bool {
    // Ares TechnoClass_Update1004B348..1004B397 converts for the current
    // surface before the same visit updates self-attached effects1004B434.
    // The hook reads the type before converting and keeps it for the
    // PassengerTurret step after.
    if rules.ares() {
        let hook_type = sim
            .substrate
            .entities
            .get(id)
            .map(|entity| entity.type_ref());
        if let Some(target) =
            ares_surface_conversion(&sim.substrate.entities, &sim.interner, &sim.map, id, rules)
        {
            sim.convert_techno_type(id, &target, rules, effects);
        }
        if let Some(object) =
            hook_type.and_then(|type_ref| sim.interner.object_type(type_ref, rules))
            && let Some(entity) = sim.substrate.entities.get_mut(id)
        {
            entity.update_passenger_turret(object);
        }
        // Ares1004B320 updates a PoweredBy object's power source next. Its
        // TechnoExt::Destroy kills the object; native continues the hook's
        // extension updates on the corpse, which this visit skips instead.
        if !sim.update_ares_powered_by(id, rules, effects) || !ai_alive(&sim.substrate, id) {
            return false;
        }
        // Ares1004B434 updates attachments before1004B528 EMP recovery.
        update_ares_attach_effects(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &sim.building_upgrade_art_names,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.expiry_listeners,
            &mut sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.smudge_grid,
            &mut sim.dirty_cells,
            &sim.power_states,
            &mut sim.alpha_shapes,
            id,
            rules,
        );
    }
    // Phobos `TechnoExt::UpdateAttachEffects` (Body.Update.cpp:895): one AI
    // phase and the animation check for every AttachEffect on this object.
    sim.update_phobos_attach_effects_with(id, rules, effects, overlay_registry);
    // Kratos `AttachEffect::OnUpdate`: lifetime, delays, Next hand-off and the
    // status cache used by the shared Phobos-compatible getters.
    sim.update_kratos_attach_effects(id, rules, effects);
    if !ai_alive(&sim.substrate, id) {
        return false;
    }

    if rules.ares() {
        update_ares_operator_operability(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.interner,
            sim.map.resolved_terrain.as_ref(),
            id,
            rules,
        );
        sim.apply_call_follow_ups(rules, effects);
        // Installed6F9E50 ->1004B320 owns delayed Building reactivation before
        //the stock head. EMP expiry itself must not invent a future-power sweep.
        update_ares_emp_operability(
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.interner,
            &sim.power_states,
            sim.session.binary_frame(),
            id,
            rules,
        );
        sim.apply_call_follow_ups(rules, effects);
        // Ares1004B320 then stops a deactivated Unit's driving and unjams a
        // deactivated jammer or updates an active one.
        stop_ares_deactivated_unit_driving(
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.house_alliances,
            &sim.houses,
            &sim.map,
            id,
            rules,
        );
        sim.apply_call_follow_ups(rules, effects);
        update_ares_radar_jammer(
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.house_alliances,
            sim.map.resolved_terrain.as_ref(),
            &mut sim.power_states,
            sim.session.binary_frame(),
            id,
            rules,
        );
        update_ares_driver_killed_mission(
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.house_alliances,
            &sim.houses,
            &sim.map,
            id,
            rules,
        );
        sim.apply_call_follow_ups(rules, effects);
        // Ares1004B64B..1004B658 follows the extension updates and precedes
        // the original common head, consuming a ready displayed bounty sum.
        flush_bounty_display(
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.fog,
            &sim.house_alliances,
            &sim.sound_events,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &sim.super_weapons,
            id,
            rules,
            effects,
            false,
        );
    }
    // Techno6F9E70..6F9EA8 re-drives +4A4 at Location before mission
    // Stop/Release. A zero gain must stop a live loop before Guard can
    // release it to decay at the previous gain.
    if let Some(entity) = sim.substrate.entities.get(id)
        && sim
            .object_type(entity.type_ref(), rules)
            .is_some_and(|object| object.is_gattling)
    {
        effects.update_looping_sound(
            || sim.client_world(),
            rules,
            crate::sim::combat::gattling::gattling_sound_owner(id),
            Simulation::movement_sound_world(entity),
        );
    }
    iron_tint_step(&sim.session, &mut sim.scenario_rng, &mut sim.substrate, id);
    // Techno6F9EBB follows the tint head and precedes veterancy/drain work.
    // A queued voice probes its handle only when this actor really reaches
    // this slot; recording final Logic membership would lose early exits.
    record_unit_voice_visit(&sim.unit_voice_visit_interest, &mut sim.sound_events, id);
    berserk_step(
        &mut sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.house_alliances,
        &sim.houses,
        &sim.ext_modules,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        id,
        rules,
    );
    sim.apply_call_follow_ups(rules, effects);
    // A quiet unit holds its rank, drains nothing and is not drained, does
    // not rock, recoil or open a door (`world::quiet_units`).
    let quiet = sim.quiet(id);
    // Techno6F9FA9 follows the voice head and precedes promotion6FA054.
    // Building Update froze this sample before Temporal and its common AI.
    if let Some(sample) = turret_rotate_sample {
        visit_turret_rotate_sound(
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.fog,
            &sim.house_alliances,
            &mut sim.sound_events,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &sim.super_weapons,
            id,
            sample,
            rules,
            effects,
        );
        // Techno6FA027..6FA04F: every Turret-enabled visit re-drives
        // +488 at the live Location after its controls and latch writes.
        // A zero gain must stop it before this visit's later C4 expiry,
        // or another object's hit, can release a still-audible decay.
        if let Some(entity) = sim.substrate.entities.get(id)
            && sim
                .object_type(entity.type_ref(), rules)
                .is_some_and(|object| object.has_turret)
        {
            effects.update_looping_sound(
                || sim.client_world(),
                rules,
                super::turret_rotate_sound::turret_rotate_sound_owner(id),
                Simulation::movement_sound_world(entity),
            );
        }
    }
    if rules.ares() {
        // Ares TechnoClass_Update_Veterancy1004F2E0 (hook6FA054..6FA14B).
        sim.update_ares_veterancy(id, false, true, rules, effects);
        // Its promotion can convert the type, whose old AttachEffects can
        // fire an expire weapon that kills the object.
        if !ai_alive(&sim.substrate, id) {
            return false;
        }
    } else if !quiet {
        let step = veterancy_promotion_step(
            &mut sim.substrate.entities,
            &mut sim.interner,
            sim.map.resolved_terrain.as_ref(),
            id,
            rules,
        );
        if let Some((owner, level)) = step.promote_anim {
            sim.show_promote_anim(rules, id, owner, level);
        }
        if let Some(event) = step.sound_event {
            sim.sound_events.emit(event);
        }
        if let Some(promotion) = step.promotion {
            // Wasm module `Promoted`, `value` the new rank (1 veteran, 2 elite).
            let rank = match promotion {
                crate::sim::combat::veterancy::Promotion::Veteran => 1,
                crate::sim::combat::veterancy::Promotion::Elite => 2,
            };
            sim.raise_module_event(rules, effects, ModuleEvent::promoted(id, rank));
        }
    }
    if !quiet {
        crate::sim::credit_income::drain_common_step(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &sim.building_upgrade_art_names,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.houses,
            &mut sim.expiry_listeners,
            &mut sim.map,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &mut sim.alpha_shapes,
            id,
            rules,
        );
    }
    // Techno6FA224..6FA244: only a valid loaded main VXL reaches
    // RockingUpdate70B570 and its immediate Alive guard. This precedes
    // locomotor Process and the Foot parasite tail; no later global update
    // may erase a parasite's direct sideways-angle write.
    let rocking_type = sim
        .substrate
        .entities
        .get(id)
        .filter(|_| !quiet)
        .and_then(|entity| {
            let object = sim.interner.type_handle(entity.type_ref(), rules)?;
            rules
                .object_has_loaded_voxel(object)
                .then(|| rules.object_by_handle(object))
        });
    if let Some(object) = rocking_type {
        let body_facing_current = sim
            .substrate
            .entities
            .body_facing(id)
            .unwrap_or_default()
            .current(sim.session.binary_frame());
        let stopped =
            rules.phobos()
                && sim.substrate.entities.get(id).is_some_and(|entity| {
                    crate::sim::rocking::phobos_stops_crash_spin(entity, object)
                });
        let needs_self_damage = !stopped
            && sim.substrate.entities.update_rocking(
                id,
                object,
                rules.general.fallback_coefficient,
                body_facing_current,
            );
        if needs_self_damage {
            // RockingUpdate70BC23..70BCA3 calls the actual receiver with
            // type Strength, Rules C4Warhead, ignore-defenses and arg6=false.
            // Commit after releasing the entity borrow, before the Alive guard.
            let c4 = sim.interner.intern(&rules.bridge_warheads.c4_name);
            let event = crate::sim::combat::EntityDamageEvent::direct_receiver(
                id,
                object.strength,
                0,
                crate::sim::combat::RAD_NO_ATTACKER,
                None,
                c4,
                crate::sim::combat::ReceiverCallFlags {
                    ignore_defenses: true,
                    arg6: false,
                },
            );
            sim.commit_direct_damage_receiver(rules, overlay_registry, event, effects);
        }
        if !ai_alive(&sim.substrate, id) {
            return false;
        }
    }
    behind_indicator_step(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        id,
        rules,
        Some(&sim.houses),
    );
    allied_target_drop_step(
        sim.playfield_bounds(),
        &sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.terrain_objects,
        &sim.session,
        &sim.house_alliances,
        &sim.houses,
        &sim.ext_modules,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        id,
        rules,
    );
    sim.apply_call_follow_ups(rules, effects);
    illegal_target_drop_step(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.substrate.spawn_managers,
        &sim.bombs,
        &mut sim.substrate.call_follow_ups,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &sim.active_wave_links,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.power_states,
        id,
        rules,
    );
    sim.apply_call_follow_ups(rules, effects);
    // Asked again: the steps since may have written the unit.
    // Techno6FA4D1, before ChargeTurret. The store update wakes only a
    // moving recoil; absent, `None` and at-rest rows are left untouched.
    if !sim.quiet(id) {
        let _ = sim.substrate.entities.update_voxel_recoil_if_moving(id);
    }
    let frame = sim.session.binary_frame();
    charge_turret_step(&sim.interner, frame, &mut sim.substrate.entities, id, rules);
    //Techno6FA5BE..6FA5D6, before Mission AI: every Techno finishes its own
    //due Door transition here. Gate/Factory mission work observes this change
    //inside the same LogicVector visit; no global phase advances Door clocks.
    // Asked again after ChargeTurret, which may write the unit.
    if !sim.quiet(id)
        && let Some(entity) = sim
            .substrate
            .entities
            .get_mut_if(id, |entity| entity.door_advances(frame))
    {
        entity.advance_door(frame);
    }
    true
}

/// `TechnoClass::AI_Update`'s berserk block (`0x006F9F0D..0x006F9F6E`),
/// after the voice probe: a berserk object counts its time down
/// ([`BerserkState::count_down`](crate::sim::combat::BerserkState::count_down)).
/// Once it calms down its target goes (`vt+0x3C8(0)`), and it queues Guard if
/// its house is a human player's (`IsHuman`, House `+0x1EC`), else Hunt
/// (`vt+0x1E8`); both are left for the world caller, in that order
/// ([`CallFollowUp::Target`](crate::sim::world::CallFollowUp::Target),
/// [`CallFollowUp::QueueMission`](crate::sim::world::CallFollowUp::QueueMission)).
/// No draws. The Psychedelic arm (`combat::receiver_health`) sets the state.
/// VERA: a house whose `Forces` a Wasm module claims (RFC 0001 6i) places its
/// units by order, so its calmed object queues Guard as a player's does
/// instead of being sent hunting.
pub(super) fn berserk_step(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    ext_modules: &crate::sim::ext_modules::ExtModules,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    rules: &RuleSet,
) {
    if !entities.count_down_berserk(id) {
        return;
    }
    let Some(entity) = entities.get(id) else {
        return;
    };
    let owner = entity.owner();
    let _ = crate::sim::mission::authority::leave_target_represented(
        &*entities,
        &mut *call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        id,
        None,
        rules,
        false,
    );
    let mission = if houses.get(&owner).is_some_and(|house| house.is_human())
        || crate::sim::ext_modules::module_claims(
            houses,
            ext_modules,
            owner,
            vera20k_wasm_ext_abi::DOMAIN_FORCES,
        ) {
        MissionType::Guard
    } else {
        MissionType::Hunt
    };
    call_follow_ups.push(crate::sim::world::CallFollowUp::QueueMission {
        id,
        mission,
        commence: false,
    });
}

/// `TechnoClass::UpdateIronTint` (`0x006F9EAF`), the first step of
/// `TechnoClass::AI_Update` after the hover flag and the Gattling sound: a
/// curtained object's tint stage, whose stage 2 draws from the Scenario
/// stream ([`InvulnerabilityState::update_tint`]).
///
/// Next, UpdateAirstrikeTint70E920 (call6F9EB6) steps a marked building,
/// consuming its jitter draw after the Iron draw on the same Scenario stream.
/// The stream is written only by a stepped tint (`util::forked`).
///
/// [`InvulnerabilityState::update_tint`]: crate::sim::superweapon::invulnerability::InvulnerabilityState::update_tint
pub(super) fn iron_tint_step(
    session: &ScenarioSession,
    scenario_rng: &mut SimRng,
    substrate: &mut ObjectSubstrate,
    id: u64,
) {
    let frame = session.binary_frame() as i32;
    // UpdateAirstrikeTint70E920 admits only a building, and another class's
    // stage never leaves 0 (`AirstrikeTintState::update_tint`), so the step
    // passes it by the category column without reading its record
    // (VERA-only; the same results).
    let building = substrate
        .entities
        .category_of(id)
        .is_some_and(|c| c.is_structure());
    let airstrike_active = building && substrate.airstrike_tint_active(id);
    // A quiet unit's curtain is gone or spent (`world::quiet_units`).
    // Peek-gated: a non-updating curtain is never handed out or woken.
    if !substrate.entities.is_quiet(id)
        && let Some(curtain) = substrate.entities.invulnerability_mut_if(id, frame)
    {
        curtain.update_tint(frame, scenario_rng);
    }
    if building
        && let Some(tint) = substrate
            .entities
            .airstrike_tint_mut_if(id, |tint| tint.updates(airstrike_active))
    {
        tint.update_tint(frame, airstrike_active, scenario_rng);
    }
}

/// Techno6FA4FB follows target validity and precedes mission dispatch. The
/// same object's later shot arms its charge duration for the next AI visit.
pub(in crate::sim::world) fn charge_turret_step(
    interner: &StringInterner,
    frame: u32,
    entities: &mut EntityStore,
    id: u64,
    rules: &RuleSet,
) {
    let Some(object) = entities
        .get(id)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
        .filter(|object| GameEntity::charges_turret(object))
    else {
        return;
    };
    if let Some((entity, rearm_timer)) = entities.get_mut_with_rearm_timer(id) {
        entity.update_charge_turret(frame as i32, object, *rearm_timer);
    }
}

/// `TechnoClass::AI_Update @ 0x006FA472..0x006FA4CB`, after the drain
/// blocks: on every sixteenth frame an object with a target asks GetFireError
/// without range (vt+0x3BC, `SelectWeapon(Target)`) and drops the target on
/// ILLEGAL (5) or CANT (6), unless its current mission is Capture (8) or
/// Sabotage (0x11). A Unit's and an Infantry's own fire routines keep an
/// illegal target; this is where they let go of it.
pub(super) fn illegal_target_drop_step(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    bombs: &crate::sim::bomb::BombList,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    id: u64,
    rules: &RuleSet,
) {
    if !illegal_target_drops(
        occupancy,
        entities,
        spawn_managers,
        bombs,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        fog,
        alliances,
        active_wave_links,
        houses,
        terrain,
        overlays,
        power_states,
        id,
        rules,
    ) {
        return;
    }
    //6FA4CB dispatches class+3C8 before this object's mission handler:
    // Infantry51B1F0 clears68D/requests its action and invalidates5E0.
    leave_target_represented(
        entities,
        call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        id,
        None,
        rules,
        true,
    )
    .expect("the queried target-drop receiver remains present");
}

/// Whether [`illegal_target_drop_step`] drops `id`'s target now: the frame
/// is a sixteenth ([`illegal_target_drop_frame`]), the target resolves, the
/// mission is neither Capture nor Sabotage, and GetFireError without range
/// answers ILLEGAL or CANT for the weapon SelectWeapon picks. Only reads:
/// a steady object's visit asks it too, beside the others
/// (`world::steady_ai::steady_visit`).
pub(in crate::sim::world) fn illegal_target_drops(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    bombs: &crate::sim::bomb::BombList,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    id: u64,
    rules: &RuleSet,
) -> bool {
    use crate::sim::combat::{TargetKind, fire_error::FireError};
    if !illegal_target_drop_frame(session.binary_frame()) {
        return false;
    }
    let Some(slot) = entities.slot_of(id) else {
        return false;
    };
    let Some(target) = entities.attack_target_at(slot).target() else {
        return false;
    };
    // A target that no longer resolves never reaches this check natively
    // (`PointerExpired` clears it first); the Attack handler owns VERA's
    // clear of such a stale target.
    if matches!(target, TargetKind::Entity(_))
        && crate::sim::combat::resolve_target_coords(&target, entities, terrain_objects, terrain)
            .is_none()
    {
        return false;
    }
    if matches!(entities.mission_at(slot).current().raw(), 8 | 0x11) {
        return false;
    }
    let weapon = target_scan::select_weapon(
        entities,
        interner,
        terrain_objects,
        alliances,
        terrain,
        overlays,
        session.binary_frame(),
        rules,
        id,
        Some(target),
        Some(
            &crate::sim::combat::phobos_multiweapon::WeaponSelectionWorld {
                houses,
                bombs,
                occupancy: Some(occupancy),
            },
        ),
    );
    // Ares TechnoClass_Update_ZeroOutTarget (10056D80, hook 0x6FA4C6) skips
    // the clear for an Aircraft, resuming at 0x6FA4D1.
    if rules.ares()
        && entities
            .get(id)
            .is_some_and(|entity| entity.category().is_aircraft())
    {
        return false;
    }
    let code = target_scan::fire_error_at(
        occupancy,
        entities,
        spawn_managers,
        bombs,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        fog,
        alliances,
        active_wave_links,
        houses,
        terrain,
        overlays,
        power_states,
        rules,
        id,
        Some(target),
        weapon,
        false,
    );
    matches!(code, FireError::Illegal | FireError::Cant)
}

/// Whether [`illegal_target_drop_step`] asks at `frame`: every sixteenth
/// frame (`0x006FA472`).
pub(in crate::sim::world) fn illegal_target_drop_frame(frame: u32) -> bool {
    frame.is_multiple_of(16)
}

/// `TechnoClass::AI_Update @ 0x006FAAEF..0x006FABB8`, after the spawn
/// manager: a Foot outside a team that holds a target it cannot reach, or an
/// open-topped transport's rider (`+0x82`), approaches the target, then lets
/// go of one it still cannot hit unless that left it a destination.
///
/// - The block skips an aircraft (vt+0x2C == 2), an object without a target,
///   a team member (vt+0x290 = `0x0041C050`, Foot `+0x5D4`) and a Foot with a
///   NavCom (`+0x5A4`). A building answers reachable (vt+0x2C4 =
///   `0x00459D90`) and is no rider, so it never acts here.
/// - A Foot asks IsInSameZoneAs (vt+0x2C4,
///   [`Simulation::foot_is_in_same_zone_as`]). A reachable target held by an
///   object outside a transport ends the block (`0x006FAB52`).
/// - Otherwise the Foot runs Approach_Target(0) (vt+0x53C at `0x006FAB74`,
///   [`Simulation::approach_target`]). With a NavCom then, the block ends;
///   without, the target it then holds is measured with CanFireAt (vt+0x3A8)
///   and the weapon SelectWeapon picks for it (vt+0x2E4), and a miss drops it
///   (vt+0x3C8(NULL), `0x006FABB2`). CanFireAt answers yes for no target
///   (`0x006F77BB`).
///
/// A rider never chases (`0x004D5782`) and is refused any destination
/// (`0x004D94D7`): out of range on its Guard (every rider:
/// `SetInOpenTransport` puts it there), Approach drops the target and the
/// destination (`0x004D571F..0x004D5744`); on Attack, a human's Area Guard or
/// a computer's Hunt, Approach goes on to its search, and the block's
/// CanFireAt drops the target. In range, Approach returns at `0x004D5A34`.
///
/// The block draws nothing itself. Approach draws through PlaceInfantryInCell
/// (`0x00481180`): a `CloseRange=` infantryman's spot requests, and the
/// destination setter of a Teleport or Jumpjet infantryman, which picks his
/// spot in the cell it is given. The block has no Health gate: a Die1/Die2
/// corpse, still IsAlive, runs it too.
///
/// RESIDUAL: a unit rider runs the head of `UnitClass::Approach_Target @
/// 0x007414E0` ([`Simulation::unit_approach_head`]), whose crush and
/// BalloonHover arms take the target as the destination through
/// `UnitClass::Set_Destination @ 0x00741970`, unreviewed for a rider ahead of
/// the Foot refusal. Trigger: a modded unit rider with `Crusher=`,
/// `OmniCrusher=` or `BalloonHover=`; retail's only unit riders, the Terror
/// and Chaos Drones, have none. Effect: none in retail.
pub(super) fn target_reach_step(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) {
    let Some(slot) = sim.substrate.entities.slot_of(id) else {
        return;
    };
    let Some(target) = sim.substrate.entities.attack_target_at(slot).target() else {
        return;
    };
    let Some(entity) = sim.substrate.entities.get_slot(slot) else {
        return;
    };
    if !target_reach_asks(&*sim.team_script_vm, id, entity) {
        return;
    }
    if !target_reach_acts(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &*sim.team_script_vm,
        sim.map.zone_grid.as_ref(),
        sim.map.resolved_terrain.as_ref(),
        target,
        entity,
        rules,
    ) {
        return;
    }
    sim.approach_target(id, rules, overlay_registry, effects);
    let Some(entity) = sim.substrate.entities.get(id) else {
        return;
    };
    if entity.navigation.nav_com().is_some() {
        return;
    }
    let Some(target) = sim.substrate.entities.attack_target_of(id) else {
        return;
    };
    let weapon = target_scan::select_weapon(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.house_alliances,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        sim.session.binary_frame(),
        rules,
        id,
        Some(target),
        Some(
            &crate::sim::combat::phobos_multiweapon::WeaponSelectionWorld {
                houses: &sim.houses,
                bombs: &sim.bombs,
                occupancy: Some(&sim.substrate.occupancy),
            },
        ),
    );
    if target_scan::can_fire_at(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.substrate.spawn_managers,
        &sim.bombs,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &sim.active_wave_links,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.power_states,
        rules,
        id,
        target,
        weapon,
    ) {
        return;
    }
    let _ = sim.assign_target_represented(id, None, rules, effects);
}

/// Whether [`target_reach_step`] asks about the target `entity` (`id`)
/// holds: a Unit or Infantry outside a team with no NavCom.
pub(in crate::sim::world) fn target_reach_asks(
    teams: &dyn TeamRoster,
    id: u64,
    entity: &GameEntity,
) -> bool {
    matches!(
        entity.category(),
        EntityCategory::Unit | EntityCategory::Infantry
    ) && entity.navigation.nav_com().is_none()
        && teams.team_of(id).is_none()
}

/// Whether [`target_reach_step`] would act past its read-only reachability
/// check. The caller has already checked [`target_reach_asks`].
pub(in crate::sim::world) fn target_reach_acts(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    teams: &dyn TeamRoster,
    zone_grid: Option<&crate::sim::pathfinding::zone::ZoneGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    target: crate::sim::combat::TargetKind,
    entity: &GameEntity,
    rules: &RuleSet,
) -> bool {
    use crate::sim::combat::TargetKind;
    let id = entity.stable_id();
    // The Attack handler owns the cleanup of expired targets.
    if matches!(target, TargetKind::Entity(_))
        && crate::sim::combat::resolve_target_coords(&target, entities, terrain_objects, terrain)
            .is_none()
    {
        return false;
    }
    if entity.passenger_role().in_open_transport() {
        return true;
    }
    !foot_is_in_same_zone_as(
        playfield_bounds,
        playfield_size_height,
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        teams,
        zone_grid,
        terrain,
        id,
        target,
        rules,
    )
    .unwrap_or_else(|cause| {
        log::debug!("object {id} cannot check target reachability: {cause}");
        true
    })
}

/// `TechnoClass::AI_Update @ 0x006FA30C..0x006FA46C`, every frame after the
/// drain blocks: a computer house's object lets go of a target its house is
/// allied with (`HouseClass::Is_Ally_ByObject @ 0x004F9AF0`). The deciding
/// house is the controller's when the object rides a mind-controlled
/// `OpenTopped=` transport (`+0x11C`, `+0x5E4`, `+0x2C0`), else its own; a
/// human house keeps the target. A bot holding `Forces` keeps own and
/// allied targets (RFC 0001, section 6j). Other houses keep the target when
/// - it is an infantryman and the target a building that would admit it as an
///   occupant (`0x00457CE0`);
/// - it is an `Engineer=` infantryman (`+0xEC3`);
/// - its weapon 1's warhead is `ElectricAssault=` (`+0x158`) and the target a
///   building whose type is `Overpowerable=` (`+0x1575`);
/// - it is berserk (`+0x298`);
/// - Kratos `[CombatDamage] AllowAIAttackFriendlies=` lets it keep the
///   target (`0x6FA45D`, jump to `0x6FA472`).
///
/// Otherwise Assign_Target(NULL). No draw, no retarget.
pub(super) fn allied_target_drop_step(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    ext_modules: &crate::sim::ext_modules::ExtModules,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    rules: &RuleSet,
) {
    if !allied_target_drops(
        playfield_bounds,
        entities,
        interner,
        type_tech_levels,
        session,
        alliances,
        houses,
        ext_modules,
        terrain,
        id,
        rules,
    ) {
        return;
    }
    //6FA46C precedes the subsequent live target re-read and illegal test.
    // Preserve class refusal and synchronous action/path effects.
    leave_target_represented(
        entities,
        call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        id,
        None,
        rules,
        true,
    )
    .expect("the queried allied-target receiver remains present");
}

/// Whether [`allied_target_drop_step`] lets `id`'s target go. It only reads,
/// so a steady object's visit asks it too (`world::steady_ai`).
pub(in crate::sim::world) fn allied_target_drops(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    ext_modules: &crate::sim::ext_modules::ExtModules,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(slot) = entities.slot_of(id) else {
        return false;
    };
    let Some(target) = entities.attack_target_at(slot).target() else {
        return false;
    };
    let Some(entity) = entities.get_slot(slot) else {
        return false;
    };
    retained_target(
        playfield_bounds,
        entities,
        interner,
        type_tech_levels,
        session,
        alliances,
        houses,
        ext_modules,
        terrain,
        target,
        entity,
        rules,
    )
    .is_none()
}

/// What a retained target depends on for the rest of the turn.
/// A non-allied stock target usually only needs an ownership check.
#[derive(Default)]
pub(in crate::sim::world) struct TargetWatch {
    pub(in crate::sim::world) slot: Option<EntitySlot>,
    pub(in crate::sim::world) owner_only: bool,
}

/// None means the actor must drop the target on its turn.
pub(in crate::sim::world) fn retained_target(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    ext_modules: &crate::sim::ext_modules::ExtModules,
    terrain: Option<&ResolvedTerrainGrid>,
    target_kind: crate::sim::combat::TargetKind,
    entity: &GameEntity,
    rules: &RuleSet,
) -> Option<TargetWatch> {
    use crate::sim::combat::{TargetKind, combat_weapon};
    // The target is read before the house only to spare an object without
    // one the house lookups; neither test writes (VERA-only order).
    let house = if entity.passenger_role().transporter().is_some() {
        combat_weapon::controlled_transport_house(entities, rules, interner, entity)
            .unwrap_or(entity.owner())
    } else {
        entity.owner()
    };
    // `0x004F9AF0` tests the target's Object flag first: a cell is never
    // allied. Read target ownership directly from the dense `owners` column so
    // non-allied targets never chase the cold `GameEntity` record.
    let target_slot = match target_kind {
        TargetKind::Entity(target_id) => entities.slot_of(target_id),
        _ => None,
    };
    let allied = target_slot.is_some_and(|slot| {
        combat_weapon::is_ally_by_object(Some(alliances), interner, house, entities.owner_at(slot))
    });
    let watch = TargetWatch {
        slot: target_slot,
        owner_only: target_slot.is_some()
            && !allied
            && !rules.ares()
            && entity.passenger_role().transporter().is_none(),
    };
    // Kratos can let a computer keep an allied target. Retain the
    // target slot as well so later checks still see changes to it.
    // Limit the bot exemption to allies so Ares healers still drop enemies.
    if rules.allows_ai_attack_friendlies()
        || (!rules.ares() && !allied)
        || owner_is_human(session, houses, house)
        || (allied && house_keeps_allied_targets(houses, ext_modules, house))
    {
        return Some(watch);
    }
    let Some(obj) = interner.object_type(entity.type_ref(), rules) else {
        return Some(watch);
    };
    // A repair IFV uses an Attack mission to weld an ally. Only a
    // non-gattling turret reports the selected weapon's damage here.
    // Other vehicles average the first two weapons, which can hide a gun.
    if allied
        && !rules.ares()
        && obj.gunner
        && obj.turret_count > 0
        && !obj.is_gattling
        && houses.get(&house).is_some_and(|h| h.plays_commander())
        && combat_weapon::weapon_damage_value(entity, obj, entities, rules, interner) < 0
    {
        return Some(watch);
    }
    // Ares 3.0 TechnoClass_Update_LoseTarget (1004E4C0, hook 0x6FA361): a
    // healer (`0x006F3970(-1) < 0`) keeps an allied target and takes a
    // non-allied one, a cell included, to the drop below (0x006FA39D);
    // anything else keeps the stock test.
    let drops = if rules.ares() {
        allied != (combat_weapon::weapon_damage_value(entity, obj, entities, rules, interner) < 0)
    } else {
        allied
    };
    if !drops {
        return Some(watch);
    }
    let target = target_slot.and_then(|slot| Some((slot, entities.get_slot(slot)?)));
    let target_obj = target.and_then(|(_, target)| interner.object_type(target.type_ref(), rules));
    if target.is_some() && target_obj.is_none() {
        return Some(watch);
    }
    let infantry = entity.category().is_infantry();
    let target_building = target
        .and_then(|(slot, target)| target_obj.map(|target_obj| (slot, target, target_obj)))
        .filter(|(_, target, _)| target.category().is_structure());
    let occupiable = infantry
        && target_building.is_some_and(|(slot, target, target_obj)| {
            let target_core = entities.core_at(slot);
            crate::sim::passenger::can_dock_occupier_garrison(
                entity,
                target,
                target_core.status(),
                target_core.health(),
                entities.mission_at(slot),
                obj,
                target_obj,
                target.passenger_role().occupants(),
                rules,
                playfield_bounds,
                interner,
                type_tech_levels,
                alliances,
                houses,
                terrain,
            )
        });
    let engineer = infantry && obj.engineer;
    let overpowers = target_building.is_some_and(|(_, _, target_obj)| target_obj.overpowerable)
        && target_scan::weapon_at_index(entities, interner, rules, entity.stable_id(), 1)
            .and_then(|weapon| rules.weapon_warhead(weapon))
            .is_some_and(|warhead| warhead.electric_assault);
    (engineer || overpowers || occupiable || entities.berserk_is_active(entity.stable_id()))
        .then_some(watch)
}

/// Whether `house`'s objects keep an own or allied target as a human house's
/// do (VERA-only, RFC 0001 6j): a bot plays the house and holds its `Forces`,
/// so the bot, as a player would, decides what the house's objects attack.
/// A house the mod's or the map's module claims, and a bot's house once the
/// bot hands `Forces` back, drop the target as natively. Without a claim this
/// is one emptiness check.
fn house_keeps_allied_targets(
    houses: &Houses,
    ext_modules: &crate::sim::ext_modules::ExtModules,
    house: crate::sim::intern::InternedId,
) -> bool {
    // Only the bot may claim on its own house, so a `Forces` bit there is
    // the bot's.
    crate::sim::ext_modules::module_claims(
        houses,
        ext_modules,
        house,
        vera20k_wasm_ext_abi::DOMAIN_FORCES,
    ) && houses
        .index_of(house)
        .is_some_and(|index| ext_modules.claims().is_bot_house(index))
}

/// The attached manager calls in `TechnoClass::AI_Update` (0x006FA6F5..0x006FA735).
/// Each owner reads its slot after the previous callback. Return the current
/// receiver for IsAlive and healing, since any callback can remove it.
#[cold]
fn update_attached_managers<'sim>(
    sim: &'sim mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
    outcome: &mut ObjectAiOutcome,
) -> Option<(&'sim GameEntity, crate::sim::entity_store::HotStatus)> {
    if crate::sim::bomb::bomb_fuse_expired(&sim.substrate.entities, &sim.bombs, &sim.session, id) {
        sim.bomb_detonate(id, rules, ctx.overlay_registry, &mut ctx.effects);
    }
    if let Err(error) = sim.slave_manager_ai(id, rules, ctx.overlay_registry, &mut ctx.effects) {
        outcome.frame_error = Some(super::FrameAdvanceError::new(
            sim.session.tick(),
            sim.session.binary_frame(),
            id,
            error.to_string(),
        ));
        return None;
    }
    // CaptureManagerClass::Update (its test composite is
    // `Simulation::capture_manager_update`).
    if let Some(hit) = capture_overload_hit(&mut sim.substrate, &mut sim.interner, id, rules) {
        sim.commit_direct_damage_receiver(rules, ctx.overlay_registry, hit.event, &mut ctx.effects);
        capture_overload_aftermath(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.terrain_objects,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &sim.map,
            &mut sim.alpha_shapes,
            id,
            hit,
            rules,
        );
    }
    sim.substrate.entities.get_with_status(id)
}

/// The shared post-acquisition sequence of `TechnoClass::AI_Update`:
/// Bomb6FA6F5, Slave6FA717, Capture6FA726, IsAlive6FA735, self-heal6FA743,
/// House healing6FA79A, Cloak6FA941, Spawn6FA94C, the cloak-field arms
/// 6FA95B and the healer drops 6FA9D8. Original instructions
/// and executable controls: `tools/spatial_oracle/capture_overload_update.py
/// --techno-order` and its documented callback/stock-MIND boundaries.
///
/// Re-read every owner after the previous callback: a fatal bomb frees the
/// captives before CaptureManager is queried, so the stock manager emits no
/// overload pulse. An overload still constructs its sparks, but a dead
/// controller never heals, cloaks or spawns. Mission and scan draws precede
/// overload draws on the same Scenario stream. Unit,
/// Infantry, Building and Aircraft use this one sequence in their Logic visit.
pub(super) fn techno_after_acquisition(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
    outcome: &mut ObjectAiOutcome,
) -> bool {
    // A quiet unit carries no bomb and no manager, is at full strength and
    // cannot cloak (`world::quiet_units`); each step below would find so.
    // The mission and scan before may have written it: asked here.
    let Some((slot, mut entity)) = sim.substrate.entities.get_in_hot_slot(id) else {
        return false;
    };
    let quiet = sim.substrate.entities.is_quiet_at(slot);
    let mut status = sim.substrate.entities.status_at(slot);
    // Defense-in-depth: never let `QUIET` skip an attached bomb's fuse step
    // even in release builds where `check_quiet` debug assertions are off.
    if !quiet || sim.bombs.has_bomb(id) {
        if sim.bombs.has_bomb(id)
            || sim.substrate.slave_managers.get(id).is_some()
            || entity.capture_manager().is_some()
        {
            let Some((updated, updated_status)) =
                update_attached_managers(sim, id, rules, ctx, outcome)
            else {
                return false;
            };
            entity = updated;
            status = updated_status;
        }
        if !status.is_object_alive() {
            return false;
        }
    }
    // Ares 3.0 1004B820 (hook 0x6FA743): a crashing or sinking techno skips
    // both pulses, resuming at the cloak tick (0x6FA941).
    let heals = if rules.ares() {
        !entity.crash.is_crashing() && !entity.sinking().is_active()
    } else {
        !quiet
    };
    if heals {
        if self_heal_step(
            &sim.interner,
            &sim.session,
            &mut sim.substrate,
            &sim.map.resolved_terrain,
            id,
            rules,
        ) {
            // Phobos bugfix 0x6FA781, the stock `SelfHealing=yes` tail: a
            // building that crosses ConditionYellow or keeps Height < -10
            // gets `ToggleDamagedAnims(false)` after the stock add.
            crate::sim::building_art::set_building_damage_state(
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &sim.building_upgrade_art_names,
                &mut sim.terrain_objects,
                &sim.ore_growth_config,
                &mut sim.ore_growth_state,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.fog,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &mut sim.projectiles,
                &mut sim.waves,
                &mut sim.expiry_listeners,
                &mut sim.map.resolved_terrain,
                &sim.map.shared_cell_dummy,
                &mut sim.map.overlay_grid,
                &mut sim.map.smudge_grid,
                &mut sim.dirty_cells,
                &sim.power_states,
                &mut sim.alpha_shapes,
                id,
                false,
                rules,
            );
        }
        if house_self_heal_step(
            &sim.interner,
            &sim.session,
            &mut sim.substrate,
            &sim.houses,
            &sim.house_alliances,
            &sim.map.resolved_terrain,
            id,
            rules,
        ) {
            // Phobos ApplyGainedSelfHeal 0x6FA793 shares the same art tail.
            crate::sim::building_art::set_building_damage_state(
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &sim.building_upgrade_art_names,
                &mut sim.terrain_objects,
                &sim.ore_growth_config,
                &mut sim.ore_growth_state,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.fog,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &mut sim.projectiles,
                &mut sim.waves,
                &mut sim.expiry_listeners,
                &mut sim.map.resolved_terrain,
                &sim.map.shared_cell_dummy,
                &mut sim.map.overlay_grid,
                &mut sim.map.smudge_grid,
                &mut sim.dirty_cells,
                &sim.power_states,
                &mut sim.alpha_shapes,
                id,
                false,
                rules,
            );
        }
    }
    if !quiet {
        super::techno_ai_cloak::tick_stock_cloak_producer(
            sim,
            id,
            rules,
            ctx.overlay_registry,
            &mut ctx.effects,
        );
        // A target the Unit's later Fire_At_Target hands its manager waits
        // until the next visit (Unit73647B/7365E1).
        crate::sim::spawn_manager::spawn_manager_ai(sim, rules, id, &mut ctx.effects);
        super::techno_ai_cloak::cloak_field_ai_step(
            &mut sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.session,
            &sim.fog,
            &mut sim.lifecycle_outputs,
            &sim.houses,
            id,
            ctx.overlay_registry,
        );
        sim.apply_call_follow_ups(rules, &mut ctx.effects);
    }
    healer_target_drop_step(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.house_alliances,
        &sim.houses,
        &sim.map,
        id,
        rules,
    );
    sim.apply_call_follow_ups(rules, &mut ctx.effects);
    true
}

/// The GetCoords of `entity` (`id`, of type `object`) whose Cell
/// [`behind_indicator_step`] asks about ([`behind_indicator_cell`]), or
/// `None` when the step asks none: for a type without `CanBeHidden=`, an
/// Aircraft, or while no Cell hides anything. A steady object's mark asks
/// it too (`world::steady_ai`).
pub(in crate::sim::world) fn behind_indicator_coord(
    hidden_occupation: &HiddenOccupationGrid,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    entity: &GameEntity,
    object: &crate::rules::object_type::ObjectType,
) -> Option<crate::sim::anim_class::AnimWorldCoord> {
    // With no hidden-occupation entry no Cell hides anything; skip the
    // per-object coordinate and Cell lookups (VERA-only, result unchanged).
    if !object.can_be_hidden
        || entity.category().is_aircraft()
        || hidden_occupation.entry_count() == 0
    {
        return None;
    }
    anim_owner_coords(entities, terrain_objects, terrain, id)
}

/// The Cell holding `coord`, which [`behind_indicator_step`] asks whether it
/// hides objects; `None` off the map's coordinate range.
pub(in crate::sim::world) fn behind_indicator_cell(
    coord: crate::sim::anim_class::AnimWorldCoord,
) -> Option<(u16, u16)> {
    u16::try_from(coord.x / 256)
        .ok()
        .zip(u16::try_from(coord.y / 256).ok())
}

/// Return the indicator position only when its cell hides the object.
#[allow(clippy::too_many_arguments)]
fn hiding_coord(
    hidden_occupation: &HiddenOccupationGrid,
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    entity: &GameEntity,
    object: &crate::rules::object_type::ObjectType,
) -> Option<crate::sim::anim_class::AnimWorldCoord> {
    behind_indicator_coord(
        hidden_occupation,
        entities,
        terrain_objects,
        terrain,
        id,
        entity,
        object,
    )
    .filter(|&coord| {
        behind_indicator_cell(coord)
            .is_some_and(|(rx, ry)| hidden_occupation.cell_hides_objects(occupancy, rx, ry))
    })
}

/// A hidden object needs the configured `[General] Behind=` animation
/// only when it has normal visibility and no indicator of its own.
fn behind_indicator_type<'r>(
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    entity: &GameEntity,
    cloak: Option<&crate::sim::cloak_disguise::CloakRuntime>,
    rare_links: &vera20k_sim_world::sim::game_entity_state::RareEntityLinks,
    rules: &'r RuleSet,
) -> Option<&'r str> {
    if rare_links.behind_anim.is_some()
        || screen_visual_character(interner, session, fog, alliances, entity, cloak, rules) != 0
    {
        return None;
    }
    rules.general.behind.as_deref()
}

/// Whether the next indicator update can change state without a wake.
/// Each failed attempt to create the animation consumes an object ID.
/// A change in the hidden count wakes the building. At a count of one,
/// ground occupancy also matters. An Ares custom foundation can leave the
/// building's reference cell empty, allowing another building to enter or
/// leave that cell without waking this one.
#[allow(clippy::too_many_arguments)]
pub(in crate::sim::world) fn behind_indicator_may_act(
    hidden_occupation: &HiddenOccupationGrid,
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    id: u64,
    entity: &GameEntity,
    object: &crate::rules::object_type::ObjectType,
    rules: &RuleSet,
) -> bool {
    let Some((rx, ry)) = behind_indicator_coord(
        hidden_occupation,
        entities,
        terrain_objects,
        terrain,
        id,
        entity,
        object,
    )
    .and_then(behind_indicator_cell) else {
        return entities.rare_links(id).behind_anim.is_some();
    };
    if hidden_occupation.count(rx, ry) == 1
        && occupancy.listed_layer(rx, ry, id)
            != Some(crate::sim::movement::locomotor::MovementLayer::Ground)
    {
        return true;
    }
    if hidden_occupation.cell_hides_objects(occupancy, rx, ry) {
        behind_indicator_type(
            interner,
            session,
            fog,
            alliances,
            entity,
            entities.cloak(id),
            entities.rare_links(id),
            rules,
        )
        .is_some()
    } else {
        entities.rare_links(id).behind_anim.is_some()
    }
}

/// `TechnoClass::AI_Update @ 0x006FA24A..0x006FA30C`, before the allied
/// target drop: an object whose type has `CanBeHidden=` (TechnoType `+0x724`)
/// and that is not an Aircraft (vt+0x2C 2), standing on a Cell that hides it
/// (`cell_hides_objects`, `0x00487E00`, the Cell of its GetCoords vt+0x48),
/// takes the Behind indicator (`UpdateBehindIndicator @ 0x0070F1D0`); any
/// other object UnInits a retained one (vt+0xF8) and clears `+0x12C`.
///
/// UpdateBehindIndicator acts only when GetVisualState(0, NULL) (vt+0x68,
/// [`screen_visual_character`]) answers 0 and `+0x12C` is empty: it
/// constructs `[General] Behind=` (`Rules+0xB8`) at the object's GetCoords
/// with delay 0, loop 1, flags 0x600, ZAdjust 0 (`0x0070F20D..0x0070F24C`),
/// stores it at `+0x12C` and attaches it (SetOwnerObject `0x00424B50`). The
/// Anim's hidden byte (`+0x19D`) follows the local Show Hidden option
/// (`Options+0x1F`, `0x0070F26B`, AnimClass::AI `0x00423B62..0x00423B88`); the
/// presentation reads the option in its place.
///
/// RESIDUAL: with no `Behind=` type (retail sets BEHIND), native draws a
/// blinking bracket at the caller's screen point instead
/// (`0x0070F290..0x0070F659`); VERA draws nothing.
///
/// GetVisualState(0, NULL) depends on the current house only for an
/// `Invisible=`/`InvisibleInGame=` object (the retail lamp posts) on a hiding
/// Cell: natively 0 for its owner and 5 for anyone else, so peers disagreed
/// on the anim and the IDs after it. A network game asks with no local owner
/// ([`Simulation::shared_owned_by_current_house`], which records the owner's
/// residual): no peer builds one.
///
/// RESIDUAL: when BEHIND's art never bound, the spawn takes a native unique
/// ID and fails each frame; native instead constructs a default-type Anim
/// that expires and is rebuilt. Neither draws. No RNG draws or timer writes.
/// A building that fails it stays awake ([`behind_indicator_may_act`]).
pub(super) fn behind_indicator_step(
    object_placement_scope_depth: u32,
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    expiry_listeners: &mut ExpiryListeners,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    id: u64,
    rules: &RuleSet,
    houses: Option<&crate::sim::houses::Houses>,
) {
    use crate::sim::components::AnimClassSpawnDescriptor;
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    let coord = hiding_coord(
        &substrate.hidden_occupation,
        &substrate.occupancy,
        &substrate.entities,
        &*terrain_objects,
        resolved_terrain.as_ref(),
        id,
        entity,
        object,
    );
    let Some(coord) = coord else {
        // A quiet unit holds no Behind anim (`world::quiet_units`).
        if !substrate.entities.is_quiet(id)
            // Admit on a read, as the old `get_mut_if` did: a row with
            // no Behind anim hands nothing out and wakes nothing.
            && substrate.entities.rare_links(id).behind_anim.is_some()
            && let Some(anim) = substrate.entities.take_behind_anim(id)
        {
            destroy_anim(
                object_placement_scope_depth,
                substrate,
                interner,
                building_upgrade_art_names,
                terrain_objects,
                ore_growth_config,
                ore_growth_state,
                session,
                rng,
                native_unique_ids_slot,
                fog,
                lifecycle_test_events,
                sounds,
                projectiles,
                waves,
                expiry_listeners,
                resolved_terrain,
                shared_cell_dummy,
                overlay_grid,
                smudge_grid_slot,
                dirty_cells,
                power_states,
                alpha_shapes,
                anim,
                rules,
            );
        }
        return;
    };
    let Some(name) = behind_indicator_type(
        &*interner,
        session,
        &*fog,
        alliances,
        entity,
        substrate.entities.cloak(id),
        substrate.entities.rare_links(id),
        rules,
    ) else {
        return;
    };
    let type_name = interner.intern(name);
    let (rx, ry, sub_x, sub_y, z) = coord.to_cell_sub_z();
    let descriptor = AnimClassSpawnDescriptor {
        draw_flags: 0x600,
        owner: Some(id),
        ..AnimClassSpawnDescriptor::new(type_name, rx, ry, sub_x, sub_y, z)
    };
    if let Ok(anim) = spawn_anim_at_world(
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
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        descriptor,
        coord,
        houses,
    ) {
        substrate.entities.retain_behind_anim(id, anim);
    }
}

/// GetVisualState(0, NULL) (`0x00703860`) as the AI asks it: the screen
/// query for the current house (`0x00A83D4C`, the persisted
/// `session.current_house`), its sensor on the object's Cell and both
/// alliance directions.
fn screen_visual_character(
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    entity: &crate::sim::game_entity::GameEntity,
    cloak: Option<&crate::sim::cloak_disguise::CloakRuntime>,
    rules: &RuleSet,
) -> u8 {
    screen_visual_character_for(
        interner,
        session,
        fog,
        alliances,
        entity,
        cloak,
        rules,
        session.current_house(),
        shared_owned_by_current_house(session, entity),
    )
}

/// [`screen_visual_character`] for `viewer`, with `owned_by_viewer` as the
/// `+0x41A` byte that house would hold.
fn screen_visual_character_for(
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    entity: &crate::sim::game_entity::GameEntity,
    cloak: Option<&crate::sim::cloak_disguise::CloakRuntime>,
    rules: &RuleSet,
    viewer: Option<crate::sim::intern::InternedId>,
    owned_by_viewer: bool,
) -> u8 {
    use crate::sim::combat::combat_weapon::is_ally_by_object;
    let owner = entity.owner();
    let allied = |a, b| is_ally_by_object(Some(alliances), interner, a, b);
    let object = interner.object_type(entity.type_ref(), rules);
    let invisible = object.is_some_and(|object| {
        object.invisible || entity.category().is_structure() && object.invisible_in_game
    });
    entity.visual_character(
        cloak,
        object.map_or(rules.general.cloaking_stages, |object| {
            object.cloaking_stages(rules.general.cloaking_stages)
        }),
        invisible,
        owned_by_viewer,
        crate::sim::cloak_disguise::VisualCharacterQuery::screen(
            true,
            viewer.is_some(),
            viewer.is_some_and(|viewer| fog.senses_object_for_house(viewer, entity)),
            viewer.is_some_and(|viewer| allied(viewer, owner) && allied(owner, viewer)),
            !session.game_mode_nonzero(),
            false,
        ),
    )
}

/// Whether `viewer` sees the object at this moment as that house's
/// screen would show it (RFC 0001 `Visible`): alive and out of limbo;
/// the viewer's own or an ally's, or on a cell the viewer's fog shows
/// objects on ([`FogState::shows_objects_to`], current sight under
/// FogOfWar, as the translucent fog draws); and not Hidden (5) to the
/// screen GetVisualState (`0x00703860`) asked for the viewer, which
/// covers cloaking, sensors, `Invisible=` and the tunnel ripple.
///
/// [`FogState::shows_objects_to`]: crate::sim::vision::FogState::shows_objects_to
pub fn object_seen_by(
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    sight: crate::sim::vision::ObjectSight<'_>,
    alliances: &HouseAlliances,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    entity: &crate::sim::game_entity::GameEntity,
    cloak: Option<&crate::sim::cloak_disguise::CloakRuntime>,
    status: crate::sim::entity_store::HotStatus,
) -> bool {
    if !status.is_object_alive() || status.in_limbo() {
        return false;
    }
    let viewer = sight.viewer();
    let owner = entity.owner();
    if owner != viewer && !alliances.is_allied(interner, viewer, owner) {
        let fog_of_war = session.game_options().fog_of_war;
        // The player can see a building's frozen picture without seeing
        // changes to the live building behind it.
        if fog_of_war
            && entity.category().is_structure()
            && sight.is_object_fogged(entity.stable_id())
        {
            return false;
        }
        let current = sight.match_requires_sight(owner);
        let shown = if let Some(current) = current
            && entity.category().is_structure()
        {
            sight.shows_building(entity, current, terrain)
        } else {
            sight.shows_objects_at(
                entity.position.rx(),
                entity.position.ry(),
                current.unwrap_or_else(|| houses.requires_local_sight(viewer, fog_of_war)),
                terrain,
            )
        };
        if !shown {
            return false;
        }
    }
    object_visible_on_known_cell(
        interner,
        session,
        sight.fog(),
        alliances,
        entity,
        cloak,
        rules,
        viewer,
    )
}

/// The viewer can see the object itself once its cell is in sight. A computer
/// house tracks sight from its own units and has no client shroud plane.
pub(crate) fn object_visible_on_known_cell(
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    entity: &crate::sim::game_entity::GameEntity,
    cloak: Option<&crate::sim::cloak_disguise::CloakRuntime>,
    rules: &RuleSet,
    viewer: crate::sim::intern::InternedId,
) -> bool {
    screen_visual_character_for(
        interner,
        session,
        fog,
        alliances,
        entity,
        cloak,
        rules,
        Some(viewer),
        entity.owner() == viewer,
    ) != 5
}

/// `TechnoClass::AI_Update @ 0x006FA9D8..0x006FAAEF`, after the spawn manager
/// (`0x006FA958`) and the cloak-field arms: a healer (CombatDamage
/// `0x006F3970(-1) < 0`) lets go of its target (vt+0x3C8(NULL)) in three
/// arms, each re-reading the target:
/// - GameMode 0 (`0x00A8B238`): a house that is not the player's
///   (`0x0050B6F0`) drops a target it is not allied with
///   (`0x004F9AF0`, `0x006FA9D8..0x006FAA1B`);
/// - any other GameMode: a human house (`+0x1EC`, which IsControlledByHuman
///   `0x0050B730` reads there) drops a target it is not allied with
///   (`0x006FAA21..0x006FAA69`);
/// - a Unit drops an Aircraft target that is airborne (GetHeight vt+0x1C8
///   above 0) or stands on a building's Cell (`0x0047C520` at its Location,
///   `0x006FAA6F..0x006FAAE9`).
///
/// IsAlliedWith on an object asks its owner; a Cell or an ownerless object is
/// never allied. Both alliance arms ask the object's own house (+0x21C).
/// A drop clears the target the later arms re-read, so they find none; the
/// drop is left as a note, and the Rust returns after it.
pub(super) fn healer_target_drop_step(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    map: &WorldMap,
    id: u64,
    rules: &RuleSet,
) {
    use crate::sim::combat::{TargetKind, combat_weapon};
    let healer = |entities: &EntityStore, interner: &StringInterner| {
        entities.get(id).is_some_and(|entity| {
            interner
                .object_type(entity.type_ref(), rules)
                .is_some_and(|kind| combat_damage_heals(entities, interner, entity, kind, rules))
        })
    };
    let target = |entities: &EntityStore| entities.attack_target_of(id);
    let allied = |entities: &EntityStore,
                  interner: &StringInterner,
                  alliances: &HouseAlliances,
                  current: TargetKind| {
        let (Some(entity), TargetKind::Entity(target_id)) = (entities.get(id), current) else {
            return false;
        };
        entities.get(target_id).is_some_and(|object| {
            combat_weapon::is_ally_by_object(
                Some(alliances),
                interner,
                entity.owner(),
                object.owner(),
            )
        })
    };
    let drop = |entities: &EntityStore,
                call_follow_ups: &mut CallFollowUps,
                voxel_anims: &VoxelAnimStore,
                interner: &StringInterner,
                terrain_objects: &TerrainObjectStore,
                session: &ScenarioSession,
                alliances: &HouseAlliances,
                houses: &Houses,
                map: &WorldMap| {
        crate::sim::mission::authority::leave_target_represented(
            entities,
            &mut *call_follow_ups,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            alliances,
            houses,
            map.resolved_terrain.as_ref(),
            map.overlay_grid.as_ref(),
            id,
            None,
            rules,
            true,
        )
        .expect("the queried healer receiver remains present");
    };
    let Some(owner) = entities.get(id).map(|entity| entity.owner()) else {
        return;
    };
    if !session.game_mode_nonzero()
        && !house_is_human_player(session, houses, owner)
        && let Some(current) = target(entities)
        && !allied(entities, interner, alliances, current)
        && healer(entities, interner)
    {
        drop(
            entities,
            call_follow_ups,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            alliances,
            houses,
            map,
        );
        return;
    }
    if let Some(current) = target(entities)
        && session.game_mode_nonzero()
        && owner_is_human(session, houses, owner)
        && healer(entities, interner)
        && !allied(entities, interner, alliances, current)
    {
        drop(
            entities,
            call_follow_ups,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            alliances,
            houses,
            map,
        );
        return;
    }
    let Some(TargetKind::Entity(target_id)) = target(entities) else {
        return;
    };
    let Some((aircraft, aircraft_status)) = entities
        .get_with_status(target_id)
        .filter(|(object, _)| object.category().is_aircraft())
    else {
        return;
    };
    let unit = entities
        .get(id)
        .is_some_and(|entity| entity.category().is_unit());
    if !unit || !healer(entities, interner) {
        return;
    }
    let airborne = crate::sim::movement::air_movement::current_fly_height(
        aircraft,
        aircraft_status.on_bridge(),
        map.resolved_terrain.as_ref(),
    ) > 0;
    let padded = occupancy
        .first_building_on_layer(
            aircraft.position.rx(),
            aircraft.position.ry(),
            crate::sim::movement::locomotor::MovementLayer::Ground,
        )
        .is_some();
    if airborne || padded {
        drop(
            entities,
            call_follow_ups,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            alliances,
            houses,
            map,
        );
    }
}

/// Whether `entity` (of type `object`) is the healer every arm of
/// [`healer_target_drop_step`] asks for: its CombatDamage
/// (`0x006F3970(-1)`) is negative. A Unit's or Infantry's weapon is its own,
/// so a steady object's mark asks it (`world::steady_ai`).
pub(in crate::sim::world) fn combat_damage_heals(
    entities: &EntityStore,
    interner: &StringInterner,
    entity: &GameEntity,
    object: &crate::rules::object_type::ObjectType,
    rules: &RuleSet,
) -> bool {
    crate::sim::combat::combat_weapon::weapon_damage_value(
        entity, object, entities, rules, interner,
    ) < 0
}

/// The common Techno post-mission stage and the stock-dormant Cyborg Spark
/// producer. The retained system and both native producers share particles::spawn.
pub(super) fn techno_common_post(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    // Native6FABBC..C2 skips ONLY the generic Stage block to6FAC31; the
    //shared flash/particle/EMP tail still precedes Building's Gattling code.
    //Do not reset Stage.changed or flash twice when migrating this caller.
    stage_step(&mut sim.substrate.entities, sim.session.binary_frame(), id);
    flash_step(&mut sim.substrate, id, sim.session.binary_frame());

    update_damage_spark_after_ai(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        &sim.map.resolved_terrain,
        &mut sim.alpha_shapes,
        id,
        rules,
    );
    // Techno6FAF01..6FAF07 invokes virtual+4A0(0), after damage sparks and
    // before EMP. Its simulation discovery prelude is independent of radar
    // presentation, viewport admission and rendering cadence.
    update_techno_discovery_from_shroud(
        &mut sim.substrate.entities,
        &sim.session,
        &sim.fog,
        sim.map.resolved_terrain.as_ref(),
        id,
    );
    // Phobos `TechnoExt::OnEarlyUpdate -> UpdateRecountBurst`
    // (`Ext/Techno/Body.Update.cpp:22,544-566`): between the AttachEffect /
    // EatPassengers / range-limit steps and `UpdateRearmInEMPState`, a stale
    // burst index recounts here.
    crate::sim::combat::burst::update_phobos_recount_burst(
        &mut sim.substrate.entities,
        &sim.interner,
        rules,
        id,
        sim.session.binary_frame() as i32,
    );
    if rules.phobos() {
        // Phobos `TechnoExt::OnEarlyUpdate -> UpdateRearmInEMPState`
        // (`Ext/Techno/Body.Update.cpp:23,866-880`), before Ares' EMP
        // recovery tick.
        sim.update_rearm_in_emp_state(id, rules, sim.session.binary_frame() as i32);
    }
    // Installed Ares6FAF0D ->10053DF0, after the ordinary Techno tail.
    // No global frame sweep: limbo/skipped/dead visits never reach this slot.
    if rules.ares() {
        sim.tick_ares_emp(id, rules, effects);
    }
}

/// The common stage clock (Techno6FABC4), after Mission, passive acquisition
/// and the reach slot. Buildings step at4509DE in their existing
/// UpdateAnimation owner. A quiet unit's clock stands still
/// (`world::quiet_units`); a steady object's counted visit runs this step
/// with its visit counter, and a Gattling's with its sound step
/// (`world::steady_ai`).
pub(in crate::sim::world) fn stage_step(entities: &mut EntityStore, binary_frame: u32, id: u64) {
    if !entities.is_quiet(id) {
        entities.tick_non_building_stage_if_due(id, binary_frame as i32);
    }
}

/// Shared late Techno6FAC31..6FAC79 slot for every represented category.
/// The countdown owns no RNG or CdTimer. Native redraw virtual+124 is a
/// presentation dependency; the existing +F0 supplies its phase bits.
/// A building whose countdown ran and flipped its flash phase relights its
/// slot anims (`0x006FAC62..0x006FACC8`).
fn flash_step(substrate: &mut ObjectSubstrate, id: u64, frame: u32) {
    let Some(slot) = substrate.entities.slot_of(id) else {
        return;
    };
    if !substrate.entities.status_at(slot).is_object_alive()
        || !substrate.entities.flashing_at(slot).counting()
    {
        return;
    }
    let category = substrate.entities.category_at(slot);
    let Some(flashing) = substrate.entities.flashing_mut(id) else {
        return;
    };
    let was_flashed = flashing.flashed();
    let flipped = flashing.tick() && flashing.flashed() != was_flashed;
    if flipped && category.is_structure() {
        substrate.relight_building_anims(id, frame);
    }
}

/// Outcome of the common bracket for one Unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BracketReach {
    /// Died after the pre-block (health 0); no mission work ran.
    DiedInPre,
    /// Live Unit: ran the `+0xC4` counter and admitted mission handlers at the
    /// dispatch point.
    Dispatched,
}

/// Per-Unit TechnoClass common bracket. Runs the contiguous
/// `pre -> [IsAlive B] -> +0xC4/dispatch -> [IsAlive E] -> post` structure at
/// the gamemd-faithful per-object AI point (pre-movement, LogicVector order).
/// UnitClass::AI's first Ready→Commence at736473 precedes this bracket in
/// `techno_ai_shell`; the later checkpoint has its post-movement owner.
pub(super) fn unit_techno_bracket(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
    outcome: &mut ObjectAiOutcome,
) -> BracketReach {
    if !techno_common_steps(sim, id, rules, ctx.overlay_registry, &mut ctx.effects, None) {
        return BracketReach::DiedInPre;
    }
    // Guard B (IsAlive, `0x006FA23C`). A crashing wreck is alive at Health 0,
    // so it runs on: the counter, the passive block (on Move,
    // Guard or Harvest the gate and the scan with its Scenario draws, which
    // can acquire a target its fire update then shoots), the bomb and the
    // managers, and the post block; only the handlers are skipped.
    if !ai_alive(&sim.substrate, id) {
        return BracketReach::DiedInPre;
    }
    // The off-mission passive-target clear runs BEFORE the +0xC4 counter.
    clear_passive_target_off_mission(
        &mut sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.house_alliances,
        &sim.houses,
        &sim.map,
        id,
        rules,
    );
    sim.apply_call_follow_ups(rules, &mut ctx.effects);
    if !mission_counter_step(sim, id, rules, ctx, outcome) {
        return BracketReach::Dispatched;
    }
    // Mission_Dispatch position: the absorbed handler bodies run here,
    // timer-gated, ending with the verified post-handler epilogue write
    // (start = current frame, delay = handler return). One committed-selector
    // match routes Harvest, Attack and the other represented Foot handlers.
    match dispatch_foot_mission(sim, id, rules, ctx) {
        Ok(()) => outcome.record_structure_changes(&sim.navigation_requests),
        Err(error) => {
            outcome.frame_error = Some(super::FrameAdvanceError::new(
                sim.session.tick(),
                sim.session.binary_frame(),
                id,
                error.to_string(),
            ));
            return BracketReach::Dispatched;
        }
    }
    // Passive / opportunity target acquisition sits between mission dispatch
    // and the second IsAlive guard, before the object's own locomotion.
    passive_acquire_step(sim, id, rules, ctx);
    // Guard E (IsAlive, `0x006FA735`): the dispatched handler, or the bomb it
    // carried, may have destroyed the Unit; a dead Unit runs no post-mission
    // block.
    if !techno_after_acquisition(sim, id, rules, ctx, outcome) {
        return BracketReach::Dispatched;
    }
    target_reach_step(sim, id, rules, ctx.overlay_registry, &mut ctx.effects);
    techno_common_post(sim, id, rules, &mut ctx.effects);
    BracketReach::Dispatched
}

// ===== Passive / opportunity target acquisition =====
//
// What makes an idle Grizzly shoot a tank that drives past: the passive block
// of TechnoClass::AI_Update (`0x006FA65A`) asks the gate and runs
// Retaliate_And_Scan. Both live in `target_scan`; this section keeps the
// mission-change drop of a scanner-installed target.

/// Missions on which a passively-acquired target is dropped, before the AI
/// counter runs. Meaning: the moment an object takes a job that should not be
/// shooting, a target it picked up on its own goes away. The mission *numbers*
/// are verified ({0, 7, 13, 14, 16, 18, 19, 20, 22, 23, 24, 28}); the names
/// below are this project's mission table for those indices.
const PASSIVE_TARGET_CLEAR_MISSIONS: [MissionType; 12] = [
    MissionType::Sleep,
    MissionType::Enter,
    MissionType::Stop,
    MissionType::Ambush,
    MissionType::Unload,
    MissionType::Construction,
    MissionType::Selling,
    MissionType::Repair,
    MissionType::Missile,
    MissionType::Harmless,
    MissionType::Open,
    MissionType::Deliberate,
];

/// The off-mission clear, which runs before the AI counter: a passively
/// acquired target is dropped the moment the object takes a job that should not
/// be shooting (see [`PASSIVE_TARGET_CLEAR_MISSIONS`]).
/// `TechnoClass::AI_Update @ 0x006F9E50` at `0x006FA5E8..0x006FA63B`: TarCom `+0x2B4`,
/// the mark `+0x50C`, then the mission `+0xAC`.
pub(super) fn clear_passive_target_off_mission(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    map: &WorldMap,
    id: u64,
    rules: &RuleSet,
) {
    if !entities.slot_of(id).is_some_and(|slot| {
        off_mission_clear_drops(
            entities.mission_at(slot),
            entities.attack_target_at(slot),
            entities.passive_scan_at(slot),
        )
    }) {
        return;
    }
    let _ = crate::sim::mission::authority::leave_target_represented(
        &*entities,
        &mut *call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        map.resolved_terrain.as_ref(),
        map.overlay_grid.as_ref(),
        id,
        None,
        rules,
        true,
    );
    if let Some(scan) = entities.passive_scan_mut(id) {
        scan.clear_acquired();
    }
}

/// Whether [`clear_passive_target_off_mission`] drops an entity's target. It
/// reads hot columns alone, so a steady object's mark asks it
/// (`world::steady_ai`).
pub(in crate::sim::world) fn off_mission_clear_drops(
    mission: crate::sim::mission::MissionCom,
    attack_target: crate::sim::combat::TarCom,
    passive_scan: crate::sim::world::PassiveScan,
) -> bool {
    attack_target.target().is_some()
        && passive_scan.acquired()
        && PASSIVE_TARGET_CLEAR_MISSIONS.contains(&GameEntity::passive_acquire_mission(mission))
}
