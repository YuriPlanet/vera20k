//! Combat: what an attacker holds as its target, the shots it fires, the
//! receivers they reach, and what a death leaves behind.
//!
//! - Targets: `attack_target` (the held target and its coordinates),
//!   `combat_targeting`, `greatest_threat`, `threat_range`, `threat_mask` and
//!   `threat_posed` (acquisition), `in_range` and `line_of_fire` (the range
//!   gate), `combat_weapon` (weapon choice), and
//!   `fire_error` and `fire_error_world` (legality).
//! - Firing: `world_fire` (each class's FireAt visit and its commit), `projectile_delivery`
//!   (the shot's BulletType facts and the Bullet's admission), `aim_coord`,
//!   `fire_coord`, `burst`, `rof`, `gattling`, `inviso_scatter`, `laser`,
//!   `electric_bolt` and `parasite`.
//! - Damage: `world_receiver` (the receivers in native order), `receiver_call`
//!   (one `ReceiveDamage` call's ABI and stages), `receiver_health`,
//!   `object_health`, `damage` (the numeric receiver), `combat_aoe` and
//!   `cell_spread` (area damage), `shrapnel`, `base_defense_response`, and
//!   `detonation_anim` (the impact's animation).
//! - Deaths: `techno_death` (the shared death block), `destruction_effects`,
//!   `record_kill` and `veterancy`.
//! - `smudge_dispatch` places the marks impacts and deaths leave, and
//!   `effects` carries all of it to the world.
//!
//! ## Dependency rules
//! - Part of sim/ — depends on sim/components and rules/ (RuleSet).
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

pub mod aim_coord;
mod airburst;
mod ares_warhead_effects;
mod attack_target;
pub(crate) mod base_defense_response;
pub use vera20k_sim_world::sim::combat::burst;
pub use vera20k_sim_world::sim::combat::parasite_state;

pub(crate) use vera20k_sim_world::sim::combat::combat_state::health_in_threshold;
pub(crate) use vera20k_sim_world::sim::combat::combat_state::vehicle_like;

#[cfg(all(test, tests_sim_combat_a_c))]
mod burst_tests;
pub use vera20k_sim_combat_core::sim::combat::cell_spread;
pub mod combat_aoe;
pub(crate) mod combat_targeting;
pub mod damage_text;
pub use vera20k_sim_combat_core::sim::combat::combat_weapon;
pub(crate) mod crit;
#[cfg(all(test, tests_sim_combat_a_c))]
mod crit_tests;
pub(crate) mod damage;
mod damage_incoming;
mod death_plan;
pub mod destruction_effects;
pub(crate) mod detonation_anim;
mod effects;
pub mod electric_bolt;
pub mod fire_coord;
pub mod phobos_multiweapon;
pub use vera20k_sim_combat_core::sim::combat::fire_error;
pub mod fire_error_world;
mod fire_plan;
pub mod gattling;
pub(crate) mod greatest_threat;
pub mod in_range;
pub mod module_projectile;
pub(crate) use vera20k_sim_world::sim::combat::inviso_scatter;
pub mod laser;
pub use vera20k_sim_combat_core::sim::combat::line_of_fire;
#[cfg(all(test, tests_sim_combat_d_z))]
mod multi_weapon_tests;
mod object_health;
pub(crate) mod parallel_bullets;
pub mod parallel_fire;
pub(crate) mod parasite;
pub use parasite::parasite_can_infect;
pub(crate) mod phobos_airburst;
mod projectile_delivery;
pub mod radiation_beam;
pub(crate) mod railgun;
mod receiver_call;
mod receiver_health;
mod record_kill;
pub(crate) use vera20k_sim_world::sim::combat::rof;
mod shrapnel;
pub mod smudge_dispatch;
mod techno_death;
pub use threat_mask::quarry_mask;
use vera20k_sim_combat_core::sim::combat::threat_posed;
pub(crate) use vera20k_sim_combat_core::sim::combat::threat_range;
use vera20k_sim_world::sim::combat::threat_mask;
mod unit_damage_response;
pub use vera20k_sim_combat_core::sim::combat::veterancy;
pub mod world_fire;
pub mod world_receiver;

#[cfg(any(test, feature = "test-support"))] // shared by test groups
pub mod receiver_fixture;

#[cfg(all(test, tests_sim_combat_a_c))]
mod aegis_launch_tests;
#[cfg(all(test, tests_sim_combat_a_c))]
mod airstrike_target_tests;
#[cfg(all(test, tests_sim_combat_a_c))]
mod ares_armor_tests;
#[cfg(all(test, tests_sim_combat_a_c))]
mod ares_cliff_tests;
#[cfg(all(test, tests_sim_combat_a_c))]
mod ares_warhead_combat_tests;
#[cfg(all(test, tests_sim_combat_a_c))]
mod ares_warhead_effects_tests;
#[cfg(all(test, tests_sim_combat_a_c))]
mod bridge_cluster_tests;
#[cfg(all(test, tests_sim_combat_a_c))]
mod bridge_launch_tests;
#[cfg(all(test, tests_sim_combat_a_c))]
mod combat_cloak_damage_tests;
#[cfg(all(test, tests_sim_combat_a_c))]
mod combat_cloak_fire_tests;
#[cfg(all(test, any(tests_sim_combat_a_c, tests_sim_combat_d_z)))]
mod combat_tests;
#[cfg(all(test, tests_sim_combat_a_c))]
mod combat_turret_facing_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod electric_bolt_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod fire_particles_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod fire_plan_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod fireat_launch_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod garrison_oracle_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod homing_shipyard_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod jumpjet_override_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod kratos_warhead_money_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod no_rearm_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod phobos_turret_recoil_tests;
// Phobos `ROF.RandomDelay` (`0x006FD0B5`) redraws the full-rearm jitter, so
// this stock golden only holds without the capability.
#[cfg(all(test, tests_sim_combat_d_z, not(feature = "phobos")))]
mod ifv_fireat_tests;
/// Ordinary launch-height, resolved impact presentation and damage-effect
/// wiring. Bridge Cell+58 launch and +48/+58 impact comparisons use the native
/// oracle cases in `bridge_launch_tests` and `world::projectile_collision`.
#[cfg(all(test, any(tests_sim_combat_d_z, tests_sim_combat_a_c)))]
mod impact_height_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod laser_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod mirage_disguise_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod prone_damage_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod radiation_beam_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod railgun_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod record_kill_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod screen_shake_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod shrapnel_chain_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod ts_web_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod unit_damage_response_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod walk_attack_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod weapon_selection_world_tests;

pub use attack_target::object_distance_to;
pub use attack_target::object_distance_to_point;
pub use attack_target::{TarCom, TargetKind};
pub(crate) use attack_target::{
    resolve_target_coords, resolved_target_coords, target_cell_target_coord, target_present,
    target_projectile_target,
};
pub(crate) use combat_targeting::build_attacker_snapshot;
pub(crate) use detonation_anim::projectile_impact_cell;
pub(crate) use effects::DeathEffects;
pub use effects::{
    AresUnitLost, CombatLightRequest, ExplosionEffect, LocalTacticalView, ScreenShakeUpdate,
    SmudgeSpawnRequest, TiberiumReductionRequest, UnderAttackEvent, UnderAttackLine, UnitLostEvent,
};
pub use in_range::can_fire_at_target;
pub use in_range::{MaplessTarget, can_fire_at_target_in_query, mapless_in_range};
pub use object_health::{Health, health_category};
pub(crate) use projectile_delivery::{FiredBullet, admit_fired_bullet};
pub(crate) use receiver_call::current_armor_multiplier;
pub use receiver_call::{
    BaseDefenseResponseCallSite, EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags,
    receiver_divisors,
};
pub use receiver_call::{DamageWriteback, TerrainDamageEvent};
pub use record_kill::{KillCallback, KillRecord, KillSource};
pub use techno_death::FatalLifecycleStage;
pub(crate) use techno_death::{
    death_announcement_event, death_arm_explodes, death_weapon_detonation, select_death_sound,
};
pub(crate) use threat_posed::live_threat_posed;
pub use threat_range::PhobosTargetType;
/// The threat mask an acquisition callsite pushes into
/// `TechnoClass::Greatest_Threat @ 0x006F8DF0`. Re-exported because the mask
/// is chosen by the mission handlers in `sim/world/`, not inside `combat/`.
pub use threat_range::ScanMission;
pub use threat_range::ThreatOrder;
/// The guard scan range a techno of a type reaches in a given scan mode, for
/// callers outside the crate that plan round it (the commander's spy watch).
pub use threat_range::threat_range_leptons;
pub(crate) use world_fire::estimated_damage_on;

// Shared between combat's children, which reach them through `super::`.
use attack_target::{attack_world_z_leptons, cell_center_coords, target_coords};
use projectile_delivery::{
    ProjectileDelivery, bullet_type, classify_projectile_delivery, projectile_arm_delay,
};
#[cfg(test)]
use receiver_call::apply_building_receive_prelude;
#[cfg(test)]
use receiver_call::resolve_receive_damage;
use receiver_call::{
    BuildingReceivePrelude, ResolvedReceiveDamage, area_near_center_ic_isolation_armed,
    postmortem_duration_for_event, receiver_anger_delta,
};
use shrapnel::emit_projectile_shrapnel;
use techno_death::ConcreteDeathSmudgePlan;

#[cfg(any(test, feature = "test-support"))]
pub use vera20k_sim_world::sim::combat::BerserkState;
#[cfg(any(test, feature = "test-support"))]
pub use attack_target::{
    install_cell_attack_target_for_test, install_entity_attack_target_for_test,
};
#[cfg(any(test, feature = "test-support"))]
use destruction_effects::building_center_smudge_request;
#[cfg(any(test, feature = "test-support"))]
use detonation_anim::impact_z_byte;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use effects::ReceiverStageTrace;
#[cfg(any(test, feature = "test-support"))]
use effects::tiberium_reduction_amount;
#[cfg(any(test, feature = "test-support"))]
use receiver_call::{infantry_prone_raw_damage, near_center_ic_isolation_armed};
#[cfg(any(test, feature = "test-support"))]
pub use receiver_fixture::{
    BaseDefenseResponseTraceEntry, FixtureTrace, commit_area_damage_receivers,
    commit_damage_events, emit_projectile_detonations, handle_entity_deaths, resolve_attacker_fire,
    tick_combat, tick_combat_with_fog, tick_combat_with_fog_and_main_rng,
};
#[cfg(any(test, feature = "test-support"))]
use techno_death::fire_death_weapon_payload;

use std::collections::BTreeSet;

use self::combat_targeting::{AttackerSnapshot, GarrisonSnapshot};
#[cfg(test)]
use self::combat_weapon::WeaponSlot;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::animation_sequence::SequenceSet;
use crate::rules::object_type::ObjectType;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::warhead_type::WarheadType;
use crate::rules::weapon_type::WeaponType;
use crate::sim::bridge_state::BridgeDamageEvent;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::bridge_state::BridgeRuntimeState;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::house_strategy::update_anger_nodes;
use crate::sim::infantry;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::mission::authority::queue_entity_mission_deferred;
use crate::sim::mission::concrete_effects::represented_assign_target;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::ground_pose::object_world_z_leptons;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::overlay_grid::OverlayGrid;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::overlay_grid::WallMutation;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::power_system::PowerState;
use crate::sim::projectile::{
    ProjectileCollisionPolicy, ProjectileCoord, ProjectileDetonation, ProjectileGuidance,
    ProjectilePayload, ProjectileSpawn, ProjectileTarget, ProjectileTrajectory,
    ProjectileVisualState, SpecialDetonationAction, SpecialDetonationFlags,
    SpecialDetonationTarget, TargetExpiryPolicy, projectile_next_cluster_coord,
    projectile_random_shrapnel_cell, projectile_shrapnel_count,
    projectile_special_detonation_action,
};
use crate::sim::rng::SimRng;
use crate::sim::terrain_object::TerrainAreaReceiveResult;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::terrain_object::TerrainAreaState;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::vision::FogState;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::FireOriginSnapshot;
use crate::sim::world::{SimFireEvent, SimSoundEvent, Simulation};
use crate::util::fixed_math::SimFixed;
use crate::util::lepton::LEPTONS_PER_LEVEL;
use crate::util::native_x87::{NativeF32Bits, NativeF64Bits, X87Chop53};

use super::game_entity::GameEntity;
#[cfg(any(test, feature = "test-support"))]
use super::occupancy::OccupancyGrid;
pub(crate) use projectile_delivery::ares_inviso_obstacle;
pub(crate) use projectile_delivery::ares_shrapnel_flak_placement;
pub(crate) use techno_death::building_death_announcement;

pub use crate::sim::movement::turret::UnitFacingUpdate;

/// Call-local arguments of Building Update's two native FireAt sites.
/// This value is delivered immediately; no future-shot queue retains it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildingShot {
    /// Mission_Attack44B6D0, before its Gattling charge44B6EF.
    Mission { weapon: i32, target: TargetKind },
    /// ProcessDelayedFire450492 uses the slot saved at admission. A
    /// successfully launched bullet consumes the master's support bonus.
    Delayed {
        slot: combat_weapon::WeaponSlot,
        target: TargetKind,
    },
}

impl BuildingShot {
    pub(crate) fn target(self) -> TargetKind {
        match self {
            Self::Mission { target, .. } | Self::Delayed { target, .. } => target,
        }
    }
}

/// What the receiver fixture's combat pass (`world_fire::tick_combat`) did:
/// its observations plus one consuming deferred-consequence packet.
#[cfg(any(test, feature = "test-support"))]
pub struct CombatTickResult {
    /// Test adapter observations of actual inline AnimStore construction.
    pub(crate) fixture_anims: Vec<receiver_fixture::ConstructedAnimObservation>,
    /// Test observations of bullets already admitted through production owners.
    pub projectile_spawns: Vec<ProjectileSpawn>,
    pub(crate) consequences: crate::sim::world::damage_consequences::DamageConsequences,
}

/// Transient outputs of one firer's fire visit. The fire body and inline
/// receiver boundary collect through one handle; each host consumes its
/// deliveries after committing per-firer effects.
/// Never stored on `Simulation`, serialized or hashed. Hosts destructure all
/// fields so adding an output requires an explicit delivery decision.
#[derive(Default)]
pub struct CombatEmit {
    /// One receiver-ordered consequence accumulator shared by weapon emission
    /// and fatal damage. Radiation is drained at its earlier ordinary phase.
    pub(crate) effects: DeathEffects,
    /// Native-order ReceiveDamage calls, including raw area records.
    pub(crate) damage_events: Vec<combat_aoe::AreaDamageReceiver>,
    pub(crate) remove_attack: Vec<u64>,
    pub(crate) fire_events: Vec<SimFireEvent>,
    /// (parent_id, target) — a `Spawner=yes` weapon reached its fire point.
    /// gamemd's `Fire_At` hands the target to the parent's `SpawnManager` and
    /// returns NULL, so no bullet, damage or rearm follows.
    pub(crate) spawn_target_updates: Vec<(u64, TargetKind)>,
    /// (drainer_id, victim_id) — a `DrainWeapon=yes` weapon reached its fire
    /// point against a `Drainable=yes` Techno. `TechnoClass::Fire_At @
    /// 0x006FDF5D..0x006FDF9D` hands the pair to `0x0070FD70` (link install,
    /// gated on the drainer's cell holding the victim) and returns NULL: no
    /// bullet, no damage, no rearm.
    pub(crate) drain_links: Vec<(u64, u64)>,
}

/// Outputs produced by one Bullet Logic slot after its detonation receivers
/// have committed, but before the world retires the Bullet object itself.
pub(crate) struct LogicProjectileCommit {
    pub(crate) effects: DeathEffects,
    /// Every receiver the detonations' area damage collected, in order.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) damage_events: Vec<combat_aoe::AreaDamageReceiver>,
    pub(crate) under_attack_events: Vec<UnderAttackEvent>,
}

/// Phobos `EnumFunctions::CanTargetVeterancy` (`EnumFunctions.cpp:18`): the
/// target's rank must be in the mask; `All` short-circuits.
pub(crate) fn affected_veterancy_allows(
    flags: crate::rules::phobos_airburst::AffectedVeterancy,
    rank: crate::sim::combat::veterancy::VeterancyRank,
) -> bool {
    use crate::rules::phobos_airburst::AffectedVeterancy;
    if flags == AffectedVeterancy::ALL {
        return true;
    }
    let bit = match rank {
        crate::sim::combat::veterancy::VeterancyRank::Elite => AffectedVeterancy::ELITE,
        crate::sim::combat::veterancy::VeterancyRank::Veteran => AffectedVeterancy::VETERAN,
        crate::sim::combat::veterancy::VeterancyRank::Rookie => AffectedVeterancy::ROOKIE,
    };
    flags.contains(bit)
}

/// `WarheadTypeExt::IsHealthInThreshold` (`Ext/WarheadType/Body.cpp:59-65`):
/// `HealthCheck` is on only for a non-default `AffectsAbovePercent=`/
/// `AffectsBelowPercent=` pair, and an unset pair leaves every target in.
pub(crate) fn warhead_health_in_threshold(
    warhead: &crate::rules::warhead_type::WarheadType,
    health: Health,
    object: &crate::rules::object_type::ObjectType,
) -> bool {
    !warhead.health_check()
        || health_in_threshold(
            health.current(),
            object.strength,
            warhead.affects_above_percent,
            warhead.affects_below_percent,
        )
}

/// `WarheadTypeExt::IsVeterancyInThreshold` (`Ext/WarheadType/Body.cpp:67-73`).
pub(crate) fn warhead_veterancy_in_threshold(
    warhead: &crate::rules::warhead_type::WarheadType,
    target: &crate::sim::game_entity::GameEntity,
) -> bool {
    !warhead.veterancy_check()
        || affected_veterancy_allows(warhead.affects_veterancy, target.veterancy.rank_kind())
}

/// `WarheadTypeExt::IsInvokerAllowed` (`Ext/WarheadType/Body.cpp:75-94`): with
/// `AffectsInvokerOnly=`, a present invoker must be (or, reversed, must not be)
/// the target; without one the type's `IgnoreInvokerState` or the
/// `[CombatDamage]` fallback decides.
pub(crate) fn warhead_invoker_allows(
    warhead: &crate::rules::warhead_type::WarheadType,
    target: u64,
    invoker: Option<u64>,
    global_ignore_invoker_state: bool,
) -> bool {
    if !warhead.affects_invoker_only {
        return true;
    }
    match invoker {
        Some(invoker) => {
            let is_target = invoker == target;
            if warhead.affects_invoker_only_reverse {
                !is_target
            } else {
                is_target
            }
        }
        None => !warhead
            .affects_invoker_only_ignore_invoker_state
            .unwrap_or(global_ignore_invoker_state),
    }
}

/// `WarheadTypeExt::CanAffectTarget`'s first three gates
/// (`Ext/WarheadType/Body.cpp:37-51`), in native order.
pub(crate) fn warhead_triggers_allow(
    warhead: &crate::rules::warhead_type::WarheadType,
    target: &crate::sim::game_entity::GameEntity,
    target_health: Health,
    object: Option<&crate::rules::object_type::ObjectType>,
    invoker: Option<u64>,
    global_ignore_invoker_state: bool,
) -> bool {
    if warhead.health_check() {
        let Some(object) = object else {
            return false;
        };
        if !warhead_health_in_threshold(warhead, target_health, object) {
            return false;
        }
    }
    warhead_veterancy_in_threshold(warhead, target)
        && warhead_invoker_allows(
            warhead,
            target.stable_id(),
            invoker,
            global_ignore_invoker_state,
        )
}

/// `EnumFunctions::CanTargetHouse` (`EnumFunctions.cpp:5..16`): `All` always
/// matches, the owner takes its bucket, a neutral target its Neutral flag, an
/// ally's, otherwise the enemy's. Presentation's DigitalDisplay visibility
/// asks it with the viewer as the target.
pub fn can_target_house(
    flags: crate::rules::phobos_shields::AffectedHouse,
    source: InternedId,
    target: InternedId,
    houses: &crate::sim::houses::Houses,
    alliances: &HouseAlliances,
    interner: &StringInterner,
) -> bool {
    can_target_house_with_ally(
        flags,
        source,
        target,
        houses,
        alliances.is_allied(interner, source, target),
    )
}

/// [`can_target_house`] with the source-to-target ally answer already known.
pub fn can_target_house_with_ally(
    flags: crate::rules::phobos_shields::AffectedHouse,
    source: InternedId,
    target: InternedId,
    houses: &crate::sim::houses::Houses,
    is_ally: bool,
) -> bool {
    use crate::rules::phobos_shields::AffectedHouse;
    if flags == AffectedHouse::ALL {
        return true;
    }
    if source == target {
        return flags.contains(AffectedHouse::OWNER);
    }
    if houses
        .get(&target)
        .is_some_and(|house| house.multiplay_passive())
        && flags.contains(AffectedHouse::NEUTRAL)
    {
        return true;
    }
    if is_ally {
        flags.contains(AffectedHouse::ALLIES)
    } else {
        flags.contains(AffectedHouse::ENEMIES)
    }
}

/// Read-only estimate of one stock direct-centre area receiver. No RNG,
/// event dispatch, HP mutation or simulation clone. Mirrors native
/// `stock_strike_damage_on_building` (AP022 combat/mod.rs:211): stock
/// non-Ares only, positive damage, live non-limbo Structure, resolved
/// warhead, then the shared `ReceiveDamage` receiver. The caller must
/// establish that the target occupies the actual strike cell and that the
/// warning is legitimately observed. Extension shields/area hooks are not
/// certified; returns `None` for unsupported/mod/unknown input.
pub fn stock_strike_damage_on_building(
    entities: &crate::sim::entity_store::EntityStore,
    interner: &crate::sim::intern::StringInterner,
    houses: &crate::sim::houses::Houses,
    alliances: &HouseAlliances,
    session: &crate::sim::scenario_session::ScenarioSession,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    rules: &crate::rules::ruleset::RuleSet,
    target: u64,
    damage: i32,
    warhead: &str,
) -> Option<i32> {
    if rules.ares() || rules.ares_form() || cfg!(feature = "phobos") || damage <= 0 {
        return None;
    }
    let entity = entities.get(target)?;
    if entity.category() != crate::map::entities::EntityCategory::Structure
        || !entities.is_alive(target)
        || entities.in_limbo(target)
    {
        return None;
    }
    // Stock-only guarantee: never let hidden Wasm module modifiers or Phobos
    // AttachEffect armor stages affect this prediction (the receiver would
    // otherwise fold them into the defence divisors). Unsupported => None.
    if entity.module_terms().is_some() || entity.phobos_armor_multiplier() != 1.0 {
        return None;
    }
    // Stock strike warheads (e.g. Lightning) may never have been used by a
    // fired weapon, so their name is not in the live interner yet. Resolve
    // through a read-only copy that adds the name without changing sim state.
    let cloned;
    let interner = if interner.get(warhead).is_some() {
        interner
    } else {
        cloned = interner.clone_with_extra_for_read(warhead);
        &cloned
    };
    let id = interner.get(warhead)?;
    let event = EntityDamageEvent::area(target, damage, 0, RAD_NO_ATTACKER, None, id);
    let predicted = receiver_call::resolve_receive_damage(
        &event,
        entities,
        rules,
        interner,
        houses,
        alliances,
        session.no_damage(),
        session.tick(),
        terrain,
        None,
    )?;
    Some(if predicted.outcome.apply_object_damage {
        predicted.outcome.hp_delta.max(0)
    } else {
        0
    })
}

/// Preview a single receiver packet without mutating health or firing callbacks.
#[allow(clippy::too_many_arguments)]
pub(crate) fn forecast_packet(
    event: &EntityDamageEvent,
    entities: &EntityStore,
    rules: &crate::rules::ruleset::RuleSet,
    interner: &StringInterner,
    houses: &crate::sim::houses::Houses,
    alliances: &HouseAlliances,
    no_damage: bool,
    tick: u64,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> Option<i32> {
    let hit = receiver_call::resolve_receive_damage(
        event, entities, rules, interner, houses, alliances, no_damage, tick, terrain, None,
    )?.outcome;
    hit.apply_object_damage.then_some(hit.hp_delta)
}
