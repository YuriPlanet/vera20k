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
    let fixed = rules.fixed_vehicle_for(obj);
    let (firer, body) = substrate.entities.get_mut_with_body_facing(firer_id)?;
    let mut hull = None;
    let phobos = rules.refused_shots_turn_as_phobos();
    let aim = |facing: &mut crate::sim::movement::FacingClass, dir: u16| {
        if phobos {
            facing.set_as_phobos(dir, binary_frame);
        } else {
            facing.set(dir, binary_frame);
        }
    };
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
            aim(barrel, desired);
        }
    } else {
        let mut aim_secondary = |barrel: &mut Option<crate::sim::movement::FacingClass>| {
            if let Some(barrel) = barrel {
                aim(barrel, dir);
            } else if let Some(order) = original_order {
                let turn_rate = if rules.ares() {
                    obj.secondary_turn_rate()
                } else {
                    obj.turret_rot
                };
                if let Some(turret) = order.unit_turret(firer_id, turn_rate) {
                    aim(turret, dir);
                }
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
        if !fixed && let Some(phase) = jumpjet_phase {
            // Native B36's Jumpjet arm writes LocomotionFacing
            // off Cruising, SecondaryFacing always, and
            // PrimaryFacing when Grounded.
            if phase != STATE_TRANSLATE {
                if let Some(facing) = firer
                    .locomotor
                    .as_mut()
                    .and_then(|locomotor| locomotor.aimed_jumpjet_facing())
                {
                    aim(facing, dir);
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
        // Phobos writes the hull here, before `Facing_Update` repeats it. It
        // does so for a `Speed=0` vehicle too, which VERA keeps still; the
        // retail rules have none with a weapon and no turret.
        if phobos
            && !fixed
            && let Some(dir) = hull
        {
            aim(body, dir);
        }
    }
    hull
}

#[cfg(all(test, tests_sim_combat_d_z))]
mod tests {
    use super::*;
    use crate::rules::cncnet_client::CncnetClient;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::recording_rules::RecordingRules;
    use crate::sim::movement::FacingClass;
    use crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_HOLD;

    const JUMPJET: &str = "Speed=6\nLocomotor={92612C46-F71F-11d1-AC9F-006008055BB5}";

    /// The facings a refusal at frame 1 turns are all one frame into another
    /// turn, which Phobos's own `Current` samples elsewhere than the
    /// original's.
    #[test]
    fn a_recordings_refusal_interrupts_each_facing_as_phobos() {
        let mut arc = FacingClass::new(0x4000, 5);
        arc.set(34900, 0);
        let phobos = arc.current_ares(1);
        let original = arc.current(1);
        assert_ne!(phobos, original);
        for (case, type_keys, phase) in [
            ("tank destroyer", "Speed=6", None),
            ("fixed gun", "Speed=0", None),
            ("landed", JUMPJET, Some(STATE_GROUND)),
            ("hovering", JUMPJET, Some(STATE_HOLD)),
            ("flying", JUMPJET, Some(STATE_TRANSLATE)),
        ] {
            let ini = format!(
                "[VehicleTypes]\n0=GUN\n\
                 [GUN]\nStrength=300\nROT=5\nTurret=no\n{type_keys}\n"
            );
            let mut rules = RuleSet::from_ini(&IniFile::from_str(&ini)).unwrap();
            rules.set_phobos_for_test(true);
            for client in [None, Some(CncnetClient::V9_5_3), Some(CncnetClient::V9_5_4)] {
                rules.set_recording_for_test(client.map(RecordingRules::new));
                let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 1);
                let gun = sim
                    .spawn_object("GUN", "Americans", 10, 10, 0, &rules)
                    .unwrap();
                let entity = sim.substrate.entities.get_mut(gun).unwrap();
                entity.barrel_facing = Some(arc);
                if let Some(phase) = phase {
                    let runtime = entity
                        .locomotor
                        .as_mut()
                        .and_then(|locomotor| locomotor.jumpjet_runtime_mut())
                        .expect("a Jumpjet");
                    *runtime = runtime.clone().with_phase_for_test(STATE_HOLD);
                    *runtime.aimed_facing().unwrap() = arc;
                    *runtime = runtime.clone().with_phase_for_test(phase);
                }
                *sim.substrate
                    .entities
                    .body_facing_mut_for_test(gun)
                    .unwrap() = arc;
                let obj = rules.object("GUN").unwrap();
                let hull = turn_to_refused_target(&mut sim.substrate, &rules, gun, obj, 0x9000, 1);

                let from = if client.is_some() { phobos } else { original };
                let turned = |facing: FacingClass| {
                    if facing == arc {
                        return false;
                    }
                    assert_eq!(facing.destination(), 0x9000, "{case} {client:?}");
                    assert_eq!(facing.start_word(), from, "{case} {client:?}");
                    true
                };
                let hull_turns = matches!(case, "tank destroyer" | "fixed gun" | "landed");
                assert_eq!(hull, hull_turns.then_some(0x9000), "{case} {client:?}");
                let body = sim.substrate.entities.body_facing(gun).unwrap();
                assert_eq!(
                    turned(body),
                    client.is_some() && hull_turns && case != "fixed gun",
                    "{case} {client:?}: otherwise the hull waits for Facing_Update"
                );
                let entity = sim.substrate.entities.get_mut(gun).unwrap();
                assert_eq!(turned(entity.barrel_facing.unwrap()), case != "flying");
                if phase.is_some() {
                    let own = entity
                        .locomotor
                        .as_ref()
                        .and_then(|locomotor| locomotor.jumpjet_runtime())
                        .unwrap();
                    assert_eq!(turned(*own.flight().facing()), case != "flying");
                }
            }
        }
    }
}
