//! Phase helpers for `admit_attacker_fire`. Each function owns one stage of
//! the native fire routine and keeps the call order in the parent.

use super::*;
use crate::sim::combat::combat_weapon::SelectedWeapon;

/// Where a target stands, as leptons inside its cell.
type TargetCoords = (u16, u16, SimFixed, SimFixed);

/// The resolved target type and live coordinates after the object-category
/// lookup and the stock Sonic gate.
pub(super) struct ResolvedTarget<'r> {
    pub(super) obj: &'r ObjectType,
    pub(super) target_coords: TargetCoords,
    pub(super) target_type_ref: InternedId,
}

/// Resolve the attacker's object type and live target, clearing a stale
/// target order when this is not a delayed building shot.
pub(super) fn resolve_target<'r>(
    interner: &StringInterner,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &'r RuleSet,
    snap: &AttackerSnapshot,
    has_active_wave: bool,
    delayed_building_slot: Option<combat_weapon::WeaponSlot>,
    out: &mut CombatEmit,
) -> Option<ResolvedTarget<'r>> {
    let obj = match interner.object_type_in_category(snap.type_id, snap.category.into(), rules) {
        Some(o) => o,
        None => {
            if delayed_building_slot.is_none() {
                out.remove_attack.push(snap.stable_id);
            }
            return None;
        }
    };

    // Stock Sonic weapons occupy index 0, and native FireAt tests that
    // WeaponType before resolving the target. Preserve that whole-call gate
    // so a stale/missing target cannot retarget or clear the order while the
    // owner's exact Wave link remains live. GetFireError's T37/T46 (the live
    // Wave on either slot) keep the same protection for other layouts.
    if snap.category.is_unit()
        && has_active_wave
        && entities
            .get_if_object_alive(snap.stable_id)
            .and_then(|entity| combat_weapon::own_primary(entity, obj, rules))
            .is_some_and(|weapon| weapon.is_sonic)
    {
        return None;
    }

    let Some((target_coords, target_type_ref)) =
        admission_phases::live_target(entities, terrain_objects, terrain, snap)
    else {
        // Pointer expiry clears a dead target natively before any fire
        // routine runs; only a kill that skips the broadcast reaches here.
        if delayed_building_slot.is_none() {
            out.remove_attack.push(snap.stable_id);
        }
        return None;
    };
    Some(ResolvedTarget {
        obj,
        target_coords,
        target_type_ref,
    })
}

/// The weapon chosen for this visit, or a stop that returns `None` from the
/// whole admission call (`None` does not write `remove_attack`; the caller
/// already did that when the native ladder refused).
pub(super) enum WeaponPick<'r> {
    Stop,
    Chosen {
        weapon_index: i32,
        selected: Option<SelectedWeapon<'r>>,
    },
}

/// Run the native weapon-selection ladder and resolve the chosen index.
pub(super) fn select_weapon<'r>(
    entities: &EntityStore,
    interner: &StringInterner,
    house_alliances: &HouseAlliances,
    houses: &Houses,
    bombs: &crate::sim::bomb::BombList,
    occupancy: &OccupancyGrid,
    session: &ScenarioSession,
    overlay_grid: Option<&OverlayGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    terrain_objects: &TerrainObjectStore,
    rules: &'r RuleSet,
    snap: &AttackerSnapshot,
    obj: &'r ObjectType,
    fog_enabled: bool,
    delayed_building_slot: Option<combat_weapon::WeaponSlot>,
    mission_building_weapon: Option<i32>,
    decided: Option<parallel_fire::FireAnswer>,
    infantry_fire: bool,
    sequences: Option<&'r SequenceSet>,
    out: &mut CombatEmit,
) -> WeaponPick<'r> {
    let selection_world = super::super::phobos_multiweapon::WeaponSelectionWorld {
        houses,
        bombs,
        occupancy: Some(occupancy),
    };
    let Some((firer_slot, firer)) = entities.get_in_hot_slot(snap.stable_id) else {
        return WeaponPick::Stop;
    };
    let firer_mission = entities.mission_at(firer_slot);
    let pick = if let Some(saved_slot) = delayed_building_slot {
        let index = saved_slot.index();
        let Some(selected) = combat_weapon::resolve_weapon_index_against(
            rules,
            firer,
            obj,
            index,
            entities,
            interner,
            Some(snap.target),
        ) else {
            return WeaponPick::Stop;
        };
        (selected.index, Some(selected))
    } else if let Some(weapon) = mission_building_weapon {
        (
            weapon,
            combat_weapon::resolve_weapon_index_against(
                rules,
                firer,
                obj,
                weapon,
                entities,
                interner,
                Some(snap.target),
            ),
        )
    } else if let Some(answer) = decided {
        // Debug builds choose again, apart from the shared Dummy so that they
        // run as release builds do, and check the choice matches and writes
        // no Dummy word, as Phase 3's did not.
        #[cfg(debug_assertions)]
        {
            let choose = || {
                super::super::phobos_multiweapon::select_weapon_against_with_world(
                    rules,
                    firer,
                    obj,
                    &combat_weapon::attacker_facts_with_gattling_stage(
                        firer,
                        firer_mission,
                        obj,
                        entities.gattling_at(firer_slot).stage(),
                    ),
                    Some(&snap.target),
                    entities,
                    terrain_objects,
                    overlay_grid,
                    session.binary_frame(),
                    interner,
                    terrain,
                    fog_enabled.then_some(house_alliances),
                    Some(&selection_world),
                )
                .map(|(index, _)| index)
            };
            let (index, touched) = match terrain {
                Some(terrain) => {
                    let (index, _, touched) = terrain.shared_cell_dummy().detached_touches(choose);
                    (index, touched)
                }
                None => (choose(), false),
            };
            debug_assert_eq!(
                index,
                Some(answer.weapon_index),
                "the weapon Phase 3 chose for {} no longer holds",
                snap.stable_id
            );
            debug_assert!(
                !touched,
                "the weapon choice for {} now writes the Dummy",
                snap.stable_id
            );
        }
        (
            answer.weapon_index,
            combat_weapon::resolve_weapon_index_against(
                rules,
                firer,
                obj,
                answer.weapon_index,
                entities,
                interner,
                Some(snap.target),
            ),
        )
    } else {
        let select = || {
            super::super::phobos_multiweapon::select_weapon_against_with_world(
                rules,
                firer,
                obj,
                &combat_weapon::attacker_facts_with_gattling_stage(
                    firer,
                    firer_mission,
                    obj,
                    entities.gattling_at(firer_slot).stage(),
                ),
                Some(&snap.target),
                entities,
                terrain_objects,
                overlay_grid,
                session.binary_frame(),
                interner,
                terrain,
                fog_enabled.then_some(house_alliances),
                Some(&selection_world),
            )
        };
        // A latched infantryman goes on only on its weapon's fire frame
        // (below), which reads of the choice only whether it is the primary.
        // On a frame neither slot fires, the choice is skipped when it can
        // neither fail nor stamp the shared Dummy, so the turn ends as it
        // would after it (VERA-only order).
        if infantry_fire
            && firer.mission_leaf.foot_firing_sequence_latch() != 0
            && {
                let prone = firer
                    .infantry
                    .as_ref()
                    .is_some_and(|infantry| infantry.is_prone());
                let stage = entities.stage(snap.stable_id).map_or(0, |s| s.value());
                stage != infantry_fire_frame(obj, sequences, false, prone)
                    && stage != infantry_fire_frame(obj, sequences, true, prone)
            }
            && skips_latched_choice(selection_is_quiet(
                entities,
                interner,
                terrain_objects,
                terrain,
                rules,
                snap.target,
            ))
        {
            // Debug builds make the skipped choice apart from the shared
            // Dummy, and check that it finds a weapon and stamps nothing.
            debug_assert!(
                match terrain {
                    Some(terrain) => {
                        let (found, stamped) = terrain
                            .shared_cell_dummy()
                            .detached_stamps(|| select().is_some());
                        found && !stamped
                    }
                    None => select().is_some(),
                },
                "a skipped weapon choice fails or stamps the Dummy"
            );
            return WeaponPick::Stop;
        }
        let Some((index, selected)) = select() else {
            out.remove_attack.push(snap.stable_id);
            return WeaponPick::Stop;
        };
        (index, selected)
    };
    WeaponPick::Chosen {
        weapon_index: pick.0,
        selected: pick.1,
    }
}

/// Check the latched infantryman's stage against its weapon fire frame. Returns
/// whether the firing latch was set at entry; a wrong frame stops admission.
pub(super) fn check_infantry_fire_frame(
    entities: &EntityStore,
    snap: &AttackerSnapshot,
    obj: &ObjectType,
    rules: &RuleSet,
    sequences: Option<&SequenceSet>,
    weapon_index: i32,
    reach: &mut FireReach,
) -> Option<bool> {
    let firing_at_entry = snap.category.is_infantry()
        && entities
            .get_if_object_alive(snap.stable_id)
            .is_some_and(|entity| entity.mission_leaf.foot_firing_sequence_latch() != 0);
    if firing_at_entry {
        let (slot, entity) = entities.get_in_hot_slot(snap.stable_id)?;
        let prone = entity
            .infantry
            .as_ref()
            .is_some_and(|infantry| infantry.is_prone());
        //5206DE skips the first GetFireError.5209AF asks the second only
        // at exact equality, including signed/out-of-range retained stages.
        if entities.stage_at(slot).value()
            != infantry_fire_frame(
                obj,
                sequences,
                obj.is_secondary_weapon(rules, weapon_index),
                prone,
            )
        {
            return None;
        }
        reach.infantry_fire_frame = true;
    }
    Some(firing_at_entry)
}

/// The read-only owners `GetFireError` sees, built at the call boundary.
pub(super) struct FireErrorOwners<'a> {
    occupancy: &'a OccupancyGrid,
    entities: &'a EntityStore,
    spawn_managers: &'a crate::sim::spawn_manager::SpawnManagerStore,
    bombs: &'a crate::sim::bomb::BombList,
    voxel_anims: &'a VoxelAnimStore,
    interner: &'a StringInterner,
    terrain_objects: &'a TerrainObjectStore,
    session: &'a ScenarioSession,
    house_alliances: &'a HouseAlliances,
    active_wave_links: &'a ActiveWaveLinks,
    houses: &'a Houses,
    terrain: Option<&'a ResolvedTerrainGrid>,
    overlays: Option<&'a OverlayGrid>,
    power_states: &'a PowerStates,
    fog: &'a crate::sim::vision::FogState,
}

impl<'a> FireErrorOwners<'a> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        substrate: &'a ObjectSubstrate,
        bombs: &'a crate::sim::bomb::BombList,
        interner: &'a StringInterner,
        terrain_objects: &'a TerrainObjectStore,
        session: &'a ScenarioSession,
        house_alliances: &'a HouseAlliances,
        active_wave_links: &'a ActiveWaveLinks,
        houses: &'a Houses,
        map: &'a WorldMap,
        power_states: &'a PowerStates,
        fog: &'a crate::sim::vision::FogState,
    ) -> Self {
        Self {
            occupancy: &substrate.occupancy,
            entities: &substrate.entities,
            spawn_managers: &substrate.spawn_managers,
            bombs,
            voxel_anims: &substrate.voxel_anims,
            interner,
            terrain_objects,
            session,
            house_alliances,
            active_wave_links,
            houses,
            terrain: map.resolved_terrain.as_ref(),
            overlays: map.overlay_grid.as_ref(),
            power_states,
            fog,
        }
    }

    fn subject<'b>(
        &'b self,
        rules: &'b RuleSet,
        fog_enabled: bool,
        obj: &'b ObjectType,
        firer: &'b GameEntity,
        target: Option<TargetKind>,
        weapon_index: i32,
    ) -> fire_error_world::FireSubject<'b>
    where
        'a: 'b,
    {
        fire_error_world::FireSubject {
            occupancy: self.occupancy,
            entities: self.entities,
            spawn_managers: self.spawn_managers,
            bombs: self.bombs,
            voxel_anims: self.voxel_anims,
            interner: self.interner,
            terrain_objects: self.terrain_objects,
            session: self.session,
            alliances: self.house_alliances,
            active_wave_links: self.active_wave_links,
            houses: self.houses,
            terrain: self.terrain,
            overlays: self.overlays,
            power_states: self.power_states,
            rules,
            fog: fog_enabled.then(|| self.fog.fire_view(self.house_alliances)),
            firer,
            obj,
            target,
            weapon_index,
        }
    }

    fn fire_error_for_snap(
        &self,
        rules: &RuleSet,
        fog_enabled: bool,
        snap: &AttackerSnapshot,
        obj: &ObjectType,
        weapon_index: i32,
        target: Option<TargetKind>,
    ) -> Option<fire_error::FireError> {
        let firer = self.entities.get_if_object_alive(snap.stable_id)?;
        Some(
            self.subject(rules, fog_enabled, obj, firer, target, weapon_index)
                .fire_error(true),
        )
    }

    fn fire_error_for_firer(
        &self,
        rules: &RuleSet,
        fog_enabled: bool,
        obj: &ObjectType,
        firer: &GameEntity,
        target: Option<TargetKind>,
        weapon_index: i32,
    ) -> fire_error::FireError {
        self.subject(rules, fog_enabled, obj, firer, target, weapon_index)
            .fire_error(true)
    }

    fn fire_in_range(
        &self,
        rules: &RuleSet,
        fog_enabled: bool,
        snap: &AttackerSnapshot,
        obj: &ObjectType,
        weapon_index: i32,
    ) -> bool {
        let Some(firer) = self.entities.get_if_object_alive(snap.stable_id) else {
            return false;
        };
        self.subject(
            rules,
            fog_enabled,
            obj,
            firer,
            Some(snap.target),
            weapon_index,
        )
        .in_range()
    }

    /// Ask the native `GetFireError`, reusing Phase 3's answer when it still
    /// holds. The structure arms trust the building's own visit.
    pub(super) fn initial_fire_error_code(
        &self,
        rules: &RuleSet,
        snap: &AttackerSnapshot,
        obj: &ObjectType,
        fog_enabled: bool,
        weapon_index: i32,
        decided: Option<parallel_fire::FireAnswer>,
    ) -> Option<fire_error::FireError> {
        // `GetFireError` (vt+0x3C0, `fire_error`) with `SelectWeapon(Target)` and
        // the range check, asked where each class's fire routine asks it:
        // `UnitClass::Fire_At_Target @ 0x00736E3A`, `InfantryClass::
        // Fire_At_Target @ 0x005206F3` (`0x005209DE` on the fire frame) and
        // `AircraftClass::Mission_Attack @ 0x0041832E`. Each routine then acts on
        // the code as below. A building shoots only a FireAt its own visit asked
        // for this frame (`techno_ai::building_missions`): Mission_Attack's FireAt
        // arm, whose GetFireError (`0x0044B00F`) answered OK, or
        // ProcessDelayedFire's expiry, whose GetFireError (`0x00450476`) did;
        // neither is asked again.
        if snap.category.is_structure() {
            snap.building_shot?;
            return Some(fire_error::FireError::Ok);
        }
        if let Some(answer) = decided {
            #[cfg(debug_assertions)]
            {
                let ask = || {
                    self.fire_error_for_snap(
                        rules,
                        fog_enabled,
                        snap,
                        obj,
                        answer.weapon_index,
                        Some(snap.target),
                    )
                };
                let (code, touched) = match self.terrain {
                    Some(terrain) => {
                        let (code, _, touched) = terrain.shared_cell_dummy().detached_touches(ask);
                        (code, touched)
                    }
                    None => (ask(), false),
                };
                debug_assert_eq!(
                    code,
                    Some(answer.code),
                    "the fire code Phase 3 found for {} no longer holds",
                    snap.stable_id
                );
                debug_assert!(
                    !touched,
                    "the fire code for {} now writes the Dummy",
                    snap.stable_id
                );
            }
            return Some(answer.code);
        }
        self.fire_error_for_snap(
            rules,
            fog_enabled,
            snap,
            obj,
            weapon_index,
            Some(snap.target),
        )
    }
}

/// Firestorm 2.0 `UnitClass::Firing_AI` 0x0064E770 (`0x0064E7C3..
/// 0x0064E870`): drop a freshly webbed infantry target and queue Guard.
pub(super) fn should_drop_webbed_target(
    entities: &EntityStore,
    snap: &AttackerSnapshot,
    binary_frame: u32,
    selected: Option<&SelectedWeapon<'_>>,
) -> bool {
    if !snap.category.is_unit() {
        return false;
    }
    let Some(web) = selected.and_then(|selected| selected.warhead.webby()) else {
        return false;
    };
    let TargetKind::Entity(target_id) = snap.target else {
        return false;
    };
    entities
        .get_if_object_alive(target_id)
        .is_some_and(|target| target.web_outlasts_quarter(binary_frame as i32, web.duration))
}

/// Owner action, if any, before the firing visit publishes its result.
pub(super) enum Refusal {
    None,
    Turn,
    DropTarget,
    ClearSpawns,
    Uncloak,
    ResetInfantry,
}

pub(super) fn fire_refusal(
    owners: &FireErrorOwners<'_>,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    obj: &ObjectType,
    selected: Option<&SelectedWeapon<'_>>,
    code: fire_error::FireError,
    firing_at_entry: bool,
    fog_enabled: bool,
    weapon_index: i32,
) -> Refusal {
    use fire_error::FireError;
    // A latched infantryman leaves its sequence on every refusal.
    if firing_at_entry && code != FireError::Ok {
        return Refusal::ResetInfantry;
    }
    match (snap.category, code) {
        (EntityCategory::Unit, FireError::Facing) => Refusal::Turn,
        (EntityCategory::Unit, FireError::Cant) => Refusal::ClearSpawns,
        (EntityCategory::Unit | EntityCategory::Infantry, FireError::Illegal)
            if heal_weapon_drops_target(
                owners.entities,
                owners.interner,
                rules,
                selected.map(|selected| selected.weapon),
                snap.target,
                snap.category,
            ) =>
        {
            Refusal::DropTarget
        }
        // Only Ares infantry use the vehicle range check before uncloaking.
        (EntityCategory::Unit | EntityCategory::Infantry, FireError::Cloaked)
            if (snap.category.is_infantry() && !rules.ares())
                || owners.fire_in_range(rules, fog_enabled, snap, obj, weapon_index) =>
        {
            Refusal::Uncloak
        }
        // Structures and aircraft handle errors in their mission routines.
        _ => Refusal::None,
    }
}

/// Facts the post-action infantry re-check reads from before the action ran.
pub(super) struct InfantryActionFacts {
    pub(super) action: Option<i32>,
    pub(super) was_prone: bool,
    pub(super) was_deploy_doing: bool,
    pub(super) had_navcom: bool,
}

/// Pick the requested action from the stance at entry. An airstrike
/// already in its firing action restarts its stage without a new action.
pub(super) fn infantry_action(
    entities: &mut EntityStore,
    snap: &AttackerSnapshot,
    obj: &ObjectType,
    rules: &RuleSet,
    sequences: Option<&SequenceSet>,
    weapon_index: i32,
) -> Option<InfantryActionFacts> {
    let actor = entities.get_if_object_alive(snap.stable_id)?;
    let was_prone = actor
        .infantry
        .as_ref()
        .is_some_and(|infantry| infantry.is_prone());
    let was_deploy_doing = actor.infantry_deploy_doing();
    let had_navcom = actor.navigation.nav_com().is_some();
    let fire_fly =
        obj.jumpjet && crate::sim::movement::infantry_action::uses_jumpjet_locomotor(actor);
    let requested = if fire_fly {
        crate::sim::movement::infantry_action::DO_FIRE_FLY
    } else {
        infantry_fire_action(
            sequences,
            obj.is_secondary_weapon(rules, weapon_index),
            was_prone,
            was_deploy_doing,
        )
    };
    let action = if !fire_fly
        && actor.airstrike_link().is_some()
        && actor
            .mission_leaf
            .as_infantry()
            .is_some_and(|leaf| matches!(leaf.doing(), 40 | 41))
    {
        entities.set_native_stage_value(snap.stable_id, 0);
        None
    } else {
        Some(requested)
    };
    Some(InfantryActionFacts {
        action,
        was_prone,
        was_deploy_doing,
        had_navcom,
    })
}

/// Latch firing even if the action was refused. The caller stops the
/// driver before checking the resulting frame.
pub(super) fn face_infantry_target(
    entities: &mut EntityStore,
    snap: &AttackerSnapshot,
    direction: u16,
    binary_frame: u32,
) -> Option<bool> {
    let (actor, body_facing) = entities.get_mut_with_body_facing(snap.stable_id)?;
    actor.mission_leaf.set_foot_firing_sequence(1);
    body_facing.snap(direction, binary_frame);
    let target_is_navcom = actor.navigation.nav_com() == Some(snap.target.into());
    if target_is_navcom {
        actor.navigation.stop_moving();
    }
    Some(target_is_navcom)
}

/// The post-action infantry result: continue with the possibly reselected
/// weapon, or stop admission after a refusal.
pub(super) enum InfantryPostAction<'r> {
    Continue {
        selected: Option<SelectedWeapon<'r>>,
    },
    Stop,
    Refused,
}

/// Re-check live target/weapon/legality after the firing action and facing
/// snap. A held frame-0 decision reuses its answer unless the stance or
/// sequence changed.
pub(super) fn recheck_infantry_after_action<'r>(
    owners: &FireErrorOwners<'_>,
    rules: &'r RuleSet,
    snap: &AttackerSnapshot,
    obj: &'r ObjectType,
    fog_enabled: bool,
    facts: InfantryActionFacts,
    decided_present: bool,
    weapon_index: i32,
    selected: Option<SelectedWeapon<'r>>,
    reach: &mut FireReach,
    sequences: Option<&SequenceSet>,
    target_is_navcom: bool,
) -> InfantryPostAction<'r> {
    let Some((slot, actor)) = owners.entities.get_in_hot_slot(snap.stable_id) else {
        return InfantryPostAction::Stop;
    };
    let target = owners.entities.attack_target_at(slot).target();
    let post_doing = actor
        .mission_leaf
        .as_infantry()
        .map_or(-1, |leaf| leaf.doing());
    let prone = actor
        .infantry
        .as_ref()
        .is_some_and(|infantry| infantry.is_prone());
    if owners.entities.stage_at(slot).value()
        != infantry_fire_frame(
            obj,
            sequences,
            obj.is_secondary_weapon(rules, weapon_index),
            prone,
        )
    {
        return InfantryPostAction::Stop;
    }
    reach.infantry_fire_frame = true;
    let reuse_frame0_ok = decided_present
        && selected.is_some()
        && !target_is_navcom
        && !facts.had_navcom
        && actor.navigation.nav_com().is_none()
        && target == Some(snap.target)
        && prone == facts.was_prone
        && actor.infantry_deploy_doing() == facts.was_deploy_doing
        && !matches!(post_doing, 0xB..=0xF | 0x14 | 0x15 | 0x22..=0x24);
    let selection_world = super::super::phobos_multiweapon::WeaponSelectionWorld {
        houses: owners.houses,
        bombs: owners.bombs,
        occupancy: Some(owners.occupancy),
    };
    let mut selected = selected;
    let code = if reuse_frame0_ok {
        #[cfg(debug_assertions)]
        {
            let check = || {
                let (idx2, _) = super::super::phobos_multiweapon::select_weapon_against_with_world(
                    rules,
                    actor,
                    obj,
                    &combat_weapon::attacker_facts_with_gattling_stage(
                        actor,
                        owners.entities.mission_at(slot),
                        obj,
                        owners.entities.gattling_at(slot).stage(),
                    ),
                    target.as_ref(),
                    owners.entities,
                    owners.terrain_objects,
                    owners.overlays,
                    owners.session.binary_frame(),
                    owners.interner,
                    owners.terrain,
                    fog_enabled.then_some(owners.house_alliances),
                    Some(&selection_world),
                )?;
                let code2 =
                    owners.fire_error_for_firer(rules, fog_enabled, obj, actor, target, idx2);
                Some((idx2, code2))
            };
            let checked = match owners.terrain {
                Some(terrain) => terrain.shared_cell_dummy().detached_touches(check).0,
                None => check(),
            };
            debug_assert_eq!(
                checked,
                Some((weapon_index, fire_error::FireError::Ok)),
                "frame-0 infantry post-action fire check diverged for {}",
                snap.stable_id
            );
        }
        fire_error::FireError::Ok
    } else {
        let Some((next_index, next_selected)) =
            super::super::phobos_multiweapon::select_weapon_against_with_world(
                rules,
                actor,
                obj,
                &combat_weapon::attacker_facts_with_gattling_stage(
                    actor,
                    owners.entities.mission_at(slot),
                    obj,
                    owners.entities.gattling_at(slot).stage(),
                ),
                target.as_ref(),
                owners.entities,
                owners.terrain_objects,
                owners.overlays,
                owners.session.binary_frame(),
                owners.interner,
                owners.terrain,
                fog_enabled.then_some(owners.house_alliances),
                Some(&selection_world),
            )
        else {
            return InfantryPostAction::Stop;
        };
        selected = next_selected;
        owners.fire_error_for_firer(rules, fog_enabled, obj, actor, target, next_index)
    };
    reach.code = Some(code);
    if code != fire_error::FireError::Ok {
        return InfantryPostAction::Refused;
    }
    InfantryPostAction::Continue { selected }
}

/// Build the final admitted shot, refreshing the infantry snapshot in the
/// native post-action window.
pub(super) fn finish_admitted_fire<'r>(
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    prepared: Option<Box<PreparedShot>>,
    snap: &AttackerSnapshot,
    obj: &'r ObjectType,
    selected: Option<SelectedWeapon<'r>>,
    target_coords: TargetCoords,
    target_type_ref: InternedId,
    is_garrison: bool,
    force_full_rearm: bool,
    infantry_fire: bool,
) -> Option<AdmittedFire<'r>> {
    // Keep emission's FLH/heading/prone snapshot in the native post-action
    // window. Other classes retain their existing caller-owned snapshot.
    let firing_snapshot;
    let snap = if infantry_fire {
        let (slot, actor) = entities.get_in_hot_slot(snap.stable_id)?;
        let hot = entities.hot_at(slot);
        firing_snapshot = build_attacker_snapshot(
            actor,
            hot.body_facing(),
            hot.mission(),
            hot.attack_target().target()?,
            snap.garrison,
        );
        &firing_snapshot
    } else {
        snap
    };
    let selected = selected?;
    let (target_coords, target_type_ref) = if infantry_fire {
        admission_phases::target_coords_and_type(
            entities,
            terrain_objects,
            terrain,
            snap.target,
            snap.type_id,
        )?
    } else {
        (target_coords, target_type_ref)
    };

    Some(AdmittedFire {
        prepared,
        snap: *snap,
        attacker_override: None,
        obj,
        selected,
        target_coords,
        target_type_ref,
        is_garrison,
        force_full_rearm,
    })
}
