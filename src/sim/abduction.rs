//! Ares `Abductor=` weapons (#680 Chrono Prison): the shot puts an eligible
//! target into its firer's passenger hold instead of hitting it.
//!
//! Native owner: `WeaponTypeExt::ExtData::conductAbduction` (Ares.dll
//! 10054A80), from two hooks:
//! - BulletClass_Detonate (100536E0, hook 0x46920B): a bullet snapped to its
//!   target (within 64 leptons) of a weapon without `Abductor.Temporal`
//!   abducts its Foot target; the bullet is then neutered and the other
//!   WarheadTypeExt effects are skipped (`sim::combat::world_receiver`).
//! - TemporalClass_Update_Abductor (100564F0, hook 0x71AAAC): the warp of an
//!   `Abductor.Temporal` weapon abducts the target it erases instead of
//!   destroying it (`sim::temporal`).
//!
//! Ledger: no RNG of its own; the anim, the owner change, Limbo and the hold
//! keep their owners' draws and detaches. The target's TemporalTargetingMe
//! chain is detached (ClearLinkedList), its captor frees it, its own captives
//! and spawns go, its slaves are freed to the abductor, and it leaves its
//! team.
//!
//! RESIDUALS (trigger: an abducted object in that state; frequency: mod
//! data only, no retail weapon is an `Abductor`):
//! - A spawned or enslaved abductee: Ares's DetachSpecificSpawnee and
//!   FreeSpecificSlave (10044380, 10044980) are not ported, so it stays its
//!   spawner's or master's; a slave master's manager stays detached after
//!   FreeSlaves (native zeroes it and gives it back to the abductee).
//! - The spawn manager's ResetTarget, CurrentTargets, Flashing, the
//!   locomotor's Force_Track and occupation re-mark, the piggyback end and
//!   the fresh locomotor of the type's kind, and the magnetron latches: a
//!   piggybacked or lifted abductee keeps that state in the hold.
//! - A Building abductor's abductee is not marked Absorbed.
//! - A non-Foot target, which native casts to FootClass regardless, is
//!   refused.

use crate::rules::ruleset::RuleSet;
use crate::rules::weapon_type::WeaponType;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::assign_null_destination;
use crate::sim::temporal::temporal_clear_linked_list;
use crate::sim::world::{FrameEffects, Simulation, UninitContext};

impl Simulation {
    /// `conductAbduction` (Ares.dll 10054A80): `owner` takes `target` into its
    /// hold with `weapon`'s `Abductor.*` settings. Refused unless the weapon
    /// is an `Abductor`, the target's type is not `ImmuneToAbduction`, the
    /// weapon's warhead CanAffectHouse it for the owner's house, it is not
    /// Iron Curtained, its health ratio is at most `AbductBelowPercent`, its
    /// health at most a positive `MaxHealth`, and the owner can hold it
    /// (CanHoldPassenger 100448E0). Answers whether it was taken.
    pub(crate) fn ares_conduct_abduction(
        &mut self,
        owner: u64,
        target: u64,
        weapon: &WeaponType,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let settings = &weapon.ares_abductor;
        if !settings.abductor
            || !ares_abduction_admits(
                &self.substrate.entities,
                &self.interner,
                &self.house_alliances,
                self.session.binary_frame(),
                owner,
                target,
                weapon,
                rules,
            )
        {
            return false;
        }
        let mut context = UninitContext::new(rules).with_effects(effects);
        let now = self.session.binary_frame();
        // "The target forgets what it was doing": Stop_Moving (vt+0x500,
        // 0x004DF0D0), the null destination (vt+0x480) and target (vt+0x3C8),
        // SetFocus(NULL) (0x0070C610), QueueMission(Sleep, 1), the mission
        // tick and the gattling stage.
        if let Some(entity) = self.substrate.entities.get_mut(target) {
            entity.navigation.stop_moving();
        }
        assign_null_destination(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &*self.team_script_vm,
            &self.houses,
            self.map.zone_grid.as_ref(),
            &self.map.path_grid,
            &self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            self.map.overlay_grid.as_ref(),
            &self.ares_firestorm,
            &self.ares_tunnels,
            &self.trigger_runtime,
            target,
            rules,
        );
        self.apply_call_follow_ups(rules, context.effects());
        let _ = self.assign_target_represented(target, None, rules, context.effects());
        if let Some(entity) = self.substrate.entities.get_mut(target) {
            entity.set_archive_target(None);
        }
        let _ = mission_queue_exact(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &mut self.substrate.miners,
            &self.interner,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            target,
            MissionId::from_known(MissionType::Sleep),
            1,
            now,
            &LiveReadyInputProvider { rules },
        );
        if let Some((entity, mission)) = self.substrate.entities.get_mut_with_mission(target) {
            mission.clear_ai_counter();
            if let Some(gattling) = entity.gattling_if_stored_mut() {
                gattling.set_stage(0);
            }
        }
        // TeamClass::LiberateMember (0x006EA870).
        if let Some(team) = self.team_script_vm.team_of(target) {
            let placement_scope_depth = self.object_placement_scope_depth();
            crate::sim::teams::team_remove_member(
                placement_scope_depth,
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.session,
                &mut *self.team_script_vm,
                &self.houses,
                &mut self.trigger_runtime,
                team,
                target,
                false,
            );
            self.apply_call_follow_ups(rules, context.effects());
        }
        if let Some(controller) = self
            .substrate
            .entities
            .get(target)
            .and_then(|entity| entity.seldom.mind_control.controller())
        {
            self.free_unit(controller, target, rules, registry, context.effects());
        }
        self.free_all_captures(target, rules, registry, context.effects());
        // TemporalClass::Detach (ClearLinkedList 0x0071ADE0) of the chain
        // warping it.
        if let Some(head) = self
            .substrate
            .entities
            .get(target)
            .and_then(|entity| entity.temporal().chain_head())
        {
            temporal_clear_linked_list(&mut self.substrate, head, rules, context.effects());
            self.apply_call_follow_ups(rules, context.effects());
        }
        // SpawnManagerClass::KillNodes, then SlaveManagerClass::Killed with
        // the abductor as the killer.
        crate::sim::spawn_manager::kill_all_spawns_with_context(self, target, context.reborrow());
        self.free_slaves(
            target,
            Some(owner),
            None,
            rules,
            registry,
            context.effects(),
        );
        if let Some(anim) = settings.anim.as_deref()
            && let Some(entity) = self.substrate.entities.get(target)
        {
            // GameCreate<AnimClass>(type, Location, 0, 1, 0x600, 0, false).
            let coord = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
            let world = crate::sim::anim_class::AnimWorldCoord {
                x: coord.x,
                y: coord.y,
                z: coord.z,
            };
            let (rx, ry, sub_x, sub_y, z) = world.to_cell_sub_z();
            let descriptor = crate::sim::components::AnimClassSpawnDescriptor {
                delay: 0,
                loop_count: 1,
                draw_flags: 0x600,
                z_adjust: 0,
                reverse: false,
                ..crate::sim::components::AnimClassSpawnDescriptor::new(
                    self.interner.intern(anim),
                    rx,
                    ry,
                    sub_x,
                    sub_y,
                    z,
                )
            };
            if let Err(error) = spawn_anim_at_world(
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
                &mut self.waves,
                &mut self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                &mut self.map.overlay_grid,
                &mut self.map.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                rules,
                descriptor,
                world,
            ) {
                log::debug!("Abductor.Anim [{anim}] did not construct: {error}");
            }
        }
        // ClearPlanningTokens(NULL) (0x006386E0).
        self.planning_detach_actor(target);
        let owner_house = self
            .substrate
            .entities
            .get(owner)
            .map(|entity| entity.owner());
        let previous_owner = self
            .substrate
            .entities
            .get(target)
            .map(|entity| entity.owner());
        if settings.change_owner
            && let Some(owner_house) = owner_house
            && !ares_psionics_immune(&self.substrate.entities, &self.interner, target, rules)
        {
            self.change_owner_with_rules(target, owner_house, rules, registry, context.effects());
        }
        if self.techno_limbo_with_context(target, context.reborrow())
            != crate::sim::world::ConcealOutcome::Concealed
        {
            log::warn!("Abduction: Target unit {target} could not be removed.");
        }
        if let Some(status) = self.substrate.entities.status_mut(target) {
            status.on_bridge_mut().store(false);
        }
        let rider = self.substrate.entities.get(owner).is_some_and(|carrier| {
            self.interner
                .object_type(carrier.type_ref(), rules)
                .is_some_and(|object| object.open_topped)
        }) && self.substrate.entities.get(target).is_some_and(|abductee| {
            owner_house.is_some_and(|house| {
                crate::sim::combat::combat_weapon::is_ally_by_object(
                    Some(&self.house_alliances),
                    &self.interner,
                    abductee.owner(),
                    house,
                )
            })
        });
        let size = self
            .substrate
            .entities
            .get(target)
            .and_then(|entity| self.interner.object_type(entity.type_ref(), rules))
            .map_or(1.0, |object| object.size);
        let boarded =
            self.ares_abduct_into_hold(target, owner, size, rider, true, context.reborrow());
        log::info!("ABDUCT {target} into {owner}: {boarded}");
        // The trigger events after AddPassenger and Undiscover: 72 (abducted
        // by House, source the abductor) and 71 on the abductee, then 74
        // (abducts something of House, source its previous owner House) and
        // 73 on the abductor; 71 and 73 only while their object is alive.
        self.dispatch_object_tag_event(target, 72, Some(target), Some(owner), context.reborrow());
        let alive = |sim: &Self, id| sim.substrate.entities.is_object_alive(id);
        if alive(self, target) {
            self.dispatch_object_tag_event(target, 71, Some(target), None, context.reborrow());
        }
        self.dispatch_object_ares_event(
            owner,
            74,
            previous_owner.map(crate::sim::trigger_runtime::AresEventSource::House),
            context.reborrow(),
        );
        if alive(self, owner) {
            self.dispatch_object_tag_event(owner, 73, Some(owner), None, context);
        }
        true
    }
}

/// conductAbduction's refusals, in its order.
fn ares_abduction_admits(
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    binary_frame: u32,
    owner: u64,
    target: u64,
    weapon: &WeaponType,
    rules: &RuleSet,
) -> bool {
    let (Some(carrier), Some((victim, victim_core))) =
        (entities.get(owner), entities.get_with_core(target))
    else {
        return false;
    };
    if !victim.category().is_foot() {
        return false;
    }
    let (Some(carrier_type), Some(victim_type)) = (
        interner.object_type(carrier.type_ref(), rules),
        interner.object_type(victim.type_ref(), rules),
    ) else {
        return false;
    };
    if victim_type.ares_immune_to_abduction {
        return false;
    }
    // WarheadTypeExt::CanAffectHouse (Ares.dll 10051B70) of the weapon's
    // warhead for the owner's house.
    if let Some(warhead) = weapon.warhead.as_deref().and_then(|id| rules.warhead(id)) {
        let source = carrier.owner();
        let allied = crate::sim::combat::combat_weapon::is_ally_by_object(
            Some(alliances),
            interner,
            source,
            victim.owner(),
        );
        let defaults = crate::rules::ares_warhead::AresWarheadRules::default();
        if !warhead.ares_rules().unwrap_or(&defaults).can_affect_house(
            true,
            source == victim.owner(),
            allied,
            warhead.affects_allies,
        ) {
            return false;
        }
    }
    // IsIronCurtained (vt+0x160).
    if crate::sim::superweapon::invulnerability::is_invulnerable(
        victim.invulnerability(),
        binary_frame,
    ) {
        return false;
    }
    // GetHealthPercentage: Health / Strength in doubles.
    let ratio = f64::from(victim_core.health().current()) / f64::from(victim_type.strength);
    if f64::from_bits(weapon.ares_abductor.abduct_below_percent.bits()) < ratio {
        return false;
    }
    let max_health = weapon.ares_abductor.max_health;
    if max_health > 0 && max_health < victim_core.health().current() {
        return false;
    }
    // CanHoldPassenger (100448E0).
    if victim_type.size > carrier_type.size_limit {
        return false;
    }
    let (count, total) = carrier
        .passenger_role()
        .cargo()
        .map_or((0, 0), |cargo| (cargo.count(), cargo.total_size()));
    if carrier_type.ares_passengers_by_size {
        victim_type.size <= f64::from(carrier_type.passengers - total)
    } else {
        (count as i32) < carrier_type.passengers
    }
}

/// HasAresAbility's `PSIONICSIMMUNE` or the type's `ImmuneToPsionics=`,
/// which keep an `Abductor.ChangeOwner` abductee's house; a module's
/// `ImmunityFlags` bit 0 replaces them.
fn ares_psionics_immune(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return true;
    };
    interner
        .object_type(entity.type_ref(), rules)
        .is_none_or(|object| {
            entity.module_immune(
                crate::sim::ext_modules::modifiers::Immunity::MindControl,
                object.immune_to_psionics
                    || object
                        .promotion_abilities()
                        .is_some_and(|abilities| abilities.psionics_immune(entity.veterancy.raw())),
            )
        })
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "abduction_tests.rs"]
mod tests;
