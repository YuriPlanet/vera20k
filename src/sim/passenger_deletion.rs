//! Phobos `TechnoExt::EatPassengers` (`Ext/Techno/Body.Update.cpp:261-448`),
//! called from `TechnoExt::OnEarlyUpdate` after the AttachEffect update and
//! before `CheckDeathConditions`.
//!
//! A transport whose type configures `PassengerDeletion.Rate=` (or a
//! cost-derived rate) picks the last eligible passenger in CargoClass order,
//! runs a countdown, then deletes that passenger: the native body unlinks it,
//! plays the report sound and a random anim, optionally refunds Soylent money,
//! re-picks a gunner and finally kills the passenger's own cargo and uninitializes
//! it.
//!
//! ## Dependency rules
//! - Part of sim/ — depends on rules/ and other sim owners only.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::phobos_passenger_deletion::PassengerDeletionSettings;
use crate::rules::ruleset::RuleSet;
use crate::sim::bounty::BountyText;
use crate::sim::combat::KillSource;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::power_system::PowerStates;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::vision::FogState;
use crate::sim::world::{
    CallFollowUp, CallFollowUps, FrameChannel, FrameEffects, SimSoundEvent, Simulation, Teardown,
    UninitContext, client_world,
};

impl Simulation {
    /// [`eat_passengers`] over this world's owners. Its caller applies what a
    /// deletion leaves ([`CallFollowUp`]) right after.
    pub(crate) fn eat_passengers(
        &mut self,
        rules: &RuleSet,
        id: u64,
        effects: &mut FrameEffects<'_>,
    ) {
        eat_passengers(
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &mut self.interner,
            &self.session,
            &mut self.scenario_rng,
            &mut self.houses,
            &self.house_alliances,
            &mut self.power_states,
            &self.fog,
            &self.map.resolved_terrain,
            &mut self.sound_events,
            &self.super_weapons,
            rules,
            id,
            effects,
        )
    }
}

/// `TechnoExt::EatPassengers` for `id` at the current frame. A deletion
/// leaves what it does to objects this one does not hold for the world
/// caller ([`CallFollowUp`]), in native order; the caller applies them right
/// after this returns.
pub(crate) fn eat_passengers(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &mut StringInterner,
    session: &ScenarioSession,
    rng: &mut SimRng,
    houses: &mut Houses,
    house_alliances: &HouseAlliances,
    power_states: &mut PowerStates,
    fog: &FogState,
    terrain: &Option<ResolvedTerrainGrid>,
    sounds: &mut FrameChannel<SimSoundEvent>,
    super_weapons: &SuperWeapons,
    rules: &RuleSet,
    id: u64,
    effects: &mut FrameEffects<'_>,
) {
    let Some((entity, status)) = entities.get_with_status(id) else {
        return;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    let Some(settings) = object.phobos_passenger_deletion() else {
        return;
    };
    let settings = settings.clone();
    let frame = session.binary_frame();
    // `Body.Update.cpp:271-277`: limbo always pauses, and so do deactivation
    // and EMP unless UnderEMP says otherwise. A running clock's start moves
    // forward one frame per visit.
    let paused = status.in_limbo()
        || (!settings.under_emp && (status.is_offline() || entity.emp_remaining() > 0));
    if paused {
        if let Some(entity) = entities.get_mut(id) {
            let timer = entity.passenger_deletion_timer();
            if timer.remaining(frame as i32) > 0
                && timer.start_frame() != crate::sim::timer::PAUSED_START_FRAME
            {
                entity
                    .passenger_deletion_timer_mut()
                    .start(timer.start_frame().wrapping_add(1), timer.duration());
            }
        }
        return;
    }
    if !(settings.rate > 0 || settings.use_cost_as_rate) {
        if let Some(entity) = entities.get_mut(id) {
            entity
                .passenger_deletion_timer_mut()
                .start(crate::sim::timer::PAUSED_START_FRAME, 0);
        }
        return;
    }
    let Some(cargo) = entities
        .get(id)
        .and_then(|entity| entity.passenger_role().cargo())
    else {
        return;
    };
    let passengers = cargo.passengers().to_vec();
    if passengers.is_empty() {
        stop_timer(entities, id);
        return;
    }
    let owner = entities.get(id).map(|entity| entity.owner());
    let Some(owner) = owner else {
        return;
    };
    // `Body.Update.cpp:284-301`: the loop keeps the LAST eligible passenger and
    // the one immediately before it in the list.
    let mut poor_guy = None;
    for &passenger_id in &passengers {
        let eligible = entities.get(passenger_id).is_some_and(|passenger| {
            crate::sim::combat::can_target_house(
                settings.allowed_houses,
                owner,
                passenger.owner(),
                houses,
                house_alliances,
                interner,
            )
        });
        if eligible {
            poor_guy = Some(passenger_id);
        }
    }
    let Some(poor_guy) = poor_guy else {
        // `Body.Update.cpp:303-307`: nothing eligible stops the clock.
        stop_timer(entities, id);
        return;
    };
    let timer = entities
        .get(id)
        .map(|entity| entity.passenger_deletion_timer())
        .unwrap_or_default();
    let started = timer.start_frame() != crate::sim::timer::PAUSED_START_FRAME;
    if !started {
        // `Body.Update.cpp:309-334`: cost-as-rate or the explicit rate,
        // optionally scaled by the passenger's Size, capped when configured.
        let duration = deletion_duration(entities, interner, rules, &settings, poor_guy);
        if let Some(entity) = entities.get_mut(id) {
            entity
                .passenger_deletion_timer_mut()
                .start(frame as i32, duration);
        }
        return;
    }
    if timer.remaining(frame as i32) != 0 {
        return;
    }
    delete_passenger(
        entities,
        call_follow_ups,
        interner,
        session,
        rng,
        houses,
        house_alliances,
        power_states,
        fog,
        terrain.as_ref(),
        sounds,
        super_weapons,
        rules,
        id,
        owner,
        &settings,
        poor_guy,
        effects,
    );
    // The clock stops before the deletion's notes apply; none of them reads
    // the transport's clock.
    stop_timer(entities, id);
}

/// Stops the countdown, so the next eligible passenger starts a fresh one.
fn stop_timer(entities: &mut EntityStore, id: u64) {
    if let Some(entity) = entities.get_mut(id) {
        entity
            .passenger_deletion_timer_mut()
            .start(crate::sim::timer::PAUSED_START_FRAME, 0);
    }
}

/// The countdown length for `poor_guy` (`Body.Update.cpp:311-333`).
fn deletion_duration(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    settings: &PassengerDeletionSettings,
    poor_guy: u64,
) -> i32 {
    use crate::util::native_x87::{MaskedX87Chop53 as X, NativeF64Bits};
    let Some(passenger) = entities.get(poor_guy) else {
        return 0;
    };
    let Some(object) = interner.object_type(passenger.type_ref(), rules) else {
        return 0;
    };
    if settings.use_cost_as_rate {
        let product = X::mul(
            X::load_i32(object.cost),
            X::load_f64(NativeF64Bits::from_bits(settings.cost_multiplier.to_bits())),
        );
        let length = X::ftol_i32_low_masked(product);
        return settings.cost_rate_cap.map_or(length, |cap| length.min(cap));
    }
    let mut length = settings.rate;
    let size = object.size;
    if settings.rate_size_multiply && size > 1.0 {
        let scaled = X::ftol_i32_low_masked(X::add(
            X::load_f64(NativeF64Bits::from_bits(size.to_bits())),
            X::load_f64(NativeF64Bits::from_bits(0.5_f64.to_bits())),
        ));
        length = length.wrapping_mul(scaled);
    }
    length
}

/// One completed deletion (`Body.Update.cpp:335-441`). The anim, the
/// parasite's exit, the gunner hand-off, the cargo's deaths and the
/// passenger's kill with its UnInit are left for the world caller in that
/// order ([`CallFollowUp::SpawnOwnedAnim`], [`CallFollowUp::ParasiteExit`],
/// [`CallFollowUp::GunnerHandOff`], [`CallFollowUp::KillPassengers`],
/// [`Teardown::RecordKillAndUnInit`]). The unlink, sound, refunds, money,
/// text and power books run here, before they apply: none of those notes
/// reads them, and the anim's own Scenario draw is made here, so the draws
/// keep native order. The Soylent text so precedes the eater's exit, which
/// unlimbos a naval eater that may reveal cells: a client that judges the
/// text's shroud as it is emitted (the main-thread tick, not the simulation
/// thread's) sees the fog from before that reveal. Only the text's display
/// can differ.
fn delete_passenger(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &mut StringInterner,
    session: &ScenarioSession,
    rng: &mut SimRng,
    houses: &mut Houses,
    house_alliances: &HouseAlliances,
    power_states: &mut PowerStates,
    fog: &FogState,
    terrain: Option<&ResolvedTerrainGrid>,
    sounds: &mut FrameChannel<SimSoundEvent>,
    super_weapons: &SuperWeapons,
    rules: &RuleSet,
    transport: u64,
    owner: InternedId,
    settings: &PassengerDeletionSettings,
    poor_guy: u64,
    effects: &mut FrameEffects<'_>,
) {
    // The transport's list splice and `--NumPassengers` happen before every
    // effect below.
    if let Some(cargo) = entities
        .get_mut(transport)
        .and_then(|entity| entity.passenger_role_mut().cargo_mut())
    {
        cargo.disembark(poor_guy);
    }
    // Native uses `GetCoords` for the sound and `Location` for the anim; a
    // building's GetCoords is its foundation centre while Location is not.
    let coords = entities.get_with_status(transport).map(|(entity, status)| {
        crate::sim::movement::ground_pose::object_get_coords(entity, status.on_bridge(), terrain)
    });
    let location = entities.get_with_status(transport).map(|(entity, status)| {
        let location =
            crate::sim::movement::ground_pose::object_location(entity, status.on_bridge(), terrain);
        crate::sim::anim_class::AnimWorldCoord {
            x: location.x,
            y: location.y,
            z: location.z,
        }
    });
    if let (Some(coords), Some(location)) = (coords, location) {
        if let Some(sound_id) = settings.report_sound.clone() {
            let sound_id = rules.sound_name(&sound_id);
            let (rx, ry, sub_x, sub_y, _) = location.to_cell_sub_z();
            sounds.emit(SimSoundEvent::VocAt {
                sound_id,
                audible_to: None,
                rx,
                ry,
                sub_x,
                sub_y,
                world_z_leptons: coords.z,
            });
        }
        // `AnimExt::CreateRandomAnim`: one Scenario draw picks the type, then
        // the anim is created at the transport's Location with its Owner.
        if !settings.anim.is_empty() {
            let pick = rng.next_range_i32_inclusive(0, settings.anim.len() as i32 - 1) as usize;
            if let Some(name) = settings.anim.get(pick) {
                let type_name = interner.intern(name);
                call_follow_ups.push(CallFollowUp::SpawnOwnedAnim {
                    type_name,
                    coord: location,
                    delay: 0,
                    owner_house: owner,
                    owner_object: Some(transport),
                    invoker: Some(transport),
                });
            }
        }
    }
    // Soylent refunds (`Body.Update.cpp:345-380`): the passenger's own
    // `GetRefund(owner, true)`, each of its passengers, a parasite eating it
    // and its hijacker, each scaled by SoylentMultiplier.
    let soylent_allowed = settings.soylent
        && entities.get(poor_guy).is_some_and(|passenger| {
            crate::sim::combat::can_target_house(
                settings.soylent_allowed_houses,
                owner,
                passenger.owner(),
                houses,
                house_alliances,
                interner,
            )
        });
    if soylent_allowed {
        let mut money_to_give = 0_i32;
        money_to_give = money_to_give.wrapping_add(refund_amount(
            entities,
            interner,
            session,
            houses,
            rules,
            poor_guy,
            settings.soylent_multiplier,
        ));
        let nested = entities
            .get(poor_guy)
            .and_then(|passenger| passenger.passenger_role().cargo())
            .map(|cargo| cargo.passengers().to_vec())
            .unwrap_or_default();
        for passenger in nested {
            money_to_give = money_to_give.wrapping_add(refund_amount(
                entities,
                interner,
                session,
                houses,
                rules,
                passenger,
                settings.soylent_multiplier,
            ));
        }
        // `pPoorGuy->ParasiteEatingMe`: the eater's refund, then suppression
        // 50 and `ExitUnit`.
        let eater = entities
            .get(poor_guy)
            .and_then(|passenger| passenger.parasite().eater());
        if let Some(eater) = eater {
            money_to_give = money_to_give.wrapping_add(refund_amount(
                entities,
                interner,
                session,
                houses,
                rules,
                eater,
                settings.soylent_multiplier,
            ));
            suppress_and_detach_parasite(entities, call_follow_ups, session, eater);
        }
        let hijacker = entities
            .get(poor_guy)
            .map(|passenger| passenger.seldom.capture_infantry_type_index.get())
            .unwrap_or(-1);
        if hijacker >= 0
            && let Some(hijacker_type) = rules.type_array_at(
                crate::rules::object_type::ObjectCategory::Infantry,
                hijacker,
            )
        {
            let passenger_owner = entities.get(poor_guy).map(|p| p.owner());
            if let Some(passenger_owner) = passenger_owner {
                money_to_give = money_to_give.wrapping_add(scaled_refund(
                    session,
                    houses,
                    rules,
                    hijacker_type,
                    passenger_owner,
                    settings.soylent_multiplier,
                ));
            }
        }
        if money_to_give > 0 {
            crate::sim::credit_income::add_credits(houses, owner, money_to_give);
            if settings.display_soylent {
                emit_soylent_text(
                    entities,
                    interner,
                    session,
                    houses,
                    house_alliances,
                    fog,
                    terrain,
                    sounds,
                    super_weapons,
                    rules,
                    transport,
                    money_to_give,
                    settings,
                    effects,
                );
            }
        }
    } else if let Some(eater) = entities
        .get(poor_guy)
        .and_then(|passenger| passenger.parasite().eater())
    {
        suppress_and_detach_parasite(entities, call_follow_ups, session, eater);
    }
    // Gunner change (`Body.Update.cpp:391-409`): the deleted passenger leaves
    // the turret and the list tail takes its place. The hand-off's guards
    // read the transport's `Gunner=` as the note applies, after the notes
    // before it, as native reads it after the calls those notes make.
    call_follow_ups.push(CallFollowUp::GunnerHandOff {
        transport,
        removed: Some(poor_guy),
    });
    let attacker = (!settings.dont_score).then_some(transport);
    crate::sim::world::kill_passengers(
        call_follow_ups,
        poor_guy,
        attacker,
        UninitContext::new(rules),
    );
    call_follow_ups.push(CallFollowUp::Teardown(Teardown::RecordKillAndUnInit {
        id: poor_guy,
        source: KillSource::Techno(attacker),
    }));
    // `Body.Update.cpp:422-427`: a building transport with an ExtraPower
    // addend marks its House for the next power reassessment. The mark only
    // waits for the House's next assessment, so making it before the
    // passenger's UnInit applies changes nothing.
    let building_extra_power = entities
        .get(transport)
        .filter(|entity| entity.category() == crate::map::entities::EntityCategory::Structure)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
        .is_some_and(|object| object.extra_power.output() != 0 || object.extra_power.drain() != 0);
    if building_extra_power && let Some(power) = power_states.get_mut(&owner) {
        power.invalidate(false);
    }
}

/// `GetRefund(owner, true)` for `id`'s type and owner, scaled by `multiplier`.
fn refund_amount(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    rules: &RuleSet,
    id: u64,
    multiplier: f64,
) -> i32 {
    let Some(entity) = entities.get(id) else {
        return 0;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return 0;
    };
    scaled_refund(session, houses, rules, object, entity.owner(), multiplier)
}

/// `GetRefund(owner, true)` for `object` under `owner`'s cost factors, scaled
/// by `multiplier`.
fn scaled_refund(
    session: &ScenarioSession,
    houses: &Houses,
    rules: &RuleSet,
    object: &crate::rules::object_type::ObjectType,
    owner: InternedId,
    multiplier: f64,
) -> i32 {
    use crate::util::native_x87::{MaskedX87Chop53 as X, NativeF64Bits};
    let (Some(house), Some(factors)) = (
        houses.get(&owner),
        houses
            .get(&owner)
            .map(|house| house.cost_factors_for(object)),
    ) else {
        return 0;
    };
    let refund = crate::sim::production::type_refund(
        rules,
        object,
        house,
        &factors,
        session.rule_policy(),
        true,
    );
    X::ftol_i32_low_masked(X::mul(
        X::load_i32(refund),
        X::load_f64(NativeF64Bits::from_bits(multiplier.to_bits())),
    ))
}

/// `pPoorGuy->ParasiteEatingMe`'s suppression for 50 frames, then its
/// `ExitUnit`, left for the world caller ([`CallFollowUp::ParasiteExit`]).
fn suppress_and_detach_parasite(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    session: &ScenarioSession,
    eater: u64,
) {
    let frame = session.binary_frame();
    if let Some(entity) = entities.get_mut(eater)
        && let Some(parasite) = entity.parasite_if_stored_mut()
    {
        parasite.suppress_parasite(frame, 50);
    }
    call_follow_ups.push(CallFollowUp::ParasiteExit { owner: eater });
}

/// `DisplaySoylent`'s floating money text over the transport.
fn emit_soylent_text(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    house_alliances: &HouseAlliances,
    fog: &FogState,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    sound_events: &FrameChannel<SimSoundEvent>,
    super_weapons: &SuperWeapons,
    rules: &RuleSet,
    transport: u64,
    amount: i32,
    settings: &PassengerDeletionSettings,
    effects: &mut FrameEffects<'_>,
) {
    let Some((entity, status)) = entities.get_with_status(transport) else {
        return;
    };
    let coord = crate::sim::movement::ground_pose::object_get_coords(
        entity,
        status.on_bridge(),
        resolved_terrain,
    );
    // The client applies `DisplaySoylentToHouses` and the transport's
    // visibility; the event carries both the filter and the pixel offset.
    effects.emit_bounty_text(
        client_world(
            session,
            interner,
            houses,
            house_alliances,
            fog,
            resolved_terrain,
            entities,
            sound_events,
            super_weapons,
        ),
        rules,
        BountyText {
            entity_id: transport,
            amount,
            coord: crate::sim::projectile::ProjectileCoord::new(coord.x, coord.y, coord.z),
            z_offset: 0,
            display_to: Some(settings.display_soylent_to_houses),
            display_owner: None,
            pixel_offset: settings.display_soylent_offset,
        },
    );
}

#[cfg(all(test, tests_sim_p_s))]
#[path = "passenger_deletion_tests.rs"]
mod tests;
