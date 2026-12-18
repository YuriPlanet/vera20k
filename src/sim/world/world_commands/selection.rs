//! Rally-point admission and object selection: `takes_rally_point`, selection
//! snapshots and the native Select/Unselect owners.

use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::vision::FogState;
use crate::sim::world::CallFollowUps;
use crate::sim::world::selection_voice::selection_voice_request;
use crate::sim::world::world_orders::control_projection;
use crate::sim::world::world_orders::local_techno_controllable;
use crate::sim::world::world_orders::local_techno_controllable_with;
use crate::sim::world::world_orders::techno_player_controllable;
use crate::sim::world::{SimSoundEvent, Simulation};
use std::collections::BTreeSet;

impl Simulation {
    /// Building44377E admits HasRallyPoint OR UndeploysInto; the latter
    /// archives the move goal before SELL. The click's admission is the
    /// owner's and vt+0xA0's ([`Self::techno_player_controllable`]):
    /// What_Action_OnCell asks it at `0x00447617`. The cell click still
    /// applies the Construction Yard gates (`0x0044374F..0x00443778`) when
    /// HasRallyPoint made vt+0xA0 return true.
    /// Neither reads build-up or sale, so a yard building up or repacking
    /// still takes the click: SELL during build-up starts the repack
    /// (Sell_Back `0x00447110` queues Selling unless already Selling), and a
    /// repack's MCV then drives to the new cell.
    pub fn takes_rally_point(&self, stable_id: u64, owner: &str, rules: &RuleSet) -> bool {
        takes_rally_point(
            &self.substrate.entities,
            &self.substrate.spawn_managers,
            &self.interner,
            &self.session,
            &self.houses,
            stable_id,
            owner,
            rules,
        )
    }
}

/// Building44377E admits HasRallyPoint OR UndeploysInto; the latter
/// archives the move goal before SELL. The click's admission is the
/// owner's and vt+0xA0's ([`Self::techno_player_controllable`]):
/// What_Action_OnCell asks it at `0x00447617`. The cell click still
/// applies the Construction Yard gates (`0x0044374F..0x00443778`) when
/// HasRallyPoint made vt+0xA0 return true.
/// Neither reads build-up or sale, so a yard building up or repacking
/// still takes the click: SELL during build-up starts the repack
/// (Sell_Back `0x00447110` queues Selling unless already Selling), and a
/// repack's MCV then drives to the new cell.
pub fn takes_rally_point(
    entities: &EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    stable_id: u64,
    owner: &str,
    rules: &RuleSet,
) -> bool {
    entities.get(stable_id).is_some_and(|entity| {
        entity.category() == crate::map::entities::EntityCategory::Structure
            && owner.eq_ignore_ascii_case(interner.resolve(entity.owner()))
    }) && techno_player_controllable(
        entities,
        spawn_managers,
        interner,
        session,
        houses,
        stable_id,
        rules,
    )
}

impl Simulation {
    pub fn local_takes_rally_point(
        &self,
        stable_id: u64,
        viewer: InternedId,
        rules: &RuleSet,
    ) -> bool {
        local_takes_rally_point(
            &self.substrate.entities,
            &self.substrate.spawn_managers,
            &self.interner,
            &self.session,
            &self.houses,
            stable_id,
            viewer,
            rules,
        )
    }
}

pub fn local_takes_rally_point(
    entities: &EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    stable_id: u64,
    viewer: InternedId,
    rules: &RuleSet,
) -> bool {
    local_takes_rally_point_with(
        entities,
        spawn_managers,
        interner,
        session,
        houses,
        &control_projection(session, houses),
        stable_id,
        viewer,
        rules,
    )
}

impl Simulation {
    pub fn local_takes_rally_point_with(
        &self,
        control: &super::super::ControlProjection<'_>,
        stable_id: u64,
        viewer: InternedId,
        rules: &RuleSet,
    ) -> bool {
        local_takes_rally_point_with(
            &self.substrate.entities,
            &self.substrate.spawn_managers,
            &self.interner,
            &self.session,
            &self.houses,
            control,
            stable_id,
            viewer,
            rules,
        )
    }
}

pub fn local_takes_rally_point_with(
    entities: &EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    control: &super::super::ControlProjection<'_>,
    stable_id: u64,
    viewer: InternedId,
    rules: &RuleSet,
) -> bool {
    if !session.has_custom_control_grants() {
        return takes_rally_point(
            entities,
            spawn_managers,
            interner,
            session,
            houses,
            stable_id,
            interner.resolve(viewer),
            rules,
        );
    }
    entities.get(stable_id).is_some_and(|entity| {
        entity.category() == EntityCategory::Structure
            && local_techno_controllable_with(
                entities,
                spawn_managers,
                interner,
                session,
                houses,
                control,
                stable_id,
                rules,
            )
    })
}

/// Deselect every currently selected entity absent from `stable_ids` before
/// the `Command::Select` snapshot's member-selection pass runs. Mirrors
/// gamemd's mutation flow: omitted old members are deselected, requested old
/// members retain their existing admission, and only genuinely new members run
/// through `ObjectClass::Select`.
///
/// RESIDUAL: the input ledger resolves a mutation's Select calls, their
/// planning expansion (`0x00637840`) and Unselect_All drains included; the
/// command handler then Selects only the final new members, in vector order,
/// with the `0x00AC4CF6` guard clear. So (a) a Select a partner's Selected tag
/// event (33) starts expands its own tail node, where native's guard returns
/// early; (b) an object Selected and then drained within one mutation, or a
/// selected object drained and Selected again within it, raises no event 33
/// (native raises one per Select, `0x006FBFE4`; the re-Selected object keeps
/// its bit here, so `try_select_object` sees it already selected); (c) the new
/// members' events run in vector order, not call order. Trigger: a tag with
/// event 33 on a planning partner (a); on an object a later Select of the same
/// mutation drains, which takes another house's object on the player's
/// planning node (b); or on two objects one mutation selects (c). Effect:
/// extra partners selected, or a missing or reordered event 33 and the actions
/// it runs (RNG draws included). Frequency: rare; needs Selected triggers, and
/// (a, b) Planning Mode. Downstream risk: the selection's later orders, and
/// whatever those trigger actions change.
pub(super) fn deselect_omitted_snapshot_members(entities: &mut EntityStore, stable_ids: &[u64]) {
    let requested: BTreeSet<u64> = stable_ids.iter().copied().collect();
    entities.deselect_where_without_waking(|id| requested.contains(&id), |_| {});
}

impl Simulation {
    /// Object5F6C30 (+138), with Foot4DFA50's +6AD guard for mobile objects.
    /// Its disguise arm (+C8 with a NULL +D0(1)) is
    /// [`crate::sim::game_entity::GameEntity::disguise_hides_house_from`]; it
    /// does not treat current fog as selectability.
    pub fn object_is_selectable(&self, stable_id: u64, rules: &RuleSet) -> bool {
        object_is_selectable(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.fog,
            &self.house_alliances,
            stable_id,
            rules,
        )
    }
}

/// Object5F6C30 (+138), with Foot4DFA50's +6AD guard for mobile objects.
/// Its disguise arm (+C8 with a NULL +D0(1)) is
/// [`crate::sim::game_entity::GameEntity::disguise_hides_house_from`]; it
/// does not treat current fog as selectability.
pub fn object_is_selectable(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    stable_id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = entities.get(stable_id) else {
        return false;
    };
    if entity.category() != crate::map::entities::EntityCategory::Structure
        && entity.lift().swap_active()
    {
        return false;
    }
    if session.current_house().is_some_and(|house| {
        entity.disguise_hides_house_from(house, Some(fog), Some(alliances), interner)
    }) {
        return false;
    }
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return true;
    };
    // VERA improvement (`[General] UnselectableSpawnedAircraft=`, default true)
    // and NPExt item 15 / hook ext173 (0x5F6C5C -> 0xC2D1DB): an Aircraft whose
    // type holds Spawned=yes (TechnoType+0xD54) never joins the selection.
    // Stock's ObjectClass::CanBeSelected reads only Selectable=;
    // TechnoClass::IsControllable already refuses its orders.
    if (rules.npatch_fixes() || rules.general.unselectable_spawned_aircraft)
        && entity.category() == crate::map::entities::EntityCategory::Aircraft
        && object.spawned
    {
        return false;
    }
    object.selectable
}

impl Simulation {
    /// Object5F4520's state/type admission, shared by provisional local input
    /// and committed selection. Membership and pending placement are caller
    /// state: input checks its newest ledger/placement, the sim its stored bit.
    /// Original does not read Alive or Health here; search/click callers do.
    pub fn can_select_object(&self, stable_id: u64, rules: &RuleSet) -> bool {
        can_select_object(
            &self.substrate.entities,
            &self.substrate.spawn_managers,
            &self.interner,
            &self.session,
            &self.fog,
            &self.house_alliances,
            &self.houses,
            stable_id,
            rules,
        )
    }
}

/// Object5F4520's state/type admission, shared by provisional local input
/// and committed selection. Membership and pending placement are caller
/// state: input checks its newest ledger/placement, the sim its stored bit.
/// Original does not read Alive or Health here; search/click callers do.
pub fn can_select_object(
    entities: &EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    houses: &Houses,
    stable_id: u64,
    rules: &RuleSet,
) -> bool {
    let Some((entity, status)) = entities.get_with_status(stable_id) else {
        return false;
    };
    if entity
        .kratos_attach_effects()
        .stand_link
        .as_ref()
        .is_some_and(|link| link.data.virtual_unit)
    {
        return false;
    }
    !status.in_limbo()
        && object_is_selectable(
            entities, interner, session, fog, alliances, stable_id, rules,
        )
        && !(entity.is_mission_only()
            && local_techno_controllable(
                entities,
                spawn_managers,
                interner,
                session,
                houses,
                stable_id,
                rules,
            ))
        && !status.is_warped_out()
}

/// Commit an input-admitted Techno selection through Object5F4520, then
/// its successful Techno6FBFD0..6FBFE4 Event33 callback (Steam gamemd).
/// The app's input ledger applies TechnoClass::Select's gate
/// ([`techno_select_admits`]) and Unselect_All
/// ([`select_unselects_all`]) before emitting the ordered Select
/// command. Keep the graphical-client B73550 gate there: replaying this
/// command must not depend on a renderer.
/// The MCV deploy and undeploy reselections still write the byte
/// directly on the replacement and raise no event 33.
pub(crate) fn try_select_object(
    entities: &mut EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_outputs: &mut crate::sim::world::FrameChannel<
        crate::sim::world::lifecycle::LifecycleOutput,
    >,
    houses: &Houses,
    stable_id: u64,
    mut context: super::super::UninitContext<'_>,
) -> bool {
    object_select(
        entities,
        spawn_managers,
        call_follow_ups,
        interner,
        session,
        fog,
        alliances,
        lifecycle_outputs,
        houses,
        stable_id,
        false,
        context.reborrow(),
    )
}

impl Simulation {
    /// `TechnoClass::Select @ 0x006FBFA0`'s gate (`0x006FBFA3..0x006FBFC3`):
    /// the current house has discovered the object (`+0x41B`) or its owner
    /// is the human player (`HouseClass::IsHumanPlayer @ 0x0050B6F0`). Its
    /// third arm, a zero main window handle (`0x00B73550`), never holds in a
    /// running game. Every Select of a Techno passes it: the game's own
    /// ([`Self::techno_select`]) and each Select the app's input ledger
    /// resolves, planning partners included.
    pub fn techno_select_admits(&self, stable_id: u64) -> bool {
        techno_select_admits(
            &self.substrate.entities,
            &self.session,
            &self.houses,
            stable_id,
        )
    }
}

/// `TechnoClass::Select @ 0x006FBFA0`'s gate (`0x006FBFA3..0x006FBFC3`):
/// the current house has discovered the object (`+0x41B`) or its owner
/// is the human player (`HouseClass::IsHumanPlayer @ 0x0050B6F0`). Its
/// third arm, a zero main window handle (`0x00B73550`), never holds in a
/// running game. Every Select of a Techno passes it: the game's own
/// ([`Self::techno_select`]) and each Select the app's input ledger
/// resolves, planning partners included.
pub fn techno_select_admits(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    stable_id: u64,
) -> bool {
    entities.get(stable_id).is_some_and(|entity| {
        entity.seldom.discovery.discovered_by_current_house()
            || control_projection(session, houses).native_current_player(entity.owner())
    })
}

impl Simulation {
    /// `ObjectClass::Select @ 0x005F4520` into a non-empty selection whose
    /// first object (current-objects `[0]`) is `first`
    /// (`0x005F45AF..0x005F45F8`): Unselect_All (`0x0048DC90`) runs unless
    /// both owners are the human player (`0x0050B6F0`), so a selection holds
    /// either the player's objects or one other object. Both Select owners
    /// decide with this: the input ledger, which knows `[0]`, and
    /// [`Self::object_select`].
    pub fn select_unselects_all(&self, first: u64, new: u64) -> bool {
        select_unselects_all(
            &self.substrate.entities,
            &self.session,
            &self.houses,
            first,
            new,
        )
    }
}

/// `ObjectClass::Select @ 0x005F4520` into a non-empty selection whose
/// first object (current-objects `[0]`) is `first`
/// (`0x005F45AF..0x005F45F8`): Unselect_All (`0x0048DC90`) runs unless
/// both owners are the human player (`0x0050B6F0`), so a selection holds
/// either the player's objects or one other object. Both Select owners
/// decide with this: the input ledger, which knows `[0]`, and
/// [`Self::object_select`].
pub fn select_unselects_all(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    first: u64,
    new: u64,
) -> bool {
    let control = control_projection(session, houses);
    let joins_selection = |id: u64| {
        entities
            .get(id)
            .is_some_and(|entity| control.can_order(entity.owner()))
    };
    !joins_selection(first) || !joins_selection(new)
}

/// ObjectClass::Deselect @ 0x005F44A0: an unselected object does
/// nothing; otherwise remove it from selection, then release Follow
/// (0x005F4503..0x005F4513). The app owns the retained input ledger.
pub(crate) fn object_deselect(
    entities: &mut EntityStore,
    lifecycle_outputs: &mut crate::sim::world::FrameChannel<crate::sim::world::LifecycleOutput>,
    stable_id: u64,
) {
    if entities.set_selected_without_waking(stable_id, false) == Some(true) {
        lifecycle_outputs.emit(crate::sim::world::LifecycleOutput::FollowReleased { stable_id });
    }
}

/// `ObjectClass::Select @ 0x005F4520` and the Selected tag event that
/// `TechnoClass::Select` raises after it (`0x006FBFD0..0x006FBFE4`). A
/// Select the game makes itself (`logic`) first runs Unselect_All
/// (`0x0048DC90`: Deselect `0x005F44A0` of every selected object, each
/// releasing Follow, [`LifecycleOutput::FollowReleased`]) when
/// [`Self::select_unselects_all`] says so, then reports its insertion
/// into the current-objects vector ([`LifecycleOutput::ObjectSelected`]),
/// before the tag event can Select anything else. An input Select arrives
/// as a snapshot its owner already resolved.
///
/// The simulation keeps selected bytes, not the vector's order, so this
/// reads the first selected object in store order as `[0]`. Every
/// Select keeps a selection all the player's or a single other object,
/// so any member answers as `[0]` would; they differ only if a selected
/// object changed owner and stayed selected.
///
/// VERA-only: a network game (LAN or online) raises no Selected event.
/// Selection is client-local: no EventClass event carries it (the input
/// Select is frame ingress, never sent), and the game's own Selects
/// follow the local selected byte (crew, parasite and planning
/// reselects). Native raises event 33 here with no session test, and
/// `TagClass::RaiseEvent @ 0x006E53A0`, `TriggerClass::RegisterEvent @
/// 0x007264C0` and `TEventClass::HasOccurred @ 0x0071E940` (event 33
/// needs only the raised kind and a clear map-editor byte) add none, so
/// in a native network game only the selecting client springs the
/// trigger. `0x006FBFE2` is the program's only immediate push of 33.
/// Residual: trigger, a tag with event 33 on an object in a network game;
/// effect, its trigger never springs online, where native springs it on
/// the selecting client alone (a desync unless its actions are local
/// text or sound); frequency, rare, a map authoring Selected-by-player
/// triggers for multiplayer; downstream risk, only that trigger's actions.
///
/// [`LifecycleOutput::ObjectSelected`]: super::LifecycleOutput::ObjectSelected
/// [`LifecycleOutput::FollowReleased`]: super::LifecycleOutput::FollowReleased
fn object_select(
    entities: &mut EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_outputs: &mut crate::sim::world::FrameChannel<
        crate::sim::world::lifecycle::LifecycleOutput,
    >,
    houses: &Houses,
    stable_id: u64,
    logic: bool,
    mut context: super::super::UninitContext<'_>,
) -> bool {
    if let Some((master, enabled, select_to_master, virtual_unit)) =
        entities.get(stable_id).and_then(|entity| {
            entity
                .kratos_attach_effects()
                .stand_link
                .as_ref()
                .map(|link| {
                    (
                        link.master,
                        link.data.enabled,
                        link.data.select_to_master,
                        link.data.virtual_unit,
                    )
                })
        })
    {
        if enabled && select_to_master && techno_select_admits(&*entities, session, houses, master)
        {
            let _ = object_select(
                entities,
                spawn_managers,
                call_follow_ups,
                interner,
                session,
                fog,
                alliances,
                lifecycle_outputs,
                houses,
                master,
                logic,
                context.reborrow(),
            );
        }
        if virtual_unit {
            return false;
        }
    }
    if !can_select_object(
        &*entities,
        &*spawn_managers,
        interner,
        session,
        fog,
        alliances,
        houses,
        stable_id,
        context.rules(),
    ) || entities.is_selected(stable_id)
    {
        return false;
    }
    if logic {
        let first = entities.selected_ids().next();
        if first.is_some_and(|first| {
            select_unselects_all(&*entities, session, houses, first, stable_id)
        }) {
            // Deselect writes only the visited object's client-local selection
            // and the output channel, so the store is walked in place, in id
            // order, without waking sleeping/steady/quiet entities.
            let outputs = &mut *lifecycle_outputs;
            entities.deselect_where_without_waking(
                |_| false,
                |stable_id| {
                    outputs.emit(crate::sim::world::LifecycleOutput::FollowReleased { stable_id });
                },
            );
        }
    }
    if entities
        .set_selected_without_waking(stable_id, true)
        .is_none()
    {
        return false;
    }
    if logic {
        lifecycle_outputs.emit(super::super::LifecycleOutput::ObjectSelected { stable_id });
    }
    // Selection has already changed when the synchronous Tag actions run.
    // They may change ownership, remove the Tag, or retire the object.
    // The raise ends the Select: left for the world caller.
    if !session.execution_topology().is_lockstep() {
        call_follow_ups.tag(crate::sim::trigger_runtime::TagNote::object(
            stable_id,
            33,
            Some(stable_id),
            None,
        ));
    }
    true
}

impl Simulation {
    /// `TechnoClass::Select @ 0x006FBFA0` (vt+0x14C) for a logic caller: an
    /// object [`Self::techno_select_admits`] refuses is not selected; then
    /// ObjectClass::Select and the tag event ([`Self::object_select`]),
    /// left for the world caller with the rest of the Select after it
    /// ([`crate::sim::world::CallFollowUp::SelectTail`]), which reads what the
    /// event's actions changed: so the caller applies both when its
    /// call returns. The rest is, for a human player's
    /// or passive house's object while the selection-voice latch
    /// `0x00822CF2` is set (`0x006FBFE9..0x006FC018`), VoiceSelect (vt+0x360)
    /// through [`Self::selection_voice_request`]; last, the planning-node add
    /// (`0x006FC020`, `PlanningState::begin_select_expansion`), which in the local
    /// player's Planning Mode Selects this object's tail-node partners
    /// through this same function. A passenger or parasite keeps its path
    /// through Limbo, so a reselected escapee or released parasite pulls in
    /// its node's partners.
    #[cfg(test)]
    pub(crate) fn techno_select(
        &mut self,
        stable_id: u64,
        context: super::super::UninitContext<'_>,
    ) -> bool {
        techno_select(
            &mut self.substrate.entities,
            &self.substrate.spawn_managers,
            &mut self.substrate.call_follow_ups,
            &self.interner,
            &self.session,
            &self.fog,
            &self.house_alliances,
            &mut self.lifecycle_outputs,
            &self.houses,
            stable_id,
            context,
        )
    }
}

/// `TechnoClass::Select @ 0x006FBFA0` (vt+0x14C) for a logic caller: an
/// object [`Self::techno_select_admits`] refuses is not selected; then
/// ObjectClass::Select and the tag event ([`Self::object_select`]),
/// left for the world caller with the rest of the Select after it
/// ([`crate::sim::world::CallFollowUp::SelectTail`]), which reads what the
/// event's actions changed: so the caller applies both when its
/// call returns. The rest is, for a human player's
/// or passive house's object while the selection-voice latch
/// `0x00822CF2` is set (`0x006FBFE9..0x006FC018`), VoiceSelect (vt+0x360)
/// through [`Self::selection_voice_request`]; last, the planning-node add
/// (`0x006FC020`, `PlanningState::begin_select_expansion`), which in the local
/// player's Planning Mode Selects this object's tail-node partners
/// through this same function. A passenger or parasite keeps its path
/// through Limbo, so a reselected escapee or released parasite pulls in
/// its node's partners.
pub(crate) fn techno_select(
    entities: &mut EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_outputs: &mut crate::sim::world::FrameChannel<
        crate::sim::world::lifecycle::LifecycleOutput,
    >,
    houses: &Houses,
    stable_id: u64,
    context: super::super::UninitContext<'_>,
) -> bool {
    if !techno_select_admits(&*entities, session, houses, stable_id)
        || !object_select(
            entities,
            spawn_managers,
            call_follow_ups,
            interner,
            session,
            fog,
            alliances,
            lifecycle_outputs,
            houses,
            stable_id,
            true,
            context,
        )
    {
        return false;
    }
    call_follow_ups.push(crate::sim::world::CallFollowUp::SelectTail { id: stable_id });
    true
}

/// VoiceSelect after a Select's Tag event (`0x006FBFE9..0x006FC018`),
/// through [`selection_voice_request`] with the frame's voice latch.
pub(crate) fn techno_select_voice(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    main_rng: &mut SimRng,
    sounds: &mut crate::sim::world::FrameChannel<SimSoundEvent>,
    houses: &Houses,
    stable_id: u64,
    rules: &RuleSet,
    effects: &mut crate::sim::world::FrameEffects<'_>,
) {
    if let Some(sound_id) = selection_voice_request(
        entities,
        interner,
        session,
        &mut *main_rng,
        houses,
        rules,
        stable_id,
        effects.selection_voice_enabled(),
    ) {
        let sound_id = rules.sound_name(sound_id);
        sounds.emit(SimSoundEvent::UnitVoiceRequested {
            owner: stable_id,
            sound_id,
        });
    }
}
