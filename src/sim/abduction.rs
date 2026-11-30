//! Ares `Abductor=` weapons (#680 Chrono Prison): the shot puts an eligible
//! target into its firer's passenger hold instead of hitting it.
//!
//! Native owner: Ares 3.0p1 `WeaponTypeExt::ExtData::conductAbduction`
//! (0x10055730), from two hooks:
//! - BulletClass_Detonate (0x46920B -> 0x10054390): a bullet snapped to its
//!   target (within 64 leptons) of a weapon without `Abductor.Temporal`
//!   abducts its Foot target; the bullet is then neutered and the other
//!   WarheadTypeExt effects are skipped (`sim::combat::world_receiver`).
//! - TemporalClass_Update_Abductor (0x71AAAC -> 0x100571A0): the warp of an
//!   `Abductor.Temporal` weapon abducts the target it erases instead of
//!   destroying it (`sim::temporal`).
//!
//! Ledger: no RNG of its own; the anim, the owner change, Limbo and the hold
//! keep their owners' draws and detaches. The target's TemporalTargetingMe
//! chain is detached (ClearLinkedList), its captor frees it, its own captives
//! and spawns go, its slaves are freed to the abductor, and it leaves its
//! team.
//!
//! The abduction kills no object directly. Passenger and slave callbacks
//! can still consume their own draws or retire objects. Non-Foot targets
//! are refused before the native routine's Foot-only vtable/locomotor tail.

use crate::rules::ruleset::RuleSet;
use crate::rules::weapon_type::WeaponType;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::world::{FrameEffects, Simulation, UninitContext};

impl Simulation {
    /// `conductAbduction` (Ares 3.0p1 10055730): `owner` takes `target` into its
    /// hold with `weapon`'s `Abductor.*` settings. Refused unless the weapon
    /// is an `Abductor`, the target's type is not `ImmuneToAbduction`, the
    /// weapon's warhead CanAffectHouse it for the owner's house, it is not
    /// Iron Curtained, its health ratio is at most `AbductBelowPercent`, its
    /// health at most a positive `MaxHealth`, and the owner can hold it
    /// (CanHoldPassenger 0x100453C0). Temporal has already run FreeSlaves;
    /// it carries the detached manager's allocation through this call.
    pub(crate) fn ares_conduct_abduction(
        &mut self,
        owner: u64,
        target: u64,
        weapon: &WeaponType,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
        released_slaves: Option<crate::sim::slave_manager::SlaveManager>,
    ) -> bool {
        let settings = &weapon.ares_abductor;
        if !settings.abductor || !self.ares_abduction_admits(owner, target, weapon, rules) {
            return false;
        }
        let mut context = UninitContext::new(rules).with_effects(effects);
        let now = self.session.binary_frame();
        // 0x1005581C calls the Foot's class Stop_Driver (vt+0x500) before
        // null destination and target. Foot's null destination detaches a
        // Magnetron's held/source links (0x4D9518..0x4D953F).
        if let Err(cause) = self.foot_stop_driver(target, rules, registry, context.effects()) {
            log::debug!("abductee {target} Stop_Driver: {cause}");
        }
        self.assign_null_destination(target, rules, registry, context.effects());
        let _ = self.assign_target_represented(target, None, rules, context.effects());
        if let Some(entity) = self.substrate.entities.get_mut(target) {
            entity.set_archive_target(None);
        }
        let _ = self.mission_queue_exact(
            target,
            MissionId::from_known(MissionType::Sleep),
            1,
            now,
            &LiveReadyInputProvider { rules },
        );
        if let Some(entity) = self.substrate.entities.get_mut(target) {
            entity.mission.clear_ai_counter();
            entity.navigation.clear_nav_com_aux();
            entity.gattling.set_stage(0);
        }
        // TeamClass::LiberateMember (0x006EA870).
        if let Some((team, _)) = self.team_script_vm.team_for_member(target) {
            self.team_remove_member(team, target, false, rules, context.effects());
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
            .and_then(|entity| entity.temporal.chain_head())
        {
            self.temporal_clear_linked_list(head, rules, context.effects());
        }
        use crate::rules::ares_warhead::HouseSelector;
        use crate::sim::spawn_manager;

        // 0x100558EA -> 0x10044E60 releases a spawnee to Special. A
        // spawner's own pool then takes KillNodes and ClearAllTargets.
        if spawn_manager::detach_abducted_spawnee(self, target)
            && let Some(special) =
                self.house_kind(HouseSelector::Special, None, None, None, None, rules, None)
        {
            self.change_owner_with_rules(target, special, rules, registry, context.effects());
        }
        spawn_manager::kill_all_spawns_with_context(self, target, context.reborrow());
        spawn_manager::clear_all_spawn_targets(self, target, rules, context.effects());
        // 0x10055924 -> 0x10045460 calls native RemoveSlave, then Special.
        if self.substrate.entities.get(target).is_some_and(|entity| {
            entity.category() == crate::map::entities::EntityCategory::Infantry
                && entity.seldom.slave.owner().is_some()
        }) {
            Self::remove_slave(&self.session, &mut self.substrate, target);
            if let Some(special) =
                self.house_kind(HouseSelector::Special, None, None, None, None, rules, None)
            {
                self.change_owner_with_rules(target, special, rules, registry, context.effects());
            }
        }
        // 0x1005593C..0x1005594C frees a master's slaves with the abductor
        // as killer; 0x100038D0 resets and reattaches that same manager.
        // A Temporal erase has already run the FreeSlaves callbacks.
        let manager = released_slaves.or_else(|| {
            self.free_slaves_retaining_storage(
                target, Some(owner), None, rules, registry, context.effects(),
            )
        });
        if let Some(manager) = manager {
            self.restore_cleared_slave_manager(target, manager, None);
        }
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
            if let Err(error) = self.spawn_anim_at_world(rules, descriptor, world) {
                log::debug!("Abductor.Anim [{anim}] did not construct: {error}");
            }
        }
        // P1 0x100559B9 Force_Track(-1, zero), 0x100559D7 mark all
        // occupation off, then 0x100559E6 mark the current Foot cell.
        self.prepare_abductee_locomotor_removal(target, rules, registry, context.effects());
        self.planning_detach_actor(target);
        // Direct +0xF0 clear at 0x10055A03, including a disguised target.
        if let Some(entity) = self.substrate.entities.get_mut(target) {
            entity.flashing.start(0);
        }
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
            && !self.ares_psionics_immune(target, rules)
        {
            self.change_owner_with_rules(target, owner_house, rules, registry, context.effects());
        }
        if self.techno_limbo_with_context(target, context.reborrow())
            != crate::sim::world::ConcealOutcome::Concealed
        {
            log::warn!("Abduction: Target unit {target} could not be removed.");
        }
        if let Some(entity) = self.substrate.entities.get_mut(target) {
            entity.on_bridge.store(false);
        }
        self.reset_abductee_locomotor(target, rules);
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
        // P1 0x10055C8A repeats ClearDiscoveryOnConceal after AddPassenger.
        Self::techno_clear_discovery_on_conceal(
            &self.session, &mut self.substrate, &self.houses, target,
        );
        // Ares 3.0p1 10055CA1..10055D02, after AddPassenger and Undiscover:
        // 72 (abducted
        // by House, source the abductor) and 71 on the abductee, then 74
        // (abducts something of House, source its previous owner House) and
        // 73 on the abductor; 71 and 73 only while their object is alive.
        self.dispatch_object_tag_event(target, 72, Some(target), Some(owner), context.reborrow());
        let alive = |sim: &Self, id| {
            sim.substrate
                .entities
                .get(id)
                .is_some_and(|entity| entity.lifecycle.object_alive())
        };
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

    /// conductAbduction's refusals, in its order.
    fn ares_abduction_admits(
        &self,
        owner: u64,
        target: u64,
        weapon: &WeaponType,
        rules: &RuleSet,
    ) -> bool {
        let (Some(carrier), Some(victim)) = (
            self.substrate.entities.get(owner),
            self.substrate.entities.get(target),
        ) else {
            return false;
        };
        if !victim.category().is_foot() {
            return false;
        }
        let (Some(carrier_type), Some(victim_type)) = (
            self.interner.object_type(carrier.type_ref(), rules),
            self.interner.object_type(victim.type_ref(), rules),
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
                Some(&self.house_alliances),
                &self.interner,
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
            victim.invulnerability.as_ref(),
            self.session.binary_frame(),
        ) {
            return false;
        }
        // GetHealthPercentage: Health / Strength in doubles.
        let ratio = f64::from(victim.health.current()) / f64::from(victim_type.strength);
        if f64::from_bits(weapon.ares_abductor.abduct_below_percent.bits()) < ratio {
            return false;
        }
        let max_health = weapon.ares_abductor.max_health;
        if max_health > 0 && max_health < victim.health.current() {
            return false;
        }
        // P1 CanHoldPassenger (0x100453C0).
        if victim_type.size > carrier_type.size_limit {
            return false;
        }
        let (count, total) = carrier
            .passenger_role()
            .cargo()
            .map_or((0, 0), |cargo| (cargo.count(), cargo.total_size()));
        if carrier_type.passengers_by_size() {
            victim_type.size <= f64::from(carrier_type.passengers - total)
        } else {
            (count as i32) < carrier_type.passengers
        }
    }

    /// HasAresAbility's `PSIONICSIMMUNE` or the type's `ImmuneToPsionics=`,
    /// which keep an `Abductor.ChangeOwner` abductee's house.
    fn ares_psionics_immune(&self, id: u64, rules: &RuleSet) -> bool {
        let Some(entity) = self.substrate.entities.get(id) else {
            return true;
        };
        self.interner
            .object_type(entity.type_ref(), rules)
            .is_none_or(|object| object.psionics_immune_at(entity.veterancy.raw()))
    }
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "abduction_tests.rs"]
mod tests;
