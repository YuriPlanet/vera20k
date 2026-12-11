//! Opt-in offline trainer, adapted from @1372704087's PR #2083.
//!
//! This intentionally changes gameplay only when the app explicitly admits an
//! offline session (Skirmish or Campaign with Allow cheat codes enabled, or an
//! active `debug-tools` session). Construction, load, replay, and network
//! contexts deny all writes, and trainer state is never saved as control state.
//! Per-entity event logging remains behind `debug-tools`.
//! Effects use their existing owners. In particular invincibility never
//! rewrites Iron Curtain timers, and power keeps its real assessed totals.

use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::power_system::PowerStates;
use crate::sim::scenario_session::ScenarioSession;
#[cfg(feature = "debug-tools")]
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use crate::sim::world::entities_mut_and_interner;
use crate::sim::world::gated::DebugTools;

pub const MAX_MONEY_TARGET: i32 = 1_000_000_000;
pub const MAX_DAMAGE_SCALE: u16 = 100;

/// Original contributor's wire switches, all inert by default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CheatFlags {
    pub infinite_money: bool,
    pub money_target: i32,
    pub infinite_power: bool,
    pub instant_build: bool,
    pub invincible: bool,
    pub damage_scale: u16,
    pub reveal_map: bool,
    /// Skip technology/country/prerequisite gates, retaining build limits.
    pub tech_all: bool,
    /// Lift the normal technology-level cap, retaining other gates.
    pub tech_boost: bool,
    /// Skip ground/proximity admission, retaining occupancy and map bounds.
    pub build_anywhere: bool,
}

impl CheatFlags {
    fn normalized(mut self) -> Self {
        self.money_target = self.money_target.clamp(0, MAX_MONEY_TARGET);
        self.damage_scale = self.damage_scale.min(MAX_DAMAGE_SCALE);
        self
    }

    fn active(self) -> bool {
        self.infinite_money
            || self.infinite_power
            || self.instant_build
            || self.invincible
            || self.damage_scale > 1
            || self.reveal_map
            || self.tech_all
            || self.tech_boost
            || self.build_anywhere
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrainerAction {
    HealAll,
    VeteranAll,
    PromoteSelected,
    SuperweaponsReady,
    RevealMapOnce,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DebugSessionContext {
    #[default]
    Disabled,
    Offline,
    Network,
    Replay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DebugToolsError {
    #[error("trainer is disabled outside an explicitly admitted offline match")]
    Unavailable,
    #[error("trainer requires the current living local human house")]
    NoLocalHouse,
}

/// The opt-in offline trainer's state. Its fields stay private: the crates
/// above the world only hand it back to the build checks
/// (`can_build`, `can_place_building_at`) through `Simulation::debug_tools`.
#[derive(Debug, Clone, Default)]
pub struct DebugToolsState {
    context: DebugSessionContext,
    flags: CheatFlags,
    owner: Option<InternedId>,
    pending: u8,
    #[cfg(feature = "debug-tools")]
    event_logging: bool,
    modified: bool,
    replay_locked: bool,
    #[cfg(feature = "debug-tools")]
    logged_entities: Vec<u64>,
}

impl Simulation {
    pub fn debug_session_context(&self) -> DebugSessionContext {
        self.debug_tools.context
    }

    /// Trusted runtime admission. Changing context drops all transient controls
    /// and hooks; repeating it does no work. It does not make a modified match
    /// suitable for deterministic recording again.
    pub fn set_debug_session_context(&mut self, context: DebugSessionContext) {
        if self.debug_tools.context == context
            || (self.debug_tools.replay_locked && context != DebugSessionContext::Replay)
        {
            return;
        }
        self.clear_debug_tools();
        self.debug_tools.context = context;
        self.debug_tools.replay_locked |= context == DebugSessionContext::Replay;
    }

    pub fn clear_debug_tools(&mut self) {
        self.note_revision();
        let old_tech_owner = self
            .debug_tools
            .owner
            .filter(|_| self.debug_tools.flags.tech_all || self.debug_tools.flags.tech_boost);
        let modified = self.debug_tools.modified;
        let replay_locked = self.debug_tools.replay_locked;
        #[cfg(feature = "debug-tools")]
        let logged = std::mem::take(&mut self.debug_tools.logged_entities);
        self.debug_tools = DebugToolsState {
            modified,
            replay_locked,
            context: if replay_locked {
                DebugSessionContext::Replay
            } else {
                DebugSessionContext::Disabled
            },
            ..Default::default()
        };
        for (_, power) in self.power_states.iter_mut() {
            power.set_debug_full_power(false);
        }
        if let Some(owner) = old_tech_owner {
            self.houses.request_house_tech_tree_recheck(owner);
        }
        #[cfg(feature = "debug-tools")]
        for id in logged {
            if let Some(entity) = self.substrate.entities.get_mut(id) {
                entity.set_debug_logging(false);
            }
        }
    }

    pub fn trainer_modified(&self) -> bool {
        trainer_modified(&self.debug_tools)
    }
}

pub fn trainer_modified(debug_tools: &DebugTools) -> bool {
    debug_tools.modified
}

fn is_non_observer_house(session: &ScenarioSession, owner: InternedId) -> bool {
    !session.is_observer_house(owner)
}

fn debug_local_owner(session: &ScenarioSession, houses: &Houses) -> Option<InternedId> {
    session.current_house().filter(|owner| {
        is_non_observer_house(session, *owner)
            && houses.get(owner).is_some_and(|house| {
                !house.is_defeated() && house.is_controlled_by_human(session.rule_policy())
            })
    })
}

fn trainer_write_owner(
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
) -> Result<InternedId, DebugToolsError> {
    if debug_tools.context != DebugSessionContext::Offline
        || session.execution_topology().is_lockstep()
    {
        return Err(DebugToolsError::Unavailable);
    }
    debug_local_owner(session, houses).ok_or(DebugToolsError::NoLocalHouse)
}

impl Simulation {
    pub fn trainer_available(&self) -> bool {
        trainer_available(&self.session, &self.debug_tools, &self.houses)
    }
}

pub fn trainer_available(
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
) -> bool {
    trainer_write_owner(session, debug_tools, houses).is_ok()
}

pub fn trainer_unavailable_reason(
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
) -> Option<&'static str> {
    match debug_tools.context {
        DebugSessionContext::Disabled => Some("No offline debug session is active"),
        DebugSessionContext::Network => Some("Trainer is disabled in network sessions"),
        DebugSessionContext::Replay => Some("Trainer is disabled during replay"),
        DebugSessionContext::Offline if session.execution_topology().is_lockstep() => {
            Some("Trainer is disabled in network sessions")
        }
        DebugSessionContext::Offline if debug_local_owner(session, houses).is_none() => {
            Some("No living local human house")
        }
        DebugSessionContext::Offline => None,
    }
}

impl Simulation {
    pub fn cheat_flags(&self) -> CheatFlags {
        cheat_flags(&self.debug_tools)
    }
}

pub fn cheat_flags(debug_tools: &DebugTools) -> CheatFlags {
    debug_tools.flags
}

pub fn trainer_owner(debug_tools: &DebugTools) -> Option<InternedId> {
    debug_tools.owner
}

pub fn trainer_power_forced(debug_tools: &DebugTools, power_states: &PowerStates) -> bool {
    debug_tools.flags.infinite_power
        && debug_tools
            .owner
            .and_then(|owner| power_states.get(&owner))
            .is_some_and(|power| power.is_low_power())
}

impl Simulation {
    pub fn debug_reveal_map(&self) -> bool {
        debug_reveal_map(&self.session, &self.debug_tools, &self.houses)
    }
}

pub fn debug_reveal_map(
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
) -> bool {
    trainer_available(session, debug_tools, houses) && debug_tools.flags.reveal_map
}

impl Simulation {
    pub fn set_cheat_flags(&mut self, flags: CheatFlags) -> Result<(), DebugToolsError> {
        let owner = trainer_write_owner(&self.session, &self.debug_tools, &self.houses)?;
        self.note_revision();
        let flags = flags.normalized();
        self.debug_tools.modified |= flags.active();
        let old = self.debug_tools.flags;
        self.debug_tools.flags = flags;
        self.debug_tools.owner = Some(owner);
        for (&id, power) in self.power_states.iter_mut() {
            power.set_debug_full_power(id == owner && flags.infinite_power);
        }
        if old.tech_all != flags.tech_all || old.tech_boost != flags.tech_boost {
            self.houses.request_house_tech_tree_recheck(owner);
        }
        Ok(())
    }

    pub fn request_trainer_action(&mut self, action: TrainerAction) -> Result<(), DebugToolsError> {
        self.debug_tools.owner = Some(trainer_write_owner(
            &self.session,
            &self.debug_tools,
            &self.houses,
        )?);
        self.note_revision();
        self.debug_tools.pending |= match action {
            TrainerAction::HealAll => 1,
            TrainerAction::VeteranAll => 2,
            TrainerAction::SuperweaponsReady => 4,
            TrainerAction::PromoteSelected => 8,
            TrainerAction::RevealMapOnce => 16,
        };
        self.debug_tools.modified = true;
        Ok(())
    }

    /// Add `amount` credits to the living local house in an admitted offline
    /// session (Skirmish or Campaign), clamping safely against `MAX_MONEY_TARGET`.
    pub fn trainer_add_credits(&mut self, amount: i32) -> Result<i32, DebugToolsError> {
        let owner = trainer_write_owner(&self.session, &self.debug_tools, &self.houses)?;
        self.debug_tools.owner = Some(owner);
        self.debug_tools.modified = true;
        self.note_revision();
        let current = self.houses[&owner].economy().credits();
        let delta = if amount >= 0 {
            let room = MAX_MONEY_TARGET.saturating_sub(current).max(0);
            amount.min(room)
        } else {
            let floor = current.saturating_neg().min(0);
            amount.max(floor)
        };
        if delta != 0 {
            crate::sim::credit_income::add_credits(&mut self.houses, owner, delta);
        }
        Ok(self.houses[&owner].economy().credits())
    }

    /// Set the living local house's credit balance to `target` (clamped to
    /// `0..=MAX_MONEY_TARGET`) in an admitted offline session.
    pub fn trainer_set_credits(&mut self, target: i32) -> Result<i32, DebugToolsError> {
        let owner = trainer_write_owner(&self.session, &self.debug_tools, &self.houses)?;
        self.debug_tools.owner = Some(owner);
        self.debug_tools.modified = true;
        self.note_revision();
        let clamped = target.clamp(0, MAX_MONEY_TARGET);
        let current = self.houses[&owner].economy().credits();
        let delta = clamped.wrapping_sub(current);
        if delta != 0 {
            crate::sim::credit_income::add_credits(&mut self.houses, owner, delta);
        }
        Ok(self.houses[&owner].economy().credits())
    }

    fn resolve_trainer_spawn_houses(
        &self,
        target_house: Option<&str>,
    ) -> Result<(InternedId, InternedId), &'static str> {
        let local_owner = trainer_write_owner(&self.session, &self.debug_tools, &self.houses)
            .map_err(|_| "VERA:CheatUnavailable")?;
        let recipient = match target_house.map(str::trim).filter(|name| !name.is_empty()) {
            Some(name) => {
                let Some(id) = self.interner.get(name) else {
                    return Err("VERA:CheatUnavailable");
                };
                if !self.houses.get(&id).is_some_and(|house| !house.is_defeated())
                    || !is_non_observer_house(&self.session, id)
                {
                    return Err("VERA:CheatUnavailable");
                }
                id
            }
            None => local_owner,
        };
        Ok((local_owner, recipient))
    }

    /// Read-only pre-check for [`Self::trainer_spawn_units`], so callers can
    /// reject invalid types, bounds, or missing base anchors before closing
    /// replay recording or taking a mutable simulation handle.
    pub fn can_trainer_spawn_units(
        &self,
        type_id: &str,
        count: u16,
        at: Option<(u16, u16)>,
        target_house: Option<&str>,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> Result<(), &'static str> {
        let (_local_owner, recipient) = self.resolve_trainer_spawn_houses(target_house)?;
        self.validate_skirmish_spawn_plan(recipient, type_id, count, at, rules)?;
        Ok(())
    }

    /// Spawn units for the living local house (or another non-observer house
    /// when `target_house` is given) in an admitted offline session (both
    /// offline Skirmish and Campaign), reusing the skirmish spawn placer.
    pub fn trainer_spawn_units(
        &mut self,
        type_id: &str,
        count: u16,
        at: Option<(u16, u16)>,
        target_house: Option<&str>,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> Result<crate::sim::skirmish_cheats::CheatEffect, &'static str> {
        let (local_owner, recipient) = self.resolve_trainer_spawn_houses(target_house)?;
        self.validate_skirmish_spawn_plan(recipient, type_id, count, at, rules)?;
        self.debug_tools.owner = Some(local_owner);
        self.debug_tools.modified = true;
        self.spawn_skirmish_units(recipient, type_id, count, at, rules)
    }

    /// At the existing master-frame boundary; queued actions are consumed once.
    pub fn apply_debug_tools(&mut self, rules: &crate::rules::ruleset::RuleSet) {
        #[cfg(feature = "debug-tools")]
        Self::refresh_debug_event_selection(&mut self.debug_tools, &mut self.substrate);
        let Ok(owner) = trainer_write_owner(&self.session, &self.debug_tools, &self.houses) else {
            if self.debug_tools.owner.is_some() || self.debug_tools.pending != 0 {
                self.clear_debug_tools();
            }
            return;
        };
        if self.debug_tools.owner.is_some_and(|old| old != owner) {
            self.clear_debug_tools();
            return;
        }
        let flags = self.debug_tools.flags;
        let pending = std::mem::take(&mut self.debug_tools.pending);
        if !flags.active() && pending == 0 {
            return;
        }
        self.note_revision();
        if flags.infinite_money
            && let Some(house) = self.houses.get_mut(&owner)
            && house.economy().credits() < flags.money_target
        {
            // Add_Credits is the existing balance owner. Modulo subtraction
            // reaches the bounded target even from a native negative balance.
            let shortfall = flags.money_target.wrapping_sub(house.economy().credits());
            house.economy_mut().add_credits(shortfall);
        }
        if pending & 1 != 0 {
            let mut healed_structure = false;
            let (entities, interner) =
                entities_mut_and_interner(&mut self.substrate.entities, &self.interner);
            for entity in entities.values_mut() {
                if entity.owner() != owner
                    || !entity.lifecycle.object_alive()
                    || entity.death.is_dying()
                    || entity.health.current() <= 0
                {
                    continue;
                }
                if let Some(object) = interner.object_type(entity.type_ref(), rules)
                    && object.strength > entity.health.current()
                {
                    entity.health.set(object.strength);
                    healed_structure |=
                        entity.category() == crate::map::entities::EntityCategory::Structure;
                }
            }
            // The paused action bypasses Building AI's ordinary health sample.
            // Ask the existing House owner to refresh retained generation even
            // if the building's next live AI visit is gated.
            if healed_structure {
                Self::invalidate_house_power(&self.houses, &mut self.power_states, owner, true);
            }
        }
        if pending & 2 != 0 {
            for entity in self.substrate.entities.values_mut() {
                if entity.owner() == owner
                    && entity.lifecycle.object_alive()
                    && !entity.death.is_dying()
                    && entity.category() != crate::map::entities::EntityCategory::Structure
                {
                    entity.veterancy.set_elite();
                }
            }
        }
        if pending & 4 != 0 {
            let frame = self.session.binary_frame();
            for (type_id, instance) in self.super_weapons.house_instances_mut(&owner) {
                if let Some(sw) = rules.super_weapon(self.interner.resolve(*type_id)) {
                    instance.debug_charge_full(sw, frame);
                }
            }
        }
        if pending & 8 != 0 {
            for entity in self.substrate.entities.values_mut() {
                if entity.owner() == owner
                    && entity.lifecycle.object_alive()
                    && !entity.death.is_dying()
                    && entity.category() != crate::map::entities::EntityCategory::Structure
                    && entity.seldom.selection.is_selected()
                {
                    entity.veterancy.set_elite();
                }
            }
        }
        if pending & 16 != 0 {
            self.reveal_map_for_owner(owner, rules);
        }
    }
}

pub(crate) fn debug_flags_for(
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    owner: InternedId,
) -> CheatFlags {
    if trainer_available(session, debug_tools, houses) && debug_tools.owner == Some(owner) {
        debug_tools.flags
    } else {
        CheatFlags::default()
    }
}

/// Filter at the shared entity receiver boundary. Bypass applies only to
/// positive damage; heals remain intact. Real invulnerability is untouched.
pub(crate) fn debug_damage_event(
    entities: &EntityStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    mut event: crate::sim::combat::EntityDamageEvent,
) -> Option<crate::sim::combat::EntityDamageEvent> {
    if event.damage <= 0 {
        return Some(event);
    }
    if entities.get(event.target_id).is_some_and(|target| {
        debug_flags_for(session, debug_tools, houses, target.owner()).invincible
    }) {
        return None;
    }
    let source = event
        .source_house
        .or_else(|| entities.get(event.attacker_id).map(|e| e.owner()));
    if let Some(source) = source {
        event.damage = event.damage.saturating_mul(i32::from(
            debug_flags_for(session, debug_tools, houses, source)
                .damage_scale
                .max(1),
        ));
    }
    Some(event)
}

#[cfg(feature = "debug-tools")]
impl Simulation {
    pub fn debug_event_logging(&self) -> bool {
        debug_event_logging(&self.debug_tools)
    }
}

#[cfg(feature = "debug-tools")]
pub fn debug_event_logging(debug_tools: &DebugTools) -> bool {
    debug_tools.event_logging
}

#[cfg(feature = "debug-tools")]
impl Simulation {
    pub fn set_debug_event_logging(&mut self, enabled: bool) {
        set_debug_event_logging(
            &mut self.substrate,
            &self.session,
            &mut self.debug_tools,
            &self.houses,
            enabled,
        )
    }
}

#[cfg(feature = "debug-tools")]
pub fn set_debug_event_logging(
    substrate: &mut ObjectSubstrate,
    session: &ScenarioSession,
    debug_tools: &mut DebugTools,
    houses: &Houses,
    enabled: bool,
) {
    debug_tools.event_logging = enabled && trainer_available(session, &*debug_tools, houses);
    Simulation::refresh_debug_event_selection(&mut *debug_tools, &mut *substrate);
}

#[cfg(feature = "debug-tools")]
impl Simulation {
    fn refresh_debug_event_selection(
        debug_tools: &mut DebugToolsState,
        substrate: &mut ObjectSubstrate,
    ) {
        if !debug_tools.event_logging && debug_tools.logged_entities.is_empty() {
            return;
        }
        let selected: Vec<_> = if debug_tools.event_logging {
            substrate
                .entities
                .values()
                .filter(|e| e.seldom.selection.is_selected())
                .take(crate::sim::debug_event_log::DEBUG_EVENT_ENTITY_LIMIT)
                .map(|e| e.stable_id())
                .collect()
        } else {
            Vec::new()
        };
        if selected == debug_tools.logged_entities {
            return;
        }
        let old = std::mem::replace(&mut debug_tools.logged_entities, selected.clone());
        for id in old {
            if !selected.contains(&id)
                && let Some(entity) = substrate.entities.get_mut(id)
            {
                entity.set_debug_logging(false);
            }
        }
        for id in selected {
            if let Some(entity) = substrate.entities.get_mut(id) {
                entity.set_debug_logging(true);
            }
        }
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::house_state::HouseState;

    fn simulation() -> (Simulation, InternedId) {
        let mut sim = Simulation::new();
        let owner = sim.interner.intern("Allies");
        sim.houses
            .register(HouseState::new(owner, 0, None, true, 500, 10));
        sim.session.set_current_house_for_test(Some(owner));
        (sim, owner)
    }

    fn offline() -> (Simulation, InternedId) {
        let (mut sim, owner) = simulation();
        sim.set_debug_session_context(DebugSessionContext::Offline);
        (sim, owner)
    }

    #[test]
    fn disabled_controls_and_inspection_leave_saved_state_and_hash_unchanged() {
        let (mut sim, owner) = offline();
        let ty = sim.interner.intern("E1");
        let mut entity = GameEntity::new_at_frame_zero_for_test(
            1,
            1,
            1,
            0,
            0,
            owner,
            crate::sim::combat::Health::new(100),
            ty,
            crate::map::entities::EntityCategory::Infantry,
            0,
            1,
            false,
        );
        entity.seldom.selection.set_selected_for_test(true);
        sim.substrate.entities.insert(entity);
        let hash = sim.state_hash();
        let before = crate::util::save_codec::serialize(&sim).unwrap();
        sim.set_cheat_flags(CheatFlags::default()).unwrap();
        #[cfg(feature = "debug-tools")]
        set_debug_event_logging(
            &mut sim.substrate,
            &sim.session,
            &mut sim.debug_tools,
            &sim.houses,
            true,
        );
        sim.apply_debug_tools(crate::rules::ruleset::RuleSet::empty_for_test());
        #[cfg(feature = "debug-tools")]
        assert!(sim.entities().get(1).unwrap().debug_log().is_some());
        assert_eq!(sim.state_hash(), hash);
        assert_eq!(crate::util::save_codec::serialize(&sim).unwrap(), before);
        let restored: Simulation = crate::util::save_codec::deserialize(&before).unwrap();
        assert!(!trainer_available(
            &restored.session,
            &restored.debug_tools,
            &restored.houses
        ));
        #[cfg(feature = "debug-tools")]
        assert!(!debug_event_logging(&restored.debug_tools));
        assert!(!trainer_modified(&restored.debug_tools));
        #[cfg(feature = "debug-tools")]
        assert!(restored.entities().get(1).unwrap().debug_log().is_none());
    }

    #[test]
    fn replay_batch_revokes_trainer_before_any_queued_work() {
        let (mut sim, owner) = offline();
        sim.set_cheat_flags(CheatFlags {
            infinite_money: true,
            money_target: 5000,
            ..Default::default()
        })
        .unwrap();
        let _ = sim.take_due_replay_commands([]);
        assert!(!trainer_available(
            &sim.session,
            &sim.debug_tools,
            &sim.houses
        ));
        sim.apply_debug_tools(crate::rules::ruleset::RuleSet::empty_for_test());
        assert_eq!(sim.houses[&owner].economy().credits(), 500);
    }

    #[test]
    fn invincibility_and_damage_scale_apply_at_receiver_without_timer_writes() {
        use crate::sim::combat::{EntityDamageEvent, Health, ReceiverCallFlags};
        use crate::sim::superweapon::invulnerability::{InvulnKind, apply_invulnerability};
        let rules=crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str("[InfantryTypes]\n0=E1\n[E1]\nStrength=100\nArmor=none\n[Warheads]\n0=SA\n[SA]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n")).unwrap();
        let (mut sim, owner) = offline();
        let other = sim.interner.intern("Enemy");
        sim.houses
            .register(HouseState::new(other, 1, None, false, 0, 10));
        let ty = sim.interner.intern("E1");
        let warhead = sim.interner.intern("SA");
        for (id, house) in [(1, owner), (2, other)] {
            sim.substrate
                .entities
                .insert(GameEntity::new_at_frame_zero_for_test(
                    id,
                    1,
                    1,
                    0,
                    0,
                    house,
                    Health::new(100),
                    ty,
                    crate::map::entities::EntityCategory::Infantry,
                    0,
                    1,
                    false,
                ));
        }
        let hit = |target, attacker, source, damage| {
            EntityDamageEvent::direct_receiver(
                target,
                damage,
                0,
                attacker,
                Some(source),
                warhead,
                ReceiverCallFlags {
                    ignore_defenses: false,
                    arg6: false,
                },
            )
        };
        sim.set_cheat_flags(CheatFlags {
            invincible: true,
            damage_scale: 3,
            ..Default::default()
        })
        .unwrap();
        sim.commit_direct_damage_receiver(
            &rules,
            None,
            hit(1, 2, other, 10),
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(sim.entities().get(1).unwrap().health.current(), 100);
        assert!(sim.entities().get(1).unwrap().invulnerability.is_none());
        sim.commit_direct_damage_receiver(
            &rules,
            None,
            hit(2, 1, owner, 10),
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(sim.entities().get(2).unwrap().health.current(), 70);
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        apply_invulnerability(entity, 0, 300, InvulnKind::IronCurtain);
        let original = crate::util::save_codec::serialize(&entity.invulnerability).unwrap();
        sim.apply_debug_tools(&rules);
        sim.set_cheat_flags(CheatFlags::default()).unwrap();
        assert_eq!(
            crate::util::save_codec::serialize(&sim.entities().get(1).unwrap().invulnerability)
                .unwrap(),
            original
        );
    }
    #[test]
    fn replay_context_cannot_be_reopened_by_offline_refresh() {
        let (mut sim, _) = offline();
        sim.set_debug_session_context(DebugSessionContext::Replay);
        sim.clear_debug_tools();
        sim.set_debug_session_context(DebugSessionContext::Offline);
        #[cfg(feature = "debug-tools")]
        set_debug_event_logging(
            &mut sim.substrate,
            &sim.session,
            &mut sim.debug_tools,
            &sim.houses,
            true,
        );
        assert!(!trainer_available(
            &sim.session,
            &sim.debug_tools,
            &sim.houses
        ));
        #[cfg(feature = "debug-tools")]
        assert!(!debug_event_logging(&sim.debug_tools));
        assert_eq!(
            sim.request_trainer_action(TrainerAction::HealAll),
            Err(DebugToolsError::Unavailable)
        );
    }

    #[test]
    fn heal_and_veterancy_actions_are_owned_and_consumed_once() {
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[InfantryTypes]\n0=E1\n[E1]\nStrength=100\n",
            ))
            .unwrap();
        let (mut sim, owner) = offline();
        let enemy = sim.interner.intern("Enemy");
        let ty = sim.interner.intern("E1");
        for (id, house) in [(1, owner), (2, enemy)] {
            sim.substrate
                .entities
                .insert(GameEntity::new_at_frame_zero_for_test(
                    id,
                    1,
                    1,
                    0,
                    0,
                    house,
                    crate::sim::combat::Health::new(10),
                    ty,
                    crate::map::entities::EntityCategory::Infantry,
                    0,
                    1,
                    false,
                ));
        }
        sim.request_trainer_action(TrainerAction::HealAll).unwrap();
        sim.request_trainer_action(TrainerAction::VeteranAll)
            .unwrap();
        sim.apply_debug_tools(&rules);
        assert_eq!(sim.entities().get(1).unwrap().health.current(), 100);
        assert_eq!(sim.entities().get(1).unwrap().veterancy.rank(), 200);
        assert_eq!(sim.entities().get(2).unwrap().health.current(), 10);
        assert_eq!(sim.entities().get(2).unwrap().veterancy.rank(), 0);
        sim.substrate.entities.get_mut(1).unwrap().health.set(50);
        sim.apply_debug_tools(&rules);
        assert_eq!(
            sim.entities().get(1).unwrap().health.current(),
            50,
            "action was consumed once"
        );
    }

    #[test]
    fn superweapon_action_charges_only_granted_unheld_local_instances() {
        let rules=crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str("[SuperWeaponTypes]\n0=TestSpecial\n[TestSpecial]\nType=ChronoSphere\nRechargeTime=5\n")).unwrap();
        let (mut sim, owner) = offline();
        let ty = sim.interner.intern("TestSpecial");
        let mut instance = crate::sim::superweapon::SuperWeaponInstance::new(ty, owner, 0);
        instance.set_is_active_for_test(true);
        sim.super_weapons
            .map_mut_for_test()
            .entry(owner)
            .or_default()
            .insert(ty, instance);
        sim.request_trainer_action(TrainerAction::SuperweaponsReady)
            .unwrap();
        sim.apply_debug_tools(&rules);
        assert!(sim.super_weapons[&owner][&ty].is_ready());
        let instance = sim
            .super_weapons
            .map_mut_for_test()
            .get_mut(&owner)
            .unwrap()
            .get_mut(&ty)
            .unwrap();
        instance.set_is_ready_for_test(false);
        instance.set_is_suspended_for_test(true);
        sim.request_trainer_action(TrainerAction::SuperweaponsReady)
            .unwrap();
        sim.apply_debug_tools(&rules);
        assert!(!sim.super_weapons[&owner][&ty].is_ready());
    }
    #[test]
    fn healing_a_structure_requests_power_and_radar_refresh_once() {
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[BuildingTypes]\n0=GAPOWR\n[GAPOWR]\nStrength=100\nPower=200\n",
            ))
            .unwrap();
        let (mut sim, owner) = offline();
        let ty = sim.interner.intern("GAPOWR");
        let entity = GameEntity::new_at_frame_zero_for_test(
            1,
            1,
            1,
            0,
            0,
            owner,
            crate::sim::combat::Health::new(50),
            ty,
            crate::map::entities::EntityCategory::Structure,
            0,
            1,
            false,
        );
        sim.substrate.entities.insert(entity);
        sim.power_states.map_mut_for_test().insert(
            owner,
            crate::sim::power_system::PowerState::settled_for_test(),
        );
        sim.request_trainer_action(TrainerAction::HealAll).unwrap();
        sim.apply_debug_tools(&rules);
        assert_eq!(sim.entities().get(1).unwrap().health.current(), 100);
        assert!(sim.power_states[&owner].power_recheck_for_test());
        assert!(sim.power_states[&owner].radar_recheck_for_test());
        sim.power_states.map_mut_for_test().insert(
            owner,
            crate::sim::power_system::PowerState::settled_for_test(),
        );
        sim.apply_debug_tools(&rules);
        assert!(!sim.power_states[&owner].power_recheck_for_test());
    }

    #[test]
    fn clearing_tech_flags_requests_existing_house_strip_recheck_once() {
        for flags in [
            CheatFlags {
                tech_all: true,
                ..Default::default()
            },
            CheatFlags {
                tech_boost: true,
                ..Default::default()
            },
        ] {
            let (mut sim, owner) = offline();
            sim.set_cheat_flags(flags).unwrap();
            sim.houses.get_mut(&owner).unwrap().take_tech_recheck();
            assert!(!sim.houses[&owner].tech_recheck_pending());
            sim.set_debug_session_context(DebugSessionContext::Network);
            assert!(sim.houses.get_mut(&owner).unwrap().take_tech_recheck());
            sim.clear_debug_tools();
            assert!(!sim.houses[&owner].tech_recheck_pending());
        }
    }

    #[test]
    fn promote_selected_promotes_only_selected_friendly_non_structures() {
        let rules = crate::rules::ruleset::RuleSet::empty_for_test();
        let (mut sim, owner) = offline();
        let enemy = sim.interner.intern("Enemy");
        let inf = sim.interner.intern("E1");
        let bld = sim.interner.intern("GAPOWR");
        for (id, house, ty, cat, selected) in [
            (1, owner, inf, crate::map::entities::EntityCategory::Infantry, true),
            (2, owner, inf, crate::map::entities::EntityCategory::Infantry, false),
            (3, enemy, inf, crate::map::entities::EntityCategory::Infantry, true),
            (4, owner, bld, crate::map::entities::EntityCategory::Structure, true),
        ] {
            let mut entity = GameEntity::new_at_frame_zero_for_test(
                id,
                1,
                1,
                0,
                0,
                house,
                crate::sim::combat::Health::new(100),
                ty,
                cat,
                0,
                1,
                false,
            );
            if selected {
                entity.seldom.selection.set_selected_for_test(true);
            }
            sim.substrate.entities.insert(entity);
        }
        sim.request_trainer_action(TrainerAction::PromoteSelected)
            .unwrap();
        sim.apply_debug_tools(rules);
        assert_eq!(sim.entities().get(1).unwrap().veterancy.rank(), 200);
        assert_eq!(sim.entities().get(2).unwrap().veterancy.rank(), 0);
        assert_eq!(sim.entities().get(3).unwrap().veterancy.rank(), 0);
        assert_eq!(sim.entities().get(4).unwrap().veterancy.rank(), 0);
    }

    #[test]
    fn trainer_credit_helpers_clamp_and_require_offline_context() {
        let (mut sim, owner) = offline();
        assert_eq!(sim.trainer_add_credits(10_000), Ok(10_500));
        assert_eq!(sim.houses[&owner].economy().credits(), 10_500);
        assert_eq!(sim.trainer_set_credits(2_500), Ok(2_500));
        assert_eq!(sim.houses[&owner].economy().credits(), 2_500);
        assert_eq!(sim.trainer_set_credits(i32::MAX), Ok(MAX_MONEY_TARGET));
        assert_eq!(sim.trainer_add_credits(50_000), Ok(MAX_MONEY_TARGET));

        sim.set_debug_session_context(DebugSessionContext::Network);
        assert_eq!(sim.debug_session_context(), DebugSessionContext::Network);
        assert_eq!(
            sim.trainer_add_credits(1_000),
            Err(DebugToolsError::Unavailable)
        );
        assert_eq!(
            sim.trainer_set_credits(1_000),
            Err(DebugToolsError::Unavailable)
        );
    }

    #[test]
    fn observer_house_is_rejected_even_in_offline_context() {
        let (mut sim, owner) = offline();
        sim.session.install_multiplayer_house_identity(
            crate::skirmish_modes::MpModeClass::Battle,
            vec![owner],
        );
        assert!(!sim.trainer_available());
        assert_eq!(
            sim.set_cheat_flags(CheatFlags {
                reveal_map: true,
                ..Default::default()
            }),
            Err(DebugToolsError::NoLocalHouse)
        );
        assert_eq!(
            sim.trainer_add_credits(1_000),
            Err(DebugToolsError::NoLocalHouse)
        );
        assert_eq!(
            sim.trainer_set_credits(1_000),
            Err(DebugToolsError::NoLocalHouse)
        );
        let rules = crate::rules::ruleset::RuleSet::empty_for_test();
        assert_eq!(
            sim.trainer_spawn_units("E1", 1, None, None, rules),
            Err("VERA:CheatUnavailable")
        );
    }

    #[test]
    fn lockstep_topology_is_rejected_even_in_offline_context() {
        let (mut sim, _owner) = offline();
        sim.session
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Lan);
        assert!(!sim.trainer_available());
        assert_eq!(
            trainer_unavailable_reason(&sim.session, &sim.debug_tools, &sim.houses),
            Some("Trainer is disabled in network sessions")
        );
        assert_eq!(
            sim.set_cheat_flags(CheatFlags {
                instant_build: true,
                ..Default::default()
            }),
            Err(DebugToolsError::Unavailable)
        );
    }

    #[test]
    fn trainer_add_credits_negative_from_i32_min_does_not_overflow() {
        let (mut sim, owner) = offline();
        let current = sim.houses[&owner].economy().credits();
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .economy_mut()
            .add_credits(i32::MIN.wrapping_sub(current));
        assert_eq!(sim.houses[&owner].economy().credits(), i32::MIN);
        assert_eq!(sim.trainer_add_credits(-100), Ok(i32::MIN));
        assert_eq!(sim.trainer_add_credits(100), Ok(i32::MIN + 100));
    }

    #[test]
    fn trainer_spawn_units_validates_target_house_and_accepts_up_to_2000() {
        let rules = crate::rules::ruleset::RuleSet::from_ini(
            &crate::rules::ini_parser::IniFile::from_str(
                "[VehicleTypes]\n0=MTNK\n\
                 [MTNK]\nStrength=300\nSpeed=5\nSpeedType=Track\nMovementZone=Normal\n\
                 Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
                 [Clear]\nTrack=100%\n",
            ),
        )
        .unwrap();
        assert!(crate::sim::skirmish_cheats::skirmish_spawn_type(&rules, "MTNK", 2_000).is_ok());
        assert_eq!(
            crate::sim::skirmish_cheats::skirmish_spawn_type(&rules, "MTNK", 2_001).err(),
            Some("VERA:CheatUsage")
        );

        let (mut sim, owner) = offline();
        let enemy = sim.interner.intern("Soviet");
        let obs = sim.interner.intern("Observer");
        sim.houses
            .register(HouseState::new(enemy, 1, None, false, 500, 10));
        sim.houses
            .register(HouseState::new(obs, 2, None, false, 0, 10));
        sim.session.install_multiplayer_house_identity(
            crate::skirmish_modes::MpModeClass::Battle,
            vec![obs],
        );

        // Unknown, observer, and defeated target houses are rejected without
        // marking the simulation trainer-modified.
        assert_eq!(
            sim.can_trainer_spawn_units("MTNK", 10, None, Some("DoesNotExist"), &rules),
            Err("VERA:CheatUnavailable")
        );
        assert_eq!(
            sim.trainer_spawn_units("MTNK", 10, None, Some("DoesNotExist"), &rules),
            Err("VERA:CheatUnavailable")
        );
        assert_eq!(
            sim.trainer_spawn_units("MTNK", 10, None, Some("Observer"), &rules),
            Err("VERA:CheatUnavailable")
        );
        // Valid living enemy house passes recipient validation (only fails on empty map bounds)
        // and STILL leaves `trainer_modified()` false because nothing executed.
        assert_eq!(
            sim.can_trainer_spawn_units("MTNK", 2_000, None, Some("Soviet"), &rules),
            Err("VERA:CheatNoBase")
        );
        assert_eq!(
            sim.trainer_spawn_units("MTNK", 2_000, None, Some("Soviet"), &rules),
            Err("VERA:CheatNoBase")
        );
        assert_eq!(
            sim.trainer_spawn_units("MTNK", 10, Some((5, 5)), Some("Soviet"), &rules),
            Err("VERA:CheatPointAtMap")
        );
        sim.houses.get_mut(&enemy).unwrap().mark_defeated();
        assert_eq!(
            sim.trainer_spawn_units("MTNK", 10, None, Some("Soviet"), &rules),
            Err("VERA:CheatUnavailable")
        );
        assert!(!sim.trainer_modified());
        assert_eq!(sim.debug_tools.owner, None);
        let _ = owner;
    }

    #[test]
    fn trainer_spawn_units_assigns_non_local_house_and_places_over_1000_units() {
        let rules = crate::rules::ruleset::RuleSet::from_ini(
            &crate::rules::ini_parser::IniFile::from_str(
                "[VehicleTypes]\n0=MTNK\n\
                 [MTNK]\nStrength=300\nSpeed=5\nSpeedType=Track\nMovementZone=Normal\n\
                 Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
                 [Clear]\nTrack=100%\n",
            ),
        )
        .unwrap();
        let (mut sim, owner) = offline();
        let enemy = sim.interner.intern("Soviet");
        sim.houses
            .register(HouseState::new(enemy, 1, None, false, 500, 10));
        let terrain = crate::map::resolved_terrain::test_retail_clear_grid(128, 128);
        sim.install_resolved_terrain_for_new_map(terrain);
        sim.set_playfield_bounds_for_test(Some(
            crate::map::playfield::PlayfieldBounds::from_normalized_local_size(64, 2, 2, 60, 60),
        ));

        let effect = sim
            .trainer_spawn_units("MTNK", 1_100, Some((64, 64)), Some("Soviet"), &rules)
            .expect("should spawn 1,100 vehicles for target house");
        assert_eq!(
            effect,
            crate::sim::skirmish_cheats::CheatEffect::Spawned {
                placed: 1_100,
                requested: 1_100,
                type_id: "MTNK".to_owned(),
            }
        );
        assert!(sim.trainer_modified());
        assert_eq!(sim.debug_tools.owner, Some(owner));
        let enemy_units = sim
            .entities()
            .values()
            .filter(|e| e.owner() == enemy && e.is_live_on_map())
            .count();
        let local_units = sim
            .entities()
            .values()
            .filter(|e| e.owner() == owner && e.is_live_on_map())
            .count();
        assert_eq!(enemy_units, 1_100);
        assert_eq!(local_units, 0);
    }
}
