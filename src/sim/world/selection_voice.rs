//! Techno selection and committed-order voice requests share the existing
//! process Main RNG with terrain variants and the other sound producers.
//!
//! Native: TechnoSelect6FBFA0, VoiceSelect708EB0, VoiceMove708FC0, VoiceAttack7090A0,
//! QueueMegaMission6FFBE0's default VoiceSpecialAttack6FFD42, and shared
//! QueueVoice708D90. Executed comparisons: input_oracle/selection_navigation
//! and spatial_oracle/{allied_object_action,attack_order_voice} under tools/.
//! Main886B88 is excluded from lockstep hashes and snapshot bytes. Fresh
//! loading advances it before gameplay; in-scenario restore retains its live
//! continuation through `retain_process_state_for_load`.
//!
//! VoiceSelect708EB5 checks the existing SlaveOwner+2DC before choosing
//! type+430, then the deactivated latch +1C8 (708EFD, `sim::powered_unit`)
//! before type+44C, instead of the normal+414 list. All three use this one
//! owner; a click can select an offline Robot Tank (Select5F4520 does not
//! test +1C8), so its line is reachable. The simulation draws its own Main
//! generator through `&mut`; the app's audio service draws the process cell
//! (`install_fresh_process_main`). These selection controls alone do not
//! establish its device/queue behavior.

use super::Simulation;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::bomb::BombList;
use crate::sim::combat::phobos_multiweapon::{
    WeaponSelectionWorld, select_weapon_index_against_in_query_with_world,
};
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::world_orders::control_projection;

#[cfg(all(test, tests_sim_world_p_s))]
#[path = "selection_voice_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_world_p_s))]
#[path = "order_voice_tests.rs"]
mod order_tests;

impl Simulation {
    /// TechnoSelect6FBFA0 admits VoiceSelect only for House50B6F0 or
    /// HouseType+1A6 (MultiplayPassive), and only while the caller's selection
    /// voice latch is enabled (6FBFE9..6FC018). Rejection consumes no draw.
    /// Delegated matches substitute local tactical authority for House50B6F0.
    /// The returned registered sound name is a presentation request; this
    /// operation changes only the existing process Main cursor.
    pub fn selection_voice_request<'a>(
        &mut self,
        rules: &'a RuleSet,
        entity_id: u64,
        voices_enabled: bool,
    ) -> Option<&'a str> {
        selection_voice_request(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &mut self.main_rng,
            &self.houses,
            rules,
            entity_id,
            voices_enabled,
        )
    }
}

/// TechnoSelect6FBFA0 admits VoiceSelect only for House50B6F0 or
/// HouseType+1A6 (MultiplayPassive), and only while the caller's selection
/// voice latch is enabled (6FBFE9..6FC018). Rejection consumes no draw.
/// Delegated matches substitute local tactical authority for House50B6F0.
/// The returned registered sound name is a presentation request; this
/// operation changes only the existing process Main cursor.
pub fn selection_voice_request<'a>(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    main_rng: &mut SimRng,
    houses: &Houses,
    rules: &'a RuleSet,
    entity_id: u64,
    voices_enabled: bool,
) -> Option<&'a str> {
    let (entity, status) = entities.get_with_status(entity_id)?;
    let audible_owner = control_projection(session, houses).can_order(entity.owner());
    let passive = houses
        .get(&entity.owner())
        .is_some_and(|house| house.multiplay_passive());
    if !voices_enabled || (!audible_owner && !passive) {
        return None;
    }
    let object = interner.object_type(entity.type_ref(), rules)?;
    let voices = if entity.seldom.slave.owner().is_some() {
        &object.voice_select_enslaved
    } else if status.is_offline() {
        &object.voice_select_deactivated
    } else {
        &object.voice_select
    };
    voice_request_from_list(main_rng, voices, voices_enabled, audible_owner)
}

impl Simulation {
    /// QueueMegaMission6FFCBD..6FFDA5 chooses the committed order's voice
    /// only while its enable latch is set. QueueVoice708D90 applies the
    /// human-House gate after the reached voice function chooses a sound.
    /// Capture708DC0 falls to Enter709020, which falls to Move708FC0;
    /// Harvest709060 also falls to Move when its scalar slot is absent.
    ///
    /// VoiceAttack7090A0 consumes the committed attack target before event
    /// encoding, independently of the actor's old TarCom or UI hover.
    /// VoiceMove708FC0 consumes the full fixed-catalog list retained by the
    /// existing type-processing owner, including Enter/Capture/Harvest fallback.
    pub fn order_voice_request<'a>(
        &mut self,
        rules: &'a RuleSet,
        entity_id: u64,
        voice_field: &str,
        target: Option<crate::sim::combat::TargetKind>,
        voices_enabled: bool,
    ) -> Option<&'a str> {
        // Phobos `AircraftTypeExt::VoicePickup`: a Carryall ordered onto a
        // vehicle queues this single cue instead of VoiceMove708FC0's list
        // draw (hook 0x708FC0 skips to 0x709015). The accepted Tote action
        // owns the Ares/factory gates; QueueVoice's gates still apply.
        if voice_field == "VoiceMove"
            && rules.phobos()
            && let Some(entity) = self.substrate.entities.get(entity_id)
            && let Some(crate::sim::combat::TargetKind::Entity(target_id)) = target
            && matches!(
                crate::sim::aircraft::carryall::carryall_tote_action(
                    &self.substrate.occupancy,
                    &self.substrate.entities,
                    &self.interner,
                    &self.session,
                    &self.house_alliances,
                    &self.houses,
                    entity_id,
                    target_id,
                    rules,
                ),
                Some(crate::sim::aircraft::carryall::CarryallTote::Tote)
            )
            && let Some(sound) = self
                .interner
                .object_type(entity.type_ref(), rules)
                .and_then(|object| object.voice_pickup())
        {
            let audible_owner =
                control_projection(&self.session, &self.houses).can_order(entity.owner());
            return Simulation::queue_voice_request(Some(sound), voices_enabled, audible_owner);
        }
        order_voice_request_inner(
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &mut self.main_rng,
            &self.house_alliances,
            &self.houses,
            Some(&self.bombs),
            Some(&self.substrate.occupancy),
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            rules,
            entity_id,
            voice_field,
            target,
            voices_enabled,
        )
    }
}

/// QueueMegaMission6FFCBD..6FFDA5 chooses the committed order's voice
/// only while its enable latch is set. QueueVoice708D90 applies the
/// human-House gate after the reached voice function chooses a sound.
/// Capture708DC0 falls to Enter709020, which falls to Move708FC0;
/// Harvest709060 also falls to Move when its scalar slot is absent.
///
/// VoiceAttack7090A0 consumes the committed attack target before event
/// encoding, independently of the actor's old TarCom or UI hover.
/// VoiceMove708FC0 consumes the full fixed-catalog list retained by the
/// existing type-processing owner, including Enter/Capture/Harvest fallback.
#[cfg_attr(not(test), allow(dead_code))]
pub fn order_voice_request<'a>(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    main_rng: &mut SimRng,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    rules: &'a RuleSet,
    entity_id: u64,
    voice_field: &str,
    target: Option<crate::sim::combat::TargetKind>,
    voices_enabled: bool,
) -> Option<&'a str> {
    order_voice_request_inner(
        entities,
        interner,
        terrain_objects,
        session,
        main_rng,
        alliances,
        houses,
        None,
        None,
        terrain,
        overlays,
        rules,
        entity_id,
        voice_field,
        target,
        voices_enabled,
    )
}

#[allow(clippy::too_many_arguments)]
fn order_voice_request_inner<'a>(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    main_rng: &mut SimRng,
    alliances: &HouseAlliances,
    houses: &Houses,
    bombs: Option<&BombList>,
    occupancy: Option<&OccupancyGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    rules: &'a RuleSet,
    entity_id: u64,
    voice_field: &str,
    target: Option<crate::sim::combat::TargetKind>,
    voices_enabled: bool,
) -> Option<&'a str> {
    if !voices_enabled {
        return None;
    }
    if voice_field == "VoiceAttack" {
        return attack_voice_request(
            entities,
            interner,
            terrain_objects,
            session,
            main_rng,
            alliances,
            houses,
            bombs,
            occupancy,
            terrain,
            overlays,
            rules,
            entity_id,
            target,
            voices_enabled,
        );
    }
    let entity = entities.get(entity_id)?;
    let audible_owner = control_projection(session, houses).can_order(entity.owner());
    let object = interner.object_type(entity.type_ref(), rules)?;
    // 6FFD42's default arm, including AreaGuard and Sabotage. Caller
    // loops own suppression of later actors; this owner spends only Main.
    if voice_field == "VoiceSpecialAttack" {
        if rules.phobos()
            && let Some(crate::sim::combat::TargetKind::Entity(target_id)) = target
            && let Some(actor) = entities.get(entity_id)
            && let Some(building) = entities.get(target_id)
            && let Some(target_object) = interner.object_type(building.type_ref(), rules)
            && building.category() == crate::map::entities::EntityCategory::Structure
            && !target_object.grinding
            && target_object.passengers > 0
            && target_object.phobos_no_queue_up_to_enter(rules)
            && !crate::sim::ares_tunnel::is_ares_tunnel(entities, interner, target_id, rules)
            && match actor.category() {
                crate::map::entities::EntityCategory::Infantry => target_object.infantry_absorb,
                crate::map::entities::EntityCategory::Unit => target_object.unit_absorb,
                _ => false,
            }
        {
            // Phobos 0x6FFD4C: an Eaten order into a NoQueueUpToEnter
            // absorber building speaks VoiceEnter (falling back to the
            // VoiceMove list) instead of VoiceSpecialAttack.
            if let Some(sound) = object.voice_enter() {
                return crate::sim::world::Simulation::queue_voice_request(
                    Some(sound),
                    voices_enabled,
                    audible_owner,
                );
            }
            return voice_request_from_list(
                main_rng,
                object.voice_move(),
                voices_enabled,
                audible_owner,
            );
        }
        return voice_request_from_list(
            main_rng,
            &object.voice_special_attack,
            voices_enabled,
            audible_owner,
        );
    }
    let scalar = match voice_field {
        "VoiceMove" => None,
        "VoiceHarvest" => object.voice_harvest(),
        "VoiceEnter" => object.voice_enter(),
        "VoiceCapture" => object.voice_capture().or(object.voice_enter()),
        _ => return None,
    };
    if let Some(sound) = scalar {
        return crate::sim::world::Simulation::queue_voice_request(
            Some(sound),
            voices_enabled,
            audible_owner,
        );
    }
    // VoiceMove708FD6..70900C: every nonempty list, including a
    // singleton, spends one raw Main65C780 draw before
    // QueueVoice's enable/House rejection. The caller enable gate above
    // instead prevents reaching VoiceMove at all (6FFCBD..6FFCCB).
    voice_request_from_list(main_rng, object.voice_move(), voices_enabled, audible_owner)
}

/// VoiceAttack7090A0 through the existing SelectWeapon/GetWeapon,
/// raw Veterancy750010, type/General sound readers and Main/QueueVoice
/// owners. Original executions: spatial_oracle/attack_order_voice.json.
/// A reached list still draws before QueueVoice rejects disabled/nonhuman
/// requests; QueueMegaMission's earlier enable gate is owned above.
fn attack_voice_request<'a>(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    main_rng: &mut SimRng,
    alliances: &HouseAlliances,
    houses: &Houses,
    bombs: Option<&BombList>,
    occupancy: Option<&OccupancyGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    rules: &'a RuleSet,
    entity_id: u64,
    target: Option<crate::sim::combat::TargetKind>,
    voices_enabled: bool,
) -> Option<&'a str> {
    use crate::map::resolved_terrain::NativeCellQuery;
    use crate::sim::combat::{combat_weapon, veterancy};

    let (slot, entity) = entities.get_in_hot_slot(entity_id)?;
    let audible_owner = control_projection(session, houses).can_order(entity.owner());
    let object = interner.object_type(entity.type_ref(), rules)?;
    // Input-time selection keeps the shared fallback Cell unchanged.
    let cells = terrain.map(NativeCellQuery::isolated);
    let selection_world = bombs.map(|bombs| WeaponSelectionWorld {
        houses,
        bombs,
        occupancy,
    });
    let index = select_weapon_index_against_in_query_with_world(
        rules,
        entity,
        object,
        &combat_weapon::attacker_facts_with_gattling_stage(
            entity,
            entities.mission_at(slot),
            object,
            entities.gattling_at(slot).stage(),
        ),
        target.as_ref(),
        entities,
        terrain_objects,
        overlays,
        session.binary_frame(),
        interner,
        cells.as_ref(),
        Some(alliances),
        selection_world.as_ref(),
    )?;
    // GetWeapon(-1) returns a NULL slot, which7090C0 dereferences before
    // any voice or draw (`DeployFireWeapon=-1` on a deployed unit reaches
    // it). VERA plays no attack voice there. A valid slot containing a
    // NULL weapon is distinct and continues to the ordinary override/list
    // logic.
    if index == -1 {
        return None;
    }
    let weapon = combat_weapon::get_weapon_against(
        entity, object, index, &*entities, rules, interner, target,
    );
    // Phobos hook 0x7090A0 replaces native VoiceAttack: a repairing
    // weapon's voice first, then `VoiceWeaponNAttack` /
    // `VoiceEliteWeaponNAttack`, then the primary/secondary override chosen
    // by `IsSecondary`, then the random VoiceAttack list.
    if rules.phobos() {
        let set = |voice: Option<&'a str>| voice.filter(|voice| !voice.is_empty());
        let elite = veterancy::raw_is_elite(entity.veterancy.raw());
        let repair = weapon.is_some_and(|weapon| weapon.damage < 0);
        let repair_voice = repair
            .then(|| {
                set(object.phobos_voice_ifv_repair()).or_else(|| {
                    (object.id == "FV")
                        .then(|| set(rules.general.voice_ifv_repair()))
                        .flatten()
                })
            })
            .flatten();
        let voice = repair_voice
            .or_else(|| set(object.voice_weapon_attack(index, elite)))
            .or_else(|| set(object.phobos_voice_attack_override(rules, index, elite)));
        if let Some(sound) = voice {
            return crate::sim::world::Simulation::queue_voice_request(
                Some(sound),
                voices_enabled,
                audible_owner,
            );
        }
        let voices = object.voice_attack();
        if voices.is_empty() {
            return None;
        }
        let index = main_rng.next_range_i32_inclusive(0, voices.len() as i32 - 1);
        return crate::sim::world::Simulation::queue_voice_request(
            voices.get(index as usize).map(String::as_str),
            voices_enabled,
            audible_owner,
        );
    }
    // Ares 3.0 TechnoClass_SelectFiringVoice (1004B1D0, hook 0x7090A8):
    // a repairing weapon takes `VoiceRepair`, else the case-sensitive
    // `FV` VoiceIFVRepair; then the rank's slot override, an elite one
    // falling back to the rookie one; then a `RandomRanged(0, n - 1)`
    // Main draw over VoiceAttack. Each unset tier falls through.
    if rules.ares() {
        let set = |voice: Option<&'a str>| voice.filter(|voice| !voice.is_empty());
        let repair = weapon.is_some_and(|weapon| weapon.damage < 0);
        let voice = repair
            .then(|| {
                set(object.ares_voice_repair()).or_else(|| {
                    (object.id == "FV")
                        .then(|| set(rules.general.voice_ifv_repair()))
                        .flatten()
                })
            })
            .flatten()
            .or_else(|| {
                veterancy::raw_is_elite(entity.veterancy.raw())
                    .then(|| set(object.voice_attack_override(index, true)))
                    .flatten()
            })
            .or_else(|| set(object.voice_attack_override(index, false)));
        if let Some(sound) = voice {
            return crate::sim::world::Simulation::queue_voice_request(
                Some(sound),
                voices_enabled,
                audible_owner,
            );
        }
        let voices = object.voice_attack();
        if voices.is_empty() {
            return None;
        }
        let index = main_rng.next_range_i32_inclusive(0, voices.len() as i32 - 1);
        return crate::sim::world::Simulation::queue_voice_request(
            voices.get(index as usize).map(String::as_str),
            voices_enabled,
            audible_owner,
        );
    }
    let scalar =
        if weapon.is_some_and(|weapon| weapon.damage < 0) && object.id.eq_ignore_ascii_case("FV") {
            //7090D0..7090EB: native literal FV, MatchesTypeID5F3E50/410A40.
            // This jumps past all four overrides even when Rules+230 is -1.
            rules.general.voice_ifv_repair()
        } else {
            object.voice_attack_override(index, veterancy::raw_is_elite(entity.veterancy.raw()))
        };
    if let Some(sound) = scalar {
        return crate::sim::world::Simulation::queue_voice_request(
            Some(sound),
            voices_enabled,
            audible_owner,
        );
    }
    //70918D..7091C4: unsigned raw draw/modulo, including a singleton.
    voice_request_from_list(
        main_rng,
        object.voice_attack(),
        voices_enabled,
        audible_owner,
    )
}

impl Simulation {
    /// QueueVoice708D90's sole admission predicate. The caller owns any list
    /// draw and owner projection; the audio owner alone retains the pending
    /// and playing slots. Scalar requests consume no random draw.
    fn queue_voice_request(
        sound: Option<&str>,
        voices_enabled: bool,
        audible_owner: bool,
    ) -> Option<&str> {
        sound.filter(|sound| voices_enabled && audible_owner && !sound.is_empty())
    }

    /// Building459C20's resource-Archive override, then common
    /// VoiceDeploy708E00. The resource branch returns before the suppression
    /// test/clear. Common infantry522510 deployment chooses +594 instead of
    /// +590; a missing slot stays silent, with no fallback or Main draw.
    /// Source: tools/input_oracle/slave_miner_pack_voice.{json,meta.json};
    /// original gamemd.
    pub fn deploy_voice_request<'a>(
        &mut self,
        rules: &'a RuleSet,
        entity_id: u64,
        voices_enabled: bool,
    ) -> Option<&'a str> {
        deploy_voice_request(
            &mut self.substrate.entities,
            &self.interner,
            &self.session,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            rules,
            entity_id,
            voices_enabled,
        )
    }
}

/// Building459C20's resource-Archive override, then common
/// VoiceDeploy708E00. The resource branch returns before the suppression
/// test/clear. Common infantry522510 deployment chooses +594 instead of
/// +590; a missing slot stays silent, with no fallback or Main draw.
/// Source: tools/input_oracle/slave_miner_pack_voice.{json,meta.json};
/// original gamemd.
pub fn deploy_voice_request<'a>(
    entities: &mut EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    rules: &'a RuleSet,
    entity_id: u64,
    voices_enabled: bool,
) -> Option<&'a str> {
    use crate::sim::combat::TargetKind;

    let entity = entities.get(entity_id)?;
    let audible_owner = control_projection(session, houses).can_order(entity.owner());
    let object = interner.object_type(entity.type_ref(), rules)?;
    if entity.category().is_structure()
        && object.resource_gatherer
        && object.resource_destination
        && let Some(TargetKind::Cell(x, y)) = entity.archive_target()
        && crate::sim::miner::ore_scan::cell_is_tiberium_land(
            terrain,
            overlays,
            Some(rules.overlay_registry()),
            (x, y),
        )
        && let Some(sound) = object.voice_harvest()
    {
        return crate::sim::world::Simulation::queue_voice_request(
            Some(sound),
            voices_enabled,
            audible_owner,
        );
    }
    let request = if entity.deploy_voice_suppressed() {
        None
    } else {
        let sound = if entity.category().is_infantry() && entity.is_deployed() {
            object.voice_undeploy()
        } else {
            object.voice_deploy()
        };
        crate::sim::world::Simulation::queue_voice_request(sound, voices_enabled, audible_owner)
    };
    entities
        .get_mut(entity_id)?
        .seldom
        .suppress_deploy_voice
        .clear();
    request
}

/// Reached VoiceSelect708EB0, VoiceMove708FC0, VoiceAttack7090A0 and default6FFD42
/// consume one raw Random65C780 draw for every nonempty list, including
/// a singleton, then unsigned modulo.
/// QueueVoice708D90 applies enable/House50B6F0/-1 rejection after the draw.
/// Native ReadSoundList binding skips unresolved names, so its selected-ID
/// -1 rejection is represented only by deliberately unbound test inputs.
fn voice_request_from_list<'a>(
    main_rng: &mut SimRng,
    voices: &'a [String],
    voices_enabled: bool,
    audible_owner: bool,
) -> Option<&'a str> {
    if voices.is_empty() {
        return None;
    }
    let index = (main_rng.next_u32() % voices.len() as u32) as usize;
    // Empty is the existing sound-name representation of native ID -1.
    crate::sim::world::Simulation::queue_voice_request(
        Some(voices[index].as_str()),
        voices_enabled,
        audible_owner,
    )
}
