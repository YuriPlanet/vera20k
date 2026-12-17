//! `TechnoClass::ReceiveDamage`'s shared death block (`0x00701900`): the
//! death weapon, voxel debris and death sounds, the `Death_Announcement`
//! input, and the fatal lifecycle stages the world runs around them.

use super::*;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::anim_class::EffectAnims;
use crate::sim::combat::destruction_effects::emit_debris_anim;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::movement::navcom::navigation_target_coordinate;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::dispatch_unit_lost_events;
use crate::sim::world::emit_debris_voxel;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::gated::ReceiverFixture;
use crate::sim::world::house_is_human_player;

/// The `Death_Announcement` (`+0x3B8`) input for one death site.
///
/// Native non-building receivers and Squid culling629C76 call this slot;
/// BuildingClass has none. `0x004D98DD` skips `Spawned=` types. Culling
/// announces the living hull before Stun without recording a kill. The other
/// non-damage death sites that
/// natively route through `+0x16C` (`ReceiveDamage`) with `C4Warhead=`,
/// `InfantryClass::IronCurtain 0x00522632` and `CellClass::BlowUpBridge
/// 0x0047DDAE`, reach it the same way: VERA kills through that loop too.
/// Paths that natively skip `ReceiveDamage` (crush
/// `0x007416A0` → `RecordKill` only, `AircraftClass::Enter_Idle_Mode
/// 0x004179FD/0x00417B88` → `Crash` slot `+0x3DC`, the off-playfield
/// `UnInit` at `AircraftClass::AI 0x00414F93/0x00414FD1`) must not call it.
///
/// Ares FootClass_Destroyed (10049080, hook 0x4D98C0) rewrites the body: a
/// `DontScore=` (TechnoType `+0xC9F`) or `Insignificant=` (`+0x232`) type is
/// silent too, the line is the type's `EVA.Lost` (TypeExt `+0x394`; none for
/// -1), a set SuppressUnitLost (TechnoExt `+0x9F`, the callers'
/// `UnitLost.Suppress` test) silences it, and the line plays whether or not
/// the radar event is admitted.
///
/// `ares` is the game's `RuleSet::ares_form()`: the Ares body, whose event
/// carries the line and the radar flag ([`AresUnitLost`]), runs when it is
/// set, and the stock body otherwise.
pub(crate) fn death_announcement_event(
    obj: &crate::rules::object_type::ObjectType,
    type_id: InternedId,
    category: EntityCategory,
    rx: u16,
    ry: u16,
    owner: InternedId,
    ares: bool,
) -> Option<UnitLostEvent> {
    if category == EntityCategory::Structure || obj.spawned {
        return None;
    }
    if ares {
        if obj.dont_score || obj.insignificant {
            return None;
        }
        Some(UnitLostEvent {
            rx,
            ry,
            owner,
            type_id,
            ares: Some(AresUnitLost {
                eva: obj
                    .unit_lost_eva()
                    .unwrap_or(Some("EVA_UnitLost"))?
                    .to_owned(),
                radar_event: true,
            }),
        })
    } else {
        Some(UnitLostEvent {
            rx,
            ry,
            owner,
            type_id,
            ares: None,
        })
    }
}

/// Ares BuildingClass_Destroyed_UnitLost (10013F10, hook 0x44D760), the head
/// of `BuildingClass::Death_Announcement @ 0x0044D760` (vt+0x3B8): unless the
/// type is `DontScore=` or `Insignificant=`, a building with an `EVA.Lost`
/// (buildings default to none) speaks it, without a radar event. The callers
/// apply SuppressUnitLost; the world applies the human-owner gate.
pub(crate) fn ares_building_lost_event(
    obj: &crate::rules::object_type::ObjectType,
    type_id: InternedId,
    rx: u16,
    ry: u16,
    owner: InternedId,
) -> Option<UnitLostEvent> {
    if obj.dont_score || obj.insignificant {
        return None;
    }
    Some(UnitLostEvent {
        rx,
        ry,
        owner,
        type_id,
        ares: Some(AresUnitLost {
            eva: obj.unit_lost_eva().flatten()?.to_owned(),
            radar_event: false,
        }),
    })
}

/// `BuildingClass::Death_Announcement @ 0x0044D760` (vt+0x3B8) of
/// building `id`, from the Temporal erase (`0x0071AA3A`) and, under Ares,
/// from ReceiveDamage after DestructionEffects (10014520, hook
/// 0x44266B). When Ares plays (`RuleSet::ares_form`), its head (10013F10)
/// first speaks the type's `EVA.Lost` ([`ares_building_lost_event`])
/// unless SuppressUnitLost is set. Then, with a Killer, a current
/// player's building (`0x0050B6F0`) pushes the Cell of its +4C coordinate
/// (`0x00447E90`, no requester) onto the Spacebar ring (`0x00660B80`); no
/// EVA, no radar event.
pub(crate) fn building_death_announcement(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    trigger_effects: &mut FrameChannel<crate::sim::trigger_runtime::TriggerEffect>,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    has_killer: bool,
    unit_lost_suppressed: bool,
    rules: &crate::rules::ruleset::RuleSet,
) {
    if rules.ares_form()
        && !unit_lost_suppressed
        && let Some(entity) = entities.get(id)
        && let Some(object) = interner.object_type(entity.type_ref(), rules)
        && let Some(event) = ares_building_lost_event(
            object,
            entity.type_ref(),
            entity.position.rx(),
            entity.position.ry(),
            entity.owner(),
        )
    {
        dispatch_unit_lost_events(&mut *interner, session, &mut *sounds, houses, &[event]);
    }
    if !has_killer {
        return;
    }
    if let Some(entity) = entities.get(id)
        && house_is_human_player(session, houses, entity.owner())
        && let Ok(coord) = navigation_target_coordinate(
            entities,
            voxel_anims,
            &*interner,
            terrain_objects,
            terrain,
            crate::sim::components::NavTargetRef::Object { id },
            None,
            rules,
        )
    {
        trigger_effects.emit_all([
            crate::sim::trigger_runtime::TriggerEffect::RecentEventCell {
                cell: ((coord.x / 256) as i16, (coord.y / 256) as i16),
            },
        ]);
    }
}

fn death_weapon_ftol_product_i32_f32(value: i32, multiplier: f32) -> Option<i32> {
    let multiplier = X87Chop53::load_f32(NativeF32Bits::from_bits(multiplier.to_bits())).ok()?;
    let product = X87Chop53::mul(X87Chop53::load_i32(value), multiplier);
    i32::try_from(X87Chop53::ftol_i64(product).ok()?).ok()
}

fn death_weapon_half_strength(strength: i32) -> Option<i32> {
    let half = X87Chop53::load_f64(NativeF64Bits::HALF).ok()?;
    let product = X87Chop53::mul(X87Chop53::load_i32(strength), half);
    i32::try_from(X87Chop53::ftol_i64(product).ok()?).ok()
}

/// The death arm's gate (`TechnoClass::ReceiveDamage 0x00702572..0x00702601`):
/// Explodes (`+0xD15`), the veteran or elite `EXPLODES` ability (IsVeteran
/// `0x0074FF90` with `+0x2A6`; IsElite `0x00750010` with `+0x2A6` or
/// `+0x2B8`), or `numbered_weapon` is `Suicide=` (`+0x144`): the weapon GetWeapon
/// (vtable `+0x3F8`, [`combat_weapon::get_weapon`]) answers for
/// `CurrentWeaponNumber` (`+0x138`, pushed at `0x0070257A`). `+0x138` is a
/// Gunner transport's passenger IFVMode (SetGunnerWeapon `0x0070DC70`), else
/// 0: it is not the last-fired slot. When it holds, KillPassengers
/// (`0x00702603..0x00702667`) and then Fire_Death_Weapon (`0x00702669`) run;
/// otherwise neither does.
pub(crate) fn death_arm_explodes(
    obj: &ObjectType,
    veterancy: u16,
    numbered_weapon: Option<&WeaponType>,
) -> bool {
    obj.explodes
        || super::veterancy::has_weapon_ability(
            super::veterancy::rank_from_u16(veterancy),
            obj,
            crate::rules::object_type::Ability::Explodes,
        )
        || numbered_weapon.is_some_and(|weapon| weapon.suicide)
}

/// `TechnoClass::Fire_Death_Weapon @ 0x0070D690`'s weapon and damage, before
/// its caller's extra damage: `DeathWeapon=` (`+0xD18`), else the current
/// weapon (`GetCurrentWeapon`, vtable `+0x3F4`, the caller's `current_weapon`),
/// each at `ftol(Damage * DeathWeaponDamageModifier)`
/// (`0x0070D6EB..0x0070D6F7`); else `[CombatDamage] DeathWeapon=`
/// (`Rules+0xFDC`) at `ftol(Strength * 0.5)` (`0x0070D6FE..0x0070D71F`). No
/// weapon fires nothing. The function has no `Explodes=` gate: the death arm
/// gates it ([`death_arm_explodes`]); a crash impact calls it bare.
pub(super) fn fire_death_weapon_payload<'r>(
    rules: &'r RuleSet,
    obj: &ObjectType,
    current_weapon: Option<&'r WeaponType>,
    interner: &mut StringInterner,
) -> Option<DeathWeaponPayload<'r>> {
    // By name: neither `DeathWeapon=` is among a type's resolved weapon
    // records, and this runs once per death. The exact-name probe allocates
    // nothing.
    let chosen = obj
        .death_weapon
        .as_deref()
        .and_then(|weapon_id| rules.weapon(weapon_id))
        .or(current_weapon);
    if let Some(weapon) = chosen {
        return death_weapon_payload_of(weapon, obj, interner);
    }
    let fallback = rules
        .combat_damage
        .death_weapon
        .as_deref()
        .and_then(|weapon_id| rules.weapon(weapon_id))?;
    let warhead = interner.intern(fallback.warhead.as_ref()?);
    let weapon_ref = interner.intern(&fallback.id);
    Some(DeathWeaponPayload {
        damage: death_weapon_half_strength(obj.strength)?,
        warhead,
        weapon_ref,
        weapon: fallback,
    })
}

/// `weapon` fired as `obj`'s death weapon: `ftol(Damage *
/// DeathWeaponDamageModifier)` (`0x0070D6EB..0x0070D6F7`); `None` for a
/// weapon without a warhead.
fn death_weapon_payload_of<'r>(
    weapon: &'r WeaponType,
    obj: &ObjectType,
    interner: &mut StringInterner,
) -> Option<DeathWeaponPayload<'r>> {
    let damage =
        death_weapon_ftol_product_i32_f32(weapon.damage, obj.death_weapon_damage_modifier)?;
    let warhead = interner.intern(weapon.warhead.as_ref()?);
    let weapon_ref = interner.intern(&weapon.id);
    Some(DeathWeaponPayload {
        damage,
        warhead,
        weapon_ref,
        weapon,
    })
}

/// [`fire_death_weapon_payload`]'s weapon: its damage, its warhead's and its
/// own interned ids, and the type itself.
pub(super) struct DeathWeaponPayload<'r> {
    pub(super) damage: i32,
    pub(super) warhead: InternedId,
    pub(super) weapon_ref: InternedId,
    pub(super) weapon: &'r WeaponType,
}

/// `TechnoClass::Fire_Death_Weapon @ 0x0070D690` with no extra damage: a real
/// bullet of the [`fire_death_weapon_payload`] weapon (`CreateBullet @
/// 0x0046B050`, owner and target the object itself) detonated at the object's
/// GetCoords (vt+0x48, `0x0070D77C`; a building's foundation centre) through
/// `DetonateAtCoord @ 0x004690B0`. `None` when no weapon fires.
/// `weapon_override` (a Wasm module's death plan, `combat::death_plan`)
/// fires in place of the type's choice, at the same damage modifier.
pub(crate) fn death_weapon_detonation(
    interner: &mut StringInterner,
    substrate: &ObjectSubstrate,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
    weapon_override: Option<&WeaponType>,
) -> Option<ProjectileDetonation> {
    let (entity, status) = substrate.entities.get_with_status(id)?;
    let object = interner.object_type(entity.type_ref(), rules)?;
    // Kratos `TechnoClass_Fire_DeathWeapon_OverrideWeapon_Stand` (`0x70D773`):
    // a Stand's death weapon is owned by its trainable master (or
    // `ExperienceToSpawnOwner` recipient), so the kill credits that object.
    let source_id = if rules.kratos() {
        crate::sim::kratos_attach_effect::kratos_stand_master_or_spawn_owner(
            &substrate.entities,
            interner,
            rules,
            id,
        )
        .filter(|&recipient| {
            substrate
                .entities
                .get(recipient)
                .and_then(|entity| interner.object_type(entity.type_ref(), rules))
                .is_some_and(|object| object.trainable)
        })
        .unwrap_or(id)
    } else {
        id
    };
    let current_weapon =
        combat_weapon::current_weapon(entity, object, &substrate.entities, rules, interner);
    let impact = crate::sim::movement::ground_pose::object_get_coords(
        entity,
        status.on_bridge(),
        resolved_terrain.as_ref(),
    );
    let DeathWeaponPayload {
        damage,
        warhead,
        weapon_ref,
        weapon,
    } = match weapon_override {
        Some(weapon) => death_weapon_payload_of(weapon, object, interner)?,
        None => fire_death_weapon_payload(rules, object, current_weapon, interner)?,
    };
    Some(ProjectileDetonation {
        projectile_id: id,
        source_id,
        target: ProjectileTarget::Entity(id),
        impact: ProjectileCoord::new(impact.x, impact.y, impact.z),
        payload: ProjectilePayload::new(
            damage,
            warhead,
            weapon.projectile.as_deref().map(|id| interner.intern(id)),
            weapon.bright,
        )
        .with_installed_weapon(Some(weapon_ref)),
        reason: crate::sim::projectile::ProjectileDetonationReason::DeathWeapon,
    })
}

/// World-owned lifecycle work at the concrete receiver's native boundaries.
/// Building garrison ejection follows the shared Techno death arm; represented
/// UnInit follows the concrete death effects before the next outer receiver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FatalLifecycleStage {
    /// Surviving Techno ReceiveDamage postlude, before Infantry scatter and
    /// synchronous retaliation. The world owns ParticleSystem storage and the
    /// shared LogicVector, so maintenance crosses the existing inline hook.
    MaintainDamageSmoke {
        state: damage::DamageState,
    },
    /// Building442625..44264C: eject its garrison and switch off its light
    /// after Techno death effects and saved-contact callbacks, immediately
    /// before DestructionEffects442665. Cargo cleanup follows SpawnSurvivors.
    BeforeBuildingDestruction,
    AfterDeathEffects,
}

/// The debris block of `TechnoClass::ReceiveDamage @ 0x00701900`, wired to the
/// dying object. Every draw is on the Scenario stream (`[0x00A8B230]+0x218`:
/// the count at `0x007022BA..0x007022C8`, the per-piece pick at `0x0070232B`,
/// and the VoxelAnim constructor's seven), not the death sounds' stream.
///
/// The entry gate `0x00702232..0x0070227B` skips debris only when GetHeight
/// is <=10, DropAsBomb's persistent `ObjectClass+0x8F` is set and the raw
/// Location cell is water. `ObjectClass::DropAsBomb @ 0x005F4160` sets the
/// byte; it remains set after landing. An ordinary water death, or a bomb
/// killed above ten leptons, reaches MaxDebris and consumes the block's draws.
/// Original instructions: `tools.native_inspect` on retail gamemd.exe.
///
/// The SHP half constructs a bouncing `AnimClass` per piece (`0x00421EA0`):
/// every stock debris AnimType is `Bouncer=yes` — all 26 named by `[General]
/// MetallicDebris=` or by any `DebrisAnims=` line, authored in `artmd.ini`
/// (`AnimTypeClass+0x35A`, read at `0x004286A7`). Each piece's constructor
/// draws run right after its pick and the piece enters Logic before the next
/// pick. Stock DBRIS actively reads RandomRate=220,600; native428784/42879F
/// divides by900 and4287D6 clamps to[1,1], so that coincident ranged request
/// advances no raw word. Bouncer's velocity/BounceInit draws are independent.
/// Original execution:
/// `tools/spatial_oracle/anim_bouncer_launch.py` (`debris_loop` rows).
/// Counts on gamemd's case-exact key read, which `ObjectType::from_ini_section`
/// matches (`CCINIClass::ReadInt @ 0x005276D0` CRCs the raw key bytes): 324 of
/// the 356 stock sections that throw reach an SHP arm (of 439 authoring
/// `MaxDebris=`, 83 author 0); the 17 `[VehicleTypes]` spelling `Maxdebris=`
/// (the Rhino among them) take the constructor default 0 and throw nothing.
pub(super) fn throw_debris_for_death(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    receiver_fixture: &ReceiverFixture,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &mut Houses,
    effect_anims: &EffectAnims,
    resolved_terrain: &mut Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    object_type: &ObjectType,
    rules: &RuleSet,
    owner: InternedId,
    origin: glam::IVec3,
    voxel_debris: &mut Vec<crate::sim::voxel_anim::VoxelDebrisSpawn>,
    explosion_effects: &mut Vec<ExplosionEffect>,
    // `pThis->Transporter != nullptr`: Phobos' `0x702299` replacement returns
    // `SkipGameCode` at its first line, so a techno still inside a transport
    // throws no debris and costs no draw.
    transported: bool,
) {
    use crate::sim::voxel_anim::{DebrisTypeData, throw_death_debris};

    if object_type.max_debris <= 0 {
        return;
    }
    let debris_types = rules.object_debris_types(object_type);
    let data = DebrisTypeData {
        max_debris: object_type.max_debris,
        min_debris: object_type.min_debris,
        debris_types: &debris_types,
        debris_maximums: &object_type.debris_maximums,
        debris_minimums: &object_type.debris_minimums,
        debris_types_limit: object_type.debris_types_limit,
        phobos: rules.phobos(),
        transported,
        debris_anim_count: object_type.debris_anims.len(),
        metallic_debris_count: rules.general.metallic_debris.len(),
        kratos: rules.kratos_debris.voxel_debris_enabled(rules.kratos()),
    };
    // Native702443/70254B lifts SHP debris by20 leptons. Voxel74950C
    // applies its own10-lepton lift through the existing numeric owner.
    let anim_coord = crate::sim::anim_class::AnimWorldCoord {
        x: origin.x,
        y: origin.y,
        z: origin.z.wrapping_add(0x14),
    };
    let mut host = DeathDebrisWorldHost {
        object_placement_scope_depth,
        substrate: &mut *substrate,
        interner: &mut *interner,
        terrain_objects: &mut *terrain_objects,
        ore_growth_config,
        ore_growth_state: &mut *ore_growth_state,
        session,
        rng: &mut *rng,
        native_unique_ids_slot: &mut *native_unique_ids_slot,
        lifecycle_test_events: &mut *lifecycle_test_events,
        receiver_fixture,
        sounds: &mut *sounds,
        projectiles: &mut *projectiles,
        waves: &mut *waves,
        houses: &mut *houses,
        effect_anims,
        resolved_terrain: &mut *resolved_terrain,
        shared_cell_dummy,
        overlay_grid: &mut *overlay_grid,
        smudge_grid_slot: &mut *smudge_grid_slot,
        dirty_cells: &mut *dirty_cells,
        alpha_shapes: &mut *alpha_shapes,
        object_type,
        rules,
        anim_coord,
        voxel_origin: origin,
        voxel_debris,
        explosion_effects,
    };
    if let Err(error) = throw_death_debris(&data, Some(owner), &mut host) {
        // Out-of-domain modded velocities retain the pieces already emitted;
        // the original ordered block has no rollback of earlier constructors.
        log::debug!("death debris stopped outside verified numeric domain: {error}");
    }
}

/// Live constructor adapter for the single debris-loop port. Numeric fixtures
/// collect the same port's results; production admits each piece at its call.
struct DeathDebrisWorldHost<'w, 'r> {
    object_placement_scope_depth: u32,
    substrate: &'w mut ObjectSubstrate,
    interner: &'w mut crate::sim::intern::StringInterner,
    terrain_objects: &'w mut TerrainObjectStore,
    ore_growth_config: &'w OreGrowthConfig,
    ore_growth_state: &'w mut OreGrowthState,
    session: &'w ScenarioSession,
    rng: &'w mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &'w mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &'w mut LifecycleTestEvents,
    receiver_fixture: &'w ReceiverFixture,
    sounds: &'w mut FrameChannel<SimSoundEvent>,
    projectiles: &'w mut ProjectileStore,
    waves: &'w mut WaveStore,
    houses: &'w mut Houses,
    effect_anims: &'w EffectAnims,
    resolved_terrain: &'w mut Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &'w SharedCellDummy,
    overlay_grid: &'w mut Option<OverlayGrid>,
    smudge_grid_slot: &'w mut Option<SmudgeGrid>,
    dirty_cells: &'w mut DirtyCells,
    alpha_shapes: &'w mut AlphaShapes,
    object_type: &'r ObjectType,
    rules: &'r RuleSet,
    anim_coord: crate::sim::anim_class::AnimWorldCoord,
    voxel_origin: glam::IVec3,
    voxel_debris: &'w mut Vec<crate::sim::voxel_anim::VoxelDebrisSpawn>,
    explosion_effects: &'w mut Vec<ExplosionEffect>,
}

impl<'r> DeathDebrisWorldHost<'_, 'r> {
    fn debris_name(
        &self,
        source: crate::sim::voxel_anim::ShpDebrisSource,
        index: usize,
    ) -> Option<&'r str> {
        use crate::sim::voxel_anim::ShpDebrisSource;
        match source {
            ShpDebrisSource::TypeDebrisAnims => self.object_type.debris_anims.get(index),
            ShpDebrisSource::RulesMetallicDebris => self.rules.general.metallic_debris.get(index),
            // Only the warhead debris host resolves this source.
            ShpDebrisSource::WarheadDebrisAnims => None,
        }
        .map(String::as_str)
    }
}

impl crate::sim::voxel_anim::ShpDebrisHost for DeathDebrisWorldHost<'_, '_> {
    fn rng(&mut self) -> &mut SimRng {
        &mut *self.rng
    }

    fn construct_anim(
        &mut self,
        source: crate::sim::voxel_anim::ShpDebrisSource,
        index: usize,
    ) -> Result<(), crate::util::native_x87::NativeX87Error> {
        let name = self.debris_name(source, index);
        emit_debris_anim(
            self.object_placement_scope_depth,
            &mut *self.substrate,
            &mut *self.interner,
            &mut *self.terrain_objects,
            self.ore_growth_config,
            &mut *self.ore_growth_state,
            self.session,
            &mut *self.rng,
            &mut *self.native_unique_ids_slot,
            &mut *self.lifecycle_test_events,
            self.receiver_fixture,
            &mut *self.sounds,
            &mut *self.projectiles,
            &mut *self.waves,
            &mut *self.houses,
            self.effect_anims,
            &mut *self.resolved_terrain,
            self.shared_cell_dummy,
            &mut *self.overlay_grid,
            &mut *self.smudge_grid_slot,
            &mut *self.dirty_cells,
            &mut *self.alpha_shapes,
            self.rules,
            name,
            self.anim_coord,
            None,
            self.explosion_effects,
            None,
            None,
        )
    }

    fn construct_kratos_metallic(
        &mut self,
        index: usize,
        owner_house: Option<InternedId>,
    ) -> Result<(), crate::util::native_x87::NativeX87Error> {
        let name = self.debris_name(
            crate::sim::voxel_anim::ShpDebrisSource::RulesMetallicDebris,
            index,
        );
        let origin = self.voxel_origin;
        let coord = crate::sim::anim_class::AnimWorldCoord {
            x: origin.x,
            y: origin.y,
            z: origin.z,
        };
        emit_debris_anim(
            self.object_placement_scope_depth,
            &mut *self.substrate,
            &mut *self.interner,
            &mut *self.terrain_objects,
            self.ore_growth_config,
            &mut *self.ore_growth_state,
            self.session,
            &mut *self.rng,
            &mut *self.native_unique_ids_slot,
            &mut *self.lifecycle_test_events,
            self.receiver_fixture,
            &mut *self.sounds,
            &mut *self.projectiles,
            &mut *self.waves,
            &mut *self.houses,
            self.effect_anims,
            &mut *self.resolved_terrain,
            self.shared_cell_dummy,
            &mut *self.overlay_grid,
            &mut *self.smudge_grid_slot,
            &mut *self.dirty_cells,
            &mut *self.alpha_shapes,
            self.rules,
            name,
            coord,
            owner_house.map(crate::sim::combat::destruction_effects::DeathAnimFollowUp::Owner),
            self.explosion_effects,
            owner_house,
            None,
        )
    }
}

impl crate::sim::voxel_anim::VoxelDebrisHost for DeathDebrisWorldHost<'_, '_> {
    fn voxel_origin(&self) -> glam::IVec3 {
        self.voxel_origin
    }

    fn construct_voxel(
        &mut self,
        type_id: crate::rules::voxel_anim_type::VoxelAnimTypeId,
        owner_house: Option<InternedId>,
        origin: glam::IVec3,
    ) -> Result<(), crate::util::native_x87::NativeX87Error> {
        let admit_inline = world_receiver::callbacks_enabled(self.receiver_fixture);
        emit_debris_voxel(
            &mut *self.substrate,
            &*self.interner,
            &mut *self.terrain_objects,
            &mut *self.rng,
            &mut *self.native_unique_ids_slot,
            &mut *self.lifecycle_test_events,
            &mut *self.projectiles,
            &mut *self.waves,
            &*self.resolved_terrain,
            self.smudge_grid_slot.as_ref(),
            &mut *self.alpha_shapes,
            type_id,
            self.rules.voxel_anim_type(type_id),
            owner_house,
            origin,
            admit_inline,
            self.voxel_debris,
            self.rules,
        )
    }
}

/// Shared list selection in Techno's death block and Infantry's Eaten arm
/// (5197E5/51984D): one Main draw even for a singleton, none for an empty list.
pub(crate) fn select_death_sound<'a>(
    choices: &'a [String],
    main_rng: &mut crate::sim::rng::SimRng,
) -> Option<&'a str> {
    if choices.is_empty() {
        None
    } else {
        Some(&choices[(main_rng.next_u32() % choices.len() as u32) as usize])
    }
}

/// Concrete-class death work that native runs only after the shared Techno
/// death-weapon transaction has returned. Keeping the plan data-only avoids
/// consuming smudge RNG (or interning the InfDeath AnimType) too early.
pub(super) enum ConcreteDeathSmudgePlan {
    Infantry(crate::sim::world::InfantryDeathPostlude),
    Building,
}

/// Ares FootClass_Destroyed (10049080, hook 0x4D98C0) and
/// BuildingClass_Destroyed_UnitLost (10013F10, hook 0x44D760): a `DontScore=`
/// type is silent, a Foot speaks its `EVA.Lost` (Initialize's `EVA_UnitLost`,
/// or none) with a radar event, and a building only an `EVA.Lost` it sets,
/// without one.
#[cfg(test)]
#[cfg(tests_sim_combat_d_z)]
#[test]
fn ares_unit_lost_lines_follow_eva_lost_and_the_score_gate() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;
    use crate::rules::sound_ini::EvaRegistry;
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let ini = IniFile::from_str(
        "[InfantryTypes]\n0=E1\n1=E2\n2=E3\n[BuildingTypes]\n0=POWR\n1=PILL\n\
         [E1]\nStrength=1\n[E2]\nStrength=1\nDontScore=yes\n[E3]\nStrength=1\nEVA.Lost=none\n\
         [POWR]\nStrength=1\n[PILL]\nStrength=1\nEVA.Lost=EVA_StructureSold\n",
    );
    let mut rules = RuleSet::from_ini(&ini).unwrap();
    let eva = EvaRegistry::from_ini(&IniFile::from_str(
        "[DialogList]\n0=EVA_UnitLost\n1=EVA_StructureSold\n\
         [EVA_UnitLost]\nAllied=LOST\n[EVA_StructureSold]\nAllied=SOLD\n",
    ));
    rules.bind_type_eva_references(&ini, &eva);
    let owner = InternedId::from_index(1);
    let type_id = InternedId::from_index(2);
    let object = |name: &str| rules.object(name).unwrap();
    // The Ares part every event of an Ares game carries.
    let line = |event: UnitLostEvent| {
        let ares = event.ares.expect("an Ares event carries its line");
        (ares.eva, ares.radar_event)
    };
    let foot = |name: &str| {
        death_announcement_event(
            object(name),
            type_id,
            EntityCategory::Infantry,
            3,
            4,
            owner,
            rules.ares_form(),
        )
        .map(line)
    };
    assert_eq!(foot("E1"), Some(("EVA_UnitLost".to_owned(), true)));
    assert_eq!(foot("E2"), None);
    assert_eq!(foot("E3"), None);
    let building =
        |name: &str| ares_building_lost_event(object(name), type_id, 3, 4, owner).map(line);
    assert_eq!(building("POWR"), None);
    assert_eq!(
        building("PILL"),
        Some(("EVA_StructureSold".to_owned(), false))
    );
}
