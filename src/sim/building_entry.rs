//! A Foot's seeks into its own house's buildings (`FootClass` vt+0x33C..
//! +0x34C) and the latches that keep a seek alive across missions
//! (`+0x68F..+0x691`).
//!
//! `FootClass::EnterBioReactor @ 0x004DFB70` (vt+0x340, which Infantry and
//! Unit inherit) sends a Foot into the nearest of its house's absorbers that
//! takes it. Its live callers are `TeamClass::AI`'s script action 62
//! (`0x006E9E83`), `CaptureManagerClass::DecideUnitFate`'s choice 3
//! (`0x0047261F`) and the heads of `FootClass::Mission_Guard`
//! (`0x004D5076`) and `Mission_AreaGuard` (`0x004D6ACC`) while its latch
//! holds; the fifth call (`0x006ECC00`) sits in `0x006ECBF0`, one of five
//! per-seek member loops from `0x006ECB50` that nothing calls or points at.
//! The latch (`+0x68F`) is cleared by the Foot
//! constructor (`0x004D33D2`), written only by this seek (`0x004DFC56`,
//! `0x004DFC6B`) and by Mission_Unload's eject (`0x0044DBEA`), and read by
//! those two heads and `Is_Seeking_Building_Entry @ 0x004E0080`.
//!
//! `FootClass::EnterBattleBunker @ 0x004DFCB0` (vt+0x348, inherited too)
//! sends a Foot to garrison the nearest of its house's occupiable buildings
//! that admits it, on a Capture order that `InfantryClass::PerCellProcess`'s
//! occupier arm completes (`sim::movement::per_cell`,
//! [`crate::sim::passenger::add_garrison_occupant`]). Its live callers are
//! script action 63 (`0x006E9EC8`) and the same two heads while `+0x690`
//! holds. `+0x690` is cleared by the Foot constructor, written by this seek
//! (`0x004DFDA9`, `0x004DFDC0`) and, for a human house's occupant, by
//! AddGarrisonOccupant (`0x005229FA`) and SellBuilding's eject
//! (`0x004580E2`, `passenger::garrison_eject`), and read by the heads and
//! `Is_Seeking_Building_Entry`.
//!
//! `FootClass` vt+0x34C (`0x004DFE00`), script action 64, seeks the nearest
//! admitted building in the entire BuildingClass registry, last to first.
//! Unlike EnterBattleBunker it includes civilian buildings outside the
//! house's buildable-building list and asks admission before distance. ALL01
//! uses it for eight Soviet garrison teams. Its +0x691 latch survives a
//! computer occupant's admission/ejection so Guard and AreaGuard can retry.
//!
//! `FootClass::EnterTankBunker @ 0x004DFF40` (vt+0x344, inherited by all
//! three Foot classes) sends an admitted Foot into the nearest of its
//! house's tank bunkers that nothing holds. Its only live caller is script
//! action 61 (`0x006E9E4D`); the other call through vt+0x344 (`0x006ECBB0`)
//! sits in another of those loops (`0x006ECBA0`). It keeps no latch.
//!
//! Native execution: `tools/team_recruit_oracle.py`'s `bio_reactor` rows
//! (the CAN_LOAD answers, the walk order, the distance, ties, the latch and
//! the reissue test), `battle_bunker` rows (the walk, the distance, the
//! admission asked only of a nearer building, the latch and the reissue
//! test) and `tank_bunker` rows (the walk, the distance, the first radio
//! contact and occupant read only of a nearer bunker, the destination, HELLO
//! and Enter calls) replay in this module's tests; the `tank_bunker` rows'
//! admissions, each refusing test alone, in
//! [`crate::sim::docking::bunker_link`]'s.
//! Script64's bounded controls are prepared by that same harness with
//! `--nearest-occupiable`, separate from the existing corpus. They cover the
//! global-registry pick, signed ftol ties, latch and reissue, with admission
//! answers supplied; the production retail test covers the real INI reader.
//!
//! A Bio Reactor seek's entry runs as a player's Enter order does: the
//! class setter's Enter arm makes the absorber the Foot's radio contact or
//! its pending entry, Mission_Enter (`0x004D9290`) probes it each dispatch,
//! and the class PerCellProcess takes the Foot in (`sim::movement::per_cell`).
//!
//! RESIDUALS:
//! - Mission_Unload's eject clears the latch of a human house's passenger
//!   (`0x0044DBEA`); the absorber Unload path calls
//!   [`Simulation::clear_human_absorber_seek_on_unload`].
//!
//! Tank-bunker entry uses the object destination, HELLO and shared Enter
//! mission. Unit PerCellProcess sends DOCK_NOW on arrival, which starts
//! Building Mission_Repair and its UpdateBunker visits.
//!
//! Script60 and CaptureManager share Foot's grinder seek (4DFA70).
//! Infantry51973C..519948 and Unit739F7D..73A234 share the Eaten arrival
//! transaction below; Unit additionally consumes cargo and releases parasites.

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::parasite::parasite_force_release;
use crate::sim::components::NavTargetRef;
use crate::sim::docking::bunker_link::can_auto_deploy_here;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::authority::leave_destination_represented;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::ground_pose::object_get_coords;
use crate::sim::overlay_grid::OverlayGrid;
#[cfg(all(test, tests_sim_a_b))]
use crate::sim::radio::transmit;
use crate::sim::radio::{RadioMessage, RadioPayload, RadioResponse};
use crate::sim::reverse_engineering::ares_entered_grinder;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vehicle_theft::ares_enter_nearest_vehicle;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::WorldMap;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::house_absorbers;
use crate::sim::world::house_bunkers;
use crate::sim::world::house_grinders;
use crate::sim::world::house_is_human_player;
use crate::sim::world::house_occupiables;
use crate::sim::world::{FrameEffects, Simulation};
use crate::util::native_x87::object_distance;

/// EnterBioReactor's decision (`0x004DFB87..0x004DFC81`) over its walk:
/// each absorber from the house list's last entry as `(id, answered ROGER,
/// distance)`. Of those answering ROGER the first strictly nearest is the
/// pick; it is reissued (Enter and destination) unless it is the Foot's
/// first radio contact or its pending entry already.
fn pick_bio_reactor(
    walk: impl IntoIterator<Item = (u64, bool, i32)>,
    contact: Option<u64>,
    pending: Option<u64>,
) -> (Option<u64>, bool) {
    let mut best = None;
    let mut best_distance = i32::MAX;
    for (id, roger, distance) in walk {
        if roger && distance < best_distance {
            best_distance = distance;
            best = Some(id);
        }
    }
    let reissue = best.is_some_and(|best| contact != Some(best) && pending != Some(best));
    (best, reissue)
}

/// The walk of EnterBattleBunker (`0x004DFCE2..0x004DFD9B`) and
/// EnterTankBunker (`0x004DFF83..0x004E002D`): each building from the house
/// list's last entry as `(id, distance)`. One strictly nearer than the best
/// so far is asked `admits` and, admitting, becomes the best.
fn pick_nearest_admitted(
    walk: impl IntoIterator<Item = (u64, i32)>,
    mut admits: impl FnMut(u64) -> bool,
) -> Option<u64> {
    let mut best = None;
    let mut best_distance = i32::MAX;
    for (id, distance) in walk {
        if distance < best_distance && admits(id) {
            best_distance = distance;
            best = Some(id);
        }
    }
    best
}

/// The common Capture reissue predicate of EnterBattleBunker
/// (`0x004DFDBA..0x004DFDD2`) and GarrisonStructure
/// (`0x004DFF0D..0x004DFF18`): none while NavCom is the pick on Capture.
fn garrison_seek_reissues(pick: u64, nav_com: Option<NavTargetRef>, mission: MissionId) -> bool {
    let heading = nav_com == Some(NavTargetRef::object(pick));
    !(heading && mission == MissionId::from_known(MissionType::Capture))
}

/// Phobos `BuildingExt::CanGrindTechno` (`Ext/Building/Body.cpp:228..262`):
/// grinder status, absorbers, owner/alliance permissions and the two type
/// lists. The caller supplies the two objects; names match case-insensitively.
pub(crate) fn can_grind_techno(
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    building_id: u64,
    victim_id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(building) = entities.get(building_id) else {
        return false;
    };
    let Some(victim) = entities.get(victim_id) else {
        return false;
    };
    if !victim.category().is_infantry() && !victim.category().is_unit() {
        return false;
    }
    let Some(building_type) = interner.object_type(building.type_ref(), rules) else {
        return false;
    };
    if !building_type.grinding {
        return false;
    }
    // `CanGrindTechno` is Phobos' hook. With the switch off only the stock
    // owner rule remains: a grinder takes its owner's units and refuses
    // allies and enemies. Phobos' AllowOwner/AllowAllies/type-list keys are
    // its extension and stay ignored.
    let is_infantry = victim.category().is_infantry();
    if (building_type.infantry_absorb || building_type.unit_absorb)
        && (is_infantry && !building_type.infantry_absorb
            || !is_infantry && !building_type.unit_absorb)
    {
        return false;
    }
    let same_owner = building.owner() == victim.owner();
    if !rules.phobos() {
        if !same_owner {
            return false;
        }
    } else {
        if !same_owner
            && alliances.is_allied(interner, building.owner(), victim.owner())
            && !building_type.grinding_allow_allies
        {
            return false;
        }
    }
    let Some(victim_type) = interner.object_type(victim.type_ref(), rules) else {
        return false;
    };
    accepts_grind_type(building_type, victim_type, is_infantry, same_owner, rules)
}

/// Test the same type filters before and after an ownership change.
pub(crate) fn accepts_grind_type(
    building_type: &crate::rules::object_type::ObjectType,
    victim_type: &crate::rules::object_type::ObjectType,
    is_infantry: bool,
    same_owner: bool,
    rules: &RuleSet,
) -> bool {
    if (building_type.infantry_absorb || building_type.unit_absorb)
        && (is_infantry && !building_type.infantry_absorb
            || !is_infantry && !building_type.unit_absorb)
    {
        return false;
    }
    if rules.phobos() && same_owner && !building_type.grinding_allow_owner {
        return false;
    }
    if !rules.phobos() {
        return true;
    }
    let matches = |list: &[String]| {
        list.iter()
            .any(|name| name.eq_ignore_ascii_case(&victim_type.id))
    };
    if !building_type.grinding_allow_types.is_empty()
        && !matches(&building_type.grinding_allow_types)
    {
        return false;
    }
    if matches(&building_type.grinding_disallow_types) {
        return false;
    }
    true
}

/// Phobos `FootClass_FindGrinder_CheckValid` (`0x4DFB28`): a candidate whose
/// type asks for `NoQueueUpToEnter` is skipped when it has `Passengers > 0`
/// or is an Ares tunnel. The stock candidate walk still includes it first; the
/// hook only drops it before the best-candidate update.
fn no_queue_grinder_skipped(
    entities: &EntityStore,
    interner: &StringInterner,
    building_id: u64,
    rules: &RuleSet,
) -> bool {
    if !crate::sim::no_queue::building_no_queue_up_to_enter_requested(
        entities,
        interner,
        building_id,
        rules,
    ) {
        return false;
    }
    if crate::sim::ares_tunnel::is_ares_tunnel(entities, interner, building_id, rules) {
        return true;
    }
    entities
        .get(building_id)
        .and_then(|building| interner.object_type(building.type_ref(), rules))
        .is_some_and(|object| object.passengers > 0)
}

/// Phobos `FootClass_FindBioReactor_CheckValid` (`0x4DFC39`): a candidate whose
/// type asks for `NoQueueUpToEnter` is skipped when it is `Grinding=` or an
/// Ares tunnel. The hook runs after CAN_LOAD and the distance calculation.
fn no_queue_absorber_skipped(
    entities: &EntityStore,
    interner: &StringInterner,
    building_id: u64,
    rules: &RuleSet,
) -> bool {
    if !crate::sim::no_queue::building_no_queue_up_to_enter_requested(
        entities,
        interner,
        building_id,
        rules,
    ) {
        return false;
    }
    if crate::sim::ares_tunnel::is_ares_tunnel(entities, interner, building_id, rules) {
        return true;
    }
    entities
        .get(building_id)
        .and_then(|building| interner.object_type(building.type_ref(), rules))
        .is_some_and(|object| object.grinding)
}

/// Foot PutInGrinder4DFA70..4DFB6D, original Steam gamemd.
/// No radio admission, latch or reissue gate:
/// walk House+98 backwards, keep the first strict nearest, set its
/// destination, then Queue(Eaten9,0), both left for the world caller in
/// that order. Distance shares the existing port.
pub(crate) fn foot_enter_grinder(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(foot) = entities.get(id) else {
        return false;
    };
    let walk = walk_from_last(
        entities,
        terrain,
        foot,
        house_grinders(entities, interner, houses, foot.owner(), rules),
    );
    let Some(best) = pick_nearest_admitted(walk, |candidate| {
        !no_queue_grinder_skipped(entities, interner, candidate, rules)
            && can_grind_techno(entities, interner, alliances, candidate, id, rules)
    }) else {
        return false;
    };
    let _ = crate::sim::mission::authority::leave_destination_represented(
        entities,
        &mut *call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        id,
        Some(NavTargetRef::object(best)),
        rules,
        false,
    );
    call_follow_ups.push(crate::sim::world::CallFollowUp::QueueMission {
        id,
        mission: MissionType::Eaten,
        commence: false,
    });
    true
}

impl Simulation {
    /// Infantry PerCell51973C..519948 / Unit739F7D..73A234, before other
    /// building-entry arms. Unit additionally refunds cargo and its parasite.
    /// Effective Eaten and the first ground Building matching NavCom OR
    /// TarCom admit this transaction, even if its type is not Grinding.
    /// Original Steam gamemd, instruction-level reading.
    pub(crate) fn foot_per_cell_eaten(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<bool, crate::sim::world::FrameAdvanceError> {
        use crate::sim::combat::TargetKind;
        use crate::sim::movement::locomotor::MovementLayer;
        use crate::sim::world::{SimSoundEvent, UninitContext};

        let Some((foot, foot_hot)) = self.substrate.entities.get_with_hot(id) else {
            return Ok(false);
        };
        if foot_hot.mission().effective().known() != Some(MissionType::Eaten) {
            return Ok(false);
        }
        let Some(building_id) = self.substrate.occupancy.first_building_on_layer(
            foot.position.rx(),
            foot.position.ry(),
            MovementLayer::Ground,
        ) else {
            return Ok(false);
        };
        let nav_matches = foot.navigation.nav_com() == Some(NavTargetRef::object(building_id));
        if !nav_matches
            && self.substrate.entities.attack_target_of(id) != Some(TargetKind::Entity(building_id))
        {
            return Ok(false);
        }
        let building_type = self
            .substrate
            .entities
            .get(building_id)
            .and_then(|building| self.object_type(building.type_ref(), rules));
        let grinding = building_type.is_some_and(|object| object.grinding);
        let play_die_sound =
            !rules.phobos() || building_type.is_none_or(|object| object.grinding_play_die_sound);
        let unit = foot.category().is_unit();
        let coordinate = object_get_coords(
            foot,
            self.substrate.entities.on_bridge(id),
            self.map.resolved_terrain.as_ref(),
        );
        let entry_world = crate::sim::anim_class::AnimWorldCoord {
            x: coordinate.x,
            y: coordinate.y,
            z: coordinate.z,
        };
        let no_queue_enter = rules.phobos()
            && building_type.is_some_and(|object| object.passengers > 0)
            && crate::sim::no_queue::building_no_queue_up_to_enter(
                &self.substrate.entities,
                &self.interner,
                building_id,
                rules,
            );
        if no_queue_enter {
            // Phobos per-cell Eaten hooks 0x519776 / 0x739FA2: ask the
            // NoQueueUpToEnter building CAN_LOAD; ROGER enters it (after the
            // EnteredBy tag event), any other answer runs the Enter refusal.
            let roger = crate::sim::radio::receive::can_load_query(
                &self.substrate.occupancy,
                &self.substrate.entities,
                &self.interner,
                &self.house_alliances,
                &self.ares_tunnels,
                building_id,
                id,
                rules,
            ) == RadioResponse::Roger;
            if !roger {
                if unit {
                    self.unit_per_cell_enter_refused(id, rules, registry, effects);
                } else {
                    let _ = self.infantry_per_cell_enter_refused(id, rules, registry, effects)?;
                }
                return Ok(true);
            }
            let mut context = UninitContext::new(rules).with_effects(effects);
            self.dispatch_object_tag_event(building_id, 1, Some(id), None, context.reborrow());
            let arm = if unit {
                crate::sim::passenger::BoardingArm::UnitAbsorber
            } else {
                crate::sim::passenger::BoardingArm::InfantryBuilding
            };
            crate::sim::passenger::board_passenger(
                self,
                rules,
                id,
                building_id,
                arm,
                registry,
                context.effects(),
            );
            return Ok(true);
        }
        if rules.phobos()
            && grinding
            && !can_grind_techno(
                &self.substrate.entities,
                &self.interner,
                &self.house_alliances,
                building_id,
                id,
                rules,
            )
        {
            return Ok(false);
        }
        let mut context = UninitContext::new(rules).with_effects(effects);
        self.dispatch_object_tag_event(building_id, 1, Some(id), None, context.reborrow());

        //519790..519865: VoiceDie (local human only), then DieSound.
        //Playback may draw Main too, so flush before selecting the next list.
        // Phobos `Grinding.PlayDieSound=false` skips both lists (hooks
        // 0x519790 and 0x739FBC).
        if play_die_sound {
            for voice in [true, false] {
                if let Some(foot) = self.substrate.entities.get(id)
                    && let Some(object) = self.object_type(foot.type_ref(), rules)
                    && (!voice || house_is_human_player(&self.session, &self.houses, foot.owner()))
                    && let Some(sound_id) = crate::sim::combat::select_death_sound(
                        if voice {
                            &object.voice_die
                        } else {
                            &object.die_sounds
                        },
                        &mut self.main_rng,
                    )
                {
                    self.sound_events.emit(SimSoundEvent::voc_at_world_coord(
                        rules.sound_name(sound_id),
                        entry_world,
                    ));
                    context.effects().flush_sound(|| self.client_world(), rules);
                }
            }
        }
        // Infantry51986A / Unit73A0A5: the actor's refund comes first.
        // Phobos `GrinderRefundTemp::BalanceBefore` is the grinder owner's
        // balance at this point; `DoGrindingExtras` receives the delta after
        // the Ares hook, not a sum of explicit refunds. That delta includes
        // the hijacker refund and any other credit movement in the sequence.
        let grinder_owner = self
            .substrate
            .entities
            .get(building_id)
            .map(GameEntity::owner);
        let balance_before = grinder_owner
            .and_then(|owner| self.houses.get(&owner))
            .map(|house| house.economy().available_money());
        let refund = credit_grinder_refund(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &mut self.houses,
            id,
            building_id,
            rules,
        );
        raise_grinder_refund_event(self, rules, context.effects(), id, building_id, refund, 0);
        if unit {
            //73A0BC..73A13C explicitly pops two cargo levels through Foot's
            //RemoveFirstPassenger (including RemoveGunner), child before parent.
            self.grind_cargo(id, building_id, true, rules, registry, context.effects());
            //73A13E..73A18D credits the eater before suppression50 + ExitUnit.
            if let Some(eater) = self
                .substrate
                .entities
                .get(id)
                .and_then(|v| v.parasite().eater())
            {
                let refund = credit_grinder_refund(
                    &self.substrate.entities,
                    &self.interner,
                    &self.session,
                    &mut self.houses,
                    eater,
                    building_id,
                    rules,
                );
                raise_grinder_refund_event(
                    self,
                    rules,
                    context.effects(),
                    eater,
                    building_id,
                    refund,
                    2,
                );
                parasite_force_release(
                    &mut self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    self.session.binary_frame(),
                    eater,
                    crate::sim::combat::parasite::FORCED_RELEASE_SUPPRESSION_FRAMES,
                );
                self.apply_call_follow_ups(rules, context.effects());
            }
        }
        self.dispatch_object_tag_event(id, 48, Some(id), None, context.reborrow());
        // Ares 3.0 100498D0 (hook 0x5198AD) / 1004C460 (hook 0x73A1BC), first
        // in the Grinding arm: reverse engineering and the hijacker refund.
        if rules.ares_form() && grinding {
            ares_entered_grinder(
                &self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.interner,
                &self.type_tech_levels,
                &self.production,
                &self.session,
                &self.debug_tools,
                &mut self.sound_events,
                &mut self.houses,
                &self.trigger_runtime,
                &self.ext_modules,
                id,
                building_id,
                rules,
            );
            self.apply_call_follow_ups(rules, context.effects());
        }
        let balance_after = self
            .substrate
            .entities
            .get(building_id)
            .and_then(|building| self.houses.get(&building.owner()))
            .map(|house| house.economy().available_money());
        let refund_total = balance_before
            .zip(balance_after)
            .map_or(0, |(before, after)| after.saturating_sub(before));
        let custom_sound_played = rules.phobos()
            && grinding
            && self.grinding_extras(
                building_id,
                refund_total,
                entry_world,
                rules,
                registry,
                context.effects(),
            );
        if grinding
            && let Some((building, building_core)) =
                self.substrate.entities.get_with_core(building_id)
            && let Some(object) = self.object_type(building.type_ref(), rules)
        {
            let damaged = building.building_art.anim_slots()[3].map(|_| {
                crate::sim::building_art::requested_damage_state(
                    building_core.health(),
                    object.strength,
                    rules.general.condition_yellow,
                )
            });
            // Phobos `Grinding.Sound=` replaces the stock grinder sound;
            // an unset custom sound leaves `EnterGrinderSound=` in place.
            if !custom_sound_played
                && let Some(sound_id) = rules.general.enter_grinder_sound.as_deref()
                && let Some((foot, foot_status)) = self.substrate.entities.get_with_status(id)
            {
                let coordinate = object_get_coords(
                    foot,
                    foot_status.on_bridge(),
                    self.map.resolved_terrain.as_ref(),
                );
                self.sound_events.emit(SimSoundEvent::voc_at_world_coord(
                    rules.sound_name(sound_id),
                    crate::sim::anim_class::AnimWorldCoord {
                        x: coordinate.x,
                        y: coordinate.y,
                        z: coordinate.z,
                    },
                ));
                context.effects().flush_sound(|| self.client_world(), rules);
            }
            //5198CE gates the animation switch on the existing Active3
            //instance, not on the presence of a SpecialAnim declaration.
            if let Some(damaged) = damaged {
                self.clear_building_anim_slot(building_id, 3);
                self.set_building_anim_slot(building_id, 10, damaged, false, 0, rules);
            }
        }
        self.uninit_with_context(id, context);
        Ok(true)
    }

    /// The simulation's view of [`can_grind_techno`] for mission admission.
    pub(crate) fn can_grind_techno(
        &self,
        building_id: u64,
        victim_id: u64,
        rules: &RuleSet,
    ) -> bool {
        can_grind_techno(
            &self.substrate.entities,
            &self.interner,
            &self.house_alliances,
            building_id,
            victim_id,
            rules,
        )
    }

    /// Phobos `BuildingExt::DoGrindingExtras` (`Ext/Building/Body.cpp:264..290`),
    /// hooked at `0x5198B3` and `0x73A1C3`: accumulate the refund, detonate
    /// `Grinding.Weapon` on the building when its ROF and credit gate pass,
    /// then play `Grinding.Sound` at the victim's coordinates. A custom sound
    /// returns true so the caller skips stock `EnterGrinderSound`.
    fn grinding_extras(
        &mut self,
        building_id: u64,
        refund: i32,
        victim_world: crate::sim::anim_class::AnimWorldCoord,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        if !rules.phobos() {
            return false;
        }
        let Some(object_type) = self
            .substrate
            .entities
            .get(building_id)
            .and_then(|building| self.object_type(building.type_ref(), rules))
        else {
            return false;
        };
        let weapon_name = object_type.grinding_weapon.clone();
        let required_credits = object_type.grinding_weapon_required_credits;
        let custom_sound = object_type.grinding_sound.clone();
        let frame = self.session.binary_frame();
        let mut fire = None;
        if let Some(building) = self.substrate.entities.get_mut(building_id) {
            let state = &mut building.building.grinding_weapon;
            state.accumulate_refund(refund);
            if let Some(name) = weapon_name.as_deref()
                && let Some(weapon) = rules.weapon(name)
                && state.ready_to_fire(i64::from(frame), weapon.rof, required_credits)
            {
                state.record_fire(i64::from(frame));
                fire = Some(name.to_owned());
            }
        }
        if let Some(name) = fire {
            self.fire_grinding_weapon(building_id, &name, rules, registry, effects);
        }
        if let Some(sound) = custom_sound.as_deref() {
            // Phobos `BuildingExt::DoGrindingExtras` returns true after this
            // sound; the stock `EnterGrinderSound` is then skipped. The sound
            // is at the victim's coordinates, so it still plays if the grinder
            // weapon destroyed its own building first.
            self.sound_events
                .emit(crate::sim::world::SimSoundEvent::voc_at_world_coord(
                    rules.sound_name(sound),
                    victim_world,
                ));
            effects.flush_sound(|| self.client_world(), rules);
            return true;
        }
        false
    }

    /// `TechnoExt::FireWeaponAtSelf` (`Ext/Techno/WeaponHelpers.cpp:104..107`):
    /// `WeaponTypeExt::DetonateAt(weapon, pThis, pThis)` builds a bullet at
    /// the object and detonates it there at once.
    fn fire_grinding_weapon(
        &mut self,
        building_id: u64,
        weapon_name: &str,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(weapon) = rules.weapon(weapon_name) else {
            return;
        };
        let Some(warhead_name) = weapon.warhead.as_deref() else {
            return;
        };
        let Some((building, building_status)) =
            self.substrate.entities.get_with_status(building_id)
        else {
            return;
        };
        let impact = object_get_coords(
            building,
            building_status.on_bridge(),
            self.map.resolved_terrain.as_ref(),
        );
        let owner = building.owner();
        let warhead_ref = self.interner.intern(warhead_name);
        let weapon_ref = self.interner.intern(&weapon.id);
        let projectile = weapon
            .projectile
            .as_deref()
            .map(|name| self.interner.intern(name));
        let detonation = crate::sim::projectile::ProjectileDetonation {
            projectile_id: building_id,
            source_id: building_id,
            target: crate::sim::projectile::ProjectileTarget::Entity(building_id),
            impact: crate::sim::projectile::ProjectileCoord::new(impact.x, impact.y, impact.z),
            payload: crate::sim::projectile::ProjectilePayload::new(
                weapon.damage,
                warhead_ref,
                projectile,
                weapon.bright,
            )
            .with_installed_weapon(Some(weapon_ref))
            .with_source_house(Some(owner)),
            reason: crate::sim::projectile::ProjectileDetonationReason::GrindingWeapon,
        };
        self.commit_projectile_detonations(rules, registry, &[detonation], effects);
    }
}

/// Refund reads the victim's current house; income goes to the building's
/// current house (51986A..519874 /73A0A5..73A0B7). Re-read after callbacks.
fn credit_grinder_refund(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &mut Houses,
    victim: u64,
    building: u64,
    rules: &RuleSet,
) -> i32 {
    if let Some(refund) =
        crate::sim::production::techno_refund(entities, interner, session, &*houses, rules, victim)
        && let Some(owner) = entities.get(building).map(GameEntity::owner)
    {
        crate::sim::credit_income::add_credits(&mut *houses, owner, refund);
        return refund;
    }
    0
}

/// Raise the exact GrinderRefund execution receipt at the native refund
/// credit site (`credit_grinder_refund` returned `refund`). A zero refund
/// performs no wallet change and raises no event; failed entry never reaches
/// this helper. `source` is 0 main victim, 1 cargo, 2 parasite.
fn raise_grinder_refund_event(
    sim: &mut Simulation,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
    victim: u64,
    building: u64,
    refund: i32,
    source: i64,
) {
    if refund == 0 {
        return;
    }
    let Some(owner) = sim.entities().get(building).map(GameEntity::owner) else {
        return;
    };
    let Some(house) = sim
        .houses()
        .index_of(owner)
        .and_then(|index| u32::try_from(index).ok())
    else {
        return;
    };
    let Some(name) = sim
        .entities()
        .get(victim)
        .and_then(|entity| sim.interner.try_resolve(entity.type_ref()))
    else {
        return;
    };
    let Some(handle) = rules.type_handle(name) else {
        return;
    };
    let Ok(type_id) = i32::try_from(handle.0) else {
        return;
    };
    sim.raise_module_event(
        rules,
        effects,
        crate::sim::ext_modules::ModuleEvent {
            house: Some(house),
            value: i64::from(refund),
            value2: source,
            id: type_id,
            ..crate::sim::ext_modules::ModuleEvent::new(
                vera20k_wasm_ext_abi::triggers::EVENT_GRINDER_REFUND,
                victim,
            )
        },
    );
}

impl Simulation {
    fn grind_cargo(
        &mut self,
        transport: u64,
        building: u64,
        include_nested: bool,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        use crate::sim::passenger::{DepartureRoute, depart_cargo_head};
        while self
            .substrate
            .entities
            .get(transport)
            .and_then(|e| e.passenger_role().cargo())
            .is_some_and(|cargo| !cargo.is_empty())
        {
            let removed = depart_cargo_head(
                self,
                rules,
                transport,
                DepartureRoute::Vehicle,
                |sim, passenger, effects| {
                    if include_nested {
                        sim.grind_cargo(passenger, building, false, rules, registry, effects);
                    }
                    let refund = credit_grinder_refund(
                        &sim.substrate.entities,
                        &sim.interner,
                        &sim.session,
                        &mut sim.houses,
                        passenger,
                        building,
                        rules,
                    );
                    raise_grinder_refund_event(sim, rules, effects, passenger, building, refund, 1);
                    sim.uninit_with_context(
                        passenger,
                        crate::sim::world::UninitContext::new(rules).with_effects(effects),
                    );
                    Ok(())
                },
                effects,
            );
            if removed.is_err() {
                break;
            }
        }
    }

    /// Bio Reactor Unload's `IsHuman` gate (`House+0x1EC` at `0x0044DBE6`) and
    /// passenger latch clear. Computer-owned passengers retain the seek byte.
    pub(crate) fn clear_human_absorber_seek_on_unload(
        substrate: &mut ObjectSubstrate,
        houses: &Houses,
        stable_id: u64,
    ) {
        let Some(owner) = substrate.entities.get(stable_id).map(GameEntity::owner) else {
            return;
        };
        if houses.get(&owner).is_some_and(|house| house.is_human())
            && let Some(passenger) = substrate.entities.get_mut(stable_id)
        {
            passenger.seldom.building_entry.clear_absorber_seek();
        }
    }
}

/// `FootClass::EnterBioReactor @ 0x004DFB70`. Each of the house's
/// absorbers (House+0xB0, [`house_absorbers`]), from the last, is
/// asked CAN_LOAD (vt+0x278, `0x004DFBB9`); of those answering ROGER the
/// first strictly nearest is taken. With none the latch clears and the
/// answer is false. With one the latch sets and, unless the Foot's first
/// radio contact or its pending entry (`+0x500`) is that absorber
/// already, it queues Enter (vt+0x1E8(7, 0)) and takes the absorber as
/// its destination (vt+0x480(absorber, 1)); the answer is true.
pub(crate) fn foot_enter_bio_reactor(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_tunnels: &AresTunnels,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(owner) = substrate.entities.get(id).map(GameEntity::owner) else {
        return false;
    };
    let absorbers = house_absorbers(&substrate.entities, interner, houses, owner, rules);
    let mut candidates = Vec::with_capacity(absorbers.len());
    for &absorber in absorbers.iter().rev() {
        let admitted = crate::sim::radio::transmit_object_message(
            &mut *substrate,
            interner,
            alliances,
            houses,
            ares_tunnels,
            terrain_objects,
            resolved_terrain,
            session.binary_frame(),
            &mut *lifecycle_test_events,
            id,
            absorber,
            crate::sim::radio::RadioMessage::CanEnter,
            crate::sim::radio::RadioPayload::default(),
            rules,
        ) == RadioResponse::Roger;
        let roger =
            admitted && !no_queue_absorber_skipped(&substrate.entities, interner, absorber, rules);
        let distance = match (
            substrate.entities.get_with_status(id),
            substrate.entities.get_with_status(absorber),
        ) {
            (Some((foot, foot_status)), Some((building, building_status))) if admitted => {
                // Distance's arithmetic between the two GetCoords (vt+0x48),
                // inlined without its building trim (`0x004DFBC4..0x004DFC30`).
                let terrain = resolved_terrain;
                let from = object_get_coords(foot, foot_status.on_bridge(), terrain);
                let to = object_get_coords(building, building_status.on_bridge(), terrain);
                object_distance([from.x, from.y, from.z], [to.x, to.y, to.z], None)
            }
            _ => i32::MAX,
        };
        candidates.push((absorber, roger, distance));
    }
    let Some(foot) = substrate.entities.get_mut(id) else {
        return false;
    };
    let (best, reissue) = pick_bio_reactor(
        candidates,
        foot.seldom.radio_contacts.slot(0),
        foot.pending_entry(),
    );
    foot.seldom.building_entry.seek_absorber(best.is_some());
    let Some(best) = best else {
        return false;
    };
    if !reissue {
        return true;
    }
    let now = session.binary_frame();
    let mission = if crate::sim::no_queue::building_no_queue_up_to_enter(
        &substrate.entities,
        interner,
        best,
        rules,
    ) {
        MissionType::Eaten
    } else {
        MissionType::Enter
    };
    let _ = mission_queue_exact(
        &substrate.occupancy,
        &mut substrate.entities,
        &mut substrate.miners,
        interner,
        houses,
        resolved_terrain,
        session.binary_frame(),
        id,
        MissionId::from_known(mission),
        if rules.phobos() { 1 } else { 0 },
        now,
        &LiveReadyInputProvider { rules },
    );
    let _ = leave_destination_represented(
        &substrate.entities,
        &mut substrate.call_follow_ups,
        &substrate.voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        resolved_terrain,
        overlays,
        id,
        Some(NavTargetRef::object(best)),
        rules,
        false,
    );
    true
}

/// `FootClass::EnterBattleBunker @ 0x004DFCB0`. The house's occupiable
/// buildings (House+0xE0, [`house_occupiables`]) are walked from
/// the last ([`pick_nearest_admitted`]); a nearer one is asked
/// `BuildingClass::CanBeOccupiedBy` with the Foot when it is infantry,
/// else NULL, which refuses
/// ([`crate::sim::passenger::building_can_be_occupied_by`]). With none
/// the latch clears and the answer is false. With one the latch sets
/// and, unless [`garrison_seek_reissues`] says otherwise, the Foot takes
/// the building as its destination (vt+0x480(pick, 1)) and queues
/// Capture to commence now (vt+0x1E8(8, 1)), both left for the world
/// caller in that order; the answer is true.
pub(crate) fn foot_enter_battle_bunker(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(foot) = entities.get(id) else {
        return false;
    };
    let walk = walk_from_last(
        &*entities,
        terrain,
        foot,
        house_occupiables(&*entities, interner, houses, foot.owner(), rules),
    );
    let best = pick_nearest_admitted(walk, |building| {
        crate::sim::passenger::building_can_be_occupied_by(
            playfield_bounds,
            &*entities,
            interner,
            type_tech_levels,
            alliances,
            houses,
            terrain,
            rules,
            building,
            id,
        )
    });
    let Some((foot, mission)) = entities.get_mut_with_mission(id) else {
        return false;
    };
    foot.seldom.building_entry.seek_occupiable(best.is_some());
    let Some(best) = best else {
        return false;
    };
    if !garrison_seek_reissues(best, foot.navigation.nav_com(), mission.current()) {
        return true;
    }
    let _ = crate::sim::mission::authority::leave_destination_represented(
        &*entities,
        &mut *call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        id,
        Some(NavTargetRef::object(best)),
        rules,
        false,
    );
    call_follow_ups.push(crate::sim::world::CallFollowUp::QueueMission {
        id,
        mission: MissionType::Capture,
        commence: true,
    });
    true
}

/// Foot GarrisonStructure(vt+0x34C), original4DFE00..4DFF3F in Steam gamemd.
/// Admission457CE0 precedes each distance read;
/// reverse Building registration order and strict comparison keep the
/// later constructed building on a tie. This uses the shared admission,
/// GetCoords, distance, destination, mission and occupy-latch owners.
pub(crate) fn foot_enter_nearest_occupiable(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    map: &WorldMap,
    id: u64,
    rules: &RuleSet,
) -> bool {
    // Installed Ares Foot4DFE00 hook10049130 redirects only Ext+B0.
    if rules.ares_form()
        && entities
            .get(id)
            .is_some_and(|foot| foot.seldom.ares.vehicle_driver.vehicle_seek())
    {
        let found = ares_enter_nearest_vehicle(
            &mut *entities,
            &mut *call_follow_ups,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            alliances,
            houses,
            map.resolved_terrain.as_ref(),
            map.overlay_grid.as_ref(),
            id,
            rules,
        );
        return found;
    }
    let mut best = None;
    let mut best_distance = i32::MAX;
    // EntityStore's monotonic construction registry includes dead/limbo
    // objects.457CE0 owns admission; do not add an alive or limbo gate.
    for (building_id, building) in entities.iter_sorted().rev() {
        if !building.category().is_structure()
            || !crate::sim::passenger::building_can_be_occupied_by(
                playfield_bounds,
                &*entities,
                interner,
                type_tech_levels,
                alliances,
                houses,
                map.resolved_terrain.as_ref(),
                rules,
                building_id,
                id,
            )
        {
            continue;
        }
        let Some((foot, foot_status)) = entities.get_with_status(id) else {
            return false;
        };
        let terrain = map.resolved_terrain.as_ref();
        let from = object_get_coords(foot, foot_status.on_bridge(), terrain);
        let to = object_get_coords(building, entities.on_bridge(building_id), terrain);
        let distance = object_distance([from.x, from.y, from.z], [to.x, to.y, to.z], None);
        if distance < best_distance {
            best = Some(building_id);
            best_distance = distance;
        }
    }
    let Some((foot, mission)) = entities.get_mut_with_mission(id) else {
        return false;
    };
    foot.seldom
        .building_entry
        .set_nearest_occupiable_seek(best.is_some());
    let Some(best) = best else {
        return false;
    };
    if !garrison_seek_reissues(best, foot.navigation.nav_com(), mission.current()) {
        return true;
    }
    let _ = crate::sim::mission::authority::leave_destination_represented(
        &*entities,
        &mut *call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        map.resolved_terrain.as_ref(),
        map.overlay_grid.as_ref(),
        id,
        Some(NavTargetRef::object(best)),
        rules,
        false,
    );
    call_follow_ups.push(crate::sim::world::CallFollowUp::QueueMission {
        id,
        mission: MissionType::Capture,
        commence: true,
    });
    true
}

impl Simulation {
    /// `FootClass::EnterTankBunker @ 0x004DFF40`. A Foot that
    /// [`can_auto_deploy_here`] admits (`0x0070FB50`, called at
    /// `0x004DFF4F`) walks its house's tank bunkers (House+0xC8,
    /// [`Self::house_bunkers`]) from the last ([`pick_nearest_admitted`]); a
    /// nearer one is taken when its first radio contact (`0x0065AD30(0)`)
    /// and its occupant (`+0x2E4`) are both empty. With none the answer is
    /// false. With one the Foot takes the bunker as its destination
    /// (vt+0x480(bunker, 1)), sends it HELLO (vt+0x278(2, bunker)) and
    /// queues Enter to commence now (vt+0x1E8(7, 1)); the answer is true.
    /// Unlike the other two seeks it keeps no latch and has no reissue test.
    pub fn foot_enter_tank_bunker(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        if !can_auto_deploy_here(&self.substrate.entities, &self.interner, id, rules) {
            return false;
        }
        let Some(foot) = self.substrate.entities.get(id) else {
            return false;
        };
        let walk = walk_from_last(
            &self.substrate.entities,
            self.map.resolved_terrain.as_ref(),
            foot,
            house_bunkers(
                &self.substrate.entities,
                &self.interner,
                &self.houses,
                foot.owner(),
                rules,
            ),
        );
        let best = pick_nearest_admitted(walk, |bunker| {
            self.substrate.entities.get(bunker).is_some_and(|bunker| {
                bunker.seldom.radio_contacts.slot(0).is_none() && bunker.bunker.occupant().is_none()
            })
        });
        let Some(best) = best else {
            return false;
        };
        let _ = self.assign_destination_represented(
            id,
            Some(NavTargetRef::object(best)),
            rules,
            effects,
        );
        crate::sim::radio::transmit_object_message(
            &mut self.substrate,
            &self.interner,
            &self.house_alliances,
            &self.houses,
            &self.ares_tunnels,
            &self.terrain_objects,
            self.map.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            &mut self.lifecycle_test_events,
            id,
            best,
            RadioMessage::Hello,
            RadioPayload::default(),
            rules,
        );
        let now = self.session.binary_frame();
        let _ = mission_queue_exact(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &mut self.substrate.miners,
            &self.interner,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            id,
            MissionId::from_known(MissionType::Enter),
            1,
            now,
            &LiveReadyInputProvider { rules },
        );
        true
    }
}

/// The walk of EnterBattleBunker and EnterTankBunker: `buildings` from
/// the last entry, each with Distance's arithmetic between the two
/// GetCoords (vt+0x48), inlined without its building trim
/// (`0x004DFCF2..0x004DFD62`, `0x004DFF94..0x004E0003`).
fn walk_from_last(
    entities: &EntityStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    foot: &GameEntity,
    buildings: Vec<u64>,
) -> Vec<(u64, i32)> {
    let terrain = resolved_terrain;
    let from = object_get_coords(foot, entities.on_bridge(foot.stable_id()), terrain);
    buildings
        .into_iter()
        .rev()
        .map(|building| {
            let distance =
                entities
                    .get_with_status(building)
                    .map_or(i32::MAX, |(entity, status)| {
                        let to = object_get_coords(entity, status.on_bridge(), terrain);
                        object_distance([from.x, from.y, from.z], [to.x, to.y, to.z], None)
                    });
            (building, distance)
        })
        .collect()
}

/// Sets `+0x690` as a seek that found an occupiable building would.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn set_should_enter_occupiable_for_test(entity: &mut GameEntity, value: bool) {
    entity.seldom.building_entry.seek_occupiable(value);
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn set_should_enter_nearest_occupiable_for_test(entity: &mut GameEntity, value: bool) {
    entity
        .seldom
        .building_entry
        .set_nearest_occupiable_seek(value);
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "building_entry_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_a_b))]
#[path = "grinder_tests.rs"]
mod grinder_tests;
