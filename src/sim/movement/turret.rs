//! Turret rotation system — the `UnitClass::Facing_Update @ 0x00736990` port.
//!
//! Units with a barrel `FacingClass` have an independently rotating turret.
//! When attacking, the turret rotates toward the target at the unit's `ROT=`
//! speed. When the target is gone it holds the aim for
//! `GuardAreaTargetingDelay + 5` frames measured from the unit's OWN LAST SHOT
//! (`TechnoClass+0x120`), then returns to the hull — or leads toward the move
//! destination when one is set. In RA2 mode it returns at once: game.exe's
//! `Facing_Update @ 0x006FB890` has no hold. The weapon-fire alignment gate
//! lives in `sim/combat` and reads the same `FacingClass` animated value.
//!
//! ## Dependency rules
//! - Part of sim/ — depends on sim/components, sim/combat, rules/.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::util::direction_tables::facing16_from_delta;
use crate::util::fixed_math::SimFixed;

/// Compute 16-bit turret facing from source to target using lepton-precise
/// positions, providing sub-cell accuracy for targeting.
pub fn facing_toward_lepton(
    from_rx: u16,
    from_ry: u16,
    from_sub_x: SimFixed,
    from_sub_y: SimFixed,
    to_rx: u16,
    to_ry: u16,
    to_sub_x: SimFixed,
    to_sub_y: SimFixed,
) -> u16 {
    let from_lep_x: i32 = from_rx as i32 * 256 + from_sub_x.to_num::<i32>();
    let from_lep_y: i32 = from_ry as i32 * 256 + from_sub_y.to_num::<i32>();
    let to_lep_x: i32 = to_rx as i32 * 256 + to_sub_x.to_num::<i32>();
    let to_lep_y: i32 = to_ry as i32 * 256 + to_sub_y.to_num::<i32>();
    let dx: i32 = to_lep_x - from_lep_x;
    let dy: i32 = to_lep_y - from_lep_y;
    facing16_from_delta(dx, dy)
}

/// Convert an 8-bit facing to a 16-bit one (shifts into the upper byte).
/// No production caller; test fixtures author 8-bit facings.
#[cfg(any(test, feature = "test-support"))]
pub fn body_facing_to_turret(body: u8) -> u16 {
    (body as u16) << 8
}

// NO-DIFF (GSI-08.14) — one turret facing is right, and pass 1's premise was
// wrong. `TechnoClass` carries three `FacingClass` instances (0x18 stride): the
// barrel elevation at `+0x370` (`GameEntity::barrel_elevation`), the body at
// `+0x388` (`GameEntity::body_facing`) and the turret at `+0x3A0` (`+0x3B8` is
// `CurrentBurstIndex`, not a fourth). `barrel_facing` here is native's turret
// facing, and the fire location reads that same value — the claimed coupling to
// the FLH slice (`GSI-08.04`) does not exist. `TurretROT=` likewise does not
// exist in gamemd; the only `TurretRot`-shaped string in the image is
// `TurretRotateSound`, so driving turret rotation from `ROT=` is correct.

/// Lepton-precise facing from `entity` toward a resolved attack target, using
/// the target's own coordinate slot. gamemd reaches the target through
/// `DirectionToTarget @ 0x005F3DB0`, which calls `GetCoords` (vtable `+0x48`) on
/// both objects; for a `BuildingClass` that slot returns the FOUNDATION CENTRE,
/// not the north-west anchor cell. `combat::resolve_target_coords` applies the
/// same centre shift, so route through it rather than reading `position`.
pub fn facing_toward_target(
    entity: &GameEntity,
    target: &crate::sim::combat::TargetKind,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
) -> Option<u16> {
    let (trx, try_, tsx, tsy) =
        crate::sim::combat::resolve_target_coords(target, entities, terrain_objects, terrain)?;
    Some(facing_toward_lepton(
        entity.position.rx(),
        entity.position.ry(),
        entity.position.sub_x(),
        entity.position.sub_y(),
        trx,
        try_,
        tsx,
        tsy,
    ))
}

/// The turns requested after firing, before any actuator has moved.
/// The hull can be pinned halfway through a turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct UnitFacingUpdate {
    pub entity_id: u64,
    /// Absent when a turret should hold its aim.
    pub turret_destination: Option<u16>,
    /// Apply a spin after aiming, without updating the latch.
    pub turret_spins: bool,
    pub hull_destination: Option<u16>,
    /// An idle return starts after the rotation latch is sampled.
    pub turret_destination_is_idle_return: bool,
    /// A Wasm module's turret terms (`ext_state::modifiers`): the turret
    /// stays within their limit of the hull.
    pub held: Option<crate::sim::ext_state::modifiers::ModuleTurret>,
    /// Skip new aiming and preserve the rotation latch. A module can
    /// still constrain the turret's angle relative to the hull.
    pub halted: bool,
}

/// `UnitClass::Facing_Update @ 0x00736990` — verified this session by
/// `decompile_function` plus `disassemble_function`, which is where every
/// receiver binding below comes from (`LEA ECX,[ESI+0x3A0]` = turret at
/// `0x00736A1A`/`0x00736A26`/`0x00736A9F`/`0x00736AEA`/`0x00736BF3`;
/// `LEA [ESI+0x388]` = hull at `0x00736A0E`/`0x00736A66`/`0x00736BCF`). It
/// consumes no RNG and arms no timer other than the `FacingClass` countdown.
///
/// PURE READ — mutates neither the entity nor the store; the per-object
/// Fire→Facing host commits what it returns.
///
/// Native order, and what each arm does here:
///
/// **A. AIM** (`0x00736997`..`0x00736A89`), only when `Target != 0` AND the
/// latch `+0x6AF` is clear. `tgt = DirectionToTarget(this, Target)`.
/// - `Turret=yes`: fetch the current weapon slot through vtable `+0x3F4`; skip
///   the whole aim when its `WeaponType` sets `OmniFire=` (`+0x12B`, checked at
///   `0x007369F4`) — an omni weapon never turns the turret. Otherwise
///   `turret.Set(tgt)`.
/// - `Turret=no`: only when `SpeedType == Track` (`Type+0x67C == 1`), no NavCom
///   and the locomotor reports not-moving, and then only when the ANIMATED hull
///   already equals `tgt` exactly (`0x00736A78` compares the low word) — the
///   mid-arc pass-through pin.
///
/// **B. TURRET SPINS** (`0x00736A95`..`0x00736BDD`), tested after arm A when
/// `TurretSpins` is set. A target can first set its aim at `0x00736A89`; the
/// spin arm then samples turret `Current` and issues a second Set, which
/// becomes the final same-frame destination. The type flag is read at
/// `0x00713357`..`0x00713371`. Its formula and Set execute in
/// `apply_unit_facing`, after any arm-A Set, because `Current` observes that
/// first write. This branch bypasses the ordinary latch and idle path, leaving
/// the prior latch byte unchanged.
///
/// **C. IDLE** (`0x00736A8E`..`0x00736BDD`) when the spin branch is not taken.
/// The latch is cleared
/// unconditionally at `0x00736AD5`, before the `Turret=` test, so a turretless
/// unit leaves this arm with a clear latch and nothing else. For a turret:
/// still rotating → re-arm the latch and stop; target still held → stop;
/// otherwise the idle return, gated on
/// `frame - LastFireFrame(+0x120) >= GuardAreaTargetingDelay(Rules+0xE04) + 5`
/// (41 frames in stock) and suppressed while the unit is bunkered (`+0x2E4`)
/// or is a deployed (`+0x6E0`) `IsSimpleDeployer=` type (`0x00736B60..0x00736B78`),
/// such as a deployed Siege Chopper, which holds its last aim. RA2 mode
/// has none of these holds (game.exe `0x006FBA1F..0x006FBA7E`).
/// The destination is the MOVE DESTINATION when a NavCom is set, else the hull
/// heading. The latch VALUE is committed by `apply_unit_facing` rather than
/// here, because native's store sits between this arm's two `Set` calls — see
/// [`UnitFacingUpdate::turret_destination_is_idle_return`].
///
/// **D. CACHE** (`0x00736BE2`) writes `+0x4A0 = Is_Rotating()`; that field has
/// no verified consumer, so it is not modelled.
///
/// Native execution of this arm pair frame by frame:
/// `tools/spatial_oracle/turret_cadence.py`.
///
/// RESIDUAL (GSI-08.14) — one Facing_Update input has no VERA analogue:
/// - The per-weapon-slot lock byte `WeaponStruct+0x18` (`0x00736A02`,
///   `0x00736B96`). Executed: with a target it aims the turret at the hull's
///   current facing instead of the target, and its idle return ignores the
///   NavCom. Trigger: a turret-locked weapon slot. Frequency: none in retail;
///   no stock type authors the adjacent `WeaponXTurretLocked` art key.
///   Downstream risk: the aim feeds the fire-facing gate, so a modded locked
///   weapon would fire on VERA's aim, not native's.
///
/// Recoil's separate presentation state (+3D8/+3F8) is owned by the
/// `Columns.voxel_recoil` store column; it does not change aim or consume RNG.
#[cfg(test)]
pub(crate) fn facing_update(
    entity: &GameEntity,
    entity_store: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    interner: &crate::sim::intern::StringInterner,
    binary_frame: u32,
) -> UnitFacingUpdate {
    let initial_latch = entity_store
        .turret_rotation_latch(entity.stable_id())
        .unwrap_or_default();
    let body_facing = entity_store
        .body_facing(entity.stable_id())
        .unwrap_or_default();
    let attack_target = entity_store.attack_target_of(entity.stable_id());
    facing_update_with_hot(
        entity,
        initial_latch,
        body_facing,
        attack_target,
        None,
        None,
        entity_store,
        terrain_objects,
        terrain,
        rules,
        interner,
        binary_frame,
    )
}

/// Direct-slot [`facing_update`] reading `turret_rotation_latch`, `body_facing`,
/// `attack_target`, and `last_fire_frame` from `slot` without hashing `entity.stable_id()`.
pub(crate) fn facing_update_at_slot(
    slot: crate::sim::entity_store::EntitySlot,
    entity: &GameEntity,
    entity_store: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    interner: &crate::sim::intern::StringInterner,
    binary_frame: u32,
    shot_facing: Option<u16>,
) -> UnitFacingUpdate {
    if facing_update_halted(
        rules.phobos(),
        entity.is_under_emp(entity_store.unit_death_counter_at(slot)),
    ) {
        return UnitFacingUpdate {
            entity_id: entity.stable_id(),
            // EMP stops aiming. The module's angle limit still applies
            // when the hull turns or the limit changes.
            held: entity.module_turret(),
            halted: true,
            ..UnitFacingUpdate::default()
        };
    }
    let initial_latch = entity_store.turret_rotation_latch_at(slot);
    let body_facing = entity_store.body_facing_at(slot);
    let attack_target = entity_store.attack_target_at(slot).target();
    let last_fire = Some(entity_store.last_fire_frame_at(slot).frame());
    facing_update_with_hot(
        entity,
        initial_latch,
        body_facing,
        attack_target,
        shot_facing,
        last_fire,
        entity_store,
        terrain_objects,
        terrain,
        rules,
        interner,
        binary_frame,
    )
}

/// Phobos `UnitClass_UpdateRotation_TurretFacing_EMP` (hook `0x00736990`)
/// skips the whole of Facing_Update for a unit under EMP. gamemd turns its
/// turret back to the hull all the same, and so does Phobos for one that is
/// only Deactivated (a Robot Tank without its Control Center).
fn facing_update_halted(phobos: bool, under_emp: bool) -> bool {
    phobos && under_emp
}

fn facing_update_with_hot(
    entity: &GameEntity,
    initial_latch: crate::sim::world::unit_post::TurretRotationLatch,
    body_facing: super::FacingClass,
    attack_target: Option<crate::sim::combat::TargetKind>,
    shot_facing: Option<u16>,
    last_fire: Option<i64>,
    entity_store: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    interner: &crate::sim::intern::StringInterner,
    binary_frame: u32,
) -> UnitFacingUpdate {
    let entities = entity_store;
    let mut out = UnitFacingUpdate {
        entity_id: entity.stable_id(),
        turret_destination: None,
        turret_spins: false,
        hull_destination: None,
        turret_destination_is_idle_return: false,
        held: entity.module_turret(),
        halted: false,
    };
    let obj = interner.object_type(entity.type_ref(), rules);
    let has_turret = entity.barrel_facing.is_some();

    // --- A. AIM ---------------------------------------------------------
    // The latch is tested before DirectionToTarget, a pure read, so a held
    // arc asks none (VERA-only order, results unchanged).
    let target_facing: Option<u16> = if initial_latch.is_set() {
        None
    } else {
        shot_facing.or_else(|| {
            attack_target.and_then(|attack| {
                facing_toward_target(entity, &attack, entity_store, terrain_objects, terrain)
            })
        })
    };
    if let Some(tgt) = target_facing {
        if has_turret {
            let selected = obj.and_then(|obj| {
                crate::sim::combat::combat_weapon::current_weapon(
                    entity, obj, entities, rules, interner,
                )
            });
            if !selected.is_some_and(|weapon| weapon.omni_fire) {
                out.turret_destination = Some(match (out.held, &entity.barrel_facing) {
                    (Some(held), Some(barrel)) => {
                        let hull = body_facing.current(binary_frame);
                        // VERA: a standing unit turns its hull until the
                        // target is inside the turret's limit, unless a tank
                        // bunker or its deployment holds the hull.
                        if held.within(hull, tgt) != tgt
                            && entity.bunker.link().installed_in().is_none()
                            && !entity.is_fully_deployed()
                            && entity.navigation.nav_com().is_none()
                            && super::motion_query::is_moving(entity) != Some(true)
                        {
                            out.hull_destination = Some(tgt);
                        }
                        held.aim(hull, barrel.current(binary_frame), tgt)
                    }
                    _ => tgt,
                });
            }
        } else if obj
            .is_some_and(|o| o.speed_type == crate::rules::locomotor_type::SpeedType::Track)
            // No NavCom (`+0x5A4`, `0x00736A38`) and the locomotor's Is_Moving
            // (ILocomotion+0x10, `0x00736A5F`) false. A pending order is
            // neither; a locomotor the query does not answer reads as still.
            && entity.navigation.nav_com().is_none()
            && super::motion_query::is_moving(entity) != Some(true)
            && body_facing.current(binary_frame) == tgt
        {
            out.hull_destination = Some(tgt);
        }
    }

    // Native tests Type+0xD21 after arm A and directly jumps to the spin Set,
    // bypassing the ordinary latch and idle-return path. The second Set must
    // remain in the writer so it samples Current after arm A's optional Set.
    //
    // Kratos `Wreck` (`kratos_freeze`) hooks that test at `0x00736A95` and
    // jumps to `0x00736AD5` while the techno is frozen
    // (`UnitClass_Rotation_Update_Freezing_TurretSpins` in
    // `src/Hooks/TechnoExtHook.cpp`). `0x00736AD5` is arm C's latch clear, so
    // the spin arm is skipped and the ordinary idle path still runs — the
    // turret stops spinning rather than freezing in place.
    let frozen = rules.kratos()
        && (entity.kratos_ae_frozen() || obj.is_some_and(|object| object.kratos_freeze().frozen()));
    let spinning_type = obj.is_some_and(|object| object.turret_spins);
    if has_turret && spinning_type && !frozen {
        out.turret_spins = true;
        return out;
    }

    // --- B. IDLE --------------------------------------------------------
    // The `+0x6AF` write itself is NOT made here — `apply_unit_facing` makes
    // it, between the two `Set` calls, exactly where `0x00736B16` sits. What
    // this arm still owns is the BRANCH: native picks between "commit to the
    // arc" and "idle return" with `Is_Rotating(+0x3A0)` evaluated AFTER arm A's
    // `Set` (`CALL 0x004C9480` at `0x00736AF2`), while the read below runs
    // before it. The two agree in every reachable case, which is why the branch
    // may stay in this pure read: arm A only `Set`s when a target exists, the
    // idle return only runs when none does, and when native's post-`Set`
    // `Is_Rotating` is false with a target held it falls into the idle arm and
    // is thrown straight back out by the `Target != 0` test at `0x00736B21`.
    if has_turret {
        let barrel = entity.barrel_facing.as_ref().expect("has_turret");
        // `0x00736AF9` not taken — the unit has committed to an arc, arm A
        // stays shut until it finishes, and there is no idle return on that
        // path (`JMP 0x00736BE2` at `0x00736B1C`). The turret therefore steps
        // in completed turns instead of re-snapshotting `prev` every frame
        // against a mover.
        let committed_to_an_arc = barrel.is_rotating(binary_frame);
        if !committed_to_an_arc && attack_target.is_none() {
            let dwell =
                i64::from(rules.general.guard_area_targeting_delay) + NATIVE_IDLE_TURRET_DWELL_BIAS;
            let last_fire = last_fire.unwrap_or_else(|| {
                entity_store
                    .last_fire_frame(entity.stable_id())
                    .unwrap_or_default()
                    .frame()
            });
            let dwell_elapsed = i64::from(binary_frame) - last_fire >= dwell;
            // `+0x2E4` — a tank riding a Battle Bunker holds its aim forever,
            // as does a deployed simple deployer (`0x00736B60..0x00736B78`).
            let bunkered = entity.bunker.link().installed_in().is_some();
            let deployed_simple_deployer =
                obj.is_some_and(|obj| obj.is_simple_deployer) && entity.is_fully_deployed();
            // Facing_Update736BA3..736BB9 keeps the last aim while a
            // Magnetron's +6AD latch and NavCom are both set. This is the
            // lift owner's byte, not generic locomotor piggyback state;
            // Imbue710326/710352 sets the destination and latch, and
            // Jumpjet End_Piggyback54DA50 clears the latch on landing.
            // Native controls: turret_cadence.json idle_navcom_magnetron.
            // Phobos `UnitClass_UpdateRotation_TurretFacing_Jumpjet` skips
            // the hold and the destination aim on a Jumpjet locomotor.
            // It excludes spinning types even if Kratos stopped the spin.
            let jumpjet_rests_on_hull = rules.phobos()
                && !spinning_type
                && entity.locomotor.as_ref().is_some_and(|locomotor| {
                    locomotor.active_kind() == crate::rules::locomotor_type::LocomotorKind::Jumpjet
                });
            let lifted_with_destination = !jumpjet_rests_on_hull
                && entity.lift().swap_active()
                && entity.navigation.nav_com().is_some();
            // RA2's Facing_Update (game.exe 0x006FB890) has none of these
            // holds: its idle path (0x006FBA1F..0x006FBA7E) has no dwell,
            // bunker or deployed-simple-deployer test (YR 0x00736B2F..
            // 0x00736B7C) and no +0x6AD test (YR 0x00736BB1), so an idle
            // turret turns back on the first frame its target is gone.
            let idle_return_allowed = (rules.ra2()
                || (dwell_elapsed
                    && !bunkered
                    && !deployed_simple_deployer
                    && !lifted_with_destination))
                && turret_response_allows(
                    obj,
                    entity,
                    entity_store.on_bridge(entity.stable_id()),
                    terrain,
                    rules,
                );
            if idle_return_allowed {
                let hull = body_facing.current(binary_frame);
                let native = || {
                    (!jumpjet_rests_on_hull)
                        .then(|| {
                            nav_destination_facing(entity, entity_store, terrain_objects, terrain)
                        })
                        .flatten()
                        .unwrap_or(hull)
                };
                out.turret_destination = Some(match out.held {
                    Some(held) => {
                        let rest = held
                            .rest
                            .map_or_else(native, |rest| hull.wrapping_add(rest));
                        held.aim(hull, barrel.current(binary_frame), rest)
                    }
                    None => native(),
                });
                // `Set` at `0x00736BDD`, which native reaches only AFTER the
                // `+0x6AF` store — so the arc this starts leaves the latch
                // clear on its first frame.
                out.turret_destination_is_idle_return = true;
            }
        }
    }

    out
}

/// Compute the `TurretSpins` destination from the barrel's animated Current
/// value after arm A's optional Set. Native instructions at
/// `UnitClass::Facing_Update @ 0x00736AB7`..`0x00736ACB` shift, increment,
/// mask to one byte, add 8, then shift into the high byte before calling the
/// shared `FacingClass::Set @ 0x004C9220` at `0x00736BDD`. RA2's game.exe
/// calls `FacingClass::Snap` there instead (`0x006FB9D0`).
pub(crate) fn turret_spin_destination(current: u16) -> u16 {
    u16::from(crate::util::direction_tables::round_facing16_to_8(current))
        .wrapping_add(8)
        .wrapping_shl(8)
}

/// Phobos `UnitClass_RotationAI_TurretResponse` (hook `0x00736B60`): when the
/// vehicle loses its target, `TurretResponse=false` keeps the turret where it
/// points; unset keeps the native "cannot move" condition (`Speed=0` or a
/// `MovementRestrictedTo` mismatch). Explicit `TurretResponse=true` overrides
/// that condition and lets the turret return to the hull.
fn turret_response_allows(
    obj: Option<&crate::rules::object_type::ObjectType>,
    entity: &GameEntity,
    on_bridge: bool,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
) -> bool {
    if !rules.phobos() {
        return true;
    }
    if let Some(explicit) = obj.and_then(|obj| obj.turret_response()) {
        return explicit;
    }
    let Some(obj) = obj else {
        return true;
    };
    // Phobos `FootExt::CannotMove`: a lifted object's holder is its
    // `LocomotorSource`, so it is never treated as unable to move.
    if entity.lift().source().is_some() {
        return true;
    }
    if entity.driver_killed() || obj.speed == 0 {
        return false;
    }
    let Some(restricted) = obj.movement_restricted_to else {
        return true;
    };
    let Some(mut land_type) = terrain
        .and_then(|terrain| terrain.cell(entity.position.rx(), entity.position.ry()))
        .map(|cell| cell.land_type)
    else {
        return true;
    };
    // Tunnel movement ignores `MovementRestrictedTo` except for Jumpjets.
    if land_type == crate::rules::terrain_rules::LandType::Tunnel.as_index()
        && obj.locomotor != crate::rules::locomotor_type::LocomotorKind::Jumpjet
    {
        return true;
    }
    // A deck over water or beach is compared as Road.
    let water = crate::rules::terrain_rules::LandType::Water.as_index();
    let beach = crate::rules::terrain_rules::LandType::Beach.as_index();
    if on_bridge && (land_type == water || land_type == beach) {
        land_type = crate::rules::terrain_rules::LandType::Road.as_index();
    }
    restricted.as_index() == land_type
}

/// The `+5` the idle-return comparison adds to `GuardAreaTargetingDelay`
/// (`ADD EDX,0x5` at `0x00736B4B`), giving 41 frames in stock.
const NATIVE_IDLE_TURRET_DWELL_BIAS: i64 = 5;

/// The idle turret's aim when a move order is live: the NavCom (`+0x5A4`,
/// read at `0x00736BA3`) through `DirectionToTarget @ 0x005F3DB0`
/// (`0x00736BC3`), the helper arm A aims with.
fn nav_destination_facing(
    entity: &GameEntity,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
) -> Option<u16> {
    let nav_com = entity.navigation.nav_com()?;
    facing_toward_target(entity, &nav_com.into(), entities, terrain_objects, terrain)
}

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use super::*;

    #[test]
    fn gunner_selection_controls_omni_fire_before_the_first_shot_and_after_reset() {
        use crate::rules::ini_parser::IniFile;
        use crate::sim::combat::TargetKind;
        for ares_way in [false, true] {
            let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
            let rules = RuleSet::from_ini(&IniFile::from_str(
                "[VehicleTypes]\n0=FV\n[InfantryTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
             [FV]\nTurret=yes\nTurretCount=4\nGunner=yes\nWeaponCount=3\n\
             NormalTurretWeapon=0\nMachineGunTurretWeapon=2\n\
             Weapon1=Direct\nWeapon2=Direct\nWeapon3=Omni\n\
             [Direct]\nDamage=10\nROF=20\nRange=6\nWarhead=WH\n\
             [Omni]\nDamage=10\nROF=20\nRange=6\nWarhead=WH\nOmniFire=yes\n\
             [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
            ))
            .unwrap();
            let object = rules.object("FV").unwrap();
            let mut entity = GameEntity::test_default(1, "FV", "Americans", 5, 5);
            entity.barrel_facing = Some(crate::sim::movement::FacingClass::new(0, 5));
            let mut sim = crate::sim::world::Simulation::new();
            sim.interner = crate::sim::intern::test_interner();
            sim.substrate.entities.insert(entity);
            sim.substrate
                .entities
                .attack_target_mut_for_test(1)
                .unwrap()
                .set_for_test(Some(TargetKind::Cell(10, 5)));
            for (mode, turns) in [(0, true), (2, false), (0, true)] {
                sim.substrate
                    .entities
                    .get_mut(1)
                    .unwrap()
                    .set_gunner_weapon(mode, object, ares_way);
                let entity = sim.substrate.entities.get(1).unwrap();
                assert_eq!(
                    facing_update(
                        entity,
                        &sim.substrate.entities,
                        &sim.terrain_objects,
                        sim.map.resolved_terrain.as_ref(),
                        &rules,
                        &sim.interner,
                        100
                    )
                    .turret_destination
                    .is_some(),
                    turns,
                    "selected mode {mode} must govern facing without a previous shot",
                );
            }
        }
    }

    #[test]
    fn test_facing_toward_lepton_cardinal() {
        use crate::util::fixed_math::SimFixed;
        let center = SimFixed::from_num(128);
        // Target 5 cells east: should be ~16384 (E).
        let f = facing_toward_lepton(10, 10, center, center, 15, 10, center, center);
        assert!((f as i32 - 16384).abs() < 2, "east facing={f}");
        // Target 5 cells south: should be ~32768 (S).
        let f = facing_toward_lepton(10, 10, center, center, 10, 15, center, center);
        assert!((f as i32 - 32768).abs() < 2, "south facing={f}");
    }

    #[test]
    fn test_facing_toward_lepton_subcell_precision() {
        use crate::util::fixed_math::SimFixed;
        // Same cell, but target is at sub_x=200, sub_y=128 vs source at sub_x=50, sub_y=128.
        // Delta: dx_lep = +150, dy_lep = 0 → pure east → ~16384.
        let f = facing_toward_lepton(
            10,
            10,
            SimFixed::from_num(50),
            SimFixed::from_num(128),
            10,
            10,
            SimFixed::from_num(200),
            SimFixed::from_num(128),
        );
        assert!((f as i32 - 16384).abs() < 2, "sub-cell east facing={f}");
    }

    /// Retail RA2's `Facing_Update` (game.exe 0x006FB890) lacks YR's
    /// `0x00736B2F..0x00736B7C` idle gate: no 41-frame dwell after the last
    /// shot, no bunker/deploy hold. The turret returns on the frame its target
    /// disappears; YR holds the aim.
    #[test]
    fn ra2_idle_turret_returns_without_yr_dwell_gate() {
        use crate::rules::ini_parser::IniFile;
        use crate::sim::world::Simulation;
        let rules_ini = "[VehicleTypes]\n0=MTNK\n[InfantryTypes]\n[AircraftTypes]\n\
             [BuildingTypes]\n[MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nROT=5\n\
             Turret=yes\nPrimary=105mm\n[105mm]\nDamage=65\nROF=50\nRange=6\n\
             Warhead=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n";
        let mut rules = RuleSet::from_ini(&IniFile::from_str(rules_ini)).unwrap();
        let mut sim = Simulation::new();
        sim.interner = crate::sim::intern::test_interner();
        let id = sim
            .spawn_object("MTNK", "Russians", 5, 5, 0, &rules)
            .unwrap();
        sim.substrate.entities.get_mut(id).unwrap().barrel_facing =
            Some(crate::sim::movement::FacingClass::new(0, 100));
        // A shot on this very frame: YR's 41-frame dwell is still running.
        sim.substrate
            .entities
            .last_fire_frame_mut_for_test(id)
            .unwrap()
            .set_for_test(100);

        let read = |sim: &Simulation, rules: &RuleSet| {
            facing_update(
                sim.substrate.entities.get(id).unwrap(),
                &sim.substrate.entities,
                &sim.terrain_objects,
                sim.map.resolved_terrain.as_ref(),
                rules,
                &sim.interner,
                100,
            )
        };
        let check = |sim: &Simulation, rules: &RuleSet, label: &str| {
            let yr = read(sim, rules);
            assert!(
                yr.turret_destination.is_none(),
                "{label}: YR must hold the aim for GuardAreaTargetingDelay + 5 frames"
            );
            let ra2 = {
                let mut ra2_rules = rules.clone();
                ra2_rules.set_ra2_for_test(true);
                read(sim, &ra2_rules)
            };
            assert!(
                ra2.turret_destination.is_some() && ra2.turret_destination_is_idle_return,
                "{label}: RA2 must start the idle return on the first frame without a target"
            );
        };

        rules.set_ra2_for_test(false);
        check(&sim, &rules, "bare tank");

        // A bunkered tank is YR's strongest idle hold (`+0x2E4`); RA2 has no
        // such test and must still return. This also guards the whole-gate
        // short-circuit: leaving any YR sub-gate live would fail here.
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .bunker
            .set_bunker_link_for_test(crate::sim::docking::bunker_link::BunkerLink::Installed(1));
        check(&sim, &rules, "bunkered tank");
    }

    /// RA2's spin arm calls `0x004B8B10` (Snap) where YR calls
    /// `0x004C9220` (Set). The same input must land instantly in RA2 and
    /// interpolate at `ROT=` in YR.
    #[test]
    fn ra2_turret_spins_snap_where_yr_rotates() {
        use crate::rules::ini_parser::IniFile;
        use crate::sim::combat::UnitFacingUpdate;
        use crate::sim::world::Simulation;
        use crate::sim::world::unit_post::apply_unit_facing;
        let rules_ini = "[VehicleTypes]\n0=MTNK\n[InfantryTypes]\n[AircraftTypes]\n\
             [BuildingTypes]\n[MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nROT=5\n\
             Turret=yes\nTurretSpins=yes\nPrimary=105mm\n[105mm]\nDamage=65\nROF=50\n\
             Range=6\nWarhead=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n";
        let mut rules = RuleSet::from_ini(&IniFile::from_str(rules_ini)).unwrap();
        let mut sim = Simulation::new();
        sim.interner = crate::sim::intern::test_interner();
        let id = sim
            .spawn_object("MTNK", "Russians", 5, 5, 0, &rules)
            .unwrap();
        let update = UnitFacingUpdate {
            entity_id: id,
            turret_destination: None,
            turret_spins: true,
            hull_destination: None,
            turret_destination_is_idle_return: false,
            held: None,
            halted: false,
        };
        let expected = turret_spin_destination(0x4000);
        let reset = |sim: &mut Simulation| {
            sim.substrate.entities.get_mut(id).unwrap().barrel_facing =
                Some(crate::sim::movement::FacingClass::new(0x4000, 5));
        };

        reset(&mut sim);
        rules.set_ra2_for_test(false);
        apply_unit_facing(
            &mut sim.substrate.entities,
            &[update],
            &rules,
            &sim.interner,
            100,
        );
        let yr = sim
            .substrate
            .entities
            .get(id)
            .unwrap()
            .barrel_facing
            .as_ref()
            .unwrap();
        assert_ne!(
            yr.current(100),
            expected,
            "YR must interpolate the spin step"
        );

        reset(&mut sim);
        rules.set_ra2_for_test(true);
        apply_unit_facing(
            &mut sim.substrate.entities,
            &[update],
            &rules,
            &sim.interner,
            100,
        );
        let ra2 = sim
            .substrate
            .entities
            .get(id)
            .unwrap()
            .barrel_facing
            .as_ref()
            .unwrap();
        assert_eq!(ra2.current(100), expected, "RA2 must snap the spin step");
        assert!(!ra2.is_rotating(100), "RA2's snap starts no arc");
    }

    /// Phobos `UnitClass_UpdateRotation_TurretFacing_Jumpjet`: with a NavCom
    /// still set, an ordinary Jumpjet turret rests on the hull. A ground
    /// vehicle keeps aiming at its destination, and with
    /// the switch off a lifted vehicle keeps its last aim.
    #[test]
    fn phobos_rests_an_idle_jumpjet_turret_on_the_hull() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::locomotor_type::LocomotorKind;
        use crate::sim::movement::FacingClass;
        use crate::sim::world::Simulation;
        const HULL: u16 = 0xC000;
        const NAV: u16 = 0x3FFF;
        let mut rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=MTNK\n[InfantryTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
             [MTNK]\nStrength=300\nSpeed=6\nROT=5\nTurret=yes\n",
        ))
        .unwrap();
        for (phobos, kind, lifted, expected) in [
            (true, LocomotorKind::Jumpjet, false, Some(HULL)),
            (true, LocomotorKind::Jumpjet, true, Some(HULL)),
            (true, LocomotorKind::Drive, false, Some(NAV)),
            (false, LocomotorKind::Jumpjet, false, Some(NAV)),
            (false, LocomotorKind::Jumpjet, true, None),
        ] {
            rules.set_phobos_for_test(phobos);
            let mut sim = Simulation::new();
            sim.interner = crate::sim::intern::test_interner();
            let id = sim
                .spawn_object("MTNK", "Russians", 5, 5, 0, &rules)
                .unwrap();
            let entities = &mut sim.substrate.entities;
            let tank = entities.get_mut(id).unwrap();
            tank.barrel_facing = Some(FacingClass::new(0, 5));
            tank.lift_mut().set_swap_active_for_test(lifted);
            tank.locomotor =
                Some(crate::sim::movement::locomotor::LocomotorState::for_test_kind(kind));
            tank.navigation
                .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::cell(10, 5)));
            *entities.body_facing_mut_for_test(id).unwrap() = FacingClass::new(HULL, 5);
            let update = facing_update(
                sim.substrate.entities.get(id).unwrap(),
                &sim.substrate.entities,
                &sim.terrain_objects,
                None,
                &rules,
                &sim.interner,
                1_000,
            );
            assert_eq!(
                update.turret_destination, expected,
                "Phobos {phobos}, {kind:?}, lifted {lifted}"
            );
        }
    }
}

#[cfg(all(test, tests_sim_movement))]
mod halted_tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::movement::FacingClass;

    #[test]
    fn only_phobos_halts_an_emp_struck_unit() {
        for under_emp in [false, true] {
            assert!(!facing_update_halted(false, under_emp));
            assert_eq!(facing_update_halted(true, under_emp), under_emp);
        }
    }

    #[test]
    fn a_halted_update_leaves_a_turning_turret_and_its_latch_alone() {
        let mut turret = FacingClass::new(0, 5);
        turret.set(0x4000, 100);
        let mut tank = GameEntity::test_default(1, "ROBO", "Americans", 5, 5);
        tank.barrel_facing = Some(turret);
        for (halted, writes) in [(true, false), (false, true)] {
            let write = crate::sim::world::unit_post::compute_pure_unit_facing(
                &tank,
                FacingClass::new(0, 5),
                Default::default(),
                None,
                &UnitFacingUpdate {
                    halted,
                    ..UnitFacingUpdate::default()
                },
                5,
                101,
                false,
                false,
            );
            assert_eq!(write.is_some(), writes, "halted {halted}");
        }
    }

    fn idle_tank(phobos: bool) -> (crate::sim::world::Simulation, RuleSet, u64) {
        let mut rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nGuardAreaTargetingDelay=36\n[VehicleTypes]\n0=ROBO\n\
             [ROBO]\nStrength=180\nArmor=light\nSpeed=10\nROT=5\nTurret=yes\n\
             Locomotor={4A582742-9839-11d1-B709-00A024DDAFD1}\n",
        ))
        .unwrap();
        rules.set_phobos_for_test(phobos);
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
        let id = sim
            .spawn_object("ROBO", "Americans", 10, 10, 0, &rules)
            .unwrap();
        let entities = &mut sim.substrate.entities;
        entities.get_mut(id).unwrap().barrel_facing = Some(FacingClass::new(0x4000, 5));
        (sim, rules, id)
    }

    #[test]
    fn tightening_a_turret_limit_during_emp_still_bounds_the_angle() {
        use crate::sim::ext_state::{Modifier, ModifierOp, ModuleSource, Stat};

        let (mut sim, rules, id) = idle_tank(true);
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .set_emp_remaining_for_test(1_000);
        let grid = crate::sim::world::path_grid_snapshot(&sim.map.path_grid).unwrap();
        for (limit, expected) in [(128, 0x4000), (32, 0x2000), (0, 0)] {
            sim.add_module_modifier(
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
                Modifier {
                    target: id,
                    stat: Stat::TurretTurnLimit,
                    op: ModifierOp::Override,
                    value: limit,
                    expires: None,
                    source: 0,
                    group: 1,
                    origin: ModuleSource::Mod,
                },
            )
            .expect("apply turn limit");
            let step = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 33);
            assert!(step.frame_committed);
            let entities = &sim.substrate.entities;
            assert!(entities.is_under_emp(id));
            let barrel = entities.get(id).unwrap().barrel_facing.unwrap();
            assert_eq!(
                barrel.current(sim.session.binary_frame()),
                expected,
                "limit {limit}"
            );
        }
    }

    /// The turret of an idle tank whose hull faces north, aimed east when it
    /// loses power (`offline`) or is struck by EMP, `frames` later, and again
    /// that long after it recovered.
    fn turret_after(phobos: bool, offline: bool, frames: u32) -> [u16; 2] {
        let (mut sim, rules, id) = idle_tank(phobos);
        let strike = |sim: &mut crate::sim::world::Simulation, struck: bool| {
            let entities = &mut sim.substrate.entities;
            if offline {
                entities
                    .status_mut_for_test(id)
                    .unwrap()
                    .deactivated_mut_for_test()
                    .set_for_test(struck);
            } else {
                entities
                    .get_mut(id)
                    .unwrap()
                    .set_emp_remaining_for_test(if struck { 10_000 } else { 0 });
            }
        };
        let turret = |sim: &mut crate::sim::world::Simulation| {
            for _ in 0..frames {
                let grid = crate::sim::world::path_grid_snapshot(&sim.map.path_grid).unwrap();
                let _ = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 33);
            }
            sim.substrate
                .entities
                .get(id)
                .unwrap()
                .barrel_facing
                .unwrap()
                .current(sim.session.binary_frame())
        };
        strike(&mut sim, true);
        let struck = turret(&mut sim);
        strike(&mut sim, false);
        [struck, turret(&mut sim)]
    }

    #[test]
    fn an_emp_struck_tanks_turret_stays_where_it_points_with_phobos() {
        assert_eq!(turret_after(false, false, 120), [0, 0]);
        assert_eq!(turret_after(true, false, 120), [0x4000, 0]);
        // Lost power alone holds no turret.
        assert_eq!(turret_after(false, true, 120), [0, 0]);
        assert_eq!(turret_after(true, true, 120), [0, 0]);
    }

    #[test]
    fn turret_response_uses_phobos_cannot_move_branches() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::terrain_rules::LandType;
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nPhobos=yes\n[VehicleTypes]\n0=TANK\n1=JET\n2=ROAD\n3=FIXED\n\
             [TANK]\nStrength=100\nSpeed=5\nMovementRestrictedTo=Water\n\
             [JET]\nStrength=100\nSpeed=5\nMovementRestrictedTo=Water\n\
             Locomotor={92612C46-F71F-11d1-AC9F-006008055BB5}\n\
             [ROAD]\nStrength=100\nSpeed=5\nMovementRestrictedTo=Road\n\
             [FIXED]\nStrength=100\nSpeed=0\nMovementRestrictedTo=Water\n",
        ))
        .unwrap();
        let terrain = |land: LandType| {
            crate::map::resolved_terrain::test_grid(16, 16, |rx, ry| {
                let mut cell = crate::map::resolved_terrain::test_flat_cell(rx, ry);
                if (rx, ry) == (5, 5) {
                    cell.land_type = land.as_index();
                    cell.base_land_type = land.as_index();
                }
                cell
            })
        };
        let tank = GameEntity::test_default(1, "TANK", "Americans", 5, 5);
        let tank_obj = rules.object("TANK");
        let jet = GameEntity::test_default(2, "JET", "Americans", 5, 5);
        let jet_obj = rules.object("JET");
        let road = GameEntity::test_default(3, "ROAD", "Americans", 5, 5);
        let road_obj = rules.object("ROAD");
        let fixed = GameEntity::test_default(4, "FIXED", "Americans", 5, 5);
        let fixed_obj = rules.object("FIXED");

        let water = terrain(LandType::Water);
        let clear = terrain(LandType::Clear);
        let beach = terrain(LandType::Beach);
        let tunnel = terrain(LandType::Tunnel);

        assert!(turret_response_allows(
            tank_obj,
            &tank,
            false,
            Some(&water),
            &rules
        ));
        assert!(!turret_response_allows(
            tank_obj,
            &tank,
            false,
            Some(&clear),
            &rules
        ));
        assert!(!turret_response_allows(
            tank_obj,
            &tank,
            true,
            Some(&water),
            &rules
        ));
        assert!(turret_response_allows(
            road_obj,
            &road,
            true,
            Some(&water),
            &rules
        ));
        assert!(turret_response_allows(
            road_obj,
            &road,
            true,
            Some(&beach),
            &rules
        ));
        assert!(turret_response_allows(
            tank_obj,
            &tank,
            false,
            Some(&tunnel),
            &rules
        ));
        assert!(!turret_response_allows(
            jet_obj,
            &jet,
            false,
            Some(&tunnel),
            &rules
        ));
        assert!(!turret_response_allows(
            tank_obj,
            &tank,
            false,
            Some(&clear),
            &rules
        ));
        let mut lifted = tank.clone();
        lifted.lift_mut().lift_by(99);
        assert!(turret_response_allows(
            tank_obj,
            &lifted,
            false,
            Some(&clear),
            &rules
        ));
        assert!(!turret_response_allows(
            fixed_obj,
            &fixed,
            false,
            Some(&water),
            &rules
        ));
        let mut lifted_fixed = fixed.clone();
        lifted_fixed.lift_mut().lift_by(99);
        assert!(turret_response_allows(
            fixed_obj,
            &lifted_fixed,
            false,
            Some(&water),
            &rules
        ));
    }
}
