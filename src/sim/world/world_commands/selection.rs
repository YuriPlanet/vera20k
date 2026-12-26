//! Rally-point admission and object selection: `takes_rally_point`, selection
//! snapshots and the native Select/Unselect owners.

use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::SelectionKind;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntityRuntime;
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
/// Snapshots retain their historical payload order. Input that can run
/// selection callbacks instead supplies the original gesture.
pub(super) fn deselect_omitted_snapshot_members(entities: &mut EntityStore, stable_ids: &[u64]) {
    let requested: BTreeSet<u64> = stable_ids.iter().copied().collect();
    entities.deselect_where_without_waking(|id| requested.contains(&id), |_| {});
}

impl Simulation {
    pub fn selection_inserts_at_front(&self, id: u64, rules: &RuleSet) -> bool {
        self.entities()
            .get(id)
            .and_then(|entity| self.interner().object_type(entity.type_ref(), rules))
            .is_some_and(|object| object.select_at_front)
    }

    /// A predicted partner may actually join later through its own contact.
    /// The latest live front insertion leads. Otherwise retained members
    /// precede this frame's back insertions, each at its last successful call.
    fn team_center_leader(&mut self, order: &[u64], rules: &RuleSet) -> Option<u64> {
        let mut appended = std::collections::HashSet::new();
        let mut first_appended = None;
        for id in self
            .lifecycle_outputs
            .iter()
            .rev()
            .filter_map(|e| e.selection_contact())
        {
            if !self.entities().is_selected(id) {
                continue;
            }
            if self.selection_inserts_at_front(id, rules) {
                return Some(id);
            }
            if appended.insert(id) {
                first_appended = Some(id);
            }
        }
        order
            .iter()
            .copied()
            .find(|id| !appended.contains(id) && self.entities().is_selected(*id))
            .or(first_appended)
            .or_else(|| self.substrate.entities.first_selected_id())
    }

    /// Input owns voice, follow and priority. An attached tag may change
    /// ownership or remove a planning path before the partner walk.
    pub(super) fn apply_selection_gesture(
        &mut self,
        mutation: &crate::sim::command::SelectionMutation,
        planning: bool,
        rules: &RuleSet,
        effects: &mut super::super::FrameEffects<'_>,
    ) {
        if mutation.kind == SelectionKind::Toggle {
            // A Shift click is a single toggle. Input predicted a removal
            // or an addition against the group visible when it was picked.
            let Some(&id) = mutation.select.first().or(mutation.deselect.first()) else {
                return;
            };
            let first = self.substrate.entities.first_selected_id();
            let joins_local = first
                .and_then(|id| self.entities().get(id))
                .is_some_and(|actor| self.control_projection().can_order(actor.owner()));
            if !joins_local {
                self.substrate.entities.clear_selection_without_waking();
            } else if self.entities().is_selected(id) {
                self.substrate
                    .entities
                    .set_selected_without_waking(id, false);
                return;
            }
            self.select_with_partners(id, &mutation.kind, planning, rules, effects);
            return;
        }
        let clear = if let SelectionKind::CenterTeam { group, order } = &mutation.kind {
            self.team_center_leader(order, rules)
                .and_then(|id| self.entities().get(id))
                .is_some_and(|actor| !actor.category().is_foot() || actor.control_group() != *group)
        } else {
            mutation.clear
        };
        let entities = &mut self.substrate.entities;
        if clear {
            entities.clear_selection_without_waking();
        } else {
            for &id in &mutation.deselect {
                entities.set_selected_without_waking(id, false);
            }
        }
        if let SelectionKind::TypeBand { starts } = &mutation.kind {
            // Each type collects its owned members before any of them can
            // fire a tag. A later type sees the results of the earlier one.
            let mut begin = 0;
            let mut members = Vec::new();
            for end in starts
                .iter()
                .map(|&start| start as usize)
                .chain([mutation.select.len()])
            {
                let Some(group) = mutation.select.get(begin..end) else {
                    continue;
                };
                members.clear();
                let control = self.control_projection();
                members.extend(group.iter().copied().filter(|&id| {
                    self.entities()
                        .get(id)
                        .is_some_and(|actor| control.can_select(actor.owner()))
                }));
                for &id in &members {
                    self.select_with_partners(id, &SelectionKind::Direct, planning, rules, effects);
                }
                begin = end;
            }
        } else {
            for &id in &mutation.select {
                self.select_with_partners(id, &mutation.kind, planning, rules, effects);
            }
        }
    }

    fn select_with_partners(
        &mut self,
        id: u64,
        kind: &SelectionKind,
        planning: bool,
        rules: &RuleSet,
        effects: &mut super::super::FrameEffects<'_>,
    ) {
        if self.select_contact(id, kind, rules, effects)
            && planning
            && let Some(partners) = self.planning.begin_select_expansion(id, true)
        {
            for partner in partners {
                if !self.substrate.entities.is_selected(partner) {
                    // The box ownership filter applies to the primary only.
                    self.select_contact(partner, &SelectionKind::Direct, rules, effects);
                }
            }
            self.planning.end_select_expansion();
        }
    }

    fn select_contact(
        &mut self,
        id: u64,
        kind: &SelectionKind,
        rules: &RuleSet,
        effects: &mut super::super::FrameEffects<'_>,
    ) -> bool {
        if !contact_admitted(self.entities(), &self.session, &self.houses, id, kind) {
            return false;
        }
        // Even a large group normally has just a few tagged members.
        // Check again after each callback, which can move or destroy tags.
        let notify = self.trigger_runtime.object_event_listened(id, 33);
        let selected = object_select(
            &mut self.substrate.entities,
            &self.substrate.spawn_managers,
            &mut self.substrate.call_follow_ups,
            &self.interner,
            &self.session,
            &self.fog,
            &self.house_alliances,
            &mut self.lifecycle_outputs,
            &self.houses,
            id,
            SelectSource::Gesture { notify },
            super::super::UninitContext::new(rules).with_effects(effects),
        );
        if selected {
            self.apply_call_follow_ups(rules, effects);
        }
        selected
    }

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
    // VERA: a Wasm module's `Selectable` 0 (`ext_state::modifiers`).
    if !entity.module_selectable() {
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
        SelectSource::Snapshot,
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
    contact_admitted(entities, session, houses, stable_id, &SelectionKind::Direct)
}

fn contact_admitted(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    stable_id: u64,
    kind: &SelectionKind,
) -> bool {
    let Some(entity) = entities.get(stable_id) else {
        return false;
    };
    let owner = entity.owner();
    let control = control_projection(session, houses);
    if !entity.seldom.discovery.discovered_by_current_house()
        && !control.native_current_player(owner)
    {
        return false;
    }
    // A tag on an earlier contact can change this actor's owner.
    match kind {
        SelectionKind::Band => control.can_order(owner),
        SelectionKind::Team | SelectionKind::CenterTeam { .. } => control.can_select(owner),
        SelectionKind::Direct | SelectionKind::Toggle | SelectionKind::TypeBand { .. } => true,
    }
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum SelectSource {
    Snapshot,
    Gesture { notify: bool },
    Logic,
}

/// A live selection clears incompatible members before inserting the new
/// actor and raising its tag. Only a simulation selection reports
/// [`LifecycleOutput::FollowReleased`] and [`LifecycleOutput::ObjectSelected`].
/// Input has its own local ledger. A legacy snapshot supplies membership
/// with the owner conflicts already resolved.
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
    source: SelectSource,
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
                source,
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
    if source != SelectSource::Snapshot {
        let first = entities.first_selected_id();
        if first.is_some_and(|first| {
            select_unselects_all(&*entities, session, houses, first, stable_id)
        }) {
            if source == SelectSource::Logic {
                entities.deselect_where_without_waking(
                    |_| false,
                    |stable_id| {
                        lifecycle_outputs
                            .emit(crate::sim::world::LifecycleOutput::FollowReleased { stable_id });
                    },
                );
            } else {
                entities.clear_selection_without_waking();
            }
        }
    }
    if entities
        .set_selected_without_waking(stable_id, true)
        .is_none()
    {
        return false;
    }
    if source == SelectSource::Logic {
        lifecycle_outputs.emit(super::super::LifecycleOutput::ObjectSelected { stable_id });
    } else if matches!(source, SelectSource::Gesture { .. }) {
        lifecycle_outputs.emit(super::super::LifecycleOutput::GestureSelected { stable_id });
    }
    // Selection has already changed when the synchronous Tag actions run.
    // They may change ownership, remove the Tag, or retire the object.
    // The raise ends the Select: left for the world caller.
    if !session.execution_topology().is_lockstep()
        && !matches!(source, SelectSource::Gesture { notify: false })
    {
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
            SelectSource::Logic,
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
