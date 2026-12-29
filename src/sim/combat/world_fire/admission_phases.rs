//! The phases of one fire admission that read or write only a few owners.
//! `admit_attacker_fire` runs them in the routine's order.

use super::*;

/// Where a target stands, as leptons inside its cell.
type TargetCoords = (u16, u16, SimFixed, SimFixed);

/// A live target's coordinates and type. A structure answers its foundation
/// centre instead of the NW corner. A Cell (force-fire on terrain) is always
/// alive, at its centre, with the attacker's own type.
pub(super) fn live_target(
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    snap: &AttackerSnapshot,
) -> Option<(TargetCoords, InternedId)> {
    let resolved = || resolve_target_coords(&snap.target, entities, terrain_objects, terrain);
    let TargetKind::Entity(target_id) = snap.target else {
        return Some((resolved()?, snap.type_id));
    };
    if let Some((target, core)) = entities.get_with_core(target_id) {
        return (core.status().is_object_alive() && core.health().is_alive())
            .then(|| (target_coords(target), target.type_ref()));
    }
    // FireAt6FDDAE..6FDDC0 retains the actual Object pointer;
    // Terrain's +48 is Object5F65A0, owned by the shared resolver.
    // Read its actual Terrain type/Health, without a Techno shell.
    let target = terrain_objects
        .objects()
        .get(&target_id)
        .filter(|target| target.health() > 0)?;
    Some((resolved()?, target.type_ref()))
}

/// A target's coordinates and type, whatever its health: a Cell takes
/// `cell_type`.
pub(super) fn target_coords_and_type(
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    target: TargetKind,
    cell_type: InternedId,
) -> Option<(TargetCoords, InternedId)> {
    let coords = resolve_target_coords(&target, entities, terrain_objects, terrain)?;
    let type_ref = match target {
        TargetKind::Entity(id) => {
            entities
                .get(id)
                .map(|target| target.type_ref())
                .or_else(|| {
                    terrain_objects
                        .objects()
                        .get(&id)
                        .map(|target| target.type_ref())
                })?
        }
        TargetKind::Cell(..) => cell_type,
    };
    Some((coords, type_ref))
}

/// Aim a firer's jumpjet locomotor and its body at the facings given.
pub(super) fn aim_at_target(
    entities: &mut EntityStore,
    firer_id: u64,
    jumpjet_facing: Option<u16>,
    body_facing: Option<u16>,
    binary_frame: u32,
) {
    if let Some(facing) = jumpjet_facing
        && let Some(locomotor) = entities
            .get_mut_if_object_alive(firer_id)
            .and_then(|entity| entity.locomotor.as_mut())
    {
        locomotor.aim_jumpjet_facing(facing, binary_frame);
    }
    if let Some(facing) = body_facing
        && let Some(body_facing) = entities.body_facing_mut(firer_id)
    {
        body_facing.set(facing, binary_frame);
    }
}

/// Turn a stationary OmniFire shooter toward its target, unless it is a fixed
/// vehicle.
pub(super) fn turn_to_omni_fire(
    entities: &mut EntityStore,
    interner: &crate::sim::intern::StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    firer_id: u64,
    obj: &ObjectType,
    selected: Option<&combat_weapon::SelectedWeapon<'_>>,
    binary_frame: u32,
    code: fire_error::FireError,
    target_coords: TargetCoords,
) {
    let turn = entities
        .get_in_hot_slot(firer_id)
        .and_then(|(slot, firer)| {
            omni_fire_turn(
                firer,
                entities.body_facing_at(slot),
                entities.mission_at(slot),
                obj,
                selected,
                rules,
                crate::sim::movement::SpeedRules::new(rules, interner, houses),
                binary_frame,
                code,
                target_coords,
            )
        });
    if let Some((jumpjet, facing)) = turn
        && !rules.fixed_vehicle_for(obj)
    {
        aim_at_target(
            entities,
            firer_id,
            jumpjet.then_some(facing),
            (!jumpjet).then_some(facing),
            binary_frame,
        );
    }
}

/// The turn a Unit refused for FACING makes toward its target at once. Returns
/// the hull destination its Facing_Update applies first, when its hull turns.
pub(super) fn turn_to_refused_target(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    rules: &RuleSet,
    firer_id: u64,
    obj: &ObjectType,
    dir: u16,
    binary_frame: u32,
) -> Option<u16> {
    let original_order = &mut substrate.original_order;
    let (firer, body) = substrate.entities.get_mut_with_body_facing(firer_id)?;
    let mut hull = None;
    // `Turret && !HasTurret` is every `Turret=yes` unit:
    // ReadINI sets `HasTurret = !Turret` at 0x00747759.
    if obj.has_turret {
        // Set_Desired(+3A0)736FAC retains ROT and +6AF. Apply
        // it now so Facing_Update samples this new arc.
        // A Wasm module's turret limit holds here too.
        let held = firer.module_turret().unwrap_or_default();
        if let Some(barrel) = firer.barrel_facing.as_mut() {
            let current = barrel.current(binary_frame);
            let desired = held.aim(body.current(binary_frame), current, dir);
            barrel.set(desired, binary_frame);
        }
    } else {
        let mut aim_secondary = |barrel: &mut Option<crate::sim::movement::FacingClass>| {
            if let Some(barrel) = barrel {
                barrel.set(dir, binary_frame);
            } else if let Some(order) = original_order {
                let turn_rate = if rules.ares() {
                    obj.secondary_turn_rate()
                } else {
                    obj.turret_rot
                };
                order.aim_unit(firer_id, dir, turn_rate, binary_frame);
            }
        };
        let jumpjet_phase = firer
            .locomotor
            .as_ref()
            .and_then(|locomotor| locomotor.jumpjet_runtime())
            .map(|runtime| runtime.phase());
        // Phobos `UnitClass_RotationAI_DisallowMoving @
        // 0x00736B60`: a fixed Vehicle's hull and locomotion
        // facing stand still. Its turret, handled above, still
        // aims.
        if !rules.fixed_vehicle_for(obj)
            && let Some(phase) = jumpjet_phase
        {
            // Native B36's Jumpjet arm writes LocomotionFacing
            // off Cruising, SecondaryFacing always, and
            // PrimaryFacing when Grounded.
            if phase != STATE_TRANSLATE {
                if let Some(locomotor) = firer.locomotor.as_mut() {
                    locomotor.aim_jumpjet_facing(dir, binary_frame);
                }
                if phase == STATE_GROUND {
                    hull = Some(dir);
                }
                aim_secondary(&mut firer.barrel_facing);
            }
        } else if firer.navigation.nav_com().is_none()
            && crate::sim::movement::motion_query::is_moving(firer) != Some(true)
        {
            // The ordinary turretless arm writes body and
            // secondary only while stationary with no
            // destination (`0x0073701C`).
            hull = Some(dir);
            aim_secondary(&mut firer.barrel_facing);
        }
    }
    hull
}
