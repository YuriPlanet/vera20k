//! Building+660 online state and its explicit map/trigger and Temporal writers.
use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::building_art::set_building_stuff_enabled;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::light_sources::LightingSources;
use crate::sim::power_system::PowerStates;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::vision::FogState;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::Simulation;
use crate::sim::world::WorldMap;
use crate::sim::world::house_is_human_player;
use crate::sim::world::lifecycle::LifecycleOutput;
use crate::sim::world::{CallFollowUp, CallFollowUps};

pub(crate) use vera20k_sim_world::sim::building_power_state::BuildingOnline;
use vera20k_sim_world::sim::building_power_state::OnlineLatch;

impl GameEntity {
    /// Building+660, read by4555D0/44E88F/508EA3/50B020 and factory queries.
    pub fn building_online(&self) -> bool {
        self.building.building_online.online() == OnlineLatch::Online
    }

    /// Ares BuildingExt `TogglePower_HasPower` (`+0x51`) clear: the last
    /// GoOffline is still in force. TechnoClass_DrawExtras_PowerOff
    /// (10049FE0, hook `0x6F526C`) draws the power-off marker from it.
    pub fn ares_toggled_off(&self) -> bool {
        self.building.building_online.ares_toggled_off()
    }

    /// Phobos `TechnoExt::IsActive` (`src/Ext/Techno/Body.cpp`) plus the power
    /// plant enhancer loops' `HasPower` (Building+660) gate. Phobos tests
    /// TemporalTargetingMe and IsBeingWarpedOut independently.
    pub fn is_power_plant_enhancer_active(
        &self,
        status: crate::sim::entity_store::HotStatus,
        health: crate::sim::combat::Health,
    ) -> bool {
        status.is_active()
            && health.is_alive()
            && !status.in_limbo()
            && self.temporal().chain_head().is_none()
            && !status.is_warped_out()
            && !status.is_offline()
            && self.emp_remaining() <= 0
            && self.building_online()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_building_online_for_test(&mut self, online: bool) {
        self.building.building_online.set_online(online);
    }
}

impl Simulation {
    /// GoOffline452360 with its follow-ups: building `id` turns off when it
    /// can (`set_building_offline`), then the follow-ups it leaves drain
    /// (`apply_call_follow_ups`). Whether it turned off.
    pub fn go_building_offline(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let turned = set_building_offline(
            &mut self.substrate,
            &self.interner,
            &self.session,
            &mut self.fog,
            &self.house_alliances,
            &mut self.lifecycle_outputs,
            &mut self.lighting_sources,
            &mut self.houses,
            &self.map,
            &mut self.power_states,
            id,
            rules,
        );
        if turned {
            self.apply_call_follow_ups(rules, effects);
        }
        turned
    }
}

/// GoOffline452360: only positive native PowerDrain or Powered types
/// can turn off. Return the actual transition, not Execute61's receipt.
/// Leaves any Ares sensor-array follow-ups, the EVA line (`0x4523DE`) and
/// `Update_FactoriesQueues` (`0x509140`) in order for the caller to drain.
pub(crate) fn set_building_offline(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    lighting_sources: &mut LightingSources,
    houses: &mut Houses,
    map: &WorldMap,
    power_states: &mut PowerStates,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = substrate.entities.get(id) else {
        return false;
    };
    if entity.category() != EntityCategory::Structure || !entity.building_online() {
        return false;
    }
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return false;
    };
    if object.power_drain() <= 0 && !object.powered {
        return false;
    }
    let owner = entity.owner();
    let factory = crate::sim::production::factory_category_for_building(object);
    substrate
        .entities
        .get_mut(id)
        .unwrap()
        .building
        .building_online
        .toggle(false, rules.ares_form());
    Simulation::invalidate_house_power(houses, power_states, owner, true);
    houses.request_house_tech_tree_recheck(owner);
    set_building_stuff_enabled(
        substrate,
        interner,
        session,
        fog,
        alliances,
        lifecycle_outputs,
        lighting_sources,
        houses,
        &map.resolved_terrain,
        power_states,
        id,
        false,
        rules,
    );
    //4523DE speaks before509140; the online arm reverses that order.
    if house_is_human_player(session, houses, owner) {
        substrate.call_follow_ups.push(CallFollowUp::HouseEva {
            event: "EVA_BuildingOffLine",
            owner,
        });
    }
    if let Some(category) = factory {
        substrate
            .call_follow_ups
            .push(CallFollowUp::FactoryQueues { owner, category });
    }
    true
}

impl Simulation {
    /// GoOnline452260 with its follow-ups: building `id` turns on when it
    /// can (`set_building_online`), then the follow-ups it leaves drain
    /// (`apply_call_follow_ups`). Whether it turned on.
    pub fn go_building_online(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let turned = set_building_online(
            &mut self.substrate,
            &self.interner,
            &self.session,
            &mut self.fog,
            &self.house_alliances,
            &mut self.lifecycle_outputs,
            &mut self.lighting_sources,
            &mut self.houses,
            &self.map,
            &mut self.power_states,
            id,
            rules,
        );
        if turned {
            self.apply_call_follow_ups(rules, effects);
        }
        turned
    }
}

/// GoOnline452260, also inlined by ReadINI44FC27..44FD1F. A building
/// held by an EMP (`+0x504` nonzero, `0x00452271`) stays off; only Ares
/// writes that counter. Leaves `Update_FactoriesQueues` (`0x509140`) and
/// the EVA line in order for the caller to drain.
pub(crate) fn set_building_online(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    lighting_sources: &mut LightingSources,
    houses: &mut Houses,
    map: &WorldMap,
    power_states: &mut PowerStates,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = substrate.entities.get(id) else {
        return false;
    };
    if entity.category() != EntityCategory::Structure
        || entity.building_online()
        || entity.emp_remaining() != 0
    {
        return false;
    }
    let owner = entity.owner();
    let factory = interner
        .object_type(entity.type_ref(), rules)
        .and_then(crate::sim::production::factory_category_for_building);
    substrate
        .entities
        .get_mut(id)
        .unwrap()
        .building
        .building_online
        .toggle(true, rules.ares_form());
    Simulation::invalidate_house_power(houses, power_states, owner, true);
    houses.request_house_tech_tree_recheck(owner);
    set_building_stuff_enabled(
        substrate,
        interner,
        session,
        fog,
        alliances,
        lifecycle_outputs,
        lighting_sources,
        houses,
        &map.resolved_terrain,
        power_states,
        id,
        true,
        rules,
    );
    if let Some(category) = factory {
        substrate
            .call_follow_ups
            .push(CallFollowUp::FactoryQueues { owner, category });
    }
    if house_is_human_player(session, houses, owner) {
        substrate.call_follow_ups.push(CallFollowUp::HouseEva {
            event: "EVA_BuildingOnLine",
            owner,
        });
    }
    true
}

/// The Ares temporal factory refreshes
/// ([`ObjectSubstrate::set_building_online_for_temporal`]), in the order
/// the latch changed, before the factory sweep. A building already gone
/// from storage is skipped: its Limbo has refreshed the queues since.
///
/// Residual (sim order): natively the refresh runs inside the warp or
/// release. Trigger: a factory warped or released by a Temporal weapon
/// or an Ares ChronoWarp. Effect: until this sweep, the factory's
/// queue keeps its hold state from before; the sweep itself sees the
/// refreshed one. Frequency: each such warp and release. Risk: a
/// queue order or another refresh in between reads the old hold.
///
/// The refreshes are left for the world caller, which applies them, in
/// this order, when the call returns: each building's read sees only
/// that building, which no queue refresh changes.
///
/// [`ObjectSubstrate::set_building_online_for_temporal`]: crate::sim::world::ObjectSubstrate::set_building_online_for_temporal
pub(crate) fn ares_refresh_temporal_factories(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &StringInterner,
    rules: &RuleSet,
) {
    for id in substrate.take_ares_temporal_factory_refresh() {
        ares_update_factory_queues(
            &substrate.entities,
            &mut substrate.call_follow_ups,
            interner,
            id,
            rules,
        );
    }
}

/// BuildingExt::UpdateFactoryQueues `10013250`: a building's owner runs
/// `HouseClass::Update_FactoriesQueues @ 0x00509140` for the building's
/// `Factory=` type and `Naval=`, BuildCat DontCare; a building with no
/// `Factory=` or no longer stored does nothing. Callers: the temporal
/// refresh above, and Ares Activate `1004CCB0` / Deactivate `1004CDC0`
/// on a Building's transition (`powered_unit::techno_reactivate_tail`,
/// `Simulation::techno_deactivate`). The refresh is left for the world
/// caller ([`CallFollowUp::FactoryQueues`](crate::sim::world::CallFollowUp::FactoryQueues)).
pub(crate) fn ares_update_factory_queues(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) {
    let Some(entity) = entities.get(id) else {
        return;
    };
    if entity.category() != EntityCategory::Structure {
        return;
    }
    let owner = entity.owner();
    if let Some(category) = interner
        .object_type(entity.type_ref(), rules)
        .and_then(crate::sim::production::factory_category_for_building)
    {
        call_follow_ups.push(crate::sim::world::CallFollowUp::FactoryQueues { owner, category });
    }
}

impl crate::sim::world::ObjectSubstrate {
    /// `BuildingClass` `0x004521C0` (`online == false`, a Temporal erase
    /// starting) and `0x00452210` (its release): the online latch (`+0x660`),
    /// then each of the 21 animation slots (`+0x55C`) frozen and drawn
    /// translucent, or released ([`AnimObject::set_temporal_erase`]).
    /// Temporal must not call the normal toggles: these force stores have no
    /// factory, light, Stuff or EVA callbacks.
    ///
    /// Ares 3.0 BuildingClass_Disable_Temporal_Factories and
    /// _Enable_Temporal_Factories (both `10013FA0`, hooks `0x004521C8` and
    /// `0x00452218`, right after the latch) add one:
    /// BuildingExt::UpdateFactoryQueues `10013250` runs the owner's
    /// `HouseClass::Update_FactoriesQueues @ 0x00509140` for the building's
    /// `Factory=` type. VERA-only: the building is queued for the next
    /// factory sweep ([`ares_refresh_temporal_factories`]), as
    /// TemporalClass::LetGo's callers hold the substrate apart from the
    /// Simulation. Fix Original Gameplay Bugs enables the same refresh.
    ///
    /// [`AnimObject::set_temporal_erase`]: crate::sim::anim_class::AnimObject::set_temporal_erase
    pub(crate) fn set_building_online_for_temporal(
        &mut self,
        id: u64,
        online: bool,
        refresh_factories: bool,
    ) {
        let Some(entity) = self.entities.get_mut(id) else {
            return;
        };
        if entity.category() != EntityCategory::Structure {
            return;
        }
        entity.building.building_online.temporal(online);
        let slots = *entity.building_art.anim_slots();
        if refresh_factories {
            self.queue_ares_temporal_factory_refresh(id);
        }
        for slot in slots.into_iter().flatten() {
            if let Some(anim) = self.anims.get_mut(slot) {
                anim.set_temporal_erase(!online);
            }
        }
    }
}

#[cfg(all(test, tests_sim_a_b))]
mod ares_tests {
    use crate::rules::ruleset::RuleSet;
    use crate::sim::world::{FrameEffects, Simulation};

    #[test]
    fn derelict_power_latch_round_trips_alongside_historical_online_and_offline_saves() {
        use super::{BuildingOnline, OnlineLatch};
        use crate::util::save_codec::{deserialize, serialize};

        for (byte, state) in [
            (0, OnlineLatch::Offline),
            (1, OnlineLatch::Online),
            (2, OnlineLatch::Derelict),
        ] {
            for toggle in [false, true] {
                let bytes = [byte, u8::from(toggle)];
                let restored: BuildingOnline = deserialize(&bytes).unwrap();
                assert_eq!(restored.online(), state);
                assert_eq!(!restored.ares_toggled_off(), toggle);
                assert_eq!(serialize(&restored).unwrap(), bytes);
            }
        }
        assert!(deserialize::<BuildingOnline>(&[3, 0]).is_err());
    }

    /// Ares 10013FB0 (hook 0x452210): a building the player powered down
    /// stays offline when a Temporal erase lets it go; one left online
    /// comes back, and GoOnline still powers it up afterwards.
    #[test]
    fn ares_temporal_release_restores_the_power_toggle() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[BuildingTypes]\n0=DRAIN\n[DRAIN]\nStrength=100\nPower=-10\n",
        ))
        .unwrap();
        let mut sim = Simulation::new();
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        let owner = sim.interner.intern("A");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, false, 0, 10,
            ));
        let off = sim.spawn_object("DRAIN", "A", 10, 10, 0, &rules).unwrap();
        let on = sim.spawn_object("DRAIN", "A", 14, 10, 0, &rules).unwrap();
        assert!(sim.go_building_offline(off, &rules, &mut FrameEffects::default()));
        for id in [off, on] {
            sim.substrate
                .set_building_online_for_temporal(id, false, rules.ares_form());
            sim.substrate
                .set_building_online_for_temporal(id, true, rules.ares_form());
        }
        let online = |sim: &Simulation, id| sim.entities().get(id).unwrap().building_online();
        assert!(!online(&sim, off));
        assert!(online(&sim, on));
        assert!(sim.go_building_online(off, &rules, &mut FrameEffects::default()));
        sim.substrate
            .set_building_online_for_temporal(off, false, rules.ares_form());
        sim.substrate
            .set_building_online_for_temporal(off, true, rules.ares_form());
        assert!(online(&sim, off));
    }
}
