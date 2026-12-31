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
use crate::sim::world::gated::DebugTools;

mod viewer_gifts;
pub use viewer_gifts::ViewerReward;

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
    /// Keep all granted superweapons of the local player charged to 100% Ready.
    pub instant_superweapons: bool,
    /// A harvester cuts a bale without lowering the cell's ore density, so an
    /// ore field never runs dry. Only the harvest path reads it; craters and
    /// other reduction sources still remove ore.
    pub infinite_ore: bool,
    /// Repair the local house's damaged structures by one percent of their
    /// strength each tick, free, while the switch is on.
    pub auto_repair: bool,
    /// Percent of a refinery deposit a computer house is paid. `None` keeps the
    /// retail payment, so older payloads and snapshots decode unchanged.
    pub ai_income_pct: Option<u16>,
}

/// Trainer percent range for [`CheatFlags::ai_income_pct`]. The lower bound
/// keeps a computer's income meaningful; the upper one keeps deposits inside
/// an i32 after scaling.
pub const AI_INCOME_PCT_MIN: u16 = 25;
pub const AI_INCOME_PCT_MAX: u16 = 400;

impl CheatFlags {
    fn normalized(mut self) -> Self {
        self.money_target = self.money_target.clamp(0, MAX_MONEY_TARGET);
        self.damage_scale = self.damage_scale.min(MAX_DAMAGE_SCALE);
        // Zero and 100 both name the retail payment: an explicit client value
        // of either must not stay as a percent that active() would ignore.
        self.ai_income_pct = match self.ai_income_pct {
            None | Some(0) | Some(100) => None,
            Some(percent) => Some(percent.clamp(AI_INCOME_PCT_MIN, AI_INCOME_PCT_MAX)),
        };
        self
    }

    /// The effective computer-deposit percent: an unset field reads as retail.
    pub fn ai_income_percent(self) -> u16 {
        self.ai_income_pct.unwrap_or(100)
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
            || self.instant_superweapons
            || self.infinite_ore
            || self.auto_repair
            || self.ai_income_percent() != 100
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
    #[error("trainer target is not a computer house")]
    NotAiHouse,
    #[error("trainer target house is not in this match")]
    UnknownHouse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TrainerSuperGrant {
    type_id: InternedId,
    prev_active: bool,
    prev_can_lose: bool,
    prev_one_time: bool,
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
    granted_supers: Vec<TrainerSuperGrant>,
    #[cfg(feature = "debug-tools")]
    logged_entities: Vec<u64>,
}

impl DebugToolsState {
    /// Test-only: install trainer flags without the offline admission gate.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_cheat_flags_for_test(&mut self, flags: CheatFlags) {
        self.flags = flags.normalized();
    }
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
        let old_owner = self.debug_tools.owner;
        let old_tech_owner = old_owner
            .filter(|_| self.debug_tools.flags.tech_all || self.debug_tools.flags.tech_boost);
        let old_granted_supers = std::mem::take(&mut self.debug_tools.granted_supers);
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
        if let Some(owner) = old_owner
            && !old_granted_supers.is_empty()
        {
            for grant in old_granted_supers {
                let had_scripted_grant =
                    grant.prev_active && (!grant.prev_can_lose || grant.prev_one_time);
                let restored_can_lose = if grant.prev_active {
                    grant.prev_can_lose
                } else {
                    true
                };
                let restored_one_time = if grant.prev_active {
                    grant.prev_one_time
                } else {
                    false
                };
                if !had_scripted_grant && !grant.prev_active {
                    Simulation::release_super_anim(
                        &mut self.substrate,
                        &mut self.super_weapons,
                        owner,
                        grant.type_id,
                    );
                }
                if let Some(instance) = self.super_weapons.instance_mut(&owner, &grant.type_id) {
                    instance.restore_trainer_grant_flags(restored_can_lose, restored_one_time);
                }
            }
            self.houses.request_house_tech_tree_recheck(owner);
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

fn promotion_targets(
    entities: &crate::sim::entity_store::EntityStore,
    owner: InternedId,
) -> impl Iterator<Item = u64> + '_ {
    entities.selected_ids().filter(move |&id| {
        entities
            .get_with_status(id)
            .is_some_and(|(entity, status)| {
                entity.owner() == owner
                    && status.is_object_alive()
                    && !status.is_dying()
                    && !entity.category().is_structure()
                    && entity.veterancy.rank_kind()
                        != crate::sim::combat::veterancy::VeterancyRank::Elite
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

/// Scale one refinery deposit by the trainer's computer-income percent. A
/// human deposit, an unset percent and every non-offline context keep the
/// exact bales the dock drained.
pub fn scaled_ai_deposit_bales(
    bales: i32,
    owner: InternedId,
    debug_tools: &DebugTools,
    session: &ScenarioSession,
    houses: &Houses,
) -> i32 {
    let percent = debug_tools.flags.ai_income_percent();
    let policy = session.rule_policy();
    let Some(house) = houses.get(&owner) else {
        return bales;
    };
    // A house that is not a computer (a human, a passive neutral, the Brutal
    // commander playing with player rules or a bot seat's house) keeps the
    // retail payment, matching the other AI-economy rules in the simulation.
    if bales <= 0
        || percent == 100
        || debug_tools.context != DebugSessionContext::Offline
        || house.is_controlled_by_human(policy)
        || house.multiplay_passive()
        || house.computer_uses_player_economy(policy)
    {
        return bales;
    }
    // Whole bales cannot express a fraction; round half up and keep a paid load
    // worth at least one bale so a low percent cannot swallow a tiny deposit.
    let scaled = (i64::from(bales) * i64::from(percent) + 50) / 100;
    i32::try_from(scaled).unwrap_or(bales).max(1)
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

    /// Check the live selection before ending an unmodified replay.
    pub fn trainer_can_promote_selected(&self) -> bool {
        trainer_write_owner(&self.session, &self.debug_tools, &self.houses).is_ok_and(|owner| {
            promotion_targets(&self.substrate.entities, owner)
                .next()
                .is_some()
        })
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

    fn trainer_ai_target(
        &self,
        target: &str,
    ) -> Result<(InternedId, &crate::sim::house_state::HouseState), DebugToolsError> {
        let owner = trainer_write_owner(&self.session, &self.debug_tools, &self.houses)?;
        let house = self
            .houses
            .in_order()
            .find(|house| self.interner.resolve(house.name()).eq_ignore_ascii_case(target))
            .ok_or(DebugToolsError::UnknownHouse)?;
        if house.is_controlled_by_human(self.session.rule_policy())
            || house.is_defeated()
            || house.multiplay_passive()
            || !is_non_observer_house(&self.session, house.name())
            || matches!(
                self.interner.resolve(house.name()),
                "Neutral" | "Civilian" | "Passive" | "Special"
            )
        {
            return Err(DebugToolsError::NotAiHouse);
        }
        Ok((owner, house))
    }

    /// Check a queued change against the live house before closing the replay.
    pub fn trainer_ai_difficulty(
        &self,
        target: &str,
    ) -> Result<crate::sim::house_state::HouseDifficulty, DebugToolsError> {
        self.trainer_ai_target(target).map(|(_, house)| house.difficulty())
    }

    /// Point one computer house at another difficulty while the match runs.
    /// The row rewrites the house's live combat biases and every
    /// difficulty-indexed AI table; leaving Hard also drops the Brutal VERA
    /// commander, a Hard-only seat. This is a trainer write, so it is refused
    /// outside an admitted offline session and closes replay recording instead
    /// of entering the command stream.
    pub fn trainer_set_ai_difficulty(
        &mut self,
        target: &str,
        difficulty: crate::sim::house_state::HouseDifficulty,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> Result<crate::sim::house_state::HouseDifficulty, DebugToolsError> {
        let (owner, house) = self.trainer_ai_target(target)?;
        let target_id = house.name();
        let previous = house.difficulty();
        let country = house.country();
        let policy = self.session.rule_policy();
        if previous == difficulty {
            return Ok(previous);
        }
        let country_biases = country.map_or_else(
            crate::rules::ruleset::CountryDifficultyBiases::default,
            |id| rules.country_difficulty_biases(self.interner.resolve(id)),
        );
        let Some(house) = self.houses.get_mut(&target_id) else {
            return Err(DebugToolsError::UnknownHouse);
        };
        house.set_difficulty_live(difficulty, rules, country_biases, policy);
        self.debug_tools.owner = Some(owner);
        self.debug_tools.modified = true;
        self.note_revision();
        Ok(previous)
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
        let _canonical = self.effective_shared_cell_dummy().attach_canonical();
        let (local_owner, recipient) = self.resolve_trainer_spawn_houses(target_house)?;
        self.validate_skirmish_spawn_plan(recipient, type_id, count, at, rules)?;
        self.debug_tools.owner = Some(local_owner);
        self.debug_tools.modified = true;
        self.spawn_skirmish_placeable(recipient, type_id, count, at, rules)
    }

    /// Whether `type_id` is currently an active trainer-granted superweapon for
    /// the living local house.
    pub fn trainer_has_granted_superweapon_id(&self, type_id: InternedId) -> bool {
        let Ok(owner) = trainer_write_owner(&self.session, &self.debug_tools, &self.houses) else {
            return false;
        };
        self.debug_tools.owner == Some(owner)
            && self
                .debug_tools
                .granted_supers
                .iter()
                .any(|grant| grant.type_id == type_id)
            && self
                .super_weapons
                .get(&owner)
                .and_then(|weapons| weapons.get(&type_id))
                .is_some_and(|instance| instance.is_active())
    }

    /// Whether `sw_id` is currently an active trainer-granted superweapon for
    /// the living local house.
    pub fn trainer_has_granted_superweapon(&self, sw_id: &str) -> bool {
        let Some(type_id) = self.interner.get(sw_id) else {
            return false;
        };
        self.trainer_has_granted_superweapon_id(type_id)
    }

    /// Whether `sw_id` (or its paired `PreClick` source when `sw_id` is a
    /// `PostClick` stage like Chrono Warp) is currently an active trainer grant.
    pub fn trainer_has_granted_or_paired_superweapon(
        &self,
        rules: &crate::rules::ruleset::RuleSet,
        sw_id: &str,
    ) -> bool {
        if self.trainer_has_granted_superweapon(sw_id) {
            return true;
        }
        let Ok(owner) = trainer_write_owner(&self.session, &self.debug_tools, &self.houses) else {
            return false;
        };
        let Some(sw) = rules.super_weapon(sw_id) else {
            return false;
        };
        crate::sim::superweapon::paired_pre_click_source(
            &self.interner,
            &self.houses,
            &self.super_weapons,
            rules,
            owner,
            sw,
        )
        .is_some_and(|pre_id| self.trainer_has_granted_superweapon_id(pre_id))
    }

    /// Whether any trainer-granted superweapon is currently active for the
    /// living local house (read-only pre-check before taking a write lock).
    pub fn has_any_trainer_granted_superweapon(&self) -> bool {
        let Ok(owner) = trainer_write_owner(&self.session, &self.debug_tools, &self.houses) else {
            return false;
        };
        self.debug_tools.owner == Some(owner)
            && self.debug_tools.granted_supers.iter().any(|grant| {
                self.super_weapons
                    .get(&owner)
                    .and_then(|weapons| weapons.get(&grant.type_id))
                    .is_some_and(|instance| instance.is_active())
            })
    }

    /// Grant (or upgrade) a launchable superweapon to the living local house and
    /// charge it to 100% Ready immediately. When `one_time` is true and the
    /// house did not already own the superweapon, it consumes after one launch;
    /// when false, it stays permanently on the sidebar until revoked or reset.
    pub fn trainer_grant_superweapon(
        &mut self,
        sw_id: &str,
        one_time: bool,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> Result<InternedId, DebugToolsError> {
        let owner = trainer_write_owner(&self.session, &self.debug_tools, &self.houses)?;
        let sw = trainer_superweapon_launchable(rules, sw_id)
            .ok_or(DebugToolsError::Unavailable)?;
        let type_id = self.interner.intern(&sw.id);
        let receipt = crate::sim::superweapon::grant_super_for_trainer(
            &self.interner,
            &self.session,
            &mut self.substrate,
            &mut self.houses,
            &mut self.super_weapons,
            rules,
            owner,
            type_id,
            one_time,
        )
        .ok_or(DebugToolsError::Unavailable)?;
        if receipt.modified_ownership
            && !self
                .debug_tools
                .granted_supers
                .iter()
                .any(|grant| grant.type_id == type_id)
        {
            self.debug_tools.granted_supers.push(TrainerSuperGrant {
                type_id,
                prev_active: receipt.prev_active,
                prev_can_lose: receipt.prev_can_lose,
                prev_one_time: receipt.prev_one_time,
            });
        }
        self.debug_tools.owner = Some(owner);
        self.debug_tools.modified = true;
        self.note_revision();
        Ok(type_id)
    }

    /// Grant every launchable superweapon in the active ruleset permanently to
    /// the local house, charged 100% Ready immediately.
    pub fn trainer_grant_all_superweapons(
        &mut self,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> Result<usize, DebugToolsError> {
        let owner = trainer_write_owner(&self.session, &self.debug_tools, &self.houses)?;
        let ids: Vec<String> = rules
            .super_weapon_order
            .iter()
            .filter_map(|id| trainer_superweapon_launchable(rules, id).map(|sw| sw.id.clone()))
            .collect();
        let mut count = 0usize;
        for sw_id in ids {
            let type_id = self.interner.intern(&sw_id);
            if let Some(receipt) = crate::sim::superweapon::grant_super_for_trainer(
                &self.interner,
                &self.session,
                &mut self.substrate,
                &mut self.houses,
                &mut self.super_weapons,
                rules,
                owner,
                type_id,
                false,
            ) {
                if receipt.modified_ownership
                    && !self
                        .debug_tools
                        .granted_supers
                        .iter()
                        .any(|grant| grant.type_id == type_id)
                {
                    self.debug_tools.granted_supers.push(TrainerSuperGrant {
                        type_id,
                        prev_active: receipt.prev_active,
                        prev_can_lose: receipt.prev_can_lose,
                        prev_one_time: receipt.prev_one_time,
                    });
                }
                count += 1;
            }
        }
        if count > 0 {
            self.debug_tools.owner = Some(owner);
            self.debug_tools.modified = true;
            self.note_revision();
        }
        Ok(count)
    }

    /// Revoke a single trainer-granted superweapon for the local house.
    /// Restores pre-trainer ownership flags, keeping superweapons backed by a
    /// live owned building or a prior campaign trigger grant active while
    /// deactivating building-less trainer grants immediately.
    pub fn trainer_revoke_superweapon(
        &mut self,
        sw_id: &str,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> Result<bool, DebugToolsError> {
        let _canonical = self.effective_shared_cell_dummy().attach_canonical();
        let owner = trainer_write_owner(&self.session, &self.debug_tools, &self.houses)?;
        let Some(type_id) = self.interner.get(sw_id) else {
            return Ok(false);
        };
        let Some(pos) = self
            .debug_tools
            .granted_supers
            .iter()
            .position(|grant| grant.type_id == type_id)
        else {
            return Ok(false);
        };
        let grant = self.debug_tools.granted_supers.remove(pos);
        let deactivated = crate::sim::superweapon::revoke_super_for_trainer(
            &mut self.substrate,
            &self.interner,
            &self.session,
            &mut self.sound_events,
            &mut self.houses,
            &mut self.power_states,
            &mut self.super_weapons,
            rules,
            owner,
            grant.type_id,
            grant.prev_active,
            grant.prev_can_lose,
            grant.prev_one_time,
        );
        if deactivated {
            self.apply_call_follow_ups(rules, &mut crate::sim::world::FrameEffects::empty());
        }
        self.note_revision();
        Ok(true)
    }

    /// Revoke every trainer-granted superweapon for the local house, keeping
    /// any superweapon provided by a real owned building or a prior campaign
    /// trigger grant.
    pub fn trainer_clear_granted_superweapons(
        &mut self,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> Result<usize, DebugToolsError> {
        let _canonical = self.effective_shared_cell_dummy().attach_canonical();
        let owner = trainer_write_owner(&self.session, &self.debug_tools, &self.houses)?;
        let granted = std::mem::take(&mut self.debug_tools.granted_supers);
        let count = granted.len();
        let mut any_deactivated = false;
        for grant in granted {
            any_deactivated |= crate::sim::superweapon::revoke_super_for_trainer(
                &mut self.substrate,
                &self.interner,
                &self.session,
                &mut self.sound_events,
                &mut self.houses,
                &mut self.power_states,
                &mut self.super_weapons,
                rules,
                owner,
                grant.type_id,
                grant.prev_active,
                grant.prev_can_lose,
                grant.prev_one_time,
            );
        }
        if any_deactivated {
            self.apply_call_follow_ups(rules, &mut crate::sim::world::FrameEffects::empty());
        }
        if count > 0 {
            self.note_revision();
        }
        Ok(count)
    }

    /// At the existing master-frame boundary; queued actions are consumed once.
    pub fn apply_debug_tools(&mut self, rules: &crate::rules::ruleset::RuleSet) {
        let _canonical = self.effective_shared_cell_dummy().attach_canonical();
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
        if !self.debug_tools.granted_supers.is_empty() {
            let super_weapons = &self.super_weapons;
            self.debug_tools.granted_supers.retain(|grant| {
                super_weapons
                    .get(&owner)
                    .and_then(|weapons| weapons.get(&grant.type_id))
                    .is_some_and(|instance| instance.is_active())
            });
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
        if flags.instant_superweapons {
            let frame = self.session.binary_frame();
            for (type_id, instance) in self.super_weapons.house_instances_mut(&owner) {
                if let Some(sw) = rules.super_weapon(self.interner.resolve(*type_id))
                    && instance.needs_debug_instant_charge(sw, frame)
                {
                    instance.debug_charge_full(sw, frame);
                }
            }
        }
        if pending & 1 != 0 {
            let mut healed_structure = false;
            let entities = &mut self.substrate.entities;
            let interner = &self.interner;
            entities.for_each_entry_mut(
                |_| true,
                |entry| {
                    let status = entry.status();
                    let health = entry.health();
                    let entity = entry.get();
                    if entity.owner() != owner
                        || !status.is_object_alive()
                        || status.is_dying()
                        || !health.is_alive()
                    {
                        return;
                    }
                    if let Some(object) = interner.object_type(entity.type_ref(), rules)
                        && object.strength > health.current()
                    {
                        let (entity, mut hot) = entry.into_hot_mut();
                        hot.health_mut().set(object.strength);
                        healed_structure |=
                            entity.category().is_structure();
                    }
                },
            );
            // The paused action bypasses Building AI's ordinary health sample.
            // Ask the existing House owner to refresh retained generation even
            // if the building's next live AI visit is gated.
            if healed_structure {
                Self::invalidate_house_power(&self.houses, &mut self.power_states, owner, true);
            }
        }
        if pending & 2 != 0 {
            self.substrate.entities.for_each_entry_mut(
                |cat| !cat.is_structure(),
                |entry| {
                    let status = entry.status();
                    let entity = entry.get();
                    if entity.owner() == owner
                        && status.is_object_alive()
                        && !status.is_dying()
                    {
                        entry.into_mut().veterancy.set_elite();
                    }
                },
            );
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
            let ids: Vec<_> = promotion_targets(&self.substrate.entities, owner).collect();
            for id in ids {
                if let Some(actor) = self.substrate.entities.get_mut(id) {
                    actor.veterancy.set_elite();
                }
            }
        }
        if pending & 16 != 0 {
            self.house_maps().set_explored(owner, true, rules);
        }
    }

    /// The paid repair assistant and the free trainer must never both
    /// service the same house. Use the same admission at both call sites.
    pub fn trainer_auto_repair_owner(&self) -> Option<InternedId> {
        if !self.debug_tools.flags.auto_repair {
            return None;
        }
        let owner = trainer_write_owner(&self.session, &self.debug_tools, &self.houses).ok()?;
        (self.debug_tools.owner == Some(owner)).then_some(owner)
    }

    /// Called only from the master frame. Applying a chat setting immediately
    /// must not grant an extra repair between ticks.
    pub(crate) fn apply_debug_tools_tick(
        &mut self,
        rules: &crate::rules::ruleset::RuleSet,
        effects: &mut crate::sim::world::FrameEffects<'_>,
    ) {
        let Some(owner) = self.trainer_auto_repair_owner() else {
            return;
        };
        let mut repaired = Vec::new();
        let mut stopped = false;
        let mut stopped_repairs = Vec::new();
        let interner = &self.interner;
        self.substrate.entities.for_each_entry_mut(
            |cat| cat.is_structure(),
            |entry| {
                let status = entry.status();
                let health = entry.health();
                let entity = entry.get();
                if entity.owner() != owner
                    || !status.is_object_alive()
                    || status.is_dying()
                    || !health.is_alive()
                {
                    return;
                }
                let Some(object) = interner.object_type(entity.type_ref(), rules) else {
                    return;
                };
                let strength = object.strength;
                let current = health.current();
                if current >= strength && !entity.building.repairing.is_on() {
                    return;
                }
                let id = entry.id();
                let owner_at_switch = entity.owner();
                let type_ref_at_switch = entity.type_ref();
                let (entity, mut hot) = entry.into_hot_mut();
                // A paid order from before the toggle could still charge this
                // tick, including on a building that is already at full health.
                if entity.building.repairing.is_on() {
                    entity.building.repairing.stop();
                    stopped = true;
                    stopped_repairs.push((id, owner_at_switch, type_ref_at_switch));
                }
                if current < strength {
                    let step = (strength / 100).max(1);
                    let next = current.saturating_add(step).min(strength);
                    hot.health_mut().set(next);
                    repaired.push((id, next - current, next == strength, strength));
                }
            },
        );
        // The debug trainer stop is a real repair-byte switch too: record it
        // in the same queue and raise one exact event per transition.
        for (id, owner_at_switch, type_ref) in stopped_repairs {
            self.substrate
                .repair_toggles
                .record(crate::sim::production::RepairToggle {
                    building: id,
                    owner: owner_at_switch,
                    type_ref,
                    on: false,
                    source: crate::sim::production::RepairToggleSource::DebugTrainer,
                });
        }
        self.drain_repair_toggles(rules, effects);
        if stopped || !repaired.is_empty() {
            self.note_revision();
        }
        if !repaired.is_empty() {
            Self::invalidate_house_power(&self.houses, &mut self.power_states, owner, true);
        }
        // Refresh after the entity walk. Damage art can replace attached
        // animations, which needs the other simulation owners.
        for (id, amount, full, strength) in repaired {
            if let Some(estimate) = self.substrate.entities.estimated_health_mut(id) {
                if full {
                    estimate.reset(strength);
                } else {
                    estimate.add_repair(amount);
                }
            }
            self.refresh_building_damage_state(id, rules);
            Self::retire_damage_smoke_after_heal(&self.interner, &mut self.substrate, id, rules);
        }
    }
}

/// Whether the active offline trainer grants this owner the native
/// build-anywhere exception. This is a read-only mechanism predicate.
pub fn placement_build_anywhere(
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    owner: InternedId,
) -> bool {
    debug_flags_for(session, debug_tools, houses, owner).build_anywhere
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

/// Whether `sw_id` names a user-launchable superweapon in `rules` (excludes
/// internal second-stage `PostClick` entries like Chrono Warp, `NoEffect`
/// placeholders, and Ares-only kinds when Ares extensions are inactive).
pub fn trainer_superweapon_launchable<'a>(
    rules: &'a crate::rules::ruleset::RuleSet,
    sw_id: &str,
) -> Option<&'a crate::rules::superweapon_type::SuperWeaponType> {
    use crate::rules::superweapon_type::SuperWeaponKind;
    let sw = rules.super_weapon(sw_id)?;
    if sw.post_click || sw.kind == SuperWeaponKind::NoEffect {
        return None;
    }
    if !rules.ares_form() && sw.kind.is_extension() && sw.kind != SuperWeaponKind::IonCannon {
        return None;
    }
    Some(sw)
}

/// Whether the offline trainer actively granted `sw_type_id` to `owner` (used to
/// allow building-less Nuclear Missile drops and cross-faction Ares launches
/// without altering normal gameplay or triggers).
pub(crate) fn trainer_allows_superweapon(
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    owner: InternedId,
    sw_type_id: InternedId,
) -> bool {
    trainer_available(session, debug_tools, houses)
        && debug_tools.owner == Some(owner)
        && debug_tools
            .granted_supers
            .iter()
            .any(|grant| grant.type_id == sw_type_id)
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
                .selected_ids()
                .take(crate::sim::debug_event_log::DEBUG_EVENT_ENTITY_LIMIT)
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
        let (entity, mut hot) = GameEntity::new_at_frame_zero_for_test(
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
        hot.set_selected_for_test(true);
        sim.substrate.entities.insert_pair((entity, hot));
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
        use crate::sim::superweapon::invulnerability::InvulnKind;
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
                .insert_pair(GameEntity::new_at_frame_zero_for_test(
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
        assert_eq!(sim.entities().health(1).unwrap().current(), 100);
        assert!(sim.entities().invulnerability(1).is_none());
        sim.commit_direct_damage_receiver(
            &rules,
            None,
            hit(2, 1, owner, 10),
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(sim.entities().health(2).unwrap().current(), 70);
        sim.substrate
            .entities
            .apply_invulnerability(1, 0, 300, InvulnKind::IronCurtain);
        let original = crate::util::save_codec::serialize(
            &sim.substrate.entities.invulnerability(1),
        )
        .unwrap();
        sim.apply_debug_tools(&rules);
        sim.set_cheat_flags(CheatFlags::default()).unwrap();
        assert_eq!(
            crate::util::save_codec::serialize(&sim.entities().invulnerability(1)).unwrap(),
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
                .insert_pair(GameEntity::new_at_frame_zero_for_test(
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
        assert_eq!(sim.entities().health(1).unwrap().current(), 100);
        assert_eq!(sim.entities().get(1).unwrap().veterancy.rank(), 200);
        assert_eq!(sim.entities().health(2).unwrap().current(), 10);
        assert_eq!(sim.entities().get(2).unwrap().veterancy.rank(), 0);
        sim.substrate.entities.health_mut_for_test(1).unwrap().set(50);
        sim.apply_debug_tools(&rules);
        assert_eq!(
            sim.entities().health(1).unwrap().current(),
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
        sim.substrate.entities.insert_pair(entity);
        sim.power_states.map_mut_for_test().insert(
            owner,
            crate::sim::power_system::PowerState::settled_for_test(),
        );
        sim.request_trainer_action(TrainerAction::HealAll).unwrap();
        sim.apply_debug_tools(&rules);
        assert_eq!(sim.entities().health(1).unwrap().current(), 100);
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
        assert!(!sim.trainer_can_promote_selected());
        for (id, house, ty, cat, selected) in [
            (1, owner, inf, crate::map::entities::EntityCategory::Infantry, true),
            (2, owner, inf, crate::map::entities::EntityCategory::Infantry, false),
            (3, enemy, inf, crate::map::entities::EntityCategory::Infantry, true),
            (4, owner, bld, crate::map::entities::EntityCategory::Structure, true),
        ] {
            let (entity, mut hot) = GameEntity::new_at_frame_zero_for_test(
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
            hot.set_selected_for_test(selected);
            sim.substrate.entities.insert_pair((entity, hot));
        }
        assert!(sim.trainer_can_promote_selected());
        sim.request_trainer_action(TrainerAction::PromoteSelected)
            .unwrap();
        sim.apply_debug_tools(rules);
        // A selected elite unit, enemy and building cannot be promoted.
        assert!(!sim.trainer_can_promote_selected());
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
            .iter_with_core()
            .filter(|(_, e, core)| e.owner() == enemy && core.status().is_live_on_map(core.is_alive()))
            .count();
        let local_units = sim
            .entities()
            .iter_with_core()
            .filter(|(_, e, core)| e.owner() == owner && core.status().is_live_on_map(core.is_alive()))
            .count();
        assert_eq!(enemy_units, 1_100);
        assert_eq!(local_units, 0);
    }

    fn superweapon_test_rules() -> crate::rules::ruleset::RuleSet {
        crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            "\
[SuperWeaponTypes]
0=NukeSpecial
1=IronCurtainSpecial
2=LightningStormSpecial
3=ChronoSphereSpecial
4=ChronoWarpSpecial
5=DummySpecial
[BuildingTypes]
0=GAIRON
[Warheads]
0=NUKE
[Projectiles]
0=NukeDown
[NukeSpecial]
Name=Nuclear Missile
Type=MultiMissile
Action=Nuke
RechargeTime=5
IsPowered=yes
DisableableFromShell=yes
[IronCurtainSpecial]
Name=Iron Curtain
Type=IronCurtain
Action=IronCurtain
RechargeTime=5
IsPowered=yes
DisableableFromShell=yes
[LightningStormSpecial]
Name=Lightning Storm
Type=LightningStorm
Action=LightningStorm
RechargeTime=5
IsPowered=yes
DisableableFromShell=yes
[ChronoSphereSpecial]
Name=Chronosphere
Type=ChronoSphere
Action=ChronoSphere
PreClick=yes
RechargeTime=5
IsPowered=yes
DisableableFromShell=yes
[ChronoWarpSpecial]
Name=Chrono Warp
Type=ChronoWarp
Action=ChronoWarp
PostClick=yes
PreDependent=ChronoSphere
RechargeTime=1
IsPowered=no
[DummySpecial]
Name=Dummy
Type=NoEffect
Action=None
RechargeTime=1
[GAIRON]
Name=Iron Curtain Device
Strength=1000
SuperWeapon=IronCurtainSpecial
Primary=NukePayload
[NukePayload]
Damage=600
Projectile=NukeDown
Warhead=NUKE
Speed=100
[NukeDown]
Vertical=yes
[NUKE]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
",
        ))
        .unwrap()
    }

    #[test]
    fn trainer_grant_revoke_and_clear_superweapons_work_offline_and_reject_online() {
        let rules = superweapon_test_rules();
        let (mut sim, owner) = offline();

        // PostClick and NoEffect entries are not launchable via the trainer.
        assert!(trainer_superweapon_launchable(&rules, "NukeSpecial").is_some());
        assert!(trainer_superweapon_launchable(&rules, "ChronoSphereSpecial").is_some());
        assert!(trainer_superweapon_launchable(&rules, "ChronoWarpSpecial").is_none());
        assert!(trainer_superweapon_launchable(&rules, "DummySpecial").is_none());
        assert!(trainer_superweapon_launchable(&rules, "NoSuchSuper").is_none());
        assert_eq!(
            sim.trainer_grant_superweapon("ChronoWarpSpecial", false, &rules),
            Err(DebugToolsError::Unavailable)
        );
        assert_eq!(
            sim.trainer_grant_superweapon("DummySpecial", false, &rules),
            Err(DebugToolsError::Unavailable)
        );

        // Grant Nuke permanently: active, ready, tracked, and silent (does not
        // emit SuperWeaponStatusChanged which would drop an armed cursor).
        let _ = sim.take_sound_events_for_test();
        let nuke_id = sim
            .trainer_grant_superweapon("NukeSpecial", false, &rules)
            .expect("grant NukeSpecial");
        assert!(sim.trainer_modified());
        assert!(sim.trainer_has_granted_superweapon("NukeSpecial"));
        let nuke = sim.super_weapons.get(&owner).unwrap().get(&nuke_id).unwrap();
        assert!(nuke.is_active());
        assert!(nuke.is_ready());
        assert!(!nuke.is_one_time());
        assert!(!nuke.is_suspended());
        assert!(
            sim.take_sound_events_for_test().is_empty(),
            "grant must not emit SuperWeaponStatusChanged"
        );

        // Revoking a building-less grant deactivates it immediately and emits
        // SuperWeaponStatusChanged so any armed cursor clears.
        assert_eq!(
            sim.trainer_revoke_superweapon("NukeSpecial", &rules),
            Ok(true)
        );
        assert!(!sim.trainer_has_granted_superweapon("NukeSpecial"));
        let nuke = sim.super_weapons.get(&owner).unwrap().get(&nuke_id).unwrap();
        assert!(!nuke.is_active());
        assert!(sim.take_sound_events_for_test().iter().any(|ev| matches!(
            ev,
            crate::sim::world::SimSoundEvent::SuperWeaponStatusChanged {
                owner: ev_owner,
                sw_type,
            } if *ev_owner == owner && *sw_type == nuke_id
        )));

        // Grant All grants all four launchable entries (Nuke, IronCurtain, LightningStorm, ChronoSphere).
        assert_eq!(sim.trainer_grant_all_superweapons(&rules), Ok(4));
        assert_eq!(sim.debug_tools.granted_supers.len(), 4);

        // A superweapon backed by a real owned building stays active when cleared.
        let gairon_type = sim.interner.intern("GAIRON");
        let bld = GameEntity::new_at_frame_zero_for_test(
            1,
            10,
            10,
            0,
            0,
            owner,
            crate::sim::combat::Health::new(1000),
            gairon_type,
            crate::map::entities::EntityCategory::Structure,
            0,
            1,
            false,
        );
        let bld_id = sim.substrate.entities.insert_pair(bld);
        sim.substrate
            .entities
            .status_mut_for_test(bld_id)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(false);
        crate::sim::world::append_house_base_building_for_test(&sim.substrate, &mut sim.houses, 1);
        assert_eq!(sim.trainer_clear_granted_superweapons(&rules), Ok(4));
        assert!(!sim.has_any_trainer_granted_superweapon());
        let iron_id = sim.interner.intern("IronCurtainSpecial");
        assert!(
            sim.super_weapons
                .get(&owner)
                .unwrap()
                .get(&iron_id)
                .unwrap()
                .is_active(),
            "building-backed Iron Curtain must remain active after clearing trainer grants"
        );
        assert!(
            !sim.super_weapons
                .get(&owner)
                .unwrap()
                .get(&nuke_id)
                .unwrap()
                .is_active(),
            "building-less Nuke must deactivate after clearing trainer grants"
        );

        // Online/Network and Replay sessions reject superweapon grants.
        sim.set_debug_session_context(DebugSessionContext::Network);
        assert_eq!(
            sim.trainer_grant_superweapon("NukeSpecial", true, &rules),
            Err(DebugToolsError::Unavailable)
        );
        assert_eq!(
            sim.trainer_grant_all_superweapons(&rules),
            Err(DebugToolsError::Unavailable)
        );
        sim.set_debug_session_context(DebugSessionContext::Replay);
        assert_eq!(
            sim.trainer_grant_superweapon("NukeSpecial", false, &rules),
            Err(DebugToolsError::Unavailable)
        );
    }

    #[test]
    fn instant_superweapons_recharges_active_superweapons_on_next_apply() {
        let rules = superweapon_test_rules();
        let (mut sim, owner) = offline();

        let iron_id = sim
            .trainer_grant_superweapon("IronCurtainSpecial", false, &rules)
            .unwrap();
        let iron_sw = rules.super_weapon("IronCurtainSpecial").unwrap();
        sim.set_cheat_flags(CheatFlags {
            instant_superweapons: true,
            ..Default::default()
        })
        .unwrap();

        // Fire Iron Curtain through the real launch path so finish_click_fire
        // discharges it, then apply_debug_tools recharges it immediately.
        let terrain = crate::map::resolved_terrain::test_retail_clear_grid(64, 64);
        sim.install_resolved_terrain_for_new_map(terrain);
        let mut effects = crate::sim::world::FrameEffects::empty();
        assert!(sim.fire_super_weapon_selected(
            &rules,
            owner,
            iron_id,
            None,
            (16, 16),
            None,
            &mut effects,
            crate::sim::superweapon::SuperWeaponTargetSource::Manual,
            None,
        ));
        let inst = sim.super_weapons.get(&owner).unwrap().get(&iron_id).unwrap();
        assert!(!inst.is_ready());
        assert!(inst.needs_debug_instant_charge(iron_sw, 0));

        sim.apply_debug_tools(&rules);
        let inst = sim.super_weapons.get(&owner).unwrap().get(&iron_id).unwrap();
        assert!(inst.is_ready());
        assert!(!inst.needs_debug_instant_charge(iron_sw, 0));

        // One-time granted superweapon that has deactivated is pruned from granted_supers.
        let nuke_id = sim
            .trainer_grant_superweapon("NukeSpecial", true, &rules)
            .unwrap();
        sim.super_weapons
            .instance_mut(&owner, &nuke_id)
            .unwrap()
            .deactivate();
        assert!(
            !sim.has_any_trainer_granted_superweapon()
                || !sim.trainer_has_granted_superweapon("NukeSpecial")
        );
        sim.apply_debug_tools(&rules);
        assert!(
            !sim.debug_tools
                .granted_supers
                .iter()
                .any(|g| g.type_id == nuke_id)
        );
    }

    #[test]
    fn campaign_trigger_and_building_superweapons_survive_grant_clear_and_fire() {
        let rules = superweapon_test_rules();
        let (mut sim, owner) = offline();

        // 1. Campaign trigger grants Nuke permanently (can_lose=false, no building).
        let nuke_id = sim.interner.intern("NukeSpecial");
        sim.super_weapons.ensure_house_instance(owner, nuke_id, 0);
        assert!(crate::sim::superweapon::trigger_grant_super(
            &sim.interner,
            &sim.session,
            &mut sim.substrate,
            &mut sim.houses,
            &mut sim.super_weapons,
            &rules,
            owner,
            nuke_id,
            false,
        ));
        assert!(!sim.trainer_has_granted_superweapon("NukeSpecial"));

        // Clicking FIRE (one_time=true) on an already-active unheld scripted/building SW
        // tops it up without registering it in granted_supers or altering ownership flags.
        sim.trainer_grant_superweapon("NukeSpecial", true, &rules)
            .unwrap();
        assert!(!sim.trainer_has_granted_superweapon("NukeSpecial"));

        // Grant All upgrades everything, then Clear restores the scripted Nuke intact
        // while deactivating building-less trainer-only ChronoSphere.
        assert_eq!(sim.trainer_grant_all_superweapons(&rules), Ok(4));
        assert_eq!(sim.trainer_clear_granted_superweapons(&rules), Ok(4));
        let nuke = sim.super_weapons.get(&owner).unwrap().get(&nuke_id).unwrap();
        assert!(
            nuke.is_active() && !nuke.can_lose() && !nuke.is_one_time(),
            "campaign trigger-granted Nuke must stay active with can_lose=false after Clear"
        );
        let chrono_id = sim.interner.intern("ChronoSphereSpecial");
        assert!(
            !sim.super_weapons
                .get(&owner)
                .unwrap()
                .get(&chrono_id)
                .unwrap()
                .is_active(),
            "trainer-only ChronoSphere must deactivate after Clear"
        );
    }

    #[test]
    fn revoking_chronosphere_notifies_paired_chronowarp_and_clears_paired_check() {
        let rules = superweapon_test_rules();
        let (mut sim, owner) = offline();
        let warp_id = sim.interner.intern("ChronoWarpSpecial");
        let sphere_id = sim
            .trainer_grant_superweapon("ChronoSphereSpecial", false, &rules)
            .unwrap();
        assert!(sim.trainer_has_granted_or_paired_superweapon(&rules, "ChronoSphereSpecial"));
        assert!(sim.trainer_has_granted_or_paired_superweapon(&rules, "ChronoWarpSpecial"));

        let _ = sim.take_sound_events_for_test();
        assert_eq!(
            sim.trainer_revoke_superweapon("ChronoSphereSpecial", &rules),
            Ok(true)
        );
        let events = sim.take_sound_events_for_test();
        assert!(events.iter().any(|ev| matches!(
            ev,
            crate::sim::world::SimSoundEvent::SuperWeaponStatusChanged {
                owner: ev_owner,
                sw_type,
            } if *ev_owner == owner && *sw_type == sphere_id
        )));
        assert!(events.iter().any(|ev| matches!(
            ev,
            crate::sim::world::SimSoundEvent::SuperWeaponStatusChanged {
                owner: ev_owner,
                sw_type,
            } if *ev_owner == owner && *sw_type == warp_id
        )));
        assert!(!sim.trainer_has_granted_or_paired_superweapon(&rules, "ChronoWarpSpecial"));
    }

    #[test]
    fn use_charge_drain_instant_recharge_and_active_drain_are_preserved() {
        let rules = crate::rules::ruleset::RuleSet::from_ini(
            &crate::rules::ini_parser::IniFile::from_str(
                "[SuperWeaponTypes]\n0=DrainSpecial\n\
                 [DrainSpecial]\nName=Drain Power\nType=IronCurtain\nAction=IronCurtain\n\
                 RechargeTime=5\nUseChargeDrain=yes\n",
            ),
        )
        .unwrap();
        let (mut sim, owner) = offline();
        let drain_id = sim
            .trainer_grant_superweapon("DrainSpecial", false, &rules)
            .unwrap();
        let drain_sw = rules.super_weapon("DrainSpecial").unwrap();
        assert_eq!(
            sim.super_weapons
                .get(&owner)
                .unwrap()
                .get(&drain_id)
                .unwrap()
                .charge_drain_state(),
            1
        );

        // Simulate early-cancel recharge (state 1, not ready) -> needs_debug_instant_charge is true,
        // and debug_charge_full immediately settles it to remaining = 0 so it does not re-trigger.
        let inst = sim.super_weapons.instance_mut(&owner, &drain_id).unwrap();
        inst.set_charge_percentage(30, drain_sw, 0);
        assert!(inst.needs_debug_instant_charge(drain_sw, 0));
        inst.debug_charge_full(drain_sw, 0);
        assert!(!inst.needs_debug_instant_charge(drain_sw, 0));

        // Simulate active drain (state 2) -> Charge action, debug_ready_now, and instant recharge
        // must all preserve the active drain state and remaining duration.
        let inst = sim.super_weapons.instance_mut(&owner, &drain_id).unwrap();
        inst.set_charge_percentage(40, drain_sw, 0);
        inst.set_charge_drain_state_for_test(2);
        let duration_before = inst.charge_duration();
        assert!(!inst.needs_debug_instant_charge(drain_sw, 0));
        inst.debug_ready_now(drain_sw, 0);
        assert_eq!(inst.charge_drain_state(), 2);
        sim.request_trainer_action(TrainerAction::SuperweaponsReady)
            .unwrap();
        sim.apply_debug_tools(&rules);
        let inst = sim.super_weapons.get(&owner).unwrap().get(&drain_id).unwrap();
        assert_eq!(inst.charge_drain_state(), 2);
        assert_eq!(inst.charge_duration(), duration_before);

        // Revoking an actively draining trainer grant deactivates it and resets drain state to -1.
        assert_eq!(
            sim.trainer_revoke_superweapon("DrainSpecial", &rules),
            Ok(true)
        );
        let inst = sim.super_weapons.get(&owner).unwrap().get(&drain_id).unwrap();
        assert!(!inst.is_active());
        assert_eq!(inst.charge_drain_state(), -1);
    }

    #[test]
    fn trainer_granted_nuke_launches_without_silo() {
        let rules = superweapon_test_rules();
        let (mut sim, owner) = offline();
        let terrain = crate::map::resolved_terrain::test_retail_clear_grid(64, 64);
        sim.install_resolved_terrain_for_new_map(terrain);

        // 1. Non-trainer permanent Nuke without a Nuke Silo cannot launch.
        let nuke_id = sim.interner.intern("NukeSpecial");
        let nuke_sw = rules.super_weapon("NukeSpecial").unwrap();
        let inst = sim.super_weapons.ensure_house_instance(owner, nuke_id, 0);
        inst.set_trainer_permanent();
        // Activate through normal grant flags without registering in debug_tools.granted_supers.
        sim.super_weapons
            .instance_mut(&owner, &nuke_id)
            .unwrap()
            .restore_trainer_grant_flags(true, false);
        crate::sim::superweapon::grant_super_for_trainer(
            &sim.interner,
            &sim.session,
            &mut sim.substrate,
            &mut sim.houses,
            &mut sim.super_weapons,
            &rules,
            owner,
            nuke_id,
            false,
        );
        assert!(!sim.trainer_has_granted_superweapon("NukeSpecial"));
        let mut effects = crate::sim::world::FrameEffects::empty();
        let _ = sim.fire_super_weapon_selected(
            &rules,
            owner,
            nuke_id,
            None,
            (16, 16),
            None,
            &mut effects,
            crate::sim::superweapon::SuperWeaponTargetSource::Manual,
            None,
        );
        assert!(
            sim.projectiles.is_empty(),
            "non-trainer permanent Nuke without a silo must not drop a payload"
        );

        // 2. Trainer-granted permanent Nuke without a silo falls back to direct payload drop.
        sim.trainer_grant_superweapon("NukeSpecial", false, &rules)
            .unwrap();
        assert!(sim.trainer_has_granted_superweapon("NukeSpecial"));
        assert!(
            sim.fire_super_weapon_selected(
                &rules,
                owner,
                nuke_id,
                None,
                (16, 16),
                None,
                &mut effects,
                crate::sim::superweapon::SuperWeaponTargetSource::Manual,
                None,
            ),
            "trainer-granted permanent Nuke should drop payload directly without a silo"
        );
        assert!(
            !sim.projectiles.is_empty(),
            "direct Nuke payload projectile should be in flight"
        );
        let _ = nuke_sw;
    }

    fn with_computer() -> (Simulation, InternedId, InternedId) {
        let (mut sim, owner) = offline();
        let computer = sim.interner.intern("Computer1");
        sim.houses
            .register(HouseState::new(computer, 1, None, false, 0, 10));
        (sim, owner, computer)
    }

    fn gift_match() -> (Simulation, InternedId, InternedId) {
        let (mut sim, owner, ai) = with_computer();
        sim.session
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
        sim.install_resolved_terrain_for_new_map(
            crate::map::resolved_terrain::test_retail_clear_grid(128, 128),
        );
        sim.set_playfield_bounds_for_test(Some(
            crate::map::playfield::PlayfieldBounds::from_normalized_local_size(64, 2, 2, 60, 60),
        ));
        (sim, owner, ai)
    }

    #[test]
    fn viewer_gifts_refuse_invalid_contexts_and_credit_the_selected_house_once() {
        use ViewerReward::*;
        let rules = superweapon_test_rules();
        let (mut sim, owner, ai) = gift_match();
        let computer = Some("Computer1");
        assert!(
            sim.apply_viewer_reward(Credits(5001), computer, None, &rules)
                .is_err()
        );
        assert!(
            sim.apply_viewer_reward(Nuke, None, Some((2, 2)), &rules)
                .is_err()
        );
        assert!(
            sim.apply_viewer_reward(IronCurtain, None, Some((64, 64)), &rules)
                .is_err()
        );
        assert!(!sim.trainer_modified());
        assert_eq!(
            sim.apply_viewer_reward(Credits(250), computer, None, &rules),
            Ok(250)
        );
        assert_eq!(sim.houses[&ai].economy().credits(), 250);
        assert_eq!(sim.houses[&owner].economy().credits(), 500);
        assert!(sim.trainer_modified());
        assert_eq!(sim.debug_tools.owner, Some(owner));
        sim.set_debug_session_context(DebugSessionContext::Replay);
        assert!(
            sim.apply_viewer_reward(Credits(1), computer, None, &rules)
                .is_err()
        );
        sim.set_debug_session_context(DebugSessionContext::Offline);
        sim.session
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Lan);
        assert!(
            sim.apply_viewer_reward(Credits(1), computer, None, &rules)
                .is_err()
        );
        assert_eq!(sim.houses[&ai].economy().credits(), 250);
    }

    #[test]
    fn viewer_gifts_drop_one_payload_and_cannot_stack_weather_or_spend_existing_charges() {
        use ViewerReward::*;
        let mut rules = superweapon_test_rules();
        rules.general.lightning_storm_duration = 180;
        rules.general.lightning_deferment = 15;
        let (mut sim, owner, _) = gift_match();
        let weapon = sim
            .trainer_grant_superweapon("NukeSpecial", false, &rules)
            .unwrap();
        let cell = Some((64, 64));
        let before = sim.projectiles.len();
        assert_eq!(
            sim.apply_viewer_reward(Nuke, Some("Computer1"), cell, &rules),
            Ok(1)
        );
        assert_eq!(sim.projectiles.len(), before + 1);
        assert!(sim.super_weapons[&owner][&weapon].is_ready());
        assert_eq!(sim.apply_viewer_reward(Storm, None, cell, &rules), Ok(1));
        assert_eq!(sim.lightning_storm.count_occupied(), 1);
        assert_eq!(
            sim.apply_viewer_reward(Storm, None, cell, &rules),
            Err("VERA:StreamStormActive")
        );
        assert_eq!(sim.lightning_storm.count_occupied(), 1);
    }

    fn gift_tank_rules() -> crate::rules::ruleset::RuleSet {
        crate::rules::ruleset::RuleSet::from_ini(
            &crate::rules::ini_parser::IniFile::from_str(
                "[VehicleTypes]\n0=MTNK\n\
                 [MTNK]\nPrimary=Gun\nStrength=300\nSpeed=5\nSpeedType=Track\nMovementZone=Normal\n\
                 Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
                 [Gun]\nDamage=15\nROF=10\nRange=5\nWarhead=AP\n[Warheads]\n0=AP\n[AP]\nVerses=100%\n[Clear]\nTrack=100%\n",
            ),
        ).unwrap()
    }

    #[test]
    fn viewer_gifts_each_team_attacks_the_other_base_and_manual_units_keep_their_orders() {
        use crate::sim::combat::TargetKind;
        use crate::sim::mission::mega_mission::mega_mission;
        let rules = gift_tank_rules();
        let (mut sim, owner, ai) = gift_match();
        let tank = |rival| ViewerReward::Reinforcements {
            unit: "MTNK",
            count: 1,
            rival,
        };
        let computer = Some("Computer1");
        let home = Some((56, 56));
        let away = Some((74, 74));
        assert_eq!(
            sim.apply_viewer_reward(tank(None), None, home, &rules),
            Ok(1)
        );
        assert_eq!(
            sim.apply_viewer_reward(tank(None), computer, away, &rules),
            Ok(1)
        );
        let original: Vec<_> = sim
            .entities()
            .iter_with_core()
            .map(|(id, _, _)| id)
            .collect();
        assert!(
            sim.apply_viewer_reward(tank(Some("Allies")), None, None, &rules)
                .is_err()
        );
        for side in [None, computer] {
            assert_eq!(
                sim.apply_viewer_reward(tank(computer), side, None, &rules),
                Ok(1)
            );
        }
        let mut attacked = 0;
        for (id, entity, _) in sim.entities().iter_with_core() {
            let order = mega_mission(sim.entities(), id);
            if original.contains(&id) {
                assert!(!order.is_attack_move());
            } else {
                let expected = if entity.owner() == owner {
                    away
                } else {
                    assert_eq!(entity.owner(), ai);
                    home
                };
                assert!(order.is_attack_move());
                assert_eq!(
                    order.destination(),
                    expected.map(|(x, y)| TargetKind::Cell(x, y))
                );
                attacked += 1;
            }
        }
        assert_eq!(attacked, 2);
    }

    #[test]
    fn viewer_gifts_defensive_curtain_is_local_temporary_and_cannot_reset_a_timer() {
        use ViewerReward::*;
        let rules = gift_tank_rules();
        let (mut sim, owner, _) = gift_match();
        let cell = Some((64, 64));
        let tank = Reinforcements {
            unit: "MTNK",
            count: 1,
            rival: None,
        };
        assert_eq!(sim.apply_viewer_reward(tank, None, cell, &rules), Ok(1));
        assert_eq!(
            sim.apply_viewer_reward(tank, Some("Computer1"), cell, &rules),
            Ok(1)
        );
        assert_eq!(
            sim.apply_viewer_reward(IronCurtain, None, cell, &rules),
            Ok(1)
        );
        assert_eq!(
            sim.apply_viewer_reward(IronCurtain, None, cell, &rules),
            Err("VERA:StreamNoShield")
        );
        use crate::sim::superweapon::invulnerability::is_invulnerable;
        let frame = sim.session.binary_frame();
        for slot in sim.entities().live_slots() {
            let protection = slot.invulnerability();
            let active = |at| is_invulnerable(protection.as_ref(), at);
            assert_eq!(active(frame), slot.owner() == owner);
            assert_eq!(active(frame + 149), slot.owner() == owner);
            assert!(!active(frame + 150));
        }
    }

    #[test]
    fn trainer_ai_difficulty_switches_a_computer_house_live() {
        use crate::sim::house_state::HouseDifficulty;
        let (mut sim, _owner, computer) = with_computer();
        let mut rules = crate::rules::ruleset::RuleSet::empty_for_test().clone();
        // Distinct rows prove the live switch rewrites the house's retained row
        // values, not only the enum its AI tables index.
        rules.general.difficulty_rows[0].repair_delay = 0.10;
        rules.general.difficulty_rows[1].repair_delay = 0.20;
        rules.general.difficulty_rows[2].repair_delay = 0.40;
        assert_eq!(sim.houses[&computer].difficulty(), HouseDifficulty::Normal);
        let before = sim.state_hash();
        let timer = |sim: &Simulation| {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            sim.houses[&computer]
                .team_creation()
                .hash_state(&mut hasher);
            std::hash::Hasher::finish(&hasher)
        };
        let timer_before = timer(&sim);
        let previous = sim
            .trainer_set_ai_difficulty("computer1", HouseDifficulty::Easy, &rules)
            .unwrap();
        assert_eq!(previous, HouseDifficulty::Normal);
        assert_eq!(sim.houses[&computer].difficulty(), HouseDifficulty::Easy);
        assert_eq!(sim.houses[&computer].repair_delay(), 0.40);
        assert_eq!(
            timer(&sim),
            timer_before,
            "the live switch keeps the team deadline"
        );
        assert_ne!(sim.state_hash(), before);
        assert!(trainer_modified(&sim.debug_tools));
        // Repeating the same selection is a no-op, not a second write.
        let repeated = sim
            .trainer_set_ai_difficulty("Computer1", HouseDifficulty::Easy, &rules)
            .unwrap();
        assert_eq!(repeated, HouseDifficulty::Easy);
    }

    #[test]
    fn trainer_ai_difficulty_noop_does_not_mark_the_trainer_modified() {
        use crate::sim::house_state::HouseDifficulty;
        let (mut sim, _owner, computer) = with_computer();
        let rules = crate::rules::ruleset::RuleSet::empty_for_test();
        assert_eq!(sim.houses[&computer].difficulty(), HouseDifficulty::Normal);
        let previous = sim
            .trainer_set_ai_difficulty("Computer1", HouseDifficulty::Normal, rules)
            .unwrap();
        assert_eq!(previous, HouseDifficulty::Normal);
        assert!(!trainer_modified(&sim.debug_tools));
    }

    #[test]
    fn trainer_ai_difficulty_refuses_humans_and_unknown_houses() {
        use crate::sim::house_state::HouseDifficulty;
        let (mut sim, _owner, _computer) = with_computer();
        let rules = crate::rules::ruleset::RuleSet::empty_for_test();
        assert_eq!(
            sim.trainer_set_ai_difficulty("Allies", HouseDifficulty::Easy, rules),
            Err(DebugToolsError::NotAiHouse)
        );
        assert_eq!(
            sim.trainer_set_ai_difficulty("Nobody", HouseDifficulty::Easy, rules),
            Err(DebugToolsError::UnknownHouse)
        );
    }

    #[test]
    fn trainer_ai_difficulty_refuses_passive_and_defeated_houses() {
        use crate::sim::house_state::HouseDifficulty;
        let (mut sim, _owner, computer) = with_computer();
        let rules = crate::rules::ruleset::RuleSet::empty_for_test();
        sim.houses
            .get_mut(&computer)
            .unwrap()
            .set_multiplay_passive_for_test(true);
        assert_eq!(
            sim.trainer_set_ai_difficulty("Computer1", HouseDifficulty::Easy, rules),
            Err(DebugToolsError::NotAiHouse),
            "a passive house is not an AI the trainer may retune"
        );
        sim.houses
            .get_mut(&computer)
            .unwrap()
            .set_multiplay_passive_for_test(false);
        sim.houses
            .get_mut(&computer)
            .unwrap()
            .set_is_defeated_for_test(true);
        assert_eq!(
            sim.trainer_ai_difficulty("Computer1"),
            Err(DebugToolsError::NotAiHouse)
        );
        assert_eq!(
            sim.trainer_set_ai_difficulty("Computer1", HouseDifficulty::Easy, rules),
            Err(DebugToolsError::NotAiHouse)
        );
    }

    #[test]
    fn trainer_ai_difficulty_needs_an_admitted_offline_session() {
        use crate::sim::house_state::HouseDifficulty;
        let (mut sim, _owner) = simulation();
        let computer = sim.interner.intern("Computer1");
        sim.houses
            .register(HouseState::new(computer, 1, None, false, 0, 10));
        let rules = crate::rules::ruleset::RuleSet::empty_for_test();
        assert_eq!(
            sim.trainer_set_ai_difficulty("Computer1", HouseDifficulty::Easy, rules),
            Err(DebugToolsError::Unavailable)
        );
    }

    #[test]
    fn auto_repair_heals_a_damaged_structure_each_tick() {
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[BuildingTypes]\n0=GAPOWR\n[GAPOWR]\nStrength=1000\n",
            ))
            .unwrap();
        let (mut sim, owner, _computer) = with_computer();
        let own = sim
            .spawn_object("GAPOWR", "Allies", 4, 4, 0, &rules)
            .unwrap();
        let enemy = sim
            .spawn_object("GAPOWR", "Computer1", 8, 8, 0, &rules)
            .unwrap();
        let credits = sim.houses[&owner].economy().credits();
        let damage = |sim: &mut Simulation, id: u64, health: i32| {
            let (_, mut hot) = sim.substrate.entities.hot_slot_mut_for_test(id).unwrap();
            hot.health_mut().set(health);
        };
        for id in [own, enemy] {
            damage(&mut sim, id, 500);
        }
        let health =
            |sim: &Simulation, id: u64| sim.substrate.entities.health(id).unwrap().current();
        // Begin at ConditionYellow with damage art, reserved damage and a
        // paid wrench that would charge on frame zero.
        sim.refresh_building_damage_state(own, &rules);
        assert!(
            sim.entities()
                .get(own)
                .unwrap()
                .building_art
                .damage_state_active()
        );
        sim.substrate
            .entities
            .estimated_health_mut(own)
            .unwrap()
            .reset(475);
        sim.substrate
            .entities
            .get_mut(own)
            .unwrap()
            .building
            .repairing
            .start();
        let repair = CheatFlags {
            auto_repair: true,
            ..Default::default()
        };
        sim.set_cheat_flags(repair).unwrap();
        assert!(sim.trainer_modified());
        assert_eq!(sim.trainer_auto_repair_owner(), Some(owner));
        // The immediate apply after a flag change is not a tick.
        sim.apply_debug_tools(&rules);
        assert_eq!((health(&sim, own), health(&sim, enemy)), (500, 500));
        sim.apply_debug_tools_tick(&rules, &mut crate::sim::world::FrameEffects::default());
        assert_eq!((health(&sim, own), health(&sim, enemy)), (510, 500));
        let (building, hot) = sim.substrate.entities.get_with_hot(own).unwrap();
        assert!(!building.building_art.damage_state_active());
        assert!(!building.building.repairing.is_on());
        assert_eq!(hot.estimated_health().get(), 485);
        sim.update_repair_and_power(
            &rules,
            own,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(health(&sim, own), 510);
        for _ in 0..60 {
            sim.apply_debug_tools_tick(&rules, &mut crate::sim::world::FrameEffects::default());
        }
        assert_eq!((health(&sim, own), health(&sim, enemy)), (1000, 500));
        assert_eq!(
            sim.substrate.entities.estimated_health(own).unwrap().get(),
            1000
        );
        assert_eq!(sim.houses[&owner].economy().credits(), credits);
        // A destroyed building cannot be revived by the trainer.
        damage(&mut sim, own, 0);
        sim.apply_debug_tools_tick(&rules, &mut crate::sim::world::FrameEffects::default());
        assert_eq!(health(&sim, own), 0);
        // Switching the repair off stops the tick heal.
        sim.set_cheat_flags(CheatFlags::default()).unwrap();
        assert_eq!(sim.trainer_auto_repair_owner(), None);
        damage(&mut sim, own, 900);
        sim.apply_debug_tools_tick(&rules, &mut crate::sim::world::FrameEffects::default());
        assert_eq!(health(&sim, own), 900);
        // Changing session context revokes a previously enabled repair.
        for context in [DebugSessionContext::Network, DebugSessionContext::Replay] {
            sim.set_debug_session_context(DebugSessionContext::Offline);
            sim.set_cheat_flags(repair).unwrap();
            sim.set_debug_session_context(context);
            assert!(!sim.cheat_flags().auto_repair);
            assert_eq!(
                sim.set_cheat_flags(repair),
                Err(DebugToolsError::Unavailable)
            );
            sim.apply_debug_tools_tick(&rules, &mut crate::sim::world::FrameEffects::default());
            assert_eq!(health(&sim, own), 900);
        }
    }

    #[test]
    fn auto_repair_prevents_an_iq_rule_from_restarting_paid_repairs() {
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[General]\nRepairStep=8\nRepairPercent=15%\nRepairRate=.016\n\
                 [IQ]\nRepairSell=0\n[AI]\nCreditReserve=0\n\
                 [BuildingTypes]\n0=GAPOWR\n[GAPOWR]\nStrength=1000\nCost=800\n\
                 Repairable=yes\nClickRepairable=yes\n",
            ))
            .unwrap();
        let (mut sim, owner) = offline();
        let kind = sim.interner.intern("GAPOWR");
        let (mut building, hot) = GameEntity::new_at_frame_zero_for_test(
            1,
            4,
            4,
            0,
            0,
            owner,
            crate::sim::combat::Health::new(500),
            kind,
            crate::map::entities::EntityCategory::Structure,
            0,
            5,
            false,
        );
        building
            .seldom
            .ai_sell_repair
            .set_ai_repairable_for_test(true);
        sim.substrate.entities.insert_pair((building, hot));
        let paid_step = |sim: &mut Simulation| {
            sim.update_repair_and_power(
                &rules,
                1,
                None,
                &mut crate::sim::world::FrameEffects::default(),
            );
        };
        let credits = sim.houses[&owner].economy().credits();
        sim.set_cheat_flags(CheatFlags {
            auto_repair: true,
            ..Default::default()
        })
        .unwrap();
        sim.apply_debug_tools_tick(&rules, &mut crate::sim::world::FrameEffects::default());
        paid_step(&mut sim);
        assert_eq!(sim.substrate.entities.health(1).unwrap().current(), 510);
        assert_eq!(sim.houses[&owner].economy().credits(), credits);
        // The same rule starts a paid repair again once the trainer is off.
        sim.set_cheat_flags(CheatFlags::default()).unwrap();
        paid_step(&mut sim);
        assert_eq!(sim.substrate.entities.health(1).unwrap().current(), 518);
        assert!(sim.houses[&owner].economy().credits() < credits);
    }

    #[test]
    fn infinite_ore_counts_as_a_trainer_write() {
        let mut flags = CheatFlags::default();
        assert!(!flags.active());
        flags.infinite_ore = true;
        assert!(flags.active());
    }

    #[test]
    fn ai_income_scales_only_computer_deposits() {
        let (mut sim, owner, computer) = with_computer();
        sim.set_cheat_flags(CheatFlags {
            ai_income_pct: Some(150),
            ..Default::default()
        })
        .unwrap();
        let scale = |sim: &Simulation, who| {
            scaled_ai_deposit_bales(10, who, &sim.debug_tools, &sim.session, &sim.houses)
        };
        assert_eq!(scale(&sim, computer), 15);
        assert_eq!(scale(&sim, owner), 10);
        // A passive house is not a computer the trainer may retune.
        let passive = sim.interner.intern("Computer2");
        sim.houses
            .register(HouseState::new(passive, 1, None, false, 0, 10));
        sim.houses
            .get_mut(&passive)
            .unwrap()
            .set_multiplay_passive_for_test(true);
        assert_eq!(scale(&sim, passive), 10);
        // The percent clamps into the trainer range before it scales.
        sim.set_cheat_flags(CheatFlags {
            ai_income_pct: Some(9_999),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(scale(&sim, computer), 40);
        // Small loads round half up and still pay at least one bale.
        let scaled = |sim: &Simulation, bales| {
            scaled_ai_deposit_bales(bales, computer, &sim.debug_tools, &sim.session, &sim.houses)
        };
        sim.set_cheat_flags(CheatFlags {
            ai_income_pct: Some(25),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(scaled(&sim, 1), 1);
        assert_eq!(scaled(&sim, 3), 1);
        assert_eq!(scaled(&sim, 10), 3);
        assert_eq!(scaled(&sim, 40), 10);
        // Zero and 100 both mean retail, and an unset percent keeps the payment.
        for percent in [Some(0), Some(100), None] {
            sim.set_cheat_flags(CheatFlags {
                ai_income_pct: percent,
                ..Default::default()
            })
            .unwrap();
            assert_eq!(sim.cheat_flags().ai_income_pct, None);
            assert_eq!(scale(&sim, computer), 10);
        }
    }
}
