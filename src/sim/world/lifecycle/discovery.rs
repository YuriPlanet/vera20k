//! Techno discovery and the watcher seat: owner discovery after Unlimbo,
//! per-viewer discovery bits, `discover_by_player`, and the VERA watcher's
//! followed-house view.

use crate::sim::game_entity::GameEntity;
use crate::sim::intern::InternedId;
use crate::sim::world::Simulation;

use super::UninitContext;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::power_system::PowerStates;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::world::CallFollowUps;
use crate::sim::world::DiscoveryFollowUps;
use crate::sim::world::FrameContinuation;
use crate::sim::world::WorldMap;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::sim::world::lifecycle::object_placement_scope_active;
use crate::sim::world::master_frame::pending_network_wait;
use crate::sim::world::shroud_refresh::network_player_maps;
use crate::sim::world::shroud_refresh::offline_player_map;
use crate::sim::world::{DiscoveryFollowUp, FrameEffects};

/// A DiscoveredBy's answer ([`record_techno_discovery`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DiscoveryOutcome {
    /// No new discovery: the view knew the object, or there is no such object
    /// or viewing House. Nothing ran.
    Known,
    /// A new discovery, finished.
    Finished,
    /// A new discovery that left this to run.
    Left(DiscoveryFollowUp),
}

/// Building440E5C..440E7C, after registration: owner50B730 alone
/// admits the owner virtual+198 callback. This establishes41C for AI
/// map buildings before a subsequent campaign reveal discovers them
/// for PlayerPtr. Construction/radio are checked by the override.
pub(crate) fn discover_building_owner_after_unlimbo(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    houses: &mut Houses,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    context: UninitContext<'_>,
) {
    let Some(owner) = entities
        .get(id)
        .filter(|entity| entity.category().is_structure())
        .map(|entity| entity.owner())
    else {
        return;
    };
    if houses
        .get(&owner)
        .is_some_and(|house| !house.is_controlled_by_human(session.rule_policy()))
    {
        discover_techno(
            entities,
            call_follow_ups,
            interner,
            session,
            object_placement_scope,
            houses,
            power_states,
            triggers,
            id,
            owner,
            context,
        );
    }
}

/// Each native network process compares one PlayerPtr. VERA represents
/// every admitted human's map, so use the same immutable human House order
/// for its compact discovery history. A player's House is fixed before map
/// objects are constructed; ownership changes never reclassify this order,
/// nor does the computer playing one ([`crate::sim::stand_in`]).
fn network_discovery_view_bit(
    session: &ScenarioSession,
    houses: &Houses,
    viewer: InternedId,
) -> Option<u32> {
    if !session.execution_topology().is_lockstep()
        || !houses
            .get(&viewer)
            .is_some_and(|house| house.is_player_seat())
    {
        return None;
    }
    let ordinal = houses
        .in_order()
        .filter(|house| house.is_player_seat())
        .position(|house| house.name() == viewer)?;
    Some(
        1_u32
            .checked_shl(ordinal as u32)
            .expect("admitted network human count fits the30-player discovery mask"),
    )
}

impl Simulation {
    /// VERA watching (docs/en/Networking.md "Watching"): this world plays a
    /// match its game watches. It stands in the followed player's seat for
    /// that player's view, sidebar and sounds, or shows the observer's
    /// sidebar there, but sends nothing, so every command record is another
    /// game's. The app installs it once the match's live session says this
    /// game watches, before the world's first frame.
    pub fn install_watcher(&mut self) {
        install_watcher(&mut self.session)
    }
}

/// VERA watching (docs/en/Networking.md "Watching"): this world plays a
/// match its game watches. It stands in the followed player's seat for
/// that player's view, sidebar and sounds, or shows the observer's
/// sidebar there, but sends nothing, so every command record is another
/// game's. The app installs it once the match's live session says this
/// game watches, before the world's first frame.
pub fn install_watcher(session: &mut ScenarioSession) {
    session.install_watcher();
}

impl Simulation {
    /// VERA watching: a watcher's world follows another human, or the one it
    /// kept while it showed the observer's sidebar ([`Self::observe`]).
    /// Online, the current House selects only this process's view and
    /// result, since every peer holds a different one (see
    /// `shared_owned_by_current_house`), and PlayerControl only its EVA and
    /// score lines (unhashed online), so following moves those and rebuilds
    /// just the objects' owner and discovery bytes, from the history every
    /// peer keeps. Refused offline and for a House that is no human player's,
    /// and when the view may not change (`watcher_view_may_change`).
    pub fn follow_house(&mut self, owner: InternedId) -> bool {
        follow_house(
            &mut self.substrate.entities,
            &mut self.session,
            &mut self.houses,
            &self.frame_continuation,
            owner,
        )
    }
}

/// VERA watching: a watcher's world follows another human, or the one it
/// kept while it showed the observer's sidebar ([`Self::observe`]).
/// Online, the current House selects only this process's view and
/// result, since every peer holds a different one (see
/// `shared_owned_by_current_house`), and PlayerControl only its EVA and
/// score lines (unhashed online), so following moves those and rebuilds
/// just the objects' owner and discovery bytes, from the history every
/// peer keeps. Refused offline and for a House that is no human player's,
/// and when the view may not change (`watcher_view_may_change`).
///
/// A House the computer plays for its player gets no PlayerControl: with it
/// this world alone would carry out orders of that player's which every
/// other game drops ([`HouseState::event_dispatch_eligible`]).
///
/// [`HouseState::event_dispatch_eligible`]:
/// crate::sim::house_state::HouseState::event_dispatch_eligible
pub fn follow_house(
    entities: &mut EntityStore,
    session: &mut ScenarioSession,
    houses: &mut Houses,
    frame_continuation_slot: &Option<FrameContinuation>,
    owner: InternedId,
) -> bool {
    let Some(view) = network_discovery_view_bit(&*session, &*houses, owner) else {
        return false;
    };
    let current = session.current_house();
    if !watcher_view_may_change(&*session, frame_continuation_slot)
        || (current == Some(owner) && !session.watcher_observes())
    {
        return false;
    }
    session.show_observer_sidebar(false);
    if current == Some(owner) {
        return true;
    }
    for (house, controlled) in [(current, false), (Some(owner), true)] {
        if let Some(house) = house.and_then(|house| houses.get_mut(&house)) {
            house.assign_player_control(controlled && house.is_human());
        }
    }
    session.install_current_house(Some(owner));
    for entity in entities.values_mut() {
        let owned = entity.owner() == owner;
        entity.seldom.discovery.follow_view(owned, view);
    }
    true
}

impl Simulation {
    /// VERA watching: the watcher shows the observer's sidebar, Tab's stop
    /// after the last player (`ScenarioSession::watcher_observes`). Its world
    /// keeps the House it last followed, and with it that player's sounds,
    /// radar and result, so nothing else changes. Refused while it already
    /// shows it and when the view may not change.
    pub fn observe(&mut self) -> bool {
        observe(&mut self.session, &self.frame_continuation)
    }

    /// Set the replay's local observer view while keeping its recorded House
    /// and command stream.
    pub fn set_replay_observer(&mut self, shown: bool) {
        if shown {
            self.session.enter_replay_observer_view();
        } else {
            self.session.leave_replay_observer_view();
        }
    }
}

/// VERA watching: the watcher shows the observer's sidebar, Tab's stop
/// after the last player (`ScenarioSession::watcher_observes`). Its world
/// keeps the House it last followed, and with it that player's sounds,
/// radar and result, so nothing else changes. Refused while it already
/// shows it and when the view may not change.
pub fn observe(
    session: &mut ScenarioSession,
    frame_continuation_slot: &Option<FrameContinuation>,
) -> bool {
    if !watcher_view_may_change(&*session, frame_continuation_slot) || session.watcher_observes() {
        return false;
    }
    session.show_observer_sidebar(true);
    true
}

/// Whether a watcher's view may change now: never for a player, once this
/// process's result is on its way, or in a frame stopped by a failure. A
/// frame waiting on the stream has run its logic, and a watcher's command
/// tail reads no current House, so it changes then as between frames.
fn watcher_view_may_change(
    session: &ScenarioSession,
    frame_continuation_slot: &Option<FrameContinuation>,
) -> bool {
    session.watcher()
        && session.outcome_request().is_none()
        && (frame_continuation_slot.as_ref().is_none()
            || pending_network_wait(frame_continuation_slot))
}

/// `+0x41A` as a decision every peer shares reads it: VisualCharacter's
/// (`0x00703860`) answer for an `Invisible=` object in the cloak tick,
/// GetFireError and the Behind indicator. VERA network adaptation, as
/// HasOccurred53's: PlayerPtr differs per client, so in a network game no
/// shared decision sees the current house own the object. Drawing reads
/// the actual byte.
/// RESIDUAL: online, an invisible object's owner gets what other players
/// natively got. A player's hidden `InvisibleInGame=` lamp post takes no
/// BEHIND anim, and the owner's force-fire on it, unsensed, is Cant; only
/// maps that give a player a lamp post reach these. An owned `Invisible=`
/// cloaker (no retail type) finishes cloaking at once and never finishes
/// uncloaking.
pub(crate) fn shared_owned_by_current_house(
    session: &ScenarioSession,
    entity: &GameEntity,
) -> bool {
    !session.execution_topology().is_lockstep() && entity.seldom.discovery.owned_by_current_house()
}

/// Retained discovery for a specified logical map, rather than this
/// process's presentation cache. All shared sight/arrival consumers use it.
pub(crate) fn techno_discovered_by_viewer(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    id: u64,
    viewer: InternedId,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return false;
    };
    if session.execution_topology().is_lockstep() {
        network_discovery_view_bit(session, houses, viewer)
            .map_or(entity.seldom.discovery.network_other_discovery(), |bit| {
                entity.seldom.discovery.network_human_discovery() & bit != 0
            })
    } else if session.current_house() == Some(viewer) {
        entity.seldom.discovery.discovered_by_current_house()
    } else {
        entity.seldom.discovery.discovered_by_other_house()
    }
}

/// TechnoClass virtual+4A0 (`0x0070D990`), shared by all represented
/// subclasses: its campaign-only prelude (`70D997..70D9C6`) promotes
/// +41B when MapClass::IsShrouded586360 at GetCoords is false. Source:
/// original gamemd instructions. Unlike DiscoveredBy6F4960 this stores
/// only the history byte: no Tag, House dirty write, RNG, timer or detach.
/// A mapless/current-player-less component fixture has no Map receiver.
pub(crate) fn update_techno_discovery_from_shroud(
    entities: &mut EntityStore,
    session: &ScenarioSession,
    fog: &FogState,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
) {
    if !session.uses_local_player_shroud() {
        return;
    }
    let (Some(player), Some(terrain)) = (session.current_house(), resolved_terrain) else {
        return;
    };
    let Some((entity, status)) = entities.get_with_status(id) else {
        return;
    };
    if entity.seldom.discovery.discovered_by_current_house() {
        return;
    }
    let coords = crate::sim::movement::ground_pose::object_get_coords(
        entity,
        status.on_bridge(),
        Some(terrain),
    );
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    if !crate::sim::vision::point_is_shrouded(fog, &cells, player, coords) {
        entities
            .get_mut(id)
            .expect("queried Techno remains stored")
            .seldom
            .discovery
            .discover_by_current_house();
    }
}

/// Shared TechnoDiscovered6F4960, called by CellAddContent47E9DC with
/// PlayerPtr and FootUnlimbo4D722F with the object's owner. The queried
/// House50B730 is the VIEWER; dirty flags and the1F4 notification belong
/// to the object's owner at the time of the callback. The whole native
/// capture comparison exercises this before the701735 owner swap.
/// ObjectDiscovered5F5930 accepts a nonnull House without mutation.
/// Live attached Tag event4 at6F4A18 enters the shared Tag dispatcher;
/// the ordinary joined Engineer route carries NULL Tags. Missing House state
/// is an unavailable headless boundary, not an invented native identity.
///
/// Records the discovery and runs the rest of this body, except a due
/// Tag event 4, which it leaves with what follows it
/// ([`DiscoveryFollowUp::TagEvent`]). The Building tail is not part of it
/// ([`building_discovery_tail`]).
pub(super) fn record_techno_discovery(
    object_placement_scope_depth: u32,
    entities: &mut EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &mut Houses,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    stable_id: u64,
    viewer: InternedId,
    rules: &RuleSet,
    admitted_network_views: u32,
) -> DiscoveryOutcome {
    let Some(entity) = entities.get(stable_id) else {
        return DiscoveryOutcome::Known;
    };
    //6F4960..6F4972 compares the nonnull viewer against PlayerPtr;
    //there is no null-Player guard. A headless owner callback therefore
    //takes the ordinary other-house arm when no local player is bound.
    let actual_current = Some(viewer) == session.current_house();
    let network = session.execution_topology().is_lockstep();
    let network_view = network_discovery_view_bit(session, &*houses, viewer);
    let current = if network {
        network_view.is_some()
    } else {
        actual_current
    };
    let history = entity.seldom.discovery;
    let actual_view = session
        .current_house()
        .and_then(|view| network_discovery_view_bit(session, &*houses, view));
    let seen = if admitted_network_views != 0 {
        history.network_human_discovery() & admitted_network_views == admitted_network_views
    } else if network {
        network_view.map_or(history.network_other_discovery(), |bit| {
            history.network_human_discovery() & bit != 0
        })
    } else if current {
        history.discovered_by_current_house()
    } else {
        history.discovered_by_other_house()
    };
    if seen {
        return DiscoveryOutcome::Known;
    }
    let Some(house) = houses.get(&viewer) else {
        return DiscoveryOutcome::Known;
    };
    let controlled = house.is_controlled_by_human(session.rule_policy());
    let owner = entity.owner();
    // Native41A is actual-client presentation identity. The shared callback
    // sees ownership from its explicit represented map instead.
    let owned = if network {
        owner == viewer
    } else {
        history.owned_by_current_house()
    };
    let (entity, mission) = entities
        .get_mut_with_mission(stable_id)
        .expect("discovered Techno");
    if admitted_network_views != 0 {
        // One native noncampaign CellPUT is known by every represented
        // PlayerPtr. Stamp those admissions before callbacks, so an
        // opening's RevealToAll cannot reenter the same shared opening
        // through another logical view whose CellPUT is still pending.
        entity
            .seldom
            .discovery
            .admit_network_views(admitted_network_views);
        if actual_view.is_some_and(|bit| admitted_network_views & bit != 0) {
            entity.seldom.discovery.discover_by_current_house();
        }
        if admitted_network_views & !actual_view.unwrap_or(0) != 0 {
            entity.seldom.discovery.discover_by_other_house();
        }
    } else if network {
        if let Some(bit) = network_view {
            entity.seldom.discovery.admit_network_views(bit);
        } else {
            entity.seldom.discovery.discover_by_network_other();
        }
    }
    if !actual_current {
        // 6F4990 precedes base discovery and the mission inquiry.
        entity.seldom.discovery.discover_by_other_house();
    }
    if actual_current {
        entity.seldom.discovery.discover_by_current_house();
    }
    if !controlled
        && mission.effective().known()
            == Some(crate::rules::mission_data::MissionType::Ambush)
    {
        crate::sim::mission::authority::queue_entity_mission_deferred(
            entity,
            mission,
            crate::sim::mission::MissionId::from_known(
                crate::rules::mission_data::MissionType::Hunt,
            ),
        );
    }
    let scenario_initialization = object_placement_scope_active(object_placement_scope_depth);
    if current {
        //6F49DE invalidates both House bytes even for a Foot. Another
        //Building's repaired health can therefore become visible before
        //its next own health sample, through this independent writer.
        Simulation::invalidate_house_power(&*houses, &mut *power_states, owner, true);
        //6F4A03..6F4A18: the attachment owner resolves the Tag,
        // including an Event48-only chain's no-match traversal. A Tag
        // nothing listens for does nothing, so only a listened one waits.
        if !owned && !scenario_initialization && triggers.object_event_listened(stable_id, 4) {
            return DiscoveryOutcome::Left(DiscoveryFollowUp::TagEvent {
                id: stable_id,
                viewer,
            });
        }
    }
    finish_techno_discovery_body(
        &*entities,
        interner,
        houses,
        stable_id,
        current && !owned,
        rules,
    );
    DiscoveryOutcome::Finished
}

/// What follows Tag event 4 in the Techno body, reading the object as
/// gamemd reads it after the Tag's callbacks: Ares's tech-tree recheck
/// and House `+0x1F4` (`notify_owner`: discovered by the current House
/// and not its own).
fn finish_techno_discovery_body(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &mut Houses,
    id: u64,
    notify_owner: bool,
    rules: &RuleSet,
) {
    // Ares3.0's successful discovery sites6F4A1D/6F4A37 share1004E840.
    // The live owner is read after Tag callbacks, before the conditional
    //1F4 notification; repeated discovery returned before either site.
    if rules.ares()
        && let Some(owner) = entities.get(id).and_then(|entity| {
            (!entity.category().is_structure()
                && rules.is_ares_prerequisite_alternate(
                    entity.category().into(),
                    interner.resolve(entity.type_ref()),
                ))
            .then_some(entity.owner())
        })
    {
        houses.request_house_tech_tree_recheck(owner);
    }
    //6F4A1D reloads owner AFTER synchronous Tag actions.
    if notify_owner
        && let Some(owner) = entities.get(id).map(|entity| entity.owner())
        && let Some(house) = houses.get_mut(&owner)
    {
        // Network Event5 sees discovery by any represented human;
        // every peer executes that same admitted-view callback order.
        house.notify_discovered_by_current_house();
    }
}

/// The Techno virtual DiscoveredBy slot (+198): Building44D5D0's tail,
/// after the shared base admitted a new discovery. Leaves the
/// Grand_Opening it admits.
fn building_discovery_tail(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &mut Houses,
    id: u64,
    viewer: InternedId,
    scenario_initialization: bool,
    rules: &RuleSet,
) -> Option<DiscoveryFollowUp> {
    let entity = entities
        .get(id)
        .filter(|entity| entity.category().is_structure())?;
    let owner = entity.owner();
    let no_radio = entity.seldom.radio_contacts.is_empty();
    //44D5ED..44D60D records the owner's last BuildingType after shared
    //discovery admits, outside ScenarioInit, before Grand_Opening.
    //This shares House's field owner with Record_Last_Built4FB6B0 and
    //does not score a produced object. Executed: --build-type-events.
    if !scenario_initialization {
        let type_id = interner.resolve(entity.type_ref());
        let type_index = rules
            .building_type_index(type_id)
            .expect("a discovered building belongs to its Type registry");
        if let Some(house) = houses.get_mut(&owner) {
            house.record_built_type(
                crate::rules::object_type::ObjectCategory::Building,
                type_index,
            );
        }
    }
    let construction = Some(crate::rules::mission_data::MissionType::Construction);
    // Both arms ask Get_Mission (vt+0x184 = 0x005B3040: current, else
    // queued; the computer arm's at 0x0044D679), so a placed building
    // whose Unlimbo queued Construction stays shut until it is built.
    let mission = entities.mission(id)?;
    let effective_construction = mission.effective().known() == construction;
    let queued_construction = mission.queued().known() == construction;
    let controlled = houses
        .get(&owner)
        .is_some_and(|house| house.is_controlled_by_human(session.rule_policy()));
    //44D632/44D664 query OWNER; shared6F4960 queries VIEWER.
    // A foreign viewer therefore does not open an AI building.
    // ScenarioInit affects the House notification writes,
    // independently of this Grand_Opening admission.
    let grand_admitted = if controlled {
        !effective_construction && !queued_construction
    } else {
        viewer == owner && !effective_construction
    };
    //44D61A precedes Grand_Opening, independent of ScenarioInit. The
    //owner's existing House tail sees this request from nested callbacks.
    houses.request_house_tech_tree_recheck(owner);
    //House246's 90-frame notification remains the separate timer residual
    //in ai_base_building; it is not consumed by the built-type predicate.
    (no_radio && grand_admitted).then_some(DiscoveryFollowUp::GrandOpening {
        id,
        scenario_initialization,
    })
}

/// The whole virtual: the Techno body, then, when it finished, the
/// Building tail with ScenarioInit as it stands.
fn discover_techno_with_tail(
    object_placement_scope_depth: u32,
    entities: &mut EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &mut Houses,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    viewer: InternedId,
    rules: &RuleSet,
    admitted_network_views: u32,
) -> DiscoveryOutcome {
    match record_techno_discovery(
        object_placement_scope_depth,
        entities,
        interner,
        session,
        houses,
        power_states,
        triggers,
        id,
        viewer,
        rules,
        admitted_network_views,
    ) {
        DiscoveryOutcome::Finished => {
            let scenario_initialization =
                object_placement_scope_active(object_placement_scope_depth);
            building_discovery_tail(
                &*entities,
                interner,
                session,
                houses,
                id,
                viewer,
                scenario_initialization,
                rules,
            )
            .map_or(DiscoveryOutcome::Finished, DiscoveryOutcome::Left)
        }
        outcome => outcome,
    }
}

impl Simulation {
    /// Run what a discovery left ([`DiscoveryFollowUp`]): when
    /// [`discover_techno`]'s call returns
    /// ([`crate::sim::world::CallFollowUp::Discovery`]), or from
    /// [`Self::apply_world_follow_ups`] for [`leave_techno_discovery`] when
    /// it still applies ([`DiscoveryFollowUp::still_applies`]).
    pub(crate) fn apply_discovery_follow_up(
        &mut self,
        follow_up: DiscoveryFollowUp,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        match follow_up {
            DiscoveryFollowUp::TagEvent { id, viewer } => {
                self.dispatch_object_tag_event(
                    id,
                    4,
                    Some(id),
                    None,
                    UninitContext::new(rules).with_effects(effects),
                );
                finish_techno_discovery_body(
                    &self.substrate.entities,
                    &self.interner,
                    &mut self.houses,
                    id,
                    true,
                    rules,
                );
                if let Some(follow_up) = building_discovery_tail(
                    &self.substrate.entities,
                    &self.interner,
                    &self.session,
                    &mut self.houses,
                    id,
                    viewer,
                    // A Tag event is left only outside ScenarioInit
                    // (`record_techno_discovery`), as it stood at the discovery.
                    false,
                    rules,
                ) {
                    self.apply_discovery_follow_up(follow_up, rules, effects);
                }
            }
            DiscoveryFollowUp::GrandOpening {
                id,
                scenario_initialization,
            } => self.grand_opening(
                id,
                false,
                scenario_initialization,
                rules,
                Some(rules.overlay_registry()),
                effects,
            ),
        }
    }

    /// The Techno virtual DiscoveredBy slot (+198): Foot uses6F4960;
    /// Building44D5D0 calls that same base before its own admission. A
    /// repeated base callback returns false before any Building tail.
    /// Original execution controls: trigger_action_values.py's discovery
    /// aggregate, including owner-entry/current/repeat and6E4 fast return.
    /// Tests call it as a world caller does: what the discovery left (its
    /// Tag event or Grand_Opening,
    /// [`crate::sim::world::CallFollowUp::Discovery`]) applies
    /// right after it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn discover_techno_for_test(
        &mut self,
        id: u64,
        viewer: InternedId,
        mut context: UninitContext<'_>,
    ) -> bool {
        let discovered = discover_techno(
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.interner,
            &self.session,
            &self.object_placement_scope,
            &mut self.houses,
            &mut self.power_states,
            &self.trigger_runtime,
            id,
            viewer,
            context.reborrow(),
        );
        self.apply_call_follow_ups(context.rules(), context.effects());
        discovered
    }

    /// [`discover_building_owner_after_unlimbo`] as a world caller makes it,
    /// with what it left applied right after.
    #[cfg(test)]
    pub(crate) fn discover_building_owner_after_unlimbo(
        &mut self,
        id: u64,
        mut context: UninitContext<'_>,
    ) {
        discover_building_owner_after_unlimbo(
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.interner,
            &self.session,
            &self.object_placement_scope,
            &mut self.houses,
            &mut self.power_states,
            &self.trigger_runtime,
            id,
            context.reborrow(),
        );
        self.apply_call_follow_ups(context.rules(), context.effects());
    }

    /// [`discover_by_player`] as a world caller makes it, with what it left
    /// applied right after.
    #[cfg(test)]
    pub(crate) fn discover_by_player(
        &mut self,
        id: u64,
        cell_put: Option<(u16, u16)>,
        mut context: UninitContext<'_>,
    ) {
        discover_by_player(
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.interner,
            &self.session,
            &self.object_placement_scope,
            &self.fog,
            &mut self.houses,
            &self.map,
            &mut self.power_states,
            &self.trigger_runtime,
            id,
            cell_put,
            context.reborrow(),
        );
        self.apply_call_follow_ups(context.rules(), context.effects());
    }
}

/// The Techno virtual DiscoveredBy slot (+198): Foot uses6F4960;
/// Building44D5D0 calls that same base before its own admission. A
/// repeated base callback returns false before any Building tail.
/// Original execution controls: trigger_action_values.py's discovery
/// aggregate, including owner-entry/current/repeat and6E4 fast return.
pub(crate) fn discover_techno(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    houses: &mut Houses,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    viewer: InternedId,
    context: UninitContext<'_>,
) -> bool {
    discover_techno_in_views(
        entities,
        call_follow_ups,
        interner,
        session,
        object_placement_scope,
        houses,
        power_states,
        triggers,
        id,
        viewer,
        context,
        0,
    )
}

/// The same virtual owner with a single CellPUT's represented admission
/// set. Shared Tag/Building tails run once, not once per stored map.
fn discover_techno_in_views(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    houses: &mut Houses,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    viewer: InternedId,
    context: UninitContext<'_>,
    admitted_network_views: u32,
) -> bool {
    match discover_techno_with_tail(
        object_placement_scope.depth(),
        &mut *entities,
        interner,
        session,
        &mut *houses,
        &mut *power_states,
        triggers,
        id,
        viewer,
        context.rules(),
        admitted_network_views,
    ) {
        DiscoveryOutcome::Known => false,
        DiscoveryOutcome::Finished => true,
        DiscoveryOutcome::Left(follow_up) => {
            // Its last act: the caller applies it when this returns.
            call_follow_ups.push(crate::sim::world::CallFollowUp::Discovery(follow_up));
            true
        }
    }
}

/// [`discover_techno`] for the sight walk's cell notification
/// (CellChangeNotify `0x005865F0`) and a Foot's cell entry
/// (`0x006F5140..0x006F516C`) and Place_Down (`0x005683C0`), which leave
/// what waits for the world
/// ([`DiscoveryFollowUp`], sim-scale deviation): a Tag's "discovered"
/// event and an opening admitted from sight run after the turn or the step
/// that made the discovery, in the same frame.
pub(crate) fn leave_techno_discovery(
    object_placement_scope_depth: u32,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &mut Houses,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    viewer: InternedId,
    rules: &RuleSet,
    admitted_network_views: u32,
) -> bool {
    match discover_techno_with_tail(
        object_placement_scope_depth,
        entities,
        interner,
        session,
        houses,
        power_states,
        triggers,
        id,
        viewer,
        rules,
        admitted_network_views,
    ) {
        DiscoveryOutcome::Known => false,
        DiscoveryOutcome::Finished => true,
        DiscoveryOutcome::Left(follow_up) => {
            discovery_follow_ups.push(follow_up);
            true
        }
    }
}

/// DiscoveredBy(PlayerPtr) for every represented player map: CellPUT's
/// (CellAddContent47E953..47E9DC, `cell_put` holds its Cell) and Building
/// Unlimbo's when it does not light (`0x00440D61`, `None`). In active YR
/// the IsFogged5865E0 body always returns false. Any noncampaign CellPUT
/// therefore calls DiscoveredBy(PlayerPtr); campaigns do so only when
/// the height-projected Cell coordinate is unshrouded. Reuse the existing
///586360 and Fog authority instead of a presentation visibility cache.
pub(crate) fn discover_by_player(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    fog: &FogState,
    houses: &mut Houses,
    map: &WorldMap,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    cell_put: Option<(u16, u16)>,
    context: UninitContext<'_>,
) {
    let Some((viewer, views)) = player_discovery_viewer(
        &*entities,
        session,
        fog,
        &*houses,
        map.resolved_terrain.as_ref(),
        id,
        cell_put,
    ) else {
        return;
    };
    discover_techno_in_views(
        entities,
        call_follow_ups,
        interner,
        session,
        object_placement_scope,
        houses,
        power_states,
        triggers,
        id,
        viewer,
        context,
        views,
    );
}

/// [`discover_by_player`] for a CellPUT that leaves what waits
/// for the world ([`leave_techno_discovery`], sim-scale deviation): a Foot's
/// in its Place_Down ([`crate::sim::movement::foot_mark::foot_place_down`]), whose discovery
/// leaves at most its Tag's "discovered" event, never an opening, and a
/// building's re-mark after a height write
/// ([`crate::sim::world::lifecycle::placement::mark_entity_put_leaving_discovery`]).
pub(crate) fn leave_player_discovery(
    object_placement_scope_depth: u32,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    houses: &mut Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    cell: (u16, u16),
    rules: &RuleSet,
) {
    let Some((viewer, views)) =
        player_discovery_viewer(&*entities, session, fog, &*houses, terrain, id, Some(cell))
    else {
        return;
    };
    leave_techno_discovery(
        object_placement_scope_depth,
        &mut *entities,
        &mut *discovery_follow_ups,
        interner,
        session,
        &mut *houses,
        &mut *power_states,
        triggers,
        id,
        viewer,
        rules,
        views,
    );
}

/// Read-only check matching [`leave_player_discovery`]: returns `true` when
/// placing `id` at `cell` triggers no player discovery updates.
pub(crate) fn player_discovery_is_noop(
    entities: &EntityStore,
    session: &ScenarioSession,
    fog: &FogState,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    cell: (u16, u16),
) -> bool {
    let Some((viewer, views)) = player_discovery_viewer(
        entities,
        session,
        fog,
        houses,
        resolved_terrain,
        id,
        Some(cell),
    ) else {
        return true;
    };
    // In lockstep multiplayer `player_discovery_viewer` already filters out
    // viewers that have discovered `id`, so `views != 0` always records a new
    // discovery. Outside lockstep (`views == 0`), `record_techno_discovery`
    // returns `DiscoveryOutcome::Known` (a complete no-op) once `id` has
    // already been discovered by `viewer` or `viewer` is absent.
    views == 0
        && (houses.get(&viewer).is_none()
            || techno_discovered_by_viewer(entities, session, houses, id, viewer))
}

/// The viewer DiscoveredBy(PlayerPtr) discovers `id` for, with the other
/// represented network maps it admits in the same call (none outside a
/// network game), or `None` when no represented map is new to it or, in
/// a campaign's CellPUT, the Cell is shrouded. `terrain` stands in for
/// the world's own, as the caller's context does.
fn player_discovery_viewer(
    entities: &EntityStore,
    session: &ScenarioSession,
    fog: &FogState,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    cell_put: Option<(u16, u16)>,
) -> Option<(InternedId, u32)> {
    if session.execution_topology().is_lockstep() {
        let owner = entities.get(id)?.owner();
        // Usually empty, and then no list is allocated.
        let fresh: Vec<_> = network_player_maps(houses)
            .filter(|&viewer| !techno_discovered_by_viewer(entities, session, houses, id, viewer))
            .collect();
        let viewer = fresh
            .iter()
            .copied()
            .find(|&viewer| viewer != owner)
            .or_else(|| fresh.first().copied())?;
        let mask = fresh.into_iter().fold(0, |mask, viewer| {
            mask | network_discovery_view_bit(session, houses, viewer).expect("represented human")
        });
        // Each call has one shared gameplay receiver. Its represented
        // maps are admitted atomically; choose a foreign new viewer when
        // present so the native Tag4/House1F4 side effects are not lost.
        return Some((viewer, mask));
    }
    // Outside a network game one map is represented, so no list is built.
    let viewer = offline_player_map(session)?;
    if let Some(cell) = cell_put
        && session.uses_local_player_shroud()
    {
        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(resolved_terrain?);
        if crate::sim::vision::cell_is_shrouded(fog, &cells, viewer, cell) {
            return None;
        }
    }
    Some((viewer, 0))
}
