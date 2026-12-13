//! Boris' AirstrikeClass lifecycle, represented by an owner and ordered aircraft IDs.
//!
//! Native: constructor41D380, ShouldUpdateTarget41D7E0, SetTarget41D830,
//! Start41D860, Reset41DA20, Clear41DB40, PointerExpired41D540, Remove41DC80.
//! Source: original gamemd.exe.
//! These control-flow bodies draw no RNG. Aircraft construction/placement and
//! tint stepping use their shared owners. The manager has no per-frame AI.

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::airstrike::AirstrikeSettings;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::combat::veterancy::VeterancyRank;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::WorldMap;
use crate::sim::world::client_world;
use crate::sim::world::effective_shared_cell_dummy;
use crate::sim::world::{FrameEffects, SimSoundEvent, Simulation};
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

/// Techno+294 has one identity: an owned manager or a borrowed aircraft link.
/// Phobos' target marker is a separate single owner, so a non-building target
/// never borrows the aircraft link's meaning. The manager ID is the owning
/// Techno's stable ID, not a second entity. The manager is boxed: only a type
/// with an airstrike team constructs one, and every object carries this state.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AirstrikeState {
    link: Option<u64>,
    /// Phobos `TechnoExt::AirstrikeTargetingMe`: one manager owns the target
    /// marker, not every manager whose target happens to equal this object.
    /// Native writers: `Fire` 0x41D97B, `ResetTarget` old 0x41DAA4 / new
    /// 0x41DAD4, `Stop_ResetForTarget` 0x41DBD4, `PointerGotInvalid` 0x41D604.
    marker_owner: Option<u64>,
    manager: Option<Box<AirstrikeManager>>,
}

impl crate::util::sparse::SparseDefault for AirstrikeState {
    fn sparse_default() -> &'static Self {
        static DEFAULT: std::sync::LazyLock<AirstrikeState> =
            std::sync::LazyLock::new(AirstrikeState::default);
        &DEFAULT
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct AirstrikeManager {
    settings: AirstrikeSettings,
    aircraft: Vec<u64>,
    remaining: i32,
    busy: bool,
    active: bool,
    target: Option<u64>,
    /// Native +40 is undefined before the first completed sortie; no admission
    /// reads it consequentially then because the initial target differs.
    returned_at: Option<i32>,
}

impl AirstrikeState {
    /// Whether this aircraft carries a borrowed Airstrike link (`+0x294`).
    pub fn is_linked(&self) -> bool {
        self.link.is_some()
    }

    /// Whether Techno+294 names `id`, as a designating Techno's own link does.
    pub fn links_to(&self, id: u64) -> bool {
        self.link == Some(id)
    }
    pub(crate) fn owns_manager(&self) -> bool {
        self.manager.is_some()
    }
    pub(crate) fn referenced_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.link.into_iter().chain(self.marker_owner).chain(
            self.manager
                .iter()
                .flat_map(|m| m.target.into_iter().chain(m.aircraft.iter().copied())),
        )
    }
    pub(crate) fn hash_state(&self, h: &mut impl Hasher) {
        if self.link.is_none() && self.marker_owner.is_none() && self.manager.is_none() {
            return;
        }
        b"airstrike-294".hash(h);
        self.link.hash(h);
        self.marker_owner.hash(h);
        if let Some(m) = &self.manager {
            m.settings.normal_count.hash(h);
            m.settings.elite_count.hash(h);
            m.settings.normal_type.hash(h);
            m.settings.elite_type.hash(h);
            m.settings.normal_recharge.hash(h);
            m.settings.elite_recharge.hash(h);
            m.aircraft.hash(h);
            m.remaining.hash(h);
            m.busy.hash(h);
            m.active.hash(h);
            m.target.hash(h);
            m.returned_at.hash(h);
        }
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_test_link(&mut self, link: Option<u64>) {
        self.link = link;
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_test_marker(&mut self, marker_owner: Option<u64>) {
        self.marker_owner = marker_owner;
    }
}

impl GameEntity {
    pub(crate) fn airstrike_link(&self) -> Option<u64> {
        self.seldom.airstrike.link
    }
    /// Phobos `TechnoExt::AirstrikeTargetingMe`: the single manager that owns
    /// this target's marker, independent of the Techno+294 link.
    pub fn airstrike_marker(&self) -> Option<u64> {
        self.seldom.airstrike.marker_owner
    }
    /// The Structure Techno+294 designation link. Phobos' separate
    /// `AirstrikeTargetingMe` marker lives in [`Self::airstrike_marker`] for
    /// every Techno kind.
    pub fn airstrike_owner(&self) -> Option<u64> {
        self.seldom.airstrike.link
    }
}

impl Simulation {
    /// InitManagers6F41C0: only positive normal team count creates a manager.
    pub(crate) fn initialize_airstrike(
        interner: &StringInterner,
        substrate: &mut ObjectSubstrate,
        owner: u64,
        rules: &RuleSet,
    ) {
        let Some(settings) = substrate
            .entities
            .get(owner)
            .and_then(|e| {
                interner.object_type_in_category(e.type_ref(), e.category().into(), rules)
            })
            .map(|o| o.airstrike.clone())
            .filter(|s| s.normal_count > 0)
        else {
            return;
        };
        let e = substrate.entities.get_mut(owner).unwrap();
        // The manager is a holding any expiry reaches (the pointer-expiry index).
        let _ = e.note_names();
        e.seldom.airstrike.link = Some(owner);
        e.seldom.airstrike.manager = Some(Box::new(AirstrikeManager {
            settings,
            aircraft: Vec::new(),
            remaining: 0,
            busy: false,
            active: false,
            target: None,
            returned_at: None,
        }));
    }

    /// Bullet469705..469789 admits any Techno target through the firer's link.
    /// Refusal still consumes the special-impact arm; no damage is substituted.
    pub(crate) fn airstrike_detonation(
        &mut self,
        firer: u64,
        target: Option<u64>,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(target) = target.filter(|id| self.substrate.entities.contains(*id)) else {
            return;
        };
        let Some(owner) = self
            .substrate
            .entities
            .get(firer)
            .and_then(GameEntity::airstrike_link)
        else {
            return;
        };
        let Some(m) = self.substrate.airstrike_manager(owner) else {
            return;
        };
        let elite = self
            .substrate
            .entities
            .get(owner)
            .unwrap()
            .veterancy
            .rank_kind()
            == VeterancyRank::Elite;
        let recharge = if elite {
            m.settings.elite_recharge
        } else {
            m.settings.normal_recharge
        };
        let ready = !m.busy
            && m.returned_at
                .is_some_and(|at| at.wrapping_add(recharge) <= self.session.binary_frame() as i32);
        if !ready && m.target == Some(target) {
            return;
        }
        if m.busy {
            airstrike_reset_target(
                &mut self.substrate,
                &self.interner,
                &self.terrain_objects,
                &self.session,
                &self.house_alliances,
                &self.houses,
                &self.map,
                owner,
                target,
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
        } else {
            self.airstrike_start(owner, target, rules, effects);
        }
    }

    fn airstrike_start(
        &mut self,
        owner: u64,
        target: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let elite = self
            .substrate
            .entities
            .get(owner)
            .unwrap()
            .veterancy
            .rank_kind()
            == VeterancyRank::Elite;
        let m = self.substrate.airstrike_manager_mut(owner).unwrap();
        m.busy = true;
        m.active = true;
        let (kind, count) = if elite {
            (m.settings.elite_type.clone(), m.settings.elite_count)
        } else {
            (m.settings.normal_type.clone(), m.settings.normal_count)
        };
        let Some(kind) = kind else {
            return;
        };
        let spawned = self.create_airstrike_aircraft(owner, target, &kind, count, rules, effects);
        let first = spawned.aircraft.first().copied();
        let m = self.substrate.airstrike_manager_mut(owner).unwrap();
        m.remaining = spawned.count;
        m.aircraft = spawned.aircraft;
        if spawned.count == 0 {
            return;
        }
        m.target = Some(target);
        if let Some(first) = first {
            let voice = airstrike_voice(
                &self.substrate.entities,
                &self.interner,
                false,
                first,
                owner,
                rules,
            );
            airstrike_sound(
                &self.substrate.entities,
                &self.interner,
                &self.session,
                &self.fog,
                &self.house_alliances,
                &mut self.sound_events,
                &self.houses,
                self.map.resolved_terrain.as_ref(),
                &self.super_weapons,
                first,
                voice,
                None,
                rules,
                effects,
            );
        }
        Self::airstrike_mark_target(&self.session, &mut self.substrate, owner, target, rules);
    }

    fn airstrike_mark_target(
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        owner: u64,
        target: u64,
        rules: &RuleSet,
    ) {
        let frame = session.binary_frame() as i32;
        let Some(e) = substrate.entities.get_mut(target) else {
            return;
        };
        // Phobos `AirstrikeClass_Fire_SetAirstrike` sets the target marker for
        // every Techno and starts its timer. VERA keeps the Techno+294 link as
        // the Structure designation and stores the Phobos marker separately,
        // so a non-building target never looks like an aircraft link.
        if !rules.phobos() && e.category() != EntityCategory::Structure {
            return;
        }
        if e.category() == EntityCategory::Structure {
            e.seldom.airstrike.link = Some(owner);
        }
        if rules.phobos() {
            e.seldom.airstrike.marker_owner = Some(owner);
        }
        if let Some(tint) = substrate.entities.airstrike_tint_mut(target) {
            tint.start(frame, 100000);
        }
    }
}

fn airstrike_reset_target(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    map: &WorldMap,
    owner: u64,
    target: u64,
    rules: &RuleSet,
) {
    let m = substrate.airstrike_manager(owner).unwrap();
    // A copy: each aircraft's target and mission below go through
    // `&mut self`, as do this list's writers (pointer expiry, a mission
    // effect's clear), so the walk keeps the list the reset read.
    let aircraft = m.aircraft.clone();
    let old_target = m.target;
    let remaining = m.remaining.max(0) as usize;
    let ammo = |id| {
        substrate
            .entities
            .get(id)
            .and_then(|e| e.ammo())
            .map_or(0, |a| a.current())
    };
    if aircraft
        .first()
        .is_some_and(|&first| aircraft.iter().any(|&id| ammo(id) != ammo(first)))
    {
        airstrike_clear_target(
            substrate,
            interner,
            terrain_objects,
            session,
            alliances,
            houses,
            map,
            owner,
            rules,
        );
        return;
    }
    if let Some(old_id) = old_target
        && let Some(old) = substrate.entities.get_mut(old_id)
    {
        if old.category() == EntityCategory::Structure {
            old.seldom.airstrike.link = None;
        }
        old.seldom.airstrike.marker_owner = None;
        if let Some(tint) = substrate
            .entities
            .airstrike_tint_mut_if(old_id, |t| t != Default::default())
        {
            tint.stop(session.binary_frame() as i32);
        }
    }
    substrate.airstrike_manager_mut(owner).unwrap().target = None;
    Simulation::airstrike_mark_target(session, &mut *substrate, owner, target, rules);
    substrate.airstrike_manager_mut(owner).unwrap().target = Some(target);
    for aircraft in aircraft.into_iter().take(remaining) {
        if substrate
            .entities
            .get(aircraft)
            .and_then(|e| e.ammo())
            .is_some_and(|a| a.current() > 0)
        {
            let _ = crate::sim::mission::authority::leave_target_represented(
                &substrate.entities,
                &mut substrate.call_follow_ups,
                &substrate.voxel_anims,
                interner,
                terrain_objects,
                session,
                alliances,
                houses,
                map.resolved_terrain.as_ref(),
                map.overlay_grid.as_ref(),
                aircraft,
                Some(TargetKind::Entity(target)),
                rules,
                false,
            );
            let _ = mission_queue_exact(
                &substrate.occupancy,
                &mut substrate.entities,
                &mut substrate.miners,
                interner,
                houses,
                map.resolved_terrain.as_ref(),
                session.binary_frame(),
                aircraft,
                MissionId::from_known(MissionType::Attack),
                0,
                session.binary_frame(),
                &crate::sim::mission::authority::LiveReadyInputProvider { rules },
            );
            substrate.airstrike_manager_mut(owner).unwrap().active = true;
        }
    }
}

/// Clear41DB40 leaves busy/count/list intact until aircraft removal.
pub(crate) fn airstrike_clear_target(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    map: &WorldMap,
    owner: u64,
    rules: &RuleSet,
) {
    let Some(m) = substrate.airstrike_manager(owner) else {
        return;
    };
    // A copy: the Retreat orders below go through `&mut self`, as do
    // this list's writers (pointer expiry, a mission effect's clear), so
    // the walk keeps the list the clear read.
    let aircraft = m.aircraft.clone();
    let target = m.target;
    let empty = aircraft.iter().any(|&id| {
        substrate
            .entities
            .get(id)
            .and_then(|e| e.ammo())
            .is_some_and(|a| a.current() == 0)
    });
    if empty {
        for &id in &aircraft {
            if let Some(ammo) = substrate.entities.get_mut(id).and_then(|e| e.ammo_mut()) {
                ammo.empty();
            }
        }
    }
    for &id in aircraft.iter().take(101) {
        let _ = mission_queue_exact(
            &substrate.occupancy,
            &mut substrate.entities,
            &mut substrate.miners,
            interner,
            houses,
            map.resolved_terrain.as_ref(),
            session.binary_frame(),
            id,
            MissionId::from_known(MissionType::Retreat),
            0,
            session.binary_frame(),
            &crate::sim::mission::authority::LiveReadyInputProvider { rules },
        );
        let _ = crate::sim::mission::authority::leave_target_represented(
            &substrate.entities,
            &mut substrate.call_follow_ups,
            &substrate.voxel_anims,
            interner,
            terrain_objects,
            session,
            alliances,
            houses,
            map.resolved_terrain.as_ref(),
            map.overlay_grid.as_ref(),
            id,
            None,
            rules,
            false,
        );
        let _ = crate::sim::mission::authority::leave_destination_represented(
            &substrate.entities,
            &mut substrate.call_follow_ups,
            &substrate.voxel_anims,
            interner,
            terrain_objects,
            session,
            alliances,
            houses,
            map.resolved_terrain.as_ref(),
            map.overlay_grid.as_ref(),
            id,
            None,
            rules,
            false,
        );
    }
    substrate.airstrike_manager_mut(owner).unwrap().active = false;
    if let Some(target) = target {
        // Native registry order equals manager construction order. Each
        // owner creates its manager in its constructor, before Unlimbo.
        let replacement = substrate
            .entities
            .iter_sorted()
            .filter_map(|(id, e)| {
                (id != owner
                    && e.seldom
                        .airstrike
                        .manager
                        .as_ref()
                        .is_some_and(|m| m.target == Some(target)))
                .then_some(id)
            })
            .next_back();
        if let Some(e) = substrate.entities.get_mut(target) {
            // A Structure's Techno+294 marker moves to the last manager that
            // still targets it. Phobos' single `AirstrikeTargetingMe` pointer
            // moves the same way on `Stop_ResetForTarget`.
            if e.category() == EntityCategory::Structure {
                e.seldom.airstrike.link = replacement;
            }
            e.seldom.airstrike.marker_owner = if rules.phobos() { replacement } else { None };
            if replacement.is_none()
                && let Some(tint) = substrate
                    .entities
                    .airstrike_tint_mut_if(target, |t| t != Default::default())
            {
                tint.stop(session.binary_frame() as i32);
            }
        }
    }
    substrate.airstrike_manager_mut(owner).unwrap().target = None;
}

/// The sound an airstrike plays as it starts (`abort` false) or is
/// called off: `[AudioVisual] AirstrikeAttackVoice`/`AirstrikeAbortSound`.
/// Ares AirstrikeClass_Fire_AirstrikeAttackVoice (10048D60, hook
/// 0x41D940) and AirstrikeClass_PointerGotInvalid_AirstrikeAbortSound
/// (10048DE0, hook 0x41D5AE) let the first aircraft's type and then the
/// designator's `VoiceAirstrikeAttack`/`VoiceAirstrikeAbort` replace it.
fn airstrike_voice<'r>(
    entities: &EntityStore,
    interner: &StringInterner,
    abort: bool,
    first: u64,
    designator: u64,
    rules: &'r RuleSet,
) -> Option<&'r str> {
    let general = if abort {
        rules.general.airstrike_abort_sound.as_deref()
    } else {
        rules.general.airstrike_attack_voice.as_deref()
    };
    if !rules.ares_form() {
        return general;
    }
    [first, designator].into_iter().fold(general, |voice, id| {
        entities
            .get(id)
            .and_then(|entity| interner.object_type(entity.type_ref(), rules))
            .and_then(|object| object.techno_combat().presentation().airstrike_voice(abort))
            .unwrap_or(voice)
    })
}

fn airstrike_sound(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    source: u64,
    sound: Option<&str>,
    audible_to: Option<[crate::sim::intern::InternedId; 2]>,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    if let (Some(sound), Some(entity)) = (sound, entities.get(source)) {
        sounds.emit(SimSoundEvent::voc_at_for(
            rules.sound_name(sound),
            audible_to,
            &entity.position,
        ));
        effects.flush_sound(
            || {
                client_world(
                    session,
                    interner,
                    houses,
                    alliances,
                    fog,
                    terrain,
                    entities,
                    &*sounds,
                    super_weapons,
                )
            },
            rules,
        );
    }
}

impl Simulation {
    /// Remove41DC80 clears only this aircraft link; last removal starts recharge.
    fn airstrike_remove_aircraft(
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        owner: u64,
        aircraft: u64,
    ) {
        let frame = session.binary_frame() as i32;
        let Some(m) = substrate.airstrike_manager_mut(owner) else {
            return;
        };
        if let Some(index) = m.aircraft.iter().take(102).position(|&id| id == aircraft) {
            m.aircraft.remove(index);
            m.remaining = m.remaining.wrapping_sub(1);
            if m.remaining <= 0 {
                m.busy = false;
                m.active = false;
                m.returned_at = Some(frame);
            }
            if let Some(e) = substrate.entities.get_mut(aircraft) {
                e.seldom.airstrike.link = None;
            }
        }
    }
}

/// Techno707B39 forwards only its owned manager, for either expiry control.
pub(crate) fn airstrike_pointer_expired(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &Houses,
    map: &WorldMap,
    super_weapons: &SuperWeapons,
    owner: u64,
    expired: u64,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    let Some(m) = substrate.airstrike_manager(owner) else {
        return;
    };
    if substrate
        .entities
        .get(owner)
        .and_then(GameEntity::airstrike_link)
        != Some(owner)
    {
        return;
    }
    // Phobos' `AirstrikeTargetingMe` and the manager's target id name every
    // Techno, not only a building. A target that has left play must cancel the
    // sortie before the aircraft-link arm mistakes a ground unit for one of the
    // strike aircraft.
    let target_expired = (m.target == Some(expired)
        || substrate.entities.get(expired).is_some_and(|e| {
            e.category() == EntityCategory::Structure && e.seldom.airstrike.link == Some(owner)
        }))
        && substrate
            .entities
            .core_of(expired)
            .map_or(true, |core| {
                !core.status().is_object_alive() || core.health().current() < 1
            });
    // A target pointer becoming invalid calls the strike off and plays the
    // abort voice (`AirstrikeClass_PointerGotInvalid_AirstrikeAbortSound`,
    // hook `0x41D5AE`) just as the owner's own expiry does. Copy the few
    // manager fields the sound needs so the immutable manager borrow ends
    // before `airstrike_sound` reads the entity store.
    let abort_sound = m.active && (owner == expired || target_expired);
    let abort_first = m.aircraft.first().copied();
    let abort_house = substrate.entities.get(owner).map(|entity| entity.owner());
    if abort_sound
        && let Some(first) = abort_first
        && let Some(house) = abort_house
        && houses
            .get(&house)
            .is_some_and(|h| h.is_controlled_by_human(session.rule_policy()))
    {
        // IsHumanPlayer (`0x0041D5A5 CALL 0x0050B6F0`): in a campaign the
        // human or `PlayerControl=` flag. In multiplayer it means this
        // machine's local house; another human player's Boris must not play
        // our abort voice.
        let voice = airstrike_voice(&substrate.entities, interner, true, first, owner, rules);
        airstrike_sound(
            &substrate.entities,
            interner,
            session,
            fog,
            alliances,
            &mut *sounds,
            houses,
            map.resolved_terrain.as_ref(),
            super_weapons,
            first,
            voice,
            Some([house, house]),
            rules,
            effects,
        );
    }
    if owner == expired {
        // A copy: the walk below removes each aircraft from this list.
        let aircraft = m.aircraft.clone();
        airstrike_clear_target(
            substrate,
            interner,
            terrain_objects,
            session,
            alliances,
            houses,
            map,
            owner,
            rules,
        );
        for id in aircraft {
            Simulation::airstrike_remove_aircraft(session, &mut *substrate, owner, id);
        }
    } else if target_expired {
        // A target that expires cancels the whole sortie, whether it was a
        // building, a vehicle, an infantryman or an aircraft.
        airstrike_clear_target(
            substrate,
            interner,
            terrain_objects,
            session,
            alliances,
            houses,
            map,
            owner,
            rules,
        );
        // Phobos' `PointerGotInvalid_ResetForTarget` clears the invalid target's
        // marker; it does not fall back to another manager's target pointer.
        if let Some(e) = substrate.entities.get_mut(expired) {
            e.seldom.airstrike.marker_owner = None;
        }
    } else if substrate
        .entities
        .get(expired)
        .and_then(GameEntity::airstrike_link)
        == Some(owner)
        && substrate
            .entities
            .get(expired)
            .is_some_and(|e| e.category() != EntityCategory::Structure)
    {
        Simulation::airstrike_remove_aircraft(session, &mut *substrate, owner, expired);
    }
}

pub(crate) fn airstrike_detach_preserves_target(
    substrate: &ObjectSubstrate,
    listener: u64,
    target: u64,
) -> bool {
    substrate
        .entities
        .get(listener)
        .and_then(GameEntity::airstrike_link)
        .and_then(|id| substrate.airstrike_manager(id))
        .is_some_and(|m| m.target == Some(target))
        && substrate
            .entities
            .core_of(target)
            .is_some_and(|core| core.status().is_object_alive() && core.is_alive())
}

impl Simulation {
    /// Tactical6D47FB..6D48D4 reads the owning manager and current Building
    /// target, irrespective of active/busy or remaining aircraft. Source is
    /// GetFLH(0,zero); target is GetCoords(+48), without TargetCoordOffset.
    /// Presentation owns the planning gate and clock-driven wobble. A Techno
    /// with no Health skips only the CaptureManager links (`0x006D47A4`
    /// jumps to `0x006D47FB`), so its beam still draws.
    /// No RNG draw, timer write or detach; isolate the shared fallback Cell.
    ///
    /// Phobos `DEFINE_JUMP(LJMP, 0x6D481D, 0x6D482D)` ("Allow airstrike flare
    /// draw to foot") skips the building-only gate, so a foot target draws the
    /// line too.
    pub fn airstrike_designation_coordinates(
        &self,
        owner: u64,
        rules: &RuleSet,
    ) -> Option<[crate::sim::components::DriveCoord; 2]> {
        airstrike_designation_coordinates(
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            self.map.resolved_terrain.as_ref(),
            &self.map.shared_cell_dummy,
            self.session.binary_frame(),
            owner,
            rules,
        )
    }
}

/// Tactical6D47FB..6D48D4 reads the owning manager and current Building
/// target, irrespective of active/busy or remaining aircraft. Source is
/// GetFLH(0,zero); target is GetCoords(+48), without TargetCoordOffset.
/// Presentation owns the planning gate and clock-driven wobble. A Techno
/// with no Health skips only the CaptureManager links (`0x006D47A4`
/// jumps to `0x006D47FB`), so its beam still draws.
/// No RNG draw, timer write or detach; isolate the shared fallback Cell.
///
/// Phobos `DEFINE_JUMP(LJMP, 0x6D481D, 0x6D482D)` ("Allow airstrike flare
/// draw to foot") skips the building-only gate, so a foot target draws the
/// line too when `RuleSet::phobos()` plays.
pub fn airstrike_designation_coordinates(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    binary_frame: u32,
    owner: u64,
    rules: &RuleSet,
) -> Option<[crate::sim::components::DriveCoord; 2]> {
    use crate::sim::combat::fire_coord::{FireSource, fire_coordinate};
    use crate::sim::movement::ground_pose::object_get_coords;
    let source = entities.get(owner)?;
    let source_body_facing = entities.body_facing(owner)?;
    let source_attack_target = entities.attack_target_of(owner);
    if !source.seldom.airstrike.links_to(owner) {
        return None;
    }
    let (target, target_status) = entities.get_with_status(source.seldom.airstrike.manager.as_ref()?.target?)?;
    if !rules.phobos() && target.category() != EntityCategory::Structure {
        return None;
    }
    let obj = interner.object_type(source.type_ref(), rules)?;
    effective_shared_cell_dummy(terrain, shared_cell_dummy).detached(|| {
        let from = fire_coordinate(
            entities,
            interner,
            terrain_objects,
            terrain,
            binary_frame,
            rules,
            &FireSource::of_entity(source, source_body_facing, source_attack_target),
            obj,
            0,
            source.seldom.weapon_burst.index(),
            crate::rules::flh::Flh::default(),
        )
        .coord;
        Some([
            crate::sim::components::DriveCoord {
                x: from.x,
                y: from.y,
                z: from.z,
            },
            object_get_coords(target, target_status.on_bridge(), terrain),
        ])
    })
}

impl Simulation {
    pub fn airstrike_tint_active(&self, target: u64) -> bool {
        airstrike_tint_active(&self.substrate, target)
    }
}

pub fn airstrike_tint_active(substrate: &ObjectSubstrate, target: u64) -> bool {
    substrate.airstrike_tint_active(target)
}

impl Simulation {
    /// Phobos `TechnoExt::GetTintColor`'s airstrike arm
    /// (`src/Ext/Techno/Body.Internal.cpp`): the `[ColorAdd]` index of the
    /// strike owner type's `TintColorAirstrike`, which `TechnoTypeExt` resolves
    /// as its own `LaserTargetColor`, then `[AudioVisual] LaserTargetColor`.
    pub fn airstrike_laser_target_color(&self, target: u64, rules: &RuleSet) -> i32 {
        airstrike_laser_target_color(&self.substrate.entities, &self.interner, target, rules)
    }

    /// The same colour for a manager owner captured by the presentation
    /// frame, which already resolved the target-to-owner marker.
    pub fn airstrike_laser_target_color_for_owner(&self, owner: u64, rules: &RuleSet) -> i32 {
        airstrike_laser_target_color_for_owner(
            &self.substrate.entities,
            &self.interner,
            owner,
            rules,
        )
    }
}

impl Simulation {
    /// Phobos `AirstrikeLineColor.Get(RulesExt::AirstrikeLineColor)` for a
    /// strike drawn by `owner` (`TechnoClass_DrawAirstrikeFlare_LineColor`,
    /// `0x007058F6`): its type's own value, then `[AudioVisual]`.
    pub fn airstrike_line_color(&self, owner: u64, rules: &RuleSet) -> [u8; 3] {
        airstrike_line_color(&self.substrate.entities, &self.interner, owner, rules)
    }
}

/// The manager that owns `target`'s marker. Phobos
/// `TechnoExt::AirstrikeTargetingMe` is the authoritative single owner; the
/// Structure Techno+294 link remains for stock play and older states.
pub(crate) fn airstrike_target_owner(entities: &EntityStore, target: u64) -> Option<u64> {
    entities.get(target).and_then(|e| {
        e.airstrike_marker().or_else(|| {
            (e.category() == EntityCategory::Structure)
                .then_some(e.airstrike_owner())
                .flatten()
        })
    })
}

/// The strike owner type's `TintColorAirstrike`, resolved as its own
/// `LaserTargetColor`, then `[AudioVisual] LaserTargetColor`.
pub fn airstrike_laser_target_color_for_owner(
    entities: &EntityStore,
    interner: &StringInterner,
    owner: u64,
    rules: &RuleSet,
) -> i32 {
    entities
        .get(owner)
        .and_then(|owner| interner.object_type(owner.type_ref(), rules))
        .and_then(crate::rules::object_type::ObjectType::laser_target_color)
        .unwrap_or(rules.general.laser_target_color)
}

/// Phobos `TechnoExt::GetTintColor`'s airstrike arm
/// (`src/Ext/Techno/Body.Internal.cpp`): the `[ColorAdd]` index of the
/// strike owner type's `TintColorAirstrike`, which `TechnoTypeExt` resolves
/// as its own `LaserTargetColor`, then `[AudioVisual] LaserTargetColor`.
pub fn airstrike_laser_target_color(
    entities: &EntityStore,
    interner: &StringInterner,
    target: u64,
    rules: &RuleSet,
) -> i32 {
    if !rules.phobos() {
        return rules.general.laser_target_color;
    }
    airstrike_target_owner(entities, target).map_or(rules.general.laser_target_color, |owner| {
        airstrike_laser_target_color_for_owner(entities, interner, owner, rules)
    })
}

/// Phobos `AirstrikeLineColor.Get(RulesExt::AirstrikeLineColor)` for a
/// strike drawn by `owner` (`TechnoClass_DrawAirstrikeFlare_LineColor`,
/// `0x007058F6`): its type's own value, then `[AudioVisual]`.
pub fn airstrike_line_color(
    entities: &EntityStore,
    interner: &StringInterner,
    owner: u64,
    rules: &RuleSet,
) -> [u8; 3] {
    if !rules.phobos() {
        return rules.general.airstrike_line_color;
    }
    entities
        .get(owner)
        .and_then(|owner| interner.object_type(owner.type_ref(), rules))
        .and_then(crate::rules::object_type::ObjectType::airstrike_line_color)
        .unwrap_or(rules.general.airstrike_line_color)
}

impl crate::sim::world::ObjectSubstrate {
    fn airstrike_manager(&self, owner: u64) -> Option<&AirstrikeManager> {
        self.entities
            .get(owner)?
            .seldom
            .airstrike
            .manager
            .as_deref()
    }

    /// Whether `target` carries the native Structure Techno+294 pointer or
    /// Phobos' single `AirstrikeTargetingMe` marker. Native
    /// `TechnoClass_UpdateAirstrikeTint` (`0x70E92F`) tests the pointer itself,
    /// not a manager's current target.
    pub(crate) fn airstrike_tint_active(&self, target: u64) -> bool {
        self.entities
            .get(target)
            .filter(|e| e.category() == EntityCategory::Structure)
            .is_some_and(|e| {
                e.airstrike_marker()
                    .or_else(|| e.airstrike_owner())
                    .is_some()
            })
    }

    pub(crate) fn link_airstrike_aircraft(&mut self, owner: u64, aircraft: u64) {
        self.airstrike_manager_mut(owner)
            .expect("strike owner")
            .aircraft
            .insert(0, aircraft);
        self.entities
            .get_mut(aircraft)
            .expect("constructed aircraft")
            .seldom
            .airstrike
            .link = Some(owner);
    }
    fn airstrike_manager_mut(&mut self, owner: u64) -> Option<&mut AirstrikeManager> {
        self.entities
            .get_mut(owner)?
            .seldom
            .airstrike
            .manager
            .as_deref_mut()
    }
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "airstrike_tests.rs"]
mod tests;
