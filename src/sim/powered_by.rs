//! Ares `PoweredBy=` (#617): a techno works only while its house owns one
//! of the listed buildings online.
//!
//! Installed Ares TechnoClass_Update1004B320 (hook6F9E50) creates the
//! PoweredUnitClass (TechnoExt+1C: LastScan 0, Powered true) of a type whose
//! PoweredBy vector is nonempty and calls Update1006A6F0 before the attached
//! effects; a false result destroys the object through TechnoExt::Destroy
//! (C4Warhead, full health, ignoring defenses). Remove6F6AC9 frees it.
//! Update powers the object down through EnableEMPEffect2 (10062980) and
//! back up through DisableEMPEffect2 (10062650); IsPowered100454F0 reads its
//! Powered flag for the Activate1004CCB0 veto, the operator update and the
//! Unit spark hook736135 (1004CFD0).
//!
//! Ledger: the scan draws no RNG and calls no DetachAll; Deactivate keeps its
//! own Power_Off draws and ResetOrdersToGuard timer writes, and the queued
//! Sleep/Hunt/Enter/Harmless missions go through the shared QueueMission
//! owner. Timers: LastScan only.
//!
//! Both effect bodies also update the managers: EnableEMPEffect2 takes a
//! Foot out of its team (TeamClass::LiberateMember 0x006EA870), reselects a
//! selected victim silently, and calls updateSpawnManager (10063070) and
//! SlaveManagerClass::SuspendWork; DisableEMPEffect2 calls updateSpawnManager
//! and ResumeWork. updateSpawnManager keys on the EMP counter, not on the
//! deactivation: without an EMP it resumes the spawn timers, so a PoweredBy
//! spawner keeps launching while unpowered, as in Ares.

use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::building_art::set_building_stuff_enabled;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::finish_ares_emp_recovery;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::light_sources::LightingSources;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::power_system::PowerStates;
use crate::sim::powered_unit::techno_reactivate;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::slave_manager::SlaveManager;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vehicle_theft::ares_is_operated;
use crate::sim::vision::FogState;
use crate::sim::world::CallFollowUps;
use crate::sim::world::DamageNote;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::WorldMap;
use crate::sim::world::building_operational_state;
use crate::sim::world::entity_object_type;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::LifecycleOutput;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::sim::world::{FrameEffects, Simulation};

/// Ares TechnoExt+1C PoweredUnitClass: LastScan and Powered ("a building
/// provides power", not "online").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct PoweredBySource {
    last_scan: i32,
    powered: bool,
}

impl PoweredBySource {
    /// PoweredUnitClass constructor: LastScan 0, Powered true.
    const fn new() -> Self {
        Self {
            last_scan: 0,
            powered: true,
        }
    }

    /// Whether the last scan found a power source.
    pub(crate) const fn powered(self) -> bool {
        self.powered
    }

    #[cfg(test)]
    pub(crate) const fn last_scan(self) -> i32 {
        self.last_scan
    }
}

/// PoweredUnitClass::ScanInterval.
const SCAN_INTERVAL: i32 = 15;

impl Simulation {
    /// Installed TechnoClass_Update1004B320, after Convert and before the
    /// attached effects: a PoweredBy type gets its PoweredUnitClass and runs
    /// Update1006A6F0. Returns false when the update destroyed the object.
    pub(crate) fn update_ares_powered_by(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(entity) = self.substrate.entities.get(id) else {
            return false;
        };
        if entity_object_type(&self.interner, entity, rules)
            .is_none_or(|object| object.cloak_power().powered_by().is_empty())
        {
            return true;
        }
        if self.ares_powered_by_update(id, rules, effects) {
            return true;
        }
        ares_techno_destroy(
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &mut self.interner,
            id,
            None,
            rules,
        );
        self.apply_call_follow_ups(rules, effects);
        false
    }
}

/// TechnoExt::Destroy (10044300) with no House or warhead:
/// ReceiveDamage(Health, 0, C4Warhead, killer, ignore defenses, no
/// passenger escape prevention, the killer's House or NULL), left for the
/// world caller ([`DamageNote`]).
pub(crate) fn ares_techno_destroy(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &mut StringInterner,
    id: u64,
    killer: Option<u64>,
    rules: &RuleSet,
) {
    let Some(health) = entities.health(id).map(|health| health.current()) else {
        return;
    };
    let killer_house = killer
        .and_then(|killer| entities.get(killer))
        .map(|killer| killer.owner());
    let c4 = interner.intern(&rules.bridge_warheads.c4_name);
    let event = crate::sim::combat::EntityDamageEvent::direct_receiver(
        id,
        health,
        0,
        killer.unwrap_or(crate::sim::combat::RAD_NO_ATTACKER),
        killer_house,
        c4,
        crate::sim::combat::ReceiverCallFlags {
            ignore_defenses: true,
            arg6: false,
        },
    );
    call_follow_ups.damage(DamageNote::Object(event));
}

/// Ares EMPulse::updateSpawnManager 10063070, which both PoweredBy
/// effect bodies call with a NULL Source and the EMP's enableEMPEffect
/// (10062B40, `sim::game_entity::emp`) with its firer: while the spawner
/// is under EMP (Techno+0x504 above 0) each rocket node (`+0x14` set)
/// with a Unit in states 1..4 is destroyed (TechnoExt::Destroy, the
/// Source as killer when it is a Techno), then the SpawnTimer (`+0x5C`)
/// and the UpdateTimer (`+0x50`) pause; otherwise both resume from a -1
/// start.
pub(crate) fn ares_update_spawn_manager(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    binary_frame: u32,
    id: u64,
    source: Option<u64>,
    rules: &RuleSet,
) {
    use crate::sim::spawn_manager::SpawnSlotState;
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };
    let Some(manager) = substrate.spawn_managers.get(id) else {
        return;
    };
    let under_emp = entity.emp_remaining() > 0;
    let rockets: Vec<u64> = if under_emp {
        manager
            .slots()
            .iter()
            .filter(|slot| {
                slot.is_missile_spawn()
                    && matches!(
                        slot.state(),
                        SpawnSlotState::KamikazeWait
                            | SpawnSlotState::InFlight
                            | SpawnSlotState::Attacking
                            | SpawnSlotState::ComingHome
                    )
            })
            .filter_map(|slot| slot.spawn())
            .collect()
    } else {
        Vec::new()
    };
    for rocket in rockets {
        ares_techno_destroy(
            &substrate.entities,
            &mut substrate.call_follow_ups,
            &mut *interner,
            rocket,
            source,
            rules,
        );
    }
    // Sim-scale deviation (notes wait for the world caller): every
    // rocket's Destroy reads its Health before any of them dies, where
    // 10063070 kills each in turn. Residual: Damage notes take no dead rule,
    // so a rocket another rocket's death killed still takes its Destroy, at
    // Health 0, which the receiver's exact-zero arm (0x0070202E) may take as
    // a death again. Trigger: an EMP or a lost PoweredBy source on an Ares
    // spawner whose rocket's death kills another of its rockets; Ares only.
    let frame = binary_frame as i32;
    substrate.update_spawn_manager(id, |manager| manager.ares_hold_timers(under_emp, frame));
}

impl Simulation {
    /// PoweredUnitClass::Update1006A6F0. True keeps the object alive.
    fn ares_powered_by_update(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let frame = self.session.binary_frame() as i32;
        let Some((entity, hot)) = self.substrate.entities.hot_slot_mut(id) else {
            return true;
        };
        let status = hot.status();
        let health = hot.health();
        let mission = hot.mission();
        let state = entity
            .seldom
            .ares
            .powered_by
            .get_or_insert(PoweredBySource::new());
        if frame.wrapping_sub(state.last_scan) < SCAN_INTERVAL {
            return true;
        }
        // IsAlive+90, Health+6C and InLimbo+81 skip the scan entirely.
        if !status.is_object_alive() || health.current() == 0 || status.in_limbo() {
            return true;
        }
        entity
            .seldom
            .ares
            .powered_by
            .as_mut()
            .expect("installed above")
            .last_scan = frame;
        // Units being built or sold, current or queued, count as powered.
        let busy = |mission: Option<MissionType>| {
            matches!(
                mission,
                Some(MissionType::Construction | MissionType::Selling)
            )
        };
        let busy = busy(mission.current().known()) || busy(mission.queued().known());
        let has_power = busy
            || powered_by_source_online(
                &self.substrate.entities,
                &self.interner,
                &self.houses,
                &self.power_states,
                self.session.binary_frame(),
                id,
                rules,
            );
        let entity = self.substrate.entities.get_mut(id).expect("same object");
        entity
            .seldom
            .ares
            .powered_by
            .as_mut()
            .expect("installed above")
            .powered = has_power;
        let (entity, hot) = self
            .substrate
            .entities
            .get_with_hot(id)
            .expect("same object");
        let offline = hot.status().is_offline();
        if has_power {
            // PowerUp: restore an offline object that EMP and its operator
            // do not hold down.
            if offline
                && entity.emp_remaining() <= 0
                && ares_is_operated(&self.substrate.entities, &self.interner, id, rules)
            {
                ares_disable_emp_effect2(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &mut self.substrate,
                    &mut self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.debug_tools,
                    &self.object_placement_scope,
                    &mut self.scenario_rng,
                    &mut self.fog,
                    &self.house_alliances,
                    &mut self.lifecycle_outputs,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &mut self.lighting_sources,
                    &*self.team_script_vm,
                    &mut self.houses,
                    &self.map,
                    &mut self.power_states,
                    &self.ares_firestorm,
                    &self.ares_tunnels,
                    &self.trigger_runtime,
                    id,
                    rules,
                );
                self.apply_call_follow_ups(rules, effects);
            }
            return true;
        }
        if offline {
            return true;
        }
        // Infantry and Units inside a factory, barracks or shipyard stay on.
        if matches!(
            entity.category(),
            EntityCategory::Infantry | EntityCategory::Unit
        ) && self
            .substrate
            .occupancy
            .first_building_on_layer(
                entity.position.rx(),
                entity.position.ry(),
                MovementLayer::Ground,
            )
            .is_some()
        {
            return true;
        }
        if !entity.ares_deactivation_advisable(hot.mission()) {
            return true;
        }
        if self.ares_enable_emp_effect2(id, rules, effects) {
            return false;
        }
        // An EMP.Threshold type is destroyed while it is in the air.
        let Some((entity, status)) = self.substrate.entities.get_with_status(id) else {
            return true;
        };
        let threshold = entity_object_type(&self.interner, entity, rules)
            .and_then(|object| object.emp_rules())
            .map_or(0, |emp| emp.threshold());
        !(threshold != 0
            && crate::sim::movement::air_movement::is_high_flying(
                entity,
                status,
                self.map.resolved_terrain.as_ref(),
                Some((rules, &self.interner)),
            ))
    }
}

/// PoweredUnitClass::IsPoweredBy, inlined in Update1006A6F0: the owner's
/// building vector (House+6C order) holds a listed type that is not
/// warping out (+270), not under EMP, operated and online (vt+0x350, the
/// shared4555D0 adapter). A listed but unusable building only ends that
/// building's list search.
fn powered_by_source_online(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    power_states: &PowerStates,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return false;
    };
    let Some(object) = entity_object_type(interner, entity, rules) else {
        return false;
    };
    let powered_by = object.cloak_power().powered_by();
    let Some(house) = houses.get(&entity.owner()) else {
        return false;
    };
    house.base_projection().buildings().iter().any(|&building| {
        entities
            .get_with_status(building)
            .is_some_and(|(source, source_status)| {
                let name = interner.resolve(source.type_ref());
                powered_by
                    .iter()
                    .any(|listed| listed.eq_ignore_ascii_case(name))
                    && !source_status.is_warped_out()
                    && source.emp_remaining() <= 0
                    && ares_is_operated(entities, interner, building, rules)
                    && building_operational_state(
                        entities,
                        interner,
                        power_states,
                        binary_frame,
                        building,
                        rules,
                    ) == Some(true)
            })
    })
}

/// Installed TechnoExt::IsPowered100454F0: a `PoweredUnit=` type needs a
/// counted (+662) `PowersUnit=` center of its house without EMP, in the
/// House+6C building order; otherwise a PoweredBy object answers its
/// last scan, and everything else is powered.
pub(crate) fn ares_is_powered(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return true;
    };
    if !interner
        .object_type(entity.type_ref(), rules)
        .is_some_and(|object| object.powered_unit)
    {
        return entity
            .seldom
            .ares
            .powered_by
            .is_none_or(PoweredBySource::powered);
    }
    // No second building registry: the existing House+6C order.
    houses.get(&entity.owner()).is_some_and(|house| {
        house.base_projection().buildings().iter().any(|building| {
            entities.get(*building).is_some_and(|center| {
                center.building.building_powered_center.is_counted()
                    && center.emp_remaining() <= 0
                    && interner
                        .object_type(center.type_ref(), rules)
                        .and_then(|object| object.powers_unit.as_deref())
                        .is_some_and(|name| {
                            interner
                                .resolve(entity.type_ref())
                                .eq_ignore_ascii_case(name)
                        })
            })
        })
    })
}

impl Simulation {
    /// Installed EMPulse::EnableEMPEffect2 10062980 for a lost power source.
    /// Returns true when a flying Aircraft must be destroyed instead.
    fn ares_enable_emp_effect2(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some((entity, status)) = self.substrate.entities.get_with_status(id) else {
            return false;
        };
        let category = entity.category();
        let owner = entity.owner();
        let radar_provider = self
            .object_type(entity.type_ref(), rules)
            .is_some_and(|object| object.radar || object.spy_sat);
        match category {
            EntityCategory::Structure => {
                // House+1FC/+5778 dirty, DisableStuff452480, and RecheckRadar
                // for a Radar or SpySat type.
                if let Some(house) = self.houses.get_mut(&owner) {
                    house.request_tech_recheck();
                }
                Self::invalidate_house_power(&self.houses, &mut self.power_states, owner, false);
                set_building_stuff_enabled(
                    &mut self.substrate,
                    &self.interner,
                    &self.session,
                    &mut self.fog,
                    &self.house_alliances,
                    &mut self.lifecycle_outputs,
                    &mut self.lighting_sources,
                    &self.houses,
                    &self.map.resolved_terrain,
                    &self.power_states,
                    id,
                    false,
                    rules,
                );
                self.apply_call_follow_ups(rules, effects);
                if radar_provider {
                    self.power_states.house_mut(owner).recheck_radar();
                }
            }
            EntityCategory::Aircraft => {
                // A flying aircraft crashes unless a Magnetron holds it.
                if crate::sim::movement::air_movement::current_fly_height(
                    entity,
                    status.on_bridge(),
                    self.map.resolved_terrain.as_ref(),
                ) > 0
                    && !entity.lift().may_end()
                    && !entity.lift().swap_active()
                {
                    return true;
                }
            }
            _ => {}
        }
        let Some((entity, hot)) = self.substrate.entities.hot_slot_mut(id) else {
            return false;
        };
        if hot.status().is_offline() || !entity.ares_deactivation_advisable(hot.mission()) {
            return false;
        }
        let raw = hot.mission().current().raw();
        entity.remember_emp_last_mission(raw);
        Self::temporal_release_if_warping(
            &mut self.substrate,
            &mut self.houses,
            &mut self.power_states,
            id,
            rules.refreshes_temporal_factories(),
        );
        if self
            .substrate
            .entities
            .get(id)
            .is_some_and(|entity| entity.lift().target().is_some())
        {
            self.release_locomotor(id, true, rules, Some(rules.overlay_registry()), effects);
        }
        // A Foot in a team leaves it (LiberateMember(this, -1, false)).
        if category.is_foot() {
            let placement_scope_depth = self.object_placement_scope_depth();
            crate::sim::teams::leave_team(
                placement_scope_depth,
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.session,
                &mut *self.team_script_vm,
                &self.houses,
                &mut self.trigger_runtime,
                id,
                false,
            );
            self.apply_call_follow_ups(rules, effects);
        }
        self.ares_deactivate_with_reselection(id, rules, effects);
        if category.is_foot() {
            let _ = self.mission_queue_exact(
                id,
                MissionId::from_known(MissionType::Sleep),
                1,
                self.session.binary_frame(),
                &crate::sim::mission::authority::LiveReadyInputProvider { rules },
            );
        }
        if self
            .substrate
            .entities
            .get(id)
            .is_some_and(|entity| entity.capture_manager().is_some())
        {
            self.free_all_captures(id, rules, Some(rules.overlay_registry()), effects);
        }
        ares_update_spawn_manager(
            &mut self.substrate,
            &mut self.interner,
            self.session.binary_frame(),
            id,
            None,
            rules,
        );
        self.apply_call_follow_ups(rules, effects);
        self.substrate
            .update_slave_manager(id, SlaveManager::suspend_work);
        false
    }
}

/// Installed EMPulse::DisableEMPEffect2 10062650 for a returned power
/// source. Reactivate's notes apply before the rest
/// ([`finish_ares_emp_recovery`]): when it left any, the rest waits
/// behind them as
/// [`CallFollowUp::AresEmpRecovery`](crate::sim::world::CallFollowUp::AresEmpRecovery).
/// The notes are left for the caller, which applies them right after
/// the call.
fn ares_disable_emp_effect2(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    lighting_sources: &mut LightingSources,
    teams: &dyn TeamRoster,
    houses: &mut Houses,
    map: &WorldMap,
    power_states: &mut PowerStates,
    ares_firestorm: &FirestormHouses,
    ares_tunnels: &AresTunnels,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
) {
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };
    let category = entity.category();
    let owner = entity.owner();
    let radar_provider = interner
        .object_type(entity.type_ref(), rules)
        .is_some_and(|object| object.radar || object.spy_sat);
    let mut has_power = ares_is_powered(&substrate.entities, &*interner, &*houses, id, rules)
        && ares_is_operated(&substrate.entities, &*interner, id, rules);
    if category == EntityCategory::Structure {
        has_power = has_power
            && building_operational_state(
                &substrate.entities,
                &*interner,
                &*power_states,
                session.binary_frame(),
                id,
                rules,
            ) == Some(true);
        if let Some(house) = houses.get_mut(&owner) {
            house.request_tech_recheck();
        }
        Simulation::invalidate_house_power(&*houses, &mut *power_states, owner, false);
        if has_power {
            set_building_stuff_enabled(
                &mut *substrate,
                &*interner,
                session,
                &mut *fog,
                alliances,
                &mut *lifecycle_outputs,
                &mut *lighting_sources,
                &*houses,
                &map.resolved_terrain,
                &*power_states,
                id,
                true,
                rules,
            );
        }
        if radar_provider {
            power_states.house_mut(owner).recheck_radar();
        }
    }
    if !has_power || !substrate.entities.is_offline(id) {
        return;
    }
    let focus = (category == EntityCategory::Structure).then(|| {
        substrate
            .entities
            .get(id)
            .expect("same object")
            .archive_target()
    });
    let left = substrate.call_follow_ups.len();
    techno_reactivate(
        playfield_bounds,
        playfield_size_height,
        &mut *substrate,
        &mut *interner,
        terrain_objects,
        session,
        debug_tools,
        object_placement_scope,
        &mut *rng,
        &*fog,
        alliances,
        &mut *lifecycle_test_events,
        &mut *sounds,
        teams,
        &*houses,
        map,
        ares_firestorm,
        ares_tunnels,
        triggers,
        id,
        rules,
    );
    if substrate.call_follow_ups.len() > left {
        substrate
            .call_follow_ups
            .push(crate::sim::world::CallFollowUp::AresEmpRecovery {
                id,
                focus,
                sparkle: false,
                ai_mission: MissionType::Hunt,
            });
        return;
    }
    // Driverless units go Harmless; harvesters resume their saved
    // mission (Enter for Guard); AI units Hunt.
    finish_ares_emp_recovery(
        &mut *substrate,
        &mut *interner,
        session,
        &*houses,
        map,
        id,
        focus,
        false,
        MissionType::Hunt,
        rules,
    );
}

#[cfg(all(test, tests_sim_p_s))]
#[path = "powered_by_tests.rs"]
mod tests;
