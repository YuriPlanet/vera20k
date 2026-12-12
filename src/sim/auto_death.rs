//! Phobos `AutoDeath`: `TechnoExt::CheckDeathConditions`
//! (`Ext/Techno/Body.Update.cpp:138-255`) and `TechnoExt::KillSelf`'s `Kill`
//! behavior (`:809-821`).
//!
//! ## Scope
//!
//! Ported arms, in native order: `ShouldBeDead` (`:159-163`),
//! `AutoDeath.Behavior=kill` with `OnAmmoDepletion` (`:166`), `AfterDelay`
//! (`:173-184`), `PlayerPowerState` (`:210-221`), `PlayerMoney.Max/Min`
//! (`:223-234`), `TechnosDontExist` (`:236-245`) and `TechnosExist`
//! (`:247-255`). `OnOwnerChange.*` sets the flag at the owner-change hook.
//!
//! The `Vanish`/`Sell` behaviors dispatch from the same triggers through
//! [`self_death`] (`KillSelf` `:771-807`). What a death does to objects and
//! owners this module does not hold it leaves for the world caller as notes
//! ([`CallFollowUp`]), in native order.
//!
//! A limboed object is reached by the scenario-level `AutoDeathObjects`
//! collection instead of the live object walk (`Ext/Scenario/Body.cpp:101-134`,
//! `293-301`): Ares' initial-payload admissions register it once
//! (`Misc/Hooks.Ares.cpp:31-57`) and the collection sweeps it every frame, with
//! `AllowLimboed` as the only way out. `KillSelf`'s limbo arm (`:721-766`) then
//! registers the kill, uninits, and settles the transport it was riding.
//!
//! This module owns that collection ([`AutoDeathObjects`]) and each object's
//! `ShouldBeDead` flag ([`ShouldBeDead`]).
//!
//! Never depends on render/ui/audio/net (sim invariant #1).

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::phobos_auto_death::{AutoDeathBehavior, AutoDeathPowerStatus};
use crate::rules::phobos_shields::AffectedHouse;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::KillSource;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::power_system::PowerStates;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::timer::PAUSED_START_FRAME;
use crate::sim::world::{
    CallFollowUp, CallFollowUps, FrameChannel, FrameEffects, ObjectSubstrate, SimSoundEvent,
    Simulation, Teardown, UninitContext,
};

/// Phobos `ScenarioExt::AutoDeathObjects`: the Technos the limbo sweep
/// ([`Simulation::update_auto_death_objects_in_limbo`]) visits, in
/// first-registration order. Ares' initial-payload admissions
/// ([`register_auto_death`]) and a first placement add a type with
/// `AutoDeath.Behavior=`; UnInit and a type change that drops the key remove
/// one. Saved and hashed as the bare list.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct AutoDeathObjects {
    ids: Vec<u64>,
}

impl AutoDeathObjects {
    /// The registered Technos, in first-registration order.
    pub(crate) fn ids(&self) -> &[u64] {
        &self.ids
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// `ScenarioExt::ExtData::RegisterAutoDeath`'s store
    /// (`Ext/Scenario/Body.cpp:123-134`): `id` joins the end of the list
    /// unless it is already listed. The caller has checked the type's
    /// `AutoDeath.Behavior=`.
    pub(crate) fn register(&mut self, id: u64) {
        if !self.ids.contains(&id) {
            self.ids.push(id);
        }
    }

    /// The erase `TechnoExt::~TechnoExt` performs, which
    /// `FootExt::UpdateTypeData` repeats for a type change that drops
    /// `AutoDeath.Behavior=` (`Ext/Foot/Body.cpp:227-232`).
    pub(crate) fn remove(&mut self, id: u64) {
        self.ids.retain(|&listed| listed != id);
    }

    /// The sweep's copy of the list: the sweep visits these while the list
    /// stays empty.
    fn take_for_sweep(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.ids)
    }

    /// The sweep's end: the visited Technos still alive, in their order,
    /// replace the list.
    fn finish_sweep(&mut self, survivors: Vec<u64>) {
        self.ids = survivors;
    }
}

/// Phobos `TechnoExt::ShouldBeDead` (`Ext/Techno/Body.h`): the verdict the
/// owner-change hook stores ([`check_auto_death_owner_change`]) and
/// [`check_auto_death`] kills on before every other trigger
/// (`Ext/Techno/Body.Update.cpp:159-163`). Saved and hashed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct ShouldBeDead {
    set: bool,
}

impl ShouldBeDead {
    /// Whether the next death check kills the object.
    pub(crate) const fn is_set(self) -> bool {
        self.set
    }

    /// The AutoDeath owner-change block's store
    /// (`TechnoClass_Captured_UpdateTracking @ 0x7015C9`,
    /// `Ext/House/Hooks.cpp:231-259`): its direction arms raise the flag, and
    /// its revert and transporter arms lower it again.
    fn record_owner_change(&mut self, dies: bool) {
        self.set = dies;
    }
}

/// Phobos `FootExt::IsOwnerChangeFromRevertOnExit` (`Ext/Foot/Body.h:27`):
/// held only across the owner change a transport exit's revert makes
/// (`Ext/Techno/Hooks.Transport.cpp:115-117`), which the AutoDeath
/// owner-change hook reads (`Ext/House/Hooks.cpp:225`). RESIDUAL: VERA has no
/// `Passengers.SyncOwner` revert-on-exit caller, so nothing holds it and it
/// reads clear.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct RevertOnExitLatch {
    held: bool,
}

impl RevertOnExitLatch {
    /// Whether the owner change under way is an exit revert's.
    pub(crate) const fn is_held(self) -> bool {
        self.held
    }

    /// A fixture for the two consumers of the transport-exit revert.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) const fn held_for_test() -> Self {
        Self { held: true }
    }
}

impl Simulation {
    /// [`check_auto_death`] over this world's owners. Its caller applies what
    /// the visit's death leaves ([`CallFollowUp`]) right after.
    pub(crate) fn check_auto_death(&mut self, id: u64, rules: &RuleSet) -> bool {
        check_auto_death(
            &mut self.substrate,
            &mut self.interner,
            &self.session,
            &mut self.houses,
            &self.house_alliances,
            &mut self.power_states,
            &self.map.resolved_terrain,
            &mut self.sound_events,
            &mut self.scenario_rng,
            rules,
            id,
        )
    }

    /// `ScenarioExt::ExtData::UpdateAutoDeathObjectsInLimbo`
    /// (`Ext/Scenario/Body.cpp:101-110`, `DEFINE_HOOK(0x55B4E1,
    /// LogicClass_Update_BeforeAll, 0x5)` at `:293-301`): visit each registered
    /// Techno that is not in the live Logic vector but is still alive, with
    /// `isInLimbo = true`. The collection is copied first because a visit may
    /// uninit the object; dead or erased entries are dropped at the end, which
    /// native reaches through the same erase that removes it from the vector.
    /// Each visit's death is applied before the next visit.
    pub(crate) fn update_auto_death_objects_in_limbo(
        &mut self,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        if self.auto_death_objects.is_empty() {
            return;
        }
        let pending = self.auto_death_objects.take_for_sweep();
        for &id in &pending {
            // `!IsInLogic && IsAlive`: `Object+0x98` is the object's own
            // membership byte, which `ObjectClass::Conceal`
            // (`sim::world::lifecycle`) clears, and the visit itself may kill
            // the object.
            let visitable = self
                .substrate
                .entities
                .get_with_status(id)
                .is_some_and(|(entity, status)| {
                    status.is_object_alive() && !entity.seldom.in_logic_vector.is_member()
                });
            if visitable {
                self.check_auto_death(id, rules);
                self.apply_call_follow_ups(rules, effects);
            }
        }
        let mut survivors = pending;
        survivors.retain(|id| self.substrate.entities.is_object_alive(*id));
        self.auto_death_objects.finish_sweep(survivors);
    }
}

/// `TechnoExt::CheckDeathConditions`, called from
/// `TechnoExt::OnEarlyUpdate` (`Ext/Techno/Body.Update.cpp:26`) after
/// `ApplyMindControlRangeLimit` and before `:29` `ApplyInterceptor`.
///
/// Native's `if (CheckDeathConditions()) return;` aborts `OnEarlyUpdate`, so
/// the `ApplyInterceptor` on the next line never scans on a visit that just
/// killed its object. Every arm that answers true (`:161`, `:168`, `:181`,
/// `:218`, `:231`, `:241`, `:252` in `:138-259`) called `KillSelf`, so the
/// skip only covers an object that is already gone, or the Building `Sell`
/// arm whose `Selling` mission `ApplyInterceptor`'s own `:60-61` guard
/// refuses anyway. Native likewise keeps running the rest of
/// `TechnoClass_AI` on the object `ReceiveDamage` already erased, and
/// VERA's later steps carry the same "entity gone" guards. The return value
/// is that gate: `world/techno_ai.rs` skips `apply_interceptor` when it is
/// true, and the limbo sweep (`Ext/Scenario/Body.cpp:101-110`) never runs
/// the interceptor at all.
///
/// `KillSelf` ([`self_death`]) leaves what it does to objects and owners
/// this one does not hold for the world caller ([`CallFollowUp`]), in
/// native order; the caller applies them right after this returns, before
/// anything else, which is where native's call ends.
pub(crate) fn check_auto_death(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    session: &ScenarioSession,
    houses: &mut Houses,
    house_alliances: &HouseAlliances,
    power_states: &mut PowerStates,
    terrain: &Option<ResolvedTerrainGrid>,
    sounds: &mut FrameChannel<SimSoundEvent>,
    rng: &mut SimRng,
    rules: &RuleSet,
    id: u64,
) -> bool {
    let Some((behavior, in_limbo)) = auto_death_verdict(
        &mut substrate.entities,
        interner,
        session,
        houses,
        house_alliances,
        power_states,
        rules,
        id,
    ) else {
        return false;
    };
    self_death(
        substrate,
        interner,
        session,
        houses,
        power_states,
        terrain.as_ref(),
        sounds,
        rng,
        rules,
        id,
        behavior,
        in_limbo,
    )
}

/// `CheckDeathConditions`' triggers (`:138-255`), in native order: the
/// `AutoDeath.Behavior=` and limbo state of the `KillSelf` the first trigger
/// that fires calls, or `None` when the object survives the visit. The timed
/// arm starts its clock on its first visit.
fn auto_death_verdict(
    entities: &mut EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    house_alliances: &HouseAlliances,
    power_states: &PowerStates,
    rules: &RuleSet,
    id: u64,
) -> Option<(AutoDeathBehavior, bool)> {
    // Only the scalar keys are copied: the type's presence lists are read
    // later, under a borrow that ends before any mutation.
    let (
        behavior,
        allow_limboed,
        in_limbo,
        after_delay,
        on_ammo_depletion,
        power_state,
        money_max,
        money_min,
        should_be_dead,
    ) = {
        let (entity, status) = entities.get_with_status(id)?;
        let object = interner.object_type(entity.type_ref(), rules)?;
        let settings = object.phobos_auto_death();
        (
            settings.behavior,
            settings
                .allow_limboed
                .unwrap_or(rules.combat_damage.auto_death_allow_limboed),
            status.in_limbo(),
            settings.after_delay,
            settings.on_ammo_depletion,
            settings.player_power_state,
            settings.player_money_max,
            settings.player_money_min,
            entity.seldom.should_be_dead.is_set(),
        )
    };
    // `:142-143`: the type key is tested before the limbo gate.
    let behavior = behavior?;
    // `:147-153`: a limboed object is reached by the scenario-level
    // `AutoDeathObjects` sweep, and survives the visit unless this type (or
    // the `[CombatDamage]` global, which constructs `yes`) allows it.
    if in_limbo && !allow_limboed {
        return None;
    }
    let death = Some((behavior, in_limbo));
    // `:159-163`: a flag another hook set kills the object on this visit.
    if should_be_dead {
        return death;
    }
    // `:165-170`: a type with an `Ammo=` capacity dies at zero or below.
    if on_ammo_depletion {
        let (capacity, current) = {
            let entity = entities.get(id)?;
            (
                interner
                    .object_type(entity.type_ref(), rules)
                    .map_or(0, |object| object.ammo),
                entity.ammo().map_or(0, |ammo| ammo.current()),
            )
        };
        if capacity > 0 && current <= 0 {
            return death;
        }
    }
    // `:172-184`: the timed arm. Phobos tests `HasStarted()` before
    // `Completed()`, which matters because an unstarted `CDTimerClass`
    // reads as already completed.
    if after_delay > 0 {
        let frame = session.binary_frame() as i32;
        if auto_death_clock_expires(entities, frame, id, after_delay) {
            return death;
        }
    }
    // `:210-221`: the low-power predicate. Phobos writes
    // `(Full && !isLowPower) || (Low && isLowPower) && !isFirstFrame`; `&&`
    // binds tighter than `||`, so the first-frame guard applies to the
    // `Low` arm only and a `Full` type dies on frame 0 too. Reproduced as
    // written rather than as it reads.
    if power_state != AutoDeathPowerStatus::None {
        let low_power = power_states
            .as_map()
            .get(
                &entities
                    .get(id)
                    .map_or(InternedId::default(), |entity| entity.owner()),
            )
            .is_some_and(crate::sim::power_system::PowerState::is_low_power);
        let first_frame = session.binary_frame() == 0;
        let dies = (power_state == AutoDeathPowerStatus::Full && !low_power)
            || (power_state == AutoDeathPowerStatus::Low && low_power && !first_frame);
        if dies {
            return death;
        }
    }
    // `:223-234`: `-1` on either bound means that bound is open.
    if money_max != -1 || money_min != -1 {
        let owner = entities.get(id).map(|entity| entity.owner())?;
        let money = houses
            .get(&owner)
            .map_or(0, |house| house.economy().available_money());
        let (max, min) = (money_max, money_min);
        if (max == -1 || money <= max) && (min == -1 || money >= min) {
            return death;
        }
    }
    let owner = entities.get(id).map(|entity| entity.owner())?;
    // `:236-255`: both presence scans, evaluated under one immutable borrow
    // so no type settings are cloned per visit.
    let entity = entities.get(id)?;
    let object = interner.object_type(entity.type_ref(), rules)?;
    let settings = object.phobos_auto_death();
    let dont = auto_death_resolve_technos(interner, &settings.technos_dont_exist, rules);
    let dont_kills = !dont.is_empty()
        && !auto_death_technos_exist(
            interner,
            houses,
            house_alliances,
            &dont,
            settings.technos_dont_exist_houses,
            !settings.technos_dont_exist_any,
            settings.technos_dont_exist_allow_limboed.unwrap_or(
                rules
                    .combat_damage
                    .auto_death_technos_dont_exist_allow_limboed,
            ),
            owner,
        );
    let kill = if dont_kills {
        true
    } else {
        let exist = auto_death_resolve_technos(interner, &settings.technos_exist, rules);
        !exist.is_empty()
            && auto_death_technos_exist(
                interner,
                houses,
                house_alliances,
                &exist,
                settings.technos_exist_houses,
                settings.technos_exist_any,
                settings
                    .technos_exist_allow_limboed
                    .unwrap_or(rules.combat_damage.auto_death_technos_exist_allow_limboed),
                owner,
            )
    };
    if kill { death } else { None }
}

/// `TechnoExt::KillSelf`'s dispatch (`Ext/Techno/Body.Update.cpp:719-823`)
/// on the type's `AutoDeath.Behavior`. Every trigger calls it and reports
/// the visit as handled, exactly as `CheckDeathConditions` returns true
/// after any `KillSelf`. A limboed caller ignores the behavior: native
/// tests `isInLimbo` first and returns from that arm (`:721-766`), so
/// `kill`, `vanish` and `sell` all take the same limbo path there.
fn self_death(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    session: &ScenarioSession,
    houses: &mut Houses,
    power_states: &mut PowerStates,
    terrain: Option<&ResolvedTerrainGrid>,
    sounds: &mut FrameChannel<SimSoundEvent>,
    rng: &mut SimRng,
    rules: &RuleSet,
    id: u64,
    behavior: AutoDeathBehavior,
    in_limbo: bool,
) -> bool {
    if in_limbo {
        return kill_self_in_limbo(
            &substrate.entities,
            &mut substrate.call_follow_ups,
            houses,
            power_states,
            id,
        );
    }
    match behavior {
        AutoDeathBehavior::Kill => kill_self(
            &substrate.entities,
            &mut substrate.call_follow_ups,
            interner,
            rules,
            id,
        ),
        AutoDeathBehavior::Vanish => vanish_self(
            &substrate.entities,
            &mut substrate.call_follow_ups,
            interner,
            terrain,
            rng,
            rules,
            id,
        ),
        AutoDeathBehavior::Sell => sell_self(
            substrate, interner, session, houses, terrain, sounds, rules, id,
        ),
    }
}

/// `TechnoExt::KillSelf`'s `Vanish` arm (`:771-790`): a random
/// `AutoDeath.VanishAnimation` at the object's GetCoords with its owner
/// house, then the bunker unload, `KillPassengers(pThis)` (the object is
/// its own killer), `Stun`, `Limbo`, `RegisterKill(pThis->Owner)` and
/// `UnInit`. The anim's Scenario draw is made here; everything after it is
/// left for the world caller in that order ([`CallFollowUp::SpawnOwnedAnim`],
/// [`CallFollowUp::BunkerRelease`], [`CallFollowUp::KillPassengers`],
/// [`Teardown::Stun`], [`Teardown::Limbo`],
/// [`Teardown::RecordKillAndUnInit`]).
///
/// `:773` is `AnimExt::CreateRandomAnim(pVanishAnimation,
/// pThis->GetCoords(), pThis, nullptr, true)`: five arguments, so `invoker`
/// is true and `ownedObject` keeps its `Ext/Anim/Body.h:122` default
/// `false`. The animation records the dying object as
/// `Invoker`/`InvokerHouse` and its house as owner house but gets no owner
/// object, because `AnimClass::SetOwnerObject @ 0x00424B50` runs only under
/// `if (ownedObject)` (`Ext/Anim/Body.cpp:420-421`). The `None` below is
/// that absent owner object.
fn vanish_self(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &mut StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    rng: &mut SimRng,
    rules: &RuleSet,
    id: u64,
) -> bool {
    let Some((entity, status)) = entities.get_with_status(id) else {
        return true;
    };
    let owner = entity.owner();
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return true;
    };
    let coords =
        crate::sim::movement::ground_pose::object_get_coords(entity, status.on_bridge(), terrain);
    let structure_with_bunker = entity.category()
        == crate::map::entities::EntityCategory::Structure
        && entity.bunker.occupant().is_some();
    if let Some(type_name) = crate::sim::anim_class::pick_random_anim_type(
        interner,
        rng,
        rules,
        &object.phobos_auto_death().vanish_animation,
    ) {
        call_follow_ups.push(CallFollowUp::SpawnOwnedAnim {
            type_name,
            coord: crate::sim::anim_class::AnimWorldCoord {
                x: coords.x,
                y: coords.y,
                z: coords.z,
            },
            owner_house: owner,
            owner_object: None,
            invoker: Some(id),
        });
    }
    if structure_with_bunker {
        // `BuildingClass::UnloadBunker @ 0x004593A0`: the sell/death
        // release, which does not reposition the unit or queue a Move.
        call_follow_ups.push(CallFollowUp::BunkerRelease { building: id });
    }
    crate::sim::world::kill_passengers(call_follow_ups, id, Some(id), UninitContext::new(rules));
    // The rest runs whoever lives, as native's calls do, though a
    // passenger's death can kill the object first.
    call_follow_ups.push(CallFollowUp::Teardown(Teardown::Stun { id }));
    call_follow_ups.push(CallFollowUp::Teardown(Teardown::Limbo { id }));
    call_follow_ups.push(CallFollowUp::Teardown(Teardown::RecordKillAndUnInit {
        id,
        source: KillSource::House(Some(owner)),
    }));
    true
}

/// `TechnoExt::KillSelf`'s `Sell` arm (`:792-807`): a Building with a bound
/// Buildup SHP (`+0x6E9`) takes the Selling mission unless it is already
/// selling (`Queue_Mission(Selling, 0)` then Commence, the owner
/// [`crate::sim::production::begin_selling`]); anything else falls through
/// to the `Kill` arm, as the native developer warning does.
fn sell_self(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    sounds: &mut FrameChannel<SimSoundEvent>,
    rules: &RuleSet,
    id: u64,
) -> bool {
    let sellable = substrate.entities.get(id).is_some_and(|entity| {
        entity.category() == crate::map::entities::EntityCategory::Structure
            && interner
                .object_type(entity.type_ref(), rules)
                .is_some_and(|object| rules.has_buildup(&object.id))
    });
    if sellable {
        let selling = substrate.entities.get(id).is_some_and(|entity| {
            entity.mission.current().known() == Some(crate::sim::mission::MissionType::Selling)
        });
        if !selling {
            crate::sim::production::begin_selling(
                substrate,
                interner,
                sounds,
                houses,
                terrain,
                session.binary_frame(),
                rules,
                id,
                crate::sim::building_construction::BuildingDown::commenced(0, false),
            );
        }
        return true;
    }
    kill_self(
        &substrate.entities,
        &mut substrate.call_follow_ups,
        interner,
        rules,
        id,
    )
}

/// `TechnoExt::KillSelf`'s non-limbo `Kill` arm (`:809-821`):
/// `[CombatDamage] C4Warhead=` with the object's own Health, no attacker,
/// no source house and ignoring defenses, through the shared self-kill
/// owner, which leaves the hit for the world caller
/// ([`CallFollowUp::Damage`]). arg6 is `false`, unlike the locomotor
/// self-destruct's `true`.
fn kill_self(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &mut StringInterner,
    rules: &RuleSet,
    id: u64,
) -> bool {
    // RESIDUAL: Phobos calls Ares `SpawnSurvivors(pThis, nullptr, false,
    // false)` immediately before this hit `:810-816`, because the hit's
    // `ignoreDefenses` makes the death path's own survivor release refuse
    // (it marks the transport handled and ejects nobody). VERA's
    // `release_ares_vehicle_survivors` assumes the damage path has already
    // lifted the unit (`foot_mark_remove`), so calling it from here places
    // no survivor; trigger: `AutoDeath.Behavior=kill` on a `Crewed=` or
    // driver Unit/Aircraft in an Ares build; effect: the crew is lost where
    // native ejects it. Reproducing it needs the survivor owner taught the
    // pre-damage context, which is its own chain.
    crate::sim::world::receive_own_health_c4(entities, call_follow_ups, interner, id, rules);
    true
}

/// `TechnoExt::KillSelf`'s limbo arm (`Ext/Techno/Body.Update.cpp:721-766`),
/// in native order. A limboed object plays nothing, is never stunned, limboed
/// again or sold: the arm registers the kill under its own house, uninits,
/// and settles the transport it was riding. Reached from
/// [`Simulation::update_auto_death_objects_in_limbo`] and from any ordinary
/// visit that `AutoDeath.AllowLimboed` lets through. The parasite's exit, the
/// kill with its UnInit and the gunner hand-off are left for the world caller
/// in that order ([`CallFollowUp::ParasiteExit`],
/// [`Teardown::RecordKillAndUnInit`], [`CallFollowUp::GunnerHandOff`]).
fn kill_self_in_limbo(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    houses: &mut Houses,
    power_states: &mut PowerStates,
    id: u64,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return true;
    };
    let owner = entity.owner();
    let category = entity.category();
    let transport = entity.passenger_role().transporter();
    // `Absorbed` is Techno `+0x439` (`set_infantry_absorber_entry`).
    let absorbed = entity.house_tracking_latches().is_absorbed();
    let type_ref = entity.type_ref();
    let counts_tracking = entity.tracking_facts().counts_toward_limbo_tracking();
    // `:723-728`: a parasite leaves its victim first, so the delete cannot
    // strand the host linked to a gone rider. `ExitUnit 0x0062A4A0`. The
    // books below run before the exit is applied: the limbo-tracking one is
    // a Building's, which takes no exit, and the power one only marks the
    // House for its next assessment, which the exit does not read.
    if category != crate::map::entities::EntityCategory::Structure {
        call_follow_ups.push(CallFollowUp::ParasiteExit { owner: id });
    }
    // `:730-737`: a limboed Building is not truly in limbo, so its
    // `AddToLimboTracking` entry leaves here — the same
    // `RemoveFromLimboTracking` owner `sim::superweapon::limbo` uses for a
    // delivered building. A `!Insignificant && !DontScore` type never
    // entered the count in the first place.
    if category == crate::map::entities::EntityCategory::Structure
        && counts_tracking
        && let Some(house) = houses.get_mut(&owner)
    {
        house.remove_limbo_delivered_tracking(category, type_ref);
    }
    // `:739-743`: an absorbed passenger's `ExtraPower=` leaves with it, so
    // the absorber's owner reassesses power (House `+0x5778`). An absorbed
    // Infantry carries no Cargo link (the absorber pulls it out of the
    // hold and counts it through house tracking), so the relation answers
    // only the object's own house in that case; a regular occupant dirties
    // its transport's owner.
    if absorbed {
        let power_owner = transport
            .and_then(|transport| {
                entities
                    .get(transport)
                    .map(crate::sim::game_entity::GameEntity::owner)
            })
            .unwrap_or(owner);
        Simulation::invalidate_house_power(houses, power_states, power_owner, false);
    }
    // `:745-746`: `RegisterKill(pThis->Owner)` then `UnInit`. The owner is
    // the source house, not an attacking Techno. UnInit drops the object
    // from its transport's cargo (`ObjectClass::Detach_All`) and kills its
    // own passengers, so the gunner hand-off after it reads the remaining
    // cargo.
    call_follow_ups.push(CallFollowUp::Teardown(Teardown::RecordKillAndUnInit {
        id,
        source: KillSource::House(Some(owner)),
    }));
    // `:749-763`: a `Gunner=` transport empties its gunner slot and hands it
    // to the last remaining passenger — native walks the cargo list to its
    // tail, unlike `Detonate.cpp`'s head. Both calls are the existing
    // owners (`UnitClass` `+0x4D4`/`+0x4D8`), which keep their own
    // Unit-only and `Gunner=` guards. Native reads `Gunner=` after the
    // UnInit, so the note's guards read it as it applies: the recorded kill
    // raises the module FatalDamage event, whose trigger can convert the
    // transport first.
    if let Some(transport) = transport
        && entities.get(transport).is_some_and(|entity| {
            entity.category() != crate::map::entities::EntityCategory::Structure
        })
    {
        call_follow_ups.push(CallFollowUp::GunnerHandOff {
            transport,
            removed: None,
        });
    }
    true
}

/// `ScenarioExt::ExtData::RegisterAutoDeath` (`Ext/Scenario/Body.cpp:123-134`):
/// add the Techno to `AutoDeathObjects` when its type sets
/// `AutoDeath.Behavior=` and it is not already listed, in first-registration
/// order. Native reaches this only from the three Ares initial-payload
/// admissions (`Misc/Hooks.Ares.cpp:31-57`); ordinary boarding, a Chrono
/// limbo and a sell/repair limbo never register.
pub(crate) fn register_auto_death(
    objects: &mut AutoDeathObjects,
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    id: u64,
) {
    let keyed = entities
        .get(id)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
        .is_some_and(|object| object.phobos_auto_death().behavior.is_some());
    if keyed {
        objects.register(id);
    }
}

/// `TechnoClass_Captured_UpdateTracking @ 0x7015C9`'s AutoDeath block
/// (`Ext/House/Hooks.cpp:231-259`), run before that hook's tracking work.
/// Sets `ShouldBeDead` from the owner-change direction keys. The
/// `IgnoreRevertOnExit` arm (`:236-239`) and the transporter gate's
/// revert term (`:253-258`) read the `FootExt::
/// IsOwnerChangeFromRevertOnExit` latch the exit revert holds
/// (`Ext/Techno/Hooks.Transport.cpp:115-117`), which [`RevertOnExitLatch`]
/// keeps clear.
///
/// RESIDUAL: nothing in VERA writes the latch (`Passengers.SyncOwner_RevertOnExit`
/// has no producer), so both this function and the AttachEffect discard
/// hook see `false` in a stock match.
pub(crate) fn check_auto_death_owner_change(
    entities: &mut EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    rules: &RuleSet,
    id: u64,
    new_owner: InternedId,
) {
    let (
        master,
        to_computer,
        to_human,
        ignore_revert_key,
        allow_limboed,
        old_owner,
        has_transporter,
        revert_latch,
    ) = {
        let Some(entity) = entities.get(id) else {
            return;
        };
        let Some(object) = interner.object_type(entity.type_ref(), rules) else {
            return;
        };
        let settings = object.phobos_auto_death();
        if settings.behavior.is_none() {
            return;
        }
        (
            settings.on_owner_change,
            settings.on_owner_change_human_to_computer,
            settings.on_owner_change_computer_to_human,
            settings.on_owner_change_ignore_revert_on_exit,
            settings.allow_limboed,
            entity.owner(),
            entity.passenger_role().transporter().is_some(),
            entity.seldom.phobos_revert_on_exit_latch.is_held(),
        )
    };
    // `HouseClass::IsControlledByHuman`, the same mode-aware predicate the
    // AttachEffect owner-change hook reads.
    let policy = session.rule_policy();
    let old_human = houses
        .get(&old_owner)
        .is_some_and(|house| house.is_controlled_by_human(policy));
    let new_human = houses
        .get(&new_owner)
        .is_some_and(|house| house.is_controlled_by_human(policy));
    let to_computer = to_computer.unwrap_or(master);
    let to_human = to_human.unwrap_or(master);
    let mut should = false;
    if to_computer && to_human {
        should = true;
    } else if to_computer || to_human {
        if old_human != new_human && ((old_human && to_computer) || (!old_human && to_human)) {
            should = true;
        }
    }
    // Native `:236-239`: with `AutoDeath.OnOwnerChange.IgnoreRevertOnExit`
    // and the revert latch set, the arm assigns `ShouldBeDead = false`
    // and the direction arms do not run. Native `:253-258` then clears
    // `ShouldBeDead` on a transported object unless `AllowLimboed`
    // (default `yes`) or the latch is set.
    let already = entities
        .get(id)
        .is_some_and(|entity| entity.seldom.should_be_dead.is_set());
    let ignore_revert = revert_latch
        && ignore_revert_key.unwrap_or(
            rules
                .combat_damage
                .auto_death_on_owner_change_ignore_revert_on_exit,
        );
    let mut value = if ignore_revert {
        false
    } else {
        already || should
    };
    if value
        && has_transporter
        && !revert_latch
        && !allow_limboed.unwrap_or(rules.combat_damage.auto_death_allow_limboed)
    {
        value = false;
    }
    if value != already
        && let Some(entity) = entities.get_mut(id)
    {
        entity.seldom.should_be_dead.record_owner_change(value);
    }
}

/// The native list is a `ValueableVector<TechnoTypeClass*>`: unknown tokens
/// never reach it (`Utilities/TemplateDef.h:1727-1742`), so a typo leaves
/// the arm's emptiness guard in charge rather than changing the decision.
/// Tokens arrive untrimmed, as `strtok(",")` yields them.
fn auto_death_resolve_technos(
    interner: &StringInterner,
    list: &[String],
    rules: &RuleSet,
) -> Vec<(Option<InternedId>, crate::map::entities::EntityCategory)> {
    let mut resolved = Vec::new();
    for name in list {
        // The type registry is the authority, as native's `TechnoTypeClass::Find`
        // is; the interner only knows names this match has already used, so a
        // known type with no instance resolves to `None` and counts zero.
        let Some(object) = rules.object(name) else {
            continue;
        };
        let category = match object.category {
            crate::rules::object_type::ObjectCategory::Infantry => {
                crate::map::entities::EntityCategory::Infantry
            }
            crate::rules::object_type::ObjectCategory::Vehicle => {
                crate::map::entities::EntityCategory::Unit
            }
            crate::rules::object_type::ObjectCategory::Aircraft => {
                crate::map::entities::EntityCategory::Aircraft
            }
            crate::rules::object_type::ObjectCategory::Building => {
                crate::map::entities::EntityCategory::Structure
            }
        };
        resolved.push((interner.get(name), category));
    }
    resolved
}

/// `Ext/Techno/Body.Update.cpp:188-208`: whether the listed types exist for
/// the selected houses. `any` selects `any_of`; `all_of` otherwise. The
/// non-limbo count is `HouseClass::CountOwnedAndPresent`; VERA reads the
/// on-map `+0x5550` family (`active_count`). RESIDUAL: the wrapper's body
/// was not read instruction-level, and `docs/phobos-harvester-counter.md`
/// records `+0x5500` as the same query, so the counter identity is not
/// proven here. `allow_limbo` adds the distinct limbo count.
fn auto_death_technos_exist(
    interner: &StringInterner,
    houses: &Houses,
    alliances: &HouseAlliances,
    list: &[(Option<InternedId>, crate::map::entities::EntityCategory)],
    affected: AffectedHouse,
    any: bool,
    allow_limbo: bool,
    owner: InternedId,
) -> bool {
    let exist_single =
        |(type_id, category): &(Option<InternedId>, crate::map::entities::EntityCategory)| {
            let (type_id, category) = (*type_id, *category);
            // A known type this match has not interned yet has no instances.
            let Some(type_id) = type_id else {
                return false;
            };
            let count_in = |house: &crate::sim::house_state::HouseState| {
                if allow_limbo {
                    house
                        .tracking()
                        .count_owned_present_and_limboed(category, type_id)
                } else {
                    house.tracking().active_count(category, type_id)
                }
            };
            if affected == AffectedHouse::OWNER {
                return houses.get(&owner).is_some_and(|house| count_in(house) > 0);
            }
            houses.iter().any(|(house_id, house)| {
                crate::sim::combat::can_target_house(
                    affected, owner, *house_id, houses, alliances, interner,
                ) && count_in(house) > 0
            })
        };
    if any {
        list.iter().any(|name| exist_single(name))
    } else {
        list.iter().all(|name| exist_single(name))
    }
}

/// The `AfterDelay` arm's clock at `frame`: start it on the first visit,
/// otherwise whether it has completed. `HasStarted()` is the
/// `PAUSED_START_FRAME` test VERA uses everywhere else for an unstarted
/// `CDTimerClass`.
fn auto_death_clock_expires(
    entities: &mut EntityStore,
    frame: i32,
    id: u64,
    after_delay: i32,
) -> bool {
    let Some(timer) = entities
        .get(id)
        .map(crate::sim::game_entity::GameEntity::auto_death_timer)
    else {
        return false;
    };
    // `:175-183`: start on the first visit, then kill once `Completed()`.
    // Phobos checks `HasStarted()` before `Completed()`, which matters
    // because an unstarted `CDTimerClass` reads as already completed.
    if timer.start_frame() == PAUSED_START_FRAME {
        if let Some(entity) = entities.get_mut(id) {
            entity.auto_death_timer_mut().start(frame, after_delay);
        }
        return false;
    }
    timer.expired(frame)
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "auto_death_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_a_b))]
#[path = "auto_death_limbo_tests.rs"]
mod limbo_tests;
