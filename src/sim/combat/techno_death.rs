//! Death announcements, weapon and sound selection, and lifecycle stages.
//! Destruction effects own debris selection and admission.

use super::*;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::movement::navcom::navigation_target_coordinate;
use crate::sim::projectile::ProjectileDetonationReason;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::dispatch_unit_lost_events;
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
    if category.is_structure() || obj.spawned {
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
    let impact = ProjectileCoord::new(impact.x, impact.y, impact.z);
    let impact = if rules.phobos() {
        explode_at_owner(object, impact, warhead, weapon, rules, interner)
    } else {
        impact
    };
    Some(ProjectileDetonation {
        projectile_id: id,
        source_id,
        target: ProjectileTarget::Entity(id),
        impact,
        payload: ProjectilePayload::new(
            damage,
            warhead,
            weapon.projectile.as_deref().map(|id| interner.intern(id)),
            weapon.bright,
        )
        .with_installed_weapon(Some(weapon_ref)),
        // The original's bullet is never placed on the map.
        reason: if rules.phobos() {
            ProjectileDetonationReason::AttachEffectShot
        } else {
            ProjectileDetonationReason::DeathWeapon
        },
    })
}

/// Where Phobos has a death weapon go off: `TechnoClass_FireDeathWeapon_ProjectileFix`
/// (`0x0070D77F`) moves the bullet to `at`, its owner's GetCoords, and calls
/// `Explode(true)` instead of `DetonateAtCoord`. The bullet's Target is the
/// owner too (`0x0070D753`), so [`resolve_impact_coord`] takes a building's
/// `TargetCoordOffset=` point, as for any shot that reaches it. For an
/// `Inviso=` one Phobos drops the `Airburst=` and `EMEffect=` tests (`0x00468E61`,
/// `0x00468E9F`).
fn explode_at_owner(
    object: &ObjectType,
    at: ProjectileCoord,
    warhead: InternedId,
    weapon: &WeaponType,
    rules: &RuleSet,
    interner: &StringInterner,
) -> ProjectileCoord {
    use crate::sim::projectile::{
        ImpactLadderBullet, ImpactLadderTarget, ImpactLadderWorld, resolve_impact_coord,
    };
    let projectile = weapon
        .projectile
        .as_deref()
        .and_then(|id| rules.projectile(id));
    let inviso = projectile.is_some_and(|projectile| projectile.inviso);
    // Zero for anything but a building.
    let offset = object.target_coord_offset();
    let target = ImpactLadderTarget {
        coords: at,
        aim: at,
        offset_coords: ProjectileCoord::new(
            at.x.wrapping_add(offset[0]),
            at.y.wrapping_add(offset[1]),
            at.z.wrapping_add(offset[2]),
        ),
        // Every arm but a building's offset answers `at`.
        in_air: false,
        ground_layer: true,
        distance: 0,
        building_offset: offset != [0; 3],
    };
    resolve_impact_coord(
        &ImpactLadderBullet {
            location: at,
            reference: ProjectileCoord::new(0, 0, 0),
            impact_flag: true,
            inaccurate: projectile.is_some_and(|projectile| projectile.inaccurate),
            airburst: !inviso && projectile.is_some_and(|projectile| projectile.airburst_arm(true)),
            arcing: false,
            homing: false,
        },
        &ImpactLadderWorld {
            target: Some(target),
            em_effect: !inviso
                && interner
                    .warhead_type(warhead, rules)
                    .is_some_and(|warhead| warhead.em_effect),
        },
    )
}

/// World-owned lifecycle work at the concrete receiver's native boundaries.
/// Building garrison ejection follows the shared Techno death arm; represented
/// UnInit follows the concrete death effects before the next outer receiver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FatalLifecycleStage {
    /// Building442625..44264C: eject its garrison and switch off its light
    /// after Techno death effects and saved-contact callbacks, immediately
    /// before DestructionEffects442665. Cargo cleanup follows SpawnSurvivors.
    BeforeBuildingDestruction,
    AfterDeathEffects,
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
